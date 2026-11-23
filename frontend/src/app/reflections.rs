//! Finishing reflections: the Done-note overlay and its sections.

use super::*;

/// Unity "Reflections" section order and prompts, shown when a task is marked done.
pub(super) const REFLECTION_SECTIONS: [(&str, &str); 6] = [
    ("Cause", "What was the reason that led to this task?"),
    ("Solution", "What did you do to solve it?"),
    ("Troubles", "What things did you struggle with the most?"),
    (
        "Findings",
        "What were the pitfalls and lessons you learned?",
    ),
    ("Todos", "What could still be improved?"),
    ("Other", "Anything else?"),
];

/// Composes the completion note from filled reflection sections. Sections marked
/// as already covered in the task are skipped; no usable input yields `None`.
pub(super) fn compose_reflection_note(
    entries: impl IntoIterator<Item = (&'static str, String, bool)>,
) -> Option<String> {
    let parts: Vec<String> = entries
        .into_iter()
        .filter(|(_, text, covered)| !covered && !text.trim().is_empty())
        .map(|(title, text, _)| format!("{title}: {}", text.trim()))
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

/// Persists everything the Reflections panel collected: the completion note as a
/// task comment (Progress Report convention), one new task per Todos line in the
/// list the card was in before completion routing moved it (card 129), an optional
/// follow-up card in the same list, and an optional blog draft saved to Notes.
pub(super) async fn save_reflections(
    m: AppModel,
    task_id: i64,
    note: Option<String>,
    todos_text: Option<String>,
    source_list_id: i64,
    follow_up_description: Option<String>,
    create_blog_post: bool,
    create_follow_up_task: bool,
) {
    let Some(source) = crate::ipc::task_detail(task_id).await.ok() else {
        return;
    };
    if let Some(note_text) = &note {
        match crate::ipc::add_comment(task_id, note_text.clone()).await {
            Ok(_) => refresh_task_details(m.clone(), task_id).await,
            Err(e) => set_status(m.clone(), format!("could not save completion note: {e}")),
        }
    }
    // Finishing-comment Todos become real tasks in the source list captured at
    // toggle time — before workflow routing moved the card (card 129).
    if let Some(todos) = &todos_text {
        let titles = taskitty_model::parse_todo_lines(todos);
        if !titles.is_empty() {
            let mut created = 0usize;
            for title in &titles {
                match crate::ipc::add_task(source_list_id, title.clone()).await {
                    Ok(new_id) => {
                        created += 1;
                        // Remember where it came from (Connections view, task #341).
                        let _ = crate::ipc::add_task_link(new_id, task_id, taskitty_model::TaskLinkKind::FollowUp).await;
                    }
                    Err(e) => set_status(m.clone(), format!("could not create todo task: {e}")),
                }
            }
            if created > 0 {
                let _ = refresh_boards(m.clone()).await; // sidebar card counts change
                refresh_board(m.clone()).await; // the new cards may sit in the open board
                set_status(
                    m,
                    format!(
                        "Created {} todo task{} in the source list",
                        created,
                        if created == 1 { "" } else { "s" }
                    ),
                );
            }
        }
    }
    if create_follow_up_task {
        let name = format!("Follow-up: {}", source.name);
        match crate::ipc::add_task(source.list_id, name).await {
            Ok(new_id) => {
                let _ = crate::ipc::add_task_link(new_id, source.id, taskitty_model::TaskLinkKind::FollowUp).await;
                if let Some(description) = &follow_up_description {
                    if let Ok(mut follow_up) = crate::ipc::task_detail(new_id).await {
                        follow_up.description = Some(description.clone());
                        let _ = crate::ipc::save_task(&follow_up).await;
                    }
                }
                let _ = refresh_boards(m.clone()).await; // sidebar card counts change
                refresh_board(m.clone()).await; // the new card may sit in the open board
                set_status(m, "Follow-up task created");
            }
            Err(e) => set_status(m, format!("could not create follow-up task: {e}")),
        }
    }
    if create_blog_post {
        if let Some(note_text) = &note {
            match crate::ipc::create_note(
                format!("{} — blog draft", source.name),
                Some(note_text.clone()),
            )
            .await
            {
                Ok(_) => set_status(m, "Blog post draft saved to Notes"),
                Err(e) => set_status(m, format!("could not save blog draft: {e}")),
            }
        }
    }
}

pub(super) fn DoneNoteOverlay(m: AppModel) -> AnyView {
    view! { {move || m.done_note_task.get().map(|target| { view! {
        <div class="modal-backdrop" on:click=move |_| m.done_note_task.set(None)>
            {reflection_panel(m.clone(), target.task_id, target.source_list_id)}
        </div>
    }.into_any() }).unwrap_or_else(|| view! {}.into_any())} }
    .into_any()
}

/// Per-section tint for the Reflections accordion icons (Cause/Todos violet,
/// Solution/Findings blue, Troubles amber, Other gray).
pub(super) fn reflection_tint(i: usize) -> &'static str {
    match i {
        0 | 4 => "tint-violet",
        2 => "tint-amber",
        1 | 3 => "tint-blue",
        _ => "tint-gray",
    }
}

/// Per-section icon for the Reflections accordion rows.
pub(super) fn reflection_icon(i: usize) -> AnyView {
    match i {
        0 => view! { <CircleQuestionMark size=18 /> }.into_any(),
        1 => view! { <Lightbulb size=18 /> }.into_any(),
        2 => view! { <CircleAlert size=18 /> }.into_any(),
        3 => view! { <ChartColumn size=18 /> }.into_any(),
        4 => view! { <ListTodo size=18 /> }.into_any(),
        _ => view! { <Ellipsis size=18 /> }.into_any(),
    }
}

/// The Reflections panel body (Unity `UR_TkReflectionsEditorWindow` port): an
/// accordion of six prompt sections, each with a "covered in the task" toggle,
/// plus blog-post / follow-up-task options and Save + Close. `source_list_id` is
/// the list the card was in before completion routing — Todos land there (card 129).
pub(super) fn reflection_panel(m: AppModel, task_id: i64, source_list_id: i64) -> AnyView {
    let texts: Vec<RwSignal<String>> = (0..REFLECTION_SECTIONS.len())
        .map(|_| RwSignal::new(String::new()))
        .collect();
    let covered: Vec<RwSignal<bool>> = (0..REFLECTION_SECTIONS.len())
        .map(|_| RwSignal::new(false))
        .collect();
    // Accordion like Unity's foldouts: opening a section closes the others; Cause starts open.
    let open_section = RwSignal::new(Some(0usize));
    let create_blog_post = RwSignal::new(true);
    let create_follow_up_task = RwSignal::new(false);
    let task_name = RwSignal::new(String::new());
    leptos::task::spawn_local(async move {
        if let Ok(task) = crate::ipc::task_detail(task_id).await {
            task_name.set(task.name);
        }
    });
    // Handle-vector clones for the reactive row builder below (RwSignal handles are cheap Arcs);
    // the originals stay available to the Save handler.
    let texts_ui = texts.clone();
    let covered_ui = covered.clone();
    view! {
        <section class="done-note-overlay reflections" on:click=move |ev| ev.stop_propagation()>
            <div class="refl-head">
                <span class="refl-done-badge"><Check size=15 /></span>
                <span class="refl-completed-pill">{"Completed"}</span>
                <button class="refl-close" type="button" title="Close without saving" aria-label="Close without saving" on:click=move |_| m.done_note_task.set(None)><X size=16 /></button>
            </div>
            <h3>{move || format!("Finished: {}", task_name.get())}</h3>
            <p class="muted">{"Reflect on the finished task to improve Progress Reports. Filled sections are saved as the completion note."}</p>
            <div class="refl-scroll">
            { move || (0..REFLECTION_SECTIONS.len()).map(|i| {
                let (title, prompt) = REFLECTION_SECTIONS[i];
                let text = texts_ui[i].clone();
                let covered_flag = covered_ui[i].clone();
                view! {
                    <div class="refl-section" class:open=move || open_section.get() == Some(i)>
                        <button class="refl-summary" type="button" on:click=move |_| {
                            let current = open_section.get();
                            open_section.set(if current == Some(i) { None } else { Some(i) });
                        }>
                            <span class=format!("refl-icon {}", reflection_tint(i))>{reflection_icon(i)}</span>
                            <span class="refl-heading">
                                <span class="refl-title">{title.to_string()}{if i == 0 { view! { <em class="req">{"*"}</em> }.into_any() } else { view! {}.into_any() }}</span>
                                <span class="muted small">{prompt.to_string()}</span>
                            </span>
                            { move || if open_section.get() == Some(i) {
                                view! {
                                    <label class="refl-covered"><input type="checkbox" prop:checked=move || covered_flag.get() on:change=move |ev| { if let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) { covered_flag.set(input.checked()); } } />{"I've already covered this in the task"}</label>
                                }.into_any()
                            } else {
                                view! { <span class="refl-chevron"><ChevronRight size=16 /></span> }.into_any()
                            }}
                        </button>
                        { move || if open_section.get() == Some(i) {
                            view! {
                                <div class="refl-body">
                                    <textarea placeholder=prompt.to_string() maxlength=500 prop:value=move || text.get() on:input=move |ev| text.set(event_target_value(&ev))></textarea>
                                    <span class="refl-count">{move || format!("{}/500", text.get().chars().count())}</span>
                                </div>
                            }.into_any()
                        } else { view! {}.into_any() }}
                    </div>
                }
            }).collect_view() }
            <hr class="refl-divider" />
            <div class="row refl-toggles">
                <label class="refl-toggle"><input type="checkbox" prop:checked=move || create_blog_post.get() on:change=move |ev| { if let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) { create_blog_post.set(input.checked()); } } /><span class="refl-toggle-icon"><FileText size=18 /></span><span class="refl-toggle-text"><strong>{"Create a Blog Post"}</strong><small class="muted">{"(draft in Notes)"}</small></span></label>
                <label class="refl-toggle"><input type="checkbox" prop:checked=move || create_follow_up_task.get() on:change=move |ev| { if let Some(input) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) { create_follow_up_task.set(input.checked()); } } /><span class="refl-toggle-icon"><ClipboardCheck size=18 /></span><span class="refl-toggle-text"><strong>{"Create a Follow-up Task"}</strong></span></label>
            </div>
            </div>
            <div class="row refl-footer">
                <button class="btn quiet" type="button" on:click=move |_| m.done_note_task.set(None)>{"Skip"}</button>
                <button class="btn primary" type="button" on:click=move |_| {
                    let entries = (0..REFLECTION_SECTIONS.len()).map(|i| (REFLECTION_SECTIONS[i].0, texts[i].get(), covered[i].get())).collect::<Vec<_>>();
                    let note = compose_reflection_note(entries.iter().map(|(t, s, c)| (*t, s.clone(), *c)));
                    // Follow-up cards carry the Todos section (or Other as fallback) as their description.
                    let follow_up_description = if !covered[4].get() && !texts[4].get().trim().is_empty() { Some(texts[4].get()) }
                        else if !covered[5].get() && !texts[5].get().trim().is_empty() { Some(texts[5].get()) }
                        else { None };
                    // The Todos section itself becomes real tasks in the source list (card 129).
                    let todos_text = if !covered[4].get() && !texts[4].get().trim().is_empty() { Some(texts[4].get()) } else { None };
                    let blog = create_blog_post.get();
                    let follow_up = create_follow_up_task.get();
                    m.done_note_task.set(None);
                    let m2 = m;
                    leptos::task::spawn_local(async move { save_reflections(m2, task_id, note, todos_text, source_list_id, follow_up_description, blog, follow_up).await });
                }><Save size=15 />{"Save + Close"}</button>
            </div>
        </section>
    }
    .into_any()
}
