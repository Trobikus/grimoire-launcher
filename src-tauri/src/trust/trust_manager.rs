//! Zentrale Vertrauensinstanz: jede Entscheidung über Pakete und Kataloge läuft hier durch
//! und wird mit Begründung protokolliert (`[trust] …`).

use std::{fs::File, io::Read, path::Path};

use serde::Deserialize;

use super::{
    key_store::{KeyStore, TrustedKey},
    manifest::{MANIFEST_VERSION, PackageManifest, SignedEnvelope},
    publisher::{Publisher, PublisherRegistry},
    revocation::RevocationList,
    signature,
};

/// Eindeutig klassifizierte Ablehnungsgründe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustError {
    Unsigned,
    MalformedEnvelope(String),
    UnsupportedAlgorithm,
    UnknownKey(String),
    RevokedKey(String),
    KeyNotValidNow(String),
    InvalidSignature,
    UnsupportedManifestVersion(u32),
    InvalidManifest(String),
    UnknownPublisher(String),
    PublisherKeyMismatch,
    PublisherNotAuthorized,
    RevokedPackage(String),
    GameMismatch,
    VersionMismatch { manifest: String, release: String },
    PlatformMismatch,
    FormatMismatch,
    SizeMismatch,
    HashMismatch,
    Io(String),
}

impl TrustError {
    /// Stabiler Code für Logs/Tests.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unsigned => "unsigned",
            Self::MalformedEnvelope(_) => "malformed_envelope",
            Self::UnsupportedAlgorithm => "unsupported_algorithm",
            Self::UnknownKey(_) => "unknown_key",
            Self::RevokedKey(_) => "revoked_key",
            Self::KeyNotValidNow(_) => "key_not_valid",
            Self::InvalidSignature => "invalid_signature",
            Self::UnsupportedManifestVersion(_) => "unsupported_manifest_version",
            Self::InvalidManifest(_) => "invalid_manifest",
            Self::UnknownPublisher(_) => "unknown_publisher",
            Self::PublisherKeyMismatch => "publisher_key_mismatch",
            Self::PublisherNotAuthorized => "publisher_not_authorized",
            Self::RevokedPackage(_) => "revoked_package",
            Self::GameMismatch => "game_mismatch",
            Self::VersionMismatch { .. } => "version_mismatch",
            Self::PlatformMismatch => "platform_mismatch",
            Self::FormatMismatch => "format_mismatch",
            Self::SizeMismatch => "size_mismatch",
            Self::HashMismatch => "hash_mismatch",
            Self::Io(_) => "io",
        }
    }
}

impl std::fmt::Display for TrustError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Unsigned => "Das Paket ist nicht signiert und wird aus Sicherheitsgründen nicht installiert.".to_string(),
            Self::MalformedEnvelope(e) => format!("Die Signaturdatei des Pakets ist ungültig ({e})."),
            Self::UnsupportedAlgorithm => "Die Signatur verwendet ein nicht unterstütztes Verfahren.".into(),
            Self::UnknownKey(k) => format!("Das Paket wurde mit einem unbekannten Schlüssel signiert ({k})."),
            Self::RevokedKey(k) => format!("Der Signaturschlüssel ({k}) wurde widerrufen. Installation abgebrochen."),
            Self::KeyNotValidNow(k) => format!("Der Signaturschlüssel ({k}) ist zurzeit nicht gültig."),
            Self::InvalidSignature => "Die Signatur des Pakets ist ungültig. Installation abgebrochen.".into(),
            Self::UnsupportedManifestVersion(v) => format!("Die Manifestversion {v} wird von diesem Launcher nicht unterstützt. Bitte den Launcher aktualisieren."),
            Self::InvalidManifest(e) => format!("Das Paketmanifest ist ungültig: {e}."),
            Self::UnknownPublisher(p) => format!("Unbekannter Publisher „{p}“ – wird nicht automatisch vertraut."),
            Self::PublisherKeyMismatch => "Der Schlüssel gehört nicht zum angegebenen Publisher.".into(),
            Self::PublisherNotAuthorized => "Der Publisher ist für dieses Repository nicht freigegeben.".into(),
            Self::RevokedPackage(p) => format!("Das Paket „{p}“ wurde widerrufen."),
            Self::GameMismatch => "Das Paket ist für ein anderes Spiel signiert. Installation abgebrochen.".into(),
            Self::VersionMismatch { manifest, release } => format!("Das Paket ist als Version {manifest} signiert, wird aber als {release} angeboten. Installation abgebrochen."),
            Self::PlatformMismatch => "Das Paket ist für eine andere Plattform signiert.".into(),
            Self::FormatMismatch => "Dateiname oder Format stimmen nicht mit dem signierten Manifest überein.".into(),
            Self::SizeMismatch => "Die Paketgröße stimmt nicht mit dem signierten Manifest überein.".into(),
            Self::HashMismatch => "Die SHA-256-Prüfsumme stimmt nicht mit dem signierten Manifest überein. Installation abgebrochen.".into(),
            Self::Io(e) => format!("Paket konnte nicht geprüft werden: {e}"),
        };
        f.write_str(&text)
    }
}

/// Ergebnis einer positiven Vertrauensentscheidung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustDecision {
    /// Signatur, Publisher, Hash und Größe geprüft.
    Verified {
        package_id: String,
        publisher_id: String,
        key_id: String,
        version: String,
    },
    /// Befristete Ausnahme für die fest eingebauten Spiele ohne Signatur.
    LegacyUnsigned { repo: String },
}

/// Umgebung der Prüfung (kommt vom Aufrufer, nie aus dem Manifest).
pub struct PackageContext<'a> {
    pub owner: &'a str,
    pub name: &'a str,
    pub asset_name: &'a str,
    /// Tag des Releases, aus dem das Paket stammt. Muss zur signierten `version` passen, sonst ließe sich
    /// ein altes, gültig signiertes Paket unter einem neuen Release wieder einspielen.
    pub release_tag: &'a str,
    /// `windows`, `linux` oder `macos`.
    pub platform: &'a str,
    /// Aktuelle Zeit in Unix-Sekunden.
    pub now: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawConfig {
    schema_version: u32,
    keys: Vec<TrustedKey>,
    publishers: Vec<Publisher>,
    #[serde(default)]
    revoked: RevocationList,
    #[serde(default)]
    legacy_unsigned: LegacyUnsigned,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyUnsigned {
    #[serde(default)]
    pub repos: Vec<String>,
    #[serde(default)]
    pub valid_until: i64,
}

pub struct TrustManager {
    keys: KeyStore,
    publishers: PublisherRegistry,
    revoked: RevocationList,
    legacy: LegacyUnsigned,
}

impl TrustManager {
    /// Mit dem Launcher ausgelieferte Konfiguration.
    pub fn builtin() -> Self {
        Self::from_json(include_str!("trust_config.json"))
            .expect("eingebaute trust_config.json ist gültig")
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        let raw: RawConfig =
            serde_json::from_str(json).map_err(|e| format!("trust_config ungültig: {e}"))?;
        if raw.schema_version != 1 {
            return Err(format!(
                "trust_config schemaVersion {} nicht unterstützt",
                raw.schema_version
            ));
        }
        for k in &raw.keys {
            if signature::decode_public_key(&k.public_key).is_none() {
                return Err(format!(
                    "Schlüssel {} hat keinen gültigen öffentlichen Schlüssel",
                    k.key_id
                ));
            }
        }
        Ok(Self {
            keys: KeyStore::new(raw.keys),
            publishers: PublisherRegistry::new(raw.publishers),
            revoked: raw.revoked,
            legacy: raw.legacy_unsigned,
        })
    }

    /// Prüft eine signierte Hülle (Signatur, Schlüssel, Widerruf) und liefert die Nutzlast sowie den Schlüssel.
    /// Gemeinsame Basis für Paketmanifeste und Kataloge.
    pub fn open_envelope(
        &self,
        envelope_bytes: &[u8],
        now: i64,
    ) -> Result<(String, &TrustedKey), TrustError> {
        let env: SignedEnvelope = serde_json::from_slice(envelope_bytes)
            .map_err(|e| TrustError::MalformedEnvelope(e.to_string()))?;
        if env.signature.algorithm != "ed25519" {
            return Err(TrustError::UnsupportedAlgorithm);
        }
        let key_id = &env.signature.key_id;
        if self.revoked.key_revoked(key_id) {
            return Err(TrustError::RevokedKey(key_id.clone()));
        }
        let key = self
            .keys
            .get(key_id)
            .ok_or_else(|| TrustError::UnknownKey(key_id.clone()))?;
        if !key.is_valid_at(now) {
            return Err(TrustError::KeyNotValidNow(key_id.clone()));
        }
        let pk =
            signature::decode_public_key(&key.public_key).ok_or(TrustError::InvalidSignature)?;
        signature::verify_ed25519(&pk, env.payload.as_bytes(), &env.signature.signature)
            .map_err(|_| TrustError::InvalidSignature)?;
        Ok((env.payload, key))
    }

    /// Vollständige Paketprüfung nach dem Download: Manifest-Signatur, Publisher, Hash, Größe.
    pub fn verify_package(
        &self,
        manifest_envelope: &[u8],
        file: &Path,
        ctx: &PackageContext<'_>,
    ) -> Result<TrustDecision, TrustError> {
        let result = self.verify_package_inner(manifest_envelope, file, ctx);
        match &result {
            Ok(TrustDecision::Verified {
                package_id, key_id, ..
            }) => eprintln!("[trust] Paket {package_id} verifiziert (Schlüssel {key_id})."),
            Err(e) => eprintln!(
                "[trust] Paket {}/{} abgelehnt: {}",
                ctx.owner,
                ctx.name,
                e.code()
            ),
            _ => {}
        }
        result
    }

    fn verify_package_inner(
        &self,
        envelope: &[u8],
        file: &Path,
        ctx: &PackageContext<'_>,
    ) -> Result<TrustDecision, TrustError> {
        let (payload, key) = self.open_envelope(envelope, ctx.now)?;
        let probe: serde_json::Value = serde_json::from_str(&payload)
            .map_err(|e| TrustError::InvalidManifest(e.to_string()))?;
        let version = probe
            .get("manifestVersion")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        if version != MANIFEST_VERSION {
            return Err(TrustError::UnsupportedManifestVersion(version));
        }
        let m: PackageManifest = serde_json::from_str(&payload)
            .map_err(|e| TrustError::InvalidManifest(e.to_string()))?;
        if m.package_id.is_empty() || m.game_id.is_empty() || m.version.is_empty() {
            return Err(TrustError::InvalidManifest("leere Pflichtfelder".into()));
        }
        if m.sha256.len() != 64 || !m.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(TrustError::InvalidManifest(
                "sha256 ist kein 64-stelliger Hexwert".into(),
            ));
        }
        if self.publishers.get(&m.publisher_id).is_none() {
            return Err(TrustError::UnknownPublisher(m.publisher_id));
        }
        if key.publisher_id != m.publisher_id {
            return Err(TrustError::PublisherKeyMismatch);
        }
        if !self
            .publishers
            .owns_repo(&m.publisher_id, ctx.owner, ctx.name)
        {
            return Err(TrustError::PublisherNotAuthorized);
        }
        if self.revoked.package_revoked(&m.package_id) {
            return Err(TrustError::RevokedPackage(m.package_id));
        }
        // Das Manifest gilt nur für genau dieses Spiel und genau dieses Release (Schutz vor Wiedereinspielen).
        if !m
            .game_id
            .eq_ignore_ascii_case(&format!("{}/{}", ctx.owner, ctx.name))
        {
            return Err(TrustError::GameMismatch);
        }
        if !same_version(&m.version, ctx.release_tag) {
            return Err(TrustError::VersionMismatch {
                manifest: m.version,
                release: ctx.release_tag.to_string(),
            });
        }
        if m.platform != ctx.platform {
            return Err(TrustError::PlatformMismatch);
        }
        if m.asset_name != ctx.asset_name
            || PackageManifest::format_of(ctx.asset_name) != Some(m.archive_format.as_str())
        {
            return Err(TrustError::FormatMismatch);
        }
        let (size, sha) = hash_file(file).map_err(TrustError::Io)?;
        if size != m.size {
            return Err(TrustError::SizeMismatch);
        }
        if !sha.eq_ignore_ascii_case(&m.sha256) {
            return Err(TrustError::HashMismatch);
        }
        Ok(TrustDecision::Verified {
            package_id: m.package_id,
            publisher_id: m.publisher_id,
            key_id: key.key_id.clone(),
            version: m.version,
        })
    }

    /// Entscheidung für Pakete **ohne** Manifest: standardmäßig abgelehnt, nur befristete Ausnahme für eingebaute Spiele.
    pub fn decide_unsigned(
        &self,
        owner: &str,
        name: &str,
        now: i64,
    ) -> Result<TrustDecision, TrustError> {
        let repo = format!("{owner}/{name}").to_lowercase();
        let allowed = self.legacy.repos.iter().any(|r| r.to_lowercase() == repo)
            && now <= self.legacy.valid_until;
        if allowed {
            eprintln!(
                "[trust] Ausnahme: unsigniertes Paket von {repo} (Übergangsfrist bis {}).",
                self.legacy.valid_until
            );
            Ok(TrustDecision::LegacyUnsigned { repo })
        } else {
            eprintln!("[trust] Unsigniertes Paket von {repo} abgelehnt.");
            Err(TrustError::Unsigned)
        }
    }

    /// Ist `publisher_id` ein bekannter Publisher, der dieses Repository veröffentlichen darf?
    pub fn publisher_authorizes(&self, publisher_id: &str, owner: &str, name: &str) -> bool {
        self.publishers.owns_repo(publisher_id, owner, name)
    }
}

/// Gleiche Version? Ein führendes `v` und umgebende Leerzeichen zählen nicht, alles andere muss exakt passen.
fn same_version(a: &str, b: &str) -> bool {
    fn core(s: &str) -> &str {
        let s = s.trim();
        s.strip_prefix(['v', 'V']).unwrap_or(s)
    }
    !core(a).is_empty() && core(a) == core(b)
}

fn hash_file(path: &Path) -> Result<(u64, String), String> {
    use sha2::{Digest as _, Sha256};
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        size += n as u64;
        h.update(&buf[..n]);
    }
    Ok((
        size,
        h.finalize().iter().map(|b| format!("{b:02x}")).collect(),
    ))
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use ed25519_dalek::{Signer, SigningKey};

    pub fn signing_key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    /// Manager mit Schlüssel `k1` (Publisher `pub1`, Repo `acme/game`) und optionalen Anpassungen.
    pub fn manager(revoked_keys: &[&str], valid_until: Option<i64>) -> TrustManager {
        let pk = STANDARD.encode(signing_key(1).verifying_key().to_bytes());
        let vu = valid_until
            .map(|v| v.to_string())
            .unwrap_or_else(|| "null".into());
        let rk = revoked_keys
            .iter()
            .map(|k| format!("\"{k}\""))
            .collect::<Vec<_>>()
            .join(",");
        TrustManager::from_json(&format!(
            r#"{{"schemaVersion":1,"keys":[{{"keyId":"k1","publisherId":"pub1","publicKey":"{pk}","validUntil":{vu}}}],
            "publishers":[{{"id":"pub1","name":"P","repos":["acme/game"]}},{{"id":"pub2","name":"Q","repos":["other/x"]}}],
            "revoked":{{"keys":[{rk}],"packages":["pkg-bad"]}},
            "legacyUnsigned":{{"repos":["acme/legacy"],"validUntil":1000}}}}"#
        ))
        .unwrap()
    }

    pub fn envelope(seed: u8, key_id: &str, payload: &str) -> Vec<u8> {
        let sig = signing_key(seed).sign(payload.as_bytes());
        serde_json::to_vec(&serde_json::json!({
            "payload": payload,
            "signature": {"algorithm":"ed25519","keyId":key_id,"signature":STANDARD.encode(sig.to_bytes())}
        }))
        .unwrap()
    }

    pub fn manifest_json(
        sha: &str,
        size: u64,
        tweak: impl FnOnce(&mut serde_json::Value),
    ) -> String {
        let mut v = serde_json::json!({
            "manifestVersion":1,"packageId":"pkg-1","gameId":"Acme/Game","publisherId":"pub1","version":"1.0.0",
            "platform":"windows","archiveFormat":"zip","assetName":"game.zip","downloadUrl":null,"sha256":sha,"size":size
        });
        tweak(&mut v);
        v.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    fn pkg(tag: &str) -> (std::path::PathBuf, String, u64) {
        use sha2::{Digest as _, Sha256};
        let p = std::env::temp_dir().join(format!("grimoire-trust-{tag}-{}", std::process::id()));
        std::fs::write(&p, b"paketinhalt").unwrap();
        let sha: String = Sha256::digest(b"paketinhalt")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        (p, sha, 11)
    }
    fn ctx() -> PackageContext<'static> {
        PackageContext {
            owner: "Acme",
            name: "Game",
            asset_name: "game.zip",
            release_tag: "v1.0.0",
            platform: "windows",
            now: 500,
        }
    }
    fn check(
        tag: &str,
        mgr: &TrustManager,
        seed: u8,
        key_id: &str,
        tweak: impl FnOnce(&mut serde_json::Value),
    ) -> Result<TrustDecision, TrustError> {
        let (p, sha, size) = pkg(tag);
        let env = envelope(seed, key_id, &manifest_json(&sha, size, tweak));
        let r = mgr.verify_package(&env, &p, &ctx());
        let _ = std::fs::remove_file(p);
        r
    }

    #[test]
    fn valid_package_is_accepted() {
        let r = check("ok", &manager(&[], None), 1, "k1", |_| {}).unwrap();
        assert!(matches!(r, TrustDecision::Verified { ref key_id, .. } if key_id == "k1"));
    }

    #[test]
    fn invalid_signature_wrong_key_and_tampered_payload_fail() {
        let m = manager(&[], None);
        assert_eq!(
            check("sig", &m, 2, "k1", |_| {}).unwrap_err(),
            TrustError::InvalidSignature
        );
        assert!(matches!(
            check("unk", &m, 1, "nope", |_| {}).unwrap_err(),
            TrustError::UnknownKey(_)
        ));
        // Nutzlast nach dem Signieren verändert
        let (p, sha, size) = pkg("tamper");
        let mut env: serde_json::Value =
            serde_json::from_slice(&envelope(1, "k1", &manifest_json(&sha, size, |_| {}))).unwrap();
        let payload = env["payload"].as_str().unwrap().replace("1.0.0", "9.9.9");
        env["payload"] = payload.into();
        assert_eq!(
            m.verify_package(&serde_json::to_vec(&env).unwrap(), &p, &ctx())
                .unwrap_err(),
            TrustError::InvalidSignature
        );
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn hash_and_size_mismatch_abort() {
        let m = manager(&[], None);
        assert_eq!(
            check("h", &m, 1, "k1", |v| v["sha256"] = "0".repeat(64).into()).unwrap_err(),
            TrustError::HashMismatch
        );
        assert_eq!(
            check("s", &m, 1, "k1", |v| v["size"] = 12.into()).unwrap_err(),
            TrustError::SizeMismatch
        );
    }

    #[test]
    fn publisher_rules_are_enforced() {
        let m = manager(&[], None);
        assert!(matches!(
            check("p1", &m, 1, "k1", |v| v["publisherId"] = "ghost".into()).unwrap_err(),
            TrustError::UnknownPublisher(_)
        ));
        assert_eq!(
            check("p2", &m, 1, "k1", |v| v["publisherId"] = "pub2".into()).unwrap_err(),
            TrustError::PublisherKeyMismatch
        );
        // Gültiger Schlüssel von pub1, aber Repo gehört nicht pub1
        let (p, sha, size) = pkg("p3");
        let env = envelope(1, "k1", &manifest_json(&sha, size, |_| {}));
        let c = PackageContext {
            owner: "other",
            name: "x",
            ..ctx()
        };
        assert_eq!(
            m.verify_package(&env, &p, &c).unwrap_err(),
            TrustError::PublisherNotAuthorized
        );
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn revoked_expired_and_unsupported_are_rejected() {
        assert!(matches!(
            check("r", &manager(&["k1"], None), 1, "k1", |_| {}).unwrap_err(),
            TrustError::RevokedKey(_)
        ));
        assert!(matches!(
            check("e", &manager(&[], Some(100)), 1, "k1", |_| {}).unwrap_err(),
            TrustError::KeyNotValidNow(_)
        ));
        let m = manager(&[], None);
        assert!(matches!(
            check("rp", &m, 1, "k1", |v| v["packageId"] = "pkg-bad".into()).unwrap_err(),
            TrustError::RevokedPackage(_)
        ));
        assert_eq!(
            check("v", &m, 1, "k1", |v| v["manifestVersion"] = 2.into()).unwrap_err(),
            TrustError::UnsupportedManifestVersion(2)
        );
        assert!(matches!(
            check("x", &m, 1, "k1", |v| v["extra"] = 1.into()).unwrap_err(),
            TrustError::InvalidManifest(_)
        ));
        assert_eq!(
            check("pl", &m, 1, "k1", |v| v["platform"] = "linux".into()).unwrap_err(),
            TrustError::PlatformMismatch
        );
        assert_eq!(
            check("f", &m, 1, "k1", |v| v["archiveFormat"] = "tar".into()).unwrap_err(),
            TrustError::FormatMismatch
        );
        // Wiedereinspielen: Paket eines anderen Spiels oder einer anderen Version desselben Herausgebers.
        assert_eq!(
            check("g", &m, 1, "k1", |v| v["gameId"] = "Acme/Other".into()).unwrap_err(),
            TrustError::GameMismatch
        );
        assert!(matches!(
            check("v", &m, 1, "k1", |v| v["version"] = "0.9.0".into()).unwrap_err(),
            TrustError::VersionMismatch { .. }
        ));
        assert!(check("vv", &m, 1, "k1", |v| v["version"] = "v1.0.0".into()).is_ok());
        assert!(check("gc", &m, 1, "k1", |v| v["gameId"] = "acme/game".into()).is_ok());
        assert!(matches!(
            m.open_envelope(b"kein json", 0),
            Err(TrustError::MalformedEnvelope(_))
        ));
    }

    #[test]
    fn unsigned_is_rejected_except_time_limited_legacy_exception() {
        let m = manager(&[], None);
        assert_eq!(
            m.decide_unsigned("evil", "game", 1).unwrap_err(),
            TrustError::Unsigned
        );
        assert!(matches!(
            m.decide_unsigned("Acme", "Legacy", 500),
            Ok(TrustDecision::LegacyUnsigned { .. })
        ));
        assert_eq!(
            m.decide_unsigned("acme", "legacy", 5000).unwrap_err(),
            TrustError::Unsigned,
            "Ausnahme ist abgelaufen"
        );
    }

    #[test]
    fn builtin_config_parses_and_contains_no_private_material() {
        let m = TrustManager::builtin();
        assert!(m.publisher_authorizes("grimoire-interactive", "Trobikus", "ashen-crown"));
        assert!(m.publisher_authorizes("grimoire-interactive", "Trobikus", "thalmyra"));
        // Die Übergangsfrist ist beendet: Kein eingebautes Spiel wird mehr unsigniert installiert.
        for name in ["ashen-crown", "archiv-des-vergessens-2", "thalmyra"] {
            assert_eq!(
                m.decide_unsigned("Trobikus", name, 0).unwrap_err(),
                TrustError::Unsigned
            );
        }
        assert!(!m.publisher_authorizes("grimoire-interactive", "evil", "game"));
        // Der verlorene Schlüssel a ist widerrufen; b und c bleiben nutzbar.
        let envelope = |key_id: &str| {
            format!(r#"{{"payload":"{{}}","signature":{{"algorithm":"ed25519","keyId":"{key_id}","signature":"AA=="}}}}"#)
        };
        assert_eq!(
            m.open_envelope(envelope("grimoire-2027-a").as_bytes(), 0).unwrap_err(),
            TrustError::RevokedKey("grimoire-2027-a".into())
        );
        for key_id in ["grimoire-2027-b", "grimoire-2027-c"] {
            assert_eq!(
                m.open_envelope(envelope(key_id).as_bytes(), 0).unwrap_err(),
                TrustError::InvalidSignature,
                "{key_id} darf nicht widerrufen sein"
            );
        }
        assert!(
            !include_str!("trust_config.json")
                .to_lowercase()
                .contains("secret")
        );
    }
}
