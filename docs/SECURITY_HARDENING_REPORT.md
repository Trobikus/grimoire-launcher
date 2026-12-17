# Security-Hardening – Abschlussbericht

Branch `claude/project-thread-q4x4md`, PR #24 (Draft). Basis: `main` @ `a82fd65`, Version **0.2.1 – nicht erhöht, nichts veröffentlicht, keine GitHub-Einstellungen geändert.**
Audit: `docs/SECURITY_HARDENING_AUDIT.md`. Weitere Dokumente: `INSTALLER_SECURITY.md`, `TRUST_KEY_MANAGEMENT.md`.

## Status der Findings

| ID | Status | Kurzbeschreibung |
|----|--------|------------------|
| GL-SEC-001 Transaktionaler Installer | **FIXED** (Windows-Verhalten ungetestet) | Staging → Validierung → Backup/Austausch → Library speichern → Rollback bei jedem Fehler; Journal + Recovery beim Start. NSIS-Installer bleibt Restrisiko (s. u.). |
| GL-SEC-002 Archivhärtung | **FIXED** | `archive.rs`: zentrale Limits, Ablehnung statt Überspringen, Traversal/UNC/Laufwerk/ADS/Symlink/Hardlink/Duplikate/ZIP-Bombe. |
| GL-SEC-003 Paketsignierung | **PARTIALLY FIXED** | Ed25519-Manifest v1 + Prüfung implementiert und getestet. Es existiert noch kein veröffentlichter Schlüssel und kein signiertes Release; bis dahin gilt die befristete Ausnahme (bis 30.06.2027) für die zwei eingebauten Spiele. |
| GL-SEC-004 Trust Manager | **FIXED** | `trust/`: zentrale Entscheidung, Schlüsselverwaltung, Rotation (`validFrom/Until`), Widerruf (Schlüssel/Pakete), Publisher-Zuordnung, klassifizierte Fehler. Kein Online-Widerruf (Grenze). |
| GL-SEC-005 Katalogvalidierung | **FIXED** | Signierter, schema-validierter Katalog; ein ungültiger Eintrag verwirft alles; alter unsignierter Katalog wird ignoriert; eingebaute Spiele unverändert. |
| GL-SEC-006 CSP & Netzwerk | **PARTIALLY FIXED** | Restriktive CSP, minimierte Capabilities, SSRF-/Redirect-/Größen-/Formatschutz für Cover (`netguard.rs`). **Ungetestet:** Verhalten in der echten Tauri-Windows-App (s. Risiken). Download-Endpunkte der Spiele: GitHub-API, Hash-/Signaturprüfung; Redirect-Policy für Spiele-Downloads ist die reqwest-Standardregel (bis 10 Redirects, nur GitHub-Release-URLs aus der API). |
| GL-SEC-007 CI/CD | **PARTIALLY FIXED** | Minimale Rechte, Build/Publish getrennt, Artefakt-Validierung, `npm audit`/`cargo audit`, SBOM, Lockfile-Prüfung, `persist-credentials: false`. **Actions sind NICHT auf SHAs gepinnt** (siehe unten). Authenticode: nicht umgesetzt (zukünftig dokumentiert). Reproduzierbarkeit: Toolchain weiter `stable`, nicht gepinnt. |
| GL-QUAL-001 Installations-Tests | **FIXED** | 25 Lebenszyklus-Tests (isolierte Temp-Ordner, kein Netzwerk). Laufende Spiele/Dateisperren nur per Fehlerinjektion modelliert. |
| GL-QUAL-002 Library-Migration | **FIXED** | Explizite Schrittkette v0→v1, Backup vor Migration, Validierung vorher/nachher, neuere Formate werden nie überschrieben, Originaldatei bleibt bei Fehlern unverändert. Rollback = Backup `library.json.bak-v<N>-<zeit>` (manuell). |
| GL-QUAL-003 Prozess-Lebenszyklus | **PARTIALLY FIXED** | PID + Prozess-Startzeit (Windows `GetProcessTimes`, Linux `/proc`), veraltete Referenzen erkannt, Speicherfehler beim Start nicht mehr fatal, laufende/installierende Spiele nicht entfernbar, kontrolliertes Beenden (`stop_game`, nie hart). Kein UI-Button für `stop_game`; macOS ohne Startzeit (nur PID). Statuszustände als `ProcessState` im Backend, nicht im Frontend sichtbar. |

## Geänderte/neue Dateien (Auswahl)

Neu: `src-tauri/src/{archive,netguard}.rs`, `src-tauri/src/trust/*`, `src-tauri/examples/sign_tool.rs`, `src-tauri/.cargo/audit.toml`, `scripts/pin-actions.mjs`, `docs/*`.
Geändert: `install.rs`, `catalog.rs`, `github.rs`, `store.rs`, `process.rs`, `tracker.rs`, `commands.rs`, `model.rs`, `lib.rs`, `tauri.conf.json`, `capabilities/default.json`, `Cargo.toml/lock`, `.github/workflows/{ci,release}.yml`.

## Neue/geänderte Abhängigkeiten

| Crate | Zweck |
|---|---|
| `ed25519-dalek` 2, `base64` 0.22 | Signaturprüfung (etabliert, `verify_strict`) |
| `url` 2 | Host-/IP-Auswertung im Netzwerkschutz (bereits transitiv vorhanden) |
| `windows-sys` 0.61 (nur Windows) | Prozess-Startzeit/Exit-Status ohne `tasklist` (bereits transitiv vorhanden) |
| `rand_core` 0.6 (nur dev) | Schlüsselerzeugung im Signierwerkzeug |
| `zip` 2.6.1 → **9.9.0** | Behebt RUSTSEC-2026-0367/0368/0369/0429/0545/0548 |
| `serde_json` 1.0.154 → 1.0.157 | Behebt RUSTSEC-2026-0649/0650/0659 |

Verbleibende Advisory: `curve25519-dalek` 4.1.3 (RUSTSEC-2026-0620, nur AVX-512-SIMD-Backend, nicht aktiviert) – in `.cargo/audit.toml` begründet ausgenommen; erneut prüfen, sobald `ed25519-dalek` 3 verfügbar ist. Außerdem Warnungen (unmaintained/yanked) bei transitiven Tauri-Abhängigkeiten.

## Durchgeführte Tests (Linux-Container)

- `cargo test --lib`: 103 bestanden, **2 fehlgeschlagen** (`store::tests::open_creates_dirs_and_persists_games`, `update_changes_only_given_fields`; erwarten Windows-Pfade, scheitern auch ohne meine Änderungen, vorgesehen für Windows-CI).
- `cargo clippy --all-targets -D warnings` (Linux) und `cargo clippy --target x86_64-pc-windows-gnu -D warnings` (Windows-Code **nur kompiliert/gelintet, nicht ausgeführt**): sauber.
- `npm run build` (inkl. `tsc`): ok. CSP: Frontend-Bundle in Chromium unter der neuen CSP geladen, **keine CSP-Verstöße** (ohne Tauri-Laufzeit).
- `npm audit`: 0 Funde. `cargo audit`: nach Updates nur die oben genannte Ausnahme.
- `cargo fmt --check`: schlägt schon auf dem unveränderten Repo an; neue/stark geänderte Dateien (`archive`, `install`, `netguard`, `process`, `trust/*`) sind formatiert, der Rest nicht angefasst, um den Diff klein zu halten.
- Nicht ausgeführt: `npm run lint` (kein Skript vorhanden), alle Windows-Tests, ein echter Tauri-Lauf, die geänderten Workflows, Netzwerktests (`#[ignore]` Live-Tests).

## Nicht durchführbare Tests / bekannte Einschränkungen

- Windows: Dateisperren, `MoveFile`-Verhalten, NSIS-Installer, `GetProcessTimes`, Tray/Updater unter den neuen Capabilities.
- Workflows (`release.yml` umstrukturiert in `windows`/`sbom`/`publish`) laufen erst bei einem echten Release; ein Trockenlauf ist nicht möglich, weil `workflow_dispatch` bei existierendem Tag nichts veröffentlicht. **Erster Release danach genau beobachten.**
- Action-SHA-Pinning: Diese Session darf fremde Repositories nicht lesen und konnte die SHAs nicht ermitteln (und erfindet keine). `node scripts/pin-actions.mjs` (mit eingeloggtem `gh`) pinnt alle 25 Stellen; `--check` eignet sich als CI-Schritt. Beim Pinnen von `dtolnay/rust-toolchain` `with: toolchain: stable` ergänzen.

## Offene Risiken

1. **Capabilities/CSP ungetestet in der echten App.** Entfernt wurden `opener:default`, `core:default` (ersetzt durch Event/App-Version/Resources) und die Standard-Rechte von dialog/notification/updater. Wenn danach Dialog, Benachrichtigung, Update-Prüfung oder Neustart nicht gehen, fehlt ein Recht – bitte vor dem Release einen Build manuell durchklicken.
2. NSIS-Installer (Ashen Crown): läuft im Staging-Ordner, Uninstaller-Registry zeigt auf den Staging-Pfad; außerhalb des Ordners kann er schreiben.
3. Ohne öffentlichen Schlüssel in `trust_config.json` ist kein signiertes Paket verifizierbar; Ausnahme läuft am 30.06.2027 ab.
4. Selbst hinzugefügte GitHub-Spiele ohne Manifest sind nicht mehr installierbar (Breaking Change, bewusst).
5. Widerruf wirkt nur über Launcher-Updates.
6. Cover-Download mit DNS-Pinning: Proxy-Einstellungen des Nutzers werden bewusst ignoriert.

## Migrationshinweise

- Bestehende Bibliotheken (Format v1) werden unverändert gelesen; ältere ohne `version` werden mit Backup migriert. Eine mit neuerem Launcher angelegte Bibliothek verhindert den Start (Datei bleibt unberührt).
- Neues Feld `process_start` in `RunningSession` ist optional; ältere Sitzungen bleiben lesbar.
- Bestehende Installationen und Installationsorte bleiben unverändert; neue `.grimoire-staging`-Ordner entstehen nur während einer Installation.

## Empfehlung für den nächsten Release

0.3.0 erst nach (a) Windows-Durchklicktest der App mit den neuen Capabilities/CSP, (b) grünem CI auf diesem PR, (c) Entscheidung zur Pinnung der Actions. Signierte Manifeste, öffentlicher Schlüssel und Katalogsignatur gehören laut Plan zu 0.4.0 (`sign_tool`, `TRUST_KEY_MANAGEMENT.md`). Das Release nicht auslösen, bevor der Workflow-Umbau einmal beobachtet werden kann.
