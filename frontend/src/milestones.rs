//! Milestones area (parity with Unity's `UR_TkMilestonesPanel`): milestone
//! categories, each holding milestones with their linked-card progress. The data
//! is workspace-wide and lives on `AppModel::milestones`; every mutation flows
//! through the IPC commands and then refetches the list.

use leptos::prelude::*;
use taskitty_model::{Milestone, MilestoneCategory};

use crate::app::{confirm, event_target_value, set_status, AppModel};

/// Native prompt dialog (works in the Tauri webview); None = cancelled.
fn prompt(msg: &str) -> Option<String> {
    web_sys::window()?.prompt_with_message(msg).ok().flatten()
}

async fn refresh(m: AppModel) {
    match crate::ipc::list_milestones().await {
        Ok(v) => m.milestones.set(v),
        Err(e) => set_status(m, format!("failed to load milestones: {e}")),
    }
}

/// Main area to the right of the sidebar (milestones tab).
pub fn MilestonesArea(m: AppModel) -> impl IntoView {
    let new_cat = RwSignal::<String>::new(String::new());

    view! {
        <main class="board ms">
            <header class="ms-head">
                <div>
                    <span class="ms-kicker">"DELIVERY MAP"</span>
                    <h2>Milestones</h2>
                    <p>Track what you are shipping and when.</p>
                </div>
                <div class="new-list">
                    <input
                        class="text"
                        placeholder="Category name…"
                        prop:value=move || new_cat.get()
                        on:input=move |ev| new_cat.set(event_target_value(&ev))
                    />
                    <button class="btn primary" type="button" on:click=move |_| {
                            let m2 = m.clone();
                            let name = new_cat.get().trim().to_string();
                            if name.is_empty() {
                                return;
                            }
                            new_cat.set(String::new());
                            leptos::task::spawn_local(async move { add_category_flow(m2, name).await });
                        }>Add category</button>
                </div>
            </header>

            <div class="ms-layout">
                <section class="ms-track">
                    {move || {
                        let cats = m.milestones.get();
                        if cats.is_empty() {
                            vec![view! { <div class="ms-empty"><strong>"No milestone categories yet"</strong><p class="muted">"Add a delivery phase above to start mapping your release."</p></div> }.into_any()]
                        } else {
                            cats.iter().map(|c| CategoryBlock(m.clone(), c)).collect::<Vec<_>>()
                        }
                    }}
                </section>
                <aside class="ms-overview">
                    <header><span class="ms-kicker">"DELIVERY HEALTH"</span><h3>"Release overview"</h3><p>"Live totals from every milestone category."</p></header>
                    {move || {
                        let cats = m.milestones.get();
                        let total = cats.iter().map(|category| category.milestones.len()).sum::<usize>();
                        let done = cats.iter().flat_map(|category| category.milestones.iter()).filter(|milestone| milestone.done).count();
                        let linked = cats.iter().flat_map(|category| category.milestones.iter()).map(|milestone| milestone.task_count).sum::<i64>();
                        let pct = if total == 0 { 0.0 } else { done as f64 / total as f64 * 100.0 };
                        view! {
                            <div class="ms-health"><div class="ms-health-donut" style=format!("--ms-health:{pct:.1}%")><strong>{format!("{pct:.0}%")}</strong><span>"complete"</span></div><div><strong>{format!("{done} of {total}")}</strong><span>"milestones delivered"</span></div></div>
                            <div class="ms-overview-grid"><article><span>"PHASES"</span><strong>{cats.len()}</strong></article><article><span>"CARD LINKS"</span><strong>{linked}</strong></article></div>
                            <div class="ms-overview-note"><span>"NEXT STEP"</span><strong>{if total == 0 { "Create the first milestone" } else if done == total { "Plan the next release" } else { "Complete the active delivery phase" }}</strong><p>"Use linked cards to keep progress grounded in real work."</p></div>
                        }
                    }}
                </aside>
            </div>
        </main>
    }
}

async fn add_category_flow(m: AppModel, name: String) {
    match crate::ipc::add_milestone_category(name).await {
        Ok(_) => set_status(m, "Category added"),
        Err(e) => set_status(m, format!("could not add category: {e}")),
    }
    let _ = refresh(m).await;
}

async fn rename_category_flow(m: AppModel, id: i64) {
    match prompt("Rename category:") {
        Some(name) if !name.trim().is_empty() => {
            match crate::ipc::rename_milestone_category(id, name.trim().to_string(), None).await {
                Ok(()) => set_status(m, "Category renamed"),
                Err(e) => set_status(m, format!("could not rename category: {e}")),
            }
        }
        _ => return,
    }
    let _ = refresh(m).await;
}

async fn remove_category_flow(m: AppModel, id: i64) {
    match crate::ipc::remove_milestone_category(id).await {
        Ok(()) => set_status(m, "Category deleted"),
        Err(e) => set_status(m, format!("could not delete category: {e}")),
    }
    let _ = refresh(m).await;
}

/// `YYYY-MM-DD…` UTC ISO → short local label like `Aug 3` ("…" when unparseable).
fn due_short(iso: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(iso));
    if f64::is_nan(d.get_time()) {
        iso.chars().take(10).collect()
    } else {
        format!("{} {}", MONTHS[d.get_month() as usize], d.get_date())
    }
}

fn CategoryBlock(m: AppModel, cat: &MilestoneCategory) -> AnyView {
    let cid = cat.id;
    let name_display = cat.name.clone();
    let category_color = if cat.has_color { cat.color.clone().unwrap_or_else(|| "#69d5e7".into()) } else { "#69d5e7".into() };
    let block_style = format!("--ms-color:{category_color};");
    let glyph = name_display.chars().next().unwrap_or('M').to_uppercase().to_string();
    let new_ms_text = RwSignal::<String>::new(String::new());

    view! {
        <section class="ms-cat" style=block_style>
            <header class="ms-cat-head">
                <span class="ms-cat-icon">{glyph}</span>
                <div><strong>{name_display}</strong><small>{format!("{} milestones", cat.milestones.len())}</small></div>
                <div class="ms-actions">
                    <button class="icon-btn" title="Rename category" on:click=move |_| {
                        let m2 = m.clone();
                        leptos::task::spawn_local(async move { rename_category_flow(m2, cid).await });
                    }>{ "✎" }</button>
                    <button class="icon-btn danger" title="Delete category" on:click=move |_| {
                        if confirm("Delete this category and all its milestones?") {
                            let m2 = m.clone();
                            leptos::task::spawn_local(async move { remove_category_flow(m2, cid).await });
                        }
                    }>{ "🗑" }</button>
                </div>
            </header>

            <div class="ms-rows">
                {cat.milestones.iter().map(|ms| MilestoneRow(m.clone(), ms)).collect::<Vec<_>>()}
            </div>

            <footer class="ms-add">
                <input
                    class="text"
                    placeholder="+ Add a milestone…"
                    prop:value=move || new_ms_text.get()
                    on:input=move |ev| new_ms_text.set(event_target_value(&ev))
                    on:keydown=move |ev| {
                        if ev.key() == "Enter" {
                            let m2 = m.clone();
                            let name = new_ms_text.get().trim().to_string();
                            if !name.is_empty() {
                                new_ms_text.set(String::new());
                                leptos::task::spawn_local(async move { add_milestone_flow(m2, cid, name).await });
                            }
                        }
                    }
                />
                <button class="btn quiet" type="button" title="Add milestone" on:click=move |_| {
                        let m2 = m.clone();
                        let name = new_ms_text.get().trim().to_string();
                        if !name.is_empty() {
                            new_ms_text.set(String::new());
                            leptos::task::spawn_local(async move { add_milestone_flow(m2, cid, name).await });
                        }
                    }>+</button>
            </footer>
        </section>
    }
    .into_any()
}

async fn add_milestone_flow(m: AppModel, category_id: i64, name: String) {
    match crate::ipc::add_milestone(category_id, name).await {
        Ok(_) => set_status(m, "Milestone added"),
        Err(e) => set_status(m, format!("could not add milestone: {e}")),
    }
    let _ = refresh(m).await;
}

fn MilestoneRow(m: AppModel, ms: &Milestone) -> AnyView {
    let id = ms.id;
    let name_display = ms.name.clone();
    let done = ms.done;
    let ms_copy = (*ms).clone();
    let done_pct = if ms.task_count > 0 {
        (ms.done_task_count as f64 / ms.task_count as f64 * 100.0).round()
    } else {
        0.0
    };

    view! {
        <div class=if done { "ms-row done" } else { "ms-row" }.to_string()>
            <input
                type="checkbox"
                title="Toggle done"
                prop:checked=done
                on:click=move |_| {
                    let m2 = m.clone();
                    leptos::task::spawn_local(async move { toggle_milestone_flow(m2, id).await });
                }
            />
            <span class="ms-name">{name_display}</span>
            { if ms.has_due_date && ms.due_datetime.is_some() {
                let label = due_short(ms.due_datetime.as_deref().unwrap_or_default());
                view! { <span class="badge due">{label}</span> }.into_any()
            } else {
                view! { <span></span> }.into_any()
            }}
            <div class="ms-progress"><i style=format!("width:{done_pct}%")></i></div>
            <span class="count">{format!("{}/{}", ms.done_task_count, ms.task_count)}</span>
            <div class="ms-actions">
                <button class="icon-btn" title="Rename milestone" on:click=move |_| {
                        let m2 = m.clone();
                        let value = ms_copy.clone();
                        leptos::task::spawn_local(async move { rename_milestone_flow(m2, value).await });
                    }>{ "✎" }</button>
                <button class="icon-btn danger" title="Delete milestone" on:click=move |_| {
                        if confirm("Delete this milestone?") {
                            let m2 = m.clone();
                            leptos::task::spawn_local(async move { remove_milestone_flow(m2, id).await });
                        }
                    }>{ "🗑" }</button>
            </div>
        </div>
    }
    .into_any()
}

async fn toggle_milestone_flow(m: AppModel, id: i64) {
    match crate::ipc::toggle_milestone_done(id).await {
        Ok(_) => set_status(m, "Milestone updated"),
        Err(e) => set_status(m, format!("could not update milestone: {e}")),
    }
    let _ = refresh(m).await;
}

async fn rename_milestone_flow(m: AppModel, mut ms: Milestone) {
    match prompt("Rename milestone:") {
        Some(name) if !name.trim().is_empty() => {
            ms.name = name.trim().to_string();
            match crate::ipc::save_milestone(&ms).await {
                Ok(()) => set_status(m, "Milestone renamed"),
                Err(e) => set_status(m, format!("could not rename milestone: {e}")),
            }
        }
        _ => return,
    }
    let _ = refresh(m).await;
}

async fn remove_milestone_flow(m: AppModel, id: i64) {
    match crate::ipc::remove_milestone(id).await {
        Ok(()) => set_status(m, "Milestone deleted"),
        Err(e) => set_status(m, format!("could not delete milestone: {e}")),
    }
    let _ = refresh(m).await;
}

