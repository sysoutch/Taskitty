# Task: voice input icon instead of "+" next to "add new task" textfield when field is empty, when text is entered show a "send" icon. the voice input should record audio input over a specific mic input (fetch dynamically), then it should transcribe it to text (id=133)

> Exported from Taskitty at `2026-09-13T13:47:03.922Z`.

- **State:** doing
- **List:** Doing (id=6)
- **Added:** 2026-09-11T01:16:16.653Z
- **Start:** 2026-09-13T00:00:00Z
- **Due:** 2026-09-20T00:00:00Z
- **Tags:** Feature, Improvement, UI review
- **Members:** @Rainer

## Description

plan this feature together maybe. if there is no easy solution i can help you integrate this with comfyui. i already have this set up elsewhere

## Comments (7)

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

