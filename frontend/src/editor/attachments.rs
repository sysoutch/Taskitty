//! Attachments: list view, paste/upload flows and metadata.

use super::*;

// ---------------------------------------------------------------------------
// Attachments (Unity: card "Attachments" section with file previews)
// ---------------------------------------------------------------------------

/// One attachment row in the editor: image preview when the stored bytes are a
/// known image format, name/size and a remove button.
pub(super) fn attachment_view(
    m: AppModel,
    a: &Attachment,
    task_id: i64,
    cover_attachment_id: Option<i64>,
) -> AnyView {
    let aid = a.id;
    let name = if a.name.trim().is_empty() {
        "file".to_string()
    } else {
        a.name.clone()
    };
    let size_bytes = a.file.as_ref().map(|b| b.len()).unwrap_or(0);
    // Sniff image magic bytes so previews work without a stored MIME type.
    let preview: Option<String> = a.file.as_ref().and_then(|b| image_data_url(b));
    let is_cover = cover_attachment_id == Some(aid);
    let attachment = a.clone();
    let metadata_name = RwSignal::new(attachment.name.clone());
    let metadata_description = RwSignal::new(attachment.description.clone().unwrap_or_default());
    let metadata_path = RwSignal::new(attachment.file_path.clone());
    let metadata_asset_guid = RwSignal::new(attachment.asset_guid.clone());
    let metadata_link = RwSignal::new(attachment.link.clone().unwrap_or_default());
    let metadata_absolute = RwSignal::new(attachment.is_absolute_path);
    view! {
        <div class="att-row">
            {if let Some(src) = &preview {
                view! { <img class="att-thumb" src=src.clone() alt="" /> }.into_any()
            } else {
                view! { <span class="att-ico"><lucide_leptos::FileText size=16 /></span> }.into_any()
            }}
            <div class="att-meta">
                <strong>{name}</strong>
                <span class="muted small">{format_size(size_bytes)}</span>
            </div>
            {cover_button(m, task_id, aid, is_cover, preview.is_some())}
            <button
                class="icon-btn danger"
                title="Remove file"
                on:click=move |_| {
                    if confirm("Remove this file?") {
                        let m2 = m;
                        leptos::task::spawn_local(async move { remove_attachment_flow(m2, task_id, aid).await });
                    }
                }
            ><lucide_leptos::Trash2 size=14 /></button>
        </div>
        <details class="attachment-metadata">
            <summary>{ "Attachment details".to_string() }</summary>
            <div class="attachment-metadata-grid">
                <label class="field"><span>Name</span><Input value=metadata_name on_change=Callback::new(move |v: String| metadata_name.set(v)) /></label>
                <label class="field"><span>Description</span><Input value=metadata_description on_change=Callback::new(move |v: String| metadata_description.set(v)) /></label>
                <label class="field"><span>External link</span><Input input_type="url" value=metadata_link on_change=Callback::new(move |v: String| metadata_link.set(v)) /></label>
                <label class="field"><span>File path</span><Input value=metadata_path on_change=Callback::new(move |v: String| metadata_path.set(v)) /></label>
                <label class="field"><span>Asset GUID</span><Input value=metadata_asset_guid on_change=Callback::new(move |v: String| metadata_asset_guid.set(v)) /></label>
                <label class="field check"><span>Absolute path</span><Checkbox checked=metadata_absolute on_change=Callback::new(move |_| metadata_absolute.update(|v| *v = !*v)) /></label>
            </div>
            <button class="btn quiet" type="button" on:click=move |_| {
                let mut next = attachment.clone();
                next.name = metadata_name.get().trim().to_string();
                next.description = nonempty(metadata_description.get());
                next.file_path = metadata_path.get().trim().to_string();
                next.asset_guid = metadata_asset_guid.get().trim().to_string();
                next.link = nonempty(metadata_link.get());
                next.is_absolute_path = metadata_absolute.get();
                let m2 = m.clone();
                leptos::task::spawn_local(async move { save_attachment_metadata_flow(m2, task_id, next).await });
            }>{ "Save attachment details".to_string() }</button>
        </details>
    }
    .into_any()
}

pub(super) fn nonempty(value: String) -> Option<String> {
    let value = value.trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// Guesses the MIME type of stored attachment bytes by magic number and builds
/// a data URL for `<img>` previews (the DDL has no MIME column).
pub(crate) fn image_data_url(bytes: &[u8]) -> Option<String> {
    let mime = if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    };
    let mime = mime?;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

pub(crate) fn format_size(n: usize) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / (1024.0 * 1024.0))
    } else if n >= 1024 {
        format!("{} KB", n / 1024)
    } else {
        format!("{n} B")
    }
}

/// Attaches images pasted into the editor to the card (card 89): reads each
/// clipboard file, then reuses the regular attachment upload flow. Uploads
/// accumulate on the card instead of replacing it (card 122); a batch of several
/// gets `-N` name suffixes so same-second pastes stay distinct.
pub(super) async fn paste_images_flow(m: AppModel, task_id: i64, files: Vec<web_sys::File>) {
    let batch = files.len();
    for (i, file) in files.into_iter().enumerate() {
        let mime = if file.type_().is_empty() {
            "image/png".to_string()
        } else {
            file.type_().to_string()
        };
        match crate::app::read_file_as_data_url(&file).await {
            Ok(data_url) => {
                let Some((_, b64)) = crate::app::split_data_url(&data_url) else {
                    set_status(m.clone(), "could not read pasted image");
                    continue;
                };
                let name = if batch > 1 {
                    crate::app::pasted_image_name_seq(&mime, i + 1)
                } else {
                    crate::app::pasted_image_name(&mime)
                };
                upload_attachment_flow(m.clone(), task_id, name, b64, true).await;
                // pasted images become the cover by default (card 213)
            }
            Err(e) => set_status(m.clone(), format!("could not read pasted image: {e}")),
        }
    }
}

/// Reads a picked file via `Blob.arrayBuffer()` and uploads its bytes to the
/// card. The raw bytes are base64-encoded as the IPC payload (the backend
/// decodes them into the attachment's `file` BLOB).
pub(super) async fn upload_picked_file(m: AppModel, task_id: i64, file: web_sys::File) {
    let name = if file.name().is_empty() {
        "file".to_string()
    } else {
        file.name()
    };
    let value = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
        Ok(v) => v,
        Err(_) => {
            set_status(m, "could not read the picked file");
            return;
        }
    };
    let buf: js_sys::ArrayBuffer = value.unchecked_into();
    let bytes: Vec<u8> = js_sys::Uint8Array::new(&buf).to_vec();
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    // Magic-byte sniff (same rule as the backend) decides whether this upload becomes the cover by default.
    let is_image = image_data_url(&bytes).is_some();
    upload_attachment_flow(m, task_id, name, STANDARD.encode(bytes), is_image).await;
}

pub(super) async fn upload_attachment_flow(
    m: AppModel,
    task_id: i64,
    name: String,
    data_b64: String,
    becomes_cover: bool,
) {
    match crate::ipc::add_attachment(task_id, name.clone(), data_b64).await {
        Ok(_) => {
            if becomes_cover {
                set_status(m.clone(), format!("Attached {name} as cover"));
                crate::app::invalidate_cover(m.clone(), task_id); // the card's cover changed server-side; visible rows re-fetch it
            } else {
                set_status(m, format!("Attached {name}"));
            }
            crate::app::refresh_task_details(m.clone(), task_id).await;
            reopen_editor(m, task_id).await; // rebuilds the modal from resident/cache state
        }
        Err(e) => set_status(m, format!("could not attach file: {e}")),
    }
}

pub(super) async fn save_attachment_metadata_flow(m: AppModel, task_id: i64, attachment: Attachment) {
    match crate::ipc::save_attachment_metadata(&attachment).await {
        Ok(()) => {
            set_status(m.clone(), "Attachment details saved");
            crate::app::refresh_task_details(m.clone(), task_id).await; // the reopened modal reads resident/cache state
            reopen_editor(m, task_id).await;
        }
        Err(e) => set_status(m, format!("could not save attachment details: {e}")),
    }
}

pub(super) async fn remove_attachment_flow(m: AppModel, task_id: i64, attachment_id: i64) {
    match crate::ipc::remove_attachment(attachment_id).await {
        Ok(()) => {
            set_status(m, "File removed");
            crate::app::invalidate_cover(m.clone(), task_id); // if this was a cover, re-fetch (or clear) its cached asset
            crate::app::refresh_task_details(m.clone(), task_id).await;
            reopen_editor(m, task_id).await; // rebuilds the modal from resident/cache state
        }
        Err(e) => set_status(m, format!("could not remove file: {e}")),
    }
}
