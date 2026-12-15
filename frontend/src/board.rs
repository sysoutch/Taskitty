//! Kanban area: board header, list columns, task cards.
//!
//! Reactivity model: [`BoardArea`] has exactly one reactive block on
//! `m.board`; whenever the backend graph is reloaded everything below it is
//! rebuilt from fresh snapshots. Per-column typing drafts live in
//! `AppModel::drafts`, so rebuilding never wipes user input. The lists
//! container additionally carries one reactive block on `m.card_filter` /
//! `m.filter_panel_open`: a filter change rebuilds the columns (and panel)
//! from fresh snapshots, and [`ListView`] applies the active filter at build
//! time — cards keep their original positions so DnD targets stay valid.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use either_of::Either;
use js_sys::{Array, Float32Array, Function, Object, Promise, Reflect};
use leptos::prelude::*;
use lucide_leptos::{
    ArrowRight, ArrowRightLeft, CircleCheck, CirclePause, CirclePlay, ListPlus, Minus, Route, Save, Settings2, ArrowDownWideNarrow, ArrowUpNarrowWide, BookmarkPlus, BookmarkX, EyeOff, Milestone, Package,
    RotateCcw, Tag as TagIcon, UserRound, Check, Copy, Download, EllipsisVertical, Eye, FileText, GitMerge, ListX, MessageSquare, Mic,
    CalendarDays, Maximize, Minimize, Pause, Play, Plus, Search, Send, SlidersHorizontal,
    SquareCheckBig, Star, Tags, Trash2, Users, X,
};
use std::collections::HashMap;
use std::sync::Arc;
use taskitty_model::{Board, Tag, Task};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};

use crate::app::{
    confirm, confirm_task_deletion, event_target_value, focus_list, now_ms, refresh_board,
    refresh_boards, set_busy_status, set_error_status, set_status, stop_propagation, AppModel,
    PointerDrag, RenameTarget,
};

mod context_menu;
mod voice;
mod drag;
mod scroll;
mod filter_panel;
mod header;
mod export;
mod list_view;
mod card;
pub use context_menu::*;
use voice::*;
pub use drag::*;
pub use scroll::*;
pub use filter_panel::*;
use header::*;
pub use export::*;
pub use list_view::*;
pub use card::*;

/// Main area to the right of the sidebar.
pub fn BoardArea(m: AppModel) -> impl IntoView {
    let board_open = Memo::new(move |_| m.board.with(|board| board.is_some()));
    // The header only shows board layout (name, lists, counts, tags), never card
    // rows. Keying it on this card-free copy keeps page loads, evictions and the
    // refetch after each search edit from rebuilding it — a rebuild would remount
    // the open filter panel and steal focus from its search field mid-typing.
    let header_board = Memo::new(move |_| {
        m.board.with(|board| {
            board.as_ref().map(|b| {
                let mut layout = b.clone();
                for list in &mut layout.lists {
                    list.tasks.clear();
                }
                layout
            })
        })
    });
    view! {
        <main class="board">
            // Header slot. The parity wrapper (div/section flip per `board_gen`) forces a fresh header DOM on
            // every data change — tachys keeps "static" children from stale snapshots when an opaque child is
            // rebuilt with the same erased type. Only the *header* lives here: it contains no scroller, so tearing
            // it down never interrupts an active drag/scroll gesture or steals the webview's focus target.
            {move || {
                let board = header_board.get();
                let generation = m.board_gen.get();
                // One frame after any render/rebuild: restore offsets (a list add/remove replaces column
                // scrollers) and re-run the parked-column visibility check. No-op while no board is open.
                if board.is_some() {
                    schedule_board_viewport_recompute(m);
                }
                match board {
                    None => Either::Left(view! {
                        <div class="empty empty-recovery">
                            <p>{move || {
                                let selected = m.selected.get();
                                if selected == 0 {
                                    "No board selected.".to_string()
                                } else if m.status.get().starts_with("failed to open board:") {
                                    m.status.get()
                                } else {
                                    format!("Board {selected} is loading.")
                                }
                            }}</p>
                            <button
                                class="btn primary"
                                class:hidden=move || m.selected.get() == 0
                                type="button"
                                on:click=move |_| {
                                    let m2 = m.clone();
                                    leptos::task::spawn_local(async move { refresh_board(m2).await });
                                }
                            >Retry loading</button>
                        </div>
                    }),
                    Some(board) if generation % 2 == 0 => Either::Right(Either::Left(view! {
                        <div class="board-snapshot">{board_header(m.clone(), board)}</div>
                    })),
                    Some(board) => Either::Right(Either::Right(view! {
                        <section class="board-snapshot">{board_header(m.clone(), board)}</section>
                    })),
                }
            }}
            // Column scroller slot. One stable `.lists` element per open board: re-renders diff it in place (same
            // concrete node type), so page appends, renames and evictions never replace this scroller — the webview
            // keeps its scroll/focus target through every load and an active scrollbar drag is not interrupted.
            // The slot tracks only whether a board is open: a page load must not re-run it, or the rebuild can
            // swap the column scrollers mid-gesture and drop the reader back to a restored position.
            {move || if board_open.get() {
                view! {
                    <div
                        class="lists"
                        on:contextmenu=move |ev| open_surface_context_menu(m, crate::app::SurfaceContextMenu::Board { x: ev.client_x() as f64, y: ev.client_y() as f64 }, &ev)
                        on:pointerdown=move |ev| begin_board_pan(m, &ev)
                        on:scroll=move |ev| {
                            if let Some(target) = ev.current_target() {
                                if let Some(viewport) = target.dyn_ref::<web_sys::HtmlElement>() {
                                    // Remember the offset per board; switching boards keeps this same element, so
                                    // `schedule_board_viewport_recompute` restores each board's own offset later.
                                    if let Some(board_id) = m.board.get_untracked().map(|b| b.id) {
                                        m.board_scroll_positions.update(|positions| { positions.insert(board_id, viewport.scroll_left()); });
                                    }
                                    schedule_visible_lists_update(m, viewport.clone());
                                }
                            }
                        }
                        on:dragover=move |ev| {
                            if has_task_or_list_drag(&ev, m) {
                                ev.prevent_default();
                                // Native drag events do not scroll an overflow container. Scroll the board
                                // viewport itself so moving across empty space reveals columns on either side.
                                if let Some(target) = ev.current_target() {
                                    if let Some(viewport) = target.dyn_ref::<web_sys::HtmlElement>() {
                                        let edge = 96.0;
                                        let step = 28;
                                        let rect = viewport.get_bounding_client_rect();
                                        let left = rect.left();
                                        let right = rect.right();
                                        if (ev.client_x() as f64) < left + edge {
                                            viewport.set_scroll_left((viewport.scroll_left() - step).max(0));
                                        } else if (ev.client_x() as f64) > right - edge {
                                            let max_left = (viewport.scroll_width() - viewport.client_width()).max(0);
                                            viewport.set_scroll_left((viewport.scroll_left() + step).min(max_left));
                                        }
                                    }
                                }
                            }
                        }
                        on:drop=move |ev| {
                            if let Some(src_id) = dragged_list_id(&ev, m) {
                                ev.prevent_default();
                                let m2 = m.clone();
                                leptos::task::spawn_local(async move { move_list_flow(m2, src_id, None).await });
                            }
                        }
                    >
                        {move || if m.board.get().is_some_and(|board| board.lists.is_empty()) {
                            EmptyBoardPreset(m, m.selected.get()).into_any()
                        } else { view! {}.into_any() }}
                        // One frame after any row-space change (page append, filter toggle, park/unpark): recompute
                        // mounted windows against the live scrollers and measure freshly mounted rows.
                        {move || { let _f = m.card_filter.get(); let _v = m.visible_lists.get(); let _s = m.column_space.get(); schedule_card_window_update(m); view! {} }}
                        <For each=move || column_list_keys(m.clone()) key=|id: &i64| *id children=move |lid: i64| ListView(m.clone(), lid) />
                        {move || if focused_list_id(m).is_none() { view! { <div class="list quick-new-list" aria-label="Add a new list">
                            {move || if m.quick_new_list_open.get() {
                                view! {
                                    {crate::reference_picker::reference_input(
                                        m,
                                        m.new_list_text.into(),
                                        Callback::new(move |v: String| m.new_list_text.set(v)),
                                        "quick-new-list-name".to_string(),
                                        "text quick-new-list-input",
                                        "New list name".to_string(),
                                        crate::reference_picker::PickerMode::EmojiOnly,
                                        crate::reference_picker::PickerHooks { on_keydown: Some(Callback::new(move |ev: web_sys::KeyboardEvent| {
                                        if ev.key() == "Escape" { m.quick_new_list_open.set(false); m.new_list_text.set(String::new()); }
                                        if ev.key() == "Enter" { let name = m.new_list_text.get_untracked().trim().to_string(); if !name.is_empty() { ev.prevent_default(); let m2 = m.clone(); m.quick_new_list_open.set(false); m.new_list_text.set(String::new()); let board_id = m.selected.get_untracked(); leptos::task::spawn_local(async move { add_list_flow(m2, board_id, name).await; }); } }
                                    })), ..Default::default() },
                                    )}
                                    <div class="quick-new-list-actions"><button class="btn primary" type="button" on:click=move |_| { let name = m.new_list_text.get_untracked().trim().to_string(); if name.is_empty() { return; } let m2 = m.clone(); m.quick_new_list_open.set(false); m.new_list_text.set(String::new()); let board_id = m.selected.get_untracked(); leptos::task::spawn_local(async move { add_list_flow(m2, board_id, name).await; }); }>
                                        "Create list"
                                    </button><button class="btn quiet" type="button" on:click=move |_| { m.quick_new_list_open.set(false); m.new_list_text.set(String::new()); }>
                                        "Cancel"
                                    </button></div>
                                }.into_any()
                            } else { view! { <button class="quick-new-list-button" type="button" on:click=move |_| { m.new_list_text.set("New List".into()); m.quick_new_list_open.set(true); if let Some(window) = web_sys::window() { let focus_window = window.clone(); let callback = Closure::once_into_js(move || { if let Some(document) = focus_window.document() { if let Ok(Some(input)) = document.query_selector(".quick-new-list-input") { if let Some(element) = input.dyn_ref::<web_sys::HtmlInputElement>() { let _ = element.focus(); let _ = element.select(); } } } }); let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0); } }><Plus size=18 />"New List"</button><p>"Create a list without leaving the board."</p> }.into_any() }}
                        </div> }.into_any() } else { view! {}.into_any() }}
                    </div>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
            {FocusedListFooter(m)}
            // Card multi-select action bar (card 123): floats above the lists while
            // select mode is active with at least one card selected.
            {move || if m.select_mode.get() && !m.selected_task_ids.get().is_empty() {
                let count = m.selected_task_ids.get().len();
                view! {
                    <div class="combine-bar">
                        <span class="combine-count">{format!("{count} selected")}</span>
                        <button type="button" on:click=move |_| { let m2 = m.clone(); leptos::task::spawn_local(async move { combine_tasks_flow(m2).await; }); }><GitMerge size={14} />{"Combine into one"}</button>
                        <button class="quiet" type="button" on:click=move |_| m.selected_task_ids.set(Vec::new())>{"Clear"}</button>
                    </div>
                }.into_any()
            } else { view! {}.into_any() }}
        </main>
    }
}

// ---------------------------------------------------------------------------
// Unit tests (pure logic; run natively via `cargo test --workspace`)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use taskitty_model::List;

    fn base_task() -> Task {
        let mut t = Task::default();
        t.id = 1;
        t.name = "card".into();
        t
    }

    #[test]
    fn learned_estimate_needs_three_cards_and_averages_them() {
        assert_eq!(learned_card_estimate(&[]), None);
        assert_eq!(learned_card_estimate(&[200.0, 300.0]), None);
        assert_eq!(learned_card_estimate(&[200.0, 300.0, 340.0]), Some(280.0));
    }

    #[test]
    fn skeleton_fills_exactly_one_slot_in_single_column_lists() {
        // A 280px slot = 272px placeholder + the 8px column gap.
        assert_eq!(skeleton_slot_style(280.0, 1), "height:272.0px;min-height:272.0px;");
        assert_eq!(skeleton_slot_style(20.0, 1), "height:48.0px;min-height:48.0px;");
        assert_eq!(skeleton_slot_style(280.0, 3), "", "focused grids keep the stylesheet size");
    }

    #[test]
    fn filter_tab_badges_count_each_section() {
        let mut f = CardFilter::default();
        for section in ["search", "dates", "people", "organize"] {
            assert_eq!(section_filter_count(&f, section), 0);
        }
        f.search_query = "  ".into();
        assert_eq!(section_filter_count(&f, "search"), 0, "blank search is not a filter");
        f.search_query = "bug".into();
        f.due = DueMode::Overdue;
        f.set_group_field(GroupField::Added);
        f.members = vec![1, 2];
        f.tags = vec![3];
        f.versions = vec!["1.0".into()];
        f.hide_hidden = true;
        assert_eq!(section_filter_count(&f, "search"), 1);
        assert_eq!(section_filter_count(&f, "dates"), 2);
        assert_eq!(section_filter_count(&f, "people"), 2);
        assert_eq!(section_filter_count(&f, "organize"), 3);
    }

    #[test]
    fn held_thumb_recomputes_scroll_target_when_content_height_changes() {
        // Same pointer/grab position stays at 50% of the track. If lazy content
        // doubles the available scroll range, the logical scrollTop doubles
        // instead of leaving the thumb to drift upward away from the pointer.
        let first = scroll_target_for_pointer(260.0, 10.0, 10.0, 500, 20, 10_000);
        let after_page_swap = scroll_target_for_pointer(260.0, 10.0, 10.0, 500, 20, 20_000);
        assert_eq!(first, 5_000);
        assert_eq!(after_page_swap, 10_000);
    }

    #[test]
    fn a_press_near_the_thumb_grabs_it_without_moving_the_list() {
        // Thumb spans 400..=428: a press on it or just beside it keeps its offset.
        assert_eq!(near_thumb_grab_offset(410.0, 400.0, 28.0), Some(10));
        assert_eq!(near_thumb_grab_offset(397.0, 400.0, 28.0), Some(-3));
        assert_eq!(near_thumb_grab_offset(431.0, 400.0, 28.0), Some(31));
        // The kept offset leaves the thumb in place for a press outside it.
        let held = scroll_target_for_pointer(597.0, 200.0, -3.0, 600, 28, 10_000);
        let top = (400.0 / 572.0 * 10_000.0_f64).round() as i32;
        assert!((held - top).abs() <= 1, "{held} != {top}");
        // Farther along the track it stays a normal track click.
        assert_eq!(near_thumb_grab_offset(380.0, 400.0, 28.0), None);
        assert_eq!(near_thumb_grab_offset(450.0, 400.0, 28.0), None);
    }

    #[test]
    fn logical_scroll_maps_card_index_onto_real_heights() {
        let slot = 100.0;
        let heights = [80.0, 300.0, 120.0];
        assert_eq!(logical_to_actual_scroll(0.0, &heights, slot), 0.0);
        assert_eq!(logical_to_actual_scroll(50.0, &heights, slot), 40.0, "half of card 0");
        assert_eq!(logical_to_actual_scroll(150.0, &heights, slot), 80.0 + 150.0, "half of card 1");
        assert_eq!(logical_to_actual_scroll(310.0, &heights, slot), 500.0 + 10.0, "past the end continues 1:1");
    }

    #[test]
    fn logical_scroll_round_trips_through_real_heights() {
        let heights = [92.0, 168.0, 126.0, 300.0];
        for logical in [0.0, 47.0, 170.0, 333.3, 410.0] {
            let actual = logical_to_actual_scroll(logical, &heights, 100.0);
            let restored = actual_to_logical_scroll(actual, &heights, 100.0);
            assert!((restored - logical).abs() < 0.01, "{logical} -> {actual} -> {restored}");
        }
    }

    #[test]
    fn tail_previews_never_overshoot_the_tail_at_its_end() {
        // A tail that is not a whole number of slots, viewed at its very end.
        let (slot, tail_start, tail) = (286.0, 9000.0, 41.0 * 270.0);
        let view_h = 469.0;
        let (leading, rows, trailing) = tail_preview_window(tail_start, tail, tail_start + tail - view_h, view_h, slot);
        assert!(rows >= 1);
        assert!((leading + rows as f32 * slot + trailing - tail).abs() < 0.01, "{leading} + {rows}×{slot} + {trailing} != {tail}");
        // Tail shorter than one slot: no preview can fit.
        let (l2, r2, t2) = tail_preview_window(0.0, 200.0, 0.0, view_h, slot);
        assert_eq!((r2, l2 + t2), (0, 200.0));
    }

    #[test]
    fn progress_ends_map_exactly_to_top_and_bottom() {
        // Last cards taller than the slot: the old `total × slot − viewport`
        // maximum put the real bottom past 100% (the jumping-last-cards bug).
        let heights = [100.0, 100.0, 300.0, 300.0];
        let slot = 100.0;
        let viewport = 250.0;
        let actual_max = heights.iter().sum::<f32>() + 8.0 - viewport;
        let logical_max = logical_scroll_max(actual_max, &heights, slot);
        assert!((logical_to_actual_scroll(logical_max, &heights, slot) - actual_max).abs() < 0.01);
        assert_eq!(logical_to_actual_scroll(0.0, &heights, slot), 0.0);
        let mid = actual_max * 0.4;
        let progress = actual_to_logical_scroll(mid, &heights, slot) / logical_max;
        assert!((logical_to_actual_scroll(progress * logical_max, &heights, slot) - mid).abs() < 0.01);
    }

    #[test]
    fn unloaded_cards_use_their_cached_height_once_seen() {
        let cache: HashMap<usize, f32> = [(3, 310.0)].into_iter().collect();
        assert_eq!(cached_or_est(Some(&cache), 3, 134.0), 310.0);
        assert_eq!(cached_or_est(Some(&cache), 4, 134.0), 134.0);
        assert_eq!(cached_or_est(None, 3, 134.0), 134.0);
    }

    #[test]
    fn list_keyboard_navigation_uses_viewport_sized_pages_and_bounds() {
        assert_eq!(
            keyboard_scroll_target("PageDown", 100, 500, 2_000),
            Some(550)
        );
        assert_eq!(keyboard_scroll_target("PageUp", 100, 500, 2_000), Some(0));
        assert_eq!(keyboard_scroll_target("Home", 900, 500, 2_000), Some(0));
        assert_eq!(keyboard_scroll_target("End", 100, 500, 2_000), Some(2_000));
        assert_eq!(keyboard_scroll_target("ArrowDown", 100, 500, 2_000), None);
    }

    #[test]
    fn next_page_prefetches_before_the_resident_end_leaves_view() {
        let viewport = 500.0;
        let resident_end = 4_288.0; // 32 estimated rows.
                                    // The old one-viewport trigger would still be false at this point.
        assert!(should_prefetch_next_page(3_100.0, viewport, resident_end));
        assert!(!should_prefetch_next_page(2_900.0, viewport, resident_end));
    }

    #[test]
    fn unloaded_tail_preview_covers_viewport_without_materializing_the_tail() {
        let tail_start = 32.0 * CARD_EST_HEIGHT;
        let tail_height = 3_000.0 * CARD_EST_HEIGHT;
        let (leading, previews, trailing) = tail_preview_window(
            tail_start,
            tail_height,
            tail_start + 500.0 * CARD_EST_HEIGHT,
            500.0,
            CARD_EST_HEIGHT, // single-column slot height
        );
        // The preview begins one overscan band above the viewport, not exactly
        // at its top, so fast continued scrolling remains covered too.
        assert!(leading >= 497.0 * CARD_EST_HEIGHT);
        assert!((1..=CARD_TAIL_PREVIEW_MAX_ROWS).contains(&previews));
        assert!(trailing > 0.0);
        assert!((leading + previews as f32 * CARD_EST_HEIGHT + trailing - tail_height).abs() < 0.1);
    }

    #[test]
    fn unloaded_tail_preview_uses_grid_slot_height_in_focused_mode() {
        // Focused lists reserve CARD_EST_HEIGHT/K of scroll space per task; the preview window
        // must keep its sum-to-tail invariant with that smaller slot height.
        let cols = 3.0;
        let slot_h = CARD_EST_HEIGHT / cols;
        let tail_start = 100.0 * slot_h;
        let tail_height = 2_000.0 * slot_h;
        let (leading, previews, trailing) = tail_preview_window(
            tail_start,
            tail_height,
            tail_start + 400.0 * slot_h,
            500.0,
            slot_h,
        );
        assert!((1..=CARD_TAIL_PREVIEW_MAX_ROWS).contains(&previews));
        assert!((leading + previews as f32 * slot_h + trailing - tail_height).abs() < 0.1);
    }

    #[test]
    fn parked_list_note_never_claims_hidden_or_empty_cards_will_load() {
        assert!(should_show_parked_cards_note(true, 1, false));
        assert!(!should_show_parked_cards_note(false, 1, false));
        assert!(!should_show_parked_cards_note(true, 0, false));
        assert!(!should_show_parked_cards_note(true, 4, true));
    }

    #[test]
    fn tag_display_color_prefers_stored_hex_and_falls_back_to_palette() {
        let mut tag = Tag::default();
        tag.id = 7;
        tag.name = "bug".into();
        // No stored color → palette slot for id 7 (7 % 6 == 1).
        assert_eq!(tag_display_color(&tag), "#9b4dca");
        tag.color = Some("not-a-hex".into());
        assert_eq!(tag_display_color(&tag), "#9b4dca"); // invalid hex falls back too
        tag.color = Some("#123456".into());
        assert_eq!(tag_display_color(&tag), "#123456");
    }

    #[test]
    fn first_tag_color_uses_the_first_assigned_tag_only() {
        let mut t = base_task();
        assert_eq!(first_tag_color(&t), None); // no tags → no strip color
        let mut a = Tag::default();
        a.id = 1;
        a.name = "alpha".into();
        a.color = Some("#112233".into());
        t.tags.push(a);
        assert_eq!(first_tag_color(&t), Some("#112233".to_string()));
        let mut b = Tag::default();
        b.id = 2; // no color → palette slot (2 % 6 == 2)
        b.name = "beta".into();
        t.tags.push(b);
        assert_eq!(first_tag_color(&t), Some("#112233".to_string())); // still the first tag
    }

    // CardFilter matching tests live with the shared implementation in
    // `taskitty-model` (model/src/filter.rs) — one source of truth for GUI,
    // IPC export, API and CLI.

    #[test]
    fn board_exports_include_cards_and_escape_html() {
        let mut board = Board::default();
        board.name = "<Release & plan>".into();
        board.description = Some("Board description".into());
        let mut list = List::default();
        list.name = "Ready".into();
        let mut task = base_task();
        task.name = "<Ship>".into();
        task.done = true;
        task.description = Some("Use A & B".into());
        list.tasks.push(task);
        board.lists.push(list);

        let text = board_text(&board);
        assert!(text.contains("# <Release & plan>"));
        assert!(text.contains("## Ready"));
        assert!(text.contains("- [x] <Ship>"));

        let html = board_html(&board);
        assert!(html.contains("&lt;Release &amp; plan&gt;"));
        assert!(html.contains("&lt;Ship&gt;"));
        assert!(html.contains("class=\"done\""));
        assert!(html.contains("Use A &amp; B"));
    }

    #[test]
    fn window_covers_viewport_with_overscan() {
        let heights = vec![64.0f32; 100]; // visible resident row heights (filtered rows are excluded upstream).
                                          // Viewport rows ~10..15 (top 640, height 320); with the 360px overscan the band is 280..=1320.
        let r = compute_card_window(&heights, 640.0, 320.0, None);
        assert_eq!(r.start, 4); // first row ending after offset 280 (row 4 ends at 320).
        assert_eq!(r.end, 21); // last row starting before offset 1320 is row 20 (at 1280).
    }

    #[test]
    fn window_is_empty_when_no_visible_rows() {
        // Every resident row filtered out → no visible rows at all → nothing to mount or spacer.
        assert_eq!(
            compute_card_window(&[], 0.0, 400.0, None),
            std::ops::Range { start: 0, end: 0 }
        );
    }

    #[test]
    fn window_offsets_follow_visible_rows_only() {
        // A filtered-out row occupies no space: its neighbours' offsets shift up by one full row height, so the band must track visible rows only.
        let heights = vec![64.0f32; 7]; // eight resident rows with #1 hidden upstream → seven visible.
                                        // Band 0..=488 covers all seven visible rows (the last starts at offset 384).
        assert_eq!(
            compute_card_window(&heights, 0.0, 128.0, None),
            std::ops::Range { start: 0, end: 7 }
        );
    }

    #[test]
    fn window_clamps_at_content_end() {
        let heights = vec![64.0f32; 5]; // content ends at offset 320.
                                        // Scrolled to the very bottom (viewport top past most of the content): never runs past the end.
        assert_eq!(
            compute_card_window(&heights, 120.0, 200.0, None).end,
            heights.len()
        );
    }

    #[test]
    fn grid_column_count_counts_rendered_tracks() {
        // Computed `grid-template-columns` lists one entry per rendered track.
        assert_eq!(grid_column_count("320px 320px 320px"), 3);
        assert_eq!(grid_column_count("1fr 1fr"), 2);
    }

    #[test]
    fn grid_column_count_falls_back_to_single_column() {
        // Non-grid containers report "none" (or an empty string) → one column.
        assert_eq!(grid_column_count("none"), 1);
        assert_eq!(grid_column_count(""), 1);
        assert_eq!(grid_column_count("   "), 1);
    }

    #[test]
    fn default_list_template_contains_under_review_and_state_lanes() {
        // Card 157: the shared template is the single source of truth for the
        // empty-board preset and must keep Under Review plus every state lane.
        let names = default_list_template().expect("template JSON must parse");
        assert_eq!(
            names,
            vec![
                "Done",
                "Under Review",
                "Doing",
                "High Priority",
                "Normal Priority",
                "Low Priority",
                "Ideas + Nice to have",
                "On Hold",
                "Cancelled"
            ]
        );
    }

    #[test]
    fn preset_workflow_targets_bind_by_name_not_position() {
        // Template order with sequential ids. The old positional code bound
        // doing→ids[1] (Under Review) and on_hold→ids[6] (Ideas + Nice to have).
        let names = default_list_template().expect("template JSON must parse");
        let created: Vec<(String, i64)> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i as i64 + 1))
            .collect();
        assert_eq!(preset_workflow_targets(&created), Some((1, 3, 8))); // Done, Doing, On Hold
    }

    #[test]
    fn preset_workflow_targets_is_none_when_a_state_lane_is_missing() {
        let created = vec![("Done".to_string(), 1), ("Under Review".to_string(), 2)];
        assert_eq!(preset_workflow_targets(&created), None);
    }

    #[test]
    fn group_head_labels_marks_only_the_first_card_of_each_bucket() {
        let mut older = Task::default();
        older.id = 1;
        older.added_datetime = "2026-09-28T10:00:00Z".into();
        let mut same_month = Task::default();
        same_month.id = 2;
        same_month.added_datetime = "2026-09-30T23:00:00Z".into();
        let mut next_month = Task::default();
        next_month.id = 3;
        next_month.added_datetime = "2026-10-02T08:00:00Z".into();
        let mut undated = Task::default();
        undated.id = 4;

        let grouped = CardFilter {
            group_field: GroupField::Added,
            group_period: GroupPeriod::Month,
            group_descending: true,
            ..CardFilter::default()
        };
        let rows: Vec<(i64, i64, u32, std::sync::Arc<Task>)> = vec![
            (older.id, 0, 0, std::sync::Arc::new(older.clone())),
            (same_month.id, 1, 0, std::sync::Arc::new(same_month.clone())),
            (next_month.id, 2, 0, std::sync::Arc::new(next_month.clone())),
            (undated.id, 3, 0, std::sync::Arc::new(undated.clone())),
        ];
        let heads = group_head_labels(grouped, &rows, "2026-10-07T00:00:00Z");
        assert_eq!(heads.get(&older.id).map(|label| label.clone()).unwrap_or_default(), "2026-09");
        assert!(!heads.contains_key(&same_month.id));
        assert_eq!(heads.get(&next_month.id).map(|label| label.clone()).unwrap_or_default(), "2026-10");
        assert_eq!(heads.get(&undated.id).map(|label| label.clone()).unwrap_or_default(), "No date");
    }

    #[test]
    fn group_head_labels_stays_empty_while_grouping_is_off() {
        let rows: Vec<(i64, i64, u32, std::sync::Arc<Task>)> = vec![(7, 0, 0, std::sync::Arc::new(Task::default()))];
        assert!(
            group_head_labels(CardFilter::default(), &rows, "2026-10-07T00:00:00Z").is_empty(),
            "manual order prints no bucket headers"
        );
    }
}
