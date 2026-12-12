//! Katalog verfügbarer Spiele für den Store-Tab im Launcher.
//!
//! Enthält einen fest integrierten Startkatalog (Ashen Crown, Archiv des Vergessens,
//! Die Chroniken von Azeroth) und lädt optional zur Laufzeit eine `catalog.json` aus
//! dem Repository `Trobikus/launcher-catalog` nach. Bei Netzwerkproblemen oder Fehlern
//! fällt der Launcher geräuschlos auf den eingebauten Katalog zurück.

use std::time::Duration;
use serde::{Deserialize, Serialize};

const REMOTE_CATALOG_URL: &str = "https://raw.githubusercontent.com/Trobikus/launcher-catalog/main/catalog.json";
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

/// Fest eingebauter Startkatalog der drei Kernspiele von Trobikus.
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
            name: "archiv-des-vergessens".into(),
            title: "Archiv des Vergessens".into(),
            description: "Ein atmosphärisches, hybrides Idle-RPG, das Erinnerung, Vergessen und Zeit in den Mittelpunkt stellt.".into(),
            asset_pattern: Some("archiv-des-vergessens.zip".into()),
            cover_url: Some("https://raw.githubusercontent.com/Trobikus/archiv-des-vergessens/main/public/banner.png".into()),
        },
        CatalogEntry {
            owner: "Trobikus".into(),
            name: "Die-Chroniken-von-Azeroth".into(),
            title: "Die Chroniken von Azeroth".into(),
            description: "Inkrementelles Fantasy-RPG im Stil von World of Warcraft. Ein Held, drei Zonen, Handwerk und Beute.".into(),
            asset_pattern: None,
            cover_url: Some("https://raw.githubusercontent.com/Trobikus/Die-Chroniken-von-Azeroth/main/docs/01-hauptmenue.png".into()),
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

/// Ruft den aktuellen Katalog ab. Versucht die entfernte `catalog.json` abzurufen
/// und mit dem eingebauten Katalog zu mergen. Bei Fehlern (z. B. Offline, 404)
/// wird der eingebaute Katalog zurückgegeben.
pub fn fetch_catalog() -> Vec<CatalogEntry> {
    let builtin = builtin_catalog();
    let client = match reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(TIMEOUT)
        .build()
    {
        Ok(c) => c,
        Err(_) => return builtin,
    };

    let response = match client.get(REMOTE_CATALOG_URL).send() {
        Ok(r) if r.status().is_success() => r,
        _ => return builtin,
    };

    let remote_entries: Vec<CatalogEntry> = match response.json() {
        Ok(entries) => entries,
        Err(_) => return builtin,
    };

    merge_catalogs(builtin, remote_entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builtin_catalog_has_three_games() {
        let catalog = builtin_catalog();
        assert_eq!(catalog.len(), 3);
        assert_eq!(catalog[0].name, "ashen-crown");
        assert_eq!(catalog[1].name, "archiv-des-vergessens");
        assert_eq!(catalog[1].asset_pattern.as_deref(), Some("archiv-des-vergessens.zip"));
        assert_eq!(catalog[2].name, "Die-Chroniken-von-Azeroth");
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
        assert_eq!(merged[0].asset_pattern.as_deref(), Some("ashen-crown-setup.exe"));
        assert_eq!(merged[3].name, "new-adventure");
    }
}
