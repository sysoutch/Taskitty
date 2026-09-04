//! Taskitty's separate blog-post drafting view. It intentionally does not
//! replace Unity's diary panel or the existing Notes workspace.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use leptos::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::app::{event_target_value, set_status, AppModel};

/// Example blog post bundled with the app. Reading it in at build time through
/// `include_str!` keeps it available on Tauri desktop and plain browser WASM
/// without any runtime file access. The first `# heading` supplies the title;
/// everything after it is used as the article body.
const INTRO_POST_MARKDOWN: &str = include_str!("../res/templates/blog-intro-post.md");

/// Splits an intro preset into its `# Title` heading and remaining body.
fn split_intro_post(markdown: &str) -> (String, String) {
    let mut lines = markdown.lines();
    for line in &mut lines {
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        match trimmed.strip_prefix("# ") {
            Some(title) => {
                return (title.trim().to_string(), lines.collect::<Vec<_>>().join("\n").trim().to_string())
            }
            None => break, // First non-empty line is not a heading: keep the whole file as body.
        }
    }
    (String::new(), markdown.to_string())
}

fn js_error(value: JsValue) -> String {
    value.as_string().unwrap_or_else(|| format!("{value:?}"))
}

/// Calls the URageNet post API using its documented Basic-auth application
/// password scheme. Credentials remain in reactive in-memory UI state only.
async fn publish_post(
    endpoint: String,
    username: String,
    application_password: String,
    title: String,
    content: String,
    status: String,
    image: String,
    date: String,
) -> Result<String, String> {
    let endpoint = endpoint.trim().to_string();
    if !(endpoint.starts_with("https://")
        || endpoint.starts_with("http://localhost")
        || endpoint.starts_with("http://127.0.0.1"))
    {
        return Err("Use an HTTPS post endpoint (or localhost while developing)".into());
    }
    let headers = web_sys::Headers::new().map_err(js_error)?;
    headers.set("Content-Type", "application/json").map_err(js_error)?;
    headers.set("Accept", "application/json").map_err(js_error)?;
    let encoded = STANDARD.encode(format!("{}:{}", username.trim(), application_password));
    headers.set("Authorization", &format!("Basic {encoded}")).map_err(js_error)?;
    // Match URageNet Admin's post contract exactly. The server currently has
    // defaults for these fields, but deployed schemas may validate them as
    // required; omitting them caused Sequelize's opaque 500 "Validation error".
    let date = if date.trim().is_empty() {
        js_sys::Date::new_0().to_iso_string().as_string()
            .ok_or("Could not create the post publication date")?
    } else {
        date.trim().to_string()
    };
    let payload = serde_json::json!({
        "title": title,
        "content": content,
        "image": image.trim(),
        "date": date,
        "status": status,
    });
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    init.set_headers(&headers);
    init.set_body(&JsValue::from_str(&payload.to_string()));
    let request = web_sys::Request::new_with_str_and_init(&endpoint, &init).map_err(js_error)?;
    let window = web_sys::window().ok_or("Could not access the application window")?;
    let response: web_sys::Response = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(js_error)?
        .dyn_into()
        .map_err(js_error)?;
    let http_status = response.status();
    let body = JsFuture::from(response.text().map_err(js_error)?)
        .await
        .map_err(js_error)?
        .as_string()
        .unwrap_or_default();
    if !response.ok() {
        let detail = serde_json::from_str::<serde_json::Value>(&body).ok().map(|value| {
            let summary = value.get("error").or_else(|| value.get("message"))
                .and_then(|value| value.as_str()).unwrap_or("The server did not provide an error message");
            let fields = value.get("details").and_then(|value| value.as_array()).map(|details| {
                details.iter().filter_map(|detail| {
                    let path = detail.get("path").and_then(|value| value.as_str())?;
                    let message = detail.get("message").and_then(|value| value.as_str()).unwrap_or("is invalid");
                    Some(format!("{path}: {message}"))
                }).collect::<Vec<_>>().join("; ")
            }).filter(|fields| !fields.is_empty());
            fields.map(|fields| format!("{summary} ({fields})")).unwrap_or_else(|| summary.to_string())
        }).unwrap_or_else(|| {
            let trimmed = body.trim();
            if trimmed.is_empty() { "The server did not provide an error message".to_string() }
            else { trimmed.chars().take(500).collect() }
        });
        return Err(format!("Publishing failed ({http_status}): {detail}"));
    }
    let response = serde_json::from_str::<serde_json::Value>(&body).ok();
    let stored_status = response.as_ref().and_then(|value| value.get("status")).and_then(|value| value.as_str());
    if let Some(stored_status) = stored_status {
        if stored_status != status {
            return Err(format!("The server saved this as {stored_status}, not the requested {status}. Check the deployed URageNet post route."));
        }
    }
    let slug = response.and_then(|value| value.get("slug").and_then(|value| value.as_str()).map(str::to_owned));
    let label = match status.as_str() {
        "draft" => "Draft uploaded",
        "private" => "Private post published",
        _ => "Post published",
    };
    Ok(slug.map(|slug| format!("{label} as {slug}")).unwrap_or_else(|| label.to_string()))
}

pub fn BlogArea(m: AppModel) -> impl IntoView {
    let title = RwSignal::new(String::new());
    let content = RwSignal::new(String::new());
    let status = RwSignal::new("public".to_string());
    let publish_date = RwSignal::new(String::new());
    let image = RwSignal::new(String::new());
    let show_preview = RwSignal::new(true);
    let endpoint = RwSignal::new("https://your-page.com/api/posts".to_string());
    let username = RwSignal::new(String::new());
    let application_password = RwSignal::new(String::new());
    view! { <main class="blog-view">
        <header class="blog-head"><div><span class="eyebrow">Publishing studio</span><h2>Blog post</h2><p class="muted">Write in Markdown, inspect the rendered article, then publish directly to your configured endpoint.</p></div><div class="blog-head-meta"><span>{move || format!("{} words", content.get().split_whitespace().count())}</span><span>{move || format!("~{} min read", (content.get().split_whitespace().count().max(1) + 199) / 200)}</span></div></header>
        <section class="blog-workbench">
            <div class="blog-writing">
                <label class="field blog-title-field"><span>Title</span><input placeholder="Give the post a clear title" prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev)) /></label>
                <div class="blog-editor-head"><div><span class="field-label">Content</span><span class="muted small">Markdown source</span></div>{move || (title.get().trim().is_empty() && content.get().trim().is_empty()).then(|| view! { <button class="btn quiet" type="button" on:click=move |_| { let m2 = m; let (preset_title, preset_content) = split_intro_post(INTRO_POST_MARKDOWN); title.set(preset_title); content.set(preset_content); show_preview.set(true); set_status(m2, "Intro post loaded from the bundled preset — edit it or clear both fields to start your own"); }>{"Start with intro post"}</button> })}<button class="btn quiet" type="button" on:click=move |_| show_preview.update(|shown| *shown = !*shown)>{move || if show_preview.get() { "Hide preview" } else { "Show preview" }}</button></div>
                <div class="blog-editor-grid" class:single-pane=move || !show_preview.get()>
                    <label class="blog-source"><span class="sr-only">Markdown source</span><textarea placeholder="# Start writing…\n\nUse Markdown for headings, links, lists, code, and images." prop:value=move || content.get() on:input=move |ev| content.set(event_target_value(&ev))></textarea></label>
                    {move || show_preview.get().then(|| view! { <section class="blog-preview"><div class="preview-label">Frontend preview</div><article class="markdown-preview" inner_html=move || crate::markdown::render(&content.get())></article></section> })}
                </div>
                <div class="blog-local-actions"><button class="btn quiet" type="button" on:click=move |_| { let m2=m; let post_title=title.get().trim().to_string(); let post_content=content.get(); if post_title.is_empty() { set_status(m2, "Blog post title is required"); return; } leptos::task::spawn_local(async move { match crate::ipc::create_note(format!("Blog draft: {post_title}"), Some(post_content)).await { Ok(_) => set_status(m2, "Blog draft saved in Taskitty Notes"), Err(e) => set_status(m2, format!("Could not save blog draft: {e}")), } }); }>{"Save a local Taskitty draft"}</button><span class="muted small">{"Local drafts never leave your workspace."}</span></div>
            </div>
            <aside class="blog-publish-card">
                <div class="blog-card-heading"><span class="eyebrow">Post settings</span><h3>Ready to publish</h3></div>
                <label class="field"><span>Status</span><select on:change=move |ev| status.set(event_target_value(&ev))><option value="public">Public (everyone)</option><option value="private">Private (logged-in only)</option><option value="draft">Draft (admin only)</option></select></label>
                <label class="field"><span>Publish date & time</span><input type="datetime-local" prop:value=move || publish_date.get() on:input=move |ev| publish_date.set(event_target_value(&ev)) /><small>{"Leave empty to publish immediately. A future public date is scheduled by URageNet."}</small></label>
                <label class="field"><span>Cover image URL</span><input type="url" placeholder="https://…/cover.png" prop:value=move || image.get() on:input=move |ev| image.set(event_target_value(&ev)) /><small>{"Optional external cover. Uploading files to the media library is not implemented here yet."}</small></label>
                {move || (!image.get().trim().is_empty()).then(|| view! { <img class="blog-cover-preview" src=image.get() alt="Cover preview" /> })}
                <button class="btn primary blog-publish-button" type="button" on:click=move |_| { let m2=m; let endpoint=endpoint.get(); let user=username.get(); let password=application_password.get(); let post_title=title.get().trim().to_string(); let post_content=content.get(); let post_status=status.get(); let post_image=image.get(); let post_date=publish_date.get(); if post_title.is_empty() || post_content.trim().is_empty() || user.trim().is_empty() || password.trim().is_empty() { set_status(m2, "Title, content, username, and application password are required"); return; } let verb = match post_status.as_str() { "draft" => "Uploading draft…", "private" => "Publishing private post…", _ => "Publishing post…" }; set_status(m2, verb); leptos::task::spawn_local(async move { match publish_post(endpoint, user, password, post_title, post_content, post_status, post_image, post_date).await { Ok(message) => set_status(m2, message), Err(error) => set_status(m2, error), } }); }>{move || match status.get().as_str() { "draft" => "Upload draft", "private" => "Publish privately", _ => "Publish publicly" }}</button>
                <details class="blog-api"><summary>Connection settings</summary><p class="muted small">{"Uses HTTP Basic application-password authentication. These credentials are only kept in this open window."}</p><label class="field"><span>Posts endpoint</span><input type="url" prop:value=move || endpoint.get() on:input=move |ev| endpoint.set(event_target_value(&ev)) /></label><label class="field"><span>Username</span><input autocomplete="username" prop:value=move || username.get() on:input=move |ev| username.set(event_target_value(&ev)) /></label><label class="field"><span>Application password</span><input type="password" autocomplete="current-password" prop:value=move || application_password.get() on:input=move |ev| application_password.set(event_target_value(&ev)) /></label></details>
            </aside>
        </section>
    </main> }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intro_post_splits_title_and_body() {
        let (title, body) = split_intro_post(INTRO_POST_MARKDOWN);
        assert_eq!(title, "Welcome to the Blog — your first post from Taskitty");
        // The heading is consumed by the title field; the body must not repeat it.
        assert!(!body.contains("# Welcome to the Blog"));
        assert!(body.starts_with("Hello, and welcome!"));
        assert!(body.contains("Before you publish"));
    }

    #[test]
    fn post_without_heading_keeps_full_text() {
        let (title, body) = split_intro_post("\nno heading here\n");
        assert!(title.is_empty());
        assert_eq!(body, "\nno heading here\n");
    }
}
