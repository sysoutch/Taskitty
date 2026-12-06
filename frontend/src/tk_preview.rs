//! Hover-preview overlay for rendered `#tk:` reference links (card 168).
//!
//! When the pointer rests on an `.tk-ref` anchor briefly, a floating tooltip
//! appears next to it previewing the referenced item's content — task title /
//! state flags / description excerpt, list cards and count, board lists with
//! counts, workspace registry row or group membership. The overlay is purely
//! informational: `pointer-events: none`, so it never blocks clicks (navigation
//! stays with [`crate::app::handle_tk_ref_click`]) and never shifts layout
//! (fixed positioning).
//!
//! Content resolution prefers data already in memory (`task_details` cache, the
//! open board graph, the workspace registry) and only fetches lightweight pages
//! for items that are not loaded yet (`list_page`, `board_lists`) — results are
//! cached so repeated hovers do not refetch.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::app::{AppModel, TkRef};
use crate::ipc;
use taskitty_model::{Board, Task};

/// How long the pointer must rest on a reference before the preview shows.
const HOVER_DELAY_MS: u32 = 150;
/// Maximum sub-items (cards / lists / workspaces) listed in one preview.
const MAX_ITEMS: usize = 6;
/// Bound for the list/board preview caches (cleared wholesale when exceeded).
const PREVIEW_CACHE_CAP: usize = 32;

/// Fully built preview payload shown by the overlay — content plus geometry.
#[derive(Clone)]
pub struct TkPreview {
    /// The referenced target — identity used to discard stale async results.
    pub ref_: TkRef,
    /// Kind label ("Task", "List", "Board", "Workspace", "Group").
    pub kind_label: &'static str,
    /// Display name of the referenced item (raw token when unknown).
    pub title: String,
    /// Small pill labels (state flags, counts, Active/Default, group name…).
    pub badges: Vec<String>,
    /// One secondary line (owning list/board name, workspace path, group alias).
    pub meta: Option<String>,
    /// Plain-text description excerpt.
    pub excerpt: Option<String>,
    /// Sub-items (cards in a list, lists on a board, workspaces in a group).
    pub items: Vec<String>,
    /// Number of sub-items not shown.
    pub more_count: i64,
    /// Fixed-position coordinates (viewport px) computed from the anchor rect.
    pub x: f64,
    pub y: f64,
    /// True when the overlay sits below the anchor (false = above it).
    pub below: bool,
}

/// Content half of [`TkPreview`] — built asynchronously by `build_content`.
#[derive(Clone)]
struct PreviewContent {
    kind_label: &'static str,
    title: String,
    badges: Vec<String>,
    meta: Option<String>,
    excerpt: Option<String>,
    items: Vec<String>,
    more_count: i64,
}

// --- Pending-hover state ------------------------------------------------------
// Single-threaded wasm: module statics need no real locking, but `static` items
// must be Sync on every target — a Mutex is the portable choice (never contended).
// The token identifies the newest armed hover; timers and fetches from older
// hovers discard their results.

fn pending() -> &'static Mutex<Option<(u32, TkRef)>> {
    static PENDING: OnceLock<Mutex<Option<(u32, TkRef)>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(None))
}

fn token_counter() -> &'static Mutex<u32> {
    static COUNTER: OnceLock<Mutex<u32>> = OnceLock::new();
    COUNTER.get_or_init(|| Mutex::new(0))
}

fn next_token() -> u32 {
    let mut counter = token_counter().lock().unwrap();
    *counter = counter.wrapping_add(1);
    *counter
}

/// Cached list preview data (`list_id` → (name, task_total, first card names)).
fn list_cache() -> &'static Mutex<HashMap<i64, (String, i64, Vec<String>)>> {
    static CACHE: OnceLock<Mutex<HashMap<i64, (String, i64, Vec<String>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Cached board preview data (`board_id` → full metadata row incl. lists).
fn board_cache() -> &'static Mutex<HashMap<i64, Board>> {
    static CACHE: OnceLock<Mutex<HashMap<i64, Board>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_put<T>(cache: &Mutex<HashMap<i64, T>>, key: i64, value: T) {
    let mut map = cache.lock().unwrap();
    if map.len() >= PREVIEW_CACHE_CAP {
        map.clear();
    }
    map.insert(key, value);
}

// --- Delegated pointer handlers (wired on the `.app` root) --------------------

/// `pointerover`: arms a delayed preview when the pointer enters an `.tk-ref`
/// anchor. Moving between two anchors directly is handled by the paired
/// `pointerout`, which skips hiding while the related target is another ref.
pub fn pointer_over(m: AppModel, ev: &web_sys::MouseEvent) {
    let Some(anchor) = tk_anchor_from_event(ev) else {
        return;
    };
    let Some(ref_) = crate::app::tk_ref_from_element(&anchor) else {
        return;
    };
    // Already previewing this exact target → keep it.
    if m.tk_preview
        .get_untracked()
        .as_ref()
        .is_some_and(|p| p.ref_ == ref_)
    {
        return;
    }
    // A show for this same target is already armed → do not restart the delay.
    if pending()
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|p| p.1 == ref_)
    {
        return;
    }
    cancel_pending();
    let rect = anchor.get_bounding_client_rect();
    let token = next_token();
    *pending().lock().unwrap() = Some((token, ref_.clone()));
    if let Some(window) = web_sys::window() {
        let cb = Closure::once_into_js(move || show_preview(m, ref_, &rect, token));
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.unchecked_ref(),
            HOVER_DELAY_MS as i32,
        );
    }
}

/// `pointerout`: cancels the pending preview and hides the visible one when the
/// pointer leaves an `.tk-ref` anchor (unless it moves straight to another ref).
pub fn pointer_out(m: AppModel, ev: &web_sys::MouseEvent) {
    let Some(_) = tk_anchor_from_event(ev) else {
        return;
    };
    if let Some(node) = ev.related_target() {
        if let Ok(element) = node.dyn_into::<web_sys::Element>() {
            if element
                .closest("a.tk-ref, .tk-mention")
                .ok()
                .is_some_and(|anchor| anchor.is_some())
            {
                return; // the next anchor's pointerover takes over.
            }
        }
    }
    hide(m);
}

/// Hides the preview and cancels any pending show (Escape, ref click, leave).
pub fn hide(m: AppModel) {
    cancel_pending();
    m.tk_preview.set(None);
}

fn cancel_pending() {
    *pending().lock().unwrap() = None;
}

/// The `.tk-ref` anchor at or above the event target (text nodes resolve to
/// their parent element).
fn tk_anchor_from_event(ev: &web_sys::MouseEvent) -> Option<web_sys::HtmlElement> {
    let target = ev.target()?;
    // Text nodes (and other non-element targets) resolve to their parent element.
    let element = if let Some(el) = target.dyn_ref::<web_sys::Element>() {
        el.clone()
    } else if let Some(node) = target.dyn_ref::<web_sys::Node>() {
        node.parent_element()?
    } else {
        return None;
    };
    element
        .closest("a.tk-ref, .tk-mention")
        .ok()
        .flatten()
        .and_then(|anchor| anchor.dyn_into::<web_sys::HtmlElement>().ok())
}

// --- Show flow -----------------------------------------------------------------

/// Fires after the hover delay: computes the overlay position, then builds the
/// content (possibly fetching) and publishes it — unless a newer hover or an
/// explicit hide superseded this one in the meantime.
fn show_preview(m: AppModel, ref_: TkRef, rect: &web_sys::DomRect, token: u32) {
    if pending()
        .lock()
        .unwrap()
        .clone()
        .map(|p| p.0 != token)
        .unwrap_or(true)
    {
        return; // cancelled or superseded while the delay ran.
    }
    let (x, y, below) = position_for(rect);
    leptos::task::spawn_local(async move {
        let content = build_content(m, ref_.clone()).await;
        if pending()
            .lock()
            .unwrap()
            .clone()
            .map(|p| p.0 != token || p.1 != ref_)
            .unwrap_or(true)
        {
            return; // a newer hover (or hide) won the race.
        }
        if m.tk_preview
            .get_untracked()
            .as_ref()
            .is_some_and(|p| p.ref_ == ref_)
        {
            return; // already showing this target.
        }
        m.tk_preview.set(Some(TkPreview {
            ref_,
            kind_label: content.kind_label,
            title: content.title,
            badges: content.badges,
            meta: content.meta,
            excerpt: content.excerpt,
            items: content.items,
            more_count: content.more_count,
            x,
            y,
            below,
        }));
    });
}

/// Places the overlay next to the anchor: below by default, flipped above when
/// there is no room under it, clamped horizontally into the viewport. The height
/// estimate only drives the flip decision — the overlay itself is capped with a
/// max-height and scrolls internally.
fn position_for(rect: &web_sys::DomRect) -> (f64, f64, bool) {
    let vw = web_sys::window()
        .and_then(|w| w.inner_width().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(1280.0);
    let vh = web_sys::window()
        .and_then(|w| w.inner_height().ok())
        .and_then(|v| v.as_f64())
        .unwrap_or(800.0);
    const MAX_W: f64 = 340.0;
    const EST_H: f64 = 210.0;
    // Clamp against the overlay's maximum width (not the anchor's): a short
    // anchor near the right edge would otherwise let the wide panel overflow.
    let x = rect.left().clamp(8.0, (vw - MAX_W - 8.0).max(8.0));
    let below = rect.bottom() + EST_H + 16.0 <= vh;
    let y = if below {
        rect.bottom() + 8.0
    } else {
        (rect.top() - 8.0).max(8.0)
    };
    (x, y, below)
}

// --- Content builders ------------------------------------------------------------

async fn build_content(m: AppModel, ref_: TkRef) -> PreviewContent {
    match ref_ {
        TkRef::Task(id) => task_content(m, id).await,
        TkRef::List(id) => list_content(m, id).await,
        TkRef::Board(id) => board_content(m, id).await,
        TkRef::Workspace(path) => workspace_content(&m, &path),
        TkRef::WorkspaceGroup(key) => group_content(&m, &key),
        TkRef::View(key) => view_content(&key),
        TkRef::Member(id) => member_content(&m, id),
    }
}

/// Member mention preview (card 252): name, role, whether it is you, and the
/// cards assigned to them on the open board.
fn member_content(m: &AppModel, id: i64) -> PreviewContent {
    let member = m.members.get_untracked().into_iter().find(|member| member.id == id);
    let Some(member) = member else {
        return PreviewContent {
            kind_label: "Member",
            title: format!("Member #{id}"),
            badges: vec!["Not in this workspace".to_string()],
            meta: None,
            excerpt: None,
            items: Vec::new(),
            more_count: 0,
        };
    };
    let assigned: Vec<String> = m
        .board
        .get_untracked()
        .map(|board| {
            board
                .lists
                .iter()
                .flat_map(|list| list.tasks.iter().filter(|t| t.members.iter().any(|tm| tm.id == id)).map(move |t| format!("{} · {}", display_name(&t.name, "Untitled card"), list.name)))
                .collect()
        })
        .unwrap_or_default();
    let mut badges = vec![format!("{} assigned on this board", assigned.len())];
    if !member.name.is_empty() && member.name == m.my_member_name.get_untracked() {
        badges.insert(0, "You".to_string());
    }
    let shown = assigned.len().min(MAX_ITEMS);
    PreviewContent {
        kind_label: "Member",
        title: display_name(&member.name, "Unnamed member"),
        badges,
        meta: member.description.clone().filter(|d| !d.trim().is_empty()),
        excerpt: None,
        items: assigned.iter().take(shown).cloned().collect(),
        more_count: (assigned.len() as i64).saturating_sub(shown as i64),
    }
}

/// Views are a closed set resolved at render time — nothing to fetch; the
/// preview just names the target main view.
fn view_content(key: &str) -> PreviewContent {
    let label = crate::markdown::resolve_view(key).map(|(_, l)| l.to_string());
    PreviewContent {
        kind_label: "View",
        title: label.unwrap_or_else(|| format!("#tk:view:{key}")),
        badges: vec!["Main view".to_string()],
        meta: None,
        excerpt: None,
        items: Vec::new(),
        more_count: 0,
    }
}

async fn task_content(m: AppModel, id: i64) -> PreviewContent {
    let task = find_task(m, id);
    match task {
        Some(task) => task_preview(m, &task),
        None => {
            // Not resident or cached yet — fetch the detail row (deduped and
            // cached by ensure_detail; reactive surfaces re-read it too).
            crate::app::ensure_detail(m, id).await;
            match m.task_details.get_untracked().get(&id) {
                Some(task) => task_preview(m, task),
                None => PreviewContent {
                    kind_label: "Task",
                    title: format!("#tk:task:{id}"),
                    badges: vec!["Not found".to_string()],
                    meta: None,
                    excerpt: None,
                    items: Vec::new(),
                    more_count: 0,
                },
            }
        }
    }
}

fn task_preview(m: AppModel, t: &Task) -> PreviewContent {
    let mut badges = Vec::new();
    if t.doing {
        badges.push("Doing".to_string());
    }
    if t.on_hold {
        badges.push("On hold".to_string());
    }
    if t.done {
        badges.push("Done".to_string());
    }
    if t.released {
        badges.push("Released".to_string());
    }
    PreviewContent {
        kind_label: "Task",
        title: display_name(&t.name, &format!("#tk:task:{}", t.id)),
        badges,
        meta: list_name_for(m, t.list_id),
        excerpt: plain_excerpt(t.description.as_deref(), 240),
        items: Vec::new(),
        more_count: 0,
    }
}

async fn list_content(m: AppModel, id: i64) -> PreviewContent {
    // Open board graph first: authoritative total plus resident card names.
    if let Some(board) = m.board.get_untracked() {
        if let Some(list) = board.lists.iter().find(|l| l.id == id) {
            let mut items: Vec<String> = list
                .tasks
                .iter()
                .map(|t| t.name.clone())
                .take(MAX_ITEMS)
                .collect();
            if items.is_empty() && list.task_total > 0 {
                // Metadata-only load (no resident page yet) — fetch a small page.
                if let Ok(page) = ipc::list_page(id, 0, MAX_ITEMS as i64, None).await {
                    items = page
                        .tasks
                        .iter()
                        .map(|t| t.name.clone())
                        .take(MAX_ITEMS)
                        .collect();
                }
            }
            let more_count = list.task_total.saturating_sub(items.len() as i64);
            return PreviewContent {
                kind_label: "List",
                title: display_name(&list.name, &format!("#tk:list:{id}")),
                badges: vec![card_count_badge(list.task_total)],
                meta: if board.name.is_empty() {
                    None
                } else {
                    Some(board.name.clone())
                },
                excerpt: None,
                items,
                more_count,
            };
        }
    }
    // Any other board of this workspace: cached page or a fresh small fetch.
    if let Some((name, total, items)) = list_cache().lock().unwrap().get(&id).cloned() {
        let more_count = total.saturating_sub(items.len() as i64);
        return PreviewContent {
            kind_label: "List",
            title: display_name(&name, &format!("#tk:list:{id}")),
            badges: vec![card_count_badge(total)],
            meta: None,
            excerpt: None,
            items,
            more_count,
        };
    }
    match ipc::list_page(id, 0, MAX_ITEMS as i64, None).await {
        Ok(page) => {
            let items: Vec<String> = page
                .tasks
                .iter()
                .map(|t| t.name.clone())
                .take(MAX_ITEMS)
                .collect();
            let more_count = page.task_total.saturating_sub(items.len() as i64);
            cache_put(
                list_cache(),
                id,
                (page.name.clone(), page.task_total, items.clone()),
            );
            PreviewContent {
                kind_label: "List",
                title: display_name(&page.name, &format!("#tk:list:{id}")),
                badges: vec![card_count_badge(page.task_total)],
                meta: None,
                excerpt: None,
                items,
                more_count,
            }
        }
        Err(_) => PreviewContent {
            kind_label: "List",
            title: format!("#tk:list:{id}"),
            badges: vec!["Not found".to_string()],
            meta: None,
            excerpt: None,
            items: Vec::new(),
            more_count: 0,
        },
    }
}

async fn board_content(m: AppModel, id: i64) -> PreviewContent {
    // The open board graph carries full list metadata.
    if let Some(board) = m.board.get_untracked().filter(|b| b.id == id) {
        return board_preview(&board);
    }
    if let Some(cached) = board_cache().lock().unwrap().get(&id).cloned() {
        return board_preview(&cached);
    }
    match ipc::board_lists(id).await {
        Ok(board) => {
            cache_put(board_cache(), id, board.clone());
            board_preview(&board)
        }
        Err(_) => PreviewContent {
            kind_label: "Board",
            title: format!("#tk:board:{id}"),
            badges: vec!["Not found".to_string()],
            meta: None,
            excerpt: None,
            items: Vec::new(),
            more_count: 0,
        },
    }
}

fn board_preview(board: &Board) -> PreviewContent {
    let items: Vec<String> = board
        .lists
        .iter()
        .map(|l| format!("{} — {}", l.name, l.task_total))
        .take(MAX_ITEMS)
        .collect();
    let more_count = (board.lists.len() as i64).saturating_sub(items.len() as i64);
    PreviewContent {
        kind_label: "Board",
        title: display_name(&board.name, &format!("#tk:board:{}", board.id)),
        badges: vec![format!("{} lists", board.lists.len())],
        meta: None,
        excerpt: plain_excerpt(board.description.as_deref(), 200),
        items,
        more_count,
    }
}

fn workspace_content(m: &AppModel, path: &str) -> PreviewContent {
    let workspaces = m.workspaces.get_untracked();
    // `data-tk-path` is the canonical registry path; alias/name fallbacks keep
    // previews working for hand-written tokens.
    let ws = workspaces
        .iter()
        .find(|w| w.path == path)
        .or_else(|| {
            workspaces
                .iter()
                .find(|w| !w.alias.is_empty() && w.alias.eq_ignore_ascii_case(path))
        })
        .or_else(|| {
            workspaces
                .iter()
                .find(|w| w.name.eq_ignore_ascii_case(path))
        });
    match ws {
        Some(ws) => {
            let mut badges = Vec::new();
            if ws.active {
                badges.push("Active".to_string());
            }
            if ws.default {
                badges.push("Default".to_string());
            }
            let groups = m.workspace_groups.get_untracked();
            if let Some(gid) = ws.group_id {
                let mut path = Vec::new();
                let mut current = gid;
                loop {
                    match groups.iter().find(|g| g.id == current) {
                        None => break,
                        Some(g) => {
                            path.push(g.name.clone());
                            match g.parent_id {
                                None => break,
                                Some(parent) => current = parent,
                            }
                        }
                    }
                }
                if !path.is_empty() {
                    path.reverse();
                    badges.push(format!("Folder: {}", path.join(" / ")));
                }
            }
            // Board rows exist in memory only for the active workspace.
            let (items, more_count) = if ws.active {
                let boards = m.boards.get_untracked();
                let items: Vec<String> = boards
                    .iter()
                    .map(|b| b.name.clone())
                    .take(MAX_ITEMS)
                    .collect();
                let more_count = (boards.len() as i64).saturating_sub(items.len() as i64);
                (items, more_count)
            } else {
                (Vec::new(), 0)
            };
            PreviewContent {
                kind_label: "Workspace",
                title: ws.name.clone(),
                badges,
                meta: Some(ws.path.clone()),
                excerpt: None,
                items,
                more_count,
            }
        }
        None => PreviewContent {
            kind_label: "Workspace",
            title: path.to_string(),
            badges: vec!["Unknown".to_string()],
            meta: None,
            excerpt: None,
            items: Vec::new(),
            more_count: 0,
        },
    }
}

fn group_content(m: &AppModel, key: &str) -> PreviewContent {
    let groups = m.workspace_groups.get_untracked();
    // Stable alias first (unique by construction), then a legacy numeric id —
    // mirrors the markdown token resolution.
    let group = groups
        .iter()
        .find(|g| !g.alias.is_empty() && g.alias.eq_ignore_ascii_case(key))
        .or_else(|| {
            key.parse::<i64>()
                .ok()
                .and_then(|id| groups.iter().find(|g| g.id == id))
        });
    match group {
        Some(g) => {
            let members: Vec<String> = m
                .workspaces
                .get_untracked()
                .iter()
                .filter(|w| w.group_id == Some(g.id))
                .map(|w| w.name.clone())
                .collect();
            let shown = members.len().min(MAX_ITEMS);
            PreviewContent {
                kind_label: "Group",
                title: g.name.clone(),
                badges: vec![format!(
                    "{} workspace{}",
                    members.len(),
                    if members.len() == 1 { "" } else { "s" }
                )],
                meta: if g.alias.is_empty() || g.alias.eq_ignore_ascii_case(key) {
                    None
                } else {
                    Some(g.alias.clone())
                },
                excerpt: None,
                items: members.iter().take(shown).cloned().collect(),
                more_count: (members.len() as i64).saturating_sub(shown as i64),
            }
        }
        None => PreviewContent {
            kind_label: "Group",
            title: format!("#tk:workspacegroup:{key}"),
            badges: vec!["Unknown".to_string()],
            meta: None,
            excerpt: None,
            items: Vec::new(),
            more_count: 0,
        },
    }
}

// --- Shared helpers --------------------------------------------------------------

/// Finds a task in the shared detail cache first (freshest), then in the open
/// board graph's resident rows.
fn find_task(m: AppModel, id: i64) -> Option<Task> {
    if let Some(task) = m.task_details.get_untracked().get(&id) {
        return Some(task.clone());
    }
    m.board.get_untracked().and_then(|board| {
        board
            .lists
            .iter()
            .find_map(|l| l.tasks.iter().find(|t| t.id == id))
            .cloned()
    })
}

/// The owning list's display name when it is known from the open board graph
/// (sidebar summaries are header-only rows and carry no lists).
fn list_name_for(m: AppModel, list_id: i64) -> Option<String> {
    let board = m.board.get_untracked()?;
    board
        .lists
        .iter()
        .find(|l| l.id == list_id)
        .map(|l| l.name.clone())
}

/// Display name with a raw-token fallback for empty names.
fn display_name(name: &str, fallback: &str) -> String {
    if name.trim().is_empty() {
        fallback.to_string()
    } else {
        name.to_string()
    }
}

fn card_count_badge(total: i64) -> String {
    format!("{total} {}", if total == 1 { "card" } else { "cards" })
}

/// Strips common Markdown decoration so a description reads as plain text in the
/// preview, collapses whitespace to single spaces and truncates at `max_chars`
/// (on a char boundary) with an ellipsis. Returns None for empty input.
fn plain_excerpt(text: Option<&str>, max_chars: usize) -> Option<String> {
    let raw = text?.trim();
    if raw.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(raw.len().min(max_chars * 2));
    for line in raw.lines() {
        // Drop code fences, heading markers and blockquote/list bullets.
        let body = line
            .trim_start()
            .strip_prefix("```")
            .unwrap_or(line.trim_start())
            .trim_start_matches(|c: char| matches!(c, '#' | '>' | '-' | '*' | '+'));
        for ch in body.chars() {
            match ch {
                // Emphasis / inline-code markers.
                '*' | '_' | '`' => {}
                _ => out.push(ch),
            }
        }
        out.push(' ');
    }
    let flat = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.len() <= max_chars {
        return Some(flat);
    }
    let mut end = max_chars;
    while !flat.is_char_boundary(end) {
        end -= 1;
    }
    Some(format!("{}…", &flat[..end]))
}

// --- Overlay view ------------------------------------------------------------------

/// The floating preview overlay (fixed position, pointer-transparent). Rendered
/// once in the app root; content comes from [`AppModel::tk_preview`].
pub fn TkPreviewOverlay(m: AppModel) -> impl IntoView {
    move || match m.tk_preview.get() {
        Some(p) => render_preview(&p).into_any(),
        None => view! {}.into_any(),
    }
}

/// Builds the overlay DOM for one preview payload.
fn render_preview(p: &TkPreview) -> impl IntoView {
    let transform = if p.below { "none" } else { "translateY(-100%)" };
    let style = format!("left:{:.0}px;top:{:.0}px;transform:{transform};", p.x, p.y);
    let badges_view: Vec<_> = p
        .badges
        .iter()
        .map(|badge| view! { <span class="tk-preview-badge">{badge.clone()}</span> })
        .collect();
    let meta_view = if let Some(meta) = &p.meta {
        view! { <div class="tk-preview-meta">{meta.clone()}</div> }.into_any()
    } else {
        view! {}.into_any()
    };
    let excerpt_view = if let Some(excerpt) = &p.excerpt {
        view! { <div class="tk-preview-excerpt">{excerpt.clone()}</div> }.into_any()
    } else {
        view! {}.into_any()
    };
    let items_view = if p.items.is_empty() && p.more_count == 0 {
        view! {}.into_any()
    } else {
        let mut rows: Vec<_> = p
            .items
            .iter()
            .map(|item| view! { <li>{item.clone()}</li> }.into_any())
            .collect();
        if p.more_count > 0 {
            rows.push(
                view! { <li class="tk-preview-more">{format!("+{} more", p.more_count)}</li> }
                    .into_any(),
            );
        }
        view! { <ul class="tk-preview-items">{rows}</ul> }.into_any()
    };
    view! {
        <div class="tk-preview" role="tooltip" aria-hidden="true" style=style>
            <header class="tk-preview-head">
                <span class="tk-preview-kind">{p.kind_label}</span>
                <strong class="tk-preview-title">{p.title.clone()}</strong>
            </header>
            {badges_view}
            {meta_view}
            {excerpt_view}
            {items_view}
        </div>
    }
}

// --- Tests ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpt_strips_markdown_and_collapses_whitespace() {
        let text = "## Title\n\nSome **bold** and `code` here.\n- item one\n- item two";
        assert_eq!(
            plain_excerpt(Some(text), 200).as_deref(),
            Some("Title Some bold and code here. item one item two")
        );
    }

    #[test]
    fn excerpt_truncates_with_ellipsis_on_char_boundary() {
        let text = &"a".repeat(500);
        let out = plain_excerpt(Some(text), 10).unwrap();
        assert!(out.ends_with('…'));
        // "…" is one char; the visible part must fit in max_chars.
        assert_eq!(out.chars().count(), 11);
    }

    #[test]
    fn excerpt_handles_empty_and_multibyte() {
        assert_eq!(plain_excerpt(Some("   "), 50), None);
        assert_eq!(plain_excerpt(None, 50), None);
        // Multibyte chars must not panic the boundary walk.
        let text = "😀".repeat(100);
        let out = plain_excerpt(Some(&text), 7).unwrap();
        assert!(out.ends_with('…'));
    }

    #[test]
    fn display_name_falls_back_to_token() {
        assert_eq!(display_name("", "#tk:task:9"), "#tk:task:9");
        assert_eq!(display_name("  ", "#tk:list:3"), "#tk:list:3");
        assert_eq!(display_name("Real name", "#tk:board:1"), "Real name");
    }

    #[test]
    fn card_count_badge_is_singular_for_one() {
        assert_eq!(card_count_badge(1), "1 card");
        assert_eq!(card_count_badge(0), "0 cards");
        assert_eq!(card_count_badge(42), "42 cards");
    }
}
