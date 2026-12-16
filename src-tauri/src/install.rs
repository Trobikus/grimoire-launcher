//! Download und Installation von GitHub-Release-Assets in die Bibliothek.
//!
//! Ablauf (in einem eigenen Thread, damit die UI weiter reagiert):
//! Release abrufen → Asset streamen (`install:progress`-Events) → Archiv
//! entpacken (ZIP / TAR.GZ) bzw. Einzeldatei ablegen → ausführbare Datei
//! finden → Spiel in der Bibliothek registrieren (`install` + `exe_path`).

use std::{
    fs::{self, File},
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{github, model::RepoLink};

/// Ereignisnamen für die Installation.
pub const EVENT_INSTALL_PROGRESS: &str = "install:progress";
pub const EVENT_INSTALL_FINISHED: &str = "install:finished";

/// Fortschritt eines laufenden Downloads.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallProgress {
    pub game_id: String,
    pub downloaded: u64,
    /// Gesamtgröße laut GitHub-API; `null`, wenn unbekannt.
    pub total: Option<u64>,
}

/// Ergebnis einer Installation (Erfolg oder Fehler mit Meldung).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallFinished {
    pub game_id: String,
    pub error: Option<String>,
    pub tag: Option<String>,
}

/// Wie oft der Fortschritt an das Frontend gemeldet wird.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// Führt die Installation im Hintergrund aus. Kehrt sofort zurück; das Ergebnis
/// kommt als `install:finished`-Event. Der Aufrufer sperrt vorher kurz den State,
/// um Doppelinstallationen und Starts während der Installation auszuschließen.
pub fn start_install(app: AppHandle, state: crate::commands::SharedState, game_id: String) {
    std::thread::Builder::new()
        .name(format!("install-{game_id}"))
        .spawn(move || {
            let result = run_install(&app, &state, &game_id);
            // Der installierende-Schutz wird immer aufgehoben – auch bei Fehlern.
            {
                let mut st = crate::commands::lock(&state);
                st.installing.remove(&game_id);
            }
            let (error, tag) = match result {
                Ok(tag) => (None, Some(tag)),
                Err(err) => {
                    eprintln!("[install] {game_id}: {err}");
                    (Some(err), None)
                }
            };
            let _ = app.emit(
                EVENT_INSTALL_FINISHED,
                InstallFinished { game_id: game_id.clone(), error, tag },
            );
        })
        .expect("install thread starts");
}

fn run_install(app: &AppHandle, state: &crate::commands::SharedState, game_id: &str) -> Result<String, String> {
    // Spiel + Repo-Verknüpfung aus der Bibliothek lesen.
    let repo: RepoLink = {
        let st = crate::commands::lock(state);
        let game = st.store.game(game_id).ok_or_else(|| format!("Unbekanntes Spiel: {game_id}"))?;
        let repo = game.repo.clone().ok_or("Dieses Spiel ist mit keinem GitHub-Repo verknüpft.")?;
        repo.trimmed()
    };

    // Neueste Version frisch holen (kein Cache – kurz vor dem Download zählt Aktualität).
    // Die Asset-Auswahl passiert in github.rs; schlägt sie fehl, kommt eine klare Fehlermeldung zurück.
    let (release, asset) = github::latest_with_asset(&repo.owner, &repo.name, repo.asset_pattern.as_deref())?;

    // Erst vollständig herunterladen und prüfen – die alte Installation bleibt dabei
    // unangetastet, damit ein abgebrochenes oder beschädigtes Update nichts kaputt macht.
    let custom_root = app
        .state::<crate::settings::SettingsState>()
        .get()
        .install_dir
        .map(PathBuf::from);
    let (download_dir, install_dir) = {
        let st = crate::commands::lock(state);
        (
            download_dir(&st.store.games_dir, game_id),
            st.store.install_dir_for(game_id, custom_root.as_deref()),
        )
    };
    let downloaded = download(app, game_id, &asset, &download_dir)?;

    // Installationsverzeichnis vorbereiten (alte Installation wird ersetzt).
    if install_dir.exists()
        && let Err(err) = fs::remove_dir_all(&install_dir)
    {
        eprintln!("[install] Alter Installationsordner konnte nicht gelöscht werden: {err}");
    }
    fs::create_dir_all(&install_dir).map_err(|e| format!("Installationsordner konnte nicht angelegt werden: {e}"))?;
    let archive_path = install_dir.join(&asset.name);
    move_file(&downloaded, &archive_path)?;
    let _ = fs::remove_dir_all(&download_dir);

    // Entpacken bzw. ableiten und ausführbare Datei finden.
    let exe_path = extract_and_locate(&archive_path, &install_dir)?;

    // Spiel registrieren.
    {
        let mut st = crate::commands::lock(state);
        let game = st
            .store
            .game_mut(game_id)
            .ok_or_else(|| format!("Unbekanntes Spiel: {game_id}"))?;
        game.exe_path = exe_path.to_string_lossy().to_string();
        game.working_dir = exe_path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        game.install = Some(crate::model::InstallInfo {
            tag: release.tag.clone(),
            asset_name: asset.name.clone(),
            installed_at: crate::timeutil::format_iso(crate::timeutil::now_ms()),
            dir: Some(install_dir.to_string_lossy().to_string()),
        });
        st.store.save().map_err(|e| format!("Bibliothek konnte nicht gespeichert werden: {e}"))?;
    }
    let _ = app.emit(crate::commands::EVENT_LIBRARY_CHANGED, ());
    Ok(release.tag)
}

/// Zwischenablage für Downloads: `<daten>/downloads/<spiel-id>/` neben `games/`.
fn download_dir(games_dir: &Path, game_id: &str) -> PathBuf {
    games_dir.parent().unwrap_or(games_dir).join("downloads").join(game_id)
}

/// Welche Datei ein angefangener Download (`.part`) enthält – nur dann wird fortgesetzt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
struct PartialMeta {
    url: String,
    size: u64,
    sha256: Option<String>,
}

impl PartialMeta {
    fn of(asset: &github::AssetInfo) -> Self {
        Self { url: asset.url.clone(), size: asset.size, sha256: asset.sha256.clone() }
    }
}

/// Lädt das Asset nach `dir` (mit Fortsetzen eines abgebrochenen Downloads per HTTP-Range),
/// prüft Größe und SHA-256 und liefert den Pfad der fertigen Datei.
fn download(app: &AppHandle, game_id: &str, asset: &github::AssetInfo, dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Download-Ordner konnte nicht angelegt werden: {e}"))?;
    let target = dir.join(&asset.name);
    let part = dir.join(format!("{}.part", asset.name));
    let meta_path = dir.join(format!("{}.part.json", asset.name));
    let meta = PartialMeta::of(asset);

    // Nur denselben Download fortsetzen; alles andere im Ordner ist veraltet.
    let same_download = fs::read(&meta_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<PartialMeta>(&bytes).ok())
        .is_some_and(|old| old == meta);
    if !same_download {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir).map_err(|e| format!("Download-Ordner konnte nicht angelegt werden: {e}"))?;
        let json = serde_json::to_vec(&meta).map_err(|e| e.to_string())?;
        fs::write(&meta_path, json).map_err(|e| format!("Download-Info konnte nicht gespeichert werden: {e}"))?;
    }
    let mut offset = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if asset.size > 0 && offset > asset.size {
        offset = 0;
    }

    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("Grimoire-Launcher/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(6 * 60 * 60))
        .build()
        .map_err(|e| format!("HTTP-Client konnte nicht gestartet werden: {e}"))?;
    let total = (asset.size > 0).then_some(asset.size);

    if offset == 0 || total != Some(offset) {
        let mut request = client.get(&asset.url).header("Accept", "application/octet-stream");
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let mut response = request.send().map_err(|e| format!("Download nicht möglich: {e}"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("Download fehlgeschlagen: Server antwortete mit {status}"));
        }
        // 206 = Server setzt fort; 200 = Server schickt alles neu.
        let resumed = offset > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT;
        if !resumed {
            offset = 0;
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&part)
            .map_err(|e| format!("Datei konnte nicht angelegt werden: {e}"))?;
        let total = total.or_else(|| response.content_length().map(|len| len + offset));

        let mut downloaded = offset;
        let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
        let mut buffer = vec![0u8; 256 * 1024];
        loop {
            let read = response.read(&mut buffer).map_err(|e| {
                format!("Download brach ab: {e}. Ein erneuter Klick auf Installieren setzt ihn fort.")
            })?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read]).map_err(|e| format!("Schreiben fehlgeschlagen: {e}"))?;
            downloaded += read as u64;
            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                last_emit = Instant::now();
                let _ = app.emit(EVENT_INSTALL_PROGRESS, InstallProgress { game_id: game_id.to_string(), downloaded, total });
            }
        }
        file.flush().map_err(|e| format!("Schreiben fehlgeschlagen: {e}"))?;
        let _ = app.emit(EVENT_INSTALL_PROGRESS, InstallProgress { game_id: game_id.to_string(), downloaded, total });
    }

    if let Err(err) = verify_file(&part, asset.size, asset.sha256.as_deref()) {
        // Beschädigte Datei verwerfen, damit der nächste Versuch sauber neu beginnt.
        let _ = fs::remove_dir_all(dir);
        return Err(err);
    }
    if asset.sha256.is_none() {
        eprintln!("[install] {}: GitHub liefert keine Prüfsumme, nur die Größe wurde geprüft.", asset.name);
    }
    fs::rename(&part, &target).map_err(|e| format!("Datei konnte nicht fertiggestellt werden: {e}"))?;
    let _ = fs::remove_file(&meta_path);
    Ok(target)
}

/// Prüft Größe (falls bekannt) und SHA-256 (falls bekannt) einer heruntergeladenen Datei.
fn verify_file(path: &Path, expected_size: u64, expected_sha256: Option<&str>) -> Result<(), String> {
    let actual_size = fs::metadata(path).map_err(|e| format!("Download nicht lesbar: {e}"))?.len();
    if expected_size > 0 && actual_size != expected_size {
        return Err(format!(
            "Download unvollständig ({actual_size} von {expected_size} Bytes). Bitte erneut installieren."
        ));
    }
    if let Some(expected) = expected_sha256 {
        let actual = sha256_file(path)?;
        if !actual.eq_ignore_ascii_case(expected) {
            return Err("Download beschädigt: Die SHA-256-Prüfsumme stimmt nicht mit dem Release überein. Bitte erneut installieren.".into());
        }
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest as _, Sha256};
    let mut file = File::open(path).map_err(|e| format!("Download nicht lesbar: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|e| format!("Download nicht lesbar: {e}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Verschiebt eine Datei; fällt auf Kopieren zurück, falls Quelle und Ziel auf verschiedenen Laufwerken liegen.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::copy(from, to).map_err(|e| format!("Download konnte nicht in den Spielordner kopiert werden: {e}"))?;
    let _ = fs::remove_file(from);
    Ok(())
}

/// Prüft, ob ein Dateiname einem NSIS-Installer entspricht (*-setup.exe oder *_setup.exe).
pub fn is_nsis_installer(path: &Path) -> bool {
    let name_lower = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
    name_lower.ends_with("-setup.exe") || name_lower.ends_with("_setup.exe")
}

#[cfg(windows)]
fn run_nsis_installer(archive: &Path, install_dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let target = install_dir.to_string_lossy().replace('/', "\\");
    let status = std::process::Command::new(archive)
        .arg("/S")
        .raw_arg(format!("/D={target}"))
        .status()
        .map_err(|e| format!("NSIS-Installer konnte nicht ausgeführt werden: {e}"))?;
    if !status.success() {
        return Err(format!("NSIS-Installer wurde mit Fehlercode beendet: {:?}", status.code()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn run_nsis_installer(_archive: &Path, _install_dir: &Path) -> Result<(), String> {
    Err("NSIS-Installer (.exe) können nur unter Windows ausgeführt werden.".into())
}

/// Entpackt ZIP/TAR.GZ nach `install_dir` bzw. führt NSIS-Installer stumm aus (oder belässt Einzeldateien)
/// und liefert die ausführbare Datei. Das Archiv bzw. die Setup-Datei selbst wird danach entfernt.
fn extract_and_locate(archive: &Path, install_dir: &Path) -> Result<PathBuf, String> {
    let name_lower = archive.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
    let is_zip = name_lower.ends_with(".zip");
    let is_tarball = name_lower.ends_with(".tar.gz") || name_lower.ends_with(".tgz") || name_lower.ends_with(".tar");
    let is_nsis = is_nsis_installer(archive);

    if is_zip {
        extract_zip(archive, install_dir)?;
    } else if is_tarball {
        extract_tarball(archive, install_dir)?;
    } else if is_nsis {
        run_nsis_installer(archive, install_dir)?;
    } else if archive.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("dmg")).unwrap_or(false) {
        return Err("DMG-Dateien (macOS) können vom Launcher nicht automatisch installiert werden.".into());
    } else if name_lower.ends_with(".msi") {
        return Err("MSI-Installationspakete werden noch nicht unterstützt – bitte ein ZIP-Asset bereitstellen.".into());
    }

    // Archiv bzw. Setup-Datei aufräumen, wenn es nicht selbst die ausführbare Spieldatei ist.
    if is_zip || is_tarball || is_nsis {
        let _ = fs::remove_file(archive);
    }

    let exe = find_executable(install_dir).ok_or_else(|| {
        "Installation abgeschlossen, aber keine ausführbare Datei gefunden. Benenne die Hauptdatei eindeutig (z. B. Spielname.exe).".to_string()
    })?;
    Ok(exe)
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(|e| format!("ZIP konnte nicht geöffnet werden: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("ZIP konnte nicht gelesen werden: {e}"))?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|e| format!("ZIP-Eintrag konnte nicht gelesen werden: {e}"))?;
        let Some(path) = safe_entry_path(entry.name(), dest) else {
            continue; // Path-Traversal-Einträge werden übersprungen
        };
        if entry.is_dir() {
            fs::create_dir_all(&path).map_err(|e| format!("Ordner konnte nicht angelegt werden: {e}"))?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Ordner konnte nicht angelegt werden: {e}"))?;
        }
        let mut out = File::create(&path).map_err(|e| format!("Datei konnte nicht angelegt werden: {e}"))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("ZIP-Eintrag konnte nicht entpackt werden: {e}"))?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(mode));
        }
    }
    Ok(())
}

fn extract_tarball(archive: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(|e| format!("Archiv konnte nicht geöffnet werden: {e}"))?;
    let reader: Box<dyn std::io::Read> = if name_ends_with(archive, ".tar") {
        Box::new(file)
    } else {
        Box::new(flate2::read::GzDecoder::new(file))
    };
    let mut archive = tar::Archive::new(reader);
    for entry in archive.entries().map_err(|e| format!("Archiv konnte nicht gelesen werden: {e}"))? {
        let mut entry = entry.map_err(|e| format!("Archiv-Eintrag konnte nicht gelesen werden: {e}"))?;
        let name = entry.path().map_err(|e| format!("Archiv-Eintrag hat keinen Pfad: {e}"))?.to_string_lossy().to_string();
        let Some(path) = safe_entry_path(&name, dest) else {
            continue;
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Ordner konnte nicht angelegt werden: {e}"))?;
        }
        entry.unpack(&path).map_err(|e| format!("Archiv-Eintrag konnte nicht entpackt werden: {e}"))?;
    }
    Ok(())
}

fn name_ends_with(path: &Path, suffix: &str) -> bool {
    path.file_name().and_then(|n| n.to_str()).map(|n| n.to_lowercase().ends_with(suffix)).unwrap_or(false)
}

/// Verhindert Path-Traversal (`../`, absolute Pfade) beim Entpacken.
fn safe_entry_path(entry_name: &str, dest: &Path) -> Option<PathBuf> {
    let cleaned = entry_name.replace('\\', "/");
    let mut parts: PathBuf = PathBuf::new();
    for part in cleaned.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None;
        }
        parts.push(part);
    }
    if parts.as_os_str().is_empty() {
        return None;
    }
    Some(dest.join(parts))
}

/// Findet die ausführbare Datei: auf flachster Ebene, Windows bevorzugt .exe.
fn find_executable(dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<(usize, PathBuf)> = Vec::new();
    collect_executables(dir, 0, &mut candidates);
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.file_name().cmp(&b.1.file_name())));
    candidates.into_iter().map(|(_, p)| p).next()
}

fn collect_executables(dir: &Path, depth: usize, out: &mut Vec<(usize, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_executables(&path, depth + 1, out);
        } else if is_executable_file(&path) {
            out.push((depth, path));
        }
    }
}

fn is_executable_file(path: &Path) -> bool {
    let file_lower = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();
    // Deinstaller und Setup-Programme nicht als Spieldatei auswählen
    if file_lower.contains("unins") || is_nsis_installer(path) {
        return false;
    }
    let Some(ext) = path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()) else {
        return cfg!(unix) && is_unix_executable(path);
    };
    match ext.as_str() {
        "exe" | "appimage" => true,
        _ => cfg!(unix) && is_unix_executable(path),
    }
}

#[cfg(unix)]
fn is_unix_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

#[cfg(not(unix))]
fn is_unix_executable(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "grimoire-install-{tag}-{}-{}",
            std::process::id(),
            crate::timeutil::now_ms()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn zip_is_extracted_and_exe_found() {
        let dir = temp_dir("zip");
        let zip_path = dir.join("game-1.0.0-windows-x64.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            writer.start_file("Nebelburg/Nebelburg.exe", options).unwrap();
            writer.write_all(b"fake-exe").unwrap();
            writer.start_file("Nebelburg/data/readme.txt", options).unwrap();
            writer.write_all(b"hi").unwrap();
            writer.finish().unwrap();
        }
        let dest = temp_dir("zip-dest");
        let exe = extract_and_locate(&zip_path, &dest).unwrap();
        assert_eq!(exe.file_name().and_then(|n| n.to_str()), Some("Nebelburg.exe"));
        assert_eq!(fs::read_to_string(&exe).unwrap(), "fake-exe");
        assert!(dest.join("Nebelburg/data/readme.txt").is_file());
        assert!(!zip_path.exists(), "Archiv wird nach dem Entpacken aufgeräumt");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn tarball_is_extracted() {
        let dir = temp_dir("tar");
        let tar_path = dir.join("game-1.0.0-linux-x64.tar.gz");
        {
            let file = File::create(&tar_path).unwrap();
            let enc = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut builder = tar::Builder::new(enc);
            let mut header = tar::Header::new_gnu();
            header.set_size(8);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, "Nebelburg/nebelburg.AppImage", b"fake-bin".as_slice()).unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let dest = temp_dir("tar-dest");
        let exe = extract_and_locate(&tar_path, &dest).unwrap();
        assert!(fs::read_to_string(&exe).unwrap() == "fake-bin");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn single_exe_asset_is_used_directly() {
        let dir = temp_dir("single");
        let exe_path = dir.join("MeinSpiel.exe");
        fs::write(&exe_path, b"standalone").unwrap();
        let exe = extract_and_locate(&exe_path, &dir).unwrap();
        assert_eq!(exe, exe_path);
        assert!(exe_path.exists(), "Einzeldatei bleibt liegen");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_traversal_entries_are_skipped() {
        assert!(safe_entry_path("../evil.exe", Path::new("/tmp/x")).is_none());
        assert!(safe_entry_path("a/../../evil.exe", Path::new("/tmp/x")).is_none());
        assert!(safe_entry_path("", Path::new("/tmp/x")).is_none());
        let ok = safe_entry_path("Nebelburg/data/./readme.txt", Path::new("/tmp/x")).unwrap();
        assert_eq!(ok, PathBuf::from("/tmp/x/Nebelburg/data/readme.txt"));
    }

    #[test]
    fn missing_executable_is_reported() {
        let dir = temp_dir("noexe");
        let zip_path = dir.join("empty.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default();
            writer.start_file("nur/daten.txt", options).unwrap();
            writer.write_all(b"kein exe").unwrap();
            writer.finish().unwrap();
        }
        let dest = temp_dir("noexe-dest");
        let err = extract_and_locate(&zip_path, &dest).unwrap_err();
        assert!(err.contains("ausführbare"), "{err}");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn verify_file_checks_size_and_sha256() {
        let dir = temp_dir("verify");
        let file = dir.join("game.zip");
        fs::write(&file, b"abc").unwrap();
        // SHA-256("abc")
        let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_file(&file, 3, Some(sha)).is_ok());
        assert!(verify_file(&file, 0, None).is_ok(), "ohne Angaben keine Prüfung");
        assert!(verify_file(&file, 4, Some(sha)).unwrap_err().contains("unvollständig"));
        let wrong = "0".repeat(64);
        assert!(verify_file(&file, 3, Some(&wrong)).unwrap_err().contains("Prüfsumme"));
        assert!(verify_file(&file, 3, Some(&sha.to_uppercase())).is_ok(), "Groß-/Kleinschreibung egal");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_dir_sits_next_to_games() {
        let games = Path::new("/data/app/games");
        assert_eq!(download_dir(games, "nebelburg"), Path::new("/data/app/downloads/nebelburg"));
    }

    #[test]
    fn test_is_nsis_installer() {
        assert!(is_nsis_installer(Path::new("Ashen.Crown_0.22.2_x64-setup.exe")));
        assert!(is_nsis_installer(Path::new("game-setup.exe")));
        assert!(is_nsis_installer(Path::new("game_setup.exe")));
        assert!(!is_nsis_installer(Path::new("game.exe")));
        assert!(!is_nsis_installer(Path::new("ArchivDesVergessens-Launcher.exe")));
        assert!(!is_nsis_installer(Path::new("setup.zip")));
    }
}
