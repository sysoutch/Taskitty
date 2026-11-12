//! Optional LLM provider: voice-created card drafts and agent-context notes.
//!
//! The deterministic rules provider remains the default. Network providers are
//! invoked only after the user selects one; their API key is held by the OS
//! credential store and never returned over Tauri IPC.

use keyring::Entry;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, time::Duration};

const KEYRING_SERVICE: &str = "Taskitty voice LLM";
const KEYRING_USER: &str = "api-key";
const RULES_PROVIDER: &str = "rules";
const OLLAMA_PROVIDER: &str = "ollama";
const OPENAI_PROVIDER: &str = "openai-compatible";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceLlmSettings {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub has_api_key: bool,
}

impl Default for VoiceLlmSettings {
    fn default() -> Self {
        Self {
            provider: RULES_PROVIDER.into(),
            base_url: "http://127.0.0.1:11434".into(),
            model: "qwen3:8b".into(),
            has_api_key: false,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCommandInterpretation {
    pub title: String,
    pub provider: String,
}

fn settings_path() -> PathBuf {
    crate::workspace::data_dir().join("voice-llm.json")
}

fn keyring_entry() -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|error| format!("OS credential store is unavailable: {error}"))
}

fn load_api_key() -> Result<Option<String>, String> {
    let entry = keyring_entry()?;
    match entry.get_password() {
        Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
        Ok(_) => Ok(None),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(format!("could not read the LLM API key: {error}")),
    }
}

fn load_settings() -> VoiceLlmSettings {
    let path = settings_path();
    let mut settings = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<VoiceLlmSettings>(&text).ok())
        .unwrap_or_default();
    settings.has_api_key = load_api_key().ok().flatten().is_some();
    settings
}

fn validate_provider(provider: &str) -> Result<(), String> {
    match provider {
        RULES_PROVIDER | OLLAMA_PROVIDER | OPENAI_PROVIDER => Ok(()),
        _ => Err("unknown voice LLM provider".into()),
    }
}

fn validate_settings(settings: &VoiceLlmSettings) -> Result<(), String> {
    validate_provider(&settings.provider)?;
    if settings.provider == RULES_PROVIDER {
        return Ok(());
    }
    if settings.model.trim().is_empty() {
        return Err("choose an LLM model".into());
    }
    let url = Url::parse(settings.base_url.trim())
        .map_err(|_| "LLM base URL is not valid".to_string())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("LLM base URL must be an http(s) endpoint".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("put credentials in the API key field, not the URL".into());
    }
    Ok(())
}

fn write_settings(settings: &VoiceLlmSettings) -> Result<(), String> {
    let path = settings_path();
    let parent = path.parent().ok_or("invalid LLM settings path")?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("could not create Taskitty data folder: {error}"))?;
    let mut public = settings.clone();
    public.has_api_key = false;
    let bytes = serde_json::to_vec_pretty(&public)
        .map_err(|error| format!("could not encode LLM settings: {error}"))?;
    std::fs::write(&path, bytes).map_err(|error| format!("could not write LLM settings: {error}"))
}

#[tauri::command]
pub fn voice_llm_settings() -> VoiceLlmSettings {
    load_settings()
}

#[tauri::command]
pub fn save_voice_llm_settings(
    provider: String,
    base_url: String,
    model: String,
    api_key: Option<String>,
) -> Result<VoiceLlmSettings, String> {
    let settings = VoiceLlmSettings {
        provider: provider.trim().to_ascii_lowercase(),
        base_url: base_url.trim().trim_end_matches('/').to_string(),
        model: model.trim().to_string(),
        has_api_key: false,
    };
    validate_settings(&settings)?;
    write_settings(&settings)?;
    if let Some(api_key) = api_key {
        let entry = keyring_entry()?;
        if api_key.trim().is_empty() {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(error) => return Err(format!("could not clear the LLM API key: {error}")),
            }
        } else {
            entry
                .set_password(api_key.trim())
                .map_err(|error| format!("could not save the LLM API key: {error}"))?;
        }
    }
    Ok(load_settings())
}

#[tauri::command]
pub fn clear_voice_llm_api_key() -> Result<VoiceLlmSettings, String> {
    let entry = keyring_entry()?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(load_settings()),
        Err(error) => Err(format!("could not clear the LLM API key: {error}")),
    }
}

fn endpoint(base: &str, suffix: &str) -> Result<Url, String> {
    let mut normalized = base.trim().trim_end_matches('/').to_string();
    normalized.push('/');
    Url::parse(&normalized)
        .map_err(|_| "LLM base URL is not valid".to_string())?
        .join(suffix)
        .map_err(|_| "could not construct the LLM endpoint".to_string())
}

fn client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|error| format!("could not create LLM client: {error}"))
}

fn authorized(request: reqwest::RequestBuilder, api_key: Option<&str>) -> reqwest::RequestBuilder {
    match api_key.filter(|key| !key.trim().is_empty()) {
        Some(key) => request.bearer_auth(key),
        None => request,
    }
}

async fn response_json(request: reqwest::RequestBuilder) -> Result<Value, String> {
    let response = request
        .send()
        .await
        .map_err(|error| format!("LLM provider is unreachable: {error}"))?;
    let status = response.status();
    let body = response
        .text()
        .await
        .map_err(|error| format!("could not read LLM response: {error}"))?;
    if !status.is_success() {
        let detail: String = body.chars().take(500).collect();
        return Err(format!("LLM provider returned {status}: {detail}"));
    }
    serde_json::from_str(&body)
        .map_err(|error| format!("LLM provider returned invalid JSON: {error}"))
}

async fn available_models(settings: &VoiceLlmSettings) -> Result<Vec<String>, String> {
    validate_settings(settings)?;
    if settings.provider == RULES_PROVIDER {
        return Ok(vec!["Built-in command rules".into()]);
    }
    let api_key = load_api_key()?;
    let (url, request) = if settings.provider == OLLAMA_PROVIDER {
        let url = endpoint(&settings.base_url, "api/tags")?;
        let request = client()?.get(url.clone());
        (url, request)
    } else {
        let url = endpoint(&settings.base_url, "models")?;
        let request = authorized(client()?.get(url.clone()), api_key.as_deref());
        (url, request)
    };
    let value = response_json(request)
        .await
        .map_err(|error| format!("{error} ({url})"))?;
    let source = if settings.provider == OLLAMA_PROVIDER {
        value.get("models").and_then(Value::as_array)
    } else {
        value.get("data").and_then(Value::as_array)
    }
    .ok_or("LLM model list has an unexpected shape")?;
    let mut models: Vec<String> = source
        .iter()
        .filter_map(|item| {
            item.get(if settings.provider == OLLAMA_PROVIDER {
                "name"
            } else {
                "id"
            })
        })
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    models.sort_by_key(|name| name.to_ascii_lowercase());
    models.dedup();
    Ok(models)
}

#[tauri::command]
pub async fn list_voice_llm_models() -> Result<Vec<String>, String> {
    available_models(&load_settings()).await
}

#[tauri::command]
pub async fn test_voice_llm_provider() -> Result<String, String> {
    let settings = load_settings();
    let models = available_models(&settings).await?;
    if settings.provider == RULES_PROVIDER {
        Ok("Built-in command rules are ready".into())
    } else if models.iter().any(|model| model == &settings.model) {
        Ok(format!("Connected; {} is available", settings.model))
    } else {
        Err(format!(
            "connected, but {} is not installed/available",
            settings.model
        ))
    }
}

fn rule_title(transcript: &str) -> Result<String, String> {
    let text = transcript.trim().trim_end_matches(['.', '!', '?']).trim();
    if text.is_empty() {
        return Err("voice transcript is empty".into());
    }
    let lower = text.to_ascii_lowercase();
    for prefix in [
        "create a card called ",
        "create a task called ",
        "add a card called ",
        "add a task called ",
        "create card ",
        "create task ",
        "add card ",
        "add task ",
    ] {
        if lower.starts_with(prefix) {
            let title = text[prefix.len()..].trim_matches(['\"', '\'', ' ']);
            if !title.is_empty() {
                return Ok(title.chars().take(500).collect());
            }
        }
    }
    Ok(text.chars().take(500).collect())
}

fn parse_title(content: &str) -> Result<String, String> {
    let trimmed = content.trim().trim_matches('`').trim();
    let json_text = if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        &trimmed[start..=end]
    } else {
        trimmed
    };
    let value: Value = serde_json::from_str(json_text)
        .map_err(|_| "LLM did not return the requested JSON title".to_string())?;
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if title.is_empty() {
        Err("LLM returned an empty card title".into())
    } else {
        Ok(title.chars().take(500).collect())
    }
}

/// Sends one system + user message to the configured provider and returns the
/// reply text. `json_mode` asks the provider for a JSON object reply.
async fn chat(settings: &VoiceLlmSettings, system: &str, user: &str, json_mode: bool, temperature: f32) -> Result<String, String> {
    validate_settings(settings)?;
    if settings.provider == RULES_PROVIDER {
        return Err("no LLM provider is configured; choose one in Settings > Voice & AI".into());
    }
    let api_key = load_api_key()?;
    let messages = json!([
        {"role": "system", "content": system},
        {"role": "user", "content": user}
    ]);
    let (url, request) = if settings.provider == OLLAMA_PROVIDER {
        let url = endpoint(&settings.base_url, "api/chat")?;
        let mut body = json!({
            "model": settings.model,
            "stream": false,
            "think": false,
            "messages": messages,
            "options": {"temperature": temperature}
        });
        if json_mode { body["format"] = json!("json"); }
        (url.clone(), client()?.post(url).json(&body))
    } else {
        let url = endpoint(&settings.base_url, "chat/completions")?;
        let mut body = json!({
            "model": settings.model,
            "temperature": temperature,
            "messages": messages
        });
        if json_mode { body["response_format"] = json!({"type": "json_object"}); }
        let request = authorized(client()?.post(url.clone()).json(&body), api_key.as_deref());
        (url, request)
    };
    let value = response_json(request)
        .await
        .map_err(|error| format!("{error} ({url})"))?;
    let content = if settings.provider == OLLAMA_PROVIDER {
        value.pointer("/message/content")
    } else {
        value.pointer("/choices/0/message/content")
    }
    .and_then(Value::as_str)
    .ok_or("LLM response did not contain message content")?;
    Ok(content.to_string())
}

/// True when a network LLM provider (not the offline rules) is selected.
pub fn has_llm_provider() -> bool {
    load_settings().provider != RULES_PROVIDER
}

/// Free-form completion with the configured provider (used by agent context).
pub async fn complete_text(system: &str, user: &str) -> Result<String, String> {
    chat(&load_settings(), system, user, false, 0.2).await
}

async fn llm_title(settings: &VoiceLlmSettings, transcript: &str) -> Result<String, String> {
    let instruction = "Extract the intended Taskitty card title from the voice transcript. Return only JSON with one string field named title. Do not execute anything, invent details, or include commentary.";
    let user = format!("Voice transcript:\n{transcript}");
    parse_title(&chat(settings, instruction, &user, true, 0.0).await?)
}

#[tauri::command]
pub async fn interpret_voice_command(text: String) -> Result<VoiceCommandInterpretation, String> {
    let settings = load_settings();
    let title = if settings.provider == RULES_PROVIDER {
        rule_title(&text)?
    } else {
        llm_title(&settings, &text).await?
    };
    Ok(VoiceCommandInterpretation {
        title,
        provider: settings.provider,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_strip_supported_command_prefixes() {
        assert_eq!(
            rule_title("Create a card called Buy milk.").unwrap(),
            "Buy milk"
        );
        assert_eq!(rule_title("add task 'Call Ada'").unwrap(), "Call Ada");
    }

    #[test]
    fn rules_preserve_plain_dictation() {
        assert_eq!(
            rule_title("Review the roadmap").unwrap(),
            "Review the roadmap"
        );
    }

    #[test]
    fn parses_plain_and_fenced_json() {
        assert_eq!(parse_title(r#"{"title":"Buy milk"}"#).unwrap(), "Buy milk");
        assert_eq!(
            parse_title("```json\n{\"title\":\"Call Ada\"}\n```").unwrap(),
            "Call Ada"
        );
    }

    #[test]
    fn settings_ipc_always_reports_api_key_status() {
        let value = serde_json::to_value(VoiceLlmSettings::default()).unwrap();
        assert_eq!(value.get("hasApiKey"), Some(&Value::Bool(false)));
    }
}
