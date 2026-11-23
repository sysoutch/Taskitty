//! The task editor's Links card (task #341): explicit links to other tasks
//! (blocks, parent, related, follow-up) with add and remove, plus the tasks
//! this one mentions or is mentioned in through `#tk:task` references.

use leptos::prelude::*;
use lucide_leptos::{ArrowRightLeft, AtSign, Ban, CornerDownRight, Link2, Plus, Trash2, Unlink, Waypoints};
use taskitty_model::{TaskLink, TaskLinkKind, TaskMentions};
use wasm_bindgen_futures::spawn_local;

use crate::app::{set_status, AppModel};

/// Most suggestions shown under the task search box.
const MAX_SUGGESTIONS: usize = 8;

/// The "add link" choices, phrased from this task's side: `(value, label)`.
const CHOICES: [(&str, &str); 6] = [
    ("blocks", "Blocks"),
    ("blocked_by", "Is blocked by"),
    ("parent", "Is parent of"),
    ("child", "Is child of"),
    ("related", "Is related to"),
    ("follow_up", "Is a follow-up of"),
];

/// Link kind of a choice, and whether this task is the link's `to` end.
fn choice(value: &str) -> Option<(TaskLinkKind, bool)> {
    Some(match value {
        "blocks" => (TaskLinkKind::Blocks, false),
        "blocked_by" => (TaskLinkKind::Blocks, true),
        "parent" => (TaskLinkKind::Parent, false),
        "child" => (TaskLinkKind::Parent, true),
        "related" => (TaskLinkKind::Related, false),
        "follow_up" => (TaskLinkKind::FollowUp, false),
        _ => return None,
    })
}

/// How a link reads from this task (`outgoing`: this task is the `from` end).
fn relation(kind: TaskLinkKind, outgoing: bool) -> &'static str {
    match (kind, outgoing) {
        (TaskLinkKind::Blocks, true) => "Blocks",
        (TaskLinkKind::Blocks, false) => "Blocked by",
        (TaskLinkKind::Parent, true) => "Parent of",
        (TaskLinkKind::Parent, false) => "Child of",
        (TaskLinkKind::Related, _) => "Related to",
        (TaskLinkKind::FollowUp, true) => "Follow-up of",
        (TaskLinkKind::FollowUp, false) => "Has follow-up",
    }
}

/// A typed task id: `42`, `#42` or `#tk:task:42`.
fn parse_task_ref(input: &str) -> Option<i64> {
    let text = input.trim();
    if let Some(id) = taskitty_model::tk_ref::task_refs(text).first() {
        return Some(*id);
    }
    text.trim_start_matches('#').parse::<i64>().ok().filter(|id| *id > 0)
}

/// Known tasks matching `query` by id or title (case-insensitive), never `this_id`.
fn suggestions(tasks: &[(i64, String)], query: &str, this_id: i64) -> Vec<(i64, String)> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let by_id = parse_task_ref(&q);
    let mut out: Vec<(i64, String)> = tasks
        .iter()
        .filter(|(id, name)| *id != this_id && (Some(*id) == by_id || name.to_lowercase().contains(&q)))
        .cloned()
        .collect();
    out.sort_by_key(|(id, _)| (Some(*id) != by_id, *id));
    out.truncate(MAX_SUGGESTIONS);
    out
}

fn kind_icon(kind: TaskLinkKind) -> AnyView {
    match kind {
        TaskLinkKind::Blocks => view! { <Ban size=13 /> }.into_any(),
        TaskLinkKind::Parent => view! { <CornerDownRight size=13 /> }.into_any(),
        TaskLinkKind::Related => view! { <ArrowRightLeft size=13 /> }.into_any(),
        TaskLinkKind::FollowUp => view! { <Link2 size=13 /> }.into_any(),
    }
}

fn kind_class(kind: TaskLinkKind) -> &'static str {
    match kind {
        TaskLinkKind::Blocks => "blocks",
        TaskLinkKind::Parent => "parent",
        TaskLinkKind::Related => "related",
        TaskLinkKind::FollowUp => "follow-up",
    }
}

fn open_task(m: AppModel, id: i64) {
    spawn_local(async move { crate::app::reopen_editor(m, id).await });
}

/// The Links card for task `card_id`.
pub fn links_card(m: AppModel, card_id: i64) -> impl IntoView {
    let links = RwSignal::new(Vec::<TaskLink>::new());
    let mentions = RwSignal::new(TaskMentions::default());
    let kind = RwSignal::new(CHOICES[0].0.to_string());
    let query = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let refresh = move || {
        spawn_local(async move {
            match crate::ipc::list_task_links(card_id).await {
                Ok(list) => links.set(list),
                Err(e) => set_status(m, format!("could not load links: {e}")),
            }
            if let Ok(found) = crate::ipc::task_mentions(card_id).await {
                mentions.set(found);
            }
        })
    };
    refresh();
    let known_tasks = move || {
        let mut tasks: Vec<(i64, String)> = crate::app::tk_names(&m).tasks.into_iter().collect();
        tasks.sort_by_key(|(id, _)| *id);
        tasks
    };
    let add = move |target: i64| {
        let Some((link_kind, reversed)) = choice(&kind.get_untracked()) else { return };
        let (from, to) = if reversed { (target, card_id) } else { (card_id, target) };
        busy.set(true);
        spawn_local(async move {
            match crate::ipc::add_task_link(from, to, link_kind).await {
                Ok(_) => {
                    query.set(String::new());
                    set_status(m, format!("Linked #{card_id} and #{target}"));
                    refresh();
                }
                Err(e) => set_status(m, format!("Link not added: {e}")),
            }
            busy.set(false);
        });
    };
    let remove = move |link_id: i64| {
        spawn_local(async move {
            match crate::ipc::remove_task_link(link_id).await {
                Ok(()) => refresh(),
                Err(e) => set_status(m, format!("could not remove link: {e}")),
            }
        });
    };
    let matches = Memo::new(move |_| suggestions(&known_tasks(), &query.get(), card_id));

    view! {
        <section class="ed-card ed-links">
            <header class="ed-card-head">
                <span class="ed-ico ico-violet" aria-hidden="true"><Waypoints size=16 /></span>
                <div><h4>"Links"</h4><p>"Blockers, parent and child tasks, related work."</p></div>
                <span class="meta-spacer"></span>
                <span class="muted small">{move || format!("{} linked", links.with(Vec::len))}</span>
            </header>
            <ul class="ed-link-list">
                {move || links.get().into_iter().map(|link| {
                    let other = link.other_id;
                    let link_id = link.id;
                    view! {
                        <li class=format!("ed-link {}", kind_class(link.kind))>
                            <span class="ed-link-kind">{kind_icon(link.kind)}{relation(link.kind, link.outgoing)}</span>
                            <button type="button" class="ed-link-task" class:done=link.other_done class:trashed=link.other_trashed
                                title=if link.other_trashed { "This task is in the trash" } else { "Open this task" }
                                disabled=link.other_trashed on:click=move |_| open_task(m, other)>
                                <span class="ed-link-id">{format!("#{other}")}</span><span>{link.other_name.clone()}</span>
                                {link.other_trashed.then(|| view! { <span class="ed-link-trash"><Trash2 size=12 />"in trash"</span> })}
                            </button>
                            <button type="button" class="icon-btn danger" title="Remove link" aria-label="Remove link" on:click=move |_| remove(link_id)><Unlink size=14 /></button>
                        </li>
                    }
                }).collect_view()}
            </ul>
            <div class="ed-link-add">
                <select class="ed-link-kind-select" aria-label="Link type" prop:value=move || kind.get() on:change=move |ev| kind.set(crate::app::event_target_value(&ev))>
                    {CHOICES.into_iter().map(|(value, label)| view! { <option value=value>{label}</option> }).collect_view()}
                </select>
                <div class="ed-link-search">
                    <input class="text" type="search" placeholder="Task # or title…" aria-label="Task to link"
                        prop:value=move || query.get()
                        on:input=move |ev| query.set(crate::app::event_target_value(&ev))
                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                            if ev.key() == "Enter" {
                                ev.prevent_default();
                                let typed = parse_task_ref(&query.get_untracked()).or_else(|| matches.get_untracked().first().map(|(id, _)| *id));
                                if let Some(id) = typed { add(id); }
                            }
                        } />
                    {move || {
                        let list = matches.get();
                        (!list.is_empty()).then(|| view! {
                            <ul class="ed-link-suggestions" role="listbox">
                                {list.into_iter().map(|(id, name)| view! {
                                    <li><button type="button" role="option" on:click=move |_| add(id)><span class="ed-link-id">{format!("#{id}")}</span><span>{name}</span></button></li>
                                }).collect_view()}
                            </ul>
                        })
                    }}
                </div>
                <button type="button" class="btn primary" title="Add the link" aria-label="Add link" disabled=move || busy.get() || query.with(|q| q.trim().is_empty())
                    on:click=move |_| {
                        let typed = parse_task_ref(&query.get_untracked()).or_else(|| matches.get_untracked().first().map(|(id, _)| *id));
                        match typed { Some(id) => add(id), None => set_status(m, "Type a task number or pick a task from the list") }
                    }><Plus size=14 /></button>
            </div>
            {move || mentions.with(|found| (!found.mentions.is_empty() || !found.mentioned_in.is_empty()).then(|| {
                let rows = found.mentions.iter().map(|r| ("Mentions", r.clone())).chain(found.mentioned_in.iter().map(|r| ("Mentioned in", r.clone()))).collect::<Vec<_>>();
                view! {
                    <ul class="ed-link-list ed-mentions" aria-label="Mentions">
                        {rows.into_iter().map(|(label, r)| {
                            let other = r.id;
                            view! {
                                <li class="ed-link ref">
                                    <span class="ed-link-kind"><AtSign size=13 />{label}</span>
                                    <button type="button" class="ed-link-task" class:done=r.done title="Open this task" on:click=move |_| open_task(m, other)>
                                        <span class="ed-link-id">{format!("#{other}")}</span><span>{r.name.clone()}</span>
                                    </button>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                }
            }))}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ids_hashes_and_tk_refs() {
        assert_eq!(parse_task_ref("42"), Some(42));
        assert_eq!(parse_task_ref(" #42 "), Some(42));
        assert_eq!(parse_task_ref("#tk:task:42"), Some(42));
        assert_eq!(parse_task_ref("Kill cam"), None);
        assert_eq!(parse_task_ref("#0"), None);
        assert_eq!(parse_task_ref(""), None);
    }

    #[test]
    fn choices_map_to_kind_and_direction() {
        assert_eq!(choice("blocks"), Some((TaskLinkKind::Blocks, false)));
        assert_eq!(choice("blocked_by"), Some((TaskLinkKind::Blocks, true)));
        assert_eq!(choice("child"), Some((TaskLinkKind::Parent, true)));
        assert_eq!(choice("follow_up"), Some((TaskLinkKind::FollowUp, false)));
        assert_eq!(choice("nope"), None);
        for (value, _) in CHOICES {
            assert!(choice(value).is_some());
        }
    }

    #[test]
    fn rows_read_from_this_task() {
        assert_eq!(relation(TaskLinkKind::Blocks, true), "Blocks");
        assert_eq!(relation(TaskLinkKind::Blocks, false), "Blocked by");
        assert_eq!(relation(TaskLinkKind::Parent, false), "Child of");
        assert_eq!(relation(TaskLinkKind::FollowUp, false), "Has follow-up");
        assert_eq!(relation(TaskLinkKind::Related, false), "Related to");
    }

    #[test]
    fn suggestions_match_id_or_title_and_skip_self() {
        let tasks = vec![(1, "Kill cam replay".to_string()), (2, "Netcode".to_string()), (12, "Blog".to_string())];
        let ids = |q: &str| suggestions(&tasks, q, 1).into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        assert_eq!(ids("cam"), Vec::<i64>::new(), "the task itself is never offered");
        assert_eq!(ids("net"), vec![2]);
        assert_eq!(ids("#12"), vec![12]);
        assert_eq!(ids(""), Vec::<i64>::new());
    }
}
