//! Datenmodell der Spielebibliothek. Alle Felder werden in camelCase serialisiert,
//! damit sie 1:1 zum TypeScript-Modell im Frontend passen.

use serde::{Deserialize, Deserializer, Serialize};

pub const LIBRARY_VERSION: u32 = 1;
pub const MAX_HISTORY: usize = 200;

/// Statistik eines Spiels ( aggregiert aus dem Sitzungsverlauf).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStats {
    pub total_seconds: u64,
    pub sessions: u32,
    /// Start der allerersten Sitzung (ISO 8601, UTC) – „Erstmalig gespielt“.
    pub first_played_at: Option<String>,
    /// Start der letzten Sitzung (ISO 8601, UTC) – „Zuletzt gespielt“.
    pub last_played_at: Option<String>,
}

/// Eine beendete Spielsitzung.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub start: String,
    pub end: String,
    pub seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub title: String,
    pub description: String,
    pub exe_path: String,
    pub args: String,
    pub working_dir: String,
    pub cover_path: Option<String>,
    pub added_at: String,
    pub stats: GameStats,
    pub history: Vec<SessionRecord>,
    /// Verknüpfung mit einem öffentlichen GitHub-Repository, dessen Releases der
    /// Launcher herunterlädt (`owner`/`name`). `asset_pattern` grenzt die Asset-Auswahl ein.
    #[serde(default)]
    pub repo: Option<RepoLink>,
    /// Letzte über den Launcher installierte Release-Version.
    #[serde(default)]
    pub install: Option<InstallInfo>,
    /// Automatische Updates: Eine neue Version wird von selbst über die Download-Warteschlange eingespielt
    /// (nie, während das Spiel läuft). Fehlt in älteren Bibliotheken und gilt dann als eingeschaltet.
    #[serde(default = "default_auto_update")]
    pub auto_update: bool,
}

/// Standard für [`Game::auto_update`]: eingeschaltet (siehe docs/GAME_DOWNLOADS.md, „Automatische Updates“).
pub fn default_auto_update() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoLink {
    pub owner: String,
    pub name: String,
    /// Optional: Teilstring (Groß-/Kleinschreibung egal), der den Dateinamen des
    /// Assets eingrenzt, wenn die automatische Betriebssystem-Erkennung nicht reicht.
    #[serde(default)]
    pub asset_pattern: Option<String>,
}

impl RepoLink {
    /// Kopie mit getrimmten Feldern.
    pub fn trimmed(&self) -> Self {
        Self {
            owner: self.owner.trim().to_string(),
            name: self.name.trim().to_string(),
            asset_pattern: self.asset_pattern.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        }
    }

    /// Nur Bezeichner, die GitHub selbst zulässt: Buchstaben, Ziffern, `-`, `_`, `.`; nie `.`/`..` und nichts,
    /// was den API-Pfad verlassen könnte (`/`, `?`, `#`, `%`, Leerzeichen).
    pub fn validate(&self) -> Result<(), String> {
        for (label, value) in [("Repo-Eigentümer", &self.owner), ("Repo-Name", &self.name)] {
            if value.is_empty() {
                return Err(format!("{label} darf nicht leer sein."));
            }
            if !valid_repo_ident(value) {
                return Err(format!("{label} enthält ungültige Zeichen: \"{value}\""));
            }
        }
        Ok(())
    }
}

/// Ist `s` als GitHub-Eigentümer oder Repo-Name verwendbar (und damit gefahrlos in einen API-Pfad einsetzbar)?
pub fn valid_repo_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.starts_with('.')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallInfo {
    pub tag: String,
    pub asset_name: String,
    pub installed_at: String,
    /// Ordner, in dem das Spiel installiert wurde. Fehlt bei älteren Installationen
    /// (dann gilt der Standardordner `games/<id>/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
}

/// Sitzung, die aktuell überwacht wird. Wird beim Start persistiert, damit ein
/// Launcher-Neustart die Messung fortsetzen oder sauber abschließen kann.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningSession {
    pub game_id: String,
    pub pid: u32,
    pub start: String,
    pub last_seen: String,
    /// Startzeit des Spielprozesses (plattformabhängige Einheit). Zusammen mit der PID erkennt sie,
    /// ob eine gespeicherte PID inzwischen einem fremden Prozess gehört. Fehlt bei älteren Sitzungen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process_start: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub version: u32,
    pub games: Vec<Game>,
    pub running: Option<RunningSession>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: LIBRARY_VERSION,
            games: Vec::new(),
            running: None,
        }
    }
}

/// Eingabe beim Anlegen eines Spiels.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameInput {
    pub title: String,
    pub exe_path: String,
    #[serde(default)]
    pub args: String,
    #[serde(default)]
    pub working_dir: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub cover_path: Option<String>,
    #[serde(default)]
    pub repo: Option<RepoLink>,
}

/// Teilaktualisierung eines Spiels: nur gesetzte Felder werden übernommen.
/// `cover_path` ist doppelt optional, damit `null` (Deckbild entfernen) von
/// „nicht geändert“ unterschieden werden kann.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GamePatch {
    pub title: Option<String>,
    pub exe_path: Option<String>,
    pub args: Option<String>,
    pub working_dir: Option<String>,
    pub description: Option<String>,
    #[serde(deserialize_with = "double_option")]
    pub cover_path: Option<Option<String>>,
    /// Wie `cover_path` doppelt-optional: Verknüpfung setzen (`Some(Some(..))`),
    /// entfernen (`Some(None)`) oder unverändert lassen (`None`).
    #[serde(deserialize_with = "double_option")]
    pub repo: Option<Option<RepoLink>>,
}

fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(de).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_update_defaults_to_on_for_older_libraries() {
        let old = r#"{"id":"g1","title":"Spiel","description":"","exePath":"","args":"","workingDir":"","coverPath":null,
            "addedAt":"2026-12-01T10:00:00Z","stats":{"totalSeconds":0,"sessions":0,"firstPlayedAt":null,"lastPlayedAt":null},"history":[]}"#;
        let game: Game = serde_json::from_str(old).unwrap();
        assert!(game.auto_update, "ohne Angabe sind automatische Updates an");
        let mut off = game.clone();
        off.auto_update = false;
        let json = serde_json::to_string(&off).unwrap();
        assert!(json.contains(r#""autoUpdate":false"#), "{json}");
        assert!(!serde_json::from_str::<Game>(&json).unwrap().auto_update, "die Wahl des Nutzers bleibt erhalten");
    }

    #[test]
    fn repo_identifiers_cannot_leave_the_api_path() {
        for good in ["Trobikus", "ashen-crown", "archiv-des-vergessens-2", "a.b_c"] {
            assert!(valid_repo_ident(good), "{good}");
        }
        for bad in ["", ".", "..", ".github", "a/b", "a\\b", "a b", "a?b", "a#b", "a%2f", "ä", "x\n"] {
            assert!(!valid_repo_ident(bad), "{bad:?}");
        }
        let link = |owner: &str, name: &str| RepoLink { owner: owner.into(), name: name.into(), asset_pattern: None };
        assert!(link("Trobikus", "thalmyra").validate().is_ok());
        assert!(link("..", "..").validate().is_err());
        assert!(link("Trobikus", "x/../../users").validate().is_err());
    }
}
