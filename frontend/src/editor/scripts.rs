//! Task scripts (task 303): run a local script for this task by hand, once at
//! a time, every N minutes, or daily on chosen weekdays. Desktop only; the jobs
//! stay on this computer and saving approves the script's current contents.

use super::*;
use crate::ipc::{ScriptJob, ScriptJobView, ScriptSchedule};
use lucide_leptos::{CircleCheck, CircleX, FileCode, LoaderCircle, Pencil, Play, SquareTerminal, Timer};

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// Edit state of the add/edit form; every field is its own signal so the form
/// survives re-renders of the card.
#[derive(Clone, Copy)]
struct ScriptForm {
    id: RwSignal<String>,
    name: RwSignal<String>,
    path: RwSignal<String>,
    args: RwSignal<String>,
    dir: RwSignal<String>,
    kind: RwSignal<String>,
    once_at: RwSignal<String>,
    every: RwSignal<String>,
    unit: RwSignal<String>,
    time: RwSignal<String>,
    weekdays: RwSignal<Vec<u8>>,
    timeout: RwSignal<String>,
    enabled: RwSignal<bool>,
    comment: RwSignal<bool>,
}

impl ScriptForm {
    fn new(job: Option<&ScriptJob>) -> Self {
        let (kind, once_at, every, unit, time, weekdays) = match job.map(|j| &j.schedule) {
            Some(ScriptSchedule::Once { at }) => ("once", secs_to_local_input(*at), "60".to_string(), "minutes", "09:00".to_string(), vec![0, 1, 2, 3, 4]),
            Some(ScriptSchedule::Interval { minutes }) => {
                let (n, unit) = if minutes % 1440 == 0 { (minutes / 1440, "days") } else if minutes % 60 == 0 { (minutes / 60, "hours") } else { (*minutes, "minutes") };
                ("interval", String::new(), n.to_string(), unit, "09:00".to_string(), vec![0, 1, 2, 3, 4])
            }
            Some(ScriptSchedule::Daily { time, weekdays }) => ("daily", String::new(), "60".to_string(), "minutes", time.clone(), weekdays.clone()),
            _ => ("manual", String::new(), "60".to_string(), "minutes", "09:00".to_string(), vec![0, 1, 2, 3, 4]),
        };
        Self {
            id: RwSignal::new(job.map(|j| j.id.clone()).unwrap_or_default()),
            name: RwSignal::new(job.map(|j| j.name.clone()).unwrap_or_default()),
            path: RwSignal::new(job.map(|j| j.script_path.clone()).unwrap_or_default()),
            args: RwSignal::new(job.map(|j| j.args.join("\n")).unwrap_or_default()),
            dir: RwSignal::new(job.map(|j| j.working_dir.clone()).unwrap_or_default()),
            kind: RwSignal::new(kind.to_string()),
            once_at: RwSignal::new(once_at),
            every: RwSignal::new(every),
            unit: RwSignal::new(unit.to_string()),
            time: RwSignal::new(time),
            weekdays: RwSignal::new(weekdays),
            timeout: RwSignal::new(job.map(|j| j.timeout_minutes).unwrap_or(30).to_string()),
            enabled: RwSignal::new(job.map(|j| j.enabled).unwrap_or(true)),
            comment: RwSignal::new(job.map(|j| j.comment_on_finish).unwrap_or(false)),
        }
    }

    fn to_job(self, task_id: i64) -> Result<ScriptJob, String> {
        let schedule = match self.kind.get_untracked().as_str() {
            "once" => ScriptSchedule::Once { at: local_input_to_secs(&self.once_at.get_untracked()).ok_or("Pick a date and time for the run.")? },
            "interval" => {
                let n: u32 = self.every.get_untracked().trim().parse().map_err(|_| "Enter how often the script runs.")?;
                let factor = match self.unit.get_untracked().as_str() { "days" => 1440, "hours" => 60, _ => 1 };
                ScriptSchedule::Interval { minutes: n.saturating_mul(factor) }
            }
            "daily" => ScriptSchedule::Daily { time: self.time.get_untracked(), weekdays: self.weekdays.get_untracked() },
            _ => ScriptSchedule::Manual,
        };
        Ok(ScriptJob {
            id: self.id.get_untracked(),
            task_id,
            name: self.name.get_untracked().trim().to_string(),
            script_path: self.path.get_untracked().trim().trim_matches('"').to_string(),
            args: self.args.get_untracked().lines().map(str::trim).filter(|a| !a.is_empty()).map(str::to_string).collect(),
            working_dir: self.dir.get_untracked().trim().trim_matches('"').to_string(),
            schedule,
            enabled: self.enabled.get_untracked(),
            timeout_minutes: self.timeout.get_untracked().trim().parse().map_err(|_| "Enter a time limit in minutes.")?,
            comment_on_finish: self.comment.get_untracked(),
        })
    }
}

fn secs_to_local_input(secs: i64) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(secs as f64 * 1000.0));
    format!("{:04}-{:02}-{:02}T{:02}:{:02}", d.get_full_year(), d.get_month() + 1, d.get_date(), d.get_hours(), d.get_minutes())
}

/// `datetime-local` text is local time; `Date` parses that form as local too.
fn local_input_to_secs(text: &str) -> Option<i64> {
    if text.trim().is_empty() { return None; }
    let ms = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(text.trim())).get_time();
    (!ms.is_nan()).then(|| (ms / 1000.0) as i64)
}

fn when_label(secs: i64) -> String {
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(secs as f64 * 1000.0));
    String::from(d.to_locale_string("default", &wasm_bindgen::JsValue::UNDEFINED))
}

fn schedule_label(schedule: &ScriptSchedule) -> String {
    match schedule {
        ScriptSchedule::Manual => "Manual only".into(),
        ScriptSchedule::Once { at } => format!("Once · {}", when_label(*at)),
        ScriptSchedule::Interval { minutes } if minutes % 1440 == 0 => format!("Every {} day(s)", minutes / 1440),
        ScriptSchedule::Interval { minutes } if minutes % 60 == 0 => format!("Every {} hour(s)", minutes / 60),
        ScriptSchedule::Interval { minutes } => format!("Every {minutes} min"),
        ScriptSchedule::Daily { time, weekdays } => {
            let days = match weekdays.as_slice() {
                [0, 1, 2, 3, 4, 5, 6] => "Daily".to_string(),
                [0, 1, 2, 3, 4] => "Weekdays".to_string(),
                days => days.iter().filter_map(|d| WEEKDAYS.get(*d as usize)).copied().collect::<Vec<_>>().join(", "),
            };
            format!("{days} at {time}")
        }
    }
}

async fn reload(m: AppModel, task_id: i64, jobs: RwSignal<Vec<ScriptJobView>>) -> bool {
    match crate::ipc::task_scripts_list(task_id).await {
        Ok(list) => {
            let running = list.iter().any(|j| j.running);
            jobs.try_set(list).is_none() && running
        }
        Err(e) => { set_status(m, e); false }
    }
}

/// Refreshes while a run is in progress so the result appears without reopening.
fn watch_runs(m: AppModel, task_id: i64, jobs: RwSignal<Vec<ScriptJobView>>) {
    leptos::task::spawn_local(async move {
        for _ in 0..1800 {
            crate::board::download_delay(2000).await;
            if !reload(m, task_id, jobs).await { break; }
        }
    });
}

pub(super) fn scripts_card(m: AppModel, task_id: i64) -> AnyView {
    let jobs: RwSignal<Vec<ScriptJobView>> = RwSignal::new(Vec::new());
    let form: RwSignal<Option<ScriptForm>> = RwSignal::new(None);
    let expanded: RwSignal<Option<String>> = RwSignal::new(None);
    leptos::task::spawn_local(async move {
        if reload(m, task_id, jobs).await { watch_runs(m, task_id, jobs); }
    });

    let save = move |f: ScriptForm| {
        let job = match f.to_job(task_id) { Ok(job) => job, Err(e) => { set_status(m, e); return; } };
        leptos::task::spawn_local(async move {
            match crate::ipc::task_script_save(&job).await {
                Ok(saved) => {
                    form.set(None);
                    set_status(m, format!("Script \"{}\" saved and approved", saved.job.name));
                    reload(m, task_id, jobs).await;
                }
                Err(e) => set_status(m, e),
            }
        });
    };
    let run = move |id: String| {
        leptos::task::spawn_local(async move {
            match crate::ipc::task_script_run(id).await {
                Ok(_) => { reload(m, task_id, jobs).await; watch_runs(m, task_id, jobs); }
                Err(e) => { set_status(m, e); reload(m, task_id, jobs).await; }
            }
        });
    };
    let remove = move |id: String, name: String| {
        if !confirm(&format!("Remove the script \"{name}\" from this task? The script file itself is not deleted.")) { return; }
        leptos::task::spawn_local(async move {
            match crate::ipc::task_script_delete(id).await {
                Ok(()) => { reload(m, task_id, jobs).await; }
                Err(e) => set_status(m, e),
            }
        });
    };

    view! {
        <section class="ed-card scr-card">
            <header class="ed-card-head">
                <span class="ed-ico ico-violet" aria-hidden="true"><SquareTerminal size=16 /></span>
                <div><h4>"Scripts"</h4><p>"Run a script for this task, once or on a schedule."</p></div>
                <span class="meta-spacer"></span>
                <button type="button" class="scr-btn scr-btn-accent" on:click=move |_| form.set(Some(ScriptForm::new(None)))><Plus size=14 />"Add"</button>
            </header>
            {move || {
                let list = jobs.get();
                if list.is_empty() && form.get().is_none() {
                    return view! { <p class="muted small">"No scripts. Python, Node, PowerShell, batch, shell and .exe files are supported."</p> }.into_any();
                }
                list.into_iter().map(|j| {
                    let id = j.job.id.clone();
                    let (id_run, id_del, id_toggle, id_open) = (id.clone(), id.clone(), id.clone(), id);
                    let name = j.job.name.clone();
                    let name_del = name.clone();
                    let job_for_edit = j.job.clone();
                    let status = if j.running {
                        view! { <span class="scr-badge scr-running"><LoaderCircle size=12 />"Running"</span> }.into_any()
                    } else if let Some(error) = j.state.last_error.clone() {
                        view! { <span class="scr-badge scr-fail" title=error><CircleX size=12 />"Failed"</span> }.into_any()
                    } else if j.state.last_exit_code == Some(0) {
                        view! { <span class="scr-badge scr-ok"><CircleCheck size=12 />"OK"</span> }.into_any()
                    } else {
                        view! { <span class="scr-badge">"Not run yet"</span> }.into_any()
                    };
                    let next = match (j.job.enabled, j.next_run_at) {
                        (false, _) => "Paused".to_string(),
                        (true, Some(at)) => format!("Next: {}", when_label(at)),
                        (true, None) => String::new(),
                    };
                    let last = j.state.last_started_at.map(|at| format!("Last: {}", when_label(at))).unwrap_or_default();
                    let error = j.state.last_error.clone().unwrap_or_default();
                    let tail = j.state.output_tail.clone();
                    let log_path = j.log_path.clone();
                    let running = j.running;
                    view! {
                        <div class="scr-job" class:scr-paused=!j.job.enabled>
                            <div class="scr-job-head">
                                <span class="ed-ico-sm ico-violet" aria-hidden="true"><FileCode size=14 /></span>
                                <button type="button" class="scr-job-title" title=j.job.script_path.clone() on:click=move |_| expanded.update(|e| *e = if e.as_deref() == Some(id_toggle.as_str()) { None } else { Some(id_toggle.clone()) })>
                                    <strong>{name.clone()}</strong>
                                    <span class="muted small"><Timer size=11 />{schedule_label(&j.job.schedule)}</span>
                                </button>
                                {status}
                                <button type="button" class="scr-icon-btn" title="Run now" disabled=running on:click=move |_| run(id_run.clone())><Play size=14 /></button>
                                <button type="button" class="scr-icon-btn" title="Edit" on:click=move |_| form.set(Some(ScriptForm::new(Some(&job_for_edit))))><Pencil size=14 /></button>
                                <button type="button" class="scr-icon-btn scr-danger" title="Remove" on:click=move |_| remove(id_del.clone(), name_del.clone())><Trash2 size=14 /></button>
                            </div>
                            <div class="scr-job-meta muted small">
                                <span>{next}</span><span>{last}</span>
                            </div>
                            {move || if expanded.get().as_deref() == Some(id_open.as_str()) {
                                let tail = tail.clone();
                                view! {
                                    <div class="scr-output">
                                        {if error.is_empty() { view! {}.into_any() } else { view! { <p class="scr-error">{error.clone()}</p> }.into_any() }}
                                        <pre>{if tail.is_empty() { "No output yet.".to_string() } else { tail }}</pre>
                                        <span class="muted small">{format!("Full log: {log_path}")}</span>
                                    </div>
                                }.into_any()
                            } else { view! {}.into_any() }}
                        </div>
                    }.into_any()
                }).collect::<Vec<_>>().into_any()
            }}
            {move || form.get().map(|f| view! {
                <div class="scr-form">
                    <label class="scr-field"><span>"Script file"</span>
                        <input type="text" placeholder="C:\\scripts\\report.py" prop:value=move || f.path.get() on:input=move |ev| f.path.set(crate::app::event_target_value(&ev)) />
                    </label>
                    <label class="scr-field"><span>"Name"<em>" (optional)"</em></span>
                        <input type="text" placeholder="Defaults to the file name" prop:value=move || f.name.get() on:input=move |ev| f.name.set(crate::app::event_target_value(&ev)) />
                    </label>
                    <label class="scr-field"><span>"Arguments"<em>" (one per line)"</em></span>
                        <textarea rows="2" prop:value=move || f.args.get() on:input=move |ev| f.args.set(crate::app::event_target_value(&ev))></textarea>
                    </label>
                    <label class="scr-field"><span>"Working folder"<em>" (optional)"</em></span>
                        <input type="text" placeholder="Defaults to the script's folder" prop:value=move || f.dir.get() on:input=move |ev| f.dir.set(crate::app::event_target_value(&ev)) />
                    </label>
                    <div class="scr-field"><span>"When"</span>
                        <div class="scr-segmented" role="radiogroup" aria-label="Schedule">
                            {[("manual", "Manual"), ("once", "Once"), ("interval", "Repeat"), ("daily", "Daily")].into_iter().map(|(value, label)| view! {
                                <button type="button" role="radio" class:active=move || f.kind.get() == value aria-checked=move || (f.kind.get() == value).to_string() on:click=move |_| f.kind.set(value.to_string())>{label}</button>
                            }).collect::<Vec<_>>()}
                        </div>
                    </div>
                    {move || match f.kind.get().as_str() {
                        "once" => view! {
                            <label class="scr-field"><span>"Run at"</span>
                                <input type="datetime-local" prop:value=move || f.once_at.get() on:input=move |ev| f.once_at.set(crate::app::event_target_value(&ev)) />
                            </label>
                        }.into_any(),
                        "interval" => view! {
                            <div class="scr-field"><span>"Every"</span>
                                <div class="scr-inline">
                                    <input type="number" min="1" class="scr-num" prop:value=move || f.every.get() on:input=move |ev| f.every.set(crate::app::event_target_value(&ev)) />
                                    <select prop:value=move || f.unit.get() on:change=move |ev| f.unit.set(crate::app::event_target_value(&ev))>
                                        <option value="minutes">"minutes"</option>
                                        <option value="hours">"hours"</option>
                                        <option value="days">"days"</option>
                                    </select>
                                </div>
                            </div>
                        }.into_any(),
                        "daily" => view! {
                            <div class="scr-field"><span>"At"</span>
                                <div class="scr-inline">
                                    <input type="time" prop:value=move || f.time.get() on:input=move |ev| f.time.set(crate::app::event_target_value(&ev)) />
                                    <div class="scr-days">
                                        {WEEKDAYS.iter().enumerate().map(|(i, label)| {
                                            let day = i as u8;
                                            view! {
                                                <button type="button" class:active=move || f.weekdays.get().contains(&day) aria-pressed=move || f.weekdays.get().contains(&day).to_string()
                                                    on:click=move |_| f.weekdays.update(|days| if let Some(pos) = days.iter().position(|d| *d == day) { days.remove(pos); } else { days.push(day); days.sort_unstable(); })>{*label}</button>
                                            }
                                        }).collect::<Vec<_>>()}
                                    </div>
                                </div>
                            </div>
                        }.into_any(),
                        _ => view! { <p class="muted small">"Runs only when you press Run now."</p> }.into_any(),
                    }}
                    <div class="scr-inline scr-options">
                        <label class="scr-field scr-field-compact"><span>"Time limit (min)"</span>
                            <input type="number" min="1" max="1440" class="scr-num" prop:value=move || f.timeout.get() on:input=move |ev| f.timeout.set(crate::app::event_target_value(&ev)) />
                        </label>
                        <label class="scr-check"><input type="checkbox" prop:checked=move || f.enabled.get() on:change=move |ev| f.enabled.set(event_target_checked(&ev)) /><span>"Schedule active"</span></label>
                        <label class="scr-check"><input type="checkbox" prop:checked=move || f.comment.get() on:change=move |ev| f.comment.set(event_target_checked(&ev)) /><span>"Comment the result on this task"</span></label>
                    </div>
                    <p class="scr-note muted small">"Runs on this computer only, never on the server or other members' devices. Saving approves the file as it is now; if it changes, save again before it can run."</p>
                    <div class="scr-actions">
                        <button type="button" class="scr-btn" on:click=move |_| form.set(None)><X size=14 />"Cancel"</button>
                        <button type="button" class="scr-btn scr-btn-accent" on:click=move |_| save(f)><Check size=14 />"Save & approve"</button>
                    </div>
                </div>
            })}
        </section>
    }.into_any()
}
