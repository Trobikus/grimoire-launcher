//! Spielstart mit Konto: holt das Spiel-Token und baut die Umgebung für das Spiel (siehe docs/GAME_LOGIN.md).
//!
//! Das Spiel bekommt nie das Zugriffs- oder Erneuerungstoken des Launchers, nur ein eigenes Spiel-Token, das nur für dieses
//! Spiel und nur für die Frage „welches Konto spielt?“ taugt. Übergabe ausschließlich über die Umgebung des Kindprozesses.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use serde::{Deserialize, Serialize};

use crate::auth::{AuthService, GameTokenError, IssuedGameToken};

pub const ENV_TOKEN: &str = "GRIMOIRE_GAME_TOKEN";
pub const ENV_PRODUCT: &str = "GRIMOIRE_PRODUCT_ID";
pub const ENV_PLAYER: &str = "GRIMOIRE_PLAYER_ID";
pub const ENV_OFFLINE_UNTIL: &str = "GRIMOIRE_OFFLINE_UNTIL";

/// So lange nach der letzten erfolgreichen Token-Ausgabe darf ein Spiel ohne Netz gestartet werden (Entscheidung G-7, offen).
pub const OFFLINE_START_WINDOW_MS: i64 = 72 * 60 * 60 * 1000;

/// Produkt-ID eines Spiels aus seiner GitHub-Quelle. `None` = nicht Teil des Kontosystems (selbst hinzugefügte Spiele): startet wie bisher.
pub fn product_for_repo(owner: &str, name: &str) -> Option<&'static str> {
    match (owner.to_ascii_lowercase().as_str(), name.to_ascii_lowercase().as_str()) {
        ("trobikus", "ashen-crown") => Some("grimoire.ashen-crown"),
        ("trobikus", "archiv-des-vergessens-2") => Some("grimoire.archiv-des-vergessens"),
        ("trobikus", "thalmyra") => Some("grimoire.thalmyra"),
        _ => None,
    }
}

/// Was ein Spiel beim Start bekommt.
#[derive(Clone, PartialEq, Eq)]
pub struct GameLaunch {
    /// `None` nur bei einem Offline-Start.
    pub token: Option<String>,
    pub product_id: String,
    pub player_id: String,
    /// Offline-Start: Ende der Erlaubnis (ms seit 1970).
    pub offline_until: Option<i64>,
}

impl std::fmt::Debug for GameLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameLaunch")
            .field("token", &self.token.as_ref().map(|_| "[verborgen]"))
            .field("product_id", &self.product_id)
            .field("player_id", &self.player_id)
            .field("offline_until", &self.offline_until)
            .finish()
    }
}

impl GameLaunch {
    /// Die Umgebungsvariablen für den Kindprozess. Nur diese vier, nie Argumente, nie Dateien.
    pub fn env(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::with_capacity(4);
        if let Some(token) = &self.token {
            out.push((ENV_TOKEN, token.clone()));
        }
        out.push((ENV_PRODUCT, self.product_id.clone()));
        out.push((ENV_PLAYER, self.player_id.clone()));
        if let Some(until) = self.offline_until {
            out.push((ENV_OFFLINE_UNTIL, until.to_string()));
        }
        out
    }
}

/// Quelle der Spiel-Token (in der Anwendung der `AuthService`, in Tests eine Attrappe).
pub trait GameTokenSource {
    fn game_token(&self, product_id: &str, now_ms: i64) -> Result<IssuedGameToken, GameTokenError>;
}

impl GameTokenSource for AuthService {
    fn game_token(&self, product_id: &str, now_ms: i64) -> Result<IssuedGameToken, GameTokenError> {
        self.issue_game_token(product_id, now_ms)
    }
}

// ------------------------------------------------------------------------------------------------ Offline-Gedächtnis

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Remembered {
    player_id: String,
    at: i64,
}

/// Merkt sich je Spiel die Spieler-ID und den Zeitpunkt der letzten erfolgreichen Token-Ausgabe, damit ein Start ohne Netz
/// möglich ist. Die Datei enthält keine Geheimnisse (die pseudonyme Spieler-ID ist kein Zugang).
pub struct OfflineMemory {
    file: Option<PathBuf>,
    map: Mutex<HashMap<String, Remembered>>,
}

pub struct GameSessionState(pub Arc<OfflineMemory>);

impl OfflineMemory {
    pub fn open(data_dir: &std::path::Path) -> Self {
        let file = data_dir.join("game-sessions.json");
        let map = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self { file: Some(file), map: Mutex::new(map) }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self { file: None, map: Mutex::new(HashMap::new()) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Remembered>> {
        self.map.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn remember(&self, product_id: &str, player_id: &str, now_ms: i64) {
        let mut map = self.lock();
        map.insert(product_id.to_string(), Remembered { player_id: player_id.to_string(), at: now_ms });
        if let Some(file) = &self.file
            && let Err(e) = serde_json::to_string(&*map).map_err(|e| e.to_string()).and_then(|t| crate::fsutil::write_atomic(file, t.as_bytes()).map_err(|e| e.to_string()))
        {
            eprintln!("[game-session] {e}"); // nur Komfort: ohne die Datei gibt es keinen Offline-Start
        }
    }

    /// Spieler-ID und Ende der Offline-Start-Erlaubnis, solange sie noch läuft.
    pub fn recent(&self, product_id: &str, now_ms: i64) -> Option<(String, i64)> {
        let r = self.lock().get(product_id)?.clone();
        let until = r.at.checked_add(OFFLINE_START_WINDOW_MS)?;
        (until > now_ms && r.at <= now_ms).then_some((r.player_id, until))
    }
}

// ------------------------------------------------------------------------------------------------ Entscheidung

pub const MSG_SIGN_IN: &str = "Deine Anmeldung ist abgelaufen oder wurde beendet. Bitte melde dich im Launcher neu an, bevor du das Spiel startest.";
pub const MSG_OFFLINE: &str = "Offline-Start nicht möglich: Dein Konto wurde seit mehr als 72 Stunden nicht online bestätigt. Verbinde dich mit dem Internet und starte erneut.";

/// Entscheidet, ob und womit das Spiel startet. Blockiert (Netzwerk): nicht auf dem UI-Thread und nicht unter dem Zustandsschloss aufrufen.
pub fn prepare(source: &dyn GameTokenSource, memory: &OfflineMemory, product_id: &str, now_ms: i64) -> Result<GameLaunch, String> {
    match source.game_token(product_id, now_ms) {
        Ok(t) => {
            memory.remember(product_id, &t.player_id, now_ms);
            Ok(GameLaunch { token: Some(t.token), product_id: product_id.to_string(), player_id: t.player_id, offline_until: None })
        }
        Err(GameTokenError::NotSignedIn) => Err(MSG_SIGN_IN.to_string()),
        Err(GameTokenError::Unavailable(why)) => {
            eprintln!("[game-session] kein Spiel-Token: {why}");
            match memory.recent(product_id, now_ms) {
                Some((player_id, until)) => Ok(GameLaunch { token: None, product_id: product_id.to_string(), player_id, offline_until: Some(until) }),
                None => Err(MSG_OFFLINE.to_string()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    const TOKEN: &str = "T0kenT0kenT0kenT0kenT0kenT0kenT0kenT0kenT0k";
    const PLAYER: &str = "0123456789abcdef0123456789abcdef";

    enum Fake {
        Ok,
        SignedOut,
        Down,
    }
    impl GameTokenSource for Fake {
        fn game_token(&self, _p: &str, _n: i64) -> Result<IssuedGameToken, GameTokenError> {
            match self {
                Fake::Ok => Ok(IssuedGameToken { token: TOKEN.into(), player_id: PLAYER.into() }),
                Fake::SignedOut => Err(GameTokenError::NotSignedIn),
                Fake::Down => Err(GameTokenError::Unavailable("offline".into())),
            }
        }
    }

    #[test]
    fn only_known_games_are_part_of_the_account_system() {
        assert_eq!(product_for_repo("Trobikus", "ashen-crown"), Some("grimoire.ashen-crown"));
        assert_eq!(product_for_repo("trobikus", "Archiv-des-Vergessens-2"), Some("grimoire.archiv-des-vergessens"));
        assert_eq!(product_for_repo("Trobikus", "thalmyra"), Some("grimoire.thalmyra"));
        assert_eq!(product_for_repo("someone", "ashen-crown"), None);
        assert_eq!(product_for_repo("Trobikus", "other"), None);
    }

    #[test]
    fn env_has_exactly_the_agreed_variables_and_the_token_never_shows_in_debug() {
        let online = GameLaunch { token: Some(TOKEN.into()), product_id: "grimoire.ashen-crown".into(), player_id: PLAYER.into(), offline_until: None };
        let keys: Vec<_> = online.env().iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, [ENV_TOKEN, ENV_PRODUCT, ENV_PLAYER]);
        assert!(!format!("{online:?}").contains(TOKEN));
        let offline = GameLaunch { token: None, offline_until: Some(NOW + 5), ..online.clone() };
        let env = offline.env();
        assert_eq!(env.iter().map(|(k, _)| *k).collect::<Vec<_>>(), [ENV_PRODUCT, ENV_PLAYER, ENV_OFFLINE_UNTIL]);
        assert_eq!(env[2].1, (NOW + 5).to_string());
        assert!(!format!("{:?}", IssuedGameToken { token: TOKEN.into(), player_id: PLAYER.into() }).contains(TOKEN));
    }

    #[test]
    fn online_start_gets_a_token_and_is_remembered_for_offline_starts() {
        let mem = OfflineMemory::in_memory();
        let l = prepare(&Fake::Ok, &mem, "grimoire.ashen-crown", NOW).unwrap();
        assert_eq!(l.token.as_deref(), Some(TOKEN));
        assert_eq!(l.offline_until, None);
        assert_eq!(mem.recent("grimoire.ashen-crown", NOW + 1000).map(|r| r.0), Some(PLAYER.to_string()));
        assert_eq!(mem.recent("grimoire.archiv-des-vergessens", NOW + 1000), None); // je Spiel
    }

    #[test]
    fn signed_out_blocks_the_start_with_the_sign_in_hint() {
        let mem = OfflineMemory::in_memory();
        mem.remember("grimoire.ashen-crown", PLAYER, NOW); // auch eine frische Erinnerung hilft ohne Anmeldung nicht
        assert_eq!(prepare(&Fake::SignedOut, &mem, "grimoire.ashen-crown", NOW + 1), Err(MSG_SIGN_IN.to_string()));
    }

    #[test]
    fn offline_start_only_within_72_hours_of_the_last_success() {
        let mem = OfflineMemory::in_memory();
        assert_eq!(prepare(&Fake::Down, &mem, "grimoire.ashen-crown", NOW), Err(MSG_OFFLINE.to_string())); // nie bestätigt
        mem.remember("grimoire.ashen-crown", PLAYER, NOW);
        let l = prepare(&Fake::Down, &mem, "grimoire.ashen-crown", NOW + OFFLINE_START_WINDOW_MS - 1).unwrap();
        assert_eq!(l.token, None);
        assert_eq!(l.player_id, PLAYER);
        assert_eq!(l.offline_until, Some(NOW + OFFLINE_START_WINDOW_MS));
        assert_eq!(prepare(&Fake::Down, &mem, "grimoire.ashen-crown", NOW + OFFLINE_START_WINDOW_MS), Err(MSG_OFFLINE.to_string()));
        // eine Uhr, die zurückgestellt wurde, verlängert nichts
        assert_eq!(prepare(&Fake::Down, &mem, "grimoire.ashen-crown", NOW - 1), Err(MSG_OFFLINE.to_string()));
    }

    #[test]
    fn memory_survives_a_restart_and_holds_no_token() {
        let dir = std::env::temp_dir().join(format!("grimoire-gs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join("game-sessions.json"));
        OfflineMemory::open(&dir).remember("grimoire.ashen-crown", PLAYER, NOW);
        let text = std::fs::read_to_string(dir.join("game-sessions.json")).unwrap();
        assert!(text.contains(PLAYER) && !text.contains(TOKEN));
        assert!(OfflineMemory::open(&dir).recent("grimoire.ashen-crown", NOW + 1).is_some());
        std::fs::remove_dir_all(&dir).ok();
    }
}
