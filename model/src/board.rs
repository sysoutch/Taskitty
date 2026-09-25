use serde::{Deserialize, Serialize};

use crate::{List, Member, Tag};

/// A Taskitty board (`board` table). Mirrors `UR_TkBoard`.
///
/// The nested `lists` / `tags` / `members` vectors are transient: they are
/// populated when a full board is loaded from the database and ignored on save.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Board {
    pub id: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    // --- Trello sync (not ported to the Rust app yet) ----------------------
    /// C# `syncWithTrello`
    pub sync_with_trello: bool,
    /// C# `trelloBoardId`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trello_board_id: Option<String>,
    /// C# `lastTrelloBoardChangeCheckDateTime`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_trello_board_change_check_date_time: Option<String>,

    // --- Appearance ---------------------------------------------------------
    /// C# `hasBackgroundColor` + `backgroundColor` (hex, e.g. `"#B2BEB5"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_color: Option<String>,
    pub has_background_color: bool,

    // --- Auto-move rules when a task changes state ---------------------------
    /// C# `moveCardOnMarkDone` / `MoveCardOnMarkDoneToListId`.
    pub move_card_on_mark_done: bool,
    pub move_card_on_mark_done_to_list_id: i64,
    /// C# `moveCardOnMarkDoing` / `MoveCardOnMarkDoingToListId`.
    pub move_card_on_mark_doing: bool,
    pub move_card_on_mark_doing_to_list_id: i64,
    /// C# `moveCardOnMarkOnHold` / `MoveCardOnMarkOnHoldToListId`.
    pub move_card_on_mark_on_hold: bool,
    pub move_card_on_mark_on_hold_to_list_id: i64,

    // --- Rust extensions (no Unity counterpart) ------------------------------
    /// Auto-assign text-suggested tags when a task is saved. Enabled by default;
    /// payloads that predate the column deserialize as enabled rather than
    /// silently turning the feature off.
    #[serde(default = "default_auto_assign_suggested_tags")]
    pub auto_assign_suggested_tags: bool,
    /// Color cards by their first assigned tag (card 191). Disabled by default;
    /// payloads that predate the column deserialize as disabled so existing
    /// boards keep their look.
    #[serde(default = "default_color_cards_by_first_tag")]
    pub color_cards_by_first_tag: bool,

    // --- Transient (not a column) ------------------------------------------
    /// Lists of this board in display order. Empty for the sidebar summary.
    pub lists: Vec<List>,
    /// Tags defined on this board.
    pub tags: Vec<Tag>,
    /// Members assigned to this board (`board_member` links).
    pub members: Vec<Member>,
}

/// Serde default for [`Board::auto_assign_suggested_tags`] — the option ships
/// enabled, so a missing field must not read as "off".
fn default_auto_assign_suggested_tags() -> bool {
    true
}

/// Serde default for [`Board::color_cards_by_first_tag`] — the option ships
/// disabled, so a missing field keeps existing boards' look unchanged.
fn default_color_cards_by_first_tag() -> bool {
    false
}
