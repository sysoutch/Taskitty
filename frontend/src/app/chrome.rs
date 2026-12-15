//! Window chrome, the app rail and the sidebar board list.

use super::*;

pub(super) fn WindowChrome(m: AppModel) -> impl IntoView {
    let toggle = move |_| {
        let m2 = m;
        leptos::task::spawn_local(async move {
            match crate::ipc::toggle_window_maximized().await {
                Ok(value) => m2.window_maximized.set(value),
                Err(e) => set_status(m2, format!("could not change window size: {e}")),
            }
        });
    };
    let start_drag = move |event: web_sys::MouseEvent| {
        // `detail == 2` is the second physical press of a double-click. Do
        // not start a native drag for it, otherwise Windows consumes the
        // double-click before the maximize/restore handler sees it.
        if event.detail() >= 2 {
            toggle(event);
            return;
        }
        leptos::task::spawn_local(async move {
            let _ = crate::ipc::start_window_drag().await;
        });
    };
    view! { <header class="window-chrome" on:mousedown=start_drag on:dblclick=toggle>
        <div class="window-title"><span class="window-mark">"T"</span><span>"Taskitty"</span></div>
        <div class="window-controls" on:mousedown=move |ev| ev.stop_propagation()>
            <select class="theme-select" title="Theme" aria-label="Theme" prop:value=move || m.theme.get() on:input=move |ev| { let theme = event_target_value(&ev); if is_known_theme(&theme) { m.theme.set(theme); } } on:change=move |ev| { let theme = event_target_value(&ev); if is_known_theme(&theme) { m.theme.set(theme); } }>{THEME_OPTIONS.iter().map(|(key, label)| view! { <option value=(*key).to_string()>{(*label).to_string()}</option> }).collect_view()}</select><button class="window-control" type="button" title=move || if m.dark_mode.get() { "Switch to light mode" } else { "Switch to dark mode" } aria-label="Toggle dark mode" on:click=move |_| m.dark_mode.update(|d| *d = !*d)>{move || if m.dark_mode.get() { view! { <Sun size=15 /> }.into_any() } else { view! { <Moon size=15 /> }.into_any() }}</button>
            <button class="window-control" type="button" title="Minimize" aria-label="Minimize" on:click=move |_| { leptos::task::spawn_local(async move { let _ = crate::ipc::minimize_window().await; }); }><Minus size=15 /></button>
            <button class="window-control" type="button" title=move || if m.window_maximized.get() { "Restore" } else { "Maximize" } aria-label=move || if m.window_maximized.get() { "Restore" } else { "Maximize" } on:click=toggle>{move || if m.window_maximized.get() { view! { <Copy size=14 /> }.into_any() } else { view! { <Maximize size=14 /> }.into_any() }}</button>
            <button class="window-control close" type="button" title="Close" aria-label="Close" on:click=move |_| { leptos::task::spawn_local(async move { let _ = crate::ipc::close_window().await; }); }><X size=17 /></button>
        </div>
    </header> }
}

/// One nav button in the rail: active state tracks `m.active_view`.
pub(super) fn rail_button(m: AppModel, label: &'static str, short: &'static str, icon: AnyView, target: MainView) -> impl IntoView {
    let label_owned = label.to_string();
    view! {
        <button
            class=move || if m.active_view.get() == target { "rail-btn active" } else { "rail-btn" }
            title=label_owned.clone()
            aria-label=label_owned.clone()
            on:click=move |_| m.active_view.set(target)
        >{icon}<span class="rail-label" aria-hidden="true">{short}</span></button>
    }
}

/// Compact global navigation rail from the generated desktop design.
/// between the workspace areas (Unity's plan / calendar / milestones /
/// progress report tabs); board navigation stays in the workspace sidebar.
pub(super) fn AppRail(m: AppModel) -> impl IntoView {
    // Group chip picked inside the switcher menu; the menu is the only reader.
    let ws_group_filter: RwSignal<Option<i64>> = RwSignal::new(None);
    view! {
        <nav class="app-rail" aria-label="Application">
            <div class="brand-mark" aria-label="Taskitty"><img src={cat_logo_src()} alt="" /></div>
            // The workspace decides what every view below shows, so it sits
            // first in the rail, above the views, on every screen.
            <div class="rail-workspace">
                {crate::workspace_switcher::workspace_switcher(m, ws_group_filter)}
            </div>
            <div class="rail-nav">
                { rail_button(m, "Boards", "Boards", view! { <House size=20 /> }.into_any(), MainView::Boards) }
                { rail_button(m, "Calendar", "Calendar", view! { <CalendarDays size=20 /> }.into_any(), MainView::Calendar) }
                { rail_button(m, "Milestones", "Milestones", view! { <Flag size=20 /> }.into_any(), MainView::Milestones) }
                <span class="rail-sep" aria-hidden="true"></span>
                { rail_button(m, "Mind map", "Mind map", view! { <Network size=20 /> }.into_any(), MainView::MindMap) }
                { rail_button(m, "Flow Chart", "Flow chart", view! { <GitBranch size=20 /> }.into_any(), MainView::Flowchart) }
                { rail_button(m, "Connections", "Links", view! { <lucide_leptos::Waypoints size=20 /> }.into_any(), MainView::Connections) }
                <span class="rail-sep" aria-hidden="true"></span>
                { rail_button(m, "Progress report", "Report", view! { <FileText size=20 /> }.into_any(), MainView::Report) }
                { rail_button(m, "Project Outlook", "Outlook", view! { <TrendingUp size=20 /> }.into_any(), MainView::Outlook) }
                <span class="rail-sep" aria-hidden="true"></span>
                { rail_button(m, "Notes", "Notes", view! { <StickyNote size=20 /> }.into_any(), MainView::Notes) }
                { rail_button(m, "Blog posts", "Blog", view! { <FileText size=20 /> }.into_any(), MainView::Blog) }
                <span class="rail-sep" aria-hidden="true"></span>
                { rail_button(m, "Workspaces", "Workspaces", view! { <FolderKanban size=20 /> }.into_any(), MainView::Workspaces) }
            </div>
            <div class="rail-footer">
                <button class="rail-btn" title="Agent context (USER.md, SOUL.md, project prompt)" aria-label="Agent context" on:click=move |_| { m.agent_interview.set(false); m.agent_context_open.set(true); }><lucide_leptos::Bot size=20 /><span class="rail-label" aria-hidden="true">"Agent"</span></button>
                <button class="rail-btn" title="Settings" aria-label="Settings" on:click=move |_| m.settings_open.set(true)><Settings size=20 /><span class="rail-label" aria-hidden="true">"Settings"</span></button>
                <button class="rail-btn user-avatar" title="Profile" aria-label="Open profile" on:click=move |_| m.profile_open.set(true)>{move || { let n = m.my_member_name.get(); if n.is_empty() { "?".to_string() } else { n.chars().next().unwrap_or('?').to_ascii_uppercase().to_string() } }}</button>
            </div>
        </nav>
    }
}

/// Left column: board list + "new board" input.
pub(super) fn Sidebar(m: AppModel) -> impl IntoView {
    let new_name = RwSignal::new(String::new());
    let note_filter = RwSignal::new(String::new());
    // Card 171: sidebar workspace-group filter (None = all groups). Session-local UI state.
    view! {
        <aside class="sidebar">
            <div class="sidebar-brand"><img class="brand-wordmark" src=move || taskitty_wordmark_src(&m.theme.get(), &m.wordmark.get()) alt="Taskitty" /></div>
            <div class="board-search-only" hidden=move || m.active_view.get() != MainView::Boards>
            <label class="board-search">
                <span aria-hidden="true">{ "⌕" }</span>
                <input type="search" placeholder="Search boards…"
                    prop:value=move || m.board_search.get()
                    on:input=move |ev| m.board_search.set(event_target_value(&ev)) />
            </label>
            </div>
            <div class="boards-only" hidden=move || m.active_view.get() != MainView::Boards>
            <div class="sidebar-section-title"><span>Boards</span><span>{move || m.boards.get().len()}</span></div>
            <div class="boards">
                { move || {
                    let q = m.board_search.get().trim().to_lowercase();
                    m.boards.get().into_iter()
                        .filter(|b| q.is_empty() || b.name.to_lowercase().contains(&q))
                        .map(|b| board_row(m.clone(), b))
                        .collect::<Vec<_>>()
                }}
            </div>
            <div class="new-board">
                <input class="text"
                    placeholder="New board name…"
                    prop:value=move || new_name.get()
                    on:input=move |ev| new_name.set(event_target_value(&ev))
                    on:keydown=move |ev| {
                        if ev.key() == "Enter" {
                            let n = new_name.get().trim().to_string();
                            if !n.is_empty() {
                                new_name.set(String::new());
                                let m2 = m.clone();
                                leptos::task::spawn_local(async move { create_new_board(m2, n).await });
                            }
                        }
                    }
                />
                <button class="btn primary new-board-btn" type="button" on:click=move |_| {
                        let m2 = m.clone();
                        let n = new_name.get().trim().to_string();
                        if n.is_empty() {
                            return;
                        }
                        new_name.set(String::new());
                        leptos::task::spawn_local(async move { create_new_board(m2, n).await });
                    }
                ><span>+</span> New board</button>
            </div>
            </div>
            <div class="notes-only" hidden=move || m.active_view.get() != MainView::Notes>
                <div class="notes-list-head"><span>"NOTES"</span><strong>{move || m.notes.get().len().to_string()}</strong></div>
                <label class="sidebar-note-filter"><Search size=15 /><input class="text note-filter" type="search" aria-label="Filter notes" placeholder="Filter notes..." prop:value=move || note_filter.get() on:input=move |ev| note_filter.set(event_target_value(&ev)) /></label>
                <div class="note-list-items">{move || {
                    let query = note_filter.get().trim().to_ascii_lowercase();
                    let notes = m.notes.get().into_iter().filter(|note| query.is_empty() || note.title.to_ascii_lowercase().contains(&query) || note.content.as_deref().unwrap_or_default().to_ascii_lowercase().contains(&query)).collect::<Vec<_>>();
                    if notes.is_empty() { view! { <p class="note-list-empty">{if query.is_empty() { "No notes yet. Start a useful one." } else { "No notes match this filter." }}</p> }.into_any() } else { notes.into_iter().map(|note| {
                        let id = note.id;
                        let title = if note.title.is_empty() { "Untitled note".to_string() } else { note.title };
                        let snippet = note.content.unwrap_or_default().split_whitespace().take(15).collect::<Vec<_>>().join(" ");
                        view! { <button class="note-item" class:active=move || m.selected_note.get() == Some(id) on:click=move |_| m.selected_note.set(Some(id))><strong>{title}</strong><span>{if snippet.is_empty() { "Empty note".to_string() } else { snippet }}</span><small>"Workspace note"</small></button> }.into_any()
                    }).collect::<Vec<_>>().into_any() }
                }}</div>
            </div>
            <div class="workspaces-only" hidden=move || m.active_view.get() != MainView::Workspaces>
                {workspace_nav(m)}
            </div>
            <div class="connections-only" hidden=move || m.active_view.get() != MainView::Connections>
                {crate::connections::filters::sidebar(m)}
            </div>
            <div class="flowchart-only" hidden=move || m.active_view.get() != MainView::Flowchart>
                <header class="flow-sidebar-head"><span class="eyebrow">"COMPONENTS"</span><h3>"Add to canvas"</h3></header>
                <div class="flow-palette-grid">
                    <button type="button" on:click=move |_| m.flow_palette_action.set(Some(crate::flowchart::FlowPaletteAction::Node("Service", "◆", "#8c78ff")))><i class="purple">"◆"</i><span>"Service"</span></button>
                    <button type="button" on:click=move |_| m.flow_palette_action.set(Some(crate::flowchart::FlowPaletteAction::Node("Database", "▱", "#f4bc5b")))><i class="amber">"▱"</i><span>"Database"</span></button>
                    <button type="button" on:click=move |_| m.flow_palette_action.set(Some(crate::flowchart::FlowPaletteAction::Node("Queue", "⇢", "#ff7f72")))><i class="coral">"⇢"</i><span>"Queue"</span></button>
                    <button type="button" on:click=move |_| m.flow_palette_action.set(Some(crate::flowchart::FlowPaletteAction::Node("Worker", "⚙", "#43c998")))><i class="green">"⚙"</i><span>"Worker"</span></button>
                    <button type="button" on:click=move |_| m.flow_palette_action.set(Some(crate::flowchart::FlowPaletteAction::Node("Interface", "◫", "#35c8dd")))><i class="cyan">"◫"</i><span>"Interface"</span></button>
                    <button type="button" on:click=move |_| m.flow_palette_action.set(Some(crate::flowchart::FlowPaletteAction::Node("Cloud", "☁", "#6fa8ff")))><i class="blue">"☁"</i><span>"Cloud"</span></button>
                </div>
                <div class="flow-palette-section"><span>"STRUCTURE"</span>
                    <button type="button" on:click=move |_| m.flow_palette_action.set(Some(crate::flowchart::FlowPaletteAction::Group))><Plus size=14/>"System group"</button>
                    <button type="button" on:click=move |_| m.flow_palette_action.set(Some(crate::flowchart::FlowPaletteAction::Node("Note", "✦", "#f4bc5b")))><Plus size=14/>"Sticky note"</button>
                </div>
                <div class="flow-help-card"><strong>"Connect mode"</strong><p>"Choose a source node, then a destination. Select mode lets you move and edit components."</p></div>
            </div>
            // Views without a list of their own dock a panel here (see `dock_sidebar`).
            <div class="sidebar-view-slot" node_ref=m.sidebar_slot></div>
            <div class="sidekitty-foot"><img src={sidekitty_src()} alt="" aria-hidden="true" /></div>

        </aside>
    }
}

/// Sidebar of the Workspaces view: its three pages, then a jump list of the
/// top-level groups (the sidebar used to be empty on this view).
fn workspace_nav(m: AppModel) -> impl IntoView {
    let page_button = move |page: WorkspacePage, icon: AnyView, name: &'static str, help: &'static str| {
        view! {
            <button class="ws-nav-btn" class:active=move || m.ws_page.get() == page type="button"
                aria-current=move || if m.ws_page.get() == page { "page" } else { "false" }
                on:click=move |_| m.ws_page.set(page)>
                {icon}
                <span class="ws-nav-copy"><strong>{name}</strong><small>{help}</small></span>
            </button>
        }
    };
    view! {
        <div class="sidebar-section-title"><span>"Manage"</span></div>
        <nav class="ws-nav" aria-label="Workspace pages">
            {page_button(WorkspacePage::Browse, view! { <FolderKanban size=18 /> }.into_any(), "Your workspaces", "Open, group, star")}
            {page_button(WorkspacePage::Create, view! { <Plus size=18 /> }.into_any(), "New workspace", "Local file or PostgreSQL")}
            {page_button(WorkspacePage::Folder, view! { <FolderSearch size=18 /> }.into_any(), "From a folder", "Add, batch-create, link")}
        </nav>
        <div class="sidebar-section-title"><span>"Groups"</span><span>{move || m.workspace_groups.get().iter().filter(|group| group.parent_id.is_none()).count()}</span></div>
        <div class="ws-nav-groups">
            {move || {
                let workspaces = m.workspaces.get();
                let groups = m.workspace_groups.get();
                let mut rows: Vec<AnyView> = groups.iter().filter(|group| group.parent_id.is_none()).map(|group| {
                    // Counts every workspace in the group and its subgroups.
                    let total = workspaces.iter().filter(|w| w.group_id.is_some_and(|gid| group_is_inside(&groups, gid, group.id))).count();
                    group_jump(m, group.id.to_string(), group.name.clone(), total)
                }).collect();
                let ungrouped = workspaces.iter().filter(|w| w.group_id.is_none()).count();
                if ungrouped > 0 {
                    rows.push(group_jump(m, "none".to_string(), "Ungrouped".to_string(), ungrouped));
                }
                rows
            }}
        </div>
    }
}

/// True when group `candidate` is `ancestor` or sits anywhere below it.
fn group_is_inside(groups: &[crate::ipc::WorkspaceGroup], candidate: i64, ancestor: i64) -> bool {
    let mut current = Some(candidate);
    // Bounded walk: a broken parent chain must not loop forever.
    for _ in 0..=groups.len() {
        let Some(id) = current else { return false };
        if id == ancestor {
            return true;
        }
        current = groups.iter().find(|group| group.id == id).and_then(|group| group.parent_id);
    }
    false
}

/// One group in the sidebar jump list: shows the workspaces page and scrolls
/// the group's block into view.
fn group_jump(m: AppModel, key: String, name: String, total: usize) -> AnyView {
    view! {
        <button class="ws-nav-group" type="button" title=format!("Jump to {name}") on:click=move |_| {
            m.ws_page.set(WorkspacePage::Browse);
            let selector = format!(".ws-view [data-tk-group-id='{key}']");
            // Next frame: the page may only just have become visible.
            if let Some(window) = web_sys::window() {
                let callback = Closure::once_into_js(move || {
                    if let Some(target) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.query_selector(&selector).ok().flatten()) {
                        target.scroll_into_view();
                    }
                });
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 30);
            }
        }>
            <Folder size=15 />
            <span>{name.clone()}</span>
            <em>{total}</em>
        </button>
    }
    .into_any()
}

pub(super) fn board_row(m: AppModel, b: Board) -> impl IntoView {
    let bid = b.id;
    let swatch = if b.has_background_color {
        format!(
            "background:{};",
            b.background_color.clone().unwrap_or_default()
        )
    } else {
        String::new()
    };
    // Owned by the reactive block below (used via .clone() per render).
    let name_display = b.name.clone();
    // `classes!` is gone in this Leptos version — compute static classes instead.
    let row_class: &'static str = if m.selected.get() == bid {
        "board-row selected"
    } else {
        "board-row"
    };
    view! {
        <div
            class=row_class
            data-board-id=bid.to_string()
            class:list-drop-target=move || m.drag_hover_board.get() == Some(bid)
            class:board-reorder-target=move || m.dragging_board.get().is_some() && m.dragging_board.get() != Some(bid) && m.drag_hover_board.get() == Some(bid)
            on:click=move |_| select_board(m.clone(), bid)
            on:dragover=move |ev| {
                if m.dragging_list.get_untracked().is_some() {
                    ev.prevent_default();
                    if let Some(data) = ev.data_transfer() { data.set_drop_effect("move"); }
                }
            }
            on:drop=move |ev| {
                let Some(list_id) = m.dragging_list.get_untracked() else { return };
                ev.prevent_default();
                ev.stop_propagation();
                let m2 = m.clone();
                leptos::task::spawn_local(async move {
                    m2.dragging_list.set(None);
                    match crate::ipc::move_list_to_board(list_id, bid).await {
                        Ok(()) => {
                            let _ = refresh_boards(m2.clone()).await;
                            refresh_board(m2.clone()).await;
                            set_status(m2.clone(), "List moved to board");
                            // The list keeps its id on the new board — offer a jump to it (card 110).
                            m2.move_notice.set(Some(MoveNotice { board_id: bid, list_id }));
                        }
                        Err(error) => set_status(m2, format!("could not move list to board: {error}")),
                    }
                });
            }
        >

            <span class="board-drag-handle drag-handle" title="Drag to reorder board" on:pointerdown=move |ev| {
                if ev.button() == 0 {
                    m.pointer_drag.set(Some(PointerDrag::Board(bid)));
                    m.pointer_drag_origin.set(Some((ev.client_x(), ev.client_y())));
                }
            }>{ "\u{22EE}".to_string() }</span>{ if swatch.is_empty() {
                view! {}.into_any()
            } else {
                view! { <span class="dot" style=swatch /> }.into_any()
            }}
            { move || if m.rename_target.get() == Some(RenameTarget::Board(bid)) {
                let m2 = m.clone();
                view! {
                    <input
                        class="rename"
                        prop:value=move || m2.rename_text.get()
                        on:input=move |ev| m2.rename_text.set(event_target_value(&ev))
                        on:click=move |ev| stop_propagation(&ev)
                        on:blur={move |_| leptos::task::spawn_local(async move { commit_rename_board(m2, bid).await })}
                    />
                }.into_any()
            } else {
                view! { <span class="row-name">{name_display.clone()}</span> }.into_any()
            }}
            { move || if m.rename_target.get() != Some(RenameTarget::Board(bid)) {
                let m2 = m.clone();
                view! {
                    <button class="icon-btn" title="Rename board" on:click=move |ev| {
                        stop_propagation(&ev);
                        // Prefill from the live sidebar summary (Copy-only captures).
                        if let Some(name) = m.boards.get().into_iter().find(|x| x.id == bid).map(|x| x.name) {
                            m.rename_text.set(name);
                        }
                        m.rename_target.set(Some(RenameTarget::Board(bid)));
                    }><lucide_leptos::Pencil size=14 /></button>
                    <button class="icon-btn danger" title="Delete board" on:click=move |ev| {
                        stop_propagation(&ev);
                        if confirm("Delete this board and all its lists and cards?") {
                            leptos::task::spawn_local(async move { remove_board_flow(m2, bid).await });
                        }
                    }><lucide_leptos::Trash2 size=14 /></button>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
            <button class="icon-btn board-settings-btn" title="Board settings" on:click=move |ev| { stop_propagation(&ev); m.board_settings_pinned.set(false); m.board_settings_id.set(Some(bid)); }><Settings size=14 /></button>
        </div>
    }
}
