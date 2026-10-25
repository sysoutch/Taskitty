//! A task-independent, user-authored mind map. Thoughts persist in the
//! workspace database (`mindmap_thought` table) via IPC (card 61); their
//! `parent_id` forms the tree drawn here: a central topic, coloured branches
//! and curved links. Structure helpers live in [`tree`].
//!
//! Interaction model: Tab adds a child, Enter a sibling, F2/double-click
//! renames inline, Delete removes (children move up to the parent), Space
//! folds a branch, arrows walk the tree. Dragging a node moves its whole
//! subtree; dropping it onto another node re-parents it. The canvas pans by
//! dragging the background (or Shift+wheel) and the wheel zooms around the
//! pointer.
//! Collapsed branches are a per-workspace view preference in localStorage.
mod tree;

use std::collections::HashSet;

use leptos::prelude::*;
use lucide_leptos::{Copy, Lightbulb, ListTree, Maximize, Minus, Network, Plus, Search, StickyNote, Trash2, X, ZoomIn, ZoomOut};
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::spawn_local;

use crate::app::{confirm, event_target_value, set_status, AppModel};
use taskitty_model::MindMapThought;

/// Demo content seeded into an empty map on first load (card 61).
const DEMO_TITLE: &str = "Central idea";
const DEMO_BODY: &str = "Start collecting thoughts here.";
const NEW_TITLE: &str = "New idea";
const MIN_ZOOM: f64 = 0.3;
const MAX_ZOOM: f64 = 2.0;
const ZOOM_STEP: f64 = 0.1;
/// Pointer travel (px) before a press on a node becomes a drag.
const DRAG_THRESHOLD: f64 = 4.0;

fn next_zoom(current: f64, direction: f64) -> f64 {
    ((current + direction * ZOOM_STEP) * 10.0).round() / 10.0
}

fn clamp_zoom(zoom: f64) -> f64 {
    zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

#[derive(Clone)]
enum Drag {
    Pan { pointer_x: f64, pointer_y: f64, pan_x: f64, pan_y: f64 },
    /// `origins` are the start centres of the dragged node and its subtree.
    Node { id: i64, pointer_x: f64, pointer_y: f64, origins: Vec<(i64, f64, f64)>, moved: bool },
}

/// All canvas state; every field is a cheap `Copy` handle.
#[derive(Clone, Copy)]
struct Canvas {
    m: AppModel,
    thoughts: RwSignal<Vec<MindMapThought>>,
    selected: RwSignal<Option<i64>>,
    editing: RwSignal<Option<i64>>,
    collapsed: RwSignal<HashSet<i64>>,
    zoom: RwSignal<f64>,
    pan: RwSignal<(f64, f64)>,
    drag: StoredValue<Option<Drag>>,
    drop_target: RwSignal<Option<i64>>,
    query: RwSignal<String>,
    /// In-flight saves; the inspector shows "Saving…" while non-zero.
    saving: RwSignal<u32>,
    /// Fallback when no backend answers: a sample map edited in memory only.
    local: StoredValue<bool>,
}

impl Canvas {
    fn get(&self, id: i64) -> Option<MindMapThought> {
        self.thoughts.with_untracked(|v| v.iter().find(|t| t.id == id).cloned())
    }

    fn update(&self, id: i64, f: impl FnOnce(&mut MindMapThought)) {
        self.thoughts.update(|v| {
            if let Some(t) = v.iter_mut().find(|t| t.id == id) {
                f(t);
            }
        });
    }
}

fn viewport() -> Option<web_sys::HtmlElement> {
    web_sys::window()?
        .document()?
        .query_selector(".mind-viewport")
        .ok()
        .flatten()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()
}

fn focus_viewport() {
    if let Some(el) = viewport() {
        let _ = el.focus();
    }
}

/// World (map) coordinates under a client point.
fn world_point(c: Canvas, client_x: f64, client_y: f64) -> (f64, f64) {
    let (left, top) = viewport().map(|v| { let r = v.get_bounding_client_rect(); (r.left(), r.top()) }).unwrap_or((0.0, 0.0));
    let (px, py) = c.pan.get_untracked();
    let z = c.zoom.get_untracked();
    ((client_x - left - px) / z, (client_y - top - py) / z)
}

/// New pan offset that keeps the map point under `point` (viewport-local
/// pixels) fixed while the zoom changes from `zoom` to `next`.
fn pan_for_zoom(pan: (f64, f64), zoom: f64, next: f64, point: (f64, f64)) -> (f64, f64) {
    let world = ((point.0 - pan.0) / zoom, (point.1 - pan.1) / zoom);
    (point.0 - world.0 * next, point.1 - world.1 * next)
}

fn set_zoom_at(c: Canvas, zoom: f64, client_x: f64, client_y: f64) {
    let next = clamp_zoom(zoom);
    let (left, top) = viewport().map(|v| { let r = v.get_bounding_client_rect(); (r.left(), r.top()) }).unwrap_or((0.0, 0.0));
    c.pan.set(pan_for_zoom(c.pan.get_untracked(), c.zoom.get_untracked(), next, (client_x - left, client_y - top)));
    c.zoom.set(next);
}

fn zoom_centered(c: Canvas, zoom: f64) {
    if let Some(v) = viewport() {
        let r = v.get_bounding_client_rect();
        set_zoom_at(c, zoom, r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
    }
}

/// Fits every visible thought into the viewport (never zooming past 120%).
fn fit_view(c: Canvas) {
    let Some(v) = viewport() else { return };
    let (vw, vh) = (f64::from(v.client_width()), f64::from(v.client_height()));
    let visible = c.thoughts.with_untracked(|items| {
        let shown = tree::visible_ids(items, &c.collapsed.get_untracked());
        items.iter().filter(|t| shown.contains(&t.id)).map(|t| (t.x, t.y)).collect::<Vec<_>>()
    });
    if visible.is_empty() || vw <= 0.0 || vh <= 0.0 {
        return;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (x, y) in visible {
        x0 = x0.min(x - 120.0);
        x1 = x1.max(x + 120.0);
        y0 = y0.min(y - 40.0);
        y1 = y1.max(y + 40.0);
    }
    let zoom = clamp_zoom(((vw - 80.0) / (x1 - x0)).min((vh - 80.0) / (y1 - y0)).min(1.2));
    c.zoom.set(zoom);
    c.pan.set((vw / 2.0 - (x0 + x1) / 2.0 * zoom, vh / 2.0 - (y0 + y1) / 2.0 * zoom));
}

/// Pans so `id` sits in the middle of the viewport.
fn center_on(c: Canvas, id: i64) {
    let (Some(v), Some(t)) = (viewport(), c.get(id)) else { return };
    let z = c.zoom.get_untracked();
    c.pan.set((f64::from(v.client_width()) / 2.0 - t.x * z, f64::from(v.client_height()) / 2.0 - t.y * z));
}

/// Runs `f` on the next macrotask (after Leptos has mounted the current change).
fn later(f: impl FnOnce() + 'static) {
    if let Some(window) = web_sys::window() {
        let cb = Closure::once_into_js(f);
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 0);
    }
}

/// Persists the given thoughts (full rows) and tracks them as in-flight saves.
fn persist(c: Canvas, ids: Vec<i64>) {
    if c.local.get_value() {
        return;
    }
    for id in ids {
        let Some(t) = c.get(id) else { continue };
        c.saving.update(|n| *n += 1);
        spawn_local(async move {
            let result = crate::ipc::save_mindmap_thought(t.id, t.title.clone(), t.body.filter(|b| !b.is_empty()), t.parent_id, t.x, t.y).await;
            c.saving.update(|n| *n = n.saturating_sub(1));
            if let Err(e) = result {
                set_status(c.m, format!("could not save thought: {e}"));
            }
        });
    }
}

/// Adds a thought under `parent` (a new top-level topic for `None`), places it
/// beside its siblings on the parent's side, selects it and opens the inline
/// editor.
fn add_thought(c: Canvas, parent: Option<i64>) {
    let items = c.thoughts.get_untracked();
    let (x, y) = match parent.and_then(|p| items.iter().find(|t| t.id == p).cloned()) {
        Some(p) => {
            let kids = tree::children_of(&items, Some(p.id));
            let side = if tree::depth_of(&items, p.id) == 0 {
                // A root grows on whichever side currently has fewer branches.
                let right = kids.iter().filter(|k| items.iter().any(|t| t.id == **k && t.x >= p.x)).count();
                if right <= kids.len() - right { 1.0 } else { -1.0 }
            } else if tree::on_right_side(&items, p.id) { 1.0 } else { -1.0 };
            let same_side: Vec<f64> = kids.iter().filter_map(|k| items.iter().find(|t| t.id == *k)).filter(|t| (t.x - p.x) * side > 0.0).map(|t| t.y).collect();
            let y = same_side.iter().copied().fold(None, |acc: Option<f64>, y| Some(acc.map_or(y, |a| a.max(y)))).map_or(p.y, |y| y + tree::ROW_GAP);
            (p.x + side * tree::LEVEL_GAP, y)
        }
        None => viewport().map(|v| { let r = v.get_bounding_client_rect(); world_point(c, r.left() + r.width() / 2.0, r.top() + r.height() / 2.0) }).unwrap_or((400.0, 300.0)),
    };
    spawn_local(async move {
        let id = if c.local.get_value() {
            c.thoughts.with_untracked(|v| v.iter().map(|t| t.id).max().unwrap_or(0) + 1)
        } else {
            match crate::ipc::create_mindmap_thought(NEW_TITLE.into(), None, x, y).await {
                Ok(id) => id,
                Err(e) => return set_status(c.m, format!("could not add thought: {e}")),
            }
        };
        if parent.is_some() && !c.local.get_value() {
            if let Err(e) = crate::ipc::save_mindmap_thought(id, NEW_TITLE.into(), None, parent, x, y).await {
                set_status(c.m, format!("could not attach thought: {e}"));
            }
        }
        c.thoughts.update(|v| v.push(MindMapThought { id, title: NEW_TITLE.into(), body: None, parent_id: parent, x, y }));
        if let Some(p) = parent {
            c.collapsed.update(|set| { set.remove(&p); });
        }
        c.selected.set(Some(id));
        c.editing.set(Some(id));
    });
}

/// Adds a sibling of the selected thought (a child when a root is selected).
fn add_sibling(c: Canvas) {
    let Some(sel) = c.selected.get_untracked() else { return add_thought(c, None) };
    let parent = c.thoughts.with_untracked(|v| tree::parent_of(v, sel));
    add_thought(c, parent.or(Some(sel)));
}

/// Deletes a thought; its children move up to its parent (or become topics).
fn delete_thought(c: Canvas, id: i64) {
    let Some(t) = c.get(id) else { return };
    let (kids, parent) = c.thoughts.with_untracked(|v| (tree::children_of(v, Some(id)), tree::parent_of(v, id)));
    let has_notes = t.body.as_deref().is_some_and(|b| !b.trim().is_empty());
    if (!kids.is_empty() || has_notes) && !confirm(&format!("Delete \u{201c}{}\u{201d}? Its {} sub-idea(s) move up a level.", t.title, kids.len())) {
        return;
    }
    for kid in &kids {
        c.update(*kid, |k| k.parent_id = parent);
    }
    persist(c, kids);
    spawn_local(async move {
        let removed = if c.local.get_value() { Ok(()) } else { crate::ipc::remove_mindmap_thought(id).await };
        match removed {
            Ok(()) => {
                c.thoughts.update(|v| v.retain(|t| t.id != id));
                c.selected.set(parent.or_else(|| c.thoughts.with_untracked(|v| v.first().map(|t| t.id))));
                set_status(c.m, "Thought deleted");
                focus_viewport();
            }
            Err(e) => set_status(c.m, format!("could not delete thought: {e}")),
        }
    });
}

/// Moves `id` under `parent`; refuses to create a cycle.
fn reparent(c: Canvas, id: i64, parent: Option<i64>) {
    if let Some(p) = parent {
        if c.thoughts.with_untracked(|v| tree::subtree(v, id).contains(&p)) {
            return set_status(c.m, "A thought cannot move under its own branch");
        }
        c.collapsed.update(|set| { set.remove(&p); });
    }
    c.update(id, |t| t.parent_id = parent);
    persist(c, vec![id]);
}

/// Re-arranges the map as a balanced left/right tree and saves the positions.
fn tidy(c: Canvas) {
    let positions = c.thoughts.with_untracked(|v| tree::tidy_layout(v));
    let mut changed = Vec::new();
    c.thoughts.update(|v| {
        for t in v.iter_mut() {
            if let Some(&(x, y)) = positions.get(&t.id) {
                if (t.x - x).abs() > 0.5 || (t.y - y).abs() > 0.5 {
                    t.x = x;
                    t.y = y;
                    changed.push(t.id);
                }
            }
        }
    });
    persist(c, changed);
    later(move || fit_view(c));
}

fn export_outline(c: Canvas) {
    let md = c.thoughts.with_untracked(|v| tree::outline_markdown(v));
    spawn_local(async move {
        match crate::ipc::copy_to_clipboard(&md).await {
            Ok(()) => set_status(c.m, "Mind map outline copied as Markdown"),
            Err(e) => set_status(c.m, e),
        }
    });
}

fn toggle_fold(c: Canvas, id: i64) {
    if c.thoughts.with_untracked(|v| tree::children_of(v, Some(id)).is_empty()) {
        return;
    }
    c.collapsed.update(|set| if !set.remove(&id) { set.insert(id); });
}

/// Ids matching the search box (title or notes, case-insensitive).
fn matches(items: &[MindMapThought], query: &str) -> Vec<i64> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    items
        .iter()
        .filter(|t| t.title.to_lowercase().contains(&q) || t.body.as_deref().is_some_and(|b| b.to_lowercase().contains(&q)))
        .map(|t| t.id)
        .collect()
}

/// Selects the next search match, unfolding its branch and centring it.
fn next_match(c: Canvas) {
    let (found, ancestors) = c.thoughts.with_untracked(|v| {
        let hits = matches(v, &c.query.get_untracked());
        let current = c.selected.get_untracked();
        let next = current.and_then(|s| hits.iter().position(|h| *h == s)).map_or(hits.first().copied(), |i| hits.get((i + 1) % hits.len()).copied());
        (next, next.map(|n| tree::ancestors(v, n)).unwrap_or_default())
    });
    if let Some(id) = found {
        c.collapsed.update(|set| ancestors.iter().for_each(|a| { set.remove(a); }));
        c.selected.set(Some(id));
        later(move || center_on(c, id));
    }
}

/// Arrow-key navigation: Up/Down walk visible siblings; Right/Left go outward
/// (to the first child) or inward (to the parent) depending on the side.
fn navigate(c: Canvas, key: &str) {
    let Some(sel) = c.selected.get_untracked() else { return };
    let collapsed = c.collapsed.get_untracked();
    let target = c.thoughts.with_untracked(|v| {
        let parent = tree::parent_of(v, sel);
        let right = tree::on_right_side(v, sel);
        let x_of = |id: i64| v.iter().find(|t| t.id == id).map_or(0.0, |t| t.x);
        let first_child = |side: Option<bool>| -> Option<i64> {
            if collapsed.contains(&sel) {
                return None;
            }
            tree::children_of(v, Some(sel)).into_iter().find(|k| side.is_none_or(|r| (x_of(*k) >= x_of(sel)) == r))
        };
        match key {
            "ArrowUp" | "ArrowDown" => {
                let sibs: Vec<i64> = tree::children_of(v, parent).into_iter().filter(|s| parent.is_none() || tree::on_right_side(v, *s) == right).collect();
                let i = sibs.iter().position(|s| *s == sel)?;
                let j = if key == "ArrowUp" { i.checked_sub(1)? } else { i + 1 };
                sibs.get(j).copied()
            }
            "ArrowRight" if parent.is_none() => first_child(Some(true)),
            "ArrowLeft" if parent.is_none() => first_child(Some(false)),
            "ArrowRight" => if right { first_child(None) } else { parent },
            "ArrowLeft" => if right { parent } else { first_child(None) },
            _ => None,
        }
    });
    if let Some(id) = target {
        c.selected.set(Some(id));
    }
}

fn collapsed_key(m: AppModel) -> String {
    format!("taskitty.mindmap.collapsed.{}", m.active_workspace_name.get_untracked())
}

fn load_collapsed(m: AppModel) -> HashSet<i64> {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(&collapsed_key(m)).ok().flatten())
        .and_then(|raw| serde_json::from_str::<Vec<i64>>(&raw).ok())
        .unwrap_or_default()
        .into_iter()
        .collect()
}

fn save_collapsed(m: AppModel, set: &HashSet<i64>) {
    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let ids: Vec<i64> = set.iter().copied().collect();
        let _ = storage.set_item(&collapsed_key(m), &serde_json::to_string(&ids).unwrap_or_default());
    }
}

pub fn MindMapArea(m: AppModel) -> impl IntoView {
    let c = Canvas {
        m,
        thoughts: RwSignal::new(Vec::new()),
        selected: RwSignal::new(None),
        editing: RwSignal::new(None),
        collapsed: RwSignal::new(load_collapsed(m)),
        zoom: RwSignal::new(1.0),
        pan: RwSignal::new((0.0, 0.0)),
        drag: StoredValue::new(None),
        drop_target: RwSignal::new(None),
        query: RwSignal::new(String::new()),
        saving: RwSignal::new(0),
        local: StoredValue::new(false),
    };
    Effect::new(move |_| save_collapsed(m, &c.collapsed.get()));

    // Load persisted thoughts on mount; seed demo content only when empty.
    spawn_local(async move {
        match crate::ipc::list_mindmap_thoughts().await {
            Ok(items) if !items.is_empty() => {
                let root = items.iter().find(|t| t.parent_id.is_none()).or(items.first()).map(|t| t.id);
                c.thoughts.set(items);
                c.selected.set(root);
            }
            Ok(_) => match crate::ipc::create_mindmap_thought(DEMO_TITLE.into(), Some(DEMO_BODY.into()), 400.0, 300.0).await {
                Ok(id) => {
                    c.thoughts.set(vec![MindMapThought { id, title: DEMO_TITLE.into(), body: Some(DEMO_BODY.into()), parent_id: None, x: 400.0, y: 300.0 }]);
                    c.selected.set(Some(id));
                }
                Err(e) => set_status(m, format!("could not load mind map: {e}")),
            },
            // No backend reachable (e.g. an old browser-preview server): show an
            // in-memory sample and keep edits local instead of failing every save.
            Err(_) if !crate::backend::is_tauri() => {
                c.local.set_value(true);
                c.thoughts.set(sample_map());
                c.selected.set(Some(1));
                set_status(m, "Mind map preview: a sample map — changes are not saved");
            }
            Err(e) => set_status(m, format!("could not load mind map: {e}")),
        }
        later(move || { fit_view(c); focus_viewport(); });
    });

    let visible_ids = Memo::new(move |_| {
        c.thoughts.with(|v| {
            let shown = tree::visible_ids(v, &c.collapsed.get());
            v.iter().filter(|t| shown.contains(&t.id)).map(|t| t.id).collect::<Vec<_>>()
        })
    });
    let hits = Memo::new(move |_| c.thoughts.with(|v| matches(v, &c.query.get())));

    view! {
        <main class="mind-map-view">
            <header class="diagram-toolbar mind-map-head view-header vh-roomy">
                <div><span class="eyebrow">"VISUAL THINKING SPACE"</span><h2>"Mind map"</h2><p class="muted">"Branch out from a central idea, fold what you are not working on, and export the outline."</p></div>
                <div class="diagram-actions vh-tools" role="toolbar" aria-label="Mind map tools">
                    <span class="diagram-count vh-meta">{move || format!("{} ideas", c.thoughts.with(Vec::len))}</span>
                    <button class="btn quiet tb-btn tb-ovf" type="button" title="Arrange the map as a balanced tree" aria-label="Tidy layout" on:click=move |_| tidy(c)><Network size=15 /><span class="tb-label">"Tidy layout"</span></button>
                    <button class="btn quiet tb-btn tb-ovf" type="button" title="Copy the map as a Markdown outline" aria-label="Copy outline" on:click=move |_| export_outline(c)><Copy size=15 /><span class="tb-label">"Copy outline"</span></button>
                    <button class="btn primary tb-btn" type="button" title="Add an idea under the selected one (Tab)" aria-label="Add idea" on:click=move |_| add_thought(c, c.selected.get_untracked())><Plus size=16 /><span class="tb-label">"Add idea"</span></button>
                    {crate::header_tools::more_menu(view! {
                        {crate::header_tools::menu_item(view! { <Network size=16 /> }.into_any(), "Tidy layout", "Arrange the map as a balanced tree", "tb-ovf-item", None, move |_| tidy(c))}
                        {crate::header_tools::menu_item(view! { <Copy size=16 /> }.into_any(), "Copy outline", "Copy the map as a Markdown outline", "tb-ovf-item", None, move |_| export_outline(c))}
                        {crate::header_tools::menu_item(view! { <Lightbulb size=16 /> }.into_any(), "New topic", "Start a separate top-level idea", "", None, move |_| add_thought(c, None))}
                    }.into_any(), true)}
                </div>
            </header>

            <div class="mind-workspace">
                <section class="mind-stage" aria-label="Mind map canvas">
                    <div class="mind-canvas-bar">
                        <label class="mind-search"><Search size=14 /><input type="search" placeholder="Find an idea…" aria-label="Find an idea" prop:value=move || c.query.get()
                            on:input=move |ev| c.query.set(event_target_value(&ev))
                            on:keydown=move |ev: web_sys::KeyboardEvent| { ev.stop_propagation(); match ev.key().as_str() { "Enter" => { ev.prevent_default(); next_match(c); } "Escape" => { c.query.set(String::new()); focus_viewport(); } _ => {} } } />
                            {move || (!c.query.get().trim().is_empty()).then(|| view! { <span class="mind-search-count">{move || hits.get().len()}</span> })}
                        </label>
                        <div class="mind-zoom">
                            <button class="icon-btn" type="button" aria-label="Zoom out" title="Zoom out" on:click=move |_| zoom_centered(c, next_zoom(c.zoom.get_untracked(), -1.0))><ZoomOut size=15 /></button>
                            <button class="mind-zoom-value" type="button" title="Reset to 100%" on:click=move |_| zoom_centered(c, 1.0)>{move || format!("{}%", (c.zoom.get() * 100.0).round())}</button>
                            <button class="icon-btn" type="button" aria-label="Zoom in" title="Zoom in" on:click=move |_| zoom_centered(c, next_zoom(c.zoom.get_untracked(), 1.0))><ZoomIn size=15 /></button>
                            <button class="icon-btn" type="button" aria-label="Fit to view" title="Fit to view" on:click=move |_| fit_view(c)><Maximize size=14 /></button>
                        </div>
                    </div>
                    <div class="mind-viewport" tabindex="0" aria-label="Mind map — Tab adds a child, Enter a sibling, F2 renames, Delete removes, Space folds"
                        on:pointerdown=move |ev| on_canvas_pointerdown(c, ev)
                        on:pointermove=move |ev| on_pointermove(c, ev)
                        on:pointerup=move |ev| on_pointerup(c, ev)
                        on:pointercancel=move |_| { c.drag.set_value(None); c.drop_target.set(None); }
                        on:wheel=move |ev: web_sys::WheelEvent| on_wheel(c, ev)
                        on:keydown=move |ev| on_keydown(c, ev)>
                        <div class="mind-surface" style=move || { let (x, y) = c.pan.get(); format!("transform: translate({x}px, {y}px) scale({})", c.zoom.get()) }>
                            <svg class="mind-links" width="1" height="1" aria-hidden="true">
                                {move || links(c, &visible_ids.get())}
                            </svg>
                            <For each=move || visible_ids.get() key=|id: &i64| *id children=move |id| node_view(c, id, hits) />
                        </div>
                    </div>
                </section>
                {inspector(c)}
            </div>
        </main>
    }
}

/// In-memory sample for the browser preview, where no database is available.
fn sample_map() -> Vec<MindMapThought> {
    let rows: [(i64, &str, Option<i64>, f64, f64); 11] = [
        (1, "Product launch", None, 0.0, 0.0),
        (2, "Goals", Some(1), 230.0, -110.0),
        (3, "Reach early adopters", Some(2), 460.0, -140.0),
        (4, "100 beta sign-ups", Some(2), 460.0, -82.0),
        (5, "Marketing", Some(1), 230.0, 90.0),
        (6, "Launch blog post", Some(5), 460.0, 62.0),
        (7, "Community demo", Some(5), 460.0, 120.0),
        (8, "Timeline", Some(1), -230.0, -60.0),
        (9, "Beta in March", Some(8), -460.0, -89.0),
        (10, "Release in May", Some(8), -460.0, -31.0),
        (11, "Risks", Some(1), -230.0, 70.0),
    ];
    rows.into_iter()
        .map(|(id, title, parent_id, x, y)| MindMapThought { id, title: title.into(), body: None, parent_id, x, y })
        .collect()
}

/// Curved branch links from each visible parent to its visible children.
fn links(c: Canvas, visible: &[i64]) -> AnyView {
    c.thoughts.with(|v| {
        let shown: HashSet<i64> = visible.iter().copied().collect();
        v.iter()
            .filter(|t| shown.contains(&t.id))
            .filter_map(|t| {
                let p = tree::parent_of(v, t.id).and_then(|p| v.iter().find(|x| x.id == p))?;
                let depth = tree::depth_of(v, t.id);
                let color = tree::branch_color(v, t.id).unwrap_or("var(--accent)");
                let width = match depth { 1 => 4.0, 2 => 2.6, _ => 1.8 };
                let mx = (p.x + t.x) / 2.0;
                let d = format!("M{:.1},{:.1} C{mx:.1},{:.1} {mx:.1},{:.1} {:.1},{:.1}", p.x, p.y, p.y, t.y, t.x, t.y);
                Some(view! { <path d=d stroke=color stroke-width=width fill="none" stroke-linecap="round" /> })
            })
            .collect::<Vec<_>>()
            .into_any()
    })
}

fn node_view(c: Canvas, id: i64, hits: Memo<Vec<i64>>) -> impl IntoView {
    let data = Memo::new(move |_| c.thoughts.with(|v| v.iter().find(|t| t.id == id).cloned()));
    // (depth, branch colour, child count, hidden descendant count, right side)
    let info = Memo::new(move |_| {
        c.thoughts.with(|v| {
            let kids = tree::children_of(v, Some(id)).len();
            (tree::depth_of(v, id), tree::branch_color(v, id), kids, tree::subtree(v, id).len() - 1, tree::on_right_side(v, id))
        })
    });
    view! {
        <div class="mind-node" data-id=id
            class:root=move || info.get().0 == 0
            class:branch=move || info.get().0 == 1
            class:leaf-side-left=move || !info.get().4
            class:selected=move || c.selected.get() == Some(id)
            class:drop-target=move || c.drop_target.get() == Some(id)
            class:match=move || hits.with(|h| h.contains(&id))
            class:dim=move || !c.query.get().trim().is_empty() && !hits.with(|h| h.contains(&id))
            style=move || {
                let (x, y) = data.get().map_or((0.0, 0.0), |t| (t.x, t.y));
                let color = info.get().1.map_or(String::new(), |col| format!("--branch:{col};"));
                format!("left:{x}px;top:{y}px;{color}")
            }
            on:pointerdown=move |ev| on_node_pointerdown(c, id, ev)
            on:dblclick=move |ev| { ev.stop_propagation(); c.selected.set(Some(id)); c.editing.set(Some(id)); }>
            {move || if c.editing.get() == Some(id) {
                inline_editor(c, id).into_any()
            } else {
                view! { <span class="mind-node-title">{move || data.get().map(|t| t.title).unwrap_or_default()}</span> }.into_any()
            }}
            {move || data.get().is_some_and(|t| t.body.as_deref().is_some_and(|b| !b.trim().is_empty())).then(|| view! { <span class="mind-node-note" title="Has notes"><StickyNote size=12 /></span> })}
            {move || {
                let (_, _, kids, hidden, _) = info.get();
                (kids > 0).then(|| {
                    let folded = c.collapsed.with(|s| s.contains(&id));
                    view! {
                        <button class="mind-fold" class:folded=folded type="button" title=if folded { "Expand branch (Space)" } else { "Collapse branch (Space)" }
                            on:pointerdown=move |ev| ev.stop_propagation()
                            on:click=move |ev| { ev.stop_propagation(); toggle_fold(c, id); }>
                            {if folded { view! { <span>{format!("+{hidden}")}</span> }.into_any() } else { view! { <Minus size=11 /> }.into_any() }}
                        </button>
                    }
                })
            }}
        </div>
    }
}

/// Inline title editor: Enter/blur commits, Escape cancels, Tab commits and
/// adds a child.
fn inline_editor(c: Canvas, id: i64) -> impl IntoView {
    let original = StoredValue::new(c.get(id).map(|t| t.title).unwrap_or_default());
    let draft = RwSignal::new(original.get_value());
    let done = StoredValue::new(false);
    let commit = move |cancel: bool| {
        if done.get_value() {
            return;
        }
        done.set_value(true);
        let title = draft.get_untracked().trim().to_string();
        if !cancel && !title.is_empty() && title != original.get_value() {
            c.update(id, |t| t.title = title);
            persist(c, vec![id]);
        }
        c.editing.set(None);
    };
    later(move || {
        if let Some(input) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.query_selector(".mind-node-input").ok().flatten())
            .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok())
        {
            let _ = input.focus();
            input.select();
        }
    });
    view! {
        <input class="mind-node-input" aria-label="Idea title" prop:value=move || draft.get()
            on:pointerdown=move |ev| ev.stop_propagation()
            on:input=move |ev| draft.set(event_target_value(&ev))
            on:keydown=move |ev: web_sys::KeyboardEvent| {
                ev.stop_propagation();
                match ev.key().as_str() {
                    "Enter" => { ev.prevent_default(); commit(false); focus_viewport(); }
                    "Escape" => { ev.prevent_default(); commit(true); focus_viewport(); }
                    "Tab" => { ev.prevent_default(); commit(false); add_thought(c, Some(id)); }
                    _ => {}
                }
            }
            on:blur=move |_| commit(false) />
    }
}

fn on_canvas_pointerdown(c: Canvas, ev: web_sys::PointerEvent) {
    if ev.button() != 0 {
        return;
    }
    let (px, py) = c.pan.get_untracked();
    c.drag.set_value(Some(Drag::Pan { pointer_x: f64::from(ev.client_x()), pointer_y: f64::from(ev.client_y()), pan_x: px, pan_y: py }));
    if let Some(v) = viewport() {
        let _ = v.set_pointer_capture(ev.pointer_id());
        let _ = v.focus();
    }
}

fn on_node_pointerdown(c: Canvas, id: i64, ev: web_sys::PointerEvent) {
    if ev.button() != 0 || c.editing.get_untracked() == Some(id) {
        return;
    }
    ev.stop_propagation();
    c.selected.set(Some(id));
    let origins = c.thoughts.with_untracked(|v| {
        tree::subtree(v, id).into_iter().filter_map(|n| v.iter().find(|t| t.id == n).map(|t| (n, t.x, t.y))).collect()
    });
    c.drag.set_value(Some(Drag::Node { id, pointer_x: f64::from(ev.client_x()), pointer_y: f64::from(ev.client_y()), origins, moved: false }));
    if let Some(v) = viewport() {
        let _ = v.set_pointer_capture(ev.pointer_id());
        let _ = v.focus();
    }
}

fn on_pointermove(c: Canvas, ev: web_sys::PointerEvent) {
    let Some(drag) = c.drag.get_value() else { return };
    let (cx, cy) = (f64::from(ev.client_x()), f64::from(ev.client_y()));
    match drag {
        Drag::Pan { pointer_x, pointer_y, pan_x, pan_y } => c.pan.set((pan_x + cx - pointer_x, pan_y + cy - pointer_y)),
        Drag::Node { id, pointer_x, pointer_y, origins, moved } => {
            if !moved && (cx - pointer_x).hypot(cy - pointer_y) < DRAG_THRESHOLD {
                return;
            }
            let z = c.zoom.get_untracked();
            let (dx, dy) = ((cx - pointer_x) / z, (cy - pointer_y) / z);
            c.thoughts.update(|v| {
                for (n, x, y) in &origins {
                    if let Some(t) = v.iter_mut().find(|t| t.id == *n) {
                        t.x = x + dx;
                        t.y = y + dy;
                    }
                }
            });
            // Drop target: the topmost other node under the pointer.
            let dragged: HashSet<i64> = origins.iter().map(|o| o.0).collect();
            let target = web_sys::window().and_then(|w| w.document()).and_then(|d| {
                d.elements_from_point(cx as f32, cy as f32).iter().find_map(|el| {
                    let el = el.dyn_into::<web_sys::Element>().ok()?;
                    let node = el.closest(".mind-node").ok().flatten()?;
                    let nid: i64 = node.get_attribute("data-id")?.parse().ok()?;
                    (!dragged.contains(&nid)).then_some(nid)
                })
            });
            c.drop_target.set(target);
            c.drag.set_value(Some(Drag::Node { id, pointer_x, pointer_y, origins, moved: true }));
        }
    }
}

fn on_pointerup(c: Canvas, ev: web_sys::PointerEvent) {
    if let Some(v) = viewport() {
        let _ = v.release_pointer_capture(ev.pointer_id());
    }
    let drag = c.drag.get_value();
    c.drag.set_value(None);
    if let Some(Drag::Node { id, origins, moved: true, .. }) = drag {
        let target = c.drop_target.get_untracked();
        c.drop_target.set(None);
        let mut ids: Vec<i64> = origins.iter().map(|o| o.0).collect();
        if let Some(t) = target {
            if c.thoughts.with_untracked(|v| tree::parent_of(v, id)) != Some(t) {
                reparent(c, id, Some(t));
                ids.retain(|n| *n != id);
                set_status(c.m, "Idea moved to a new branch");
            }
        }
        persist(c, ids);
    }
}

/// Mouse wheel zooms around the pointer, scaled by the scroll distance so a
/// trackpad zooms smoothly and a wheel notch steps about 10%. Shift+wheel pans.
fn on_wheel(c: Canvas, ev: web_sys::WheelEvent) {
    ev.prevent_default();
    // deltaMode 1 = lines, 2 = pages; normalise to pixels.
    let unit = match ev.delta_mode() { 1 => 16.0, 2 => 400.0, _ => 1.0 };
    if ev.shift_key() {
        let (x, y) = c.pan.get_untracked();
        let delta = if ev.delta_x() != 0.0 { ev.delta_x() } else { ev.delta_y() };
        c.pan.set((x - delta * unit, y));
        return;
    }
    let factor = (-ev.delta_y() * unit * 0.001).exp();
    set_zoom_at(c, c.zoom.get_untracked() * factor, f64::from(ev.client_x()), f64::from(ev.client_y()));
}

fn on_keydown(c: Canvas, ev: web_sys::KeyboardEvent) {
    if c.editing.get_untracked().is_some() {
        return;
    }
    let sel = c.selected.get_untracked();
    let handled = match ev.key().as_str() {
        "Tab" => { add_thought(c, sel); true }
        "Enter" => { add_sibling(c); true }
        "F2" => { c.editing.set(sel); sel.is_some() }
        "Delete" | "Backspace" => { if let Some(id) = sel { delete_thought(c, id); } sel.is_some() }
        " " => { if let Some(id) = sel { toggle_fold(c, id); } sel.is_some() }
        "Escape" => { c.selected.set(None); true }
        "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" => { navigate(c, &ev.key()); true }
        "0" if ev.ctrl_key() => { fit_view(c); true }
        _ => false,
    };
    if handled {
        ev.prevent_default();
    }
}

/// Right-hand panel: edit the selected idea, its place in the tree and notes.
fn inspector(c: Canvas) -> impl IntoView {
    view! {
        <aside class="mind-inspector">
            <header>
                <div><span class="eyebrow">"IDEA DETAILS"</span><h3>"Inspector"</h3></div>
                <span class:mind-inspector-state=true class:dirty={move || c.saving.get() != 0}>{move || if c.saving.get() > 0 { "Saving…" } else { "Saved" }}</span>
            </header>
            {move || {
                let Some(id) = c.selected.get() else { return shortcuts_help().into_any() };
                let Some(t) = c.get(id) else { return shortcuts_help().into_any() };
                let items = c.thoughts.get_untracked();
                let path: Vec<(i64, String)> = tree::ancestors(&items, id).into_iter().rev().filter_map(|a| items.iter().find(|x| x.id == a).map(|x| (a, x.title.clone()))).collect();
                let kids: Vec<(i64, String)> = tree::children_of(&items, Some(id)).into_iter().filter_map(|k| items.iter().find(|x| x.id == k).map(|x| (k, x.title.clone()))).collect();
                let blocked = tree::subtree(&items, id);
                let mut parents: Vec<(i64, String)> = items.iter().filter(|x| !blocked.contains(&x.id)).map(|x| (x.id, x.title.clone())).collect();
                parents.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
                let current_parent = tree::parent_of(&items, id).map_or(String::new(), |p| p.to_string());
                let color = tree::branch_color(&items, id).unwrap_or("var(--accent)");
                view! {
                    <div class="mind-inspector-form" style=format!("--branch:{color}")>
                        <nav class="mind-path" aria-label="Path">
                            {path.into_iter().map(|(pid, title)| view! { <button type="button" on:click=move |_| { c.selected.set(Some(pid)); center_on(c, pid); }>{title}</button><span aria-hidden="true">"›"</span> }).collect::<Vec<_>>()}
                            <strong>{t.title.clone()}</strong>
                        </nav>
                        <label><span>"Title"</span><input class="text" aria-label="Idea title" prop:value=t.title.clone()
                            on:input=move |ev| { let value = event_target_value(&ev); c.update(id, |t| t.title = value); }
                            on:change=move |_| persist(c, vec![id]) /></label>
                        <label class="mind-body-field"><span>"Notes"</span><textarea aria-label="Idea notes" placeholder="Supporting detail, links, next steps…" prop:value=t.body.clone().unwrap_or_default()
                            on:input=move |ev| { let value = event_target_value(&ev); c.update(id, |t| t.body = Some(value)); }
                            on:change=move |_| persist(c, vec![id]) /></label>
                        <label><span>"Branch of"</span>
                            <select prop:value=current_parent on:change=move |ev| { let v = event_target_value(&ev); reparent(c, id, v.parse().ok()); }>
                                <option value="">"— Top-level topic —"</option>
                                {parents.into_iter().map(|(pid, title)| view! { <option value=pid.to_string()>{title}</option> }).collect::<Vec<_>>()}
                            </select>
                        </label>
                        <div class="mind-children">
                            <span>{format!("Sub-ideas ({})", kids.len())}</span>
                            <div>
                                {kids.into_iter().map(|(kid, title)| view! { <button class="chip" type="button" on:click=move |_| { c.selected.set(Some(kid)); center_on(c, kid); }><ListTree size=12 />{title}</button> }).collect::<Vec<_>>()}
                                <button class="chip mind-add-chip" type="button" on:click=move |_| add_thought(c, Some(id))><Plus size=12 />"Add"</button>
                            </div>
                        </div>
                        <div class="mind-inspector-actions">
                            <button class="btn quiet" type="button" title="Add a sibling (Enter)" on:click=move |_| { c.selected.set(Some(id)); add_sibling(c); }><Plus size=15 />"Sibling"</button>
                            <button class="btn danger" type="button" title="Delete (Del)" on:click=move |_| delete_thought(c, id)><Trash2 size=15 />"Delete"</button>
                            <button class="icon-btn" type="button" title="Deselect (Esc)" aria-label="Deselect" on:click=move |_| { c.selected.set(None); focus_viewport(); }><X size=15 /></button>
                        </div>
                    </div>
                }.into_any()
            }}
        </aside>
    }
}

fn shortcuts_help() -> impl IntoView {
    let rows = [
        ("Tab", "Add a sub-idea"),
        ("Enter", "Add a sibling"),
        ("F2 / double-click", "Rename"),
        ("Delete", "Remove (sub-ideas move up)"),
        ("Space", "Fold or unfold a branch"),
        ("Arrows", "Walk the map"),
        ("Drag onto an idea", "Move it to that branch"),
        ("Mouse wheel", "Zoom at the pointer"),
        ("Drag background", "Pan · Shift + wheel pans sideways"),
    ];
    view! {
        <div class="mind-inspector-empty">
            <strong>"Select an idea"</strong>
            <p>"Click an idea on the canvas, or use the keyboard:"</p>
            <dl class="mind-shortcuts">
                {rows.into_iter().map(|(k, d)| view! { <dt><kbd>{k}</kbd></dt><dd>{d}</dd> }).collect::<Vec<_>>()}
            </dl>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_steps_in_tenths_and_clamps() {
        assert_eq!(next_zoom(1.0, 1.0), 1.1);
        assert_eq!(next_zoom(1.0, -1.0), 0.9);
        assert_eq!(clamp_zoom(next_zoom(MIN_ZOOM, -1.0)), MIN_ZOOM);
        assert_eq!(clamp_zoom(next_zoom(MAX_ZOOM, 1.0)), MAX_ZOOM);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor_fixed() {
        let (pan, zoom, point) = ((40.0, -20.0), 0.8, (300.0, 200.0));
        let world = ((point.0 - pan.0) / zoom, (point.1 - pan.1) / zoom);
        let next = 1.6;
        let moved = pan_for_zoom(pan, zoom, next, point);
        assert!((moved.0 + world.0 * next - point.0).abs() < 1e-9);
        assert!((moved.1 + world.1 * next - point.1).abs() < 1e-9);
    }

    #[test]
    fn search_matches_title_and_notes_case_insensitively() {
        let items = vec![
            MindMapThought { id: 1, title: "Launch Plan".into(), ..Default::default() },
            MindMapThought { id: 2, title: "Budget".into(), body: Some("launch costs".into()), ..Default::default() },
            MindMapThought { id: 3, title: "Team".into(), ..Default::default() },
        ];
        assert_eq!(matches(&items, " LAUNCH "), vec![1, 2]);
        assert!(matches(&items, "  ").is_empty());
    }
}
