# Paketsignierung, Trust Manager, Katalog (GL-SEC-003/004/005)

## Modell

- Jedes Release-Asset `X` bekommt ein Begleit-Asset **`X.manifest.json`** (signierte Hülle, `src-tauri/src/trust/manifest.rs`).
- Hülle = `{ payload: "<JSON-Text>", signature: { algorithm: "ed25519", keyId, signature(base64) } }`. Signiert werden die exakten UTF-8-Bytes von `payload` (keine Kanonisierung nötig).
- Nutzlast (Manifestversion 1): `packageId, gameId, publisherId, version, platform, archiveFormat, assetName, downloadUrl, sha256, size`. Unbekannte Felder und unbekannte Versionen werden abgelehnt.
- **Alle** Prüfungen laufen durch `trust::TrustManager` (Signatur, Schlüsselstatus, Widerruf, Publisher↔Schlüssel↔Repo, Plattform, Format, Größe, SHA-256). Der Installer ruft nur `verify_package`/`decide_unsigned` auf – und zwar *vor* dem Entpacken.
- Der Launcher enthält nur öffentliche Schlüssel (`src-tauri/src/trust/trust_config.json`). Private Schlüssel gehören nie in ein Repository, nie in den Launcher.
- Ein Paket mit Manifest, das nicht verifiziert, wird nie auf den „unsigniert“-Pfad zurückgestuft.
- **Bindung an Spiel und Release:** `gameId` muss `owner/name` des Repos sein, aus dem installiert wird, und `version` muss dem Release-Tag entsprechen (ein führendes `v` zählt nicht). So lässt sich ein altes, gültig signiertes Paket nicht unter einem neuen Release oder bei einem anderen Spiel wieder einspielen.
- **Kein Downgrade:** Ein Release, dessen Tag eindeutig älter ist als die installierte Version, wird nicht installiert (`install.rs`, `refuse_downgrade`). Bewusstes Zurückgehen: Spiel entfernen und neu installieren.
- **Signaturpflicht ohne Ausnahme (Stand 2026-12-30):** Die Übergangsregel für unsignierte Pakete von `Trobikus/ashen-crown` und `Trobikus/archiv-des-vergessens-2` ist beendet (`legacyUnsigned.repos` ist leer), weil beide Spiele signierte Manifeste veröffentlichen. Unsigniert = abgelehnt, für alle Repos. Folge: Ein Release ohne `<asset>.manifest.json` ist nicht installierbar.

## Erstmalige Einrichtung (einmalig, offline beim Publisher)

1. `cargo run --example sign_tool -- keygen <pfad>/grimoire-pkg.key grimoire-2027-a` – erzeugt den privaten Schlüssel (nur in dieser Datei; sichern, **nicht** einchecken) und gibt den Eintrag für `trust_config.json` aus.
2. Eintrag in `keys` ergänzen, `publisherId` auf `grimoire-interactive` setzen, Launcher-Release veröffentlichen (nur mit ausdrücklicher Freigabe).
3. Pro Release: `manifest` erzeugen, `sign` ausführen, `<asset>.manifest.json` als Release-Asset hochladen.

## Rotation

Stand 2026-12-23: `grimoire-2027-b` kam zusätzlich dazu (THALMYRA wird damit signiert). `grimoire-2027-a` bleibt vertraut. Launcher bis 0.4.0 kennen nur `grimoire-2027-a`.

Stand 2026-12-29: Der private Schlüssel `grimoire-2027-a` ist nicht mehr auffindbar. Neue Spielpakete werden mit `grimoire-2027-c` signiert. Launcher ohne diesen Eintrag (bis 0.5.0) lehnen solche Pakete ab, daher Manifeste erst nach dem Launcher-Release veröffentlichen.

Stand 2026-12-30: `grimoire-2027-a` ist widerrufen (`revoked.keys`), weil der private Schlüssel verloren ist und kein aktuelles Spielpaket mehr damit signiert ist. Der Katalog in `Trobikus/launcher-catalog` war zuletzt noch mit `a` signiert und muss mit `c` neu signiert werden, sonst gilt der eingebaute Katalog. `grimoire-2027-b` wird nicht mehr zum Signieren benutzt, bleibt aber vertraut, bis ein THALMYRA-Release mit `c` signiert ist (v0.4.8 trägt noch `b`); danach ebenfalls widerrufen.

Neuen Schlüssel mit neuer `keyId` aufnehmen und Launcher ausliefern; alten Schlüssel mit `validUntil` befristen (Überlappung, damit Altpakete verifizierbar bleiben). Danach neue Pakete nur noch mit dem neuen Schlüssel signieren und den alten Eintrag in einem späteren Launcher-Release entfernen.

## Widerruf

Kompromittierter Schlüssel: `keyId` in `revoked.keys`, einzelne Pakete in `revoked.packages`. Wirkt, sobald Nutzer den Launcher aktualisieren. **Grenze:** Es gibt (noch) keinen Online-Widerrufsdienst; ein Widerruf ist so schnell wie der Launcher-Update-Kanal. Ein späterer, selbst signierter Widerrufsdienst ist als Erweiterung vorgesehen.

## Katalog (GL-SEC-005)

- Remote-Katalog muss eine signierte Hülle sein; Nutzlast `{ schemaVersion: 1, games: [{ publisherId, owner, name, title, description, assetPattern?, coverUrl? }] }`.
- Validiert werden: Schemaversion, Bezeichner (`[A-Za-z0-9._-]`), eindeutige `owner/name`, Asset-Muster (`[A-Za-z0-9._+-]`), Cover nur `https` auf `raw.githubusercontent.com`, `objects.githubusercontent.com`, `grimoire-interactive.de`, Publisher↔Schlüssel↔Repo. **Ein einziger ungültiger Eintrag verwirft den ganzen Katalog.** Keine Pfade, keine Befehle.
- Der bisherige unsignierte Katalog (JSON-Liste in `Trobikus/launcher-catalog`) wird **ignoriert**; es gilt der eingebaute Katalog (Ashen Crown, Archiv des Vergessens, THALMYRA). Migration: Katalog mit `sign_tool` signieren und als Hülle unter derselben URL ablegen.
- Ein signierter Katalog ersetzt nie die Paketprüfung.
