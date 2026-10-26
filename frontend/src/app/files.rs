//! Browser file helpers: data URLs, text reads, pasted image names.

use super::*;

/// Reads a file into a base64 data URL (`data:<mime>;base64,...`) for previews
/// and upload payloads (card 89 paste-image flows).
pub async fn read_file_as_data_url(file: &web_sys::File) -> Result<String, String> {
    let mime = if file.type_().is_empty() {
        "application/octet-stream".to_string()
    } else {
        file.type_().to_string()
    };
    let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|_| "could not read file".to_string())?;
    let buf: js_sys::ArrayBuffer = value.unchecked_into();
    let bytes: Vec<u8> = js_sys::Uint8Array::new(&buf).to_vec();
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

/// Reads a text file (Markdown note import) into a string. The size guard runs
/// before the read so an oversized file is rejected instead of being copied
/// whole into the WebView heap; a UTF-8 BOM is dropped and undecodable bytes
/// fall back to lossy decoding so pasted/Windows-1252 notes still import.
pub async fn read_file_as_text(file: &web_sys::File, max_bytes: u64) -> Result<String, String> {
    if file.size() as u64 > max_bytes {
        return Err(
            format!(
                "file is too large ({} bytes; up to {} allowed)",
                file.size() as u64,
                max_bytes,
            ),
        );
    }
    let value = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
        .await
        .map_err(|_| "could not read file".to_string())?;
    let buf: js_sys::ArrayBuffer = value.unchecked_into();
    let bytes: Vec<u8> = js_sys::Uint8Array::new(&buf).to_vec();
    const BOM: [u8; 3] = [0xef, 0xbb, 0xbf];
    let body: Vec<u8> = if bytes.starts_with(&BOM) {
        bytes.iter().skip(BOM.len()).copied().collect()
    } else {
        bytes
    };
    Ok(
        match String::from_utf8(body) {
            Ok(text) => text,
            Err(failed) => String::from_utf8_lossy(failed.as_bytes()).to_string(),
        },
    )
}

/// Splits a `data:` URL into (mime type, base64 payload); None for anything that
/// is not a base64 data URL.
pub fn split_data_url(url: &str) -> Option<(String, String)> {
    let meta = url.strip_prefix("data:")?.split_once(',')?;
    let mime = meta.0.strip_suffix(";base64")?;
    Some((mime.to_string(), meta.1.to_string()))
}

/// File extension for a pasted image based on its mime type (fallback "img").
pub fn image_extension(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        _ => "img",
    }
}

/// A sensible file name for a pasted image — clipboard images carry no user-visible name.
pub fn pasted_image_name(mime: &str) -> String {
    format!(
        "pasted-image-{}.{}",
        chrono::Utc::now().timestamp(),
        image_extension(mime)
    )
}

/// File name for one image of a multi-paste batch (card 122): appends `-N` before
/// the extension so images pasted in the same second stay distinct.
pub fn pasted_image_name_seq(mime: &str, seq: usize) -> String {
    format!(
        "pasted-image-{}-{}.{}",
        chrono::Utc::now().timestamp(),
        seq,
        image_extension(mime)
    )
}
