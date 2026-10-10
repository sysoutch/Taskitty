//! OS-vault backed credentials for the Blog Posts publisher.
//!
//! The WebView may receive a password only after an explicit load action so it
//! can make the existing HTTP Basic request. The secret is never written to a
//! Taskitty workspace, settings JSON, or returned by the status command.

use keyring::Entry;
use reqwest::{redirect::Policy, Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

const KEYRING_SERVICE: &str = "Taskitty blog posts";
const RECORD_VERSION: u8 = 1;
/// The posts endpoint is not a secret, but the credential vault keys every
/// record by it, so the endpoint itself has to survive restarts: without it a
/// fresh app can only look up the placeholder URL and reports "no saved
/// credentials" for records really in the vault. It lives beside the workspace
/// registry like the other connection settings (`voice-llm.json`,
/// `online-service.json`), never in the browser or the vault.
const CONNECTION_FILE: &str = "blog-connection.json";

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

/// The non-secret result returned to the Blog Posts studio after a successful
/// publish. Keeping this narrow prevents a remote service response from being
/// rendered or logged wholesale in the desktop UI.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlogPublishResult {
    pub slug: Option<String>,
    pub status: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct SavedBlogCredentials {
    version: u8,
    username: String,
    application_password: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedBlogConnection {
    version: u8,
    endpoint: String,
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

fn client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(30))
        // Credentials must never follow a redirect to a different endpoint.
        .redirect(Policy::none())
        .build()
        .map_err(|error| format!("could not prepare the blog request: {error}"))
}

fn failure_detail(body: &str) -> String {
    let Some(value) = serde_json::from_str::<Value>(body).ok() else {
        return body.trim().chars().take(500).collect::<String>();
    };
    let summary = value
        .get("error")
        .or_else(|| value.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("The server did not provide an error message");
    let details = value.get("details").and_then(Value::as_array).map(|items| {
        items.iter().filter_map(|item| {
            let path = item.get("path").and_then(Value::as_str)?;
            let message = item.get("message").and_then(Value::as_str).unwrap_or("is invalid");
            Some(format!("{path}: {message}"))
        }).collect::<Vec<_>>().join("; ")
    });
    match details {
        Some(details) if !details.is_empty() => format!("{summary} ({details})"),
        _ => summary.to_string(),
    }
}

/// Sends the documented post contract from the desktop sidecar. This avoids
/// WebView CORS policy while retaining the same HTTPS and Basic-auth rules as
/// the existing browser implementation.
pub async fn publish_with_credentials(
    endpoint: String,
    username: String,
    application_password: String,
    title: String,
    content: String,
    status: String,
    image: String,
    date: String,
) -> Result<BlogPublishResult, String> {
    let endpoint = endpoint_key(&endpoint)?;
    if title.trim().is_empty() || content.trim().is_empty() {
        return Err("title and content are required".into());
    }
    if username.trim().is_empty() || application_password.is_empty() {
        return Err("username and application password are required".into());
    }
    if !matches!(status.as_str(), "public" | "draft" | "private") {
        return Err("status must be public, draft or private".into());
    }
    let payload = json!({
        "title": title.trim(),
        "content": content,
        "image": image.trim(),
        "date": date.trim(),
        "status": status,
    });
    let response = client()?
        .post(&endpoint)
        .basic_auth(username.trim(), Some(application_password))
        .json(&payload)
        .send()
        .await
        .map_err(|error| format!("blog request failed: {error}"))?;
    let http_status = response.status();
    let body = response.text().await.map_err(|error| format!("could not read blog response: {error}"))?;
    if !http_status.is_success() {
        return Err(format!("Publishing failed ({}): {}", http_status.as_u16(), failure_detail(&body)));
    }
    let response: Value = serde_json::from_str(&body)
        .map_err(|_| "The post endpoint returned invalid JSON".to_string())?;
    let stored_status = response.get("status").and_then(Value::as_str).unwrap_or(&status);
    if stored_status != status {
        return Err(format!("The server saved this as {stored_status}, not the requested {status}. Check the deployed URageNet post route."));
    }
    Ok(BlogPublishResult {
        slug: response.get("slug").and_then(Value::as_str).filter(|slug| !slug.is_empty()).map(str::to_owned),
        status: stored_status.to_string(),
    })
}

/// Fetches the posts response from the desktop sidecar. Parsing remains in the
/// frontend so the browser preview and desktop retain one display parser.
pub async fn list_with_credentials(
    endpoint: String,
    username: String,
    application_password: String,
) -> Result<String, String> {
    let endpoint = endpoint_key(&endpoint)?;
    if username.trim().is_empty() || application_password.is_empty() {
        return Err("username and application password are required".into());
    }
    let response = client()?
        .get(&endpoint)
        .basic_auth(username.trim(), Some(application_password))
        .send()
        .await
        .map_err(|error| format!("blog request failed: {error}"))?;
    let http_status = response.status();
    let body = response.text().await.map_err(|error| format!("could not read blog response: {error}"))?;
    if !http_status.is_success() {
        return Err(format!("Fetching posts failed ({}): {}", http_status.as_u16(), failure_detail(&body)));
    }
    Ok(body)
}

fn settings_path() -> PathBuf {
    crate::workspace::data_dir().join(CONNECTION_FILE)
}

/// Encode the remembered endpoint. Kept separate from the file write so the
/// schema version and shape can be tested without touching the app data dir.
fn encode_connection(endpoint: String) -> Result<String, String> {
    serde_json::to_string_pretty(&SavedBlogConnection {
        version: RECORD_VERSION,
        endpoint: endpoint.trim().to_string(),
    })
        .map_err(|error| format!("could not encode blog connection settings: {error}"))
}

/// Decode remembered connection settings, ignoring records from other schema
/// versions and any malformed file so an old install simply starts unconfigured.
fn decode_connection(text: String) -> Option<String> {
    serde_json::from_str::<SavedBlogConnection>(&text)
        .ok()
        .filter(|saved| saved.version == RECORD_VERSION)
        .map(|saved| saved.endpoint.trim().to_string())
        .filter(|endpoint| !endpoint.is_empty())
}

/// Read the remembered endpoint from `path`. A missing, unreadable, or
/// malformed file simply means this app has never saved a connection.
fn load_settings(path: PathBuf) -> String {
    std::fs::read_to_string(path)
        .ok()
        .and_then(decode_connection)
        .unwrap_or_default()
}

/// Write the normalized endpoint to `path`, creating the data folder when a
/// first install has not made one yet. Returns exactly the normalization that
/// was stored, which is also the key the credential vault uses.
fn save_settings(path: PathBuf, endpoint: String) -> Result<String, String> {
    let endpoint = endpoint_key(&endpoint)?;
    let folder = path.parent().ok_or("invalid blog settings path".to_string())?;
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("could not create the Taskitty data folder: {error}"))?;
    let encoded = encode_connection(endpoint.clone())?;
    std::fs::write(&path, encoded.as_bytes())
        .map_err(|error| format!("could not save blog connection settings: {error}"))?;
    Ok(endpoint)
}

pub fn load_saved_endpoint() -> String {
    load_settings(settings_path())
}

/// Remember which endpoint the user is connecting to. The vault keys records by
/// the normalized URL, so saving the same normalization here is what lets the
/// next app start find the credentials that are already in the vault.
pub fn save_saved_endpoint(endpoint: String) -> Result<String, String> {
    save_settings(settings_path(), endpoint)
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

/// Vault lookup shared by the WebView command and the local API: reports only
/// whether a record exists, never the application password.
pub fn credential_status(endpoint: &str) -> Result<BlogCredentialStatus, String> {
    load(endpoint).map(status)
}

/// Vault lookup shared by the WebView command and the local API for an
/// explicit "load the saved record" action. The application password is
/// returned in memory only; nothing that calls this may log or persist it.
pub fn saved_credentials(endpoint: &str) -> Result<Option<LoadedBlogCredentials>, String> {
    Ok(load(endpoint)?.and_then(|record| (record.version == RECORD_VERSION).then(|| LoadedBlogCredentials {
        username: record.username,
        application_password: record.application_password,
    })))
}

#[tauri::command]
pub fn blog_credential_status(endpoint: String) -> Result<BlogCredentialStatus, String> {
    credential_status(&endpoint)
}

/// The endpoint the user connected to last time. The blog studio restores it on
/// open so the vault lookup after a restart uses the same key the credentials
/// were saved under; empty when the connection has never been saved.
#[tauri::command]
pub fn blog_saved_endpoint() -> String {
    load_saved_endpoint()
}

/// Remember the endpoint the user just typed, normalized exactly like the vault
/// key so the next app start looks the same record up.
#[tauri::command]
pub fn blog_save_endpoint(endpoint: String) -> Result<String, String> {
    save_saved_endpoint(endpoint)
}

/// Loads the chosen endpoint's saved record only for an explicit UI action.
/// This is deliberately separate from `blog_credential_status`, whose payload
/// cannot reveal the application password.
#[tauri::command]
pub fn load_blog_credentials(endpoint: String) -> Result<Option<LoadedBlogCredentials>, String> {
    saved_credentials(&endpoint)
}

#[tauri::command]
pub fn save_blog_credentials(
    endpoint: String,
    username: String,
    application_password: String,
    remember_mode: String,
) -> Result<BlogCredentialStatus, String> {
    let entry = entry(&endpoint)?;
    // Pin the endpoint alongside the record: the vault key is the endpoint, so
    // without remembering it a restarted app looks the record up by the
    // placeholder URL and reports "no saved credentials" for nothing saved.
    save_saved_endpoint(endpoint)?;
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

/// Desktop-only publishing route. The WebView passes the window-scoped
/// credential values through Tauri IPC, while the sidecar performs the HTTPS
/// request so a remote blog host's browser CORS policy cannot block it.
#[tauri::command]
pub async fn publish_blog_post(
    endpoint: String,
    username: String,
    application_password: String,
    title: String,
    content: String,
    status: String,
    image: String,
    date: String,
) -> Result<BlogPublishResult, String> {
    publish_with_credentials(endpoint, username, application_password, title, content, status, image, date).await
}

/// Desktop-only post listing companion to [`publish_blog_post`].
#[tauri::command]
pub async fn list_blog_posts(
    endpoint: String,
    username: String,
    application_password: String,
) -> Result<String, String> {
    list_with_credentials(endpoint, username, application_password).await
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

    #[test]
    fn remembered_endpoint_survives_a_restart_and_corrupt_files_are_ignored() {
        let endpoint = "https://demo.example.com/api/posts";
        let encoded = encode_connection(endpoint.into());
        assert_eq!(endpoint, decode_connection(encoded.unwrap()).unwrap());
        assert_eq!(String::new(), decode_connection("{ bad json".into()).unwrap_or_default());
        assert_eq!(
            String::new(),
            decode_connection(r#"{"version":2,"endpoint":"https://demo.example.com"}"#.into())
                .unwrap_or_default(),
        );
    }

    #[test]
    fn remembered_endpoint_is_stored_with_the_vault_key_normalization() {
        let typed = "https://demo.example.com/api/posts#draft";
        let key = endpoint_key(typed).unwrap();
        assert_eq!(key, decode_connection(encode_connection(key.clone()).unwrap()).unwrap());
    }

    #[test]
    fn connection_file_round_trips_under_a_data_dir() {
        // A private stand-in for the app data dir so the test never touches
        // whatever install happens to be active.
        let stamp = std::process::id();
        let dir = std::env::temp_dir().join(format!("taskitty-blog-connection-test-{stamp}"));
        std::fs::create_dir_all(dir.clone()).unwrap();
        let path = dir.clone().join(CONNECTION_FILE);

        // Saving normalizes exactly like the vault key and reads back the same.
        let typed = "https://demo.example.com/api/posts#draft";
        let saved = save_settings(path.clone(), typed.into()).unwrap();
        assert_eq!(endpoint_key(typed).unwrap(), saved);
        assert_eq!(saved, load_settings(path.clone()));

        // A first start that never saved a connection reads as empty, not an error.
        let missing = dir.join("never-written.json");
        assert_eq!(String::new(), load_settings(missing));

        // An interrupted write leaves a file that must not break the next start.
        std::fs::write(&path, "{ bad json".as_bytes()).unwrap();
        assert_eq!(String::new(), load_settings(path.clone()));
    }
}
