//! Scripts attached to tasks and run on this computer, once or on a schedule
//! (task 303).
//!
//! Security model:
//! - Jobs live only in a device-local file in the Taskitty data folder, never
//!   in the workspace database. A shared or online workspace therefore cannot
//!   plant a script that runs on another member's machine.
//! - Jobs are created, approved and started by hand only through desktop
//!   commands. The local API has no endpoint for them, so API, MCP and
//!   companion-token holders cannot add or start scripts.
//! - The script's SHA-256 is recorded on approval and checked before every
//!   run; a changed file is refused until the user saves (approves) it again.
//! - Programs start directly from an argument vector (no shell command line),
//!   with stdin closed, no console window, a bounded runtime and output in a
//!   local log. Result comments, when enabled, carry no script output.
//! - Scheduling runs in whichever Taskitty process (desktop or API) holds the
//!   scheduler lock, and every run holds a per-job lock, so a job never runs
//!   twice at once.

use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use chrono::{Datelike, Local, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{db::AppDb, mutate, workspace};

const MAX_JOBS: usize = 500;
const MAX_ARGS: usize = 32;
const MAX_ARG_CHARS: usize = 1000;
const OUTPUT_TAIL_BYTES: u64 = 4096;
/// Script types Taskitty knows how to start (see [`command_for`]).
pub const SCRIPT_EXTENSIONS: &[&str] = &["py", "js", "mjs", "cjs", "ps1", "bat", "cmd", "sh", "exe"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Only when started by hand.
    Manual,
    /// Once at a UTC instant (unix seconds).
    Once { at: i64 },
    /// Every `minutes`, counted from the previous run.
    Interval { minutes: u32 },
    /// At a local wall-clock time ("HH:MM") on the selected weekdays
    /// (0 = Monday … 6 = Sunday).
    Daily { time: String, weekdays: Vec<u8> },
}

impl Default for Schedule {
    fn default() -> Self { Schedule::Manual }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptJob {
    pub id: String,
    pub workspace: String,
    pub task_id: i64,
    pub name: String,
    pub script_path: String,
    pub args: Vec<String>,
    pub working_dir: String,
    pub schedule: Schedule,
    pub enabled: bool,
    pub timeout_minutes: u32,
    pub comment_on_finish: bool,
    /// SHA-256 of the script when the user last saved (approved) the job.
    pub approved_sha256: String,
    pub created_at: i64,
}

impl Default for ScriptJob {
    fn default() -> Self {
        Self {
            id: String::new(),
            workspace: String::new(),
            task_id: 0,
            name: String::new(),
            script_path: String::new(),
            args: Vec::new(),
            working_dir: String::new(),
            schedule: Schedule::Manual,
            enabled: true,
            timeout_minutes: 30,
            comment_on_finish: false,
            approved_sha256: String::new(),
            created_at: 0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct JobState {
    pub last_started_at: Option<i64>,
    pub last_finished_at: Option<i64>,
    pub last_exit_code: Option<i32>,
    pub last_error: Option<String>,
    pub output_tail: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    jobs: Vec<ScriptJob>,
    state: HashMap<String, JobState>,
}

/// A job with its run state, as shown in the card editor.
#[derive(Clone, Debug, Serialize)]
pub struct JobView {
    #[serde(flatten)]
    pub job: ScriptJob,
    pub state: JobState,
    pub running: bool,
    pub next_run_at: Option<i64>,
    pub log_path: String,
}

fn root() -> PathBuf { workspace::data_dir().join("task-scripts") }
fn store_path() -> PathBuf { root().join("jobs.json") }
fn log_path(id: &str) -> PathBuf { root().join("logs").join(format!("{id}.log")) }
fn run_lock_path(id: &str) -> PathBuf { root().join("locks").join(format!("{id}.lock")) }
fn now() -> i64 { Utc::now().timestamp() }

fn open_lock(path: &Path) -> Result<fs::File, String> {
    fs::create_dir_all(path.parent().ok_or("invalid lock path")?).map_err(|e| e.to_string())?;
    fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path).map_err(|e| e.to_string())
}

/// Read-modify-write of the job file under an exclusive cross-process lock.
fn with_store<R>(f: impl FnOnce(&mut Store) -> Result<R, String>) -> Result<R, String> {
    let lock = open_lock(&root().join("jobs.lock"))?;
    lock.lock().map_err(|e| format!("could not lock the script jobs: {e}"))?;
    let path = store_path();
    let raw = match fs::read(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.to_string()),
    };
    let mut store: Store = if raw.is_empty() { Store::default() } else {
        serde_json::from_slice(&raw).map_err(|e| format!("invalid script jobs file: {e}"))?
    };
    let result = f(&mut store)?;
    let updated = serde_json::to_vec_pretty(&store).map_err(|e| e.to_string())?;
    // The scheduler reads every 20 seconds; only real changes touch the disk.
    if updated == raw { return Ok(result); }
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, updated).map_err(|e| e.to_string())?;
    fs::rename(&temp, &path).map_err(|e| e.to_string())?;
    Ok(result)
}

fn is_running(id: &str) -> bool {
    match open_lock(&run_lock_path(id)) {
        Ok(file) => file.try_lock().is_err(),
        Err(_) => false,
    }
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| format!("could not read the script: {e}"))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(|e| format!("could not read the script: {e}"))?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn extension(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

/// The program and leading arguments that start `script`. Batch files and
/// executables are started directly: Rust quotes batch arguments for cmd.exe
/// itself and refuses ones it cannot pass safely.
fn command_for(script: &Path) -> Result<Command, String> {
    let ext = extension(script);
    let mut command = match ext.as_str() {
        "py" => { let mut c = Command::new(if cfg!(windows) { "python" } else { "python3" }); c.arg(script); c }
        "js" | "mjs" | "cjs" => { let mut c = Command::new("node"); c.arg(script); c }
        "ps1" => {
            let mut c = Command::new(if cfg!(windows) { "powershell.exe" } else { "pwsh" });
            c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(script);
            c
        }
        "sh" => { let mut c = Command::new("bash"); c.arg(script); c }
        "bat" | "cmd" | "exe" if cfg!(windows) => Command::new(script),
        _ => return Err(format!("Taskitty cannot run .{ext} files here; use one of: {}", SCRIPT_EXTENSIONS.join(", "))),
    };
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(command)
}

fn parse_time(text: &str) -> Option<NaiveTime> { NaiveTime::parse_from_str(text.trim(), "%H:%M").ok() }

/// When the job is next due, or `None` when it never runs on its own.
/// `anchor` is the last start (or creation); a missed run is due at once and
/// the following one is counted from that catch-up run, so runs never pile up.
pub fn next_run(schedule: &Schedule, anchor: i64, has_run: bool) -> Option<i64> {
    match schedule {
        Schedule::Manual => None,
        Schedule::Once { at } => (!has_run).then_some(*at),
        Schedule::Interval { minutes } => Some(anchor + i64::from(*minutes) * 60),
        Schedule::Daily { time, weekdays } => {
            let time = parse_time(time)?;
            let from = Local.timestamp_opt(anchor, 0).single()?;
            (0..=7).find_map(|offset| {
                let date = from.date_naive() + chrono::Days::new(offset);
                let at = Local.from_local_datetime(&date.and_time(time)).earliest()?;
                let weekday = at.weekday().num_days_from_monday() as u8;
                (at > from && weekdays.contains(&weekday)).then(|| at.timestamp())
            })
        }
    }
}

fn job_next_run(job: &ScriptJob, state: Option<&JobState>) -> Option<i64> {
    if !job.enabled { return None; }
    let last = state.and_then(|s| s.last_started_at);
    next_run(&job.schedule, last.unwrap_or(job.created_at), last.is_some())
}

fn view(job: &ScriptJob, state: Option<&JobState>) -> JobView {
    JobView {
        job: job.clone(),
        state: state.cloned().unwrap_or_default(),
        running: is_running(&job.id),
        next_run_at: job_next_run(job, state),
        log_path: log_path(&job.id).to_string_lossy().into_owned(),
    }
}

/// Jobs attached to one task of one workspace.
pub fn list(workspace_path: &str, task_id: i64) -> Result<Vec<JobView>, String> {
    with_store(|store| {
        Ok(store.jobs.iter()
            .filter(|job| job.task_id == task_id && workspace::same_path_str(&job.workspace, workspace_path))
            .map(|job| view(job, store.state.get(&job.id)))
            .collect())
    })
}

fn single_line(text: &str) -> bool { !text.chars().any(|c| c == '\0' || c == '\n' || c == '\r') }

fn validate_schedule(schedule: &mut Schedule) -> Result<(), String> {
    match schedule {
        Schedule::Manual => Ok(()),
        Schedule::Once { at } if *at > 0 => Ok(()),
        Schedule::Once { .. } => Err("Pick a date and time for the run.".into()),
        Schedule::Interval { minutes } if (1..=525_600).contains(minutes) => Ok(()),
        Schedule::Interval { .. } => Err("The interval must be between 1 minute and one year.".into()),
        Schedule::Daily { time, weekdays } => {
            let parsed = parse_time(time).ok_or("Enter the time as HH:MM.")?;
            *time = parsed.format("%H:%M").to_string();
            weekdays.retain(|day| *day < 7);
            weekdays.sort_unstable();
            weekdays.dedup();
            if weekdays.is_empty() { return Err("Pick at least one weekday.".into()); }
            Ok(())
        }
    }
}

/// Validates, approves (hashes) and stores a job. `workspace_path` comes from
/// the desktop's active workspace, never from the request.
pub fn save(workspace_path: &str, mut job: ScriptJob) -> Result<JobView, String> {
    if job.task_id <= 0 { return Err("The job needs a task.".into()); }
    let script = Path::new(job.script_path.trim()).canonicalize().map_err(|_| "The script file does not exist.".to_string())?;
    if !script.is_file() { return Err("The script path must be a file.".into()); }
    command_for(&script)?;
    if job.args.len() > MAX_ARGS { return Err(format!("Use at most {MAX_ARGS} arguments.")); }
    job.args.retain(|arg| !arg.is_empty());
    if job.args.iter().any(|arg| arg.chars().count() > MAX_ARG_CHARS || !single_line(arg)) {
        return Err("Each argument must be one line of at most 1000 characters.".into());
    }
    job.working_dir = if job.working_dir.trim().is_empty() {
        String::new()
    } else {
        let dir = Path::new(job.working_dir.trim()).canonicalize().map_err(|_| "The working folder does not exist.".to_string())?;
        if !dir.is_dir() { return Err("The working folder must be a folder.".into()); }
        dir.to_string_lossy().into_owned()
    };
    if !(1..=1440).contains(&job.timeout_minutes) { return Err("The time limit must be between 1 minute and 24 hours.".into()); }
    validate_schedule(&mut job.schedule)?;
    job.name = job.name.trim().chars().take(100).collect();
    if job.name.is_empty() || !single_line(&job.name) {
        job.name = script.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Script".into());
    }
    job.script_path = script.to_string_lossy().into_owned();
    job.approved_sha256 = file_sha256(&script)?;
    job.workspace = workspace_path.to_string();
    with_store(|store| {
        if job.id.is_empty() {
            if store.jobs.len() >= MAX_JOBS { return Err("Too many script jobs on this computer.".into()); }
            job.id = new_id();
            job.created_at = now();
            store.jobs.push(job.clone());
        } else {
            let existing = store.jobs.iter_mut()
                .find(|j| j.id == job.id && workspace::same_path_str(&j.workspace, workspace_path))
                .ok_or("This script job no longer exists.")?;
            job.created_at = existing.created_at;
            // Changing the schedule restarts its count from now, so editing a
            // job never fires it immediately because of an old anchor.
            if existing.schedule != job.schedule || (!existing.enabled && job.enabled) {
                job.created_at = now();
                if let Some(state) = store.state.get_mut(&job.id) { state.last_started_at = None; }
            }
            *existing = job.clone();
        }
        Ok(view(&job, store.state.get(&job.id)))
    })
}

pub fn delete(workspace_path: &str, id: &str) -> Result<(), String> {
    with_store(|store| {
        let before = store.jobs.len();
        store.jobs.retain(|job| !(job.id == id && workspace::same_path_str(&job.workspace, workspace_path)));
        if store.jobs.len() == before { return Err("This script job no longer exists.".into()); }
        store.state.remove(id);
        Ok(())
    })?;
    let _ = fs::remove_file(log_path(id));
    let _ = fs::remove_file(run_lock_path(id));
    Ok(())
}

fn new_id() -> String {
    let seed = format!("{}-{}-{:?}", std::process::id(), Utc::now().timestamp_nanos_opt().unwrap_or_default(), std::thread::current().id());
    format!("{:x}", Sha256::digest(seed.as_bytes()))[..16].to_string()
}

/// Starts one job now (by hand, or because it is due). The run happens on a
/// background thread; this returns once it has started.
pub fn start(workspace_path: Option<&str>, id: &str) -> Result<JobView, String> {
    let lock = open_lock(&run_lock_path(id))?;
    lock.try_lock().map_err(|_| "This script is already running.".to_string())?;
    let (job, started) = with_store(|store| {
        let job = store.jobs.iter()
            .find(|j| j.id == id && workspace_path.is_none_or(|w| workspace::same_path_str(&j.workspace, w)))
            .cloned()
            .ok_or("This script job no longer exists.")?;
        let state = store.state.entry(job.id.clone()).or_default();
        // Record the attempt first so a failing job cannot be retried in a loop.
        state.last_started_at = Some(now());
        state.last_finished_at = None;
        state.last_exit_code = None;
        state.last_error = None;
        let started = view(&job, Some(state));
        Ok((job, started))
    })?;
    let script = PathBuf::from(&job.script_path);
    let checked = file_sha256(&script).and_then(|hash| {
        if hash == job.approved_sha256 { Ok(()) } else { Err("The script changed since it was approved; open the task and save the script again to approve it.".to_string()) }
    });
    if let Err(error) = checked {
        finish(&job, None, Some(error.clone()), String::new());
        return Err(error);
    }
    std::thread::spawn(move || run(job, script, lock));
    Ok(JobView { running: true, ..started })
}

fn run(job: ScriptJob, script: PathBuf, _lock: fs::File) {
    let started = Instant::now();
    let log = log_path(&job.id);
    let result = (|| -> Result<i32, String> {
        fs::create_dir_all(log.parent().ok_or("invalid log path")?).map_err(|e| e.to_string())?;
        let out = fs::File::create(&log).map_err(|e| format!("could not open the script log: {e}"))?;
        let mut command = command_for(&script)?;
        let dir = if job.working_dir.is_empty() { script.parent().map(Path::to_path_buf).unwrap_or_default() } else { PathBuf::from(&job.working_dir) };
        command.current_dir(dir).args(&job.args)
            .env("TASKITTY_TASK_ID", job.task_id.to_string())
            .env("TASKITTY_WORKSPACE", &job.workspace)
            .env("TASKITTY_SCRIPT_JOB", &job.id)
            .stdout(out.try_clone().map_err(|e| e.to_string())?)
            .stderr(out);
        let mut child = command.spawn().map_err(|e| format!("could not start the script: {e}"))?;
        let deadline = started + Duration::from_secs(u64::from(job.timeout_minutes) * 60);
        loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => return Ok(status.code().unwrap_or(-1)),
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("The script ran longer than {} minutes and was stopped.", job.timeout_minutes));
                }
                None => std::thread::sleep(Duration::from_millis(500)),
            }
        }
    })();
    let tail = output_tail(&log);
    let (code, error) = match result {
        Ok(code) => (Some(code), (code != 0).then(|| format!("The script exited with code {code}."))),
        Err(error) => (None, Some(error)),
    };
    finish(&job, code, error.clone(), tail);
    if job.comment_on_finish {
        let seconds = started.elapsed().as_secs();
        let message = match (code, &error) {
            (Some(0), _) => format!("Script \"{}\" finished successfully in {seconds} s.", job.name),
            (_, Some(error)) => format!("Script \"{}\" failed after {seconds} s: {error}", job.name),
            _ => format!("Script \"{}\" finished in {seconds} s.", job.name),
        };
        if let Ok(db) = AppDb::open(Path::new(&job.workspace)) {
            let _ = db.with_conn(|conn| mutate::add_comment(conn, job.task_id, &message));
        }
    }
}

fn finish(job: &ScriptJob, code: Option<i32>, error: Option<String>, tail: String) {
    let _ = with_store(|store| {
        let state = store.state.entry(job.id.clone()).or_default();
        state.last_finished_at = Some(now());
        state.last_exit_code = code;
        state.last_error = error;
        state.output_tail = tail;
        Ok(())
    });
}

fn output_tail(path: &Path) -> String {
    let Ok(mut file) = fs::File::open(path) else { return String::new() };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = file.seek(SeekFrom::Start(len.saturating_sub(OUTPUT_TAIL_BYTES)));
    let mut bytes = Vec::new();
    let _ = file.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn due_jobs(at: i64) -> Vec<String> {
    with_store(|store| {
        Ok(store.jobs.iter()
            .filter(|job| job_next_run(job, store.state.get(&job.id)).is_some_and(|due| due <= at))
            .filter(|job| !is_running(&job.id))
            .map(|job| job.id.clone())
            .collect())
    })
    .unwrap_or_default()
}

/// Runs due jobs every 20 seconds. Only the process holding the scheduler lock
/// schedules; the other one keeps retrying, so desktop and API never both fire.
pub async fn scheduler() {
    let lock = loop {
        if let Ok(file) = open_lock(&root().join("scheduler.lock")) {
            if file.try_lock().is_ok() { break file; }
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    };
    let _lock = lock;
    let mut timer = tokio::time::interval(Duration::from_secs(20));
    loop {
        timer.tick().await;
        let at = now();
        for id in tokio::task::spawn_blocking(move || due_jobs(at)).await.unwrap_or_default() {
            if let Err(error) = start(None, &id) {
                eprintln!("taskitty: scheduled script {id} did not start: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        Local.with_ymd_and_hms(y, m, d, h, min, 0).earliest().unwrap().timestamp()
    }

    #[test]
    fn once_runs_a_single_time() {
        let s = Schedule::Once { at: 1_000 };
        assert_eq!(next_run(&s, 0, false), Some(1_000));
        assert_eq!(next_run(&s, 1_000, true), None);
        assert_eq!(next_run(&Schedule::Manual, 0, false), None);
    }

    #[test]
    fn interval_counts_from_the_last_run() {
        let s = Schedule::Interval { minutes: 15 };
        assert_eq!(next_run(&s, 600, true), Some(600 + 900));
    }

    #[test]
    fn daily_picks_the_next_allowed_weekday() {
        // 2026-10-26 is a Monday.
        let s = Schedule::Daily { time: "09:30".into(), weekdays: vec![0, 2] };
        assert_eq!(next_run(&s, local(2026, 10, 26, 8, 0), true), Some(local(2026, 10, 26, 9, 30)));
        assert_eq!(next_run(&s, local(2026, 10, 26, 9, 30), true), Some(local(2026, 10, 28, 9, 30)));
        assert_eq!(next_run(&s, local(2026, 10, 29, 12, 0), true), Some(local(2026, 11, 2, 9, 30)));
    }

    #[test]
    fn schedule_validation_normalises_and_rejects() {
        let mut daily = Schedule::Daily { time: "7:05".into(), weekdays: vec![4, 4, 9, 1] };
        validate_schedule(&mut daily).unwrap();
        assert_eq!(daily, Schedule::Daily { time: "07:05".into(), weekdays: vec![1, 4] });
        assert!(validate_schedule(&mut Schedule::Daily { time: "25:00".into(), weekdays: vec![0] }).is_err());
        assert!(validate_schedule(&mut Schedule::Daily { time: "10:00".into(), weekdays: vec![] }).is_err());
        assert!(validate_schedule(&mut Schedule::Interval { minutes: 0 }).is_err());
        assert!(validate_schedule(&mut Schedule::Once { at: 0 }).is_err());
    }

    #[test]
    fn only_known_script_types_get_a_command() {
        assert!(command_for(Path::new("job.py")).is_ok());
        assert!(command_for(Path::new("job.mjs")).is_ok());
        assert!(command_for(Path::new("job.ps1")).is_ok());
        assert!(command_for(Path::new("job.docx")).is_err());
        assert!(command_for(Path::new("job")).is_err());
    }

    /// Real run through the job file, run lock and log. Ignored by default
    /// because it uses the Taskitty data folder: run it with
    /// `TASKITTY_DATA_DIR=<temp> cargo test --lib task_scripts -- --ignored`.
    #[test]
    #[ignore]
    fn end_to_end_run_records_output_and_rejects_changed_scripts() {
        assert!(std::env::var("TASKITTY_DATA_DIR").is_ok_and(|d| !d.is_empty()), "set TASKITTY_DATA_DIR to a temp folder");
        let dir = workspace::data_dir().join("e2e-scripts");
        fs::create_dir_all(&dir).unwrap();
        let (script, body) = if cfg!(windows) { (dir.join("hello.cmd"), "@echo off\r\necho hello from %TASKITTY_TASK_ID% %1\r\n") } else { (dir.join("hello.sh"), "echo hello from $TASKITTY_TASK_ID $1\n") };
        fs::write(&script, body).unwrap();
        let saved = save("ws.sqlite", ScriptJob {
            task_id: 42,
            script_path: script.to_string_lossy().into_owned(),
            args: vec!["world".into()],
            schedule: Schedule::Once { at: 1 },
            ..Default::default()
        }).unwrap();
        assert_eq!(saved.next_run_at, Some(1));
        assert_eq!(due_jobs(now()), vec![saved.job.id.clone()]);
        start(Some("ws.sqlite"), &saved.job.id).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let finished = loop {
            let view = list("ws.sqlite", 42).unwrap().remove(0);
            if !view.running && view.state.last_finished_at.is_some() { break view; }
            assert!(Instant::now() < deadline, "script did not finish");
            std::thread::sleep(Duration::from_millis(200));
        };
        assert_eq!(finished.state.last_exit_code, Some(0), "{:?}", finished.state.last_error);
        assert!(finished.state.output_tail.contains("hello from 42 world"), "{}", finished.state.output_tail);
        assert_eq!(finished.next_run_at, None, "a once job does not repeat");
        assert!(due_jobs(now()).is_empty());
        fs::write(&script, format!("{body}echo tampered\n")).unwrap();
        assert!(start(Some("ws.sqlite"), &saved.job.id).unwrap_err().contains("changed"));
        assert!(start(Some("other.sqlite"), &saved.job.id).is_err(), "jobs are bound to their workspace");
        delete("ws.sqlite", &saved.job.id).unwrap();
        assert!(list("ws.sqlite", 42).unwrap().is_empty());
    }

    #[test]
    fn schedule_round_trips_through_json() {
        let s = Schedule::Daily { time: "08:00".into(), weekdays: vec![0, 1, 2, 3, 4] };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"kind":"daily","time":"08:00","weekdays":[0,1,2,3,4]}"#);
        assert_eq!(serde_json::from_str::<Schedule>(&json).unwrap(), s);
    }
}
