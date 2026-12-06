//! Card filters shared by every surface that shows or exports a board.
//!
//! v1 of Unity's six filter popups (board / date-time / member / milestone /
//! tag / version), condensed into one panel with a section each for due date,
//! tags, members, milestones and versions plus a hidden-cards toggle. The
//! struct lives in the model crate so the desktop UI, the Tauri IPC export
//! command, the local API and the CLI all apply *identical* matching logic —
//! see [`crate::markdown`] for the Markdown exports that consume it.

use serde::{Deserialize, Serialize};

use crate::Task;

/// Due-date quick filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DueMode {
    /// No due-date restriction (default).
    #[default]
    Any,
    /// Only cards with a due date in the past.
    Overdue,
    /// Only cards whose due date falls on today's UTC day.
    Today,
}

/// Which id-list section of a [`CardFilter`] an option belongs to.
#[derive(Clone, Copy)]
pub enum FilterSection {
    Tag,
    Member,
    Milestone,
}

/// A text field that the board search can match against (card 124). The user
/// picks which fields are searched via checkboxes in the filter panel; an empty
/// selection means "search every field".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchFields {
    Name,
    Description,
    Checklists,
    Comments,
    Tags,
}

impl SearchFields {
    /// Every searchable field (drives the filter-panel checkboxes).
    pub const ALL: [SearchFields; 5] = [
        SearchFields::Name,
        SearchFields::Description,
        SearchFields::Checklists,
        SearchFields::Comments,
        SearchFields::Tags,
    ];

    /// Short label shown next to the checkbox.
    pub fn label(self) -> &'static str {
        match self {
            SearchFields::Name => "name",
            SearchFields::Description => "description",
            SearchFields::Checklists => "checklists",
            SearchFields::Comments => "comments",
            SearchFields::Tags => "tags",
        }
    }

    /// Whether `self` is one of the enabled fields. An empty selection means all
    /// fields are searched, so every field counts as enabled then.
    fn enabled(self, selected: &[SearchFields]) -> bool {
        selected.is_empty() || selected.contains(&self)
    }
}

/// Active card filters for the open board. A card is visible when it passes
/// *every* enabled section; each id-list section uses "any-of" semantics and
/// an empty selection disables that section (Trello-style filtering).
///
/// Every field deserializes with a default so API/CLI clients may send partial
/// filter objects (e.g. `{"due":"overdue"}`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CardFilter {
    /// Tag ids the card must carry at least one of (empty = off).
    #[serde(default)]
    pub tags: Vec<i64>,
    /// Member ids assigned to the card (any-of; empty = off).
    #[serde(default)]
    pub members: Vec<i64>,
    /// Milestone ids linked to the card (any-of; empty = off).
    #[serde(default)]
    pub milestones: Vec<i64>,
    /// Any card version (added, done or released) to include (empty = off).
    #[serde(default)]
    pub versions: Vec<String>,
    /// Due-date quick filter.
    #[serde(default)]
    pub due: DueMode,
    /// Also hide cards and lists flagged `hidden` in the database.
    #[serde(default)]
    pub hide_hidden: bool,
    /// Free-text search term (empty = no text search). Case-insensitive substring
    /// match across the enabled [`SearchFields`] (card 124).
    #[serde(default)]
    pub search_query: String,
    /// Which fields `search_query` is matched against; empty means all of them.
    #[serde(default)]
    pub search_fields: Vec<SearchFields>,
    /// Export-only freshness window (card 193): only cards whose last activity
    /// (state change, move or edit — see [`Task::last_activity_key`]) happened
    /// within this many days of the export time pass; `0` disables it. Keeps LLM
    /// context exports small and current without touching the GUI board view.
    #[serde(default)]
    pub max_age_days: u32,
    /// Export-only per-list card cap (card 193): when > 0, renderers keep only
    /// the most recently active cards (ordered by last activity, newest first);
    /// `0` means unlimited.
    #[serde(default)]
    pub limit: usize,
    /// Changelog/progress-report date range start (ISO-8601 UTC). Only events
    /// at or after this timestamp are included in the changelog output.
    #[serde(default)]
    pub from_date: Option<String>,
    /// Changelog/progress-report date range end (ISO-8601 UTC). Only events
    /// before this timestamp are included in the changelog output.
    #[serde(default)]
    pub to_date: Option<String>,
    /// Changelog state filter: only include cards that match at least one of
    /// these states when they changed (e.g. "done", "doing", "on_hold"). Empty
    /// means all state changes are included.
    #[serde(default)]
    pub state_filter: Vec<String>,
    /// Grouping: which card date orders a list into buckets (see
    /// [`GroupField`]). `Off` keeps the manual list position, which is what
    /// every board view and export does by default.
    #[serde(default)]
    pub group_field: GroupField,
    /// How wide a group is — see [`GroupPeriod`]. Only consulted while
    /// [`CardFilter::group_active`] holds.
    #[serde(default)]
    pub group_period: GroupPeriod,
    /// `true` puts the newest bucket first (changelog style), `false` the
    /// oldest (roadmap style). Only consulted while grouping is active.
    #[serde(default)]
    pub group_descending: bool,
}

/// Which card date a list is grouped by. `Off` keeps the manual list order;
/// every other field buckets cards by when that date happened. Grouping never
/// reads a disabled date field, so a card whose "Done" date is switched off
/// stays ungrouped even when grouping by done date.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroupField {
    /// Keep the manual list position (default: no grouping).
    #[default]
    Off,
    /// The creation date of the card.
    Added,
    /// The last time the card itself was edited.
    Edited,
    /// The last time anything happened to the card (state change, move or
    /// edit) — see [`Task::last_activity_key`].
    LastActivity,
    /// When the card was completed.
    Done,
    /// When the card was released.
    Released,
    /// The due date of the card.
    Due,
    /// The start date of the card.
    Start,
}

/// How wide a group is. Truncating the group date to this period decides which
/// cards share a group; week uses ISO-8601 weeks (Monday start) and quarter
/// the calendar quarter, so both stay locale-free and timezone-free.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroupPeriod {
    /// One card per calendar day.
    Day,
    /// One card per ISO-8601 week (Monday start).
    Week,
    /// One card per calendar month (default).
    #[default]
    Month,
    /// One card per calendar quarter.
    Quarter,
    /// One card per calendar year.
    Year,
}

/// Shipped grouping shortcuts: each one fixes field, period and direction in
/// a single click. Any of them can then be fine-tuned with the individual
/// field/period/direction controls, so presets are a starting point rather
/// than a locked mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GroupPreset {
    /// Newest month of "added" first — the usual changelog shape.
    AddedMonth,
    /// Newest ISO week of "added" first.
    AddedWeek,
    /// Newest year of "added" first.
    AddedYear,
    /// Newest month of "done" first — the usual progress-report shape.
    DoneMonth,
    /// Newest ISO week of "done" first.
    DoneWeek,
    /// Newest year of "done" first.
    DoneYear,
    /// Newest year of "released" first — matches the Roadmap release shape.
    ReleasedYear,
    /// Newest ISO week of last activity first — "what happened lately".
    LastActivityWeek,
}

impl GroupField {
    /// Every groupable date, in the order the filter panel shows them.
    pub const ALL: [GroupField; 8] = [
        GroupField::Off,
        GroupField::Added,
        GroupField::Edited,
        GroupField::LastActivity,
        GroupField::Done,
        GroupField::Released,
        GroupField::Due,
        GroupField::Start,
    ];

    /// Short label shown on the filter-panel selector.
    pub fn label(self) -> &'static str {
        match self {
            GroupField::Off => "off",
            GroupField::Added => "Added",
            GroupField::Edited => "Edited",
            GroupField::LastActivity => "Last activity",
            GroupField::Done => "Done",
            GroupField::Released => "Released",
            GroupField::Due => "Due",
            GroupField::Start => "Start",
        }
    }
}

impl GroupPeriod {
    /// Every group width, oldest-granularity first.
    pub const ALL: [GroupPeriod; 5] = [
        GroupPeriod::Day,
        GroupPeriod::Week,
        GroupPeriod::Month,
        GroupPeriod::Quarter,
        GroupPeriod::Year,
    ];

    /// Short label shown on the filter-panel selector.
    pub fn label(self) -> &'static str {
        match self {
            GroupPeriod::Day => "Day",
            GroupPeriod::Week => "Week",
            GroupPeriod::Month => "Month",
            GroupPeriod::Quarter => "Quarter",
            GroupPeriod::Year => "Year",
        }
    }
}

impl GroupPreset {
    /// Every shipped preset (drives the filter-panel preset chips).
    pub const ALL: [GroupPreset; 8] = [
        GroupPreset::AddedMonth,
        GroupPreset::AddedWeek,
        GroupPreset::AddedYear,
        GroupPreset::DoneMonth,
        GroupPreset::DoneWeek,
        GroupPreset::DoneYear,
        GroupPreset::ReleasedYear,
        GroupPreset::LastActivityWeek,
    ];

    /// Short label shown on the preset chip.
    pub fn label(self) -> &'static str {
        match self {
            GroupPreset::AddedMonth => "Added by month",
            GroupPreset::AddedWeek => "Added by week",
            GroupPreset::AddedYear => "Added by year",
            GroupPreset::DoneMonth => "Done by month",
            GroupPreset::DoneWeek => "Done by week",
            GroupPreset::DoneYear => "Done by year",
            GroupPreset::ReleasedYear => "Released by year",
            GroupPreset::LastActivityWeek => "Last activity by week",
        }
    }
}

impl CardFilter {
    fn vec_for(&mut self, section: FilterSection) -> &mut Vec<i64> {
        match section {
            FilterSection::Tag => &mut self.tags,
            FilterSection::Member => &mut self.members,
            FilterSection::Milestone => &mut self.milestones,
        }
    }

    /// Ids currently selected in `section` (drives chip highlighting).
    pub fn ids_of(&self, section: FilterSection) -> &[i64] {
        match section {
            FilterSection::Tag => &self.tags,
            FilterSection::Member => &self.members,
            FilterSection::Milestone => &self.milestones,
        }
    }

    /// Toggles `id` in the given section.
    pub fn toggle_id(&mut self, section: FilterSection, id: i64) {
        let ids = self.vec_for(section);
        if let Some(pos) = ids.iter().position(|x| *x == id) {
            ids.remove(pos);
        } else {
            ids.push(id);
        }
    }

    /// How many sections are active (drives the badge on the Filter button).
    pub fn active_count(&self) -> usize {
        let mut n = 0;
        if !self.tags.is_empty() {
            n += 1;
        }
        if !self.members.is_empty() {
            n += 1;
        }
        if !self.milestones.is_empty() {
            n += 1;
        }
        if !self.versions.is_empty() {
            n += 1;
        }
        if self.due != DueMode::Any {
            n += 1;
        }
        if self.hide_hidden {
            n += 1;
        }
        if !self.search_query.trim().is_empty() {
            n += 1;
        }
        if self.max_age_days > 0 {
            n += 1;
        }
        if self.limit > 0 {
            n += 1;
        }
        if self.from_date.is_some() || self.to_date.is_some() {
            n += 1;
        }
        if !self.state_filter.is_empty() {
            n += 1;
        }
        n
    }

    /// Toggles `field` in the search-field selection (drives the filter-panel
    /// checkboxes). An empty selection means "search every field".
    pub fn toggle_search_field(&mut self, field: SearchFields) {
        if let Some(pos) = self.search_fields.iter().position(|f| *f == field) {
            self.search_fields.remove(pos);
        } else {
            self.search_fields.push(field);
        }
    }

    // ------------------------------------------------------------- grouping --
    //
    // Grouping is not a filter: it never hides a card, it only decides the
    // order a list renders in. That is why none of these setters touch
    // `active_count()` and why `matches()` stays untouched.

    /// Whether a grouping is active at all.
    pub fn group_active(&self) -> bool {
        self.group_field != GroupField::Off
    }

    /// The raw timestamp behind the active grouping field for `t` ("" when the
    /// card has none). A card whose date was cleared while its switch is still
    /// on falls back to the current time — the same fail-open rule the due-date
    /// section of [`CardFilter::matches`] applies — so a group never silently
    /// swallows a card that the date filters already matched.
    pub fn group_date(&self, t: &Task, now_iso: &str) -> String {
        match self.group_field {
            GroupField::Off => String::new(),
            GroupField::Added => t.added_datetime.clone(),
            GroupField::Edited => t.edited_datetime.clone(),
            GroupField::LastActivity => t.last_activity_key().to_string(),
            GroupField::Done => enabled_date(&t.done_datetime, t.done, now_iso),
            GroupField::Released => enabled_date(&t.released_datetime, t.released, now_iso),
            GroupField::Due => enabled_date(&t.due_datetime, t.has_due_date, now_iso),
            GroupField::Start => enabled_date(&t.start_datetime, t.has_start_date, now_iso),
        }
    }

    /// Truncate an ISO-8601 timestamp to the active [`GroupPeriod`]. Week uses
    /// ISO-8601 weeks (Monday start, see [`iso_week`]) and quarter the
    /// calendar quarter, so both stay locale-free and timezone-free. Returns
    /// "" for anything without a parseable date, which puts the card in the
    /// single "no date" bucket.
    pub fn period_key(&self, raw: &str) -> String {
        if !has_date_prefix(raw) {
            return String::new();
        }
        match self.group_period {
            GroupPeriod::Day => raw[..10].to_string(),
            GroupPeriod::Week => iso_week(raw),
            GroupPeriod::Month => raw[..7].to_string(),
            GroupPeriod::Quarter => {
                let (_, month, _) = civil_from_parts(raw).unwrap_or((0, 0, 0));
                if month == 0 || month > 12 {
                    return String::new();
                }
                format!("{}-Q{}", &raw[..4], (month - 1) / 3 + 1)
            }
            GroupPeriod::Year => raw[..4].to_string(),
        }
    }

    /// The bucket `t` falls into: its group date truncated to the active
    /// [`GroupPeriod`], or "" when the card has no date for the field.
    pub fn group_bucket(&self, t: &Task, now_iso: &str) -> String {
        self.period_key(&self.group_date(t, now_iso))
    }


    /// Order two cards under the active grouping: bucket first (newest or
    /// oldest depending on [`CardFilter::group_descending`]), then the card's
    /// manual list position so cards inside one bucket keep their hand-placed
    /// order, then the id as a total tie-breaker.
    pub fn group_cmp(&self, a: &Task, b: &Task, now_iso: &str) -> std::cmp::Ordering {
        let ka = self.group_bucket(a, now_iso);
        let kb = self.group_bucket(b, now_iso);
        let by_bucket = if self.group_descending { kb.cmp(&ka) } else { ka.cmp(&kb) };
        if by_bucket != std::cmp::Ordering::Equal {
            return by_bucket;
        }
        let by_position = a.position.cmp(&b.position);
        if by_position != std::cmp::Ordering::Equal {
            return by_position;
        }
        a.id.cmp(&b.id)
    }

    /// Human-readable summary of the active grouping ("off" when there is
    /// none) for the filter panel heading.
    pub fn group_label(&self) -> String {
        if !self.group_active() {
            return "off".into();
        }
        format!(
            "{} by {} {}",
            self.group_field.label(),
            self.group_period.label(),
            if self.group_descending { "desc" } else { "asc" },
        )
    }

    /// Turn grouping on/off; turning it off also resets the direction so the
    /// next grouping starts oldest-first unless a preset says otherwise.
    pub fn set_group_field(&mut self, field: GroupField) {
        self.group_field = field;
        if field == GroupField::Off {
            self.group_descending = false;
        }
    }

    pub fn set_group_period(&mut self, period: GroupPeriod) {
        self.group_period = period;
    }

    /// Flip between oldest-first and newest-first buckets.
    pub fn toggle_group_direction(&mut self) {
        self.group_descending = !self.group_descending;
    }

    /// Apply one shipped preset: field, period and direction in one click.
    pub fn set_group_preset(&mut self, preset: GroupPreset) {
        match preset {
            GroupPreset::AddedMonth => self.set_group(GroupField::Added, GroupPeriod::Month, true),
            GroupPreset::AddedWeek => self.set_group(GroupField::Added, GroupPeriod::Week, true),
            GroupPreset::AddedYear => self.set_group(GroupField::Added, GroupPeriod::Year, true),
            GroupPreset::DoneMonth => self.set_group(GroupField::Done, GroupPeriod::Month, true),
            GroupPreset::DoneWeek => self.set_group(GroupField::Done, GroupPeriod::Week, true),
            GroupPreset::DoneYear => self.set_group(GroupField::Done, GroupPeriod::Year, true),
            GroupPreset::ReleasedYear => self.set_group(GroupField::Released, GroupPeriod::Year, true),
            GroupPreset::LastActivityWeek => self.set_group(GroupField::LastActivity, GroupPeriod::Week, true),
        }
    }

    pub fn set_group(&mut self, field: GroupField, period: GroupPeriod, descending: bool) {
        self.group_field = field;
        self.group_period = period;
        self.group_descending = descending;
    }

    /// Whether the current state matches `preset` exactly — drives the
    /// "already selected" styling on the preset chips.
    pub fn group_preset(&self, preset: GroupPreset) -> bool {
        match preset {
            GroupPreset::AddedMonth => self.group_field == GroupField::Added && self.group_period == GroupPeriod::Month && self.group_descending,
            GroupPreset::AddedWeek => self.group_field == GroupField::Added && self.group_period == GroupPeriod::Week && self.group_descending,
            GroupPreset::AddedYear => self.group_field == GroupField::Added && self.group_period == GroupPeriod::Year && self.group_descending,
            GroupPreset::DoneMonth => self.group_field == GroupField::Done && self.group_period == GroupPeriod::Month && self.group_descending,
            GroupPreset::DoneWeek => self.group_field == GroupField::Done && self.group_period == GroupPeriod::Week && self.group_descending,
            GroupPreset::DoneYear => self.group_field == GroupField::Done && self.group_period == GroupPeriod::Year && self.group_descending,
            GroupPreset::ReleasedYear => self.group_field == GroupField::Released && self.group_period == GroupPeriod::Year && self.group_descending,
            GroupPreset::LastActivityWeek => self.group_field == GroupField::LastActivity && self.group_period == GroupPeriod::Week && self.group_descending,
        }
    }



    /// Whether `t` is visible under this filter.
    ///
    /// `now_iso` is a UTC ISO-8601 timestamp (see the app's `now_utc`); the due
    /// checks compare strings, which is safe because ISO-8601 sorts
    /// chronologically.
    pub fn matches(&self, t: &Task, now_iso: &str) -> bool {
        if self.hide_hidden && t.hidden {
            return false;
        }
        if !self.tags.is_empty() && !t.tags.iter().any(|tag| self.tags.contains(&tag.id)) {
            return false;
        }
        if !self.members.is_empty() && !t.members.iter().any(|mem| self.members.contains(&mem.id)) {
            return false;
        }
        if !self.milestones.is_empty() && !t.milestones.iter().any(|ms| self.milestones.contains(&ms.id)) {
            return false;
        }
        if !self.versions.is_empty()
            && ![t.added_in_version.as_ref(), t.done_in_version.as_ref(), t.released_in_version.as_ref()]
                .into_iter().flatten().any(|version| self.versions.contains(version)) {
            return false;
        }
        match self.due {
            DueMode::Any => {}
            DueMode::Overdue => {
                let Some(due) = t.due_datetime.as_deref() else {
                    return false;
                };
                if !t.has_due_date || due >= now_iso {
                    return false;
                }
            }
            DueMode::Today => {
                let Some(due) = t.due_datetime.as_deref() else {
                    return false;
                };
                if !t.has_due_date || day_prefix(due) != day_prefix(now_iso) {
                    return false;
                }
            }
        }
        if self.max_age_days > 0 {
            let cutoff = subtract_days(&day_prefix(now_iso), u64::from(self.max_age_days));
            if let Some(cutoff) = cutoff {
                let task_day = day_prefix(t.last_activity_key());
                // Fail open: a card without a parseable timestamp is kept.
                if !task_day.is_empty() && task_day < cutoff {
                    return false;
                }
            }
        }
        if !self.search_query.trim().is_empty() && !search_matches(self, t) {
            return false;
        }
        true
    }

    /// Returns `true` when the card's state change event falls within the
    /// changelog date range and matches the optional state filter. Used by
    /// the changelog renderer to decide which events to include.
    pub fn matches_changelog_event(&self, task: &Task, event_datetime: Option<&str>) -> bool {
        // Date range filter
        if let Some(ref from) = self.from_date {
            if let Some(dt) = event_datetime {
                if dt < from {
                    return false;
                }
            } else {
                // No event datetime means the card was created before our range
                return false;
            }
        }
        if let Some(ref to) = self.to_date {
            if let Some(dt) = event_datetime {
                if dt >= to {
                    return false;
                }
            } else {
                // No event datetime means the card was created before our range
                return false;
            }
        }
        // State filter: only include events where the task's current state matches
        if !self.state_filter.is_empty() {
            let current_state = task.current_state();
            if !self.state_filter.iter().any(|s| s.eq_ignore_ascii_case(&current_state)) {
                return false;
            }
        }
        true
    }

    /// Returns `true` when the card was created within the changelog date range.
    pub fn matches_changelog_created(&self, task: &Task) -> bool {
        if let Some(ref from) = self.from_date {
            if !task.added_datetime.is_empty() && task.added_datetime < *from {
                return false;
            } else if task.added_datetime.is_empty() {
                return false;
            }
        }
        if let Some(ref to) = self.to_date {
            if !task.added_datetime.is_empty() && task.added_datetime >= *to {
                return false;
            } else if task.added_datetime.is_empty() {
                return false;
            }
        }
        true
    }

    /// Returns `true` when the card was marked done within the changelog date range.
    pub fn matches_changelog_done(&self, task: &Task) -> bool {
        if let Some(ref from) = self.from_date {
            if let Some(dt) = task.done_datetime.as_deref() {
                if dt < from {
                    return false;
                }
            } else {
                return false;
            }
        }
        if let Some(ref to) = self.to_date {
            if let Some(dt) = task.done_datetime.as_deref() {
                if dt >= to {
                    return false;
                }
            } else {
                return false;
            }
        }
        // State filter: only include done events if "done" is in the filter
        if !self.state_filter.is_empty() && !self.state_filter.iter().any(|s| s.eq_ignore_ascii_case("done")) {
            return false;
        }
        true
    }

    /// Returns `true` when the card was released within the changelog date range.
    pub fn matches_changelog_released(&self, task: &Task) -> bool {
        if let Some(ref from) = self.from_date {
            if let Some(dt) = task.released_datetime.as_deref() {
                if dt < from {
                    return false;
                }
            } else {
                return false;
            }
        }
        if let Some(ref to) = self.to_date {
            if let Some(dt) = task.released_datetime.as_deref() {
                if dt >= to {
                    return false;
                }
            } else {
                return false;
            }
        }
        // State filter: only include released events if "released" is in the filter
        if !self.state_filter.is_empty() && !self.state_filter.iter().any(|s| s.eq_ignore_ascii_case("released")) {
            return false;
        }
        true
    }

    /// Returns `true` when the card was moved to a new list within the changelog date range.
    pub fn matches_changelog_moved(&self, task: &Task) -> bool {
        if let Some(ref from) = self.from_date {
            if !task.edited_datetime.is_empty() && task.edited_datetime < *from {
                return false;
            } else if task.edited_datetime.is_empty() {
                return false;
            }
        }
        if let Some(ref to) = self.to_date {
            if !task.edited_datetime.is_empty() && task.edited_datetime >= *to {
                return false;
            } else if task.edited_datetime.is_empty() {
                return false;
            }
        }
        true
    }

    /// Human-readable summary of the enabled sections, for export headers.
    /// `None` when no section is active (the default filter).
    pub fn describe(&self) -> Option<String> {
        let ids = |values: &[i64]| values.iter().map(|id| id.to_string()).collect::<Vec<_>>().join(",");
        let mut parts: Vec<String> = Vec::new();
        if !self.tags.is_empty() {
            parts.push(format!("tags=[{}]", ids(&self.tags)));
        }
        if !self.members.is_empty() {
            parts.push(format!("members=[{}]", ids(&self.members)));
        }
        if !self.milestones.is_empty() {
            parts.push(format!("milestones=[{}]", ids(&self.milestones)));
        }
        if !self.versions.is_empty() {
            parts.push(format!("versions=[{}]", self.versions.join(", ")));
        }
        match self.due {
            DueMode::Any => {}
            DueMode::Overdue => parts.push("due=overdue".into()),
            DueMode::Today => parts.push("due=today".into()),
        }
        if self.hide_hidden {
            parts.push("hide-hidden".into());
        }
        if !self.search_query.trim().is_empty() {
            let fields = if self.search_fields.is_empty() {
                "all"
            } else {
                &self.search_fields.iter().map(|f| f.label()).collect::<Vec<_>>().join(",")
            };
            parts.push(format!("search=\"{}\" in {}", self.search_query.trim(), fields));
        }
        if self.max_age_days > 0 {
            parts.push(format!("updated within {}d", self.max_age_days));
        }
        if self.limit > 0 {
            parts.push(format!("limit {}", self.limit));
        }
        if let Some(ref from) = self.from_date {
            parts.push(format!("from={}", day_prefix(from)));
        }
        if let Some(ref to) = self.to_date {
            parts.push(format!("to={}", day_prefix(to)));
        }
        if !self.state_filter.is_empty() {
            parts.push(format!("state=[{}]", self.state_filter.join(",")));
        }
        if self.group_active() {
            parts.push(format!("group={}", self.group_label()));
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// First 10 chars of an ISO-8601 timestamp (`YYYY-MM-DD`).
pub fn day_prefix(iso: &str) -> String {
    iso.chars().take(10).collect()
}

/// Subtracts whole days from a `YYYY-MM-DD` date string using proleptic-Gregorian
/// calendar arithmetic (the model crate stays dependency-free and wasm-safe).
/// Returns `None` when the input is not a parseable ISO-8601 date prefix.
pub fn subtract_days(date: &str, days: u64) -> Option<String> {
    let (y, m, d) = civil_from_parts(date)?;
    let total = days_from_civil(y, m, d).saturating_sub(i64::try_from(days).ok()?);
    let (y, m, d) = civil_from_days(total);
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// Parses a `YYYY-MM-DD` prefix into civil date parts; `None` when malformed.
fn civil_from_parts(date: &str) -> Option<(i64, i64, i64)> {
    let bytes = date.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let y: i64 = std::str::from_utf8(&bytes[0..4]).ok()?.parse().ok()?;
    let m: i64 = std::str::from_utf8(&bytes[5..7]).ok()?.parse().ok()?;
    let d: i64 = std::str::from_utf8(&bytes[8..10]).ok()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// Inverse of [`days_from_civil`].
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}
/// The enabled value of an optional card date: the stored timestamp when one is
/// set, `fallback` when the card's switch is on but the date was cleared, and
/// "" when the card has no such date at all. Keeping the rule in one place is
/// what makes grouping and the date filters agree about which cards have a date.
fn enabled_date(raw: &Option<String>, enabled: bool, fallback: &str) -> String {
    match raw.as_deref().filter(|value| !value.is_empty()) {
        Some(value) => value.to_string(),
        None => if enabled { fallback.to_string() } else { String::new() },
    }
}

/// True when the value starts with a `YYYY-MM-DD` date, which is all the
/// grouping periods need; malformed values such as `not-a-date` never get
/// sliced into a fake bucket.
fn has_date_prefix(raw: &str) -> bool {
    let b = raw.as_bytes();
    if b.len() < 10 {
        return false;
    }
    let digit_at = |i: usize| -> bool { b[i] >= b'0' && b[i] <= b'9' };
    digit_at(0) && digit_at(1) && digit_at(2) && digit_at(3)
        && b[4] == b'-' && digit_at(5) && digit_at(6)
        && b[7] == b'-' && digit_at(8) && digit_at(9)
}


/// ISO-8601 week bucket for a `YYYY-MM-DD` prefix, as `YYYY-Www` (zero padded,
/// so plain string comparison orders weeks chronologically). A date belongs to
/// the year that owns the Thursday of its week, and week 1 is the week holding
/// the year's first Thursday — both reduce to pure arithmetic here because
/// `days_from_civil` counts from 1970-01-01 (a Thursday), which makes
/// `(days + 3) % 7` the Monday-based weekday index. Returns "" for malformed
/// input, so cards without a date land in one shared bucket.
pub fn iso_week(date: &str) -> String {
    let (y, m, d) = civil_from_parts(date).unwrap_or((0, 0, 0));
    if y == 0 {
        return String::new();
    }
    let days = days_from_civil(y, m, d);
    // `(days + 3) % 7` is the Monday-based weekday index (1970-01-01 is a
    // Thursday), so stepping back by it lands on the week's Monday and +3 on
    // its Thursday — the day that decides which year owns the week.
    let thursday = days - (days + 3).rem_euclid(7) + 3;
    let (iso_year, _, _) = civil_from_days(thursday);
    let jan1 = days_from_civil(iso_year, 1, 1);
    let first_thursday = jan1 + (3 - (jan1 + 3).rem_euclid(7)).rem_euclid(7);
    let week = (thursday - first_thursday) / 7 + 1;
    format!("{iso_year:04}-W{week:02}")
}



/// Case-insensitive word search over the enabled [`SearchFields`] (card 124).
/// The query is split on whitespace and a card matches when *every* word
/// appears in at least one enabled field — so "login bug" finds a card named
/// "Login" tagged "Bug", and word order never matters. A phrase in double
/// quotes (`"api key"`) stays one word. An empty `search_fields` selection
/// means every field is searched.
fn search_matches(filter: &CardFilter, t: &Task) -> bool {
    let words = search_words(&filter.search_query);
    if words.is_empty() {
        return true;
    }
    let fields = &filter.search_fields;
    // Lower-case each enabled field once per card, not once per word.
    let mut haystacks: Vec<String> = Vec::new();
    if SearchFields::Name.enabled(fields) {
        haystacks.push(t.name.to_lowercase());
    }
    if SearchFields::Description.enabled(fields) {
        if let Some(d) = t.description.as_deref() {
            haystacks.push(d.to_lowercase());
        }
    }
    if SearchFields::Checklists.enabled(fields) {
        for c in &t.checklists {
            haystacks.push(c.name.to_lowercase());
            haystacks.extend(c.todos.iter().map(|todo| todo.name.to_lowercase()));
        }
    }
    if SearchFields::Comments.enabled(fields) {
        haystacks.extend(t.comments.iter().map(|c| c.message.to_lowercase()));
    }
    if SearchFields::Tags.enabled(fields) {
        haystacks.extend(t.tags.iter().map(|tag| tag.name.to_lowercase()));
    }
    words.iter().all(|w| haystacks.iter().any(|h| h.contains(w.as_str())))
}

/// Splits a search query into lower-case words. Whitespace separates words;
/// text inside double quotes is kept together as one phrase. Empty pieces
/// (stray quotes, extra spaces) are dropped.
pub fn search_words(query: &str) -> Vec<String> {
    let mut words = Vec::new();
    for (i, part) in query.split('"').enumerate() {
        // Odd pieces sit between a pair of quotes: one phrase.
        if i % 2 == 1 {
            let phrase = part.trim().to_lowercase();
            if !phrase.is_empty() {
                words.push(phrase);
            }
        } else {
            words.extend(part.split_whitespace().map(str::to_lowercase));
        }
    }
    words
}

/// The row filter a paged list load is requested with: the board's card
/// filter plus the list-header search of that one column. The backend applies
/// it before paging, so page offsets and totals count only matching cards and
/// matches deep in a long list are found without loading the cards before them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageFilter {
    /// The board filter. Only its row-matching sections are used; grouping
    /// and export-only fields are ignored here.
    #[serde(default)]
    pub filter: CardFilter,
    /// The column's own search (list-header Search button); empty = none.
    #[serde(default)]
    pub list_query: String,
}

impl PageFilter {
    /// Builds the page filter for one column, keeping only the sections that
    /// decide whether a card is shown. Returns `None` when nothing filters
    /// rows, so callers keep the plain (cheaper) unfiltered page path.
    pub fn for_list(filter: &CardFilter, list_query: Option<&str>) -> Option<PageFilter> {
        let rows = CardFilter {
            tags: filter.tags.clone(),
            members: filter.members.clone(),
            milestones: filter.milestones.clone(),
            versions: filter.versions.clone(),
            due: filter.due,
            hide_hidden: filter.hide_hidden,
            search_query: filter.search_query.trim().to_string(),
            search_fields: if filter.search_query.trim().is_empty() { Vec::new() } else { filter.search_fields.clone() },
            max_age_days: filter.max_age_days,
            ..Default::default()
        };
        let list_query = list_query.map(str::trim).unwrap_or_default().to_string();
        let page = PageFilter { filter: rows, list_query };
        page.is_active().then_some(page)
    }

    /// Whether this filter hides any card at all.
    pub fn is_active(&self) -> bool {
        self.filter.active_count() > 0 || !search_words(&self.list_query).is_empty()
    }

    /// Whether card `t` passes both the board filter and the column search.
    pub fn matches(&self, t: &Task, now_iso: &str) -> bool {
        if !self.filter.matches(t, now_iso) {
            return false;
        }
        if search_words(&self.list_query).is_empty() {
            return true;
        }
        let list_search = CardFilter { search_query: self.list_query.clone(), ..Default::default() };
        search_matches(&list_search, t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Checklist, Comment, Member, Milestone, Tag, Todo};

    const NOW: &str = "2026-08-27T12:00:00Z";

    fn base_task() -> Task {
        let mut t = Task::default();
        t.id = 1;
        t.name = "Base task".into();
        t
    }

    fn tag_with(id: i64) -> Tag {
        let mut t = Tag::default();
        t.id = id;
        t.name = format!("tag{id}");
        t
    }

    #[test]
    fn no_filter_shows_everything() {
        let f = CardFilter::default();
        assert!(f.matches(&base_task(), NOW));
        assert_eq!(f.active_count(), 0);
        assert!(f.describe().is_none());
    }

    #[test]
    fn tag_filter_is_any_of_and_toggles() {
        let mut t = base_task();
        t.tags.push(tag_with(1));
        t.tags.push(tag_with(2));
        let bare = base_task();

        let mut f = CardFilter::default();
        f.toggle_id(FilterSection::Tag, 2);
        assert!(f.matches(&t, NOW));
        assert!(!f.matches(&bare, NOW));
        assert_eq!(f.active_count(), 1);

        // Second selected tag: any-of still matches.
        f.toggle_id(FilterSection::Tag, 3);
        assert!(f.matches(&t, NOW));
        // Toggling the same id again removes it (back to tag[2] only).
        f.toggle_id(FilterSection::Tag, 2);
        assert_eq!(f.tags, vec![3]);
    }

    #[test]
    fn member_and_milestone_filters() {
        let mut t = base_task();
        let mut mem = Member::default();
        mem.id = 7;
        mem.name = "Rita".into();
        t.members.push(mem);
        let mut ms = Milestone::default();
        ms.id = 9;
        ms.name = "v1.0".into();
        t.milestones.push(ms);

        let by_member = CardFilter { members: vec![7], ..Default::default() };
        assert!(by_member.matches(&t, NOW));
        let other_member = CardFilter { members: vec![8], ..Default::default() };
        assert!(!other_member.matches(&t, NOW));

        let by_ms = CardFilter { milestones: vec![9], ..Default::default() };
        assert!(by_ms.matches(&t, NOW));
    }

    #[test]
    fn overdue_filter_needs_past_due_date() {
        let mut past = base_task();
        past.has_due_date = true;
        past.due_datetime = Some("2026-08-27T11:59:59Z".into());
        let mut future = base_task();
        future.has_due_date = true;
        future.due_datetime = Some("2026-08-27T12:00:01Z".into());

        let f = CardFilter { due: DueMode::Overdue, ..Default::default() };
        assert!(f.matches(&past, NOW));
        assert!(!f.matches(&future, NOW));
        assert!(!f.matches(&base_task(), NOW), "no due date at all");
    }

    #[test]
    fn today_filter_uses_utc_day_prefix() {
        let mut same_day = base_task();
        same_day.has_due_date = true;
        same_day.due_datetime = Some("2026-08-27T23:59:59Z".into());
        let mut other_day = base_task();
        other_day.has_due_date = true;
        other_day.due_datetime = Some("2026-08-26T23:59:59Z".into());

        let f = CardFilter { due: DueMode::Today, ..Default::default() };
        assert!(f.matches(&same_day, NOW));
        assert!(!f.matches(&other_day, NOW));
    }

    #[test]
    fn hide_hidden_only_affects_flagged_cards() {
        let mut hidden = base_task();
        hidden.hidden = true;
        let visible = base_task();

        let on = CardFilter { hide_hidden: true, ..Default::default() };
        assert!(!on.matches(&hidden, NOW));
        assert!(on.matches(&visible, NOW));
        assert_eq!(on.active_count(), 1);

        assert!(CardFilter::default().matches(&hidden, NOW));
    }

    #[test]
    fn sections_combine_with_and() {
        let mut t = base_task();
        t.tags.push(tag_with(1));
        t.has_due_date = true;
        t.due_datetime = Some("2026-08-27T09:00:00Z".into()); // overdue, due today

        let both_ok = CardFilter { tags: vec![1], due: DueMode::Overdue, ..Default::default() };
        assert!(both_ok.matches(&t, NOW));

        // Tag section fails even though the due section passes.
        let tag_fails = CardFilter { tags: vec![2], due: DueMode::Overdue, ..Default::default() };
        assert!(!tag_fails.matches(&t, NOW));
    }

    #[test]
    fn describe_lists_only_active_sections() {
        let f = CardFilter {
            tags: vec![1, 2],
            due: DueMode::Overdue,
            hide_hidden: true,
            ..Default::default()
        };
        assert_eq!(f.describe().as_deref(), Some("tags=[1,2], due=overdue, hide-hidden"));

        let versions = CardFilter { versions: vec!["0.9.0".into()], ..Default::default() };
        assert_eq!(versions.describe().as_deref(), Some("versions=[0.9.0]"));
    }

    #[test]
    fn due_mode_serde_is_lowercase_for_api_clients() {
        let f: CardFilter = serde_json::from_str(r#"{"due":"overdue"}"#).unwrap();
        assert_eq!(f.due, DueMode::Overdue);
        let json = serde_json::to_string(&CardFilter { due: DueMode::Today, ..Default::default() }).unwrap();
        assert!(json.contains(r#""due":"today""#), "{json}");
    }

    #[test]
    fn search_matches_name_case_insensitively() {
        let t = base_task(); // name "Base task"
        let f = CardFilter { search_query: "base".into(), ..Default::default() };
        assert!(f.matches(&t, NOW));
        let miss = CardFilter { search_query: "zzz".into(), ..Default::default() };
        assert!(!miss.matches(&t, NOW));
    }

    #[test]
    fn empty_search_query_matches_everything() {
        let t = base_task();
        let f = CardFilter { search_query: "   ".into(), ..Default::default() };
        assert!(f.matches(&t, NOW), "blank query is a no-op");
        assert_eq!(f.active_count(), 0);
    }

    #[test]
    fn empty_field_selection_searches_all_fields() {
        let mut t = base_task();
        t.description = Some("fix the login bug".into());
        // No search_fields set -> all fields searched, so description matches.
        let f = CardFilter { search_query: "login".into(), ..Default::default() };
        assert!(f.matches(&t, NOW));
    }

    #[test]
    fn field_selection_limits_which_fields_are_searched() {
        let mut t = base_task();
        t.description = Some("fix the login bug".into());
        // Only name is enabled -> description match must NOT count.
        let only_name = CardFilter { search_query: "login".into(), search_fields: vec![SearchFields::Name], ..Default::default() };
        assert!(!only_name.matches(&t, NOW));
        // Enabling description makes it match again.
        let name_and_desc = CardFilter { search_query: "login".into(), search_fields: vec![SearchFields::Name, SearchFields::Description], ..Default::default() };
        assert!(name_and_desc.matches(&t, NOW));
    }

    #[test]
    fn search_matches_checklists_comments_and_tags() {
        let mut t = base_task();
        let mut checklist = Checklist::default();
        checklist.name = "Steps".into();
        let mut todo = Todo::default();
        todo.name = "wire up the router".into();
        checklist.todos.push(todo);
        t.checklists.push(checklist);

        let mut comment = Comment::default();
        comment.message = "blocked on the api key".into();
        t.comments.push(comment);

        let mut tag = Tag::default();
        tag.name = "networking".into();
        t.tags.push(tag);

        // Each field is found when enabled.
        assert!(CardFilter { search_query: "router".into(), ..Default::default() }.matches(&t, NOW));
        assert!(CardFilter { search_query: "api key".into(), ..Default::default() }.matches(&t, NOW));
        assert!(CardFilter { search_query: "networking".into(), ..Default::default() }.matches(&t, NOW));

        // Restrict to name only -> none of the above match.
        let only_name = CardFilter { search_query: "router".into(), search_fields: vec![SearchFields::Name], ..Default::default() };
        assert!(!only_name.matches(&t, NOW));
    }

    #[test]
    fn search_words_must_all_match_in_any_field() {
        let mut t = base_task();
        t.name = "Login screen".into();
        t.tags = vec![Tag { name: "Bug".into(), ..tag_with(1) }];
        let hit = |q: &str| CardFilter { search_query: q.into(), ..Default::default() }.matches(&t, NOW);
        assert!(hit("login bug"), "words may sit in different fields");
        assert!(hit("BUG   login"), "order and case never matter");
        assert!(!hit("login crash"), "every word has to match");
        assert!(hit("\"login screen\""), "a quoted phrase stays one word");
        assert!(!hit("\"screen login\""), "a quoted phrase keeps its order");
    }

    #[test]
    fn search_words_split_on_spaces_and_quotes() {
        assert_eq!(search_words("  Api  \"Key Store\" x "), vec!["api", "key store", "x"]);
        assert!(search_words("  \"\"  ").is_empty());
    }

    #[test]
    fn page_filter_is_none_without_row_filters() {
        assert!(PageFilter::for_list(&CardFilter::default(), None).is_none());
        assert!(PageFilter::for_list(&CardFilter::default(), Some("   ")).is_none());
        // Grouping orders rows but hides none, so it is not a page filter.
        let grouped = CardFilter { group_field: GroupField::Added, ..Default::default() };
        assert!(PageFilter::for_list(&grouped, None).is_none());
    }

    #[test]
    fn page_filter_combines_board_filter_and_list_search() {
        let mut t = base_task();
        t.name = "Fix login".into();
        t.tags = vec![tag_with(7)];
        let board = CardFilter { tags: vec![7], ..Default::default() };
        let page = PageFilter::for_list(&board, Some("login")).unwrap();
        assert!(page.matches(&t, NOW));
        let miss = PageFilter::for_list(&board, Some("export")).unwrap();
        assert!(!miss.matches(&t, NOW));
        let wrong_tag = PageFilter::for_list(&CardFilter { tags: vec![8], ..Default::default() }, Some("login")).unwrap();
        assert!(!wrong_tag.matches(&t, NOW));
    }

    #[test]
    fn page_filter_drops_grouping_and_export_only_fields() {
        let f = CardFilter {
            search_query: " bug ".into(),
            group_field: GroupField::Done,
            limit: 5,
            state_filter: vec!["done".into()],
            ..Default::default()
        };
        let page = PageFilter::for_list(&f, None).unwrap();
        assert_eq!(page.filter.search_query, "bug");
        assert_eq!(page.filter.group_field, GroupField::Off);
        assert_eq!(page.filter.limit, 0);
        assert!(page.filter.state_filter.is_empty());
    }

    #[test]
    fn toggle_search_field_adds_and_removes() {
        let mut f = CardFilter::default();
        f.toggle_search_field(SearchFields::Comments);
        assert_eq!(f.search_fields, vec![SearchFields::Comments]);
        f.toggle_search_field(SearchFields::Comments);
        assert!(f.search_fields.is_empty());
    }

    #[test]
    fn search_counts_as_active_section_and_describes() {
        let f = CardFilter { search_query: "login".into(), ..Default::default() };
        assert_eq!(f.active_count(), 1);
        assert_eq!(f.describe().as_deref(), Some("search=\"login\" in all"));

        let scoped = CardFilter { search_query: "login".into(), search_fields: vec![SearchFields::Name, SearchFields::Tags], ..Default::default() };
        assert_eq!(scoped.describe().as_deref(), Some("search=\"login\" in name,tags"));
    }

    #[test]
    fn search_serde_round_trips_lowercase_field_names() {
        let f: CardFilter = serde_json::from_str(r#"{"search_query":"x","search_fields":["name","comments"]}"#).unwrap();
        assert_eq!(f.search_fields, vec![SearchFields::Name, SearchFields::Comments]);
        // Partial filter without search fields still deserializes (defaults empty).
        let partial: CardFilter = serde_json::from_str(r#"{"due":"overdue"}"#).unwrap();
        assert!(partial.search_query.is_empty());
        assert!(partial.search_fields.is_empty());
    }

    #[test]
    fn subtract_days_handles_calendar_boundaries() {
        assert_eq!(subtract_days("2026-09-07", 1).as_deref(), Some("2026-09-06"));
        assert_eq!(subtract_days("2026-03-01", 1).as_deref(), Some("2026-02-28"), "non-leap year");
        assert_eq!(subtract_days("2024-03-01", 1).as_deref(), Some("2024-02-29"), "leap year");
        assert_eq!(subtract_days("2026-01-01", 1).as_deref(), Some("2025-12-31"));
        assert_eq!(subtract_days("2026-01-01", 365).as_deref(), Some("2025-01-01"));
        assert_eq!(subtract_days("not-a-date", 1), None);
        assert_eq!(subtract_days("", 1), None);
    }

    #[test]
    fn max_age_days_filters_by_last_activity() {
        let now = "2026-09-07T18:35:00.000Z";
        let mut fresh = base_task();
        fresh.last_activity_datetime = "2026-09-06T08:00:00.000Z".into(); // 1 day ago
        let mut stale = base_task();
        stale.id = 2;
        stale.last_activity_datetime = "2026-08-20T08:00:00.000Z".into(); // 18 days ago

        let f = CardFilter { max_age_days: 7, ..Default::default() };
        assert!(f.matches(&fresh, now));
        assert!(!f.matches(&stale, now));

        // Disabled by default.
        assert!(CardFilter::default().matches(&stale, now));
    }

    #[test]
    fn max_age_days_falls_back_to_edited_and_added() {
        let now = "2026-09-07T18:35:00.000Z";
        let f = CardFilter { max_age_days: 7, ..Default::default() };

        let mut edited_only = base_task();
        edited_only.edited_datetime = "2026-09-05T08:00:00.000Z".into(); // 2 days ago
        assert!(f.matches(&edited_only, now));

        let mut added_only = base_task();
        added_only.added_datetime = "2026-08-01T08:00:00.000Z".into(); // 37 days ago
        assert!(!f.matches(&added_only, now));

        // No parseable timestamp at all -> fail open (card is kept).
        let bare = base_task();
        assert!(f.matches(&bare, now));
    }

    #[test]
    fn max_age_and_limit_describe_count_and_round_trip() {
        let f = CardFilter { max_age_days: 14, limit: 25, ..Default::default() };
        assert_eq!(f.active_count(), 2);
        assert_eq!(f.describe().as_deref(), Some("updated within 14d, limit 25"));

        // Partial JSON from API/CLI clients deserializes with defaults.
        let partial: CardFilter = serde_json::from_str(r#"{"max_age_days":7,"limit":3}"#).unwrap();
        assert_eq!(partial.max_age_days, 7);
        assert_eq!(partial.limit, 3);
    }
    // ---------------------------------------------------------------- grouping

    #[test]
    fn grouping_defaults_to_manual_order() {
        let f = CardFilter::default();
        assert_eq!(f.group_field, GroupField::Off);
        assert_eq!(f.group_period, GroupPeriod::Month);
        assert!(!f.group_descending);
        assert!(!f.group_active());
        assert_eq!(f.group_label(), "off");
        // Grouping is not a filter section, so it never moves the badge count.
        assert_eq!(f.active_count(), 0);
    }

    #[test]
    fn group_period_keys_truncate_without_a_calendar_library() {
        // 2026-01-01 is a Thursday, so it opens ISO week 1 of 2026.
        let day = CardFilter { group_period: GroupPeriod::Day, ..Default::default() };
        let week = CardFilter { group_period: GroupPeriod::Week, ..Default::default() };
        let month = CardFilter { group_period: GroupPeriod::Month, ..Default::default() };
        let quarter = CardFilter { group_period: GroupPeriod::Quarter, ..Default::default() };
        let year = CardFilter { group_period: GroupPeriod::Year, ..Default::default() };
        assert_eq!(day.period_key("2026-01-01T09:00:00.000Z"), "2026-01-01");
        assert_eq!(week.period_key("2026-01-01T09:00:00.000Z"), "2026-W01");
        assert_eq!(month.period_key("2026-01-01T09:00:00.000Z"), "2026-01");
        assert_eq!(quarter.period_key("2026-01-01T09:00:00.000Z"), "2026-Q1");
        assert_eq!(year.period_key("2026-01-01T09:00:00.000Z"), "2026");
        // 2023-12-25 is the Monday and 2023-12-31 the Sunday of the same week,
        // whose Thursday (2023-12-28) still sits in 2023 -> week 52.
        assert_eq!(week.period_key("2023-12-25T09:00:00.000Z"), "2023-W52");
        assert_eq!(week.period_key("2023-12-31T09:00:00.000Z"), "2023-W52");
        // 2027-01-01 is a Friday, so it belongs to the last ISO week of 2026.
        assert_eq!(week.period_key("2027-01-01T09:00:00.000Z"), "2026-W53");
        // Zero padding keeps string comparison chronological across years.
        assert!("2023-W52" < "2024-W01");
        // Malformed or missing dates land in the single empty bucket.
        assert_eq!(month.period_key(""), "");
        assert_eq!(month.period_key("not-a-date"), "");
    }

    #[test]
    fn group_date_reads_only_enabled_fields_and_falls_back_like_date_for() {
        let mut t = base_task();
        t.done = true;
        t.has_due_date = true;
        assert_eq!(
            CardFilter { group_field: GroupField::Done, ..Default::default() }.group_date(&t, NOW),
            NOW,
        );
        assert_eq!(
            CardFilter { group_field: GroupField::Due, ..Default::default() }.group_date(&t, NOW),
            NOW,
        );
        // A disabled date field is never read, even when the card is done.
        let bare = base_task();
        assert_eq!(
            CardFilter { group_field: GroupField::Done, ..Default::default() }.group_date(&bare, NOW),
            "",
        );
        assert_eq!(CardFilter::default().group_date(&t, NOW), "");
    }

    #[test]
    fn group_cmp_buckets_then_keeps_manual_order_inside_a_bucket() {
        let mut older = base_task();
        older.position = 3;
        older.added_datetime = "2026-07-01T09:00:00.000Z".into();
        let mut newer = base_task();
        newer.id = 2;
        newer.position = 1;
        newer.added_datetime = "2026-09-01T09:00:00.000Z".into();
        let mut undated = base_task();
        undated.id = 3;
        undated.position = 0;

        let asc = CardFilter { group_field: GroupField::Added, ..Default::default() };
        assert_eq!(asc.group_cmp(&older, &newer, NOW), std::cmp::Ordering::Less);
        // Cards without a date sort first when ascending.
        assert_eq!(asc.group_cmp(&undated, &older, NOW), std::cmp::Ordering::Less);
        let desc = CardFilter {
            group_field: GroupField::Added,
            group_descending: true,
            ..Default::default()
        };
        assert_eq!(desc.group_cmp(&older, &newer, NOW), std::cmp::Ordering::Greater);

        // Same bucket: the manual position decides, so groups stay hand-placed.
        let mut same_bucket_a = base_task();
        same_bucket_a.added_datetime = "2026-09-02T09:00:00.000Z".into();
        let mut same_bucket_b = base_task();
        same_bucket_b.id = 4;
        same_bucket_b.added_datetime = "2026-09-20T09:00:00.000Z".into();
        assert_eq!(asc.group_cmp(&same_bucket_a, &same_bucket_b, NOW), std::cmp::Ordering::Less);
    }

    #[test]
    fn group_presets_fix_field_period_and_direction() {
        let mut f = CardFilter::default();
        f.set_group_preset(GroupPreset::DoneMonth);
        assert_eq!(f.group_field, GroupField::Done);
        assert_eq!(f.group_period, GroupPeriod::Month);
        assert!(f.group_descending);
        assert!(f.group_preset(GroupPreset::DoneMonth));
        assert!(!f.group_preset(GroupPreset::AddedMonth));
        // Presets are a starting point: fine-tuning keeps grouping alive.
        f.set_group_period(GroupPeriod::Quarter);
        assert!(!f.group_preset(GroupPreset::DoneMonth));
        assert!(f.group_active());
        f.toggle_group_direction();
        assert!(!f.group_descending);
        f.set_group_field(GroupField::Off);
        assert!(!f.group_active());
        assert!(!f.group_descending);
    }

    #[test]
    fn grouping_describes_itself_without_counting_as_a_filter_section() {
        let f = CardFilter {
            group_field: GroupField::Added,
            group_period: GroupPeriod::Week,
            group_descending: true,
            ..Default::default()
        };
        assert_eq!(f.active_count(), 0);
        assert_eq!(f.describe().as_deref(), Some("group=Added by Week desc"));
        // Combined with a real section the group part sorts last.
        let both = CardFilter { group_field: GroupField::Done, hide_hidden: true, ..Default::default() };
        assert_eq!(both.active_count(), 1);
        assert_eq!(both.describe().as_deref(), Some("hide-hidden, group=Done by Month asc"));
    }

    #[test]
    fn grouping_serde_round_trips_and_defaults_when_absent() {
        let f: CardFilter = serde_json::from_str(
            r#"{"group_field":"last-activity","group_period":"quarter","group_descending":true}"#
        ).unwrap();
        assert_eq!(f.group_field, GroupField::LastActivity);
        assert_eq!(f.group_period, GroupPeriod::Quarter);
        assert!(f.group_descending);
        // Older saved filters load unchanged with grouping off.
        let legacy: CardFilter = serde_json::from_str(r#"{"hide_hidden":true}"#).unwrap();
        assert_eq!(legacy.group_field, GroupField::Off);
        assert_eq!(legacy.group_period, GroupPeriod::Month);
        assert!(!legacy.group_descending);
    }



}


