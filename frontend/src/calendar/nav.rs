//! Calendar data fetching, navigation between periods and per-day chips.

use super::*;

/// One populated day cell of the grid.
#[derive(Clone)]
pub(super) struct DayCell {
    pub(super) day: u32,
    pub(super) is_today: bool,
    pub(super) chips: Vec<Chip>,
    /// `YYYY-MM-DD` key — exposed as `data-day` for drag hit-testing.
    pub(super) key: String,
}

/// Fetches the cards for `[from, to)` narrowed by `scope` (empty dimensions are
/// unrestricted; non-empty ones AND together) and replaces the task signal.
pub(super) async fn fetch_range(
    m: AppModel,
    from: String,
    to: String,
    scope: &CalendarScopeFilter,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    match crate::ipc::calendar_tasks(
        from,
        to,
        scope.boards.clone(),
        scope.tags.clone(),
        scope.members.clone(),
    )
    .await
    {
        Ok(v) => set_tasks.set(v),
        Err(e) => set_status(m, format!("failed to load calendar: {e}")),
    }
}

/// Refetches whatever range is currently visible (day/week/month/year/decade) with the
/// given scope filters — used after navigation, view switches, and filter toggles.
pub(super) fn refetch(
    m: AppModel,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope: &CalendarScopeFilter,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    let (from, to) = match view_mode.get() {
        CalView::Day => day.get().range(),
        CalView::Week => week.get().range(),
        CalView::Month => month.get().range(),
        CalView::Year => year.get().range(),
        CalView::Decade => decade.get().range(),
    };
    let scope = scope.clone();
    leptos::task::spawn_local(async move { fetch_range(m, from, to, &scope, set_tasks).await });
}

/// Navigates the visible range by `dir` periods (0 = jump back to today's
/// day/week/month, the current year, or the current decade).
pub(super) fn navigate(
    m: AppModel,
    dir: i32,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_month: WriteSignal<Month>,
    set_week: WriteSignal<Week>,
    set_day: WriteSignal<Day>,
    set_year: WriteSignal<Year>,
    set_decade: WriteSignal<Decade>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    match view_mode.get() {
        CalView::Day => {
            let next = if dir == 0 {
                Day::today()
            } else {
                day.get().shift(dir)
            };
            set_day.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
        CalView::Week => {
            let next = if dir == 0 {
                Week::today()
            } else {
                week.get().shift(dir)
            };
            set_week.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
        CalView::Month => {
            let next = if dir == 0 {
                Month::today()
            } else {
                month.get().shift(dir)
            };
            set_month.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
        CalView::Year => {
            let next = if dir == 0 {
                Year::today()
            } else {
                year.get().shift(dir)
            };
            set_year.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
        CalView::Decade => {
            let next = if dir == 0 {
                Decade::today()
            } else {
                decade.get().shift(dir)
            };
            set_decade.set(next);
            let (from, to) = next.range();
            let scope = scope_filter.get().clone();
            leptos::task::spawn_local(
                async move { fetch_range(m, from, to, &scope, set_tasks).await },
            );
        }
    }
}

/// Switches the day/week/month/year/decade view, persists the choice, and refetches (the
/// visible range changes with it).
pub(super) fn switch_view(
    m: AppModel,
    next: CalView,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    if view_mode.get() == next {
        return;
    }
    view_mode.set(next);
    save_view(next);
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Toggles one scope id in `dim`, persists the selection, and refetches the
/// visible range so the grid reflects it immediately.
pub(super) fn toggle_scope_id(
    m: AppModel,
    dim: ScopeDim,
    id: i64,
    scope_filter: RwSignal<CalendarScopeFilter>,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    scope_filter.update(|f| match dim {
        ScopeDim::Board => toggle_in(&mut f.boards, id),
        ScopeDim::Tag => toggle_in(&mut f.tags, id),
        ScopeDim::Member => toggle_in(&mut f.members, id),
    });
    save_scope_filter(&scope_filter.get());
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Clears every scope dimension (restores the unfiltered result set) and refetches.
pub(super) fn clear_scope(
    m: AppModel,
    scope_filter: RwSignal<CalendarScopeFilter>,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    scope_filter.set(CalendarScopeFilter::default());
    save_scope_filter(&scope_filter.get());
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Jumps from the year view into month view on one specific month: sets the month
/// anchor and the view mode together so the refetch covers exactly that month.
pub(super) fn jump_to_month(
    m: AppModel,
    target: Month,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_month: WriteSignal<Month>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    set_month.set(target);
    view_mode.set(CalView::Month);
    save_view(CalView::Month);
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Jumps from the month/week view into the Day view of one specific date: sets the day
/// anchor and the view mode together so the refetch covers exactly that day (task 152).
pub(super) fn jump_to_day(
    m: AppModel,
    target: Day,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_day: WriteSignal<Day>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    set_day.set(target);
    view_mode.set(CalView::Day);
    save_view(CalView::Day);
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

/// Jumps from the decade view into year view on one specific year: sets the year
/// anchor and the view mode together so the refetch covers exactly that year (task 170).
pub(super) fn jump_to_year(
    m: AppModel,
    target: Year,
    view_mode: RwSignal<CalView>,
    month: ReadSignal<Month>,
    week: ReadSignal<Week>,
    day: ReadSignal<Day>,
    year: ReadSignal<Year>,
    decade: ReadSignal<Decade>,
    scope_filter: RwSignal<CalendarScopeFilter>,
    set_year: WriteSignal<Year>,
    set_tasks: WriteSignal<Vec<CalendarTask>>,
) {
    set_year.set(target);
    view_mode.set(CalView::Year);
    save_view(CalView::Year);
    refetch(
        m,
        view_mode,
        month,
        week,
        day,
        year,
        decade,
        &scope_filter.get(),
        set_tasks,
    );
}

pub(super) fn chip_from(t: &CalendarTask, kind: ChipKind) -> Chip {
    let loc = if t.board_name.is_empty() || t.list_name.is_empty() {
        [t.board_name.clone(), t.list_name.clone()]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    } else {
        format!("{}/{}", t.board_name, t.list_name)
    };
    let date = match kind {
        ChipKind::Start => t.start_datetime.clone().unwrap_or_default(),
        ChipKind::Due | ChipKind::Milestone => t.due_datetime.clone().unwrap_or_default(),
        // Historical fields remain read-only, but Day/Week need their actual
        // timestamp to place them at the correct hour.
        ChipKind::Added => t.added_datetime.clone().unwrap_or_default(),
        ChipKind::Finished => t.done_datetime.clone().unwrap_or_default(),
        ChipKind::Released => t.released_datetime.clone().unwrap_or_default(),
    };
    Chip {
        id: t.id,
        kind,
        name: t.name.clone(),
        loc,
        done: t.done,
        is_occurrence: t.is_occurrence,
        date,
    }
}

/// Chips for one grid day (`key` = `YYYY-MM-DD`): every enabled date field of
/// every task that falls on that day. A card with several enabled dates in the
/// month therefore contributes one chip per matching field — start and due on
/// different days land in their respective cells. Milestone rows (task 84) are
/// not a card date field, so they draw whenever their due date lands on the day
/// regardless of the filter toggles.
pub(super) fn chips_for_day(tasks: &[CalendarTask], filter: &CalendarDateFilter, key: &str) -> Vec<Chip> {
    let mut chips = vec![];
    for t in tasks {
        if t.is_milestone && on_day(t.due_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Milestone));
            continue;
        }
        if filter.start && t.has_start_date && on_day(t.start_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Start));
        }
        if filter.due && t.has_due_date && on_day(t.due_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Due));
        }
        if filter.added && on_day(t.added_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Added));
        }
        if filter.finished && on_day(t.done_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Finished));
        }
        if filter.released && on_day(t.released_datetime.as_deref(), key) {
            chips.push(chip_from(t, ChipKind::Released));
        }
    }
    chips.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then(a.kind.order().cmp(&b.kind.order()))
    });
    chips
}
