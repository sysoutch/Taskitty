//! Editor sections: tags, members, recurrence/estimate summaries and Markdown toolbar helpers.

use super::*;

/// Edit/Preview switch for a Markdown field: the button names what a click shows.
pub(super) fn preview_toggle(preview: RwSignal<bool>) -> impl IntoView {
    view! {
        <button type="button" class="tb-toggle ed-mode-toggle" aria-pressed=move || preview.get().to_string() on:click=move |_| preview.update(|on| *on = !*on)>
            {move || if preview.get() { view! { <Pencil size=14 />"Edit" }.into_any() } else { view! { <Eye size=14 />"Preview" }.into_any() }}
        </button>
    }
}

/// Match keywords for a tag name (card 121): the tag's own name plus — for the
/// "bug" tag — "fix", since fixing something is bug work.
pub(super) fn tag_match_keywords(tag_name: &str) -> Vec<String> {
    let lower = tag_name.to_lowercase();
    let mut keywords = vec![lower];
    if keywords[0] == "bug" {
        keywords.push("fix".to_string());
    }
    keywords
}

/// Board tags suggested from the card's text (card 103, extended by card 121):
/// unassigned board tags whose name — or one of its extra match keywords — appears
/// case-insensitively in the task name or description. Shared by the editor's
/// "Suggested from text" row and the save-time auto-assignment.
pub fn suggested_tags(
    board_tags: &[Tag],
    assigned_ids: &[i64],
    name: &str,
    description: Option<&str>,
) -> Vec<Tag> {
    let haystack = format!("{} {}", name, description.unwrap_or_default()).to_lowercase();
    board_tags
        .iter()
        .filter(|tag| !assigned_ids.contains(&tag.id) && !tag.name.is_empty())
        .filter(|tag| {
            tag_match_keywords(&tag.name)
                .iter()
                .any(|keyword| haystack.contains(keyword.as_str()))
        })
        .cloned()
        .collect()
}

/// Tags the save-time auto-assignment (card 121) will actually apply: text-suggested
/// tags minus anything the user removed from the card during this editing session
/// (card 282), so a manual removal survives the following "Save changes".
pub fn auto_assign_candidates(
    board_tags: &[Tag],
    assigned_ids: &[i64],
    dismissed_ids: &[i64],
    name: &str,
    description: Option<&str>,
) -> Vec<Tag> {
    suggested_tags(board_tags, assigned_ids, name, description)
        .iter()
        .filter(|tag| !dismissed_ids.contains(&tag.id))
        .cloned()
        .collect()
}

/// Card 135 redesign helpers for the task editor modal.

/// One-line summary of a card's recurrence settings (or "None").
pub(super) fn recurrence_summary(task: &Task) -> String {
    if !task.repeat {
        return "None".to_string();
    }
    let unit = task.repeat_unit.as_deref().unwrap_or("day");
    let interval = task.repeat_interval.max(1);
    let mut summary = format!(
        "Every {} {}",
        interval,
        match unit {
            "week" => "week(s)",
            "month" => "month(s)",
            "year" => "year(s)",
            _ => "day(s)",
        }
    );
    if task.repeat_day_of_week > 0 && unit == "week" {
        let weekday = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ]
        .get((task.repeat_day_of_week % 7) as usize)
        .copied()
        .unwrap_or("day");
        summary.push_str(&format!(" on {}", weekday));
    }
    if let Some(end) = task
        .repeat_end_date_time
        .as_deref()
        .filter(|value| !value.is_empty())
    {
        summary.push_str(&format!(" until {}", end.get(..10).unwrap_or(end)));
    }
    summary
}

// Recurrence details. The stored values are the Unity-compatible integers
// (`repeat_day_of_week`, `repeat_ordinal_in_month`, `repeat_month_of_year`,
// 0 = not set); the editor shows them as named choices instead of numbers.

/// Weekday values as stored: 1 = Monday … 6 = Saturday, 0 = not set. Sunday
/// has no value in the stored range (0..=6 with 0 taken), so it is not offered.
pub(super) const WEEKDAY_CHOICES: [(i64, &str); 7] = [
    (0, "Any day"), (1, "Monday"), (2, "Tuesday"), (3, "Wednesday"), (4, "Thursday"), (5, "Friday"), (6, "Saturday"),
];

pub(super) const WEEK_OF_MONTH_CHOICES: [(i64, &str); 6] = [
    (0, "Any week"), (1, "First"), (2, "Second"), (3, "Third"), (4, "Fourth"), (5, "Fifth"),
];

pub(super) const MONTH_CHOICES: [(i64, &str); 13] = [
    (0, "Any month"), (1, "January"), (2, "February"), (3, "March"), (4, "April"), (5, "May"), (6, "June"),
    (7, "July"), (8, "August"), (9, "September"), (10, "October"), (11, "November"), (12, "December"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RepeatField {
    Weekday,
    WeekOfMonth,
    Month,
}

/// Whether a recurrence detail belongs on screen: a weekday for weekly and
/// longer schedules, a week of the month for monthly and yearly ones, a month
/// for yearly ones. A field that already holds a value always shows, so
/// nothing saved earlier becomes unreachable when the unit changes.
pub(super) fn repeat_field_shown(field: RepeatField, unit: &str, stored: &str) -> bool {
    let has_value = stored.trim().parse::<i64>().is_ok_and(|value| value != 0);
    let fits_unit = match field {
        RepeatField::Weekday => matches!(unit, "week" | "month" | "year"),
        RepeatField::WeekOfMonth => matches!(unit, "month" | "year"),
        RepeatField::Month => unit == "year",
    };
    has_value || fits_unit
}

/// A labelled dropdown bound to one recurrence value (kept as a numeric
/// string, like the other editor fields, and parsed on save).
pub(super) fn repeat_choice(label: &'static str, aria: &'static str, value: RwSignal<String>, choices: &'static [(i64, &'static str)]) -> AnyView {
    // A stored value outside the named range (possible from other clients)
    // stays selectable instead of silently becoming "not set".
    let stored = value.get_untracked().trim().parse::<i64>().unwrap_or(0);
    let unknown = (!choices.iter().any(|(number, _)| *number == stored)).then(|| view! { <option value=stored.to_string()>{format!("Number {stored}")}</option> });
    view! {
        <label class="field">
            <span>{label}</span>
            <select aria-label=aria prop:value=move || value.get() on:change=move |ev| value.set(crate::app::event_target_value(&ev))>
                {choices.iter().map(|(number, name)| view! { <option value=number.to_string()>{*name}</option> }).collect::<Vec<_>>()}
                {unknown}
            </select>
        </label>
    }
    .into_any()
}

/// Compact estimate range from the card's duration-bearing tags (or "None").
pub(super) fn estimate_summary(tags: &[Tag]) -> String {
    let estimates: Vec<&Tag> = tags
        .iter()
        .filter(|tag| tag.use_estimated_completion_duration)
        .collect();
    if estimates.is_empty() {
        return "None".to_string();
    }
    let min: f64 = estimates
        .iter()
        .map(|tag| tag.min_estimated_completion_time)
        .sum();
    let max: f64 = estimates
        .iter()
        .map(|tag| tag.max_estimated_completion_time)
        .sum();
    let unit = tags
        .iter()
        .find(|tag| tag.use_estimated_completion_duration)
        .and_then(|tag| tag.min_estimated_completion_time_unit.clone())
        .unwrap_or_else(|| "hours".to_string());
    if (max - min).abs() < f64::EPSILON {
        format!("{min} {unit}")
    } else {
        format!("{min}–{max} {unit}")
    }
}

/// Tag chips for the Tags row of the editor's right column.
pub(super) fn tag_chips(m: AppModel, card_id: i64, tags: &[Tag]) -> AnyView {
    if tags.is_empty() {
        return view! { <span class="muted small">"None"</span> }.into_any();
    }
    let chips = tags.iter().map(|tag| {
        let tag_id = tag.id;
        let name = tag.name.clone();
        // Same colour dot as the board filter's tag chips, so a tag looks the same everywhere.
        let style = tag.color.as_deref().filter(|c| !c.is_empty()).map(|c| format!("--chip-color:{c}"));
        let has_color = style.is_some();
        view! {
            <button class="chip ed-tag-chip" type="button" style=style title="Remove tag from this card" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { remove_tag_flow(m2, card_id, tag_id).await }); }>{has_color.then(|| view! { <span class="chip-dot" aria-hidden="true"></span> })}{name}<span class="chip-x" aria-hidden="true">{"×"}</span></button>
        }
    }).collect::<Vec<_>>();
    view! { <span class="ed-chips">{chips}</span> }.into_any()
}

/// Markdown toolbar action for the description editor.
#[derive(Clone, Copy)]
pub(super) enum MdKind {
    Bold,
    Italic,
    Underline,
    BulletList,
    NumberedList,
    Link,
    Code,
}

/// Current local time as a value for `<input type="datetime-local">`.
pub(super) fn now_local_input() -> String {
    // `Date::new(&JsValue::UNDEFINED)` maps to `new Date(undefined)` → Invalid Date;
    // `new_0()` is the real zero-argument constructor (same fix as `now_utc`).
    let d = js_sys::Date::new_0(); // new Date() → now
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}",
        d.get_full_year(),
        d.get_month() as u32 + 1,
        d.get_date(),
        d.get_hours(),
        d.get_minutes()
    )
}

/// Wraps the current textarea selection (or a placeholder) in markdown markers
/// and restores focus + selection inside the new markup. The description field is
/// looked up by id — a NodeRef::on_load cannot be used here because it panics on
/// remount (tachys 0.2 one-shot closure) and this modal remounts every reopen.
pub(super) fn apply_markdown(m: AppModel, kind: MdKind) {
    let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector("#ed-desc").ok().flatten())
        .and_then(|n| n.dyn_ref::<web_sys::HtmlTextAreaElement>().cloned())
    else {
        return;
    };
    let (before_sel, after_sel) = match kind {
        MdKind::Bold => ("**", "**"),
        MdKind::Italic => ("*", "*"),
        MdKind::Underline => ("__", "__"),
        MdKind::Code => ("`", "`"),
        MdKind::Link => ("[", "](url)"),
        _ => ("", ""),
    };
    let value = el.value();
    let start = el
        .selection_start()
        .ok()
        .flatten()
        .map(|v| v as usize)
        .unwrap_or(value.len())
        .min(value.len());
    let end = el
        .selection_end()
        .ok()
        .flatten()
        .map(|v| v as usize)
        .unwrap_or(start)
        .clamp(start, value.len());
    let selected = &value[start..end];
    let body = if selected.is_empty() {
        "text".to_string()
    } else {
        selected.to_string()
    };
    let (insert, sel_off) = match kind {
        MdKind::BulletList => (format!("\n- {body}"), 2),
        MdKind::NumberedList => (format!("\n1. {body}"), 3),
        _ => (format!("{before_sel}{body}{after_sel}"), before_sel.len()),
    };
    let next = format!("{}{}{}", &value[..start], insert, &value[end..]);
    el.set_value(&next);
    m.edit_desc.set(next.clone());
    let new_start = start + sel_off;
    let new_end = new_start + body.len();
    let _ = el.set_selection_range(new_start as u32, new_end as u32);
    el.focus();
}

/// Days between 1970-01-01 and a civil date (proleptic Gregorian; Howard
/// Hinnant's `days_from_civil`). Kept here because `SystemTime` and chrono's
/// clock are unavailable on wasm32-unknown-unknown.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    // The count runs on years that start in March, so leap days fall at the end.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let year_of_era = y - era * 400;
    let month_from_march = (month as i64 + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Unix seconds of a timestamp given as epoch seconds or as ISO-8601 UTC
/// ("2025-01-02T03:04:05Z", with or without fractional seconds).
fn timestamp_seconds(value: &str) -> Option<i64> {
    if let Ok(seconds) = value.parse::<i64>() {
        return Some(seconds);
    }
    let digits: String = value.chars().filter(|c| c.is_ascii_digit()).take(14).collect();
    if digits.len() != 14 {
        return None;
    }
    let year = digits.get(0..4)?.parse::<i64>().ok()?;
    let month = digits.get(4..6)?.parse::<u32>().ok()?;
    let day = digits.get(6..8)?.parse::<u32>().ok()?;
    let hour = digits.get(8..10)?.parse::<i64>().ok()?;
    let minute = digits.get(10..12)?.parse::<i64>().ok()?;
    let second = digits.get(12..14)?.parse::<i64>().ok()?;
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// "x ago" wording for a gap in seconds, in the largest unit that fits.
fn ago_label(gap_seconds: i64) -> String {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    const WEEK: i64 = 7 * DAY;
    const MONTH: i64 = 30 * DAY;
    const YEAR: i64 = 365 * DAY;
    match gap_seconds {
        gap if gap < MINUTE => "just now".to_string(),
        gap if gap < HOUR => format!("{}m ago", gap / MINUTE),
        gap if gap < DAY => format!("{}h ago", gap / HOUR),
        gap if gap < 2 * WEEK => format!("{}d ago", gap / DAY),
        gap if gap < 2 * MONTH => format!("{}w ago", gap / WEEK),
        gap if gap < YEAR => format!("{}mo ago", gap / MONTH),
        gap => format!("{}y ago", gap / YEAR),
    }
}

/// Relative "x ago" label for the Activity card's latest comment (also used by the profile Mentions tab).
pub(crate) fn relative_time(iso_utc: &str) -> String {
    let Some(then) = timestamp_seconds(iso_utc) else {
        return String::new();
    };
    // Portable clock: SystemTime/Instant panic on wasm32-unknown-unknown.
    let now = (now_ms() / 1000) as i64;
    ago_label((now - then).abs())
}

/// A timestamp as people write it, in local time: "21 Nov 2026, 15:03".
/// Falls back to the raw value when the browser cannot parse it.
pub(crate) fn readable_datetime(iso_utc: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(iso_utc));
    if date.get_time().is_nan() {
        return iso_utc.to_string();
    }
    let month = MONTHS.get(date.get_month() as usize).copied().unwrap_or("");
    format!("{} {} {}, {:02}:{:02}", date.get_date(), month, date.get_full_year(), date.get_hours(), date.get_minutes())
}

#[cfg(test)]
mod time_tests {
    use super::*;

    #[test]
    fn iso_timestamps_convert_to_unix_seconds() {
        // The old formula was off by about 2.47 million days ("2472608d ago").
        assert_eq!(timestamp_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(timestamp_seconds("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(timestamp_seconds("2026-12-15T09:30:57.469Z"), Some(1_797_327_057));
        assert_eq!(timestamp_seconds("1797327057"), Some(1_797_327_057));
        assert_eq!(timestamp_seconds("not a date"), None);
    }

    #[test]
    fn repeat_details_follow_the_unit_but_never_hide_a_stored_value() {
        assert!(!repeat_field_shown(RepeatField::Weekday, "day", "0"));
        assert!(repeat_field_shown(RepeatField::Weekday, "week", "0"));
        assert!(!repeat_field_shown(RepeatField::WeekOfMonth, "week", "0"));
        assert!(repeat_field_shown(RepeatField::WeekOfMonth, "month", ""));
        assert!(!repeat_field_shown(RepeatField::Month, "month", "0"));
        assert!(repeat_field_shown(RepeatField::Month, "year", "0"));
        // Saved earlier under another unit: still reachable.
        assert!(repeat_field_shown(RepeatField::Month, "day", "8"));
        assert!(repeat_field_shown(RepeatField::WeekOfMonth, "day", "2"));
    }

    #[test]
    fn gaps_use_the_largest_fitting_unit() {
        assert_eq!(ago_label(30), "just now");
        assert_eq!(ago_label(5 * 60), "5m ago");
        assert_eq!(ago_label(3 * 3_600), "3h ago");
        assert_eq!(ago_label(26 * 86_400), "3w ago");
        assert_eq!(ago_label(100 * 86_400), "3mo ago");
        assert_eq!(ago_label(800 * 86_400), "2y ago");
    }
}

pub(super) fn tag_section(m: AppModel, task: &Task) -> AnyView {
    let card_id = task.id;
    let board_id = m.selected.get();
    let assigned = task.tags.clone();
    let assigned_ids = assigned.iter().map(|tag| tag.id).collect::<Vec<_>>();
    let board_tags = m.board.get().map(|board| board.tags).unwrap_or_default();
    let available: Vec<Tag> = board_tags
        .iter()
        .filter(|tag| !assigned_ids.contains(&tag.id))
        .cloned()
        .collect();
    // Auto-suggest (card 103, extended by card 121): unassigned board tags whose name appears in the card's
    // name or description, so a matching tag can be applied with one click.
    let suggested = suggested_tags(
        &board_tags,
        &assigned_ids,
        &task.name,
        task.description.as_deref(),
    );
    let new_tag = RwSignal::new(String::new());
    view! {
        <section class="tag-editor ed-tag-body">
            <p class="muted small">"Use a duration-bearing tag to include this card in Project Outlook."</p>
            <div class="tag-editor-rows">{assigned.into_iter().map(|tag| tag_row(m, card_id, tag)).collect::<Vec<_>>()}</div>
            {if suggested.is_empty() { view! {}.into_any() } else { view! { <div class="tag-editor-suggested"><span class="muted small">"Suggested from text:"</span>{suggested.into_iter().map(|tag| { let tag_id = tag.id; let name = tag.name.clone(); view! { <button class="chip suggested" type="button" title="Tag name found in this card's text — click to assign" on:click=move |_| { let m2 = m; leptos::task::spawn_local(async move { assign_tag_flow(m2, card_id, tag_id).await; }); }>{name}</button> } }).collect::<Vec<_>>()}</div> }.into_any() }}
            {if available.is_empty() { view! {}.into_any() } else { view! { <div class="tag-editor-available"><span class="muted small">"Add existing:"</span>{available.into_iter().map(|tag| { let tag_id = tag.id; let name = tag.name.clone(); view! { <button class="chip" type="button" on:click=move |_| { let m2 = m; leptos::task::spawn_local(async move { assign_tag_flow(m2, card_id, tag_id).await; }); }>{name}</button> } }).collect::<Vec<_>>()}</div> }.into_any() }}
            <div class="row tag-editor-create"><input class="text" placeholder="New tag…" prop:value=move || new_tag.get() on:input=move |ev| new_tag.set(crate::app::event_target_value(&ev))/><button class="btn" type="button" on:click=move |_| { let name = new_tag.get().trim().to_string(); if name.is_empty() || board_id == 0 { return; } new_tag.set(String::new()); let m2 = m; leptos::task::spawn_local(async move { create_and_assign_tag_flow(m2, card_id, board_id, name).await; }); }>{"Create and add"}</button></div>
        </section>
    }.into_any()
}

pub(super) fn tag_row(m: AppModel, card_id: i64, tag: Tag) -> AnyView {
    let enabled = RwSignal::new(tag.use_estimated_completion_duration);
    let min = RwSignal::new(tag.min_estimated_completion_time.to_string());
    let max = RwSignal::new(tag.max_estimated_completion_time.to_string());
    let unit = RwSignal::new(
        tag.min_estimated_completion_time_unit
            .clone()
            .unwrap_or_else(|| "hours".into()),
    );
    let tag_id = tag.id;
    let tag_name = tag.name.clone();
    view! { <article class="tag-editor-row"><div class="tag-editor-row-head"><strong>{tag_name}</strong><button class="icon-btn danger" type="button" title="Remove tag from this card" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { remove_tag_flow(m2, card_id, tag_id).await; }); }>{"×"}</button></div><label class="tag-estimate-toggle"><input type="checkbox" prop:checked=move || enabled.get() on:change=move |_| enabled.update(|value| *value = !*value)/>" Include in Project Outlook"</label><div class="tag-estimate-fields"><label>"Min"<input type="number" min="0" step="0.25" prop:value=move || min.get() on:input=move |ev| min.set(crate::app::event_target_value(&ev))/></label><label>"Max"<input type="number" min="0" step="0.25" prop:value=move || max.get() on:input=move |ev| max.set(crate::app::event_target_value(&ev))/></label><label>"Unit"<select prop:value=move || unit.get() on:change=move |ev| unit.set(crate::app::event_target_value(&ev))><option value="minutes">"Minutes"</option><option value="hours">"Hours"</option><option value="days">"Days"</option><option value="weeks">"Weeks"</option></select></label><button class="btn" type="button" on:click=move |_| { let mut update = tag.clone(); update.use_estimated_completion_duration = enabled.get(); update.min_estimated_completion_time = min.get().parse().unwrap_or(0.0); update.max_estimated_completion_time = max.get().parse().unwrap_or(update.min_estimated_completion_time); update.min_estimated_completion_time_unit = Some(unit.get()); update.max_estimated_completion_time_unit = Some(unit.get()); let m2=m; leptos::task::spawn_local(async move { save_tag_flow(m2, card_id, update).await; }); }>{"Save estimate"}</button></div></article> }.into_any()
}

pub(super) async fn assign_tag_flow(m: AppModel, card_id: i64, tag_id: i64) {
    match crate::ipc::add_tag_to_card(card_id, tag_id).await {
        Ok(()) => {
            refresh_editor_after_tag_change(m, card_id).await;
            // Re-assigning clears any earlier dismissal, so a later save may
            // auto-assign the tag again if the user removes it once more.
            m.edit_dismissed_tag_ids.update(|ids| ids.retain(|id| *id != tag_id));
        }
        Err(error) => set_status(m, format!("could not add tag: {error}")),
    }
}
pub(super) async fn remove_tag_flow(m: AppModel, card_id: i64, tag_id: i64) {
    match crate::ipc::remove_tag_from_card(card_id, tag_id).await {
        Ok(()) => {
            refresh_editor_after_tag_change(m, card_id).await;
            // Card 282: remember that the user removed this tag from the card
            // being edited, so the save-time auto-assign (card 121) cannot pull
            // it back in from a text match when "Save changes" runs. The refresh
            // below re-opens the editor for the same card, which keeps this
            // session's dismissals.
            m.edit_dismissed_tag_ids.update(|ids| {
                if !ids.contains(&tag_id) {
                    ids.push(tag_id);
                }
            });
        }
        Err(error) => set_status(m, format!("could not remove tag: {error}")),
    }
}
pub(super) async fn create_and_assign_tag_flow(m: AppModel, card_id: i64, board_id: i64, name: String) {
    match crate::ipc::create_tag(board_id, name, None).await {
        Ok(tag_id) => match crate::ipc::add_tag_to_card(card_id, tag_id).await {
            Ok(()) => {
                crate::app::refresh_board(m).await;
                refresh_editor_after_tag_change(m, card_id).await;
            }
            Err(error) => set_status(m, format!("could not assign new tag: {error}")),
        },
        Err(error) => set_status(m, format!("could not create tag: {error}")),
    }
}
pub(super) async fn save_tag_flow(m: AppModel, card_id: i64, tag: Tag) {
    match crate::ipc::save_tag(&tag).await {
        Ok(()) => {
            crate::app::refresh_board(m).await;
            refresh_editor_after_tag_change(m, card_id).await;
        }
        Err(error) => set_status(m, format!("could not save tag estimate: {error}")),
    }
}

pub(super) async fn refresh_editor_after_tag_change(m: AppModel, card_id: i64) {
    crate::app::refresh_task_details(m, card_id).await;
    crate::app::reopen_editor(m, card_id).await;
}

pub(super) fn member_section(m: AppModel, task: &Task) -> AnyView {
    let card_id = task.id;
    let assigned = task.members.clone();
    let assigned_ids = assigned.iter().map(|member| member.id).collect::<Vec<_>>();
    let all_members = m.members.get();
    let available = all_members
        .iter()
        .filter(|member| !assigned_ids.contains(&member.id))
        .cloned()
        .collect::<Vec<_>>();
    let new_member = RwSignal::new(String::new());
    view! {
        <section class="member-editor ed-member-body">
            <p class="muted small">"Assign people to this card, then maintain their name and role without leaving the task."</p>
            <div class="member-editor-rows">{assigned.into_iter().map(|member| assigned_member_row(m, card_id, member)).collect::<Vec<_>>()}</div>
            {if available.is_empty() { view! {}.into_any() } else { view! { <div class="member-editor-available"><span class="muted small">"Assign existing:"</span>{available.into_iter().map(|member| { let id = member.id; let name = member.name.clone(); view! { <button class="chip" type="button" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { assign_member_flow(m2, card_id, id).await; }); }>{name}</button> } }).collect::<Vec<_>>()}</div> }.into_any() }}
            <div class="row member-editor-create"><input class="text" placeholder="New member…" prop:value=move || new_member.get() on:input=move |ev| new_member.set(crate::app::event_target_value(&ev))/><button class="btn" type="button" on:click=move |_| { let name = new_member.get().trim().to_string(); if name.is_empty() { return; } new_member.set(String::new()); let m2=m; leptos::task::spawn_local(async move { create_and_assign_member_flow(m2, card_id, name).await; }); }>{"Create and assign"}</button></div>
            {if all_members.is_empty() { view! {}.into_any() } else { view! { <details class="member-editor-manage"><summary>"Manage members"</summary><div class="member-editor-manage-list">{all_members.into_iter().map(|member| member_manage_row(m, card_id, member)).collect::<Vec<_>>()}</div></details> }.into_any() }}
        </section>
    }.into_any()
}

pub(super) fn assigned_member_row(m: AppModel, card_id: i64, member: Member) -> AnyView {
    let member_id = member.id;
    let description = member.description.clone().unwrap_or_default();
    view! { <article class="member-editor-row"><span class="member-initial" aria-hidden="true">{member.name.chars().next().unwrap_or('?').to_ascii_uppercase().to_string()}</span><div><strong>{member.name}</strong>{if description.is_empty() { view! {}.into_any() } else { view! { <small>{description}</small> }.into_any() }}</div><button class="icon-btn danger" type="button" title="Remove member from this card" on:click=move |_| { let m2=m; leptos::task::spawn_local(async move { remove_member_from_card_flow(m2, card_id, member_id).await; }); }>{"×"}</button></article> }.into_any()
}

pub(super) fn member_manage_row(m: AppModel, card_id: i64, member: Member) -> AnyView {
    let member_id = member.id;
    let initial = member
        .name
        .chars()
        .next()
        .unwrap_or('?')
        .to_ascii_uppercase()
        .to_string();
    let avatar_preview = member.avatar.as_deref().and_then(image_data_url);
    let name = RwSignal::new(member.name);
    let description = RwSignal::new(member.description.unwrap_or_default());
    view! { <article class="member-manage-row"><label class="member-avatar-upload" title="Choose an avatar image">{match avatar_preview { Some(url) => view! { <img src=url alt="" /> }.into_any(), None => view! { <span>{initial}</span> }.into_any() }}<input type="file" accept="image/*" style="display:none" on:change=move |ev| { let Some(target) = ev.target() else { return }; let Some(input) = target.dyn_ref::<web_sys::HtmlInputElement>() else { return }; if let Some(file) = input.files().and_then(|files| files.item(0)) { let m2=m; leptos::task::spawn_local(async move { upload_member_avatar_flow(m2, card_id, member_id, file).await; }); } let _ = input.set_value(""); }/></label><input class="text" aria-label="Member name" prop:value=move || name.get() on:input=move |ev| name.set(crate::app::event_target_value(&ev))/><input class="text" aria-label="Member role or description" placeholder="Role or description" prop:value=move || description.get() on:input=move |ev| description.set(crate::app::event_target_value(&ev))/><button class="btn" type="button" on:click=move |_| { let trimmed = name.get().trim().to_string(); if trimmed.is_empty() { set_status(m, "member name cannot be empty"); return; } let role = description.get().trim().to_string(); let m2=m; leptos::task::spawn_local(async move { save_member_flow(m2, card_id, member_id, trimmed, role).await; }); }>{"Save"}</button></article> }.into_any()
}

pub(super) async fn refresh_editor_after_member_change(m: AppModel, card_id: i64) {
    match crate::ipc::list_members().await {
        Ok(members) => m.members.set(members),
        Err(error) => set_status(m, format!("could not refresh members: {error}")),
    }
    crate::app::refresh_board(m).await;
    crate::app::refresh_task_details(m, card_id).await;
    crate::app::reopen_editor(m, card_id).await;
}

pub(super) async fn assign_member_flow(m: AppModel, card_id: i64, member_id: i64) {
    match crate::ipc::add_member_to_card(card_id, member_id).await {
        Ok(()) => refresh_editor_after_member_change(m, card_id).await,
        Err(error) => set_status(m, format!("could not assign member: {error}")),
    }
}
pub(super) async fn remove_member_from_card_flow(m: AppModel, card_id: i64, member_id: i64) {
    match crate::ipc::remove_member_from_card(card_id, member_id).await {
        Ok(()) => refresh_editor_after_member_change(m, card_id).await,
        Err(error) => set_status(m, format!("could not remove member: {error}")),
    }
}
pub(super) async fn create_and_assign_member_flow(m: AppModel, card_id: i64, name: String) {
    match crate::ipc::create_member(name).await {
        Ok(member_id) => assign_member_flow(m, card_id, member_id).await,
        Err(error) => set_status(m, format!("could not create member: {error}")),
    }
}
pub(super) async fn save_member_flow(
    m: AppModel,
    card_id: i64,
    member_id: i64,
    name: String,
    description: String,
) {
    match crate::ipc::save_member(
        member_id,
        name,
        if description.is_empty() {
            None
        } else {
            Some(description)
        },
    )
    .await
    {
        Ok(1) => refresh_editor_after_member_change(m, card_id).await,
        Ok(_) => set_status(m, "member no longer exists"),
        Err(error) => set_status(m, format!("could not save member: {error}")),
    }
}
pub(super) async fn upload_member_avatar_flow(m: AppModel, card_id: i64, member_id: i64, file: web_sys::File) {
    let buffer = match wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await {
        Ok(value) => value,
        Err(_) => {
            set_status(m, "could not read avatar image");
            return;
        }
    };
    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
    if image_data_url(&bytes).is_none() {
        set_status(m, "choose a PNG, JPEG, GIF, or WebP avatar image");
        return;
    }
    match crate::ipc::save_member_avatar(member_id, Some(bytes)).await {
        Ok(1) => refresh_editor_after_member_change(m, card_id).await,
        Ok(_) => set_status(m, "member no longer exists"),
        Err(error) => set_status(m, format!("could not save avatar: {error}")),
    }
}
