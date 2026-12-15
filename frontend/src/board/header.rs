//! Board header toolbar: list/board duplication, workflow rules, bulk operations.

use super::*;

/// The board header (title, summary, action rows) — the parity-wrapped snapshot content of [`BoardArea`]. Rebuilt on
/// every `board_gen` bump; safe to rebuild freely because it contains no scroller.
pub(super) fn board_header(m: AppModel, b: Board) -> impl IntoView {
    let bid = b.id;
    let description = b
        .description
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "Plan, prioritise, and ship the work that matters.".to_string());
    // Authoritative counts from per-list totals; resident cards may be only a prefix under lazy loading.
    let task_total: i64 = b.lists.iter().map(|list| list.task_total).sum();
    // Owned snapshots for the 'static reactive closures below (the `b` borrow
    // cannot escape into them); each closure moves its own copy.
    let panel_board = b.clone();
    // Evaluated once per header build (the snapshot is static here); kept out of the
    // reactive block below so that closure never captures the non-Copy `b` by value.
    let show_tag_preset = b.tags.is_empty();
    view! {
        <header class="board-header view-header" on:contextmenu=move |ev| open_surface_context_menu(m, crate::app::SurfaceContextMenu::Board { x: ev.client_x() as f64, y: ev.client_y() as f64 }, &ev)>
            <div class="board-title-block">
                <span class="eyebrow">"PROJECT BOARD"</span>
                <div class="board-title-row"><h2 title=b.name.clone()>{b.name.clone()}</h2><button class="star-btn" title="Favourite board" aria-label="Favourite board"><Star size=18 /></button>
                    <div class="board-summary vh-meta"><span>{format!("{} lists", b.lists.len())}</span><span>{move || board_task_summary(m, task_total)}</span></div></div>
                <p>{description}</p>
            </div>
            // One toolbar row that never wraps: labels collapse to icons, then Select,
            // Workflow, Bulk and the new-list field move into the More menu (see header_tools).
            <div class="vh-tools board-toolbar" role="toolbar" aria-label="Board tools">
    {move || {
        // Per-call clone: the nested filter-panel closure captures this local
        // instead of moving the captured Board on every call.
        let panel_board = panel_board.clone();
        view! {
                <div class="filter-anchor">
                    <button
                        class="btn quiet tb-btn"
                        title="Card filters"
                        aria-label="Card filters"
                        type="button"
                        on:click=move |_| m.filter_panel_open.update(|open| *open = !*open)
                    ><SlidersHorizontal size=15 /><span class="tb-label">"Filter"</span>{move || {
                        let n = m.card_filter.get().active_count();
                        (n > 0).then(|| view! { <span class="filter-count" aria-label=format!("{n} active filters")>{n}</span> })
                    }}</button>
                    // Overlay popover: a transparent full-window backdrop closes on
                    // click, the panel itself floats above the lists (z-index below
                    // the editor overlay).
                    {move || {
                        if m.filter_panel_open.get() {
                            // Options (members, milestones, versions) come from the cards,
                            // which the header snapshot leaves out: read the live board.
                            let live = m.board.get_untracked().unwrap_or_else(|| panel_board.clone());
                            let panel = FilterPanel(m, live);
                            view! {
                                <div class="filter-backdrop" on:click=move |_| m.filter_panel_open.set(false) />
                                {panel}
                            }
                            .into_any()
                        } else {
                            view! {}.into_any()
                        }
                    }}
                </div>
        }.into_any()
    }}
                // Card multi-select toggle (card 123): while active, card clicks
                // select instead of opening the editor; the combine bar acts on them.
                <button
                    class="btn quiet tb-btn tb-ovf"
                    class:select-active=move || m.select_mode.get()
                    title="Select multiple cards to combine them into one"
                    aria-label="Select cards"
                    type="button"
                    on:click=move |_| toggle_select_mode(m)
                ><SquareCheckBig size={15} /><span class="tb-label">"Select"</span></button>
                <span class="tb-sep tb-ovf" aria-hidden="true"></span>
                {WorkflowRules(m, b.clone())}
                {BulkOperations(m, b.clone())}
                <span class="tb-sep tb-ovf" aria-hidden="true"></span>
                <div class="new-list tb-ovf">
                    {crate::reference_picker::reference_input(
                        m,
                        m.new_list_text.into(),
                        Callback::new(move |v: String| m.new_list_text.set(v)),
                        "board-new-list-name".to_string(),
                        "text",
                        "List name…".to_string(),
                        crate::reference_picker::PickerMode::EmojiOnly,
                        crate::reference_picker::PickerHooks {
                            on_keydown: Some(Callback::new(move |ev: web_sys::KeyboardEvent| if ev.key() == "Enter" { submit_header_new_list(m, bid); })),
                            ..Default::default()
                        },
                    )}
                    <button class="btn primary tb-btn" type="button" title="Add list" aria-label="Add list" on:click=move |_| submit_header_new_list(m, bid)><Plus size=15 /><span class="tb-label">"Add list"</span></button>
                </div>
                // Compact stand-in for the field: jumps to the "New list" column.
                <button class="btn primary tb-btn tb-ovf-show" type="button" title="New list" aria-label="New list" on:click=move |_| open_quick_new_list(m)><ListPlus size=16 /></button>
                {crate::header_tools::more_menu(view! {
                    {crate::header_tools::menu_item(view! { <SquareCheckBig size=16 /> }.into_any(), "Select cards", "Pick several cards to combine", "tb-ovf-item",
                        Some(view! { {move || m.select_mode.get().then(|| view! { <span class="tb-menu-check"><Check size=15 /></span> })} }.into_any()),
                        move |_| toggle_select_mode(m))}
                    {crate::header_tools::menu_item(view! { <Route size=16 /> }.into_any(), "Workflow routing", "Auto-move cards when their state changes", "tb-ovf-item", None,
                        |_| crate::header_tools::open_tool(".board-header .tb-workflow"))}
                    {crate::header_tools::menu_item(view! { <ArrowRightLeft size=16 /> }.into_any(), "Bulk list operations", "Move every task or hide lists", "tb-ovf-item", None,
                        |_| crate::header_tools::open_tool(".board-header .tb-bulk"))}
                    {crate::header_tools::menu_item(view! { <ListPlus size=16 /> }.into_any(), "New list", "Add a column at the end of the board", "tb-ovf-item", None,
                        move |_| open_quick_new_list(m))}
                    {if show_tag_preset { view! { <div class="tb-menu-extra">{TagPreset(m, bid)}</div> }.into_any() } else { view! {}.into_any() }}
                    <hr class="tb-menu-sep tb-ovf-item" />
                    {crate::header_tools::menu_item(view! { <Settings2 size=16 /> }.into_any(), "Board options", "Rename, colours, export and more", "", None,
                        move |ev| open_surface_context_menu(m, crate::app::SurfaceContextMenu::Board { x: ev.client_x() as f64, y: ev.client_y() as f64 }, &ev))}
                }.into_any(), true)}
            </div>
        </header>
    }
}

/// Duplicates a list next to the original and reloads the board (card 246).
pub(super) async fn duplicate_list_flow(m: AppModel, list_id: i64) {
    set_busy_status(m, "Duplicating list…");
    match crate::ipc::copy_list(list_id).await {
        Ok(_) => {
            refresh_board(m).await;
            set_status(m, "List duplicated");
        }
        Err(e) => set_error_status(m, format!("could not duplicate list: {e}")),
    }
}

/// Duplicates the board and opens the copy (card 246).
pub(super) async fn duplicate_board_flow(m: AppModel, board_id: i64) {
    set_busy_status(m, "Duplicating board…");
    match crate::ipc::copy_board(board_id).await {
        Ok(new_id) => {
            let _ = refresh_boards(m).await;
            // Same path as a sidebar click (saved filter, lazy load, view state).
            crate::app::select_board(m, new_id);
            set_status(m, "Board duplicated — now showing the copy");
        }
        Err(e) => set_error_status(m, format!("could not duplicate board: {e}")),
    }
}

/// Card multi-select toggle (card 123); leaving select mode drops the selection.
pub(super) fn toggle_select_mode(m: AppModel) {
    m.select_mode.update(|open| *open = !*open);
    if !m.select_mode.get_untracked() {
        m.selected_task_ids.set(Vec::new());
    }
}

/// Adds a list from the header's "List name…" field.
pub(super) fn submit_header_new_list(m: AppModel, board_id: i64) {
    let name = m.new_list_text.get_untracked().trim().to_string();
    if name.is_empty() {
        return;
    }
    m.new_list_text.set(String::new());
    leptos::task::spawn_local(async move { add_list_flow(m, board_id, name).await });
}

/// Compact header's "New list": opens the quick "New list" column at the end of
/// the board, scrolls it into view and focuses its name field.
pub(super) fn open_quick_new_list(m: AppModel) {
    if focused_list_id(m).is_some() {
        set_status(m, "Leave the focused list to add a new list");
        return;
    }
    m.new_list_text.set("New List".into());
    m.quick_new_list_open.set(true);
    let Some(window) = web_sys::window() else {
        return;
    };
    let focus_window = window.clone();
    let callback = Closure::once_into_js(move || {
        if let Some(viewport) = current_lists_viewport() {
            viewport.set_scroll_left(viewport.scroll_width());
        }
        if let Some(input) = focus_window
            .document()
            .and_then(|d| d.query_selector(".quick-new-list-input").ok().flatten())
            .and_then(|el| el.dyn_into::<web_sys::HtmlInputElement>().ok())
        {
            let _ = input.focus();
            input.select();
        }
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
}

/// Board-local settings for the existing Unity auto-move rule columns.
pub(super) fn WorkflowRules(m: AppModel, b: Board) -> impl IntoView {
    let done_enabled = RwSignal::new(b.move_card_on_mark_done);
    let doing_enabled = RwSignal::new(b.move_card_on_mark_doing);
    let hold_enabled = RwSignal::new(b.move_card_on_mark_on_hold);
    let fallback = b.lists.first().map(|list| list.id).unwrap_or_default();
    let done_target = RwSignal::new(if b.move_card_on_mark_done_to_list_id == 0 {
        fallback
    } else {
        b.move_card_on_mark_done_to_list_id
    });
    let doing_target = RwSignal::new(if b.move_card_on_mark_doing_to_list_id == 0 {
        fallback
    } else {
        b.move_card_on_mark_doing_to_list_id
    });
    let hold_target = RwSignal::new(if b.move_card_on_mark_on_hold_to_list_id == 0 {
        fallback
    } else {
        b.move_card_on_mark_on_hold_to_list_id
    });
    let choices = b.lists.clone();
    let board_id = b.id;
    view! {
        <details class="workflow-settings tb-tool tb-ovf tb-workflow" name="vh-tools" on:toggle=crate::header_tools::tool_toggled>
            <summary class="btn quiet tb-btn" title="Workflow routing" aria-label="Workflow routing"><Route size=15 /><span class="tb-label">"Workflow routing"</span></summary>
            <div class="workflow-popover tb-pop pop-sheet">
                <header class="pop-head">
                    <h4><Route size=16 />"Workflow routing"</h4>
                    <p>"When a card is marked, move it to a list."</p>
                </header>
                <div class="pop-body">
                    <label class="pop-rule">
                        <input class="filter-switch" type="checkbox" role="switch" prop:checked=move || done_enabled.get() on:change=move |_| done_enabled.update(|value| *value = !*value) />
                        <span class="pop-rule-name"><CircleCheck size=15 />"Done"</span>
                        <ArrowRight size=14 />
                        <select aria-label="List for cards marked done" prop:disabled=move || !done_enabled.get() prop:value=move || done_target.get().to_string() on:change=move |ev| done_target.set(event_target_value(&ev).parse().unwrap_or(fallback))>{choices.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select>
                    </label>
                    <label class="pop-rule">
                        <input class="filter-switch" type="checkbox" role="switch" prop:checked=move || doing_enabled.get() on:change=move |_| doing_enabled.update(|value| *value = !*value) />
                        <span class="pop-rule-name"><CirclePlay size=15 />"Doing"</span>
                        <ArrowRight size=14 />
                        <select aria-label="List for cards marked doing" prop:disabled=move || !doing_enabled.get() prop:value=move || doing_target.get().to_string() on:change=move |ev| doing_target.set(event_target_value(&ev).parse().unwrap_or(fallback))>{choices.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select>
                    </label>
                    <label class="pop-rule">
                        <input class="filter-switch" type="checkbox" role="switch" prop:checked=move || hold_enabled.get() on:change=move |_| hold_enabled.update(|value| *value = !*value) />
                        <span class="pop-rule-name"><CirclePause size=15 />"On hold"</span>
                        <ArrowRight size=14 />
                        <select aria-label="List for cards marked on hold" prop:disabled=move || !hold_enabled.get() prop:value=move || hold_target.get().to_string() on:change=move |ev| hold_target.set(event_target_value(&ev).parse().unwrap_or(fallback))>{choices.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select>
                    </label>
                </div>
                // Display-only block (card 102): shows what happens when a card is moved
                // into a configured target list — the backend applies these statuses on
                // every cross-list move (mutate::check_task_state_on_moving_to_list), so
                // each row mirrors its saved routing rule above.
                <div class="pop-note workflow-move-status">
                    <p class="move-status-title">"It works the other way round too: moving a card into one of these lists sets its state."</p>
                    {move_status_row(&choices, b.move_card_on_mark_done, b.move_card_on_mark_done_to_list_id, "Done")}
                    {move_status_row(&choices, b.move_card_on_mark_doing, b.move_card_on_mark_doing_to_list_id, "Doing")}
                    {move_status_row(&choices, b.move_card_on_mark_on_hold, b.move_card_on_mark_on_hold_to_list_id, "On hold")}
                </div>
                <footer class="pop-foot">
                    <button class="btn primary" type="button" on:click=move |_| {
                        let m2 = m.clone();
                        leptos::task::spawn_local(async move {
                            match crate::ipc::save_board_workflow_rules(board_id, done_enabled.get(), done_target.get(), doing_enabled.get(), doing_target.get(), hold_enabled.get(), hold_target.get()).await {
                                Ok(()) => { set_status(m2.clone(), "Workflow routing saved"); refresh_board(m2).await; }
                                Err(e) => set_status(m2, format!("could not save workflow routing: {e}")),
                            }
                        });
                    }><Save size=14 />"Save routing"</button>
                </footer>
            </div>
        </details>
    }
}

/// One display-only row of the move-status block: checked when the routing rule is
/// enabled with a target list — moving a card into that list then applies the status.
pub(super) fn move_status_row(
    lists: &[taskitty_model::List],
    enabled: bool,
    target_id: i64,
    label: &'static str,
) -> impl IntoView {
    let active = enabled && target_id > 0;
    let hint = if !active {
        "rule off".to_string()
    } else {
        lists
            .iter()
            .find(|list| list.id == target_id)
            .map(|list| format!("when moved to “{}”", list.name))
            .unwrap_or_else(|| "no target list".to_string())
    };
    // Read-only, so it is a line of text with a state mark, not a greyed-out checkbox.
    view! {
        <p class="move-status-row" class:off=!active>
            {if active { view! { <Check size=14 /> }.into_any() } else { view! { <Minus size=14 /> }.into_any() }}
            <strong>{label}</strong>
            <span class="move-status-hint">{hint}</span>
        </p>
    }
}

pub(super) fn BulkOperations(m: AppModel, b: Board) -> impl IntoView {
    let lists = b.lists.clone();
    let source = RwSignal::new(lists.first().map(|list| list.id).unwrap_or_default());
    let destination = RwSignal::new(
        lists
            .get(1)
            .or_else(|| lists.first())
            .map(|list| list.id)
            .unwrap_or_default(),
    );
    view! {
        <details class="workflow-settings bulk-operations tb-tool tb-ovf tb-bulk" name="vh-tools" on:toggle=crate::header_tools::tool_toggled>
            <summary class="btn quiet tb-btn" title="Bulk list operations" aria-label="Bulk list operations"><ArrowRightLeft size=15 /><span class="tb-label">"Bulk list operations"</span></summary>
            <div class="workflow-popover tb-pop pop-sheet">
                <header class="pop-head">
                    <h4><ArrowRightLeft size=16 />"Bulk list operations"</h4>
                    <p>"Move every task of one list into another, or show or hide a list."</p>
                </header>
                <div class="pop-body pop-fields">
                    <label class="pop-field"><span>"From list"</span><select prop:value=move || source.get().to_string() on:change=move |ev| source.set(event_target_value(&ev).parse().unwrap_or_default())>{lists.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select></label>
                    <label class="pop-field"><span>"To list"</span><select prop:value=move || destination.get().to_string() on:change=move |ev| destination.set(event_target_value(&ev).parse().unwrap_or_default())>{lists.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select></label>
                </div>
                <footer class="pop-foot">
                    <button class="btn" type="button" on:click=move |_| { let m2 = m.clone(); let source_id = source.get(); let currently_hidden = b.lists.iter().find(|list| list.id == source_id).is_some_and(|list| list.hidden); leptos::task::spawn_local(async move { match crate::ipc::set_list_hidden(source_id, !currently_hidden).await { Ok(()) => { set_status(m2.clone(), if currently_hidden { "List shown" } else { "List hidden" }); refresh_board(m2).await; }, Err(e) => set_status(m2, format!("could not update list visibility: {e}")) } }); }><EyeOff size=14 />"Show or hide “From” list"</button>
                    <span class="meta-spacer"></span>
                    <button class="btn primary" type="button" on:click=move |_| { if !confirm("Move every task from the selected list to the destination?") { return; } let m2 = m.clone(); leptos::task::spawn_local(async move { match crate::ipc::move_all_tasks(source.get(), destination.get()).await { Ok(count) => { set_status(m2.clone(), format!("Moved {count} tasks")); refresh_board(m2).await; }, Err(e) => set_status(m2, format!("could not move tasks: {e}")) } }); }><ArrowRight size=14 />"Move all tasks"</button>
                </footer>
            </div>
        </details>
    }
}

/// "N tasks", or "M of N tasks" while a filter or list search hides cards. M
/// sums the backend match counts of every column, so it covers cards that are
/// not loaded yet; it shows only once every column has been counted.
fn board_task_summary(m: AppModel, task_total: i64) -> String {
    let Some(board) = m.board.get() else {
        return format!("{task_total} tasks");
    };
    let mut filtered = false;
    let mut matches: i64 = 0;
    for list in &board.lists {
        if crate::app::current_page_filter_tracked(m, list.id).is_none() {
            matches += list.task_total;
            continue;
        }
        filtered = true;
        match crate::app::column_match_count_tracked(m, list.id) {
            Some(count) => matches += count,
            None => return format!("… of {task_total} tasks"),
        }
    }
    if filtered {
        format!("{matches} of {task_total} tasks")
    } else {
        format!("{task_total} tasks")
    }
}
