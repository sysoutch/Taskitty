use serde::{Deserialize, Serialize};

/// A board member / user (`member` table). Mirrors `UR_TkMember`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Member {
    pub id: i64,

    /// C# `trelloMemberId`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trello_member_id: Option<String>,

    #[serde(default)]
    pub name: String,
    /// Short bio / role description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    // --- BLOB (not fetched while loading boards in v0.1) -------------------
    /// Avatar image bytes (`avatar` BLOB column).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<Vec<u8>>,
}

/// One place where a member is @mentioned, as derived by the Mentions query
/// from card titles/descriptions, checklist names/items and comments.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MentionEntry {
    /// Source surface: `"title"`, `"description"`, `"checklist"` or `"comment"`.
    pub kind: String,
    /// The card the mention lives on (clicking a row navigates there).
    pub task_id: i64,
    #[serde(default)]
    pub task_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_name: Option<String>,
    /// The content containing the mention (truncated to a snippet).
    #[serde(default)]
    pub text: String,
    /// Most recent activity timestamp of the source row (ISO-8601 UTC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
}

/// Characters that extend a mention token. A mention is `@` + member name; the
/// character before `@` and after the name must not be one of these, so email
/// addresses (`john@example.com`) and longer tokens (`@Rainersquad`) do not
/// count as mentions of `John` / `Rainer`.
pub fn is_mention_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Finds the first @mention of member name `name` in `text`: an `@` followed by
/// the name, matched case-insensitively with word boundaries on both sides (see
/// [`is_mention_word_char`]). Returns the byte range covering `@name`, or
/// `None`. This is the single source of truth for what counts as a mention —
/// the frontend renderer uses it to draw links and the Mentions query uses it
/// to list them, so the two always agree.
pub fn find_mention_range(text: &str, name: &str) -> Option<(usize, usize)> {
    let lower_name = name.to_lowercase();
    if lower_name.is_empty() {
        return None;
    }
    for at in text.match_indices('@') {
        // Boundary before the `@`: start of string or a non-word character.
        let prev_ok = match text[..at.0].chars().next_back() {
            None => true,
            Some(c) => !is_mention_word_char(c),
        };
        if !prev_ok {
            continue;
        }
        let after = &text[at.0 + 1..];
        if after.chars().count() < name.chars().count() {
            continue;
        }
        let candidate: String = after.chars().take(name.chars().count()).collect();
        if candidate.to_lowercase() != lower_name {
            continue;
        }
        // Boundary after the name.
        let end = at.0 + 1 + candidate.len();
        let next_ok = match text.get(end..).and_then(|t| t.chars().next()) {
            None => true,
            Some(c) => !is_mention_word_char(c),
        };
        if next_ok {
            return Some((at.0, end));
        }
    }
    None
}

/// Finds a persisted `#tk:user:<member-name>` token. Names are matched using
/// the same case-insensitive, whole-token rule as visible `@name` mentions.
pub fn find_user_ref_range(text: &str, name: &str) -> Option<(usize, usize)> {
    if name.trim().is_empty() {
        return None;
    }
    for (start, _) in text.match_indices('#') {
        if text[..start].chars().next_back().is_some_and(is_mention_word_char) {
            continue;
        }
        let Some(prefix) = text.get(start..start + 9) else { continue };
        if !prefix.eq_ignore_ascii_case("#tk:user:") {
            continue;
        }
        let after = &text[start + 9..];
        let candidate: String = after.chars().take(name.chars().count()).collect();
        if candidate.to_lowercase() != name.to_lowercase() {
            continue;
        }
        let end = start + 9 + candidate.len();
        if text[end..].chars().next().is_none_or(|c| !is_mention_word_char(c)) {
            return Some((start, end));
        }
    }
    None
}

/// True when `text` contains an @mention of member name `name` (see
/// [`find_mention_range`]).
pub fn text_mentions(text: &str, name: &str) -> bool {
    find_mention_range(text, name).is_some() || find_user_ref_range(text, name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mention_matches_case_insensitively_with_boundaries() {
        assert!(text_mentions("ping @Rainer please", "Rainer"));
        assert!(text_mentions("@rainer, can you look?", "Rainer"));
        assert!(text_mentions("(see @RAINER)", "Rainer"));
    }

    #[test]
    fn mention_requires_word_boundaries() {
        // Longer token after the name: not a mention of `Rainer`.
        assert!(!text_mentions("@Rainersquad is here", "Rainer"));
        // Email address: word char before `@`.
        assert!(!text_mentions("mail john@example.com", "example"));
        assert!(!text_mentions("john@example.com", "John"));
    }

    #[test]
    fn mention_supports_multi_word_names() {
        assert!(text_mentions("ask @John Doe about it", "John Doe"));
        assert!(text_mentions("@jOhN dOe!", "John Doe"));
        // Truncated name does not match.
        assert!(!text_mentions("ask @John D.", "John Doe"));
    }

    #[test]
    fn find_mention_range_reports_byte_span() {
        let text = "hi @Rainer ok";
        let (s, e) = find_mention_range(text, "Rainer").unwrap();
        assert_eq!(&text[s..e], "@Rainer");
        // First occurrence wins.
        let t2 = "@rainer then @RAINER again";
        let (s2, e2) = find_mention_range(t2, "Rainer").unwrap();
        assert_eq!(&t2[s2..e2], "@rainer");
    }

    #[test]
    fn persisted_user_refs_count_as_mentions_without_matching_longer_names() {
        assert!(text_mentions("see #tk:user:Rainer", "Rainer"));
        assert!(text_mentions("see #TK:USER:rainer!", "Rainer"));
        assert!(!text_mentions("see #tk:user:Rainersquad", "Rainer"));
        assert!(text_mentions("ask #tk:user:John Doe", "John Doe"));
    }

    #[test]
    fn empty_name_never_matches() {
        assert!(!text_mentions("@anything", ""));
        assert!(find_mention_range("x @y", "   ").is_none());
    }
}
