//! Download-Verwaltung: Warteschlange, Pause/Fortsetzen, Abbrechen, Geschwindigkeit und Bandbreitenlimit.
//!
//! Es läuft immer genau ein Download (wie bei Steam); weitere warten in der Reihenfolge der Liste. Ein
//! eigener Arbeits-Thread holt sich den nächsten wartenden Eintrag und führt ihn über [`Backend::run`]
//! aus (`install::run_install`). Die Oberfläche bekommt den vollständigen Stand als
//! `downloads:changed`-Event; der Fortschritt hängt damit an jedem Spiel einzeln.
//!
//! Der Wunsch des Nutzers (Pause, Abbrechen, Vorziehen) wird dem laufenden Download über ein Signal
//! mitgeteilt, das dieser zwischen zwei Datenblöcken prüft. Angefangene Downloads (`.part`) bleiben bei
//! Pause erhalten und werden per HTTP-Range fortgesetzt. Die Liste übersteht einen Neustart des Launchers
//! (`downloads.json`); wiederhergestellte Einträge sind pausiert und laden erst auf Knopfdruck weiter.
//!
//! Automatische Updates (`is_auto`) nutzen dieselbe Warteschlange. Sie unterscheiden sich nur an zwei Stellen:
//! Läuft das Spiel, wenn die neue Version eingespielt werden soll, scheitert der Eintrag nicht, sondern wartet
//! (`waits_for_game`); und pausiert der Nutzer ihn selbst, gilt er fortan als von Hand gesteuert. Ein pausierter
//! Eintrag mit `is_auto` ist damit immer einer, den die Oberfläche von selbst fortsetzen darf (nach einem
//! Neustart des Launchers oder sobald das Spiel beendet ist).

use std::{
    collections::VecDeque,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

pub const EVENT_DOWNLOADS_CHANGED: &str = "downloads:changed";

/// Wie oft der Fortschritt höchstens an die Oberfläche gemeldet wird.
const EMIT_INTERVAL: Duration = Duration::from_millis(250);
/// Zeitfenster für die angezeigte Geschwindigkeit (geglättet, damit die Zahl nicht springt).
const SPEED_WINDOW: Duration = Duration::from_secs(5);

// ------------------------------------------------------------------ Schnittstelle zum Download

/// Was der Nutzer vom laufenden Download möchte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Signal {
    Run = 0,
    Pause = 1,
    Cancel = 2,
    /// Zurück in die Warteschlange (ein anderer Download wurde vorgezogen).
    Requeue = 3,
}

impl Signal {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Pause,
            2 => Self::Cancel,
            3 => Self::Requeue,
            _ => Self::Run,
        }
    }
}

/// Warum ein Download/eine Installation vorzeitig endet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    Paused,
    Cancelled,
    Requeued,
    Failed(String),
    /// Das Spiel läuft gerade; der fertige Download kann erst eingespielt werden, wenn es beendet ist.
    /// Ein automatisches Update wartet dann, ein von Hand gestartetes scheitert mit dieser Meldung.
    GameRunning(String),
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<&str> for Stop {
    fn from(message: &str) -> Self {
        Self::Failed(message.to_string())
    }
}

/// Abschnitt, in dem sich der laufende Eintrag befindet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Preparing,
    Downloading,
    Verifying,
    Installing,
}

/// Rückkanal vom Download zur Verwaltung.
pub trait Hooks {
    fn signal(&self) -> Signal;
    /// Bandbreitenlimit in Bytes pro Sekunde; 0 = unbegrenzt. Wird laufend neu gelesen.
    fn limit_bps(&self) -> u64;
    fn phase(&self, phase: Phase);
    /// Version und Gesamtgröße stehen fest.
    fn package(&self, tag: &str, total: Option<u64>);
    fn progress(&self, downloaded: u64, total: Option<u64>);
}

/// Bricht ab, wenn der Nutzer pausiert, abgebrochen oder einen anderen Download vorgezogen hat.
pub fn checkpoint(hooks: &dyn Hooks) -> Result<(), Stop> {
    match hooks.signal() {
        Signal::Run => Ok(()),
        Signal::Pause => Err(Stop::Paused),
        Signal::Cancel => Err(Stop::Cancelled),
        Signal::Requeue => Err(Stop::Requeued),
    }
}

// ------------------------------------------------------------------ Bandbreitenlimit

/// Drosselt auf eine Zielrate: Nach jedem Datenblock sagt [`RateLimiter::delay`], wie lange zu warten ist.
#[derive(Debug)]
pub struct RateLimiter {
    window_start: Instant,
    window_bytes: u64,
    limit: u64,
}

impl RateLimiter {
    /// Längste Einzelpause; danach wird neu gerechnet (und das Signal des Nutzers geprüft).
    pub const MAX_DELAY: Duration = Duration::from_millis(200);

    pub fn new(now: Instant) -> Self {
        Self { window_start: now, window_bytes: 0, limit: 0 }
    }

    /// Verbucht `bytes` und liefert die nötige Wartezeit bei `limit` Bytes/s (0 = unbegrenzt).
    pub fn delay(&mut self, now: Instant, bytes: u64, limit: u64) -> Duration {
        if limit == 0 {
            self.limit = 0;
            return Duration::ZERO;
        }
        let elapsed = now.saturating_duration_since(self.window_start);
        let expected = Duration::from_secs_f64(self.window_bytes as f64 / limit as f64);
        // Neues Fenster bei geändertem Limit, nach einer Flaute (kein Aufholen mit voller Leitung) und regelmäßig.
        if self.limit != limit || elapsed > expected + Duration::from_secs(1) || elapsed > Duration::from_secs(10) {
            self.limit = limit;
            self.window_start = now;
            self.window_bytes = 0;
        }
        self.window_bytes += bytes;
        let elapsed = now.saturating_duration_since(self.window_start);
        let expected = Duration::from_secs_f64(self.window_bytes as f64 / limit as f64);
        expected.saturating_sub(elapsed)
    }
}

// ------------------------------------------------------------------ Datenmodell

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    Queued,
    Preparing,
    Downloading,
    Paused,
    Verifying,
    Installing,
    Failed,
}

/// Ein Eintrag der Download-Liste, wie ihn die Oberfläche sieht.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub game_id: String,
    pub state: DownloadState,
    pub downloaded: u64,
    /// Gesamtgröße; `null`, solange unbekannt.
    pub total: Option<u64>,
    /// Geglättete Geschwindigkeit in Bytes pro Sekunde (0 außerhalb des Downloads).
    pub speed_bps: u64,
    /// Geschätzte Restzeit in Sekunden; `null`, wenn nicht schätzbar.
    pub eta_seconds: Option<u64>,
    /// Version, die geladen wird (sobald bekannt).
    pub tag: Option<String>,
    /// Fehlermeldung bei `failed`.
    pub error: Option<String>,
    /// Aktualisierung eines installierten Spiels (sonst Erstinstallation).
    pub is_update: bool,
    /// Reparatur: Die installierte Fassung wird neu geladen und ersetzt (nach „Dateien prüfen“).
    pub is_repair: bool,
    /// Automatisches Update: vom Launcher gestartet, nicht vom Nutzer. Endet, sobald der Nutzer selbst pausiert.
    pub is_auto: bool,
    /// Das automatische Update ist geladen und wartet nur noch darauf, dass das Spiel beendet wird.
    pub waits_for_game: bool,
}

/// Ergebnis einer Installation (Erfolg oder Fehler mit Meldung), als `install:finished`-Event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallFinished {
    pub game_id: String,
    pub error: Option<String>,
    pub tag: Option<String>,
}

/// Was von einem Eintrag in `downloads.json` steht.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Persisted {
    game_id: String,
    #[serde(default)]
    is_update: bool,
    #[serde(default)]
    is_repair: bool,
    #[serde(default)]
    is_auto: bool,
    #[serde(default)]
    tag: Option<String>,
    #[serde(default)]
    downloaded: u64,
    #[serde(default)]
    total: Option<u64>,
}

struct Entry {
    item: DownloadItem,
    signal: Arc<AtomicU8>,
    samples: VecDeque<(Instant, u64)>,
}

impl Entry {
    fn new(game_id: String, state: DownloadState, is_update: bool) -> Self {
        Self {
            item: DownloadItem {
                game_id,
                state,
                downloaded: 0,
                total: None,
                speed_bps: 0,
                eta_seconds: None,
                tag: None,
                error: None,
                is_update,
                is_repair: false,
                is_auto: false,
                waits_for_game: false,
            },
            signal: Arc::new(AtomicU8::new(Signal::Run as u8)),
            samples: VecDeque::new(),
        }
    }

    fn intent(&self) -> Signal {
        Signal::from_u8(self.signal.load(Ordering::SeqCst))
    }

    fn set_intent(&self, signal: Signal) {
        self.signal.store(signal as u8, Ordering::SeqCst);
    }

    fn idle(&mut self) {
        self.item.speed_bps = 0;
        self.item.eta_seconds = None;
        self.samples.clear();
    }
}

struct Inner {
    entries: Vec<Entry>,
    worker_running: bool,
    /// Spiel, das der Arbeits-Thread gerade bearbeitet, und dessen tatsächlicher Abschnitt.
    running: Option<(String, Phase)>,
    last_emit: Instant,
}

impl Inner {
    fn entry(&mut self, game_id: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.item.game_id == game_id)
    }

    fn is_running(&self, game_id: &str) -> bool {
        self.running.as_ref().is_some_and(|(id, _)| id == game_id)
    }

    fn snapshot(&self) -> Vec<DownloadItem> {
        self.entries.iter().map(|e| e.item.clone()).collect()
    }
}

/// Führt Download und Installation eines Spiels aus; liefert die installierte Version.
pub type RunFn = dyn Fn(&str, &dyn Hooks) -> Result<String, Stop> + Send + Sync;

/// Was die Verwaltung von außen braucht (im Launcher: Installation, Events; in Tests: Attrappen).
pub struct Backend {
    pub run: Box<RunFn>,
    /// Die Liste hat sich geändert.
    pub changed: Box<dyn Fn(Vec<DownloadItem>) + Send + Sync>,
    /// Eine Installation ist fertig oder gescheitert.
    pub finished: Box<dyn Fn(InstallFinished) + Send + Sync>,
}

pub struct DownloadManager {
    inner: Mutex<Inner>,
    /// `downloads.json`.
    file: PathBuf,
    /// `<daten>/downloads/`; darunter liegt je Spiel ein Ordner mit dem angefangenen Download.
    downloads_root: PathBuf,
    /// Bandbreitenlimit in Bytes/s (0 = unbegrenzt).
    limit_bps: AtomicU64,
    backend: OnceLock<Backend>,
}

/// Von Tauri verwalteter Zustand.
pub struct DownloadsState(pub Arc<DownloadManager>);

impl DownloadManager {
    /// Lädt die gespeicherte Liste. `keep` entscheidet je Spiel-ID, ob der Eintrag noch gilt (Spiel noch in der
    /// Bibliothek); `progress` liefert den Stand eines angefangenen Downloads von der Platte.
    pub fn open(
        data_dir: &Path,
        keep: impl Fn(&str) -> bool,
        progress: impl Fn(&Path) -> Option<(u64, u64)>,
    ) -> Arc<Self> {
        let file = data_dir.join("downloads.json");
        let downloads_root = data_dir.join("downloads");
        let persisted: Vec<Persisted> = fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut entries: Vec<Entry> = Vec::new();
        for p in persisted {
            if !keep(&p.game_id) || entries.iter().any(|e| e.item.game_id == p.game_id) {
                continue;
            }
            // Nach einem Neustart lädt nichts von selbst weiter: Der Nutzer setzt bewusst fort.
            let mut entry = Entry::new(p.game_id.clone(), DownloadState::Paused, p.is_update);
            entry.item.is_repair = p.is_repair;
            // Ein unterbrochenes automatisches Update bleibt eines: Die Oberfläche setzt es von selbst fort.
            entry.item.is_auto = p.is_auto;
            entry.item.tag = p.tag;
            match progress(&downloads_root.join(&p.game_id)) {
                Some((downloaded, total)) => {
                    entry.item.downloaded = downloaded;
                    entry.item.total = (total > 0).then_some(total);
                }
                None => {
                    // Kein angefangener Download mehr auf der Platte: Es beginnt von vorn.
                    entry.item.downloaded = 0;
                    entry.item.total = p.total;
                }
            }
            entries.push(entry);
        }
        Arc::new(Self {
            inner: Mutex::new(Inner { entries, worker_running: false, running: None, last_emit: Instant::now() }),
            file,
            downloads_root,
            limit_bps: AtomicU64::new(0),
            backend: OnceLock::new(),
        })
    }

    /// Verbindet die Verwaltung mit Installation und Events. Vorher startet kein Download.
    pub fn start(self: &Arc<Self>, backend: Backend) {
        let _ = self.backend.set(backend);
        self.kick();
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_limit_kbps(&self, kbps: u32) {
        self.limit_bps.store(u64::from(kbps) * 1024, Ordering::SeqCst);
    }

    pub fn snapshot(&self) -> Vec<DownloadItem> {
        self.lock().snapshot()
    }

    #[cfg(test)]
    pub fn state_of(&self, game_id: &str) -> Option<DownloadState> {
        self.lock().entries.iter().find(|e| e.item.game_id == game_id).map(|e| e.item.state)
    }

    /// Wird das Spiel gerade geprüft oder installiert (Dateien im Spielordner werden gleich ersetzt)?
    pub fn is_installing(&self, game_id: &str) -> bool {
        self.lock().running.as_ref().is_some_and(|(id, phase)| id == game_id && matches!(phase, Phase::Verifying | Phase::Installing))
    }

    fn download_dir(&self, game_id: &str) -> PathBuf {
        self.downloads_root.join(game_id)
    }

    /// Schreibt die Liste und meldet sie der Oberfläche.
    fn publish(&self, guard: MutexGuard<'_, Inner>) {
        let mut guard = guard;
        guard.last_emit = Instant::now();
        let snapshot = guard.snapshot();
        let persisted: Vec<Persisted> = guard
            .entries
            .iter()
            .map(|e| Persisted {
                game_id: e.item.game_id.clone(),
                is_update: e.item.is_update,
                is_repair: e.item.is_repair,
                is_auto: e.item.is_auto,
                tag: e.item.tag.clone(),
                downloaded: e.item.downloaded,
                total: e.item.total,
            })
            .collect();
        drop(guard);
        match serde_json::to_vec_pretty(&persisted) {
            Ok(json) => {
                if let Err(err) = crate::fsutil::write_atomic(&self.file, &json) {
                    eprintln!("[downloads] Liste konnte nicht gespeichert werden: {err}");
                }
            }
            Err(err) => eprintln!("[downloads] Liste konnte nicht gespeichert werden: {err}"),
        }
        if let Some(backend) = self.backend.get() {
            (backend.changed)(snapshot);
        }
    }

    // -------------------------------------------------------------- Aktionen des Nutzers

    /// Stellt ein Spiel in die Warteschlange. Ein pausierter oder gescheiterter Eintrag wird fortgesetzt.
    pub fn enqueue(self: &Arc<Self>, game_id: &str, is_update: bool) -> Result<(), String> {
        self.enqueue_as(game_id, is_update, false, false)
    }

    /// Stellt ein automatisches Update in die Warteschlange. Anders als [`Self::enqueue`] rührt es einen
    /// vorhandenen Eintrag nie an: Was der Nutzer pausiert hat oder was gescheitert ist, bleibt, wie es ist.
    pub fn enqueue_auto(self: &Arc<Self>, game_id: &str) -> Result<(), String> {
        self.enqueue_as(game_id, true, false, true)
    }

    /// Stellt die Reparatur eines installierten Spiels in die Warteschlange (lädt das Paket neu und ersetzt die
    /// Installation). Ein pausierter oder gescheiterter Eintrag wird fortgesetzt und gilt fortan als Reparatur.
    pub fn enqueue_repair(self: &Arc<Self>, game_id: &str) -> Result<(), String> {
        self.enqueue_as(game_id, true, true, false)
    }

    fn enqueue_as(self: &Arc<Self>, game_id: &str, is_update: bool, is_repair: bool, is_auto: bool) -> Result<(), String> {
        let mut guard = self.lock();
        let running = guard.is_running(game_id);
        match guard.entry(game_id) {
            Some(_) if is_auto => return Err("Für dieses Spiel steht bereits ein Download in der Liste.".into()),
            Some(entry) => match entry.item.state {
                DownloadState::Paused | DownloadState::Failed => {
                    entry.item.is_repair |= is_repair;
                    drop(guard);
                    return self.resume(game_id);
                }
                _ if running => return Err("Dieses Spiel wird bereits heruntergeladen.".into()),
                _ => return Err("Dieses Spiel steht bereits in der Download-Warteschlange.".into()),
            },
            None => {
                let mut entry = Entry::new(game_id.to_string(), DownloadState::Queued, is_update);
                entry.item.is_repair = is_repair;
                entry.item.is_auto = is_auto;
                guard.entries.push(entry);
            }
        }
        self.publish(guard);
        self.kick();
        Ok(())
    }

    /// Pausiert einen Eintrag. Der angefangene Download bleibt erhalten.
    pub fn pause(self: &Arc<Self>, game_id: &str) -> Result<(), String> {
        let mut guard = self.lock();
        let running_phase = guard.running.as_ref().filter(|(id, _)| id == game_id).map(|(_, phase)| *phase);
        let entry = guard.entry(game_id).ok_or("Dieser Download ist nicht mehr in der Liste.")?;
        match running_phase {
            Some(Phase::Verifying | Phase::Installing) => {
                return Err("Der Download ist bereits fertig und wird gerade installiert – das lässt sich nicht pausieren.".into());
            }
            Some(_) => {
                entry.set_intent(Signal::Pause);
                entry.item.state = DownloadState::Paused;
                entry.idle();
            }
            None => match entry.item.state {
                DownloadState::Queued => entry.item.state = DownloadState::Paused,
                _ => return Ok(()),
            },
        }
        // Der Nutzer hat selbst pausiert: Ab jetzt entscheidet er, wann es weitergeht – auch nach einem Neustart.
        entry.item.is_auto = false;
        self.publish(guard);
        Ok(())
    }

    /// Setzt einen pausierten oder gescheiterten Eintrag fort (er reiht sich wieder ein).
    pub fn resume(self: &Arc<Self>, game_id: &str) -> Result<(), String> {
        let mut guard = self.lock();
        let running = guard.is_running(game_id);
        let entry = guard.entry(game_id).ok_or("Dieser Download ist nicht mehr in der Liste.")?;
        match entry.item.state {
            DownloadState::Paused | DownloadState::Failed => {
                if running {
                    // Der Arbeits-Thread hat die Pause womöglich noch nicht bemerkt: Dann läuft er einfach weiter.
                    entry.set_intent(Signal::Run);
                }
                entry.item.state = DownloadState::Queued;
                entry.item.error = None;
                entry.item.waits_for_game = false;
            }
            _ => return Ok(()),
        }
        self.publish(guard);
        self.kick();
        Ok(())
    }

    /// Bricht einen Eintrag ab und verwirft den angefangenen Download.
    pub fn cancel(self: &Arc<Self>, game_id: &str) -> Result<(), String> {
        let mut guard = self.lock();
        if guard.entry(game_id).is_none() {
            return Ok(());
        }
        if guard.is_running(game_id) {
            // Der Arbeits-Thread räumt selbst auf, sobald er das Signal sieht.
            if let Some(entry) = guard.entry(game_id) {
                entry.set_intent(Signal::Cancel);
            }
            return Ok(());
        }
        guard.entries.retain(|e| e.item.game_id != game_id);
        self.publish(guard);
        let _ = fs::remove_dir_all(self.download_dir(game_id));
        Ok(())
    }

    /// Zieht einen Eintrag vor: Er lädt als Nächstes, der gerade laufende Download reiht sich dahinter wieder ein.
    pub fn prioritize(self: &Arc<Self>, game_id: &str) -> Result<(), String> {
        let mut guard = self.lock();
        let index = guard
            .entries
            .iter()
            .position(|e| e.item.game_id == game_id)
            .ok_or("Dieser Download ist nicht mehr in der Liste.")?;
        let running = guard.running.clone();
        if running.as_ref().is_some_and(|(id, _)| id == game_id) {
            return Ok(());
        }
        let mut entry = guard.entries.remove(index);
        if matches!(entry.item.state, DownloadState::Paused | DownloadState::Failed) {
            entry.item.state = DownloadState::Queued;
            entry.item.error = None;
            entry.item.waits_for_game = false;
        }
        guard.entries.insert(0, entry);
        // Der laufende Download macht Platz, solange er noch lädt (eine begonnene Installation läuft zu Ende).
        if let Some((running_id, Phase::Preparing | Phase::Downloading)) = running
            && let Some(current) = guard.entry(&running_id)
            && current.intent() == Signal::Run
        {
            current.set_intent(Signal::Requeue);
            current.item.state = DownloadState::Queued;
            current.idle();
        }
        self.publish(guard);
        self.kick();
        Ok(())
    }

    /// Die automatischen Updates dieses Spiels wurden ausgeschaltet: Ein vorhandener Eintrag läuft weiter bzw.
    /// bleibt liegen, gilt aber fortan als von Hand gesteuert (nichts setzt ihn mehr von selbst fort).
    pub fn release_auto(self: &Arc<Self>, game_id: &str) {
        let mut guard = self.lock();
        let Some(entry) = guard.entry(game_id) else { return };
        if !entry.item.is_auto && !entry.item.waits_for_game {
            return;
        }
        entry.item.is_auto = false;
        entry.item.waits_for_game = false;
        self.publish(guard);
    }

    /// Entfernt einen Eintrag, der gerade nicht bearbeitet wird (z. B. wenn das Spiel aus der Bibliothek fliegt).
    /// Liefert `false`, wenn der Eintrag gerade läuft und deshalb bleibt.
    pub fn remove_idle(self: &Arc<Self>, game_id: &str) -> bool {
        let mut guard = self.lock();
        if guard.is_running(game_id) {
            return false;
        }
        if guard.entry(game_id).is_none() {
            return true;
        }
        guard.entries.retain(|e| e.item.game_id != game_id);
        self.publish(guard);
        let _ = fs::remove_dir_all(self.download_dir(game_id));
        true
    }

    // -------------------------------------------------------------- Arbeits-Thread

    /// Startet den Arbeits-Thread, falls etwas wartet und keiner läuft.
    fn kick(self: &Arc<Self>) {
        if self.backend.get().is_none() {
            return;
        }
        {
            let mut guard = self.lock();
            if guard.worker_running || !guard.entries.iter().any(|e| e.item.state == DownloadState::Queued) {
                return;
            }
            guard.worker_running = true;
        }
        let manager = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("downloads".into()).spawn(move || manager.work());
        if let Err(err) = spawned {
            eprintln!("[downloads] Arbeits-Thread konnte nicht gestartet werden: {err}");
            self.lock().worker_running = false;
        }
    }

    fn work(self: &Arc<Self>) {
        let backend = self.backend.get().expect("Backend ist gesetzt, bevor der Arbeits-Thread startet");
        loop {
            // Nächsten wartenden Eintrag holen – oder den Thread beenden.
            let (game_id, signal) = {
                let mut guard = self.lock();
                let Some(entry) = guard.entries.iter_mut().find(|e| e.item.state == DownloadState::Queued) else {
                    guard.worker_running = false;
                    return;
                };
                entry.set_intent(Signal::Run);
                entry.item.state = DownloadState::Preparing;
                entry.item.error = None;
                entry.item.waits_for_game = false;
                entry.idle();
                let picked = (entry.item.game_id.clone(), Arc::clone(&entry.signal));
                guard.running = Some((picked.0.clone(), Phase::Preparing));
                self.publish(guard);
                picked
            };

            let hooks = WorkerHooks { manager: self, game_id: &game_id, signal: &signal };
            let result = (backend.run)(&game_id, &hooks);

            let mut guard = self.lock();
            guard.running = None;
            let intent = Signal::from_u8(signal.load(Ordering::SeqCst));
            let mut finished = None;
            let mut discard = false;
            match result {
                Ok(tag) => {
                    guard.entries.retain(|e| e.item.game_id != game_id);
                    finished = Some(InstallFinished { game_id: game_id.clone(), error: None, tag: Some(tag) });
                }
                // Der Nutzer hat abgebrochen: Ein dabei entstandener Fehler interessiert nicht mehr.
                Err(_) if intent == Signal::Cancel => {
                    guard.entries.retain(|e| e.item.game_id != game_id);
                    discard = true;
                }
                // Automatisches Update bei laufendem Spiel: kein Fehler, es wartet. Der fertige Download bleibt
                // liegen; die Oberfläche setzt den Eintrag fort, sobald das Spiel beendet ist.
                Err(Stop::GameRunning(_)) if intent == Signal::Run && guard.entry(&game_id).is_some_and(|e| e.item.is_auto) => {
                    if let Some(entry) = guard.entry(&game_id) {
                        entry.item.state = DownloadState::Paused;
                        entry.item.waits_for_game = true;
                        entry.idle();
                    }
                }
                Err(Stop::Failed(message) | Stop::GameRunning(message)) => {
                    eprintln!("[install] {game_id}: {message}");
                    if let Some(entry) = guard.entry(&game_id) {
                        entry.item.state = DownloadState::Failed;
                        entry.item.error = Some(message.clone());
                        entry.idle();
                    }
                    finished = Some(InstallFinished { game_id: game_id.clone(), error: Some(message), tag: None });
                }
                // Unterbrochen: Es zählt der letzte Wunsch des Nutzers (er kann inzwischen wieder fortgesetzt haben).
                Err(Stop::Paused | Stop::Requeued | Stop::Cancelled) => {
                    if let Some(entry) = guard.entry(&game_id) {
                        entry.item.state = if intent == Signal::Pause { DownloadState::Paused } else { DownloadState::Queued };
                        entry.idle();
                    }
                }
            }
            self.publish(guard);
            if discard {
                let _ = fs::remove_dir_all(self.download_dir(&game_id));
            }
            if let Some(finished) = finished {
                (backend.finished)(finished);
            }
        }
    }
}

/// Durchschnittsgeschwindigkeit (Bytes/s) über die Messpunkte; `None`, solange sie weniger als eine halbe
/// Sekunde überspannen (dann wäre die Zahl Zufall).
fn average_speed(samples: &VecDeque<(Instant, u64)>) -> Option<u64> {
    let (first_at, first_bytes) = samples.front()?;
    let (last_at, last_bytes) = samples.back()?;
    let span = last_at.duration_since(*first_at).as_secs_f64();
    (span >= 0.5).then(|| (last_bytes.saturating_sub(*first_bytes) as f64 / span) as u64)
}

/// Geschätzte Restzeit in Sekunden (aufgerundet); `None` ohne Gesamtgröße oder ohne Geschwindigkeit.
fn remaining_seconds(downloaded: u64, total: Option<u64>, speed_bps: u64) -> Option<u64> {
    match total {
        Some(total) if speed_bps > 0 => Some(total.saturating_sub(downloaded).div_ceil(speed_bps)),
        _ => None,
    }
}

struct WorkerHooks<'a> {
    manager: &'a Arc<DownloadManager>,
    game_id: &'a str,
    signal: &'a AtomicU8,
}

impl Hooks for WorkerHooks<'_> {
    fn signal(&self) -> Signal {
        Signal::from_u8(self.signal.load(Ordering::SeqCst))
    }

    fn limit_bps(&self) -> u64 {
        self.manager.limit_bps.load(Ordering::SeqCst)
    }

    fn phase(&self, phase: Phase) {
        let mut guard = self.manager.lock();
        guard.running = Some((self.game_id.to_string(), phase));
        let Some(entry) = guard.entry(self.game_id) else { return };
        // Hat der Nutzer pausiert/vorgezogen, bleibt dessen Anzeige stehen, bis der Download wirklich anhält.
        if entry.intent() == Signal::Run {
            entry.item.state = match phase {
                Phase::Preparing => DownloadState::Preparing,
                Phase::Downloading => DownloadState::Downloading,
                Phase::Verifying => DownloadState::Verifying,
                Phase::Installing => DownloadState::Installing,
            };
        }
        entry.idle();
        self.manager.publish(guard);
    }

    fn package(&self, tag: &str, total: Option<u64>) {
        let mut guard = self.manager.lock();
        let Some(entry) = guard.entry(self.game_id) else { return };
        entry.item.tag = Some(tag.to_string());
        entry.item.total = total;
        self.manager.publish(guard);
    }

    fn progress(&self, downloaded: u64, total: Option<u64>) {
        let now = Instant::now();
        let mut guard = self.manager.lock();
        let downloading = guard.running.as_ref().is_some_and(|(_, phase)| *phase == Phase::Downloading);
        let Some(entry) = guard.entry(self.game_id) else { return };
        entry.item.downloaded = downloaded;
        entry.item.total = total;
        if entry.intent() == Signal::Run {
            // Pause wurde zurückgenommen, bevor der Download sie bemerkt hat: Er läuft sichtbar weiter.
            if downloading && entry.item.state == DownloadState::Queued {
                entry.item.state = DownloadState::Downloading;
            }
            entry.samples.push_back((now, downloaded));
            while entry.samples.front().is_some_and(|(at, _)| now.duration_since(*at) > SPEED_WINDOW) {
                entry.samples.pop_front();
            }
            if let Some(speed) = average_speed(&entry.samples) {
                entry.item.speed_bps = speed;
            }
            entry.item.eta_seconds = remaining_seconds(downloaded, total, entry.item.speed_bps);
        }
        let finished = total == Some(downloaded);
        if !finished && now.duration_since(guard.last_emit) < EMIT_INTERVAL {
            return;
        }
        // Fortschritt wird nur gemeldet, nicht bei jedem Schritt gespeichert.
        guard.last_emit = now;
        let snapshot = guard.snapshot();
        drop(guard);
        if let Some(backend) = self.manager.backend.get() {
            (backend.changed)(snapshot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::AtomicU64;
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "grimoire-downloads-{tag}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Was der Attrappen-Download als Nächstes tun soll.
    enum Step {
        Progress(u64, u64),
        Phase(Phase),
        Finish(Result<String, Stop>),
    }

    /// Verwaltung mit einem Attrappen-Download, den der Test Schritt für Schritt steuert.
    struct Rig {
        manager: Arc<DownloadManager>,
        /// Welches Spiel der Arbeits-Thread gerade begonnen hat.
        started: mpsc::Receiver<String>,
        steps: mpsc::Sender<Step>,
        finished: mpsc::Receiver<InstallFinished>,
        dir: PathBuf,
    }

    fn rig(tag: &str) -> Rig {
        let dir = temp_dir(tag);
        rig_in(dir)
    }

    fn rig_in(dir: PathBuf) -> Rig {
        let manager = DownloadManager::open(&dir, |_| true, |_| None);
        let (started_tx, started) = mpsc::channel();
        let (steps, steps_rx) = mpsc::channel::<Step>();
        let (finished_tx, finished) = mpsc::channel();
        let started_tx = Mutex::new(started_tx);
        let steps_rx = Mutex::new(steps_rx);
        let finished_tx = Mutex::new(finished_tx);
        manager.start(Backend {
            run: Box::new(move |game_id, hooks| {
                started_tx.lock().unwrap().send(game_id.to_string()).unwrap();
                hooks.package("v1.0.0", Some(100));
                hooks.phase(Phase::Downloading);
                let steps = steps_rx.lock().unwrap();
                loop {
                    // Wie der echte Download: zwischen zwei Blöcken das Signal prüfen.
                    checkpoint(hooks)?;
                    match steps.recv_timeout(Duration::from_millis(5)) {
                        Ok(Step::Progress(done, total)) => hooks.progress(done, Some(total)),
                        Ok(Step::Phase(phase)) => hooks.phase(phase),
                        Ok(Step::Finish(result)) => return result,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Test beendet".into()),
                    }
                }
            }),
            changed: Box::new(|_| {}),
            finished: Box::new(move |f| {
                let _ = finished_tx.lock().unwrap().send(f);
            }),
        });
        Rig { manager, started, steps, finished, dir }
    }

    const WAIT: Duration = Duration::from_secs(5);

    impl Rig {
        fn next_started(&self) -> String {
            self.started.recv_timeout(WAIT).expect("ein Download beginnt")
        }
        fn nothing_starts(&self) {
            assert!(self.started.recv_timeout(Duration::from_millis(150)).is_err(), "es darf kein weiterer Download beginnen");
        }
        fn state(&self, id: &str) -> Option<DownloadState> {
            self.manager.state_of(id)
        }
        /// Wartet, bis ein Spiel den erwarteten Zustand hat (der Arbeits-Thread reagiert mit kurzer Verzögerung).
        fn wait_state(&self, id: &str, expected: Option<DownloadState>) {
            let deadline = Instant::now() + WAIT;
            while self.state(id) != expected {
                assert!(Instant::now() < deadline, "{id}: erwartet {expected:?}, ist {:?}", self.state(id));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        fn wait_downloaded(&self, id: &str, expected: u64) {
            let deadline = Instant::now() + WAIT;
            while self.manager.snapshot().iter().find(|i| i.game_id == id).map(|i| i.downloaded) != Some(expected) {
                assert!(Instant::now() < deadline, "{id}: Fortschritt {expected} kommt nicht an");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        fn wait_idle(&self) {
            let deadline = Instant::now() + WAIT;
            while self.manager.lock().running.is_some() {
                assert!(Instant::now() < deadline, "der Arbeits-Thread hält nicht an");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        fn order(&self) -> Vec<String> {
            self.manager.snapshot().into_iter().map(|i| i.game_id).collect()
        }
        fn finish_ok(&self) {
            self.steps.send(Step::Finish(Ok("v1.0.0".into()))).unwrap();
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn downloads_run_one_after_another_in_queue_order() {
        let rig = rig("queue");
        rig.manager.enqueue("a", false).unwrap();
        rig.manager.enqueue("b", true).unwrap();
        rig.manager.enqueue("c", false).unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.nothing_starts();
        assert_eq!(rig.state("a"), Some(DownloadState::Downloading));
        assert_eq!(rig.state("b"), Some(DownloadState::Queued));
        assert!(rig.manager.snapshot()[1].is_update);

        rig.finish_ok();
        assert_eq!(rig.finished.recv_timeout(WAIT).unwrap(), InstallFinished { game_id: "a".into(), error: None, tag: Some("v1.0.0".into()) });
        assert_eq!(rig.next_started(), "b");
        assert_eq!(rig.state("a"), None, "fertige Einträge verlassen die Liste");
        rig.finish_ok();
        assert_eq!(rig.next_started(), "c");
        rig.finish_ok();
        rig.wait_state("c", None);
        rig.wait_idle();
        assert!(rig.order().is_empty());
    }

    #[test]
    fn the_same_game_is_never_queued_twice() {
        let rig = rig("twice");
        rig.manager.enqueue("a", false).unwrap();
        rig.manager.enqueue("b", false).unwrap();
        assert_eq!(rig.next_started(), "a");
        assert!(rig.manager.enqueue("a", false).unwrap_err().contains("bereits heruntergeladen"));
        assert!(rig.manager.enqueue("b", false).unwrap_err().contains("Warteschlange"));
        assert_eq!(rig.order(), ["a", "b"]);
    }

    #[test]
    fn pausing_keeps_the_entry_and_lets_the_next_one_run() {
        let rig = rig("pause");
        rig.manager.enqueue("a", false).unwrap();
        rig.manager.enqueue("b", false).unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.steps.send(Step::Progress(40, 100)).unwrap();
        rig.wait_downloaded("a", 40);

        rig.manager.pause("a").unwrap();
        assert_eq!(rig.state("a"), Some(DownloadState::Paused), "die Anzeige reagiert sofort");
        assert_eq!(rig.next_started(), "b", "der nächste rückt nach");
        let a = rig.manager.snapshot().into_iter().find(|i| i.game_id == "a").unwrap();
        assert_eq!((a.downloaded, a.total, a.speed_bps), (40, Some(100), 0), "der Stand bleibt stehen");

        // Fortsetzen reiht wieder ein; geladen wird erst nach dem laufenden Download.
        rig.manager.resume("a").unwrap();
        assert_eq!(rig.state("a"), Some(DownloadState::Queued));
        rig.nothing_starts();
        rig.finish_ok();
        assert_eq!(rig.next_started(), "a");
    }

    #[test]
    fn a_waiting_entry_can_be_paused_and_is_then_skipped() {
        let rig = rig("pause-queued");
        rig.manager.enqueue("a", false).unwrap();
        rig.manager.enqueue("b", false).unwrap();
        rig.manager.enqueue("c", false).unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.manager.pause("b").unwrap();
        rig.finish_ok();
        assert_eq!(rig.next_started(), "c");
        assert_eq!(rig.state("b"), Some(DownloadState::Paused));
    }

    #[test]
    fn pause_and_immediate_resume_ends_up_downloading_again() {
        let rig = rig("pause-resume");
        rig.manager.enqueue("a", false).unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.manager.pause("a").unwrap();
        rig.manager.resume("a").unwrap();
        // Entweder hat der Download die Pause nie bemerkt, oder er wurde angehalten und startet neu.
        let restarted = rig.started.recv_timeout(Duration::from_millis(300)).is_ok();
        if !restarted {
            rig.steps.send(Step::Progress(10, 100)).unwrap();
        }
        rig.wait_state("a", Some(DownloadState::Downloading));
        rig.finish_ok();
        rig.wait_state("a", None);
    }

    #[test]
    fn cancelling_removes_the_entry_and_its_partial_download() {
        let rig = rig("cancel");
        let partial = rig.dir.join("downloads").join("a");
        fs::create_dir_all(&partial).unwrap();
        fs::write(partial.join("spiel.zip.part"), b"halb").unwrap();
        rig.manager.enqueue("a", false).unwrap();
        rig.manager.enqueue("b", false).unwrap();
        assert_eq!(rig.next_started(), "a");

        rig.manager.cancel("a").unwrap();
        rig.wait_state("a", None);
        assert_eq!(rig.next_started(), "b");
        assert!(!partial.exists(), "der angefangene Download wird verworfen");
        assert!(rig.finished.try_recv().is_err(), "Abbrechen ist kein Fehler und keine fertige Installation");

        // Ein wartender Eintrag verschwindet sofort.
        rig.manager.enqueue("c", false).unwrap();
        rig.manager.cancel("c").unwrap();
        assert_eq!(rig.order(), ["b"]);
        rig.manager.cancel("unbekannt").unwrap();
    }

    #[test]
    fn a_failed_download_stays_in_the_list_and_can_be_retried() {
        let rig = rig("failed");
        rig.manager.enqueue("a", false).unwrap();
        rig.manager.enqueue("b", false).unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.steps.send(Step::Finish(Err("Download brach ab".into()))).unwrap();
        let finished = rig.finished.recv_timeout(WAIT).unwrap();
        assert_eq!(finished.error.as_deref(), Some("Download brach ab"));
        assert_eq!(rig.next_started(), "b", "ein Fehler hält die Warteschlange nicht an");
        let a = rig.manager.snapshot().into_iter().find(|i| i.game_id == "a").unwrap();
        assert_eq!(a.state, DownloadState::Failed);
        assert_eq!(a.error.as_deref(), Some("Download brach ab"));

        // „Installieren“ auf einem gescheiterten Eintrag heißt: erneut versuchen.
        rig.manager.enqueue("a", false).unwrap();
        let a = rig.manager.snapshot().into_iter().find(|i| i.game_id == "a").unwrap();
        assert_eq!((a.state, a.error), (DownloadState::Queued, None));
    }

    #[test]
    fn prioritizing_moves_an_entry_to_the_front_and_requeues_the_running_one() {
        let rig = rig("prio");
        rig.manager.enqueue("a", false).unwrap();
        rig.manager.enqueue("b", false).unwrap();
        rig.manager.enqueue("c", false).unwrap();
        assert_eq!(rig.next_started(), "a");

        rig.manager.prioritize("c").unwrap();
        assert_eq!(rig.next_started(), "c");
        assert_eq!(rig.order(), ["c", "a", "b"]);
        assert_eq!(rig.state("a"), Some(DownloadState::Queued), "der verdrängte Download wartet wieder");
        rig.finish_ok();
        assert_eq!(rig.next_started(), "a");
    }

    #[test]
    fn a_running_installation_is_not_interrupted() {
        let rig = rig("installing");
        rig.manager.enqueue("a", false).unwrap();
        rig.manager.enqueue("b", false).unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.steps.send(Step::Phase(Phase::Installing)).unwrap();
        rig.wait_state("a", Some(DownloadState::Installing));
        assert!(rig.manager.is_installing("a"));

        assert!(rig.manager.pause("a").unwrap_err().contains("nicht pausieren"));
        rig.manager.prioritize("b").unwrap();
        assert_eq!(rig.state("a"), Some(DownloadState::Installing), "die Installation läuft zu Ende");
        assert!(!rig.manager.remove_idle("a"));
        rig.finish_ok();
        assert_eq!(rig.next_started(), "b");
    }

    #[test]
    fn speed_is_the_average_over_the_samples() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let samples = |points: &[(u64, u64)]| points.iter().map(|(ms, bytes)| (at(*ms), *bytes)).collect::<VecDeque<_>>();
        assert_eq!(average_speed(&samples(&[])), None);
        assert_eq!(average_speed(&samples(&[(0, 0), (200, 900_000)])), None, "zu kurz gemessen");
        assert_eq!(average_speed(&samples(&[(0, 0), (500, 500_000), (2000, 4_000_000)])), Some(2_000_000));
        // Fortgesetzter Download: Es zählt nur, was in diesem Fenster dazukam.
        assert_eq!(average_speed(&samples(&[(0, 700_000_000), (1000, 701_000_000)])), Some(1_000_000));
    }

    #[test]
    fn remaining_time_needs_size_and_speed() {
        assert_eq!(remaining_seconds(1_000_000, Some(10_000_000), 1_000_000), Some(9));
        assert_eq!(remaining_seconds(1_000_000, Some(10_000_000), 4_000_000), Some(3), "aufgerundet");
        assert_eq!(remaining_seconds(10, Some(10), 5), Some(0));
        assert_eq!(remaining_seconds(1_000_000, None, 1_000_000), None);
        assert_eq!(remaining_seconds(1_000_000, Some(10_000_000), 0), None);
    }

    #[test]
    fn speed_and_remaining_time_reach_the_list() {
        let rig = rig("speed");
        rig.manager.enqueue("a", false).unwrap();
        assert_eq!(rig.next_started(), "a");
        // Der erste Stand ist nicht 0: So ist sicher, dass der Arbeits-Thread den ersten Messpunkt wirklich
        // gesetzt hat, bevor die Wartezeit beginnt (0 stünde schon vorher in der Liste, und auf einem
        // langsamen Rechner läge dann zu wenig Zeit zwischen den beiden Messpunkten).
        rig.steps.send(Step::Progress(1_000, 10_000_000)).unwrap();
        rig.wait_downloaded("a", 1_000);
        std::thread::sleep(Duration::from_millis(600));
        rig.steps.send(Step::Progress(1_000_000, 10_000_000)).unwrap();
        rig.wait_downloaded("a", 1_000_000);
        // Die genauen Werte hängen von der Uhr ab (siehe die beiden Tests darüber); hier zählt, dass sie ankommen.
        let item = rig.manager.snapshot().remove(0);
        assert!(item.speed_bps > 0, "keine Geschwindigkeit gemessen");
        assert!(item.eta_seconds.is_some(), "keine Restzeit");
    }

    #[test]
    fn the_list_survives_a_restart_as_paused_entries() {
        let dir = temp_dir("restart");
        {
            let rig = rig_in(dir.clone());
            rig.manager.enqueue("a", true).unwrap();
            rig.manager.enqueue("b", false).unwrap();
            rig.manager.enqueue("weg", false).unwrap();
            assert_eq!(rig.next_started(), "a");
            rig.steps.send(Step::Progress(40, 100)).unwrap();
            rig.wait_downloaded("a", 40);
            // Der Launcher wird mitten im Download beendet.
            std::mem::forget(rig);
        }
        let reopened = DownloadManager::open(
            &dir,
            |id| id != "weg",
            |path| path.ends_with("a").then_some((55, 100)),
        );
        let items = reopened.snapshot();
        assert_eq!(items.iter().map(|i| i.game_id.as_str()).collect::<Vec<_>>(), ["a", "b"], "entfernte Spiele fallen heraus");
        assert!(items.iter().all(|i| i.state == DownloadState::Paused), "nach dem Neustart lädt nichts von selbst");
        assert_eq!((items[0].downloaded, items[0].total, items[0].is_update), (55, Some(100), true), "Stand von der Platte");
        assert_eq!(items[0].tag.as_deref(), Some("v1.0.0"));
        assert_eq!(items[1].downloaded, 0);
        let _ = fs::remove_dir_all(&dir);
    }

    fn item(rig: &Rig, id: &str) -> DownloadItem {
        rig.manager.snapshot().into_iter().find(|i| i.game_id == id).expect("Eintrag ist in der Liste")
    }

    #[test]
    fn an_automatic_update_waits_while_the_game_is_running() {
        let rig = rig("auto-wait");
        rig.manager.enqueue_auto("a").unwrap();
        assert_eq!(rig.next_started(), "a");
        assert!(item(&rig, "a").is_auto && item(&rig, "a").is_update);
        // Der Download ist fertig, aber das Spiel läuft: kein Fehler, der Eintrag wartet.
        rig.steps.send(Step::Finish(Err(Stop::GameRunning("Das Spiel läuft gerade".into())))).unwrap();
        rig.wait_state("a", Some(DownloadState::Paused));
        rig.wait_idle();
        let waiting = item(&rig, "a");
        assert!(waiting.waits_for_game && waiting.is_auto && waiting.error.is_none(), "{waiting:?}");
        assert!(rig.finished.recv_timeout(Duration::from_millis(150)).is_err(), "Warten ist kein gescheitertes Update");
        // Das Spiel ist beendet: Fortsetzen spielt die Version ein.
        rig.manager.resume("a").unwrap();
        assert_eq!(rig.next_started(), "a");
        assert!(!item(&rig, "a").waits_for_game);
        rig.finish_ok();
        assert_eq!(rig.finished.recv_timeout(WAIT).unwrap().error, None);
        rig.wait_state("a", None);
    }

    #[test]
    fn a_manual_update_fails_visibly_while_the_game_is_running() {
        let rig = rig("manual-running");
        rig.manager.enqueue("a", true).unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.steps.send(Step::Finish(Err(Stop::GameRunning("Das Spiel läuft gerade".into())))).unwrap();
        rig.wait_state("a", Some(DownloadState::Failed));
        let failed = item(&rig, "a");
        assert_eq!(failed.error.as_deref(), Some("Das Spiel läuft gerade"));
        assert!(!failed.waits_for_game);
        assert_eq!(rig.finished.recv_timeout(WAIT).unwrap().error.as_deref(), Some("Das Spiel läuft gerade"));
    }

    #[test]
    fn an_automatic_update_that_fails_is_reported_like_any_other() {
        let rig = rig("auto-fail");
        rig.manager.enqueue_auto("a").unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.steps.send(Step::Finish(Err(Stop::Failed("Signatur ungültig".into())))).unwrap();
        rig.wait_state("a", Some(DownloadState::Failed));
        assert_eq!(rig.finished.recv_timeout(WAIT).unwrap().error.as_deref(), Some("Signatur ungültig"));
        assert!(item(&rig, "a").is_auto, "die Liste zeigt weiter, dass es ein automatisches Update war");
    }

    #[test]
    fn an_automatic_update_never_touches_an_existing_entry() {
        let rig = rig("auto-existing");
        rig.manager.enqueue("a", true).unwrap();
        rig.manager.enqueue("b", true).unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.manager.pause("b").unwrap();
        // Vom Nutzer pausiert bzw. gerade unterwegs: Das automatische Update mischt sich nicht ein.
        assert!(rig.manager.enqueue_auto("a").is_err());
        assert!(rig.manager.enqueue_auto("b").is_err());
        assert_eq!(rig.state("b"), Some(DownloadState::Paused));
        assert!(!item(&rig, "a").is_auto && !item(&rig, "b").is_auto);
    }

    #[test]
    fn switching_automatic_updates_off_stops_a_waiting_update_from_resuming() {
        let rig = rig("auto-release");
        rig.manager.enqueue_auto("a").unwrap();
        assert_eq!(rig.next_started(), "a");
        rig.steps.send(Step::Finish(Err(Stop::GameRunning("Das Spiel läuft gerade".into())))).unwrap();
        rig.wait_state("a", Some(DownloadState::Paused));
        rig.manager.release_auto("a");
        let released = item(&rig, "a");
        assert!(!released.is_auto && !released.waits_for_game, "{released:?}");
        assert_eq!(released.state, DownloadState::Paused, "der fertige Download bleibt liegen");
        rig.manager.release_auto("nie-da-gewesen");
    }

    #[test]
    fn pausing_an_automatic_update_hands_control_to_the_user() {
        let dir = temp_dir("auto-pause");
        {
            let rig = rig_in(dir.clone());
            rig.manager.enqueue_auto("a").unwrap();
            rig.manager.enqueue_auto("b").unwrap();
            assert_eq!(rig.next_started(), "a");
            rig.manager.pause("a").unwrap();
            assert!(!item(&rig, "a").is_auto, "selbst pausiert: nicht mehr automatisch");
            assert_eq!(rig.next_started(), "b");
            assert!(item(&rig, "b").is_auto);
            // Der Launcher wird beendet, während „b“ lädt.
            std::mem::forget(rig);
        }
        let reopened = DownloadManager::open(&dir, |_| true, |_| None);
        let items = reopened.snapshot();
        assert!(items.iter().all(|i| i.state == DownloadState::Paused && !i.waits_for_game), "{items:?}");
        let auto: Vec<&str> = items.iter().filter(|i| i.is_auto).map(|i| i.game_id.as_str()).collect();
        assert_eq!(auto, ["b"], "nur das unterbrochene automatische Update darf von selbst weiterlaufen");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_list_file_is_ignored() {
        let dir = temp_dir("broken");
        fs::write(dir.join("downloads.json"), "{ kaputt").unwrap();
        assert!(DownloadManager::open(&dir, |_| true, |_| None).snapshot().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn removing_an_idle_entry_discards_it() {
        let rig = rig("remove-idle");
        rig.manager.enqueue("a", false).unwrap();
        rig.manager.enqueue("b", false).unwrap();
        assert_eq!(rig.next_started(), "a");
        assert!(rig.manager.remove_idle("b"));
        assert!(rig.manager.remove_idle("nie-da-gewesen"));
        assert_eq!(rig.order(), ["a"]);
    }

    #[test]
    fn a_repair_is_marked_in_the_list_and_survives_a_restart() {
        let dir = temp_dir("repair");
        {
            let rig = rig_in(dir.clone());
            // Ein gescheitertes Update, das als Reparatur neu angestoßen wird, gilt fortan als Reparatur.
            rig.manager.enqueue("a", true).unwrap();
            assert_eq!(rig.next_started(), "a");
            assert!(!rig.manager.snapshot()[0].is_repair);
            rig.steps.send(Step::Finish(Err(Stop::Failed("Netz weg".into())))).unwrap();
            rig.wait_state("a", Some(DownloadState::Failed));
            rig.manager.enqueue_repair("a").unwrap();
            assert_eq!(rig.next_started(), "a");
            // Eine neue Reparatur steht dahinter in der Warteschlange.
            rig.manager.enqueue_repair("b").unwrap();
            let items = rig.manager.snapshot();
            assert!(items.iter().all(|i| i.is_repair && i.is_update), "{items:?}");
            assert!(rig.manager.enqueue_repair("b").unwrap_err().contains("Warteschlange"));
            std::mem::forget(rig);
        }
        let reopened = DownloadManager::open(&dir, |_| true, |_| None);
        assert!(reopened.snapshot().iter().all(|i| i.is_repair), "die Kennzeichnung steht in downloads.json");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rate_limiter_holds_the_average_rate() {
        let start = Instant::now();
        let mut limiter = RateLimiter::new(start);
        assert_eq!(limiter.delay(start, 1_000_000, 0), Duration::ZERO, "unbegrenzt");

        // 100 KB/s, Blöcke zu 50 KB ohne Netzverzögerung: Nach jedem Block ist eine halbe Sekunde fällig.
        let limit = 100 * 1024;
        let mut now = start;
        let mut waited = Duration::ZERO;
        for _ in 0..10 {
            let delay = limiter.delay(now, 50 * 1024, limit);
            waited += delay;
            now += delay;
        }
        assert!((waited.as_secs_f64() - 5.0).abs() < 0.01, "500 KB bei 100 KB/s dauern 5 s, waren {waited:?}");

        // Nach einer Flaute wird nicht mit voller Leitung aufgeholt.
        now += Duration::from_secs(30);
        let delay = limiter.delay(now, 50 * 1024, limit);
        assert!((delay.as_secs_f64() - 0.5).abs() < 0.01, "{delay:?}");

        // Ein neues Limit gilt sofort.
        let delay = limiter.delay(now, 50 * 1024, 10 * limit);
        assert!((delay.as_secs_f64() - 0.05).abs() < 0.01, "{delay:?}");
    }
}
