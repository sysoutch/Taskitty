//! Brand assets and appearance preferences: themes, wordmarks, accents,
//! header text colours, notification style and voice settings storage.

use super::*;

// ---------------------------------------------------------------------------
// Brand assets
// ---------------------------------------------------------------------------

/// The Taskitty cat logo (`res/svgs/taskitty-cat-logo.svg`) as a data URL for
/// an `<img>` element.
///
/// Embedded with `include_bytes!` at compile time so the mark needs no static
/// asset pipeline (Trunk public dir / Tauri asset protocol) to display — it
/// works identically under `trunk serve` and in the embedded dist bundle.
pub(super) fn cat_logo_src() -> String {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let bytes = include_bytes!("../../res/svgs/taskitty-cat-logo.svg");
    format!("data:image/svg+xml;base64,{}", STANDARD.encode(bytes))
}

/// The Taskitty wordmark as a data URL for an `<img>` element. Same compile-
/// time embedding as [`cat_logo_src`]: no static asset pipeline needed, renders
/// identically under `trunk serve` and in the embedded dist bundle.
///
/// Three variants ship: `res/taskitty-text.png` (blue "TASK"),
/// `res/taskitty-text2.png` (yellow "TASK") and `res/taskitty-text3.png`
/// (green "TASK"). An explicit [`WORDMARK_OPTIONS`] choice wins; `"auto"`
/// follows the active theme — blue for the warm Taskitty family, green for
/// Taskitty Green, yellow everywhere else.
pub(super) fn taskitty_wordmark_src(theme: &str, wordmark: &str) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let bytes: &[u8] = match wordmark {
        "blue" => include_bytes!("../../res/taskitty-text.png"),
        "yellow" => include_bytes!("../../res/taskitty-text2.png"),
        "green" => include_bytes!("../../res/taskitty-text3.png"),
        _ => match theme {
            "taskitty" | "taskitty-orange" => include_bytes!("../../res/taskitty-text.png"),
            "taskitty-green" => include_bytes!("../../res/taskitty-text3.png"),
            _ => include_bytes!("../../res/taskitty-text2.png"),
        },
    };
    format!("data:image/png;base64,{}", STANDARD.encode(bytes))
}

/// Wordmark variants offered in Settings → Appearance: `(stored value, label)`.
/// `"auto"` keeps the per-theme default from [`taskitty_wordmark_src`].
pub(super) const WORDMARK_OPTIONS: [(&str, &str); 4] = [
    ("auto", "Auto"),
    ("blue", "Blue"),
    ("yellow", "Yellow"),
    ("green", "Green"),
];

pub(super) fn is_known_wordmark(wordmark: &str) -> bool {
    WORDMARK_OPTIONS.iter().any(|(key, _)| *key == wordmark)
}

/// Notification styles offered in Settings → Appearance: `(stored value, label)`.
/// `"kitty"` is the default — the hover-overlay toast shows the sidekitty sticker
/// speaking the message from a speech bubble; `"classic"` keeps the plain
/// text-only card.
pub(super) const NOTIFICATION_OPTIONS: [(&str, &str); 2] =
    [("kitty", "Kitty Notifications"), ("classic", "Classic")];

pub(super) fn is_known_notification_style(style: &str) -> bool {
    NOTIFICATION_OPTIONS.iter().any(|(key, _)| *key == style)
}

/// Every selectable theme in display order: `(data-theme value, label)`. All
/// are light palettes; dark mode is a separate toggle (see `dark_mode`) that
/// derives each theme's dark palette from its `--hue`/`--accent` tokens. The
/// old `-blue` variants were retired once accent became a per-theme setting —
/// saved values for them migrate onto the base theme with an accent override
/// (see [`normalize_saved_theme`]).
pub(super) const THEME_OPTIONS: [(&str, &str); 6] = [
    ("paper", "Paper"),
    ("taskitty", "Taskitty"),
    ("taskitty2", "Taskitty Blue"),
    ("taskitty-orange", "Taskitty Orange"),
    ("taskitty-purple", "Taskitty Purple"),
    ("taskitty-green", "Taskitty Green"),
];

pub(super) fn is_known_theme(theme: &str) -> bool {
    THEME_OPTIONS.iter().any(|(key, _)| *key == theme)
}

/// Maps legacy saved values onto their current names: the old `honey*` ids
/// from before the Taskitty family rename, the removed standalone dark themes
/// (midnight/ocean/forest) onto the light theme of the same hue family, and
/// the retired `-blue` variants onto their base theme now that accent is a
/// separate setting. The second tuple element carries the variant's built-in
/// accent so [`App`] can seed it as an explicit override — the user's look
/// survives the merge instead of snapping to the base theme's default accent.
/// Dark mode itself is restored separately via [`load_dark_mode`].
pub(super) fn normalize_saved_theme(raw: &str) -> Option<(String, Option<&'static str>)> {
    let (mapped, accent_seed) = match raw {
        "honey" => ("taskitty", None),
        "honey-blue" | "ocean" => ("taskitty", Some("#1678f9")),
        "honey2" => ("taskitty2", None),
        "honey2-blue" => ("taskitty2", Some("#ffe600")),
        "midnight" => ("taskitty", None),
        "forest" => ("taskitty-green", None),
        "taskitty-blue" => ("taskitty", Some("#1678f9")),
        "taskitty2-blue" => ("taskitty2", Some("#ffe600")),
        other => (other, None),
    };
    is_known_theme(mapped).then(|| (mapped.to_string(), accent_seed))
}

/// True when a raw saved theme id belongs to the removed standalone dark
/// themes — used to default dark mode ON for those users on their first load.
pub(super) fn is_legacy_dark_theme(raw: &str) -> bool {
    matches!(raw, "midnight" | "ocean" | "forest")
}

/// Dark mode is browser-shell state like the theme: persisted separately so a
/// light theme plus dark mode replaces what used to be standalone dark themes.
pub(super) fn load_dark_mode(legacy_default: bool) -> bool {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item("taskitty.dark").ok().flatten())
        .map(|v| v == "1")
        .unwrap_or(legacy_default)
}

pub const DEFAULT_COMFYUI_URL: &str = "http://127.0.0.1:8188";
pub const DEFAULT_VOICE_BACKEND: &str = "native";

/// Native local inference is the product default. ComfyUI remains available
/// for users who deliberately select their existing server workflow.
pub fn load_voice_backend() -> String {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.voice-backend").ok().flatten())
        .filter(|backend| matches!(backend.as_str(), "native" | "comfyui"))
        .unwrap_or_else(|| DEFAULT_VOICE_BACKEND.into())
}

pub fn save_voice_backend(backend: &str) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let value = if backend == "comfyui" {
                "comfyui"
            } else {
                "native"
            };
            let _ = storage.set_item("taskitty.voice-backend", value);
        }
    }
}

pub fn load_spoken_voice_confirmations() -> bool {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| {
            storage
                .get_item("taskitty.voice-spoken-confirmations")
                .ok()
                .flatten()
        })
        .map(|value| value != "0")
        .unwrap_or(true)
}

pub(super) fn save_spoken_voice_confirmations(enabled: bool) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(
                "taskitty.voice-spoken-confirmations",
                if enabled { "1" } else { "0" },
            );
        }
    }
}

/// Integration endpoints are device-local UI preferences, never workspace data.
pub fn load_comfyui_url() -> String {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.comfyui-url").ok().flatten())
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_COMFYUI_URL.into())
}

pub fn save_comfyui_url(url: &str) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item("taskitty.comfyui-url", url.trim());
        }
    }
}

/// The theme's built-in accent (mirrors the SCSS `--accent` values) — used as
/// the fallback shown by the per-theme accent override picker.
pub(super) fn theme_default_accent(theme: &str) -> &'static str {
    match theme {
        "paper" => "#6055c9",
        "taskitty-orange" => "#1678f9",
        "taskitty-purple" => "#ffe600",
        "taskitty-green" => "#f97316",
        _ => "#f97316", // taskitty, taskitty2 and any unknown fallback
    }
}

/// Curated accent presets offered in Settings → Appearance.
pub(super) const ACCENT_PRESETS: [(&str, &str); 6] = [
    ("#f97316", "Orange"),
    ("#1678f9", "Blue"),
    ("#8470ff", "Violet"),
    ("#2fbf8f", "Green"),
    ("#e5484d", "Red"),
    ("#ec4899", "Pink"),
];

/// Curated header-text presets offered in Settings → Appearance — deep shades
/// that stay readable on the saturated shells, plus light/dark neutrals.
pub(super) const HEADER_TEXT_PRESETS: [(&str, &str); 6] = [
    ("#2e1065", "Deep violet"),
    ("#7c2d12", "Burnt orange"),
    ("#14532d", "Forest green"),
    ("#3730a3", "Indigo"),
    ("#ffffff", "White"),
    ("#1f2933", "Charcoal"),
];

/// The theme's built-in header-text color (mirrors the SCSS `--shell-text`
/// values) — used as the fallback shown by the per-theme override picker.
pub(super) fn theme_default_header_text(theme: &str) -> &'static str {
    match theme {
        "taskitty-purple" => "#2e1065",
        "taskitty-orange" => "#7c2d12",
        "taskitty-green" => "#14532d",
        "paper" => "#1f2933",
        _ => "#2d2609", // taskitty and taskitty2
    }
}

/// The header-text color currently in effect for a theme: its saved override,
/// else the built-in default.
pub(super) fn effective_header_text(theme: &str, overrides: &HashMap<String, String>) -> String {
    overrides
        .get(theme)
        .cloned()
        .unwrap_or_else(|| theme_default_header_text(theme).to_string())
}

pub(super) fn set_header_text_override(m: AppModel, color: String) {
    let mut next = m.header_text_overrides.get();
    next.insert(m.theme.get(), color);
    m.header_text_overrides.set(next);
}

pub(super) fn clear_header_text_override(m: AppModel) {
    let mut next = m.header_text_overrides.get();
    next.remove(&m.theme.get());
    m.header_text_overrides.set(next);
}

/// The accent currently in effect for a theme: its saved override, else the
/// built-in default.
pub(super) fn effective_accent(theme: &str, overrides: &HashMap<String, String>) -> String {
    overrides
        .get(theme)
        .cloned()
        .unwrap_or_else(|| theme_default_accent(theme).to_string())
}

pub(super) fn set_accent_override(m: AppModel, color: String) {
    let mut next = m.accent_overrides.get();
    next.insert(m.theme.get(), color);
    m.accent_overrides.set(next);
}

pub(super) fn clear_accent_override(m: AppModel) {
    let mut next = m.accent_overrides.get();
    next.remove(&m.theme.get());
    m.accent_overrides.set(next);
}

/// Applies (or clears) the per-theme accent override on `<html>`. Inline custom
/// properties beat every `data-theme` rule, so overriding these four variables
/// re-skins buttons, links and highlights for the active theme. Hover/gradient
/// shades are derived with `color-mix`, matching how the SCSS themes relate
/// their accent variants to each other.
pub(super) fn apply_accent_override(_theme: &str, color: Option<&str>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    // `document_element()` returns a generic `Element`; the inline `style` getter is
    // only generated on `HtmlElement`, so downcast before touching custom properties.
    let Some(root) = window
        .document()
        .and_then(|document| document.document_element())
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let style = root.style();
    match color {
        Some(c) => {
            let _ = style.set_property("--accent", c);
            // Text on a solid accent fill (checked toggles, card 284) must stay
            // readable for any picked color, e.g. a bright yellow.
            let _ = style.set_property("--on-accent", on_accent_color(c));
            let _ = style.set_property(
                "--accent-hover",
                &format!("color-mix(in srgb, {c} 82%, white)"),
            );
            let _ = style.set_property(
                "--accent-gradient-start",
                &format!("color-mix(in srgb, {c} 76%, white)"),
            );
            let _ = style.set_property(
                "--accent-gradient-end",
                &format!("color-mix(in srgb, {c} 82%, black)"),
            );
        }
        None => {
            for prop in [
                "--accent",
                "--accent-hover",
                "--accent-gradient-start",
                "--accent-gradient-end",
                "--on-accent",
            ] {
                let _ = style.remove_property(prop);
            }
        }
    }
}

/// Dark or white text for a `#rrggbb` fill (accent buttons, tag chips), by
/// relative luminance; any other color syntax keeps white text.
pub(crate) fn on_accent_color(color: &str) -> &'static str {
    let hex = color.trim().trim_start_matches('#');
    let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok().map(|v| {
        let c = f64::from(v) / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    });
    match (hex.len(), channel(0), channel(2), channel(4)) {
        (6, Some(r), Some(g), Some(b)) if 0.2126 * r + 0.7152 * g + 0.0722 * b > 0.4 => "#1d1a0a",
        _ => "#fff",
    }
}

/// Per-theme accent overrides loaded from localStorage (JSON map of theme id →
/// `#rrggbb`). Corrupt or missing entries simply fall back to the defaults.
pub(super) fn load_accent_overrides() -> HashMap<String, String> {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.accent-overrides").ok().flatten())
        .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
        .unwrap_or_default()
}

/// Applies (or clears) the per-theme header-text override on `<html>`. The
/// inline `--shell-text` beats every `data-theme` rule; `--shell-soft` is
/// derived from the same color so subtitles and the star button stay in the
/// chosen hue.
pub(super) fn apply_header_text_override(color: Option<&str>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    // Same downcast dance as [`apply_accent_override`]: `style()` only exists on
    // `HtmlElement`, not the generic `Element` returned by `document_element()`.
    let Some(root) = window
        .document()
        .and_then(|document| document.document_element())
        .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    let style = root.style();
    match color {
        Some(c) => {
            let _ = style.set_property("--shell-text", c);
            let _ = style.set_property(
                "--shell-soft",
                &format!("color-mix(in srgb, {c} 78%, transparent)"),
            );
        }
        None => {
            for prop in ["--shell-text", "--shell-soft"] {
                let _ = style.remove_property(prop);
            }
        }
    }
}

/// Per-theme header-text overrides loaded from localStorage (JSON map of theme
/// id → `#rrggbb`). Corrupt or missing entries simply fall back to the defaults.
pub(super) fn load_header_text_overrides() -> HashMap<String, String> {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| storage.get_item("taskitty.header-text").ok().flatten())
        .and_then(|raw| serde_json::from_str::<HashMap<String, String>>(&raw).ok())
        .unwrap_or_default()
}

/// The sidekitty sticker (`res/sidekitty.png`) shown in the sidebar's bottom
/// empty space. Embedded like [`cat_logo_src`].
pub(super) fn sidekitty_src() -> String {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let bytes = include_bytes!("../../res/sidekitty.png");
    format!("data:image/png;base64,{}", STANDARD.encode(bytes))
}
