//! Starten von Spielen und Prüfen, ob ein Prozess noch läuft.

use std::{
    io,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Startet ein Spiel unabhängig vom Launcher (eigenes Prozessgruppe, keine
/// Konsolenverbindung), damit es weiterläuft, wenn der Launcher geschlossen wird.
/// Der zurückgegebene `Child`-Handle wird gehalten, um zuverlässig (ohne PID-Wiederverwendung)
/// das Ende des Prozesses zu erkennen.
#[cfg(test)]
pub fn spawn_game(exe_path: &str, args: &str, working_dir: &str) -> io::Result<Child> {
    spawn_game_with_env(exe_path, args, working_dir, &[])
}

/// Wie `spawn_game`, aber mit zusätzlichen Umgebungsvariablen **nur für den Kindprozess** (Spiel-Anmeldung, siehe
/// docs/GAME_LOGIN.md). Geerbte `GRIMOIRE_*`-Variablen werden immer entfernt, damit ein Spiel nie die Anmeldung eines
/// anderen erbt (der Launcher selbst kann aus einem Spiel heraus gestartet worden sein). Nie als Startargument.
pub fn spawn_game_with_env(exe_path: &str, args: &str, working_dir: &str, env: &[(&str, String)]) -> io::Result<Child> {
    build_command(exe_path, args, working_dir, env).spawn()
}

fn build_command(exe_path: &str, args: &str, working_dir: &str, env: &[(&str, String)]) -> Command {
    let exe = Path::new(exe_path);
    let cwd = if working_dir.trim().is_empty() {
        exe.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        PathBuf::from(working_dir.trim())
    };
    let mut cmd = Command::new(exe);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().to_ascii_uppercase().starts_with("GRIMOIRE_") {
            cmd.env_remove(&key);
        }
    }
    for (key, value) in env {
        cmd.env(key, value);
    }
    cmd.args(split_args(args))
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    cmd
}

/// Zustand einer gespeicherten Prozessreferenz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessState {
    /// Der Prozess existiert und ist (laut Startzeit) derselbe wie beim Spielstart.
    Running,
    /// Kein Prozess mit dieser PID mehr.
    Exited,
    /// Die PID gehört inzwischen einem anderen Prozess (PID-Wiederverwendung, z. B. nach Neustart).
    StaleReference,
}

/// Prüft ohne Child-Handle (z. B. nach Launcher-Neustart), ob der Prozess noch derselbe ist.
/// `expected_start` ist die beim Spielstart gemessene Prozess-Startzeit (plattformabhängige Einheit);
/// fehlt sie (ältere Sitzungen), entscheidet allein die Existenz der PID.
pub fn probe(pid: u32, expected_start: Option<u64>) -> ProcessState {
    if !pid_exists(pid) {
        return ProcessState::Exited;
    }
    match (expected_start, process_start_time(pid)) {
        (Some(expected), Some(actual)) if expected != actual => ProcessState::StaleReference,
        _ => ProcessState::Running,
    }
}

/// Existiert ein (nicht beendeter) Prozess mit dieser PID? (nur für Tests; Produktivcode nutzt `probe`)
#[cfg(test)]
pub fn pid_alive(pid: u32) -> bool {
    pid_exists(pid)
}

/// Startzeit des Prozesses als stabiler Identitätswert (Windows: FILETIME, Linux: Jiffies seit Boot).
/// `None`, wenn sie nicht ermittelbar ist.
pub fn process_start_time(pid: u32) -> Option<u64> {
    #[cfg(windows)]
    {
        win::with_process(pid, win::creation_time).flatten()
    }
    #[cfg(target_os = "linux")]
    {
        linux_stat(pid).map(|(_, start)| start)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

#[cfg(windows)]
fn pid_exists(pid: u32) -> bool {
    win::with_process(pid, win::still_active).unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn pid_exists(pid: u32) -> bool {
    // Zombies (beendet, aber nicht abgeholt) gelten als beendet.
    linux_stat(pid).is_some_and(|(state, _)| state != 'Z')
}

#[cfg(all(unix, not(target_os = "linux")))]
fn pid_exists(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// (Zustandsbuchstabe, Startzeit in Jiffies) aus `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn linux_stat(pid: u32) -> Option<(char, u64)> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Der Programmname steht in Klammern und darf selbst Leerzeichen/Klammern enthalten.
    let rest = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let state = fields.first()?.chars().next()?;
    let start = fields.get(19)?.parse().ok()?; // Feld 22 der Gesamtzeile
    Some((state, start))
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const STILL_ACTIVE: u32 = 259;

    /// Öffnet den Prozess nur lesend, ruft `f` auf und schließt das Handle immer wieder.
    pub fn with_process<T>(pid: u32, f: impl FnOnce(HANDLE) -> T) -> Option<T> {
        // SAFETY: OpenProcess/CloseHandle werden mit einem selbst erzeugten, gültigen Handle gepaart.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let result = f(handle);
            CloseHandle(handle);
            Some(result)
        }
    }

    pub fn still_active(handle: HANDLE) -> bool {
        let mut code: u32 = 0;
        // SAFETY: `handle` ist gültig, `code` ist ein beschreibbarer u32.
        unsafe { GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE }
    }

    pub fn creation_time(handle: HANDLE) -> Option<u64> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: `handle` ist gültig, alle Ausgabeparameter sind beschreibbare FILETIME-Werte.
        let ok =
            unsafe { GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) };
        (ok != 0)
            .then(|| (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
    }
}

/// Prüft vor jedem Beenden, dass die PID noch dem gestarteten Spiel gehört.
fn ensure_same_process(pid: u32, expected_start: Option<u64>) -> Result<(), String> {
    match probe(pid, expected_start) {
        ProcessState::Running => Ok(()),
        ProcessState::Exited => Err("Das Spiel läuft nicht mehr.".into()),
        ProcessState::StaleReference => Err("Die gespeicherte Prozessreferenz ist veraltet; das Spiel wird nicht angefasst.".into()),
    }
}

/// Ruft das Beenden-Werkzeug des Betriebssystems auf (Windows: ohne aufblitzendes Konsolenfenster).
fn run_kill_tool(program: &str, args: &[&str]) -> std::io::Result<std::process::ExitStatus> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.status()
}

/// Bittet ein Spiel, sich selbst zu beenden (Windows: `taskkill` ohne `/F`, also „Fenster schließen“;
/// Unix: SIGTERM). Das Spiel kann dabei noch speichern. Voraussetzung: Die Prozessidentität stimmt noch.
pub fn request_close(pid: u32, expected_start: Option<u64>) -> Result<(), String> {
    ensure_same_process(pid, expected_start)?;
    #[cfg(windows)]
    let status = run_kill_tool("taskkill", &["/PID", &pid.to_string()]);
    #[cfg(not(windows))]
    let status = run_kill_tool("kill", &["-TERM", &pid.to_string()]);
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(_) => Err("Das Spiel hat die Beenden-Anfrage nicht angenommen.".into()),
        Err(e) => Err(format!("Beenden-Anfrage fehlgeschlagen: {e}")),
    }
}

/// Beendet ein Spiel sofort und ohne Rückfrage an das Spiel (Windows: `taskkill /T /F` samt Kindprozessen;
/// Unix: SIGKILL). Nicht Gespeichertes geht verloren – nur auf ausdrücklichen Wunsch des Nutzers, wenn das Spiel
/// auf [`request_close`] nicht reagiert. Voraussetzung: Die Prozessidentität stimmt noch.
pub fn force_close(pid: u32, expected_start: Option<u64>) -> Result<(), String> {
    ensure_same_process(pid, expected_start)?;
    #[cfg(windows)]
    let status = run_kill_tool("taskkill", &["/PID", &pid.to_string(), "/T", "/F"]);
    #[cfg(not(windows))]
    let status = run_kill_tool("kill", &["-KILL", &pid.to_string()]);
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(_) => Err("Das Spiel ließ sich nicht beenden (fehlen Rechte, weil es als Administrator läuft?).".into()),
        Err(e) => Err(format!("Beenden fehlgeschlagen: {e}")),
    }
}

/// Zerlegt eine Argumentzeile wie eine Shell: Leerzeichen trennen, Anführungszeichen
/// fassen Zusammenhängendes zusammen, Backslash vor Anführungszeichen maskiert es.
pub fn split_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut chars = input.chars().peekable();
    let mut has_token = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'"') => {
                current.push('"');
                chars.next();
                has_token = true;
            }
            '"' => {
                has_token = true;
                while let Some(inner) = chars.next() {
                    match inner {
                        '"' => break,
                        '\\' if chars.peek() == Some(&'"') => {
                            current.push('"');
                            chars.next();
                        }
                        other => current.push(other),
                    }
                }
            }
            c if c.is_whitespace() => {
                if has_token || !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            other => current.push(other),
        }
    }
    if has_token || !current.is_empty() {
        args.push(current);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::build_command;

    #[test]
    fn game_gets_only_the_given_grimoire_variables_and_never_inherits_old_ones() {
        // SAFETY (Test): nur für den Namen, den kein anderer Test benutzt.
        unsafe { std::env::set_var("GRIMOIRE_TEST_INHERITED", "x") };
        let cmd = build_command("game.exe", "--a", "", &[("GRIMOIRE_GAME_TOKEN", "tok".to_string())]);
        let envs: Vec<_> = cmd.get_envs().map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned()))).collect();
        assert!(envs.contains(&("GRIMOIRE_GAME_TOKEN".into(), Some("tok".into()))));
        assert!(envs.contains(&("GRIMOIRE_TEST_INHERITED".into(), None)), "geerbte GRIMOIRE_*-Variablen müssen entfernt werden");
        assert!(!cmd.get_args().any(|a| a.to_string_lossy().contains("tok")), "das Token darf nie als Argument übergeben werden");
        unsafe { std::env::remove_var("GRIMOIRE_TEST_INHERITED") };
    }

    use super::*;

    #[test]
    fn splits_on_whitespace() {
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(split_args("   "), Vec::<String>::new());
        assert_eq!(
            split_args("-windowed -resolution 1920x1080"),
            vec!["-windowed", "-resolution", "1920x1080"]
        );
    }

    #[test]
    fn respects_quotes() {
        assert_eq!(
            split_args(r#"-name "Mein Spiel" -x"#),
            vec!["-name", "Mein Spiel", "-x"]
        );
        assert_eq!(split_args(r#" "" "#), vec![""]);
        assert_eq!(
            split_args(r#""C:\Pfad mit Leerzeichen\save.json""#),
            vec![r"C:\Pfad mit Leerzeichen\save.json"]
        );
    }

    #[test]
    fn handles_escaped_quotes() {
        assert_eq!(
            split_args(r#"say "Er sagte \"Hallo\"""#),
            vec!["say", r#"Er sagte "Hallo""#]
        );
        assert_eq!(split_args(r#"\"literal\""#), vec![r#""literal""#]);
    }

    #[test]
    fn unterminated_quote_takes_rest() {
        assert_eq!(split_args("-p \"offen ende"), vec!["-p", "offen ende"]);
    }

    #[test]
    fn pid_alive_detects_current_process_and_rejects_bogus_pid() {
        assert!(pid_alive(std::process::id()));
        // PID 0 ist der "System Idle Process"; eine sehr große PID existiert praktisch nie.
        assert!(!pid_alive(u32::MAX - 1));
    }

    #[test]
    fn probe_distinguishes_running_exited_and_reused_pid() {
        let me = std::process::id();
        assert_eq!(probe(me, None), ProcessState::Running);
        if let Some(start) = process_start_time(me) {
            assert_eq!(probe(me, Some(start)), ProcessState::Running);
            assert_eq!(
                probe(me, Some(start + 1)),
                ProcessState::StaleReference,
                "andere Startzeit = andere Prozess-Identität"
            );
        }
        assert_eq!(probe(u32::MAX - 1, Some(1)), ProcessState::Exited);
    }

    #[cfg(unix)]
    #[test]
    fn request_close_refuses_stale_reference_and_stops_real_child_gently() {
        let me = std::process::id();
        if let Some(start) = process_start_time(me) {
            assert!(
                request_close(me, Some(start + 1))
                    .unwrap_err()
                    .contains("veraltet")
            );
        }
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let start = process_start_time(child.id());
        request_close(child.id(), start).unwrap();
        let status = child.wait().unwrap();
        assert!(!status.success());
    }

    /// Ein Spiel, das die höfliche Bitte ignoriert, läuft weiter – erst das erzwungene Beenden stoppt es.
    #[cfg(unix)]
    #[test]
    fn force_close_stops_a_game_that_ignores_the_polite_request() {
        use std::os::unix::process::ExitStatusExt;
        let mut child = Command::new("sh").args(["-c", "trap '' TERM; while :; do sleep 0.05; done"]).spawn().unwrap();
        let start = process_start_time(child.id());
        // Der Shell Zeit geben, die Signalbehandlung einzurichten.
        std::thread::sleep(std::time::Duration::from_millis(300));
        request_close(child.id(), start).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none(), "das Spiel ignoriert SIGTERM und läuft weiter");

        if let Some(start) = start {
            assert!(force_close(child.id(), Some(start + 1)).unwrap_err().contains("veraltet"), "fremde Prozesse werden nie beendet");
            assert!(child.try_wait().unwrap().is_none());
        }
        force_close(child.id(), start).unwrap();
        let status = child.wait().unwrap();
        assert_eq!(status.signal(), Some(9));
        assert!(force_close(child.id(), start).unwrap_err().contains("läuft nicht mehr"));
    }

    #[test]
    fn spawn_missing_exe_errors() {
        // Windows meldet je nach Pfad NotFound oder NotADirectory – entscheidend ist: kein Start.
        assert!(spawn_game(r"Z:\gibt\nicht\spiel.exe", "", "").is_err());
    }
}
