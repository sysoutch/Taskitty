//! Focused card comments surface, usable as an in-app overlay or its own
//! Tauri WebView window.

use leptos::prelude::*;
use lucide_leptos::{ExternalLink, MessageSquare, Paperclip, Pencil, Pin, PinOff, Send, Trash2, X};
use taskitty_model::{Attachment, Task};
use wasm_bindgen::JsCast;

use crate::app::{confirm, set_status, AppModel};

/// Reactive source for the displayed row: resident board graph first (cards there are fully detailed), then the shared detail cache — so cards in an unloaded tail still render.
fn current_task(m: AppModel, id: i64) -> Option<Task> {
    m.board
        .get()
        .and_then(|b| {
            b.lists
                .into_iter()
                .flat_map(|list| list.tasks)
                .find(|task| task.id == id)
        })
        .or_else(|| m.task_details.get().get(&id).cloned())
}

/// Opens Taskitty reference links (`#tk:` tokens) inside the app and external URLs in the system browser — same convention as the editor's rich previews (task 220).
fn open_comment_link<T>(ev: &T, m: AppModel)
where
    T: wasm_bindgen::JsCast,
{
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

pub fn CommentsSurface(m: AppModel, detached: bool) -> AnyView {
    let draft = RwSignal::new(String::new());
    view! {
        {move || match m.comments_task_id.get().and_then(|id| current_task(m, id)) {
            Some(task) => comments_window(m, task, draft, detached),
            None if detached => view! { <main class="comments-window"><p class="muted">{"Loading comments..."}</p></main> }.into_any(),
            None => ().into_any(),
        }}
    }.into_any()
}

fn comments_window(m: AppModel, task: Task, draft: RwSignal<String>, detached: bool) -> AnyView {
    let card_id = task.id;
    // The completion note (latest post-done comment, else latest pre-done — see Task::completion_note) is highlighted — mirrors Progress Report.
    let done_note_id = task.completion_note().map(|c| c.id);
    let board_id = m.selected.get();
    // Comment attachment BLOBs stay out of the board graph; load them once per surface build (the overlay rebuilds on every open and after detail refresh, so this fresh signal never shows stale files — same rule as the editor's Attachments card).
    let comment_attachments = RwSignal::new(Vec::<(i64, Attachment)>::new());
    {
        let m2 = m.clone();
        leptos::task::spawn_local(async move {
            match crate::ipc::task_comment_attachments(card_id).await {
                Ok(items) => comment_attachments.set(items),
                Err(error) => {
                    set_status(m2, format!("could not load comment attachments: {error}"))
                }
            }
        });
    }
    // Files picked in the composer before posting; attached to the new comment when "Add" is pressed.
    let staged_files = RwSignal::new(Vec::<(String, String)>::new());
    let shell = if detached {
        "comments-window"
    } else if m.comments_pinned.get() {
        "comments-overlay pinned"
    } else {
        "comments-overlay"
    };
    let header_controls = if detached {
        ().into_any()
    } else {
        view! {
            <button class="icon-btn" type="button" title=move || if m.comments_pinned.get() { "Unpin comments" } else { "Pin comments" } on:click=move |_| m.comments_pinned.update(|value| *value = !*value)>
                {move || if m.comments_pinned.get() { view! { <PinOff size=16 /> }.into_any() } else { view! { <Pin size=16 /> }.into_any() }}
            </button>
            <button class="icon-btn" type="button" title="Open in a separate window" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { match crate::ipc::open_comments_window(card_id, board_id).await { Ok(()) => set_status(m2, "Comments opened in a separate window"), Err(error) => set_status(m2, format!("could not open comments window: {error}")), } }); }><ExternalLink size=16 /></button>
        }.into_any()
    };
    let entries = if task.comments.is_empty() {
        view! { <p class="comments-empty"><MessageSquare size=20 />{"No comments yet. Write the first one below."}</p> }.into_any()
    } else {
        task.comments
            .iter()
            .map(|comment| {
                comment_row(
                    m,
                    card_id,
                    comment,
                    done_note_id == Some(comment.id),
                    comment_attachments,
                )
            })
            .collect::<Vec<_>>()
            .into_any()
    };
    view! {
        <div class=shell on:click=move |_| if !detached { m.comments_task_id.set(None); m.comments_pinned.set(false); }>
            <div class=move || if detached { "comments-content" } else { "comments-window" } on:click=move |ev| ev.stop_propagation()>
                <header class="comments-head"><div><span class="comments-kicker"><MessageSquare size=14 />{format!("Comments ({})", task.comments.len())}</span><h3>{task.name}</h3></div><div class="row comments-head-tools">{header_controls}<button class="modal-close" type="button" title="Close comments" on:click=move |_| { if detached { leptos::task::spawn_local(async move { let _ = crate::ipc::close_window().await; }); } else { m.comments_task_id.set(None); m.comments_pinned.set(false); } }><X size=18 /></button></div></header>
                <div class="comments-list">{entries}</div>
                <footer class="comments-compose">{move || staged_chips(staged_files)}{crate::reference_picker::reference_textarea(m, draft, "comments-draft", "comments-draft-input", "Write a comment...", 3, None)}<label class="att-add att-clip" title="Attach files to the new comment"><Paperclip size=16 /><input type="file" multiple style="display:none" on:change=move |ev| { let Some(target) = ev.target() else { return }; let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() else { return }; let files = input.files().map(|list| (0..list.length()).filter_map(|i| list.item(i)).collect::<Vec<_>>()).unwrap_or_default(); if !files.is_empty() { stage_composer_files(m, staged_files, files); } let _ = input.set_value(""); }/></label><button class="btn primary" type="button" title="Add comment" on:click=move |_| post_comment(m, card_id, draft, staged_files)><Send size=16 />{"Add"}</button></footer>
            </div>
        </div>
    }.into_any()
}

fn comment_row(
    m: AppModel,
    card_id: i64,
    comment: &taskitty_model::Comment,
    is_done_note: bool,
    attachments: RwSignal<Vec<(i64, Attachment)>>,
) -> AnyView {
    let comment_id = comment.id;
    let author = comment
        .author_name
        .clone()
        .unwrap_or_else(|| "Unknown member".to_string());
    // Shown as "3d ago"; the exact local time is the tooltip.
    let added_label = crate::editor::relative_time(&comment.added_datetime);
    let added_exact = crate::editor::readable_datetime(&comment.added_datetime);
    let initial = author.chars().next().unwrap_or('?').to_uppercase().to_string();
    let message = comment.message.clone();
    let edit_message = crate::markdown::display_mentions(&message, &crate::app::tk_names(&m));
    // Comments render as Markdown with clickable #tk: references and external links (task 220).
    let body_html = move || crate::markdown::render_rich_named(&message, &crate::app::tk_names(&m));
    let article_class: &'static str = if is_done_note {
        "comment done-note"
    } else {
        "comment"
    };
    // Lives in the comment's action row, next to edit and delete.
    let attach_control = view! { <label class="icon-btn comment-attach" title="Attach a file to this comment"><Paperclip size=14 /><input type="file" style="display:none" on:change=move |ev| { let Some(target) = ev.target() else { return }; let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() else { return }; if let Some(file) = input.files().and_then(|files| files.item(0)) { leptos::task::spawn_local(async move { attach_picked_file(m, card_id, comment_id, file).await }); } let _ = input.set_value(""); }/></label> };
    view! { <article class=article_class data-comment-id=move || comment_id.to_string()><div class="comment-meta"><span class="comment-avatar" aria-hidden="true">{initial}</span><strong>{author}</strong><time title=added_exact.clone()>{if added_label.is_empty() { added_exact.clone() } else { added_label }}</time>{if is_done_note { view! { <span class="done-note-badge">{"Completion note"}</span> }.into_any() } else { view! {}.into_any() }}<span class="meta-spacer"></span>{attach_control}<button class="icon-btn" type="button" title="Edit comment" on:click=move |_| { let Some(window) = web_sys::window() else { return; }; let Ok(Some(updated)) = window.prompt_with_message_and_default("Edit comment", &edit_message) else { return; }; let updated = updated.trim().to_string(); if updated.is_empty() || updated == edit_message { return; } let updated = crate::markdown::encode_mentions(&updated, &crate::app::tk_names(&m)); let m2=m; leptos::task::spawn_local(async move { match crate::ipc::edit_comment(comment_id, updated).await { Ok(()) => crate::app::refresh_task_details(m2, card_id).await, Err(error) => set_status(m2, format!("could not edit comment: {error}")), } }); }><Pencil size=14 /></button><button class="icon-btn danger" type="button" title="Delete comment" on:click=move |_| { if confirm("Delete this comment?") { let m2=m; leptos::task::spawn_local(async move { match crate::ipc::delete_comment(comment_id).await { Ok(()) => { crate::app::refresh_task_details(m2, card_id).await; }, Err(error) => set_status(m2, format!("could not delete comment: {error}")), } }); } }><Trash2 size=14 /></button></div><div class="comment-body" inner_html=body_html on:click=move |ev| open_comment_link(&ev, m)></div>{move || { let items: Vec<Attachment> = attachments.get().into_iter().filter(|(cid, _)| *cid == comment_id).map(|(_, a)| a).collect(); if items.is_empty() { view! {}.into_any() } else { view! { <div class="comment-attachments">{items.iter().map(|a| attachment_chip(m, card_id, a)).collect::<Vec<_>>()}</div> }.into_any() } }}</article> }.into_any()
}

/// Posts the draft comment and attaches any staged files to it (task 178). If posting fails, the staged selection is restored.
fn post_comment(
    m: AppModel,
    card_id: i64,
    draft: RwSignal<String>,
    staged: RwSignal<Vec<(String, String)>>,
) {
    let message = crate::markdown::encode_mentions(draft.get().trim(), &crate::app::tk_names(&m));
    let pending = staged.get();
    if message.is_empty() && pending.is_empty() {
        return;
    }
    if message.is_empty() {
        set_status(m, "write a comment to attach the selected file(s)");
        return;
    }
    draft.set(String::new());
    staged.set(Vec::new());
    leptos::task::spawn_local(async move {
        match crate::ipc::add_comment(card_id, message).await {
            Ok(comment_id) => {
                let mut failed = 0usize;
                for (name, b64) in pending {
                    if crate::ipc::add_comment_attachment(comment_id, name, b64)
                        .await
                        .is_err()
                    {
                        failed += 1;
                    }
                }
                crate::app::refresh_task_details(m.clone(), card_id).await;
                if failed > 0 {
                    set_status(
                        m,
                        format!("comment added; {failed} file(s) could not be attached"),
                    );
                }
            }
            Err(error) => {
                staged.set(pending);
                set_status(m, format!("could not add comment: {error}"));
            }
        }
    });
}

/// Staged composer files (name + base64 payload) shown above the textarea until posted.
fn staged_chips(staged: RwSignal<Vec<(String, String)>>) -> AnyView {
    let items = staged.get();
    if items.is_empty() {
        return ().into_any();
    }
    view! { <div class="comments-staged">
        {items.iter().enumerate().map(|(i, (name, _))| {
            let idx = i;
            let label = name.clone();
            view! { <span class="staged-chip">{label}<button class="icon-btn" type="button" title="Remove from selection" on:click=move |_| staged.update(|v| { let _ = v.remove(idx); })>{ "×".to_string() }</button></span> }
        }).collect::<Vec<_>>()}
    </div> }.into_any()
}

/// Reads a picked file via `Blob.arrayBuffer()` and base64-encodes its bytes as the IPC payload (the backend decodes them into the attachment's `file` BLOB).
async fn read_file_b64(file: web_sys::File) -> Option<String> {
    let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .ok()?;
    let buf: js_sys::ArrayBuffer = value.unchecked_into();
    let bytes: Vec<u8> = js_sys::Uint8Array::new(&buf).to_vec();
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    Some(STANDARD.encode(bytes))
}

/// Stages composer files (name + base64 payload) until the comment is posted.
fn stage_composer_files(
    m: AppModel,
    staged: RwSignal<Vec<(String, String)>>,
    files: Vec<web_sys::File>,
) {
    leptos::task::spawn_local(async move {
        for file in files {
            let name = if file.name().is_empty() {
                "file".to_string()
            } else {
                file.name()
            };
            match read_file_b64(file).await {
                Some(b64) => staged.update(|v| v.push((name, b64))),
                None => set_status(m.clone(), format!("could not read {name}")),
            }
        }
    });
}

/// One attachment chip under a comment row: image preview when the stored bytes are a known image format, otherwise name/size plus remove.
fn attachment_chip(m: AppModel, card_id: i64, a: &Attachment) -> AnyView {
    let aid = a.id;
    let name = if a.name.trim().is_empty() {
        "file".to_string()
    } else {
        a.name.clone()
    };
    let size_bytes = a.file.as_ref().map(|b| b.len()).unwrap_or(0);
    // Sniff image magic bytes so previews work without a stored MIME type.
    let preview: Option<String> = a
        .file
        .as_ref()
        .and_then(|b| crate::editor::image_data_url(b));
    view! { <span class="att-chip">
        {if let Some(src) = &preview {
            view! { <img src=src.clone() alt="" /> }.into_any()
        } else {
            view! { <span class="att-ico"><lucide_leptos::FileText size=16 /></span> }.into_any()
        }}
        <span class="att-meta"><strong>{name}</strong><span class="muted small">{crate::editor::format_size(size_bytes)}</span></span>
        <button class="icon-btn danger" title="Remove file" on:click=move |_| {
            if confirm("Remove this file?") {
                leptos::task::spawn_local(async move { remove_comment_attachment_flow(m, card_id, aid).await });
            }
        }><lucide_leptos::Trash2 size=14 /></button>
    </span> }.into_any()
}

/// Attaches a picked file directly to an existing comment.
async fn attach_picked_file(m: AppModel, card_id: i64, comment_id: i64, file: web_sys::File) {
    let name = if file.name().is_empty() {
        "file".to_string()
    } else {
        file.name()
    };
    match read_file_b64(file).await {
        Some(b64) => match crate::ipc::add_comment_attachment(comment_id, name, b64).await {
            Ok(_) => {
                set_status(m.clone(), "File attached");
                crate::app::refresh_task_details(m, card_id).await;
            }
            Err(error) => set_status(m, format!("could not attach file: {error}")),
        },
        None => set_status(m, "could not read the picked file"),
    }
}

async fn remove_comment_attachment_flow(m: AppModel, card_id: i64, attachment_id: i64) {
    match crate::ipc::remove_attachment(attachment_id).await {
        Ok(()) => {
            set_status(m.clone(), "File removed");
            crate::app::refresh_task_details(m, card_id).await;
        }
        Err(error) => set_status(m, format!("could not remove file: {error}")),
    }
}
