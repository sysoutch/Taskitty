//! Desktop shell: window controls, export files, external links, clipboard.

use super::*;

pub async fn minimize_window() -> Result<(), String> {
    invoke("minimize_window", Map::new()).await
}
pub async fn start_window_drag() -> Result<(), String> {
    invoke("start_window_drag", Map::new()).await
}
pub async fn toggle_window_maximized() -> Result<bool, String> {
    invoke("toggle_window_maximized", Map::new()).await
}
pub async fn window_is_maximized() -> Result<bool, String> {
    invoke("window_is_maximized", Map::new()).await
}
pub async fn close_window() -> Result<(), String> {
    invoke("close_window", Map::new()).await
}

/// `save_export_file(filename, content)` → desktop only: writes an export into
/// the Downloads folder (sanitised name, never overwriting) and returns its path.
pub async fn save_export_file(filename: &str, content: &str) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("filename".into(), Value::String(filename.to_string()));
    args.insert("content".into(), Value::String(content.to_string()));
    invoke("save_export_file", args).await
}

/// `reveal_export_file(path)` → selects a saved export in Explorer/Finder.
pub async fn reveal_export_file(path: String) -> Result<(), String> {
    invoke("reveal_export_file", one("path", Value::String(path))).await
}

/// `open_external_url(url)` → opens a validated http(s) link in the system browser.
/// The browser preview has no shell, so it opens a new tab without an opener.
pub async fn open_external(url: String) -> Result<(), String> {
    if !is_tauri() {
        let window = web_sys::window().ok_or("no window available")?;
        window
            .open_with_url_and_target_and_features(&url, "_blank", "noopener,noreferrer")
            .map_err(|e| js_err_brief(&e))?;
        return Ok(());
    }
    invoke("open_external_url", one("url", Value::String(url))).await
}

/// Copies text to the system clipboard via `navigator.clipboard` (the WebView2/
/// Chromium shell provides it without an extra permission prompt).
pub async fn copy_to_clipboard(text: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or_else(|| "no window available".to_string())?;
    let clipboard = window.navigator().clipboard();
    JsFuture::from(clipboard.write_text(text))
        .await
        .map_err(|e| format!("could not copy to clipboard ({e:?})"))?;
    Ok(())
}
