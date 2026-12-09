//! Taskitty domain model.
//!
//! Ported from the Unity C# classes `UR_TkBoard`, `UR_TkList` (a "list" is a
//! kanban column), `UR_TkTask` (a card in the SQLite schema), `UR_TkTag`,
//! `UR_TkMember`, `UR_TkChecklist`, `UR_TkTodo`, `UR_TkComment`,
//! `UR_TkMilestone(Category)`, `UR_TkAttachment` and `UR_TkNote`.
//!
//! Field names mirror the SQLite column names used by Unity's
//! `UR_TkDatabaseManager` (snake_case here, camelCase in SQL) so that boards
//! saved by the Rust app stay readable by the original app and vice versa.
//!
//! Conventions:
//! - IDs are `i64` (SQLite INTEGER PRIMARY KEY).
//! - Positions/ordering columns are dense non-negative integers (`position`).
//! - Datetimes are ISO-8601 UTC strings, e.g. `"2026-08-26T12:30:00.000Z"`.
//!   `None` means "no date" (NULL in the database).
//! - BLOB columns (`avatar`, `file`, `thumbnailImage`) are modelled as
//!   `Option<Vec<u8>>`; v0.1 does not fetch them while loading a board.

pub mod attachment;
pub mod board;
pub mod board_template;
pub mod calendar;
pub mod checklist;
pub mod comment;
pub mod filter;
pub mod flowchart;
pub mod flowchart_doc;
pub mod graph;
pub mod graph_layout;
pub mod link;
pub mod list;
pub mod markdown;
pub mod media;
pub mod member;
pub mod mindmap;
pub mod mindmap_tree;
pub mod milestone;
pub mod note;
pub mod outlook;
pub mod report;
pub mod tag;
pub mod task;
pub mod tk_ref;

pub use attachment::Attachment;
pub use board::Board;
pub use calendar::CalendarTask;
pub use checklist::{Checklist, Todo};
pub use comment::Comment;
pub use filter::{day_prefix, search_words, CardFilter, DueMode, FilterSection, GroupField, GroupPeriod, GroupPreset, PageFilter, SearchFields};
pub use flowchart::FlowChart;
pub use graph::{ConnectionGraph, EdgeKind, GraphEdge, GraphFilter, GraphNode, NodeKind, TaskState, DEFAULT_MAX_NODES};
pub use link::{MentionRef, TaskLink, TaskLinkKind, TaskMentions};
pub use list::List;
pub use markdown::{render_board, render_board_lists, render_changelog, render_list, render_scope, render_task, ExportFormat, ExportScope};
pub use media::MediaItem;
pub use member::{find_mention_range, is_mention_word_char, text_mentions, MentionEntry, Member};
pub use mindmap::MindMapThought;
pub use milestone::{Milestone, MilestoneCategory, TemplateCategory, TemplateMilestone};
pub use note::Note;
pub use outlook::OutlookTask;
pub use report::{report_text, ReportFilter, ReportKind, ReportTask};
pub use tag::Tag;
pub use task::{parse_todo_lines, Task};
