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
- **Neustart:** Die Liste steht in `downloads.json`. Nach einem Neustart sind alle Einträge pausiert und laden erst auf Knopfdruck weiter.
- **Läuft das Spiel,** wenn sein Update installiert werden soll, scheitert der Eintrag mit Hinweis; der fertige Download bleibt liegen und „Erneut versuchen“ installiert ihn ohne neues Laden.
- Keine Daten seit 60 Sekunden gelten als Abbruch (fortsetzbar), statt wie früher bis zu sechs Stunden zu warten.
