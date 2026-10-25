//! A task-independent, user-authored idea surface. Thoughts persist in the
//! workspace database (`mindmap_thought` table) via IPC (card 61), so they
//! survive reloads and restarts; demo content is seeded only when empty.
use leptos::prelude::*;
use lucide_leptos::{Plus, RotateCcw, Save, Trash2, ZoomIn, ZoomOut};
use wasm_bindgen_futures::spawn_local;

use crate::app::{confirm, event_target_value, set_status};
use taskitty_model::MindMapThought;

/// Demo content seeded into an empty map on first load (card 61).
const DEMO_TITLE: &str = "Central idea";
const DEMO_BODY: &str = "Start collecting thoughts here.";
const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 1.5;
const ZOOM_STEP: f64 = 0.1;

#[derive(Clone, Copy)]
struct NodeDrag { id: i64, pointer_x: f64, pointer_y: f64, node_x: f64, node_y: f64 }

fn next_zoom(current: f64, direction: f64) -> f64 {
    (current + direction * ZOOM_STEP).clamp(MIN_ZOOM, MAX_ZOOM)
}

pub fn MindMapArea(m: crate::app::AppModel) -> impl IntoView {
    let thoughts = RwSignal::new(Vec::<MindMapThought>::new());
    let selected = RwSignal::new(Option::<i64>::None);
    let (is_dirty, set_dirty) = signal(false);
    let zoom = RwSignal::new(1.0_f64);
    let drag = RwSignal::new(Option::<NodeDrag>::None);

    // Load persisted thoughts on mount; seed demo content only when empty.
    {
        let load_thoughts = thoughts;
        let load_selected = selected;
        spawn_local(async move {
            match crate::ipc::list_mindmap_thoughts().await {
                Ok(items) if !items.is_empty() => {
                    load_selected.set(items.first().map(|t| t.id));
                    load_thoughts.set(items);
                }
                Ok(_) => match crate::ipc::create_mindmap_thought(
                    DEMO_TITLE.into(),
                    Some(DEMO_BODY.into()),
                    342.0,
                    238.0,
                )
                .await
                {
                    Ok(id) => {
                        load_thoughts.set(vec![MindMapThought {
                            id,
                            title: DEMO_TITLE.into(),
                            body: Some(DEMO_BODY.into()),
                            parent_id: None,
                            x: 342.0,
                            y: 238.0,
                        }]);
                        load_selected.set(Some(id));
                    }
                    Err(e) => set_status(m, format!("could not load mind map: {e}")),
                },
                Err(e) => set_status(m, format!("could not load mind map: {e}")),
            }
        });
    }

    view! {
        <main class="mind-map-view">
            <header class="diagram-toolbar mind-map-head view-header vh-roomy">
                <div><span class="eyebrow">"VISUAL THINKING SPACE"</span><h2>"Mind map"</h2><p class="muted">"Connect loose ideas, inspect their detail, and shape the next useful action."</p></div>
                <div class="diagram-actions vh-tools"><span class="diagram-count vh-meta">{move || format!("{} thoughts", thoughts.get().len())}</span><button class="btn primary tb-btn" type="button" title="Add thought" aria-label="Add thought" on:click=move |_| add_thought(m.clone(), thoughts, selected, set_dirty)><Plus size=16 /><span class="tb-label">"Add thought"</span></button></div>
            </header>

            <div class="mind-workspace">
                <section class="mind-stage" aria-label="Mind map canvas">
                    <div class="mind-canvas-toolbar"><div><button class="icon-btn" type="button" aria-label="Zoom out" title="Zoom out" on:click=move |_| zoom.update(|value| *value = next_zoom(*value, -1.0))><ZoomOut size=15 /></button><span aria-live="polite">{move || format!("{}%", (zoom.get() * 100.0).round())}</span><button class="icon-btn" type="button" aria-label="Zoom in" title="Zoom in" on:click=move |_| zoom.update(|value| *value = next_zoom(*value, 1.0))><ZoomIn size=15 /></button><button class="icon-btn" type="button" aria-label="Reset canvas zoom" title="Reset canvas zoom" on:click=move |_| zoom.set(1.0)><RotateCcw size=14 /></button></div><span>"Canvas navigation · view only"</span></div>
                    <div class="mind-viewport">
                        <div class="mind-network" style=move || format!("transform: scale({});", zoom.get()) on:pointermove=move |event| if let Some(active) = drag.get() { let scale = zoom.get(); thoughts.update(|items| if let Some(item) = items.iter_mut().find(|item| item.id == active.id) { item.x = (active.node_x + (event.client_x() as f64 - active.pointer_x) / scale).max(12.0); item.y = (active.node_y + (event.client_y() as f64 - active.pointer_y) / scale).max(12.0); }); set_dirty.set(true) } on:pointerup=move |_| if let Some(active) = drag.get() { drag.set(None); selected.set(Some(active.id)); save_thought(m.clone(), thoughts, selected, set_dirty) } on:pointerleave=move |_| drag.set(None)>
                            <div class="mind-notes-root"><span>"FOCUS"</span><strong>"Ideas"</strong><small>{move || format!("{} connected", thoughts.get().len())}</small></div>
                            <div class="mind-node-grid">
                                {move || thoughts.get().into_iter().map(|t| {
                                    let id = t.id;
                                    let x = t.x;
                                    let y = t.y;
                                    let preview = match &t.body { Some(b) if !b.trim().is_empty() => b.clone(), _ => "Add supporting detail in the inspector.".to_string() };
                                    view! {
                                        <button class="mind-node-card" class:active=move || selected.get() == Some(id) type="button" style=format!("left:{x}px;top:{y}px") on:pointerdown=move |event| { event.stop_propagation(); selected.set(Some(id)); drag.set(Some(NodeDrag { id, pointer_x: event.client_x() as f64, pointer_y: event.client_y() as f64, node_x: x, node_y: y })); } on:click=move |_| selected.set(Some(id))>
                                            <span class="mind-node-index">{format!("{:02}", id)}</span>
                                            <strong>{t.title}</strong>
                                            <p>{preview}</p>
                                            <small>"THOUGHT"</small>
                                        </button>
                                    }
                                }).collect_view()}
                            </div>
                        </div>
                    </div>
                </section>

                <aside class="mind-inspector">
                    <header><div><span class="eyebrow">"THOUGHT DETAILS"</span><h3>"Inspector"</h3></div><span class=move || format!("mind-inspector-state{}", if is_dirty.get() { " dirty" } else { "" })>{move || if is_dirty.get() { "Unsaved changes".to_string() } else { "Saved".to_string() }}</span></header>
                    {move || {
                        let all = thoughts.get();
                        selected.get().and_then(|id| all.into_iter().find(|t| t.id == id)).map(|t| {
                            let id = t.id;
                            let title = t.title.clone();
                            let body = t.body.clone().unwrap_or_default();
                            view! {
                                <div class="mind-inspector-form">
                                    <label><span>"Title"</span><input class="text" aria-label="Thought title" prop:value=title on:input=move |event| { let value = event_target_value(&event); thoughts.update(|items| if let Some(item) = items.iter_mut().find(|item| item.id == id) { item.title = value; }); set_dirty.set(true); } /></label>
                                    <label class="mind-body-field"><span>"Notes"</span><textarea aria-label="Thought details" prop:value=body on:input=move |event| { let value = event_target_value(&event); thoughts.update(|items| if let Some(item) = items.iter_mut().find(|item| item.id == id) { item.body = Some(value); }); set_dirty.set(true); } /></label>
                                    <div class="mind-properties"><span>"Connection"</span><strong>"Ideas"</strong><small>"1 parent · focus map"</small></div>
                                    <div class="mind-inspector-actions">
                                        <button class="btn primary" type="button" on:click=move |_| save_thought(m.clone(), thoughts, selected, set_dirty)><Save size=15 />"Save thought"</button>
                                        <button class="btn danger" type="button" on:click=move |_| delete_thought(m.clone(), thoughts, selected, set_dirty)><Trash2 size=15 />"Delete thought"</button>
                                    </div>
                                </div>
                            }.into_any()
                        }).unwrap_or_else(|| view! { <div class="mind-inspector-empty"><strong>"Select a thought"</strong><p>"Choose a card on the canvas or add a new thought."</p></div> }.into_any())
                    }}
                </aside>
            </div>
        </main>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_is_bounded_and_steps_in_tenths() {
        assert_eq!(next_zoom(1.0, 1.0), 1.1);
        assert_eq!(next_zoom(MIN_ZOOM, -1.0), MIN_ZOOM);
        assert_eq!(next_zoom(MAX_ZOOM, 1.0), MAX_ZOOM);
    }
}

/// Persists a new "New thought" row in the workspace database and selects it (card 61).
fn add_thought(
    m: crate::app::AppModel,
    thoughts: RwSignal<Vec<MindMapThought>>,
    selected: RwSignal<Option<i64>>,
    set_dirty: WriteSignal<bool>,
) {
    spawn_local(async move {
        let index = thoughts.get().len() as f64;
        let x = 72.0 + (index % 3.0) * 270.0;
        let y = 110.0 + (index / 3.0).floor() * 190.0;
        match crate::ipc::create_mindmap_thought("New thought".into(), None, x, y).await {
            Ok(id) => {
                thoughts.update(|items| {
                    items.push(MindMapThought {
                        id,
                        title: "New thought".into(),
                        body: None,
                        parent_id: None,
                        x,
                        y,
                    })
                });
                selected.set(Some(id));
                set_dirty.set(false);
            }
            Err(e) => set_status(m, format!("could not add thought: {e}")),
        }
    });
}

/// Persists the edited title/body of the selected thought (card 61). An empty
/// body is stored as NULL, matching the note flow.
fn save_thought(
    m: crate::app::AppModel,
    thoughts: RwSignal<Vec<MindMapThought>>,
    selected: RwSignal<Option<i64>>,
    set_dirty: WriteSignal<bool>,
) {
    let Some(t) = selected
        .get()
        .and_then(|id| thoughts.with(|v| v.iter().find(|x| x.id == id).cloned()))
    else {
        return;
    };
    spawn_local(async move {
        match crate::ipc::save_mindmap_thought(
            t.id,
            t.title.clone(),
            t.body.filter(|b| !b.is_empty()),
            t.parent_id,
            t.x,
            t.y,
        )
        .await
        {
            Ok(()) => {
                set_dirty.set(false);
                set_status(m, "Thought saved");
            }
            Err(e) => set_status(m, format!("could not save thought: {e}")),
        }
    });
}

/// Deletes the selected thought after confirmation (card 61).
fn delete_thought(
    m: crate::app::AppModel,
    thoughts: RwSignal<Vec<MindMapThought>>,
    selected: RwSignal<Option<i64>>,
    set_dirty: WriteSignal<bool>,
) {
    let Some(id) = selected.get() else { return };
    if !confirm("Delete this thought?") {
        return;
    }
    spawn_local(async move {
        match crate::ipc::remove_mindmap_thought(id).await {
            Ok(()) => {
                thoughts.update(|items| items.retain(|item| item.id != id));
                selected.set(thoughts.get().first().map(|item| item.id));
                set_dirty.set(false);
                set_status(m, "Thought deleted");
            }
            Err(e) => set_status(m, format!("could not delete thought: {e}")),
        }
    });
}
