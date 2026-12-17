//! Offline-Werkzeug zum Signieren (läuft NUR auf dem Rechner des Publishers, nie im Launcher/CI-Repo).
//!
//!   cargo run --example sign_tool -- keygen <secret-datei> <key-id>
//!   cargo run --example sign_tool -- sign <secret-datei> <key-id> <payload.json> <out.manifest.json>
//!   cargo run --example sign_tool -- manifest <paket-datei> <package-id> <game-id> <publisher-id> <version> <platform> <out-payload.json>
//!
//! Der private Schlüssel wird nur in die angegebene Datei geschrieben; nie in dieses Repository ablegen.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use std::fs;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(String::as_str) {
        Some("keygen") if a.len() == 3 => {
            let mut seed = [0u8; 32];
            rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut seed);
            let key = SigningKey::from_bytes(&seed);
            fs::write(&a[1], STANDARD.encode(key.to_bytes())).expect("Schlüsseldatei schreiben");
            println!(
                "{{\"keyId\":\"{}\",\"publisherId\":\"<publisher-id>\",\"publicKey\":\"{}\"}}  <- in trust_config.json eintragen",
                a[2],
                STANDARD.encode(key.verifying_key().to_bytes())
            );
        }
        Some("sign") if a.len() == 5 => {
            let secret: [u8; 32] = STANDARD
                .decode(fs::read_to_string(&a[1]).unwrap().trim())
                .unwrap()
                .try_into()
                .expect("32 Byte");
            let payload = fs::read_to_string(&a[3]).unwrap();
            let sig = SigningKey::from_bytes(&secret).sign(payload.as_bytes());
            let env = serde_json::json!({"payload": payload, "signature": {"algorithm":"ed25519","keyId":a[2],"signature":STANDARD.encode(sig.to_bytes())}});
            fs::write(&a[4], serde_json::to_vec_pretty(&env).unwrap()).unwrap();
        }
        Some("manifest") if a.len() == 8 => {
            let data = fs::read(&a[1]).unwrap();
            let name = std::path::Path::new(&a[1])
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string();
            let l = name.to_lowercase();
            let fmt = if l.ends_with(".zip") {
                "zip"
            } else if l.ends_with(".tar.gz") || l.ends_with(".tgz") {
                "tar.gz"
            } else if l.ends_with("setup.exe") {
                "nsis"
            } else if l.ends_with(".exe") || l.ends_with(".appimage") {
                "exe"
            } else {
                "tar"
            };
            let sha: String = Sha256::digest(&data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            let m = serde_json::json!({"manifestVersion":1,"packageId":a[2],"gameId":a[3],"publisherId":a[4],"version":a[5],"platform":a[6],"archiveFormat":fmt,"assetName":name,"downloadUrl":null,"sha256":sha,"size":data.len()});
            fs::write(&a[7], m.to_string()).unwrap();
        }
        _ => eprintln!("Aufruf: siehe Kopfkommentar in examples/sign_tool.rs"),
    }
}
