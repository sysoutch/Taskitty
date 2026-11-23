//! Thin async wrappers over Tauri v2's JS IPC bridge
//! (`window.__TAURI__.core.invoke`).
//!
//! Naming rules (verified against `tauri-macros` 2.6.x):
//! - Command names are the **exact Rust function name**: `list_boards`,
//!   `create_board`, ... no case conversion on lookup.
//! - Top-level argument keys are the **camelCase** form of the Rust parameter
//!   name (`board_id` → `boardId`). Single-word parameters are unchanged.
//! - Nested objects (e.g. a whole [`Task`] for `save_task`) use the serde field
//!   names from `taskitty-model` verbatim — those are snake_case on purpose so
//!   they mirror the SQLite columns.

use js_sys::{Function, Object};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{Map, Value};
use taskitty_model::{
    Attachment, Board, CalendarTask, CardFilter, FlowChart, List, MediaItem, MentionEntry, Member, Milestone,
    MilestoneCategory, MindMapThought, Note, OutlookTask, ReportTask, Tag, Task, TemplateCategory,
};
use wasm_bindgen::{prelude::*, JsCast};
use wasm_bindgen_futures::JsFuture;

pub use crate::backend::is_tauri;
use crate::backend::{
    delete as browser_delete, get as browser_get, post as browser_post, put as browser_put,
};

// Typed wrappers — one per command registered in src-tauri/src/lib.rs, grouped
// by area. Keep these in lockstep with the backend (names, keys, types).
mod boards;
mod cards;
mod members;
mod milestones;
mod attachments;
mod voice;
mod notes;
mod workspaces;
mod online;
mod shell;
mod automation;
mod companion;
mod scripts;
mod agent_context;
mod graph;
pub use boards::*;
pub use cards::*;
pub use members::*;
pub use milestones::*;
pub use attachments::*;
pub use voice::*;
pub use notes::*;
pub use workspaces::*;
pub use online::*;
pub use shell::*;
pub use automation::*;
pub use companion::*;
pub use scripts::*;
pub use agent_context::*;
pub use graph::*;

/// Converts a `serde_json` value into the matching JS value. Tauri's invoke
/// expects its arguments as a plain JSON object in the payload.
fn to_js(v: &Value) -> JsValue {
    match v {
        Value::Null => JsValue::NULL,
        Value::Bool(b) => JsValue::from(*b),
        Value::String(s) => JsValue::from_str(s),
        // IMPORTANT: always emit a plain JS *number* (f64) here.
        // wasm-bindgen >= 0.2.1xx converts `JsValue::from(i64/u64)` into a JS
        // **BigInt**, and Tauri's IPC bridge stringifies invoke args with
        // JSON.stringify — which throws "Do not know how to serialize a
        // BigInt" the moment any id crosses over (breaking every command that
        // takes an i64, e.g. `open_board`). All ids in this app are SQLite
        // rowids, far below 2^53, so f64 round-trips them exactly.
        Value::Number(n) => JsValue::from_f64(n.as_f64().unwrap_or(0.0)),
        Value::Array(items) => {
            let arr = js_sys::Array::new();
            for item in items {
                arr.push(&to_js(item));
            }
            JsValue::from(arr)
        }
        Value::Object(map) => {
            let obj = Object::new();
            for (k, v) in map {
                let _ =
                    js_sys::Reflect::set(&JsValue::from(&obj), &JsValue::from_str(k), &to_js(v));
            }
            JsValue::from(obj)
        }
    }
}

fn one(key: &str, value: Value) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(key.to_string(), value);
    m
}

/// Dispatches a Tauri command and returns the **raw** resolved JS value.
async fn call_raw(cmd: &str, args: Map<String, Value>) -> Result<JsValue, String> {
    let window = web_sys::window().ok_or_else(|| "no window available".to_string())?;
    let w = JsValue::from(&window);

    let tauri = js_sys::Reflect::get(&w, &JsValue::from_str("__TAURI__"))
        .map_err(|e| format!("not running inside Tauri ({})", js_err_brief(&e)))?;
    if tauri.is_undefined() || tauri.is_null() {
        // Browser preview: the local server is managed by the desktop shell only.
        return Err(
            "not running inside Tauri — local server controls are desktop-only".to_string(),
        );
    }
    let core = js_sys::Reflect::get(&tauri, &"core".into())
        .map_err(|e| format!("Tauri IPC unavailable: {}", js_err_brief(&e)))?;
    let invoke_fn: Function = match js_sys::Reflect::get(&core, &"invoke".into()) {
        Ok(v) => v
            .dyn_into::<Function>()
            .map_err(|_| "__TAURI__.core.invoke is not a function".to_string())?,
        Err(e) => return Err(format!("Tauri IPC unavailable: {}", js_err_brief(&e))),
    };

    let promise = invoke_fn
        .call2(&core, &JsValue::from_str(cmd), &to_js(&Value::Object(args)))
        .map_err(|e| format!("invoke(\"{cmd}\") failed to dispatch: {}", err_to_msg(&e)))?;

    // Tauri's `invoke` resolves with a JS promise — bridge it into a Rust future.
    let p: js_sys::Promise = promise.unchecked_into();
    match JsFuture::from(p).await {
        Ok(res) => Ok(res),
        Err(e) => Err(err_to_msg(&e)),
    }
}

/// Calls a Tauri command and deserialises the resolved JSON into `T`.
async fn invoke<T: DeserializeOwned>(cmd: &str, args: Map<String, Value>) -> Result<T, String> {
    let res = call_raw(cmd, args).await?;
    if res.is_undefined() || res.is_null() {
        // Commands returning `()` resolve with undefined.
        serde_json::from_value(Value::Null).map_err(|e| e.to_string())
    } else {
        serde_wasm_bindgen::from_value::<T>(res)
            .map_err(|e| format!("bad response from \"{cmd}\": {e}"))
    }
}

/// TEMP diagnostic: the raw `open_board` payload, before deserialization.
pub async fn open_board_raw(board_id: i64) -> Result<JsValue, String> {
    call_raw("open_board", one("boardId", serde_json::json!(board_id))).await
}

/// TEMP diagnostic: forwards a message to the Rust-side terminal (eprintln).
pub async fn dbg_log(msg: &str) {
    let _ = invoke::<()>("dbg_log", one("msg", Value::String(msg.to_string()))).await;
}

fn err_to_msg(e: &JsValue) -> String {
    if e.is_string() {
        e.as_string().unwrap_or_default()
    } else {
        js_err_brief(e)
    }
}

/// One-line summary of a JS error value. `JsValue`'s Debug format embeds the full
/// JavaScript stack trace, which is useless in UI status lines — prefer the
/// error's own `message` when it exists.
fn js_err_brief(e: &JsValue) -> String {
    if let Some(s) = e.as_string() {
        return s;
    }
    if let Ok(msg) = js_sys::Reflect::get(e, &"message".into()) {
        if let Some(s) = msg.as_string().filter(|s| !s.is_empty()) {
            return s;
        }
    }
    format!("{e:?}")
}
