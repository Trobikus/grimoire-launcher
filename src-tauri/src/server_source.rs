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
    github::{AssetInfo, ReleaseInfo, ReleaseNote},
};

/// Wie lange das Ergebnis einer Update-Prüfung als frisch gilt (wie bei GitHub).
const CACHE_TTL: Duration = Duration::from_secs(600);

fn platform() -> &'static str {
    crate::install::platform_name()
}

/// Produkt -> (Release, Patchnotizen dieser Version, Zeitpunkt des Abrufs).
type ReleaseCache = Mutex<HashMap<String, (ReleaseInfo, ReleaseNote, Instant)>>;

fn cache() -> &'static ReleaseCache {
    static CACHE: OnceLock<ReleaseCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Patchnotizen der Version, die die Website gerade ausliefert. Der Text ist leer, wenn sie keine mitliefert.
fn to_release_note(release: &ServerRelease) -> ReleaseNote {
    let (body, truncated) = crate::github::limit_note_text(release.notes.as_deref().unwrap_or_default());
    ReleaseNote { tag: release.version.clone(), name: None, published_at: release.published_at.clone(), body, truncated }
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
    fetch(auth, product_id, now_ms).map(|(info, _)| info)
}

/// Die Version, die die Website gerade ausliefert, mit ihren Patchnotizen (derselbe Abruf und Cache wie
/// [`latest`], also keine zusätzliche Anfrage). Blockiert (Netzwerk).
pub fn latest_note(auth: &AuthService, product_id: &str, now_ms: i64) -> Result<ReleaseNote, GameSourceError> {
    fetch(auth, product_id, now_ms).map(|(_, note)| note)
}

fn fetch(auth: &AuthService, product_id: &str, now_ms: i64) -> Result<(ReleaseInfo, ReleaseNote), GameSourceError> {
    if let Ok(map) = cache().lock()
        && let Some((info, note, at)) = map.get(product_id)
        && at.elapsed() < CACHE_TTL
    {
        return Ok((info.clone(), note.clone()));
    }
    let release = auth.game_release(product_id, platform(), now_ms)?;
    let note = to_release_note(&release);
    let info = to_release_info(release);
    if let Ok(mut map) = cache().lock() {
        map.insert(product_id.to_string(), (info.clone(), note.clone(), Instant::now()));
    }
    Ok((info, note))
}

/// Download freigeben lassen: immer frisch, nie aus dem Cache. Blockiert (Netzwerk).
pub fn download(auth: &AuthService, product_id: &str, now_ms: i64) -> Result<ServerDownload, GameSourceError> {
    auth.game_download(product_id, platform(), now_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::ServerFile;

    fn release(notes: Option<&str>) -> ServerRelease {
        ServerRelease {
            version: "v0.5.0".into(),
            published_at: Some("2027-01-02T10:00:00.000Z".into()),
            owned: true,
            file: ServerFile { name: "thalmyra-windows-x64.zip".into(), size: 10, sha256: "b".repeat(64) },
            notes: notes.map(str::to_string),
        }
    }

    #[test]
    fn the_note_of_the_website_release_carries_version_date_and_text() {
        let note = to_release_note(&release(Some("## Neu\n- Schmiede")));
        assert_eq!((note.tag.as_str(), note.body.as_str(), note.truncated), ("v0.5.0", "## Neu\n- Schmiede", false));
        assert_eq!(note.published_at.as_deref(), Some("2027-01-02T10:00:00.000Z"));
        let without = to_release_note(&release(None));
        assert_eq!(without.body, "", "ohne Notizen der Website bleibt der Text leer (dann zählt das GitHub-Release)");
    }
}
