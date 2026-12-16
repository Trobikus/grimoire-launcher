# Release-Ablauf

Der Quellcode bleibt im privaten Repo `Trobikus/grimoire-launcher`. Veröffentlicht wird der
Launcher auf der eigenen Website: Das Release baut alles und legt ein fertiges Website-Paket
bereit, das du dort hochlädst.

## 1. Einmalige Einrichtung

Unter *Settings → Secrets and variables → Actions* im privaten Repo:

| Name | Art | Inhalt |
| --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | Secret | privater Update-Schlüssel (`grimoire-launcher.key`) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Secret | Passwort dazu |
| `UPDATE_BASE_URL` | Variable | Ordner auf der Website, in dem die Dateien liegen: `https://grimoire-interactive.de/launcher` (mit `https://`, ohne Schrägstrich am Ende) |

Der passende öffentliche Schlüssel steht in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`).
Geht der private Schlüssel verloren, können installierte Launcher keine Updates mehr annehmen:
bitte sicher sichern. Niemals Schlüssel einchecken oder im Chat teilen.

## 2. Neue Version veröffentlichen

1. Version in `package.json`, `src-tauri/Cargo.toml` und `src-tauri/tauri.conf.json` auf dieselbe Zahl setzen (z. B. `0.2.0`).
2. Auf `main` mergen, dann `git tag v0.2.0 && git push origin v0.2.0`.
3. Der Workflow `Release` prüft Tag und Versionen, führt Typecheck, Build und Rust-Tests aus,
   baut NSIS- und MSI-Installer, signiert die Update-Pakete und erzeugt `latest.json`,
   `SHA256SUMS.txt` und `release-manifest.json`.
4. Ergebnis: ein Release im privaten Repo (nur du siehst es) und das Build-Artefakt
   `website-v0.2.0` in der Actions-Ansicht des Laufs.
5. Den Inhalt von `website-v0.2.0` in den Website-Ordner (`UPDATE_BASE_URL`) hochladen.
   `latest.json` muss zuletzt hochgeladen werden, damit Launcher nie auf eine noch fehlende Datei zeigen.

## Dateinamen und Download-Link

Im Website-Ordner liegen (Beispiel für Version 0.2.0):

| Datei | Zweck |
| --- | --- |
| `Grimoire-Launcher-Setup.exe` | **fester Name für den Download-Button**, immer die neueste Version |
| `Grimoire-Launcher_0.2.0_x64-setup.exe` | dieselbe Datei mit Version im Namen (wird vom Selbstupdate genutzt) |
| `Grimoire-Launcher_0.2.0_x64-setup.exe.sig` | Update-Signatur dazu |
| `Grimoire-Launcher_0.2.0_x64_en-US.msi` | MSI-Installer (für Firmen-Rollout, optional) |
| `latest.json` | Update-Beschreibung, wird vom Launcher abgefragt |
| `SHA256SUMS.txt`, `release-manifest.json` | Prüfsummen und Release-Infos |

Direkter Download-Link: `https://grimoire-interactive.de/launcher/Grimoire-Launcher-Setup.exe`.
Die genauen Namen der versionierten Dateien stehen am Ende jedes Release-Laufs im Log des Schritts
„Website-Paket zusammenstellen“ und in `release-manifest.json`.

Die Marketingseite `https://grimoire-interactive.de/games` verlinkt für Neuinstallationen auf
`https://grimoire-interactive.de/launcher/Grimoire-Launcher-Setup.exe`. Der Pfad `/launcher` ist
frei wählbar; wird er geändert, nur die Variable `UPDATE_BASE_URL` anpassen.

## 3. Wie das Selbstupdate funktioniert

Der Launcher fragt beim Start und alle 6 Stunden `<UPDATE_BASE_URL>/latest.json` ab. Ist die
Version dort neuer, erscheint oben ein Hinweis mit „Jetzt aktualisieren“. Installiert wird nur,
wenn die Signatur zum eingebauten öffentlichen Schlüssel passt. Während ein Spiel läuft oder
installiert wird, ist der Knopf gesperrt.

Die Update-Adresse wird erst im Release-Build eingesetzt (Variable `UPDATE_BASE_URL`). In
`tauri.conf.json` steht bewusst eine Platzhalteradresse, damit lokale Entwicklungsbuilds nie
produktive Updates ziehen.

## 4. Vertrauen und Signierung

- Updates sind mit dem Tauri-Updater-Schlüssel signiert.
- `SHA256SUMS.txt` erkennt beschädigte Downloads, ersetzt aber keine Signatur.
- Es gibt noch kein Windows-Authenticode-Zertifikat: Beim ersten Start einer frisch geladenen
  Setup-Datei kann Windows SmartScreen warnen. Das Zertifikat ist ein eigener, kostenpflichtiger Schritt.
