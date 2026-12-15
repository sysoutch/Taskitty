//! Checklist and todo views inside the task editor.

use super::*;

/// Renders one checklist with its items. Items are re-read from the live board
/// graph on every change, so toggles/adds/removes show up in place. The inline
/// rename state is local to this render: while editing nothing else mutates the
/// data (so no re-render happens), and a committed rename re-opens the editor
/// with a fresh snapshot that starts un-renaming.
pub(super) fn checklist_view(m: AppModel, c: &Checklist) -> AnyView {
    let cid = c.id;
    let name0 = c.name.clone();
    let renaming = RwSignal::new(false);
    let draft = RwSignal::new(name0.clone());
    view! {
        <div class="check">
            <div class="row check-head">
                { move || if renaming.get() {
                    let m2 = m.clone();
                    view! {
                        <input
                            class="rename"
                            data-rename-id=cid
                            aria-label="Checklist name"
                            prop:value=move || draft.get()
                            on:input=move |ev| draft.set(crate::app::event_target_value(&ev))
                            on:click=move |ev| crate::app::stop_propagation(&ev)
                            on:keydown=move |ev| {
                                if ev.key() == "Enter" {
                                    ev.prevent_default();
                                    renaming.set(false);
                                    let name = draft.get().trim().to_string();
                                    leptos::task::spawn_local(async move { rename_checklist_flow(m2, cid, name).await });
                                } else if ev.key() == "Escape" {
                                    // Cancel the rename without letting the app-root Escape
                                    // handler close the whole editor overlay.
                                    ev.stop_propagation();
                                    renaming.set(false);
                                }
                            }
                            on:blur=move |_| {
                                if !renaming.get() { return; } // already committed/cancelled via Enter/Escape
                                let m2 = m.clone();
                                let name = draft.get().trim().to_string();
                                leptos::task::spawn_local(async move { rename_checklist_flow(m2, cid, name).await });
                            }
                        />
                    }.into_any()
                } else {
                    view! { <strong>{name0.to_string()}</strong> }.into_any()
                }}
                { move || if renaming.get() {
                    view! {}.into_any()
                } else {
                    let m2 = m.clone();
                    view! {
                        <button class="icon-btn" title="Rename checklist" on:click=move |_| { renaming.set(true); focus_rename_input(cid); }><lucide_leptos::Pencil size=14 /></button>
                        <button
                            class="icon-btn danger"
                            title="Remove checklist"
                            on:click=move |_| {
                                if confirm("Remove this checklist?") {
                                    leptos::task::spawn_local(async move { remove_checklist_flow(m2, cid).await });
                                }
                            }
                        ><lucide_leptos::Trash2 size=14 /></button>
                    }.into_any()
                }}
            </div>
            { move || match fresh_todos(m, cid) {
                None => view! {}.into_any(),
                Some(tds) => tds
                    .iter()
                    .map(|td| todo_view(m.clone(), td))
                    .collect::<Vec<_>>()
                    .into_any(),
            }}
            <div class="row">
                <Input
                    placeholder="Add an item…"
                    value=m.new_todo_text
                    on_change=Callback::new(move |v: String| m.new_todo_text.set(v))
                />
                <Button
                    variant=ButtonVariant::Secondary
                    on_click=Callback::new(move |_| {
                        let name = m.new_todo_text.get().trim().to_string();
                        if !name.is_empty() {
                            let m2 = m.clone();
                            m.new_todo_text.set(String::new());
                            leptos::task::spawn_local(async move { add_todo_flow(m2, cid, name).await });
                        }
                    })
                >+
                </Button>
            </div>
        </div>
    }
    .into_any()
}

pub(super) fn todo_view(m: AppModel, td: &taskitty_model::Todo) -> AnyView {
    let tid = td.id;
    let done0 = td.done;
    // Static per-render signal: the item re-renders from a fresh snapshot anyway.
    let checked = RwSignal::new(done0);
    // `classes!` is gone in this Leptos version — compute static classes instead.
    let name_class: &'static str = if done0 { "todo-name done" } else { "todo-name" };
    // Inline rename state, same lifetime rules as checklist_view above.
    let renaming = RwSignal::new(false);
    let name0 = td.name.clone();
    let draft = RwSignal::new(name0.clone());
    view! {
        <label class="todo">
            <Checkbox
                checked=checked
                on_change=Callback::new(move |_| {
                    let m2 = m.clone();
                    leptos::task::spawn_local(async move { toggle_todo_flow(m2, tid).await });
                })
            />
            { move || if renaming.get() {
                let m2 = m.clone();
                view! {
                    <input
                        class="rename"
                        data-rename-id=tid
                        aria-label="Item name"
                        prop:value=move || draft.get()
                        on:input=move |ev| draft.set(crate::app::event_target_value(&ev))
                        on:click=move |ev| crate::app::stop_propagation(&ev)
                        on:keydown=move |ev| {
                            if ev.key() == "Enter" {
                                ev.prevent_default();
                                renaming.set(false);
                                let name = draft.get().trim().to_string();
                                leptos::task::spawn_local(async move { rename_todo_flow(m2, tid, name).await });
                            } else if ev.key() == "Escape" {
                                // Cancel the rename without letting the app-root Escape
                                // handler close the whole editor overlay.
                                ev.stop_propagation();
                                renaming.set(false);
                            }
                        }
                        on:blur=move |_| {
                            if !renaming.get() { return; } // already committed/cancelled via Enter/Escape
                            let m2 = m.clone();
                            let name = draft.get().trim().to_string();
                            leptos::task::spawn_local(async move { rename_todo_flow(m2, tid, name).await });
                        }
                    />
                }.into_any()
            } else {
                // Todo names render rich text so @mentions and #tk: refs are clickable (task 223).
                let name_html = crate::markdown::render_rich_inline_named(&name0, &crate::app::tk_names(&m));
                view! { <span class=name_class on:click=move |ev| open_editor_rich_link(&ev, m.clone()) inner_html=name_html></span> }.into_any()
            }}
            { move || if renaming.get() {
                view! {}.into_any()
            } else {
                let m2 = m.clone();
                view! {
                    <button class="icon-btn" title="Rename item" on:click=move |_| { renaming.set(true); focus_rename_input(tid); }><lucide_leptos::Pencil size=14 /></button>
                    <button
                        class="icon-btn"
                        title="Remove item"
                        on:click=move |_| {
                            leptos::task::spawn_local(async move { remove_todo_flow(m2, tid).await });
                        }
                    ><lucide_leptos::X size=14 /></button>
                }.into_any()
            }}
        </label>
    }
    .into_any()
}

/// Focuses the freshly mounted editor root (next macrotask) unless focus is
/// already inside it. Paste events go to the focused element, so without this
/// Ctrl+V right after opening the editor reached `<body>` and skipped the
/// editor's image-paste handler (card 286).
pub(super) fn focus_editor_for_paste() {
    if let Some(window) = web_sys::window() {
        let focus_window = window.clone();
        let callback = Closure::once_into_js(move || {
            let Some(doc) = focus_window.document() else { return };
            let Ok(Some(editor)) = doc.query_selector(".overlay > .editor") else { return };
            if doc.active_element().is_some_and(|active| editor.contains(Some(&active))) {
                return;
            }
            if let Some(el) = editor.dyn_ref::<web_sys::HtmlElement>() {
                let _ = el.focus();
            }
        });
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
    }
}

/// Auto-focuses a freshly mounted inline rename input (next macrotask). A
/// NodeRef::on_load would panic here: tachys 0.2 only supports one mount cycle
/// per ref and these inputs remount every time the editor re-opens.
pub(super) fn focus_rename_input(id: i64) {
    if let Some(window) = web_sys::window() {
        let focus_window = window.clone();
        let selector = format!("[data-rename-id='{}']", id);
        let callback = Closure::once_into_js(move || {
            if let Some(doc) = focus_window.document() {
                if let Ok(Some(input)) = doc.query_selector(&selector) {
                    if let Some(el) = input.dyn_ref::<web_sys::HtmlElement>() {
                        let _ = el.focus();
                    }
                }
            }
        });
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 0);
    }
}
