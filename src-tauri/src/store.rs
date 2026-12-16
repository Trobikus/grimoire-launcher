//! Persistenter Speicher der Bibliothek: `library.json` im App-Datenverzeichnis
//! plus `covers/` für importierte Deckbilder. Schreiben erfolgt atomar
//! (temporäre Datei, dann Umbenennen), damit ein Absturz mitten im Schreiben
//! die Datei nicht beschädigt.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use crate::{
    model::*,
    timeutil::now_ms,
    tracker::FinishedSession,
};

const COVER_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];

pub struct Store {
    file: PathBuf,
    covers_dir: PathBuf,
    /// Wurzelverzeichnis für über GitHub installierte Spiele (`games/<spiel-id>/`).
    pub games_dir: PathBuf,
    pub library: Library,
}

impl Store {
    /// Öffnet (oder legt an) die Bibliothek im gegebenen Verzeichnis.
    pub fn open(data_dir: impl Into<PathBuf>) -> io::Result<Self> {
        let data_dir = data_dir.into();
        let covers_dir = data_dir.join("covers");
        fs::create_dir_all(&covers_dir)?;
        let games_dir = data_dir.join("games");
        let file = data_dir.join("library.json");
        let library = Self::load(&file)?;
        Ok(Self {
            file,
            covers_dir,
            games_dir,
            library,
        })
    }

    fn load(file: &Path) -> io::Result<Library> {
        let text = match fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Library::default()),
            Err(e) => return Err(e),
        };
        match serde_json::from_str::<Library>(&text) {
            Ok(lib) => Ok(normalize(lib)),
            Err(err) => {
                // Beschädigte Datei nicht überschreiben, sondern zur Diagnose sichern.
                let backup = file.with_extension(format!("json.corrupt-{}", now_ms()));
                fs::rename(file, &backup)?;
                eprintln!("[store] library.json beschädigt ({err}); gesichert unter {}", backup.display());
                Ok(Library::default())
            }
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let tmp = self.file.with_extension("json.tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(serde_json::to_string_pretty(&self.library).unwrap_or_default().as_bytes())?;
            f.flush()?;
        }
        fs::rename(&tmp, &self.file)
    }

    pub fn game(&self, id: &str) -> Option<&Game> {
        self.library.games.iter().find(|g| g.id == id)
    }

    /// Veränderbarer Zugriff auf ein Spiel (z. B. für die Installation).
    pub fn game_mut(&mut self, id: &str) -> Option<&mut Game> {
        self.library.games.iter_mut().find(|g| g.id == id)
    }

    // ------------------------------------------------------------------ CRUD

    pub fn add_game(&mut self, input: GameInput, now: i64) -> Result<Game, String> {
        let title = input.title.trim();
        let exe_path = input.exe_path.trim();
        if title.is_empty() {
            return Err("Der Titel darf nicht leer sein.".into());
        }
        let repo = input.repo.map(|r| r.trimmed()).filter(|r| !r.owner.is_empty() || !r.name.is_empty());
        if let Some(repo) = &repo {
            repo.validate()?;
        }
        // Ein Repo-Spiel wird erst durch die Installation auf die Platte gebracht –
        // daher ist statt der Programmdatei die Repo-Verknüpfung Pflichtfeld.
        if exe_path.is_empty() && repo.is_none() {
            return Err("Bitte eine Programmdatei angeben oder ein GitHub-Repo verknüpfen.".into());
        }
        let working_dir = input
            .working_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| parent_dir(exe_path));
        let game = Game {
            id: new_id(),
            title: title.to_string(),
            description: input.description.trim().to_string(),
            exe_path: exe_path.to_string(),
            args: input.args.trim().to_string(),
            working_dir,
            cover_path: input.cover_path.filter(|s| !s.trim().is_empty()),
            added_at: crate::timeutil::format_iso(now),
            stats: GameStats::default(),
            history: Vec::new(),
            repo: repo.clone(),
            install: None,
        };
        self.library.games.push(game.clone());
        self.save().map_err(|e| e.to_string())?;
        Ok(game)
    }

    pub fn update_game(&mut self, id: &str, patch: GamePatch) -> Result<Game, String> {
        let Some(game) = self.game_mut(id) else {
            return Err(format!("Unbekanntes Spiel: {id}"));
        };
        if let Some(title) = patch.title {
            let title = title.trim();
            if title.is_empty() {
                return Err("Der Titel darf nicht leer sein.".into());
            }
            game.title = title.to_string();
        }
        if let Some(exe_path) = patch.exe_path {
            let exe_path = exe_path.trim();
            // Repo-Spiele dürfen ohne Programmdatei existieren (erst Installation setzt sie).
            if exe_path.is_empty() && game.repo.is_none() {
                return Err("Die Programmdatei darf nicht leer sein.".into());
            }
            game.exe_path = exe_path.to_string();
        }
        if let Some(args) = patch.args {
            game.args = args.trim().to_string();
        }
        if let Some(working_dir) = patch.working_dir {
            game.working_dir = if working_dir.trim().is_empty() {
                parent_dir(&game.exe_path)
            } else {
                working_dir.trim().to_string()
            };
        }
        if let Some(description) = patch.description {
            game.description = description.trim().to_string();
        }
        if let Some(cover_path) = patch.cover_path {
            game.cover_path = cover_path.filter(|s| !s.trim().is_empty());
        }
        if let Some(repo_state) = patch.repo {
            // Doppelt-optional: `Some(Some(..))` setzt/ersetzt, `Some(None)` entfernt.
            let repo = repo_state.map(|r| r.trimmed()).filter(|r| !r.owner.is_empty() || !r.name.is_empty());
            if let Some(repo) = &repo
                && let Err(err) = repo.validate()
            {
                return Err(err);
            }
            game.repo = repo;
        }
        let updated = game.clone();
        self.save().map_err(|e| e.to_string())?;
        Ok(updated)
    }

    /// Entfernt ein Spiel endgültig und liefert eine Kopie zurück (z. B. zum
    /// Aufräumen des Deckbilds).
    pub fn remove_game(&mut self, id: &str) -> Option<Game> {
        let index = self.library.games.iter().position(|g| g.id == id)?;
        let removed = self.library.games.remove(index);
        if self.library.running.as_ref().is_some_and(|r| r.game_id == id) {
            self.library.running = None;
        }
        if let Err(err) = self.save() {
            eprintln!("[store] Speichern nach Entfernen fehlgeschlagen: {err}");
        }
        Some(removed)
    }

    // ------------------------------------------------------------- Statistik

    /// Trägt eine beendete Sitzung in Statistik und Verlauf ein.
    pub fn record_session(&mut self, session: &FinishedSession) -> Result<GameStats, String> {
        if session.seconds == 0 {
            if let Some(stats) = self.game(&session.game_id).map(|g| g.stats.clone()) {
                return Ok(stats);
            }
            return Err(format!("Unbekanntes Spiel: {}", session.game_id));
        }
        let start_ms = crate::timeutil::parse_iso_ms(&session.start);
        let Some(game) = self.game_mut(&session.game_id) else {
            return Err(format!("Unbekanntes Spiel: {}", session.game_id));
        };
        game.stats.total_seconds += session.seconds;
        game.stats.sessions += 1;
        game.history.push(SessionRecord {
            start: session.start.clone(),
            end: session.end.clone(),
            seconds: session.seconds,
        });
        let overflow = game.history.len().saturating_sub(MAX_HISTORY);
        if overflow > 0 {
            game.history.drain(..overflow);
        }
        let is_earlier = |existing: &Option<String>| match (start_ms, existing.as_deref().and_then(crate::timeutil::parse_iso_ms)) {
            (Some(new), Some(old)) => new < old,
            (Some(_), None) => true,
            _ => false,
        };
        let is_later = |existing: &Option<String>| match (start_ms, existing.as_deref().and_then(crate::timeutil::parse_iso_ms)) {
            (Some(new), Some(old)) => new > old,
            (Some(_), None) => true,
            _ => false,
        };
        if is_earlier(&game.stats.first_played_at) {
            game.stats.first_played_at = Some(session.start.clone());
        }
        if is_later(&game.stats.last_played_at) {
            game.stats.last_played_at = Some(session.start.clone());
        }
        let stats = game.stats.clone();
        self.save().map_err(|e| e.to_string())?;
        Ok(stats)
    }

    // ------------------------------------------------------------ Installationen

    /// Installationsverzeichnis eines Repo-Spiels (`games/<id>/`).
    pub fn install_dir(&self, game_id: &str) -> PathBuf {
        self.games_dir.join(game_id)
    }

    /// Zielordner einer (Neu-)Installation. Ein bereits installiertes Spiel bleibt an seinem Ort,
    /// ein neues Spiel kommt unter `<eigener Ordner>/<id>/`, sonst in den Standardordner.
    pub fn install_dir_for(&self, game_id: &str, custom_root: Option<&Path>) -> PathBuf {
        if let Some(install) = self.game(game_id).and_then(|g| g.install.as_ref()) {
            return match &install.dir {
                Some(dir) => PathBuf::from(dir),
                None => self.install_dir(game_id),
            };
        }
        match custom_root {
            Some(root) => root.join(game_id),
            None => self.install_dir(game_id),
        }
    }

    /// Löscht das Installationsverzeichnis eines Spiels (beim Entfernen aus der Bibliothek).
    /// `recorded` ist der gespeicherte Installationsort; gelöscht wird nur ein Ordner,
    /// der genau `<id>` heißt, damit nie versehentlich ein fremder Ordner verschwindet.
    pub fn delete_install_dir(&self, game_id: &str, recorded: Option<&str>) {
        let dir = match recorded {
            Some(dir) => PathBuf::from(dir),
            None => self.install_dir(game_id),
        };
        if dir.file_name().and_then(|n| n.to_str()) != Some(game_id) {
            eprintln!("[store] Installationsordner {} wird nicht gelöscht (Name passt nicht zur Spiel-ID)", dir.display());
            return;
        }
        if dir.is_dir()
            && let Err(err) = fs::remove_dir_all(&dir) {
                eprintln!("[store] Installationsordner konnte nicht gelöscht werden: {err}");
            }
    }

    // ------------------------------------------------------------ Deckbilder

    /// Kopiert ein Bild nach `covers/` (inhaltshash-basiert, dadurch dedupliziert)
    /// und gibt den neuen Pfad zurück.
    pub fn import_cover(&mut self, source: &str) -> Result<String, String> {
        let source_path = Path::new(source);
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|e| COVER_EXTENSIONS.contains(&e.as_str()))
            .ok_or_else(|| "Nicht unterstütztes Bildformat (erlaubt: png, jpg, jpeg, webp, gif, bmp).".to_string())?;
        let bytes = fs::read(source_path).map_err(|e| format!("Deckbild konnte nicht gelesen werden: {e}"))?;
        let target = self.covers_dir.join(format!("{:016x}.{ext}", fnv1a64(&bytes)));
        if !target.exists() {
            fs::write(&target, &bytes).map_err(|e| format!("Deckbild konnte nicht gespeichert werden: {e}"))?;
        }
        Ok(target.to_string_lossy().to_string())
    }

    /// Lädt ein Deckbild von einer HTTP(S)-URL herunter, speichert es in `covers/`
    /// (inhaltshash-basiert) und gibt den lokalen Pfad zurück.
    pub fn import_cover_from_url(&mut self, url: &str) -> Result<String, String> {
        let url = url.trim();
        if url.is_empty() {
            return Err("URL darf nicht leer sein.".into());
        }

        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("Grimoire-Launcher/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| format!("HTTP-Client konnte nicht gestartet werden: {e}"))?;

        let response = client
            .get(url)
            .send()
            .map_err(|e| format!("Cover konnte nicht heruntergeladen werden: {e}"))?;

        if !response.status().is_success() {
            return Err(format!("Server antwortete mit Status {}", response.status()));
        }

        // Dateiendung ermitteln: zuerst aus der URL (ohne Query/Hash)
        let path_ext = url
            .split('?')
            .next()
            .and_then(|u| u.rsplit('.').next())
            .map(str::to_ascii_lowercase)
            .filter(|e| COVER_EXTENSIONS.contains(&e.as_str()));

        // Fallback: Content-Type Header
        let ext = path_ext.or_else(|| {
            response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(|ct| match ct.split(';').next().unwrap_or("").trim() {
                    "image/png" => Some("png".to_string()),
                    "image/jpeg" => Some("jpg".to_string()),
                    "image/webp" => Some("webp".to_string()),
                    "image/gif" => Some("gif".to_string()),
                    "image/bmp" => Some("bmp".to_string()),
                    _ => None,
                })
        }).unwrap_or_else(|| "png".to_string());

        let bytes = response
            .bytes()
            .map_err(|e| format!("Bilddaten konnten nicht gelesen werden: {e}"))?;

        let target = self.covers_dir.join(format!("{:016x}.{ext}", fnv1a64(&bytes)));
        if !target.exists() {
            fs::write(&target, &bytes).map_err(|e| format!("Deckbild konnte nicht gespeichert werden: {e}"))?;
        }
        Ok(target.to_string_lossy().to_string())
    }

    /// Löscht ein importiertes Deckbild, wenn es im covers-Verzeichnis liegt und
    /// von keinem anderen Spiel mehr verwendet wird. Externe Dateien bleiben unberührt.
    pub fn delete_cover_if_unused(&mut self, cover_path: Option<&str>) {
        let Some(cover) = cover_path.map(Path::new) else {
            return;
        };
        let Ok(resolved) = cover.canonicalize() else {
            return;
        };
        let Ok(root) = self.covers_dir.canonicalize() else {
            return;
        };
        if !resolved.starts_with(&root) {
            return;
        }
        let still_used = self
            .library
            .games
            .iter()
            .filter_map(|g| g.cover_path.as_deref())
            .any(|p| Path::new(p).canonicalize().is_ok_and(|c| c == resolved));
        if still_used {
            return;
        }
        if let Err(err) = fs::remove_file(&resolved)
            && err.kind() != io::ErrorKind::NotFound {
                eprintln!("[store] Deckbild konnte nicht gelöscht werden: {err}");
            }
    }
}

fn parent_dir(exe_path: &str) -> String {
    Path::new(exe_path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| ".".to_string())
}

fn normalize(lib: Library) -> Library {
    let mut games = lib.games;
    for game in &mut games {
        let overflow = game.history.len().saturating_sub(MAX_HISTORY);
        if overflow > 0 {
            game.history.drain(..overflow);
        }
    }
    Library {
        version: LIBRARY_VERSION,
        games,
        running: lib.running,
    }
}

/// Eindeutige Spiel-ID. Der Zähler verhindert Doppelungen, wenn zwei Spiele in
/// derselben Millisekunde angelegt werden (sonst träfe `game_mut` das falsche Spiel).
fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let ms = now_ms() as u64;
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let salt = std::process::id() as u64 ^ ms.rotate_left(17);
    format!("g_{ms:x}_{salt:x}_{seq:x}")
}

/// FNV-1a 64-Bit als inhaltsbasierter Hash für Deckbilder.
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, &b| {
        (hash ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "grimoire-store-{tag}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let store = Store::open(&dir).expect("store opens");
        (store, dir)
    }

    fn input(title: &str, exe: &str) -> GameInput {
        GameInput {
            title: title.into(),
            exe_path: exe.into(),
            args: String::new(),
            working_dir: None,
            description: String::new(),
            cover_path: None,
            repo: None,
        }
    }

    fn cleanup(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn open_creates_dirs_and_persists_games() {
        let (mut store, dir) = temp_store("open");
        assert!(dir.join("covers").is_dir());
        assert!(!dir.join("library.json").exists(), "file is only written on change");

        let game = store.add_game(input("Testspiel", r"C:\Games\test.exe"), 1_700_000_000_000).unwrap();
        assert_eq!(game.working_dir, r"C:\Games");
        assert!(dir.join("library.json").exists());

        let reopened = Store::open(&dir).unwrap();
        assert_eq!(reopened.library.games.len(), 1);
        assert_eq!(reopened.library.games[0].title, "Testspiel");
        assert_eq!(reopened.library.games[0].added_at, "2023-11-14T22:13:20.000Z");
        assert_eq!(reopened.library.version, LIBRARY_VERSION);
        cleanup(&dir);
    }

    #[test]
    fn add_validates_input() {
        let (mut store, dir) = temp_store("validate");
        assert!(store.add_game(input("  ", "x.exe"), 0).is_err());
        assert!(store.add_game(input("Titel", "  "), 0).is_err());
        // Ohne Programmdatei wird die Repo-Verknüpfung zum Pflichtfeld.
        assert!(store.add_game(input("Titel", ""), 0).is_err());
        let mut repo_input = input("Repo-Spiel", "");
        repo_input.repo = Some(RepoLink { owner: "grimoire".into(), name: "nebelburg".into(), asset_pattern: None });
        let game = store.add_game(repo_input, 0).unwrap();
        assert_eq!(game.repo.as_ref().unwrap().name, "nebelburg");
        assert!(game.install.is_none());
        // Ungültige Repo-Angaben werden abgelehnt.
        let mut bad = input("Repo-Spiel", "");
        bad.repo = Some(RepoLink { owner: "grimoire interactive".into(), name: "x".into(), asset_pattern: None });
        assert!(store.add_game(bad, 0).is_err());
        assert!(!store.library.games.is_empty());
        cleanup(&dir);
    }

    #[test]
    fn update_changes_only_given_fields() {
        let (mut store, dir) = temp_store("update");
        let game = store.add_game(input("Alt", r"C:\Games\a.exe"), 0).unwrap();
        let updated = store
            .update_game(
                &game.id,
                GamePatch {
                    title: Some("Neu".into()),
                    cover_path: Some(Some(r"C:\Games\cover.png".into())),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(updated.title, "Neu");
        assert_eq!(updated.exe_path, r"C:\Games\a.exe");
        assert_eq!(updated.cover_path.as_deref(), Some(r"C:\Games\cover.png"));

        let cleared = store
            .update_game(&game.id, GamePatch { cover_path: Some(None), ..Default::default() })
            .unwrap();
        assert!(cleared.cover_path.is_none());

        let moved = store
            .update_game(&game.id, GamePatch { exe_path: Some(r"C:\Other\b.exe".into()), working_dir: Some("  ".into()), ..Default::default() })
            .unwrap();
        assert_eq!(moved.working_dir, r"C:\Other");
        assert!(store.update_game("gibtsnicht", GamePatch::default()).is_err());
        cleanup(&dir);
    }

    #[test]
    fn remove_clears_running_reference() {
        let (mut store, dir) = temp_store("remove");
        let game = store.add_game(input("Weg", "x.exe"), 0).unwrap();
        store.library.running = Some(RunningSession {
            game_id: game.id.clone(),
            pid: 1,
            start: "1970-01-01T00:00:00.000Z".into(),
            last_seen: "1970-01-01T00:00:00.000Z".into(),
        });
        assert!(store.remove_game(&game.id).is_some());
        assert!(store.library.running.is_none());
        assert!(store.remove_game(&game.id).is_none());
        assert!(Store::open(&dir).unwrap().library.games.is_empty());
        cleanup(&dir);
    }

    #[test]
    fn record_session_accumulates_stats_and_history() {
        let (mut store, dir) = temp_store("sessions");
        let game = store.add_game(input("Spiel", "x.exe"), 0).unwrap();
        let session = |start: &str, end: &str, seconds: u64| FinishedSession {
            game_id: game.id.clone(),
            start: start.into(),
            end: end.into(),
            seconds,
        };

        // Zweite Sitzung zuerst eingetragen (z. B. nach Wiederherstellung) – Reihenfolge darf keine Rolle spielen.
        let stats = store.record_session(&session("2024-01-02T10:00:00.000Z", "2024-01-02T10:30:00.000Z", 1800)).unwrap();
        assert_eq!((stats.total_seconds, stats.sessions), (1800, 1));
        assert_eq!(stats.first_played_at.as_deref(), Some("2024-01-02T10:00:00.000Z"));

        let stats = store.record_session(&session("2024-01-01T20:00:00.000Z", "2024-01-01T20:05:00.000Z", 300)).unwrap();
        assert_eq!((stats.total_seconds, stats.sessions), (2100, 2));
        assert_eq!(stats.first_played_at.as_deref(), Some("2024-01-01T20:00:00.000Z"), "earlier start becomes first played");
        assert_eq!(stats.last_played_at.as_deref(), Some("2024-01-02T10:00:00.000Z"), "later start stays last played");
        assert_eq!(store.game(&game.id).unwrap().history.len(), 2);

        // Sitzungen mit 0 Sekunden werden nicht gezählt.
        let stats = store.record_session(&session("2024-01-03T10:00:00.000Z", "2024-01-03T10:00:00.000Z", 0)).unwrap();
        assert_eq!(stats.sessions, 2);
        assert_eq!(stats.last_played_at.as_deref(), Some("2024-01-02T10:00:00.000Z"));

        assert!(store.record_session(&FinishedSession {
            game_id: "unbekannt".into(),
            start: String::new(),
            end: String::new(),
            seconds: 10,
        }).is_err());

        let reopened = Store::open(&dir).unwrap();
        assert_eq!(reopened.game(&game.id).unwrap().stats.total_seconds, 2100);
        cleanup(&dir);
    }

    #[test]
    fn history_is_capped() {
        let (mut store, dir) = temp_store("cap");
        let game = store.add_game(input("Spiel", "x.exe"), 0).unwrap();
        for i in 0..(MAX_HISTORY + 25) {
            store
                .record_session(&FinishedSession {
                    game_id: game.id.clone(),
                    start: crate::timeutil::format_iso(i as i64 * 60_000),
                    end: crate::timeutil::format_iso(i as i64 * 60_000 + 30_000),
                    seconds: 30,
                })
                .unwrap();
        }
        let game = store.game(&game.id).unwrap();
        assert_eq!(game.history.len(), MAX_HISTORY);
        assert_eq!(game.history[0].start, crate::timeutil::format_iso(25 * 60_000), "oldest entries are dropped");
        assert_eq!(game.stats.sessions as usize, MAX_HISTORY + 25);
        cleanup(&dir);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_reset() {
        let (mut store, dir) = temp_store("corrupt");
        store.add_game(input("Spiel", "x.exe"), 0).unwrap();
        fs::write(dir.join("library.json"), "{ nicht json").unwrap();
        let store = Store::open(&dir).unwrap();
        assert!(store.library.games.is_empty());
        let backups: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.contains("corrupt")).collect();
        assert_eq!(backups.len(), 1);
        cleanup(&dir);
    }

    #[test]
    fn import_cover_copies_and_deduplicates() {
        let (mut store, dir) = temp_store("cover");
        let src_dir = dir.join("src");
        fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("bild.PNG");
        fs::write(&src, b"fake-png-bytes").unwrap();

        let imported = store.import_cover(src.to_str().unwrap()).unwrap();
        assert!(imported.ends_with(".png"), "{imported}");
        assert!(Path::new(&imported).starts_with(dir.join("covers")));
        assert_eq!(fs::read_to_string(&imported).unwrap(), "fake-png-bytes");

        let again = store.import_cover(src.to_str().unwrap()).unwrap();
        assert_eq!(imported, again, "same content maps to same file");

        let bad = src_dir.join("bild.txt");
        fs::write(&bad, b"x").unwrap();
        assert!(store.import_cover(bad.to_str().unwrap()).is_err());
        assert!(store.import_cover(src_dir.join("fehlt.png").to_str().unwrap()).is_err());
        cleanup(&dir);
    }

    #[test]
    fn game_ids_are_unique_even_within_one_millisecond() {
        let ids: std::collections::HashSet<String> = (0..1000).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 1000);
    }

    #[test]
    fn delete_cover_only_removes_unused_imports() {
        let (mut store, dir) = temp_store("delcover");
        let src = dir.join("src.png");
        fs::write(&src, b"cover").unwrap();
        let imported = store.import_cover(src.to_str().unwrap()).unwrap();
        let a = store.add_game(input("A", "a.exe"), 0).unwrap();
        let b = store.add_game(input("B", "b.exe"), 0).unwrap();
        store.update_game(&a.id, GamePatch { cover_path: Some(Some(imported.clone())), ..Default::default() }).unwrap();
        store.update_game(&b.id, GamePatch { cover_path: Some(Some(imported.clone())), ..Default::default() }).unwrap();

        store.delete_cover_if_unused(Some(&imported));
        assert!(Path::new(&imported).exists(), "still used by two games");

        store.update_game(&b.id, GamePatch { cover_path: Some(None), ..Default::default() }).unwrap();
        store.delete_cover_if_unused(Some(&imported));
        assert!(Path::new(&imported).exists(), "still used by one game");

        store.remove_game(&a.id);
        store.delete_cover_if_unused(Some(&imported));
        assert!(!Path::new(&imported).exists(), "unused cover is deleted");

        // Externe Dateien (nicht in covers/) werden nie gelöscht.
        store.delete_cover_if_unused(Some(src.to_str().unwrap()));
        assert!(src.exists());
        cleanup(&dir);
    }

    #[test]
    fn install_dir_for_keeps_existing_location_and_uses_custom_root_for_new_games() {
        let (mut store, dir) = temp_store("install-dir-for");
        let game = store.add_game(input("Spiel", "C:\\spiel.exe"), 1).expect("added");
        let root = dir.join("eigene-spiele");

        // Neues Spiel: eigener Ordner, sonst Standard.
        assert_eq!(store.install_dir_for(&game.id, Some(&root)), root.join(&game.id));
        assert_eq!(store.install_dir_for(&game.id, None), store.install_dir(&game.id));

        // Alte Installation ohne gespeicherten Ort: bleibt im Standardordner, auch wenn ein eigener Ordner gesetzt ist.
        store.game_mut(&game.id).unwrap().install = Some(InstallInfo {
            tag: "v1".into(),
            asset_name: "a.zip".into(),
            installed_at: String::new(),
            dir: None,
        });
        assert_eq!(store.install_dir_for(&game.id, Some(&root)), store.install_dir(&game.id));

        // Gespeicherter Ort gewinnt.
        let elsewhere = dir.join("woanders").join(&game.id);
        store.game_mut(&game.id).unwrap().install.as_mut().unwrap().dir = Some(elsewhere.to_string_lossy().to_string());
        assert_eq!(store.install_dir_for(&game.id, Some(&root)), elsewhere);
        cleanup(&dir);
    }

    #[test]
    fn delete_install_dir_only_removes_folders_named_after_the_game() {
        let (store, dir) = temp_store("delete-guard");
        let safe = dir.join("spiele").join("abc");
        let foreign = dir.join("wichtige-dateien");
        fs::create_dir_all(&safe).unwrap();
        fs::create_dir_all(&foreign).unwrap();
        store.delete_install_dir("abc", Some(safe.to_str().unwrap()));
        assert!(!safe.exists());
        store.delete_install_dir("abc", Some(foreign.to_str().unwrap()));
        assert!(foreign.exists(), "fremder Ordner darf nicht gelöscht werden");
        cleanup(&dir);
    }
}
