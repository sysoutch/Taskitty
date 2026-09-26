//! Fully local speech services for the desktop app.
//!
//! Models are deliberately managed outside the Unity-compatible workspace DB.
//! Nothing is downloaded at startup: the Settings action installs fixed,
//! upstream model files into Taskitty's per-user data directory.

use std::{
    collections::HashMap,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, OnceLock},
};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use kokoro_en::{KokoroTts, Voice};
use serde::Serialize;
use tokio::io::AsyncWriteExt;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const MAX_PCM_BYTES: usize = 64 * 1024 * 1024;
const WHISPER_NAME: &str = "ggml-large-v3-turbo.bin";
const KOKORO_NAME: &str = "model_quantized.onnx";
const KOKORO_VOICE: &str = "af_heart";
const KOKORO_VOICE_FILE: &str = "af_heart.bin";

const WHISPER_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin?download=true";
const KOKORO_URL: &str = "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/main/onnx/model_quantized.onnx?download=true";
const KOKORO_VOICE_URL: &str = "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/main/voices/af_heart.bin?download=true";

static WHISPER_CONTEXT: OnceLock<Mutex<Option<WhisperContext>>> = OnceLock::new();
static KOKORO_ENGINE: tokio::sync::OnceCell<KokoroTts> = tokio::sync::OnceCell::const_new();
static TRANSCRIPTIONS: OnceLock<Mutex<HashMap<String, NativeTranscriptionOperation>>> = OnceLock::new();

#[derive(Clone)]
struct NativeTranscriptionOperation {
    cancelled: Arc<AtomicBool>,
    phase: String,
    progress: Option<i32>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeTranscriptionStatus {
    pub phase: String,
    pub progress: Option<i32>,
}

fn transcriptions() -> &'static Mutex<HashMap<String, NativeTranscriptionOperation>> {
    TRANSCRIPTIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn update_transcription(operation_id: &str, phase: &str, progress: Option<i32>) {
    if let Ok(mut operations) = transcriptions().lock() {
        if let Some(operation) = operations.get_mut(operation_id) {
            if operation.cancelled.load(Ordering::Relaxed) && phase != "cancelling" {
                return;
            }
            operation.phase = phase.to_string();
            operation.progress = progress;
        }
    }
}

#[tauri::command]
pub fn native_transcription_status(operation_id: String) -> Option<NativeTranscriptionStatus> {
    transcriptions().lock().ok()?.get(&operation_id).map(|operation| NativeTranscriptionStatus {
        phase: operation.phase.clone(),
        progress: operation.progress,
    })
}

/// Cancellation is cooperative: model loading itself cannot be interrupted by
/// whisper.cpp, but its decode loop checks this flag and exits promptly.
#[tauri::command]
pub fn cancel_native_transcription(operation_id: String) -> bool {
    let Ok(mut operations) = transcriptions().lock() else { return false };
    let Some(operation) = operations.get_mut(&operation_id) else { return false };
    operation.cancelled.store(true, Ordering::Relaxed);
    operation.phase = "cancelling".into();
    operation.progress = None;
    true
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeVoiceStatus {
    pub models_dir: String,
    pub whisper_ready: bool,
    pub kokoro_ready: bool,
    pub ready: bool,
}

fn models_dir() -> PathBuf {
    crate::workspace::data_dir().join("models")
}

fn whisper_path() -> PathBuf {
    models_dir().join("whisper").join(WHISPER_NAME)
}

fn kokoro_path() -> PathBuf {
    models_dir().join("kokoro").join(KOKORO_NAME)
}

fn kokoro_voice_path() -> PathBuf {
    models_dir()
        .join("kokoro")
        .join("voices")
        .join(KOKORO_VOICE_FILE)
}

fn usable_file(path: &Path, minimum_bytes: u64) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() >= minimum_bytes)
}

#[tauri::command]
pub fn native_voice_status() -> NativeVoiceStatus {
    let whisper_ready = usable_file(&whisper_path(), 100 * 1024 * 1024);
    let kokoro_ready = usable_file(&kokoro_path(), 50 * 1024 * 1024)
        && usable_file(&kokoro_voice_path(), 100 * 1024);
    NativeVoiceStatus {
        models_dir: models_dir().display().to_string(),
        whisper_ready,
        kokoro_ready,
        ready: whisper_ready && kokoro_ready,
    }
}

async fn download_model(
    client: &reqwest::Client,
    url: &str,
    destination: &Path,
    minimum_bytes: u64,
) -> Result<(), String> {
    if usable_file(destination, minimum_bytes) {
        return Ok(());
    }
    let parent = destination.parent().ok_or("invalid model destination")?;
    tokio::fs::create_dir_all(parent)
        .await
        .map_err(|error| format!("could not create model directory: {error}"))?;
    let part = destination.with_extension("part");
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("could not download {}: {error}", destination.display()))?
        .error_for_status()
        .map_err(|error| format!("model host rejected {}: {error}", destination.display()))?;
    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|error| format!("could not create {}: {error}", part.display()))?;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("model download interrupted: {error}"))?
    {
        file.write_all(&chunk)
            .await
            .map_err(|error| format!("could not write {}: {error}", part.display()))?;
    }
    file.flush()
        .await
        .map_err(|error| format!("could not finish model download: {error}"))?;
    drop(file);
    let downloaded = tokio::fs::metadata(&part)
        .await
        .map_err(|error| format!("could not inspect downloaded model: {error}"))?;
    if downloaded.len() < minimum_bytes {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(format!(
            "downloaded model {} is unexpectedly small",
            destination.display()
        ));
    }
    tokio::fs::rename(&part, destination)
        .await
        .map_err(|error| format!("could not activate downloaded model: {error}"))?;
    Ok(())
}

/// Installs the pinned Whisper and Kokoro files. The UI makes the size and
/// explicit nature of this operation visible before invoking it.
#[tauri::command]
pub async fn install_native_voice_models() -> Result<NativeVoiceStatus, String> {
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(30))
        .timeout(std::time::Duration::from_secs(60 * 60))
        .build()
        .map_err(|error| format!("could not create model downloader: {error}"))?;
    download_model(&client, WHISPER_URL, &whisper_path(), 100 * 1024 * 1024).await?;
    download_model(&client, KOKORO_URL, &kokoro_path(), 50 * 1024 * 1024).await?;
    download_model(&client, KOKORO_VOICE_URL, &kokoro_voice_path(), 100 * 1024).await?;
    Ok(native_voice_status())
}

fn decode_pcm_wav(data_b64: &str) -> Result<Vec<f32>, String> {
    let bytes = STANDARD
        .decode(data_b64.trim())
        .map_err(|_| "recorded PCM is not valid base64")?;
    if bytes.is_empty() {
        return Err("recorded PCM is empty".into());
    }
    if bytes.len() > MAX_PCM_BYTES {
        return Err("recorded PCM exceeds the 64 MB local limit".into());
    }
    let mut reader = hound::WavReader::new(Cursor::new(bytes))
        .map_err(|error| format!("could not read local PCM: {error}"))?;
    let spec = reader.spec();
    if spec.channels != 1
        || spec.sample_rate != 16_000
        || spec.bits_per_sample != 16
        || spec.sample_format != hound::SampleFormat::Int
    {
        return Err("native Whisper expects 16 kHz mono 16-bit PCM".into());
    }
    reader
        .samples::<i16>()
        .map(|sample| {
            sample
                .map(|value| value as f32 / i16::MAX as f32)
                .map_err(|error| format!("invalid PCM sample: {error}"))
        })
        .collect()
}

// whisper-rs 0.16.0's set_abort_callback_safe stores Box<Box<dyn FnMut>>
// but its trampoline casts the address to the concrete closure type. Avoid
// that invalid cast; the Arc in transcribe keeps this AtomicBool alive until
// the synchronous state.full call (and all its callbacks) has returned.
unsafe extern "C" fn whisper_should_abort(user_data: *mut std::ffi::c_void) -> bool {
    unsafe { (&*user_data.cast::<AtomicBool>()).load(Ordering::Relaxed) }
}

fn transcribe(samples: Vec<f32>, operation_id: String, cancelled: Arc<AtomicBool>) -> Result<String, String> {
    let started = std::time::Instant::now();
    eprintln!("[voice] whisper start samples={}", samples.len());
    let model = whisper_path();
    if !usable_file(&model, 100 * 1024 * 1024) {
        return Err("native Whisper model is not installed; open Settings > Voice & AI".into());
    }
    let mut context = WHISPER_CONTEXT
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|_| "native Whisper model lock is unavailable")?;
    if context.is_none() {
        // First-use load blocks this worker thread for a few seconds — the timing log makes a stuck load visible in the console instead of an unexplained UI hang (card 133).
        update_transcription(&operation_id, "loading_model", None);
        eprintln!("[voice] loading whisper model…");
        *context = Some(
            WhisperContext::new_with_params(
                model.to_string_lossy().as_ref(),
                WhisperContextParameters::default(),
            )
            .map_err(|error| format!(
                "could not load native Whisper after {:.1}s: {error}",
                started.elapsed().as_secs_f32()
            ))?,
        );
        eprintln!("[voice] whisper model loaded in {:.1}s", started.elapsed().as_secs_f32());
    }
    if cancelled.load(Ordering::Relaxed) {
        return Err("native Whisper transcription was cancelled".into());
    }
    let mut state = context
        .as_ref()
        .expect("Whisper context was initialized")
        .create_state()
        .map_err(|error| format!("could not create Whisper state: {error}"))?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some("en"));
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_suppress_blank(true);
    let progress_operation = operation_id.clone();
    params.set_progress_callback_safe(move |progress| {
        update_transcription(&progress_operation, "transcribing", Some(progress));
    });
    // SAFETY: Arc::as_ptr points to AtomicBool, exactly the callback's cast.
    // cancelled outlives state.full; atomic reads may run on worker threads.
    unsafe {
        params.set_abort_callback(Some(whisper_should_abort));
        params.set_abort_callback_user_data(Arc::as_ptr(&cancelled) as *mut std::ffi::c_void);
    }
    update_transcription(&operation_id, "transcribing", Some(0));
    eprintln!("[voice] whisper inference started");
    if let Err(error) = state.full(params, &samples) {
        if cancelled.load(Ordering::Relaxed) {
            return Err("native Whisper transcription was cancelled".into());
        }
        return Err(format!("native Whisper failed after {:.1}s: {error}", started.elapsed().as_secs_f32()));
    }
    eprintln!("[voice] whisper inference finished in {:.1}s", started.elapsed().as_secs_f32());
    let count = state.full_n_segments();
    let mut text = String::new();
    for index in 0..count {
        let segment = state
            .get_segment(index)
            .ok_or_else(|| format!("Whisper segment {index} is missing"))?;
        let segment = segment
            .to_str()
            .map_err(|error| format!("could not read Whisper text: {error}"))?;
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(segment.trim());
    }
    let text = text.trim().to_string();
    if text.is_empty() {
        Err("native Whisper completed without a text result".into())
    } else {
        Ok(text)
    }
}

#[tauri::command]
pub async fn transcribe_audio_native(data_b64: String, operation_id: String) -> Result<String, String> {
    let samples = decode_pcm_wav(&data_b64)?;
    let cancelled = Arc::new(AtomicBool::new(false));
    transcriptions().lock().map_err(|_| "native Whisper status lock is unavailable")?.insert(operation_id.clone(), NativeTranscriptionOperation {
        cancelled: cancelled.clone(),
        phase: "queued".into(),
        progress: None,
    });
    // A wedged whisper.cpp call must not hang the UI forever: cap the whole
    // blocking job and surface a retryable error instead (card 133).
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);
    let result = tokio::time::timeout(TIMEOUT, tokio::task::spawn_blocking(move || transcribe(samples, operation_id.clone(), cancelled)))
        .await
        .map_err(|_| "native Whisper timed out after 5 minutes; wait a moment and try again".to_string())?
        .map_err(|error| format!("native Whisper worker failed: {error}"))?;
    result
}

fn wav_base64(samples: &[f32], sample_rate: u32) -> Result<String, String> {
    let mut cursor = Cursor::new(Vec::new());
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec)
            .map_err(|error| format!("could not create speech WAV: {error}"))?;
        for sample in samples {
            let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
            writer
                .write_sample(value)
                .map_err(|error| format!("could not encode speech WAV: {error}"))?;
        }
        writer
            .finalize()
            .map_err(|error| format!("could not finish speech WAV: {error}"))?;
    }
    Ok(STANDARD.encode(cursor.into_inner()))
}

#[tauri::command]
pub async fn synthesize_speech_native(text: String) -> Result<String, String> {
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("speech text is empty".into());
    }
    if text.chars().count() > 500 {
        return Err("speech text exceeds 500 characters".into());
    }
    let model = kokoro_path();
    let voice_path = kokoro_voice_path();
    if !usable_file(&model, 50 * 1024 * 1024) || !usable_file(&voice_path, 100 * 1024) {
        return Err("native Kokoro model is not installed; open Settings > Voice & AI".into());
    }
    let engine = KOKORO_ENGINE
        .get_or_try_init(|| async {
            KokoroTts::new(&model, &voice_path)
                .await
                .map_err(|error| format!("could not load native Kokoro: {error}"))
        })
        .await?;
    let (samples, _) = engine
        .synth(text, Voice::new(KOKORO_VOICE))
        .await
        .map_err(|error| format!("native Kokoro failed: {error}"))?;
    wav_base64(&samples, 24_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abort_callback_reads_the_actual_shared_flag() {
        let flag = Arc::new(AtomicBool::new(false));
        let pointer = Arc::as_ptr(&flag) as *mut std::ffi::c_void;
        assert!(!unsafe { whisper_should_abort(pointer) });
        flag.store(true, Ordering::Relaxed);
        assert!(unsafe { whisper_should_abort(pointer) });
        flag.store(false, Ordering::Relaxed);
        assert!(!unsafe { whisper_should_abort(pointer) });
    }

    #[test]
    fn wav_round_trip_is_whisper_pcm() {
        let encoded = wav_base64(&[0.0, 0.5, -0.5], 16_000).unwrap();
        let decoded = decode_pcm_wav(&encoded).unwrap();
        assert_eq!(decoded.len(), 3);
        assert!(decoded[1] > 0.49 && decoded[2] < -0.49);
    }

    #[test]
    fn cancellation_is_visible_to_the_native_operation() {
        let operation_id = "voice-test-cancellation".to_string();
        let cancelled = Arc::new(AtomicBool::new(false));
        transcriptions().lock().unwrap().insert(operation_id.clone(), NativeTranscriptionOperation {
            cancelled: cancelled.clone(),
            phase: "queued".into(),
            progress: None,
        });
        assert_eq!(native_transcription_status(operation_id.clone()).unwrap().phase, "queued");
        assert!(cancel_native_transcription(operation_id.clone()));
        assert!(cancelled.load(Ordering::Relaxed));
        transcriptions().lock().unwrap().remove(&operation_id);
    }
}
