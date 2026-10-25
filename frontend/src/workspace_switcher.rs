//! Sidebar workspace switcher (card 304): one card shows the active workspace;
//! its popover combines search, the workspace-group filter (card 171) and
//! grouped workspace rows with favourites first. Replaces the stacked group
//! dropdown + native `<select>`, which truncated names in the narrow sidebar.

use leptos::prelude::*;
use lucide_leptos::{Check, ChevronDown, Folder, FolderKanban, Network, Search, Star};
use wasm_bindgen::JsCast;

use crate::app::{
    effective_group_filter, switch_to_workspace, workspace_group_picker_entries, workspace_select_groups,
    workspaces_for_group_filter, AppModel, MainView,
};
use crate::ipc::{WorkspaceEntry, WorkspaceGroup};

/// Fallback avatar colours for workspaces without a coloured group.
const AVATAR_COLORS: [&str; 8] = ["#f97316", "#8b5cf6", "#06b6d4", "#22c55e", "#ec4899", "#eab308", "#3b82f6", "#ef4444"];

/// Up to two initials ("Taskitty Server" → "TS", "wheres_the_sock" → "WT").
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split(|c: char| c.is_whitespace() || c == '_' || c == '-').filter(|w| !w.is_empty()).collect();
    let mut out: String = words.iter().take(2).filter_map(|w| w.chars().next()).collect();
    if out.chars().count() < 2 {
        out = name.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
    }
    out.to_uppercase()
}

/// The workspace's group colour, else a stable colour derived from its path.
pub fn avatar_color(entry: &WorkspaceEntry, groups: &[WorkspaceGroup]) -> String {
    entry
        .group_id
        .and_then(|id| groups.iter().find(|g| g.id == id))
        .and_then(|g| g.color.clone())
        .unwrap_or_else(|| {
            let hash = entry.path.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
            AVATAR_COLORS[hash as usize % AVATAR_COLORS.len()].to_string()
        })
}

/// Workspaces whose name, alias or group path contains `query` (case-insensitive).
pub fn search_workspaces(list: &[WorkspaceEntry], groups: &[WorkspaceGroup], query: &str) -> Vec<WorkspaceEntry> {
    let q = query.trim().to_lowercase();
    let mut hits: Vec<WorkspaceEntry> = list
        .iter()
        .filter(|w| {
            q.is_empty()
                || w.name.to_lowercase().contains(&q)
                || w.alias.to_lowercase().contains(&q)
                || w.group_id.is_some_and(|g| crate::workspace::group_path(groups, g).to_lowercase().contains(&q))
        })
        .cloned()
        .collect();
    hits.sort_by(|a, b| b.favorite.cmp(&a.favorite).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    hits
}

fn close(details: &web_sys::Element) {
    let _ = details.remove_attribute("open");
}

/// Moves keyboard focus between the popover's rows (Up/Down) and back to the
/// search field from the first row.
fn move_focus(from: &web_sys::Element, forward: bool) {
    let Some(menu) = from.closest(".ws-switcher-menu").ok().flatten() else { return };
    let Ok(rows) = menu.query_selector_all(".ws-switcher-row") else { return };
    let items: Vec<web_sys::HtmlElement> = (0..rows.length()).filter_map(|i| rows.item(i)?.dyn_into::<web_sys::HtmlElement>().ok()).collect();
    let current = items.iter().position(|r| r.is_same_node(Some(from)));
    let next = match (current, forward) {
        (None, true) => items.first(),
        (Some(i), true) => items.get(i + 1),
        (Some(0), false) | (None, false) => None,
        (Some(i), false) => items.get(i - 1),
    };
    match next {
        Some(row) => { let _ = row.focus(); }
        None if !forward => {
            if let Some(input) = menu.query_selector(".ws-switcher-search input").ok().flatten().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
                let _ = input.focus();
            }
        }
        None => {}
    }
}

fn workspace_row(m: AppModel, entry: WorkspaceEntry, groups: Vec<WorkspaceGroup>, show_group: bool) -> AnyView {
    let color = avatar_color(&entry, &groups);
    let subtitle = if show_group {
        entry.group_id.map(|g| crate::workspace::group_path(&groups, g)).filter(|p| !p.is_empty()).unwrap_or_else(|| "Ungrouped".into())
    } else if entry.online_cache {
        "Shared online workspace".into()
    } else {
        String::new()
    };
    let path = entry.path.clone();
    let star_path = entry.path.clone();
    let active = entry.active;
    let favorite = entry.favorite;
    view! {
        <button class="ws-switcher-row" class:active=active type="button" role="option" aria-selected=if active { "true" } else { "false" } title=entry.path.clone()
            on:click=move |ev| {
                if let Some(details) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).and_then(|el| el.closest("details.ws-switcher").ok().flatten()) {
                    close(&details);
                }
                if !active {
                    let path = path.clone();
                    leptos::task::spawn_local(async move { switch_to_workspace(m, path).await });
                }
            }
            on:keydown=move |ev: web_sys::KeyboardEvent| {
                let Some(el) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
                match ev.key().as_str() {
                    "ArrowDown" => { ev.prevent_default(); move_focus(&el, true); }
                    "ArrowUp" => { ev.prevent_default(); move_focus(&el, false); }
                    _ => {}
                }
            }>
            <span class="ws-avatar" style=format!("--ws-color:{color}") aria-hidden="true">{initials(&entry.name)}</span>
            <span class="ws-switcher-row-copy">
                <strong>{entry.name.clone()}</strong>
                {(!subtitle.is_empty()).then(|| view! { <small>{subtitle}</small> })}
            </span>
            {entry.online_cache.then(|| view! { <span class="ws-switcher-badge" title="Shared online workspace"><Network size=13 /></span> })}
            <span class="ws-switcher-star" class:on=favorite role="button" tabindex="-1" title=if favorite { "Remove from favourites" } else { "Add to favourites" }
                on:click=move |ev| {
                    ev.stop_propagation();
                    let path = star_path.clone();
                    leptos::task::spawn_local(async move {
                        match crate::ipc::toggle_workspace_favorite(path).await {
                            Ok(_) => crate::app::refresh_workspaces(m).await,
                            Err(e) => crate::app::set_status(m, format!("could not update favourite: {e}")),
                        }
                    });
                }><Star size=13 /></span>
            {active.then(|| view! { <span class="ws-switcher-check" aria-label="Active workspace"><Check size=15 /></span> })}
        </button>
    }
    .into_any()
}

/// The sidebar workspace switcher. `group_filter` is the session-local
/// workspace-group filter (card 171).
pub fn workspace_switcher(m: AppModel, group_filter: RwSignal<Option<i64>>) -> impl IntoView {
    let query = RwSignal::new(String::new());
    view! {
        <details class="ws-switcher dismiss-on-outside"
            on:toggle=move |ev| {
                let Some(details) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
                if details.has_attribute("open") {
                    query.set(String::new());
                    if let Some(input) = details.query_selector(".ws-switcher-search input").ok().flatten().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
                        let _ = input.focus();
                    }
                }
            }
            on:keydown=move |ev: web_sys::KeyboardEvent| {
                if ev.key() == "Escape" {
                    if let Some(details) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
                        close(&details);
                        if let Some(summary) = details.query_selector("summary").ok().flatten().and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
                            let _ = summary.focus();
                        }
                    }
                }
            }>
            <summary class="ws-switcher-current" title="Switch workspace" aria-label="Switch workspace">
                {move || {
                    let groups = m.workspace_groups.get();
                    match m.workspaces.get().into_iter().find(|w| w.active) {
                        Some(active) => {
                            let color = avatar_color(&active, &groups);
                            let place = active.group_id.map(|g| crate::workspace::group_path(&groups, g)).filter(|p| !p.is_empty()).unwrap_or_else(|| "Workspace".into());
                            view! {
                                <span class="ws-avatar" style=format!("--ws-color:{color}") aria-hidden="true">{initials(&active.name)}</span>
                                <span class="ws-switcher-copy"><small>{place}</small><strong>{active.name.clone()}</strong></span>
                                {active.online_cache.then(|| view! { <span class="ws-switcher-badge" title="Shared online workspace"><Network size=13 /></span> })}
                            }.into_any()
                        }
                        None => view! { <span class="ws-switcher-copy"><small>"Workspace"</small><strong>"Choose a workspace"</strong></span> }.into_any(),
                    }
                }}
                <span class="ws-switcher-chevron" aria-hidden="true"><ChevronDown size=15 /></span>
            </summary>
            <div class="ws-switcher-menu" role="dialog" aria-label="Workspaces">
                <label class="ws-switcher-search"><Search size=14 />
                    <input type="search" placeholder="Find a workspace…" aria-label="Find a workspace" prop:value=move || query.get()
                        on:input=move |ev| query.set(crate::app::event_target_value(&ev))
                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                            let Some(el) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
                            match ev.key().as_str() {
                                "ArrowDown" => { ev.prevent_default(); move_focus(&el, true); }
                                // Enter opens the first match.
                                "Enter" => {
                                    ev.prevent_default();
                                    if let Some(first) = el.closest(".ws-switcher-menu").ok().flatten().and_then(|menu| menu.query_selector(".ws-switcher-row").ok().flatten()).and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
                                        first.click();
                                    }
                                }
                                _ => {}
                            }
                        } />
                </label>
                {move || {
                    let groups = m.workspace_groups.get();
                    if groups.is_empty() || !query.get().trim().is_empty() {
                        return view! {}.into_any();
                    }
                    let current = effective_group_filter(&groups, group_filter.get());
                    view! {
                        <div class="ws-switcher-groups" role="group" aria-label="Filter by workspace group">
                            <button type="button" class="chip" class:active=current.is_none() on:click=move |_| group_filter.set(None)><FolderKanban size=12 />"All"</button>
                            {workspace_group_picker_entries(&groups).into_iter().map(|(group, depth)| {
                                let id = group.id;
                                let style = format!("--ws-color:{}", group.color.clone().unwrap_or_else(|| "var(--accent)".into()));
                                let mark = match group.icon.clone() {
                                    Some(icon) => view! { <span class="ws-switcher-group-mark">{icon}</span> }.into_any(),
                                    None => view! { <span class="ws-switcher-group-mark"><Folder size=12 /></span> }.into_any(),
                                };
                                let name = if depth > 0 { format!("{}{}", "· ".repeat(depth), group.name) } else { group.name.clone() };
                                view! { <button type="button" class="chip" class:active=current == Some(id) style=style title=crate::workspace::group_path(&groups, id) on:click=move |_| group_filter.set(Some(id))>{mark}{name}</button> }
                            }).collect::<Vec<_>>()}
                        </div>
                    }.into_any()
                }}
                <div class="ws-switcher-list" role="listbox" aria-label="Workspaces">
                    {move || {
                        let list = m.workspaces.get();
                        let groups = m.workspace_groups.get();
                        let q = query.get();
                        if !q.trim().is_empty() {
                            let hits = search_workspaces(&list, &groups, &q);
                            if hits.is_empty() {
                                return view! { <p class="ws-switcher-empty">"No workspace matches."</p> }.into_any();
                            }
                            return hits.into_iter().map(|w| workspace_row(m, w, groups.clone(), true)).collect::<Vec<_>>().into_any();
                        }
                        let filtered = workspaces_for_group_filter(&list, &groups, effective_group_filter(&groups, group_filter.get()));
                        let favorites: Vec<WorkspaceEntry> = filtered.iter().filter(|w| w.favorite).cloned().collect();
                        let rest: Vec<WorkspaceEntry> = filtered.into_iter().filter(|w| !w.favorite).collect();
                        let mut sections: Vec<AnyView> = Vec::new();
                        if !favorites.is_empty() {
                            let rows = favorites.into_iter().map(|w| workspace_row(m, w, groups.clone(), true)).collect::<Vec<_>>();
                            sections.push(view! { <section class="ws-switcher-section"><h5><Star size=11 />"Favourites"</h5>{rows}</section> }.into_any());
                        }
                        for (label, entries) in workspace_select_groups(rest, &groups) {
                            let rows = entries.into_iter().map(|w| workspace_row(m, w, groups.clone(), false)).collect::<Vec<_>>();
                            sections.push(view! { <section class="ws-switcher-section"><h5><Folder size=11 />{label}</h5>{rows}</section> }.into_any());
                        }
                        if sections.is_empty() {
                            return view! { <p class="ws-switcher-empty">"No workspaces in this group."</p> }.into_any();
                        }
                        sections.into_any()
                    }}
                </div>
                <footer class="ws-switcher-foot">
                    <button class="btn quiet" type="button" on:click=move |ev| {
                        if let Some(details) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).and_then(|el| el.closest("details.ws-switcher").ok().flatten()) {
                            close(&details);
                        }
                        m.active_view.set(MainView::Workspaces);
                    }><FolderKanban size=14 />"Manage workspaces"</button>
                    <span class="ws-switcher-count">{move || format!("{} total", m.workspaces.get().len())}</span>
                </footer>
            </div>
        </details>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(name: &str, group: Option<i64>, favorite: bool) -> WorkspaceEntry {
        WorkspaceEntry {
            name: name.into(),
            path: format!("C:/db/{name}.sqlite"),
            alias: name.to_lowercase(),
            active: false,
            default: false,
            group_id: group,
            favorite,
            online_cache: false,
            project_dir: None,
        }
    }

    #[test]
    fn initials_use_words_or_leading_letters() {
        assert_eq!(initials("Taskitty Server"), "TS");
        assert_eq!(initials("wheres_the_sock"), "WT");
        assert_eq!(initials("General"), "GE");
        assert_eq!(initials("x"), "X");
    }

    #[test]
    fn search_matches_name_and_alias_with_favourites_first() {
        let list = vec![ws("Spyro_Recomp", None, false), ws("Taskitty", None, false), ws("Taskitty_Go", None, true)];
        let names: Vec<String> = search_workspaces(&list, &[], "TASK").into_iter().map(|w| w.name).collect();
        assert_eq!(names, vec!["Taskitty_Go", "Taskitty"]);
        assert!(search_workspaces(&list, &[], "nothing").is_empty());
    }

    #[test]
    fn avatar_colour_is_stable_per_path() {
        let a = ws("One", None, false);
        assert_eq!(avatar_color(&a, &[]), avatar_color(&a.clone(), &[]));
    }
}
