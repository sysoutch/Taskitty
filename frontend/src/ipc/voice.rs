//! Voice input: ComfyUI and native transcription, speech synthesis and the
//! voice-command LLM settings.

use super::*;

/// Sends a recorded audio payload through the native ComfyUI proxy. Keeping the
/// request native avoids exposing cross-origin ComfyUI access to the WebView.
pub async fn transcribe_audio(comfy_url: String, data_b64: String) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("comfyUrl".into(), Value::String(comfy_url));
    args.insert("dataB64".into(), Value::String(data_b64));
    invoke("transcribe_audio", args).await
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeVoiceStatus {
    pub models_dir: String,
    pub whisper_ready: bool,
    pub kokoro_ready: bool,
    pub ready: bool,
}

pub async fn native_voice_status() -> Result<NativeVoiceStatus, String> {
    invoke("native_voice_status", Map::new()).await
}

pub async fn install_native_voice_models() -> Result<NativeVoiceStatus, String> {
    invoke("install_native_voice_models", Map::new()).await
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeTranscriptionStatus {
    pub phase: String,
    pub progress: Option<i32>,
}

pub async fn native_transcription_status(
    operation_id: String,
) -> Result<Option<NativeTranscriptionStatus>, String> {
    invoke(
        "native_transcription_status",
        one("operationId", Value::String(operation_id)),
    )
    .await
}

pub async fn cancel_native_transcription(operation_id: String) -> Result<bool, String> {
    invoke(
        "cancel_native_transcription",
        one("operationId", Value::String(operation_id)),
    )
    .await
}

pub async fn transcribe_audio_native(
    data_b64: String,
    operation_id: String,
) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("dataB64".into(), Value::String(data_b64));
    args.insert("operationId".into(), Value::String(operation_id));
    invoke("transcribe_audio_native", args).await
}

pub async fn synthesize_speech_native(text: String) -> Result<String, String> {
    invoke("synthesize_speech_native", one("text", Value::String(text))).await
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceLlmSettings {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
}

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceCommandInterpretation {
    pub title: String,
    pub provider: String,
}

pub async fn voice_llm_settings() -> Result<VoiceLlmSettings, String> {
    invoke("voice_llm_settings", Map::new()).await
}

pub async fn save_voice_llm_settings(
    provider: String,
    base_url: String,
    model: String,
    api_key: Option<String>,
) -> Result<VoiceLlmSettings, String> {
    let mut args = Map::new();
    args.insert("provider".into(), Value::String(provider));
    args.insert("baseUrl".into(), Value::String(base_url));
    args.insert("model".into(), Value::String(model));
    args.insert("apiKey".into(), api_key.map_or(Value::Null, Value::String));
    invoke("save_voice_llm_settings", args).await
}

pub async fn clear_voice_llm_api_key() -> Result<VoiceLlmSettings, String> {
    invoke("clear_voice_llm_api_key", Map::new()).await
}

pub async fn list_voice_llm_models() -> Result<Vec<String>, String> {
    invoke("list_voice_llm_models", Map::new()).await
}

pub async fn test_voice_llm_provider() -> Result<String, String> {
    invoke("test_voice_llm_provider", Map::new()).await
}

pub async fn interpret_voice_command(text: String) -> Result<VoiceCommandInterpretation, String> {
    invoke("interpret_voice_command", one("text", Value::String(text))).await
}

pub async fn scan_comfyui_instances(subnet_prefix: String) -> Result<Vec<String>, String> {
    invoke(
        "scan_comfyui_instances",
        one("subnetPrefix", Value::String(subnet_prefix)),
    )
    .await
}
