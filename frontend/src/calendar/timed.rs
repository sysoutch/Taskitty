//! Week/day timed schedule: hour grid, current-time line and overlap lanes.

use super::*;

/// Height of an hour in the timed Day/Week schedule. A fixed, comfortably
/// tappable row makes absolute event placement predictable while the schedule
/// itself scrolls independently from the Calendar header.
pub(super) const TIMED_HOUR_HEIGHT: f64 = 64.0;

/// Local clock placement for a stored ISO timestamp. Calendar day labels are
/// local-calendar values, so this deliberately uses the browser's local clock
/// rather than slicing the UTC representation.
pub(super) fn local_time_for_iso(iso: &str) -> Option<(String, u32)> {
    let date = js_sys::Date::new(&JsValue::from_str(iso));
    if !date.get_time().is_finite() { return None; }
    let key = format!("{:04}-{:02}-{:02}", date.get_full_year(), date.get_month() + 1, date.get_date());
    Some((key, (date.get_hours() * 60 + date.get_minutes()) as u32))
}

/// Date-only values are represented by midnight in the Unity-compatible schema.
/// They belong in the all-day lane, not as a misleading 00:00 appointment.
pub(super) fn date_only_iso(iso: &str) -> bool {
    iso.get(10..16).is_some_and(|time| time == "T00:00")
}

pub(super) fn hour_label(hour: u32) -> String {
    match hour {
        0 => "12 AM".into(),
        12 => "12 PM".into(),
        1..=11 => format!("{hour} AM"),
        _ => format!("{} PM", hour - 12),
    }
}

thread_local! {
    /// Scroll offset of the timed schedule per period (first day + length), so a
    /// re-render or a Day/Week round trip keeps the user's place.
    static TIMED_SCROLL: std::cell::RefCell<std::collections::HashMap<String, i32>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Minutes since local midnight.
pub(super) fn current_minute() -> u32 {
    let now = js_sys::Date::new_0();
    now.get_hours() * 60 + now.get_minutes()
}

/// After mount: restore the saved offset for the same period, else open at the
/// current time (today visible) or 7 AM, leaving an hour of context above.
pub(super) fn restore_timed_scroll(period_key: String, shows_today: bool) {
    let saved = TIMED_SCROLL.with(|cell| cell.borrow().get(&period_key).copied());
    let start_minute = if shows_today { current_minute().saturating_sub(60) } else { 7 * 60 };
    let target = saved.unwrap_or((f64::from(start_minute) / 60.0 * TIMED_HOUR_HEIGHT) as i32);
    let Some(window) = web_sys::window() else { return };
    let callback = Closure::once_into_js(move || {
        if let Some(el) = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.query_selector(".cal-time-scroll").ok().flatten())
        {
            el.set_scroll_top(target);
            TIMED_SCROLL.with(|cell| { cell.borrow_mut().insert(period_key, target); });
        }
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
}

/// Vertical space one timed block takes, including the gap to the next.
pub(super) const TIMED_BLOCK_PITCH: f64 = 22.0;

/// Tops (px) for blocks sorted by time. Each sits at its own time unless the
/// previous block would cover it, then directly below that one: these are
/// moments rather than durations, so a busy hour stays readable in order. A
/// run reaching the end of the day is pushed back up to stay on the grid.
pub(super) fn stacked_block_tops(minutes: &[u32]) -> Vec<f64> {
    let mut tops: Vec<f64> = Vec::with_capacity(minutes.len());
    for minute in minutes {
        let exact = f64::from(*minute) / 60.0 * TIMED_HOUR_HEIGHT;
        tops.push(tops.last().map_or(exact, |previous| exact.max(previous + TIMED_BLOCK_PITCH)));
    }
    let mut limit = 24.0 * TIMED_HOUR_HEIGHT - TIMED_BLOCK_PITCH;
    for top in tops.iter_mut().rev() {
        *top = top.min(limit);
        limit = *top - TIMED_BLOCK_PITCH;
    }
    tops
}

/// Timed schedule shared by Day and Week. Month keeps the compact chip grid;
/// all-day values remain visible above the hour slots, while every enabled
/// non-milestone timestamp with a real time-of-day gets an absolute position.
pub(super) fn TimedScheduleView(
    m: AppModel,
    days: Vec<(String, String)>,
    tasks: Vec<CalendarTask>,
    filter: CalendarDateFilter,
) -> AnyView {
    let mut all_day: Vec<Vec<Chip>> = vec![Vec::new(); days.len()];
    let mut timed: Vec<Vec<(Chip, u32)>> = vec![Vec::new(); days.len()];
    for (index, (key, _)) in days.iter().enumerate() {
        for chip in chips_for_day(&tasks, &filter, key) {
            let clock = (!matches!(chip.kind, ChipKind::Milestone) && !chip.date.is_empty())
                .then(|| local_time_for_iso(&chip.date))
                .flatten()
                .filter(|(local_key, _)| local_key == key)
                .filter(|_| !date_only_iso(&chip.date));
            if let Some((_, minute)) = clock {
                timed[index].push((chip, minute));
            } else {
                all_day[index].push(chip);
            }
        }
        timed[index].sort_by_key(|(_, minute)| *minute);
    }
    let columns = days.len();
    let hours = (0..24).map(|hour| view! { <div class="cal-time-label">{hour_label(hour)}</div> }).collect::<Vec<_>>();
    let heads = days.iter().map(|(key, label)| view! { <span class:today=*key == today_day_key()>{label.clone()}</span> }).collect::<Vec<_>>();
    let all_day_columns = all_day.into_iter().map(|chips| {
        view! { <div class="cal-all-day-column">{chips.into_iter().map(|chip| {
            let id = chip.id;
            let title = format!("{} — {}", chip.kind.label(), chip.loc);
            let cls = format!("{}{}", chip.kind.classes(), if chip.done { " done" } else { "" });
            let opens_card = !matches!(chip.kind, ChipKind::Milestone);
            view! { <button class=cls type="button" title=title style=format!("--chip-color:{};", chip.kind.color()) on:click=move |_| if opens_card { let m = m.clone(); leptos::task::spawn_local(async move { crate::app::reopen_editor(m, id).await; }); }>{chip.name}</button> }
        }).collect::<Vec<_>>()}</div> }
    }).collect::<Vec<_>>();
    let today = today_day_key();
    let today_index = days.iter().position(|(key, _)| *key == today);
    let period_key = format!("{}+{}", days.first().map(|(key, _)| key.as_str()).unwrap_or_default(), days.len());
    // A minute tick keeps the "now" line current; cleared when the view is rebuilt.
    let now_minute = RwSignal::new(current_minute());
    if let Some(window) = web_sys::window() {
        let tick = Closure::<dyn Fn()>::new(move || now_minute.set(current_minute()));
        let handle = window.set_interval_with_callback_and_timeout_and_arguments_0(tick.as_ref().unchecked_ref(), 60_000).unwrap_or(0);
        tick.forget();
        on_cleanup(move || if let Some(window) = web_sys::window() { window.clear_interval_with_handle(handle); });
    }
    restore_timed_scroll(period_key.clone(), today_index.is_some());
    let time_columns = timed.into_iter().enumerate().map(|(column, items)| {
        let tops = stacked_block_tops(&items.iter().map(|(_, minute)| *minute).collect::<Vec<_>>());
        let is_today = Some(column) == today_index;
        view! { <div class="cal-time-column" class:today=is_today>
            {is_today.then(|| view! { <div class="cal-now-line" style=move || format!("top:{}px", f64::from(now_minute.get()) / 60.0 * TIMED_HOUR_HEIGHT) aria-hidden="true"></div> })}
            {items.into_iter().zip(tops).map(|((chip, minute), top)| {
            let id = chip.id;
            let title = format!("{} at {:02}:{:02} — {}", chip.kind.label(), minute / 60, minute % 60, chip.loc);
            let cls = format!("cal-time-block{}{}", if chip.done { " done" } else { "" }, if chip.is_occurrence { " occurrence" } else { "" });
            view! { <button class=cls type="button" title=title style=format!("--time-top:{top}px;--chip-color:{};", chip.kind.color()) on:click=move |_| { let m = m.clone(); leptos::task::spawn_local(async move { crate::app::reopen_editor(m, id).await; }); }><span class="cal-block-time">{format!("{:02}:{:02}", minute / 60, minute % 60)}</span><span class="cal-block-name">{chip.name}</span></button> }
        }).collect::<Vec<_>>()}</div> }
    }).collect::<Vec<_>>();
    view! {
        // One scroller: the day header and all-day lane stick to the top, the hour
        // gutter to the left, so both stay aligned whichever way the grid scrolls.
        <section class="cal-timed-panel" style=format!("--timed-days:{columns}")>
            <div class="cal-time-scroll" on:scroll=move |ev| {
                if let Some(el) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) {
                    TIMED_SCROLL.with(|cell| { cell.borrow_mut().insert(period_key.clone(), el.scroll_top()); });
                }
            }>
                <div class="cal-timed-head"><span class="cal-corner">"Time"</span>{heads}</div>
                <div class="cal-all-day"><span class="cal-corner">"All day"</span>{all_day_columns}</div>
                <div class="cal-time-grid"><aside>{hours}</aside><div class="cal-time-columns">{time_columns}</div></div>
            </div>
        </section>
    }.into_any()
}
