//! Ctrl+G "Go to": jump by board/list/task/comment id.

use super::*;

// ---------------------------------------------------------------------------
// Ctrl+G "Go to": jump by board/list/task/comment id (Task 181)
// ---------------------------------------------------------------------------

/// Target of a Go-to query (Ctrl+G / Cmd+G).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoToTarget {
    Board(i64),
    List(i64),
    Task(i64),
    Comment(i64),
}

pub(super) fn digits_only(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Reads a browser deep link without treating arbitrary URL text as a command.
/// Both `/task=262` and the conventional `?task=262` form are accepted.
pub(super) fn browser_deep_link_task_id() -> Option<i64> {
    let location = web_sys::window()?.location();
    let path = location.pathname().ok()?;
    let raw = path
        .strip_prefix("/task=")
        .map(str::to_owned)
        .or_else(|| location.search().ok()?.strip_prefix("?task=").map(str::to_owned))?;
    if !digits_only(&raw) { return None; }
    raw.parse::<i64>().ok().filter(|id| *id > 0)
}

/// Parses the raw text of a Go-to input into a target. Accepted forms (case-
/// insensitive): `board 3`, `list 6` (`column 6`), `task 181` (`card 181`),
/// `comment 42`; in-card reference syntax `#tk:board:3` / `#tk:list:6` /
/// `#tk:task:153`; and a bare number, which is treated as a task id.
pub fn parse_go_to(raw: &str) -> Option<GoToTarget> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }

    // In-card reference syntax (#tk:<kind>:<id>, mirroring the markdown tokens).
    if let Some(rest) = text.strip_prefix('#') {
        let lower = rest.to_ascii_lowercase();
        if let Some(body) = lower.strip_prefix("tk:") {
            for kind in ["board", "list", "task"] {
                if let Some(num) = body.strip_prefix(kind).and_then(|s| s.strip_prefix(':')) {
                    if digits_only(num) {
                        return match (kind, num.parse::<i64>()) {
                            ("board", Ok(id)) => Some(GoToTarget::Board(id)),
                            ("list", Ok(id)) => Some(GoToTarget::List(id)),
                            ("task", Ok(id)) => Some(GoToTarget::Task(id)),
                            _ => None,
                        };
                    }
                }
            }
        }
        return None; // starts with '#' but is not a #tk: reference → invalid
    }

    let mut parts = text.split_whitespace();
    match (parts.next(), parts.next()) {
        (Some(word), Some(id)) if digits_only(id) => {
            let id: i64 = id.parse().ok()?;
            Some(match word.to_ascii_lowercase().as_str() {
                "board" | "boards" => GoToTarget::Board(id),
                "list" | "lists" | "column" => GoToTarget::List(id),
                "task" | "tasks" | "card" | "cards" => GoToTarget::Task(id),
                "comment" | "comments" => GoToTarget::Comment(id),
                _ => return None,
            })
        }
        (Some(word), None) if digits_only(word) => {
            Some(GoToTarget::Task(word.parse::<i64>().ok()?))
        }
        _ => None,
    }
}

/// Navigates to a Go-to target: board/list/task reuse the `#tk:` reference path;
/// comment resolves its owning card, opens the focused comments surface and
/// scrolls the target row into view with a brief flash.
pub async fn go_to_target(m: AppModel, target: GoToTarget) {
    match target {
        GoToTarget::Board(id) => navigate_tk_ref(m, TkRef::Board(id)).await,
        GoToTarget::List(id) => navigate_tk_ref(m, TkRef::List(id)).await,
        GoToTarget::Task(id) => navigate_tk_ref(m, TkRef::Task(id)).await,
        GoToTarget::Comment(id) => {
            let task_id = match crate::ipc::task_for_comment(id).await {
                Ok(task_id) => task_id,
                Err(e) => {
                    set_status(m, format!("comment #{id}: {e}"));
                    return;
                }
            };
            ensure_detail(m, task_id).await;
            let Some(task) = find_resident_or_cached(m, task_id) else {
                set_status(m, format!("Task #{task_id} not found"));
                return;
            };
            if let Ok(board_id) = find_board_for_list(m.clone(), task.list_id).await {
                center_on_list_in_board(m, board_id, task.list_id);
            }
            m.comments_task_id.set(Some(task_id));
            wait_then_flash_comment(id, 40);
        }
    }
}

/// Retries [`flash_comment_row`] on a timer — the comments surface (or its
/// task's details) may still be mounting right after open.
pub(super) fn wait_then_flash_comment(comment_id: i64, attempts_left: u32) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(move || {
        if !flash_comment_row(comment_id) && attempts_left > 1 {
            wait_then_flash_comment(comment_id, attempts_left - 1);
        }
    });
    let _ =
        window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), 120);
}

/// Centers the target row in the open comments list and gives it a brief accent
/// flash. Returns false while the row is not mounted yet — callers retry on a
/// timer. Mirrors [`crate::board::center_on_list`] for the scroll math.
pub(super) fn flash_comment_row(comment_id: i64) -> bool {
    let selector = format!(".comments-list article[data-comment-id=\"{comment_id}\"]");
    let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.query_selector(&selector).ok().flatten())
    else {
        return false;
    };
    if let Some(scroller) = el
        .closest(".comments-list")
        .ok()
        .flatten()
        .and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok())
    {
        // The row's position in the scroller's content coordinates, minus a
        // shift that centers it. Browsers clamp `scrollTop` to the max value.
        let el_rect = el.get_bounding_client_rect();
        let vp_rect = scroller.get_bounding_client_rect();
        let current_top = scroller.scroll_top() as f64;
        let content_top = current_top + (el_rect.top() - vp_rect.top());
        let center_shift =
            (((scroller.client_height() / 2) as f64) - el_rect.height() / 2.0).max(0.0);
        scroller.set_scroll_top((content_top - center_shift).max(0.0) as i32);
    }
    // web-sys generates the variadic IDL `add(...)`/`remove(...)` as taking an Array.
    let _ = el
        .class_list()
        .add(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(
            "tk-flash",
        )));
    // Drop the class after the animation so a repeat flash can retrigger.
    if let Some(window) = web_sys::window() {
        let clear = Closure::once_into_js(move || {
            let _ = el
                .class_list()
                .remove(&js_sys::Array::of1(&wasm_bindgen::JsValue::from_str(
                    "tk-flash",
                )));
        });
        let _ = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(clear.unchecked_ref(), 1250);
    }
    true
}

/// Ctrl+G "Go to" dialog: jump by board/list/task/comment id. Rendered at the
/// app root so it floats above every view; Escape closes it through the shared
/// transient-surface cleanup, and clicking the backdrop dismisses it too.
pub fn GoToOverlay(m: AppModel) -> impl IntoView {
    view! {
        {move || if m.go_to_open.get() {
            view! {
                <div class="go-to-overlay" on:click=move |_| m.go_to_open.set(false)>
                    <div class="go-to-dialog" role="dialog" aria-label="Go to" on:click=move |ev| ev.stop_propagation()>
                        <input
                            class="go-to-input"
                            type="text"
                            placeholder="board 3 · list 6 · task 181 · comment 42"
                            prop:value=move || m.go_to_query.get()
                            on:input=move |ev| m.go_to_query.set(crate::app::event_target_value(&ev))
                            on:keydown=move |ev| {
                                if ev.key() != "Enter" { return; }
                                let query = m.go_to_query.get();
                                match parse_go_to(&query) {
                                    Some(target) => {
                                        m.go_to_open.set(false);
                                        m.go_to_query.set(String::new());
                                        leptos::task::spawn_local(async move { go_to_target(m, target).await });
                                    }
                                    None => set_status(m, "Go to: use board/list/task/comment + id (or a bare task id)"),
                                }
                            }
                        />
                        <div class="go-to-hints">
                            <code>{"board 3"}</code>
                            <code>{"list 6"}</code>
                            <code>{"task 181"}</code>
                            <code>{"comment 42"}</code>
                            <span class="muted">{"bare number = task · Enter to go · Esc to close"}</span>
                        </div>
                    </div>
                </div>
            }.into_any()
        } else { view! {}.into_any() }}
    }
}

#[cfg(test)]
pub(super) mod go_to_tests {
    use super::*;

    #[test]
    fn parses_keyword_forms() {
        assert_eq!(parse_go_to("board 3"), Some(GoToTarget::Board(3)));
        assert_eq!(parse_go_to("BOARD 3"), Some(GoToTarget::Board(3)));
        assert_eq!(parse_go_to("list 6"), Some(GoToTarget::List(6)));
        assert_eq!(parse_go_to("column 6"), Some(GoToTarget::List(6)));
        assert_eq!(parse_go_to("task 181"), Some(GoToTarget::Task(181)));
        assert_eq!(parse_go_to("card 181"), Some(GoToTarget::Task(181)));
        assert_eq!(parse_go_to("comment 42"), Some(GoToTarget::Comment(42)));
    }

    #[test]
    fn bare_number_is_a_task() {
        assert_eq!(parse_go_to("181"), Some(GoToTarget::Task(181)));
        assert_eq!(parse_go_to("  181  "), Some(GoToTarget::Task(181)));
    }

    #[test]
    fn parses_in_card_ref_syntax() {
        assert_eq!(parse_go_to("#tk:board:3"), Some(GoToTarget::Board(3)));
        assert_eq!(parse_go_to("#TK:List:6"), Some(GoToTarget::List(6)));
        assert_eq!(parse_go_to("#tk:task:153"), Some(GoToTarget::Task(153)));
    }

    #[test]
    fn rejects_invalid_input() {
        assert_eq!(parse_go_to(""), None);
        assert_eq!(parse_go_to("   "), None);
        assert_eq!(parse_go_to("board"), None);
        assert_eq!(parse_go_to("board x"), None);
        assert_eq!(parse_go_to("project 2"), None);
        assert_eq!(parse_go_to("#tk:task:15x"), None);
        assert_eq!(parse_go_to("#tk:comment:4"), None); // comments are not #tk: refs
        assert_eq!(parse_go_to("#tk:task-153"), None); // legacy hyphen form is not supported
        assert_eq!(parse_go_to("#nope"), None);
    }
}
