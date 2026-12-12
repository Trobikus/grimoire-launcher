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

Neue Launcher-Versionen werden per Git-Tag veröffentlicht:

1. Version in `package.json`, `src-tauri/Cargo.toml` und `src-tauri/tauri.conf.json` anheben (alle drei gleich).
2. Commit, dann `git tag v0.2.0 && git push origin v0.2.0`.
3. Der Workflow `Release` baut auf Windows NSIS- und MSI-Installer, signiert die Update-Pakete und
   veröffentlicht alles samt `latest.json` im öffentlichen Repo
   [`Trobikus/grimoire-launcher-releases`](https://github.com/Trobikus/grimoire-launcher-releases/releases).

Der Launcher prüft beim Start und alle 6 Stunden `releases/latest/download/latest.json` in diesem Repo.
Gibt es eine neuere Version, erscheint oben ein Hinweis; „Jetzt aktualisieren“ lädt das signierte Update,
installiert es und startet den Launcher neu. Ohne gültige Signatur wird kein Update installiert.

### Einmalige Einrichtung

1. Öffentliches Repo `Trobikus/grimoire-launcher-releases` mit einer README anlegen (der Branch `main` muss existieren).
2. Signierschlüssel erzeugen und **sicher aufbewahren** (geht er verloren, können bestehende Installationen keine Updates mehr annehmen):
   ```bash
   npx tauri signer generate -w ~/.tauri/grimoire-launcher.key
   ```
   Den ausgegebenen öffentlichen Schlüssel (Inhalt von `grimoire-launcher.key.pub`) in
   `src-tauri/tauri.conf.json` unter `plugins.updater.pubkey` eintragen.
3. Im privaten Repo unter *Settings → Secrets and variables → Actions* anlegen:
   - `TAURI_SIGNING_PRIVATE_KEY`: Inhalt von `grimoire-launcher.key`
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: das gewählte Passwort
   - `RELEASES_TOKEN`: ein feingranulares GitHub-Token nur für `grimoire-launcher-releases` mit *Contents: Read and write*

## Prüfungen

```bash
npm test               # Rust-Unit-Tests (Store, Tracker, Zeit, Prozesssteuerung)
npm run typecheck      # TypeScript streng prüfen
npm run build          # tsc + Vite-Production-Build
```

## Integrierter Store-Katalog

Der Launcher bringt einen eingebauten Katalog für die Spiele von Grimoire Interactive mit:
- **Ashen Crown** (`Trobikus/ashen-crown`): Automatische NSIS-Silent-Installation (`*-setup.exe` mit `/S` und `/D=`), findet die Spiel-EXE und räumt den Installer auf.
- **Archiv des Vergessens** (`Trobikus/archiv-des-vergessens`): Portable ZIP ohne OS im Dateinamen über Asset-Muster `archiv-des-vergessens.zip`.
- **Die Chroniken von Azeroth** (`Trobikus/Die-Chroniken-von-Azeroth`): Erscheint im Store mit Status „Noch kein Release“.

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
python scripts/make_icon.py src-tauri/icons/icon-source.png
npx tauri icon src-tauri/icons/icon-source.png
```
