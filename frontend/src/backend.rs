//! Browser transport used by the local Rust/Leptos preview.
//!
//! This is deliberately separate from the Tauri command wrappers in `ipc`.
//! It is *not* the authenticated global-data-service adapter: its routes are
//! provided by `server` and operate on the user's local SQLite workspace.

use serde::de::DeserializeOwned;
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

fn err_to_msg(error: &JsValue) -> String {
    if let Some(message) = error.as_string() {
        return message;
    }
    if let Ok(message) = js_sys::Reflect::get(error, &"message".into()) {
        if let Some(message) = message.as_string().filter(|message| !message.is_empty()) {
            return message;
        }
    }
    format!("{error:?}")
}

/// Whether the Leptos app is hosted inside the Tauri desktop shell.
pub fn is_tauri() -> bool {
    web_sys::window()
        .and_then(|window| {
            js_sys::Reflect::get(&JsValue::from(window), &JsValue::from_str("__TAURI__")).ok()
        })
        .map(|value| !value.is_undefined() && !value.is_null())
        .unwrap_or(false)
}

async fn response_json<T: DeserializeOwned>(response: web_sys::Response) -> Result<T, String> {
    if !response.ok() {
        let status = response.status();
        let message = JsFuture::from(response.text().map_err(|error| err_to_msg(&error))?)
            .await
            .ok()
            .and_then(|value| value.as_string())
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!(
            "local browser API request failed ({status}): {message}"
        ));
    }
    let body = JsFuture::from(response.json().map_err(|error| err_to_msg(&error))?)
        .await
        .map_err(|error| err_to_msg(&error))?;
    serde_wasm_bindgen::from_value(body)
        .map_err(|error| format!("bad local browser API response: {error}"))
}

pub(crate) async fn get<T: DeserializeOwned>(path: &str) -> Result<T, String> {
    let window = web_sys::window().ok_or_else(|| "no browser window available".to_string())?;
    let response = JsFuture::from(window.fetch_with_str(path))
        .await
        .map_err(|error| err_to_msg(&error))?
        .dyn_into::<web_sys::Response>()
        .map_err(|_| "invalid local browser API response".to_string())?;
    response_json(response).await
}

pub(crate) async fn post<T: DeserializeOwned>(path: &str, body: Value) -> Result<T, String> {
    request_with_body(path, "POST", body).await
}

pub(crate) async fn put<T: DeserializeOwned>(path: &str, body: Value) -> Result<T, String> {
    request_with_body(path, "PUT", body).await
}

async fn request_with_body<T: DeserializeOwned>(
    path: &str,
    method: &str,
    body: Value,
) -> Result<T, String> {
    let window = web_sys::window().ok_or_else(|| "no browser window available".to_string())?;
    let init = web_sys::RequestInit::new();
    init.set_method(method);
    let body = serde_json::to_string(&body).map_err(|error| error.to_string())?;
    init.set_body(&JsValue::from_str(&body));
    let request =
        web_sys::Request::new_with_str_and_init(path, &init).map_err(|error| err_to_msg(&error))?;
    request
        .headers()
        .set("Content-Type", "application/json")
        .map_err(|error| err_to_msg(&error))?;
    let response = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|error| err_to_msg(&error))?
        .dyn_into::<web_sys::Response>()
        .map_err(|_| "invalid local browser API response".to_string())?;
    response_json(response).await
}

pub(crate) async fn delete<T: DeserializeOwned>(path: &str) -> Result<T, String> {
    let window = web_sys::window().ok_or_else(|| "no browser window available".to_string())?;
    let init = web_sys::RequestInit::new();
    init.set_method("DELETE");
    let request =
        web_sys::Request::new_with_str_and_init(path, &init).map_err(|error| err_to_msg(&error))?;
    let response = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(|error| err_to_msg(&error))?
        .dyn_into::<web_sys::Response>()
        .map_err(|_| "invalid local browser API response".to_string())?;
    response_json(response).await
}
