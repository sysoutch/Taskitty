use serde::{Deserialize, Serialize};

/// A file/image attachment (`attachment` table). Mirrors `UR_TkAttachment`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attachment {
    pub id: i64,

    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// C# `description` (added in later Unity versions).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    // --- BLOB payloads ------------------------------------------------------
    /// Raw file bytes (`file` BLOB column); not fetched while loading boards.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<Vec<u8>>,
    /// Thumbnail image bytes (`thumbnailImage` BLOB column).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail_image: Option<Vec<u8>>,

    /// C# `isGif`.
    pub is_gif: bool,
    pub width: i64,
    pub height: i64,

    // --- File-system / asset references --------------------------------------
    /// C# `filePath` (relative unless `is_absolute_path`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file_path: String,
    /// C# `isAbsolutePath`.
    pub is_absolute_path: bool,
    /// Unity asset GUID (`assetGUID`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub asset_guid: String,
    /// External link target (if the attachment points at a URL).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,

    /// ISO-8601 UTC.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub added_datetime: String,
}
