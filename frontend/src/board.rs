//! Kanban area: board header, list columns, task cards.
//!
//! Reactivity model: [`BoardArea`] has exactly one reactive block on
//! `m.board`; whenever the backend graph is reloaded everything below it is
//! rebuilt from fresh snapshots. Per-column typing drafts live in
//! `AppModel::drafts`, so rebuilding never wipes user input. The lists
//! container additionally carries one reactive block on `m.card_filter` /
//! `m.filter_panel_open`: a filter change rebuilds the columns (and panel)
//! from fresh snapshots, and [`ListView`] applies the active filter at build
//! time — cards keep their original positions so DnD targets stay valid.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use either_of::Either;
use js_sys::{Array, Float32Array, Function, Object, Promise, Reflect};
use leptos::prelude::*;
use lucide_leptos::{
    ArrowRightLeft, ListPlus, Route, Settings2, ArrowDownWideNarrow, ArrowUpNarrowWide, BookmarkPlus, BookmarkX, EyeOff, Milestone, Package,
    RotateCcw, Tag as TagIcon, UserRound, Check, Copy, Download, EllipsisVertical, Eye, FileText, GitMerge, ListX, MessageSquare, Mic,
    CalendarDays, Maximize, Minimize, Pause, Play, Plus, Search, Send, SlidersHorizontal,
    SquareCheckBig, Star, Tags, Trash2, Users, X,
};
use std::collections::HashMap;
use std::sync::Arc;
use taskitty_model::{Board, Tag, Task};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};

use crate::app::{
    confirm, confirm_task_deletion, event_target_value, focus_list, now_ms, refresh_board,
    refresh_boards, set_busy_status, set_error_status, set_status, stop_propagation, AppModel,
    PointerDrag, RenameTarget,
};

/// Opens the stable app-root surface context menu for a board or list column (task 6), anchored at the cursor. Board and list options used to be inline `<details>` in the header/column; they now render outside every keyed subtree, driven by [`AppModel::surface_context_menu`]. Exactly one context surface is visible: peers are swept before this opens, and a previously open surface overlay of its own is deliberately NOT swept so a Some→Some state change patches it in place instead of desyncing model/DOM.
///
/// Editable descendants deliberately keep the platform context menu. A board
/// or list owns the surrounding canvas, but an input, textarea, select, or
/// contenteditable descendant owns selection, spelling, paste, and clipboard
/// operations; opening Taskitty options there would be both surprising and
/// destructive to normal text editing.
pub fn open_surface_context_menu(
    m: AppModel,
    menu: crate::app::SurfaceContextMenu,
    ev: &web_sys::MouseEvent,
) {
    if context_target_is_editable(ev) {
        return;
    }
    ev.prevent_default();
    // Close any other open <details> context menu so exactly one is visible at a time (same rule as before). The surface overlay itself is excluded from the sweep and closed through model state below.
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        if let Ok(open) = document.query_selector_all(
            "details.dismiss-on-outside[open]:not(.task-context):not(.surface-context)",
        ) {
            for index in 0..open.length() {
                if let Some(el) = open
                    .item(index)
                    .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
                {
                    let _ = el.remove_attribute("open");
                }
            }
        }
    }
    // The card overlay is a model-driven sibling: close it through state so its DOM node unmounts cleanly.
    crate::app::close_task_context(m);
    m.surface_context_menu.set(Some(menu));
    let x = ev.client_x();
    let y = ev.client_y();
    // The overlay commits with this signal set (Leptos flushes before the next frame), so a rAF clamp finds it — same bottom-edge re-anchoring every other context menu gets.
    if let Some(window) = web_sys::window() {
        let frame_window = window.clone();
        let frame = Closure::once(move |_ts: f64| {
            let Some(document) = frame_window.document() else {
                return;
            };
            if let Ok(Some(menu)) = document.query_selector(".surface-context-overlay") {
                clamp_context_menu_to_viewport(&menu, x as f64, y as f64);
            }
        });
        let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
        frame.forget();
    }
    // A descendant handler already opened the right menu for this gesture (e.g. a list column's own contextmenu). Letting the event keep bubbling would run an ancestor handler whose peer sweep closes the menu in the same millisecond it was opened.
    ev.stop_propagation();
}

/// Returns true for an editable element or a descendant of one. `closest`
/// covers rich-text children as well as ordinary input/textarea targets.
fn context_target_is_editable(ev: &web_sys::MouseEvent) -> bool {
    ev.target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .and_then(|element| {
            element
                .closest("input, textarea, select, [contenteditable], [role='textbox']")
                .ok()
                .flatten()
        })
        .is_some()
}

/// The context popover is `position:fixed` and anchored to the cursor through CSS custom
/// properties. Right-clicking near the viewport's bottom edge would let a tall menu (e.g. one
/// carrying the task color section) extend past it, leaving its lower items unreachable. After
/// layout on the next frame — once the popover has its final height — re-anchor it upward so its
/// bottom edge stays 8px above the viewport's bottom edge.
fn clamp_context_menu_to_viewport(menu: &web_sys::Element, x: f64, y: f64) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let menu = menu.clone();
    // A once-closure that consumes itself when invoked.
    let frame_window = window.clone();
    let frame = Closure::once(move |_ts: f64| {
        let Ok(Some(popover)) = menu.query_selector(".context-popover") else {
            return;
        };
        // The popover is a plain `<div>`; HtmlElement carries the geometry accessors we need.
        let Ok(html) = popover.dyn_into::<web_sys::HtmlElement>() else {
            return;
        };
        let height = html.get_bounding_client_rect().height();
        let viewport_height = frame_window
            .inner_height()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if height <= 0.0 || viewport_height <= 16.0 {
            return;
        }
        let max_top = (viewport_height - height - 8.0).max(8.0);
        if y > max_top {
            let _ = menu.set_attribute(
                "style",
                &format!("--context-x:{x}px;--context-y:{max_top:.1}px"),
            );
        }
    });
    let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
    frame.forget();
}

/// Opens the stable app-root card context menu for this task (task 148). The menu renders
/// outside the keyed card subtree, so lazy list refetches/evictions that replace card DOM
/// nodes can no longer detach an open menu mid-interaction. Position is anchored to the
/// cursor via `--context-x/--context-y` like every other context menu; only one task menu
/// is ever open — a new call replaces the previous state and patches it in place.
pub fn open_task_context_menu(m: AppModel, task: Task, list_id: i64, ev: &web_sys::MouseEvent) {
    // Close board/list menus (DOM details). A previously open card overlay is deliberately
    // NOT swept here: its `open` attribute must stay intact so the Some→Some state change
    // patches it in place instead of desyncing model and DOM. The surface overlay is a
    // model-driven sibling too, so it closes through state below rather than an attribute sweep.
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        if let Ok(open) = document.query_selector_all(
            "details.dismiss-on-outside[open]:not(.task-context):not(.surface-context)",
        ) {
            for index in 0..open.length() {
                if let Some(el) = open
                    .item(index)
                    .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
                {
                    let _ = el.remove_attribute("open");
                }
            }
        }
    }
    crate::app::close_surface_context(m);
    let x = ev.client_x();
    let y = ev.client_y();
    m.task_context_menu.set(Some(crate::app::TaskContextMenu {
        task,
        list_id,
        x: x as f64,
        y: y as f64,
    }));
    // The overlay commits with this signal set (Leptos flushes before the next frame), so a
    // rAF clamp finds it — same bottom-edge re-anchoring every other context menu gets.
    if let Some(window) = web_sys::window() {
        let frame_window = window.clone();
        let frame = Closure::once(move |_ts: f64| {
            let Some(document) = frame_window.document() else {
                return;
            };
            if let Ok(Some(menu)) = document.query_selector(".task-context-overlay") {
                clamp_context_menu_to_viewport(&menu, x as f64, y as f64);
            }
        });
        let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
        frame.forget();
    }
}

const TASK_DRAG_TYPE: &str = "application/x-taskitty-task";
const LIST_DRAG_TYPE: &str = "application/x-taskitty-list";

/// Calls a browser API without binding the experimental speech-recognition
/// interfaces into web-sys. Chromium exposes those interfaces in WebView2,
/// while Firefox/Safari may omit them entirely.
fn browser_method(target: &JsValue, name: &str, args: &Array) -> Result<JsValue, String> {
    let method = Reflect::get(target, &JsValue::from_str(name))
        .map_err(|_| format!("{name} is unavailable"))?
        .dyn_into::<Function>()
        .map_err(|_| format!("{name} is unavailable"))?;
    method
        .apply(target, args)
        .map_err(|_| format!("{name} failed"))
}

fn stop_media_stream(stream: &JsValue) {
    let Ok(tracks) = browser_method(stream, "getTracks", &Array::new()) else {
        return;
    };
    for track in Array::from(&tracks).iter() {
        let _ = browser_method(&track, "stop", &Array::new());
    }
}

async fn recorded_blob_base64(blob: JsValue) -> Result<String, String> {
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
fn microphone_pcm_wav_base64(source: &[f32], source_rate: f64) -> Option<String> {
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
async fn voice_progress_delay() {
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

fn native_transcription_message(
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

fn voice_task_title(transcript: &str) -> String {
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

async fn speak_voice_confirmation(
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
async fn discover_microphones() -> Result<Vec<(String, String)>, String> {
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
async fn begin_dictation(m: AppModel, list_id: i64, device_id: String) {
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
async fn begin_recording(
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

/// Browser drag state is the durable source during a native drag.  Signals make
/// the UI reactive, but WebView can rebuild a source node while a drag is in
/// flight, so every drop also reads the `DataTransfer` payload.
fn drag_id(ev: &web_sys::DragEvent, mime: &str) -> Option<i64> {
    ev.data_transfer()?
        .get_data(mime)
        .ok()?
        .trim()
        .parse::<i64>()
        .ok()
}

fn dragged_task_id(ev: &web_sys::DragEvent, m: AppModel) -> Option<i64> {
    drag_id(ev, TASK_DRAG_TYPE).or_else(|| m.dragging_task.get_untracked())
}

fn dragged_list_id(ev: &web_sys::DragEvent, m: AppModel) -> Option<i64> {
    drag_id(ev, LIST_DRAG_TYPE).or_else(|| m.dragging_list.get_untracked())
}

fn has_task_or_list_drag(ev: &web_sys::DragEvent, m: AppModel) -> bool {
    dragged_task_id(ev, m).is_some() || dragged_list_id(ev, m).is_some()
}

fn element_id(element: &web_sys::Element, selector: &str, attr: &str) -> Option<i64> {
    element
        .closest(selector)
        .ok()
        .flatten()?
        .get_attribute(attr)?
        .parse()
        .ok()
}

fn pointer_target(x: i32, y: i32) -> Option<web_sys::Element> {
    web_sys::window()?
        .document()?
        .element_from_point(x as f32, y as f32)
}

/// How long a hovered sidebar board stays active after the pointer leaves its row, so a drag
/// can cross the gap onto the floating list picker without the overlay unmounting mid-approach.
const BOARD_HOVER_GRACE: std::time::Duration = std::time::Duration::from_millis(250);

/// Promotes a held pointer to a drag after a small threshold and scrolls the
/// board while it is near an edge. This replaces unreliable physical HTML5 DnD
/// initiation in WebView2 while retaining the same move flows on release.
pub fn pointer_drag_move(m: AppModel, x: i32, y: i32, primary_button_down: bool) {
    // A release outside the WebView does not dispatch pointerup to the app.
    // The first move back inside has no primary button held; discard every
    // pending pan/drag before it can use stale coordinates to scroll again.
    if !primary_button_down {
        if m.list_scroll_drag.get_untracked().is_some()
            || m.board_pan.get_untracked().is_some()
            || m.pointer_drag.get_untracked().is_some()
        {
            pointer_drag_cancel(m);
        }
        return;
    }
    if let Some((list_id, pointer_id, _last_y, grab_offset)) = m.list_scroll_drag.get_untracked() {
        m.list_scroll_drag
            .set(Some((list_id, pointer_id, y, grab_offset)));
        set_list_scroll_from_pointer(m, list_id, y, grab_offset, true);
        schedule_card_window_update(m);
        return;
    }
    if let Some((start_x, start_scroll_left, max_left)) = m.board_pan.get_untracked() {
        if let Some(viewport) = m.board_pan_viewport.get_untracked() {
            viewport.set_scroll_left((start_scroll_left - (x - start_x)).clamp(0, max_left));
        }
        return;
    }
    let Some((start_x, start_y)) = m.pointer_drag_origin.get_untracked() else {
        return;
    };
    let Some(kind) = m.pointer_drag.get_untracked() else {
        return;
    };
    if m.dragging_task.get_untracked().is_none()
        && m.dragging_list.get_untracked().is_none()
        && m.dragging_board.get_untracked().is_none()
        && (x - start_x).abs() + (y - start_y).abs() >= 8
    {
        match kind {
            PointerDrag::Task(id) => m.dragging_task.set(Some(id)),
            PointerDrag::List(id) => m.dragging_list.set(Some(id)),
            PointerDrag::Board(id) => m.dragging_board.set(Some(id)),
        }
    }
    if m.dragging_task.get_untracked().is_none()
        && m.dragging_list.get_untracked().is_none()
        && m.dragging_board.get_untracked().is_none()
    {
        return;
    }
    m.pointer_drag_position.set(Some((x, y)));
    if let Some(target) = pointer_target(x, y) {
        m.drag_hover_task
            .set(element_id(&target, ".card", "data-task-id"));
        m.drag_hover_list
            .set(element_id(&target, ".list", "data-list-id"));
        // While the pointer is over the cross-board list picker itself, keep the
        // hovered board sticky so the overlay stays open and can receive the drop.
        match element_id(&target, ".board-row", "data-board-id") {
            Some(board_id) => {
                m.drag_hover_match_at.set(now_ms());
                m.drag_hover_board.set(Some(board_id));
            }
            None if target
                .closest(".task-move-overlay")
                .ok()
                .flatten()
                .is_some() =>
            {
                m.drag_hover_match_at.set(now_ms());
            }
            // Grace period: keep the hovered board (and its overlay) briefly after the
            // pointer leaves the row so a drag can cross the gap onto the panel without
            // it unmounting mid-approach.
            None if m.drag_hover_board.get_untracked().is_some()
                && std::time::Duration::from_millis(
                    now_ms().saturating_sub(m.drag_hover_match_at.get_untracked()),
                ) <= BOARD_HOVER_GRACE => {}
            None => m.drag_hover_board.set(None),
        }
    }
    // Sidebar reordering has no horizontal viewport to edge-scroll; the sidebar
    // itself scrolls natively while the pointer stays inside it.
    if matches!(kind, PointerDrag::Board(_)) {
        return;
    }
    let Some(viewport) = current_lists_viewport() else {
        return;
    };
    let rect = viewport.get_bounding_client_rect();
    let edge = 96.0;
    if (x as f64) < rect.left() + edge {
        viewport.set_scroll_left((viewport.scroll_left() - 28).max(0));
    } else if (x as f64) > rect.right() - edge {
        let max_left = (viewport.scroll_width() - viewport.client_width()).max(0);
        viewport.set_scroll_left((viewport.scroll_left() + 28).min(max_left));
    }
}

pub fn pointer_drag_cancel(m: AppModel) {
    m.list_scroll_drag.set(None);
    m.active_list_scroll.set(None);
    m.pointer_drag.set(None);
    m.pointer_drag_origin.set(None);
    m.dragging_task.set(None);
    m.dragging_list.set(None);
    m.dragging_board.set(None);
    m.pointer_drag_position.set(None);
    m.drag_hover_task.set(None);
    m.drag_hover_list.set(None);
    m.drag_hover_board.set(None);
    m.board_pan.set(None);
    m.board_pan_viewport.set(None);
}

/// Start grab-to-pan only from empty board canvas. Card/list controls retain
/// their own pointer gestures and never accidentally pan the whole board.
fn begin_board_pan(m: AppModel, ev: &web_sys::PointerEvent) {
    if ev.button() != 0 {
        return;
    }
    let Some(target) = ev
        .target()
        .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };
    if target
        .closest(
            ".card, .list-drag-handle, .cards-scrollbar, input, button, summary, .context-menu",
        )
        .ok()
        .flatten()
        .is_some()
    {
        return;
    }
    let Some(viewport) = ev
        .current_target()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let max_left = (viewport.scroll_width() - viewport.client_width()).max(0);
    m.board_pan_viewport.set(Some(viewport.clone()));
    m.board_pan
        .set(Some((ev.client_x(), viewport.scroll_left(), max_left)));
}

/// A pointer-following label makes the operation legible before persistence
/// returns, rather than leaving the source card/list to fade in place.
pub fn DragGhost(m: AppModel) -> impl IntoView {
    move || {
        let Some((x, y)) = m.pointer_drag_position.get() else {
            return view! {}.into_any();
        };
        let label = if let Some(id) = m.dragging_task.get() {
            m.board
                .get()
                .and_then(|board| {
                    board
                        .lists
                        .into_iter()
                        .flat_map(|list| list.tasks)
                        .find(|task| task.id == id)
                        .map(|task| task.name)
                })
                .unwrap_or_else(|| "Moving task".to_string())
        } else if let Some(id) = m.dragging_list.get() {
            m.board
                .get()
                .and_then(|board| {
                    board
                        .lists
                        .into_iter()
                        .find(|list| list.id == id)
                        .map(|list| list.name)
                })
                .unwrap_or_else(|| "Moving list".to_string())
        } else if let Some(id) = m.dragging_board.get() {
            m.boards
                .get()
                .into_iter()
                .find(|board| board.id == id)
                .map(|board| board.name)
                .unwrap_or_else(|| "Moving board".to_string())
        } else {
            return view! {}.into_any();
        };
        let style = format!("left:{}px;top:{}px", x + 14, y + 14);
        view! { <div class="drag-ghost" style=style>{label}</div> }.into_any()
    }
}

/// Cross-board move flow for drops on the sidebar list picker overlay. The
/// destination board is not (necessarily) open, so both the sidebar summaries
/// and the currently open board are refreshed from the backend afterwards.
async fn cross_board_task_move(m: AppModel, task_id: i64, list_id: i64, board_id: Option<i64>) {
    m.dragging_task.set(None);
    match crate::ipc::move_task(task_id, list_id, None).await {
        Ok(()) => {
            let _ = refresh_boards(m.clone()).await; // card counts change on both boards
            refresh_board(m.clone()).await; // re-sync the open board's columns
            set_status(m, "Task moved to board");
            // Offer a "Go there…" jump to the card's new home (card 110). Set after
            // `set_status` because any fresh status clears a pending action.
            if let Some(board_id) = board_id {
                m.move_notice
                    .set(Some(crate::app::MoveNotice { board_id, list_id }));
            }
        }
        Err(e) => {
            let _ = refresh_boards(m.clone()).await;
            refresh_board(m).await;
            set_status(m, format!("could not move task: {e}"));
        }
    }
}

/// While a card is dragged over a sidebar board row, floats that board's lists
/// next to the row. Releasing on one of them moves the card into that list —
/// the cross-board counterpart of dropping a list header onto a board row.
pub fn TaskMoveOverlay(m: AppModel) -> impl IntoView {
    // `(board_id, lists)` fetched for the hovered board; `None` until first fetch.
    let fetched = RwSignal::new(None);
    create_effect(move |_| {
        if m.dragging_task.get().is_none() {
            // Drag ended: drop the cache so the next drag reads fresh layout data.
            if fetched.try_with(|f| f.is_some()).unwrap_or(false) {
                fetched.set(None);
            }
            return;
        }
        let Some(board_id) = m.drag_hover_board.get() else {
            return;
        };
        if fetched
            .try_with(|f| f.as_ref().is_some_and(|(b, _)| *b == board_id))
            .unwrap_or(false)
        {
            return; // already have this board's lists for the current drag
        }
        let m2 = m.clone();
        leptos::task::spawn_local(async move {
            match crate::ipc::board_lists(board_id).await {
                Ok(board) => {
                    // Apply only if the pointer still hovers this board mid-drag.
                    if m2.dragging_task.get_untracked().is_some()
                        && m2.drag_hover_board.get_untracked() == Some(board_id)
                    {
                        fetched.set(Some((board_id, board.lists)));
                    }
                }
                Err(_) => {} // transient failure: the overlay simply shows no rows yet
            }
        });
    });
    move || {
        let Some(board_id) = m.drag_hover_board.get() else {
            return view! {}.into_any();
        };
        if m.dragging_task.get().is_none() {
            return view! {}.into_any();
        }
        // Anchor the panel to the right of the hovered sidebar row so it never
        // sits under the pointer (which would break board-row hover hit-testing).
        let mut anchor: Option<(f64, f64)> = None;
        if let Some(nodes) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.query_selector_all(".boards .board-row").ok())
        {
            for index in 0..nodes.length() {
                let Some(node) = nodes.item(index) else {
                    continue;
                };
                let Ok(row) = node.dyn_into::<web_sys::Element>() else {
                    continue;
                };
                if row.get_attribute("data-board-id").as_deref() == Some(&board_id.to_string()) {
                    let rect = row.get_bounding_client_rect();
                    anchor = Some((rect.right(), rect.top()));
                    break;
                }
            }
        }
        let (right, top) = anchor.unwrap_or((240.0, 120.0));
        let list_count = fetched.with(|f| f.as_ref().map(|(_, lists)| lists.len()).unwrap_or(0));
        let est_height = (64.0 + list_count as f64 * 34.0).min(380.0);
        let inner_h = web_sys::window()
            .and_then(|w| w.inner_height().ok())
            .and_then(|v| v.as_f64())
            .unwrap_or(900.0);
        let left = (right + 10.0).max(8.0);
        let top = (top - 6.0).clamp(8.0, (inner_h - est_height - 8.0).max(8.0));
        let style = format!("left:{left}px;top:{top}px");
        let board_name = m
            .boards
            .get()
            .into_iter()
            .find(|b| b.id == board_id)
            .map(|b| b.name);
        view! {
            <div class="task-move-overlay" style=style data-board-id=board_id.to_string()>
                <span class="eyebrow">{"Move task to"}</span>
                <strong>{board_name.unwrap_or_else(|| format!("Board {board_id}"))}</strong>
                { move || if fetched.get().filter(|(b, _)| *b == board_id).is_none() {
                    view! { <span class="muted small task-move-loading">{"Loading lists…"}</span> }.into_any()
                } else {
                    let lists = fetched.get().and_then(|(b, lists)| (b == board_id).then_some(lists)).unwrap_or_default();
                    if lists.is_empty() {
                        view! { <span class="muted small task-move-loading">{"This board has no lists"}</span> }.into_any()
                    } else {
                        let rows = lists.into_iter().map(|l| {
                            let lid = l.id;
                            let name = if l.name.trim().is_empty() { format!("List {}", l.id) } else { l.name };
                            view! {
                                <button class="task-move-target" data-list-id=lid.to_string() type="button">
                                    <span>{name}</span>
                                    <span class="muted small">{format!("{} cards", l.task_total)}</span>
                                </button>
                            }.into_any()
                        }).collect::<Vec<_>>();
                        view! { {rows} }.into_any()
                    }
                }}
            </div>
        }.into_any()
    }
}

/// Persists a sidebar board reorder and refreshes the summaries.
async fn reorder_board_flow(m: AppModel, board_id: i64, before_board_id: Option<i64>) {
    match crate::ipc::move_board(board_id, before_board_id).await {
        Ok(()) => {
            let _ = refresh_boards(m.clone()).await;
            set_status(m, "Board moved");
        }
        Err(error) => set_status(m, format!("could not reorder board: {error}")),
    }
}

pub fn pointer_drag_finish(m: AppModel, x: i32, y: i32) {
    if m.list_scroll_drag.get_untracked().is_some() {
        pointer_drag_cancel(m);
        schedule_card_window_update(m);
        return;
    }
    let kind = m.pointer_drag.get_untracked();
    let moved = m.dragging_task.get_untracked().is_some()
        || m.dragging_list.get_untracked().is_some()
        || m.dragging_board.get_untracked().is_some();
    pointer_drag_cancel(m);
    if moved {
        m.suppress_card_click.set(true);
    }
    // A plain click (release under the 8px drag threshold) never became a drag:
    // skip the move flows entirely so it doesn't fire a no-op "move" that flashes
    // "Card moved"/"List moved". The card's own on:click then opens the editor.
    if !moved {
        return;
    }
    let (Some(kind), Some(target)) = (kind, pointer_target(x, y)) else {
        return;
    };
    match kind {
        PointerDrag::Task(task_id) => {
            // Cross-board move: the sidebar list picker overlay sits above every
            // column, so its rows are checked before regular `.list` targets. The
            // overlay root carries the destination board id (card 110 "Go there…").
            if let Some(list_id) = element_id(&target, ".task-move-target", "data-list-id") {
                let board_id = element_id(&target, ".task-move-overlay", "data-board-id");
                let m2 = m;
                leptos::task::spawn_local(async move {
                    cross_board_task_move(m2, task_id, list_id, board_id).await
                });
                return;
            }
            let Some(list_id) = element_id(&target, ".list", "data-list-id") else {
                return;
            };
            let before = element_id(&target, ".card", "data-task-position");
            let m2 = m;
            leptos::task::spawn_local(
                async move { move_task_flow(m2, task_id, list_id, before).await },
            );
        }
        PointerDrag::List(list_id) => {
            if let Some(board_id) = element_id(&target, ".board-row", "data-board-id") {
                let m2 = m;
                leptos::task::spawn_local(async move {
                    match crate::ipc::move_list_to_board(list_id, board_id).await {
                        Ok(()) => {
                            let _ = refresh_boards(m2.clone()).await;
                            refresh_board(m2.clone()).await;
                            set_status(m2.clone(), "List moved to board");
                            // The list keeps its id on the new board — offer a jump to it (card 110).
                            m2.move_notice
                                .set(Some(crate::app::MoveNotice { board_id, list_id }));
                        }
                        Err(error) => {
                            set_status(m2, format!("could not move list to board: {error}"))
                        }
                    }
                });
            } else if let Some(before_list_id) = element_id(&target, ".list", "data-list-id") {
                let m2 = m;
                leptos::task::spawn_local(async move {
                    move_list_flow(m2, list_id, Some(before_list_id)).await
                });
            } else if target.closest(".lists").ok().flatten().is_some() {
                let m2 = m;
                leptos::task::spawn_local(async move { move_list_flow(m2, list_id, None).await });
            }
        }
        PointerDrag::Board(board_id) => {
            // Reorder sidebar rows: dropping on a row inserts before/after it by the
            // pointer's vertical position; empty sidebar space appends to the end.
            if let Some(row) = target.closest(".board-row").ok().flatten() {
                let Some(target_board_id) = row
                    .get_attribute("data-board-id")
                    .and_then(|v| v.parse::<i64>().ok())
                else {
                    return;
                };
                if target_board_id != board_id {
                    let rect = row.get_bounding_client_rect();
                    let insert_before = (y as f64) < (rect.top() + rect.bottom()) / 2.0;
                    // After needs the successor's id in the current sidebar order.
                    let boards = m.boards.get_untracked();
                    let before: Option<i64> = if insert_before {
                        Some(target_board_id)
                    } else {
                        boards
                            .iter()
                            .position(|b| b.id == target_board_id)
                            .and_then(|i2| boards.get(i2 + 1))
                            .map(|b| b.id)
                    };
                    let m2 = m;
                    leptos::task::spawn_local(async move {
                        reorder_board_flow(m2, board_id, before).await
                    });
                }
            } else if target
                .closest(".boards, .new-board")
                .ok()
                .flatten()
                .is_some()
            {
                // `.new-board` sits directly under the scroller and overlaps its lower
                // edge when rows overflow — dropping there means "end of the list".
                let m2 = m;
                leptos::task::spawn_local(
                    async move { reorder_board_flow(m2, board_id, None).await },
                );
            }
        }
    }
}

/// The live `.lists` scroller of the open board, if one is rendered right now.
pub(crate) fn current_lists_viewport() -> Option<web_sys::HtmlElement> {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(".lists").ok().flatten())
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
}

/// Centers the given list column in the board's horizontal viewport (the
/// "Go there…" action of a card-move notification). Returns false when the
/// scroller or the list shell is not mounted yet — callers retry on a timer.
pub fn center_on_list(list_id: i64) -> bool {
    let Some(viewport) = current_lists_viewport() else {
        return false;
    };
    let selector = format!(".list[data-list-id=\"{list_id}\"]");
    let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(&selector).ok().flatten())
    else {
        return false;
    };
    // The list's position in the scroller's content coordinates, minus a shift
    // that centers it. Browsers clamp `scrollLeft` to the max scrollable value.
    let el_rect = el.get_bounding_client_rect();
    let vp_rect = viewport.get_bounding_client_rect();
    let current_left = viewport.scroll_left() as f64;
    let list_content_left = current_left + (el_rect.left() - vp_rect.left());
    // Centering means scrollLeft = content_left - (scroller_w/2 - col_w/2): the
    // column's left edge must sit half a scroller-width minus half its own width
    // to the LEFT of where it currently sits in content coordinates.
    let center_shift = (((viewport.client_width() / 2) as f64) - el_rect.width() / 2.0).max(0.0);
    viewport.set_scroll_left((list_content_left - center_shift).max(0.0) as i32);
    true
}

/// Extracts all image files from a paste event's clipboard data, in clipboard
/// order (card 89: pasting an image into the editor or a quick-add input; card
/// 122: a multi-image paste returns every file instead of just the first).
pub fn pasted_image_files(ev: &web_sys::ClipboardEvent) -> Vec<web_sys::File> {
    let Some(files) = ev.clipboard_data().and_then(|dt| dt.files()) else {
        return Vec::new();
    };
    (0..files.length())
        .filter_map(|i| files.item(i))
        .filter(|file| file.type_().starts_with("image/"))
        .collect()
}

/// Recompute columns intersecting the board scroller plus one-column-like
/// overscan on each side. This is intentionally scroll-event based instead of
/// one observer per card: it keeps only a tiny amount of wasm/DOM state while
/// also letting the app release the actual cached task rows.
fn update_visible_lists(m: AppModel, viewport: &web_sys::HtmlElement) {
    // A lazy-load rebuild can replace the scroller between when this settle was
    // scheduled and now. Detached geometry reads as all zeros and would mark
    // every column visible (loading the whole board), so re-resolve against the
    // live document before measuring anything.
    let live = if viewport.is_connected() {
        Some(viewport.clone())
    } else {
        current_lists_viewport()
    };
    let Some(viewport) = live else { return };
    let viewport_rect = viewport.get_bounding_client_rect();
    let left = viewport_rect.left() - 260.0;
    let right = viewport_rect.right() + 260.0;
    let mut ids = Vec::new();
    if let Ok(nodes) = viewport.query_selector_all(".list") {
        for index in 0..nodes.length() {
            let Some(node) = nodes.item(index) else {
                continue;
            };
            let Ok(element) = node.dyn_into::<web_sys::Element>() else {
                continue;
            };
            let rect = element.get_bounding_client_rect();
            if rect.right() >= left && rect.left() <= right {
                if let Some(id) = element
                    .get_attribute("data-list-id")
                    .and_then(|id| id.parse().ok())
                {
                    ids.push(id);
                }
            }
        }
    }
    // A transient DOM rebuild can briefly leave the scroller without children.
    // Keep the current cache in that frame instead of falsely treating every
    // column as off-screen.
    if ids.is_empty() {
        return;
    }
    crate::app::set_visible_lists(m, ids);
}

/// Debounce the expensive lazy-column transition until horizontal scrolling
/// settles. `set_visible_lists` can evict task vectors, rebuild the board DOM,
/// and start page requests; doing that synchronously inside `scroll` made wide
/// boards hitch once per crossed column.
fn schedule_visible_lists_update(m: AppModel, viewport: web_sys::HtmlElement) {
    m.visible_lists_scroll_gen
        .update(|generation| *generation = generation.wrapping_add(1));
    if m.visible_lists_timer_pending.get_untracked() {
        return;
    }
    m.visible_lists_timer_pending.set(true);
    schedule_visible_lists_settle(m, viewport, m.visible_lists_scroll_gen.get_untracked());
}

fn schedule_visible_lists_settle(m: AppModel, viewport: web_sys::HtmlElement, generation: u32) {
    let Some(window) = web_sys::window() else {
        m.visible_lists_timer_pending.set(false);
        update_visible_lists(m, &viewport);
        return;
    };
    let callback_viewport = viewport.clone();
    let callback = Closure::once_into_js(move || {
        let current_generation = m.visible_lists_scroll_gen.get_untracked();
        if current_generation == generation {
            m.visible_lists_timer_pending.set(false);
            update_visible_lists(m, &callback_viewport);
        } else {
            schedule_visible_lists_settle(m, callback_viewport, current_generation);
        }
    });
    if window
        .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 110)
        .is_err()
    {
        m.visible_lists_timer_pending.set(false);
        update_visible_lists(m, &viewport);
    }
}

/// Re-runs the parked-column visibility check after something other than
/// horizontal scrolling changed what is on screen: a window resize / maximize /
/// snap / restore, or any lazy-load rebuild of `.lists`.
///
/// Runs one frame later against the live scroller (an element handle captured
/// during a Leptos re-render may be replaced before it could be measured) and
/// restores the board's last horizontal offset, which the parity wrapper drops
/// every time it swaps in a fresh `.lists`. The existing settle debounce keeps
/// rapid triggers from rebuilding mid-motion.
pub fn schedule_board_viewport_recompute(m: AppModel) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        let Some(viewport) = current_lists_viewport() else {
            return;
        };
        if let Some(board_id) = m.board.get_untracked().map(|b| b.id) {
            if let Some(saved) = m
                .board_scroll_positions
                .get_untracked()
                .get(&board_id)
                .copied()
            {
                let max_left = viewport
                    .scroll_width()
                    .saturating_sub(viewport.client_width());
                let target = saved.clamp(0, max_left);
                if viewport.scroll_left() != target {
                    viewport.set_scroll_left(target);
                }
            }
        }
        // Each column's scroller was replaced too: restore its vertical offset (clamped to the
        // new content), then let the windowed-card pass recompute mounted ranges against it.
        for (list_id, top) in m.list_scroll_positions.get_untracked().iter() {
            if let Some(scroller) = current_cards_scroller(*list_id).filter(|s| s.is_connected()) {
                let max_top = scroller
                    .scroll_height()
                    .saturating_sub(scroller.client_height());
                let target = if list_pinned(&m, *list_id) { max_top } else { (*top as i32).clamp(0, max_top) };
                if scroller.scroll_top() != target {
                    scroller.set_scroll_top(target);
                }
            }
        }
        schedule_visible_lists_update(m, viewport.clone());
        schedule_card_window_update(m);
    });
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

/// Restores one stable list scroller after its resident data window changes.
/// The element itself is keyed and remains mounted; setting only `scrollTop`
/// on the next frame preserves the user's logical position without moving DOM
/// focus or fighting an active pointer event with a full-board restore.
pub fn schedule_list_scroll_restore(m: AppModel, list_id: i64) {
    // Capture now, before reactive row replacement can produce a geometry-
    // generated scroll event and mutate the remembered position.
    let saved = m
        .list_scroll_positions
        .get_untracked()
        .get(&list_id)
        .copied();
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        let Some(scroller) =
            current_cards_scroller(list_id).filter(|element| element.is_connected())
        else {
            return;
        };
        if let Some((drag_list, _pointer_id, pointer_y, grab_offset)) = m
            .list_scroll_drag
            .get_untracked()
            .filter(|(drag_list, _, _, _)| *drag_list == list_id)
        {
            set_list_scroll_from_pointer(m, drag_list, pointer_y, grab_offset, false);
        } else if let Some(progress) = m
            .list_scroll_progress
            .get_untracked()
            .get(&list_id)
            .copied()
        {
            set_list_scroll_from_progress(m, list_id, progress, false);
        } else if let Some(saved) = saved {
            let max_top = scroller
                .scroll_height()
                .saturating_sub(scroller.client_height());
            let target = if list_pinned(&m, list_id) { max_top } else { (saved as i32).clamp(0, max_top) };
            if scroller.scroll_top() != target {
                scroller.set_scroll_top(target);
            }
        }
        schedule_card_window_update(m);
    });
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

// ---------------------------------------------------------------------------
// Windowed card rendering (per-column virtual scroll)
//
// A column's *data* stays resident in RAM once paged in; its *DOM* does not. Each visible
// `.cards` scroller mounts only the rows near its viewport and replaces everything else with
// spacer divs sized from measured (or estimated) card heights, so the scrollbar always spans
// what the full list would occupy — including unloaded regions, whose space is kept by
// an estimate. A deep scrollbar jump replaces the bounded resident page directly instead of
// walking every preceding page; nearby scrolling appends one adjacent page.
// Rows far from every viewport are still released from RAM by the existing list-level eviction.
// ---------------------------------------------------------------------------

/// Fallback outer card height in px (including the column gap) until a row is measured.
/// Default card footprint before measurement: the standard compact task card
/// is ~126px tall plus the column's 8px gap. The old 64px estimate was roughly
/// half the real geometry and displaced deep pages by hundreds of pixels.
const CARD_EST_HEIGHT: f32 = 134.0;
/// Vertical overscan around the `.cards` viewport when deciding which rows to mount (px).
const CARD_WINDOW_OVERSCAN: f32 = 360.0;
/// Start fetching the next database page while this much content still remains
/// below the viewport. This deliberately exceeds one screen so a normal wheel
/// or thumb drag never has to wait for the final rendered card to disappear.
const CARD_PREFETCH_AHEAD: f32 = CARD_WINDOW_OVERSCAN * 2.0;
/// The unloaded tail stays virtual, but this many card-shaped previews may be
/// mounted around the live viewport. Keeping this bounded is important for
/// very large lists: the visual affordance must not recreate the memory issue
/// virtualization solved.
const CARD_TAIL_PREVIEW_MAX_ROWS: usize = 12;
/// `.cards { gap }` in px — folded into measured outer heights so spacer sums stay exact.
const CARD_GAP_PX: f32 = 8.0;

/// Pure window math: the half-open index range over *visible* resident rows whose estimated offset
/// band intersects `[scroll_top - overscan, scroll_top + view_h + overscan]`. Rows hidden by the
/// active filter occupy no space at all and are excluded upstream (`heights` holds visible rows
/// only); unmounted rows become spacers. Empty when nothing intersects. Shared with the report
/// roadmap lanes (see `crate::report::RoadmapView`).
pub(crate) fn compute_card_window(
    heights: &[f32],
    scroll_top: f32,
    view_h: f32,
    overscan_px: Option<f32>, // if None, use CARD_WINDOW_OVERSCAN (360px); for focused mode pass `Some(view_h * 0.5)` to fill the viewport more
) -> std::ops::Range<usize> {
    let overscan = overscan_px.unwrap_or(CARD_WINDOW_OVERSCAN);
    let top = (scroll_top - overscan).max(0.0);
    let bottom = scroll_top + view_h + overscan;
    let mut offset = 0.0f32;
    let mut start: Option<usize> = None;
    let mut end = 0usize;
    for (i, h) in heights.iter().enumerate() {
        let row_end = offset + *h;
        if start.is_none() && row_end > top {
            start = Some(i);
        }
        if offset < bottom {
            end = i + 1;
        }
        offset = row_end;
    }
    start.unwrap_or(0)..end
}

/// Number of grid tracks in a computed `grid-template-columns` value. Non-grid containers report
/// `"none"` (or an empty string) — both fall back to one column.
fn grid_column_count(template: &str) -> usize {
    template
        .split_whitespace()
        .filter(|token| !token.is_empty() && *token != "none")
        .count()
        .max(1)
}

/// This web-sys version does not bind `CSSStyleMap`/`Element::computed_style_map()`, so reach the
/// browser global directly to read computed styles. (On non-wasm targets wasm-bindgen generates a
/// stub; host unit tests never call this.)
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = getComputedStyle)]
    fn get_computed_style(el: web_sys::Element) -> wasm_bindgen::JsValue;
}

/// How many columns the `.cards` scroller of list `list_id` renders right now. Focused lists lay
/// tasks out as a responsive grid (main.css: `repeat(auto-fit, minmax(min(280px, 100%), 1fr))`,
/// collapsing to one column at ≤720px), so each task only advances the scroll by its card height
/// divided by the column count; multi-column mode keeps one task per row. Reading the computed
/// style keeps this exact for every breakpoint without duplicating CSS constants.
fn focused_grid_columns(m: &AppModel, list_id: i64) -> usize {
    if m.focused_list.get_untracked() != Some(list_id) {
        return 1;
    }
    let Some(scroller) = current_cards_scroller(list_id).filter(|s| s.is_connected()) else {
        return 1;
    };
    // Safe: `getComputedStyle` is a standard browser global called with a live element.
    let style = unsafe { get_computed_style(scroller.clone().into()) };
    let Ok(value) = js_sys::Reflect::get(&style, &"gridTemplateColumns".into()) else {
        return 1;
    };
    grid_column_count(&value.as_string().unwrap_or_default())
}

/// Per-task vertical space (px) for list `list_id` in the current layout: the estimate divided by
/// the focused grid's column count. This is what one task actually consumes of scroll height, and
/// it drives windowing/spacer math so virtualization stays aligned with the rendered grid.
fn card_est_height(m: &AppModel, list_id: i64) -> f32 {
    list_card_est(m, list_id) / focused_grid_columns(m, list_id) as f32
}

/// Footprint (px, one column) reserved for an unmeasured or unloaded card of
/// `list_id`: the list's learned average once a few cards are measured, else
/// [`CARD_EST_HEIGHT`]. Untracked — for scroll/window passes.
fn list_card_est(m: &AppModel, list_id: i64) -> f32 {
    m.card_est.with_untracked(|est| est.get(&list_id).copied()).unwrap_or(CARD_EST_HEIGHT)
}

/// Tracked variant for the reactive spacer views, so they resize when the
/// learned estimate settles.
fn list_card_est_tracked(m: &AppModel, list_id: i64) -> f32 {
    m.card_est.with(|est| est.get(&list_id).copied()).unwrap_or(CARD_EST_HEIGHT)
}

/// Minimum relative change before a list's learned estimate is replaced, so it
/// settles after the first measured screen instead of twitching every frame.
const CARD_EST_UPDATE_RATIO: f32 = 0.08;

/// Average of the measured heights, once at least three cards are measured.
fn learned_card_estimate(measured: &[f32]) -> Option<f32> {
    (measured.len() >= 3).then(|| measured.iter().sum::<f32>() / measured.len() as f32)
}

/// The live `.cards` scroller of list `list_id`, if one is rendered right now (re-resolved
/// against the document — a lazy-load rebuild can replace it between scheduling and run).
fn current_cards_scroller(list_id: i64) -> Option<web_sys::HtmlElement> {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| {
            d.query_selector(&format!(".list[data-list-id=\"{list_id}\"] > .cards"))
                .ok()
        })
        .flatten()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
}

/// Whether the next adjacent page should already be requested. A generous
/// look-ahead keeps cards continuous during normal scrolling without changing
/// the bounded resident-page policy.
fn should_prefetch_next_page(scroll_top: f32, view_h: f32, resident_end: f32) -> bool {
    scroll_top + view_h + CARD_PREFETCH_AHEAD >= resident_end
}

/// Upward twin of [`should_prefetch_next_page`].
fn should_prefetch_prev_page(scroll_top: f32, resident_start: f32) -> bool {
    scroll_top - CARD_PREFETCH_AHEAD <= resident_start
}

/// Bounded card-preview window inside an unloaded tail. The returned values
/// are `(leading spacer, preview row count, trailing spacer)` and always sum
/// to `tail_height`, preserving the scroll geometry while making the currently
/// visible unknown rows look like cards instead of blank space. `slot_h` is the
/// actual px one task reserves in the current layout (grid-aware: focused lists
/// divide by their column count).
fn tail_preview_window(
    tail_start: f32,
    tail_height: f32,
    scroll_top: f32,
    view_h: f32,
    slot_h: f32,
) -> (f32, usize, f32) {
    if tail_height <= 1.5 || slot_h <= 0.5 {
        return (0.0, 0, 0.0);
    }
    let tail_end = tail_start + tail_height;
    let preview_start = (scroll_top - CARD_WINDOW_OVERSCAN).clamp(tail_start, tail_end);
    let first_slot = ((preview_start - tail_start) / slot_h).floor().max(0.0) as usize;
    let available = (tail_height / slot_h).ceil().max(0.0) as usize;
    let remaining_slots = available.saturating_sub(first_slot);
    let coverage =
        (scroll_top + view_h + CARD_WINDOW_OVERSCAN - (tail_start + first_slot as f32 * slot_h))
            .max(slot_h);
    let preview_rows = (coverage / slot_h).ceil() as usize;
    let preview_rows = preview_rows
        .clamp(1, CARD_TAIL_PREVIEW_MAX_ROWS)
        .min(remaining_slots);
    // `available` rounds up, so near the end of the tail the slots can reach
    // past `tail_height` (by up to one slot). Never overshoot: shrink the
    // leading spacer first, then drop previews, so the three parts always sum
    // to exactly `tail_height` — an overshoot made the whole column shrink
    // (and the last cards jump) when the real page replaced the previews.
    let preview_rows = preview_rows.min((tail_height / slot_h).floor() as usize);
    let rows_h = preview_rows as f32 * slot_h;
    let leading = (first_slot as f32 * slot_h).min((tail_height - rows_h).max(0.0));
    (leading, preview_rows, (tail_height - leading - rows_h).max(0.0))
}

fn current_cards_scrollbar(list_id: i64) -> Option<web_sys::HtmlElement> {
    web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| {
            d.query_selector(&format!(
                ".list[data-list-id=\"{list_id}\"] > .cards-scrollbar"
            ))
            .ok()
        })
        .flatten()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
}

fn scroll_progress_for_pointer(
    pointer_y: f64,
    track_top: f64,
    grab_offset: f64,
    track_height: i32,
    thumb_height: i32,
) -> f32 {
    let travel = (track_height - thumb_height).max(1);
    let thumb_top = (pointer_y - track_top - grab_offset).clamp(0.0, travel as f64);
    (thumb_top / travel as f64) as f32
}

#[cfg(test)]
fn scroll_target_for_pointer(
    pointer_y: f64,
    track_top: f64,
    grab_offset: f64,
    track_height: i32,
    thumb_height: i32,
    max_scroll: i32,
) -> i32 {
    (scroll_progress_for_pointer(
        pointer_y,
        track_top,
        grab_offset,
        track_height,
        thumb_height,
    ) * max_scroll.max(0) as f32)
        .round() as i32
}

/// Card-index ("logical") coordinate → DOM pixels. Logically every card is
/// `slot` px tall, so the custom thumb moves evenly per card; `heights` holds
/// the real (or best-known) footprint of every card in the list (see
/// [`full_list_heights`]), which places the pixel exactly.
fn logical_to_actual_scroll(logical_y: f32, heights: &[f32], slot: f32) -> f32 {
    if heights.is_empty() || slot <= 0.0 {
        return logical_y;
    }
    let index = (logical_y / slot).max(0.0);
    let i = index.floor() as usize;
    if i >= heights.len() {
        return heights.iter().sum::<f32>() + (logical_y - heights.len() as f32 * slot);
    }
    heights[..i].iter().sum::<f32>() + heights[i] * (index - i as f32)
}

/// Inverse of [`logical_to_actual_scroll`]: DOM pixels → card-index coordinate.
/// This is the anchor retained across page swaps and height corrections.
fn actual_to_logical_scroll(actual_y: f32, heights: &[f32], slot: f32) -> f32 {
    if heights.is_empty() || slot <= 0.0 {
        return actual_y;
    }
    let mut top = 0.0;
    for (i, h) in heights.iter().enumerate() {
        if actual_y < top + *h {
            let fraction = ((actual_y - top) / h.max(1.0)).clamp(0.0, 1.0);
            return (i as f32 + fraction) * slot;
        }
        top += *h;
    }
    heights.len() as f32 * slot + (actual_y - top)
}

/// Best-known footprint of a card at full-list `index` that is not resident:
/// its position-cache height when it was measured before, else the estimate.
fn cached_or_est(cache: Option<&HashMap<usize, f32>>, index: usize, est: f32) -> f32 {
    cache.and_then(|c| c.get(&index).copied()).unwrap_or(est)
}

/// Total footprint (px, one column) of full-list indices `from..to` that are
/// not resident. Tracked: the spacer views re-render as the cache fills.
fn range_height_tracked(m: &AppModel, list_id: i64, from: usize, to: usize, est: f32) -> f32 {
    m.card_heights_by_pos.with(|all| {
        let cache = all.get(&list_id).map(|(_, c)| c);
        (from..to).map(|i| cached_or_est(cache, i, est)).sum()
    })
}

/// Footprint of every card in the list in scroll order (resident rows: measured
/// height; other rows: position cache or the learned estimate), divided by the
/// focused grid's column count. Untracked — for scroll/window passes.
fn full_list_heights(m: AppModel, list_id: i64) -> Vec<f32> {
    let cols = focused_grid_columns(&m, list_id) as f32;
    let est = list_card_est(&m, list_id);
    let Some(state) = m.list_state.with_untracked(|s| s.get(&list_id).cloned()) else {
        return Vec::new();
    };
    let total = state.total.max(0) as usize;
    m.board.with_untracked(|board| {
        m.card_heights.with_untracked(|by_id| {
            m.card_heights_by_pos.with_untracked(|by_pos| {
                let cache = by_pos.get(&list_id).map(|(_, c)| c);
                let resident: &[Task] = board
                    .as_ref()
                    .and_then(|b| b.lists.iter().find(|l| l.id == list_id))
                    .map(|l| l.tasks.as_slice())
                    .unwrap_or(&[]);
                (0..total.max(state.start + resident.len()))
                    .map(|i| {
                        let h = match i.checked_sub(state.start).and_then(|r| resident.get(r)) {
                            Some(task) => by_id.get(&task.id).copied().unwrap_or_else(|| cached_or_est(cache, i, est)),
                            None => cached_or_est(cache, i, est),
                        };
                        h / cols
                    })
                    .collect()
            })
        })
    })
}

fn logical_progress_from_actual(
    m: AppModel,
    list_id: i64,
    scroller: &web_sys::HtmlElement,
    actual_y: f32,
) -> f32 {
    let actual_max = (scroller.scroll_height() - scroller.client_height()).max(0) as f32;
    if m.card_filter.get_untracked().active_count() != 0 {
        return (actual_y / actual_max.max(1.0)).clamp(0.0, 1.0);
    }
    if !m.list_state.with_untracked(|states| states.contains_key(&list_id)) {
        return (actual_y / actual_max.max(1.0)).clamp(0.0, 1.0);
    }
    let slot = card_est_height(&m, list_id);
    let heights = full_list_heights(m, list_id);
    let logical_max = logical_scroll_max(actual_max, &heights, slot);
    let logical_y = actual_to_logical_scroll(actual_y, &heights, slot);
    (logical_y / logical_max.max(1.0)).clamp(0.0, 1.0)
}

/// Logical (card-index) coordinate of the scroller's real maximum. Anchoring
/// progress 1.0 to this — instead of `total × slot − viewport` — makes 0..1
/// span exactly 0..actual_max: otherwise, when the last cards are taller than
/// the average slot, the real bottom maps past 100% and every re-measure
/// restores "100%" to a pixel above the bottom, so the last cards keep jumping.
fn logical_scroll_max(actual_max: f32, heights: &[f32], slot: f32) -> f32 {
    actual_to_logical_scroll(actual_max.max(0.0), heights, slot)
}

/// Content can grow under a parked list without any scroll event (spacers
/// re-render after a scroller swap, images load), so every settled window pass
/// puts pinned lists back on their real bottom.
fn repin_parked_lists(m: AppModel) {
    if m.list_scroll_drag.get_untracked().is_some() {
        return;
    }
    for list_id in m.list_scroll_pinned.get_untracked() {
        if let Some(scroller) = current_cards_scroller(list_id).filter(|s| s.is_connected()) {
            let max_top = (scroller.scroll_height() - scroller.client_height()).max(0);
            if scroller.scroll_top() < max_top - 1 {
                scroller.set_scroll_top(max_top);
            }
        }
    }
}

/// Progress at or past this counts as "parked at the end" (see `list_scroll_pinned`).
const PINNED_PROGRESS: f32 = 0.9995;

fn list_pinned(m: &AppModel, list_id: i64) -> bool {
    m.list_scroll_pinned.with_untracked(|pinned| pinned.contains(&list_id))
}

fn set_list_pinned(m: &AppModel, list_id: i64, pinned: bool) {
    if list_pinned(m, list_id) != pinned {
        m.list_scroll_pinned.update(|set| {
            if pinned {
                set.insert(list_id);
            } else {
                set.remove(&list_id);
            }
        });
    }
}

fn set_list_scroll_from_progress(m: AppModel, list_id: i64, progress: f32, user_movement: bool) {
    let Some(scroller) = current_cards_scroller(list_id) else {
        return;
    };
    let progress = progress.clamp(0.0, 1.0);
    let actual_max = (scroller.scroll_height() - scroller.client_height()).max(0);
    // A list parked at the end stays pinned there however the content above or
    // the unloaded tail re-measures; the logical mapping can land a few hundred
    // pixels short while freshly loaded rows still differ from their estimate.
    // Only the reader's own movement (thumb, keys) sets or clears the pin.
    let pinned = if user_movement {
        set_list_pinned(&m, list_id, progress >= PINNED_PROGRESS);
        progress >= PINNED_PROGRESS
    } else {
        progress >= PINNED_PROGRESS || list_pinned(&m, list_id)
    };
    let progress = if pinned { 1.0 } else { progress };
    let next = if pinned {
        actual_max
    } else if m.card_filter.get_untracked().active_count() == 0 {
        m.list_state
            .get_untracked()
            .get(&list_id)
            .map(|_| {
                let slot = card_est_height(&m, list_id);
                let heights = full_list_heights(m, list_id);
                let logical_max = logical_scroll_max(actual_max as f32, &heights, slot);
                logical_to_actual_scroll(progress * logical_max, &heights, slot).round() as i32
            })
            .unwrap_or_else(|| (progress * actual_max as f32).round() as i32)
    } else {
        (progress * actual_max as f32).round() as i32
    }
    .clamp(0, actual_max);
    let moved = m
        .list_scroll_positions
        .get_untracked()
        .get(&list_id)
        .map_or(true, |previous| (*previous - next as f32).abs() > 1.0);
    m.list_scroll_progress.update(|positions| {
        positions.insert(list_id, progress);
    });
    m.list_scroll_positions.update(|positions| {
        positions.insert(list_id, next as f32);
    });
    if user_movement && moved {
        m.list_scroll_gen
            .update(|generation| *generation = generation.wrapping_add(1));
    }
    if scroller.scroll_top() != next {
        scroller.set_scroll_top(next);
    }
}

/// Convert a captured pointer position to normalized track progress using the
/// *current* DOM geometry. Virtual page replacement can change scrollHeight;
/// recomputing here keeps the held thumb and content aligned instead of using a
/// stale pixels-per-scroll ratio captured at mouse-down.
fn set_list_scroll_from_pointer(
    m: AppModel,
    list_id: i64,
    pointer_y: i32,
    grab_offset: i32,
    user_movement: bool,
) {
    let Some(track) = current_cards_scrollbar(list_id) else {
        return;
    };
    let thumb_height = track
        .query_selector(".cards-scrollbar-thumb")
        .ok()
        .flatten()
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
        .map(|thumb| thumb.client_height())
        .unwrap_or(28);
    let progress_target = scroll_progress_for_pointer(
        pointer_y as f64,
        track.get_bounding_client_rect().top(),
        grab_offset as f64,
        track.client_height(),
        thumb_height,
    );
    set_list_scroll_from_progress(m, list_id, progress_target, user_movement);
}

/// Start a vertical list scroll on a stable thumb that is not a child of the
/// virtualized card rows. Explicit pointer capture lets the user pause and
/// resume the same held gesture even when a lazy database page is applied.
fn begin_list_scroll_drag(m: AppModel, list_id: i64, ev: &web_sys::PointerEvent) {
    if ev.button() != 0 {
        return;
    }
    let Some(thumb) = ev
        .current_target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let Some(scroller) = current_cards_scroller(list_id) else {
        return;
    };
    let max_scroll = (scroller.scroll_height() - scroller.client_height()).max(0);
    if max_scroll == 0 {
        return;
    }

    let _ = thumb.set_pointer_capture(ev.pointer_id());
    let _ = scroller.focus();
    let start_top = scroller.scroll_top();
    let grab_offset = (ev.client_y() as f64 - thumb.get_bounding_client_rect().top())
        .round()
        .clamp(0.0, thumb.client_height() as f64) as i32;
    m.list_scroll_positions.update(|positions| {
        positions.insert(list_id, start_top as f32);
    });
    let progress = logical_progress_from_actual(m, list_id, &scroller, start_top as f32);
    m.list_scroll_progress.update(|positions| {
        positions.insert(list_id, progress);
    });
    m.list_scroll_drag
        .set(Some((list_id, ev.pointer_id(), ev.client_y(), grab_offset)));
    m.active_list_scroll.set(Some(list_id));
    ev.prevent_default();
    ev.stop_propagation();
}

/// Clicking the track repositions the thumb under the pointer and immediately
/// turns into the same captured drag, matching familiar native scrollbar UX.
fn begin_list_scroll_track_drag(m: AppModel, list_id: i64, ev: &web_sys::PointerEvent) {
    if ev.button() != 0 {
        return;
    }
    let Some(track) = ev
        .current_target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let Some(scroller) = current_cards_scroller(list_id) else {
        return;
    };
    let thumb_height = track
        .query_selector(".cards-scrollbar-thumb")
        .ok()
        .flatten()
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
        .map(|thumb| thumb.client_height())
        .unwrap_or(28);
    let max_scroll = (scroller.scroll_height() - scroller.client_height()).max(0);
    if max_scroll == 0 {
        return;
    }

    let grab_offset = thumb_height / 2;
    let _ = track.set_pointer_capture(ev.pointer_id());
    let _ = scroller.focus();
    m.list_scroll_drag
        .set(Some((list_id, ev.pointer_id(), ev.client_y(), grab_offset)));
    m.active_list_scroll.set(Some(list_id));
    set_list_scroll_from_pointer(m, list_id, ev.client_y(), grab_offset, true);
    schedule_card_window_update(m);
    ev.prevent_default();
    ev.stop_propagation();
}

/// Geometry for the stable vertical thumb. Signal reads intentionally make
/// this rerun after scrolling and after a lazy window changes the row space.
fn list_scrollbar_thumb_style(m: AppModel, list_id: i64) -> String {
    let _ = m.list_scroll_positions.get();
    let progress_by_list = m.list_scroll_progress.get();
    let _ = m.column_space.get();
    let _ = m.list_state.get();
    let drag = m.list_scroll_drag.get();
    let Some(scroller) = current_cards_scroller(list_id) else {
        return "display:none".into();
    };
    let Some(track_element) = current_cards_scrollbar(list_id) else {
        return "display:none".into();
    };
    let viewport = scroller.client_height().max(1) as f32;
    let actual_content = scroller.scroll_height().max(1) as f32;
    let content = if m.card_filter.get_untracked().active_count() == 0 {
        m.list_state
            .get_untracked()
            .get(&list_id)
            .map(|state| (state.total as f32 * card_est_height(&m, list_id)).max(viewport))
            .unwrap_or(actual_content)
    } else {
        actual_content
    };
    if content <= viewport + 1.0 {
        return "display:none".into();
    }
    let track = track_element.client_height().max(1) as f32;
    // A freshly mounted or collapsed list can report a 1px scrollbar track.
    // Keep the minimum thumb size within that track; `f32::clamp(28, 1)`
    // panics because its lower bound exceeds its upper bound.
    let thumb = (viewport / content * track).clamp(28.0_f32.min(track), track);
    let top = if let Some((_list, _pointer_id, pointer_y, grab_offset)) =
        drag.filter(|(drag_list, _, _, _)| *drag_list == list_id)
    {
        (pointer_y as f64 - track_element.get_bounding_client_rect().top() - grab_offset as f64)
            .clamp(0.0, (track - thumb) as f64) as f32
    } else {
        let progress = progress_by_list.get(&list_id).copied().unwrap_or_else(|| {
            (scroller.scroll_top() as f32 / (actual_content - viewport).max(1.0)).clamp(0.0, 1.0)
        });
        progress * (track - thumb)
    };
    format!("height:{thumb:.1}px;top:{top:.1}px")
}

fn keyboard_scroll_target(key: &str, current: i32, viewport: i32, max_scroll: i32) -> Option<i32> {
    let page = (viewport as f32 * 0.9).round() as i32;
    Some(
        match key {
            "PageDown" => current.saturating_add(page),
            "PageUp" => current.saturating_sub(page),
            "Home" => 0,
            "End" => max_scroll,
            _ => return None,
        }
        .clamp(0, max_scroll.max(0)),
    )
}

fn list_keyboard_scroll(m: AppModel, list_id: i64, ev: &web_sys::KeyboardEvent) {
    let direct_target = ev
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Node>().ok());
    let current_target = ev
        .current_target()
        .and_then(|target| target.dyn_into::<web_sys::Node>().ok());
    if !direct_target
        .zip(current_target)
        .is_some_and(|(target, current)| target.is_same_node(Some(&current)))
    {
        return;
    }
    let Some(scroller) = current_cards_scroller(list_id) else {
        return;
    };
    let max_scroll = (scroller.scroll_height() - scroller.client_height()).max(0);
    let Some(target) = keyboard_scroll_target(
        &ev.key(),
        scroller.scroll_top(),
        scroller.client_height(),
        max_scroll,
    ) else {
        return;
    };
    ev.prevent_default();
    ev.stop_propagation();
    let progress = logical_progress_from_actual(m, list_id, &scroller, target as f32);
    set_list_scroll_from_progress(m, list_id, progress, true);
    schedule_card_window_update(m);
}

/// Coalesce vertical window recomputes to at most one pass per frame. Per-column scroll events,
/// post-rebuild frames and cover arrivals all funnel through here (same settle pattern as the
/// horizontal column visibility); a superseded pass re-arms on the latest generation.
pub fn schedule_card_window_update(m: AppModel) {
    m.card_window_scroll_gen
        .update(|generation| *generation = generation.wrapping_add(1));
    if m.card_window_timer_pending.get_untracked() {
        return;
    } // an in-flight pass picks up the newer generation.
    m.card_window_timer_pending.set(true);
    card_window_pass(m, m.card_window_scroll_gen.get_untracked());
}

fn card_window_pass(m: AppModel, generation: u32) {
    let Some(window) = web_sys::window() else {
        m.card_window_timer_pending.set(false);
        recompute_card_windows(m);
        return;
    };
    let callback = Closure::once_into_js(move || {
        if m.card_window_scroll_gen.get_untracked() == generation {
            m.card_window_timer_pending.set(false);
            recompute_card_windows(m);
            // One frame later: measure the (possibly newly mounted) rows so spacer sums use exact heights.
            let Some(next) = web_sys::window() else {
                return;
            };
            let callback2 = Closure::once_into_js(move || {
                let material = measure_card_heights(m);
                repin_parked_lists(m);
                if material {
                    schedule_card_window_update(m);
                } // material change → one settle pass with exact sizes.
            });
            let _ = next.request_animation_frame(callback2.unchecked_ref());
        } else {
            card_window_pass(m, m.card_window_scroll_gen.get_untracked()); // superseded — chain to the latest generation.
        }
    });
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

#[derive(Clone, Copy)]
enum DeferredListLoad {
    Jump(usize),
    More,
    Prev,
}

/// Starts database paging after a short pause in real vertical scroll events.
/// The stable custom thumb retains pointer capture while rows change, so a held
/// gesture may pause for loading and then continue without requiring release.
fn schedule_list_load_after_scroll(m: AppModel, list_id: i64, action: DeferredListLoad) {
    let observed = m.list_scroll_gen.get_untracked();
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if m.list_scroll_gen.get_untracked() != observed {
            return; // the newest scroll recompute schedules the right page.
        }
        leptos::task::spawn_local(async move {
            match action {
                DeferredListLoad::Jump(start) => {
                    crate::app::jump_to_list_window(m, list_id, start).await
                }
                DeferredListLoad::More => crate::app::load_more(m, list_id).await,
                DeferredListLoad::Prev => crate::app::load_prev(m, list_id).await,
            }
        });
    });
    let _ =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 220);
}

/// Recompute every visible column's mounted-card window from live scroller geometry and cached/
/// measured heights, then either jump directly to a far-away page or append one page when the
/// viewport is close to the resident window's end.
/// Deliberately cheap — it runs on every scroll frame.
fn recompute_card_windows(m: AppModel) {
    let Some(board) = m.board.get_untracked() else {
        return;
    };
    let visible = m.visible_lists.get_untracked();
    if visible.is_empty() {
        return;
    } // nothing to window yet (open_board_lazy seeds this).
    let filter = m.card_filter.get_untracked();
    let now_iso = crate::app::now_utc();
    let heights_map = m.card_heights.get_untracked();
    let list_states = m.list_state.get_untracked();
    let mut next = m.card_windows.get_untracked(); // keep recent ranges for lists this pass skips.
    for list in &board.lists {
        if !visible.contains(&list.id) {
            continue;
        }
        let Some(scroller) = current_cards_scroller(list.id).filter(|s| s.is_connected()) else {
            continue;
        };
        let scroll_top = scroller.scroll_top() as f32;
        let view_h = scroller.client_height().max(1) as f32;
        let list_id = list.id;
        if list.tasks.is_empty() {
            if let Some(state) = list_states.get(&list_id) {
                if !state.loading && state.total > 0 && filter.active_count() == 0 {
                    // The unloaded tail reserves `est` px per task in the current layout (grid-aware).
                    let slot = card_est_height(&m, list_id);
                    let target = (actual_to_logical_scroll(scroll_top, &full_list_heights(m, list_id), slot) / slot)
                        .floor()
                        .max(0.0) as usize;
                    schedule_list_load_after_scroll(
                        m,
                        list_id,
                        DeferredListLoad::Jump(target.saturating_sub(8)),
                    );
                }
            }
            continue;
        }
        // Per-task scroll space in the current layout: focused lists render a K-column grid, so each task
        // only advances the scroller by its card height / K; multi-column mode keeps one task per row.
        let cols = focused_grid_columns(&m, list_id) as f32;
        let est = list_card_est(&m, list_id);
        let est_h = est / cols;
        // Heights of the *visible* resident rows only, in dense order — exactly the row space the keyed card
        // window and spacers index into (filtered-out rows occupy no space at all).
        let mut heights: Vec<f32> = Vec::with_capacity(list.tasks.len());
        for t in &list.tasks {
            if filter.matches(t, &now_iso) {
                heights.push(*heights_map.get(&t.id).unwrap_or(&est) / cols);
            }
        }
        let content_h: f32 = heights.iter().sum();
        if let Some(st) = list_states.get(&list_id) {
            // Global unloaded slots use a stable height. Recalculating them from
            // whichever real page just arrived changes thousands of spacer
            // pixels at once and makes the scrollbar visibly jump.
            let full = full_list_heights(m, list_id);
            let resident_start: f32 = full.iter().take(st.start).sum();
            let resident_end = resident_start + content_h;
            let local_scroll_top = (scroll_top - resident_start).max(0.0);
            // Focused lists get a larger overscan proportional to viewport height so the single visible
            // column fills more of the screen; multi-column mode keeps the conservative 360px default.
            let focused_overscan = if m.focused_list.get_untracked() == Some(list_id) {
                Some((view_h * 0.5).max(CARD_WINDOW_OVERSCAN))
            } else {
                None
            };
            next.insert(
                list_id,
                compute_card_window(&heights, local_scroll_top, view_h, focused_overscan),
            );

            // The scrollbar includes estimated space for unloaded rows. If its viewport has
            // moved beyond this resident page, fetch the page around the actual visible index
            // rather than sequentially loading everything before it.
            if !st.loading
                && filter.active_count() == 0
                && (scroll_top + view_h < resident_start || scroll_top > resident_end)
            {
                let logical_scroll = actual_to_logical_scroll(scroll_top, &full, est_h);
                let target = (logical_scroll / est_h).floor().max(0.0) as usize;
                let start = target.saturating_sub(8);
                schedule_list_load_after_scroll(m, list_id, DeferredListLoad::Jump(start));
                continue;
            }

            // Fetch well before the resident page ends. Under an active filter we only keep
            // auto-loading while some visible row exists, so a strict filter does not chew
            // through every page hunting for matches the user cannot see.
            let worth_loading = content_h > 0.0 || filter.active_count() == 0;
            // The same look-ahead upwards: a deep page fills in its predecessor
            // before the reader reaches the reserved (skeleton) prefix.
            if st.start > 0
                && !st.loading
                && filter.active_count() == 0
                && should_prefetch_prev_page(scroll_top, resident_start)
            {
                schedule_list_load_after_scroll(m, list_id, DeferredListLoad::Prev);
                continue;
            }
            if ((st.start + st.loaded) as i64) < st.total
                && !st.loading
                && worth_loading
                && should_prefetch_next_page(scroll_top, view_h, resident_end)
            {
                schedule_list_load_after_scroll(m, list_id, DeferredListLoad::More);
            }
        } else {
            // No list state yet (first arrival): use viewport-proportional sizing for focused lists.
            let focused_overscan = if m.focused_list.get_untracked() == Some(list_id) {
                Some((view_h * 0.5).max(CARD_WINDOW_OVERSCAN))
            } else {
                None
            };
            next.insert(list_id, compute_card_window(&heights, scroll_top, view_h, focused_overscan));
        }
    }
    if m.card_windows.get_untracked() != next {
        m.card_windows.set(next);
    }
}

/// Measure every rendered card's outer height (content + border + column gap) into
/// [`AppModel::card_heights`] — only mounted rows exist in the DOM, so unmounted ones keep their
/// estimate until they mount. Returns true when any height moved by more than a pixel; the caller
/// then runs one more window pass so ranges and spacers settle on exact sizes.
fn measure_card_heights(m: AppModel) -> bool {
    let Some(board) = m.board.get_untracked() else {
        return false;
    };
    let visible = m.visible_lists.get_untracked();
    if visible.is_empty() {
        return false;
    }
    let mut material = false;
    let mut changed_lists = Vec::new();
    // Geometry before this pass, per list: (full-list heights, slot, pinned to bottom).
    // Used to keep the card under the viewport top in place when heights change.
    let unfiltered = m.card_filter.with_untracked(|f| f.active_count() == 0);
    let mut before: HashMap<i64, (Vec<f32>, f32, bool)> = HashMap::new();
    for list in &board.lists {
        if list.tasks.is_empty() || !visible.contains(&list.id) {
            continue;
        }
        let Some(scroller) = current_cards_scroller(list.id).filter(|s| s.is_connected()) else {
            continue;
        };
        if unfiltered {
            let at_bottom = scroller.scroll_top() >= scroller.scroll_height() - scroller.client_height() - 1;
            before.insert(list.id, (full_list_heights(m, list.id), card_est_height(&m, list.id), at_bottom));
        }
        // Cards re-wrap when the column width changes, so cached heights of rows
        // that are not mounted right now would be stale: drop them and re-measure.
        let width = scroller.client_width();
        let measured_at = m.card_measure_width.with_untracked(|w| w.get(&list.id).copied());
        if measured_at != Some(width) {
            m.card_measure_width.update(|w| { w.insert(list.id, width); });
            if measured_at.is_some() {
                m.card_heights.update(|map| list.tasks.iter().for_each(|t| { map.remove(&t.id); }));
                m.card_heights_by_pos.update(|all| { all.remove(&list.id); });
                material = true;
                if !changed_lists.contains(&list.id) {
                    changed_lists.push(list.id);
                }
            }
        }
        let Ok(nodes) = scroller.query_selector_all(".card") else {
            continue;
        };
        for i in 0..nodes.length() {
            let Some(node) = nodes.item(i) else { continue };
            // Cards are plain `<div>`s; HtmlElement carries the geometry accessors we need.
            let Ok(el) = node.dyn_into::<web_sys::HtmlElement>() else {
                continue;
            };
            // Skeleton cards match `.card` but carry no task id — skip them.
            let Some(task_id) = el
                .get_attribute("data-task-id")
                .and_then(|id| id.parse().ok())
            else {
                continue;
            };
            // A date-group header row directly above the card belongs to its footprint (card 285).
            let head = el
                .previous_element_sibling()
                .filter(|prev| prev.class_list().contains("card-group-head"))
                .and_then(|prev| prev.dyn_into::<web_sys::HtmlElement>().ok())
                .map_or(0.0, |prev| prev.offset_height() as f32 + CARD_GAP_PX);
            let outer = el.offset_height() as f32 + CARD_GAP_PX + head;
            if m.card_heights
                .get_untracked()
                .get(&task_id)
                .is_some_and(|prev| (prev - outer).abs() <= 1.0)
            {
                continue;
            }
            material = true;
            if !changed_lists.contains(&list.id) {
                changed_lists.push(list.id);
            }
            m.card_heights.update(|map| {
                map.insert(task_id, outer);
            });
        }
    }
    // Learn each visible list's typical card footprint from everything measured
    // so far (not only this pass's changes — otherwise the estimate freezes at
    // whatever the first few cards suggested), so unmeasured and unloaded rows
    // reserve realistic space.
    let list_states = m.list_state.get_untracked();
    for list in board.lists.iter().filter(|l| visible.contains(&l.id)) {
        // Card 314: remember resident heights by full-list index so the space of
        // cards outside the resident page is exact once they have been seen. A
        // changed card count shifts positions, so that list's cache starts over.
        if let Some(st) = list_states.get(&list.id) {
            let resident: Vec<(usize, f32)> = m.card_heights.with_untracked(|map| {
                list.tasks.iter().enumerate().filter_map(|(i, t)| map.get(&t.id).map(|h| (st.start + i, *h))).collect()
            });
            let stale = m.card_heights_by_pos.with_untracked(|all| all.get(&list.id).is_some_and(|(total, _)| *total != st.total));
            let changed = stale || m.card_heights_by_pos.with_untracked(|all| {
                let cache = all.get(&list.id).map(|(_, c)| c);
                resident.iter().any(|(i, h)| cache.and_then(|c| c.get(i)).is_none_or(|old| (old - h).abs() > 1.0))
            });
            if changed {
                m.card_heights_by_pos.update(|all| {
                    let entry = all.entry(list.id).or_insert_with(|| (st.total, HashMap::new()));
                    if entry.0 != st.total {
                        *entry = (st.total, HashMap::new());
                    }
                    entry.1.extend(resident.iter().copied());
                });
            }
        }
        // Learn from every card measured in this list so far, across pages.
        let measured: Vec<f32> = m.card_heights_by_pos.with_untracked(|all| {
            all.get(&list.id).map(|(_, c)| c.values().copied().collect()).unwrap_or_default()
        });
        if let Some(avg) = learned_card_estimate(&measured) {
            let current = list_card_est(&m, list.id);
            if (avg - current).abs() / current > CARD_EST_UPDATE_RATIO {
                m.card_est.update(|est| { est.insert(list.id, avg); });
                material = true;
                if !changed_lists.contains(&list.id) {
                    changed_lists.push(list.id);
                }
            }
        }
    }
    // Keep the reader's place after heights change: the card under the viewport
    // top stays put (changes below it move nothing), a list pinned to the bottom
    // stays pinned. Filtered lists fall back to the progress-based restore.
    for list_id in changed_lists {
        match before.remove(&list_id) {
            Some((old_heights, old_slot, at_bottom)) => schedule_anchor_restore(m, list_id, old_heights, old_slot, at_bottom),
            None => schedule_list_scroll_restore(m, list_id),
        }
    }
    material
}

/// Re-anchors a list after a measure pass (next frame, once the spacers have
/// re-rendered). The current scroll offset is interpreted with the *old*
/// heights to find the card index under the viewport top, then mapped through
/// the new heights. Only a real difference is written, so a wheel's smooth
/// scroll animation is not interrupted when the change was below the viewport
/// (previously a progress-based restore re-placed the list on every
/// re-measure, and the last cards kept jumping while wheel-scrolling).
fn schedule_anchor_restore(m: AppModel, list_id: i64, old_heights: Vec<f32>, old_slot: f32, at_bottom: bool) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        let Some(scroller) = current_cards_scroller(list_id).filter(|s| s.is_connected()) else {
            return;
        };
        if m.list_scroll_drag.get_untracked().is_some_and(|(drag_list, ..)| drag_list == list_id) {
            schedule_list_scroll_restore(m, list_id); // a held thumb owns the position
            return;
        }
        let max = (scroller.scroll_height() - scroller.client_height()).max(0);
        let current = scroller.scroll_top();
        let target = if at_bottom || list_pinned(&m, list_id) {
            max
        } else {
            let new_heights = full_list_heights(m, list_id);
            let new_slot = card_est_height(&m, list_id);
            let index = actual_to_logical_scroll(current as f32, &old_heights, old_slot) / old_slot.max(1.0);
            logical_to_actual_scroll(index * new_slot, &new_heights, new_slot).round() as i32
        }
        .clamp(0, max);
        if (target - current).abs() >= 1 {
            scroller.set_scroll_top(target);
        }
        let actual = scroller.scroll_top() as f32;
        let progress = logical_progress_from_actual(m, list_id, &scroller, actual);
        m.list_scroll_positions.update(|positions| { positions.insert(list_id, actual); });
        m.list_scroll_progress.update(|positions| { positions.insert(list_id, progress); });
        schedule_card_window_update(m);
    });
    let _ = window.request_animation_frame(callback.unchecked_ref());
}

// ---------------------------------------------------------------------------
// Card filters ("Filter" button in the board header)
//
// The filter types and matching logic live in `taskitty_model::filter` so the
// GUI, the native Markdown export (IPC command / local API / CLI) all apply
// identical semantics. Re-exported here for existing call sites.
// ---------------------------------------------------------------------------

pub use taskitty_model::{CardFilter, DueMode, FilterSection, GroupField, GroupPeriod, GroupPreset, SearchFields};

fn filter_storage_key(board_id: i64) -> String {
    format!("taskitty.board-filter.{board_id}")
}

/// Per-board filter persistence is browser-local so it does not alter the
/// Unity-compatible SQLite schema.
pub fn load_saved_filter(board_id: i64) -> CardFilter {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| {
            storage
                .get_item(&filter_storage_key(board_id))
                .ok()
                .flatten()
        })
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

pub fn save_filter(board_id: i64, filter: &CardFilter) {
    if let (Some(window), Ok(json)) = (web_sys::window(), serde_json::to_string(filter)) {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(&filter_storage_key(board_id), &json);
        }
    }
}

pub fn clear_saved_filter(board_id: i64) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.remove_item(&filter_storage_key(board_id));
        }
    }
}

/// Main area to the right of the sidebar.
pub fn BoardArea(m: AppModel) -> impl IntoView {
    view! {
        <main class="board">
            // Header slot. The parity wrapper (div/section flip per `board_gen`) forces a fresh header DOM on
            // every data change — tachys keeps "static" children from stale snapshots when an opaque child is
            // rebuilt with the same erased type. Only the *header* lives here: it contains no scroller, so tearing
            // it down never interrupts an active drag/scroll gesture or steals the webview's focus target.
            {move || {
                let board = m.board.get();
                let generation = m.board_gen.get();
                // One frame after any render/rebuild: restore offsets (a list add/remove replaces column
                // scrollers) and re-run the parked-column visibility check. No-op while no board is open.
                if board.is_some() {
                    schedule_board_viewport_recompute(m);
                }
                match board {
                    None => Either::Left(view! {
                        <div class="empty empty-recovery">
                            <p>{move || {
                                let selected = m.selected.get();
                                if selected == 0 {
                                    "No board selected.".to_string()
                                } else if m.status.get().starts_with("failed to open board:") {
                                    m.status.get()
                                } else {
                                    format!("Board {selected} is loading.")
                                }
                            }}</p>
                            <button
                                class="btn primary"
                                class:hidden=move || m.selected.get() == 0
                                type="button"
                                on:click=move |_| {
                                    let m2 = m.clone();
                                    leptos::task::spawn_local(async move { refresh_board(m2).await });
                                }
                            >Retry loading</button>
                        </div>
                    }),
                    Some(board) if generation % 2 == 0 => Either::Right(Either::Left(view! {
                        <div class="board-snapshot">{board_header(m.clone(), board)}</div>
                    })),
                    Some(board) => Either::Right(Either::Right(view! {
                        <section class="board-snapshot">{board_header(m.clone(), board)}</section>
                    })),
                }
            }}
            // Column scroller slot. One stable `.lists` element per open board: re-renders diff it in place (same
            // concrete node type), so page appends, renames and evictions never replace this scroller — the webview
            // keeps its scroll/focus target through every load and an active scrollbar drag is not interrupted.
            {move || if m.board.get().is_some() {
                view! {
                    <div
                        class="lists"
                        on:contextmenu=move |ev| open_surface_context_menu(m, crate::app::SurfaceContextMenu::Board { x: ev.client_x() as f64, y: ev.client_y() as f64 }, &ev)
                        on:pointerdown=move |ev| begin_board_pan(m, &ev)
                        on:scroll=move |ev| {
                            if let Some(target) = ev.current_target() {
                                if let Some(viewport) = target.dyn_ref::<web_sys::HtmlElement>() {
                                    // Remember the offset per board; switching boards keeps this same element, so
                                    // `schedule_board_viewport_recompute` restores each board's own offset later.
                                    if let Some(board_id) = m.board.get_untracked().map(|b| b.id) {
                                        m.board_scroll_positions.update(|positions| { positions.insert(board_id, viewport.scroll_left()); });
                                    }
                                    schedule_visible_lists_update(m, viewport.clone());
                                }
                            }
                        }
                        on:dragover=move |ev| {
                            if has_task_or_list_drag(&ev, m) {
                                ev.prevent_default();
                                // Native drag events do not scroll an overflow container. Scroll the board
                                // viewport itself so moving across empty space reveals columns on either side.
                                if let Some(target) = ev.current_target() {
                                    if let Some(viewport) = target.dyn_ref::<web_sys::HtmlElement>() {
                                        let edge = 96.0;
                                        let step = 28;
                                        let rect = viewport.get_bounding_client_rect();
                                        let left = rect.left();
                                        let right = rect.right();
                                        if (ev.client_x() as f64) < left + edge {
                                            viewport.set_scroll_left((viewport.scroll_left() - step).max(0));
                                        } else if (ev.client_x() as f64) > right - edge {
                                            let max_left = (viewport.scroll_width() - viewport.client_width()).max(0);
                                            viewport.set_scroll_left((viewport.scroll_left() + step).min(max_left));
                                        }
                                    }
                                }
                            }
                        }
                        on:drop=move |ev| {
                            if let Some(src_id) = dragged_list_id(&ev, m) {
                                ev.prevent_default();
                                let m2 = m.clone();
                                leptos::task::spawn_local(async move { move_list_flow(m2, src_id, None).await });
                            }
                        }
                    >
                        {move || if m.board.get().is_some_and(|board| board.lists.is_empty()) {
                            EmptyBoardPreset(m, m.selected.get()).into_any()
                        } else { view! {}.into_any() }}
                        // One frame after any row-space change (page append, filter toggle, park/unpark): recompute
                        // mounted windows against the live scrollers and measure freshly mounted rows.
                        {move || { let _f = m.card_filter.get(); let _v = m.visible_lists.get(); let _s = m.column_space.get(); schedule_card_window_update(m); view! {} }}
                        <For each=move || column_list_keys(m.clone()) key=|id: &i64| *id children=move |lid: i64| ListView(m.clone(), lid) />
                        {move || if focused_list_id(m).is_none() { view! { <div class="list quick-new-list" aria-label="Add a new list">
                            {move || if m.quick_new_list_open.get() {
                                view! {
                                    {crate::reference_picker::reference_input(
                                        m,
                                        m.new_list_text.into(),
                                        Callback::new(move |v: String| m.new_list_text.set(v)),
                                        "quick-new-list-name".to_string(),
                                        "text quick-new-list-input",
                                        "New list name".to_string(),
                                        crate::reference_picker::PickerMode::EmojiOnly,
                                        crate::reference_picker::PickerHooks { on_keydown: Some(Callback::new(move |ev: web_sys::KeyboardEvent| {
                                        if ev.key() == "Escape" { m.quick_new_list_open.set(false); m.new_list_text.set(String::new()); }
                                        if ev.key() == "Enter" { let name = m.new_list_text.get_untracked().trim().to_string(); if !name.is_empty() { ev.prevent_default(); let m2 = m.clone(); m.quick_new_list_open.set(false); m.new_list_text.set(String::new()); let board_id = m.selected.get_untracked(); leptos::task::spawn_local(async move { add_list_flow(m2, board_id, name).await; }); } }
                                    })), ..Default::default() },
                                    )}
                                    <div class="quick-new-list-actions"><button class="btn primary" type="button" on:click=move |_| { let name = m.new_list_text.get_untracked().trim().to_string(); if name.is_empty() { return; } let m2 = m.clone(); m.quick_new_list_open.set(false); m.new_list_text.set(String::new()); let board_id = m.selected.get_untracked(); leptos::task::spawn_local(async move { add_list_flow(m2, board_id, name).await; }); }>
                                        "Create list"
                                    </button><button class="btn quiet" type="button" on:click=move |_| { m.quick_new_list_open.set(false); m.new_list_text.set(String::new()); }>
                                        "Cancel"
                                    </button></div>
                                }.into_any()
                            } else { view! { <button class="quick-new-list-button" type="button" on:click=move |_| { m.new_list_text.set("New List".into()); m.quick_new_list_open.set(true); if let Some(window) = web_sys::window() { let focus_window = window.clone(); let callback = Closure::once_into_js(move || { if let Some(document) = focus_window.document() { if let Ok(Some(input)) = document.query_selector(".quick-new-list-input") { if let Some(element) = input.dyn_ref::<web_sys::HtmlInputElement>() { let _ = element.focus(); let _ = element.select(); } } } }); let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0); } }><Plus size=18 />"New List"</button><p>"Create a list without leaving the board."</p> }.into_any() }}
                        </div> }.into_any() } else { view! {}.into_any() }}
                    </div>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
            {FocusedListFooter(m)}
            // Card multi-select action bar (card 123): floats above the lists while
            // select mode is active with at least one card selected.
            {move || if m.select_mode.get() && !m.selected_task_ids.get().is_empty() {
                let count = m.selected_task_ids.get().len();
                view! {
                    <div class="combine-bar">
                        <span class="combine-count">{format!("{count} selected")}</span>
                        <button type="button" on:click=move |_| { let m2 = m.clone(); leptos::task::spawn_local(async move { combine_tasks_flow(m2).await; }); }><GitMerge size={14} />{"Combine into one"}</button>
                        <button class="quiet" type="button" on:click=move |_| m.selected_task_ids.set(Vec::new())>{"Clear"}</button>
                    </div>
                }.into_any()
            } else { view! {}.into_any() }}
        </main>
    }
}

/// The board header (title, summary, action rows) — the parity-wrapped snapshot content of [`BoardArea`]. Rebuilt on
/// every `board_gen` bump; safe to rebuild freely because it contains no scroller.
fn board_header(m: AppModel, b: Board) -> impl IntoView {
    let bid = b.id;
    let description = b
        .description
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "Plan, prioritise, and ship the work that matters.".to_string());
    // Authoritative counts from per-list totals; resident cards may be only a prefix under lazy loading.
    let task_total: i64 = b.lists.iter().map(|list| list.task_total).sum();
    // Owned snapshots for the 'static reactive closures below (the `b` borrow
    // cannot escape into them); each closure moves its own copy.
    let panel_board = b.clone();
    // Evaluated once per header build (the snapshot is static here); kept out of the
    // reactive block below so that closure never captures the non-Copy `b` by value.
    let show_tag_preset = b.tags.is_empty();
    view! {
        <header class="board-header view-header" on:contextmenu=move |ev| open_surface_context_menu(m, crate::app::SurfaceContextMenu::Board { x: ev.client_x() as f64, y: ev.client_y() as f64 }, &ev)>
            <div class="board-title-block">
                <span class="eyebrow">"PROJECT BOARD"</span>
                <div class="board-title-row"><h2 title=b.name.clone()>{b.name.clone()}</h2><button class="star-btn" title="Favourite board" aria-label="Favourite board"><Star size=18 /></button>
                    <div class="board-summary vh-meta"><span>{format!("{} lists", b.lists.len())}</span><span>{format!("{task_total} tasks")}</span></div></div>
                <p>{description}</p>
            </div>
            // One toolbar row that never wraps: labels collapse to icons, then Select,
            // Workflow, Bulk and the new-list field move into the More menu (see header_tools).
            <div class="vh-tools board-toolbar" role="toolbar" aria-label="Board tools">
    {move || {
        // Per-call clone: the nested filter-panel closure captures this local
        // instead of moving the captured Board on every call.
        let panel_board = panel_board.clone();
        view! {
                <div class="filter-anchor">
                    <button
                        class="btn quiet tb-btn"
                        title="Card filters"
                        aria-label="Card filters"
                        type="button"
                        on:click=move |_| m.filter_panel_open.update(|open| *open = !*open)
                    ><SlidersHorizontal size=15 /><span class="tb-label">"Filter"</span>{move || {
                        let n = m.card_filter.get().active_count();
                        (n > 0).then(|| view! { <span class="filter-count" aria-label=format!("{n} active filters")>{n}</span> })
                    }}</button>
                    // Overlay popover: a transparent full-window backdrop closes on
                    // click, the panel itself floats above the lists (z-index below
                    // the editor overlay).
                    {move || {
                        if m.filter_panel_open.get() {
                            let panel = FilterPanel(m, panel_board.clone());
                            view! {
                                <div class="filter-backdrop" on:click=move |_| m.filter_panel_open.set(false) />
                                {panel}
                            }
                            .into_any()
                        } else {
                            view! {}.into_any()
                        }
                    }}
                </div>
        }.into_any()
    }}
                // Card multi-select toggle (card 123): while active, card clicks
                // select instead of opening the editor; the combine bar acts on them.
                <button
                    class="btn quiet tb-btn tb-ovf"
                    class:select-active=move || m.select_mode.get()
                    title="Select multiple cards to combine them into one"
                    aria-label="Select cards"
                    type="button"
                    on:click=move |_| toggle_select_mode(m)
                ><SquareCheckBig size={15} /><span class="tb-label">"Select"</span></button>
                <span class="tb-sep tb-ovf" aria-hidden="true"></span>
                {WorkflowRules(m, b.clone())}
                {BulkOperations(m, b.clone())}
                <span class="tb-sep tb-ovf" aria-hidden="true"></span>
                <div class="new-list tb-ovf">
                    {crate::reference_picker::reference_input(
                        m,
                        m.new_list_text.into(),
                        Callback::new(move |v: String| m.new_list_text.set(v)),
                        "board-new-list-name".to_string(),
                        "text",
                        "List name…".to_string(),
                        crate::reference_picker::PickerMode::EmojiOnly,
                        crate::reference_picker::PickerHooks {
                            on_keydown: Some(Callback::new(move |ev: web_sys::KeyboardEvent| if ev.key() == "Enter" { submit_header_new_list(m, bid); })),
                            ..Default::default()
                        },
                    )}
                    <button class="btn primary tb-btn" type="button" title="Add list" aria-label="Add list" on:click=move |_| submit_header_new_list(m, bid)><Plus size=15 /><span class="tb-label">"Add list"</span></button>
                </div>
                // Compact stand-in for the field: jumps to the "New list" column.
                <button class="btn primary tb-btn tb-ovf-show" type="button" title="New list" aria-label="New list" on:click=move |_| open_quick_new_list(m)><ListPlus size=16 /></button>
                {crate::header_tools::more_menu(view! {
                    {crate::header_tools::menu_item(view! { <SquareCheckBig size=16 /> }.into_any(), "Select cards", "Pick several cards to combine", "tb-ovf-item",
                        Some(view! { {move || m.select_mode.get().then(|| view! { <span class="tb-menu-check"><Check size=15 /></span> })} }.into_any()),
                        move |_| toggle_select_mode(m))}
                    {crate::header_tools::menu_item(view! { <Route size=16 /> }.into_any(), "Workflow routing", "Auto-move cards when their state changes", "tb-ovf-item", None,
                        |_| crate::header_tools::open_tool(".board-header .tb-workflow"))}
                    {crate::header_tools::menu_item(view! { <ArrowRightLeft size=16 /> }.into_any(), "Bulk list operations", "Move every task or hide lists", "tb-ovf-item", None,
                        |_| crate::header_tools::open_tool(".board-header .tb-bulk"))}
                    {crate::header_tools::menu_item(view! { <ListPlus size=16 /> }.into_any(), "New list", "Add a column at the end of the board", "tb-ovf-item", None,
                        move |_| open_quick_new_list(m))}
                    {if show_tag_preset { view! { <div class="tb-menu-extra">{TagPreset(m, bid)}</div> }.into_any() } else { view! {}.into_any() }}
                    <hr class="tb-menu-sep tb-ovf-item" />
                    {crate::header_tools::menu_item(view! { <Settings2 size=16 /> }.into_any(), "Board options", "Rename, colours, export and more", "", None,
                        move |ev| open_surface_context_menu(m, crate::app::SurfaceContextMenu::Board { x: ev.client_x() as f64, y: ev.client_y() as f64 }, &ev))}
                }.into_any(), true)}
            </div>
        </header>
    }
}

/// Duplicates a list next to the original and reloads the board (card 246).
async fn duplicate_list_flow(m: AppModel, list_id: i64) {
    set_busy_status(m, "Duplicating list…");
    match crate::ipc::copy_list(list_id).await {
        Ok(_) => {
            refresh_board(m).await;
            set_status(m, "List duplicated");
        }
        Err(e) => set_error_status(m, format!("could not duplicate list: {e}")),
    }
}

/// Duplicates the board and opens the copy (card 246).
async fn duplicate_board_flow(m: AppModel, board_id: i64) {
    set_busy_status(m, "Duplicating board…");
    match crate::ipc::copy_board(board_id).await {
        Ok(new_id) => {
            let _ = refresh_boards(m).await;
            // Same path as a sidebar click (saved filter, lazy load, view state).
            crate::app::select_board(m, new_id);
            set_status(m, "Board duplicated — now showing the copy");
        }
        Err(e) => set_error_status(m, format!("could not duplicate board: {e}")),
    }
}

/// Card multi-select toggle (card 123); leaving select mode drops the selection.
fn toggle_select_mode(m: AppModel) {
    m.select_mode.update(|open| *open = !*open);
    if !m.select_mode.get_untracked() {
        m.selected_task_ids.set(Vec::new());
    }
}

/// Adds a list from the header's "List name…" field.
fn submit_header_new_list(m: AppModel, board_id: i64) {
    let name = m.new_list_text.get_untracked().trim().to_string();
    if name.is_empty() {
        return;
    }
    m.new_list_text.set(String::new());
    leptos::task::spawn_local(async move { add_list_flow(m, board_id, name).await });
}

/// Compact header's "New list": opens the quick "New list" column at the end of
/// the board, scrolls it into view and focuses its name field.
fn open_quick_new_list(m: AppModel) {
    if focused_list_id(m).is_some() {
        set_status(m, "Leave the focused list to add a new list");
        return;
    }
    m.new_list_text.set("New List".into());
    m.quick_new_list_open.set(true);
    let Some(window) = web_sys::window() else {
        return;
    };
    let focus_window = window.clone();
    let callback = Closure::once_into_js(move || {
        if let Some(viewport) = current_lists_viewport() {
            viewport.set_scroll_left(viewport.scroll_width());
        }
        if let Some(input) = focus_window
            .document()
            .and_then(|d| d.query_selector(".quick-new-list-input").ok().flatten())
            .and_then(|el| el.dyn_into::<web_sys::HtmlInputElement>().ok())
        {
            let _ = input.focus();
            input.select();
        }
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
}

/// Board-local settings for the existing Unity auto-move rule columns.
fn WorkflowRules(m: AppModel, b: Board) -> impl IntoView {
    let done_enabled = RwSignal::new(b.move_card_on_mark_done);
    let doing_enabled = RwSignal::new(b.move_card_on_mark_doing);
    let hold_enabled = RwSignal::new(b.move_card_on_mark_on_hold);
    let fallback = b.lists.first().map(|list| list.id).unwrap_or_default();
    let done_target = RwSignal::new(if b.move_card_on_mark_done_to_list_id == 0 {
        fallback
    } else {
        b.move_card_on_mark_done_to_list_id
    });
    let doing_target = RwSignal::new(if b.move_card_on_mark_doing_to_list_id == 0 {
        fallback
    } else {
        b.move_card_on_mark_doing_to_list_id
    });
    let hold_target = RwSignal::new(if b.move_card_on_mark_on_hold_to_list_id == 0 {
        fallback
    } else {
        b.move_card_on_mark_on_hold_to_list_id
    });
    let choices = b.lists.clone();
    let board_id = b.id;
    view! {
        <details class="workflow-settings tb-tool tb-ovf tb-workflow" name="vh-tools" on:toggle=crate::header_tools::tool_toggled>
            <summary class="btn quiet tb-btn" title="Workflow routing" aria-label="Workflow routing"><Route size=15 /><span class="tb-label">"Workflow routing"</span></summary>
            <div class="workflow-popover tb-pop">
                <p class="muted">"Move a card into a selected list when its state is marked."</p>
                <div class="workflow-rule"><label><input type="checkbox" prop:checked=move || done_enabled.get() on:change=move |_| done_enabled.update(|value| *value = !*value) />"Done"</label><select prop:value=move || done_target.get().to_string() on:change=move |ev| done_target.set(event_target_value(&ev).parse().unwrap_or(fallback))>{choices.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select></div>
                <div class="workflow-rule"><label><input type="checkbox" prop:checked=move || doing_enabled.get() on:change=move |_| doing_enabled.update(|value| *value = !*value) />"Doing"</label><select prop:value=move || doing_target.get().to_string() on:change=move |ev| doing_target.set(event_target_value(&ev).parse().unwrap_or(fallback))>{choices.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select></div>
                <div class="workflow-rule"><label><input type="checkbox" prop:checked=move || hold_enabled.get() on:change=move |_| hold_enabled.update(|value| *value = !*value) />"On hold"</label><select prop:value=move || hold_target.get().to_string() on:change=move |ev| hold_target.set(event_target_value(&ev).parse().unwrap_or(fallback))>{choices.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select></div>
                // Display-only block (card 102): shows what happens when a card is moved
                // into a configured target list — the backend applies these statuses on
                // every cross-list move (mutate::check_task_state_on_moving_to_list), so
                // each row mirrors its routing rule above.
                <div class="workflow-move-status">
                    <p class="muted move-status-title">"Change the status of a task when moved to a list"</p>
                    {move_status_row(&choices, b.move_card_on_mark_done, b.move_card_on_mark_done_to_list_id, "Done")}
                    {move_status_row(&choices, b.move_card_on_mark_doing, b.move_card_on_mark_doing_to_list_id, "Doing")}
                    {move_status_row(&choices, b.move_card_on_mark_on_hold, b.move_card_on_mark_on_hold_to_list_id, "On hold")}
                </div>
                <button class="btn quiet" type="button" on:click=move |_| {
                    let m2 = m.clone();
                    leptos::task::spawn_local(async move {
                        match crate::ipc::save_board_workflow_rules(board_id, done_enabled.get(), done_target.get(), doing_enabled.get(), doing_target.get(), hold_enabled.get(), hold_target.get()).await {
                            Ok(()) => { set_status(m2.clone(), "Workflow routing saved"); refresh_board(m2).await; }
                            Err(e) => set_status(m2, format!("could not save workflow routing: {e}")),
                        }
                    });
                }>"Save routing"</button>
            </div>
        </details>
    }
}

/// One display-only row of the move-status block: checked when the routing rule is
/// enabled with a target list — moving a card into that list then applies the status.
fn move_status_row(
    lists: &[taskitty_model::List],
    enabled: bool,
    target_id: i64,
    label: &'static str,
) -> impl IntoView {
    let checked = enabled && target_id > 0;
    let hint = if !enabled || target_id <= 0 {
        "rule off".to_string()
    } else {
        lists
            .iter()
            .find(|list| list.id == target_id)
            .map(|list| format!("when moved to “{}”", list.name))
            .unwrap_or_else(|| "no target list".to_string())
    };
    view! {
        <div class="workflow-rule">
            <label><input type="checkbox" disabled prop:checked=checked />{label}</label>
            <span class="muted move-status-hint">{hint}</span>
        </div>
    }
}

fn BulkOperations(m: AppModel, b: Board) -> impl IntoView {
    let lists = b.lists.clone();
    let source = RwSignal::new(lists.first().map(|list| list.id).unwrap_or_default());
    let destination = RwSignal::new(
        lists
            .get(1)
            .or_else(|| lists.first())
            .map(|list| list.id)
            .unwrap_or_default(),
    );
    view! {
        <details class="workflow-settings bulk-operations tb-tool tb-ovf tb-bulk" name="vh-tools" on:toggle=crate::header_tools::tool_toggled>
            <summary class="btn quiet tb-btn" title="Bulk list operations" aria-label="Bulk list operations"><ArrowRightLeft size=15 /><span class="tb-label">"Bulk list operations"</span></summary>
            <div class="workflow-popover tb-pop">
                <p class="muted">"Move every task from one list to another, or change a list’s visibility."</p>
                <div class="workflow-rule"><label>"Source list"</label><select prop:value=move || source.get().to_string() on:change=move |ev| source.set(event_target_value(&ev).parse().unwrap_or_default())>{lists.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select></div>
                <div class="workflow-rule"><label>"Destination"</label><select prop:value=move || destination.get().to_string() on:change=move |ev| destination.set(event_target_value(&ev).parse().unwrap_or_default())>{lists.iter().map(|list| view! { <option value=list.id.to_string()>{list.name.clone()}</option> }).collect::<Vec<_>>()}</select></div>
                <div class="row"><button class="btn quiet" type="button" on:click=move |_| { if !confirm("Move every task from the selected list to the destination?") { return; } let m2 = m.clone(); leptos::task::spawn_local(async move { match crate::ipc::move_all_tasks(source.get(), destination.get()).await { Ok(count) => { set_status(m2.clone(), format!("Moved {count} tasks")); refresh_board(m2).await; }, Err(e) => set_status(m2, format!("could not move tasks: {e}")) } }); }>"Move all tasks"</button><button class="btn quiet" type="button" on:click=move |_| { let m2 = m.clone(); let source_id = source.get(); let currently_hidden = b.lists.iter().find(|list| list.id == source_id).is_some_and(|list| list.hidden); leptos::task::spawn_local(async move { match crate::ipc::set_list_hidden(source_id, !currently_hidden).await { Ok(()) => { set_status(m2.clone(), if currently_hidden { "List shown" } else { "List hidden" }); refresh_board(m2).await; }, Err(e) => set_status(m2, format!("could not update list visibility: {e}")) } }); }>"Show / hide selected"</button></div>
            </div>
        </details>
    }
}

/// Downloads through a real, connected anchor. Chromium/WebView2 can discard a
/// click on a detached element; it also needs the object URL alive through the
/// click dispatch, rather than revoking it before the browser consumes it.
pub(crate) fn download_text_file(filename: &str, content: &str) -> Result<(), String> {
    let parts = js_sys::Array::new();
    parts.push(&JsValue::from_str(content));
    let blob =
        web_sys::Blob::new_with_str_sequence(&parts).map_err(|_| "could not create export file")?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|_| "could not create export URL")?;
    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or("document unavailable")?;
    let anchor = document
        .create_element("a")
        .map_err(|_| "could not create download link")?
        .dyn_into::<web_sys::HtmlAnchorElement>()
        .map_err(|_| "could not prepare download link")?;
    anchor.set_href(&url);
    anchor.set_download(filename);
    anchor
        .set_attribute("style", "display:none")
        .map_err(|_| "could not prepare download link")?;
    let body = document.body().ok_or("document body unavailable")?;
    body.append_child(&anchor)
        .map_err(|_| "could not attach download link")?;
    anchor.click();
    let _ = body.remove_child(&anchor);
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(())
}

fn download_board_export(board: &Board, html: bool) -> Result<(), String> {
    let content = if html {
        board_html(board)
    } else {
        board_text(board)
    };
    download_text_file(
        if html {
            "taskitty-board.html"
        } else {
            "taskitty-board.md"
        },
        &content,
    )
}

/// Non-blocking pause between programmatic downloads. `std::thread::sleep` is
/// unimplemented on wasm32-unknown-unknown (it panics at runtime), so the wait
/// is a JS timer awaited through a promise instead.
async fn download_delay(ms: u64) {
    #[cfg(target_arch = "wasm32")]
    {
        let Some(window) = web_sys::window() else {
            return;
        };
        // `new Promise((resolve, _reject) => setTimeout(resolve, ms))` — the timer
        // callback must call `resolve`, otherwise this await never completes and
        // every later download in a sequential batch is skipped. The closure is
        // JS-owned (`once_into_js`) so it outlives the executor frame; same pattern
        // as the other timers in this file.
        let promise = js_sys::Promise::new(
            &mut |resolve: js_sys::Function, _reject: js_sys::Function| {
                let timer_cb = Closure::<dyn FnMut()>::once_into_js(move || {
                    let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
                });
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    timer_cb.unchecked_ref(),
                    ms as i32,
                );
            },
        );
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

/// Downloads several text files one after another. Browsers throttle rapid,
/// programmatic downloads, so a short pause between each click keeps them from
/// being silently dropped (used by the per-list Markdown export and the
/// workspace-scoped export in `app::export_workspace_markdown_flow`).
pub async fn download_files_sequential(files: &[crate::ipc::ExportFile]) -> Result<(), String> {
    for file in files {
        download_text_file(&file.filename, &file.markdown)?;
        download_delay(350).await;
    }
    Ok(())
}

fn board_text(board: &Board) -> String {
    let mut out = format!("# {}\n\n", board.name);
    if let Some(description) = &board.description {
        if !description.trim().is_empty() {
            out.push_str(description);
            out.push_str("\n\n");
        }
    }
    for list in &board.lists {
        out.push_str(&format!("## {}\n", list.name));
        for task in &list.tasks {
            out.push_str(&format!(
                "- [{}] {}\n",
                if task.done { "x" } else { " " },
                task.name
            ));
            if let Some(description) = &task.description {
                if !description.trim().is_empty() {
                    out.push_str(&format!("  {}\n", description.replace('\n', "\n  ")));
                }
            }
        }
        out.push('\n');
    }
    out
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn board_html(board: &Board) -> String {
    let mut out = format!("<!doctype html><meta charset=\"utf-8\"><title>{}</title><style>body{{font:16px system-ui;max-width:900px;margin:40px auto;padding:0 20px}}section{{margin:24px 0}}li{{margin:8px 0}}.done{{text-decoration:line-through;color:#667}}</style><h1>{}</h1>", html_escape(&board.name), html_escape(&board.name));
    if let Some(description) = &board.description {
        out.push_str(&format!("<p>{}</p>", html_escape(description)));
    }
    for list in &board.lists {
        out.push_str(&format!(
            "<section><h2>{}</h2><ul>",
            html_escape(&list.name)
        ));
        for task in &list.tasks {
            let class = if task.done { " class=\"done\"" } else { "" };
            out.push_str(&format!("<li{class}>{}", html_escape(&task.name)));
            if let Some(description) = &task.description {
                if !description.trim().is_empty() {
                    out.push_str(&format!("<br><small>{}</small>", html_escape(description)));
                }
            }
            out.push_str("</li>");
        }
        out.push_str("</ul></section>");
    }
    out
}

async fn add_list_flow(m: AppModel, board_id: i64, name: String) {
    crate::ipc::dbg_log(&format!("add_list start board={board_id} name={name:?}")).await;
    match crate::ipc::add_list(board_id, name.clone()).await {
        Ok(list_id) => {
            set_status(m, "List added");
            // Offer a "Go there…" jump to the new list (card 150), like card moves.
            // Set after `set_status` because any fresh status clears a pending action;
            // centering retries on a timer until the refreshed column shell is mounted.
            m.move_notice
                .set(Some(crate::app::MoveNotice { board_id, list_id }));
            refresh_board(m).await;
            crate::ipc::dbg_log(&format!("add_list applied board={board_id}")).await;
        }
        Err(e) => set_status(m, format!("could not add list: {e}")),
    }
}

/// One kanban column shell — keyed by list id in [`BoardArea`] and kept alive for the whole open-board session so a
/// page append or rename never replaces its scroller element mid-scroll (the webview would lose its scroll/focus
/// target). Everything that can change while the shell is alive reads live row-space state (`column_space` +
/// `visible_lists`) through reactive slots below; nothing here deep-clones the board graph. Rows stay resident in RAM
/// whether or not they are mounted (see [`card_window_for`] and the spacers).
fn ListView(m: AppModel, lid: i64) -> AnyView {
    // This state belongs to the transient quick-add microphone chooser, not
    // to the durable per-column task draft.
    let voice_picker_open = RwSignal::new(false);
    let voice_loading = RwSignal::new(false);
    let microphones = RwSignal::new(Vec::<(String, String)>::new());
    let selected_microphone = RwSignal::new(String::new());
    let recording = RwSignal::new(false);
    let recorder_slot = RwSignal::new(None::<JsValue>);
    let recording_url = RwSignal::new(None::<String>);
    let recording_blob = RwSignal::new(None::<JsValue>);
    let recording_pcm = RwSignal::new(None::<String>);
    // True while a transcription request is in flight: keeps the Transcribe
    // button disabled and labelled so slow local inference never looks dead.
    let transcribing = RwSignal::new(false);
    let transcription_operation = RwSignal::new(None::<String>);
    let transcription_message = RwSignal::new(String::new());
    let transcription_cancel_requested = RwSignal::new(false);
    let speech_player = RwSignal::new(None::<web_sys::HtmlAudioElement>);
    view! {
        <section
class="list"
data-list-id=lid.to_string()
class:list-focused=move || focused_list_id(m) == Some(lid)
class:list-parked=move || !column_render(&m, lid)
// Four compact cards normally fit in the board viewport. Only a list that can
// genuinely overflow needs the fixed-height virtual scroller; short lists
// should end after their content instead of forming empty dark columns.
class:list-needs-scroll=move || m.list_state.get().get(&lid).is_some_and(|state| state.total > 4)
class:list-scroll-candidate=move || m.list_state.get().get(&lid).is_some_and(|state| state.total == 4)
on:contextmenu=move |ev| open_surface_context_menu(m, crate::app::SurfaceContextMenu::List { list_id: lid, x: ev.client_x() as f64, y: ev.client_y() as f64 }, &ev)
class:list-drop-target=move || m.drag_hover_list.get() == Some(lid)
// List colors (card 149) can change while the shell is alive, so read the top-border style live like name/hidden.
style=move || column_top_color_now(&m, lid)
on:dragover=move |ev| {
if has_task_or_list_drag(&ev, m) {
ev.prevent_default();
if let Some(data) = ev.data_transfer() { data.set_drop_effect("move"); }
}
}
on:drop=move |ev| {
let dragged_list = dragged_list_id(&ev, m);
if let Some(src_id) = dragged_list {
if src_id != lid {
ev.prevent_default();
let m2 = m.clone();
leptos::task::spawn_local(async move { move_list_flow(m2, src_id, Some(lid)).await });
}
return;
}
if let Some(tid) = dragged_task_id(&ev, m) {
ev.prevent_default();
let m2 = m.clone();
leptos::task::spawn_local(async move { move_task_flow(m2, tid, lid, None).await });
}
}
>
            <header class="list-head">
                { move || if m.rename_target.get() == Some(RenameTarget::List(lid)) {
                    let m2 = m.clone();
                    view! {
                        <div class="list-rename" on:click=move |ev| stop_propagation(&ev)>
                            {crate::reference_picker::reference_input(
                                m2,
                                m2.rename_text.into(),
                                Callback::new(move |v: String| m2.rename_text.set(v)),
                                format!("rename-list-{lid}"),
                                "rename",
                                String::new(),
                                crate::reference_picker::PickerMode::EmojiOnly,
                                crate::reference_picker::PickerHooks {
                                    on_blur: Some(Callback::new(move |_| leptos::task::spawn_local(async move { commit_rename_list(m2, lid).await }))),
                                    ..Default::default()
                                },
                            )}
                        </div>
                    }.into_any()
                } else if m.list_search_target.get() == Some(lid) {
                    // Per-list search mode: this list's header shows only the dedicated field;
                    // its title, badge and action buttons are hidden while it is open.
                    let name = column_name_now(&m, lid);
                    view! {
                        <div class="list-search" role="search">
                            <Search size=16 />
                            <input
                                class="text"
                                placeholder=format!("Search in {}…", if name.is_empty() { "this list".to_string() } else { name })
                                prop:value=move || m.list_search_query.get().get(&lid).cloned().unwrap_or_default()
                                on:input=move |ev| m.list_search_query.update(|map| { map.insert(lid, event_target_value(&ev)); })
                                on:keydown=move |ev| { if ev.key() == "Escape" { ev.prevent_default(); m.list_search_target.set(None); } }
                            />
                            <button class="icon-btn" title="Close list search" aria-label="Close list search" on:click=move |_| m.list_search_target.set(None)><X size=16 /></button>
                        </div>
                    }.into_any()
                } else {
                    view! {
                        <span
class="list-drag-handle drag-handle"
title="Drag to move list"
on:pointerdown=move |ev| {
if ev.button() == 0 {
m.pointer_drag.set(Some(PointerDrag::List(lid)));
m.pointer_drag_origin.set(Some((ev.client_x(), ev.client_y())));
}
}
on:dragstart=move |ev| {
if let Some(dt) = ev.data_transfer() {
let _ = dt.set_data(LIST_DRAG_TYPE, &lid.to_string());
let _ = dt.set_data("text/plain", &format!("taskitty-list:{lid}"));
dt.set_effect_allowed("move");
}
m.dragging_list.set(Some(lid));
}
on:dragend=move |_| m.dragging_list.set(None)
><span class="list-title-dot"></span><span class="row-name">{move || column_name_now(&m, lid)}</span><span class="count">{move || column_badge_now(&m, lid)}</span></span>
                    }.into_any()
                }}
                { move || if m.rename_target.get() != Some(RenameTarget::List(lid)) && m.list_search_target.get() != Some(lid) {
                    let m2 = m.clone();
                    view! {
                        <button class="icon-btn" title="Rename list" on:click=move |ev| {
                            stop_propagation(&ev);
                            // Prefill from the live board graph (Copy-only captures).
                            if let Some(name) = m.board.get().and_then(|b2| b2.lists.into_iter().find(|x| x.id == lid)).map(|x2| x2.name) {
                                m.rename_text.set(name);
                            }
                            m.rename_target.set(Some(RenameTarget::List(lid)));
                        }>{ "\u{270E}".to_string() }</button>
                        <button class="icon-btn" title="Search cards in this list" on:click=move |ev| {
                            stop_propagation(&ev);
                            // Opens the per-list search field in this list's own header (toggles closed when this list is already being searched).
                            m.list_search_target.update(|target| *target = if target.is_some_and(|t| t == lid) { None } else { Some(lid) });
                            // Auto-focus the new field once it has mounted (next macrotask — the header
                            // rebuilds on set, but a fresh frame is safest). A NodeRef::on_load would panic
                            // here: tachys 0.2 only supports one mount cycle per ref and this field remounts
                            // every time another list's search opens.
                            if m.list_search_target.get() == Some(lid) {
                                if let Some(window) = web_sys::window() {
                                    let focus_window = window.clone();
                                    let callback = Closure::once_into_js(move || {
                                        if let Some(doc) = focus_window.document() {
                                            if let Ok(Some(input)) = doc.query_selector(".list-search input") {
                                                if let Some(el) = input.dyn_ref::<web_sys::HtmlElement>() { let _ = el.focus(); }
                                            }
                                        }
                                    });
                                    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
                                }
                            }

                        }><Search size=15 /></button>
                        <button class="icon-btn danger" title="Delete list" on:click=move |ev| {
                            stop_propagation(&ev);
                            if confirm("Delete this list and all its cards?") {
                                leptos::task::spawn_local(async move { remove_list_flow(m2, lid).await });
                            }
                        }>{ "\u{1F5D1}".to_string() }</button>
                        <button class="icon-btn list-options-trigger" title="List options" aria-label="List options" on:click=move |ev| { stop_propagation(&ev); open_surface_context_menu(m, crate::app::SurfaceContextMenu::List { list_id: lid, x: ev.client_x() as f64, y: ev.client_y() as f64 }, &ev) }><EllipsisVertical size=17 /></button>
                    }.into_any()
                } else {
                    view! {}.into_any()
                }}
            </header>
            <div
                class="cards"
                data-list-id=lid.to_string()
                tabindex="0"
                aria-label=move || format!("Cards in {}", column_name_now(&m, lid))
                on:keydown=move |ev| list_keyboard_scroll(m, lid, &ev)
                on:wheel=move |ev: web_sys::WheelEvent| if ev.delta_y() < 0.0 { set_list_pinned(&m, lid, false) }
                on:touchmove=move |_| set_list_pinned(&m, lid, false)
                on:dragenter=move |_| set_list_pinned(&m, lid, false)
                on:mousedown=move |ev: web_sys::MouseEvent| if ev.button() == 1 { set_list_pinned(&m, lid, false) }
                on:scroll=move |ev| {
                    let held = m.active_list_scroll.get_untracked() == Some(lid);
                    if let Some(target) = ev.current_target() {
                        if let Some(scroller) = target.dyn_ref::<web_sys::HtmlElement>() {
                            // Remember the offset per list; a list add/remove can replace this column's scroller and
                            // would otherwise drop it back to 0.
                            // Pointer-driven movement updates the logical offset
                            // and generation before setting scrollTop. Ignore all
                            // resulting native events while held, including
                            // layout clamps and restoration events.
                            if !held {
                                let max_top = (scroller.scroll_height() - scroller.client_height()).max(0);
                                if scroller.scroll_top() >= max_top - 1 {
                                    set_list_pinned(&m, lid, true);
                                } else if list_pinned(&m, lid) {
                                    // Not the reader (their upward input clears the pin first):
                                    // a replaced scroller or re-laid-out content landed short.
                                    scroller.set_scroll_top(max_top);
                                }
                                let actual = scroller.scroll_top() as f32;
                                let progress = logical_progress_from_actual(m, lid, scroller, actual);
                                m.list_scroll_positions.update(|positions| { positions.insert(lid, actual); });
                                m.list_scroll_progress.update(|positions| { positions.insert(lid, progress); });
                                m.list_scroll_gen.update(|generation| *generation = generation.wrapping_add(1));
                            }
                        }
                    }
                    if !held { schedule_card_window_update(m); }
                }
            >
                {move || card_window_top_spacer(m.clone(), lid)}
                {card_window_for(m.clone(), lid)}
                {move || card_window_bottom(m.clone(), lid)}
            </div>
            {move || list_jump_loading_overlay(m, lid)}
            {move || (m.list_state.get().get(&lid).is_some_and(|state| state.total >= 4)).then(|| view! {
                <div
                    class="cards-scrollbar"
                    aria-hidden="true"
                    on:pointerdown=move |ev| begin_list_scroll_track_drag(m, lid, &ev)
                >
                    <div
                        class="cards-scrollbar-thumb"
                        class:dragging=move || m.active_list_scroll.get() == Some(lid)
                        style=move || list_scrollbar_thumb_style(m, lid)
                        on:pointerdown=move |ev| begin_list_scroll_drag(m, lid, &ev)
                    ></div>
                </div>
            })}
            // No "Load more" button: the bottom spacer spans the unloaded tail and its bounded
            // skeleton preview keeps every list visually populated without retaining task rows.
            <footer class="add-task">
                {move || recording_url.get().map(|url| view! {
                    <div class="draft-audio-preview">
                        <audio controls src=url.clone()></audio>
                        <div class="draft-audio-actions">
                            <button class="btn quiet" type="button" disabled=move || {
                                let local_pcm_missing = crate::app::load_voice_backend() != "comfyui" && recording_pcm.get().is_none();
                                recording_blob.get().is_none() || local_pcm_missing || transcribing.get()
                            } on:click=move |_| {
                                let Some(blob) = recording_blob.get_untracked() else { return };
                                let direct_pcm = recording_pcm.get_untracked();
                                if transcribing.get_untracked() { return }
                                transcribing.set(true);
                                transcription_cancel_requested.set(false);
                                let backend = crate::app::load_voice_backend();
                                let operation_id = (backend != "comfyui").then(|| format!("native-{lid}-{}", now_ms()));
                                transcription_operation.set(operation_id.clone());
                                transcription_message.set(if backend == "comfyui" { "Preparing recorded audio…".into() } else { "Starting local Whisper…".into() });
                                let m2 = m.clone();
                                if let Some(operation_id) = operation_id.clone() {
                                    let progress_active = transcribing;
                                    let progress_operation = transcription_operation;
                                    let progress_message = transcription_message;
                                    // std::time::Instant panics on wasm32-unknown-unknown,
                                    // aborting this click before either future is spawned.
                                    let progress_started = now_ms();
                                    leptos::task::spawn_local(async move {
                                        while progress_active.get_untracked() && progress_operation.get_untracked().as_deref() == Some(&operation_id) {
                                            if let Ok(Some(status)) = crate::ipc::native_transcription_status(operation_id.clone()).await {
                                                progress_message.set(native_transcription_message(&status.phase, status.progress, now_ms().saturating_sub(progress_started) as f64 / 1000.0));
                                            }
                                            voice_progress_delay().await;
                                        }
                                    });
                                }
                                leptos::task::spawn_local(async move {
                                    // Busy status persists until the result replaces it — a six-second
                                    // toast made local inference (model load + CPU decode) look dead.
                                    set_busy_status(m2, if backend == "comfyui" { "Sending recorded audio to ComfyUI Whisper…" } else { "Transcribing locally with Whisper… (first run loads the model)" });
                                    let started = now_ms();
                                    crate::ipc::dbg_log(&format!("voice transcribe start backend={backend}")).await;
                                    let result = if backend == "comfyui" {
                                        match recorded_blob_base64(blob).await {
                                            Ok(audio) => crate::ipc::transcribe_audio(crate::app::load_comfyui_url(), audio).await,
                                            Err(error) => Err(error),
                                        }
                                    } else {
                                        match direct_pcm {
                                            Some(audio) => {
                                                crate::ipc::dbg_log(&format!("voice PCM ready ({} b64 chars); invoking native Whisper", audio.len())).await;
                                                crate::ipc::transcribe_audio_native(audio, operation_id.expect("native transcription has an operation id")).await
                                            }
                                            None => Err("local transcription needs microphone PCM; record this clip again".into()),
                                        }
                                    };
                                    let elapsed = now_ms().saturating_sub(started) as f64 / 1000.0;
                                    match result {
                                        Ok(text) => {
                                            crate::ipc::dbg_log(&format!("voice transcribe ok in {elapsed:.1}s: {text:?}")).await;
                                            let (title, interpretation_note) = match crate::ipc::interpret_voice_command(text.clone()).await {
                                                Ok(command) => {
                                                    let note = if command.provider == "rules" {
                                                        "Whisper transcription is ready to review and send".to_string()
                                                    } else {
                                                        format!("Whisper transcript interpreted by {}; review before sending", command.provider)
                                                    };
                                                    (command.title, note)
                                                }
                                                Err(error) => (
                                                    voice_task_title(&text),
                                                    format!("LLM interpretation failed ({error}); using the local command rules"),
                                                ),
                                            };
                                            m2.drafts.update(|drafts| { drafts.insert(lid, title.clone()); });
                                            set_status(m2, format!("{interpretation_note} (took {elapsed:.0}s)"));
                                            if crate::app::load_spoken_voice_confirmations() {
                                                if let Err(error) = speak_voice_confirmation(title, speech_player).await {
                                                    set_error_status(m2, format!("transcription ready; spoken confirmation failed: {error}"));
                                                }
                                            }
                                        }
                                        Err(error) => {
                                            crate::ipc::dbg_log(&format!("voice transcribe failed after {elapsed:.1}s: {error}")).await;
                                            set_error_status(m2, format!("transcription failed after {elapsed:.0}s: {error}"));
                                        }
                                    }
                                    transcribing.set(false);
                                    transcription_operation.set(None);
                                    transcription_message.set(String::new());
                                });
                            }><FileText size=15 />{move || if transcribing.get() { "Transcribing…".to_string() } else { "Transcribe".to_string() }}</button>
                            <button class="btn quiet" type="button" disabled=move || transcribing.get() && (transcription_cancel_requested.get() || transcription_operation.get().is_none()) title=move || if transcribing.get() && transcription_operation.get().is_some() { "Cancel transcription" } else if transcribing.get() { "Cancellation is only available for local Whisper" } else { "Remove recording" } on:click=move |_| {
                                if transcribing.get_untracked() {
                                    let Some(operation_id) = transcription_operation.get_untracked() else { return };
                                    transcription_cancel_requested.set(true);
                                    transcription_message.set("Cancelling local transcription…".into());
                                    leptos::task::spawn_local(async move {
                                        // PCM conversion happens before the native command registers its
                                        // operation. Retry briefly so a Cancel click during that tiny
                                        // window still reaches whisper.cpp once it starts.
                                        for _ in 0..20 {
                                            if matches!(crate::ipc::cancel_native_transcription(operation_id.clone()).await, Ok(true)) { break; }
                                            voice_progress_delay().await;
                                        }
                                    });
                                } else {
                                    if let Some(url) = recording_url.get_untracked() { let _ = web_sys::Url::revoke_object_url(&url); }
                                    recording_url.set(None);
                                    recording_blob.set(None);
                                    recording_pcm.set(None);
                                }
                            }>{move || if transcribing.get() && transcription_operation.get().is_some() { view! { "Cancel" }.into_any() } else { view! { <X size=15 /> }.into_any() }}</button>
                            {move || (!transcribing.get() && crate::app::load_voice_backend() != "comfyui" && recording_pcm.get().is_none()).then(|| view! {
                                <div class="voice-transcription-progress"><span class="voice-recording-dot"></span><span>"Microphone PCM was not captured. Remove this clip, then record again."</span></div>
                            })}
                            {move || transcribing.get().then(|| view! { <div class="voice-transcription-progress"><span class="voice-recording-dot"></span><span>{move || transcription_message.get()}</span></div> })}
                        </div>
                    </div>
                })}
                {move || m.draft_images.get().get(&lid).filter(|urls| !urls.is_empty()).map(|urls| { let urls = urls.clone(); view! {
                    <div class="draft-images">
                        {urls.iter().enumerate().map(move |(i, url)| { let url = url.clone(); let m3 = m.clone(); view! {
                            <div class="draft-image-preview" title="Image pasted — it will be attached when the card is added">
                                <img src=url alt="" />
                                <button type="button" title="Remove image" on:click=move |_| m3.draft_images.update(|d| { if let Some(v) = d.get_mut(&lid) { v.remove(i); } })>{"×"}</button>
                            </div>
                        }}).collect::<Vec<_>>()}
                    </div>
                }.into_any() })}
                {move || voice_picker_open.get().then(|| view! {
                    <div class="voice-input-picker">
                        <label for=format!("voice-mic-{lid}")>"Microphone"</label>
                        <select
                            id=format!("voice-mic-{lid}")
                            disabled=move || voice_loading.get()
                            prop:value=move || selected_microphone.get()
                            on:change=move |ev| selected_microphone.set(event_target_value(&ev))
                        >
                            {move || microphones.get().into_iter().map(|(id, label)| view! { <option value=id>{label}</option> }).collect::<Vec<_>>()}
                        </select>
                        <button class="btn quiet" type="button" disabled=move || voice_loading.get() || selected_microphone.get().is_empty() || recording.get() on:click=move |_| {
                            voice_picker_open.set(false);
                            let m2 = m.clone();
                            let device_id = selected_microphone.get_untracked();
                            leptos::task::spawn_local(async move { begin_recording(m2, device_id, recording, recorder_slot, recording_url, recording_blob, recording_pcm).await; });
                        }><Mic size=15 />"Record"</button>
                    </div>
                })}
                {move || recording.get().then(|| view! {
                    <div class="voice-recording-state">
                        <span class="voice-recording-dot"></span>"Recording"
                        <button class="btn quiet" type="button" on:click=move |_| {
                            if let Some(recorder) = recorder_slot.get_untracked() {
                                if browser_method(&recorder, "stop", &Array::new()).is_err() { set_status(m, "could not stop audio recording"); }
                            }
                        }>"Stop"</button>
                    </div>
                })}
                {crate::reference_picker::reference_input(
                    m,
                    Signal::derive(move || m.drafts.get().get(&lid).cloned().unwrap_or_default()),
                    Callback::new(move |v: String| m.drafts.update(|d| { let _ = d.insert(lid, v); })),
                    format!("add-card-{lid}"),
                    "text",
                    "+ Add a card…".to_string(),
                    crate::reference_picker::PickerMode::References,
                    crate::reference_picker::PickerHooks {
                        // Pasting images stages them for the card about to be created (card 89);
                        // multiple pastes accumulate instead of replacing each other (card 122).
                        on_paste: Some(Callback::new(move |ev: web_sys::ClipboardEvent| {
                            let files = pasted_image_files(&ev);
                            if files.is_empty() { return }
                            ev.prevent_default();
                            let m2 = m.clone();
                            leptos::task::spawn_local(async move {
                                for file in files {
                                    match crate::app::read_file_as_data_url(&file).await {
                                        Ok(data_url) => m2.draft_images.update(|d| { d.entry(lid).or_default().push(data_url); }),
                                        Err(e) => set_status(m2, format!("could not read pasted image: {e}")),
                                    }
                                }
                            });
                        })),
                        // Enter only reaches here when the picker is closed (card 297).
                        on_keydown: Some(Callback::new(move |ev: web_sys::KeyboardEvent| {
                            if ev.key() == "Enter" {
                                let m2 = m.clone();
                                let name = m.drafts.get().get(&lid).cloned().unwrap_or_default();
                                let images = m.draft_images.get().get(&lid).cloned().unwrap_or_default();
                                if !name.trim().is_empty() {
                                    m.drafts.update(|d| {
                                        let _ = d.remove(&lid);
                                    });
                                    if !images.is_empty() {
                                        m.draft_images.update(|d| { d.remove(&lid); });
                                    }
                                    leptos::task::spawn_local(async move { add_task_flow(m2, lid, name, images).await });
                                }
                            }
                        })),
                        on_blur: None,
                    },
                )}
                <button class="btn add-card-btn" type="button" title=move || if m.drafts.get().get(&lid).is_some_and(|text| !text.trim().is_empty()) { "Add task" } else { "Dictate a task" } on:click=move |_| {
                    let name = m.drafts.get().get(&lid).cloned().unwrap_or_default();
                    let images = m.draft_images.get().get(&lid).cloned().unwrap_or_default();
                    if !name.trim().is_empty() {
                        m.drafts.update(|d| { let _ = d.remove(&lid); });
                        if !images.is_empty() {
                            m.draft_images.update(|d| { d.remove(&lid); });
                        }
                        let m2 = m.clone();
                        leptos::task::spawn_local(async move { add_task_flow(m2, lid, name, images).await });
                    } else {
                        voice_picker_open.set(true);
                        voice_loading.set(true);
                        let m2 = m.clone();
                        leptos::task::spawn_local(async move {
                            match discover_microphones().await {
                                Ok(found) if found.is_empty() => set_status(m2, "no microphone inputs were found"),
                                Ok(found) => {
                                    let default = found.first().map(|(id, _)| id.clone()).unwrap_or_default();
                                    microphones.set(found);
                                    selected_microphone.set(default);
                                }
                                Err(error) => set_status(m2, error),
                            }
                            voice_loading.set(false);
                        });
                    }
                }>{move || if m.drafts.get().get(&lid).is_some_and(|text| !text.trim().is_empty()) { view! { <Send size=17 /> }.into_any() } else { view! { <Mic size=17 /> }.into_any() }}</button>
            </footer>
        </section>
    }
    .into_any()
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

async fn add_task_flow(m: AppModel, list_id: i64, name: String, images: Vec<String>) {
    crate::ipc::dbg_log(&format!("add_task start list={list_id} name={name:?}")).await;
    match crate::ipc::add_task(list_id, name.clone()).await {
        Ok(task_id) => {
            // Reflect the successful write immediately — but only when the card belongs to a resident window (a fully resident list gets exactly its next dense slot). Cards in an unloaded tail stay on disk until paged in; metadata refresh reflects their count.
            let fully_resident = m
                .list_state
                .get_untracked()
                .get(&list_id)
                .is_some_and(|st| st.start == 0 && st.loaded as i64 >= st.total);
            if fully_resident {
                m.board.update(|current| {
                    let Some(board) = current else { return };
                    let Some(list) = board.lists.iter_mut().find(|list| list.id == list_id) else {
                        return;
                    };
                    let position = list.tasks.len() as i64;
                    list.tasks.push(taskitty_model::Task {
                        id: task_id,
                        list_id,
                        position,
                        name: name.clone(),
                        ..Default::default()
                    });
                });
                m.list_state.update(|s| {
                    if let Some(st) = s.get_mut(&list_id) {
                        st.loaded += 1;
                        st.total += 1;
                    }
                });
                m.board_gen.update(|g| *g = g.wrapping_add(1));
            }
            // Pasted images (card 89) are attached to the freshly created card; a
            // batch of several accumulates on it instead of replacing each other
            // (card 122).
            let mut attached = 0usize;
            for (i, data_url) in images.iter().enumerate() {
                match crate::app::split_data_url(data_url) {
                    Some((mime, b64)) => {
                        let img_name = if images.len() > 1 {
                            crate::app::pasted_image_name_seq(&mime, i + 1)
                        } else {
                            crate::app::pasted_image_name(&mime)
                        };
                        match crate::ipc::add_attachment(task_id, img_name.clone(), b64).await {
                            Ok(_) => attached += 1,
                            Err(e) => {
                                set_status(m, format!("card added; could not attach image: {e}"))
                            }
                        }
                    }
                    None => set_status(m, "card added; could not read pasted image"),
                }
            }
            // Auto-assign text-suggested tags (card 121): quick add only has a title, so
            // suggestions come from it. Runs only when both the workspace preference and
            // this board's option are enabled; already-assigned ids stay excluded.
            let mut auto_assigned = 0usize;
            if m.auto_assign_tags_ws.get() {
                if let Some(board) = m
                    .board
                    .get()
                    .filter(|board| board.auto_assign_suggested_tags)
                {
                    for tag in crate::editor::suggested_tags(&board.tags, &[], &name, None) {
                        if crate::ipc::add_tag_to_card(task_id, tag.id).await.is_ok() {
                            auto_assigned += 1;
                        }
                    }
                }
            }
            // Pasted images become the card's cover by default (card 213) — say so in the status.
            let mut status = if images.is_empty() {
                "Card added".to_string()
            } else if attached == 0 {
                "Card added (pasted image could not be attached)".to_string()
            } else {
                format!(
                    "Card added — {} pasted image{} set as cover",
                    attached,
                    if attached == 1 { "" } else { "s" }
                )
            };
            if auto_assigned > 0 {
                status.push_str(&format!(
                    " — {} suggested tag{} assigned",
                    auto_assigned,
                    if auto_assigned == 1 { "" } else { "s" }
                ));
            }
            set_status(m, status);
            crate::ipc::dbg_log(&format!("add_task optimistic id={task_id} list={list_id}")).await;
            refresh_board(m).await;
            // New cards are the first live-sync trigger. A local workspace is
            // a deliberate no-op; an online cache uploads using the revision
            // it was downloaded at, so another user's edit becomes a visible
            // conflict instead of a silent overwrite.
            match crate::ipc::sync_active_online_workspace().await {
                Ok(Some(remote)) => set_status(
                    m,
                    format!(
                        "Card added and synced to online revision {}",
                        remote.revision
                    ),
                ),
                Ok(None) => {}
                Err(error) => set_status(
                    m,
                    format!("Card added locally; online sync needs attention: {error}"),
                ),
            }
        }
        Err(e) => set_status(m, format!("could not add card: {e}")),
    }
}

/// Combines the selected cards into one new card (card 123). The combined task is
/// created at the end of the first selected card's list; its description carries a
/// Markdown section per source (description + checklist items), tags are unioned
/// across sources, and the originals are deleted. A move notice points to the
/// combined card's column so it stays in view.
async fn combine_tasks_flow(m: AppModel) {
    let ids = m.selected_task_ids.get();
    if ids.len() < 2 {
        set_status(m, "select at least two cards to combine");
        return;
    }
    // Full details (description + checklists) live in the detail cache — make sure
    // every source card is loaded before reading them.
    let mut sources: Vec<Task> = Vec::new();
    for id in &ids {
        crate::app::ensure_detail(m, *id).await;
        if let Some(task) = crate::app::find_resident_or_cached(m, *id) {
            sources.push(task);
        }
    }
    if sources.len() < 2 {
        set_status(m, "could not load the selected cards — nothing combined");
        return;
    }
    let target_list_id = sources[0].list_id;
    // Title: join up to three names with "+", then summarize the rest.
    let name = if sources.len() <= 3 {
        sources
            .iter()
            .map(|t| t.name.trim())
            .filter(|n| !n.is_empty())
            .collect::<Vec<_>>()
            .join(" + ")
    } else {
        format!("{} + {} more", sources[0].name.trim(), sources.len() - 1)
    };
    if name.is_empty() {
        set_status(m, "the selected cards have no names to combine");
        return;
    }
    // One Markdown section per source card: description plus checklist items.
    let mut sections = Vec::new();
    for t in &sources {
        let heading = if t.name.trim().is_empty() {
            "(untitled)"
        } else {
            t.name.trim()
        };
        let mut section = format!("## {heading}\n\n");
        let desc = t.description.as_deref().map(str::trim).unwrap_or("");
        section.push_str(if desc.is_empty() {
            "(no description)"
        } else {
            desc
        });
        for c in &t.checklists {
            if !c.todos.is_empty() {
                let list_name = if c.name.trim().is_empty() {
                    "Checklist"
                } else {
                    c.name.trim()
                };
                section.push_str(&format!("\n\n**{list_name}:**"));
                for todo in &c.todos {
                    let mark = if todo.done { "x" } else { " " };
                    section.push_str(&format!("\n- [{}] {}", mark, todo.name.trim()));
                }
            }
        }
        sections.push(section);
    }
    let description = sections.join("\n\n---\n\n");
    match crate::ipc::add_task(target_list_id, name).await {
        Ok(new_id) => {
            // add_task only takes a title — load the fresh row and save the combined description.
            crate::app::ensure_detail(m, new_id).await;
            if let Some(mut fresh) = crate::app::find_resident_or_cached(m, new_id) {
                fresh.description = Some(description);
                if let Err(e) = crate::ipc::save_task(&fresh).await {
                    set_status(
                        m,
                        format!("combined card created but its description was not saved: {e}"),
                    );
                }
            }
            // Union of tags across all source cards.
            let mut tag_ids: Vec<i64> = Vec::new();
            for t in &sources {
                for tag in &t.tags {
                    if !tag_ids.contains(&tag.id) {
                        tag_ids.push(tag.id);
                    }
                }
            }
            for tag_id in tag_ids {
                let _ = crate::ipc::add_tag_to_card(new_id, tag_id).await;
            }
            // Delete the originals (each from its own list).
            let mut deleted = 0usize;
            let mut failed: Vec<String> = Vec::new();
            for t in &sources {
                match crate::ipc::delete_task(t.id).await {
                    Ok(()) => {
                        deleted += 1;
                        crate::app::remove_task_local(m.clone(), t.id);
                    }
                    Err(e) => failed.push(format!(
                        "{}: {e}",
                        if t.name.trim().is_empty() {
                            "(untitled)"
                        } else {
                            t.name.trim()
                        }
                    )),
                }
            }
            crate::app::refresh_one_list(m, target_list_id).await;
            m.selected_task_ids.set(Vec::new());
            m.select_mode.set(false);
            if let Some(board) = m.board.get() {
                m.move_notice.set(Some(crate::app::MoveNotice {
                    board_id: board.id,
                    list_id: target_list_id,
                }));
            }
            set_status(
                m,
                if failed.is_empty() {
                    format!("combined {deleted} cards into one")
                } else {
                    format!(
                        "combined {deleted} of {} cards — could not delete: {}",
                        sources.len(),
                        failed.join("; ")
                    )
                },
            );
        }
        Err(e) => set_status(m, format!("could not create the combined card: {e}")),
    }
}

async fn commit_rename_list(m: AppModel, id: i64) {
    let name = m.rename_text.get().trim().to_string();
    m.rename_target.set(None);
    let unchanged = m
        .board
        .get()
        .and_then(|b| b.lists.into_iter().find(|x| x.id == id))
        .map(|l| l.name.clone())
        == Some(name.clone());
    if name.is_empty() || unchanged {
        return;
    }
    match crate::ipc::rename_list(id, name).await {
        Ok(()) => {}
        Err(e) => set_status(m, format!("could not rename list: {e}")),
    }
    let _ = refresh_board(m).await;
}

async fn remove_list_flow(m: AppModel, id: i64) {
    crate::ipc::dbg_log(&format!("remove_list start id={id}")).await;
    match crate::ipc::remove_list(id).await {
        Ok(()) => {
            set_status(m, "List deleted");
            crate::ipc::dbg_log(&format!("remove_list applied id={id}")).await;
        }
        Err(e) => set_status(m, format!("could not delete list: {e}")),
    }
    let _ = refresh_board(m).await;
}

/// How many visible rows to mount before the first rAF pass has measured live geometry (~one screenful at
/// estimated row height); [`recompute_card_windows`] takes over from there.
const CARD_WINDOW_INITIAL_ROWS: usize = 16;

/// One list's contribution to the shared row space ([`AppModel::column_space`]): header metadata (name, hidden flag,
/// authoritative total, top-border style) plus `rows` — the list's resident cards matching the active filter in dense order as
/// `(task id, dense DB position, content fingerprint, task)`. This is the single row space a column's keyed card window and both
/// spacers index; filtered-out rows occupy no spacer height. Tasks are `Arc`-shared so windowing consumers never deep-clone the
/// board graph — page appends only add new keys.
#[derive(Clone, PartialEq)]
pub struct ColumnRows {
    pub name: String,
    pub hidden: bool,
    pub task_total: i64,
    /// Precomputed `border-top-color` style for the column (empty when the list has no color).
    pub top_color: String,
    pub rows: Vec<(i64, i64, u32, Arc<Task>)>,
    /// Bucket labels for the active grouping (task 276): task id → label, but
    /// only for the card that *starts* a bucket (see [`group_head_labels`]).
    /// Empty while grouping is off, so ungrouped columns pay no cost.
    pub group_heads: HashMap<i64, String>,
}

/// Bucket labels for one list's already-grouped rows: the first row of every
/// date bucket maps to the label it should print, so [`TaskCard`] can show a
/// group heading without re-deriving buckets per card. Cards without the group
/// date share one "No date" bucket. Empty when grouping is off.
pub fn group_head_labels(f: CardFilter, rows: &[(i64, i64, u32, Arc<Task>)], now_iso: &str) -> HashMap<i64, String> {
    let mut heads = HashMap::new();
    if !f.group_active() {
        return heads;
    }
    let mut previous_bucket: String = "".into();
    let mut first_bucket = true;
    for (task_id, _, _, task) in rows {
        let bucket = f.group_bucket(task.as_ref(), now_iso);
        if !first_bucket && previous_bucket == bucket {
            continue;
        }
        first_bucket = false;
        previous_bucket = bucket.clone();
        let label = if bucket.is_empty() { "No date".into() } else { bucket };
        heads.insert(*task_id, label);
    }
    heads
}

/// Cheap fingerprint over everything [`TaskCard`] renders (title, state flags, due badge, checklist progress, first three tags, cover)
/// plus the row's dense position. Keying card windows by `(task id, fingerprint)` means a data change replaces only that one card's DOM
/// node — page appends add new keys and never touch mounted neighbours or their scroller.
pub fn card_fingerprint(t: &Task, position: i64) -> u32 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.name.hash(&mut h);
    (t.done, t.doing, t.on_hold, t.released, t.hidden).hash(&mut h);
    (t.has_color, &t.color).hash(&mut h);
    (t.has_due_date, &t.due_datetime).hash(&mut h);
    let (done_todos, total_todos) = t.checklists.iter().fold((0usize, 0usize), |(d, tt), c| {
        (
            d + c.todos.iter().filter(|x| x.done).count(),
            tt + c.todos.len(),
        )
    });
    (total_todos, done_todos).hash(&mut h);
    for tag in t.tags.iter().take(3) {
        (tag.id, &tag.name, &tag.color).hash(&mut h);
    }
    t.cover_attachment_id.hash(&mut h);
    position.hash(&mut h);
    h.finish() as u32
}

/// This list's live row space from the shared derivation — cheap to clone (`Arc` refcounts) and never deep-clones the board.
fn column_rows(m: &AppModel, lid: i64) -> Vec<(i64, i64, u32, Arc<Task>)> {
    m.column_space
        .get()
        .iter()
        .find(|(id, _)| *id == lid)
        .map(|(_, cs)| cs.rows.clone())
        .unwrap_or_default()
}

/// Column shells always retain their scroll track and a bounded skeleton preview. Horizontal
/// residency still releases real task rows in [`set_visible_lists`]; it must never turn a
/// column into a blank, differently-sized surface or remove the scrollbar users rely on to
/// navigate a long unloaded list.
fn column_render(m: &AppModel, lid: i64) -> bool {
    let _ = (m, lid);
    true
}

fn TagPreset(m: AppModel, board_id: i64) -> impl IntoView {
    let importing = RwSignal::new(false);
    view! { <button class="btn quiet preset-tags" type="button" disabled=move || importing.get() on:click=move |_| {
        importing.set(true); let m2 = m.clone(); leptos::task::spawn_local(async move { import_default_tags(m2, board_id).await; importing.set(false); });
    }>{move || if importing.get() { "Importing tags…" } else { "Import default tags" }}</button> }
}

async fn import_default_tags(m: AppModel, board_id: i64) {
    // tag-template names, colours and duration bands (hours).
    const TAGS: &[(&str, &str, Option<(f64, f64)>)] = &[
        (
            "Ultra short task",
            "#98fb98",
            Some((0.008333334, 0.08333334)),
        ),
        ("Very short task", "#bdfcc9", Some((0.08333334, 0.25))),
        ("Short task", "#99ff99", Some((0.25, 1.0))),
        ("Medium task", "#ffff66", Some((1.0, 4.0))),
        ("Long task", "#ff9933", Some((4.0, 8.0))),
        ("Very long task", "#ff4500", Some((8.0, 16.0))),
        ("Ultra long task", "#8b0000", Some((16.0, 32.0))),
        ("Feature", "#ff9933", None),
        ("Improvement", "#66ff66", None),
        ("Bug", "#c0c0c0", None),
        ("Serious Bug", "#ff0000", None),
        ("Visual", "#cc99ff", None),
        ("Animation", "#cc66ff", None),
        ("Post-Processing", "#99ccff", None),
        ("Sound FX", "#ffcc99", None),
        ("Music", "#ccffcc", None),
        ("Camera", "#ffccff", None),
        ("Player", "#99ccff", None),
        ("Unspecified", "#cccccc", None),
        ("Optimization", "#ffff66", None),
        ("Testing", "#66ccff", None),
        ("Localization", "#ff9999", None),
        ("Refactor", "#9966ff", None),
        ("Level Design", "#66ffcc", None),
        ("UI", "#ffcc33", None),
        ("UX", "#ff9933", None),
        ("Networking", "#99ffff", None),
        ("Documentation", "#ffcccc", None),
    ];
    if !crate::ipc::is_tauri() {
        set_status(m, "Default tags are currently a desktop-only board preset");
        return;
    }
    for (name, color, estimate) in TAGS {
        let id = match crate::ipc::create_tag(board_id, (*name).into(), Some((*color).into())).await
        {
            Ok(id) => id,
            Err(e) => {
                set_status(m.clone(), format!("could not import default tags: {e}"));
                refresh_board(m).await;
                return;
            }
        };
        if let Some((min, max)) = estimate {
            let tag = Tag {
                id,
                board_id,
                name: (*name).into(),
                color: Some((*color).into()),
                has_color: true,
                use_estimated_completion_duration: true,
                min_estimated_completion_time_unit: Some("hour".into()),
                min_estimated_completion_time: *min,
                max_estimated_completion_time_unit: Some("hour".into()),
                max_estimated_completion_time: *max,
                ..Default::default()
            };
            if let Err(e) = crate::ipc::save_tag(&tag).await {
                set_status(
                    m.clone(),
                    format!("tags imported, but duration settings failed: {e}"),
                );
                refresh_board(m).await;
                return;
            }
        }
    }
    set_status(m.clone(), "Default tags imported");
    refresh_board(m).await;
}

/// The list ids (in board order) that should have a column shell right now — the `For` keys of [`BoardArea`]. A new id mounts a fresh
/// shell; existing ids keep their DOM across data changes. Hidden lists drop out only while "show hidden" is on.
fn column_list_keys(m: AppModel) -> Vec<i64> {
    let f = m.card_filter.get();
    let ids: Vec<i64> = m.column_space
        .get()
        .into_iter()
        .filter(|(_, cs)| !(f.hide_hidden && cs.hidden))
        .map(|(id, _)| id)
        .collect();
    match m.focused_list.get() {
        Some(focused) if ids.contains(&focused) => vec![focused],
        _ => ids,
    }
}

/// The active focused list only remains valid while it still belongs to the
/// currently visible board columns. A deletion or a "hide hidden" filter
/// change automatically returns the board to its normal multi-column view.
fn focused_list_id(m: AppModel) -> Option<i64> {
    let f = m.card_filter.get();
    let focused = m.focused_list.get()?;
    m.column_space
        .get()
        .iter()
        .any(|(id, cs)| *id == focused && !(f.hide_hidden && cs.hidden))
        .then_some(focused)
}

/// Footer navigation for focused-list mode. Unlike a browser tab strip it
/// represents lists in the live board order, so choosing a tab can also bring
/// an evicted lazy column back into memory.
fn FocusedListFooter(m: AppModel) -> AnyView {
    view! { {move || {
        let Some(focused) = focused_list_id(m) else {
            return view! {}.into_any();
        };
        let f = m.card_filter.get();
        let lists: Vec<(i64, String)> = m.column_space.get().into_iter()
            .filter(|(_, cs)| !(f.hide_hidden && cs.hidden))
            .map(|(id, cs)| (id, cs.name))
            .collect();
        view! {
            <footer class="focused-list-footer" aria-label="Board lists">
                <div class="focused-list-summary"><Maximize size=15 /><span>{format!("Focused: {}", lists.iter().find(|(id, _)| *id == focused).map(|(_, name)| name.as_str()).unwrap_or("list"))}</span></div>
                <div class="focused-list-tabs" role="tablist" aria-label="Switch focused list">
                    {lists.into_iter().map(|(list_id, name)| {
                        let active = list_id == focused;
                        view! { <button class:active=active type="button" role="tab" aria-selected=active on:click=move |_| {
                            if Some(list_id) != m.focused_list.get_untracked() {
                                focus_list(m, list_id);
                                schedule_board_viewport_recompute(m);
                            }
                        }><span class="list-title-dot"></span>{name}</button> }
                    }).collect::<Vec<_>>()}
                </div>
                <button class="btn quiet focused-list-exit" type="button" on:click=move |_| { m.focused_list.set(None); schedule_board_viewport_recompute(m); }><Minimize size=15 />"Show all lists"</button>
            </footer>
        }.into_any()
    }} }.into_any()
}

/// The column header's name from the live row space (the shell outlives data changes like renames).
fn column_name_now(m: &AppModel, lid: i64) -> String {
    m.column_space
        .get()
        .iter()
        .find(|(id, _)| *id == lid)
        .map(|(_, cs)| cs.name.clone())
        .unwrap_or_default()
}

/// The column's top-border style from the live row space (card 149 list colors can change while the shell is alive).
fn column_top_color_now(m: &AppModel, lid: i64) -> String {
    m.column_space
        .get()
        .iter()
        .find(|(id, _)| *id == lid)
        .map(|(_, cs)| cs.top_color.clone())
        .unwrap_or_default()
}

/// `task_id`'s grouping band from the live row space of `lid` (empty when the
/// card does not start a date bucket or while grouping is off). [`TaskCard`]
/// reads this reactively so re-bucketing an already-mounted column updates the
/// labels on the cards that are already on screen (task 276).
fn group_head_now(m: &AppModel, lid: i64, task_id: i64) -> String {
    m.column_space
        .get()
        .iter()
        .find(|(id, _)| *id == lid)
        .and_then(|(_, cs)| cs.group_heads.get(&task_id).map(|label| label.clone()))
        .unwrap_or_default()
}

/// The list currently in per-list search mode (list-header Search button), if its
/// column still exists in the row space — a stale target never reopens the field.
fn list_search_active(m: &AppModel) -> Option<i64> {
    let lid = m.list_search_target.get()?;
    if m.column_space.get().iter().any(|(id, _)| *id == lid) {
        Some(lid)
    } else {
        None
    }
}

/// The badge count: the authoritative total without an active filter or per-list search (resident cards may be a prefix only), matched resident rows with one.
fn column_badge_now(m: &AppModel, lid: i64) -> String {
    let f = m.card_filter.get();
    let searching = list_search_active(m) == Some(lid);
    match m.column_space.get().iter().find(|(id, _)| *id == lid) {
        Some((_, cs)) if !searching && f.active_count() == 0 => cs.task_total.to_string(),
        Some((_, cs)) => cs.rows.len().to_string(),
        None => String::new(),
    }
}

/// `lid`'s hidden flag from the live row space (menu label + toggle handler read it at event time).
fn column_is_hidden(m: &AppModel, lid: i64) -> bool {
    m.column_space
        .get()
        .iter()
        .any(|(id, cs)| *id == lid && cs.hidden)
}

/// True while a card resident in this column's row space is being dragged (the window expands to the full column so drops keep targets).
fn dragging_from(m: &AppModel, rows: &[(i64, i64, u32, Arc<Task>)]) -> bool {
    m.dragging_task
        .get()
        .is_some_and(|dragged| rows.iter().any(|(id, _, _, _)| *id == dragged))
}

/// The keyed card window for one column — the heart of per-column virtualization. [`card_window_items`] runs inside `For::each`, so as
/// the stored window slides only entering/leaving rows mount/unmount and every key that stays keeps its DOM node, cover state and
/// internal signals intact (no remount churn). The key is `(task id, content fingerprint)`: a data change replaces just that card's node,
/// while page appends add new keys without touching mounted neighbours — the `.cards` scroller (and the webview's scroll/focus target)
/// survives every load. Everything else is represented by [`card_window_top_spacer`] / [`card_window_bottom`], so the scrollbar always
/// spans what the full list would occupy — including the not-yet-loaded tail. Rows stay resident in RAM whether or not they are mounted;
/// reaching the end of loaded content triggers `load_more` (see [`recompute_card_windows`]) and skeleton cards mark an in-flight page.
fn card_window_for(m: AppModel, lid: i64) -> AnyView {
    view! {
        <For
            // The rows currently inside this column's window (re-runs reactively as the range changes).
            each=move || card_window_items(m.clone(), lid)
            // Stable identity per row: task id + content fingerprint, so edits replace one node and appends never disturb neighbours.
            key=|item: &(i64, i64, u32, Arc<Task>)| (item.0, item.2)
            // Build each mounted card from the shared derivation's row — `position` is its dense DB slot (drops target that, not a UI slot).
            children=move |item: (i64, i64, u32, Arc<Task>)| TaskCard(m.clone(), item.3.as_ref(), lid, item.1)
        />
    }.into_any()
}

/// The `(id, pos, fingerprint, task)` rows the [`leptos::For`] above should mount right now: the live row space clamped to the stored
/// window (computed by [`recompute_card_windows`]) — or, while a task from this column is dragged, the whole set.
fn card_window_items(m: AppModel, lid: i64) -> Vec<(i64, i64, u32, Arc<Task>)> {
    let rows = column_rows(&m, lid);
    if !column_render(&m, lid) || rows.is_empty() {
        return Vec::new();
    } // parked column — the note below its scroller explains why it's empty.
    let n = rows.len();
    // While a task from this column is being dragged, mount the whole set so layout
    // stays stable (the drag source's DOM must not shrink mid-gesture). Otherwise use
    // the computed viewport window — even in focus mode only one list is visible, but
    // that single list still benefits from mounting only what intersects the scroller.
    let window: std::ops::Range<usize> = if dragging_from(&m, &rows) {
        0..n
    } else {
        // Until the first rAF pass has measured live geometry (e.g. right after a fresh shell),
        // mount ~1.5 screenfuls; [`recompute_card_windows`] takes over from there with exact
        // viewport-proportional sizing. Focused lists render a K-column grid, so one task only
        // advances the scroll by CARD_EST_HEIGHT/K and the initial mount scales accordingly.
        let view_h = current_cards_scroller(lid).map(|s| s.client_height() as f32).unwrap_or(700.0);
        let est_h = card_est_height(&m, lid);
        let initial_rows = ((view_h / est_h * 1.5).ceil().max(CARD_WINDOW_INITIAL_ROWS as f32)) as usize;
        m.card_windows
            .get()
            .get(&lid)
            .cloned()
            .unwrap_or(0..initial_rows.min(n))
    };
    let start = window.start.min(n);
    let end = window.end.clamp(start, n);
    rows[start..end].to_vec()
}

/// The spacer above the mounted card window: the measured/estimated height of the visible resident rows above it.
/// Recomputed as the window slides and as measure passes land exact sizes — this is what keeps "fake space" above
/// the cards so scroll position and scrollbar length stay correct while off-screen rows are unmounted.
fn card_window_top_spacer(m: AppModel, lid: i64) -> AnyView {
    let rows = column_rows(&m, lid);
    if !column_render(&m, lid) || rows.is_empty() {
        return view! {}.into_any();
    }
    let n = rows.len();
    // Full column while dragging from this column (kept in sync with [`card_window_items`]) → nothing above.
    if !dragging_from(&m, &rows) {
        // Reactive to the measure pass: spacer sums re-size as rows get exact heights.
        let heights_map = m.card_heights.get();
        // A deep page window has `start` unloaded cards before it. Reserve their
        // fixed estimated height so loading a differently-sized page cannot
        // resize the entire prefix and move the user's scroll position.
        let page_start = m
            .list_state
            .get()
            .get(&lid)
            .map(|state| state.start)
            .unwrap_or(0);
        let start: usize = m
            .card_windows
            .get()
            .get(&lid)
            .cloned()
            .map(|w| w.start.min(n))
            .unwrap_or(0);
        // Focused lists render a K-column grid, so each unmounted task only reserves its height/K.
        let cols = focused_grid_columns(&m, lid) as f32;
        let est = list_card_est_tracked(&m, lid);
        let prefix_h = range_height_tracked(&m, lid, 0, page_start, est) / cols;
        let above_h: f32 = (0..start)
            .map(|i| *heights_map.get(&rows[i].0).unwrap_or(&est) / cols)
            .sum();
        let spacer = |h: f32| (h > 1.5).then(|| view! { <div class="card-spacer" style=format!("height:{h:.2}px;") /> });
        // The unloaded prefix shows card-shaped previews where the viewport is,
        // like the unloaded tail does, instead of blank space while scrolling up.
        if prefix_h > 1.5 && m.card_filter.get().active_count() == 0 {
            let scroll_top = m
                .list_scroll_positions
                .get()
                .get(&lid)
                .copied()
                .or_else(|| current_cards_scroller(lid).map(|scroller| scroller.scroll_top() as f32))
                .unwrap_or(0.0);
            let view_h = current_cards_scroller(lid)
                .map(|scroller| scroller.client_height().max(1) as f32)
                .unwrap_or(CARD_EST_HEIGHT * 4.0);
            let (leading, preview_rows, trailing) = if scroll_top < prefix_h + CARD_WINDOW_OVERSCAN {
                tail_preview_window(0.0, prefix_h, scroll_top, view_h, est / cols)
            } else {
                (prefix_h, 0, 0.0)
            };
            let skeleton_style = skeleton_slot_style(est, cols as usize);
            return view! {
                {spacer(leading)}
                {(0..preview_rows).map(|_| view! {
                    <div class="card card-skeleton card-tail-preview" style=skeleton_style.clone() aria-hidden="true">
                        <div class="sk-line" />
                        <div class="sk-line" />
                        <div class="sk-line sk-short" />
                    </div>
                }).collect::<Vec<_>>()}
                {spacer(trailing)}
                {spacer(above_h)}
            }
            .into_any();
        }
        let top_h = prefix_h + above_h;
        if top_h > 1.5 {
            return view! { <div class="card-spacer" style=format!("height:{top_h:.2}px;") /> }
                .into_any();
        }
    }
    view! {}.into_any()
}

/// Inline size for a placeholder card so it occupies exactly one estimated slot
/// (its height plus the column gap) — otherwise a list of tall cards would show
/// short skeletons and the scroll height would shift as real cards replace them.
/// Focused grids keep the stylesheet size (a placeholder spans a whole row there).
fn skeleton_slot_style(est: f32, cols: usize) -> String {
    if cols > 1 {
        return String::new();
    }
    let h = (est - CARD_GAP_PX).max(48.0);
    format!("height:{h:.1}px;min-height:{h:.1}px;")
}

/// Below the mounted window: a spacer over resident rows below it, plus a bounded
/// preview window in the not-yet-loaded tail. The rest of that tail remains a
/// spacer, so it preserves total scroll height without materializing the list.
fn card_window_bottom(m: AppModel, lid: i64) -> Vec<AnyView> {
    let mut out: Vec<AnyView> = Vec::new();
    if !column_render(&m, lid) {
        return out;
    } // parked column — the note below its scroller explains why it's empty.
    let rows = column_rows(&m, lid);
    // Reactive to page loads/evictions: `loaded` bounds what this snapshot may show, `loading` drives skeletons.
    let list_total = m
        .column_space
        .get()
        .iter()
        .find(|(id, _)| *id == lid)
        .map(|(_, cs)| cs.task_total)
        .unwrap_or_default();
    let (start, loaded, loading) = m
        .list_state
        .get()
        .get(&lid)
        .map(|st| (st.start as i64, st.loaded as i64, st.loading))
        .unwrap_or((0, rows.len() as i64, false));

    // While a direct jump is in flight, the old page is deliberately released.
    // Fill the target viewport with card-shaped placeholders instead of a blank
    // estimated spacer, while keeping the full-list scroll geometry intact.
    if rows.is_empty() && loading {
        // Focused lists render a K-column grid: each skeleton card is one cell and every unmounted task
        // reserves CARD_EST_HEIGHT/K of scroll space.
        let cols = focused_grid_columns(&m, lid);
        let est = list_card_est_tracked(&m, lid);
        let skeleton_style = skeleton_slot_style(est, cols);
        if start > 0 {
            let prefix = range_height_tracked(&m, lid, 0, start as usize, est) / cols as f32;
            out.push(view! { <div class="card-spacer" style=format!("height:{prefix:.2}px;") /> }.into_any());
        }
        // Fill the viewport with placeholder cells in grid mode (K cells per visual row); keep up to 12 cards otherwise.
        let remaining_total = list_total.saturating_sub(start);
        let placeholder_count = if cols > 1 {
            ((current_cards_scroller(lid).map(|s| s.client_height() as f32).unwrap_or(700.0) / est).ceil() * cols as f32) as usize
        } else {
            remaining_total.clamp(0, 12) as usize
        };
        let placeholder_count = placeholder_count.min(remaining_total as usize);
        for _ in 0..placeholder_count {
            out.push(view! { <div class="card card-skeleton" style=skeleton_style.clone() aria-hidden="true"><div class="sk-line" /><div class="sk-line" /><div class="sk-line sk-short" /></div> }.into_any());
        }
        let remaining = remaining_total - placeholder_count as i64;
        if remaining > 0 {
            let from = (start + placeholder_count as i64) as usize;
            let rest = range_height_tracked(&m, lid, from, list_total.max(0) as usize, est) / cols as f32;
            out.push(view! { <div class="card-spacer" style=format!("height:{rest:.2}px;") /> }.into_any());
        }
        return out;
    }

    // Reactive to the measure pass: resident-row spacer sums use exact heights.
    let heights_map = m.card_heights.get();

    let n = rows.len();
    // Same window range the keyed [`leptos::For`] uses — full column while dragging from this one, or initial screenful until first recompute.
    let end: usize = if dragging_from(&m, &rows) {
        n
    } else {
        m.card_windows
            .get()
            .get(&lid)
            .cloned()
            .map(|w| w.end.clamp(0, n))
            .unwrap_or_else(|| {
                // Fallback: same dynamic initial count as card_window_items (grid-aware).
                let view_h = current_cards_scroller(lid).map(|s| s.client_height() as f32).unwrap_or(700.0);
                (((view_h / card_est_height(&m, lid) * 1.5).ceil().max(CARD_WINDOW_INITIAL_ROWS as f32)) as usize).min(n)
            })
    };

    // Focused lists render a K-column grid, so each unmounted task only reserves CARD_EST_HEIGHT/K.
    let cols = focused_grid_columns(&m, lid) as f32;
    let est = list_card_est_tracked(&m, lid);
    let est_h = est / cols;
    let below_h: f32 = (end..n)
        .map(|i| *heights_map.get(&rows[i].0).unwrap_or(&est) / cols)
        .sum();
    if below_h > 1.5 {
        out.push(
            view! { <div class="card-spacer" style=format!("height:{below_h:.2}px;") /> }
                .into_any(),
        );
    }

    let tail_from = (start + loaded).max(0) as usize;
    let tail_est = if m.card_filter.get().active_count() == 0 && list_total > start + loaded {
        range_height_tracked(&m, lid, tail_from, list_total as usize, est) / cols
    } else {
        0.0
    };
    if tail_est > 1.5 {
        // `list_scroll_positions` changes for wheel, keyboard and custom-thumb
        // scrolling. Reading it here makes the bounded skeleton window follow
        // the viewport even when the real card window remains at the same edge.
        let scroll_top = m
            .list_scroll_positions
            .get()
            .get(&lid)
            .copied()
            .or_else(|| current_cards_scroller(lid).map(|scroller| scroller.scroll_top() as f32))
            .unwrap_or(0.0);
        let view_h = current_cards_scroller(lid)
            .map(|scroller| scroller.client_height().max(1) as f32)
            .unwrap_or(CARD_EST_HEIGHT * 4.0);
        let tail_start = range_height_tracked(&m, lid, 0, start.max(0) as usize, est) / cols
            + rows
                .iter()
                .map(|row| *heights_map.get(&row.0).unwrap_or(&est) / cols)
                .sum::<f32>();
        let skeleton_style = skeleton_slot_style(est, cols as usize);
        let (leading, preview_rows, trailing) =
            tail_preview_window(tail_start, tail_est, scroll_top, view_h, est_h);
        if leading > 1.5 {
            out.push(
                view! { <div class="card-spacer" style=format!("height:{leading:.2}px;") /> }
                    .into_any(),
            );
        }
        for _ in 0..preview_rows {
            out.push(
                view! {
                    <div class="card card-skeleton card-tail-preview" style=skeleton_style.clone() aria-hidden="true">
                        <div class="sk-line" />
                        <div class="sk-line" />
                        <div class="sk-line sk-short" />
                    </div>
                }
                .into_any(),
            );
        }
        if trailing > 1.5 {
            out.push(
                view! { <div class="card-spacer" style=format!("height:{trailing:.2}px;") /> }
                    .into_any(),
            );
        }
    }

    out
}

/// Unity's empty-board workflow preset.  Keeping the action on an empty board
/// prevents an accidental duplicate workflow; users can still add individual
/// columns through the normal header control once a board has any list.
fn EmptyBoardPreset(m: AppModel, board_id: i64) -> impl IntoView {
    let importing = RwSignal::new(false);
    view! {
        <section class="empty-board-preset" aria-label="Default list presets">
            <span class="eyebrow">"Start with a workflow"</span>
            <h3>"Import default lists"</h3>
            <p>"Create Taskitty’s default planning flow: Done, Under Review, Doing, priority lanes, Ideas + Nice to have, On Hold, and Cancelled."</p>
            <button class="btn primary" type="button" disabled=move || importing.get() on:click=move |_| {
                importing.set(true);
                let m2 = m.clone();
                leptos::task::spawn_local(async move {
                    import_default_list_preset(m2, board_id).await;
                    importing.set(false);
                });
            }>{move || if importing.get() { "Importing lists…" } else { "Import lists from preset" }}</button>
        </section>
    }
}

/// Default list template shared by the desktop and browser imports (card 157):
/// a JSON array of column names, embedded at compile time so neither mode
/// needs a network round trip.
const DEFAULT_LIST_TEMPLATE: &str = include_str!("../res/templates/lists.json");

fn default_list_template() -> Result<Vec<String>, String> {
    serde_json::from_str(DEFAULT_LIST_TEMPLATE)
        .map_err(|e| format!("default list template is invalid: {e}"))
}

/// Resolves the three workflow routing targets by list name so reordering or
/// extending the template can never silently rebind a state to the wrong lane
/// (card 157: positional indices once pointed "doing" at Under Review).
fn preset_workflow_targets(created: &[(String, i64)]) -> Option<(i64, i64, i64)> {
    let id_of = |name: &str| {
        created
            .iter()
            .find(|(list_name, _)| list_name == name)
            .map(|(_, id)| *id)
    };
    Some((id_of("Done")?, id_of("Doing")?, id_of("On Hold")?))
}

async fn import_default_list_preset(m: AppModel, board_id: i64) {
    // The desktop additionally wires its three state targets; browser mode
    // still creates the same portable columns through its deliberately limited
    // create-list bridge.
    let template = match default_list_template() {
        Ok(names) => names,
        Err(e) => {
            set_status(m, e);
            return;
        }
    };
    if !m
        .board
        .get_untracked()
        .is_some_and(|board| board.id == board_id && board.lists.is_empty())
    {
        set_status(m, "Lists were added before the preset could be imported");
        return;
    }
    let mut created = Vec::with_capacity(template.len());
    for name in &template {
        match crate::ipc::add_list(board_id, name.clone()).await {
            Ok(id) => created.push((name.clone(), id)),
            Err(e) => {
                set_status(m.clone(), format!("could not import default lists: {e}"));
                refresh_board(m).await;
                return;
            }
        }
    }
    if crate::ipc::is_tauri() {
        match preset_workflow_targets(&created) {
            Some((done_id, doing_id, hold_id)) => {
                if let Err(e) = crate::ipc::save_board_workflow_rules(
                    board_id, true, done_id, true, doing_id, true, hold_id,
                )
                .await
                {
                    set_status(
                        m.clone(),
                        format!("Lists imported, but workflow routing was not saved: {e}"),
                    );
                    refresh_board(m).await;
                    return;
                }
            }
            None => {
                set_status(m.clone(), "Lists imported, but the template is missing a Done/Doing/On Hold lane for workflow routing");
                refresh_board(m).await;
                return;
            }
        }
    }
    set_status(m.clone(), "Default list preset imported");
    refresh_board(m).await;
}

// Retained as a small policy test: if an availability note is ever reintroduced,
// it must not claim cards will load for an empty or filter-hidden column.
#[cfg(test)]
fn should_show_parked_cards_note(is_parked: bool, task_total: i64, filter_active: bool) -> bool {
    is_parked && task_total > 0 && !filter_active
}

/// A direct page jump keeps the previous bounded page in flow until the new
/// page arrives. Show placeholders in a viewport overlay so loading remains
/// visible without mutating scrollHeight or pulling another task page into RAM.
fn list_jump_loading_overlay(m: AppModel, lid: i64) -> AnyView {
    let jumping = m
        .list_state
        .get()
        .get(&lid)
        .is_some_and(|state| state.loading && state.pending_start.is_some());
    if !jumping {
        return view! {}.into_any();
    }
    view! {
        <div class="card-loading-overlay" aria-hidden="true">
            {(0..7).map(|_| view! {
                <div class="card card-skeleton">
                    <div class="sk-line" />
                    <div class="sk-line" />
                    <div class="sk-line sk-short" />
                </div>
            }).collect_view()}
        </div>
    }
    .into_any()
}

/// Preset card colors offered in the task context menu (same hues as the tag fallback palette).
const TASK_COLOR_PRESETS: &[&str] = &[
    "#3478c7", "#9b4dca", "#be5c31", "#2f8a65", "#b17b24", "#b94c68",
];

/// Resolves a tag's display color: its stored hex when present, else the shared
/// fallback palette indexed by tag id — the same rule card tag chips render with.
fn tag_display_color(tag: &Tag) -> String {
    tag.color
        .clone()
        .filter(|value| value.starts_with('#') && value.len() >= 4)
        .unwrap_or_else(|| {
            TASK_COLOR_PRESETS[(tag.id.unsigned_abs() as usize) % TASK_COLOR_PRESETS.len()]
                .to_string()
        })
}

/// The accent strip color for "color cards by first tag" (card 191): the display
/// color of the task's first assigned tag, if it has any tags at all.
fn first_tag_color(t: &Task) -> Option<String> {
    t.tags.first().map(|tag| tag_display_color(tag))
}

/// Persists a task's custom card color (`card.hasColor`/`color`) and refreshes the
/// resident row so the keyed card window re-renders with the new accent strip.
async fn apply_task_color(m: AppModel, task: Task) {
    match crate::ipc::save_task(&task).await {
        Ok(()) => crate::app::refresh_task_details(m, task.id).await,
        Err(e) => set_status(m, format!("could not update card color: {e}")),
    }
}

/// Persists a list's custom top border color (`list.hasColor`/`color`, card 149) and reloads the board metadata so column shells re-render with the new `border-top-color`.
async fn apply_list_color(m: AppModel, list_id: i64, has_color: bool, color: String) {
    match crate::ipc::set_list_color(list_id, has_color, Some(color)).await {
        Ok(()) => refresh_board(m).await,
        Err(e) => set_status(m, format!("could not update list color: {e}")),
    }
}

/// Stable app-root host for the open card context menu (task 148). Keyed card windows replace their DOM nodes whenever a row's fingerprint or residency changes — lazy list refetches, eviction, color saves. Rendering the menu inside a card let those replacements detach an open menu mid-interaction; this overlay lives outside every keyed subtree and is driven by [`AppModel::task_context_menu`], so only explicit close paths (outside click, Escape, peer menus, view/board switches, or a menu action) remove it.
pub fn TaskContextMenuOverlay(m: AppModel) -> impl IntoView {
    // Leaving the Boards view closes the menu; an effect keeps model and DOM in sync for every switch path without patching each caller.
    let m2 = m;
    create_effect(move |_| {
        if m2.active_view.get() != crate::app::MainView::Boards
            && m2.task_context_menu.get().is_some()
        {
            m2.task_context_menu.set(None);
        }
    });
    view! {
            {move || m.task_context_menu.get().map(|ctx| {
                let task = ctx.task;
                let list_id = ctx.list_id;
                // Copy the fields action closures below need (Rust 2021 precise capture would take whole `task` otherwise).
                let task_id = task.id;
                let task_hidden = task.hidden;
                let task_done = task.done;
                let task_doing = task.doing;
                let task_on_hold = task.on_hold;
                let task_is_recurring = task.repeat;
                // Same derivations the in-card menu used to do, now from the stable snapshot.
                let has_color = task.has_color;
                let custom_value: String = task.color.clone().filter(|c| c.starts_with('#') && c.len() == 7).unwrap_or_else(|| TASK_COLOR_PRESETS[0].to_string());
                let color_swatches: Vec<(String, String, String, Task)> = TASK_COLOR_PRESETS.iter().map(|hex| {
                    let mut t2 = task.clone();
                    t2.has_color = true;
                    t2.color = Some(hex.to_string());
                    let active = has_color && task.color.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(hex));
                    (if active { "color-swatch active".to_string() } else { "color-swatch".to_string() }, format!("background:{hex};"), format!("Set card color to {hex}"), t2)
                }).collect();
                let color_custom_seed = task.clone();
                let color_clear_seed = task.clone();
                // Cursor coordinates captured at open time; the post-render clamp may adjust them for the bottom edge.
                let style = format!("--context-x:{:.1}px;--context-y:{:.1}px", ctx.x, ctx.y);
                view! {
                    <details class="context-menu dismiss-on-outside task-context task-context-overlay" open style=style on:click=move |ev| stop_propagation(&ev)>
                        <div class="context-popover">
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::set_task_hidden(task_id, !task_hidden).await { Ok(()) => crate::app::refresh_task_details(m2, task_id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Eye size=14 />{if task_hidden { "Show task" } else { "Hide task" }}</button>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::toggle_done(task_id).await { Ok(done) => { crate::app::reconcile_task(m2, task_id).await; if done { m2.done_note_task.set(Some(crate::app::DoneNoteTarget { task_id, source_list_id: list_id })); } }, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Check size=14 />{if task_done { "Unmark as done" } else { "Mark as done" }}</button>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::toggle_doing(task_id).await { Ok(_) => crate::app::reconcile_task(m2, task_id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Play size=14 />{if task_doing { "Unmark as doing" } else { "Mark as doing" }}</button>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::toggle_on_hold(task_id).await { Ok(_) => crate::app::reconcile_task(m2, task_id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Pause size=14 />{if task_on_hold { "Unmark as on hold" } else { "Mark as on hold" }}</button>
                            <div class="context-section">"Color"</div>
                            <div class="color-row">{color_swatches.iter().map(|(swatch_class, style, title, task)| {
                                let m2 = m.clone();
                                let task2 = task.clone();
                                view! { <button type="button" class=swatch_class.clone() style=style.clone() title=title.clone() on:click=move |_| { let m3 = m2.clone(); crate::app::close_task_context(m3); let t3 = task2.clone(); leptos::task::spawn_local(async move { apply_task_color(m3, t3).await; }); }/> }
                            }).collect::<Vec<_>>()}</div>
                            <div class="color-row"><label class="color-custom"><input type="color" value=custom_value on:change=move |ev| { let hex = crate::app::event_target_value(&ev); if !hex.starts_with('#') || hex.len() != 7 { return; } let mut task2 = color_custom_seed.clone(); task2.has_color = true; task2.color = Some(hex); let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { apply_task_color(m2, task2).await; }); }/><span>"Custom"</span></label>{if has_color { view! { <button type="button" on:click=move |_| { let mut task2 = color_clear_seed.clone(); task2.has_color = false; let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { apply_task_color(m2, task2).await; }); }>{"No color"}</button> }.into_any() } else { view! {}.into_any() }}</div>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::copy_task(task_id).await { Ok(_) => { set_status(m2, "Task copied"); refresh_board(m2).await }, Err(e) => set_status(m2, format!("could not copy card: {e}")) } }); }><Copy size=14 />{"Copy task"}</button>
                            <button type="button" on:click=move |_| { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { if let Some(board_id) = m2.board.get().map(|b| b.id) { match crate::ipc::export_markdown(board_id, "task", "single", None, Some(task_id), &m2.card_filter.get()).await { Ok(files) => { if files.iter().all(|f| download_text_file(&format!("taskitty-task-{task_id}.md"), &f.markdown).is_ok()) { set_status(m2, "Task markdown export started"); } else { set_status(m2, "could not start task export download"); } }, Err(e) => set_status(m2, format!("could not export task: {e}")) } } }); }><FileText size=14 />{"Export as markdown"}</button>
                            <button class="danger" type="button" on:click=move |_| { if confirm("Remove every checklist from this task?") { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::remove_all_checklists(task_id).await { Ok(_) => crate::app::refresh_task_details(m2, task_id).await, Err(e) => set_status(m2, format!("could not remove checklists: {e}")) } }); } }><ListX size=14 />{"Remove all checklists"}</button>
                            <button class="danger" type="button" on:click=move |_| { if confirm("Remove every tag from this task?") { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::remove_all_tags_from_card(task_id).await { Ok(_) => crate::app::refresh_task_details(m2, task_id).await, Err(e) => set_status(m2, format!("could not remove tags: {e}")) } }); } }><Tags size=14 />{"Remove all tags"}</button>
                            <button class="danger" type="button" on:click=move |_| { if confirm_task_deletion(task_is_recurring) { let m2 = m.clone(); crate::app::close_task_context(m2); leptos::task::spawn_local(async move { match crate::ipc::delete_task(task_id).await { Ok(()) => { // The row is resident (we just clicked it) — drop it locally, then refetch only its column's window.
    let lid = m2.board.get_untracked().and_then(|b| b.lists.iter().find_map(|l| l.tasks.iter().find(|t| t.id == task_id)).map(|l| l.id));
    crate::app::remove_task_local(m2.clone(), task_id); if let Some(l) = lid { crate::app::refresh_one_list(m2, l).await; } }, Err(e) => set_status(m2, format!("could not delete task: {e}")) } }); } }><Trash2 size=14 />{"Remove task"}</button>
                        </div>
                    </details>
                }
            })}
        }
}

/// Stable app-root host for the open board/list surface context menus (task 6). Board and list options used to be inline `<details>` in the header/column; keyed column rebuilds (rename, search mode, lazy refetch) could replace that DOM mid-interaction. The overlay lives outside every keyed subtree and is driven by [`AppModel::surface_context_menu`], so only explicit close paths (outside click, Escape, peer menus, view/board switches, or a menu action) remove it.
pub fn SurfaceContextOverlay(m: AppModel) -> impl IntoView {
    // Leaving the Boards view closes the menu; an effect keeps model and DOM in sync for every switch path without patching each caller.
    let m2 = m;
    create_effect(move |_| {
        if m2.active_view.get() != crate::app::MainView::Boards
            && m2.surface_context_menu.get().is_some()
        {
            m2.surface_context_menu.set(None);
        }
    });
    view! {
            {move || match m.surface_context_menu.get() {
                Some(crate::app::SurfaceContextMenu::Board { x, y }) => {
                    let board = m.board.get();
                    match board {
                        // Text/HTML exports snapshot the loaded UI state (same rule as before); markdown renders natively from the full DB graph.
                        Some(b) => {
                            let export_text_board = b.clone();
                            let export_html_board = b.clone();
                            view! {
                                <details class="context-menu dismiss-on-outside surface-context surface-context-overlay" open style=format!("--context-x:{x:.1}px;--context-y:{y:.1}px") on:click=move |ev| stop_propagation(&ev)>
                                    <div class="context-popover">
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); m.filter_panel_open.update(|open| *open = !*open); }><Star size=14 />{"Filter cards"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); crate::header_tools::open_tool(".board-header .tb-workflow"); }><Play size=14 />{"Workflow routing"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); crate::header_tools::open_tool(".board-header .tb-bulk"); }><Copy size=14 />{"Bulk list operations"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); let board_id = b.id; leptos::task::spawn_local(async move { duplicate_board_flow(m, board_id).await; }); }><Copy size=14 />{"Duplicate board"}</button>
                                        <div class="context-section">"Export"</div>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { match crate::ipc::export_markdown(b.id, "board", "single", None, None, &m.card_filter.get_untracked()).await { Ok(files) => { if files.iter().all(|f| download_text_file(&f.filename, &f.markdown).is_ok()) { set_status(m, "Markdown export download started"); } else { set_status(m, "could not start markdown download"); } }, Err(e) => set_status(m, format!("could not export board: {e}")) } }); }><FileText size=14 />{"Export markdown (board)"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { match crate::ipc::export_markdown(b.id, "board", "lists", None, None, &m.card_filter.get_untracked()).await { Ok(files) => { if files.is_empty() { set_status(m, "no Markdown files to export"); } else { // Multi-file exports can pause on the browser's automatic-downloads permission prompt (desktop WebView2 / Chromium), so keep a visible hint up while the sequential download loop runs; the completion toast below replaces it.
    if files.len() > 1 { set_busy_status(m, format!("Downloading {} Markdown files… (allow multiple downloads if prompted)", files.len())); }
    if download_files_sequential(&files).await.is_ok() { set_status(m, format!("{} Markdown file(s) downloaded", files.len())); } else { set_status(m, "could not start markdown download"); } } }, Err(e) => set_status(m, format!("could not export board: {e}")) } }); }><FileText size=14 />{"Export markdown (board, lists & tasks)"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); match download_board_export(&export_text_board, false) { Ok(()) => set_status(m, "Text export download started"), Err(e) => set_status(m, format!("could not export board: {e}")) } }><Download size=14 />{"Export text"}</button>
                                        <button type="button" on:click=move |_| { crate::app::close_surface_context(m); match download_board_export(&export_html_board, true) { Ok(()) => set_status(m, "HTML export download started"), Err(e) => set_status(m, format!("could not export board: {e}")) } }><Download size=14 />{"Export HTML"}</button>
                                    </div>
                                </details>
                            }.into_any()
                        }
                        None => view! {}.into_any(),
                    }
                }
                Some(crate::app::SurfaceContextMenu::List { list_id, x, y }) => {
                    // Same derivations the inline menu used to do, now from the live board graph so swatch active-state tracks saves.
                    let list_color_now: Option<(bool, String)> = m.board.get().and_then(|b| b.lists.into_iter().find(|l2| l2.id == list_id)).map(|l| (l.has_color, l.color.clone().unwrap_or_default()));
                    let has_list_color = list_color_now.as_ref().is_some_and(|(has, _)| *has);
                    let list_custom_value: String = list_color_now.as_ref().and_then(|(_, c)| Some(c.clone())).filter(|c| c.starts_with('#') && c.len() == 7).unwrap_or_else(|| TASK_COLOR_PRESETS[0].to_string());
                    let list_swatches: Vec<(String, String, String, String)> = TASK_COLOR_PRESETS.iter().map(|hex| {
                        let active = has_list_color && list_color_now.as_ref().and_then(|(_, c)| Some(c.clone())).as_deref().is_some_and(|c| c.eq_ignore_ascii_case(hex));
                        (if active { "color-swatch active".to_string() } else { "color-swatch".to_string() }, format!("background:{hex};"), format!("Set list color to {hex}"), hex.to_string())
                    }).collect();
                    view! {
                        <details class="context-menu dismiss-on-outside surface-context surface-context-overlay" open style=format!("--context-x:{x:.1}px;--context-y:{y:.1}px") on:click=move |ev| stop_propagation(&ev)>
                            <div class="context-popover">
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { add_task_flow(m, list_id, "New Task".to_string(), Vec::new()).await; }); }><Play size=14 />{"New task"}</button>
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); focus_list(m, list_id); schedule_board_viewport_recompute(m); set_status(m, "List focused; use the footer tabs to switch lists"); }><Maximize size=14 />{"Focus this list"}</button>
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { if let Some(board_id) = m.board.get_untracked().map(|b| b.id) { match crate::ipc::export_markdown(board_id, "list", "single", Some(list_id), None, &m.card_filter.get_untracked()).await { Ok(files) => { if files.iter().all(|f| download_text_file(&format!("taskitty-list-{list_id}.md"), &f.markdown).is_ok()) { set_status(m, "List markdown export started"); } else { set_status(m, "could not start list export download"); } }, Err(e) => set_status(m, format!("could not export list: {e}")) } } }); }><FileText size=14 />{"Export as markdown"}</button>
                                <div class="context-section">"Color"</div>
                                <div class="color-row">{list_swatches.iter().map(|(swatch_class, style, title, hex)| { let hex2 = hex.to_string(); view! { <button type="button" class=swatch_class.clone() style=style.clone() title=title.clone() on:click=move |_| { crate::app::close_surface_context(m); let value = hex2.clone(); leptos::task::spawn_local(async move { apply_list_color(m, list_id, true, value).await; }); }/> }}).collect::<Vec<_>>()}</div>
                                <div class="color-row"><label class="color-custom"><input type="color" value=list_custom_value.clone() on:change=move |ev| { let hex = crate::app::event_target_value(&ev); if !hex.starts_with('#') || hex.len() != 7 { return; } crate::app::close_surface_context(m); leptos::task::spawn_local(async move { apply_list_color(m, list_id, true, hex).await }); }/><span>"Custom"</span></label>{if has_list_color { view! { <button type="button" on:click=move |_| { let keep = list_custom_value.clone(); crate::app::close_surface_context(m); leptos::task::spawn_local(async move { apply_list_color(m, list_id, false, keep).await }); }>{"No color"}</button> }.into_any() } else { view! {}.into_any() }}</div>
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { duplicate_list_flow(m, list_id).await; }); }><Copy size=14 />{"Duplicate list"}</button>
                                <button type="button" on:click=move |_| { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { match crate::ipc::set_list_hidden(list_id, !column_is_hidden(&m, list_id)).await { Ok(()) => { refresh_board(m).await; }, Err(e) => set_status(m, format!("could not update list: {e}")) } }); }><Eye size=14 />{move || if column_is_hidden(&m, list_id) { "Show list" } else { "Hide list" }}</button>
                                <button class="danger" type="button" on:click=move |_| { if confirm("Delete this list and all its cards?") { crate::app::close_surface_context(m); leptos::task::spawn_local(async move { remove_list_flow(m, list_id).await; }); } }><Trash2 size=14 />{"Remove list"}</button>
                            </div>
                        </details>
                    }.into_any()
                }
                None => view! {}.into_any(),
            }}
        }
}

/// A single card. Clicking opens the editor modal.
fn TaskCard(m: AppModel, t: &taskitty_model::Task, list_id: i64, position: i64) -> AnyView {
    let (done_todos, total_todos): (usize, usize) =
        t.checklists.iter().fold((0usize, 0usize), |(d, tt), c| {
            (
                d + c.todos.iter().filter(|x| x.done).count(),
                tt + c.todos.len(),
            )
        });
    // Pre-copy everything the 'static closures below will need.
    let done = t.done;
    let has_due_date = t.has_due_date;
    let due_iso = t.due_datetime.clone().unwrap_or_default();
    let due_label: String = due_iso.chars().take(10).collect();
    let overdue_now = crate::app::now_utc();
    let snapshot = t.clone();
    let details_task = snapshot.clone();
    let llm_task = snapshot.clone();
    // Board graph rows intentionally omit avatar BLOBs for scroll performance.
    // The workspace member cache has them already, so cards can show assignees
    // without changing the paged board query or fetching one image per card.
    let member_profiles = m.members.get_untracked();
    let assignees = t
        .members
        .iter()
        .map(|member| {
            let profile = member_profiles
                .iter()
                .find(|profile| profile.id == member.id);
            let name = profile
                .map(|profile| profile.name.clone())
                .unwrap_or_else(|| member.name.clone());
            let avatar = profile
                .and_then(|profile| profile.avatar.as_deref())
                .and_then(cover_image_data_url);
            let initial = name
                .chars()
                .next()
                .unwrap_or('?')
                .to_ascii_uppercase()
                .to_string();
            (name, initial, avatar)
        })
        .collect::<Vec<_>>();
    let hidden_assignee_count = assignees.len().saturating_sub(3);
    // Completion note (latest post-done comment, else latest pre-done — see Task::completion_note) — mirrors the Progress Report convention.
    let done_note_text: Option<String> = t.completion_note().map(|c| c.message.clone());
    // Covers are separate lazy assets: a bounded most-recent cache in [`crate::app`], never embedded in card rows. `Some("")` is the "fetched but no image" sentinel. The img block below reads the shared cache reactively, so a lazy fetch landing while this node is mounted updates it in place (no remount needed).
    if snapshot.cover_attachment_id.is_some()
        && crate::app::cover_cached(m.clone(), snapshot.id).is_none()
    {
        let m2 = m.clone();
        let task_id = snapshot.id;
        leptos::task::spawn_local(async move { crate::app::load_card_cover(m2, task_id).await });
    }
    // `classes!` is gone in this Leptos version — compute static classes instead.
    let card_class: &'static str = if done { "card done" } else { "card" };
    // Card accent strip via --task-color. A custom card color (card.hasColor) always wins;
    // otherwise the board's "color cards by first tag" option (card 191) derives it from the
    // first assigned tag. The context-menu controls now live in the stable app-root overlay
    // (task 148), driven by AppModel state.
    let custom_color: Option<String> = if t.has_color { t.color.clone() } else { None };
    let tag_strip_color: Option<String> = first_tag_color(t);
    // Copy snapshots for the reactive class attribute (the style closure below owns the Options).
    let has_custom_color = custom_color.is_some();
    let has_tag_strip = tag_strip_color.is_some();
    // Owned seeds for the stable app-root context menu (task 148): right-click and the ⋮ trigger each need their own copy.
    let context_menu_seed = snapshot.clone();
    let context_btn_seed = snapshot.clone();
    // Grouping header (task 276): the shared derivation records which card starts
    // each date bucket; the label itself is looked up live below, so a filter
    // change that re-buckets an already-mounted column also updates the mounted
    // cards instead of keeping the labels baked into them.
    let group_task_id = t.id;
    let due_class: String = if has_due_date && due_iso < overdue_now {
        "badge due overdue".to_string()
    } else {
        "badge due".to_string()
    };
    // Rich Markdown title (sanitised); #tk: refs show resolved display names and
    // links inside are intercepted by the click handler below.
    let title_html = crate::markdown::render_rich_inline_named(&t.name, &crate::app::tk_names(&m));
    view! {
        // Card 285: the date bucket's header is its own row above the first card of the
        // bucket (not part of the card). measure_card_heights folds its height into this
        // card's footprint so the windowed spacers stay exact.
        {move || {
            let label = group_head_now(&m, list_id, group_task_id);
            if label.is_empty() { view! {}.into_any() } else { view! { <div class="card-group-head"><CalendarDays size=13 /><span>{label.clone()}</span></div> }.into_any() }
        }}
        <div
class=card_class
class:colored=move || has_custom_color || (has_tag_strip && m.board.get().is_some_and(|board| board.color_cards_by_first_tag))
style=move || {
    // The board option can flip while cards are mounted (settings save → refresh_board),
    // so read it live instead of baking the strip into the node key.
    let color = custom_color.clone().or_else(|| m.board.get().and_then(|board| if board.color_cards_by_first_tag { tag_strip_color.clone() } else { None }));
    color.map_or(String::new(), |c| format!("--task-color:{c};"))
}
data-task-id=snapshot.id.to_string()
data-task-position=position.to_string()
on:contextmenu=move |ev| { ev.stop_propagation(); open_task_context_menu(m, context_menu_seed.clone(), list_id, &ev); }
class:dragging=move || m.dragging_task.get_untracked() == Some(snapshot.id)
class:drop-target=move || m.drag_hover_task.get() == Some(snapshot.id) && m.dragging_task.get() != Some(snapshot.id)
class:selected=move || m.select_mode.get() && m.selected_task_ids.get().contains(&snapshot.id)
on:pointerdown=move |ev| {
if ev.button() == 0 && !m.select_mode.get_untracked() {
m.pointer_drag.set(Some(PointerDrag::Task(snapshot.id)));
m.pointer_drag_origin.set(Some((ev.client_x(), ev.client_y())));
}
}
            on:dragstart=move |ev| {
if let Some(dt) = ev.data_transfer() {
let _ = dt.set_data(TASK_DRAG_TYPE, &snapshot.id.to_string());
let _ = dt.set_data("text/plain", &format!("taskitty-task:{}", snapshot.id));
dt.set_effect_allowed("move");
}
m.dragging_task.set(Some(snapshot.id));
}
            on:dragend=move |_| m.dragging_task.set(None)
            on:dragover=move |ev| { if dragged_task_id(&ev, m).is_some() { ev.prevent_default(); if let Some(data) = ev.data_transfer() { data.set_drop_effect("move"); } } }
            on:drop=move |ev| {
if let Some(task_id) = dragged_task_id(&ev, m) {
ev.prevent_default();
ev.stop_propagation();
let m2 = m.clone();
leptos::task::spawn_local(async move { move_task_flow(m2, task_id, list_id, Some(position)).await });
}
}
            on:click=move |_| {
                if m.suppress_card_click.get_untracked() {
                    m.suppress_card_click.set(false);
                } else if m.select_mode.get() {
                    // Select mode (card 123): toggle this card in the combine selection.
                    let id = snapshot.id;
                    m.selected_task_ids.update(|sel| {
                        if let Some(pos) = sel.iter().position(|x| *x == id) { sel.remove(pos); } else { sel.push(id); }
                    });
                } else {
                    crate::app::open_editor(m.clone(), snapshot.clone());
                }
            }
        >
            {move || crate::app::cover_cached(m.clone(), snapshot.id).filter(|src| !src.is_empty()).map(|src| view! { <img class="card-cover" src=src alt="" /> }.into_any()).unwrap_or_else(|| view! {}.into_any())}
            <div class="card-top"><div class="card-title" on:click=move |ev| { if !crate::app::handle_mention_click(&ev, m.clone()) && !crate::app::handle_tk_ref_click(&ev, m.clone()) { let _ = crate::app::handle_rich_link_click(&ev); } } inner_html=title_html></div><span class="drag-grip">{ "⠿" }</span>
                <button class="context-menu task-context" title="Task options" on:click=move |ev| { stop_propagation(&ev); if m.task_context_menu.get_untracked().is_some_and(|ctx| ctx.task.id == snapshot.id) { crate::app::close_task_context(m); } else { open_task_context_menu(m, context_btn_seed.clone(), list_id, &ev); } }><EllipsisVertical size=17 /></button>
            </div>
            { if !t.tags.is_empty() {
                view! {
                    <div class="task-tags">
                        {t.tags.iter().take(3).map(|tag| {
                            let color = tag_display_color(tag);
                            let style = format!("--tag-color:{color};background-color:{color};border-color:{color}");
                            view! { <span class="task-tag" style=style>{tag.name.clone()}</span> }
                        }).collect::<Vec<_>>()}
                    </div>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
            {if let Some(note_text) = &done_note_text {
                view! { <div class="card-done-note" title=note_text.clone()><span class="done-note-badge">{"Completion note"}</span><span>{note_text.clone()}</span></div> }.into_any()
            } else {
                view! {}.into_any()
            }}
            { if has_due_date || total_todos > 0 || done || !assignees.is_empty() {
                view! {
                    <div class="card-meta">
                        {if assignees.is_empty() { view! {}.into_any() } else { view! { <div class="card-members" aria-label="Assigned members">{assignees.into_iter().take(3).map(|(name, initial, avatar)| match avatar { Some(src) => view! { <img class="card-avatar" src=src alt=name.clone() title=name /> }.into_any(), None => view! { <span class="card-avatar card-avatar-initial" title=name>{initial}</span> }.into_any() }).collect::<Vec<_>>()} {if hidden_assignee_count > 0 { view! { <span class="card-avatar card-avatar-more" title=format!("{hidden_assignee_count} more assigned member(s)")>{format!("+{hidden_assignee_count}")}</span> }.into_any() } else { view! {}.into_any() }}</div> }.into_any() }}
                        <span class="meta-spacer"></span>
                        { if total_todos > 0 {
                            view! { <span class="meta-item">{format!("☑ {done_todos}/{total_todos}")}</span> }.into_any()
                        } else {
                            view! {}.into_any()
                        }}
                        { if has_due_date {
                            view! { <span class=due_class>{format!("□ {due_label}")}</span> }.into_any()
                        } else {
                            view! {}.into_any()
                        }}
                        { if done {
                            view! { <span class="done-mark">{ "✓" }</span> }.into_any()
                        } else {
                            view! {}.into_any()
                        }}
                    </div>
                }.into_any()
            } else {
                view! {}.into_any()
            }}
                        {move || if m.select_mode.get() && m.selected_task_ids.get().contains(&snapshot.id) { view! { <span class="card-select-badge" aria-hidden="true"><Check size={14} /></span> }.into_any() } else { view! {}.into_any() }}
<div class="card-quick-actions" on:click=move |ev| stop_propagation(&ev)>
                <button type="button" title="Tell the LLM to work on this" aria-label="Tell the LLM to work on this" on:click=move |_| crate::automation::open_llm_prompt(m, llm_task.clone())><Send size=15 /></button>
                <button type="button" title="Task details and comments" on:click=move |_| crate::app::open_editor(m.clone(), details_task.clone())><FileText size=15 /></button>
                <button type="button" title="Open comments" on:click=move |_| { let m2 = m.clone(); leptos::task::spawn_local(async move { crate::app::ensure_detail(m2, snapshot.id).await }); m.comments_task_id.set(Some(snapshot.id)); m.comments_pinned.set(false); }><MessageSquare size=15 /></button>
                <button class:active=snapshot.done type="button" title={if snapshot.done { "Unmark as done" } else { "Mark as done" }} on:click=move |_| { let m2=m.clone(); let id=snapshot.id; let source_list=list_id; leptos::task::spawn_local(async move { match crate::ipc::toggle_done(id).await { Ok(done) => { crate::app::reconcile_task(m2, id).await; if done { m2.done_note_task.set(Some(crate::app::DoneNoteTarget { task_id: id, source_list_id: source_list })); } }, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Check size=15 /></button>
                <button class:active=snapshot.doing type="button" title={if snapshot.doing { "Unmark as doing" } else { "Mark as doing" }} on:click=move |_| { let m2=m.clone(); let id=snapshot.id; leptos::task::spawn_local(async move { match crate::ipc::toggle_doing(id).await { Ok(_) => crate::app::reconcile_task(m2, id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Play size=15 /></button>
                <button class:active=snapshot.on_hold type="button" title={if snapshot.on_hold { "Unmark as on hold" } else { "Mark as on hold" }} on:click=move |_| { let m2=m.clone(); let id=snapshot.id; leptos::task::spawn_local(async move { match crate::ipc::toggle_on_hold(id).await { Ok(_) => crate::app::reconcile_task(m2, id).await, Err(e) => set_status(m2, format!("could not update card: {e}")) } }); }><Pause size=15 /></button>
            </div>
        </div>
    }
    .into_any()
}

pub(crate) fn cover_image_data_url(bytes: &[u8]) -> Option<String> {
    let mime = if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    };
    mime.map(|mime| format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

fn optimistic_move_task(m: AppModel, task_id: i64, to_list_id: i64, position: Option<i64>) {
    m.board.update(|board| {
        let Some(board) = board else { return };
        let mut task = None;
        let mut source_id = None;
        for list in &mut board.lists {
            if let Some(index) = list.tasks.iter().position(|item| item.id == task_id) {
                task = Some(list.tasks.remove(index));
                source_id = Some(list.id);
                if list.id != to_list_id && list.task_total > 0 {
                    list.task_total -= 1;
                }
                break;
            }
        }
        let Some(task) = task else { return };
        let Some(destination) = board.lists.iter_mut().find(|list| list.id == to_list_id) else {
            return;
        };
        let insert_at = position.unwrap_or(destination.tasks.len() as i64).max(0) as usize;
        destination
            .tasks
            .insert(insert_at.min(destination.tasks.len()), task);
        if source_id != Some(to_list_id) {
            destination.task_total += 1;
        }
    });
}

fn optimistic_move_list(m: AppModel, list_id: i64, before_list_id: Option<i64>) {
    m.board.update(|board| {
        let Some(board) = board else { return };
        let Some(from) = board.lists.iter().position(|list| list.id == list_id) else {
            return;
        };
        let list = board.lists.remove(from);
        let to = before_list_id
            .and_then(|id| board.lists.iter().position(|item| item.id == id))
            .unwrap_or(board.lists.len());
        board.lists.insert(to, list);
        for (position, list) in board.lists.iter_mut().enumerate() {
            list.position = position as i64;
        }
    });
}

async fn move_task_flow(m: AppModel, task_id: i64, list_id: i64, position: Option<i64>) {
    crate::ipc::dbg_log(&format!(
        "move_task start id={task_id} to_list={list_id} position={position:?}"
    ))
    .await;
    optimistic_move_task(m, task_id, list_id, position);
    m.dragging_task.set(None);
    match crate::ipc::move_task(task_id, list_id, position).await {
        Ok(()) => {
            set_status(m, "Card moved");
            // Offer a "Go there…" jump to the card's new home (card 110). Set after
            // `set_status` because any fresh status clears a pending action.
            if let Some(board_id) = m.board.get_untracked().map(|b| b.id) {
                m.move_notice
                    .set(Some(crate::app::MoveNotice { board_id, list_id }));
            }
            // The card now sits at its dense DB position (possibly an unloaded tail) — reconcile the row + affected lists' windows instead of a full board refetch.
            crate::app::reconcile_task(m, task_id).await;
            crate::ipc::dbg_log(&format!("move_task applied id={task_id} to_list={list_id}")).await;
        }
        Err(e) => {
            crate::ipc::dbg_log(&format!("move_task error id={task_id}: {e}")).await;
            set_status(m, format!("could not move card: {e}"));
            refresh_board(m).await;
        }
    }
}

async fn move_list_flow(m: AppModel, list_id: i64, before_list_id: Option<i64>) {
    crate::ipc::dbg_log(&format!(
        "move_list start id={list_id} before={before_list_id:?}"
    ))
    .await;
    optimistic_move_list(m, list_id, before_list_id);
    m.dragging_list.set(None);
    match crate::ipc::move_list(list_id, before_list_id).await {
        Ok(()) => {
            set_status(m, "List moved");
            refresh_board(m).await;
        }
        Err(e) => {
            crate::ipc::dbg_log(&format!("move_list error id={list_id}: {e}")).await;
            set_status(m, format!("could not move list: {e}"));
            refresh_board(m).await;
        }
    }
}

// ---------------------------------------------------------------------------
// Filter panel ("Filter" button in the board header)
// ---------------------------------------------------------------------------

/// Pop-up filter panel rendered between the board header and the lists.
/// `b` is an owned snapshot of the open board.
fn FilterPanel(m: AppModel, b: Board) -> AnyView {
    let board_id = b.id;
    let active_section = m.filter_section;
    // Options come from this board: tags are defined on it; members/milestones
    // are whatever actually appears on its cards (deduped, first-seen order).
    let tag_opts: Vec<(i64, String, Option<String>)> = b
        .tags
        .iter()
        .map(|t| (t.id, t.name.clone(), t.color.clone()))
        .collect();
    let mut member_opts: Vec<(i64, String)> = Vec::new();
    let mut milestone_opts: Vec<(i64, String)> = Vec::new();
    for list in &b.lists {
        for t in &list.tasks {
            for mem in &t.members {
                if !member_opts.iter().any(|(id, _)| *id == mem.id) {
                    let name = if mem.name.trim().is_empty() {
                        format!("Member {}", mem.id)
                    } else {
                        mem.name.clone()
                    };
                    member_opts.push((mem.id, name));
                }
            }
            for ms in &t.milestones {
                if !milestone_opts.iter().any(|(id, _)| *id == ms.id) {
                    milestone_opts.push((ms.id, ms.name.clone()));
                }
            }
        }
    }
    let member_opts = member_opts
        .into_iter()
        .map(|(id, name)| (id, name, None))
        .collect::<Vec<_>>();
    let milestone_opts = milestone_opts
        .into_iter()
        .map(|(id, name)| (id, name, None))
        .collect::<Vec<_>>();
    let mut version_opts: Vec<String> = b
        .lists
        .iter()
        .flat_map(|list| list.tasks.iter())
        .flat_map(|task| {
            [
                task.added_in_version.clone(),
                task.done_in_version.clone(),
                task.released_in_version.clone(),
            ]
        })
        .flatten()
        .filter(|version| !version.trim().is_empty())
        .collect();
    version_opts.sort();
    version_opts.dedup();

    // Name lookups for the active-filter summary row.
    let names = StoredValue::new((tag_opts.clone(), member_opts.clone(), milestone_opts.clone()));
    focus_filter_panel();
    view! {
        <div class="filter-panel" tabindex="-1" data-filter-section=move || active_section.get() role="dialog" aria-label="Board filters"
            on:keydown=move |ev| if ev.key() == "Escape" { ev.prevent_default(); m.filter_panel_open.set(false); }>
            <header class="filter-panel-head"><div><span class="eyebrow">"BOARD FILTERS"</span><h3>"Find the right cards"</h3><p>"Narrow this board without changing its cards."</p></div><button class="icon-btn" type="button" aria-label="Close board filters" on:click=move |_| m.filter_panel_open.set(false)><X size=17 /></button></header>
            <nav class="filter-section-tabs" role="tablist" aria-label="Card filter categories">
                {filter_tab(m, "search", view! { <Search size=15 /> }.into_any(), "Search")}
                {filter_tab(m, "dates", view! { <CalendarDays size=15 /> }.into_any(), "Dates")}
                {filter_tab(m, "people", view! { <Users size=15 /> }.into_any(), "People")}
                {filter_tab(m, "organize", view! { <Tags size=15 /> }.into_any(), "Organize")}
            </nav>
            {move || active_filter_pills(m, names)}
            <div class="filter-panel-body">
            <section class="filter-section filter-search filter-group-search">
                <h4>{"Text search".to_string()}</h4>
                <div class="filter-search-box">
                    <Search size=16 />
                    <input
                        class="search-input"
                        type="text"
                        placeholder="Search tasks…"
                        aria-label="Search tasks"
                        prop:value=move || m.card_filter.get().search_query.clone()
                        on:input=move |ev| { let v = crate::app::event_target_value(&ev); m.card_filter.update(|f| f.search_query = v); }
                    />
                    {move || (!m.card_filter.get().search_query.is_empty()).then(|| view! {
                        <button class="icon-btn filter-search-clear" type="button" title="Clear search" aria-label="Clear search"
                            on:click=move |_| m.card_filter.update(|f| f.search_query.clear())><X size=14 /></button>
                    })}
                </div>
                <div class="filter-subrow">
                    <span class="filter-sublabel">"Search in"</span>
                    <div class="chips search-field-chips">
                        {SearchFields::ALL.iter().copied().map(|field| search_field_chip(m, field)).collect::<Vec<_>>()}
                    </div>
                </div>
            </section>
            <section class="filter-section filter-group-dates">
                <h4>{"Due date".to_string()}</h4>
                <div class="chips">
                    {due_chip(m, DueMode::Any, "All")}
                    {due_chip(m, DueMode::Overdue, "Overdue")}
                    {due_chip(m, DueMode::Today, "Due today")}
                </div>
            </section>
            <section class="filter-section filter-group-organize">
                <h4>{"Tags".to_string()}</h4>
                {id_chips(m, FilterSection::Tag, tag_opts)}
            </section>
            <section class="filter-section filter-group-people">
                <h4>{"Members".to_string()}</h4>
                {id_chips(m, FilterSection::Member, member_opts)}
            </section>
            <section class="filter-section filter-group-organize">
                <h4>{"Milestones".to_string()}</h4>
                {id_chips(m, FilterSection::Milestone, milestone_opts)}
            </section>
            <section class="filter-section filter-group-organize">
                <h4>{"Versions".to_string()}</h4>
                {version_chips(m, version_opts)}
            </section>
            <section class="filter-section filter-grouping filter-group-dates">
                <h4>{"Group by date".to_string()}</h4>
                <div class="filter-subrow">
                    <span class="filter-sublabel">"Presets"</span>
                    <div class="chips group-preset-chips">
                        {GroupPreset::ALL.iter().copied().map(|preset| group_preset_chip(m, preset)).collect::<Vec<_>>()}
                    </div>
                </div>
                <div class="filter-subrow">
                    <span class="filter-sublabel">"Date"</span>
                    <div class="chips group-field-chips">
                        {GroupField::ALL.iter().copied().map(|field| group_field_chip(m, field)).collect::<Vec<_>>()}
                    </div>
                </div>
                // Period and order only mean something while a date is chosen.
                {move || (m.card_filter.get().group_field != GroupField::Off).then(|| view! {
                    <div class="filter-subrow">
                        <span class="filter-sublabel">"Period"</span>
                        <div class="chips group-period-chips">
                            {GroupPeriod::ALL.iter().copied().map(|period| group_period_chip(m, period)).collect::<Vec<_>>()}
                        </div>
                    </div>
                    <div class="filter-subrow">
                        <span class="filter-sublabel">"Order"</span>
                        <button
                            class="chip group-direction"
                            type="button"
                            on:click=move |_| m.card_filter.update(|f| f.toggle_group_direction())
                        >{move || if m.card_filter.get().group_descending {
                            view! { <ArrowDownWideNarrow size=14 />"Newest first" }.into_any()
                        } else {
                            view! { <ArrowUpNarrowWide size=14 />"Oldest first" }.into_any()
                        }}</button>
                    </div>
                })}
            </section>
            <label class="filter-hidden filter-group-organize">
                <span class="filter-hidden-copy"><Eye size=16 /><span><strong>"Show hidden lists and tasks"</strong><small>"Include items flagged as hidden."</small></span></span>
                // The switch shows the inverse of `hide_hidden`: on = hidden items visible.
                <input
                    class="filter-switch"
                    type="checkbox"
                    role="switch"
                    prop:checked=move || !m.card_filter.get().hide_hidden
                    on:change=move |_| m.card_filter.update(|f| f.hide_hidden = !f.hide_hidden)
                />
            </label>
            </div>
            <footer class="filter-panel-foot">
                <button
                    class="btn quiet filter-clear"
                    type="button"
                    prop:disabled=move || { let f = m.card_filter.get(); f.active_count() == 0 && f.group_field == GroupField::Off }
                    on:click=move |_| m.card_filter.set(CardFilter::default())
                ><RotateCcw size=14 />"Clear all"</button>
                <span class="filter-foot-spacer"></span>
                <button class="btn quiet" type="button" title="Restore this filter whenever the board opens" on:click=move |_| { save_filter(board_id, &m.card_filter.get()); set_status(m, "Filter saved for this board"); }><BookmarkPlus size=14 />"Save filter"</button>
                <button class="btn quiet" type="button" title="Stop restoring a saved filter for this board" on:click=move |_| { clear_saved_filter(board_id); set_status(m, "Saved board filter removed"); }><BookmarkX size=14 />"Forget saved"</button>
            </footer>
        </div>
    }
    .into_any()
}

/// Focuses the freshly opened filter panel (next macrotask) so Escape closes it
/// without first clicking inside.
fn focus_filter_panel() {
    if let Some(window) = web_sys::window() {
        let focus_window = window.clone();
        let callback = Closure::once_into_js(move || {
            let Some(doc) = focus_window.document() else { return };
            let Ok(Some(panel)) = doc.query_selector(".filter-panel") else { return };
            if doc.active_element().is_some_and(|active| panel.contains(Some(&active))) {
                return;
            }
            if let Some(el) = panel.dyn_ref::<web_sys::HtmlElement>() {
                let _ = el.focus();
            }
        });
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
    }
}

/// Number of active filters a panel tab holds, shown as its badge.
fn section_filter_count(f: &CardFilter, section: &str) -> usize {
    match section {
        "search" => usize::from(!f.search_query.trim().is_empty()),
        "dates" => usize::from(f.due != DueMode::Any) + usize::from(f.group_field != GroupField::Off),
        "people" => f.members.len(),
        "organize" => f.tags.len() + f.milestones.len() + f.versions.len() + usize::from(f.hide_hidden),
        _ => 0,
    }
}

fn filter_tab(m: AppModel, key: &'static str, icon: AnyView, label: &'static str) -> AnyView {
    let active_section = m.filter_section;
    view! {
        <button class:active=move || active_section.get() == key type="button" role="tab"
            aria-selected=move || crate::app::aria_state(active_section.get() == key)
            on:click=move |_| active_section.set(key)>
            {icon}{label}
            {move || {
                let n = section_filter_count(&m.card_filter.get(), key);
                (n > 0).then(|| view! { <span class="filter-tab-count">{n}</span> })
            }}
        </button>
    }
    .into_any()
}

type FilterNames = (
    Vec<(i64, String, Option<String>)>,
    Vec<(i64, String, Option<String>)>,
    Vec<(i64, String, Option<String>)>,
);

/// One removable pill per active filter, so the whole filter state is visible
/// (and undoable) from any tab.
fn active_filter_pills(m: AppModel, names: StoredValue<FilterNames>) -> AnyView {
    let f = m.card_filter.get();
    let mut pills: Vec<AnyView> = Vec::new();
    let pill = |icon: AnyView, text: String, style: String, remove: Box<dyn Fn(&mut CardFilter) + Send + Sync>| {
        let remove = std::sync::Arc::new(remove);
        view! {
            <button class="filter-pill" type="button" style=style title=format!("Remove filter: {text}")
                on:click=move |_| { let remove = remove.clone(); m.card_filter.update(move |f| remove(f)); }>
                {icon}<span>{text.clone()}</span><X size=12 />
            </button>
        }
        .into_any()
    };
    if !f.search_query.trim().is_empty() {
        pills.push(pill(view! { <Search size=12 /> }.into_any(), format!("“{}”", f.search_query.trim()), String::new(), Box::new(|f| f.search_query.clear())));
    }
    match f.due {
        DueMode::Overdue => pills.push(pill(view! { <CalendarDays size=12 /> }.into_any(), "Overdue".into(), String::new(), Box::new(|f| f.due = DueMode::Any))),
        DueMode::Today => pills.push(pill(view! { <CalendarDays size=12 /> }.into_any(), "Due today".into(), String::new(), Box::new(|f| f.due = DueMode::Any))),
        DueMode::Any => {}
    }
    if f.group_field != GroupField::Off {
        let text = format!("Grouped: {} by {}", f.group_field.label(), f.group_period.label().to_lowercase());
        pills.push(pill(view! { <CalendarDays size=12 /> }.into_any(), text, String::new(), Box::new(|f| f.set_group_field(GroupField::Off))));
    }
    names.with_value(|(tags, members, milestones)| {
        let lookup = |options: &Vec<(i64, String, Option<String>)>, id: i64| options.iter().find(|(oid, _, _)| *oid == id).cloned();
        for id in &f.tags {
            let id = *id;
            let (name, color) = lookup(tags, id).map(|(_, n, c)| (n, c)).unwrap_or_else(|| (format!("Tag {id}"), None));
            let style = color.map(|c| format!("--chip-color:{c}")).unwrap_or_default();
            pills.push(pill(view! { <TagIcon size=12 /> }.into_any(), name, style, Box::new(move |f| f.toggle_id(FilterSection::Tag, id))));
        }
        for id in &f.members {
            let id = *id;
            let name = lookup(members, id).map(|(_, n, _)| n).unwrap_or_else(|| format!("Member {id}"));
            pills.push(pill(view! { <UserRound size=12 /> }.into_any(), name, String::new(), Box::new(move |f| f.toggle_id(FilterSection::Member, id))));
        }
        for id in &f.milestones {
            let id = *id;
            let name = lookup(milestones, id).map(|(_, n, _)| n).unwrap_or_else(|| format!("Milestone {id}"));
            pills.push(pill(view! { <Milestone size=12 /> }.into_any(), name, String::new(), Box::new(move |f| f.toggle_id(FilterSection::Milestone, id))));
        }
    });
    for version in &f.versions {
        let value = version.clone();
        pills.push(pill(view! { <Package size=12 /> }.into_any(), version.clone(), String::new(), Box::new(move |f| f.versions.retain(|v| v != &value))));
    }
    if f.hide_hidden {
        pills.push(pill(view! { <EyeOff size=12 /> }.into_any(), "Hidden lists and tasks off".into(), String::new(), Box::new(|f| f.hide_hidden = false)));
    }
    if pills.is_empty() {
        return view! { <div class="filter-summary empty"><span class="hint">"No filters active — every card is shown."</span></div> }.into_any();
    }
    view! { <div class="filter-summary" aria-label="Active filters">{pills}</div> }.into_any()
}

/// Version values are strings rather than database ids, so they get their own
/// chip helper. A card matches if any of its added/done/released versions does.
fn version_chips(m: AppModel, options: Vec<String>) -> AnyView {
    if options.is_empty() {
        return view! { <span class="hint">{"No project versions yet.".to_string()}</span> }
            .into_any();
    }
    let chips = options.into_iter().map(|version| {
        let active_value = version.clone();
        view! {
            <button class="chip" class:active=move || m.card_filter.get().versions.contains(&active_value) type="button"
                on:click=move |_| m.card_filter.update(|filter| {
                    if let Some(pos) = filter.versions.iter().position(|value| value == &version) { filter.versions.remove(pos); } else { filter.versions.push(version.clone()); }
                })>{active_value.clone()}</button>
        }
    }).collect::<Vec<_>>();
    view! { <div class="chips">{chips}</div> }.into_any()
}

/// One chip per option; clicking toggles that id in the given filter section.
fn id_chips(
    m: AppModel,
    section: FilterSection,
    options: Vec<(i64, String, Option<String>)>,
) -> AnyView {
    if options.is_empty() {
        return view! { <span class="hint">{"Nothing to filter by yet.".to_string()}</span> }
            .into_any();
    }
    let chips = options
        .into_iter()
        .map(|(id, name, color)| {
            let has_color = color.is_some();
            let style = color
                .map(|c| format!("--chip-color:{c}"))
                .unwrap_or_default();
            view! {
                <button
                    class="chip"
                    class:active=move || m.card_filter.get().ids_of(section).contains(&id)
                    style=style
                    type="button"
                    on:click=move |_| m.card_filter.update(|f| f.toggle_id(section, id))
                >{has_color.then(|| view! { <span class="chip-dot" aria-hidden="true"></span> })}{name.to_string()}</button>
            }
        })
        .collect::<Vec<_>>();
    view! { <div class="chips">{chips}</div> }.into_any()
}

/// A grouping preset chip: one click fixes field, period and direction at once.
fn group_preset_chip(m: AppModel, preset: GroupPreset) -> AnyView {
    let label = preset.label().to_string();
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().group_preset(preset)
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.set_group_preset(preset))
        >{label.clone()}</button>
    }
    .into_any()
}

/// A chip for one grouping date; "off" keeps the manual list order.
fn group_field_chip(m: AppModel, field: GroupField) -> AnyView {
    let label = if field == GroupField::Off { "None".to_string() } else { field.label().to_string() };
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().group_field == field
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.set_group_field(field))
        >{label.clone()}</button>
    }
    .into_any()
}

/// A chip for one group width (day → year).
fn group_period_chip(m: AppModel, period: GroupPeriod) -> AnyView {
    let label = period.label().to_string();
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().group_period == period
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.set_group_period(period))
        >{label.clone()}</button>
    }
    .into_any()
}

/// A due-date quick-filter chip.
fn due_chip(m: AppModel, mode: DueMode, label: &'static str) -> AnyView {
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().due == mode
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.due = mode)
        >{label.to_string()}</button>
    }
    .into_any()
}

/// A checkbox chip for one searchable field (card 124). An empty selection means
/// "search every field", so a field is highlighted when it is selected *or* when
/// nothing has been selected yet.
fn search_field_chip(m: AppModel, field: SearchFields) -> AnyView {
    let raw = field.label();
    let label = raw[..1].to_uppercase() + &raw[1..];
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().search_fields.is_empty() || m.card_filter.get().search_fields.contains(&field)
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.toggle_search_field(field))
        >{label.clone()}</button>
    }
    .into_any()
}

// ---------------------------------------------------------------------------
// Unit tests (pure logic; run natively via `cargo test --workspace`)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use taskitty_model::List;

    fn base_task() -> Task {
        let mut t = Task::default();
        t.id = 1;
        t.name = "card".into();
        t
    }

    #[test]
    fn learned_estimate_needs_three_cards_and_averages_them() {
        assert_eq!(learned_card_estimate(&[]), None);
        assert_eq!(learned_card_estimate(&[200.0, 300.0]), None);
        assert_eq!(learned_card_estimate(&[200.0, 300.0, 340.0]), Some(280.0));
    }

    #[test]
    fn skeleton_fills_exactly_one_slot_in_single_column_lists() {
        // A 280px slot = 272px placeholder + the 8px column gap.
        assert_eq!(skeleton_slot_style(280.0, 1), "height:272.0px;min-height:272.0px;");
        assert_eq!(skeleton_slot_style(20.0, 1), "height:48.0px;min-height:48.0px;");
        assert_eq!(skeleton_slot_style(280.0, 3), "", "focused grids keep the stylesheet size");
    }

    #[test]
    fn filter_tab_badges_count_each_section() {
        let mut f = CardFilter::default();
        for section in ["search", "dates", "people", "organize"] {
            assert_eq!(section_filter_count(&f, section), 0);
        }
        f.search_query = "  ".into();
        assert_eq!(section_filter_count(&f, "search"), 0, "blank search is not a filter");
        f.search_query = "bug".into();
        f.due = DueMode::Overdue;
        f.set_group_field(GroupField::Added);
        f.members = vec![1, 2];
        f.tags = vec![3];
        f.versions = vec!["1.0".into()];
        f.hide_hidden = true;
        assert_eq!(section_filter_count(&f, "search"), 1);
        assert_eq!(section_filter_count(&f, "dates"), 2);
        assert_eq!(section_filter_count(&f, "people"), 2);
        assert_eq!(section_filter_count(&f, "organize"), 3);
    }

    #[test]
    fn held_thumb_recomputes_scroll_target_when_content_height_changes() {
        // Same pointer/grab position stays at 50% of the track. If lazy content
        // doubles the available scroll range, the logical scrollTop doubles
        // instead of leaving the thumb to drift upward away from the pointer.
        let first = scroll_target_for_pointer(260.0, 10.0, 10.0, 500, 20, 10_000);
        let after_page_swap = scroll_target_for_pointer(260.0, 10.0, 10.0, 500, 20, 20_000);
        assert_eq!(first, 5_000);
        assert_eq!(after_page_swap, 10_000);
    }

    #[test]
    fn logical_scroll_maps_card_index_onto_real_heights() {
        let slot = 100.0;
        let heights = [80.0, 300.0, 120.0];
        assert_eq!(logical_to_actual_scroll(0.0, &heights, slot), 0.0);
        assert_eq!(logical_to_actual_scroll(50.0, &heights, slot), 40.0, "half of card 0");
        assert_eq!(logical_to_actual_scroll(150.0, &heights, slot), 80.0 + 150.0, "half of card 1");
        assert_eq!(logical_to_actual_scroll(310.0, &heights, slot), 500.0 + 10.0, "past the end continues 1:1");
    }

    #[test]
    fn logical_scroll_round_trips_through_real_heights() {
        let heights = [92.0, 168.0, 126.0, 300.0];
        for logical in [0.0, 47.0, 170.0, 333.3, 410.0] {
            let actual = logical_to_actual_scroll(logical, &heights, 100.0);
            let restored = actual_to_logical_scroll(actual, &heights, 100.0);
            assert!((restored - logical).abs() < 0.01, "{logical} -> {actual} -> {restored}");
        }
    }

    #[test]
    fn tail_previews_never_overshoot_the_tail_at_its_end() {
        // A tail that is not a whole number of slots, viewed at its very end.
        let (slot, tail_start, tail) = (286.0, 9000.0, 41.0 * 270.0);
        let view_h = 469.0;
        let (leading, rows, trailing) = tail_preview_window(tail_start, tail, tail_start + tail - view_h, view_h, slot);
        assert!(rows >= 1);
        assert!((leading + rows as f32 * slot + trailing - tail).abs() < 0.01, "{leading} + {rows}×{slot} + {trailing} != {tail}");
        // Tail shorter than one slot: no preview can fit.
        let (l2, r2, t2) = tail_preview_window(0.0, 200.0, 0.0, view_h, slot);
        assert_eq!((r2, l2 + t2), (0, 200.0));
    }

    #[test]
    fn progress_ends_map_exactly_to_top_and_bottom() {
        // Last cards taller than the slot: the old `total × slot − viewport`
        // maximum put the real bottom past 100% (the jumping-last-cards bug).
        let heights = [100.0, 100.0, 300.0, 300.0];
        let slot = 100.0;
        let viewport = 250.0;
        let actual_max = heights.iter().sum::<f32>() + 8.0 - viewport;
        let logical_max = logical_scroll_max(actual_max, &heights, slot);
        assert!((logical_to_actual_scroll(logical_max, &heights, slot) - actual_max).abs() < 0.01);
        assert_eq!(logical_to_actual_scroll(0.0, &heights, slot), 0.0);
        let mid = actual_max * 0.4;
        let progress = actual_to_logical_scroll(mid, &heights, slot) / logical_max;
        assert!((logical_to_actual_scroll(progress * logical_max, &heights, slot) - mid).abs() < 0.01);
    }

    #[test]
    fn unloaded_cards_use_their_cached_height_once_seen() {
        let cache: HashMap<usize, f32> = [(3, 310.0)].into_iter().collect();
        assert_eq!(cached_or_est(Some(&cache), 3, 134.0), 310.0);
        assert_eq!(cached_or_est(Some(&cache), 4, 134.0), 134.0);
        assert_eq!(cached_or_est(None, 3, 134.0), 134.0);
    }

    #[test]
    fn list_keyboard_navigation_uses_viewport_sized_pages_and_bounds() {
        assert_eq!(
            keyboard_scroll_target("PageDown", 100, 500, 2_000),
            Some(550)
        );
        assert_eq!(keyboard_scroll_target("PageUp", 100, 500, 2_000), Some(0));
        assert_eq!(keyboard_scroll_target("Home", 900, 500, 2_000), Some(0));
        assert_eq!(keyboard_scroll_target("End", 100, 500, 2_000), Some(2_000));
        assert_eq!(keyboard_scroll_target("ArrowDown", 100, 500, 2_000), None);
    }

    #[test]
    fn next_page_prefetches_before_the_resident_end_leaves_view() {
        let viewport = 500.0;
        let resident_end = 4_288.0; // 32 estimated rows.
                                    // The old one-viewport trigger would still be false at this point.
        assert!(should_prefetch_next_page(3_100.0, viewport, resident_end));
        assert!(!should_prefetch_next_page(2_900.0, viewport, resident_end));
    }

    #[test]
    fn unloaded_tail_preview_covers_viewport_without_materializing_the_tail() {
        let tail_start = 32.0 * CARD_EST_HEIGHT;
        let tail_height = 3_000.0 * CARD_EST_HEIGHT;
        let (leading, previews, trailing) = tail_preview_window(
            tail_start,
            tail_height,
            tail_start + 500.0 * CARD_EST_HEIGHT,
            500.0,
            CARD_EST_HEIGHT, // single-column slot height
        );
        // The preview begins one overscan band above the viewport, not exactly
        // at its top, so fast continued scrolling remains covered too.
        assert!(leading >= 497.0 * CARD_EST_HEIGHT);
        assert!((1..=CARD_TAIL_PREVIEW_MAX_ROWS).contains(&previews));
        assert!(trailing > 0.0);
        assert!((leading + previews as f32 * CARD_EST_HEIGHT + trailing - tail_height).abs() < 0.1);
    }

    #[test]
    fn unloaded_tail_preview_uses_grid_slot_height_in_focused_mode() {
        // Focused lists reserve CARD_EST_HEIGHT/K of scroll space per task; the preview window
        // must keep its sum-to-tail invariant with that smaller slot height.
        let cols = 3.0;
        let slot_h = CARD_EST_HEIGHT / cols;
        let tail_start = 100.0 * slot_h;
        let tail_height = 2_000.0 * slot_h;
        let (leading, previews, trailing) = tail_preview_window(
            tail_start,
            tail_height,
            tail_start + 400.0 * slot_h,
            500.0,
            slot_h,
        );
        assert!((1..=CARD_TAIL_PREVIEW_MAX_ROWS).contains(&previews));
        assert!((leading + previews as f32 * slot_h + trailing - tail_height).abs() < 0.1);
    }

    #[test]
    fn parked_list_note_never_claims_hidden_or_empty_cards_will_load() {
        assert!(should_show_parked_cards_note(true, 1, false));
        assert!(!should_show_parked_cards_note(false, 1, false));
        assert!(!should_show_parked_cards_note(true, 0, false));
        assert!(!should_show_parked_cards_note(true, 4, true));
    }

    #[test]
    fn tag_display_color_prefers_stored_hex_and_falls_back_to_palette() {
        let mut tag = Tag::default();
        tag.id = 7;
        tag.name = "bug".into();
        // No stored color → palette slot for id 7 (7 % 6 == 1).
        assert_eq!(tag_display_color(&tag), "#9b4dca");
        tag.color = Some("not-a-hex".into());
        assert_eq!(tag_display_color(&tag), "#9b4dca"); // invalid hex falls back too
        tag.color = Some("#123456".into());
        assert_eq!(tag_display_color(&tag), "#123456");
    }

    #[test]
    fn first_tag_color_uses_the_first_assigned_tag_only() {
        let mut t = base_task();
        assert_eq!(first_tag_color(&t), None); // no tags → no strip color
        let mut a = Tag::default();
        a.id = 1;
        a.name = "alpha".into();
        a.color = Some("#112233".into());
        t.tags.push(a);
        assert_eq!(first_tag_color(&t), Some("#112233".to_string()));
        let mut b = Tag::default();
        b.id = 2; // no color → palette slot (2 % 6 == 2)
        b.name = "beta".into();
        t.tags.push(b);
        assert_eq!(first_tag_color(&t), Some("#112233".to_string())); // still the first tag
    }

    // CardFilter matching tests live with the shared implementation in
    // `taskitty-model` (model/src/filter.rs) — one source of truth for GUI,
    // IPC export, API and CLI.

    #[test]
    fn board_exports_include_cards_and_escape_html() {
        let mut board = Board::default();
        board.name = "<Release & plan>".into();
        board.description = Some("Board description".into());
        let mut list = List::default();
        list.name = "Ready".into();
        let mut task = base_task();
        task.name = "<Ship>".into();
        task.done = true;
        task.description = Some("Use A & B".into());
        list.tasks.push(task);
        board.lists.push(list);

        let text = board_text(&board);
        assert!(text.contains("# <Release & plan>"));
        assert!(text.contains("## Ready"));
        assert!(text.contains("- [x] <Ship>"));

        let html = board_html(&board);
        assert!(html.contains("&lt;Release &amp; plan&gt;"));
        assert!(html.contains("&lt;Ship&gt;"));
        assert!(html.contains("class=\"done\""));
        assert!(html.contains("Use A &amp; B"));
    }

    #[test]
    fn window_covers_viewport_with_overscan() {
        let heights = vec![64.0f32; 100]; // visible resident row heights (filtered rows are excluded upstream).
                                          // Viewport rows ~10..15 (top 640, height 320); with the 360px overscan the band is 280..=1320.
        let r = compute_card_window(&heights, 640.0, 320.0, None);
        assert_eq!(r.start, 4); // first row ending after offset 280 (row 4 ends at 320).
        assert_eq!(r.end, 21); // last row starting before offset 1320 is row 20 (at 1280).
    }

    #[test]
    fn window_is_empty_when_no_visible_rows() {
        // Every resident row filtered out → no visible rows at all → nothing to mount or spacer.
        assert_eq!(
            compute_card_window(&[], 0.0, 400.0, None),
            std::ops::Range { start: 0, end: 0 }
        );
    }

    #[test]
    fn window_offsets_follow_visible_rows_only() {
        // A filtered-out row occupies no space: its neighbours' offsets shift up by one full row height, so the band must track visible rows only.
        let heights = vec![64.0f32; 7]; // eight resident rows with #1 hidden upstream → seven visible.
                                        // Band 0..=488 covers all seven visible rows (the last starts at offset 384).
        assert_eq!(
            compute_card_window(&heights, 0.0, 128.0, None),
            std::ops::Range { start: 0, end: 7 }
        );
    }

    #[test]
    fn window_clamps_at_content_end() {
        let heights = vec![64.0f32; 5]; // content ends at offset 320.
                                        // Scrolled to the very bottom (viewport top past most of the content): never runs past the end.
        assert_eq!(
            compute_card_window(&heights, 120.0, 200.0, None).end,
            heights.len()
        );
    }

    #[test]
    fn grid_column_count_counts_rendered_tracks() {
        // Computed `grid-template-columns` lists one entry per rendered track.
        assert_eq!(grid_column_count("320px 320px 320px"), 3);
        assert_eq!(grid_column_count("1fr 1fr"), 2);
    }

    #[test]
    fn grid_column_count_falls_back_to_single_column() {
        // Non-grid containers report "none" (or an empty string) → one column.
        assert_eq!(grid_column_count("none"), 1);
        assert_eq!(grid_column_count(""), 1);
        assert_eq!(grid_column_count("   "), 1);
    }

    #[test]
    fn default_list_template_contains_under_review_and_state_lanes() {
        // Card 157: the shared template is the single source of truth for the
        // empty-board preset and must keep Under Review plus every state lane.
        let names = default_list_template().expect("template JSON must parse");
        assert_eq!(
            names,
            vec![
                "Done",
                "Under Review",
                "Doing",
                "High Priority",
                "Normal Priority",
                "Low Priority",
                "Ideas + Nice to have",
                "On Hold",
                "Cancelled"
            ]
        );
    }

    #[test]
    fn preset_workflow_targets_bind_by_name_not_position() {
        // Template order with sequential ids. The old positional code bound
        // doing→ids[1] (Under Review) and on_hold→ids[6] (Ideas + Nice to have).
        let names = default_list_template().expect("template JSON must parse");
        let created: Vec<(String, i64)> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i as i64 + 1))
            .collect();
        assert_eq!(preset_workflow_targets(&created), Some((1, 3, 8))); // Done, Doing, On Hold
    }

    #[test]
    fn preset_workflow_targets_is_none_when_a_state_lane_is_missing() {
        let created = vec![("Done".to_string(), 1), ("Under Review".to_string(), 2)];
        assert_eq!(preset_workflow_targets(&created), None);
    }

    #[test]
    fn group_head_labels_marks_only_the_first_card_of_each_bucket() {
        let mut older = Task::default();
        older.id = 1;
        older.added_datetime = "2026-09-28T10:00:00Z".into();
        let mut same_month = Task::default();
        same_month.id = 2;
        same_month.added_datetime = "2026-09-30T23:00:00Z".into();
        let mut next_month = Task::default();
        next_month.id = 3;
        next_month.added_datetime = "2026-10-02T08:00:00Z".into();
        let mut undated = Task::default();
        undated.id = 4;

        let grouped = CardFilter {
            group_field: GroupField::Added,
            group_period: GroupPeriod::Month,
            group_descending: true,
            ..CardFilter::default()
        };
        let rows: Vec<(i64, i64, u32, std::sync::Arc<Task>)> = vec![
            (older.id, 0, 0, std::sync::Arc::new(older.clone())),
            (same_month.id, 1, 0, std::sync::Arc::new(same_month.clone())),
            (next_month.id, 2, 0, std::sync::Arc::new(next_month.clone())),
            (undated.id, 3, 0, std::sync::Arc::new(undated.clone())),
        ];
        let heads = group_head_labels(grouped, &rows, "2026-10-07T00:00:00Z");
        assert_eq!(heads.get(&older.id).map(|label| label.clone()).unwrap_or_default(), "2026-09");
        assert!(!heads.contains_key(&same_month.id));
        assert_eq!(heads.get(&next_month.id).map(|label| label.clone()).unwrap_or_default(), "2026-10");
        assert_eq!(heads.get(&undated.id).map(|label| label.clone()).unwrap_or_default(), "No date");
    }

    #[test]
    fn group_head_labels_stays_empty_while_grouping_is_off() {
        let rows: Vec<(i64, i64, u32, std::sync::Arc<Task>)> = vec![(7, 0, 0, std::sync::Arc::new(Task::default()))];
        assert!(
            group_head_labels(CardFilter::default(), &rows, "2026-10-07T00:00:00Z").is_empty(),
            "manual order prints no bucket headers"
        );
    }
}
