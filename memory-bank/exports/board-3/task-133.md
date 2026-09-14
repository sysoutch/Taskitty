# Task: voice input icon instead of "+" next to "add new task" textfield when field is empty, when text is entered show a "send" icon. the voice input should record audio input over a specific mic input (fetch dynamically), then it should transcribe it to text (id=133)

> Exported from Taskitty at `2026-09-14T18:06:33.790Z`.

- **State:** doing
- **List:** Doing (id=6)
- **Added:** 2026-09-11T01:16:16.653Z
- **Start:** 2026-09-13T00:00:00Z
- **Due:** 2026-09-20T00:00:00Z
- **Tags:** Feature, Improvement, UI review
- **Members:** @Rainer

## Description

Implement native local voice as Taskitty's default voice pipeline while preserving ComfyUI as an optional STT backend.

Deliverables:
- Keep dynamic microphone discovery, selected-input recording, audio preview, and typed send behavior.
- Add an explicit Voice backend setting. Default to Native local; retain ComfyUI as opt-in.
- Decode/resample captured audio locally and run Whisper through whisper-rs/whisper.cpp without Python or a server.
- Add managed local model status and user-triggered download controls. Never silently download multi-gigabyte models at startup.
- Add Kokoro ONNX speech synthesis in Rust and optional spoken transcription confirmation.
- Keep model files outside the Unity-compatible SQLite workspace and document their local data layout.
- Validate native/backend and frontend builds; perform packaged desktop microphone, transcription, and TTS verification when local model files are available.

## Comments (13)

> **Rainer** — 2026-09-13T09:16:15.399Z
> Started implementation. I will add microphone discovery and recording to the empty quick-add control, transcribe locally when the browser supports Web Speech, and preserve typed task submission with a send control.

> **Rainer** — 2026-09-13T09:22:07.757Z
> Implemented the first voice-input slice in frontend/src/board.rs and board/_kanban.scss: empty quick-add now shows a Mic icon, typed drafts show Send, microphone permission enables dynamic input enumeration, the user selects an input, and Chromium speech recognition is started with that exact captured audio track. Unsupported selected-track transcription fails clearly rather than silently using the system-default mic. Verification: cargo check -p taskitty-frontend --target wasm32-unknown-unknown; npm.cmd run css; npm.cmd run wasm; npm.cmd run dist-css all completed successfully (existing warnings only). Live microphone/transcription validation remains required.

> **Rainer** — 2026-09-13T09:37:32.682Z
> Investigated live report: the prior toast was emitted from SpeechRecognition.onend regardless of whether any result arrived, so it falsely claimed a transcript was ready. Updated board.rs to track result/error state: a real result alone produces the ready-to-send toast; silence now says no speech was transcribed; browser errors surface their error code. Inspected C:\Files\URageNow\comfyui-workflows\3d\3dmodel_redone.json: it is a Hunyuan 3D workflow and has no audio/Whisper transcription nodes or endpoint to integrate. Rebuilt successfully: frontend cargo check, css, wasm, and dist-css (existing warnings only).

> **Rainer** — 2026-09-13T09:38:26.539Z
> Located the relevant local workflow at C:\Files\URageNow\comfyui-workflows\audio\stt\stt.json. It is a ComfyUI-Whisper graph: LoadAudio upload -> Apply Whisper (large-v3-turbo, English) -> text/alignment previews, so it provides the intended transcription path. Read-only connection probe to the user-specified host 192.168.1.37:8188 timed out; cannot yet upload audio, inspect object_info, or verify the Comfy API contract from this machine. Need the exposed ComfyUI port/firewall route before wiring and validating the integration.

> **Rainer** — 2026-09-13T09:50:38.523Z
> Changed the interaction to recording-first: selected mic -> Record -> visible Recording state with Stop -> a playable attached audio preview with Remove and explicit Transcribe controls. Removed automatic speech-recognition invocation from the record path. The saved Blob is retained for the future ComfyUI upload; Transcribe currently reports that ComfyUI is not connected because 192.168.1.37:8188 remains unreachable. Verification passed: cargo check -p taskitty-frontend --target wasm32-unknown-unknown; npm.cmd run css; npm.cmd run wasm; npm.cmd run dist-css (existing warnings only).

> **Rainer** — 2026-09-13T10:41:58.469Z
> Live ComfyUI verification succeeded at http://192.168.1.37:8188: ComfyUI 0.3.50 is reachable and the installed Apply Whisper node accepts AUDIO plus model large-v3-turbo and optional language/prompt. Implemented native transcribe_audio proxy: validates an http(s) endpoint and a 20 MB cap, uploads recorded WebM to /upload/audio, queues the LoadAudio -> Apply Whisper graph, polls history, and returns node 2 text to the quick-add draft. The visible audio preview now wraps player and actions vertically so Transcribe remains inside the column. Added reqwest; cargo check -p taskitty and frontend/WASM/CSS/dist builds pass (existing frontend warnings only). Packaged-desktop microphone + end-to-end transcription still need live verification.

> **Rainer** — 2026-09-13T10:47:43.582Z
> Implemented configurable ComfyUI STT connection and corrected the audio upload endpoint. ComfyUI URL now defaults to http://127.0.0.1:8188, persists user changes in Settings > Voice & AI, and provides a bounded /24 LAN scanner for instances on port 8188. Transcription now uploads through stock ComfyUI /upload/image with multipart field image (instead of unsupported /upload/audio), then queues the supplied stt.json LoadAudio -> Apply Whisper graph. Native backend, WASM frontend, CSS, and bundled frontend builds pass. Runtime recording/transcription still needs verification after the desktop app is rebuilt/restarted.

> **Rainer** — 2026-09-14T16:34:07.191Z
> Expanded scope from the 2026-09-14 product decision: native local Whisper STT plus Kokoro ONNX TTS will be the default voice backend; ComfyUI remains opt-in. Model installation will be explicit rather than an automatic multi-gigabyte startup download. Implementing against current whisper-rs and kokoro-en APIs.

> **Rainer** — 2026-09-14T16:58:27.963Z
> Implemented the native-local voice pipeline as the default while preserving ComfyUI as an optional STT backend.
> 
> - Added src-tauri/src/voice.rs with managed model status/download, whisper-rs large-v3-turbo transcription, kokoro-en quantized ONNX synthesis, PCM/WAV validation, atomic model downloads, input limits, and process-level model caches.
> - WebView recording now decodes MediaRecorder audio locally, mixes/resamples to 16 kHz mono PCM, and sends that stable WAV contract to native Whisper. ComfyUI still receives the original WebM only when explicitly selected.
> - Voice command normalization turns phrases such as "Create a card called Buy milk" into an editable title. It deliberately preserves review + explicit send instead of creating cards on uncertain recognition.
> - Settings > Voice & AI defaults to Native local, retains ComfyUI selection/URL/network discovery, shows local model readiness and an explicit ~1.7 GB install action, and offers Kokoro spoken confirmation with either STT backend.
> - Models and preferences remain outside the Unity-compatible workspace database. README.md and memory-bank/techContext.md document the architecture.
> 
> Verification: cargo check succeeded for native backend and wasm frontend; cargo test -p taskitty --lib passed 35/35; cargo test -p taskitty-frontend passed 56/56; CSS/WASM/dist builds succeeded; release taskitty.exe built successfully. Real packaged-desktop CDP pass voice-settings-native-shipping confirmed selectedBackend=native, Voice & AI active, spoken confirmation aria-pressed=true, local model install action visible, ComfyUI fallback visible, and zero console events; screenshot: test-results/desktop-e2e/voice-settings-native-shipping/02-native-voice.png. Native models were intentionally not downloaded, so real microphone -> Whisper inference -> Kokoro playback remains unverified and the card stays Doing.

> **Rainer** — 2026-09-14T16:59:31.887Z
> Final rebuilt executable rechecked after lifecycle hardening: desktop pass voice-settings-native-final-build reports native default, spoken confirmation aria-pressed=true, model installer and ComfyUI fallback visible, and zero console events. The hidden verification window was closed; taskitty-api remains running. Card remains Doing only for real installed-model microphone/STT/TTS verification.

> **Rainer** — 2026-09-14T17:06:57.192Z
> Installing the requested native Whisper/Kokoro model files now and adding voice-command LLM providers. Scope: keep the deterministic local parser as the privacy-first default, add Ollama and OpenAI-compatible endpoints for draft-title interpretation, store provider credentials in the OS credential vault, and preserve explicit review before card creation.

> **Rainer** — 2026-09-14T17:56:16.078Z
> Check the state of the latest comment and also implement support for lm studio and llama.cpp

> **Rainer** — 2026-09-14T17:56:48.151Z
> .. also local whisper says it is transcribing but then nothing happens. no errors

