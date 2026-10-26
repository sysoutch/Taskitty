//! Month/year grid chip capacity, measuring and chip drag-to-reschedule.

use super::*;

/// Number of cards with at least one enabled date field inside one month — the
/// year view's month cells show this per month (distinct cards, not chip count:
/// a card with start and due in the same month counts once). Recurrence
/// occurrences (task 85) are counted as their base card, so a recurring card
/// with several occurrence rows in one month still counts once. Milestone rows
/// (task 84) count whenever their due date falls in the month — they always draw
/// a chip there, independent of the filter toggles.
pub(super) fn month_chip_count(
    tasks: &[CalendarTask],
    filter: &CalendarDateFilter,
    year: u32,
    mon: u32,
) -> usize {
    let prefix = format!("{year:04}-{mon:02}");
    let mut ids = HashSet::new();
    for t in tasks.iter().filter(|t| {
        (t.is_milestone
            && t.due_datetime
                .as_deref()
                .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.start
                && t.has_start_date
                && t.start_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.due
                && t.has_due_date
                && t.due_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.added
                && t.added_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.finished
                && t.done_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.released
                && t.released_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
    }) {
        ids.insert(t.id); // base card and its occurrence rows share the id → counted once
    }
    ids.len()
}

/// Distinct cards with at least one *enabled* date field inside calendar year `year` —
/// drives the per-year count badge in the decade view (task 170). Same rules as
/// [`month_chip_count`]: a card counts once no matter how many of its dates fall in the
/// year, disabled fields contribute nothing, and milestone rows count whenever their
/// due date falls in the year.
pub(super) fn year_chip_count(tasks: &[CalendarTask], filter: &CalendarDateFilter, year: u32) -> usize {
    let prefix = format!("{year:04}");
    let mut ids = HashSet::new();
    for t in tasks.iter().filter(|t| {
        (t.is_milestone
            && t.due_datetime
                .as_deref()
                .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.start
                && t.has_start_date
                && t.start_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.due
                && t.has_due_date
                && t.due_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.added
                && t.added_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.finished
                && t.done_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
            || (filter.released
                && t.released_datetime
                    .as_deref()
                    .is_some_and(|v| v.starts_with(&prefix)))
    }) {
        ids.insert(t.id); // base card and its occurrence rows share the id → counted once
    }
    ids.len()
}

/// Fallback cap used until the grid's real capacity is measured by
/// `measure_cell_capacity` (the with-more estimate starts one below it).
pub(super) const DEFAULT_MAX_CHIPS: usize = 3;

/// Gap between chips inside `.cal-chips`, in px — must match the SCSS.
pub(super) const CHIP_GAP_PX: f32 = 3.0;

/// How many chips a day cell renders and how many are hidden behind its
/// "More Tasks..." line. `max_full` is how many fit when no overflow line is
/// needed, `max_with_more` how many fit alongside it (both measured from the
/// rendered grid). Cells never render more than fits, so every row keeps the
/// same height and chip areas never need a scrollbar.
pub(super) fn chip_visibility(total: usize, max_full: usize, max_with_more: usize) -> (usize, Option<usize>) {
    let shown = if total <= max_full {
        total
    } else {
        max_with_more.min(total).max(1)
    };
    let hidden = total.saturating_sub(shown);
    (shown, if hidden > 0 { Some(hidden) } else { None })
}

/// Measures how many chips fit in one day cell's chip area and stores the result
/// in `set_max` as `(max_full, max_with_more)`. All cells share the same row
/// height (the grid stretches its rows to fill the panel), so a single
/// measurement covers the whole grid. Runs when the calendar mounts and again on
/// every window resize — taller rows fit more chips; if the layout is not ready
/// yet (zero height) the defaults stay in place, and `overflow: hidden` on
/// `.cal-chips` keeps every cell uniform either way.
pub(super) fn measure_cell_capacity(grid: &web_sys::HtmlDivElement, set_max: WriteSignal<(usize, usize)>) {
    // The first `.cal-chips` container is `flex: 1`, so its client height is the
    // full area available for chips regardless of how many are rendered.
    let Some(container) = grid
        .query_selector_all(".cal-chips")
        .ok()
        .and_then(|list| list.item(0))
        .and_then(|el| el.dyn_ref::<web_sys::HtmlElement>().cloned())
    else {
        return;
    };
    let avail = container.client_height() as f32;
    if avail <= 0.0 {
        return;
    } // not laid out yet — keep the defaults
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    // Probe one chip's and one overflow line's rendered heights with throwaway
    // elements using the real `.cal-chip` / `.cal-more` styles, then remove them.
    let probe_chip = match document
        .create_element("span")
        .ok()
        .and_then(|el| el.dyn_ref::<web_sys::HtmlElement>().cloned())
    {
        Some(el) => el,
        None => return,
    };
    probe_chip.set_class_name("cal-chip");
    probe_chip.set_text_content(Some("probe"));
    let probe_more = match document
        .create_element("span")
        .ok()
        .and_then(|el| el.dyn_ref::<web_sys::HtmlElement>().cloned())
    {
        Some(el) => el,
        None => return,
    };
    probe_more.set_class_name("cal-more");
    probe_more.set_text_content(Some("+1 More Tasks..."));
    if container.append_child(&probe_chip).is_err() || container.append_child(&probe_more).is_err()
    {
        return;
    }
    let chip_line = probe_chip.offset_height() as f32 + CHIP_GAP_PX;
    let more_line = probe_more.offset_height() as f32 + 5.0; // plus the cell's flex gap
    let _ = container.remove_child(&probe_chip);
    let _ = container.remove_child(&probe_more);
    if chip_line <= 0.0 {
        return;
    }
    // n chips occupy `n * chip_line - CHIP_GAP_PX` px; with the overflow line add more_line.
    let max_full = ((avail + CHIP_GAP_PX) / chip_line).floor().max(1.0) as usize;
    let max_with_more = (((avail - more_line) + CHIP_GAP_PX) / chip_line)
        .floor()
        .clamp(1.0, max_full as f32) as usize;
    set_max.set((max_full, max_with_more));
}

/// Re-measures chip capacity from the currently mounted month grid (if any).
/// The week panel shares the `cal-month-panel` class, so it is excluded — only
/// the plain month grid is measured, matching the original on-load behavior.
pub(super) fn remeasure_month_grid(set_max: WriteSignal<(usize, usize)>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Some(document) = window.document() else {
        return;
    };
    let Ok(list) = document.query_selector_all(".cal-month-panel:not(.cal-week-panel) .cal-grid")
    else {
        return;
    };
    let Some(grid) = list
        .item(0)
        .and_then(|el| el.dyn_ref::<web_sys::HtmlDivElement>().cloned())
    else {
        return;
    };
    measure_cell_capacity(&grid, set_max);
}

/// Schedules `remeasure_month_grid` for the next animation frame. The DOM is
/// patched only after this render's reactive flush completes, so measuring
/// synchronously during a grid render would see stale or zero layout; by the
/// time the frame callback runs the cells are laid out (and if they are not,
/// `measure_cell_capacity` bails early and keeps the defaults).
pub(super) fn schedule_grid_remeasure(set_max: WriteSignal<(usize, usize)>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    // The closure must stay alive until the frame fires — forget it (a one-shot
    // that consumes itself when invoked).
    let frame = Closure::once(move |_ts: f64| remeasure_month_grid(set_max));
    let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
    frame.forget();
}

/// Toggles a day cell's expanded state: all chips visible instead of the capped
/// list with its "More Tasks..." line (and back again).
/// A chip gesture that has not yet crossed the movement threshold — it may still
/// be a plain click, which must keep opening the editor instead of rescheduling.
#[derive(Clone)]
pub(super) struct PendingDrag {
    pub(super) task_id: i64,
    pub(super) kind: ChipKind,
    pub(super) name: String,
    pub(super) date_iso: String,
    pub(super) start_x: f32,
    pub(super) start_y: f32,
}

/// A chip drag in progress (past the movement threshold): which card and date
/// field is being moved. Only start/due chips are draggable — historical
/// timestamps stay read-only.
#[derive(Clone)]
pub(super) struct ChipDrag {
    pub(super) task_id: i64,
    pub(super) kind: ChipKind,
    pub(super) name: String,
    /// The chip's current ISO value; its time-of-day survives the move.
    pub(super) date_iso: String,
}

/// Pointer travel (px) before a chip gesture counts as a drag; smaller movements
/// stay clicks and open the editor.
pub(super) const DRAG_THRESHOLD: f32 = 4.0;

/// Splices a new UTC day (`YYYY-MM-DD`) into an ISO timestamp, keeping its
/// time-of-day so a card dragged from Monday 17:00 lands on Friday 17:00.
pub(super) fn move_iso_to_day(iso: &str, day_key: &str) -> String {
    if iso.len() >= 11 && iso.as_bytes()[10] == b'T' {
        format!("{day_key}{}", &iso[10..])
    } else {
        format!("{day_key}T09:00:00.000Z")
    }
}

/// The `data-day` key of the grid cell under (x, y), or None when the pointer is
/// off-grid. Pointer capture retargets events to the chip being dragged, so the
/// visual hit-test must use coordinates rather than the event target.
pub(super) fn day_key_at(x: f32, y: f32) -> Option<String> {
    let document = web_sys::window()?.document()?;
    let mut el = document.element_from_point(x, y)?;
    loop {
        if el.class_list().contains("cal-cell") {
            return el.get_attribute("data-day");
        }
        match el.parent_element() {
            Some(parent) => el = parent,
            None => return None,
        }
    }
}

/// Moves the `.drop-target` highlight onto the day cell for `key`; an empty key
/// clears it. Done imperatively so a hover change never re-renders the whole grid.
pub(super) fn set_drop_highlight(key: &str) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    if let Ok(current) = document.query_selector_all(".cal-cell.drop-target") {
        for i in 0..current.length() {
            if let Some(el) = current
                .get(i)
                .and_then(|n| n.dyn_ref::<web_sys::Element>().cloned())
            {
                // web-sys generates the variadic IDL `remove(...)` as taking an Array.
                let _ =
                    el.class_list()
                        .remove(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(
                            "drop-target",
                        )));
            }
        }
    }
    if key.is_empty() {
        return;
    }
    if let Ok(Some(el)) = document.query_selector(&format!(".cal-cell[data-day=\"{key}\"]")) {
        // web-sys generates the variadic IDL `add(...)` as taking an Array.
        let _ = el
            .class_list()
            .add(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(
                "drop-target",
            )));
    }
}

/// Ends a chip drag: when the pointer is over a day cell, move that card's start
/// or due date to that day (time-of-day preserved), then refetch the visible
/// range so the chips re-render. Dropping off-grid changes nothing.
pub(super) fn finish_chip_drag(
    m: AppModel,
    ev: &web_sys::PointerEvent,
    chip_drag: ReadSignal<Option<ChipDrag>>,
    set_chip_drag: WriteSignal<Option<ChipDrag>>,
    hover_day: RwSignal<String>,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    let Some(drag) = chip_drag.get() else {
        return;
    };
    let target = day_key_at(ev.client_x() as f32, ev.client_y() as f32).unwrap_or_default();
    set_chip_drag.set(None);
    hover_day.set(String::new());
    set_drop_highlight(""); // the grid re-renders after the refetch anyway
    if target.is_empty() {
        return;
    } // dropped off-grid: no change
    if drag.date_iso.len() >= 10 && &drag.date_iso[..10] == target {
        return;
    } // dropped on its own day: no change
    leptos::task::spawn_local(async move {
        let field = match drag.kind {
            ChipKind::Start => "start",
            _ => "due",
        };
        let value = move_iso_to_day(&drag.date_iso, &target);
        match crate::ipc::set_card_date(drag.task_id, field, value).await {
            Ok(()) => {
                set_status(
                    m,
                    format!(
                        "Moved \"{}\" {} to {}",
                        drag.name,
                        drag.kind.label(),
                        target
                    ),
                );
                let (from, to) = match view_mode.get() {
                    CalView::Day => day.get().range(),
                    CalView::Week => week.get().range(),
                    CalView::Month => month.get().range(),
                    CalView::Year => year.get().range(),
                    CalView::Decade => decade.get().range(),
                };
                fetch_range(m, from, to, &scope_filter.get(), set_tasks).await;
            }
            Err(e) => set_status(m, format!("could not reschedule card: {e}")),
        }
    });
}

/// Clicking a day cell in the month/week view opens that day's Day view (task 152).
/// Delegates from the grid container so `DayCellView` stays view-agnostic: chip clicks and
/// "More Tasks..." row clicks keep their own behavior, other-month cells carry no
/// `data-day` key, and a click trailing a chip drag is swallowed by `suppress_click`,
/// exactly like in ChipView.
pub(super) fn open_day_from_grid(
    ev: &web_sys::MouseEvent,
    suppress_click: RwSignal<bool>,
    m: AppModel,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_day: WriteSignal<Day>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    if suppress_click.get() {
        suppress_click.set(false);
        return;
    } // this click ended a chip drag
    let Some(target) = ev
        .target()
        .and_then(|t| t.dyn_ref::<web_sys::Element>().cloned())
    else {
        return;
    };
    if matches!(target.closest(".cal-chip, .cal-more"), Ok(Some(_))) {
        return;
    } // chips and the overflow row keep their own clicks
    let Ok(Some(cell)) = target.closest(".cal-cell[data-day]") else {
        return;
    };
    let Some(key) = cell.get_attribute("data-day") else {
        return;
    };
    let Some(d) = Day::from_key(&key) else { return };
    jump_to_day(
        m,
        d,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        scope_filter,
        set_day,
        set_tasks,
    );
}
