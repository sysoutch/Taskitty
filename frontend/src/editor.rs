//! Card editor modal: title, description, start/due dates, done state, checklists,
//! move-to and delete. Field values live on [`AppModel`] so the modal can be
//! re-rendered (e.g. after a nested mutation) without losing input.

use leptos::prelude::*;
use leptos_shadcn_ui::{Button, ButtonSize, ButtonVariant, Checkbox, Input, Textarea};
use taskitty_model::{Attachment, Checklist, Member, Tag, Task};
use wasm_bindgen::{closure::Closure, JsCast};

use crate::app::{
    confirm, due_to_local_input, local_input_to_due, reopen_editor, set_status, AppModel,
};

/// Renders the modal overlay while `m.editing` is Some.
pub fn TaskEditorOverlay(m: AppModel) -> impl IntoView {
    view! {
        { move || match m.editing.get() {
            None => view! {}.into_any(),
            Some(t) => {
                // Parity wrapper (driven by AppModel::editor_gen): `open_editor`
                // bumps the generation on every open/re-open, so a fresh task
                // snapshot always lands in a structurally different container.
                // That forces tachys to fully replace the modal DOM instead of
                // rebuilding it in place around stale snapshot children (see
                // BoardArea for the rationale).
                if m.editor_gen.get() % 2 == 0 {
                    view! { <div style="display:contents">{editor_view(m.clone(), t)}</div> }.into_any()
                } else {
                    view! { <section style="display:contents">{editor_view(m.clone(), t)}</section> }.into_any()
                }
            }
        }}
    }
}

/// Fresh checklists of the task currently being edited, read from the live
/// board graph (`None` while no board is open). Re-reading on every change is
/// what lets nested mutations show up without rebuilding the whole modal.
fn fresh_checklists(m: AppModel, list_id: i64, task_id: i64) -> Option<Vec<Checklist>> {
    m.board
        .get()
        .and_then(|b| b.lists.into_iter().find(|l| l.id == list_id))
        .and_then(|l| l.tasks.into_iter().find(|t2| t2.id == task_id))
        .map(|t2| t2.checklists)
}

/// Fresh items of checklist `checklist_id`, read from the live board graph.
fn fresh_todos(m: AppModel, checklist_id: i64) -> Option<Vec<taskitty_model::Todo>> {
    let b = m.board.get()?;
    for l in &b.lists {
        for t2 in &l.tasks {
            if let Some(c) = t2.checklists.iter().find(|c| c.id == checklist_id) {
                return Some(c.todos.clone());
            }
        }
    }
    None
}

/// Opens a safe Markdown link clicked inside an editor field preview: reports
/// failures in the status bar and swallows the event so the click cannot
/// activate other UI (mirrors `handle_rich_link_click` for board cards).
fn open_editor_rich_link<T>(ev: &T, m: AppModel)
where
    T: wasm_bindgen::JsCast,
{
    let Some(href) = crate::app::anchor_url_from_event(ev) else { return };
    let ev = ev.unchecked_ref::<web_sys::Event>();
    ev.prevent_default();
    ev.stop_propagation();
    leptos::task::spawn_local(async move {
        if let Err(e) = crate::ipc::open_external(href).await {
            set_status(m, format!("could not open link: {e}"));
        }
    });
}

fn editor_view(m: AppModel, t: Task) -> AnyView {
    let other_lists = m
        .board
        .get()
        .map(|b| b.lists.into_iter().filter(|l| l.id != t.list_id).collect::<Vec<_>>())
        .unwrap_or_default();
    // Pre-copy everything the 'static closures below will need.
    let id = t.id;
    let source_list = t.list_id; // captured before completion routing may move the card (card 129)
    let is_hidden = t.hidden;
    let cover_attachment_id = t.cover_attachment_id;
    let snapshot = t.clone();
    // Completion note (latest post-done comment, else latest pre-done — see Task::completion_note) — mirrors the Progress Report convention.
    let done_note_text: Option<String> = t.completion_note().map(|c| c.message.clone());
    // Recurrence values intentionally stay local to this editor instance. They
    // are persisted with the card snapshot on Save, like title and due date.
    let repeat_enabled = RwSignal::new(t.repeat);
    let repeat_interval = RwSignal::new(t.repeat_interval.max(1).to_string());
    let repeat_unit = RwSignal::new(t.repeat_unit.clone().unwrap_or_else(|| "day".into()));
    let repeat_day_of_week = RwSignal::new(t.repeat_day_of_week.to_string());
    let repeat_ordinal_in_month = RwSignal::new(t.repeat_ordinal_in_month.to_string());
    let repeat_month_of_year = RwSignal::new(t.repeat_month_of_year.to_string());
    let mut repeat_end_task = t.clone();
    repeat_end_task.due_datetime = t.repeat_end_date_time.clone();
    let repeat_end = RwSignal::new(due_to_local_input(&repeat_end_task));
    // Textarea takes its initial text as a static `value` prop (a live closure
    // would re-render the field while typing); keep edit_desc in sync through
    // on_change, which is the only writer.
    let init_desc = m.edit_desc.get();
    // Attachment BLOBs stay out of the board graph and are fetched only when
    // their foldout is opened. The modal is rebuilt on every (re)open, so this
    // fresh signal always starts empty and never shows stale files.
    let attachments = RwSignal::new(Vec::<Attachment>::new());
    let attachments_loaded = RwSignal::new(false);
    view! {
        <div class="overlay" on:click=move |_| m.editing.set(None)>
            <div class="editor" on:click=move |ev| ev.stop_propagation() on:paste=move |ev| {
                // Pasting images anywhere in the editor attaches them to the card (card 89); a
                // multi-image paste attaches every file and keeps existing attachments (card 122).
                let files = crate::board::pasted_image_files(&ev);
                if files.is_empty() { return }
                ev.prevent_default();
                let m2 = m.clone();
                leptos::task::spawn_local(async move { paste_images_flow(m2, id, files).await });
            }>
                <header class="editor-head">
                    <div><span class="eyebrow">Task details</span><h3>Edit task</h3></div>
                    <button class="modal-close" title="Close" on:click=move |_| m.editing.set(None)>{ "×" }</button>
                </header>

                <label class="field">
                    <span>Title</span>
                    <textarea
                        class="task-title-input"
                        rows="1"
                        placeholder="Task title"
                        prop:value=move || m.edit_title.get()
                        on:input=move |ev| m.edit_title.set(crate::app::event_target_value(&ev))
                    ></textarea>
                    {move || if m.edit_title.get().trim().is_empty() { view! {}.into_any() } else { let html = crate::markdown::render_rich_inline(&m.edit_title.get()); view! { <div class="field-preview" on:click=move |ev| open_editor_rich_link(&ev, m.clone()) inner_html=html></div> }.into_any() }}
                </label>

                <div class="editor-quickbar">
                    <label class="field grow">
                        <span>Start date</span>
                        <Input
                            input_type="datetime-local"
                            value=m.edit_start
                            on_change=Callback::new(move |v: String| m.edit_start.set(v))
                        />
                    </label>
                    <label class="field grow">
                        <span>Due date</span>
                        <Input
                            input_type="datetime-local"
                            value=m.edit_due
                            on_change=Callback::new(move |v: String| m.edit_due.set(v))
                        />
                    </label>
                    <div class="editor-state-buttons" aria-label="Task workflow state">
                        <button class:active=t.done type="button" on:click=move |_| { let m2=m.clone(); leptos::task::spawn_local(async move { toggle_done_flow(m2, id, source_list).await }); }>{"Done"}</button>
                        <button class:active=t.doing type="button" on:click=move |_| { let m2=m.clone(); leptos::task::spawn_local(async move { toggle_doing_flow(m2, id).await }); }>{"Doing"}</button>
                        <button class:active=t.on_hold type="button" on:click=move |_| { let m2=m.clone(); leptos::task::spawn_local(async move { toggle_on_hold_flow(m2, id).await }); }>{"On hold"}</button>
                        <button class:active=t.released type="button" on:click=move |_| { let m2=m.clone(); leptos::task::spawn_local(async move { toggle_released_flow(m2, id).await }); }>{"Released"}</button>
                    </div>
                </div>

                <details class="editor-foldout" open>
                    <summary><span>"Description"</span><small>{if init_desc.trim().is_empty() { "Add context" } else { "Ready" }}</small></summary>
                    <label class="field editor-foldout-body">
                        <span class="sr-only">"Description"</span>
                        <Textarea placeholder="Add a more detailed description…" value=init_desc on_change=Callback::new(move |v: String| m.edit_desc.set(v)) />
                    </label>
                    {move || if m.edit_desc.get().trim().is_empty() { view! {}.into_any() } else { let html = crate::markdown::render_rich(&m.edit_desc.get()); view! { <div class="field-preview" on:click=move |ev| open_editor_rich_link(&ev, m.clone()) inner_html=html></div> }.into_any() }}
                </details>

                <details class="editor-foldout">
                    <summary><span>"Schedule & recurrence"</span><small>{if t.repeat { "Repeating" } else { "Optional" }}</small></summary>
                <section class="recurrence editor-foldout-body">
                    <div class="row recurrence-head">
                        <h4>Repeat schedule</h4>
                        <label class="field check">
                            <span>Repeat this card</span>
                            <Checkbox checked=repeat_enabled on_change=Callback::new(move |_| repeat_enabled.update(|enabled| *enabled = !*enabled)) />
                        </label>
                    </div>
                    {move || if repeat_enabled.get() {
                        view! {
                            <div class="recurrence-grid">
                                <label class="field"><span>Every</span><Input input_type="number" value=repeat_interval on_change=Callback::new(move |v: String| repeat_interval.set(v)) /></label>
                                <label class="field"><span>Unit</span><select prop:value=move || repeat_unit.get() on:change=move |ev| repeat_unit.set(crate::app::event_target_value(&ev))><option value="day">Days</option><option value="week">Weeks</option><option value="month">Months</option><option value="year">Years</option></select></label>
                                <label class="field"><span>Weekday (0-6)</span><Input input_type="number" value=repeat_day_of_week on_change=Callback::new(move |v: String| repeat_day_of_week.set(v)) /></label>
                                <label class="field"><span>Month ordinal</span><Input input_type="number" value=repeat_ordinal_in_month on_change=Callback::new(move |v: String| repeat_ordinal_in_month.set(v)) /></label>
                                <label class="field"><span>Month (1-12)</span><Input input_type="number" value=repeat_month_of_year on_change=Callback::new(move |v: String| repeat_month_of_year.set(v)) /></label>
                                <label class="field"><span>Ends</span><Input input_type="datetime-local" value=repeat_end on_change=Callback::new(move |v: String| repeat_end.set(v)) /></label>
                            </div>
                            <p class="muted small">The schedule is saved with this card. Completing it does not create a new card automatically.</p>
                        }.into_any()
                    } else { view! { <p class="muted small">Enable a daily, weekly, monthly, or yearly schedule.</p> }.into_any() }}
                </section>
                </details>

                <details class="editor-foldout"><summary><span>"Tags & estimates"</span><small>{format!("{} assigned", t.tags.len())}</small></summary>{tag_section(m, &t)}</details>

                <details class="editor-foldout"><summary><span>"Members"</span><small>{format!("{} assigned", t.members.len())}</small></summary>{member_section(m, &t)}</details>

                <details class="editor-foldout"><summary><span>"Checklists"</span><small>{format!("{} list(s)", t.checklists.len())}</small></summary><section class="checklist editor-foldout-body">
                    <h4>Checklists</h4>
                    // Re-read from the live board graph (see `fresh_checklists`).
                    { move || match fresh_checklists(m, t.list_id, id) {
                        None => view! {}.into_any(),
                        Some(cs) if cs.is_empty() => {
                            view! { <p class="muted small">No checklists yet.</p> }.into_any()
                        }
                        Some(cs) => cs
                            .iter()
                            .map(|c| checklist_view(m.clone(), c))
                            .collect::<Vec<_>>()
                            .into_any(),
                    }}
                    <div class="row">
                        <Input
                            placeholder="New checklist…"
                            value=m.new_checklist_text
                            on_change=Callback::new(move |v: String| m.new_checklist_text.set(v))
                        />
                        <Button
                            variant=ButtonVariant::Secondary
                            on_click=Callback::new(move |_| {
                                let m2 = m.clone();
                                let name = m.new_checklist_text.get().trim().to_string();
                                if !name.is_empty() {
                                    m.new_checklist_text.set(String::new());
                                    leptos::task::spawn_local(async move { add_checklist_flow(m2, id, name).await });
                                }
                            })
                        >+
                        </Button>
                    </div>
                </section></details>

                <section class="editor-activity">
                    <div><strong>"Activity"</strong><small>{format!("{} comment(s)", t.comments.len())}</small></div>
                    {if let Some(note_text) = &done_note_text { view! { <p class="done-note-preview"><span class="done-note-badge">{"Completion note"}</span><span>{note_text.clone()}</span></p> }.into_any() } else { view! {}.into_any() }}
                    <button class="btn" type="button" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { crate::app::ensure_detail(m2, id).await; }); m.comments_task_id.set(Some(id)); m.comments_pinned.set(false); }>{if t.comments.is_empty() { "Start discussion" } else { "Open comments" }}</button>
                </section>

                { if other_lists.is_empty() {
                    view! {}.into_any()
                } else {
                    view! {
                        <details class="editor-foldout"><summary><span>"Move or visibility"</span><small>"Board controls"</small></summary><div class="row editor-foldout-body">
                            <span class="muted small">Move to:</span>
                            { other_lists.iter().map(|l| {
                                let name = l.name.clone();
                                let id = l.id;
                                view! {
                                    <Button
                                        size=ButtonSize::Sm
                                        variant=ButtonVariant::Outline
                                        on_click=Callback::new(move |_| {
                                            let m2 = m.clone();
                                            leptos::task::spawn_local(async move { move_task_flow(m2, t.id, id).await });
                                        })
                                    >{ format!("\u{2192} {name}") }</Button>
                                }
                            }).collect::<Vec<_>>()}
                        </div></details>
                    }.into_any()
                }}

                <details class="editor-foldout" on:toggle=move |ev| { let open = ev.target().and_then(|target| target.dyn_into::<web_sys::Element>().ok()).map(|element| element.has_attribute("open")).unwrap_or(false); if open && !attachments_loaded.get_untracked() { attachments_loaded.set(true); let m2=m; leptos::task::spawn_local(async move { match crate::ipc::card_attachments(id).await { Ok(items) => attachments.set(items), Err(error) => set_status(m2, format!("could not load attachments: {error}")), } }); } }><summary><span>"Attachments"</span><small>"Files & cover"</small></summary><section class="attachments editor-foldout-body">
                    <h4>{ "Attachments".to_string() }</h4>
                    {move || {
                        if !attachments_loaded.get() {
                            view! { <p class="muted small">"Open this section to load files."</p> }.into_any()
                        } else if attachments.get().is_empty() {
                            view! { <p class="muted small">{ "No files attached yet.".to_string() }</p> }.into_any()
                        } else {
                            let items = attachments.get();
                            items.iter().map(|a| attachment_view(m, a, id, cover_attachment_id)).collect::<Vec<_>>().into_any()
                        }
                    }}
                    // A label styled as a button opens the native file picker.
                    <label class="att-add">
                        { "+ Add a file".to_string() }
                        <input
                            type="file"
                            style="display:none"
                            on:change=move |ev| {
                                let Some(target) = ev.target() else { return };
                                let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() else { return };
                                if let Some(file) = input.files().and_then(|f| f.item(0)) {
                                    let m2 = m;
                                    leptos::task::spawn_local(async move { upload_picked_file(m2, id, file).await });
                                }
                                // Allow picking the same file twice in a row.
                                let _ = input.set_value("");
                            }
                        />
                    </label>
                </section></details>

                <footer class="row editor-actions">
                    <Button
                        on_click=Callback::new(move |_| {
                            let m2 = m.clone();
                            let snap = snapshot.clone();
                            leptos::task::spawn_local(async move { save_task_flow(m2, snap, repeat_enabled, repeat_interval, repeat_unit, repeat_day_of_week, repeat_ordinal_in_month, repeat_month_of_year, repeat_end).await });
                        })
                    >
                        Save
                    </Button>
                    <Button
                        variant=ButtonVariant::Destructive
                        on_click=Callback::new(move |_| {
                            if confirm("Delete this task?") {
                                let m2 = m.clone();
                                leptos::task::spawn_local(async move { delete_task_flow(m2, id).await });
                            }
                        })
                    >
                        Delete task
                    </Button>
                    <Button
                        variant=ButtonVariant::Secondary
                        on_click=Callback::new(move |_| {
                            let m2 = m.clone();
                            leptos::task::spawn_local(async move {
                                match crate::ipc::set_task_hidden(id, !is_hidden).await {
                                    Ok(()) => { set_status(m2.clone(), if is_hidden { "Task shown" } else { "Task hidden" }); m2.editing.set(None); crate::app::refresh_task_details(m2, id).await; }
                                    Err(e) => set_status(m2, format!("could not update task visibility: {e}")),
                                }
                            });
                        })
                    >{if is_hidden { "Show task" } else { "Hide task" }}</Button>
                    <span class="spacer"></span>
                    <Button variant=ButtonVariant::Secondary on_click=Callback::new(move |_| m.editing.set(None))>Close</Button>
                </footer>
            </div>
        </div>
    }
    .into_any()
}

/// Match keywords for a tag name (card 121): the tag's own name plus — for the
/// "bug" tag — "fix", since fixing something is bug work.
fn tag_match_keywords(tag_name: &str) -> Vec<String> {
    let lower = tag_name.to_lowercase();
    let mut keywords = vec![lower];
    if keywords[0] == "bug" {
        keywords.push("fix".to_string());
    }
    keywords
}

/// Board tags suggested from the card's text (card 103, extended by card 121):
/// unassigned board tags whose name — or one of its extra match keywords — appears
/// case-insensitively in the task name or description. Shared by the editor's
/// "Suggested from text" row and the save-time auto-assignment.
pub fn suggested_tags(board_tags: &[Tag], assigned_ids: &[i64], name: &str, description: Option<&str>) -> Vec<Tag> {
    let haystack = format!("{} {}", name, description.unwrap_or_default()).to_lowercase();
    board_tags.iter()
        .filter(|tag| !assigned_ids.contains(&tag.id) && !tag.name.is_empty())
        .filter(|tag| tag_match_keywords(&tag.name).iter().any(|keyword| haystack.contains(keyword.as_str())))
        .cloned()
        .collect()
}

fn tag_section(m: AppModel, task: &Task) -> AnyView {
    let card_id = task.id;
    let board_id = m.selected.get();
    let assigned = task.tags.clone();
    let assigned_ids = assigned.iter().map(|tag| tag.id).collect::<Vec<_>>();
    let board_tags = m.board.get().map(|board| board.tags).unwrap_or_default();
    let available: Vec<Tag> = board_tags.iter().filter(|tag| !assigned_ids.contains(&tag.id)).cloned().collect();
    // Auto-suggest (card 103, extended by card 121): unassigned board tags whose name appears in the card's
    // name or description, so a matching tag can be applied with one click.
    let suggested = suggested_tags(&board_tags, &assigned_ids, &task.name, task.description.as_deref());
    let new_tag = RwSignal::new(String::new());
    view! {
        <section class="tag-editor">
            <h4>"Tags and estimates"</h4>
            <p class="muted small">"Use a duration-bearing tag to include this card in Project Outlook."</p>
            <div class="tag-editor-rows">{assigned.into_iter().map(|tag| tag_row(m, card_id, tag)).collect::<Vec<_>>()}</div>
            {if suggested.is_empty() { view! {}.into_any() } else { view! { <div class="tag-editor-suggested"><span class="muted small">"Suggested from text:"</span>{suggested.into_iter().map(|tag| { let tag_id = tag.id; let name = tag.name.clone(); view! { <button class="chip suggested" type="button" title="Tag name found in this card's text — click to assign" on:click=move |_| { let m2 = m; leptos::task::spawn_local(async move { assign_tag_flow(m2, card_id, tag_id).await; }); }>{name}</button> } }).collect::<Vec<_>>()}</div> }.into_any() }}
            {if available.is_empty() { view! {}.into_any() } else { view! { <div class="tag-editor-available"><span class="muted small">"Add existing:"</span>{available.into_iter().map(|tag| { let tag_id = tag.id; let name = tag.name.clone(); view! { <button class="chip" type="button" on:click=move |_| { let m2 = m; leptos::task::spawn_local(async move { assign_tag_flow(m2, card_id, tag_id).await; }); }>{name}</button> } }).collect::<Vec<_>>()}</div> }.into_any() }}
            <div class="row tag-editor-create"><input class="text" placeholder="New tag…" prop:value=move || new_tag.get() on:input=move |ev| new_tag.set(crate::app::event_target_value(&ev))/><button class="btn" type="button" on:click=move |_| { let name = new_tag.get().trim().to_string(); if name.is_empty() || board_id == 0 { return; } new_tag.set(String::new()); let m2 = m; leptos::task::spawn_local(async move { create_and_assign_tag_flow(m2, card_id, board_id, name).await; }); }>{"Create and add"}</button></div>
        </section>
    }.into_any()
}

fn tag_row(m: AppModel, card_id: i64, tag: Tag) -> AnyView {
    let enabled = RwSignal::new(tag.use_estimated_completion_duration);
    let min = RwSignal::new(tag.min_estimated_completion_time.to_string());
    let max = RwSignal::new(tag.max_estimated_completion_time.to_string());
    let unit = RwSignal::new(tag.min_estimated_completion_time_unit.clone().unwrap_or_else(|| "hours".into()));
    let tag_id = tag.id;
    let tag_name = tag.name.clone();
    view! { <article class="tag-editor-row"><div class="tag-editor-row-head"><strong>{tag_name}</strong><button class="icon-btn danger" type="button" title="Remove tag from this card" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { remove_tag_flow(m2, card_id, tag_id).await; }); }>{"×"}</button></div><label class="tag-estimate-toggle"><input type="checkbox" prop:checked=move || enabled.get() on:change=move |_| enabled.update(|value| *value = !*value)/>" Include in Project Outlook"</label><div class="tag-estimate-fields"><label>"Min"<input type="number" min="0" step="0.25" prop:value=move || min.get() on:input=move |ev| min.set(crate::app::event_target_value(&ev))/></label><label>"Max"<input type="number" min="0" step="0.25" prop:value=move || max.get() on:input=move |ev| max.set(crate::app::event_target_value(&ev))/></label><label>"Unit"<select prop:value=move || unit.get() on:change=move |ev| unit.set(crate::app::event_target_value(&ev))><option value="minutes">"Minutes"</option><option value="hours">"Hours"</option><option value="days">"Days"</option><option value="weeks">"Weeks"</option></select></label><button class="btn" type="button" on:click=move |_| { let mut update = tag.clone(); update.use_estimated_completion_duration = enabled.get(); update.min_estimated_completion_time = min.get().parse().unwrap_or(0.0); update.max_estimated_completion_time = max.get().parse().unwrap_or(update.min_estimated_completion_time); update.min_estimated_completion_time_unit = Some(unit.get()); update.max_estimated_completion_time_unit = Some(unit.get()); let m2=m; leptos::task::spawn_local(async move { save_tag_flow(m2, card_id, update).await; }); }>{"Save estimate"}</button></div></article> }.into_any()
}

async fn assign_tag_flow(m: AppModel, card_id: i64, tag_id: i64) { match crate::ipc::add_tag_to_card(card_id, tag_id).await { Ok(()) => refresh_editor_after_tag_change(m, card_id).await, Err(error) => set_status(m, format!("could not add tag: {error}")), } }
async fn remove_tag_flow(m: AppModel, card_id: i64, tag_id: i64) { match crate::ipc::remove_tag_from_card(card_id, tag_id).await { Ok(()) => refresh_editor_after_tag_change(m, card_id).await, Err(error) => set_status(m, format!("could not remove tag: {error}")), } }
async fn create_and_assign_tag_flow(m: AppModel, card_id: i64, board_id: i64, name: String) { match crate::ipc::create_tag(board_id, name, None).await { Ok(tag_id) => match crate::ipc::add_tag_to_card(card_id, tag_id).await { Ok(()) => { crate::app::refresh_board(m).await; refresh_editor_after_tag_change(m, card_id).await; }, Err(error) => set_status(m, format!("could not assign new tag: {error}")), }, Err(error) => set_status(m, format!("could not create tag: {error}")), } }
async fn save_tag_flow(m: AppModel, card_id: i64, tag: Tag) { match crate::ipc::save_tag(&tag).await { Ok(()) => { crate::app::refresh_board(m).await; refresh_editor_after_tag_change(m, card_id).await; }, Err(error) => set_status(m, format!("could not save tag estimate: {error}")), } }

async fn refresh_editor_after_tag_change(m: AppModel, card_id: i64) {
    crate::app::refresh_task_details(m, card_id).await;
    crate::app::reopen_editor(m, card_id).await;
}

fn member_section(m: AppModel, task: &Task) -> AnyView {
    let card_id = task.id;
    let assigned = task.members.clone();
    let assigned_ids = assigned.iter().map(|member| member.id).collect::<Vec<_>>();
    let all_members = m.members.get();
    let available = all_members.iter().filter(|member| !assigned_ids.contains(&member.id)).cloned().collect::<Vec<_>>();
    let new_member = RwSignal::new(String::new());
    view! {
        <section class="member-editor">
            <h4>"Members"</h4>
            <p class="muted small">"Assign people to this card, then maintain their name and role without leaving the task."</p>
            <div class="member-editor-rows">{assigned.into_iter().map(|member| assigned_member_row(m, card_id, member)).collect::<Vec<_>>()}</div>
            {if available.is_empty() { view! {}.into_any() } else { view! { <div class="member-editor-available"><span class="muted small">"Assign existing:"</span>{available.into_iter().map(|member| { let id = member.id; let name = member.name.clone(); view! { <button class="chip" type="button" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { assign_member_flow(m2, card_id, id).await; }); }>{name}</button> } }).collect::<Vec<_>>()}</div> }.into_any() }}
            <div class="row member-editor-create"><input class="text" placeholder="New member…" prop:value=move || new_member.get() on:input=move |ev| new_member.set(crate::app::event_target_value(&ev))/><button class="btn" type="button" on:click=move |_| { let name = new_member.get().trim().to_string(); if name.is_empty() { return; } new_member.set(String::new()); let m2=m; leptos::task::spawn_local(async move { create_and_assign_member_flow(m2, card_id, name).await; }); }>{"Create and assign"}</button></div>
            {if all_members.is_empty() { view! {}.into_any() } else { view! { <details class="member-editor-manage"><summary>"Manage members"</summary><div class="member-editor-manage-list">{all_members.into_iter().map(|member| member_manage_row(m, card_id, member)).collect::<Vec<_>>()}</div></details> }.into_any() }}
        </section>
    }.into_any()
}

fn assigned_member_row(m: AppModel, card_id: i64, member: Member) -> AnyView {
    let member_id = member.id;
    let description = member.description.clone().unwrap_or_default();
    view! { <article class="member-editor-row"><span class="member-initial" aria-hidden="true">{member.name.chars().next().unwrap_or('?').to_ascii_uppercase().to_string()}</span><div><strong>{member.name}</strong>{if description.is_empty() { view! {}.into_any() } else { view! { <small>{description}</small> }.into_any() }}</div><button class="icon-btn danger" type="button" title="Remove member from this card" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { remove_member_from_card_flow(m2, card_id, member_id).await; }); }>{"×"}</button></article> }.into_any()
}

fn member_manage_row(m: AppModel, card_id: i64, member: Member) -> AnyView {
    let member_id = member.id;
    let initial = member.name.chars().next().unwrap_or('?').to_ascii_uppercase().to_string();
    let avatar_preview = member.avatar.as_deref().and_then(image_data_url);
    let name = RwSignal::new(member.name);
    let description = RwSignal::new(member.description.unwrap_or_default());
    view! { <article class="member-manage-row"><label class="member-avatar-upload" title="Choose an avatar image">{match avatar_preview { Some(url) => view! { <img src=url alt="" /> }.into_any(), None => view! { <span>{initial}</span> }.into_any() }}<input type="file" accept="image/*" style="display:none" on:change=move |ev| { let Some(target) = ev.target() else { return }; let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() else { return }; if let Some(file) = input.files().and_then(|files| files.item(0)) { let m2=m; leptos::task::spawn_local(async move { upload_member_avatar_flow(m2, card_id, member_id, file).await; }); } let _ = input.set_value(""); }/></label><input class="text" aria-label="Member name" prop:value=move || name.get() on:input=move |ev| name.set(crate::app::event_target_value(&ev))/><input class="text" aria-label="Member role or description" placeholder="Role or description" prop:value=move || description.get() on:input=move |ev| description.set(crate::app::event_target_value(&ev))/><button class="btn" type="button" on:click=move |_| { let trimmed = name.get().trim().to_string(); if trimmed.is_empty() { set_status(m, "member name cannot be empty"); return; } let role = description.get().trim().to_string(); let m2=m; leptos::task::spawn_local(async move { save_member_flow(m2, card_id, member_id, trimmed, role).await; }); }>{"Save"}</button><button class="icon-btn danger" type="button" title="Delete member from every task" on:click=move |_| { if confirm("Delete this member from every assigned card?") { let m2=m; leptos::task::spawn_local(async move { delete_member_flow(m2, card_id, member_id).await; }); } }>{"×"}</button></article> }.into_any()
}

async fn refresh_editor_after_member_change(m: AppModel, card_id: i64) {
    match crate::ipc::list_members().await { Ok(members) => m.members.set(members), Err(error) => set_status(m, format!("could not refresh members: {error}")), }
    crate::app::refresh_board(m).await;
    crate::app::refresh_task_details(m, card_id).await;
    crate::app::reopen_editor(m, card_id).await;
}

async fn assign_member_flow(m: AppModel, card_id: i64, member_id: i64) { match crate::ipc::add_member_to_card(card_id, member_id).await { Ok(()) => refresh_editor_after_member_change(m, card_id).await, Err(error) => set_status(m, format!("could not assign member: {error}")), } }
async fn remove_member_from_card_flow(m: AppModel, card_id: i64, member_id: i64) { match crate::ipc::remove_member_from_card(card_id, member_id).await { Ok(()) => refresh_editor_after_member_change(m, card_id).await, Err(error) => set_status(m, format!("could not remove member: {error}")), } }
async fn create_and_assign_member_flow(m: AppModel, card_id: i64, name: String) { match crate::ipc::create_member(name).await { Ok(member_id) => assign_member_flow(m, card_id, member_id).await, Err(error) => set_status(m, format!("could not create member: {error}")), } }
async fn save_member_flow(m: AppModel, card_id: i64, member_id: i64, name: String, description: String) { match crate::ipc::save_member(member_id, name, if description.is_empty() { None } else { Some(description) }).await { Ok(1) => refresh_editor_after_member_change(m, card_id).await, Ok(_) => set_status(m, "member no longer exists"), Err(error) => set_status(m, format!("could not save member: {error}")), } }
async fn delete_member_flow(m: AppModel, card_id: i64, member_id: i64) { match crate::ipc::remove_member(member_id).await { Ok(1) => refresh_editor_after_member_change(m, card_id).await, Ok(_) => set_status(m, "member no longer exists"), Err(error) => set_status(m, format!("could not delete member: {error}")), } }

async fn upload_member_avatar_flow(m: AppModel, card_id: i64, member_id: i64, file: web_sys::File) {
    let buffer = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await { Ok(value) => value, Err(_) => { set_status(m, "could not read avatar image"); return; } };
    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
    if image_data_url(&bytes).is_none() { set_status(m, "choose a PNG, JPEG, GIF, or WebP avatar image"); return; }
    match crate::ipc::save_member_avatar(member_id, Some(bytes)).await { Ok(1) => refresh_editor_after_member_change(m, card_id).await, Ok(_) => set_status(m, "member no longer exists"), Err(error) => set_status(m, format!("could not save avatar: {error}")), }
}

/// Renders one checklist with its items. Items are re-read from the live board
/// graph on every change, so toggles/adds/removes show up in place. The inline
/// rename state is local to this render: while editing nothing else mutates the
/// data (so no re-render happens), and a committed rename re-opens the editor
/// with a fresh snapshot that starts un-renaming.
fn checklist_view(m: AppModel, c: &Checklist) -> AnyView {
    let cid = c.id;
    let name0 = c.name.clone();
    let renaming = RwSignal::new(false);
    let draft = RwSignal::new(name0.clone());
    view! {
        <div class="check">
            <div class="row check-head">
                { move || if renaming.get() {
                    let m2 = m.clone();
                    view! {
                        <input
                            class="rename"
                            data-rename-id=cid
                            aria-label="Checklist name"
                            prop:value=move || draft.get()
                            on:input=move |ev| draft.set(crate::app::event_target_value(&ev))
                            on:click=move |ev| crate::app::stop_propagation(&ev)
                            on:keydown=move |ev| {
                                if ev.key() == "Enter" {
                                    ev.prevent_default();
                                    renaming.set(false);
                                    let name = draft.get().trim().to_string();
                                    leptos::task::spawn_local(async move { rename_checklist_flow(m2, cid, name).await });
                                } else if ev.key() == "Escape" {
                                    // Cancel the rename without letting the app-root Escape
                                    // handler close the whole editor overlay.
                                    ev.stop_propagation();
                                    renaming.set(false);
                                }
                            }
                            on:blur=move |_| {
                                if !renaming.get() { return; } // already committed/cancelled via Enter/Escape
                                let m2 = m.clone();
                                let name = draft.get().trim().to_string();
                                leptos::task::spawn_local(async move { rename_checklist_flow(m2, cid, name).await });
                            }
                        />
                    }.into_any()
                } else {
                    view! { <strong>{name0.to_string()}</strong> }.into_any()
                }}
                { move || if renaming.get() {
                    view! {}.into_any()
                } else {
                    let m2 = m.clone();
                    view! {
                        <button class="icon-btn" title="Rename checklist" on:click=move |_| { renaming.set(true); focus_rename_input(cid); }>{ "\u{270E}".to_string() }</button>
                        <button
                            class="icon-btn danger"
                            title="Remove checklist"
                            on:click=move |_| {
                                if confirm("Remove this checklist?") {
                                    leptos::task::spawn_local(async move { remove_checklist_flow(m2, cid).await });
                                }
                            }
                        >{ "\u{1F5D1}".to_string() }</button>
                    }.into_any()
                }}
            </div>
            { move || match fresh_todos(m, cid) {
                None => view! {}.into_any(),
                Some(tds) => tds
                    .iter()
                    .map(|td| todo_view(m.clone(), td))
                    .collect::<Vec<_>>()
                    .into_any(),
            }}
            <div class="row">
                <Input
                    placeholder="Add an item…"
                    value=m.new_todo_text
                    on_change=Callback::new(move |v: String| m.new_todo_text.set(v))
                />
                <Button
                    variant=ButtonVariant::Secondary
                    on_click=Callback::new(move |_| {
                        let name = m.new_todo_text.get().trim().to_string();
                        if !name.is_empty() {
                            let m2 = m.clone();
                            m.new_todo_text.set(String::new());
                            leptos::task::spawn_local(async move { add_todo_flow(m2, cid, name).await });
                        }
                    })
                >+
                </Button>
            </div>
        </div>
    }
    .into_any()
}

fn todo_view(m: AppModel, td: &taskitty_model::Todo) -> AnyView {
    let tid = td.id;
    let done0 = td.done;
    // Static per-render signal: the item re-renders from a fresh snapshot anyway.
    let checked = RwSignal::new(done0);
    // `classes!` is gone in this Leptos version — compute static classes instead.
    let name_class: &'static str = if done0 { "todo-name done" } else { "todo-name" };
    // Inline rename state, same lifetime rules as checklist_view above.
    let renaming = RwSignal::new(false);
    let name0 = td.name.clone();
    let draft = RwSignal::new(name0.clone());
    view! {
        <label class="todo">
            <Checkbox
                checked=checked
                on_change=Callback::new(move |_| {
                    let m2 = m.clone();
                    leptos::task::spawn_local(async move { toggle_todo_flow(m2, tid).await });
                })
            />
            { move || if renaming.get() {
                let m2 = m.clone();
                view! {
                    <input
                        class="rename"
                        data-rename-id=tid
                        aria-label="Item name"
                        prop:value=move || draft.get()
                        on:input=move |ev| draft.set(crate::app::event_target_value(&ev))
                        on:click=move |ev| crate::app::stop_propagation(&ev)
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                ev.prevent_default();
                                renaming.set(false);
                                let name = draft.get().trim().to_string();
                                leptos::task::spawn_local(async move { rename_todo_flow(m2, tid, name).await });
                            } else if ev.key() == "Escape" {
                                // Cancel the rename without letting the app-root Escape
                                // handler close the whole editor overlay.
                                ev.stop_propagation();
                                renaming.set(false);
                            }
                        }
                        on:blur=move |_| {
                            if !renaming.get() { return; } // already committed/cancelled via Enter/Escape
                            let m2 = m.clone();
                            let name = draft.get().trim().to_string();
                            leptos::task::spawn_local(async move { rename_todo_flow(m2, tid, name).await });
                        }
                    />
                }.into_any()
            } else {
                view! { <span class=name_class>{name0.to_string()}</span> }.into_any()
            }}
            { move || if renaming.get() {
                view! {}.into_any()
            } else {
                let m2 = m.clone();
                view! {
                    <button class="icon-btn" title="Rename item" on:click=move |_| { renaming.set(true); focus_rename_input(tid); }>{ "\u{270E}".to_string() }</button>
                    <button
                        class="icon-btn"
                        title="Remove item"
                        on:click=move |_| {
                            leptos::task::spawn_local(async move { remove_todo_flow(m2, tid).await });
                        }
                    >{ "\u{2715}".to_string() }</button>
                }.into_any()
            }}
        </label>
    }
    .into_any()
}

/// Auto-focuses a freshly mounted inline rename input (next macrotask). A
/// NodeRef::on_load would panic here: tachys 0.2 only supports one mount cycle
/// per ref and these inputs remount every time the editor re-opens.
fn focus_rename_input(id: i64) {
    if let Some(window) = web_sys::window() {
        let focus_window = window.clone();
        let selector = format!("[data-rename-id='{}']", id);
        let callback = Closure::once_into_js(move || {
            if let Some(doc) = focus_window.document() {
                if let Ok(Some(input)) = doc.query_selector(&selector) {
                    if let Some(el) = input.dyn_ref::<web_sys::HtmlElement>() { let _ = el.focus(); }
                }
            }
        });
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
    }
}

// ---------------------------------------------------------------------------
// Editor flows
// ---------------------------------------------------------------------------

/// Persists scalar edits (title/description/start date/due date/recurrence) via `save_task`.
async fn save_task_flow(m: AppModel, mut t: Task, repeat_enabled: RwSignal<bool>, repeat_interval: RwSignal<String>, repeat_unit: RwSignal<String>, repeat_day_of_week: RwSignal<String>, repeat_ordinal_in_month: RwSignal<String>, repeat_month_of_year: RwSignal<String>, repeat_end: RwSignal<String>) {
    let title = m.edit_title.get().trim().to_string();
    if title.is_empty() {
        set_status(m, "Title cannot be empty");
        return;
    }
    t.name = title;
    let desc = m.edit_desc.get().trim().to_string();
    t.description = if desc.is_empty() { None } else { Some(desc) };
    let start = local_input_to_due(&m.edit_start.get());
    t.has_start_date = start.is_some();
    t.start_datetime = start;
    let due = local_input_to_due(&m.edit_due.get());
    t.has_due_date = due.is_some();
    t.due_datetime = due;
    t.repeat = repeat_enabled.get();
    t.repeat_interval = repeat_interval.get().trim().parse::<i64>().unwrap_or(1).max(1);
    t.repeat_unit = Some(repeat_unit.get());
    t.repeat_day_of_week = repeat_day_of_week.get().trim().parse().unwrap_or(0).clamp(0, 6);
    t.repeat_ordinal_in_month = repeat_ordinal_in_month.get().trim().parse().unwrap_or(0).max(0);
    t.repeat_month_of_year = repeat_month_of_year.get().trim().parse().unwrap_or(0).clamp(0, 12);
    t.repeat_end_date_time = local_input_to_due(&repeat_end.get());

    match crate::ipc::save_task(&t).await {
        Ok(()) => {}
        Err(e) => {
            set_status(m, format!("could not save card: {e}"));
            return;
        }
    }
    // Auto-assign text-suggested tags (card 121): only when both the workspace
    // preference and this board's option are enabled. Already-assigned tags are
    // excluded by `suggested_tags`, so repeated saves never duplicate them.
    let mut auto_assigned = 0usize;
    if m.auto_assign_tags_ws.get() {
        if let Some(board) = m.board.get().filter(|board| board.auto_assign_suggested_tags) {
            let assigned_ids: Vec<i64> = t.tags.iter().map(|tag| tag.id).collect();
            for tag in suggested_tags(&board.tags, &assigned_ids, &t.name, t.description.as_deref()) {
                if crate::ipc::add_tag_to_card(t.id, tag.id).await.is_ok() {
                    auto_assigned += 1;
                }
            }
        }
    }
    set_status(m, if auto_assigned == 0 { "Card saved".to_string() } else { format!("Card saved — {} suggested tag{} assigned", auto_assigned, if auto_assigned == 1 { "" } else { "s" }) });
    m.editing.set(None);
    // Scalar saves never move the card — patch the authoritative row + resident graph in place instead of a full board refetch.
    crate::app::refresh_task_details(m, t.id).await;
}

async fn toggle_done_flow(m: AppModel, task_id: i64, source_list_id: i64) {
    match crate::ipc::toggle_done(task_id).await {
        Ok(done) => {
            m.edit_done.set(done);
            crate::app::reconcile_task(m, task_id).await; // workflow routing may have moved the card
            reopen_editor(m, task_id).await; // fresh snapshot from resident/cache state (done_datetime stamped)
            if done { m.done_note_task.set(Some(crate::app::DoneNoteTarget { task_id, source_list_id })); }
        }
        Err(e) => set_status(m, format!("could not toggle done: {e}")),
    }
}

async fn toggle_doing_flow(m: AppModel, task_id: i64) {
    match crate::ipc::toggle_doing(task_id).await {
        Ok(doing) => {
            m.edit_doing.set(doing);
            crate::app::reconcile_task(m, task_id).await; // workflow routing may have moved the card
            reopen_editor(m, task_id).await; // auto-move may have changed the list
        }
        Err(e) => set_status(m, format!("could not toggle doing: {e}")),
    }
}

async fn toggle_on_hold_flow(m: AppModel, task_id: i64) {
    match crate::ipc::toggle_on_hold(task_id).await {
        Ok(on_hold) => {
            m.edit_onhold.set(on_hold);
            crate::app::reconcile_task(m, task_id).await; // workflow routing may have moved the card
            reopen_editor(m, task_id).await; // auto-move may have changed the list
        }
        Err(e) => set_status(m, format!("could not toggle on hold: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Attachments (Unity: card "Attachments" section with file previews)
// ---------------------------------------------------------------------------

/// One attachment row in the editor: image preview when the stored bytes are a
/// known image format, name/size and a remove button.
fn attachment_view(m: AppModel, a: &Attachment, task_id: i64, cover_attachment_id: Option<i64>) -> AnyView {
    let aid = a.id;
    let name = if a.name.trim().is_empty() { "file".to_string() } else { a.name.clone() };
    let size_bytes = a.file.as_ref().map(|b| b.len()).unwrap_or(0);
    // Sniff image magic bytes so previews work without a stored MIME type.
    let preview: Option<String> = a.file.as_ref().and_then(|b| image_data_url(b));
    let is_cover = cover_attachment_id == Some(aid);
    let attachment = a.clone();
    let metadata_name = RwSignal::new(attachment.name.clone());
    let metadata_description = RwSignal::new(attachment.description.clone().unwrap_or_default());
    let metadata_path = RwSignal::new(attachment.file_path.clone());
    let metadata_asset_guid = RwSignal::new(attachment.asset_guid.clone());
    let metadata_link = RwSignal::new(attachment.link.clone().unwrap_or_default());
    let metadata_absolute = RwSignal::new(attachment.is_absolute_path);
    view! {
        <div class="att-row">
            {if let Some(src) = &preview {
                view! { <img class="att-thumb" src=src.clone() alt="" /> }.into_any()
            } else {
                view! { <span class="att-ico">{ "\u{1F4C4}".to_string() }</span> }.into_any()
            }}
            <div class="att-meta">
                <strong>{name}</strong>
                <span class="muted small">{format_size(size_bytes)}</span>
            </div>
            {cover_button(m, task_id, aid, is_cover, preview.is_some())}
            <button
                class="icon-btn danger"
                title="Remove file"
                on:click=move |_| {
                    if confirm("Remove this file?") {
                        let m2 = m;
                        leptos::task::spawn_local(async move { remove_attachment_flow(m2, task_id, aid).await });
                    }
                }
            >{ "\u{1F5D1}".to_string() }</button>
        </div>
        <details class="attachment-metadata">
            <summary>{ "Attachment details".to_string() }</summary>
            <div class="attachment-metadata-grid">
                <label class="field"><span>Name</span><Input value=metadata_name on_change=Callback::new(move |v: String| metadata_name.set(v)) /></label>
                <label class="field"><span>Description</span><Input value=metadata_description on_change=Callback::new(move |v: String| metadata_description.set(v)) /></label>
                <label class="field"><span>External link</span><Input input_type="url" value=metadata_link on_change=Callback::new(move |v: String| metadata_link.set(v)) /></label>
                <label class="field"><span>File path</span><Input value=metadata_path on_change=Callback::new(move |v: String| metadata_path.set(v)) /></label>
                <label class="field"><span>Asset GUID</span><Input value=metadata_asset_guid on_change=Callback::new(move |v: String| metadata_asset_guid.set(v)) /></label>
                <label class="field check"><span>Absolute path</span><Checkbox checked=metadata_absolute on_change=Callback::new(move |_| metadata_absolute.update(|v| *v = !*v)) /></label>
            </div>
            <button class="btn quiet" type="button" on:click=move |_| {
                let mut next = attachment.clone();
                next.name = metadata_name.get().trim().to_string();
                next.description = nonempty(metadata_description.get());
                next.file_path = metadata_path.get().trim().to_string();
                next.asset_guid = metadata_asset_guid.get().trim().to_string();
                next.link = nonempty(metadata_link.get());
                next.is_absolute_path = metadata_absolute.get();
                let m2 = m.clone();
                leptos::task::spawn_local(async move { save_attachment_metadata_flow(m2, task_id, next).await });
            }>{ "Save attachment details".to_string() }</button>
        </details>
    }
    .into_any()
}

fn nonempty(value: String) -> Option<String> {
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// Guesses the MIME type of stored attachment bytes by magic number and builds
/// a data URL for `<img>` previews (the DDL has no MIME column).
pub(crate) fn image_data_url(bytes: &[u8]) -> Option<String> {
    let mime = if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    };
    let mime = mime?;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

fn format_size(n: usize) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else if n >= 1024 {
        format!("{} KB", n / 1024)
    } else {
        format!("{n} B")
    }
}

/// Attaches images pasted into the editor to the card (card 89): reads each
/// clipboard file, then reuses the regular attachment upload flow. Uploads
/// accumulate on the card instead of replacing it (card 122); a batch of several
/// gets `-N` name suffixes so same-second pastes stay distinct.
async fn paste_images_flow(m: AppModel, task_id: i64, files: Vec<web_sys::File>) {
    let batch = files.len();
    for (i, file) in files.into_iter().enumerate() {
        let mime = if file.type_().is_empty() { "image/png".to_string() } else { file.type_().to_string() };
        match crate::app::read_file_as_data_url(&file).await {
            Ok(data_url) => {
                let Some((_, b64)) = crate::app::split_data_url(&data_url) else {
                    set_status(m.clone(), "could not read pasted image");
                    continue;
                };
                let name = if batch > 1 {
                    crate::app::pasted_image_name_seq(&mime, i + 1)
                } else {
                    crate::app::pasted_image_name(&mime)
                };
                upload_attachment_flow(m.clone(), task_id, name, b64).await;
            }
            Err(e) => set_status(m.clone(), format!("could not read pasted image: {e}")),
        }
    }
}

/// Reads a picked file via `Blob.arrayBuffer()` and uploads its bytes to the
/// card. The raw bytes are base64-encoded as the IPC payload (the backend
/// decodes them into the attachment's `file` BLOB).
async fn upload_picked_file(m: AppModel, task_id: i64, file: web_sys::File) {
    let name = if file.name().is_empty() { "file".to_string() } else { file.name() };
    let value = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
        Ok(v) => v,
        Err(_) => {
            set_status(m, "could not read the picked file");
            return;
        }
    };
    let buf: js_sys::ArrayBuffer = value.unchecked_into();
    let bytes: Vec<u8> = js_sys::Uint8Array::new(&buf).to_vec();
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    upload_attachment_flow(m, task_id, name, STANDARD.encode(bytes)).await;
}

async fn upload_attachment_flow(m: AppModel, task_id: i64, name: String, data_b64: String) {
    match crate::ipc::add_attachment(task_id, name.clone(), data_b64).await {
        Ok(_) => {
            set_status(m, format!("Attached {name}"));
            crate::app::refresh_task_details(m.clone(), task_id).await;
            reopen_editor(m, task_id).await; // rebuilds the modal from resident/cache state
        }
        Err(e) => set_status(m, format!("could not attach file: {e}")),
    }
}

async fn save_attachment_metadata_flow(m: AppModel, task_id: i64, attachment: Attachment) {
    match crate::ipc::save_attachment_metadata(&attachment).await {
        Ok(()) => {
            set_status(m.clone(), "Attachment details saved");
            crate::app::refresh_task_details(m.clone(), task_id).await; // the reopened modal reads resident/cache state
            reopen_editor(m, task_id).await;
        }
        Err(e) => set_status(m, format!("could not save attachment details: {e}")),
    }
}

async fn remove_attachment_flow(m: AppModel, task_id: i64, attachment_id: i64) {
    match crate::ipc::remove_attachment(attachment_id).await {
        Ok(()) => {
            set_status(m, "File removed");
            crate::app::invalidate_cover(m.clone(), task_id); // if this was a cover, re-fetch (or clear) its cached asset
            crate::app::refresh_task_details(m.clone(), task_id).await;
            reopen_editor(m, task_id).await; // rebuilds the modal from resident/cache state
        }
        Err(e) => set_status(m, format!("could not remove file: {e}")),
    }
}

async fn move_task_flow(m: AppModel, task_id: i64, to_list_id: i64) {
    match crate::ipc::move_task(task_id, to_list_id, None).await {
        Ok(()) => set_status(m, "Task moved"),
        Err(e) => set_status(m, format!("could not move task: {e}")),
    }
    m.editing.set(None);
    // The task now sits in `to_list_id` (possibly an unloaded tail) — reconcile its row and the affected lists' windows.
    crate::app::reconcile_task(m, task_id).await;
}

async fn delete_task_flow(m: AppModel, task_id: i64) {
    crate::ipc::dbg_log(&format!("delete_task start id={task_id}")).await;
    match crate::ipc::delete_task(task_id).await {
        Ok(()) => {
            set_status(m, "Task deleted");
            crate::ipc::dbg_log(&format!("delete_task applied id={task_id}")).await;
        }
        Err(e) => set_status(m, format!("could not delete task: {e}")),
    }
    let list_id = m.editing.get().map(|t| t.list_id).unwrap_or(0); // captured before the modal closes
    m.editing.set(None);
    crate::app::remove_task_local(m, task_id); // drop the row from resident graph + detail cache
    if list_id != 0 { crate::app::refresh_one_list(m, list_id).await; } // repair only the affected column's window
}

async fn add_checklist_flow(m: AppModel, card_id: i64, name: String) {
    match crate::ipc::add_checklist(card_id, name).await {
        Ok(_) => {}
        Err(e) => set_status(m, format!("could not add checklist: {e}")),
    }
    crate::app::refresh_task_details(m.clone(), card_id).await;
    reopen_editor(m, card_id).await;
}

async fn remove_checklist_flow(m: AppModel, checklist_id: i64) {
    // The task id is needed to re-open the editor afterwards.
    let card_id = m.editing.get().map(|t| t.id).unwrap_or(0);
    match crate::ipc::remove_checklist(checklist_id).await {
        Ok(()) => {}
        Err(e) => set_status(m, format!("could not remove checklist: {e}")),
    }
    if card_id != 0 {
        crate::app::refresh_task_details(m.clone(), card_id).await;
        reopen_editor(m, card_id).await;
    }
}

async fn add_todo_flow(m: AppModel, checklist_id: i64, name: String) {
    match crate::ipc::add_todo(checklist_id, name).await {
        Ok(_) => {}
        Err(e) => set_status(m, format!("could not add checklist item: {e}")),
    }
    if let Some(t) = m.editing.get() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

async fn toggle_todo_flow(m: AppModel, todo_id: i64) {
    match crate::ipc::toggle_todo(todo_id).await {
        Ok(_) => {}
        Err(e) => set_status(m, format!("could not update checklist item: {e}")),
    }
    if let Some(t) = m.editing.get() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

async fn remove_todo_flow(m: AppModel, todo_id: i64) {
    match crate::ipc::remove_todo(todo_id).await {
        Ok(()) => {}
        Err(e) => set_status(m, format!("could not remove checklist item: {e}")),
    }
    if let Some(t) = m.editing.get() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

/// Persists a checklist rename. A blank name is treated as a cancel (the user
/// cleared the field and lost focus) rather than an error.
async fn rename_checklist_flow(m: AppModel, checklist_id: i64, name: String) {
    if name.is_empty() { return; }
    match crate::ipc::rename_checklist(checklist_id, name).await {
        Ok(()) => {}
        Err(e) => set_status(m, format!("could not rename checklist: {e}")),
    }
    if let Some(t) = m.editing.get() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

/// Persists a checklist-item rename. A blank name is treated as a cancel.
async fn rename_todo_flow(m: AppModel, todo_id: i64, name: String) {
    if name.is_empty() { return; }
    match crate::ipc::rename_todo(todo_id, name).await {
        Ok(()) => {}
        Err(e) => set_status(m, format!("could not rename checklist item: {e}")),
    }
    if let Some(t) = m.editing.get() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

fn cover_button(m: AppModel, task_id: i64, attachment_id: i64, is_cover: bool, is_image: bool) -> AnyView {
    if !is_image { return ().into_any(); }
    let label = if is_cover { "Remove cover" } else { "Set cover" };
    let next_cover = if is_cover { None } else { Some(attachment_id) };
    view! { <button class="btn quiet" type="button" on:click=move |_| request_set_cover(m.clone(), task_id, next_cover)>{label}</button> }.into_any()
}

fn request_set_cover(m: AppModel, task_id: i64, attachment_id: Option<i64>) {
    leptos::task::spawn_local(async move { set_cover_flow(m, task_id, attachment_id).await });
}

async fn set_cover_flow(m: AppModel, task_id: i64, attachment_id: Option<i64>) {
    match crate::ipc::set_card_cover(task_id, attachment_id).await {
        Ok(()) => {
            set_status(m.clone(), if attachment_id.is_some() { "Cover selected" } else { "Cover cleared" });
            crate::app::invalidate_cover(m.clone(), task_id); // cached cover asset is stale (or gone) now
            crate::app::refresh_task_details(m.clone(), task_id).await;
            reopen_editor(m, task_id).await;
        }
        Err(e) => set_status(m, format!("could not update cover: {e}")),
    }
}

async fn toggle_released_flow(m: AppModel, task_id: i64) {
    match crate::ipc::toggle_released(task_id).await {
        Ok(released) => { m.edit_released.set(released); }
        Err(e) => set_status(m, format!("could not toggle released: {e}")),
    }
    crate::app::refresh_task_details(m, task_id).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskitty_model::Tag;

    fn tag(id: i64, name: &str) -> Tag {
        Tag { id, name: name.to_string(), ..Default::default() }
    }

    #[test]
    fn bug_tag_matches_fix_keyword() {
        // Card 121: the "bug" tag is also suggested when the text only says "fix".
        let tags = vec![tag(1, "Bug")];
        let found = suggested_tags(&tags, &[], "fix payment retry", None);
        assert_eq!(found.iter().map(|t| t.id).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn tag_name_match_is_case_insensitive() {
        let tags = vec![tag(2, "Feature")];
        let found = suggested_tags(&tags, &[], "Add FEATURE flag", None);
        assert_eq!(found.iter().map(|t| t.id).collect::<Vec<_>>(), vec![2]);
    }

    #[test]
    fn description_text_counts_too() {
        let tags = vec![tag(3, "Docs")];
        let found = suggested_tags(&tags, &[], "Update README", Some("write docs for the API"));
        assert_eq!(found.iter().map(|t| t.id).collect::<Vec<_>>(), vec![3]);
    }

    #[test]
    fn already_assigned_tags_are_not_suggested_again() {
        // Duplicate prevention: a tag on the card must not be re-suggested (or
        // re-assigned) when the task is saved again.
        let tags = vec![tag(4, "Bug"), tag(5, "Feature")];
        let found = suggested_tags(&tags, &[4], "fix a feature bug", None);
        assert_eq!(found.iter().map(|t| t.id).collect::<Vec<_>>(), vec![5]);
    }

    #[test]
    fn no_match_returns_empty() {
        let tags = vec![tag(6, "Bug")];
        assert!(suggested_tags(&tags, &[], "refactor the parser", None).is_empty());
    }
}
