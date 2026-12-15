//! Unity-style progress reporter: generated Progress report, Changelog, and
//! Roadmap text from one IPC snapshot, with report-local filters.

use crate::app::{event_target_value, set_status, AppModel};
use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use leptos::prelude::*;
use lucide_leptos::{LoaderCircle, ChevronDown, Download, Eye, FileCode, FileText, Map as MapIcon, Pencil, RefreshCw, ScrollText, TrendingUp, X};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use taskitty_model::ReportTask;
use wasm_bindgen::{closure::Closure, JsCast};

async fn load(m: AppModel, rows: WriteSignal<Vec<ReportTask>>, loaded: WriteSignal<bool>) {
    match crate::ipc::get_report_tasks().await {
        Ok(v) => {
            rows.set(v);
            loaded.set(true);
        }
        Err(e) => set_status(m, format!("failed to load report: {e}")),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReportKind {
    Progress,
    Changelog,
    Roadmap,
}
impl ReportKind {
    fn label(self) -> &'static str {
        match self {
            Self::Progress => "Progress report",
            Self::Changelog => "Changelog",
            Self::Roadmap => "Roadmap",
        }
    }
}

fn export_stem(kind: ReportKind) -> &'static str {
    match kind { ReportKind::Progress => "taskitty-progress-report", ReportKind::Changelog => "taskitty-changelog", ReportKind::Roadmap => "taskitty-roadmap" }
}

fn report_html(kind: ReportKind, source: &str) -> String {
    format!("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{}</title><style>body{{max-width:860px;margin:48px auto;padding:0 24px;font:16px/1.55 system-ui,sans-serif;color:#1d2430}}h1,h2,h3{{line-height:1.2}}code{{padding:2px 4px;background:#f3f5f7;border-radius:4px}}a{{color:#0969da}}</style></head><body>{}</body></html>", kind.label(), crate::markdown::render_rich(source))
}

fn report_file(kind: ReportKind, extension: &str, source: &str) -> (String, String) {
    let content = if extension == "html" { report_html(kind, source) } else { source.to_string() };
    (format!("{}.{}", export_stem(kind), extension), content)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoadmapDate {
    Added,
    Done,
    Released,
}
impl RoadmapDate {
    fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Done => "Done",
            Self::Released => "Released",
        }
    }
    fn date<'a>(self, task: &'a ReportTask) -> Option<&'a str> {
        match self {
            Self::Added => task.added_datetime.as_deref(),
            Self::Done => task.done_datetime.as_deref(),
            Self::Released => task.released_datetime.as_deref(),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum RoadmapOrder {
    OldestFirst,
    NewestFirst,
}
impl RoadmapOrder {
    fn label(self) -> &'static str {
        match self {
            Self::OldestFirst => "Oldest first",
            Self::NewestFirst => "Newest first",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoadmapPeriod {
    Hour,
    Day,
    Week,
    Month,
    Quarter,
}
impl RoadmapPeriod {
    fn label(self) -> &'static str {
        match self {
            Self::Hour => "Hour",
            Self::Day => "Day",
            Self::Week => "Week",
            Self::Month => "Month",
            Self::Quarter => "Quarter",
        }
    }
    fn key(self, date: Option<&str>) -> String {
        let Some(raw) = date else {
            return "Unscheduled".into();
        };
        if self == Self::Hour {
            for fmt in ["%Y-%m-%dT%H:%M:%S%.f%Z", "%Y-%m-%d %H:%M:%S%.f"] {
                if let Ok(dt) = NaiveDateTime::parse_from_str(raw, fmt) {
                    return format!(
                        "{:04}-{:02}-{:02} {:02}:00",
                        dt.year(),
                        dt.month(),
                        dt.day(),
                        dt.hour()
                    );
                }
            }
            return raw
                .get(..13)
                .map(|s| s.replace('T', " "))
                .unwrap_or_else(|| raw.to_string());
        }
        let Some(date) = raw.get(..10) else {
            return "Unscheduled".into();
        };
        let Ok(date) = NaiveDate::parse_from_str(date, "%Y-%m-%d") else {
            return date.into();
        };
        match self {
            Self::Hour => unreachable!("hour keys are returned above"),
            Self::Day => format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day()),
            Self::Week => {
                let week = date.iso_week();
                format!("{} W{:02}", week.year(), week.week())
            }
            Self::Month => format!("{:04}-{:02}", date.year(), date.month()),
            Self::Quarter => format!("{} Q{}", date.year(), (date.month0() / 3) + 1),
        }
    }
}

#[derive(Clone, Default)]
struct ReportFilter {
    all_boards: bool,
    boards: Vec<i64>,
    tags: Vec<String>,
    milestones: Vec<i64>,
    versions: Vec<String>,
    date_start: String,
    date_end: String,
    /// 10 = day (YYYY-MM-DD), 7 = month (YYYY-MM), 4 = year (YYYY).
    date_precision: usize,
    include_upcoming: bool,
    include_hidden_cards: bool,
    include_hidden_lists: bool,
    prefer_done_message: bool,
}
impl ReportFilter {
    fn visible<'a>(&self, rows: &'a [ReportTask]) -> Vec<&'a ReportTask> {
        rows.iter()
            .filter(|t| {
                (self.all_boards || self.boards.contains(&t.board_id))
                    && (self.tags.is_empty()
                        || t.tags.iter().any(|tag| self.tags.contains(&tag.name)))
                    && (self.milestones.is_empty()
                        || t.milestones
                            .iter()
                            .any(|ms| self.milestones.contains(&ms.id)))
                    && (self.versions.is_empty()
                        || t.done_in_version
                            .as_ref()
                            .is_some_and(|v| self.versions.contains(v))
                        || t.released_in_version
                            .as_ref()
                            .is_some_and(|v| self.versions.contains(v)))
                    && (self.include_hidden_cards || !t.hidden)
                    && (self.include_hidden_lists || !t.list_hidden)
                    && self.date_matches(t)
            })
            .collect()
    }
    fn date_matches(&self, t: &ReportTask) -> bool {
        if self.date_start.is_empty() && self.date_end.is_empty() { return true; }
        let precision = match self.date_precision { 4 | 7 | 10 => self.date_precision, _ => 10 };
        [t.done_datetime.as_deref(), t.added_datetime.as_deref(), t.released_datetime.as_deref()]
            .into_iter().flatten().map(|value| value.get(..precision).unwrap_or(value))
            .any(|value| (self.date_start.is_empty() || value >= self.date_start.as_str()) && (self.date_end.is_empty() || value <= self.date_end.as_str()))
    }
    fn toggle(values: &mut Vec<String>, value: String) {
        if let Some(i) = values.iter().position(|v| v == &value) {
            values.remove(i);
        } else {
            values.push(value);
        }
    }
}

fn version(t: &ReportTask) -> String {
    t.released_in_version
        .clone()
        .or_else(|| t.done_in_version.clone())
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "Unversioned".into())
}
fn tag_groups<'a>(tasks: &[&'a ReportTask]) -> BTreeMap<String, Vec<&'a ReportTask>> {
    let mut groups = BTreeMap::new();
    for task in tasks {
        if task.tags.is_empty() {
            groups
                .entry("Other".into())
                .or_insert_with(Vec::new)
                .push(*task);
        }
        for tag in &task.tags {
            groups
                .entry(tag.name.clone())
                .or_insert_with(Vec::new)
                .push(*task);
        }
    }
    groups
}
fn task_label(task: &ReportTask, prefer_done_message: bool) -> String {
    if prefer_done_message {
        task.done_message
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| task.name.clone())
    } else {
        task.name.clone()
    }
}
/// Completed/released rows grouped by version string; shared by the text generator and the
/// structured Progress preview so both stay in sync. Iterate `.rev()` for newest-first order.
fn progress_version_groups<'a>(
    visible: &'a [&'a ReportTask],
) -> BTreeMap<String, Vec<&'a ReportTask>> {
    let mut versions: BTreeMap<String, Vec<&'a ReportTask>> = BTreeMap::new();
    for task in visible.iter().copied().filter(|t| t.released || t.done) {
        versions.entry(version(task)).or_default().push(task);
    }
    versions
}
/// Open rows (not done, not released) — the Progress report's "Upcoming" section.
fn upcoming_tasks<'a>(visible: &'a [&'a ReportTask]) -> Vec<&'a ReportTask> {
    visible
        .iter()
        .copied()
        .filter(|t| !t.done && !t.released)
        .collect()
}
fn report_text(kind: ReportKind, f: &ReportFilter, rows: &[ReportTask]) -> String {
    let visible = f.visible(rows);
    if visible.is_empty() {
        return format!(
            "## Taskitty {}\n\n_No tasks match the current report filters._\n",
            kind.label()
        );
    }
    let mut out = format!("## Taskitty {}\n\n", kind.label());
    if kind == ReportKind::Roadmap {
        out.push_str("A time-based view of work recorded in this workspace.\n");
        let mut quarters: BTreeMap<String, Vec<&ReportTask>> = BTreeMap::new();
        for task in visible {
            let key = task
                .done_datetime
                .as_ref()
                .or(task.added_datetime.as_ref())
                .and_then(|d| {
                    let mut bits = d.split('-');
                    Some(format!(
                        "{} Q{}",
                        bits.next()?,
                        (bits.next()?.parse::<u32>().ok()?.saturating_sub(1) / 3) + 1
                    ))
                })
                .unwrap_or_else(|| "Unscheduled".into());
            quarters.entry(key).or_default().push(task);
        }
        for (quarter, tasks) in quarters {
            out.push_str(&format!("\n### {quarter}\n"));
            for task in tasks {
                out.push_str(&format!("- {}\n", task_label(task, f.prefer_done_message)));
            }
        }
        return out;
    }
    if kind == ReportKind::Progress {
        out.push_str("Here is what has moved forward, grouped by release and area.\n");
    }
    let versions = progress_version_groups(&visible);
    if versions.is_empty() {
        out.push_str("_No completed work matches these filters yet._\n");
    }
    for (v, tasks) in versions.into_iter().rev() {
        out.push_str(&format!("\n### {v}\n"));
        for (tag, items) in tag_groups(&tasks) {
            out.push_str(&format!("\n**{tag}**\n"));
            for task in items {
                out.push_str(&format!("- {}\n", task_label(task, f.prefer_done_message)));
            }
        }
    }
    let upcoming = upcoming_tasks(&visible);
    if kind == ReportKind::Progress && f.include_upcoming && !upcoming.is_empty() {
        out.push_str("\n### Upcoming\n");
        for (tag, items) in tag_groups(&upcoming) {
            out.push_str(&format!("\n**{tag}**\n"));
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
        RoadmapDate::Done => format!("Completed · {key}"),
        RoadmapDate::Added => format!("Added · {key}"),
        RoadmapDate::Released => format!("Released · {key}"),
    }
}

fn roadmap_time_groups(
    tasks: Vec<ReportTask>,
    date_field: RoadmapDate,
    period: RoadmapPeriod,
) -> BTreeMap<String, Vec<ReportTask>> {
    let mut groups = BTreeMap::new();
    for task in tasks {
        let key = period.key(date_field.date(&task));
        groups.entry(key).or_insert_with(Vec::new).push(task);
    }
    groups
}

fn MarkdownPreview(source: String) -> AnyView {
    let html = crate::markdown::render(&source);
    view! { <article class="markdown-preview" inner_html=html></article> }.into_any()
}

/// Lazy card-cover thumbnail for report rows (Progress doc + Roadmap chips), mirroring the
/// board-card pattern: bounded most-recent cache in [`crate::app`], fetched on first render.
/// `Some("")` is the "fetched but no usable image" sentinel and renders nothing.
fn cover_image(m: &AppModel, task_id: i64, has_cover: bool) -> impl IntoView {
    let m = m.clone(); // owned Arc so the reactive closure below is 'static
    if has_cover && crate::app::cover_cached(m.clone(), task_id).is_none() {
        leptos::task::spawn_local(async move { crate::app::load_card_cover(m, task_id).await });
    }
    // Tracked read of the shared cache: a lazy fetch landing while this row is mounted updates it in place.
    move || match crate::app::cover_cached(m.clone(), task_id) {
        Some(url) if !url.is_empty() => {
            view! { <img class="rep-cover" src=url alt="" /> }.into_any()
        }
        _ => view! {}.into_any(),
    }
}

/// One mountable row of the structured Progress report. The report is flattened
/// before rendering so a scrolling window can unload both text and image nodes
/// outside the viewport without changing its version/tag grouping.
enum ProgressDocRow {
    Version(String),
    Tag(String),
    Task { id: i64, has_cover: bool, label: String },
}

impl ProgressDocRow {
    fn key(&self) -> String {
        match self {
            Self::Version(value) => format!("version:{value}"),
            Self::Tag(value) => format!("tag:{value}"),
            Self::Task { id, .. } => format!("task:{id}"),
        }
    }

    fn height(&self) -> f32 {
        match self {
            Self::Version(_) => 43.0,
            Self::Tag(_) => 31.0,
            Self::Task { .. } => 48.0,
        }
    }
}

const PROGRESS_INITIAL_ROWS: usize = 36;

fn progress_rows(visible: &[&ReportTask], filter: &ReportFilter) -> Vec<Arc<ProgressDocRow>> {
    let mut rows = Vec::new();
    for (version, tasks) in progress_version_groups(visible).into_iter().rev() {
        rows.push(Arc::new(ProgressDocRow::Version(version)));
        for (tag, items) in tag_groups(&tasks) {
            rows.push(Arc::new(ProgressDocRow::Tag(tag)));
            rows.extend(items.into_iter().map(|task| Arc::new(ProgressDocRow::Task {
                id: task.id,
                has_cover: task.cover_attachment_id.is_some(),
                label: task_label(task, filter.prefer_done_message),
            })));
        }
    }
    let upcoming = upcoming_tasks(visible);
    if filter.include_upcoming && !upcoming.is_empty() {
        rows.push(Arc::new(ProgressDocRow::Version("Upcoming".into())));
        for (tag, items) in tag_groups(&upcoming) {
            rows.push(Arc::new(ProgressDocRow::Tag(tag)));
            rows.extend(items.into_iter().map(|task| Arc::new(ProgressDocRow::Task {
                id: task.id,
                has_cover: task.cover_attachment_id.is_some(),
                label: task_label(task, filter.prefer_done_message),
            })));
        }
    }
    rows
}

fn progress_window(rows: &[Arc<ProgressDocRow>], scroll_top: f32, viewport_height: f32) -> std::ops::Range<usize> {
    let heights: Vec<f32> = rows.iter().map(|row| row.height()).collect();
    crate::board::compute_card_window(&heights, scroll_top, viewport_height, None)
}

fn progress_window_items(rows: &[Arc<ProgressDocRow>], window: std::ops::Range<usize>) -> Vec<Arc<ProgressDocRow>> {
    let start = window.start.min(rows.len());
    let end = window.end.clamp(start, rows.len());
    rows[start..end].to_vec()
}

fn progress_spacer(rows: &[Arc<ProgressDocRow>]) -> f32 {
    rows.iter().map(|row| row.height()).sum()
}

fn progress_row_view(m: AppModel, row: Arc<ProgressDocRow>) -> AnyView {
    match &*row {
        ProgressDocRow::Version(value) => view! { <h3 class="progress-virtual-row progress-version-row" data-progress-row=row.key()>{value.clone()}</h3> }.into_any(),
        ProgressDocRow::Tag(value) => view! { <strong class="progress-virtual-row progress-tag-row" data-progress-row=row.key()>{value.clone()}</strong> }.into_any(),
        ProgressDocRow::Task { id, has_cover, label } => view! {
            <div class="progress-virtual-row progress-task-row" data-progress-row=row.key() title=label.clone()>
                {cover_image(&m, *id, *has_cover)}<span class="rep-row-label">{label.clone()}</span>
            </div>
        }.into_any(),
    }
}

/// Structured Progress preview with a bounded DOM window. Covers are requested
/// only while their row is mounted, and both cover `<img>` nodes and long task
/// labels are removed again as the reader scrolls away.
fn ProgressDoc(m: &AppModel, rows: Vec<ReportTask>, filter: ReportFilter) -> AnyView {
    let visible = filter.visible(&rows);
    if visible.is_empty() {
        return view! { <p class="muted">"No tasks match the current report filters."</p> }
            .into_any();
    }
    let rows = Arc::new(progress_rows(&visible, &filter));
    if rows.is_empty() {
        return view! { <p class="muted">"No completed work matches these filters yet."</p> }.into_any();
    }
    let window = RwSignal::new(0..PROGRESS_INITIAL_ROWS.min(rows.len()));
    let rows_for_scroll = rows.clone();
    let m_for_rows = m.clone();
    let rows_for_top = rows.clone();
    let rows_for_window = rows.clone();
    let rows_for_bottom = rows.clone();
    // Keep closures outside `view!`: its HTML parser cannot reliably parse a
    // typed closure in a component attribute.
    let key_fn = |row: &Arc<ProgressDocRow>| row.key();
    let children_fn = move |row: Arc<ProgressDocRow>| progress_row_view(m_for_rows, row);
    view! {
        <article class="markdown-preview rep-doc"><h2>"Taskitty Progress report"</h2><p>"Here is what has moved forward, grouped by release and area."</p>
            <div class="progress-virtual-scroll" on:scroll=move |ev| {
                let Some(scroller) = ev.current_target().and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
                window.set(progress_window(&rows_for_scroll, scroller.scroll_top() as f32, scroller.client_height().max(1) as f32));
            }>
                {move || { let range = window.get(); let top = progress_spacer(&rows_for_top[..range.start.min(rows_for_top.len())]); if top > 0.0 { view! { <div class="progress-virtual-spacer" aria-hidden="true" style=format!("height:{top:.1}px") /> }.into_any() } else { view! {}.into_any() } }}
                <For each=move || progress_window_items(&rows_for_window, window.get()) key=key_fn children=children_fn />
                {move || { let range = window.get(); let end = range.end.min(rows_for_bottom.len()); let bottom = progress_spacer(&rows_for_bottom[end..]); if bottom > 0.0 { view! { <div class="progress-virtual-spacer" aria-hidden="true" style=format!("height:{bottom:.1}px") /> }.into_any() } else { view! {}.into_any() } }}
            </div>
        </article>
    }.into_any()
}

fn ReportSummary(total: usize, done: usize, released: usize, pct: f64) -> impl IntoView {
    let open = total.saturating_sub(done);
    view! {
        <section class="rep-overview" aria-label="Report summary">
            <article class="rep-overall"><div class="rep-donut" style=format!("--progress:{pct:.0}%")><strong>{format!("{pct:.0}%")}</strong><span>"complete"</span></div><div><span>"OVERALL PROGRESS"</span><strong>{format!("{done} of {total}")}</strong><small>"matching cards completed"</small></div></article>
            <article class="rep-metric-card done"><span>"COMPLETED"</span><strong>{done}</strong><small>"in the current scope"</small></article>
            <article class="rep-metric-card open"><span>"OPEN"</span><strong>{open}</strong><small>"still moving forward"</small></article>
            <article class="rep-metric-card released"><span>"RELEASED"</span><strong>{released}</strong><small>"with release markers"</small></article>
        </section>
    }
}

/// One rendered row in a lane's flat window space: either a time-group header or one task chip.
/// Lanes mount only their current scroll window (board card-column pattern); unmounted rows become
/// spacers sized from measured/estimated heights, so the scrollbar spans the full content while the
/// DOM stays bounded.
enum RoadmapRow {
    Header(String),
    Task(RoadmapChip),
}

/// Display data for one chip row, precomputed at flatten time so window slides never re-clone task strings.
struct RoadmapChip {
    id: i64,
    name: String,
    tooltip: String,
    state: &'static str, // "planned" | "done" | "released" → chip border color class
    has_cover: bool,
}

impl RoadmapRow {
    /// Stable identity within one build (height-map key and `For` key). A task lands in exactly one lane group, so ids are unique across lanes.
    fn row_key(&self) -> String {
        match self {
            Self::Header(key) => format!("h:{key}"),
            Self::Task(chip) => format!("t:{}", chip.id),
        }
    }
    /// Estimated box height in px (before top spacing), used until a measure pass replaces it.
    fn est_box(&self) -> f32 {
        match self {
            Self::Header(_) => ROADMAP_EST_HEADER,
            Self::Task(_) => ROADMAP_EST_CHIP,
        }
    }
    /// Top spacing this row contributes to the lane flow (mirrors `.roadmap-row-header`/`.roadmap-task` `margin-top`).
    fn top_space(&self) -> f32 {
        match self {
            Self::Header(_) => ROADMAP_ROW_SPACE_HEADER,
            Self::Task(_) => ROADMAP_ROW_SPACE_TASK,
        }
    }
}

/// Estimated box heights in px for the two row kinds (a post-mount measure pass replaces them with real values).
/// Calibrated against rendered rows, mirroring [`crate::board::CARD_EST_HEIGHT`]: an estimate far below
/// real geometry displaces deep scroll jumps by hundreds of pixels until every row has been measured.
/// Chip boxes run ~31px (one text line) to ~150px (with description); 88 sits near the observed average.
const ROADMAP_EST_HEADER: f32 = 28.0; // h4 line + padding-bottom + border
const ROADMAP_EST_CHIP: f32 = 88.0; // .roadmap-task box at typical title + meta (+ description)
/// Top spacing per row kind in px (must match the SCSS `margin-top` values).
const ROADMAP_ROW_SPACE_HEADER: f32 = 12.0;
const ROADMAP_ROW_SPACE_TASK: f32 = 7.0;
/// Rows mounted before the first measure pass (~a lane screenful at estimated heights).
const ROADMAP_INITIAL_ROWS: usize = 24;

/// One roadmap lane: its key/title plus the flattened render rows (Arc-shared so window slides and settle passes only bump refcounts).
struct RoadmapLaneData {
    key: String,
    title: String,
    task_count: usize,
    rows: Arc<Vec<Arc<RoadmapRow>>>,
}

/// Flatten one lane's tasks into render rows: a header per time group followed by its chips, with the active ordering applied to both groups and in-group tasks.
fn flatten_lane(
    tasks: Vec<ReportTask>,
    date_field: RoadmapDate,
    task_period: RoadmapPeriod,
    order: RoadmapOrder,
) -> Vec<Arc<RoadmapRow>> {
    let mut out = Vec::new();
    let mut groups: Vec<(String, Vec<ReportTask>)> =
        roadmap_time_groups(tasks, date_field, task_period)
            .into_iter()
            .collect();
    if order == RoadmapOrder::NewestFirst {
        groups.reverse();
    }
    for (group_key, mut group_tasks) in groups {
        out.push(Arc::new(RoadmapRow::Header(group_key.clone())));
        group_tasks.sort_by(|a, b| {
            date_field
                .date(a)
                .cmp(&date_field.date(b))
                .then_with(|| a.name.cmp(&b.name))
        });
        if order == RoadmapOrder::NewestFirst {
            group_tasks.reverse();
        }
        for task in group_tasks {
            let tooltip = [
                task.board_name.clone(),
                task.list_name.clone(),
                date_field
                    .date(&task)
                    .unwrap_or("No matching date")
                    .to_string(),
            ]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" / ");
            let state: &'static str = if task.released {
                "released"
            } else if task.done {
                "done"
            } else {
                "planned"
            };
            out.push(Arc::new(RoadmapRow::Task(RoadmapChip {
                id: task.id,
                name: task.name.clone(),
                tooltip,
                state,
                has_cover: task.cover_attachment_id.is_some(),
            })));
        }
    }
    out
}

/// Per-row outer size in px (box + own top margin) — measured boxes where known, estimates otherwise. Every row carries its top spacing so spacer sums match the rendered layout exactly at any window position. Prefix sums feed [`crate::board::compute_card_window`].
fn roadmap_row_outers(rows: &[Arc<RoadmapRow>], heights: &HashMap<String, f32>) -> Vec<f32> {
    rows.iter()
        .map(|row| {
            let box_h = heights
                .get(&row.row_key())
                .copied()
                .unwrap_or_else(|| row.est_box());
            box_h + row.top_space()
        })
        .collect()
}

/// The mounted-row window for one lane at a given scroll offset (same math as board card columns).
fn roadmap_lane_window(
    rows: &[Arc<RoadmapRow>],
    heights: &HashMap<String, f32>,
    scroll_top: f32,
    view_h: f32,
) -> std::ops::Range<usize> {
    crate::board::compute_card_window(&roadmap_row_outers(rows, heights), scroll_top, view_h, None)
}

/// The live `.roadmap-lane` scroller of `lane_key`, if one is rendered right now (re-resolved against the document — a report rebuild can replace it between scheduling and run).
fn current_lane_scroller(lane_key: &str) -> Option<web_sys::HtmlElement> {
    let Ok(nodes) = web_sys::window()?
        .document()?
        .query_selector_all(".roadmap-lane")
    else {
        return None;
    };
    for i in 0..nodes.length() {
        let Some(node) = nodes.item(i) else { continue };
        let Ok(el) = node.dyn_into::<web_sys::HtmlElement>() else {
            continue;
        };
        if el.get_attribute("data-lane-key").as_deref() == Some(lane_key) {
            return Some(el);
        }
    }
    None
}

/// The live `.roadmap-canvas` scroller, if one is rendered right now.
fn current_roadmap_canvas() -> Option<web_sys::HtmlElement> {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(".roadmap-canvas").ok())
        .flatten()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
}

/// Measure the mounted `.roadmap-row` boxes inside one lane; returns true when any height materially changed (settle trigger).
fn measure_lane_rows(lane_key: &str, row_heights: RwSignal<HashMap<String, f32>>) -> bool {
    let Some(scroller) = current_lane_scroller(lane_key).filter(|s| s.is_connected()) else {
        return false;
    };
    let Ok(nodes) = scroller.query_selector_all(".roadmap-row") else {
        return false;
    };
    let mut material = false;
    for i in 0..nodes.length() {
        let Some(node) = nodes.item(i) else { continue };
        let Ok(el) = node.dyn_into::<web_sys::HtmlElement>() else {
            continue;
        };
        let Some(key) = el.get_attribute("data-row-key") else {
            continue;
        };
        // Box only — top spacing is tracked per row kind, not measured.
        let outer = el.offset_height() as f32;
        if row_heights
            .get_untracked()
            .get(&key)
            .is_some_and(|prev| (prev - outer).abs() <= 1.0)
        {
            continue;
        }
        material = true;
        row_heights.update(|map| {
            map.insert(key, outer);
        });
    }
    material
}

/// One frame after a scroll or rebuild: recompute the lane's window against its live scroller and measure freshly mounted rows (one extra pass when sizes materially changed) — the board card-column settle pattern.
fn schedule_roadmap_lane_settle(
    m: AppModel,
    lane_key: String,
    rows: Arc<Vec<Arc<RoadmapRow>>>,
    row_heights: RwSignal<HashMap<String, f32>>,
) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if let Some(scroller) = current_lane_scroller(&lane_key).filter(|s| s.is_connected()) {
            let heights = row_heights.get_untracked();
            let range = roadmap_lane_window(
                &rows,
                &heights,
                scroller.scroll_top() as f32,
                scroller.client_height().max(1) as f32,
            );
            m.roadmap_card_windows.update(|windows| {
                windows.insert(lane_key.clone(), range);
            });
        }
        if measure_lane_rows(&lane_key, row_heights.clone()) {
            // Sizes changed → one more window pass with exact numbers (converges: the next pass measures no change).
            if let Some(scroller) = current_lane_scroller(&lane_key).filter(|s| s.is_connected()) {
                let heights = row_heights.get_untracked();
                let range = roadmap_lane_window(
                    &rows,
                    &heights,
                    scroller.scroll_top() as f32,
                    scroller.client_height().max(1) as f32,
                );
                m.roadmap_card_windows.update(|windows| {
                    windows.insert(lane_key.clone(), range);
                });
            }
        }
    });
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

/// One frame after a roadmap mount/rebuild: restore the canvas horizontal offset and each lane's vertical offset captured before the rebuild, then settle every lane (recompute windows + measure mounted rows).
fn schedule_roadmap_restore(
    m: AppModel,
    lanes: Vec<(String, Arc<Vec<Arc<RoadmapRow>>>)>,
    row_heights: RwSignal<HashMap<String, f32>>,
) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if let Some(canvas) = current_roadmap_canvas().filter(|c| c.is_connected()) {
            let saved = m.roadmap_canvas_scroll.get_untracked();
            let max_left = canvas.scroll_width().saturating_sub(canvas.client_width());
            let target = (saved as i32).clamp(0, max_left);
            if canvas.scroll_left() != target {
                canvas.set_scroll_left(target);
            }
        }
        for (lane_key, rows) in lanes {
            if let Some(scroller) = current_lane_scroller(&lane_key).filter(|s| s.is_connected()) {
                let saved = m
                    .roadmap_lane_scrolls
                    .get_untracked()
                    .get(&lane_key)
                    .copied();
                if let Some(saved) = saved {
                    let max_top = scroller
                        .scroll_height()
                        .saturating_sub(scroller.client_height());
                    let target = (saved as i32).clamp(0, max_top);
                    if scroller.scroll_top() != target {
                        scroller.set_scroll_top(target);
                    }
                }
            }
            schedule_roadmap_lane_settle(m.clone(), lane_key, rows, row_heights.clone());
        }
    });
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

fn RoadmapView(
    m: &AppModel,
    filter: ReportFilter,
    rows: Vec<ReportTask>,
    date_field: RoadmapDate,
    lane_period: RoadmapPeriod,
    task_period: RoadmapPeriod,
    order: RoadmapOrder,
) -> AnyView {
    let m = m.clone(); // owned copy for the 'static scroll/restore closures (AppModel is Copy)
    let mut groups: BTreeMap<String, Vec<ReportTask>> = BTreeMap::new();
    for task in filter.visible(&rows) {
        groups
            .entry(lane_period.key(date_field.date(task)))
            .or_default()
            .push(task.clone());
    }
    if groups.is_empty() {
        return view! { <p class="muted">"No tasks match the current roadmap filters."</p> }
            .into_any();
    }

    let mut lanes: Vec<RoadmapLaneData> = groups
        .into_iter()
        .map(|(key, tasks)| RoadmapLaneData {
            task_count: tasks.len(),
            title: roadmap_group_title(date_field, &key),
            rows: Arc::new(flatten_lane(tasks, date_field, task_period, order)),
            key,
        })
        .collect();
    if order == RoadmapOrder::NewestFirst {
        // Reverse the chronological lanes; the dateless lane keeps its trailing slot (it has no time to order by).
        let mut timed = Vec::new();
        let mut rest = Vec::new();
        for lane in lanes.drain(..) {
            if lane.key == "Unscheduled" {
                rest.push(lane);
            } else {
                timed.push(lane);
            }
        }
        timed.reverse();
        lanes = timed;
        lanes.extend(rest);
    }

    // Measured row boxes for this build (row keys are unique across lanes); estimates cover the gap until the first measure pass.
    let row_heights = RwSignal::new(HashMap::<String, f32>::new());
    let rh_restore = row_heights.clone();
    let restore_lanes: Vec<(String, Arc<Vec<Arc<RoadmapRow>>>)> = lanes
        .iter()
        .map(|lane| (lane.key.clone(), lane.rows.clone()))
        .collect();

    view! {
        <section class="roadmap-canvas" on:scroll=move |ev| {
            if let Some(target) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) {
                m.roadmap_canvas_scroll.set(target.scroll_left() as f32);
            }
        }>
            // Runs once per mount (a report rebuild remounts this view): one frame later, restore the scroll offsets captured before the rebuild and settle windows/measurements — same pattern as the board's post-rebuild recompute fragment.
            {move || { schedule_roadmap_restore(m.clone(), restore_lanes.clone(), rh_restore.clone()); view! {} }}
            {lanes.into_iter().map(|lane| RoadmapLane(m.clone(), lane, row_heights.clone())).collect::<Vec<_>>()}
        </section>
    }.into_any()
}

fn roadmap_row_view(m: AppModel, row: Arc<RoadmapRow>) -> AnyView {
    match &*row {
        RoadmapRow::Header(key) => view! { <h4 class="roadmap-row roadmap-row-header" data-row-key=format!("h:{key}")>{key.clone()}</h4> }.into_any(),
        RoadmapRow::Task(chip) => view! { <div class=format!("roadmap-row roadmap-task {}", chip.state) data-row-key=format!("t:{}", chip.id) title=chip.tooltip.clone()>{cover_image(&m, chip.id, chip.has_cover)}<span>{chip.name.clone()}</span></div> }.into_any(),
    }
}

/// Top spacer for a lane's unmounted prefix: sums measured/estimated outer sizes of rows before the window, so scroll geometry matches the full list.
fn roadmap_top_spacer(
    m: AppModel,
    lane_key: String,
    rows: Arc<Vec<Arc<RoadmapRow>>>,
    row_heights: RwSignal<HashMap<String, f32>>,
) -> AnyView {
    view! {
        {move || {
            let n = rows.len();
            let start = m.roadmap_card_windows.get().get(&lane_key).cloned().map(|w| w.start.min(n)).unwrap_or(0);
            if start == 0 { return view! {}.into_any(); }
            let heights = row_heights.get();
            let top_h: f32 = roadmap_row_outers(&rows[..start], &heights).iter().sum();
            if top_h > 1.5 { view! { <div class="roadmap-spacer" aria-hidden="true" style=format!("height:{top_h:.2}px;") /> }.into_any() } else { view! {}.into_any() }
        }}
    }.into_any()
}

/// Bottom spacer for a lane's unmounted tail: same sum over rows after the window, so the scrollbar spans what the full list would occupy.
fn roadmap_bottom_spacer(
    m: AppModel,
    lane_key: String,
    rows: Arc<Vec<Arc<RoadmapRow>>>,
    row_heights: RwSignal<HashMap<String, f32>>,
) -> AnyView {
    view! {
        {move || {
            let n = rows.len();
            let w = m.roadmap_card_windows.get().get(&lane_key).cloned().unwrap_or(0..ROADMAP_INITIAL_ROWS.min(n));
            let start = w.start.min(n);
            let end = w.end.clamp(start, n);
            if end >= n { return view! {}.into_any(); }
            let heights = row_heights.get();
            let bottom_h: f32 = roadmap_row_outers(&rows[end..], &heights).iter().sum();
            if bottom_h > 1.5 { view! { <div class="roadmap-spacer" aria-hidden="true" style=format!("height:{bottom_h:.2}px;") /> }.into_any() } else { view! {}.into_any() }
        }}
    }.into_any()
}

/// The mounted rows of one lane at its current window (re-reads the window signal reactively when `For` re-runs `each`).
fn roadmap_lane_window_items(
    m: AppModel,
    lane_key: String,
    rows: Arc<Vec<Arc<RoadmapRow>>>,
) -> Vec<Arc<RoadmapRow>> {
    let n = rows.len();
    let w = m
        .roadmap_card_windows
        .get()
        .get(&lane_key)
        .cloned()
        .unwrap_or(0..ROADMAP_INITIAL_ROWS.min(n));
    let start = w.start.min(n);
    let end = w.end.clamp(start, n);
    rows[start..end].to_vec()
}

/// The mounted window of one lane: only rows inside the current scroll range become DOM nodes.
fn roadmap_window_for_lane(
    m: AppModel,
    lane_key: String,
    rows: Arc<Vec<Arc<RoadmapRow>>>,
) -> AnyView {
    // Closures live outside `view!` because the macro's HTML parser mis-handles bare generics in attribute values.
    let key_fn = |row: &Arc<RoadmapRow>| row.row_key();
    let children_fn = move |row: Arc<RoadmapRow>| roadmap_row_view(m.clone(), row);
    view! {
        <For
            each=move || roadmap_lane_window_items(m.clone(), lane_key.clone(), rows.clone())
            key=key_fn
            children=children_fn
        />
    }
    .into_any()
}

fn RoadmapLane(
    m: AppModel,
    lane: RoadmapLaneData,
    row_heights: RwSignal<HashMap<String, f32>>,
) -> AnyView {
    let title = lane.title;
    let count = lane.task_count;
    // Separate clones per consumer — the `on:scroll` move-closure and the child views each own their copy.
    let key_attr = lane.key.clone();
    let (m_scroll, key_scroll, rows_scroll, rh_scroll) = (
        m.clone(),
        lane.key.clone(),
        lane.rows.clone(),
        row_heights.clone(),
    );
    view! {
        <section class="roadmap-quarter">
            <header><h3>{title}</h3><span class="count">{count}</span></header>
            <div
                class="roadmap-lane"
                data-lane-key=key_attr
                on:scroll=move |ev| {
                    let Some(target) = ev.current_target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) else { return };
                    // Remember the offset per lane; a report rebuild can replace this scroller and would otherwise drop it back to 0.
                    m_scroll.roadmap_lane_scrolls.update(|positions| { positions.insert(key_scroll.clone(), target.scroll_top() as f32); });
                    schedule_roadmap_lane_settle(m_scroll.clone(), key_scroll.clone(), rows_scroll.clone(), rh_scroll.clone());
                }
            >
                {roadmap_top_spacer(m.clone(), lane.key.clone(), lane.rows.clone(), row_heights.clone())}
                {roadmap_window_for_lane(m.clone(), lane.key.clone(), lane.rows.clone())}
                {roadmap_bottom_spacer(m, lane.key, lane.rows, row_heights)}
            </div>
        </section>
    }.into_any()
}

pub fn ReportArea(m: AppModel) -> impl IntoView {
    let (rows, set_rows) = signal::<Vec<ReportTask>>(Vec::new());
    let (loaded, set_loaded) = signal(false);
    let filter = RwSignal::new(ReportFilter {
        all_boards: true,
        include_upcoming: true,
        include_hidden_cards: true,
        include_hidden_lists: true,
        ..Default::default()
    });
    let filters_open = RwSignal::new(false);
    let kind = RwSignal::new(ReportKind::Progress);
    let source = RwSignal::new(false);
    let draft = RwSignal::new(String::new());
    // Generating a large report is linear in its cards and must not run from a
    // render-side signal write. A memo recomputes only when the source data,
    // filters, or report kind changes; scrolling a virtual Progress window is
    // therefore just DOM-window work.
    let generated = Memo::new(move |_| report_text(kind.get(), &filter.get(), &rows.get()));
    let roadmap_date = RwSignal::new(RoadmapDate::Done);
    let roadmap_lane_period = RwSignal::new(RoadmapPeriod::Quarter);
    let roadmap_task_period = RwSignal::new(RoadmapPeriod::Week);
    let roadmap_order = RwSignal::new(RoadmapOrder::OldestFirst);
    leptos::task::spawn_local(async move { load(m, set_rows, set_loaded).await });
    view! { <main class=move || if kind.get() == ReportKind::Roadmap && !source.get() { "board rep rep-roadmap" } else { "board rep" }>
        <header class="rep-head view-header vh-mid"><div><span class="rep-kicker">"WORKSPACE NARRATIVE"</span><h2>{move || kind.get().label()}</h2><p>"Generate a shareable summary from the current workspace."</p></div><div class="vh-tools rep-tools" role="toolbar" aria-label="Report tools"><div class="rep-kind-tabs" role="group" aria-label="Report type">{kind_button(kind, ReportKind::Progress)}{kind_button(kind, ReportKind::Changelog)}{kind_button(kind, ReportKind::Roadmap)}</div><span class="tb-sep" aria-hidden="true"></span><button class="btn quiet tb-btn tb-ovf" type="button" title=move || if source.get() { "Show the rendered report" } else { "Edit the report text" } on:click=move |_| toggle_report_source(source, draft, generated)>{move || if source.get() { view! { <Eye size=15 /><span class="tb-label">"Preview"</span> }.into_any() } else { view! { <Pencil size=15 /><span class="tb-label">"Edit text"</span> }.into_any() }}</button>
            // The four download formats share one Export menu instead of four buttons.
            <details class="tb-tool rep-export" name="vh-tools" on:toggle=crate::header_tools::tool_toggled><summary class="btn quiet tb-btn" title="Export report" aria-label="Export report"><Download size=15 /><span class="tb-label">"Export"</span><ChevronDown size=13 /></summary><div class="tb-pop tb-menu" role="menu">
                {crate::header_tools::menu_item(view! { <FileText size=16 /> }.into_any(), "Plain text", "Download a .txt file", "", None, move |_| export_report(m, kind, source, draft, generated, "txt", "Text"))}
                {crate::header_tools::menu_item(view! { <FileText size=16 /> }.into_any(), "Markdown", "Download a .md file", "", None, move |_| export_report(m, kind, source, draft, generated, "md", "Markdown"))}
                {crate::header_tools::menu_item(view! { <FileCode size=16 /> }.into_any(), "HTML", "Download a standalone web page", "", None, move |_| export_report(m, kind, source, draft, generated, "html", "HTML"))}
                {crate::header_tools::menu_item(view! { <FileText size=16 /> }.into_any(), "Print / PDF", "Open the print dialog to save as PDF", "", None, |_| if let Some(window) = web_sys::window() { let _ = window.print(); })}
            </div></details>
            <button class="btn quiet tb-btn tb-ovf" type="button" title="Reload report data" aria-label="Refresh" on:click=move |_| { let copy = m; leptos::task::spawn_local(async move { load(copy, set_rows, set_loaded).await }); }><RefreshCw size=15 /><span class="tb-label">"Refresh"</span></button>
            {crate::header_tools::more_menu(view! {
                {crate::header_tools::menu_item(view! { <Pencil size=16 /> }.into_any(), "Edit / preview", "Switch between the text and the rendered report", "tb-ovf-item", None, move |_| toggle_report_source(source, draft, generated))}
                {crate::header_tools::menu_item(view! { <RefreshCw size=16 /> }.into_any(), "Refresh", "Reload report data", "tb-ovf-item", None, move |_| { let copy = m; leptos::task::spawn_local(async move { load(copy, set_rows, set_loaded).await }); })}
            }.into_any(), false)}
        </div></header>
        {move || { let now = rows.get(); if !loaded.get() && now.is_empty() { return view! {
                // A sheet-shaped placeholder where the report will appear, so the page does not jump when it arrives.
                <div class="rep-loading" role="status" aria-live="polite">
                    <span class="rep-loading-mark" aria-hidden="true"><LoaderCircle size=22 /></span>
                    <strong>"Building your report…"</strong>
                    <p>"Reading every task in this workspace."</p>
                    <div class="rep-loading-lines" aria-hidden="true"><i></i><i></i><i></i><i></i><i></i></div>
                </div>
            }.into_any(); } let active_filter = filter.get(); let shown = active_filter.visible(&now); let total = shown.len(); let done = shown.iter().filter(|t| t.done).count(); let released = shown.iter().filter(|t| t.released).count(); let pct = if total == 0 { 0. } else { (done as f64 / total as f64 * 100.).round() }; let report_kind = kind.get(); let generated_text = generated.get(); let roadmap_controls = if report_kind == ReportKind::Roadmap && !source.get() { RoadmapControls(roadmap_date, roadmap_lane_period, roadmap_task_period, roadmap_order) } else { view! {}.into_any() }; if source.get() { view! { <>{crate::app::dock_sidebar(m, move || ReportSummary(total, done, released, pct).into_any())}{ReportFilters(filter, now.clone(), filters_open)}<section class="rep-document"><textarea class="rep-editor" prop:value=move || draft.get() on:input=move |ev| draft.set(event_target_value(&ev))></textarea></section></> }.into_any() } else { let preview = match report_kind { ReportKind::Roadmap => RoadmapView(&m, active_filter, now.clone(), roadmap_date.get(), roadmap_lane_period.get(), roadmap_task_period.get(), roadmap_order.get()), ReportKind::Progress => ProgressDoc(&m, now.clone(), active_filter), ReportKind::Changelog => MarkdownPreview(generated_text) }; view! { <>{crate::app::dock_sidebar(m, move || ReportSummary(total, done, released, pct).into_any())}{ReportFilters(filter, now.clone(), filters_open)}{roadmap_controls}<section class="rep-document roadmap-document">{preview}</section></> }.into_any() } }}
    </main> }
}
fn RoadmapControls(
    date: RwSignal<RoadmapDate>,
    lane_period: RwSignal<RoadmapPeriod>,
    task_period: RwSignal<RoadmapPeriod>,
    order: RwSignal<RoadmapOrder>,
) -> AnyView {
    view! { <div class="roadmap-controls"><span class="muted">"Date:"</span>{[RoadmapDate::Added, RoadmapDate::Done, RoadmapDate::Released].into_iter().map(|value| view! { <button class="chip" class:active=move || date.get() == value type="button" on:click=move |_| date.set(value)>{value.label()}</button> }).collect::<Vec<_>>()}<span class="muted">"Timeline:"</span>{[RoadmapPeriod::Hour, RoadmapPeriod::Day, RoadmapPeriod::Week, RoadmapPeriod::Month, RoadmapPeriod::Quarter].into_iter().map(|value| view! { <button class="chip" class:active=move || lane_period.get() == value type="button" on:click=move |_| lane_period.set(value)>{value.label()}</button> }).collect::<Vec<_>>()}<span class="muted">"Tasks:"</span>{[RoadmapPeriod::Hour, RoadmapPeriod::Day, RoadmapPeriod::Week, RoadmapPeriod::Month, RoadmapPeriod::Quarter].into_iter().map(|value| view! { <button class="chip" class:active=move || task_period.get() == value type="button" on:click=move |_| task_period.set(value)>{value.label()}</button> }).collect::<Vec<_>>()}<span class="muted">"Order:"</span>{[RoadmapOrder::OldestFirst, RoadmapOrder::NewestFirst].into_iter().map(|value| view! { <button class="chip" class:active=move || order.get() == value type="button" on:click=move |_| order.set(value)>{value.label()}</button> }).collect::<Vec<_>>()}</div> }.into_any()
}
fn kind_button(kind: RwSignal<ReportKind>, value: ReportKind) -> impl IntoView {
    let icon = match value {
        ReportKind::Progress => view! { <TrendingUp size=15 /> }.into_any(),
        ReportKind::Changelog => view! { <ScrollText size=15 /> }.into_any(),
        ReportKind::Roadmap => view! { <MapIcon size=15 /> }.into_any(),
    };
    view! { <button class=move || if kind.get() == value { "btn rep-tab tb-btn active" } else { "btn quiet rep-tab tb-btn" } type="button" title=value.label() aria-label=value.label() aria-pressed=move || crate::app::aria_state(kind.get() == value) on:click=move |_| kind.set(value)>{icon}<span class="tb-label">{value.label()}</span></button> }
}

/// Header Edit text / Preview toggle: entering the editor seeds it with the generated text.
fn toggle_report_source(source: RwSignal<bool>, draft: RwSignal<String>, generated: Memo<String>) {
    source.update(|v| *v = !*v);
    if source.get_untracked() {
        draft.set(generated.get_untracked());
    }
}

/// Export-menu action: downloads the edited text while editing, else the generated report.
fn export_report(m: AppModel, kind: RwSignal<ReportKind>, source: RwSignal<bool>, draft: RwSignal<String>, generated: Memo<String>, ext: &str, label: &str) {
    let value = if source.get_untracked() { draft.get_untracked() } else { generated.get_untracked() };
    let file = report_file(kind.get_untracked(), ext, &value);
    let what = format!("{label} report");
    leptos::task::spawn_local(async move { crate::board::save_exports(m, vec![file], &what).await });
}
fn ReportFilters(filter: RwSignal<ReportFilter>, rows: Vec<ReportTask>, filters_open: RwSignal<bool>) -> AnyView {
    let mut boards: Vec<_> = rows
        .iter()
        .map(|t| (t.board_id, t.board_name.clone()))
        .collect();
    boards.sort();
    boards.dedup();
    let ids: Vec<_> = boards.iter().map(|(id, _)| *id).collect();
    let mut tags: Vec<_> = rows
        .iter()
        .flat_map(|t| t.tags.iter().map(|tag| tag.name.clone()))
        .collect();
    tags.sort();
    tags.dedup();
    let mut milestones: Vec<(i64, String)> = rows
        .iter()
        .flat_map(|t| t.milestones.iter())
        .map(|ms| (ms.id, ms.name.clone()))
        .collect();
    milestones.sort_by(|a, b| a.1.cmp(&b.1));
    milestones.dedup_by(|a, b| a.0 == b.0);
    let mut versions: Vec<_> = rows
        .iter()
        .flat_map(|t| [t.done_in_version.clone(), t.released_in_version.clone()])
        .flatten()
        .filter(|v| !v.is_empty())
        .collect();
    versions.sort();
    versions.dedup();
    view! { <><button class="btn quiet rep-filter-trigger" type="button" aria-label="Open report filters" on:click=move |_| filters_open.set(true)><FileText size=16 />"Filters"{move || { let f = filter.get(); let count = f.tags.len() + f.milestones.len() + f.versions.len() + (!f.all_boards) as usize + (!f.date_start.is_empty() || !f.date_end.is_empty()) as usize; if count > 0 { format!(" · {count}") } else { String::new() } }}</button>
        <div class="rep-filter-overlay" class:open=move || filters_open.get() aria-hidden=move || (!filters_open.get()).to_string()>
        <button class="rep-filter-backdrop" type="button" aria-label="Close report filters" on:click=move |_| filters_open.set(false)></button>
        <section class="rep-filters" role="dialog" aria-modal="true" aria-label="Report filters">
        <header class="rep-filter-head"><div><span class="eyebrow">"REFINE REPORT"</span><h3>"Filters"</h3><p>"Choose what belongs in the report. Changes appear immediately."</p></div><button class="icon-btn" type="button" aria-label="Close report filters" on:click=move |_| filters_open.set(false)><X size=18 /></button></header>
        <div class="rep-filter-grid">
        <section><h4>"Boards"</h4><div class="chips"><button class="chip" class:active=move || filter.get().all_boards type="button" on:click=move |_| filter.update(|f| { f.all_boards = true; f.boards.clear(); })>"All"</button>{boards.into_iter().map(|(id, name)| { let all = ids.clone(); view! { <button class="chip" class:active=move || !filter.get().all_boards && filter.get().boards.contains(&id) type="button" on:click=move |_| filter.update(|f| { if f.all_boards { f.all_boards = false; f.boards = all.iter().copied().filter(|x| *x != id).collect(); } else if let Some(i) = f.boards.iter().position(|x| *x == id) { f.boards.remove(i); } else { f.boards.push(id); } })>{name}</button> }}).collect::<Vec<_>>()}</div></section>
        <section><h4>"Tags"</h4><div class="chips">{tags.into_iter().map(|name| { let value = name.clone(); let active_value = value.clone(); view! { <button class="chip" class:active=move || filter.get().tags.contains(&active_value) type="button" on:click=move |_| filter.update(|f| ReportFilter::toggle(&mut f.tags, value.clone()))>{name}</button> }}).collect::<Vec<_>>()}</div></section>
        <section><h4>"Milestones"</h4>{if milestones.is_empty() { view! { <p class="filter-empty">"No milestones in this report yet."</p> }.into_any() } else { view! { <div class="chips">{milestones.into_iter().map(|(id, name)| { let active_id = id; view! { <button class="chip" class:active=move || filter.get().milestones.contains(&active_id) type="button" on:click=move |_| filter.update(|f| { if let Some(i) = f.milestones.iter().position(|x| *x == id) { f.milestones.remove(i); } else { f.milestones.push(id); } })>{name}</button> }}).collect::<Vec<_>>()}</div> }.into_any() }}</section>
        <section><h4>"Versions"</h4>{if versions.is_empty() { view! { <p class="filter-empty">"No versions in this report yet."</p> }.into_any() } else { view! { <div class="chips">{versions.into_iter().map(|name| { let value = name.clone(); let active_value = value.clone(); view! { <button class="chip" class:active=move || filter.get().versions.contains(&active_value) type="button" on:click=move |_| filter.update(|f| ReportFilter::toggle(&mut f.versions, value.clone()))>{name}</button> }}).collect::<Vec<_>>()}</div> }.into_any() }}</section>
        <section class="rep-date-range"><h4>"Date range"</h4><p class="muted">"Match cards by their added, completed, or released date."</p><div class="rep-date-fields"><label><span>"Group by"</span><select class="text" aria-label="Date precision" prop:value=move || if filter.get().date_precision == 7 { "7" } else if filter.get().date_precision == 4 { "4" } else { "10" } on:change=move |ev| filter.update(|f| { f.date_precision = event_target_value(&ev).parse().unwrap_or(10); f.date_start.clear(); f.date_end.clear(); })><option value="10">"Day"</option><option value="7">"Month"</option><option value="4">"Year"</option></select></label><label><span>"From"</span><input class="text" type=move || if filter.get().date_precision == 7 { "month" } else if filter.get().date_precision == 4 { "number" } else { "date" } placeholder=move || if filter.get().date_precision == 4 { "YYYY" } else { "" } min=move || if filter.get().date_precision == 4 { "1000" } else { "" } max=move || if filter.get().date_precision == 4 { "9999" } else { "" } prop:value=move || filter.get().date_start on:input=move |ev| filter.update(|f| f.date_start = event_target_value(&ev)) /></label><label><span>"Through"</span><input class="text" type=move || if filter.get().date_precision == 7 { "month" } else if filter.get().date_precision == 4 { "number" } else { "date" } placeholder=move || if filter.get().date_precision == 4 { "YYYY" } else { "" } min=move || if filter.get().date_precision == 4 { "1000" } else { "" } max=move || if filter.get().date_precision == 4 { "9999" } else { "" } prop:value=move || filter.get().date_end on:input=move |ev| filter.update(|f| f.date_end = event_target_value(&ev)) /></label></div></section><section class="rep-toggles"><h4>"Display options"</h4><label><input type="checkbox" prop:checked=move || filter.get().prefer_done_message on:click=move |_| filter.update(|f| f.prefer_done_message = !f.prefer_done_message) />" Prefer completion note over task name"</label><label><input type="checkbox" prop:checked=move || filter.get().include_upcoming on:click=move |_| filter.update(|f| f.include_upcoming = !f.include_upcoming) />" Include upcoming"</label><label><input type="checkbox" prop:checked=move || filter.get().include_hidden_cards on:click=move |_| filter.update(|f| f.include_hidden_cards = !f.include_hidden_cards) />" Include hidden cards"</label><label><input type="checkbox" prop:checked=move || filter.get().include_hidden_lists on:click=move |_| filter.update(|f| f.include_hidden_lists = !f.include_hidden_lists) />" Include hidden lists"</label></section>
    </div><footer class="rep-filter-footer"><button class="btn quiet" type="button" on:click=move |_| filter.set(ReportFilter { all_boards: true, include_upcoming: true, include_hidden_cards: true, include_hidden_lists: true, ..Default::default() })>"Reset filters"</button><button class="btn primary" type="button" on:click=move |_| filters_open.set(false)>"Done"</button></footer></section></div></> }.into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: i64) -> ReportTask {
        ReportTask {
            id,
            board_id: 1,
            name: format!("Task {id}"),
            ..Default::default()
        }
    }

    #[test]
    fn report_filters_by_milestone_id_with_any_of_semantics() {
        let mut linked = task(1);
        linked.milestones.push(taskitty_model::Milestone {
            id: 7,
            name: "v1.0".into(),
            ..Default::default()
        });
        linked.milestones.push(taskitty_model::Milestone {
            id: 8,
            name: "Beta".into(),
            ..Default::default()
        });
        let mut other = task(2);
        // Same display name as a milestone on another card, but a different id.
        other.milestones.push(taskitty_model::Milestone {
            id: 9,
            name: "v1.0".into(),
            ..Default::default()
        });
        let bare = task(3);
        let rows = vec![linked, other, bare];

        // Empty selection disables the section (all rows visible).
        assert_eq!(
            ReportFilter {
                all_boards: true,
                ..Default::default()
            }
            .visible(&rows)
            .len(),
            3
        );
        // Any-of semantics match by id.
        let f = ReportFilter {
            all_boards: true,
            milestones: vec![8],
            ..Default::default()
        };
        assert_eq!(
            f.visible(&rows).iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![1]
        );
        // A same-named milestone with a different id does not match.
        let f = ReportFilter {
            all_boards: true,
            milestones: vec![9],
            ..Default::default()
        };
        assert_eq!(
            f.visible(&rows).iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![2]
        );
    }

    #[test]
    fn report_filters_honor_hidden_cards_lists_and_versions() {
        let mut visible = task(1);
        visible.done_in_version = Some("v1".into());
        let mut hidden_card = task(2);
        hidden_card.hidden = true;
        hidden_card.done_in_version = Some("v1".into());
        let mut hidden_list = task(3);
        hidden_list.list_hidden = true;
        hidden_list.done_in_version = Some("v2".into());
        let rows = vec![visible, hidden_card, hidden_list];
        let filter = ReportFilter {
            all_boards: true,
            include_hidden_cards: false,
            include_hidden_lists: false,
            versions: vec!["v1".into()],
            ..Default::default()
        };
        assert_eq!(
            filter
                .visible(&rows)
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            vec![1]
        );
    }

    #[test]
    fn progress_text_includes_upcoming_only_when_requested() {
        let rows = vec![task(1)];
        let yes = ReportFilter {
            all_boards: true,
            include_upcoming: true,
            ..Default::default()
        };
        let no = ReportFilter {
            all_boards: true,
            ..Default::default()
        };
        assert!(report_text(ReportKind::Progress, &yes, &rows).contains("Upcoming"));
        assert!(!report_text(ReportKind::Progress, &no, &rows).contains("Upcoming"));
    }

    #[test]
    fn progress_window_bounds_large_flattened_reports() {
        let mut rows = Vec::new();
        for id in 1..=120 {
            let mut item = task(id);
            item.done = true;
            item.done_in_version = Some("v1".into());
            rows.push(item);
        }
        let filter = ReportFilter { all_boards: true, ..Default::default() };
        let visible = filter.visible(&rows);
        let flat = progress_rows(&visible, &filter);
        assert!(flat.len() > PROGRESS_INITIAL_ROWS);
        let first = progress_window(&flat, 0.0, 240.0);
        assert!(first.start == 0 && first.end < flat.len());
        let deep = progress_window(&flat, 2_000.0, 240.0);
        assert!(deep.start > 0 && deep.end <= flat.len());
        assert!(progress_window_items(&flat, deep).len() < flat.len());
    }

    #[test]
    fn roadmap_date_modes_use_the_corresponding_lifecycle_timestamp() {
        let mut item = task(1);
        item.added_datetime = Some("2026-01-04T00:00:00.000Z".into());
        item.done_datetime = Some("2026-02-05T00:00:00.000Z".into());
        item.released_datetime = Some("2026-03-06T00:00:00.000Z".into());
        assert_eq!(
            RoadmapPeriod::Month.key(RoadmapDate::Added.date(&item)),
            "2026-01"
        );
        assert_eq!(
            RoadmapPeriod::Month.key(RoadmapDate::Done.date(&item)),
            "2026-02"
        );
        assert_eq!(
            RoadmapPeriod::Month.key(RoadmapDate::Released.date(&item)),
            "2026-03"
        );
    }

    #[test]
    fn roadmap_group_titles_identify_the_selected_timestamp() {
        assert_eq!(
            roadmap_group_title(RoadmapDate::Done, "2026 Q1"),
            "Completed · 2026 Q1"
        );
        assert_eq!(
            roadmap_group_title(RoadmapDate::Done, "Unscheduled"),
            "No completion date"
        );
    }

    #[test]
    fn roadmap_groups_quarterly_lanes_into_weekly_task_groups() {
        let mut first = task(1);
        first.done_datetime = Some("2026-02-02T00:00:00.000Z".into());
        let mut second = task(2);
        second.done_datetime = Some("2026-02-03T00:00:00.000Z".into());
        let mut third = task(3);
        third.done_datetime = Some("2026-02-09T00:00:00.000Z".into());
        let quarter_groups = roadmap_time_groups(
            vec![first.clone(), second.clone(), third.clone()],
            RoadmapDate::Done,
            RoadmapPeriod::Quarter,
        );
        assert_eq!(quarter_groups["2026 Q1"].len(), 3);
        let week_groups = roadmap_time_groups(
            vec![first, second, third],
            RoadmapDate::Done,
            RoadmapPeriod::Week,
        );
        assert_eq!(week_groups["2026 W06"].len(), 2);
        assert_eq!(week_groups["2026 W07"].len(), 1);
    }

    #[test]
    fn roadmap_period_keys_group_by_day_and_hour() {
        let morning = Some("2026-02-02T08:15:00.000Z");
        let same_hour = Some("2026-02-02T08:59:59.000Z");
        let next_hour = Some("2026-02-02T09:00:00.000Z");
        let next_day = Some("2026-02-03T08:15:00.000Z");
        assert_eq!(RoadmapPeriod::Hour.key(morning), "2026-02-02 08:00");
        assert_eq!(
            RoadmapPeriod::Hour.key(same_hour),
            RoadmapPeriod::Hour.key(morning)
        );
        assert_ne!(
            RoadmapPeriod::Hour.key(next_hour),
            RoadmapPeriod::Hour.key(morning)
        );
        assert_eq!(RoadmapPeriod::Day.key(morning), "2026-02-02");
        assert_eq!(RoadmapPeriod::Day.key(next_day), "2026-02-03");
        let mut first = task(1);
        first.done_datetime = Some("2026-02-02T08:15:00.000Z".into());
        let mut second = task(2);
        second.done_datetime = Some("2026-02-02T08:59:00.000Z".into());
        let mut third = task(3);
        third.done_datetime = Some("2026-02-02T09:15:00.000Z".into());
        let hour_groups = roadmap_time_groups(
            vec![first, second, third],
            RoadmapDate::Done,
            RoadmapPeriod::Hour,
        );
        assert_eq!(hour_groups["2026-02-02 08:00"].len(), 2);
        assert_eq!(hour_groups["2026-02-02 09:00"].len(), 1);
    }
}
