//! Single Cline worker owned by the persistent local API process.
//! Settings contain no credentials: Cline uses its own provider credential store.
use std::{fs, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Mutex, OnceLock}, time::{SystemTime, UNIX_EPOCH}};
use serde::{Deserialize, Serialize};
use taskitty_model::Task;
use crate::{api, db::AppDb, mutate, query, workspace};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerConfig {
    pub project_dir: String,
    pub workspace: String,
    pub provider: String,
    pub model: String,
    pub schedule_enabled: bool,
    pub interval_minutes: u64,
    pub auto_approve: bool,
    pub last_scheduled_at: u64,
}
impl Default for WorkerConfig {
    fn default() -> Self { Self { project_dir: String::new(), workspace: String::new(), provider: "openai-compatible".into(), model: "qwen3.8-flash-next-coder-iq1_m".into(), schedule_enabled: false, interval_minutes: 60, auto_approve: false, last_scheduled_at: 0 } }
}

#[derive(Clone, Default, Serialize)]
pub struct WorkerStatus {
    pub running: bool,
    pub active_task_id: Option<i64>,
    pub last_started_at: Option<u64>,
    pub last_finished_at: Option<u64>,
    pub last_exit_code: Option<i32>,
    pub last_error: Option<String>,
}
static STATUS: OnceLock<Mutex<WorkerStatus>> = OnceLock::new();
static CONFIG_LOCK: Mutex<()> = Mutex::new(());
fn status_lock() -> &'static Mutex<WorkerStatus> { STATUS.get_or_init(|| Mutex::new(WorkerStatus::default())) }
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() }
fn config_path() -> PathBuf { workspace::data_dir().join("automation-worker.json") }
pub fn config() -> Result<WorkerConfig, String> {
    match fs::read_to_string(config_path()) {
        Ok(raw) => serde_json::from_str(&raw).map_err(|e| format!("invalid automation settings: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(WorkerConfig::default()),
        Err(e) => Err(e.to_string()),
    }
}
pub fn status() -> WorkerStatus { status_lock().lock().unwrap_or_else(|e| e.into_inner()).clone() }

fn validate(cfg: &WorkerConfig) -> Result<PathBuf, String> {
    if cfg.interval_minutes < 5 || cfg.interval_minutes > 525_600 { return Err("Interval must be between 5 minutes and one year.".into()); }
    if cfg.schedule_enabled && !cfg.auto_approve { return Err("Enable auto approval for unattended scheduled runs.".into()); }
    if cfg.provider.trim().is_empty() || cfg.model.trim().is_empty() || cfg.provider.len() > 100 || cfg.model.len() > 200 { return Err("Enter a Cline provider and model.".into()); }
    if cfg.provider.chars().any(char::is_control) || cfg.model.chars().any(char::is_control) { return Err("Provider and model must be one line.".into()); }
    let registry = workspace::Registry::load(&workspace::registry_file());
    let project_dir = if cfg.project_dir.trim().is_empty() { registry.project_dirs.iter().find(|(p, _)| workspace::same_path_str(p, &cfg.workspace)).map(|(_, dir)| dir.as_str()).unwrap_or("") } else { &cfg.project_dir };
    let project = Path::new(project_dir).canonicalize().map_err(|e| format!("Project directory is not accessible: {e}"))?;
    if !project.is_dir() { return Err("Project path must be a directory.".into()); }
    let project_config = fs::read_to_string(project.join("taskitty.json")).map_err(|_| "Project directory must contain taskitty.json so Cline targets the selected workspace.".to_string())?;
    let value: serde_json::Value = serde_json::from_str(&project_config).map_err(|e| format!("Invalid taskitty.json: {e}"))?;
    let project_workspace = value.get("databasePath").and_then(|v| v.as_str()).ok_or("taskitty.json has no databasePath")?;
    if !registry.workspaces.iter().any(|p| workspace::same_path_str(p, &cfg.workspace)) { return Err("Workspace is not registered in Taskitty.".into()); }
    if !workspace::same_path_str(project_workspace, &cfg.workspace) { return Err("Workspace differs from this project's taskitty.json.".into()); }
    Ok(project)
}
pub fn save(mut cfg: WorkerConfig) -> Result<WorkerConfig, String> {
    let _guard = CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let project = validate(&cfg)?;
    cfg.project_dir = project.to_string_lossy().into_owned();
    cfg.provider = cfg.provider.trim().to_string(); cfg.model = cfg.model.trim().to_string();
    let previous = config()?;
    cfg.last_scheduled_at = if cfg.schedule_enabled && !previous.schedule_enabled { now() } else { previous.last_scheduled_at };
    let path = config_path();
    fs::create_dir_all(path.parent().ok_or("Invalid settings path")?).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, serde_json::to_vec_pretty(&cfg).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(&temp, &path).map_err(|e| e.to_string())?;
    let _registry_guard = api::REGISTRY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let registry_path = workspace::registry_file();
    let mut registry = workspace::Registry::load(&registry_path);
    registry.project_dirs.retain(|p, _| !workspace::same_path_str(p, &cfg.workspace));
    registry.project_dirs.insert(cfg.workspace.clone(), cfg.project_dir.clone());
    registry.save(&registry_path)?;
    Ok(cfg)
}

fn task(cfg: &WorkerConfig, requested: Option<i64>) -> Result<Task, String> {
    let db = AppDb::open(Path::new(&cfg.workspace)).map_err(|e| e.to_string())?;
    db.with_conn(|conn| {
        let boards = query::list_boards(conn)?;
        let mut candidates = Vec::new();
        for board in boards { for list in query::load_board(conn, board.id)?.lists { if list.hidden { continue; } for task in list.tasks {
            if !task.done && !task.released && !task.on_hold && !task.hidden {
                let priority = if task.doing { 0 } else if list.name.to_ascii_lowercase().contains("high prio") { 1 } else { 2 };
                candidates.push((priority, task));
            }
        } } }
        if let Some(id) = requested { candidates.into_iter().find(|(_, t)| t.id == id).map(|(_, t)| t).ok_or(rusqlite::Error::QueryReturnedNoRows) }
        else { candidates.into_iter().filter(|(p, _)| *p < 2).min_by_key(|(p, t)| (*p, t.id)).map(|(_, t)| t).ok_or(rusqlite::Error::QueryReturnedNoRows) }
    }).map_err(|_| if requested.is_some() { "Task is missing or completed, hidden, or on hold in the configured workspace.".into() } else { "No eligible Doing or High Priority task in the configured workspace.".into() })
}

pub fn start(requested: Option<i64>, prompt_override: Option<String>) -> Result<WorkerStatus, String> {
    let cfg = config()?;
    let project = validate(&cfg)?;
    let prompt_override = prompt_override
        .map(|prompt| prompt.trim().to_string())
        .filter(|prompt| !prompt.is_empty());
    if prompt_override.as_ref().is_some_and(|prompt| prompt.len() > 20_000) {
        return Err("The custom Cline prompt is longer than 20,000 characters.".into());
    }
    let mut state = status_lock().lock().unwrap_or_else(|e| e.into_inner());
    if state.running { return Err("Cline is already working on a task.".into()); }
    let selected = task(&cfg, requested)?;
    // Starting an LLM run is a workflow transition in its own right. Mark the
    // chosen task Doing before exposing the worker as running, but never toggle
    // an already-Doing card back to idle. The existing mutation also applies
    // any board routing configured for the Doing flag.
    if !selected.doing {
        let db = AppDb::open(Path::new(&cfg.workspace)).map_err(|e| e.to_string())?;
        db.with_conn(|conn| mutate::toggle_card_flag(conn, selected.id, mutate::CardFlag::Doing))
            .map_err(|e| e.to_string())?;
    }
    fs::create_dir_all(workspace::data_dir()).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new().read(true).write(true).create(true)
        .open(workspace::data_dir().join("automation-worker.lock")).map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "Another Taskitty Cline worker is already running on this computer.".to_string())?;
    state.running = true; state.active_task_id = Some(selected.id); state.last_started_at = Some(now()); state.last_error = None; state.last_exit_code = None;
    let result = state.clone(); drop(state);
    std::thread::spawn(move || run(cfg, project, selected, prompt_override, lock));
    Ok(result)
}

fn run(cfg: WorkerConfig, project: PathBuf, task: Task, prompt_override: Option<String>, _lock: fs::File) {
    let log_path = workspace::data_dir().join("automation-worker.log");
    let result = (|| -> Result<i32, String> {
        let log = fs::OpenOptions::new().create(true).append(true).open(&log_path).map_err(|e| e.to_string())?;
        let prompt = prompt_override.unwrap_or_else(|| format!("Work only on Taskitty task #{id}: {name}\n\n{description}\n\nUse the Taskitty skill and the explicit project workspace from taskitty.json. Inspect this task, implement it, leave factual progress comments, and commit changes without pushing. If a human decision is required, move the task to Under Review with a comment and tag. Do not pick another task in this run.", id=task.id, name=task.name, description=task.description.unwrap_or_default()));
        // Launch the JavaScript shim directly. Passing task text through a Windows .cmd
        // wrapper would let shell metacharacters in a task title become commands.
        let mut command = if cfg!(windows) {
            let cli = std::env::var_os("PATH").and_then(|path| std::env::split_paths(&path).map(|dir| dir.join("cline.cmd")).find(|path| path.is_file()))
                .or_else(|| std::env::var_os("APPDATA").map(|path| PathBuf::from(path).join("npm").join("cline.cmd")).filter(|path| path.is_file()))
                .and_then(|shim| shim.parent().map(|dir| dir.join("node_modules").join("cline").join("bin").join("cline")))
                .filter(|path| path.is_file()).ok_or("Cline npm CLI is not installed on PATH.")?;
            let mut cmd = Command::new("node.exe"); cmd.arg(cli); cmd
        } else { Command::new("cline") };
        command.current_dir(project).arg("-P").arg(cfg.provider).arg("-m").arg(cfg.model).arg("--auto-approve").arg(if cfg.auto_approve { "true" } else { "false" }).arg(prompt)
            .stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
        #[cfg(windows)] { use std::os::windows::process::CommandExt; command.creation_flags(0x0800_0000); }
        let mut child = command.spawn().map_err(|e| format!("Could not start Cline: {e}"))?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60 * 60);
        loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(exit) => return Ok(exit.code().unwrap_or(-1)),
                None if std::time::Instant::now() >= deadline => {
                    let _ = child.kill(); let _ = child.wait();
                    return Err("Cline exceeded the one hour run limit and was stopped.".into());
                }
                None => std::thread::sleep(std::time::Duration::from_secs(1)),
            }
        }
    })();
    let mut state = status_lock().lock().unwrap_or_else(|e| e.into_inner());
    state.running = false; state.active_task_id = None; state.last_finished_at = Some(now());
    match result { Ok(code) => { state.last_exit_code = Some(code); if code != 0 { state.last_error = Some(format!("Cline exited with code {code}; see {}", log_path.display())); } }, Err(e) => state.last_error = Some(e) }
}

pub async fn scheduler() {
    let mut timer = tokio::time::interval(std::time::Duration::from_secs(15));
    loop {
        timer.tick().await;
        let Ok(cfg) = config() else { continue };
        if !cfg.schedule_enabled || status().running { continue; }
        let current = now();
        if current.saturating_sub(cfg.last_scheduled_at) < cfg.interval_minutes.saturating_mul(60) { continue; }
        // Record the attempt before starting so a restart or empty queue cannot spin.
        {
            let _guard = CONFIG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let Ok(mut latest) = config() else { continue };
            if !latest.schedule_enabled || current.saturating_sub(latest.last_scheduled_at) < latest.interval_minutes.saturating_mul(60) { continue; }
            latest.last_scheduled_at = current;
            let path = config_path(); let temp = path.with_extension("json.tmp");
            if fs::write(&temp, serde_json::to_vec_pretty(&latest).unwrap_or_default()).is_err() || fs::rename(&temp, &path).is_err() { continue; }
        }
        if let Err(error) = start(None, None) {
            let mut state = status_lock().lock().unwrap_or_else(|e| e.into_inner());
            state.last_error = Some(error);
            state.last_finished_at = Some(current);
        }
    }
}
