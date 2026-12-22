# Spiel-Anmeldung: Launcher-Seite und Protokoll

Stand: 2026-12-22 · Status: **Entwurf, im Launcher noch nicht umgesetzt** (dieser PR enthält nur Dokument und Prüfbibliothek).
Gesamtkonzept, Entscheidungen G-1 bis G-9, Endpunkte und Bedrohungen: `docs/GRIMOIRE_GAME_LOGIN.md` im Repo `Grimoire-Interactive-Studio/Grimoire-Website`.
Baut auf `docs/LAUNCHER_LOGIN.md` (PR #32) auf.

## 1. Wie das Token vom Launcher ans Spiel geht

Der Launcher gibt dem Spiel **nie** sein Zugriffs- oder Erneuerungstoken, sondern ein eigenes **Spiel-Token** (1 h, nur für dieses Spiel, nur für die Besitzprüfung).

Beim Start eines Spiels (`launch_game` in `commands.rs`):

1. Hat das Spiel eine `product_id` (neues optionales Feld im Katalog; Beispiel `grimoire.ashen-crown`)? Selbst hinzugefügte Spiele haben keine und starten wie bisher ohne Token.
2. `AuthService::status()` muss angemeldet sein, sonst Fehlermeldung „Bitte anmelden“ (die Sperre `AuthGate` verhindert das ohnehin).
3. `POST /api/account/game-tokens` mit dem Zugriffstoken, Body `{ "productId": … }`:
   - 200: Token in den Speicher des Launchers, nicht auf die Platte.
   - 403 `not_entitled`: Spiel startet nicht, Meldung „Dieses Konto besitzt das Spiel nicht“ mit Link zum Konto.
   - Netz fehlt: nur wenn die letzte erfolgreiche Token-Ausgabe für dieses Spiel höchstens **72 h** zurückliegt, startet das Spiel ohne Token mit `GRIMOIRE_OFFLINE_UNTIL`. Der Zeitpunkt der letzten Ausgabe steht pro Spiel im Launcher-Speicher (Spielstand-Datei, kein Geheimnis).
4. Der Kindprozess bekommt **nur über seine Umgebung**:

   | Variable | Inhalt |
   |---|---|
   | `GRIMOIRE_GAME_TOKEN` | 43 Zeichen `A-Za-z0-9_-`, fehlt beim Offline-Start |
   | `GRIMOIRE_PRODUCT_ID` | Produkt, das der Launcher gestartet hat (Gegenprobe im Spiel) |
   | `GRIMOIRE_OFFLINE_UNTIL` | nur beim Offline-Start: Ende der Erlaubnis in Millisekunden seit 1970 |

   Umsetzung in `process::spawn_game`: vorher alle geerbten `GRIMOIRE_*` per `env_remove` löschen (der Launcher selbst wurde evtl. aus einem anderen Spiel gestartet), dann `Command::env` nur für diesen Kindprozess. **Nie** als Startargument (steht in der Prozessliste), nie in eine Datei, nie ins Log. Das Token-Feld im Rust-Typ bekommt ein `Debug`, das nichts ausgibt.

Der Launcher ändert beim Start eines Spiels sonst nichts: Spielzeit, Prozessüberwachung und Fenster bleiben wie sie sind.

## 2. Protokoll für jede Engine (Unity, Godot, Unreal, eigene)

Beide aktuellen Spiele (Ashen Crown, Archiv des Vergessens 2) sind Tauri-2-Anwendungen mit Web-Oberfläche: dort reicht die TypeScript-Bibliothek in `sdk/game-auth/`. Für andere Engines ist das Protokoll klein genug, es in einer Stunde nachzubauen:

1. Beim Start `GRIMOIRE_GAME_TOKEN`, `GRIMOIRE_PRODUCT_ID`, `GRIMOIRE_OFFLINE_UNTIL` aus der Umgebung lesen. Token ungültig oder fehlt und kein gültiger Offline-Start: Spiel entscheidet (siehe G-9).
2. `GET https://grimoire-interactive.de/api/account/game-entitlement` mit `Authorization: Bearer <Token>`. Nur `https`, **keine Weiterleitungen**, keine Cookies, Zeitlimit 8 s. Adresse fest im Spiel, nicht aus der Umgebung.
3. Antwort 200: `owned` ist `true` **und** `productId` ist die eigene ID, sonst ablehnen. `recheckSeconds` und `offlineGraceSeconds` auf 1 bis 60 min begrenzen. `playerId` (32 Hex) ist die pseudonyme Spieler-ID dieses Spiels.
4. Antwort 403 `not_entitled` oder 401 `invalid_token`: Spiel beenden bzw. sperren. 401 `token_expired`: wenn der Start schon bestätigt wurde, weiterspielen und nicht mehr nachfragen, sonst über den Launcher neu starten.
5. Netzfehler, Zeitüberschreitung, 429, 5xx: **kein Urteil**. Weiterspielen bis `offlineGraceSeconds` nach der letzten Bestätigung, dann Speichern und Pausieren.
6. Alle `recheckSeconds` wiederholen. Das Token nie loggen, nie speichern, nicht an Unterprozesse weitergeben.

## 3. Einbindung in ein Tauri-Spiel

Bibliothek: `sdk/game-auth/` (TypeScript, keine Abhängigkeiten, nur `fetch`). Kopieren oder per Git-Abhängigkeit einbinden; die Datei `src/index.ts` genügt.

Rust-Seite (`src-tauri/src/main.rs` des Spiels): die Umgebung **früh lesen und dem Webview einmalig geben**.

```rust
use std::sync::Mutex;
use tauri::State;

#[derive(serde::Serialize, Default)]
struct LaunchContext { token: Option<String>, product_id: Option<String>, offline_until: Option<u64> }

struct Launch(Mutex<Option<LaunchContext>>);

#[tauri::command]
fn grimoire_launch_context(state: State<Launch>) -> LaunchContext {
    state.0.lock().unwrap().take().unwrap_or_default() // nur einmal abrufbar
}

fn main() {
    let ctx = LaunchContext {
        token: std::env::var("GRIMOIRE_GAME_TOKEN").ok(),
        product_id: std::env::var("GRIMOIRE_PRODUCT_ID").ok(),
        offline_until: std::env::var("GRIMOIRE_OFFLINE_UNTIL").ok().and_then(|v| v.parse().ok()),
    };
    tauri::Builder::default()
        .manage(Launch(Mutex::new(Some(ctx))))
        .invoke_handler(tauri::generate_handler![grimoire_launch_context])
        .run(tauri::generate_context!())
        .expect("Tauri");
}
```

Webview-Seite:

```ts
import { invoke } from '@tauri-apps/api/core'
import { EntitlementGuard } from '../sdk/game-auth/src/index.ts'

const raw = await invoke<{ token: string | null; product_id: string | null; offline_until: number | null }>('grimoire_launch_context')
const guard = new EntitlementGuard({
  productId: 'grimoire.ashen-crown', // fest im Spiel
  launch: { token: raw.token, productId: raw.product_id, offlineUntil: raw.offline_until },
  onChange: (s) => { if (s.status === 'denied') showLockedScreen(s.reason) },
})
await guard.start()   // erste Prüfung, danach alle ~15 min
if (!guard.canPlay) showLockedScreen(guard.state)
```

Die Tauri-Webview ruft den Worker über CORS auf (der Prüfpunkt erlaubt das). Wer lieber ohne CORS arbeitet, übergibt `fetch:` aus `@tauri-apps/plugin-http`.

Ohne Launcher (Browser-Fassung, `npm run dev`): `guard.state` ist `denied(not_launched)`. Ob das ein Spielverbot ist, entscheidet das Spiel (G-9).

## 4. Tests und Grenzen

`cd sdk/game-auth && npm install && npm test` (14 Tests, Node 22): Umgebung lesen, nur `https`, nur Bearer ohne Weiterleitung, alle Urteile (`not_entitled`, `invalid_token`, `token_expired`, falsches Produkt, kaputte Antwort), Offline-Frist samt Ablauf und Erholung, Begrenzung der Servervorgaben, `stop()` löscht das Token.

**Nicht geprüft:** Start eines echten Spiels durch den Launcher (Launcher-Seite fehlt noch), Webview-CORS unter Windows, Zusammenspiel mit dem echten Worker (nicht deployt).

Grenze: Die Prüfung ist Bedienführung, kein Kopierschutz (L-7). Wer die Spieldatei ändern kann, kann die Prüfung entfernen. Echten Schutz bieten nur serverseitige Inhalte (Download-Berechtigung, Online-Dienste).

## 5. Offen / nächste Schritte

1. Launcher: `product_id` im Katalog (`Trobikus/launcher-catalog` und eingebauter Katalog), `AuthService::game_token()`, `spawn_game` mit Umgebung, Offline-Speicher, Meldungen in der Oberfläche, Rust-Tests (Umgebung enthält nur die drei Variablen, Token nie im Debug-Text).
2. CI: `sdk/game-auth` in `ci.yml` aufnehmen (`npm test`, `tsc`).
3. Spiele: Prüfung einbauen und entscheiden, was ohne Launcher passiert.
