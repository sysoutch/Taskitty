//! Taskitty `#tk:` reference tokens, shared by the Leptos renderer (links in
//! card text) and the backend graph builder (task-to-task reference edges), so
//! both read references exactly the same way.

/// A `#tk:` reference token found in text (see [`find_tk_ref`]).
pub enum TkToken<'a> {
    Board(i64),
    List(i64),
    Task(i64),
    /// Workspace display name, path or stable alias, exactly as written.
    Workspace(&'a str),
    /// Workspace group key: the stable alias (preferred) or a legacy numeric id
    /// from cards written before aliases existed.
    WorkspaceGroup(String),
    /// Resolved view key (see [`resolve_view`]); validated at parse time.
    View(String),
}

/// Resolves a `#tk:view:` reference to `(view_key, display_label)`.
/// Views are a closed set mirroring the app rail's tabs; accepted names are
/// lowercase without separators plus common aliases (singular forms and
/// hyphen/underscore spellings of the rail labels). Matching is
/// case-insensitive; unknown names resolve to nothing and stay plain text.
pub fn resolve_view(ref_: &str) -> Option<(&'static str, &'static str)> {
    let norm: String = ref_
        .chars()
        .filter(|c| !matches!(*c, '-' | '_'))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match norm.as_str() {
        "boards" => Some(("boards", "Boards")),
        "board" => Some(("board", "Boards")),
        "calendar" => Some(("calendar", "Calendar")),
        "milestones" | "milestone" => Some(("milestones", "Milestones")),
        "mindmap" => Some(("mindmap", "Mind map")),
        "flowchart" => Some(("flowchart", "Flow Chart")),
        "report" | "progressreport" => Some(("report", "Progress report")),
        "outlook" | "projectoutlook" => Some(("outlook", "Project Outlook")),
        "notes" | "note" => Some(("notes", "Notes")),
        "blog" | "blogposts" => Some(("blog", "Blog posts")),
        "workspaces" | "workspace" => Some(("workspaces", "Workspaces")),
        "connections" | "connection" | "graph" => Some(("connections", "Connections")),
        _ => None,
    }
}

/// Finds the first Taskitty reference token in `text`: `#tk:board:<id>`,
/// `#tk:list:<id>` and `#tk:task:<id>` take a positive integer id;
/// `#tk:view:<name>` names one of the app's main views (a run of word
/// characters plus `-`/`_`, resolved against the closed view set — unknown
/// names are not tokens); `#tk:workspacegroup:<key>` takes a stable alias (a run of word characters,
/// `-` and `_`) or a numeric id; `#tk:workspace:<ref>` takes a display
/// name, database path or stable alias (a run of word characters plus the path
/// separators `\ / : . -`). Returns the byte range plus the parsed token. The
/// prefix and kind are matched case-insensitively; for numeric kinds the digit
/// run must end at a non-alphanumeric boundary so `#tk:task:15x` is not read as
/// task 15, and zero or overflowing ids do not match.
pub fn find_tk_ref<'a>(text: &'a str) -> Option<(usize, usize, TkToken<'a>)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'#'
            || !text
                .get(i + 1..i + 4)
                .map_or(false, |p| p.eq_ignore_ascii_case("tk:"))
        {
            i += 1;
            continue;
        }
        let kind_start = i + 4;
        let mut j = kind_start;
        while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
            j += 1;
        }
        if j == kind_start || j >= bytes.len() || bytes[j] != b':' {
            i += 1;
            continue;
        }
        let kind = text[kind_start..j].to_ascii_lowercase();
        j += 1; // skip ':'
        match kind.as_str() {
            "board" | "list" | "task" => {
                let digits_start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j == digits_start || (j < bytes.len() && bytes[j].is_ascii_alphanumeric()) {
                    i += 1;
                    continue;
                }
                let id = match text[digits_start..j].parse::<i64>() {
                    Ok(v) if v > 0 => v,
                    _ => {
                        i += 1;
                        continue;
                    }
                };
                return Some((
                    i,
                    j,
                    match kind.as_str() {
                        "board" => TkToken::Board(id),
                        "list" => TkToken::List(id),
                        _ => TkToken::Task(id),
                    },
                ));
            }
            // Group refs use the stable alias (or a legacy numeric id): a run of
            // word characters plus `-`/`_`, so `#tk:workspacegroup:unity-assets` is
            // one token. Trailing sentence punctuation is trimmed like workspace refs.
            "workspacegroup" => {
                let ref_start = j;
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b'_'))
                {
                    j += 1;
                }
                while j > ref_start && matches!(bytes[j - 1], b'.' | b',') {
                    j -= 1;
                }
                if j == ref_start {
                    i += 1;
                    continue;
                }
                return Some((
                    i,
                    j,
                    TkToken::WorkspaceGroup(text[ref_start..j].to_string()),
                ));
            }
            // View refs name one of the app's main views: a run of word characters
            // plus `-`/`_`, resolved against the closed view set. Unknown names are
            // not tokens at all (views never load asynchronously), so they stay
            // plain text and scanning continues past them.
            "view" => {
                let ref_start = j;
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'-' | b'_'))
                {
                    j += 1;
                }
                // Trim trailing sentence punctuation so "see #tk:view:calendar."
                // still links Calendar.
                while j > ref_start && matches!(bytes[j - 1], b'.' | b',') {
                    j -= 1;
                }
                if j == ref_start {
                    i += 1;
                    continue;
                }
                let key = match resolve_view(&text[ref_start..j]) {
                    Some((key, _)) => key.to_string(),
                    None => {
                        i += 1;
                        continue;
                    }
                };
                return Some((i, j, TkToken::View(key)));
            }
            "workspace" => {
                let ref_start = j;
                let mut end = ref_start;
                for (idx, ch) in text[ref_start..].char_indices() {
                    if is_workspace_ref_char(ch) {
                        // `idx` is relative to the slice — convert back to an absolute byte index.
                        end = ref_start + idx + ch.len_utf8();
                    } else {
                        break;
                    }
                }
                // Trim trailing sentence punctuation so "see #tk:workspace:Foo."
                // still links Foo (file names cannot end in '.' or ',').
                while end > ref_start && matches!(text.as_bytes()[end - 1], b'.' | b',') {
                    end -= 1;
                }
                if end == ref_start {
                    i += 1;
                    continue;
                }
                return Some((i, end, TkToken::Workspace(&text[ref_start..end])));
            }
            _ => {
                i += 1;
                continue;
            }
        }
    }
    None
}

/// Characters allowed in a `#tk:workspace:` reference: word characters plus the
/// separators paths use (`\ / : . -`). Whitespace ends the run, so multi-word
/// names are not addressable by name — use the stable alias or the path form instead.
fn is_workspace_ref_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | '\\' | '/' | ':')
}

/// Every task id referenced as `#tk:task:<id>` in `text`, in first-seen order
/// without duplicates. Uses [`find_tk_ref`], so it agrees with the renderer.
pub fn task_refs(text: &str) -> Vec<i64> {
    let mut ids = Vec::new();
    let mut rest = text;
    while let Some((_, end, token)) = find_tk_ref(rest) {
        if let TkToken::Task(id) = token {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        rest = &rest[end..];
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_refs_collects_unique_ids() {
        assert_eq!(task_refs("see #tk:task:3, #tk:task:15x #TK:TASK:7 and #tk:task:3"), vec![3, 7]);
    }

    #[test]
    fn task_refs_ignores_other_kinds_and_zero() {
        assert_eq!(task_refs("#tk:board:2 #tk:list:4 #tk:task:0 #tk:view:calendar"), Vec::<i64>::new());
    }

    #[test]
    fn resolve_view_connections() {
        assert_eq!(resolve_view("Connections"), Some(("connections", "Connections")));
        assert_eq!(resolve_view("graph"), Some(("connections", "Connections")));
    }

    #[test]
    fn find_tk_ref_reports_range_and_kind() {
        let (start, end, token) = find_tk_ref("x #tk:task:12.").unwrap();
        assert_eq!((start, end), (2, 13));
        assert!(matches!(token, TkToken::Task(12)));
    }
}
