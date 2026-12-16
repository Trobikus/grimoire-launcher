# CI/CD-Überblick

Alles läuft im Repo `Trobikus/grimoire-launcher`. Veröffentlicht wird über GitHub-Releases, die
Website und der Launcher holen sich die Dateien von dort (siehe `RELEASE_PROCESS.md`).

## CI (`.github/workflows/ci.yml`)

Bei jedem Push auf `main` und jedem Pull Request, auf Windows, in zwei parallelen Jobs:

- **TypeScript und Rust-Prüfungen**: `npm ci`, TypeScript-Typecheck, Vite-Build, `cargo clippy --locked --all-targets -D warnings`, `cargo test --locked`
- **Windows-Installer bauen**: Probe-Build von NSIS und MSI im Debug-Profil (ohne die langsame Release-Optimierung; der echte Release-Build läuft im Release-Workflow)

Der Rust-Cache wird auch bei roten Läufen gesichert. Der erste Lauf nach einer Änderung an `Cargo.lock` kompiliert die Abhängigkeiten neu und ist deshalb deutlich langsamer.

## Release (`.github/workflows/release.yml`)

Automatisch, sobald `src-tauri/tauri.conf.json` auf `main` geändert wird (oder manuell per *Run workflow*):

- `package.json`, `Cargo.toml` und `tauri.conf.json` müssen dieselbe Version haben; existiert das Tag `v<version>` schon, endet der Lauf ohne Veröffentlichung
- Qualitätsprüfungen wie in der CI, dann Build mit signierten Updater-Artefakten
- Ausgabe: Tag und Release im privaten Repo und Build-Artefakt `website-<tag>` für die Website

## Sicherheit

- Workflow-Rechte: nur der Release-Workflow darf schreiben (`contents: write`), die CI ist read-only.
- Secrets: `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; optionale Variable `UPDATE_BASE_URL` (Standard: `https://github.com/Trobikus/grimoire-launcher/releases/latest/download`, das neueste GitHub-Release).
- Keine Zugangsdaten im Quellcode.

## Noch nicht umgesetzt

- Windows-Authenticode-Signierung
- macOS- und Linux-Builds
- Automatisierte End-to-End-Tests für Installation und Update
