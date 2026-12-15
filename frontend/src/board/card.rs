//! Task cards, card/list colours and the card/surface context overlays.

use super::*;

/// Preset card colors offered in the task context menu (same hues as the tag fallback palette).
pub(super) const TASK_COLOR_PRESETS: &[&str] = &[
    "#3478c7", "#9b4dca", "#be5c31", "#2f8a65", "#b17b24", "#b94c68",
];

/// Resolves a tag's display color: its stored hex when present, else the shared
/// fallback palette indexed by tag id — the same rule card tag chips render with.
pub(super) fn tag_display_color(tag: &Tag) -> String {
    tag.color
        .clone()
        .filter(|value| value.starts_with('#') && value.len() >= 4)
        .unwrap_or_else(|| {
            TASK_COLOR_PRESETS[(tag.id.unsigned_abs() as usize) % TASK_COLOR_PRESETS.len()]
                .to_string()
        })
}

/// The accent strip color for "color cards by first tag" (card 191): the display
/// color of the task's first assigned tag, if it has any tags at all.
pub(super) fn first_tag_color(t: &Task) -> Option<String> {
    t.tags.first().map(|tag| tag_display_color(tag))
}

/// Persists a task's custom card color (`card.hasColor`/`color`) and refreshes the
/// resident row so the keyed card window re-renders with the new accent strip.
pub(super) async fn apply_task_color(m: AppModel, task: Task) {
    match crate::ipc::save_task(&task).await {
        Ok(()) => crate::app::refresh_task_details(m, task.id).await,
        Err(e) => set_status(m, format!("could not update card color: {e}")),
    }
}

/// Persists a list's custom top border color (`list.hasColor`/`color`, card 149) and reloads the board metadata so column shells re-render with the new `border-top-color`.
pub(super) async fn apply_list_color(m: AppModel, list_id: i64, has_color: bool, color: String) {
    match crate::ipc::set_list_color(list_id, has_color, Some(color)).await {
        Ok(()) => refresh_board(m).await,
        Err(e) => set_status(m, format!("could not update list color: {e}")),
    }
}

/// Stable app-root host for the open card context menu (task 148). Keyed card windows replace their DOM nodes whenever a row's fingerprint or residency changes — lazy list refetches, eviction, color saves. Rendering the menu inside a card let those replacements detach an open menu mid-interaction; this overlay lives outside every keyed subtree and is driven by [`AppModel::task_context_menu`], so only explicit close paths (outside click, Escape, peer menus, view/board switches, or a menu action) remove it.
pub fn TaskContextMenuOverlay(m: AppModel) -> impl IntoView {
    // Leaving the Boards view closes the menu; an effect keeps model and DOM in sync for every switch path without patching each caller.
    let m2 = m;
    create_effect(move |_| {
        if m2.active_view.get() != crate::app::MainView::Boards
            && m2.task_context_menu.get().is_some()
        {
            m2.task_context_menu.set(None);
        }
    });
    view! {
            {move || m.task_context_menu.get().map(|ctx| {
                let task = ctx.task;
                let list_id = ctx.list_id;
                // Copy the fields action closures below need (Rust 2021 precise capture would take whole `task` otherwise).
                let task_id = task.id;
                let task_hidden = task.hidden;
                let task_done = task.done;
                let task_doing = task.doing;
                let task_on_hold = task.on_hold;
                let task_is_recurring = task.repeat;
                // Same derivations the in-card menu used to do, now from the stable snapshot.
                let has_color = task.has_color;
                let custom_value: String = task.color.clone().filter(|c| c.starts_with('#') && c.len() == 7).unwrap_or_else(|| TASK_COLOR_PRESETS[0].to_string());
                let color_swatches: Vec<(String, String, String, Task)> = TASK_COLOR_PRESETS.iter().map(|hex| {
                    let mut t2 = task.clone();
                    t2.has_color = true;
                    t2.color = Some(hex.to_string());
                    let active = has_color && task.color.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(hex));
                    (if active { "color-swatch active".to_string() } else { "color-swatch".to_string() }, format!("background:{hex};"), format!("Set card color to {hex}"), t2)
                }).collect();
                let color_custom_seed = task.clone();
                let color_clear_seed = task.clone();
                // Cursor coordinates captured at open time; the post-render clamp may adjust them for the bottom edge.
                let style = format!("--context-x:{:.1}px;--context-y:{:.1}px", ctx.x, ctx.y);
                view! {
                    <details class="context-menu dismiss-on-outside task-context task-context-overlay" open style=style on:click=move |ev| stop_propagation(&ev)><summary class="context-anchor" aria-hidden="true"></summary>
                        <div class="context-popover">
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::set_task_hidden(task_id, !task_hidden).await { Ok(()) => crate::app::refresh_task_details(m2, task_id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Eye size=14 />{if task_hidden { "Show task" } else { "Hide task" }}</button>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::toggle_done(task_id).await { Ok(done) => { crate::app::reconcile_task(m2, task_id).await; if done { m2.done_note_task.set(Some(crate::app::DoneNoteTarget { task_id, source_list_id: list_id })); } }, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Check size=14 />{if task_done { "Unmark as done" } else { "Mark as done" }}</button>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::toggle_doing(task_id).await { Ok(_) => crate::app::reconcile_task(m2, task_id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Play size=14 />{if task_doing { "Unmark as doing" } else { "Mark as doing" }}</button>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::toggle_on_hold(task_id).await { Ok(_) => crate::app::reconcile_task(m2, task_id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Pause size=14 />{if task_on_hold { "Unmark as on hold" } else { "Mark as on hold" }}</button>
                            <div class="context-section">"Color"</div>
                            <div class="color-row">{color_swatches.iter().map(|(swatch_class, style, title, task)| {
                                let m2 = m.clone();
                                let task2 = task.clone();
                                view! { <button type="button" class=swatch_class.clone() style=style.clone() title=title.clone() on:click=move |_| { let m3 = m2.clone(); crate::app::close_task_context(m3); let t3 = task2.clone(); leptos::task::spawn_local(async move { apply_task_color(m3, t3).await; }); }/> }
                            }).collect::<Vec<_>>()}</div>
                            <div class="color-row"><label class="color-custom"><input type="color" value=custom_value on:change=move |ev| { let hex = crate::app::event_target_value(&ev); if !hex.starts_with('#') || hex.len() != 7 { return; } let mut task2 = color_custom_seed.clone(); task2.has_color = true; task2.color = Some(hex); let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { apply_task_color(m2, task2).await; }); }/><span>"Custom"</span></label>{if has_color { view! { <button type="button" on:click=move |_| { let mut task2 = color_clear_seed.clone(); task2.has_color = false; let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { apply_task_color(m2, task2).await; }); }>{"No color"}</button> }.into_any() } else { view! {}.into_any() }}</div>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::copy_task(task_id).await { Ok(_) => { set_status(m2, "Task copied"); refresh_board(m2).await }, Err(e) => set_status(m2, format!("could not copy card: {e}")) } }); }><Copy size=14 />{"Copy task"}</button>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { if let Some(board_id) = m2.board.get().map(|b| b.id) { match crate::ipc::export_markdown(board_id, "task", "single", None, Some(task_id), &m2.card_filter.get()).await { Ok(files) => save_exports(m2, files.into_iter().map(|f| (format!("taskitty-task-{task_id}.md"), f.markdown)).collect(), "Markdown").await, Err(e) => set_status(m2, format!("could not export task: {e}")) } } }); }><FileText size=14 />{"Export as markdown"}</button>
                            <button class="danger" type="button" on:click=move |_| { if confirm("Remove every checklist from this task?") { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::remove_all_checklists(task_id).await { Ok(_) => crate::app::refresh_task_details(m2, task_id).await, Err(e) => set_status(m2, format!("could not remove checklists: {e}")) } }); } }><ListX size=14 />{"Remove all checklists"}</button>
                            <button class="danger" type="button" on:click=move |_| { if confirm("Remove every tag from this task?") { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::remove_all_tags_from_card(task_id).await { Ok(_) => crate::app::refresh_task_details(m2, task_id).await, Err(e) => set_status(m2, format!("could not remove tags: {e}")) } }); } }><Tags size=14 />{"Remove all tags"}</button>
                            <button class="danger" type="button" on:click=move |_| { if confirm_task_deletion(task_is_recurring) { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::delete_task(task_id).await { Ok(()) => { // The row is resident (we just clicked it) — drop it locally, then refetch only its column's window.
    let lid = m2.board.get_untracked().and_then(|b| b.lists.iter().find_map(|l| l.tasks.iter().find(|t| t.id == task_id)).map(|l| l.id));
    crate::app::remove_task_local(m2.clone(), task_id); if let Some(l) = lid { crate::app::refresh_one_list(m2, l).await; } }, Err(e) => set_status(m2, format!("could not delete task: {e}")) } }); } }><Trash2 size=14 />{"Remove task"}</button>
                        </div>
                    </details>
                }
            })}
        }
}

/// Stable app-root host for the open board/list surface context menus (task 6). Board and list options used to be inline `<details>` in the header/column; keyed column rebuilds (rename, search mode, lazy refetch) could replace that DOM mid-interaction. The overlay lives outside every keyed subtree and is driven by [`AppModel::surface_context_menu`], so only explicit close paths (outside click, Escape, peer menus, view/board switches, or a menu action) remove it.
pub fn SurfaceContextOverlay(m: AppModel) -> impl IntoView {
    // Leaving the Boards view closes the menu; an effect keeps model and DOM in sync for every switch path without patching each caller.
    let m2 = m;
    create_effect(move |_| {
        if m2.active_view.get() != crate::app::MainView::Boards
            && m2.surface_context_menu.get().is_some()
        {
            m2.surface_context_menu.set(None);
        }
    });
    view! {
            {move || match m.surface_context_menu.get() {
                Some(crate::app::SurfaceContextMenu::Board { x, y }) => {
                    let board = m.board.get();
                    match board {
                        // Text/HTML exports snapshot the loaded UI state (same rule as before); markdown renders natively from the full DB graph.
                        Some(b) => {
                            let export_text_board = b.clone();
                            let export_html_board = b.clone();
                            view! {
                                <details class="context-menu dismiss-on-outside surface-context surface-context-overlay" open style=format!("--context-x:{x:.1}px;--context-y:{y:.1}px") on:click=move |ev| stop_propagation(&ev)><summary class="context-anchor" aria-hidden="true"></summary>
                                    <div class="context-popover">
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); m.filter_panel_open.update(|open| *open = !*open); }><Star size=14 />{"Filter cards"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); crate::header_tools::open_tool(".board-header .tb-workflow"); }><Play size=14 />{"Workflow routing"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); crate::header_tools::open_tool(".board-header .tb-bulk"); }><Copy size=14 />{"Bulk list operations"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); let board_id = b.id; leptos::task::spawn_local(async move { duplicate_board_flow(m, board_id).await; }); }><Copy size=14 />{"Duplicate board"}</button>
                                        <div class="context-section">"Export"</div>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { match crate::ipc::export_markdown(b.id, "board", "single", None, None, &m.card_filter.get_untracked()).await { Ok(files) => save_exports(m, export_pairs(files), "Markdown").await, Err(e) => set_status(m, format!("could not export board: {e}")) } }); }><FileText size=14 />{"Export markdown (board)"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { match crate::ipc::export_markdown(b.id, "board", "lists", None, None, &m.card_filter.get_untracked()).await { Ok(files) => save_exports(m, export_pairs(files), "Markdown").await, Err(e) => set_status(m, format!("could not export board: {e}")) } }); }><FileText size=14 />{"Export markdown (board, lists & tasks)"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); download_board_export(m, &export_text_board, false) }><Download size=14 />{"Export text"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); download_board_export(m, &export_html_board, true) }><Download size=14 />{"Export HTML"}</button>
                                    </div>
                                </details>
                            }.into_any()
                        }
                        None => view! {}.into_any(),
                    }
                }
                Some(crate::app::SurfaceContextMenu::List { list_id, x, y }) => {
                    // Same derivations the inline menu used to do, now from the live board graph so swatch active-state tracks saves.
                    let list_color_now: Option<(bool, String)> = m.board.get().and_then(|b| b.lists.into_iter().find(|l2| l2.id == list_id)).map(|l| (l.has_color, l.color.clone().unwrap_or_default()));
                    let has_list_color = list_color_now.as_ref().is_some_and(|(has, _)| *has);
                    let list_custom_value: String = list_color_now.as_ref().and_then(|(_, c)| Some(c.clone())).filter(|c| c.starts_with('#') && c.len() == 7).unwrap_or_else(|| TASK_COLOR_PRESETS[0].to_string());
                    let list_swatches: Vec<(String, String, String, String)> = TASK_COLOR_PRESETS.iter().map(|hex| {
                        let active = has_list_color && list_color_now.as_ref().and_then(|(_, c)| Some(c.clone())).as_deref().is_some_and(|c| c.eq_ignore_ascii_case(hex));
                        (if active { "color-swatch active".to_string() } else { "color-swatch".to_string() }, format!("background:{hex};"), format!("Set list color to {hex}"), hex.to_string())
                    }).collect();
                    view! {
                        <details class="context-menu dismiss-on-outside surface-context surface-context-overlay" open style=format!("--context-x:{x:.1}px;--context-y:{y:.1}px") on:click=move |ev| stop_propagation(&ev)><summary class="context-anchor" aria-hidden="true"></summary>
                            <div class="context-popover">
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { add_task_flow(m, list_id, "New Task".to_string(), Vec::new()).await; }); }><Play size=14 />{"New task"}</button>
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); focus_list(m, list_id); schedule_board_viewport_recompute(m); set_status(m, "List focused; use the footer tabs to switch lists"); }><Maximize size=14 />{"Focus this list"}</button>
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { if let Some(board_id) = m.board.get_untracked().map(|b| b.id) { match crate::ipc::export_markdown(board_id, "list", "single", Some(list_id), None, &m.card_filter.get_untracked()).await { Ok(files) => save_exports(m, files.into_iter().map(|f| (format!("taskitty-list-{list_id}.md"), f.markdown)).collect(), "Markdown").await, Err(e) => set_status(m, format!("could not export list: {e}")) } } }); }><FileText size=14 />{"Export as markdown"}</button>
                                <div class="context-section">"Color"</div>
                                <div class="color-row">{list_swatches.iter().map(|(swatch_class, style, title, hex)| { let hex2 = hex.to_string(); view! { <button type="button" class=swatch_class.clone() style=style.clone() title=title.clone() on:click=move |_| { crate::app::close_surface_context(m); let value = hex2.clone(); leptos::task::spawn_local(async move { apply_list_color(m, list_id, true, value).await; }); }/> }}).collect::<Vec<_>>()}</div>
                                <div class="color-row"><label class="color-custom"><input type="color" value=list_custom_value.clone() on:change=move |ev| { let hex = crate::app::event_target_value(&ev); if !hex.starts_with('#') || hex.len() != 7 { return; } crate::app::close_surface_context(m); leptos::task::spawn_local(async move { apply_list_color(m, list_id, true, hex).await }); }/><span>"Custom"</span></label>{if has_list_color { view! { <button type="button" on:click=move |_| { let keep = list_custom_value.clone(); crate::app::close_surface_context(m); leptos::task::spawn_local(async move { apply_list_color(m, list_id, false, keep).await }); }>{"No color"}</button> }.into_any() } else { view! {}.into_any() }}</div>
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { duplicate_list_flow(m, list_id).await; }); }><Copy size=14 />{"Duplicate list"}</button>
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { match crate::ipc::set_list_hidden(list_id, !column_is_hidden(&m, list_id)).await { Ok(()) => { refresh_board(m).await; }, Err(e) => set_status(m, format!("could not update list: {e}")) } }); }><Eye size=14 />{move || if column_is_hidden(&m, list_id) { "Show list" } else { "Hide list" }}</button>
                                <button class="danger" type="button" on:click=move |_| { if confirm("Delete this list and all its cards?") { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { remove_list_flow(m, list_id).await; }); } }><Trash2 size=14 />{"Remove list"}</button>
                            </div>
                        </details>
                    }.into_any()
                }
                None => view! {}.into_any(),
            }}
        }
}

/// A single card. Clicking opens the editor modal.
pub(super) fn TaskCard(m: AppModel, t: &taskitty_model::Task, list_id: i64, position: i64) -> AnyView {
    let (done_todos, total_todos): (usize, usize) =
        t.checklists.iter().fold((0usize, 0usize), |(d, tt), c| {
            (
                d + c.todos.iter().filter(|x| x.done).count(),
                tt + c.todos.len(),
            )
        });
    // Pre-copy everything the 'static closures below will need.
    let done = t.done;
    let has_due_date = t.has_due_date;
    let due_iso = t.due_datetime.clone().unwrap_or_default();
    let due_label: String = due_iso.chars().take(10).collect();
    let overdue_now = crate::app::now_utc();
    let snapshot = t.clone();
    let details_task = snapshot.clone();
    let llm_task = snapshot.clone();
    // Board graph rows intentionally omit avatar BLOBs for scroll performance.
    // The workspace member cache has them already, so cards can show assignees
    // without changing the paged board query or fetching one image per card.
    let member_profiles = m.members.get_untracked();
    let assignees = t
        .members
        .iter()
        .map(|member| {
            let profile = member_profiles
                .iter()
                .find(|profile| profile.id == member.id);
            let name = profile
                .map(|profile| profile.name.clone())
                .unwrap_or_else(|| member.name.clone());
            let avatar = profile
                .and_then(|profile| profile.avatar.as_deref())
                .and_then(cover_image_data_url);
            let initial = name
                .chars()
                .next()
                .unwrap_or('?')
                .to_ascii_uppercase()
                .to_string();
            (name, initial, avatar)
        })
        .collect::<Vec<_>>();
    let hidden_assignee_count = assignees.len().saturating_sub(3);
    // Completion note (latest post-done comment, else latest pre-done — see Task::completion_note) — mirrors the Progress Report convention.
    let done_note_text: Option<String> = t.completion_note().map(|c| c.message.clone());
    // Covers are separate lazy assets: a bounded most-recent cache in [`crate::app`], never embedded in card rows. `Some("")` is the "fetched but no image" sentinel. The img block below reads the shared cache reactively, so a lazy fetch landing while this node is mounted updates it in place (no remount needed).
    if snapshot.cover_attachment_id.is_some()
        && crate::app::cover_cached(m.clone(), snapshot.id).is_none()
    {
        let m2 = m.clone();
        let task_id = snapshot.id;
        leptos::task::spawn_local(async move { crate::app::load_card_cover(m2, task_id).await });
    }
    // `classes!` is gone in this Leptos version — compute static classes instead.
    let card_class: &'static str = if done { "card done" } else { "card" };
    // Card accent strip via --task-color. A custom card color (card.hasColor) always wins;
    // otherwise the board's "color cards by first tag" option (card 191) derives it from the
    // first assigned tag. The context-menu controls now live in the stable app-root overlay
    // (task 148), driven by AppModel state.
    let custom_color: Option<String> = if t.has_color { t.color.clone() } else { None };
    let tag_strip_color: Option<String> = first_tag_color(t);
    // Copy snapshots for the reactive class attribute (the style closure below owns the Options).
    let has_custom_color = custom_color.is_some();
    let has_tag_strip = tag_strip_color.is_some();
    // Owned seeds for the stable app-root context menu (task 148): right-click and the ⋮ trigger each need their own copy.
    let context_menu_seed = snapshot.clone();
    let context_btn_seed = snapshot.clone();
    // Grouping header (task 276): the shared derivation records which card starts
    // each date bucket; the label itself is looked up live below, so a filter
    // change that re-buckets an already-mounted column also updates the mounted
    // cards instead of keeping the labels baked into them.
    let group_task_id = t.id;
    let due_class: String = if has_due_date && due_iso < overdue_now {
        "badge due overdue".to_string()
    } else {
        "badge due".to_string()
    };
    // Rich Markdown title (sanitised); #tk: refs show resolved display names and
    // links inside are intercepted by the click handler below.
    let title_html = crate::markdown::render_rich_inline_named(&t.name, &crate::app::tk_names(&m));
    view! {
        // Card 285: the date bucket's header is its own row above the first card of the
        // bucket (not part of the card). measure_card_heights folds its height into this
        // card's footprint so the windowed spacers stay exact.
        {move || {
            let label = group_head_now(&m, list_id, group_task_id);
            if label.is_empty() { view! {}.into_any() } else { view! { <div class="card-group-head"><CalendarDays size=13 /><span>{label.clone()}</span></div> }.into_any() }
        }}
        <div
class=card_class
class:colored=move || has_custom_color || (has_tag_strip && m.board.get().is_some_and(|board| board.color_cards_by_first_tag))
style=move || {
    // The board option can flip while cards are mounted (settings save → refresh_board),
    // so read it live instead of baking the strip into the node key.
    let color = custom_color.clone().or_else(|| m.board.get().and_then(|board| if board.color_cards_by_first_tag { tag_strip_color.clone() } else { None }));
    color.map_or(String::new(), |c| format!("--task-color:{c};"))
}
data-task-id=snapshot.id.to_string()
data-task-position=position.to_string()
on:contextmenu=move |ev| { ev.stop_propagation(); open_task_context_menu(m, context_menu_seed.clone(), list_id, &ev); }
class:dragging=move || m.dragging_task.get_untracked() == Some(snapshot.id)
class:drop-target=move || m.drag_hover_task.get() == Some(snapshot.id) && m.dragging_task.get() != Some(snapshot.id)
class:selected=move || m.select_mode.get() && m.selected_task_ids.get().contains(&snapshot.id)
on:pointerdown=move |ev| {
if ev.button() == 0 && !m.select_mode.get_untracked() {
m.pointer_drag.set(Some(PointerDrag::Task(snapshot.id)));
m.pointer_drag_origin.set(Some((ev.client_x(), ev.client_y())));
}
}
            on:dragstart=move |ev| {
if let Some(dt) = ev.data_transfer() {
let _ = dt.set_data(TASK_DRAG_TYPE, &snapshot.id.to_string());
let _ = dt.set_data("text/plain", &format!("taskitty-task:{}", snapshot.id));
dt.set_effect_allowed("move");
}
m.dragging_task.set(Some(snapshot.id));
}
            on:dragend=move |_| m.dragging_task.set(None)
            on:dragover=move |ev| { if dragged_task_id(&ev, m).is_some() { ev.prevent_default(); if let Some(data) = ev.data_transfer() { data.set_drop_effect("move"); } } }
            on:drop=move |ev| {
if let Some(task_id) = dragged_task_id(&ev, m) {
ev.prevent_default();
ev.stop_propagation();
let m2 = m.clone();
leptos::task::spawn_local(async move { move_task_flow(m2, task_id, list_id, Some(position)).await });
}
}
            on:click=move |_| {
                if m.suppress_card_click.get_untracked() {
                    m.suppress_card_click.set(false);
                } else if m.select_mode.get() {
                    // Select mode (card 123): toggle this card in the combine selection.
                    let id = snapshot.id;
                    m.selected_task_ids.update(|sel| {
                        if let Some(pos) = sel.iter().position(|x| *x == id) { sel.remove(pos); } else { sel.push(id); }
                    });
                } else {
                    crate::app::open_editor(m.clone(), snapshot.clone());
                }
            }
        >
            {move || crate::app::cover_cached(m.clone(), snapshot.id).filter(|src| !src.is_empty()).map(|src| view! { <img class="card-cover" src=src alt="" /> }.into_any()).unwrap_or_else(|| view! {}.into_any())}
            <div class="card-top"><div class="card-title" on:click=move |ev| { if !crate::app::handle_mention_click(&ev, m.clone()) && !crate::app::handle_tk_ref_click(&ev, m.clone()) { let _ = crate::app::handle_rich_link_click(&ev); } } inner_html=title_html></div><span class="drag-grip">{ "⠿" }</span>
                <button class="context-menu task-context" title="Task options" on:click=move |ev| { stop_propagation(&ev); if m.task_context_menu.get_untracked().is_some_and(|ctx| ctx.task.id == snapshot.id) { crate::app::close_task_context(m); } else { open_task_context_menu(m, context_btn_seed.clone(), list_id, &ev); } }><EllipsisVertical size=17 /></button>
            </div>
            { if !t.tags.is_empty() {
                view! {
                    <div class="task-tags">
                        {t.tags.iter().take(3).map(|tag| {
                            let color = tag_display_color(tag);
                            // Light tag colours (yellow, pink) get dark text; white on them was unreadable.
                            let text = crate::app::on_accent_color(&color);
                            let style = format!("--tag-color:{color};background-color:{color};border-color:{color};color:{text}");
                            view! { <span class="task-tag" style=style>{tag.name.clone()}</span> }
                        }).collect::<Vec<_>>()}
                    </div>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
            { if !t.milestones.is_empty() {
                view! {
                    <div class="card-milestones" aria-label="Milestones">
                        {t.milestones.iter().take(2).map(|ms| {
                            let cls = if ms.done { "card-milestone done" } else { "card-milestone" };
                            view! { <span class=cls title=format!("Milestone: {}", ms.name)><lucide_leptos::Flag size=11 /><span>{ms.name.clone()}</span></span> }
                        }).collect::<Vec<_>>()}
                        {if t.milestones.len() > 2 { view! { <span class="card-milestone">{format!("+{}", t.milestones.len() - 2)}</span> }.into_any() } else { view! {}.into_any() }}
                    </div>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
            {if let Some(note_text) = &done_note_text {
                view! { <div class="card-done-note" title=note_text.clone()><span class="done-note-badge">{"Completion note"}</span><span>{note_text.clone()}</span></div> }.into_any()
            } else {
                view! {}.into_any()
            }}
            { if has_due_date || total_todos > 0 || done || !assignees.is_empty() {
                view! {
                    <div class="card-meta">
                        {if assignees.is_empty() { view! {}.into_any() } else { view! { <div class="card-members" aria-label="Assigned members">{assignees.into_iter().take(3).map(|(name, initial, avatar)| match avatar { Some(src) => view! { <img class="card-avatar" src=src alt=name.clone() title=name /> }.into_any(), None => view! { <span class="card-avatar card-avatar-initial" title=name>{initial}</span> }.into_any() }).collect::<Vec<_>>()} {if hidden_assignee_count > 0 { view! { <span class="card-avatar card-avatar-more" title=format!("{hidden_assignee_count} more assigned member(s)")>{format!("+{hidden_assignee_count}")}</span> }.into_any() } else { view! {}.into_any() }}</div> }.into_any() }}
                        <span class="meta-spacer"></span>
                        { if total_todos > 0 {
                            view! { <span class="meta-item">{format!("☑ {done_todos}/{total_todos}")}</span> }.into_any()
                        } else {
                            view! {}.into_any()
                        }}
                        { if has_due_date {
                            view! { <span class=due_class>{format!("□ {due_label}")}</span> }.into_any()
                        } else {
                            view! {}.into_any()
                        }}
                        { if done {
                            view! { <span class="done-mark">{ "✓" }</span> }.into_any()
                        } else {
                            view! {}.into_any()
                        }}
                    </div>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
                        {move || if m.select_mode.get() && m.selected_task_ids.get().contains(&snapshot.id) { view! { <span class="card-select-badge" aria-hidden="true"><Check size={14} /></span> }.into_any() } else { view! {}.into_any() }}
<div class="card-quick-actions" on:click=move |ev| stop_propagation(&ev)>
                <button type="button" title="Tell the LLM to work on this" aria-label="Tell the LLM to work on this" on:click=move |_| crate::automation::open_llm_prompt(m, llm_task.clone())><Send size=15 /></button>
                <button type="button" title="Task details and comments" on:click=move |_| crate::app::open_editor(m.clone(), details_task.clone())><FileText size=15 /></button>
                <button type="button" title="Open comments" on:click=move |_| { let m2 = m.clone(); leptos::task::spawn_local(async move { crate::app::ensure_detail(m2, snapshot.id).await }); m.comments_task_id.set(Some(snapshot.id)); m.comments_pinned.set(false); }><MessageSquare size=15 /></button>
                <button class:active=snapshot.done type="button" title={if snapshot.done { "Unmark as done" } else { "Mark as done" }} on:click=move |_| { let m2=m.clone(); let id=snapshot.id; let source_list=list_id; leptos::task::spawn_local(async move { match crate::ipc::toggle_done(id).await { Ok(done) => { crate::app::reconcile_task(m2, id).await; if done { m2.done_note_task.set(Some(crate::app::DoneNoteTarget { task_id: id, source_list_id: source_list })); } }, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Check size=15 /></button>
                <button class:active=snapshot.doing type="button" title={if snapshot.doing { "Unmark as doing" } else { "Mark as doing" }} on:click=move |_| { let m2=m.clone(); let id=snapshot.id; leptos::task::spawn_local(async move { match crate::ipc::toggle_doing(id).await { Ok(_) => crate::app::reconcile_task(m2, id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Play size=15 /></button>
                <button class:active=snapshot.on_hold type="button" title={if snapshot.on_hold { "Unmark as on hold" } else { "Mark as on hold" }} on:click=move |_| { let m2=m.clone(); let id=snapshot.id; leptos::task::spawn_local(async move { match crate::ipc::toggle_on_hold(id).await { Ok(_) => crate::app::reconcile_task(m2, id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Pause size=15 /></button>
            </div>
        </div>
    }
    .into_any()
}

pub(crate) fn cover_image_data_url(bytes: &[u8]) -> Option<String> {
    let mime = if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    };
    mime.map(|mime| format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}
