//! Diagnostic probe for the native Whisper path (card 133).
//!
//! Mirrors `crate::voice::transcribe` step by step with timing output so a
//! hang can be attributed to model loading or inference:
//!
//! ```text
//! cargo run -p taskitty --example voice_probe
//! ```

use std::time::Instant;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const WHISPER_NAME: &str = "ggml-large-v3-turbo.bin";

fn main() {
    // Exercise the actual command, including progress and cancellation callbacks,
    // rather than only the dependency defaults used by the baseline probe.
    if std::env::args().any(|arg| arg == "--native-command") {
        use base64::Engine as _;
        let mut wav = std::io::Cursor::new(Vec::new());
        let spec = hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut writer = hound::WavWriter::new(&mut wav, spec).unwrap();
        for _ in 0..48_000 { writer.write_sample(0i16).unwrap(); }
        writer.finalize().unwrap();
        let audio = base64::engine::general_purpose::STANDARD.encode(wav.into_inner());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let result = runtime.block_on(taskitty_lib::voice::transcribe_audio_native(audio, "voice-probe".into()));
        println!("Native command result (synthetic silence; not a speech-accuracy test): {result:?}");
        if result.is_err() { std::process::exit(1); }
        return;
    }
    let model = dirs::data_dir()
        .unwrap_or_default()
        .join("taskitty")
        .join("models")
        .join("whisper")
        .join(WHISPER_NAME);
    println!("model path: {}", model.display());
    match std::fs::metadata(&model) {
        Ok(meta) => println!("model size: {} bytes", meta.len()),
        Err(error) => {
            println!("model missing ({error}); nothing to probe");
            return;
        }
    }

    let started = Instant::now();
    println!("loading Whisper context…");
    let context = match WhisperContext::new_with_params(
        model.to_string_lossy().as_ref(),
        WhisperContextParameters::default(),
    ) {
        Ok(context) => context,
        Err(error) => {
            println!("LOAD FAILED after {:.1}s: {error}", started.elapsed().as_secs_f32());
            return;
        }
    };
    println!(
        "context loaded in {:.1}s",
        started.elapsed().as_secs_f32()
    );

    // 3 seconds of silence at the exact contract the WebView sends:
    // 16 kHz mono f32 samples.
    let samples = vec![0.0f32; 16_000 * 3];
    let mut state = context.create_state().expect("state creation failed");
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some("en"));
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_suppress_blank(true);

    println!("running inference on {} samples…", samples.len());
    let infer_started = Instant::now();
    match state.full(params, &samples) {
        Ok(()) => {
            let count = state.full_n_segments();
            let mut text = String::new();
            for index in 0..count {
                if let Some(segment) = state.get_segment(index) {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push_str(segment.to_str().unwrap_or_default().trim());
                }
            }
            println!(
                "inference done in {:.1}s; segments={count}; text={:?}",
                infer_started.elapsed().as_secs_f32(),
                text.trim()
            );
        }
        Err(error) => {
            println!(
                "INFERENCE FAILED after {:.1}s: {error}",
                infer_started.elapsed().as_secs_f32()
            );
        }
    }
}
