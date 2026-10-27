//! Credential-backed connection settings and read-only workspace discovery for
//! the public shared-workspace service. The bearer token deliberately lives in
//! the operating system credential store, never in `workspaces.json`.

use keyring::Entry;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Duration};

const KEYRING_SERVICE: &str = "Taskitty shared workspace";
const KEYRING_LOGIN_SERVICE: &str = "Taskitty shared workspace login";
const UPLOAD_CHUNK_BYTES: usize = 1024 * 1024;
const MAX_ASSET_BYTES: usize = 50 * 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct SavedService {
    #[serde(default)]
    base_url: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineServiceSettings {
    pub base_url: String,
    pub has_token: bool,
    #[serde(default)]
    pub remembered_email: Option<String>,
    #[serde(default)]
    pub remember_mode: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedOnlineLogin {
    pub email: String,
    pub password: Option<String>,
    pub remember_mode: String,
}

fn login_entry(base_url: &str) -> Result<Entry, String> {
    Entry::new(KEYRING_LOGIN_SERVICE, base_url)
        .map_err(|error| format!("OS credential store is unavailable: {error}"))
}

fn read_remembered_login(base_url: &str) -> Option<RememberedOnlineLogin> {
    if base_url.is_empty() { return None; }
    login_entry(base_url).ok()?.get_password().ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
}

pub fn remembered_login(base_url: String) -> Option<RememberedOnlineLogin> {
    read_remembered_login(&base_url)
}

fn save_remembered_login(base_url: &str, email: &str, password: &str, mode: &str) -> Result<(), String> {
    let entry = login_entry(base_url)?;
    if mode == "none" {
        return match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(format!("could not clear saved shared-service login: {error}")),
        };
    }
    let saved = RememberedOnlineLogin {
        email: email.trim().to_string(),
        password: (mode == "email_password").then(|| password.to_string()),
        remember_mode: mode.to_string(),
    };
    let encoded = serde_json::to_string(&saved).map_err(|error| format!("could not encode saved login: {error}"))?;
    entry.set_password(&encoded).map_err(|error| format!("could not save login in the OS credential store: {error}"))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct OnlineWorkspace {
    pub id: String,
    pub name: String,
    pub revision: i64,
    pub role: String,
}

#[derive(Deserialize)]
struct RemoteSnapshot {
    id: String,
    name: String,
    revision: i64,
    snapshot_base64: String,
}
#[derive(Deserialize)]
struct UploadSession { id: String, chunk_bytes: usize }
#[derive(Deserialize)]
struct TokenResponse { token: String }

/// The server revision represented by a downloaded SQLite cache. This lives
/// next to the cache rather than in the workspace registry, so a cache can
/// never be uploaded against a revision it did not actually start from.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct CacheMetadata {
    revision: i64,
    /// Digest of the exact snapshot downloaded or successfully pushed at this
    /// revision. Old metadata has no digest and is intentionally not assumed
    /// clean when a pull could discard local work.
    #[serde(default)]
    snapshot_sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineWorkspaceFetch {
    pub workspace: OnlineWorkspace,
    pub local_revision: i64,
    pub remote_changed: bool,
}

#[derive(Deserialize)]
struct SharedAsset {
    sha256: String,
}

fn settings_path() -> PathBuf {
    crate::workspace::data_dir().join("online-service.json")
}

fn normalize_base_url(value: &str) -> Result<String, String> {
    let value = value.trim().trim_end_matches('/');
    let url = Url::parse(value).map_err(|_| "shared service URL is not valid".to_string())?;
    if url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {
        return Err("shared service URL must be an http(s) URL without credentials".into());
    }
    if url.scheme() != "https" && !(url.scheme() == "http" && matches!(url.host_str(), Some("localhost") | Some("127.0.0.1"))) {
        return Err("shared service URL must use HTTPS (HTTP is allowed only for localhost development)".into());
    }
    Ok(value.to_string())
}

fn load_saved() -> SavedService {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn token_entry(base_url: &str) -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, base_url)
        .map_err(|error| format!("OS credential store is unavailable: {error}"))
}

fn has_token(base_url: &str) -> bool {
    !base_url.is_empty() && token_entry(base_url).ok().and_then(|entry| entry.get_password().ok()).is_some_and(|value| !value.trim().is_empty())
}

pub fn settings() -> OnlineServiceSettings {
    let saved = load_saved();
    let login = read_remembered_login(&saved.base_url);
    OnlineServiceSettings {
        has_token: has_token(&saved.base_url),
        base_url: saved.base_url,
        remembered_email: login.as_ref().map(|login| login.email.clone()),
        remember_mode: login.map(|login| login.remember_mode).unwrap_or_else(|| "none".into()),
    }
}

pub fn save_settings(base_url: String, token: Option<String>) -> Result<OnlineServiceSettings, String> {
    let base_url = normalize_base_url(&base_url)?;
    let old = load_saved();
    if let Some(token) = token {
        let entry = token_entry(&base_url)?;
        if token.trim().is_empty() {
            match entry.delete_credential() { Ok(()) | Err(keyring::Error::NoEntry) => {}, Err(error) => return Err(format!("could not clear shared service token: {error}")) }
        } else {
            entry.set_password(token.trim()).map_err(|error| format!("could not save shared service token: {error}"))?;
        }
    }
    if old.base_url != base_url && !old.base_url.is_empty() {
        // A token belongs to its exact service URL. Do not copy it across hosts.
        let _ = token_entry(&old.base_url).and_then(|entry| match entry.delete_credential() { Ok(()) | Err(keyring::Error::NoEntry) => Ok(()), Err(error) => Err(format!("could not clear previous shared service token: {error}")) });
    }
    let path = settings_path();
    std::fs::create_dir_all(path.parent().ok_or("invalid shared-service settings path")?)
        .map_err(|error| format!("could not create Taskitty data folder: {error}"))?;
    let bytes = serde_json::to_vec_pretty(&SavedService { base_url })
        .map_err(|error| format!("could not encode shared service settings: {error}"))?;
    std::fs::write(&path, bytes)
        .map_err(|error| format!("could not save shared service settings: {error}"))?;
    Ok(settings())
}

/// Exchanges an account email and password over HTTPS for a short-lived bearer
/// token, then stores it in the operating-system credential vault. Depending on
/// the user's choice, the vault also remembers the email or email and password.
/// Passwords never appear in Taskitty settings or the workspace registry.
pub async fn login_and_save(base_url: String, email: String, password: String, remember_mode: String) -> Result<OnlineServiceSettings, String> {
    let base_url = normalize_base_url(&base_url)?;
    if email.trim().is_empty() || password.is_empty() {
        return Err("enter your account email and password".into());
    }
    if !matches!(remember_mode.as_str(), "none" | "email" | "email_password") {
        return Err("choose whether to remember the email and password".into());
    }
    let reply: TokenResponse = response(
        client()?.post(format!("{base_url}/v1/auth/login"))
            .json(&serde_json::json!({"email": email.trim(), "password": password})),
    ).await?;
    if reply.token.trim().is_empty() {
        return Err("shared service returned an empty sign-in token".into());
    }
    save_remembered_login(&base_url, email.trim(), &password, &remember_mode)?;
    save_settings(base_url, Some(reply.token))
}

pub fn sign_out() -> Result<OnlineServiceSettings, String> {
    let saved = load_saved();
    if !saved.base_url.is_empty() {
        let entry = token_entry(&saved.base_url)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {},
            Err(error) => return Err(format!("could not remove shared-service token: {error}")),
        }
    }
    Ok(settings())
}

fn configured_token() -> Result<(String, String), String> {
    let saved = load_saved();
    if saved.base_url.is_empty() { return Err("configure the shared service URL first".into()); }
    let token = token_entry(&saved.base_url)?.get_password()
        .map_err(|_| "sign in with your account email and password first".to_string())?;
    if token.trim().is_empty() { return Err("sign in with your account email and password first".into()); }
    Ok((saved.base_url, token))
}

fn client() -> Result<Client, String> {
    Client::builder().connect_timeout(Duration::from_secs(8)).timeout(Duration::from_secs(45)).build()
        .map_err(|error| format!("could not create shared service client: {error}"))
}

async fn response<T: serde::de::DeserializeOwned>(request: reqwest::RequestBuilder) -> Result<T, String> {
    let response = request.send().await.map_err(|error| format!("shared service is unreachable: {error}"))?;
    let status = response.status();
    let retry_after = response.headers().get(reqwest::header::RETRY_AFTER).and_then(|value| value.to_str().ok()).and_then(|value| value.parse::<u64>().ok());
    let body = response.text().await.map_err(|error| format!("could not read shared service response: {error}"))?;
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let wait = retry_after.map(|seconds| format!(" Retry after {seconds} seconds.")).unwrap_or_else(|| " Retry later; no delay was provided.".into());
        return Err(format!("shared service is rate-limiting this request.{wait}"));
    }
    if !status.is_success() { return Err(format!("shared service returned {status}: {}", body.chars().take(300).collect::<String>())); }
    serde_json::from_str(&body).map_err(|error| format!("shared service returned invalid JSON: {error}"))
}

pub async fn list_workspaces() -> Result<Vec<OnlineWorkspace>, String> {
    let (base_url, token) = configured_token()?;
    response(client()?.get(format!("{base_url}/v1/workspaces")).bearer_auth(token)).await
}

/// Fetches only the small workspace index, never the SQLite snapshot. This is
/// safe to call before a pull and tells the UI whether a download is needed.
pub async fn fetch_workspace(id: &str) -> Result<OnlineWorkspaceFetch, String> {
    let workspace = list_workspaces().await?.into_iter().find(|item| item.id == id)
        .ok_or_else(|| "this online workspace no longer exists or is not shared with this account".to_string())?;
    let local_revision = cached_revision(id)?;
    Ok(OnlineWorkspaceFetch {
        remote_changed: workspace.revision != local_revision,
        workspace,
        local_revision,
    })
}

/// Permanently removes a remote workspace owned by the signed-in user. This
/// deliberately does not touch its local cache or source SQLite file.
pub async fn delete_workspace(id: &str) -> Result<(), String> {
    let (base_url, token) = configured_token()?;
    let reply = client()?.delete(format!("{base_url}/v1/workspaces/{id}")).bearer_auth(token).send().await
        .map_err(|error| format!("shared service is unreachable: {error}"))?;
    if reply.status().is_success() { Ok(()) }
    else { let status = reply.status(); let body = reply.text().await.unwrap_or_default(); Err(format!("shared service returned {status}: {}", body.chars().take(300).collect::<String>())) }
}

pub async fn create_workspace(name: String, snapshot: Vec<u8>, initial_objects: &[(String, Vec<u8>)]) -> Result<OnlineWorkspace, String> {
    if name.trim().is_empty() { return Err("online workspace name cannot be empty".into()); }
    upload_workspace(snapshot, serde_json::json!({"name": name.trim()}), initial_objects).await
}

pub async fn push_workspace(id: &str, expected_revision: i64, snapshot: Vec<u8>) -> Result<OnlineWorkspace, String> {
    upload_workspace(snapshot, serde_json::json!({"workspace_id": id, "expected_revision": expected_revision}), &[]).await
}

fn is_asset_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Downloads one managed attachment object from the workspace manifest. The
/// digest is part of the request and is re-checked here, so a cache is only
/// ever filled with exactly the bytes its snapshot names.
pub async fn download_asset(id: &str, hash: &str) -> Result<Vec<u8>, String> {
    if !is_asset_hash(hash) { return Err("managed attachment has an invalid SHA-256 key".into()); }
    let (base_url, token) = configured_token()?;
    let reply = client()?.get(format!("{base_url}/v1/shared-workspaces/{id}/assets/{hash}")).bearer_auth(token).send().await
        .map_err(|error| format!("shared service is unreachable while downloading an attachment: {error}"))?;
    if !reply.status().is_success() {
        let status = reply.status();
        let body = reply.text().await.unwrap_or_default();
        return Err(format!("shared service rejected attachment download with {status}: {}", body.chars().take(300).collect::<String>()));
    }
    if reply.content_length().is_some_and(|len| len > MAX_ASSET_BYTES as u64) { return Err("managed attachment is larger than 50 MiB".into()); }
    let bytes = reply.bytes().await.map_err(|error| format!("could not download attachment: {error}"))?;
    if bytes.is_empty() || bytes.len() > MAX_ASSET_BYTES { return Err("managed attachment must be between 1 byte and 50 MiB".into()); }
    if format!("{:x}", Sha256::digest(&bytes)) != hash { return Err("downloaded attachment failed its integrity check".into()); }
    Ok(bytes.to_vec())
}

/// Uploads only managed attachment objects which are absent from the service
/// manifest. The snapshot commit that follows is validated server-side, so a
/// failed upload can never leave a published snapshot referring to a missing
/// object.
pub async fn upload_missing_assets(id: &str, objects: Vec<(String, Vec<u8>)>) -> Result<usize, String> {
    if objects.is_empty() { return Ok(0); }
    let (base_url, token) = configured_token()?;
    let existing: Vec<SharedAsset> = response(
        client()?.get(format!("{base_url}/v1/shared-workspaces/{id}/assets")).bearer_auth(&token),
    ).await?;
    let present = existing.into_iter().map(|asset| asset.sha256).collect::<std::collections::HashSet<_>>();
    let mut uploaded = 0;
    for (hash, bytes) in objects {
        if present.contains(&hash) { continue; }
        if !is_asset_hash(&hash) {
            return Err("managed attachment has an invalid SHA-256 key".into());
        }
        if bytes.is_empty() || bytes.len() > MAX_ASSET_BYTES {
            return Err("managed attachment must be between 1 byte and 50 MiB".into());
        }
        let reply = client()?.put(format!("{base_url}/v1/shared-workspaces/{id}/assets/{hash}"))
            .bearer_auth(&token)
            .body(bytes)
            .send()
            .await
            .map_err(|error| format!("shared service is unreachable while uploading an attachment: {error}"))?;
        if !reply.status().is_success() {
            let status = reply.status();
            let body = reply.text().await.unwrap_or_default();
            return Err(format!("shared service rejected attachment upload with {status}: {}", body.chars().take(300).collect::<String>()));
        }
        uploaded += 1;
    }
    Ok(uploaded)
}

async fn upload_workspace(snapshot: Vec<u8>, mut details: serde_json::Value, staged_objects: &[(String, Vec<u8>)]) -> Result<OnlineWorkspace, String> {
    if snapshot.is_empty() || snapshot.len() > 100 * 1024 * 1024 { return Err("workspace snapshot is too large (maximum 100 MiB)".into()); }
    let (base_url, token) = configured_token()?;
    details["total_bytes"] = serde_json::json!(snapshot.len());
    let session: UploadSession = response(client()?.post(format!("{base_url}/v1/workspace-uploads")).bearer_auth(&token).json(&details)).await?;
    for (hash, bytes) in staged_objects {
        if !is_asset_hash(hash) {
            return Err("managed attachment has an invalid SHA-256 key".into());
        }
        let reply = client()?.put(format!("{base_url}/v1/workspace-uploads/{}/assets/{hash}", session.id))
            .bearer_auth(&token)
            .body(bytes.clone())
            .send()
            .await
            .map_err(|error| format!("shared service is unreachable while staging an attachment: {error}"))?;
        if !reply.status().is_success() {
            let status = reply.status();
            let body = reply.text().await.unwrap_or_default();
            return Err(format!("shared service rejected staged attachment with {status}: {}", body.chars().take(300).collect::<String>()));
        }
    }
    let chunk_bytes = session.chunk_bytes.min(UPLOAD_CHUNK_BYTES).max(1);
    for (index, chunk) in snapshot.chunks(chunk_bytes).enumerate() {
        let reply = client()?.put(format!("{base_url}/v1/workspace-uploads/{}/chunks/{index}", session.id)).bearer_auth(&token).body(chunk.to_vec()).send().await
            .map_err(|error| format!("shared service is unreachable while uploading chunk {}: {error}", index + 1))?;
        if !reply.status().is_success() { let status = reply.status(); let body = reply.text().await.unwrap_or_default(); return Err(format!("shared service rejected upload chunk {} with {status}: {}", index + 1, body.chars().take(300).collect::<String>())); }
    }
    response(client()?.post(format!("{base_url}/v1/workspace-uploads/{}/complete", session.id)).bearer_auth(token)).await
}

pub async fn download_workspace(id: &str) -> Result<(OnlineWorkspace, Vec<u8>), String> {
    let (base_url, token) = configured_token()?;
    let snapshot: RemoteSnapshot = response(client()?.get(format!("{base_url}/v1/workspaces/{id}/snapshot")).bearer_auth(token)).await?;
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, snapshot.snapshot_base64)
        .map_err(|_| "shared service returned an invalid workspace snapshot".to_string())?;
    if bytes.is_empty() || bytes.len() > 100 * 1024 * 1024 { return Err("shared service snapshot has an invalid size".into()); }
    Ok((OnlineWorkspace { id: snapshot.id, name: snapshot.name, revision: snapshot.revision, role: String::new() }, bytes))
}

pub fn cache_path(id: &str) -> Result<PathBuf, String> {
    if id.len() != 36 || !id.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-') {
        return Err("shared workspace id is invalid".into());
    }
    Ok(crate::workspace::data_dir().join("online-workspaces").join(format!("{id}.sqlite")))
}

fn cache_metadata_path(id: &str) -> Result<PathBuf, String> {
    Ok(cache_path(id)?.with_extension("sync.json"))
}

fn cached_metadata(id: &str) -> Result<CacheMetadata, String> {
    let path = cache_metadata_path(id)?;
    let metadata: CacheMetadata = std::fs::read_to_string(&path)
        .map_err(|_| "this online cache has no revision metadata; download it again before syncing".to_string())
        .and_then(|text| serde_json::from_str(&text).map_err(|_| "this online cache has invalid revision metadata; download it again before syncing".to_string()))?;
    if metadata.revision < 1 {
        return Err("this online cache has an invalid revision; download it again before syncing".into());
    }
    Ok(metadata)
}

pub fn cached_revision(id: &str) -> Result<i64, String> {
    Ok(cached_metadata(id)?.revision)
}

fn snapshot_sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn cache_matches_snapshot(id: &str, bytes: &[u8]) -> Result<bool, String> {
    let metadata = cached_metadata(id)?;
    if metadata.snapshot_sha256.is_empty() {
        return Err("this online cache predates local-change tracking; push it or download it again before pulling remote changes".into());
    }
    Ok(metadata.snapshot_sha256 == snapshot_sha256(bytes))
}

pub fn save_cached_revision(id: &str, revision: i64, bytes: &[u8]) -> Result<(), String> {
    if revision < 1 { return Err("shared service returned an invalid workspace revision".into()); }
    let path = cache_metadata_path(id)?;
    let bytes = serde_json::to_vec(&CacheMetadata { revision, snapshot_sha256: snapshot_sha256(bytes) })
        .map_err(|error| format!("could not encode online cache revision: {error}"))?;
    std::fs::write(&path, bytes)
        .map_err(|error| format!("could not save online cache revision: {error}"))
}

pub fn replace_cache(id: &str, revision: i64, bytes: &[u8]) -> Result<PathBuf, String> {
    let cache = cache_path(id)?;
    let parent = cache.parent().ok_or("invalid online workspace cache path")?;
    std::fs::create_dir_all(parent).map_err(|error| format!("could not create online workspace cache folder: {error}"))?;
    let temp = cache.with_extension("sqlite.downloading");
    std::fs::write(&temp, bytes).map_err(|error| format!("could not write downloaded workspace: {error}"))?;
    if let Err(error) = crate::workspace::validate_taskitty_db(&temp) { let _ = std::fs::remove_file(&temp); return Err(format!("downloaded workspace is not a valid Taskitty database: {error}")); }
    if cache.exists() {
        let backup = cache.with_extension(format!("sqlite.backup-{}", chrono::Utc::now().format("%Y%m%d-%H%M%S")));
        std::fs::rename(&cache, backup).map_err(|error| format!("could not back up local online cache: {error}"))?;
    }
    std::fs::rename(&temp, &cache).map_err(|error| format!("could not activate downloaded workspace: {error}"))?;
    save_cached_revision(id, revision, bytes)?;
    Ok(cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetch_reply_uses_the_frontend_ipc_field_names() {
        let reply = OnlineWorkspaceFetch {
            workspace: OnlineWorkspace { id: "workspace-id".into(), name: "Shared".into(), revision: 4, role: "owner".into() },
            local_revision: 3,
            remote_changed: true,
        };

        let json = serde_json::to_value(reply).expect("fetch reply should serialize");
        assert_eq!(json["localRevision"], 3);
        assert_eq!(json["remoteChanged"], true);
        assert!(json.get("local_revision").is_none());
        assert!(json.get("remote_changed").is_none());
    }
}
