//! Safe CommonMark rendering for generated reports and task card content.

use std::collections::HashMap;

use pulldown_cmark::{html, Event, Options, Parser, Tag, TagEnd};

/// Extensions used for task titles/descriptions: GFM tables, strikethrough,
/// task lists and blockquote tags. Smart punctuation is deliberately left off
/// so card text keeps its literal characters. (A fn, not a const: bitflags'
/// `BitOr` impl is not `const_fn`.)
fn rich_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_SUPERSCRIPT
        | Options::ENABLE_SUBSCRIPT
}

/// Renders task titles/descriptions with full CommonMark + GFM formatting and
/// **sanitised** raw-HTML passthrough: allowlisted tags (links, emphasis,
/// images with http(s) sources, …) survive, everything else — scripts, event
/// handlers, `javascript:` URLs, iframes — is stripped or escaped. Block-level
/// output (paragraphs, lists, code blocks).
pub fn render_rich(source: &str) -> String {
    render_with(source, false, &TkNames::empty())
}

/// Like [`render_rich`] but resolves `#tk:` reference tokens against `names`,
/// so anchors show the referenced item's display name instead of the raw token.
pub fn render_rich_named(source: &str, names: &TkNames) -> String {
    render_with(source, false, names)
}

/// Like [`render_rich`] but without paragraph/heading wrappers and with line
/// breaks collapsed to spaces — for single-line surfaces such as card titles.
pub fn render_rich_inline(source: &str) -> String {
    render_with(source, true, &TkNames::empty())
}

/// Like [`render_rich_inline`] but resolves `#tk:` reference tokens against
/// `names` (display names instead of raw token text).
pub fn render_rich_inline_named(source: &str, names: &TkNames) -> String {
    render_with(source, true, names)
}

/// One registered workspace for `#tk:workspace:` resolution (registry order).
#[derive(Clone, Default)]
pub struct WorkspaceName {
    /// Display label (file name without extension).
    pub name: String,
    /// Absolute database path.
    pub path: String,
    /// Stable reference alias; empty when the registry predates aliases.
    pub alias: String,
}

/// Display-name lookup table for `#tk:` reference tokens. Callers snapshot it
/// from loaded app data at render time (see [`crate::app::tk_names`]); anything
/// absent falls back to the raw token text — except workspace refs, which need
/// a registry hit and stay plain text when unresolvable.
#[derive(Clone, Default)]
pub struct TkNames {
    /// Board id → board name.
    pub boards: HashMap<i64, String>,
    /// Board id → picker context (when board detail is loaded).
    pub board_previews: HashMap<i64, String>,
    /// List id → list name.
    pub lists: HashMap<i64, String>,
    /// List id → owning board context.
    pub list_previews: HashMap<i64, String>,
    /// Task id → task title.
    pub tasks: HashMap<i64, String>,
    /// Task id → owning board/list context.
    pub task_previews: HashMap<i64, String>,
    /// Registered workspaces in registry order.
    pub workspaces: Vec<WorkspaceName>,
    /// Workspace group id → group name (legacy numeric refs from before aliases).
    pub groups: HashMap<i64, String>,
    /// Workspace group alias (lowercase) → group name.
    pub group_aliases: HashMap<String, String>,
    /// Member id → member name; `@name` tokens that resolve here render as mention links.
    pub members: HashMap<i64, String>,
}

impl TkNames {
    /// No names known — every token renders as its raw text.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Known member names for `@mention` resolution, as `(lowercase name, id)`
    /// pairs; blank names are skipped so they can never match.
    pub fn mention_targets(&self) -> Vec<(String, i64)> {
        self.members
            .iter()
            .filter(|(_, n)| !n.trim().is_empty())
            .map(|(id, n)| (n.to_lowercase(), *id))
            .collect()
    }
}

/// Store resolved mentions as stable Taskitty tokens while keeping the editor human-readable.
pub fn encode_mentions(text: &str, names: &TkNames) -> String {
    convert_mentions(text, names, true)
}

/// Show persisted user tokens as @names in editable fields.
pub fn display_mentions(text: &str, names: &TkNames) -> String {
    convert_mentions(text, names, false)
}

fn convert_mentions(text: &str, names: &TkNames, encode: bool) -> String {
    let targets = names.mention_targets();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((start, end, id)) = if encode {
        find_mention(rest, &targets)
    } else {
        find_user_ref(rest, &targets)
    } {
        out.push_str(&rest[..start]);
        if let Some(name) = names.members.get(&id) {
            if encode {
                out.push_str("#tk:user:");
            } else {
                out.push('@');
            }
            out.push_str(name);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// A `#tk:` reference token found in text (see [`find_tk_ref`]).
enum TkToken<'a> {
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
        _ => None,
    }
}

/// Converts Markdown to display HTML while treating input HTML as plain text.
/// Report text includes card titles, so escaping first is essential: a title
/// must never be able to inject script or markup into the WebView.
pub fn render(source: &str) -> String {
    let escaped = source
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut output = String::new();
    html::push_html(&mut output, Parser::new_ext(&escaped, Options::all()));
    output
}

fn render_with(source: &str, inline: bool, names: &TkNames) -> String {
    let mut out = String::new();
    // Raw HTML inside an `HtmlBlock` arrives line by line; buffer it so a tag
    // split across lines is sanitised as one fragment.
    let mut html_block: Option<String> = None;
    // Image state: keep the destination while collecting, or suppress inner
    // text entirely when the URL was rejected (alt is dropped for simplicity).
    enum Img {
        None,
        Keep(String),
        Skip,
    }
    let mut img = Img::None;
    // Inside a drop-content tag (script/style/…) across fragments: its body is
    // suppressed until the matching close tag arrives in a later fragment.
    let mut dropped_html: Option<String> = None;
    // Open anchors (Markdown links and sanitised raw `<a>`): bare URLs are only
    // auto-linked outside them, so a link label never nests a second anchor.
    let mut anchor_depth: usize = 0;

    // Merged text events keep a bare URL (or token) in one piece even where
    // the parser split it at a potential emphasis delimiter such as `_`.
    for event in pulldown_cmark::TextMergeStream::new(Parser::new_ext(source, rich_options())) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph if !inline => out.push_str("<p>"),
                Tag::Heading { level, .. } if !inline => {
                    out.push_str(&format!("<h{}>", level as u8))
                }
                Tag::BlockQuote(_) => out.push_str("<blockquote>"),
                Tag::CodeBlock(kind) => {
                    out.push_str("<pre><code");
                    if let pulldown_cmark::CodeBlockKind::Fenced(info) = &kind {
                        if !info.is_empty() {
                            out.push_str(&format!(" class=\"language{}\"", escape_html(info)));
                        }
                    }
                    out.push('>');
                }
                Tag::HtmlBlock => html_block = Some(String::new()),
                Tag::List(start) => match start {
                    Some(n) if n != 1 => out.push_str(&format!("<ol start=\"{n}\">")),
                    _ => out.push_str(if start.is_some() { "<ol>" } else { "<ul>" }),
                },
                Tag::Item => out.push_str("<li>"),
                Tag::Table(_) => out.push_str("<table>"),
                Tag::TableHead => out.push_str("<thead><tr>"),
                Tag::TableRow => out.push_str("<tr>"),
                Tag::TableCell => out.push_str("<td>"),
                Tag::Emphasis => out.push_str("<em>"),
                Tag::Strong => out.push_str("<strong>"),
                Tag::Strikethrough => out.push_str("<del>"),
                Tag::Superscript => out.push_str("<sup>"),
                Tag::Subscript => out.push_str("<sub>"),
                Tag::Link { dest_url, .. } => {
                    anchor_depth += 1;
                    match safe_web_url(&dest_url) {
                        Some(url) => out.push_str(&format!(
                            "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">",
                            escape_html(&url)
                        )),
                        None => {} // unsafe destination: render the label as plain text
                    }
                }
                Tag::Image { dest_url, .. } => match safe_web_url(&dest_url) {
                    Some(url) => img = Img::Keep(escape_html(&url)),
                    None => img = Img::Skip,
                },
                _ => {} // footnotes / metadata blocks are not enabled
            },
            Event::End(end) => match end {
                TagEnd::Paragraph if !inline => out.push_str("</p>"),
                TagEnd::Heading(level) if !inline => out.push_str(&format!("</h{}>", level as u8)),
                TagEnd::BlockQuote(_) => out.push_str("</blockquote>"),
                TagEnd::CodeBlock => out.push_str("</code></pre>"),
                TagEnd::HtmlBlock => {
                    if let Some(raw) = html_block.take() {
                        let clean = sanitize_with_state(&raw, &mut dropped_html);
                        if !clean.trim().is_empty() {
                            out.push_str(&clean);
                        }
                    }
                }
                TagEnd::List(ordered) => out.push_str(if ordered { "</ol>" } else { "</ul>" }),
                TagEnd::Item => out.push_str("</li>"),
                TagEnd::Table => out.push_str("</table>"),
                TagEnd::TableHead => out.push_str("</thead><tbody>"),
                TagEnd::TableRow => out.push_str("</tr>"),
                TagEnd::TableCell => out.push_str("</td>"),
                TagEnd::Emphasis => out.push_str("</em>"),
                TagEnd::Strong => out.push_str("</strong>"),
                TagEnd::Strikethrough => out.push_str("</del>"),
                TagEnd::Superscript => out.push_str("</sup>"),
                TagEnd::Subscript => out.push_str("</sub>"),
                TagEnd::Link => {
                    anchor_depth = anchor_depth.saturating_sub(1);
                    out.push_str("</a>");
                }
                TagEnd::Image => match std::mem::replace(&mut img, Img::None) {
                    Img::Keep(src) => out.push_str(&format!("<img src=\"{src}\" alt=\"\" />")),
                    _ => {}
                },
                _ => {}
            },
            Event::Text(text) => {
                // Image inner text is not rendered; text inside a dropped
                // container (script/style/…) is suppressed entirely.
                if dropped_html.is_none() && matches!(&img, Img::None) {
                    push_text(&mut out, &text, inline, names, anchor_depth == 0);
                }
            }
            Event::Code(code) => {
                if dropped_html.is_some() {
                    // code inside a dropped container is suppressed too
                } else {
                    out.push_str("<code>");
                    escape_html_into(&code, &mut out);
                    out.push_str("</code>");
                }
            }
            Event::Html(raw) | Event::InlineHtml(raw) => match &mut html_block {
                Some(buf) => buf.push_str(&raw), // flushed at TagEnd::HtmlBlock
                None => {
                    let clean = sanitize_with_state(&raw, &mut dropped_html);
                    anchor_depth = (anchor_depth + clean.matches("<a ").count() + clean.matches("<a>").count())
                        .saturating_sub(clean.matches("</a>").count());
                    if !clean.trim().is_empty() {
                        out.push_str(&clean);
                    }
                }
            },
            Event::SoftBreak => {
                if inline {
                    out.push(' ');
                } else {
                    out.push('\n');
                }
            }
            Event::HardBreak => out.push_str("<br />"),
            Event::Rule => out.push_str("<hr />"),
            Event::TaskListMarker(done) => out.push_str(&format!(
                "<input type=\"checkbox\" disabled{}",
                if done { " checked" } else { "" }
            )),
            _ => {} // math / footnotes are not enabled for task text
        }
    }
    out
}

/// Pushes plain text: escaped, with newlines collapsed to spaces in inline mode.
fn push_plain(out: &mut String, text: &str, inline: bool) {
    if !inline {
        escape_html_into(text, out);
        return;
    }
    // Inline surface (card titles): collapse newlines so the title stays one line.
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
        } else {
            escape_char(ch, out);
        }
    }
}

/// Pushes text while turning Taskitty reference tokens (`#tk:board:<id>`,
/// `#tk:list:<id>`, `#tk:task:<id>`, `#tk:workspacegroup:<alias>` and
/// `#tk:workspace:<name-or-path>`) into clickable anchors, and `@member`
/// mentions (resolved against [`TkNames::members`]) into `.tk-mention` spans.
/// When a token resolves against `names` the anchor shows the referenced item's
/// display name; numeric refs that do not resolve keep the raw token as label
/// (clicking surfaces "not found"), while workspace refs without a registry hit
/// stay plain text. The host surface (card title, editor preview) intercepts
/// clicks on `.tk-ref` / `.tk-mention` to navigate; everything else is escaped
/// exactly like plain text.
fn push_text(out: &mut String, text: &str, inline: bool, names: &TkNames, autolink: bool) {
    let mentions = names.mention_targets();
    let mut rest = text;
    loop {
        let tk = find_tk_ref(rest);
        let men = earliest_mention(find_mention(rest, &mentions), find_user_ref(rest, &mentions));
        // Tokens cannot overlap (distinct leading characters), so the earliest
        // start wins; a tie goes to the tk-ref.
        let mention_first = match (tk.as_ref().map(|t| t.0), men.as_ref().map(|m| m.0)) {
            (Some(a), Some(b)) => a > b,
            (None, Some(_)) => true,
            _ => false,
        };
        if mention_first {
            let (start, end, id) = men.unwrap();
            push_linked(out, &rest[..start], inline, autolink);
            // The anchor shows the canonical member name; unknown ids cannot
            // happen (the token only exists when a member matched).
            let label = names.members.get(&id).cloned().unwrap_or_default();
            out.push_str(&format!(
                "<span class=\"tk-mention\" data-member-id=\"{}\">{}</span>",
                id,
                escape_html(&format!("@{}", label))
            ));
            rest = &rest[end..];
        } else if let Some((start, end, token)) = tk {
            push_linked(out, &rest[..start], inline, autolink);
            match token {
            TkToken::Board(id) => {
                push_id_ref(out, "board", id, names.boards.get(&id), &rest[start..end])
            }
            TkToken::List(id) => {
                push_id_ref(out, "list", id, names.lists.get(&id), &rest[start..end])
            }
            TkToken::Task(id) => {
                push_id_ref(out, "task", id, names.tasks.get(&id), &rest[start..end])
            }
            TkToken::WorkspaceGroup(key) => {
                // Alias first (unique by construction), then a legacy numeric id.
                let label = names
                    .group_aliases
                    .get(&key.to_lowercase())
                    .or_else(|| key.parse::<i64>().ok().and_then(|id| names.groups.get(&id)));
                let text = label
                    .map(|s| escape_html(s))
                    .unwrap_or_else(|| escape_html(&rest[start..end]));
                out.push_str(&format!(
                    "<a class=\"tk-ref\" data-tk-kind=\"workspacegroup\" data-tk-id=\"{}\">{}</a>",
                    escape_html(&key),
                    text
                ));
            }
            TkToken::View(key) => {
                // Views are a closed set, so the key is always resolvable; the
                // anchor shows the rail's display label for that view.
                let (_, label) = resolve_view(&key).unwrap();
                out.push_str(&format!(
                    "<a class=\"tk-ref\" data-tk-kind=\"view\" data-tk-view=\"{}\">{}</a>",
                    key,
                    escape_html(label)
                ));
            }
            TkToken::Workspace(ref_) => match resolve_workspace(names, ref_) {
                Some((name, path)) => out.push_str(&format!(
                    "<a class=\"tk-ref\" data-tk-kind=\"workspace\" data-tk-path=\"{}\">{}</a>",
                    escape_html(&path),
                    escape_html(&name)
                )),
                // No registry hit (unknown name/path, ambiguous stem, or no
                // workspace list loaded): keep the raw token as plain text.
                None => push_plain(out, &rest[start..end], inline),
            },
        }
            rest = &rest[end..];
        } else {
            break;
        }
    }
    push_linked(out, rest, inline, autolink);
}

/// Pushes plain text, turning bare `http(s)://` URLs into external links when
/// `autolink` is set. Trailing sentence punctuation (and an unbalanced closing
/// parenthesis) stays outside the link; the URL still passes [`safe_web_url`].
fn push_linked(out: &mut String, text: &str, inline: bool, autolink: bool) {
    if !autolink {
        push_plain(out, text, inline);
        return;
    }
    let mut rest = text;
    while let Some(start) = find_bare_url(rest) {
        let candidate = &rest[start..];
        let mut end = candidate.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`')).unwrap_or(candidate.len());
        loop {
            let url = &candidate[..end];
            let Some(last) = url.chars().last() else { break };
            let unbalanced_paren = last == ')' && url.matches('(').count() < url.matches(')').count();
            if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | ']' | '}') || unbalanced_paren {
                end -= last.len_utf8();
            } else {
                break;
            }
        }
        let url = &candidate[..end];
        push_plain(out, &rest[..start], inline);
        match safe_web_url(url).filter(|_| url.len() > "https://".len()) {
            Some(safe) => {
                out.push_str(&format!("<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">", escape_html(&safe)));
                escape_html_into(url, out);
                out.push_str("</a>");
            }
            None => push_plain(out, url, inline),
        }
        rest = &candidate[end.max(1)..];
    }
    push_plain(out, rest, inline);
}

/// Byte offset of the next `http://` / `https://` that starts a word.
fn find_bare_url(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find("http").map(|p| p + from) {
        let tail = &lower[pos..];
        let word_start = text[..pos].chars().last().is_none_or(|c| !c.is_alphanumeric() && c != '/' && c != '=');
        if word_start && (tail.starts_with("https://") || tail.starts_with("http://")) {
            return Some(pos);
        }
        from = pos + 4;
    }
    None
}

/// Finds the first `@mention` in `text` among `mentions` (lowercase member
/// names with ids). Matching is case-insensitive with word boundaries on both
/// sides — see [`taskitty_model::member::find_mention_range`] for the exact
/// rules. Returns `(start, end, member_id)` of the earliest matching token;
/// when several members could match at the same position (e.g. names "John"
/// and "John Doe"), the longest name wins so `@John Doe` never degrades to a
/// mention of "John".
fn find_mention(
    text: &str,
    mentions: &[(String, i64)],
) -> Option<(usize, usize, i64)> {
    let mut best: Option<(usize, usize, i64)> = None; // (start, end, id)
    for (name, id) in mentions {
        if let Some((s, e)) = taskitty_model::member::find_mention_range(text, name) {
            match &best {
                Some((bs, be, _)) => {
                    // Prefer the earliest start; on a tie prefer the longer span.
                    if s < *bs || (s == *bs && e - s > be - bs) {
                        best = Some((s, e, *id));
                    }
                }
                None => best = Some((s, e, *id)),
            }
        }
    }
    best
}

fn find_user_ref(text: &str, mentions: &[(String, i64)]) -> Option<(usize, usize, i64)> {
    let mut best: Option<(usize, usize, i64)> = None;
    for (name, id) in mentions {
        if let Some((s, e)) = taskitty_model::member::find_user_ref_range(text, name) {
            best = earliest_mention(best, Some((s, e, *id)));
        }
    }
    best
}

fn earliest_mention(
    a: Option<(usize, usize, i64)>,
    b: Option<(usize, usize, i64)>,
) -> Option<(usize, usize, i64)> {
    match (a, b) {
        (Some(left), Some(right)) if right.0 < left.0 || (right.0 == left.0 && right.1 > left.1) => Some(right),
        (Some(left), _) => Some(left),
        (None, right) => right,
    }
}

/// Emits a numeric `#tk:` anchor: the resolved display name when known, else
/// the raw token (unknown ids stay links — clicking surfaces "not found").
fn push_id_ref(out: &mut String, kind: &'static str, id: i64, label: Option<&String>, raw: &str) {
    let text = label
        .map(|l| escape_html(l))
        .unwrap_or_else(|| escape_html(raw));
    out.push_str(&format!(
        "<a class=\"tk-ref\" data-tk-kind=\"{kind}\" data-tk-id=\"{id}\">{text}</a>"
    ));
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
fn find_tk_ref<'a>(text: &'a str) -> Option<(usize, usize, TkToken<'a>)> {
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

/// Resolves a `#tk:workspace:` reference against the registered workspaces: a stable
/// alias match (case-insensitive) wins — aliases are unique by construction and immune
/// to whitespace or duplicate display names — then an exact path match (case-insensitive),
/// then a unique display-name match. Unknown or ambiguous refs resolve to nothing and
/// stay plain text.
fn resolve_workspace(names: &TkNames, ref_: &str) -> Option<(String, String)> {
    if let Some(w) = names
        .workspaces
        .iter()
        .find(|w| !w.alias.is_empty() && w.alias.eq_ignore_ascii_case(ref_))
    {
        return Some((w.name.clone(), w.path.clone()));
    }
    if let Some(w) = names
        .workspaces
        .iter()
        .find(|w| w.path.eq_ignore_ascii_case(ref_))
    {
        return Some((w.name.clone(), w.path.clone()));
    }
    let by_name: Vec<&WorkspaceName> = names
        .workspaces
        .iter()
        .filter(|w| w.name.eq_ignore_ascii_case(ref_))
        .collect();
    match by_name.len() {
        1 => Some((by_name[0].name.clone(), by_name[0].path.clone())),
        _ => None,
    }
}

/// Escapes the five HTML-significant characters.
fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    escape_html_into(value, &mut out);
    out
}

fn escape_html_into(value: &str, out: &mut String) {
    for ch in value.chars() {
        escape_char(ch, out);
    }
}

fn escape_char(ch: char, out: &mut String) {
    match ch {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        _ => out.push(ch),
    }
}

/// Accepts only absolute web URLs (`http://` / `https://`, case-insensitive)
/// without control characters — the schemes a task link may point at.
fn safe_web_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(trimmed.to_string())
}

// ---------------------------------------------------------------------------
// Raw-HTML fragment sanitiser (allowlist)
// ---------------------------------------------------------------------------

/// Elements that may survive raw HTML in task titles/descriptions.
const ALLOWED_TAGS: &[&str] = &[
    "a", "b", "i", "u", "s", "em", "strong", "mark", "code", "span", "br", "sub", "sup", "small",
    "del", "ins", "p", "div", "hr", "img",
];

/// Void elements: legal without a closing tag.
const VOID_TAGS: &[&str] = &["br", "hr", "img"];

/// Elements whose *content* must be dropped as well (script bodies, embedded
/// objects, …) — skipping to the matching close tag keeps their payload out of
/// the output entirely. The state survives across fragments so inline
/// `<script>…</script>` pairs split over events are still suppressed.
const DROP_CONTENT_TAGS: &[&str] = &[
    "script", "style", "iframe", "object", "embed", "noscript", "template", "svg", "math", "form",
    "link", "meta", "base", "frame", "frameset", "head", "body",
];

/// Sanitises one raw-HTML fragment with fresh state (single-shot convenience).
#[cfg(test)]
fn sanitize_html_fragment(raw: &str) -> String {
    let mut dropped = None;
    sanitize_with_state(raw, &mut dropped)
}

/// Stateful variant used by the event walker: `dropped` carries an open
/// drop-content tag between fragments so its body is suppressed until closed.
fn sanitize_with_state(raw: &str, dropped: &mut Option<String>) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;

    // If a previous fragment opened a drop-content container, look for its
    // close tag here and skip everything up to (and including) it.
    if let Some(tag) = dropped.take() {
        let close = format!("</{tag}");
        match find_ignore_case(&chars, 0, &close) {
            Some(pos) => i = skip_tag_end(&chars, pos).unwrap_or(chars.len()),
            None => {
                *dropped = Some(tag); // still inside: emit nothing at all
                return String::new();
            }
        }
    }

    while i < chars.len() {
        if chars[i] != '<' {
            escape_char(chars[i], &mut out);
            i += 1;
            continue;
        }
        match parse_tag(&chars, i) {
            TagParse::Comment | TagParse::Declaration => {
                // Comments / doctypes / processing instructions: drop silently.
                if let Some(end) = skip_to_gt(&chars, i) {
                    i = end;
                } else {
                    break;
                }
            }
            TagParse::Close(name) => {
                if ALLOWED_TAGS.contains(&name.as_str()) && !VOID_TAGS.contains(&name.as_str()) {
                    out.push_str("</");
                    out.push_str(&name);
                    out.push('>');
                }
                i = skip_tag_end(&chars, i).unwrap_or(chars.len());
            }
            TagParse::Open(name, attrs) => {
                if DROP_CONTENT_TAGS.contains(&name.as_str()) {
                    // Drop the element *and* everything up to its close tag.
                    let close = format!("</{name}");
                    match find_ignore_case(&chars, i + 1, &close) {
                        Some(pos) => {
                            i = skip_tag_end(&chars, pos).unwrap_or(chars.len());
                            continue;
                        }
                        None => {
                            *dropped = Some(name); // body continues in later fragments
                            break;
                        }
                    }
                }
                if ALLOWED_TAGS.contains(&name.as_str()) {
                    // Attributes are buffered so an image without a safe http(s)
                    // source can be dropped entirely instead of leaving a bare
                    // `<img>` behind.
                    let mut attrs_out = String::new();
                    if push_filtered_attrs(&name, &attrs, &mut attrs_out) {
                        out.push('<');
                        out.push_str(&name);
                        out.push_str(&attrs_out);
                        out.push('>');
                    }
                }
                i = skip_tag_end(&chars, i).unwrap_or(chars.len());
            }
            TagParse::None => {
                escape_char('<', &mut out);
                i += 1;
            }
        }
    }
    out
}

enum TagParse {
    /// `<` is not the start of a tag — emit it as escaped text.
    None,
    /// `<!-- … -->`.
    Comment,
    /// `<!…>` or `<?…?>` (doctypes / processing instructions).
    Declaration,
    Close(String),
    Open(String, String), // name + raw attribute area
}

/// Parses the tag starting at `chars[i] == '<'`; for open tags also returns
/// the raw attribute area between the name and the closing `>`.
fn parse_tag(chars: &[char], i: usize) -> TagParse {
    if i + 1 >= chars.len() {
        return TagParse::None;
    }
    match chars[i + 1] {
        '!' => {
            let is_comment = chars.get(i + 2) == Some(&'-') && chars.get(i + 3) == Some(&'-');
            if is_comment {
                TagParse::Comment
            } else {
                TagParse::Declaration
            }
        }
        '?' => TagParse::Declaration,
        '/' => match read_name(chars, i + 2) {
            Some(name) if !name.is_empty() => TagParse::Close(name),
            _ => TagParse::None,
        },
        c if c.is_ascii_alphabetic() => {
            let name = read_name(chars, i + 1).unwrap_or_default();
            if name.is_empty() {
                return TagParse::None;
            }
            // The attribute area runs to the first unquoted `>`; an unterminated
            // quote or a missing `>` means this is not a tag we can trust.
            let mut j = i + 1 + name.len();
            while j < chars.len() {
                match chars[j] {
                    '"' | '\'' => match skip_quoted(chars, j) {
                        Some(end) => j = end,
                        None => return TagParse::None,
                    },
                    '>' => break,
                    _ => j += 1,
                }
            }
            if j >= chars.len() {
                return TagParse::None; // no closing `>`: treat as text
            }
            let attrs: String = chars[i + 1 + name.len()..j].iter().collect();
            TagParse::Open(name, attrs)
        }
        _ => TagParse::None,
    }
}

/// Reads an XML-ish name (`[A-Za-z][A-Za-z0-9:-]*`) starting at `start`,
/// lowercased; `None` when the position does not start a name.
fn read_name(chars: &[char], start: usize) -> Option<String> {
    let first = *chars.get(start)?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    let mut end = start + 1;
    while let Some(c) = chars.get(end) {
        if c.is_ascii_alphanumeric() || *c == '-' || *c == ':' {
            end += 1;
        } else {
            break;
        }
    }
    Some(
        chars[start..end]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase(),
    )
}

/// Skips a quoted string starting at `chars[i]` (the opening quote itself);
/// returns the index just past the closing quote.
fn skip_quoted(chars: &[char], i: usize) -> Option<usize> {
    let quote = chars[i];
    let mut j = i + 1;
    while j < chars.len() {
        if chars[j] == quote {
            return Some(j + 1);
        }
        j += 1;
    }
    None
}

/// Index just past the `>` that closes the tag starting at `i` (quote-aware).
fn skip_tag_end(chars: &[char], i: usize) -> Option<usize> {
    let mut j = i + 1;
    while j < chars.len() {
        match chars[j] {
            '"' | '\'' => j = skip_quoted(chars, j)?,
            '>' => return Some(j + 1),
            _ => j += 1,
        }
    }
    None
}

/// First index at/after `from` where the character sequence equals `needle`
/// (case-insensitive); `None` when absent.
fn find_ignore_case(chars: &[char], from: usize, needle: &str) -> Option<usize> {
    let n = needle.chars().count();
    if chars.len() < from + n {
        return None;
    }
    for start in from..=chars.len() - n {
        if chars[start..start + n]
            .iter()
            .collect::<String>()
            .eq_ignore_ascii_case(needle)
        {
            return Some(start);
        }
    }
    None
}

/// Index just past the first `>` at/after `from` (used to skip comments etc.).
fn skip_to_gt(chars: &[char], from: usize) -> Option<usize> {
    for j in from..chars.len() {
        if chars[j] == '>' {
            return Some(j + 1);
        }
    }
    None
}

/// Emits the filtered attribute list for an allowlisted tag into `out`. Only
/// explicit, per-tag attributes survive; everything else (event handlers,
/// `style`, …) is dropped. Returns `false` — writing nothing — when an image
/// has no safe http(s) source, so the element itself can be suppressed.
fn push_filtered_attrs(tag: &str, raw_attrs: &str, out: &mut String) -> bool {
    let attrs = parse_attr_list(raw_attrs);
    match tag {
        "a" => {
            let mut has_href = false;
            for (name, value) in &attrs {
                if name == "href" {
                    if let Some(v) = value.as_deref().and_then(safe_web_url) {
                        out.push_str(&format!(" href=\"{}\"", escape_html(&v)));
                        has_href = true;
                    }
                } else if name == "target" && value.as_deref() == Some("_blank") {
                    out.push_str(" target=\"_blank\"");
                }
            }
            if has_href {
                // Never let a task link navigate the app window away.
                out.push_str(" rel=\"noopener noreferrer\"");
            }
        }
        "img" => {
            // An image only earns its tag when a safe http(s) `src` survives;
            // otherwise drop it entirely (a bare `<img>` is just noise).
            let mut src = None;
            let mut extra = String::new();
            for (name, value) in &attrs {
                match name.as_str() {
                    "src" => src = value.as_deref().and_then(safe_web_url),
                    "alt" | "title" => {
                        if let Some(v) = value {
                            extra.push_str(&format!(" {}=\"{}\"", name, escape_html(v)));
                        } else {
                            extra.push_str(&format!(" {}", name));
                        }
                    }
                    _ => {}
                }
            }
            match src {
                Some(v) => out.push_str(&format!(" src=\"{}\"{}", escape_html(&v), extra)),
                None => return false,
            }
        }
        "span" | "div" | "p" | "code" | "b" | "i" | "u" | "s" | "em" | "strong" | "mark"
        | "sub" | "sup" | "small" | "del" | "ins" => {
            for (name, value) in &attrs {
                if name == "class" || name == "id" {
                    let v = match value {
                        Some(v) if is_plain_identifier(v) => v.clone(),
                        _ => continue,
                    };
                    out.push_str(&format!(" {}=\"{}\"", name, escape_html(&v)));
                }
            }
        }
        "br" | "hr" => {} // void elements take no attributes here
        _ => {}           // unknown tag names never reach the allowlist above
    }
    true
}

/// True for a plain CSS-ish identifier (letters/digits/`-`/`_`, not starting
/// with a digit) — the only shape accepted for `class` / `id`.
fn is_plain_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && !value.is_empty()
}

/// Splits a raw attribute area into `(name, value)` pairs. Values may be
/// double-quoted, single-quoted, or absent; malformed input simply yields
/// fewer attributes (the tag itself is still allowlisted by name).
fn parse_attr_list(raw: &str) -> Vec<(String, Option<String>)> {
    let chars: Vec<char> = raw.chars().collect();
    let mut attrs = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        // Attribute name: letters/digits/`-`/`_`/`.`/`:`.
        let start = i;
        while i < chars.len()
            && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '-' | '_' | '.' | ':'))
        {
            i += 1;
        }
        if i == start {
            i += 1; // stray character: skip it and keep parsing
            continue;
        }
        let name: String = chars[start..i]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() || chars[i] != '=' {
            attrs.push((name, None)); // bare attribute (e.g. `disabled`)
            continue;
        }
        i += 1; // consume '='
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            attrs.push((name, None));
            break;
        }
        match chars[i] {
            '"' | '\'' => {
                let quote = chars[i];
                let vstart = i + 1;
                let mut j = vstart;
                while j < chars.len() && chars[j] != quote {
                    j += 1;
                }
                if j >= chars.len() {
                    attrs.push((name, None)); // unterminated quote: drop value
                    break;
                }
                let value: String = chars[vstart..j].iter().collect();
                attrs.push((name, Some(value)));
                i = j + 1;
            }
            _ => {
                // Unquoted value: runs to whitespace.
                let vstart = i;
                while i < chars.len() && !chars[i].is_whitespace() {
                    i += 1;
                }
                let value: String = chars[vstart..i].iter().collect();
                attrs.push((name, Some(value)));
            }
        }
    }
    attrs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_is_escaped() {
        assert_eq!(
            render_rich_inline("a < b & c > d"),
            "a &lt; b &amp; c &gt; d"
        );
    }

    #[test]
    fn markdown_formatting_renders() {
        let html = render_rich("# Title\n\nSome **bold** and *italic* text.");
        assert!(html.contains("<h1>Title</h1>"), "{html}");
        assert!(html.contains("<strong>bold</strong>"), "{html}");
        assert!(html.contains("<em>italic</em>"), "{html}");
    }

    #[test]
    fn inline_mode_drops_block_wrappers() {
        assert_eq!(
            render_rich_inline("hello **world**"),
            "hello <strong>world</strong>"
        );
        assert_eq!(render_rich_inline("# heading text"), "heading text");
        assert_eq!(
            render_rich_inline("line one\nline two"),
            "line one line two"
        );
    }

    #[test]
    fn markdown_links_render_with_safe_rel() {
        let html = render_rich("[urage](https://urage.net/)");
        assert!(
            html.contains(
                "<a href=\"https://urage.net/\" target=\"_blank\" rel=\"noopener noreferrer\">"
            ),
            "{html}"
        );
    }

    #[test]
    fn unsafe_markdown_link_destinations_are_not_linked() {
        let html = render_rich("[x](javascript:alert(1)) and [y](file:///etc/passwd)");
        assert!(!html.contains("<a "), "{html}");
        assert!(html.contains("x"), "{html}");
    }

    #[test]
    fn raw_anchor_with_blank_target_survives() {
        let html = render_rich_inline(
            r#"<a href="https://urage.net/" target="_blank">https://urage.net/</a>"#,
        );
        assert!(
            html.contains(
                "<a href=\"https://urage.net/\" target=\"_blank\" rel=\"noopener noreferrer\">"
            ),
            "{html}"
        );
    }

    #[test]
    fn raw_anchor_with_javascript_href_loses_its_href() {
        let html = render_rich_inline(r#"<a href="javascript:alert(1)">click</a>"#);
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains(">click</a>"), "{html}");
    }

    #[test]
    fn event_handlers_and_unknown_tags_are_stripped() {
        let html = render_rich_inline(
            r#"<div onclick="alert(1)" class="x">text <b bold="yes"><i>ok</i></b></div>"#,
        );
        assert!(!html.contains("onclick"), "{html}");
        assert!(html.contains("<b><i>ok</i></b>"), "{html}");
    }

    #[test]
    fn script_content_is_dropped_entirely() {
        let html = render_rich("before<script>alert('x')</script>after");
        assert!(!html.contains("alert"), "{html}");
        assert!(html.contains("before"), "{html}");
        assert!(html.contains("after"), "{html}");
    }

    #[test]
    fn iframe_and_style_blocks_are_dropped() {
        let html = render_rich(
            "<iframe src=\"https://evil.example\"></iframe><style>body{display:none}</style>kept",
        );
        assert!(!html.contains("iframe"), "{html}");
        assert!(!html.contains("style"), "{html}");
        assert!(html.contains("kept"), "{html}");
    }

    #[test]
    fn comments_are_dropped() {
        let html = render_rich_inline("a<!-- secret -->b");
        assert!(!html.contains("secret"), "{html}");
        assert!(html.contains("ab"), "{html}");
    }

    #[test]
    fn images_keep_http_sources_only() {
        let ok = render_rich_inline(r#"<img src="https://x.example/a.png" alt="pic">"#);
        assert!(
            ok.contains("<img src=\"https://x.example/a.png\" alt=\"pic\">"),
            "{ok}"
        );

        // No safe http(s) source: the whole element is dropped, not just its attrs.
        let bad = render_rich_inline(r#"<img src="data:image/png;base64,AAAA">"#);
        assert!(!bad.contains("<img"), "{bad}");
        assert!(!bad.contains("data:"), "{bad}");

        // Event handlers and non-web sources are stripped; the tag itself goes too.
        let hostile = render_rich_inline(r#"<img src=x onerror=alert(2)>"#);
        assert_eq!(hostile, "");

        let md = render_rich("![pic](https://x.example/a.png)");
        assert!(
            md.contains("<img src=\"https://x.example/a.png\" alt=\"\" />"),
            "{md}"
        );
    }

    #[test]
    fn lone_less_than_sign_is_escaped() {
        assert_eq!(sanitize_html_fragment("3 < 4"), "3 &lt; 4");
    }

    #[test]
    fn unterminated_tag_falls_back_to_text() {
        let html = sanitize_html_fragment("<b never closed");
        assert!(!html.contains("<b "), "{html}");
        assert!(html.contains("&lt;b"), "{html}");
    }

    #[test]
    fn gfm_extras_render() {
        let html = render_rich("~~gone~~\n\n- [x] done item");
        assert!(html.contains("<del>gone</del>"), "{html}");
        assert!(
            html.contains(r#"type="checkbox" disabled checked"#),
            "{html}"
        );
    }

    #[test]
    fn existing_escaped_render_still_neutralises_raw_html() {
        let html = render("<script>alert('x')</script>");
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
    }

    #[test]
    fn tk_ref_tokens_become_links() {
        let html = render_rich_inline("see #tk:board:3 and #tk:list:6 plus #tk:task:153");
        assert_eq!(
            html,
            "see <a class=\"tk-ref\" data-tk-kind=\"board\" data-tk-id=\"3\">#tk:board:3</a> \
             and <a class=\"tk-ref\" data-tk-kind=\"list\" data-tk-id=\"6\">#tk:list:6</a> \
             plus <a class=\"tk-ref\" data-tk-kind=\"task\" data-tk-id=\"153\">#tk:task:153</a>"
        );
    }

    #[test]
    fn tk_ref_links_in_block_mode() {
        let html = render_rich("open #tk:list:6\nthen #tk:task:153");
        assert!(
            html.contains(
                "<a class=\"tk-ref\" data-tk-kind=\"list\" data-tk-id=\"6\">#tk:list:6</a>"
            ),
            "{html}"
        );
        assert!(
            html.contains(
                "<a class=\"tk-ref\" data-tk-kind=\"task\" data-tk-id=\"153\">#tk:task:153</a>"
            ),
            "{html}"
        );
    }

    #[test]
    fn tk_ref_requires_a_valid_shape() {
        // unknown kind, missing digits, zero id and a trailing alnum stay plain text
        assert_eq!(render_rich_inline("#tk:project:2"), "#tk:project:2");
        assert_eq!(render_rich_inline("#tk:board:"), "#tk:board:");
        assert_eq!(render_rich_inline("#tk:task:0"), "#tk:task:0");
        assert_eq!(render_rich_inline("x #tk:task:15y"), "x #tk:task:15y");
        assert_eq!(render_rich_inline("#tk:task-153"), "#tk:task-153");
    }

    #[test]
    fn tk_ref_is_case_insensitive_and_keeps_original_text() {
        let html = render_rich_inline("#TK:Board:7");
        assert_eq!(
            html,
            "<a class=\"tk-ref\" data-tk-kind=\"board\" data-tk-id=\"7\">#TK:Board:7</a>"
        );
    }

    #[test]
    fn tk_ref_escaping_still_applies_around_tokens() {
        let html = render_rich_inline("a & b #tk:list:6 < c");
        assert_eq!(
            html,
            "a &amp; b <a class=\"tk-ref\" data-tk-kind=\"list\" data-tk-id=\"6\">#tk:list:6</a> &lt; c"
        );
    }

    #[test]
    fn tk_ref_inside_emphasis_still_links() {
        let html = render_rich_inline("*see #tk:task:9*");
        assert!(html.contains("<em>"), "{html}");
        assert!(
            html.contains(
                "<a class=\"tk-ref\" data-tk-kind=\"task\" data-tk-id=\"9\">#tk:task:9</a>"
            ),
            "{html}"
        );
    }

    #[test]
    fn tk_view_ref_renders_as_link_with_label() {
        let html = render_rich_inline("see #tk:view:calendar");
        assert_eq!(
            html,
            "see <a class=\"tk-ref\" data-tk-kind=\"view\" data-tk-view=\"calendar\">Calendar</a>"
        );
    }

    #[test]
    fn tk_view_ref_is_case_insensitive_and_accepts_aliases() {
        let html = render_rich_inline("#TK:VIEW:MIND-MAP");
        assert_eq!(
            html,
            "<a class=\"tk-ref\" data-tk-kind=\"view\" data-tk-view=\"mindmap\">Mind map</a>"
        );
        let html = render_rich_inline("open #tk:view:progress-report now");
        assert_eq!(
            html,
            "open <a class=\"tk-ref\" data-tk-kind=\"view\" data-tk-view=\"report\">Progress report</a> now"
        );
    }

    #[test]
    fn tk_view_ref_unknown_names_stay_plain_text() {
        // Views are a closed set: unknown names never become anchors.
        assert_eq!(render_rich_inline("#tk:view:nope"), "#tk:view:nope");
        assert_eq!(render_rich_inline("x #tk:view:calendar2"), "x #tk:view:calendar2");
        assert_eq!(render_rich_inline("#tk:view:"), "#tk:view:");
    }

    #[test]
    fn tk_view_ref_in_block_mode() {
        let html = render_rich("open #tk:view:mind-map\nthen #tk:view:flow-chart");
        assert!(
            html.contains(
                "<a class=\"tk-ref\" data-tk-kind=\"view\" data-tk-view=\"mindmap\">Mind map</a>"
            ),
            "{html}"
        );
        assert!(
            html.contains(
                "<a class=\"tk-ref\" data-tk-kind=\"view\" data-tk-view=\"flowchart\">Flow Chart</a>"
            ),
            "{html}"
        );
    }

    #[test]
    fn tk_view_ref_trims_sentence_punctuation() {
        let html = render_rich_inline("see #tk:view:calendar.");
        assert_eq!(
            html,
            "see <a class=\"tk-ref\" data-tk-kind=\"view\" data-tk-view=\"calendar\">Calendar</a>."
        );
    }

    #[test]
    fn resolve_view_maps_all_main_views() {
        let expected = [
            ("boards", "Boards"),
            ("board", "Boards"),
            ("calendar", "Calendar"),
            ("milestones", "Milestones"),
            ("mindmap", "Mind map"),
            ("flowchart", "Flow Chart"),
            ("report", "Progress report"),
            ("outlook", "Project Outlook"),
            ("notes", "Notes"),
            ("blog", "Blog posts"),
            ("workspaces", "Workspaces"),
        ];
        for (input, label) in expected {
            assert_eq!(resolve_view(input), Some((input, label)), "{input}");
        }
        // Hyphen/underscore spellings of the rail labels resolve too.
        assert_eq!(resolve_view("mind-map"), Some(("mindmap", "Mind map")));
        assert_eq!(resolve_view("flow_chart"), Some(("flowchart", "Flow Chart")));
        assert_eq!(
            resolve_view("progress-report"),
            Some(("report", "Progress report"))
        );
        assert_eq!(
            resolve_view("project-outlook"),
            Some(("outlook", "Project Outlook"))
        );
        assert_eq!(resolve_view("blog-posts"), Some(("blog", "Blog posts")));
        // Unknown names do not resolve.
        assert_eq!(resolve_view("nope"), None);
        assert_eq!(resolve_view(""), None);
    }

    fn ws(name: &str, path: &str, alias: &str) -> WorkspaceName {
        WorkspaceName {
            name: name.into(),
            path: path.into(),
            alias: alias.into(),
        }
    }

    #[test]
    fn tk_ref_workspace_resolves_by_unique_name() {
        let mut names = TkNames::empty();
        names.workspaces.push(ws(
            "Taskitty-Rust",
            "C:\\Data\\Taskitty-Rust.sqlite",
            "taskitty-rust",
        ));
        let html = render_rich_inline_named("open #tk:workspace:Taskitty-Rust now", &names);
        assert_eq!(
            html,
            "open <a class=\"tk-ref\" data-tk-kind=\"workspace\" \
             data-tk-path=\"C:\\Data\\Taskitty-Rust.sqlite\">Taskitty-Rust</a> now"
        );
    }

    #[test]
    fn tk_ref_workspace_resolves_by_path_case_insensitive() {
        let mut names = TkNames::empty();
        names
            .workspaces
            .push(ws("Docs", "C:\\Data\\docs.sqlite", "docs"));
        let html = render_rich_inline_named("#tk:workspace:c:\\data\\DOCS.SQLITE", &names);
        assert_eq!(html, "<a class=\"tk-ref\" data-tk-kind=\"workspace\" data-tk-path=\"C:\\Data\\docs.sqlite\">Docs</a>");
    }

    #[test]
    fn tk_ref_workspace_ambiguous_name_stays_plain() {
        // Two workspaces share a display name whose slug matches neither alias: the
        // token is unknown as an alias and ambiguous by name, so it stays plain text.
        let mut names = TkNames::empty();
        names
            .workspaces
            .push(ws("Documentation", "C:\\A\\Documentation.sqlite", "docs-a"));
        names
            .workspaces
            .push(ws("Documentation", "C:\\B\\Documentation.sqlite", "docs-b"));
        assert_eq!(
            render_rich_inline_named("see #tk:workspace:Documentation", &names),
            "see #tk:workspace:Documentation"
        );
    }

    #[test]
    fn tk_ref_workspace_alias_resolves_ambiguous_names() {
        // The exact failure mode aliases fix: duplicate display names are unaddressable by
        // name, but each stable alias picks out one workspace (case-insensitively).
        let mut names = TkNames::empty();
        names.workspaces.push(ws(
            "Documentation",
            "C:\\A\\Documentation.sqlite",
            "documentation",
        ));
        names.workspaces.push(ws(
            "Documentation",
            "C:\\B\\Documentation.sqlite",
            "documentation-2",
        ));

        let html = render_rich_inline_named(
            "#tk:workspace:documentation and #TK:WORKSPACE:DOCUMENTATION-2",
            &names,
        );
        assert_eq!(
            html,
            "<a class=\"tk-ref\" data-tk-kind=\"workspace\" \
             data-tk-path=\"C:\\A\\Documentation.sqlite\">Documentation</a> and \
             <a class=\"tk-ref\" data-tk-kind=\"workspace\" \
             data-tk-path=\"C:\\B\\Documentation.sqlite\">Documentation</a>"
        );
    }

    #[test]
    fn tk_ref_workspace_unknown_stays_plain() {
        // No registry data at all (browser mode) and unknown names/aliases both stay plain text.
        assert_eq!(
            render_rich_inline_named("x #tk:workspace:Nope", &TkNames::empty()),
            "x #tk:workspace:Nope"
        );
        let mut names = TkNames::empty();
        names
            .workspaces
            .push(ws("Foo", "C:\\Data\\foo.sqlite", "foo"));
        assert_eq!(
            render_rich_inline_named("x #tk:workspace:Other", &names),
            "x #tk:workspace:Other"
        );
        assert_eq!(
            render_rich_inline_named("x #tk:workspace:other-alias", &names),
            "x #tk:workspace:other-alias"
        );
    }

    #[test]
    fn tk_ref_workspace_trims_sentence_punctuation() {
        let mut names = TkNames::empty();
        names
            .workspaces
            .push(ws("Foo", "C:\\Data\\foo.sqlite", "foo"));
        let html = render_rich_inline_named("done #tk:workspace:Foo.", &names);
        assert_eq!(html, "done <a class=\"tk-ref\" data-tk-kind=\"workspace\" data-tk-path=\"C:\\Data\\foo.sqlite\">Foo</a>.");
    }

    #[test]
    fn tk_ref_workspace_kind_is_case_insensitive() {
        let mut names = TkNames::empty();
        names
            .workspaces
            .push(ws("Foo", "C:\\Data\\foo.sqlite", "foo"));
        let html = render_rich_inline_named("#TK:WORKSPACE:FOO", &names);
        assert_eq!(html, "<a class=\"tk-ref\" data-tk-kind=\"workspace\" data-tk-path=\"C:\\Data\\foo.sqlite\">Foo</a>");
    }

    #[test]
    fn tk_ref_workspace_group_resolves_by_alias() {
        let mut names = TkNames::empty();
        names
            .group_aliases
            .insert("unity-assets".into(), "Unity Assets".into());
        let html =
            render_rich_inline_named("see #tk:workspacegroup:unity-assets for details", &names);
        assert_eq!(
            html,
            "see <a class=\"tk-ref\" data-tk-kind=\"workspacegroup\" data-tk-id=\"unity-assets\">Unity Assets</a> for details"
        );
    }

    #[test]
    fn tk_ref_workspace_group_alias_is_case_insensitive() {
        let mut names = TkNames::empty();
        names.group_aliases.insert("urage".into(), "URage".into());
        let html = render_rich_inline_named("#TK:WORKSPACEGROUP:URAGE.", &names);
        assert_eq!(
            html,
            "<a class=\"tk-ref\" data-tk-kind=\"workspacegroup\" data-tk-id=\"URAGE\">URage</a>."
        );
    }

    #[test]
    fn tk_ref_workspace_group_resolves_by_legacy_id() {
        // Cards written before aliases used numeric ids; those keep resolving.
        let mut names = TkNames::empty();
        names.groups.insert(2, "Personal".into());
        let html = render_rich_inline_named("see #tk:workspacegroup:2 for details", &names);
        assert_eq!(
            html,
            "see <a class=\"tk-ref\" data-tk-kind=\"workspacegroup\" data-tk-id=\"2\">Personal</a> for details"
        );
    }

    #[test]
    fn tk_ref_workspace_group_unknown_key_keeps_raw_token_label() {
        // Like other kinds: unknown keys stay links, clicking surfaces "not found".
        let html = render_rich_inline_named("#tk:workspacegroup:99", &TkNames::empty());
        assert_eq!(html, "<a class=\"tk-ref\" data-tk-kind=\"workspacegroup\" data-tk-id=\"99\">#tk:workspacegroup:99</a>");
        let html = render_rich_inline_named("#tk:workspacegroup:nope-group", &TkNames::empty());
        assert_eq!(html, "<a class=\"tk-ref\" data-tk-kind=\"workspacegroup\" data-tk-id=\"nope-group\">#tk:workspacegroup:nope-group</a>");
    }

    #[test]
    fn tk_ref_workspace_group_requires_a_valid_shape() {
        // An empty key stays plain text; the kind is case-insensitive. "0" is a valid
        // slug token (a group literally named "0"), so it links with its raw label.
        assert_eq!(
            render_rich_inline_named("#tk:workspacegroup:", &TkNames::empty()),
            "#tk:workspacegroup:"
        );
        let html = render_rich_inline_named("#tk:workspacegroup:0", &TkNames::empty());
        assert_eq!(html, "<a class=\"tk-ref\" data-tk-kind=\"workspacegroup\" data-tk-id=\"0\">#tk:workspacegroup:0</a>");
        let mut names = TkNames::empty();
        names.groups.insert(4, "Work".into());
        let html = render_rich_inline_named("#TK:WORKSPACEGROUP:4", &names);
        assert_eq!(
            html,
            "<a class=\"tk-ref\" data-tk-kind=\"workspacegroup\" data-tk-id=\"4\">Work</a>"
        );
    }

    #[test]
    fn tk_ref_numeric_shows_resolved_display_name() {
        let mut names = TkNames::empty();
        names.boards.insert(3, "Inbox".into());
        names.lists.insert(6, "Doing".into());
        names.tasks.insert(153, "Ship the thing".into());
        let html = render_rich_inline_named("#tk:board:3 #tk:list:6 #tk:task:153", &names);
        assert_eq!(
            html,
            "<a class=\"tk-ref\" data-tk-kind=\"board\" data-tk-id=\"3\">Inbox</a> \
             <a class=\"tk-ref\" data-tk-kind=\"list\" data-tk-id=\"6\">Doing</a> \
             <a class=\"tk-ref\" data-tk-kind=\"task\" data-tk-id=\"153\">Ship the thing</a>"
        );
    }

    #[test]
    fn tk_ref_numeric_unknown_id_keeps_raw_token_label() {
        // Unknown numeric ids stay links (clicking surfaces "not found"); only the label degrades.
        let html = render_rich_inline_named("#tk:task:999", &TkNames::empty());
        assert_eq!(
            html,
            "<a class=\"tk-ref\" data-tk-kind=\"task\" data-tk-id=\"999\">#tk:task:999</a>"
        );
    }

    #[test]
    fn tk_ref_resolved_name_is_html_escaped() {
        let mut names = TkNames::empty();
        names.tasks.insert(7, "A&B <draft>".into());
        let html = render_rich_inline_named("#tk:task:7", &names);
        assert_eq!(
            html,
            "<a class=\"tk-ref\" data-tk-kind=\"task\" data-tk-id=\"7\">A&amp;B &lt;draft&gt;</a>"
        );
    }

    #[test]
    fn safe_web_url_accepts_only_http_s() {
        assert!(safe_web_url("https://urage.net/").is_some());
        assert!(safe_web_url("http://localhost:8080/x").is_some());
        assert!(safe_web_url("HTTPS://UPPER.NET/").is_some());
        assert!(safe_web_url("javascript:alert(1)").is_none());
        assert!(safe_web_url("file:///etc/passwd").is_none());
        assert!(safe_web_url("data:text/html,hi").is_none());
        assert!(safe_web_url("//evil.example/x").is_none());
        // control characters are not allowed in task links
        assert!(safe_web_url("https://ok.net/\u{1}").is_none());
    }

    #[test]
    fn bare_urls_become_links_without_trailing_punctuation() {
        let html = render_rich("See https://bare.example.org/a?b=1, and (https://x.test/wiki_(y)).");
        assert!(html.contains(r#"<a href="https://bare.example.org/a?b=1" target="_blank" rel="noopener noreferrer">https://bare.example.org/a?b=1</a>,"#), "{html}");
        assert!(html.contains(r#">https://x.test/wiki_(y)</a>)."#), "{html}");
        let title = render_rich_inline("Deploy notes http://host.test/x");
        assert!(title.contains(r#"<a href="http://host.test/x""#), "{title}");
    }

    #[test]
    fn existing_links_are_not_linked_twice() {
        let md = render_rich("[https://a.test/](https://a.test/)");
        assert_eq!(md.matches("<a ").count(), 1, "{md}");
        let raw = render_rich(r#"raw <a href="https://urage.net/" target="_blank">https://urage.net/</a> then https://b.test"#);
        assert_eq!(raw.matches("<a ").count(), 2, "{raw}");
        assert!(raw.contains(r#">https://b.test</a>"#), "{raw}");
    }

    #[test]
    fn autolink_ignores_non_urls_and_code() {
        assert!(!render_rich("httpd and xhttps://no.test").contains("<a "));
        assert!(!render_rich("`https://in.code/`").contains("<a "));
        assert!(!render_rich("javascript:alert(1) https://").contains("<a "));
    }

    #[test]
    fn mention_renders_as_span_with_member_id() {
        let mut names = TkNames::empty();
        names.members.insert(42, "Rainer".into());
        let html = render_rich_inline_named("ping @Rainer please", &names);
        assert_eq!(
            html,
            "ping <span class=\"tk-mention\" data-member-id=\"42\">@Rainer</span> please"
        );
    }

    #[test]
    fn mention_is_case_insensitive_and_uses_canonical_name() {
        let mut names = TkNames::empty();
        names.members.insert(7, "John Doe".into());
        let html = render_rich_inline_named("ask @jOhN dOe!", &names);
        assert_eq!(
            html,
            "ask <span class=\"tk-mention\" data-member-id=\"7\">@John Doe</span>!"
        );
    }

    #[test]
    fn unknown_or_boundaryless_mentions_stay_plain() {
        let mut names = TkNames::empty();
        names.members.insert(1, "Rainer".into());
        // No member matches the token: plain text.
        assert_eq!(render_rich_inline_named("hi @nobody", &names), "hi @nobody");
        // Word char before `@` (email) and a longer token after the name are not mentions.
        let html = render_rich_inline_named("mail x@Rainer.com and @Rainersquad", &names);
        assert_eq!(html, "mail x@Rainer.com and @Rainersquad");
    }

    #[test]
    fn longest_member_name_wins_on_overlap() {
        let mut names = TkNames::empty();
        names.members.insert(1, "John".into());
        names.members.insert(2, "John Doe".into());
        let html = render_rich_inline_named("see @John Doe now", &names);
        assert_eq!(
            html,
            "see <span class=\"tk-mention\" data-member-id=\"2\">@John Doe</span> now"
        );
    }

    #[test]
    fn mention_and_tk_ref_interleave_in_order() {
        let mut names = TkNames::empty();
        names.members.insert(9, "Rainer".into());
        names.tasks.insert(153, "Ship it".into());
        let html = render_rich_inline_named("@Rainer and #tk:task:153 then @rainer", &names);
        assert_eq!(
            html,
            "<span class=\"tk-mention\" data-member-id=\"9\">@Rainer</span> and \
             <a class=\"tk-ref\" data-tk-kind=\"task\" data-tk-id=\"153\">Ship it</a> then \
             <span class=\"tk-mention\" data-member-id=\"9\">@Rainer</span>"
        );
    }

    #[test]
    fn mention_in_block_mode_renders() {
        let mut names = TkNames::empty();
        names.members.insert(3, "Ada".into());
        let html = render_rich_named("line one\n@Ada line two", &names);
        assert!(
            html.contains("<span class=\"tk-mention\" data-member-id=\"3\">@Ada</span>"),
            "{html}"
        );
    }

    #[test]
    fn mention_label_is_html_escaped() {
        let mut names = TkNames::empty();
        names.members.insert(5, "A&B".into());
        let html = render_rich_inline_named("hi @A&B", &names);
        assert_eq!(html, "hi <span class=\"tk-mention\" data-member-id=\"5\">@A&amp;B</span>");
    }

    #[test]
    fn mention_targets_skip_blank_names() {
        let mut names = TkNames::empty();
        names.members.insert(1, "   ".into());
        assert!(names.mention_targets().is_empty());
    }

    #[test]
    fn persisted_mentions_round_trip_and_render() {
        let mut names = TkNames::empty();
        names.members.insert(1, "Rainer".into());
        names.members.insert(2, "John Doe".into());
        names.members.insert(3, "John".into());
        let visible = "Hi @Rainer and @John Doe; @Nobody stays plain.";
        let stored = encode_mentions(visible, &names);
        assert_eq!(stored, "Hi #tk:user:Rainer and #tk:user:John Doe; @Nobody stays plain.");
        assert_eq!(display_mentions(&stored, &names), visible);
        assert_eq!(encode_mentions(&stored, &names), stored);
        let html = render_rich_inline_named(&stored, &names);
        assert!(html.contains("data-member-id=\"1\">@Rainer</span>"), "{html}");
        assert!(html.contains("data-member-id=\"2\">@John Doe</span>"), "{html}");
    }
}
