//! Card editor modal: title, description, start/due dates, done state, checklists,
//! move-to and delete. Field values live on [`AppModel`] so the modal can be
//! re-rendered (e.g. after a nested mutation) without losing input.

use leptos::prelude::*;
use leptos_shadcn_ui::{Button, ButtonSize, ButtonVariant, Checkbox, Input};
use lucide_leptos::{
    Bold, Calendar, CalendarDays, ChartColumn, Check, ChevronRight, Clock, Code, Eye, EyeOff,
    FileText, Italic, LayoutGrid, Link, List, ListOrdered, MessageSquare, Paperclip, Plus, Repeat,
    Save, Scissors, Send, Tag as TagIcon, Tags, Trash2, Underline, Users, X,
};
use taskitty_model::{Attachment, Checklist, Member, Tag, Task};
use wasm_bindgen::{closure::Closure, JsCast};

use crate::app::{
    confirm, confirm_task_deletion, due_to_local_input, local_input_to_due, now_ms, reopen_editor,
    set_status, AppModel,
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
    let est_tags = t.tags.clone();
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
                <header class="ed-head">
                    <span class="ed-tile ico-violet" aria-hidden="true"><Save size=24 /></span>
                    <div class="ed-head-text">
                        <h3>"Edit task"</h3>
                        <p>"Update the details, schedule, and settings for this task."</p>
                    </div>
                    <button class="icon-btn ed-close" title="Close" on:click=move |_| m.editing.set(None)><X size=16 /></button>
                </header>

                <div class="ed-field">
                    <label class="ed-label" for="ed-title">"Title"<span class="req">*</span></label>
                    <div class="ed-input-row">
                        {crate::reference_picker::reference_textarea(m, m.edit_title, "ed-title", "task-title-input ed-title", "Task title", 1, Some(255))}
                        <span class="ed-count">{move || format!("{}/255", m.edit_title.get().chars().count())}</span>
                    </div>
                    {move || if m.edit_title.get().trim().is_empty() { view! {}.into_any() } else { let html = crate::markdown::render_rich_inline_named(&m.edit_title.get(), &crate::app::tk_names(&m)); view! { <div class="field-preview" on:click=move |ev| open_editor_rich_link(&ev, m.clone()) inner_html=html></div> }.into_any() }}
                </div>

                <section class="ed-card ed-context">
                    <header class="ed-card-head"><span class="ed-ico ico-violet" aria-hidden="true"><FileText size=16 /></span><h4>"Task context / details"</h4></header>
                    <p class="ed-context-text">{snapshot.name.clone()}</p>
                </section>

                <div class="ed-dates">
                    <label class="field ed-date-field">
                        <span>"Start date"</span>
                        <span class="ed-date-wrap"><Calendar size=15 /><input type="datetime-local" aria-label="Start date" prop:value=move || m.edit_start.get() on:input=move |ev| m.edit_start.set(crate::app::event_target_value(&ev)) /></span>
                    </label>
                    <label class="field ed-date-field">
                        <span>"Due date"</span>
                        <span class="ed-date-wrap"><Calendar size=15 /><input type="datetime-local" aria-label="Due date" prop:value=move || m.edit_due.get() on:input=move |ev| m.edit_due.set(crate::app::event_target_value(&ev)) /></span>
                    </label>
                    <div class="ed-state-group" aria-label="Task state">
                        <button type="button" class:active=move || m.edit_due.get().is_empty() title="Clear the due date (saved with this card)" on:click=move |_| m.edit_due.set(String::new())>{"No date"}</button>
                        <button type="button" class:active=move || !m.edit_due.get().is_empty() title="Set the due date to now if empty (saved with this card)" on:click=move |_| { if m.edit_due.get().is_empty() { m.edit_due.set(now_local_input()); } }>{"Due"}</button>
                        <button type="button" class:active=t.on_hold on:click=move |_| { let m2=m.clone(); leptos::task::spawn_local(async move { toggle_on_hold_flow(m2, id).await }); }>{"On hold"}</button>
                        <button type="button" class:active=t.released on:click=move |_| { let m2=m.clone(); leptos::task::spawn_local(async move { toggle_released_flow(m2, id).await }); }>{"Released"}</button>
                    </div>
                </div>

                <section class="ed-card ed-desc">
                    <header class="ed-card-head">
                        <span class="ed-ico ico-blue" aria-hidden="true"><FileText size=16 /></span>
                        <h4>"Description"</h4>
                        <span class="meta-spacer"></span>
                        <span class="ed-count">{move || format!("{}/5000", m.edit_desc.get().chars().count())}</span>
                    </header>
                    {move || if desc_preview.get() {
                        let html = crate::markdown::render_rich_named(&m.edit_desc.get(), &crate::app::tk_names(&m));
                        view! { <div class="field-preview ed-desc-preview" on:click=move |ev| open_editor_rich_link(&ev, m.clone()) inner_html=html></div> }.into_any()
                    } else {
                        view! {
                            {crate::reference_picker::reference_textarea(m, m.edit_desc, "ed-desc", "ed-textarea ed-desc-area", "Add a more detailed description…", 5, Some(5000))}
                        }.into_any()
                    }}
                    <div class="ed-toolbar" class:previewing=move || desc_preview.get()>
                        <button type="button" class="tb-fmt" title="Bold (**text**)" on:click=move |_| apply_markdown(m.clone(), MdKind::Bold)><Bold size=14 /></button>
                        <button type="button" class="tb-fmt" title="Italic (*text*)" on:click=move |_| apply_markdown(m.clone(), MdKind::Italic)><Italic size=14 /></button>
                        <button type="button" class="tb-fmt" title="Underline (__text__)" on:click=move |_| apply_markdown(m.clone(), MdKind::Underline)><Underline size=14 /></button>
                        <span class="tb-sep"></span>
                        <button type="button" class="tb-fmt" title="Bulleted list" on:click=move |_| apply_markdown(m.clone(), MdKind::BulletList)><List size=14 /></button>
                        <button type="button" class="tb-fmt" title="Numbered list" on:click=move |_| apply_markdown(m.clone(), MdKind::NumberedList)><ListOrdered size=14 /></button>
                        <span class="tb-sep"></span>
                        <button type="button" class="tb-fmt" title="Link ([text](url))" on:click=move |_| apply_markdown(m.clone(), MdKind::Link)><Link size=14 /></button>
                        <button type="button" class="tb-fmt" title="Code (`code`)" on:click=move |_| apply_markdown(m.clone(), MdKind::Code)><Code size=14 /></button>
                        <span class="meta-spacer"></span>
                        <button type="button" class="tb-toggle" class:active=move || desc_preview.get() on:click=move |_| desc_preview.update(|v| *v = !*v)><Eye size=14 />{"Preview"}</button>
                        <button type="button" class="tb-help" title="Markdown help" class:active=move || desc_help.get() on:click=move |_| desc_help.update(|v| *v = !*v)>{"?"}</button>
                    </div>
                    {move || if desc_help.get() { view! { <p class="ed-help-note">"Markdown supported: **bold**, *italic*, __underline__, - bulleted lists, 1. numbered lists, [text](url) links and `code`."</p> }.into_any() } else { view! {}.into_any() }}
                </section>

                <div class="ed-grid">
                    <div class="ed-col ed-col-left">
                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico ico-violet" aria-hidden="true"><CalendarDays size=16 /></span>
                                <div><h4>"Schedule & recurrence"</h4><p>"When should this task happen?"</p></div>
                            </header>
                            <button type="button" class="ed-row" on:click=move |_| recurrence_open.update(|v| *v = !*v)>
                                <span class="ed-ico-sm ico-violet" aria-hidden="true"><Repeat size=14 /></span>
                                <span class="ed-row-label">"Recurrence"</span>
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
                                                    <label class="field"><span>"Weekday (0-6)"</span><Input input_type="number" value=repeat_day_of_week on_change=Callback::new(move |v: String| repeat_day_of_week.set(v)) /></label>
                                                    <label class="field"><span>"Month ordinal"</span><Input input_type="number" value=repeat_ordinal_in_month on_change=Callback::new(move |v: String| repeat_ordinal_in_month.set(v)) /></label>
                                                    <label class="field"><span>"Month (1-12)"</span><Input input_type="number" value=repeat_month_of_year on_change=Callback::new(move |v: String| repeat_month_of_year.set(v)) /></label>
                                                    <label class="field"><span>"Ends"</span><input type="datetime-local" aria-label="Recurrence end date" prop:value=move || repeat_end.get() on:input=move |ev| repeat_end.set(crate::app::event_target_value(&ev)) /></label>
                                                </div>
                                                <p class="muted small">"The schedule is saved with this card. Completing it does not create a new card automatically."</p>
                                            }.into_any()
                                        } else { view! { <p class="muted small">"Enable a daily, weekly, monthly, or yearly schedule."</p> }.into_any() }}
                                    </div>
                                }.into_any()
                            } else { view! {}.into_any() }}
                            <div class="ed-row ed-row-static" title="Reminders are not supported yet">
                                <span class="ed-ico-sm ico-violet" aria-hidden="true"><Clock size=14 /></span>
                                <span class="ed-row-label">"Reminders"</span>
                                <span class="ed-row-value muted">"None"</span>
                            </div>
                        </section>

                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico ico-blue" aria-hidden="true"><Users size=16 /></span>
                                <div><h4>"Members"</h4><p>"People working on this task."</p></div>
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
                                <button type="button" class="ed-add-avatar" title="Manage members" on:click=move |_| members_open.update(|v| *v = !*v)><Plus size=14 /></button>
                                <span class="meta-spacer"></span>
                                <span class="muted small">{format!("{} assigned", t.members.len())}</span>
                            </div>
                            {move || if members_open.get() { view! { {member_section(m, &t_members)} }.into_any() } else { view! {}.into_any() }}
                        </section>

                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico ico-violet" aria-hidden="true"><MessageSquare size=16 /></span>
                                <div><h4>"Activity"</h4><p>"Comments and history."</p></div>
                            </header>
                            {if let Some(note_text) = &done_note_text { view! { <p class="done-note-preview"><span class="done-note-badge">{"Completion note"}</span><span>{note_text.clone()}</span></p> }.into_any() } else { view! {}.into_any() }}
                            {if let Some(comment) = &latest_comment {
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
                            <button class="btn ed-btn-wide" type="button" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { crate::app::ensure_detail(m2, id).await; }); m.comments_task_id.set(Some(id)); m.comments_pinned.set(false); }>{if t.comments.is_empty() { "Start discussion" } else { "Open comments" }}</button>
                        </section>
                    </div>

                    <div class="ed-col ed-col-right">
                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico ico-blue" aria-hidden="true"><Tags size=16 /></span>
                                <div><h4>"Tags & estimates"</h4><p>"Organize and estimate effort."</p></div>
                            </header>
                            <div class="ed-row ed-row-static">
                                <span class="ed-ico-sm ico-blue" aria-hidden="true"><TagIcon size=14 /></span>
                                <span class="ed-row-label">"Tags"</span>
                                {tag_chips(m, id, &t.tags)}
                                <button type="button" class="chip ed-add-tag" title="Manage tags" on:click=move |_| tags_open.update(|v| *v = !*v)><Plus size=12 /></button>
                                <span class="meta-spacer"></span>
                                <span class="muted small">{format!("{} assigned", t.tags.len())}</span>
                            </div>
                            {move || if tags_open.get() { view! { {tag_section(m, &t_tags)} }.into_any() } else { view! {}.into_any() }}
                            <button type="button" class="ed-row" on:click=move |_| estimate_open.update(|v| *v = !*v)>
                                <span class="ed-ico-sm ico-blue" aria-hidden="true"><ChartColumn size=14 /></span>
                                <span class="ed-row-label">"Estimate"</span>
                                <span class="ed-row-value">{estimate_summary(&t.tags)}</span>
                                <ChevronRight size=14 class:open=move || estimate_open.get() />
                            </button>
                            {move || if estimate_open.get() { view! { <div class="ed-estimate-body">{est_tags.iter().map(|tag| tag_row(m, id, tag.clone())).collect::<Vec<_>>()}</div> }.into_any() } else { view! {}.into_any() }}
                        </section>

                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico ico-blue" aria-hidden="true"><List size=16 /></span>
                                <div><h4>"Checklists"</h4><p>"Break this task into steps."</p></div>
                            </header>
                            // Re-read from the live board graph (see `fresh_checklists`).
                            { move || match fresh_checklists(m, t.list_id, id) {
                                None => view! {}.into_any(),
                                Some(cs) if cs.is_empty() => {
                                    view! { <p class="muted small">"No checklists yet."</p> }.into_any()
                                }
                                Some(cs) => cs.iter().map(|c| {
                                    let done = c.todos.iter().filter(|todo| todo.done).count();
                                    let total = c.todos.len();
                                    let pct = if total == 0 { 0.0 } else { done as f64 / total as f64 * 100.0 };
                                    // Checklist names render rich text so @mentions and #tk: refs are clickable (task 223).
                                    let head_html = crate::markdown::render_rich_inline_named(&c.name, &crate::app::tk_names(&m));
                                    view! {
                                        <div class="ed-checklist">
                                            <div class="ed-checklist-head" on:click=move |ev| open_editor_rich_link(&ev, m.clone())><strong inner_html=head_html></strong><span class="muted small">{format!("{done}/{total}")}</span></div>
                                            <div class="ed-progress"><i style:width=format!("{pct:.0}%")></i></div>
                                        </div>
                                    }
                                }).collect::<Vec<_>>().into_any(),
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
                                >+
                                </Button>
                            </div>
                        </section>

                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico ico-blue" aria-hidden="true"><Scissors size=16 /></span>
                                <div><h4>"Split"</h4><p>"Turn checklist items into separate cards."</p></div>
                            </header>
                            // Re-read from the live board graph (see `fresh_checklists`).
                            { move || match fresh_checklists(m, t.list_id, id) {
                                None => view! {}.into_any(),
                                Some(cs) if cs.iter().all(|c| c.todos.is_empty()) => {
                                    view! { <p class="muted small">"Add checklist items first — each one becomes its own card when split."</p> }.into_any()
                                }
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
                                <span class="ed-ico ico-blue" aria-hidden="true"><LayoutGrid size=16 /></span>
                                <div><h4>"Move or visibility"</h4><p>"Board controls."</p></div>
                            </header>
                            { if other_lists.is_empty() {
                                view! {}.into_any()
                            } else {
                                view! {
                                    <button type="button" class="ed-row" on:click=move |_| board_move_open.update(|v| *v = !*v)>
                                        <span class="ed-ico-sm ico-blue" aria-hidden="true"><LayoutGrid size=14 /></span>
                                        <span class="ed-row-label">"Board"</span>
                                        <span class="ed-row-value muted">"Move to…"</span>
                                        <ChevronRight size=14 class:open=move || board_move_open.get() />
                                    </button>
                                }.into_any()
                            }}
                            {move || if board_move_open.get() {
                                view! {
                                    <div class="ed-move-body">
                                        <span class="muted small">"Move to:"</span>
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
                                                >{ format!("\u{2192} {name}") }</Button>
                                            }
                                        }).collect::<Vec<_>>()}
                                    </div>
                                }.into_any()
                            } else { view! {}.into_any() }}
                            <button type="button" class="ed-row" on:click=move |_| visibility_open.update(|v| *v = !*v)>
                                <span class="ed-ico-sm ico-blue" aria-hidden="true">{if is_hidden { view! { <EyeOff size=14 /> }.into_any() } else { view! { <Eye size=14 /> }.into_any() }}</span>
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

                        <section class="ed-card">
                            <header class="ed-card-head">
                                <span class="ed-ico ico-blue" aria-hidden="true"><Paperclip size=16 /></span>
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
                        </section>
                    </div>
                </div>

                <footer class="ed-footer">
                    <button type="button" class="btn ed-btn-ghost" on:click=move |_| m.editing.set(None)>{"Cancel"}</button>
                    <button
                        type="button"
                        class="btn ed-btn-danger"
                        on:click=move |_| {
                            if confirm_task_deletion(is_recurring) {
                                let m2 = m.clone();
                                leptos::task::spawn_local(async move { delete_task_flow(m2, id).await });
                            }
                        }
                    ><Trash2 size=14 />{"Delete task"}</button>
                    <button
                        type="button"
                        class="btn ed-btn-ghost"
                        on:click=move |_| {
                            let m2 = m.clone();
                            leptos::task::spawn_local(async move { toggle_visibility_flow(m2, id, is_hidden).await });
                        }
                    >{if is_hidden { "Show task" } else { "Hide task" }}</button>
                    <button
                        type="button"
                        class="btn ed-btn-llm"
                        on:click=move |_| {
                            let mut task = llm_task.clone();
                            task.name = m.edit_title.get_untracked();
                            task.description = Some(m.edit_desc.get_untracked());
                            crate::automation::open_llm_prompt(m, task);
                        }
                    ><Send size=14 />{"Tell the LLM to work on this"}</button>
                    <span class="meta-spacer"></span>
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
pub fn suggested_tags(
    board_tags: &[Tag],
    assigned_ids: &[i64],
    name: &str,
    description: Option<&str>,
) -> Vec<Tag> {
    let haystack = format!("{} {}", name, description.unwrap_or_default()).to_lowercase();
    board_tags
        .iter()
        .filter(|tag| !assigned_ids.contains(&tag.id) && !tag.name.is_empty())
        .filter(|tag| {
            tag_match_keywords(&tag.name)
                .iter()
                .any(|keyword| haystack.contains(keyword.as_str()))
        })
        .cloned()
        .collect()
}

/// Tags the save-time auto-assignment (card 121) will actually apply: text-suggested
/// tags minus anything the user removed from the card during this editing session
/// (card 282), so a manual removal survives the following "Save changes".
pub fn auto_assign_candidates(
    board_tags: &[Tag],
    assigned_ids: &[i64],
    dismissed_ids: &[i64],
    name: &str,
    description: Option<&str>,
) -> Vec<Tag> {
    suggested_tags(board_tags, assigned_ids, name, description)
        .iter()
        .filter(|tag| !dismissed_ids.contains(&tag.id))
        .cloned()
        .collect()
}

/// Card 135 redesign helpers for the task editor modal.

/// One-line summary of a card's recurrence settings (or "None").
fn recurrence_summary(task: &Task) -> String {
    if !task.repeat {
        return "None".to_string();
    }
    let unit = task.repeat_unit.as_deref().unwrap_or("day");
    let interval = task.repeat_interval.max(1);
    let mut summary = format!(
        "Every {} {}",
        interval,
        match unit {
            "week" => "week(s)",
            "month" => "month(s)",
            "year" => "year(s)",
            _ => "day(s)",
        }
    );
    if task.repeat_day_of_week > 0 && unit == "week" {
        let weekday = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ]
        .get((task.repeat_day_of_week % 7) as usize)
        .copied()
        .unwrap_or("day");
        summary.push_str(&format!(" on {}", weekday));
    }
    if let Some(end) = task
        .repeat_end_date_time
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        summary.push_str(&format!(" until {}", end.get(..10).unwrap_or(end)));
    }
    summary
}

/// Compact estimate range from the card's duration-bearing tags (or "None").
fn estimate_summary(tags: &[Tag]) -> String {
    let estimates: Vec<&Tag> = tags
        .iter()
        .filter(|tag| tag.use_estimated_completion_duration)
        .collect();
    if estimates.is_empty() {
        return "None".to_string();
    }
    let min: f64 = estimates
        .iter()
        .map(|tag| tag.min_estimated_completion_time)
        .sum();
    let max: f64 = estimates
        .iter()
        .map(|tag| tag.max_estimated_completion_time)
        .sum();
    let unit = tags
        .iter()
        .find(|tag| tag.use_estimated_completion_duration)
        .and_then(|tag| tag.min_estimated_completion_time_unit.clone())
        .unwrap_or_else(|| "hours".to_string());
    if (max - min).abs() < f64::EPSILON {
        format!("{min} {unit}")
    } else {
        format!("{min}–{max} {unit}")
    }
}

/// Tag chips for the Tags row of the editor's right column.
fn tag_chips(m: AppModel, card_id: i64, tags: &[Tag]) -> AnyView {
    if tags.is_empty() {
        return view! { <span class="muted small">"None"</span> }.into_any();
    }
    let chips = tags.iter().map(|tag| {
        let tag_id = tag.id;
        let name = tag.name.clone();
        view! {
            <button class="chip" type="button" title="Remove tag from this card" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { remove_tag_flow(m2, card_id, tag_id).await }); }>{name}<span class="chip-x" aria-hidden="true">{"×"}</span></button>
        }
    }).collect::<Vec<_>>();
    view! { <span class="ed-chips">{chips}</span> }.into_any()
}

/// Markdown toolbar action for the description editor.
#[derive(Clone, Copy)]
enum MdKind {
    Bold,
    Italic,
    Underline,
    BulletList,
    NumberedList,
    Link,
    Code,
}

/// Current local time as a value for `<input type="datetime-local">`.
fn now_local_input() -> String {
    // `Date::new(&JsValue::UNDEFINED)` maps to `new Date(undefined)` → Invalid Date;
    // `new_0()` is the real zero-argument constructor (same fix as `now_utc`).
    let d = js_sys::Date::new_0(); // new Date() → now
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}",
        d.get_full_year(),
        d.get_month() as u32 + 1,
        d.get_date(),
        d.get_hours(),
        d.get_minutes()
    )
}

/// Wraps the current textarea selection (or a placeholder) in markdown markers
/// and restores focus + selection inside the new markup. The description field is
/// looked up by id — a NodeRef::on_load cannot be used here because it panics on
/// remount (tachys 0.2 one-shot closure) and this modal remounts every reopen.
fn apply_markdown(m: AppModel, kind: MdKind) {
    let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector("#ed-desc").ok().flatten())
        .and_then(|n| n.dyn_ref::<web_sys::HtmlTextAreaElement>().cloned())
    else {
        return;
    };
    let (before_sel, after_sel) = match kind {
        MdKind::Bold => ("**", "**"),
        MdKind::Italic => ("*", "*"),
        MdKind::Underline => ("__", "__"),
        MdKind::Code => ("`", "`"),
        MdKind::Link => ("[", "](url)"),
        _ => ("", ""),
    };
    let value = el.value();
    let start = el
        .selection_start()
        .ok()
        .flatten()
        .map(|v| v as usize)
        .unwrap_or(value.len())
        .min(value.len());
    let end = el
        .selection_end()
        .ok()
        .flatten()
        .map(|v| v as usize)
        .unwrap_or(start)
        .clamp(start, value.len());
    let selected = &value[start..end];
    let body = if selected.is_empty() {
        "text".to_string()
    } else {
        selected.to_string()
    };
    let (insert, sel_off) = match kind {
        MdKind::BulletList => (format!("\n- {body}"), 2),
        MdKind::NumberedList => (format!("\n1. {body}"), 3),
        _ => (format!("{before_sel}{body}{after_sel}"), before_sel.len()),
    };
    let next = format!("{}{}{}", &value[..start], insert, &value[end..]);
    el.set_value(&next);
    m.edit_desc.set(next.clone());
    let new_start = start + sel_off;
    let new_end = new_start + body.len();
    let _ = el.set_selection_range(new_start as u32, new_end as u32);
    el.focus();
}

/// Relative "x ago" label for the Activity card's latest comment (also used by the profile Mentions tab).
pub(crate) fn relative_time(iso_utc: &str) -> String {
    let seconds = iso_utc.parse::<i64>().ok().or_else(|| {
        // ISO-8601 UTC ("2025-01-02T03:04:05Z" or with fractional seconds).
        let digits: String = iso_utc
            .chars()
            .filter(|c| c.is_ascii_digit())
            .take(14)
            .collect();
        if digits.len() != 14 {
            return None;
        }
        let (y, mo, d, h, mi, s) = (
            digits.get(0..4)?.parse::<i64>().ok()?,
            digits.get(4..6)?.parse::<u32>().ok()?,
            digits.get(6..8)?.parse::<u32>().ok()?,
            digits.get(8..10)?.parse::<u32>().ok()?,
            digits.get(10..12)?.parse::<u32>().ok()?,
            digits.get(12..14)?.parse::<u32>().ok()?,
        );
        // Days from 1970-01-01 (civil calendar; display-only precision).
        let era = if y >= 1971 { 0 } else { -1 };
        let y4 = y + 4800 - era;
        let mp = if mo > 2 { mo as i64 - 3 } else { mo as i64 + 9 };
        let ddn = (153 * mp + 2) / 5 + d as i64 - 1;
        let era_day = 365 * y4 + y4 / 4 - y4 / 100 + y4 / 400 + ddn;
        Some(era_day * 86400 + h as i64 * 3600 + mi as i64 * 60 + s as i64)
    });
    let Some(secs) = seconds else {
        return String::new();
    };
    // Portable clock: SystemTime/Instant panic on wasm32-unknown-unknown.
    let now = (now_ms() / 1000) as i64;
    let diff = (secs - now).abs();
    if diff < 60 {
        "just now".to_string()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86400 {
        format!("{}h ago", diff / 3600)
    } else {
        format!("{}d ago", diff / 86400)
    }
}

fn tag_section(m: AppModel, task: &Task) -> AnyView {
    let card_id = task.id;
    let board_id = m.selected.get();
    let assigned = task.tags.clone();
    let assigned_ids = assigned.iter().map(|tag| tag.id).collect::<Vec<_>>();
    let board_tags = m.board.get().map(|board| board.tags).unwrap_or_default();
    let available: Vec<Tag> = board_tags
        .iter()
        .filter(|tag| !assigned_ids.contains(&tag.id))
        .cloned()
        .collect();
    // Auto-suggest (card 103, extended by card 121): unassigned board tags whose name appears in the card's
    // name or description, so a matching tag can be applied with one click.
    let suggested = suggested_tags(
        &board_tags,
        &assigned_ids,
        &task.name,
        task.description.as_deref(),
    );
    let new_tag = RwSignal::new(String::new());
    view! {
        <section class="tag-editor ed-tag-body">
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
    let unit = RwSignal::new(
        tag.min_estimated_completion_time_unit
            .clone()
            .unwrap_or_else(|| "hours".into()),
    );
    let tag_id = tag.id;
    let tag_name = tag.name.clone();
    view! { <article class="tag-editor-row"><div class="tag-editor-row-head"><strong>{tag_name}</strong><button class="icon-btn danger" type="button" title="Remove tag from this card" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { remove_tag_flow(m2, card_id, tag_id).await; }); }>{"×"}</button></div><label class="tag-estimate-toggle"><input type="checkbox" prop:checked=move || enabled.get() on:change=move |_| enabled.update(|value| *value = !*value)/>" Include in Project Outlook"</label><div class="tag-estimate-fields"><label>"Min"<input type="number" min="0" step="0.25" prop:value=move || min.get() on:input=move |ev| min.set(crate::app::event_target_value(&ev))/></label><label>"Max"<input type="number" min="0" step="0.25" prop:value=move || max.get() on:input=move |ev| max.set(crate::app::event_target_value(&ev))/></label><label>"Unit"<select prop:value=move || unit.get() on:change=move |ev| unit.set(crate::app::event_target_value(&ev))><option value="minutes">"Minutes"</option><option value="hours">"Hours"</option><option value="days">"Days"</option><option value="weeks">"Weeks"</option></select></label><button class="btn" type="button" on:click=move |_| { let mut update = tag.clone(); update.use_estimated_completion_duration = enabled.get(); update.min_estimated_completion_time = min.get().parse().unwrap_or(0.0); update.max_estimated_completion_time = max.get().parse().unwrap_or(update.min_estimated_completion_time); update.min_estimated_completion_time_unit = Some(unit.get()); update.max_estimated_completion_time_unit = Some(unit.get()); let m2=m; leptos::task::spawn_local(async move { save_tag_flow(m2, card_id, update).await; }); }>{"Save estimate"}</button></div></article> }.into_any()
}

async fn assign_tag_flow(m: AppModel, card_id: i64, tag_id: i64) {
    match crate::ipc::add_tag_to_card(card_id, tag_id).await {
        Ok(()) => {
            refresh_editor_after_tag_change(m, card_id).await;
            // Re-assigning clears any earlier dismissal, so a later save may
            // auto-assign the tag again if the user removes it once more.
            m.edit_dismissed_tag_ids.update(|ids| ids.retain(|id| *id != tag_id));
        }
        Err(error) => set_status(m, format!("could not add tag: {error}")),
    }
}
async fn remove_tag_flow(m: AppModel, card_id: i64, tag_id: i64) {
    match crate::ipc::remove_tag_from_card(card_id, tag_id).await {
        Ok(()) => {
            refresh_editor_after_tag_change(m, card_id).await;
            // Card 282: remember that the user removed this tag from the card
            // being edited, so the save-time auto-assign (card 121) cannot pull
            // it back in from a text match when "Save changes" runs. The refresh
            // below re-opens the editor for the same card, which keeps this
            // session's dismissals.
            m.edit_dismissed_tag_ids.update(|ids| {
                if !ids.contains(&tag_id) {
                    ids.push(tag_id);
                }
            });
        }
        Err(error) => set_status(m, format!("could not remove tag: {error}")),
    }
}
async fn create_and_assign_tag_flow(m: AppModel, card_id: i64, board_id: i64, name: String) {
    match crate::ipc::create_tag(board_id, name, None).await {
        Ok(tag_id) => match crate::ipc::add_tag_to_card(card_id, tag_id).await {
            Ok(()) => {
                crate::app::refresh_board(m).await;
                refresh_editor_after_tag_change(m, card_id).await;
            }
            Err(error) => set_status(m, format!("could not assign new tag: {error}")),
        },
        Err(error) => set_status(m, format!("could not create tag: {error}")),
    }
}
async fn save_tag_flow(m: AppModel, card_id: i64, tag: Tag) {
    match crate::ipc::save_tag(&tag).await {
        Ok(()) => {
            crate::app::refresh_board(m).await;
            refresh_editor_after_tag_change(m, card_id).await;
        }
        Err(error) => set_status(m, format!("could not save tag estimate: {error}")),
    }
}

async fn refresh_editor_after_tag_change(m: AppModel, card_id: i64) {
    crate::app::refresh_task_details(m, card_id).await;
    crate::app::reopen_editor(m, card_id).await;
}

fn member_section(m: AppModel, task: &Task) -> AnyView {
    let card_id = task.id;
    let assigned = task.members.clone();
    let assigned_ids = assigned.iter().map(|member| member.id).collect::<Vec<_>>();
    let all_members = m.members.get();
    let available = all_members
        .iter()
        .filter(|member| !assigned_ids.contains(&member.id))
        .cloned()
        .collect::<Vec<_>>();
    let new_member = RwSignal::new(String::new());
    view! {
        <section class="member-editor ed-member-body">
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
    let initial = member
        .name
        .chars()
        .next()
        .unwrap_or('?')
        .to_ascii_uppercase()
        .to_string();
    let avatar_preview = member.avatar.as_deref().and_then(image_data_url);
    let name = RwSignal::new(member.name);
    let description = RwSignal::new(member.description.unwrap_or_default());
    view! { <article class="member-manage-row"><label class="member-avatar-upload" title="Choose an avatar image">{match avatar_preview { Some(url) => view! { <img src=url alt="" /> }.into_any(), None => view! { <span>{initial}</span> }.into_any() }}<input type="file" accept="image/*" style="display:none" on:change=move |ev| { let Some(target) = ev.target() else { return }; let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() else { return }; if let Some(file) = input.files().and_then(|files| files.item(0)) { let m2=m; leptos::task::spawn_local(async move { upload_member_avatar_flow(m2, card_id, member_id, file).await; }); } let _ = input.set_value(""); }/></label><input class="text" aria-label="Member name" prop:value=move || name.get() on:input=move |ev| name.set(crate::app::event_target_value(&ev))/><input class="text" aria-label="Member role or description" placeholder="Role or description" prop:value=move || description.get() on:input=move |ev| description.set(crate::app::event_target_value(&ev))/><button class="btn" type="button" on:click=move |_| { let trimmed = name.get().trim().to_string(); if trimmed.is_empty() { set_status(m, "member name cannot be empty"); return; } let role = description.get().trim().to_string(); let m2=m; leptos::task::spawn_local(async move { save_member_flow(m2, card_id, member_id, trimmed, role).await; }); }>{"Save"}</button></article> }.into_any()
}

async fn refresh_editor_after_member_change(m: AppModel, card_id: i64) {
    match crate::ipc::list_members().await {
        Ok(members) => m.members.set(members),
        Err(error) => set_status(m, format!("could not refresh members: {error}")),
    }
    crate::app::refresh_board(m).await;
    crate::app::refresh_task_details(m, card_id).await;
    crate::app::reopen_editor(m, card_id).await;
}

async fn assign_member_flow(m: AppModel, card_id: i64, member_id: i64) {
    match crate::ipc::add_member_to_card(card_id, member_id).await {
        Ok(()) => refresh_editor_after_member_change(m, card_id).await,
        Err(error) => set_status(m, format!("could not assign member: {error}")),
    }
}
async fn remove_member_from_card_flow(m: AppModel, card_id: i64, member_id: i64) {
    match crate::ipc::remove_member_from_card(card_id, member_id).await {
        Ok(()) => refresh_editor_after_member_change(m, card_id).await,
        Err(error) => set_status(m, format!("could not remove member: {error}")),
    }
}
async fn create_and_assign_member_flow(m: AppModel, card_id: i64, name: String) {
    match crate::ipc::create_member(name).await {
        Ok(member_id) => assign_member_flow(m, card_id, member_id).await,
        Err(error) => set_status(m, format!("could not create member: {error}")),
    }
}
async fn save_member_flow(
    m: AppModel,
    card_id: i64,
    member_id: i64,
    name: String,
    description: String,
) {
    match crate::ipc::save_member(
        member_id,
        name,
        if description.is_empty() {
            None
        } else {
            Some(description)
        },
    )
    .await
    {
        Ok(1) => refresh_editor_after_member_change(m, card_id).await,
        Ok(_) => set_status(m, "member no longer exists"),
        Err(error) => set_status(m, format!("could not save member: {error}")),
    }
}
async fn upload_member_avatar_flow(m: AppModel, card_id: i64, member_id: i64, file: web_sys::File) {
    let buffer = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
        Ok(value) => value,
        Err(_) => {
            set_status(m, "could not read avatar image");
            return;
        }
    };
    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
    if image_data_url(&bytes).is_none() {
        set_status(m, "choose a PNG, JPEG, GIF, or WebP avatar image");
        return;
    }
    match crate::ipc::save_member_avatar(member_id, Some(bytes)).await {
        Ok(1) => refresh_editor_after_member_change(m, card_id).await,
        Ok(_) => set_status(m, "member no longer exists"),
        Err(error) => set_status(m, format!("could not save avatar: {error}")),
    }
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
                // Todo names render rich text so @mentions and #tk: refs are clickable (task 223).
                let name_html = crate::markdown::render_rich_inline_named(&name0, &crate::app::tk_names(&m));
                view! { <span class=name_class on:click=move |ev| open_editor_rich_link(&ev, m.clone()) inner_html=name_html></span> }.into_any()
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

/// Focuses the freshly mounted editor root (next macrotask) unless focus is
/// already inside it. Paste events go to the focused element, so without this
/// Ctrl+V right after opening the editor reached `<body>` and skipped the
/// editor's image-paste handler (card 286).
fn focus_editor_for_paste() {
    if let Some(window) = web_sys::window() {
        let focus_window = window.clone();
        let callback = Closure::once_into_js(move || {
            let Some(doc) = focus_window.document() else { return };
            let Ok(Some(editor)) = doc.query_selector(".overlay > .editor") else { return };
            if doc.active_element().is_some_and(|active| editor.contains(Some(&active))) {
                return;
            }
            if let Some(el) = editor.dyn_ref::<web_sys::HtmlElement>() {
                let _ = el.focus();
            }
        });
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
    }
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
                    if let Some(el) = input.dyn_ref::<web_sys::HtmlElement>() {
                        let _ = el.focus();
                    }
                }
            }
        });
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
    }
}

// ---------------------------------------------------------------------------
// Editor flows
// ---------------------------------------------------------------------------

/// Persists scalar edits (title/description/start date/due date/recurrence) via `save_task`.
async fn save_task_flow(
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
fn attachment_view(
    m: AppModel,
    a: &Attachment,
    task_id: i64,
    cover_attachment_id: Option<i64>,
) -> AnyView {
    let aid = a.id;
    let name = if a.name.trim().is_empty() {
        "file".to_string()
    } else {
        a.name.clone()
    };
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

pub(crate) fn format_size(n: usize) -> String {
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
        let mime = if file.type_().is_empty() {
            "image/png".to_string()
        } else {
            file.type_().to_string()
        };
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
                upload_attachment_flow(m.clone(), task_id, name, b64, true).await;
                // pasted images become the cover by default (card 213)
            }
            Err(e) => set_status(m.clone(), format!("could not read pasted image: {e}")),
        }
    }
}

/// Reads a picked file via `Blob.arrayBuffer()` and uploads its bytes to the
/// card. The raw bytes are base64-encoded as the IPC payload (the backend
/// decodes them into the attachment's `file` BLOB).
async fn upload_picked_file(m: AppModel, task_id: i64, file: web_sys::File) {
    let name = if file.name().is_empty() {
        "file".to_string()
    } else {
        file.name()
    };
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
    // Magic-byte sniff (same rule as the backend) decides whether this upload becomes the cover by default.
    let is_image = image_data_url(&bytes).is_some();
    upload_attachment_flow(m, task_id, name, STANDARD.encode(bytes), is_image).await;
}

async fn upload_attachment_flow(
    m: AppModel,
    task_id: i64,
    name: String,
    data_b64: String,
    becomes_cover: bool,
) {
    match crate::ipc::add_attachment(task_id, name.clone(), data_b64).await {
        Ok(_) => {
            if becomes_cover {
                set_status(m.clone(), format!("Attached {name} as cover"));
                crate::app::invalidate_cover(m.clone(), task_id); // the card's cover changed server-side; visible rows re-fetch it
            } else {
                set_status(m, format!("Attached {name}"));
            }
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

/// Deletes the card being edited, closes the modal, and repairs only the
/// affected column's window (mirrors the pre-redesign editor footer flow).
async fn delete_task_flow(m: AppModel, task_id: i64) {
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
async fn toggle_visibility_flow(m: AppModel, task_id: i64, is_hidden: bool) {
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

async fn move_task_flow(m: AppModel, task_id: i64, to_list_id: i64) {
    match crate::ipc::move_task(task_id, to_list_id, None).await {
        Ok(()) => set_status(m, "Task moved"),
        Err(e) => set_status(m, format!("could not move task: {e}")),
    }
    m.editing.set(None);
    // The task now sits in `to_list_id` (possibly an unloaded tail) — reconcile its row and the affected lists' windows.
    crate::app::reconcile_task(m, task_id).await;
}

async fn add_checklist_flow(m: AppModel, card_id: i64, name: String) {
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
async fn split_task_flow(m: AppModel, card_id: i64, checklist_id: i64) {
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

async fn remove_checklist_flow(m: AppModel, checklist_id: i64) {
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

async fn add_todo_flow(m: AppModel, checklist_id: i64, name: String) {
    match crate::ipc::add_todo(checklist_id, name).await {
        Ok(_) => {}
        Err(e) => set_status(m, format!("could not add checklist item: {e}")),
    }
    if let Some(t) = m.editing.get_untracked() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

async fn toggle_todo_flow(m: AppModel, todo_id: i64) {
    match crate::ipc::toggle_todo(todo_id).await {
        Ok(_) => {}
        Err(e) => set_status(m, format!("could not update checklist item: {e}")),
    }
    if let Some(t) = m.editing.get_untracked() {
        crate::app::refresh_task_details(m.clone(), t.id).await;
        reopen_editor(m, t.id).await;
    }
}

async fn remove_todo_flow(m: AppModel, todo_id: i64) {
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
async fn rename_checklist_flow(m: AppModel, checklist_id: i64, name: String) {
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
async fn rename_todo_flow(m: AppModel, todo_id: i64, name: String) {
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

fn cover_button(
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

fn request_set_cover(m: AppModel, task_id: i64, attachment_id: Option<i64>) {
    leptos::task::spawn_local(async move { set_cover_flow(m, task_id, attachment_id).await });
}

async fn set_cover_flow(m: AppModel, task_id: i64, attachment_id: Option<i64>) {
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

async fn toggle_released_flow(m: AppModel, task_id: i64) {
    match crate::ipc::toggle_released(task_id).await {
        Ok(released) => {
            m.edit_released.set(released);
        }
        Err(e) => set_status(m, format!("could not toggle released: {e}")),
    }
    crate::app::refresh_task_details(m, task_id).await;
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
