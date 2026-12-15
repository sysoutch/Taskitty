//! Card editor modal: title, description, start/due dates, done state, checklists,
//! move-to and delete. Field values live on [`AppModel`] so the modal can be
//! re-rendered (e.g. after a nested mutation) without losing input.

use leptos::prelude::*;
use leptos_shadcn_ui::{Button, ButtonSize, ButtonVariant, Checkbox, Input};
use lucide_leptos::{
    ArrowRightLeft, Bold, CalendarDays, ChartColumn, Check, ChevronRight, CirclePause, Code, Eye, EyeOff,
    FileText, Italic, LayoutGrid, Link, List, ListChecks, ListOrdered, MessageSquare, Paperclip, Pencil, Plus,
    Repeat, Rocket, Save, Scissors, Send, Tags, Trash2, Underline, Upload, Users, X,
};
use taskitty_model::{Attachment, Checklist, Member, Tag, Task};
use wasm_bindgen::{closure::Closure, JsCast};

use crate::app::{
    confirm, confirm_task_deletion, due_to_local_input, local_input_to_due, now_ms, reopen_editor,
    set_status, AppModel,
};

mod sections;
mod checklists;
mod attachments;
mod flows;
mod scripts;
mod links;
mod milestones;
pub use sections::*;
use checklists::*;
pub(crate) use attachments::*;
use flows::*;
use scripts::*;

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
    // Taskitty reference tokens (`#tk:` links) navigate inside the app instead
    // of opening a browser.
    if crate::app::handle_mention_click(ev, m) {
        return;
    }
    if crate::app::handle_tk_ref_click(ev, m) {
        return;
    }
    let Some(href) = crate::app::anchor_url_from_event(ev) else {
        return;
    };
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
        .map(|b| {
            b.lists
                .into_iter()
                .filter(|l| l.id != t.list_id)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    // Pre-copy everything the 'static closures below will need.
    let id = t.id;
    let is_hidden = t.hidden;
    let is_recurring = t.repeat;
    let cover_attachment_id = t.cover_attachment_id;
    let snapshot = t.clone();
    let llm_task = snapshot.clone();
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
    // Attachment BLOBs stay out of the board graph; the Attachments card is now
    // always visible, so they load once when the modal opens (the modal is
    // rebuilt on every (re)open, so this fresh signal never shows stale files).
    let attachments = RwSignal::new(Vec::<Attachment>::new());
    let attachments_loaded = RwSignal::new(false);
    {
        let m2 = m.clone();
        leptos::task::spawn_local(async move {
            match crate::ipc::card_attachments(id).await {
                Ok(items) => {
                    attachments.set(items);
                    attachments_loaded.set(true);
                }
                Err(error) => set_status(m2, format!("could not load attachments: {error}")),
            }
        });
    }
    // Card 135 redesign: expandable rows + description preview/help toggles.
    let recurrence_open = RwSignal::new(t.repeat);
    let tags_open = m.edit_tags_open;
    let estimate_open = m.edit_estimate_open;
    let members_open = m.edit_members_open;
    let board_move_open = RwSignal::new(false);
    let visibility_open = RwSignal::new(false);
    let title_preview = RwSignal::new(false);
    let desc_preview = RwSignal::new(false);
    let desc_help = RwSignal::new(false);
    // Card 123 two-step split confirm: the checklist id whose "Split into cards" button is armed — first click changes its icon + label, second executes.
    let split_armed = RwSignal::new(None::<i64>);
    // Member avatars come from the workspace member cache (board rows omit BLOBs).
    let member_profiles = m.members.get();
    let assignees: Vec<(String, Option<String>)> = t
        .members
        .iter()
        .map(|member| {
            let avatar = member_profiles
                .iter()
                .find(|profile| profile.id == member.id)
                .and_then(|profile| profile.avatar.as_deref())
                .and_then(image_data_url);
            (member.name.clone(), avatar)
        })
        .collect();
    // Latest comment preview for the Activity card.
    let latest_comment: Option<taskitty_model::Comment> = t.comments.last().cloned();
    // The member/tag/estimate foldouts are move closures that capture their task copy by value,
    // so each gets its own clone (a `move` closure would otherwise consume `t`).
    let t_members = t.clone();
    let t_tags = t.clone();
    let t_milestones = t.clone();
    let est_tags = t.tags.clone();
    // Where this card lives; a card opened from another view may be on an unopened board.
    let location = m.board.get_untracked()
        .and_then(|board| board.lists.iter().find(|list| list.id == t.list_id).map(|list| format!("{} › {}", board.name, list.name)))
        .unwrap_or_else(|| "Task details".to_string());
    // Shown on the "List" row, so moving starts from where the task is now.
    let current_list = m.board.get_untracked()
        .and_then(|board| board.lists.iter().find(|list| list.id == t.list_id).map(|list| list.name.clone()))
        .unwrap_or_else(|| "Move to…".to_string());
    focus_editor_for_paste();
    view! {
        <div class="overlay" on:click=move |_| m.editing.set(None)>
            <div class="editor" tabindex="-1" on:click=move |ev| ev.stop_propagation() on:paste=move |ev| {
                // Pasting images anywhere in the editor attaches them to the card (card 89); a
                // multi-image paste attaches every file and keeps existing attachments (card 122).
                let files = crate::board::pasted_image_files(&ev);
                if files.is_empty() { return }
                ev.prevent_default();
                let m2 = m.clone();
                leptos::task::spawn_local(async move { paste_images_flow(m2, id, files).await });
            }>
                // The sheet reads top to bottom as: what the task is (head), the
                // work itself (main column), its properties (details column),
                // and what to do with it (footer).
                <header class="ed-head">
                    <div class="ed-head-bar">
                        <span class="ed-crumb"><Pencil size=14 /><span class="ed-crumb-path">{location}</span><span class="ed-crumb-id">{format!("#{id}")}</span></span>
                        <h3 class="sr-only">"Edit task"</h3>
                        <span class="meta-spacer"></span>
                        <span class="ed-count" class:over=move || m.edit_title.get().chars().count().gt(&255)>{move || format!("{}/255", m.edit_title.get().chars().count())}</span>
                        {preview_toggle(title_preview)}
                        <button class="icon-btn ed-close" title="Close" aria-label="Close" on:click=move |_| m.editing.set(None)><X size=16 /></button>
                    </div>
                    <label class="sr-only" for="ed-title">"Title"</label>
                    {move || if title_preview.get() {
                        let html = crate::markdown::render_rich_inline_named(&m.edit_title.get(), &crate::app::tk_names(&m));
                        view! { <div class="ed-title-preview" on:click=move |ev| open_editor_rich_link(&ev, m.clone()) inner_html=html></div> }.into_any()
                    } else {
                        view! { {crate::reference_picker::reference_textarea(m, m.edit_title, "ed-title", "task-title-input ed-title", "Task title", 1, Some(255))} }.into_any()
                    }}
                </header>

                <div class="ed-body">
                    <div class="ed-main">
                <section class="ed-card ed-desc">
                    <header class="ed-card-head">
                        <span class="ed-ico" aria-hidden="true"><FileText size=18 /></span>
                        <h4>"Description"</h4>
                        <span class="meta-spacer"></span>
                        <span class="ed-count">{move || format!("{}/5000", m.edit_desc.get().chars().count())}</span>
                        {preview_toggle(desc_preview)}
                    </header>
                    // Text and its formatting bar share one outlined box.
                    <div class="ed-desc-box">
                    {move || if desc_preview.get() {
                        let html = crate::markdown::render_rich_named(&m.edit_desc.get(), &crate::app::tk_names(&m));
                        view! { <div class="field-preview ed-desc-preview" on:click=move |ev| open_editor_rich_link(&ev, m.clone()) inner_html=html></div> }.into_any()
                    } else {
                        view! {
                            {crate::reference_picker::reference_textarea(m, m.edit_desc, "ed-desc", "ed-textarea ed-desc-area", "Add a more detailed description…", 5, Some(5000))}
                        }.into_any()
                    }}
                    <div class="ed-toolbar" class:previewing=move || desc_preview.get()>
                        <button type="button" class="tb-fmt" title="Bold (**text**)" on:click=move |_| apply_markdown(m.clone(), MdKind::Bold)><Bold size=15 /></button>
                        <button type="button" class="tb-fmt" title="Italic (*text*)" on:click=move |_| apply_markdown(m.clone(), MdKind::Italic)><Italic size=15 /></button>
                        <button type="button" class="tb-fmt" title="Underline (__text__)" on:click=move |_| apply_markdown(m.clone(), MdKind::Underline)><Underline size=15 /></button>
                        <span class="tb-sep"></span>
                        <button type="button" class="tb-fmt" title="Bulleted list" on:click=move |_| apply_markdown(m.clone(), MdKind::BulletList)><List size=15 /></button>
                        <button type="button" class="tb-fmt" title="Numbered list" on:click=move |_| apply_markdown(m.clone(), MdKind::NumberedList)><ListOrdered size=15 /></button>
                        <span class="tb-sep"></span>
                        <button type="button" class="tb-fmt" title="Link ([text](url))" on:click=move |_| apply_markdown(m.clone(), MdKind::Link)><Link size=15 /></button>
                        <button type="button" class="tb-fmt" title="Code (`code`)" on:click=move |_| apply_markdown(m.clone(), MdKind::Code)><Code size=15 /></button>
                        <span class="meta-spacer"></span>
                        <button type="button" class="tb-help" title="Markdown help" class:active=move || desc_help.get() on:click=move |_| desc_help.update(|v| *v = !*v)>{"?"}</button>
                    </div>
                    </div>
                    {move || if desc_help.get() { view! { <p class="ed-help-note">"Markdown supported: **bold**, *italic*, __underline__, - bulleted lists, 1. numbered lists, [text](url) links and `code`."</p> }.into_any() } else { view! {}.into_any() }}
                </section>
                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico" aria-hidden="true"><ListChecks size=18 /></span>
                                <div><h4>"Checklists"</h4><p>"Break this task into steps."</p></div>
                            </header>
                            // Re-read from the live board graph (see `fresh_checklists`).
                            { move || match fresh_checklists(m, t.list_id, id) {
                                None => view! {}.into_any(),
                                Some(cs) if cs.is_empty() => {
                                    view! { <p class="muted small">"No checklists yet."</p> }.into_any()
                                }
                                // One bar for the whole task; each list below shows its own items.
                                Some(cs) => {
                                    let total: usize = cs.iter().map(|c| c.todos.len()).sum();
                                    let done = cs.iter().flat_map(|c| &c.todos).filter(|todo| todo.done).count();
                                    let pct = if total == 0 { 0.0 } else { done as f64 / total as f64 * 100.0 };
                                    view! {
                                        <div class="ed-checklist">
                                            <div class="ed-checklist-head"><strong>"Progress"</strong><span class="muted small">{format!("{done}/{total}")}</span></div>
                                            <div class="ed-progress"><i style:width=format!("{pct:.0}%")></i></div>
                                        </div>
                                    }.into_any()
                                }
                            }}
                            { move || match fresh_checklists(m, t.list_id, id) {
                                None => view! {}.into_any(),
                                Some(cs) if cs.is_empty() => view! {}.into_any(),
                                Some(cs) => cs.iter().map(|c| checklist_view(m.clone(), c)).collect::<Vec<_>>().into_any(),
                            }}
                            <div class="row ed-checklist-add">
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
                                ><Plus size=14 />"Add checklist"</Button>
                            </div>
                        </section>

                        <section class="ed-card ed-split" class:hidden=move || !fresh_checklists(m, t.list_id, id).is_some_and(|cs| cs.iter().any(|c| !c.todos.is_empty()))>
                            <header class="ed-card-head">
                                <span class="ed-ico" aria-hidden="true"><Scissors size=18 /></span>
                                <div><h4>"Split"</h4><p>"Turn checklist items into separate cards."</p></div>
                            </header>
                            // Re-read from the live board graph (see `fresh_checklists`).
                            { move || match fresh_checklists(m, t.list_id, id) {
                                None => view! {}.into_any(),
                                Some(cs) => cs.iter().map(|c| {
                                    let total = c.todos.len();
                                    if total == 0 { return view! {}.into_any(); }
                                    // Owned id: the click callback outlives this render pass.
                                    let checklist_id = c.id;
                                    // Card 123 two-step confirm: first click arms this row's button (icon + label change), second executes.
                                    let armed = split_armed.get() == Some(checklist_id);
                                    view! {
                                        <div class="ed-split-row">
                                            <span class="muted small">{format!("{} — {} item{}", c.name, total, if total == 1 { "" } else { "s" })}</span>
                                            <Button
                                                variant=ButtonVariant::Secondary
                                                class=if armed { "ed-split-confirm".to_string() } else { String::new() }
                                                on_click=Callback::new(move |_| {
                                                    if split_armed.get_untracked() == Some(checklist_id) {
                                                        // Armed → execute the split.
                                                        split_armed.set(None);
                                                        let m2 = m.clone();
                                                        leptos::task::spawn_local(async move { split_task_flow(m2, id, checklist_id).await });
                                                    } else {
                                                        // First click → arm this row (replaces any other armed row) and auto-disarm after 3 s.
                                                        split_armed.set(Some(checklist_id));
                                                        if let Some(window) = web_sys::window() {
                                                            let set = split_armed;
                                                            let cb = Closure::once_into_js(move || {
                                                                // Only disarm when this row is still the armed one.
                                                                if set.get_untracked() == Some(checklist_id) {
                                                                    set.set(None);
                                                                }
                                                            });
                                                            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 3000);
                                                        }
                                                    }
                                                })
                                            >{ if armed {
                                                view! { <Check size={14} /> "Confirm split?" }.into_any()
                                            } else {
                                                view! { <Scissors size={14} /> "Split into cards" }.into_any()
                                            }}</Button>
                                        </div>
                                    }.into_any()
                                }).collect::<Vec<_>>().into_any(),
                            }}
                        </section>

                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico" aria-hidden="true"><MessageSquare size=18 /></span>
                                <div><h4>"Activity"</h4><p>"Comments and history."</p></div>
                            </header>
                            {if let Some(note_text) = &done_note_text { view! { <p class="done-note-preview"><span class="done-note-badge">{"Completion note"}</span><span>{note_text.clone()}</span></p> }.into_any() } else { view! {}.into_any() }}
                            // The completion note is a comment too; when it is the latest one, showing it twice says nothing new.
                            {if let Some(comment) = latest_comment.as_ref().filter(|comment| done_note_text.as_deref() != Some(comment.message.as_str())) {
                                let author = comment.author_name.as_deref().map(str::trim).filter(|name| !name.is_empty()).unwrap_or("You").to_string();
                                let initial = author.chars().next().unwrap_or('?').to_ascii_uppercase().to_string();
                                // The preview renders as Markdown with clickable #tk: references (task 220); CSS clamps it to two lines.
                                let preview_html = crate::markdown::render_rich_named(&comment.message, &crate::app::tk_names(&m));
                                view! {
                                    <div class="ed-comment-preview">
                                        <span class="ed-avatar ed-avatar-initial" aria-hidden="true">{initial}</span>
                                        <div class="ed-comment-body" on:click=move |ev| open_editor_rich_link(&ev, m.clone())><strong>{author.clone()}</strong>{" • "}{relative_time(&comment.added_datetime)}<div class="ed-comment-text" inner_html=preview_html></div></div>
                                    </div>
                                }.into_any()
                            } else { view! {}.into_any() }}
                            <button class="btn ed-btn-wide" type="button" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { crate::app::ensure_detail(m2, id).await; }); m.comments_task_id.set(Some(id)); m.comments_pinned.set(false); }><MessageSquare size=14 />{if t.comments.is_empty() { "Start discussion".to_string() } else { format!("Open comments ({})", t.comments.len()) }}</button>
                        </section>

                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico" aria-hidden="true"><Paperclip size=18 /></span>
                                <div><h4>"Attachments"</h4><p>"Files and cover image."</p></div>
                            </header>
                            {move || {
                                if !attachments_loaded.get() {
                                    view! { <p class="muted small">"Loading files…"</p> }.into_any()
                                } else if attachments.get().is_empty() {
                                    view! { <p class="muted small">{ "No files attached yet.".to_string() }</p> }.into_any()
                                } else {
                                    let items = attachments.get();
                                    items.iter().map(|a| attachment_view(m, a, id, cover_attachment_id)).collect::<Vec<_>>().into_any()
                                }
                            }}
                            // A label styled as a button opens the native file picker.
                            <label class="att-add">
                                <Upload size=14 />{ "Add a file".to_string() }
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
                        </section>

                        {links::links_card(m, id)}

                        // Scripts run on this computer only, so the card is desktop-only.
                        {if crate::ipc::is_tauri() { scripts_card(m, id) } else { view! {}.into_any() }}
                    </div>

                    <aside class="ed-side" aria-label="Task details">
                        <section class="ed-card ed-when">
                            <header class="ed-card-head">
                                <span class="ed-ico" aria-hidden="true"><CalendarDays size=16 /></span>
                                <h4>"Status and dates"</h4>
                            </header>
                            <div class="ed-state-group" role="group" aria-label="Task state">
                                <button type="button" class:active=t.on_hold aria-pressed=t.on_hold.to_string() on:click=move |_| { let m2=m.clone(); leptos::task::spawn_local(async move { toggle_on_hold_flow(m2, id).await }); }><CirclePause size=14 />{"On hold"}</button>
                                <button type="button" class:active=t.released aria-pressed=t.released.to_string() on:click=move |_| { let m2=m.clone(); leptos::task::spawn_local(async move { toggle_released_flow(m2, id).await }); }><Rocket size=14 />{"Released"}</button>
                            </div>
                            <label class="ed-date-field">
                                <span>"Start"</span>
                                <input type="datetime-local" aria-label="Start date" prop:value=move || m.edit_start.get() on:input=move |ev| m.edit_start.set(crate::app::event_target_value(&ev)) />
                            </label>
                            <label class="ed-date-field">
                                <span>"Due"</span>
                                <input type="datetime-local" aria-label="Due date" prop:value=move || m.edit_due.get() on:input=move |ev| m.edit_due.set(crate::app::event_target_value(&ev)) />
                            </label>
                            // Quick ways to fill or empty the due date; both are saved with the card.
                            <div class="ed-date-quick" role="group" aria-label="Due date shortcuts">
                                <button type="button" class:active=move || m.edit_due.get().is_empty() title="Clear the due date (saved with this card)" on:click=move |_| m.edit_due.set(String::new())>{"No date"}</button>
                                <button type="button" class:active=move || !m.edit_due.get().is_empty() title="Set the due date to now if empty (saved with this card)" on:click=move |_| { if m.edit_due.get().is_empty() { m.edit_due.set(now_local_input()); } }>{"Due"}</button>
                            </div>
                            <button type="button" class="ed-row" on:click=move |_| recurrence_open.update(|v| *v = !*v)>
                                <span class="ed-ico-sm" aria-hidden="true"><Repeat size=14 /></span>
                                <span class="ed-row-label">"Repeat"</span>
                                <span class="ed-row-value">{recurrence_summary(&t)}</span>
                                <ChevronRight size=14 class:open=move || recurrence_open.get() />
                            </button>
                            {move || if recurrence_open.get() {
                                view! {
                                    <div class="ed-recurrence-body">
                                        <label class="field check ed-repeat-toggle">
                                            <span>"Repeat this card"</span>
                                            <Checkbox checked=repeat_enabled on_change=Callback::new(move |_| repeat_enabled.update(|enabled| *enabled = !*enabled)) />
                                        </label>
                                        {move || if repeat_enabled.get() {
                                            view! {
                                                <div class="recurrence-grid">
                                                    <label class="field"><span>"Every"</span><Input input_type="number" value=repeat_interval on_change=Callback::new(move |v: String| repeat_interval.set(v)) /></label>
                                                    <label class="field"><span>"Unit"</span><select prop:value=move || repeat_unit.get() on:change=move |ev| repeat_unit.set(crate::app::event_target_value(&ev))><option value="day">"Days"</option><option value="week">"Weeks"</option><option value="month">"Months"</option><option value="year">"Years"</option></select></label>
                                                    {move || repeat_field_shown(RepeatField::Weekday, &repeat_unit.get(), &repeat_day_of_week.get()).then(|| repeat_choice("Weekday", "Repeat on this weekday", repeat_day_of_week, &WEEKDAY_CHOICES))}
                                                    {move || repeat_field_shown(RepeatField::WeekOfMonth, &repeat_unit.get(), &repeat_ordinal_in_month.get()).then(|| repeat_choice("Week of the month", "Repeat in this week of the month", repeat_ordinal_in_month, &WEEK_OF_MONTH_CHOICES))}
                                                    {move || repeat_field_shown(RepeatField::Month, &repeat_unit.get(), &repeat_month_of_year.get()).then(|| repeat_choice("Month", "Repeat in this month", repeat_month_of_year, &MONTH_CHOICES))}
                                                    <label class="field"><span>"Ends"</span><input type="datetime-local" aria-label="Recurrence end date" prop:value=move || repeat_end.get() on:input=move |ev| repeat_end.set(crate::app::event_target_value(&ev)) /></label>
                                                </div>
                                                <p class="muted small">"The schedule is saved with this card. Completing it does not create a new card automatically."</p>
                                            }.into_any()
                                        } else { view! { <p class="muted small">"Enable a daily, weekly, monthly, or yearly schedule."</p> }.into_any() }}
                                    </div>
                                }.into_any()
                            } else { view! {}.into_any() }}
                        </section>

                        <section class="ed-card ed-people">
                            <header class="ed-card-head">
                                <span class="ed-ico" aria-hidden="true"><Users size=16 /></span>
                                <h4>"Members"</h4>
                                <span class="meta-spacer"></span>
                                <span class="ed-tally">{format!("{} assigned", t.members.len())}</span>
                            </header>
                            <div class="ed-members-strip">
                                {assignees.iter().take(4).map(|(name, avatar)| {
                                    let initial = name.chars().next().unwrap_or('?').to_ascii_uppercase().to_string();
                                    match avatar {
                                        Some(url) => view! { <span class="ed-avatar" title={name.clone()}><img src=url alt="" /></span> }.into_any(),
                                        None => view! { <span class="ed-avatar ed-avatar-initial" title={name.clone()} aria-hidden="true">{initial}</span> }.into_any(),
                                    }
                                }).collect::<Vec<_>>()}
                                {move || if assignees.len() > 4 { view! { <span class="ed-avatar ed-avatar-more">{format!("+{}", assignees.len() - 4)}</span> }.into_any() } else { view! {}.into_any() }}
                                {(t.members.is_empty()).then(|| view! { <span class="muted small">"Nobody yet"</span> })}
                                <span class="meta-spacer"></span>
                                <button type="button" class="ed-mini-btn" title="Manage members" aria-expanded=move || members_open.get().to_string() on:click=move |_| members_open.update(|v| *v = !*v)><Plus size=13 />"Assign"</button>
                            </div>
                            {move || if members_open.get() { view! { {member_section(m, &t_members)} }.into_any() } else { view! {}.into_any() }}
                        </section>

                        <section class="ed-card ed-tags">
                            <header class="ed-card-head">
                                <span class="ed-ico" aria-hidden="true"><Tags size=16 /></span>
                                <h4>"Tags and estimate"</h4>
                                <span class="meta-spacer"></span>
                                <span class="ed-tally">{format!("{} assigned", t.tags.len())}</span>
                            </header>
                            <div class="ed-tag-strip">
                                {tag_chips(m, id, &t.tags)}
                                <button type="button" class="ed-mini-btn ed-add-tag" title="Manage tags" aria-expanded=move || tags_open.get().to_string() on:click=move |_| tags_open.update(|v| *v = !*v)><Plus size=13 />"Tag"</button>
                            </div>
                            {move || if tags_open.get() { view! { {tag_section(m, &t_tags)} }.into_any() } else { view! {}.into_any() }}
                            <button type="button" class="ed-row" on:click=move |_| estimate_open.update(|v| *v = !*v)>
                                <span class="ed-ico-sm" aria-hidden="true"><ChartColumn size=14 /></span>
                                <span class="ed-row-label">"Estimate"</span>
                                <span class="ed-row-value">{estimate_summary(&t.tags)}</span>
                                <ChevronRight size=14 class:open=move || estimate_open.get() />
                            </button>
                            {move || if estimate_open.get() { view! { <div class="ed-estimate-body">{est_tags.iter().map(|tag| tag_row(m, id, tag.clone())).collect::<Vec<_>>()}</div> }.into_any() } else { view! {}.into_any() }}
                        </section>

                        {milestones::milestones_card(m, &t_milestones)}

                        <section class="ed-card ed-board">
                            <header class="ed-card-head">
                                <span class="ed-ico" aria-hidden="true"><LayoutGrid size=16 /></span>
                                <h4>"On the board"</h4>
                            </header>
                            { if other_lists.is_empty() {
                                view! {}.into_any()
                            } else {
                                view! {
                                    <button type="button" class="ed-row" on:click=move |_| board_move_open.update(|v| *v = !*v)>
                                        <span class="ed-ico-sm" aria-hidden="true"><ArrowRightLeft size=14 /></span>
                                        <span class="ed-row-label">"List"</span>
                                        <span class="ed-row-value">{current_list.clone()}</span>
                                        <ChevronRight size=14 class:open=move || board_move_open.get() />
                                    </button>
                                }.into_any()
                            }}
                            {move || if board_move_open.get() {
                                view! {
                                    <div class="ed-move-body">
                                        <span class="muted small">"Move this task to"</span>
                                        { other_lists.iter().map(|l| {
                                            let name = l.name.clone();
                                            let list_id = l.id;
                                            view! {
                                                <Button
                                                    size=ButtonSize::Sm
                                                    variant=ButtonVariant::Outline
                                                    on_click=Callback::new(move |_| {
                                                        let m2 = m.clone();
                                                        leptos::task::spawn_local(async move { move_task_flow(m2, t.id, list_id).await });
                                                    })
                                                >{name}</Button>
                                            }
                                        }).collect::<Vec<_>>()}
                                    </div>
                                }.into_any()
                            } else { view! {}.into_any() }}
                            <button type="button" class="ed-row" on:click=move |_| visibility_open.update(|v| *v = !*v)>
                                <span class="ed-ico-sm" aria-hidden="true">{if is_hidden { view! { <EyeOff size=14 /> }.into_any() } else { view! { <Eye size=14 /> }.into_any() }}</span>
                                <span class="ed-row-label">{"Visibility"}</span>
                                <span class="ed-row-value muted">{if is_hidden { "Hidden from board" } else { "Visible on board" }}</span>
                                <ChevronRight size=14 class:open=move || visibility_open.get() />
                            </button>
                            {move || if visibility_open.get() {
                                view! {
                                    <div class="ed-visibility-body">
                                        <Button
                                            variant={if is_hidden { ButtonVariant::Secondary } else { ButtonVariant::Destructive }}
                                            on_click=Callback::new(move |_| {
                                                let m2 = m.clone();
                                                leptos::task::spawn_local(async move { toggle_visibility_flow(m2, id, is_hidden).await });
                                            })
                                        >{if is_hidden { "Show on board" } else { "Hide from board" }}</Button>
                                    </div>
                                }.into_any()
                            } else { view! {}.into_any() }}
                        </section>
                    </aside>
                </div>

                <footer class="ed-footer">
                    <button
                        type="button"
                        class="btn ed-btn-danger"
                        title="Delete task"
                        on:click=move |_| {
                            if confirm_task_deletion(is_recurring) {
                                let m2 = m.clone();
                                leptos::task::spawn_local(async move { delete_task_flow(m2, id).await });
                            }
                        }
                    ><Trash2 size=14 /><span class="ed-btn-label">{"Delete task"}</span></button>
                    <button
                        type="button"
                        class="btn ed-btn-ghost"
                        title=if is_hidden { "Show task on the board" } else { "Hide task from the board" }
                        on:click=move |_| {
                            let m2 = m.clone();
                            leptos::task::spawn_local(async move { toggle_visibility_flow(m2, id, is_hidden).await });
                        }
                    >{if is_hidden { view! { <Eye size=14 /><span class="ed-btn-label">"Show task"</span> }.into_any() } else { view! { <EyeOff size=14 /><span class="ed-btn-label">"Hide task"</span> }.into_any() }}</button>
                    <button
                        type="button"
                        class="btn ed-btn-llm"
                        title="Tell the LLM to work on this"
                        on:click=move |_| {
                            let mut task = llm_task.clone();
                            task.name = m.edit_title.get_untracked();
                            task.description = Some(m.edit_desc.get_untracked());
                            crate::automation::open_llm_prompt(m, task);
                        }
                    ><Send size=14 /><span class="ed-btn-label">{"Tell the LLM to work on this"}</span></button>
                    <span class="meta-spacer"></span>
                    <button type="button" class="btn ed-btn-ghost" on:click=move |_| m.editing.set(None)>{"Cancel"}</button>
                    <button
                        type="button"
                        class="btn ed-btn-primary"
                        on:click=move |_| {
                            let m2 = m.clone();
                            let snap = snapshot.clone();
                            leptos::task::spawn_local(async move { save_task_flow(m2, snap, repeat_enabled, repeat_interval, repeat_unit, repeat_day_of_week, repeat_ordinal_in_month, repeat_month_of_year, repeat_end).await });
                        }
                    ><Save size=14 />{"Save changes"}</button>
                </footer>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskitty_model::Tag;

    fn tag(id: i64, name: &str) -> Tag {
        Tag {
            id,
            name: name.to_string(),
            ..Default::default()
        }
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

    #[test]
    fn auto_assign_candidates_keeps_text_suggestions() {
        // The save-time filter only narrows the suggestions, it never invents any.
        let tags = vec![tag(7, "Bug"), tag(8, "Docs")];
        let found = auto_assign_candidates(&tags, &[], &[], "fix the parser", None);
        assert_eq!(found.iter().map(|t| t.id).collect::<Vec<_>>(), vec![7]);
    }

    #[test]
    fn tags_removed_by_the_user_are_not_auto_assigned_again() {
        // Card 282: the auto-added "Bug" tag was removed inside "edit task";
        // saving the card must not pull it back in from the text match.
        let tags = vec![tag(9, "Bug"), tag(10, "Docs")];
        let found = auto_assign_candidates(&tags, &[], &[9], "fix the parser docs", None);
        assert_eq!(found.iter().map(|t| t.id).collect::<Vec<_>>(), vec![10]);
    }

    #[test]
    fn dismissal_never_adds_a_tag_that_is_not_suggested() {
        let tags = vec![tag(11, "Bug")];
        assert!(auto_assign_candidates(&tags, &[], &[11], "refactor the parser", None).is_empty());
    }
}
