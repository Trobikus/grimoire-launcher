# Eigener Titelbalken und Rechtsklick-Menü

## Titelbalken (`src/components/TitleBar.tsx`)

Das Fenster hat keinen Rahmen vom Betriebssystem mehr (`decorations: false` in `src-tauri/tauri.conf.json`). Den Titelbalken
zeichnet die Oberfläche selbst, auf jeder Ansicht – auch vor der Anmeldung (`src/main.tsx`).

- **Ziehen:** Linke Maustaste auf dem Balken verschiebt das Fenster (`startDragging`). Ein Doppelklick maximiert bzw. stellt
  wieder her.
- **Knöpfe:** Minimieren, Maximieren/Verkleinern, Schließen. Sie stehen wie bei Systemfenstern nicht in der Tab-Reihenfolge.
- **Schließen** bittet das Fenster nur, sich zu schließen. Ob der Launcher im Tray weiterläuft, entscheidet wie bisher das
  Backend (`on_window_event` in `lib.rs`) anhand der Einstellung „Beim Schließen in den Tray“. Alt+F4 geht denselben Weg.
- **Größe ändern** an den Fensterkanten übernimmt Tauri auch ohne Rahmen.
- Dialoge und die Großansicht beginnen unter dem Balken (`--titlebar-h`), damit das Fenster immer bedienbar bleibt.
- Nötige Rechte stehen in `src-tauri/capabilities/default.json` (`core:window:allow-…`).

Bekannte Grenze: Das Windows-11-Menü „Andocklayouts“, das beim Überfahren des Maximieren-Knopfs erscheint, gibt es bei
selbst gezeichneten Knöpfen nicht. Andocken per Ziehen an den Bildschirmrand und per Win+Pfeiltasten geht weiterhin.

## Rechtsklick-Menü der Spielkarten

Rechtsklick (oder Menütaste / Umschalt+F10) auf eine Spielkarte oder auf „Weiterspielen“ öffnet ein Menü. Welche Einträge
erscheinen, bestimmt allein `src/gameMenu.ts` (getestet in `tests/gameMenu.test.ts`, `npm run test:ui`):

| Zustand | Einträge oben |
| --- | --- |
| installiert | Spielen, ggf. „Auf vX aktualisieren“ |
| läuft | Spiel beenden; reagiert es nach 8 s nicht: „Noch einmal ums Beenden bitten“, „Beenden erzwingen…“ |
| nicht installiert | Installieren, bei laufendem Download „Download anzeigen“, nach Fehler „Erneut versuchen“ |

Darunter stehen immer „Details anzeigen“, je nach Spiel „Installationsordner öffnen“, „Dateien prüfen“, „Bearbeiten“ und
am Ende „Deinstallieren…“ und „Aus Bibliothek entfernen…“. Was gerade nicht geht, bleibt sichtbar, ist gesperrt und nennt
den Grund. Löschende Aktionen zeigen dieselbe Rückfrage wie die Spielansicht (`GameActionDialog.tsx`).

Das Menü des eingebetteten Browsers („Neu laden“, „Drucken“ …) ist abgeschaltet; in Textfeldern bleibt es, damit Kopieren
und Einfügen mit der Maus gehen.
