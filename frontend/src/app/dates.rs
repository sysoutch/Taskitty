//! Due/start date conversion between `datetime-local` inputs and UTC ISO-8601.

use super::*;

// ---------------------------------------------------------------------------
// Due-date conversion: local `datetime-local` ⇄ Taskitty UTC ISO-8601
// ---------------------------------------------------------------------------

pub(super) fn pad2(n: u32) -> String {
    format!("{n:02}")
}

/// UTC ISO-8601 → value for `<input type="datetime-local">` ("" when empty/invalid).
pub fn iso_to_local_input(iso: Option<&str>) -> String {
    let Some(iso) = iso else {
        return String::new();
    };
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(iso));
    if f64::is_nan(d.get_time()) {
        return String::new();
    }
    // `datetime-local` values use a colon between hour and minute; the browser
    // treats any other separator as an invalid value (renders blank) and
    // `local_input_to_due` cannot parse it back (`new Date("…T16-30")` is NaN).
    format!(
        "{:04}-{}-{}T{}:{}",
        d.get_full_year(),
        pad2(d.get_month() as u32 + 1),
        pad2(d.get_date()),
        pad2(d.get_hours()),
        pad2(d.get_minutes())
    )
}

/// [`Task::due_datetime`] → value for `<input type="datetime-local">` ("").
pub fn due_to_local_input(t: &Task) -> String {
    iso_to_local_input(t.due_datetime.as_deref())
}

/// [`Task::start_datetime`] → value for `<input type="datetime-local">` ("").
pub fn start_to_local_input(t: &Task) -> String {
    iso_to_local_input(t.start_datetime.as_deref())
}

/// `datetime-local` value → Taskitty UTC ISO string (None when empty).
pub fn local_input_to_due(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(s));
    if date.get_time().is_nan() {
        return None;
    }
    Some(date.to_iso_string().into())
}

/// Current time as a Taskitty-format UTC ISO string (for overdue checks).
pub fn now_utc() -> String {
    // `Date::new(&JsValue::UNDEFINED)` maps to `new Date(undefined)`, which is
    // an Invalid Date and makes `toISOString()` throw. `new_0()` maps to the
    // actual zero-argument `new Date()` constructor.
    js_sys::Date::new_0().to_iso_string().into()
}
