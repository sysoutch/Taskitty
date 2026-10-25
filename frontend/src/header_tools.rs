//! Shared view-header toolbar behaviour: compact buttons, the overflow "More"
//! menu and the `<details>` tool popovers every top-level view header uses.
//!
//! The responsive part is pure CSS (see `style/scss/base/_view-header.scss`):
//! each `.view-header` is an inline-size container, and as it narrows
//! `.tb-label` texts collapse to icons, `.tb-full` labels swap to `.tb-short`,
//! `.vh-meta` stat chips drop out, and `.tb-ovf` controls hide while their
//! `.tb-ovf-item` twins appear inside the header's More menu.
//!
//! This module only adds what CSS cannot: one popover open per header,
//! keeping an opened popover inside the visible window, and closing popovers
//! on an outside click or Escape.

use leptos::prelude::*;
use lucide_leptos::Ellipsis;
use wasm_bindgen::{closure::Closure, JsCast};

/// Selector for an open tool popover in any view header.
const OPEN_TOOLS: &str = ".view-header details.tb-tool[open]";

/// Closes every open header tool popover (More menus, board tools, exports).
pub fn close_tool_popovers() {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    if let Ok(open) = doc.query_selector_all(OPEN_TOOLS) {
        for i in 0..open.length() {
            if let Some(el) = open.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) {
                let _ = el.remove_attribute("open");
            }
        }
    }
}

/// Opens the header tool popover matching `selector` (its summary may be
/// hidden in the compact layout, which is how More-menu items reach it).
pub fn open_tool(selector: &str) {
    if let Some(Ok(Some(el))) = web_sys::window()
        .and_then(|w| w.document())
        .map(|d| d.query_selector(selector))
    {
        let _ = el.set_attribute("open", "");
    }
}

/// Installs the app-wide outside-click and Escape handling for header tool
/// popovers. Called once at startup; the listeners live as long as the page.
pub fn install_dismiss_handlers() {
    let _ = window_event_listener(leptos::ev::pointerdown, |ev| {
        let inside = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.closest(OPEN_TOOLS).ok().flatten())
            .is_some();
        if !inside {
            close_tool_popovers();
        }
    });
    let _ = window_event_listener(leptos::ev::keydown, |ev| {
        if ev.key() == "Escape" {
            close_tool_popovers();
        }
    });
}

/// `on:toggle` handler for every `details.tb-tool`: an opened popover closes
/// its sibling tools and is nudged back inside the visible window. The shared
/// `name` attribute already makes them exclusive in current WebViews; this
/// keeps older engines in line too.
pub fn tool_toggled(ev: web_sys::Event) {
    let Some(details) = ev.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else {
        return;
    };
    if !details.has_attribute("open") {
        return;
    }
    if let Some(Ok(others)) = details
        .closest(".view-header")
        .ok()
        .flatten()
        .map(|header| header.query_selector_all("details.tb-tool[open]"))
    {
        for i in 0..others.length() {
            if let Some(other) = others.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) {
                if other != details {
                    let _ = other.remove_attribute("open");
                }
            }
        }
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let frame_window = window.clone();
    let frame = Closure::once(move |_ts: f64| {
        let Ok(Some(popover)) = details.query_selector(":scope > .tb-pop") else {
            return;
        };
        let Ok(html) = popover.dyn_into::<web_sys::HtmlElement>() else {
            return;
        };
        let style = html.style();
        let _ = style.remove_property("transform");
        let rect = html.get_bounding_client_rect();
        // The visible width, not innerWidth: below the app's minimum width the
        // layout is wider than the window and innerWidth reports the layout.
        let viewport_width = frame_window
            .document()
            .and_then(|d| d.document_element())
            .map(|el| f64::from(el.client_width()))
            .unwrap_or(0.0);
        let shift = if rect.left() < 8.0 {
            8.0 - rect.left()
        } else if rect.right() > viewport_width - 8.0 {
            (viewport_width - 8.0 - rect.right()).max(8.0 - rect.left())
        } else {
            0.0
        };
        if shift != 0.0 {
            let _ = style.set_property("transform", &format!("translateX({shift:.0}px)"));
        }
    });
    let _ = window.request_animation_frame(frame.as_ref().unchecked_ref());
    frame.forget();
}

/// The header overflow menu. `items` are [`menu_item`]s; mark the ones that
/// mirror a compact-hidden toolbar control with `tb-ovf-item` so they only
/// appear once that control has moved into the menu. `always` keeps the More
/// button visible at every width (for menus with permanent entries).
pub fn more_menu(items: AnyView, always: bool) -> AnyView {
    view! {
        <details class="tb-tool tb-more" class:tb-more-always=always name="vh-tools" on:toggle=tool_toggled>
            <summary class="btn quiet tb-btn" title="More actions" aria-label="More actions"><Ellipsis size=17 /></summary>
            <div class="tb-pop tb-menu" role="menu">{items}</div>
        </details>
    }
    .into_any()
}

/// One More-menu row: icon, label with a muted hint, optional trailing view
/// (e.g. a check mark). Activating it closes the menu first.
pub fn menu_item(
    icon: AnyView,
    label: &'static str,
    hint: &'static str,
    class: &'static str,
    trailing: Option<AnyView>,
    on_activate: impl Fn(web_sys::MouseEvent) + 'static,
) -> AnyView {
    view! {
        <button class=format!("tb-menu-item {class}") type="button" role="menuitem"
            on:click=move |ev| { close_tool_popovers(); on_activate(ev); }>
            <span class="tb-menu-icon">{icon}</span>
            <span class="tb-menu-copy"><strong>{label}</strong><small>{hint}</small></span>
            {trailing}
        </button>
    }
    .into_any()
}
