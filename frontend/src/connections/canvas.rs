//! The Connections canvas: SVG edges under HTML node chips in one
//! transformed layer, with pan (drag the background), zoom (wheel, buttons)
//! and node dragging. Shares its zoom maths with the Mind map
//! ([`crate::canvas_math`]).

use std::collections::{HashMap, HashSet};

use leptos::prelude::*;
use lucide_leptos::{
    CircleCheck, CircleDot, CirclePause, CirclePlay, Milestone, Search, SquareKanban, Tag, User, Waypoints, ZoomIn, ZoomOut,
    Maximize,
};
use taskitty_model::{EdgeKind, GraphNode, NodeKind, TaskState};
use wasm_bindgen::{closure::Closure, JsCast};

use taskitty_model::graph_layout::{clip_to_box, control_point, parallel_offsets};
use super::{Cx, Drag};
use crate::app::event_target_value;
use crate::canvas_math::{next_zoom, pan_for_zoom, wheel_unit, wheel_zoom_factor, MAX_ZOOM};

/// Pointer travel (px) before a press on a node becomes a drag.
const DRAG_THRESHOLD: f64 = 4.0;
/// Two clicks on the same node within this many ms open it. Detected by hand:
/// the viewport captures the pointer, so the node never sees `dblclick`.
const DOUBLE_CLICK_MS: f64 = 400.0;

fn is_double_click(previous: &Option<(String, f64)>, key: &str, now: f64) -> bool {
    previous.as_ref().is_some_and(|(k, at)| k == key && now - at <= DOUBLE_CLICK_MS)
}
/// Half chip sizes (world px) used to end edges at the chip border.
const TASK_HALF: (f64, f64) = (92.0, 19.0);
const HUB_HALF: (f64, f64) = (64.0, 15.0);
/// Connections can zoom further out than the Mind map: a capped graph of
/// 400 tasks must still fit the screen.
const MIN_ZOOM: f64 = 0.1;

fn clamp_zoom(zoom: f64) -> f64 {
    zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// Margin around the graph when fitting, and the largest fit zoom.
const FIT_MARGIN: f64 = 60.0;
const FIT_MAX_ZOOM: f64 = 1.1;

fn half_size(kind: NodeKind) -> (f64, f64) {
    if kind == NodeKind::Task { TASK_HALF } else { HUB_HALF }
}

/// Runs `f` on the next macrotask (after Leptos has mounted the current change).
pub fn later(f: impl FnOnce() + 'static) {
    if let Some(window) = web_sys::window() {
        let cb = Closure::once_into_js(f);
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), 0);
    }
}

fn viewport_el() -> Option<web_sys::HtmlElement> {
    web_sys::window()?.document()?.query_selector(".cx-viewport").ok().flatten()?.dyn_into::<web_sys::HtmlElement>().ok()
}

fn set_zoom_at(cx: Cx, zoom: f64, client_x: f64, client_y: f64) {
    let next = clamp_zoom(zoom);
    let (left, top) = viewport_el().map(|v| { let r = v.get_bounding_client_rect(); (r.left(), r.top()) }).unwrap_or((0.0, 0.0));
    cx.pan.set(pan_for_zoom(cx.pan.get_untracked(), cx.zoom.get_untracked(), next, (client_x - left, client_y - top)));
    cx.zoom.set(next);
}

fn zoom_centered(cx: Cx, zoom: f64) {
    if let Some(v) = viewport_el() {
        let r = v.get_bounding_client_rect();
        set_zoom_at(cx, zoom, r.left() + r.width() / 2.0, r.top() + r.height() / 2.0);
    }
}

/// Fits every node into the viewport.
pub fn fit_view(cx: Cx) {
    let Some(v) = viewport_el() else { return };
    let (vw, vh) = (f64::from(v.client_width()), f64::from(v.client_height()));
    let bounds = cx.pos.with_untracked(|p| {
        p.values().fold(None, |acc: Option<(f64, f64, f64, f64)>, &(x, y)| {
            let (x0, y0, x1, y1) = acc.unwrap_or((x, y, x, y));
            Some((x0.min(x), y0.min(y), x1.max(x), y1.max(y)))
        })
    });
    let Some((x0, y0, x1, y1)) = bounds else { return };
    if vw <= 0.0 || vh <= 0.0 {
        return;
    }
    let (x0, x1) = (x0 - TASK_HALF.0 - FIT_MARGIN, x1 + TASK_HALF.0 + FIT_MARGIN);
    let (y0, y1) = (y0 - TASK_HALF.1 - FIT_MARGIN, y1 + TASK_HALF.1 + FIT_MARGIN);
    let zoom = clamp_zoom((vw / (x1 - x0)).min(vh / (y1 - y0)).min(FIT_MAX_ZOOM));
    cx.zoom.set(zoom);
    cx.pan.set((vw / 2.0 - (x0 + x1) / 2.0 * zoom, vh / 2.0 - (y0 + y1) / 2.0 * zoom));
}

/// Pans so `key` sits in the middle of the viewport.
pub fn center_on(cx: Cx, key: &str) {
    let (Some(v), Some((x, y))) = (viewport_el(), cx.pos.with_untracked(|p| p.get(key).copied())) else { return };
    let z = cx.zoom.get_untracked();
    cx.pan.set((f64::from(v.client_width()) / 2.0 - x * z, f64::from(v.client_height()) / 2.0 - y * z));
}

/// Search box and zoom controls floating over the canvas.
pub fn canvas_bar(cx: Cx, hits: Memo<Vec<String>>) -> impl IntoView {
    let next_hit = move || {
        let list = hits.get_untracked();
        if list.is_empty() {
            return;
        }
        let current = cx.selected.get_untracked();
        let index = current.and_then(|c| list.iter().position(|k| *k == c)).map_or(0, |i| (i + 1) % list.len());
        cx.selected.set(Some(list[index].clone()));
        center_on(cx, &list[index]);
    };
    view! {
        <div class="mind-canvas-bar cx-canvas-bar">
            <label class="mind-search"><Search size=14 />
                <input type="search" placeholder="Find a task, tag or person…" aria-label="Find in graph" prop:value=move || cx.query.get()
                    on:input=move |ev| cx.query.set(event_target_value(&ev))
                    on:keydown=move |ev: web_sys::KeyboardEvent| { ev.stop_propagation(); match ev.key().as_str() { "Enter" => { ev.prevent_default(); next_hit(); } "Escape" => cx.query.set(String::new()), _ => {} } } />
                {move || (!cx.query.get().trim().is_empty()).then(|| view! { <span class="mind-search-count">{move || hits.get().len()}</span> })}
            </label>
            <div class="mind-zoom">
                <button class="icon-btn" type="button" aria-label="Zoom out" title="Zoom out" on:click=move |_| zoom_centered(cx, next_zoom(cx.zoom.get_untracked(), -1.0))><ZoomOut size=15 /></button>
                <button class="mind-zoom-value" type="button" title="Reset to 100%" on:click=move |_| zoom_centered(cx, 1.0)>{move || format!("{}%", (cx.zoom.get() * 100.0).round())}</button>
                <button class="icon-btn" type="button" aria-label="Zoom in" title="Zoom in" on:click=move |_| zoom_centered(cx, next_zoom(cx.zoom.get_untracked(), 1.0))><ZoomIn size=15 /></button>
                <button class="icon-btn" type="button" aria-label="Fit to view" title="Fit to view" on:click=move |_| fit_view(cx)><Maximize size=14 /></button>
            </div>
        </div>
    }
}

pub fn empty_state(cx: Cx) -> impl IntoView {
    view! {
        <div class="cx-empty">
            <span class="cx-empty-icon"><Waypoints size=34 /></span>
            <h3>{move || if cx.error.get().is_some() { "Could not load the graph" } else { "Nothing to connect here yet" }}</h3>
            <p class="muted">{move || cx.error.get().unwrap_or_else(|| "No tasks match this filter. Pick more boards in the sidebar, show done tasks, or link tasks from the task editor's Links card.".into())}</p>
        </div>
    }
}

/// Stable key of an edge for keyed rendering.
fn edge_key(from: &str, to: &str, kind: EdgeKind) -> String {
    format!("{from}>{to}>{kind:?}")
}

fn edge_class(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Ref => "ref",
        EdgeKind::Blocks => "blocks",
        EdgeKind::Related => "related",
        EdgeKind::Parent => "parent",
        EdgeKind::FollowUp => "follow-up",
        EdgeKind::Tag | EdgeKind::Milestone | EdgeKind::Member | EdgeKind::Board => "hub",
    }
}

/// Arrowhead marker per directed kind (each with its own colour class).
fn markers() -> impl IntoView {
    ["ref", "blocks", "parent", "follow-up"]
        .into_iter()
        .map(|kind| {
            view! {
                <marker id=format!("cx-arrow-{kind}") class=format!("cx-arrow {kind}") viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
                    <path d="M0,0 L10,5 L0,10 z" />
                </marker>
            }
        })
        .collect_view()
}

/// SVG path of an edge from `a` to `b`, bent by `offset` (see
/// [`parallel_offsets`]) and trimmed to the chip borders.
fn edge_path(a: (f64, f64), b: (f64, f64), offset: f64, from_half: (f64, f64), to_half: (f64, f64)) -> String {
    let c = control_point(a, b, offset);
    let start = clip_to_box(if offset == 0.0 { b } else { c }, a, from_half.0, from_half.1);
    let end = clip_to_box(if offset == 0.0 { a } else { c }, b, to_half.0, to_half.1);
    format!("M{:.1},{:.1} Q{:.1},{:.1} {:.1},{:.1}", start.0, start.1, c.0, c.1, end.0, end.1)
}

/// Hub edges (task → tag / milestone / person / board) drawn as three merged
/// paths instead of one element each: they are most of a large graph's
/// edges, carry no arrowheads, and per-edge elements made re-rendering a
/// 400-task graph take most of a second.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct HubPaths {
    pub normal: String,
    pub lit: String,
    pub dim: String,
}

pub fn hub_paths(edges: &[(String, String)], pos: &HashMap<String, (f64, f64)>, focus: Option<&HashSet<String>>) -> HubPaths {
    let mut out = HubPaths::default();
    for (from, to) in edges {
        let (Some(&a), Some(&b)) = (pos.get(from), pos.get(to)) else { continue };
        let start = clip_to_box(b, a, TASK_HALF.0, TASK_HALF.1);
        let end = clip_to_box(a, b, HUB_HALF.0, HUB_HALF.1);
        let target = match focus {
            None => &mut out.normal,
            Some(set) if set.contains(from) && set.contains(to) => &mut out.lit,
            Some(_) => &mut out.dim,
        };
        target.push_str(&format!("M{:.1},{:.1}L{:.1},{:.1}", start.0, start.1, end.0, end.1));
    }
    out
}

fn edge_view(cx: Cx, from: String, to: String, kind: EdgeKind, offset: f64, focus: Memo<Option<HashSet<String>>>) -> impl IntoView {
    let (f2, t2) = (from.clone(), to.clone());
    let geometry = Memo::new(move |_| {
        let (a, b) = cx.pos.with(|p| (p.get(&f2).copied(), p.get(&t2).copied()));
        let kind_of = |key: &str| if key.starts_with("task:") { NodeKind::Task } else { NodeKind::Tag };
        Some(edge_path(a?, b?, offset, half_size(kind_of(&f2)), half_size(kind_of(&t2))))
    });
    let class = edge_class(kind);
    let marker = kind.is_directed().then(|| format!("url(#cx-arrow-{class})"));
    let (fa, ta) = (from.clone(), to.clone());
    view! {
        <path class=format!("cx-edge {class}")
            class:dim=move || focus.with(|f| f.as_ref().is_some_and(|s| !(s.contains(&fa) && s.contains(&ta))))
            class:lit=move || {
                let (fa, ta) = (from.clone(), to.clone());
                focus.with(|f| f.as_ref().is_some_and(|s| s.contains(&fa) && s.contains(&ta)))
            }
            d=move || geometry.get().unwrap_or_default()
            marker-end=marker />
    }
}

fn state_icon(state: Option<TaskState>) -> AnyView {
    match state {
        Some(TaskState::Doing) => view! { <CirclePlay size=14 /> }.into_any(),
        Some(TaskState::OnHold) => view! { <CirclePause size=14 /> }.into_any(),
        Some(TaskState::Done) => view! { <CircleCheck size=14 /> }.into_any(),
        _ => view! { <CircleDot size=14 /> }.into_any(),
    }
}

pub fn kind_icon(kind: NodeKind, size: usize) -> AnyView {
    match kind {
        NodeKind::Task => view! { <CircleDot size=size /> }.into_any(),
        NodeKind::Tag => view! { <Tag size=size /> }.into_any(),
        NodeKind::Milestone => view! { <Milestone size=size /> }.into_any(),
        NodeKind::Member => view! { <User size=size /> }.into_any(),
        NodeKind::Board => view! { <SquareKanban size=size /> }.into_any(),
    }
}

/// Task-state class, prefixed like [`kind_class`] (a global `.todo` exists).
fn state_class(state: Option<TaskState>) -> &'static str {
    match state {
        Some(TaskState::Doing) => "cx-s-doing",
        Some(TaskState::OnHold) => "cx-s-on-hold",
        Some(TaskState::Done) => "cx-s-done",
        _ => "cx-s-todo",
    }
}

/// Node-kind class, prefixed so it never collides with app-wide classes
/// such as the kanban `.board`.
pub fn kind_class(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Task => "cx-k-task",
        NodeKind::Tag => "cx-k-tag",
        NodeKind::Milestone => "cx-k-milestone",
        NodeKind::Member => "cx-k-member",
        NodeKind::Board => "cx-k-board",
    }
}

fn node_view(cx: Cx, node: GraphNode, focus: Memo<Option<HashSet<String>>>, hits: Memo<Vec<String>>) -> impl IntoView {
    let key = node.key.clone();
    let (k1, k2, k3, k4, k5, k6, k7) = (key.clone(), key.clone(), key.clone(), key.clone(), key.clone(), key.clone(), key.clone());
    let class = format!("cx-node {} {}", kind_class(node.kind), if node.kind == NodeKind::Task { state_class(node.state) } else { "" });
    let style_color = node.color.clone().map(|c| format!("--chip-color:{c};")).unwrap_or_default();
    let body = if node.kind == NodeKind::Task {
        view! {
            <span class="cx-ico">{state_icon(node.state)}</span>
            <span class="cx-id">{format!("#{}", node.ref_id)}</span>
            <span class="cx-label">{node.label.clone()}</span>
        }
        .into_any()
    } else {
        view! {
            <span class="cx-ico">{kind_icon(node.kind, 13)}</span>
            <span class="cx-label">{node.label.clone()}</span>
        }
        .into_any()
    };
    let title = if node.kind == NodeKind::Task { format!("#{} {} — double-click to open", node.ref_id, node.label) } else { node.label.clone() };
    view! {
        <div class=class data-key=key.clone() title=title role="button" tabindex="-1"
            class:selected=move || cx.selected.with(|s| s.as_deref() == Some(k1.as_str()))
            class:dim=move || {
                let k = k2.clone();
                let focused_out = focus.with(|f| f.as_ref().is_some_and(|s| !s.contains(&k)));
                let searching = !cx.query.with(|q| q.trim().is_empty());
                focused_out || (searching && !hits.with(|h| h.contains(&k)))
            }
            class:match=move || hits.with(|h| h.contains(&k3))
            style=move || {
                let (x, y) = cx.pos.with(|p| p.get(&k4).copied().unwrap_or((0.0, 0.0)));
                format!("left:{x}px;top:{y}px;{style_color}")
            }
            on:pointerenter=move |_| cx.hovered.set(Some(k5.clone()))
            on:pointerleave=move |_| { if cx.hovered.with_untracked(|h| h.as_deref() == Some(k6.as_str())) { cx.hovered.set(None); } }
            on:pointerdown=move |ev| on_node_pointerdown(cx, k7.clone(), ev)>
            {body}
        </div>
    }
}

pub fn viewport(cx: Cx, focus: Memo<Option<HashSet<String>>>, hits: Memo<Vec<String>>) -> impl IntoView {
    // Task-to-task edges, one element each: (key, from, to, kind, bend).
    let ordered_edges = Memo::new(move |_| {
        cx.graph.with(|g| {
            let links: Vec<_> = g.edges.iter().filter(|e| e.kind.is_task_link()).collect();
            let pairs: Vec<(&str, &str)> = links.iter().map(|e| (e.from.as_str(), e.to.as_str())).collect();
            parallel_offsets(&pairs)
                .into_iter()
                .zip(links)
                .map(|(offset, e)| (edge_key(&e.from, &e.to, e.kind), e.from.clone(), e.to.clone(), e.kind, offset))
                .collect::<Vec<_>>()
        })
    });
    let hub_edges = Memo::new(move |_| {
        cx.graph.with(|g| g.edges.iter().filter(|e| !e.kind.is_task_link()).map(|e| (e.from.clone(), e.to.clone())).collect::<Vec<_>>())
    });
    let hubs = Memo::new(move |_| hub_edges.with(|edges| cx.pos.with(|p| focus.with(|f| hub_paths(edges, p, f.as_ref())))));
    let nodes = Memo::new(move |_| cx.graph.with(|g| g.nodes.clone()));
    view! {
        <div class="cx-viewport" tabindex="0" aria-label="Connections graph. Drag to pan, wheel to zoom, click a node to see its connections, double-click a task to open it."
            on:pointerdown=move |ev| on_canvas_pointerdown(cx, ev)
            on:pointermove=move |ev| on_pointermove(cx, ev)
            on:pointerup=move |ev| on_pointerup(cx, ev)
            on:pointercancel=move |_| cx.drag.set_value(None)
            on:wheel=move |ev: web_sys::WheelEvent| on_wheel(cx, ev)
            on:keydown=move |ev: web_sys::KeyboardEvent| match ev.key().as_str() {
                "Escape" => { cx.selected.set(None); }
                "0" if ev.ctrl_key() => { ev.prevent_default(); fit_view(cx); }
                _ => {}
            }>
            <div class="cx-surface" style=move || { let (x, y) = cx.pan.get(); format!("transform: translate({x}px, {y}px) scale({})", cx.zoom.get()) }>
                <svg class="cx-edges" width="1" height="1" aria-hidden="true">
                    <defs>{markers()}</defs>
                    <path class="cx-edge hub dim" d=move || hubs.with(|h| h.dim.clone()) />
                    <path class="cx-edge hub" d=move || hubs.with(|h| h.normal.clone()) />
                    <path class="cx-edge hub lit" d=move || hubs.with(|h| h.lit.clone()) />
                    <For each=move || ordered_edges.get() key=|(k, _, _, _, offset)| format!("{k}@{offset}")
                        children=move |(_, from, to, kind, offset)| edge_view(cx, from, to, kind, offset, focus) />
                </svg>
                <For each=move || nodes.get() key=|n: &GraphNode| (n.key.clone(), n.label.clone(), n.state.map(|s| s as u8), n.color.clone())
                    children=move |n| node_view(cx, n, focus, hits) />
            </div>
        </div>
    }
}

fn on_canvas_pointerdown(cx: Cx, ev: web_sys::PointerEvent) {
    if ev.button() != 0 {
        return;
    }
    let (px, py) = cx.pan.get_untracked();
    cx.drag.set_value(Some(Drag::Pan { pointer_x: f64::from(ev.client_x()), pointer_y: f64::from(ev.client_y()), pan_x: px, pan_y: py }));
    if let Some(v) = viewport_el() {
        let _ = v.set_pointer_capture(ev.pointer_id());
        let _ = v.focus();
    }
}

fn on_node_pointerdown(cx: Cx, key: String, ev: web_sys::PointerEvent) {
    if ev.button() != 0 {
        return;
    }
    ev.stop_propagation();
    let origin = cx.pos.with_untracked(|p| p.get(&key).copied().unwrap_or((0.0, 0.0)));
    cx.drag.set_value(Some(Drag::Node { key, pointer_x: f64::from(ev.client_x()), pointer_y: f64::from(ev.client_y()), origin, moved: false }));
    if let Some(v) = viewport_el() {
        let _ = v.set_pointer_capture(ev.pointer_id());
        let _ = v.focus();
    }
}

fn on_pointermove(cx: Cx, ev: web_sys::PointerEvent) {
    let Some(drag) = cx.drag.get_value() else { return };
    let (x, y) = (f64::from(ev.client_x()), f64::from(ev.client_y()));
    match drag {
        Drag::Pan { pointer_x, pointer_y, pan_x, pan_y } => cx.pan.set((pan_x + x - pointer_x, pan_y + y - pointer_y)),
        Drag::Node { key, pointer_x, pointer_y, origin, moved } => {
            if !moved && (x - pointer_x).hypot(y - pointer_y) < DRAG_THRESHOLD {
                return;
            }
            let z = cx.zoom.get_untracked();
            let next = (origin.0 + (x - pointer_x) / z, origin.1 + (y - pointer_y) / z);
            cx.pos.update(|p| { p.insert(key.clone(), next); });
            cx.drag.set_value(Some(Drag::Node { key, pointer_x, pointer_y, origin, moved: true }));
        }
    }
}

fn on_pointerup(cx: Cx, ev: web_sys::PointerEvent) {
    if let Some(v) = viewport_el() {
        let _ = v.release_pointer_capture(ev.pointer_id());
    }
    let drag = cx.drag.get_value();
    cx.drag.set_value(None);
    match drag {
        // A click (no drag) selects the node; a second click on it opens the task.
        Some(Drag::Node { key, moved: false, .. }) => {
            let now = js_sys::Date::now();
            let double = is_double_click(&cx.last_click.get_value(), &key, now);
            cx.last_click.set_value(if double { None } else { Some((key.clone(), now)) });
            cx.selected.set(Some(key.clone()));
            if double {
                if let Some(id) = key.strip_prefix("task:").and_then(|id| id.parse::<i64>().ok()) {
                    super::panel::open_task(cx, id);
                }
            }
        }
        Some(Drag::Pan { pointer_x, pointer_y, .. }) => {
            if (f64::from(ev.client_x()) - pointer_x).hypot(f64::from(ev.client_y()) - pointer_y) < DRAG_THRESHOLD {
                cx.selected.set(None);
            }
        }
        _ => {}
    }
}

/// Wheel zooms around the pointer; Shift+wheel pans sideways.
fn on_wheel(cx: Cx, ev: web_sys::WheelEvent) {
    ev.prevent_default();
    if ev.shift_key() {
        let unit = wheel_unit(ev.delta_mode());
        let (x, y) = cx.pan.get_untracked();
        let delta = if ev.delta_x() != 0.0 { ev.delta_x() } else { ev.delta_y() };
        cx.pan.set((x - delta * unit, y));
        return;
    }
    set_zoom_at(cx, cx.zoom.get_untracked() * wheel_zoom_factor(ev.delta_y(), ev.delta_mode()), f64::from(ev.client_x()), f64::from(ev.client_y()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooms_out_further_than_the_mind_map() {
        assert_eq!(clamp_zoom(0.05), MIN_ZOOM);
        assert!(clamp_zoom(0.15) < crate::canvas_math::MIN_ZOOM);
        assert_eq!(clamp_zoom(5.0), MAX_ZOOM);
    }

    #[test]
    fn kind_classes_are_prefixed() {
        assert_eq!(kind_class(NodeKind::Board), "cx-k-board");
        assert!(NodeKind::ALL.iter().all(|k| kind_class(*k).starts_with("cx-k-")));
    }

    #[test]
    fn hub_edges_share_one_faint_style() {
        assert_eq!(edge_class(EdgeKind::Tag), "hub");
        assert_eq!(edge_class(EdgeKind::Board), "hub");
        assert_eq!(edge_class(EdgeKind::FollowUp), "follow-up");
    }

    #[test]
    fn double_click_needs_the_same_node_within_the_interval() {
        let prev = Some(("task:1".to_string(), 1_000.0));
        assert!(is_double_click(&prev, "task:1", 1_300.0));
        assert!(!is_double_click(&prev, "task:2", 1_300.0));
        assert!(!is_double_click(&prev, "task:1", 1_000.0 + DOUBLE_CLICK_MS + 1.0));
        assert!(!is_double_click(&None, "task:1", 1_300.0));
    }

    #[test]
    fn hub_edges_merge_into_three_paths_by_focus() {
        let pos: HashMap<String, (f64, f64)> = [("task:1", (0.0, 0.0)), ("tag:1", (400.0, 0.0)), ("task:2", (0.0, 300.0)), ("tag:2", (400.0, 300.0))]
            .into_iter().map(|(k, p)| (k.to_string(), p)).collect();
        let edges = vec![("task:1".to_string(), "tag:1".to_string()), ("task:2".to_string(), "tag:2".to_string())];
        let none = hub_paths(&edges, &pos, None);
        assert_eq!(none.normal.matches('M').count(), 2);
        assert!(none.lit.is_empty() && none.dim.is_empty());
        let focus: HashSet<String> = ["task:1".to_string(), "tag:1".to_string()].into_iter().collect();
        let lit = hub_paths(&edges, &pos, Some(&focus));
        assert_eq!((lit.lit.matches('M').count(), lit.dim.matches('M').count()), (1, 1));
        assert!(lit.normal.is_empty());
        let missing = vec![("task:9".to_string(), "tag:1".to_string())];
        assert!(hub_paths(&missing, &pos, None).normal.is_empty(), "edges to unplaced nodes are skipped");
    }

    #[test]
    fn straight_edges_are_trimmed_to_both_chips() {
        let d = edge_path((0.0, 0.0), (400.0, 0.0), 0.0, TASK_HALF, HUB_HALF);
        assert_eq!(d, format!("M{:.1},0.0 Q200.0,0.0 {:.1},0.0", TASK_HALF.0, 400.0 - HUB_HALF.0));
    }

    #[test]
    fn edge_keys_differ_by_kind() {
        assert_ne!(edge_key("task:1", "task:2", EdgeKind::Ref), edge_key("task:1", "task:2", EdgeKind::Blocks));
    }
}
