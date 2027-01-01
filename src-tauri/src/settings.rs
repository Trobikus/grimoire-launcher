//! Einstellungen des Launchers (settings.json im Datenverzeichnis).

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};

/// Was beim Start eines Spiels mit dem Launcher-Fenster passiert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GameStartAction {
    /// Fenster bleibt offen.
    #[default]
    Keep,
    /// Fenster wird minimiert.
    Minimize,
    /// Fenster wird in den Tray versteckt.
    Tray,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Schließen-Knopf versteckt das Fenster im Tray, statt den Launcher zu beenden.
    pub close_to_tray: bool,
    pub on_game_start: GameStartAction,
    /// Eigener Ordner für neue Spielinstallationen (`None` = Standardordner im Datenverzeichnis).
    pub install_dir: Option<String>,
    /// Desktop-Benachrichtigungen über neue Spiel- und Launcher-Versionen (nur wenn das Fenster nicht im Vordergrund ist).
    pub notifications: bool,
    /// Bandbreitenlimit für Spiel-Downloads in KB/s (0 = unbegrenzt).
    pub download_limit_kbps: u32,
}

/// Höchstes einstellbares Limit (1 GB/s); größere Werte sind Eingabefehler.
pub const MAX_DOWNLOAD_LIMIT_KBPS: u32 = 1024 * 1024;

impl Default for Settings {
    fn default() -> Self {
        Self {
            close_to_tray: false,
            on_game_start: GameStartAction::default(),
            install_dir: None,
            notifications: true,
            download_limit_kbps: 0,
        }
    }
}

/// Prüft einen gewählten Installationsordner: absolut, anlegbar und beschreibbar.
/// Gibt den bereinigten Pfad zurück, ein leerer Wert bedeutet „Standard“.
pub fn validate_install_dir(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let path = Path::new(raw);
    if !path.is_absolute() {
        return Err("Der Installationsordner muss ein vollständiger Pfad sein (z. B. D:\\Spiele).".into());
    }
    fs::create_dir_all(path).map_err(|e| format!("Der Ordner konnte nicht angelegt werden: {e}"))?;
    let probe = path.join(".grimoire-schreibtest");
    fs::write(&probe, b"ok").map_err(|e| format!("In diesen Ordner kann nicht geschrieben werden: {e}"))?;
    let _ = fs::remove_file(&probe);
    Ok(Some(raw.to_string()))
}

/// Lädt und speichert die Einstellungen; Fehler führen nie zum Absturz, sondern zu Standardwerten.
pub struct SettingsStore {
    file: PathBuf,
    current: Settings,
}

impl SettingsStore {
    pub fn open(data_dir: &Path) -> Self {
        let file = data_dir.join("settings.json");
        let current = load(&file);
        Self { file, current }
    }

    pub fn get(&self) -> Settings {
        self.current.clone()
    }

    pub fn set(&mut self, settings: Settings) -> io::Result<()> {
        let json = serde_json::to_string_pretty(&settings).map_err(io::Error::other)?;
        crate::fsutil::write_atomic(&self.file, json.as_bytes())?;
        self.current = settings;
        Ok(())
    }
}

fn load(file: &Path) -> Settings {
    match fs::read_to_string(file) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|err| {
            eprintln!("[settings] settings.json unlesbar ({err}); Standardwerte werden verwendet");
            Settings::default()
        }),
        Err(_) => Settings::default(),
    }
}

/// Von Tauri verwalteter Zustand.
pub struct SettingsState(pub Mutex<SettingsStore>);

impl SettingsState {
    pub fn get(&self) -> Settings {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("grimoire-settings-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_when_file_is_missing() {
        let dir = temp_dir("missing");
        let store = SettingsStore::open(&dir);
        assert_eq!(store.get(), Settings::default());
        assert!(!store.get().close_to_tray);
        assert_eq!(store.get().on_game_start, GameStartAction::Keep);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn saved_settings_survive_reopen() {
        let dir = temp_dir("roundtrip");
        let mut store = SettingsStore::open(&dir);
        store
            .set(Settings { close_to_tray: true, on_game_start: GameStartAction::Tray, install_dir: None, notifications: false, download_limit_kbps: 2048 })
            .unwrap();
        let reopened = SettingsStore::open(&dir);
        assert!(reopened.get().close_to_tray);
        assert_eq!(reopened.get().on_game_start, GameStartAction::Tray);
        assert_eq!(reopened.get().download_limit_kbps, 2048);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn broken_or_partial_files_fall_back_to_defaults() {
        let dir = temp_dir("broken");
        fs::write(dir.join("settings.json"), "{ kaputt").unwrap();
        assert_eq!(SettingsStore::open(&dir).get(), Settings::default());
        // Fehlende Felder (ältere Version) werden mit Standardwerten ergänzt, unbekannte ignoriert.
        fs::write(dir.join("settings.json"), r#"{"closeToTray":true,"neu":1}"#).unwrap();
        let loaded = SettingsStore::open(&dir).get();
        assert!(loaded.close_to_tray);
        assert_eq!(loaded.on_game_start, GameStartAction::Keep);
        assert!(loaded.notifications, "ein fehlendes Feld übernimmt den Standard (an)");
        assert_eq!(loaded.download_limit_kbps, 0, "ohne Angabe ist der Download unbegrenzt");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn json_uses_camel_case() {
        let json = serde_json::to_string(&Settings {
            close_to_tray: true,
            on_game_start: GameStartAction::Minimize,
            install_dir: Some("D:\\Spiele".into()),
            notifications: true,
            download_limit_kbps: 5120,
        })
        .unwrap();
        assert_eq!(
            json,
            r#"{"closeToTray":true,"onGameStart":"minimize","installDir":"D:\\Spiele","notifications":true,"downloadLimitKbps":5120}"#
        );
    }

    #[test]
    fn install_dir_is_validated() {
        assert_eq!(validate_install_dir(None).unwrap(), None);
        assert_eq!(validate_install_dir(Some("   ")).unwrap(), None);
        assert!(validate_install_dir(Some("relativer/pfad")).is_err());
        let dir = temp_dir("install-dir");
        let target = dir.join("spiele");
        let ok = validate_install_dir(Some(target.to_str().unwrap())).unwrap();
        assert_eq!(ok.as_deref(), target.to_str());
        assert!(target.is_dir());
        assert!(!target.join(".grimoire-schreibtest").exists());
        let _ = fs::remove_dir_all(dir);
    }
}
