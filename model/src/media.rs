use serde::{Deserialize, Serialize};

/// One image in the workspace media library (card 71): an `attachment` row that
/// stores an inline image BLOB. The Blog studio lists these so a cover can be
/// uploaded once and reused across posts instead of re-picking the file every
/// time. Metadata only — full bytes are fetched per item for previews.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaItem {
    pub id: i64,
    pub name: String,

    /// ISO-8601 UTC (`addedDateTime`).
    pub added_datetime: String,

    /// Stored `file` BLOB size in bytes.
    pub size_bytes: i64,
}
