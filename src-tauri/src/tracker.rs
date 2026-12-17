//! Spielzeit-Messung.
//!
//! Ablauf: Beim Start eines Spiels wird eine Sitzung mit PID und Startzeit
//! begonnen. Ein Hintergrund-Thread prüft regelmäßig (Tick), ob der Prozess
//! noch läuft, und aktualisiert dabei `last_seen`. Läuft der Prozess nicht mehr,
//! wird die Sitzung mit `last_seen` als Ende abgeschlossen (kleiner Messfehler
//! von höchstens einem Tick-Intervall). Die laufende Sitzung wird persistent
//! gehalten, damit nach einem Launcher-Absturz/-Neustart entweder weiter
//! gemessen (`restore` bei laufendem Prozess) oder die Sitzung sauber bei
//! `last_seen` abgeschlossen wird.

use crate::model::RunningSession;
use crate::timeutil::{format_iso, parse_iso_ms};

#[derive(Debug, Clone)]
pub struct ActiveSession {
    pub game_id: String,
    pub pid: u32,
    pub start_ms: i64,
    pub last_seen_ms: i64,
    /// Prozess-Startzeit zur Identitätsprüfung (siehe `RunningSession::process_start`).
    pub process_start: Option<u64>,
}

impl ActiveSession {
    pub fn to_persisted(&self) -> RunningSession {
        RunningSession {
            game_id: self.game_id.clone(),
            pid: self.pid,
            start: format_iso(self.start_ms),
            last_seen: format_iso(self.last_seen_ms),
            process_start: self.process_start,
        }
    }

    pub fn from_persisted(p: &RunningSession) -> Option<Self> {
        Some(Self {
            game_id: p.game_id.clone(),
            pid: p.pid,
            start_ms: parse_iso_ms(&p.start)?,
            last_seen_ms: parse_iso_ms(&p.last_seen)?,
            process_start: p.process_start,
        })
    }
}

/// Ergebnis einer abgeschlossenen Sitzung, noch nicht in die Statistik eingetragen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedSession {
    pub game_id: String,
    pub start: String,
    pub end: String,
    pub seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TickOutcome {
    /// Keine Sitzung aktiv.
    Idle,
    /// Sitzung läuft weiter; `last_seen` wurde aktualisiert.
    Running { game_id: String },
    /// Prozess beendet, Sitzung abgeschlossen.
    Finished(FinishedSession),
}

#[derive(Debug, Default)]
pub struct Tracker {
    active: Option<ActiveSession>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BeginError;

impl Tracker {
    pub fn new() -> Self {
        Self { active: None }
    }

    pub fn active(&self) -> Option<&ActiveSession> {
        self.active.as_ref()
    }

    /// Beginnt eine Sitzung. Schlägt fehl, wenn bereits eine Sitzung läuft.
    pub fn begin(&mut self, game_id: impl Into<String>, pid: u32, now_ms: i64) -> Result<ActiveSession, BeginError> {
        if self.active.is_some() {
            return Err(BeginError);
        }
        let session = ActiveSession {
            game_id: game_id.into(),
            pid,
            start_ms: now_ms,
            last_seen_ms: now_ms,
            process_start: None,
        };
        self.active = Some(session.clone());
        Ok(session)
    }

    /// Hinterlegt die Prozess-Startzeit der aktiven Sitzung (Identität der PID).
    pub fn set_process_start(&mut self, start: Option<u64>) {
        if let Some(active) = self.active.as_mut() {
            active.process_start = start;
        }
    }

    /// Ein Tick der Überwachung. `alive(pid, process_start)` sagt, ob genau dieser Prozess noch läuft.
    pub fn tick(&mut self, now_ms: i64, mut alive: impl FnMut(u32, Option<u64>) -> bool) -> TickOutcome {
        let Some(active) = self.active.as_mut() else {
            return TickOutcome::Idle;
        };
        if alive(active.pid, active.process_start) {
            active.last_seen_ms = now_ms;
            return TickOutcome::Running {
                game_id: active.game_id.clone(),
            };
        }
        TickOutcome::Finished(self.finish())
    }

    /// Nimmt eine persistierte Sitzung nach dem Launcher-Start wieder auf, sofern
    /// der Prozess noch läuft; andernfalls wird sie bei `last_seen` abgeschlossen.
    pub fn restore(&mut self, persisted: Option<RunningSession>, now_ms: i64, alive: impl FnMut(u32, Option<u64>) -> bool) -> TickOutcome {
        let Some(p) = persisted else {
            return TickOutcome::Idle;
        };
        match ActiveSession::from_persisted(&p) {
            Some(session) => {
                self.active = Some(session);
                self.tick(now_ms, alive)
            }
            None => TickOutcome::Idle,
        }
    }

    /// Schließt eine Sitzung, ohne sie zu messen (z. B. Spiel aus Bibliothek entfernt).
    pub fn cancel(&mut self, game_id: &str) {
        if self.active.as_ref().is_some_and(|a| a.game_id == game_id) {
            self.active = None;
        }
    }

    fn finish(&mut self) -> FinishedSession {
        let active = self.active.take().expect("active session must exist");
        let seconds = ((active.last_seen_ms - active.start_ms) / 1000).max(0) as u64;
        FinishedSession {
            game_id: active.game_id,
            start: format_iso(active.start_ms),
            end: format_iso(active.last_seen_ms),
            seconds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEVER: fn(u32, Option<u64>) -> bool = |_, _| false;
    const FOREVER: fn(u32, Option<u64>) -> bool = |_, _| true;

    #[test]
    fn rejects_second_session_while_running() {
        let mut tracker = Tracker::new();
        tracker.begin("a", 1, 0).unwrap();
        assert_eq!(tracker.begin("b", 2, 10).map(|_| ()), Err(BeginError));
    }

    #[test]
    fn idle_without_session() {
        let mut tracker = Tracker::new();
        assert_eq!(tracker.tick(0, FOREVER), TickOutcome::Idle);
    }

    #[test]
    fn running_updates_last_seen() {
        let mut tracker = Tracker::new();
        tracker.begin("a", 42, 1_000).unwrap();
        assert_eq!(tracker.tick(6_000, FOREVER), TickOutcome::Running { game_id: "a".into() });
        assert_eq!(tracker.tick(11_000, FOREVER), TickOutcome::Running { game_id: "a".into() });
        let active = tracker.active().unwrap();
        assert_eq!((active.start_ms, active.last_seen_ms), (1_000, 11_000));
    }

    #[test]
    fn finish_uses_last_seen_not_now() {
        let mut tracker = Tracker::new();
        tracker.begin("a", 42, 1_000).unwrap();
        tracker.tick(6_000, FOREVER);
        // Prozess irgendwann zwischen 6 s und 16 s beendet -> Ende = letzter Sichtzeitpunkt
        assert_eq!(
            tracker.tick(16_000, NEVER),
            TickOutcome::Finished(FinishedSession {
                game_id: "a".into(),
                start: "1970-01-01T00:00:01.000Z".into(),
                end: "1970-01-01T00:00:06.000Z".into(),
                seconds: 5,
            })
        );
        assert!(tracker.active().is_none());
        assert_eq!(tracker.tick(20_000, NEVER), TickOutcome::Idle);
    }

    #[test]
    fn immediately_dead_process_yields_zero_seconds() {
        let mut tracker = Tracker::new();
        tracker.begin("a", 1, 1_000).unwrap();
        assert_eq!(tracker.tick(1_000, NEVER).finished().map(|f| f.seconds), Some(0));
    }

    #[test]
    fn cancel_only_matches_same_game() {
        let mut tracker = Tracker::new();
        tracker.begin("a", 1, 0).unwrap();
        tracker.cancel("b");
        assert!(tracker.active().is_some());
        tracker.cancel("a");
        assert!(tracker.active().is_none());
    }

    #[test]
    fn restore_resumes_when_process_still_alive() {
        let mut tracker = Tracker::new();
        let persisted = RunningSession {
            game_id: "a".into(),
            pid: 7,
            start: "2024-01-01T10:00:00.000Z".into(),
            last_seen: "2024-01-01T10:05:00.000Z".into(),
            process_start: None,
        };
        let now = parse_iso_ms("2024-01-01T10:05:04.000Z").unwrap();
        assert_eq!(tracker.restore(Some(persisted), now, FOREVER), TickOutcome::Running { game_id: "a".into() });
        let active = tracker.active().unwrap();
        assert_eq!((active.pid, active.start_ms, active.last_seen_ms), (7, parse_iso_ms("2024-01-01T10:00:00.000Z").unwrap(), now));
    }

    #[test]
    fn restore_finishes_when_process_is_gone() {
        let mut tracker = Tracker::new();
        let persisted = RunningSession {
            game_id: "a".into(),
            pid: 7,
            start: "2024-01-01T10:00:00.000Z".into(),
            last_seen: "2024-01-01T10:05:00.000Z".into(),
            process_start: None,
        };
        let now = parse_iso_ms("2024-01-02T10:00:00.000Z").unwrap();
        assert_eq!(
            tracker.restore(Some(persisted), now, NEVER),
            TickOutcome::Finished(FinishedSession {
                game_id: "a".into(),
                start: "2024-01-01T10:00:00.000Z".into(),
                end: "2024-01-01T10:05:00.000Z".into(),
                seconds: 300,
            })
        );
        assert!(tracker.active().is_none());
    }

    #[test]
    fn restore_without_persisted_session_is_idle() {
        let mut tracker = Tracker::new();
        assert_eq!(tracker.restore(None, 0, FOREVER), TickOutcome::Idle);
    }

    #[test]
    fn persisted_round_trip() {
        let mut tracker = Tracker::new();
        tracker.begin("a", 9, 1_700_000_000_000).unwrap();
        let persisted = tracker.active().unwrap().to_persisted();
        assert_eq!(persisted.start, "2023-11-14T22:13:20.000Z");
        let restored = ActiveSession::from_persisted(&persisted).unwrap();
        assert_eq!((restored.pid, restored.start_ms), (9, 1_700_000_000_000));
    }

    impl TickOutcome {
        fn finished(&self) -> Option<&FinishedSession> {
            match self {
                TickOutcome::Finished(f) => Some(f),
                _ => None,
            }
        }
    }
}
