//! Download und Installation von GitHub-Release-Assets in die Bibliothek.
//!
//! Ablauf (im Arbeits-Thread der Download-Verwaltung, damit die UI weiter reagiert):
//! Release abrufen → Asset streamen (Fortschritt über `downloads.rs`) → Archiv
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

use crate::{
    archive::{self, ArchiveLimits},
    diskspace,
    downloads::{Hooks, Phase, RateLimiter, Signal, Stop, checkpoint},
    github,
    model::RepoLink,
};

/// Ereignisname für das Ergebnis einer Installation (Fortschritt: `downloads:changed`, siehe `downloads.rs`).
pub const EVENT_INSTALL_FINISHED: &str = "install:finished";

/// Lädt und installiert das neueste Release eines Spiels. Läuft im Arbeits-Thread der Download-Verwaltung
/// (`downloads.rs`), die über `hooks` Fortschritt erfährt und Pause/Abbruch mitteilt.
pub fn run_install(
    app: &AppHandle,
    state: &crate::commands::SharedState,
    game_id: &str,
    hooks: &dyn Hooks,
) -> Result<String, Stop> {
    hooks.phase(Phase::Preparing);
    // Spiel + Repo-Verknüpfung aus der Bibliothek lesen.
    let (repo, installed_tag): (RepoLink, Option<String>) = {
        let st = crate::commands::lock(state);
        let game = st
            .store
            .game(game_id)
            .ok_or_else(|| format!("Unbekanntes Spiel: {game_id}"))?;
        let repo = game
            .repo
            .clone()
            .ok_or("Dieses Spiel ist mit keinem GitHub-Repo verknüpft.")?;
        (
            repo.trimmed(),
            game.install.as_ref().map(|i| i.tag.clone()),
        )
    };

    // Paketquelle wählen: Spiele des Kontosystems kommen von der Website (über das Konto), alles andere aus dem
    // GitHub-Release. Immer frisch holen (kein Cache – kurz vor dem Download zählt Aktualität). Das gilt auch beim
    // Fortsetzen: Der Link der Website ist nur kurz gültig, die Datei wird an ihrer Kennung wiedererkannt.
    let package = select_package(app, &repo)?;
    let (release_tag, asset) = (package.tag.clone(), package.asset.clone());
    hooks.package(&release_tag, (asset.size > 0).then_some(asset.size));
    checkpoint(hooks)?;

    // Nie auf eine ältere Version zurückfallen: Ein manipuliertes oder zurückgesetztes Release darf
    // keine alte (womöglich verwundbare) Fassung über die installierte neuere legen.
    refuse_downgrade(&release_tag, installed_tag.as_deref())?;

    // Erst vollständig herunterladen und prüfen – die alte Installation bleibt dabei
    // unangetastet, damit ein abgebrochenes oder beschädigtes Update nichts kaputt macht.
    let custom_root = app
        .state::<crate::settings::SettingsState>()
        .get()
        .install_dir
        .map(PathBuf::from);
    let (download_dir, install_dir, data_dir) = {
        let st = crate::commands::lock(state);
        (
            download_dir(&st.store.games_dir, game_id),
            st.store.install_dir_for(game_id, custom_root.as_deref()),
            st.store.data_dir(),
        )
    };

    // Speicherplatz vor dem ersten Byte prüfen: der noch fehlende Teil des Downloads plus die Installation
    // (mindestens so groß wie das Paket; die genaue Größe steht erst nach dem Download fest, siehe unten).
    let already = existing_bytes(&download_dir, &asset, &package.identity);
    hooks.progress(already, (asset.size > 0).then_some(asset.size));
    diskspace::ensure_space(
        diskspace::volume_of(&download_dir).as_ref(),
        asset.size.saturating_sub(already),
        diskspace::volume_of(&install_dir).as_ref(),
        asset.size,
    )?;

    let downloaded = download(hooks, &asset, &package.identity, package.from_server, &download_dir)?;

    // Vertrauensprüfung (Signatur + Hash) – vor jedem Entpacken oder Ausführen. Bei Ablehnung wird
    // der Download verworfen und nichts an der bestehenden Installation geändert.
    hooks.phase(Phase::Verifying);
    if let Err(err) = verify_trust(
        &repo,
        &release_tag,
        &asset,
        &package.manifest,
        &downloaded,
    ) {
        let _ = fs::remove_dir_all(&download_dir);
        return Err(err.into());
    }
    checkpoint(hooks)?;

    // Ein laufendes Spiel hält seine Dateien offen: nicht erst beim Austausch scheitern, sondern verständlich
    // melden. Der fertige Download bleibt liegen, „Erneut versuchen“ installiert ihn ohne neues Laden.
    let running = {
        let st = crate::commands::lock(state);
        st.tracker.active().is_some_and(|a| a.game_id == game_id)
    };
    if running {
        // Ein automatisches Update wartet an dieser Stelle still, bis das Spiel beendet ist (siehe downloads.rs).
        return Err(Stop::GameRunning("Das Spiel läuft gerade und kann deshalb nicht aktualisiert werden. Beende es und klicke dann auf „Erneut versuchen“ – der Download ist bereits fertig.".into()));
    }

    // Jetzt ist die entpackte Größe bekannt (bei ZIP genau): Passt die Installation auf das Ziellaufwerk?
    // Die bisherige Installation bleibt bis zum Abschluss als Sicherung liegen und gibt vorher keinen Platz frei.
    let unpacked = archive::unpacked_size(&downloaded, &asset.name).unwrap_or(asset.size);
    if let Err(err) = diskspace::ensure_space(None, 0, diskspace::volume_of(&install_dir).as_ref(), unpacked) {
        return Err(format!("{err} Der Download ist bereits fertig; „Erneut versuchen“ installiert ihn ohne neues Laden.").into());
    }

    // Transaktionale Installation: Staging → Validierung → Austausch → Library speichern.
    // Bei jedem Fehler bleibt die vorherige Installation (und der Library-Eintrag) unverändert.
    hooks.phase(Phase::Installing);
    // Eine laufende „Dateien prüfen“-Prüfung hält Dateien des Spielordners offen: abbrechen, bevor er ersetzt wird.
    if !app
        .state::<crate::integrity::VerifyState>()
        .0
        .cancel_and_wait(game_id, Duration::from_secs(10))
    {
        return Err("Die laufende Dateiprüfung ließ sich nicht beenden. Bitte versuche es gleich noch einmal – der Download ist bereits fertig.".into());
    }
    let limits = ArchiveLimits::default();
    let installed_at = crate::timeutil::format_iso(crate::timeutil::now_ms());
    let dir_string = install_dir.to_string_lossy().to_string();
    let tag = release_tag.clone();
    let asset_name = asset.name.clone();
    // Prüfliste für „Dateien prüfen“: Größe und SHA-256 jeder Datei der frischen Installation.
    let mut file_entries: Option<Vec<crate::integrity::FileEntry>> = None;
    let result = install_transaction(
        &downloaded,
        &asset.name,
        &install_dir,
        &limits,
        &|| hooks.signal() == Signal::Cancel,
        |exe_path| {
            // Vor dem Eintrag in die Bibliothek und ohne deren Sperre (das Lesen großer Spiele dauert): Noch kann
            // niemand das Spiel starten und Dateien verändern.
            match crate::integrity::build_entries(&install_dir, &|| hooks.signal() == Signal::Cancel) {
                Ok(entries) => file_entries = Some(entries),
                Err(crate::integrity::Interrupted::Cancelled) => return Err("Installation abgebrochen.".into()),
                Err(crate::integrity::Interrupted::Failed(message)) => {
                    eprintln!("[install] {game_id}: Prüfliste konnte nicht erstellt werden: {message}");
                }
            }
            let mut st = crate::commands::lock(state);
            let game = st
                .store
                .game_mut(game_id)
                .ok_or_else(|| format!("Unbekanntes Spiel: {game_id}"))?;
            let previous = game.clone();
            game.exe_path = exe_path.to_string_lossy().to_string();
            game.working_dir = exe_path
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            game.install = Some(crate::model::InstallInfo {
                tag: tag.clone(),
                asset_name: asset_name.clone(),
                installed_at: installed_at.clone(),
                dir: Some(dir_string.clone()),
            });
            if let Err(err) = st.store.save() {
                // Speichern fehlgeschlagen: auch den Arbeitsspeicher zurücksetzen, sonst zeigt die UI einen Erfolg an.
                if let Some(game) = st.store.game_mut(game_id) {
                    *game = previous;
                }
                return Err(io_message(
                    "Bibliothek konnte nicht gespeichert werden",
                    &err,
                ));
            }
            Ok(())
        },
    );
    match result {
        Ok(_) => {
            let _ = fs::remove_dir_all(&download_dir);
            // Die Prüfliste gehört zu genau dieser Installation; eine ältere darf nie liegen bleiben.
            let saved = file_entries.ok_or_else(|| "keine Dateiliste".to_string()).and_then(|entries| {
                let manifest = crate::integrity::FileManifest::new(&release_tag, &installed_at, entries);
                crate::integrity::save_manifest(&data_dir, game_id, &manifest)
            });
            if let Err(err) = saved {
                eprintln!("[install] {game_id}: ohne Prüfliste installiert ({err}); „Dateien prüfen“ ist bis zur nächsten Installation eingeschränkt.");
                crate::integrity::delete_manifest(&data_dir, game_id);
            }
            let _ = app.emit(crate::commands::EVENT_LIBRARY_CHANGED, ());
            Ok(release_tag)
        }
        Err(err) => {
            // Das heruntergeladene Paket wird verworfen (ein neuer Versuch lädt frisch); die alte Installation ist unberührt.
            let _ = fs::remove_dir_all(&download_dir);
            if hooks.signal() == Signal::Cancel {
                return Err(Stop::Cancelled);
            }
            Err(err.into())
        }
    }
}

/// Lädt das (kleine) Manifest-Asset; nur HTTPS, nur GitHub-Hosts (auch bei Weiterleitungen), max. 64 KiB.
fn fetch_manifest(asset: &github::AssetInfo) -> Result<Vec<u8>, String> {
    const MAX: usize = 64 * 1024;
    fn allowed(url: &reqwest::Url) -> bool {
        url.scheme() == "https"
            && url.host_str().is_some_and(|h| {
                h == "github.com"
                    || h.ends_with(".github.com")
                    || h.ends_with(".githubusercontent.com")
            })
    }
    let policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > 5 || !allowed(attempt.url()) {
            attempt.stop()
        } else {
            attempt.follow()
        }
    });
    let url: reqwest::Url = asset
        .url
        .parse()
        .map_err(|_| "Manifest-URL ungültig.".to_string())?;
    if !allowed(&url) {
        return Err("Manifest-URL ist kein vertrauenswürdiger GitHub-Host.".into());
    }
    let client = reqwest::blocking::Client::builder()
        .user_agent(concat!("Grimoire-Launcher/", env!("CARGO_PKG_VERSION")))
        .redirect(policy)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("HTTP-Client konnte nicht gestartet werden: {e}"))?;
    let response = client
        .get(url)
        .send()
        .map_err(|e| format!("Signaturdatei nicht abrufbar: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "Signaturdatei nicht abrufbar: Server antwortete mit {}",
            response.status()
        ));
    }
    let mut bytes = Vec::new();
    response
        .take(MAX as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Signaturdatei nicht lesbar: {e}"))?;
    if bytes.len() > MAX {
        return Err("Signaturdatei ist unplausibel groß.".into());
    }
    Ok(bytes)
}

pub(crate) fn platform_name() -> &'static str {
    match github::current_os() {
        github::OsKind::Windows => "windows",
        github::OsKind::Linux => "linux",
        github::OsKind::MacOS => "macos",
    }
}

/// Woher das signierte Paketmanifest kommt.
enum ManifestSource {
    /// Begleit-Asset `<asset>.manifest.json` im GitHub-Release (wird nachgeladen).
    Asset(github::AssetInfo),
    /// Von der Website zusammen mit dem Download-Link geliefert.
    Inline(String),
    /// Keins vorhanden: Das Paket gilt als unsigniert.
    Missing,
}

/// Ein zur Installation ausgewähltes Paket, unabhängig von der Quelle.
struct Package {
    tag: String,
    asset: github::AssetInfo,
    manifest: ManifestSource,
    /// Stabile Kennung des Downloads, an der ein abgebrochener Download wiedererkannt wird. Bei der Website wechselt
    /// der Link mit jeder Freigabe, die Datei bleibt dieselbe.
    identity: String,
    from_server: bool,
}

/// Wählt das Paket: Spiele des Kontosystems von der Website, sonst (und solange die Website noch kein Release
/// dieses Spiels hat) aus dem GitHub-Release. Die Signaturprüfung ist für beide Wege dieselbe.
fn select_package(app: &AppHandle, repo: &RepoLink) -> Result<Package, String> {
    if let Some(product) = crate::game_session::product_for_repo(&repo.owner, &repo.name) {
        let auth = app.state::<crate::commands::AuthState>().0.clone();
        match crate::server_source::download(&auth, product, crate::timeutil::now_ms()) {
            Ok(d) => {
                return Ok(Package {
                    identity: format!("grimoire:{product}/{}/{}", d.version, d.file.name),
                    tag: d.version,
                    asset: github::AssetInfo {
                        name: d.file.name,
                        size: d.file.size,
                        url: d.url,
                        sha256: Some(d.file.sha256),
                    },
                    manifest: ManifestSource::Inline(d.manifest),
                    from_server: true,
                });
            }
            Err(crate::auth::GameSourceError::NoRelease) => {
                eprintln!("[install] {product}: Die Website hat noch kein Release, es wird das GitHub-Release verwendet.");
            }
            Err(err) => return Err(err.to_string()),
        }
    }
    let (release, asset, manifest_asset) =
        github::latest_with_manifest(&repo.owner, &repo.name, repo.asset_pattern.as_deref())?;
    Ok(Package {
        tag: release.tag,
        identity: asset.url.clone(),
        manifest: manifest_asset.map_or(ManifestSource::Missing, ManifestSource::Asset),
        asset,
        from_server: false,
    })
}

/// Lehnt ein Release ab, das eindeutig älter ist als die installierte Version.
fn refuse_downgrade(offered_tag: &str, installed_tag: Option<&str>) -> Result<(), String> {
    match installed_tag {
        Some(installed) if crate::version::is_older(offered_tag, installed) => Err(format!(
            "Das angebotene Release {offered_tag} ist älter als die installierte Version {installed} und wird nicht installiert. \
             Wenn du bewusst zur älteren Version zurück möchtest, entferne das Spiel aus der Bibliothek und installiere es neu."
        )),
        _ => Ok(()),
    }
}

/// Zentrale Vertrauensentscheidung für ein heruntergeladenes Paket (siehe `trust::TrustManager`).
fn verify_trust(
    repo: &RepoLink,
    release_tag: &str,
    asset: &github::AssetInfo,
    manifest: &ManifestSource,
    file: &Path,
) -> Result<(), String> {
    let trust = crate::trust::TrustManager::builtin();
    let now = crate::timeutil::now_ms() / 1000;
    let bytes = match manifest {
        ManifestSource::Asset(m) => Some(fetch_manifest(m)?),
        ManifestSource::Inline(text) => Some(text.as_bytes().to_vec()),
        ManifestSource::Missing => None,
    };
    match bytes {
        Some(bytes) => {
            let ctx = crate::trust::PackageContext {
                owner: &repo.owner,
                name: &repo.name,
                asset_name: &asset.name,
                release_tag,
                platform: platform_name(),
                now,
            };
            trust
                .verify_package(&bytes, file, &ctx)
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
        None => trust
            .decide_unsigned(&repo.owner, &repo.name, now)
            .map(|_| ())
            .map_err(|e| e.to_string()),
    }
}

/// Zwischenablage für Downloads: `<daten>/downloads/<spiel-id>/` neben `games/`.
fn download_dir(games_dir: &Path, game_id: &str) -> PathBuf {
    games_dir
        .parent()
        .unwrap_or(games_dir)
        .join("downloads")
        .join(game_id)
}

/// Welche Datei ein angefangener Download (`.part`) enthält – nur dann wird fortgesetzt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
struct PartialMeta {
    url: String,
    size: u64,
    sha256: Option<String>,
}

impl PartialMeta {
    fn of(asset: &github::AssetInfo, identity: &str) -> Self {
        Self {
            url: identity.to_string(),
            size: asset.size,
            sha256: asset.sha256.clone(),
        }
    }
}

/// Liest die Notiz zum angefangenen Download im Ordner `dir` für genau diese Datei.
fn read_meta(dir: &Path, asset_name: &str) -> Option<PartialMeta> {
    let bytes = fs::read(dir.join(format!("{asset_name}.part.json"))).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Wie viele Bytes dieses Downloads schon auf der Platte liegen (angefangen oder fertig, noch nicht installiert).
fn existing_bytes(dir: &Path, asset: &github::AssetInfo, identity: &str) -> u64 {
    if read_meta(dir, &asset.name) != Some(PartialMeta::of(asset, identity)) {
        return 0;
    }
    let len = |path: PathBuf| fs::metadata(path).map(|m| m.len()).ok();
    let bytes = len(dir.join(&asset.name))
        .or_else(|| len(dir.join(format!("{}.part", asset.name))))
        .unwrap_or(0);
    if asset.size > 0 && bytes > asset.size { 0 } else { bytes }
}

/// Stand eines angefangenen Downloads im Ordner `dir`: (geladene Bytes, Gesamtgröße; 0 = unbekannt).
/// Für die Anzeige pausierter Einträge nach einem Neustart des Launchers.
pub fn partial_progress(dir: &Path) -> Option<(u64, u64)> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let Some(asset_name) = name.strip_suffix(".part.json") else { continue };
        let Some(meta) = read_meta(dir, asset_name) else { continue };
        let len = |path: PathBuf| fs::metadata(path).map(|m| m.len()).ok();
        let bytes = len(dir.join(asset_name))
            .or_else(|| len(dir.join(format!("{asset_name}.part"))))
            .unwrap_or(0);
        return Some((if meta.size > 0 { bytes.min(meta.size) } else { bytes }, meta.size));
    }
    None
}

/// So lange darf der Server schweigen, bevor der Download als abgebrochen gilt (er lässt sich dann fortsetzen).
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// So oft wird beim Warten auf das Netz geprüft, ob der Nutzer pausiert oder abgebrochen hat.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Lädt das Asset nach `dir` (mit Fortsetzen eines abgebrochenen Downloads per HTTP-Range),
/// prüft Größe und SHA-256 und liefert den Pfad der fertigen Datei.
///
/// Pause, Abbruch und Bandbreitenlimit kommen über `hooks` und wirken sofort, auch wenn das Netz gerade
/// hängt. Bei Pause bleibt die angefangene Datei (`.part`) liegen.
fn download(
    hooks: &dyn Hooks,
    asset: &github::AssetInfo,
    identity: &str,
    from_server: bool,
    dir: &Path,
) -> Result<PathBuf, Stop> {
    fs::create_dir_all(dir)
        .map_err(|e| format!("Download-Ordner konnte nicht angelegt werden: {e}"))?;
    let target = dir.join(&asset.name);
    let part = dir.join(format!("{}.part", asset.name));
    let meta_path = dir.join(format!("{}.part.json", asset.name));
    let meta = PartialMeta::of(asset, identity);

    // Nur denselben Download fortsetzen; alles andere im Ordner ist veraltet.
    let same_download = read_meta(dir, &asset.name).is_some_and(|old| old == meta);
    if !same_download {
        let _ = fs::remove_dir_all(dir);
        fs::create_dir_all(dir)
            .map_err(|e| format!("Download-Ordner konnte nicht angelegt werden: {e}"))?;
        let json = serde_json::to_vec(&meta).map_err(|e| e.to_string())?;
        fs::write(&meta_path, json)
            .map_err(|e| format!("Download-Info konnte nicht gespeichert werden: {e}"))?;
    }

    let max_download = ArchiveLimits::default().max_download_bytes;
    if asset.size > max_download {
        return Err(format!(
            "Download abgelehnt: {} Bytes überschreiten das Limit von {max_download} Bytes.",
            asset.size
        )
        .into());
    }
    let total = (asset.size > 0).then_some(asset.size);

    // Schon vollständig geladen, aber noch nicht installiert (z. B. weil das Spiel lief): nur erneut prüfen.
    if same_download && target.is_file() {
        hooks.phase(Phase::Verifying);
        if verify_file(&target, asset.size, asset.sha256.as_deref()).is_ok() {
            hooks.progress(fs::metadata(&target).map(|m| m.len()).unwrap_or(asset.size), total);
            return Ok(target);
        }
        let _ = fs::remove_file(&target);
    }

    let mut offset = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if asset.size > 0 && offset > asset.size {
        offset = 0;
    }

    if offset == 0 || total != Some(offset) {
        hooks.phase(Phase::Downloading);
        hooks.progress(offset, total);
        tauri::async_runtime::block_on(transfer(hooks, asset, from_server, &part, offset, total, max_download))?;
    }

    hooks.phase(Phase::Verifying);
    if let Err(err) = verify_file(&part, asset.size, asset.sha256.as_deref()) {
        // Beschädigte Datei verwerfen, damit der nächste Versuch sauber neu beginnt.
        let _ = fs::remove_dir_all(dir);
        return Err(err.into());
    }
    if asset.sha256.is_none() {
        eprintln!(
            "[install] {}: GitHub liefert keine Prüfsumme, nur die Größe wurde geprüft.",
            asset.name
        );
    }
    // Die Notiz bleibt bis zum Ende der Installation liegen: Daran wird die fertige Datei wiedererkannt.
    fs::rename(&part, &target)
        .map_err(|e| format!("Datei konnte nicht fertiggestellt werden: {e}"))?;
    Ok(target)
}

/// Wartet auf `future` und prüft währenddessen regelmäßig das Signal des Nutzers. Kommt länger als
/// [`STALL_TIMEOUT`] nichts, liefert die Funktion `Ok(None)`.
async fn interruptible<T>(
    hooks: &dyn Hooks,
    future: impl std::future::Future<Output = T>,
) -> Result<Option<T>, Stop> {
    let mut future = std::pin::pin!(future);
    let started = Instant::now();
    loop {
        match tokio::time::timeout(POLL_INTERVAL, &mut future).await {
            Ok(value) => return Ok(Some(value)),
            Err(_) => {
                checkpoint(hooks)?;
                if started.elapsed() >= STALL_TIMEOUT {
                    return Ok(None);
                }
            }
        }
    }
}

/// Die eigentliche Übertragung: streamt ab `offset` in die `.part`-Datei.
async fn transfer(
    hooks: &dyn Hooks,
    asset: &github::AssetInfo,
    from_server: bool,
    part: &Path,
    mut offset: u64,
    total: Option<u64>,
    max_download: u64,
) -> Result<(), Stop> {
    const RESUME_HINT: &str = "Der Download lässt sich in der Download-Liste fortsetzen.";
    let client = reqwest::Client::builder()
        .user_agent(concat!("Grimoire-Launcher/", env!("CARGO_PKG_VERSION")))
        // Die Website liefert die Datei selbst aus: einem Link dort wird nie auf eine andere Adresse gefolgt.
        .redirect(if from_server {
            reqwest::redirect::Policy::none()
        } else {
            reqwest::redirect::Policy::default()
        })
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("HTTP-Client konnte nicht gestartet werden: {e}"))?;
    let mut request = client
        .get(&asset.url)
        .header("Accept", "application/octet-stream");
    if offset > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
    }
    let mut response = match interruptible(hooks, request.send()).await? {
        Some(Ok(response)) => response,
        Some(Err(e)) => return Err(format!("Download nicht möglich: {}. {RESUME_HINT}", e.without_url()).into()),
        None => return Err(format!("Download nicht möglich: Der Server antwortet nicht. {RESUME_HINT}").into()),
    };
    let status = response.status();
    if from_server && status == reqwest::StatusCode::FORBIDDEN {
        return Err("Der Download-Link ist abgelaufen oder das Spiel gehört nicht mehr zu deinem Konto. „Erneut versuchen“ setzt den Download fort.".into());
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err("Zu viele Downloads in kurzer Zeit. Bitte versuche es in einigen Minuten noch einmal.".into());
    }
    if !status.is_success() {
        return Err(format!("Download fehlgeschlagen: Server antwortete mit {status}").into());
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
        .open(part)
        .map_err(|e| io_message("Datei konnte nicht angelegt werden", &e))?;
    let total = total.or_else(|| response.content_length().map(|len| len + offset));

    let mut downloaded = offset;
    let mut limiter = RateLimiter::new(Instant::now());
    hooks.progress(downloaded, total);
    loop {
        // Auch bei ununterbrochenem Datenstrom zwischen zwei Blöcken auf Pause/Abbruch achten.
        if let Err(stop) = checkpoint(hooks) {
            let _ = file.flush();
            return Err(stop);
        }
        let chunk = match interruptible(hooks, response.chunk()).await {
            Ok(Some(Ok(Some(chunk)))) => chunk,
            Ok(Some(Ok(None))) => break,
            Ok(Some(Err(e))) => {
                let _ = file.flush();
                return Err(format!("Download brach ab: {}. {RESUME_HINT}", e.without_url()).into());
            }
            Ok(None) => {
                let _ = file.flush();
                return Err(format!(
                    "Download brach ab: seit {} Sekunden kommen keine Daten mehr. {RESUME_HINT}",
                    STALL_TIMEOUT.as_secs()
                )
                .into());
            }
            Err(stop) => {
                // Pause/Abbruch: Das bisher Geladene liegt vollständig in der `.part`-Datei.
                let _ = file.flush();
                return Err(stop);
            }
        };
        file.write_all(&chunk)
            .map_err(|e| io_message("Schreiben fehlgeschlagen", &e))?;
        downloaded += chunk.len() as u64;
        if downloaded > max_download {
            return Err("Download abgelehnt: Das Limit für die Paketgröße wurde überschritten.".into());
        }
        hooks.progress(downloaded, total);

        // Bandbreitenlimit: in kurzen Schritten warten, damit Pause, Abbruch und ein geändertes Limit sofort greifen.
        let mut pending = chunk.len() as u64;
        loop {
            let delay = limiter.delay(Instant::now(), pending, hooks.limit_bps());
            pending = 0;
            if delay.is_zero() {
                break;
            }
            tokio::time::sleep(delay.min(RateLimiter::MAX_DELAY)).await;
            if let Err(stop) = checkpoint(hooks) {
                let _ = file.flush();
                return Err(stop);
            }
        }
    }
    file.flush()
        .map_err(|e| io_message("Schreiben fehlgeschlagen", &e))?;
    hooks.progress(downloaded, total);
    Ok(())
}

/// Prüft Größe (falls bekannt) und SHA-256 (falls bekannt) einer heruntergeladenen Datei.
fn verify_file(
    path: &Path,
    expected_size: u64,
    expected_sha256: Option<&str>,
) -> Result<(), String> {
    let actual_size = fs::metadata(path)
        .map_err(|e| format!("Download nicht lesbar: {e}"))?
        .len();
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
        let read = file
            .read(&mut buffer)
            .map_err(|e| format!("Download nicht lesbar: {e}"))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Prüft, ob ein Dateiname einem NSIS-Installer entspricht (*-setup.exe oder *_setup.exe).
pub fn is_nsis_installer(path: &Path) -> bool {
    let name_lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();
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
        return Err(format!(
            "NSIS-Installer wurde mit Fehlercode beendet: {:?}",
            status.code()
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
fn run_nsis_installer(_archive: &Path, _install_dir: &Path) -> Result<(), String> {
    Err("NSIS-Installer (.exe) können nur unter Windows ausgeführt werden.".into())
}

// ------------------------------------------------------------------ Transaktion

/// Name des versteckten Ordners neben dem Installationsziel (gleiches Laufwerk → Rename statt Kopieren).
pub const STAGING_DIR: &str = ".grimoire-staging";

/// Verständliche Fehlermeldung für Dateisystemfehler (Speicherplatz, Rechte, Sperren).
pub fn io_message(context: &str, err: &std::io::Error) -> String {
    use std::io::ErrorKind;
    let hint = match err.kind() {
        ErrorKind::StorageFull => " Es ist nicht genügend Speicherplatz frei.",
        ErrorKind::PermissionDenied => {
            " Zugriff verweigert: Schreibrechte fehlen oder eine Datei ist gesperrt (läuft das Spiel noch, oder blockiert ein Virenscanner?)."
        }
        _ => "",
    };
    format!("{context}: {err}.{hint}")
}

#[cfg(test)]
thread_local! {
    /// Testhilfe: lässt die Transaktion an einem benannten Schritt scheitern.
    pub static FAULT: std::cell::RefCell<Option<&'static str>> = const { std::cell::RefCell::new(None) };
}

#[cfg_attr(not(test), allow(unused_variables))]
fn fault(step: &str) -> Result<(), String> {
    #[cfg(test)]
    if FAULT.with(|f| *f.borrow()) == Some(step) {
        return Err(format!("Testfehler bei Schritt „{step}“"));
    }
    Ok(())
}

#[derive(Debug, Serialize, serde::Deserialize)]
struct Journal {
    /// `swapping` (Austausch läuft) oder `committed` (Library gespeichert).
    state: String,
    target: PathBuf,
    backup: Option<PathBuf>,
    staging: PathBuf,
    had_previous: bool,
}

fn write_journal(path: &Path, journal: &Journal) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let json = serde_json::to_vec(journal).map_err(|e| e.to_string())?;
    let mut f = File::create(&tmp)
        .map_err(|e| io_message("Installationsjournal konnte nicht geschrieben werden", &e))?;
    f.write_all(&json)
        .and_then(|_| f.sync_all())
        .map_err(|e| io_message("Installationsjournal konnte nicht geschrieben werden", &e))?;
    fs::rename(&tmp, path)
        .map_err(|e| io_message("Installationsjournal konnte nicht geschrieben werden", &e))
}

/// Rename mit kurzen Wiederholungen (Windows: Virenscanner/Explorer halten Ordner kurz offen).
fn rename_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last = None;
    for attempt in 0..5 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(e),
            Err(e) => last = Some(e),
        }
        if attempt < 4 {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    Err(last.expect("mindestens ein Fehler"))
}

/// Löscht einen Ordner beim Verlassen des Gültigkeitsbereichs, solange nicht entschärft.
struct RemoveOnDrop(Option<PathBuf>);
impl RemoveOnDrop {
    fn disarm(&mut self) {
        self.0 = None;
    }
}
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_dir_all(p);
        }
    }
}

/// Entfernt einen Ordner beim Verlassen, aber nur wenn er leer ist.
struct RemoveEmptyDirOnDrop(PathBuf);
impl Drop for RemoveEmptyDirOnDrop {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

/// Entpackt/kopiert das Paket in `staging` und validiert es. Liefert den relativen Pfad der ausführbaren Datei.
fn stage_package(
    archive: &Path,
    asset_name: &str,
    staging: &Path,
    limits: &ArchiveLimits,
    cancel: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let name_lower = asset_name.to_lowercase();
    let size = fs::metadata(archive)
        .map_err(|e| io_message("Download nicht lesbar", &e))?
        .len();
    if size > limits.max_download_bytes {
        return Err(format!(
            "Paket abgelehnt: {size} Bytes überschreiten das Downloadlimit."
        ));
    }
    let is_tar = name_lower.ends_with(".tar.gz")
        || name_lower.ends_with(".tgz")
        || name_lower.ends_with(".tar");
    if name_lower.ends_with(".zip") {
        archive::extract_zip(archive, staging, limits, cancel)?;
    } else if is_tar {
        archive::extract_tar(
            archive,
            staging,
            !name_lower.ends_with(".tar"),
            limits,
            cancel,
        )?;
    } else if is_nsis_installer(Path::new(asset_name)) {
        run_nsis_installer(archive, staging)?;
    } else if name_lower.ends_with(".dmg") {
        return Err(
            "DMG-Dateien (macOS) können vom Launcher nicht automatisch installiert werden.".into(),
        );
    } else if name_lower.ends_with(".msi") {
        return Err("MSI-Installationspakete werden noch nicht unterstützt – bitte ein ZIP-Asset bereitstellen.".into());
    } else {
        // Einzeldatei (z. B. Spiel.exe, .AppImage): Name wie bei Archiven validieren und kopieren.
        let parts =
            archive::validate_entry_name(asset_name, limits)?.ok_or("Ungültiger Dateiname.")?;
        let target = parts.iter().fold(staging.to_path_buf(), |p, c| p.join(c));
        fs::copy(archive, &target)
            .map_err(|e| io_message("Datei konnte nicht bereitgestellt werden", &e))?;
    }
    if cancel() {
        return Err("Installation abgebrochen.".into());
    }
    let exe = find_executable(staging).ok_or_else(|| {
        "Das Paket enthält keine ausführbare Datei. Benenne die Hauptdatei eindeutig (z. B. Spielname.exe).".to_string()
    })?;
    let meta = fs::metadata(&exe).map_err(|e| io_message("Ausführbare Datei nicht lesbar", &e))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err("Die ausführbare Datei im Paket ist leer oder beschädigt.".into());
    }
    exe.strip_prefix(staging)
        .map(Path::to_path_buf)
        .map_err(|_| "Interner Fehler: Pfad außerhalb des Staging-Ordners.".to_string())
}

/// Transaktionale Installation (GL-SEC-001).
///
/// 1. Paket in isoliertes Staging-Verzeichnis neben dem Ziel entpacken und validieren.
/// 2. Bestehende Installation per Rename in ein Backup verschieben, Staging an ihre Stelle verschieben.
/// 3. `register` (Library speichern) ausführen. Scheitert irgendein Schritt, wird die alte Installation
///    wiederhergestellt und aufgeräumt; die neue wird nie als erfolgreich gemeldet.
///
/// Ein Journal im Staging-Ordner erlaubt [`recover_interrupted`] nach einem Absturz die Wiederherstellung.
pub fn install_transaction<F>(
    archive: &Path,
    asset_name: &str,
    install_dir: &Path,
    limits: &ArchiveLimits,
    cancel: &dyn Fn() -> bool,
    register: F,
) -> Result<PathBuf, String>
where
    F: FnOnce(&Path) -> Result<(), String>,
{
    let parent = install_dir
        .parent()
        .ok_or("Ungültiger Installationsordner.")?;
    let dir_name = install_dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Ungültiger Installationsordner.")?
        .to_string();
    let root = parent.join(STAGING_DIR);
    fs::create_dir_all(&root)
        .map_err(|e| io_message("Staging-Ordner konnte nicht angelegt werden", &e))?;
    let nonce = format!("{}-{}", std::process::id(), crate::timeutil::now_ms());
    let staging = root.join(format!("{dir_name}.{nonce}.new"));
    fs::create_dir(&staging)
        .map_err(|e| io_message("Staging-Ordner konnte nicht angelegt werden", &e))?;
    // Reihenfolge der Deklaration = umgekehrte Drop-Reihenfolge: erst Staging löschen, dann den (leeren) Wurzelordner.
    let _root_guard = RemoveEmptyDirOnDrop(root.clone());
    let mut staging_guard = RemoveOnDrop(Some(staging.clone()));

    fault("stage")?;
    let rel_exe = stage_package(archive, asset_name, &staging, limits, cancel)?;
    if cancel() {
        return Err("Installation abgebrochen.".into());
    }

    // --- Austausch ---
    let had_previous = install_dir.exists();
    let backup = had_previous.then(|| root.join(format!("{dir_name}.{nonce}.bak")));
    let journal_path = root.join(format!("{dir_name}.{nonce}.txn.json"));
    let mut journal = Journal {
        state: "swapping".into(),
        target: install_dir.to_path_buf(),
        backup: backup.clone(),
        staging: staging.clone(),
        had_previous,
    };
    write_journal(&journal_path, &journal)?;
    let drop_journal = |p: &Path| {
        let _ = fs::remove_file(p);
    };

    if let Err(e) = fault("backup") {
        drop_journal(&journal_path);
        return Err(e);
    }
    if let Some(b) = &backup
        && let Err(e) = rename_retry(install_dir, b)
    {
        drop_journal(&journal_path);
        return Err(io_message(
            "Die bestehende Installation konnte nicht ersetzt werden (sie bleibt unverändert)",
            &e,
        ));
    }
    let swap = fault("swap").and_then(|_| {
        rename_retry(&staging, install_dir)
            .map_err(|e| io_message("Neue Installation konnte nicht aktiviert werden", &e))
    });
    if let Err(e) = swap {
        let restored = match &backup {
            Some(b) => rename_retry(b, install_dir).is_ok(),
            None => true,
        };
        if restored {
            drop_journal(&journal_path);
            return Err(format!(
                "{e} Die vorherige Installation wurde wiederhergestellt."
            ));
        }
        // Wiederherstellung gescheitert: Journal bleibt für die Wiederherstellung beim nächsten Start.
        staging_guard.disarm();
        return Err(format!(
            "{e} Die vorherige Installation liegt gesichert in „{}“ und wird beim nächsten Start wiederhergestellt.",
            root.display()
        ));
    }
    staging_guard.disarm();

    // --- Registrierung (Library speichern) ---
    let exe_final = install_dir.join(&rel_exe);
    if let Err(e) = fault("register").and_then(|_| register(&exe_final)) {
        let failed = root.join(format!("{dir_name}.{nonce}.failed"));
        let moved_away = rename_retry(install_dir, &failed).is_ok();
        let restored = match (&backup, moved_away) {
            (Some(b), true) => rename_retry(b, install_dir).is_ok(),
            (None, true) => true,
            _ => false,
        };
        if restored {
            let _ = fs::remove_dir_all(&failed);
            drop_journal(&journal_path);
            return Err(format!("{e} Die vorherige Installation bleibt erhalten."));
        }
        return Err(format!(
            "{e} Die Wiederherstellung der vorherigen Installation wird beim nächsten Start nachgeholt."
        ));
    }

    // --- Abschluss ---
    journal.state = "committed".into();
    let _ = write_journal(&journal_path, &journal);
    if let Some(b) = &backup
        && let Err(e) = fs::remove_dir_all(b)
    {
        eprintln!(
            "[install] Backup konnte nicht gelöscht werden (wird beim nächsten Start bereinigt): {e}"
        );
        return Ok(exe_final);
    }
    drop_journal(&journal_path);
    let _ = fs::remove_dir(&root); // nur, wenn leer
    Ok(exe_final)
}

/// Endung des Ordners, in den eine Installation beim Deinstallieren zuerst verschoben wird.
const REMOVED_SUFFIX: &str = ".removed";

/// Ergebnis von [`remove_installation`].
#[derive(Debug, PartialEq, Eq)]
pub enum Removal {
    /// Der Ordner ist vollständig gelöscht (oder war schon nicht mehr da).
    Done,
    /// Das Spiel ist deinstalliert, aber Reste ließen sich nicht löschen; sie liegen in diesem Ordner und werden
    /// beim nächsten Start des Launchers erneut gelöscht.
    Leftover(PathBuf),
}

/// Verschiebt die Installation aus dem Weg (erster Schritt des Deinstallierens). Das Umbenennen gelingt nur ganz
/// oder gar nicht: Hält noch ein Programm Dateien offen, bleibt die Installation unverändert und spielbar.
/// Liefert den Ablageort (`None`, wenn es den Ordner nicht mehr gibt); [`restore_installation`] macht den Schritt
/// rückgängig, [`purge_removed`] löscht endgültig.
pub fn set_installation_aside(install_dir: &Path) -> Result<Option<PathBuf>, String> {
    if !install_dir.exists() {
        return Ok(None);
    }
    let parent = install_dir.parent().ok_or("Ungültiger Installationsordner.")?;
    let dir_name = install_dir.file_name().and_then(|n| n.to_str()).ok_or("Ungültiger Installationsordner.")?;
    let root = parent.join(STAGING_DIR);
    fs::create_dir_all(&root).map_err(|e| io_message("Das Spiel konnte nicht deinstalliert werden", &e))?;
    let aside = root.join(format!("{dir_name}.{}-{}{REMOVED_SUFFIX}", std::process::id(), crate::timeutil::now_ms()));
    if let Err(e) = fault("aside").map_err(std::io::Error::other).and_then(|_| rename_retry(install_dir, &aside)) {
        let _ = fs::remove_dir(&root); // nur, wenn leer
        return Err(io_message("Die Spieldateien konnten nicht entfernt werden (die Installation bleibt unverändert)", &e));
    }
    Ok(Some(aside))
}

/// Macht [`set_installation_aside`] rückgängig.
pub fn restore_installation(aside: &Path, install_dir: &Path) -> bool {
    let restored = rename_retry(aside, install_dir).is_ok();
    if let Some(root) = aside.parent() {
        let _ = fs::remove_dir(root);
    }
    restored
}

/// Löscht eine beiseitegelegte Installation endgültig.
pub fn purge_removed(aside: &Path) -> Removal {
    let mut result = fs::remove_dir_all(aside);
    // Windows: Virenscanner/Explorer halten einzelne Dateien manchmal kurz offen.
    for _ in 0..3 {
        if result.is_ok() || !aside.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
        result = fs::remove_dir_all(aside);
    }
    if aside.exists() {
        if let Err(err) = result {
            eprintln!("[install] Reste der Deinstallation bleiben liegen ({}): {err}", aside.display());
        }
        return Removal::Leftover(aside.to_path_buf());
    }
    if let Some(root) = aside.parent() {
        let _ = fs::remove_dir(root); // nur, wenn leer
    }
    Removal::Done
}

/// Räumt nach einem Absturz auf: stellt unterbrochene Austausche zurück und löscht Reste.
/// Nur beim Start aufrufen (solange keine Installation läuft). `parent` ist der Ordner,
/// der `.grimoire-staging` enthält (z. B. `games/`).
pub fn recover_interrupted(parent: &Path) {
    let root = parent.join(STAGING_DIR);
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    let entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    for path in &entries {
        let is_journal = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".txn.json"));
        if !is_journal {
            continue;
        }
        let Some(journal) = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Journal>(&b).ok())
        else {
            continue; // unlesbares Journal: nichts anfassen
        };
        let mut done = true;
        if journal.state == "swapping"
            && let Some(backup) = journal.backup.as_ref().filter(|b| b.exists())
        {
            // Austausch unterbrochen: alte Installation zurückholen.
            if journal.target.exists() {
                let aside = root.join(format!("recover-{}.failed", crate::timeutil::now_ms()));
                if fs::rename(&journal.target, &aside).is_ok() {
                    let _ = fs::remove_dir_all(&aside);
                } else {
                    done = false;
                }
            }
            if done && fs::rename(backup, &journal.target).is_err() {
                done = false;
            }
            if done {
                eprintln!(
                    "[install] Unterbrochene Installation zurückgerollt: {}",
                    journal.target.display()
                );
            }
        } else if let Some(backup) = journal.backup.as_ref().filter(|b| b.exists()) {
            let _ = fs::remove_dir_all(backup); // committed
        }
        if done {
            let _ = fs::remove_file(path);
        }
    }
    // Übrig gebliebene Staging-/Fehlerordner ohne Journal.
    for path in entries {
        let n = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if path.is_dir() && (n.ends_with(".new") || n.ends_with(".failed") || n.ends_with(REMOVED_SUFFIX)) {
            let _ = fs::remove_dir_all(&path);
        }
    }
    let _ = fs::remove_dir(&root);
}

/// Findet die ausführbare Datei: auf flachster Ebene, Windows bevorzugt .exe.
fn find_executable(dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<(usize, PathBuf)> = Vec::new();
    collect_executables(dir, 0, &mut candidates);
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.file_name().cmp(&b.1.file_name())));
    candidates.into_iter().map(|(_, p)| p).next()
}

fn collect_executables(dir: &Path, depth: usize, out: &mut Vec<(usize, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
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
    let file_lower = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();
    // Deinstaller und Setup-Programme nicht als Spieldatei auswählen
    if file_lower.contains("unins") || is_nsis_installer(path) {
        return false;
    }
    let Some(ext) = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
    else {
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
    fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_unix_executable(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_older_release_is_never_installed_over_a_newer_one() {
        assert!(super::refuse_downgrade("v0.4.7", Some("v0.4.8")).is_err());
        assert!(super::refuse_downgrade("v0.4.8", Some("v0.4.8")).is_ok(), "Neuinstallation derselben Version");
        assert!(super::refuse_downgrade("v0.4.9", Some("v0.4.8")).is_ok());
        assert!(super::refuse_downgrade("v0.1.0", None).is_ok(), "Erstinstallation");
        assert!(super::refuse_downgrade("nightly", Some("v0.4.8")).is_ok(), "unlesbare Tags sperren nichts");
    }

    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "grimoire-install-{tag}-{}-{}-{}",
            std::process::id(),
            crate::timeutil::now_ms(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    // ---- Hilfen für die Lebenszyklus-Tests (isolierte Temp-Ordner, kein Netzwerk) ----

    fn limits() -> ArchiveLimits {
        ArchiveLimits::default()
    }
    fn no_cancel() -> bool {
        false
    }
    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut writer = zip::ZipWriter::new(File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }
    fn game_zip(dir: &Path, version: &str) -> PathBuf {
        let zip_path = dir.join(format!("game-{version}.zip"));
        make_zip(
            &zip_path,
            &[
                (
                    "Nebelburg/Nebelburg.exe",
                    format!("exe-{version}").as_bytes(),
                ),
                ("Nebelburg/data/level.bin", version.as_bytes()),
            ],
        );
        zip_path
    }
    /// Legt ein Testverzeichnis an; `games/<id>` ist das Installationsziel.
    fn sandbox(tag: &str) -> (PathBuf, PathBuf) {
        let root = temp_dir(tag);
        let target = root.join("games").join("nebelburg");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        (root, target)
    }
    fn install(
        zip: &Path,
        target: &Path,
        register: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<PathBuf, String> {
        let name = zip.file_name().unwrap().to_str().unwrap().to_string();
        install_transaction(zip, &name, target, &limits(), &no_cancel, register)
    }
    fn no_leftovers(target: &Path) {
        assert!(
            !target.parent().unwrap().join(STAGING_DIR).exists(),
            "Staging-Reste liegen herum"
        );
    }
    fn set_fault(step: Option<&'static str>) {
        FAULT.with(|f| *f.borrow_mut() = step);
    }

    #[test]
    fn first_install_succeeds_and_cleans_up() {
        let (root, target) = sandbox("first");
        let zip = game_zip(&root, "1.0.0");
        let exe = install(&zip, &target, |_| Ok(())).unwrap();
        assert_eq!(exe, target.join("Nebelburg/Nebelburg.exe"));
        assert_eq!(fs::read_to_string(&exe).unwrap(), "exe-1.0.0");
        assert!(target.join("Nebelburg/data/level.bin").is_file());
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn update_replaces_installation_and_removes_backup() {
        let (root, target) = sandbox("update");
        install(&game_zip(&root, "1.0.0"), &target, |_| Ok(())).unwrap();
        fs::write(target.join("alt-nur-in-v1.txt"), b"x").unwrap();
        let exe = install(&game_zip(&root, "2.0.0"), &target, |_| Ok(())).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "exe-2.0.0");
        assert!(
            !target.join("alt-nur-in-v1.txt").exists(),
            "Update ersetzt die Installation vollständig"
        );
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    /// Stellt sicher, dass die Installation unverändert v1 ist.
    fn assert_v1_intact(target: &Path) {
        assert_eq!(
            fs::read_to_string(target.join("Nebelburg/Nebelburg.exe")).unwrap(),
            "exe-1.0.0"
        );
        assert_eq!(
            fs::read_to_string(target.join("Nebelburg/data/level.bin")).unwrap(),
            "1.0.0"
        );
    }

    fn installed_v1() -> (PathBuf, PathBuf) {
        let (root, target) = sandbox("v1");
        install(&game_zip(&root, "1.0.0"), &target, |_| Ok(())).unwrap();
        (root, target)
    }

    #[test]
    fn corrupt_archive_keeps_existing_installation() {
        let (root, target) = installed_v1();
        let bad = root.join("kaputt.zip");
        fs::write(&bad, b"PK\x03\x04 nur Muell").unwrap();
        assert!(install(&bad, &target, |_| Ok(())).is_err());
        assert_v1_intact(&target);
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn extraction_failure_keeps_existing_installation() {
        let (root, target) = installed_v1();
        let evil = root.join("evil.zip");
        make_zip(
            &evil,
            &[
                ("Nebelburg/Nebelburg.exe", b"neu"),
                ("../../ausbruch.txt", b"x"),
            ],
        );
        let err = install(&evil, &target, |_| Ok(())).unwrap_err();
        assert!(err.contains("abgelehnt"), "{err}");
        assert_v1_intact(&target);
        assert!(!root.join("ausbruch.txt").exists());
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_executable_keeps_existing_installation() {
        let (root, target) = installed_v1();
        let noexe = root.join("noexe.zip");
        make_zip(&noexe, &[("nur/daten.txt", b"kein exe")]);
        let err = install(&noexe, &target, |_| Ok(())).unwrap_err();
        assert!(err.contains("ausführbare"), "{err}");
        assert_v1_intact(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn empty_executable_is_rejected() {
        let (root, target) = sandbox("emptyexe");
        let z = root.join("leer.zip");
        make_zip(&z, &[("Spiel.exe", b"")]);
        assert!(
            install(&z, &target, |_| Ok(()))
                .unwrap_err()
                .contains("leer")
        );
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn swap_failure_keeps_existing_installation() {
        for step in ["backup", "swap"] {
            let (root, target) = installed_v1();
            set_fault(Some(step));
            let result = install(&game_zip(&root, "2.0.0"), &target, |_| Ok(()));
            set_fault(None);
            assert!(result.is_err(), "{step}");
            assert_v1_intact(&target);
            no_leftovers(&target);
            let _ = fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn library_save_failure_rolls_back_to_previous_installation() {
        let (root, target) = installed_v1();
        let err = install(&game_zip(&root, "2.0.0"), &target, |_| {
            Err("Bibliothek konnte nicht gespeichert werden".into())
        })
        .unwrap_err();
        assert!(
            err.contains("Bibliothek") && err.contains("vorherige Installation bleibt erhalten"),
            "{err}"
        );
        assert_v1_intact(&target);
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn library_save_failure_on_first_install_leaves_nothing_behind() {
        let (root, target) = sandbox("firstfail");
        assert!(install(&game_zip(&root, "1.0.0"), &target, |_| Err("x".into())).is_err());
        assert!(!target.exists());
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cancel_during_installation_keeps_existing_installation() {
        let (root, target) = installed_v1();
        let zip = game_zip(&root, "2.0.0");
        let name = zip.file_name().unwrap().to_str().unwrap().to_string();
        let err =
            install_transaction(&zip, &name, &target, &limits(), &|| true, |_| Ok(())).unwrap_err();
        assert!(err.contains("abgebrochen"), "{err}");
        assert_v1_intact(&target);
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn oversized_package_is_rejected_before_extraction() {
        let (root, target) = sandbox("big");
        let zip = game_zip(&root, "1.0.0");
        let tiny = ArchiveLimits {
            max_download_bytes: 10,
            ..Default::default()
        };
        let name = zip.file_name().unwrap().to_str().unwrap().to_string();
        let err =
            install_transaction(&zip, &name, &target, &tiny, &no_cancel, |_| Ok(())).unwrap_err();
        assert!(err.contains("Downloadlimit"), "{err}");
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn running_game_lock_is_modelled_by_failing_backup_rename() {
        // Unter Windows scheitert das Verschieben, wenn eine Datei gesperrt ist (laufendes Spiel).
        // Hier wird genau dieser Fehlerpfad über die Fehlerinjektion nachgestellt (echte Sperren: nur Windows-CI).
        let (root, target) = installed_v1();
        set_fault(Some("backup"));
        let err = install(&game_zip(&root, "2.0.0"), &target, |_| Ok(())).unwrap_err();
        set_fault(None);
        assert!(err.contains("Testfehler"));
        assert_v1_intact(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn crash_between_swap_and_commit_is_recovered_on_next_start() {
        let (root, target) = installed_v1();
        let games = target.parent().unwrap().to_path_buf();
        // Absturz nachstellen: Backup liegt im Staging, neues Verzeichnis ist aktiv, Journal steht auf "swapping".
        let stage_root = games.join(STAGING_DIR);
        fs::create_dir_all(&stage_root).unwrap();
        let backup = stage_root.join("nebelburg.x.bak");
        fs::rename(&target, &backup).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("halb.txt"), b"unvollstaendig").unwrap();
        fs::create_dir_all(stage_root.join("nebelburg.y.new")).unwrap();
        let journal = Journal {
            state: "swapping".into(),
            target: target.clone(),
            backup: Some(backup),
            staging: stage_root.join("nebelburg.y.new"),
            had_previous: true,
        };
        write_journal(&stage_root.join("nebelburg.x.txn.json"), &journal).unwrap();
        recover_interrupted(&games);
        assert_v1_intact(&target);
        assert!(!target.join("halb.txt").exists());
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn recovery_after_commit_only_removes_backup() {
        let (root, target) = installed_v1();
        let games = target.parent().unwrap().to_path_buf();
        let stage_root = games.join(STAGING_DIR);
        fs::create_dir_all(stage_root.join("nebelburg.x.bak")).unwrap();
        let journal = Journal {
            state: "committed".into(),
            target: target.clone(),
            backup: Some(stage_root.join("nebelburg.x.bak")),
            staging: stage_root.join("s"),
            had_previous: true,
        };
        write_journal(&stage_root.join("nebelburg.x.txn.json"), &journal).unwrap();
        recover_interrupted(&games);
        assert_v1_intact(&target);
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn uninstall_moves_the_folder_aside_and_deletes_it_completely() {
        let (root, target) = installed_v1();
        fs::write(target.join("spielstand.sav"), b"x").unwrap();
        let aside = set_installation_aside(&target).unwrap().expect("Ordner war da");
        assert!(!target.exists(), "die Installation ist sofort weg");
        assert!(aside.join("Nebelburg/Nebelburg.exe").is_file());
        assert_eq!(purge_removed(&aside), Removal::Done);
        assert!(!aside.exists());
        no_leftovers(&target);
        // Ein zweites Mal (Ordner schon weg) ist kein Fehler.
        assert_eq!(set_installation_aside(&target), Ok(None));
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn uninstall_can_be_undone_when_the_library_cannot_be_saved() {
        let (root, target) = installed_v1();
        let aside = set_installation_aside(&target).unwrap().unwrap();
        assert!(restore_installation(&aside, &target));
        assert_v1_intact(&target);
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn locked_files_leave_the_installation_untouched() {
        let (root, target) = installed_v1();
        set_fault(Some("aside"));
        let err = set_installation_aside(&target).unwrap_err();
        set_fault(None);
        assert!(err.contains("bleibt unverändert"), "{err}");
        assert_v1_intact(&target);
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn leftovers_of_an_uninstall_are_removed_on_the_next_start() {
        let (root, target) = installed_v1();
        let aside = set_installation_aside(&target).unwrap().unwrap();
        // Der Launcher wurde beendet, bevor der Ordner gelöscht war.
        assert!(aside.exists());
        recover_interrupted(target.parent().unwrap());
        assert!(!aside.exists());
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    /// „Dateien prüfen“ und „Reparieren“ über den ganzen Weg: Prüfliste bei der Installation, Schaden wird
    /// gefunden, die Neuinstallation desselben Pakets stellt alles wieder her.
    #[test]
    fn verify_finds_damage_and_reinstalling_the_same_version_repairs_it() {
        use crate::integrity::{FileManifest, VerifyStatus, build_entries, verify};
        let (root, target) = sandbox("repair");
        let zip = game_zip(&root, "1.0.0");
        let install_with_manifest = || {
            let mut entries = None;
            install(&zip, &target, |_| {
                entries = Some(build_entries(&target, &no_cancel).map_err(|_| "Prüfliste".to_string())?);
                Ok(())
            })
            .unwrap();
            FileManifest::new("1.0.0", "x", entries.unwrap())
        };
        let check = |manifest: &FileManifest| verify("nebelburg", &target, manifest, &no_cancel, &|_| {}).unwrap();

        let manifest = install_with_manifest();
        assert_eq!(manifest.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["Nebelburg/Nebelburg.exe", "Nebelburg/data/level.bin"]);
        assert_eq!(check(&manifest).status, VerifyStatus::Ok);

        fs::remove_file(target.join("Nebelburg/data/level.bin")).unwrap();
        fs::write(target.join("Nebelburg/Nebelburg.exe"), b"exe-kaputt").unwrap();
        let report = check(&manifest);
        assert_eq!(report.status, VerifyStatus::Damaged);
        assert_eq!((report.missing, report.changed), (vec!["Nebelburg/data/level.bin".to_string()], vec!["Nebelburg/Nebelburg.exe".to_string()]));

        let repaired = install_with_manifest();
        assert_eq!(repaired, manifest, "dasselbe Paket ergibt dieselbe Prüfliste");
        assert_eq!(check(&repaired).status, VerifyStatus::Ok);
        assert_v1_intact(&target);
        no_leftovers(&target);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn single_exe_asset_is_installed() {
        let (root, target) = sandbox("single");
        let exe_src = root.join("MeinSpiel.exe");
        fs::write(&exe_src, b"standalone").unwrap();
        let exe = install(&exe_src, &target, |_| Ok(())).unwrap();
        assert_eq!(exe, target.join("MeinSpiel.exe"));
        assert!(
            exe_src.exists(),
            "Quelldatei bleibt; der Aufrufer räumt den Download auf"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tarball_is_installed() {
        let (root, target) = sandbox("tar");
        let tar_path = root.join("game-1.0.0-linux-x64.tar.gz");
        {
            let enc = flate2::write::GzEncoder::new(
                File::create(&tar_path).unwrap(),
                flate2::Compression::default(),
            );
            let mut builder = tar::Builder::new(enc);
            let mut header = tar::Header::new_gnu();
            header.set_size(8);
            header.set_mode(0o755);
            header.set_cksum();
            builder
                .append_data(
                    &mut header,
                    "Nebelburg/nebelburg.AppImage",
                    b"fake-bin".as_slice(),
                )
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let exe = install(&tar_path, &target, |_| Ok(())).unwrap();
        assert_eq!(fs::read_to_string(exe).unwrap(), "fake-bin");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn nonexistent_install_parent_is_created_for_custom_folders() {
        let root = temp_dir("custom");
        let target = root.join("Spiele").join("nebelburg");
        let zip = game_zip(&root, "1.0.0");
        install(&zip, &target, |_| Ok(())).unwrap();
        assert!(target.join("Nebelburg/Nebelburg.exe").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn io_messages_are_understandable() {
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert!(io_message("Schreiben fehlgeschlagen", &full).contains("Speicherplatz"));
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(io_message("x", &denied).contains("gesperrt"));
    }

    #[test]
    fn verify_file_checks_size_and_sha256() {
        let dir = temp_dir("verify");
        let file = dir.join("game.zip");
        fs::write(&file, b"abc").unwrap();
        // SHA-256("abc")
        let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify_file(&file, 3, Some(sha)).is_ok());
        assert!(
            verify_file(&file, 0, None).is_ok(),
            "ohne Angaben keine Prüfung"
        );
        assert!(
            verify_file(&file, 4, Some(sha))
                .unwrap_err()
                .contains("unvollständig")
        );
        let wrong = "0".repeat(64);
        assert!(
            verify_file(&file, 3, Some(&wrong))
                .unwrap_err()
                .contains("Prüfsumme")
        );
        assert!(
            verify_file(&file, 3, Some(&sha.to_uppercase())).is_ok(),
            "Groß-/Kleinschreibung egal"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    // ---------------------------------------------------------------- Download (gegen einen lokalen Testserver)

    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering},
    };

    /// Kleiner HTTP-Server für Tests: liefert `data`, versteht `Range` (abschaltbar) und kann langsam senden.
    struct TestServer {
        url: String,
        requests: Arc<AtomicUsize>,
        ranges: Arc<Mutex<Vec<Option<u64>>>>,
    }

    fn serve(data: Vec<u8>, honor_range: bool, slow: bool) -> TestServer {
        use std::io::{BufRead as _, BufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/spiel.zip", listener.local_addr().unwrap());
        let requests = Arc::new(AtomicUsize::new(0));
        let ranges = Arc::new(Mutex::new(Vec::new()));
        let (req_count, seen) = (requests.clone(), ranges.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let data = data.clone();
                let (req_count, seen) = (req_count.clone(), seen.clone());
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut range = None;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                        if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            range = value.trim().trim_end_matches('-').parse::<u64>().ok();
                        }
                    }
                    req_count.fetch_add(1, Ordering::SeqCst);
                    seen.lock().unwrap().push(range);
                    let start = if honor_range { range.unwrap_or(0) as usize } else { 0 };
                    let body = &data[start.min(data.len())..];
                    let head = if honor_range && range.is_some() {
                        format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                            body.len(),
                            data.len().saturating_sub(1),
                            data.len()
                        )
                    } else {
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())
                    };
                    if stream.write_all(head.as_bytes()).is_err() {
                        return;
                    }
                    for piece in body.chunks(8 * 1024) {
                        if stream.write_all(piece).is_err() {
                            return; // Client hat aufgelegt (Pause/Abbruch).
                        }
                        if slow {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                    }
                });
            }
        });
        TestServer { url, requests, ranges }
    }

    /// Attrappe der Download-Verwaltung: merkt sich den Fortschritt und kann an einer Stelle ein Signal setzen.
    struct TestHooks {
        signal: AtomicU8,
        limit: AtomicU64,
        downloaded: AtomicU64,
        /// Ab dieser Bytezahl wird `then` gesetzt (0 = nie).
        at: u64,
        then: Signal,
        phases: Mutex<Vec<Phase>>,
    }

    impl TestHooks {
        fn new() -> Self {
            Self::stopping_at(0, Signal::Run)
        }
        fn stopping_at(at: u64, then: Signal) -> Self {
            Self {
                signal: AtomicU8::new(Signal::Run as u8),
                limit: AtomicU64::new(0),
                downloaded: AtomicU64::new(0),
                at,
                then,
                phases: Mutex::new(Vec::new()),
            }
        }
    }

    impl Hooks for TestHooks {
        fn signal(&self) -> Signal {
            match self.signal.load(Ordering::SeqCst) {
                1 => Signal::Pause,
                2 => Signal::Cancel,
                3 => Signal::Requeue,
                _ => Signal::Run,
            }
        }
        fn limit_bps(&self) -> u64 {
            self.limit.load(Ordering::SeqCst)
        }
        fn phase(&self, phase: Phase) {
            self.phases.lock().unwrap().push(phase);
        }
        fn package(&self, _tag: &str, _total: Option<u64>) {}
        fn progress(&self, downloaded: u64, _total: Option<u64>) {
            self.downloaded.store(downloaded, Ordering::SeqCst);
            if self.at > 0 && downloaded >= self.at {
                self.signal.store(self.then as u8, Ordering::SeqCst);
            }
        }
    }

    fn payload(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 % 251) as u8).collect()
    }

    fn sha256_hex(data: &[u8]) -> String {
        use sha2::{Digest as _, Sha256};
        Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
    }

    fn asset_for(server: &TestServer, data: &[u8]) -> github::AssetInfo {
        github::AssetInfo {
            name: "spiel.zip".into(),
            size: data.len() as u64,
            url: server.url.clone(),
            sha256: Some(sha256_hex(data)),
        }
    }

    #[test]
    fn download_fetches_verifies_and_reports_progress() {
        let dir = temp_dir("dl-ok").join("downloads").join("spiel");
        let data = payload(300_000);
        let server = serve(data.clone(), true, false);
        let asset = asset_for(&server, &data);
        let hooks = TestHooks::new();
        let file = download(&hooks, &asset, "kennung", false, &dir).unwrap();
        assert_eq!(fs::read(&file).unwrap(), data);
        assert_eq!(hooks.downloaded.load(Ordering::SeqCst), data.len() as u64);
        assert_eq!(*hooks.phases.lock().unwrap(), [Phase::Downloading, Phase::Verifying]);
        assert_eq!(existing_bytes(&dir, &asset, "kennung"), data.len() as u64);

        // Die fertige Datei wird wiedererkannt (z. B. „Erneut versuchen“ nach „Spiel läuft“): kein zweiter Abruf.
        let again = download(&TestHooks::new(), &asset, "kennung", false, &dir).unwrap();
        assert_eq!(again, file);
        assert_eq!(server.requests.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn paused_download_keeps_its_part_and_resumes_with_a_range_request() {
        let dir = temp_dir("dl-pause").join("downloads").join("spiel");
        let data = payload(1_500_000);
        let server = serve(data.clone(), true, true);
        let asset = asset_for(&server, &data);

        let hooks = TestHooks::stopping_at(200_000, Signal::Pause);
        assert_eq!(download(&hooks, &asset, "kennung", false, &dir), Err(Stop::Paused));
        let partial = fs::metadata(dir.join("spiel.zip.part")).unwrap().len();
        assert!(partial >= 200_000 && partial < data.len() as u64, "{partial}");
        assert_eq!(partial_progress(&dir), Some((partial, data.len() as u64)));
        assert_eq!(existing_bytes(&dir, &asset, "kennung"), partial);
        assert_eq!(existing_bytes(&dir, &asset, "andere-datei"), 0);

        // Fortsetzen: nur der Rest wird angefordert, das Ergebnis ist bitgleich.
        let file = download(&TestHooks::new(), &asset, "kennung", false, &dir).unwrap();
        assert_eq!(fs::read(&file).unwrap(), data);
        assert_eq!(*server.ranges.lock().unwrap(), [None, Some(partial)]);
    }

    #[test]
    fn cancelled_and_requeued_downloads_stop_with_the_matching_reason() {
        let data = payload(1_500_000);
        let server = serve(data.clone(), true, true);
        let asset = asset_for(&server, &data);
        for (signal, expected) in [(Signal::Cancel, Stop::Cancelled), (Signal::Requeue, Stop::Requeued)] {
            let dir = temp_dir("dl-stop").join("downloads").join("spiel");
            let hooks = TestHooks::stopping_at(100_000, signal);
            assert_eq!(download(&hooks, &asset, "kennung", false, &dir), Err(expected));
        }
    }

    #[test]
    fn server_without_range_support_restarts_the_download_cleanly() {
        let dir = temp_dir("dl-norange").join("downloads").join("spiel");
        let data = payload(1_200_000);
        let server = serve(data.clone(), false, true);
        let asset = asset_for(&server, &data);
        let hooks = TestHooks::stopping_at(200_000, Signal::Pause);
        assert_eq!(download(&hooks, &asset, "kennung", false, &dir), Err(Stop::Paused));
        // Der Server ignoriert `Range` und schickt alles neu: Die Datei darf nicht doppelt anfangen.
        let file = download(&TestHooks::new(), &asset, "kennung", false, &dir).unwrap();
        assert_eq!(fs::read(&file).unwrap(), data);
    }

    #[test]
    fn a_different_file_discards_the_old_partial_download() {
        let dir = temp_dir("dl-other").join("downloads").join("spiel");
        let old = payload(1_200_000);
        let server = serve(old.clone(), true, true);
        let hooks = TestHooks::stopping_at(200_000, Signal::Pause);
        assert_eq!(download(&hooks, &asset_for(&server, &old), "version-1", false, &dir), Err(Stop::Paused));

        let new: Vec<u8> = payload(400_000).into_iter().rev().collect();
        let server = serve(new.clone(), true, false);
        let file = download(&TestHooks::new(), &asset_for(&server, &new), "version-2", false, &dir).unwrap();
        assert_eq!(fs::read(&file).unwrap(), new);
        assert_eq!(*server.ranges.lock().unwrap(), [None], "die neue Version beginnt bei null");
    }

    #[test]
    fn corrupt_download_is_rejected_and_discarded() {
        let dir = temp_dir("dl-corrupt").join("downloads").join("spiel");
        let data = payload(100_000);
        let server = serve(data.clone(), true, false);
        let mut asset = asset_for(&server, &data);
        asset.sha256 = Some("0".repeat(64));
        let err = download(&TestHooks::new(), &asset, "kennung", false, &dir).unwrap_err();
        assert!(matches!(&err, Stop::Failed(m) if m.contains("SHA-256")), "{err:?}");
        assert!(!dir.exists(), "eine beschädigte Datei bleibt nicht liegen");
    }

    #[test]
    fn server_errors_and_unreachable_servers_fail_with_a_message() {
        let dir = temp_dir("dl-fail").join("downloads").join("spiel");
        // Port, auf dem niemand lauscht.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let asset = github::AssetInfo {
            name: "spiel.zip".into(),
            size: 10,
            url: format!("http://127.0.0.1:{port}/spiel.zip"),
            sha256: None,
        };
        let err = download(&TestHooks::new(), &asset, "kennung", false, &dir).unwrap_err();
        assert!(matches!(&err, Stop::Failed(m) if m.starts_with("Download nicht möglich")), "{err:?}");
    }

    #[test]
    fn bandwidth_limit_slows_the_download_down() {
        let dir = temp_dir("dl-limit").join("downloads").join("spiel");
        let data = payload(300_000);
        let server = serve(data.clone(), true, false);
        let asset = asset_for(&server, &data);
        let hooks = TestHooks::new();
        hooks.limit.store(200 * 1024, Ordering::SeqCst);
        let started = Instant::now();
        let file = download(&hooks, &asset, "kennung", false, &dir).unwrap();
        let took = started.elapsed();
        assert_eq!(fs::read(&file).unwrap(), data);
        // 300 KB bei 200 KB/s: rund 1,5 s (ohne Limit wären es Millisekunden).
        assert!(took >= Duration::from_millis(1000), "zu schnell: {took:?}");
        assert!(took < Duration::from_secs(8), "zu langsam: {took:?}");
    }

    #[test]
    fn partial_progress_of_an_empty_or_missing_folder_is_unknown() {
        let dir = temp_dir("dl-none");
        assert_eq!(partial_progress(&dir), None);
        assert_eq!(partial_progress(&dir.join("fehlt")), None);
    }

    #[test]
    fn unpacked_size_comes_from_the_zip_directory() {
        let root = temp_dir("unpacked");
        let zip = game_zip(&root, "1.0.0");
        let expected = ("exe-1.0.0".len() + "1.0.0".len()) as u64;
        assert_eq!(archive::unpacked_size(&zip, "spiel.zip"), Some(expected));
        assert_eq!(archive::unpacked_size(&zip, "spiel.tar.gz"), None, "nur ZIP kennt die Größe vorab");
        assert_eq!(archive::unpacked_size(&root.join("fehlt.zip"), "fehlt.zip"), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn download_dir_sits_next_to_games() {
        let games = Path::new("/data/app/games");
        assert_eq!(
            download_dir(games, "nebelburg"),
            Path::new("/data/app/downloads/nebelburg")
        );
    }

    #[test]
    fn test_is_nsis_installer() {
        assert!(is_nsis_installer(Path::new(
            "Ashen.Crown_0.22.2_x64-setup.exe"
        )));
        assert!(is_nsis_installer(Path::new("game-setup.exe")));
        assert!(is_nsis_installer(Path::new("game_setup.exe")));
        assert!(!is_nsis_installer(Path::new("game.exe")));
        assert!(!is_nsis_installer(Path::new(
            "ArchivDesVergessens-Launcher.exe"
        )));
        assert!(!is_nsis_installer(Path::new("setup.zip")));
    }
}
