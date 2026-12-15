//! Card filter persistence and the filter panel UI.

use super::*;

// ---------------------------------------------------------------------------
// Card filters ("Filter" button in the board header)
//
// The filter types and matching logic live in `taskitty_model::filter` so the
// GUI, the native Markdown export (IPC command / local API / CLI) all apply
// identical semantics. Re-exported here for existing call sites.
// ---------------------------------------------------------------------------

pub use taskitty_model::{CardFilter, DueMode, FilterSection, GroupField, GroupPeriod, GroupPreset, SearchFields};

pub(super) fn filter_storage_key(board_id: i64) -> String {
    format!("taskitty.board-filter.{board_id}")
}

/// Per-board filter persistence is browser-local so it does not alter the
/// Unity-compatible SQLite schema.
pub fn load_saved_filter(board_id: i64) -> CardFilter {
    web_sys::window()
        .and_then(|window| window.local_storage().ok().flatten())
        .and_then(|storage| {
            storage
                .get_item(&filter_storage_key(board_id))
                .ok()
                .flatten()
        })
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

pub fn save_filter(board_id: i64, filter: &CardFilter) {
    if let (Some(window), Ok(json)) = (web_sys::window(), serde_json::to_string(filter)) {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(&filter_storage_key(board_id), &json);
        }
    }
}

pub fn clear_saved_filter(board_id: i64) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.remove_item(&filter_storage_key(board_id));
        }
    }
}

// ---------------------------------------------------------------------------
// Filter panel ("Filter" button in the board header)
// ---------------------------------------------------------------------------

/// Pop-up filter panel rendered between the board header and the lists.
/// `b` is an owned snapshot of the open board.
pub(super) fn FilterPanel(m: AppModel, b: Board) -> AnyView {
    let board_id = b.id;
    let active_section = m.filter_section;
    // Options come from this board: tags are defined on it; members/milestones
    // are whatever actually appears on its cards (deduped, first-seen order).
    let tag_opts: Vec<(i64, String, Option<String>)> = b
        .tags
        .iter()
        .map(|t| (t.id, t.name.clone(), t.color.clone()))
        .collect();
    let mut member_opts: Vec<(i64, String)> = Vec::new();
    let mut milestone_opts: Vec<(i64, String)> = Vec::new();
    for list in &b.lists {
        for t in &list.tasks {
            for mem in &t.members {
                if !member_opts.iter().any(|(id, _)| *id == mem.id) {
                    let name = if mem.name.trim().is_empty() {
                        format!("Member {}", mem.id)
                    } else {
                        mem.name.clone()
                    };
                    member_opts.push((mem.id, name));
                }
            }
            for ms in &t.milestones {
                if !milestone_opts.iter().any(|(id, _)| *id == ms.id) {
                    milestone_opts.push((ms.id, ms.name.clone()));
                }
            }
        }
    }
    let member_opts = member_opts
        .into_iter()
        .map(|(id, name)| (id, name, None))
        .collect::<Vec<_>>();
    let milestone_opts = milestone_opts
        .into_iter()
        .map(|(id, name)| (id, name, None))
        .collect::<Vec<_>>();
    let mut version_opts: Vec<String> = b
        .lists
        .iter()
        .flat_map(|list| list.tasks.iter())
        .flat_map(|task| {
            [
                task.added_in_version.clone(),
                task.done_in_version.clone(),
                task.released_in_version.clone(),
            ]
        })
        .flatten()
        .filter(|version| !version.trim().is_empty())
        .collect();
    version_opts.sort();
    version_opts.dedup();

    // Name lookups for the active-filter summary row.
    let names = StoredValue::new((tag_opts.clone(), member_opts.clone(), milestone_opts.clone()));
    focus_filter_panel();
    view! {
        <div class="filter-panel" tabindex="-1" data-filter-section=move || active_section.get() role="dialog" aria-label="Board filters"
            on:keydown=move |ev| if ev.key() == "Escape" { ev.prevent_default(); m.filter_panel_open.set(false); }>
            <header class="filter-panel-head"><div><h3><SlidersHorizontal size=20 />"Filter cards"</h3><p>"Narrow what this board shows. The cards themselves stay as they are."</p></div><button class="icon-btn" type="button" title="Close" aria-label="Close board filters" on:click=move |_| m.filter_panel_open.set(false)><X size=17 /></button></header>
            <nav class="filter-section-tabs" role="tablist" aria-label="Card filter categories">
                {filter_tab(m, "search", view! { <Search size=15 /> }.into_any(), "Search")}
                {filter_tab(m, "dates", view! { <CalendarDays size=15 /> }.into_any(), "Dates")}
                {filter_tab(m, "people", view! { <Users size=15 /> }.into_any(), "People")}
                {filter_tab(m, "organize", view! { <Tags size=15 /> }.into_any(), "Organize")}
            </nav>
            {move || active_filter_pills(m, names)}
            <div class="filter-panel-body">
            <section class="filter-section filter-search filter-group-search">
                <h4><Search size=15 />"Text search"</h4>
                <div class="filter-search-box">
                    <Search size=16 />
                    <input
                        class="search-input"
                        type="text"
                        placeholder="Search tasks…"
                        aria-label="Search tasks"
                        prop:value=move || m.card_filter.get().search_query.clone()
                        on:input=move |ev| { let v = crate::app::event_target_value(&ev); m.card_filter.update(|f| f.search_query = v); }
                    />
                    {move || (!m.card_filter.get().search_query.is_empty()).then(|| view! {
                        <button class="icon-btn filter-search-clear" type="button" title="Clear search" aria-label="Clear search"
                            on:click=move |_| m.card_filter.update(|f| f.search_query.clear())><X size=14 /></button>
                    })}
                </div>
                <div class="filter-subrow">
                    <span class="filter-sublabel">"Search in"</span>
                    <div class="chips search-field-chips">
                        {SearchFields::ALL.iter().copied().map(|field| search_field_chip(m, field)).collect::<Vec<_>>()}
                    </div>
                </div>
            </section>
            <section class="filter-section filter-group-dates">
                <h4><CalendarDays size=15 />"Due date"</h4>
                <div class="chips">
                    {due_chip(m, DueMode::Any, "All")}
                    {due_chip(m, DueMode::Overdue, "Overdue")}
                    {due_chip(m, DueMode::Today, "Due today")}
                </div>
            </section>
            <section class="filter-section filter-group-organize">
                <h4><Tags size=15 />"Tags"</h4>
                {id_chips(m, FilterSection::Tag, tag_opts)}
            </section>
            <section class="filter-section filter-group-people">
                <h4><Users size=15 />"Members"</h4>
                {id_chips(m, FilterSection::Member, member_opts)}
            </section>
            <section class="filter-section filter-group-organize">
                <h4><Milestone size=15 />"Milestones"</h4>
                {id_chips(m, FilterSection::Milestone, milestone_opts)}
            </section>
            <section class="filter-section filter-group-organize">
                <h4><Package size=15 />"Versions"</h4>
                {version_chips(m, version_opts)}
            </section>
            <section class="filter-section filter-grouping filter-group-dates">
                <h4><ArrowDownWideNarrow size=15 />"Group by date"</h4>
                <div class="filter-subrow">
                    <span class="filter-sublabel">"Presets"</span>
                    <div class="chips group-preset-chips">
                        {GroupPreset::ALL.iter().copied().map(|preset| group_preset_chip(m, preset)).collect::<Vec<_>>()}
                    </div>
                </div>
                <div class="filter-subrow">
                    <span class="filter-sublabel">"Date"</span>
                    <div class="chips group-field-chips">
                        {GroupField::ALL.iter().copied().map(|field| group_field_chip(m, field)).collect::<Vec<_>>()}
                    </div>
                </div>
                // Period and order only mean something while a date is chosen.
                {move || (m.card_filter.get().group_field != GroupField::Off).then(|| view! {
                    <div class="filter-subrow">
                        <span class="filter-sublabel">"Period"</span>
                        <div class="chips group-period-chips">
                            {GroupPeriod::ALL.iter().copied().map(|period| group_period_chip(m, period)).collect::<Vec<_>>()}
                        </div>
                    </div>
                    <div class="filter-subrow">
                        <span class="filter-sublabel">"Order"</span>
                        <button
                            class="chip group-direction"
                            type="button"
                            on:click=move |_| m.card_filter.update(|f| f.toggle_group_direction())
                        >{move || if m.card_filter.get().group_descending {
                            view! { <ArrowDownWideNarrow size=14 />"Newest first" }.into_any()
                        } else {
                            view! { <ArrowUpNarrowWide size=14 />"Oldest first" }.into_any()
                        }}</button>
                    </div>
                })}
            </section>
            <label class="filter-hidden filter-group-organize">
                <span class="filter-hidden-copy"><Eye size=16 /><span><strong>"Show hidden lists and tasks"</strong><small>"Include items flagged as hidden."</small></span></span>
                // The switch shows the inverse of `hide_hidden`: on = hidden items visible.
                <input
                    class="filter-switch"
                    type="checkbox"
                    role="switch"
                    prop:checked=move || !m.card_filter.get().hide_hidden
                    on:change=move |_| m.card_filter.update(|f| f.hide_hidden = !f.hide_hidden)
                />
            </label>
            </div>
            <footer class="filter-panel-foot">
                <button
                    class="btn quiet filter-clear"
                    type="button"
                    prop:disabled=move || { let f = m.card_filter.get(); f.active_count() == 0 && f.group_field == GroupField::Off }
                    on:click=move |_| m.card_filter.set(CardFilter::default())
                ><RotateCcw size=14 />"Clear all"</button>
                <span class="filter-foot-spacer"></span>
                <button class="btn quiet" type="button" title="Restore this filter whenever the board opens" on:click=move |_| { save_filter(board_id, &m.card_filter.get()); set_status(m, "Filter saved for this board"); }><BookmarkPlus size=14 />"Save filter"</button>
                <button class="btn quiet" type="button" title="Stop restoring a saved filter for this board" on:click=move |_| { clear_saved_filter(board_id); set_status(m, "Saved board filter removed"); }><BookmarkX size=14 />"Forget saved"</button>
            </footer>
        </div>
    }
    .into_any()
}

/// Focuses the freshly opened filter panel (next macrotask) so Escape closes it
/// without first clicking inside.
pub(super) fn focus_filter_panel() {
    if let Some(window) = web_sys::window() {
        let focus_window = window.clone();
        let callback = Closure::once_into_js(move || {
            let Some(doc) = focus_window.document() else { return };
            let Ok(Some(panel)) = doc.query_selector(".filter-panel") else { return };
            if doc.active_element().is_some_and(|active| panel.contains(Some(&active))) {
                return;
            }
            if let Some(el) = panel.dyn_ref::<web_sys::HtmlElement>() {
                let _ = el.focus();
            }
        });
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
    }
}

/// Number of active filters a panel tab holds, shown as its badge.
pub(super) fn section_filter_count(f: &CardFilter, section: &str) -> usize {
    match section {
        "search" => usize::from(!f.search_query.trim().is_empty()),
        "dates" => usize::from(f.due != DueMode::Any) + usize::from(f.group_field != GroupField::Off),
        "people" => f.members.len(),
        "organize" => f.tags.len() + f.milestones.len() + f.versions.len() + usize::from(f.hide_hidden),
        _ => 0,
    }
}

pub(super) fn filter_tab(m: AppModel, key: &'static str, icon: AnyView, label: &'static str) -> AnyView {
    let active_section = m.filter_section;
    view! {
        <button class:active=move || active_section.get() == key type="button" role="tab"
            aria-selected=move || crate::app::aria_state(active_section.get() == key)
            on:click=move |_| active_section.set(key)>
            {icon}{label}
            {move || {
                let n = section_filter_count(&m.card_filter.get(), key);
                (n > 0).then(|| view! { <span class="filter-tab-count">{n}</span> })
            }}
        </button>
    }
    .into_any()
}

pub(super) type FilterNames = (
    Vec<(i64, String, Option<String>)>,
    Vec<(i64, String, Option<String>)>,
    Vec<(i64, String, Option<String>)>,
);

/// One removable pill per active filter, so the whole filter state is visible
/// (and undoable) from any tab.
pub(super) fn active_filter_pills(m: AppModel, names: StoredValue<FilterNames>) -> AnyView {
    let f = m.card_filter.get();
    let mut pills: Vec<AnyView> = Vec::new();
    let pill = |icon: AnyView, text: String, style: String, remove: Box<dyn Fn(&mut CardFilter) + Send + Sync>| {
        let remove = std::sync::Arc::new(remove);
        view! {
            <button class="filter-pill" type="button" style=style title=format!("Remove filter: {text}")
                on:click=move |_| { let remove = remove.clone(); m.card_filter.update(move |f| remove(f)); }>
                {icon}<span>{text.clone()}</span><X size=12 />
            </button>
        }
        .into_any()
    };
    if !f.search_query.trim().is_empty() {
        pills.push(pill(view! { <Search size=12 /> }.into_any(), format!("“{}”", f.search_query.trim()), String::new(), Box::new(|f| f.search_query.clear())));
    }
    match f.due {
        DueMode::Overdue => pills.push(pill(view! { <CalendarDays size=12 /> }.into_any(), "Overdue".into(), String::new(), Box::new(|f| f.due = DueMode::Any))),
        DueMode::Today => pills.push(pill(view! { <CalendarDays size=12 /> }.into_any(), "Due today".into(), String::new(), Box::new(|f| f.due = DueMode::Any))),
        DueMode::Any => {}
    }
    if f.group_field != GroupField::Off {
        let text = format!("Grouped: {} by {}", f.group_field.label(), f.group_period.label().to_lowercase());
        pills.push(pill(view! { <CalendarDays size=12 /> }.into_any(), text, String::new(), Box::new(|f| f.set_group_field(GroupField::Off))));
    }
    names.with_value(|(tags, members, milestones)| {
        let lookup = |options: &Vec<(i64, String, Option<String>)>, id: i64| options.iter().find(|(oid, _, _)| *oid == id).cloned();
        for id in &f.tags {
            let id = *id;
            let (name, color) = lookup(tags, id).map(|(_, n, c)| (n, c)).unwrap_or_else(|| (format!("Tag {id}"), None));
            let style = color.map(|c| format!("--chip-color:{c}")).unwrap_or_default();
            pills.push(pill(view! { <TagIcon size=12 /> }.into_any(), name, style, Box::new(move |f| f.toggle_id(FilterSection::Tag, id))));
        }
        for id in &f.members {
            let id = *id;
            let name = lookup(members, id).map(|(_, n, _)| n).unwrap_or_else(|| format!("Member {id}"));
            pills.push(pill(view! { <UserRound size=12 /> }.into_any(), name, String::new(), Box::new(move |f| f.toggle_id(FilterSection::Member, id))));
        }
        for id in &f.milestones {
            let id = *id;
            let name = lookup(milestones, id).map(|(_, n, _)| n).unwrap_or_else(|| format!("Milestone {id}"));
            pills.push(pill(view! { <Milestone size=12 /> }.into_any(), name, String::new(), Box::new(move |f| f.toggle_id(FilterSection::Milestone, id))));
        }
    });
    for version in &f.versions {
        let value = version.clone();
        pills.push(pill(view! { <Package size=12 /> }.into_any(), version.clone(), String::new(), Box::new(move |f| f.versions.retain(|v| v != &value))));
    }
    if f.hide_hidden {
        pills.push(pill(view! { <EyeOff size=12 /> }.into_any(), "Hidden lists and tasks off".into(), String::new(), Box::new(|f| f.hide_hidden = false)));
    }
    if pills.is_empty() {
        return view! { <div class="filter-summary empty"><span class="hint">"No filters active — every card is shown."</span></div> }.into_any();
    }
    view! { <div class="filter-summary" aria-label="Active filters">{pills}</div> }.into_any()
}

/// Version values are strings rather than database ids, so they get their own
/// chip helper. A card matches if any of its added/done/released versions does.
pub(super) fn version_chips(m: AppModel, options: Vec<String>) -> AnyView {
    if options.is_empty() {
        return view! { <span class="hint">{"No project versions yet.".to_string()}</span> }
            .into_any();
    }
    let chips = options.into_iter().map(|version| {
        let active_value = version.clone();
        view! {
            <button class="chip" class:active=move || m.card_filter.get().versions.contains(&active_value) type="button"
                on:click=move |_| m.card_filter.update(|filter| {
                    if let Some(pos) = filter.versions.iter().position(|value| value == &version) { filter.versions.remove(pos); } else { filter.versions.push(version.clone()); }
                })>{active_value.clone()}</button>
        }
    }).collect::<Vec<_>>();
    view! { <div class="chips">{chips}</div> }.into_any()
}

/// One chip per option; clicking toggles that id in the given filter section.
pub(super) fn id_chips(
    m: AppModel,
    section: FilterSection,
    options: Vec<(i64, String, Option<String>)>,
) -> AnyView {
    if options.is_empty() {
        return view! { <span class="hint">{"Nothing to filter by yet.".to_string()}</span> }
            .into_any();
    }
    let chips = options
        .into_iter()
        .map(|(id, name, color)| {
            let has_color = color.is_some();
            let style = color
                .map(|c| format!("--chip-color:{c}"))
                .unwrap_or_default();
            view! {
                <button
                    class="chip"
                    class:active=move || m.card_filter.get().ids_of(section).contains(&id)
                    style=style
                    type="button"
                    on:click=move |_| m.card_filter.update(|f| f.toggle_id(section, id))
                >{has_color.then(|| view! { <span class="chip-dot" aria-hidden="true"></span> })}{name.to_string()}</button>
            }
        })
        .collect::<Vec<_>>();
    view! { <div class="chips">{chips}</div> }.into_any()
}

/// A grouping preset chip: one click fixes field, period and direction at once.
pub(super) fn group_preset_chip(m: AppModel, preset: GroupPreset) -> AnyView {
    let label = preset.label().to_string();
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().group_preset(preset)
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.set_group_preset(preset))
        >{label.clone()}</button>
    }
    .into_any()
}

/// A chip for one grouping date; "off" keeps the manual list order.
pub(super) fn group_field_chip(m: AppModel, field: GroupField) -> AnyView {
    let label = if field == GroupField::Off { "None".to_string() } else { field.label().to_string() };
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().group_field == field
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.set_group_field(field))
        >{label.clone()}</button>
    }
    .into_any()
}

/// A chip for one group width (day → year).
pub(super) fn group_period_chip(m: AppModel, period: GroupPeriod) -> AnyView {
    let label = period.label().to_string();
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().group_period == period
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.set_group_period(period))
        >{label.clone()}</button>
    }
    .into_any()
}

/// A due-date quick-filter chip.
pub(super) fn due_chip(m: AppModel, mode: DueMode, label: &'static str) -> AnyView {
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().due == mode
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.due = mode)
        >{label.to_string()}</button>
    }
    .into_any()
}

/// A checkbox chip for one searchable field (card 124). An empty selection means
/// "search every field", so a field is highlighted when it is selected *or* when
/// nothing has been selected yet.
pub(super) fn search_field_chip(m: AppModel, field: SearchFields) -> AnyView {
    let raw = field.label();
    let label = raw[..1].to_uppercase() + &raw[1..];
    view! {
        <button
            class="chip"
            class:active=move || m.card_filter.get().search_fields.is_empty() || m.card_filter.get().search_fields.contains(&field)
            type="button"
            on:click=move |_| m.card_filter.update(|f| f.toggle_search_field(field))
        >{label.clone()}</button>
    }
    .into_any()
}
