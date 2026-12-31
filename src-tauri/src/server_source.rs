//! Spiele von der Website statt von GitHub (siehe docs/GAME_DOWNLOADS.md).
//!
//! Spiele des Kontosystems (`game_session::product_for_repo`) werden über das Konto von `grimoire-interactive.de`
//! geladen: Der Server prüft Anmeldung und Besitz und liefert die Datei aus einem privaten Speicher. Was der Server
//! liefert, wird trotzdem nicht geglaubt: Das signierte Paketmanifest kommt mit, und `trust::TrustManager` prüft
//! Signatur, Herausgeber, Spiel, Version, Größe und SHA-256 genau wie bei einem GitHub-Release.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use crate::{
    auth::{AuthService, GameSourceError, ServerDownload, ServerRelease},
    github::{AssetInfo, ReleaseInfo},
};

/// Wie lange das Ergebnis einer Update-Prüfung als frisch gilt (wie bei GitHub).
const CACHE_TTL: Duration = Duration::from_secs(600);

fn platform() -> &'static str {
    crate::install::platform_name()
}

fn cache() -> &'static Mutex<HashMap<String, (ReleaseInfo, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (ReleaseInfo, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// In die Form, die die Oberfläche für GitHub-Releases schon kennt. Die Datei hat hier keine Adresse:
/// einen Download-Link gibt es erst bei der Installation, und er erreicht die Oberfläche nie.
fn to_release_info(release: ServerRelease) -> ReleaseInfo {
    ReleaseInfo {
        tag: release.version,
        name: None,
        published_at: release.published_at,
        asset: Some(AssetInfo {
            name: release.file.name,
            size: release.file.size,
            url: String::new(),
            sha256: Some(release.file.sha256),
        }),
        asset_count: 1,
    }
}

/// Neueste Version eines Spiels auf der Website (Update-Prüfung, mit 10-Minuten-Cache). Blockiert (Netzwerk).
pub fn latest(auth: &AuthService, product_id: &str, now_ms: i64) -> Result<ReleaseInfo, GameSourceError> {
    if let Ok(map) = cache().lock()
        && let Some((info, at)) = map.get(product_id)
        && at.elapsed() < CACHE_TTL
    {
        return Ok(info.clone());
    }
    let info = to_release_info(auth.game_release(product_id, platform(), now_ms)?);
    if let Ok(mut map) = cache().lock() {
        map.insert(product_id.to_string(), (info.clone(), Instant::now()));
    }
    Ok(info)
}

/// Download freigeben lassen: immer frisch, nie aus dem Cache. Blockiert (Netzwerk).
pub fn download(auth: &AuthService, product_id: &str, now_ms: i64) -> Result<ServerDownload, GameSourceError> {
    auth.game_download(product_id, platform(), now_ms)
}
