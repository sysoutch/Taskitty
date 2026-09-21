//! Project Outlook — the forecasting view from Unity's
//! `UR_TkOutlookEditorWindow`. It is deliberately local to the active
//! workspace: its filters and work schedule never alter cards or boards.

use std::collections::HashSet;

use chrono::{Datelike, Days, NaiveDate};
use leptos::prelude::*;
use taskitty_model::{OutlookTask, Tag};

use crate::app::{event_target_value, set_status, AppModel};

#[derive(Clone)]
struct Forecast {
  total: usize,
  done: usize,
  remaining: usize,
  hours: f64,
  end: Option<NaiveDate>,
}

fn unit_hours(value: f64, unit: Option<&str>) -> f64 {
  match unit.unwrap_or("hours").trim().to_ascii_lowercase().as_str() {
    "minute" | "minutes" | "min" | "mins" => value / 60.0,
    "day" | "days" => value * 8.0,
    "week" | "weeks" => value * 40.0,
    _ => value,
  }
}

fn tag_hours(tag: &Tag, confidence: f64) -> Option<f64> {
  if !tag.use_estimated_completion_duration {
    return None;
  }
  let min = unit_hours(
    tag.min_estimated_completion_time,
    tag.min_estimated_completion_time_unit.as_deref(),
  );
  let max = unit_hours(
    tag.max_estimated_completion_time,
    tag.max_estimated_completion_time_unit.as_deref(),
  );
  // Unity maps high confidence to the optimistic (minimum) estimate.
  Some(min + (max - min).max(0.0) * (1.0 - confidence.clamp(0.0, 1.0)))
}

fn task_hours(task: &OutlookTask, confidence: f64) -> Option<f64> {
  let hours: f64 = task
    .tags
    .iter()
    .filter_map(|tag| tag_hours(tag, confidence))
    .sum();
  (hours > 0.0).then_some(hours)
}

fn estimate_end_date(
  start: NaiveDate,
  hours: f64,
  schedule: &[f64; 7],
  days_off: &HashSet<NaiveDate>,
) -> Option<NaiveDate> {
  if hours <= 0.0 {
    return Some(start);
  }
  if schedule.iter().all(|hours| *hours <= 0.0) {
    return None;
  }
  let mut remaining = hours;
  let mut day = start;
  // A guard prevents malformed schedules from creating an unbounded loop.
  for _ in 0..36_600 {
    let capacity = if days_off.contains(&day) {
      0.0
    } else {
      schedule[day.weekday().num_days_from_sunday() as usize].max(0.0)
    };
    if capacity > 0.0 {
      if remaining <= capacity {
        return Some(day);
      }
      remaining -= capacity;
    }
    day = day.checked_add_days(Days::new(1))?;
  }
  None
}

fn today() -> NaiveDate {
  let now = js_sys::Date::new_0();
  NaiveDate::from_ymd_opt(
    now.get_full_year() as i32,
    now.get_month() + 1,
    now.get_date(),
  )
  .unwrap_or(NaiveDate::MIN)
}

fn format_hours(hours: f64) -> String {
  let total_minutes = (hours.max(0.0) * 60.0).round() as i64;
  format!("{}h {}m", total_minutes / 60, total_minutes % 60)
}

pub fn OutlookArea(m: AppModel) -> impl IntoView {
  let (tasks, set_tasks) = signal(Vec::<OutlookTask>::new());
  let loaded = RwSignal::new(false);
  let board = RwSignal::new("All".to_string());
  let list = RwSignal::new("All".to_string());
  let tag = RwSignal::new("All".to_string());
  let only_doing = RwSignal::new(false);
  let include_hidden_lists = RwSignal::new(false);
  let include_hidden_tasks = RwSignal::new(false);
  let include_on_hold = RwSignal::new(false);
  let duration_confidence = RwSignal::new(0.66_f64);
  let schedule_confidence = RwSignal::new(0.50_f64);
  let use_buffer = RwSignal::new(false);
  let buffer_minutes = RwSignal::new(0.5_f64);
  let use_average = RwSignal::new(true);
  let schedule = RwSignal::new(vec![0.0, 8.0, 8.0, 8.0, 8.0, 8.0, 0.0]);
  let days_off = RwSignal::new(Vec::<String>::new());
  let day_off_input = RwSignal::new(String::new());
  let load_m = m.clone();
  leptos::task::spawn_local(async move {
    match crate::ipc::get_outlook_tasks().await {
      Ok(rows) => {
        set_tasks.set(rows);
        loaded.set(true);
      }
      Err(error) => {
        set_status(load_m, format!("failed to load Project Outlook: {error}"))
      }
    }
  });
  let refresh_tasks = set_tasks;

  view! { <main class="board outlook">
      <header class="outlook-head"><div><span class="outlook-kicker">"WORKLOAD FORECAST"</span><h2>"Project Outlook"</h2><p>"Forecast the remaining work from duration tags and your work schedule."</p></div><button class="btn quiet" type="button" on:click=move |_| { let m = m.clone(); leptos::task::spawn_local(async move { match crate::ipc::get_outlook_tasks().await { Ok(rows) => { refresh_tasks.set(rows); loaded.set(true); }, Err(error) => set_status(m, format!("failed to refresh Project Outlook: {error}")) } }); }>{"Refresh"}</button></header>
      {move || { if !loaded.get() { return view! { <p class="muted outlook-loading">"Loading workspace forecast…"</p> }.into_any(); }
          let rows = tasks.get();
          let mut boards = rows.iter().map(|task| task.board_name.clone()).collect::<Vec<_>>(); boards.sort(); boards.dedup();
          let mut lists = rows.iter().filter(|task| board.get() == "All" || task.board_name == board.get()).map(|task| task.list_name.clone()).collect::<Vec<_>>(); lists.sort(); lists.dedup();
          let mut tags = rows.iter().flat_map(|task| task.tags.iter().map(|tag| tag.name.clone())).collect::<Vec<_>>(); tags.sort(); tags.dedup();
          let visible = rows.iter().filter(|task| (board.get() == "All" || task.board_name == board.get()) && (list.get() == "All" || task.list_name == list.get()) && (tag.get() == "All" || task.tags.iter().any(|entry| entry.name == tag.get())) && (include_hidden_lists.get() || !task.list_hidden) && (include_hidden_tasks.get() || !task.hidden) && (include_on_hold.get() || !task.on_hold) && (!only_doing.get() || task.doing || task.done)).cloned().collect::<Vec<_>>();
          let done = visible.iter().filter(|task| task.done).count(); let remaining = visible.iter().filter(|task| !task.done).collect::<Vec<_>>();
          let mut hours = 0.0; for task in &remaining { hours += task_hours(task, duration_confidence.get()).unwrap_or_else(|| if use_average.get() { 1.0 } else { 0.0 }); }
          if use_buffer.get() && remaining.len() > 1 { hours += buffer_minutes.get().max(0.0) / 60.0 * (remaining.len() - 1) as f64; }
          let work = schedule.get(); let capacity_confidence = schedule_confidence.get(); let weekly = work.iter().sum::<f64>() * capacity_confidence; let work_days: [f64; 7] = work.iter().map(|hours| hours * capacity_confidence).collect::<Vec<_>>().try_into().unwrap_or([0.0; 7]); let off = days_off.get().into_iter().filter_map(|value| NaiveDate::parse_from_str(&value, "%Y-%m-%d").ok()).collect::<HashSet<_>>(); let forecast = Forecast { total: visible.len(), done, remaining: remaining.len(), hours, end: estimate_end_date(today(), hours, &work_days, &off) }; let tagged_estimates = remaining.iter().filter(|task| task_hours(task, duration_confidence.get()).is_some()).count(); let estimate_coverage = if forecast.remaining == 0 { 100.0 } else { tagged_estimates as f64 / forecast.remaining as f64 * 100.0 }; let health_label = if estimate_coverage >= 85.0 { "Strong signal" } else if estimate_coverage >= 60.0 { "Moderate signal" } else { "Needs estimates" }; let scope = format!("{} / {} / {}", board.get(), list.get(), tag.get());
          view! { <><section class="outlook-summary"><div class="outlook-stat"><span>"Remaining tasks"</span><strong>{forecast.remaining}</strong><small>{format!("{} completed of {}", forecast.done, forecast.total)}</small></div><div class="outlook-stat"><span>"Estimated work"</span><strong>{format_hours(forecast.hours)}</strong><small>{if use_average.get() { "missing estimates use one hour" } else { "only duration-tag estimates" }}</small></div><div class="outlook-stat"><span>"Projected completion"</span><strong>{forecast.end.map(|date| date.format("%a, %b %-d, %Y").to_string()).unwrap_or_else(|| "Set work hours".into())}</strong><small>{format!("{weekly:.1} effective hours per week")}</small></div><div class="outlook-stat outlook-progress"><span>"Progress"</span><strong>{format!("{:.0}%", if forecast.total == 0 { 0.0 } else { forecast.done as f64 / forecast.total as f64 * 100.0 })}</strong><i style=format!("width:{}%", if forecast.total == 0 { 0.0 } else { forecast.done as f64 / forecast.total as f64 * 100.0 })></i></div></section>
          <section class="outlook-brief" aria-label="Forecast quality"><div><span>"Forecast quality"</span><strong>{format!("{tagged_estimates} of {}", forecast.remaining)}</strong><small>"remaining tasks carry duration tags"</small></div><p>{if forecast.remaining == 0 { "Everything in this scope is complete.".to_string() } else if tagged_estimates == forecast.remaining { "Every remaining task has a duration signal.".to_string() } else { format!("{} task{} rely on the fallback estimate.", forecast.remaining - tagged_estimates, if forecast.remaining - tagged_estimates == 1 { "" } else { "s" }) }}</p><span class="outlook-scope">{scope}</span></section>
          <div class="outlook-dashboard"><section class="outlook-capacity" aria-label="Weekly capacity chart"><header><div><span>"CAPACITY SHAPE"</span><strong>{format!("{weekly:.1}h / week")}</strong></div><p>"Effective schedule after your confidence setting."</p></header><div class="outlook-bars">{["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].into_iter().enumerate().map(|(index, day)| { let hours = work[index] * capacity_confidence; let height = (hours / 10.0 * 100.0).clamp(4.0, 100.0); let class = if hours > 0.0 { "outlook-bar active" } else { "outlook-bar" }; view! { <div class=class><i style=format!("height:{height:.1}%")></i><span>{day}</span><small>{format!("{hours:.1}h")}</small></div> } }).collect::<Vec<_>>()}</div></section><section class="outlook-health"><header><span>"FORECAST HEALTH"</span><strong>{health_label}</strong></header><div class="outlook-health-body"><div class="outlook-donut" style=format!("--health:{estimate_coverage:.1}%")><strong>{format!("{estimate_coverage:.0}%")}</strong><span>"coverage"</span></div><ul><li class="good">{format!("{tagged_estimates} duration-tagged")}</li><li class="warn">{format!("{} fallback estimates", forecast.remaining - tagged_estimates)}</li><li class="info">{format!("{:.0}% schedule confidence", capacity_confidence * 100.0)}</li></ul></div></section></div>
          <section class="outlook-grid"><details class="outlook-panel" open><summary>"Filters"</summary><div class="outlook-fields"><label>"Board"<select prop:value=move || board.get() on:change=move |ev| { board.set(event_target_value(&ev)); list.set("All".into()); }><option>"All"</option>{boards.into_iter().map(|name| view! { <option value=name.clone()>{name.clone()}</option> }).collect::<Vec<_>>()}</select></label><label>"List"<select prop:value=move || list.get() on:change=move |ev| list.set(event_target_value(&ev))><option>"All"</option>{lists.into_iter().map(|name| view! { <option value=name.clone()>{name.clone()}</option> }).collect::<Vec<_>>()}</select></label><label>"Tag"<select prop:value=move || tag.get() on:change=move |ev| tag.set(event_target_value(&ev))><option>"All"</option>{tags.into_iter().map(|name| view! { <option value=name.clone()>{name.clone()}</option> }).collect::<Vec<_>>()}</select></label></div><div class="outlook-toggles"><label><input type="checkbox" prop:checked=move || only_doing.get() on:change=move |_| only_doing.update(|value| *value = !*value)/>" Doing tasks only"</label><label><input type="checkbox" prop:checked=move || include_hidden_lists.get() on:change=move |_| include_hidden_lists.update(|value| *value = !*value)/>" Include hidden lists"</label><label><input type="checkbox" prop:checked=move || include_hidden_tasks.get() on:change=move |_| include_hidden_tasks.update(|value| *value = !*value)/>" Include hidden tasks"</label><label><input type="checkbox" prop:checked=move || include_on_hold.get() on:change=move |_| include_on_hold.update(|value| *value = !*value)/>" Include on-hold tasks"</label></div></details>
          <details class="outlook-panel" open><summary>"Work schedule"</summary><div class="outlook-days">{["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].into_iter().enumerate().map(|(index, name)| view! { <label><span>{name}</span><input type="number" min="0" max="24" step="0.5" prop:value=move || schedule.get()[index].to_string() on:input=move |ev| { let value = event_target_value(&ev).parse::<f64>().unwrap_or(0.0).clamp(0.0, 24.0); schedule.update(|days| days[index] = value); }/><small>"hours"</small></label> }).collect::<Vec<_>>()}</div><label class="outlook-range">"Work-schedule confidence"<input type="range" min="0" max="100" prop:value=move || (schedule_confidence.get() * 100.0).round().to_string() on:input=move |ev| schedule_confidence.set(event_target_value(&ev).parse::<f64>().unwrap_or(50.0).clamp(0.0, 100.0) / 100.0)/><output>{move || format!("{:.0}%", schedule_confidence.get() * 100.0)}</output></label><div class="outlook-off"><input type="date" prop:value=move || day_off_input.get() on:input=move |ev| day_off_input.set(event_target_value(&ev))/><button class="btn" type="button" on:click=move |_| { let date = day_off_input.get(); if !date.is_empty() { days_off.update(|dates| if !dates.contains(&date) { dates.push(date); }); day_off_input.set(String::new()); } }>{"Add day off"}</button>{days_off.get().into_iter().map(|date| { let value = date.clone(); view! { <button class="chip" type="button" title="Remove day off" on:click=move |_| days_off.update(|dates| dates.retain(|item| item != &value))>{date}</button> }}).collect::<Vec<_>>()}</div></details>
          <details class="outlook-panel" open><summary>"Estimate assumptions"</summary><label class="outlook-range">"Duration confidence"<input type="range" min="0" max="100" prop:value=move || (duration_confidence.get() * 100.0).round().to_string() on:input=move |ev| duration_confidence.set(event_target_value(&ev).parse::<f64>().unwrap_or(66.0).clamp(0.0, 100.0) / 100.0)/><output>{move || format!("{:.0}%", duration_confidence.get() * 100.0)}</output></label><div class="outlook-toggles"><label><input type="checkbox" prop:checked=move || use_average.get() on:change=move |_| use_average.update(|value| *value = !*value)/>" Use one hour for tasks without a duration tag"</label><label><input type="checkbox" prop:checked=move || use_buffer.get() on:change=move |_| use_buffer.update(|value| *value = !*value)/>" Add buffer between tasks"</label>{move || if use_buffer.get() { view! { <label class="outlook-buffer">"Buffer (minutes)"<input type="number" min="0" step="0.5" prop:value=move || buffer_minutes.get().to_string() on:input=move |ev| buffer_minutes.set(event_target_value(&ev).parse().unwrap_or(0.0))/></label> }.into_any() } else { view! {}.into_any() }}</div><p class="muted">"Duration tags supply the minimum and maximum work estimate. Higher confidence uses the more optimistic end of that range, matching Unity's Project Outlook."</p></details></section></> }.into_any()
      }}
  </main> }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn forecast_skips_non_working_days_and_days_off() {
    let start = NaiveDate::from_ymd_opt(2026, 8, 28).unwrap(); // Friday
    let off = HashSet::from([NaiveDate::from_ymd_opt(2026, 8, 31).unwrap()]);
    assert_eq!(
      estimate_end_date(
        start,
        16.0,
        &[0.0, 8.0, 8.0, 8.0, 8.0, 8.0, 0.0],
        &off
      ),
      NaiveDate::from_ymd_opt(2026, 9, 1)
    );
  }
}