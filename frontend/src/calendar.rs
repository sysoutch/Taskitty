//! Monthly calendar area (parity with Unity's `UR_TkCalendarViewPanel`): a 7-column
//! month grid showing cards whose enabled date fields fall in the visible month,
//! as chips. The header toggles which of the five card date fields place a chip —
//! added / start / due / done / released (start + due on by default). Data comes
//! from `ipc::calendar_tasks(from, to)`; dates are UTC ISO-8601 strings compared
//! lexicographically by the backend. Clicking a chip opens that card's editor
//! modal (via `app::reopen_editor`, which fetches non-resident cards first).
//! Start/due chips are draggable onto another day to reschedule that date field
//! (the time-of-day is kept); historical timestamps stay read-only.

use std::collections::HashSet;

use leptos::prelude::*;
use lucide_leptos::{CalendarDays, ChevronLeft, ChevronRight};
use serde::{Deserialize, Serialize};
use taskitty_model::CalendarTask;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

use crate::app::{set_status, AppModel};

/// The visible month: `mon` is 1–12 (local calendar convention).
#[derive(Clone, Copy)]
struct Month {
    year: u32,
    mon: u32,
}

impl Month {
    fn today() -> Self {
        let d = js_sys::Date::new_0();
        Self { year: d.get_full_year(), mon: d.get_month() + 1 }
    }

    /// Shift by whole months (negative = past), wrapping across years.
    fn shift(self, delta: i32) -> Self {
        let total = self.year as i64 * 12 + self.mon as i64 - 1 + delta as i64;
        Self { year: total.div_euclid(12) as u32, mon: total.rem_euclid(12) as u32 + 1 }
    }

    fn label(self) -> String {
        const NAMES: [&str; 12] = [
            "January", "February", "March", "April", "May", "June",
            "July", "August", "September", "October", "November", "December",
        ];
        format!("{}, {}", NAMES[(self.mon - 1) as usize], self.year)
    }

    /// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`).
    fn range(self) -> (String, String) {
        let from = format!("{:04}-{:02}-01T00:00:00.000Z", self.year, self.mon);
        let next = self.shift(1);
        let to = format!("{:04}-{:02}-01T00:00:00.000Z", next.year, next.mon);
        (from, to)
    }

    /// Leading blank cells before day 1 in a Monday-first grid.
    fn lead(self) -> usize {
        let d = js_sys::Date::new_with_year_month_day(self.year, self.mon as i32 - 1, 1);
        // JS: 0=Sun..6=Sat → Mon-first offset.
        ((d.get_day() + 6) % 7) as usize
    }

    /// Number of days in the month (day `0` of the next month = last day).
    fn days(self) -> u32 {
        let d = js_sys::Date::new_with_year_month_day(self.year, self.mon as i32, 0);
        d.get_date()
    }

    /// `YYYY-MM-DD` key for one day (matches the first 10 chars of a stored ISO date).
    fn day_key(self, day: u32) -> String {
        format!("{:04}-{:02}-{day:02}", self.year, self.mon)
    }
}

/// One chip drawn on a day cell.
#[derive(Clone)]
struct Chip {
    /// The card's task id — clicking the chip opens its editor modal.
    id: i64,
    kind: ChipKind,
    name: String,
    /// "Board / List" — the card's home, shown in the tooltip.
    loc: String,
    done: bool,
    /// ISO value of the date field this chip represents ("" for fields without a
    /// stored timestamp) — keeps the time-of-day when drag-rescheduling.
    date: String,
}

/// Which date field places a chip on the grid (calendar date-field filter).
#[derive(Clone, Copy, Debug, PartialEq)]
enum ChipKind { Start, Due, Added, Finished, Released }

impl ChipKind {
    /// Tooltip/legend label.
    fn label(self) -> &'static str {
        match self {
            ChipKind::Start => "start",
            ChipKind::Due => "due",
            ChipKind::Added => "added",
            ChipKind::Finished => "done",
            ChipKind::Released => "released",
        }
    }

    /// Fixed chip color per date field — the same palette as the legend
    /// swatches in `_visual-polish.scss`, so a chip always reads as its date
    /// type (not the card's own color).
    fn color(self) -> &'static str {
        match self {
            ChipKind::Start => "#62a8ff",
            ChipKind::Due => "#f4bc5b",
            ChipKind::Added => "#69d5e7",
            ChipKind::Finished => "#7ed957",
            ChipKind::Released => "#ff8fa3",
        }
    }

    /// CSS classes for the chip (the card-completed `done` state is separate).
    fn classes(self) -> &'static str {
        match self {
            ChipKind::Start => "cal-chip start",
            ChipKind::Due => "cal-chip due",
            ChipKind::Added => "cal-chip added",
            ChipKind::Finished => "cal-chip finished",
            ChipKind::Released => "cal-chip released",
        }
    }

    /// Stable order for sorting chips within a day.
    fn order(self) -> u8 {
        match self {
            ChipKind::Start => 0,
            ChipKind::Due => 1,
            ChipKind::Added => 2,
            ChipKind::Finished => 3,
            ChipKind::Released => 4,
        }
    }
}

/// Which date fields place a card on the calendar grid. Start and due are on by
/// default (the original behavior); added is off because every card carries an
/// added datetime; done/released are opt-in extras. Persisted per browser.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct CalendarDateFilter {
    added: bool,
    start: bool,
    due: bool,
    finished: bool,
    released: bool,
}

impl Default for CalendarDateFilter {
    fn default() -> Self { Self { added: false, start: true, due: true, finished: false, released: false } }
}

const DATE_FILTER_KEY: &str = "taskitty.calendar-date-filter";

fn load_date_filter() -> CalendarDateFilter {
    web_sys::window().and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(DATE_FILTER_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default()
}

fn save_date_filter(filter: &CalendarDateFilter) {
    if let (Some(window), Ok(json)) = (web_sys::window(), serde_json::to_string(filter)) {
        if let Ok(Some(storage)) = window.local_storage() { let _ = storage.set_item(DATE_FILTER_KEY, &json); }
    }
}

/// True when `iso`'s UTC day equals the grid cell's `YYYY-MM-DD` key.
fn on_day(iso: Option<&str>, key: &str) -> bool {
    iso.map_or(false, |value| value.chars().take(10).collect::<String>() == key)
}

/// Legend swatches for the enabled date fields (in display order).
fn legend_items(d: CalendarDateFilter) -> Vec<AnyView> {
    let mut items = vec![];
    if d.start { items.push(view! { <span><i class="cal-legend start"></i>"starts"</span> }.into_any()); }
    if d.due { items.push(view! { <span><i class="cal-legend due"></i>"due"</span> }.into_any()); }
    if d.added { items.push(view! { <span><i class="cal-legend added"></i>"added"</span> }.into_any()); }
    if d.finished { items.push(view! { <span><i class="cal-legend finished"></i>"done"</span> }.into_any()); }
    if d.released { items.push(view! { <span><i class="cal-legend released"></i>"released"</span> }.into_any()); }
    items
}

/// One populated day cell of the grid.
#[derive(Clone)]
struct DayCell {
    day: u32,
    is_today: bool,
    chips: Vec<Chip>,
    /// `YYYY-MM-DD` key — exposed as `data-day` for drag hit-testing.
    key: String,
}

async fn fetch_month(m: AppModel, month: Month, set_tasks: WriteSignal<Vec<CalendarTask>>) {
    let (from, to) = month.range();
    match crate::ipc::calendar_tasks(from, to).await {
        Ok(v) => set_tasks.set(v),
        Err(e) => set_status(m, format!("failed to load calendar: {e}")),
    }
}

fn chip_from(t: &CalendarTask, kind: ChipKind) -> Chip {
    let loc = if t.board_name.is_empty() || t.list_name.is_empty() {
        [t.board_name.clone(), t.list_name.clone()].into_iter().find(|s| !s.is_empty()).unwrap_or_default()
    } else {
        format!("{}/{}", t.board_name, t.list_name)
    };
    let date = match kind {
        ChipKind::Start => t.start_datetime.clone().unwrap_or_default(),
        ChipKind::Due => t.due_datetime.clone().unwrap_or_default(),
        _ => String::new(), // historical fields are not drag-reschedulable
    };
    Chip { id: t.id, kind, name: t.name.clone(), loc, done: t.done, date }
}

/// Chips for one grid day (`key` = `YYYY-MM-DD`): every enabled date field of
/// every task that falls on that day. A card with several enabled dates in the
/// month therefore contributes one chip per matching field — start and due on
/// different days land in their respective cells.
fn chips_for_day(tasks: &[CalendarTask], filter: &CalendarDateFilter, key: &str) -> Vec<Chip> {
    let mut chips = vec![];
    for t in tasks {
        if filter.start && t.has_start_date && on_day(t.start_datetime.as_deref(), key) { chips.push(chip_from(t, ChipKind::Start)); }
        if filter.due && t.has_due_date && on_day(t.due_datetime.as_deref(), key) { chips.push(chip_from(t, ChipKind::Due)); }
        if filter.added && on_day(t.added_datetime.as_deref(), key) { chips.push(chip_from(t, ChipKind::Added)); }
        if filter.finished && on_day(t.done_datetime.as_deref(), key) { chips.push(chip_from(t, ChipKind::Finished)); }
        if filter.released && on_day(t.released_datetime.as_deref(), key) { chips.push(chip_from(t, ChipKind::Released)); }
    }
    chips.sort_by(|a, b| a.name.cmp(&b.name).then(a.kind.order().cmp(&b.kind.order())));
    chips
}

/// Fallback cap used until the grid's real capacity is measured by
/// `measure_cell_capacity` (the with-more estimate starts one below it).
const DEFAULT_MAX_CHIPS: usize = 3;

/// Gap between chips inside `.cal-chips`, in px — must match the SCSS.
const CHIP_GAP_PX: f32 = 3.0;

/// How many chips a day cell renders and how many are hidden behind its
/// "More Tasks..." line. `max_full` is how many fit when no overflow line is
/// needed, `max_with_more` how many fit alongside it (both measured from the
/// rendered grid). Cells never render more than fits, so every row keeps the
/// same height and chip areas never need a scrollbar.
fn chip_visibility(total: usize, max_full: usize, max_with_more: usize) -> (usize, Option<usize>) {
    let shown = if total <= max_full { total } else { max_with_more.min(total).max(1) };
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
fn measure_cell_capacity(grid: &web_sys::HtmlDivElement, set_max: WriteSignal<(usize, usize)>) {
    // The first `.cal-chips` container is `flex: 1`, so its client height is the
    // full area available for chips regardless of how many are rendered.
    let Some(container) = grid.query_selector_all(".cal-chips").ok()
        .and_then(|list| list.item(0))
        .and_then(|el| el.dyn_ref::<web_sys::HtmlElement>().cloned()) else { return };
    let avail = container.client_height() as f32;
    if avail <= 0.0 { return; } // not laid out yet — keep the defaults
    let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
    // Probe one chip's and one overflow line's rendered heights with throwaway
    // elements using the real `.cal-chip` / `.cal-more` styles, then remove them.
    let probe_chip = match document.create_element("span").ok()
        .and_then(|el| el.dyn_ref::<web_sys::HtmlElement>().cloned()) { Some(el) => el, None => return };
    probe_chip.set_class_name("cal-chip");
    probe_chip.set_text_content(Some("probe"));
    let probe_more = match document.create_element("span").ok()
        .and_then(|el| el.dyn_ref::<web_sys::HtmlElement>().cloned()) { Some(el) => el, None => return };
    probe_more.set_class_name("cal-more");
    probe_more.set_text_content(Some("+1 More Tasks..."));
    if container.append_child(&probe_chip).is_err() || container.append_child(&probe_more).is_err() { return; }
    let chip_line = probe_chip.offset_height() as f32 + CHIP_GAP_PX;
    let more_line = probe_more.offset_height() as f32 + 5.0; // plus the cell's flex gap
    let _ = container.remove_child(&probe_chip);
    let _ = container.remove_child(&probe_more);
    if chip_line <= 0.0 { return; }
    // n chips occupy `n * chip_line - CHIP_GAP_PX` px; with the overflow line add more_line.
    let max_full = ((avail + CHIP_GAP_PX) / chip_line).floor().max(1.0) as usize;
    let max_with_more = (((avail - more_line) + CHIP_GAP_PX) / chip_line).floor().clamp(1.0, max_full as f32) as usize;
    set_max.set((max_full, max_with_more));
}

/// Toggles a day cell's expanded state: all chips visible instead of the capped
/// list with its "More Tasks..." line (and back again).
fn toggle_day_expansion(key: &str, expanded_days: &RwSignal<HashSet<String>>) {
    expanded_days.update(|set| { if set.contains(key) { set.remove(key); } else { set.insert(key.to_string()); } });
}

/// A chip gesture that has not yet crossed the movement threshold — it may still
/// be a plain click, which must keep opening the editor instead of rescheduling.
#[derive(Clone)]
struct PendingDrag {
    task_id: i64,
    kind: ChipKind,
    name: String,
    date_iso: String,
    start_x: f32,
    start_y: f32,
}

/// A chip drag in progress (past the movement threshold): which card and date
/// field is being moved. Only start/due chips are draggable — historical
/// timestamps stay read-only.
#[derive(Clone)]
struct ChipDrag {
    task_id: i64,
    kind: ChipKind,
    name: String,
    /// The chip's current ISO value; its time-of-day survives the move.
    date_iso: String,
}

/// Pointer travel (px) before a chip gesture counts as a drag; smaller movements
/// stay clicks and open the editor.
const DRAG_THRESHOLD: f32 = 4.0;

/// Splices a new UTC day (`YYYY-MM-DD`) into an ISO timestamp, keeping its
/// time-of-day so a card dragged from Monday 17:00 lands on Friday 17:00.
fn move_iso_to_day(iso: &str, day_key: &str) -> String {
    if iso.len() >= 11 && iso.as_bytes()[10] == b'T' { format!("{day_key}{}", &iso[10..]) } else { format!("{day_key}T09:00:00.000Z") }
}

/// The `data-day` key of the grid cell under (x, y), or None when the pointer is
/// off-grid. Pointer capture retargets events to the chip being dragged, so the
/// visual hit-test must use coordinates rather than the event target.
fn day_key_at(x: f32, y: f32) -> Option<String> {
    let document = web_sys::window()?.document()?;
    let mut el = document.element_from_point(x, y)?;
    loop {
        if el.class_list().contains("cal-cell") { return el.get_attribute("data-day"); }
        match el.parent_element() { Some(parent) => el = parent, None => return None }
    }
}

/// Moves the `.drop-target` highlight onto the day cell for `key`; an empty key
/// clears it. Done imperatively so a hover change never re-renders the whole grid.
fn set_drop_highlight(key: &str) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
    if let Ok(current) = document.query_selector_all(".cal-cell.drop-target") {
        for i in 0..current.length() {
            if let Some(el) = current.get(i).and_then(|n| n.dyn_ref::<web_sys::Element>().cloned()) {
                // web-sys generates the variadic IDL `remove(...)` as taking an Array.
                let _ = el.class_list().remove(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str("drop-target")));
            }
        }
    }
    if key.is_empty() { return; }
    if let Ok(Some(el)) = document.query_selector(&format!(".cal-cell[data-day=\"{key}\"]")) {
        // web-sys generates the variadic IDL `add(...)` as taking an Array.
        let _ = el.class_list().add(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str("drop-target")));
    }
}

/// Ends a chip drag: when the pointer is over a day cell, move that card's start
/// or due date to that day (time-of-day preserved), then refetch the month so the
/// chips re-render. Dropping off-grid changes nothing.
fn finish_chip_drag(
    m: AppModel, ev: &web_sys::PointerEvent,
    chip_drag: ReadSignal<Option<ChipDrag>>, set_chip_drag: WriteSignal<Option<ChipDrag>>,
    hover_day: RwSignal<String>, month: ReadSignal<Month>, set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    let Some(drag) = chip_drag.get() else { return; };
    let target = day_key_at(ev.client_x() as f32, ev.client_y() as f32).unwrap_or_default();
    set_chip_drag.set(None);
    hover_day.set(String::new());
    set_drop_highlight(""); // the grid re-renders after the refetch anyway
    if target.is_empty() { return; } // dropped off-grid: no change
    if drag.date_iso.len() >= 10 && &drag.date_iso[..10] == target { return; } // dropped on its own day: no change
    leptos::task::spawn_local(async move {
        let field = match drag.kind { ChipKind::Start => "start", _ => "due" };
        let value = move_iso_to_day(&drag.date_iso, &target);
        match crate::ipc::set_card_date(drag.task_id, field, value).await {
            Ok(()) => { set_status(m, format!("Moved \"{}\" {} to {}", drag.name, drag.kind.label(), target)); fetch_month(m, month.get(), set_tasks).await; }
            Err(e) => set_status(m, format!("could not reschedule card: {e}")),
        }
    });
}

/// Main area to the right of the sidebar (calendar tab).
pub fn CalendarArea(m: AppModel) -> impl IntoView {
    let (month, set_month) = signal::<Month>(Month::today());
    let (tasks, set_tasks) = signal::<Vec<CalendarTask>>(Vec::new());
    let dates = RwSignal::new(load_date_filter());

    // How many chips fit in a day cell as `(max_full, max_with_more)` — measured
    // from the rendered grid on mount; safe defaults until then.
    let (max_chips, set_max_chips) = signal::<(usize, usize)>((DEFAULT_MAX_CHIPS, DEFAULT_MAX_CHIPS.saturating_sub(1)));
    // Day keys whose cell is expanded to show every chip ("More Tasks..." click).
    let expanded_days = RwSignal::new(HashSet::new());
    // The month grid element — its real chip capacity is measured once when it
    // mounts (`on_load` fires with the connected element) and re-measured on
    // every window resize, because rows fill the available height (minmax(0, 1fr))
    // and taller rows fit more chips.
    let grid_ref = NodeRef::new();
    grid_ref.on_load(move |el| {
        measure_cell_capacity(&el, set_max_chips);
        if let Some(window) = web_sys::window() {
            let grid_el = el.clone();
            // Same listener idiom as the app root: wrapped closure is registered
            // on `window` and forgotten (it outlives this view harmlessly — a
            // detached grid measures zero height and bails early).
            let resize_listener = Closure::wrap(Box::new(move |_event: web_sys::Event| {
                measure_cell_capacity(&grid_el, set_max_chips);
            }) as Box<dyn FnMut(_)>);
            let _ = window.add_event_listener_with_callback("resize", resize_listener.as_ref().unchecked_ref());
            resize_listener.forget();
        }
    });

    /// Chip gesture that has not yet crossed the movement threshold (still a click).
    let (pending_drag, set_pending_drag) = signal::<Option<PendingDrag>>(None);
    /// Active chip drag past the threshold (start/due chips only).
    let (chip_drag, set_chip_drag) = signal::<Option<ChipDrag>>(None);
    /// Day cell under the pointer during a chip drag ("YYYY-MM-DD", "" = none).
    let hover_day = RwSignal::new(String::new());
    /// Set when a gesture ends as a drag so its trailing click cannot open the editor.
    let suppress_click = RwSignal::new(false);

    // Initial load for the current month.
    leptos::task::spawn_local(async move { fetch_month(m, month.get(), set_tasks).await });

    /// Navigate to `next` and refetch its cards.
    fn goto(m: AppModel, next: Month, set_month: WriteSignal<Month>, set_tasks: WriteSignal<Vec<CalendarTask>>) {
        set_month.set(next);
        leptos::task::spawn_local(async move { fetch_month(m, next, set_tasks).await });
    }

    view! {
        <main class="board cal"
            on:pointerdown=move |_| suppress_click.set(false) // clear stale suppression from a finished/cancelled gesture
            on:pointermove=move |ev| {
                let x = ev.client_x() as f32;
                let y = ev.client_y() as f32;
                if let Some(pending) = pending_drag.get() {
                    if (x - pending.start_x).abs() > DRAG_THRESHOLD || (y - pending.start_y).abs() > DRAG_THRESHOLD {
                        set_pending_drag.set(None);
                        set_chip_drag.set(Some(ChipDrag { task_id: pending.task_id, kind: pending.kind, name: pending.name.clone(), date_iso: pending.date_iso.clone() }));
                        suppress_click.set(true); // the trailing click must not open the editor
                    }
                }
                if chip_drag.get().is_some() {
                    let key = day_key_at(x, y).unwrap_or_default();
                    if hover_day.get() != key { set_drop_highlight(&key); hover_day.set(key); }
                }
            }
            on:pointerup=move |ev| { set_pending_drag.set(None); finish_chip_drag(m, &ev, chip_drag, set_chip_drag, hover_day, month, set_tasks); }
            on:pointercancel=move |_| { set_pending_drag.set(None); set_chip_drag.set(None); hover_day.set(String::new()); suppress_click.set(false); set_drop_highlight(""); }
        >
            <header class="cal-head">
                <div>
                    <span class="cal-kicker">"MONTHLY PLANNING"</span>
                    <h2>{move || month.get().label()}</h2>
                    <p>"Cards shown by the enabled date fields"</p>
                </div>
                <div class="cal-summary" aria-label="Calendar summary">
                    <span><strong>{move || tasks.get().len().to_string()}</strong>" date markers"</span>
                    <span><strong>{move || tasks.get().iter().filter(|task| task.has_due_date && !task.done).count().to_string()}</strong>" open due"</span>
                    {move || legend_items(dates.get())}
                </div>
                <div class="cal-head-right">
                    <div class="cal-date-filters" aria-label="Date field filters">
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().added
                                on:click=move |_| dates.update(|d| { d.added = !d.added; save_date_filter(d); }) />
                            "Added"
                        </label>
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().start
                                on:click=move |_| dates.update(|d| { d.start = !d.start; save_date_filter(d); }) />
                            "Start"
                        </label>
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().due
                                on:click=move |_| dates.update(|d| { d.due = !d.due; save_date_filter(d); }) />
                            "Due"
                        </label>
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().finished
                                on:click=move |_| dates.update(|d| { d.finished = !d.finished; save_date_filter(d); }) />
                            "Done"
                        </label>
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().released
                                on:click=move |_| dates.update(|d| { d.released = !d.released; save_date_filter(d); }) />
                            "Released"
                        </label>
                    </div>
                    <div class="cal-nav">
                        <button class="icon-btn" title="Previous month" aria-label="Previous month" on:click=move |_| goto(m, month.get().shift(-1), set_month, set_tasks)><ChevronLeft size=18 /></button>
                        <button class="btn quiet" type="button" on:click=move |_| goto(m, Month::today(), set_month, set_tasks)>Today</button>
                        <button class="icon-btn" title="Next month" aria-label="Next month" on:click=move |_| goto(m, month.get().shift(1), set_month, set_tasks)><ChevronRight size=18 /></button>
                    </div>
                </div>
            </header>

            <div class="cal-content">
                <section class="cal-month-panel">
                    <div class="cal-weekdays">{
                        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                            .iter()
                            .map(|d| view! { <span>{(*d).to_string()}</span> })
                            .collect::<Vec<_>>()
                    }</div>

                    <div class="cal-grid" node_ref=grid_ref>{move || {
                let mth = month.get();
                let ts = tasks.get();
                let now = js_sys::Date::new_0();
                let is_this_month = now.get_full_year() == mth.year && now.get_month() + 1 == mth.mon;
                let today_day = if is_this_month { now.get_date() } else { 0 };

                let mut cells: Vec<Option<DayCell>> = vec![None; mth.lead()];
                for day in 1..=mth.days() {
                    let key = mth.day_key(day);
                    let d = dates.get();
                    cells.push(Some(DayCell { day, is_today: day == today_day, chips: chips_for_day(&ts, &d, &key), key }));
                }
                while (cells.len() % 7) != 0 {
                    cells.push(None);
                }

                cells.iter().map(|cell| match cell {
                    None => view! { <div class="cal-cell other"></div> }.into_any(),
                    Some(c) => DayCellView(m.clone(), c, suppress_click, set_pending_drag, max_chips, expanded_days).into_any(),
                }).collect::<Vec<_>>()
                    }}
                    </div>
                </section>
                <aside class="cal-agenda">
                    <header><span>"UPCOMING"</span><strong>"Schedule"</strong></header>
                    {move || {
                        let mut upcoming = tasks.get();
                        upcoming.sort_by_key(|task| task.due_datetime.clone().or(task.start_datetime.clone()).unwrap_or_default());
                        if upcoming.is_empty() {
                            view! { <div class="cal-agenda-empty"><CalendarDays size=34 /><strong>"No cards scheduled"</strong><p>"Add a start or due date to a card and it will appear here."</p></div> }.into_any()
                        } else {
                            view! { <div class="cal-agenda-list">{upcoming.into_iter().take(8).map(|task| { let date = task.due_datetime.clone().or(task.start_datetime.clone()).and_then(|value| value.get(..10).map(str::to_string)).unwrap_or_else(|| "Unscheduled".into()); let color = if task.has_color { task.color.unwrap_or_else(|| "#69d5e7".into()) } else { "#69d5e7".into() }; view! { <article class="cal-agenda-item" style=format!("--agenda-color:{color}")><i></i><div><strong>{task.name}</strong><span>{format!("{} · {}", date, task.board_name)}</span></div></article> }}).collect::<Vec<_>>()}</div> }.into_any()
                        }
                    }}
                </aside>
            </div>
        </main>
    }
}

fn DayCellView(
    m: AppModel, c: &DayCell, suppress_click: RwSignal<bool>, set_pending_drag: WriteSignal<Option<PendingDrag>>,
    max_chips: ReadSignal<(usize, usize)>, expanded_days: RwSignal<HashSet<String>>,
) -> impl IntoView {
    let cls = if c.is_today { "cal-cell today" } else { "cal-cell" };
    // Lift the cell's data so the reactive fragments below can outlive `c`; each
    // fragment moves its own copy of key/chips (the signals are Copy).
    let total = c.chips.len();
    let key_cls = c.key.clone();
    let chips_f = c.chips.clone();
    let key_f = c.key.clone();
    let key_l = c.key.clone();
    view! {
        <div class=move || format!("{}{}", cls, if expanded_days.get().contains(&key_cls) { " expanded" } else { "" }) data-day=c.key.clone()>
            <div class="cal-dayhead"><span class="cal-daynum">{c.day.to_string()}</span>{if total == 0 { None } else { Some(view! { <span class="cal-item-count">{total.to_string()}</span> }) }}</div>
            <div class="cal-chips">
                {move || {
                    // Capped to what fits (measured from the grid) unless this cell
                    // is expanded, in which case every chip renders.
                    let shown = if expanded_days.get().contains(&key_f) {
                        chips_f.len()
                    } else {
                        let (max_full, max_with_more) = max_chips.get();
                        chip_visibility(chips_f.len(), max_full, max_with_more).0
                    };
                    chips_f.iter().take(shown)
                        .map(|chip| ChipView(m.clone(), chip, suppress_click, set_pending_drag).into_any())
                        .collect::<Vec<_>>()
                }}
            </div>
            {move || {
                // Overflow line below the visible chips: "+N More Tasks..." while
                // some are hidden, "Show less" while expanded. It never takes part
                // in chip dragging — it only toggles this cell's expansion. A fresh
                // key clone per render lets each click handler own its copy.
                let line_key = key_l.clone();
                let line: Option<AnyView> = if total == 0 { None } else if expanded_days.get().contains(&key_l) {
                    Some(view! { <span class="cal-more" on:click=move |_| toggle_day_expansion(&line_key, &expanded_days)> "Show less" </span> }.into_any())
                } else {
                    let (max_full, max_with_more) = max_chips.get();
                    chip_visibility(total, max_full, max_with_more).1.map(|hidden| {
                        view! { <span class="cal-more" title=format!("{hidden} more tasks") on:click=move |_| toggle_day_expansion(&line_key, &expanded_days)>{format!("+{hidden} More Tasks...")}</span> }.into_any()
                    })
                };
                line
            }}
        </div>
    }
}

fn ChipView(m: AppModel, c: &Chip, suppress_click: RwSignal<bool>, set_pending_drag: WriteSignal<Option<PendingDrag>>) -> impl IntoView {
    let cls = format!(
        "{}{}",
        c.kind.classes(),
        if c.done { " done" } else { "" }
    );
    let title = format!("{} — {}", c.kind.label(), c.loc);
    // Lift the chip's data out before moving it into the (non-'static) handlers;
    // `reopen_editor` fetches the card if it is not resident in the board graph
    // or detail cache. Only start/due chips are draggable — historical
    // timestamps stay read-only.
    let chip_id = c.id;
    let kind = c.kind;
    let name = c.name.clone();
    let date_iso = c.date.clone();
    let draggable = matches!(kind, ChipKind::Start | ChipKind::Due);
    view! {
        <span class=cls title=title style=format!("--chip-color:{};", c.kind.color())
            on:pointerdown=move |ev| {
                if !draggable || ev.button() != 0 { return; }
                ev.prevent_default(); // no text selection while dragging a chip
                if let Some(el) = ev.target().and_then(|t| t.dyn_ref::<web_sys::Element>().cloned()) {
                    let _ = el.set_pointer_capture(ev.pointer_id()); // keep move/up flowing to this chip even off-grid
                }
                set_pending_drag.set(Some(PendingDrag { task_id: chip_id, kind, name: name.clone(), date_iso: date_iso.clone(), start_x: ev.client_x() as f32, start_y: ev.client_y() as f32 }));
            }
            on:click=move |_| {
                if suppress_click.get() { suppress_click.set(false); return; } // this click ended a drag
                let m2 = m.clone(); leptos::task::spawn_local(async move { crate::app::reopen_editor(m2, chip_id).await });
            }>
            {if c.done { "✓ ".to_string() } else { String::new() }}{c.name.clone()}
        </span>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(name: &str) -> CalendarTask {
        CalendarTask {
            id: 1, board_id: 2, board_name: "Board".into(), list_name: "List".into(),
            name: name.into(), has_color: false, color: None, done: false,
            has_start_date: false, start_datetime: None,
            has_due_date: false, due_datetime: None,
            added_datetime: None, done_datetime: None, released_datetime: None,
        }
    }

    #[test]
    fn several_enabled_dates_produce_chips_on_their_respective_days() {
        let mut t = task("Card A");
        t.has_start_date = true;
        t.start_datetime = Some("2026-09-06T08:00:00.000Z".into());
        t.has_due_date = true;
        t.due_datetime = Some("2026-09-07T17:00:00.000Z".into());
        let filter = CalendarDateFilter::default(); // start + due on

        let day6 = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-06");
        assert_eq!(day6.len(), 1);
        assert_eq!(day6[0].kind, ChipKind::Start);
        assert_eq!(day6[0].name, "Card A");
        assert_eq!(day6[0].id, 1); // chip carries the task id for editor opening

        let day7 = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-07");
        assert_eq!(day7.len(), 1);
        assert_eq!(day7[0].kind, ChipKind::Due);

        // A day with no matching date stays empty.
        assert!(chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-08").is_empty());
    }

    #[test]
    fn disabled_date_fields_contribute_no_chips() {
        let mut t = task("Card B");
        t.has_start_date = true;
        t.start_datetime = Some("2026-09-10T08:00:00.000Z".into());
        t.added_datetime = Some("2026-09-10T09:00:00.000Z".into());

        let mut filter = CalendarDateFilter::default();
        assert_eq!(chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-10").len(), 1); // start only

        filter.added = true;
        let both = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-10");
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].kind, ChipKind::Start); // start sorts before added

        filter.start = false;
        let only_added = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-10");
        assert_eq!(only_added.len(), 1);
        assert_eq!(only_added[0].kind, ChipKind::Added);
    }

    #[test]
    fn same_day_dates_stack_as_multiple_chips() {
        let mut t = task("Card C");
        t.has_start_date = true;
        t.start_datetime = Some("2026-09-12T08:00:00.000Z".into());
        t.has_due_date = true;
        t.due_datetime = Some("2026-09-12T17:00:00.000Z".into());
        let filter = CalendarDateFilter::default();

        let chips = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-12");
        assert_eq!(chips.len(), 2);
        assert_eq!(chips[0].kind, ChipKind::Start);
        assert_eq!(chips[1].kind, ChipKind::Due);
    }

    #[test]
    fn chip_colors_follow_the_date_type() {
        // The palette must stay in sync with the legend swatches in
        // `_visual-polish.scss` (.cal-legend.* rules).
        assert_eq!(ChipKind::Start.color(), "#62a8ff");
        assert_eq!(ChipKind::Due.color(), "#f4bc5b");
        assert_eq!(ChipKind::Added.color(), "#69d5e7");
        assert_eq!(ChipKind::Finished.color(), "#7ed957");
        assert_eq!(ChipKind::Released.color(), "#ff8fa3");
    }

    #[test]
    fn reschedule_splices_the_new_day_and_keeps_the_time() {
        assert_eq!(move_iso_to_day("2026-09-15T17:30:00.000Z", "2026-09-20"), "2026-09-20T17:30:00.000Z");
        assert_eq!(move_iso_to_day("2026-09-15T08:00:00.000Z", "2026-10-01"), "2026-10-01T08:00:00.000Z");
    }

    #[test]
    fn reschedule_falls_back_to_a_default_time_for_malformed_input() {
        assert_eq!(move_iso_to_day("garbage", "2026-09-20"), "2026-09-20T09:00:00.000Z");
    }

    #[test]
    fn chips_carry_the_date_value_for_drag_rescheduling() {
        let mut t = task("Card D");
        t.has_due_date = true;
        t.due_datetime = Some("2026-09-18T17:00:00.000Z".into());
        let filter = CalendarDateFilter::default();

        let chips = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-18");
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].date, "2026-09-18T17:00:00.000Z"); // time-of-day survives a drag

        // Historical fields have no stored value to preserve.
        t.added_datetime = Some("2026-09-18T09:00:00.000Z".into());
        let mut hist_filter = CalendarDateFilter::default();
        hist_filter.due = false;
        hist_filter.added = true;
        let added_chips = chips_for_day(std::slice::from_ref(&t), &hist_filter, "2026-09-18");
        assert_eq!(added_chips[0].date, "");
    }

    #[test]
    fn chip_visibility_caps_overflow_and_counts_hidden() {
        // Everything fits: show all chips, no overflow line.
        assert_eq!(chip_visibility(0, 3, 2), (0, None));
        assert_eq!(chip_visibility(1, 3, 2), (1, None));
        assert_eq!(chip_visibility(3, 3, 2), (3, None));

        // Overflow: cap at the with-more capacity and report the hidden count.
        assert_eq!(chip_visibility(4, 3, 2), (2, Some(2)));
        assert_eq!(chip_visibility(10, 3, 2), (2, Some(8)));

        // Degenerate capacities never hide every chip of a non-empty day.
        assert_eq!(chip_visibility(5, 1, 0), (1, Some(4)));
    }
}
