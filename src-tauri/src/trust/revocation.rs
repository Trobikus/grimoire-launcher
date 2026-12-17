//! Widerrufslisten für Schlüssel und einzelne Pakete.

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RevocationList {
    #[serde(default)]
    pub keys: Vec<String>,
    /// Widerrufene Pakete (`packageId`), z. B. wegen einer Sicherheitslücke.
    #[serde(default)]
    pub packages: Vec<String>,
}

impl RevocationList {
    pub fn key_revoked(&self, key_id: &str) -> bool {
        self.keys.iter().any(|k| k == key_id)
    }
    pub fn package_revoked(&self, package_id: &str) -> bool {
        self.packages.iter().any(|p| p == package_id)
    }
}
