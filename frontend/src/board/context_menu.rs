//! Board and list surface context menus (open, anchor, clamp to the viewport).

use super::*;

/// Opens the stable app-root surface context menu for a board or list column (task 6), anchored at the cursor. Board and list options used to be inline `<details>` in the header/column; they now render outside every keyed subtree, driven by [`AppModel::surface_context_menu`]. Exactly one context surface is visible: peers are swept before this opens, and a previously open surface overlay of its own is deliberately NOT swept so a Some→Some state change patches it in place instead of desyncing model/DOM.
///
/// Editable descendants deliberately keep the platform context menu. A board
/// or list owns the surrounding canvas, but an input, textarea, select, or
/// contenteditable descendant owns selection, spelling, paste, and clipboard
/// operations; opening Taskitty options there would be both surprising and
/// destructive to normal text editing.
pub fn open_surface_context_menu(
    m: AppModel,
    menu: crate::app::SurfaceContextMenu,
    ev: &web_sys::MouseEvent,
) {
    if context_target_is_editable(ev) {
        return;
    }
    ev.prevent_default();
    // Close any other open <details> context menu so exactly one is visible at a time (same rule as before). The surface overlay itself is excluded from the sweep and closed through model state below.
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        if let Ok(open) = document.query_selector_all(
            "details.dismiss-on-outside[open]:not(.task-context):not(.surface-context)",
        ) {
            for index in 0..open.length() {
                if let Some(el) = open
                    .item(index)
                    .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
                {
                    let _ = el.remove_attribute("open");
                }
            }
        }
    }
    // The card overlay is a model-driven sibling: close it through state so its DOM node unmounts cleanly.
    crate::app::close_task_context(m);
    m.surface_context_menu.set(Some(menu));
    let x = ev.client_x();
    let y = ev.client_y();
    // The overlay commits with this signal set (Leptos flushes before the next frame), so a rAF clamp finds it — same bottom-edge re-anchoring every other context menu gets.
    if let Some(window) = web_sys::window() {
        let frame_window = window.clone();
        let frame = Closure::once(move |_ts: f64| {
            let Some(document) = frame_window.document() else {
                return;
            };
            if let Ok(Some(menu)) = document.query_selector(".surface-context-overlay") {
                clamp_context_menu_to_viewport(&menu, x as f64, y as f64);
            }
        });
        let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
        frame.forget();
    }
    // A descendant handler already opened the right menu for this gesture (e.g. a list column's own contextmenu). Letting the event keep bubbling would run an ancestor handler whose peer sweep closes the menu in the same millisecond it was opened.
    ev.stop_propagation();
}

/// Returns true for an editable element or a descendant of one. `closest`
/// covers rich-text children as well as ordinary input/textarea targets.
pub(super) fn context_target_is_editable(ev: &web_sys::MouseEvent) -> bool {
    ev.target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .and_then(|element| {
            element
                .closest("input, textarea, select, [contenteditable], [role='textbox']")
                .ok()
                .flatten()
        })
        .is_some()
}

/// The context popover is `position:fixed` and anchored to the cursor through CSS custom
/// properties. Right-clicking near the viewport's bottom edge would let a tall menu (e.g. one
/// carrying the task color section) extend past it, leaving its lower items unreachable. After
/// layout on the next frame — once the popover has its final height — re-anchor it upward so its
/// bottom edge stays 8px above the viewport's bottom edge.
pub(super) fn clamp_context_menu_to_viewport(menu: &web_sys::Element, x: f64, y: f64) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let menu = menu.clone();
    // A once-closure that consumes itself when invoked.
    let frame_window = window.clone();
    let frame = Closure::once(move |_ts: f64| {
        let Ok(Some(popover)) = menu.query_selector(".context-popover") else {
            return;
        };
        // The popover is a plain `<div>`; HtmlElement carries the geometry accessors we need.
        let Ok(html) = popover.dyn_into::<web_sys::HtmlElement>() else {
            return;
        };
        let height = html.get_bounding_client_rect().height();
        let viewport_height = frame_window
            .inner_height()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        if height <= 0.0 || viewport_height <= 16.0 {
            return;
        }
        let max_top = (viewport_height - height - 8.0).max(8.0);
        if y > max_top {
            let _ = menu.set_attribute(
                "style",
                &format!("--context-x:{x}px;--context-y:{max_top:.1}px"),
            );
        }
    });
    let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
    frame.forget();
}

/// Opens the stable app-root card context menu for this task (task 148). The menu renders
/// outside the keyed card subtree, so lazy list refetches/evictions that replace card DOM
/// nodes can no longer detach an open menu mid-interaction. Position is anchored to the
/// cursor via `--context-x/--context-y` like every other context menu; only one task menu
/// is ever open — a new call replaces the previous state and patches it in place.
pub fn open_task_context_menu(m: AppModel, task: Task, list_id: i64, ev: &web_sys::MouseEvent) {
    // Close board/list menus (DOM details). A previously open card overlay is deliberately
    // NOT swept here: its `open` attribute must stay intact so the Some→Some state change
    // patches it in place instead of desyncing model and DOM. The surface overlay is a
    // model-driven sibling too, so it closes through state below rather than an attribute sweep.
    if let Some(document) = web_sys::window().and_then(|window| window.document()) {
        if let Ok(open) = document.query_selector_all(
            "details.dismiss-on-outside[open]:not(.task-context):not(.surface-context)",
        ) {
            for index in 0..open.length() {
                if let Some(el) = open
                    .item(index)
                    .and_then(|node| node.dyn_into::<web_sys::Element>().ok())
                {
                    let _ = el.remove_attribute("open");
                }
            }
        }
    }
    crate::app::close_surface_context(m);
    let x = ev.client_x();
    let y = ev.client_y();
    m.task_context_menu.set(Some(crate::app::TaskContextMenu {
        task,
        list_id,
        x: x as f64,
        y: y as f64,
    }));
    // The overlay commits with this signal set (Leptos flushes before the next frame), so a
    // rAF clamp finds it — same bottom-edge re-anchoring every other context menu gets.
    if let Some(window) = web_sys::window() {
        let frame_window = window.clone();
        let frame = Closure::once(move |_ts: f64| {
            let Some(document) = frame_window.document() else {
                return;
            };
            if let Ok(Some(menu)) = document.query_selector(".task-context-overlay") {
                clamp_context_menu_to_viewport(&menu, x as f64, y as f64);
            }
        });
        let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
        frame.forget();
    }
}
