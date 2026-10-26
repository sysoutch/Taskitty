//! Status toasts: plain, busy, error and export notifications.

use super::*;

// ---------------------------------------------------------------------------
// Shared helpers & flows (all take `AppModel` by value — it is `Copy`)
// ---------------------------------------------------------------------------

pub fn set_status(m: AppModel, msg: impl Into<String>) {
    set_status_for(m, msg.into(), 6_000);
}

/// Status for an in-flight operation (e.g. local Whisper transcription). Unlike
/// `set_status` it is not cleared after a few seconds: the message stays until
/// a newer status replaces it, so long-running work never looks dead. The
/// safety timeout only fires when nothing else updated the status first.
pub fn set_busy_status(m: AppModel, msg: impl Into<String>) {
    set_status_for(m, msg.into(), 15 * 60_000);
}

/// Status for a failed operation. Errors stay visible long enough to be read —
/// the default six-second toast was routinely missed next to slow workflows.
pub fn set_error_status(m: AppModel, msg: impl Into<String>) {
    set_status_for(m, msg.into(), 30_000);
}

/// Platform name of the file manager for the export toast's action.
pub(super) fn reveal_label() -> &'static str {
    let platform = web_sys::window().and_then(|w| w.navigator().platform().ok()).unwrap_or_default().to_ascii_lowercase();
    if platform.contains("mac") { "Show in Finder" } else if platform.contains("win") { "Show in Explorer" } else { "Show in folder" }
}

/// Reports a saved export with a "Show in Explorer" action; kept up a little
/// longer than a plain status so the button can actually be reached.
pub fn set_export_status(m: AppModel, msg: impl Into<String>, path: String) {
    set_status_for(m, msg.into(), 12_000);
    m.export_notice.set(Some(path));
}

pub(super) fn set_status_for(m: AppModel, msg: String, timeout_ms: i32) {
    // A fresh message replaces any pending "Go there…" action so a stale jump
    // target can never surface next to an unrelated toast.
    m.move_notice.set(None);
    m.export_notice.set(None);
    m.status.set(msg);
    m.status_gen
        .update(|generation| *generation = generation.wrapping_add(1));
    let generation = m.status_gen.get_untracked();
    if let Some(window) = web_sys::window() {
        let callback = Closure::once_into_js(move || {
            if m.status_gen.get_untracked() == generation {
                m.status.set(String::new());
            }
        });
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            callback.unchecked_ref(),
            timeout_ms,
        );
    }
}
