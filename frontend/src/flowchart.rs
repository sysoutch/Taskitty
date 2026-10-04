//! A task-independent visual flow-chart authoring surface. The document persists
//! in the workspace database (`flow_chart` table) via IPC (card 64), so it travels
//! with the workspace across machines and profiles; the demo document is a first-run
//! fallback, and legacy localStorage documents are migrated once on load.
use leptos::prelude::*;
use lucide_leptos::{Copy, FileText, Grid3X3, Minus, Plus, Save, Trash2, ZoomIn, ZoomOut};
use serde::{Deserialize, Serialize};
use wasm_bindgen_futures::spawn_local;

use crate::app::{event_target_value, set_status};

/// Legacy storage key from before card 64 — read once for migration, then cleared.
const LEGACY_STORAGE_KEY: &str = "taskitty.flow-chart.v1";

#[derive(Clone, Serialize, Deserialize)]
struct FlowNode {
    id: u32,
    x: f64,
    y: f64,
    title: String,
    subtitle: String,
    details: String,
    kind: String,
    color: String,
    icon: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct FlowEdge {
    id: u32,
    from: u32,
    to: u32,
    label: String,
    route: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct FlowGroup {
    id: u32,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    title: String,
    color: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct FlowDocument {
    title: String,
    nodes: Vec<FlowNode>,
    edges: Vec<FlowEdge>,
    groups: Vec<FlowGroup>,
}
/// The `{nodes, edges, groups}` payload stored in the `flow_chart.document` column.
#[derive(Serialize, Deserialize)]
struct FlowPayload {
    nodes: Vec<FlowNode>,
    edges: Vec<FlowEdge>,
    groups: Vec<FlowGroup>,
}
#[derive(Clone, Copy, PartialEq)]
enum Selection {
    Node(u32),
    Edge(u32),
    Group(u32),
}
#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select,
    Connect,
}
#[derive(Clone, Copy)]
struct DragState {
    id: u32,
    pointer_x: f64,
    pointer_y: f64,
    node_x: f64,
    node_y: f64,
}

fn demo_document() -> FlowDocument {
    FlowDocument {
        title: "Product delivery architecture".into(),
        groups: vec![
            FlowGroup {
                id: 1,
                x: 70.,
                y: 105.,
                w: 570.,
                h: 350.,
                title: "CLIENT EXPERIENCE".into(),
                color: "#8c78ff".into(),
            },
            FlowGroup {
                id: 2,
                x: 710.,
                y: 105.,
                w: 570.,
                h: 350.,
                title: "PLATFORM SERVICES".into(),
                color: "#35c8dd".into(),
            },
        ],
        nodes: vec![
            FlowNode {
                id: 1,
                x: 115.,
                y: 175.,
                title: "Customer portal".into(),
                subtitle: "Web application".into(),
                details: "The primary product surface for customers and collaborators.".into(),
                kind: "Interface".into(),
                color: "#8c78ff".into(),
                icon: "◫".into(),
            },
            FlowNode {
                id: 2,
                x: 390.,
                y: 175.,
                title: "Design system".into(),
                subtitle: "Shared components".into(),
                details: "Reusable visual language, tokens, and interaction patterns.".into(),
                kind: "Library".into(),
                color: "#c17cff".into(),
                icon: "◇".into(),
            },
            FlowNode {
                id: 3,
                x: 750.,
                y: 175.,
                title: "Gateway API".into(),
                subtitle: "Edge service".into(),
                details: "Validates requests and routes work to platform services.".into(),
                kind: "API".into(),
                color: "#35c8dd".into(),
                icon: "⌘".into(),
            },
            FlowNode {
                id: 4,
                x: 1015.,
                y: 175.,
                title: "Event worker".into(),
                subtitle: "Background jobs".into(),
                details: "Processes queued events and long-running operations.".into(),
                kind: "Worker".into(),
                color: "#43c998".into(),
                icon: "⚙".into(),
            },
            FlowNode {
                id: 5,
                x: 750.,
                y: 325.,
                title: "Product data".into(),
                subtitle: "Primary database".into(),
                details: "Durable application state with audited changes.".into(),
                kind: "Database".into(),
                color: "#f4bc5b".into(),
                icon: "▱".into(),
            },
            FlowNode {
                id: 6,
                x: 1015.,
                y: 325.,
                title: "Event stream".into(),
                subtitle: "Message queue".into(),
                details: "Decouples real-time product events from workers.".into(),
                kind: "Queue".into(),
                color: "#ff7f72".into(),
                icon: "⇢".into(),
            },
        ],
        edges: vec![
            FlowEdge {
                id: 1,
                from: 1,
                to: 2,
                label: "uses".into(),
                route: "curve".into(),
            },
            FlowEdge {
                id: 2,
                from: 2,
                to: 3,
                label: "requests".into(),
                route: "curve".into(),
            },
            FlowEdge {
                id: 3,
                from: 3,
                to: 4,
                label: "dispatch".into(),
                route: "curve".into(),
            },
            FlowEdge {
                id: 4,
                from: 3,
                to: 5,
                label: "read / write".into(),
                route: "orthogonal".into(),
            },
            FlowEdge {
                id: 5,
                from: 4,
                to: 6,
                label: "publish".into(),
                route: "orthogonal".into(),
            },
        ],
    }
}

/// Reads the legacy localStorage document (pre-card-64) for one-time migration.
fn read_legacy_document() -> Option<FlowDocument> {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(LEGACY_STORAGE_KEY).ok().flatten())
        .and_then(|raw| serde_json::from_str(&raw).ok())
}
fn clear_legacy_document() {
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.remove_item(LEGACY_STORAGE_KEY);
    }
}
/// Writes the document to legacy localStorage (browser preview fallback only).
fn save_legacy(document: &FlowDocument) -> bool {
    let Ok(raw) = serde_json::to_string(document) else {
        return false;
    };
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .map(|s| s.set_item(LEGACY_STORAGE_KEY, &raw).is_ok())
        .unwrap_or(false)
}

/// Serializes the canvas parts of a document into the stored payload JSON.
fn payload_json(document: &FlowDocument) -> Option<String> {
    serde_json::to_string(&FlowPayload {
        nodes: document.nodes.clone(),
        edges: document.edges.clone(),
        groups: document.groups.clone(),
    })
    .ok()
}

/// Applies a document to the view signals and re-derives selection + id counters.
fn apply_document(
    title: &RwSignal<String>,
    nodes: &RwSignal<Vec<FlowNode>>,
    edges: &RwSignal<Vec<FlowEdge>>,
    groups: &RwSignal<Vec<FlowGroup>>,
    selected: &RwSignal<Option<Selection>>,
    next_node: &RwSignal<u32>,
    next_edge: &RwSignal<u32>,
    next_group: &RwSignal<u32>,
    doc: FlowDocument,
) {
    title.set(doc.title);
    nodes.set(doc.nodes.clone());
    edges.set(doc.edges.clone());
    groups.set(doc.groups.clone());
    selected.set(doc.nodes.first().map(|n| Selection::Node(n.id)));
    next_node.set(doc.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1);
    next_edge.set(doc.edges.iter().map(|e| e.id).max().unwrap_or(0) + 1);
    next_group.set(doc.groups.iter().map(|g| g.id).max().unwrap_or(0) + 1);
}

/// Persists the current document in the workspace database (card 64). Outside the
/// Tauri shell it falls back to legacy localStorage so browser preview keeps working.
fn persist_document(
    m: crate::app::AppModel,
    title: &RwSignal<String>,
    nodes: &RwSignal<Vec<FlowNode>>,
    edges: &RwSignal<Vec<FlowEdge>>,
    groups: &RwSignal<Vec<FlowGroup>>,
    saved: &RwSignal<bool>,
) {
    let document = FlowDocument {
        title: title.get(),
        nodes: nodes.get(),
        edges: edges.get(),
        groups: groups.get(),
    };
    if !crate::ipc::is_tauri() {
        saved.set(save_legacy(&document));
        return;
    }
    let FlowDocument {
        title,
        nodes,
        edges,
        groups,
    } = document;
    let Ok(raw) = serde_json::to_string(&FlowPayload {
        nodes,
        edges,
        groups,
    }) else {
        set_status(m, "could not serialize the flow chart");
        return;
    };
    let saved_signal = *saved; // RwSignal is Copy — the async block needs an owned handle
    spawn_local(async move {
        match crate::ipc::save_flow_chart(title, Some(raw)).await {
            Ok(_) => {
                saved_signal.set(true);
                set_status(m, "Flow chart saved")
            }
            Err(e) => set_status(m, format!("could not save the flow chart: {e}")),
        }
    });
}
fn edge_geometry(edge: &FlowEdge, nodes: &[FlowNode]) -> Option<(String, f64, f64)> {
    let from = nodes.iter().find(|n| n.id == edge.from)?;
    let to = nodes.iter().find(|n| n.id == edge.to)?;
    let (x1, y1) = (from.x + 210., from.y + 54.);
    let (x2, y2) = (to.x, to.y + 54.);
    let d = if edge.route == "orthogonal" {
        let mid = (x1 + x2) / 2.;
        format!("M {x1} {y1} L {mid} {y1} L {mid} {y2} L {x2} {y2}")
    } else {
        let bend = ((x2 - x1).abs() * 0.48).max(55.);
        format!(
            "M {x1} {y1} C {} {y1}, {} {y2}, {x2} {y2}",
            x1 + bend,
            x2 - bend
        )
    };
    Some((d, (x1 + x2) / 2., (y1 + y2) / 2.))
}

pub fn FlowchartArea(m: crate::app::AppModel) -> impl IntoView {
    let title = RwSignal::new(String::new());
    let nodes = RwSignal::new(Vec::new());
    let edges = RwSignal::new(Vec::new());
    let groups = RwSignal::new(Vec::new());
    let selected = RwSignal::new(None::<Selection>);
    let tool = RwSignal::new(Tool::Select);
    let connect_from = RwSignal::new(None::<u32>);
    let drag = RwSignal::new(None::<DragState>);
    let zoom = RwSignal::new(0.82_f64);
    let grid = RwSignal::new(true);
    let saved = RwSignal::new(false);
    let next_node = RwSignal::new(1u32);
    let next_edge = RwSignal::new(1u32);
    let next_group = RwSignal::new(1u32);

    // Load the persisted document on mount (card 64): workspace database first,
    // one-time migration of a legacy localStorage document, demo as fallback.
    {
        let m_load = m.clone();
        let load_title = title;
        let load_nodes = nodes;
        let load_edges = edges;
        let load_groups = groups;
        let load_selected = selected;
        let load_next_node = next_node;
        let load_next_edge = next_edge;
        let load_next_group = next_group;
        spawn_local(async move {
            let apply = move |doc: FlowDocument| {
                apply_document(
                    &load_title,
                    &load_nodes,
                    &load_edges,
                    &load_groups,
                    &load_selected,
                    &load_next_node,
                    &load_next_edge,
                    &load_next_group,
                    doc,
                )
            };
            match crate::ipc::load_flow_chart().await {
                Ok(Some(row)) => {
                    clear_legacy_document();
                    match row
                        .document
                        .as_deref()
                        .and_then(|raw| serde_json::from_str::<FlowPayload>(raw).ok())
                    {
                        Some(payload) => apply(FlowDocument {
                            title: row.title,
                            nodes: payload.nodes,
                            edges: payload.edges,
                            groups: payload.groups,
                        }),
                        None => apply(demo_document()),
                    }
                }
                Ok(None) => {
                    if let Some(legacy) = read_legacy_document() {
                        // One-time migration of a pre-card-64 localStorage document.
                        match crate::ipc::save_flow_chart(
                            legacy.title.clone(),
                            payload_json(&legacy),
                        )
                        .await
                        {
                            Ok(_) => {
                                clear_legacy_document();
                                apply(legacy);
                            }
                            Err(e) => set_status(
                                m_load,
                                format!("could not move the flow chart into this workspace: {e}"),
                            ),
                        }
                    } else {
                        apply(demo_document()); // first-run fallback; persisted on first save
                    }
                }
                Err(_) => {
                    if let Some(legacy) = read_legacy_document() {
                        apply(legacy);
                    } else {
                        apply(demo_document());
                    }
                }
            }
        });
    }
    let add_node = move |kind: &'static str, icon: &'static str, color: &'static str| {
        let id = next_node.get();
        next_node.set(id + 1);
        let offset = ((id.saturating_sub(1) % 4) as f64) * 36.;
        nodes.update(|items| {
            items.push(FlowNode {
                id,
                x: 360. + offset,
                y: 500. + offset,
                title: format!("New {kind}"),
                subtitle: "Describe its role".into(),
                details: "Use the inspector to shape this component.".into(),
                kind: kind.into(),
                color: color.into(),
                icon: icon.into(),
            })
        });
        selected.set(Some(Selection::Node(id)));
        tool.set(Tool::Select);
        saved.set(false);
    };
    let add_group = move |_| {
        let id = next_group.get();
        next_group.set(id + 1);
        groups.update(|items| {
            items.push(FlowGroup {
                id,
                x: 210.,
                y: 485.,
                w: 560.,
                h: 250.,
                title: "NEW SYSTEM BOUNDARY".into(),
                color: "#8c78ff".into(),
            })
        });
        selected.set(Some(Selection::Group(id)));
        saved.set(false);
    };

    view! {
      <main class="flowchart-view">
        <header class="flow-editor-head view-header"><div class="flow-title-block"><span class="eyebrow">"VISUAL SYSTEM DESIGN"</span><h2>"Flow Chart"</h2><p>"Build a diagram from independent components—not from boards or tasks."</p></div></header>
        <div class="flow-document-bar"><label class="flow-document-name"><span><FileText size=14/>"Diagram name"</span><input class="flow-document-input" aria-label="Diagram name" prop:value=move||title.get() on:input=move|e|{title.set(event_target_value(&e));saved.set(false)}/></label><div class="flow-head-actions"><span class="flow-document-stat"><strong>{move||nodes.get().len()}</strong>" nodes · "<strong>{move||edges.get().len()}</strong>" links"</span><button class="btn" type="button" on:click=move |_|persist_document(m.clone(),&title,&nodes,&edges,&groups,&saved)><Save size=15/>{move||if saved.get(){"Saved"}else{"Save"}}</button></div></div>
        <div class="flow-editor-shell">
          <aside class="flow-palette"><header><span class="eyebrow">"COMPONENTS"</span><h3>"Add to canvas"</h3></header><div class="flow-palette-grid">
            <button type="button" on:click=move |_|add_node("Service","◆","#8c78ff")><i class="purple">"◆"</i><span>"Service"</span></button><button type="button" on:click=move |_|add_node("Database","▱","#f4bc5b")><i class="amber">"▱"</i><span>"Database"</span></button><button type="button" on:click=move |_|add_node("Queue","⇢","#ff7f72")><i class="coral">"⇢"</i><span>"Queue"</span></button><button type="button" on:click=move |_|add_node("Worker","⚙","#43c998")><i class="green">"⚙"</i><span>"Worker"</span></button><button type="button" on:click=move |_|add_node("Interface","◫","#35c8dd")><i class="cyan">"◫"</i><span>"Interface"</span></button><button type="button" on:click=move |_|add_node("Cloud","☁","#6fa8ff")><i class="blue">"☁"</i><span>"Cloud"</span></button>
          </div><div class="flow-palette-section"><span>"STRUCTURE"</span><button type="button" on:click=add_group><Plus size=14/>"System group"</button><button type="button" on:click=move |_|add_node("Note","✦","#f4bc5b")><Plus size=14/>"Sticky note"</button></div><div class="flow-help-card"><strong>"Connect mode"</strong><p>"Choose a source node, then a destination. Select mode lets you move and edit components."</p></div></aside>
          <section class="flow-stage-editor" class:no-grid=move||!grid.get() aria-label="Flow chart canvas" on:pointermove=move|event|if let Some(active)=drag.get(){let scale=zoom.get();nodes.update(|items|if let Some(node)=items.iter_mut().find(|n|n.id==active.id){node.x=(active.node_x+(event.client_x()as f64-active.pointer_x)/scale).max(12.);node.y=(active.node_y+(event.client_y()as f64-active.pointer_y)/scale).max(12.)});saved.set(false)} on:pointerup=move |_|drag.set(None) on:pointerleave=move |_|drag.set(None)>
            <div class="flow-canvas-tools"><div class="flow-mode-switch"><button type="button" class:active=move||tool.get()==Tool::Select on:click=move |_|{tool.set(Tool::Select);connect_from.set(None)}><span>"↖"</span>"Select"</button><button type="button" class:active=move||tool.get()==Tool::Connect on:click=move |_|{tool.set(Tool::Connect);connect_from.set(None)}><span>"⌁"</span>"Connect"</button></div><div><button class="icon-btn" type="button" title="Zoom out" on:click=move |_|zoom.update(|v|*v=(*v-0.1).max(0.45))><ZoomOut size=15/></button><span>{move||format!("{}%",(zoom.get()*100.).round())}</span><button class="icon-btn" type="button" title="Zoom in" on:click=move |_|zoom.update(|v|*v=(*v+0.1).min(1.4))><ZoomIn size=15/></button><button class="icon-btn" type="button" title="Toggle grid" class:active=move||grid.get() on:click=move |_|grid.update(|v|*v=!*v)><Grid3X3 size=15/></button></div></div>
            <div class="flow-viewport"><div class="flow-board" style=move||format!("transform:scale({});",zoom.get())>
              {move||groups.get().into_iter().map(|group|{let id=group.id;view!{<button type="button" class="flow-group" class:active=move||selected.get()==Some(Selection::Group(id)) style=format!("left:{}px;top:{}px;width:{}px;height:{}px;--group-color:{}",group.x,group.y,group.w,group.h,group.color) on:click=move|e|{e.stop_propagation();selected.set(Some(Selection::Group(id)))}><span>{group.title}</span></button>}}).collect_view()}
              <svg class="flow-wires" viewBox="0 0 1400 900" preserveAspectRatio="none"><defs><marker id="flow-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M 0 0 L 10 5 L 0 10 z"/></marker></defs>{move||{let all=nodes.get();edges.get().into_iter().filter_map(|edge|edge_geometry(&edge,&all).map(|(d,x,y)|{let id=edge.id;view!{<g class="flow-wire" class:active=move||selected.get()==Some(Selection::Edge(id)) on:click=move|e|{e.stop_propagation();selected.set(Some(Selection::Edge(id)))}><path class="hit" d=d.clone()/><path d=d marker-end="url(#flow-arrow)"/><text x=x y=y>{edge.label}</text></g>}})).collect_view()}}</svg>
              {move || nodes.get().into_iter().map(|node| {
                let id=node.id; let node_x=node.x; let node_y=node.y; let color=node.color.clone();
                view! { <article class="flow-card" class:active=move||selected.get()==Some(Selection::Node(id)) class:connecting=move||connect_from.get()==Some(id) style=format!("left:{node_x}px;top:{node_y}px;--node-color:{color}")
                  on:pointerdown=move |event| { event.stop_propagation(); if tool.get()==Tool::Select { selected.set(Some(Selection::Node(id))); drag.set(Some(DragState{id,pointer_x:event.client_x()as f64,pointer_y:event.client_y()as f64,node_x,node_y})); } }
                  on:click=move |event| { event.stop_propagation(); if tool.get()==Tool::Connect { if let Some(from)=connect_from.get() { if from!=id { let edge_id=next_edge.get(); next_edge.set(edge_id+1); edges.update(|items|items.push(FlowEdge{id:edge_id,from,to:id,label:"flow".into(),route:"curve".into()})); selected.set(Some(Selection::Edge(edge_id))); connect_from.set(None); tool.set(Tool::Select); saved.set(false); } } else { connect_from.set(Some(id)); selected.set(Some(Selection::Node(id))); } } else { selected.set(Some(Selection::Node(id))); } }>
                  <span class="flow-port input"></span><div class="flow-card-icon">{node.icon}</div><div><span>{node.kind}</span><strong>{node.title}</strong><small>{node.subtitle}</small></div><span class="flow-port output"></span>
                </article> }
              }).collect_view()}
            </div></div><div class="flow-minimap"><div>{move||nodes.get().into_iter().map(|n|view!{<i style=format!("left:{}%;top:{}%;background:{}",n.x/14.,n.y/9.,n.color)></i>}).collect_view()}</div><span>"OVERVIEW"</span></div><footer class="flow-status"><span><i class="online"></i>{move||if connect_from.get().is_some(){"Choose a destination node"}else{"Diagram ready"}}</span><span>"Drag nodes · select links · saved with this workspace"</span></footer>
          </section>
          <aside class="flow-inspector"><header><span class="eyebrow">"INSPECTOR"</span><h3>{move||match selected.get(){Some(Selection::Node(_))=>"Component",Some(Selection::Edge(_))=>"Connection",Some(Selection::Group(_))=>"Group",None=>"Nothing selected"}}</h3></header>{move||match selected.get(){
            Some(Selection::Node(id))=>nodes.get().into_iter().find(|n|n.id==id).map(|node|view!{<div class="flow-inspector-form"><label><span>"Title"</span><input aria-label="Node title" prop:value=node.title on:input=move|e|{let value=event_target_value(&e);nodes.update(|items|if let Some(n)=items.iter_mut().find(|n|n.id==id){n.title=value});saved.set(false)}/></label><label><span>"Subtitle"</span><input aria-label="Node subtitle" prop:value=node.subtitle on:input=move|e|{let value=event_target_value(&e);nodes.update(|items|if let Some(n)=items.iter_mut().find(|n|n.id==id){n.subtitle=value});saved.set(false)}/></label><label><span>"Details"</span><textarea aria-label="Node details" prop:value=node.details on:input=move|e|{let value=event_target_value(&e);nodes.update(|items|if let Some(n)=items.iter_mut().find(|n|n.id==id){n.details=value});saved.set(false)}/></label><label><span>"Accent"</span><input aria-label="Node color" type="color" prop:value=node.color on:input=move|e|{let value=event_target_value(&e);nodes.update(|items|if let Some(n)=items.iter_mut().find(|n|n.id==id){n.color=value});saved.set(false)}/></label><div class="flow-inspector-actions"><button class="btn" type="button" on:click=move |_|if let Some(source)=nodes.get().into_iter().find(|n|n.id==id){let new_id=next_node.get();next_node.set(new_id+1);let mut copy=source;copy.id=new_id;copy.x+=36.;copy.y+=36.;copy.title=format!("{} copy",copy.title);nodes.update(|items|items.push(copy));selected.set(Some(Selection::Node(new_id)));saved.set(false)}><Copy size=14/>"Duplicate"</button><button class="btn danger" type="button" on:click=move |_|{nodes.update(|items|items.retain(|n|n.id!=id));edges.update(|items|items.retain(|e|e.from!=id&&e.to!=id));selected.set(None);saved.set(false)}><Trash2 size=14/>"Delete"</button></div></div>}.into_any()).unwrap_or_else(||view!{<div class="flow-inspector-empty">"Component no longer exists."</div>}.into_any()),
            Some(Selection::Edge(id))=>edges.get().into_iter().find(|e|e.id==id).map(|edge|view!{<div class="flow-inspector-form"><div class="flow-inspector-summary"><span>"CONNECTION"</span><strong>{format!("Node {} → Node {}",edge.from,edge.to)}</strong></div><label><span>"Label"</span><input aria-label="Connection label" prop:value=edge.label on:input=move|e|{let value=event_target_value(&e);edges.update(|items|if let Some(x)=items.iter_mut().find(|x|x.id==id){x.label=value});saved.set(false)}/></label><label><span>"Route"</span><select aria-label="Connection route" prop:value=edge.route on:change=move|e|{let value=event_target_value(&e);edges.update(|items|if let Some(x)=items.iter_mut().find(|x|x.id==id){x.route=value});saved.set(false)}><option value="curve">"Smooth curve"</option><option value="orthogonal">"Orthogonal"</option></select></label><button class="btn danger" type="button" on:click=move |_|{edges.update(|items|items.retain(|e|e.id!=id));selected.set(None);saved.set(false)}><Trash2 size=14/>"Delete connection"</button></div>}.into_any()).unwrap_or_else(||view!{<div class="flow-inspector-empty">"Connection no longer exists."</div>}.into_any()),
            Some(Selection::Group(id))=>groups.get().into_iter().find(|g|g.id==id).map(|group|view!{<div class="flow-inspector-form"><label><span>"Group name"</span><input aria-label="Group title" prop:value=group.title on:input=move|e|{let value=event_target_value(&e);groups.update(|items|if let Some(x)=items.iter_mut().find(|x|x.id==id){x.title=value});saved.set(false)}/></label><label><span>"Accent"</span><input aria-label="Group color" type="color" prop:value=group.color on:input=move|e|{let value=event_target_value(&e);groups.update(|items|if let Some(x)=items.iter_mut().find(|x|x.id==id){x.color=value});saved.set(false)}/></label><div class="flow-inspector-summary"><span>"SYSTEM BOUNDARY"</span><strong>"Arrange related components inside this region."</strong></div><button class="btn danger" type="button" on:click=move |_|{groups.update(|items|items.retain(|g|g.id!=id));selected.set(None);saved.set(false)}><Trash2 size=14/>"Delete group"</button></div>}.into_any()).unwrap_or_else(||view!{<div class="flow-inspector-empty">"Group no longer exists."</div>}.into_any()),
            None=>view!{<div class="flow-inspector-empty"><Minus size=20/><strong>"Select something"</strong><p>"Choose a component, connection, or group to edit it."</p></div>}.into_any()}}
          </aside>
        </div>
      </main>
    }
}
