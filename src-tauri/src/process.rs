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

/// Startet ein Spiel unabhängig vom Launcher (eigenes Prozessgruppe, keine
/// Konsolenverbindung), damit es weiterläuft, wenn der Launcher geschlossen wird.
/// Der zurückgegebene `Child`-Handle wird gehalten, um zuverlässig (ohne PID-Wiederverwendung)
/// das Ende des Prozesses zu erkennen.
pub fn spawn_game(exe_path: &str, args: &str, working_dir: &str) -> io::Result<Child> {
    let exe = Path::new(exe_path);
    let cwd = if working_dir.trim().is_empty() {
        exe.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."))
    } else {
        PathBuf::from(working_dir.trim())
    };
    let mut cmd = Command::new(exe);
    cmd.args(split_args(args))
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    cmd.spawn()
}

/// Prüft ohne Child-Handle (z. B. nach Launcher-Neustart), ob ein Prozess mit der PID existiert.
pub fn pid_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        // tasklist ist auf jedem Windows vorhanden; CSV-Ausgabe enthält die PID in Anführungszeichen.
        let output = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let Ok(output) = output else {
            return false;
        };
        if !output.status.success() {
            return false;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines().any(|line| line.split(',').nth(1).map(|p| p.trim().trim_matches('"')) == Some(pid.to_string().as_str()))
    }
    #[cfg(not(windows))]
    {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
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
    use super::*;

    #[test]
    fn splits_on_whitespace() {
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(split_args("   "), Vec::<String>::new());
        assert_eq!(split_args("-windowed -resolution 1920x1080"), vec!["-windowed", "-resolution", "1920x1080"]);
    }

    #[test]
    fn respects_quotes() {
        assert_eq!(split_args(r#"-name "Mein Spiel" -x"#), vec!["-name", "Mein Spiel", "-x"]);
        assert_eq!(split_args(r#" "" "#), vec![""]);
        assert_eq!(split_args(r#""C:\Pfad mit Leerzeichen\save.json""#), vec![r"C:\Pfad mit Leerzeichen\save.json"]);
    }

    #[test]
    fn handles_escaped_quotes() {
        assert_eq!(split_args(r#"say "Er sagte \"Hallo\"""#), vec!["say", r#"Er sagte "Hallo""#]);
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
    fn spawn_missing_exe_errors() {
        // Windows meldet je nach Pfad NotFound oder NotADirectory – entscheidend ist: kein Start.
        assert!(spawn_game(r"Z:\gibt\nicht\spiel.exe", "", "").is_err());
    }
}
