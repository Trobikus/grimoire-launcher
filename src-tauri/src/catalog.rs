//! Katalog verfügbarer Spiele für den Store-Tab im Launcher.
//!
//! Enthält einen fest integrierten Startkatalog (Ashen Crown, Archiv des Vergessens, THALMYRA)
//! und lädt optional zur Laufzeit eine `catalog.json` aus
//! dem Repository `Trobikus/launcher-catalog` nach. Bei Netzwerkproblemen oder Fehlern
//! fällt der Launcher geräuschlos auf den eingebauten Katalog zurück.

use serde::{Deserialize, Serialize};
use std::time::Duration;

const REMOTE_CATALOG_URL: &str =
    "https://raw.githubusercontent.com/Trobikus/launcher-catalog/main/catalog.json";
const USER_AGENT: &str = concat!("Grimoire-Launcher/", env!("CARGO_PKG_VERSION"));
const TIMEOUT: Duration = Duration::from_secs(5);

/// Ein Eintrag im Store-Katalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogEntry {
    pub owner: String,
    pub name: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub asset_pattern: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
}

/// Fest eingebauter Startkatalog der Spiele von Grimoire Interactive.
pub fn builtin_catalog() -> Vec<CatalogEntry> {
    vec![
        CatalogEntry {
            owner: "Trobikus".into(),
            name: "ashen-crown".into(),
            title: "Ashen Crown".into(),
            description: "An incremental dark-fantasy idle RPG — 5 continents, 50 areas, a 217-node skill tree, a forge, and 12-slot combat.".into(),
            asset_pattern: None,
            cover_url: Some("https://raw.githubusercontent.com/Trobikus/ashen-crown/main/app-icon.png".into()),
        },
        CatalogEntry {
            owner: "Trobikus".into(),
            name: "archiv-des-vergessens-2".into(),
            title: "Archiv des Vergessens".into(),
            description: "Ein atmosphärisches, hybrides Idle-RPG, das Erinnerung, Vergessen und Zeit in den Mittelpunkt stellt.".into(),
            asset_pattern: Some("archiv-des-vergessens-2.zip".into()),
            cover_url: Some("https://raw.githubusercontent.com/Trobikus/archiv-des-vergessens-2/main/docs/assets/banner.png".into()),
        },
        CatalogEntry {
            owner: "Trobikus".into(),
            name: "thalmyra".into(),
            title: "THALMYRA".into(),
            description: "Voxel-Fantasy-RPG in der dritten Person: eine endlose, veränderbare Welt mit Abbau, Handwerk, Kampf, Quests und Fraktionen.".into(),
            asset_pattern: Some("thalmyra-windows-x64.zip".into()),
            cover_url: Some("https://raw.githubusercontent.com/Trobikus/thalmyra/main/cover.png".into()),
        },
    ]
}

/// Führt den eingebauten Katalog mit entfernten Einträgen zusammen.
/// Vorhandene Einträge (gleicher Owner und Name, case-insensitive) werden überschrieben,
/// neue Einträge hinten angehängt.
pub fn merge_catalogs(builtin: Vec<CatalogEntry>, remote: Vec<CatalogEntry>) -> Vec<CatalogEntry> {
    let mut result = builtin;
    for item in remote {
        let pos = result.iter().position(|e| {
            e.owner.eq_ignore_ascii_case(&item.owner) && e.name.eq_ignore_ascii_case(&item.name)
        });
        match pos {
            Some(idx) => {
                result[idx] = item;
            }
            None => {
                result.push(item);
            }
        }
    }
    result
}

/// Unterstützte Katalog-Schemaversion.
pub const CATALOG_SCHEMA_VERSION: u32 = 1;
/// Erlaubte Hosts für Cover-URLs in entfernten Katalogen (immer HTTPS).
const COVER_HOSTS: [&str; 3] = [
    "raw.githubusercontent.com",
    "objects.githubusercontent.com",
    "grimoire-interactive.de",
];

/// Inhalt eines signierten Katalogs (Nutzlast der `SignedEnvelope`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CatalogDocument {
    #[serde(rename = "schemaVersion")]
    _schema_version: u32,
    games: Vec<RemoteEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RemoteEntry {
    publisher_id: String,
    #[serde(flatten)]
    entry: CatalogEntry,
}

fn valid_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !s.starts_with('.')
}

fn valid_cover_url(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else {
        return false;
    };
    u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && u.port().is_none()
        && u.host_str().is_some_and(|h| COVER_HOSTS.contains(&h))
}

/// Validiert einen Katalogeintrag. Der Katalog darf nur beschreiben, *welches* GitHub-Repo ein Spiel ist –
/// keine Pfade, keine Befehle.
pub fn validate_entry(e: &CatalogEntry) -> Result<(), String> {
    if !valid_ident(&e.owner) || !valid_ident(&e.name) {
        return Err(format!(
            "ungültiger Repo-Bezeichner „{}/{}“",
            e.owner, e.name
        ));
    }
    if e.title.trim().is_empty()
        || e.title.chars().count() > 120
        || e.description.chars().count() > 2000
    {
        return Err(format!("ungültiger Titel oder Beschreibung bei {}", e.name));
    }
    if let Some(p) = &e.asset_pattern
        && (p.is_empty()
            || p.len() > 100
            || !p
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+')))
    {
        return Err(format!("ungültiges Asset-Muster bei {}", e.name));
    }
    if let Some(u) = &e.cover_url
        && !valid_cover_url(u)
    {
        return Err(format!(
            "Cover-URL bei {} ist nicht erlaubt (nur HTTPS auf freigegebenen Hosts)",
            e.name
        ));
    }
    Ok(())
}

/// Prüft einen signierten Katalog vollständig; liefert nur dann Einträge, wenn **alles** gültig ist.
pub fn parse_signed_catalog(
    bytes: &[u8],
    trust: &crate::trust::TrustManager,
    now: i64,
) -> Result<Vec<CatalogEntry>, String> {
    let (payload, key) = trust.open_envelope(bytes, now).map_err(|e| e.to_string())?;
    let probe: serde_json::Value =
        serde_json::from_str(&payload).map_err(|e| format!("Katalog ungültig: {e}"))?;
    let version = probe
        .get("schemaVersion")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    if version != CATALOG_SCHEMA_VERSION {
        return Err(format!(
            "Katalog-Schemaversion {version} wird nicht unterstützt."
        ));
    }
    let doc: CatalogDocument =
        serde_json::from_str(&payload).map_err(|e| format!("Katalog ungültig: {e}"))?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for r in doc.games {
        validate_entry(&r.entry)?;
        if r.publisher_id != key.publisher_id
            || !trust.publisher_authorizes(&r.publisher_id, &r.entry.owner, &r.entry.name)
        {
            return Err(format!(
                "Publisher „{}“ darf {}/{} nicht veröffentlichen.",
                r.publisher_id, r.entry.owner, r.entry.name
            ));
        }
        if !seen.insert(format!("{}/{}", r.entry.owner, r.entry.name).to_lowercase()) {
            return Err(format!(
                "Doppelte Spiel-ID im Katalog: {}/{}",
                r.entry.owner, r.entry.name
            ));
        }
        out.push(r.entry);
    }
    Ok(out)
}

/// Ruft den aktuellen Katalog ab. Der entfernte Katalog wird nur übernommen, wenn er signiert und
/// vollständig gültig ist (siehe [`parse_signed_catalog`]); sonst gilt der eingebaute Katalog.
/// Ältere, unsignierte Kataloge (JSON-Liste) werden ignoriert.
pub fn fetch_catalog() -> Vec<CatalogEntry> {
    let builtin = builtin_catalog();
    let client = match reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
    {
        Ok(c) => c,
        Err(_) => return builtin,
    };

    let bytes = match client
        .get(REMOTE_CATALOG_URL)
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.bytes())
    {
        Ok(b) if b.len() <= 1024 * 1024 => b,
        _ => return builtin,
    };
    let trust = crate::trust::TrustManager::builtin();
    match parse_signed_catalog(&bytes, &trust, crate::timeutil::now_ms() / 1000) {
        Ok(remote) => merge_catalogs(builtin, remote),
        Err(err) => {
            eprintln!("[catalog] Entfernter Katalog abgelehnt: {err}");
            builtin
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::trust::trust_manager::test_support::*;

    fn doc(tweak: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut v = serde_json::json!({"schemaVersion":1,"games":[{"publisherId":"pub1","owner":"acme","name":"game","title":"G","description":"d","assetPattern":"game.zip","coverUrl":"https://raw.githubusercontent.com/acme/game/main/c.png"}]});
        tweak(&mut v);
        v.to_string()
    }
    fn parse(payload: &str) -> Result<Vec<CatalogEntry>, String> {
        parse_signed_catalog(&envelope(1, "k1", payload), &manager(&[], None), 5)
    }

    #[test]
    fn signed_valid_catalog_is_accepted_and_builtin_entries_validate() {
        assert_eq!(parse(&doc(|_| {})).unwrap().len(), 1);
        for e in builtin_catalog() {
            validate_entry(&e).unwrap();
        }
    }

    #[test]
    fn catalog_rejects_unsigned_unknown_schema_and_bad_signature() {
        let t = manager(&[], None);
        assert!(
            parse_signed_catalog(b"[{\"owner\":\"a\"}]", &t, 5).is_err(),
            "Legacy-Liste ohne Signatur"
        );
        assert!(parse_signed_catalog(&envelope(2, "k1", &doc(|_| {})), &t, 5).is_err());
        assert!(
            parse(&doc(|v| v["schemaVersion"] = 2.into()))
                .unwrap_err()
                .contains("Schemaversion")
        );
        assert!(parse(&doc(|v| v["extra"] = 1.into())).is_err());
    }

    #[test]
    fn catalog_rejects_bad_entries() {
        assert!(
            parse(&doc(|v| v["games"][0]["cover_url"] = "x".into())).is_err(),
            "unbekanntes Feld"
        );
        assert!(
            parse(&doc(
                |v| v["games"][0]["coverUrl"] = "http://raw.githubusercontent.com/a.png".into()
            ))
            .is_err()
        );
        assert!(
            parse(&doc(
                |v| v["games"][0]["coverUrl"] = "https://127.0.0.1/a.png".into()
            ))
            .is_err()
        );
        assert!(
            parse(&doc(|v| v["games"][0]["coverUrl"] =
                "https://raw.githubusercontent.com.evil.com/a.png".into()))
            .is_err()
        );
        assert!(parse(&doc(|v| v["games"][0]["assetPattern"] = "../x.zip".into())).is_err());
        assert!(parse(&doc(|v| v["games"][0]["owner"] = "a/b".into())).is_err());
        assert!(parse(&doc(|v| v["games"][0]["publisherId"] = "pub2".into())).is_err());
        assert!(
            parse(&doc(|v| v["games"][0]["name"] = "other".into())).is_err(),
            "Repo gehört dem Publisher nicht"
        );
        assert!(
            parse(&doc(|v| {
                let g = v["games"][0].clone();
                v["games"].as_array_mut().unwrap().push(g);
            }))
            .unwrap_err()
            .contains("Doppelte")
        );
    }

    #[test]
    fn test_builtin_catalog_has_the_own_games() {
        let catalog = builtin_catalog();
        assert_eq!(catalog.len(), 3);
        assert_eq!(catalog[0].name, "ashen-crown");
        assert_eq!(catalog[1].name, "archiv-des-vergessens-2");
        assert_eq!(
            catalog[1].asset_pattern.as_deref(),
            Some("archiv-des-vergessens-2.zip")
        );
        assert_eq!(catalog[2].name, "thalmyra");
    }

    #[test]
    fn test_merge_catalogs_overrides_and_appends() {
        let builtin = builtin_catalog();
        let remote = vec![
            CatalogEntry {
                owner: "trobikus".into(),
                name: "ashen-crown".into(),
                title: "Ashen Crown Remastered".into(),
                description: "Updated description".into(),
                asset_pattern: Some("ashen-crown-setup.exe".into()),
                cover_url: Some("https://example.com/new-cover.png".into()),
            },
            CatalogEntry {
                owner: "Trobikus".into(),
                name: "new-adventure".into(),
                title: "New Adventure".into(),
                description: "Brand new game".into(),
                asset_pattern: None,
                cover_url: None,
            },
        ];

        let merged = merge_catalogs(builtin, remote);
        assert_eq!(merged.len(), 4);
        assert_eq!(merged[0].title, "Ashen Crown Remastered");
        assert_eq!(merged[0].description, "Updated description");
        assert_eq!(
            merged[0].asset_pattern.as_deref(),
            Some("ashen-crown-setup.exe")
        );
        assert_eq!(merged[3].name, "new-adventure");
    }
}
