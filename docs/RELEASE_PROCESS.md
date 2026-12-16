# Release-Ablauf

Das Release baut alles und legt es als GitHub-Release in `Trobikus/grimoire-launcher` ab. Launcher und
Website holen sich ihre Daten direkt von dort, ein manueller Upload ist nicht nötig. Dafür muss das Repo
**öffentlich** sein (*Settings → General → Danger Zone → Change visibility*), sonst sind die Dateien ohne
Anmeldung nicht erreichbar.

## 1. Einrichtung (bereits erledigt)

Im privaten Repo unter *Settings → Secrets and variables → Actions*:

| Name | Art | Inhalt |
| --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | Secret | privater Update-Schlüssel (`grimoire-launcher.key`) |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Secret | Passwort dazu |
| `UPDATE_BASE_URL` | Variable, optional | überschreibt den Standard `https://github.com/Trobikus/grimoire-launcher/releases/latest/download` (nur nötig, wenn die Updates woanders liegen sollen) |

Der passende öffentliche Schlüssel steht in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`).
Geht der private Schlüssel verloren, können installierte Launcher keine Updates mehr annehmen:
bitte sicher sichern. Niemals Schlüssel einchecken oder im Chat teilen.

## 2. Neue Version veröffentlichen (automatisch)

1. Version in `package.json`, `src-tauri/Cargo.toml` und `src-tauri/tauri.conf.json` auf dieselbe Zahl setzen (z. B. `0.3.0`) und per Pull Request auf `main` mergen.
2. Das genügt. Der Workflow `Release` startet, sobald `src-tauri/tauri.conf.json` auf `main` geändert wird, und
   - bricht ab, wenn die drei Versionen nicht übereinstimmen,
   - tut nichts, wenn das Tag `v<version>` schon existiert,
   - führt Typecheck, Build und Rust-Tests aus,
   - baut NSIS- und MSI-Installer, signiert die Update-Pakete und erzeugt `latest.json`, `SHA256SUMS.txt` und `release-manifest.json`,
   - setzt das Tag `v<version>` und legt ein Release im privaten Repo an,
   - speichert zusätzlich das Build-Artefakt `website-v<version>` (Kopie aller Dateien, falls sie doch selbst gehostet werden sollen).
3. Fertig: Das neueste Release wird von GitHub als „Latest“ ausgeliefert, Launcher und Website sehen es sofort.

Manuell nachholen: *Actions → Release → Run workflow* (z. B. nach einem Fehlschlag, wenn das Tag noch nicht existiert).

## Dateinamen und Download-Link

Im Release liegen (Beispiel für Version 0.2.1):

| Datei | Zweck |
| --- | --- |
| `Grimoire-Launcher-Setup.exe` | **fester Name für den Download-Button**, immer die neueste Version |
| `Grimoire-Launcher_0.2.1_x64-setup.exe` | dieselbe Datei mit Version im Namen (wird vom Selbstupdate genutzt) |
| `Grimoire-Launcher_0.2.1_x64-setup.exe.sig` | Update-Signatur dazu |
| `Grimoire-Launcher_0.2.1_x64_en-US.msi` | MSI-Installer (für Firmen-Rollout, optional) |
| `latest.json` | Update-Beschreibung, wird vom Launcher abgefragt |
| `SHA256SUMS.txt`, `release-manifest.json` | Prüfsummen und Release-Infos |

Direkter Download-Link, immer die neueste Version:
`https://github.com/Trobikus/grimoire-launcher/releases/latest/download/Grimoire-Launcher-Setup.exe`.
Die Namen der versionierten Dateien stehen in `release-manifest.json`.

### Aktuelle Version auf der Website anzeigen

Die Website fragt die öffentliche GitHub-API ab, ohne Anmeldung:

- `GET https://api.github.com/repos/Trobikus/grimoire-launcher/releases/latest`
  liefert `tag_name` (z. B. `v0.2.1`), `published_at`, `body` (Release-Notizen) und `assets[]`
  mit `name`, `size` und `browser_download_url`.
- Alternativ ohne API-Limit: `https://github.com/Trobikus/grimoire-launcher/releases/latest/download/latest.json`
  enthält `version`, `pub_date` und die Download-Adresse.
- Die API erlaubt ohne Token 60 Anfragen pro Stunde und IP. Die Website sollte das Ergebnis serverseitig
  oder im Browser für einige Minuten zwischenspeichern.

## 3. Wie das Selbstupdate funktioniert

Der Launcher fragt beim Start und alle 6 Stunden `<UPDATE_BASE_URL>/latest.json` ab. Ist die
Version dort neuer, erscheint oben ein Hinweis mit „Jetzt aktualisieren“. Installiert wird nur,
wenn die Signatur zum eingebauten öffentlichen Schlüssel passt. Während ein Spiel läuft oder
installiert wird, ist der Knopf gesperrt.

Die Update-Adresse wird erst im Release-Build eingesetzt (`UPDATE_BASE_URL`). In
`tauri.conf.json` steht bewusst eine Platzhalteradresse, damit lokale Entwicklungsbuilds nie
produktive Updates ziehen.

## 4. Vertrauen und Signierung

- Updates sind mit dem Tauri-Updater-Schlüssel signiert.
- `SHA256SUMS.txt` erkennt beschädigte Downloads, ersetzt aber keine Signatur.
- Es gibt noch kein Windows-Authenticode-Zertifikat: Beim ersten Start einer frisch geladenen
  Setup-Datei kann Windows SmartScreen warnen. Das Zertifikat ist ein eigener, kostenpflichtiger Schritt.
