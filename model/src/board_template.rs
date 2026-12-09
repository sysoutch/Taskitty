//! The default board template: the list columns and tags a new board starts with.
//!
//! One source for every way a board gets them: the desktop's "Import default lists" /
//! "Import default tags" presets (frontend) and the local API's `POST /v1/boards/create`
//! with `"template": "default"` (used by the CLI and the MCP `taskitty_create_board`, so an
//! agent setting up a new project gets exactly what the desktop would make). The data lives
//! in `frontend/res/templates/{lists,tags}.json` and is embedded at compile time.

use serde::Deserialize;

/// Column names, in board order.
pub const DEFAULT_LISTS_JSON: &str = include_str!("../../frontend/res/templates/lists.json");
/// Tags with their colors and, for the size tags, the estimated duration band.
pub const DEFAULT_TAGS_JSON: &str = include_str!("../../frontend/res/templates/tags.json");

/// The lists the board's workflow routing targets: a task marked done moves to `DONE_LIST`,
/// doing to `DOING_LIST`, on hold to `ON_HOLD_LIST`. Matched by name, never by position.
pub const DONE_LIST: &str = "Done";
pub const DOING_LIST: &str = "Doing";
pub const ON_HOLD_LIST: &str = "On Hold";

/// An 8-bit RGBA color as written in `tags.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct TemplateColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    #[serde(default = "opaque")]
    pub a: u8,
}

fn opaque() -> u8 {
    255
}

/// One tag of the default template (field names follow the Unity export in `tags.json`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct TemplateTag {
    pub name: String,
    pub color: TemplateColor,
    #[serde(default)]
    pub use_estimated_completion_duration: bool,
    #[serde(default)]
    pub min_estimated_completion_time: f64,
    #[serde(default)]
    pub min_estimated_completion_time_unit: Option<String>,
    #[serde(default)]
    pub max_estimated_completion_time: f64,
    #[serde(default)]
    pub max_estimated_completion_time_unit: Option<String>,
}

impl TemplateTag {
    /// `#rrggbb`, the form tags are stored with.
    pub fn hex_color(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.color.r, self.color.g, self.color.b)
    }
}

/// The default list names, in board order.
pub fn default_lists() -> Result<Vec<String>, String> {
    serde_json::from_str(DEFAULT_LISTS_JSON).map_err(|e| format!("default list template is invalid: {e}"))
}

/// The default tags, in template order.
pub fn default_tags() -> Result<Vec<TemplateTag>, String> {
    serde_json::from_str(DEFAULT_TAGS_JSON).map_err(|e| format!("default tag template is invalid: {e}"))
}

/// Resolves the three workflow routing targets (done, doing, on hold) among created lists by name.
pub fn workflow_targets(created: &[(String, i64)]) -> Option<(i64, i64, i64)> {
    let id_of = |name: &str| created.iter().find(|(list_name, _)| list_name == name).map(|(_, id)| *id);
    Some((id_of(DONE_LIST)?, id_of(DOING_LIST)?, id_of(ON_HOLD_LIST)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_keep_under_review_and_every_routing_lane() {
        let lists = default_lists().unwrap();
        for name in [DONE_LIST, "Under Review", DOING_LIST, "High Priority", "Normal Priority", ON_HOLD_LIST] {
            assert!(lists.iter().any(|l| l == name), "{name} missing from {lists:?}");
        }
        let created: Vec<(String, i64)> = lists.iter().enumerate().map(|(i, n)| (n.clone(), i as i64 + 1)).collect();
        assert!(workflow_targets(&created).is_some());
    }

    #[test]
    fn tags_hold_types_areas_and_sizes() {
        let tags = default_tags().unwrap();
        let named = |n: &str| tags.iter().find(|t| t.name == n).unwrap_or_else(|| panic!("{n} missing"));
        assert_eq!(named("Feature").hex_color(), "#ff9933");
        assert_eq!(named("Ultra short task").hex_color(), "#98fb98");
        let short = named("Short task");
        assert!(short.use_estimated_completion_duration);
        assert_eq!((short.min_estimated_completion_time, short.max_estimated_completion_time), (0.25, 1.0));
        assert_eq!(short.min_estimated_completion_time_unit.as_deref(), Some("hour"));
        assert!(!named("UI").use_estimated_completion_duration);
    }
}
