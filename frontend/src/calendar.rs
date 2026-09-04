//! Monthly calendar area (parity with Unity's `UR_TkCalendarViewPanel`): a 7-column
//! month grid showing every card whose start date or due date falls in the visible
//! month, as chips. Data comes from `ipc::calendar_tasks(from, to)`; dates are UTC
//! ISO-8601 strings compared lexicographically by the backend.

use leptos::prelude::*;
use lucide_leptos::{CalendarDays, ChevronLeft, ChevronRight};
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
    is_due: bool,
    name: String,
    /// "Board / List" — the card's home, shown in the tooltip.
    loc: String,
    done: bool,
    color: Option<String>,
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

fn chip_from(t: &CalendarTask, is_due: bool) -> Chip {
    let loc = if t.board_name.is_empty() || t.list_name.is_empty() {
        [t.board_name.clone(), t.list_name.clone()].into_iter().find(|s| !s.is_empty()).unwrap_or_default()
    } else {
        format!("{}/{}", t.board_name, t.list_name)
    };
    Chip { is_due, name: t.name.clone(), loc, done: t.done, color: if t.has_color { t.color.clone() } else { None } }
}

/// Main area to the right of the sidebar (calendar tab).
pub fn CalendarArea(m: AppModel) -> impl IntoView {
    let (month, set_month) = signal::<Month>(Month::today());
    let (tasks, set_tasks) = signal::<Vec<CalendarTask>>(Vec::new());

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
                    <p>Cards starting or due in this month</p>
                </div>
                <div class="cal-summary" aria-label="Calendar summary">
                    <span><strong>{move || tasks.get().len().to_string()}</strong>" date markers"</span>
                    <span><strong>{move || tasks.get().iter().filter(|task| task.has_due_date && !task.done).count().to_string()}</strong>" open due"</span>
                    <span><i class="cal-legend start"></i>" starts"</span>
                    <span><i class="cal-legend due"></i>" due"</span>
                </div>
                <div class="cal-nav">
                    <button class="icon-btn" title="Previous month" aria-label="Previous month" on:click=move |_| goto(m, month.get().shift(-1), set_month, set_tasks)><ChevronLeft size=18 /></button>
                    <button class="btn quiet" type="button" on:click=move |_| goto(m, Month::today(), set_month, set_tasks)>Today</button>
                    <button class="icon-btn" title="Next month" aria-label="Next month" on:click=move |_| goto(m, month.get().shift(1), set_month, set_tasks)><ChevronRight size=18 /></button>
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
                    let mut chips: Vec<Chip> = ts.iter().filter_map(|t| {
                        if t.has_start_date && t.start_datetime.as_deref().map_or(false, |iso| iso.chars().take(10).collect::<String>() == key) {
                            return Some(chip_from(t, false));
                        }
                        if t.has_due_date && t.due_datetime.as_deref().map_or(false, |iso| iso.chars().take(10).collect::<String>() == key) {
                            return Some(chip_from(t, true));
                        }
                        None
                    }).collect();
                    chips.sort_by(|a, b| a.name.cmp(&b.name).then(a.is_due.cmp(&b.is_due)));
                    cells.push(Some(DayCell { day, is_today: day == today_day, chips }));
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
        if c.is_due { "cal-chip due" } else { "cal-chip start" },
        if c.done { " done" } else { "" }
    );
    let title = format!("{} — {}", if c.is_due { "due" } else { "start" }, c.loc);
    view! {
        <span class=cls title=title style=format!("--chip-color:{};", c.color.clone().unwrap_or_else(|| "#69d5e7".into()))>
            {if c.done { "✓ ".to_string() } else { String::new() }}{c.name.clone()}
        </span>
    }
}
