//! Connections: an auto-built graph of how the workspace's tasks hang
//! together (task #341). The backend graph builder supplies tasks, tag /
//! milestone / member / board hubs and every edge between them; this view
//! lays them out ([`taskitty_model::graph_layout`]), draws them ([`canvas`]) and explains the
//! selected node ([`panel`]). The filter lives on [`AppModel`] so the
//! sidebar ([`filters::sidebar`]) and this view edit the same state.

pub mod canvas;
pub mod filters;
pub mod panel;

use std::collections::{HashMap, HashSet};

use leptos::prelude::*;
use lucide_leptos::{CalendarRange, Maximize, RefreshCw, Waypoints};
use taskitty_model::{ConnectionGraph, EdgeKind, GraphFilter, GraphNode, NodeKind};
use wasm_bindgen_futures::spawn_local;

use crate::app::{event_target_value, set_status, AppModel};

/// Seed for the deterministic layout: the same data always lays out the same way.
const LAYOUT_SEED: u64 = 341;

/// A press on the canvas: panning the view, or dragging one node.
#[derive(Clone)]
pub(crate) enum Drag {
    Pan { pointer_x: f64, pointer_y: f64, pan_x: f64, pan_y: f64 },
    Node { key: String, pointer_x: f64, pointer_y: f64, origin: (f64, f64), moved: bool },
}

/// All view state; every field is a cheap `Copy` handle.
#[derive(Clone, Copy)]
pub(crate) struct Cx {
    pub m: AppModel,
    pub graph: RwSignal<ConnectionGraph>,
    /// World position (chip centre) per node key.
    pub pos: RwSignal<HashMap<String, (f64, f64)>>,
    pub zoom: RwSignal<f64>,
    pub pan: RwSignal<(f64, f64)>,
    pub drag: StoredValue<Option<Drag>>,
    pub hovered: RwSignal<Option<String>>,
    pub selected: RwSignal<Option<String>>,
    pub query: RwSignal<String>,
    pub loading: RwSignal<bool>,
    pub error: RwSignal<Option<String>>,
    /// Bumped by the Refresh button.
    pub reload: RwSignal<u32>,
    /// Drops answers of loads that were overtaken by a newer one.
    pub generation: StoredValue<u32>,
    /// Last node click `(key, time ms)`, for double-click detection.
    pub last_click: StoredValue<Option<(String, f64)>>,
}

impl Cx {
    pub fn node(&self, key: &str) -> Option<GraphNode> {
        self.graph.with_untracked(|g| g.nodes.iter().find(|n| n.key == key).cloned())
    }
}

/// `node key → [(other key, edge kind, this node is the edge's from end)]`.
pub(crate) type Neighbours = HashMap<String, Vec<(String, EdgeKind, bool)>>;

pub(crate) fn neighbours(graph: &ConnectionGraph) -> Neighbours {
    let mut out: Neighbours = HashMap::new();
    for e in &graph.edges {
        out.entry(e.from.clone()).or_default().push((e.to.clone(), e.kind, true));
        out.entry(e.to.clone()).or_default().push((e.from.clone(), e.kind, false));
    }
    out
}

/// Task-to-task edges (references and links), as opposed to hub edges.
fn task_link_count(graph: &ConnectionGraph) -> usize {
    graph.edges.iter().filter(|e| e.kind.is_task_link()).count()
}

/// localStorage key for the active workspace's filter; `None` until the
/// workspace list has loaded.
fn filter_key(m: AppModel) -> Option<String> {
    let identity = m.workspaces.with_untracked(|list| {
        filters::workspace_identity(list.iter().find(|w| w.active).map(|w| (w.alias.as_str(), w.path.as_str())))
    })?;
    Some(filters::storage_key(&identity))
}

fn load_saved_filter(m: AppModel) -> GraphFilter {
    let saved = filter_key(m).and_then(|key| {
        web_sys::window().and_then(|w| w.local_storage().ok().flatten()).and_then(|s| s.get_item(&key).ok().flatten())
    });
    filters::restore_filter(saved.as_deref(), m.selected.get_untracked())
}

fn save_filter(m: AppModel, filter: &GraphFilter) {
    let Some(key) = filter_key(m) else { return };
    if let (Some(storage), Ok(raw)) = (web_sys::window().and_then(|w| w.local_storage().ok().flatten()), serde_json::to_string(filter)) {
        let _ = storage.set_item(&key, &raw);
    }
}

/// Loads the graph for `filter`, plus the tag choices for the sidebar, and
/// lays it out. Positions are kept when the same nodes come back (a refresh
/// after editing a link) so the picture does not jump.
async fn load(cx: Cx, filter: GraphFilter) {
    let generation = cx.generation.get_value().wrapping_add(1);
    cx.generation.set_value(generation);
    cx.loading.set(true);
    let graph = crate::ipc::load_connection_graph(&filter).await;
    let tags = crate::ipc::list_all_tags().await;
    // The view may be gone by the time both answers arrive (the user moved
    // on): its state is disposed then, and reading it would abort the app.
    // A newer load also makes this one stale.
    if cx.generation.try_get_value() != Some(generation) {
        return;
    }
    cx.loading.set(false);
    match graph {
        Ok(graph) => {
            cx.error.set(None);
            let same_nodes = cx.pos.with_untracked(|p| p.len() == graph.nodes.len() && graph.nodes.iter().all(|n| p.contains_key(&n.key)));
            let relayout = !same_nodes;
            if relayout {
                cx.pos.set(taskitty_model::graph_layout::layout(&graph, LAYOUT_SEED));
            }
            if cx.selected.with_untracked(|s| s.as_ref().is_some_and(|k| !graph.nodes.iter().any(|n| &n.key == k))) {
                cx.selected.set(None);
            }
            cx.graph.set(graph);
            if relayout {
                canvas::later(move || canvas::fit_view(cx));
            }
        }
        Err(e) => {
            cx.error.set(Some(e.clone()));
            set_status(cx.m, format!("could not load connections: {e}"));
        }
    }
    if let Ok(tags) = tags {
        cx.m.connections_tags.set(filters::tag_options(&tags, &filter.board_ids));
    }
}

#[allow(non_snake_case)]
pub fn ConnectionsArea(m: AppModel) -> impl IntoView {
    let cx = Cx {
        m,
        graph: RwSignal::new(ConnectionGraph::default()),
        pos: RwSignal::new(HashMap::new()),
        zoom: RwSignal::new(1.0),
        pan: RwSignal::new((0.0, 0.0)),
        drag: StoredValue::new(None),
        hovered: RwSignal::new(None),
        selected: RwSignal::new(None),
        query: RwSignal::new(String::new()),
        loading: RwSignal::new(true),
        error: RwSignal::new(None),
        reload: RwSignal::new(0),
        generation: StoredValue::new(0),
        last_click: StoredValue::new(None),
    };

    // Each workspace remembers its own filter: restore it now, and again when
    // the user switches workspace while this view stays open.
    m.connections_filter.set(load_saved_filter(m));
    // Keyed by the active workspace's alias/path, which is only known once the
    // workspace list has loaded (and changes when the user switches workspace).
    Effect::new(move |previous: Option<Option<String>>| {
        let key = m.workspaces.with(|_| filter_key(m));
        if previous.is_some_and(|p| p != key) {
            m.connections_filter.set(load_saved_filter(m));
        }
        key
    });
    // Reload when the filter changes, on Refresh, and when the task editor
    // closes (links or references may have changed there).
    Effect::new(move |_| {
        let filter = m.connections_filter.get();
        cx.reload.track();
        if m.editing.with(Option::is_some) {
            return;
        }
        // A saved filter may name boards deleted since: drop them (this re-runs the effect).
        let known: Vec<i64> = m.boards.with(|b| b.iter().map(|b| b.id).collect());
        if let Some(pruned) = filters::prune_boards(&filter, &known) {
            m.connections_filter.set(pruned);
            return;
        }
        save_filter(m, &filter);
        spawn_local(load(cx, filter));
    });

    let neighbour_map = Memo::new(move |_| cx.graph.with(neighbours));
    // Nodes lit up by hover (or, without hover, the selection): the node and its neighbours.
    let focus = Memo::new(move |_| {
        let key = cx.hovered.get().or_else(|| cx.selected.get())?;
        let mut set: HashSet<String> = neighbour_map.with(|n| n.get(&key).map(|v| v.iter().map(|(k, _, _)| k.clone()).collect()).unwrap_or_default());
        set.insert(key);
        Some(set)
    });
    let hits = Memo::new(move |_| {
        let q = cx.query.get().trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        cx.graph.with(|g| {
            g.nodes
                .iter()
                .filter(|n| n.label.to_lowercase().contains(&q) || (n.kind == NodeKind::Task && format!("#{}", n.ref_id) == q))
                .map(|n| n.key.clone())
                .collect::<Vec<_>>()
        })
    });

    let date_input = move |which: &'static str| {
        view! {
            <input class="text cx-date" type="date" aria-label=if which == "from" { "From date" } else { "To date" }
                prop:value=move || m.connections_filter.with(|f| if which == "from" { f.from.clone() } else { f.to.clone() }.unwrap_or_default())
                on:change=move |ev| {
                    let value = event_target_value(&ev);
                    let value = (!value.is_empty()).then_some(value);
                    m.connections_filter.update(|f| if which == "from" { f.from = value } else { f.to = value });
                } />
        }
    };

    view! {
        <main class="connections-view">
            <header class="diagram-toolbar cx-head view-header vh-roomy">
                <div>
                    <span class="eyebrow">"HOW YOUR WORK CONNECTS"</span>
                    <h2>"Connections"</h2>
                    <p class="muted">"Tasks linked by references, blockers, parents and follow-ups, with their tags, milestones, people and boards."</p>
                </div>
                <div class="diagram-actions vh-tools" role="toolbar" aria-label="Connections tools">
                    <span class="diagram-count vh-meta">{move || cx.graph.with(|g| {
                        let tasks = g.nodes.iter().filter(|n| n.kind == NodeKind::Task).count();
                        format!("{tasks} task{} · {} link{}", if tasks == 1 { "" } else { "s" }, task_link_count(g), if task_link_count(g) == 1 { "" } else { "s" })
                    })}</span>
                    <label class="cx-dates" title="Only tasks added or due in this range">
                        <CalendarRange size=15 />
                        {date_input("from")}
                        <span class="muted">"–"</span>
                        {date_input("to")}
                    </label>
                    <button class="btn quiet tb-btn" type="button" title="Reload the graph" aria-label="Refresh" on:click=move |_| cx.reload.update(|n| *n += 1)>
                        <span class:cx-spin=move || cx.loading.get()><RefreshCw size=15 /></span><span class="tb-label">"Refresh"</span>
                    </button>
                    <button class="btn primary tb-btn" type="button" title="Fit the whole graph into view" aria-label="Fit to view" on:click=move |_| canvas::fit_view(cx)>
                        <Maximize size=15 /><span class="tb-label">"Fit"</span>
                    </button>
                </div>
            </header>

            <div class="cx-workspace">
                <section class="cx-stage" aria-label="Connections graph">
                    {canvas::canvas_bar(cx, hits)}
                    {move || cx.graph.with(|g| g.truncated.then(|| {
                        let shown = g.nodes.iter().filter(|n| n.kind == NodeKind::Task).count();
                        let hint = if m.connections_filter.with(|f| f.linked_only) { "Narrow the boards, tags or dates in the sidebar to see the rest." } else { "Narrow the filter in the sidebar, or turn on Only linked tasks." };
                        view! { <div class="cx-banner" role="status"><Waypoints size=15 />{format!("Showing the {shown} most connected of {} tasks. {hint}", g.total_tasks)}</div> }
                    }))}
                    {move || {
                        let empty = cx.graph.with(|g| g.nodes.is_empty());
                        (empty && !cx.loading.get()).then(|| canvas::empty_state(cx))
                    }}
                    {canvas::viewport(cx, focus, hits)}
                </section>
                {panel::panel(cx, neighbour_map)}
            </div>
        </main>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taskitty_model::GraphEdge;

    #[test]
    fn neighbours_record_both_ends_with_direction() {
        let g = ConnectionGraph {
            nodes: vec![],
            edges: vec![GraphEdge { from: "task:1".into(), to: "task:2".into(), kind: EdgeKind::Blocks }],
            truncated: false,
            total_tasks: 0,
        };
        let n = neighbours(&g);
        assert_eq!(n["task:1"], vec![("task:2".to_string(), EdgeKind::Blocks, true)]);
        assert_eq!(n["task:2"], vec![("task:1".to_string(), EdgeKind::Blocks, false)]);
    }

    #[test]
    fn link_count_ignores_hub_edges() {
        let g = ConnectionGraph {
            nodes: vec![],
            edges: vec![
                GraphEdge { from: "task:1".into(), to: "task:2".into(), kind: EdgeKind::Ref },
                GraphEdge { from: "task:1".into(), to: "tag:2".into(), kind: EdgeKind::Tag },
            ],
            truncated: false,
            total_tasks: 0,
        };
        assert_eq!(task_link_count(&g), 1);
    }
}
