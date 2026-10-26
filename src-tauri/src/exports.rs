//! Saving exports (Markdown, text, HTML, reports) straight into the user's
//! Downloads folder and revealing them in the system file manager.
//!
//! A WebView download gives the app no file path, so the "Show in Explorer"
//! toast action needs the desktop shell to write the file itself. Filenames
//! come from the UI and are untrusted: only a sanitised basename is used, the
//! directory is always the Downloads folder, existing files are never
//! overwritten, and reveal is limited to regular files directly inside it.

use std::path::{Path, PathBuf};

/// Hard cap for one export file; real exports are a few MB at most.
const MAX_EXPORT_BYTES: usize = 64 * 1024 * 1024;
const MAX_NAME_CHARS: usize = 120;

fn export_dir() -> Result<PathBuf, String> {
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .ok_or_else(|| "could not locate the Downloads folder".to_string())
}

/// Reduces a suggested filename to a safe basename: no directories, no
/// reserved characters, no leading dots, bounded length, never empty.
pub fn sanitize_export_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut cleaned: String = base
        .chars()
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    cleaned = cleaned.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).to_string();
    if cleaned.chars().count() > MAX_NAME_CHARS {
        let (stem, ext) = split_ext(&cleaned);
        let keep = MAX_NAME_CHARS.saturating_sub(ext.chars().count() + 1).max(1);
        let stem: String = stem.chars().take(keep).collect();
        cleaned = if ext.is_empty() { stem } else { format!("{stem}.{ext}") };
    }
    // Windows device names are invalid as file stems regardless of extension.
    let stem_upper = split_ext(&cleaned).0.to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem_upper.as_str())
        || ((stem_upper.starts_with("COM") || stem_upper.starts_with("LPT"))
            && stem_upper.len() == 4
            && stem_upper.as_bytes()[3].is_ascii_digit());
    if cleaned.is_empty() || reserved {
        cleaned = format!("taskitty-export-{cleaned}");
        if cleaned.ends_with('-') {
            cleaned.push_str("file.txt");
        }
    }
    cleaned
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

/// First free `name`, `name (1)`, `name (2)`… in `dir`.
fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = split_ext(name);
    (1..10_000)
        .map(|n| dir.join(if ext.is_empty() { format!("{stem} ({n})") } else { format!("{stem} ({n}).{ext}") }))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Writes one export into Downloads and returns the saved path.
#[tauri::command]
pub fn save_export_file(filename: String, content: String) -> Result<String, String> {
    if content.len() > MAX_EXPORT_BYTES {
        return Err("export is too large to save".into());
    }
    let dir = export_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not open the Downloads folder: {e}"))?;
    let path = unique_path(&dir, &sanitize_export_name(&filename));
    // create_new: never overwrite a file that appeared between the check and the write.
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("could not save export: {e}"))?;
    file.write_all(content.as_bytes()).map_err(|e| format!("could not save export: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// Selects a previously saved export in the file manager. Only regular files
/// directly inside the Downloads folder are accepted, so this can never be
/// used to open or launch arbitrary paths.
#[tauri::command]
pub fn reveal_export_file(path: String) -> Result<(), String> {
    let target = std::fs::canonicalize(&path).map_err(|_| "the exported file no longer exists".to_string())?;
    let dir = std::fs::canonicalize(export_dir()?).map_err(|e| format!("could not open the Downloads folder: {e}"))?;
    if !target.is_file() || target.parent() != Some(dir.as_path()) {
        return Err("only exports saved in Downloads can be shown".into());
    }
    #[cfg(windows)]
    {
        // `\\?\` verbatim prefixes from canonicalize confuse explorer's /select.
        let shown = target.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        std::process::Command::new("explorer.exe")
            .arg(format!("/select,{shown}"))
            .spawn()
            .map_err(|e| format!("could not open Explorer: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg("-R")
        .arg(&target)
        .spawn()
        .map_err(|e| format!("could not open Finder: {e}"))?;
    #[cfg(all(unix, not(target_os = "macos")))]
    std::process::Command::new("xdg-open")
        .arg(&dir)
        .spawn()
        .map_err(|e| format!("could not open the file manager: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_directories_and_traversal() {
        assert_eq!(sanitize_export_name("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_export_name(r"C:\Windows\evil.md"), "evil.md");
        assert_eq!(sanitize_export_name(".."), "taskitty-export-file.txt");
    }

    #[test]
    fn replaces_reserved_characters_and_dots() {
        assert_eq!(sanitize_export_name("a<b>:c?.md"), "a_b__c_.md");
        assert_eq!(sanitize_export_name(".hidden.md"), "hidden.md");
        assert_eq!(sanitize_export_name("name.md. "), "name.md");
    }

    #[test]
    fn avoids_windows_device_names_and_empty() {
        assert_eq!(sanitize_export_name("CON.md"), "taskitty-export-CON.md");
        assert_eq!(sanitize_export_name("com1.txt"), "taskitty-export-com1.txt");
        assert_eq!(sanitize_export_name(""), "taskitty-export-file.txt");
    }

    #[test]
    fn bounds_length_keeping_extension() {
        let long = format!("{}.md", "x".repeat(400));
        let out = sanitize_export_name(&long);
        assert!(out.chars().count() <= MAX_NAME_CHARS);
        assert!(out.ends_with(".md"));
    }

    #[test]
    fn unique_path_never_reuses_existing_names() {
        let dir = std::env::temp_dir().join(format!("tk-export-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.md"), "1").unwrap();
        std::fs::write(dir.join("a (1).md"), "2").unwrap();
        assert_eq!(unique_path(&dir, "a.md"), dir.join("a (2).md"));
        assert_eq!(unique_path(&dir, "b.md"), dir.join("b.md"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
