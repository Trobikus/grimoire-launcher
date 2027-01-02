//! Anbindung an die öffentliche GitHub-Releases-API.
//!
//! Ohne eigene Datenbank: Der Launcher liest `releases/latest` eines Repos,
//! wählt daraus das Asset passend zum Betriebssystem (Dateinamenskonvention)
//! und liefert die Download-URL. Ergebnisse werden kurz gecacht, damit die
//! Start-Prüfung mehrerer Spiele das Rate-Limit (60 Anfragen/Stunde pro IP)
//! nicht unnötig belastet.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

const API_BASE: &str = "https://api.github.com/repos";
/// Wie lange ein Release-Ergebnis als frisch gilt.
const CACHE_TTL: Duration = Duration::from_secs(600);
/// GitHub verlangt einen User-Agent; sonst antwortet die API mit 403.
const USER_AGENT: &str = concat!("Grimoire-Launcher/", env!("CARGO_PKG_VERSION"));

/// Ein Release-Asset (Datei) mit Download-URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetInfo {
    pub name: String,
    pub size: u64,
    pub url: String,
    /// SHA-256 (Kleinbuchstaben-Hex) laut GitHub (`digest`), falls GitHub ihn liefert.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// Neueste stabile Version eines Repos samt ausgewähltem Asset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseInfo {
    pub tag: String,
    pub name: Option<String>,
    pub published_at: Option<String>,
    pub asset: Option<AssetInfo>,
    pub asset_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsKind {
    Windows,
    Linux,
    MacOS,
}

pub fn current_os() -> OsKind {
    if cfg!(target_os = "windows") {
        OsKind::Windows
    } else if cfg!(target_os = "macos") {
        OsKind::MacOS
    } else {
        OsKind::Linux
    }
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: Option<String>,
    name: Option<String>,
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: Option<String>,
    size: Option<u64>,
    browser_download_url: Option<String>,
    /// Von GitHub berechnete Prüfsumme, Format `sha256:<hex>`.
    digest: Option<String>,
}

/// Liest `sha256:<64 Hex-Zeichen>` aus dem GitHub-Feld `digest`; alles andere wird ignoriert.
pub fn parse_sha256_digest(digest: Option<&str>) -> Option<String> {
    let hex = digest?.trim().strip_prefix("sha256:")?.to_ascii_lowercase();
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

impl GhRelease {
    /// Zerlegt die GitHub-Antwort in Release-Metadaten und nutzbare Assets.
    /// Assets ohne Namen oder Download-URL werden aussortiert.
    fn into_parts(self) -> Result<(ReleaseInfo, Vec<AssetInfo>), String> {
        let tag = self.tag_name.filter(|t| !t.trim().is_empty()).ok_or("Release ohne Versions-Tag (tag_name).")?;
        let assets: Vec<AssetInfo> = self
            .assets
            .into_iter()
            .filter_map(|a| {
                let name = a.name.filter(|n| !n.trim().is_empty())?;
                let url = a.browser_download_url?;
                let sha256 = parse_sha256_digest(a.digest.as_deref());
                Some(AssetInfo { name, size: a.size.unwrap_or(0), url, sha256 })
            })
            .collect();
        let meta = ReleaseInfo {
            tag,
            name: self.name.filter(|n| !n.trim().is_empty()),
            published_at: self.published_at,
            asset: None,
            asset_count: assets.len(),
        };
        Ok((meta, assets))
    }
}

// ------------------------------------------------------------------- Cache

struct CachedRelease {
    info: ReleaseInfo,
    fetched_at: Instant,
}

fn cache() -> &'static Mutex<HashMap<String, CachedRelease>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedRelease>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_key(owner: &str, name: &str, pattern: Option<&str>) -> String {
    format!("{owner}/{name}?{}", pattern.unwrap_or("*"))
}

/// Holt das neueste Release und wählt das OS-passende Asset aus.
/// `use_cache` erlaubt den Umweg über den 10-Minuten-Cache (Cache-Schlüssel
/// enthält das Muster; im Cache liegt nur die bereits ausgewählte Antwort).
pub fn fetch_latest(owner: &str, name: &str, pattern: Option<&str>, use_cache: bool) -> Result<ReleaseInfo, String> {
    let owner = owner.trim();
    let name = name.trim();
    if owner.is_empty() || name.is_empty() {
        return Err("Repo-Eigentümer und Repo-Name dürfen nicht leer sein.".into());
    }
    let key = cache_key(owner, name, pattern);
    if use_cache
        && let Ok(map) = cache().lock()
        && let Some(hit) = map.get(&key)
        && hit.fetched_at.elapsed() < CACHE_TTL
    {
        return Ok(hit.info.clone());
    }

    let (mut info, assets) = fetch_raw_assets(owner, name)?;
    let selected = select_asset(&assets, pattern, current_os())?.clone();
    info.asset = Some(selected);
    if let Ok(mut map) = cache().lock() {
        map.insert(key, CachedRelease { info: info.clone(), fetched_at: Instant::now() });
    }
    Ok(info)
}

// ------------------------------------------------------- Asset-Auswahl

/// Schlüsselwörter, an denen ein Asset dem jeweiligen Betriebssystem zugeordnet wird.
fn os_keywords(os: OsKind) -> &'static [&'static str] {
    match os {
        OsKind::Windows => &["windows", "win-x64", "win-x86", "win64", "win32", "-win-", "x86_64-pc-windows", ".exe"],
        OsKind::Linux => &["linux", "appimage", ".deb", ".rpm"],
        OsKind::MacOS => &["macos", "mac-os", "darwin", "-mac-", "osx"],
    }
}

/// Dateinamen, die nie ein Installations-Asset sind (Quellpakete, Signaturen, …).
const EXCLUDE_KEYWORDS: [&str; 12] =
    ["source", "checksum", "sha256", "sha512", ".sig", ".sbom", "sigstore", "keyring", ".txt", ".json", ".yml", ".yaml"];

fn is_excluded(name_lower: &str) -> bool {
    EXCLUDE_KEYWORDS.iter().any(|k| name_lower.contains(k))
}

/// Nicht unterstützte Paketformate, die aus der automatischen Auswahl ausgeschlossen werden.
fn is_unsupported_format(name_lower: &str) -> bool {
    name_lower.ends_with(".msi") || name_lower.ends_with(".msix") || name_lower.ends_with(".dmg")
}

/// Bevorzugte Architektur-Schlüsselwörter (erstes Match gewinnt vor dem anderen Ende).
fn preferred_arch_keywords(os: OsKind) -> &'static [&'static str] {
    if cfg!(target_arch = "aarch64") {
        &["aarch64", "arm64"]
    } else if os == OsKind::MacOS {
        // Intel-Macs ausnehmen, aber Apple-Silicon nicht ausschließen.
        &["aarch64", "arm64", "universal", ""]
    } else {
        &["x64", "x86_64", "amd64"]
    }
}

fn other_os_keywords(os: OsKind) -> Vec<&'static str> {
    let all = [OsKind::Windows, OsKind::Linux, OsKind::MacOS];
    all.into_iter().filter(|&o| o != os).flat_map(|o| os_keywords(o).iter().copied()).collect()
}

/// Wählt aus den Assets das passendste für das Betriebssystem (oder per `pattern`).
///
/// Mit `pattern` (Teilstring, Groß-/Kleinschreibung egal) gewinnt das erste
/// passende Asset (ausgenommen Junk wie Signaturen/Prüfsummen). Ohne Muster:
/// Asset muss ein Schlüsselwort des Ziel-OS im Namen tragen, keines eines fremden
/// OS und kein nicht unterstütztes Format (.msi/.dmg) sein; bevorzugt wird die
/// eigene CPU-Architektur, dann der kürzeste Name (stabile Wahl).
pub fn select_asset<'a>(assets: &'a [AssetInfo], pattern: Option<&str>, os: OsKind) -> Result<&'a AssetInfo, String> {
    if assets.is_empty() {
        return Err("Das Release enthält keine Dateien (Assets).".into());
    }
    if let Some(pattern) = pattern.map(str::trim).filter(|p| !p.is_empty()) {
        let pattern_lower = pattern.to_lowercase();
        return assets
            .iter()
            .filter(|a| !is_excluded(&a.name.to_lowercase()))
            .find(|a| a.name.to_lowercase().contains(&pattern_lower))
            .ok_or_else(|| no_match_error(assets, &format!("Kein Asset passt zum Muster „{pattern}“.")));
    }

    let own = os_keywords(os);
    let foreign = other_os_keywords(os);
    let usable: Vec<&AssetInfo> = assets
        .iter()
        .filter(|a| !is_excluded(&a.name.to_lowercase()))
        .filter(|a| !is_unsupported_format(&a.name.to_lowercase()))
        .filter(|a| {
            let n = a.name.to_lowercase();
            own.iter().any(|k| n.contains(k)) && !foreign.iter().any(|k| n.contains(k))
        })
        .collect();

    if usable.is_empty() {
        return Err(no_match_error(
            assets,
            &format!(
                "Kein Asset passt zu diesem Betriebssystem. Benenne die Release-Datei nach dem Muster (z. B. „…-{}-…“) oder setze ein Asset-Muster.",
                match os {
                    OsKind::Windows => "windows",
                    OsKind::Linux => "linux",
                    OsKind::MacOS => "macos",
                }
            ),
        ));
    }

    let arch = preferred_arch_keywords(os);
    let arch_mismatch: [&str; 3] = if cfg!(target_arch = "aarch64") { ["x64", "x86_64", "amd64"] } else { ["aarch64", "arm64", ""] };
    // Höchste Architektur-Punktzahl, dann kürzester Name (stabile, nachvollziehbare Wahl).
    let winner = usable
        .iter()
        .max_by_key(|a| {
            let n = a.name.to_lowercase();
            (
                if arch.iter().any(|k| !k.is_empty() && n.contains(k)) {
                    2u8
                } else if arch_mismatch.iter().any(|k| !k.is_empty() && n.contains(k)) {
                    0u8
                } else {
                    1u8
                },
                usize::MAX - a.name.len(),
            )
        })
        .expect("usable is non-empty");
    Ok(winner)
}

fn no_match_error(assets: &[AssetInfo], reason: &str) -> String {
    let names: Vec<String> = assets.iter().map(|a| format!("  - {}", a.name)).collect();
    format!("{reason}\nVerfügbare Assets:\n{}", names.join("\n"))
}

/// Vollständiger Abruf: neuestes Release holen und Asset auswählen (immer ohne Cache,
/// damit unmittelbar vor dem Download die wirklich aktuelle Version gilt).
#[allow(dead_code)]
pub fn latest_with_asset(owner: &str, name: &str, pattern: Option<&str>) -> Result<(ReleaseInfo, AssetInfo), String> {
    latest_with_manifest(owner, name, pattern).map(|(info, asset, _)| (info, asset))
}

/// Wie [`latest_with_asset`], liefert zusätzlich das signierte Manifest-Asset `<asset>.manifest.json`, falls vorhanden.
pub fn latest_with_manifest(
    owner: &str,
    name: &str,
    pattern: Option<&str>,
) -> Result<(ReleaseInfo, AssetInfo, Option<AssetInfo>), String> {
    let (mut info, assets) = fetch_raw_assets(owner, name)?;
    let selected = select_asset(&assets, pattern, current_os())?.clone();
    let manifest_name = format!("{}.manifest.json", selected.name).to_lowercase();
    let manifest = assets.iter().find(|a| a.name.to_lowercase() == manifest_name).cloned();
    info.asset = Some(selected.clone());
    Ok((info, selected, manifest))
}

/// (Release-Metadaten, Assets) direkt von der API – gemeinsame Basis für Cache- und Frisch-Abruf.
fn fetch_raw_assets(owner: &str, name: &str) -> Result<(ReleaseInfo, Vec<AssetInfo>), String> {
    let (owner, name) = (owner.trim(), name.trim());
    // Einzige Stelle, die den API-Pfad baut: nur echte GitHub-Bezeichner, damit nichts den Pfad verlassen kann.
    if !crate::model::valid_repo_ident(owner) || !crate::model::valid_repo_ident(name) {
        return Err(format!("Ungültiger Repository-Bezeichner: \"{owner}/{name}\""));
    }
    let url = format!("{API_BASE}/{owner}/{name}/releases/latest");
    let client = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("HTTP-Client konnte nicht gestartet werden: {e}"))?;
    let response = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("GitHub-API nicht erreichbar: {e}"))?;
    match response.status() {
        reqwest::StatusCode::OK => {}
        reqwest::StatusCode::NOT_FOUND => {
            return Err(format!("Repository oder Releases nicht gefunden: {owner}/{name}. Existiert das Repo und hat es ein veröffentlichtes Release?"));
        }
        reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::TOO_MANY_REQUESTS => {
            return Err("GitHub-Rate-Limit erreicht (60 Anfragen/Stunde ohne Login). Bitte in ein paar Minuten erneut versuchen.".into());
        }
        status => {
            return Err(format!("GitHub-API antwortete mit {status}."));
        }
    }
    let release: GhRelease = response.json().map_err(|e| format!("GitHub-Antwort konnte nicht gelesen werden: {e}"))?;
    release.into_parts()
}

// ------------------------------------------------------- Patchnotizen

/// So viele Versionen zeigt die Spielansicht höchstens.
const NOTES_PER_REPO: usize = 10;
/// Längster Text einer Version; was darüber hinausgeht, wird abgeschnitten (mit Hinweis in der Oberfläche).
const MAX_NOTE_CHARS: usize = 20_000;
/// Obergrenze für die Antwort der Release-Liste.
const MAX_NOTES_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;

/// Patchnotizen einer Version: der Beschreibungstext ihres GitHub-Releases (Markdown, unverändert).
/// Die Oberfläche stellt ihn als reinen Text mit einfacher Formatierung dar, nie als HTML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseNote {
    pub tag: String,
    pub name: Option<String>,
    pub published_at: Option<String>,
    /// Leer, wenn das Release keinen Text hat.
    pub body: String,
    /// Der Text war länger als erlaubt und wurde gekürzt.
    pub truncated: bool,
}

#[derive(Debug, Deserialize)]
struct GhReleaseNote {
    tag_name: Option<String>,
    name: Option<String>,
    published_at: Option<String>,
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Liest die Antwort von `GET /repos/{owner}/{name}/releases` (neueste zuerst, wie GitHub sie liefert).
/// Entwürfe und Vorabversionen fehlen: Der Launcher installiert sie nie (`releases/latest` kennt sie nicht).
pub fn parse_release_notes(json: &[u8]) -> Result<Vec<ReleaseNote>, String> {
    let releases: Vec<GhReleaseNote> =
        serde_json::from_slice(json).map_err(|e| format!("GitHub-Antwort konnte nicht gelesen werden: {e}"))?;
    Ok(releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let tag = r.tag_name.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())?;
            let (body, truncated) = limit_note_text(&r.body.unwrap_or_default());
            Some(ReleaseNote {
                tag,
                name: r.name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()),
                published_at: r.published_at,
                body,
                truncated,
            })
        })
        .take(NOTES_PER_REPO)
        .collect())
}

/// Vereinheitlicht Zeilenenden, entfernt den Rand und kürzt an einer Zeichengrenze auf die erlaubte Länge.
/// Liefert den Text und ob gekürzt wurde.
pub fn limit_note_text(raw: &str) -> (String, bool) {
    let text = raw.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim();
    let truncated = text.chars().count() > MAX_NOTE_CHARS;
    (if truncated { text.chars().take(MAX_NOTE_CHARS).collect() } else { text.to_string() }, truncated)
}

/// Führt die Notizen der Website mit denen der GitHub-Releases zusammen, für Spiele, die der Launcher von der
/// Website lädt. `current` ist die Version, die die Website gerade ausliefert:
/// - Sie steht immer oben. Liefert die Website keinen Text mit, gilt der Text des gleichnamigen GitHub-Releases.
/// - GitHub-Versionen, die neuer sind als die der Website, fehlen: Der Launcher kann sie (noch) nicht installieren.
/// - Ältere GitHub-Versionen folgen als Verlauf.
pub fn merge_release_notes(current: Option<ReleaseNote>, github: Vec<ReleaseNote>) -> Vec<ReleaseNote> {
    use std::cmp::Ordering;
    let Some(mut current) = current else { return github };
    let mut older = Vec::new();
    for note in github {
        let order = crate::version::compare(&note.tag, &current.tag)
            .or_else(|| note.tag.eq_ignore_ascii_case(&current.tag).then_some(Ordering::Equal));
        match order {
            Some(Ordering::Equal) => {
                if current.body.is_empty() {
                    current.body = note.body;
                    current.truncated = note.truncated;
                }
                if current.name.is_none() {
                    current.name = note.name;
                }
                if current.published_at.is_none() {
                    current.published_at = note.published_at;
                }
            }
            Some(Ordering::Less) => older.push(note),
            // Neuer als die Website, oder nicht vergleichbar: gehört nicht in den Verlauf dieses Spiels.
            Some(Ordering::Greater) | None => {}
        }
    }
    std::iter::once(current).chain(older).take(NOTES_PER_REPO).collect()
}

/// Repo (`owner/name`, klein) -> Patchnotizen und Zeitpunkt des Abrufs.
type NotesCache = Mutex<HashMap<String, (Vec<ReleaseNote>, Instant)>>;

fn notes_cache() -> &'static NotesCache {
    static CACHE: OnceLock<NotesCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Die neuesten Versionen eines Repos mit ihren Patchnotizen (neueste zuerst). Ein Repo, das es öffentlich
/// nicht gibt oder das keine Releases hat, liefert eine leere Liste: Dann gibt es schlicht keine Patchnotizen.
/// Blockiert (Netzwerk); `use_cache` erlaubt den 10-Minuten-Cache.
pub fn fetch_release_notes(owner: &str, name: &str, use_cache: bool) -> Result<Vec<ReleaseNote>, String> {
    use std::io::Read;
    let (owner, name) = (owner.trim(), name.trim());
    if !crate::model::valid_repo_ident(owner) || !crate::model::valid_repo_ident(name) {
        return Err(format!("Ungültiger Repository-Bezeichner: \"{owner}/{name}\""));
    }
    let key = format!("{}/{}", owner.to_lowercase(), name.to_lowercase());
    if use_cache
        && let Ok(map) = notes_cache().lock()
        && let Some((notes, at)) = map.get(&key)
        && at.elapsed() < CACHE_TTL
    {
        return Ok(notes.clone());
    }
    // Etwas mehr holen, als gezeigt wird: Vorabversionen fallen noch heraus.
    let url = format!("{API_BASE}/{owner}/{name}/releases?per_page={}", NOTES_PER_REPO * 2);
    let client = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("HTTP-Client konnte nicht gestartet werden: {e}"))?;
    let response = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("GitHub ist nicht erreichbar: {e}"))?;
    let notes = match response.status() {
        reqwest::StatusCode::OK => {
            let mut bytes = Vec::new();
            response
                .take(MAX_NOTES_RESPONSE_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("GitHub-Antwort konnte nicht gelesen werden: {e}"))?;
            if bytes.len() as u64 > MAX_NOTES_RESPONSE_BYTES {
                return Err("GitHub-Antwort ist unerwartet groß.".into());
            }
            parse_release_notes(&bytes)?
        }
        reqwest::StatusCode::NOT_FOUND => Vec::new(),
        reqwest::StatusCode::FORBIDDEN | reqwest::StatusCode::TOO_MANY_REQUESTS => {
            return Err("GitHub nimmt gerade keine weiteren Anfragen an (Limit erreicht). Bitte in ein paar Minuten erneut versuchen.".into());
        }
        status => return Err(format!("GitHub antwortete mit {status}.")),
    };
    if let Ok(mut map) = notes_cache().lock() {
        map.insert(key, (notes.clone(), Instant::now()));
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_notes_keep_order_and_skip_drafts_and_prereleases() {
        let json = serde_json::json!([
            { "tag_name": "v1.3.0-rc.1", "prerelease": true, "body": "Vorabversion" },
            { "tag_name": "v1.2.0", "name": " Herbst-Update ", "published_at": "2026-11-02T10:00:00Z", "body": "## Neu\r\n- Schmiede\r\n" },
            { "tag_name": "v1.2.0-entwurf", "draft": true, "body": "Entwurf" },
            { "tag_name": "v1.1.0", "name": "", "body": null },
            { "tag_name": "  ", "body": "ohne Tag" },
            { "name": "ganz ohne Tag" }
        ]);
        let notes = parse_release_notes(json.to_string().as_bytes()).unwrap();
        assert_eq!(notes.iter().map(|n| n.tag.as_str()).collect::<Vec<_>>(), ["v1.2.0", "v1.1.0"]);
        assert_eq!(notes[0].name.as_deref(), Some("Herbst-Update"));
        assert_eq!(notes[0].body, "## Neu\n- Schmiede", "Zeilenenden vereinheitlicht, Rand entfernt");
        assert_eq!(notes[0].published_at.as_deref(), Some("2026-11-02T10:00:00Z"));
        assert_eq!((notes[1].name.as_deref(), notes[1].body.as_str()), (None, ""), "ein Release ohne Text bleibt in der Liste");
        assert!(!notes[0].truncated);
    }

    fn note(tag: &str, body: &str) -> ReleaseNote {
        ReleaseNote { tag: tag.into(), name: None, published_at: None, body: body.into(), truncated: false }
    }

    #[test]
    fn website_notes_lead_and_newer_github_versions_are_hidden() {
        let github = vec![note("v0.6.0", "noch nicht auf der Website"), note("v0.5.0", "GitHub-Text"), note("v0.4.8", "alt"), note("nightly", "?")];
        // Die Website liefert v0.5.0 mit eigenem Text aus.
        let merged = merge_release_notes(Some(note("v0.5.0", "Website-Text")), github.clone());
        assert_eq!(merged.iter().map(|n| (n.tag.as_str(), n.body.as_str())).collect::<Vec<_>>(), [("v0.5.0", "Website-Text"), ("v0.4.8", "alt")]);
        // Ohne Text der Website gilt der des gleichnamigen GitHub-Releases (auch bei abweichender Schreibweise des Tags).
        let mut named = github.clone();
        named[1].name = Some("Herbst-Update".into());
        named[1].published_at = Some("2026-12-22T15:00:00Z".into());
        let merged = merge_release_notes(Some(note("0.5.0", "")), named);
        assert_eq!((merged[0].tag.as_str(), merged[0].body.as_str(), merged[0].name.as_deref()), ("0.5.0", "GitHub-Text", Some("Herbst-Update")));
        assert_eq!(merged[0].published_at.as_deref(), Some("2026-12-22T15:00:00Z"));
        assert_eq!(merged.len(), 2);
        // Kein öffentliches GitHub-Repo: Es bleibt die Version der Website.
        assert_eq!(merge_release_notes(Some(note("v0.5.0", "Website-Text")), Vec::new()), [note("v0.5.0", "Website-Text")]);
        // Spiel nicht auf der Website: GitHub unverändert.
        assert_eq!(merge_release_notes(None, github.clone()), github);
    }

    #[test]
    fn release_notes_are_limited_in_count_and_length() {
        let many: Vec<_> = (0..30).map(|i| serde_json::json!({ "tag_name": format!("v1.{i}.0"), "body": "ä".repeat(MAX_NOTE_CHARS + 5) })).collect();
        let notes = parse_release_notes(serde_json::Value::Array(many).to_string().as_bytes()).unwrap();
        assert_eq!(notes.len(), NOTES_PER_REPO);
        assert_eq!(notes[0].tag, "v1.0.0", "die neuesten (ersten) bleiben");
        assert_eq!(notes[0].body.chars().count(), MAX_NOTE_CHARS, "gekürzt wird an einer Zeichengrenze");
        assert!(notes[0].truncated);
    }

    #[test]
    fn release_notes_reject_unexpected_answers() {
        assert_eq!(parse_release_notes(b"[]").unwrap(), Vec::new());
        assert!(parse_release_notes(br#"{"message":"Not Found"}"#).is_err());
        assert!(parse_release_notes(b"kaputt").is_err());
        assert!(fetch_release_notes("..", "x", false).is_err(), "kein Abruf mit Bezeichnern, die den API-Pfad verlassen");
    }

    fn asset(name: &str) -> AssetInfo {
        AssetInfo { name: name.into(), size: 1024, url: format!("https://example.com/{name}"), sha256: None }
    }

    #[test]
    fn selects_windows_asset_by_keywords() {
        let assets = vec![
            asset("nebelburg-1.2.0-linux-x64.tar.gz"),
            asset("nebelburg-1.2.0-windows-x64.zip"),
            asset("nebelburg-1.2.0-macos-aarch64.dmg"),
            asset("nebelburg-1.2.0-source.tar.gz"),
        ];
        let picked = select_asset(&assets, None, OsKind::Windows).unwrap();
        assert_eq!(picked.name, "nebelburg-1.2.0-windows-x64.zip");

        let picked = select_asset(&assets, None, OsKind::Linux).unwrap();
        assert_eq!(picked.name, "nebelburg-1.2.0-linux-x64.tar.gz");
    }

    #[test]
    fn prefers_matching_architecture() {
        let assets = vec![
            asset("game-windows-aarch64.zip"),
            asset("game-windows-x64.zip"),
        ];
        let picked = select_asset(&assets, None, OsKind::Windows).unwrap();
        assert_eq!(picked.name, "game-windows-x64.zip");

        let assets = vec![asset("game-windows-x64.zip"), asset("game-windows-arm64.zip")];
        let picked = select_asset(&assets, None, OsKind::Windows).unwrap();
        assert_eq!(picked.name, "game-windows-x64.zip", "x64 wins over arm64 on x86_64 targets");
    }

    #[test]
    fn pattern_overrides_os_detection() {
        let assets = vec![asset("setup.exe"), asset("portable-win.zip")];
        let picked = select_asset(&assets, Some("portable"), OsKind::Windows).unwrap();
        assert_eq!(picked.name, "portable-win.zip");

        let err = select_asset(&assets, Some("gibtsnicht"), OsKind::Windows).unwrap_err();
        assert!(err.contains("gibtsnicht"), "{err}");
        assert!(err.contains("setup.exe"), "Fehler nennt verfügbare Assets: {err}");
    }

    #[test]
    fn excluded_files_never_win() {
        let assets = vec![asset("game-windows-x64.zip.sha256"), asset("game-windows-source.zip"), asset("game-windows-x64.zip")];
        let picked = select_asset(&assets, None, OsKind::Windows).unwrap();
        assert_eq!(picked.name, "game-windows-x64.zip");
    }

    #[test]
    fn windows_keywords_do_not_steal_linux_asset() {
        // „show“ enthält „win“? Nein – aber „filename-win32“ vs „.exe“-Fehlgriffe vermeiden:
        let assets = vec![asset("game-linux-x64.tar.gz"), asset("game-win-setup.exe")];
        let picked = select_asset(&assets, None, OsKind::Linux).unwrap();
        assert_eq!(picked.name, "game-linux-x64.tar.gz");
    }

    #[test]
    fn no_match_reports_available_assets() {
        let assets = vec![asset("readme.txt"), asset("logo.png")];
        let err = select_asset(&assets, None, OsKind::Windows).unwrap_err();
        assert!(err.contains("windows"), "{err}");
        assert!(err.contains("readme.txt"), "{err}");
    }

    #[test]
    fn release_parsing_maps_fields() {
        let json = serde_json::json!({
            "tag_name": "v1.2.3",
            "name": "Nebelburg 1.2.3",
            "published_at": "2026-11-01T10:00:00Z",
            "assets": [
                { "name": "game-windows-x64.zip", "size": 12345, "browser_download_url": "https://dl/x.zip",
                  "digest": "sha256:ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789" },
                { "name": "", "size": 0, "browser_download_url": "https://dl/empty" },
                { "name": "no-url" }
            ]
        });
        let release: GhRelease = serde_json::from_value(json).unwrap();
        let (info, assets) = release.into_parts().unwrap();
        assert_eq!(info.tag, "v1.2.3");
        assert_eq!(assets.len(), 1, "Assets ohne Name/URL werden aussortiert");
        assert_eq!(assets[0].name, "game-windows-x64.zip");
        assert_eq!(
            assets[0].sha256.as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"),
            "digest wird gelesen und normalisiert"
        );
        assert_eq!(info.asset, None, "Auswahl passiert separat");
        assert_eq!(info.published_at.as_deref(), Some("2026-11-01T10:00:00Z"));
    }

    #[test]
    fn digest_parsing_rejects_other_formats() {
        assert_eq!(parse_sha256_digest(None), None);
        assert_eq!(parse_sha256_digest(Some("sha512:abcd")), None);
        assert_eq!(parse_sha256_digest(Some("sha256:1234")), None, "zu kurz");
        assert_eq!(parse_sha256_digest(Some(&format!("sha256:{}", "z".repeat(64)))), None, "kein Hex");
        assert_eq!(parse_sha256_digest(Some(&format!("sha256:{}", "a".repeat(64)))), Some("a".repeat(64)));
    }

    #[test]
    fn release_without_tag_fails_clearly() {
        let json = serde_json::json!({ "tag_name": null, "assets": [] });
        let release: GhRelease = serde_json::from_value(json).unwrap();
        let err = release.into_parts().unwrap_err();
        assert!(err.contains("Tag"), "{err}");
    }

    #[test]
    fn excludes_msi_and_dmg_from_automatic_selection() {
        let assets = vec![
            asset("Ashen.Crown_0.22.2_x64_en-US.msi"),
            asset("Ashen.Crown_0.22.2_aarch64.dmg"),
            asset("Ashen.Crown_0.22.2_x64-setup.exe"),
        ];
        let picked = select_asset(&assets, None, OsKind::Windows).unwrap();
        assert_eq!(picked.name, "Ashen.Crown_0.22.2_x64-setup.exe");
    }

    #[test]
    fn pattern_filter_applies_junk_exclusion() {
        let assets = vec![
            asset("archiv-des-vergessens-2.zip.sig"),
            asset("archiv-des-vergessens-2.zip"),
        ];
        let picked = select_asset(&assets, Some("archiv-des-vergessens-2.zip"), OsKind::Windows).unwrap();
        assert_eq!(picked.name, "archiv-des-vergessens-2.zip");
    }

    /// Live-Check gegen die echte API (manuell: `cargo test -- --ignored`).
    #[test]
    #[ignore]
    fn live_fetch_ashen_crown() {
        let info = fetch_latest("Trobikus", "ashen-crown", None, false).expect("live fetch works");
        assert!(!info.tag.is_empty());
        let asset = info.asset.expect("asset selected");
        assert!(asset.name.ends_with("-setup.exe"), "expected setup.exe, got: {}", asset.name);
    }

    #[test]
    #[ignore]
    fn live_fetch_archiv_des_vergessens() {
        let info = fetch_latest("Trobikus", "archiv-des-vergessens-2", Some("archiv-des-vergessens-2.zip"), false).expect("live fetch works");
        assert!(!info.tag.is_empty());
        let asset = info.asset.expect("asset selected");
        assert_eq!(asset.name, "archiv-des-vergessens-2.zip");
    }

    /// Live-Check gegen die echte API (manuell: `cargo test -- --ignored`).
    /// ripgrep veröffentlicht Assets mit OS im Dateinamen – ideal für die Auswahl-Logik.
    #[test]
    #[ignore]
    fn live_fetch_selects_windows_asset() {
        let info = fetch_latest("BurntSushi", "ripgrep", None, false).expect("live fetch works");
        assert!(!info.tag.is_empty());
        let asset = info.asset.expect("a windows asset exists");
        assert!(asset.name.to_lowercase().contains("windows"), "got: {}", asset.name);
        assert!(asset.url.starts_with("https://"), "{}", asset.url);
        assert!(asset.size > 0, "asset size known");
    }
}
