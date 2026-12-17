//! Versioniertes Paketmanifest (Manifest-Version 1) und Hülle für signierte Dokumente.

use serde::{Deserialize, Serialize};

pub const MANIFEST_VERSION: u32 = 1;

/// Signierte Hülle. Signiert werden exakt die UTF-8-Bytes von `payload`
/// (ein JSON-Text) – dadurch ist keine Kanonisierung nötig.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedEnvelope {
    pub payload: String,
    pub signature: SignatureInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureInfo {
    /// Immer `ed25519`.
    pub algorithm: String,
    pub key_id: String,
    /// Base64 (Standard) der 64-Byte-Signatur.
    pub signature: String,
}

/// Inhalt des signierten Paketmanifests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackageManifest {
    pub manifest_version: u32,
    pub package_id: String,
    pub game_id: String,
    pub publisher_id: String,
    pub version: String,
    /// `windows`, `linux` oder `macos`.
    pub platform: String,
    /// `zip`, `tar.gz`, `tar`, `exe` oder `nsis`.
    pub archive_format: String,
    /// Dateiname des Assets im Release; die Download-URL stammt aus dem Release, nicht aus dem Manifest.
    pub asset_name: String,
    pub download_url: Option<String>,
    pub sha256: String,
    pub size: u64,
}

impl PackageManifest {
    /// Wie das Asset laut Dateiendung heißen müsste.
    pub fn format_of(asset_name: &str) -> Option<&'static str> {
        let n = asset_name.to_lowercase();
        if n.ends_with(".zip") {
            Some("zip")
        } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") {
            Some("tar.gz")
        } else if n.ends_with(".tar") {
            Some("tar")
        } else if n.ends_with("-setup.exe") || n.ends_with("_setup.exe") {
            Some("nsis")
        } else if n.ends_with(".exe") || n.ends_with(".appimage") {
            Some("exe")
        } else {
            None
        }
    }
}
