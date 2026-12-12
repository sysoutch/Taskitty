//! The task editor's Milestones card (task #354): the delivery milestones this
//! task counts toward, with a picker to link more and a button to unlink one.
//! A task without a milestone shows a hint to pick one. Linking, unlinking and
//! completing tasks keep each milestone's done flag in step on the backend
//! (`milestone_sync`), so the Milestones view and the counts here are reloaded
//! after every change.

use leptos::prelude::*;
use lucide_leptos::{CalendarClock, CircleCheck, CircleDashed, Flag, Plus, Search, TriangleAlert, X};
use taskitty_model::{Milestone, MilestoneCategory, Task};

use crate::app::{set_status, AppModel, MainView};

/// Milestones of `categories` not linked yet whose name or category matches `query`,
/// grouped by category name (empty groups left out). Open milestones come first.
pub fn milestone_choices(
    categories: &[MilestoneCategory],
    linked: &[i64],
    query: &str,
) -> Vec<(String, Vec<Milestone>)> {
    let q = query.trim().to_lowercase();
    categories
        .iter()
        .filter_map(|category| {
            let category_hit = !q.is_empty() && category.name.to_lowercase().contains(&q);
            let mut items: Vec<Milestone> = category
                .milestones
                .iter()
                .filter(|ms| !linked.contains(&ms.id))
                .filter(|ms| q.is_empty() || category_hit || ms.name.to_lowercase().contains(&q))
                .cloned()
                .collect();
            items.sort_by_key(|ms| ms.done);
            (!items.is_empty()).then(|| (category.name.clone(), items))
        })
        .collect()
}

/// Category name of milestone `id`, if known.
fn category_of(categories: &[MilestoneCategory], id: i64) -> Option<String> {
    categories
        .iter()
        .find(|category| category.milestones.iter().any(|ms| ms.id == id))
        .map(|category| category.name.clone())
}

/// `2026-12-24T…` → `Dec 24`.
fn due_label(iso: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = iso.get(5..7).and_then(|v| v.parse::<usize>().ok()).filter(|v| (1..=12).contains(v));
    let day = iso.get(8..10).and_then(|v| v.parse::<u32>().ok());
    match (month, day) {
        (Some(month), Some(day)) => format!("{} {day}", MONTHS[month - 1]),
        _ => iso.get(..10).unwrap_or(iso).to_string(),
    }
}

pub(super) fn milestones_card(m: AppModel, task: &Task) -> AnyView {
    let card_id = task.id;
    let open = m.edit_milestones_open;
    let query = RwSignal::new(String::new());
    let linked: Vec<Milestone> = task.milestones.clone();
    let linked_ids: Vec<i64> = linked.iter().map(|ms| ms.id).collect();
    let categories = m.milestones.get_untracked();
    // Reactive: the picker reloads the list when it opens (MCP/API may have added milestones).
    let none_in_workspace = Memo::new(move |_| m.milestones.with(|cats| cats.iter().all(|category| category.milestones.is_empty())));
    let summary = match linked.len() {
        0 => "None yet".to_string(),
        1 => "1 linked".to_string(),
        n => format!("{n} linked"),
    };

    let chips = linked
        .iter()
        .map(|ms| {
            let id = ms.id;
            // Counts come from the workspace list (the task row only knows the link).
            let live = categories.iter().flat_map(|c| c.milestones.iter()).find(|x| x.id == id);
            // The task row's own copy is fresh from the database; the list may lag.
            let done = ms.done;
            let progress = live.map(|x| format!("{}/{} tasks done", x.done_task_count, x.task_count)).unwrap_or_default();
            let category = category_of(&categories, id).unwrap_or_default();
            let title = if category.is_empty() { progress.clone() } else { format!("{category} · {progress}") };
            let name = ms.name.clone();
            view! {
                <span class=if done { "ms-chip done" } else { "ms-chip" } title=title>
                    {if done { view! { <CircleCheck size=13 /> }.into_any() } else { view! { <Flag size=13 /> }.into_any() }}
                    <span class="ms-chip-name">{name}</span>
                    <button type="button" class="ms-chip-remove" title="Remove this milestone from the task" aria-label="Remove milestone"
                        on:click=move |_| { leptos::task::spawn_local(async move { unlink_flow(m, card_id, id).await; }); }>
                        <X size=12 />
                    </button>
                </span>
            }
            .into_any()
        })
        .collect::<Vec<_>>();

    let picker_linked = linked_ids.clone();
    view! {
        <section class="ed-card ed-milestones">
            <header class="ed-card-head">
                <span class="ed-ico ico-amber" aria-hidden="true"><Flag size=16 /></span>
                <div><h4>"Milestones"</h4><p>"The delivery milestone this task counts toward."</p></div>
            </header>
            <div class="ed-row-static ed-ms-row">
                <div class="ms-chips">
                    {chips}
                    <button type="button" class="chip ed-add-ms" title="Link a milestone" aria-label="Link a milestone"
                        on:click=move |_| {
                            let opening = !open.get_untracked();
                            open.set(opening);
                            if opening { leptos::task::spawn_local(async move { reload_milestones(m).await; }); }
                        }><Plus size=12 />{"Milestone"}</button>
                </div>
                <span class="meta-spacer"></span>
                <span class="muted small">{summary}</span>
            </div>
            {if linked.is_empty() {
                view! { <p class="ms-missing"><TriangleAlert size=13 />{"No milestone yet. Link the one this task belongs to."}</p> }.into_any()
            } else { view! {}.into_any() }}
            {move || if !open.get() { view! {}.into_any() } else if none_in_workspace.get() {
                view! {
                    <div class="ms-picker ms-picker-empty">
                        <p class="muted small">"This workspace has no milestones yet."</p>
                        <button type="button" class="btn" on:click=move |_| { m.editing.set(None); m.active_view.set(MainView::Milestones); }>
                            <Flag size=14 />{"Open Milestones"}
                        </button>
                    </div>
                }.into_any()
            } else {
                let linked_now = picker_linked.clone();
                view! {
                    <div class="ms-picker">
                        <label class="ms-search"><Search size=14 />
                            <input class="text" type="search" placeholder="Find a milestone…" aria-label="Find a milestone"
                                prop:value=move || query.get() on:input=move |ev| query.set(crate::app::event_target_value(&ev)) />
                        </label>
                        {move || {
                            let groups = m.milestones.with(|cats| milestone_choices(cats, &linked_now, &query.get()));
                            if groups.is_empty() {
                                return view! { <p class="muted small ms-picker-none">"No other milestone matches."</p> }.into_any();
                            }
                            view! {
                                <div class="ms-picker-groups">
                                    {groups.into_iter().map(|(category, items)| view! {
                                        <div class="ms-picker-group">
                                            <span class="ms-picker-cat">{category}</span>
                                            {items.into_iter().map(|ms| {
                                                let id = ms.id;
                                                let due = ms.due_datetime.clone().filter(|_| ms.has_due_date).map(|d| due_label(&d));
                                                view! {
                                                    <button type="button" class=if ms.done { "ms-option done" } else { "ms-option" }
                                                        on:click=move |_| { leptos::task::spawn_local(async move { link_flow(m, card_id, id).await; }); }>
                                                        {if ms.done { view! { <CircleCheck size=14 /> }.into_any() } else { view! { <CircleDashed size=14 /> }.into_any() }}
                                                        <span class="ms-option-name">{ms.name.clone()}</span>
                                                        {due.map(|d| view! { <span class="ms-option-due"><CalendarClock size=12 />{d}</span> })}
                                                        <span class="ms-option-count">{format!("{}/{}", ms.done_task_count, ms.task_count)}</span>
                                                    </button>
                                                }
                                            }).collect::<Vec<_>>()}
                                        </div>
                                    }).collect::<Vec<_>>()}
                                </div>
                            }.into_any()
                        }}
                    </div>
                }.into_any()
            }}
        </section>
    }
    .into_any()
}

async fn reload_milestones(m: AppModel) {
    match crate::ipc::list_milestones().await {
        Ok(list) => m.milestones.set(list),
        Err(error) => set_status(m, format!("could not refresh milestones: {error}")),
    }
}

/// Reloads the workspace milestones, the task row and the editor after a link change.
async fn refresh_after_change(m: AppModel, card_id: i64) {
    reload_milestones(m).await;
    crate::app::refresh_task_details(m, card_id).await;
    crate::app::reopen_editor(m, card_id).await;
}

async fn link_flow(m: AppModel, card_id: i64, milestone_id: i64) {
    match crate::ipc::link_card_to_milestone(card_id, milestone_id).await {
        Ok(()) => {
            m.edit_milestones_open.set(false);
            set_status(m, "Milestone linked");
            refresh_after_change(m, card_id).await;
        }
        Err(error) => set_status(m, format!("could not link milestone: {error}")),
    }
}

async fn unlink_flow(m: AppModel, card_id: i64, milestone_id: i64) {
    match crate::ipc::unlink_card_from_milestone(card_id, milestone_id).await {
        Ok(()) => {
            set_status(m, "Milestone removed from task");
            refresh_after_change(m, card_id).await;
        }
        Err(error) => set_status(m, format!("could not remove milestone: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(name: &str, ms: &[(i64, &str, bool)]) -> MilestoneCategory {
        MilestoneCategory {
            name: name.into(),
            milestones: ms
                .iter()
                .map(|(id, n, done)| Milestone { id: *id, name: (*n).into(), done: *done, ..Default::default() })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn choices_skip_linked_and_filter_by_name_or_category() {
        let cats = vec![cat("Release", &[(1, "Beta", true), (2, "GA", false)]), cat("Design", &[(3, "Mockups", false)])];
        let all = milestone_choices(&cats, &[2], "");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].1.iter().map(|m| m.id).collect::<Vec<_>>(), vec![1]);
        let by_name = milestone_choices(&cats, &[], "mock");
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].0, "Design");
        let by_category = milestone_choices(&cats, &[], "release");
        assert_eq!(by_category[0].1.len(), 2);
        assert_eq!(by_category[0].1[0].id, 2, "open milestones come first");
    }

    #[test]
    fn due_label_is_short() {
        assert_eq!(due_label("2026-12-24T00:00:00Z"), "Dec 24");
        assert_eq!(due_label("bad"), "bad");
    }
}
