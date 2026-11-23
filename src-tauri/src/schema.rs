//! SQLite DDL copied verbatim (modulo whitespace) from Unity's
//! `UR_TkDatabaseManager.InitializeDatabase()` so that files created by the
//! Rust app stay compatible with Taskitty for Unity.

/// The complete schema (22 tables). Six additive extensions beyond Unity's DDL:
/// `board.position` powers sidebar board reordering, `card_attachment` gains
/// its own row id so a card can link several attachments (pasting multiple
/// images must accumulate instead of replacing — card 122),
/// `board.autoAssignSuggestedTags` (default on) toggles auto-assigning text-suggested
/// tags when tasks are saved (card 121), `board.colorCardsByFirstTag`
/// (default off) colors cards by their first assigned tag (card 191), the
/// standalone `mindmap_thought` table persists the Mind map view's thoughts in
/// the workspace database instead of an in-memory signal (card 61), and the
/// standalone `flow_chart` table persists the Flow chart view's document in the
/// workspace database instead of browser localStorage (card 64), and the
/// standalone `card_link` table stores explicit task links (Connections view,
/// task #341). Existing
/// workspaces get all six via the migrations in [`crate::db::AppDb::open`] —
/// whole new tables need no migration because SCHEMA re-runs with
/// `IF NOT EXISTS` on every open.
pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS board (id INTEGER PRIMARY KEY, syncWithTrello BOOLEAN DEFAULT 0, trelloBoardId TEXT, lastTrelloBoardChangeCheckDateTime TEXT, name TEXT, description TEXT, hasBackgroundColor BOOLEAN DEFAULT 0, backgroundColor TEXT, backgroundImage BLOB, moveCardOnMarkDone BOOLEAN DEFAULT 0, moveCardOnMarkDoneToListId INTEGER DEFAULT 0, moveCardOnMarkDoing BOOLEAN DEFAULT 0, moveCardOnMarkDoingToListId INTEGER DEFAULT 0, moveCardOnMarkOnHold BOOLEAN DEFAULT 0, moveCardOnMarkOnHoldToListId INTEGER DEFAULT 0, autoAssignSuggestedTags BOOLEAN DEFAULT 1, colorCardsByFirstTag BOOLEAN DEFAULT 0, position INTEGER DEFAULT 0, deleted BOOLEAN DEFAULT 0);
CREATE TABLE IF NOT EXISTS list (id INTEGER PRIMARY KEY, trelloListId TEXT, board_id INTEGER, position INTEGER DEFAULT 0, name TEXT, hasColor BOOLEAN DEFAULT 0, color TEXT DEFAULT '#B2BEB5', hidden BOOLEAN DEFAULT 0, deleted BOOLEAN DEFAULT 0, FOREIGN KEY(board_id) REFERENCES board(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS member (id INTEGER PRIMARY KEY, trelloMemberId TEXT, name TEXT, description TEXT, avatar BLOB);
CREATE TABLE IF NOT EXISTS milestonecategory (id INTEGER PRIMARY KEY, name TEXT, hasColor BOOLEAN DEFAULT 0, color TEXT DEFAULT '#B2BEB5');
CREATE TABLE IF NOT EXISTS milestone (id INTEGER PRIMARY KEY, category_id INTEGER, name TEXT, description TEXT, hasDueDate BOOLEAN DEFAULT 0, due_datetime TEXT, done BOOLEAN DEFAULT 0, FOREIGN KEY(category_id) REFERENCES milestonecategory(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS attachment (id INTEGER PRIMARY KEY, name TEXT, description TEXT, file BLOB, thumbnailImage BLOB, isGif BOOLEAN DEFAULT 0, width INTEGER DEFAULT 0, height INTEGER DEFAULT 0, filePath TEXT, isAbsolutePath BOOLEAN DEFAULT 0, assetGUID TEXT, link TEXT, addedDateTime TEXT);
CREATE TABLE IF NOT EXISTS card (id INTEGER PRIMARY KEY, trelloCardId TEXT, trelloCardURL TEXT, author_id INTEGER, list_id INTEGER, position INTEGER DEFAULT 0, name TEXT, description TEXT, hasColor BOOLEAN DEFAULT 0, color TEXT, hidden BOOLEAN DEFAULT 0, done BOOLEAN DEFAULT 0, released BOOLEAN DEFAULT 0, doing BOOLEAN DEFAULT 0, onhold BOOLEAN DEFAULT 0, added_datetime TEXT, addedInVersion TEXT, edited_datetime TEXT, editedInVersion TEXT, last_activity_datetime TEXT, repeat BOOLEAN DEFAULT 0, repeat_interval INTEGER DEFAULT 0, repeat_unit TEXT, repeat_day_of_week INTEGER DEFAULT 0, repeat_ordinal_in_month DEFAULT 0, repeat_month_of_year INTEGER DEFAULT 0, repeat_endDateTime TEXT, hasStartDate BOOLEAN DEFAULT 0, start_datetime TEXT, hasDueDate BOOLEAN DEFAULT 0, due_datetime TEXT, done_datetime TEXT, released_datetime TEXT, doneInVersion TEXT, releasedInVersion TEXT, coverAttachmentId INTEGER DEFAULT NULL, useEstimatedCompletionDuration BOOLEAN DEFAULT 0, minEstimatedCompletionTime REAL DEFAULT 0, minEstimatedCompletionTimeUnit TEXT, maxEstimatedCompletionTime REAL DEFAULT 0, maxEstimatedCompletionTimeUnit TEXT, deleted BOOLEAN DEFAULT 0, FOREIGN KEY(coverAttachmentId) REFERENCES attachment(id) ON DELETE SET NULL, FOREIGN KEY(list_id) REFERENCES list(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS card_attachment (id INTEGER PRIMARY KEY AUTOINCREMENT, card_id INTEGER NOT NULL, attachment_id INTEGER, FOREIGN KEY(card_id) REFERENCES card(id) ON DELETE CASCADE, FOREIGN KEY(attachment_id) REFERENCES attachment(id) ON DELETE SET NULL);
CREATE TABLE IF NOT EXISTS card_milestone (id INTEGER PRIMARY KEY, card_id INTEGER, milestone_id INTEGER, FOREIGN KEY(card_id) REFERENCES card(id) ON DELETE CASCADE, FOREIGN KEY(milestone_id) REFERENCES milestone(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS card_member (id INTEGER PRIMARY KEY, card_id INTEGER, member_id INTEGER, FOREIGN KEY(card_id) REFERENCES card(id) ON DELETE CASCADE, FOREIGN KEY(member_id) REFERENCES member(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS board_member (id INTEGER PRIMARY KEY, board_id INTEGER, member_id INTEGER, FOREIGN KEY(board_id) REFERENCES board(id) ON DELETE CASCADE, FOREIGN KEY(member_id) REFERENCES member(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS importedTask (id INTEGER PRIMARY KEY, externalTask_id INTEGER, importedTask_id INTEGER, importedFromMember TEXT, FOREIGN KEY(importedTask_id) REFERENCES task(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS tag (id INTEGER PRIMARY KEY, trelloTagId TEXT, board_id INTEGER, name TEXT, color TEXT, deleted BOOLEAN DEFAULT 0, useEstimatedCompletionDuration BOOLEAN DEFAULT 0, minEstimatedCompletionTime REAL DEFAULT 0, minEstimatedCompletionTimeUnit TEXT, maxEstimatedCompletionTime REAL DEFAULT 0, maxEstimatedCompletionTimeUnit TEXT, FOREIGN KEY(board_id) REFERENCES board(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS card_tag (id INTEGER PRIMARY KEY, card_id INTEGER, tag_id INTEGER, deleted BOOLEAN DEFAULT 0, FOREIGN KEY(card_id) REFERENCES card(id) ON DELETE CASCADE, FOREIGN KEY(tag_id) REFERENCES tag(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS checklist (id INTEGER PRIMARY KEY, trelloChecklistId TEXT, card_id INTEGER, position INTEGER, name TEXT, FOREIGN KEY(card_id) REFERENCES card(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS todo (id INTEGER PRIMARY KEY, checklist_id INTEGER, position INTEGER, name TEXT, done BOOLEAN, FOREIGN KEY(checklist_id) REFERENCES checklist(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS comment (id INTEGER PRIMARY KEY, trelloCommentId TEXT, card_id INTEGER, author_id INTEGER, message TEXT, added_datetime TEXT, addedInVersion TEXT, edited_datetime TEXT, editedInVersion TEXT, FOREIGN KEY(card_id) REFERENCES card(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS comment_attachment (id INTEGER PRIMARY KEY, comment_id INTEGER, attachment_id INTEGER, FOREIGN KEY(comment_id) REFERENCES comment(id) ON DELETE CASCADE, FOREIGN KEY(attachment_id) REFERENCES attachment(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS note (id INTEGER PRIMARY KEY, title TEXT, content TEXT);
CREATE TABLE IF NOT EXISTS note_attachment (id INTEGER PRIMARY KEY, note_id INTEGER, attachment_id INTEGER, FOREIGN KEY(note_id) REFERENCES note(id) ON DELETE CASCADE, FOREIGN KEY(attachment_id) REFERENCES attachment(id) ON DELETE CASCADE);
CREATE TABLE IF NOT EXISTS mindmap_thought (id INTEGER PRIMARY KEY, title TEXT, body TEXT, parent_id INTEGER, x REAL NOT NULL DEFAULT 0, y REAL NOT NULL DEFAULT 0, FOREIGN KEY(parent_id) REFERENCES mindmap_thought(id) ON DELETE SET NULL);
CREATE TABLE IF NOT EXISTS flow_chart (id INTEGER PRIMARY KEY, title TEXT, document TEXT);
CREATE TABLE IF NOT EXISTS card_link (id INTEGER PRIMARY KEY, from_card_id INTEGER NOT NULL, to_card_id INTEGER NOT NULL, kind TEXT NOT NULL, added_datetime TEXT, UNIQUE(from_card_id, to_card_id, kind), FOREIGN KEY(from_card_id) REFERENCES card(id) ON DELETE CASCADE, FOREIGN KEY(to_card_id) REFERENCES card(id) ON DELETE CASCADE);
-- Workspace-owned metadata. Unlike the local registry, this travels with the database.
CREATE TABLE IF NOT EXISTS workspace_setting (key TEXT PRIMARY KEY, value TEXT NOT NULL);

"#;
