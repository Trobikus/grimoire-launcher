//! Anmeldung mit dem Grimoire-Konto (OAuth 2.0 Authorization Code + PKCE, RFC 6749/7636/8252).
//!
//! Ablauf: Der Launcher öffnet die Anmeldeseite der Website im **Systembrowser** und lauscht auf `127.0.0.1:<Zufallsport>`.
//! Der Nutzer meldet sich dort an (das Passwort verlässt den Browser nie, der Launcher sieht es nicht), bestätigt die
//! Freigabe, und der Browser übergibt einen einmaligen Code an den Loopback-Port. Der Launcher tauscht den Code (mit dem
//! PKCE-Verifier) gegen Zugriffs- und Erneuerungstoken. Die Token liegen im Anmeldedatenspeicher des Betriebssystems
//! (Windows: Anmeldeinformationsverwaltung) und erreichen **nie** die Weboberfläche des Launchers.
//!
//! Grenzen, ehrlich benannt: Die Anmeldesperre in der Oberfläche ist kein Kopierschutz. Die Spieldateien liegen lokal;
//! schützen kann erst die serverseitige Download-Berechtigung (Scope `downloads:authorize`, spätere Phase).

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CLIENT_ID: &str = "grimoire-launcher";
const DEFAULT_BASE_URL: &str = "https://grimoire-interactive.de";
/// So lange wartet der Launcher auf die Rückkehr aus dem Browser.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Ein Zugriffstoken, das noch so lange gilt, wird ohne Netzwerkzugriff weiterverwendet.
const REFRESH_MARGIN_MS: i64 = 5 * 60 * 1000;
/// So lange darf der Launcher ohne erfolgreiche Prüfung beim Server (Erneuerung) offline weiterlaufen.
pub const OFFLINE_GRACE_MS: i64 = 14 * 24 * 60 * 60 * 1000;
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const KEYRING_SERVICE: &str = "Grimoire Launcher";
const KEYRING_USER: &str = "grimoire-account";

// ------------------------------------------------------------------------------------------------ Basisadresse

/// Basisadresse des Kontosystems. Nur in Debug-Builds per `GRIMOIRE_AUTH_BASE` überschreibbar (lokaler Test),
/// in Release-Builds ist sie fest eingebaut.
pub fn base_url() -> String {
    #[cfg(debug_assertions)]
    if let Ok(v) = std::env::var("GRIMOIRE_AUTH_BASE") {
        return v.trim_end_matches('/').to_string();
    }
    DEFAULT_BASE_URL.to_string()
}

fn is_local_http(base: &str) -> bool {
    base.starts_with("http://127.0.0.1") || base.starts_with("http://localhost")
}

// ------------------------------------------------------------------------------------------------ PKCE

fn random_b64(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).map_err(|e| format!("Zufallszahlen sind nicht verfügbar: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// RFC 7636: BASE64URL(SHA-256(verifier)).
pub fn code_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Adresse der Freigabeseite, die im Systembrowser geöffnet wird.
pub fn authorize_url(base: &str, redirect_uri: &str, state: &str, challenge: &str) -> Result<String, String> {
    let mut url = url::Url::parse(&format!("{base}/account/authorize")).map_err(|e| format!("Ungültige Kontoadresse: {e}"))?;
    url.query_pairs_mut()
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256");
    Ok(url.into())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ------------------------------------------------------------------------------------------------ Loopback-Empfänger

#[derive(Debug, PartialEq, Eq)]
pub enum CallbackError {
    Denied,
    Cancelled,
    TimedOut,
    Io(String),
}

enum Conn {
    Ignore,
    Code(String),
    Denied,
}

const PAGE_OK: &str = "Anmeldung abgeschlossen. Du kannst dieses Fenster schließen und zum Grimoire Launcher zurückkehren.";
const PAGE_DENIED: &str = "Die Anmeldung wurde abgebrochen. Du kannst dieses Fenster schließen.";

fn respond(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!(
        "<!doctype html><html lang=\"de\"><meta charset=\"utf-8\"><title>Grimoire Launcher</title>\
         <body style=\"font-family:system-ui,sans-serif;background:#090909;color:#f0ece2;display:grid;place-items:center;min-height:100vh;margin:0\">\
         <p style=\"max-width:32rem;padding:2rem;text-align:center;line-height:1.5\">{message}</p></body></html>"
    );
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// Liest den Anfragekopf (höchstens 8 KB, 2 s) und wertet ihn aus. Antwortet selbst.
fn handle_connection(mut stream: TcpStream, port: u16, expected_state: &str) -> Conn {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while buf.len() < 8192 && !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => break,
        }
    }
    let head = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().unwrap_or("").split(' ');
    let (method, target) = (request_line.next().unwrap_or(""), request_line.next().unwrap_or(""));
    // Schutz gegen DNS-Rebinding und fremde Anfragen: nur der erwartete Host, nur GET.
    let host_ok = lines
        .filter_map(|l| l.split_once(':'))
        .any(|(k, v)| k.eq_ignore_ascii_case("host") && v.trim() == format!("127.0.0.1:{port}"));
    if method != "GET" || !host_ok {
        respond(&mut stream, "400 Bad Request", "Ungültige Anfrage.");
        return Conn::Ignore;
    }
    let Ok(url) = url::Url::parse(&format!("http://127.0.0.1:{port}{target}")) else {
        respond(&mut stream, "400 Bad Request", "Ungültige Anfrage.");
        return Conn::Ignore;
    };
    if url.path() != "/callback" {
        respond(&mut stream, "404 Not Found", "Nicht gefunden.");
        return Conn::Ignore; // z. B. favicon.ico
    }
    let param = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
    // Ohne passenden state wird nichts ausgewertet: ein fremder Aufruf kann die Anmeldung weder abbrechen noch beenden.
    if !param("state").is_some_and(|s| constant_time_eq(&s, expected_state)) {
        respond(&mut stream, "400 Bad Request", "Ungültige Anfrage.");
        return Conn::Ignore;
    }
    if param("error").is_some() {
        respond(&mut stream, "200 OK", PAGE_DENIED);
        return Conn::Denied;
    }
    match param("code") {
        Some(code) if !code.is_empty() && code.len() <= 200 => {
            respond(&mut stream, "200 OK", PAGE_OK);
            Conn::Code(code)
        }
        _ => {
            respond(&mut stream, "400 Bad Request", "Ungültige Anfrage.");
            Conn::Ignore
        }
    }
}

/// Wartet auf den Aufruf von `/callback` und liefert den Autorisierungscode.
pub fn wait_for_callback(
    listener: &TcpListener,
    expected_state: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<String, CallbackError> {
    let port = listener.local_addr().map_err(|e| CallbackError::Io(e.to_string()))?.port();
    listener.set_nonblocking(true).map_err(|e| CallbackError::Io(e.to_string()))?;
    let started = Instant::now();
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(CallbackError::Cancelled);
        }
        if started.elapsed() > timeout {
            return Err(CallbackError::TimedOut);
        }
        match listener.accept() {
            Ok((stream, _)) => match handle_connection(stream, port, expected_state) {
                Conn::Code(code) => return Ok(code),
                Conn::Denied => return Err(CallbackError::Denied),
                Conn::Ignore => {}
            },
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(CallbackError::Io(e.to_string())),
        }
    }
}

// ------------------------------------------------------------------------------------------------ Server-Zugriff

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
}

#[derive(Deserialize)]
struct MeResponse {
    account: MeAccount,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MeAccount {
    username: String,
    display_name: Option<String>,
}

/// Ergebnis einer Erneuerung: abgelehnt (Sitzung ist vorbei) oder nur nicht erreichbar (offline, Serverfehler, Limit).
#[derive(Debug)]
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GameTokenResponse {
    game_token: String,
    player_id: String,
}

/// Ergebnis von `POST /api/account/game-tokens`. Das Token geht nur in die Umgebung des gestarteten Spiels.
pub struct IssuedGameToken {
    pub token: String,
    pub player_id: String,
}

impl std::fmt::Debug for IssuedGameToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedGameToken").field("token", &"[verborgen]").field("player_id", &self.player_id).finish()
    }
}

/// Warum kein Spiel-Token geholt werden konnte.
#[derive(Debug, PartialEq, Eq)]
pub enum GameTokenError {
    /// Keine gültige Anmeldung (abgemeldet, abgelaufen, widerrufen).
    NotSignedIn,
    /// Server nicht erreichbar oder vorübergehend gestört.
    Unavailable(String),
}

pub enum ServerError {
    Rejected,
    Unavailable(String),
}

/// Eine Spieldatei auf der Website (siehe docs/GAME_DOWNLOADS.md).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFile {
    pub name: String,
    pub size: u64,
    /// SHA-256 in Kleinbuchstaben-Hex.
    pub sha256: String,
}

/// Aktuelles Release eines Spiels auf der Website: Antwort der Update-Prüfung, ohne Download-Link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerRelease {
    pub version: String,
    pub published_at: Option<String>,
    /// Darf dieses Konto das Spiel laden (kostenlos oder gekauft)?
    pub owned: bool,
    pub file: ServerFile,
    /// Patchnotizen dieser Version (Markdown), falls die Website sie mitliefert. Nie leer.
    pub notes: Option<String>,
}

/// Freigegebener Download: kurzlebiger Link plus das signierte Paketmanifest, das der Launcher selbst prüft.
pub struct ServerDownload {
    pub version: String,
    pub file: ServerFile,
    /// Vollständige Adresse auf dem Kontoserver. Der Link ist ein Geheimnis auf Zeit: nie loggen, nie an die Oberfläche geben.
    pub url: String,
    pub manifest: String,
}

impl std::fmt::Debug for ServerDownload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerDownload").field("version", &self.version).field("file", &self.file).field("url", &"[verborgen]").finish()
    }
}

/// Warum die Website kein Release oder keinen Download liefert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameSourceError {
    /// Keine gültige Anmeldung (abgemeldet, abgelaufen, widerrufen).
    NotSignedIn,
    /// Das Spiel gehört nicht zu diesem Konto (Bezahlspiel ohne Kauf oder erstattet).
    NotOwned,
    /// Die Website hat (noch) kein Release dieses Spiels für diese Plattform.
    NoRelease,
    /// Server nicht erreichbar, vorübergehend gestört oder Antwort unbrauchbar.
    Unavailable(String),
}

impl std::fmt::Display for GameSourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotSignedIn => f.write_str("Deine Anmeldung ist abgelaufen oder wurde beendet. Bitte melde dich im Launcher neu an."),
            Self::NotOwned => f.write_str("Dieses Spiel gehört nicht zu deinem Konto. Du kannst es im Shop auf grimoire-interactive.de kaufen."),
            Self::NoRelease => f.write_str("Für dieses Spiel wurde noch keine Version für dein Betriebssystem gefunden."),
            Self::Unavailable(why) => write!(f, "Der Spiele-Server ist gerade nicht erreichbar ({why}). Bitte versuche es später noch einmal."),
        }
    }
}

#[derive(Deserialize)]
struct ServerFileBody {
    name: String,
    size: u64,
    sha256: String,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GameReleaseBody {
    version: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    owned: bool,
    file: ServerFileBody,
    #[serde(default)]
    manifest: Option<String>,
    /// Patchnotizen der Version (optional; ältere Fassungen des Servers kennen das Feld nicht).
    #[serde(default)]
    notes: Option<String>,
}

/// Pfad der Datei-Auslieferung. Der Launcher folgt nur Links genau dieser Form auf dem eigenen Kontoserver.
const DOWNLOAD_PATH: &str = "/api/account/downloads/file?t=";
/// Obergrenzen für Antworten des Spiele-Servers.
const MAX_GAME_RESPONSE_BYTES: u64 = 256 * 1024;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;

fn valid_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && v.starts_with(|c: char| c.is_ascii_alphanumeric())
        && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
}

/// Ein reiner Dateiname: kein Pfad, keine Laufwerks- oder Stream-Angabe, keine Steuerzeichen.
fn valid_file_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 120
        && n != "."
        && n != ".."
        && !n.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '*' | '?'))
}

impl GameReleaseBody {
    /// Nur Antworten in der erwarteten Form durchlassen: Die Werte landen in Dateinamen, Vergleichen und Anfragen.
    fn file(&self) -> Result<ServerFile, GameSourceError> {
        let f = &self.file;
        let sha_ok = f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !valid_version(&self.version) || !valid_file_name(&f.name) || f.size == 0 || !sha_ok {
            return Err(GameSourceError::Unavailable("Ungültige Antwort: Release hat eine unerwartete Form".into()));
        }
        Ok(ServerFile { name: f.name.clone(), size: f.size, sha256: f.sha256.clone() })
    }
}

pub struct AuthClient {
    base: String,
    http: reqwest::blocking::Client,
}

impl AuthClient {
    pub fn new(base: &str) -> Result<Self, String> {
        let base = base.trim_end_matches('/').to_string();
        if !base.starts_with("https://") && !(cfg!(debug_assertions) && is_local_http(&base)) {
            return Err("Die Kontoadresse muss HTTPS verwenden.".into());
        }
        let http = reqwest::blocking::Client::builder()
            .timeout(HTTP_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("GrimoireLauncher/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| format!("HTTP-Client konnte nicht erstellt werden: {e}"))?;
        Ok(Self { base, http })
    }

    fn token_request(&self, form: &[(&str, &str)]) -> Result<(TokenResponse, i64), ServerError> {
        let sent = self
            .http
            .post(format!("{}/api/account/oauth/token", self.base))
            .form(form)
            .send()
            .map_err(|e| ServerError::Unavailable(e.to_string()))?;
        let status = sent.status();
        if status.is_success() {
            let t: TokenResponse = sent.json().map_err(|e| ServerError::Unavailable(format!("Ungültige Antwort: {e}")))?;
            let expires = t.expires_in.clamp(60, 24 * 3600);
            return Ok((t, expires));
        }
        // RFC 6749: 400 invalid_grant/invalid_request/invalid_client sind endgültig; 429, 5xx und alles andere sind vorübergehend.
        if status == reqwest::StatusCode::BAD_REQUEST || status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(ServerError::Rejected);
        }
        Err(ServerError::Unavailable(format!("Server antwortete mit {status}")))
    }

    pub fn exchange_code(&self, code: &str, verifier: &str, redirect_uri: &str) -> Result<(String, String, i64), ServerError> {
        let (t, expires) = self.token_request(&[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT_ID),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect_uri),
        ])?;
        Ok((t.access_token, t.refresh_token, expires))
    }

    pub fn refresh(&self, refresh_token: &str) -> Result<(String, String, i64), ServerError> {
        let (t, expires) = self.token_request(&[("grant_type", "refresh_token"), ("client_id", CLIENT_ID), ("refresh_token", refresh_token)])?;
        Ok((t.access_token, t.refresh_token, expires))
    }

    pub fn me(&self, access_token: &str) -> Result<(String, Option<String>), ServerError> {
        let sent = self
            .http
            .get(format!("{}/api/account/me", self.base))
            .bearer_auth(access_token)
            .send()
            .map_err(|e| ServerError::Unavailable(e.to_string()))?;
        match sent.status() {
            s if s.is_success() => {
                let me: MeResponse = sent.json().map_err(|e| ServerError::Unavailable(format!("Ungültige Antwort: {e}")))?;
                Ok((me.account.username, me.account.display_name))
            }
            reqwest::StatusCode::UNAUTHORIZED => Err(ServerError::Rejected),
            s => Err(ServerError::Unavailable(format!("Server antwortete mit {s}"))),
        }
    }

    /// Holt das Spiel-Token für ein Spiel (siehe docs/GAME_LOGIN.md). Liefert Token und pseudonyme Spieler-ID.
    pub fn game_token(&self, access_token: &str, product_id: &str) -> Result<IssuedGameToken, ServerError> {
        let sent = self
            .http
            .post(format!("{}/api/account/game-tokens", self.base))
            .bearer_auth(access_token)
            .json(&serde_json::json!({ "productId": product_id }))
            .send()
            .map_err(|e| ServerError::Unavailable(e.to_string()))?;
        match sent.status() {
            s if s.is_success() => {
                let body: GameTokenResponse = sent.json().map_err(|e| ServerError::Unavailable(format!("Ungültige Antwort: {e}")))?;
                // Beide Werte landen in der Umgebung eines fremden Prozesses: nur die erwartete Form durchlassen.
                let token_ok = body.game_token.len() == 43 && body.game_token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
                let player_ok = body.player_id.len() == 32 && body.player_id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
                if token_ok && player_ok {
                    Ok(IssuedGameToken { token: body.game_token, player_id: body.player_id })
                } else {
                    Err(ServerError::Unavailable("Ungültige Antwort: Spiel-Token hat eine unerwartete Form".into()))
                }
            }
            reqwest::StatusCode::UNAUTHORIZED => Err(ServerError::Rejected),
            s => Err(ServerError::Unavailable(format!("Server antwortete mit {s}"))),
        }
    }

    fn game_response(sent: reqwest::blocking::Response) -> Result<GameReleaseBody, GameSourceError> {
        match sent.status() {
            s if s.is_success() => {
                let mut bytes = Vec::new();
                sent.take(MAX_GAME_RESPONSE_BYTES + 1).read_to_end(&mut bytes).map_err(|e| GameSourceError::Unavailable(e.to_string()))?;
                if bytes.len() as u64 > MAX_GAME_RESPONSE_BYTES {
                    return Err(GameSourceError::Unavailable("Ungültige Antwort: zu groß".into()));
                }
                serde_json::from_slice(&bytes).map_err(|e| GameSourceError::Unavailable(format!("Ungültige Antwort: {e}")))
            }
            reqwest::StatusCode::UNAUTHORIZED => Err(GameSourceError::NotSignedIn),
            reqwest::StatusCode::FORBIDDEN => Err(GameSourceError::NotOwned),
            reqwest::StatusCode::NOT_FOUND => Err(GameSourceError::NoRelease),
            s => Err(GameSourceError::Unavailable(format!("Server antwortete mit {s}"))),
        }
    }

    /// Aktuelle Version eines Spiels auf der Website (`GET /api/account/games/release`). Kein Link, nichts wird gezählt.
    pub fn game_release(&self, access_token: &str, product_id: &str, platform: &str) -> Result<ServerRelease, GameSourceError> {
        let sent = self
            .http
            .get(format!("{}/api/account/games/release", self.base))
            .query(&[("productId", product_id), ("platform", platform)])
            .bearer_auth(access_token)
            .send()
            .map_err(|e| GameSourceError::Unavailable(e.to_string()))?;
        let body = Self::game_response(sent)?;
        let notes = body.notes.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
        Ok(ServerRelease { file: body.file()?, version: body.version, published_at: body.published_at, owned: body.owned, notes })
    }

    /// Download freigeben lassen (`POST /api/account/games/download`): Link (5 Minuten gültig) und signiertes Paketmanifest.
    pub fn game_download(&self, access_token: &str, product_id: &str, platform: &str) -> Result<ServerDownload, GameSourceError> {
        let sent = self
            .http
            .post(format!("{}/api/account/games/download", self.base))
            .bearer_auth(access_token)
            .json(&serde_json::json!({ "productId": product_id, "platform": platform }))
            .send()
            .map_err(|e| GameSourceError::Unavailable(e.to_string()))?;
        let body = Self::game_response(sent)?;
        let file = body.file()?;
        // Der Link muss auf die Datei-Auslieferung des eigenen Kontoservers zeigen, nie auf eine fremde Adresse.
        let token = body.file.url.as_deref().and_then(|u| u.strip_prefix(DOWNLOAD_PATH)).unwrap_or("");
        let token_ok = !token.is_empty() && token.len() <= 600 && token.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
        let manifest = body.manifest.unwrap_or_default();
        if !token_ok || manifest.is_empty() || manifest.len() > MAX_MANIFEST_BYTES {
            return Err(GameSourceError::Unavailable("Ungültige Antwort: Download hat eine unerwartete Form".into()));
        }
        Ok(ServerDownload { version: body.version, file, url: format!("{}{DOWNLOAD_PATH}{token}", self.base), manifest })
    }

    /// RFC 7009, bestmöglich: Fehler werden bewusst ignoriert (abgemeldet wird lokal in jedem Fall).
    pub fn revoke(&self, token: &str) {
        let _ = self
            .http
            .post(format!("{}/api/account/oauth/revoke", self.base))
            .timeout(Duration::from_secs(5))
            .form(&[("token", token), ("client_id", CLIENT_ID)])
            .send();
    }
}

// ------------------------------------------------------------------------------------------------ Tokenspeicher

/// Was im Anmeldedatenspeicher des Betriebssystems liegt (als ein JSON-Wert, deutlich unter dem Windows-Limit von 2,5 KB).
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredLogin {
    pub refresh_token: String,
    pub access_token: String,
    pub access_expires_at: i64,
    pub username: String,
    pub display_name: Option<String>,
    /// Zeitpunkt der letzten erfolgreichen Server-Prüfung (Anmeldung oder Erneuerung); Grundlage der Offline-Frist.
    pub verified_at: i64,
}

impl std::fmt::Debug for StoredLogin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredLogin").field("username", &self.username).field("tokens", &"<verborgen>").finish()
    }
}

pub trait Vault: Send + Sync {
    fn load(&self) -> Result<Option<StoredLogin>, String>;
    fn save(&self, login: &StoredLogin) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

/// Anmeldeinformationsverwaltung von Windows (DPAPI, an das Benutzerkonto gebunden), Schlüsselbund unter macOS.
pub struct KeyringVault;

impl KeyringVault {
    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| format!("Anmeldedatenspeicher nicht verfügbar: {e}"))
    }
}

impl Vault for KeyringVault {
    fn load(&self) -> Result<Option<StoredLogin>, String> {
        match Self::entry()?.get_password() {
            Ok(text) => Ok(serde_json::from_str(&text).ok()), // unlesbarer Eintrag = nicht angemeldet
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("Anmeldedatenspeicher nicht lesbar: {e}")),
        }
    }
    fn save(&self, login: &StoredLogin) -> Result<(), String> {
        let text = serde_json::to_string(login).map_err(|e| e.to_string())?;
        Self::entry()?.set_password(&text).map_err(|e| format!("Anmeldung konnte nicht gespeichert werden: {e}"))
    }
    fn clear(&self) -> Result<(), String> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Gespeicherte Anmeldung konnte nicht gelöscht werden: {e}")),
        }
    }
}

// ------------------------------------------------------------------------------------------------ Dienst

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SignedOutReason {
    /// Der Server hat die Anmeldung beendet (abgelaufen, widerrufen, Passwort geändert).
    Expired,
    /// Zu lange offline: eine Prüfung beim Server ist nötig.
    OfflineExpired,
}

/// Zustand für die Oberfläche. Enthält nie ein Token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AuthStatus {
    SignedOut { reason: Option<SignedOutReason> },
    SignedIn { username: String, display_name: Option<String>, offline: bool },
}

impl AuthStatus {
    fn signed_in(login: &StoredLogin, offline: bool) -> Self {
        Self::SignedIn { username: login.username.clone(), display_name: login.display_name.clone(), offline }
    }
}

pub struct AuthService {
    vault: Box<dyn Vault>,
    client: AuthClient,
    /// Letzter bekannter Stand im Speicher: Schlägt das Schreiben in den Anmeldedatenspeicher fehl, geht ein bereits
    /// rotiertes Erneuerungstoken nicht verloren.
    cache: Mutex<Option<StoredLogin>>,
    /// Serialisiert Erneuerung, Anmeldung und Abmeldung (parallele Erneuerungen würden die Wiederverwendungserkennung auslösen).
    op: Mutex<()>,
    cancel: AtomicBool,
    login_running: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl AuthService {
    pub fn new(vault: Box<dyn Vault>, client: AuthClient) -> Self {
        Self { vault, client, cache: Mutex::new(None), op: Mutex::new(()), cancel: AtomicBool::new(false), login_running: AtomicBool::new(false) }
    }

    fn current(&self) -> Option<StoredLogin> {
        let mut cache = lock(&self.cache);
        if cache.is_none() {
            match self.vault.load() {
                Ok(v) => *cache = v,
                Err(e) => eprintln!("[auth] {e}"),
            }
        }
        cache.clone()
    }

    fn store(&self, login: &StoredLogin) {
        *lock(&self.cache) = Some(login.clone());
        if let Err(e) = self.vault.save(login) {
            eprintln!("[auth] {e}");
        }
    }

    fn drop_login(&self) -> Result<(), String> {
        *lock(&self.cache) = None;
        self.vault.clear()
    }

    /// Prüft den gespeicherten Zustand und erneuert das Zugriffstoken, falls nötig. Wird beim Start und regelmäßig aufgerufen.
    pub fn status(&self, now_ms: i64) -> AuthStatus {
        let _op = lock(&self.op);
        let Some(mut login) = self.current() else {
            return AuthStatus::SignedOut { reason: None };
        };
        if login.access_expires_at - now_ms > REFRESH_MARGIN_MS {
            return AuthStatus::signed_in(&login, false);
        }
        match self.client.refresh(&login.refresh_token) {
            Ok((access, refresh, expires_in)) => {
                login.access_token = access;
                login.refresh_token = refresh;
                login.access_expires_at = now_ms + expires_in * 1000;
                login.verified_at = now_ms;
                self.store(&login); // sofort sichern: das alte Erneuerungstoken ist serverseitig bereits ungültig
                AuthStatus::signed_in(&login, false)
            }
            Err(ServerError::Rejected) => {
                if let Err(e) = self.drop_login() {
                    eprintln!("[auth] {e}");
                }
                AuthStatus::SignedOut { reason: Some(SignedOutReason::Expired) }
            }
            Err(ServerError::Unavailable(why)) => {
                eprintln!("[auth] Server nicht erreichbar: {why}");
                if now_ms - login.verified_at <= OFFLINE_GRACE_MS {
                    AuthStatus::signed_in(&login, true)
                } else {
                    AuthStatus::SignedOut { reason: Some(SignedOutReason::OfflineExpired) }
                }
            }
        }
    }

    /// Spiel-Token für ein Spiel: erneuert bei Bedarf zuerst die Anmeldung, dann holt es das Token. Blockiert (Netzwerk).
    pub fn issue_game_token(&self, product_id: &str, now_ms: i64) -> Result<IssuedGameToken, GameTokenError> {
        match self.status(now_ms) {
            AuthStatus::SignedOut { .. } => return Err(GameTokenError::NotSignedIn),
            AuthStatus::SignedIn { offline: true, .. } => return Err(GameTokenError::Unavailable("Der Launcher ist offline.".into())),
            AuthStatus::SignedIn { .. } => {}
        }
        let _op = lock(&self.op);
        let Some(login) = self.current() else { return Err(GameTokenError::NotSignedIn) };
        match self.client.game_token(&login.access_token, product_id) {
            Ok(t) => Ok(t),
            Err(ServerError::Rejected) => Err(GameTokenError::NotSignedIn),
            Err(ServerError::Unavailable(why)) => Err(GameTokenError::Unavailable(why)),
        }
    }

    /// Führt `call` mit einem gültigen Zugriffstoken aus; erneuert die Anmeldung vorher bei Bedarf. Blockiert (Netzwerk).
    fn with_access<T>(&self, now_ms: i64, call: impl FnOnce(&AuthClient, &str) -> Result<T, GameSourceError>) -> Result<T, GameSourceError> {
        match self.status(now_ms) {
            AuthStatus::SignedOut { .. } => return Err(GameSourceError::NotSignedIn),
            AuthStatus::SignedIn { offline: true, .. } => return Err(GameSourceError::Unavailable("der Launcher ist offline".into())),
            AuthStatus::SignedIn { .. } => {}
        }
        let _op = lock(&self.op);
        let Some(login) = self.current() else { return Err(GameSourceError::NotSignedIn) };
        call(&self.client, &login.access_token)
    }

    /// Aktuelles Release eines Spiels auf der Website (Update-Prüfung).
    pub fn game_release(&self, product_id: &str, platform: &str, now_ms: i64) -> Result<ServerRelease, GameSourceError> {
        self.with_access(now_ms, |client, access| client.game_release(access, product_id, platform))
    }

    /// Download eines Spiels freigeben lassen (Installation, Update).
    pub fn game_download(&self, product_id: &str, platform: &str, now_ms: i64) -> Result<ServerDownload, GameSourceError> {
        self.with_access(now_ms, |client, access| client.game_download(access, product_id, platform))
    }

    pub fn cancel_login(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    /// Browser-Anmeldung. `open` öffnet die übergebene Adresse im Systembrowser. Blockiert bis zum Ergebnis (höchstens 5 Minuten).
    pub fn login(&self, open: impl FnOnce(&str) -> Result<(), String>, now_ms: impl Fn() -> i64) -> Result<AuthStatus, String> {
        if self.login_running.swap(true, Ordering::SeqCst) {
            return Err("Die Anmeldung läuft bereits.".into());
        }
        let result = self.login_inner(open, &now_ms);
        self.login_running.store(false, Ordering::SeqCst);
        result
    }

    fn login_inner(&self, open: impl FnOnce(&str) -> Result<(), String>, now_ms: &impl Fn() -> i64) -> Result<AuthStatus, String> {
        self.cancel.store(false, Ordering::SeqCst);
        let verifier = random_b64(32)?;
        let state = random_b64(24)?;
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Lokaler Anmeldeport nicht verfügbar: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        open(&authorize_url(&self.client.base, &redirect_uri, &state, &code_challenge(&verifier))?)?;

        let code = wait_for_callback(&listener, &state, &self.cancel, LOGIN_TIMEOUT).map_err(|e| match e {
            CallbackError::Denied => "Die Anmeldung wurde im Browser abgebrochen.".to_string(),
            CallbackError::Cancelled => "Die Anmeldung wurde abgebrochen.".to_string(),
            CallbackError::TimedOut => "Zeitüberschreitung: Die Anmeldung im Browser wurde nicht abgeschlossen.".to_string(),
            CallbackError::Io(e) => format!("Anmeldung fehlgeschlagen: {e}"),
        })?;
        drop(listener);

        let _op = lock(&self.op);
        let describe = |e: ServerError| match e {
            ServerError::Rejected => "Der Server hat die Anmeldung abgelehnt. Bitte versuche es noch einmal.".to_string(),
            ServerError::Unavailable(why) => format!("Der Server ist nicht erreichbar ({why}). Bitte prüfe deine Internetverbindung."),
        };
        let (access, refresh, expires_in) = self.client.exchange_code(&code, &verifier, &redirect_uri).map_err(describe)?;
        let (username, display_name) = self.client.me(&access).map_err(describe)?;
        let now = now_ms();
        let login = StoredLogin { refresh_token: refresh, access_token: access, access_expires_at: now + expires_in * 1000, username, display_name, verified_at: now };
        self.store(&login);
        Ok(AuthStatus::signed_in(&login, false))
    }

    /// Meldet ab: widerruft die Anmeldung beim Server (bestmöglich) und löscht sie lokal in jedem Fall.
    pub fn logout(&self) -> Result<(), String> {
        let _op = lock(&self.op);
        if let Some(login) = self.current() {
            self.client.revoke(&login.refresh_token);
        }
        self.drop_login()
    }
}

// ------------------------------------------------------------------------------------------------ Tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::VecDeque,
        io::{BufRead, BufReader},
        sync::Arc,
    };

    #[derive(Default)]
    struct MemoryVault(Mutex<Option<StoredLogin>>, Mutex<bool>);
    impl Vault for Arc<MemoryVault> {
        fn load(&self) -> Result<Option<StoredLogin>, String> {
            Ok(lock(&self.0).clone())
        }
        fn save(&self, login: &StoredLogin) -> Result<(), String> {
            if *lock(&self.1) {
                return Err("voll".into());
            }
            *lock(&self.0) = Some(login.clone());
            Ok(())
        }
        fn clear(&self) -> Result<(), String> {
            *lock(&self.0) = None;
            Ok(())
        }
    }

    /// Minimaler HTTP-Server: beantwortet nacheinander die vorbereiteten Antworten und merkt sich die Anfragen.
    struct Mock {
        base: String,
        requests: Arc<Mutex<Vec<String>>>,
    }
    fn mock(responses: Vec<(u16, &'static str)>) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        let mut queue: VecDeque<_> = responses.into();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = v.trim().parse().unwrap_or(0);
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0u8; length];
                let _ = reader.read_exact(&mut body);
                log.lock().unwrap().push(format!("{head}\n{}", String::from_utf8_lossy(&body)));
                let (status, text) = queue.pop_front().unwrap_or((500, "{}"));
                let _ = write!(stream, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            }
        });
        Mock { base, requests }
    }

    const TOKENS: &str = r#"{"token_type":"Bearer","access_token":"ACCESS-2","expires_in":3600,"refresh_token":"REFRESH-2","scope":"account:read"}"#;
    const NOW: i64 = 1_800_000_000_000;

    fn stored(access_left_ms: i64, verified_ago_ms: i64) -> StoredLogin {
        StoredLogin {
            refresh_token: "REFRESH-1".into(),
            access_token: "ACCESS-1".into(),
            access_expires_at: NOW + access_left_ms,
            username: "ada".into(),
            display_name: Some("Ada".into()),
            verified_at: NOW - verified_ago_ms,
        }
    }

    fn service(base: &str, login: Option<StoredLogin>) -> (AuthService, Arc<MemoryVault>) {
        let vault = Arc::new(MemoryVault::default());
        *lock(&vault.0) = login;
        (AuthService::new(Box::new(vault.clone()), AuthClient::new(base).unwrap()), vault)
    }

    #[test]
    fn pkce_matches_the_rfc_7636_test_vector() {
        assert_eq!(code_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn random_values_have_the_expected_shape_and_differ() {
        let (a, b) = (random_b64(32).unwrap(), random_b64(32).unwrap());
        assert_eq!(a.len(), 43);
        assert_ne!(a, b);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
    }

    #[test]
    fn authorize_url_carries_exactly_the_agreed_parameters() {
        let u = url::Url::parse(&authorize_url("https://grimoire-interactive.de", "http://127.0.0.1:5555/callback", "S", "C").unwrap()).unwrap();
        assert_eq!(u.path(), "/account/authorize");
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:5555/callback");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!((q["state"].as_str(), q["code_challenge"].as_str()), ("S", "C"));
        assert_eq!(q.len(), 4); // never the verifier
    }

    fn get(port: u16, target: &str, host: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(s, "GET {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn callback_accepts_only_the_right_host_path_and_state_and_ignores_noise() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let cancel = AtomicBool::new(false);
        let waiter = thread::spawn(move || wait_for_callback(&listener, "STATE", &cancel, Duration::from_secs(10)));
        assert!(get(port, "/favicon.ico", &format!("127.0.0.1:{port}")).starts_with("HTTP/1.1 404"));
        assert!(get(port, "/callback?code=X&state=STATE", &format!("evil.test:{port}")).starts_with("HTTP/1.1 400")); // DNS-Rebinding
        assert!(get(port, "/callback?code=X&state=WRONG", &format!("127.0.0.1:{port}")).starts_with("HTTP/1.1 400"));
        assert!(get(port, "/callback?error=access_denied&state=WRONG", &format!("127.0.0.1:{port}")).starts_with("HTTP/1.1 400")); // fremder Abbruch zählt nicht
        assert!(get(port, "/callback?state=STATE", &format!("127.0.0.1:{port}")).starts_with("HTTP/1.1 400")); // ohne Code
        let ok = get(port, "/callback?code=THE-CODE&state=STATE", &format!("127.0.0.1:{port}"));
        assert!(ok.starts_with("HTTP/1.1 200") && ok.contains("Content-Security-Policy") && !ok.contains("THE-CODE"));
        assert_eq!(waiter.join().unwrap(), Ok("THE-CODE".to_string()));
    }

    #[test]
    fn callback_reports_denial_cancel_and_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let cancel = AtomicBool::new(false);
        let waiter = thread::spawn(move || wait_for_callback(&listener, "STATE", &cancel, Duration::from_secs(10)));
        get(port, "/callback?error=access_denied&state=STATE", &format!("127.0.0.1:{port}"));
        assert_eq!(waiter.join().unwrap(), Err(CallbackError::Denied));

        let l2 = TcpListener::bind("127.0.0.1:0").unwrap();
        assert_eq!(wait_for_callback(&l2, "S", &AtomicBool::new(true), Duration::from_secs(10)), Err(CallbackError::Cancelled));
        assert_eq!(wait_for_callback(&l2, "S", &AtomicBool::new(false), Duration::from_millis(120)), Err(CallbackError::TimedOut));
    }

    #[test]
    fn full_login_exchanges_the_code_with_pkce_and_stores_the_login() {
        let server = mock(vec![(200, TOKENS), (200, r#"{"account":{"username":"ada","displayName":"Ada L."}}"#)]);
        let (svc, vault) = service(&server.base, None);
        let status = svc
            .login(
                |url| {
                    // der „Browser“: ruft die Rückkehradresse mit Code und state auf
                    let u = url::Url::parse(url).unwrap();
                    let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
                    let redirect = url::Url::parse(&q["redirect_uri"]).unwrap();
                    let (port, state) = (redirect.port().unwrap(), q["state"].clone());
                    thread::spawn(move || get(port, &format!("/callback?code=CODE-1&state={state}"), &format!("127.0.0.1:{port}")));
                    Ok(())
                },
                || NOW,
            )
            .unwrap();
        assert_eq!(status, AuthStatus::SignedIn { username: "ada".into(), display_name: Some("Ada L.".into()), offline: false });
        let saved = lock(&vault.0).clone().unwrap();
        assert_eq!((saved.refresh_token.as_str(), saved.access_token.as_str()), ("REFRESH-2", "ACCESS-2"));
        assert_eq!(saved.access_expires_at, NOW + 3_600_000);
        let reqs = server.requests.lock().unwrap();
        assert!(reqs[0].starts_with("POST /api/account/oauth/token"));
        for needle in ["grant_type=authorization_code", "client_id=grimoire-launcher", "code=CODE-1", "code_verifier=", "redirect_uri=http%3A%2F%2F127.0.0.1%3A"] {
            assert!(reqs[0].contains(needle), "{needle}");
        }
        assert!(reqs[1].starts_with("GET /api/account/me"));
        assert!(reqs[1].to_ascii_lowercase().contains("authorization: bearer access-2"));
    }

    #[test]
    fn login_denied_in_the_browser_stores_nothing() {
        let server = mock(vec![]);
        let (svc, vault) = service(&server.base, None);
        let err = svc
            .login(
                |url| {
                    let q: std::collections::HashMap<_, _> = url::Url::parse(url).unwrap().query_pairs().into_owned().collect();
                    let port = url::Url::parse(&q["redirect_uri"]).unwrap().port().unwrap();
                    let state = q["state"].clone();
                    thread::spawn(move || get(port, &format!("/callback?error=access_denied&state={state}"), &format!("127.0.0.1:{port}")));
                    Ok(())
                },
                || NOW,
            )
            .unwrap_err();
        assert!(err.contains("abgebrochen"));
        assert!(lock(&vault.0).is_none());
        assert!(server.requests.lock().unwrap().is_empty());
    }

    #[test]
    fn status_without_login_is_signed_out_and_never_contacts_the_server() {
        let server = mock(vec![]);
        let (svc, _) = service(&server.base, None);
        assert_eq!(svc.status(NOW), AuthStatus::SignedOut { reason: None });
        assert!(server.requests.lock().unwrap().is_empty());
    }

    #[test]
    fn a_still_valid_access_token_needs_no_network() {
        let server = mock(vec![]);
        let (svc, _) = service(&server.base, Some(stored(30 * 60 * 1000, 1000)));
        assert_eq!(svc.status(NOW), AuthStatus::SignedIn { username: "ada".into(), display_name: Some("Ada".into()), offline: false });
        assert!(server.requests.lock().unwrap().is_empty());
    }

    #[test]
    fn an_expiring_access_token_is_refreshed_and_the_rotated_refresh_token_is_saved() {
        let server = mock(vec![(200, TOKENS)]);
        let (svc, vault) = service(&server.base, Some(stored(60_000, 3_000_000)));
        assert!(matches!(svc.status(NOW), AuthStatus::SignedIn { offline: false, .. }));
        let saved = lock(&vault.0).clone().unwrap();
        assert_eq!((saved.refresh_token.as_str(), saved.verified_at), ("REFRESH-2", NOW));
        assert!(server.requests.lock().unwrap()[0].contains("refresh_token=REFRESH-1"));
    }

    #[test]
    fn a_rotated_refresh_token_survives_a_failing_vault_in_memory() {
        let server = mock(vec![(200, TOKENS), (200, TOKENS)]);
        let (svc, vault) = service(&server.base, Some(stored(0, 0)));
        *lock(&vault.1) = true; // Speicher nicht beschreibbar
        assert!(matches!(svc.status(NOW), AuthStatus::SignedIn { .. }));
        // der Zwischenspeicher hält das neue Token; die zweite Erneuerung (Token abgelaufen) benutzt es, nicht das alte
        assert!(matches!(svc.status(NOW + 4_000_000), AuthStatus::SignedIn { .. }));
        assert!(server.requests.lock().unwrap()[1].contains("refresh_token=REFRESH-2"));
    }

    #[test]
    fn a_rejected_refresh_signs_out_and_deletes_the_stored_login() {
        let server = mock(vec![(400, r#"{"error":"invalid_grant"}"#)]);
        let (svc, vault) = service(&server.base, Some(stored(0, 0)));
        assert_eq!(svc.status(NOW), AuthStatus::SignedOut { reason: Some(SignedOutReason::Expired) });
        assert!(lock(&vault.0).is_none());
        assert_eq!(svc.status(NOW), AuthStatus::SignedOut { reason: None });
    }

    #[test]
    fn offline_keeps_the_user_in_for_14_days_after_the_last_check_and_not_longer() {
        for (why, response) in [("5xx", (503, "{}")), ("429", (429, "{}"))] {
            let server = mock(vec![response]);
            let (svc, vault) = service(&server.base, Some(stored(0, OFFLINE_GRACE_MS - 1000)));
            assert!(matches!(svc.status(NOW), AuthStatus::SignedIn { offline: true, .. }), "{why}");
            assert!(lock(&vault.0).is_some()); // nichts gelöscht: zurück im Netz geht es ohne neue Anmeldung weiter
        }
        let server = mock(vec![(503, "{}")]);
        let (svc, vault) = service(&server.base, Some(stored(0, OFFLINE_GRACE_MS + 1000)));
        assert_eq!(svc.status(NOW), AuthStatus::SignedOut { reason: Some(SignedOutReason::OfflineExpired) });
        assert!(lock(&vault.0).is_some());
        // Server komplett unerreichbar (Verbindung abgelehnt)
        let (svc, _) = service("http://127.0.0.1:1", Some(stored(0, 1000)));
        assert!(matches!(svc.status(NOW), AuthStatus::SignedIn { offline: true, .. }));
    }

    #[test]
    fn logout_revokes_on_the_server_and_always_clears_locally() {
        let server = mock(vec![(200, "{}")]);
        let (svc, vault) = service(&server.base, Some(stored(1_000_000, 0)));
        svc.logout().unwrap();
        assert!(lock(&vault.0).is_none());
        let req = server.requests.lock().unwrap()[0].clone();
        assert!(req.starts_with("POST /api/account/oauth/revoke") && req.contains("token=REFRESH-1"));
        assert_eq!(svc.status(NOW), AuthStatus::SignedOut { reason: None });
        // Server nicht erreichbar: lokal wird trotzdem gelöscht
        let (svc, vault) = service("http://127.0.0.1:1", Some(stored(1_000_000, 0)));
        svc.logout().unwrap();
        assert!(lock(&vault.0).is_none());
    }

    const RELEASE: &str = r#"{"productId":"grimoire.thalmyra","title":"THALMYRA","version":"v0.4.8","publishedAt":"2026-12-30T10:00:00.000Z","owned":true,"file":{"id":"windows","name":"thalmyra-windows-x64.zip","size":74497525,"sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}}"#;
    const DOWNLOAD: &str = r#"{"productId":"grimoire.thalmyra","version":"v0.4.8","expiresAt":"2026-12-30T12:05:00.000Z","file":{"id":"windows","name":"thalmyra-windows-x64.zip","size":74497525,"sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","url":"/api/account/downloads/file?t=abc-DEF_123.sig"},"manifest":"{\"payload\":\"{}\"}"}"#;

    #[test]
    fn game_release_passes_on_the_patch_notes_of_the_website() {
        // Die Attrappe verlangt Texte, die den Test überdauern.
        let with_notes: &'static str = RELEASE.replacen('{', r#"{"notes":"  ## Neu\n- Schmiede\n","#, 1).leak();
        let blank: &'static str = RELEASE.replacen('{', r#"{"notes":"   ","#, 1).leak();
        let server = mock(vec![(200, with_notes), (200, blank)]);
        let (svc, _) = service(&server.base, Some(stored(3_600_000, 0)));
        assert_eq!(svc.game_release("grimoire.thalmyra", "windows", NOW).unwrap().notes.as_deref(), Some("## Neu\n- Schmiede"));
        assert_eq!(svc.game_release("grimoire.thalmyra", "windows", NOW).unwrap().notes, None, "leerer Text zählt als keiner");
    }

    #[test]
    fn game_release_and_download_use_the_access_token_and_keep_the_link_on_the_account_server() {
        let server = mock(vec![(200, RELEASE), (200, DOWNLOAD)]);
        let (svc, _) = service(&server.base, Some(stored(3_600_000, 0)));
        let release = svc.game_release("grimoire.thalmyra", "windows", NOW).unwrap();
        assert_eq!((release.version.as_str(), release.owned, release.file.size), ("v0.4.8", true, 74_497_525));
        assert_eq!(release.file.name, "thalmyra-windows-x64.zip");
        assert_eq!(release.notes, None, "ein Server ohne Patchnotizen bleibt gültig");
        let download = svc.game_download("grimoire.thalmyra", "windows", NOW).unwrap();
        assert_eq!(download.url, format!("{}/api/account/downloads/file?t=abc-DEF_123.sig", server.base));
        assert_eq!(download.manifest, r#"{"payload":"{}"}"#);
        assert!(!format!("{download:?}").contains("abc-DEF"), "der Link taucht in keiner Debug-Ausgabe auf");
        let log = server.requests.lock().unwrap();
        assert!(log[0].starts_with("GET /api/account/games/release?productId=grimoire.thalmyra&platform=windows "));
        assert!(log[0].to_ascii_lowercase().contains("authorization: bearer access-1"));
        assert!(log[1].starts_with("POST /api/account/games/download ") && log[1].contains(r#""productId":"grimoire.thalmyra""#) && log[1].contains(r#""platform":"windows""#));
    }

    #[test]
    fn game_source_answers_are_classified_and_unexpected_shapes_are_refused() {
        let ask = |status: u16, body: &'static str| {
            let server = mock(vec![(status, body)]);
            let (svc, _) = service(&server.base, Some(stored(3_600_000, 0)));
            svc.game_download("grimoire.thalmyra", "windows", NOW).map(|d| d.url)
        };
        assert_eq!(ask(401, "{}").unwrap_err(), GameSourceError::NotSignedIn);
        assert_eq!(ask(403, r#"{"error":"not_owned"}"#).unwrap_err(), GameSourceError::NotOwned);
        assert_eq!(ask(404, r#"{"error":"no_release"}"#).unwrap_err(), GameSourceError::NoRelease);
        assert!(matches!(ask(429, "{}").unwrap_err(), GameSourceError::Unavailable(_)));
        assert!(matches!(ask(503, "{}").unwrap_err(), GameSourceError::Unavailable(_)));
        assert!(matches!(ask(200, "kein json").unwrap_err(), GameSourceError::Unavailable(_)));
        // Ein Link, der nicht auf die Datei-Auslieferung des Kontoservers zeigt, wird nie verwendet.
        for bad in [
            DOWNLOAD.replace("/api/account/downloads/file?t=abc-DEF_123.sig", "https://evil.test/x.zip"),
            DOWNLOAD.replace("/api/account/downloads/file?t=abc-DEF_123.sig", "//evil.test/api/account/downloads/file?t=x"),
            DOWNLOAD.replace("/api/account/downloads/file?t=abc-DEF_123.sig", "/api/account/downloads/file?t=a&next=//evil.test"),
            DOWNLOAD.replace("/api/account/downloads/file?t=abc-DEF_123.sig", "/api/account/downloads/file?t="),
            DOWNLOAD.replace("thalmyra-windows-x64.zip", "..\\\\..\\\\evil.exe"),
            DOWNLOAD.replace("thalmyra-windows-x64.zip", "a/b.zip"),
            DOWNLOAD.replace("thalmyra-windows-x64.zip", "x.zip:stream"),
            DOWNLOAD.replace("v0.4.8", "../v1"),
            DOWNLOAD.replace("74497525", "0"),
            DOWNLOAD.replace("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "xyz"),
            DOWNLOAD.replace(r#""manifest":"{\"payload\":\"{}\"}""#, r#""manifest":"""#),
        ] {
            let leaked: &'static str = Box::leak(bad.into_boxed_str());
            assert!(matches!(ask(200, leaked), Err(GameSourceError::Unavailable(_))), "{leaked}");
        }
        assert!(ask(200, DOWNLOAD).is_ok());
    }

    #[test]
    fn game_source_needs_a_login_and_does_not_guess_while_offline() {
        let server = mock(vec![]);
        let (svc, _) = service(&server.base, None);
        assert_eq!(svc.game_release("grimoire.thalmyra", "windows", NOW).unwrap_err(), GameSourceError::NotSignedIn);
        assert!(server.requests.lock().unwrap().is_empty());
        // Zugriffstoken abgelaufen, Server nicht erreichbar: innerhalb der Offline-Frist angemeldet, aber kein Download.
        let (offline, _) = service("http://127.0.0.1:9", Some(stored(0, 1000)));
        assert!(matches!(offline.game_download("grimoire.thalmyra", "windows", NOW).unwrap_err(), GameSourceError::Unavailable(_)));
    }

    #[test]
    fn plain_http_is_refused_outside_local_debug_use_and_status_never_serialises_tokens() {
        assert!(AuthClient::new("http://grimoire-interactive.de").is_err());
        assert!(AuthClient::new("https://grimoire-interactive.de/").is_ok());
        let json = serde_json::to_string(&AuthStatus::signed_in(&stored(0, 0), true)).unwrap();
        assert_eq!(json, r#"{"state":"signedIn","username":"ada","displayName":"Ada","offline":true}"#);
        assert!(!json.contains("REFRESH") && !json.contains("ACCESS"));
        assert_eq!(serde_json::to_string(&AuthStatus::SignedOut { reason: Some(SignedOutReason::OfflineExpired) }).unwrap(), r#"{"state":"signedOut","reason":"offlineExpired"}"#);
        assert!(!format!("{:?}", stored(0, 0)).contains("REFRESH"));
    }
}
