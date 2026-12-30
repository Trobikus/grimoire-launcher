//! Woher ein Spiel kommt: eigene Spiele aus der Ablage von Grimoire Interactive (über die Grimoire-API, mit Anmeldung),
//! alles andere wie bisher aus GitHub-Releases. Die Signaturprüfung in `install.rs` ist für beide Wege dieselbe.

use crate::{
    auth::{AuthService, GameTokenError, HostedRelease},
    github::{self, AssetInfo, ReleaseInfo},
};

/// Pfad der signierten Download-Links der API.
pub const FILE_ROUTE: &str = "/api/account/games/file?t=";

/// Spiele der eigenen Ablage als (Eigentümer, Repo, Kennung bei der API). Die API führt dieselbe Liste
/// (`GAME_SLUGS` in `worker/src/account/games.ts` der Website). Eigentümer/Repo bleiben, weil die signierten
/// Paketmanifeste und vorhandene Bibliothekseinträge daran hängen.
const HOSTED: [(&str, &str, &str); 2] = [
    ("Trobikus", "ashen-crown", "ashen-crown"),
    ("Trobikus", "archiv-des-vergessens-2", "archiv-des-vergessens-2"),
];

fn hosted_slug(owner: &str, name: &str) -> Option<&'static str> {
    HOSTED
        .iter()
        .find(|(o, n, _)| o.eq_ignore_ascii_case(owner.trim()) && n.eq_ignore_ascii_case(name.trim()))
        .map(|(_, _, slug)| *slug)
}

/// Übersetzt die API-Antwort; nur Links auf die Download-Route der eigenen API werden angenommen.
fn assets(release: HostedRelease, base: &str) -> Result<(ReleaseInfo, Vec<AssetInfo>), String> {
    let mut list = Vec::with_capacity(release.files.len());
    for f in release.files {
        let plain_name = !f.name.is_empty() && !f.name.starts_with('.') && !f.name.contains(['/', '\\', ':']);
        let sha256 = github::parse_sha256_digest(Some(&format!("sha256:{}", f.sha256)));
        if !plain_name || sha256.is_none() || !f.url.starts_with(FILE_ROUTE) {
            return Err("Ungültige Antwort des Servers zu den Spieldateien.".into());
        }
        list.push(AssetInfo { url: format!("{base}{}", f.url), name: f.name, size: f.size, sha256 });
    }
    let info = ReleaseInfo { tag: release.tag, name: None, published_at: release.published_at, asset: None, asset_count: list.len() };
    Ok((info, list))
}

fn hosted(auth: &AuthService, slug: &str) -> Result<(ReleaseInfo, Vec<AssetInfo>), String> {
    let release = auth.game_release(slug, crate::timeutil::now_ms()).map_err(|e| match e {
        GameTokenError::NotSignedIn => "Bitte melde dich an, um dieses Spiel zu laden.".to_string(),
        GameTokenError::Unavailable(why) => why,
    })?;
    assets(release, auth.base())
}

/// Wie [`github::fetch_latest`], für Spiele beider Quellen.
pub fn latest(auth: &AuthService, owner: &str, name: &str, pattern: Option<&str>, use_cache: bool) -> Result<ReleaseInfo, String> {
    let Some(slug) = hosted_slug(owner, name) else {
        return github::fetch_latest(owner, name, pattern, use_cache);
    };
    if use_cache && let Some(hit) = github::cached(owner, name, pattern) {
        return Ok(hit);
    }
    let (info, list) = hosted(auth, slug)?;
    let (info, _, _) = github::with_manifest(info, &list, pattern)?;
    github::remember(owner, name, pattern, &info);
    Ok(info)
}

/// Wie [`github::latest_with_manifest`], für Spiele beider Quellen. Immer frisch (die Links laufen ab).
pub fn latest_with_manifest(
    auth: &AuthService,
    owner: &str,
    name: &str,
    pattern: Option<&str>,
) -> Result<(ReleaseInfo, AssetInfo, Option<AssetInfo>), String> {
    match hosted_slug(owner, name) {
        Some(slug) => {
            let (info, list) = hosted(auth, slug)?;
            github::with_manifest(info, &list, pattern)
        }
        None => github::latest_with_manifest(owner, name, pattern),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::HostedFile;

    fn release(name: &str, url: &str) -> HostedRelease {
        let file = HostedFile { name: name.into(), size: 3, sha256: "a".repeat(64), url: url.into() };
        HostedRelease { tag: "v1.0.0".into(), published_at: None, files: vec![file] }
    }

    #[test]
    fn own_games_use_the_api_and_others_github() {
        assert_eq!(hosted_slug("trobikus", "Ashen-Crown"), Some("ashen-crown"));
        assert_eq!(hosted_slug("Trobikus", "thalmyra"), None);
        assert_eq!(hosted_slug("evil", "ashen-crown"), None);
    }

    #[test]
    fn only_links_to_the_own_file_route_are_accepted() {
        let ok = release("Game_x64-setup.exe", "/api/account/games/file?t=abc");
        let (info, list) = assets(ok, "https://example.test").unwrap();
        assert_eq!(info.tag, "v1.0.0");
        assert_eq!(list[0].url, "https://example.test/api/account/games/file?t=abc");
        for url in ["https://evil.test/x", "//evil.test/x", "/api/account/me"] {
            assert!(assets(release("a.exe", url), "https://example.test").is_err(), "{url}");
        }
        for name in ["../a.exe", "a/b.exe", "", ".hidden"] {
            assert!(assets(release(name, "/api/account/games/file?t=a"), "https://example.test").is_err(), "{name}");
        }
    }
}
