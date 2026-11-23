//! The Connections filter: what the graph shows, remembered per workspace,
//! and the sidebar that edits it (boards, tags, node kinds, done tasks).

use leptos::prelude::*;
use lucide_leptos::{Check, CircleCheck, Link2, Milestone, RotateCcw, SquareKanban, Tag, User};
use taskitty_model::{GraphFilter, NodeKind};

use crate::app::AppModel;

/// localStorage key of the saved filter for one workspace (see [`workspace_identity`]).
pub fn storage_key(workspace: &str) -> String {
    format!("taskitty.connections.filter.{workspace}")
}

/// Which workspace a saved filter belongs to: the stable alias (survives
/// renames), else the database path. Display names are not unique, so they are
/// never used; with no active workspace known yet (the list is still loading)
/// there is no identity and nothing is read or saved.
pub fn workspace_identity(active: Option<(&str, &str)>) -> Option<String> {
    match active {
        Some((alias, _)) if !alias.is_empty() => Some(alias.to_string()),
        Some((_, path)) if !path.is_empty() => Some(path.to_string()),
        _ => None,
    }
}

/// The filter without boards that no longer exist, or `None` when nothing
/// changes. With `known` empty (boards not loaded yet) nothing is pruned.
pub fn prune_boards(filter: &GraphFilter, known: &[i64]) -> Option<GraphFilter> {
    if known.is_empty() || filter.board_ids.iter().all(|id| known.contains(id)) {
        return None;
    }
    let mut pruned = filter.clone();
    pruned.board_ids.retain(|id| known.contains(id));
    Some(pruned)
}

/// The saved filter, or the default: the current board (`current_board`, 0 =
/// none) with done tasks hidden. The node cap is never restored from storage.
pub fn restore_filter(saved: Option<&str>, current_board: i64) -> GraphFilter {
    let fallback = || GraphFilter {
        board_ids: if current_board > 0 { vec![current_board] } else { vec![] },
        hide_done: true,
        ..Default::default()
    };
    let mut filter = saved.and_then(|raw| serde_json::from_str::<GraphFilter>(raw).ok()).unwrap_or_else(fallback);
    filter.max_nodes = None;
    filter
}

/// Shows or hides one hub kind. An empty kind list means "everything", so the
/// first toggle starts from the full set. Tasks are always shown.
pub fn toggle_kind(filter: &mut GraphFilter, kind: NodeKind) {
    if kind == NodeKind::Task {
        return;
    }
    if filter.node_kinds.is_empty() {
        filter.node_kinds = NodeKind::ALL.to_vec();
    }
    if let Some(i) = filter.node_kinds.iter().position(|k| *k == kind) {
        filter.node_kinds.remove(i);
    } else {
        filter.node_kinds.push(kind);
    }
    if !filter.node_kinds.contains(&NodeKind::Task) {
        filter.node_kinds.push(NodeKind::Task);
    }
}

/// Tags offered in the sidebar: every live tag of the shown boards (all
/// boards when none is picked), by name. Read from the tag table, not the
/// capped graph, so tags on less-connected tasks stay selectable.
pub fn tag_options(tags: &[taskitty_model::Tag], board_ids: &[i64]) -> Vec<taskitty_model::Tag> {
    let mut out: Vec<taskitty_model::Tag> = tags.iter().filter(|t| board_ids.is_empty() || board_ids.contains(&t.board_id)).cloned().collect();
    out.sort_by_key(|t| (t.name.to_lowercase(), t.id));
    out
}

pub fn toggle_id(ids: &mut Vec<i64>, id: i64) {
    if let Some(i) = ids.iter().position(|x| *x == id) {
        ids.remove(i);
    } else {
        ids.push(id);
    }
}

fn kind_toggle(m: AppModel, kind: NodeKind, label: &'static str, icon: AnyView) -> impl IntoView {
    view! {
        <button type="button" class="cx-toggle" role="switch" aria-label=format!("Show {label}")
            aria-checked=move || m.connections_filter.with(|f| f.includes(kind)).to_string()
            class:on=move || m.connections_filter.with(|f| f.includes(kind))
            on:click=move |_| m.connections_filter.update(|f| toggle_kind(f, kind))>
            <span class="cx-toggle-icon">{icon}</span><span>{label}</span><span class="cx-switch" aria-hidden="true"></span>
        </button>
    }
}

/// Sidebar content while the Connections view is open.
pub fn sidebar(m: AppModel) -> impl IntoView {
    let boards_all = move || m.connections_filter.with(|f| f.board_ids.is_empty());
    view! {
        <div class="cx-sidebar">
            <div class="sidebar-section-title"><span>"Boards"</span>
                <span>{move || m.connections_filter.with(|f| if f.board_ids.is_empty() { "all".to_string() } else { f.board_ids.len().to_string() })}</span>
            </div>
            <div class="cx-board-list" role="listbox" aria-multiselectable="true" aria-label="Boards in the graph">
                <button type="button" class="cx-board-row" role="option" aria-label="All boards" class:active=boards_all aria-selected=move || boards_all().to_string()
                    on:click=move |_| m.connections_filter.update(|f| f.board_ids.clear())>
                    <span class="cx-check">{move || boards_all().then(|| view! { <Check size=13 /> })}</span>
                    <SquareKanban size=15 /><span>"All boards"</span>
                </button>
                {move || m.boards.get().into_iter().map(|b| {
                    let id = b.id;
                    let on = move || m.connections_filter.with(|f| f.board_ids.contains(&id));
                    view! {
                        <button type="button" class="cx-board-row" role="option" aria-label=b.name.clone() class:active=on aria-selected=move || on().to_string()
                            on:click=move |_| m.connections_filter.update(|f| toggle_id(&mut f.board_ids, id))>
                            <span class="cx-check">{move || on().then(|| view! { <Check size=13 /> })}</span>
                            <SquareKanban size=15 /><span class="cx-board-name">{b.name.clone()}</span>
                        </button>
                    }
                }).collect_view()}
            </div>

            <div class="sidebar-section-title"><span>"Tags"</span>
                <span>{move || m.connections_filter.with(|f| if f.tag_ids.is_empty() { "any".to_string() } else { f.tag_ids.len().to_string() })}</span>
            </div>
            <div class="chips cx-tag-chips">
                {move || {
                    let tags = m.connections_tags.get();
                    if tags.is_empty() {
                        return view! { <p class="muted cx-side-empty">"No tags on these boards."</p> }.into_any();
                    }
                    tags.into_iter().map(|t| {
                        let id = t.id;
                        let color = t.color.clone().unwrap_or_else(|| "var(--muted)".into());
                        view! {
                            <button type="button" class="chip" style=format!("--chip-color:{color}")
                                class:active=move || m.connections_filter.with(|f| f.tag_ids.contains(&id))
                                aria-pressed=move || m.connections_filter.with(|f| f.tag_ids.contains(&id)).to_string()
                                on:click=move |_| m.connections_filter.update(|f| toggle_id(&mut f.tag_ids, id))>
                                <span class="chip-dot"></span>{t.name.clone()}
                            </button>
                        }
                    }).collect_view().into_any()
                }}
            </div>

            <div class="sidebar-section-title"><span>"Show"</span></div>
            <div class="cx-toggles">
                {kind_toggle(m, NodeKind::Tag, "Tags", view! { <Tag size=15 /> }.into_any())}
                {kind_toggle(m, NodeKind::Milestone, "Milestones", view! { <Milestone size=15 /> }.into_any())}
                {kind_toggle(m, NodeKind::Member, "People", view! { <User size=15 /> }.into_any())}
                {kind_toggle(m, NodeKind::Board, "Boards", view! { <SquareKanban size=15 /> }.into_any())}
                <button type="button" class="cx-toggle" role="switch" aria-label="Show done tasks"
                    aria-checked=move || (!m.connections_filter.with(|f| f.hide_done)).to_string()
                    class:on=move || !m.connections_filter.with(|f| f.hide_done)
                    on:click=move |_| m.connections_filter.update(|f| f.hide_done = !f.hide_done)>
                    <span class="cx-toggle-icon"><CircleCheck size=15 /></span><span>"Done tasks"</span><span class="cx-switch" aria-hidden="true"></span>
                </button>
            </div>
            <div class="sidebar-section-title"><span>"Focus"</span></div>
            <div class="cx-toggles">
                <button type="button" class="cx-toggle" role="switch" aria-label="Only linked tasks"
                    title="Only tasks that reference or link to another task"
                    aria-checked=move || m.connections_filter.with(|f| f.linked_only).to_string()
                    class:on=move || m.connections_filter.with(|f| f.linked_only)
                    on:click=move |_| m.connections_filter.update(|f| f.linked_only = !f.linked_only)>
                    <span class="cx-toggle-icon"><Link2 size=15 /></span><span>"Only linked tasks"</span><span class="cx-switch" aria-hidden="true"></span>
                </button>
            </div>
            <button type="button" class="btn quiet cx-reset" on:click=move |_| m.connections_filter.set(restore_filter(None, m.selected.get_untracked()))>
                <RotateCcw size=14 />"Reset filter"
            </button>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_falls_back_to_current_board_and_hiding_done() {
        let f = restore_filter(None, 7);
        assert_eq!(f.board_ids, vec![7]);
        assert!(f.hide_done);
        let none_selected = restore_filter(None, 0);
        assert!(none_selected.board_ids.is_empty());
        let broken = restore_filter(Some("{not json"), 3);
        assert_eq!(broken.board_ids, vec![3]);
    }

    #[test]
    fn restore_keeps_a_saved_filter_but_never_the_cap() {
        let saved = r#"{"board_ids":[1,2],"tag_ids":[9],"hide_done":false,"node_kinds":["task","tag"],"max_nodes":5}"#;
        let f = restore_filter(Some(saved), 7);
        assert_eq!(f.board_ids, vec![1, 2]);
        assert_eq!(f.tag_ids, vec![9]);
        assert!(!f.hide_done);
        assert_eq!(f.node_kinds, vec![NodeKind::Task, NodeKind::Tag]);
        assert_eq!(f.max_nodes, None);
    }

    #[test]
    fn toggling_a_hub_kind_starts_from_all_kinds() {
        let mut f = GraphFilter::default();
        toggle_kind(&mut f, NodeKind::Member);
        assert!(!f.includes(NodeKind::Member));
        assert!(f.includes(NodeKind::Tag));
        toggle_kind(&mut f, NodeKind::Member);
        assert!(f.includes(NodeKind::Member));
        toggle_kind(&mut f, NodeKind::Task);
        assert!(f.includes(NodeKind::Task), "tasks cannot be hidden");
    }

    fn tag(id: i64, board: i64, name: &str) -> taskitty_model::Tag {
        taskitty_model::Tag { id, board_id: board, name: name.into(), ..Default::default() }
    }

    #[test]
    fn tag_options_cover_every_tag_of_the_shown_boards_sorted() {
        let tags = vec![tag(1, 1, "ui"), tag(2, 2, "Web"), tag(3, 1, "Bug"), tag(4, 3, "Other")];
        let names = |o: Vec<taskitty_model::Tag>| o.into_iter().map(|t| t.name).collect::<Vec<_>>();
        assert_eq!(names(tag_options(&tags, &[1, 2])), vec!["Bug", "ui", "Web"]);
        assert_eq!(names(tag_options(&tags, &[])), vec!["Bug", "Other", "ui", "Web"], "no board filter = all boards");
    }

    #[test]
    fn workspace_identity_prefers_alias_then_path_and_waits_for_the_list() {
        assert_eq!(workspace_identity(Some(("ab12", "C:/w.sqlite"))).as_deref(), Some("ab12"));
        assert_eq!(workspace_identity(Some(("", "C:/w.sqlite"))).as_deref(), Some("C:/w.sqlite"));
        // Before the workspace list has loaded there is no identity: nothing is read or saved,
        // so a filter never lands under the placeholder name.
        assert_eq!(workspace_identity(None), None);
        assert_eq!(workspace_identity(Some(("", ""))), None);
    }

    #[test]
    fn deleted_boards_are_pruned_from_a_saved_filter() {
        let f = GraphFilter { board_ids: vec![1, 9], ..Default::default() };
        assert_eq!(prune_boards(&f, &[1, 2]).map(|f| f.board_ids), Some(vec![1]));
        assert_eq!(prune_boards(&f, &[1, 9]), None, "nothing to prune");
        assert_eq!(prune_boards(&f, &[]), None, "boards not loaded yet: keep");
        let gone = GraphFilter { board_ids: vec![9], ..Default::default() };
        assert_eq!(prune_boards(&gone, &[1]).map(|f| f.board_ids), Some(vec![]), "all gone: show all boards");
    }

    #[test]
    fn toggle_id_adds_and_removes() {
        let mut ids = vec![1, 2];
        toggle_id(&mut ids, 2);
        assert_eq!(ids, vec![1]);
        toggle_id(&mut ids, 5);
        assert_eq!(ids, vec![1, 5]);
    }
}
