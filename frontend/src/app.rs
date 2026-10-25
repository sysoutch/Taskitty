//! Root view, shared reactive state, and board-level flows.
//!
//! All transient UI state (draft texts, editor fields, rename targets) lives on
//! [`AppModel`], a bundle of `Copy` signals. Child views are plain functions
//! taking an owned copy; they may be rebuilt at any time without losing what
//! the user has typed, because drafts live in the model too.

use std::collections::{HashMap, HashSet};

use leptos::prelude::*;
use lucide_leptos::{
    AtSign, CalendarDays, ChartColumn, Check, ChevronDown, ChevronRight, CircleAlert, CircleQuestionMark,
    ClipboardCheck, Copy, Ellipsis, FileText, Flag, Folder, FolderKanban, GitBranch, House,
    Lightbulb, ListTodo, Maximize, Mic, Minus, Moon, Network, Palette, Pin, PinOff, Plus, Save, Search, Settings, StickyNote,
    Sun, Tag, TrendingUp, UserRound, X,
};
use taskitty_model::{Board, Member, MilestoneCategory, Note, Task};
use wasm_bindgen::{closure::Closure, JsCast, JsValue}; // for timers and `.dyn_ref()` downcasts

/// The main area shown right of the sidebar. Mirrors Unity's workspace tabs:
/// the plan board (kanban), the calendar view (`UR_TkCalendarViewPanel`), the
/// milestones panel (`UR_TkMilestonesPanel`), the progress report
/// (`UR_TkProgressReporterViewPanel`) and a workspaces manager for switching
/// between database files.
#[derive(Clone, Copy, PartialEq)]
pub enum MainView {
    Boards,
    Calendar,
    Milestones,
    MindMap,
    Flowchart,
    Report,
    Outlook,
    Notes,
    Blog,
    Workspaces,
}

/// Destination of a just-moved card (card 110): the status bar shows a
/// "Go there…" action that jumps to this board/list. Cleared by any newer
/// status message or when the user acts on it.
#[derive(Clone, Copy)]
pub struct MoveNotice {
    pub board_id: i64,
    pub list_id: i64,
}

/// A just-completed card awaiting its optional completion note (Reflections panel),
/// plus the list it occupied *before* workflow routing moved it — where the
/// finishing comment's Todos become new tasks (card 129). Captured at toggle time.
#[derive(Clone, Copy)]
pub struct DoneNoteTarget {
    pub task_id: i64,
    pub source_list_id: i64,
}

/// Inline rename target (task 187). Board ids and list ids are not globally unique
/// across a workspace — e.g. board 12 ("Milestones") vs list 12 ("Done") in the
/// Taskitty-Rust database — so the shared signal tags each id with its kind; a bare
/// `Option<i64>` would render both the sidebar board-row input and the list-head
/// input at once whenever the two collide.
#[derive(Clone, Copy, PartialEq)]
pub enum RenameTarget {
    Board(i64),
    List(i64),
}

/// Close every native details-based menu/popover. These menus are deliberately
/// ephemeral: opening them must never trap focus or leave stale controls over
/// another workspace surface.
fn close_open_popovers() {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    let Ok(popovers) = document.query_selector_all("details.dismiss-on-outside[open]") else {
        return;
    };
    for index in 0..popovers.length() {
        if let Some(element) = popovers
            .item(index)
            .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
        {
            let _ = element.remove_attribute("open");
        }
    }
}

/// Closes the stable task context menu overlay if open (task 148). Every path that removes
/// the overlay's `<details>` from the DOM (outside click, Escape, peer menus) must mirror
/// this so model and DOM never disagree about which card owns the open menu.
pub fn close_task_context(m: AppModel) {
    if m.task_context_menu.get_untracked().is_some() {
        m.task_context_menu.set(None);
    }
}

/// Closes the stable board/list surface context menu overlay if open (task 6). Same
/// model/DOM contract as [`close_task_context`]: every dismissal path that removes the
/// overlay's `<details>` from the DOM must mirror this.
pub fn close_surface_context(m: AppModel) {
    if m.surface_context_menu.get_untracked().is_some() {
        m.surface_context_menu.set(None);
    }
}

fn close_transient_surfaces(m: AppModel) {
    close_open_popovers();
    close_task_context(m);
    close_surface_context(m);
    m.settings_open.set(false);
    m.go_to_open.set(false);
    m.comments_task_id.set(None);
    m.comments_pinned.set(false);
    m.done_note_task.set(None);
    m.editing.set(None);
    crate::tk_preview::hide(m);
}

/// Desktop pointer-drag state. WebView2 does not consistently begin native
/// HTML5 drag sessions from an actual mouse gesture, so this is the reliable
/// interaction path for Taskitty's cards and lists.
#[derive(Clone, Copy, PartialEq)]
pub enum PointerDrag {
    Task(i64),
    List(i64),
    Board(i64),
}

impl Default for MainView {
    fn default() -> Self {
        MainView::Boards
    }
}

/// Page size for lazy board loads: initial fill per list and scroll-driven pages.
const LAZY_PAGE_SIZE: i64 = 32;
/// Focus mode trades the normal multi-list memory distribution for a denser
/// single-list workspace. Fetch a larger follow-up batch so its card grid can
/// fill the now-wide visible area without changing ordinary board paging.
const FOCUSED_LAZY_PAGE_SIZE: i64 = 96;
/// Hard cap on resident (cached) cards across all lists of the open board.
const MAX_RESIDENT_TASKS: usize = 192;
/// Resident budget for a single focused list. With only one list visible there
/// are no other lists to evict, so the shared multi-list cap would otherwise stall
/// sequential scroll-through at [`MAX_RESIDENT_TASKS`]; the larger (still bounded)
/// budget lets a long focused list page in comfortably before a jump is needed.
const MAX_RESIDENT_TASKS_FOCUSED: usize = 384;
/// Cap for the card-cover cache (most-recent first).
const COVER_CACHE_CAP: usize = 64;
/// Seed only the likely initial desktop viewport. Real visibility is updated by
/// the board scroller as soon as the user moves horizontally.
pub const INITIAL_VISIBLE_LISTS: usize = 3;

/// Per-list lazy-load state of the open board (`list_id` → entry in
/// [`AppModel::list_state`]). The board graph holds one dense page window per
/// list (`start..start + loaded`), so a deep scrollbar jump does not have to
/// fetch every preceding card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListLoadState {
    /// Authoritative card count for this list (from the backend).
    pub total: i64,
    /// Resident cards currently held in the board graph for this list.
    pub loaded: usize,
    /// Dense position of the first resident card in the current page window.
    pub start: usize,
    /// True while a page fetch for this list is in flight (dedupe guard).
    pub loading: bool,
    /// Target offset of an in-flight direct jump. The current bounded page stays
    /// resident until this replacement arrives, keeping scroll geometry stable.
    pub pending_start: Option<usize>,
    /// LRU tick of the last load/refresh; evicted first when memory pressure hits.
    pub last_used: u32,
}

/// One cached card cover (data URL); `""` = fetched but no usable image bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct CoverEntry {
    pub task_id: i64,
    pub url: String,
}

/// Milliseconds on a clock that works on every target this crate compiles for.
/// `std::time::Instant`/`SystemTime` are *unimplemented* on `wasm32-unknown-unknown`
/// (they panic at runtime), so the browser clock is used there instead.
pub fn now_ms() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as u64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// Open card context menu state for the stable app-root overlay (task 148). The menu renders outside the keyed card subtree so lazy list remounts cannot detach it mid-interaction.
#[derive(Clone)]
pub struct TaskContextMenu {
    /// Snapshot of the task that owns the open menu; actions act on this identity, not DOM ancestry.
    pub task: Task,
    /// List containing the task (for hide-list style actions).
    pub list_id: i64,
    /// Cursor coordinates captured at open time; rendered as `--context-x/--context-y`.
    pub x: f64,
    pub y: f64,
}

/// Open board/list surface context menu state for the stable app-root overlay (task 6).
/// Board and list options menus used to be inline `<details>` in the header/column; they now
/// render outside every keyed subtree so lazy list remounts cannot detach them mid-interaction.
#[derive(Clone)]
pub enum SurfaceContextMenu {
    /// The board options menu (previously the inline `.board-context` details).
    Board { x: f64, y: f64 },
    /// One list column's options menu (previously that column's inline `.list-context` details).
    List { list_id: i64, x: f64, y: f64 },
}

#[derive(Clone, Copy)]
pub struct AppModel {
    /// Sidebar summaries from `list_boards`.
    pub boards: RwSignal<Vec<Board>>,
    /// Shared Notes view/sidebar source of truth.
    pub notes: RwSignal<Vec<Note>>,
    pub selected_note: RwSignal<Option<i64>>,
    /// Commands for the mounted Flow Chart editor from the contextual sidebar.
    pub flow_palette_action: RwSignal<Option<crate::flowchart::FlowPaletteAction>>,
    /// Currently selected board id (0 = none).
    pub selected: RwSignal<i64>,
    /// Sidebar "Search boards…" query; non-empty hides non-matching board rows.
    pub board_search: RwSignal<String>,
    /// List whose header search field is open (None = closed). While active, a
    /// dedicated text field replaces that list's own title and action buttons in
    /// its header and filters only that list's cards — other lists are untouched.
    pub list_search_target: RwSignal<Option<i64>>,
    /// Per-list search queries (`list_id` → query); preserved when switching
    /// between lists so each list keeps its own term.
    pub list_search_query: RwSignal<HashMap<i64, String>>,
    /// Transient single-column board mode. The selected list fills the board
    /// while the remaining visible lists are offered as footer tabs.
    pub focused_list: RwSignal<Option<i64>>,
    /// Open board graph, or None while loading / nothing open. Layout metadata is
    /// always complete; card rows are a bounded resident prefix per list (see
    /// [`open_board_lazy`]) — never the full board once it grows past the cap.
    pub board: RwSignal<Option<Board>>,
    /// Draft "new card" texts per column (`list_id` → text).
    pub drafts: RwSignal<HashMap<i64, String>>,
    /// Pasted images waiting in a quick-add input (`list_id` → data URLs); they
    /// are attached to the card when that draft is submitted (card 89). Multiple
    /// pastes accumulate instead of replacing each other (card 122).
    pub draft_images: RwSignal<HashMap<i64, Vec<String>>>,
    /// The card currently being dragged, shared by all rendered list columns.
    pub dragging_task: RwSignal<Option<i64>>,
    pub pointer_drag: RwSignal<Option<PointerDrag>>,
    pub pointer_drag_origin: RwSignal<Option<(i32, i32)>>,
    pub pointer_drag_position: RwSignal<Option<(i32, i32)>>,
    pub drag_hover_list: RwSignal<Option<i64>>,
    pub drag_hover_task: RwSignal<Option<i64>>,
    pub drag_hover_board: RwSignal<Option<i64>>,
    /// Last time (ms, see [`now_ms`]) the pointer was over a sidebar board row or the move-overlay panel itself.
    /// Keeps `drag_hover_board` alive for a short grace period so a drag can cross the gap
    /// between a row and the floating list picker without it unmounting mid-approach.
    pub drag_hover_match_at: RwSignal<u64>,
    /// `(pointer_x, scroll_left, maximum_scroll_left)` while grabbing otherwise
    /// empty board space. Keeping the bounds here avoids a forced layout read on
    /// every pointer move.
    pub board_pan: RwSignal<Option<(i32, i32, i32)>>,
    /// Cached board scroller for grab-to-pan. Looking it up from `document` on
    /// every pointer move made wide boards visibly hitch.
    pub board_pan_viewport: RwSignal<Option<web_sys::HtmlElement>>,
    pub suppress_card_click: RwSignal<bool>,
    /// Draft text for the "New list" input in the board header.
    pub new_list_text: RwSignal<String>,
    /// Whether the end-of-board list-shaped draft is open. It is intentionally
    /// UI-only until the user confirms a name.
    pub quick_new_list_open: RwSignal<bool>,
    /// Inline rename target (board or list id, tagged by kind — see [`RenameTarget`]) + current text; None = idle.
    pub rename_target: RwSignal<Option<RenameTarget>>,
    pub rename_text: RwSignal<String>,
    /// Task currently open in the editor modal (None = closed).
    pub editing: RwSignal<Option<Task>>,
    /// Selected task and editable prompt for the per-card Cline action.
    pub llm_request: RwSignal<Option<crate::automation::LlmRunRequest>>,
    /// Open card context menu rendered by the stable app-root overlay (task 148); None = closed.
    pub task_context_menu: RwSignal<Option<TaskContextMenu>>,
    /// Open board/list surface context menu rendered by the stable app-root overlay (task 6); None = closed.
    pub surface_context_menu: RwSignal<Option<SurfaceContextMenu>>,
    /// Card whose focused comments surface is open, independent of task details.
    pub comments_task_id: RwSignal<Option<i64>>,
    /// A pinned comments surface stays in its compact corner position.
    pub comments_pinned: RwSignal<bool>,
    /// Board settings uses the same dismissible/pinnable overlay contract as comments.
    pub board_settings_id: RwSignal<Option<i64>>,
    pub board_settings_pinned: RwSignal<bool>,
    /// The profile overlay (the user's own member) is open; launched from the rail avatar.
    pub profile_open: RwSignal<bool>,
    /// Display name of the member marked as "me" in the active workspace ("?" when unset); drives the rail avatar initial.
    pub my_member_name: RwSignal<String>,
    /// The member being viewed in the profile overlay (set by clicking a `.tk-mention`); `None` = own-profile editor. Cleared on close so the next open returns to "Who are you?".
    pub profile_member_id: RwSignal<Option<i64>>,
    // Editor field state (mirrors `editing` while it is Some):
    pub edit_title: RwSignal<String>,
    pub edit_desc: RwSignal<String>,
    /// Due date as a local `datetime-local` value (`YYYY-MM-DDTHH:mm`); "" = none.
    pub edit_due: RwSignal<String>,
    /// Start date as a local `datetime-local` value; "" = none (calendar start chip).
    pub edit_start: RwSignal<String>,
    pub edit_done: RwSignal<bool>,
    /// Newly completed task awaiting an optional completion note; carries the
    /// pre-routing source list for finishing-comment Todos (card 129).
    pub done_note_task: RwSignal<Option<DoneNoteTarget>>,
    /// Doing / on-hold workflow flags of the card being edited.
    pub edit_doing: RwSignal<bool>,
    pub edit_onhold: RwSignal<bool>,
    pub edit_released: RwSignal<bool>,
    /// Tags the user removed from the card being edited during this editor
    /// session (card 282): the save-time auto-assign (card 121) must not put
    /// them back when "Save changes" runs.
    pub edit_dismissed_tag_ids: RwSignal<Vec<i64>>,
    /// Open state of the editor's tag / member / estimate foldouts for the
    /// card being edited (card 305). Tag and member mutations re-open the
    /// modal; keeping these here stops each change collapsing the panel.
    pub edit_tags_open: RwSignal<bool>,
    pub edit_members_open: RwSignal<bool>,
    pub edit_estimate_open: RwSignal<bool>,
    pub new_checklist_text: RwSignal<String>,
    /// Draft text for the "add item" input inside each checklist.
    pub new_todo_text: RwSignal<String>,
    /// Transient message line at the bottom of the window.
    pub status: RwSignal<String>,
    /// Increments for every toast so an older timeout cannot hide a newer one.
    pub status_gen: RwSignal<u32>,
    /// "Go there…" target of the latest card move (None = no pending action).
    pub move_notice: RwSignal<Option<MoveNotice>>,
    pub window_maximized: RwSignal<bool>,
    /// Bumped whenever the board header's content may have changed (data loads, metadata edits — see
    /// [`refresh_board`]). Drives the parity wrapper in `BoardArea` so the *header* DOM subtree is fully rebuilt instead of diffed in place — tachys keeps "static" children from stale snapshots when an opaque child view is rebuilt with the same erased type. Column scrollers deliberately no longer rebuild from this: they persist for the whole open-board session and read `column_space` reactively, so loads never replace a live scroll/focus target.
    pub board_gen: RwSignal<u32>,

    /// Shared per-list row space of the open board: `(list id, rows)` where each row is
    /// `(task id, dense position, content fingerprint, Arc<Task>)`, filtered by the active card filter in exactly one place (the derivation in [`App`]). Column shells and card windows read this instead of deep-cloning `m.board`; a page append then only adds new keys to the keyed window.
    pub column_space: RwSignal<Vec<(i64, crate::board::ColumnRows)>>,
    /// Per-list lazy-load state for the open board (`list_id` → resident prefix /
    /// authoritative total). See [`open_board_lazy`] and [`load_more`].
    pub list_state: RwSignal<HashMap<i64, ListLoadState>>,
    /// Bumped on every board-level fetch; in-flight page responses captured under
    /// an older generation are dropped (a newer open/refresh supersedes them).
    pub lazy_gen: RwSignal<u32>,
    /// Shared detail cache: full card rows that are not resident in the board
    /// graph (evicted or never paged in), keyed by task id. One helper
    /// ([`ensure_detail`]) fills it for editor/detail opens and detached comments.
    pub task_details: RwSignal<HashMap<i64, Task>>,
    /// Task ids whose `task_detail` fetch is currently in flight (dedupe guard).
    pub detail_loading: RwSignal<Vec<i64>>,
    /// Bounded card-cover cache, most-recent first; see [`load_card_cover`].
    pub cover_cache: RwSignal<Vec<CoverEntry>>,
    /// Columns in or just beside the horizontal board viewport. Their task
    /// pages and card covers may stay resident; all other columns are parked.
    pub visible_lists: RwSignal<Vec<i64>>,
    /// Scroll-settle generation and timer guard. Lazy column eviction/loading is
    /// intentionally delayed until horizontal motion pauses so it cannot rebuild
    /// the board DOM in the middle of every scrollbar frame.
    pub visible_lists_scroll_gen: RwSignal<u32>,
    pub visible_lists_timer_pending: RwSignal<bool>,
    /// Last horizontal `.lists` offset per open board (`board_id` -> px). The
    /// parity wrapper replaces the scroller on every lazy load/unload, so it is
    /// captured on scroll and restored one frame after each rebuild.
    pub board_scroll_positions: RwSignal<HashMap<i64, i32>>,
    /// Last vertical `.cards` offset per list (`list_id` -> px); same capture/restore
    /// purpose as [`Self::board_scroll_positions`] for the column scrollers the parity
    /// wrapper replaces on every lazy load/unload. Keyed by id so returning to a board
    /// remembers each column's scroll position.
    pub list_scroll_positions: RwSignal<HashMap<i64, f32>>,
    /// Normalized logical full-list position per list. Unlike physical pixels,
    /// this survives replacement of estimated slots by measured card heights.
    pub list_scroll_progress: RwSignal<HashMap<i64, f32>>,
    /// Incremented only by real vertical list scroll events. Lazy requests
    /// capture it and discard responses if the user moves again in flight.
    pub list_scroll_gen: RwSignal<u32>,
    /// List whose stable Taskitty scrollbar thumb currently owns pointer capture.
    pub active_list_scroll: RwSignal<Option<i64>>,
    /// Active vertical thumb drag: `(list_id, pointer_id, last_pointer_y,
    /// grab_offset_inside_thumb)`. Mapping that pointer position against current
    /// track geometry avoids stale scroll scales when virtual rows change height.
    pub list_scroll_drag: RwSignal<Option<(i64, i32, i32, i32)>>,
    /// Measured outer card height per task (`task_id` -> px, including the column gap).
    /// Feeds the windowed-render spacer math; unmeasured rows fall back to an estimate.
    pub card_heights: RwSignal<HashMap<i64, f32>>,
    /// Mounted-card window per visible list (`list_id` -> half-open index range into that
    /// list's resident rows). Rows outside the range are spacers, not DOM nodes; see
    /// `crate::board::schedule_card_window_update`. Cleared when a board is opened.
    pub card_windows: RwSignal<HashMap<i64, std::ops::Range<usize>>>,
    /// Scroll-settle generation + guard for vertical window recomputes (per-column scroll
    /// events are frequent; at most one recompute+measure pass runs per frame).
    pub card_window_scroll_gen: RwSignal<u32>,
    pub card_window_timer_pending: RwSignal<bool>,
    /// Last horizontal `.roadmap-canvas` offset for the report pane (px). The roadmap rebuilds
    /// its scroller on every filter/data change, so it is captured on scroll and restored one
    /// frame after each rebuild — same pattern as [`Self::board_scroll_positions`].
    pub roadmap_canvas_scroll: RwSignal<f32>,
    /// Last vertical `.roadmap-lane` offset per lane key (`"2026 Q1"` -> px); same capture/restore
    /// purpose for the lane scrollers a report rebuild replaces.
    pub roadmap_lane_scrolls: RwSignal<HashMap<String, f32>>,
    /// Mounted-row window per roadmap lane (`lane_key` -> half-open index range into that lane's
    /// flattened rows). Rows outside the range are spacers, not DOM nodes; see
    /// `crate::report::RoadmapView` (window math shared with board card columns via
    /// `crate::board::compute_card_window`).
    pub roadmap_card_windows: RwSignal<HashMap<String, std::ops::Range<usize>>>,
    /// Bumped on every editor (re)open; same parity-wrapper purpose for the
    /// task editor overlay.
    pub editor_gen: RwSignal<u32>,
    /// Which main area is visible (board / calendar / milestones / report).
    pub active_view: RwSignal<MainView>,
    /// The list currently being dragged to reorder columns (None = idle).
    pub dragging_list: RwSignal<Option<i64>>,
    /// The board currently being dragged to reorder sidebar rows (None = idle).
    pub dragging_board: RwSignal<Option<i64>>,
    /// Card multi-select mode for combining cards (card 123). While active, card
    /// clicks toggle selection instead of opening the editor; a floating action bar
    /// offers "Combine into one".
    pub select_mode: RwSignal<bool>,
    /// Selected task ids in click order; drives the combine action bar.
    pub selected_task_ids: RwSignal<Vec<i64>>,
    /// All milestone categories with nested milestones (global, not per board —
    /// Unity's milestones panel spans the whole workspace).
    pub milestones: RwSignal<Vec<MilestoneCategory>>,
    /// All members of the database (card editor assignee checkboxes).
    pub members: RwSignal<Vec<Member>>,
    /// Active card filters for the open board (Filter panel in the header).
    pub card_filter: RwSignal<crate::board::CardFilter>,
    /// Whether the Filter panel is expanded below the board header.
    pub filter_panel_open: RwSignal<bool>,
    /// Category shown inside the board filter window; survives card-filter refreshes.
    pub filter_section: RwSignal<&'static str>,
    /// Whether the settings overlay (rail-footer gear button) is open.
    pub settings_open: RwSignal<bool>,
    /// Whether the Ctrl+G "Go to" dialog (jump by board/list/task/comment id) is open.
    pub go_to_open: RwSignal<bool>,
    /// Raw text of the Go-to input (`board 3`, `list 6`, `task 181`, `comment 42`).
    pub go_to_query: RwSignal<String>,
    /// Workspaces known to the backend (default first; `active` = open now).
    pub workspaces: RwSignal<Vec<crate::ipc::WorkspaceEntry>>,
    /// Named groups for categorizing workspaces (registry order = display order).
    pub workspace_groups: RwSignal<Vec<crate::ipc::WorkspaceGroup>>,
    /// Hover-preview payload for `#tk:` reference links (None = hidden); see [`crate::tk_preview`].
    pub tk_preview: RwSignal<Option<crate::tk_preview::TkPreview>>,
    /// Display name of the workspace currently open (sidebar header).
    pub active_workspace_name: RwSignal<String>,
    /// User-selected visual theme; persisted locally by the browser shell later.
    pub theme: RwSignal<String>,
    /// Dark mode toggle (persisted as `taskitty.dark`); each light theme's dark
    /// palette is derived by the shared `:root[data-dark]` token block.
    pub dark_mode: RwSignal<bool>,
    /// Wordmark variant from Settings → Appearance (`auto`/`blue`/`yellow`/
    /// `green`); persisted to localStorage.
    pub wordmark: RwSignal<String>,
    /// Notification style for the hover-overlay toast (Settings → Appearance):
    /// `"kitty"` renders the sidekitty sticker with the message in a speech
    /// bubble, `"classic"` keeps the plain text-only card. Kitty is the default;
    /// persisted to localStorage like the other preferences.
    pub notification_style: RwSignal<String>,
    /// Workspace-level auto tag assignment (Settings → Tasks): when a task is
    /// saved, tags suggested from its text are assigned automatically. Combined
    /// with each board's own option — both must be enabled for it to run.
    /// Enabled by default; persisted to localStorage like the other preferences.
    pub auto_assign_tags_ws: RwSignal<bool>,
    /// Per-theme accent overrides (`theme id` → `#rrggbb`) from Settings →
    /// Appearance; persisted to localStorage as JSON and applied on `<html>`.
    pub accent_overrides: RwSignal<HashMap<String, String>>,
    /// Per-theme header-text overrides (`theme id` → `#rrggbb`) from Settings →
    /// Appearance; persisted to localStorage as JSON and applied on `<html>`.
    pub header_text_overrides: RwSignal<HashMap<String, String>>,
}

// ---------------------------------------------------------------------------
// Shared helpers & flows (all take `AppModel` by value — it is `Copy`)
// ---------------------------------------------------------------------------

pub fn set_status(m: AppModel, msg: impl Into<String>) {
    set_status_for(m, msg.into(), 6_000);
}

/// Status for an in-flight operation (e.g. local Whisper transcription). Unlike
/// `set_status` it is not cleared after a few seconds: the message stays until
/// a newer status replaces it, so long-running work never looks dead. The
/// safety timeout only fires when nothing else updated the status first.
pub fn set_busy_status(m: AppModel, msg: impl Into<String>) {
    set_status_for(m, msg.into(), 15 * 60_000);
}

/// Status for a failed operation. Errors stay visible long enough to be read —
/// the default six-second toast was routinely missed next to slow workflows.
pub fn set_error_status(m: AppModel, msg: impl Into<String>) {
    set_status_for(m, msg.into(), 30_000);
}

fn set_status_for(m: AppModel, msg: String, timeout_ms: i32) {
    // A fresh message replaces any pending "Go there…" action so a stale jump
    // target can never surface next to an unrelated toast.
    m.move_notice.set(None);
    m.status.set(msg);
    m.status_gen
        .update(|generation| *generation = generation.wrapping_add(1));
    let generation = m.status_gen.get_untracked();
    if let Some(window) = web_sys::window() {
        let callback = Closure::once_into_js(move || {
            if m.status_gen.get_untracked() == generation {
                m.status.set(String::new());
            }
        });
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            callback.unchecked_ref(),
            timeout_ms,
        );
    }
}

/// Reads a file into a base64 data URL (`data:<mime>;base64,...`) for previews
/// and upload payloads (card 89 paste-image flows).
pub async fn read_file_as_data_url(file: &web_sys::File) -> Result<String, String> {
    let mime = if file.type_().is_empty() {
        "application/octet-stream".to_string()
    } else {
        file.type_().to_string()
    };
    let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|_| "could not read file".to_string())?;
    let buf: js_sys::ArrayBuffer = value.unchecked_into();
    let bytes: Vec<u8> = js_sys::Uint8Array::new(&buf).to_vec();
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

/// Reads a text file (Markdown note import) into a string. The size guard runs
/// before the read so an oversized file is rejected instead of being copied
/// whole into the WebView heap; a UTF-8 BOM is dropped and undecodable bytes
/// fall back to lossy decoding so pasted/Windows-1252 notes still import.
pub async fn read_file_as_text(file: &web_sys::File, max_bytes: u64) -> Result<String, String> {
    if file.size() as u64 > max_bytes {
        return Err(
            format!(
                "file is too large ({} bytes; up to {} allowed)",
                file.size() as u64,
                max_bytes,
            ),
        );
    }
    let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|_| "could not read file".to_string())?;
    let buf: js_sys::ArrayBuffer = value.unchecked_into();
    let bytes: Vec<u8> = js_sys::Uint8Array::new(&buf).to_vec();
    const BOM: [u8; 3] = [0xef, 0xbb, 0xbf];
    let body: Vec<u8> = if bytes.starts_with(&BOM) {
        bytes.iter().skip(BOM.len()).copied().collect()
    } else {
        bytes
    };
    Ok(
        match String::from_utf8(body) {
            Ok(text) => text,
            Err(failed) => String::from_utf8_lossy(failed.as_bytes()).to_string(),
        },
    )
}

/// Splits a `data:` URL into (mime type, base64 payload); None for anything that
/// is not a base64 data URL.
pub fn split_data_url(url: &str) -> Option<(String, String)> {
    let meta = url.strip_prefix("data:")?.split_once(',')?;
    let mime = meta.0.strip_suffix(";base64")?;
    Some((mime.to_string(), meta.1.to_string()))
}

/// File extension for a pasted image based on its mime type (fallback "img").
pub fn image_extension(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        _ => "img",
    }
}

/// A sensible file name for a pasted image — clipboard images carry no user-visible name.
pub fn pasted_image_name(mime: &str) -> String {
    format!(
        "pasted-image-{}.{}",
        chrono::Utc::now().timestamp(),
        image_extension(mime)
    )
}

/// File name for one image of a multi-paste batch (card 122): appends `-N` before
/// the extension so images pasted in the same second stay distinct.
pub fn pasted_image_name_seq(mime: &str, seq: usize) -> String {
    format!(
        "pasted-image-{}-{}.{}",
        chrono::Utc::now().timestamp(),
        seq,
        image_extension(mime)
    )
}

/// Reloads the sidebar summaries.
pub async fn refresh_boards(m: AppModel) -> Result<(), String> {
    let boards = crate::ipc::list_boards().await?;
    m.boards.set(boards);
    Ok(())
}

/// Group ids under `root` including `root` itself (card 171). The sidebar's
/// workspace-group filter matches workspaces filed in the picked folder or any
/// of its subfolders, mirroring the nested group trees of the Workspaces view.
pub fn group_subtree_ids(
    groups: &[crate::ipc::WorkspaceGroup],
    root: i64,
) -> std::collections::HashSet<i64> {
    let mut ids = std::collections::HashSet::new();
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if !ids.insert(id) {
            continue;
        } // cycle guard: a group can never be its own ancestor, but stay safe
        for g in groups.iter().filter(|g| g.parent_id == Some(id)) {
            stack.push(g.id);
        }
    }
    ids
}

/// Workspaces visible under the sidebar's workspace-group filter (card 171).
/// `None` means "all groups"; otherwise a workspace matches when its group is
/// `root` or a descendant of it.
pub fn workspaces_for_group_filter(
    list: &[crate::ipc::WorkspaceEntry],
    groups: &[crate::ipc::WorkspaceGroup],
    filter: Option<i64>,
) -> Vec<crate::ipc::WorkspaceEntry> {
    match filter {
        None => list.to_vec(),
        Some(root) => {
            let subtree = group_subtree_ids(groups, root);
            list.iter()
                .filter(|w| w.group_id.map_or(false, |g| subtree.contains(&g)))
                .cloned()
                .collect()
        }
    }
}

/// Effective sidebar group filter (card 171): the stored selection unless its
/// group no longer exists (deleted via the Workspaces view), which falls back
/// to "all groups" instead of hiding every workspace.
pub fn effective_group_filter(
    groups: &[crate::ipc::WorkspaceGroup],
    filter: Option<i64>,
) -> Option<i64> {
    filter.filter(|id| groups.iter().any(|g| g.id == *id))
}

/// The sidebar picker needs a tree, rather than the slash-delimited strings a
/// native select offers. Keep registry order within each level and include
/// malformed/orphaned entries at the end so a bad registry can never make a
/// workspace group impossible to select.
pub fn workspace_group_picker_entries(
    groups: &[crate::ipc::WorkspaceGroup],
) -> Vec<(crate::ipc::WorkspaceGroup, usize)> {
    fn visit(
        groups: &[crate::ipc::WorkspaceGroup],
        parent_id: Option<i64>,
        depth: usize,
        seen: &mut HashSet<i64>,
        out: &mut Vec<(crate::ipc::WorkspaceGroup, usize)>,
    ) {
        let mut siblings: Vec<_> = groups
            .iter()
            .filter(|group| group.parent_id == parent_id)
            .collect();
        siblings.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
        for group in siblings {
            if !seen.insert(group.id) {
                continue;
            }
            out.push((group.clone(), depth));
            visit(groups, Some(group.id), depth + 1, seen, out);
        }
    }

    let mut out = Vec::with_capacity(groups.len());
    let mut seen = HashSet::with_capacity(groups.len());
    visit(groups, None, 0, &mut seen, &mut out);
    // Registry writes reject cycles, but keep the selector recoverable if an
    // older hand-edited registry contains one or a missing parent id.
    let mut orphans: Vec<_> = groups
        .iter()
        .filter(|group| !seen.contains(&group.id))
        .collect();
    orphans.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
    for group in orphans {
        if seen.insert(group.id) {
            out.push((group.clone(), 0));
        }
    }
    out
}

/// Pins favorited workspaces at the top of a list (card 189). Stable sort, so the
/// relative order of favorites and of non-favorites is preserved.
pub fn favorites_first(list: Vec<crate::ipc::WorkspaceEntry>) -> Vec<crate::ipc::WorkspaceEntry> {
    let mut out = list;
    out.sort_by_key(|w| !w.favorite); // false (favorites) sorts before true
    out
}

/// Builds the actual workspace switcher's titled sections. Native `<optgroup>`
/// labels work with keyboard navigation and screen readers while avoiding the
/// lossy slash-prefixed flat list. Folder titles are full paths, so identically
/// named child folders remain distinguishable.
pub fn workspace_select_groups(
    list: Vec<crate::ipc::WorkspaceEntry>,
    groups: &[crate::ipc::WorkspaceGroup],
) -> Vec<(String, Vec<crate::ipc::WorkspaceEntry>)> {
    let mut buckets: Vec<(Option<i64>, String, Vec<crate::ipc::WorkspaceEntry>)> = Vec::new();
    for workspace in list {
        let (group_id, label) = match workspace.group_id {
            None => (None, "Ungrouped workspaces".to_string()),
            Some(id) => {
                let path = crate::workspace::group_path(groups, id);
                let label = if path.is_empty() {
                    format!("Unavailable group #{id}")
                } else {
                    path
                };
                (Some(id), label)
            }
        };
        if let Some((_, _, entries)) = buckets.iter_mut().find(|(id, _, _)| *id == group_id) {
            entries.push(workspace);
        } else {
            buckets.push((group_id, label, vec![workspace]));
        }
    }

    // Named folders first, alphabetized by their visible path; ungrouped is a
    // deliberate final catch-all so it does not split related project folders.
    buckets.sort_by(|(left_id, left_label, _), (right_id, right_label, _)| {
        left_id
            .is_none()
            .cmp(&right_id.is_none())
            .then_with(|| left_label.to_lowercase().cmp(&right_label.to_lowercase()))
    });
    for (_, _, entries) in &mut buckets {
        entries.sort_by(|left, right| {
            right
                .favorite
                .cmp(&left.favorite)
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                .then_with(|| left.path.to_lowercase().cmp(&right.path.to_lowercase()))
        });
    }
    buckets
        .into_iter()
        .map(|(_, label, entries)| (label, entries))
        .collect()
}

/// Builds the current sidebar workspace options while preserving the active
/// workspace when the selected group filter excludes it. Both the sections and
/// database options are rendered with keyed `<For>` nodes so browser-native
/// selected state cannot stick to a different workspace after options change.
fn sidebar_workspace_groups(
    m: AppModel,
    filter: Option<i64>,
) -> Vec<(String, Vec<crate::ipc::WorkspaceEntry>)> {
    let list = m.workspaces.get();
    let groups = m.workspace_groups.get();
    let mut entries = workspaces_for_group_filter(
        &list,
        &groups,
        effective_group_filter(&groups, filter),
    );
    if let Some(active) = list.iter().find(|workspace| workspace.active).cloned() {
        if !entries.iter().any(|entry| entry.path == active.path) {
            entries.push(active);
        }
    }
    workspace_select_groups(entries, &groups)
}

/// Reloads the list of known workspaces, their named groups and the active workspace's name.
pub async fn refresh_workspaces(m: AppModel) {
    match crate::ipc::list_workspaces().await {
        Ok(list) => {
            if let Some(active) = list.iter().find(|w| w.active) {
                m.active_workspace_name.set(active.name.clone());
            }
            m.workspaces.set(list);
        }
        Err(e) => set_status(m, format!("failed to load workspaces: {e}")),
    }
    match crate::ipc::list_workspace_groups().await {
        Ok(groups) => m.workspace_groups.set(groups),
        // Groups are optional decoration; the workspace list is the source of truth.
        Err(_) => {}
    }
}

/// Browser-shell preference key. Values are a map because board ids are only
/// unique inside one SQLite workspace, not across the whole Taskitty registry.
const LAST_SELECTED_BOARD_STORAGE_KEY: &str = "taskitty.last-selected-board.v1";

/// Returns a persisted board only when it still belongs to the active
/// workspace. Corrupt storage and deleted boards fall back to the caller's
/// normal first-board behavior.
fn saved_board_for_workspace(raw: &str, workspace_path: &str, boards: &[Board]) -> Option<i64> {
    serde_json::from_str::<HashMap<String, i64>>(raw)
        .ok()?
        .get(workspace_path)
        .copied()
        .filter(|id| boards.iter().any(|board| board.id == *id))
}

fn active_workspace_path(m: AppModel) -> Option<String> {
    m.workspaces
        .get_untracked()
        .into_iter()
        .find(|workspace| workspace.active)
        .map(|workspace| workspace.path)
}

fn restored_board_id(m: AppModel, boards: &[Board]) -> Option<i64> {
    let workspace_path = active_workspace_path(m)?;
    let raw = web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item(LAST_SELECTED_BOARD_STORAGE_KEY).ok().flatten())?;
    saved_board_for_workspace(&raw, &workspace_path, boards)
}

fn persist_selected_board(m: AppModel, board_id: i64) {
    // A detached comments window selects its task's board only to render that
    // popout; it must not overwrite the main window's navigation preference.
    if detached_comments_context().is_some() {
        return;
    }
    let Some(workspace_path) = active_workspace_path(m) else {
        return;
    };
    let Some(storage) = web_sys::window().and_then(|window| window.local_storage().ok().flatten()) else {
        return;
    };
    let mut saved = storage
        .get_item(LAST_SELECTED_BOARD_STORAGE_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<HashMap<String, i64>>(&raw).ok())
        .unwrap_or_default();
    saved.insert(workspace_path, board_id);
    if let Ok(raw) = serde_json::to_string(&saved) {
        let _ = storage.set_item(LAST_SELECTED_BOARD_STORAGE_KEY, &raw);
    }
}

fn select_restored_or_first_board(m: AppModel, boards: &[Board]) {
    if let Some(id) = restored_board_id(m, boards).or_else(|| boards.first().map(|board| board.id)) {
        select_board(m, id);
    } else {
        m.selected.set(0);
    }
}

/// Reloads everything that belongs to the active workspace (boards, milestones,
/// members) and re-selects its first board — used after a workspace switch.
pub async fn reload_workspace_data(m: AppModel) {
    m.editing.set(None); // a card from another database would be stale
    m.board.set(None);
    // Lazy-load state belongs to the previous workspace's boards: drop it and
    // invalidate any in-flight pages of the old database.
    m.list_state.set(HashMap::new());
    m.task_details.set(HashMap::new());
    m.detail_loading.set(Vec::new());
    m.cover_cache.set(Vec::new());
    m.visible_lists.set(Vec::new());
    m.board_scroll_positions.set(HashMap::new());
    // Same for the windowed-render caches (a different database means different rows).
    m.list_scroll_positions.set(HashMap::new());
    m.card_heights.set(HashMap::new());
    m.card_windows.set(HashMap::new());
    m.lazy_gen.update(|g| *g = g.wrapping_add(1));
    let boards = match crate::ipc::list_boards().await {
        Ok(boards) => boards,
        Err(e) => {
            set_status(m, format!("failed to load boards after switch: {e}"));
            return;
        }
    };
    // Board ids are scoped to a workspace. Force a real selection transition
    // even when the restored board happens to reuse the previous workspace's
    // numeric id, so filters and lazy loads cannot leak across databases.
    m.selected.set(0);
    m.boards.set(boards.clone());
    select_restored_or_first_board(m, &boards);
    leptos::task::spawn_local(async move {
        if let Ok(v) = crate::ipc::list_milestones().await {
            m.milestones.set(v);
        }
    });
    leptos::task::spawn_local(async move {
        if let Ok(v) = crate::ipc::list_members().await {
            m.members.set(v);
        }
    });
}

/// Reloads the profile identity ("my member") of the active workspace so the
/// rail avatar follows workspace switches; failures stay silent (optional UI).
pub async fn refresh_my_member(m: AppModel) {
    match crate::ipc::get_my_member().await {
        Ok(Some(member)) => m.my_member_name.set(member.name),
        Ok(None) => m.my_member_name.set(String::new()),
        Err(_) => {}
    }
}

/// Switches to the workspace at `path` and reloads all app data from it.
pub async fn switch_to_workspace(m: AppModel, path: String) {
    match crate::ipc::switch_workspace(path).await {
        Ok(entry) => {
            m.active_workspace_name.set(entry.name.clone());
            set_status(m, format!("now in workspace “{}”", entry.name));
            refresh_workspaces(m).await;
            reload_workspace_data(m).await;
            refresh_my_member(m).await;
        }
        Err(e) => set_status(m, format!("cannot open workspace: {e}")),
    }
}

/// Creates a new empty workspace and opens it.
pub async fn create_and_open_workspace(m: AppModel, name: String) {
    match crate::ipc::create_workspace(name).await {
        Ok(entry) => switch_to_workspace(m, entry.path).await,
        Err(e) => set_status(m, format!("cannot create workspace: {e}")),
    }
}

/// Registers an existing database file (picked in the browser or a scan).
pub async fn add_existing_workspace(m: AppModel, path: String) {
    match crate::ipc::add_workspace(path).await {
        Ok(entry) => {
            refresh_workspaces(m).await;
            set_status(m, format!("added workspace “{}”", entry.name));
        }
        Err(e) => set_status(m, format!("cannot add workspace: {e}")),
    }
}

/// Removes a workspace from the list (the database file is never deleted).
pub async fn forget_workspace_flow(m: AppModel, path: String) {
    match crate::ipc::forget_workspace(path).await {
        Ok(()) => {
            refresh_workspaces(m).await;
            set_status(m, "workspace removed from list");
        }
        Err(e) => set_status(m, format!("cannot remove workspace: {e}")),
    }
}

/// Confirmation + removal in one step (usable as a single-expression click handler).
pub fn request_forget_workspace(m: AppModel, name: String, path: String) {
    let msg = format!(
        "Remove “{}” from the workspace list? The database file itself is not deleted.",
        name
    );
    if !confirm(&msg) {
        return;
    }
    leptos::task::spawn_local(async move { forget_workspace_flow(m, path).await });
}

/// Creates a named group for categorizing workspaces. `parent_id` is the id of
/// the parent folder (`None` = top-level).
pub async fn create_group_flow(m: AppModel, name: String, parent_id: Option<i64>) {
    match crate::ipc::create_workspace_group(name, parent_id).await {
        Ok(group) => {
            refresh_workspaces(m).await;
            set_status(m, format!("created group “{}”", group.name));
        }
        Err(e) => set_status(m, format!("cannot create group: {e}")),
    }
}

/// Moves a group to a new parent folder (`None` = top-level). Its workspaces
/// keep their assignment.
pub async fn move_group_flow(m: AppModel, id: i64, parent_id: Option<i64>) {
    match crate::ipc::move_workspace_group(id, parent_id).await {
        Ok(group) => {
            refresh_workspaces(m).await;
            set_status(m, format!("moved group “{}”", group.name));
        }
        Err(e) => set_status(m, format!("cannot move group: {e}")),
    }
}

/// Renames a group (its workspaces keep their assignment).
pub async fn rename_group_flow(m: AppModel, id: i64, name: String) {
    match crate::ipc::rename_workspace_group(id, name).await {
        Ok(group) => {
            refresh_workspaces(m).await;
            set_status(m, format!("renamed group to “{}”", group.name));
        }
        Err(e) => set_status(m, format!("cannot rename group: {e}")),
    }
}

/// Updates a group's optional display style (icon + color) shown on its head.
/// Each argument is tri-state: `None` leaves that field untouched, an empty
/// string clears it (card 180).
pub async fn set_group_style_flow(
    m: AppModel,
    id: i64,
    icon: Option<String>,
    color: Option<String>,
) {
    match crate::ipc::set_workspace_group_style(id, icon, color).await {
        Ok(group) => {
            refresh_workspaces(m).await;
            set_status(m, format!("updated style for group “{}”", group.name));
        }
        Err(e) => set_status(m, format!("cannot update group style: {e}")),
    }
}

/// Deletes a group; its workspaces become ungrouped but stay registered.
pub async fn delete_group_flow(m: AppModel, id: i64) {
    match crate::ipc::delete_workspace_group(id).await {
        Ok(()) => {
            refresh_workspaces(m).await;
            set_status(m, "group deleted");
        }
        Err(e) => set_status(m, format!("cannot delete group: {e}")),
    }
}

/// Confirmation + deletion in one step (usable as a single-expression click handler).
pub fn request_delete_group(m: AppModel, id: i64, name: String) {
    let msg = format!(
        "Delete the “{name}” group? Its subfolders are removed too. Its workspaces stay registered and simply become ungrouped."
    );
    if !confirm(&msg) {
        return;
    }
    leptos::task::spawn_local(async move { delete_group_flow(m, id).await });
}

/// Moves a workspace into a group (`None` = ungrouped).
pub async fn assign_workspace_to_group_flow(m: AppModel, path: String, group_id: Option<i64>) {
    match crate::ipc::assign_workspace_to_group(path, group_id).await {
        Ok(()) => refresh_workspaces(m).await,
        Err(e) => set_status(m, format!("cannot move workspace to group: {e}")),
    }
}

/// Toggles a workspace's favorite (star/pin) flag; favorites are pinned at the top.
pub async fn toggle_favorite_flow(m: AppModel, path: String) {
    match crate::ipc::toggle_workspace_favorite(path).await {
        Ok(entry) => {
            refresh_workspaces(m).await;
            set_status(
                m,
                if entry.favorite {
                    format!("pinned “{}” as favorite", entry.name)
                } else {
                    format!("unpinned “{}” from favorites", entry.name)
                },
            );
        }
        Err(e) => set_status(m, format!("cannot toggle workspace favorite: {e}")),
    }
}

/// Task 6: exports every board of one registered workspace as Markdown files
/// (desktop only — browser mode has no per-workspace export endpoint and the
/// IPC bridge returns a clear error). Downloads each file sequentially so
/// browsers/desktops don't drop rapid programmatic downloads.
pub async fn export_workspace_markdown_flow(m: AppModel, path: String) {
    match crate::ipc::export_workspace_markdown(&path).await {
        Ok(files) if files.is_empty() => set_status(
            m,
            "no Markdown files to export (workspace has no boards)".to_string(),
        ),
        Ok(files) => {
            // Multi-file exports can pause on the browser's automatic-downloads
            // permission prompt (desktop WebView2 / Chromium), so keep a visible
            // hint up while the sequential download loop runs; the completion
            // toast below replaces it.
            if files.len() > 1 {
                set_busy_status(
                    m,
                    format!(
                        "Downloading {} Markdown files… (allow multiple downloads if prompted)",
                        files.len()
                    ),
                );
            }
            if crate::board::download_files_sequential(&files)
                .await
                .is_ok()
            {
                set_status(m, format!("{} Markdown file(s) downloaded", files.len()));
            } else {
                set_status(m, "could not start markdown download".to_string());
            }
        }
        Err(e) => set_status(m, format!("could not export workspace: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Lazy board loading
// ---------------------------------------------------------------------------
// The board graph in [`AppModel::board`] holds only *resident* cards: per list a
// dense position prefix `0..loaded` (tracked in [`AppModel::list_state`]), with
// the total resident count capped at ~[`MAX_RESIDENT_TASKS`]. Layout metadata —
// lists, order, authoritative totals — is always complete, so column layout and
// counts render immediately; card rows page in on demand ([`load_more`] — triggered by
// scrolling to the end of a column's loaded cards, see `crate::board`'s windowed rendering).
// Mutations reconcile through targeted refetches instead of full-board reloads.

/// Structural identity of two board graphs: everything except the resident card
/// rows (which are intentionally partial under lazy loading).
fn board_metadata_changed(old: &Board, new: &Board) -> bool {
    let mut a = old.clone();
    for l in &mut a.lists {
        l.tasks.clear();
    }
    let mut b = new.clone();
    for l in &mut b.lists {
        l.tasks.clear();
    }
    a != b
}

/// Replace list `list_id`'s resident page window with a fetched range and
/// record its offset, authoritative count, and loading state. Page data updates
/// the stable column row-space directly; it must not bump `board_gen`, because
/// that header-generation path also schedules scroll restoration.
fn apply_list_window(m: AppModel, list_id: i64, start: usize, tasks: Vec<Task>, total: i64) {
    let loaded = tasks.len();
    let tick = m.card_window_scroll_gen.get_untracked();
    let changed = m.board.get_untracked().map_or(true, |b| {
        !b.lists
            .iter()
            .find(|l| l.id == list_id)
            .is_some_and(|l| l.tasks == tasks && l.task_total == total)
    });
    if changed {
        m.board.update(move |b| {
            if let Some(b) = b {
                for l in &mut b.lists {
                    if l.id == list_id {
                        l.tasks.clone_from(&tasks);
                        l.task_total = total;
                    }
                }
            }
        });
    }
    m.list_state.update(move |s| {
        if let Some(st) = s.get_mut(&list_id) {
            st.loaded = loaded;
            st.start = start;
            st.total = total;
            st.loading = false;
            st.pending_start = None;
            st.last_used = tick;
        }
    });
    crate::board::schedule_list_scroll_restore(m, list_id);
}

/// Refetch list `list_id`'s resident page window and authoritative
/// total after a card-level mutation — repairs the affected column without
/// touching unloaded cards before or after that page.
pub async fn refresh_one_list(m: AppModel, list_id: i64) {
    let st = match m.list_state.get_untracked().get(&list_id).cloned() {
        Some(st) if !st.loading => st,
        _ => return, // a concurrent fetch for this list is in flight; it reports the same authoritative total.
    };
    let gen = m.lazy_gen.get_untracked();
    let loaded = st.loaded;
    let start = st.start;
    m.list_state.update(|s| {
        if let Some(st) = s.get_mut(&list_id) {
            st.loading = true;
        }
    });
    match crate::ipc::list_page(list_id, start as i64, loaded as i64).await {
        Ok(page) => {
            let current_board = m.board.get_untracked().map(|b| b.id).unwrap_or(0);
            if current_board != 0
                && m.selected.get_untracked() == current_board
                && m.lazy_gen.get_untracked() == gen
            {
                apply_list_window(m, list_id, start, page.tasks, page.task_total);
            } else {
                m.list_state.update(|s| {
                    if let Some(st) = s.get_mut(&list_id) {
                        st.loading = false;
                    }
                });
            }
        }
        Err(e) => {
            set_status(m, format!("could not refresh list: {e}"));
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(&list_id) {
                    st.loading = false;
                }
            });
        }
    }
}

/// Open board `board_id` lazily: layout metadata first (columns + counts appear
/// immediately), then an initial budget-bounded page per list, stopping early on
/// error or when the resident cap is reached. Supersedes any in-flight pages of
/// a previous board state via [`AppModel::lazy_gen`].
pub async fn open_board_lazy(m: AppModel, board_id: i64) {
    m.lazy_gen.update(|g| *g = g.wrapping_add(1));
    let gen = m.lazy_gen.get_untracked();

    let meta = match crate::ipc::board_lists(board_id).await {
        Ok(b) => b,
        Err(e) => {
            set_status(m, format!("failed to open board: {e}"));
            return;
        }
    };
    if m.selected.get_untracked() != board_id || m.lazy_gen.get_untracked() != gen {
        return; // superseded while fetching metadata.
    }

    let changed = m
        .board
        .get_untracked()
        .as_ref()
        .map_or(true, |old| board_metadata_changed(old, &meta));
    m.board.set(Some(meta.clone()));
    let mut state: HashMap<i64, ListLoadState> = HashMap::new();
    for l in &meta.lists {
        state.insert(
            l.id,
            ListLoadState {
                total: l.task_total,
                loaded: 0,
                start: 0,
                loading: false,
                pending_start: None,
                last_used: gen,
            },
        );
    }
    m.list_state.set(state);
    let initial_visible: Vec<i64> = meta
        .lists
        .iter()
        .take(INITIAL_VISIBLE_LISTS)
        .map(|l| l.id)
        .collect();
    m.visible_lists.set(initial_visible.clone());
    // The detail + cover caches belong to the previous board.
    m.task_details.set(HashMap::new());
    m.detail_loading.set(Vec::new());
    m.cover_cache.set(Vec::new());
    // Windowed-render state indexes the previous board's snapshots; drop it. Column scroll
    // offsets and measured heights are keyed by id, so returning to a column keeps them.
    m.card_windows.set(HashMap::new());
    m.card_heights.set(HashMap::new());
    if changed {
        m.board_gen.update(|g| *g = g.wrapping_add(1));
    }

    // Initial fill: only the likely first viewport. The board scroll handler
    // brings further columns in on demand; preloading every list made a wide
    // board expensive before the user had seen it.
    let mut budget: i64 = MAX_RESIDENT_TASKS as i64;
    let plan: Vec<(i64, i64)> = meta
        .lists
        .iter()
        .filter(|l| initial_visible.contains(&l.id) && l.task_total > 0)
        .map(|l| (l.id, l.task_total))
        .collect();
    for (lid, total) in plan {
        if budget <= 0 {
            break;
        } // resident cap reached.
        if m.selected.get_untracked() != board_id || m.lazy_gen.get_untracked() != gen {
            return; // superseded mid-fill.
        }
        let want = LAZY_PAGE_SIZE.min(total).min(budget);
        match crate::ipc::list_page(lid, 0, want).await {
            Ok(page)
                if m.selected.get_untracked() == board_id && m.lazy_gen.get_untracked() == gen =>
            {
                budget -= page.tasks.len() as i64;
                apply_list_window(m, lid, 0, page.tasks, page.task_total);
            }
            Ok(_) => return, // superseded mid-fill.
            Err(e) => {
                set_status(m, format!("could not load board: {e}"));
                return;
            }
        }
    }
}

/// Refetches the open board's layout metadata (lists + authoritative totals),
/// keeps resident cards in place, then refetches each list's resident prefix.
/// This is the "reload" path after structural mutations (add/remove/rename/
/// move list, bulk ops). Bounded: it never loads unloaded tails.
pub async fn refresh_board(m: AppModel) {
    let board_id = m.selected.get_untracked();
    if board_id == 0 {
        return;
    }
    // Supersede in-flight lazy pages from this board's previous state; the
    // prefixes we need are refetched below.
    m.lazy_gen.update(|g| *g = g.wrapping_add(1));
    let gen = m.lazy_gen.get_untracked();

    match crate::ipc::board_lists(board_id).await {
        Ok(mut meta)
            if m.selected.get_untracked() == board_id && m.lazy_gen.get_untracked() == gen =>
        {
            let prev = m.list_state.get_untracked();
            // Lists that currently hold resident cards (their prefixes refetch below).
            let resident: Vec<i64> = prev
                .iter()
                .filter(|(id, st)| st.loaded > 0 && meta.lists.iter().any(|l| l.id == **id))
                .map(|(id, _)| *id)
                .collect();

            let changed = m
                .board
                .get_untracked()
                .as_ref()
                .map_or(true, |old| board_metadata_changed(old, &meta));
            // Graft resident cards onto the fresh metadata so columns keep
            // rendering while their prefixes refetch.
            if let Some(old) = m.board.get_untracked() {
                for l in &mut meta.lists {
                    if let Some(ol) = old.lists.iter().find(|x| x.id == l.id) {
                        l.tasks.clone_from(&ol.tasks);
                    }
                }
            }
            let mut state: HashMap<i64, ListLoadState> = HashMap::new();
            for l in &meta.lists {
                if let Some(st) = prev.get(&l.id) {
                    // Keep the resident prefix (clamped to the fresh total); it refetches below.
                    state.insert(
                        l.id,
                        ListLoadState {
                            total: l.task_total,
                            loaded: (st.loaded as i64).min(l.task_total) as usize,
                            start: st.start.min(l.task_total as usize),
                            loading: false,
                            pending_start: None,
                            last_used: st.last_used.max(gen),
                        },
                    );
                } else {
                    state.insert(
                        l.id,
                        ListLoadState {
                            total: l.task_total,
                            loaded: 0,
                            start: 0,
                            loading: false,
                            pending_start: None,
                            last_used: gen,
                        },
                    );
                }
            }
            // Store data before changing the key. Reversing this order rebuilds
            // the keyed view from the old graph and then leaves it stale.
            m.board.set(Some(meta));
            m.list_state.set(state);
            if changed {
                m.board_gen.update(|g| *g = g.wrapping_add(1));
            }
            for id in resident {
                refresh_one_list(m, id).await;
                if m.selected.get_untracked() != board_id || m.lazy_gen.get_untracked() != gen {
                    return;
                }
            }
        }
        Ok(_) => {} // superseded — the newer open/refresh owns the UI now.
        Err(e) => set_status(m, format!("failed to open board: {e}")),
    }
}

pub fn select_board(m: AppModel, id: i64) {
    let same = m.selected.get_untracked() == id;
    if same {
        if m.board.get_untracked().is_none() {
            leptos::task::spawn_local(async move { open_board_lazy(m, id).await });
        }
        return;
    }
    m.selected.set(id);
    persist_selected_board(m, id);
    // A card context menu belongs to the board it was opened on; switching boards closes it.
    close_task_context(m);
    // Surface (board/list) menus belong to the previous board too — same cleanup rule.
    close_surface_context(m);
    // Filters persist per board in browser storage; they never leak ids into a
    // different board and do not mutate the Unity-compatible SQLite schema.
    m.card_filter.set(crate::board::load_saved_filter(id));
    m.filter_panel_open.set(false);
    m.filter_section.set("search");
    m.list_search_target.set(None);
    m.focused_list.set(None);
    // Leave the existing board rendered during loading. Apart from avoiding a
    // distracting blank state, this prevents a transient failed/stale refresh
    // from stranding the UI on "No board selected"; its in-flight lazy pages are
    // superseded by [`open_board_lazy`]'s generation bump.
    leptos::task::spawn_local(async move { open_board_lazy(m, id).await });
}

/// "Go there…" action from the card-move notification (card 110): centers the
/// destination list in the board viewport, switching boards first when the card
/// moved to a different one.
pub fn go_to_moved_list(m: AppModel, notice: MoveNotice) {
    m.move_notice.set(None);
    // The board viewport only exists while the Boards view is active; jump back
    // to it first so centering can find (and retry on) the column shell.
    if m.active_view.get_untracked() != MainView::Boards {
        m.active_view.set(MainView::Boards);
    }
    let same_board = m.selected.get_untracked() == notice.board_id;
    if !same_board {
        select_board(m, notice.board_id);
        // The board DOM is rebuilt asynchronously by the lazy load (a fresh board
        // may page in slowly), so retry until the destination column shell exists.
        wait_then_center_list(m, notice.list_id, 60);
    } else if !crate::board::center_on_list(notice.list_id) {
        wait_then_center_list(m, notice.list_id, 25);
    }
}

/// Retries [`crate::board::center_on_list`] on a timer — the destination column
/// (or its scroller) may not be mounted yet right after a board switch.
fn wait_then_center_list(m: AppModel, list_id: i64, attempts_left: u32) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if !crate::board::center_on_list(list_id) && attempts_left > 1 {
            wait_then_center_list(m, list_id, attempts_left - 1);
        }
    });
    let _ =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 120);
}

/// Retries [`crate::workspace::center_on_workspace_group`] on a timer — the Workspaces view (and its group blocks) may not be mounted yet right after a view switch. Surfaces "not found" when every attempt misses.
fn wait_then_center_group(m: AppModel, group_key: String, attempts_left: u32) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if !crate::workspace::center_on_workspace_group(&group_key) {
            if attempts_left > 1 {
                wait_then_center_group(m, group_key.clone(), attempts_left - 1);
            } else {
                set_status(m, format!("Workspace group #{group_key} not found"));
            }
        }
    });
    let _ =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 120);
}

pub async fn create_new_board(m: AppModel, name: String) {
    crate::ipc::dbg_log(&format!("create_board start name={name:?}")).await;
    match crate::ipc::create_board(name, None).await {
        Ok(new_id) => {
            // Open the board directly. Selecting only after refreshing the
            // sidebar made a successful DB write look like a failed creation
            // whenever the follow-up list request was delayed or failed.
            m.selected.set(new_id);
            // New boards have no saved filter yet.
            m.card_filter.set(crate::board::CardFilter::default());
            m.filter_panel_open.set(false);
            m.list_search_target.set(None);
            open_board_lazy(m, new_id).await;
            set_status(m, "Board created");
            crate::ipc::dbg_log(&format!("create_board applied id={new_id}")).await;
            if let Err(e) = refresh_boards(m).await {
                set_status(m, format!("board created; sidebar refresh failed: {e}"));
            }
        }
        Err(e) => set_status(m, format!("could not create board: {e}")),
    }
}

pub async fn remove_board_flow(m: AppModel, id: i64) {
    crate::ipc::dbg_log(&format!("remove_board start id={id}")).await;
    match crate::ipc::remove_board(id).await {
        Ok(()) => {
            if let Err(e) = refresh_boards(m).await {
                set_status(m, e);
                return;
            }
            if m.selected.get() == id {
                m.selected.set(0);
                m.board.set(None);
            }
            set_status(m, "Board deleted");
            crate::ipc::dbg_log(&format!("remove_board applied id={id}")).await;
        }
        Err(e) => set_status(m, format!("could not delete board: {e}")),
    }
}

/// Number of resident cards currently held in the open board graph.
fn resident_count(m: AppModel) -> usize {
    m.board
        .get_untracked()
        .map(|b| b.lists.iter().map(|l| l.tasks.len()).sum::<usize>())
        .unwrap_or(0)
}

/// Resident-card budget for a list being loaded, accounting for focus mode. When
/// `focused` is true only that one list is ever resident, so it may hold the larger
/// [`MAX_RESIDENT_TASKS_FOCUSED`] batch instead of the shared [`MAX_RESIDENT_TASKS`]
/// cap — there are no other lists to evict to make room, and capping a single focused
/// list at 192 would stall sequential scroll-through of a long list. The budget is
/// bounded either way; deep content still arrives via the jump path.
fn resident_budget(focused: bool) -> usize {
    if focused {
        MAX_RESIDENT_TASKS_FOCUSED
    } else {
        MAX_RESIDENT_TASKS
    }
}

/// Free up resident budget by clearing the coldest list's cards (other than
/// `exclude`). Layout metadata and authoritative totals are kept, so columns
/// stay laid out and their prefixes refetch on demand. Returns whether anything
/// was evicted.
fn evict_oldest_list_tasks(m: AppModel, exclude: Option<i64>) -> bool {
    let mut best: Option<(u32, i64)> = None;
    for (id, st) in m.list_state.get_untracked().iter() {
        if st.loaded == 0
            || st.loading
            || Some(*id) == exclude
            || m.visible_lists.get_untracked().contains(id)
        {
            continue;
        }
        match best {
            None => best = Some((st.last_used, *id)),
            Some((bu, _)) if st.last_used < bu => best = Some((st.last_used, *id)),
            _ => {}
        }
    }
    let Some((_, id)) = best else { return false };
    m.board.update(|b| {
        if let Some(b) = b {
            for l in &mut b.lists {
                if l.id == id {
                    l.tasks.clear();
                }
            }
        }
    });
    m.list_state.update(|s| {
        if let Some(st) = s.get_mut(&id) {
            st.loaded = 0;
            st.start = 0;
        }
    });
    true
}

/// Updates the set of columns in/near the horizontal viewport. List pages and
/// cover data for columns outside that window are deliberately released. The
/// small overscan set is supplied by the DOM scroll handler, so moving one
/// column does not constantly unload/reload its immediate neighbour.
pub fn set_visible_lists(m: AppModel, mut ids: Vec<i64>) {
    ids.sort_unstable();
    ids.dedup();
    if m.visible_lists.get_untracked() == ids {
        return;
    }
    m.visible_lists.set(ids.clone());
    let visible: HashSet<i64> = ids.iter().copied().collect();

    // Never discard a drag source mid-gesture; the next scroll settles the
    // cache after the drop/cancel. Editors own a separate Task snapshot.
    if m.dragging_task.get_untracked().is_none() && m.dragging_list.get_untracked().is_none() {
        let mut released_tasks = Vec::new();
        m.board.update(|board| {
            let Some(board) = board else { return };
            for list in &mut board.lists {
                if !visible.contains(&list.id) && !list.tasks.is_empty() {
                    released_tasks.extend(list.tasks.iter().map(|task| task.id));
                    list.tasks.clear();
                }
            }
        });
        if !released_tasks.is_empty() {
            m.list_state.update(|states| {
                for (id, state) in states.iter_mut() {
                    if !visible.contains(id) {
                        state.loaded = 0;
                        state.start = 0;
                    }
                }
            });
            m.cover_cache
                .update(|covers| covers.retain(|cover| !released_tasks.contains(&cover.task_id)));
        }
    }

    // First arrival in a column automatically restores its first bounded page.
    // Calls are deduped by `load_more`'s per-list loading flag.
    for list_id in ids {
        if m.list_state
            .get_untracked()
            .get(&list_id)
            .is_some_and(|state| state.loaded == 0 && state.total > 0 && !state.loading)
        {
            leptos::task::spawn_local(async move { load_more(m, list_id).await });
        }
    }
}

/// Enters the single-list workspace and immediately tops up that list with a
/// focused-size page. `set_visible_lists` may also schedule a restore when the
/// list was parked; [`load_more`] deduplicates the two requests via `loading`.
pub fn focus_list(m: AppModel, list_id: i64) {
    m.focused_list.set(Some(list_id));
    set_visible_lists(m, vec![list_id]);
    leptos::task::spawn_local(async move { load_more(m, list_id).await });
}

/// Decides whether an in-flight lazy page may still be applied when it returns.
/// Every guard must hold; scroll invalidation is the only one relaxed for
/// initial-restore pages (a column with no resident cards): their fetch target
/// is fixed at the column head, so a concurrent vertical scroll can never make
/// them stale — dropping them would leave a visible empty column with no
/// re-trigger and starve it under continuous scrolling. Scroll position itself
/// stays correct because `schedule_list_scroll_restore` re-applies the latest
/// remembered position after apply; `graph_unchanged` still requires the
/// resident prefix to be exactly as when the fetch started, so concurrent
/// mutations or a second load filling the column in flight are dropped as before.
fn page_apply_allowed(
    lazy_gen_unchanged: bool,
    scroll_gen_unchanged: bool,
    initial_restore: bool,
    graph_unchanged: bool,
) -> bool {
    lazy_gen_unchanged && graph_unchanged && (initial_restore || scroll_gen_unchanged)
}

/// Loads the next page of list `list_id` (scrolling to the end of a column's loaded cards, or a first arrival in a column).
/// Deduped via [`ListLoadState::loading`], bounded by
/// [`MAX_RESIDENT_TASKS`] (evicting another coldest list first — never the one
/// being loaded, to avoid thrash), and stops at list exhaustion. A page is only
/// applied if nothing else changed that list's resident prefix in flight; a
/// stale page would corrupt dense ordering, so it is dropped instead (the user
/// can re-trigger). Initial-restore pages are exempt from scroll invalidation —
/// see [`page_apply_allowed`].
pub async fn load_more(m: AppModel, list_id: i64) {
    let board_id = m.board.get_untracked().map(|b| b.id).unwrap_or(0);
    if board_id == 0 || board_id != m.selected.get_untracked() {
        return;
    }

    let st = match m.list_state.get_untracked().get(&list_id).cloned() {
        Some(st) if !st.loading && ((st.start + st.loaded) as i64) < st.total => st,
        _ => return, // in flight or exhausted.
    };
    let gen = m.lazy_gen.get_untracked();
    let expected_loaded = st.loaded;

    let expected_offset = st.start + st.loaded;
    let page_size = if m.focused_list.get_untracked() == Some(list_id) {
        FOCUSED_LAZY_PAGE_SIZE
    } else {
        LAZY_PAGE_SIZE
    };
    let focused = m.focused_list.get_untracked() == Some(list_id);
    // In focus mode only this one list is resident, so it gets the larger budget
    // ([`resident_budget`]) rather than the shared multi-list cap — there are no
    // other lists to evict to make room.
    let budget = resident_budget(focused);
    let mut limit = page_size.min(st.total - expected_offset as i64);
    if resident_count(m) + limit as usize > budget {
        evict_oldest_list_tasks(m, Some(list_id));
        let room = (budget as i64).saturating_sub(resident_count(m) as i64);
        if room <= 0 {
            if !focused {
                set_status(m, "memory cap reached — load other lists' cards first");
            }
            return;
        }
        limit = limit.min(room);
    }

    let tick = m.card_window_scroll_gen.get_untracked();
    let scroll_gen = m.list_scroll_gen.get_untracked();
    // A page fetched for an empty column restores its first cards (fixed target at the head).
    let initial_restore = expected_loaded == 0;
    m.list_state.update(|s| {
        if let Some(st) = s.get_mut(&list_id) {
            st.loading = true;
            st.pending_start = None;
            st.last_used = tick;
        }
    });
    match crate::ipc::list_page(list_id, expected_offset as i64, limit).await {
        Ok(page) => {
            let apply = page_apply_allowed(
                m.lazy_gen.get_untracked() == gen,
                m.list_scroll_gen.get_untracked() == scroll_gen,
                initial_restore,
                m.selected.get_untracked() == board_id
                    && m.board.get_untracked().is_some_and(|b| {
                        b.id == board_id
                            && b.lists
                                .iter()
                                .find(|l| l.id == list_id)
                                .is_some_and(|l| l.tasks.len() == expected_loaded)
                    }),
            );
            if !apply {
                m.list_state.update(|s| {
                    if let Some(st) = s.get_mut(&list_id) {
                        st.loading = false;
                    }
                });
                crate::board::schedule_card_window_update(m);
                return; // a concurrent mutation touched this list's prefix; drop the stale page.
            }
            let (n, total) = (page.tasks.len(), page.task_total);
            m.board.update(move |b| {
                if let Some(b) = b {
                    for l in &mut b.lists {
                        if l.id == list_id {
                            l.tasks.extend(page.tasks.iter().cloned());
                        }
                    }
                }
            });
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(&list_id) {
                    st.loaded = expected_loaded + n;
                    st.total = total;
                    st.loading = false;
                    st.last_used = tick;
                }
            });
            crate::board::schedule_list_scroll_restore(m, list_id);
        }
        Err(e) => {
            set_status(m, format!("could not load more cards: {e}"));
            m.list_state.update(|s| {
                if let Some(st) = s.get_mut(&list_id) {
                    st.loading = false;
                }
            });
        }
    }
}

/// Replaces a list's bounded resident page with the cards around `start`.
/// This is used for scrollbar jumps: fetching one page at a deep offset is both
/// faster and safer than walking every earlier page into memory.
pub async fn jump_to_list_window(m: AppModel, list_id: i64, start: usize) {
    let board_id = m.board.get_untracked().map(|board| board.id).unwrap_or(0);
    if board_id == 0 || board_id != m.selected.get_untracked() {
        return;
    }
    let st = match m.list_state.get_untracked().get(&list_id).cloned() {
        Some(st) if !st.loading && st.total > 0 => st,
        _ => return,
    };
    let start = start.min(st.total.saturating_sub(1) as usize);
    if start >= st.start && start < st.start.saturating_add(st.loaded) {
        return;
    }
    let gen = m.lazy_gen.get_untracked();
    let limit = LAZY_PAGE_SIZE.min(st.total - start as i64);
    // Keep the current bounded page resident until its replacement arrives.
    // Removing it first changes scrollHeight during the held gesture; the
    // viewport-level skeleton overlay communicates this pending jump without
    // contributing any new flow geometry or resident task memory.
    m.list_state.update(|states| {
        if let Some(state) = states.get_mut(&list_id) {
            state.loading = true;
            state.pending_start = Some(start);
        }
    });
    crate::board::schedule_list_scroll_restore(m, list_id);
    let scroll_gen = m.list_scroll_gen.get_untracked();
    match crate::ipc::list_page(list_id, start as i64, limit).await {
        Ok(page)
            if m.lazy_gen.get_untracked() == gen
                && m.selected.get_untracked() == board_id
                && m.list_scroll_gen.get_untracked() == scroll_gen =>
        {
            apply_list_window(m, list_id, start, page.tasks, page.task_total);
        }
        Ok(_) => {
            m.list_state.update(|states| {
                if let Some(state) = states.get_mut(&list_id) {
                    state.loading = false;
                    state.pending_start = None;
                }
            });
            crate::board::schedule_card_window_update(m);
        }
        Err(error) => {
            set_status(m, format!("could not jump to visible cards: {error}"));
            m.list_state.update(|states| {
                if let Some(state) = states.get_mut(&list_id) {
                    state.loading = false;
                    state.pending_start = None;
                }
            });
        }
    }
}

/// Patches the resident graph in place with one authoritative card row: it is
/// replaced wherever it lives and moved to its dense position within its list —
/// but only while that position stays inside the resident window (a row from an
/// evicted tail must not be grafted into a prefix). Bumps
/// [`AppModel::board_gen`] only when content actually changed, so the parity
/// wrapper rebuilds columns on real changes only.
pub fn sync_task_local(m: AppModel, t: Task) {
    let before = m.board.get_untracked(); // bounded clone (≤ MAX_RESIDENT_TASKS cards).
    let in_window = m
        .list_state
        .get_untracked()
        .get(&t.list_id)
        .map(|st| {
            let position = t.position as usize;
            position >= st.start && position < st.start.saturating_add(st.loaded)
        })
        .unwrap_or(false);
    m.board.update(move |b| {
        if let Some(b) = b {
            for l in &mut b.lists {
                if let Some(p) = l.tasks.iter().position(|x| x.id == t.id) {
                    l.tasks.remove(p);
                }
            }
            // The card is only re-inserted when it belongs to a resident window;
            // otherwise its authoritative row lives solely in the detail cache.
            if in_window {
                if let Some(l) = b.lists.iter_mut().find(|l| l.id == t.list_id) {
                    let start = m
                        .list_state
                        .get_untracked()
                        .get(&t.list_id)
                        .map(|state| state.start)
                        .unwrap_or(0);
                    let idx = (t.position as usize)
                        .saturating_sub(start)
                        .min(l.tasks.len());
                    l.tasks.insert(idx, t);
                }
            } else {
                // `t` was moved into the closure — drop it explicitly.
                drop(t);
            }
        }
    });
    if m.board.get_untracked() != before {
        m.board_gen.update(|g| *g = g.wrapping_add(1));
    }
}

/// Removes one card from the resident graph and shared detail cache (after a delete).
pub fn remove_task_local(m: AppModel, task_id: i64) {
    let before = m.board.get_untracked();
    m.board.update(|b| {
        if let Some(b) = b {
            for l in &mut b.lists {
                while let Some(p) = l.tasks.iter().position(|x| x.id == task_id) {
                    l.tasks.remove(p);
                }
            }
        }
    });
    m.task_details.update(|d| {
        d.remove(&task_id);
    });
    if m.board.get_untracked() != before {
        m.board_gen.update(|g| *g = g.wrapping_add(1));
    }
}

/// Reconciles a card-level mutation that may move the card (workflow routing:
/// done/doing/on-hold toggles, moves): refetches the authoritative row + detail
/// cache entry, patches the resident graph, then refetches only the affected
/// lists' prefixes (source and destination). Bounded — never loads unloaded tails.
pub async fn reconcile_task(m: AppModel, task_id: i64) {
    // Where the card currently sits in the resident graph (may be evicted → None).
    let old_list = m.board.get_untracked().and_then(|b| {
        b.lists
            .iter()
            .find_map(|l| l.tasks.iter().find(|t| t.id == task_id).map(|_| l.id))
    });
    match crate::ipc::task_detail(task_id).await {
        Ok(t) => {
            let new_list = t.list_id;
            m.task_details.update(|d| {
                d.insert(task_id, t.clone());
            });
            // If the card now sits exactly at dense index `loaded` (e.g. an append to a fully resident list), grow that window by one so the prefix refetch below includes it. Deeper tails stay on disk until paged in.
            if let Some(st) = m.list_state.get_untracked().get(&new_list).cloned() {
                if (st.start + st.loaded) as i64 == t.position && !st.loading {
                    m.list_state.update(|s| {
                        if let Some(st) = s.get_mut(&new_list) {
                            st.loaded = (st.loaded + 1).min(st.total as usize);
                        }
                    });
                }
            }
            sync_task_local(m, t);
            // Refresh the affected lists' prefixes exactly once each (a card that
            // stays in its list affects only that one).
            let affected = if old_list == Some(new_list) {
                vec![new_list]
            } else {
                [old_list, Some(new_list)].into_iter().flatten().collect()
            };
            for id in affected {
                refresh_one_list(m, id).await;
            }
        }
        Err(e) => set_status(m, format!("could not reconcile card: {e}")),
    }
}

/// Shared detail-attachment path for non-structural mutations (scalar saves,
/// comments, checklists, tags, attachments, covers): refetches the one
/// authoritative row and patches resident graph + shared cache in place. Does
/// not touch list prefixes or totals — use [`reconcile_task`] for mutations
/// that may move cards across lists.
pub async fn refresh_task_details(m: AppModel, task_id: i64) {
    match crate::ipc::task_detail(task_id).await {
        Ok(t) => {
            m.task_details.update(|d| {
                d.insert(task_id, t.clone());
            });
            sync_task_local(m, t);
        }
        Err(e) => set_status(m, format!("could not refresh card: {e}")),
    }
}

/// Looks up a card row by id: resident board graph first, then the shared
/// detail cache.
pub fn find_resident_or_cached(m: AppModel, task_id: i64) -> Option<Task> {
    let from_board = m.board.get_untracked().and_then(|b| {
        b.lists
            .iter()
            .find_map(|l| l.tasks.iter().find(|t| t.id == task_id).cloned())
    });
    from_board.or_else(|| m.task_details.get_untracked().get(&task_id).cloned())
}

/// Ensures a full row for `task_id` exists (fetching into the shared detail
/// cache when absent/evicted) — the single path used by editor/detail opens and
/// the detached comments surface. Concurrent fetches for the same id are deduped
/// via [`AppModel::detail_loading`]; reactive surfaces re-read the cache once
/// the in-flight write lands.
pub async fn ensure_detail(m: AppModel, task_id: i64) {
    if find_resident_or_cached(m, task_id).is_some() {
        return;
    } // resident or cached.
    if m.detail_loading.get_untracked().contains(&task_id) {
        return;
    } // a concurrent fetch will republish via the cache.
    m.detail_loading.update(|v| v.push(task_id));
    match crate::ipc::task_detail(task_id).await {
        Ok(t) => m.task_details.update(|d| {
            d.insert(task_id, t);
        }),
        Err(e) => set_status(m, format!("could not load card details: {e}")),
    }
    m.detail_loading.update(|v| v.retain(|x| *x != task_id));
}

/// Drop any cached cover for a task (after its cover or attachments change) so the next render refetches it.
pub fn invalidate_cover(m: AppModel, task_id: i64) {
    m.cover_cache.update(|c| c.retain(|e| e.task_id != task_id));
}

/// Returns a cached cover data URL for `task_id` if present (`Some("")` = fetched, no usable image).
/// Tracked read: reactive consumers (card/report cover blocks) re-render when the cache changes.
pub fn cover_cached(m: AppModel, task_id: i64) -> Option<String> {
    m.cover_cache
        .get()
        .iter()
        .find(|e| e.task_id == task_id)
        .map(|e| e.url.clone())
}

/// Fetches a card's cover (when not already cached — including the "no image"
/// sentinel) into the bounded most-recent cache. Covers stay separate lazy
/// assets, never embedded in card rows.
pub async fn load_card_cover(m: AppModel, task_id: i64) {
    if m.cover_cache
        .get_untracked()
        .iter()
        .any(|e| e.task_id == task_id)
    {
        return;
    } // cached (possibly the no-image sentinel).
    match crate::ipc::card_cover(task_id).await {
        Ok(Some(attachment)) => {
            let url = attachment
                .file
                .as_deref()
                .and_then(crate::board::cover_image_data_url)
                .unwrap_or_default();
            store_cover(m, task_id, url);
        }
        Ok(None) => store_cover(m, task_id, String::new()), // sentinel: fetched but no usable image.
        Err(e) => set_status(m, format!("could not load card cover: {e}")),
    }
}

fn store_cover(m: AppModel, task_id: i64, url: String) {
    m.cover_cache.update(|c| {
        c.retain(|e| e.task_id != task_id);
        c.insert(0, CoverEntry { task_id, url }); // most recent first.
        if c.len() > COVER_CACHE_CAP {
            c.truncate(COVER_CACHE_CAP);
        }
    });
    // A cover image changes the card's rendered height; re-measure so windowed spacers stay true.
    crate::board::schedule_card_window_update(m);
}

pub async fn commit_rename_board(m: AppModel, id: i64) {
    let name = m.rename_text.get().trim().to_string();
    m.rename_target.set(None);
    let unchanged = m
        .boards
        .get()
        .iter()
        .find(|b| b.id == id)
        .map(|b| b.name.clone())
        == Some(name.clone());
    if name.is_empty() || unchanged {
        return;
    }
    match crate::ipc::rename_board(id, name).await {
        Ok(()) => {
            let _ = refresh_boards(m).await;
        }
        Err(e) => set_status(m, format!("could not rename board: {e}")),
    }
}

/// Opens the editor modal for `task`, initialising the field signals.
pub fn open_editor(m: AppModel, t: Task) {
    // Card 282: tag removals belong to the open editing session of one card.
    // Re-opening the same card (a nested mutation refreshed the modal) keeps
    // them so the following "Save changes" cannot re-add a tag the user just
    // removed; a session for another card starts clean.
    if m.editing.get_untracked().map(|prev| prev.id) != Some(t.id) {
        m.edit_dismissed_tag_ids.set(Vec::new());
        m.edit_tags_open.set(false);
        m.edit_members_open.set(false);
        m.edit_estimate_open.set(false);
    }
    let names = tk_names(&m);
    m.edit_title.set(crate::markdown::display_mentions(&t.name, &names));
    m.edit_desc.set(crate::markdown::display_mentions(&t.description.clone().unwrap_or_default(), &names));
    m.edit_due.set(due_to_local_input(&t));
    m.edit_start.set(start_to_local_input(&t));
    m.edit_done.set(t.done);
    m.edit_doing.set(t.doing);
    m.edit_onhold.set(t.on_hold);
    m.edit_released.set(t.released);
    m.new_checklist_text.set(String::new());
    m.new_todo_text.set(String::new());
    m.editing.set(Some(t));
    // Change the key only after storing the fresh snapshot.
    m.editor_gen.update(|g| *g = g.wrapping_add(1));
}

/// Re-syncs the modal with a fresh row for task `id` after mutations — from the
/// resident graph or shared detail cache; if the card is not resident at all
/// (evicted tail) it is fetched first so field edits never clobber concurrent saves.
pub async fn reopen_editor(m: AppModel, id: i64) {
    let t = match find_resident_or_cached(m, id) {
        Some(t) => t,
        None => {
            ensure_detail(m, id).await;
            match find_resident_or_cached(m, id) {
                Some(t) => t,
                None => {
                    set_status(m, "could not refresh this card".to_string());
                    return;
                }
            }
        }
    };
    // Card 305: the re-open replaces the modal DOM, which resets its scroll
    // offset. Carry the offset over and restore it once the new modal is
    // mounted (Leptos flushes before the next frame).
    let scroll_top = editor_scroll_element().map(|el| el.scroll_top());
    open_editor(m, t);
    if let (Some(top), Some(window)) = (scroll_top.filter(|top| *top > 0), web_sys::window()) {
        let frame = Closure::once(move |_ts: f64| {
            if let Some(el) = editor_scroll_element() {
                el.set_scroll_top(top);
            }
        });
        let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
        frame.forget();
    }
}

/// The task editor's scroll container, while the modal is open.
fn editor_scroll_element() -> Option<web_sys::Element> {
    web_sys::window()?.document()?.query_selector(".overlay > .editor").ok().flatten()
}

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

fn event_target_checked<T: wasm_bindgen::JsCast>(ev: &T) -> bool {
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
fn main_view_from_key(key: &str) -> Option<MainView> {
    Some(match key {
        "boards" | "board" => MainView::Boards,
        "calendar" => MainView::Calendar,
        "milestones" => MainView::Milestones,
        "mindmap" => MainView::MindMap,
        "flowchart" => MainView::Flowchart,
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
async fn find_board_for_list(m: AppModel, list_id: i64) -> Result<i64, String> {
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
fn center_on_list_in_board(m: AppModel, board_id: i64, list_id: i64) {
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

// ---------------------------------------------------------------------------
// Ctrl+G "Go to": jump by board/list/task/comment id (Task 181)
// ---------------------------------------------------------------------------

/// Target of a Go-to query (Ctrl+G / Cmd+G).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoToTarget {
    Board(i64),
    List(i64),
    Task(i64),
    Comment(i64),
}

fn digits_only(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Reads a browser deep link without treating arbitrary URL text as a command.
/// Both `/task=262` and the conventional `?task=262` form are accepted.
fn browser_deep_link_task_id() -> Option<i64> {
    let location = web_sys::window()?.location();
    let path = location.pathname().ok()?;
    let raw = path
        .strip_prefix("/task=")
        .map(str::to_owned)
        .or_else(|| location.search().ok()?.strip_prefix("?task=").map(str::to_owned))?;
    if !digits_only(&raw) { return None; }
    raw.parse::<i64>().ok().filter(|id| *id > 0)
}

/// Parses the raw text of a Go-to input into a target. Accepted forms (case-
/// insensitive): `board 3`, `list 6` (`column 6`), `task 181` (`card 181`),
/// `comment 42`; in-card reference syntax `#tk:board:3` / `#tk:list:6` /
/// `#tk:task:153`; and a bare number, which is treated as a task id.
pub fn parse_go_to(raw: &str) -> Option<GoToTarget> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }

    // In-card reference syntax (#tk:<kind>:<id>, mirroring the markdown tokens).
    if let Some(rest) = text.strip_prefix('#') {
        let lower = rest.to_ascii_lowercase();
        if let Some(body) = lower.strip_prefix("tk:") {
            for kind in ["board", "list", "task"] {
                if let Some(num) = body.strip_prefix(kind).and_then(|s| s.strip_prefix(':')) {
                    if digits_only(num) {
                        return match (kind, num.parse::<i64>()) {
                            ("board", Ok(id)) => Some(GoToTarget::Board(id)),
                            ("list", Ok(id)) => Some(GoToTarget::List(id)),
                            ("task", Ok(id)) => Some(GoToTarget::Task(id)),
                            _ => None,
                        };
                    }
                }
            }
        }
        return None; // starts with '#' but is not a #tk: reference → invalid
    }

    let mut parts = text.split_whitespace();
    match (parts.next(), parts.next()) {
        (Some(word), Some(id)) if digits_only(id) => {
            let id: i64 = id.parse().ok()?;
            Some(match word.to_ascii_lowercase().as_str() {
                "board" | "boards" => GoToTarget::Board(id),
                "list" | "lists" | "column" => GoToTarget::List(id),
                "task" | "tasks" | "card" | "cards" => GoToTarget::Task(id),
                "comment" | "comments" => GoToTarget::Comment(id),
                _ => return None,
            })
        }
        (Some(word), None) if digits_only(word) => {
            Some(GoToTarget::Task(word.parse::<i64>().ok()?))
        }
        _ => None,
    }
}

/// Navigates to a Go-to target: board/list/task reuse the `#tk:` reference path;
/// comment resolves its owning card, opens the focused comments surface and
/// scrolls the target row into view with a brief flash.
pub async fn go_to_target(m: AppModel, target: GoToTarget) {
    match target {
        GoToTarget::Board(id) => navigate_tk_ref(m, TkRef::Board(id)).await,
        GoToTarget::List(id) => navigate_tk_ref(m, TkRef::List(id)).await,
        GoToTarget::Task(id) => navigate_tk_ref(m, TkRef::Task(id)).await,
        GoToTarget::Comment(id) => {
            let task_id = match crate::ipc::task_for_comment(id).await {
                Ok(task_id) => task_id,
                Err(e) => {
                    set_status(m, format!("comment #{id}: {e}"));
                    return;
                }
            };
            ensure_detail(m, task_id).await;
            let Some(task) = find_resident_or_cached(m, task_id) else {
                set_status(m, format!("Task #{task_id} not found"));
                return;
            };
            if let Ok(board_id) = find_board_for_list(m.clone(), task.list_id).await {
                center_on_list_in_board(m, board_id, task.list_id);
            }
            m.comments_task_id.set(Some(task_id));
            wait_then_flash_comment(id, 40);
        }
    }
}

/// Retries [`flash_comment_row`] on a timer — the comments surface (or its
/// task's details) may still be mounting right after open.
fn wait_then_flash_comment(comment_id: i64, attempts_left: u32) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if !flash_comment_row(comment_id) && attempts_left > 1 {
            wait_then_flash_comment(comment_id, attempts_left - 1);
        }
    });
    let _ =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 120);
}

/// Centers the target row in the open comments list and gives it a brief accent
/// flash. Returns false while the row is not mounted yet — callers retry on a
/// timer. Mirrors [`crate::board::center_on_list`] for the scroll math.
fn flash_comment_row(comment_id: i64) -> bool {
    let selector = format!(".comments-list article[data-comment-id=\"{comment_id}\"]");
    let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(&selector).ok().flatten())
    else {
        return false;
    };
    if let Some(scroller) = el
        .closest(".comments-list")
        .ok()
        .flatten()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
    {
        // The row's position in the scroller's content coordinates, minus a
        // shift that centers it. Browsers clamp `scrollTop` to the max value.
        let el_rect = el.get_bounding_client_rect();
        let vp_rect = scroller.get_bounding_client_rect();
        let current_top = scroller.scroll_top() as f64;
        let content_top = current_top + (el_rect.top() - vp_rect.top());
        let center_shift =
            (((scroller.client_height() / 2) as f64) - el_rect.height() / 2.0).max(0.0);
        scroller.set_scroll_top((content_top - center_shift).max(0.0) as i32);
    }
    // web-sys generates the variadic IDL `add(...)`/`remove(...)` as taking an Array.
    let _ = el
        .class_list()
        .add(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(
            "tk-flash",
        )));
    // Drop the class after the animation so a repeat flash can retrigger.
    if let Some(window) = web_sys::window() {
        let clear = Closure::once_into_js(move || {
            let _ = el
                .class_list()
                .remove(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(
                    "tk-flash",
                )));
        });
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(clear.unchecked_ref(), 1250);
    }
    true
}

/// Ctrl+G "Go to" dialog: jump by board/list/task/comment id. Rendered at the
/// app root so it floats above every view; Escape closes it through the shared
/// transient-surface cleanup, and clicking the backdrop dismisses it too.
pub fn GoToOverlay(m: AppModel) -> impl IntoView {
    view! {
        {move || if m.go_to_open.get() {
            view! {
                <div class="go-to-overlay" on:click=move |_| m.go_to_open.set(false)>
                    <div class="go-to-dialog" role="dialog" aria-label="Go to" on:click=move |ev| ev.stop_propagation()>
                        <input
                            class="go-to-input"
                            type="text"
                            placeholder="board 3 · list 6 · task 181 · comment 42"
                            prop:value=move || m.go_to_query.get()
                            on:input=move |ev| m.go_to_query.set(crate::app::event_target_value(&ev))
                            on:keydown=move |ev| {
                                if ev.key() != "Enter" { return; }
                                let query = m.go_to_query.get();
                                match parse_go_to(&query) {
                                    Some(target) => {
                                        m.go_to_open.set(false);
                                        m.go_to_query.set(String::new());
                                        leptos::task::spawn_local(async move { go_to_target(m, target).await });
                                    }
                                    None => set_status(m, "Go to: use board/list/task/comment + id (or a bare task id)"),
                                }
                            }
                        />
                        <div class="go-to-hints">
                            <code>{"board 3"}</code>
                            <code>{"list 6"}</code>
                            <code>{"task 181"}</code>
                            <code>{"comment 42"}</code>
                            <span class="muted">{"bare number = task · Enter to go · Esc to close"}</span>
                        </div>
                    </div>
                </div>
            }.into_any()
        } else { view! {}.into_any() }}
    }
}

#[cfg(test)]
mod go_to_tests {
    use super::*;

    #[test]
    fn parses_keyword_forms() {
        assert_eq!(parse_go_to("board 3"), Some(GoToTarget::Board(3)));
        assert_eq!(parse_go_to("BOARD 3"), Some(GoToTarget::Board(3)));
        assert_eq!(parse_go_to("list 6"), Some(GoToTarget::List(6)));
        assert_eq!(parse_go_to("column 6"), Some(GoToTarget::List(6)));
        assert_eq!(parse_go_to("task 181"), Some(GoToTarget::Task(181)));
        assert_eq!(parse_go_to("card 181"), Some(GoToTarget::Task(181)));
        assert_eq!(parse_go_to("comment 42"), Some(GoToTarget::Comment(42)));
    }

    #[test]
    fn bare_number_is_a_task() {
        assert_eq!(parse_go_to("181"), Some(GoToTarget::Task(181)));
        assert_eq!(parse_go_to("  181  "), Some(GoToTarget::Task(181)));
    }

    #[test]
    fn parses_in_card_ref_syntax() {
        assert_eq!(parse_go_to("#tk:board:3"), Some(GoToTarget::Board(3)));
        assert_eq!(parse_go_to("#TK:List:6"), Some(GoToTarget::List(6)));
        assert_eq!(parse_go_to("#tk:task:153"), Some(GoToTarget::Task(153)));
    }

    #[test]
    fn rejects_invalid_input() {
        assert_eq!(parse_go_to(""), None);
        assert_eq!(parse_go_to("   "), None);
        assert_eq!(parse_go_to("board"), None);
        assert_eq!(parse_go_to("board x"), None);
        assert_eq!(parse_go_to("project 2"), None);
        assert_eq!(parse_go_to("#tk:task:15x"), None);
        assert_eq!(parse_go_to("#tk:comment:4"), None); // comments are not #tk: refs
        assert_eq!(parse_go_to("#tk:task-153"), None); // legacy hyphen form is not supported
        assert_eq!(parse_go_to("#nope"), None);
    }
}

// ---------------------------------------------------------------------------
// Due-date conversion: local `datetime-local` ⇄ Taskitty UTC ISO-8601
// ---------------------------------------------------------------------------

fn pad2(n: u32) -> String {
    format!("{n:02}")
}

/// UTC ISO-8601 → value for `<input type="datetime-local">` ("" when empty/invalid).
pub fn iso_to_local_input(iso: Option<&str>) -> String {
    let Some(iso) = iso else {
        return String::new();
    };
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(iso));
    if f64::is_nan(d.get_time()) {
        return String::new();
    }
    // `datetime-local` values use a colon between hour and minute; the browser
    // treats any other separator as an invalid value (renders blank) and
    // `local_input_to_due` cannot parse it back (`new Date("…T16-30")` is NaN).
    format!(
        "{:04}-{}-{}T{}:{}",
        d.get_full_year(),
        pad2(d.get_month() as u32 + 1),
        pad2(d.get_date()),
        pad2(d.get_hours()),
        pad2(d.get_minutes())
    )
}

/// [`Task::due_datetime`] → value for `<input type="datetime-local">` ("").
pub fn due_to_local_input(t: &Task) -> String {
    iso_to_local_input(t.due_datetime.as_deref())
}

/// [`Task::start_datetime`] → value for `<input type="datetime-local">` ("").
pub fn start_to_local_input(t: &Task) -> String {
    iso_to_local_input(t.start_datetime.as_deref())
}

/// `datetime-local` value → Taskitty UTC ISO string (None when empty).
pub fn local_input_to_due(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(s));
    if date.get_time().is_nan() {
        return None;
    }
    Some(date.to_iso_string().into())
}

/// Current time as a Taskitty-format UTC ISO string (for overdue checks).
pub fn now_utc() -> String {
    // `Date::new(&JsValue::UNDEFINED)` maps to `new Date(undefined)`, which is
    // an Invalid Date and makes `toISOString()` throw. `new_0()` maps to the
    // actual zero-argument `new Date()` constructor.
    js_sys::Date::new_0().to_iso_string().into()
}

// ---------------------------------------------------------------------------
// Brand assets
// ---------------------------------------------------------------------------

/// The Taskitty cat logo (`res/svgs/taskitty-cat-logo.svg`) as a data URL for
/// an `<img>` element.
///
/// Embedded with `include_bytes!` at compile time so the mark needs no static
/// asset pipeline (Trunk public dir / Tauri asset protocol) to display — it
/// works identically under `trunk serve` and in the embedded dist bundle.
fn cat_logo_src() -> String {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let bytes = include_bytes!("../res/svgs/taskitty-cat-logo.svg");
    format!("data:image/svg+xml;base64,{}", STANDARD.encode(bytes))
}

/// The Taskitty wordmark as a data URL for an `<img>` element. Same compile-
/// time embedding as [`cat_logo_src`]: no static asset pipeline needed, renders
/// identically under `trunk serve` and in the embedded dist bundle.
///
/// Three variants ship: `res/taskitty-text.png` (blue "TASK"),
/// `res/taskitty-text2.png` (yellow "TASK") and `res/taskitty-text3.png`
/// (green "TASK"). An explicit [`WORDMARK_OPTIONS`] choice wins; `"auto"`
/// follows the active theme — blue for the warm Taskitty family, green for
/// Taskitty Green, yellow everywhere else.
fn taskitty_wordmark_src(theme: &str, wordmark: &str) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let bytes: &[u8] = match wordmark {
        "blue" => include_bytes!("../res/taskitty-text.png"),
        "yellow" => include_bytes!("../res/taskitty-text2.png"),
        "green" => include_bytes!("../res/taskitty-text3.png"),
        _ => match theme {
            "taskitty" | "taskitty-orange" => include_bytes!("../res/taskitty-text.png"),
            "taskitty-green" => include_bytes!("../res/taskitty-text3.png"),
            _ => include_bytes!("../res/taskitty-text2.png"),
        },
    };
    format!("data:image/png;base64,{}", STANDARD.encode(bytes))
}

/// Wordmark variants offered in Settings → Appearance: `(stored value, label)`.
/// `"auto"` keeps the per-theme default from [`taskitty_wordmark_src`].
const WORDMARK_OPTIONS: [(&str, &str); 4] = [
    ("auto", "Auto"),
    ("blue", "Blue"),
    ("yellow", "Yellow"),
    ("green", "Green"),
];

fn is_known_wordmark(wordmark: &str) -> bool {
    WORDMARK_OPTIONS.iter().any(|(key, _)| *key == wordmark)
}

/// Notification styles offered in Settings → Appearance: `(stored value, label)`.
/// `"kitty"` is the default — the hover-overlay toast shows the sidekitty sticker
/// speaking the message from a speech bubble; `"classic"` keeps the plain
/// text-only card.
const NOTIFICATION_OPTIONS: [(&str, &str); 2] =
    [("kitty", "Kitty Notifications"), ("classic", "Classic")];

fn is_known_notification_style(style: &str) -> bool {
    NOTIFICATION_OPTIONS.iter().any(|(key, _)| *key == style)
}

/// Every selectable theme in display order: `(data-theme value, label)`. All
/// are light palettes; dark mode is a separate toggle (see `dark_mode`) that
/// derives each theme's dark palette from its `--hue`/`--accent` tokens. The
/// old `-blue` variants were retired once accent became a per-theme setting —
/// saved values for them migrate onto the base theme with an accent override
/// (see [`normalize_saved_theme`]).
const THEME_OPTIONS: [(&str, &str); 6] = [
    ("paper", "Paper"),
    ("taskitty", "Taskitty"),
    ("taskitty2", "Taskitty Blue"),
    ("taskitty-orange", "Taskitty Orange"),
    ("taskitty-purple", "Taskitty Purple"),
    ("taskitty-green", "Taskitty Green"),
];

fn is_known_theme(theme: &str) -> bool {
    THEME_OPTIONS.iter().any(|(key, _)| *key == theme)
}

/// Maps legacy saved values onto their current names: the old `honey*` ids
/// from before the Taskitty family rename, the removed standalone dark themes
/// (midnight/ocean/forest) onto the light theme of the same hue family, and
/// the retired `-blue` variants onto their base theme now that accent is a
/// separate setting. The second tuple element carries the variant's built-in
/// accent so [`App`] can seed it as an explicit override — the user's look
/// survives the merge instead of snapping to the base theme's default accent.
/// Dark mode itself is restored separately via [`load_dark_mode`].
fn normalize_saved_theme(raw: &str) -> Option<(String, Option<&'static str>)> {
    let (mapped, accent_seed) = match raw {
        "honey" => ("taskitty", None),
        "honey-blue" | "ocean" => ("taskitty", Some("#1678f9")),
        "honey2" => ("taskitty2", None),
        "honey2-blue" => ("taskitty2", Some("#ffe600")),
        "midnight" => ("taskitty", None),
        "forest" => ("taskitty-green", None),
        "taskitty-blue" => ("taskitty", Some("#1678f9")),
        "taskitty2-blue" => ("taskitty2", Some("#ffe600")),
        other => (other, None),
    };
    is_known_theme(mapped).then(|| (mapped.to_string(), accent_seed))
}

/// True when a raw saved theme id belongs to the removed standalone dark
/// themes — used to default dark mode ON for those users on their first load.
fn is_legacy_dark_theme(raw: &str) -> bool {
    matches!(raw, "midnight" | "ocean" | "forest")
}

/// Dark mode is browser-shell state like the theme: persisted separately so a
/// light theme plus dark mode replaces what used to be standalone dark themes.
fn load_dark_mode(legacy_default: bool) -> bool {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item("taskitty.dark").ok().flatten())
        .map(|v| v == "1")
        .unwrap_or(legacy_default)
}

pub const DEFAULT_COMFYUI_URL: &str = "http://127.0.0.1:8188";
pub const DEFAULT_VOICE_BACKEND: &str = "native";

/// Native local inference is the product default. ComfyUI remains available
/// for users who deliberately select their existing server workflow.
pub fn load_voice_backend() -> String {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.voice-backend").ok().flatten())
        .filter(|backend| matches!(backend.as_str(), "native" | "comfyui"))
        .unwrap_or_else(|| DEFAULT_VOICE_BACKEND.into())
}

pub fn save_voice_backend(backend: &str) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let value = if backend == "comfyui" {
                "comfyui"
            } else {
                "native"
            };
            let _ = storage.set_item("taskitty.voice-backend", value);
        }
    }
}

pub fn load_spoken_voice_confirmations() -> bool {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| {
            storage
                .get_item("taskitty.voice-spoken-confirmations")
                .ok()
                .flatten()
        })
        .map(|value| value != "0")
        .unwrap_or(true)
}

fn save_spoken_voice_confirmations(enabled: bool) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(
                "taskitty.voice-spoken-confirmations",
                if enabled { "1" } else { "0" },
            );
        }
    }
}

/// Integration endpoints are device-local UI preferences, never workspace data.
pub fn load_comfyui_url() -> String {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.comfyui-url").ok().flatten())
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_COMFYUI_URL.into())
}

pub fn save_comfyui_url(url: &str) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item("taskitty.comfyui-url", url.trim());
        }
    }
}

/// The theme's built-in accent (mirrors the SCSS `--accent` values) — used as
/// the fallback shown by the per-theme accent override picker.
fn theme_default_accent(theme: &str) -> &'static str {
    match theme {
        "paper" => "#6055c9",
        "taskitty-orange" => "#1678f9",
        "taskitty-purple" => "#ffe600",
        "taskitty-green" => "#f97316",
        _ => "#f97316", // taskitty, taskitty2 and any unknown fallback
    }
}

/// Curated accent presets offered in Settings → Appearance.
const ACCENT_PRESETS: [(&str, &str); 6] = [
    ("#f97316", "Orange"),
    ("#1678f9", "Blue"),
    ("#8470ff", "Violet"),
    ("#2fbf8f", "Green"),
    ("#e5484d", "Red"),
    ("#ec4899", "Pink"),
];

/// Curated header-text presets offered in Settings → Appearance — deep shades
/// that stay readable on the saturated shells, plus light/dark neutrals.
const HEADER_TEXT_PRESETS: [(&str, &str); 6] = [
    ("#2e1065", "Deep violet"),
    ("#7c2d12", "Burnt orange"),
    ("#14532d", "Forest green"),
    ("#3730a3", "Indigo"),
    ("#ffffff", "White"),
    ("#1f2933", "Charcoal"),
];

/// The theme's built-in header-text color (mirrors the SCSS `--shell-text`
/// values) — used as the fallback shown by the per-theme override picker.
fn theme_default_header_text(theme: &str) -> &'static str {
    match theme {
        "taskitty-purple" => "#2e1065",
        "taskitty-orange" => "#7c2d12",
        "taskitty-green" => "#14532d",
        "paper" => "#1f2933",
        _ => "#2d2609", // taskitty and taskitty2
    }
}

/// The header-text color currently in effect for a theme: its saved override,
/// else the built-in default.
fn effective_header_text(theme: &str, overrides: &HashMap<String, String>) -> String {
    overrides
        .get(theme)
        .cloned()
        .unwrap_or_else(|| theme_default_header_text(theme).to_string())
}

fn set_header_text_override(m: AppModel, color: String) {
    let mut next = m.header_text_overrides.get();
    next.insert(m.theme.get(), color);
    m.header_text_overrides.set(next);
}

fn clear_header_text_override(m: AppModel) {
    let mut next = m.header_text_overrides.get();
    next.remove(&m.theme.get());
    m.header_text_overrides.set(next);
}

/// The accent currently in effect for a theme: its saved override, else the
/// built-in default.
fn effective_accent(theme: &str, overrides: &HashMap<String, String>) -> String {
    overrides
        .get(theme)
        .cloned()
        .unwrap_or_else(|| theme_default_accent(theme).to_string())
}

fn set_accent_override(m: AppModel, color: String) {
    let mut next = m.accent_overrides.get();
    next.insert(m.theme.get(), color);
    m.accent_overrides.set(next);
}

fn clear_accent_override(m: AppModel) {
    let mut next = m.accent_overrides.get();
    next.remove(&m.theme.get());
    m.accent_overrides.set(next);
}

/// Applies (or clears) the per-theme accent override on `<html>`. Inline custom
/// properties beat every `data-theme` rule, so overriding these four variables
/// re-skins buttons, links and highlights for the active theme. Hover/gradient
/// shades are derived with `color-mix`, matching how the SCSS themes relate
/// their accent variants to each other.
fn apply_accent_override(_theme: &str, color: Option<&str>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    // `document_element()` returns a generic `Element`; the inline `style` getter is
    // only generated on `HtmlElement`, so downcast before touching custom properties.
    let Some(root) = window
        .document()
        .and_then(|document| document.document_element())
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let style = root.style();
    match color {
        Some(c) => {
            let _ = style.set_property("--accent", c);
            // Text on a solid accent fill (checked toggles, card 284) must stay
            // readable for any picked color, e.g. a bright yellow.
            let _ = style.set_property("--on-accent", on_accent_color(c));
            let _ = style.set_property(
                "--accent-hover",
                &format!("color-mix(in srgb, {c} 82%, white)"),
            );
            let _ = style.set_property(
                "--accent-gradient-start",
                &format!("color-mix(in srgb, {c} 76%, white)"),
            );
            let _ = style.set_property(
                "--accent-gradient-end",
                &format!("color-mix(in srgb, {c} 82%, black)"),
            );
        }
        None => {
            for prop in [
                "--accent",
                "--accent-hover",
                "--accent-gradient-start",
                "--accent-gradient-end",
                "--on-accent",
            ] {
                let _ = style.remove_property(prop);
            }
        }
    }
}

/// Dark or white text for a `#rrggbb` accent fill, by relative luminance;
/// any other color syntax keeps white text.
fn on_accent_color(color: &str) -> &'static str {
    let hex = color.trim().trim_start_matches('#');
    let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok().map(|v| {
        let c = f64::from(v) / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    });
    match (hex.len(), channel(0), channel(2), channel(4)) {
        (6, Some(r), Some(g), Some(b)) if 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.4 => "#1d1a0a",
        _ => "#fff",
    }
}

/// Per-theme accent overrides loaded from localStorage (JSON map of theme id →
/// `#rrggbb`). Corrupt or missing entries simply fall back to the defaults.
fn load_accent_overrides() -> HashMap<String, String> {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.accent-overrides").ok().flatten())
        .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
        .unwrap_or_default()
}

/// Applies (or clears) the per-theme header-text override on `<html>`. The
/// inline `--shell-text` beats every `data-theme` rule; `--shell-soft` is
/// derived from the same color so subtitles and the star button stay in the
/// chosen hue.
fn apply_header_text_override(color: Option<&str>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    // Same downcast dance as [`apply_accent_override`]: `style()` only exists on
    // `HtmlElement`, not the generic `Element` returned by `document_element()`.
    let Some(root) = window
        .document()
        .and_then(|document| document.document_element())
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let style = root.style();
    match color {
        Some(c) => {
            let _ = style.set_property("--shell-text", c);
            let _ = style.set_property(
                "--shell-soft",
                &format!("color-mix(in srgb, {c} 78%, transparent)"),
            );
        }
        None => {
            for prop in ["--shell-text", "--shell-soft"] {
                let _ = style.remove_property(prop);
            }
        }
    }
}

/// Per-theme header-text overrides loaded from localStorage (JSON map of theme
/// id → `#rrggbb`). Corrupt or missing entries simply fall back to the defaults.
fn load_header_text_overrides() -> HashMap<String, String> {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.header-text").ok().flatten())
        .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
        .unwrap_or_default()
}

/// The sidekitty sticker (`res/sidekitty.png`) shown in the sidebar's bottom
/// empty space. Embedded like [`cat_logo_src`].
fn sidekitty_src() -> String {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let bytes = include_bytes!("../res/sidekitty.png");
    format!("data:image/png;base64,{}", STANDARD.encode(bytes))
}

// ---------------------------------------------------------------------------
// Root component
// ---------------------------------------------------------------------------

pub fn App() -> impl IntoView {
    // View-header tool popovers close on an outside click or Escape.
    crate::header_tools::install_dismiss_handlers();
    // Theme is browser-shell state: do not put it in the Unity-compatible
    // workspace database. Applying it on `<html>` also makes the selection
    // reliable when a view is rebuilt and lets browser-native controls inherit
    // the palette.
    let raw_theme = web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.theme").ok().flatten());
    let (saved_theme, legacy_accent) = raw_theme
        .as_deref()
        .and_then(normalize_saved_theme)
        .unwrap_or(("taskitty".to_string(), None));
    // Users who had a removed standalone dark theme get dark mode ON unless
    // they already chose explicitly via the new toggle.
    let saved_dark = load_dark_mode(
        raw_theme
            .as_deref()
            .map(is_legacy_dark_theme)
            .unwrap_or(false),
    );
    let saved_wordmark = web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.wordmark").ok().flatten())
        .filter(|wordmark| is_known_wordmark(wordmark))
        .unwrap_or_else(|| "auto".to_string());
    // Kitty Notifications ship as the default toast look; only an explicit stored
    // "classic" restores the plain text-only card for users who prefer it.
    let saved_notification_style = web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| {
            storage
                .get_item("taskitty.notificationStyle")
                .ok()
                .flatten()
        })
        .filter(|style| is_known_notification_style(style))
        .unwrap_or_else(|| "kitty".to_string());
    // Auto tag assignment ships enabled; only an explicit stored "0" turns it off.
    let saved_auto_assign = web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| {
            storage
                .get_item("taskitty.autoAssignSuggestedTags")
                .ok()
                .flatten()
        })
        .map(|value| value != "0")
        .unwrap_or(true);
    // Retired `-blue` variants merge into their base theme (accent is now a
    // separate setting): seed an explicit override so the look survives. A
    // custom accent saved under the old variant's own key describes what they
    // actually saw, so it wins; otherwise fall back to the built-in seed
    // unless the target theme already has an explicit choice.
    let mut accent_overrides = load_accent_overrides();
    if let Some(seed) = legacy_accent {
        match raw_theme
            .as_deref()
            .and_then(|raw| accent_overrides.remove(raw))
        {
            Some(carried) => {
                accent_overrides.insert(saved_theme.clone(), carried);
            }
            None => {
                accent_overrides
                    .entry(saved_theme.clone())
                    .or_insert_with(|| seed.to_string());
            }
        }
    }
    let m = AppModel {
        boards: RwSignal::new(Vec::new()),
        notes: RwSignal::new(Vec::new()),
        selected_note: RwSignal::new(None),
        flow_palette_action: RwSignal::new(None),
        selected: RwSignal::new(0),
        board: RwSignal::new(None),
        drafts: RwSignal::new(HashMap::new()),
        draft_images: RwSignal::new(HashMap::new()),
        dragging_task: RwSignal::new(None),
        pointer_drag: RwSignal::new(None),
        pointer_drag_origin: RwSignal::new(None),
        pointer_drag_position: RwSignal::new(None),
        drag_hover_list: RwSignal::new(None),
        drag_hover_task: RwSignal::new(None),
        drag_hover_board: RwSignal::new(None),
        drag_hover_match_at: RwSignal::new(now_ms()),
        board_pan: RwSignal::new(None),
        board_pan_viewport: RwSignal::new(None),
        suppress_card_click: RwSignal::new(false),
        new_list_text: RwSignal::new(String::new()),
        quick_new_list_open: RwSignal::new(false),
        rename_target: RwSignal::new(None),
        rename_text: RwSignal::new(String::new()),
        editing: RwSignal::new(None),
        llm_request: RwSignal::new(None),
        task_context_menu: RwSignal::new(None),
        surface_context_menu: RwSignal::new(None),
        comments_task_id: RwSignal::new(None),
        comments_pinned: RwSignal::new(false),
        board_settings_id: RwSignal::new(None),
        board_settings_pinned: RwSignal::new(false),
        profile_open: RwSignal::new(false),
        my_member_name: RwSignal::new(String::new()),
        profile_member_id: RwSignal::new(None),
        edit_title: RwSignal::new(String::new()),
        edit_desc: RwSignal::new(String::new()),
        edit_due: RwSignal::new(String::new()),
        edit_start: RwSignal::new(String::new()),
        edit_done: RwSignal::new(false),
        done_note_task: RwSignal::new(None),
        edit_doing: RwSignal::new(false),
        edit_onhold: RwSignal::new(false),
        edit_released: RwSignal::new(false),
        new_checklist_text: RwSignal::new(String::new()),
        new_todo_text: RwSignal::new(String::new()),
        status: RwSignal::new(String::new()),
        status_gen: RwSignal::new(0),
        move_notice: RwSignal::new(None),
        window_maximized: RwSignal::new(false),
        board_gen: RwSignal::new(0),
        list_state: RwSignal::new(HashMap::new()),
        lazy_gen: RwSignal::new(0),
        task_details: RwSignal::new(HashMap::new()),
        detail_loading: RwSignal::new(Vec::new()),
        cover_cache: RwSignal::new(Vec::new()),
        visible_lists: RwSignal::new(Vec::new()),
        visible_lists_scroll_gen: RwSignal::new(0),
        visible_lists_timer_pending: RwSignal::new(false),
        board_scroll_positions: RwSignal::new(HashMap::new()),
        list_scroll_positions: RwSignal::new(HashMap::new()),
        list_scroll_progress: RwSignal::new(HashMap::new()),
        list_scroll_gen: RwSignal::new(0),
        active_list_scroll: RwSignal::new(None),
        list_scroll_drag: RwSignal::new(None),
        card_heights: RwSignal::new(HashMap::new()),
        card_windows: RwSignal::new(HashMap::new()),
        card_window_scroll_gen: RwSignal::new(0),
        card_window_timer_pending: RwSignal::new(false),
        roadmap_canvas_scroll: RwSignal::new(0.0),
        roadmap_lane_scrolls: RwSignal::new(HashMap::new()),
        roadmap_card_windows: RwSignal::new(HashMap::new()),
        editor_gen: RwSignal::new(0),
        active_view: RwSignal::new(MainView::Boards),
        dragging_list: RwSignal::new(None),
        dragging_board: RwSignal::new(None),
        select_mode: RwSignal::new(false),
        selected_task_ids: RwSignal::new(Vec::new()),
        milestones: RwSignal::new(Vec::new()),
        members: RwSignal::new(Vec::new()),
        card_filter: RwSignal::new(crate::board::CardFilter::default()),
        filter_panel_open: RwSignal::new(false),
        filter_section: RwSignal::new("search"),
        board_search: RwSignal::new(String::new()),
        list_search_target: RwSignal::new(None),
        list_search_query: RwSignal::new(HashMap::new()),
        focused_list: RwSignal::new(None),
        settings_open: RwSignal::new(false),
        go_to_open: RwSignal::new(false),
        go_to_query: RwSignal::new(String::new()),
        workspaces: RwSignal::new(Vec::new()),
        workspace_groups: RwSignal::new(Vec::new()),
        tk_preview: RwSignal::new(None),
        active_workspace_name: RwSignal::new("My workspace".to_string()),
        theme: RwSignal::new(saved_theme),
        dark_mode: RwSignal::new(saved_dark),
        wordmark: RwSignal::new(saved_wordmark),
        notification_style: RwSignal::new(saved_notification_style),
        auto_assign_tags_ws: RwSignal::new(saved_auto_assign),
        accent_overrides: RwSignal::new(accent_overrides),
        header_text_overrides: RwSignal::new(load_header_text_overrides()),
        edit_dismissed_tag_ids: RwSignal::new(Vec::new()),
        edit_tags_open: RwSignal::new(false),
        edit_members_open: RwSignal::new(false),
        edit_estimate_open: RwSignal::new(false),
        column_space: RwSignal::new(Vec::new()),
    };

    // One shared derivation over the board graph + active card filter feeds every column shell and window below. The space is small (ids, positions, fingerprints + Arc'd rows) so keyed windows and spacers never deep-clone the full board per consumer — page appends only add new keys instead of replacing scrollers.
    Effect::new(move |_| {
        let space: Vec<(i64, crate::board::ColumnRows)> = match m.board.get() {
            Some(board) => {
                let f = m.card_filter.get();
                let now_iso = now_utc();
                // Per-list search (list-header Search button): one list can be in
                // text-search mode; its query reuses the shared filter's field
                // matching and applies to that list's rows only.
                let ls_target = m.list_search_target.get();
                let ls_queries = m.list_search_query.get();
                board
                    .lists
                    .iter()
                    .map(|l| {
                        let list_text_filter = (ls_target == Some(l.id))
                            .then(|| {
                                ls_queries
                                    .get(&l.id)
                                    .filter(|q| !q.trim().is_empty())
                                    .cloned()
                            })
                            .flatten()
                            .map(|query| crate::board::CardFilter {
                                search_query: query,
                                ..Default::default()
                            });
                        let mut rows: Vec<(i64, i64, u32, std::sync::Arc<taskitty_model::Task>)> = l
                            .tasks
                            .iter()
                            .filter(|t| f.matches(t, &now_iso))
                            .filter(|t| match &list_text_filter {
                                Some(tf) => tf.matches(t, &now_iso),
                                None => true,
                            })
                            .map(|t| {
                                (
                                    t.id,
                                    t.position,
                                    crate::board::card_fingerprint(t, t.position),
                                    std::sync::Arc::new(t.clone()),
                                )
                            })
                            .collect();
                        // Grouping (task 276) reorders the filtered rows into date
                        // buckets without hiding anything; manual order stays when the
                        // filter's group field is `off`.
                        if f.group_active() {
                            rows.sort_by(|a, b| f.group_cmp(a.3.as_ref(), b.3.as_ref(), &now_iso));
                        }
                        let group_heads = crate::board::group_head_labels(f.clone(), &rows, &now_iso);
                        let top_color = if l.has_color {
                            format!("border-top-color:{};", l.color.clone().unwrap_or_default())
                        } else {
                            String::new()
                        };
                        (
                            l.id,
                            crate::board::ColumnRows {
                                name: l.name.clone(),
                                hidden: l.hidden,
                                task_total: l.task_total,
                                top_color,
                                rows,
                                group_heads,
                            },
                        )
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        m.column_space.set(space);
    });

    Effect::new(move |_| {
        let theme = m.theme.get();
        if let Some(window) = web_sys::window() {
            if let Some(document) = window.document() {
                if let Some(root) = document.document_element() {
                    let _ = root.set_attribute("data-theme", &theme);
                }
            }
            if let Ok(Some(storage)) = window.local_storage() {
                let _ = storage.set_item("taskitty.theme", &theme);
            }
        }
    });

    // Dark mode mirrors the theme onto <html> as a data-dark attribute. The
    // shared :root[data-dark] token block in _foundation.scss derives every
    // dark palette from the active light theme's --hue/--accent, so no
    // per-theme dark palettes are stored (task 126).
    Effect::new(move |_| {
        let dark = m.dark_mode.get();
        if let Some(window) = web_sys::window() {
            if let Some(document) = window.document() {
                if let Some(root) = document.document_element() {
                    if dark {
                        let _ = root.set_attribute("data-dark", "true");
                    } else {
                        let _ = root.remove_attribute("data-dark");
                    }
                }
            }
            if let Ok(Some(storage)) = window.local_storage() {
                let _ = storage.set_item("taskitty.dark", if dark { "1" } else { "0" });
            }
        }
    });

    // The wordmark variant is browser-shell state like the theme; persist it so
    // the sidebar logo survives reloads. No DOM attribute needed — the sidebar
    // <img> re-renders reactively from the signal.
    Effect::new(move |_| {
        let wordmark = m.wordmark.get();
        if let Some(window) = web_sys::window() {
            if let Ok(Some(storage)) = window.local_storage() {
                let _ = storage.set_item("taskitty.wordmark", &wordmark);
            }
        }
    });

    // Notification style (card 125): browser-shell state like the wordmark;
    // persist it so the toast look survives reloads. The status bar re-renders
    // reactively from the signal — no DOM attribute needed.
    Effect::new(move |_| {
        let style = m.notification_style.get();
        if let Some(window) = web_sys::window() {
            if let Ok(Some(storage)) = window.local_storage() {
                let _ = storage.set_item("taskitty.notificationStyle", &style);
            }
        }
    });

    // Workspace auto tag assignment (card 121): persist the preference so it
    // survives reloads like the other browser-shell settings.
    Effect::new(move |_| {
        let enabled = m.auto_assign_tags_ws.get();
        if let Some(window) = web_sys::window() {
            if let Ok(Some(storage)) = window.local_storage() {
                let _ = storage.set_item(
                    "taskitty.autoAssignSuggestedTags",
                    if enabled { "1" } else { "0" },
                );
            }
        }
    });

    // Per-theme accent overrides: persist the map and mirror the active theme's
    // choice onto <html> as inline custom properties (see apply_accent_override).
    Effect::new(move |_| {
        let theme = m.theme.get();
        let overrides = m.accent_overrides.get();
        if let Some(window) = web_sys::window() {
            if let Ok(Some(storage)) = window.local_storage() {
                if let Ok(json) = serde_json::to_string(&overrides) {
                    let _ = storage.set_item("taskitty.accent-overrides", &json);
                }
            }
        }
        apply_accent_override(&theme, overrides.get(&theme).map(|color| color.as_str()));
    });

    // Per-theme header-text overrides: persist the map and mirror the active
    // theme's choice onto <html> as inline custom properties (see
    // apply_header_text_override).
    Effect::new(move |_| {
        let theme = m.theme.get();
        let overrides = m.header_text_overrides.get();
        if let Some(window) = web_sys::window() {
            if let Ok(Some(storage)) = window.local_storage() {
                if let Ok(json) = serde_json::to_string(&overrides) {
                    let _ = storage.set_item("taskitty.header-text", &json);
                }
            }
        }
        // Dark mode forces a light header text on the darkened shell; the
        // user's saved override still applies once they switch back to light.
        let color = if m.dark_mode.get() {
            Some("#eef2f9")
        } else {
            overrides.get(&theme).map(|color| color.as_str())
        };
        apply_header_text_override(color);
    });

    // Windows snap/maximize and restore can happen outside our buttons. A
    // WebView resize is the reliable cross-platform signal for those changes,
    // so keep the title-bar glyph synchronized with Tauri's real window state.
    if let Some(window) = web_sys::window() {
        let resize_model = m;
        let resize_listener = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            // A resized/maximized window changes which columns are on screen
            // without any scroll event, so parked columns must re-evaluate too.
            crate::board::schedule_board_viewport_recompute(resize_model);
            leptos::task::spawn_local(async move {
                if let Ok(maximized) = crate::ipc::window_is_maximized().await {
                    resize_model.window_maximized.set(maximized);
                }
            });
        }) as Box<dyn FnMut(_)>);
        let _ = window
            .add_event_listener_with_callback("resize", resize_listener.as_ref().unchecked_ref());
        resize_listener.forget();

        // Pointer capture normally routes the release through the app root. Keep a
        // window fallback for cancellation outside the document/WebView boundary.
        let pointer_model = m;
        let pointer_listener = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            if pointer_model.active_list_scroll.get_untracked().is_some()
                || pointer_model.list_scroll_drag.get_untracked().is_some()
            {
                pointer_model.active_list_scroll.set(None);
                pointer_model.list_scroll_drag.set(None);
                crate::board::schedule_card_window_update(pointer_model);
            }
        }) as Box<dyn FnMut(_)>);
        let _ = window.add_event_listener_with_callback(
            "pointerup",
            pointer_listener.as_ref().unchecked_ref(),
        );
        let _ = window.add_event_listener_with_callback(
            "pointercancel",
            pointer_listener.as_ref().unchecked_ref(),
        );
        pointer_listener.forget();

        // Escape must close transient surfaces even when focus sits on <body>
        // (e.g. right after a hover, with no click yet): keydown then targets
        // body and never passes through .app, so the handler lives on window.
        // Inline renames stopPropagation to keep their cancel-only behavior;
        // list search closes itself first and lets this run as well — same as
        // when the handler still lived on .app.
        let escape_model = m;
        let escape_listener = Closure::wrap(Box::new(move |event: web_sys::Event| {
            let keyboard = event.unchecked_ref::<web_sys::KeyboardEvent>();
            if keyboard.key() == "Escape" {
                keyboard.prevent_default();
                close_transient_surfaces(escape_model);
            }
        }) as Box<dyn FnMut(_)>);
        let _ = window
            .add_event_listener_with_callback("keydown", escape_listener.as_ref().unchecked_ref());
        escape_listener.forget();

        // Ctrl+G / Cmd+G opens the "Go to" dialog from anywhere in the app —
        // including while typing in an input. Pressing it again refocuses the
        // open dialog's field (focus may have drifted). Escape closes through
        // close_transient_surfaces above; go_to_open is part of that cleanup.
        let goto_model = m;
        let goto_listener = Closure::wrap(Box::new(move |event: web_sys::Event| {
            let keyboard = event.unchecked_ref::<web_sys::KeyboardEvent>();
            if !(keyboard.ctrl_key() || keyboard.meta_key()) {
                return;
            }
            if !keyboard.key().eq_ignore_ascii_case("g") {
                return;
            }
            keyboard.prevent_default();
            if goto_model.go_to_open.get_untracked() {
                let input = web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.query_selector(".go-to-input").ok().flatten())
                    .and_then(|node| node.dyn_into::<web_sys::HtmlInputElement>().ok());
                if let Some(el) = input {
                    el.focus();
                }
            } else {
                goto_model.go_to_query.set(String::new());
                goto_model.go_to_open.set(true);
                // Auto-focus the field once it has mounted (next macrotask — the dialog
                // rebuilds on set, but a fresh frame is safest). Mirrors the per-list
                // search auto-focus in board.rs; a NodeRef can't be used because the
                // dialog remounts every time it opens.
                if let Some(window) = web_sys::window() {
                    let focus_window = window.clone();
                    let callback = Closure::once_into_js(move || {
                        if let Some(doc) = focus_window.document() {
                            if let Ok(Some(input)) = doc.query_selector(".go-to-input") {
                                if let Some(el) = input.dyn_ref::<web_sys::HtmlElement>() {
                                    let _ = el.focus();
                                }
                            }
                        }
                    });
                    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                        callback.unchecked_ref(),
                        0,
                    );
                }
            }
        }) as Box<dyn FnMut(_)>);
        let _ = window
            .add_event_listener_with_callback("keydown", goto_listener.as_ref().unchecked_ref());
        goto_listener.forget();
    }

    let detached_comments = detached_comments_context();
    // Load workspace metadata first so last-board restoration is scoped to the
    // correct SQLite database. A detached comments window keeps its explicit board.
    leptos::task::spawn_local(async move {
        refresh_workspaces(m).await;
        match crate::ipc::list_boards().await {
            Ok(boards) => {
                m.boards.set(boards.clone());
                if let Some((_, board_id)) = detached_comments {
                    select_board(m, board_id);
                } else {
                    select_restored_or_first_board(m, &boards);
                }
                let deep_link = if crate::ipc::is_tauri() {
                    crate::ipc::take_launch_task_id().await.ok().flatten()
                } else {
                    browser_deep_link_task_id()
                };
                if let Some(task_id) = deep_link {
                    go_to_target(m, GoToTarget::Task(task_id)).await;
                }
            }
            Err(e) => set_status(m, format!("failed to load boards: {e}")),
        }
    });

    // MCP/API writes share this SQLite workspace but do not run through the
    // desktop's reactive signals. Poll only an inexpensive activity marker,
    // only while Boards is idle, then refresh the bounded board data if it
    // changed. An open editor is deliberately excluded: its save guard reports
    // a conflict rather than replacing an in-progress draft.
    if crate::ipc::is_tauri() {
        let observed = RwSignal::new(String::new());
        if let Some(window) = web_sys::window() {
            let callback = Closure::wrap(Box::new(move || {
                if m.active_view.get_untracked() != MainView::Boards || m.editing.get_untracked().is_some() {
                    return;
                }
                leptos::task::spawn_local(async move {
                    let Ok(stamp) = crate::ipc::workspace_activity_stamp().await else { return; };
                    let prior = observed.get_untracked();
                    if prior.is_empty() {
                        observed.set(stamp);
                    } else if stamp != prior {
                        observed.set(stamp);
                        let _ = refresh_boards(m).await;
                        refresh_board(m).await;
                        // The activity stamp identifies that SQLite changed, but not which
                        // client wrote it. Refresh safely without mislabeling a local UI
                        // save as an external MCP/API change.
                    }
                });
            }) as Box<dyn FnMut()>);
            let _ = window.set_interval_with_callback_and_timeout_and_arguments_0(callback.as_ref().unchecked_ref(), 3_000);
            callback.forget();
        }
    }

    if crate::ipc::is_tauri() {
        // Workspace-wide data (Unity loads milestones/members for the whole app).
        leptos::task::spawn_local(async move {
            match crate::ipc::list_milestones().await {
                Ok(v) => m.milestones.set(v),
                Err(e) => set_status(m, format!("failed to load milestones: {e}")),
            }
        });
        leptos::task::spawn_local(async move {
            match crate::ipc::list_members().await {
                Ok(v) => m.members.set(v),
                Err(e) => set_status(m, format!("failed to load members: {e}")),
            }
        });

        // Profile identity of the active workspace (rail avatar initial).
        leptos::task::spawn_local(async move { refresh_my_member(m).await });

        leptos::task::spawn_local(async move {
            if let Ok(maximized) = crate::ipc::window_is_maximized().await {
                m.window_maximized.set(maximized);
            }
        });
    } else {
        //set_status(m, "Browser mode: board reads plus creating boards, lists, and tasks are available.");
    }

    view! {
        <div
            class="app"
            data-theme=move || m.theme.get()
            on:click=move |ev| {
                let is_inside_open_popover = ev.target()
                    .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .and_then(|element| element.closest("details.dismiss-on-outside[open]").ok().flatten())
                    .is_some();
                if !is_inside_open_popover { close_open_popovers(); close_task_context(m); close_surface_context(m); }
            }
            on:pointermove=move |ev| crate::board::pointer_drag_move(m, ev.client_x(), ev.client_y(), ev.buttons() & 1 != 0)
            on:pointerup=move |ev| crate::board::pointer_drag_finish(m, ev.client_x(), ev.client_y())
            on:pointercancel=move |_| crate::board::pointer_drag_cancel(m)
            on:pointerleave=move |_| crate::board::pointer_drag_cancel(m)
            on:pointerover=move |ev| crate::tk_preview::pointer_over(m, &*ev)
            on:pointerout=move |ev| crate::tk_preview::pointer_out(m, &*ev)
        >
            {crate::board::DragGhost(m)}
            {crate::tk_preview::TkPreviewOverlay(m.clone())}
            {crate::board::TaskMoveOverlay(m)}
            // Task 148: stable host for the open card context menu, outside every keyed subtree.
            {crate::board::TaskContextMenuOverlay(m)}
            // Task 6: stable host for the board/list surface context menus, same contract.
            {crate::board::SurfaceContextOverlay(m)}
            { if let Some((task_id, _)) = detached_comments {
                m.comments_task_id.set(Some(task_id));
                view! { <div class="detached-comments">{crate::comments::CommentsSurface(m, true)}</div> }.into_any()
            } else {
                view! {
                    {WindowChrome(m)}
                    { AppRail(m.clone()) }
                    { Sidebar(m.clone()) }
                    { move || match m.active_view.get() {
                        MainView::Boards => crate::board::BoardArea(m.clone()).into_any(),
                        MainView::Calendar => crate::calendar::CalendarArea(m.clone()).into_any(),
                        MainView::Milestones => crate::milestones::MilestonesArea(m.clone()).into_any(),
                        MainView::MindMap => crate::mindmap::MindMapArea(m.clone()).into_any(),
                        MainView::Flowchart => crate::flowchart::FlowchartArea(m.clone()).into_any(),
                        MainView::Report => crate::report::ReportArea(m.clone()).into_any(),
                        MainView::Outlook => crate::outlook::OutlookArea(m.clone()).into_any(),
                        MainView::Notes => crate::notes::NotesArea(m.clone()).into_any(),
                        MainView::Blog => crate::blog::BlogArea(m.clone()).into_any(),
                        MainView::Workspaces => crate::workspace::WorkspaceArea(m.clone()).into_any(),
                    }}
                    { crate::editor::TaskEditorOverlay(m.clone()) }
                    { crate::automation::LlmPromptOverlay(m.clone()) }
                    { DoneNoteOverlay(m.clone()) }
                    { crate::comments::CommentsSurface(m, false) }
                    { BoardSettingsOverlay(m.clone()) }
                    { move || if m.profile_open.get() { ProfileOverlay(m).into_any() } else { view! {}.into_any() } }
                    { move || if m.settings_open.get() { SettingsOverlay(m).into_any() } else { view! {}.into_any() } }
                    // Task 181: Ctrl+G "Go to" palette — above every other overlay.
                    { GoToOverlay(m.clone()) }
                }.into_any()
            }}
            { move || if m.status.get().is_empty() {
                view! {}.into_any()
            } else {
                // Kitty Notifications (default): the sidekitty sticker speaks the
                // message from a speech bubble; Classic keeps the plain text-only
                // card. The choice lives in Settings → Appearance and persists to
                // localStorage like the other preferences.
                view! {
                    <div class="status" role="status" class:kitty=move || m.notification_style.get() == "kitty">
                        {move || if m.notification_style.get() == "kitty" {
                            view! { <img class="status-kitty-img" src=sidekitty_src() alt="" aria-hidden="true" /> }.into_any()
                        } else {
                            view! {}.into_any()
                        }}
                        <span>{m.status.get()}</span>
                        {move || m.move_notice.get().map(|notice| view! {
                            <button class="status-action" type="button" title="Jump to the card's new list" on:click=move |_| go_to_moved_list(m.clone(), notice)>{"Go there…"}</button>
                        })}
                        <button class="status-close" type="button" title="Dismiss notification" aria-label="Dismiss notification" on:click=move |_| { m.status.set(String::new()); m.move_notice.set(None); }>{"×"}</button>
                    </div>
                }.into_any()
            }}
        </div>
    }
}

/// Unity "Reflections" section order and prompts, shown when a task is marked done.
const REFLECTION_SECTIONS: [(&str, &str); 6] = [
    ("Cause", "What was the reason that led to this task?"),
    ("Solution", "What did you do to solve it?"),
    ("Troubles", "What things did you struggle with the most?"),
    (
        "Findings",
        "What were the pitfalls and lessons you learned?",
    ),
    ("Todos", "What could still be improved?"),
    ("Other", "Anything else?"),
];

/// Composes the completion note from filled reflection sections. Sections marked
/// as already covered in the task are skipped; no usable input yields `None`.
fn compose_reflection_note(
    entries: impl IntoIterator<Item = (&'static str, String, bool)>,
) -> Option<String> {
    let parts: Vec<String> = entries
        .into_iter()
        .filter(|(_, text, covered)| !covered && !text.trim().is_empty())
        .map(|(title, text, _)| format!("{title}: {}", text.trim()))
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

/// Persists everything the Reflections panel collected: the completion note as a
/// task comment (Progress Report convention), one new task per Todos line in the
/// list the card was in before completion routing moved it (card 129), an optional
/// follow-up card in the same list, and an optional blog draft saved to Notes.
async fn save_reflections(
    m: AppModel,
    task_id: i64,
    note: Option<String>,
    todos_text: Option<String>,
    source_list_id: i64,
    follow_up_description: Option<String>,
    create_blog_post: bool,
    create_follow_up_task: bool,
) {
    let Some(source) = crate::ipc::task_detail(task_id).await.ok() else {
        return;
    };
    if let Some(note_text) = &note {
        match crate::ipc::add_comment(task_id, note_text.clone()).await {
            Ok(_) => refresh_task_details(m.clone(), task_id).await,
            Err(e) => set_status(m.clone(), format!("could not save completion note: {e}")),
        }
    }
    // Finishing-comment Todos become real tasks in the source list captured at
    // toggle time — before workflow routing moved the card (card 129).
    if let Some(todos) = &todos_text {
        let titles = taskitty_model::parse_todo_lines(todos);
        if !titles.is_empty() {
            let mut created = 0usize;
            for title in &titles {
                match crate::ipc::add_task(source_list_id, title.clone()).await {
                    Ok(_) => created += 1,
                    Err(e) => set_status(m.clone(), format!("could not create todo task: {e}")),
                }
            }
            if created > 0 {
                let _ = refresh_boards(m.clone()).await; // sidebar card counts change
                refresh_board(m.clone()).await; // the new cards may sit in the open board
                set_status(
                    m,
                    format!(
                        "Created {} todo task{} in the source list",
                        created,
                        if created == 1 { "" } else { "s" }
                    ),
                );
            }
        }
    }
    if create_follow_up_task {
        let name = format!("Follow-up: {}", source.name);
        match crate::ipc::add_task(source.list_id, name).await {
            Ok(new_id) => {
                if let Some(description) = &follow_up_description {
                    if let Ok(mut follow_up) = crate::ipc::task_detail(new_id).await {
                        follow_up.description = Some(description.clone());
                        let _ = crate::ipc::save_task(&follow_up).await;
                    }
                }
                let _ = refresh_boards(m.clone()).await; // sidebar card counts change
                refresh_board(m.clone()).await; // the new card may sit in the open board
                set_status(m, "Follow-up task created");
            }
            Err(e) => set_status(m, format!("could not create follow-up task: {e}")),
        }
    }
    if create_blog_post {
        if let Some(note_text) = &note {
            match crate::ipc::create_note(
                format!("{} — blog draft", source.name),
                Some(note_text.clone()),
            )
            .await
            {
                Ok(_) => set_status(m, "Blog post draft saved to Notes"),
                Err(e) => set_status(m, format!("could not save blog draft: {e}")),
            }
        }
    }
}

fn DoneNoteOverlay(m: AppModel) -> AnyView {
    view! { {move || m.done_note_task.get().map(|target| { view! {
        <div class="modal-backdrop" on:click=move |_| m.done_note_task.set(None)>
            {reflection_panel(m.clone(), target.task_id, target.source_list_id)}
        </div>
    }.into_any() }).unwrap_or_else(|| view! {}.into_any())} }
    .into_any()
}

/// Per-section tint for the Reflections accordion icons (Cause/Todos violet,
/// Solution/Findings blue, Troubles amber, Other gray).
fn reflection_tint(i: usize) -> &'static str {
    match i {
        0 | 4 => "tint-violet",
        2 => "tint-amber",
        1 | 3 => "tint-blue",
        _ => "tint-gray",
    }
}

/// Per-section icon for the Reflections accordion rows.
fn reflection_icon(i: usize) -> AnyView {
    match i {
        0 => view! { <CircleQuestionMark size=18 /> }.into_any(),
        1 => view! { <Lightbulb size=18 /> }.into_any(),
        2 => view! { <CircleAlert size=18 /> }.into_any(),
        3 => view! { <ChartColumn size=18 /> }.into_any(),
        4 => view! { <ListTodo size=18 /> }.into_any(),
        _ => view! { <Ellipsis size=18 /> }.into_any(),
    }
}

/// The Reflections panel body (Unity `UR_TkReflectionsEditorWindow` port): an
/// accordion of six prompt sections, each with a "covered in the task" toggle,
/// plus blog-post / follow-up-task options and Save + Close. `source_list_id` is
/// the list the card was in before completion routing — Todos land there (card 129).
fn reflection_panel(m: AppModel, task_id: i64, source_list_id: i64) -> AnyView {
    let texts: Vec<RwSignal<String>> = (0..REFLECTION_SECTIONS.len())
        .map(|_| RwSignal::new(String::new()))
        .collect();
    let covered: Vec<RwSignal<bool>> = (0..REFLECTION_SECTIONS.len())
        .map(|_| RwSignal::new(false))
        .collect();
    // Accordion like Unity's foldouts: opening a section closes the others; Cause starts open.
    let open_section = RwSignal::new(Some(0usize));
    let create_blog_post = RwSignal::new(true);
    let create_follow_up_task = RwSignal::new(false);
    let task_name = RwSignal::new(String::new());
    leptos::task::spawn_local(async move {
        if let Ok(task) = crate::ipc::task_detail(task_id).await {
            task_name.set(task.name);
        }
    });
    // Handle-vector clones for the reactive row builder below (RwSignal handles are cheap Arcs);
    // the originals stay available to the Save handler.
    let texts_ui = texts.clone();
    let covered_ui = covered.clone();
    view! {
        <section class="done-note-overlay reflections" on:click=move |ev| ev.stop_propagation()>
            <div class="refl-head">
                <span class="refl-done-badge"><Check size=15 /></span>
                <span class="refl-completed-pill">{"Completed"}</span>
                <button class="refl-close" type="button" title="Close without saving" aria-label="Close without saving" on:click=move |_| m.done_note_task.set(None)><X size=16 /></button>
            </div>
            <h3>{move || format!("Finished: {}", task_name.get())}</h3>
            <p class="muted">{"Reflect on the finished task to improve Progress Reports. Filled sections are saved as the completion note."}</p>
            <div class="refl-scroll">
            { move || (0..REFLECTION_SECTIONS.len()).map(|i| {
                let (title, prompt) = REFLECTION_SECTIONS[i];
                let text = texts_ui[i].clone();
                let covered_flag = covered_ui[i].clone();
                view! {
                    <div class="refl-section" class:open=move || open_section.get() == Some(i)>
                        <button class="refl-summary" type="button" on:click=move |_| {
                            let current = open_section.get();
                            open_section.set(if current == Some(i) { None } else { Some(i) });
                        }>
                            <span class=format!("refl-icon {}", reflection_tint(i))>{reflection_icon(i)}</span>
                            <span class="refl-heading">
                                <span class="refl-title">{title.to_string()}{if i == 0 { view! { <em class="req">{"*"}</em> }.into_any() } else { view! {}.into_any() }}</span>
                                <span class="muted small">{prompt.to_string()}</span>
                            </span>
                            { move || if open_section.get() == Some(i) {
                                view! {
                                    <label class="refl-covered"><input type="checkbox" prop:checked=move || covered_flag.get() on:change=move |ev| { if let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) { covered_flag.set(input.checked()); } } />{"I've already covered this in the task"}</label>
                                }.into_any()
                            } else {
                                view! { <span class="refl-chevron"><ChevronRight size=16 /></span> }.into_any()
                            }}
                        </button>
                        { move || if open_section.get() == Some(i) {
                            view! {
                                <div class="refl-body">
                                    <textarea placeholder=prompt.to_string() maxlength=500 prop:value=move || text.get() on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                                    <span class="refl-count">{move || format!("{}/500", text.get().chars().count())}</span>
                                </div>
                            }.into_any()
                        } else { view! {}.into_any() }}
                    </div>
                }
            }).collect_view() }
            <hr class="refl-divider" />
            <div class="row refl-toggles">
                <label class="refl-toggle"><input type="checkbox" prop:checked=move || create_blog_post.get() on:change=move |ev| { if let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) { create_blog_post.set(input.checked()); } } /><span class="refl-toggle-icon"><FileText size=18 /></span><span class="refl-toggle-text"><strong>{"Create a Blog Post"}</strong><small class="muted">{"(draft in Notes)"}</small></span></label>
                <label class="refl-toggle"><input type="checkbox" prop:checked=move || create_follow_up_task.get() on:change=move |ev| { if let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) { create_follow_up_task.set(input.checked()); } } /><span class="refl-toggle-icon"><ClipboardCheck size=18 /></span><span class="refl-toggle-text"><strong>{"Create a Follow-up Task"}</strong></span></label>
            </div>
            </div>
            <div class="row refl-footer">
                <button class="btn quiet" type="button" on:click=move |_| m.done_note_task.set(None)>{"Skip"}</button>
                <button class="btn primary" type="button" on:click=move |_| {
                    let entries = (0..REFLECTION_SECTIONS.len()).map(|i| (REFLECTION_SECTIONS[i].0, texts[i].get(), covered[i].get())).collect::<Vec<_>>();
                    let note = compose_reflection_note(entries.iter().map(|(t, s, c)| (*t, s.clone(), *c)));
                    // Follow-up cards carry the Todos section (or Other as fallback) as their description.
                    let follow_up_description = if !covered[4].get() && !texts[4].get().trim().is_empty() { Some(texts[4].get()) }
                        else if !covered[5].get() && !texts[5].get().trim().is_empty() { Some(texts[5].get()) }
                        else { None };
                    // The Todos section itself becomes real tasks in the source list (card 129).
                    let todos_text = if !covered[4].get() && !texts[4].get().trim().is_empty() { Some(texts[4].get()) } else { None };
                    let blog = create_blog_post.get();
                    let follow_up = create_follow_up_task.get();
                    m.done_note_task.set(None);
                    let m2 = m;
                    leptos::task::spawn_local(async move { save_reflections(m2, task_id, note, todos_text, source_list_id, follow_up_description, blog, follow_up).await });
                }><Save size=15 />{"Save + Close"}</button>
            </div>
        </section>
    }
    .into_any()
}

/// Reusable overlay behavior: click-away dismissal, pinning, close control,
/// and a compact pinned position. New entity settings surfaces use this shell.
/// One row of the board settings "Members" tab: member + assign/unassign toggle,
/// plus the workspace-level remove action (moved here from the card editor's
/// Manage members section — #tk:task:158).
fn board_member_row(
    m: AppModel,
    board_id: i64,
    member: Member,
    assigned: RwSignal<Vec<i64>>,
) -> AnyView {
    let mid = member.id;
    let initial = member
        .name
        .chars()
        .next()
        .unwrap_or('?')
        .to_ascii_uppercase()
        .to_string();
    view! { <div class="board-member-row"><span class="member-initial">{initial}</span><strong>{member.name.clone()}</strong>
        { move || if assigned.get().contains(&mid) {
            view! { <button class="btn" type="button" on:click=move |_| { leptos::task::spawn_local(async move { match crate::ipc::remove_member_from_board(board_id, mid).await { Ok(_) => { assigned.update(|v| v.retain(|x| *x != mid)); let _ = refresh_boards(m).await; } Err(e) => set_status(m, format!("could not unassign member: {e}")) }; }); }>{"Unassign"}</button> }.into_any()
        } else {
            view! { <button class="btn" type="button" on:click=move |_| { leptos::task::spawn_local(async move { match crate::ipc::add_member_to_board(board_id, mid).await { Ok(_) => { assigned.update(|v| v.push(mid)); let _ = refresh_boards(m).await; } Err(e) => set_status(m, format!("could not assign member: {e}")) }; }); }>{"Assign"}</button> }.into_any()
        }}
        <button class="icon-btn danger board-member-remove" type="button" title="Remove this member from the workspace (every card and board)" on:click=move |_| { if confirm("Delete this member? They will be removed from every assigned card and board.") { let m2 = m; leptos::task::spawn_local(async move { match crate::ipc::remove_member(mid).await { Ok(1) => { assigned.update(|v| v.retain(|x| *x != mid)); if let Ok(members) = crate::ipc::list_members().await { m2.members.set(members); } let _ = refresh_boards(m2).await; set_status(m2, "member removed"); } Ok(_) => set_status(m2, "member no longer exists"), Err(e) => set_status(m2, format!("could not remove member: {e}")) }; }); } }>{"×"}</button>
    </div>
    }.into_any()
}

fn BoardSettingsOverlay(m: AppModel) -> AnyView {
    view! { {move || m.board_settings_id.get().and_then(|id| m.boards.get().into_iter().find(|board| board.id == id)).map(|board| {
        let id = board.id;
        let title = RwSignal::new(board.name);
        let description = RwSignal::new(String::new());
        let assigned: RwSignal<Vec<i64>> = RwSignal::new(Vec::new());
        let active_tab = RwSignal::new("general");
        // Per-board auto tag assignment (card 121). Ships enabled; the full board load below confirms it.
        let auto_assign = RwSignal::new(true);
        // Per-board "color cards by first tag" (card 191). Ships disabled; the full board load below confirms it.
        let tag_color = RwSignal::new(false);

        // The sidebar summary has no description or member links, so load the full board once.
        leptos::task::spawn_local(async move {
            if let Ok(full) = crate::ipc::open_board(id).await {
                description.set(full.description.unwrap_or_default());
                assigned.set(full.members.iter().map(|member| member.id).collect());
                auto_assign.set(full.auto_assign_suggested_tags);
                tag_color.set(full.color_cards_by_first_tag);
            }
        });

        let shell = if m.board_settings_pinned.get() { "entity-overlay pinned" } else { "entity-overlay" };
        view! { <div class=shell on:click=move |_| if !m.board_settings_pinned.get() { m.board_settings_id.set(None) }><section class="entity-overlay-content" on:click=move |ev| ev.stop_propagation()>
            <header>
                <div><span class="eyebrow">{"Board settings"}</span><h3>{move || title.get()}</h3></div>
                <div class="row">
                    <button class="icon-btn" title=move || if m.board_settings_pinned.get() { "Unpin" } else { "Pin" } on:click=move |_| m.board_settings_pinned.update(|value| *value = !*value)>{move || if m.board_settings_pinned.get() { view! { <PinOff size=16 /> }.into_any() } else { view! { <Pin size=16 /> }.into_any() }}</button>
                    <button class="modal-close" title="Close" on:click=move |_| { m.board_settings_id.set(None); m.board_settings_pinned.set(false); }><X size=18 /></button>
                </div>
            </header>
            <nav class="overlay-tabs">
                <button type="button" class:active=move || active_tab.get() == "general" on:click=move |_| active_tab.set("general")>{"General"}</button>
                <button type="button" class:active=move || active_tab.get() == "members" on:click=move |_| active_tab.set("members")>{"Members"}</button>
            </nav>
            { move || if active_tab.get() == "general" {
                view! {
                    <label class="field"><span>{"Board name"}</span><input prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev)) /></label>
                    <label class="field"><span>{"Description"}</span><textarea rows=4 placeholder="What is this board for?" prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev))></textarea></label>
                    <label class="field board-auto-assign" title="Assign text-matching tags automatically when tasks are saved. Also requires the workspace option in Settings → Tasks.">
                        <input type="checkbox" prop:checked=move || auto_assign.get() on:change=move |_| {
                            // The native label/checkbox toggle already flipped the DOM; read the
                            // signal (still holding the previous value) to derive the new one. A
                            // change handler fires exactly once per user toggle, no matter where
                            // in the row they click — a label-level click would double-fire via
                            // the browser's forwarded activation click.
                            let next = !auto_assign.get();
                            auto_assign.set(next);
                            leptos::task::spawn_local(async move {
                                match crate::ipc::save_board_auto_assign_tags(id, next).await {
                                    Ok(()) => set_status(m, "Board setting saved"),
                                    Err(e) => { auto_assign.set(!next); set_status(m, format!("could not save board setting: {e}")); }
                                }
                            });
                        } />
                        <span><strong>{"Auto-assign suggested tags"}</strong><small class="muted">{"Assign text-matching tags when tasks are saved. Also requires the workspace option in Settings → Tasks."}</small></span>
                    </label>
                    <label class="field board-auto-assign" title="Cards without a custom color show an accent strip in their first assigned tag's color.">
                        <input type="checkbox" prop:checked=move || tag_color.get() on:change=move |_| {
                            // Same single-fire pattern as the auto-assign row above.
                            let next = !tag_color.get();
                            tag_color.set(next);
                            leptos::task::spawn_local(async move {
                                match crate::ipc::save_board_color_cards_by_first_tag(id, next).await {
                                    Ok(()) => { set_status(m, "Board setting saved"); let _ = refresh_board(m).await; }
                                    Err(e) => { tag_color.set(!next); set_status(m, format!("could not save board setting: {e}")); }
                                }
                            });
                        } />
                        <span><strong>{"Color cards by first tag"}</strong><small class="muted">{"Cards without a custom card color get an accent strip in their first assigned tag's color."}</small></span>
                    </label>
                    <div class="row overlay-actions">
                        <button class="btn primary" on:click=move |_| {
                            let name = title.get().trim().to_string();
                            if name.is_empty() { return; }
                            let desc = description.get();
                            leptos::task::spawn_local(async move {
                                match crate::ipc::rename_board(id, name).await {
                                    Ok(_) => { let _ = refresh_boards(m).await; refresh_board(m).await; }
                                    Err(e) => set_status(m, format!("could not save board: {e}")),
                                }
                                if let Err(e) = crate::ipc::save_board_description(id, desc).await {
                                    set_status(m, format!("could not save description: {e}"));
                                }
                            });
                        }>{"Save"}</button>
                    </div>
                }.into_any()
            } else {
                view! {
                    <p class="muted small">{"Members assigned to this board are the people who can be picked as authors for tasks and comments created here."}</p>
                    { move || m.members.get().into_iter().map(|member| board_member_row(m, id, member, assigned)).collect::<Vec<_>>() }
                }.into_any()
            }}
        </section></div> }.into_any()
    }).unwrap_or_else(|| view! {}.into_any())} }.into_any()
}

/// The user's own member ("profile") in the active workspace: pick an existing
/// member or create one, edit it, and remember the choice per workspace.
fn ProfileOverlay(m: AppModel) -> AnyView {
    let current_id = RwSignal::new(Option::<i64>::None);
    let name = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let new_name = RwSignal::new(String::new());
    // "profile" | "mentions"; the Mentions tab lists @mentions of the active member.
    let active_tab = RwSignal::new("profile".to_string());

    async fn load_profile(
        m: AppModel,
        current_id: RwSignal<Option<i64>>,
        name: RwSignal<String>,
        description: RwSignal<String>,
    ) {
        match crate::ipc::get_my_member().await {
            Ok(Some(member)) => {
                current_id.set(Some(member.id));
                name.set(member.name);
                description.set(member.description.unwrap_or_default());
            }
            Ok(None) => {
                current_id.set(None);
                name.set(String::new());
                description.set(String::new());
            }
            Err(e) => set_status(m, format!("could not load profile: {e}")),
        }
    }

    leptos::task::spawn_local(async move { load_profile(m, current_id, name, description).await });

    view! {
        <div class="entity-overlay" on:click=move |_| close_profile_overlay(m)>
            <section class="entity-overlay-content" on:click=move |ev| ev.stop_propagation()>
                <header>
                    <div><span class="eyebrow">{"Profile"}</span><h3>{ move || if m.profile_member_id.get().is_some() { "Member profile".to_string() } else { "Who are you?".to_string() }}</h3></div>
                    <button class="modal-close" title="Close" on:click=move |_| close_profile_overlay(m)><X size=18 /></button>
                </header>

                // Avatar of the active member (the viewed one, or your own).
                { move || { let active = m.profile_member_id.get().or(current_id.get()); match active.and_then(|id| m.members.get().into_iter().find(|member| member.id == id)) {
                    Some(member) => { let avatar = member.avatar.as_deref().and_then(crate::editor::image_data_url); view! { <div class="profile-avatar">{match avatar { Some(url) => view! { <img src=url alt="" /> }.into_any(), None => view! { <span>{member.name.chars().next().unwrap_or('?').to_ascii_uppercase()}</span> }.into_any() }}</div> }.into_any() }
                    None => view! { <div class="profile-avatar"><span>{"?"}</span></div> }.into_any(),
                } }}

                // Tabs (only while a member is active — the viewed one or your own).
                { move || if m.profile_member_id.get().is_some() || current_id.get().is_some() {
                    view! {
                        <div class="tabs" role="tablist">
                            <button type="button" class:active=move || active_tab.get() == "profile" on:click=move |_| active_tab.set(String::from("profile"))><UserRound size=14 />{"Profile"}</button>
                            <button type="button" class:active=move || active_tab.get() == "mentions" on:click=move |_| active_tab.set(String::from("mentions"))><AtSign size=14 />{"Mentions"}</button>
                        </div>
                    }.into_any()
                } else { view! {}.into_any() }}

                // Viewed member (a mention click): read-only info instead of the editor.
                { move || if m.profile_member_id.get().is_some() && active_tab.get() == "profile" {
                    let id = m.profile_member_id.get().unwrap();
                    view! {
                        <label class="field"><span>{"Name"}</span><input readonly prop:value=move || m.members.get().into_iter().find(|member| member.id == id).map(|member| member.name.clone()).unwrap_or_default() /></label>
                        <label class="field"><span>{"Role or description"}</span><input readonly prop:value=move || m.members.get().into_iter().find(|member| member.id == id).map(|member| member.description.clone().unwrap_or_default()) /></label>
                    }.into_any()
                } else { view! {}.into_any() }}

                { move || if current_id.get().is_some() && m.profile_member_id.get().is_none() {
                    let id = current_id.get().unwrap();
                    view! {
                        <label class="field"><span>{"Name"}</span><input prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
                        <label class="field"><span>{"Role or description"}</span><input prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev)) /></label>
                        <div class="row overlay-actions">
                            <button class="btn" type="button" title="Forget this profile" on:click=move |_| { leptos::task::spawn_local(async move { match crate::ipc::set_my_member(None).await { Ok(_) => { load_profile(m, current_id, name, description).await; refresh_my_member(m).await; } Err(e) => set_status(m, format!("could not clear profile: {e}")) }; }); }>{"Clear"}</button>
                            <button class="btn primary" type="button" on:click=move |_| { let trimmed = name.get().trim().to_string(); if trimmed.is_empty() { return; } let role = description.get().trim().to_string(); leptos::task::spawn_local(async move { match crate::ipc::save_member(id, trimmed, if role.is_empty() { None } else { Some(role) }).await { Ok(1) => { if let Ok(v) = crate::ipc::list_members().await { m.members.set(v); } load_profile(m, current_id, name, description).await; refresh_my_member(m).await; } Ok(_) => set_status(m, "member no longer exists"), Err(e) => set_status(m, format!("could not save member: {e}")) }; }); }>{"Save"}</button>
                        </div>
                    }.into_any()
                } else { view! {}.into_any() }}

                { move || if current_id.get().is_none() && m.profile_member_id.get().is_none() {
                    let options = m.members.get().iter().map(|member| (member.id, member.name.clone())).collect::<Vec<_>>();
                    view! {
                        <label class="field"><span>{"Choose an existing member"}</span>
                            <select on:change=move |ev| { let raw = event_target_value(&ev); if let Ok(id) = raw.parse::<i64>() { if id <= 0 { return; } leptos::task::spawn_local(async move { match crate::ipc::set_my_member(Some(id)).await { Ok(_) => { load_profile(m, current_id, name, description).await; refresh_my_member(m).await; } Err(e) => set_status(m, format!("could not set profile: {e}")) }; }); } }>
                                <option value="0">{"Select a member…"}</option>
                                { options.into_iter().map(|(id, n)| view! { <option value=id.to_string()>{n}</option> }).collect::<Vec<_>>() }
                            </select>
                        </label>
                        <div class="row member-editor-create">
                            <input class="text" placeholder="New member…" prop:value=move || new_name.get() on:input=move |ev| new_name.set(event_target_value(&ev)) />
                            <button class="btn" type="button" on:click=move |_| { let trimmed = new_name.get().trim().to_string(); if trimmed.is_empty() { return; } new_name.set(String::new()); leptos::task::spawn_local(async move { match crate::ipc::create_member(trimmed).await { Ok(new_id) => { if let Ok(v) = crate::ipc::list_members().await { m.members.set(v); } match crate::ipc::set_my_member(Some(new_id)).await { Ok(_) => { load_profile(m, current_id, name, description).await; refresh_my_member(m).await; } Err(e) => set_status(m, format!("could not set profile: {e}")) }; } Err(e) => set_status(m, format!("could not create member: {e}")) }; }); }>{"Create and use"}</button>
                        </div>
                    }.into_any()
                } else { view! {}.into_any() }}

                // Mentions tab (active member = the viewed one, or your own).
                { move || { let active = m.profile_member_id.get().or(current_id.get()); if active_tab.get() == "mentions" && active.is_some() {
                    MentionsList(m.clone(), active.unwrap())
                } else if active_tab.get() == "mentions" {
                    view! { <p class="muted small">{"Set your profile to see mentions of you."}</p> }.into_any()
                } else { view! {}.into_any() } }}

                <p class="muted small">{ move || if m.profile_member_id.get().is_some() { "Mentions are derived from card titles, descriptions, checklists and comments that mention this member.".to_string() } else { "Your profile is stored per workspace. Tasks and comments you create are attributed to this member.".to_string() } }</p>
            </section>
        </div>
    }.into_any()
}

/// The profile overlay's "Mentions" tab: every @mention of `member_id` (card
/// titles/descriptions, checklist names/items and comments), newest first. Clicking
/// a row closes the overlay and jumps to the card that contains the mention.
fn MentionsList(m: AppModel, member_id: i64) -> AnyView {
    let entries = RwSignal::new(Vec::<taskitty_model::MentionEntry>::new());
    let loading = RwSignal::new(true);
    leptos::task::spawn_local(async move {
        match crate::ipc::get_member_mentions(member_id).await {
            Ok(v) => entries.set(v),
            Err(e) => set_status(m, format!("could not load mentions: {e}")),
        }
        loading.set(false);
    });

    view! {
        <div class="mentions-list">
            { move || if loading.get() { "Loading…".to_string() } else if entries.get().is_empty() { "No mentions yet.".to_string() } else { String::new() } }
            { move || entries.get().into_iter().map(|entry| {
                let kind = match entry.kind.as_str() {
                    "title" => "Title",
                    "description" => "Description",
                    "checklist" => "Checklist",
                    _ => "Comment",
                };
                // Checklist rows carry the item text as their snippet; other rows show the card title.
                let primary = if entry.task_name.is_empty() { entry.text.clone() } else { entry.task_name.clone() };
                let show_snippet = entry.kind != "checklist" && !entry.text.is_empty() && entry.text != primary;
                let context: Vec<String> = vec![entry.board_name, entry.list_name].into_iter().flatten().filter(|s| !s.is_empty()).collect();
                let when = entry.timestamp.as_deref().map(crate::editor::relative_time).unwrap_or_default();
                let task_id = entry.task_id;
                view! {
                    <div class="mention-row" on:click=move |_| { leptos::task::spawn_local(async move { close_profile_overlay(m); navigate_tk_ref(m, TkRef::Task(task_id)).await }); }>
                        <span class="mention-kind">{kind}</span>
                        <div class="mention-main">
                            <strong>{primary}</strong>
                            {if show_snippet { view! { <p class="muted small">{entry.text.clone()}</p> }.into_any() } else { view! {}.into_any() }}
                            <span class="muted small">{context.join(" • ")}{if when.is_empty() { String::new() } else { format!(" • {}", when) }}</span>
                        </div>
                    </div>
                }.into_any()
            }).collect::<Vec<_>>() }
        </div>
    }.into_any()
}

/// A Tauri-created comment window uses this query to load the same workspace
/// and render only the focused comments surface.
fn detached_comments_context() -> Option<(i64, i64)> {
    // Tauri app assets do not consistently preserve query strings for child
    // WebViews. The native builder injects this payload before the WASM bundle
    // starts (the same durable popout contract used by the desktop shell).
    let window = web_sys::window()?;
    let popout = js_sys::Reflect::get(
        window.as_ref(),
        &JsValue::from_str("__TASKITTY_COMMENTS_POPOUT"),
    )
    .ok()?;
    if !popout.is_null() && !popout.is_undefined() {
        let task_id = js_sys::Reflect::get(&popout, &JsValue::from_str("taskId"))
            .ok()?
            .as_f64()? as i64;
        let board_id = js_sys::Reflect::get(&popout, &JsValue::from_str("boardId"))
            .ok()?
            .as_f64()? as i64;
        return Some((task_id, board_id));
    }

    // Compatibility with older already-open child windows and external links.
    let query = window.location().search().ok()?;
    let mut task_id = None;
    let mut board_id = None;
    for pair in query.trim_start_matches('?').split('&') {
        let (key, value) = pair.split_once('=')?;
        match key {
            "commentsTask" => task_id = value.parse().ok(),
            "boardId" => board_id = value.parse().ok(),
            _ => {}
        }
    }
    Some((task_id?, board_id?))
}

/// Settings overlay opened from the gear button in the rail footer. Currently
/// hosts controls for the local automation API server (status, start/stop and
/// token copy) plus multi-line usage info; future app settings will land here
/// too. It is mounted only while open, so its load tasks run with fresh state
/// on every open.
fn SettingsOverlay(m: AppModel) -> impl IntoView {
    let active_tab = RwSignal::new("general");
    // The outer navigation selects a broad area. The secondary tabs keep each
    // area scannable without splitting any saved preference into a new screen.
    let active_subtab = RwSignal::new("theme");
    let voice_backend = RwSignal::new(load_voice_backend());
    let spoken_confirmations = RwSignal::new(load_spoken_voice_confirmations());
    let native_voice = RwSignal::new(crate::ipc::NativeVoiceStatus::default());
    let native_voice_error = RwSignal::new(String::new());
    let native_installing = RwSignal::new(false);
    let llm_provider = RwSignal::new("rules".to_string());
    let llm_base_url = RwSignal::new("http://127.0.0.1:11434".to_string());
    let llm_model = RwSignal::new("qwen3:8b".to_string());
    let llm_api_key = RwSignal::new(String::new());
    let llm_has_api_key = RwSignal::new(false);
    let llm_models = RwSignal::new(Vec::<String>::new());
    let llm_busy = RwSignal::new(false);
    let llm_message = RwSignal::new(String::new());
    let llm_error = RwSignal::new(String::new());
    let comfyui_url = RwSignal::new(load_comfyui_url());
    let scan_prefix = RwSignal::new("192.168.1".to_string());
    let scan_results = RwSignal::new(Vec::<String>::new());
    let scan_busy = RwSignal::new(false);
    let status = RwSignal::new(crate::ipc::ApiStatus {
        running: false,
        url: String::new(),
        pid: None,
    });
    // Last failure of a server operation (status check / start / stop); empty when healthy.
    // Rendered as the red "Error" state on the Local server card — errors used to only
    // flash in the global status bar and left the pill misleadingly green-tinted.
    let server_error = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let token = RwSignal::new(String::new());
    let token_visible = RwSignal::new(false);
    // Android companion (opt-in LAN pairing + offline sync). Every command returns a full
    // status snapshot, so one signal drives the whole card. Paired-device tokens are
    // deliberately never surfaced here — they appear once on the phone's pairing page.
    let companion = RwSignal::new(crate::ipc::CompanionStatus {
        enabled: false,
        mode: "lan".into(),
        bind_address: String::new(),
        port: 0,
        url: String::new(),
        tls_fingerprint: None,
        pairing_code: None,
        qr_svg: None,
        devices: Vec::new(),
    });
    let companion_busy = RwSignal::new(false);
    let worker_config = RwSignal::new(crate::ipc::WorkerConfig {
        project_dir: String::new(), workspace: String::new(), provider: "openai-compatible".into(),
        model: "qwen3.8-flash-next-coder-iq1_m".into(), schedule_enabled: false,
        interval_minutes: 60, auto_approve: false, last_scheduled_at: 0,
    });
    let worker_status = RwSignal::new(crate::ipc::WorkerStatus::default());
    let worker_task_id = RwSignal::new(String::new());
    let worker_interval_unit = RwSignal::new("minutes".to_string());
    let worker_busy = RwSignal::new(false);
    let worker_message = RwSignal::new(String::new());
    // Online workspaces use the public service. The bearer token is accepted
    // only by the native backend and is stored in the OS credential store.
    let online_service = RwSignal::new(crate::ipc::OnlineServiceSettings {
        base_url: "https://taskitty.urage.net".into(),
        has_token: false,
        remembered_email: None,
        remember_mode: "none".into(),
    });
    let online_url = RwSignal::new("https://taskitty.urage.net".to_string());
    let online_email = RwSignal::new(String::new());
    let online_password = RwSignal::new(String::new());
    let online_remember_mode = RwSignal::new("none".to_string());
    let online_workspaces = RwSignal::new(Vec::<crate::ipc::OnlineWorkspace>::new());
    let online_busy = RwSignal::new(false);
    let online_error = RwSignal::new(String::new());
    let attachment_migration_busy = RwSignal::new(false);
    let attachment_migration_result = RwSignal::new(String::new());
    let online_new_name = RwSignal::new(String::new());
    let online_source_workspace = RwSignal::new(String::new());
    let online_promote_name = RwSignal::new("Taskitty-Rust".to_string());
    Effect::new(move |_| {
        if online_source_workspace.get().is_empty() {
            if let Some(active_local) = m
                .workspaces
                .get()
                .into_iter()
                .find(|workspace| workspace.active && !workspace.online_cache)
            {
                online_source_workspace.set(active_local.path);
            }
        }
    });
    // Transport selected for the companion endpoint ("lan" or "tls"). While disabled this is
    // just a pending choice applied by the Enable button; while enabled, switching applies now.
    let companion_mode = RwSignal::new("lan".to_string());
    let apply_companion_mode = move |mode: &'static str| {
        let m2 = m;
        companion_busy.set(true);
        leptos::task::spawn_local(async move {
            match crate::ipc::companion_set_enabled(true, mode).await {
                Ok(s) => {
                    companion_mode.set(s.mode.clone());
                    companion.set(s);
                }
                Err(e) => set_status(m2, format!("could not update the companion endpoint: {e}")),
            }
            companion_busy.set(false);
        });
    };

    // Load the current server state and token when the overlay opens.
    leptos::task::spawn_local(async move {
        match crate::ipc::api_status().await {
            Ok(s) => status.set(s),
            Err(e) => server_error.set(format!("could not check the API server: {e}")),
        }
    });
    leptos::task::spawn_local(async move {
        if let Ok(snapshot) = crate::ipc::automation_worker_get().await {
            worker_interval_unit.set(if snapshot.config.interval_minutes % 1440 == 0 { "days" } else if snapshot.config.interval_minutes % 60 == 0 { "hours" } else { "minutes" }.into());
            worker_config.set(snapshot.config);
            worker_status.set(snapshot.status);
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::companion_status().await {
            Ok(s) => {
                companion_mode.set(s.mode.clone());
                companion.set(s);
            }
            Err(e) => set_status(m, format!("could not load the companion status: {e}")),
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::online_service_settings().await {
            Ok(settings) => {
                online_url.set(settings.base_url.clone());
                online_email.set(settings.remembered_email.clone().unwrap_or_default());
                online_remember_mode.set(settings.remember_mode.clone());
                online_service.set(settings.clone());
                if settings.has_token {
                    match crate::ipc::list_online_workspaces().await {
                        Ok(workspaces) => online_workspaces.set(workspaces),
                        Err(error) => online_error.set(error),
                    }
                } else if let Ok(Some(login)) = crate::ipc::online_saved_login(settings.base_url.clone()).await {
                    online_email.set(login.email);
                    online_password.set(login.password.unwrap_or_default());
                    online_remember_mode.set(login.remember_mode);
                }
            }
            Err(error) => online_error.set(error),
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::api_token().await {
            Ok(t) => token.set(t),
            Err(e) => set_status(m, format!("could not load the API token: {e}")),
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::native_voice_status().await {
            Ok(model_status) => {
                let _ = native_voice.try_set(model_status);
            }
            Err(error) => {
                let _ = native_voice_error.try_set(error);
            }
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::voice_llm_settings().await {
            Ok(settings) => {
                let _ = llm_provider.try_set(settings.provider);
                let _ = llm_base_url.try_set(settings.base_url);
                let _ = llm_model.try_set(settings.model);
                let _ = llm_has_api_key.try_set(settings.has_api_key);
            }
            Err(error) => {
                let _ = llm_error.try_set(error);
            }
        }
    });

    let start_action = move || {
        busy.set(true);
        leptos::task::spawn_local(async move {
            match crate::ipc::api_start().await {
                Ok(s) => {
                    status.set(s);
                    server_error.set(String::new());
                }
                Err(e) => server_error.set(format!("could not start the API server: {e}")),
            }
            busy.set(false);
        });
    };

    let stop_action = move || {
        busy.set(true);
        leptos::task::spawn_local(async move {
            match crate::ipc::api_stop().await {
                Ok(s) => {
                    status.set(s);
                    server_error.set(String::new());
                }
                Err(e) => server_error.set(format!("could not stop the API server: {e}")),
            }
            busy.set(false);
        });
    };

    let copy_action = move |_| {
        let text = token.get();
        leptos::task::spawn_local(async move {
            match crate::ipc::copy_to_clipboard(&text).await {
                Ok(()) => set_status(m, "API token copied to clipboard"),
                Err(e) => set_status(m, format!("could not copy the API token: {e}")),
            }
        });
    };

    let close = move |_| m.settings_open.set(false);

    view! {
        <div class="settings-backdrop" on:click=close>
            <section class="settings-panel" aria-label="Settings" on:click=move |ev| ev.stop_propagation()>
                <aside class="settings-nav">
                    <div class="settings-brand"><span class="settings-brand-mark"><img src={cat_logo_src()} alt="" /></span><div><strong>"Taskitty Settings"</strong><small>{move || m.active_workspace_name.get()}</small></div></div>
                    <div class="settings-tabs" role="tablist" aria-label="Settings sections">
                        <span>"APPLICATION"</span>
                        <button type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "general") class:active=move || active_tab.get() == "general" on:click=move |_| { active_tab.set("general"); active_subtab.set("theme"); }><span class="settings-tab-icon">"Aa"</span>"Appearance"</button>
                        <button type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "tasks") class:active=move || active_tab.get() == "tasks" on:click=move |_| { active_tab.set("tasks"); active_subtab.set("defaults"); }><span class="settings-tab-icon">"#"</span>"Tasks"</button>
                        <span>"INTEGRATIONS"</span>
                        <button class="settings-integration-tab" type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "voice") class:active=move || active_tab.get() == "voice" on:click=move |_| { active_tab.set("voice"); active_subtab.set("speech"); }><span class="settings-tab-icon"><Mic size=16 /></span>"Voice & AI"</button>
                        <button class="settings-integration-tab" type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "online") class:active=move || active_tab.get() == "online" on:click=move |_| { active_tab.set("online"); active_subtab.set("account"); }><span class="settings-tab-icon"><FolderKanban size=16 /></span>"Online workspaces"</button>
                        <button class="settings-integration-tab" type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "automation") class:active=move || active_tab.get() == "automation" on:click=move |_| { active_tab.set("automation"); active_subtab.set("worker"); }><span class="settings-tab-icon"><Network size=16 /></span>"Automation"</button>
                    </div>
                    <p class="settings-nav-note">"Preferences apply immediately and stay on this device."</p>
                </aside>

                <div class="settings-main">
                    <header class="settings-head view-header">
                        <div><span class="eyebrow">"APPLICATION SETTINGS"</span><h2>{move || if active_tab.get() == "general" { "Appearance" } else if active_tab.get() == "tasks" { "Tasks" } else if active_tab.get() == "voice" { "Voice & AI" } else if active_tab.get() == "online" { "Online workspaces" } else { "Automation API" }}</h2><p class="settings-head-summary">{move || if active_tab.get() == "voice" { "Capture ideas and tailor how Taskitty understands your voice." } else if active_tab.get() == "online" { "Sign in, choose a workspace, and manage its local cache." } else if active_tab.get() == "automation" { "Connect local tools and pair your Android companion." } else { "Make Taskitty work the way you do." }}</p></div>
                        <button class="icon-btn settings-close" type="button" title="Close settings" aria-label="Close settings" on:click=close><X size=19 /></button>
                    </header>

                    <nav class="settings-subtabs" role="tablist" aria-label="Settings categories">
                        {move || match active_tab.get() {
                            "general" => view! {
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "theme" aria-selected=move || aria_state(active_subtab.get() == "theme") on:click=move |_| active_subtab.set("theme")><Palette size=15 />"Theme"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "branding" aria-selected=move || aria_state(active_subtab.get() == "branding") on:click=move |_| active_subtab.set("branding")><Save size=15 />"Branding"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "colors" aria-selected=move || aria_state(active_subtab.get() == "colors") on:click=move |_| active_subtab.set("colors")><Lightbulb size=15 />"Colors"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "feedback" aria-selected=move || aria_state(active_subtab.get() == "feedback") on:click=move |_| active_subtab.set("feedback")><Settings size=15 />"Feedback"</button>
                            }.into_any(),
                            "tasks" => view! {
                                <button type="button" role="tab" class="active" aria-selected="true"><Tag size=15 />"Task defaults"</button>
                            }.into_any(),
                            "voice" => view! {
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "speech" aria-selected=move || aria_state(active_subtab.get() == "speech") on:click=move |_| active_subtab.set("speech")><Mic size=15 />"Speech"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "commands" aria-selected=move || aria_state(active_subtab.get() == "commands") on:click=move |_| active_subtab.set("commands")><Lightbulb size=15 />"Commands"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "comfyui" aria-selected=move || aria_state(active_subtab.get() == "comfyui") on:click=move |_| active_subtab.set("comfyui")><Network size=15 />"ComfyUI"</button>
                            }.into_any(),
                            "online" => view! {
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "account" aria-selected=move || aria_state(active_subtab.get() == "account") on:click=move |_| active_subtab.set("account")><FolderKanban size=15 />"Account"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "workspaces" aria-selected=move || aria_state(active_subtab.get() == "workspaces") on:click=move |_| active_subtab.set("workspaces")><Folder size=15 />"Workspaces"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "storage" aria-selected=move || aria_state(active_subtab.get() == "storage") on:click=move |_| active_subtab.set("storage")><FileText size=15 />"Storage"</button>
                            }.into_any(),
                            _ => view! {
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "worker" aria-selected=move || aria_state(active_subtab.get() == "worker") on:click=move |_| active_subtab.set("worker")><GitBranch size=15 />"Worker"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "server" aria-selected=move || aria_state(active_subtab.get() == "server") on:click=move |_| active_subtab.set("server")><Network size=15 />"Local API"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "companion" aria-selected=move || aria_state(active_subtab.get() == "companion") on:click=move |_| active_subtab.set("companion")><GitBranch size=15 />"Companion"</button>
                            }.into_any(),
                        }}
                    </nav>

                    <div class="settings-content" data-settings-tab=move || active_tab.get() data-settings-subtab=move || active_subtab.get()>
                        <div class:hidden=move || active_tab.get() != "general">
                            <section class="settings-section settings-appearance">
                                <header><div><h3>"Theme"</h3><p class="muted">"Choose the palette used across every Taskitty workspace."</p></div><span class="settings-live-badge">"Live preview"</span></header>
                                <div class="theme-card-grid">
                                    {THEME_OPTIONS.iter().map(|(key, label)| {
                                        let selected_key = (*key).to_string();
                                        let click_key = selected_key.clone();
                                        view! {
                                            <button class="theme-card" class:active=move || m.theme.get() == selected_key type="button" on:click=move |_| m.theme.set(click_key.clone())>
                                                <span class=format!("theme-preview {}", *key)><i></i><b></b><em></em></span>
                                                <strong>{(*label).to_string()}</strong>
                                                <small>{match *key { "taskitty" => "Warm and sunny", "taskitty2" => "Fresh and airy", "paper" => "Bright and crisp", "taskitty-orange" => "Bold and warm", "taskitty-purple" => "Soft and dreamy", "taskitty-green" => "Fresh and lively", _ => "Low-light focused" }}</small>
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </section>

                            <section class="settings-section settings-dark-mode">
                                <header><div><h3>"Dark mode"</h3><p class="muted">"Derives a dark palette from the active theme — one toggle instead of separate dark themes."</p></div></header>
                                <button class="dark-toggle-row" type="button" aria-pressed=move || aria_state(m.dark_mode.get()) on:click=move |_| m.dark_mode.update(|d| *d = !*d)>
                                    <span class="dark-toggle-icon">{move || if m.dark_mode.get() { view! { <Sun size=18 /> }.into_any() } else { view! { <Moon size=18 /> }.into_any() }}</span>
                                    <span class="dark-toggle-copy"><strong>"Dark mode"</strong><small>{move || if m.dark_mode.get() { "On — surfaces derive from the active theme" } else { "Off — light palette of the active theme" }}</small></span>
                                    <span class="dark-switch" aria-hidden="true"></span>
                                </button>
                            </section>
                            <section class="settings-section settings-wordmark">
                                <header><div><h3>"Wordmark"</h3><p class="muted">"Choose which Taskitty logo appears in the sidebar. Auto follows the active theme."</p></div></header>
                                <div class="wordmark-picker">
                                    {WORDMARK_OPTIONS.iter().map(|(key, label)| {
                                        let selected_key = (*key).to_string();
                                        let click_key = selected_key.clone();
                                        let preview_key = (*key).to_string();
                                        view! {
                                            <button class="wordmark-option" class:active=move || m.wordmark.get() == selected_key type="button" on:click=move |_| m.wordmark.set(click_key.clone())>
                                                <span class="wordmark-preview"><img alt="" src=move || if preview_key == "auto" { taskitty_wordmark_src(&m.theme.get(), "auto") } else { taskitty_wordmark_src("taskitty", &preview_key) } /></span>
                                                <strong>{(*label).to_string()}</strong>
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </section>
                            // Notification style (card 125): Kitty Notifications is the default —
                            // the toast shows the sidekitty speaking the message from a speech
                            // bubble; Classic keeps the plain text-only card.
                            <section class="settings-section settings-notifications">
                                <header><div><h3>"Notifications"</h3><p class="muted">"How status toasts appear. Kitty shows the sidekitty speaking the message from a speech bubble; Classic keeps the plain text-only card."</p></div></header>
                                <div class="notification-picker">
                                    {NOTIFICATION_OPTIONS.iter().map(|(key, label)| {
                                        let selected_key = (*key).to_string();
                                        let click_key = selected_key.clone();
                                        view! {
                                            <button class="notification-option" class:active=move || m.notification_style.get() == selected_key type="button" on:click=move |_| m.notification_style.set(click_key.clone())>
                                                {if *key == "kitty" {
                                                    view! { <span class="notification-preview"><img alt="" src={sidekitty_src()} /></span> }.into_any()
                                                } else {
                                                    view! { <span class="notification-preview notification-preview-classic"><i></i><i></i></span> }.into_any()
                                                }}
                                                <strong>{(*label).to_string()}</strong>
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </section>
                            <section class="settings-section settings-accent">
                                <header><div><h3>"Accent color"</h3><p class="muted">"Override the action color for the current theme. Each theme remembers its own choice."</p></div></header>
                                <div class="accent-picker">
                                    {ACCENT_PRESETS.iter().map(|(color, name)| {
                                        let preset = (*color).to_string();
                                        let preset_name = (*name).to_string();
                                        let active_preset = preset.clone();
                                        view! {
                                            <button type="button" class="accent-swatch" title={preset_name.clone()} aria-label=format!("Accent color: {preset_name}") style=format!("background:{preset};color:{preset}") class:active=move || m.accent_overrides.get().get(&m.theme.get()).map(|c| c.to_lowercase()) == Some(active_preset.to_lowercase()) on:click=move |_| set_accent_override(m, preset.clone()) />
                                        }
                                    }).collect_view()}
                                    <button class=move || if m.accent_overrides.get().contains_key(&m.theme.get()) { "accent-default" } else { "accent-default active" } type="button" title="Use the theme's built-in accent" on:click=move |_| clear_accent_override(m)>"Default"</button>
                                    <label class="accent-custom"><input type="color" prop:value=move || effective_accent(&m.theme.get(), &m.accent_overrides.get()) on:change=move |ev| { let color = event_target_value(&ev); if color.starts_with('#') && color.len() == 7 { set_accent_override(m, color.to_lowercase()); } } /><span>"Custom"</span></label>
                                </div>
                            </section>
                            <section class="settings-section settings-header-text">
                                <header><div><h3>"Header text"</h3><p class="muted">"Color of board and view titles on the colored shell. Each theme remembers its own choice."</p></div></header>
                                <div class="accent-picker header-text-picker">
                                    {HEADER_TEXT_PRESETS.iter().map(|(color, name)| {
                                        let preset = (*color).to_string();
                                        let preset_name = (*name).to_string();
                                        let active_preset = preset.clone();
                                        view! {
                                            <button type="button" class="accent-swatch" title={preset_name.clone()} aria-label=format!("Header text: {preset_name}") style=format!("background:{preset};color:{preset}") class:active=move || m.header_text_overrides.get().get(&m.theme.get()).map(|c| c.to_lowercase()) == Some(active_preset.to_lowercase()) on:click=move |_| set_header_text_override(m, preset.clone()) />
                                        }
                                    }).collect_view()}
                                    <button class=move || if m.header_text_overrides.get().contains_key(&m.theme.get()) { "accent-default" } else { "accent-default active" } type="button" title="Use the theme's built-in header text color" on:click=move |_| clear_header_text_override(m)>"Default"</button>
                                    <label class="accent-custom"><input type="color" prop:value=move || effective_header_text(&m.theme.get(), &m.header_text_overrides.get()) on:change=move |ev| { let color = event_target_value(&ev); if color.starts_with('#') && color.len() == 7 { set_header_text_override(m, color.to_lowercase()); } } /><span>"Custom"</span></label>
                                </div>
                            </section>
                            <section class="settings-section settings-context">
                                <header><div><h3>"Current workspace"</h3><p class="muted">"Visual preferences apply without changing workspace data."</p></div></header>
                                <div class="settings-context-row"><span class="settings-context-icon"><FolderKanban size=20 /></span><div><strong>{move || m.active_workspace_name.get()}</strong><small>"Active Taskitty database"</small></div><span class="settings-safe">"Data untouched"</span></div>
                            </section>
                        </div>

                        <div class="settings-tasks-grid" class:hidden=move || active_tab.get() != "tasks">
                            <section class="settings-section settings-auto-tags">
                                <header><div><h3>"Tag suggestions"</h3><p class="muted">"When a task is saved, tags whose names appear in its text are assigned automatically. Boards can switch the option off per board."</p></div></header>
                                <button class="dark-toggle-row tasks-toggle-row" type="button" aria-pressed=move || aria_state(m.auto_assign_tags_ws.get()) on:click=move |_| m.auto_assign_tags_ws.update(|v| *v = !*v)>
                                    <span class="dark-toggle-icon"><Tag size=18 /></span>
                                    <span class="dark-toggle-copy"><strong>"Auto-assign suggested tags"</strong><small>{move || if m.auto_assign_tags_ws.get() { "On — matching tags are added when a task is saved" } else { "Off — suggestions stay manual in the editor" }}</small></span>
                                    <span class="dark-switch" aria-hidden="true"></span>
                                </button>
                            </section>
                        </div>

                        <div class="settings-api-grid settings-integration-grid settings-voice-grid" class:hidden=move || active_tab.get() != "voice">
                            <div class="settings-integration-hero"><span class="settings-integration-hero-icon"><Mic size=23 /></span><div><span class="eyebrow">"VOICE & AI"</span><h3>"Speak naturally, stay in control"</h3><p>"Transcribe locally with Whisper, choose a voice command provider, and add optional speech feedback."</p></div><span class="settings-integration-hero-status">"Local by default"</span></div>
                            <section class="settings-section settings-server-card settings-integration-primary">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Mic size=18 /></span><div><h3>"Voice engine"</h3><p class="muted">"Native Whisper and Kokoro run inside Taskitty. ComfyUI is retained as an optional transcription backend."</p></div></div><span class=move || if voice_backend.get() == "native" { "settings-live-badge" } else { "settings-private" }>{move || if voice_backend.get() == "native" { "Default" } else { "Optional" }}</span></header>
                                <label class="field"><span>"Speech-to-text backend"</span><select class="text" prop:value=move || voice_backend.get() on:change=move |ev| { let backend = event_target_value(&ev); save_voice_backend(&backend); voice_backend.set(backend); }><option value="native">"Native local (Whisper)"</option><option value="comfyui">"ComfyUI server"</option></select></label>
                                <button class="dark-toggle-row tasks-toggle-row" type="button" aria-pressed=move || aria_state(spoken_confirmations.get()) on:click=move |_| { spoken_confirmations.update(|enabled| *enabled = !*enabled); save_spoken_voice_confirmations(spoken_confirmations.get_untracked()); }>
                                    <span class="dark-toggle-icon">"♪"</span>
                                    <span class="dark-toggle-copy"><strong>"Spoken confirmation"</strong><small>{move || if spoken_confirmations.get() { "On — Kokoro reads back a short confirmation" } else { "Off — transcription stays silent" }}</small></span>
                                    <span class="dark-switch" aria-hidden="true"></span>
                                </button>
                            </section>
                            <section class="settings-section settings-server-card settings-speech-models">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Settings size=18 /></span><div><h3>"Local models"</h3><p class="muted">"Stored outside your Taskitty databases and loaded only for voice actions."</p></div></div><div class=move || if native_voice.get().ready { "api-status on" } else { "api-status off" }><span class=move || if native_voice.get().ready { "api-dot on" } else { "api-dot off" }></span><strong>{move || if native_voice.get().ready { "Installed" } else { "Not installed" }}</strong></div></header>
                                <div class="settings-server-detail"><div><span>"WHISPER"</span><strong>{move || if native_voice.get().whisper_ready { "large-v3-turbo ready" } else { "large-v3-turbo missing" }}</strong></div><div><span>"KOKORO"</span><strong>{move || if native_voice.get().kokoro_ready { "int8 + af_heart ready" } else { "int8 + voice missing" }}</strong></div></div>
                                <p class="muted">{move || if native_voice.get().models_dir.is_empty() { "Checking the local model folder…".to_string() } else { format!("Model folder: {}", native_voice.get().models_dir) }}</p>
                                {move || (!native_voice_error.get().is_empty()).then(|| view! { <p class="settings-error">{native_voice_error.get()}</p> })}
                                <button class="btn primary" type="button" disabled=move || native_installing.get() || native_voice.get().ready on:click=move |_| {
                                    if !confirm("Download the native Whisper large-v3-turbo and Kokoro int8 models? This uses about 1.7 GB of network and disk space.") { return; }
                                    native_installing.set(true);
                                    native_voice_error.set(String::new());
                                    leptos::task::spawn_local(async move {
                                        match crate::ipc::install_native_voice_models().await {
                                            Ok(model_status) => { let _ = native_voice.try_set(model_status); set_status(m, "Native voice models installed"); }
                                            Err(error) => { let _ = native_voice_error.try_set(error); }
                                        }
                                        let _ = native_installing.try_set(false);
                                    });
                                }>{move || if native_installing.get() { "Downloading…" } else if native_voice.get().ready { "Models installed" } else { "Install native models (~1.7 GB)" }}</button>
                            </section>
                            <section class="settings-section settings-server-card settings-llm-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Lightbulb size=18 /></span><div><h3>"Voice command LLM"</h3><p class="muted">"Optionally turns natural speech into a card-title draft. The draft is always shown for review before creation."</p></div></div><span class=move || if llm_provider.get() == "rules" { "settings-live-badge" } else { "settings-private" }>{move || if llm_provider.get() == "rules" { "Offline" } else { "Opt-in" }}</span></header>
                                <label class="field">
                                    <span>"Provider"</span>
                                    <select class="text" aria-label="Voice command LLM provider" prop:value=move || llm_provider.get() on:change=move |ev| {
                                        let provider = event_target_value(&ev);
                                        let old_url = llm_base_url.get_untracked();
                                        llm_provider.set(provider.clone());
                                        llm_models.set(Vec::new());
                                        llm_message.set(String::new());
                                        if provider == "ollama" && (old_url.is_empty() || old_url.contains("1234") || old_url.contains("api.openai.com")) {
                                            llm_base_url.set("http://127.0.0.1:11434".into());
                                            llm_model.set("qwen3:8b".into());
                                        } else if provider == "openai-compatible" && (old_url.is_empty() || old_url.contains("11434")) {
                                            llm_base_url.set("http://127.0.0.1:1234/v1".into());
                                            llm_model.set(String::new());
                                        }
                                    }>
                                        <option value="rules">"Built-in command rules"</option>
                                        <option value="ollama">"Ollama (local)"</option>
                                        <option value="openai-compatible">"OpenAI-compatible"</option>
                                    </select>
                                </label>
                                <div class:hidden=move || llm_provider.get() == "rules">
                                    <label class="field"><span>"Base URL"</span><input class="text" type="url" aria-label="Voice LLM base URL" prop:value=move || llm_base_url.get() on:input=move |ev| llm_base_url.set(event_target_value(&ev)) /></label>
                                    <label class="field"><span>"Model"</span><input class="text" list="voice-llm-models" aria-label="Voice LLM model" prop:value=move || llm_model.get() on:input=move |ev| llm_model.set(event_target_value(&ev)) /><datalist id="voice-llm-models">{move || llm_models.get().into_iter().map(|model| view! { <option value=model></option> }).collect::<Vec<_>>()}</datalist></label>
                                    <label class="field"><span>"API key (optional for local servers)"</span><input class="text" type="password" autocomplete="off" aria-label="Voice LLM API key" placeholder=move || if llm_has_api_key.get() { "Saved in Windows Credential Manager" } else { "Not set" } prop:value=move || llm_api_key.get() on:input=move |ev| llm_api_key.set(event_target_value(&ev)) /></label>
                                </div>
                                <p class="muted">{move || if llm_provider.get() == "rules" { "No network calls. Supports commands such as 'Create a card called Buy milk'.".to_string() } else if llm_provider.get() == "ollama" { "Task text is sent only to the Ollama URL above.".to_string() } else { "Task text is sent only to the configured compatible API. Keys are never stored in the WebView.".to_string() }}</p>
                                {move || (!llm_message.get().is_empty()).then(|| view! { <p class="settings-success">{llm_message.get()}</p> })}
                                {move || (!llm_error.get().is_empty()).then(|| view! { <p class="settings-error">{llm_error.get()}</p> })}
                                <div class="row settings-llm-actions">
                                    <button class="btn primary" type="button" disabled=move || llm_busy.get() on:click=move |_| {
                                        llm_busy.set(true); llm_error.set(String::new()); llm_message.set(String::new());
                                        let key = llm_api_key.get_untracked();
                                        leptos::task::spawn_local(async move {
                                            match crate::ipc::save_voice_llm_settings(llm_provider.get_untracked(), llm_base_url.get_untracked(), llm_model.get_untracked(), (!key.is_empty()).then_some(key)).await {
                                                Ok(settings) => { llm_has_api_key.set(settings.has_api_key); llm_api_key.set(String::new()); llm_message.set("Provider settings saved".into()); }
                                                Err(error) => llm_error.set(error),
                                            }
                                            llm_busy.set(false);
                                        });
                                    }>{move || if llm_busy.get() { "Working..." } else { "Save provider" }}</button>
                                    <button class="btn" type="button" disabled=move || llm_busy.get() || llm_provider.get() == "rules" on:click=move |_| {
                                        llm_busy.set(true); llm_error.set(String::new()); llm_message.set(String::new());
                                        let key = llm_api_key.get_untracked();
                                        leptos::task::spawn_local(async move {
                                            match crate::ipc::save_voice_llm_settings(llm_provider.get_untracked(), llm_base_url.get_untracked(), llm_model.get_untracked(), (!key.is_empty()).then_some(key)).await {
                                                Ok(settings) => {
                                                    llm_has_api_key.set(settings.has_api_key); llm_api_key.set(String::new());
                                                    match crate::ipc::list_voice_llm_models().await { Ok(models) => { let count = models.len(); llm_models.set(models); llm_message.set(format!("Found {count} available models")); }, Err(error) => llm_error.set(error) }
                                                }
                                                Err(error) => llm_error.set(error),
                                            }
                                            llm_busy.set(false);
                                        });
                                    }>"Refresh models"</button>
                                    <button class="btn" type="button" disabled=move || llm_busy.get() on:click=move |_| {
                                        llm_busy.set(true); llm_error.set(String::new()); llm_message.set(String::new());
                                        let key = llm_api_key.get_untracked();
                                        leptos::task::spawn_local(async move {
                                            match crate::ipc::save_voice_llm_settings(llm_provider.get_untracked(), llm_base_url.get_untracked(), llm_model.get_untracked(), (!key.is_empty()).then_some(key)).await {
                                                Ok(settings) => {
                                                    llm_has_api_key.set(settings.has_api_key); llm_api_key.set(String::new());
                                                    match crate::ipc::test_voice_llm_provider().await { Ok(message) => llm_message.set(message), Err(error) => llm_error.set(error) }
                                                }
                                                Err(error) => llm_error.set(error),
                                            }
                                            llm_busy.set(false);
                                        });
                                    }>"Test"</button>
                                    {move || llm_has_api_key.get().then(|| view! {
                                        <button class="btn" type="button" disabled=move || llm_busy.get() on:click=move |_| {
                                            llm_busy.set(true); llm_error.set(String::new());
                                            leptos::task::spawn_local(async move {
                                                match crate::ipc::clear_voice_llm_api_key().await {
                                                    Ok(settings) => { llm_has_api_key.set(settings.has_api_key); llm_message.set("Saved API key removed".into()); }
                                                    Err(error) => llm_error.set(error),
                                                }
                                                llm_busy.set(false);
                                            });
                                        }>"Clear saved key"</button>
                                    })}
                                </div>
                            </section>
                            <section class="settings-section settings-server-card settings-comfyui-config">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Mic size=18 /></span><div><h3>"ComfyUI transcription"</h3><p class="muted">"Optional fallback. Recorded task audio is sent only when ComfyUI is selected and you choose Transcribe."</p></div></div></header>
                                <label class="field"><span>"ComfyUI URL"</span><input class="text" type="url" prop:value=move || comfyui_url.get() on:input=move |ev| { let url = event_target_value(&ev); comfyui_url.set(url.clone()); save_comfyui_url(&url); } /></label>
                                <p class="muted">"Default: http://127.0.0.1:8188. This setting stays on this device."</p>
                            </section>
                            <section class="settings-section settings-server-card settings-comfyui-discovery">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Network size=18 /></span><div><h3>"Find ComfyUI on your network"</h3><p class="muted">"Explicitly probes port 8188 in one /24 network; it never runs automatically."</p></div></div></header>
                                <div class="row"><input class="text" aria-label="Network prefix" placeholder="192.168.1" prop:value=move || scan_prefix.get() on:input=move |ev| scan_prefix.set(event_target_value(&ev)) /><button class="btn" type="button" disabled=move || scan_busy.get() on:click=move |_| { let prefix = scan_prefix.get_untracked(); scan_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::scan_comfyui_instances(prefix).await { Ok(found) => scan_results.set(found), Err(error) => set_status(m, format!("ComfyUI scan failed: {error}")), } scan_busy.set(false); }); }>{move || if scan_busy.get() { "Scanning…" } else { "Scan network" }}</button></div>
                                {move || scan_results.get().into_iter().map(|endpoint| { let value = endpoint.clone(); view! { <button class="settings-context-row" type="button" on:click=move |_| { comfyui_url.set(value.clone()); save_comfyui_url(&value); }><span class="settings-context-icon">"<>"</span><div><strong>{endpoint}</strong><small>"Use this ComfyUI instance"</small></div></button> } }).collect::<Vec<_>>()}
                            </section>
                        </div>

                        <div class="settings-api-grid settings-integration-grid settings-online-grid" class:hidden=move || active_tab.get() != "online">
                            <div class="settings-integration-hero"><span class="settings-integration-hero-icon"><FolderKanban size=23 /></span><div><span class="eyebrow">"WORKSPACE OWNERSHIP"</span><h3>"Your local workspace stays primary"</h3><p>"Normalize legacy local caches first; shared-service sync is optional and never replaces your SQLite source."</p></div><span class="settings-integration-hero-status" class:connected=move || online_service.get().has_token>{move || if online_service.get().has_token { "Shared service connected" } else { "Local-only mode" }}</span></div>
                            <section class="settings-section settings-online-card settings-online-attachment-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><FileText size=18 /></span><div><h3>"Attachment storage"</h3><p class="muted">"Move legacy SQLite attachment bytes into verified files beside a local source workspace. A backup is created first. Online caches remain read-only for this migration until managed attachment upload is available."</p></div></div></header>
                                <button class="btn" type="button" disabled=move || attachment_migration_busy.get() || m.workspaces.get().into_iter().find(|workspace| workspace.active).is_some_and(|workspace| workspace.online_cache) on:click=move |_| {
                                    if !web_sys::window().and_then(|w| w.confirm_with_message("Create a SQLite backup and migrate this workspace's embedded attachments to filesystem objects?").ok()).unwrap_or(false) { return; }
                                    attachment_migration_busy.set(true); attachment_migration_result.set(String::new());
                                    leptos::task::spawn_local(async move {
                                        match crate::ipc::migrate_attachments_to_filesystem().await {
                                            Ok(result) => attachment_migration_result.set(format!("Migrated {} attachment(s). Backup: {}", result.migrated, result.backup_path)),
                                            Err(error) => attachment_migration_result.set(format!("Migration failed: {error}")),
                                        }
                                        attachment_migration_busy.set(false);
                                    });
                                }>{move || if attachment_migration_busy.get() { "Migrating…" } else { "Migrate attachments to filesystem" }}</button>
                                {move || m.workspaces.get().into_iter().find(|workspace| workspace.active).is_some_and(|workspace| workspace.online_cache).then(|| view! { <p class="muted">"This open workspace is an online cache. Switch to its registered local source first, migrate there, and do not push that source until managed attachment sync is released."</p> })}
                                {move || (!attachment_migration_result.get().is_empty()).then(|| view! { <p class="muted">{attachment_migration_result.get()}</p> })}
                            </section>
                            <section class="settings-section settings-server-card settings-online-card settings-integration-primary settings-online-account-card">
                                <header>
                                    <div class="settings-card-heading">
                                        <span class="settings-card-icon"><FolderKanban size=18 /></span>
                                        <div>
                                            <h3>"Account & service"</h3>
                                            <p class="muted">"Sign in with your Taskitty account. Tokens and saved sign-in details are encrypted in your operating system credential store."</p>
                                        </div>
                                    </div>
                                    <span class=move || if online_service.get().has_token { "settings-safe" } else { "settings-private" }>
                                        {move || if online_service.get().has_token { "Signed in" } else { "Not connected" }}
                                    </span>
                                </header>
                                <label class="field">
                                    <span>"Service URL"</span>
                                    <input class="text" type="url" placeholder="https://taskitty.urage.net"
                                        prop:disabled=move || online_service.get().has_token
                                        prop:value=move || online_url.get()
                                        on:input=move |ev| online_url.set(event_target_value(&ev)) />
                                </label>
                                {move || if online_service.get().has_token {
                                    let account = online_email.get();
                                    view! {
                                        <div class="settings-online-signedin">
                                            <p>{if account.trim().is_empty() { "You are signed in.".to_string() } else { format!("Signed in as {account}") }}</p>
                                            <div class="settings-online-actions">
                                                <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::logout_online_service().await {
                                                            Ok(settings) => {
                                                                online_service.set(settings.clone());
                                                                online_url.set(settings.base_url.clone());
                                                                online_email.set(settings.remembered_email.clone().unwrap_or_default());
                                                                online_remember_mode.set(settings.remember_mode.clone());
                                                                online_password.set(String::new());
                                                                online_workspaces.set(Vec::new());
                                                                if let Ok(Some(login)) = crate::ipc::online_saved_login(settings.base_url).await {
                                                                    online_email.set(login.email);
                                                                    online_password.set(login.password.unwrap_or_default());
                                                                    online_remember_mode.set(login.remember_mode);
                                                                }
                                                            }
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }>{move || if online_busy.get() { "Signing out…" } else { "Sign out on this device" }}</button>
                                                <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::list_online_workspaces().await {
                                                            Ok(items) => online_workspaces.set(items),
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }>{move || if online_busy.get() { "Loading…" } else { "Refresh workspaces" }}</button>
                                            </div>
                                        </div>
                                    }.into_any()
                                } else {
                                    view! {
                                        <div class="settings-online-signin">
                                            <label class="field">
                                                <span>"Account email"</span>
                                                <input class="text" type="email" autocomplete="username" placeholder="you@example.com"
                                                    prop:value=move || online_email.get()
                                                    on:input=move |ev| online_email.set(event_target_value(&ev)) />
                                            </label>
                                            <label class="field">
                                                <span>"Account password"</span>
                                                <input class="text" type="password" autocomplete="current-password" placeholder="Enter your password"
                                                    prop:value=move || online_password.get()
                                                    on:input=move |ev| online_password.set(event_target_value(&ev)) />
                                            </label>
                                            <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                let url = online_url.get_untracked();
                                                let email = online_email.get_untracked();
                                                let password = online_password.get_untracked();
                                                let remember_mode = online_remember_mode.get_untracked();
                                                online_busy.set(true);
                                                online_error.set(String::new());
                                                leptos::task::spawn_local(async move {
                                                    match crate::ipc::login_online_service(url, email.clone(), password, remember_mode).await {
                                                        Ok(settings) => {
                                                            online_service.set(settings.clone());
                                                            online_url.set(settings.base_url);
                                                            online_email.set(settings.remembered_email.unwrap_or(email));
                                                            online_password.set(String::new());
                                                            online_remember_mode.set(settings.remember_mode);
                                                            match crate::ipc::list_online_workspaces().await {
                                                                Ok(items) => online_workspaces.set(items),
                                                                Err(error) => online_error.set(error),
                                                            }
                                                        }
                                                        Err(error) => online_error.set(error),
                                                    }
                                                    online_busy.set(false);
                                                });
                                            }>{move || if online_busy.get() { "Signing in…" } else { "Sign in" }}</button>
                                        </div>
                                        <label class="field settings-online-remember">
                                            <span>"Remember on this device"</span>
                                            <select class="text" prop:value=move || online_remember_mode.get()
                                                on:change=move |ev| online_remember_mode.set(event_target_value(&ev))>
                                                <option value="none">"Don't save sign-in details"</option>
                                                <option value="email">"Email only"</option>
                                                <option value="email_password">"Email and password"</option>
                                            </select>
                                            <small class="muted">"Saved details are encrypted by your operating system credential store."</small>
                                        </label>
                                    }.into_any()
                                }}
                                {move || (!online_error.get().is_empty()).then(|| view! { <p class="settings-online-error">{online_error.get()}</p> })}
                            </section>
                            <section class="settings-section settings-online-card settings-online-workspaces-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><FolderKanban size=18 /></span><div><h3>"Local source & optional sharing"</h3><p class="muted">"A normal registered SQLite workspace is the source you own. You may optionally create or open a shared copy without moving or deleting that source."</p></div></div></header>
                                <label class="field"><span>"New shared workspace name"</span><input class="text" placeholder="Shared project" prop:value=move || online_new_name.get() on:input=move |ev| online_new_name.set(event_target_value(&ev)) /></label>
                                <label class="field"><span>"Local workspace to sync"</span><select class="text" prop:value=move || online_source_workspace.get() on:change=move |ev| online_source_workspace.set(event_target_value(&ev))><option value="">"Choose a local workspace…"</option>{move || { let remote_ids = online_workspaces.get().into_iter().map(|remote| remote.id).collect::<std::collections::HashSet<_>>(); m.workspaces.get().into_iter().filter(|workspace| !workspace.online_cache || workspace.path.rsplit(['\\', '/']).next().and_then(|name| name.strip_suffix(".sqlite")).is_some_and(|id| !remote_ids.contains(id))).map(|workspace| { let path = workspace.path.clone(); let label = if workspace.active { format!("{} (currently open)", workspace.name) } else if workspace.online_cache { format!("{} (deleted online copy — can recreate)", workspace.name) } else { workspace.name }; view! { <option value=path>{label}</option> } }).collect_view()}}</select><small class="muted">"The selected registered local SQLite workspace is copied to the shared service; it is not deleted or moved. A deleted online cache is eligible only after the service confirms that its old remote workspace is gone."</small></label>
                                <button class="btn primary" type="button" disabled=move || online_busy.get() || !online_service.get().has_token on:click=move |_| { let name = online_new_name.get_untracked(); let source = online_source_workspace.get_untracked(); if name.trim().is_empty() { online_error.set("enter a name for the online workspace".into()); return; } if source.trim().is_empty() { online_error.set("choose a local workspace to sync".into()); return; } online_busy.set(true); online_error.set(String::new()); leptos::task::spawn_local(async move { match crate::ipc::create_online_workspace(name.clone(), source).await { Ok(_) => { online_new_name.set(String::new()); refresh_workspaces(m).await; reload_workspace_data(m).await; match crate::ipc::list_online_workspaces().await { Ok(items) => online_workspaces.set(items), Err(error) => online_error.set(error), } set_status(m, format!("created and opened shared workspace: {name}")); }, Err(error) => online_error.set(error), } online_busy.set(false); }); }>{move || if online_busy.get() { "Creating…" } else { "Create shared copy from this local workspace" }}</button>
                                <div class="settings-online-mode"><span class="settings-private">"Local"</span><span>"Work offline with any registered SQLite workspace."</span></div>
                                <div class="settings-online-mode"><span class="settings-safe">"Online"</span><span>"Choose a shared workspace below to use its local synchronized cache."</span></div>
                                <div class="online-workspace-control-center">
                                    {move || {
                                        let managed_caches = m.workspaces.get().into_iter().filter_map(|workspace| {
                                            let id = workspace.path.rsplit(['\\', '/']).next()?.strip_suffix(".sqlite")?.to_string();
                                            workspace.online_cache.then_some((workspace, id))
                                        }).collect::<Vec<_>>();
                                        if managed_caches.is_empty() { return ().into_any(); }
                                        view! {
                                            <section class="online-workspace-control-card online-workspace-recovery-card">
                                                <header class="online-workspace-control-head"><div><span class="eyebrow">"LOCAL SOURCE OWNERSHIP"</span><h4>"Give this local workspace its real name"</h4><p>"The online-workspaces folder is only legacy local storage. Promote this database so its folder name no longer suggests a remote source of truth."</p></div><span class="settings-private">"Local source"</span></header>
                                                <div class="online-workspace-source-note"><Folder size=15 /><span>"Promotion is entirely local: it creates a consistent SQLite copy and retains both the legacy cache and any older same-named database as recovery copies."</span></div>
                                                <label class="field"><span>"New local workspace name"</span><input class="text" prop:value=move || online_promote_name.get() on:input=move |ev| online_promote_name.set(event_target_value(&ev)) /></label>
                                                <div class="online-workspace-primary-actions">
                                                    {managed_caches.into_iter().map(|(workspace, id)| {
                                                        let workspace_name = workspace.name;
                                                        let button_label = workspace_name.clone();
                                                        let promote_id = id.clone();
                                                        view! { <button class="btn primary" type="button" disabled=move || online_busy.get() || online_promote_name.get().trim().is_empty() on:click=move |_| {
                                                            let workspace_name = workspace_name.clone();
                                                            let local_name = online_promote_name.get_untracked();
                                                            let confirmed = web_sys::window().and_then(|window| window.confirm_with_message(&format!("Make the local database “{workspace_name}” a normal workspace named “{local_name}”?\n\nThis is local only. If that name already exists, Taskitty will archive the old database beside it with a timestamp. It will not delete either database or the legacy cache.")).ok()).unwrap_or(false);
                                                            if !confirmed { return; }
                                                            online_busy.set(true); online_error.set(String::new());
                                                            let id = promote_id.clone();
                                                            leptos::task::spawn_local(async move {
                                                                match crate::ipc::promote_online_cache_to_local(id, local_name.clone(), true).await {
                                                                    Ok(workspace) => { refresh_workspaces(m).await; reload_workspace_data(m).await; set_status(m, format!("promoted {} as local workspace {}", workspace_name, workspace.name)); }
                                                                    Err(error) => online_error.set(error),
                                                                }
                                                                online_busy.set(false);
                                                            });
                                                        }><FolderKanban size=15 />{format!("Promote {} locally", button_label)}</button> }
                                                    }).collect_view()}
                                                </div>
                                            </section>
                                        }.into_any()
                                    }}
                                    <div class="online-workspace-explainer">
                                        <span class="online-workspace-explainer-icon"><FolderKanban size=18 /></span>
                                        <div><strong>"Choose the source before syncing"</strong><p>"A workspace opened from the service is a managed local cache. Its folder name is technical storage, not an ownership decision: Fetch checks the remote copy, Pull applies a newer remote copy only when it is safe, and Push publishes this device’s cache."</p></div>
                                    </div>
                                    {move || online_workspaces.get().into_iter().map(|workspace| {
                                        let id = workspace.id.clone();
                                        let name = workspace.name.clone();
                                        let fetch_id = id.clone();
                                        let fetch_name = name.clone();
                                        let pull_id = id.clone();
                                        let pull_name = name.clone();
                                        let delete_id = id.clone();
                                        let delete_name = name.clone();
                                        let can_delete = workspace.role.eq_ignore_ascii_case("owner");
                                        view! {
                                            <article class="online-workspace-control-card">
                                                <header class="online-workspace-control-head"><div><span class="eyebrow">"SHARED WORKSPACE"</span><h4>{workspace.name.clone()}</h4><p>{format!("Cloud revision {} · {} access", workspace.revision, workspace.role)}</p></div><span class="settings-safe">"Managed local cache"</span></header>
                                                <div class="online-workspace-source-note"><Network size=15 /><span>"This device keeps a full SQLite copy. Remote deletion never deletes that local copy."</span></div>
                                                <div class="online-workspace-primary-actions">
                                                <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    let id = id.clone();
                                                    let name = name.clone();
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::push_online_workspace(id).await {
                                                            Ok(updated) => {
                                                                match crate::ipc::list_online_workspaces().await {
                                                                    Ok(items) => online_workspaces.set(items),
                                                                    Err(error) => online_error.set(error),
                                                                }
                                                                set_status(m, format!("pushed {name} to revision {}", updated.revision));
                                                            }
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }><Network size=15 />"Push local changes"</button>
                                                <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    let id = fetch_id.clone();
                                                    let name = fetch_name.clone();
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::fetch_online_workspace(id).await {
                                                            Ok(status) => set_status(m, if status.remote_changed {
                                                                format!("{name}: remote revision {} is newer than local revision {} — pull when ready", status.workspace.revision, status.local_revision)
                                                            } else {
                                                                format!("{name}: already current at revision {}", status.local_revision)
                                                            }),
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }><Network size=15 />"Check remote"</button>
                                                <button class="btn primary" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    let id = pull_id.clone();
                                                    let name = pull_name.clone();
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::pull_online_workspace(id).await {
                                                            Ok(updated) => {
                                                                refresh_workspaces(m).await;
                                                                reload_workspace_data(m).await;
                                                                set_status(m, format!("pulled {name} at revision {}", updated.revision));
                                                            }
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }><Check size=15 />"Pull remote changes"</button>
                                                </div>
                                                {can_delete.then(|| view! {
                                                    <details class="online-workspace-advanced"><summary><Ellipsis size=16 />"Advanced & destructive actions"</summary><div class="online-workspace-danger-zone"><div><CircleAlert size=18 /><div><strong>"Delete remote copy"</strong><p>"Permanently removes the hosted workspace only. This device’s managed SQLite copy remains available and can later be republished deliberately."</p></div></div>
                                                    <button class="btn danger" type="button" title="Permanently delete only the hosted workspace" disabled=move || online_busy.get() on:click=move |_| {
                                                        let confirmed = web_sys::window()
                                                            .and_then(|window| window.confirm_with_message(&format!("Delete the hosted workspace “{delete_name}” permanently?\n\nIts local SQLite workspace will be kept on this device. This cannot be undone on the server.")).ok())
                                                            .unwrap_or(false);
                                                        if !confirmed {
                                                            return;
                                                        }
                                                        online_busy.set(true);
                                                        online_error.set(String::new());
                                                        let id = delete_id.clone();
                                                        let name = delete_name.clone();
                                                        leptos::task::spawn_local(async move {
                                                            match crate::ipc::delete_online_workspace(id).await {
                                                                Ok(()) => {
                                                                    refresh_workspaces(m).await;
                                                                    match crate::ipc::list_online_workspaces().await {
                                                                        Ok(items) => online_workspaces.set(items),
                                                                        Err(error) => online_error.set(error),
                                                                    }
                                                                    set_status(m, format!("deleted hosted workspace {name}; local SQLite data was kept"));
                                                                }
                                                                Err(error) => online_error.set(error),
                                                            }
                                                            online_busy.set(false);
                                                        });
                                                    }><CircleAlert size=15 />"Delete remote copy"</button></div></details>
                                                })}
                                            </article>
                                        }
                                    }).collect_view()}
                                </div>
                            </section>
                        </div>

                        <div class="settings-api-grid settings-integration-grid settings-automation-grid" class:hidden=move || active_tab.get() != "automation">
                            <div class="settings-integration-hero"><span class="settings-integration-hero-icon"><Network size=23 /></span><div><span class="eyebrow">"AUTOMATION API"</span><h3>"Connect your tools safely"</h3><p>"Run a loopback API for scripts and pair a phone through the separate companion endpoint."</p></div><span class="settings-integration-hero-status" class:connected=move || status.get().running>{move || if status.get().running { "API running" } else { "API stopped" }}</span></div>
                            <section class="settings-section settings-worker-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><GitBranch size=18 /></span><div><h3>"Cline task worker"</h3><p class="muted">"Run one Taskitty task in its linked project. The local API server owns the schedule."</p></div></div><span class="settings-live-badge">{move || if worker_status.get().running { "Working" } else { "Idle" }}</span></header>
                                <div class="settings-worker-fields">
                                    <label class="field"><span>"Taskitty workspace"</span><select class="text" prop:value=move || worker_config.get().workspace on:change=move |ev| { let path = event_target_value(&ev); let project = m.workspaces.get_untracked().into_iter().find(|w| w.path == path).and_then(|w| w.project_dir).unwrap_or_default(); worker_config.update(|c| { c.workspace = path; c.project_dir = project; }); }><option value="">"Choose a workspace"</option>{move || m.workspaces.get().into_iter().map(|w| { let path = w.path.clone(); view! { <option value=path>{w.name}</option> } }).collect_view()}</select></label>
                                    <label class="field"><span>"Project directory"</span><input class="text" placeholder="C:\\Files\\github\\my-project" prop:value=move || worker_config.get().project_dir on:input=move |ev| worker_config.update(|c| c.project_dir = event_target_value(&ev)) /></label>
                                    <label class="field"><span>"Cline provider"</span><input class="text" placeholder="lmstudio" prop:value=move || worker_config.get().provider on:input=move |ev| worker_config.update(|c| c.provider = event_target_value(&ev)) /></label>
                                    <label class="field"><span>"Model"</span><input class="text" placeholder="unsloth/qwen3.8-27b" prop:value=move || worker_config.get().model on:input=move |ev| worker_config.update(|c| c.model = event_target_value(&ev)) /></label>
                                    <label class="field"><span>"Run every"</span><div class="settings-worker-interval"><input class="text" type="number" min="1" max="525600" prop:value=move || { let factor = match worker_interval_unit.get().as_str() { "days" => 1440, "hours" => 60, _ => 1 }; (worker_config.get().interval_minutes / factor).to_string() } on:input=move |ev| { if let Ok(amount) = event_target_value(&ev).parse::<u64>() { let factor = match worker_interval_unit.get_untracked().as_str() { "days" => 1440, "hours" => 60, _ => 1 }; worker_config.update(|c| c.interval_minutes = amount.saturating_mul(factor)); } } /><select class="text" prop:value=move || worker_interval_unit.get() on:change=move |ev| { let unit = event_target_value(&ev); let factor = match unit.as_str() { "days" => 1440, "hours" => 60, _ => 1 }; worker_interval_unit.set(unit); worker_config.update(|c| c.interval_minutes = c.interval_minutes.max(factor).div_ceil(factor) * factor); }><option value="minutes">"Minutes"</option><option value="hours">"Hours"</option><option value="days">"Days"</option></select></div></label>
                                </div>
                                <div class="settings-worker-options"><label><input type="checkbox" prop:checked=move || worker_config.get().schedule_enabled on:change=move |ev| worker_config.update(|c| c.schedule_enabled = event_target_checked(&ev)) /><span>"Enable interval schedule"</span></label><label><input type="checkbox" prop:checked=move || worker_config.get().auto_approve on:change=move |ev| worker_config.update(|c| c.auto_approve = event_target_checked(&ev)) /><span>"Auto approve Cline actions"</span></label></div>
                                <p class="muted">"The checkout must contain taskitty.json pointing to the selected workspace. Cline provider credentials stay in Cline. The schedule runs while the local API server is running."</p>
                                <div class="settings-worker-actions"><button class="btn primary" type="button" disabled=move || worker_busy.get() || !status.get().running on:click=move |_| { worker_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::automation_worker_save(worker_config.get_untracked()).await { Ok(snapshot) => { worker_config.set(snapshot.config); worker_status.set(snapshot.status); worker_message.set("Worker settings saved.".into()); }, Err(e) => worker_message.set(e), } worker_busy.set(false); }); }><Pin size=15 />"Save worker settings"</button><button class="btn" type="button" disabled=move || worker_busy.get() || !status.get().running on:click=move |_| { worker_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::automation_worker_get().await { Ok(snapshot) => { worker_config.set(snapshot.config); worker_status.set(snapshot.status); worker_message.set("Status refreshed.".into()); }, Err(e) => worker_message.set(e), } worker_busy.set(false); }); }><Network size=15 />"Refresh status"</button></div>
                                <div class="settings-worker-actions"><input class="text" type="number" min="1" placeholder="Task ID for a specific run" prop:value=move || worker_task_id.get() on:input=move |ev| worker_task_id.set(event_target_value(&ev)) /><button class="btn" type="button" disabled=move || worker_busy.get() || !status.get().running || worker_status.get().running on:click=move |_| { let id = worker_task_id.get_untracked().parse::<i64>().ok(); if id.is_none() { worker_message.set("Enter a valid task ID.".into()); return; } worker_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::automation_worker_run(id, worker_config.get_untracked().workspace, None).await { Ok(s) => { worker_status.set(s); worker_message.set("Cline started for the selected task.".into()); }, Err(e) => worker_message.set(e), } worker_busy.set(false); }); }><GitBranch size=15 />"Run task"</button><button class="btn" type="button" disabled=move || worker_busy.get() || !status.get().running || worker_status.get().running on:click=move |_| { worker_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::automation_worker_run(None, worker_config.get_untracked().workspace, None).await { Ok(s) => { worker_status.set(s); worker_message.set("Cline started for the next eligible task.".into()); }, Err(e) => worker_message.set(e), } worker_busy.set(false); }); }><GitBranch size=15 />"Run next"</button></div>
                                <p class="muted" role="status">{move || { let s = worker_status.get(); if s.running { format!("Working on task #{}", s.active_task_id.unwrap_or_default()) } else if let Some(e) = s.last_error { e } else { worker_message.get() } }}</p>
                            </section>
                            <section class="settings-section settings-server-card settings-integration-primary">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Network size=18 /></span><div><h3>"Local API server"</h3><p class="muted">{move || if status.get().url.is_empty() { "Loopback-only connection (status unavailable)".to_string() } else { format!("Loopback-only connection at {}", status.get().url) }}</p></div></div><div class=move || if !server_error.get().is_empty() { "api-status error" } else if status.get().running { "api-status on" } else { "api-status off" } role="status"><span class=move || if !server_error.get().is_empty() { "api-dot err" } else if status.get().running { "api-dot on" } else { "api-dot off" } aria-hidden="true"></span><strong>{move || if !server_error.get().is_empty() { "Error".to_string() } else if status.get().running { "Running".to_string() } else { "Stopped".to_string() }}</strong></div></header>
                                <div class="settings-server-detail"><div><span>"STATUS"</span><strong class=move || if server_error.get().is_empty() { "" } else { "error" }>{move || if !server_error.get().is_empty() { server_error.get() } else { match (status.get().running, status.get().pid) { (true, Some(pid)) => format!("Running · PID {pid}"), (true, None) => "Running".to_string(), _ => "Not running".to_string() } }}</strong></div><button class="btn api-toggle" type="button" disabled=move || busy.get() on:click=move |_| if status.get().running { stop_action() } else { start_action() }>{move || if busy.get() { "Working…" } else if status.get().running { "Stop server" } else { "Start server" }}</button></div>
                            </section>

                            <section class="settings-section settings-token-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Pin size=18 /></span><div><h3>"Access token"</h3><p class="muted">"Stored locally. Keep this credential private."</p></div></div><span class="settings-private">"Private"</span></header>
                                <div class="token-row">
                                    <input class="text api-token" type=move || if token_visible.get() { "text" } else { "password" } readonly prop:value=move || token.get() aria-label="API token" />
                                    <button class="btn" type="button" on:click=move |_| token_visible.update(|shown| *shown = !*shown)>{move || if token_visible.get() { "Hide" } else { "Show" }}</button>
                                    <button class="btn primary" type="button" title="Copy token to clipboard" on:click=copy_action>{"Copy"}</button>
                                </div>
                            </section>

                            <section class="settings-section settings-server-card settings-companion-card settings-companion-icon-card">
                                <span class="settings-card-icon settings-card-floating-icon"><GitBranch size=18 /></span>
                                <header><div><h3>"Android companion"</h3><p class="muted">{move || if companion.get().enabled { if companion.get().url.is_empty() { "Enabled — start the local server to open the listener".to_string() } else if companion.get().mode == "tls" { format!("Encrypted endpoint open at {} (phones must trust the self-signed certificate once)", companion.get().url) } else { format!("LAN endpoint open at {}", companion.get().url) } } else { "Opt-in pairing for the Android app. The desktop master token never works on this listener.".to_string() }}</p></div><div class=move || if companion.get().enabled { "api-status on" } else { "api-status off" } role="status"><span class=move || if companion.get().enabled { "api-dot on" } else { "api-dot off" } aria-hidden="true"></span><strong>{move || if companion.get().enabled { "Enabled".to_string() } else { "Disabled".to_string() }}</strong></div></header>
                                <div class="settings-server-detail"><div><span>"Endpoint URL"</span><strong>{move || if companion.get().url.is_empty() { "—".to_string() } else { companion.get().url.clone() }}</strong></div><div class="companion-mode" role="radiogroup" aria-label="Companion transport"><button type="button" role="radio" aria-checked=move || aria_state(companion_mode.get() == "lan") disabled=move || companion_busy.get() on:click=move |_| { if companion.get_untracked().enabled && companion.get_untracked().mode != "lan" { apply_companion_mode("lan"); } else { companion_mode.set("lan".to_string()); } }>"Plain LAN"</button><button type="button" role="radio" aria-checked=move || aria_state(companion_mode.get() == "tls") disabled=move || companion_busy.get() on:click=move |_| { if companion.get_untracked().enabled && companion.get_untracked().mode != "tls" { apply_companion_mode("tls"); } else { companion_mode.set("tls".to_string()); } }>"Encrypted TLS"</button></div><button class="btn api-toggle" type="button" disabled=move || companion_busy.get() on:click=move |_| { let next = !companion.get_untracked().enabled; let mode = companion_mode.get(); companion_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::companion_set_enabled(next, &mode).await { Ok(s) => { companion_mode.set(s.mode.clone()); companion.set(s); } Err(e) => set_status(m, format!("could not update the companion endpoint: {e}")), } companion_busy.set(false); }); }>{move || if companion_busy.get() { "Working…" } else if companion.get().enabled { "Disable endpoint" } else { "Enable endpoint" }}</button></div>
                                <div class="companion-pairing">
                                    {move || match companion.get().pairing_code.clone() {
                                        None => view! { <button class="btn" type="button" disabled=move || companion_busy.get() || !companion.get().enabled on:click=move |_| { companion_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::companion_pairing_start().await { Ok(s) => companion.set(s), Err(e) => set_status(m, format!("could not start pairing: {e}")), } companion_busy.set(false); }); }>{move || if companion_busy.get() { "Working…" } else { "Start pairing" }}</button> }.into_any(),
                                        Some(code) => view! { <div class="companion-pairing-active">
                                            <div class="companion-qr" inner_html=move || companion.get().qr_svg.clone().unwrap_or_default() />
                                            <div><span>"PAIRING CODE"</span><strong class="companion-code">{code}</strong><p class="muted">"Scan the QR or type the code in Taskitty on your phone. The code is single-use and never shown again."</p></div>
                                            {move || companion.get().tls_fingerprint.clone().map(|fingerprint| view! { <div><span>"TLS FINGERPRINT"</span><strong class="companion-code">{fingerprint}</strong><p class="muted">"Copy this value into Android to pin this desktop certificate."</p></div> })}
                                            <button class="btn" type="button" disabled=move || companion_busy.get() on:click=move |_| { companion_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::companion_pairing_cancel().await { Ok(s) => companion.set(s), Err(e) => set_status(m, format!("could not cancel pairing: {e}")), } companion_busy.set(false); }); }>"Cancel pairing"</button>
                                        </div> }.into_any(),
                                    }}
                                </div>
                                <div class="companion-devices-wrap">
                                    <span class="companion-label">"PAIRED DEVICES"</span>
                                    {move || if companion.get().devices.is_empty() {
                                        view! { <p class="muted">"No paired devices yet."</p> }.into_any()
                                    } else {
                                        view! { <ul class="companion-devices">{companion.get().devices.iter().map(|d| { let id = d.id.clone(); let name = d.name.clone(); let created_at = d.created_at.clone(); view! { <li><div><strong>{name}</strong><small>{format!("Paired {}", created_at)}</small></div><button class="btn" type="button" disabled=move || companion_busy.get() on:click=move |_| { companion_busy.set(true); let value = id.clone(); leptos::task::spawn_local(async move { match crate::ipc::companion_device_revoke(&value).await { Ok(s) => companion.set(s), Err(e) => set_status(m, format!("could not revoke the device: {e}")), } companion_busy.set(false); }); }>"Revoke"</button></li> } }).collect_view()}</ul> }.into_any()
                                    }}
                                </div>
                            </section>

                            <section class="settings-section settings-about-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><FileText size=18 /></span><div><h3>"Connection guide"</h3><p class="muted">"Use the local /v1 endpoints from scripts and development tools."</p></div></div></header>
                                <div class="api-info">
                                    <p>{"The server only binds to 127.0.0.1 and never leaves this machine. Every write requires the token above."}</p>
                                    <code class="api-info-cmd">{move || format!("curl -H \"Authorization: Bearer <token>\" {}/v1/health", status.get().url)}</code>
                                    <p>{"Server state and logs live in Taskitty's local data folder. The service may continue running after this window closes."}</p>
                                </div>
                            </section>
                        </div>
                    </div>
                    <footer class="settings-footer"><span>"Changes save automatically"</span><button class="btn primary" type="button" on:click=close>"Done"</button></footer>
                </div>
            </section>
        </div>
    }
}

fn WindowChrome(m: AppModel) -> impl IntoView {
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
fn rail_button(m: AppModel, label: &'static str, icon: AnyView, target: MainView) -> impl IntoView {
    let label_owned = label.to_string();
    view! {
        <button
            class=move || if m.active_view.get() == target { "rail-btn active" } else { "rail-btn" }
            title=label_owned.clone()
            aria-label=label_owned.clone()
            on:click=move |_| m.active_view.set(target)
        >{icon}</button>
    }
}

/// Compact global navigation rail from the generated desktop design.
/// between the workspace areas (Unity's plan / calendar / milestones /
/// progress report tabs); board navigation stays in the workspace sidebar.
fn AppRail(m: AppModel) -> impl IntoView {
    view! {
        <nav class="app-rail" aria-label="Application">
            <div class="brand-mark" aria-label="Taskitty"><img src={cat_logo_src()} alt="" /></div>
            <div class="rail-nav">
                { rail_button(m, "Boards", view! { <House size=20 /> }.into_any(), MainView::Boards) }
                { rail_button(m, "Calendar", view! { <CalendarDays size=20 /> }.into_any(), MainView::Calendar) }
                { rail_button(m, "Milestones", view! { <Flag size=20 /> }.into_any(), MainView::Milestones) }
                { rail_button(m, "Mind map", view! { <Network size=20 /> }.into_any(), MainView::MindMap) }
                { rail_button(m, "Flow Chart", view! { <GitBranch size=20 /> }.into_any(), MainView::Flowchart) }
                { rail_button(m, "Progress report", view! { <FileText size=20 /> }.into_any(), MainView::Report) }
                { rail_button(m, "Project Outlook", view! { <TrendingUp size=20 /> }.into_any(), MainView::Outlook) }
                { rail_button(m, "Notes", view! { <StickyNote size=20 /> }.into_any(), MainView::Notes) }
                { rail_button(m, "Blog posts", view! { <FileText size=20 /> }.into_any(), MainView::Blog) }
                { rail_button(m, "Workspaces", view! { <FolderKanban size=20 /> }.into_any(), MainView::Workspaces) }
            </div>
            <div class="rail-footer">
                <button class="rail-btn" title="Settings" aria-label="Settings" on:click=move |_| m.settings_open.set(true)><Settings size=20 /></button>
                <button class="rail-btn user-avatar" title="Profile" aria-label="Open profile" on:click=move |_| m.profile_open.set(true)>{move || { let n = m.my_member_name.get(); if n.is_empty() { "?".to_string() } else { n.chars().next().unwrap_or('?').to_ascii_uppercase().to_string() } }}</button>
            </div>
        </nav>
    }
}

/// Left column: board list + "new board" input.
fn Sidebar(m: AppModel) -> impl IntoView {
    let new_name = RwSignal::new(String::new());
    let note_filter = RwSignal::new(String::new());
    let workspace_signal = m.workspaces;
    // Card 171: sidebar workspace-group filter (None = all groups). Session-local UI state.
    let ws_group_filter: RwSignal<Option<i64>> = RwSignal::new(None);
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
            <div class="workspace-head">
                <div class="workspace-selects">
                    <span class="eyebrow">Workspace</span>
                    // Visible folder picker above the workspace selector; hidden if no groups exist.
                    { move || {
                        let groups = m.workspace_groups.get();
                        if groups.is_empty() { return view! {}.into_any(); }
                        view! {
                            <details class="ws-group-picker dismiss-on-outside">
                                <summary title="Filter workspaces by group" aria-label="Workspace group filter">
                                    <FolderKanban size=15 />
                                    <span class="ws-group-picker-label">{move || {
                                        let all_groups = m.workspace_groups.get();
                                        effective_group_filter(&all_groups, ws_group_filter.get())
                                            .map(|id| crate::workspace::group_path(&all_groups, id))
                                            .filter(|path| !path.is_empty())
                                            .unwrap_or_else(|| "All workspace groups".into())
                                    }}</span>
                                    <span class="ws-group-picker-chevron"><ChevronDown size=14 /></span>
                                </summary>
                                <div class="ws-group-picker-menu" role="group" aria-label="Workspace groups">
                                    <button type="button" class=move || if ws_group_filter.get().is_none() { "ws-group-picker-option selected" } else { "ws-group-picker-option" }
                                        on:click=move |_| { ws_group_filter.set(None); close_open_popovers(); }>
                                        <span class="ws-group-picker-mark"><FolderKanban size=14 /></span>
                                        <span>"All workspace groups"</span>
                                        <span class="ws-group-picker-check">{move || if ws_group_filter.get().is_none() { view! { <Check size=14 /> }.into_any() } else { view! {}.into_any() }}</span>
                                    </button>
                                // Card 171: keyed by group id so each <option> node survives list
                                // changes — the browser's native selection lives on the element, and
                                // positional node reuse would leave a stale selection on an option
                                // that now carries different data.
                                {workspace_group_picker_entries(&groups).into_iter().map(|(group, depth)| {
                                    let id = group.id;
                                    let name = group.name;
                                    let mark: AnyView = match group.icon {
                                        Some(icon) => view! { <span class="ws-group-picker-mark">{icon}</span> }.into_any(),
                                        None => view! { <span class="ws-group-picker-mark"><Folder size=14 /></span> }.into_any(),
                                    };
                                        let indent = depth * 14;
                                        let style = group.color.map(|color| format!("--group-indent:{indent}px;--ws-group-picker-color:{color}")).unwrap_or_else(|| format!("--group-indent:{indent}px"));
                                    view! {
                                        <button type="button" style=style
                                            class=move || if ws_group_filter.get() == Some(id) { "ws-group-picker-option selected" } else { "ws-group-picker-option" }
                                            aria-pressed=move || aria_state(ws_group_filter.get() == Some(id))
                                            on:click=move |_| { ws_group_filter.set(Some(id)); close_open_popovers(); }>
                                            {mark}
                                            <span class="ws-group-picker-option-name">{name}</span>
                                            <span class="ws-group-picker-check">{move || if ws_group_filter.get() == Some(id) { view! { <Check size=14 /> }.into_any() } else { view! {}.into_any() }}</span>
                                        </button>
                                    }
                                }).collect::<Vec<_>>() }
                                </div>
                            </details>
                        }.into_any()
                    }}
                    // Workspace selection: switching the database reloads all app data.
                    <select class="ws-select" title="Switch workspace" aria-label="Workspace"
                        prop:value=move || {
                            // Card 171: re-apply on group-filter changes too, so a manual pick whose
                            // option node was removed by the new filter (e.g., after a failed switch)
                            // can't leave the dropdown unselected. With keyed options the active
                            // workspace's node always survives, so this converges regardless of order.
                            // The value intentionally mirrors the true active workspace at all times:
                            // picking another option immediately triggers switch_to_workspace, so a
                            // non-active selection is transient and there is nothing to preserve when
                            // the group filter changes (a failed switch snapping back is correct).
                            let _ = ws_group_filter.get();
                            m.workspaces.get().iter().find(|w| w.active).map(|w| w.path.clone()).unwrap_or_default()
                        }
                        on:change=move |ev| {
                            let path = event_target_value(&ev);
                            // Re-picking the current workspace is a no-op (avoids a needless full reload).
                            if path.is_empty() || m.workspaces.get().iter().any(|w| w.active && w.path == path) { return; }
                            let m2 = m.clone();
                            leptos::task::spawn_local(async move { switch_to_workspace(m2, path).await });
                        }>
                        // Grouped native options preserve keyboard behavior while showing each
                        // workspace beneath a titled, full-path folder section.
                        <For
                            each=move || sidebar_workspace_groups(m.clone(), ws_group_filter.get())
                            key=|(label, _): &(String, Vec<crate::ipc::WorkspaceEntry>)| label.clone()
                            children=move |(label, entries): (String, Vec<crate::ipc::WorkspaceEntry>)| view! {
                                <optgroup label=label>
                                    <For
                                        each=move || entries.clone()
                                        key=|entry: &crate::ipc::WorkspaceEntry| entry.path.clone()
                                        children=move |entry: crate::ipc::WorkspaceEntry| {
                                            let path = entry.path;
                                            let selected_path = path.clone();
                                            let name = if entry.favorite {
                                                format!("\u{2605} {}", entry.name)
                                            } else {
                                                entry.name
                                            };
                                            view! { <option value=path prop:selected=move || workspace_signal.get().iter().any(|workspace| workspace.active && workspace.path == selected_path)>{name}</option> }
                                        }
                                    />
                                </optgroup>
                            }
                        />
                    </select>
                </div>
                <button class="icon-btn" title="Manage workspaces" on:click=move |_| m.active_view.set(MainView::Workspaces)>{ "•••" }</button>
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
            <div class="sidekitty-foot"><img src={sidekitty_src()} alt="" aria-hidden="true" /></div>

        </aside>
    }
}

fn board_row(m: AppModel, b: Board) -> impl IntoView {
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
                    }>{ "\u{270E}".to_string() }</button>
                    <button class="icon-btn danger" title="Delete board" on:click=move |ev| {
                        stop_propagation(&ev);
                        if confirm("Delete this board and all its lists and cards?") {
                            leptos::task::spawn_local(async move { remove_board_flow(m2, bid).await });
                        }
                    }>{ "\u{1F5D1}".to_string() }</button>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
            <button class="icon-btn board-settings-btn" title="Board settings" on:click=move |ev| { stop_propagation(&ev); m.board_settings_pinned.set(false); m.board_settings_id.set(Some(bid)); }><Settings size=14 /></button>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflection_note_joins_filled_sections_in_order() {
        let note = compose_reflection_note([
            ("Cause", "  Needed for the release ".to_string(), false),
            ("Solution", String::new(), false),
            ("Todos", "Polish it later".to_string(), false),
        ])
        .unwrap();
        assert_eq!(
            note,
            "Cause: Needed for the release\nTodos: Polish it later"
        );
    }

    #[test]
    fn reflection_note_skips_covered_and_blank_sections() {
        let note = compose_reflection_note([
            ("Cause", "covered elsewhere".to_string(), true),
            ("Other", "   ".to_string(), false),
        ]);
        assert_eq!(note, None);
    }

    #[test]
    fn reflection_note_trims_whitespace() {
        let note =
            compose_reflection_note([("Findings", "\n  Pitfall found.  \n".to_string(), false)])
                .unwrap();
        assert_eq!(note, "Findings: Pitfall found.");
    }

    #[test]
    fn aria_state_uses_lowercase_tokens() {
        // CSS selectors match [attr="true"] and ARIA requires the lowercase tokens;
        // Rust's bool Display ("True"/"False") would break both.
        assert_eq!(aria_state(true), "true");
        assert_eq!(aria_state(false), "false");
    }

    #[test]
    fn page_apply_allowed_relaxes_scroll_invalidation_only_for_initial_restores() {
        // Fresh state: apply for both appended pages and initial restores.
        assert!(page_apply_allowed(true, true, false, true));
        assert!(page_apply_allowed(true, true, true, true));
        // A real vertical scroll in flight invalidates a page appended onto an existing prefix...
        assert!(!page_apply_allowed(true, false, false, true));
        // ...but never an initial-restore page: its target is fixed at the column head, so
        // dropping it would starve a visible empty column under continuous scrolling.
        assert!(page_apply_allowed(true, false, true, true));
        // A full-board refetch or any concurrent change to the resident prefix always wins,
        // even for initial restores (a second load or mutation filling the column in flight).
        assert!(!page_apply_allowed(false, true, true, true));
        assert!(!page_apply_allowed(true, false, true, false));
    }

    #[test]
    fn resident_budget_gives_focused_list_a_larger_bounded_batch() {
        // Ordinary multi-list views share the tight cap so cards spread across
        // columns instead of piling into one.
        assert_eq!(resident_budget(false), MAX_RESIDENT_TASKS);
        // A focused list is the only resident list, so it may hold a larger batch
        // to scroll through comfortably — but still bounded (never unbounded).
        assert_eq!(resident_budget(true), MAX_RESIDENT_TASKS_FOCUSED);
        assert!(MAX_RESIDENT_TASKS_FOCUSED > MAX_RESIDENT_TASKS);
    }

    fn ws_entry(name: &str, group_id: Option<i64>, active: bool) -> crate::ipc::WorkspaceEntry {
        crate::ipc::WorkspaceEntry {
            name: name.into(),
            path: format!("/data/{name}.db"),
            alias: name.to_lowercase(),
            active,
            default: false,
            group_id,
            favorite: false,
            online_cache: false,
            project_dir: None,
        }
    }

    fn ws_entry_fav(name: &str, group_id: Option<i64>, active: bool) -> crate::ipc::WorkspaceEntry {
        let mut w = ws_entry(name, group_id, active);
        w.favorite = true;
        w
    }

    #[test]
    fn group_subtree_includes_root_and_descendants_only() {
        let groups = vec![
            crate::ipc::WorkspaceGroup {
                id: 1,
                name: "Work".into(),
                alias: "work".into(),
                parent_id: None,
                icon: None,
                color: None,
            },
            crate::ipc::WorkspaceGroup {
                id: 2,
                name: "Web".into(),
                alias: "web".into(),
                parent_id: Some(1),
                icon: None,
                color: None,
            },
            crate::ipc::WorkspaceGroup {
                id: 3,
                name: "Deep".into(),
                alias: "deep".into(),
                parent_id: Some(2),
                icon: None,
                color: None,
            },
            crate::ipc::WorkspaceGroup {
                id: 4,
                name: "Home".into(),
                alias: "home".into(),
                parent_id: None,
                icon: None,
                color: None,
            },
        ];
        let subtree = group_subtree_ids(&groups, 1);
        assert_eq!(
            subtree,
            [1, 2, 3]
                .iter()
                .cloned()
                .collect::<std::collections::HashSet<_>>()
        );
        // A leaf has no descendants of its own.
        assert_eq!(
            group_subtree_ids(&groups, 3),
            std::collections::HashSet::from([3])
        );
    }

    #[test]
    fn workspace_group_picker_entries_keep_the_folder_hierarchy_visible() {
        let groups = vec![
            crate::ipc::WorkspaceGroup {
                id: 1,
                name: "URage".into(),
                alias: "urage".into(),
                parent_id: None,
                icon: None,
                color: None,
            },
            crate::ipc::WorkspaceGroup {
                id: 2,
                name: "Assets".into(),
                alias: "assets".into(),
                parent_id: Some(1),
                icon: None,
                color: None,
            },
            crate::ipc::WorkspaceGroup {
                id: 3,
                name: "Unity".into(),
                alias: "unity".into(),
                parent_id: Some(2),
                icon: None,
                color: None,
            },
            crate::ipc::WorkspaceGroup {
                id: 4,
                name: "Personal".into(),
                alias: "personal".into(),
                parent_id: None,
                icon: None,
                color: None,
            },
        ];
        let rows: Vec<_> = workspace_group_picker_entries(&groups)
            .into_iter()
            .map(|(group, depth)| (group.name, depth))
            .collect();
        assert_eq!(
            rows,
            [
                ("Personal".into(), 0),
                ("URage".into(), 0),
                ("Assets".into(), 1),
                ("Unity".into(), 2)
            ]
        );
    }

    #[test]
    fn group_filter_keeps_workspace_in_picked_folder_and_subfolders() {
        let groups = vec![
            crate::ipc::WorkspaceGroup {
                id: 1,
                name: "Work".into(),
                alias: "work".into(),
                parent_id: None,
                icon: None,
                color: None,
            },
            crate::ipc::WorkspaceGroup {
                id: 2,
                name: "Web".into(),
                alias: "web".into(),
                parent_id: Some(1),
                icon: None,
                color: None,
            },
        ];
        let list = vec![
            ws_entry("default", None, true),
            ws_entry("api", Some(1), false),
            ws_entry("web-frontend", Some(2), false),
            ws_entry("home-blog", None, false),
        ];
        // No filter: everything.
        assert_eq!(workspaces_for_group_filter(&list, &groups, None).len(), 4);
        // Picking "Work" matches workspaces in Work and its subfolder Web...
        let names: Vec<_> = workspaces_for_group_filter(&list, &groups, Some(1))
            .into_iter()
            .map(|w| w.name)
            .collect();
        assert_eq!(names, ["api", "web-frontend"]);
        // ...and picking the subfolder alone matches only its own workspace.
        let names: Vec<_> = workspaces_for_group_filter(&list, &groups, Some(2))
            .into_iter()
            .map(|w| w.name)
            .collect();
        assert_eq!(names, ["web-frontend"]);
    }

    #[test]
    fn effective_group_filter_falls_back_to_all_when_group_is_gone() {
        let groups = vec![crate::ipc::WorkspaceGroup {
            id: 1,
            name: "Work".into(),
            alias: "work".into(),
            parent_id: None,
            icon: None,
            color: None,
        }];
        assert_eq!(effective_group_filter(&groups, Some(1)), Some(1));
        // A deleted group (id 9) must not hide every workspace.
        assert_eq!(effective_group_filter(&groups, Some(9)), None);
        assert_eq!(effective_group_filter(&[], None), None);
    }

    #[test]
    fn workspace_select_groups_title_folders_and_sort_members() {
        let groups = vec![
            crate::ipc::WorkspaceGroup {
                id: 1,
                name: "Work".into(),
                alias: "work".into(),
                parent_id: None,
                icon: None,
                color: None,
            },
            crate::ipc::WorkspaceGroup {
                id: 2,
                name: "Clients".into(),
                alias: "clients".into(),
                parent_id: Some(1),
                icon: None,
                color: None,
            },
            crate::ipc::WorkspaceGroup {
                id: 3,
                name: "Archive".into(),
                alias: "archive".into(),
                parent_id: None,
                icon: None,
                color: None,
            },
        ];
        let grouped = workspace_select_groups(
            vec![
                ws_entry("Zulu", Some(1), false),
                ws_entry_fav("beta", Some(1), false),
                ws_entry("Client portal", Some(2), false),
                ws_entry("Scratch", None, false),
                ws_entry("Old plan", Some(3), false),
            ],
            &groups,
        );
        let labels: Vec<_> = grouped.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(
            labels,
            ["Archive", "Work", "Work / Clients", "Ungrouped workspaces"]
        );
        let work_names: Vec<_> = grouped[1]
            .1
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(work_names, ["beta", "Zulu"]);
    }

    #[test]
    fn favorites_first_pins_favorited_workspaces_to_the_top() {
        let list = vec![
            ws_entry("default", None, true),
            ws_entry_fav("api", Some(1), false),
            ws_entry("web-frontend", Some(2), false),
            ws_entry_fav("home-blog", None, false),
        ];
        let names: Vec<_> = favorites_first(list).into_iter().map(|w| w.name).collect();
        // Favorites come first (in their original relative order)...
        assert_eq!(names[0..2], ["api", "home-blog"]);
        // ...and the rest keeps its original relative order.
        assert_eq!(names[2..], ["default", "web-frontend"]);

        // No favorites: order is untouched (stable sort).
        let plain = vec![ws_entry("a", None, false), ws_entry("b", None, true)];
        let names: Vec<_> = favorites_first(plain).into_iter().map(|w| w.name).collect();
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn saved_board_restores_only_a_known_board_in_its_own_workspace() {
        let boards = vec![
            Board { id: 7, name: "General".into(), ..Default::default() },
            Board { id: 9, name: "Planning".into(), ..Default::default() },
        ];
        let saved = serde_json::json!({
            "C:\\work\\alpha.sqlite": 9,
            "C:\\work\\beta.sqlite": 7,
        })
        .to_string();
        assert_eq!(saved_board_for_workspace(&saved, "C:\\work\\alpha.sqlite", &boards), Some(9));
        assert_eq!(saved_board_for_workspace(&saved, "C:\\work\\beta.sqlite", &boards), Some(7));
        assert_eq!(saved_board_for_workspace(&saved, "C:\\work\\gamma.sqlite", &boards), None);
        assert_eq!(saved_board_for_workspace(r#"{\"C:\\\\work\\\\alpha.sqlite\":99}"#, "C:\\work\\alpha.sqlite", &boards), None);
        assert_eq!(saved_board_for_workspace("not json", "C:\\work\\alpha.sqlite", &boards), None);
    }
}

/// Guards card deletion from every desktop UI entry point. A recurring card is
/// the source for all of its generated calendar occurrences, so removing it is
/// more consequential than removing an ordinary card. Keep the ordinary
/// confirmation first, then require an explicit second acknowledgement only
/// for persisted recurring cards.
pub fn confirm_task_deletion(is_recurring: bool) -> bool {
    if !confirm("Delete this task?") {
        return false;
    }
    !is_recurring
        || confirm(
            "This is a recurring task. Deleting it permanently removes its recurrence and all future occurrences. Delete it?",
        )
}
