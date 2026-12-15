//! Milestones area (parity with Unity's `UR_TkMilestonesPanel`): milestone
//! categories, each holding milestones with their linked-card progress. The data
//! is workspace-wide and lives on `AppModel::milestones`; every mutation flows
//! through the IPC commands and then refetches the list.
//!
//! All name entry and destructive confirmation happens in in-app modals
//! (`MsDialog`) instead of native prompt/confirm dialogs, matching the rest of
//! the app. Overdue milestones are highlighted and fully-linked ones offer a
//! one-click "mark done" affordance (delivery health).

use leptos::prelude::*;
use lucide_leptos::{Check, ChevronRight, CircleCheck, Download, Flag, LayoutTemplate, Plus, Trash2, TriangleAlert, X};
use serde::Deserialize;
use taskitty_model::{Milestone, MilestoneCategory, TemplateCategory};

use crate::app::{event_target_value, set_status, AppModel};

// --- Default milestone templates -------------------------------------------------
// Embedded at compile time (same pattern as the blog intro post) so both the
// desktop webview and a plain browser build can import them without any network
// round trip. Source files: frontend/res/templates/milestones/*.json.

#[derive(Deserialize)]
struct TemplateFile {
    #[allow(dead_code)]
    id: String,
    name: String,
    #[serde(default)]
    description: Option<String>,
    milestone_categories: Vec<TemplateCategory>,
}

const MILESTONE_TEMPLATES: [&str; 12] = [
    include_str!("../res/templates/milestones/ai-project.json"),
    include_str!("../res/templates/milestones/api-backend.json"),
    include_str!("../res/templates/milestones/content-project.json"),
    include_str!("../res/templates/milestones/desktop-app.json"),
    include_str!("../res/templates/milestones/general.json"),
    include_str!("../res/templates/milestones/hardware-iot.json"),
    include_str!("../res/templates/milestones/marketing-campaign.json"),
    include_str!("../res/templates/milestones/mobile-app.json"),
    include_str!("../res/templates/milestones/research-project.json"),
    include_str!("../res/templates/milestones/video-game.json"),
    include_str!("../res/templates/milestones/web-app.json"),
    include_str!("../res/templates/milestones/website.json"),
];

/// Parses every embedded template once; malformed entries are skipped.
fn parsed_templates() -> Vec<TemplateFile> {
    MILESTONE_TEMPLATES
        .iter()
        .filter_map(|json| serde_json::from_str::<TemplateFile>(json).ok())
        .collect()
}

// --- In-app dialogs (replace native prompt/confirm) -------------------------------

/// The single modal state of the milestones area. `None` = no dialog open.
#[derive(Clone)]
enum MsDialog {
    /// (category id, current name for prefill)
    RenameCategory(i64, String),
    RenameMilestone(Milestone),
    DeleteCategory(i64, String),
    DeleteMilestone(i64, String),
    ImportTemplate,
}

async fn refresh(m: AppModel) {
    match crate::ipc::list_milestones().await {
        Ok(v) => m.milestones.set(v),
        Err(e) => set_status(m, format!("failed to load milestones: {e}")),
    }
}

/// True when the ISO-8601 due date is in the past (UTC comparison via Date).
fn is_overdue(due_iso: Option<&str>) -> bool {
    let Some(iso) = due_iso else { return false };
    let t = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(iso)).get_time();
    !f64::is_nan(t) && t < js_sys::Date::now()
}

/// Main area to the right of the sidebar (milestones tab).
pub fn MilestonesArea(m: AppModel) -> impl IntoView {
    let new_cat = RwSignal::<String>::new(String::new());
    let dialog = RwSignal::<Option<MsDialog>>::new(None);
    // Tasks completed elsewhere (board, API, MCP) may have completed a milestone
    // since the last load: show the current state whenever the view opens.
    leptos::task::spawn_local(async move { refresh(m).await });

    view! {
        <main class="board ms">
            <header class="ms-head view-header vh-roomy">
                <div>
                    <span class="ms-kicker">"DELIVERY MAP"</span>
                    <h2>Milestones</h2>
                    <p>Track what you are shipping and when.</p>
                </div>
                <div class="vh-tools ms-tools" role="toolbar" aria-label="Milestone tools">
                    <button class="btn quiet tb-btn tb-ovf" type="button" title="Import a default milestone template" aria-label="Import defaults" on:click=move |_| {
                            dialog.set(Some(MsDialog::ImportTemplate));
                        }><Download size=15 /><span class="tb-label">"Import defaults…"</span></button>
                    <span class="tb-sep tb-ovf" aria-hidden="true"></span>
                    <input
                        class="text"
                        placeholder="Category name…"
                        prop:value=move || new_cat.get()
                        on:input=move |ev| new_cat.set(event_target_value(&ev))
                    />
                    <button class="btn primary tb-btn" type="button" title="Add category" aria-label="Add category" on:click=move |_| {
                            let m2 = m.clone();
                            let name = new_cat.get().trim().to_string();
                            if name.is_empty() {
                                return;
                            }
                            new_cat.set(String::new());
                            leptos::task::spawn_local(async move { add_category_flow(m2, name).await });
                        }><Plus size=15 /><span class="tb-label">"Add category"</span></button>
                    {crate::header_tools::more_menu(view! {
                        {crate::header_tools::menu_item(view! { <Download size=16 /> }.into_any(), "Import defaults", "Start from a milestone template", "tb-ovf-item", None,
                            move |_| dialog.set(Some(MsDialog::ImportTemplate)))}
                    }.into_any(), false)}
                </div>
            </header>

            <div class="ms-layout">
                <section class="ms-track">
                    {move || {
                        let cats = m.milestones.get();
                        if cats.is_empty() {
                            vec![view! { <div class="ms-empty"><strong>"No milestone categories yet"</strong><p class="muted">"Add a delivery phase above to start mapping your release."</p></div> }.into_any()]
                        } else {
                            cats.iter().map(|c| CategoryBlock(m.clone(), c, dialog)).collect::<Vec<_>>()
                        }
                    }}
                </section>
                {crate::app::dock_sidebar(m, move || view! {
                <aside class="ms-overview">
                    <header><span class="ms-kicker">"DELIVERY HEALTH"</span><h3>"Release overview"</h3><p>"Live totals from every milestone category."</p></header>
                    {move || {
                        let cats = m.milestones.get();
                        let total = cats.iter().map(|category| category.milestones.len()).sum::<usize>();
                        let done = cats.iter().flat_map(|category| category.milestones.iter()).filter(|milestone| milestone.done).count();
                        let linked = cats.iter().flat_map(|category| category.milestones.iter()).map(|milestone| milestone.task_count).sum::<i64>();
                        let overdue = cats.iter().flat_map(|category| category.milestones.iter()).filter(|milestone| !milestone.done && milestone.has_due_date && is_overdue(milestone.due_datetime.as_deref())).count();

                        let pct = if total == 0 { 0.0 } else { done as f64 / total as f64 * 100.0 };
                        let overdue_cls = if overdue > 0 { "warn" } else { "" };
                        let next_step = if overdue > 0 { format!("{} milestone(s) past due", overdue) } else if total == 0 { "Create the first milestone".to_string() } else if done == total { "Plan the next release".to_string() } else { "Complete the active delivery phase".to_string() };
                        view! {
                            <div class="ms-health"><div class="ms-health-donut" style=format!("--ms-health:{pct:.1}%")><strong>{format!("{pct:.0}%")}</strong><span>"complete"</span></div><div><strong>{format!("{done} of {total}")}</strong><span>"milestones delivered"</span></div></div>
                            <div class="ms-overview-grid"><article><span>"PHASES"</span><strong>{cats.len()}</strong></article><article><span>"CARD LINKS"</span><strong>{linked}</strong></article><article class=overdue_cls><span>"OVERDUE"</span><strong>{overdue}</strong></article></div>
                            <div class="ms-overview-note"><span>"NEXT STEP"</span><strong>{next_step}</strong><p>"Use linked cards to keep progress grounded in real work."</p></div>
                        }
                    }}
                </aside>
                }.into_any())}
            </div>

            {move || match dialog.get() {
                Some(d) => MsDialogView(m.clone(), d, dialog).into_any(),
                None => view! {}.into_any(),
            }}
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

async fn rename_category_flow(m: AppModel, id: i64, name: String) {
    match crate::ipc::rename_milestone_category(id, name.trim().to_string(), None).await {
        Ok(()) => set_status(m, "Category renamed"),
        Err(e) => set_status(m, format!("could not rename category: {e}")),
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
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let d = js_sys::Date::new(&wasm_bindgen::JsValue::from_str(iso));
    if f64::is_nan(d.get_time()) {
        iso.chars().take(10).collect()
    } else {
        format!("{} {}", MONTHS[d.get_month() as usize], d.get_date())
    }
}

fn CategoryBlock(
    m: AppModel,
    cat: &MilestoneCategory,
    dialog: RwSignal<Option<MsDialog>>,
) -> AnyView {
    let cid = cat.id;
    let name_display = cat.name.clone();
    let category_color = if cat.has_color {
        cat.color.clone().unwrap_or_else(|| "#69d5e7".into())
    } else {
        "#69d5e7".into()
    };
    let block_style = format!("--ms-color:{category_color};");
    let glyph = name_display
        .chars()
        .next()
        .unwrap_or('M')
        .to_uppercase()
        .to_string();
    let rename_prefill = cat.name.clone();
    let new_ms_text = RwSignal::<String>::new(String::new());

    view! {
        <section class="ms-cat" style=block_style>
            <header class="ms-cat-head">
                <span class="ms-cat-icon">{glyph}</span>
                <div><strong>{name_display}</strong><small>{format!("{} milestones", cat.milestones.len())}</small></div>
                <div class="ms-actions">
                    <button class="icon-btn" title="Rename category" on:click=move |_| {
                        dialog.set(Some(MsDialog::RenameCategory(cid, rename_prefill.clone())));
                    }><lucide_leptos::Pencil size=14 /></button>
                    <button class="icon-btn danger" title="Delete category" on:click=move |_| {
                        dialog.set(Some(MsDialog::DeleteCategory(cid, "Delete this category and all its milestones?".to_string())));
                    }><lucide_leptos::Trash2 size=14 /></button>
                </div>
            </header>

            <div class="ms-rows">
                {cat.milestones.iter().map(|ms| MilestoneRow(m.clone(), ms, dialog)).collect::<Vec<_>>()}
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

fn MilestoneRow(m: AppModel, ms: &Milestone, dialog: RwSignal<Option<MsDialog>>) -> AnyView {
    let id = ms.id;
    let name_display = ms.name.clone();
    let done = ms.done;
    let overdue = !done && is_overdue(ms.due_datetime.as_deref());
    // All linked cards are complete but the milestone itself is not yet marked done.
    let all_done = !done && ms.task_count > 0 && ms.done_task_count == ms.task_count;
    let ms_copy = (*ms).clone();
    let row_cls = format!(
        "ms-row{}{}",
        if done { " done" } else { "" },
        if overdue { " overdue" } else { "" }
    );
    let due_badge_cls = format!("badge due{}", if overdue { " overdue" } else { "" });
    let done_pct = if ms.task_count > 0 {
        (ms.done_task_count as f64 / ms.task_count as f64 * 100.0).round()
    } else {
        0.0
    };

    view! {
        <div class=row_cls>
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
            {if done {
                view! { <span class="ms-done-badge" title="Every linked task is done or the milestone was marked done"><CircleCheck size=12 />"Done"</span> }.into_any()
            } else if all_done {
                view! { <span class="ms-ready-badge" title="All linked tasks are done"><CircleCheck size=12 />"All tasks done"</span> }.into_any()
            } else { view! {}.into_any() }}
            { if ms.has_due_date && ms.due_datetime.is_some() {
                let label = due_short(ms.due_datetime.as_deref().unwrap_or_default());
                view! { <span class=due_badge_cls>{label}</span> }.into_any()
            } else {
                view! { <span></span> }.into_any()
            }}
            <div class="ms-progress"><i style=format!("width:{done_pct}%")></i></div>
            <span class="count">{format!("{}/{}", ms.done_task_count, ms.task_count)}</span>
            <div class="ms-actions">
                {if all_done { view! { <button class="icon-btn complete" title="All linked cards are complete — mark milestone done" on:click=move |_| {
                        let m2 = m.clone();
                        leptos::task::spawn_local(async move { toggle_milestone_flow(m2, id).await });
                    }>{ "✓" }</button> }.into_any() } else { view! {}.into_any() }}

                <button class="icon-btn" title="Rename milestone" on:click=move |_| {
                        dialog.set(Some(MsDialog::RenameMilestone(ms_copy.clone())));
                    }><lucide_leptos::Pencil size=14 /></button>
                <button class="icon-btn danger" title="Delete milestone" on:click=move |_| {
                        dialog.set(Some(MsDialog::DeleteMilestone(id, "Delete this milestone?".to_string())));
                    }><lucide_leptos::Trash2 size=14 /></button>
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

async fn rename_milestone_flow(m: AppModel, mut ms: Milestone, name: String) {
    ms.name = name.trim().to_string();
    match crate::ipc::save_milestone(&ms).await {
        Ok(()) => set_status(m, "Milestone renamed"),
        Err(e) => set_status(m, format!("could not rename milestone: {e}")),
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

// --- In-app modal views (replace native prompt/confirm dialogs) -------------------

/// The single in-app modal of the milestones area: rename input, delete
/// confirmation, or the default-template picker. Rendered inside a shared
/// `.modal-backdrop` like the rest of the app's overlays.
fn MsDialogView(m: AppModel, d: MsDialog, dialog: RwSignal<Option<MsDialog>>) -> AnyView {
    match d {
        MsDialog::RenameCategory(id, current) => {
            rename_dialog(dialog, "Rename category", current, move |name| {
                let m2 = m.clone();
                leptos::task::spawn_local(async move { rename_category_flow(m2, id, name).await });
            })
        }
        MsDialog::RenameMilestone(ms) => {
            rename_dialog(dialog, "Rename milestone", ms.name.clone(), move |name| {
                let m2 = m.clone();
                let value = ms.clone();
                leptos::task::spawn_local(
                    async move { rename_milestone_flow(m2, value, name).await },
                );
            })
        }
        MsDialog::DeleteCategory(id, message) => {
            confirm_dialog(dialog, "Delete category", &message, move || {
                let m2 = m.clone();
                leptos::task::spawn_local(async move { remove_category_flow(m2, id).await });
            })
        }
        MsDialog::DeleteMilestone(id, message) => {
            confirm_dialog(dialog, "Delete milestone", &message, move || {
                let m2 = m.clone();
                leptos::task::spawn_local(async move { remove_milestone_flow(m2, id).await });
            })
        }
        MsDialog::ImportTemplate => import_template_dialog(m, dialog),
    }
}

/// Shared rename modal: prefilled text input; Enter or Save commits.
fn rename_dialog(
    dialog: RwSignal<Option<MsDialog>>,
    title: &str,
    initial: String,
    on_save: impl FnOnce(String) + 'static,
) -> AnyView {
    let text = RwSignal::<String>::new(initial);
    // The save callback is shared between the Enter-key handler and the Save button.
    let save_cell = std::rc::Rc::new(std::cell::RefCell::new(Some(on_save)));
    let save_key = save_cell.clone();
    let save_btn = save_cell.clone();

    view! {
        <div class="modal-backdrop" on:click=move |_| dialog.set(None)>
            <section class="ms-dialog" role="dialog" aria-label=title.to_string() on:click=move |ev| ev.stop_propagation()>
                <header class="ms-dialog-head">
                    <h3><Flag size=17 />{title.to_string()}</h3>
                    <button class="modal-close" type="button" title="Close" aria-label="Close" on:click=move |_| dialog.set(None)><X size=16 /></button>
                </header>
                <label class="ms-dialog-body field">
                <span>"Name"</span>
                <input
                    class="text"
                    placeholder="Name…"
                    prop:value=move || text.get()
                    on:input=move |ev| text.set(event_target_value(&ev))
                    on:keydown=move |ev| {
                        if ev.key() == "Enter" {
                            let name = text.get().trim().to_string();
                            if !name.is_empty() {
                                dialog.set(None);
                                if let Some(f) = save_key.borrow_mut().take() { f(name); }
                            }
                        }
                    }
                />
                </label>
                <footer class="ms-dialog-foot">
                    <button class="btn quiet" type="button" on:click=move |_| dialog.set(None)>{"Cancel"}</button>
                    <button class="btn primary" type="button" prop:disabled=move || text.get().trim().is_empty() on:click=move |_| {
                            let name = text.get().trim().to_string();
                            if name.is_empty() { return; }
                            dialog.set(None);
                            if let Some(f) = save_btn.borrow_mut().take() { f(name); }
                        }><Check size=14 />{"Save"}</button>
                </footer>
            </section>
        </div>
    }
    .into_any()
}

/// Shared confirmation modal for destructive actions.
fn confirm_dialog(
    dialog: RwSignal<Option<MsDialog>>,
    title: &str,
    message: &str,
    on_confirm: impl FnOnce() + 'static,
) -> AnyView {
    // Event handlers are `FnMut`, so the one-shot callback is shared via a cell.
    let confirm_cell = std::rc::Rc::new(std::cell::RefCell::new(Some(on_confirm)));
    view! {
        <div class="modal-backdrop" on:click=move |_| dialog.set(None)>
            <section class="ms-dialog ms-dialog-confirm" role="alertdialog" aria-label=title.to_string() on:click=move |ev| ev.stop_propagation()>
                <header class="ms-dialog-head">
                    <h3><TriangleAlert size=17 />{title.to_string()}</h3>
                    <button class="modal-close" type="button" title="Close" aria-label="Close" on:click=move |_| dialog.set(None)><X size=16 /></button>
                </header>
                <p class="ms-dialog-body">{message.to_string()}</p>
                <footer class="ms-dialog-foot">
                    <button class="btn quiet" type="button" on:click=move |_| dialog.set(None)>{"Cancel"}</button>
                    <button class="btn danger" type="button" on:click=move |_| {
                            dialog.set(None);
                            if let Some(f) = confirm_cell.borrow_mut().take() { f(); }
                        }><Trash2 size=14 />{"Delete"}</button>
                </footer>
            </section>
        </div>
    }
    .into_any()
}

/// Picker for the embedded default-milestone templates.
fn import_template_dialog(m: AppModel, dialog: RwSignal<Option<MsDialog>>) -> AnyView {
    let templates = parsed_templates();
    view! {
        <div class="modal-backdrop" on:click=move |_| dialog.set(None)>
            <section class="ms-dialog ms-dialog-wide" role="dialog" aria-label="Import default milestones" on:click=move |ev| ev.stop_propagation()>
                <header class="ms-dialog-head">
                    <div>
                        <h3><LayoutTemplate size=17 />"Import default milestones"</h3>
                        <p>"Pick a starter. Its categories and milestones are added to this workspace."</p>
                    </div>
                    <button class="modal-close" type="button" title="Close" aria-label="Close" on:click=move |_| dialog.set(None)><X size=16 /></button>
                </header>
                // The list scrolls inside the dialog; the head stays put.
                <div class="ms-dialog-body ms-template-list">
                    {templates.iter().map(|t| import_template_row(m.clone(), t, dialog)).collect_view()}
                </div>
            </section>
        </div>
    }
    .into_any()
}

fn import_template_row(
    m: AppModel,
    t: &TemplateFile,
    dialog: RwSignal<Option<MsDialog>>,
) -> AnyView {
    let cats = t.milestone_categories.clone();
    view! {
        <button class="ms-template-row" type="button" on:click=move |_| {
                dialog.set(None);
                let m2 = m.clone();
                let value = cats.clone();
                leptos::task::spawn_local(async move { import_template_flow(m2, value).await });
            }>
            <span class="ms-template-copy">
                <strong>{t.name.clone()}</strong>
                <span class="muted">{t.description.clone().unwrap_or_default()}</span>
            </span>
            <span class="ms-template-count">{format!("{} categories", cats.len())}</span>
            <ChevronRight size=16 />
        </button>
    }
    .into_any()
}

async fn import_template_flow(m: AppModel, cats: Vec<TemplateCategory>) {
    match crate::ipc::import_milestones(cats).await {
        Ok(n) => set_status(m, format!("Imported {} milestones from template", n)),
        Err(e) => set_status(m, format!("could not import milestone template: {e}")),
    }
    let _ = refresh(m).await;
}
