//! Agent context overlay: a first-start interview that seeds USER.md and
//! SOUL.md (all projects) plus the workspace's project system prompt, and an
//! editor where the user can ask the configured LLM to remember more.
//!
//! Nothing is saved until the user presses Save; "Remember" only proposes a
//! merged document in the editor.

use leptos::prelude::*;
use lucide_leptos::{ArrowLeft, ArrowRight, Bot, FolderCode, Save, Sparkles, UserRound, WandSparkles, X};

/// Which file an interview answer feeds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Doc {
    User,
    Soul,
    Project,
}

impl Doc {
    fn key(self) -> &'static str {
        match self {
            Doc::User => "user",
            Doc::Soul => "soul",
            Doc::Project => "project",
        }
    }
}

struct Question {
    doc: Doc,
    heading: &'static str,
    question: &'static str,
    hint: &'static str,
}

const QUESTIONS: &[Question] = &[
    Question { doc: Doc::User, heading: "Who", question: "What should agents call you, and what do you do?", hint: "Name, role, where you work, what you are known for." },
    Question { doc: Doc::User, heading: "Projects", question: "What are you building right now?", hint: "Main projects, brands, products, goals." },
    Question { doc: Doc::User, heading: "Tools and stack", question: "Which languages, tools and stacks do you use most?", hint: "e.g. Rust, TypeScript, Blender, local LLMs, VS Code." },
    Question { doc: Doc::User, heading: "How to answer", question: "How do you want answers?", hint: "Length, language, format, level of detail, next-step lists." },
    Question { doc: Doc::User, heading: "Always and never", question: "Anything agents must always or never do?", hint: "e.g. never push without asking, always write tests, no new dependencies." },
    Question { doc: Doc::Soul, heading: "Personality and tone", question: "What personality and tone should your agent have?", hint: "e.g. direct and friendly, a bit of humor, no flattery." },
    Question { doc: Doc::Soul, heading: "Working principles", question: "Which working principles matter most?", hint: "e.g. clean code, small commits, verify before claiming done, local-first." },
    Question { doc: Doc::Project, heading: "Project", question: "What is this workspace's project, and which rules apply only here?", hint: "Goal, stack, build/test commands, conventions, things to avoid." },
];

/// Builds a Markdown document from the answers of one kind, skipping blanks.
fn compose(title: &str, doc: Doc, answers: &[String]) -> String {
    let body: Vec<String> = QUESTIONS
        .iter()
        .zip(answers)
        .filter(|(q, a)| q.doc == doc && !a.trim().is_empty())
        .map(|(q, a)| if doc == Doc::Project { a.trim().to_string() } else { format!("## {}\n\n{}", q.heading, a.trim()) })
        .collect();
    match (body.is_empty(), doc) {
        (true, _) => String::new(),
        (false, Doc::Project) => body.join("\n\n"),
        (false, _) => format!("# {title}\n\n{}\n", body.join("\n\n")),
    }
}

/// Keeps what already exists and appends the new interview text below it.
fn merge_existing(existing: &str, fresh: &str) -> String {
    match (existing.trim().is_empty(), fresh.trim().is_empty()) {
        (true, _) => fresh.to_string(),
        (_, true) => existing.to_string(),
        _ => format!("{}\n\n{}", existing.trim_end(), fresh.trim()),
    }
}

/// `open` mounts the overlay; `interview` starts with the questions instead
/// of the editor (first start, or "Run interview" in the editor).
pub fn AgentContextOverlay(open: RwSignal<bool>, interview: RwSignal<bool>, workspace_name: Signal<String>) -> AnyView {
    let user_md = RwSignal::new(String::new());
    let soul_md = RwSignal::new(String::new());
    let project_prompt = RwSignal::new(String::new());
    let user_path = RwSignal::new(String::new());
    let onboarding_done = RwSignal::new(true);
    let answers = RwSignal::new(vec![String::new(); QUESTIONS.len()]);
    let step = RwSignal::new(0usize);
    let tab = RwSignal::new(Doc::User);
    let note = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let message = RwSignal::new(String::new());
    let error = RwSignal::new(String::new());

    leptos::task::spawn_local(async move {
        match crate::ipc::agent_context().await {
            Ok(ctx) => {
                let _ = user_md.try_set(ctx.user_md);
                let _ = soul_md.try_set(ctx.soul_md);
                let _ = project_prompt.try_set(ctx.project_prompt);
                let _ = user_path.try_set(ctx.user_path);
                let _ = onboarding_done.try_set(ctx.onboarding_done);
            }
            Err(e) => { let _ = error.try_set(e); }
        }
    });

    let close = move || {
        // Closing the first-start interview counts as "skip for now", so it
        // does not come back on every start; it stays reachable from the rail.
        if !onboarding_done.get_untracked() {
            leptos::task::spawn_local(async move { let _ = crate::ipc::skip_agent_onboarding().await; });
            onboarding_done.set(true);
        }
        interview.set(false);
        open.set(false);
    };

    let finish_interview = move || {
        let list = answers.get_untracked();
        user_md.update(|text| *text = merge_existing(text, &compose("USER", Doc::User, &list)));
        soul_md.update(|text| *text = merge_existing(text, &compose("SOUL", Doc::Soul, &list)));
        project_prompt.update(|text| *text = merge_existing(text, &compose("", Doc::Project, &list)));
        answers.set(vec![String::new(); QUESTIONS.len()]);
        step.set(0);
        interview.set(false);
        message.set("Review the drafts below, ask the LLM to remember more, then Save.".into());
    };

    let save = move || {
        busy.set(true);
        error.set(String::new());
        message.set(String::new());
        leptos::task::spawn_local(async move {
            match crate::ipc::save_agent_context(user_md.get_untracked(), soul_md.get_untracked(), project_prompt.get_untracked(), true).await {
                Ok(ctx) => {
                    onboarding_done.set(true);
                    user_md.set(ctx.user_md);
                    soul_md.set(ctx.soul_md);
                    project_prompt.set(ctx.project_prompt);
                    message.set("Saved. Agents read this before they start, and can update it through the Taskitty API.".into());
                }
                Err(e) => error.set(e),
            }
            busy.set(false);
        });
    };

    let doc_signal = move |doc: Doc| match doc {
        Doc::User => user_md,
        Doc::Soul => soul_md,
        Doc::Project => project_prompt,
    };

    let remember = move || {
        let text = note.get_untracked();
        if text.trim().is_empty() { return; }
        let target = tab.get_untracked();
        let current = doc_signal(target).get_untracked();
        busy.set(true);
        error.set(String::new());
        message.set(String::new());
        leptos::task::spawn_local(async move {
            match crate::ipc::remember_agent_note(target.key(), text, current).await {
                Ok(merged) => {
                    doc_signal(target).set(merged.text);
                    note.set(String::new());
                    message.set(if merged.used_llm {
                        "The LLM merged your note. Review it, then Save.".into()
                    } else {
                        "No LLM is configured (Settings > Voice & AI), so the note was added under Notes. Save to keep it.".into()
                    });
                }
                Err(e) => error.set(e),
            }
            busy.set(false);
        });
    };

    let interview_view = move || {
        let index = step.get();
        let question = &QUESTIONS[index];
        let (icon, kind) = match question.doc {
            Doc::User => (view! { <UserRound size=16 /> }.into_any(), "USER.md · all projects"),
            Doc::Soul => (view! { <Sparkles size=16 /> }.into_any(), "SOUL.md · all projects"),
            Doc::Project => (view! { <FolderCode size=16 /> }.into_any(), "Project prompt · this workspace"),
        };
        let last = index + 1 == QUESTIONS.len();
        view! {
            <div class="agent-ctx-interview">
                <div class="agent-ctx-progress" aria-hidden="true">
                    {(0..QUESTIONS.len()).map(|i| view! { <span class:done=move || i < step.get() class:current=move || i == step.get()></span> }).collect::<Vec<_>>()}
                </div>
                <span class="agent-ctx-kind">{icon}{kind}{if question.doc == Doc::Project { format!(" ({})", workspace_name.get()) } else { String::new() }}</span>
                <h4>{question.question}</h4>
                <textarea class="agent-ctx-answer" rows="6" placeholder=question.hint
                    prop:value=move || answers.get().get(step.get()).cloned().unwrap_or_default()
                    on:input=move |ev| { let value = event_target_value(&ev); answers.update(|list| list[step.get_untracked()] = value); }
                ></textarea>
                <div class="agent-ctx-actions">
                    <button class="btn quiet" type="button" disabled=move || step.get() == 0 on:click=move |_| step.update(|s| *s = s.saturating_sub(1))><ArrowLeft size=15 />"Back"</button>
                    <span class="muted small">{format!("{} of {}", index + 1, QUESTIONS.len())}</span>
                    <button class="btn primary" type="button" on:click=move |_| if last { finish_interview() } else { step.update(|s| *s += 1) }>
                        {if last { "Review drafts" } else { "Next" }}<ArrowRight size=15 />
                    </button>
                </div>
            </div>
        }
    };

    let tab_button = move |doc: Doc, label: &'static str, icon: AnyView| view! {
        <button type="button" role="tab" class:active=move || tab.get() == doc aria-selected=move || if tab.get() == doc { "true" } else { "false" } on:click=move |_| tab.set(doc)>{icon}{label}</button>
    };

    let editor_view = move || view! {
        <div class="agent-ctx-editor">
            <div class="tabs" role="tablist">
                {tab_button(Doc::User, "USER.md", view! { <UserRound size=14 /> }.into_any())}
                {tab_button(Doc::Soul, "SOUL.md", view! { <Sparkles size=14 /> }.into_any())}
                {tab_button(Doc::Project, "Project prompt", view! { <FolderCode size=14 /> }.into_any())}
            </div>
            <p class="muted small">{move || match tab.get() {
                Doc::User => "Who you are and how you work. Shared by all projects.".to_string(),
                Doc::Soul => "How your agent behaves and sounds. Shared by all projects.".to_string(),
                Doc::Project => format!("Extra system prompt only for the workspace \"{}\". Stored in the workspace, so it travels with it.", workspace_name.get()),
            }}</p>
            <p class="muted small">"Agents read all three before they start work. With taskitty_update_agent_context they can also replace a whole document or add a note under \"## Notes\". Reopen this screen to see their changes."</p>
            <textarea class="agent-ctx-doc" rows="14" spellcheck="false"
                prop:value=move || doc_signal(tab.get()).get()
                on:input=move |ev| doc_signal(tab.get_untracked()).set(event_target_value(&ev))
            ></textarea>
            <div class="agent-ctx-remember">
                <input class="text" type="text" placeholder="Tell the LLM what to remember, e.g. \"I prefer tabs over spaces\""
                    prop:value=move || note.get()
                    on:input=move |ev| note.set(event_target_value(&ev))
                    on:keydown=move |ev| if ev.key() == "Enter" { remember() }
                />
                <button class="btn" type="button" disabled=move || busy.get() || note.get().trim().is_empty() on:click=move |_| remember()><WandSparkles size=15 />"Remember"</button>
            </div>
            <div class="agent-ctx-actions">
                <button class="btn quiet" type="button" on:click=move |_| { step.set(0); interview.set(true); }><Bot size=15 />"Run interview"</button>
                <span class="muted small agent-ctx-path" title=move || user_path.get()>{move || user_path.get().rsplit_once(['\\', '/']).map(|(dir, _)| dir.to_string()).unwrap_or_default()}</span>
                <button class="btn primary" type="button" disabled=move || busy.get() on:click=move |_| save()><Save size=15 />{move || if busy.get() { "Working..." } else { "Save" }}</button>
            </div>
        </div>
    };

    view! {
        <div class="entity-overlay agent-ctx-overlay" on:click=move |_| close()>
            <section class="entity-overlay-content agent-ctx-content" on:click=move |ev| ev.stop_propagation()>
                <header>
                    <div>
                        <span class="eyebrow"><Bot size=13 />"Agent context"</span>
                        <h3>{move || if interview.get() { "Tell your agents about you" } else { "What every agent reads and keeps up to date" }}</h3>
                    </div>
                    <button class="modal-close" title="Close" on:click=move |_| close()><X size=18 /></button>
                </header>
                {move || interview.get().then(|| view! {
                    <p class="muted small">"A few questions. Skip any you like; you can edit everything later. Answers go into USER.md and SOUL.md for all projects, and a prompt for this project."</p>
                })}
                {move || (!message.get().is_empty()).then(|| view! { <p class="settings-success">{message.get()}</p> })}
                {move || (!error.get().is_empty()).then(|| view! { <p class="settings-error">{error.get()}</p> })}
                {move || if interview.get() { interview_view().into_any() } else { editor_view().into_any() }}
                {move || interview.get().then(|| view! {
                    <button class="btn quiet agent-ctx-skip" type="button" on:click=move |_| close()>"Skip for now"</button>
                })}
            </section>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_skips_blank_answers() {
        let mut answers = vec![String::new(); QUESTIONS.len()];
        answers[0] = "Rainer, solo dev".into();
        answers[5] = "Direct".into();
        answers[7] = "Rust app".into();
        assert_eq!(compose("USER", Doc::User, &answers), "# USER\n\n## Who\n\nRainer, solo dev\n");
        assert_eq!(compose("SOUL", Doc::Soul, &answers), "# SOUL\n\n## Personality and tone\n\nDirect\n");
        assert_eq!(compose("", Doc::Project, &answers), "Rust app");
        assert_eq!(compose("SOUL", Doc::Soul, &vec![String::new(); QUESTIONS.len()]), "");
    }

    #[test]
    fn merge_keeps_existing_text() {
        assert_eq!(merge_existing("", "new"), "new");
        assert_eq!(merge_existing("old", ""), "old");
        assert_eq!(merge_existing("old\n", "new"), "old\n\nnew");
    }
}
