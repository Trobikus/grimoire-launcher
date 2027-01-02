//! „Dateien prüfen“: Prüfliste einer Installation und der Vergleich der Spieldateien damit.
//!
//! Beim Installieren hält der Launcher für jede Datei Größe und SHA-256 fest (`<daten>/manifests/<spiel-id>.json`,
//! bewusst außerhalb des Spielordners). Die Prüfung liest später alle Dateien erneut und meldet, was fehlt oder
//! abweicht. Zusätzliche Dateien (Spielstände, Einstellungen, Protokolle) zählen nicht als Fehler.
//! Repariert wird, indem das signierte Paket neu geladen und die Installation ersetzt wird (siehe `repair_game`).

use std::{
    fs::{self, File},
    io::Read as _,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

/// Fortschritt einer laufenden Prüfung (Nutzlast: [`VerifyProgress`]).
pub const EVENT_VERIFY_PROGRESS: &str = "verify:progress";

const MANIFEST_VERSION: u32 = 1;
/// Mehr Dateien fasst eine Prüfliste nicht (Schutz vor absurd großen Ordnern).
const MAX_FILES: usize = 500_000;
/// So viele betroffene Dateien werden höchstens namentlich gemeldet (die Zähler stimmen trotzdem).
pub const MAX_LISTED: usize = 50;
const MAX_DEPTH: usize = 64;

/// Eine Datei der Installation. `path` ist relativ zum Installationsordner, mit `/` getrennt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// Prüfliste einer Installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileManifest {
    pub version: u32,
    /// Installierte Version, zu der die Liste gehört.
    pub tag: String,
    pub created_at: String,
    pub files: Vec<FileEntry>,
}

impl FileManifest {
    pub fn new(tag: &str, created_at: &str, files: Vec<FileEntry>) -> Self {
        Self { version: MANIFEST_VERSION, tag: tag.to_string(), created_at: created_at.to_string(), files }
    }
}

/// Warum eine Prüfung (oder das Erstellen der Liste) vorzeitig endet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Interrupted {
    Cancelled,
    Failed(String),
}

/// Spiel-IDs werden als Dateiname verwendet: nur die Zeichen zulassen, die der Launcher selbst vergibt.
fn safe_id(game_id: &str) -> bool {
    !game_id.is_empty() && game_id.len() <= 128 && game_id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// `<daten>/manifests/<spiel-id>.json`; `None` bei einer ID, die kein sicherer Dateiname ist.
pub fn manifest_path(data_dir: &Path, game_id: &str) -> Option<PathBuf> {
    safe_id(game_id).then(|| data_dir.join("manifests").join(format!("{game_id}.json")))
}

pub fn save_manifest(data_dir: &Path, game_id: &str, manifest: &FileManifest) -> Result<(), String> {
    let path = manifest_path(data_dir, game_id).ok_or("Ungültige Spiel-ID.")?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Prüfliste konnte nicht gespeichert werden: {e}"))?;
    }
    let json = serde_json::to_vec(manifest).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic(&path, &json).map_err(|e| format!("Prüfliste konnte nicht gespeichert werden: {e}"))
}

/// Liest die Prüfliste; `None`, wenn es keine (lesbare, passende) gibt.
pub fn load_manifest(data_dir: &Path, game_id: &str) -> Option<FileManifest> {
    let bytes = fs::read(manifest_path(data_dir, game_id)?).ok()?;
    let manifest: FileManifest = serde_json::from_slice(&bytes).ok()?;
    (manifest.version == MANIFEST_VERSION).then_some(manifest)
}

pub fn delete_manifest(data_dir: &Path, game_id: &str) {
    if let Some(path) = manifest_path(data_dir, game_id) {
        let _ = fs::remove_file(path);
    }
}

/// Alle regulären Dateien unter `dir` als (relativer Pfad mit `/`, Größe), nach Pfad sortiert.
/// Verknüpfungen (Symlinks) werden nie verfolgt.
fn list_files(dir: &Path) -> Result<Vec<(String, u64)>, String> {
    fn walk(base: &Path, dir: &Path, depth: usize, out: &mut Vec<(String, u64)>) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err("Der Spielordner ist zu tief verschachtelt.".into());
        }
        let entries = fs::read_dir(dir).map_err(|e| format!("Ordner nicht lesbar ({}): {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Ordner nicht lesbar ({}): {e}", dir.display()))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| format!("Datei nicht lesbar ({}): {e}", path.display()))?;
            if meta.is_dir() {
                walk(base, &path, depth + 1, out)?;
            } else if meta.is_file() {
                let rel = path.strip_prefix(base).map_err(|_| "Interner Fehler: Pfad außerhalb des Spielordners.".to_string())?;
                let rel: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
                out.push((rel.join("/"), meta.len()));
                if out.len() > MAX_FILES {
                    return Err("Der Spielordner enthält zu viele Dateien.".into());
                }
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, 0, &mut out)?;
    out.sort();
    Ok(out)
}

/// Gesamtgröße aller Dateien unter `dir` in Bytes; `None`, wenn der Ordner fehlt oder nicht lesbar ist.
pub fn dir_size(dir: &Path) -> Option<u64> {
    if !dir.is_dir() {
        return None;
    }
    list_files(dir).ok().map(|files| files.iter().map(|(_, size)| size).sum())
}

/// SHA-256 einer Datei (hex). `on_bytes` erfährt jeden gelesenen Block; `cancel` bricht zwischen zwei Blöcken ab.
fn hash_file(path: &Path, cancel: &dyn Fn() -> bool, on_bytes: &mut dyn FnMut(u64)) -> Result<String, Interrupted> {
    use sha2::{Digest as _, Sha256};
    let mut file = File::open(path).map_err(|e| Interrupted::Failed(crate::install::io_message(&format!("Datei nicht lesbar ({})", path.display()), &e)))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        if cancel() {
            return Err(Interrupted::Cancelled);
        }
        let read = file
            .read(&mut buffer)
            .map_err(|e| Interrupted::Failed(crate::install::io_message(&format!("Datei nicht lesbar ({})", path.display()), &e)))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        on_bytes(read as u64);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn resolve(dir: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(dir.to_path_buf(), |path, part| path.join(part))
}

/// Ein relativer Pfad aus der Prüfliste darf den Spielordner nie verlassen.
fn safe_rel(rel: &str) -> bool {
    !rel.is_empty() && rel.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains('\\') && !part.contains(':'))
}

/// Erstellt die Dateiliste einer frischen Installation.
pub fn build_entries(dir: &Path, cancel: &dyn Fn() -> bool) -> Result<Vec<FileEntry>, Interrupted> {
    let files = list_files(dir).map_err(Interrupted::Failed)?;
    let mut entries = Vec::with_capacity(files.len());
    for (path, size) in files {
        let sha256 = hash_file(&resolve(dir, &path), cancel, &mut |_| {})?;
        entries.push(FileEntry { path, size, sha256 });
    }
    Ok(entries)
}

/// Fortschritt der Prüfung.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyProgress {
    pub game_id: String,
    pub checked_files: u64,
    pub total_files: u64,
    pub checked_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VerifyStatus {
    /// Alle Dateien stimmen mit der Prüfliste überein.
    Ok,
    /// Dateien fehlen oder weichen ab.
    Damaged,
    /// Für diese Installation gibt es keine Prüfliste (vor dieser Funktion installiert); die Startdatei ist vorhanden.
    NoBaseline,
}

/// Ergebnis der Prüfung.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub game_id: String,
    pub status: VerifyStatus,
    /// Version, zu der die Prüfliste gehört.
    pub tag: Option<String>,
    pub total_files: u64,
    pub total_bytes: u64,
    pub missing_count: u64,
    pub changed_count: u64,
    /// Fehlende Dateien (höchstens [`MAX_LISTED`]).
    pub missing: Vec<String>,
    /// Abweichende Dateien (höchstens [`MAX_LISTED`]).
    pub changed: Vec<String>,
}

/// Vergleicht den Spielordner mit der Prüfliste. `progress` wird höchstens etwa viermal pro Sekunde gerufen
/// (und einmal am Ende).
pub fn verify(
    game_id: &str,
    dir: &Path,
    manifest: &FileManifest,
    cancel: &dyn Fn() -> bool,
    progress: &dyn Fn(VerifyProgress),
) -> Result<VerifyReport, Interrupted> {
    let total_files = manifest.files.len() as u64;
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size).sum();
    let (mut checked_files, mut checked_bytes) = (0u64, 0u64);
    let (mut missing, mut changed) = (Vec::new(), Vec::new());
    let (mut missing_count, mut changed_count) = (0u64, 0u64);
    let mut last_emit: Option<Instant> = None;
    let mut emit = |files: u64, bytes: u64, force: bool| {
        if !force && last_emit.is_some_and(|at| at.elapsed() < Duration::from_millis(250)) {
            return;
        }
        last_emit = Some(Instant::now());
        progress(VerifyProgress { game_id: game_id.to_string(), checked_files: files, total_files, checked_bytes: bytes.min(total_bytes), total_bytes });
    };
    emit(0, 0, true);
    for entry in &manifest.files {
        if cancel() {
            return Err(Interrupted::Cancelled);
        }
        let note = |list: &mut Vec<String>, count: &mut u64| {
            *count += 1;
            if list.len() < MAX_LISTED {
                list.push(entry.path.clone());
            }
        };
        let path = resolve(dir, &entry.path);
        let meta = if safe_rel(&entry.path) { fs::symlink_metadata(&path).ok().filter(|m| m.is_file()) } else { None };
        match meta {
            None => {
                note(&mut missing, &mut missing_count);
                checked_bytes += entry.size;
            }
            // Andere Größe: sicher verändert, das Lesen kann entfallen.
            Some(meta) if meta.len() != entry.size => {
                note(&mut changed, &mut changed_count);
                checked_bytes += entry.size;
            }
            Some(_) => {
                let before = checked_bytes;
                let hashed = hash_file(&path, cancel, &mut |read| {
                    checked_bytes += read;
                    emit(checked_files, checked_bytes, false);
                });
                match hashed {
                    Ok(hash) if hash.eq_ignore_ascii_case(&entry.sha256) => {}
                    Ok(_) => note(&mut changed, &mut changed_count),
                    Err(Interrupted::Cancelled) => return Err(Interrupted::Cancelled),
                    // Nicht lesbar (gesperrt, defekter Datenträger): zählt als beschädigt, die Prüfung läuft weiter.
                    Err(Interrupted::Failed(message)) => {
                        eprintln!("[verify] {message}");
                        note(&mut changed, &mut changed_count);
                    }
                }
                checked_bytes = before + entry.size;
            }
        }
        checked_files += 1;
        emit(checked_files, checked_bytes, false);
    }
    emit(total_files, total_bytes, true);
    Ok(VerifyReport {
        game_id: game_id.to_string(),
        status: if missing_count + changed_count == 0 { VerifyStatus::Ok } else { VerifyStatus::Damaged },
        tag: Some(manifest.tag.clone()),
        total_files,
        total_bytes,
        missing_count,
        changed_count,
        missing,
        changed,
    })
}

/// Ergebnis für eine Installation ohne Prüfliste: Es lässt sich nur sagen, ob die Startdatei da ist.
pub fn report_without_baseline(game_id: &str, exe_path: &Path) -> VerifyReport {
    let exe_ok = fs::metadata(exe_path).is_ok_and(|m| m.is_file() && m.len() > 0);
    let name = exe_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    VerifyReport {
        game_id: game_id.to_string(),
        status: if exe_ok { VerifyStatus::NoBaseline } else { VerifyStatus::Damaged },
        tag: None,
        total_files: 1,
        total_bytes: 0,
        missing_count: u64::from(!exe_ok),
        changed_count: 0,
        missing: if exe_ok { Vec::new() } else { vec![name] },
        changed: Vec::new(),
    }
}

// ------------------------------------------------------------------ Laufende Prüfung

/// Merkt sich die laufende Prüfung (höchstens eine), damit sie abgebrochen werden kann und damit
/// Installation/Deinstallation nicht gleichzeitig am selben Ordner arbeiten.
#[derive(Default)]
pub struct VerifyManager {
    current: Mutex<Option<(String, Arc<AtomicBool>)>>,
}

/// Von Tauri verwalteter Zustand.
pub struct VerifyState(pub Arc<VerifyManager>);

/// Gibt die Prüfung beim Verlassen wieder frei (auch bei Fehlern).
pub struct VerifyRun {
    manager: Arc<VerifyManager>,
    pub cancel: Arc<AtomicBool>,
}

impl Drop for VerifyRun {
    fn drop(&mut self) {
        *self.manager.lock() = None;
    }
}

impl VerifyManager {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(String, Arc<AtomicBool>)>> {
        self.current.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Beginnt eine Prüfung; scheitert, solange eine andere läuft.
    pub fn begin(self: &Arc<Self>, game_id: &str) -> Result<VerifyRun, String> {
        let mut guard = self.lock();
        if let Some((running, _)) = guard.as_ref() {
            return Err(if running == game_id {
                "Dieses Spiel wird bereits geprüft.".into()
            } else {
                "Es wird bereits ein anderes Spiel geprüft. Warte, bis die Prüfung fertig ist, oder brich sie ab.".into()
            });
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *guard = Some((game_id.to_string(), Arc::clone(&cancel)));
        Ok(VerifyRun { manager: Arc::clone(self), cancel })
    }

    pub fn is_verifying(&self, game_id: &str) -> bool {
        self.lock().as_ref().is_some_and(|(id, _)| id == game_id)
    }

    /// Bittet die laufende Prüfung dieses Spiels aufzuhören. Liefert `false`, wenn keine läuft.
    pub fn cancel(&self, game_id: &str) -> bool {
        match self.lock().as_ref() {
            Some((id, cancel)) if id == game_id => {
                cancel.store(true, Ordering::SeqCst);
                true
            }
            _ => false,
        }
    }

    /// Bricht die Prüfung dieses Spiels ab und wartet (höchstens `timeout`), bis sie die Dateien losgelassen hat.
    /// Liefert `true`, wenn danach keine Prüfung dieses Spiels mehr läuft.
    pub fn cancel_and_wait(&self, game_id: &str, timeout: Duration) -> bool {
        let started = Instant::now();
        while self.cancel(game_id) {
            if started.elapsed() >= timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::AtomicU64;
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "grimoire-integrity-{tag}-{}-{}-{}",
            std::process::id(),
            crate::timeutil::now_ms(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Kleine Installation: Startdatei, Daten in Unterordnern, eine leere Datei.
    fn game(tag: &str) -> (PathBuf, PathBuf) {
        let root = temp_dir(tag);
        let dir = root.join("games").join("g_1");
        fs::create_dir_all(dir.join("data").join("maps")).unwrap();
        fs::write(dir.join("Spiel.exe"), b"programm").unwrap();
        fs::write(dir.join("data").join("level.bin"), vec![7u8; 600_000]).unwrap();
        fs::write(dir.join("data").join("maps").join("welt.map"), b"karte").unwrap();
        fs::write(dir.join("leer.txt"), b"").unwrap();
        (root, dir)
    }

    fn manifest_of(dir: &Path) -> FileManifest {
        FileManifest::new("v1.0.0", "2027-01-02T00:00:00Z", build_entries(dir, &|| false).unwrap())
    }

    fn check(dir: &Path, manifest: &FileManifest) -> VerifyReport {
        verify("g_1", dir, manifest, &|| false, &|_| {}).unwrap()
    }

    #[test]
    fn entries_are_relative_sorted_and_hashed() {
        let (root, dir) = game("build");
        let entries = build_entries(&dir, &|| false).unwrap();
        let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["Spiel.exe", "data/level.bin", "data/maps/welt.map", "leer.txt"]);
        assert_eq!(entries[0].size, 8);
        // SHA-256 von "programm" und der leeren Datei (bekannte Werte).
        assert_eq!(entries[3].sha256, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(entries[0].sha256.len(), 64);
        assert_eq!(dir_size(&dir), Some(8 + 600_000 + 5));
        assert_eq!(dir_size(&root.join("fehlt")), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn untouched_installation_is_ok_and_reports_full_progress() {
        let (root, dir) = game("ok");
        let manifest = manifest_of(&dir);
        let seen = RefCell::new(Vec::new());
        let report = verify("g_1", &dir, &manifest, &|| false, &|p| seen.borrow_mut().push(p)).unwrap();
        assert_eq!(report.status, VerifyStatus::Ok);
        assert_eq!((report.total_files, report.missing_count, report.changed_count), (4, 0, 0));
        assert_eq!(report.tag.as_deref(), Some("v1.0.0"));
        let seen = seen.into_inner();
        let (first, last) = (seen.first().unwrap(), seen.last().unwrap());
        assert_eq!((first.checked_files, first.checked_bytes), (0, 0));
        assert_eq!((last.checked_files, last.total_files), (4, 4));
        assert_eq!(last.checked_bytes, last.total_bytes);
        assert!(seen.windows(2).all(|w| w[0].checked_bytes <= w[1].checked_bytes), "Fortschritt läuft nie rückwärts");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_and_changed_files_are_found_and_extra_files_are_ignored() {
        let (root, dir) = game("damaged");
        let manifest = manifest_of(&dir);
        // Fehlt, gleiche Größe mit anderem Inhalt, andere Größe; dazu ein Spielstand, den das Paket nicht kennt.
        fs::remove_file(dir.join("data").join("maps").join("welt.map")).unwrap();
        let mut level = vec![7u8; 600_000];
        level[599_999] = 8;
        fs::write(dir.join("data").join("level.bin"), level).unwrap();
        fs::write(dir.join("leer.txt"), b"nicht mehr leer").unwrap();
        fs::write(dir.join("spielstand.sav"), b"meins").unwrap();

        let report = check(&dir, &manifest);
        assert_eq!(report.status, VerifyStatus::Damaged);
        assert_eq!(report.missing, ["data/maps/welt.map"]);
        assert_eq!(report.changed, ["data/level.bin", "leer.txt"]);
        assert_eq!((report.missing_count, report.changed_count), (1, 2));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_in_place_of_a_file_and_a_missing_game_folder_count_as_missing() {
        let (root, dir) = game("folder");
        let manifest = manifest_of(&dir);
        fs::remove_file(dir.join("Spiel.exe")).unwrap();
        fs::create_dir(dir.join("Spiel.exe")).unwrap();
        assert_eq!(check(&dir, &manifest).missing, ["Spiel.exe"]);
        fs::remove_dir_all(&dir).unwrap();
        let report = check(&dir, &manifest);
        assert_eq!((report.status, report.missing_count), (VerifyStatus::Damaged, 4));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn long_lists_are_capped_but_counted() {
        let root = temp_dir("cap");
        let files = (0..MAX_LISTED + 25).map(|i| FileEntry { path: format!("f{i:03}.bin"), size: 1, sha256: "00".into() }).collect();
        let report = check(&root, &FileManifest::new("v1", "x", files));
        assert_eq!(report.missing.len(), MAX_LISTED);
        assert_eq!(report.missing_count, (MAX_LISTED + 25) as u64);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_paths_never_leave_the_game_folder() {
        let (root, dir) = game("escape");
        fs::write(root.join("geheim.txt"), b"x").unwrap();
        for evil in ["../geheim.txt", "../../geheim.txt", "data/../../geheim.txt", "/etc/passwd", "C:\\Windows\\win.ini", "a\\..\\b", ""] {
            assert!(!safe_rel(evil), "{evil:?}");
        }
        let files = vec![FileEntry { path: "../../geheim.txt".into(), size: 1, sha256: "00".into() }];
        let report = check(&dir, &FileManifest::new("v1", "x", files));
        assert_eq!(report.missing_count, 1, "ein Pfad nach außen wird nie gelesen, er gilt als fehlend");
        assert!(safe_rel("data/maps/welt.map"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_stops_verification_and_building() {
        let (root, dir) = game("cancel");
        let manifest = manifest_of(&dir);
        assert_eq!(verify("g_1", &dir, &manifest, &|| true, &|_| {}), Err(Interrupted::Cancelled));
        assert_eq!(build_entries(&dir, &|| true), Err(Interrupted::Cancelled));
        // Abbruch mitten in einer großen Datei (nach dem ersten Block).
        let calls = std::cell::Cell::new(0);
        let late = || {
            calls.set(calls.get() + 1);
            calls.get() > 4
        };
        assert_eq!(verify("g_1", &dir, &manifest, &late, &|_| {}), Err(Interrupted::Cancelled));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_round_trips_and_rejects_unsafe_ids() {
        let (root, dir) = game("store");
        let manifest = manifest_of(&dir);
        assert!(load_manifest(&root, "g_1").is_none());
        save_manifest(&root, "g_1", &manifest).unwrap();
        assert_eq!(load_manifest(&root, "g_1"), Some(manifest.clone()));
        assert!(root.join("manifests").join("g_1.json").is_file());
        delete_manifest(&root, "g_1");
        assert!(load_manifest(&root, "g_1").is_none());
        for bad in ["", "../x", "a/b", "a\\b", "a.b", "x y"] {
            assert!(manifest_path(&root, bad).is_none(), "{bad:?}");
            assert!(save_manifest(&root, bad, &manifest).is_err());
        }
        // Unlesbare oder fremde Fassung: wie „keine Prüfliste“.
        fs::write(root.join("manifests").join("g_1.json"), b"{kaputt").unwrap();
        assert!(load_manifest(&root, "g_1").is_none());
        fs::write(root.join("manifests").join("g_1.json"), br#"{"version":99,"tag":"v1","createdAt":"x","files":[]}"#).unwrap();
        assert!(load_manifest(&root, "g_1").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn without_a_baseline_only_the_start_file_is_checked() {
        let (root, dir) = game("legacy");
        let exe = dir.join("Spiel.exe");
        assert_eq!(report_without_baseline("g_1", &exe).status, VerifyStatus::NoBaseline);
        fs::remove_file(&exe).unwrap();
        let report = report_without_baseline("g_1", &exe);
        assert_eq!((report.status, report.missing.as_slice()), (VerifyStatus::Damaged, ["Spiel.exe".to_string()].as_slice()));
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let (root, dir) = game("symlink");
        fs::write(root.join("aussen.txt"), b"fremd").unwrap();
        std::os::unix::fs::symlink(root.join("aussen.txt"), dir.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(&root, dir.join("schleife")).unwrap();
        let entries = build_entries(&dir, &|| false).unwrap();
        assert_eq!(entries.len(), 4, "Verknüpfungen gehören nicht zur Prüfliste");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn only_one_verification_runs_and_it_can_be_cancelled_from_outside() {
        let manager = Arc::new(VerifyManager::default());
        assert!(!manager.cancel("a"));
        let run = manager.begin("a").unwrap();
        assert!(manager.is_verifying("a") && !manager.is_verifying("b"));
        assert!(manager.begin("a").err().unwrap().contains("bereits geprüft"));
        assert!(manager.begin("b").err().unwrap().contains("anderes Spiel"));
        assert!(!manager.cancel("b"));
        // Von außen abbrechen und warten: Die Prüfung sieht das Signal und gibt frei.
        let worker = {
            let cancel = Arc::clone(&run.cancel);
            std::thread::spawn(move || {
                while !cancel.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                drop(run);
            })
        };
        assert!(manager.cancel_and_wait("a", Duration::from_secs(5)));
        worker.join().unwrap();
        assert!(!manager.is_verifying("a"));
        assert!(manager.cancel_and_wait("a", Duration::from_millis(1)), "ohne laufende Prüfung sofort fertig");
        let _run = manager.begin("b").unwrap();
    }
}
