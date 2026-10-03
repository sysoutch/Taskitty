//! OS-vault backed credentials for the Blog Posts publisher.
//!
//! The WebView may receive a password only after an explicit load action so it
//! can make the existing HTTP Basic request. The secret is never written to a
//! Taskitty workspace, settings JSON, or returned by the status command.

use keyring::Entry;
use reqwest::Url;
use serde::{Deserialize, Serialize};

const KEYRING_SERVICE: &str = "Taskitty blog posts";
const RECORD_VERSION: u8 = 1;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlogCredentialStatus {
    pub username: Option<String>,
    pub has_application_password: bool,
    pub remember_mode: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedBlogCredentials {
    pub username: String,
    pub application_password: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct SavedBlogCredentials {
    version: u8,
    username: String,
    application_password: Option<String>,
}

fn endpoint_key(endpoint: &str) -> Result<String, String> {
    let mut url = Url::parse(endpoint.trim())
        .map_err(|_| "blog posts endpoint is not a valid URL".to_string())?;
    if url.host_str().is_none() {
        return Err("blog posts endpoint must be an http(s) URL".into());
    }
    if url.scheme() != "https" && !(url.scheme() == "http" && matches!(url.host_str(), Some("localhost") | Some("127.0.0.1"))) {
        return Err("saved blog credentials require HTTPS (HTTP is allowed only for localhost development)".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("put blog credentials in the username and password fields, not in the endpoint URL".into());
    }
    // URL fragments are never sent in HTTP requests and must not create a
    // second credential-vault slot for the same endpoint.
    url.set_fragment(None);
    Ok(url.into())
}

fn entry(endpoint: &str) -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, &endpoint_key(endpoint)?)
        .map_err(|error| format!("OS credential store is unavailable: {error}"))
}

fn load(endpoint: &str) -> Result<Option<SavedBlogCredentials>, String> {
    let entry = entry(endpoint)?;
    match entry.get_password() {
        Ok(value) => serde_json::from_str::<SavedBlogCredentials>(&value)
            .map(Some)
            .map_err(|_| "saved blog credentials could not be read; clear them and save again".to_string()),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(format!("could not read saved blog credentials: {error}")),
    }
}

fn status(record: Option<SavedBlogCredentials>) -> BlogCredentialStatus {
    match record {
        Some(record) if record.version == RECORD_VERSION => {
            let has_application_password = record.application_password.is_some();
            BlogCredentialStatus {
                username: Some(record.username),
                has_application_password,
                remember_mode: if has_application_password { "username_password" } else { "username" }.into(),
            }
        }
        _ => BlogCredentialStatus {
            username: None,
            has_application_password: false,
            remember_mode: "none".into(),
        },
    }
}

#[tauri::command]
pub fn blog_credential_status(endpoint: String) -> Result<BlogCredentialStatus, String> {
    load(&endpoint).map(status)
}

/// Loads the chosen endpoint's saved record only for an explicit UI action.
/// This is deliberately separate from `blog_credential_status`, whose payload
/// cannot reveal the application password.
#[tauri::command]
pub fn load_blog_credentials(endpoint: String) -> Result<Option<LoadedBlogCredentials>, String> {
    Ok(load(&endpoint)?.and_then(|record| {
        (record.version == RECORD_VERSION).then(|| LoadedBlogCredentials {
            username: record.username,
            application_password: record.application_password,
        })
    }))
}

#[tauri::command]
pub fn save_blog_credentials(
    endpoint: String,
    username: String,
    application_password: String,
    remember_mode: String,
) -> Result<BlogCredentialStatus, String> {
    let entry = entry(&endpoint)?;
    match remember_mode.as_str() {
        "none" => match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(status(None)),
            Err(error) => Err(format!("could not clear saved blog credentials: {error}")),
        },
        "username" => {
            if username.trim().is_empty() {
                return Err("enter a username before saving it".into());
            }
            save_record(entry, SavedBlogCredentials {
                version: RECORD_VERSION,
                username: username.trim().to_string(),
                application_password: None,
            })
        }
        "username_password" => {
            if username.trim().is_empty() || application_password.is_empty() {
                return Err("enter a username and application password before saving them".into());
            }
            save_record(entry, SavedBlogCredentials {
                version: RECORD_VERSION,
                username: username.trim().to_string(),
                application_password: Some(application_password),
            })
        }
        _ => Err("choose a valid blog credential remember option".into()),
    }
}

fn save_record(entry: Entry, record: SavedBlogCredentials) -> Result<BlogCredentialStatus, String> {
    let saved_status = status(Some(record.clone()));
    let encoded = serde_json::to_string(&record)
        .map_err(|error| format!("could not encode blog credentials: {error}"))?;
    entry.set_password(&encoded)
        .map_err(|error| format!("could not save blog credentials in the OS credential store: {error}"))?;
    Ok(saved_status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_key_rejects_embedded_credentials_and_removes_fragments() {
        assert!(endpoint_key("https://name:secret@example.com/api/posts").is_err());
        assert!(endpoint_key("http://example.com/api/posts").is_err());
        assert_eq!(endpoint_key("https://example.com/api/posts#compose").unwrap(), "https://example.com/api/posts");
    }

    #[test]
    fn status_never_contains_the_password() {
        let result = status(Some(SavedBlogCredentials {
            version: RECORD_VERSION,
            username: "writer".into(),
            application_password: Some("secret".into()),
        }));
        let json = serde_json::to_string(&result).unwrap();
        assert!(result.has_application_password);
        assert!(!json.contains("secret"));
    }
}
