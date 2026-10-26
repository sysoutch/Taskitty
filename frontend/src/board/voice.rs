//! Voice capture for quick card entry: dictation, recording, transcription.

use super::*;

/// Calls a browser API without binding the experimental speech-recognition
/// interfaces into web-sys. Chromium exposes those interfaces in WebView2,
/// while Firefox/Safari may omit them entirely.
pub(super) fn browser_method(target: &JsValue, name: &str, args: &Array) -> Result<JsValue, String> {
    let method = Reflect::get(target, &JsValue::from_str(name))
        .map_err(|_| format!("{name} is unavailable"))?
        .dyn_into::<Function>()
        .map_err(|_| format!("{name} is unavailable"))?;
    method
        .apply(target, args)
        .map_err(|_| format!("{name} failed"))
}

pub(super) fn stop_media_stream(stream: &JsValue) {
    let Ok(tracks) = browser_method(stream, "getTracks", &Array::new()) else {
        return;
    };
    for track in Array::from(&tracks).iter() {
        let _ = browser_method(&track, "stop", &Array::new());
    }
}

pub(super) async fn recorded_blob_base64(blob: JsValue) -> Result<String, String> {
    let blob = blob
        .dyn_into::<web_sys::Blob>()
        .map_err(|_| "recorded audio is unavailable")?;
    let buffer = wasm_bindgen_futures::JsFuture::from(blob.array_buffer())
        .await
        .map_err(|_| "could not read the recorded audio")?;
    Ok(STANDARD.encode(js_sys::Uint8Array::new(&buffer).to_vec()))
}

/// Encodes the PCM captured directly from the selected microphone as the exact
/// 16 kHz mono WAV contract the native Whisper command expects. This avoids
/// asking WebView2 to decode its own WebM/Opus recording after the fact.
pub(super) fn microphone_pcm_wav_base64(source: &[f32], source_rate: f64) -> Option<String> {
    if source.is_empty() || source_rate <= 0.0 {
        return None;
    }
    let frames = ((source.len() as f64 * 16_000.0 / source_rate).round() as usize).max(1);
    let data_bytes = (frames * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&(16_000u32 * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    for output in 0..frames {
        let position = output as f64 * source_rate / 16_000.0;
        let left = (position.floor() as usize).min(source.len() - 1);
        let right = (left + 1).min(source.len() - 1);
        let fraction = (position - left as f64) as f32;
        let sample = source[left] * (1.0 - fraction) + source[right] * fraction;
        wav.extend_from_slice(
            &((sample.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16).to_le_bytes(),
        );
    }
    Some(STANDARD.encode(wav))
}

/// Decodes the browser's MediaRecorder output in WebView2, mixes it to mono,
/// and linearly resamples it to Whisper's required 16 kHz PCM format. This
/// keeps codec/container handling in Chromium while native inference receives
/// a small, stable WAV contract rather than WebM/Opus.
pub(super) async fn voice_progress_delay() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let promise = Promise::new(&mut |resolve: Function, _reject: Function| {
        let callback = Closure::<dyn FnMut()>::once_into_js(move || {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 250);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

pub(super) fn native_transcription_message(
    phase: &str,
    progress: Option<i32>,
    elapsed_seconds: f64,
) -> String {
    let elapsed = format!("{elapsed_seconds:.0}s");
    match phase {
        "queued" => format!("Starting local Whisper… {elapsed}"),
        "loading_model" => format!("Loading the local Whisper model… {elapsed}"),
        "cancelling" => "Cancelling local transcription…".into(),
        "transcribing" => progress
            .map(|progress| format!("Transcribing locally… {progress}% ({elapsed})"))
            .unwrap_or_else(|| format!("Transcribing locally… {elapsed}")),
        _ => format!("Working locally… {elapsed}"),
    }
}

pub(super) fn voice_task_title(transcript: &str) -> String {
    let text = transcript.trim().trim_end_matches(['.', '!', '?']).trim();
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
            return text[prefix.len()..]
                .trim_matches(['\"', '\'', ' '])
                .to_string();
        }
    }
    text.to_string()
}

pub(super) async fn speak_voice_confirmation(
    text: String,
    player: RwSignal<Option<web_sys::HtmlAudioElement>>,
) -> Result<(), String> {
    let wav = crate::ipc::synthesize_speech_native(format!("Ready to create {text}")).await?;
    let audio = web_sys::HtmlAudioElement::new_with_src(&format!("data:audio/wav;base64,{wav}"))
        .map_err(|_| "could not create the speech player")?;
    let _ = audio
        .play()
        .map_err(|_| "could not play the spoken confirmation")?;
    player.set(Some(audio));
    Ok(())
}

/// Requests permission before enumerating inputs. Device labels are deliberately
/// fetched only after permission: before that Chromium exposes anonymous,
/// unusable device entries.
pub(super) async fn discover_microphones() -> Result<Vec<(String, String)>, String> {
    let navigator = web_sys::window().ok_or("window unavailable")?.navigator();
    let media_devices = Reflect::get(navigator.as_ref(), &JsValue::from_str("mediaDevices"))
        .map_err(|_| "microphone access is unavailable")?;
    if media_devices.is_null() || media_devices.is_undefined() {
        return Err("microphone access is unavailable".into());
    }
    let constraints = Object::new();
    Reflect::set(&constraints, &JsValue::from_str("audio"), &JsValue::TRUE)
        .map_err(|_| "could not request microphone permission")?;
    let stream_promise = browser_method(&media_devices, "getUserMedia", &Array::of1(&constraints))?
        .dyn_into::<Promise>()
        .map_err(|_| "could not request microphone permission")?;
    let stream = wasm_bindgen_futures::JsFuture::from(stream_promise)
        .await
        .map_err(|_| "microphone permission was not granted")?;
    stop_media_stream(&stream);
    let devices_promise = browser_method(&media_devices, "enumerateDevices", &Array::new())?
        .dyn_into::<Promise>()
        .map_err(|_| "could not list microphone inputs")?;
    let devices = wasm_bindgen_futures::JsFuture::from(devices_promise)
        .await
        .map_err(|_| "could not list microphone inputs")?;
    Ok(Array::from(&devices)
        .iter()
        .filter_map(|device| {
            let kind = Reflect::get(&device, &JsValue::from_str("kind"))
                .ok()?
                .as_string()?;
            if kind != "audioinput" {
                return None;
            }
            let id = Reflect::get(&device, &JsValue::from_str("deviceId"))
                .ok()?
                .as_string()?;
            let label = Reflect::get(&device, &JsValue::from_str("label"))
                .ok()?
                .as_string()?;
            Some((
                id,
                if label.trim().is_empty() {
                    "Microphone".into()
                } else {
                    label
                },
            ))
        })
        .collect())
}

#[allow(dead_code)] // Retained for a future browser-only fallback; recording now precedes transcription.
pub(super) async fn begin_dictation(m: AppModel, list_id: i64, device_id: String) {
    let Some(window) = web_sys::window() else {
        set_status(m, "voice input is unavailable outside the desktop window");
        return;
    };
    let navigator = window.navigator();
    let Ok(media_devices) = Reflect::get(navigator.as_ref(), &JsValue::from_str("mediaDevices"))
    else {
        set_status(m, "microphone access is unavailable");
        return;
    };
    let audio = Object::new();
    let device = Object::new();
    let _ = Reflect::set(
        &device,
        &JsValue::from_str("exact"),
        &JsValue::from_str(&device_id),
    );
    let _ = Reflect::set(&audio, &JsValue::from_str("deviceId"), &device);
    let constraints = Object::new();
    let _ = Reflect::set(&constraints, &JsValue::from_str("audio"), &audio);
    let stream_promise = browser_method(&media_devices, "getUserMedia", &Array::of1(&constraints))
        .ok()
        .and_then(|value| value.dyn_into::<Promise>().ok());
    let stream = match stream_promise {
        Some(promise) => wasm_bindgen_futures::JsFuture::from(promise).await.ok(),
        None => None,
    };
    let Some(stream) = stream else {
        set_status(m, "could not start the selected microphone");
        return;
    };
    let recognition_ctor = ["SpeechRecognition", "webkitSpeechRecognition"]
        .iter()
        .find_map(|name| Reflect::get(window.as_ref(), &JsValue::from_str(name)).ok())
        .filter(|value| !value.is_undefined());
    let Some(ctor) = recognition_ctor.and_then(|value| value.dyn_into::<Function>().ok()) else {
        stop_media_stream(&stream);
        set_status(m, "this WebView cannot transcribe the selected microphone");
        return;
    };
    let Ok(recognition) = Reflect::construct(&ctor, &Array::new()) else {
        stop_media_stream(&stream);
        set_status(m, "could not start voice transcription");
        return;
    };
    let _ = Reflect::set(
        &recognition,
        &JsValue::from_str("lang"),
        &JsValue::from_str("en-US"),
    );
    let _ = Reflect::set(
        &recognition,
        &JsValue::from_str("interimResults"),
        &JsValue::TRUE,
    );
    // `onend` fires after every recognition session, including errors and
    // silence timeouts. Keep explicit outcome state so it never masquerades as
    // a successful transcription (the previous misleading toast).
    let received_transcript = RwSignal::new(false);
    let recognition_error = RwSignal::new(None::<String>);
    let m_result = m.clone();
    let received_result = received_transcript;
    let on_result = Closure::<dyn FnMut(JsValue)>::new(move |event| {
        let transcript = Reflect::get(&event, &JsValue::from_str("results"))
            .ok()
            .and_then(|results| Reflect::get(&results, &JsValue::from_f64(0.0)).ok())
            .and_then(|first| Reflect::get(&first, &JsValue::from_f64(0.0)).ok())
            .and_then(|result| Reflect::get(&result, &JsValue::from_str("transcript")).ok())
            .and_then(|text| text.as_string());
        if let Some(text) = transcript.filter(|text| !text.trim().is_empty()) {
            received_result.set(true);
            m_result.drafts.update(|drafts| {
                drafts.insert(list_id, text.trim().to_string());
            });
        }
    });
    let _ = Reflect::set(
        &recognition,
        &JsValue::from_str("onresult"),
        on_result.as_ref().unchecked_ref(),
    );
    on_result.forget();
    let error_state = recognition_error;
    let on_error = Closure::<dyn FnMut(JsValue)>::new(move |event| {
        let reason = Reflect::get(&event, &JsValue::from_str("error"))
            .ok()
            .and_then(|value| value.as_string())
            .unwrap_or_else(|| "unknown recognition error".into());
        error_state.set(Some(reason));
    });
    let _ = Reflect::set(
        &recognition,
        &JsValue::from_str("onerror"),
        on_error.as_ref().unchecked_ref(),
    );
    on_error.forget();
    let stream_on_end = stream.clone();
    let m_end = m.clone();
    let on_end = Closure::<dyn FnMut()>::new(move || {
        stop_media_stream(&stream_on_end);
        if let Some(error) = recognition_error.get_untracked() {
            set_status(m_end, format!("voice transcription failed: {error}"));
        } else if received_transcript.get_untracked() {
            set_status(m_end, "Voice transcription ready to send");
        } else {
            set_status(
                m_end,
                "No speech was transcribed from the selected microphone",
            );
        }
    });
    let _ = Reflect::set(
        &recognition,
        &JsValue::from_str("onend"),
        on_end.as_ref().unchecked_ref(),
    );
    on_end.forget();
    let track = browser_method(&stream, "getAudioTracks", &Array::new())
        .ok()
        .and_then(|tracks| Some(Array::from(&tracks).get(0)));
    let Some(track) = track else {
        stop_media_stream(&stream);
        set_status(m, "the selected microphone has no audio track");
        return;
    };
    // Passing the captured track is what preserves the user's explicit device
    // choice. Do not fall back to recognition.start() — that would silently use
    // the operating system default microphone instead.
    if browser_method(&recognition, "start", &Array::of1(&track)).is_err() {
        stop_media_stream(&stream);
        set_status(m, "this WebView cannot transcribe a selected microphone");
    } else {
        set_status(m, "Listening… speak your task title");
    }
}

/// Captures the user-selected input into a real audio attachment. Transcription
/// is deliberately a separate action: Web Speech cannot transcribe a saved
/// Blob, and starting it here previously made the UI claim it had a result when
/// the recording had only ended.
pub(super) async fn begin_recording(
    m: AppModel,
    device_id: String,
    recording: RwSignal<bool>,
    recorder_slot: RwSignal<Option<JsValue>>,
    recording_url: RwSignal<Option<String>>,
    recording_blob: RwSignal<Option<JsValue>>,
    recording_pcm: RwSignal<Option<String>>,
) {
    let Some(window) = web_sys::window() else {
        set_status(
            m,
            "voice recording is unavailable outside the desktop window",
        );
        return;
    };
    // Construct and resume this before the first await.  WebView2 only allows
    // an AudioContext to start from the click that began recording; creating it
    // after the microphone-permission promise resolves leaves it suspended.
    let pcm_context = Reflect::get(window.as_ref(), &JsValue::from_str("AudioContext"))
        .or_else(|_| Reflect::get(window.as_ref(), &JsValue::from_str("webkitAudioContext")))
        .ok()
        .and_then(|ctor| ctor.dyn_into::<Function>().ok())
        .and_then(|ctor| Reflect::construct(&ctor, &Array::new()).ok());
    if let Some(context) = pcm_context.as_ref() {
        let _ = browser_method(context, "resume", &Array::new());
    }
    let navigator = window.navigator();
    let Ok(media_devices) = Reflect::get(navigator.as_ref(), &JsValue::from_str("mediaDevices"))
    else {
        set_status(m, "microphone access is unavailable");
        return;
    };
    let audio = Object::new();
    let device = Object::new();
    let _ = Reflect::set(
        &device,
        &JsValue::from_str("exact"),
        &JsValue::from_str(&device_id),
    );
    let _ = Reflect::set(&audio, &JsValue::from_str("deviceId"), &device);
    let constraints = Object::new();
    let _ = Reflect::set(&constraints, &JsValue::from_str("audio"), &audio);
    let stream_promise = browser_method(&media_devices, "getUserMedia", &Array::of1(&constraints))
        .ok()
        .and_then(|value| value.dyn_into::<Promise>().ok());
    let stream = match stream_promise {
        Some(promise) => wasm_bindgen_futures::JsFuture::from(promise).await.ok(),
        None => None,
    };
    let Some(stream) = stream else {
        set_status(m, "could not start the selected microphone");
        return;
    };
    let Ok(ctor) = Reflect::get(window.as_ref(), &JsValue::from_str("MediaRecorder"))
        .and_then(|value| value.dyn_into::<Function>().map_err(Into::into))
    else {
        stop_media_stream(&stream);
        set_status(m, "this WebView cannot record audio");
        return;
    };
    let Ok(recorder) = Reflect::construct(&ctor, &Array::of1(&stream)) else {
        stop_media_stream(&stream);
        set_status(m, "could not create an audio recording");
        return;
    };
    let old_url = recording_url.get_untracked();
    if let Some(url) = old_url {
        let _ = web_sys::Url::revoke_object_url(&url);
    }
    recording_url.set(None);
    recording_blob.set(None);
    recording_pcm.set(None);
    let pcm_samples = RwSignal::new(Vec::<f32>::new());
    let pcm_sample_rate = RwSignal::new(0.0f64);
    let blob_slot = recording_blob;
    let url_slot = recording_url;
    let on_data = Closure::<dyn FnMut(JsValue)>::new(move |event| {
        let Some(blob) = Reflect::get(&event, &JsValue::from_str("data")).ok() else {
            return;
        };
        if Reflect::get(&blob, &JsValue::from_str("size"))
            .ok()
            .and_then(|size| size.as_f64())
            .unwrap_or(0.0)
            <= 0.0
        {
            return;
        }
        let Ok(blob_ref) = blob.clone().dyn_into::<web_sys::Blob>() else {
            return;
        };
        if let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob_ref) {
            blob_slot.set(Some(blob));
            url_slot.set(Some(url));
        }
    });
    let _ = Reflect::set(
        &recorder,
        &JsValue::from_str("ondataavailable"),
        on_data.as_ref().unchecked_ref(),
    );
    on_data.forget();
    // Capture PCM while recording. MediaRecorder remains responsible for the
    // playable preview, but native transcription no longer depends on decoding
    // that WebM preview back into PCM after recording stops.
    if let Some(context) = pcm_context {
        let source = browser_method(&context, "createMediaStreamSource", &Array::of1(&stream)).ok();
        let processor = browser_method(
            &context,
            "createScriptProcessor",
            &Array::of3(
                &JsValue::from_f64(4096.0),
                &JsValue::from_f64(1.0),
                &JsValue::from_f64(1.0),
            ),
        )
        .ok();
        let gain = browser_method(&context, "createGain", &Array::new()).ok();
        if let (Some(source), Some(processor), Some(gain)) = (source, processor, gain) {
            let sample_rate = Reflect::get(&context, &JsValue::from_str("sampleRate"))
                .ok()
                .and_then(|value| value.as_f64())
                .unwrap_or(48_000.0);
            pcm_sample_rate.set(sample_rate);
            let samples_on_audio = pcm_samples;
            let on_audio = Closure::<dyn FnMut(JsValue)>::new(move |event| {
                let Ok(input) = Reflect::get(&event, &JsValue::from_str("inputBuffer")) else {
                    return;
                };
                let Ok(channel) = browser_method(
                    &input,
                    "getChannelData",
                    &Array::of1(&JsValue::from_f64(0.0)),
                ) else {
                    return;
                };
                samples_on_audio
                    .update(|captured| captured.extend(Float32Array::new(&channel).to_vec()));
            });
            let _ = Reflect::set(
                &processor,
                &JsValue::from_str("onaudioprocess"),
                on_audio.as_ref().unchecked_ref(),
            );
            on_audio.forget();
            if let Ok(gain_value) = Reflect::get(&gain, &JsValue::from_str("gain")) {
                let _ = Reflect::set(
                    &gain_value,
                    &JsValue::from_str("value"),
                    &JsValue::from_f64(0.0),
                );
            }
            let _ = browser_method(&source, "connect", &Array::of1(&processor));
            let _ = browser_method(&processor, "connect", &Array::of1(&gain));
            let _ = browser_method(
                &gain,
                "connect",
                &Array::of1(
                    &Reflect::get(&context, &JsValue::from_str("destination"))
                        .unwrap_or(JsValue::NULL),
                ),
            );
            let _ = Reflect::set(
                &recorder,
                &JsValue::from_str("__taskitty_pcm_context"),
                &context,
            );
            let _ = Reflect::set(
                &recorder,
                &JsValue::from_str("__taskitty_pcm_processor"),
                &processor,
            );
        }
    }
    let stream_on_stop = stream.clone();
    let m_stop = m.clone();
    let recorder_on_stop = recorder.clone();
    let pcm_on_stop = recording_pcm;
    let on_stop = Closure::<dyn FnMut()>::new(move || {
        let has_pcm = if let Some(wav) = microphone_pcm_wav_base64(
            &pcm_samples.get_untracked(),
            pcm_sample_rate.get_untracked(),
        ) {
            pcm_on_stop.set(Some(wav));
            true
        } else {
            false
        };
        if let Ok(processor) = Reflect::get(
            &recorder_on_stop,
            &JsValue::from_str("__taskitty_pcm_processor"),
        ) {
            let _ = Reflect::set(
                &processor,
                &JsValue::from_str("onaudioprocess"),
                &JsValue::NULL,
            );
        }
        if let Ok(context) = Reflect::get(
            &recorder_on_stop,
            &JsValue::from_str("__taskitty_pcm_context"),
        ) {
            let _ = browser_method(&context, "close", &Array::new());
        }
        stop_media_stream(&stream_on_stop);
        recording.set(false);
        recorder_slot.set(None);
        set_status(
            m_stop,
            if has_pcm {
                "Audio recording attached — select Transcribe when ready"
            } else {
                "Microphone capture produced no PCM; record again (local transcription is unavailable for this clip)"
            },
        );
    });
    let _ = Reflect::set(
        &recorder,
        &JsValue::from_str("onstop"),
        on_stop.as_ref().unchecked_ref(),
    );
    on_stop.forget();
    if browser_method(&recorder, "start", &Array::new()).is_err() {
        stop_media_stream(&stream);
        set_status(m, "could not start audio recording");
        return;
    }
    recorder_slot.set(Some(recorder));
    recording.set(true);
    set_status(m, "Recording from selected microphone…");
}

#[cfg(test)]
mod voice_tests {
    use super::{microphone_pcm_wav_base64, voice_task_title, STANDARD};
    use base64::Engine as _;

    #[test]
    fn extracts_explicit_create_command_title() {
        assert_eq!(
            voice_task_title("Create a card called Buy milk."),
            "Buy milk"
        );
        assert_eq!(
            voice_task_title("add task 'Review roadmap'"),
            "Review roadmap"
        );
    }

    #[test]
    fn preserves_plain_dictation() {
        assert_eq!(voice_task_title("Buy milk"), "Buy milk");
    }

    #[test]
    fn direct_microphone_pcm_is_a_16khz_wav() {
        let wav = STANDARD
            .decode(microphone_pcm_wav_base64(&[0.0, 0.5, -0.5], 16_000.0).unwrap())
            .unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 1);
    }
}
