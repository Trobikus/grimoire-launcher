# Grimoire Launcher

Eigener Launcher und Spielebibliothek für **Grimoire Interactive** – ähnlich wie Steam:
Bibliothek mit Deckbildern, Start per Klick und automatische Messung der Spielzeit
(Gesamtspielzeit, erstmalig / zuletzt gespielt, Sitzungsverlauf).

Gebaut mit **Tauri 2** (Rust) + **Vite** + **React/TypeScript**.

## Voraussetzungen

- Node.js ≥ 20 mit npm
- Rust (stable, MSVC-Toolchain) – <https://rustup.rs>
- Visual Studio Build Tools mit „Desktopentwicklung mit C++“ (Windows)
- WebView2 Runtime (Windows 11 enthält sie)

## Entwickeln

```bash
npm install
npm run tauri dev      # startet Vite + Rust-App mit Hot Reload
```

## Bauen (Installationsprogramm)

```bash
npm run tauri build
```

Erzeugt das Installationsprogramm unter `src-tauri/target/release/bundle/`
(NSIS-Setup und MSI für Windows).

## Releases und Selbstupdate

Wird die Version in `src-tauri/tauri.conf.json` auf `main` erhöht, startet der Workflow `Release` von allein: Er setzt
das Tag `vX.Y.Z`, baut die Windows-Installer, signiert die Update-Pakete und legt alles als GitHub-Release ab.
Der Launcher prüft beim Start und alle 6 Stunden `<UPDATE_BASE_URL>/latest.json` (Standard: die `latest.json` des
neuesten GitHub-Releases) und installiert Updates nur bei gültiger Signatur. Die Website fragt dasselbe Release ab
und zeigt so immer die aktuelle Version samt Download-Link an.

Einrichtung und Ablauf: [`docs/RELEASE_PROCESS.md`](docs/RELEASE_PROCESS.md).

## Prüfungen

```bash
npm test               # Rust-Unit-Tests (Store, Tracker, Zeit, Prozesssteuerung)
npm run typecheck      # TypeScript streng prüfen
npm run build          # tsc + Vite-Production-Build
```

## Integrierter Store-Katalog

Der Launcher bringt einen eingebauten Katalog für die Spiele von Grimoire Interactive mit:
- Ashen Crown und Archiv des Vergessens kommen aus der eigenen Ablage über die Grimoire-API, siehe [`docs/GAME_DOWNLOADS.md`](docs/GAME_DOWNLOADS.md).
- **Ashen Crown** (`Trobikus/ashen-crown`): Automatische NSIS-Silent-Installation (`*-setup.exe` mit `/S` und `/D=`), findet die Spiel-EXE und räumt den Installer auf.
- **Archiv des Vergessens** (`Trobikus/archiv-des-vergessens-2`): Portable ZIP ohne OS im Dateinamen über Asset-Muster `archiv-des-vergessens-2.zip`.
- **THALMYRA** (`Trobikus/thalmyra`): Portable ZIP `thalmyra-windows-x64.zip`. Das Repo enthält nur die fertigen Versionen, der Quellcode liegt in einem privaten Repo. Pakete werden nur signiert installiert.

Beim ersten Start (leere Bibliothek) öffnet sich direkt der Store-Tab. Ein Klick auf „Installieren“:
1. legt den Bibliothekseintrag an,
2. lädt das Deckbild aus dem Netz dauerhaft in `covers/`,
3. lädt das GitHub-Release-Asset herunter und installiert es geräuschlos.

Zusätzlich kann der Katalog dynamisch über `catalog.json` unter `raw.githubusercontent.com/Trobikus/launcher-catalog/main/catalog.json` erweitert oder aktualisiert werden (bei Netzwerkfehlern stiller Fallback auf den eingebauten Startkatalog).

## Spiele aus GitHub-Releases installieren

Der Launcher kann öffentliche GitHub-Repos direkt als Quelle nutzen – keine eigene Datenbank nötig.
Im Formular „Spiel hinzufügen“ einfach als Quelle **GitHub-Repo** wählen und `Eigentümer` + `Repo-Name`
eintragen. Der Launcher:

1. liest `releases/latest` des Repos (GitHub-API, ohne Login, Ergebnisse werden 10 Minuten gecacht),
2. wählt automatisch das Asset passend zum Betriebssystem und zur Architektur,
3. lädt es mit Fortschrittsbalken herunter und entpackt es nach
   `%APPDATA%\com.grimoireinteractive.launcher\games\<spiel-id>\`,
4. registriert die gefundene `.exe` als normales Spiel – Spielzeit-Tracking funktioniert ab dann
   wie bei lokal hinzugefügten Spielen.

Auf der Detailseite zeigt der Launcher die installierte Version und per Klick, ob es ein Update gibt;
bei einem Update ersetzt eine Neuinstallation die alte Version.

### Namenskonvention für Release-Dateien

Damit die automatische Auswahl funktioniert, das OS in den Dateinamen schreiben, z. B.:

```
nebelburg-v1.2.0-windows-x64.zip
nebelburg-v1.2.0-linux-x64.tar.gz
nebelburg-v1.2.0-macos-aarch64.tar.gz
```

- Erkannt werden u. a. `windows`/`win-x64`/`win64`, `linux`/`appimage`/`.deb`, `macos`/`darwin`/`.dmg`.
- Bei mehreren Varianten gewinnt die zur CPU-Architektur passende (`x64`/`x86_64`/`amd64` vs. `aarch64`/`arm64`).
- Quellcode-Pakete (`source`), Checksummen und Signaturen werden ignoriert.
- Passt nichts, oder der Name sagt das OS nicht: im Formular ein **Asset-Muster** setzen
  (Teilstring des Dateinamens, z. B. `portable`).

Unterstützte Formate: ZIP und TAR/TAR.GZ (inkl. Einzeldateien wie `.exe` oder `.AppImage`);
`.msi` und `.dmg` werden noch nicht automatisch installiert.

Hinweis: Ohne Login erlaubt GitHub 60 API-Anfragen pro Stunde und IP – für eine Handvoll Spiele
reicht das dank Cache problemlos. Beim Entfernen eines Repo-Spiels aus der Bibliothek wird auch
der Installationsordner gelöscht.

## Wie die Spielzeit gemessen wird

1. **Spielen** startet die `.exe` des Spiels als unabhängigen Prozess (das Spiel läuft weiter,
   auch wenn der Launcher geschlossen wird).
2. Im Hintergrund prüft der Launcher alle 2 s, ob der Prozess noch läuft, und merkt sich den
   letzten bestätigten Zeitpunkt (`lastSeen`).
3. Endet der Prozess, wird die Sitzung mit `lastSeen` als Ende eingetragen – der Messfehler
   beträgt dadurch höchstens 2 s pro Sitzung.
4. Die laufende Sitzung wird spätestens alle 15 s in `library.json` gesichert. Startet der
   Launcher neu, während das Spiel noch läuft, wird die Messung fortgesetzt; ist das Spiel
   bereits beendet, wird die Sitzung beim letzten gesicherten Zeitpunkt abgeschlossen.

Spiele mit einem eigenen Bootstrap-Programm (z. B. ein Starter, der die eigentliche `.exe`
startet und sich beendet), werden nur gemessen, solange das Startprogramm läuft. In dem Fall
die eigentliche Spiel-`.exe` als Programmdatei hinterlegen.

## Wo die Daten liegen

- `%APPDATA%\com.grimoireinteractive.launcher\library.json` – Bibliothek, Statistiken, Sitzungsverlauf
- `%APPDATA%\com.grimoireinteractive.launcher\covers\` – importierte Deckbilder

`library.json` kann gesichert oder auf einen anderen Rechner kopiert werden. Eine beschädigte
Datei wird beim Start umbenannt (`library.json.corrupt-<Zeitstempel>`) und nicht überschrieben.

## Projektstruktur

```
src/                      React-Oberfläche (Vite)
  api.ts                  Aufrufe an Rust (invoke) + Events
  format.ts               deutsche Formatierung (Spielzeit, „Heute/Gestern“, „vor N Tagen“)
  components/             Bibliothek, Store, Spieldetail, Formular, Deckbild
src-tauri/src/
  catalog.rs              Store-Katalog (eingebaut + Nachladen/Merge von catalog.json)
  model.rs                Datenmodell (Game, RepoLink, InstallInfo, GameStats, SessionRecord, RunningSession)
  github.rs               GitHub-Releases-API (Abruf, Cache, OS-/Arch-Asset-Auswahl, Junk-Filter)
  install.rs              Download mit Fortschritt, Entpacken (ZIP/TAR.GZ), NSIS-Silent-Setup, exe-Suche
  store.rs                library.json + Deckbilder aus Datei/URL (atomares Schreiben)
  tracker.rs              Spielzeit-Logik (Start, Tick, Ende, Wiederherstellung)
  process.rs              Spiel starten (detached), Prozessprüfung, Argument-Parser
  commands.rs             Tauri-Commands, Tracker-Thread, Events an die Oberfläche
  timeutil.rs             ISO-8601-Zeitstempel ohne externe Crates
scripts/                  Hilfsmittel: Icon erzeugen, Screenshot/UI-Probe
```

## Icon ändern

```bash
# Quelle: https://grimoire-interactive.de/favicon.svg (public/favicon.svg), als 1024x1024 PNG rendern
npx tauri icon pfad/zu/icon-1024.png
```

## Lizenz

Alle Rechte vorbehalten. Der Code ist zur Einsicht öffentlich, aber nicht frei nutzbar; siehe [`LICENSE`](LICENSE).
