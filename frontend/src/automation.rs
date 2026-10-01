//! Per-task Cline prompt composer shared by board quick actions and the editor.

use leptos::prelude::*;
use lucide_leptos::{RotateCcw, Send, X};
use taskitty_model::Task;

use crate::app::{event_target_value, set_status, AppModel};

#[derive(Clone)]
pub struct LlmRunRequest {
    pub task: Task,
    pub prompt: String,
}

pub fn default_task_prompt(task: &Task) -> String {
    format!(
        "Work only on Taskitty task #{id}: {name}\n\n{description}\n\nUse the Taskitty skill and the explicit project workspace from taskitty.json. Inspect this task, implement it, leave factual progress comments, and commit changes without pushing. If a human decision is required, move the task to Under Review with a comment and tag. Do not pick another task in this run.",
        id = task.id,
        name = task.name,
        description = task.description.as_deref().unwrap_or_default(),
    )
}

pub fn open_llm_prompt(m: AppModel, task: Task) {
    let prompt = default_task_prompt(&task);
    m.llm_request.set(Some(LlmRunRequest { task, prompt }));
}

#[allow(non_snake_case)]
pub fn LlmPromptOverlay(m: AppModel) -> impl IntoView {
    let busy = RwSignal::new(false);
    let message = RwSignal::new(String::new());

    view! {
        {move || m.llm_request.get().map(|request| {
            let task_id = request.task.id;
            let task_name = request.task.name.clone();
            view! {
                <div class="overlay llm-overlay" on:click=move |_| { if !busy.get_untracked() { m.llm_request.set(None); message.set(String::new()); } }>
                    <section class="llm-dialog" role="dialog" aria-modal="true" aria-labelledby="llm-dialog-title" on:click=move |ev| ev.stop_propagation()>
                        <header class="llm-dialog-head">
                            <span class="llm-dialog-icon" aria-hidden="true"><Send size=22 /></span>
                            <div>
                                <h3 id="llm-dialog-title">"Tell the LLM to work on this"</h3>
                                <p>{format!("Task #{task_id} · {task_name}")}</p>
                            </div>
                            <button class="icon-btn" type="button" title="Close" disabled=move || busy.get() on:click=move |_| { m.llm_request.set(None); message.set(String::new()); }><X size=17 /></button>
                        </header>
                        <div class="llm-dialog-body">
                            <p class="llm-dialog-copy">"Customize the instructions sent to Cline. The selected task and workspace remain fixed for this run."</p>
                            <label class="llm-prompt-label" for="llm-task-prompt">
                                <span>"Prompt"</span>
                                <span>{move || format!("{}/20,000", m.llm_request.get().map(|item| item.prompt.chars().count()).unwrap_or(0))}</span>
                            </label>
                            <textarea
                                id="llm-task-prompt"
                                class="llm-prompt"
                                rows="12"
                                maxlength="20000"
                                prop:value=move || m.llm_request.get().map(|item| item.prompt).unwrap_or_default()
                                on:input=move |ev| {
                                    let value = event_target_value(&ev);
                                    m.llm_request.update(|state| {
                                        if let Some(request) = state { request.prompt = value; }
                                    });
                                    message.set(String::new());
                                }
                            ></textarea>
                            <div class="llm-dialog-note"><strong>"Run target"</strong><span>{format!("Cline · Task #{task_id}")}</span></div>
                            {move || if message.get().is_empty() { view! {}.into_any() } else { view! { <p class="llm-dialog-message" role="status">{message.get()}</p> }.into_any() }}
                        </div>
                        <footer class="llm-dialog-actions">
                            <button class="btn" type="button" disabled=move || busy.get() on:click=move |_| {
                                if let Some(request) = m.llm_request.get_untracked() {
                                    let prompt = default_task_prompt(&request.task);
                                    m.llm_request.update(|state| { if let Some(current) = state { current.prompt = prompt; } });
                                    message.set("Default prompt restored.".into());
                                }
                            }><RotateCcw size=15 />"Reset prompt"</button>
                            <span class="meta-spacer"></span>
                            <button class="btn" type="button" disabled=move || busy.get() on:click=move |_| { m.llm_request.set(None); message.set(String::new()); }>"Cancel"</button>
                            <button class="btn primary" type="button" disabled=move || busy.get() on:click=move |_| {
                                let Some(request) = m.llm_request.get_untracked() else { return; };
                                let prompt = request.prompt.trim().to_string();
                                if prompt.is_empty() { message.set("Enter instructions for Cline.".into()); return; }
                                let Some(workspace) = m.workspaces.get_untracked().into_iter().find(|entry| entry.active).map(|entry| entry.path) else {
                                    message.set("No active Taskitty workspace is available.".into());
                                    return;
                                };
                                busy.set(true);
                                message.set("Starting Cline…".into());
                                leptos::task::spawn_local(async move {
                                    match crate::ipc::automation_worker_run(Some(task_id), workspace, Some(prompt)).await {
                                        Ok(_) => {
                                            m.llm_request.set(None);
                                            message.set(String::new());
                                            set_status(m, format!("Cline started for task #{task_id}"));
                                        }
                                        Err(error) => message.set(error),
                                    }
                                    busy.set(false);
                                });
                            }><Send size=15 />{move || if busy.get() { "Starting…" } else { "Send to Cline" }}</button>
                        </footer>
                    </section>
                </div>
            }
        })}
    }
}
