# Security-Hardening – Phase 0: Repository-Audit

Stand: main @ `a82fd65`, Launcher-Version **0.2.1** (`Cargo.toml`, `tauri.conf.json`, `package.json`).
Stack: Tauri 2, Rust (edition 2024), React/TypeScript, Windows primär.
Die Version wird durch diese Arbeit **nicht** erhöht (ein Versions-Bump auf `main` löst automatisch einen Release aus).

## 1. Ist-Zustand und Risiken

| ID | Bereich | Ist-Zustand | Risiko | Dateien |
|----|---------|-------------|--------|---------|
| GL-SEC-001 | Installer | `run_install` lädt zuerst nach `downloads/<id>/` (gut: Größe + SHA-256 aus GitHub-Digest, Resume), **löscht dann aber `install_dir` (`remove_dir_all`, Fehler nur geloggt)**, legt neu an, entpackt direkt dort hinein und speichert danach die Library. Schlägt Entpacken, exe-Suche oder `save()` fehl, ist die alte Installation weg; `library.json` zeigt evtl. noch auf die alte exe. Bei Absturz mittendrin bleibt ein halber Ordner. | **Kritisch** (Datenverlust) | `install.rs` |
| GL-SEC-002 | Archive | ZIP/TAR: Einträge mit `..` werden still übersprungen, absolute Pfade/Laufwerksbuchstaben/UNC werden durch Umwandlung in relative Pfade „entschärft“ (`C:` bleibt als Komponente → unter Windows ungültig/ADS-Risiko). Keine Limits für Größe, Dateizahl, Kompressionsverhältnis (ZIP-Bombe). Tar-`unpack` kann Symlinks/Hardlinks anlegen. Doppelte/kollidierende Pfade (Groß-/Kleinschreibung, Windows-reservierte Namen) ungeprüft. NSIS-Installer (`*-setup.exe /S`) wird **ausgeführt** – nicht kapselbar. | Hoch | `install.rs` |
| GL-SEC-003/004 | Signierung/Trust | Keine. Vertrauen basiert allein auf GitHub-Repo-Name + optionalem GitHub-SHA-256 (beweist keinen Publisher). Wenn GitHub kein Digest liefert, wird nur die Größe geprüft. | Hoch | `github.rs`, `install.rs` |
| GL-SEC-005 | Katalog | Eingebauter Katalog + optional `raw.githubusercontent.com/Trobikus/launcher-catalog/main/catalog.json`, ungeprüft gemerged, überschreibt integrierte Einträge, `owner`/`name`/`asset_pattern`/`cover_url` unvalidiert, kein Schema, keine Signatur. | Hoch | `catalog.rs`, `commands.rs` |
| GL-SEC-006 | CSP/Netz | `security.csp = null`. Cover-Import per URL: beliebiges Ziel, Redirects frei, keine Größen-/Formatprüfung (Endung/Content-Type, nicht Magic Bytes), landet unter `$APPDATA/covers` (Asset-Protokoll). Capability `default`: `core:default`, `opener:default`, `dialog:default`, `notification:default`, `updater:default`, `process:allow-restart`. Updater-Endpoint ist in `tauri.conf.json` ein Platzhalter (`update.invalid`), wird im Release-Workflow ersetzt. | Hoch (SSRF, XSS-Folgen) | `tauri.conf.json`, `capabilities/default.json`, `store.rs` |
| GL-SEC-007 | CI/CD | Actions nur auf Tags (`@v4`), nicht auf SHAs gepinnt. `ci.yml`: `permissions: contents: read` (gut), `--locked`, `npm ci`. `release.yml`: prüft Permissions/Secrets separat zu verifizieren. Kein `cargo audit`/`npm audit`, kein SBOM. | Mittel | `.github/workflows/*` |
| GL-QUAL-001 | Tests | 62 Rust-Unit-Tests (Install-Hilfsfunktionen, Store, Tracker, GitHub-Auswahl), keine Lebenszyklus-Tests des Installers, keine Frontend-Tests. | Mittel | `install.rs` |
| GL-QUAL-002 | Migration | `Library.version`/`LIBRARY_VERSION` vorhanden, `normalize()` setzt nur die Version; keine expliziten Schritte, kein Backup vor Migration. Korrupte Datei wird gesichert und durch leere Bibliothek ersetzt (kein Verlust der Datei, aber Nutzer sieht leere Bibliothek). | Mittel | `store.rs`, `model.rs` |
| GL-QUAL-003 | Prozesse | Laufende Sitzung speichert `pid`; `pid_alive` per `tasklist`/`kill -0` (PID-Wiederverwendung nicht erkannt), keine Prüfung von Startzeit/Exe-Pfad. Save-Fehler werden nur geloggt. Löschen/Installieren wird per `tracker.active()` gesperrt. | Mittel | `process.rs`, `tracker.rs`, `commands.rs` |

Positiv festgestellt: atomares Schreiben von `library.json` (tmp + rename), Mutex-geschützter State, `installing`-Set gegen Doppelinstallation, `delete_install_dir` löscht nur Ordner mit Namen = Spiel-ID, SHA-256-Prüfung und Resume funktionieren.

## 2. Testumgebung

Dieses Audit läuft auf Linux (Cloud-Container). `cargo test` benötigt dort GTK/WebKit-Entwicklungspakete (installiert). **Vor meinen Änderungen** schlagen 2 Tests unter Linux fehl, weil sie Windows-Pfade (`C:\Other`) erwarten: `store::tests::open_creates_dirs_and_persists_games`, `store::tests::update_changes_only_given_fields`. Sie sind unter Windows-CI (`windows-latest`) vorgesehen und kein Ergebnis meiner Änderungen. Windows-spezifisches Verhalten (Dateisperren, `MoveFileEx`, NSIS) kann hier nicht getestet werden und wird im Bericht ausdrücklich so ausgewiesen.

## 3. Geplante Änderungen

**Phase A**
1. Neues Modul `archive.rs`: zentrale `ArchiveLimits` (Defaults: Download ≤ 4 GiB, entpackt ≤ 8 GiB, ≤ 50 000 Dateien, Einzeldatei ≤ 4 GiB, Pfadtiefe ≤ 32, Pfadlänge ≤ 240, Kompressionsverhältnis ≤ 200:1 bei > 64 MiB). Pfadvalidierung **ablehnend statt überspringend**: `..`, absolut, Laufwerk (`C:`), UNC/`\\?\`, NUL/Steuerzeichen, ADS (`:`), reservierte Windows-Namen, Endungen mit Punkt/Leerzeichen; Symlinks/Hardlinks/Devices werden abgelehnt; Duplikate case-insensitive; Datei-vs-Ordner-Kollision. Kopierschleife zählt tatsächlich geschriebene Bytes (verlässt sich nicht auf Header).
2. `install.rs` wird transaktional: Download → Verifikation → Entpacken in `<root>/.staging/<id>-<nonce>` auf **demselben Volume** wie das Ziel → exe- und Datei-Validierung → Austausch per Rename: alt → `.backup`, staging → Ziel; Library speichern; bei **jedem** Fehler Rollback (backup zurück), Bereinigung. Journal-Datei (`.grimoire-txn.json`) für Crash-Recovery beim nächsten Start. Library wird erst nach erfolgreichem Austausch geändert und bei Speicherfehler zurückgerollt (Datei + In-Memory-Zustand).
3. NSIS-Installer-Assets: laufen nicht transaktional (externer Prozess). Wird als Grenze dokumentiert; Installation in Staging-Ordner, danach gleiche Austauschlogik.
4. E2E-Tests (`installer`-Lebenszyklus mit lokalen Fixture-Archiven, ohne Netzwerk) – dafür wird der Installationskern von Tauri/HTTP getrennt (reine Funktion `install_from_file`).

**Phase B** (nach Freigabe der Architektur-Entscheidungen, s. u.): `trust/` mit Ed25519 (`ed25519-dalek`), Manifest v1, Key-Store mit eingebetteten öffentlichen Schlüsseln, Rotation/Widerruf; Katalog-v1-Schema + Signatur; Migration des Legacy-Katalogs.
**Phase C**: strikte CSP, minimale Capabilities, Cover-Download mit Allowlist/IP-Prüfung/Redirect-Kontrolle/Magic-Bytes/Limit; Library-Migrationsschritte mit Backup; Prozess-Identität (PID + Startzeit + Exe).
**Phase D**: Actions auf SHAs pinnen, Permissions, `cargo audit`/`npm audit`, SBOM, Artefakt-Validierung.

## 4. Abhängigkeiten zwischen Maßnahmen

001 braucht 002 (sichere Extraktion in Staging) → 001/002 liefern die Test-Infrastruktur für QUAL-001 → 003 nutzt den Installationskern (Verifikation vor Entpacken) → 004 ist die zentrale Instanz für 003/005 → 005 setzt 004 voraus → 006 (Cover-Netzwerk) ist unabhängig, CSP muss zu Frontend/Cover-Asset-Protokoll passen → QUAL-002 vor 003-Rollout, falls das Library-Format (Publisher/Paket-ID in `InstallInfo`) erweitert wird → 007 zuletzt.

## 5. Migrationsrisiken

- Bestehende Installationen (`games/<id>/`, benutzerdefinierte Ordner, `InstallInfo.dir` optional) müssen unverändert weiterlaufen; der neue Installer nutzt `install_dir_for` weiter.
- Staging liegt neben dem Ziel (gleiches Volume → atomarer Rename). Bei benutzerdefiniertem Installordner heißt das ein verstecktes `.grimoire-staging` im Wurzelordner.
- Neue Library-Felder nur additiv (`#[serde(default)]`), damit Downgrade/Upgrade lesbar bleiben.
- **Phase B ist ein Breaking-Change-Risiko:** Signaturpflicht („Unsigned Packages werden abgelehnt“) lässt sich erst scharf schalten, wenn Releases von `ashen-crown` und `archiv-des-vergessens` signierte Manifeste veröffentlichen. Bis dahin braucht es eine dokumentierte, zeitlich begrenzte Übergangsregel für die beiden integrierten Spiele. Dazu wird vor Phase B gefragt.

## 6. Grenzen unter Windows (Phase A)

Ein Verzeichnis-Austausch ist nicht atomar (zwei Renames). Zwischen den Renames kann das Programm abstürzen; das Journal erlaubt beim nächsten Start Wiederherstellung. Rename scheitert, wenn eine Datei im Zielordner gesperrt ist (laufendes Spiel, Virenscanner, Explorer) – dann bleibt die alte Installation unverändert und der Nutzer erhält eine verständliche Meldung (mit Wiederholungsversuchen).
