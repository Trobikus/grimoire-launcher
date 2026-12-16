# CI/CD-Überblick

Alles läuft im privaten Repo `Trobikus/grimoire-launcher`. Veröffentlicht wird über die eigene
Website (siehe `RELEASE_PROCESS.md`).

## CI (`.github/workflows/ci.yml`)

Bei jedem Push auf `main` und jedem Pull Request, auf Windows:

- `npm ci`, TypeScript-Typecheck, Vite-Build
- `cargo test --locked`
- `cargo clippy --locked --all-targets -D warnings`
- Probe-Build der Windows-Installer (NSIS und MSI)

## Release (`.github/workflows/release.yml`)

Bei einem Tag `vMAJOR.MINOR.PATCH`:

- Tag muss zu `package.json`, `Cargo.toml` und `tauri.conf.json` passen
- Qualitätsprüfungen wie in der CI, dann Build mit signierten Updater-Artefakten
- Ausgabe: Release im privaten Repo und Build-Artefakt `website-<tag>` für den Upload auf die Website

## Sicherheit

- Workflow-Rechte: nur der Release-Workflow darf schreiben (`contents: write`), die CI ist read-only.
- Secrets: `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; Variable `UPDATE_BASE_URL`.
- Keine Zugangsdaten im Quellcode.

## Noch nicht umgesetzt

- Windows-Authenticode-Signierung
- macOS- und Linux-Builds
- Automatisierte End-to-End-Tests für Installation und Update
