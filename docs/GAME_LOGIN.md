# Spiel-Anmeldung: Launcher-Seite und Protokoll

Stand: 2026-12-22 · Status: **Entwurf, die Spielstart-Seite im Launcher ist noch nicht umgesetzt.** Dieser PR enthält Dokument, Prüfbibliothek und eine **abgeschaltete** Shopseite (Vorschau).
Gesamtkonzept, Entscheidungen G-1 bis G-10, Endpunkte und Bedrohungen: `docs/GRIMOIRE_GAME_LOGIN.md` im Repo `Grimoire-Interactive-Studio/Grimoire-Website` (PR #48). Shop: `docs/GRIMOIRE_SHOP_MODULE.md` dort.
Baut auf `docs/LAUNCHER_LOGIN.md` (PR #32) auf.

## 1. Worum es geht

Die Spiele sind **kostenlos**, starten aber **nur mit Grimoire-Konto, ohne Gastmodus**, damit Spielstände und Käufe dem spielenden Konto zugeordnet werden. Es gibt keine Besitzprüfung. Das Spiel fragt nur: „Welches Konto spielt mich?“

## 2. Wie das Token vom Launcher ans Spiel geht

Der Launcher gibt dem Spiel **nie** sein Zugriffs- oder Erneuerungstoken, sondern ein eigenes **Spiel-Token** (1 h, nur für dieses Spiel, nur für diese Abfrage).

Beim Start eines Spiels (`launch_game` in `commands.rs`):

1. Hat das Spiel eine `product_id` (neues Feld im Katalog, z. B. `grimoire.ashen-crown`)? Selbst hinzugefügte Spiele haben keine und starten wie bisher.
2. `AuthService::status()` muss angemeldet sein, sonst Meldung „Bitte melde dich an“ (die Sperre `AuthGate` verhindert das ohnehin).
3. `POST /api/account/game-tokens` mit dem Zugriffstoken, Body `{ "productId": … }`:
   - 200 `{ gameToken, expiresIn, productId, playerId }`: Token nur im Speicher des Launchers; `playerId` (kein Geheimnis) pro Spiel im Launcher-Speicher merken.
   - Netz fehlt: nur wenn der Launcher selbst noch innerhalb seiner Offline-Frist ist **und** für dieses Spiel eine gemerkte `playerId` aus den letzten **72 h** existiert, startet das Spiel ohne Token mit `GRIMOIRE_OFFLINE_UNTIL`. Sonst Fehlermeldung (Vorschaubild 03).
4. Der Kindprozess bekommt **nur über seine Umgebung**:

   | Variable | Inhalt |
   |---|---|
   | `GRIMOIRE_GAME_TOKEN` | 43 Zeichen `A-Za-z0-9_-`, fehlt beim Offline-Start |
   | `GRIMOIRE_PRODUCT_ID` | Produkt, das der Launcher gestartet hat (Gegenprobe im Spiel) |
   | `GRIMOIRE_PLAYER_ID` | 32 Hex-Zeichen, pseudonym |
   | `GRIMOIRE_OFFLINE_UNTIL` | nur beim Offline-Start: Ende der Erlaubnis in Millisekunden seit 1970 |

   Umsetzung in `process::spawn_game`: vorher alle geerbten `GRIMOIRE_*` per `env_remove` löschen, dann `Command::env` nur für diesen Kindprozess. **Nie** als Startargument (steht in der Prozessliste), nie in eine Datei, nie ins Log. Das Token-Feld im Rust-Typ bekommt ein `Debug`, das nichts ausgibt.

Spielzeit, Prozessüberwachung und Fenster bleiben wie sie sind.

## 3. Protokoll für jede Engine (Unity, Godot, Unreal, eigene)

Beide aktuellen Spiele (Ashen Crown, Archiv des Vergessens 2) sind Tauri-2-Anwendungen mit Web-Oberfläche: dort reicht die TypeScript-Bibliothek in `sdk/game-auth/`. Für andere Engines ist das Protokoll klein:

1. Beim Start `GRIMOIRE_GAME_TOKEN`, `_PRODUCT_ID`, `_PLAYER_ID`, `_OFFLINE_UNTIL` aus der Umgebung lesen. Kein Token und kein gültiger Offline-Start (Produkt stimmt, `PLAYER_ID` gesetzt, Frist nicht abgelaufen): **Spiel sperren**, Hinweis „Bitte über den Launcher anmelden“.
2. `GET https://grimoire-interactive.de/api/account/game-session` mit `Authorization: Bearer <Token>`. Nur `https`, **keine Weiterleitungen**, keine Cookies, Zeitlimit 8 s. Adresse fest im Spiel.
3. 200: `productId` ist die eigene ID und `playerId` hat 32 Hex-Zeichen, sonst ablehnen. `recheckSeconds` und `offlineGraceSeconds` auf 1 bis 60 min begrenzen. `playerId` ordnet Spielstände zu.
4. 401 `invalid_token`: Anmeldung beendet, Spiel sperren (Fortschritt vorher speichern). 401 `token_expired`: wenn der Start schon bestätigt wurde, weiterspielen und nicht mehr nachfragen, sonst über den Launcher neu starten.
5. Netzfehler, Zeitüberschreitung, 429, 5xx: **kein Urteil**. Weiterspielen bis `offlineGraceSeconds` nach der letzten Bestätigung, dann speichern und pausieren. **Käufe nie offline.**
6. Alle `recheckSeconds` wiederholen. Das Token nie loggen, nie speichern, nicht an Unterprozesse weitergeben.

## 4. Einbindung in ein Tauri-Spiel

Bibliothek: `sdk/game-auth/` (TypeScript, keine Abhängigkeiten, nur `fetch`). Die Datei `src/index.ts` genügt.

Rust-Seite (`src-tauri/src/main.rs` des Spiels): die Umgebung **früh lesen und dem Webview einmalig geben**.

```rust
use std::sync::Mutex;
use tauri::State;

#[derive(serde::Serialize, Default)]
struct LaunchContext { token: Option<String>, product_id: Option<String>, player_id: Option<String>, offline_until: Option<u64> }

struct Launch(Mutex<Option<LaunchContext>>);

#[tauri::command]
fn grimoire_launch_context(state: State<Launch>) -> LaunchContext {
    state.0.lock().unwrap().take().unwrap_or_default() // nur einmal abrufbar
}

fn main() {
    let ctx = LaunchContext {
        token: std::env::var("GRIMOIRE_GAME_TOKEN").ok(),
        product_id: std::env::var("GRIMOIRE_PRODUCT_ID").ok(),
        player_id: std::env::var("GRIMOIRE_PLAYER_ID").ok(),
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
import { AccountGuard } from '../sdk/game-auth/src/index.ts'

const raw = await invoke<{ token: string | null; product_id: string | null; player_id: string | null; offline_until: number | null }>('grimoire_launch_context')
const guard = new AccountGuard({
  productId: 'grimoire.ashen-crown', // fest im Spiel
  launch: { token: raw.token, productId: raw.product_id, playerId: raw.player_id, offlineUntil: raw.offline_until },
  onChange: () => { if (!guard.canPlay) showLockedScreen(guard.state) },
})
await guard.start()   // erste Prüfung, danach alle ~15 min
// Spielstände: guard.playerId; Shop und Cloud nur wenn guard.canPurchase
```

Die Tauri-Webview ruft den Worker über CORS auf (der Prüfpunkt erlaubt das). Ohne CORS: `fetch:` aus `@tauri-apps/plugin-http` übergeben.

Die Browser-Fassung von Ashen Crown entfällt (Entscheidung des Eigentümers, G-10): Spiele laufen nur noch über den Launcher, eine Browser-Anmeldung wird nicht gebraucht.

## 5. Shopseite (Vorschau, abgeschaltet)

`src/features/shop/` ist ein in sich geschlossenes Modul: Typen und die Schnittstelle `ShopApi`, Beispieldaten, Seite, Stil. `App.tsx` kennt nur `features/shop/index.ts`. Der Navigationseintrag erscheint nur bei `VITE_SHOP=1` beim Bau (Release-Builds setzen das nicht), und **Kaufen ist aus** (`SHOP_PURCHASES_ENABLED = false`). Es gibt keinen Netzwerkzugriff und keine Zahlungsdaten im Launcher: Kauf bedeutet später „Bezahlseite im Systembrowser öffnen“. Echte Umsetzung der `ShopApi` und Worker-Teil: `GRIMOIRE_SHOP_MODULE.md`.

## 6. Tests und Grenzen

`cd sdk/game-auth && npm install && npm test` (14 Tests, Node 22): Umgebung lesen, nur `https`, nur Bearer ohne Weiterleitung, Sperre ohne Token, Offline-Start nur mit Frist, Produkt und Spieler-ID, Abmeldung, Token abgelaufen, Offline-Frist samt Ablauf und Erholung, Begrenzung der Servervorgaben, `stop()` löscht das Token. `npx tsc --noEmit` im Launcher ist sauber.

**Nicht geprüft:** Start eines echten Spiels durch den Launcher (fehlt noch), Webview-CORS unter Windows, Zusammenspiel mit dem echten Worker (nicht deployt), Shop gegen einen Server.

Grenze: Die Sperre ist Bedienführung, kein Kopierschutz (L-7). Echten Schutz bieten nur serverseitige Funktionen (Cloud-Speicher, Käufe prüfen das Konto immer serverseitig).

## 7. Offen / nächste Schritte

1. Launcher: `product_id` im Katalog, `AuthService::game_token()`, `spawn_game` mit Umgebung, Offline-Speicher, Meldungen, Rust-Tests (Umgebung enthält nur die vier Variablen, Token nie im Debug-Text).
2. CI: `sdk/game-auth` in `ci.yml` aufnehmen (`npm test`, `tsc`).
3. Spiele: Bibliothek einbauen und Sperrbild zeigen.
4. Shop: siehe Shop-Dokument (Geschäftsgrundlage ändern, Zahlungsanbieter wählen).
