//! Column scrolling and card virtualisation: visible lists, card windows,
//! measured heights, scroll restore/anchoring, custom scrollbar and skeletons.

use super::*;

/// The live `.lists` scroller of the open board, if one is rendered right now.
pub(crate) fn current_lists_viewport() -> Option<web_sys::HtmlElement> {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(".lists").ok().flatten())
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
}

/// Centers the given list column in the board's horizontal viewport (the
/// "Go there…" action of a card-move notification). Returns false when the
/// scroller or the list shell is not mounted yet — callers retry on a timer.
pub fn center_on_list(list_id: i64) -> bool {
    let Some(viewport) = current_lists_viewport() else {
        return false;
    };
    let selector = format!(".list[data-list-id=\"{list_id}\"]");
    let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(&selector).ok().flatten())
    else {
        return false;
    };
    // The list's position in the scroller's content coordinates, minus a shift
    // that centers it. Browsers clamp `scrollLeft` to the max scrollable value.
    let el_rect = el.get_bounding_client_rect();
    let vp_rect = viewport.get_bounding_client_rect();
    let current_left = viewport.scroll_left() as f64;
    let list_content_left = current_left + (el_rect.left() - vp_rect.left());
    // Centering means scrollLeft = content_left - (scroller_w/2 - col_w/2): the
    // column's left edge must sit half a scroller-width minus half its own width
    // to the LEFT of where it currently sits in content coordinates.
    let center_shift = (((viewport.client_width() / 2) as f64) - el_rect.width() / 2.0).max(0.0);
    viewport.set_scroll_left((list_content_left - center_shift).max(0.0) as i32);
    true
}

/// Extracts all image files from a paste event's clipboard data, in clipboard
/// order (card 89: pasting an image into the editor or a quick-add input; card
/// 122: a multi-image paste returns every file instead of just the first).
pub fn pasted_image_files(ev: &web_sys::ClipboardEvent) -> Vec<web_sys::File> {
    let Some(files) = ev.clipboard_data().and_then(|dt| dt.files()) else {
        return Vec::new();
    };
    (0..files.length())
        .filter_map(|i| files.item(i))
        .filter(|file| file.type_().starts_with("image/"))
        .collect()
}

/// Recompute columns intersecting the board scroller plus one-column-like
/// overscan on each side. This is intentionally scroll-event based instead of
/// one observer per card: it keeps only a tiny amount of wasm/DOM state while
/// also letting the app release the actual cached task rows.
pub(super) fn update_visible_lists(m: AppModel, viewport: &web_sys::HtmlElement) {
    // A lazy-load rebuild can replace the scroller between when this settle was
    // scheduled and now. Detached geometry reads as all zeros and would mark
    // every column visible (loading the whole board), so re-resolve against the
    // live document before measuring anything.
    let live = if viewport.is_connected() {
        Some(viewport.clone())
    } else {
        current_lists_viewport()
    };
    let Some(viewport) = live else { return };
    let viewport_rect = viewport.get_bounding_client_rect();
    let left = viewport_rect.left() - 260.0;
    let right = viewport_rect.right() + 260.0;
    let mut ids = Vec::new();
    if let Ok(nodes) = viewport.query_selector_all(".list") {
        for index in 0..nodes.length() {
            let Some(node) = nodes.item(index) else {
                continue;
            };
            let Ok(element) = node.dyn_into::<web_sys::Element>() else {
                continue;
            };
            let rect = element.get_bounding_client_rect();
            if rect.right() >= left && rect.left() <= right {
                if let Some(id) = element
                    .get_attribute("data-list-id")
                    .and_then(|id| id.parse().ok())
                {
                    ids.push(id);
                }
            }
        }
    }
    // A transient DOM rebuild can briefly leave the scroller without children.
    // Keep the current cache in that frame instead of falsely treating every
    // column as off-screen.
    if ids.is_empty() {
        return;
    }
    crate::app::set_visible_lists(m, ids);
}

/// Debounce the expensive lazy-column transition until horizontal scrolling
/// settles. `set_visible_lists` can evict task vectors, rebuild the board DOM,
/// and start page requests; doing that synchronously inside `scroll` made wide
/// boards hitch once per crossed column.
pub(super) fn schedule_visible_lists_update(m: AppModel, viewport: web_sys::HtmlElement) {
    m.visible_lists_scroll_gen
        .update(|generation| *generation = generation.wrapping_add(1));
    if m.visible_lists_timer_pending.get_untracked() {
        return;
    }
    m.visible_lists_timer_pending.set(true);
    schedule_visible_lists_settle(m, viewport, m.visible_lists_scroll_gen.get_untracked());
}

pub(super) fn schedule_visible_lists_settle(m: AppModel, viewport: web_sys::HtmlElement, generation: u32) {
    let Some(window) = web_sys::window() else {
        m.visible_lists_timer_pending.set(false);
        update_visible_lists(m, &viewport);
        return;
    };
    let callback_viewport = viewport.clone();
    let callback = Closure::once_into_js(move || {
        let current_generation = m.visible_lists_scroll_gen.get_untracked();
        if current_generation == generation {
            m.visible_lists_timer_pending.set(false);
            update_visible_lists(m, &callback_viewport);
        } else {
            schedule_visible_lists_settle(m, callback_viewport, current_generation);
        }
    });
    if window
        .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 110)
        .is_err()
    {
        m.visible_lists_timer_pending.set(false);
        update_visible_lists(m, &viewport);
    }
}

/// Re-runs the parked-column visibility check after something other than
/// horizontal scrolling changed what is on screen: a window resize / maximize /
/// snap / restore, or any lazy-load rebuild of `.lists`.
///
/// Runs one frame later against the live scroller (an element handle captured
/// during a Leptos re-render may be replaced before it could be measured) and
/// restores the board's last horizontal offset, which the parity wrapper drops
/// every time it swaps in a fresh `.lists`. The existing settle debounce keeps
/// rapid triggers from rebuilding mid-motion.
pub fn schedule_board_viewport_recompute(m: AppModel) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        let Some(viewport) = current_lists_viewport() else {
            return;
        };
        if let Some(board_id) = m.board.get_untracked().map(|b| b.id) {
            if let Some(saved) = m
                .board_scroll_positions
                .get_untracked()
                .get(&board_id)
                .copied()
            {
                let max_left = viewport
                    .scroll_width()
                    .saturating_sub(viewport.client_width());
                let target = saved.clamp(0, max_left);
                if viewport.scroll_left() != target {
                    viewport.set_scroll_left(target);
                }
            }
        }
        // Each column's scroller was replaced too: restore its vertical offset (clamped to the
        // new content), then let the windowed-card pass recompute mounted ranges against it.
        for (list_id, top) in m.list_scroll_positions.get_untracked().iter() {
            if let Some(scroller) = current_cards_scroller(*list_id).filter(|s| s.is_connected()) {
                let max_top = scroller
                    .scroll_height()
                    .saturating_sub(scroller.client_height());
                let target = if list_pinned(&m, *list_id) { max_top } else { (*top as i32).clamp(0, max_top) };
                if scroller.scroll_top() != target {
                    scroller.set_scroll_top(target);
                }
            }
        }
        schedule_visible_lists_update(m, viewport.clone());
        schedule_card_window_update(m);
    });
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

/// Runs `f` once the pending reactive renders have reached the DOM but before
/// the browser paints. Render effects run as microtasks, so a position fixed
/// here is never shown: restoring on the next frame painted one frame of the
/// new heights at the old offset, which reads as the list jumping.
pub(super) fn after_render(f: impl FnOnce() + 'static) {
    const RENDER_SETTLE_TICKS: usize = 4;
    leptos::task::spawn_local(async move {
        for _ in 0..RENDER_SETTLE_TICKS {
            let _ = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&JsValue::NULL)).await;
        }
        f();
    });
}

/// Restores one stable list scroller after its resident data window changes.
/// The element itself is keyed and remains mounted; setting only `scrollTop`
/// preserves the user's logical position without moving DOM focus or fighting
/// an active pointer event with a full-board restore.
pub fn schedule_list_scroll_restore(m: AppModel, list_id: i64) {
    // Capture now, before reactive row replacement can produce a geometry-
    // generated scroll event and mutate the remembered position.
    let saved = m
        .list_scroll_positions
        .get_untracked()
        .get(&list_id)
        .copied();
    after_render(move || {
        let Some(scroller) =
            current_cards_scroller(list_id).filter(|element| element.is_connected())
        else {
            return;
        };
        if let Some((drag_list, _pointer_id, pointer_y, grab_offset)) = m
            .list_scroll_drag
            .get_untracked()
            .filter(|(drag_list, _, _, _)| *drag_list == list_id)
        {
            set_list_scroll_from_pointer(m, drag_list, pointer_y, grab_offset, false);
        } else if let Some(progress) = m
            .list_scroll_progress
            .get_untracked()
            .get(&list_id)
            .copied()
        {
            set_list_scroll_from_progress(m, list_id, progress, false);
        } else if let Some(saved) = saved {
            let max_top = scroller
                .scroll_height()
                .saturating_sub(scroller.client_height());
            let target = if list_pinned(&m, list_id) { max_top } else { (saved as i32).clamp(0, max_top) };
            if scroller.scroll_top() != target {
                scroller.set_scroll_top(target);
            }
        }
        schedule_card_window_update(m);
    });
}

// ---------------------------------------------------------------------------
// Windowed card rendering (per-column virtual scroll)
//
// A column's *data* stays resident in RAM once paged in; its *DOM* does not. Each visible
// `.cards` scroller mounts only the rows near its viewport and replaces everything else with
// spacer divs sized from measured (or estimated) card heights, so the scrollbar always spans
// what the full list would occupy — including unloaded regions, whose space is kept by
// an estimate. A deep scrollbar jump replaces the bounded resident page directly instead of
// walking every preceding page; nearby scrolling appends one adjacent page.
// Rows far from every viewport are still released from RAM by the existing list-level eviction.
// ---------------------------------------------------------------------------

/// Fallback outer card height in px (including the column gap) until a row is measured.
/// Default card footprint before measurement: the standard compact task card
/// is ~126px tall plus the column's 8px gap. The old 64px estimate was roughly
/// half the real geometry and displaced deep pages by hundreds of pixels.
pub(super) const CARD_EST_HEIGHT: f32 = 134.0;
/// Vertical overscan around the `.cards` viewport when deciding which rows to mount (px).
pub(super) const CARD_WINDOW_OVERSCAN: f32 = 360.0;
/// Start fetching the next database page while this much content still remains
/// below the viewport. This deliberately exceeds one screen so a normal wheel
/// or thumb drag never has to wait for the final rendered card to disappear.
pub(super) const CARD_PREFETCH_AHEAD: f32 = CARD_WINDOW_OVERSCAN * 2.0;
/// The unloaded tail stays virtual, but this many card-shaped previews may be
/// mounted around the live viewport. Keeping this bounded is important for
/// very large lists: the visual affordance must not recreate the memory issue
/// virtualization solved.
pub(super) const CARD_TAIL_PREVIEW_MAX_ROWS: usize = 12;
/// `.cards { gap }` in px — folded into measured outer heights so spacer sums stay exact.
pub(super) const CARD_GAP_PX: f32 = 8.0;

/// Pure window math: the half-open index range over *visible* resident rows whose estimated offset
/// band intersects `[scroll_top - overscan, scroll_top + view_h + overscan]`. Rows hidden by the
/// active filter occupy no space at all and are excluded upstream (`heights` holds visible rows
/// only); unmounted rows become spacers. Empty when nothing intersects. Shared with the report
/// roadmap lanes (see `crate::report::RoadmapView`).
pub(crate) fn compute_card_window(
    heights: &[f32],
    scroll_top: f32,
    view_h: f32,
    overscan_px: Option<f32>, // if None, use CARD_WINDOW_OVERSCAN (360px); for focused mode pass `Some(view_h * 0.5)` to fill the viewport more
) -> std::ops::Range<usize> {
    let overscan = overscan_px.unwrap_or(CARD_WINDOW_OVERSCAN);
    let top = (scroll_top - overscan).max(0.0);
    let bottom = scroll_top + view_h + overscan;
    let mut offset = 0.0f32;
    let mut start: Option<usize> = None;
    let mut end = 0usize;
    for (i, h) in heights.iter().enumerate() {
        let row_end = offset + *h;
        if start.is_none() && row_end > top {
            start = Some(i);
        }
        if offset < bottom {
            end = i + 1;
        }
        offset = row_end;
    }
    start.unwrap_or(0)..end
}

/// Number of grid tracks in a computed `grid-template-columns` value. Non-grid containers report
/// `"none"` (or an empty string) — both fall back to one column.
pub(super) fn grid_column_count(template: &str) -> usize {
    template
        .split_whitespace()
        .filter(|token| !token.is_empty() && *token != "none")
        .count()
        .max(1)
}

/// This web-sys version does not bind `CSSStyleMap`/`Element::computed_style_map()`, so reach the
/// browser global directly to read computed styles. (On non-wasm targets wasm-bindgen generates a
/// stub; host unit tests never call this.)
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = getComputedStyle)]
    fn get_computed_style(el: web_sys::Element) -> wasm_bindgen::JsValue;
}

/// How many columns the `.cards` scroller of list `list_id` renders right now. Focused lists lay
/// tasks out as a responsive grid (main.css: `repeat(auto-fit, minmax(min(280px, 100%), 1fr))`,
/// collapsing to one column at ≤720px), so each task only advances the scroll by its card height
/// divided by the column count; multi-column mode keeps one task per row. Reading the computed
/// style keeps this exact for every breakpoint without duplicating CSS constants.
pub(super) fn focused_grid_columns(m: &AppModel, list_id: i64) -> usize {
    if m.focused_list.get_untracked() != Some(list_id) {
        return 1;
    }
    let Some(scroller) = current_cards_scroller(list_id).filter(|s| s.is_connected()) else {
        return 1;
    };
    // Safe: `getComputedStyle` is a standard browser global called with a live element.
    let style = unsafe { get_computed_style(scroller.clone().into()) };
    let Ok(value) = js_sys::Reflect::get(&style, &"gridTemplateColumns".into()) else {
        return 1;
    };
    grid_column_count(&value.as_string().unwrap_or_default())
}

/// Per-task vertical space (px) for list `list_id` in the current layout: the estimate divided by
/// the focused grid's column count. This is what one task actually consumes of scroll height, and
/// it drives windowing/spacer math so virtualization stays aligned with the rendered grid.
pub(super) fn card_est_height(m: &AppModel, list_id: i64) -> f32 {
    list_card_est(m, list_id) / focused_grid_columns(m, list_id) as f32
}

/// Footprint (px, one column) reserved for an unmeasured or unloaded card of
/// `list_id`: the list's learned average once a few cards are measured, else
/// [`CARD_EST_HEIGHT`]. Untracked — for scroll/window passes.
pub(super) fn list_card_est(m: &AppModel, list_id: i64) -> f32 {
    m.card_est.with_untracked(|est| est.get(&list_id).copied()).unwrap_or(CARD_EST_HEIGHT)
}

/// Tracked variant for the reactive spacer views, so they resize when the
/// learned estimate settles.
pub(super) fn list_card_est_tracked(m: &AppModel, list_id: i64) -> f32 {
    m.card_est.with(|est| est.get(&list_id).copied()).unwrap_or(CARD_EST_HEIGHT)
}

/// Minimum relative change before a list's learned estimate is replaced, so it
/// settles after the first measured screen instead of twitching every frame.
pub(super) const CARD_EST_UPDATE_RATIO: f32 = 0.08;

/// Average of the measured heights, once at least three cards are measured.
pub(super) fn learned_card_estimate(measured: &[f32]) -> Option<f32> {
    (measured.len() >= 3).then(|| measured.iter().sum::<f32>() / measured.len() as f32)
}

/// The live `.cards` scroller of list `list_id`, if one is rendered right now (re-resolved
/// against the document — a lazy-load rebuild can replace it between scheduling and run).
pub fn current_cards_scroller(list_id: i64) -> Option<web_sys::HtmlElement> {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| {
            d.query_selector(&format!(".list[data-list-id=\"{list_id}\"] > .cards"))
                .ok()
        })
        .flatten()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
}

/// Whether the next adjacent page should already be requested. A generous
/// look-ahead keeps cards continuous during normal scrolling without changing
/// the bounded resident-page policy.
pub(super) fn should_prefetch_next_page(scroll_top: f32, view_h: f32, resident_end: f32) -> bool {
    scroll_top + view_h + CARD_PREFETCH_AHEAD >= resident_end
}

/// Upward twin of [`should_prefetch_next_page`].
pub(super) fn should_prefetch_prev_page(scroll_top: f32, resident_start: f32) -> bool {
    scroll_top - CARD_PREFETCH_AHEAD <= resident_start
}

/// Bounded card-preview window inside an unloaded tail. The returned values
/// are `(leading spacer, preview row count, trailing spacer)` and always sum
/// to `tail_height`, preserving the scroll geometry while making the currently
/// visible unknown rows look like cards instead of blank space. `slot_h` is the
/// actual px one task reserves in the current layout (grid-aware: focused lists
/// divide by their column count).
pub(super) fn tail_preview_window(
    tail_start: f32,
    tail_height: f32,
    scroll_top: f32,
    view_h: f32,
    slot_h: f32,
) -> (f32, usize, f32) {
    if tail_height <= 1.5 || slot_h <= 0.5 {
        return (0.0, 0, 0.0);
    }
    let tail_end = tail_start + tail_height;
    let preview_start = (scroll_top - CARD_WINDOW_OVERSCAN).clamp(tail_start, tail_end);
    let first_slot = ((preview_start - tail_start) / slot_h).floor().max(0.0) as usize;
    let available = (tail_height / slot_h).ceil().max(0.0) as usize;
    let remaining_slots = available.saturating_sub(first_slot);
    let coverage =
        (scroll_top + view_h + CARD_WINDOW_OVERSCAN - (tail_start + first_slot as f32 * slot_h))
            .max(slot_h);
    let preview_rows = (coverage / slot_h).ceil() as usize;
    let preview_rows = preview_rows
        .clamp(1, CARD_TAIL_PREVIEW_MAX_ROWS)
        .min(remaining_slots);
    // `available` rounds up, so near the end of the tail the slots can reach
    // past `tail_height` (by up to one slot). Never overshoot: shrink the
    // leading spacer first, then drop previews, so the three parts always sum
    // to exactly `tail_height` — an overshoot made the whole column shrink
    // (and the last cards jump) when the real page replaced the previews.
    let preview_rows = preview_rows.min((tail_height / slot_h).floor() as usize);
    let rows_h = preview_rows as f32 * slot_h;
    let leading = (first_slot as f32 * slot_h).min((tail_height - rows_h).max(0.0));
    (leading, preview_rows, (tail_height - leading - rows_h).max(0.0))
}

pub(super) fn current_cards_scrollbar(list_id: i64) -> Option<web_sys::HtmlElement> {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| {
            d.query_selector(&format!(
                ".list[data-list-id=\"{list_id}\"] > .cards-scrollbar"
            ))
            .ok()
        })
        .flatten()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
}

pub(super) fn scroll_progress_for_pointer(
    pointer_y: f64,
    track_top: f64,
    grab_offset: f64,
    track_height: i32,
    thumb_height: i32,
) -> f32 {
    let travel = (track_height - thumb_height).max(1);
    let thumb_top = (pointer_y - track_top - grab_offset).clamp(0.0, travel as f64);
    (thumb_top / travel as f64) as f32
}

#[cfg(test)]
pub(super) fn scroll_target_for_pointer(
    pointer_y: f64,
    track_top: f64,
    grab_offset: f64,
    track_height: i32,
    thumb_height: i32,
    max_scroll: i32,
) -> i32 {
    (scroll_progress_for_pointer(
        pointer_y,
        track_top,
        grab_offset,
        track_height,
        thumb_height,
    ) * max_scroll.max(0) as f32)
        .round() as i32
}

/// Card-index ("logical") coordinate → DOM pixels. Logically every card is
/// `slot` px tall, so the custom thumb moves evenly per card; `heights` holds
/// the real (or best-known) footprint of every card in the list (see
/// [`full_list_heights`]), which places the pixel exactly.
pub(super) fn logical_to_actual_scroll(logical_y: f32, heights: &[f32], slot: f32) -> f32 {
    if heights.is_empty() || slot <= 0.0 {
        return logical_y;
    }
    let index = (logical_y / slot).max(0.0);
    let i = index.floor() as usize;
    if i >= heights.len() {
        return heights.iter().sum::<f32>() + (logical_y - heights.len() as f32 * slot);
    }
    heights[..i].iter().sum::<f32>() + heights[i] * (index - i as f32)
}

/// Inverse of [`logical_to_actual_scroll`]: DOM pixels → card-index coordinate.
/// This is the anchor retained across page swaps and height corrections.
pub(super) fn actual_to_logical_scroll(actual_y: f32, heights: &[f32], slot: f32) -> f32 {
    if heights.is_empty() || slot <= 0.0 {
        return actual_y;
    }
    let mut top = 0.0;
    for (i, h) in heights.iter().enumerate() {
        if actual_y < top + *h {
            let fraction = ((actual_y - top) / h.max(1.0)).clamp(0.0, 1.0);
            return (i as f32 + fraction) * slot;
        }
        top += *h;
    }
    heights.len() as f32 * slot + (actual_y - top)
}

/// Best-known footprint of a card at full-list `index` that is not resident:
/// its position-cache height when it was measured before, else the estimate.
pub(super) fn cached_or_est(cache: Option<&HashMap<usize, f32>>, index: usize, est: f32) -> f32 {
    cache.and_then(|c| c.get(&index).copied()).unwrap_or(est)
}

/// Total footprint (px, one column) of full-list indices `from..to` that are
/// not resident. Tracked: the spacer views re-render as the cache fills.
pub(super) fn range_height_tracked(m: &AppModel, list_id: i64, from: usize, to: usize, est: f32) -> f32 {
    m.card_heights_by_pos.with(|all| {
        let cache = all.get(&list_id).map(|(_, c)| c);
        (from..to).map(|i| cached_or_est(cache, i, est)).sum()
    })
}

/// Footprint of every card in the list in scroll order (resident rows: measured
/// height; other rows: position cache or the learned estimate), divided by the
/// focused grid's column count. Untracked — for scroll/window passes.
pub(super) fn full_list_heights(m: AppModel, list_id: i64) -> Vec<f32> {
    let cols = focused_grid_columns(&m, list_id) as f32;
    let est = list_card_est(&m, list_id);
    let Some(state) = m.list_state.with_untracked(|s| s.get(&list_id).cloned()) else {
        return Vec::new();
    };
    let total = state.total.max(0) as usize;
    m.board.with_untracked(|board| {
        m.card_heights.with_untracked(|by_id| {
            m.card_heights_by_pos.with_untracked(|by_pos| {
                let cache = by_pos.get(&list_id).map(|(_, c)| c);
                let resident: &[Task] = board
                    .as_ref()
                    .and_then(|b| b.lists.iter().find(|l| l.id == list_id))
                    .map(|l| l.tasks.as_slice())
                    .unwrap_or(&[]);
                (0..total.max(state.start + resident.len()))
                    .map(|i| {
                        let h = match i.checked_sub(state.start).and_then(|r| resident.get(r)) {
                            Some(task) => by_id.get(&task.id).copied().unwrap_or_else(|| cached_or_est(cache, i, est)),
                            None => cached_or_est(cache, i, est),
                        };
                        h / cols
                    })
                    .collect()
            })
        })
    })
}

pub(super) fn logical_progress_from_actual(
    m: AppModel,
    list_id: i64,
    scroller: &web_sys::HtmlElement,
    actual_y: f32,
) -> f32 {
    let actual_max = (scroller.scroll_height() - scroller.client_height()).max(0) as f32;
    if !crate::app::rows_positional(m, list_id) {
        return (actual_y / actual_max.max(1.0)).clamp(0.0, 1.0);
    }
    if !m.list_state.with_untracked(|states| states.contains_key(&list_id)) {
        return (actual_y / actual_max.max(1.0)).clamp(0.0, 1.0);
    }
    let slot = card_est_height(&m, list_id);
    let heights = full_list_heights(m, list_id);
    let logical_max = logical_scroll_max(actual_max, &heights, slot);
    let logical_y = actual_to_logical_scroll(actual_y, &heights, slot);
    (logical_y / logical_max.max(1.0)).clamp(0.0, 1.0)
}

/// Logical (card-index) coordinate of the scroller's real maximum. Anchoring
/// progress 1.0 to this — instead of `total × slot − viewport` — makes 0..1
/// span exactly 0..actual_max: otherwise, when the last cards are taller than
/// the average slot, the real bottom maps past 100% and every re-measure
/// restores "100%" to a pixel above the bottom, so the last cards keep jumping.
pub(super) fn logical_scroll_max(actual_max: f32, heights: &[f32], slot: f32) -> f32 {
    actual_to_logical_scroll(actual_max.max(0.0), heights, slot)
}

/// Content can grow under a parked list without any scroll event (spacers
/// re-render after a scroller swap, images load), so every settled window pass
/// puts pinned lists back on their real bottom.
pub(super) fn repin_parked_lists(m: AppModel) {
    if m.list_scroll_drag.get_untracked().is_some() {
        return;
    }
    for list_id in m.list_scroll_pinned.get_untracked() {
        if let Some(scroller) = current_cards_scroller(list_id).filter(|s| s.is_connected()) {
            let max_top = (scroller.scroll_height() - scroller.client_height()).max(0);
            if scroller.scroll_top() < max_top - 1 {
                scroller.set_scroll_top(max_top);
            }
        }
    }
}

/// Progress at or past this counts as "parked at the end" (see `list_scroll_pinned`).
pub(super) const PINNED_PROGRESS: f32 = 0.9995;

pub(super) fn list_pinned(m: &AppModel, list_id: i64) -> bool {
    m.list_scroll_pinned.with_untracked(|pinned| pinned.contains(&list_id))
}

pub(super) fn set_list_pinned(m: &AppModel, list_id: i64, pinned: bool) {
    if list_pinned(m, list_id) != pinned {
        m.list_scroll_pinned.update(|set| {
            if pinned {
                set.insert(list_id);
            } else {
                set.remove(&list_id);
            }
        });
    }
}

pub(super) fn set_list_scroll_from_progress(m: AppModel, list_id: i64, progress: f32, user_movement: bool) {
    let Some(scroller) = current_cards_scroller(list_id) else {
        return;
    };
    let progress = progress.clamp(0.0, 1.0);
    let actual_max = (scroller.scroll_height() - scroller.client_height()).max(0);
    // A list parked at the end stays pinned there however the content above or
    // the unloaded tail re-measures; the logical mapping can land a few hundred
    // pixels short while freshly loaded rows still differ from their estimate.
    // Only the reader's own movement (thumb, keys) sets or clears the pin.
    let pinned = if user_movement {
        set_list_pinned(&m, list_id, progress >= PINNED_PROGRESS);
        progress >= PINNED_PROGRESS
    } else {
        progress >= PINNED_PROGRESS || list_pinned(&m, list_id)
    };
    let progress = if pinned { 1.0 } else { progress };
    let next = if pinned {
        actual_max
    } else if crate::app::rows_positional(m, list_id) {
        m.list_state
            .get_untracked()
            .get(&list_id)
            .map(|_| {
                let slot = card_est_height(&m, list_id);
                let heights = full_list_heights(m, list_id);
                let logical_max = logical_scroll_max(actual_max as f32, &heights, slot);
                logical_to_actual_scroll(progress * logical_max, &heights, slot).round() as i32
            })
            .unwrap_or_else(|| (progress * actual_max as f32).round() as i32)
    } else {
        (progress * actual_max as f32).round() as i32
    }
    .clamp(0, actual_max);
    let moved = m
        .list_scroll_positions
        .get_untracked()
        .get(&list_id)
        .map_or(true, |previous| (*previous - next as f32).abs() > 1.0);
    m.list_scroll_progress.update(|positions| {
        positions.insert(list_id, progress);
    });
    m.list_scroll_positions.update(|positions| {
        positions.insert(list_id, next as f32);
    });
    if user_movement && moved {
        m.list_scroll_gen
            .update(|generation| *generation = generation.wrapping_add(1));
    }
    if scroller.scroll_top() != next {
        scroller.set_scroll_top(next);
    }
}

/// Convert a captured pointer position to normalized track progress using the
/// *current* DOM geometry. Virtual page replacement can change scrollHeight;
/// recomputing here keeps the held thumb and content aligned instead of using a
/// stale pixels-per-scroll ratio captured at mouse-down.
pub(super) fn set_list_scroll_from_pointer(
    m: AppModel,
    list_id: i64,
    pointer_y: i32,
    grab_offset: i32,
    user_movement: bool,
) {
    let Some(track) = current_cards_scrollbar(list_id) else {
        return;
    };
    let thumb_height = track
        .query_selector(".cards-scrollbar-thumb")
        .ok()
        .flatten()
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
        .map(|thumb| thumb.client_height())
        .unwrap_or(28);
    let progress_target = scroll_progress_for_pointer(
        pointer_y as f64,
        track.get_bounding_client_rect().top(),
        grab_offset as f64,
        track.client_height(),
        thumb_height,
    );
    set_list_scroll_from_progress(m, list_id, progress_target, user_movement);
}

/// Start a vertical list scroll on a stable thumb that is not a child of the
/// virtualized card rows. Explicit pointer capture lets the user pause and
/// resume the same held gesture even when a lazy database page is applied.
pub(super) fn begin_list_scroll_drag(m: AppModel, list_id: i64, ev: &web_sys::PointerEvent) {
    if ev.button() != 0 {
        return;
    }
    let Some(thumb) = ev
        .current_target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let Some(scroller) = current_cards_scroller(list_id) else {
        return;
    };
    let max_scroll = (scroller.scroll_height() - scroller.client_height()).max(0);
    if max_scroll == 0 {
        return;
    }

    let _ = thumb.set_pointer_capture(ev.pointer_id());
    let grab_offset = (ev.client_y() as f64 - thumb.get_bounding_client_rect().top())
        .round()
        .clamp(0.0, thumb.client_height() as f64) as i32;
    hold_list_thumb(m, list_id, &scroller, ev, grab_offset);
}

/// A press this close to the thumb grabs it. The thumb is only 28px tall on a
/// very large list, where one track pixel can span many cards, so a near miss
/// must not count as a track click that moves the list.
pub(super) const THUMB_GRAB_TOLERANCE_PX: f64 = 14.0;

/// The grab offset for a press on or near the thumb, measured from its top
/// (outside the thumb it is negative or past its height, so the thumb stays
/// where it is); `None` for a press farther along the track.
pub(super) fn near_thumb_grab_offset(pointer_y: f64, thumb_top: f64, thumb_height: f64) -> Option<i32> {
    let offset = pointer_y - thumb_top;
    (-THUMB_GRAB_TOLERANCE_PX..=thumb_height + THUMB_GRAB_TOLERANCE_PX)
        .contains(&offset)
        .then(|| offset.round() as i32)
}

/// Starts a held thumb gesture at the current scroll position, without moving it.
fn hold_list_thumb(m: AppModel, list_id: i64, scroller: &web_sys::HtmlElement, ev: &web_sys::PointerEvent, grab_offset: i32) {
    let _ = scroller.focus();
    let start_top = scroller.scroll_top();
    m.list_scroll_positions.update(|positions| {
        positions.insert(list_id, start_top as f32);
    });
    let progress = logical_progress_from_actual(m, list_id, scroller, start_top as f32);
    m.list_scroll_progress.update(|positions| {
        positions.insert(list_id, progress);
    });
    m.list_scroll_drag
        .set(Some((list_id, ev.pointer_id(), ev.client_y(), grab_offset)));
    m.active_list_scroll.set(Some(list_id));
    ev.prevent_default();
    ev.stop_propagation();
}

/// Clicking the track repositions the thumb under the pointer and immediately
/// turns into the same captured drag, matching familiar native scrollbar UX.
pub(super) fn begin_list_scroll_track_drag(m: AppModel, list_id: i64, ev: &web_sys::PointerEvent) {
    if ev.button() != 0 {
        return;
    }
    let Some(track) = ev
        .current_target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let Some(scroller) = current_cards_scroller(list_id) else {
        return;
    };
    let thumb = track
        .query_selector(".cards-scrollbar-thumb")
        .ok()
        .flatten()
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok());
    let thumb_height = thumb.as_ref().map(|thumb| thumb.client_height()).unwrap_or(28);
    let max_scroll = (scroller.scroll_height() - scroller.client_height()).max(0);
    if max_scroll == 0 {
        return;
    }

    let _ = track.set_pointer_capture(ev.pointer_id());
    if let Some(grab_offset) = thumb.and_then(|thumb| {
        let rect = thumb.get_bounding_client_rect();
        near_thumb_grab_offset(ev.client_y() as f64, rect.top(), rect.height())
    }) {
        hold_list_thumb(m, list_id, &scroller, ev, grab_offset);
        return;
    }
    let grab_offset = thumb_height / 2;
    let _ = scroller.focus();
    m.list_scroll_drag
        .set(Some((list_id, ev.pointer_id(), ev.client_y(), grab_offset)));
    m.active_list_scroll.set(Some(list_id));
    set_list_scroll_from_pointer(m, list_id, ev.client_y(), grab_offset, true);
    schedule_card_window_update(m);
    ev.prevent_default();
    ev.stop_propagation();
}

/// Geometry for the stable vertical thumb. Signal reads intentionally make
/// this rerun after scrolling and after a lazy window changes the row space.
pub(super) fn list_scrollbar_thumb_style(m: AppModel, list_id: i64) -> String {
    let _ = m.list_scroll_positions.get();
    let progress_by_list = m.list_scroll_progress.get();
    let _ = m.column_space.get();
    let _ = m.list_state.get();
    let drag = m.list_scroll_drag.get();
    let Some(scroller) = current_cards_scroller(list_id) else {
        return "display:none".into();
    };
    let Some(track_element) = current_cards_scrollbar(list_id) else {
        return "display:none".into();
    };
    let viewport = scroller.client_height().max(1) as f32;
    let actual_content = scroller.scroll_height().max(1) as f32;
    let content = if crate::app::rows_positional(m, list_id) {
        m.list_state
            .get_untracked()
            .get(&list_id)
            .map(|state| (state.total as f32 * card_est_height(&m, list_id)).max(viewport))
            .unwrap_or(actual_content)
    } else {
        actual_content
    };
    if content <= viewport + 1.0 {
        return "display:none".into();
    }
    let track = track_element.client_height().max(1) as f32;
    // A freshly mounted or collapsed list can report a 1px scrollbar track.
    // Keep the minimum thumb size within that track; `f32::clamp(28, 1)`
    // panics because its lower bound exceeds its upper bound.
    let thumb = (viewport / content * track).clamp(28.0_f32.min(track), track);
    let top = if let Some((_list, _pointer_id, pointer_y, grab_offset)) =
        drag.filter(|(drag_list, _, _, _)| *drag_list == list_id)
    {
        (pointer_y as f64 - track_element.get_bounding_client_rect().top() - grab_offset as f64)
            .clamp(0.0, (track - thumb) as f64) as f32
    } else {
        let progress = progress_by_list.get(&list_id).copied().unwrap_or_else(|| {
            (scroller.scroll_top() as f32 / (actual_content - viewport).max(1.0)).clamp(0.0, 1.0)
        });
        progress * (track - thumb)
    };
    format!("height:{thumb:.1}px;top:{top:.1}px")
}

pub(super) fn keyboard_scroll_target(key: &str, current: i32, viewport: i32, max_scroll: i32) -> Option<i32> {
    let page = (viewport as f32 * 0.9).round() as i32;
    Some(
        match key {
            "PageDown" => current.saturating_add(page),
            "PageUp" => current.saturating_sub(page),
            "Home" => 0,
            "End" => max_scroll,
            _ => return None,
        }
        .clamp(0, max_scroll.max(0)),
    )
}

pub(super) fn list_keyboard_scroll(m: AppModel, list_id: i64, ev: &web_sys::KeyboardEvent) {
    let direct_target = ev
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Node>().ok());
    let current_target = ev
        .current_target()
        .and_then(|target| target.dyn_into::<web_sys::Node>().ok());
    if !direct_target
        .zip(current_target)
        .is_some_and(|(target, current)| target.is_same_node(Some(&current)))
    {
        return;
    }
    let Some(scroller) = current_cards_scroller(list_id) else {
        return;
    };
    let max_scroll = (scroller.scroll_height() - scroller.client_height()).max(0);
    let Some(target) = keyboard_scroll_target(
        &ev.key(),
        scroller.scroll_top(),
        scroller.client_height(),
        max_scroll,
    ) else {
        return;
    };
    ev.prevent_default();
    ev.stop_propagation();
    let progress = logical_progress_from_actual(m, list_id, &scroller, target as f32);
    set_list_scroll_from_progress(m, list_id, progress, true);
    schedule_card_window_update(m);
}

/// Coalesce vertical window recomputes to at most one pass per frame. Per-column scroll events,
/// post-rebuild frames and cover arrivals all funnel through here (same settle pattern as the
/// horizontal column visibility); a superseded pass re-arms on the latest generation.
pub fn schedule_card_window_update(m: AppModel) {
    m.card_window_scroll_gen
        .update(|generation| *generation = generation.wrapping_add(1));
    if m.card_window_timer_pending.get_untracked() {
        return;
    } // an in-flight pass picks up the newer generation.
    m.card_window_timer_pending.set(true);
    card_window_pass(m, m.card_window_scroll_gen.get_untracked());
}

pub(super) fn card_window_pass(m: AppModel, generation: u32) {
    let Some(window) = web_sys::window() else {
        m.card_window_timer_pending.set(false);
        recompute_card_windows(m);
        return;
    };
    let callback = Closure::once_into_js(move || {
        if m.card_window_scroll_gen.get_untracked() == generation {
            m.card_window_timer_pending.set(false);
            // A freshly applied page mounts all its rows for one pass. Measure them
            // before the window shrinks: a row unmounted unmeasured leaves a spacer
            // at the estimate, and everything below it shifts by the difference.
            measure_card_heights(m);
            recompute_card_windows(m);
            // One frame later: measure the (possibly newly mounted) rows so spacer sums use exact heights.
            let Some(next) = web_sys::window() else {
                return;
            };
            let callback2 = Closure::once_into_js(move || {
                let material = measure_card_heights(m);
                repin_parked_lists(m);
                if material {
                    schedule_card_window_update(m);
                } // material change → one settle pass with exact sizes.
            });
            let _ = next.request_animation_frame(callback2.unchecked_ref());
        } else {
            card_window_pass(m, m.card_window_scroll_gen.get_untracked()); // superseded — chain to the latest generation.
        }
    });
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

#[derive(Clone, Copy)]
pub(super) enum DeferredListLoad {
    Jump(usize),
    More,
    Prev,
}

/// Starts database paging after a short pause in real vertical scroll events.
/// The stable custom thumb retains pointer capture while rows change, so a held
/// gesture may pause for loading and then continue without requiring release.
pub(super) fn schedule_list_load_after_scroll(m: AppModel, list_id: i64, action: DeferredListLoad) {
    let observed = m.list_scroll_gen.get_untracked();
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if m.list_scroll_gen.get_untracked() != observed {
            return; // the newest scroll recompute schedules the right page.
        }
        leptos::task::spawn_local(async move {
            match action {
                DeferredListLoad::Jump(start) => {
                    crate::app::jump_to_list_window(m, list_id, start).await
                }
                DeferredListLoad::More => crate::app::load_more(m, list_id).await,
                DeferredListLoad::Prev => crate::app::load_prev(m, list_id).await,
            }
        });
    });
    let _ =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 220);
}

/// Recompute every visible column's mounted-card window from live scroller geometry and cached/
/// measured heights, then either jump directly to a far-away page or append one page when the
/// viewport is close to the resident window's end.
/// Deliberately cheap — it runs on every scroll frame.
pub(super) fn recompute_card_windows(m: AppModel) {
    let Some(board) = m.board.get_untracked() else {
        return;
    };
    let visible = m.visible_lists.get_untracked();
    if visible.is_empty() {
        return;
    } // nothing to window yet (open_board_lazy seeds this).
    let now_iso = crate::app::now_utc();
    let heights_map = m.card_heights.get_untracked();
    let list_states = m.list_state.get_untracked();
    let mut next = m.card_windows.get_untracked(); // keep recent ranges for lists this pass skips.
    for list in &board.lists {
        if !visible.contains(&list.id) {
            continue;
        }
        let Some(scroller) = current_cards_scroller(list.id).filter(|s| s.is_connected()) else {
            continue;
        };
        let scroll_top = scroller.scroll_top() as f32;
        let view_h = scroller.client_height().max(1) as f32;
        let list_id = list.id;
        // Backend-filtered rows are positional; only right after a filter edit
        // (before its refetch) are resident rows a client-side subset.
        let positional = crate::app::rows_positional(m, list_id);
        let page_filter = crate::app::current_page_filter(m, list_id);
        if list.tasks.is_empty() {
            if let Some(state) = list_states.get(&list_id) {
                if !state.loading && state.total > 0 && positional {
                    // The unloaded tail reserves `est` px per task in the current layout (grid-aware).
                    let slot = card_est_height(&m, list_id);
                    let target = (actual_to_logical_scroll(scroll_top, &full_list_heights(m, list_id), slot) / slot)
                        .floor()
                        .max(0.0) as usize;
                    schedule_list_load_after_scroll(
                        m,
                        list_id,
                        DeferredListLoad::Jump(target.saturating_sub(8)),
                    );
                }
            }
            continue;
        }
        // Per-task scroll space in the current layout: focused lists render a K-column grid, so each task
        // only advances the scroller by its card height / K; multi-column mode keeps one task per row.
        let cols = focused_grid_columns(&m, list_id) as f32;
        let est = list_card_est(&m, list_id);
        let est_h = est / cols;
        // Heights of the *visible* resident rows only, in dense order — exactly the row space the keyed card
        // window and spacers index into (filtered-out rows occupy no space at all).
        let mut heights: Vec<f32> = Vec::with_capacity(list.tasks.len());
        for t in &list.tasks {
            if page_filter.as_ref().map_or(true, |pf| pf.matches(t, &now_iso)) {
                heights.push(*heights_map.get(&t.id).unwrap_or(&est) / cols);
            }
        }
        let content_h: f32 = heights.iter().sum();
        if let Some(st) = list_states.get(&list_id) {
            // Global unloaded slots use a stable height. Recalculating them from
            // whichever real page just arrived changes thousands of spacer
            // pixels at once and makes the scrollbar visibly jump.
            let full = full_list_heights(m, list_id);
            let resident_start: f32 = full.iter().take(st.start).sum();
            let resident_end = resident_start + content_h;
            let local_scroll_top = (scroll_top - resident_start).max(0.0);
            // Focused lists get a larger overscan proportional to viewport height so the single visible
            // column fills more of the screen; multi-column mode keeps the conservative 360px default.
            let focused_overscan = if m.focused_list.get_untracked() == Some(list_id) {
                Some((view_h * 0.5).max(CARD_WINDOW_OVERSCAN))
            } else {
                None
            };
            next.insert(
                list_id,
                compute_card_window(&heights, local_scroll_top, view_h, focused_overscan),
            );

            // The scrollbar includes estimated space for unloaded rows. If its viewport has
            // moved beyond this resident page, fetch the page around the actual visible index
            // rather than sequentially loading everything before it.
            if !st.loading
                && positional
                && (scroll_top + view_h < resident_start || scroll_top > resident_end)
            {
                let logical_scroll = actual_to_logical_scroll(scroll_top, &full, est_h);
                let target = (logical_scroll / est_h).floor().max(0.0) as usize;
                let start = target.saturating_sub(8);
                schedule_list_load_after_scroll(m, list_id, DeferredListLoad::Jump(start));
                continue;
            }

            // Fetch well before the resident page ends. Pages come back filtered by the
            // backend, so loading the next one never chews through non-matching cards;
            // only between a filter edit and its refetch is appending held back.
            let worth_loading = positional;
            // The same look-ahead upwards: a deep page fills in its predecessor
            // before the reader reaches the reserved (skeleton) prefix.
            if st.start > 0
                && !st.loading
                && positional
                && should_prefetch_prev_page(scroll_top, resident_start)
            {
                schedule_list_load_after_scroll(m, list_id, DeferredListLoad::Prev);
                continue;
            }
            if ((st.start + st.loaded) as i64) < st.total
                && !st.loading
                && worth_loading
                && should_prefetch_next_page(scroll_top, view_h, resident_end)
            {
                schedule_list_load_after_scroll(m, list_id, DeferredListLoad::More);
            }
        } else {
            // No list state yet (first arrival): use viewport-proportional sizing for focused lists.
            let focused_overscan = if m.focused_list.get_untracked() == Some(list_id) {
                Some((view_h * 0.5).max(CARD_WINDOW_OVERSCAN))
            } else {
                None
            };
            next.insert(list_id, compute_card_window(&heights, scroll_top, view_h, focused_overscan));
        }
    }
    let current = m.card_windows.get_untracked();
    if current != next {
        for (list_id, range) in &next {
            if current.get(list_id) != Some(range) {
                hold_scroll_extent(*list_id);
            }
        }
        m.card_windows.set(next);
    }
}

/// Keeps a scroller's current extent until the next frame while its card window
/// slides. The row list and the spacers render as separate effects, and a layout
/// read between them sees the removed card without its replacement space. Near
/// the end of a list the browser then clamps `scrollTop` by that card's height,
/// the card remounts there, and the next wheel notch repeats it, so the bottom
/// is never reached. The hold is a stylesheet-only box (`.cards::before`).
pub(super) fn hold_scroll_extent(list_id: i64) {
    const HOLD_PROPERTY: &str = "--cards-extent-hold";
    let Some(scroller) = current_cards_scroller(list_id).filter(|s| s.is_connected()) else {
        return;
    };
    let Some(window) = web_sys::window() else {
        return;
    };
    let _ = scroller.style().set_property(HOLD_PROPERTY, &format!("{}px", scroller.scroll_height()));
    let callback = Closure::once_into_js(move || {
        let _ = scroller.style().remove_property(HOLD_PROPERTY);
    });
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

/// Measure every rendered card's outer height (content + border + column gap) into
/// [`AppModel::card_heights`] — only mounted rows exist in the DOM, so unmounted ones keep their
/// estimate until they mount. Returns true when any height moved by more than a pixel; the caller
/// then runs one more window pass so ranges and spacers settle on exact sizes.
pub(super) fn measure_card_heights(m: AppModel) -> bool {
    let Some(board) = m.board.get_untracked() else {
        return false;
    };
    let visible = m.visible_lists.get_untracked();
    if visible.is_empty() {
        return false;
    }
    let mut material = false;
    let mut changed_lists = Vec::new();
    // Geometry before this pass, per list: (full-list heights, slot, pinned to bottom).
    // Used to keep the card under the viewport top in place when heights change.
    let mut before: HashMap<i64, (Vec<f32>, f32, bool)> = HashMap::new();
    for list in &board.lists {
        if list.tasks.is_empty() || !visible.contains(&list.id) {
            continue;
        }
        let Some(scroller) = current_cards_scroller(list.id).filter(|s| s.is_connected()) else {
            continue;
        };
        if crate::app::rows_positional(m, list.id) {
            let at_bottom = scroller.scroll_top() >= scroller.scroll_height() - scroller.client_height() - 1;
            before.insert(list.id, (full_list_heights(m, list.id), card_est_height(&m, list.id), at_bottom));
        }
        // Cards re-wrap when the column width changes, so cached heights of rows
        // that are not mounted right now would be stale: drop them and re-measure.
        let width = scroller.client_width();
        let measured_at = m.card_measure_width.with_untracked(|w| w.get(&list.id).copied());
        if measured_at != Some(width) {
            m.card_measure_width.update(|w| { w.insert(list.id, width); });
            if measured_at.is_some() {
                m.card_heights.update(|map| list.tasks.iter().for_each(|t| { map.remove(&t.id); }));
                m.card_heights_by_pos.update(|all| { all.remove(&list.id); });
                material = true;
                if !changed_lists.contains(&list.id) {
                    changed_lists.push(list.id);
                }
            }
        }
        let Ok(nodes) = scroller.query_selector_all(".card") else {
            continue;
        };
        for i in 0..nodes.length() {
            let Some(node) = nodes.item(i) else { continue };
            // Cards are plain `<div>`s; HtmlElement carries the geometry accessors we need.
            let Ok(el) = node.dyn_into::<web_sys::HtmlElement>() else {
                continue;
            };
            // Skeleton cards match `.card` but carry no task id — skip them.
            let Some(task_id) = el
                .get_attribute("data-task-id")
                .and_then(|id| id.parse().ok())
            else {
                continue;
            };
            // A date-group header row directly above the card belongs to its footprint (card 285).
            let head = el
                .previous_element_sibling()
                .filter(|prev| prev.class_list().contains("card-group-head"))
                .and_then(|prev| prev.dyn_into::<web_sys::HtmlElement>().ok())
                .map_or(0.0, |prev| prev.offset_height() as f32 + CARD_GAP_PX);
            let outer = el.offset_height() as f32 + CARD_GAP_PX + head;
            if m.card_heights
                .get_untracked()
                .get(&task_id)
                .is_some_and(|prev| (prev - outer).abs() <= 1.0)
            {
                continue;
            }
            material = true;
            if !changed_lists.contains(&list.id) {
                changed_lists.push(list.id);
            }
            m.card_heights.update(|map| {
                map.insert(task_id, outer);
            });
        }
    }
    // Learn each visible list's typical card footprint from everything measured
    // so far (not only this pass's changes — otherwise the estimate freezes at
    // whatever the first few cards suggested), so unmeasured and unloaded rows
    // reserve realistic space.
    let list_states = m.list_state.get_untracked();
    for list in board.lists.iter().filter(|l| visible.contains(&l.id)) {
        // Card 314: remember resident heights by full-list index so the space of
        // cards outside the resident page is exact once they have been seen. A
        // changed card count shifts positions, so that list's cache starts over.
        if let Some(st) = list_states.get(&list.id) {
            let resident: Vec<(usize, f32)> = m.card_heights.with_untracked(|map| {
                list.tasks.iter().enumerate().filter_map(|(i, t)| map.get(&t.id).map(|h| (st.start + i, *h))).collect()
            });
            let stale = m.card_heights_by_pos.with_untracked(|all| all.get(&list.id).is_some_and(|(total, _)| *total != st.total));
            let changed = stale || m.card_heights_by_pos.with_untracked(|all| {
                let cache = all.get(&list.id).map(|(_, c)| c);
                resident.iter().any(|(i, h)| cache.and_then(|c| c.get(i)).is_none_or(|old| (old - h).abs() > 1.0))
            });
            if changed {
                m.card_heights_by_pos.update(|all| {
                    let entry = all.entry(list.id).or_insert_with(|| (st.total, HashMap::new()));
                    if entry.0 != st.total {
                        *entry = (st.total, HashMap::new());
                    }
                    entry.1.extend(resident.iter().copied());
                });
            }
        }
        // Learn from every card measured in this list so far, across pages.
        let measured: Vec<f32> = m.card_heights_by_pos.with_untracked(|all| {
            all.get(&list.id).map(|(_, c)| c.values().copied().collect()).unwrap_or_default()
        });
        if let Some(avg) = learned_card_estimate(&measured) {
            let current = list_card_est(&m, list.id);
            if (avg - current).abs() / current > CARD_EST_UPDATE_RATIO {
                m.card_est.update(|est| { est.insert(list.id, avg); });
                material = true;
                if !changed_lists.contains(&list.id) {
                    changed_lists.push(list.id);
                }
            }
        }
    }
    // Keep the reader's place after heights change: the card under the viewport
    // top stays put (changes below it move nothing), a list pinned to the bottom
    // stays pinned. Filtered lists fall back to the progress-based restore.
    for list_id in changed_lists {
        match before.remove(&list_id) {
            Some((old_heights, old_slot, at_bottom)) => schedule_anchor_restore(m, list_id, old_heights, old_slot, at_bottom),
            None => schedule_list_scroll_restore(m, list_id),
        }
    }
    material
}

/// Re-anchors a list after a measure pass, once the spacers have re-rendered
/// and before they are painted. The current scroll offset is interpreted with the *old*
/// heights to find the card index under the viewport top, then mapped through
/// the new heights. Only a real difference is written, so a wheel's smooth
/// scroll animation is not interrupted when the change was below the viewport
/// (previously a progress-based restore re-placed the list on every
/// re-measure, and the last cards kept jumping while wheel-scrolling).
pub(super) fn schedule_anchor_restore(m: AppModel, list_id: i64, old_heights: Vec<f32>, old_slot: f32, at_bottom: bool) {
    after_render(move || {
        let Some(scroller) = current_cards_scroller(list_id).filter(|s| s.is_connected()) else {
            return;
        };
        if m.list_scroll_drag.get_untracked().is_some_and(|(drag_list, ..)| drag_list == list_id) {
            schedule_list_scroll_restore(m, list_id); // a held thumb owns the position
            return;
        }
        let max = (scroller.scroll_height() - scroller.client_height()).max(0);
        let current = scroller.scroll_top();
        let target = if at_bottom || list_pinned(&m, list_id) {
            max
        } else {
            let new_heights = full_list_heights(m, list_id);
            let new_slot = card_est_height(&m, list_id);
            let index = actual_to_logical_scroll(current as f32, &old_heights, old_slot) / old_slot.max(1.0);
            logical_to_actual_scroll(index * new_slot, &new_heights, new_slot).round() as i32
        }
        .clamp(0, max);
        if (target - current).abs() >= 1 {
            scroller.set_scroll_top(target);
        }
        let actual = scroller.scroll_top() as f32;
        let progress = logical_progress_from_actual(m, list_id, &scroller, actual);
        m.list_scroll_positions.update(|positions| { positions.insert(list_id, actual); });
        m.list_scroll_progress.update(|positions| { positions.insert(list_id, progress); });
        schedule_card_window_update(m);
    });
}

/// The keyed card window for one column — the heart of per-column virtualization. [`card_window_items`] runs inside `For::each`, so as
/// the stored window slides only entering/leaving rows mount/unmount and every key that stays keeps its DOM node, cover state and
/// internal signals intact (no remount churn). The key is `(task id, content fingerprint)`: a data change replaces just that card's node,
/// while page appends add new keys without touching mounted neighbours — the `.cards` scroller (and the webview's scroll/focus target)
/// survives every load. Everything else is represented by [`card_window_top_spacer`] / [`card_window_bottom`], so the scrollbar always
/// spans what the full list would occupy — including the not-yet-loaded tail. Rows stay resident in RAM whether or not they are mounted;
/// reaching the end of loaded content triggers `load_more` (see [`recompute_card_windows`]) and skeleton cards mark an in-flight page.
pub(super) fn card_window_for(m: AppModel, lid: i64) -> AnyView {
    view! {
        <For
            // The rows currently inside this column's window (re-runs reactively as the range changes).
            each=move || card_window_items(m.clone(), lid)
            // Stable identity per row: task id + content fingerprint, so edits replace one node and appends never disturb neighbours.
            key=|item: &(i64, i64, u32, Arc<Task>)| (item.0, item.2)
            // Build each mounted card from the shared derivation's row — `position` is its dense DB slot (drops target that, not a UI slot).
            children=move |item: (i64, i64, u32, Arc<Task>)| TaskCard(m.clone(), item.3.as_ref(), lid, item.1)
        />
    }.into_any()
}

/// The `(id, pos, fingerprint, task)` rows the [`leptos::For`] above should mount right now: the live row space clamped to the stored
/// window (computed by [`recompute_card_windows`]) — or, while a task from this column is dragged, the whole set.
pub(super) fn card_window_items(m: AppModel, lid: i64) -> Vec<(i64, i64, u32, Arc<Task>)> {
    let rows = column_rows(&m, lid);
    if !column_render(&m, lid) || rows.is_empty() {
        return Vec::new();
    } // parked column — the note below its scroller explains why it's empty.
    let n = rows.len();
    // While a task from this column is being dragged, mount the whole set so layout
    // stays stable (the drag source's DOM must not shrink mid-gesture). Otherwise use
    // the computed viewport window — even in focus mode only one list is visible, but
    // that single list still benefits from mounting only what intersects the scroller.
    let window: std::ops::Range<usize> = if dragging_from(&m, &rows) {
        0..n
    } else {
        // Until the first rAF pass has measured live geometry (e.g. right after a fresh shell),
        // mount ~1.5 screenfuls; [`recompute_card_windows`] takes over from there with exact
        // viewport-proportional sizing. Focused lists render a K-column grid, so one task only
        // advances the scroll by CARD_EST_HEIGHT/K and the initial mount scales accordingly.
        let view_h = current_cards_scroller(lid).map(|s| s.client_height() as f32).unwrap_or(700.0);
        let est_h = card_est_height(&m, lid);
        let initial_rows = ((view_h / est_h * 1.5).ceil().max(CARD_WINDOW_INITIAL_ROWS as f32)) as usize;
        m.card_windows
            .get()
            .get(&lid)
            .cloned()
            .unwrap_or(0..initial_rows.min(n))
    };
    let start = window.start.min(n);
    let end = window.end.clamp(start, n);
    rows[start..end].to_vec()
}

/// The spacer above the mounted card window: the measured/estimated height of the visible resident rows above it.
/// Recomputed as the window slides and as measure passes land exact sizes — this is what keeps "fake space" above
/// the cards so scroll position and scrollbar length stay correct while off-screen rows are unmounted.
pub(super) fn card_window_top_spacer(m: AppModel, lid: i64) -> AnyView {
    let rows = column_rows(&m, lid);
    if !column_render(&m, lid) || rows.is_empty() {
        return view! {}.into_any();
    }
    let n = rows.len();
    // Full column while dragging from this column (kept in sync with [`card_window_items`]) → nothing above.
    if !dragging_from(&m, &rows) {
        // Reactive to the measure pass: spacer sums re-size as rows get exact heights.
        let heights_map = m.card_heights.get();
        // A deep page window has `start` unloaded cards before it. Reserve their
        // fixed estimated height so loading a differently-sized page cannot
        // resize the entire prefix and move the user's scroll position.
        let page_start = m
            .list_state
            .get()
            .get(&lid)
            .map(|state| state.start)
            .unwrap_or(0);
        let start: usize = m
            .card_windows
            .get()
            .get(&lid)
            .cloned()
            .map(|w| w.start.min(n))
            .unwrap_or(0);
        // Focused lists render a K-column grid, so each unmounted task only reserves its height/K.
        let cols = focused_grid_columns(&m, lid) as f32;
        let est = list_card_est_tracked(&m, lid);
        let prefix_h = range_height_tracked(&m, lid, 0, page_start, est) / cols;
        let above_h: f32 = (0..start)
            .map(|i| *heights_map.get(&rows[i].0).unwrap_or(&est) / cols)
            .sum();
        let spacer = |h: f32| (h > 1.5).then(|| view! { <div class="card-spacer" style=format!("height:{h:.2}px;") /> });
        // The unloaded prefix shows card-shaped previews where the viewport is,
        // like the unloaded tail does, instead of blank space while scrolling up.
        if prefix_h > 1.5 && crate::app::rows_positional_tracked(m, lid) {
            let scroll_top = m
                .list_scroll_positions
                .get()
                .get(&lid)
                .copied()
                .or_else(|| current_cards_scroller(lid).map(|scroller| scroller.scroll_top() as f32))
                .unwrap_or(0.0);
            let view_h = current_cards_scroller(lid)
                .map(|scroller| scroller.client_height().max(1) as f32)
                .unwrap_or(CARD_EST_HEIGHT * 4.0);
            let (leading, preview_rows, trailing) = if scroll_top < prefix_h + CARD_WINDOW_OVERSCAN {
                tail_preview_window(0.0, prefix_h, scroll_top, view_h, est / cols)
            } else {
                (prefix_h, 0, 0.0)
            };
            let skeleton_style = skeleton_slot_style(est, cols as usize);
            return view! {
                {spacer(leading)}
                {(0..preview_rows).map(|_| view! {
                    <div class="card card-skeleton card-tail-preview" style=skeleton_style.clone() aria-hidden="true">
                        <div class="sk-line" />
                        <div class="sk-line" />
                        <div class="sk-line sk-short" />
                    </div>
                }).collect::<Vec<_>>()}
                {spacer(trailing)}
                {spacer(above_h)}
            }
            .into_any();
        }
        let top_h = prefix_h + above_h;
        if top_h > 1.5 {
            return view! { <div class="card-spacer" style=format!("height:{top_h:.2}px;") /> }
                .into_any();
        }
    }
    view! {}.into_any()
}

/// Inline size for a placeholder card so it occupies exactly one estimated slot
/// (its height plus the column gap) — otherwise a list of tall cards would show
/// short skeletons and the scroll height would shift as real cards replace them.
/// Focused grids keep the stylesheet size (a placeholder spans a whole row there).
pub(super) fn skeleton_slot_style(est: f32, cols: usize) -> String {
    if cols > 1 {
        return String::new();
    }
    let h = (est - CARD_GAP_PX).max(48.0);
    format!("height:{h:.1}px;min-height:{h:.1}px;")
}

/// Below the mounted window: a spacer over resident rows below it, plus a bounded
/// preview window in the not-yet-loaded tail. The rest of that tail remains a
/// spacer, so it preserves total scroll height without materializing the list.
pub(super) fn card_window_bottom(m: AppModel, lid: i64) -> Vec<AnyView> {
    let mut out: Vec<AnyView> = Vec::new();
    if !column_render(&m, lid) {
        return out;
    } // parked column — the note below its scroller explains why it's empty.
    let rows = column_rows(&m, lid);
    // Reactive to page loads/evictions: `loaded` bounds what this snapshot may show, `loading` drives skeletons.
    // The paging total: matching cards under a filter (rows are fetched
    // filtered), every card otherwise.
    let list_total = m.list_state.with(|s| s.get(&lid).map(|st| st.total)).unwrap_or_else(|| {
        m.column_space
            .get()
            .iter()
            .find(|(id, _)| *id == lid)
            .map(|(_, cs)| cs.task_total)
            .unwrap_or_default()
    });
    let (start, loaded, loading) = m
        .list_state
        .get()
        .get(&lid)
        .map(|st| (st.start as i64, st.loaded as i64, st.loading))
        .unwrap_or((0, rows.len() as i64, false));

    // While a direct jump is in flight, the old page is deliberately released.
    // Fill the target viewport with card-shaped placeholders instead of a blank
    // estimated spacer, while keeping the full-list scroll geometry intact.
    if rows.is_empty() && loading {
        // Focused lists render a K-column grid: each skeleton card is one cell and every unmounted task
        // reserves CARD_EST_HEIGHT/K of scroll space.
        let cols = focused_grid_columns(&m, lid);
        let est = list_card_est_tracked(&m, lid);
        let skeleton_style = skeleton_slot_style(est, cols);
        if start > 0 {
            let prefix = range_height_tracked(&m, lid, 0, start as usize, est) / cols as f32;
            out.push(view! { <div class="card-spacer" style=format!("height:{prefix:.2}px;") /> }.into_any());
        }
        // Fill the viewport with placeholder cells in grid mode (K cells per visual row); keep up to 12 cards otherwise.
        let remaining_total = list_total.saturating_sub(start);
        let placeholder_count = if cols > 1 {
            ((current_cards_scroller(lid).map(|s| s.client_height() as f32).unwrap_or(700.0) / est).ceil() * cols as f32) as usize
        } else {
            remaining_total.clamp(0, 12) as usize
        };
        let placeholder_count = placeholder_count.min(remaining_total as usize);
        for _ in 0..placeholder_count {
            out.push(view! { <div class="card card-skeleton" style=skeleton_style.clone() aria-hidden="true"><div class="sk-line" /><div class="sk-line" /><div class="sk-line sk-short" /></div> }.into_any());
        }
        let remaining = remaining_total - placeholder_count as i64;
        if remaining > 0 {
            let from = (start + placeholder_count as i64) as usize;
            let rest = range_height_tracked(&m, lid, from, list_total.max(0) as usize, est) / cols as f32;
            out.push(view! { <div class="card-spacer" style=format!("height:{rest:.2}px;") /> }.into_any());
        }
        return out;
    }

    // Reactive to the measure pass: resident-row spacer sums use exact heights.
    let heights_map = m.card_heights.get();

    let n = rows.len();
    // Same window range the keyed [`leptos::For`] uses — full column while dragging from this one, or initial screenful until first recompute.
    let end: usize = if dragging_from(&m, &rows) {
        n
    } else {
        m.card_windows
            .get()
            .get(&lid)
            .cloned()
            .map(|w| w.end.clamp(0, n))
            .unwrap_or_else(|| {
                // Fallback: same dynamic initial count as card_window_items (grid-aware).
                let view_h = current_cards_scroller(lid).map(|s| s.client_height() as f32).unwrap_or(700.0);
                (((view_h / card_est_height(&m, lid) * 1.5).ceil().max(CARD_WINDOW_INITIAL_ROWS as f32)) as usize).min(n)
            })
    };

    // Focused lists render a K-column grid, so each unmounted task only reserves CARD_EST_HEIGHT/K.
    let cols = focused_grid_columns(&m, lid) as f32;
    let est = list_card_est_tracked(&m, lid);
    let est_h = est / cols;
    let below_h: f32 = (end..n)
        .map(|i| *heights_map.get(&rows[i].0).unwrap_or(&est) / cols)
        .sum();
    if below_h > 1.5 {
        out.push(
            view! { <div class="card-spacer" style=format!("height:{below_h:.2}px;") /> }
                .into_any(),
        );
    }

    let tail_from = (start + loaded).max(0) as usize;
    let tail_est = if crate::app::rows_positional_tracked(m, lid) && list_total > start + loaded {
        range_height_tracked(&m, lid, tail_from, list_total as usize, est) / cols
    } else {
        0.0
    };
    if tail_est > 1.5 {
        // `list_scroll_positions` changes for wheel, keyboard and custom-thumb
        // scrolling. Reading it here makes the bounded skeleton window follow
        // the viewport even when the real card window remains at the same edge.
        let scroll_top = m
            .list_scroll_positions
            .get()
            .get(&lid)
            .copied()
            .or_else(|| current_cards_scroller(lid).map(|scroller| scroller.scroll_top() as f32))
            .unwrap_or(0.0);
        let view_h = current_cards_scroller(lid)
            .map(|scroller| scroller.client_height().max(1) as f32)
            .unwrap_or(CARD_EST_HEIGHT * 4.0);
        let tail_start = range_height_tracked(&m, lid, 0, start.max(0) as usize, est) / cols
            + rows
                .iter()
                .map(|row| *heights_map.get(&row.0).unwrap_or(&est) / cols)
                .sum::<f32>();
        let skeleton_style = skeleton_slot_style(est, cols as usize);
        let (leading, preview_rows, trailing) =
            tail_preview_window(tail_start, tail_est, scroll_top, view_h, est_h);
        if leading > 1.5 {
            out.push(
                view! { <div class="card-spacer" style=format!("height:{leading:.2}px;") /> }
                    .into_any(),
            );
        }
        for _ in 0..preview_rows {
            out.push(
                view! {
                    <div class="card card-skeleton card-tail-preview" style=skeleton_style.clone() aria-hidden="true">
                        <div class="sk-line" />
                        <div class="sk-line" />
                        <div class="sk-line sk-short" />
                    </div>
                }
                .into_any(),
            );
        }
        if trailing > 1.5 {
            out.push(
                view! { <div class="card-spacer" style=format!("height:{trailing:.2}px;") /> }
                    .into_any(),
            );
        }
    }

    out
}

/// A direct page jump keeps the previous bounded page in flow until the new
/// page arrives. Show placeholders in a viewport overlay so loading remains
/// visible without mutating scrollHeight or pulling another task page into RAM.
pub(super) fn list_jump_loading_overlay(m: AppModel, lid: i64) -> AnyView {
    let jumping = m
        .list_state
        .get()
        .get(&lid)
        .is_some_and(|state| state.loading && state.pending_start.is_some());
    if !jumping {
        return view! {}.into_any();
    }
    view! {
        <div class="card-loading-overlay" aria-hidden="true">
            {(0..7).map(|_| view! {
                <div class="card card-skeleton">
                    <div class="sk-line" />
                    <div class="sk-line" />
                    <div class="sk-line sk-short" />
                </div>
            }).collect_view()}
        </div>
    }
    .into_any()
}
