# Installer & Archivschutz (GL-SEC-001 / GL-SEC-002)

## Ablauf der Installation (`src-tauri/src/install.rs`)

1. Download nach `downloads/<id>/` (Größe + SHA-256, Resume) – Limit `max_download_bytes`.
2. Entpacken in `<Zielordner-Eltern>/.grimoire-staging/<id>.<nonce>.new` (gleiches Laufwerk wie das Ziel).
3. Validierung: ausführbare Datei vorhanden, regulär, nicht leer.
4. Journal schreiben, alte Installation per Rename in `*.bak` verschieben, Staging an den Zielort verschieben.
5. Library speichern (`register`). Schlägt das fehl, wird die Library im Speicher zurückgesetzt und die alte Installation zurückgeholt.
6. Backup + Journal + Staging löschen.

Jeder Fehler vor Schritt 6 lässt die vorherige Installation und den Library-Eintrag unverändert. Nach einem Absturz stellt `recover_interrupted` beim nächsten Start unterbrochene Austausche zurück (Journal-Zustand `swapping`) bzw. räumt auf (`committed`).

## Grenzen (Windows)

- Verzeichnis-Austausch ist nicht atomar (zwei Renames). Ein Absturz dazwischen wird per Journal beim Start repariert; bis dahin fehlt der Ordner kurz.
- Gesperrte Dateien (laufendes Spiel, Virenscanner, Explorer) lassen den Rename scheitern; der Launcher versucht es 5× und bricht dann mit verständlicher Meldung ab, die alte Installation bleibt.
- Ein Absturz exakt zwischen „Library gespeichert“ und „Journal committed“ führt beim Start zum Rollback der Dateien, während die Library schon die neue Version nennt (Fenster von Millisekunden). Folge: Update-Hinweis/Neuinstallation, kein Datenverlust.
- NSIS-Installer (`*-setup.exe`) laufen als externer Prozess in den Staging-Ordner und lassen sich nicht sandboxen; sie können auch außerhalb schreiben (Registry, Verknüpfungen). Der Ordner wird danach verschoben, ein vom Installer angelegter Uninstaller-Eintrag zeigt dann auf den Staging-Pfad. Das ist ein bekanntes Restrisiko; signierte Pakete (Phase B) mindern es.
- Speicherplatz wird nicht vorab berechnet; `StorageFull` wird erkannt und führt zu Abbruch + Rollback.
- Die Abbruch-Schnittstelle (`cancel`) ist im Kern vorhanden und getestet, aber noch nicht an einen UI-Button angeschlossen.

## Archivlimits (`ArchiveLimits::default()`, zentral in `archive.rs`)

| Limit | Standard |
|---|---|
| Download | 4 GiB |
| Entpackt gesamt | 8 GiB |
| Einträge | 50 000 |
| Einzeldatei | 4 GiB |
| Pfadtiefe / -länge | 32 / 240 Zeichen |
| Kompressionsverhältnis | 200:1, geprüft ab 64 MiB entpackt |

Unterstützte Formate: `.zip`, `.tar`, `.tar.gz`/`.tgz`, einzelne ausführbare Datei, NSIS-`-setup.exe`. `.msi` und `.dmg` werden ausdrücklich abgelehnt.
Abgelehnt (ganzes Archiv, nichts wird übersprungen): `..`, absolute/UNC-Pfade, Laufwerke, `:` (Alternate Data Streams), Steuerzeichen, reservierte Windows-Namen, Namen mit Endpunkt/-leerzeichen, Symlinks, Hardlinks, Geräte-/FIFO-Einträge, doppelte oder (case-insensitive) kollidierende Pfade, Datei/Ordner-Konflikte. Gezählt werden tatsächlich gelesene Bytes, nicht Header-Angaben.
