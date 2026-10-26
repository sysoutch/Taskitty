//! List columns: the column view, card add/combine/rename flows, column
//! snapshots and default list/tag presets.

use super::*;

pub(super) async fn add_list_flow(m: AppModel, board_id: i64, name: String) {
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
pub(super) fn ListView(m: AppModel, lid: i64) -> AnyView {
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

pub(super) async fn add_task_flow(m: AppModel, list_id: i64, name: String, images: Vec<String>) {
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
pub(super) async fn combine_tasks_flow(m: AppModel) {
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

pub(super) async fn commit_rename_list(m: AppModel, id: i64) {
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

pub(super) async fn remove_list_flow(m: AppModel, id: i64) {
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
pub(super) const CARD_WINDOW_INITIAL_ROWS: usize = 16;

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
pub(super) fn column_rows(m: &AppModel, lid: i64) -> Vec<(i64, i64, u32, Arc<Task>)> {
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
pub(super) fn column_render(m: &AppModel, lid: i64) -> bool {
    let _ = (m, lid);
    true
}

pub(super) fn TagPreset(m: AppModel, board_id: i64) -> impl IntoView {
    let importing = RwSignal::new(false);
    view! { <button class="btn quiet preset-tags" type="button" disabled=move || importing.get() on:click=move |_| {
        importing.set(true); let m2 = m.clone(); leptos::task::spawn_local(async move { import_default_tags(m2, board_id).await; importing.set(false); });
    }>{move || if importing.get() { "Importing tags…" } else { "Import default tags" }}</button> }
}

pub(super) async fn import_default_tags(m: AppModel, board_id: i64) {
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
pub(super) fn column_list_keys(m: AppModel) -> Vec<i64> {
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
pub(super) fn focused_list_id(m: AppModel) -> Option<i64> {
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
pub(super) fn FocusedListFooter(m: AppModel) -> AnyView {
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
pub(super) fn column_name_now(m: &AppModel, lid: i64) -> String {
    m.column_space
        .get()
        .iter()
        .find(|(id, _)| *id == lid)
        .map(|(_, cs)| cs.name.clone())
        .unwrap_or_default()
}

/// The column's top-border style from the live row space (card 149 list colors can change while the shell is alive).
pub(super) fn column_top_color_now(m: &AppModel, lid: i64) -> String {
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
pub(super) fn group_head_now(m: &AppModel, lid: i64, task_id: i64) -> String {
    m.column_space
        .get()
        .iter()
        .find(|(id, _)| *id == lid)
        .and_then(|(_, cs)| cs.group_heads.get(&task_id).map(|label| label.clone()))
        .unwrap_or_default()
}

/// The list currently in per-list search mode (list-header Search button), if its
/// column still exists in the row space — a stale target never reopens the field.
pub(super) fn list_search_active(m: &AppModel) -> Option<i64> {
    let lid = m.list_search_target.get()?;
    if m.column_space.get().iter().any(|(id, _)| *id == lid) {
        Some(lid)
    } else {
        None
    }
}

/// The badge count: the authoritative total without an active filter or per-list search (resident cards may be a prefix only), matched resident rows with one.
pub(super) fn column_badge_now(m: &AppModel, lid: i64) -> String {
    let f = m.card_filter.get();
    let searching = list_search_active(m) == Some(lid);
    match m.column_space.get().iter().find(|(id, _)| *id == lid) {
        Some((_, cs)) if !searching && f.active_count() == 0 => cs.task_total.to_string(),
        Some((_, cs)) => cs.rows.len().to_string(),
        None => String::new(),
    }
}

/// `lid`'s hidden flag from the live row space (menu label + toggle handler read it at event time).
pub(super) fn column_is_hidden(m: &AppModel, lid: i64) -> bool {
    m.column_space
        .get()
        .iter()
        .any(|(id, cs)| *id == lid && cs.hidden)
}

/// True while a card resident in this column's row space is being dragged (the window expands to the full column so drops keep targets).
pub(super) fn dragging_from(m: &AppModel, rows: &[(i64, i64, u32, Arc<Task>)]) -> bool {
    m.dragging_task
        .get()
        .is_some_and(|dragged| rows.iter().any(|(id, _, _, _)| *id == dragged))
}

/// Unity's empty-board workflow preset.  Keeping the action on an empty board
/// prevents an accidental duplicate workflow; users can still add individual
/// columns through the normal header control once a board has any list.
pub(super) fn EmptyBoardPreset(m: AppModel, board_id: i64) -> impl IntoView {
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
pub(super) const DEFAULT_LIST_TEMPLATE: &str = include_str!("../../res/templates/lists.json");

pub(super) fn default_list_template() -> Result<Vec<String>, String> {
    serde_json::from_str(DEFAULT_LIST_TEMPLATE)
        .map_err(|e| format!("default list template is invalid: {e}"))
}

/// Resolves the three workflow routing targets by list name so reordering or
/// extending the template can never silently rebind a state to the wrong lane
/// (card 157: positional indices once pointed "doing" at Under Review).
pub(super) fn preset_workflow_targets(created: &[(String, i64)]) -> Option<(i64, i64, i64)> {
    let id_of = |name: &str| {
        created
            .iter()
            .find(|(list_name, _)| list_name == name)
            .map(|(_, id)| *id)
    };
    Some((id_of("Done")?, id_of("Doing")?, id_of("On Hold")?))
}

pub(super) async fn import_default_list_preset(m: AppModel, board_id: i64) {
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
pub(super) fn should_show_parked_cards_note(is_parked: bool, task_total: i64, filter_active: bool) -> bool {
    is_parked && task_total > 0 && !filter_active
}
