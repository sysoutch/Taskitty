//! Calendar view/scope/date-filter preferences and chip kinds.

use super::*;

/// `YYYY-MM-DD` key for today (local calendar convention) — the week view's
/// "today" cell highlight compares against it.
pub(super) fn today_day_key() -> String {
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
pub(super) enum CalView {
    Day,
    Week,
    Month,
    Year,
    Decade,
}

pub(super) const VIEW_KEY: &str = "taskitty.calendar-view";

pub(super) fn load_view() -> CalView {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(VIEW_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or(CalView::Month)
}

pub(super) fn save_view(view: CalView) {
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
pub(super) struct CalendarScopeFilter {
    pub(super) boards: Vec<i64>,
    pub(super) tags: Vec<i64>,
    pub(super) members: Vec<i64>,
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

pub(super) const SCOPE_FILTER_KEY: &str = "taskitty.calendar-scope-filter";

pub(super) fn load_scope_filter() -> CalendarScopeFilter {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(SCOPE_FILTER_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

pub(super) fn save_scope_filter(filter: &CalendarScopeFilter) {
    if let (Some(window), Ok(json)) = (web_sys::window(), serde_json::to_string(filter)) {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(SCOPE_FILTER_KEY, &json);
        }
    }
}

/// One of the three scope-filter dimensions.
#[derive(Clone, Copy)]
pub(super) enum ScopeDim {
    Board,
    Tag,
    Member,
}

/// Toggles `id` in a selection list (add when absent, remove when present).
pub(super) fn toggle_in(list: &mut Vec<i64>, id: i64) {
    if let Some(i) = list.iter().position(|x| *x == id) {
        list.remove(i);
    } else {
        list.push(id);
    }
}

/// One chip drawn on a day cell.
#[derive(Clone)]
pub(super) struct Chip {
    /// The card's task id — clicking the chip opens its editor modal.
    pub(super) id: i64,
    pub(super) kind: ChipKind,
    pub(super) name: String,
    /// "Board / List" — the card's home, shown in the tooltip.
    pub(super) loc: String,
    pub(super) done: bool,
    /// True when this chip is one synthesized occurrence of a recurring card's
    /// rule (task 85). Such chips open the base card but must not be dragged —
    /// rescheduling an occurrence would rewrite the card's real date field.
    pub(super) is_occurrence: bool,
    /// ISO value of the date field this chip represents ("" for fields without a
    /// stored timestamp) — keeps the time-of-day when drag-rescheduling.
    pub(super) date: String,
}

/// Which date field places a chip on the grid (calendar date-field filter).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ChipKind {
    Start,
    Due,
    Added,
    Finished,
    Released,
    Milestone,
}

impl ChipKind {
    /// Tooltip/legend label.
    pub(super) fn label(self) -> &'static str {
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
    pub(super) fn color(self) -> &'static str {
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
    pub(super) fn classes(self) -> &'static str {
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
    pub(super) fn order(self) -> u8 {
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
pub(super) struct CalendarDateFilter {
    pub(super) added: bool,
    pub(super) start: bool,
    pub(super) due: bool,
    pub(super) finished: bool,
    pub(super) released: bool,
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

pub(super) const DATE_FILTER_KEY: &str = "taskitty.calendar-date-filter";

pub(super) fn load_date_filter() -> CalendarDateFilter {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(DATE_FILTER_KEY).ok().flatten())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

pub(super) fn save_date_filter(filter: &CalendarDateFilter) {
    if let (Some(window), Ok(json)) = (web_sys::window(), serde_json::to_string(filter)) {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(DATE_FILTER_KEY, &json);
        }
    }
}

/// True when `iso`'s UTC day equals the grid cell's `YYYY-MM-DD` key.
pub(super) fn on_day(iso: Option<&str>, key: &str) -> bool {
    iso.map_or(false, |value| {
        value.chars().take(10).collect::<String>() == key
    })
}

/// Legend swatches for the enabled date fields (in display order). Milestone
/// deadlines always draw a chip (task 84), so their swatch is unconditional.
pub(super) fn legend_items(d: CalendarDateFilter) -> Vec<AnyView> {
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
