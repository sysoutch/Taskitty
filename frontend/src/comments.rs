//! Focused card comments surface, usable as an in-app overlay or its own
//! Tauri WebView window.

use leptos::prelude::*;
use lucide_leptos::{ExternalLink, Pencil, Pin, PinOff, Send, Trash2, X};
use taskitty_model::Task;

use crate::app::{confirm, set_status, AppModel};

/// Reactive source for the displayed row: resident board graph first (cards there are fully detailed), then the shared detail cache — so cards in an unloaded tail still render.
fn current_task(m: AppModel, id: i64) -> Option<Task> {
    m.board.get().and_then(|b| b.lists.into_iter().flat_map(|list| list.tasks).find(|task| task.id == id))
        .or_else(|| m.task_details.get().get(&id).cloned())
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
    let shell = if detached { "comments-window" } else if m.comments_pinned.get() { "comments-overlay pinned" } else { "comments-overlay" };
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
        view! { <p class="muted small">{"No comments yet."}</p> }.into_any()
    } else {
        task.comments.iter().map(|comment| comment_row(m, card_id, comment, done_note_id == Some(comment.id))).collect::<Vec<_>>().into_any()
    };
    view! {
        <div class=shell on:click=move |_| if !detached { m.comments_task_id.set(None); m.comments_pinned.set(false); }>
            <div class=move || if detached { "comments-content" } else { "comments-window" } on:click=move |ev| ev.stop_propagation()>
                <header class="comments-head"><div><span class="eyebrow">{"Task comments"}</span><h3>{task.name}</h3></div><div class="row">{header_controls}<button class="modal-close" type="button" title="Close comments" on:click=move |_| { if detached { leptos::task::spawn_local(async move { let _ = crate::ipc::close_window().await; }); } else { m.comments_task_id.set(None); m.comments_pinned.set(false); } }><X size=18 /></button></div></header>
                <div class="comments-list">{entries}</div>
                <footer class="comments-compose"><textarea placeholder="Write a comment..." prop:value=move || draft.get() on:input=move |ev| draft.set(crate::app::event_target_value(&ev))></textarea><button class="btn primary" type="button" title="Add comment" on:click=move |_| add_comment(m, card_id, draft)><Send size=16 />{"Add"}</button></footer>
            </div>
        </div>
    }.into_any()
}

fn comment_row(m: AppModel, card_id: i64, comment: &taskitty_model::Comment, is_done_note: bool) -> AnyView {
    let comment_id = comment.id;
    let author = comment.author_name.clone().unwrap_or_else(|| "Unknown member".to_string());
    let added = comment.added_datetime.clone();
    let message = comment.message.clone();
    let edit_message = message.clone();
    let article_class: &'static str = if is_done_note { "comment done-note" } else { "comment" };
    view! { <article class=article_class data-comment-id=move || comment_id.to_string()><div class="comment-meta"><strong>{author}</strong><span>{added}</span>{if is_done_note { view! { <span class="done-note-badge">{"Completion note"}</span> }.into_any() } else { view! {}.into_any() }}<button class="icon-btn" type="button" title="Edit comment" on:click=move |_| { let Some(window) = web_sys::window() else { return; }; let Ok(Some(updated)) = window.prompt_with_message_and_default("Edit comment", &edit_message) else { return; }; let updated = updated.trim().to_string(); if updated.is_empty() || updated == edit_message { return; } let m2=m; leptos::task::spawn_local(async move { match crate::ipc::edit_comment(comment_id, updated).await { Ok(()) => crate::app::refresh_task_details(m2, card_id).await, Err(error) => set_status(m2, format!("could not edit comment: {error}")), } }); }><Pencil size=14 /></button><button class="icon-btn danger" type="button" title="Delete comment" on:click=move |_| { if confirm("Delete this comment?") { let m2=m; leptos::task::spawn_local(async move { match crate::ipc::delete_comment(comment_id).await { Ok(()) => { crate::app::refresh_task_details(m2, card_id).await; }, Err(error) => set_status(m2, format!("could not delete comment: {error}")), } }); } }><Trash2 size=14 /></button></div><p>{message}</p></article> }.into_any()
}

fn add_comment(m: AppModel, card_id: i64, draft: RwSignal<String>) {
    let message = draft.get().trim().to_string();
    if message.is_empty() { return; }
    draft.set(String::new());
    leptos::task::spawn_local(async move {
        match crate::ipc::add_comment(card_id, message).await {
            Ok(_) => { crate::app::refresh_task_details(m, card_id).await; }
            Err(error) => set_status(m, format!("could not add comment: {error}")),
        }
    });
}
