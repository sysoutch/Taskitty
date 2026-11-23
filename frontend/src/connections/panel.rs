//! Right-hand panel of the Connections view: what the selected node is,
//! everything it connects to (grouped by relation), actions, and the legend.

use leptos::prelude::*;
use lucide_leptos::{ExternalLink, Funnel, Info, Kanban, MousePointerClick};
use taskitty_model::{EdgeKind, NodeKind, TaskState};
use wasm_bindgen_futures::spawn_local;

use super::canvas::{center_on, kind_icon};
use super::{Cx, Neighbours};

/// How a neighbour relates to the selected node, read from the selected
/// node's side (`outgoing`: the selected node is the edge's `from` end).
pub fn relation_label(kind: EdgeKind, outgoing: bool, selected_is_task: bool) -> &'static str {
    match (kind, outgoing) {
        (EdgeKind::Ref, true) => "Mentions",
        (EdgeKind::Ref, false) => "Mentioned in",
        (EdgeKind::Blocks, true) => "Blocks",
        (EdgeKind::Blocks, false) => "Blocked by",
        (EdgeKind::Parent, true) => "Parent of",
        (EdgeKind::Parent, false) => "Child of",
        (EdgeKind::FollowUp, true) => "Follow-up of",
        (EdgeKind::FollowUp, false) => "Follow-ups",
        (EdgeKind::Related, _) => "Related",
        _ if !selected_is_task => "Tasks",
        (EdgeKind::Tag, _) => "Tags",
        (EdgeKind::Milestone, _) => "Milestones",
        (EdgeKind::Member, _) => "People",
        (EdgeKind::Board, _) => "Board",
    }
}

/// Group order in the panel: blockers first, hubs last.
const GROUP_ORDER: [&str; 14] = [
    "Blocked by", "Blocks", "Child of", "Parent of", "Related", "Follow-up of", "Follow-ups", "Mentions", "Mentioned in",
    "Tasks", "Tags", "Milestones", "People", "Board",
];

/// Opens the task editor over the graph (closing it reloads the graph).
pub fn open_task(cx: Cx, id: i64) {
    let m = cx.m;
    spawn_local(async move { crate::app::reopen_editor(m, id).await });
}

fn state_text(state: Option<TaskState>) -> &'static str {
    match state {
        Some(TaskState::Doing) => "Doing",
        Some(TaskState::OnHold) => "On hold",
        Some(TaskState::Done) => "Done",
        _ => "To do",
    }
}

fn kind_text(kind: NodeKind) -> &'static str {
    match kind {
        NodeKind::Task => "Task",
        NodeKind::Tag => "Tag",
        NodeKind::Milestone => "Milestone",
        NodeKind::Member => "Person",
        NodeKind::Board => "Board",
    }
}

fn details(cx: Cx, key: String, neighbour_map: Memo<Neighbours>) -> AnyView {
    let Some(node) = cx.node(&key) else { return legend_intro().into_any() };
    let is_task = node.kind == NodeKind::Task;
    let mut groups: Vec<(&'static str, Vec<(String, String, NodeKind)>)> = Vec::new();
    neighbour_map.with_untracked(|n| {
        for (other, kind, outgoing) in n.get(&key).cloned().unwrap_or_default() {
            let label = relation_label(kind, outgoing, is_task);
            let Some(o) = cx.node(&other) else { continue };
            let text = if o.kind == NodeKind::Task { format!("#{} {}", o.ref_id, o.label) } else { o.label.clone() };
            match groups.iter_mut().find(|(l, _)| *l == label) {
                Some((_, list)) => { if !list.iter().any(|(k, _, _)| *k == other) { list.push((other, text, o.kind)); } }
                None => groups.push((label, vec![(other, text, o.kind)])),
            }
        }
    });
    groups.sort_by_key(|(label, _)| GROUP_ORDER.iter().position(|g| g == label).unwrap_or(GROUP_ORDER.len()));
    let total: usize = groups.iter().map(|(_, l)| l.len()).sum();
    let id = node.ref_id;
    let actions = match node.kind {
        NodeKind::Task => view! {
            <div class="cx-actions">
                <button class="btn primary" type="button" on:click=move |_| open_task(cx, id)><ExternalLink size=15 />"Open task"</button>
                <button class="btn quiet" type="button" on:click=move |_| { let m = cx.m; spawn_local(async move { crate::app::navigate_tk_ref(m, crate::app::TkRef::Task(id)).await }); }>
                    <Kanban size=15 />"Show on board"
                </button>
            </div>
        }.into_any(),
        NodeKind::Tag => view! {
            <div class="cx-actions">
                <button class="btn quiet" type="button" on:click=move |_| cx.m.connections_filter.update(|f| f.tag_ids = vec![id])><Funnel size=15 />"Only tasks with this tag"</button>
            </div>
        }.into_any(),
        NodeKind::Board => view! {
            <div class="cx-actions">
                <button class="btn quiet" type="button" on:click=move |_| cx.m.connections_filter.update(|f| f.board_ids = vec![id])><Funnel size=15 />"Only this board"</button>
            </div>
        }.into_any(),
        _ => ().into_any(),
    };
    let meta = if is_task {
        let due = node.due.as_deref().map(|d| format!(" · due {}", taskitty_model::day_prefix(d))).unwrap_or_default();
        format!("{} · #{}{due}", state_text(node.state), node.ref_id)
    } else {
        format!("{} · {total} connection{}", kind_text(node.kind), if total == 1 { "" } else { "s" })
    };
    view! {
        <div class="cx-details">
            <div class=format!("cx-details-head {}", super::canvas::kind_class(node.kind))>
                <span class="cx-details-icon">{kind_icon(node.kind, 18)}</span>
                <div><span class="eyebrow">{kind_text(node.kind)}</span><h3>{node.label.clone()}</h3><p class="muted">{meta}</p></div>
            </div>
            {actions}
            {if groups.is_empty() {
                view! { <p class="muted cx-none">"No connections in this view."</p> }.into_any()
            } else {
                groups.into_iter().map(|(label, list)| view! {
                    <section class="cx-group">
                        <h4>{label}<span>{list.len()}</span></h4>
                        <ul>
                            {list.into_iter().map(|(other, text, kind)| {
                                let target = other.clone();
                                view! {
                                    <li><button type="button" class="cx-neighbour" title="Select and centre it"
                                        on:click=move |_| { cx.selected.set(Some(target.clone())); center_on(cx, &target); }>
                                        <span class="cx-ico">{kind_icon(kind, 13)}</span><span>{text}</span>
                                    </button></li>
                                }
                            }).collect_view()}
                        </ul>
                    </section>
                }).collect_view().into_any()
            }}
        </div>
    }
    .into_any()
}

fn legend_intro() -> impl IntoView {
    view! {
        <div class="cx-hint">
            <span class="cx-details-icon"><MousePointerClick size=18 /></span>
            <p>"Click a node to see everything it connects to. Double-click a task to open it. Drag the background to pan, the wheel to zoom, and drag nodes to tidy up."</p>
        </div>
    }
}

fn legend() -> impl IntoView {
    let edges = [
        ("ref", "Mentions (#tk:task)"),
        ("blocks", "Blocks"),
        ("parent", "Parent of"),
        ("follow-up", "Follow-up of"),
        ("related", "Related"),
        ("hub", "Tag, milestone, person, board"),
    ];
    view! {
        <section class="cx-legend" aria-label="Legend">
            <h4><Info size=14 />"Legend"</h4>
            <ul>
                {edges.into_iter().map(|(class, label)| view! {
                    <li><svg class="cx-swatch" width="34" height="10" aria-hidden="true"><line class=format!("cx-edge {class}") x1="1" y1="5" x2="33" y2="5" /></svg><span>{label}</span></li>
                }).collect_view()}
            </ul>
            <ul class="cx-legend-states">
                <li><span class="cx-dot cx-s-todo"></span>"To do"</li>
                <li><span class="cx-dot cx-s-doing"></span>"Doing"</li>
                <li><span class="cx-dot cx-s-on-hold"></span>"On hold"</li>
                <li><span class="cx-dot cx-s-done"></span>"Done"</li>
            </ul>
        </section>
    }
}

pub fn panel(cx: Cx, neighbour_map: Memo<Neighbours>) -> impl IntoView {
    view! {
        <aside class="cx-panel">
            {move || {
                // Re-render on selection and on graph changes (a reload may change neighbours).
                cx.graph.track();
                match cx.selected.get() {
                    Some(key) => details(cx, key, neighbour_map),
                    None => legend_intro().into_any(),
                }
            }}
            {legend()}
        </aside>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relation_labels_read_from_the_selected_side() {
        assert_eq!(relation_label(EdgeKind::Blocks, true, true), "Blocks");
        assert_eq!(relation_label(EdgeKind::Blocks, false, true), "Blocked by");
        assert_eq!(relation_label(EdgeKind::Parent, false, true), "Child of");
        assert_eq!(relation_label(EdgeKind::FollowUp, false, true), "Follow-ups");
        assert_eq!(relation_label(EdgeKind::Ref, false, true), "Mentioned in");
        assert_eq!(relation_label(EdgeKind::Tag, true, true), "Tags");
        assert_eq!(relation_label(EdgeKind::Tag, false, false), "Tasks");
        assert_eq!(relation_label(EdgeKind::Member, true, true), "People");
    }

    #[test]
    fn every_label_has_a_group_position() {
        for kind in [EdgeKind::Ref, EdgeKind::Blocks, EdgeKind::Related, EdgeKind::Parent, EdgeKind::FollowUp, EdgeKind::Tag, EdgeKind::Milestone, EdgeKind::Member, EdgeKind::Board] {
            for outgoing in [true, false] {
                for is_task in [true, false] {
                    let label = relation_label(kind, outgoing, is_task);
                    assert!(GROUP_ORDER.contains(&label), "{label}");
                }
            }
        }
    }
}
