//! Local automation API and the background automation worker.

use super::*;

// ---------------------------------------------------------------------------
// Local automation API (settings overlay)
// ---------------------------------------------------------------------------

/// Snapshot of the local taskitty-api server as reported by `api_status`.
#[derive(Clone, serde::Deserialize)]
pub struct ApiStatus {
    pub running: bool,
    pub url: String,
    pub pid: Option<u32>,
}

pub async fn api_status() -> Result<ApiStatus, String> {
    invoke("api_status", Map::new()).await
}
pub async fn api_start() -> Result<ApiStatus, String> {
    invoke("api_start", Map::new()).await
}
pub async fn api_stop() -> Result<ApiStatus, String> {
    invoke("api_stop", Map::new()).await
}

/// The persisted bearer token (generated on first use) shown in settings.
pub async fn api_token() -> Result<String, String> {
    invoke("api_token", Map::new()).await
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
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
#[derive(Clone, Default, serde::Deserialize)]
pub struct WorkerStatus {
    pub running: bool,
    pub active_task_id: Option<i64>,
    pub last_started_at: Option<u64>,
    pub last_finished_at: Option<u64>,
    pub last_exit_code: Option<i32>,
    pub last_error: Option<String>,
}
#[derive(Clone, serde::Deserialize)]
pub struct WorkerSnapshot { pub config: WorkerConfig, pub status: WorkerStatus }
pub async fn automation_worker_get() -> Result<WorkerSnapshot, String> { invoke("automation_worker_get", Map::new()).await }
pub async fn automation_worker_save(config: WorkerConfig) -> Result<WorkerSnapshot, String> {
    invoke("automation_worker_save", one("config", serde_json::to_value(config).map_err(|e| e.to_string())?)).await
}
pub async fn automation_worker_run(task_id: Option<i64>, workspace: String, prompt: Option<String>) -> Result<WorkerStatus, String> {
    let mut args = one("taskId", serde_json::json!(task_id));
    args.insert("workspace".into(), Value::String(workspace));
    args.insert("prompt".into(), serde_json::json!(prompt));
    let result: Value = invoke("automation_worker_run", args).await?;
    serde_json::from_value(result.get("status").cloned().unwrap_or(Value::Null)).map_err(|e| e.to_string())
}
