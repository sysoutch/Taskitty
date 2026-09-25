//! Unity-style progress reporter: generated Progress report, Changelog, and
//! Roadmap text from one IPC snapshot, with report-local filters.

use std::collections::BTreeMap;
use chrono::{Datelike, NaiveDate, NaiveDateTime, Timelike};
use leptos::prelude::*;
use taskitty_model::ReportTask;
use crate::app::{event_target_value, set_status, AppModel};

async fn load(m: AppModel, rows: WriteSignal<Vec<ReportTask>>, loaded: WriteSignal<bool>) {
    match crate::ipc::get_report_tasks().await {
        Ok(v) => { rows.set(v); loaded.set(true); }
        Err(e) => set_status(m, format!("failed to load report: {e}")),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReportKind { Progress, Changelog, Roadmap }
impl ReportKind { fn label(self) -> &'static str { match self { Self::Progress => "Progress report", Self::Changelog => "Changelog", Self::Roadmap => "Roadmap" } } }

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoadmapDate { Added, Done, Released }
impl RoadmapDate {
    fn label(self) -> &'static str { match self { Self::Added => "Added", Self::Done => "Done", Self::Released => "Released" } }
    fn date<'a>(self, task: &'a ReportTask) -> Option<&'a str> { match self { Self::Added => task.added_datetime.as_deref(), Self::Done => task.done_datetime.as_deref(), Self::Released => task.released_datetime.as_deref() } }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum RoadmapOrder { OldestFirst, NewestFirst }
impl RoadmapOrder { fn label(self) -> &'static str { match self { Self::OldestFirst => "Oldest first", Self::NewestFirst => "Newest first" } } }

#[derive(Clone, Copy, PartialEq, Eq)]
enum RoadmapPeriod { Hour, Day, Week, Month, Quarter }
impl RoadmapPeriod {
    fn label(self) -> &'static str { match self { Self::Hour => "Hour", Self::Day => "Day", Self::Week => "Week", Self::Month => "Month", Self::Quarter => "Quarter" } }
    fn key(self, date: Option<&str>) -> String {
        let Some(raw) = date else { return "Unscheduled".into(); };
        if self == Self::Hour {
            for fmt in ["%Y-%m-%dT%H:%M:%S%.f%Z", "%Y-%m-%d %H:%M:%S%.f"] {
                if let Ok(dt) = NaiveDateTime::parse_from_str(raw, fmt) {
                    return format!("{:04}-{:02}-{:02} {:02}:00", dt.year(), dt.month(), dt.day(), dt.hour());
                }
            }
            return raw.get(..13).map(|s| s.replace('T', " ")).unwrap_or_else(|| raw.to_string());
        }
        let Some(date) = raw.get(..10) else { return "Unscheduled".into(); };
        let Ok(date) = NaiveDate::parse_from_str(date, "%Y-%m-%d") else { return date.into(); };
        match self {
            Self::Hour => unreachable!("hour keys are returned above"),
            Self::Day => format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day()),
            Self::Week => { let week = date.iso_week(); format!("{} W{:02}", week.year(), week.week()) }
            Self::Month => format!("{:04}-{:02}", date.year(), date.month()),
            Self::Quarter => format!("{} Q{}", date.year(), (date.month0() / 3) + 1),
        }
    }
}

#[derive(Clone, Default)]
struct ReportFilter { all_boards: bool, boards: Vec<i64>, tags: Vec<String>, milestones: Vec<i64>, versions: Vec<String>, date: String, include_upcoming: bool, include_hidden_cards: bool, include_hidden_lists: bool, prefer_done_message: bool }
impl ReportFilter {
    fn visible<'a>(&self, rows: &'a [ReportTask]) -> Vec<&'a ReportTask> {
        rows.iter().filter(|t| (self.all_boards || self.boards.contains(&t.board_id))
            && (self.tags.is_empty() || t.tags.iter().any(|tag| self.tags.contains(&tag.name)))
            && (self.milestones.is_empty() || t.milestones.iter().any(|ms| self.milestones.contains(&ms.id)))
            && (self.versions.is_empty() || t.done_in_version.as_ref().is_some_and(|v| self.versions.contains(v)) || t.released_in_version.as_ref().is_some_and(|v| self.versions.contains(v)))
            && (self.include_hidden_cards || !t.hidden) && (self.include_hidden_lists || !t.list_hidden)
            && (self.date.is_empty() || t.done_datetime.as_ref().is_some_and(|d| d.starts_with(&self.date)) || t.added_datetime.as_ref().is_some_and(|d| d.starts_with(&self.date)) || t.released_datetime.as_ref().is_some_and(|d| d.starts_with(&self.date)))).collect()
    }
    fn toggle(values: &mut Vec<String>, value: String) { if let Some(i) = values.iter().position(|v| v == &value) { values.remove(i); } else { values.push(value); } }
}

fn version(t: &ReportTask) -> String { t.released_in_version.clone().or_else(|| t.done_in_version.clone()).filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "Unversioned".into()) }
fn tag_groups<'a>(tasks: &[&'a ReportTask]) -> BTreeMap<String, Vec<&'a ReportTask>> {
    let mut groups = BTreeMap::new();
    for task in tasks { if task.tags.is_empty() { groups.entry("Other".into()).or_insert_with(Vec::new).push(*task); } for tag in &task.tags { groups.entry(tag.name.clone()).or_insert_with(Vec::new).push(*task); } }
    groups
}
fn task_label(task: &ReportTask, prefer_done_message: bool) -> String { if prefer_done_message { task.done_message.clone().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| task.name.clone()) } else { task.name.clone() } }
/// Completed/released rows grouped by version string; shared by the text generator and the
/// structured Progress preview so both stay in sync. Iterate `.rev()` for newest-first order.
fn progress_version_groups<'a>(visible: &'a [&'a ReportTask]) -> BTreeMap<String, Vec<&'a ReportTask>> {
    let mut versions: BTreeMap<String, Vec<&'a ReportTask>> = BTreeMap::new();
    for task in visible.iter().copied().filter(|t| t.released || t.done) { versions.entry(version(task)).or_default().push(task); }
    versions
}
/// Open rows (not done, not released) — the Progress report's "Upcoming" section.
fn upcoming_tasks<'a>(visible: &'a [&'a ReportTask]) -> Vec<&'a ReportTask> { visible.iter().copied().filter(|t| !t.done && !t.released).collect() }
fn report_text(kind: ReportKind, f: &ReportFilter, rows: &[ReportTask]) -> String {
    let visible = f.visible(rows);
    if visible.is_empty() { return format!("## Taskitty {}\n\n_No tasks match the current report filters._\n", kind.label()); }
    let mut out = format!("## Taskitty {}\n\n", kind.label());
    if kind == ReportKind::Roadmap {
        out.push_str("A time-based view of work recorded in this workspace.\n");
        let mut quarters: BTreeMap<String, Vec<&ReportTask>> = BTreeMap::new();
        for task in visible { let key = task.done_datetime.as_ref().or(task.added_datetime.as_ref()).and_then(|d| { let mut bits = d.split('-'); Some(format!("{} Q{}", bits.next()?, (bits.next()?.parse::<u32>().ok()?.saturating_sub(1) / 3) + 1)) }).unwrap_or_else(|| "Unscheduled".into()); quarters.entry(key).or_default().push(task); }
        for (quarter, tasks) in quarters { out.push_str(&format!("\n### {quarter}\n")); for task in tasks { out.push_str(&format!("- {}\n", task_label(task, f.prefer_done_message))); } }
        return out;
    }
    if kind == ReportKind::Progress { out.push_str("Here is what has moved forward, grouped by release and area.\n"); }
    let versions = progress_version_groups(&visible);
    if versions.is_empty() { out.push_str("_No completed work matches these filters yet._\n"); }
    for (v, tasks) in versions.into_iter().rev() { out.push_str(&format!("\n### {v}\n")); for (tag, items) in tag_groups(&tasks) { out.push_str(&format!("\n**{tag}**\n")); for task in items { out.push_str(&format!("- {}\n", task_label(task, f.prefer_done_message))); } } }
    let upcoming = upcoming_tasks(&visible);
    if kind == ReportKind::Progress && f.include_upcoming && !upcoming.is_empty() { out.push_str("\n### Upcoming\n"); for (tag, items) in tag_groups(&upcoming) { out.push_str(&format!("\n**{tag}**\n")); for task in items { out.push_str(&format!("- {}\n", task_label(task, f.prefer_done_message))); } } }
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

fn roadmap_time_groups(tasks: Vec<ReportTask>, date_field: RoadmapDate, period: RoadmapPeriod) -> BTreeMap<String, Vec<ReportTask>> {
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
    let src = RwSignal::new(crate::app::cover_cached(m.clone(), task_id));
    if has_cover && src.get().is_none() {
        let m2 = m.clone();
        leptos::task::spawn_local(async move { crate::app::load_card_cover(m2, task_id).await });
    }
    move || match src.get() { Some(url) if !url.is_empty() => view! { <img class="rep-cover" src=url alt="" /> }.into_any(), _ => view! {}.into_any() }
}

/// One Progress-report row: optional cover thumbnail plus the task label.
fn ProgressRow(m: &AppModel, task_id: i64, has_cover: bool, label: String) -> AnyView {
    view! { <li class="rep-row-line">{cover_image(m, task_id, has_cover)}<span class="rep-row-label">{label}</span></li> }.into_any()
}

/// Structured preview of the Progress report with card cover thumbnails beside each row.
/// Mirrors [`report_text`] grouping (version → tag → task) via the shared helpers; the
/// Changelog stays plain text by design.
fn ProgressDoc(m: &AppModel, rows: Vec<ReportTask>, filter: ReportFilter) -> AnyView {
    let visible = filter.visible(&rows);
    if visible.is_empty() { return view! { <p class="muted">"No tasks match the current report filters."</p> }.into_any(); }
    let versions = progress_version_groups(&visible);
    let completed: Vec<_> = versions.into_iter().rev().map(|(v, tasks)| {
        view! { <section class="rep-version"><h3>{v}</h3>{tag_groups(&tasks).into_iter().map(|(tag, items)| view! { <div class="rep-tag-block"><strong>{tag}</strong><ul class="rep-cover-list">{items.into_iter().map(|t| ProgressRow(m, t.id, t.cover_attachment_id.is_some(), task_label(t, filter.prefer_done_message))).collect::<Vec<_>>()}</ul></div> }).collect::<Vec<_>>()}</section> }
    }).collect();
    let upcoming = upcoming_tasks(&visible);
    let upcoming_section: AnyView = if filter.include_upcoming && !upcoming.is_empty() {
        view! { <section class="rep-version"><h3>"Upcoming"</h3>{tag_groups(&upcoming).into_iter().map(|(tag, items)| view! { <div class="rep-tag-block"><strong>{tag}</strong><ul class="rep-cover-list">{items.into_iter().map(|t| ProgressRow(m, t.id, t.cover_attachment_id.is_some(), task_label(t, filter.prefer_done_message))).collect::<Vec<_>>()}</ul></div> }).collect::<Vec<_>>()}</section> }.into_any()
    } else { view! {}.into_any() };
    let completed_block: AnyView = if completed.is_empty() {
        view! { <p class="muted">"No completed work matches these filters yet."</p> }.into_any()
    } else {
        view! { <>{completed}</> }.into_any()
    };
    view! { <article class="markdown-preview rep-doc"><h2>"Taskitty Progress report"</h2><p>"Here is what has moved forward, grouped by release and area."</p>{completed_block}{upcoming_section}</article> }.into_any()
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

fn RoadmapView(m: &AppModel, filter: ReportFilter, rows: Vec<ReportTask>, date_field: RoadmapDate, lane_period: RoadmapPeriod, task_period: RoadmapPeriod, order: RoadmapOrder) -> AnyView {
    let mut groups: BTreeMap<String, Vec<ReportTask>> = BTreeMap::new();
    for task in filter.visible(&rows) { groups.entry(lane_period.key(date_field.date(task))).or_default().push(task.clone()); }
    if groups.is_empty() { return view! { <p class="muted">"No tasks match the current roadmap filters."</p> }.into_any(); }
    let mut lanes: Vec<_> = groups.into_iter().collect();
    if order == RoadmapOrder::NewestFirst { lanes.reverse(); }
    view! { <section class="roadmap-canvas">{lanes.into_iter().map(|(lane_key, tasks)| { let title = roadmap_group_title(date_field, &lane_key); let mut task_groups: Vec<_> = roadmap_time_groups(tasks, date_field, task_period).into_iter().collect(); if order == RoadmapOrder::NewestFirst { task_groups.reverse(); } let task_count = task_groups.iter().map(|(_, tasks)| tasks.len()).sum::<usize>(); view! { <section class="roadmap-quarter"><header><h3>{title}</h3><span class="count">{task_count}</span></header><div class="roadmap-lane">{task_groups.into_iter().map(|(group_key, mut tasks)| { tasks.sort_by(|a, b| date_field.date(a).cmp(&date_field.date(b)).then(a.name.cmp(&b.name))); if order == RoadmapOrder::NewestFirst { tasks.reverse(); } view! { <section class="roadmap-time-group"><h4>{group_key}</h4><div class="roadmap-time-tasks">{tasks.into_iter().map(|task| { let tooltip = [task.board_name.clone(), task.list_name.clone(), date_field.date(&task).unwrap_or("No matching date").to_string()].into_iter().filter(|v| !v.is_empty()).collect::<Vec<_>>().join(" / "); let state = if task.released { "released" } else if task.done { "done" } else { "planned" }; view! { <div class=format!("roadmap-task {state}") title=tooltip>{cover_image(m, task.id, task.cover_attachment_id.is_some())}<span>{task.name}</span></div> }}).collect::<Vec<_>>()}</div></section> }}).collect::<Vec<_>>()}</div></section> } }).collect::<Vec<_>>()}</section> }.into_any()
}

pub fn ReportArea(m: AppModel) -> impl IntoView {
    let (rows, set_rows) = signal::<Vec<ReportTask>>(Vec::new());
    let (loaded, set_loaded) = signal(false);
    let filter = RwSignal::new(ReportFilter { all_boards: true, include_upcoming: true, include_hidden_cards: true, include_hidden_lists: true, ..Default::default() });
    let kind = RwSignal::new(ReportKind::Progress);
    let source = RwSignal::new(false);
    let draft = RwSignal::new(String::new());
    let roadmap_date = RwSignal::new(RoadmapDate::Done);
    let roadmap_lane_period = RwSignal::new(RoadmapPeriod::Quarter);
    let roadmap_task_period = RwSignal::new(RoadmapPeriod::Week);
    let roadmap_order = RwSignal::new(RoadmapOrder::OldestFirst);
    leptos::task::spawn_local(async move { load(m, set_rows, set_loaded).await });
    view! { <main class="board rep">
        <header class="rep-head"><div><span class="rep-kicker">"WORKSPACE NARRATIVE"</span><h2>{move || kind.get().label()}</h2><p>"Generate a shareable summary from the current workspace."</p></div><div class="rep-actions">{kind_button(kind, ReportKind::Progress)}{kind_button(kind, ReportKind::Changelog)}{kind_button(kind, ReportKind::Roadmap)}<button class="btn quiet" type="button" on:click=move |_| source.update(|v| *v = !*v)>{move || if source.get() { "Preview" } else { "Edit text" }}</button></div><button class="btn quiet" type="button" on:click=move |_| { let copy = m; leptos::task::spawn_local(async move { load(copy, set_rows, set_loaded).await }); }>"Refresh"</button></header>
        {move || { let now = rows.get(); if !loaded.get() && now.is_empty() { return view! { <p class="muted">"Loading report..."</p> }.into_any(); } let shown = filter.get().visible(&now); let total = shown.len(); let done = shown.iter().filter(|t| t.done).count(); let released = shown.iter().filter(|t| t.released).count(); let pct = if total == 0 { 0. } else { (done as f64 / total as f64 * 100.).round() }; let report_kind = kind.get(); let generated = report_text(report_kind, &filter.get(), &now); if !source.get() { draft.set(generated.clone()); } let roadmap_controls = if report_kind == ReportKind::Roadmap && !source.get() { RoadmapControls(roadmap_date, roadmap_lane_period, roadmap_task_period, roadmap_order) } else { view! {}.into_any() }; if source.get() { view! { <>{ReportSummary(total, done, released, pct)}{ReportFilters(filter, now.clone())}<section class="rep-document"><textarea class="rep-editor" prop:value=move || draft.get() on:input=move |ev| draft.set(event_target_value(&ev))></textarea></section></> }.into_any() } else { let preview = match report_kind { ReportKind::Roadmap => RoadmapView(&m, filter.get(), now.clone(), roadmap_date.get(), roadmap_lane_period.get(), roadmap_task_period.get(), roadmap_order.get()), ReportKind::Progress => ProgressDoc(&m, now.clone(), filter.get()), ReportKind::Changelog => MarkdownPreview(generated) }; view! { <>{ReportSummary(total, done, released, pct)}{ReportFilters(filter, now.clone())}{roadmap_controls}<section class="rep-document roadmap-document">{preview}</section></> }.into_any() } }}
    </main> }
}
fn RoadmapControls(date: RwSignal<RoadmapDate>, lane_period: RwSignal<RoadmapPeriod>, task_period: RwSignal<RoadmapPeriod>, order: RwSignal<RoadmapOrder>) -> AnyView {
    view! { <div class="roadmap-controls"><span class="muted">"Date:"</span>{[RoadmapDate::Added, RoadmapDate::Done, RoadmapDate::Released].into_iter().map(|value| view! { <button class="chip" class:active=move || date.get() == value type="button" on:click=move |_| date.set(value)>{value.label()}</button> }).collect::<Vec<_>>()}<span class="muted">"Timeline:"</span>{[RoadmapPeriod::Hour, RoadmapPeriod::Day, RoadmapPeriod::Week, RoadmapPeriod::Month, RoadmapPeriod::Quarter].into_iter().map(|value| view! { <button class="chip" class:active=move || lane_period.get() == value type="button" on:click=move |_| lane_period.set(value)>{value.label()}</button> }).collect::<Vec<_>>()}<span class="muted">"Tasks:"</span>{[RoadmapPeriod::Hour, RoadmapPeriod::Day, RoadmapPeriod::Week, RoadmapPeriod::Month, RoadmapPeriod::Quarter].into_iter().map(|value| view! { <button class="chip" class:active=move || task_period.get() == value type="button" on:click=move |_| task_period.set(value)>{value.label()}</button> }).collect::<Vec<_>>()}<span class="muted">"Order:"</span>{[RoadmapOrder::OldestFirst, RoadmapOrder::NewestFirst].into_iter().map(|value| view! { <button class="chip" class:active=move || order.get() == value type="button" on:click=move |_| order.set(value)>{value.label()}</button> }).collect::<Vec<_>>()}</div> }.into_any()
}
fn kind_button(kind: RwSignal<ReportKind>, value: ReportKind) -> impl IntoView { view! { <button class=move || if kind.get() == value { "btn rep-tab active" } else { "btn quiet rep-tab" } type="button" on:click=move |_| kind.set(value)>{value.label()}</button> } }
fn ReportFilters(filter: RwSignal<ReportFilter>, rows: Vec<ReportTask>) -> AnyView {
    let mut boards: Vec<_> = rows.iter().map(|t| (t.board_id, t.board_name.clone())).collect(); boards.sort(); boards.dedup(); let ids: Vec<_> = boards.iter().map(|(id, _)| *id).collect();
    let mut tags: Vec<_> = rows.iter().flat_map(|t| t.tags.iter().map(|tag| tag.name.clone())).collect(); tags.sort(); tags.dedup(); let mut milestones: Vec<(i64, String)> = rows.iter().flat_map(|t| t.milestones.iter()).map(|ms| (ms.id, ms.name.clone())).collect(); milestones.sort_by(|a, b| a.1.cmp(&b.1)); milestones.dedup_by(|a, b| a.0 == b.0); let mut versions: Vec<_> = rows.iter().flat_map(|t| [t.done_in_version.clone(), t.released_in_version.clone()]).flatten().filter(|v| !v.is_empty()).collect(); versions.sort(); versions.dedup();
    view! { <details class="rep-filters"><summary>"Report filters"</summary><div class="rep-filter-grid">
        <section><h4>"Boards"</h4><div class="chips"><button class="chip" class:active=move || filter.get().all_boards type="button" on:click=move |_| filter.update(|f| { f.all_boards = true; f.boards.clear(); })>"All"</button>{boards.into_iter().map(|(id, name)| { let all = ids.clone(); view! { <button class="chip" class:active=move || !filter.get().all_boards && filter.get().boards.contains(&id) type="button" on:click=move |_| filter.update(|f| { if f.all_boards { f.all_boards = false; f.boards = all.iter().copied().filter(|x| *x != id).collect(); } else if let Some(i) = f.boards.iter().position(|x| *x == id) { f.boards.remove(i); } else { f.boards.push(id); } })>{name}</button> }}).collect::<Vec<_>>()}</div></section>
        <section><h4>"Tags"</h4><div class="chips">{tags.into_iter().map(|name| { let value = name.clone(); let active_value = value.clone(); view! { <button class="chip" class:active=move || filter.get().tags.contains(&active_value) type="button" on:click=move |_| filter.update(|f| ReportFilter::toggle(&mut f.tags, value.clone()))>{name}</button> }}).collect::<Vec<_>>()}</div></section>
        <section><h4>"Milestones"</h4><div class="chips">{milestones.into_iter().map(|(id, name)| { let active_id = id; view! { <button class="chip" class:active=move || filter.get().milestones.contains(&active_id) type="button" on:click=move |_| filter.update(|f| { if let Some(i) = f.milestones.iter().position(|x| *x == id) { f.milestones.remove(i); } else { f.milestones.push(id); } })>{name}</button> }}).collect::<Vec<_>>()}</div></section>
        <section><h4>"Versions"</h4><div class="chips">{versions.into_iter().map(|name| { let value = name.clone(); let active_value = value.clone(); view! { <button class="chip" class:active=move || filter.get().versions.contains(&active_value) type="button" on:click=move |_| filter.update(|f| ReportFilter::toggle(&mut f.versions, value.clone()))>{name}</button> }}).collect::<Vec<_>>()}</div></section>
        <section><h4>"Date"</h4><input type="date" prop:value=move || filter.get().date on:input=move |ev| filter.update(|f| f.date = event_target_value(&ev)) /></section><section class="rep-toggles"><label><input type="checkbox" prop:checked=move || filter.get().prefer_done_message on:click=move |_| filter.update(|f| f.prefer_done_message = !f.prefer_done_message) />" Prefer completion note over task name"</label><label><input type="checkbox" prop:checked=move || filter.get().include_upcoming on:click=move |_| filter.update(|f| f.include_upcoming = !f.include_upcoming) />" Include upcoming"</label><label><input type="checkbox" prop:checked=move || filter.get().include_hidden_cards on:click=move |_| filter.update(|f| f.include_hidden_cards = !f.include_hidden_cards) />" Include hidden cards"</label><label><input type="checkbox" prop:checked=move || filter.get().include_hidden_lists on:click=move |_| filter.update(|f| f.include_hidden_lists = !f.include_hidden_lists) />" Include hidden lists"</label></section>
    </div></details> }.into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: i64) -> ReportTask { ReportTask { id, board_id: 1, name: format!("Task {id}"), ..Default::default() } }

    #[test]
    fn report_filters_by_milestone_id_with_any_of_semantics() {
        let mut linked = task(1);
        linked.milestones.push(taskitty_model::Milestone { id: 7, name: "v1.0".into(), ..Default::default() });
        linked.milestones.push(taskitty_model::Milestone { id: 8, name: "Beta".into(), ..Default::default() });
        let mut other = task(2);
        // Same display name as a milestone on another card, but a different id.
        other.milestones.push(taskitty_model::Milestone { id: 9, name: "v1.0".into(), ..Default::default() });
        let bare = task(3);
        let rows = vec![linked, other, bare];

        // Empty selection disables the section (all rows visible).
        assert_eq!(ReportFilter { all_boards: true, ..Default::default() }.visible(&rows).len(), 3);
        // Any-of semantics match by id.
        let f = ReportFilter { all_boards: true, milestones: vec![8], ..Default::default() };
        assert_eq!(f.visible(&rows).iter().map(|t| t.id).collect::<Vec<_>>(), vec![1]);
        // A same-named milestone with a different id does not match.
        let f = ReportFilter { all_boards: true, milestones: vec![9], ..Default::default() };
        assert_eq!(f.visible(&rows).iter().map(|t| t.id).collect::<Vec<_>>(), vec![2]);
    }

    #[test]
    fn report_filters_honor_hidden_cards_lists_and_versions() {
        let mut visible = task(1); visible.done_in_version = Some("v1".into());
        let mut hidden_card = task(2); hidden_card.hidden = true; hidden_card.done_in_version = Some("v1".into());
        let mut hidden_list = task(3); hidden_list.list_hidden = true; hidden_list.done_in_version = Some("v2".into());
        let rows = vec![visible, hidden_card, hidden_list];
        let filter = ReportFilter { all_boards: true, include_hidden_cards: false, include_hidden_lists: false, versions: vec!["v1".into()], ..Default::default() };
        assert_eq!(filter.visible(&rows).iter().map(|t| t.id).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn progress_text_includes_upcoming_only_when_requested() {
        let rows = vec![task(1)];
        let yes = ReportFilter { all_boards: true, include_upcoming: true, ..Default::default() };
        let no = ReportFilter { all_boards: true, ..Default::default() };
        assert!(report_text(ReportKind::Progress, &yes, &rows).contains("Upcoming"));
        assert!(!report_text(ReportKind::Progress, &no, &rows).contains("Upcoming"));
    }

    #[test]
    fn roadmap_date_modes_use_the_corresponding_lifecycle_timestamp() {
        let mut item = task(1);
        item.added_datetime = Some("2026-01-04T00:00:00.000Z".into());
        item.done_datetime = Some("2026-02-05T00:00:00.000Z".into());
        item.released_datetime = Some("2026-03-06T00:00:00.000Z".into());
        assert_eq!(RoadmapPeriod::Month.key(RoadmapDate::Added.date(&item)), "2026-01");
        assert_eq!(RoadmapPeriod::Month.key(RoadmapDate::Done.date(&item)), "2026-02");
        assert_eq!(RoadmapPeriod::Month.key(RoadmapDate::Released.date(&item)), "2026-03");
    }

    #[test]
    fn roadmap_group_titles_identify_the_selected_timestamp() {
        assert_eq!(roadmap_group_title(RoadmapDate::Done, "2026 Q1"), "Completed · 2026 Q1");
        assert_eq!(roadmap_group_title(RoadmapDate::Done, "Unscheduled"), "No completion date");
    }

    #[test]
    fn roadmap_groups_quarterly_lanes_into_weekly_task_groups() {
        let mut first = task(1); first.done_datetime = Some("2026-02-02T00:00:00.000Z".into());
        let mut second = task(2); second.done_datetime = Some("2026-02-03T00:00:00.000Z".into());
        let mut third = task(3); third.done_datetime = Some("2026-02-09T00:00:00.000Z".into());
        let quarter_groups = roadmap_time_groups(vec![first.clone(), second.clone(), third.clone()], RoadmapDate::Done, RoadmapPeriod::Quarter);
        assert_eq!(quarter_groups["2026 Q1"].len(), 3);
        let week_groups = roadmap_time_groups(vec![first, second, third], RoadmapDate::Done, RoadmapPeriod::Week);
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
        assert_eq!(RoadmapPeriod::Hour.key(same_hour), RoadmapPeriod::Hour.key(morning));
        assert_ne!(RoadmapPeriod::Hour.key(next_hour), RoadmapPeriod::Hour.key(morning));
        assert_eq!(RoadmapPeriod::Day.key(morning), "2026-02-02");
        assert_eq!(RoadmapPeriod::Day.key(next_day), "2026-02-03");
        let mut first = task(1); first.done_datetime = Some("2026-02-02T08:15:00.000Z".into());
        let mut second = task(2); second.done_datetime = Some("2026-02-02T08:59:00.000Z".into());
        let mut third = task(3); third.done_datetime = Some("2026-02-02T09:15:00.000Z".into());
        let hour_groups = roadmap_time_groups(vec![first, second, third], RoadmapDate::Done, RoadmapPeriod::Hour);
        assert_eq!(hour_groups["2026-02-02 08:00"].len(), 2);
        assert_eq!(hour_groups["2026-02-02 09:00"].len(), 1);
    }
}
