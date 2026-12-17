//! Ed25519-Prüfung. Einzige Stelle im Launcher, die kryptografisch verifiziert.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};

/// Prüft `signature_b64` über `message` mit einem rohen 32-Byte-Ed25519-Schlüssel (strikte Verifikation).
pub fn verify_ed25519(
    public_key: &[u8; 32],
    message: &[u8],
    signature_b64: &str,
) -> Result<(), ()> {
    let key = VerifyingKey::from_bytes(public_key).map_err(|_| ())?;
    let raw = STANDARD.decode(signature_b64.trim()).map_err(|_| ())?;
    let bytes: [u8; 64] = raw.try_into().map_err(|_| ())?;
    key.verify_strict(message, &Signature::from_bytes(&bytes))
        .map_err(|_| ())
}

pub fn decode_public_key(b64: &str) -> Option<[u8; 32]> {
    STANDARD.decode(b64.trim()).ok()?.try_into().ok()
}
