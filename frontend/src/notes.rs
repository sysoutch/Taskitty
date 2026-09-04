//! Workspace notes backed by Taskitty's shared `note` table.

use leptos::prelude::*;
use taskitty_model::Note;
use crate::app::{confirm, event_target_value, set_status, AppModel};

async fn refresh(m: AppModel) {
    match crate::ipc::list_notes().await {
        Ok(items) => m.notes.set(items),
        Err(e) => set_status(m, format!("could not load notes: {e}")),
    }
}

pub fn NotesArea(m: AppModel) -> impl IntoView {
    let selected = m.selected_note;
    let title = RwSignal::new(String::new());
    let content = RwSignal::new(String::new());
    let preview = RwSignal::new(false);
    let filter = RwSignal::new(String::new());
    leptos::task::spawn_local(async move { refresh(m).await });
    Effect::new(move |_| { if let Some(id) = selected.get() { if let Some(note) = m.notes.get().into_iter().find(|note| note.id == id) { title.set(note.title); content.set(note.content.unwrap_or_default()); } } });
    view! {
        <main class="board notes-view">
            <header class="notes-head">
                <div><span class="notes-kicker">"WORKSPACE NOTEBOOK"</span><h2>"Notes"</h2><p>"Free-form workspace notes, stored in the compatible Taskitty database."</p></div>
                <button class="btn primary" type="button" on:click=move |_| { selected.set(None); title.set(String::new()); content.set(String::new()); }>"New note"</button>
            </header>
            <div class="notes-layout">
                <aside class="notes-list" aria-label="Workspace notes">
                    <div class="notes-list-head"><span>"NOTES"</span><strong>{move || m.notes.get().len().to_string()}</strong></div>
                    <input class="text note-filter" placeholder="Filter notes..." prop:value=move || filter.get() on:input=move |ev| filter.set(event_target_value(&ev)) />
                    <div class="note-list-items">{move || {
                        let query = filter.get().trim().to_ascii_lowercase();
                        let notes = m.notes.get().into_iter().filter(|note| query.is_empty() || note.title.to_ascii_lowercase().contains(&query) || note.content.as_deref().unwrap_or_default().to_ascii_lowercase().contains(&query)).collect::<Vec<_>>();
                        if notes.is_empty() { view! { <p class="note-list-empty">{if query.is_empty() { "No notes yet. Start a useful one." } else { "No notes match this filter." }}</p> }.into_any() } else { notes.into_iter().map(|note| note_button(selected, title, content, note).into_any()).collect::<Vec<_>>().into_any() }
                    }}</div>
                </aside>
                <section class="note-editor">
                    <label class="note-title-field"><span>"NOTE TITLE"</span><input class="text note-title" placeholder="Give this note a useful name…" prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev)) /></label>
                    <div class="note-editor-toolbar">
                        <span class="note-editor-hint">"Markdown supported · saved to this workspace"</span>
                        <button class="btn subtle" type="button" on:click=move |_| preview.update(|value| *value = !*value)>{move || if preview.get() { "Edit" } else { "Preview" }}</button>
                    </div>
                    {move || if preview.get() {
                        let html = crate::markdown::render(&content.get());
                        view! { <article class="markdown-preview note-markdown" inner_html=html></article> }.into_any()
                    } else {
                        view! { <textarea placeholder="Write a note..." prop:value=move || content.get() on:input=move |ev| content.set(event_target_value(&ev))></textarea> }.into_any()
                    }}
                    <footer class="row">
                        <button class="btn primary" type="button" on:click=move |_| save(m, selected, title, content)>"Save"</button>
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

fn note_button(selected: RwSignal<Option<i64>>, title: RwSignal<String>, content: RwSignal<String>, note: Note) -> impl IntoView {
    let id = note.id;
    let display = if note.title.is_empty() { "Untitled note".to_string() } else { note.title.clone() };
    let body = note.content.unwrap_or_default();
    let snippet = body.split_whitespace().take(15).collect::<Vec<_>>().join(" ");
    view! { <button class="note-item" class:active=move || selected.get() == Some(id) on:click=move |_| { selected.set(Some(id)); title.set(display.clone()); content.set(body.clone()); }><strong>{display.clone()}</strong><span>{if snippet.is_empty() { "Empty note".to_string() } else { snippet }}</span><small>"Workspace note"</small></button> }
}

fn save(m: AppModel, selected: RwSignal<Option<i64>>, title: RwSignal<String>, content: RwSignal<String>) {
    let note_title = title.get().trim().to_string();
    if note_title.is_empty() { set_status(m, "Note title cannot be empty"); return; }
    let note_content = content.get().trim().to_string();
    let note_content = (!note_content.is_empty()).then_some(note_content);
    let current = selected.get();
    leptos::task::spawn_local(async move {
        let result = match current {
            Some(id) => crate::ipc::save_note(id, note_title, note_content).await,
            None => crate::ipc::create_note(note_title, note_content).await.map(|_| ()),
        };
        match result { Ok(()) => { set_status(m, "Note saved"); refresh(m).await; }, Err(e) => set_status(m, format!("could not save note: {e}")) }
    });
}

fn delete_button(m: AppModel, selected: RwSignal<Option<i64>>, title: RwSignal<String>, content: RwSignal<String>) -> AnyView {
    let Some(id) = selected.get() else { return view! {}.into_any(); };
    view! { <button class="btn danger" type="button" on:click=move |_| if confirm("Delete this note?") { leptos::task::spawn_local(async move { match crate::ipc::remove_note(id).await { Ok(()) => { selected.set(None); title.set(String::new()); content.set(String::new()); refresh(m).await; }, Err(e) => set_status(m, format!("could not delete note: {e}")) } }); }>"Delete"</button> }.into_any()
}
