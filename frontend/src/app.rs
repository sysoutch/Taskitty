//! Root view, shared reactive state, and board-level flows.
//!
//! All transient UI state (draft texts, editor fields, rename targets) lives on
//! [`AppModel`], a bundle of `Copy` signals. Child views are plain functions
//! taking an owned copy; they may be rebuilt at any time without losing what
//! the user has typed, because drafts live in the model too.

use std::collections::{HashMap, HashSet};

use leptos::prelude::*;
use lucide_leptos::{
    FolderSearch,
    AtSign, CalendarDays, ChartColumn, Check, ChevronRight, CircleAlert, CircleQuestionMark,
    ClipboardCheck, Copy, Ellipsis, FileText, Flag, Folder, FolderKanban, GitBranch, House,
    Lightbulb, ListTodo, Maximize, Mic, Minus, Moon, Network, Palette, Pin, PinOff, Plus, Save, Search, Settings, StickyNote,
    Sun, Tag, TrendingUp, UserRound, X,
};
use taskitty_model::{Board, Member, MilestoneCategory, Note, Task};
use wasm_bindgen::{closure::Closure, JsCast, JsValue}; // for timers and `.dyn_ref()` downcasts

mod status;
mod files;
mod workspaces;
mod board_data;
mod board_filter;
mod dom;
mod go_to;
mod dates;
mod theme;
mod reflections;
mod overlays;
mod settings;
mod chrome;
pub use status::*;
pub use files::*;
pub use workspaces::*;
pub use board_data::*;
pub use board_filter::*;
pub use dom::*;
pub use dom::event_target_value;
use dom::event_target_checked;
pub use go_to::*;
pub use dates::*;
pub use theme::*;
use reflections::*;
use overlays::*;
use settings::*;
use chrome::*;

/// The main area shown right of the sidebar. Mirrors Unity's workspace tabs:
/// the plan board (kanban), the calendar view (`UR_TkCalendarViewPanel`), the
/// milestones panel (`UR_TkMilestonesPanel`), the progress report
/// (`UR_TkProgressReporterViewPanel`) and a workspaces manager for switching
/// between database files.
/// Renders a panel of the current view inside the sidebar instead of in the
/// view's own area.
///
/// Views without a list of their own (calendar, milestones, report, outlook,
/// mind map, blog) left the sidebar empty. Each now docks the panel that
/// steers or summarises it there, which also gives its main area the room
/// back. The panel stays part of its view: same state, same handlers, and it
/// leaves the sidebar when the view does.
pub fn dock_sidebar<F>(m: AppModel, panel: F) -> AnyView
where
    F: Fn() -> AnyView + Clone + Send + Sync + 'static,
{
    view! {
        {move || {
            // The slot exists once the sidebar is mounted; until then there is nowhere to dock.
            let slot = m.sidebar_slot.get()?;
            let mount: web_sys::Element = slot.into();
            let panel = panel.clone();
            Some(view! { <leptos::portal::Portal mount=mount>{panel()}</leptos::portal::Portal> })
        }}
    }
    .into_any()
}

/// The pages of the Workspaces view. The sidebar's buttons switch between
/// them, so the manager is three short pages instead of one long scroll.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WorkspacePage {
    /// Registered workspaces, by group.
    Browse,
    /// Create a new local or PostgreSQL workspace.
    Create,
    /// Work from a folder on disk: add a database file, create one workspace
    /// per subfolder, or link the folder's project.
    Folder,
}

#[derive(Clone, Copy, PartialEq)]
pub enum MainView {
    Boards,
    Calendar,
    Milestones,
    MindMap,
    Flowchart,
    /// Auto-built graph of how tasks connect (task #341).
    Connections,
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
    /// [`filter_key`] of the filter the resident rows and `total` were fetched
    /// under (`0` = unfiltered). Under a filter `total` counts matches and row
    /// offsets index matching cards only.
    pub filter_key: u64,
    /// `total` came from the backend under `filter_key` (not an estimate).
    pub counted: bool,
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
    /// What the Connections view shows; edited from the view and its sidebar (task #341).
    pub connections_filter: RwSignal<taskitty_model::GraphFilter>,
    /// Tags available to the Connections filter (from the boards it shows).
    pub connections_tags: RwSignal<Vec<taskitty_model::Tag>>,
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
    /// Agent context overlay (USER.md, SOUL.md, project prompt); opened from the rail or on first start.
    pub agent_context_open: RwSignal<bool>,
    /// The agent context overlay shows the interview instead of the editor.
    pub agent_interview: RwSignal<bool>,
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
    /// Page of the Workspaces view picked in the sidebar.
    pub ws_page: RwSignal<WorkspacePage>,
    /// The sidebar's slot for the current view's own panel (see `dock_sidebar`).
    pub sidebar_slot: NodeRef<leptos::html::Div>,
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
    /// Task editor: the milestone picker is open (task #354).
    pub edit_milestones_open: RwSignal<bool>,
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
    /// Path of the export the current toast reports (desktop): drives its
    /// "Show in Explorer" action. Cleared by every newer status, like `move_notice`.
    pub export_notice: RwSignal<Option<String>>,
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
    /// Lists the reader parked at their very end. Every restore path (scroller
    /// replacement, page loads, re-measures) puts these back at the real bottom;
    /// only explicit upward input (wheel, keys, thumb) clears the pin, so a
    /// lossy pixel restore can never strand the list a few cards short.
    pub list_scroll_pinned: RwSignal<HashSet<i64>>,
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
    /// Learned card footprint per list (`list_id` -> average measured outer height, px).
    /// Unmeasured and not-yet-loaded rows reserve this instead of one global guess, so
    /// a list of tall cards does not keep growing while it is scrolled to the end.
    pub card_est: RwSignal<HashMap<i64, f32>>,
    /// Scroller width each list's card heights were measured at; when the width
    /// changes (window resize, sidebar, focus) the list's heights are re-measured.
    pub card_measure_width: RwSignal<HashMap<i64, i32>>,
    /// Measured card heights by full-list index (`list_id` -> (card total the cache
    /// was built for, index -> outer height px)). Unloaded cards above and below the
    /// resident page use these once visited, so the column's total height stays the
    /// same whichever page is loaded (card 314). Dropped when the card count changes.
    pub card_heights_by_pos: RwSignal<HashMap<i64, (i64, HashMap<usize, f32>)>>,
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
        connections_filter: RwSignal::new(taskitty_model::GraphFilter::default()),
        connections_tags: RwSignal::new(Vec::new()),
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
        agent_context_open: RwSignal::new(false),
        agent_interview: RwSignal::new(false),
        my_member_name: RwSignal::new(String::new()),
        profile_member_id: RwSignal::new(None),
        edit_title: RwSignal::new(String::new()),
        edit_desc: RwSignal::new(String::new()),
        edit_due: RwSignal::new(String::new()),
        edit_start: RwSignal::new(String::new()),
        edit_done: RwSignal::new(false),
        done_note_task: RwSignal::new(None),
        ws_page: RwSignal::new(WorkspacePage::Browse),
        sidebar_slot: NodeRef::new(),
        edit_doing: RwSignal::new(false),
        edit_onhold: RwSignal::new(false),
        edit_released: RwSignal::new(false),
        new_checklist_text: RwSignal::new(String::new()),
        new_todo_text: RwSignal::new(String::new()),
        status: RwSignal::new(String::new()),
        status_gen: RwSignal::new(0),
        move_notice: RwSignal::new(None),
        export_notice: RwSignal::new(None),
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
        list_scroll_pinned: RwSignal::new(HashSet::new()),
        list_scroll_gen: RwSignal::new(0),
        active_list_scroll: RwSignal::new(None),
        list_scroll_drag: RwSignal::new(None),
        card_heights: RwSignal::new(HashMap::new()),
        card_est: RwSignal::new(HashMap::new()),
        card_measure_width: RwSignal::new(HashMap::new()),
        card_heights_by_pos: RwSignal::new(HashMap::new()),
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
        edit_milestones_open: RwSignal::new(false),
        edit_estimate_open: RwSignal::new(false),
        column_space: RwSignal::new(Vec::new()),
    };

    // One shared derivation over the board graph + active card filter feeds every column shell and window below. The space is small (ids, positions, fingerprints + Arc'd rows) so keyed windows and spacers never deep-clone the full board per consumer — page appends only add new keys instead of replacing scrollers.
    Effect::new(move |_| {
        let space: Vec<(i64, crate::board::ColumnRows)> = match m.board.get() {
            Some(board) => {
                let f = m.card_filter.get();
                let now_iso = now_utc();
                // Board filter + per-list search (list-header Search button) as one
                // predicate per column — the same one the backend pages with, so the
                // resident rows it returned pass it unchanged. Between a filter edit
                // and its debounced refetch it narrows the rows already resident,
                // which keeps typing instant.
                let ls_target = m.list_search_target.get();
                let ls_queries = m.list_search_query.get();
                board
                    .lists
                    .iter()
                    .map(|l| {
                        let page_filter = crate::app::page_filter_for(&f, ls_target, &ls_queries, l.id);
                        let mut rows: Vec<(i64, i64, u32, std::sync::Arc<taskitty_model::Task>)> = l
                            .tasks
                            .iter()
                            .filter(|t| page_filter.as_ref().map_or(true, |pf| pf.matches(t, &now_iso)))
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
    // Filter / list-search edits refetch the affected columns (debounced).
    crate::app::watch_filter_changes(m);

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
    // First start: ask the user about themselves so agents get USER.md,
    // SOUL.md and a project prompt. Desktop main window only.
    if detached_comments.is_none() && crate::ipc::is_tauri() {
        leptos::task::spawn_local(async move {
            if let Ok(context) = crate::ipc::agent_context().await {
                if !context.onboarding_done {
                    m.agent_interview.set(true);
                    m.agent_context_open.set(true);
                }
            }
        });
    }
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

    // Workspace-wide data (Unity loads milestones/members for the whole app). Milestones
    // also load in the browser preview (served by /browser-api/milestones).
    leptos::task::spawn_local(async move {
        match crate::ipc::list_milestones().await {
            Ok(v) => m.milestones.set(v),
            Err(e) => set_status(m, format!("failed to load milestones: {e}")),
        }
    });
    if crate::ipc::is_tauri() {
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
                        MainView::Connections => crate::connections::ConnectionsArea(m.clone()).into_any(),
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
                    { move || if m.agent_context_open.get() { crate::agent_context::AgentContextOverlay(m.agent_context_open, m.agent_interview, m.active_workspace_name.into()) } else { view! {}.into_any() } }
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
                        {move || m.export_notice.get().map(|path| view! {
                            <button class="status-action status-action-reveal" type="button" title=format!("Show {path} in the file manager") on:click=move |_| {
                                let path = path.clone();
                                leptos::task::spawn_local(async move {
                                    if let Err(e) = crate::ipc::reveal_export_file(path).await { set_error_status(m, e); }
                                });
                            }><lucide_leptos::FolderOpen size=15 />{reveal_label()}</button>
                        })}
                        <button class="status-close" type="button" title="Dismiss notification" aria-label="Dismiss notification" on:click=move |_| { m.status.set(String::new()); m.move_notice.set(None); m.export_notice.set(None); }>{"×"}</button>
                    </div>
                }.into_any()
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    /// Every key `#tk:view:` parsing can produce opens a real view (Connections included).
    #[test]
    fn every_view_key_maps_to_a_main_view() {
        for name in ["boards", "calendar", "milestones", "mindmap", "flowchart", "connections", "graph", "report", "outlook", "notes", "blog", "workspaces"] {
            let (key, _) = crate::markdown::resolve_view(name).unwrap_or_else(|| panic!("{name} must resolve"));
            assert!(dom::main_view_from_key(key).is_some(), "{key} has no view");
        }
        assert!(dom::main_view_from_key("connections") == Some(MainView::Connections));
    }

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
