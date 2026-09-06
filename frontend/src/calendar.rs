//! Monthly calendar area (parity with Unity's `UR_TkCalendarViewPanel`): a 7-column
//! month grid showing cards whose enabled date fields fall in the visible month,
//! as chips. The header toggles which of the five card date fields place a chip —
//! added / start / due / done / released (start + due on by default). Data comes
//! from `ipc::calendar_tasks(from, to)`; dates are UTC ISO-8601 strings compared
//! lexicographically by the backend.

use leptos::prelude::*;
use lucide_leptos::{CalendarDays, ChevronLeft, ChevronRight};
use serde::{Deserialize, Serialize};
use taskitty_model::CalendarTask;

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
    kind: ChipKind,
    name: String,
    /// "Board / List" — the card's home, shown in the tooltip.
    loc: String,
    done: bool,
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
    Chip { kind, name: t.name.clone(), loc, done: t.done }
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

/// Main area to the right of the sidebar (calendar tab).
pub fn CalendarArea(m: AppModel) -> impl IntoView {
    let (month, set_month) = signal::<Month>(Month::today());
    let (tasks, set_tasks) = signal::<Vec<CalendarTask>>(Vec::new());
    let dates = RwSignal::new(load_date_filter());

    // Initial load for the current month.
    leptos::task::spawn_local(async move { fetch_month(m, month.get(), set_tasks).await });

    /// Navigate to `next` and refetch its cards.
    fn goto(m: AppModel, next: Month, set_month: WriteSignal<Month>, set_tasks: WriteSignal<Vec<CalendarTask>>) {
        set_month.set(next);
        leptos::task::spawn_local(async move { fetch_month(m, next, set_tasks).await });
    }

    view! {
        <main class="board cal">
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

                    <div class="cal-grid">{move || {
                let mth = month.get();
                let ts = tasks.get();
                let now = js_sys::Date::new_0();
                let is_this_month = now.get_full_year() == mth.year && now.get_month() + 1 == mth.mon;
                let today_day = if is_this_month { now.get_date() } else { 0 };

                let mut cells: Vec<Option<DayCell>> = vec![None; mth.lead()];
                for day in 1..=mth.days() {
                    let key = mth.day_key(day);
                    let d = dates.get();
                    cells.push(Some(DayCell { day, is_today: day == today_day, chips: chips_for_day(&ts, &d, &key) }));
                }
                while (cells.len() % 7) != 0 {
                    cells.push(None);
                }

                cells.iter().map(|cell| match cell {
                    None => view! { <div class="cal-cell other"></div> }.into_any(),
                    Some(c) => DayCellView(c).into_any(),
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

fn DayCellView(c: &DayCell) -> impl IntoView {
    let cls = if c.is_today { "cal-cell today" } else { "cal-cell" };
    view! {
        <div class=cls.to_string()>
            <div class="cal-dayhead"><span class="cal-daynum">{c.day.to_string()}</span>{if c.chips.is_empty() { None } else { Some(view! { <span class="cal-item-count">{c.chips.len().to_string()}</span> }) }}</div>
            <div class="cal-chips">
                {c.chips.iter().map(|chip| ChipView(chip)).collect::<Vec<_>>()}
            </div>
        </div>
    }
}

fn ChipView(c: &Chip) -> impl IntoView {
    let cls = format!(
        "{}{}",
        c.kind.classes(),
        if c.done { " done" } else { "" }
    );
    let title = format!("{} — {}", c.kind.label(), c.loc);
    view! {
        <span class=cls title=title style=format!("--chip-color:{};", c.kind.color())>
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
}
