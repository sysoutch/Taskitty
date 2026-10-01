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
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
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

/// Case-insensitive substring search over the enabled [`SearchFields`] (card
/// 124). A card matches when the query appears in *any* enabled field. An empty
/// `search_fields` selection means every field is searched.
fn search_matches(filter: &CardFilter, t: &Task) -> bool {
    let needle = filter.search_query.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    let fields = &filter.search_fields;
    if SearchFields::Name.enabled(fields) && t.name.to_lowercase().contains(&needle) {
        return true;
    }
    if SearchFields::Description.enabled(fields)
        && t.description.as_deref().map(|d| d.to_lowercase()).unwrap_or_default().contains(&needle)
    {
        return true;
    }
    if SearchFields::Checklists.enabled(fields)
        && t.checklists.iter().any(|c| {
            c.name.to_lowercase().contains(&needle)
                || c.todos.iter().any(|todo| todo.name.to_lowercase().contains(&needle))
        })
    {
        return true;
    }
    if SearchFields::Comments.enabled(fields)
        && t.comments.iter().any(|c| c.message.to_lowercase().contains(&needle))
    {
        return true;
    }
    if SearchFields::Tags.enabled(fields)
        && t.tags.iter().any(|tag| tag.name.to_lowercase().contains(&needle))
    {
        return true;
    }
    false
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
}


