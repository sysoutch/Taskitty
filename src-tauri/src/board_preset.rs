//! Creating a board from the default template in one step: the board, its default lists with
//! the Done / Doing / On Hold workflow routing, and the default tags with their duration bands.
//!
//! It is what the desktop does with a new board's "Import default lists" and "Import default
//! tags" presets, done server-side for the local API (`POST /v1/boards/create` with
//! `"template": "default"`), so the CLI and the MCP `taskitty_create_board` can set up a new
//! project's "General" board. The template data comes from `taskitty_model::board_template`,
//! the same source the desktop presets read.

use taskitty_model::board_template::{default_lists, default_tags, workflow_targets};
use taskitty_model::Tag;

use crate::mutate;
use crate::sql::{Connection, Error};

/// What a template board was created with: every id, so callers never guess one.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateBoard {
    pub board_id: i64,
    /// (name, id) in board order.
    pub lists: Vec<(String, i64)>,
    /// (name, id) in template order.
    pub tags: Vec<(String, i64)>,
    /// Workflow routing targets: (done, doing, on hold) list ids.
    pub workflow: (i64, i64, i64),
}

/// Why a template board could not be made. Nothing is stored in either case.
#[derive(Debug)]
pub enum PresetError {
    /// The embedded template is broken (a build problem, not a request problem).
    Template(String),
    Storage(Error),
}

impl From<Error> for PresetError {
    fn from(value: Error) -> Self {
        Self::Storage(value)
    }
}

/// Creates `name` with the default lists, workflow routing and tags, all or nothing.
pub fn create_default_board(conn: &mut Connection, name: &str, description: Option<&str>) -> Result<TemplateBoard, PresetError> {
    let list_names = default_lists().map_err(PresetError::Template)?;
    let template_tags = default_tags().map_err(PresetError::Template)?;
    let tx = conn.transaction()?;
    let board_id = mutate::create_board(&tx, name, description)?;
    let mut lists = Vec::with_capacity(list_names.len());
    for list_name in list_names {
        let id = mutate::add_list(&tx, board_id, &list_name)?;
        lists.push((list_name, id));
    }
    let workflow = workflow_targets(&lists)
        .ok_or_else(|| PresetError::Template("the default list template has no Done, Doing or On Hold list".into()))?;
    mutate::save_board_workflow_rules(&tx, board_id, true, workflow.0, true, workflow.1, true, workflow.2)?;
    let mut tags = Vec::with_capacity(template_tags.len());
    for template in template_tags {
        let color = template.hex_color();
        let id = mutate::create_tag(&tx, board_id, &template.name, Some(&color))?;
        if template.use_estimated_completion_duration {
            mutate::save_tag(&tx, &Tag {
                id,
                board_id,
                name: template.name.clone(),
                color: Some(color),
                has_color: true,
                use_estimated_completion_duration: true,
                min_estimated_completion_time_unit: template.min_estimated_completion_time_unit.clone(),
                min_estimated_completion_time: template.min_estimated_completion_time,
                max_estimated_completion_time_unit: template.max_estimated_completion_time_unit.clone(),
                max_estimated_completion_time: template.max_estimated_completion_time,
                ..Default::default()
            })?;
        }
        tags.push((template.name, id));
    }
    tx.commit()?;
    Ok(TemplateBoard { board_id, lists, tags, workflow })
}
