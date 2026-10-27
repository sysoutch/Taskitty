//! Online service: login, online workspaces and their sync, plus blog
//! credentials and publishing.

use super::*;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlogCredentialStatus {
    pub username: Option<String>,
    pub has_application_password: bool,
    pub remember_mode: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedBlogCredentials {
    pub username: String,
    pub application_password: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlogPublishResult {
    pub slug: Option<String>,
    pub status: String,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineServiceSettings {
    pub base_url: String,
    pub has_token: bool,
    #[serde(default)]
    pub remembered_email: Option<String>,
    #[serde(default)]
    pub remember_mode: String,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedOnlineLogin {
    pub email: String,
    pub password: Option<String>,
    pub remember_mode: String,
}

#[derive(Clone, Debug, serde::Deserialize)]
pub struct OnlineWorkspace {
    pub id: String,
    pub name: String,
    pub revision: i64,
    pub role: String,
}

pub async fn online_service_settings() -> Result<OnlineServiceSettings, String> {
    invoke("online_service_settings", Map::new()).await
}

pub async fn blog_credential_status(endpoint: String) -> Result<BlogCredentialStatus, String> {
    invoke("blog_credential_status", one("endpoint", Value::String(endpoint))).await
}

/// The posts endpoint remembered from previous runs ("" when never saved).
/// Desktop-only: the browser build has no app data dir to read it from.
pub async fn blog_saved_endpoint() -> Result<String, String> {
    invoke("blog_saved_endpoint", Map::new()).await
}

/// Normalize and remember the posts endpoint so the next app start can look the
/// vault record up by the same key.
pub async fn blog_save_endpoint(endpoint: String) -> Result<String, String> {
    invoke("blog_save_endpoint", one("endpoint", Value::String(endpoint))).await
}

pub async fn load_blog_credentials(endpoint: String) -> Result<Option<LoadedBlogCredentials>, String> {
    invoke("load_blog_credentials", one("endpoint", Value::String(endpoint))).await
}

pub async fn save_blog_credentials(
    endpoint: String,
    username: String,
    application_password: String,
    remember_mode: String,
) -> Result<BlogCredentialStatus, String> {
    let mut args = Map::new();
    args.insert("endpoint".into(), Value::String(endpoint));
    args.insert("username".into(), Value::String(username));
    args.insert("applicationPassword".into(), Value::String(application_password));
    args.insert("rememberMode".into(), Value::String(remember_mode));
    invoke("save_blog_credentials", args).await
}

/// Publishes through the native sidecar. The remote blog host therefore sees a
/// normal desktop HTTP request instead of a Tauri-WebView request that may be
/// rejected by its browser CORS policy.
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
    let mut args = Map::new();
    args.insert("endpoint".into(), Value::String(endpoint));
    args.insert("username".into(), Value::String(username));
    args.insert("applicationPassword".into(), Value::String(application_password));
    args.insert("title".into(), Value::String(title));
    args.insert("content".into(), Value::String(content));
    args.insert("status".into(), Value::String(status));
    args.insert("image".into(), Value::String(image));
    args.insert("date".into(), Value::String(date));
    invoke("publish_blog_post", args).await
}

/// Lists posts through the native sidecar; the caller parses the response with
/// the same defensive display parser used by the browser preview.
pub async fn list_blog_posts(
    endpoint: String,
    username: String,
    application_password: String,
) -> Result<String, String> {
    let mut args = Map::new();
    args.insert("endpoint".into(), Value::String(endpoint));
    args.insert("username".into(), Value::String(username));
    args.insert("applicationPassword".into(), Value::String(application_password));
    invoke("list_blog_posts", args).await
}

pub async fn save_online_service_settings(
    base_url: String,
    token: Option<String>,
) -> Result<OnlineServiceSettings, String> {
    let mut args = Map::new();
    args.insert("baseUrl".into(), Value::String(base_url));
    if let Some(token) = token {
        args.insert("token".into(), Value::String(token));
    }
    invoke("save_online_service_settings", args).await
}

/// Signs in with the account email/password over HTTPS. The credential vault
/// stores the token and, if selected, the email or email and password.
pub async fn login_online_service(
    base_url: String,
    email: String,
    password: String,
    remember_mode: String,
) -> Result<OnlineServiceSettings, String> {
    let mut args = Map::new();
    args.insert("baseUrl".into(), Value::String(base_url));
    args.insert("email".into(), Value::String(email));
    args.insert("password".into(), Value::String(password));
    args.insert("rememberMode".into(), Value::String(remember_mode));
    invoke("login_online_service", args).await
}

pub async fn online_saved_login(base_url: String) -> Result<Option<RememberedOnlineLogin>, String> {
    invoke("online_saved_login", one("baseUrl", Value::String(base_url))).await
}

pub async fn logout_online_service() -> Result<OnlineServiceSettings, String> {
    invoke("logout_online_service", Map::new()).await
}

pub async fn list_online_workspaces() -> Result<Vec<OnlineWorkspace>, String> {
    invoke("list_online_workspaces", Map::new()).await
}

pub async fn create_online_workspace(
    name: String,
    source_workspace_path: String,
) -> Result<WorkspaceEntry, String> {
    let mut args = Map::new();
    args.insert("name".into(), Value::String(name));
    args.insert(
        "sourceWorkspacePath".into(),
        Value::String(source_workspace_path),
    );
    invoke("create_online_workspace", args).await
}

pub async fn open_online_workspace(workspace_id: String) -> Result<WorkspaceEntry, String> {
    invoke(
        "open_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

pub async fn delete_online_workspace(workspace_id: String) -> Result<(), String> {
    invoke(
        "delete_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

/// Makes a managed cache into an ordinary named local workspace. This is local
/// only: the backend does not contact a service or derive ownership from its
/// technical cache folder name.
pub async fn promote_online_cache_to_local(
    workspace_id: String,
    local_name: String,
    archive_existing: bool,
) -> Result<WorkspaceEntry, String> {
    let mut args = one("workspaceId", Value::String(workspace_id));
    args.insert("localName".into(), Value::String(local_name));
    args.insert("archiveExisting".into(), Value::Bool(archive_existing));
    invoke("promote_online_cache_to_local", args).await
}

pub async fn push_online_workspace(workspace_id: String) -> Result<OnlineWorkspace, String> {
    invoke(
        "push_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineWorkspaceFetch {
    pub workspace: OnlineWorkspace,
    pub local_revision: i64,
    pub remote_changed: bool,
}

/// Reads only the shared service revision; it does not download a snapshot.
pub async fn fetch_online_workspace(workspace_id: String) -> Result<OnlineWorkspaceFetch, String> {
    invoke(
        "fetch_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

/// Safely downloads a newer snapshot. The backend rejects it if local and
/// remote changes coexist, rather than silently replacing either copy.
pub async fn pull_online_workspace(workspace_id: String) -> Result<OnlineWorkspace, String> {
    invoke(
        "pull_online_workspace",
        one("workspaceId", Value::String(workspace_id)),
    )
    .await
}

/// Uploads the active workspace only when it is an online cache. `None` means
/// the active workspace is local, which is a deliberate no-op.
pub async fn sync_active_online_workspace() -> Result<Option<OnlineWorkspace>, String> {
    invoke("sync_active_online_workspace", Map::new()).await
}
