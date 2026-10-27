//! Android companion endpoint: pairing and paired devices.

use super::*;

// ---------------------------------------------------------------------------
// Android companion endpoint: pairing + offline sync (task 194)
//
// Device tokens are deliberately never returned here — they appear only once,
// on the phone's pairing page. The desktop UI manages the opt-in LAN listener,
// the one-time pairing code and the paired-device registry.
// ---------------------------------------------------------------------------

/// A paired companion device as reported by the companion commands (no token).
#[derive(Clone, serde::Deserialize)]
pub struct CompanionDeviceView {
    pub id: String,
    pub name: String,
    pub created_at: String,
    #[serde(default)]
    pub last_seen_at: Option<String>,
}

/// Snapshot of the opt-in Android companion endpoint (task 194).
#[derive(Clone, serde::Deserialize)]
pub struct CompanionStatus {
    pub enabled: bool,
    /// Active transport: `"lan"` (plain HTTP) or `"tls"` (self-signed certificate).
    #[serde(default)]
    pub mode: String,
    pub bind_address: String,
    pub port: u16,
    /// LAN URL phones connect to once the endpoint is enabled and the server runs.
    pub url: String,
    #[serde(default)]
    pub tls_fingerprint: Option<String>,
    /// One-time pairing code currently on offer (display form), if any.
    #[serde(default)]
    pub pairing_code: Option<String>,
    /// QR SVG encoding the pairing URL; present while a code is on offer.
    #[serde(default)]
    pub qr_svg: Option<String>,
    #[serde(default)]
    pub devices: Vec<CompanionDeviceView>,
}

pub async fn companion_status() -> Result<CompanionStatus, String> {
    invoke("companion_status", Map::new()).await
}
/// `mode` selects the transport: `"lan"` (plain HTTP) or `"tls"` (self-signed certificate).
pub async fn companion_set_enabled(enabled: bool, mode: &str) -> Result<CompanionStatus, String> {
    let mut args = one("enabled", serde_json::json!(enabled));
    args.insert("mode".to_string(), Value::String(mode.to_string()));
    invoke("companion_set_enabled", args).await
}
pub async fn companion_pairing_start() -> Result<CompanionStatus, String> {
    invoke("companion_pairing_start", Map::new()).await
}
pub async fn companion_pairing_cancel() -> Result<CompanionStatus, String> {
    invoke("companion_pairing_cancel", Map::new()).await
}
pub async fn companion_device_revoke(device_id: &str) -> Result<CompanionStatus, String> {
    invoke(
        "companion_device_revoke",
        one("deviceId", Value::String(device_id.to_string())),
    )
    .await
}
