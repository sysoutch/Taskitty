//! DOM helpers and in-app reference navigation (tk: links, mentions, profiles).

use super::*;

// ---------------------------------------------------------------------------
// DOM helpers
// ---------------------------------------------------------------------------

/// Stops event propagation on any DOM event (`ev` is a `web_sys` event object;
/// every web event downcasts to the base [`web_sys::Event`]).
pub fn stop_propagation<T>(ev: &T)
where
    T: wasm_bindgen::JsCast,
{
    ev.unchecked_ref::<web_sys::Event>().stop_propagation();
}

/// Native confirm dialog (works in the Tauri webview).
pub fn confirm(msg: &str) -> bool {
    match web_sys::window() {
        Some(w) => w.confirm_with_message(msg).unwrap_or(false),
        None => false,
    }
}

/// Reads `.value` from an `<input>` or `<textarea>` event target as a `String`.
pub fn event_target_value<T>(ev: &T) -> String
where
    T: wasm_bindgen::JsCast,
{
    let ev = ev.unchecked_ref::<web_sys::Event>();
    let Some(target) = ev.target() else {
        return String::new();
    };
    if let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() {
        return input.value();
    }
    if let Some(select) = target.dyn_ref::<web_sys::HtmlSelectElement>() {
        return select.value();
    }
    target
        .dyn_ref::<web_sys::HtmlTextAreaElement>()
        .map(|ta| ta.value())
        .unwrap_or_default()
}

pub(super) fn event_target_checked<T: wasm_bindgen::JsCast>(ev: &T) -> bool {
    ev.unchecked_ref::<web_sys::Event>().target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
        .is_some_and(|input| input.checked())
}

/// ARIA state tokens (`aria-checked`, `aria-pressed`, `aria-selected`) must be the strings `"true"`/`"false"`.
/// Leptos renders Rust `bool` attribute values as presence-only attributes (empty value when true, absent otherwise),
/// so `[attr="true"]` CSS selectors and screen readers never see a checked state.
pub fn aria_state(on: bool) -> String {
    if on {
        "true".to_string()
    } else {
        "false".to_string()
    }
}

/// Resolves the `href` of an `<a>` element at or above the event target when it
/// is a safe web URL. Rendered Markdown links are intercepted this way so they
/// open in the system browser instead of navigating the app WebView.
pub fn anchor_url_from_event<T>(ev: &T) -> Option<String>
where
    T: wasm_bindgen::JsCast,
{
    let ev = ev.unchecked_ref::<web_sys::Event>();
    let el = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    let anchor = el.closest("a").ok()??;
    let href = anchor.get_attribute("href")?;
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(href)
    } else {
        None
    }
}

/// Intercepts a click on rendered Markdown content that landed on a safe
/// external link: opens it in the system browser and swallows the event so the
/// host element (board card, editor preview) does not treat it as an item
/// activation. Returns `true` when a link was handled.
pub fn handle_rich_link_click<T>(ev: &T) -> bool
where
    T: wasm_bindgen::JsCast,
{
    let Some(href) = anchor_url_from_event(ev) else {
        return false;
    };
    let ev = ev.unchecked_ref::<web_sys::Event>();
    ev.prevent_default();
    ev.stop_propagation();
    leptos::task::spawn_local(async move {
        let _ = crate::ipc::open_external(href).await;
    });
    true
}

/// A rendered `#tk:` reference target resolved from a `.tk-ref` anchor's data
/// attributes. Numeric kinds carry their id; workspace refs carry the canonical
/// registry path (workspaces are keyed by path, not numeric id); group refs
/// carry the stable alias or a legacy numeric-id string; view refs carry the
/// resolved view key (see [`crate::markdown::resolve_view`]).
#[derive(Debug, Clone, PartialEq)]
pub enum TkRef {
    Board(i64),
    List(i64),
    Task(i64),
    Workspace(String),
    /// Workspace group key: the stable alias (preferred) or a legacy numeric id
    /// from cards written before aliases existed.
    WorkspaceGroup(String),
    /// Resolved view key (see [`crate::markdown::resolve_view`]), e.g. `"calendar"`.
    View(String),
    /// A rendered `@name` mention (`.tk-mention`), previewed on hover (card 252).
    Member(i64),
}

/// Resolves a rendered Taskitty reference token (a `.tk-ref` anchor produced
/// from `#tk:board:<id>` / `#tk:list:<id>` / `#tk:task:<id>` /
/// `#tk:view:<name>` / `#tk:workspacegroup:<id>` / `#tk:workspace:<name-or-path>`) at or above the event target — mirrors
/// [`anchor_url_from_event`].
pub fn tk_ref_from_event<T>(ev: &T) -> Option<TkRef>
where
    T: wasm_bindgen::JsCast,
{
    let ev = ev.unchecked_ref::<web_sys::Event>();
    let el = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    let anchor = el.closest("a.tk-ref").ok()??;
    tk_ref_from_element(&anchor)
}

/// Resolves a rendered `#tk:` reference token from an `.tk-ref` anchor element —
/// the shared core of [`tk_ref_from_event`] and the hover-preview handlers.
pub fn tk_ref_from_element(anchor: &web_sys::Element) -> Option<TkRef> {
    if anchor.class_list().contains("tk-mention") {
        return anchor.get_attribute("data-member-id")?.parse().ok().map(TkRef::Member);
    }
    let kind = anchor.get_attribute("data-tk-kind")?;
    match kind.as_str() {
        "workspace" => Some(TkRef::Workspace(
            anchor.get_attribute("data-tk-path")?.to_string(),
        )),
        // Group keys are stable aliases (or legacy numeric ids) — keep the raw string.
        "workspacegroup" => Some(TkRef::WorkspaceGroup(
            anchor.get_attribute("data-tk-id")?.to_string(),
        )),
        // View refs carry the resolved view key, not a numeric id.
        "view" => Some(TkRef::View(
            anchor.get_attribute("data-tk-view")?.to_string(),
        )),
        _ => {
            let id: i64 = anchor.get_attribute("data-tk-id")?.parse().ok()?;
            Some(match kind.as_str() {
                "board" => TkRef::Board(id),
                "list" => TkRef::List(id),
                "task" => TkRef::Task(id),
                _ => return None,
            })
        }
    }
}

/// Intercepts a click on a rendered `#tk:` reference token and navigates to the
/// referenced board, list, task, workspace or main view. Swallows the event so the host
/// element (board card, editor preview) does not treat it as an item activation.
/// Returns `true` when a reference was handled.
pub fn handle_tk_ref_click<T>(ev: &T, m: AppModel) -> bool
where
    T: wasm_bindgen::JsCast,
{
    let Some(ref_) = tk_ref_from_event(ev) else {
        return false;
    };
    let ev = ev.unchecked_ref::<web_sys::Event>();
    ev.prevent_default();
    ev.stop_propagation();
    crate::tk_preview::hide(m); // the preview must not survive navigation.
    leptos::task::spawn_local(async move { navigate_tk_ref(m, ref_).await });
    true
}

/// Resolves the member id of a rendered @mention (a `.tk-mention` span produced
/// from `@member-name`) at or above the event target — mirrors [`tk_ref_from_event`].
pub fn mention_member_id_from_event<T>(ev: &T) -> Option<i64>
where
    T: wasm_bindgen::JsCast,
{
    let ev = ev.unchecked_ref::<web_sys::Event>();
    let el = ev.target()?.dyn_into::<web_sys::Element>().ok()?;
    let span = el.closest("span.tk-mention").ok()??;
    span.get_attribute("data-member-id")?.parse().ok()
}

/// Intercepts a click on a rendered @mention and opens that member's profile
/// overlay (with its Mentions tab). Swallows the event so the host surface does
/// not treat it as an item activation. Returns `true` when handled.
pub fn handle_mention_click<T>(ev: &T, m: AppModel) -> bool
where
    T: wasm_bindgen::JsCast,
{
    let Some(member_id) = mention_member_id_from_event(ev) else {
        return false;
    };
    let ev = ev.unchecked_ref::<web_sys::Event>();
    ev.prevent_default();
    ev.stop_propagation();
    crate::tk_preview::hide(m); // the preview must not survive opening a profile.
    open_profile_for_member(m, member_id);
    true
}

/// Opens the profile overlay for `member_id` (a mention click). The overlay shows
/// that member's info plus their Mentions tab; closing it clears the viewed id so
/// the next open returns to the own-profile editor.
pub fn open_profile_for_member(m: AppModel, member_id: i64) {
    m.profile_member_id.set(Some(member_id));
    m.profile_open.set(true);
}

/// Closes the profile overlay and clears any viewed member (see `profile_member_id`).
pub fn close_profile_overlay(m: AppModel) {
    m.profile_member_id.set(None);
    m.profile_open.set(false);
}

/// Navigates to a Taskitty reference target: board → Boards view + select; list
/// → open the owning board and center on the column; task → open its board/list
/// and focus the card in the editor; workspace → switch the active workspace;
/// view → switch to the named main view. Mirrors [`go_to_moved_list`] for the jump.
pub async fn navigate_tk_ref(m: AppModel, ref_: TkRef) {
    match ref_ {
        TkRef::Member(id) => open_profile_for_member(m, id),
        TkRef::Workspace(path) => switch_to_workspace(m, path).await,
        TkRef::WorkspaceGroup(key) => {
            // The key is a stable alias or a legacy numeric id; the group list is
            // authoritative once loaded (only trust an unknown key while it is still
            // empty, i.e. initial load in flight). Untracked: one-shot navigation read.
            let groups = m.workspace_groups.get_untracked();
            let known = groups.iter().any(|g| {
                (!g.alias.is_empty() && g.alias.eq_ignore_ascii_case(&key))
                    || g.id.to_string() == key
            });
            if !groups.is_empty() && !known {
                set_status(m, format!("Workspace group #{key} not found"));
                return;
            }
            if m.active_view.get_untracked() != MainView::Workspaces {
                m.active_view.set(MainView::Workspaces);
            }
            wait_then_center_group(m, key, 25);
        }
        TkRef::View(key) => {
            // Views are a closed set validated at render time, so the key is
            // always canonical; the guard only covers stale anchors from older
            // builds whose view set differs. Untracked: one-shot navigation read.
            let Some(view) = main_view_from_key(&key) else {
                set_status(m, format!("View #{key} not found"));
                return;
            };
            if m.active_view.get_untracked() != view {
                m.active_view.set(view);
            }
        }
        TkRef::Board(id) => {
            // The sidebar summary is authoritative once loaded; only trust an
            // unknown id while it is still empty (initial load in flight).
            // Untracked: one-shot navigation read.
            let boards = m.boards.get_untracked();
            if !boards.is_empty() && !boards.iter().any(|b| b.id == id) {
                set_status(m, format!("Board #{id} not found"));
                return;
            }
            center_on_list_in_board(m, id, 0);
        }
        TkRef::List(id) => match find_board_for_list(m.clone(), id).await {
            Ok(board_id) => center_on_list_in_board(m, board_id, id),
            Err(e) => set_status(m, e),
        },
        TkRef::Task(id) => {
            ensure_detail(m, id).await;
            let Some(task) = find_resident_or_cached(m, id) else {
                set_status(m, format!("Task #{id} not found"));
                return;
            };
            if let Ok(board_id) = find_board_for_list(m.clone(), task.list_id).await {
                center_on_list_in_board(m, board_id, task.list_id);
            }
            reopen_editor(m, id).await;
        }
    }
}

/// Maps a resolved view key (see [`crate::markdown::resolve_view`]) to its
/// `MainView`. Views are a closed set, so this covers every key that
/// `#tk:view:` parsing can produce.
pub(super) fn main_view_from_key(key: &str) -> Option<MainView> {
    Some(match key {
        "boards" | "board" => MainView::Boards,
        "calendar" => MainView::Calendar,
        "milestones" => MainView::Milestones,
        "mindmap" => MainView::MindMap,
        "flowchart" => MainView::Flowchart,
        "connections" => MainView::Connections,
        "report" => MainView::Report,
        "outlook" => MainView::Outlook,
        "notes" => MainView::Notes,
        "blog" => MainView::Blog,
        "workspaces" => MainView::Workspaces,
        _ => return None,
    })
}

/// Snapshots display names for resolving `#tk:` reference tokens at render time:
/// sidebar board summaries, the open board graph and the task detail cache (the
/// freshest source — it wins on conflicts), plus the workspace registry and its
/// named groups. Board/task reads are untracked (labels are best-effort); the
/// workspace/group reads are tracked so card titles re-render once that data
/// arrives late (it loads asynchronously at startup).
pub fn tk_names(m: &AppModel) -> crate::markdown::TkNames {
    let mut names = crate::markdown::TkNames::empty();
    let open_board = m.board.get_untracked();
    for board in m.boards.get_untracked().iter().chain(open_board.as_ref()) {
        names.boards.insert(board.id, board.name.clone());
        if !board.lists.is_empty() {
            let card_count: i64 = board.lists.iter().map(|list| list.task_total).sum();
            names.board_previews.insert(board.id, format!("{} lists · {card_count} cards", board.lists.len()));
        }
        for list in &board.lists {
            names.lists.insert(list.id, list.name.clone());
            names.list_previews.insert(list.id, format!("{} · {} cards", board.name, list.task_total));
            for task in &list.tasks {
                names.tasks.insert(task.id, task.name.clone());
                names.task_previews.insert(task.id, format!("{} / {}", board.name, list.name));
            }
        }
    }
    for (id, task) in m.task_details.get_untracked().iter() {
        names.tasks.insert(*id, task.name.clone());
    }
    // Members resolve `@name` mentions to clickable profile links.
    for member in m.members.get_untracked().iter() {
        if !member.name.trim().is_empty() {
            names.members.insert(member.id, member.name.clone());
        }
    }
    names.workspaces = m
        .workspaces
        .get()
        .iter()
        .map(|w| crate::markdown::WorkspaceName {
            name: w.name.clone(),
            path: w.path.clone(),
            alias: w.alias.clone(),
        })
        .collect();
    for g in m.workspace_groups.get().iter() {
        names.groups.insert(g.id, g.name.clone()); // legacy numeric refs keep resolving
        if !g.alias.is_empty() {
            names
                .group_aliases
                .insert(g.alias.to_lowercase(), g.name.clone());
        }
    }
    names
}

/// Finds the board containing `list_id`: the open board graph first, then every
/// sidebar summary. Returns an error message when no loaded board contains it.
pub(super) async fn find_board_for_list(m: AppModel, list_id: i64) -> Result<i64, String> {
    if let Some(board) = m.board.get_untracked() {
        if board.lists.iter().any(|l| l.id == list_id) {
            return Ok(board.id);
        }
    }
    for b in m.boards.get() {
        if b.lists.iter().any(|l| l.id == list_id) {
            return Ok(b.id);
        }
    }
    Err(format!("List #{list_id} not found"))
}

/// Switches to the Boards view, selects `board_id` (when needed) and centers
/// `list_id` in the viewport — with retries while a fresh board pages in. A list
/// id of 0 skips centering (plain board selection).
pub(super) fn center_on_list_in_board(m: AppModel, board_id: i64, list_id: i64) {
    if m.active_view.get_untracked() != MainView::Boards {
        m.active_view.set(MainView::Boards);
    }
    let same_board = m.selected.get_untracked() == board_id;
    if !same_board {
        select_board(m, board_id);
        if list_id > 0 {
            // The board DOM is rebuilt asynchronously by the lazy load (a fresh
            // board may page in slowly), so retry until the column shell exists.
            wait_then_center_list(m, list_id, 60);
        }
    } else if list_id > 0 && !crate::board::center_on_list(list_id) {
        wait_then_center_list(m, list_id, 25);
    }
}
