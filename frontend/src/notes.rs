//! Workspace notes backed by Taskitty's shared `note` table.
//!
//! Edits auto-save after a short debounce ([`AUTOSAVE_DELAY_MS`] of idle time)
//! and the toolbar shows a saved / unsaved / saving indicator next to the note
//! title. Switching notes, starting a new one, or leaving the Notes view all
//! flush pending edits first so nothing is lost in flight.
//!
//! Flushes that may outlive the component (debounce timers, unmount cleanup)
//! persist from plain [`PendingEdit`] snapshots instead of reactive signals:
//! Leptos disposes a component's signals when its owner is cleaned up, and
//! touching them afterwards panics.

use std::sync::{Arc, Mutex};

use leptos::prelude::*;
use taskitty_model::Note;
use wasm_bindgen::{closure::Closure, JsCast};

use crate::app::{confirm, event_target_value, set_error_status, set_status, AppModel};

async fn refresh(m: AppModel) {
    match crate::ipc::list_notes().await {
        Ok(items) => m.notes.set(items),
        Err(e) => set_status(m, format!("could not load notes: {e}")),
    }
}

/// How long the editor may sit idle before pending edits are persisted.
const AUTOSAVE_DELAY_MS: i32 = 1_200;

/// The editor is dirty when its current text differs (ignoring surrounding
/// whitespace, which we trim before persisting) from what was last saved.
fn is_dirty(
    title: RwSignal<String>,
    content: RwSignal<String>,
    saved_title: RwSignal<String>,
    saved_content: RwSignal<String>,
) -> bool {
    title.get().trim() != saved_title.get() || content.get().trim() != saved_content.get()
}

fn save_state_label(
    selected: RwSignal<Option<i64>>,
    title: RwSignal<String>,
    content: RwSignal<String>,
    saved_title: RwSignal<String>,
    saved_content: RwSignal<String>,
    saving: RwSignal<bool>,
) -> String {
    if saving.get() {
        return "Saving…".to_string();
    }
    if is_dirty(title, content, saved_title, saved_content) {
        return "Unsaved changes".to_string();
    }
    if selected.get().is_none() && title.get().trim().is_empty() {
        return "Not saved yet".to_string();
    }
    "Saved".to_string()
}

/// Plain (non-reactive) mirror of one unsaved edit, captured on every keystroke.
/// Debounce timers and unmount cleanup may run after the component's signals are
/// disposed, so they persist from this snapshot instead of reading signals — a
/// signal read after disposal panics in debug builds.
#[derive(Clone, PartialEq)]
struct PendingEdit {
    /// Note id the text belongs to; `None` means a not-yet-created note.
    target: Option<i64>,
    title: String,
    content: String,
    saved_title: String,
    saved_content: String,
}

/// Lock a plain state slot; poisoning is impossible on wasm's single thread and
/// recovering from it keeps a stray panic from wedging the editor.
fn lock<T>(slot: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Snapshot variant of [`is_dirty`].
fn edit_is_dirty(edit: &PendingEdit) -> bool {
    edit.title.trim() != edit.saved_title || edit.content.trim() != edit.saved_content
}

/// Cancel any pending debounce timer.
fn cancel_autosave(timer_handle: &Arc<Mutex<Option<i32>>>) {
    let Some(handle) = lock(timer_handle).take() else {
        return;
    };
    if let Some(window) = web_sys::window() {
        let _ = window.clear_timeout_with_handle(handle);
    }
}

/// Persist one captured edit without reading any component signals, so it is
/// safe to run from a debounce timer or unmount cleanup that outlives the view.
/// App-level state (`m.notes`, `m.selected_note`) always updates; the editor's
/// own baselines are only touched while still mounted (see [`finish_save`]).
fn persist_edit(
    m: AppModel,
    selected: RwSignal<Option<i64>>,
    edit: PendingEdit,
    title: RwSignal<String>,
    content: RwSignal<String>,
    saved_title: RwSignal<String>,
    saved_content: RwSignal<String>,
    saving: RwSignal<bool>,
    pending: Arc<Mutex<Option<PendingEdit>>>,
) {
    let note_title = edit.title.trim().to_string();
    if note_title.is_empty() || !edit_is_dirty(&edit) {
        return;
    }
    let stored_content = edit.content.trim().to_string();
    let note_content = (!stored_content.is_empty()).then_some(stored_content.clone());
    let _ = saving.try_set(true);
    leptos::task::spawn_local(async move {
        let result: Result<Option<i64>, String> = match edit.target {
            Some(id) => crate::ipc::save_note(id, note_title.clone(), note_content)
                .await
                .map(|_| None),
            None => crate::ipc::create_note(note_title.clone(), note_content)
                .await
                .map(Some),
        };
        match result {
            Ok(created_id) => {
                let snap_title = edit.title.clone();
                let snap_content = edit.content.clone();
                finish_save(
                    m,
                    selected,
                    edit.target,
                    created_id,
                    note_title,
                    stored_content,
                    snap_title,
                    snap_content,
                    title,
                    content,
                    saved_title,
                    saved_content,
                    saving,
                    Some((pending, edit)),
                )
                .await;
            }
            Err(e) => {
                let _ = saving.try_set(false);
                set_error_status(m, format!("could not save note: {e}"));
            }
        }
    });
}

/// Debounce: every keystroke restarts the timer, and when it finally fires the
/// pending edit is persisted from its snapshot. The callback reads no signals,
/// so a stray firing after the Notes view unmounted (a safety net on top of the
/// unmount flush) is harmless instead of a disposed-signal panic.
fn schedule_autosave(
    m: AppModel,
    selected: RwSignal<Option<i64>>,
    pending: Arc<Mutex<Option<PendingEdit>>>,
    title: RwSignal<String>,
    content: RwSignal<String>,
    saved_title: RwSignal<String>,
    saved_content: RwSignal<String>,
    saving: RwSignal<bool>,
    timer_handle: Arc<Mutex<Option<i32>>>,
) {
    cancel_autosave(&timer_handle);
    let Some(window) = web_sys::window() else {
        // No JS timers available — persist immediately from the snapshot.
        if let Some(edit) = lock(&pending).clone() {
            persist_edit(
                m,
                selected,
                edit,
                title,
                content,
                saved_title,
                saved_content,
                saving,
                Arc::clone(&pending),
            );
        }
        return;
    };
    let callback = Closure::once_into_js(move || {
        if let Some(edit) = lock(&pending).clone() {
            persist_edit(
                m,
                selected,
                edit,
                title,
                content,
                saved_title,
                saved_content,
                saving,
                Arc::clone(&pending),
            );
        }
    });
    if let Ok(handle) = window.set_timeout_with_callback_and_timeout_and_arguments_0(
        callback.unchecked_ref(),
        AUTOSAVE_DELAY_MS,
    ) {
        *lock(&timer_handle) = Some(handle);
    }
}

/// Persist pending edits immediately (manual Save button, note switch, or new note).
fn flush_pending(
    m: AppModel,
    selected: RwSignal<Option<i64>>,
    title: RwSignal<String>,
    content: RwSignal<String>,
    saved_title: RwSignal<String>,
    saved_content: RwSignal<String>,
    saving: RwSignal<bool>,
    timer_handle: &Arc<Mutex<Option<i32>>>,
) {
    cancel_autosave(timer_handle);
    perform_save(
        m,
        selected,
        selected.get(),
        title,
        content,
        saved_title,
        saved_content,
        saving,
        false,
    );
}

/// Save the current editor state against `target` (`None` creates a new note).
/// The target is passed explicitly — never read from `selected` at save time — so
/// a flush can always persist into the note the editor text actually belongs to.
/// `notify` shows a status toast on success — manual saves only; auto-saves stay
/// silent and let the indicator speak.
fn perform_save(
    m: AppModel,
    selected: RwSignal<Option<i64>>,
    target: Option<i64>,
    title: RwSignal<String>,
    content: RwSignal<String>,
    saved_title: RwSignal<String>,
    saved_content: RwSignal<String>,
    saving: RwSignal<bool>,
    notify: bool,
) {
    let note_title = title.get().trim().to_string();
    if note_title.is_empty() {
        if notify {
            set_status(m, "Note title cannot be empty");
        }
        return;
    }
    // Nothing changed since the last save — skip the round-trip.
    if !is_dirty(title, content, saved_title, saved_content) {
        return;
    }
    let stored_content = content.get().trim().to_string();
    let note_content = (!stored_content.is_empty()).then_some(stored_content.clone());
    saving.set(true);
    // Snapshot the editor so it can be normalized to the stored (trimmed) form
    // after the round-trip without clobbering newer keystrokes.
    let snap_title = title.get();
    let snap_content = content.get();
    leptos::task::spawn_local(async move {
        let result: Result<Option<i64>, String> = match target {
            Some(id) => crate::ipc::save_note(id, note_title.clone(), note_content)
                .await
                .map(|_| None),
            None => crate::ipc::create_note(note_title.clone(), note_content)
                .await
                .map(Some),
        };
        match result {
            Ok(created_id) => {
                finish_save(
                    m,
                    selected,
                    target,
                    created_id,
                    note_title,
                    stored_content,
                    snap_title,
                    snap_content,
                    title,
                    content,
                    saved_title,
                    saved_content,
                    saving,
                    None,
                )
                .await;
                if notify {
                    set_status(m, "Note saved");
                }
            }
            Err(e) => {
                let _ = saving.try_set(false);
                set_error_status(m, format!("could not save note: {e}"));
            }
        }
    });
}

/// Post-save bookkeeping shared by interactive saves and snapshot flushes. The
/// component may have unmounted while the round-trip was in flight, so its
/// signals are only touched when still alive; app-level state always updates.
async fn finish_save(
    m: AppModel,
    selected: RwSignal<Option<i64>>,
    target: Option<i64>,
    created_id: Option<i64>,
    note_title: String,
    stored_content: String,
    snap_title: String,
    snap_content: String,
    title: RwSignal<String>,
    content: RwSignal<String>,
    saved_title: RwSignal<String>,
    saved_content: RwSignal<String>,
    saving: RwSignal<bool>,
    snapshot: Option<(Arc<Mutex<Option<PendingEdit>>>, PendingEdit)>,
) {
    let _ = saving.try_set(false);
    if selected.get() == target {
        // App-level selection survives unmount, so a note created by an unmount
        // flush is still selected when the user returns to Notes.
        if let Some(new_id) = created_id {
            selected.set(Some(new_id));
        }
        if !title.is_disposed() {
            saved_title.set(note_title.clone());
            saved_content.set(stored_content.clone());
            // Normalise the editor to the trimmed form we just stored.
            if title.get() == snap_title {
                title.set(note_title);
            }
            if content.get() == snap_content {
                content.set(stored_content);
            }
        }
    }
    refresh(m).await;
    // Drop the snapshot only when nothing newer was typed in the meantime, so a
    // later keystroke's autosave is never silently discarded.
    if let Some((pending, edit)) = snapshot {
        if lock(&pending).as_ref() == Some(&edit) {
            *lock(&pending) = None;
        }
    }
}

pub fn NotesArea(m: AppModel) -> impl IntoView {
    let selected = m.selected_note;
    let title = RwSignal::new(String::new());
    let content = RwSignal::new(String::new());
    let preview = RwSignal::new(false);
    let filter = RwSignal::new(String::new());
    // Last-persisted values (trimmed, exactly as stored in the database). The
    // editor is dirty whenever its current text differs from these baselines.
    let saved_title = RwSignal::new(String::new());
    let saved_content = RwSignal::new(String::new());
    let saving = RwSignal::new(false);
    // Plain (non-reactive) state for flushes that may outlive the component.
    // Leptos disposes this component's signals when its owner is cleaned up, so
    // anything a later callback might touch — the pending edit and the debounce
    // timer handle — must not be reactive.
    let pending = Arc::new(Mutex::new(None::<PendingEdit>));
    let timer_handle = Arc::new(Mutex::new(None::<i32>));
    // Clones for each consumer (Arcs are not Copy, and the closures below move them).
    let pending_effect = Arc::clone(&pending);
    let pending_cleanup = Arc::clone(&pending);
    let timer_cleanup = Arc::clone(&timer_handle);

    leptos::task::spawn_local(async move { refresh(m).await });

    // Load a note into the editor when the selection changes — including from
    // the sidebar list, which only sets `selected_note` and does not flush.
    // Re-runs on list refreshes so a selection that lands before the first fetch
    // still loads; once loaded for a given id it never re-syncs while that note
    // is open — except when the stored data moves ahead of our baselines (a
    // flush that completed after we left and came back), in which case the
    // editor adopts it as long as no newer keystrokes are pending.
    let loaded_for = RwSignal::new(None::<i64>);
    Effect::new(move |_| {
        let cur = selected.get();
        if cur.is_none() {
            saved_title.set(String::new());
            saved_content.set(String::new());
            loaded_for.set(None);
            *lock(&pending_effect) = None;
            return;
        }
        let id = cur.unwrap();
        if loaded_for.get() == Some(id) {
            if let Some(note) = m.notes.get().iter().find(|note| note.id == id) {
                let body = note.content.clone().unwrap_or_default();
                if (note.title != saved_title.get() || body != saved_content.get())
                    && !is_dirty(title, content, saved_title, saved_content)
                {
                    title.set(note.title.clone());
                    content.set(body.clone());
                    saved_title.set(note.title.clone());
                    saved_content.set(body);
                    *lock(&pending_effect) = None;
                }
            }
            return;
        }
        // The selection moved to a different note. If the editor still holds
        // edits for the previous one (a change that did not go through the list,
        // which flushes itself), persist them against that note first so they
        // cannot be lost or saved into the wrong place.
        if is_dirty(title, content, saved_title, saved_content) {
            perform_save(
                m,
                selected,
                loaded_for.get(),
                title,
                content,
                saved_title,
                saved_content,
                saving,
                false,
            );
        }
        let Some(note) = m.notes.get().into_iter().find(|note| note.id == id) else {
            return; // list not fetched yet — retry on the next refresh
        };
        let note_body = note.content.unwrap_or_default();
        title.set(note.title.clone());
        content.set(note_body.clone());
        saved_title.set(note.title);
        saved_content.set(note_body);
        loaded_for.set(Some(id));
        *lock(&pending_effect) = None;
    });

    // Flush pending edits when the Notes view unmounts. An effect watching
    // `active_view` cannot be relied on here: the parent re-render disposes this
    // component before such an effect would run, so the flush lives in the
    // owner's cleanup hook and works from the plain snapshot instead of signals.
    on_cleanup(move || {
        cancel_autosave(&timer_cleanup);
        if let Some(edit) = lock(&pending_cleanup).take() {
            persist_edit(
                m,
                selected,
                edit,
                title,
                content,
                saved_title,
                saved_content,
                saving,
                Arc::clone(&pending_cleanup),
            );
        }
    });
    // Each closure below moves its own copy of the plain state slots (Arcs are
    // not Copy, so every handler gets an explicit clone up front).
    let pending_title = Arc::clone(&pending);
    let timer_title = Arc::clone(&timer_handle);
    let pending_body = Arc::clone(&pending);
    let timer_body = Arc::clone(&timer_handle);
    let pending_new = Arc::clone(&pending);
    let timer_new = Arc::clone(&timer_handle);
    let timer_save = Arc::clone(&timer_handle);
    view! {
        <main class="board notes-view">
            <header class="notes-head view-header">
                <div><span class="notes-kicker">"WORKSPACE NOTEBOOK"</span><h2>"Notes"</h2><p>"Free-form workspace notes, stored in the compatible Taskitty database."</p></div>
                <button class="btn primary" type="button" on:click=move |_| { flush_pending(m, selected, title, content, saved_title, saved_content, saving, &timer_new); selected.set(None); title.set(String::new()); content.set(String::new()); *lock(&pending_new) = None; }>"New note"</button>
            </header>
            <div class="notes-layout">
                <aside class="notes-list" aria-label="Workspace notes">
                    <div class="notes-list-head"><span>"NOTES"</span><strong>{move || m.notes.get().len().to_string()}</strong></div>
                    <input class="text note-filter" placeholder="Filter notes..." prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev)) />
                    <div class="note-list-items">{move || {
                        let query = filter.get().trim().to_ascii_lowercase();
                        let notes = m.notes.get().into_iter().filter(|note| query.is_empty() || note.title.to_ascii_lowercase().contains(&query) || note.content.as_deref().unwrap_or_default().to_ascii_lowercase().contains(&query)).collect::<Vec<_>>();
                        if notes.is_empty() { view! { <p class="note-list-empty">{if query.is_empty() { "No notes yet. Start a useful one." } else { "No notes match this filter." }}</p> }.into_any() } else { notes.into_iter().map(|note| note_button(m, selected, title, content, saved_title, saved_content, saving, Arc::clone(&timer_handle), Arc::clone(&pending), note).into_any()).collect::<Vec<_>>().into_any() }
                    }}</div>
                </aside>
                <section class="note-editor">
                    <label class="note-title-field"><span>"NOTE TITLE"</span><input class="text note-title" placeholder="Give this note a useful name…" prop:value=move || title.get() on:input=move |ev| { let value = event_target_value(&ev); title.set(value.clone()); *lock(&pending_title) = Some(PendingEdit { target: selected.get(), title: value, content: content.get(), saved_title: saved_title.get(), saved_content: saved_content.get() }); schedule_autosave(m, selected, Arc::clone(&pending_title), title, content, saved_title, saved_content, saving, Arc::clone(&timer_title)); } /></label>
                    <div class="note-editor-toolbar">
                        <div class="note-editor-meta">
                            <span class="note-editor-hint">"Markdown supported · auto-saves as you type"</span>
                            <span class="note-save-state" class:dirty=move || is_dirty(title, content, saved_title, saved_content) class:saving=move || saving.get() aria-live="polite">{move || save_state_label(selected, title, content, saved_title, saved_content, saving)}</span>
                        </div>
                        <button class="btn subtle" type="button" on:click=move |_| preview.update(|value| *value = !*value)>{move || if preview.get() { "Edit" } else { "Preview" }}</button>
                    </div>
                    {move || if preview.get() {
                        let html = crate::markdown::render(&content.get());
                        view! { <article class="markdown-preview note-markdown" inner_html=html></article> }.into_any()
                    } else {
                        // Clone the plain state slots for this render's handler so the outer closure stays FnMut.
                        let pending = Arc::clone(&pending_body);
                        let timer = Arc::clone(&timer_body);
                        view! { <textarea placeholder="Write a note..." prop:value=move || content.get() on:input=move |ev| { let value = event_target_value(&ev); content.set(value.clone()); *lock(&pending) = Some(PendingEdit { target: selected.get(), title: title.get(), content: value, saved_title: saved_title.get(), saved_content: saved_content.get() }); schedule_autosave(m, selected, Arc::clone(&pending), title, content, saved_title, saved_content, saving, Arc::clone(&timer)); }></textarea> }.into_any()
                    }}
                    <footer class="row">
                        <button class="btn primary" type="button" on:click=move |_| { cancel_autosave(&timer_save); perform_save(m, selected, selected.get(), title, content, saved_title, saved_content, saving, true); }>"Save"</button>
                        {move || delete_button(m, selected, title, content)}
                    </footer>
                </section>
                <aside class="note-inspector" aria-label="Note details">
                    <span class="note-inspector-kicker">"NOTE INFO"</span>
                    <div class="note-inspector-title">{move || if title.get().trim().is_empty() { "Untitled draft".to_string() } else { title.get() }}</div>
                    <dl>{move || { let body = content.get(); let words = body.split_whitespace().count(); let characters = body.chars().count(); view! { <><div><dt>"Words"</dt><dd>{words.to_string()}</dd></div><div><dt>"Characters"</dt><dd>{characters.to_string()}</dd></div><div><dt>"Format"</dt><dd>"Markdown"</dd></div></> } }}</dl>
                    <p>"Notes stay in the active Taskitty workspace."</p>
                </aside>
            </div>
        </main>
    }
}

fn note_button(
    m: AppModel,
    selected: RwSignal<Option<i64>>,
    title: RwSignal<String>,
    content: RwSignal<String>,
    saved_title: RwSignal<String>,
    saved_content: RwSignal<String>,
    saving: RwSignal<bool>,
    timer_handle: Arc<Mutex<Option<i32>>>,
    pending: Arc<Mutex<Option<PendingEdit>>>,
    note: Note,
) -> impl IntoView {
    let id = note.id;
    let raw_title = note.title;
    let body = note.content.unwrap_or_default();
    let display = if raw_title.is_empty() {
        "Untitled note".to_string()
    } else {
        raw_title.clone()
    };
    let snippet = body
        .split_whitespace()
        .take(15)
        .collect::<Vec<_>>()
        .join(" ");
    view! { <button class="note-item" class:active=move || selected.get() == Some(id) on:click=move |_| {
        // Flush edits to the previously open note before switching so nothing is lost.
        flush_pending(m, selected, title, content, saved_title, saved_content, saving, &timer_handle);
        selected.set(Some(id));
        title.set(display.clone());
        content.set(body.clone());
        saved_title.set(raw_title.clone());
        saved_content.set(body.clone());
        *lock(&pending) = None;
    }><strong>{display.clone()}</strong><span>{if snippet.is_empty() { "Empty note".to_string() } else { snippet }}</span><small>"Workspace note"</small></button> }
}

fn delete_button(
    m: AppModel,
    selected: RwSignal<Option<i64>>,
    title: RwSignal<String>,
    content: RwSignal<String>,
) -> AnyView {
    let Some(id) = selected.get() else {
        return view! {}.into_any();
    };
    view! { <button class="btn danger" type="button" on:click=move |_| if confirm("Delete this note?") { leptos::task::spawn_local(async move { match crate::ipc::remove_note(id).await { Ok(()) => { selected.set(None); if !title.is_disposed() { title.set(String::new()); content.set(String::new()); } refresh(m).await; }, Err(e) => set_status(m, format!("could not delete note: {e}")) } }); }>"Delete"</button> }.into_any()
}
