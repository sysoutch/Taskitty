//! Task editor save/state flows: save, hold, delete, visibility, move,
//! checklists/todos, cover and released.

use super::*;

// ---------------------------------------------------------------------------
// Editor flows
// ---------------------------------------------------------------------------

/// Persists scalar edits (title/description/start date/due date/recurrence) via `save_task`.
pub(super) async fn save_task_flow(
    m: AppModel,
    mut t: Task,
    repeat_enabled: RwSignal<bool>,
    repeat_interval: RwSignal<String>,
    repeat_unit: RwSignal<String>,
    repeat_day_of_week: RwSignal<String>,
    repeat_ordinal_in_month: RwSignal<String>,
    repeat_month_of_year: RwSignal<String>,
    repeat_end: RwSignal<String>,
) {
    let title = m.edit_title.get().trim().to_string();
    if title.is_empty() {
        set_status(m, "Title cannot be empty");
        return;
    }
    let names = crate::app::tk_names(&m);
    t.name = crate::markdown::encode_mentions(&title, &names);
    let desc = m.edit_desc.get().trim().to_string();
    t.description = if desc.is_empty() { None } else { Some(crate::markdown::encode_mentions(&desc, &names)) };
    let start = local_input_to_due(&m.edit_start.get());
    t.has_start_date = start.is_some();
    t.start_datetime = start;
    let due = local_input_to_due(&m.edit_due.get());
    t.has_due_date = due.is_some();
    t.due_datetime = due;
    t.repeat = repeat_enabled.get();
    t.repeat_interval = repeat_interval
        .get()
        .trim()
        .parse::<i64>()
        .unwrap_or(1)
        .max(1);
    t.repeat_unit = Some(repeat_unit.get());
    t.repeat_day_of_week = repeat_day_of_week
        .get()
        .trim()
        .parse()
        .unwrap_or(0)
        .clamp(0, 6);
    t.repeat_ordinal_in_month = repeat_ordinal_in_month
        .get()
        .trim()
        .parse()
        .unwrap_or(0)
        .max(0);
    t.repeat_month_of_year = repeat_month_of_year
        .get()
        .trim()
        .parse()
        .unwrap_or(0)
        .clamp(0, 12);
    t.repeat_end_date_time = local_input_to_due(&repeat_end.get());

    match crate::ipc::save_task(&t).await {
        Ok(()) => {}
        Err(e) => {
            if e.contains("task changed elsewhere") {
                // Replace the stale editor snapshot with the authoritative
                // card. Keeping the old snapshot would make every retry fail
                // the same compare-and-swap guard.
                crate::app::refresh_task_details(m, t.id).await;
                crate::app::reopen_editor(m, t.id).await;
                set_status(m, "This card changed elsewhere. The latest card was reloaded; review and reapply your edit before saving.");
            } else {
                set_status(m, format!("could not save card: {e}"));
            }
            return;
        }
    }
    // Auto-assign text-suggested tags (card 121): only when both the workspace
    // preference and this board's option are enabled. Already-assigned tags are
    // excluded by `suggested_tags`, so repeated saves never duplicate them, and
    // tags the user removed in this editing session stay off the card (card 282)
    // instead of being pulled back in by the text match.
    let mut auto_assigned = 0usize;
    if m.auto_assign_tags_ws.get() {
        if let Some(board) = m
            .board
            .get()
            .filter(|board| board.auto_assign_suggested_tags)
        {
            let assigned_ids: Vec<i64> = t.tags.iter().map(|tag| tag.id).collect();
            let dismissed_ids: Vec<i64> = m.edit_dismissed_tag_ids.get();
            for tag in auto_assign_candidates(
                &board.tags,
                &assigned_ids,
                &dismissed_ids,
                &t.name,
                t.description.as_deref(),
            ) {
                if crate::ipc::add_tag_to_card(t.id, tag.id).await.is_ok() {
                    auto_assigned += 1;
                }
            }
        }
    }
    set_status(
        m,
        if auto_assigned == 0 {
            "Card saved".to_string()
        } else {
            format!(
                "Card saved — {} suggested tag{} assigned",
                auto_assigned,
                if auto_assigned == 1 { "" } else { "s" }
            )
        },
    );
    m.editing.set(None);
    // Scalar saves never move the card — patch the authoritative row + resident graph in place instead of a full board refetch.
    crate::app::refresh_task_details(m, t.id).await;
}

pub(super) async fn toggle_on_hold_flow(m: AppModel, task_id: i64) {
    match crate::ipc::toggle_on_hold(task_id).await {
        Ok(on_hold) => {
            m.edit_onhold.set(on_hold);
            crate::app::reconcile_task(m, task_id).await; // workflow routing may have moved the card
            reopen_editor(m, task_id).await; // auto-move may have changed the list
        }
        Err(e) => set_status(m, format!("could not toggle on hold: {e}")),
    }
}

/// Deletes the card being edited, closes the modal, and repairs only the
/// affected column's window (mirrors the pre-redesign editor footer flow).
pub(super) async fn delete_task_flow(m: AppModel, task_id: i64) {
    match crate::ipc::delete_task(task_id).await {
        Ok(()) => set_status(m.clone(), "Task deleted"),
        Err(e) => set_status(m.clone(), format!("could not delete task: {e}")),
    }
    let list_id = m.editing.get_untracked().map(|t| t.list_id).unwrap_or(0); // captured before the modal closes (async context — no tracking)
    m.editing.set(None);
    crate::app::remove_task_local(m, task_id); // drop the row from resident graph + detail cache
    if list_id != 0 {
        crate::app::refresh_one_list(m, list_id).await;
    } // repair only the affected column's window
}

/// Toggles board visibility for the card being edited. Shared by the footer
/// button and the Move-or-visibility section so both stay in sync.
pub(super) async fn toggle_visibility_flow(m: AppModel, task_id: i64, is_hidden: bool) {
    match crate::ipc::set_task_hidden(task_id, !is_hidden).await {
        Ok(()) => {
            set_status(
                m.clone(),
                if is_hidden {
                    "Task shown"
                } else {
                    "Task hidden"
                },
            );
            m.editing.set(None);
            crate::app::refresh_task_details(m, task_id).await;
        }
        Err(e) => set_status(m, format!("could not update task visibility: {e}")),
    }
}

pub(super) async fn move_task_flow(m: AppModel, task_id: i64, to_list_id: i64) {
    match crate::ipc::move_task(task_id, to_list_id, None).await {
        Ok(()) => set_status(m, "Task moved"),
        Err(e) => set_status(m, format!("could not move task: {e}")),
    }
    m.editing.set(None);
    // The task now sits in `to_list_id` (possibly an unloaded tail) — reconcile its row and the affected lists' windows.
    crate::app::reconcile_task(m, task_id).await;
}

pub(super) async fn add_checklist_flow(m: AppModel, card_id: i64, name: String) {
    match crate::ipc::add_checklist(card_id, name).await {
        Ok(_) => {}
        Err(e) => set_status(m, format!("could not add checklist: {e}")),
    }
    crate::app::refresh_task_details(m.clone(), card_id).await;
    reopen_editor(m, card_id).await;
}

/// Splits the card being edited into separate cards (card 123): every item of
/// checklist `checklist_id` becomes a new task in the same list, then that
/// checklist is removed from the source. The editor stays open on the source
/// card so the result can be verified right away.
pub(super) async fn split_task_flow(m: AppModel, card_id: i64, checklist_id: i64) {
    let list_id = m.editing.get_untracked().map(|t| t.list_id).unwrap_or(0);
    // Read the live items from the board graph (same source the section renders).
    let todos = fresh_checklists(m.clone(), list_id, card_id).and_then(|cs| {
        cs.into_iter()
            .find(|c| c.id == checklist_id)
            .map(|c| c.todos)
    });
    let todos = match todos {
        Some(items) if !items.is_empty() => items,
        _ => {
            set_status(m, "that checklist has no items to split");
            return;
        }
    };
    // One new card per item (in order), then drop the source checklist. When the list is fully
    // resident, mirror each successful write into the in-memory board so the cards appear right
    // away (same optimistic pattern as quick add); otherwise they stay on disk until paged in and
    // only the counts update via the metadata refresh below.
    let fully_resident = m
        .list_state
        .get_untracked()
        .get(&list_id)
        .is_some_and(|st| st.start == 0 && st.loaded as i64 >= st.total);
    let mut created = 0usize;
    for todo in &todos {
        if let Some(new_id) = crate::ipc::add_task(list_id, todo.name.trim().to_string())
            .await
            .ok()
        {
            created += 1;
            if fully_resident {
                m.board.update(|current| {
                    let Some(board) = current else { return };
                    let Some(list) = board.lists.iter_mut().find(|list| list.id == list_id) else {
                        return;
                    };
                    let position = list.tasks.len() as i64;
                    list.tasks.push(Task {
                        id: new_id,
                        list_id,
                        position,
                        name: todo.name.trim().to_string(),
                        ..Default::default()
                    });
                });
                m.list_state.update(|s| {
                    if let Some(st) = s.get_mut(&list_id) {
                        st.loaded += 1;
                        st.total += 1;
                    }
                });
            }
        }
    }
    if created == 0 {
        set_status(m, "could not create any split cards");
        return;
    }
    if fully_resident {
        m.board_gen.update(|g| *g = g.wrapping_add(1));
    }
    let checklist_removed = matches!(crate::ipc::remove_checklist(checklist_id).await, Ok(()));
    // Re-sync the open board: metadata/counts for partially loaded lists, and a refetch of the now-extended resident prefix that replaces the optimistic stubs with full rows.
    crate::app::refresh_board(m.clone()).await;
    crate::app::refresh_task_details(m.clone(), card_id).await;
    reopen_editor(m, card_id).await;
    set_status(
        m,
        if created == todos.len() && checklist_removed {
            format!("split into {created} cards")
        } else {
            format!(
                "split into {created} of {} items — some steps failed",
                todos.len()
            )
        },
    );
}

pub(super) async fn remove_checklist_flow(m: AppModel, checklist_id: i64) {
    // The task id is needed to re-open the editor afterwards.
    let card_id = m.editing.get_untracked().map(|t| t.id).unwrap_or(0);
    match crate::ipc::remove_checklist(checklist_id).await {
        Ok(()) => {}
        Err(e) => set_status(m, format!("could not remove checklist: {e}")),
    }
    if card_id != 0 {
        crate::app::refresh_task_details(m.clone(), card_id).await;
        reopen_editor(m, card_id).await;
    }
}

pub(super) async fn add_todo_flow(m: AppModel, checklist_id: i64, name: String) {
    match crate::ipc::add_todo(checklist_id, name).await {
        Ok(_) => {}
        Err(e) => set_status(m, format!("could not add checklist item: {e}")),
    }
    if let Some(t) = m.editing.get_untracked() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

pub(super) async fn toggle_todo_flow(m: AppModel, todo_id: i64) {
    match crate::ipc::toggle_todo(todo_id).await {
        Ok(_) => {}
        Err(e) => set_status(m, format!("could not update checklist item: {e}")),
    }
    if let Some(t) = m.editing.get_untracked() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

pub(super) async fn remove_todo_flow(m: AppModel, todo_id: i64) {
    match crate::ipc::remove_todo(todo_id).await {
        Ok(()) => {}
        Err(e) => set_status(m, format!("could not remove checklist item: {e}")),
    }
    if let Some(t) = m.editing.get_untracked() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

/// Persists a checklist rename. A blank name is treated as a cancel (the user
/// cleared the field and lost focus) rather than an error.
pub(super) async fn rename_checklist_flow(m: AppModel, checklist_id: i64, name: String) {
    if name.is_empty() {
        return;
    }
    match crate::ipc::rename_checklist(checklist_id, name).await {
        Ok(()) => {}
        Err(e) => set_status(m, format!("could not rename checklist: {e}")),
    }
    if let Some(t) = m.editing.get_untracked() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

/// Persists a checklist-item rename. A blank name is treated as a cancel.
pub(super) async fn rename_todo_flow(m: AppModel, todo_id: i64, name: String) {
    if name.is_empty() {
        return;
    }
    match crate::ipc::rename_todo(todo_id, name).await {
        Ok(()) => {}
        Err(e) => set_status(m, format!("could not rename checklist item: {e}")),
    }
    if let Some(t) = m.editing.get_untracked() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

pub(super) fn cover_button(
    m: AppModel,
    task_id: i64,
    attachment_id: i64,
    is_cover: bool,
    is_image: bool,
) -> AnyView {
    if !is_image {
        return ().into_any();
    }
    let label = if is_cover {
        "Remove cover"
    } else {
        "Set cover"
    };
    let next_cover = if is_cover { None } else { Some(attachment_id) };
    view! { <button class="btn quiet" type="button" on:click=move |_| request_set_cover(m.clone(), task_id, next_cover)>{label}</button> }.into_any()
}

pub(super) fn request_set_cover(m: AppModel, task_id: i64, attachment_id: Option<i64>) {
    leptos::task::spawn_local(async move { set_cover_flow(m, task_id, attachment_id).await });
}

pub(super) async fn set_cover_flow(m: AppModel, task_id: i64, attachment_id: Option<i64>) {
    match crate::ipc::set_card_cover(task_id, attachment_id).await {
        Ok(()) => {
            set_status(
                m.clone(),
                if attachment_id.is_some() {
                    "Cover selected"
                } else {
                    "Cover cleared"
                },
            );
            crate::app::invalidate_cover(m.clone(), task_id); // cached cover asset is stale (or gone) now
            crate::app::refresh_task_details(m.clone(), task_id).await;
            reopen_editor(m, task_id).await;
        }
        Err(e) => set_status(m, format!("could not update cover: {e}")),
    }
}

pub(super) async fn toggle_released_flow(m: AppModel, task_id: i64) {
    match crate::ipc::toggle_released(task_id).await {
        Ok(released) => {
            m.edit_released.set(released);
        }
        Err(e) => set_status(m, format!("could not toggle released: {e}")),
    }
    crate::app::refresh_task_details(m, task_id).await;
}
