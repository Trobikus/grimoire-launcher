//! Vertrauenswürdige öffentliche Schlüssel. Enthält nie private Schlüssel.
//!
//! Die Liste wird mit dem Launcher ausgeliefert (`trust_config.json`, per `include_str!`).
//! Schlüsselrotation: neuen Schlüssel mit eigener `keyId` aufnehmen, alten bis `validUntil`
//! behalten; Widerruf: `keyId` in `revokedKeys` (siehe `docs/TRUST_KEY_MANAGEMENT.md`).

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrustedKey {
    pub key_id: String,
    pub publisher_id: String,
    /// Base64 des rohen 32-Byte-Ed25519-Schlüssels.
    pub public_key: String,
    /// Unix-Sekunden; `None` = keine Grenze.
    #[serde(default)]
    pub valid_from: Option<i64>,
    #[serde(default)]
    pub valid_until: Option<i64>,
}

impl TrustedKey {
    pub fn is_valid_at(&self, now: i64) -> bool {
        self.valid_from.is_none_or(|t| now >= t) && self.valid_until.is_none_or(|t| now <= t)
    }
}

#[derive(Debug, Clone, Default)]
pub struct KeyStore {
    keys: Vec<TrustedKey>,
}

impl KeyStore {
    pub fn new(keys: Vec<TrustedKey>) -> Self {
        Self { keys }
    }
    pub fn get(&self, key_id: &str) -> Option<&TrustedKey> {
        self.keys.iter().find(|k| k.key_id == key_id)
    }
}
