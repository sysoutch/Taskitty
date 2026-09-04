//! A task-independent, user-authored idea surface.
use leptos::prelude::*;
use lucide_leptos::{Plus, Trash2};

use crate::app::event_target_value;

#[derive(Clone)]
struct Note {
    id: u32,
    title: String,
    body: String,
}

pub fn MindMapArea(_: crate::app::AppModel) -> impl IntoView {
    let notes = RwSignal::new(vec![Note {
        id: 1,
        title: "Central idea".into(),
        body: "Start collecting thoughts here.".into(),
    }]);
    let next = RwSignal::new(2u32);
    let selected = RwSignal::new(Some(1u32));

    let add_note = move |_| {
        let id = next.get();
        next.set(id + 1);
        notes.update(|items| items.push(Note { id, title: "New thought".into(), body: String::new() }));
        selected.set(Some(id));
    };

    view! {
        <main class="mind-map-view">
            <header class="diagram-toolbar mind-map-head">
                <div><span class="eyebrow">"VISUAL THINKING SPACE"</span><h2>"Mind map"</h2><p class="muted">"Connect loose ideas, inspect their detail, and shape the next useful action."</p></div>
                <div class="diagram-actions"><span class="diagram-count">{move || format!("{} thoughts", notes.get().len())}</span><button class="btn primary" type="button" on:click=add_note><Plus size=16 />"Add thought"</button></div>
            </header>

            <div class="mind-workspace">
                <section class="mind-stage" aria-label="Mind map canvas">
                    <div class="mind-canvas-toolbar"><div><button class="icon-btn" type="button" title="Zoom out">"-"</button><span>"100%"</span><button class="icon-btn" type="button" title="Zoom in">"+"</button></div><span>"Drag-free focus canvas"</span></div>
                    <div class="mind-network">
                        <div class="mind-connector-lines" aria-hidden="true"><i></i><i></i><i></i><i></i></div>
                        <div class="mind-notes-root"><span>"FOCUS"</span><strong>"Ideas"</strong><small>{move || format!("{} connected", notes.get().len())}</small></div>
                        <div class="mind-node-grid">
                            {move || notes.get().into_iter().map(|note| {
                                let id = note.id;
                                let preview = if note.body.trim().is_empty() { "Add supporting detail in the inspector.".to_string() } else { note.body.clone() };
                                view! {
                                    <button class="mind-node-card" class:active=move || selected.get() == Some(id) type="button" on:click=move |_| selected.set(Some(id))>
                                        <span class="mind-node-index">{format!("{:02}", id)}</span>
                                        <strong>{note.title}</strong>
                                        <p>{preview}</p>
                                        <small>"THOUGHT"</small>
                                    </button>
                                }
                            }).collect_view()}
                            <button class="mind-node-card add" type="button" on:click=add_note><Plus size=18 /><strong>"Add another thought"</strong><p>"Grow this map with a connected idea."</p></button>
                        </div>
                    </div>
                </section>

                <aside class="mind-inspector">
                    <header><div><span class="eyebrow">"THOUGHT DETAILS"</span><h3>"Inspector"</h3></div><span class="mind-inspector-state">"Editing"</span></header>
                    {move || {
                        let all = notes.get();
                        selected.get().and_then(|id| all.into_iter().find(|note| note.id == id)).map(|note| {
                            let id = note.id;
                            let delete_id = id;
                            view! {
                                <div class="mind-inspector-form">
                                    <label><span>"Title"</span><input class="text" aria-label="Thought title" prop:value=note.title on:input=move |event| { let value = event_target_value(&event); notes.update(|items| if let Some(item) = items.iter_mut().find(|item| item.id == id) { item.title = value; }); } /></label>
                                    <label class="mind-body-field"><span>"Notes"</span><textarea aria-label="Thought details" prop:value=note.body on:input=move |event| { let value = event_target_value(&event); notes.update(|items| if let Some(item) = items.iter_mut().find(|item| item.id == id) { item.body = value; }); } /></label>
                                    <div class="mind-properties"><span>"Connection"</span><strong>"Ideas"</strong><small>"1 parent · focus map"</small></div>
                                    <button class="btn danger" type="button" on:click=move |_| { notes.update(|items| items.retain(|item| item.id != delete_id)); selected.set(notes.get().first().map(|item| item.id)); }><Trash2 size=15 />"Delete thought"</button>
                                </div>
                            }.into_any()
                        }).unwrap_or_else(|| view! { <div class="mind-inspector-empty"><strong>"Select a thought"</strong><p>"Choose a card on the canvas or add a new thought."</p></div> }.into_any())
                    }}
                </aside>
            </div>
        </main>
    }
}
