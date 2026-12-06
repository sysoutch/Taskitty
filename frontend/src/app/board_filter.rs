//! Board filter and list search on paged lists (task 348).
//!
//! The board holds only a bounded page window per list. A search that looked
//! at resident cards only missed every match further down a list, showed
//! wrong counts, and with a loose query kept paging the list in while hunting
//! for more matches until the resident cap ("memory cap reached") stopped it.
//!
//! Instead every page is requested *with* its column's [`PageFilter`] (board
//! filter + that column's own search). The backend pages only the matching
//! cards, totals count matches, and resident rows stay 1:1 with (filtered)
//! positions — so windowing, spacers, jumps and the resident cap work exactly
//! as they do without a filter. When the filter changes, the affected columns
//! are refetched once the typing settles ([`REFILTER_DEBOUNCE_MS`]).

use super::*;
use taskitty_model::{List, PageFilter};

/// Quiet time after the last keystroke / filter click before columns refetch.
const REFILTER_DEBOUNCE_MS: i32 = 220;

/// The page filter of column `list_id`: the board filter, plus the column's
/// own search when that column is the one in list-search mode.
pub fn page_filter_for(
    filter: &crate::board::CardFilter,
    search_target: Option<i64>,
    queries: &HashMap<i64, String>,
    list_id: i64,
) -> Option<PageFilter> {
    let list_query = (search_target == Some(list_id))
        .then(|| queries.get(&list_id).map(String::as_str))
        .flatten();
    PageFilter::for_list(filter, list_query)
}

/// [`page_filter_for`] with the model's current filter state (untracked).
pub fn current_page_filter(m: AppModel, list_id: i64) -> Option<PageFilter> {
    let target = m.list_search_target.get_untracked();
    m.card_filter.with_untracked(|f| {
        m.list_search_query
            .with_untracked(|queries| page_filter_for(f, target, queries, list_id))
    })
}

/// [`current_page_filter`], tracked (for reactive views).
pub fn current_page_filter_tracked(m: AppModel, list_id: i64) -> Option<PageFilter> {
    let target = m.list_search_target.get();
    m.card_filter
        .with(|f| m.list_search_query.with(|queries| page_filter_for(f, target, queries, list_id)))
}

/// FNV-1a over a string: deterministic across runs (no random hasher seed).
fn fnv1a(text: &str) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    text.bytes()
        .fold(OFFSET, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(PRIME))
}

/// Fingerprint of a page filter. `0` means "unfiltered"; a real filter never
/// hashes to `0`, so the two can never be confused.
pub fn filter_key(filter: Option<&PageFilter>) -> u64 {
    match filter {
        None => 0,
        Some(f) => fnv1a(&serde_json::to_string(f).unwrap_or_default()) | 1,
    }
}

/// The paging total of a fetched page: the matching cards under a filter,
/// otherwise every card of the list.
pub fn page_total(page: &List) -> i64 {
    page.match_total.unwrap_or(page.task_total)
}

/// Fetches one page of `list_id` with the column's current filter. Returns the
/// filter key the page belongs to together with the result.
pub async fn fetch_list_page(m: AppModel, list_id: i64, offset: i64, limit: i64) -> (u64, Result<List, String>) {
    let filter = current_page_filter(m, list_id);
    let key = filter_key(filter.as_ref());
    (key, crate::ipc::list_page(list_id, offset, limit, filter.as_ref()).await)
}

/// Whether `list_id`'s resident rows and total were fetched under the filter
/// now in effect — then row index == (filtered) position, and the scroller may
/// treat the column exactly like an unfiltered one. False only in the short
/// gap between a filter change and its refetch.
pub fn rows_positional(m: AppModel, list_id: i64) -> bool {
    let want = filter_key(current_page_filter(m, list_id).as_ref());
    m.list_state
        .with_untracked(|states| states.get(&list_id).map_or(want == 0, |st| st.filter_key == want))
}

/// [`rows_positional`], tracked (for reactive views).
pub fn rows_positional_tracked(m: AppModel, list_id: i64) -> bool {
    let want = filter_key(current_page_filter_tracked(m, list_id).as_ref());
    m.list_state
        .with(|states| states.get(&list_id).map_or(want == 0, |st| st.filter_key == want))
}

/// Number of cards column `list_id` shows under the current filter, once the
/// backend has counted them (`None` while that count is still on its way).
pub fn column_match_count_tracked(m: AppModel, list_id: i64) -> Option<i64> {
    let want = filter_key(current_page_filter_tracked(m, list_id).as_ref());
    m.list_state.with(|states| {
        states
            .get(&list_id)
            .filter(|st| st.counted && st.filter_key == want)
            .map(|st| st.total)
    })
}

/// Fingerprint of everything that decides which cards the columns show: the
/// board filter's row sections plus the list-search target and its query.
fn filter_signature_tracked(m: AppModel) -> u64 {
    let target = m.list_search_target.get();
    let query = target
        .and_then(|lid| m.list_search_query.with(|queries| queries.get(&lid).cloned()))
        .unwrap_or_default();
    let board = m.card_filter.with(|f| PageFilter::for_list(f, None));
    fnv1a(&format!(
        "{}|{target:?}|{}",
        filter_key(board.as_ref()),
        query.trim()
    ))
}

/// Refetches the columns whenever the filter or a list search changes, after
/// [`REFILTER_DEBOUNCE_MS`] of quiet so a typed query costs one refetch, not
/// one per keystroke. Until then the resident rows are narrowed client-side,
/// so typing still feels instant.
pub fn watch_filter_changes(m: AppModel) {
    let debounce = StoredValue::new(0u32);
    Effect::new(move |previous: Option<u64>| {
        let signature = filter_signature_tracked(m);
        if previous.is_some_and(|p| p != signature) {
            debounce.update_value(|tick| *tick = tick.wrapping_add(1));
            let tick = debounce.get_value();
            if let Some(window) = web_sys::window() {
                let callback = Closure::once_into_js(move || {
                    if debounce.get_value() == tick {
                        leptos::task::spawn_local(async move { refilter_board(m).await });
                    }
                });
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    callback.unchecked_ref(),
                    REFILTER_DEBOUNCE_MS,
                );
            }
        }
        signature
    });
}

/// Brings every column whose rows were fetched under another filter in line
/// with the current one: its rows are dropped and the column scrolls to the
/// top; visible columns fetch their first matching page right away, the rest
/// only fetch their match count (no card rows), so the badges are right
/// everywhere while memory stays bounded to the visible pages.
pub async fn refilter_board(m: AppModel) {
    let Some(board) = m.board.get_untracked() else { return };
    if board.id != m.selected.get_untracked() {
        return; // a board switch is still loading; it fetches with the current filter itself.
    }
    // (list id, unfiltered total, wanted filter key, wanted filter)
    let stale: Vec<(i64, i64, u64, Option<PageFilter>)> = board
        .lists
        .iter()
        .filter_map(|l| {
            let filter = current_page_filter(m, l.id);
            let want = filter_key(filter.as_ref());
            let have = m.list_state.with_untracked(|s| s.get(&l.id).map(|st| st.filter_key));
            (have != Some(want)).then_some((l.id, l.task_total, want, filter))
        })
        .collect();
    if stale.is_empty() {
        return;
    }
    // Supersede in-flight pages: they belong to the previous filter.
    m.lazy_gen.update(|g| *g = g.wrapping_add(1));
    let gen = m.lazy_gen.get_untracked();
    let visible = m.visible_lists.get_untracked();
    let ids: HashSet<i64> = stale.iter().map(|(id, ..)| *id).collect();

    m.board.update(|b| {
        if let Some(b) = b {
            for l in b.lists.iter_mut().filter(|l| ids.contains(&l.id)) {
                l.tasks.clear();
            }
        }
    });
    m.list_state.update(|states| {
        for (id, task_total, want, _) in &stale {
            let entry = states.entry(*id).or_insert(ListLoadState {
                total: 0,
                loaded: 0,
                start: 0,
                loading: false,
                pending_start: None,
                last_used: gen,
                filter_key: 0,
                counted: false,
            });
            // The unfiltered total is an upper bound until the count arrives.
            entry.total = *task_total;
            entry.loaded = 0;
            entry.start = 0;
            entry.pending_start = None;
            entry.loading = visible.contains(id);
            entry.filter_key = *want;
            // Without a filter the unfiltered total *is* the count.
            entry.counted = *want == 0;
        }
    });
    // A new result set starts at its top.
    m.card_windows.update(|w| w.retain(|id, _| !ids.contains(id)));
    m.list_scroll_positions.update(|p| p.retain(|id, _| !ids.contains(id)));
    m.list_scroll_progress.update(|p| p.retain(|id, _| !ids.contains(id)));
    // A column pinned to its bottom would jump straight back to the end.
    m.list_scroll_pinned.update(|p| p.retain(|id| !ids.contains(id)));
    for id in ids.iter().filter(|id| visible.contains(id)) {
        if let Some(scroller) = crate::board::current_cards_scroller(*id) {
            scroller.set_scroll_top(0);
        }
    }

    let still_current = |m: AppModel| {
        m.lazy_gen.get_untracked() == gen && m.selected.get_untracked() == board.id
    };
    // Visible columns first: their first matching page.
    for (lid, _, want, filter) in stale.iter().filter(|(id, ..)| visible.contains(id)) {
        let limit = if m.focused_list.get_untracked() == Some(*lid) {
            FOCUSED_LAZY_PAGE_SIZE
        } else {
            LAZY_PAGE_SIZE
        };
        let result = crate::ipc::list_page(*lid, 0, limit, filter.as_ref()).await;
        if !still_current(m) {
            return; // a newer filter or board owns the columns now.
        }
        match result {
            Ok(page) => apply_list_window(m, *lid, 0, page, *want),
            Err(e) => {
                set_status(m, format!("could not filter list: {e}"));
                m.list_state.update(|s| {
                    if let Some(st) = s.get_mut(lid) {
                        st.loading = false;
                    }
                });
            }
        }
    }
    // Then the match counts of the columns off screen (no card rows fetched).
    for (lid, _, want, filter) in stale.iter().filter(|(id, want, ..)| !visible.contains(id) && *want != 0) {
        let _ = want;
        let result = crate::ipc::list_page(*lid, 0, 0, filter.as_ref()).await;
        if !still_current(m) {
            return;
        }
        if let Ok(page) = result {
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(lid) {
                    if st.filter_key == *want && st.loaded == 0 {
                        st.total = page_total(&page);
                        st.counted = true;
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::CardFilter;

    #[test]
    fn unfiltered_key_is_zero_and_filters_never_hash_to_zero() {
        assert_eq!(filter_key(None), 0);
        let f = PageFilter::for_list(&CardFilter { search_query: "a".into(), ..Default::default() }, None);
        assert_ne!(filter_key(f.as_ref()), 0);
    }

    #[test]
    fn filter_key_follows_the_query() {
        let key = |q: &str| filter_key(PageFilter::for_list(&CardFilter { search_query: q.into(), ..Default::default() }, None).as_ref());
        assert_eq!(key("login"), key("login"));
        assert_eq!(key("login"), key("  login "), "surrounding spaces do not change the result set");
        assert_ne!(key("login"), key("logout"));
    }

    #[test]
    fn list_search_applies_to_its_own_column_only() {
        let mut queries = HashMap::new();
        queries.insert(7, "bug".to_string());
        let board = CardFilter::default();
        assert!(page_filter_for(&board, Some(7), &queries, 7).is_some());
        assert!(page_filter_for(&board, Some(7), &queries, 8).is_none());
        assert!(page_filter_for(&board, None, &queries, 7).is_none(), "a closed list search filters nothing");
    }

    #[test]
    fn page_total_prefers_the_match_count() {
        let plain = List { task_total: 40, ..Default::default() };
        assert_eq!(page_total(&plain), 40);
        let filtered = List { task_total: 40, match_total: Some(3), ..Default::default() };
        assert_eq!(page_total(&filtered), 3);
    }
}
