//! Reusable inline Taskitty reference picker for authored text fields.

use leptos::prelude::*;
use lucide_leptos::{AtSign, Hash, Search};
use wasm_bindgen::JsCast;

use crate::{app::AppModel, markdown::TkNames};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    label: String,
    detail: String,
    insert: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Match {
    start: usize,
    end: usize,
    choices: Vec<Choice>,
}

fn choices_for(text: &str, cursor: usize, names: &TkNames) -> Option<Match> {
    let before = text.get(..cursor)?;
    let line = before.rsplit('\n').next().unwrap_or(before);
    let offset = before.len() - line.len();
    let at = line.rfind('@').filter(|&i| {
        i == 0
            || !line[..i]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
    });
    let tk = line.to_ascii_lowercase().rfind("#tk:");
    let (start, typed) = match (at, tk) {
        (Some(a), Some(t)) if a > t => (offset + a, &line[a..]),
        (_, Some(t)) => (offset + t, &line[t..]),
        (Some(a), None) => (offset + a, &line[a..]),
        _ => return None,
    };
    let mut choices = Vec::new();
    if let Some(query) = typed.strip_prefix('@') {
        for (id, name) in &names.members {
            if name.to_lowercase().contains(&query.to_lowercase()) {
                choices.push(Choice {
                    label: format!("@{name}"),
                    detail: format!("Member · {id}"),
                    insert: format!("@{name}"),
                });
            }
        }
    } else {
        let token = typed.get(4..)?;
        let (kind, query) = token.split_once(':').unwrap_or((token, ""));
        let kinds = [
            "user",
            "view",
            "board",
            "list",
            "task",
            "workspace",
            "workspacegroup",
        ];
        if !token.contains(':') {
            for name in kinds {
                if name.starts_with(&kind.to_lowercase()) {
                    choices.push(Choice {
                        label: format!("{name} references"),
                        detail: format!("#tk:{name}:"),
                        insert: format!("#tk:{name}:"),
                    });
                }
            }
        } else {
            let mut add = |label: String, detail: String, insert: String| {
                if label.to_lowercase().contains(&query.to_lowercase())
                    || insert.to_lowercase().contains(&query.to_lowercase())
                {
                    choices.push(Choice {
                        label,
                        detail,
                        insert,
                    });
                }
            };
            match kind.to_ascii_lowercase().as_str() {
                "user" => {
                    for name in names.members.values() {
                        add(format!("@{name}"), "Member".into(), format!("@{name}"));
                    }
                }
                "view" => {
                    for (key, label, detail) in [
                        ("boards", "Boards", "Browse task boards"),
                        ("calendar", "Calendar", "Schedule and dates"),
                        ("milestones", "Milestones", "Project milestones"),
                        ("mindmap", "Mind map", "Connected ideas"),
                        ("flowchart", "Flow Chart", "Visual system diagrams"),
                        ("report", "Progress report", "Progress and roadmap"),
                        ("outlook", "Project Outlook", "Project estimates"),
                        ("notes", "Notes", "Workspace notebook"),
                        ("blog", "Blog posts", "Publishing studio"),
                        ("workspaces", "Workspaces", "Workspace manager"),
                    ] {
                        add(label.into(), detail.into(), format!("#tk:view:{key}"));
                    }
                }
                "board" => {
                    for (id, name) in &names.boards {
                        add(
                            name.clone(),
                            names
                                .board_previews
                                .get(id)
                                .cloned()
                                .unwrap_or_else(|| format!("Board · {id}")),
                            format!("#tk:board:{id}"),
                        );
                    }
                }
                "list" => {
                    for (id, name) in &names.lists {
                        add(
                            name.clone(),
                            names
                                .list_previews
                                .get(id)
                                .cloned()
                                .unwrap_or_else(|| format!("List · {id}")),
                            format!("#tk:list:{id}"),
                        );
                    }
                }
                "task" => {
                    for (id, name) in &names.tasks {
                        add(
                            name.clone(),
                            names
                                .task_previews
                                .get(id)
                                .cloned()
                                .unwrap_or_else(|| format!("Task · {id}")),
                            format!("#tk:task:{id}"),
                        );
                    }
                }
                "workspace" => {
                    for workspace in &names.workspaces {
                        if !workspace.alias.is_empty() {
                            add(
                                workspace.name.clone(),
                                "Workspace".into(),
                                format!("#tk:workspace:{}", workspace.alias),
                            );
                        }
                    }
                }
                "workspacegroup" => {
                    for (alias, name) in &names.group_aliases {
                        add(
                            name.clone(),
                            "Workspace group".into(),
                            format!("#tk:workspacegroup:{alias}"),
                        );
                    }
                }
                _ => return None,
            }
        }
    }
    choices.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
    choices.truncate(8);
    let suffix_bytes: usize = text[cursor..]
        .chars()
        .take_while(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
        .map(char::len_utf8)
        .sum();
    (!choices.is_empty()).then_some(Match {
        start,
        end: cursor + suffix_bytes,
        choices,
    })
}

fn utf16_to_byte(text: &str, position: u32) -> usize {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        if units >= position {
            return byte;
        }
        units += ch.len_utf16() as u32;
    }
    text.len()
}

fn insert_choice(value: RwSignal<String>, field_id: &'static str, matched: Match, choice: Choice) {
    let current = value.get_untracked();
    let Some(before) = current.get(..matched.start) else {
        return;
    };
    let Some(after) = current.get(matched.end..) else {
        return;
    };
    let next = format!("{before}{}{after}", choice.insert);
    let cursor = next[..before.len() + choice.insert.len()]
        .encode_utf16()
        .count() as u32;
    value.set(next.clone());
    if let Some(field) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(field_id))
        .and_then(|e| e.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
    {
        field.set_value(&next);
        let _ = field.focus();
        let _ = field.set_selection_range(cursor, cursor);
    }
}

/// Textarea with an inline keyboard/mouse picker. `@` selects members; `#tk:`
/// first selects a reference kind and then a loaded target of that kind.
pub fn reference_textarea(
    m: AppModel,
    value: RwSignal<String>,
    field_id: &'static str,
    class: &'static str,
    placeholder: &'static str,
    rows: u32,
    max_len: Option<u32>,
) -> impl IntoView {
    let matched = RwSignal::new(None::<Match>);
    let selected = RwSignal::new(0usize);
    view! {
        <div class="tk-picker-wrap">
            <textarea id=field_id class=class rows=rows maxlength=max_len.unwrap_or(100000) placeholder=placeholder
                prop:value=move || value.get()
                on:input=move |ev| {
                    let Some(field) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlTextAreaElement>().ok()) else { return; };
                    let text = field.value();
                    let cursor = utf16_to_byte(&text, field.selection_start().ok().flatten().unwrap_or_default());
                    matched.set(choices_for(&text, cursor, &crate::app::tk_names(&m)));
                    selected.set(0);
                    value.set(text);
                }
                on:click=move |ev| {
                    let Some(field) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlTextAreaElement>().ok()) else { return; };
                    let text = field.value();
                    let cursor = utf16_to_byte(&text, field.selection_start().ok().flatten().unwrap_or_default());
                    matched.set(choices_for(&text, cursor, &crate::app::tk_names(&m)));
                    selected.set(0);
                }
                on:keyup=move |ev| {
                    if !matches!(ev.key().as_str(), "ArrowLeft" | "ArrowRight" | "Home" | "End") { return; }
                    let Some(field) = ev.target().and_then(|t| t.dyn_into::<web_sys::HtmlTextAreaElement>().ok()) else { return; };
                    let text = field.value();
                    let cursor = utf16_to_byte(&text, field.selection_start().ok().flatten().unwrap_or_default());
                    matched.set(choices_for(&text, cursor, &crate::app::tk_names(&m)));
                    selected.set(0);
                }
                on:keydown=move |ev| {
                    let Some(current) = matched.get_untracked() else { return; };
                    match ev.key().as_str() {
                        "ArrowDown" => { ev.prevent_default(); selected.set((selected.get_untracked() + 1) % current.choices.len()); },
                        "ArrowUp" => { ev.prevent_default(); selected.set((selected.get_untracked() + current.choices.len() - 1) % current.choices.len()); },
                        "Enter" | "Tab" => {
                            ev.prevent_default();
                            let choice = current.choices[selected.get_untracked()].clone();
                            let next_cursor = current.start + choice.insert.len();
                            let next_kind = choice.insert.ends_with(':');
                            insert_choice(value, field_id, current.clone(), choice);
                            matched.set(if next_kind { choices_for(&value.get_untracked(), next_cursor, &crate::app::tk_names(&m)) } else { None });
                        },
                        "Escape" => { ev.prevent_default(); matched.set(None); },
                        _ => (),
                    }
                }
                on:blur=move |_| matched.set(None)
            ></textarea>
            {move || matched.get().map(|current| view! {
                <div class="tk-picker" role="listbox" aria-label="Taskitty references">
                    <div class="tk-picker-head"><Search size=14 />{"Select a reference"}<span>{"↑↓ navigate · Enter select"}</span></div>
                    {current.choices.clone().into_iter().enumerate().map(|(index, choice)| {
                        let picked = choice.clone();
                        let span = current.clone();
                        view! { <button type="button" role="option" aria-selected=move || selected.get() == index class:active=move || selected.get() == index
                            on:mousedown=move |ev| ev.prevent_default()
                            on:click=move |_| { let next_cursor = span.start + picked.insert.len(); let next_kind = picked.insert.ends_with(':'); insert_choice(value, field_id, span.clone(), picked.clone()); matched.set(if next_kind { choices_for(&value.get_untracked(), next_cursor, &crate::app::tk_names(&m)) } else { None }); }>
                            {if choice.insert.starts_with('@') { view! { <AtSign size=15 /> }.into_any() } else { view! { <Hash size=15 /> }.into_any() }}
                            <span class="tk-picker-copy"><strong>{choice.label}</strong><small>{choice.detail}</small></span><code>{choice.insert}</code>
                        </button> }
                    }).collect::<Vec<_>>()}
                </div>
            })}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_member_and_typed_references() {
        let mut names = TkNames::empty();
        names.members.insert(1, "Rainer".into());
        names.boards.insert(3, "General".into());
        names.board_previews.insert(3, "4 lists · 12 cards".into());
        assert_eq!(
            choices_for("hi @rai", 7, &names).unwrap().choices[0].insert,
            "@Rainer"
        );
        assert_eq!(
            choices_for("#tk:board:gen", 13, &names).unwrap().choices[0].insert,
            "#tk:board:3"
        );
        assert_eq!(
            choices_for("#tk:view:flow", 13, &names).unwrap().choices[0].insert,
            "#tk:view:flowchart"
        );
        assert_eq!(
            choices_for("#tk:", 4, &names).unwrap().choices[0]
                .detail
                .starts_with("#tk:"),
            true
        );
        assert_eq!(
            choices_for("#tk:user:rai", 12, &names).unwrap().choices[0].insert,
            "@Rainer"
        );
        assert_eq!(
            choices_for("#tk:board:", 10, &names).unwrap().choices[0].detail,
            "4 lists · 12 cards"
        );
        assert!(choices_for("mail@example", 12, &names).is_none());
        assert_eq!(utf16_to_byte("🐱 @R", 5), "🐱 @R".len());
        let moved_caret = choices_for("#tk:board:genX", 13, &names).unwrap();
        assert_eq!(
            &"#tk:board:genX"[moved_caret.start..moved_caret.end],
            "#tk:board:genX"
        );
    }
}
