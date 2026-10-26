//! Calendar periods: month, week, day, year and decade geometry and labels.

use super::*;

/// Full month names (January..December) shared by the view labels.
pub(super) const MONTH_NAMES: [&str; 12] = [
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
pub(super) const MONTH_NAMES_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Full weekday names (Sunday..Saturday) in JS `getDay()` order.
pub(super) const WEEKDAY_NAMES: [&str; 7] = [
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
pub(super) struct Month {
    pub(super) year: u32,
    pub(super) mon: u32,
}

impl Month {
    pub(super) fn today() -> Self {
        let d = js_sys::Date::new_0();
        Self {
            year: d.get_full_year(),
            mon: d.get_month() + 1,
        }
    }

    /// Construct from explicit parts (used when jumping into a month from the year view).
    pub(super) fn new(year: u32, mon: u32) -> Self {
        Self { year, mon }
    }

    /// Shift by whole months (negative = past), wrapping across years.
    pub(super) fn shift(self, delta: i32) -> Self {
        let total = self.year as i64 * 12 + self.mon as i64 - 1 + delta as i64;
        Self {
            year: total.div_euclid(12) as u32,
            mon: total.rem_euclid(12) as u32 + 1,
        }
    }

    pub(super) fn label(self) -> String {
        format!("{}, {}", MONTH_NAMES[(self.mon - 1) as usize], self.year)
    }

    /// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`).
    pub(super) fn range(self) -> (String, String) {
        let from = format!("{:04}-{:02}-01T00:00:00.000Z", self.year, self.mon);
        let next = self.shift(1);
        let to = format!("{:04}-{:02}-01T00:00:00.000Z", next.year, next.mon);
        (from, to)
    }

    /// Leading blank cells before day 1 in a Monday-first grid.
    pub(super) fn lead(self) -> usize {
        let d = js_sys::Date::new_with_year_month_day(self.year, self.mon as i32 - 1, 1);
        // JS: 0=Sun..6=Sat → Mon-first offset.
        ((d.get_day() + 6) % 7) as usize
    }

    /// Number of days in the month (day `0` of the next month = last day).
    pub(super) fn days(self) -> u32 {
        let d = js_sys::Date::new_with_year_month_day(self.year, self.mon as i32, 0);
        d.get_date()
    }

    /// Complete Monday-first week rows required by this month's day cells.
    pub(super) fn weeks(self) -> usize {
        month_week_rows(self.lead(), self.days())
    }

    /// `YYYY-MM-DD` key for one day (matches the first 10 chars of a stored ISO date).
    pub(super) fn day_key(self, day: u32) -> String {
        format!("{:04}-{:02}-{day:02}", self.year, self.mon)
    }
}

/// Grid rows needed for `lead` blank Monday-first cells plus `days` real cells.
/// Kept pure so the browser-derived `Month::lead` calculation is testable on
/// native targets too.
pub(super) fn month_week_rows(lead: usize, days: u32) -> usize {
    (lead + days as usize + 6) / 7
}

/// The visible week, anchored on its Monday (local calendar convention).
#[derive(Clone, Copy)]
pub(super) struct Week {
    pub(super) year: u32,
    pub(super) mon: u32,
    pub(super) day: u32,
}

impl Week {
    pub(super) fn today() -> Self {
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
    pub(super) fn shift(self, delta: i32) -> Self {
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
    pub(super) fn label(self) -> String {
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
    pub(super) fn range(self) -> (String, String) {
        let from = self.day_key_at(0);
        let to = self.shift(1).day_key_at(0);
        (from, to)
    }

    /// `YYYY-MM-DD` key for the i-th day of this week (0 = Monday … 6 = Sunday).
    pub(super) fn day_key_at(self, i: usize) -> String {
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
    pub(super) fn days(self) -> Vec<String> {
        (0..7).map(|i| self.day_key_at(i)).collect()
    }

    /// Day-of-month number shown in the i-th cell's header.
    pub(super) fn day_num(self, i: usize) -> u32 {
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
pub(super) struct Day {
    pub(super) year: u32,
    pub(super) mon: u32,
    pub(super) day: u32,
}

impl Day {
    pub(super) fn today() -> Self {
        let d = js_sys::Date::new_0();
        Self {
            year: d.get_full_year(),
            mon: d.get_month() + 1,
            day: d.get_date(),
        }
    }

    /// Shift by whole days (negative = past), rolling across months/years.
    pub(super) fn shift(self, delta: i32) -> Self {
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
    pub(super) fn label(self) -> String {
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
    pub(super) fn weekday_name(self) -> String {
        let d =
            js_sys::Date::new_with_year_month_day(self.year, self.mon as i32 - 1, self.day as i32);
        WEEKDAY_NAMES[d.get_day() as usize].to_string()
    }

    /// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`).
    pub(super) fn range(self) -> (String, String) {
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
    pub(super) fn key(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.mon, self.day)
    }

    /// Parses a `YYYY-MM-DD` day key back into a `Day`; rejects anything that is not
    /// zero-padded or out of range. Resolves the clicked cell's `data-day` attribute when
    /// opening its Day view (task 152).
    pub(super) fn from_key(key: &str) -> Option<Self> {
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
pub(super) struct Year {
    pub(super) year: u32,
}

impl Year {
    pub(super) fn today() -> Self {
        Self {
            year: js_sys::Date::new_0().get_full_year(),
        }
    }

    /// Shift by whole years (negative = past), never below year 1.
    pub(super) fn shift(self, delta: i32) -> Self {
        Self {
            year: (self.year as i64 + delta as i64).max(1) as u32,
        }
    }

    pub(super) fn label(self) -> String {
        self.year.to_string()
    }

    /// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`).
    pub(super) fn range(self) -> (String, String) {
        let from = format!("{:04}-01-01T00:00:00.000Z", self.year);
        let to = format!("{:04}-01-01T00:00:00.000Z", self.year + 1);
        (from, to)
    }
}

/// The visible decade: `year` is its first year (e.g. 2020 for 2020–2029).
#[derive(Clone, Copy)]
pub(super) struct Decade {
    pub(super) year: u32,
}

impl Decade {
    pub(super) fn today() -> Self {
        let y = js_sys::Date::new_0().get_full_year();
        Self {
            year: (y / 10) * 10,
        }
    }

    /// Shift by whole decades (negative = past), never before the first decade.
    pub(super) fn shift(self, delta: i32) -> Self {
        Self {
            year: (self.year as i64 + delta as i64 * 10).max(1) as u32,
        }
    }

    pub(super) fn label(self) -> String {
        format!("{} – {}", self.year, self.year + 9)
    }

    /// UTC ISO bounds for `query::calendar_tasks` (`[from, to)`).
    pub(super) fn range(self) -> (String, String) {
        let from = format!("{:04}-01-01T00:00:00.000Z", self.year);
        let to = format!("{:04}-01-01T00:00:00.000Z", self.year + 10);
        (from, to)
    }

    /// The decade's ten years in order — the decade view renders one cell each.
    pub(super) fn years(self) -> [u32; 10] {
        let mut out = [0; 10];
        for i in 0..10 {
            out[i] = self.year + i as u32;
        }
        out
    }
}
