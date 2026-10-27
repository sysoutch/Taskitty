//! Board export to text/HTML and file downloads.

use super::*;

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

pub(super) fn download_board_export(m: AppModel, board: &Board, html: bool) {
    if html {
        save_export(m, "taskitty-board.html".into(), board_html(board), "HTML");
    } else {
        save_export(m, "taskitty-board.md".into(), board_text(board), "Text");
    }
}

/// Non-blocking pause between programmatic downloads. `std::thread::sleep` is
/// unimplemented on wasm32-unknown-unknown (it panics at runtime), so the wait
/// is a JS timer awaited through a promise instead.
pub(crate) async fn download_delay(ms: u64) {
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

/// `(filename, content)` pairs for [`save_exports`] from a Markdown export.
pub fn export_pairs(files: Vec<crate::ipc::ExportFile>) -> Vec<(String, String)> {
    files.into_iter().map(|f| (f.filename, f.markdown)).collect()
}

/// Delivers exported files and reports them. The desktop app writes them into
/// Downloads itself so the toast can offer "Show in Explorer" for the saved
/// file; the browser preview falls back to ordinary downloads.
pub async fn save_exports(m: AppModel, files: Vec<(String, String)>, what: &str) {
    if files.is_empty() {
        set_status(m, format!("no {what} files to export"));
        return;
    }
    if crate::ipc::is_tauri() {
        let mut saved: Vec<String> = Vec::new();
        for (name, content) in &files {
            match crate::ipc::save_export_file(name, content).await {
                Ok(path) => saved.push(path),
                Err(e) => {
                    set_error_status(m, format!("could not save {what} export: {e}"));
                    return;
                }
            }
        }
        let first = saved[0].clone();
        let shown = first.rsplit(['/', '\\']).next().unwrap_or(&first).to_string();
        let msg = if saved.len() == 1 { format!("Saved {shown} to Downloads") } else { format!("Saved {} {what} files to Downloads", saved.len()) };
        crate::app::set_export_status(m, msg, first);
        return;
    }
    // Multi-file exports can pause on the browser's automatic-downloads
    // permission prompt, so keep a visible hint up while the loop runs.
    if files.len() > 1 {
        set_busy_status(m, format!("Downloading {} {what} files… (allow multiple downloads if prompted)", files.len()));
    }
    for (name, content) in &files {
        if let Err(e) = download_text_file(name, content) {
            set_error_status(m, format!("could not start {what} download: {e}"));
            return;
        }
        download_delay(350).await;
    }
    set_status(m, if files.len() == 1 { format!("{what} export downloaded") } else { format!("{} {what} files downloaded", files.len()) });
}

/// Fire-and-forget [`save_exports`] for one file, for synchronous click handlers.
pub fn save_export(m: AppModel, filename: String, content: String, what: &'static str) {
    leptos::task::spawn_local(async move { save_exports(m, vec![(filename, content)], what).await });
}

pub(super) fn board_text(board: &Board) -> String {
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

pub(super) fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
pub(super) fn board_html(board: &Board) -> String {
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
