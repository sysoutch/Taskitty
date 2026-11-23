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
                        ("connections", "Connections", "How tasks connect"),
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

/// Which completions a picker field offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerMode {
    /// `@` members, `#tk:` references, and the `:` emoji chooser.
    References,
    /// Only the `:` emoji chooser — for plain names such as list titles (card 296).
    EmojiOnly,
}

/// Optional handlers a caller attaches to the underlying field. `on_keydown`
/// only sees keys the open picker did not consume (so Enter can still submit).
#[derive(Clone, Copy, Default)]
pub struct PickerHooks {
    pub on_keydown: Option<Callback<web_sys::KeyboardEvent>>,
    pub on_paste: Option<Callback<web_sys::ClipboardEvent>>,
    pub on_blur: Option<Callback<()>>,
}

/// Current text and caret (as a byte offset) of a picker `<input>`/`<textarea>`.
fn field_state(target: Option<web_sys::EventTarget>) -> Option<(String, usize)> {
    let target = target?;
    let (text, caret) = if let Some(field) = target.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        (field.value(), field.selection_start().ok().flatten())
    } else {
        let field = target.dyn_ref::<web_sys::HtmlInputElement>()?;
        (field.value(), field.selection_start().ok().flatten())
    };
    let cursor = utf16_to_byte(&text, caret.unwrap_or_default());
    Some((text, cursor))
}

fn insert_choice(current: String, set_value: Callback<String>, field_id: &str, matched: Match, choice: Choice) -> String {
    let (Some(before), Some(after)) = (current.get(..matched.start), current.get(matched.end..)) else {
        return current;
    };
    let next = format!("{before}{}{after}", choice.insert);
    let cursor = next[..before.len() + choice.insert.len()]
        .encode_utf16()
        .count() as u32;
    set_value.run(next.clone());
    let field = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(field_id));
    if let Some(field) = field.as_ref().and_then(|e| e.dyn_ref::<web_sys::HtmlTextAreaElement>()) {
        field.set_value(&next);
        let _ = field.focus();
        let _ = field.set_selection_range(cursor, cursor);
    } else if let Some(field) = field.as_ref().and_then(|e| e.dyn_ref::<web_sys::HtmlInputElement>()) {
        field.set_value(&next);
        let _ = field.focus();
        let _ = field.set_selection_range(cursor, cursor);
    }
    next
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
    picker_field(
        m,
        value.into(),
        Callback::new(move |text| value.set(text)),
        Some((rows, max_len)),
        field_id.to_string(),
        class,
        placeholder.to_string(),
        PickerMode::References,
        PickerHooks::default(),
    )
}

/// Single-line `<input>` with the same inline picker (cards 296, 297). The
/// value is read from `value` and written through `set_value`, so callers can
/// back it with keyed state such as per-list drafts.
#[allow(clippy::too_many_arguments)]
pub fn reference_input(
    m: AppModel,
    value: Signal<String>,
    set_value: Callback<String>,
    field_id: String,
    class: &'static str,
    placeholder: String,
    mode: PickerMode,
    hooks: PickerHooks,
) -> impl IntoView {
    picker_field(m, value, set_value, None, field_id, class, placeholder, mode, hooks)
}

/// Shared picker body: `multiline` holds `(rows, max_len)` for a textarea;
/// `None` renders a single-line input.
#[allow(clippy::too_many_arguments)]
fn picker_field(
    m: AppModel,
    value: Signal<String>,
    set_value: Callback<String>,
    multiline: Option<(u32, Option<u32>)>,
    field_id: String,
    class: &'static str,
    placeholder: String,
    mode: PickerMode,
    hooks: PickerHooks,
) -> AnyView {
    let matched = RwSignal::new(None::<Match>);
    let selected = RwSignal::new(0usize);
    let id = StoredValue::new(field_id.clone());
    let compute = move |text: &str, cursor: usize| match mode {
        PickerMode::References => choices_for(text, cursor, &crate::app::tk_names(&m)),
        PickerMode::EmojiOnly => emoji_match(text, cursor),
    };
    let refresh = move |target: Option<web_sys::EventTarget>| {
        if let Some((text, cursor)) = field_state(target) {
            matched.set(compute(&text, cursor));
            selected.set(0);
        }
    };
    // Picks a choice; a `#tk:kind:` choice immediately re-opens for its targets.
    let pick = move |current: Match, choice: Choice| {
        let next_cursor = current.start + choice.insert.len();
        let next_kind = choice.insert.ends_with(':');
        let next = insert_choice(value.get_untracked(), set_value, &id.read_value(), current, choice);
        matched.set(if next_kind { compute(&next, next_cursor) } else { None });
    };
    let on_input = move |ev: web_sys::Event| {
        if let Some((text, cursor)) = field_state(ev.target()) {
            matched.set(compute(&text, cursor));
            selected.set(0);
            set_value.run(text);
        }
    };
    let on_click = move |ev: web_sys::MouseEvent| refresh(ev.target());
    let on_keyup = move |ev: web_sys::KeyboardEvent| {
        if matches!(ev.key().as_str(), "ArrowLeft" | "ArrowRight" | "Home" | "End") {
            refresh(ev.target());
        }
    };
    let on_keydown = move |ev: web_sys::KeyboardEvent| {
        let Some(current) = matched.get_untracked() else {
            if let Some(handler) = hooks.on_keydown {
                handler.run(ev);
            }
            return;
        };
        match ev.key().as_str() {
            "ArrowDown" => { ev.prevent_default(); selected.set((selected.get_untracked() + 1) % current.choices.len()); },
            "ArrowUp" => { ev.prevent_default(); selected.set((selected.get_untracked() + current.choices.len() - 1) % current.choices.len()); },
            "Enter" | "Tab" => {
                ev.prevent_default();
                let choice = current.choices[selected.get_untracked()].clone();
                pick(current, choice);
            },
            "Escape" => { ev.prevent_default(); ev.stop_propagation(); matched.set(None); },
            _ => if let Some(handler) = hooks.on_keydown { handler.run(ev); },
        }
    };
    let on_paste = move |ev: web_sys::ClipboardEvent| {
        if let Some(handler) = hooks.on_paste {
            handler.run(ev);
        }
    };
    let on_blur = move |_: web_sys::FocusEvent| {
        matched.set(None);
        if let Some(handler) = hooks.on_blur {
            handler.run(());
        }
    };
    let field = match multiline {
        Some((rows, max_len)) => view! {
            <textarea id=field_id class=class rows=rows maxlength=max_len.unwrap_or(100000) placeholder=placeholder
                prop:value=move || value.get()
                on:input=on_input on:click=on_click on:keyup=on_keyup on:keydown=on_keydown on:paste=on_paste on:blur=on_blur
            ></textarea>
        }.into_any(),
        None => view! {
            <input id=field_id class=class placeholder=placeholder autocomplete="off"
                prop:value=move || value.get()
                on:input=on_input on:click=on_click on:keyup=on_keyup on:keydown=on_keydown on:paste=on_paste on:blur=on_blur
            />
        }.into_any(),
    };
    view! {
        <div class="tk-picker-wrap">
            {field}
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
                                on:click=move |_| pick(span.clone(), picked.clone())>
                                {if item_emoji { view! { <span class="tk-picker-glyph">{choice.insert.clone()}</span> }.into_any() } else if choice.insert.starts_with('@') { view! { <AtSign size=15 /> }.into_any() } else { view! { <Hash size=15 /> }.into_any() }}
                                <span class="tk-picker-copy"><strong>{choice.label.clone()}</strong><small>{choice.detail.clone()}</small></span><code>{code_text}</code>
                            </button> }
                        }).collect::<Vec<_>>()}
                    </div>
                }
            })}
        </div>
    }
    .into_any()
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
