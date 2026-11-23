//! Taskitty frontend entry point (Leptos, client-side only).
//!
//! Trunk compiles this crate to wasm; `mount_to_body` renders [`app::App`]
//! into the page once the bundle loads. All data comes from the Tauri backend
//! through [`ipc`] — there is no other source of truth.

mod agent_context;
mod app;
mod automation;
mod backend;
mod blog;
mod board;
mod calendar;
mod canvas_math;
mod comments;
mod connections;
mod editor;
mod flowchart;
mod header_tools;
pub mod ipc;
mod markdown;
mod milestones;
mod mindmap;
mod notes;
mod outlook;
mod reference_picker;
mod report;
mod tk_preview;
mod workspace;
mod workspace_switcher;

use leptos::prelude::*;

fn main() {
    console_error_panic_hook::set_once();
    // App-lifetime UI state must be created before mounting so it has no
    // reactive owner and survives view rebuilds/unmounts.
    workspace::init_collapsed_groups();
    mount_to_body(|| view! { <app::App /> });
}
