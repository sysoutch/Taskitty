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
    /// True when the popup offers emoji shortcodes (typed `:`) rather than
    /// Taskitty references (`@`/`#tk:`). Drives the picker's rendering.
    emoji: bool,
}

/// Curated emoji shortcodes (GitHub-style names) offered by the `:` chooser.
const EMOJI_CHOICES: [(&str, &str); 30] = [
    ("grinning", "😀"),
    ("smile", "😄"),
    ("smiley", "😃"),
    ("joy", "😂"),
    ("wink", "😉"),
    ("blush", "😊"),
    ("thinking", "🤔"),
    ("wave", "👋"),
    ("thumbsup", "👍"),
    ("thumbsdown", "👎"),
    ("clap", "👏"),
    ("fire", "🔥"),
    ("sparkles", "✨"),
    ("star", "⭐"),
    ("heart", "❤️"),
    ("rocket", "🚀"),
    ("tada", "🎉"),
    ("bulb", "💡"),
    ("bell", "🔔"),
    ("coffee", "☕"),
    ("pizza", "🍕"),
    ("cat", "🐱"),
    ("dog", "🐶"),
    ("check", "✅"),
    ("cross", "❌"),
    ("warning", "⚠️"),
    ("eyes", "👀"),
    ("bug", "🐛"),
    ("target", "🎯"),
    ("hourglass", "⌛"),
];

/// Emoji chooser trigger: a bare `:` (not the colon of a `#tk:` token) followed
/// by an optional lowercase shortcode. The replaced span runs from the colon
/// through any shortcode characters typed around the caret.
fn emoji_match(text: &str, cursor: usize) -> Option<Match> {
    let before = text.get(..cursor)?;
    let line = before.rsplit('\n').next().unwrap_or(before);
    let offset = before.len() - line.len();
    let colon = line.rfind(':').filter(|&i| {
        // Skip the colon that belongs to a `#tk:` reference token.
        line.get(i.saturating_sub(3)..i + 1) != Some("#tk:")
    })?;
    let query = &line[colon + 1..];
    let shortcode = |ch: char| ch.is_ascii_lowercase() || matches!(ch, '_' | '-');
    if !query.chars().all(|ch| shortcode(ch)) {
        return None;
    }
    let suffix_bytes: usize = text[cursor..]
        .chars()
        .take_while(|ch| shortcode(*ch))
        .map(char::len_utf8)
        .sum();
    let choices = EMOJI_CHOICES
        .iter()
        .filter(|(name, _)| name.starts_with(query))
        .map(|(name, glyph)| Choice {
            label: name.to_string(),
            detail: "".to_string(),
            insert: glyph.to_string(),
        })
        .collect::<Vec<Choice>>();
    if choices.is_empty() {
        return None;
    }
    Some(Match {
        start: offset + colon,
        end: cursor + suffix_bytes,
        choices,
        emoji: true,
    })
}

/// Inline picker trigger: prefers a Taskitty reference (`@`/`#tk:`) match and
/// falls back to an emoji (`:`) chooser when no reference is being typed.
fn choices_for(text: &str, cursor: usize, names: &TkNames) -> Option<Match> {
    if let Some(reference) = reference_match(text, cursor, names) {
        return Some(reference);
    }
    emoji_match(text, cursor)
}

fn reference_match(text: &str, cursor: usize, names: &TkNames) -> Option<Match> {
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
        emoji: false,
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
/// first selects a reference kind and then a loaded target of that kind; a bare
/// `:` opens an emoji chooser (task 273).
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
            {move || matched.get().map(|current| {
                let is_emoji = current.emoji;
                let aria_label = if is_emoji { "Emoji" } else { "Taskitty references" };
                let head_text = if is_emoji { "Select an emoji" } else { "Select a reference" };
                view! {
                    <div class="tk-picker" role="listbox" aria-label=aria_label>
                        <div class="tk-picker-head">
                            {if is_emoji { view! { <span class="tk-picker-glyph">{"😀"}</span> }.into_any() } else { view! { <Search size=14 /> }.into_any() }}
                            {head_text}
                            <span>{"↑↓ navigate · Enter select"}</span>
                        </div>
                        {current.choices.clone().into_iter().enumerate().map(|(index, choice)| {
                            let picked = choice.clone();
                            let span = current.clone();
                            let item_emoji = span.emoji;
                            let code_text = if item_emoji { format!(":{}:", choice.label) } else { choice.insert.clone() };
                            view! { <button type="button" role="option" aria-selected=move || selected.get() == index class:active=move || selected.get() == index
                                on:mousedown=move |ev| ev.prevent_default()
                                on:click=move |_| { let next_cursor = span.start + picked.insert.len(); let next_kind = picked.insert.ends_with(':'); insert_choice(value, field_id, span.clone(), picked.clone()); matched.set(if next_kind { choices_for(&value.get_untracked(), next_cursor, &crate::app::tk_names(&m)) } else { None }); }>
                                {if item_emoji { view! { <span class="tk-picker-glyph">{choice.insert.clone()}</span> }.into_any() } else if choice.insert.starts_with('@') { view! { <AtSign size=15 /> }.into_any() } else { view! { <Hash size=15 /> }.into_any() }}
                                <span class="tk-picker-copy"><strong>{choice.label.clone()}</strong><small>{choice.detail.clone()}</small></span><code>{code_text}</code>
                            </button> }
                        }).collect::<Vec<_>>()}
                    </div>
                }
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

    #[test]
    fn emoji_chooser_on_bare_colon() {
        let names = TkNames::empty();
        // A bare colon opens the emoji chooser; the first curated emoji wins.
        let bare = choices_for("hi :", 4, &names).unwrap();
        assert!(bare.emoji);
        assert_eq!(&"hi :"[bare.start..bare.end], ":");
        assert_eq!(bare.choices[0].insert, "😀");
        // A shortcode query narrows the choices and keeps the `:` in the span.
        let query = choices_for("hi :sm", 6, &names).unwrap();
        assert!(query.emoji);
        assert_eq!(&"hi :sm"[query.start..query.end], ":sm");
        assert_eq!(query.choices[0].insert, "😄");
        // Times and URLs never trigger the chooser.
        assert!(choices_for("12:30", 5, &names).is_none());
        assert!(choices_for("http://x", 8, &names).is_none());
        // A `#tk:` reference still wins over the emoji chooser.
        assert!(!choices_for("#tk:", 4, &names).unwrap().emoji);
    }
}
