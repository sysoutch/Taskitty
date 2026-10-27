//! Task scripts (task 303): desktop-only jobs that run a local script once or
//! on a schedule. The backend keeps them in a device-local file, never in the
//! workspace, and approves the script's current contents on every save.

use super::*;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScriptSchedule {
    Manual,
    Once { at: i64 },
    Interval { minutes: u32 },
    Daily { time: String, weekdays: Vec<u8> },
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ScriptJob {
    pub id: String,
    pub task_id: i64,
    pub name: String,
    pub script_path: String,
    pub args: Vec<String>,
    pub working_dir: String,
    pub schedule: ScriptSchedule,
    pub enabled: bool,
    pub timeout_minutes: u32,
    pub comment_on_finish: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ScriptJobState {
    pub last_started_at: Option<i64>,
    pub last_finished_at: Option<i64>,
    pub last_exit_code: Option<i32>,
    pub last_error: Option<String>,
    pub output_tail: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ScriptJobView {
    #[serde(flatten)]
    pub job: ScriptJob,
    pub state: ScriptJobState,
    pub running: bool,
    pub next_run_at: Option<i64>,
    pub log_path: String,
}

/// `task_scripts_list(taskId)` → jobs of a task in the active workspace.
pub async fn task_scripts_list(task_id: i64) -> Result<Vec<ScriptJobView>, String> {
    invoke("task_scripts_list", one("taskId", serde_json::json!(task_id))).await
}

/// `task_script_save(job)` → validates, approves the current file and stores it.
pub async fn task_script_save(job: &ScriptJob) -> Result<ScriptJobView, String> {
    let job = serde_json::to_value(job).map_err(|e| e.to_string())?;
    invoke("task_script_save", one("job", job)).await
}

pub async fn task_script_delete(id: String) -> Result<(), String> {
    invoke("task_script_delete", one("id", Value::String(id))).await
}

/// `task_script_run(id)` → starts the job now on a background thread.
pub async fn task_script_run(id: String) -> Result<ScriptJobView, String> {
    invoke("task_script_run", one("id", Value::String(id))).await
}
