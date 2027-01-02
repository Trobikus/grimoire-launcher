# Spiele von der Website laden

Stand 2026-12-31. Entscheidung des Inhabers: Spiele kommen von `grimoire-interactive.de` statt von GitHub, über das Konto. Server-Seite: `docs/GRIMOIRE_GAME_DOWNLOADS.md` im Website-Repository.

## Welche Spiele

Spiele des Kontosystems, also alle, für die `game_session::product_for_repo` eine Produkt-ID kennt (Ashen Crown, Archiv des Vergessens, THALMYRA). Selbst hinzugefügte Repos laufen weiter über GitHub-Releases.

## Ablauf (`server_source.rs`, `auth.rs`, `install.rs`)

1. **Update-Prüfung** (`fetch_latest_release`): `GET /api/account/games/release?productId=&platform=` mit dem Zugriffstoken des Launchers. Antwort: Version und Datei, kein Link. 10 Minuten Cache.
2. **Installation** (`install_game`): `POST /api/account/games/download`. Antwort: Link (5 Minuten gültig) und das signierte Paketmanifest.
3. Der Download läuft wie bisher (Fortsetzen per `Range`, Größe, SHA-256). Ein abgebrochener Download wird an Produkt, Version und Dateiname wiedererkannt, weil der Link bei jeder Freigabe neu ist.
4. **Vertrauensprüfung unverändert:** `trust::TrustManager` prüft Signatur, Herausgeber, Spiel, Version, Größe und SHA-256. Dem Server wird dabei nichts geglaubt: Er entscheidet nur, wer laden darf.

Der Link ist ein Geheimnis auf Zeit. Er bleibt im Rust-Teil, erreicht nie die Oberfläche und steht in keiner Log- oder Debug-Ausgabe. Der Launcher folgt nur Links der Form `/api/account/downloads/file?t=…` auf dem eigenen Kontoserver und dort keiner Weiterleitung.

## Antworten des Servers

| Antwort | Bedeutung | Launcher |
|---|---|---|
| 401 | nicht angemeldet | Hinweis, sich neu anzumelden |
| 403 `not_owned` | Bezahlspiel ohne Kauf, oder erstattet | Hinweis auf den Shop |
| 404 `no_release` | die Website hat (noch) kein Release dieses Spiels | **Rückfall auf das GitHub-Release** |
| 429, 5xx, offline | vorübergehend | Fehlermeldung, kein Rückfall |

## Übergang

Der Rückfall auf GitHub bei 404 gilt, solange ein Spiel noch nicht auf der Website veröffentlicht ist (auch ein Worker ohne die neuen Adressen antwortet mit 404). So kann der Launcher ausgeliefert werden, bevor alle Spiele hochgeladen sind. Sobald alle Spiele auf der Website liegen, kann der Rückfall in `install::select_package` und `commands::fetch_latest_release` entfernt werden. Für ein Bezahlspiel muss das öffentliche GitHub-Release ohnehin verschwinden, sonst lässt sich die Besitzprüfung umgehen.

Ältere Launcher (bis 0.5.x) laden weiter von GitHub. GitHub-Releases deshalb erst entfernen, wenn die neue Launcher-Version verteilt ist.

## Download-Verwaltung (`downloads.rs`)

Stand 2027-01-01. Installationen laufen über eine Warteschlange; es lädt immer genau ein Spiel.

- **Liste und Fortschritt:** Die Oberfläche bekommt die ganze Liste als `downloads:changed` (Zustand, Bytes, Geschwindigkeit, Restzeit je Spiel). Das frühere `install:progress` gibt es nicht mehr; `install:finished` meldet weiter Erfolg oder Fehler.
- **Pause, Fortsetzen, Abbrechen, Vorziehen:** Commands `pause_download`, `resume_download`, `cancel_download`, `prioritize_download`. Der laufende Download prüft den Wunsch zwischen zwei Datenblöcken und auch, während das Netz hängt. Bei Pause bleibt die `.part`-Datei liegen und wird per `Range` fortgesetzt; der Link der Website wird beim Fortsetzen neu geholt. Abbrechen verwirft das Geladene.
- **Bandbreitenlimit:** Einstellung `downloadLimitKbps` (0 = unbegrenzt), gilt sofort auch für den laufenden Download.
- **Speicherplatz:** Vor dem ersten Byte wird geprüft, ob der Rest des Downloads und die Installation passen (`diskspace.rs`; auf demselben Laufwerk zählt die Summe). Nach dem Download folgt bei ZIP die genaue Prüfung mit der entpackten Größe.
- **Neustart:** Die Liste steht in `downloads.json`. Nach einem Neustart sind alle Einträge pausiert und laden erst auf Knopfdruck weiter (Ausnahme: unterbrochene automatische Updates, siehe unten).
- **Läuft das Spiel,** wenn sein von Hand gestartetes Update installiert werden soll, scheitert der Eintrag mit Hinweis; der fertige Download bleibt liegen und „Erneut versuchen“ installiert ihn ohne neues Laden.
- Keine Daten seit 60 Sekunden gelten als Abbruch (fortsetzbar), statt wie früher bis zu sechs Stunden zu warten.

## Deinstallieren, Dateien prüfen, Reparieren, Spiel beenden

Stand 2027-01-02.

- **Deinstallieren (`uninstall_game`):** löscht nur die Spieldateien. Der Eintrag bleibt mit Spielzeit, Sitzungsverlauf und Deckbild als „Nicht installiert“ in der Bibliothek und lässt sich neu installieren. Der Ordner wird zuerst per Umbenennen nach `.grimoire-staging/<id>.….removed` beiseitegelegt (gelingt ganz oder gar nicht; hält ein Programm noch Dateien offen, bleibt die Installation unverändert), dann wird die Bibliothek gespeichert, dann gelöscht. Reste räumt `recover_interrupted` beim nächsten Start weg. Gelöscht wird nur ein Ordner, der genau `<spiel-id>` heißt. „Aus Bibliothek entfernen“ (`remove_game`) löscht wie bisher auch Eintrag und Spielzeit.
- **Prüfliste (`integrity.rs`):** Bei jeder Installation hält der Launcher Größe und SHA-256 jeder Datei fest, in `<daten>/manifests/<spiel-id>.json` (außerhalb des Spielordners). Sie entsteht vor dem Eintrag in die Bibliothek, also bevor das Spiel gestartet werden kann.
- **Dateien prüfen (`verify_game`, `cancel_verify`):** vergleicht den Spielordner mit der Prüfliste; Fortschritt als `verify:progress`. Es läuft höchstens eine Prüfung, nicht während das Spiel läuft. Zusätzliche Dateien (Spielstände, Protokolle) sind kein Fehler. Installationen aus Launcher-Versionen vor dieser Funktion haben keine Prüfliste: Dann wird nur die Startdatei geprüft und eine Neuinstallation angeboten.
- **Reparieren (`repair_game`):** stellt das Spiel als „Reparatur“ in die Download-Warteschlange. Das signierte Paket wird neu geladen und die Installation vollständig ersetzt (dieselben Prüfungen wie bei jeder Installation; gibt es eine neuere Version, wird diese installiert). Es werden nicht einzelne Dateien nachgeladen.
- **Spiel beenden (`stop_game`):** bittet das Spiel zuerst, sich zu schließen (Windows: `taskkill` ohne `/F`, Unix: SIGTERM). Reagiert es nach 8 Sekunden nicht, bietet die Oberfläche „Beenden erzwingen“ mit Rückfrage an (`force: true`; Windows: `taskkill /T /F`, Unix: SIGKILL). Vor beidem wird geprüft, dass die PID noch dem gestarteten Spiel gehört. Die Spielzeit der Sitzung wird in beiden Fällen gezählt.

## Automatische Updates und Patchnotizen

Stand 2027-01-02.

### Automatische Updates

- **Schalter je Spiel:** `Game.autoUpdate` in `library.json`, in der Spielansicht unter „Verwalten“ (`set_auto_update`). **Standard: ein.** Das Feld fehlt in älteren Bibliotheken und gilt dann als ein. Gründe: Updates laufen durch dieselben Prüfungen wie jede Installation (Signatur, SHA-256, kein Rückfall auf ältere Versionen, alte Installation bleibt bis zum Abschluss unangetastet), Spiele mit Kontoanmeldung brauchen meist die aktuelle Version, und so kennt man es von Steam. Wer es nicht möchte, schaltet es je Spiel aus.
- **Wer entscheidet:** Die Oberfläche prüft wie bisher beim Start und alle 30 Minuten die neueste Version. Was daraus folgt, steht als reine Logik in `src/autoUpdate.ts` (Tests: `tests/autoUpdate.test.ts`); `App.tsx` führt es aus.
- **Derselbe Weg wie von Hand:** `install_game` mit `auto: true` stellt das Update in die Download-Warteschlange (`DownloadManager::enqueue_auto`). Der Eintrag trägt `isAuto` und heißt auf der Seite „Downloads“ „Automatisches Update“. Bandbreitenlimit, Pause, Abbrechen und Vorziehen gelten unverändert.
- **Nie, während das Spiel läuft:** Läuft das Spiel, wird nichts angestoßen; das Update beginnt, sobald es beendet ist. Startet der Nutzer das Spiel, während das Update schon lädt, lädt es zu Ende und wartet dann (`Stop::GameRunning`, Eintrag pausiert mit `waitsForGame`, Anzeige „Wartet auf Spielende“). Nach dem Beenden setzt die Oberfläche den Eintrag fort; der fertige Download wird ohne neues Laden eingespielt. Ein von Hand gestartetes Update scheitert in dieser Lage wie bisher mit Hinweis.
- **Ein vorhandener Eintrag gehört dem Nutzer:** Steht für das Spiel schon etwas in der Liste (von Hand gestartet, pausiert, gescheitert), fasst das automatische Update es nicht an. Pausiert der Nutzer ein automatisches Update, gilt es fortan als von Hand gesteuert (`isAuto` fällt weg) und bleibt pausiert, auch nach einem Neustart.
- **Neustart des Launchers:** Ein dabei unterbrochenes automatisches Update behält `isAuto` in `downloads.json` und wird nach dem Start von selbst fortgesetzt. Alle anderen Einträge bleiben wie bisher pausiert.
- **Fehler sind sichtbar:** Ein gescheitertes automatisches Update bleibt als „Fehlgeschlagen“ mit Meldung in der Liste, der Launcher zeigt die Meldung an, und bei nicht fokussiertem Fenster kommt eine Desktop-Benachrichtigung (sofern eingeschaltet). Jede Version wird pro Launcher-Sitzung nur einmal von selbst angestoßen: Nach einem Fehler oder einem Abbruch durch den Nutzer gibt es keinen zweiten Anlauf von selbst („Erneut versuchen“ geht von Hand). Beim nächsten Start des Launchers wird es einmal erneut versucht.
- **Benachrichtigungen:** Mit automatischen Updates meldet der Launcher nicht „Update verfügbar“, sondern „wurde aktualisiert“, sobald die Version installiert ist. Ohne automatische Updates bleibt es bei „Update verfügbar“.
- **Ausschalten:** Ein schon laufendes automatisches Update läuft zu Ende; ein wartendes wird zu einem gewöhnlichen pausierten Eintrag (`DownloadManager::release_auto`).

### Patchnotizen

- **Quelle für Spiele von der Website** (Kontosystem, `game_session::product_for_repo`): dieselbe wie die Update-Prüfung, `GET /api/account/games/release`. Oben steht immer die Version, die die Website gerade ausliefert, mit dem optionalen Feld `notes` der Antwort (`server_source::latest_note`, derselbe Abruf und Cache wie die Update-Prüfung). Die GitHub-Releases des Repos ergänzen: den Text, falls die Website (noch) keinen mitliefert, und ältere Versionen als Verlauf. GitHub-Versionen, die neuer sind als die der Website, werden nicht gezeigt, weil der Launcher sie nicht installieren kann (`github::merge_release_notes`). Ist GitHub nicht erreichbar oder das Repo nicht öffentlich, bleibt die Version der Website.
- **Quelle für alle anderen Spiele:** der Beschreibungstext der GitHub-Releases des verknüpften Repos (`GET /repos/{owner}/{name}/releases`, `github::fetch_release_notes`). Entwürfe und Vorabversionen fehlen, weil der Launcher sie nie installiert.
- Katalog und Paketmanifest wurden nicht geändert: Beide lehnen unbekannte Felder ab (`deny_unknown_fields`), ein neues Feld dort hätte ältere Launcher ausgesperrt. Höchstens 10 Versionen, je höchstens 20 000 Zeichen, 10 Minuten Cache. Command: `fetch_release_notes`.
- **Anzeige:** Abschnitt „Patchnotizen“ in der Spielansicht (`PatchNotes.tsx`), auch für noch nicht installierte Spiele. Die neueste Version ist aufgeklappt, die installierte trägt „Installiert“, neuere tragen „Neu“.
- **Sicherheit:** Der Text ist nicht signiert und gilt als fremder Inhalt. `src/patchNotes.ts` macht daraus Bausteine (Überschrift, Absatz, Liste, Code, Zitat), die als React-Elemente gezeichnet werden; es entsteht nie HTML aus dem Text. HTML-Tags, Bilder und Linkziele werden entfernt, Links sind nicht anklickbar (Tests: `tests/patchNotes.test.ts`).
- **Leere Zustände:** kein öffentliches Repo oder keine Releases: „Noch keine Patchnotizen“. Release ohne Text: Hinweis an der Version. Netzfehler oder GitHub-Limit: Meldung mit „Erneut versuchen“.
- **Abhängigkeit:** Das Feld `notes` liefert die Website erst mit grimoire-website PR „Patchnotizen im Spiel-Release“. Bis dahin (und für Releases, die ohne Notizen veröffentlicht wurden) gilt für Website-Spiele der Text des gleichnamigen GitHub-Releases; ein Spiel ohne öffentliches Repo zeigt dann die Version ohne Text.
