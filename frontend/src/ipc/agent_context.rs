//! Agent context: global USER.md / SOUL.md and the workspace's project prompt.

use super::*;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentContext {
    pub user_md: String,
    pub soul_md: String,
    pub project_prompt: String,
    pub user_path: String,
    pub soul_path: String,
    pub onboarding_done: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergedNote {
    pub text: String,
    pub used_llm: bool,
}

pub async fn agent_context() -> Result<AgentContext, String> {
    invoke("agent_context", Map::new()).await
}

pub async fn save_agent_context(
    user_md: String,
    soul_md: String,
    project_prompt: String,
    finish_onboarding: bool,
) -> Result<AgentContext, String> {
    let mut args = Map::new();
    args.insert("userMd".into(), Value::String(user_md));
    args.insert("soulMd".into(), Value::String(soul_md));
    args.insert("projectPrompt".into(), Value::String(project_prompt));
    args.insert("finishOnboarding".into(), Value::Bool(finish_onboarding));
    invoke("save_agent_context", args).await
}

pub async fn skip_agent_onboarding() -> Result<(), String> {
    invoke::<()>("skip_agent_onboarding", Map::new()).await
}

/// Asks the configured LLM (or the offline fallback) to merge `note` into the
/// `target` document ("user" | "soul" | "project"). Returns the proposed text;
/// nothing is saved until the user saves the editor.
pub async fn remember_agent_note(target: &str, note: String, current: String) -> Result<MergedNote, String> {
    let mut args = Map::new();
    args.insert("target".into(), Value::String(target.into()));
    args.insert("note".into(), Value::String(note));
    args.insert("current".into(), Value::String(current));
    invoke("remember_agent_note", args).await
}
