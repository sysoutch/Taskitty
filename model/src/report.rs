//! Unity-style progress reporter: generated Progress report, Changelog, and Roadmap text from one database snapshot, with report-local filters. This module mirrors the frontend `frontend/src/report.rs` logic but returns plain Markdown strings suitable for API/CLI consumption (e.g. cmdExportChangelog).
use std::collections::BTreeMap;
use chrono::{Datelike, Timelike};
use serde::{Deserialize, Serialize};
use crate::tag::Tag;
use crate::milestone::Milestone;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportTask {
    pub id: i64,
    pub board_id: i64,
    pub board_name: String,
    pub list_name: String,
    pub name: String,
    pub description: Option<String>,
    pub hidden: bool,
    pub list_hidden: bool,
    pub done: bool,
    pub released: bool,
    pub added_datetime: Option<String>,
    pub done_in_version: Option<String>,
    pub released_in_version: Option<String>,
    pub done_datetime: Option<String>,
    pub released_datetime: Option<String>,
    pub done_message: Option<String>,
    pub cover_attachment_id: Option<i64>,
    pub tags: Vec<Tag>,
    pub milestones: Vec<Milestone>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReportKind { Progress, Changelog, Roadmap }
impl ReportKind {
    pub fn label(self) -> &'static str {
        match self { Self::Progress => "Progress report", Self::Changelog => "Changelog", Self::Roadmap => "Roadmap" }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RoadmapDate { Added, Done, Released }
impl RoadmapDate {
    pub fn label(self) -> &'static str { match self { Self::Added => "Added", Self::Done => "Done", Self::Released => "Released" } }
    pub fn date<'a>(self, task: &'a ReportTask) -> Option<&'a str> {
        match self { Self::Added => task.added_datetime.as_deref(), Self::Done => task.done_datetime.as_deref(), Self::Released => task.released_datetime.as_deref() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RoadmapOrder { OldestFirst, NewestFirst }
impl RoadmapOrder { pub fn label(self) -> &'static str { match self { Self::OldestFirst => "Oldest first", Self::NewestFirst => "Newest first" } } }

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RoadmapPeriod { Hour, Day, Week, Month, Quarter }
impl RoadmapPeriod {
    pub fn label(self) -> &'static str { match self { Self::Hour => "Hour", Self::Day => "Day", Self::Week => "Week", Self::Month => "Month", Self::Quarter => "Quarter" } }
    pub fn key(self, date: Option<&str>) -> String {
        let Some(raw) = date else { return "Unscheduled".into(); };
        if self == Self::Hour {
            for fmt in ["%Y-%m-%dT%H:%M:%S%.f%Z", "%Y-%m-%d %H:%M:%S%.f"] {
                if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(raw, fmt) {
                    return format!("{:04}-{:02}-{:02} {:02}:00", dt.year(), dt.month(), dt.day(), dt.hour());
                }
            }
            return raw.get(..13).map(|s| s.replace("T", " ")).unwrap_or_else(|| raw.to_string());
        }
        let Some(ds) = raw.get(..10) else { return "Unscheduled".into(); };
        let Ok(date) = chrono::NaiveDate::parse_from_str(ds, "%Y-%m-%d") else { return ds.into() };
        match self {
            Self::Hour => unreachable!("hour keys returned above"),
            Self::Day => format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day()),
            Self::Week => { let w = date.iso_week(); format!("{} W{:02}", w.year(), w.week()) }
            Self::Month => format!("{:04}-{:02}", date.year(), date.month()),
            Self::Quarter => format!("{} Q{}", date.year(), (date.month0() / 3) + 1),
        }
    }
}

#[derive(Clone, Default)]
pub struct ReportFilter {
    pub all_boards: bool,
    pub boards: Vec<i64>,
    pub tags: Vec<String>,
    pub milestones: Vec<i64>,
    pub versions: Vec<String>,
    pub date: String,
    pub include_upcoming: bool,
    pub include_hidden_cards: bool,
    pub include_hidden_lists: bool,
    pub prefer_done_message: bool,
}

impl ReportFilter {
    pub fn visible<'a>(&self, rows: &'a [ReportTask]) -> Vec<&'a ReportTask> {
        rows.iter()
            .filter(|t| {
                (self.all_boards || self.boards.contains(&t.board_id))
                    && (self.tags.is_empty()
                        || t.tags.iter().any(|tag| self.tags.contains(&tag.name)))
                    && (self.milestones.is_empty()
                        || t.milestones.iter().any(|ms| self.milestones.contains(&ms.id)))
                    && (self.versions.is_empty()
                        || t.done_in_version.as_ref().is_some_and(|v| self.versions.contains(v))
                        || t.released_in_version.as_ref().is_some_and(|v| self.versions.contains(v)))
                    && (self.include_hidden_cards || !t.hidden)
                    && (self.include_hidden_lists || !t.list_hidden)
                    && (self.date.is_empty()
                        || t.done_datetime.as_ref().is_some_and(|d| d.starts_with(&self.date))
                        || t.added_datetime.as_ref().is_some_and(|d| d.starts_with(&self.date))
                        || t.released_datetime.as_ref().is_some_and(|d| d.starts_with(&self.date)))
            })
            .collect()
    }

    pub fn toggle(values: &mut Vec<String>, value: String) {
        if let Some(i) = values.iter().position(|v| v == &value) {
            values.remove(i);
        } else {
            values.push(value);
        }
    }
}

fn version(t: &ReportTask) -> String {
    t.released_in_version.clone().or_else(|| t.done_in_version.clone())
        .filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "Unversioned".into())
}

fn tag_groups<'a>(tasks: &[&'a ReportTask]) -> BTreeMap<String, Vec<&'a ReportTask>> {
    let mut groups = BTreeMap::new();
    for task in tasks {
        if task.tags.is_empty() {
            groups.entry("Other".into()).or_insert_with(Vec::new).push(*task);
        } else {
            groups.entry("Other".into()).or_insert_with(Vec::new).push(*task);
            for tag in &task.tags {
                groups.entry(tag.name.clone()).or_insert_with(Vec::new).push(*task);
            }
        }
    }
    groups
}

fn task_label(task: &ReportTask, prefer_done_message: bool) -> String {
    if prefer_done_message {
        task.done_message.clone().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| task.name.clone())
    } else {
        task.name.clone()
    }
}

fn progress_version_groups<'a>(visible: &[&'a ReportTask]) -> BTreeMap<String, Vec<&'a ReportTask>> {
    let mut versions: BTreeMap<String, Vec<&ReportTask>> = BTreeMap::new();
    for task in visible.iter().copied().filter(|t| t.released || t.done) {
        versions.entry(version(task)).or_default().push(task);
    }
    versions
}

fn upcoming_tasks<'a>(visible: &[&'a ReportTask]) -> Vec<&'a ReportTask> {
    visible.iter().copied().filter(|t| !t.done && !t.released).collect()
}

pub fn report_text(kind: ReportKind, f: &ReportFilter, rows: &[ReportTask]) -> String {
    let visible = f.visible(rows);
    if visible.is_empty() {
        return format!("## Taskitty {}\n\n_No tasks match the current report filters._\n", kind.label());
    }
    let mut out = format!("## Taskitty {}\n\n", kind.label());

    // Roadmap: group by quarter (YYYY Q1/Q2/Q3/Q4) using done or added date.
    if kind == ReportKind::Roadmap {
        out.push_str("A time-based view of work recorded in this workspace.\n");
        let mut quarters: BTreeMap<String, Vec<&ReportTask>> = BTreeMap::new();
        for task in visible {
            let key = task.done_datetime.as_ref().or(task.added_datetime.as_ref()).and_then(|d| {
                let mut bits = d.split('-');
                Some(format!("{} Q{}", bits.next()?, (bits.next()?.parse::<u32>().ok()?.saturating_sub(1) / 3) + 1))
            }).unwrap_or_else(|| "Unscheduled".into());
            quarters.entry(key).or_default().push(task);
        }
        for (quarter, tasks) in quarters {
            out.push_str(&format!("\n### {}\n", quarter));
            for task in tasks {
                out.push_str(&format!("- {}\n", task_label(task, f.prefer_done_message)));
            }
        }
        return out;
    }

    // Progress report intro text.
    if kind == ReportKind::Progress {
        out.push_str("Here is what has moved forward, grouped by release and area.\n");
    }

    // Group completed/released tasks by version (newest first), then by tag.
    let versions = progress_version_groups(&visible);
    if versions.is_empty() {
        out.push_str("_No completed work matches these filters yet._\n");
    }
    for (v, tasks) in versions.into_iter().rev() {
        out.push_str(&format!("\n### {}\n", v));
        for (tag, items) in tag_groups(&tasks) {
            out.push_str(&format!("\n**{}**\n", tag));
            for task in items {
                out.push_str(&format!("- {}\n", task_label(task, f.prefer_done_message)));
            }
        }
    }

    // Upcoming section (only for Progress report).
    let upcoming = upcoming_tasks(&visible);
    if kind == ReportKind::Progress && f.include_upcoming && !upcoming.is_empty() {
        out.push_str("\n### Upcoming\n");
        for (tag, items) in tag_groups(&upcoming) {
            out.push_str(&format!("\n**{}**\n", tag));
            for task in items {
                out.push_str(&format!("- {}\n", task_label(task, f.prefer_done_message)));
            }
        }
    }

    out
}

fn roadmap_group_title(date_field: RoadmapDate, key: &str) -> String {
    if key == "Unscheduled" {
        return match date_field {
            RoadmapDate::Done => "No completion date".into(),
            RoadmapDate::Added => "No added date".into(),
            RoadmapDate::Released => "No release date".into(),
        };
    }
    match date_field {
        RoadmapDate::Done => format!("Completed \u{00b7} {}", key),
        RoadmapDate::Added => format!("Added \u{00b7} {}", key),
        RoadmapDate::Released => format!("Released \u{00b7} {}", key),
    }
}

fn roadmap_time_groups(tasks: Vec<ReportTask>, date_field: RoadmapDate, period: RoadmapPeriod) -> BTreeMap<String, Vec<ReportTask>> {
    let mut groups = BTreeMap::new();
    for task in tasks {
        let key = period.key(date_field.date(&task));
        groups.entry(key).or_insert_with(Vec::new).push(task);
    }
    groups
}
