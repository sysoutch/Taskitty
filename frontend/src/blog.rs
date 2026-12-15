//! Taskitty's separate blog-post drafting view. It intentionally does not
//! replace Unity's diary panel or the existing Notes workspace.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use leptos::prelude::*;
use std::collections::HashMap;
use taskitty_model::{MediaItem, Note};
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
                return (
                    title.trim().to_string(),
                    lines.collect::<Vec<_>>().join("\n").trim().to_string(),
                )
            }
            None => break, // First non-empty line is not a heading: keep the whole file as body.
        }
    }
    (String::new(), markdown.to_string())
}

/// Title prefix this studio uses when saving local drafts to Notes.
const BLOG_DRAFT_PREFIX: &str = "Blog draft: ";

/// A note is a resumable blog draft when its title starts with "Blog"
/// (case-insensitive), matching the card's contract for saved drafts.
fn is_blog_draft(title: &str) -> bool {
    title.trim_start().to_ascii_lowercase().starts_with("blog")
}

/// The post title stored in a draft note: strips this studio's `Blog draft: `
/// prefix (case-insensitive) so resuming round-trips to the original title;
/// notes without the prefix are used as-is.
fn draft_post_title(note_title: &str) -> String {
    const PREFIX_LOWER: &str = "blog draft: ";
    if note_title.to_ascii_lowercase().starts_with(PREFIX_LOWER) {
        note_title[BLOG_DRAFT_PREFIX.len()..].to_string()
    } else {
        note_title.to_string()
    }
}

/// Loads the resumable local drafts (card 69): workspace notes whose title
/// starts with "Blog". In a plain browser preview without the dev API this
/// quietly resolves to an empty list rather than erroring on every open.
async fn refresh_local_drafts(draft_notes: RwSignal<Vec<Note>>) -> Result<(), String> {
    let notes = crate::ipc::list_notes().await?;
    draft_notes.set(
        notes
            .into_iter()
            .filter(|note| is_blog_draft(&note.title))
            .collect(),
    );
    Ok(())
}

/// One resumable local draft (card 69): the post title plus a short content
/// snippet. Clicking loads it into the editor and marks that note as the save
/// target, so saving afterwards updates it in place instead of duplicating it.
fn local_draft_row(
    note: Note,
    title: RwSignal<String>,
    content: RwSignal<String>,
    active_draft_id: RwSignal<Option<i64>>,
    m: AppModel,
) -> impl IntoView {
    let id = note.id;
    let post_title = draft_post_title(&note.title);
    let body = note.content.clone().unwrap_or_default();
    let snippet = body
        .split_whitespace()
        .take(15)
        .collect::<Vec<_>>()
        .join(" ");
    // One owned copy per owner: the title attribute, the click handler's status
    // message + editor write, and the visible label.
    let title_attr = format!("Resume \"{}\" in the editor", post_title);
    let click_title = post_title.clone();
    view! { <li>
        <button class="blog-draft-item" type="button" title=title_attr class:active=move || active_draft_id.get() == Some(id) on:click=move |_| {
            title.set(click_title.clone());
            content.set(body.clone());
            active_draft_id.set(Some(id));
            set_status(m, format!("Resumed local draft \"{}\" — saving now updates this note", click_title));
        }>
            <span class="blog-draft-title">{post_title}</span>
            {(!snippet.is_empty()).then(|| view! { <span class="muted small blog-draft-snippet">{snippet}</span> })}
        </button>
    </li>}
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
    headers
        .set("Content-Type", "application/json")
        .map_err(js_error)?;
    headers
        .set("Accept", "application/json")
        .map_err(js_error)?;
    let encoded = STANDARD.encode(format!("{}:{}", username.trim(), application_password));
    headers
        .set("Authorization", &format!("Basic {encoded}"))
        .map_err(js_error)?;
    // Match URageNet Admin's post contract exactly. The server currently has
    // defaults for these fields, but deployed schemas may validate them as
    // required; omitting them caused Sequelize's opaque 500 "Validation error".
    let date = if date.trim().is_empty() {
        js_sys::Date::new_0()
            .to_iso_string()
            .as_string()
            .ok_or("Could not create the post publication date")?
    } else {
        date.trim().to_string()
    };
    if crate::ipc::is_tauri() {
        let published = crate::ipc::publish_blog_post(
            endpoint,
            username,
            application_password,
            title,
            content,
            status.clone(),
            image,
            date,
        )
        .await?;
        let label = match published.status.as_str() {
            "draft" => "Draft uploaded",
            "private" => "Private post published",
            _ => "Post published",
        };
        return Ok(published
            .slug
            .map(|slug| format!("{label} as {slug}"))
            .unwrap_or_else(|| label.to_string()));
    }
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
        let detail = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .map(|value| {
                let summary = value
                    .get("error")
                    .or_else(|| value.get("message"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("The server did not provide an error message");
                let fields = value
                    .get("details")
                    .and_then(|value| value.as_array())
                    .map(|details| {
                        details
                            .iter()
                            .filter_map(|detail| {
                                let path = detail.get("path").and_then(|value| value.as_str())?;
                                let message = detail
                                    .get("message")
                                    .and_then(|value| value.as_str())
                                    .unwrap_or("is invalid");
                                Some(format!("{path}: {message}"))
                            })
                            .collect::<Vec<_>>()
                            .join("; ")
                    })
                    .filter(|fields| !fields.is_empty());
                fields
                    .map(|fields| format!("{summary} ({fields})"))
                    .unwrap_or_else(|| summary.to_string())
            })
            .unwrap_or_else(|| {
                let trimmed = body.trim();
                if trimmed.is_empty() {
                    "The server did not provide an error message".to_string()
                } else {
                    trimmed.chars().take(500).collect()
                }
            });
        return Err(format!("Publishing failed ({http_status}): {detail}"));
    }
    let response = serde_json::from_str::<serde_json::Value>(&body).ok();
    let stored_status = response
        .as_ref()
        .and_then(|value| value.get("status"))
        .and_then(|value| value.as_str());
    if let Some(stored_status) = stored_status {
        if stored_status != status {
            return Err(format!("The server saved this as {stored_status}, not the requested {status}. Check the deployed URageNet post route."));
        }
    }
    let slug = response.and_then(|value| {
        value
            .get("slug")
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    });
    let label = match status.as_str() {
        "draft" => "Draft uploaded",
        "private" => "Private post published",
        _ => "Post published",
    };
    Ok(slug
        .map(|slug| format!("{label} as {slug}"))
        .unwrap_or_else(|| label.to_string()))
}

/// One existing post returned by a GET on the posts endpoint (card 145).
#[derive(Debug, Clone, PartialEq)]
struct ExistingPost {
    /// Display title — falls back to the slug, then "(untitled)".
    title: String,
    status: Option<String>,
    /// First 10 chars of the ISO date (`YYYY-MM-DD`).
    date: Option<String>,
    /// Shown only when it differs from the displayed title.
    slug: Option<String>,
}

/// Defensively parses a posts-list response body, mirroring the release CLI so
/// both clients stay equivalent (see `.agents/skills/urage-blog/SKILL.md`).
/// Accepts a bare JSON array or an object wrapping it under `posts`/`data`;
/// missing fields degrade to empty instead of failing the fetch.
fn parse_post_list(body: &str) -> Result<Vec<ExistingPost>, String> {
    let value = serde_json::from_str::<serde_json::Value>(body)
        .map_err(|_| "The endpoint did not return JSON for the post list".to_string())?;
    let posts = if value.is_array() {
        Some(value.as_array().expect("checked is_array"))
    } else {
        ["posts", "data"]
            .iter()
            .find_map(|key| value.get(*key).and_then(serde_json::Value::as_array))
    };
    let posts = posts.ok_or_else(|| {
        "Unexpected response: expected a JSON array of posts (or { \"posts\": [...] } / { \"data\": [...] })".to_string()
    })?;
    Ok(posts
        .iter()
        .map(|post| {
            let slug = post
                .get("slug")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let title = post
                .get("title")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .or_else(|| slug.clone())
                .unwrap_or_else(|| "(untitled)".to_string());
            let status = post
                .get("status")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let date = post
                .get("date")
                .and_then(serde_json::Value::as_str)
                .filter(|d| !d.is_empty())
                .map(|d| d.chars().take(10).collect::<String>());
            // The slug only adds information when it differs from the shown title.
            let slug = slug.filter(|s| s != &title);
            ExistingPost {
                title,
                status,
                date,
                slug,
            }
        })
        .collect())
}

/// GETs the posts endpoint with the same Basic-auth application password used
/// for publishing and returns the parsed existing posts. Credentials remain in
/// reactive in-memory UI state only.
async fn list_posts(
    endpoint: String,
    username: String,
    application_password: String,
) -> Result<Vec<ExistingPost>, String> {
    let endpoint = endpoint.trim().to_string();
    if !(endpoint.starts_with("https://")
        || endpoint.starts_with("http://localhost")
        || endpoint.starts_with("http://127.0.0.1"))
    {
        return Err("Use an HTTPS post endpoint (or localhost while developing)".into());
    }
    if crate::ipc::is_tauri() {
        return crate::ipc::list_blog_posts(endpoint, username, application_password)
            .await
            .and_then(|body| parse_post_list(&body));
    }
    let headers = web_sys::Headers::new().map_err(js_error)?;
    headers
        .set("Accept", "application/json")
        .map_err(js_error)?;
    let encoded = STANDARD.encode(format!("{}:{}", username.trim(), application_password));
    headers
        .set("Authorization", &format!("Basic {encoded}"))
        .map_err(js_error)?;
    let init = web_sys::RequestInit::new();
    init.set_method("GET");
    init.set_headers(&headers);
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
        let detail = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("error")
                    .or_else(|| value.get("message"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "The server did not provide an error message".to_string());
        return Err(format!("Fetching posts failed ({http_status}): {detail}"));
    }
    parse_post_list(&body)
}

/// One row in the "existing posts" list (card 145): the title plus muted
/// `[status] date (slug)` metadata, mirroring the CLI line format.
fn existing_post_row(post: &ExistingPost) -> impl IntoView {
    let mut meta = Vec::new();
    if let Some(status) = &post.status {
        meta.push(format!("[{status}]"));
    }
    if let Some(date) = &post.date {
        meta.push(date.clone());
    }
    if let Some(slug) = &post.slug {
        meta.push(format!("({slug})"));
    }
    view! { <li>
        <span class="existing-title">{post.title.clone()}</span>
        {(!meta.is_empty()).then(|| { let meta = meta.join(" "); view! { <span class="muted small">{meta}</span> } })}
    </li>}
}

/// The scrollable list of fetched posts, rendered below the fetch button.
fn existing_posts_list(posts: Vec<ExistingPost>) -> impl IntoView {
    view! { <ul class="blog-existing-list">{posts.iter().map(|post| existing_post_row(post)).collect::<Vec<_>>()}</ul>}
}

/// Loads the workspace media library (card 71) and fetches thumbnail data URLs
/// for items that don't have one yet, so re-loading after an upload or delete
/// keeps already-shown thumbnails instead of flashing them out. In a plain
/// browser preview there is no Tauri IPC, so this quietly resolves to an empty
/// library rather than erroring on every open.
async fn refresh_media_library(
    items: RwSignal<Vec<MediaItem>>,
    previews: RwSignal<HashMap<i64, String>>,
) -> Result<(), String> {
    let list = crate::ipc::list_media().await?;
    for item in &list {
        if !previews.with(|p| p.contains_key(&item.id)) {
            if let Ok(Some(url)) = crate::ipc::media_preview(item.id).await {
                previews.update(|p| {
                    p.insert(item.id, url);
                });
            }
        }
    }
    items.set(list);
    Ok(())
}

/// One thumbnail in the media-library grid: preview image, truncated name and a
/// delete button. Clicking the tile selects it as the post cover (clicking again
/// deselects); deleting removes the unlinked attachment from the workspace DB.
fn media_library_tile(
    item: MediaItem,
    selected_media: RwSignal<Option<i64>>,
    previews: RwSignal<HashMap<i64, String>>,
    items: RwSignal<Vec<MediaItem>>,
    m: AppModel,
) -> impl IntoView {
    let id = item.id;
    // One owned copy per owner: the preview closure (alt), the title attribute,
    // the caption text node, and the delete handler's status message.
    let name = item.name.clone();
    let alt_name = name.clone();
    let title_name = name.clone();
    let del_name = name.clone();
    view! { <figure class="blog-media-item" title=title_name.clone() class:selected=move || selected_media.get() == Some(id) on:click=move |_| { selected_media.update(|sel| *sel = if *sel == Some(id) { None } else { Some(id) }); }>
        {move || previews.with(|p| p.get(&id).cloned()).map(|url| view! { <img src=url alt=alt_name.clone() loading="lazy" /> })}
        <figcaption>{name}</figcaption>
        <button class="blog-media-delete" type="button" title="Delete from the media library" on:click=move |ev| { ev.stop_propagation(); let m2 = m; let dn = del_name.clone(); leptos::task::spawn_local(async move { match crate::ipc::remove_media(id).await { Ok(()) => { if selected_media.get() == Some(id) { selected_media.set(None); } set_status(m2, format!("Deleted {} from the media library", dn)); refresh_media_library(items, previews).await.ok(); }, Err(e) => set_status(m2, format!("Could not delete image: {e}")), } }); }>{"✕"}</button>
    </figure>}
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
    let remember_mode = RwSignal::new("none".to_string());
    let existing_posts = RwSignal::new(Vec::<ExistingPost>::new());
    let fetching_posts = RwSignal::new(false);
    // Workspace media library (card 71): reusable cover images stored as unlinked
    // attachments. `selected_media` wins over the manual URL field when set.
    let media_items = RwSignal::new(Vec::<MediaItem>::new());
    let media_previews = RwSignal::new(HashMap::<i64, String>::new());
    let selected_media = RwSignal::new(Option::<i64>::None);
    let media_busy = RwSignal::new(false);
    // Local drafts (card 69): notes titled "Blog…" are resumable here; the
    // active id is the note a save updates in place instead of duplicating.
    let draft_notes: RwSignal<Vec<Note>> = RwSignal::new(Vec::new());
    let active_draft_id: RwSignal<Option<i64>> = RwSignal::new(None);
    // Initial load (card 71): the library is small, so one fetch per open of the
    // studio is enough; uploads and deletes refresh it afterwards.
    leptos::task::spawn_local(async move {
        refresh_media_library(media_items, media_previews)
            .await
            .ok();
    });
    // Local drafts (card 69): list resumable "Blog…" notes when the studio opens.
    leptos::task::spawn_local(async move {
        refresh_local_drafts(draft_notes).await.ok();
    });
    // The endpoint is not a secret, but the credential vault keys every record
    // by it, so it is restored from the app data dir before the vault is read:
    // without it a restarted app can only look the record up by the placeholder
    // URL and reports "no saved credentials" for credentials really in the vault.
    // Only the username and a password-presence flag are loaded automatically.
    // Fetching the actual password requires the explicit "Load saved" action.
    let persisted_endpoint = RwSignal::new(String::new());
    leptos::task::spawn_local(async move {
        let saved_endpoint = crate::ipc::blog_saved_endpoint().await.ok().unwrap_or_default();
        if !saved_endpoint.trim().is_empty() {
            endpoint.set(saved_endpoint.clone());
            persisted_endpoint.set(saved_endpoint);
        }
        if let Ok(saved) = crate::ipc::blog_credential_status(endpoint.get_untracked()).await {
            if let Some(saved_username) = saved.username {
                username.set(saved_username);
            }
            remember_mode.set(saved.remember_mode);
        }
    });
    view! { <main class="blog-view">
            <header class="blog-head view-header"><div><span class="eyebrow">Publishing studio</span><h2>Blog post</h2><p class="muted">Write in Markdown, inspect the rendered article, then publish directly to your configured endpoint.</p></div><div class="blog-head-meta vh-meta"><span>{move || format!("{} words", content.get().split_whitespace().count())}</span><span>{move || format!("~{} min read", (content.get().split_whitespace().count().max(1) + 199) / 200)}</span></div></header>
            <section class="blog-workbench">
                <div class="blog-writing">
                    <label class="field blog-title-field"><span>Title</span><input placeholder="Give the post a clear title" prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev)) /></label>
                    <div class="blog-editor-head"><div><span class="field-label">Content</span><span class="muted small">Markdown source</span></div>{move || (title.get().trim().is_empty() && content.get().trim().is_empty()).then(|| view! { <button class="btn quiet" type="button" on:click=move |_| { let m2 = m; let (preset_title, preset_content) = split_intro_post(INTRO_POST_MARKDOWN); title.set(preset_title); content.set(preset_content); active_draft_id.set(None); show_preview.set(true); set_status(m2, "Intro post loaded from the bundled preset — edit it or clear both fields to start your own"); }>{"Start with intro post"}</button> })}<button class="btn quiet" type="button" on:click=move |_| show_preview.update(|shown| *shown = !*shown)>{move || if show_preview.get() { "Hide preview" } else { "Show preview" }}</button></div>
                    <div class="blog-editor-grid" class:single-pane=move || !show_preview.get()>
                        <label class="blog-source"><span class="sr-only">Markdown source</span><textarea placeholder="# Start writing…\n\nUse Markdown for headings, links, lists, code, and images." prop:value=move || content.get() on:input=move |ev| content.set(event_target_value(&ev))></textarea></label>
                        {move || show_preview.get().then(|| view! { <section class="blog-preview"><div class="preview-label">Frontend preview</div><article class="markdown-preview" inner_html=move || crate::markdown::render(&content.get())></article></section> })}
                    </div>
                    <div class="blog-local-actions"><button class="btn quiet" type="button" on:click=move |_| { let m2=m; let post_title=title.get().trim().to_string(); let post_content=content.get(); if post_title.is_empty() { set_status(m2, "Blog post title is required"); return; } let active_id=active_draft_id.get(); leptos::task::spawn_local(async move { match active_id { Some(id) => match crate::ipc::save_note(id, format!("Blog draft: {post_title}"), Some(post_content)).await { Ok(()) => set_status(m2, "Local draft updated in Taskitty Notes"), Err(e) => set_status(m2, format!("Could not update local draft: {e}")), }, None => match crate::ipc::create_note(format!("Blog draft: {post_title}"), Some(post_content)).await { Ok(id) => { active_draft_id.set(Some(id)); set_status(m2, "Blog draft saved in Taskitty Notes"); }, Err(e) => set_status(m2, format!("Could not save blog draft: {e}")), }, }; refresh_local_drafts(draft_notes).await.ok(); }); }>{"Save a local Taskitty draft"}</button><span class="muted small">{"Local drafts never leave your workspace."}</span></div>
                    {crate::app::dock_sidebar(m, move || view! {
                    <section class="blog-drafts" aria-label="Local drafts">
                        <div class="blog-drafts-head"><span class="field-label">{"Local drafts"}</span><small>{"Notes titled \"Blog…\" — click one to resume it in the editor; saving then updates that note."}</small></div>
                        {move || draft_notes.get().is_empty().then(|| view! { <p class="muted small blog-drafts-empty">{"No local drafts yet — save one above and it will appear here."}</p> })}
                        {move || (!draft_notes.get().is_empty()).then(|| { let notes = draft_notes.get(); view! { <ul class="blog-draft-list">{notes.iter().map(|note| local_draft_row(note.clone(), title, content, active_draft_id, m)).collect::<Vec<_>>()}</ul> } })}
                    </section>
                    }.into_any())}
                </div>
                <aside class="blog-publish-card">
                    <div class="blog-card-heading"><span class="eyebrow">Post settings</span><h3>Ready to publish</h3></div>
                    <label class="field"><span>Status</span><select on:change=move |ev| status.set(event_target_value(&ev))><option value="public">Public (everyone)</option><option value="private">Private (logged-in only)</option><option value="draft">Draft (admin only)</option></select></label>
                    <label class="field"><span>Publish date & time</span><input type="datetime-local" prop:value=move || publish_date.get() on:input=move |ev| publish_date.set(event_target_value(&ev)) /><small>{"Leave empty to publish immediately. A future public date is scheduled by URageNet."}</small></label>
                    <label class="field"><span>Cover image</span><input type="url" placeholder="https://…/cover.png" prop:value=move || image.get() on:input=move |ev| { let value = event_target_value(&ev); if !value.trim().is_empty() { selected_media.set(None); } image.set(value); } /><small>{"Optional external cover URL — or pick a reusable image from the media library below."}</small></label>
                    {move || selected_media.get().and_then(|id| media_previews.with(|p| p.get(&id).cloned())).or_else(|| (!image.get().trim().is_empty()).then(|| image.get())).map(|url| view! { <img class="blog-cover-preview" src=url alt="Cover preview" /> })}
    <section class="blog-media-library">
        <div class="blog-media-head"><span class="field-label">Media library</span><label class="btn quiet blog-media-upload" for="blog-media-file">{move || if media_busy.get() { "Adding…" } else { "Upload image" }}</label></div>
        <input id="blog-media-file" type="file" accept="image/png,image/jpeg,image/gif,image/webp" class="sr-only" on:change=move |ev| { let input = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()); let file = input.as_ref().and_then(|i| i.files()).and_then(|f| f.get(0)).and_then(|v| v.dyn_into::<web_sys::File>().ok()); if let Some(ref input) = input { input.set_value(""); } let Some(file) = file else { return; }; let m2 = m; leptos::task::spawn_local(async move { media_busy.set(true); let outcome: Result<(), String> = async { let data_url = crate::app::read_file_as_data_url(&file).await?; let (mime, payload) = crate::app::split_data_url(&data_url).ok_or_else(|| "could not read the image as a base64 data URL".to_string())?; if !matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp") { return Err(format!("Unsupported image type: {mime} — upload PNG, JPEG, GIF, or WebP")); } crate::ipc::upload_media(file.name(), payload).await?; refresh_media_library(media_items, media_previews).await?; Ok(()) }.await; match outcome { Ok(()) => set_status(m2, "Image added to the workspace media library"), Err(e) => set_status(m2, format!("Could not upload image: {e}")), } media_busy.set(false); }); } />
        <small>{"Reusable covers stored in this workspace. Click a thumbnail to use it as the post cover; click again to deselect."}</small>
        {move || media_items.get().is_empty().then(|| view! { <p class="muted small blog-media-empty">{"No images yet — upload one above."}</p> })}
        {move || (!media_items.get().is_empty()).then(|| { let items = media_items.get(); view! { <div class="blog-media-grid">{items.iter().map(|item| media_library_tile(item.clone(), selected_media, media_previews, media_items, m)).collect::<Vec<_>>()}</div> } })}
    </section>
                    <button class="btn primary blog-publish-button" type="button" on:click=move |_| { let m2=m; let endpoint=endpoint.get(); let user=username.get(); let password=application_password.get(); let post_title=title.get().trim().to_string(); let post_content=content.get(); let post_status=status.get(); let post_image=image.get(); let selected_id=selected_media.get(); let post_date=publish_date.get(); if post_title.is_empty() || post_content.trim().is_empty() || user.trim().is_empty() || password.trim().is_empty() { set_status(m2, "Title, content, username, and application password are required"); return; } let verb = match post_status.as_str() { "draft" => "Uploading draft…", "private" => "Publishing private post…", _ => "Publishing post…" }; set_status(m2, verb); leptos::task::spawn_local(async move { let cover = match selected_id { Some(id) => crate::ipc::media_preview(id).await.ok().flatten().unwrap_or_else(|| post_image.clone()), None => post_image }; match publish_post(endpoint, user, password, post_title, post_content, post_status, cover, post_date).await { Ok(message) => set_status(m2, message), Err(error) => set_status(m2, error), } }); }>{move || match status.get().as_str() { "draft" => "Upload draft", "private" => "Publish privately", _ => "Publish publicly" }}</button>
                    <div class="blog-existing-posts"><button class="btn quiet blog-fetch-button" type="button" on:click=move |_| { let m2=m; let endpoint=endpoint.get(); let user=username.get(); let password=application_password.get(); if user.trim().is_empty() || password.trim().is_empty() { set_status(m2, "Username and application password are required to fetch posts"); return; } existing_posts.set(Vec::new()); fetching_posts.set(true); set_status(m2, "Fetching existing posts…"); leptos::task::spawn_local(async move { match list_posts(endpoint, user, password).await { Ok(posts) => { let count=posts.len(); existing_posts.set(posts); fetching_posts.set(false); if count == 0 { set_status(m2, "No existing posts at this endpoint") } else { let message = if count == 1 { "Fetched 1 existing post".to_string() } else { format!("Fetched {} existing posts", count) }; set_status(m2, message) } }, Err(error) => { fetching_posts.set(false); set_status(m2, error) } } });}>{move || if fetching_posts.get() { "Fetching…" } else { "Fetch existing posts" }}</button>{move || (!existing_posts.get().is_empty()).then(|| { let posts=existing_posts.get(); view! { <div class="blog-existing-label">{"Existing posts on this endpoint"}</div>{existing_posts_list(posts)} } })}</div>
                    <details class="blog-api"><summary>Connection settings</summary><p class="muted small">{"Uses HTTP Basic application-password authentication. Keep credentials window-only, or save them in your operating system credential vault for this exact endpoint."}</p><label class="field"><span>Posts endpoint</span><input type="url" prop:value=move || endpoint.get() on:input=move |ev| {
                            let typed = event_target_value(&ev);
                            // Remember the endpoint (not a secret) so a restart can look the vault
                            // record up by the same key. Only complete-looking values are sent, and
                            // typing errors stay silent because the status line already reports
                            // invalid endpoints when an action runs.
                            let typed_key = typed.trim().to_string();
                            endpoint.set(typed);
                            if typed_key == persisted_endpoint.get() { return; }
                            persisted_endpoint.set(typed_key.clone());
                            if !typed_key.is_empty() {
                                leptos::task::spawn_local(async move {
                                    match crate::ipc::blog_save_endpoint(typed_key).await {
                                        Ok(saved) => persisted_endpoint.set(saved),
                                        Err(_) => {},
                                    }
                                });
                            }
                        } /></label><label class="field"><span>Username</span><input autocomplete="username" prop:value=move || username.get() on:input=move |ev| username.set(event_target_value(&ev)) /></label><label class="field"><span>Application password</span><input type="password" autocomplete="current-password" prop:value=move || application_password.get() on:input=move |ev| application_password.set(event_target_value(&ev)) /></label><label class="field"><span>Remember credentials</span><select prop:value=move || remember_mode.get() on:change=move |ev| remember_mode.set(event_target_value(&ev))><option value="none">Window only (do not save)</option><option value="username">Remember username</option><option value="username_password">Remember username and password</option></select><small>{"Saved values use the OS credential vault. Loading a password puts it in this window only long enough to use it."}</small></label><div class="blog-credential-actions"><button class="btn quiet" type="button" on:click=move |_| { let m2=m; let endpoint_value=endpoint.get(); let username_value=username.get(); let password_value=application_password.get(); let mode=remember_mode.get(); leptos::task::spawn_local(async move { match crate::ipc::save_blog_credentials(endpoint_value, username_value, password_value, mode.clone()).await { Ok(saved) => { remember_mode.set(saved.remember_mode); let message: String = if mode == "none" { "Saved blog credentials cleared from the OS credential vault".into() } else if saved.has_application_password { "Username and application password saved in the OS credential vault".into() } else { "Username saved in the OS credential vault".into() }; set_status(m2, message); }, Err(error) => set_status(m2, error), } }); }>{"🔐 Save preference"}</button><button class="btn quiet" type="button" on:click=move |_| { let m2=m; let endpoint_value=endpoint.get(); leptos::task::spawn_local(async move { match crate::ipc::load_blog_credentials(endpoint_value).await { Ok(Some(saved)) => { username.set(saved.username); if let Some(password) = saved.application_password { application_password.set(password); remember_mode.set("username_password".into()); set_status(m2, "Saved username and application password loaded into this window"); } else { remember_mode.set("username".into()); set_status(m2, "Saved username loaded into this window"); } }, Ok(None) => set_status(m2, "No saved blog credentials for this endpoint"), Err(error) => set_status(m2, error), } }); }>{"↻ Load saved"}</button></div></details>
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

    // Card 69: local draft detection + title round-trip.

    #[test]
    fn blog_draft_detection_matches_title_prefix_case_insensitively() {
        assert!(is_blog_draft("Blog draft: My Post"));
        assert!(is_blog_draft("blog notes"));
        assert!(is_blog_draft("  Blog ideas")); // leading whitespace is ignored
        assert!(!is_blog_draft("My Blog post")); // "Blog" must start the title
        assert!(!is_blog_draft(""));
    }

    #[test]
    fn draft_title_strips_only_the_studio_prefix() {
        assert_eq!(draft_post_title("Blog draft: My Post"), "My Post");
        assert_eq!(draft_post_title("blog draft: lower case"), "lower case");
        // Notes without the studio prefix keep their full title.
        assert_eq!(draft_post_title("Blog ideas"), "Blog ideas");
    }

    // Fixtures below mirror the CLI mock test (.agents/skills/urage-blog/scripts/mock-list-test.cjs)
    // so both clients stay equivalent (see .agents/skills/urage-blog/SKILL.md).

    #[test]
    fn post_list_parses_bare_array() {
        let posts = parse_post_list(
            r#"[{"title":"Hello World","slug":"hello-world","status":"public","date":"2026-09-14T19:54:10.000Z"},
                 {"title":"Second Post","slug":"second-post","status":"draft","date":"2026-09-20T08:00:00.000Z"}]"#,
        ).expect("bare array parses");
        assert_eq!(posts.len(), 2);
        // A slug is only suppressed when it is byte-identical to the shown title
        // (the title-fallback case); a lowercased/hyphenated variant still adds
        // the permalink, so it stays in the row metadata.
        assert_eq!(
            posts[0],
            ExistingPost {
                title: "Hello World".into(),
                status: Some("public".into()),
                date: Some("2026-09-14".into()),
                slug: Some("hello-world".into())
            }
        );
        assert_eq!(posts[1].title, "Second Post");
        assert_eq!(posts[1].status.as_deref(), Some("draft"));
        assert_eq!(posts[1].date.as_deref(), Some("2026-09-20"));
        assert_eq!(posts[1].slug.as_deref(), Some("second-post"));
    }

    #[test]
    fn post_list_parses_wrapped_posts_and_data() {
        let wrapped = parse_post_list(
            r#"{"posts":[{"title":"Wrapped One","slug":"wrapped-one","status":"private","date":"2026-01-02T03:04:05.000Z"}]}"#,
        ).expect("{posts} wrapper parses");
        assert_eq!(wrapped.len(), 1);
        assert_eq!(wrapped[0].slug.as_deref(), Some("wrapped-one"));

        // A missing title falls back to the slug, which then is not repeated.
        let data = parse_post_list(
            r#"{"data":[{"slug":"no-title-slug","status":"public","date":"2026-02-03T04:05:06.000Z"}]}"#,
        ).expect("{data} wrapper parses");
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].title, "no-title-slug");
        assert_eq!(data[0].slug, None);
    }

    #[test]
    fn post_list_missing_fields_degrade_to_empty() {
        let posts = parse_post_list(r#"[{"title":"Bare"}]"#).expect("parses");
        assert_eq!(posts.len(), 1);
        assert_eq!(
            posts[0],
            ExistingPost {
                title: "Bare".into(),
                status: None,
                date: None,
                slug: None
            }
        );

        // No title and no slug degrades to the placeholder instead of failing.
        let untitled = parse_post_list(r#"[{"status":"draft"}]"#).expect("parses");
        assert_eq!(untitled[0].title, "(untitled)");
    }

    #[test]
    fn post_list_empty_array_is_ok_but_unwrapped_object_fails() {
        assert!(parse_post_list("[]")
            .expect("empty array parses")
            .is_empty());
        assert!(parse_post_list(r#"{"foo":1}"#).is_err());
        assert!(parse_post_list("not json at all").is_err());
    }
}
