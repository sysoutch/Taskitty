//! Calendar area (parity with Unity's `UR_TkCalendarViewPanel`): a 7-column month
//! grid or a single-week row showing cards whose enabled date fields fall in the
//! visible range, as chips. The header toggles which of the five card date fields
//! place a chip — added / start / due / done / released (start + due on by default)
//! and switches between day/week/month/year/decade views; persistent board/tag/member scope
//! filters narrow the fetched cards (any-of within each dimension, AND across).
//! Data comes from `ipc::calendar_tasks(from, to, boardIds, tagIds, memberIds)`;
//! dates are UTC ISO-8601 strings compared lexicographically by the backend.
//! Clicking a chip opens that card's editor modal (via `app::reopen_editor`, which
//! fetches non-resident cards first). Start/due chips are draggable onto another
//! day to reschedule that date field (the time-of-day is kept); historical
//! timestamps stay read-only. Recurring cards additionally render one chip per
//! occurrence inside the visible range (task 85): those carry `is_occurrence`,
//! get an `.occurrence` class, and are never drag-reschedulable — dragging one
//! would rewrite the card's real date field.

use std::collections::HashSet;

use leptos::prelude::*;
use lucide_leptos::{CalendarDays, ChevronLeft, ChevronRight, SlidersHorizontal, X};
use serde::{Deserialize, Serialize};
use taskitty_model::{CalendarTask, Tag};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::app::{set_status, AppModel};

/// Full month names (January..December) shared by the view labels.
const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Short month names (Jan..Dec) shared by the week label and year-view cells.
const MONTH_NAMES_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Full weekday names (Sunday..Saturday) in JS `getDay()` order.
const WEEKDAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// The visible month: `mon` is 1–12 (local calendar convention).
#[derive(Clone, Copy)]
struct Month {
    year: u32,
    mon: u32,
}

impl Month {
    fn today() -> Self {
        let d = js_sys::Date::new_0();
        Self {
            year: d.get_full_year(),
            mon: d.get_month() + 1,
        }
    }

    /// Construct from explicit parts (used when jumping into a month from the year view).
    fn new(year: u32, mon: u32) -> Self {
        Self { year, mon }
    }

    /// Shift by whole months (negative = past), wrapping across years.
    fn shift(self, delta: i32) -> Self {
        let total = self.year as i64 * 12 + self.mon as i64 - 1 + delta as i64;
        Self {
            year: total.div_euclid(12) as u32,
            mon: total.rem_euclid(12) as u32 + 1,
        }
    }

    fn label(self) -> String {
        format!("{}, {}", MONTH_NAMES[(self.mon - 1) as usize], self.year)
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

    /// Complete Monday-first week rows required by this month's day cells.
    fn weeks(self) -> usize {
        month_week_rows(self.lead(), self.days())
    }

    /// `YYYY-MM-DD` key for one day (matches the first 10 chars of a stored ISO date).
    fn day_key(self, day: u32) -> String {
        format!("{:04}-{:02}-{day:02}", self.year, self.mon)
    }
}

/// Grid rows needed for `lead` blank Monday-first cells plus `days` real cells.
/// Kept pure so the browser-derived `Month::lead` calculation is testable on
/// native targets too.
fn month_week_rows(lead: usize, days: u32) -> usize {
    (lead + days as usize + 6) / 7
}

/// The visible week, anchored on its Monday (local calendar convention).
#[derive(Clone, Copy)]
struct Week {
    year: u32,
    mon: u32,
    day: u32,
}

impl Week {
    fn today() -> Self {
        let d = js_sys::Date::new_0();
        // JS: 0=Sun..6=Sat → Monday is `((day + 6) % 7)` days back.
        let back = ((d.get_day() + 6) % 7) as i32;
        let monday = js_sys::Date::new_with_year_month_day(
            d.get_full_year(),
            d.get_month() as i32,
            d.get_date() as i32 - back,
        );
        Self {
            year: monday.get_full_year(),
            mon: monday.get_month() + 1,
            day: monday.get_date(),
        }
    }

    /// Shift by whole weeks (negative = past), rolling across months/years.
    fn shift(self, delta: i32) -> Self {
        let d = js_sys::Date::new_with_year_month_day(
            self.year,
            (self.mon - 1) as i32,
            self.day as i32 + delta * 7,
        );
        Self {
            year: d.get_full_year(),
            mon: d.get_month() + 1,
            day: d.get_date(),
        }
    }

    /// "Sep 8 – Sep 14, 2026" (year repeated only when the week spans two).
    fn label(self) -> String {
        let first = js_sys::Date::new_with_year_month_day(
            self.year,
            (self.mon - 1) as i32,
            self.day as i32,
        );
        let last = js_sys::Date::new_with_year_month_day(
            self.year,
            (self.mon - 1) as i32,
            self.day as i32 + 6,
        );
        if first.get_full_year() == last.get_full_year() {
            format!(
                "{} {} – {} {}, {}",
                MONTH_NAMES_SHORT[first.get_month() as usize],
                first.get_date(),
                MONTH_NAMES_SHORT[last.get_month() as usize],
                last.get_date(),
                last.get_full_year()
            )
        } else {
            format!(
                "{} {} {} – {} {} {}",
                MONTH_NAMES_SHORT[first.get_month() as usize],
                first.get_date(),
                first.get_full_year(),
                MONTH_NAMES_SHORT[last.get_month() as usize],
                last.get_date(),
                last.get_full_year()
            )
        }
    }

    /// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`) — the same
    /// local-day-as-UTC-midnight convention [`Month::range`] uses.
    fn range(self) -> (String, String) {
        let from = self.day_key_at(0);
        let to = self.shift(1).day_key_at(0);
        (from, to)
    }

    /// `YYYY-MM-DD` key for the i-th day of this week (0 = Monday … 6 = Sunday).
    fn day_key_at(self, i: usize) -> String {
        let d = js_sys::Date::new_with_year_month_day(
            self.year,
            (self.mon - 1) as i32,
            self.day as i32 + i as i32,
        );
        format!(
            "{:04}-{:02}-{:02}",
            d.get_full_year(),
            d.get_month() + 1,
            d.get_date()
        )
    }

    /// The seven day keys Monday..Sunday.
    fn days(self) -> Vec<String> {
        (0..7).map(|i| self.day_key_at(i)).collect()
    }

    /// Day-of-month number shown in the i-th cell's header.
    fn day_num(self, i: usize) -> u32 {
        js_sys::Date::new_with_year_month_day(
            self.year,
            (self.mon - 1) as i32,
            self.day as i32 + i as i32,
        )
        .get_date()
    }
}

/// The visible day (local calendar convention).
#[derive(Clone, Copy)]
struct Day {
    year: u32,
    mon: u32,
    day: u32,
}

impl Day {
    fn today() -> Self {
        let d = js_sys::Date::new_0();
        Self {
            year: d.get_full_year(),
            mon: d.get_month() + 1,
            day: d.get_date(),
        }
    }

    /// Shift by whole days (negative = past), rolling across months/years.
    fn shift(self, delta: i32) -> Self {
        let d = js_sys::Date::new_with_year_month_day(
            self.year,
            self.mon as i32 - 1,
            self.day as i32 + delta,
        );
        Self {
            year: d.get_full_year(),
            mon: d.get_month() + 1,
            day: d.get_date(),
        }
    }

    /// "Monday, September 14, 2026".
    fn label(self) -> String {
        let d =
            js_sys::Date::new_with_year_month_day(self.year, self.mon as i32 - 1, self.day as i32);
        format!(
            "{}, {} {}, {}",
            WEEKDAY_NAMES[d.get_day() as usize],
            MONTH_NAMES[(self.mon - 1) as usize],
            self.day,
            self.year
        )
    }

    /// Full weekday name for the single-column header row ("Monday").
    fn weekday_name(self) -> String {
        let d =
            js_sys::Date::new_with_year_month_day(self.year, self.mon as i32 - 1, self.day as i32);
        WEEKDAY_NAMES[d.get_day() as usize].to_string()
    }

    /// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`).
    fn range(self) -> (String, String) {
        let from = format!(
            "{:04}-{:02}-{:02}T00:00:00.000Z",
            self.year, self.mon, self.day
        );
        let next = self.shift(1);
        let to = format!(
            "{:04}-{:02}-{:02}T00:00:00.000Z",
            next.year, next.mon, next.day
        );
        (from, to)
    }

    /// `YYYY-MM-DD` key for this day (matches the first 10 chars of a stored ISO date).
    fn key(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.mon, self.day)
    }

    /// Parses a `YYYY-MM-DD` day key back into a `Day`; rejects anything that is not
    /// zero-padded or out of range. Resolves the clicked cell's `data-day` attribute when
    /// opening its Day view (task 152).
    fn from_key(key: &str) -> Option<Self> {
        let year = key.get(0..4)?.parse().ok()?;
        let mon = key.get(5..7)?.parse().ok()?;
        let day = key.get(8..10)?.parse().ok()?;
        if !(1..=12).contains(&mon) || !(1..=31).contains(&day) {
            return None;
        }
        Some(Self { year, mon, day })
    }
}

/// The visible year.
#[derive(Clone, Copy)]
struct Year {
    year: u32,
}

impl Year {
    fn today() -> Self {
        Self {
            year: js_sys::Date::new_0().get_full_year(),
        }
    }

    /// Shift by whole years (negative = past), never below year 1.
    fn shift(self, delta: i32) -> Self {
        Self {
            year: (self.year as i64 + delta as i64).max(1) as u32,
        }
    }

    fn label(self) -> String {
        self.year.to_string()
    }

    /// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`).
    fn range(self) -> (String, String) {
        let from = format!("{:04}-01-01T00:00:00.000Z", self.year);
        let to = format!("{:04}-01-01T00:00:00.000Z", self.year + 1);
        (from, to)
    }
}

/// The visible decade: `year` is its first year (e.g. 2020 for 2020–2029).
#[derive(Clone, Copy)]
struct Decade {
    year: u32,
}

impl Decade {
    fn today() -> Self {
        let y = js_sys::Date::new_0().get_full_year();
        Self {
            year: (y / 10) * 10,
        }
    }

    /// Shift by whole decades (negative = past), never before the first decade.
    fn shift(self, delta: i32) -> Self {
        Self {
            year: (self.year as i64 + delta as i64 * 10).max(1) as u32,
        }
    }

    fn label(self) -> String {
        format!("{} – {}", self.year, self.year + 9)
    }

    /// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`).
    fn range(self) -> (String, String) {
        let from = format!("{:04}-01-01T00:00:00.000Z", self.year);
        let to = format!("{:04}-01-01T00:00:00.000Z", self.year + 10);
        (from, to)
    }

    /// The decade's ten years in order — the decade view renders one cell each.
    fn years(self) -> [u32; 10] {
        let mut out = [0; 10];
        for i in 0..10 {
            out[i] = self.year + i as u32;
        }
        out
    }
}

/// `YYYY-MM-DD` key for today (local calendar convention) — the week view's
/// "today" cell highlight compares against it.
fn today_day_key() -> String {
    let d = js_sys::Date::new_0();
    format!(
        "{:04}-{:02}-{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date()
    )
}

/// Which grid the calendar shows. Persisted per browser like the date filter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum CalView {
    Day,
    Week,
    Month,
    Year,
    Decade,
}

const VIEW_KEY: &str = "taskitty.calendar-view";

fn load_view() -> CalView {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(VIEW_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or(CalView::Month)
}

fn save_view(view: CalView) {
    if let (Some(window), Ok(json)) = (web_sys::window(), serde_json::to_string(&view)) {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(VIEW_KEY, &json);
        }
    }
}

/// Persistent scope filters for the calendar header: selected board/tag/member
/// ids. Empty lists mean unrestricted; within a dimension any selection matches
/// (OR), across dimensions they combine with AND — the backend applies them to
/// `calendar_tasks`. Persisted per browser so selections survive reloads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct CalendarScopeFilter {
    boards: Vec<i64>,
    tags: Vec<i64>,
    members: Vec<i64>,
}

impl Default for CalendarScopeFilter {
    fn default() -> Self {
        Self {
            boards: Vec::new(),
            tags: Vec::new(),
            members: Vec::new(),
        }
    }
}

const SCOPE_FILTER_KEY: &str = "taskitty.calendar-scope-filter";

fn load_scope_filter() -> CalendarScopeFilter {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(SCOPE_FILTER_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

fn save_scope_filter(filter: &CalendarScopeFilter) {
    if let (Some(window), Ok(json)) = (web_sys::window(), serde_json::to_string(filter)) {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(SCOPE_FILTER_KEY, &json);
        }
    }
}

/// One of the three scope-filter dimensions.
#[derive(Clone, Copy)]
enum ScopeDim {
    Board,
    Tag,
    Member,
}

/// Toggles `id` in a selection list (add when absent, remove when present).
fn toggle_in(list: &mut Vec<i64>, id: i64) {
    if let Some(i) = list.iter().position(|x| *x == id) {
        list.remove(i);
    } else {
        list.push(id);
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
    /// True when this chip is one synthesized occurrence of a recurring card's
    /// rule (task 85). Such chips open the base card but must not be dragged —
    /// rescheduling an occurrence would rewrite the card's real date field.
    is_occurrence: bool,
    /// ISO value of the date field this chip represents ("" for fields without a
    /// stored timestamp) — keeps the time-of-day when drag-rescheduling.
    date: String,
}

/// Which date field places a chip on the grid (calendar date-field filter).
#[derive(Clone, Copy, Debug, PartialEq)]
enum ChipKind {
    Start,
    Due,
    Added,
    Finished,
    Released,
    Milestone,
}

impl ChipKind {
    /// Tooltip/legend label.
    fn label(self) -> &'static str {
        match self {
            ChipKind::Start => "start",
            ChipKind::Due => "due",
            ChipKind::Added => "added",
            ChipKind::Finished => "done",
            ChipKind::Released => "released",
            ChipKind::Milestone => "milestone",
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
            ChipKind::Milestone => "#a78bfa",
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
            ChipKind::Milestone => "cal-chip milestone",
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
            ChipKind::Milestone => 5,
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
    fn default() -> Self {
        Self {
            added: false,
            start: true,
            due: true,
            finished: false,
            released: false,
        }
    }
}

const DATE_FILTER_KEY: &str = "taskitty.calendar-date-filter";

fn load_date_filter() -> CalendarDateFilter {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(DATE_FILTER_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

fn save_date_filter(filter: &CalendarDateFilter) {
    if let (Some(window), Ok(json)) = (web_sys::window(), serde_json::to_string(filter)) {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(DATE_FILTER_KEY, &json);
        }
    }
}

/// True when `iso`'s UTC day equals the grid cell's `YYYY-MM-DD` key.
fn on_day(iso: Option<&str>, key: &str) -> bool {
    iso.map_or(false, |value| {
        value.chars().take(10).collect::<String>() == key
    })
}

/// Legend swatches for the enabled date fields (in display order). Milestone
/// deadlines always draw a chip (task 84), so their swatch is unconditional.
fn legend_items(d: CalendarDateFilter) -> Vec<AnyView> {
    let mut items = vec![];
    if d.start {
        items.push(view! { <span><i class="cal-legend start"></i>"starts"</span> }.into_any());
    }
    if d.due {
        items.push(view! { <span><i class="cal-legend due"></i>"due"</span> }.into_any());
    }
    if d.added {
        items.push(view! { <span><i class="cal-legend added"></i>"added"</span> }.into_any());
    }
    if d.finished {
        items.push(view! { <span><i class="cal-legend finished"></i>"done"</span> }.into_any());
    }
    if d.released {
        items.push(view! { <span><i class="cal-legend released"></i>"released"</span> }.into_any());
    }
    items.push(view! { <span><i class="cal-legend milestone"></i>"milestones"</span> }.into_any());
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

/// Fetches the cards for `[from, to)` narrowed by `scope` (empty dimensions are
/// unrestricted; non-empty ones AND together) and replaces the task signal.
async fn fetch_range(
    m: AppModel,
    from: String,
    to: String,
    scope: &CalendarScopeFilter,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    match crate::ipc::calendar_tasks(
        from,
        to,
        scope.boards.clone(),
        scope.tags.clone(),
        scope.members.clone(),
    )
    .await
    {
        Ok(v) => set_tasks.set(v),
        Err(e) => set_status(m, format!("failed to load calendar: {e}")),
    }
}

/// Refetches whatever range is currently visible (day/week/month/year/decade) with the
/// given scope filters — used after navigation, view switches, and filter toggles.
fn refetch(
    m: AppModel,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope: &CalendarScopeFilter,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    let (from, to) = match view_mode.get() {
        CalView::Day => day.get().range(),
        CalView::Week => week.get().range(),
        CalView::Month => month.get().range(),
        CalView::Year => year.get().range(),
        CalView::Decade => decade.get().range(),
    };
    let scope = scope.clone();
    leptos::task::spawn_local(async move { fetch_range(m, from, to, &scope, set_tasks).await });
}

/// Navigates the visible range by `dir` periods (0 = jump back to today's
/// day/week/month, the current year, or the current decade).
fn navigate(
    m: AppModel,
    dir: i32,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_month: WriteSignal<Month>,
    set_week: WriteSignal<Week>,
    set_day: WriteSignal<Day>,
    set_year: WriteSignal<Year>,
    set_decade: WriteSignal<Decade>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    match view_mode.get() {
        CalView::Day => {
            let next = if dir == 0 {
                Day::today()
            } else {
                day.get().shift(dir)
            };
            set_day.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
        CalView::Week => {
            let next = if dir == 0 {
                Week::today()
            } else {
                week.get().shift(dir)
            };
            set_week.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
        CalView::Month => {
            let next = if dir == 0 {
                Month::today()
            } else {
                month.get().shift(dir)
            };
            set_month.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
        CalView::Year => {
            let next = if dir == 0 {
                Year::today()
            } else {
                year.get().shift(dir)
            };
            set_year.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
        CalView::Decade => {
            let next = if dir == 0 {
                Decade::today()
            } else {
                decade.get().shift(dir)
            };
            set_decade.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
    }
}

/// Switches the day/week/month/year/decade view, persists the choice, and refetches (the
/// visible range changes with it).
fn switch_view(
    m: AppModel,
    next: CalView,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    if view_mode.get() == next {
        return;
    }
    view_mode.set(next);
    save_view(next);
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Toggles one scope id in `dim`, persists the selection, and refetches the
/// visible range so the grid reflects it immediately.
fn toggle_scope_id(
    m: AppModel,
    dim: ScopeDim,
    id: i64,
    scope_filter: RwSignal<CalendarScopeFilter>,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    scope_filter.update(|f| match dim {
        ScopeDim::Board => toggle_in(&mut f.boards, id),
        ScopeDim::Tag => toggle_in(&mut f.tags, id),
        ScopeDim::Member => toggle_in(&mut f.members, id),
    });
    save_scope_filter(&scope_filter.get());
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Clears every scope dimension (restores the unfiltered result set) and refetches.
fn clear_scope(
    m: AppModel,
    scope_filter: RwSignal<CalendarScopeFilter>,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    scope_filter.set(CalendarScopeFilter::default());
    save_scope_filter(&scope_filter.get());
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Jumps from the year view into month view on one specific month: sets the month
/// anchor and the view mode together so the refetch covers exactly that month.
fn jump_to_month(
    m: AppModel,
    target: Month,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_month: WriteSignal<Month>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    set_month.set(target);
    view_mode.set(CalView::Month);
    save_view(CalView::Month);
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Jumps from the month/week view into the Day view of one specific date: sets the day
/// anchor and the view mode together so the refetch covers exactly that day (task 152).
fn jump_to_day(
    m: AppModel,
    target: Day,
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
    set_day.set(target);
    view_mode.set(CalView::Day);
    save_view(CalView::Day);
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Jumps from the decade view into year view on one specific year: sets the year
/// anchor and the view mode together so the refetch covers exactly that year (task 170).
fn jump_to_year(
    m: AppModel,
    target: Year,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_year: WriteSignal<Year>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    set_year.set(target);
    view_mode.set(CalView::Year);
    save_view(CalView::Year);
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

fn chip_from(t: &CalendarTask, kind: ChipKind) -> Chip {
    let loc = if t.board_name.is_empty() || t.list_name.is_empty() {
        [t.board_name.clone(), t.list_name.clone()]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    } else {
        format!("{}/{}", t.board_name, t.list_name)
    };
    let date = match kind {
        ChipKind::Start => t.start_datetime.clone().unwrap_or_default(),
        ChipKind::Due | ChipKind::Milestone => t.due_datetime.clone().unwrap_or_default(),
        // Historical fields remain read-only, but Day/Week need their actual
        // timestamp to place them at the correct hour.
        ChipKind::Added => t.added_datetime.clone().unwrap_or_default(),
        ChipKind::Finished => t.done_datetime.clone().unwrap_or_default(),
        ChipKind::Released => t.released_datetime.clone().unwrap_or_default(),
    };
    Chip {
        id: t.id,
        kind,
        name: t.name.clone(),
        loc,
        done: t.done,
        is_occurrence: t.is_occurrence,
        date,
    }
}

/// Chips for one grid day (`key` = `YYYY-MM-DD`): every enabled date field of
/// every task that falls on that day. A card with several enabled dates in the
/// month therefore contributes one chip per matching field — start and due on
/// different days land in their respective cells. Milestone rows (task 84) are
/// not a card date field, so they draw whenever their due date lands on the day
/// regardless of the filter toggles.
fn chips_for_day(tasks: &[CalendarTask], filter: &CalendarDateFilter, key: &str) -> Vec<Chip> {
    let mut chips = vec![];
    for t in tasks {
        if t.is_milestone && on_day(t.due_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Milestone));
            continue;
        }
        if filter.start && t.has_start_date && on_day(t.start_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Start));
        }
        if filter.due && t.has_due_date && on_day(t.due_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Due));
        }
        if filter.added && on_day(t.added_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Added));
        }
        if filter.finished && on_day(t.done_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Finished));
        }
        if filter.released && on_day(t.released_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Released));
        }
    }
    chips.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then(a.kind.order().cmp(&b.kind.order()))
    });
    chips
}

/// Height of an hour in the timed Day/Week schedule. A fixed, comfortably
/// tappable row makes absolute event placement predictable while the schedule
/// itself scrolls independently from the Calendar header.
const TIMED_HOUR_HEIGHT: f64 = 64.0;

/// Local clock placement for a stored ISO timestamp. Calendar day labels are
/// local-calendar values, so this deliberately uses the browser's local clock
/// rather than slicing the UTC representation.
fn local_time_for_iso(iso: &str) -> Option<(String, u32)> {
    let date = js_sys::Date::new(&JsValue::from_str(iso));
    if !date.get_time().is_finite() { return None; }
    let key = format!("{:04}-{:02}-{:02}", date.get_full_year(), date.get_month() + 1, date.get_date());
    Some((key, (date.get_hours() * 60 + date.get_minutes()) as u32))
}

/// Date-only values are represented by midnight in the Unity-compatible schema.
/// They belong in the all-day lane, not as a misleading 00:00 appointment.
fn date_only_iso(iso: &str) -> bool {
    iso.get(10..16).is_some_and(|time| time == "T00:00")
}

fn hour_label(hour: u32) -> String {
    match hour {
        0 => "12 AM".into(),
        12 => "12 PM".into(),
        1..=11 => format!("{hour} AM"),
        _ => format!("{} PM", hour - 12),
    }
}

thread_local! {
    /// Scroll offset of the timed schedule per period (first day + length), so a
    /// re-render or a Day/Week round trip keeps the user's place.
    static TIMED_SCROLL: std::cell::RefCell<std::collections::HashMap<String, i32>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Minutes since local midnight.
fn current_minute() -> u32 {
    let now = js_sys::Date::new_0();
    now.get_hours() * 60 + now.get_minutes()
}

/// After mount: restore the saved offset for the same period, else open at the
/// current time (today visible) or 7 AM, leaving an hour of context above.
fn restore_timed_scroll(period_key: String, shows_today: bool) {
    let saved = TIMED_SCROLL.with(|cell| cell.borrow().get(&period_key).copied());
    let start_minute = if shows_today { current_minute().saturating_sub(60) } else { 7 * 60 };
    let target = saved.unwrap_or((f64::from(start_minute) / 60.0 * TIMED_HOUR_HEIGHT) as i32);
    let Some(window) = web_sys::window() else { return };
    let callback = Closure::once_into_js(move || {
        if let Some(el) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.query_selector(".cal-time-scroll").ok().flatten())
        {
            el.set_scroll_top(target);
            TIMED_SCROLL.with(|cell| { cell.borrow_mut().insert(period_key, target); });
        }
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
}

/// Minutes a timed block visually covers when deciding overlaps (one block is
/// about half an hour tall).
const TIMED_BLOCK_MINUTES: u32 = 30;

/// Side-by-side lanes for blocks whose half-hour boxes overlap. `minutes` must
/// be sorted; returns `(lane, lanes_in_cluster)` per block.
fn overlap_lanes(minutes: &[u32]) -> Vec<(usize, usize)> {
    let mut out = vec![(0, 1); minutes.len()];
    let mut i = 0;
    while i < minutes.len() {
        // A cluster grows while the next block starts before every earlier one ends.
        let mut lane_ends: Vec<u32> = Vec::new();
        let mut cluster_end = 0;
        let start = i;
        while i < minutes.len() && (i == start || minutes[i] < cluster_end) {
            let lane = lane_ends.iter().position(|end| *end <= minutes[i]).unwrap_or_else(|| { lane_ends.push(0); lane_ends.len() - 1 });
            lane_ends[lane] = minutes[i] + TIMED_BLOCK_MINUTES;
            cluster_end = cluster_end.max(minutes[i] + TIMED_BLOCK_MINUTES);
            out[i].0 = lane;
            i += 1;
        }
        for entry in &mut out[start..i] {
            entry.1 = lane_ends.len();
        }
    }
    out
}

/// Timed schedule shared by Day and Week. Month keeps the compact chip grid;
/// all-day values remain visible above the hour slots, while every enabled
/// non-milestone timestamp with a real time-of-day gets an absolute position.
fn TimedScheduleView(
    m: AppModel,
    days: Vec<(String, String)>,
    tasks: Vec<CalendarTask>,
    filter: CalendarDateFilter,
) -> AnyView {
    let mut all_day: Vec<Vec<Chip>> = vec![Vec::new(); days.len()];
    let mut timed: Vec<Vec<(Chip, u32)>> = vec![Vec::new(); days.len()];
    for (index, (key, _)) in days.iter().enumerate() {
        for chip in chips_for_day(&tasks, &filter, key) {
            let clock = (!matches!(chip.kind, ChipKind::Milestone) && !chip.date.is_empty())
                .then(|| local_time_for_iso(&chip.date))
                .flatten()
                .filter(|(local_key, _)| local_key == key)
                .filter(|_| !date_only_iso(&chip.date));
            if let Some((_, minute)) = clock {
                timed[index].push((chip, minute));
            } else {
                all_day[index].push(chip);
            }
        }
        timed[index].sort_by_key(|(_, minute)| *minute);
    }
    let columns = days.len();
    let hours = (0..24).map(|hour| view! { <div class="cal-time-label">{hour_label(hour)}</div> }).collect::<Vec<_>>();
    let heads = days.iter().map(|(key, label)| view! { <span class:today=*key == today_day_key()>{label.clone()}</span> }).collect::<Vec<_>>();
    let all_day_columns = all_day.into_iter().map(|chips| {
        view! { <div class="cal-all-day-column">{chips.into_iter().map(|chip| {
            let id = chip.id;
            let title = format!("{} — {}", chip.kind.label(), chip.loc);
            let cls = format!("{}{}", chip.kind.classes(), if chip.done { " done" } else { "" });
            let opens_card = !matches!(chip.kind, ChipKind::Milestone);
            view! { <button class=cls type="button" title=title style=format!("--chip-color:{};", chip.kind.color()) on:click=move |_| if opens_card { let m = m.clone(); leptos::task::spawn_local(async move { crate::app::reopen_editor(m, id).await; }); }>{chip.name}</button> }
        }).collect::<Vec<_>>()}</div> }
    }).collect::<Vec<_>>();
    let today = today_day_key();
    let today_index = days.iter().position(|(key, _)| *key == today);
    let period_key = format!("{}+{}", days.first().map(|(key, _)| key.as_str()).unwrap_or_default(), days.len());
    // A minute tick keeps the "now" line current; cleared when the view is rebuilt.
    let now_minute = RwSignal::new(current_minute());
    if let Some(window) = web_sys::window() {
        let tick = Closure::<dyn Fn()>::new(move || now_minute.set(current_minute()));
        let handle = window.set_interval_with_callback_and_timeout_and_arguments_0(tick.as_ref().unchecked_ref(), 60_000).unwrap_or(0);
        tick.forget();
        on_cleanup(move || if let Some(window) = web_sys::window() { window.clear_interval_with_handle(handle); });
    }
    restore_timed_scroll(period_key.clone(), today_index.is_some());
    let time_columns = timed.into_iter().enumerate().map(|(column, items)| {
        let lanes = overlap_lanes(&items.iter().map(|(_, minute)| *minute).collect::<Vec<_>>());
        let is_today = Some(column) == today_index;
        view! { <div class="cal-time-column" class:today=is_today>
            {is_today.then(|| view! { <div class="cal-now-line" style=move || format!("top:{}px", f64::from(now_minute.get()) / 60.0 * TIMED_HOUR_HEIGHT) aria-hidden="true"></div> })}
            {items.into_iter().zip(lanes).map(|((chip, minute), (lane, lane_count))| {
            let id = chip.id;
            let top = minute as f64 / 60.0 * TIMED_HOUR_HEIGHT;
            let title = format!("{} at {:02}:{:02} — {}", chip.kind.label(), minute / 60, minute % 60, chip.loc);
            let cls = format!("cal-time-block{}{}", if chip.done { " done" } else { "" }, if chip.is_occurrence { " occurrence" } else { "" });
            view! { <button class=cls type="button" title=title style=format!("--time-top:{top}px;--chip-color:{};--lane:{lane};--lanes:{lane_count};", chip.kind.color()) on:click=move |_| { let m = m.clone(); leptos::task::spawn_local(async move { crate::app::reopen_editor(m, id).await; }); }><span>{format!("{:02}:{:02}", minute / 60, minute % 60)}</span>{chip.name}</button> }
        }).collect::<Vec<_>>()}</div> }
    }).collect::<Vec<_>>();
    view! {
        // One scroller: the day header and all-day lane stick to the top, the hour
        // gutter to the left, so both stay aligned whichever way the grid scrolls.
        <section class="cal-timed-panel" style=format!("--timed-days:{columns}")>
            <div class="cal-time-scroll" on:scroll=move |ev| {
                if let Some(el) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
                    TIMED_SCROLL.with(|cell| { cell.borrow_mut().insert(period_key.clone(), el.scroll_top()); });
                }
            }>
                <div class="cal-timed-head"><span class="cal-corner">"Time"</span>{heads}</div>
                <div class="cal-all-day"><span class="cal-corner">"All day"</span>{all_day_columns}</div>
                <div class="cal-time-grid"><aside>{hours}</aside><div class="cal-time-columns">{time_columns}</div></div>
            </div>
        </section>
    }.into_any()
}

/// Number of cards with at least one enabled date field inside one month — the
/// year view's month cells show this per month (distinct cards, not chip count:
/// a card with start and due in the same month counts once). Recurrence
/// occurrences (task 85) are counted as their base card, so a recurring card
/// with several occurrence rows in one month still counts once. Milestone rows
/// (task 84) count whenever their due date falls in the month — they always draw
/// a chip there, independent of the filter toggles.
fn month_chip_count(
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
fn year_chip_count(tasks: &[CalendarTask], filter: &CalendarDateFilter, year: u32) -> usize {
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
const DEFAULT_MAX_CHIPS: usize = 3;

/// Gap between chips inside `.cal-chips`, in px — must match the SCSS.
const CHIP_GAP_PX: f32 = 3.0;

/// How many chips a day cell renders and how many are hidden behind its
/// "More Tasks..." line. `max_full` is how many fit when no overflow line is
/// needed, `max_with_more` how many fit alongside it (both measured from the
/// rendered grid). Cells never render more than fits, so every row keeps the
/// same height and chip areas never need a scrollbar.
fn chip_visibility(total: usize, max_full: usize, max_with_more: usize) -> (usize, Option<usize>) {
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
fn measure_cell_capacity(grid: &web_sys::HtmlDivElement, set_max: WriteSignal<(usize, usize)>) {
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
fn remeasure_month_grid(set_max: WriteSignal<(usize, usize)>) {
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
fn schedule_grid_remeasure(set_max: WriteSignal<(usize, usize)>) {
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
    if iso.len() >= 11 && iso.as_bytes()[10] == b'T' {
        format!("{day_key}{}", &iso[10..])
    } else {
        format!("{day_key}T09:00:00.000Z")
    }
}

/// The `data-day` key of the grid cell under (x, y), or None when the pointer is
/// off-grid. Pointer capture retargets events to the chip being dragged, so the
/// visual hit-test must use coordinates rather than the event target.
fn day_key_at(x: f32, y: f32) -> Option<String> {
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
fn set_drop_highlight(key: &str) {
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
fn finish_chip_drag(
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
fn open_day_from_grid(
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

/// Main area to the right of the sidebar (calendar tab).
pub fn CalendarArea(m: AppModel) -> impl IntoView {
    let (month, set_month) = signal::<Month>(Month::today());
    let (week, set_week) = signal::<Week>(Week::today());
    let (day, set_day) = signal::<Day>(Day::today());
    let (year, set_year) = signal::<Year>(Year::today());
    let (decade, set_decade) = signal::<Decade>(Decade::today());
    let view_mode = RwSignal::new(load_view());
    let (tasks, set_tasks) = signal::<Vec<CalendarTask>>(Vec::new());
    let dates = RwSignal::new(load_date_filter());
    // Persistent scope filters restored from the last session.
    let scope_filter = RwSignal::new(load_scope_filter());
    // Workspace-wide tag options — tags are board-scoped, so a per-board list
    // can't feed them; `list_all_tags` spans every board.
    let (all_tags, set_all_tags) = signal::<Vec<Tag>>(Vec::new());

    // How many chips fit in a day cell as `(max_full, max_with_more)` — measured
    // from the rendered grid on mount; safe defaults until then.
    let (max_chips, set_max_chips) =
        signal::<(usize, usize)>((DEFAULT_MAX_CHIPS, DEFAULT_MAX_CHIPS.saturating_sub(1)));
    // The day selected through a "+N More Tasks" control. Its full list lives
    // in an overlay so every month-grid cell stays the same height.
    let more_tasks_day = RwSignal::new(None::<String>);
    // Chip capacity is re-measured from the mounted month grid after every grid
    // render (see `schedule_grid_remeasure`, called from the month-grid closure)
    // and on window resize — rows fill the available height (minmax(0, 1fr)), so
    // taller rows fit more chips. The listener is registered once here and
    // queries the live DOM per event; a detached calendar simply finds no grid
    // and bails early. (A `NodeRef` + `on_load` cannot be used: its one-shot
    // closure panics when the month panel remounts after a week/month switch.)
    if let Some(window) = web_sys::window() {
        let set_max = set_max_chips;
        let resize_listener = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            remeasure_month_grid(set_max);
        }) as Box<dyn FnMut(_)>);
        let _ = window
            .add_event_listener_with_callback("resize", resize_listener.as_ref().unchecked_ref());
        resize_listener.forget();
    }

    /// Chip gesture that has not yet crossed the movement threshold (still a click).
    let (pending_drag, set_pending_drag) = signal::<Option<PendingDrag>>(None);
    /// Active chip drag past the threshold (start/due chips only).
    let (chip_drag, set_chip_drag) = signal::<Option<ChipDrag>>(None);
    /// Day cell under the pointer during a chip drag ("YYYY-MM-DD", "" = none).
    let hover_day = RwSignal::new(String::new());
    /// Set when a gesture ends as a drag so its trailing click cannot open the editor.
    let suppress_click = RwSignal::new(false);

    // Initial load: workspace-wide tag options plus the visible range (day,
    // week, month or year) narrowed by the persisted scope filters. The initial-range reads are
    // untracked: this body runs while the embedding node is still the active
    // reactive observer, so a plain `.get()` here would subscribe that outer node
    // to these local signals and every later write (navigation, view switch,
    // filter toggle) would remount the whole calendar.
    let (from0, to0) = untrack(|| match view_mode.get() {
        CalView::Day => day.get().range(),
        CalView::Week => week.get().range(),
        CalView::Month => month.get().range(),
        CalView::Year => year.get().range(),
        CalView::Decade => decade.get().range(),
    });
    let scope0 = untrack(|| scope_filter.get().clone());
    leptos::task::spawn_local(async move {
        if let Ok(tags) = crate::ipc::list_all_tags().await {
            set_all_tags.set(tags);
        }
        fetch_range(m, from0, to0, &scope0, set_tasks).await;
    });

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
            on:pointerup=move |ev| { set_pending_drag.set(None); finish_chip_drag(m, &ev, chip_drag, set_chip_drag, hover_day, view_mode, month, week, day, year, decade, scope_filter, set_tasks); }
            on:pointercancel=move |_| { set_pending_drag.set(None); set_chip_drag.set(None); hover_day.set(String::new()); suppress_click.set(false); set_drop_highlight(""); }
        >
            <header class="cal-head view-header vh-roomy">
                <div>
                    <span class="cal-kicker">{move || match view_mode.get() { CalView::Day => "DAILY PLANNING", CalView::Week => "WEEKLY PLANNING", CalView::Month => "MONTHLY PLANNING", CalView::Year => "YEARLY PLANNING", CalView::Decade => "DECADE PLANNING" }}</span>
                    <h2>{move || match view_mode.get() { CalView::Day => day.get().label(), CalView::Week => week.get().label(), CalView::Month => month.get().label(), CalView::Year => year.get().label(), CalView::Decade => decade.get().label() }}</h2>
                    <p>"Cards shown by the enabled date fields"</p>
                </div>
                <div class="cal-summary vh-meta" aria-label="Calendar summary">
                    <span><strong>{move || tasks.get().len().to_string()}</strong>" date markers"</span>
                    <span><strong>{move || tasks.get().iter().filter(|task| task.has_due_date && !task.done).count().to_string()}</strong>" open due"</span>
                    {move || legend_items(dates.get())}
                </div>
                <div class="cal-head-right vh-tools">
                    <div class="cal-view-toggle" role="group" aria-label="Calendar view">
                        <button class="chip" class:active=move || view_mode.get() == CalView::Day type="button" on:click=move |_| switch_view(m, CalView::Day, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Day"><span class="tb-full">"Day"</span><span class="tb-short" aria-hidden="true">"D"</span></button>
                        <button class="chip" class:active=move || view_mode.get() == CalView::Week type="button" on:click=move |_| switch_view(m, CalView::Week, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Week"><span class="tb-full">"Week"</span><span class="tb-short" aria-hidden="true">"W"</span></button>
                        <button class="chip" class:active=move || view_mode.get() == CalView::Month type="button" on:click=move |_| switch_view(m, CalView::Month, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Month"><span class="tb-full">"Month"</span><span class="tb-short" aria-hidden="true">"M"</span></button>
                        <button class="chip" class:active=move || view_mode.get() == CalView::Year type="button" on:click=move |_| switch_view(m, CalView::Year, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Year"><span class="tb-full">"Year"</span><span class="tb-short" aria-hidden="true">"Y"</span></button>
                        <button class="chip" class:active=move || view_mode.get() == CalView::Decade type="button" on:click=move |_| switch_view(m, CalView::Decade, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Decade"><span class="tb-full">"Decade"</span><span class="tb-short" aria-hidden="true">"10Y"</span></button>
                    </div>
                    <div class="cal-nav">
                        <button class="icon-btn" title="Previous period" aria-label="Previous period" on:click=move |_| navigate(m, -1, view_mode, month, week, day, year, decade, scope_filter, set_month, set_week, set_day, set_year, set_decade, set_tasks)><ChevronLeft size=18 /></button>
                        <button class="btn quiet tb-btn" title="Jump to today" aria-label="Today" type="button" on:click=move |_| navigate(m, 0, view_mode, month, week, day, year, decade, scope_filter, set_month, set_week, set_day, set_year, set_decade, set_tasks)><CalendarDays size=15 /><span class="tb-label">"Today"</span></button>
                        <button class="icon-btn" title="Next period" aria-label="Next period" on:click=move |_| navigate(m, 1, view_mode, month, week, day, year, decade, scope_filter, set_month, set_week, set_day, set_year, set_decade, set_tasks)><ChevronRight size=18 /></button>
                    </div>
                </div>
            </header>

            <details class="cal-scope-filters" aria-label="Calendar filters"><summary><span class="chip cal-filter-trigger"><SlidersHorizontal size=15 />"Filters"{move || { let f = scope_filter.get(); let count = f.boards.len() + f.tags.len() + f.members.len(); if count > 0 { format!(" · {count}") } else { String::new() } }}</span></summary><div class="cal-scope-filter-window" role="dialog" aria-label="Calendar filters">
                <div class="cal-filter-head"><div><span class="eyebrow">"CALENDAR FILTERS"</span><h3>"Choose what appears"</h3><p>"Select date markers and narrow the boards, tags, or people shown."</p></div><button class="icon-btn" type="button" aria-label="Close calendar filters" on:click=move |_| { if let Some(element) = web_sys::window().and_then(|window| window.document()).and_then(|document| document.query_selector(".cal-scope-filters").ok().flatten()) { let _ = element.remove_attribute("open"); } }><X size=18 /></button></div>
                <div class="cal-scope-group cal-date-group"><span>"Date markers"</span>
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
                </div>
                <div class="cal-scope-group"><span>"Boards"</span><div class="chips">{move || {
                    m.boards.get().iter().map(|b| {
                        let id = b.id;
                        let name = b.name.clone();
                        view! { <button class="chip" class:active=move || scope_filter.get().boards.contains(&id) type="button" on:click=move |_| toggle_scope_id(m, ScopeDim::Board, id, scope_filter, view_mode, month, week, day, year, decade, set_tasks)>{name}</button> }
                    }).collect::<Vec<_>>()
                }}</div></div>
                <div class="cal-scope-group"><span>"Tags"</span><div class="chips">{move || {
                    all_tags.get().iter().map(|t| {
                        let id = t.id;
                        let name = t.name.clone();
                        view! { <button class="chip" class:active=move || scope_filter.get().tags.contains(&id) type="button" on:click=move |_| toggle_scope_id(m, ScopeDim::Tag, id, scope_filter, view_mode, month, week, day, year, decade, set_tasks)>{name}</button> }
                    }).collect::<Vec<_>>()
                }}</div></div>
                <div class="cal-scope-group"><span>"Members"</span><div class="chips">{move || {
                    m.members.get().iter().map(|mem| {
                        let id = mem.id;
                        let name = mem.name.clone();
                        view! { <button class="chip" class:active=move || scope_filter.get().members.contains(&id) type="button" on:click=move |_| toggle_scope_id(m, ScopeDim::Member, id, scope_filter, view_mode, month, week, day, year, decade, set_tasks)>{name}</button> }
                    }).collect::<Vec<_>>()
                }}</div></div>
                {move || if scope_filter.get().boards.is_empty() && scope_filter.get().tags.is_empty() && scope_filter.get().members.is_empty() {
                    None
                } else {
                    Some(view! { <button class="chip cal-scope-clear" type="button" on:click=move |_| clear_scope(m, scope_filter, view_mode, month, week, day, year, decade, set_tasks)>Clear filters</button> }.into_any())
                }}
            </div></details>

            <div class="cal-content">
                {move || match view_mode.get() {
                    CalView::Day => view! { <div class="cal-timed-wrap">{move || {
                        let d = day.get();
                        TimedScheduleView(m.clone(), vec![(d.key(), format!("{} {}", d.weekday_name(), d.day))], tasks.get(), dates.get())
                    }}</div> }.into_any(),
                    CalView::Month => view! { <section class="cal-month-panel">
                        <div class="cal-weekdays">{
                            ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                                .iter()
                                .map(|d| view! { <span>{(*d).to_string()}</span> })
                                .collect::<Vec<_>>()
                        }</div>

                        <div class=move || {
                            let visible = month.get();
                            let weeks = visible.weeks();
                            format!("cal-grid cal-month-weeks-{weeks}")
                        } on:click=move |ev| open_day_from_grid(&ev, suppress_click, m.clone(), view_mode, month, week, day, year, decade, scope_filter, set_day, set_tasks)>{move || {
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

                            // Re-measure chip capacity after this render's DOM patch lands.
                            schedule_grid_remeasure(set_max_chips);
                            cells.iter().map(|cell| match cell {
                                None => view! { <div class="cal-cell other"></div> }.into_any(),
                                Some(c) => DayCellView(m.clone(), c, suppress_click, set_pending_drag, max_chips, more_tasks_day).into_any(),
                            }).collect::<Vec<_>>()
                        }}
                        </div>
                    </section> }.into_any(),
                    CalView::Week => view! { <div class="cal-timed-wrap">{move || {
                        let wk = week.get();
                        let labels = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
                        let days = wk.days().iter().enumerate().map(|(i, key)| (key.clone(), format!("{} {}", labels[i], wk.day_num(i)))).collect();
                        TimedScheduleView(m.clone(), days, tasks.get(), dates.get())
                    }}</div> }.into_any(),
                    CalView::Year => view! { <section class="cal-month-panel cal-year-panel">
                        <div class="cal-grid">{move || {
                            let y = year.get();
                            let ts = tasks.get();
                            let df = dates.get();
                            (1..=12).map(|mon| {
                                let count = month_chip_count(&ts, &df, y.year, mon);
                                view! { <button class="cal-monthcell" type="button" on:click=move |_| jump_to_month(m.clone(), Month::new(y.year, mon), view_mode, month, week, day, year, decade, scope_filter, set_month, set_tasks)>
                                    <span class="cal-monthname">{MONTH_NAMES_SHORT[(mon - 1) as usize].to_string()}</span>
                                    {if count == 0 { None } else { Some(view! { <span class="cal-monthcount">{count.to_string()}</span> }) }}
                                </button> }
                            }).collect::<Vec<_>>()
                        }}
                        </div>
                    </section> }.into_any(),
                    CalView::Decade => view! { <section class="cal-month-panel cal-decade-panel">
                        <div class="cal-grid">{move || {
                            let d = decade.get();
                            let ts = tasks.get();
                            let df = dates.get();
                            d.years().iter().map(|&y| {
                                let count = year_chip_count(&ts, &df, y);
                                view! { <button class="cal-yearcell" type="button" on:click=move |_| jump_to_year(m.clone(), Year { year: y }, view_mode, month, week, day, year, decade, scope_filter, set_year, set_tasks)>
                                    <span class="cal-yearname">{y.to_string()}</span>
                                    {if count == 0 { None } else { Some(view! { <span class="cal-yearcount">{count.to_string()}</span> }) }}
                                </button> }
                            }).collect::<Vec<_>>()
                        }}
                        </div>
                    </section> }.into_any(),
                }}
                <aside class="cal-agenda">
                    <header><span>"UPCOMING"</span><strong>"Schedule"</strong></header>
                    {move || {
                        let mut upcoming = tasks.get();
                        upcoming.sort_by_key(|task| task.due_datetime.clone().or(task.start_datetime.clone()).unwrap_or_default());
                        if upcoming.is_empty() {
                            view! { <div class="cal-agenda-empty"><CalendarDays size=34 /><strong>"No cards scheduled"</strong><p>"Add a start or due date to a card and it will appear here."</p></div> }.into_any()
                        } else {
                            view! { <div class="cal-agenda-list">{upcoming.into_iter().take(8).map(|task| { let date = task.due_datetime.clone().or(task.start_datetime.clone()).and_then(|value| value.get(..10).map(str::to_string)).unwrap_or_else(|| "Unscheduled".into()); let color = if task.is_milestone { ChipKind::Milestone.color().to_string() } else if task.has_color { task.color.unwrap_or_else(|| "#69d5e7".into()) } else { "#69d5e7".into() }; view! { <article class="cal-agenda-item" style=format!("--agenda-color:{color}")><i></i><div><strong>{task.name}</strong><span>{format!("{} · {}", date, task.board_name)}</span></div></article> }}).collect::<Vec<_>>()}</div> }.into_any()
                        }
                    }}
                </aside>
            </div>
            {move || more_tasks_day.get().map(|key| {
                let shown = chips_for_day(&tasks.get(), &dates.get(), &key);
                let title = format!("Tasks on {key}");
                let aria_label = title.clone();
                view! {
                    <div class="modal-backdrop cal-more-backdrop" on:click=move |_| more_tasks_day.set(None)>
                        <section class="cal-more-overlay" role="dialog" aria-modal="true" aria-label=aria_label on:click=move |ev| ev.stop_propagation()>
                            <header>
                                <div><span class="cal-kicker">"DAY TASKS"</span><h3>{title}</h3><p>{format!("{} date marker{}", shown.len(), if shown.len() == 1 { "" } else { "s" })}</p></div>
                                <button class="modal-close" type="button" title="Close task list" aria-label="Close task list" on:click=move |_| more_tasks_day.set(None)><X size=18 /></button>
                            </header>
                            <div class="cal-more-list">
                                {shown.iter().map(|chip| ChipView(m.clone(), chip, suppress_click, set_pending_drag).into_any()).collect::<Vec<_>>()}
                            </div>
                        </section>
                    </div>
                }.into_any()
            })}
        </main>
    }.into_any()
}

fn DayCellView(
    m: AppModel,
    c: &DayCell,
    suppress_click: RwSignal<bool>,
    set_pending_drag: WriteSignal<Option<PendingDrag>>,
    max_chips: ReadSignal<(usize, usize)>,
    more_tasks_day: RwSignal<Option<String>>,
) -> impl IntoView {
    let cls = if c.is_today {
        "cal-cell today"
    } else {
        "cal-cell"
    };
    // Lift the cell's data so the reactive fragments below can outlive `c`; each
    // fragment moves its own copy of key/chips (the signals are Copy).
    let total = c.chips.len();
    let chips_f = c.chips.clone();
    let key_l = c.key.clone();
    view! {
        <div class=cls data-day=c.key.clone()>
            <div class="cal-dayhead"><span class="cal-daynum">{c.day.to_string()}</span>{if total == 0 { None } else { Some(view! { <span class="cal-item-count">{total.to_string()}</span> }) }}</div>
            <div class="cal-chips">
                {move || {
                    // Capped to what fits in the uniform cell. Overflow moves to
                    // the day-task overlay instead of expanding this cell.
                    let (max_full, max_with_more) = max_chips.get();
                    let shown = chip_visibility(chips_f.len(), max_full, max_with_more).0;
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
                let line: Option<AnyView> = if total == 0 { None } else {
                    let (max_full, max_with_more) = max_chips.get();
                    chip_visibility(total, max_full, max_with_more).1.map(|hidden| {
                        view! { <button class="cal-more" type="button" title=format!("Show {hidden} more tasks") on:click=move |ev| { ev.stop_propagation(); more_tasks_day.set(Some(line_key.clone())); }>{format!("+{hidden} More Tasks...")}</button> }.into_any()
                    })
                };
                line
            }}
        </div>
    }
}

fn ChipView(
    m: AppModel,
    c: &Chip,
    suppress_click: RwSignal<bool>,
    set_pending_drag: WriteSignal<Option<PendingDrag>>,
) -> impl IntoView {
    let cls = format!(
        "{}{}{}",
        c.kind.classes(),
        if c.done { " done" } else { "" },
        // Recurrence occurrences (task 85) get their own class for styling and
        // e2e targeting; they are read-only chips of the base card.
        if c.is_occurrence { " occurrence" } else { "" }
    );
    let title = format!("{} — {}", c.kind.label(), c.loc);
    // Lift the chip's data out before moving it into the (non-'static) handlers;
    // `reopen_editor` fetches the card if it is not resident in the board graph
    // or detail cache. Only start/due chips are draggable — historical
    // timestamps stay read-only, and recurrence occurrences never drag at all:
    // rescheduling one would rewrite the base card's real date field.
    let chip_id = c.id;
    let kind = c.kind;
    let name = c.name.clone();
    let date_iso = c.date.clone();
    // Milestone chips (task 84) are display-only: they represent a milestone
    // deadline, not a card — the id can even collide with a real card's, so
    // clicking one must never open an editor.
    let opens_card = !matches!(kind, ChipKind::Milestone);
    let draggable = matches!(kind, ChipKind::Start | ChipKind::Due) && !c.is_occurrence;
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
                if !opens_card { return; } // milestone chip — nothing to open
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

    #[test]
    fn overlapping_timed_blocks_share_a_cluster_side_by_side() {
        // 9:00 and 9:10 overlap (two lanes); 9:35 reuses lane 0 in that cluster
        // because 9:00's box ended at 9:30; 11:00 stands alone.
        assert_eq!(overlap_lanes(&[540, 550, 575, 660]), vec![(0, 2), (1, 2), (0, 2), (0, 1)]);
        assert_eq!(overlap_lanes(&[]), vec![]);
        assert_eq!(overlap_lanes(&[600, 600, 600]), vec![(0, 3), (1, 3), (2, 3)]);
    }

    fn task(name: &str) -> CalendarTask {
        CalendarTask {
            id: 1,
            board_id: 2,
            board_name: "Board".into(),
            list_name: "List".into(),
            name: name.into(),
            has_color: false,
            color: None,
            done: false,
            is_occurrence: false,
            is_milestone: false,
            has_start_date: false,
            start_datetime: None,
            has_due_date: false,
            due_datetime: None,
            added_datetime: None,
            done_datetime: None,
            released_datetime: None,
        }
    }

    #[test]
    fn month_week_count_matches_rendered_calendar_rows() {
        assert_eq!(month_week_rows(0, 28), 4); // Monday-first February
        assert_eq!(month_week_rows(2, 31), 5); // October 2026
        assert_eq!(month_week_rows(5, 31), 6); // Saturday-first 31-day month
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
        assert_eq!(
            chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-10").len(),
            1
        ); // start only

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
        assert_eq!(ChipKind::Milestone.color(), "#a78bfa");
    }

    #[test]
    fn timed_grid_uses_readable_hour_labels_and_keeps_midnight_all_day() {
        assert_eq!(hour_label(0), "12 AM");
        assert_eq!(hour_label(12), "12 PM");
        assert_eq!(hour_label(15), "3 PM");
        assert!(date_only_iso("2026-10-06T00:00:00.000Z"));
        assert!(!date_only_iso("2026-10-06T14:30:00.000Z"));
    }

    #[test]
    fn milestone_rows_draw_their_own_chip_regardless_of_filters() {
        let mut ms = task("Ship v1.0");
        ms.is_milestone = true;
        ms.has_due_date = true;
        ms.due_datetime = Some("2026-09-20T00:00:00.000Z".into());

        // The milestone chip draws on its due day with the default filter…
        let chips = chips_for_day(
            std::slice::from_ref(&ms),
            &CalendarDateFilter::default(),
            "2026-09-20",
        );
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].kind, ChipKind::Milestone);

        // …and stays drawn even with every card date-field toggle off — it is a
        // milestone deadline, not a card date field (task 84).
        let mut off = CalendarDateFilter::default();
        off.start = false;
        off.due = false;
        assert_eq!(
            chips_for_day(std::slice::from_ref(&ms), &off, "2026-09-20").len(),
            1
        );

        // Other days stay empty.
        assert!(chips_for_day(
            std::slice::from_ref(&ms),
            &CalendarDateFilter::default(),
            "2026-09-21"
        )
        .is_empty());
    }

    #[test]
    fn reschedule_splices_the_new_day_and_keeps_the_time() {
        assert_eq!(
            move_iso_to_day("2026-09-15T17:30:00.000Z", "2026-09-20"),
            "2026-09-20T17:30:00.000Z"
        );
        assert_eq!(
            move_iso_to_day("2026-09-15T08:00:00.000Z", "2026-10-01"),
            "2026-10-01T08:00:00.000Z"
        );
    }

    #[test]
    fn reschedule_falls_back_to_a_default_time_for_malformed_input() {
        assert_eq!(
            move_iso_to_day("garbage", "2026-09-20"),
            "2026-09-20T09:00:00.000Z"
        );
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

        // Historical fields retain their timestamp for Day/Week hour placement,
        // while remaining read-only for drag rescheduling.
        t.added_datetime = Some("2026-09-18T09:00:00.000Z".into());
        t.done_datetime = Some("2026-09-18T11:00:00.000Z".into());
        t.released_datetime = Some("2026-09-18T13:00:00.000Z".into());
        let mut hist_filter = CalendarDateFilter::default();
        hist_filter.due = false;
        hist_filter.added = true;
        hist_filter.finished = true;
        hist_filter.released = true;
        let added_chips = chips_for_day(std::slice::from_ref(&t), &hist_filter, "2026-09-18");
        assert_eq!(added_chips.len(), 3);
        assert_eq!(added_chips[0].date, "2026-09-18T09:00:00.000Z");
        assert_eq!(added_chips[1].date, "2026-09-18T11:00:00.000Z");
        assert_eq!(added_chips[2].date, "2026-09-18T13:00:00.000Z");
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

    #[test]
    fn year_range_covers_january_through_december() {
        let (from, to) = Year { year: 2026 }.range();
        assert_eq!(from, "2026-01-01T00:00:00.000Z");
        assert_eq!(to, "2027-01-01T00:00:00.000Z");
    }

    #[test]
    fn year_shift_never_drops_below_year_one() {
        assert_eq!(Year { year: 2026 }.shift(1).year, 2027);
        assert_eq!(Year { year: 2026 }.shift(-1).year, 2025);
        assert_eq!(Year { year: 1 }.shift(-5).year, 1);
    }

    #[test]
    fn cal_view_persists_all_variants() {
        for v in [CalView::Day, CalView::Week, CalView::Month, CalView::Year] {
            let json = serde_json::to_string(&v).unwrap();
            assert_eq!(serde_json::from_str::<CalView>(&json).unwrap(), v);
        }
    }

    #[test]
    fn month_chip_count_counts_distinct_cards_with_enabled_fields() {
        let mut t = task("Card E");
        t.has_start_date = true;
        t.start_datetime = Some("2026-09-12T08:00:00.000Z".into());
        t.has_due_date = true;
        t.due_datetime = Some("2026-09-15T17:00:00.000Z".into()); // same month as start
        let filter = CalendarDateFilter::default();

        assert_eq!(
            month_chip_count(std::slice::from_ref(&t), &filter, 2026, 9),
            1
        ); // counted once
        assert_eq!(
            month_chip_count(std::slice::from_ref(&t), &filter, 2026, 10),
            0
        );
        assert_eq!(
            month_chip_count(std::slice::from_ref(&t), &filter, 2025, 9),
            0
        );

        // A card whose only September date is a disabled field does not count.
        let mut t2 = task("Card F");
        t2.added_datetime = Some("2026-09-03T09:00:00.000Z".into());
        assert_eq!(
            month_chip_count(std::slice::from_ref(&t2), &filter, 2026, 9),
            0
        );

        let mut filter_added = CalendarDateFilter::default();
        filter_added.added = true;
        assert_eq!(
            month_chip_count(std::slice::from_ref(&t2), &filter_added, 2026, 9),
            1
        );
    }

    #[test]
    fn occurrence_rows_render_as_read_only_chips() {
        // A synthesized recurrence row (task 85) carries only its anchored field
        // plus is_occurrence — it must produce exactly one chip flagged as an
        // occurrence, and nothing for the fields it does not carry.
        let mut t = task("Recurring");
        t.is_occurrence = true;
        t.has_due_date = true;
        t.due_datetime = Some("2026-10-05T17:00:00.000Z".into());
        let filter = CalendarDateFilter::default();

        let chips = chips_for_day(std::slice::from_ref(&t), &filter, "2026-10-05");
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].kind, ChipKind::Due);
        assert!(chips[0].is_occurrence); // read-only: no drag handlers attached
        assert_eq!(chips[0].id, 1); // still opens the base card's editor

        // The row carries no start date — no chip for it on any other day.
        assert!(chips_for_day(std::slice::from_ref(&t), &filter, "2026-10-04").is_empty());
    }

    #[test]
    fn month_chip_count_counts_recurring_card_and_its_occurrences_once() {
        // Base card row (anchor) plus two synthesized occurrence rows of the same
        // card in one month count as a single card.
        let mut base = task("Recurring");
        base.has_due_date = true;
        base.due_datetime = Some("2026-10-05T17:00:00.000Z".into());
        let mut occ_a = base.clone();
        occ_a.is_occurrence = true;
        occ_a.due_datetime = Some("2026-10-12T17:00:00.000Z".into());
        let mut occ_b = base.clone();
        occ_b.is_occurrence = true;
        occ_b.due_datetime = Some("2026-10-19T17:00:00.000Z".into());

        let filter = CalendarDateFilter::default();
        let tasks = [base.clone(), occ_a.clone(), occ_b.clone()];
        assert_eq!(month_chip_count(&tasks, &filter, 2026, 10), 1); // one card, three rows
        assert_eq!(month_chip_count(&tasks, &filter, 2026, 11), 0);

        // A different recurring card in the same month counts separately.
        let mut other = task("Other Recurring");
        other.id = 9;
        other.has_due_date = true;
        other.due_datetime = Some("2026-10-20T17:00:00.000Z".into());
        let tasks2 = [base, occ_a, occ_b, other];
        assert_eq!(month_chip_count(&tasks2, &filter, 2026, 10), 2);
    }

    #[test]
    fn day_key_round_trips_through_from_key() {
        // Every cell key the grid can emit parses back to the same day (task 152).
        for d in [
            Day {
                year: 2026,
                mon: 9,
                day: 15,
            },
            Day {
                year: 2027,
                mon: 1,
                day: 31,
            },
        ] {
            let parsed = Day::from_key(&d.key()).expect("grid key must parse");
            assert_eq!(parsed.year, d.year);
            assert_eq!(parsed.mon, d.mon);
            assert_eq!(parsed.day, d.day);
        }
    }

    #[test]
    fn from_key_rejects_malformed_or_out_of_range_keys() {
        assert!(Day::from_key("2026-9-15").is_none()); // not zero-padded
        assert!(Day::from_key("2026-13-01").is_none()); // month out of range
        assert!(Day::from_key("2026-00-15").is_none()); // month zero
        assert!(Day::from_key("2026-09-32").is_none()); // day out of range
        assert!(Day::from_key("garbage").is_none());
        assert!(Day::from_key("").is_none());
    }

    #[test]
    fn decade_label_shows_the_first_and_last_year() {
        assert_eq!(Decade { year: 2020 }.label(), "2020 – 2029");
        assert_eq!(Decade { year: 1 }.label(), "1 – 10");
    }

    #[test]
    fn decade_range_spans_ten_years() {
        let (from, to) = Decade { year: 2020 }.range();
        assert_eq!(from, "2020-01-01T00:00:00.000Z");
        assert_eq!(to, "2030-01-01T00:00:00.000Z"); // half-open: 2029 is included
    }

    #[test]
    fn decade_shift_moves_by_decades_and_clamps_at_the_first() {
        assert_eq!(Decade { year: 2020 }.shift(1).year, 2030);
        assert_eq!(Decade { year: 2020 }.shift(-1).year, 2010);
        assert_eq!(Decade { year: 2010 }.shift(-5).year, 1960);
        assert_eq!(Decade { year: 30 }.shift(-5).year, 1); // clamped at the first decade
    }

    #[test]
    fn decade_years_lists_all_ten_in_order() {
        let years = Decade { year: 2020 }.years();
        assert_eq!(
            years,
            [2020, 2021, 2022, 2023, 2024, 2025, 2026, 2027, 2028, 2029]
        );
    }

    #[test]
    fn year_chip_count_counts_distinct_cards_per_year() {
        let mut a = task("Card A");
        a.has_start_date = true;
        a.start_datetime = Some("2026-03-15T08:00:00.000Z".into());
        let mut b = task("Card B");
        b.id = 7;
        b.has_due_date = true;
        b.due_datetime = Some("2026-11-02T17:00:00.000Z".into());
        let c = task("Card C"); // no dates — never counted

        let filter = CalendarDateFilter::default();
        assert_eq!(
            year_chip_count(&[a.clone(), b.clone(), c], &filter, 2026),
            2
        );
        assert_eq!(year_chip_count(std::slice::from_ref(&a), &filter, 2027), 0);

        // A card with two enabled dates in the same year still counts once.
        let mut d = task("Card D");
        d.id = 8;
        d.has_start_date = true;
        d.start_datetime = Some("2026-01-05T08:00:00.000Z".into());
        d.has_due_date = true;
        d.due_datetime = Some("2026-09-30T17:00:00.000Z".into());
        assert_eq!(year_chip_count(std::slice::from_ref(&d), &filter, 2026), 1);

        // Disabled fields contribute nothing (added is off by default).
        let mut e = task("Card E");
        e.id = 9;
        e.added_datetime = Some("2026-05-01T09:00:00.000Z".into());
        assert_eq!(year_chip_count(std::slice::from_ref(&e), &filter, 2026), 0);

        // Milestones count by due date regardless of the toggles (same rule as months).
        let mut f = task("Milestone F");
        f.id = 10;
        f.is_milestone = true;
        f.due_datetime = Some("2026-07-04T09:00:00.000Z".into());
        assert_eq!(year_chip_count(std::slice::from_ref(&f), &filter, 2026), 1);
    }
}
