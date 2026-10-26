//! Pointer drag and drop for cards and lists, board panning, optimistic moves.

use super::*;

pub(super) const TASK_DRAG_TYPE: &str = "application/x-taskitty-task";
pub(super) const LIST_DRAG_TYPE: &str = "application/x-taskitty-list";

/// Browser drag state is the durable source during a native drag.  Signals make
/// the UI reactive, but WebView can rebuild a source node while a drag is in
/// flight, so every drop also reads the `DataTransfer` payload.
pub(super) fn drag_id(ev: &web_sys::DragEvent, mime: &str) -> Option<i64> {
    ev.data_transfer()?
        .get_data(mime)
        .ok()?
        .trim()
        .parse::<i64>()
        .ok()
}

pub(super) fn dragged_task_id(ev: &web_sys::DragEvent, m: AppModel) -> Option<i64> {
    drag_id(ev, TASK_DRAG_TYPE).or_else(|| m.dragging_task.get_untracked())
}

pub(super) fn dragged_list_id(ev: &web_sys::DragEvent, m: AppModel) -> Option<i64> {
    drag_id(ev, LIST_DRAG_TYPE).or_else(|| m.dragging_list.get_untracked())
}

pub(super) fn has_task_or_list_drag(ev: &web_sys::DragEvent, m: AppModel) -> bool {
    dragged_task_id(ev, m).is_some() || dragged_list_id(ev, m).is_some()
}

pub(super) fn element_id(element: &web_sys::Element, selector: &str, attr: &str) -> Option<i64> {
    element
        .closest(selector)
        .ok()
        .flatten()?
        .get_attribute(attr)?
        .parse()
        .ok()
}

pub(super) fn pointer_target(x: i32, y: i32) -> Option<web_sys::Element> {
    web_sys::window()?
        .document()?
        .element_from_point(x as f32, y as f32)
}

/// How long a hovered sidebar board stays active after the pointer leaves its row, so a drag
/// can cross the gap onto the floating list picker without the overlay unmounting mid-approach.
pub(super) const BOARD_HOVER_GRACE: std::time::Duration = std::time::Duration::from_millis(250);

/// Promotes a held pointer to a drag after a small threshold and scrolls the
/// board while it is near an edge. This replaces unreliable physical HTML5 DnD
/// initiation in WebView2 while retaining the same move flows on release.
pub fn pointer_drag_move(m: AppModel, x: i32, y: i32, primary_button_down: bool) {
    // A release outside the WebView does not dispatch pointerup to the app.
    // The first move back inside has no primary button held; discard every
    // pending pan/drag before it can use stale coordinates to scroll again.
    if !primary_button_down {
        if m.list_scroll_drag.get_untracked().is_some()
            || m.board_pan.get_untracked().is_some()
            || m.pointer_drag.get_untracked().is_some()
        {
            pointer_drag_cancel(m);
        }
        return;
    }
    if let Some((list_id, pointer_id, _last_y, grab_offset)) = m.list_scroll_drag.get_untracked() {
        m.list_scroll_drag
            .set(Some((list_id, pointer_id, y, grab_offset)));
        set_list_scroll_from_pointer(m, list_id, y, grab_offset, true);
        schedule_card_window_update(m);
        return;
    }
    if let Some((start_x, start_scroll_left, max_left)) = m.board_pan.get_untracked() {
        if let Some(viewport) = m.board_pan_viewport.get_untracked() {
            viewport.set_scroll_left((start_scroll_left - (x - start_x)).clamp(0, max_left));
        }
        return;
    }
    let Some((start_x, start_y)) = m.pointer_drag_origin.get_untracked() else {
        return;
    };
    let Some(kind) = m.pointer_drag.get_untracked() else {
        return;
    };
    if m.dragging_task.get_untracked().is_none()
        && m.dragging_list.get_untracked().is_none()
        && m.dragging_board.get_untracked().is_none()
        && (x - start_x).abs() + (y - start_y).abs() >= 8
    {
        match kind {
            PointerDrag::Task(id) => m.dragging_task.set(Some(id)),
            PointerDrag::List(id) => m.dragging_list.set(Some(id)),
            PointerDrag::Board(id) => m.dragging_board.set(Some(id)),
        }
    }
    if m.dragging_task.get_untracked().is_none()
        && m.dragging_list.get_untracked().is_none()
        && m.dragging_board.get_untracked().is_none()
    {
        return;
    }
    m.pointer_drag_position.set(Some((x, y)));
    if let Some(target) = pointer_target(x, y) {
        m.drag_hover_task
            .set(element_id(&target, ".card", "data-task-id"));
        m.drag_hover_list
            .set(element_id(&target, ".list", "data-list-id"));
        // While the pointer is over the cross-board list picker itself, keep the
        // hovered board sticky so the overlay stays open and can receive the drop.
        match element_id(&target, ".board-row", "data-board-id") {
            Some(board_id) => {
                m.drag_hover_match_at.set(now_ms());
                m.drag_hover_board.set(Some(board_id));
            }
            None if target
                .closest(".task-move-overlay")
                .ok()
                .flatten()
                .is_some() =>
            {
                m.drag_hover_match_at.set(now_ms());
            }
            // Grace period: keep the hovered board (and its overlay) briefly after the
            // pointer leaves the row so a drag can cross the gap onto the panel without
            // it unmounting mid-approach.
            None if m.drag_hover_board.get_untracked().is_some()
                && std::time::Duration::from_millis(
                    now_ms().saturating_sub(m.drag_hover_match_at.get_untracked()),
                ) <= BOARD_HOVER_GRACE => {}
            None => m.drag_hover_board.set(None),
        }
    }
    // Sidebar reordering has no horizontal viewport to edge-scroll; the sidebar
    // itself scrolls natively while the pointer stays inside it.
    if matches!(kind, PointerDrag::Board(_)) {
        return;
    }
    let Some(viewport) = current_lists_viewport() else {
        return;
    };
    let rect = viewport.get_bounding_client_rect();
    let edge = 96.0;
    if (x as f64) < rect.left() + edge {
        viewport.set_scroll_left((viewport.scroll_left() - 28).max(0));
    } else if (x as f64) > rect.right() - edge {
        let max_left = (viewport.scroll_width() - viewport.client_width()).max(0);
        viewport.set_scroll_left((viewport.scroll_left() + 28).min(max_left));
    }
}

pub fn pointer_drag_cancel(m: AppModel) {
    m.list_scroll_drag.set(None);
    m.active_list_scroll.set(None);
    m.pointer_drag.set(None);
    m.pointer_drag_origin.set(None);
    m.dragging_task.set(None);
    m.dragging_list.set(None);
    m.dragging_board.set(None);
    m.pointer_drag_position.set(None);
    m.drag_hover_task.set(None);
    m.drag_hover_list.set(None);
    m.drag_hover_board.set(None);
    m.board_pan.set(None);
    m.board_pan_viewport.set(None);
}

/// Start grab-to-pan only from empty board canvas. Card/list controls retain
/// their own pointer gestures and never accidentally pan the whole board.
pub(super) fn begin_board_pan(m: AppModel, ev: &web_sys::PointerEvent) {
    if ev.button() != 0 {
        return;
    }
    let Some(target) = ev
        .target()
        .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };
    if target
        .closest(
            ".card, .list-drag-handle, .cards-scrollbar, input, button, summary, .context-menu",
        )
        .ok()
        .flatten()
        .is_some()
    {
        return;
    }
    let Some(viewport) = ev
        .current_target()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let max_left = (viewport.scroll_width() - viewport.client_width()).max(0);
    m.board_pan_viewport.set(Some(viewport.clone()));
    m.board_pan
        .set(Some((ev.client_x(), viewport.scroll_left(), max_left)));
}

/// A pointer-following label makes the operation legible before persistence
/// returns, rather than leaving the source card/list to fade in place.
pub fn DragGhost(m: AppModel) -> impl IntoView {
    move || {
        let Some((x, y)) = m.pointer_drag_position.get() else {
            return view! {}.into_any();
        };
        let label = if let Some(id) = m.dragging_task.get() {
            m.board
                .get()
                .and_then(|board| {
                    board
                        .lists
                        .into_iter()
                        .flat_map(|list| list.tasks)
                        .find(|task| task.id == id)
                        .map(|task| task.name)
                })
                .unwrap_or_else(|| "Moving task".to_string())
        } else if let Some(id) = m.dragging_list.get() {
            m.board
                .get()
                .and_then(|board| {
                    board
                        .lists
                        .into_iter()
                        .find(|list| list.id == id)
                        .map(|list| list.name)
                })
                .unwrap_or_else(|| "Moving list".to_string())
        } else if let Some(id) = m.dragging_board.get() {
            m.boards
                .get()
                .into_iter()
                .find(|board| board.id == id)
                .map(|board| board.name)
                .unwrap_or_else(|| "Moving board".to_string())
        } else {
            return view! {}.into_any();
        };
        let style = format!("left:{}px;top:{}px", x + 14, y + 14);
        view! { <div class="drag-ghost" style=style>{label}</div> }.into_any()
    }
}

/// Cross-board move flow for drops on the sidebar list picker overlay. The
/// destination board is not (necessarily) open, so both the sidebar summaries
/// and the currently open board are refreshed from the backend afterwards.
pub(super) async fn cross_board_task_move(m: AppModel, task_id: i64, list_id: i64, board_id: Option<i64>) {
    m.dragging_task.set(None);
    match crate::ipc::move_task(task_id, list_id, None).await {
        Ok(()) => {
            let _ = refresh_boards(m.clone()).await; // card counts change on both boards
            refresh_board(m.clone()).await; // re-sync the open board's columns
            set_status(m, "Task moved to board");
            // Offer a "Go there…" jump to the card's new home (card 110). Set after
            // `set_status` because any fresh status clears a pending action.
            if let Some(board_id) = board_id {
                m.move_notice
                    .set(Some(crate::app::MoveNotice { board_id, list_id }));
            }
        }
        Err(e) => {
            let _ = refresh_boards(m.clone()).await;
            refresh_board(m).await;
            set_status(m, format!("could not move task: {e}"));
        }
    }
}

/// While a card is dragged over a sidebar board row, floats that board's lists
/// next to the row. Releasing on one of them moves the card into that list —
/// the cross-board counterpart of dropping a list header onto a board row.
pub fn TaskMoveOverlay(m: AppModel) -> impl IntoView {
    // `(board_id, lists)` fetched for the hovered board; `None` until first fetch.
    let fetched = RwSignal::new(None);
    create_effect(move |_| {
        if m.dragging_task.get().is_none() {
            // Drag ended: drop the cache so the next drag reads fresh layout data.
            if fetched.try_with(|f| f.is_some()).unwrap_or(false) {
                fetched.set(None);
            }
            return;
        }
        let Some(board_id) = m.drag_hover_board.get() else {
            return;
        };
        if fetched
            .try_with(|f| f.as_ref().is_some_and(|(b, _)| *b == board_id))
            .unwrap_or(false)
        {
            return; // already have this board's lists for the current drag
        }
        let m2 = m.clone();
        leptos::task::spawn_local(async move {
            match crate::ipc::board_lists(board_id).await {
                Ok(board) => {
                    // Apply only if the pointer still hovers this board mid-drag.
                    if m2.dragging_task.get_untracked().is_some()
                        && m2.drag_hover_board.get_untracked() == Some(board_id)
                    {
                        fetched.set(Some((board_id, board.lists)));
                    }
                }
                Err(_) => {} // transient failure: the overlay simply shows no rows yet
            }
        });
    });
    move || {
        let Some(board_id) = m.drag_hover_board.get() else {
            return view! {}.into_any();
        };
        if m.dragging_task.get().is_none() {
            return view! {}.into_any();
        }
        // Anchor the panel to the right of the hovered sidebar row so it never
        // sits under the pointer (which would break board-row hover hit-testing).
        let mut anchor: Option<(f64, f64)> = None;
        if let Some(nodes) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.query_selector_all(".boards .board-row").ok())
        {
            for index in 0..nodes.length() {
                let Some(node) = nodes.item(index) else {
                    continue;
                };
                let Ok(row) = node.dyn_into::<web_sys::Element>() else {
                    continue;
                };
                if row.get_attribute("data-board-id").as_deref() == Some(&board_id.to_string()) {
                    let rect = row.get_bounding_client_rect();
                    anchor = Some((rect.right(), rect.top()));
                    break;
                }
            }
        }
        let (right, top) = anchor.unwrap_or((240.0, 120.0));
        let list_count = fetched.with(|f| f.as_ref().map(|(_, lists)| lists.len()).unwrap_or(0));
        let est_height = (64.0 + list_count as f64 * 34.0).min(380.0);
        let inner_h = web_sys::window()
            .and_then(|w| w.inner_height().ok())
            .and_then(|v| v.as_f64())
            .unwrap_or(900.0);
        let left = (right + 10.0).max(8.0);
        let top = (top - 6.0).clamp(8.0, (inner_h - est_height - 8.0).max(8.0));
        let style = format!("left:{left}px;top:{top}px");
        let board_name = m
            .boards
            .get()
            .into_iter()
            .find(|b| b.id == board_id)
            .map(|b| b.name);
        view! {
            <div class="task-move-overlay" style=style data-board-id=board_id.to_string()>
                <span class="eyebrow">{"Move task to"}</span>
                <strong>{board_name.unwrap_or_else(|| format!("Board {board_id}"))}</strong>
                { move || if fetched.get().filter(|(b, _)| *b == board_id).is_none() {
                    view! { <span class="muted small task-move-loading">{"Loading lists…"}</span> }.into_any()
                } else {
                    let lists = fetched.get().and_then(|(b, lists)| (b == board_id).then_some(lists)).unwrap_or_default();
                    if lists.is_empty() {
                        view! { <span class="muted small task-move-loading">{"This board has no lists"}</span> }.into_any()
                    } else {
                        let rows = lists.into_iter().map(|l| {
                            let lid = l.id;
                            let name = if l.name.trim().is_empty() { format!("List {}", l.id) } else { l.name };
                            view! {
                                <button class="task-move-target" data-list-id=lid.to_string() type="button">
                                    <span>{name}</span>
                                    <span class="muted small">{format!("{} cards", l.task_total)}</span>
                                </button>
                            }.into_any()
                        }).collect::<Vec<_>>();
                        view! { {rows} }.into_any()
                    }
                }}
            </div>
        }.into_any()
    }
}

/// Persists a sidebar board reorder and refreshes the summaries.
pub(super) async fn reorder_board_flow(m: AppModel, board_id: i64, before_board_id: Option<i64>) {
    match crate::ipc::move_board(board_id, before_board_id).await {
        Ok(()) => {
            let _ = refresh_boards(m.clone()).await;
            set_status(m, "Board moved");
        }
        Err(error) => set_status(m, format!("could not reorder board: {error}")),
    }
}

pub fn pointer_drag_finish(m: AppModel, x: i32, y: i32) {
    if m.list_scroll_drag.get_untracked().is_some() {
        pointer_drag_cancel(m);
        schedule_card_window_update(m);
        return;
    }
    let kind = m.pointer_drag.get_untracked();
    let moved = m.dragging_task.get_untracked().is_some()
        || m.dragging_list.get_untracked().is_some()
        || m.dragging_board.get_untracked().is_some();
    pointer_drag_cancel(m);
    if moved {
        m.suppress_card_click.set(true);
    }
    // A plain click (release under the 8px drag threshold) never became a drag:
    // skip the move flows entirely so it doesn't fire a no-op "move" that flashes
    // "Card moved"/"List moved". The card's own on:click then opens the editor.
    if !moved {
        return;
    }
    let (Some(kind), Some(target)) = (kind, pointer_target(x, y)) else {
        return;
    };
    match kind {
        PointerDrag::Task(task_id) => {
            // Cross-board move: the sidebar list picker overlay sits above every
            // column, so its rows are checked before regular `.list` targets. The
            // overlay root carries the destination board id (card 110 "Go there…").
            if let Some(list_id) = element_id(&target, ".task-move-target", "data-list-id") {
                let board_id = element_id(&target, ".task-move-overlay", "data-board-id");
                let m2 = m;
                leptos::task::spawn_local(async move {
                    cross_board_task_move(m2, task_id, list_id, board_id).await
                });
                return;
            }
            let Some(list_id) = element_id(&target, ".list", "data-list-id") else {
                return;
            };
            let before = element_id(&target, ".card", "data-task-position");
            let m2 = m;
            leptos::task::spawn_local(
                async move { move_task_flow(m2, task_id, list_id, before).await },
            );
        }
        PointerDrag::List(list_id) => {
            if let Some(board_id) = element_id(&target, ".board-row", "data-board-id") {
                let m2 = m;
                leptos::task::spawn_local(async move {
                    match crate::ipc::move_list_to_board(list_id, board_id).await {
                        Ok(()) => {
                            let _ = refresh_boards(m2.clone()).await;
                            refresh_board(m2.clone()).await;
                            set_status(m2.clone(), "List moved to board");
                            // The list keeps its id on the new board — offer a jump to it (card 110).
                            m2.move_notice
                                .set(Some(crate::app::MoveNotice { board_id, list_id }));
                        }
                        Err(error) => {
                            set_status(m2, format!("could not move list to board: {error}"))
                        }
                    }
                });
            } else if let Some(before_list_id) = element_id(&target, ".list", "data-list-id") {
                let m2 = m;
                leptos::task::spawn_local(async move {
                    move_list_flow(m2, list_id, Some(before_list_id)).await
                });
            } else if target.closest(".lists").ok().flatten().is_some() {
                let m2 = m;
                leptos::task::spawn_local(async move { move_list_flow(m2, list_id, None).await });
            }
        }
        PointerDrag::Board(board_id) => {
            // Reorder sidebar rows: dropping on a row inserts before/after it by the
            // pointer's vertical position; empty sidebar space appends to the end.
            if let Some(row) = target.closest(".board-row").ok().flatten() {
                let Some(target_board_id) = row
                    .get_attribute("data-board-id")
                    .and_then(|v| v.parse::<i64>().ok())
                else {
                    return;
                };
                if target_board_id != board_id {
                    let rect = row.get_bounding_client_rect();
                    let insert_before = (y as f64) < (rect.top() + rect.bottom()) / 2.0;
                    // After needs the successor's id in the current sidebar order.
                    let boards = m.boards.get_untracked();
                    let before: Option<i64> = if insert_before {
                        Some(target_board_id)
                    } else {
                        boards
                            .iter()
                            .position(|b| b.id == target_board_id)
                            .and_then(|i2| boards.get(i2 + 1))
                            .map(|b| b.id)
                    };
                    let m2 = m;
                    leptos::task::spawn_local(async move {
                        reorder_board_flow(m2, board_id, before).await
                    });
                }
            } else if target
                .closest(".boards, .new-board")
                .ok()
                .flatten()
                .is_some()
            {
                // `.new-board` sits directly under the scroller and overlaps its lower
                // edge when rows overflow — dropping there means "end of the list".
                let m2 = m;
                leptos::task::spawn_local(
                    async move { reorder_board_flow(m2, board_id, None).await },
                );
            }
        }
    }
}

pub(super) fn optimistic_move_task(m: AppModel, task_id: i64, to_list_id: i64, position: Option<i64>) {
    m.board.update(|board| {
        let Some(board) = board else { return };
        let mut task = None;
        let mut source_id = None;
        for list in &mut board.lists {
            if let Some(index) = list.tasks.iter().position(|item| item.id == task_id) {
                task = Some(list.tasks.remove(index));
                source_id = Some(list.id);
                if list.id != to_list_id && list.task_total > 0 {
                    list.task_total -= 1;
                }
                break;
            }
        }
        let Some(task) = task else { return };
        let Some(destination) = board.lists.iter_mut().find(|list| list.id == to_list_id) else {
            return;
        };
        let insert_at = position.unwrap_or(destination.tasks.len() as i64).max(0) as usize;
        destination
            .tasks
            .insert(insert_at.min(destination.tasks.len()), task);
        if source_id != Some(to_list_id) {
            destination.task_total += 1;
        }
    });
}

pub(super) fn optimistic_move_list(m: AppModel, list_id: i64, before_list_id: Option<i64>) {
    m.board.update(|board| {
        let Some(board) = board else { return };
        let Some(from) = board.lists.iter().position(|list| list.id == list_id) else {
            return;
        };
        let list = board.lists.remove(from);
        let to = before_list_id
            .and_then(|id| board.lists.iter().position(|item| item.id == id))
            .unwrap_or(board.lists.len());
        board.lists.insert(to, list);
        for (position, list) in board.lists.iter_mut().enumerate() {
            list.position = position as i64;
        }
    });
}

pub(super) async fn move_task_flow(m: AppModel, task_id: i64, list_id: i64, position: Option<i64>) {
    crate::ipc::dbg_log(&format!(
        "move_task start id={task_id} to_list={list_id} position={position:?}"
    ))
    .await;
    optimistic_move_task(m, task_id, list_id, position);
    m.dragging_task.set(None);
    match crate::ipc::move_task(task_id, list_id, position).await {
        Ok(()) => {
            set_status(m, "Card moved");
            // Offer a "Go there…" jump to the card's new home (card 110). Set after
            // `set_status` because any fresh status clears a pending action.
            if let Some(board_id) = m.board.get_untracked().map(|b| b.id) {
                m.move_notice
                    .set(Some(crate::app::MoveNotice { board_id, list_id }));
            }
            // The card now sits at its dense DB position (possibly an unloaded tail) — reconcile the row + affected lists' windows instead of a full board refetch.
            crate::app::reconcile_task(m, task_id).await;
            crate::ipc::dbg_log(&format!("move_task applied id={task_id} to_list={list_id}")).await;
        }
        Err(e) => {
            crate::ipc::dbg_log(&format!("move_task error id={task_id}: {e}")).await;
            set_status(m, format!("could not move card: {e}"));
            refresh_board(m).await;
        }
    }
}

pub(super) async fn move_list_flow(m: AppModel, list_id: i64, before_list_id: Option<i64>) {
    crate::ipc::dbg_log(&format!(
        "move_list start id={list_id} before={before_list_id:?}"
    ))
    .await;
    optimistic_move_list(m, list_id, before_list_id);
    m.dragging_list.set(None);
    match crate::ipc::move_list(list_id, before_list_id).await {
        Ok(()) => {
            set_status(m, "List moved");
            refresh_board(m).await;
        }
        Err(e) => {
            crate::ipc::dbg_log(&format!("move_list error id={list_id}: {e}")).await;
            set_status(m, format!("could not move list: {e}"));
            refresh_board(m).await;
        }
    }
}
