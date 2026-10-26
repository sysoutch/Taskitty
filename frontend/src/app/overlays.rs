//! Board settings, member profile, mentions and detached-comments overlays.

use super::*;

/// Reusable overlay behavior: click-away dismissal, pinning, close control,
/// and a compact pinned position. New entity settings surfaces use this shell.
/// One row of the board settings "Members" tab: member + assign/unassign toggle,
/// plus the workspace-level remove action (moved here from the card editor's
/// Manage members section — #tk:task:158).
pub(super) fn board_member_row(
    m: AppModel,
    board_id: i64,
    member: Member,
    assigned: RwSignal<Vec<i64>>,
) -> AnyView {
    let mid = member.id;
    let initial = member
        .name
        .chars()
        .next()
        .unwrap_or('?')
        .to_ascii_uppercase()
        .to_string();
    view! { <div class="board-member-row"><span class="member-initial">{initial}</span><strong>{member.name.clone()}</strong>
        { move || if assigned.get().contains(&mid) {
            view! { <button class="btn" type="button" on:click=move |_| { leptos::task::spawn_local(async move { match crate::ipc::remove_member_from_board(board_id, mid).await { Ok(_) => { assigned.update(|v| v.retain(|x| *x != mid)); let _ = refresh_boards(m).await; } Err(e) => set_status(m, format!("could not unassign member: {e}")) }; }); }>{"Unassign"}</button> }.into_any()
        } else {
            view! { <button class="btn" type="button" on:click=move |_| { leptos::task::spawn_local(async move { match crate::ipc::add_member_to_board(board_id, mid).await { Ok(_) => { assigned.update(|v| v.push(mid)); let _ = refresh_boards(m).await; } Err(e) => set_status(m, format!("could not assign member: {e}")) }; }); }>{"Assign"}</button> }.into_any()
        }}
        <button class="icon-btn danger board-member-remove" type="button" title="Remove this member from the workspace (every card and board)" on:click=move |_| { if confirm("Delete this member? They will be removed from every assigned card and board.") { let m2 = m; leptos::task::spawn_local(async move { match crate::ipc::remove_member(mid).await { Ok(1) => { assigned.update(|v| v.retain(|x| *x != mid)); if let Ok(members) = crate::ipc::list_members().await { m2.members.set(members); } let _ = refresh_boards(m2).await; set_status(m2, "member removed"); } Ok(_) => set_status(m2, "member no longer exists"), Err(e) => set_status(m2, format!("could not remove member: {e}")) }; }); } }>{"×"}</button>
    </div>
    }.into_any()
}

pub(super) fn BoardSettingsOverlay(m: AppModel) -> AnyView {
    view! { {move || m.board_settings_id.get().and_then(|id| m.boards.get().into_iter().find(|board| board.id == id)).map(|board| {
        let id = board.id;
        let title = RwSignal::new(board.name);
        let description = RwSignal::new(String::new());
        let assigned: RwSignal<Vec<i64>> = RwSignal::new(Vec::new());
        let active_tab = RwSignal::new("general");
        // Per-board auto tag assignment (card 121). Ships enabled; the full board load below confirms it.
        let auto_assign = RwSignal::new(true);
        // Per-board "color cards by first tag" (card 191). Ships disabled; the full board load below confirms it.
        let tag_color = RwSignal::new(false);

        // The sidebar summary has no description or member links, so load the full board once.
        leptos::task::spawn_local(async move {
            if let Ok(full) = crate::ipc::open_board(id).await {
                description.set(full.description.unwrap_or_default());
                assigned.set(full.members.iter().map(|member| member.id).collect());
                auto_assign.set(full.auto_assign_suggested_tags);
                tag_color.set(full.color_cards_by_first_tag);
            }
        });

        let shell = if m.board_settings_pinned.get() { "entity-overlay pinned" } else { "entity-overlay" };
        view! { <div class=shell on:click=move |_| if !m.board_settings_pinned.get() { m.board_settings_id.set(None) }><section class="entity-overlay-content" on:click=move |ev| ev.stop_propagation()>
            <header>
                <div><span class="eyebrow">{"Board settings"}</span><h3>{move || title.get()}</h3></div>
                <div class="row">
                    <button class="icon-btn" title=move || if m.board_settings_pinned.get() { "Unpin" } else { "Pin" } on:click=move |_| m.board_settings_pinned.update(|value| *value = !*value)>{move || if m.board_settings_pinned.get() { view! { <PinOff size=16 /> }.into_any() } else { view! { <Pin size=16 /> }.into_any() }}</button>
                    <button class="modal-close" title="Close" on:click=move |_| { m.board_settings_id.set(None); m.board_settings_pinned.set(false); }><X size=18 /></button>
                </div>
            </header>
            <nav class="overlay-tabs">
                <button type="button" class:active=move || active_tab.get() == "general" on:click=move |_| active_tab.set("general")>{"General"}</button>
                <button type="button" class:active=move || active_tab.get() == "members" on:click=move |_| active_tab.set("members")>{"Members"}</button>
            </nav>
            { move || if active_tab.get() == "general" {
                view! {
                    <label class="field"><span>{"Board name"}</span><input prop:value=move || title.get() on:input=move |ev| title.set(event_target_value(&ev)) /></label>
                    <label class="field"><span>{"Description"}</span><textarea rows=4 placeholder="What is this board for?" prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev))></textarea></label>
                    <label class="field board-auto-assign" title="Assign text-matching tags automatically when tasks are saved. Also requires the workspace option in Settings → Tasks.">
                        <input type="checkbox" prop:checked=move || auto_assign.get() on:change=move |_| {
                            // The native label/checkbox toggle already flipped the DOM; read the
                            // signal (still holding the previous value) to derive the new one. A
                            // change handler fires exactly once per user toggle, no matter where
                            // in the row they click — a label-level click would double-fire via
                            // the browser's forwarded activation click.
                            let next = !auto_assign.get();
                            auto_assign.set(next);
                            leptos::task::spawn_local(async move {
                                match crate::ipc::save_board_auto_assign_tags(id, next).await {
                                    Ok(()) => set_status(m, "Board setting saved"),
                                    Err(e) => { auto_assign.set(!next); set_status(m, format!("could not save board setting: {e}")); }
                                }
                            });
                        } />
                        <span><strong>{"Auto-assign suggested tags"}</strong><small class="muted">{"Assign text-matching tags when tasks are saved. Also requires the workspace option in Settings → Tasks."}</small></span>
                    </label>
                    <label class="field board-auto-assign" title="Cards without a custom color show an accent strip in their first assigned tag's color.">
                        <input type="checkbox" prop:checked=move || tag_color.get() on:change=move |_| {
                            // Same single-fire pattern as the auto-assign row above.
                            let next = !tag_color.get();
                            tag_color.set(next);
                            leptos::task::spawn_local(async move {
                                match crate::ipc::save_board_color_cards_by_first_tag(id, next).await {
                                    Ok(()) => { set_status(m, "Board setting saved"); let _ = refresh_board(m).await; }
                                    Err(e) => { tag_color.set(!next); set_status(m, format!("could not save board setting: {e}")); }
                                }
                            });
                        } />
                        <span><strong>{"Color cards by first tag"}</strong><small class="muted">{"Cards without a custom card color get an accent strip in their first assigned tag's color."}</small></span>
                    </label>
                    <div class="row overlay-actions">
                        <button class="btn primary" on:click=move |_| {
                            let name = title.get().trim().to_string();
                            if name.is_empty() { return; }
                            let desc = description.get();
                            leptos::task::spawn_local(async move {
                                match crate::ipc::rename_board(id, name).await {
                                    Ok(_) => { let _ = refresh_boards(m).await; refresh_board(m).await; }
                                    Err(e) => set_status(m, format!("could not save board: {e}")),
                                }
                                if let Err(e) = crate::ipc::save_board_description(id, desc).await {
                                    set_status(m, format!("could not save description: {e}"));
                                }
                            });
                        }>{"Save"}</button>
                    </div>
                }.into_any()
            } else {
                view! {
                    <p class="muted small">{"Members assigned to this board are the people who can be picked as authors for tasks and comments created here."}</p>
                    { move || m.members.get().into_iter().map(|member| board_member_row(m, id, member, assigned)).collect::<Vec<_>>() }
                }.into_any()
            }}
        </section></div> }.into_any()
    }).unwrap_or_else(|| view! {}.into_any())} }.into_any()
}

/// The user's own member ("profile") in the active workspace: pick an existing
/// member or create one, edit it, and remember the choice per workspace.
pub(super) fn ProfileOverlay(m: AppModel) -> AnyView {
    let current_id = RwSignal::new(Option::<i64>::None);
    let name = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let new_name = RwSignal::new(String::new());
    // "profile" | "mentions"; the Mentions tab lists @mentions of the active member.
    let active_tab = RwSignal::new("profile".to_string());

    async fn load_profile(
        m: AppModel,
        current_id: RwSignal<Option<i64>>,
        name: RwSignal<String>,
        description: RwSignal<String>,
    ) {
        match crate::ipc::get_my_member().await {
            Ok(Some(member)) => {
                current_id.set(Some(member.id));
                name.set(member.name);
                description.set(member.description.unwrap_or_default());
            }
            Ok(None) => {
                current_id.set(None);
                name.set(String::new());
                description.set(String::new());
            }
            Err(e) => set_status(m, format!("could not load profile: {e}")),
        }
    }

    leptos::task::spawn_local(async move { load_profile(m, current_id, name, description).await });

    view! {
        <div class="entity-overlay" on:click=move |_| close_profile_overlay(m)>
            <section class="entity-overlay-content" on:click=move |ev| ev.stop_propagation()>
                <header>
                    <div><span class="eyebrow">{"Profile"}</span><h3>{ move || if m.profile_member_id.get().is_some() { "Member profile".to_string() } else { "Who are you?".to_string() }}</h3></div>
                    <button class="modal-close" title="Close" on:click=move |_| close_profile_overlay(m)><X size=18 /></button>
                </header>

                // Avatar of the active member (the viewed one, or your own).
                { move || { let active = m.profile_member_id.get().or(current_id.get()); match active.and_then(|id| m.members.get().into_iter().find(|member| member.id == id)) {
                    Some(member) => { let avatar = member.avatar.as_deref().and_then(crate::editor::image_data_url); view! { <div class="profile-avatar">{match avatar { Some(url) => view! { <img src=url alt="" /> }.into_any(), None => view! { <span>{member.name.chars().next().unwrap_or('?').to_ascii_uppercase()}</span> }.into_any() }}</div> }.into_any() }
                    None => view! { <div class="profile-avatar"><span>{"?"}</span></div> }.into_any(),
                } }}

                // Tabs (only while a member is active — the viewed one or your own).
                { move || if m.profile_member_id.get().is_some() || current_id.get().is_some() {
                    view! {
                        <div class="tabs" role="tablist">
                            <button type="button" class:active=move || active_tab.get() == "profile" on:click=move |_| active_tab.set(String::from("profile"))><UserRound size=14 />{"Profile"}</button>
                            <button type="button" class:active=move || active_tab.get() == "mentions" on:click=move |_| active_tab.set(String::from("mentions"))><AtSign size=14 />{"Mentions"}</button>
                        </div>
                    }.into_any()
                } else { view! {}.into_any() }}

                // Viewed member (a mention click): read-only info instead of the editor.
                { move || if m.profile_member_id.get().is_some() && active_tab.get() == "profile" {
                    let id = m.profile_member_id.get().unwrap();
                    view! {
                        <label class="field"><span>{"Name"}</span><input readonly prop:value=move || m.members.get().into_iter().find(|member| member.id == id).map(|member| member.name.clone()).unwrap_or_default() /></label>
                        <label class="field"><span>{"Role or description"}</span><input readonly prop:value=move || m.members.get().into_iter().find(|member| member.id == id).map(|member| member.description.clone().unwrap_or_default()) /></label>
                    }.into_any()
                } else { view! {}.into_any() }}

                { move || if current_id.get().is_some() && m.profile_member_id.get().is_none() {
                    let id = current_id.get().unwrap();
                    view! {
                        <label class="field"><span>{"Name"}</span><input prop:value=move || name.get() on:input=move |ev| name.set(event_target_value(&ev)) /></label>
                        <label class="field"><span>{"Role or description"}</span><input prop:value=move || description.get() on:input=move |ev| description.set(event_target_value(&ev)) /></label>
                        <div class="row overlay-actions">
                            <button class="btn" type="button" title="Forget this profile" on:click=move |_| { leptos::task::spawn_local(async move { match crate::ipc::set_my_member(None).await { Ok(_) => { load_profile(m, current_id, name, description).await; refresh_my_member(m).await; } Err(e) => set_status(m, format!("could not clear profile: {e}")) }; }); }>{"Clear"}</button>
                            <button class="btn primary" type="button" on:click=move |_| { let trimmed = name.get().trim().to_string(); if trimmed.is_empty() { return; } let role = description.get().trim().to_string(); leptos::task::spawn_local(async move { match crate::ipc::save_member(id, trimmed, if role.is_empty() { None } else { Some(role) }).await { Ok(1) => { if let Ok(v) = crate::ipc::list_members().await { m.members.set(v); } load_profile(m, current_id, name, description).await; refresh_my_member(m).await; } Ok(_) => set_status(m, "member no longer exists"), Err(e) => set_status(m, format!("could not save member: {e}")) }; }); }>{"Save"}</button>
                        </div>
                    }.into_any()
                } else { view! {}.into_any() }}

                { move || if current_id.get().is_none() && m.profile_member_id.get().is_none() {
                    let options = m.members.get().iter().map(|member| (member.id, member.name.clone())).collect::<Vec<_>>();
                    view! {
                        <label class="field"><span>{"Choose an existing member"}</span>
                            <select on:change=move |ev| { let raw = event_target_value(&ev); if let Ok(id) = raw.parse::<i64>() { if id <= 0 { return; } leptos::task::spawn_local(async move { match crate::ipc::set_my_member(Some(id)).await { Ok(_) => { load_profile(m, current_id, name, description).await; refresh_my_member(m).await; } Err(e) => set_status(m, format!("could not set profile: {e}")) }; }); } }>
                                <option value="0">{"Select a member…"}</option>
                                { options.into_iter().map(|(id, n)| view! { <option value=id.to_string()>{n}</option> }).collect::<Vec<_>>() }
                            </select>
                        </label>
                        <div class="row member-editor-create">
                            <input class="text" placeholder="New member…" prop:value=move || new_name.get() on:input=move |ev| new_name.set(event_target_value(&ev)) />
                            <button class="btn" type="button" on:click=move |_| { let trimmed = new_name.get().trim().to_string(); if trimmed.is_empty() { return; } new_name.set(String::new()); leptos::task::spawn_local(async move { match crate::ipc::create_member(trimmed).await { Ok(new_id) => { if let Ok(v) = crate::ipc::list_members().await { m.members.set(v); } match crate::ipc::set_my_member(Some(new_id)).await { Ok(_) => { load_profile(m, current_id, name, description).await; refresh_my_member(m).await; } Err(e) => set_status(m, format!("could not set profile: {e}")) }; } Err(e) => set_status(m, format!("could not create member: {e}")) }; }); }>{"Create and use"}</button>
                        </div>
                    }.into_any()
                } else { view! {}.into_any() }}

                // Mentions tab (active member = the viewed one, or your own).
                { move || { let active = m.profile_member_id.get().or(current_id.get()); if active_tab.get() == "mentions" && active.is_some() {
                    MentionsList(m.clone(), active.unwrap())
                } else if active_tab.get() == "mentions" {
                    view! { <p class="muted small">{"Set your profile to see mentions of you."}</p> }.into_any()
                } else { view! {}.into_any() } }}

                <p class="muted small">{ move || if m.profile_member_id.get().is_some() { "Mentions are derived from card titles, descriptions, checklists and comments that mention this member.".to_string() } else { "Your profile is stored per workspace. Tasks and comments you create are attributed to this member.".to_string() } }</p>
            </section>
        </div>
    }.into_any()
}

/// The profile overlay's "Mentions" tab: every @mention of `member_id` (card
/// titles/descriptions, checklist names/items and comments), newest first. Clicking
/// a row closes the overlay and jumps to the card that contains the mention.
pub(super) fn MentionsList(m: AppModel, member_id: i64) -> AnyView {
    let entries = RwSignal::new(Vec::<taskitty_model::MentionEntry>::new());
    let loading = RwSignal::new(true);
    leptos::task::spawn_local(async move {
        match crate::ipc::get_member_mentions(member_id).await {
            Ok(v) => entries.set(v),
            Err(e) => set_status(m, format!("could not load mentions: {e}")),
        }
        loading.set(false);
    });

    view! {
        <div class="mentions-list">
            { move || if loading.get() { "Loading…".to_string() } else if entries.get().is_empty() { "No mentions yet.".to_string() } else { String::new() } }
            { move || entries.get().into_iter().map(|entry| {
                let kind = match entry.kind.as_str() {
                    "title" => "Title",
                    "description" => "Description",
                    "checklist" => "Checklist",
                    _ => "Comment",
                };
                // Checklist rows carry the item text as their snippet; other rows show the card title.
                let primary = if entry.task_name.is_empty() { entry.text.clone() } else { entry.task_name.clone() };
                let show_snippet = entry.kind != "checklist" && !entry.text.is_empty() && entry.text != primary;
                let context: Vec<String> = vec![entry.board_name, entry.list_name].into_iter().flatten().filter(|s| !s.is_empty()).collect();
                let when = entry.timestamp.as_deref().map(crate::editor::relative_time).unwrap_or_default();
                let task_id = entry.task_id;
                view! {
                    <div class="mention-row" on:click=move |_| { leptos::task::spawn_local(async move { close_profile_overlay(m); navigate_tk_ref(m, TkRef::Task(task_id)).await }); }>
                        <span class="mention-kind">{kind}</span>
                        <div class="mention-main">
                            <strong>{primary}</strong>
                            {if show_snippet { view! { <p class="muted small">{entry.text.clone()}</p> }.into_any() } else { view! {}.into_any() }}
                            <span class="muted small">{context.join(" • ")}{if when.is_empty() { String::new() } else { format!(" • {}", when) }}</span>
                        </div>
                    </div>
                }.into_any()
            }).collect::<Vec<_>>() }
        </div>
    }.into_any()
}

/// A Tauri-created comment window uses this query to load the same workspace
/// and render only the focused comments surface.
pub(super) fn detached_comments_context() -> Option<(i64, i64)> {
    // Tauri app assets do not consistently preserve query strings for child
    // WebViews. The native builder injects this payload before the WASM bundle
    // starts (the same durable popout contract used by the desktop shell).
    let window = web_sys::window()?;
    let popout = js_sys::Reflect::get(
        window.as_ref(),
        &JsValue::from_str("__TASKITTY_COMMENTS_POPOUT"),
    )
    .ok()?;
    if !popout.is_null() && !popout.is_undefined() {
        let task_id = js_sys::Reflect::get(&popout, &JsValue::from_str("taskId"))
            .ok()?
            .as_f64()? as i64;
        let board_id = js_sys::Reflect::get(&popout, &JsValue::from_str("boardId"))
            .ok()?
            .as_f64()? as i64;
        return Some((task_id, board_id));
    }

    // Compatibility with older already-open child windows and external links.
    let query = window.location().search().ok()?;
    let mut task_id = None;
    let mut board_id = None;
    for pair in query.trim_start_matches('?').split('&') {
        let (key, value) = pair.split_once('=')?;
        match key {
            "commentsTask" => task_id = value.parse().ok(),
            "boardId" => board_id = value.parse().ok(),
            _ => {}
        }
    }
    Some((task_id?, board_id?))
}
