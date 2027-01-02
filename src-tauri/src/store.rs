//! Persistenter Speicher der Bibliothek: `library.json` im App-Datenverzeichnis
//! plus `covers/` für importierte Deckbilder. Schreiben erfolgt atomar
//! (temporäre Datei, auf die Platte zwingen, dann Umbenennen), damit ein Absturz
//! oder Stromausfall mitten im Schreiben die Datei nicht beschädigt. Nach jedem
//! Speichern liegt dieselbe Fassung zusätzlich in `library.json.bak`; ist
//! `library.json` trotzdem einmal unlesbar, wird diese Sicherung wiederhergestellt.

use std::{
    fs, io,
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
        let library = Self::load(&file, true)?;
        let mut store = Self {
            file,
            covers_dir,
            games_dir,
            library,
        };
        store.prune_legacy_games();
        Ok(store)
    }

    /// Entfernt Bibliothekseinträge des alten, falschen Projekts `Trobikus/archiv-des-vergessens`
    /// (ersetzt durch `archiv-des-vergessens-2`). Vorher wird eine Sicherung der Bibliothek angelegt;
    /// ein gerade laufendes Spiel bleibt unangetastet.
    fn prune_legacy_games(&mut self) {
        let running_id = self.library.running.as_ref().map(|r| r.game_id.clone());
        let legacy: Vec<(String, Option<String>)> = self
            .library
            .games
            .iter()
            .filter(|g| is_legacy_archiv(g) && running_id.as_deref() != Some(g.id.as_str()))
            .map(|g| (g.id.clone(), g.install.as_ref().and_then(|i| i.dir.clone())))
            .collect();
        if legacy.is_empty() {
            return;
        }
        let backup = self.file.with_extension(format!("json.bak-legacy-{}", now_ms()));
        if fs::copy(&self.file, &backup).is_err() {
            return; // ohne Sicherung nichts löschen
        }
        for (id, dir) in &legacy {
            self.delete_install_dir(id, dir.as_deref());
            self.library.games.retain(|g| &g.id != id);
        }
        if let Err(err) = self.save() {
            eprintln!("[store] Bereinigung des alten Archiv-Eintrags konnte nicht gespeichert werden: {err}");
        }
    }

    /// `restore`: Bei unlesbarer Datei die Sicherung `library.json.bak` heranziehen (nur ein Versuch).
    fn load(file: &Path, restore: bool) -> io::Result<Library> {
        let text = match fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Library::default()),
            Err(e) => return Err(e),
        };
        let mut value = match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(v) if v.is_object() => v,
            other => {
                let err = other.err().map(|e| e.to_string()).unwrap_or_else(|| "kein JSON-Objekt".into());
                return Self::quarantine(file, &err, restore);
            }
        };
        let version = value.get("version").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if version > LIBRARY_VERSION {
            // Nie überschreiben: ein neuerer Launcher hat diese Bibliothek geschrieben.
            return Err(io::Error::other(format!(
                "Die Bibliothek wurde mit einer neueren Launcher-Version (Format {version}) angelegt. Bitte den Launcher aktualisieren; die Datei wurde nicht verändert."
            )));
        }
        if version < LIBRARY_VERSION {
            let backup = file.with_extension(format!("json.bak-v{version}-{}", now_ms()));
            fs::copy(file, &backup)?;
            eprintln!("[store] Migration der Bibliothek v{version} -> v{LIBRARY_VERSION} (Sicherung: {})", backup.display());
            if let Err(err) = migrate(&mut value, version) {
                return Err(io::Error::other(format!(
                    "Migration der Bibliothek fehlgeschlagen ({err}). Die Originaldatei und die Sicherung {} sind unverändert.",
                    backup.display()
                )));
            }
        }
        match serde_json::from_value::<Library>(value) {
            Ok(lib) => {
                if let Err(err) = validate_library(&lib) {
                    return Err(io::Error::other(format!("Bibliothek ist inkonsistent ({err}); die Datei wurde nicht verändert.")));
                }
                Ok(normalize(lib))
            }
            Err(err) if version < LIBRARY_VERSION => {
                Err(io::Error::other(format!("Bibliothek nach der Migration ungültig ({err}); die Originaldatei wurde nicht verändert.")))
            }
            Err(err) => Self::quarantine(file, &err.to_string(), restore),
        }
    }

    fn backup_file(file: &Path) -> PathBuf {
        file.with_extension("json.bak")
    }

    /// Beschädigte Datei nicht überschreiben, sondern zur Diagnose sichern. Danach wird die letzte gute Fassung
    /// (`library.json.bak`) wiederhergestellt; gibt es keine brauchbare, startet eine leere Bibliothek.
    fn quarantine(file: &Path, err: &str, restore: bool) -> io::Result<Library> {
        let corrupt = file.with_extension(format!("json.corrupt-{}", now_ms()));
        fs::rename(file, &corrupt)?;
        eprintln!("[store] library.json beschädigt ({err}); gesichert unter {}", corrupt.display());
        let backup = Self::backup_file(file);
        if restore && backup.is_file() {
            match crate::fsutil::copy_atomic(&backup, file).and_then(|_| Self::load(file, false)) {
                Ok(library) => {
                    eprintln!("[store] Bibliothek aus der Sicherung {} wiederhergestellt.", backup.display());
                    return Ok(library);
                }
                Err(err) => eprintln!("[store] Sicherung {} nicht verwendbar: {err}", backup.display()),
            }
        }
        Ok(Library::default())
    }

    pub fn save(&self) -> io::Result<()> {
        // Nie eine leere Datei schreiben, falls das Serialisieren scheitert.
        let json = serde_json::to_string_pretty(&self.library).map_err(io::Error::other)?;
        crate::fsutil::write_atomic(&self.file, json.as_bytes())?;
        // Zweite, gleich aktuelle Fassung daneben: wird `library.json` später unlesbar (Plattenfehler, fremdes Programm),
        // geht kein Spielstand verloren. Ein Fehler hier ist kein Speicherfehler.
        if let Err(err) = crate::fsutil::write_atomic(&Self::backup_file(&self.file), json.as_bytes()) {
            eprintln!("[store] Sicherung der Bibliothek fehlgeschlagen: {err}");
        }
        Ok(())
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
            auto_update: crate::model::default_auto_update(),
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

    /// Schaltet die automatischen Updates eines Spiels ein oder aus.
    pub fn set_auto_update(&mut self, id: &str, enabled: bool) -> Result<Game, String> {
        let Some(game) = self.game_mut(id) else {
            return Err(format!("Unbekanntes Spiel: {id}"));
        };
        let previous = game.auto_update;
        game.auto_update = enabled;
        let updated = game.clone();
        if let Err(err) = self.save() {
            // Nicht gespeichert: auch im Arbeitsspeicher zurücknehmen, sonst zeigt der Schalter etwas, das nicht hält.
            if let Some(game) = self.game_mut(id) {
                game.auto_update = previous;
            }
            return Err(crate::install::io_message("Die Einstellung konnte nicht gespeichert werden", &err));
        }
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

    /// Datenverzeichnis des Launchers (enthält `games/`, `downloads/`, `manifests/`).
    pub fn data_dir(&self) -> PathBuf {
        self.games_dir.parent().unwrap_or(&self.games_dir).to_path_buf()
    }

    /// Ordner der bestehenden Installation eines Spiels – nur, wenn er genau `<id>` heißt, damit beim
    /// Deinstallieren nie versehentlich ein fremder Ordner verschwindet.
    pub fn uninstall_target(&self, game_id: &str) -> Result<PathBuf, String> {
        let game = self.game(game_id).ok_or_else(|| format!("Unbekanntes Spiel: {game_id}"))?;
        let install = game.install.as_ref().ok_or("Dieses Spiel ist nicht installiert.")?;
        let dir = match &install.dir {
            Some(dir) => PathBuf::from(dir),
            None => self.install_dir(game_id),
        };
        if dir.file_name().and_then(|n| n.to_str()) != Some(game_id) {
            return Err(format!(
                "Der Installationsordner „{}“ gehört nicht eindeutig zu diesem Spiel und wird deshalb nicht gelöscht.",
                dir.display()
            ));
        }
        Ok(dir)
    }

    /// Trägt ein Spiel als „nicht installiert“ ein. Eintrag, Spielzeit, Sitzungsverlauf und Deckbild bleiben.
    /// Scheitert das Speichern, bleibt auch der Stand im Arbeitsspeicher unverändert.
    pub fn mark_uninstalled(&mut self, game_id: &str) -> Result<Game, String> {
        let game = self.game_mut(game_id).ok_or_else(|| format!("Unbekanntes Spiel: {game_id}"))?;
        let previous = game.clone();
        game.install = None;
        game.exe_path = String::new();
        game.working_dir = String::new();
        let updated = game.clone();
        if let Err(err) = self.save() {
            if let Some(game) = self.game_mut(game_id) {
                *game = previous;
            }
            return Err(format!("Bibliothek konnte nicht gespeichert werden: {err}"));
        }
        Ok(updated)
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
    /// und gibt den neuen Pfad zurück. Das Format wird am Inhalt geprüft, nicht an der Endung.
    pub fn import_cover(&mut self, source: &str) -> Result<String, String> {
        let source_path = Path::new(source);
        source_path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|e| COVER_EXTENSIONS.contains(&e.as_str()))
            .ok_or_else(|| "Nicht unterstütztes Bildformat (erlaubt: png, jpg, jpeg, webp, gif, bmp).".to_string())?;
        let meta = fs::metadata(source_path).map_err(|e| format!("Deckbild konnte nicht gelesen werden: {e}"))?;
        if meta.len() > crate::netguard::MAX_IMAGE_BYTES {
            return Err("Das Bild ist zu groß (Limit 8 MiB).".into());
        }
        let bytes = fs::read(source_path).map_err(|e| format!("Deckbild konnte nicht gelesen werden: {e}"))?;
        self.import_cover_bytes(&bytes)
    }

    /// Speichert bereits geladene Bilddaten (Format wird am Inhalt erkannt) in `covers/`.
    pub fn import_cover_bytes(&mut self, bytes: &[u8]) -> Result<String, String> {
        let ext = crate::netguard::sniff_image(bytes)
            .ok_or("Die Datei ist kein unterstütztes Bild (PNG, JPEG, GIF, WebP, BMP).")?;
        let target = self.covers_dir.join(format!("{:016x}.{ext}", fnv1a64(bytes)));
        if !target.exists() {
            fs::write(&target, bytes).map_err(|e| format!("Deckbild konnte nicht gespeichert werden: {e}"))?;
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

/// Ordner einer Programmdatei. Trennt bewusst selbst an `\` und `/`, damit ein Windows-Pfad auch
/// auf anderen Plattformen (CI, Tests) richtig zerlegt wird; unter Windows ändert sich nichts.
fn parent_dir(exe_path: &str) -> String {
    match exe_path.rfind(['\\', '/']) {
        None => ".".to_string(),
        Some(0) => exe_path[..1].to_string(),
        // Laufwerkswurzel („C:\spiel.exe“) behält den Trenner.
        Some(i) if exe_path[..i].ends_with(':') => exe_path[..=i].to_string(),
        Some(i) => exe_path[..i].to_string(),
    }
}

/// Ein Migrationsschritt hebt das JSON von Version `n` auf `n + 1`.
type MigrationStep = fn(&mut serde_json::Value) -> Result<(), String>;

/// Explizite Migrationskette: Index = Quellversion. Neue Formate hängen einen Schritt an
/// und erhöhen `LIBRARY_VERSION`.
const MIGRATIONS: [MigrationStep; 1] = [migrate_v0_to_v1];

/// v0 (ohne `version`-Feld) -> v1: Version eintragen, fehlende Pflichtlisten ergänzen.
fn migrate_v0_to_v1(v: &mut serde_json::Value) -> Result<(), String> {
    let obj = v.as_object_mut().ok_or("Wurzel ist kein Objekt")?;
    match obj.get("games") {
        None | Some(serde_json::Value::Null) => {
            obj.insert("games".into(), serde_json::json!([]));
        }
        Some(g) if g.is_array() => {}
        Some(_) => return Err("`games` ist keine Liste".into()),
    }
    obj.insert("version".into(), 1.into());
    Ok(())
}

fn migrate(value: &mut serde_json::Value, from: u32) -> Result<(), String> {
    for (version, step) in MIGRATIONS.iter().enumerate().skip(from as usize) {
        step(value).map_err(|e| format!("Schritt v{version}: {e}"))?;
    }
    Ok(())
}

/// Prüft die Bibliothek auf Konsistenz (eindeutige, nicht leere IDs).
fn validate_library(lib: &Library) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    for g in &lib.games {
        if g.id.trim().is_empty() {
            return Err("Spiel ohne ID".into());
        }
        if !seen.insert(g.id.as_str()) {
            return Err(format!("doppelte Spiel-ID {}", g.id));
        }
    }
    Ok(())
}

/// Alter Eintrag mit Repo-Verknüpfung auf `Trobikus/archiv-des-vergessens` (ohne `-2`).
fn is_legacy_archiv(g: &Game) -> bool {
    g.repo.as_ref().is_some_and(|r| {
        r.owner.eq_ignore_ascii_case("Trobikus") && r.name.eq_ignore_ascii_case("archiv-des-vergessens")
    })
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
    fn auto_update_switch_is_saved_per_game() {
        let (mut store, dir) = temp_store("auto-update");
        let a = store.add_game(input("A", "/a/run"), 1).unwrap();
        let b = store.add_game(input("B", "/b/run"), 2).unwrap();
        assert!(a.auto_update && b.auto_update, "neue Spiele aktualisieren sich von selbst");
        assert!(!store.set_auto_update(&a.id, false).unwrap().auto_update);
        assert!(store.set_auto_update("gibt-es-nicht", false).is_err());
        let reopened = Store::open(&dir).unwrap();
        assert!(!reopened.game(&a.id).unwrap().auto_update, "aus bleibt aus");
        assert!(reopened.game(&b.id).unwrap().auto_update, "das andere Spiel ist nicht betroffen");
        cleanup(&dir);
    }

    #[test]
    fn parent_dir_splits_windows_and_unix_paths() {
        assert_eq!(parent_dir(r"C:\Games\test.exe"), r"C:\Games");
        assert_eq!(parent_dir(r"C:\test.exe"), r"C:\");
        assert_eq!(parent_dir("/opt/spiel/run"), "/opt/spiel");
        assert_eq!(parent_dir("/run"), "/");
        assert_eq!(parent_dir("run.exe"), ".");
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
    fn legacy_archiv_entry_is_pruned_on_open_but_new_one_stays() {
        let (mut store, dir) = temp_store("legacy");
        let mut old = input("Archiv des Vergessens", r"C:\Games\alt.exe");
        old.repo = Some(RepoLink { owner: "Trobikus".into(), name: "archiv-des-vergessens".into(), asset_pattern: None });
        let mut new = input("Archiv des Vergessens", r"C:\Games\neu.exe");
        new.repo = Some(RepoLink { owner: "Trobikus".into(), name: "archiv-des-vergessens-2".into(), asset_pattern: None });
        store.add_game(old, 1_700_000_000_000).unwrap();
        let keep = store.add_game(new, 1_700_000_000_001).unwrap();
        store.add_game(input("Eigenes Spiel", r"C:\Games\x.exe"), 1_700_000_000_002).unwrap();

        let reopened = Store::open(&dir).unwrap();
        assert_eq!(reopened.library.games.len(), 2);
        assert!(reopened.library.games.iter().any(|g| g.id == keep.id));
        assert!(std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().contains("bak-legacy")));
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
            process_start: None,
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

    fn write_library(dir: &Path, json: &str) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let f = dir.join("library.json");
        fs::write(&f, json).unwrap();
        f
    }
    fn tmp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("grimoire-mig-{tag}-{}-{}", std::process::id(), now_ms()))
    }

    #[test]
    fn v0_library_is_migrated_with_backup_and_keeps_games() {
        let dir = tmp_dir("v0");
        let game = r#"{"id":"g1","title":"Alt","description":"","exePath":"C:/a.exe","args":"","workingDir":"","coverPath":null,"addedAt":"2020-01-01T00:00:00.000Z","stats":{"totalSeconds":42,"sessions":1,"lastPlayedAt":null},"history":[]}"#;
        let json = format!(r#"{{"games":[{game}],"running":null}}"#);
        let f = write_library(&dir, &json);
        let store = Store::open(&dir);
        match store {
            Ok(store) => {
                assert_eq!(store.library.version, LIBRARY_VERSION);
                assert_eq!(store.library.games.len(), 1);
                assert_eq!(store.library.games[0].title, "Alt");
            }
            Err(e) => panic!("{e}"),
        }
        let backups: Vec<_> = fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".bak-v0-")).collect();
        assert_eq!(backups.len(), 1, "Sicherung vor der Migration");
        assert_eq!(fs::read_to_string(backups[0].path()).unwrap(), json);
        assert_eq!(fs::read_to_string(&f).unwrap(), json, "Datei wird erst beim nächsten Speichern ersetzt");
        cleanup(&dir);
    }

    #[test]
    fn newer_library_is_refused_and_left_untouched() {
        let dir = tmp_dir("future");
        let json = r#"{"version":99,"games":[],"running":null,"neuesFeld":1}"#;
        let f = write_library(&dir, json);
        let err = Store::open(&dir).err().expect("muss abgelehnt werden");
        assert!(err.to_string().contains("neueren"), "{err}");
        assert_eq!(fs::read_to_string(&f).unwrap(), json);
        cleanup(&dir);
    }

    #[test]
    fn failed_migration_or_inconsistent_library_never_destroys_the_original() {
        let dir = tmp_dir("badmig");
        let json = r#"{"games":"kaputt"}"#;
        let f = write_library(&dir, json);
        assert!(Store::open(&dir).is_err());
        assert_eq!(fs::read_to_string(&f).unwrap(), json);
        cleanup(&dir);

        let dir = tmp_dir("dupe");
        let g = r#"{"id":"x","title":"A","description":"","exePath":"a","args":"","workingDir":"","coverPath":null,"addedAt":"2020-01-01T00:00:00.000Z","stats":{"totalSeconds":0,"sessions":0,"lastPlayedAt":null},"history":[]}"#;
        let json = format!(r#"{{"version":1,"games":[{g},{g}],"running":null}}"#);
        let f = write_library(&dir, &json);
        assert!(Store::open(&dir).err().unwrap().to_string().contains("doppelte"));
        assert_eq!(fs::read_to_string(&f).unwrap(), json);
        cleanup(&dir);
    }

    #[test]
    fn current_version_needs_no_backup() {
        let dir = tmp_dir("cur");
        write_library(&dir, r#"{"version":1,"games":[],"running":null}"#);
        Store::open(&dir).unwrap();
        assert!(!fs::read_dir(&dir).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".bak-")));
        cleanup(&dir);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_reset() {
        let (mut store, dir) = temp_store("corrupt");
        store.add_game(input("Spiel", "x.exe"), 0).unwrap();
        fs::write(dir.join("library.json"), "{ nicht json").unwrap();
        fs::remove_file(dir.join("library.json.bak")).unwrap(); // ohne Sicherung
        let store = Store::open(&dir).unwrap();
        assert!(store.library.games.is_empty());
        let backups: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.contains("corrupt")).collect();
        assert_eq!(backups.len(), 1);
        cleanup(&dir);
    }

    #[test]
    fn corrupt_file_is_restored_from_the_last_saved_copy() {
        let (mut store, dir) = temp_store("restore");
        store.add_game(input("Erstes", "a.exe"), 0).unwrap();
        store.add_game(input("Zweites", "b.exe"), 1).unwrap();
        // library.json wird nachträglich unlesbar (Plattenfehler, fremdes Programm).
        fs::write(dir.join("library.json"), "{ nicht json").unwrap();
        let store = Store::open(&dir).unwrap();
        let titles: Vec<_> = store.library.games.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, ["Erstes", "Zweites"], "der letzte gespeicherte Stand kommt vollständig zurück");
        assert!(dir.join("library.json").is_file(), "die Wiederherstellung wird sofort festgeschrieben");
        // Auch ein zweiter Start sieht die Spiele.
        assert_eq!(Store::open(&dir).unwrap().library.games.len(), 2);
        cleanup(&dir);
    }

    #[test]
    fn unusable_backup_falls_back_to_an_empty_library() {
        let (mut store, dir) = temp_store("restore-bad");
        store.add_game(input("Spiel", "x.exe"), 0).unwrap();
        fs::write(dir.join("library.json"), "{ nicht json").unwrap();
        fs::write(dir.join("library.json.bak"), "auch kaputt").unwrap();
        let store = Store::open(&dir).unwrap();
        assert!(store.library.games.is_empty());
        cleanup(&dir);
    }

    #[test]
    fn import_cover_copies_and_deduplicates() {
        let (mut store, dir) = temp_store("cover");
        let src_dir = dir.join("src");
        fs::create_dir_all(&src_dir).unwrap();
        let src = src_dir.join("bild.PNG");
        fs::write(&src, b"\x89PNG\r\n\x1a\nfake-png-bytes").unwrap();

        let imported = store.import_cover(src.to_str().unwrap()).unwrap();
        assert!(imported.ends_with(".png"), "{imported}");
        assert!(Path::new(&imported).starts_with(dir.join("covers")));
        assert!(fs::read(&imported).unwrap().ends_with(b"fake-png-bytes"));

        let again = store.import_cover(src.to_str().unwrap()).unwrap();
        assert_eq!(imported, again, "same content maps to same file");

        let bad = src_dir.join("bild.txt");
        fs::write(&bad, b"x").unwrap();
        assert!(store.import_cover(bad.to_str().unwrap()).is_err());
        let fake = src_dir.join("fake.png");
        fs::write(&fake, b"<svg onload=alert(1)>").unwrap();
        assert!(store.import_cover(fake.to_str().unwrap()).unwrap_err().contains("kein unterstütztes Bild"), "Endung .png genügt nicht");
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
        fs::write(&src, b"\x89PNG\r\n\x1a\ncover").unwrap();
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
    fn uninstall_keeps_entry_playtime_history_and_cover() {
        let (mut store, dir) = temp_store("uninstall");
        let game = store.add_game(input("Spiel", "C:\\spiel.exe"), 1).expect("added");
        let id = game.id.clone();
        assert!(store.uninstall_target(&id).unwrap_err().contains("nicht installiert"));
        assert!(store.uninstall_target("unbekannt").is_err());

        store
            .record_session(&FinishedSession { game_id: id.clone(), start: "2024-01-02T10:00:00.000Z".into(), end: "2024-01-02T10:30:00.000Z".into(), seconds: 1800 })
            .unwrap();
        {
            let game = store.game_mut(&id).unwrap();
            game.cover_path = Some("cover.png".into());
            game.install = Some(InstallInfo { tag: "v1".into(), asset_name: "a.zip".into(), installed_at: String::new(), dir: None });
        }
        // Ohne gespeicherten Ort gilt der Standardordner; ein Ordner mit fremdem Namen wird nie freigegeben.
        assert_eq!(store.uninstall_target(&id).unwrap(), store.install_dir(&id));
        store.game_mut(&id).unwrap().install.as_mut().unwrap().dir = Some(dir.join("wichtige-dateien").to_string_lossy().to_string());
        assert!(store.uninstall_target(&id).unwrap_err().contains("nicht gelöscht"));
        let elsewhere = dir.join("woanders").join(&id);
        store.game_mut(&id).unwrap().install.as_mut().unwrap().dir = Some(elsewhere.to_string_lossy().to_string());
        assert_eq!(store.uninstall_target(&id).unwrap(), elsewhere);

        let after = store.mark_uninstalled(&id).unwrap();
        assert!(after.install.is_none() && after.exe_path.is_empty() && after.working_dir.is_empty());
        assert!(store.mark_uninstalled("unbekannt").is_err());

        // Auch nach einem Neustart: Eintrag, Spielzeit, Verlauf und Deckbild sind noch da.
        let reopened = Store::open(&dir).unwrap();
        let game = reopened.game(&id).expect("Eintrag bleibt in der Bibliothek");
        assert!(game.install.is_none());
        assert_eq!((game.stats.total_seconds, game.stats.sessions, game.history.len()), (1800, 1, 1));
        assert_eq!(game.stats.last_played_at.as_deref(), Some("2024-01-02T10:00:00.000Z"));
        assert_eq!(game.cover_path.as_deref(), Some("cover.png"));
        // Eine spätere Neuinstallation folgt wieder dem eingestellten Ordner.
        assert_eq!(reopened.install_dir_for(&id, Some(&dir.join("neu"))), dir.join("neu").join(&id));
        assert_eq!(reopened.data_dir(), dir);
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
