//! Calendar area (parity with Unity's `UR_TkCalendarViewPanel`): a 7-column month
//! grid or a single-week row showing cards whose enabled date fields fall in the
//! visible range, as chips. The header toggles which of the five card date fields
//! place a chip — added / start / due / done / released (start + due on by default)
//! and switches between day/week/month/year/decade views; persistent board/tag/member scope
//! filters narrow the fetched cards (any-of within each dimension, AND across).
//! Data comes from `ipc::calendar_tasks(from, to, boardIds, tagIds, memberIds)`;
//! dates are UTC ISO-8601 strings compared lexicographically by the backend.
//! Clicking a chip opens that card's editor modal (via `app::reopen_editor`, which
//! fetches non-resident cards first). Start/due chips are draggable onto another
//! day to reschedule that date field (the time-of-day is kept); historical
//! timestamps stay read-only. Recurring cards additionally render one chip per
//! occurrence inside the visible range (task 85): those carry `is_occurrence`,
//! get an `.occurrence` class, and are never drag-reschedulable — dragging one
//! would rewrite the card's real date field.

use std::collections::HashSet;

use leptos::prelude::*;
use lucide_leptos::{CalendarDays, ChevronLeft, ChevronRight, SlidersHorizontal, X};
use serde::{Deserialize, Serialize};
use taskitty_model::{CalendarTask, Tag};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::app::{set_status, AppModel};

mod periods;
mod prefs;
mod nav;
mod timed;
mod grid;
use periods::*;
use prefs::*;
use nav::*;
use timed::*;
use grid::*;

/// Main area to the right of the sidebar (calendar tab).
pub fn CalendarArea(m: AppModel) -> impl IntoView {
    let (month, set_month) = signal::<Month>(Month::today());
    let (week, set_week) = signal::<Week>(Week::today());
    let (day, set_day) = signal::<Day>(Day::today());
    let (year, set_year) = signal::<Year>(Year::today());
    let (decade, set_decade) = signal::<Decade>(Decade::today());
    let view_mode = RwSignal::new(load_view());
    let (tasks, set_tasks) = signal::<Vec<CalendarTask>>(Vec::new());
    let dates = RwSignal::new(load_date_filter());
    // Persistent scope filters restored from the last session.
    let scope_filter = RwSignal::new(load_scope_filter());
    // Workspace-wide tag options — tags are board-scoped, so a per-board list
    // can't feed them; `list_all_tags` spans every board.
    let (all_tags, set_all_tags) = signal::<Vec<Tag>>(Vec::new());

    // How many chips fit in a day cell as `(max_full, max_with_more)` — measured
    // from the rendered grid on mount; safe defaults until then.
    let (max_chips, set_max_chips) =
        signal::<(usize, usize)>((DEFAULT_MAX_CHIPS, DEFAULT_MAX_CHIPS.saturating_sub(1)));
    // The day selected through a "+N More Tasks" control. Its full list lives
    // in an overlay so every month-grid cell stays the same height.
    let more_tasks_day = RwSignal::new(None::<String>);
    // Chip capacity is re-measured from the mounted month grid after every grid
    // render (see `schedule_grid_remeasure`, called from the month-grid closure)
    // and on window resize — rows fill the available height (minmax(0, 1fr)), so
    // taller rows fit more chips. The listener is registered once here and
    // queries the live DOM per event; a detached calendar simply finds no grid
    // and bails early. (A `NodeRef` + `on_load` cannot be used: its one-shot
    // closure panics when the month panel remounts after a week/month switch.)
    if let Some(window) = web_sys::window() {
        let set_max = set_max_chips;
        let resize_listener = Closure::wrap(Box::new(move |_event: web_sys::Event| {
            remeasure_month_grid(set_max);
        }) as Box<dyn FnMut(_)>);
        let _ = window
            .add_event_listener_with_callback("resize", resize_listener.as_ref().unchecked_ref());
        resize_listener.forget();
    }

    /// Chip gesture that has not yet crossed the movement threshold (still a click).
    let (pending_drag, set_pending_drag) = signal::<Option<PendingDrag>>(None);
    /// Active chip drag past the threshold (start/due chips only).
    let (chip_drag, set_chip_drag) = signal::<Option<ChipDrag>>(None);
    /// Day cell under the pointer during a chip drag ("YYYY-MM-DD", "" = none).
    let hover_day = RwSignal::new(String::new());
    /// Set when a gesture ends as a drag so its trailing click cannot open the editor.
    let suppress_click = RwSignal::new(false);

    // Initial load: workspace-wide tag options plus the visible range (day,
    // week, month or year) narrowed by the persisted scope filters. The initial-range reads are
    // untracked: this body runs while the embedding node is still the active
    // reactive observer, so a plain `.get()` here would subscribe that outer node
    // to these local signals and every later write (navigation, view switch,
    // filter toggle) would remount the whole calendar.
    let (from0, to0) = untrack(|| match view_mode.get() {
        CalView::Day => day.get().range(),
        CalView::Week => week.get().range(),
        CalView::Month => month.get().range(),
        CalView::Year => year.get().range(),
        CalView::Decade => decade.get().range(),
    });
    let scope0 = untrack(|| scope_filter.get().clone());
    leptos::task::spawn_local(async move {
        if let Ok(tags) = crate::ipc::list_all_tags().await {
            set_all_tags.set(tags);
        }
        fetch_range(m, from0, to0, &scope0, set_tasks).await;
    });

    view! {
        <main class="board cal"
            on:pointerdown=move |_| suppress_click.set(false) // clear stale suppression from a finished/cancelled gesture
            on:pointermove=move |ev| {
                let x = ev.client_x() as f32;
                let y = ev.client_y() as f32;
                if let Some(pending) = pending_drag.get() {
                    if (x - pending.start_x).abs() > DRAG_THRESHOLD || (y - pending.start_y).abs() > DRAG_THRESHOLD {
                        set_pending_drag.set(None);
                        set_chip_drag.set(Some(ChipDrag { task_id: pending.task_id, kind: pending.kind, name: pending.name.clone(), date_iso: pending.date_iso.clone() }));
                        suppress_click.set(true); // the trailing click must not open the editor
                    }
                }
                if chip_drag.get().is_some() {
                    let key = day_key_at(x, y).unwrap_or_default();
                    if hover_day.get() != key { set_drop_highlight(&key); hover_day.set(key); }
                }
            }
            on:pointerup=move |ev| { set_pending_drag.set(None); finish_chip_drag(m, &ev, chip_drag, set_chip_drag, hover_day, view_mode, month, week, day, year, decade, scope_filter, set_tasks); }
            on:pointercancel=move |_| { set_pending_drag.set(None); set_chip_drag.set(None); hover_day.set(String::new()); suppress_click.set(false); set_drop_highlight(""); }
        >
            <header class="cal-head view-header vh-roomy">
                <div>
                    <span class="cal-kicker">{move || match view_mode.get() { CalView::Day => "DAILY PLANNING", CalView::Week => "WEEKLY PLANNING", CalView::Month => "MONTHLY PLANNING", CalView::Year => "YEARLY PLANNING", CalView::Decade => "DECADE PLANNING" }}</span>
                    <h2>{move || match view_mode.get() { CalView::Day => day.get().label(), CalView::Week => week.get().label(), CalView::Month => month.get().label(), CalView::Year => year.get().label(), CalView::Decade => decade.get().label() }}</h2>
                </div>
                <div class="cal-head-right vh-tools">
                    <div class="cal-view-toggle" role="group" aria-label="Calendar view">
                        <button class="chip" class:active=move || view_mode.get() == CalView::Day type="button" on:click=move |_| switch_view(m, CalView::Day, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Day"><span class="tb-full">"Day"</span><span class="tb-short" aria-hidden="true">"D"</span></button>
                        <button class="chip" class:active=move || view_mode.get() == CalView::Week type="button" on:click=move |_| switch_view(m, CalView::Week, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Week"><span class="tb-full">"Week"</span><span class="tb-short" aria-hidden="true">"W"</span></button>
                        <button class="chip" class:active=move || view_mode.get() == CalView::Month type="button" on:click=move |_| switch_view(m, CalView::Month, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Month"><span class="tb-full">"Month"</span><span class="tb-short" aria-hidden="true">"M"</span></button>
                        <button class="chip" class:active=move || view_mode.get() == CalView::Year type="button" on:click=move |_| switch_view(m, CalView::Year, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Year"><span class="tb-full">"Year"</span><span class="tb-short" aria-hidden="true">"Y"</span></button>
                        <button class="chip" class:active=move || view_mode.get() == CalView::Decade type="button" on:click=move |_| switch_view(m, CalView::Decade, view_mode, month, week, day, year, decade, scope_filter, set_tasks) title="Decade"><span class="tb-full">"Decade"</span><span class="tb-short" aria-hidden="true">"10Y"</span></button>
                    </div>
                    <div class="cal-nav">
                        <button class="icon-btn" title="Previous period" aria-label="Previous period" on:click=move |_| navigate(m, -1, view_mode, month, week, day, year, decade, scope_filter, set_month, set_week, set_day, set_year, set_decade, set_tasks)><ChevronLeft size=18 /></button>
                        <button class="btn quiet tb-btn" title="Jump to today" aria-label="Today" type="button" on:click=move |_| navigate(m, 0, view_mode, month, week, day, year, decade, scope_filter, set_month, set_week, set_day, set_year, set_decade, set_tasks)><CalendarDays size=15 /><span class="tb-label">"Today"</span></button>
                        <button class="icon-btn" title="Next period" aria-label="Next period" on:click=move |_| navigate(m, 1, view_mode, month, week, day, year, decade, scope_filter, set_month, set_week, set_day, set_year, set_decade, set_tasks)><ChevronRight size=18 /></button>
                    </div>
                </div>
            </header>

            <div class="cal-toolbar">
            <details class="cal-scope-filters" aria-label="Calendar filters"><summary><span class="chip cal-filter-trigger"><SlidersHorizontal size=15 />"Filters"{move || { let f = scope_filter.get(); let count = f.boards.len() + f.tags.len() + f.members.len(); if count > 0 { format!(" · {count}") } else { String::new() } }}</span></summary><div class="cal-scope-filter-window" role="dialog" aria-label="Calendar filters">
                <div class="cal-filter-head"><div><h3><SlidersHorizontal size=18 />"Calendar filters"</h3><p>"Choose which dates show, and narrow them to boards, tags or people."</p></div><button class="icon-btn" type="button" title="Close" aria-label="Close calendar filters" on:click=move |_| { if let Some(element) = web_sys::window().and_then(|window| window.document()).and_then(|document| document.query_selector(".cal-scope-filters").ok().flatten()) { let _ = element.remove_attribute("open"); } }><X size=18 /></button></div>
                <div class="cal-scope-group cal-date-group"><span>"Date markers"</span>
                    <div class="cal-date-filters" aria-label="Date field filters">
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().added
                                on:click=move |_| dates.update(|d| { d.added = !d.added; save_date_filter(d); }) />
                            "Added"
                        </label>
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().start
                                on:click=move |_| dates.update(|d| { d.start = !d.start; save_date_filter(d); }) />
                            "Start"
                        </label>
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().due
                                on:click=move |_| dates.update(|d| { d.due = !d.due; save_date_filter(d); }) />
                            "Due"
                        </label>
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().finished
                                on:click=move |_| dates.update(|d| { d.finished = !d.finished; save_date_filter(d); }) />
                            "Done"
                        </label>
                        <label class="cal-date-toggle">
                            <input type="checkbox"
                                prop:checked=move || dates.get().released
                                on:click=move |_| dates.update(|d| { d.released = !d.released; save_date_filter(d); }) />
                            "Released"
                        </label>
                    </div>
                </div>
                <div class="cal-scope-group"><span>"Boards"</span><div class="chips">{move || {
                    m.boards.get().iter().map(|b| {
                        let id = b.id;
                        let name = b.name.clone();
                        view! { <button class="chip" class:active=move || scope_filter.get().boards.contains(&id) type="button" on:click=move |_| toggle_scope_id(m, ScopeDim::Board, id, scope_filter, view_mode, month, week, day, year, decade, set_tasks)>{name}</button> }
                    }).collect::<Vec<_>>()
                }}</div></div>
                <div class="cal-scope-group"><span>"Tags"</span><div class="chips">{move || {
                    all_tags.get().iter().map(|t| {
                        let id = t.id;
                        let name = t.name.clone();
                        view! { <button class="chip" class:active=move || scope_filter.get().tags.contains(&id) type="button" on:click=move |_| toggle_scope_id(m, ScopeDim::Tag, id, scope_filter, view_mode, month, week, day, year, decade, set_tasks)>{name}</button> }
                    }).collect::<Vec<_>>()
                }}</div></div>
                <div class="cal-scope-group"><span>"Members"</span><div class="chips">{move || {
                    m.members.get().iter().map(|mem| {
                        let id = mem.id;
                        let name = mem.name.clone();
                        view! { <button class="chip" class:active=move || scope_filter.get().members.contains(&id) type="button" on:click=move |_| toggle_scope_id(m, ScopeDim::Member, id, scope_filter, view_mode, month, week, day, year, decade, set_tasks)>{name}</button> }
                    }).collect::<Vec<_>>()
                }}</div></div>
                {move || if scope_filter.get().boards.is_empty() && scope_filter.get().tags.is_empty() && scope_filter.get().members.is_empty() {
                    None
                } else {
                    Some(view! { <button class="chip cal-scope-clear" type="button" on:click=move |_| clear_scope(m, scope_filter, view_mode, month, week, day, year, decade, set_tasks)>Clear filters</button> }.into_any())
                }}
            </div></details>
                <div class="cal-summary" aria-label="Calendar summary">
                    <span><strong>{move || tasks.get().len().to_string()}</strong>" date markers"</span>
                    <span><strong>{move || tasks.get().iter().filter(|task| task.has_due_date && !task.done).count().to_string()}</strong>" open due"</span>
                    {move || legend_items(dates.get())}
                </div>
            </div>

            <div class="cal-content">
                {move || match view_mode.get() {
                    CalView::Day => view! { <div class="cal-timed-wrap">{move || {
                        let d = day.get();
                        TimedScheduleView(m.clone(), vec![(d.key(), format!("{} {}", d.weekday_name(), d.day))], tasks.get(), dates.get())
                    }}</div> }.into_any(),
                    CalView::Month => view! { <section class="cal-month-panel">
                        <div class="cal-weekdays">{
                            ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                                .iter()
                                .map(|d| view! { <span>{(*d).to_string()}</span> })
                                .collect::<Vec<_>>()
                        }</div>

                        <div class=move || {
                            let visible = month.get();
                            let weeks = visible.weeks();
                            format!("cal-grid cal-month-weeks-{weeks}")
                        } on:click=move |ev| open_day_from_grid(&ev, suppress_click, m.clone(), view_mode, month, week, day, year, decade, scope_filter, set_day, set_tasks)>{move || {
                            let mth = month.get();
                            let ts = tasks.get();
                            let now = js_sys::Date::new_0();
                            let is_this_month = now.get_full_year() == mth.year && now.get_month() + 1 == mth.mon;
                            let today_day = if is_this_month { now.get_date() } else { 0 };

                            let mut cells: Vec<Option<DayCell>> = vec![None; mth.lead()];
                            for day in 1..=mth.days() {
                                let key = mth.day_key(day);
                                let d = dates.get();
                                cells.push(Some(DayCell { day, is_today: day == today_day, chips: chips_for_day(&ts, &d, &key), key }));
                            }
                            while (cells.len() % 7) != 0 {
                                cells.push(None);
                            }

                            // Re-measure chip capacity after this render's DOM patch lands.
                            schedule_grid_remeasure(set_max_chips);
                            cells.iter().map(|cell| match cell {
                                None => view! { <div class="cal-cell other"></div> }.into_any(),
                                Some(c) => DayCellView(m.clone(), c, suppress_click, set_pending_drag, max_chips, more_tasks_day).into_any(),
                            }).collect::<Vec<_>>()
                        }}
                        </div>
                    </section> }.into_any(),
                    CalView::Week => view! { <div class="cal-timed-wrap">{move || {
                        let wk = week.get();
                        let labels = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
                        let days = wk.days().iter().enumerate().map(|(i, key)| (key.clone(), format!("{} {}", labels[i], wk.day_num(i)))).collect();
                        TimedScheduleView(m.clone(), days, tasks.get(), dates.get())
                    }}</div> }.into_any(),
                    CalView::Year => view! { <section class="cal-month-panel cal-year-panel">
                        <div class="cal-grid">{move || {
                            let y = year.get();
                            let ts = tasks.get();
                            let df = dates.get();
                            (1..=12).map(|mon| {
                                let count = month_chip_count(&ts, &df, y.year, mon);
                                view! { <button class="cal-monthcell" type="button" on:click=move |_| jump_to_month(m.clone(), Month::new(y.year, mon), view_mode, month, week, day, year, decade, scope_filter, set_month, set_tasks)>
                                    <span class="cal-monthname">{MONTH_NAMES_SHORT[(mon - 1) as usize].to_string()}</span>
                                    {if count == 0 { None } else { Some(view! { <span class="cal-monthcount">{count.to_string()}</span> }) }}
                                </button> }
                            }).collect::<Vec<_>>()
                        }}
                        </div>
                    </section> }.into_any(),
                    CalView::Decade => view! { <section class="cal-month-panel cal-decade-panel">
                        <div class="cal-grid">{move || {
                            let d = decade.get();
                            let ts = tasks.get();
                            let df = dates.get();
                            d.years().iter().map(|&y| {
                                let count = year_chip_count(&ts, &df, y);
                                view! { <button class="cal-yearcell" type="button" on:click=move |_| jump_to_year(m.clone(), Year { year: y }, view_mode, month, week, day, year, decade, scope_filter, set_year, set_tasks)>
                                    <span class="cal-yearname">{y.to_string()}</span>
                                    {if count == 0 { None } else { Some(view! { <span class="cal-yearcount">{count.to_string()}</span> }) }}
                                </button> }
                            }).collect::<Vec<_>>()
                        }}
                        </div>
                    </section> }.into_any(),
                }}
                {crate::app::dock_sidebar(m, move || view! {
                <aside class="cal-agenda">
                    <header><span>"UPCOMING"</span><strong>"Schedule"</strong></header>
                    {move || {
                        let mut upcoming = tasks.get();
                        upcoming.sort_by_key(|task| task.due_datetime.clone().or(task.start_datetime.clone()).unwrap_or_default());
                        if upcoming.is_empty() {
                            view! { <div class="cal-agenda-empty"><CalendarDays size=34 /><strong>"No cards scheduled"</strong><p>"Add a start or due date to a card and it will appear here."</p></div> }.into_any()
                        } else {
                            view! { <div class="cal-agenda-list">{upcoming.into_iter().take(8).map(|task| { let date = task.due_datetime.clone().or(task.start_datetime.clone()).and_then(|value| value.get(..10).map(str::to_string)).unwrap_or_else(|| "Unscheduled".into()); let color = if task.is_milestone { ChipKind::Milestone.color().to_string() } else if task.has_color { task.color.unwrap_or_else(|| "#69d5e7".into()) } else { "#69d5e7".into() }; view! { <article class="cal-agenda-item" style=format!("--agenda-color:{color}")><i></i><div><strong>{task.name}</strong><span>{format!("{} · {}", date, task.board_name)}</span></div></article> }}).collect::<Vec<_>>()}</div> }.into_any()
                        }
                    }}
                </aside>
                }.into_any())}
            </div>
            {move || more_tasks_day.get().map(|key| {
                let shown = chips_for_day(&tasks.get(), &dates.get(), &key);
                let title = format!("Tasks on {key}");
                let aria_label = title.clone();
                view! {
                    <div class="modal-backdrop cal-more-backdrop" on:click=move |_| more_tasks_day.set(None)>
                        <section class="cal-more-overlay" role="dialog" aria-modal="true" aria-label=aria_label on:click=move |ev| ev.stop_propagation()>
                            <header>
                                <div><span class="cal-kicker">"DAY TASKS"</span><h3>{title}</h3><p>{format!("{} date marker{}", shown.len(), if shown.len() == 1 { "" } else { "s" })}</p></div>
                                <button class="modal-close" type="button" title="Close task list" aria-label="Close task list" on:click=move |_| more_tasks_day.set(None)><X size=18 /></button>
                            </header>
                            <div class="cal-more-list">
                                {shown.iter().map(|chip| ChipView(m.clone(), chip, suppress_click, set_pending_drag).into_any()).collect::<Vec<_>>()}
                            </div>
                        </section>
                    </div>
                }.into_any()
            })}
        </main>
    }.into_any()
}

fn DayCellView(
    m: AppModel,
    c: &DayCell,
    suppress_click: RwSignal<bool>,
    set_pending_drag: WriteSignal<Option<PendingDrag>>,
    max_chips: ReadSignal<(usize, usize)>,
    more_tasks_day: RwSignal<Option<String>>,
) -> impl IntoView {
    let cls = if c.is_today {
        "cal-cell today"
    } else {
        "cal-cell"
    };
    // Lift the cell's data so the reactive fragments below can outlive `c`; each
    // fragment moves its own copy of key/chips (the signals are Copy).
    let total = c.chips.len();
    let chips_f = c.chips.clone();
    let key_l = c.key.clone();
    view! {
        <div class=cls data-day=c.key.clone()>
            <div class="cal-dayhead"><span class="cal-daynum">{c.day.to_string()}</span>{if total == 0 { None } else { Some(view! { <span class="cal-item-count">{total.to_string()}</span> }) }}</div>
            <div class="cal-chips">
                {move || {
                    // Capped to what fits in the uniform cell. Overflow moves to
                    // the day-task overlay instead of expanding this cell.
                    let (max_full, max_with_more) = max_chips.get();
                    let shown = chip_visibility(chips_f.len(), max_full, max_with_more).0;
                    chips_f.iter().take(shown)
                        .map(|chip| ChipView(m.clone(), chip, suppress_click, set_pending_drag).into_any())
                        .collect::<Vec<_>>()
                }}
            </div>
            {move || {
                // Overflow line below the visible chips: "+N More Tasks..." while
                // some are hidden, "Show less" while expanded. It never takes part
                // in chip dragging — it only toggles this cell's expansion. A fresh
                // key clone per render lets each click handler own its copy.
                let line_key = key_l.clone();
                let line: Option<AnyView> = if total == 0 { None } else {
                    let (max_full, max_with_more) = max_chips.get();
                    chip_visibility(total, max_full, max_with_more).1.map(|hidden| {
                        view! { <button class="cal-more" type="button" title=format!("Show {hidden} more tasks") on:click=move |ev| { ev.stop_propagation(); more_tasks_day.set(Some(line_key.clone())); }>{format!("+{hidden} More Tasks...")}</button> }.into_any()
                    })
                };
                line
            }}
        </div>
    }
}

fn ChipView(
    m: AppModel,
    c: &Chip,
    suppress_click: RwSignal<bool>,
    set_pending_drag: WriteSignal<Option<PendingDrag>>,
) -> impl IntoView {
    let cls = format!(
        "{}{}{}",
        c.kind.classes(),
        if c.done { " done" } else { "" },
        // Recurrence occurrences (task 85) get their own class for styling and
        // e2e targeting; they are read-only chips of the base card.
        if c.is_occurrence { " occurrence" } else { "" }
    );
    let title = format!("{} — {}", c.kind.label(), c.loc);
    // Lift the chip's data out before moving it into the (non-'static) handlers;
    // `reopen_editor` fetches the card if it is not resident in the board graph
    // or detail cache. Only start/due chips are draggable — historical
    // timestamps stay read-only, and recurrence occurrences never drag at all:
    // rescheduling one would rewrite the base card's real date field.
    let chip_id = c.id;
    let kind = c.kind;
    let name = c.name.clone();
    let date_iso = c.date.clone();
    // Milestone chips (task 84) are display-only: they represent a milestone
    // deadline, not a card — the id can even collide with a real card's, so
    // clicking one must never open an editor.
    let opens_card = !matches!(kind, ChipKind::Milestone);
    let draggable = matches!(kind, ChipKind::Start | ChipKind::Due) && !c.is_occurrence;
    view! {
        <span class=cls title=title style=format!("--chip-color:{};", c.kind.color())
            on:pointerdown=move |ev| {
                if !draggable || ev.button() != 0 { return; }
                ev.prevent_default(); // no text selection while dragging a chip
                if let Some(el) = ev.target().and_then(|t| t.dyn_ref::<web_sys::Element>().cloned()) {
                    let _ = el.set_pointer_capture(ev.pointer_id()); // keep move/up flowing to this chip even off-grid
                }
                set_pending_drag.set(Some(PendingDrag { task_id: chip_id, kind, name: name.clone(), date_iso: date_iso.clone(), start_x: ev.client_x() as f32, start_y: ev.client_y() as f32 }));
            }
            on:click=move |_| {
                if !opens_card { return; } // milestone chip — nothing to open
                if suppress_click.get() { suppress_click.set(false); return; } // this click ended a drag
                let m2 = m.clone(); leptos::task::spawn_local(async move { crate::app::reopen_editor(m2, chip_id).await });
            }>
            {if c.done { "✓ ".to_string() } else { String::new() }}{c.name.clone()}
        </span>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_timed_blocks_share_a_cluster_side_by_side() {
        // 9:00 and 9:10 overlap (two lanes); 9:35 reuses lane 0 in that cluster
        // because 9:00's box ended at 9:30; 11:00 stands alone.
        assert_eq!(overlap_lanes(&[]), vec![]);
        // Far apart: each block keeps the whole column.
        assert_eq!(overlap_lanes(&[540, 660]), vec![(0, 1, 1), (0, 1, 1)]);
        // Same moment: three equal lanes.
        assert_eq!(overlap_lanes(&[600, 600, 600]), vec![(0, 1, 3), (1, 1, 3), (2, 1, 3)]);
        // A chain: 9:00 touches 9:10, which touches 9:25. 9:25 reuses lane 0.
        assert_eq!(overlap_lanes(&[540, 550, 565]), vec![(0, 1, 2), (1, 1, 2), (0, 1, 2)]);
        // 9:30 clears 9:05 but touches 9:15, so it widens over the second lane only.
        assert_eq!(overlap_lanes(&[540, 545, 555, 570]), vec![(0, 1, 3), (1, 1, 3), (2, 1, 3), (0, 2, 3)]);
    }

    fn task(name: &str) -> CalendarTask {
        CalendarTask {
            id: 1,
            board_id: 2,
            board_name: "Board".into(),
            list_name: "List".into(),
            name: name.into(),
            has_color: false,
            color: None,
            done: false,
            is_occurrence: false,
            is_milestone: false,
            has_start_date: false,
            start_datetime: None,
            has_due_date: false,
            due_datetime: None,
            added_datetime: None,
            done_datetime: None,
            released_datetime: None,
        }
    }

    #[test]
    fn month_week_count_matches_rendered_calendar_rows() {
        assert_eq!(month_week_rows(0, 28), 4); // Monday-first February
        assert_eq!(month_week_rows(2, 31), 5); // October 2026
        assert_eq!(month_week_rows(5, 31), 6); // Saturday-first 31-day month
    }

    #[test]
    fn several_enabled_dates_produce_chips_on_their_respective_days() {
        let mut t = task("Card A");
        t.has_start_date = true;
        t.start_datetime = Some("2026-09-06T08:00:00.000Z".into());
        t.has_due_date = true;
        t.due_datetime = Some("2026-09-07T17:00:00.000Z".into());
        let filter = CalendarDateFilter::default(); // start + due on

        let day6 = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-06");
        assert_eq!(day6.len(), 1);
        assert_eq!(day6[0].kind, ChipKind::Start);
        assert_eq!(day6[0].name, "Card A");
        assert_eq!(day6[0].id, 1); // chip carries the task id for editor opening

        let day7 = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-07");
        assert_eq!(day7.len(), 1);
        assert_eq!(day7[0].kind, ChipKind::Due);

        // A day with no matching date stays empty.
        assert!(chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-08").is_empty());
    }

    #[test]
    fn disabled_date_fields_contribute_no_chips() {
        let mut t = task("Card B");
        t.has_start_date = true;
        t.start_datetime = Some("2026-09-10T08:00:00.000Z".into());
        t.added_datetime = Some("2026-09-10T09:00:00.000Z".into());

        let mut filter = CalendarDateFilter::default();
        assert_eq!(
            chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-10").len(),
            1
        ); // start only

        filter.added = true;
        let both = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-10");
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].kind, ChipKind::Start); // start sorts before added

        filter.start = false;
        let only_added = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-10");
        assert_eq!(only_added.len(), 1);
        assert_eq!(only_added[0].kind, ChipKind::Added);
    }

    #[test]
    fn same_day_dates_stack_as_multiple_chips() {
        let mut t = task("Card C");
        t.has_start_date = true;
        t.start_datetime = Some("2026-09-12T08:00:00.000Z".into());
        t.has_due_date = true;
        t.due_datetime = Some("2026-09-12T17:00:00.000Z".into());
        let filter = CalendarDateFilter::default();

        let chips = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-12");
        assert_eq!(chips.len(), 2);
        assert_eq!(chips[0].kind, ChipKind::Start);
        assert_eq!(chips[1].kind, ChipKind::Due);
    }

    #[test]
    fn chip_colors_follow_the_date_type() {
        // The palette must stay in sync with the legend swatches in
        // `_visual-polish.scss` (.cal-legend.* rules).
        assert_eq!(ChipKind::Start.color(), "#62a8ff");
        assert_eq!(ChipKind::Due.color(), "#f4bc5b");
        assert_eq!(ChipKind::Added.color(), "#69d5e7");
        assert_eq!(ChipKind::Finished.color(), "#7ed957");
        assert_eq!(ChipKind::Released.color(), "#ff8fa3");
        assert_eq!(ChipKind::Milestone.color(), "#a78bfa");
    }

    #[test]
    fn timed_grid_uses_readable_hour_labels_and_keeps_midnight_all_day() {
        assert_eq!(hour_label(0), "12 AM");
        assert_eq!(hour_label(12), "12 PM");
        assert_eq!(hour_label(15), "3 PM");
        assert!(date_only_iso("2026-10-06T00:00:00.000Z"));
        assert!(!date_only_iso("2026-10-06T14:30:00.000Z"));
    }

    #[test]
    fn milestone_rows_draw_their_own_chip_regardless_of_filters() {
        let mut ms = task("Ship v1.0");
        ms.is_milestone = true;
        ms.has_due_date = true;
        ms.due_datetime = Some("2026-09-20T00:00:00.000Z".into());

        // The milestone chip draws on its due day with the default filter…
        let chips = chips_for_day(
            std::slice::from_ref(&ms),
            &CalendarDateFilter::default(),
            "2026-09-20",
        );
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].kind, ChipKind::Milestone);

        // …and stays drawn even with every card date-field toggle off — it is a
        // milestone deadline, not a card date field (task 84).
        let mut off = CalendarDateFilter::default();
        off.start = false;
        off.due = false;
        assert_eq!(
            chips_for_day(std::slice::from_ref(&ms), &off, "2026-09-20").len(),
            1
        );

        // Other days stay empty.
        assert!(chips_for_day(
            std::slice::from_ref(&ms),
            &CalendarDateFilter::default(),
            "2026-09-21"
        )
        .is_empty());
    }

    #[test]
    fn reschedule_splices_the_new_day_and_keeps_the_time() {
        assert_eq!(
            move_iso_to_day("2026-09-15T17:30:00.000Z", "2026-09-20"),
            "2026-09-20T17:30:00.000Z"
        );
        assert_eq!(
            move_iso_to_day("2026-09-15T08:00:00.000Z", "2026-10-01"),
            "2026-10-01T08:00:00.000Z"
        );
    }

    #[test]
    fn reschedule_falls_back_to_a_default_time_for_malformed_input() {
        assert_eq!(
            move_iso_to_day("garbage", "2026-09-20"),
            "2026-09-20T09:00:00.000Z"
        );
    }

    #[test]
    fn chips_carry_the_date_value_for_drag_rescheduling() {
        let mut t = task("Card D");
        t.has_due_date = true;
        t.due_datetime = Some("2026-09-18T17:00:00.000Z".into());
        let filter = CalendarDateFilter::default();

        let chips = chips_for_day(std::slice::from_ref(&t), &filter, "2026-09-18");
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].date, "2026-09-18T17:00:00.000Z"); // time-of-day survives a drag

        // Historical fields retain their timestamp for Day/Week hour placement,
        // while remaining read-only for drag rescheduling.
        t.added_datetime = Some("2026-09-18T09:00:00.000Z".into());
        t.done_datetime = Some("2026-09-18T11:00:00.000Z".into());
        t.released_datetime = Some("2026-09-18T13:00:00.000Z".into());
        let mut hist_filter = CalendarDateFilter::default();
        hist_filter.due = false;
        hist_filter.added = true;
        hist_filter.finished = true;
        hist_filter.released = true;
        let added_chips = chips_for_day(std::slice::from_ref(&t), &hist_filter, "2026-09-18");
        assert_eq!(added_chips.len(), 3);
        assert_eq!(added_chips[0].date, "2026-09-18T09:00:00.000Z");
        assert_eq!(added_chips[1].date, "2026-09-18T11:00:00.000Z");
        assert_eq!(added_chips[2].date, "2026-09-18T13:00:00.000Z");
    }

    #[test]
    fn chip_visibility_caps_overflow_and_counts_hidden() {
        // Everything fits: show all chips, no overflow line.
        assert_eq!(chip_visibility(0, 3, 2), (0, None));
        assert_eq!(chip_visibility(1, 3, 2), (1, None));
        assert_eq!(chip_visibility(3, 3, 2), (3, None));

        // Overflow: cap at the with-more capacity and report the hidden count.
        assert_eq!(chip_visibility(4, 3, 2), (2, Some(2)));
        assert_eq!(chip_visibility(10, 3, 2), (2, Some(8)));

        // Degenerate capacities never hide every chip of a non-empty day.
        assert_eq!(chip_visibility(5, 1, 0), (1, Some(4)));
    }

    #[test]
    fn year_range_covers_january_through_december() {
        let (from, to) = Year { year: 2026 }.range();
        assert_eq!(from, "2026-01-01T00:00:00.000Z");
        assert_eq!(to, "2027-01-01T00:00:00.000Z");
    }

    #[test]
    fn year_shift_never_drops_below_year_one() {
        assert_eq!(Year { year: 2026 }.shift(1).year, 2027);
        assert_eq!(Year { year: 2026 }.shift(-1).year, 2025);
        assert_eq!(Year { year: 1 }.shift(-5).year, 1);
    }

    #[test]
    fn cal_view_persists_all_variants() {
        for v in [CalView::Day, CalView::Week, CalView::Month, CalView::Year] {
            let json = serde_json::to_string(&v).unwrap();
            assert_eq!(serde_json::from_str::<CalView>(&json).unwrap(), v);
        }
    }

    #[test]
    fn month_chip_count_counts_distinct_cards_with_enabled_fields() {
        let mut t = task("Card E");
        t.has_start_date = true;
        t.start_datetime = Some("2026-09-12T08:00:00.000Z".into());
        t.has_due_date = true;
        t.due_datetime = Some("2026-09-15T17:00:00.000Z".into()); // same month as start
        let filter = CalendarDateFilter::default();

        assert_eq!(
            month_chip_count(std::slice::from_ref(&t), &filter, 2026, 9),
            1
        ); // counted once
        assert_eq!(
            month_chip_count(std::slice::from_ref(&t), &filter, 2026, 10),
            0
        );
        assert_eq!(
            month_chip_count(std::slice::from_ref(&t), &filter, 2025, 9),
            0
        );

        // A card whose only September date is a disabled field does not count.
        let mut t2 = task("Card F");
        t2.added_datetime = Some("2026-09-03T09:00:00.000Z".into());
        assert_eq!(
            month_chip_count(std::slice::from_ref(&t2), &filter, 2026, 9),
            0
        );

        let mut filter_added = CalendarDateFilter::default();
        filter_added.added = true;
        assert_eq!(
            month_chip_count(std::slice::from_ref(&t2), &filter_added, 2026, 9),
            1
        );
    }

    #[test]
    fn occurrence_rows_render_as_read_only_chips() {
        // A synthesized recurrence row (task 85) carries only its anchored field
        // plus is_occurrence — it must produce exactly one chip flagged as an
        // occurrence, and nothing for the fields it does not carry.
        let mut t = task("Recurring");
        t.is_occurrence = true;
        t.has_due_date = true;
        t.due_datetime = Some("2026-10-05T17:00:00.000Z".into());
        let filter = CalendarDateFilter::default();

        let chips = chips_for_day(std::slice::from_ref(&t), &filter, "2026-10-05");
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].kind, ChipKind::Due);
        assert!(chips[0].is_occurrence); // read-only: no drag handlers attached
        assert_eq!(chips[0].id, 1); // still opens the base card's editor

        // The row carries no start date — no chip for it on any other day.
        assert!(chips_for_day(std::slice::from_ref(&t), &filter, "2026-10-04").is_empty());
    }

    #[test]
    fn month_chip_count_counts_recurring_card_and_its_occurrences_once() {
        // Base card row (anchor) plus two synthesized occurrence rows of the same
        // card in one month count as a single card.
        let mut base = task("Recurring");
        base.has_due_date = true;
        base.due_datetime = Some("2026-10-05T17:00:00.000Z".into());
        let mut occ_a = base.clone();
        occ_a.is_occurrence = true;
        occ_a.due_datetime = Some("2026-10-12T17:00:00.000Z".into());
        let mut occ_b = base.clone();
        occ_b.is_occurrence = true;
        occ_b.due_datetime = Some("2026-10-19T17:00:00.000Z".into());

        let filter = CalendarDateFilter::default();
        let tasks = [base.clone(), occ_a.clone(), occ_b.clone()];
        assert_eq!(month_chip_count(&tasks, &filter, 2026, 10), 1); // one card, three rows
        assert_eq!(month_chip_count(&tasks, &filter, 2026, 11), 0);

        // A different recurring card in the same month counts separately.
        let mut other = task("Other Recurring");
        other.id = 9;
        other.has_due_date = true;
        other.due_datetime = Some("2026-10-20T17:00:00.000Z".into());
        let tasks2 = [base, occ_a, occ_b, other];
        assert_eq!(month_chip_count(&tasks2, &filter, 2026, 10), 2);
    }

    #[test]
    fn day_key_round_trips_through_from_key() {
        // Every cell key the grid can emit parses back to the same day (task 152).
        for d in [
            Day {
                year: 2026,
                mon: 9,
                day: 15,
            },
            Day {
                year: 2027,
                mon: 1,
                day: 31,
            },
        ] {
            let parsed = Day::from_key(&d.key()).expect("grid key must parse");
            assert_eq!(parsed.year, d.year);
            assert_eq!(parsed.mon, d.mon);
            assert_eq!(parsed.day, d.day);
        }
    }

    #[test]
    fn from_key_rejects_malformed_or_out_of_range_keys() {
        assert!(Day::from_key("2026-9-15").is_none()); // not zero-padded
        assert!(Day::from_key("2026-13-01").is_none()); // month out of range
        assert!(Day::from_key("2026-00-15").is_none()); // month zero
        assert!(Day::from_key("2026-09-32").is_none()); // day out of range
        assert!(Day::from_key("garbage").is_none());
        assert!(Day::from_key("").is_none());
    }

    #[test]
    fn decade_label_shows_the_first_and_last_year() {
        assert_eq!(Decade { year: 2020 }.label(), "2020 – 2029");
        assert_eq!(Decade { year: 1 }.label(), "1 – 10");
    }

    #[test]
    fn decade_range_spans_ten_years() {
        let (from, to) = Decade { year: 2020 }.range();
        assert_eq!(from, "2020-01-01T00:00:00.000Z");
        assert_eq!(to, "2030-01-01T00:00:00.000Z"); // half-open: 2029 is included
    }

    #[test]
    fn decade_shift_moves_by_decades_and_clamps_at_the_first() {
        assert_eq!(Decade { year: 2020 }.shift(1).year, 2030);
        assert_eq!(Decade { year: 2020 }.shift(-1).year, 2010);
        assert_eq!(Decade { year: 2010 }.shift(-5).year, 1960);
        assert_eq!(Decade { year: 30 }.shift(-5).year, 1); // clamped at the first decade
    }

    #[test]
    fn decade_years_lists_all_ten_in_order() {
        let years = Decade { year: 2020 }.years();
        assert_eq!(
            years,
            [2020, 2021, 2022, 2023, 2024, 2025, 2026, 2027, 2028, 2029]
        );
    }

    #[test]
    fn year_chip_count_counts_distinct_cards_per_year() {
        let mut a = task("Card A");
        a.has_start_date = true;
        a.start_datetime = Some("2026-03-15T08:00:00.000Z".into());
        let mut b = task("Card B");
        b.id = 7;
        b.has_due_date = true;
        b.due_datetime = Some("2026-11-02T17:00:00.000Z".into());
        let c = task("Card C"); // no dates — never counted

        let filter = CalendarDateFilter::default();
        assert_eq!(
            year_chip_count(&[a.clone(), b.clone(), c], &filter, 2026),
            2
        );
        assert_eq!(year_chip_count(std::slice::from_ref(&a), &filter, 2027), 0);

        // A card with two enabled dates in the same year still counts once.
        let mut d = task("Card D");
        d.id = 8;
        d.has_start_date = true;
        d.start_datetime = Some("2026-01-05T08:00:00.000Z".into());
        d.has_due_date = true;
        d.due_datetime = Some("2026-09-30T17:00:00.000Z".into());
        assert_eq!(year_chip_count(std::slice::from_ref(&d), &filter, 2026), 1);

        // Disabled fields contribute nothing (added is off by default).
        let mut e = task("Card E");
        e.id = 9;
        e.added_datetime = Some("2026-05-01T09:00:00.000Z".into());
        assert_eq!(year_chip_count(std::slice::from_ref(&e), &filter, 2026), 0);

        // Milestones count by due date regardless of the toggles (same rule as months).
        let mut f = task("Milestone F");
        f.id = 10;
        f.is_milestone = true;
        f.due_datetime = Some("2026-07-04T09:00:00.000Z".into());
        assert_eq!(year_chip_count(std::slice::from_ref(&f), &filter, 2026), 1);
    }
}
