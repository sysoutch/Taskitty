//! Lazy board loading and the resident card graph: page windows, eviction,
//! local sync/reconcile, card covers and opening the editor.

use super::*;

// ---------------------------------------------------------------------------
// Lazy board loading
// ---------------------------------------------------------------------------
// The board graph in [`AppModel::board`] holds only *resident* cards: per list a
// dense position prefix `0..loaded` (tracked in [`AppModel::list_state`]), with
// the total resident count capped at ~[`MAX_RESIDENT_TASKS`]. Layout metadata —
// lists, order, authoritative totals — is always complete, so column layout and
// counts render immediately; card rows page in on demand ([`load_more`] — triggered by
// scrolling to the end of a column's loaded cards, see `crate::board`'s windowed rendering).
// Mutations reconcile through targeted refetches instead of full-board reloads.

/// Structural identity of two board graphs: everything except the resident card
/// rows (which are intentionally partial under lazy loading).
pub(super) fn board_metadata_changed(old: &Board, new: &Board) -> bool {
    let mut a = old.clone();
    for l in &mut a.lists {
        l.tasks.clear();
    }
    let mut b = new.clone();
    for l in &mut b.lists {
        l.tasks.clear();
    }
    a != b
}

/// Replace list `list_id`'s resident page window with a fetched range and
/// record its offset, authoritative count, and loading state. Page data updates
/// the stable column row-space directly; it must not bump `board_gen`, because
/// that header-generation path also schedules scroll restoration. `filter_key`
/// names the filter the page was fetched under (see [`fetch_list_page`]): the
/// paging total then counts matches, while the list keeps its real card count.
pub(super) fn apply_list_window(m: AppModel, list_id: i64, start: usize, page: taskitty_model::List, filter_key: u64) {
    let paging_total = page_total(&page);
    let (tasks, total) = (page.tasks, page.task_total);
    let loaded = tasks.len();
    let tick = m.card_window_scroll_gen.get_untracked();
    let changed = m.board.get_untracked().map_or(true, |b| {
        !b.lists
            .iter()
            .find(|l| l.id == list_id)
            .is_some_and(|l| l.tasks == tasks && l.task_total == total)
    });
    if changed {
        m.board.update(move |b| {
            if let Some(b) = b {
                for l in &mut b.lists {
                    if l.id == list_id {
                        l.tasks.clone_from(&tasks);
                        l.task_total = total;
                    }
                }
            }
        });
    }
    m.list_state.update(move |s| {
        if let Some(st) = s.get_mut(&list_id) {
            st.loaded = loaded;
            st.start = start;
            st.total = paging_total;
            st.loading = false;
            st.pending_start = None;
            st.last_used = tick;
            st.filter_key = filter_key;
            st.counted = true;
        }
    });
    crate::board::schedule_list_scroll_restore(m, list_id);
}

/// Refetch list `list_id`'s resident page window and authoritative
/// total after a card-level mutation — repairs the affected column without
/// touching unloaded cards before or after that page.
pub async fn refresh_one_list(m: AppModel, list_id: i64) {
    let st = match m.list_state.get_untracked().get(&list_id).cloned() {
        Some(st) if !st.loading => st,
        _ => return, // a concurrent fetch for this list is in flight; it reports the same authoritative total.
    };
    let gen = m.lazy_gen.get_untracked();
    let loaded = st.loaded;
    let start = st.start;
    m.list_state.update(|s| {
        if let Some(st) = s.get_mut(&list_id) {
            st.loading = true;
        }
    });
    // A refetch replaces the whole window, so it may switch to the current filter.
    match fetch_list_page(m, list_id, start as i64, loaded as i64).await {
        (key, Ok(page)) => {
            let current_board = m.board.get_untracked().map(|b| b.id).unwrap_or(0);
            if current_board != 0
                && m.selected.get_untracked() == current_board
                && m.lazy_gen.get_untracked() == gen
            {
                apply_list_window(m, list_id, start, page, key);
            } else {
                m.list_state.update(|s| {
                    if let Some(st) = s.get_mut(&list_id) {
                        st.loading = false;
                    }
                });
            }
        }
        (_, Err(e)) => {
            set_status(m, format!("could not refresh list: {e}"));
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(&list_id) {
                    st.loading = false;
                }
            });
        }
    }
}

/// Open board `board_id` lazily: layout metadata first (columns + counts appear
/// immediately), then an initial budget-bounded page per list, stopping early on
/// error or when the resident cap is reached. Supersedes any in-flight pages of
/// a previous board state via [`AppModel::lazy_gen`].
pub async fn open_board_lazy(m: AppModel, board_id: i64) {
    m.lazy_gen.update(|g| *g = g.wrapping_add(1));
    let gen = m.lazy_gen.get_untracked();

    let meta = match crate::ipc::board_lists(board_id).await {
        Ok(b) => b,
        Err(e) => {
            set_status(m, format!("failed to open board: {e}"));
            return;
        }
    };
    if m.selected.get_untracked() != board_id || m.lazy_gen.get_untracked() != gen {
        return; // superseded while fetching metadata.
    }

    let changed = m
        .board
        .get_untracked()
        .as_ref()
        .map_or(true, |old| board_metadata_changed(old, &meta));
    m.board.set(Some(meta.clone()));
    let mut state: HashMap<i64, ListLoadState> = HashMap::new();
    for l in &meta.lists {
        // Pages are fetched under the current filter from the start; until a
        // column's first page arrives its total is the unfiltered upper bound.
        let key = filter_key(current_page_filter(m, l.id).as_ref());
        state.insert(
            l.id,
            ListLoadState {
                total: l.task_total,
                loaded: 0,
                start: 0,
                loading: false,
                pending_start: None,
                last_used: gen,
                filter_key: key,
                counted: key == 0,
            },
        );
    }
    m.list_state.set(state);
    let initial_visible: Vec<i64> = meta
        .lists
        .iter()
        .take(INITIAL_VISIBLE_LISTS)
        .map(|l| l.id)
        .collect();
    m.visible_lists.set(initial_visible.clone());
    // The detail + cover caches belong to the previous board.
    m.task_details.set(HashMap::new());
    m.detail_loading.set(Vec::new());
    m.cover_cache.set(Vec::new());
    // Windowed-render state indexes the previous board's snapshots; drop it. Column scroll
    // offsets and measured heights are keyed by id, so returning to a column keeps them.
    m.card_windows.set(HashMap::new());
    m.card_heights.set(HashMap::new());
    if changed {
        m.board_gen.update(|g| *g = g.wrapping_add(1));
    }

    // Initial fill: only the likely first viewport. The board scroll handler
    // brings further columns in on demand; preloading every list made a wide
    // board expensive before the user had seen it.
    let mut budget: i64 = MAX_RESIDENT_TASKS as i64;
    let plan: Vec<(i64, i64)> = meta
        .lists
        .iter()
        .filter(|l| initial_visible.contains(&l.id) && l.task_total > 0)
        .map(|l| (l.id, l.task_total))
        .collect();
    for (lid, total) in plan {
        if budget <= 0 {
            break;
        } // resident cap reached.
        if m.selected.get_untracked() != board_id || m.lazy_gen.get_untracked() != gen {
            return; // superseded mid-fill.
        }
        let want = LAZY_PAGE_SIZE.min(total).min(budget);
        match fetch_list_page(m, lid, 0, want).await {
            (key, Ok(page))
                if m.selected.get_untracked() == board_id && m.lazy_gen.get_untracked() == gen =>
            {
                budget -= page.tasks.len() as i64;
                apply_list_window(m, lid, 0, page, key);
            }
            (_, Ok(_)) => return, // superseded mid-fill.
            (_, Err(e)) => {
                set_status(m, format!("could not load board: {e}"));
                return;
            }
        }
    }
}

/// Refetches the open board's layout metadata (lists + authoritative totals),
/// keeps resident cards in place, then refetches each list's resident prefix.
/// This is the "reload" path after structural mutations (add/remove/rename/
/// move list, bulk ops). Bounded: it never loads unloaded tails.
pub async fn refresh_board(m: AppModel) {
    let board_id = m.selected.get_untracked();
    if board_id == 0 {
        return;
    }
    // Supersede in-flight lazy pages from this board's previous state; the
    // prefixes we need are refetched below.
    m.lazy_gen.update(|g| *g = g.wrapping_add(1));
    let gen = m.lazy_gen.get_untracked();

    match crate::ipc::board_lists(board_id).await {
        Ok(mut meta)
            if m.selected.get_untracked() == board_id && m.lazy_gen.get_untracked() == gen =>
        {
            let prev = m.list_state.get_untracked();
            // Lists that currently hold resident cards (their prefixes refetch below).
            let resident: Vec<i64> = prev
                .iter()
                .filter(|(id, st)| st.loaded > 0 && meta.lists.iter().any(|l| l.id == **id))
                .map(|(id, _)| *id)
                .collect();

            let changed = m
                .board
                .get_untracked()
                .as_ref()
                .map_or(true, |old| board_metadata_changed(old, &meta));
            // Graft resident cards onto the fresh metadata so columns keep
            // rendering while their prefixes refetch.
            if let Some(old) = m.board.get_untracked() {
                for l in &mut meta.lists {
                    if let Some(ol) = old.lists.iter().find(|x| x.id == l.id) {
                        l.tasks.clone_from(&ol.tasks);
                    }
                }
            }
            let mut state: HashMap<i64, ListLoadState> = HashMap::new();
            for l in &meta.lists {
                if let Some(st) = prev.get(&l.id) {
                    // Keep the resident prefix (clamped to the fresh total); it refetches below.
                    state.insert(
                        l.id,
                        ListLoadState {
                            // Under a filter the old total counts matches; keep it
                            // (the prefix refetch below corrects it) unless it was
                            // unfiltered, then the fresh metadata count is exact.
                            total: if st.filter_key == 0 { l.task_total } else { st.total.min(l.task_total) },
                            loaded: (st.loaded as i64).min(l.task_total) as usize,
                            start: st.start.min(l.task_total as usize),
                            loading: false,
                            pending_start: None,
                            last_used: st.last_used.max(gen),
                            filter_key: st.filter_key,
                            counted: st.counted,
                        },
                    );
                } else {
                    state.insert(
                        l.id,
                        ListLoadState {
                            total: l.task_total,
                            loaded: 0,
                            start: 0,
                            loading: false,
                            pending_start: None,
                            last_used: gen,
                            filter_key: filter_key(current_page_filter(m, l.id).as_ref()),
                            counted: false,
                        },
                    );
                }
            }
            // Store data before changing the key. Reversing this order rebuilds
            // the keyed view from the old graph and then leaves it stale.
            m.board.set(Some(meta));
            m.list_state.set(state);
            if changed {
                m.board_gen.update(|g| *g = g.wrapping_add(1));
            }
            for id in resident {
                refresh_one_list(m, id).await;
                if m.selected.get_untracked() != board_id || m.lazy_gen.get_untracked() != gen {
                    return;
                }
            }
        }
        Ok(_) => {} // superseded — the newer open/refresh owns the UI now.
        Err(e) => set_status(m, format!("failed to open board: {e}")),
    }
}

pub fn select_board(m: AppModel, id: i64) {
    let same = m.selected.get_untracked() == id;
    if same {
        if m.board.get_untracked().is_none() {
            leptos::task::spawn_local(async move { open_board_lazy(m, id).await });
        }
        return;
    }
    m.selected.set(id);
    persist_selected_board(m, id);
    // A card context menu belongs to the board it was opened on; switching boards closes it.
    close_task_context(m);
    // Surface (board/list) menus belong to the previous board too — same cleanup rule.
    close_surface_context(m);
    // Filters persist per board in browser storage; they never leak ids into a
    // different board and do not mutate the Unity-compatible SQLite schema.
    m.card_filter.set(crate::board::load_saved_filter(id));
    m.filter_panel_open.set(false);
    m.filter_section.set("search");
    m.list_search_target.set(None);
    m.focused_list.set(None);
    // Leave the existing board rendered during loading. Apart from avoiding a
    // distracting blank state, this prevents a transient failed/stale refresh
    // from stranding the UI on "No board selected"; its in-flight lazy pages are
    // superseded by [`open_board_lazy`]'s generation bump.
    leptos::task::spawn_local(async move { open_board_lazy(m, id).await });
}

/// "Go there…" action from the card-move notification (card 110): centers the
/// destination list in the board viewport, switching boards first when the card
/// moved to a different one.
pub fn go_to_moved_list(m: AppModel, notice: MoveNotice) {
    m.move_notice.set(None);
    // The board viewport only exists while the Boards view is active; jump back
    // to it first so centering can find (and retry on) the column shell.
    if m.active_view.get_untracked() != MainView::Boards {
        m.active_view.set(MainView::Boards);
    }
    let same_board = m.selected.get_untracked() == notice.board_id;
    if !same_board {
        select_board(m, notice.board_id);
        // The board DOM is rebuilt asynchronously by the lazy load (a fresh board
        // may page in slowly), so retry until the destination column shell exists.
        wait_then_center_list(m, notice.list_id, 60);
    } else if !crate::board::center_on_list(notice.list_id) {
        wait_then_center_list(m, notice.list_id, 25);
    }
}

/// Retries [`crate::board::center_on_list`] on a timer — the destination column
/// (or its scroller) may not be mounted yet right after a board switch.
pub(super) fn wait_then_center_list(m: AppModel, list_id: i64, attempts_left: u32) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if !crate::board::center_on_list(list_id) && attempts_left > 1 {
            wait_then_center_list(m, list_id, attempts_left - 1);
        }
    });
    let _ =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 120);
}

/// Retries [`crate::workspace::center_on_workspace_group`] on a timer — the Workspaces view (and its group blocks) may not be mounted yet right after a view switch. Surfaces "not found" when every attempt misses.
pub(super) fn wait_then_center_group(m: AppModel, group_key: String, attempts_left: u32) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if !crate::workspace::center_on_workspace_group(&group_key) {
            if attempts_left > 1 {
                wait_then_center_group(m, group_key.clone(), attempts_left - 1);
            } else {
                set_status(m, format!("Workspace group #{group_key} not found"));
            }
        }
    });
    let _ =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 120);
}

pub async fn create_new_board(m: AppModel, name: String) {
    crate::ipc::dbg_log(&format!("create_board start name={name:?}")).await;
    match crate::ipc::create_board(name, None).await {
        Ok(new_id) => {
            // Open the board directly. Selecting only after refreshing the
            // sidebar made a successful DB write look like a failed creation
            // whenever the follow-up list request was delayed or failed.
            m.selected.set(new_id);
            // New boards have no saved filter yet.
            m.card_filter.set(crate::board::CardFilter::default());
            m.filter_panel_open.set(false);
            m.list_search_target.set(None);
            open_board_lazy(m, new_id).await;
            set_status(m, "Board created");
            crate::ipc::dbg_log(&format!("create_board applied id={new_id}")).await;
            if let Err(e) = refresh_boards(m).await {
                set_status(m, format!("board created; sidebar refresh failed: {e}"));
            }
        }
        Err(e) => set_status(m, format!("could not create board: {e}")),
    }
}

pub async fn remove_board_flow(m: AppModel, id: i64) {
    crate::ipc::dbg_log(&format!("remove_board start id={id}")).await;
    match crate::ipc::remove_board(id).await {
        Ok(()) => {
            if let Err(e) = refresh_boards(m).await {
                set_status(m, e);
                return;
            }
            if m.selected.get() == id {
                m.selected.set(0);
                m.board.set(None);
            }
            set_status(m, "Board deleted");
            crate::ipc::dbg_log(&format!("remove_board applied id={id}")).await;
        }
        Err(e) => set_status(m, format!("could not delete board: {e}")),
    }
}

/// Number of resident cards currently held in the open board graph.
pub(super) fn resident_count(m: AppModel) -> usize {
    m.board
        .get_untracked()
        .map(|b| b.lists.iter().map(|l| l.tasks.len()).sum::<usize>())
        .unwrap_or(0)
}

/// Resident-card budget for a list being loaded, accounting for focus mode. When
/// `focused` is true only that one list is ever resident, so it may hold the larger
/// [`MAX_RESIDENT_TASKS_FOCUSED`] batch instead of the shared [`MAX_RESIDENT_TASKS`]
/// cap — there are no other lists to evict to make room, and capping a single focused
/// list at 192 would stall sequential scroll-through of a long list. The budget is
/// bounded either way; deep content still arrives via the jump path.
pub(super) fn resident_budget(focused: bool) -> usize {
    if focused {
        MAX_RESIDENT_TASKS_FOCUSED
    } else {
        MAX_RESIDENT_TASKS
    }
}

/// Free up resident budget by clearing the coldest list's cards (other than
/// `exclude`). Layout metadata and authoritative totals are kept, so columns
/// stay laid out and their prefixes refetch on demand. Returns whether anything
/// was evicted.
pub(super) fn evict_oldest_list_tasks(m: AppModel, exclude: Option<i64>) -> bool {
    let mut best: Option<(u32, i64)> = None;
    for (id, st) in m.list_state.get_untracked().iter() {
        if st.loaded == 0
            || st.loading
            || Some(*id) == exclude
            || m.visible_lists.get_untracked().contains(id)
        {
            continue;
        }
        match best {
            None => best = Some((st.last_used, *id)),
            Some((bu, _)) if st.last_used < bu => best = Some((st.last_used, *id)),
            _ => {}
        }
    }
    let Some((_, id)) = best else { return false };
    m.board.update(|b| {
        if let Some(b) = b {
            for l in &mut b.lists {
                if l.id == id {
                    l.tasks.clear();
                }
            }
        }
    });
    m.list_state.update(|s| {
        if let Some(st) = s.get_mut(&id) {
            st.loaded = 0;
            st.start = 0;
        }
    });
    true
}

/// Updates the set of columns in/near the horizontal viewport. List pages and
/// cover data for columns outside that window are deliberately released. The
/// small overscan set is supplied by the DOM scroll handler, so moving one
/// column does not constantly unload/reload its immediate neighbour.
pub fn set_visible_lists(m: AppModel, mut ids: Vec<i64>) {
    ids.sort_unstable();
    ids.dedup();
    if m.visible_lists.get_untracked() == ids {
        return;
    }
    m.visible_lists.set(ids.clone());
    let visible: HashSet<i64> = ids.iter().copied().collect();

    // Never discard a drag source mid-gesture; the next scroll settles the
    // cache after the drop/cancel. Editors own a separate Task snapshot.
    if m.dragging_task.get_untracked().is_none() && m.dragging_list.get_untracked().is_none() {
        let mut released_tasks = Vec::new();
        m.board.update(|board| {
            let Some(board) = board else { return };
            for list in &mut board.lists {
                if !visible.contains(&list.id) && !list.tasks.is_empty() {
                    released_tasks.extend(list.tasks.iter().map(|task| task.id));
                    list.tasks.clear();
                }
            }
        });
        if !released_tasks.is_empty() {
            m.list_state.update(|states| {
                for (id, state) in states.iter_mut() {
                    if !visible.contains(id) {
                        state.loaded = 0;
                        state.start = 0;
                    }
                }
            });
            m.cover_cache
                .update(|covers| covers.retain(|cover| !released_tasks.contains(&cover.task_id)));
        }
    }

    // First arrival in a column automatically restores its first bounded page.
    // Calls are deduped by `load_more`'s per-list loading flag.
    for list_id in ids {
        if m.list_state
            .get_untracked()
            .get(&list_id)
            .is_some_and(|state| state.loaded == 0 && state.total > 0 && !state.loading)
        {
            leptos::task::spawn_local(async move { load_more(m, list_id).await });
        }
    }
}

/// Enters the single-list workspace and immediately tops up that list with a
/// focused-size page. `set_visible_lists` may also schedule a restore when the
/// list was parked; [`load_more`] deduplicates the two requests via `loading`.
pub fn focus_list(m: AppModel, list_id: i64) {
    m.focused_list.set(Some(list_id));
    set_visible_lists(m, vec![list_id]);
    leptos::task::spawn_local(async move { load_more(m, list_id).await });
}

/// Decides whether an in-flight lazy page may still be applied when it returns.
/// Every guard must hold; scroll invalidation is the only one relaxed for
/// initial-restore pages (a column with no resident cards): their fetch target
/// is fixed at the column head, so a concurrent vertical scroll can never make
/// them stale — dropping them would leave a visible empty column with no
/// re-trigger and starve it under continuous scrolling. Scroll position itself
/// stays correct because `schedule_list_scroll_restore` re-applies the latest
/// remembered position after apply; `graph_unchanged` still requires the
/// resident prefix to be exactly as when the fetch started, so concurrent
/// mutations or a second load filling the column in flight are dropped as before.
pub(super) fn page_apply_allowed(
    lazy_gen_unchanged: bool,
    scroll_gen_unchanged: bool,
    initial_restore: bool,
    graph_unchanged: bool,
) -> bool {
    lazy_gen_unchanged && graph_unchanged && (initial_restore || scroll_gen_unchanged)
}

/// Loads the next page of list `list_id` (scrolling to the end of a column's loaded cards, or a first arrival in a column).
/// Deduped via [`ListLoadState::loading`], bounded by
/// [`MAX_RESIDENT_TASKS`] (evicting another coldest list first — never the one
/// being loaded, to avoid thrash), and stops at list exhaustion. A page is only
/// applied if nothing else changed that list's resident prefix in flight; a
/// stale page would corrupt dense ordering, so it is dropped instead (the user
/// can re-trigger). Initial-restore pages are exempt from scroll invalidation —
/// see [`page_apply_allowed`].
pub async fn load_more(m: AppModel, list_id: i64) {
    let board_id = m.board.get_untracked().map(|b| b.id).unwrap_or(0);
    if board_id == 0 || board_id != m.selected.get_untracked() {
        return;
    }

    let st = match m.list_state.get_untracked().get(&list_id).cloned() {
        Some(st) if !st.loading && ((st.start + st.loaded) as i64) < st.total => st,
        _ => return, // in flight or exhausted.
    };
    let gen = m.lazy_gen.get_untracked();
    let expected_loaded = st.loaded;

    let expected_offset = st.start + st.loaded;
    let page_size = if m.focused_list.get_untracked() == Some(list_id) {
        FOCUSED_LAZY_PAGE_SIZE
    } else {
        LAZY_PAGE_SIZE
    };
    let focused = m.focused_list.get_untracked() == Some(list_id);
    // In focus mode only this one list is resident, so it gets the larger budget
    // ([`resident_budget`]) rather than the shared multi-list cap — there are no
    // other lists to evict to make room.
    let budget = resident_budget(focused);
    let mut limit = page_size.min(st.total - expected_offset as i64);
    if resident_count(m) + limit as usize > budget {
        evict_oldest_list_tasks(m, Some(list_id));
        let room = (budget as i64).saturating_sub(resident_count(m) as i64);
        if room <= 0 {
            if !focused {
                set_status(m, "memory cap reached — load other lists' cards first");
            }
            return;
        }
        limit = limit.min(room);
    }

    // Appending must stay under the filter the resident rows were fetched with.
    // Right after a filter edit they differ until the debounced refetch
    // ([`refilter_board`]) replaces the column, so nothing is appended meanwhile.
    if expected_loaded > 0 && filter_key(current_page_filter(m, list_id).as_ref()) != st.filter_key {
        return;
    }
    let tick = m.card_window_scroll_gen.get_untracked();
    let scroll_gen = m.list_scroll_gen.get_untracked();
    // A page fetched for an empty column restores its first cards (fixed target at the head).
    let initial_restore = expected_loaded == 0;
    m.list_state.update(|s| {
        if let Some(st) = s.get_mut(&list_id) {
            st.loading = true;
            st.pending_start = None;
            st.last_used = tick;
        }
    });
    match fetch_list_page(m, list_id, expected_offset as i64, limit).await {
        (key, Ok(page)) => {
            let apply = page_apply_allowed(
                m.lazy_gen.get_untracked() == gen,
                m.list_scroll_gen.get_untracked() == scroll_gen,
                initial_restore,
                m.selected.get_untracked() == board_id
                    && m.board.get_untracked().is_some_and(|b| {
                        b.id == board_id
                            && b.lists
                                .iter()
                                .find(|l| l.id == list_id)
                                .is_some_and(|l| l.tasks.len() == expected_loaded)
                    }),
            );
            if !apply {
                m.list_state.update(|s| {
                    if let Some(st) = s.get_mut(&list_id) {
                        st.loading = false;
                    }
                });
                crate::board::schedule_card_window_update(m);
                return; // a concurrent mutation touched this list's prefix; drop the stale page.
            }
            let (n, total, task_total) = (page.tasks.len(), page_total(&page), page.task_total);
            m.board.update(move |b| {
                if let Some(b) = b {
                    for l in &mut b.lists {
                        if l.id == list_id {
                            l.tasks.extend(page.tasks);
                            l.task_total = task_total;
                            break;
                        }
                    }
                }
            });
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(&list_id) {
                    st.loaded = expected_loaded + n;
                    st.total = total;
                    st.loading = false;
                    st.last_used = tick;
                    st.filter_key = key;
                    st.counted = true;
                }
            });
            crate::board::schedule_list_scroll_restore(m, list_id);
        }
        (_, Err(e)) => {
            set_status(m, format!("could not load more cards: {e}"));
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(&list_id) {
                    st.loading = false;
                }
            });
        }
    }
}

/// Prepends the page just before a deep resident window (`start > 0`), so
/// scrolling *up* through a list fills in continuously the way scrolling down
/// does via [`load_more`]. The prefix slots were already reserved at their
/// cached/estimated heights, so prepending only swaps skeletons for real rows;
/// the mounted-window indices are shifted in the same tick so nothing jumps.
pub async fn load_prev(m: AppModel, list_id: i64) {
    let board_id = m.board.get_untracked().map(|b| b.id).unwrap_or(0);
    if board_id == 0 || board_id != m.selected.get_untracked() {
        return;
    }
    let st = match m.list_state.get_untracked().get(&list_id).cloned() {
        Some(st) if !st.loading && st.start > 0 => st,
        _ => return,
    };
    let focused = m.focused_list.get_untracked() == Some(list_id);
    let page_size = if focused { FOCUSED_LAZY_PAGE_SIZE } else { LAZY_PAGE_SIZE };
    let budget = resident_budget(focused);
    let mut limit = (page_size as usize).min(st.start);
    if resident_count(m) + limit > budget {
        evict_oldest_list_tasks(m, Some(list_id));
        let room = budget.saturating_sub(resident_count(m));
        if room == 0 {
            return; // leaving the resident page triggers a direct jump instead.
        }
        limit = limit.min(room);
    }
    let offset = st.start - limit;
    if filter_key(current_page_filter(m, list_id).as_ref()) != st.filter_key {
        return; // the filter changed; the debounced refetch replaces this column.
    }
    let gen = m.lazy_gen.get_untracked();
    let scroll_gen = m.list_scroll_gen.get_untracked();
    let tick = m.card_window_scroll_gen.get_untracked();
    m.list_state.update(|s| {
        if let Some(st) = s.get_mut(&list_id) {
            st.loading = true;
            st.last_used = tick;
        }
    });
    let unchanged = |m: AppModel| {
        m.lazy_gen.get_untracked() == gen
            && m.list_scroll_gen.get_untracked() == scroll_gen
            && m.selected.get_untracked() == board_id
            && m.list_state.get_untracked().get(&list_id).is_some_and(|now| now.start == st.start && now.loaded == st.loaded)
    };
    match fetch_list_page(m, list_id, offset as i64, limit as i64).await {
        (key, Ok(page)) if unchanged(m) && key == st.filter_key && page.tasks.len() == limit => {
            let n = page.tasks.len();
            let paging_total = page_total(&page);
            m.board.update(move |b| {
                if let Some(b) = b {
                    if let Some(l) = b.lists.iter_mut().find(|l| l.id == list_id) {
                        l.tasks.splice(0..0, page.tasks.iter().cloned());
                    }
                }
            });
            // Window ranges index resident rows; keep them on the same cards. Grouped
            // rows (or rows from before a filter edit) are not 1:1 with positions, so
            // those just recompute. Backend-filtered rows are positional.
            let grouped = m.card_filter.with_untracked(|f| f.group_field != taskitty_model::GroupField::Off);
            if !grouped && rows_positional(m, list_id) {
                m.card_windows.update(|w| {
                    if let Some(r) = w.get_mut(&list_id) {
                        *r = (r.start + n)..(r.end + n);
                    }
                });
            }
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(&list_id) {
                    st.start = offset;
                    st.loaded += n;
                    st.total = paging_total;
                    st.loading = false;
                    st.last_used = tick;
                }
            });
            crate::board::schedule_card_window_update(m);
        }
        (_, Ok(_)) => {
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(&list_id) {
                    st.loading = false;
                }
            });
            crate::board::schedule_card_window_update(m);
        }
        (_, Err(e)) => {
            set_status(m, format!("could not load earlier cards: {e}"));
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(&list_id) {
                    st.loading = false;
                }
            });
        }
    }
}

/// Replaces a list's bounded resident page with the cards around `start`.
/// This is used for scrollbar jumps: fetching one page at a deep offset is both
/// faster and safer than walking every earlier page into memory.
pub async fn jump_to_list_window(m: AppModel, list_id: i64, start: usize) {
    let board_id = m.board.get_untracked().map(|board| board.id).unwrap_or(0);
    if board_id == 0 || board_id != m.selected.get_untracked() {
        return;
    }
    let st = match m.list_state.get_untracked().get(&list_id).cloned() {
        Some(st) if !st.loading && st.total > 0 => st,
        _ => return,
    };
    let start = start.min(st.total.saturating_sub(1) as usize);
    if start >= st.start && start < st.start.saturating_add(st.loaded) {
        return;
    }
    let gen = m.lazy_gen.get_untracked();
    let limit = LAZY_PAGE_SIZE.min(st.total - start as i64);
    // Keep the current bounded page resident until its replacement arrives.
    // Removing it first changes scrollHeight during the held gesture; the
    // viewport-level skeleton overlay communicates this pending jump without
    // contributing any new flow geometry or resident task memory.
    m.list_state.update(|states| {
        if let Some(state) = states.get_mut(&list_id) {
            state.loading = true;
            state.pending_start = Some(start);
        }
    });
    crate::board::schedule_list_scroll_restore(m, list_id);
    let scroll_gen = m.list_scroll_gen.get_untracked();
    match fetch_list_page(m, list_id, start as i64, limit).await {
        (key, Ok(page))
            if m.lazy_gen.get_untracked() == gen
                && m.selected.get_untracked() == board_id
                && m.list_scroll_gen.get_untracked() == scroll_gen =>
        {
            apply_list_window(m, list_id, start, page, key);
        }
        (_, Ok(_)) => {
            m.list_state.update(|states| {
                if let Some(state) = states.get_mut(&list_id) {
                    state.loading = false;
                    state.pending_start = None;
                }
            });
            crate::board::schedule_card_window_update(m);
        }
        (_, Err(error)) => {
            set_status(m, format!("could not jump to visible cards: {error}"));
            m.list_state.update(|states| {
                if let Some(state) = states.get_mut(&list_id) {
                    state.loading = false;
                    state.pending_start = None;
                }
            });
        }
    }
}

/// Patches the resident graph in place with one authoritative card row: it is
/// replaced wherever it lives and moved to its dense position within its list —
/// but only while that position stays inside the resident window (a row from an
/// evicted tail must not be grafted into a prefix). Bumps
/// [`AppModel::board_gen`] only when content actually changed, so the parity
/// wrapper rebuilds columns on real changes only.
pub fn sync_task_local(m: AppModel, t: Task) {
    let before = m.board.get_untracked(); // bounded clone (≤ MAX_RESIDENT_TASKS cards).
    let in_window = m
        .list_state
        .get_untracked()
        .get(&t.list_id)
        .map(|st| {
            let position = t.position as usize;
            position >= st.start && position < st.start.saturating_add(st.loaded)
        })
        .unwrap_or(false);
    m.board.update(move |b| {
        if let Some(b) = b {
            for l in &mut b.lists {
                if let Some(p) = l.tasks.iter().position(|x| x.id == t.id) {
                    l.tasks.remove(p);
                }
            }
            // The card is only re-inserted when it belongs to a resident window;
            // otherwise its authoritative row lives solely in the detail cache.
            if in_window {
                if let Some(l) = b.lists.iter_mut().find(|l| l.id == t.list_id) {
                    let start = m
                        .list_state
                        .get_untracked()
                        .get(&t.list_id)
                        .map(|state| state.start)
                        .unwrap_or(0);
                    let idx = (t.position as usize)
                        .saturating_sub(start)
                        .min(l.tasks.len());
                    l.tasks.insert(idx, t);
                }
            } else {
                // `t` was moved into the closure — drop it explicitly.
                drop(t);
            }
        }
    });
    if m.board.get_untracked() != before {
        m.board_gen.update(|g| *g = g.wrapping_add(1));
    }
}

/// Removes one card from the resident graph and shared detail cache (after a delete).
pub fn remove_task_local(m: AppModel, task_id: i64) {
    let before = m.board.get_untracked();
    m.board.update(|b| {
        if let Some(b) = b {
            for l in &mut b.lists {
                while let Some(p) = l.tasks.iter().position(|x| x.id == task_id) {
                    l.tasks.remove(p);
                }
            }
        }
    });
    m.task_details.update(|d| {
        d.remove(&task_id);
    });
    if m.board.get_untracked() != before {
        m.board_gen.update(|g| *g = g.wrapping_add(1));
    }
}

/// Reconciles a card-level mutation that may move the card (workflow routing:
/// done/doing/on-hold toggles, moves): refetches the authoritative row + detail
/// cache entry, patches the resident graph, then refetches only the affected
/// lists' prefixes (source and destination). Bounded — never loads unloaded tails.
pub async fn reconcile_task(m: AppModel, task_id: i64) {
    // Where the card currently sits in the resident graph (may be evicted → None).
    let old_list = m.board.get_untracked().and_then(|b| {
        b.lists
            .iter()
            .find_map(|l| l.tasks.iter().find(|t| t.id == task_id).map(|_| l.id))
    });
    match crate::ipc::task_detail(task_id).await {
        Ok(t) => {
            let new_list = t.list_id;
            m.task_details.update(|d| {
                d.insert(task_id, t.clone());
            });
            // If the card now sits exactly at dense index `loaded` (e.g. an append to a fully resident list), grow that window by one so the prefix refetch below includes it. Deeper tails stay on disk until paged in.
            if let Some(st) = m.list_state.get_untracked().get(&new_list).cloned() {
                if (st.start + st.loaded) as i64 == t.position && !st.loading {
                    m.list_state.update(|s| {
                        if let Some(st) = s.get_mut(&new_list) {
                            st.loaded = (st.loaded + 1).min(st.total as usize);
                        }
                    });
                }
            }
            sync_task_local(m, t);
            // Refresh the affected lists' prefixes exactly once each (a card that
            // stays in its list affects only that one).
            let affected = if old_list == Some(new_list) {
                vec![new_list]
            } else {
                [old_list, Some(new_list)].into_iter().flatten().collect()
            };
            for id in affected {
                refresh_one_list(m, id).await;
            }
        }
        Err(e) => set_status(m, format!("could not reconcile card: {e}")),
    }
}

/// Shared detail-attachment path for non-structural mutations (scalar saves,
/// comments, checklists, tags, attachments, covers): refetches the one
/// authoritative row and patches resident graph + shared cache in place. Does
/// not touch list prefixes or totals — use [`reconcile_task`] for mutations
/// that may move cards across lists.
pub async fn refresh_task_details(m: AppModel, task_id: i64) {
    match crate::ipc::task_detail(task_id).await {
        Ok(t) => {
            m.task_details.update(|d| {
                d.insert(task_id, t.clone());
            });
            sync_task_local(m, t);
        }
        Err(e) => set_status(m, format!("could not refresh card: {e}")),
    }
}

/// Looks up a card row by id: resident board graph first, then the shared
/// detail cache.
pub fn find_resident_or_cached(m: AppModel, task_id: i64) -> Option<Task> {
    let from_board = m.board.get_untracked().and_then(|b| {
        b.lists
            .iter()
            .find_map(|l| l.tasks.iter().find(|t| t.id == task_id).cloned())
    });
    from_board.or_else(|| m.task_details.get_untracked().get(&task_id).cloned())
}

/// Ensures a full row for `task_id` exists (fetching into the shared detail
/// cache when absent/evicted) — the single path used by editor/detail opens and
/// the detached comments surface. Concurrent fetches for the same id are deduped
/// via [`AppModel::detail_loading`]; reactive surfaces re-read the cache once
/// the in-flight write lands.
pub async fn ensure_detail(m: AppModel, task_id: i64) {
    if find_resident_or_cached(m, task_id).is_some() {
        return;
    } // resident or cached.
    if m.detail_loading.get_untracked().contains(&task_id) {
        return;
    } // a concurrent fetch will republish via the cache.
    m.detail_loading.update(|v| v.push(task_id));
    match crate::ipc::task_detail(task_id).await {
        Ok(t) => m.task_details.update(|d| {
            d.insert(task_id, t);
        }),
        Err(e) => set_status(m, format!("could not load card details: {e}")),
    }
    m.detail_loading.update(|v| v.retain(|x| *x != task_id));
}

/// Drop any cached cover for a task (after its cover or attachments change) so the next render refetches it.
pub fn invalidate_cover(m: AppModel, task_id: i64) {
    m.cover_cache.update(|c| c.retain(|e| e.task_id != task_id));
}

/// Returns a cached cover data URL for `task_id` if present (`Some("")` = fetched, no usable image).
/// Tracked read: reactive consumers (card/report cover blocks) re-render when the cache changes.
pub fn cover_cached(m: AppModel, task_id: i64) -> Option<String> {
    m.cover_cache
        .get()
        .iter()
        .find(|e| e.task_id == task_id)
        .map(|e| e.url.clone())
}

/// Fetches a card's cover (when not already cached — including the "no image"
/// sentinel) into the bounded most-recent cache. Covers stay separate lazy
/// assets, never embedded in card rows.
pub async fn load_card_cover(m: AppModel, task_id: i64) {
    if m.cover_cache
        .get_untracked()
        .iter()
        .any(|e| e.task_id == task_id)
    {
        return;
    } // cached (possibly the no-image sentinel).
    match crate::ipc::card_cover(task_id).await {
        Ok(Some(attachment)) => {
            let url = attachment
                .file
                .as_deref()
                .and_then(crate::board::cover_image_data_url)
                .unwrap_or_default();
            store_cover(m, task_id, url);
        }
        Ok(None) => store_cover(m, task_id, String::new()), // sentinel: fetched but no usable image.
        Err(e) => set_status(m, format!("could not load card cover: {e}")),
    }
}

pub(super) fn store_cover(m: AppModel, task_id: i64, url: String) {
    m.cover_cache.update(|c| {
        c.retain(|e| e.task_id != task_id);
        c.insert(0, CoverEntry { task_id, url }); // most recent first.
        if c.len() > COVER_CACHE_CAP {
            c.truncate(COVER_CACHE_CAP);
        }
    });
    // A cover image changes the card's rendered height; re-measure so windowed spacers stay true.
    crate::board::schedule_card_window_update(m);
}

pub async fn commit_rename_board(m: AppModel, id: i64) {
    let name = m.rename_text.get().trim().to_string();
    m.rename_target.set(None);
    let unchanged = m
        .boards
        .get()
        .iter()
        .find(|b| b.id == id)
        .map(|b| b.name.clone())
        == Some(name.clone());
    if name.is_empty() || unchanged {
        return;
    }
    match crate::ipc::rename_board(id, name).await {
        Ok(()) => {
            let _ = refresh_boards(m).await;
        }
        Err(e) => set_status(m, format!("could not rename board: {e}")),
    }
}

/// Opens the editor modal for `task`, initialising the field signals.
pub fn open_editor(m: AppModel, t: Task) {
    // Card 282: tag removals belong to the open editing session of one card.
    // Re-opening the same card (a nested mutation refreshed the modal) keeps
    // them so the following "Save changes" cannot re-add a tag the user just
    // removed; a session for another card starts clean.
    if m.editing.get_untracked().map(|prev| prev.id) != Some(t.id) {
        m.edit_dismissed_tag_ids.set(Vec::new());
        m.edit_tags_open.set(false);
        m.edit_members_open.set(false);
        m.edit_milestones_open.set(false);
        m.edit_estimate_open.set(false);
    }
    let names = tk_names(&m);
    m.edit_title.set(crate::markdown::display_mentions(&t.name, &names));
    m.edit_desc.set(crate::markdown::display_mentions(&t.description.clone().unwrap_or_default(), &names));
    m.edit_due.set(due_to_local_input(&t));
    m.edit_start.set(start_to_local_input(&t));
    m.edit_done.set(t.done);
    m.edit_doing.set(t.doing);
    m.edit_onhold.set(t.on_hold);
    m.edit_released.set(t.released);
    m.new_checklist_text.set(String::new());
    m.new_todo_text.set(String::new());
    m.editing.set(Some(t));
    // Change the key only after storing the fresh snapshot.
    m.editor_gen.update(|g| *g = g.wrapping_add(1));
}

/// Re-syncs the modal with a fresh row for task `id` after mutations — from the
/// resident graph or shared detail cache; if the card is not resident at all
/// (evicted tail) it is fetched first so field edits never clobber concurrent saves.
pub async fn reopen_editor(m: AppModel, id: i64) {
    let t = match find_resident_or_cached(m, id) {
        Some(t) => t,
        None => {
            ensure_detail(m, id).await;
            match find_resident_or_cached(m, id) {
                Some(t) => t,
                None => {
                    set_status(m, "could not refresh this card".to_string());
                    return;
                }
            }
        }
    };
    // Card 305: the re-open replaces the modal DOM, which resets its scroll
    // offset. Carry the offset over and restore it once the new modal is
    // mounted (Leptos flushes before the next frame).
    let scroll_top = editor_scroll_element().map(|el| el.scroll_top());
    open_editor(m, t);
    if let (Some(top), Some(window)) = (scroll_top.filter(|top| *top > 0), web_sys::window()) {
        let frame = Closure::once(move |_ts: f64| {
            if let Some(el) = editor_scroll_element() {
                el.set_scroll_top(top);
            }
        });
        let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
        frame.forget();
    }
}

/// The task editor's scroll container, while the modal is open.
pub(super) fn editor_scroll_element() -> Option<web_sys::Element> {
    web_sys::window()?.document()?.query_selector(".overlay > .editor").ok().flatten()
}
