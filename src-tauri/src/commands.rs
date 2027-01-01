//! Tauri-Commands und die Verknüpfung von Store, Tracker und Prozessüberwachung.

use std::{
    collections::HashMap,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use tauri::{AppHandle, Emitter, Manager, State};

use crate::{
    auth::{AuthService, AuthStatus},
    downloads::{DownloadItem, DownloadsState},
    game_session::{self, GameSessionState},
    github,
    model::*,
    process,
    settings::{GameStartAction, Settings, SettingsState},
    store::Store,
    timeutil,
    tracker::{FinishedSession, TickOutcome, Tracker},
};

/// Zustand, den alle Commands teilen.
pub struct AppState {
    pub store: Store,
    pub tracker: Tracker,
    /// Handles der gestarteten Spiele (PID -> Child). Solange der Handle gehalten wird,
    /// kann das Prozessende zuverlässig erkannt werden.
    pub children: HashMap<u32, Child>,
}

pub type SharedState = Arc<Mutex<AppState>>;

/// Kontoanmeldung (siehe `auth.rs`).
pub struct AuthState(pub Arc<AuthService>);

pub const EVENT_LIBRARY_CHANGED: &str = "library:changed";
pub const EVENT_TRACKING_CHANGED: &str = "tracking:changed";

/// Intervall, in dem geprüft wird, ob ein Spiel noch läuft (bestimmt den maximalen Messfehler am Sitzungsende).
pub const TICK_INTERVAL: Duration = Duration::from_secs(2);
/// Frühestens alle 15 s wird `last_seen` der laufenden Sitzung auf die Platte geschrieben.
pub const PERSIST_INTERVAL_MS: i64 = 15_000;

pub fn lock(state: &SharedState) -> MutexGuard<'_, AppState> {
    state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn tracking_payload(state: &AppState) -> Option<RunningSession> {
    state.tracker.active().map(|a| a.to_persisted())
}

/// Läuft der Prozess mit der PID noch? Bevorzugt über den gehaltenen Handle,
/// sonst (nach Launcher-Neustart) über die Prozessliste.
pub fn is_alive(children: &mut HashMap<u32, Child>, pid: u32, process_start: Option<u64>) -> bool {
    match children.get_mut(&pid) {
        Some(child) => child.try_wait().map(|status| status.is_none()).unwrap_or(false),
        None => match process::probe(pid, process_start) {
            process::ProcessState::Running => true,
            process::ProcessState::Exited => false,
            process::ProcessState::StaleReference => {
                eprintln!("[process] PID {pid} gehört nicht mehr dem gestarteten Spiel (PID wiederverwendet) – Sitzung wird beendet.");
                false
            }
        },
    }
}

fn reap_exited(children: &mut HashMap<u32, Child>) {
    children.retain(|_, child| child.try_wait().map(|status| status.is_none()).unwrap_or(false));
}

/// Verarbeitet das Ergebnis eines Tracker-Ticks (Sitzung abschließen + Events senden).
pub fn handle_outcome(app: &AppHandle, state: &SharedState, outcome: TickOutcome) {
    match outcome {
        TickOutcome::Finished(session) => finish_session(app, state, &session),
        TickOutcome::Running { .. } | TickOutcome::Idle => {}
    }
}

fn finish_session(app: &AppHandle, state: &SharedState, session: &FinishedSession) {
    {
        let mut st = lock(state);
        if let Err(err) = st.store.record_session(session) {
            eprintln!("[tracker] Sitzung konnte nicht eingetragen werden: {err}");
        }
        st.store.library.running = None;
        if let Err(err) = st.store.save() {
            eprintln!("[tracker] Speichern nach Sitzungsende fehlgeschlagen: {err}");
        }
    }
    let _ = app.emit(EVENT_TRACKING_CHANGED, Option::<RunningSession>::None);
    let _ = app.emit(EVENT_LIBRARY_CHANGED, ());
}

/// Führt einen einzelnen Überwachungs-Tick aus (nach Start und dann zyklisch).
pub fn run_tick(app: &AppHandle, state: &SharedState) {
    let now = timeutil::now_ms();
    let outcome = {
        let mut st = lock(state);
        let AppState { tracker, children, .. } = &mut *st;
        let outcome = tracker.tick(now, |pid, start| is_alive(children, pid, start));
        reap_exited(children);
        outcome
    };
    handle_outcome(app, state, outcome.clone());
    if let TickOutcome::Running { .. } = outcome {
        persist_running(state, now);
    }
}

/// Schreibt die laufende Sitzung (gedrosselt) in library.json.
pub fn persist_running(state: &SharedState, now: i64) {
    let mut st = lock(state);
    let Some(running) = tracking_payload(&st) else {
        return;
    };
    // Nur schreiben, wenn sich last_seen um mindestens das Intervall bewegt hat.
    let unchanged = st.store.library.running.as_ref().is_some_and(|r| r.last_seen == running.last_seen);
    if unchanged {
        return;
    }
    let elapsed_since_persist = match st.store.library.running.as_ref().and_then(|r| timeutil::parse_iso_ms(&r.last_seen)) {
        Some(prev) => now - prev,
        None => i64::MAX,
    };
    if elapsed_since_persist < PERSIST_INTERVAL_MS {
        return;
    }
    st.store.library.running = Some(running);
    if let Err(err) = st.store.save() {
        eprintln!("[tracker] Speichern der laufenden Sitzung fehlgeschlagen: {err}");
    }
}

/// Hintergrund-Thread, der die Spielzeit misst.
pub fn start_tracker_thread(app: AppHandle, state: SharedState) {
    std::thread::Builder::new()
        .name("playtime-tracker".into())
        .spawn(move || loop {
            std::thread::sleep(TICK_INTERVAL);
            run_tick(&app, &state);
        })
        .expect("tracker thread starts");
}

// ------------------------------------------------------------------ Commands

/// Stand der Kontoanmeldung; erneuert bei Bedarf das Zugriffstoken. Die Oberfläche zeigt erst danach etwas an.
#[tauri::command]
pub async fn auth_status(auth: State<'_, AuthState>) -> Result<AuthStatus, String> {
    let service = auth.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.status(timeutil::now_ms())).await.map_err(|e| e.to_string())
}

/// Öffnet die Anmeldung im Systembrowser und wartet auf die Rückkehr (höchstens 5 Minuten).
#[tauri::command]
pub async fn auth_login(app: AppHandle, auth: State<'_, AuthState>) -> Result<AuthStatus, String> {
    use tauri_plugin_opener::OpenerExt;
    let service = auth.0.clone();
    tauri::async_runtime::spawn_blocking(move || {
        service.login(|url| app.opener().open_url(url, None::<&str>).map_err(|e| format!("Der Browser konnte nicht geöffnet werden: {e}")), timeutil::now_ms)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn auth_cancel_login(auth: State<'_, AuthState>) {
    auth.0.cancel_login();
}

#[tauri::command]
pub async fn auth_logout(auth: State<'_, AuthState>) -> Result<(), String> {
    let service = auth.0.clone();
    tauri::async_runtime::spawn_blocking(move || service.logout()).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn list_games(state: State<'_, SharedState>) -> Vec<Game> {
    lock(state.inner()).store.library.games.clone()
}

#[tauri::command]
pub fn get_tracking(state: State<'_, SharedState>) -> Option<RunningSession> {
    tracking_payload(&lock(state.inner()))
}

#[tauri::command]
pub fn add_game(app: AppHandle, state: State<'_, SharedState>, input: GameInput) -> Result<Game, String> {
    let game = {
        let mut st = lock(state.inner());
        st.store.add_game(input, timeutil::now_ms())?
    };
    let _ = app.emit(EVENT_LIBRARY_CHANGED, ());
    Ok(game)
}

#[tauri::command]
pub fn update_game(app: AppHandle, state: State<'_, SharedState>, id: String, patch: GamePatch) -> Result<Game, String> {
    let game = {
        let mut st = lock(state.inner());
        st.store.update_game(&id, patch)?
    };
    let _ = app.emit(EVENT_LIBRARY_CHANGED, ());
    Ok(game)
}

#[tauri::command]
pub fn remove_game(app: AppHandle, state: State<'_, SharedState>, downloads: State<'_, DownloadsState>, id: String) -> Result<(), String> {
    if lock(state.inner()).tracker.active().is_some_and(|a| a.game_id == id) {
        return Err("Das Spiel läuft gerade und kann nicht entfernt werden. Beende es zuerst.".into());
    }
    // Ein wartender, pausierter oder gescheiterter Download wird mit entfernt; ein laufender muss erst abgebrochen werden.
    if !downloads.0.remove_idle(&id) {
        return Err("Das Spiel wird gerade heruntergeladen oder installiert. Brich den Download zuerst ab (Seite „Downloads“).".into());
    }
    {
        let mut st = lock(state.inner());
        if st.tracker.active().is_some_and(|a| a.game_id == id) {
            return Err("Das Spiel läuft gerade und kann nicht entfernt werden. Beende es zuerst.".into());
        }
        let removed = st.store.remove_game(&id).ok_or_else(|| format!("Unbekanntes Spiel: {id}"))?;
        st.tracker.cancel(&id);
        st.store.delete_cover_if_unused(removed.cover_path.as_deref());
        // Installationsordner von Repo-Spielen mit aufräumen.
        if removed.repo.is_some() {
            let recorded = removed.install.as_ref().and_then(|i| i.dir.as_deref());
            st.store.delete_install_dir(&id, recorded);
        }
    }
    let _ = app.emit(EVENT_TRACKING_CHANGED, tracking_payload(&lock(state.inner())));
    let _ = app.emit(EVENT_LIBRARY_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn launch_game(
    app: AppHandle,
    state: State<'_, SharedState>,
    auth: State<'_, AuthState>,
    sessions: State<'_, GameSessionState>,
    downloads: State<'_, DownloadsState>,
    id: String,
) -> Result<RunningSession, String> {
    // Während die neue Version eingespielt wird, werden die Spieldateien ausgetauscht.
    if downloads.0.is_installing(&id) {
        return Err("Das Spiel wird gerade aktualisiert. Es ist gleich wieder spielbar.".into());
    }
    // 1. Prüfen, ohne das Schloss lange zu halten (der nächste Schritt wartet auf das Netz).
    let (game, product_id) = {
        let st = lock(state.inner());
        if st.tracker.active().is_some() {
            return Err("Es wird bereits ein Spiel gespielt – schließe es zuerst.".into());
        }
        let game = st.store.game(&id).cloned().ok_or_else(|| format!("Unbekanntes Spiel: {id}"))?;
        if !std::path::Path::new(&game.exe_path).is_file() {
            return Err(format!("Programmdatei nicht gefunden: {}", game.exe_path));
        }
        let product_id = game.repo.as_ref().and_then(|r| game_session::product_for_repo(&r.owner, &r.name));
        (game, product_id)
    };

    // 2. Spiele des Kontosystems: Spiel-Token holen (oder Offline-Start prüfen). Ohne Anmeldung startet das Spiel nicht.
    let launch = match product_id {
        Some(product) => {
            let service = auth.0.clone();
            let memory = sessions.0.clone();
            let prepared = tauri::async_runtime::spawn_blocking(move || game_session::prepare(&*service, &memory, product, timeutil::now_ms()))
                .await
                .map_err(|e| e.to_string())??;
            Some(prepared)
        }
        None => None,
    };
    let env = launch.as_ref().map(game_session::GameLaunch::env).unwrap_or_default();

    // 3. Starten und Messung beginnen.
    let running = {
        let mut st = lock(state.inner());
        if st.tracker.active().is_some() {
            return Err("Es wird bereits ein Spiel gespielt – schließe es zuerst.".into());
        }
        let child = process::spawn_game_with_env(&game.exe_path, &game.args, &game.working_dir, &env)
            .map_err(|err| format!("Spiel konnte nicht gestartet werden: {err}"))?;
        let pid = child.id();
        st.children.insert(pid, child);
        let active = st
            .tracker
            .begin(id, pid, timeutil::now_ms())
            .map_err(|_| "Es wird bereits ein Spiel gespielt – schließe es zuerst.".to_string())?;
        let _ = active;
        st.tracker.set_process_start(process::process_start_time(pid));
        let running = tracking_payload(&st).expect("Sitzung wurde soeben begonnen");
        st.store.library.running = Some(running.clone());
        // Das Spiel läuft bereits. Ein Speicherfehler darf es nicht als „nicht gestartet“ melden;
        // die Sitzung wird im Speicher weiter gemessen und beim nächsten erfolgreichen Speichern persistiert.
        if let Err(err) = st.store.save() {
            eprintln!("[tracker] Sitzung konnte nicht gespeichert werden (Messung läuft weiter): {err}");
        }
        running
    };
    let _ = app.emit(EVENT_TRACKING_CHANGED, Some(running.clone()));
    apply_game_start_action(&app);
    Ok(running)
}

/// Bittet ein laufendes Spiel kontrolliert, sich zu beenden (kein hartes Beenden).
#[tauri::command]
pub fn stop_game(state: State<'_, SharedState>, id: String) -> Result<(), String> {
    let (pid, start) = {
        let st = lock(state.inner());
        let active = st.tracker.active().filter(|a| a.game_id == id).ok_or("Dieses Spiel läuft nicht.")?;
        (active.pid, active.process_start)
    };
    process::request_close(pid, start)
}

/// Räumt das Launcher-Fenster beiseite, wenn ein Spiel startet (je nach Einstellung).
fn apply_game_start_action(app: &AppHandle) {
    let action = app.state::<SettingsState>().get().on_game_start;
    let Some(window) = app.get_webview_window("main") else { return };
    match action {
        GameStartAction::Keep => {}
        GameStartAction::Minimize => {
            let _ = window.minimize();
        }
        GameStartAction::Tray => {
            let _ = window.hide();
        }
    }
}

#[tauri::command]
pub fn get_settings(state: State<'_, SettingsState>) -> Settings {
    state.get()
}

#[tauri::command]
pub fn set_settings(state: State<'_, SettingsState>, downloads: State<'_, DownloadsState>, mut settings: Settings) -> Result<Settings, String> {
    settings.install_dir = crate::settings::validate_install_dir(settings.install_dir.as_deref())?;
    if settings.download_limit_kbps > crate::settings::MAX_DOWNLOAD_LIMIT_KBPS {
        return Err("Das Download-Limit ist zu groß (höchstens 1 GB/s). Für volle Geschwindigkeit wähle „Unbegrenzt“.".into());
    }
    let mut store = state.0.lock().unwrap_or_else(|e| e.into_inner());
    store
        .set(settings)
        .map_err(|err| format!("Einstellungen konnten nicht gespeichert werden: {err}"))?;
    let saved = store.get();
    // Gilt sofort, auch für den gerade laufenden Download.
    downloads.0.set_limit_kbps(saved.download_limit_kbps);
    Ok(saved)
}

/// Ob der Launcher mit dem Betriebssystem startet (Zustand liegt beim Betriebssystem, nicht in settings.json).
#[tauri::command]
pub fn get_autostart(app: AppHandle) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().map_err(|err| err.to_string())
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    let result = if enabled { manager.enable() } else { manager.disable() };
    result.map_err(|err| format!("Autostart konnte nicht geändert werden: {err}"))?;
    manager.is_enabled().map_err(|err| err.to_string())
}

#[tauri::command]
pub fn import_cover(state: State<'_, SharedState>, path: String) -> Result<String, String> {
    lock(state.inner()).store.import_cover(&path)
}

/// Führt einen blockierenden Netzwerkaufruf außerhalb des Hauptthreads aus. Synchrone Commands laufen auf dem
/// Hauptthread; ein langsamer Server würde sonst das Fenster einfrieren.
async fn off_main_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn import_cover_from_url(state: State<'_, SharedState>, url: String) -> Result<String, String> {
    // Netzwerk außerhalb der Sperre: ein langsamer Server darf die Spielzeit-Messung nicht blockieren.
    let (bytes, _ext) = off_main_thread(move || crate::netguard::fetch_image(&url, crate::netguard::GuardPolicy::STRICT)).await??;
    lock(state.inner()).store.import_cover_bytes(&bytes)
}

#[tauri::command]
pub async fn get_catalog() -> Result<Vec<crate::catalog::CatalogEntry>, String> {
    off_main_thread(crate::catalog::fetch_catalog).await
}

/// Neuestes Release eines Repos samt OS-passendem Asset (mit 10-Minuten-Cache).
/// Für die Update-Prüfung im UI: `info.tag` mit `game.install.tag` vergleichen.
#[tauri::command]
pub async fn fetch_latest_release(
    auth: State<'_, AuthState>,
    owner: String,
    name: String,
    asset_pattern: Option<String>,
) -> Result<github::ReleaseInfo, String> {
    let service = auth.0.clone();
    off_main_thread(move || {
        let (owner, name) = (owner.trim(), name.trim());
        // Spiele des Kontosystems: Version von der Website. Hat sie (noch) kein Release, gilt das GitHub-Release.
        if let Some(product) = game_session::product_for_repo(owner, name) {
            match crate::server_source::latest(&service, product, timeutil::now_ms()) {
                Ok(info) => return Ok(info),
                Err(crate::auth::GameSourceError::NoRelease) => {}
                Err(err) => return Err(err.to_string()),
            }
        }
        github::fetch_latest(owner, name, asset_pattern.as_deref().map(str::trim), true)
    })
    .await?
}

/// Stellt Download + Installation des neuesten Releases in die Warteschlange. Kehrt sofort zurück;
/// Fortschritt kommt als `downloads:changed`, das Ergebnis als `install:finished`. Ein pausierter oder
/// gescheiterter Download desselben Spiels wird fortgesetzt.
#[tauri::command]
pub fn install_game(state: State<'_, SharedState>, downloads: State<'_, DownloadsState>, id: String) -> Result<(), String> {
    let is_update = {
        let st = lock(state.inner());
        let game = st.store.game(&id).ok_or_else(|| format!("Unbekanntes Spiel: {id}"))?;
        let Some(repo) = &game.repo else {
            return Err("Dieses Spiel ist mit keinem GitHub-Repo verknüpft.".into());
        };
        repo.validate()?;
        if st.tracker.active().is_some_and(|a| a.game_id == id) {
            return Err("Das Spiel läuft gerade und kann deshalb nicht installiert/aktualisiert werden.".into());
        }
        game.install.is_some()
    };
    downloads.0.enqueue(&id, is_update)
}

/// Aktueller Stand der Download-Liste (danach per `downloads:changed`).
#[tauri::command]
pub fn get_downloads(downloads: State<'_, DownloadsState>) -> Vec<DownloadItem> {
    downloads.0.snapshot()
}

#[tauri::command]
pub fn pause_download(downloads: State<'_, DownloadsState>, id: String) -> Result<(), String> {
    downloads.0.pause(&id)
}

#[tauri::command]
pub fn resume_download(downloads: State<'_, DownloadsState>, id: String) -> Result<(), String> {
    downloads.0.resume(&id)
}

/// Bricht einen Download ab und verwirft das bisher Geladene.
#[tauri::command]
pub fn cancel_download(downloads: State<'_, DownloadsState>, id: String) -> Result<(), String> {
    downloads.0.cancel(&id)
}

/// Zieht einen Download an die Spitze der Warteschlange; der laufende reiht sich dahinter wieder ein.
#[tauri::command]
pub fn prioritize_download(downloads: State<'_, DownloadsState>, id: String) -> Result<(), String> {
    downloads.0.prioritize(&id)
}

/// Freier Speicherplatz dort, wo neue Spiele installiert werden.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallSpace {
    pub path: String,
    /// `null`, wenn sich der freie Platz nicht ermitteln lässt.
    pub free_bytes: Option<u64>,
}

#[tauri::command]
pub fn get_install_space(state: State<'_, SharedState>, settings: State<'_, SettingsState>) -> InstallSpace {
    let root = match settings.get().install_dir {
        Some(custom) => std::path::PathBuf::from(custom),
        None => lock(state.inner()).store.games_dir.clone(),
    };
    InstallSpace { free_bytes: crate::diskspace::free_bytes(&root), path: root.to_string_lossy().to_string() }
}

/// Öffnet den Installationsordner des Spiels im Datei-Explorer.
#[tauri::command]
pub fn open_game_folder(state: State<'_, SharedState>, id: String) -> Result<(), String> {
    let game = lock(state.inner())
        .store
        .game(&id)
        .cloned()
        .ok_or_else(|| format!("Unbekanntes Spiel: {id}"))?;
    let folder = if game.working_dir.trim().is_empty() {
        std::path::Path::new(&game.exe_path)
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| std::path::PathBuf::from("."))
    } else {
        std::path::PathBuf::from(game.working_dir.trim())
    };
    if !folder.is_dir() {
        return Err(format!("Ordner nicht gefunden: {}", folder.display()));
    }
    #[cfg(windows)]
    let result = Command::new("explorer").arg(&folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    #[cfg(not(windows))]
    let result = Command::new("xdg-open").arg(&folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    result.map(|_| ()).map_err(|err| format!("Ordner konnte nicht geöffnet werden: {err}"))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn spawned_process_is_tracked_until_it_exits() {
        // Kurzlebiges, deterministisches Testspiel: cmd wartet ~3 s.
        let child = process::spawn_game(r"C:\Windows\System32\cmd.exe", "/c ping -n 3 127.0.0.1 > NUL", r"C:\Windows").expect("cmd starts");
        let pid = child.id();
        let mut children = HashMap::from([(pid, child)]);
        assert!(is_alive(&mut children, pid, None), "process should be alive right after spawn");
        assert!(process::pid_alive(pid), "pid should be visible in process list");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while is_alive(&mut children, pid, None) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        assert!(!is_alive(&mut children, pid, None), "process should have exited");

        // Ohne Handle (nach Launcher-Neustart) muss die PID ebenfalls als beendet gelten.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while process::pid_alive(pid) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        assert!(!process::pid_alive(pid), "exited pid must not be reported alive");
    }
}
