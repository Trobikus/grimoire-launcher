# @grimoire/game-auth

Sagt einem Spiel, **welches Grimoire-Konto** es über den Grimoire Launcher gestartet hat (Spielstände und Käufe werden diesem Konto zugeordnet) und hält das Spiel ohne Konto gesperrt. Keine Abhängigkeiten, nur `fetch`; läuft in Browser, Tauri/Electron-Webview, Node, Deno und Bun. Entwurf, siehe `docs/GAME_LOGIN.md`.

```ts
import { AccountGuard, readLaunchContext } from './src/index.ts'

const guard = new AccountGuard({
  productId: 'grimoire.ashen-crown',
  launch: readLaunchContext(process.env, { consume: true }), // Node; in Tauri siehe docs/GAME_LOGIN.md
  onChange: () => { if (!guard.canPlay) showLockedScreen(guard.state) },
})
await guard.start()
```

- `state`: `pending`, `signedIn`, `offline` (Netz weg, Frist läuft), `denied(reason)`.
- `canPlay`: `true` bei `signedIn` und `offline` innerhalb der Frist. `canPurchase`: nur `signedIn`.
- `playerId`: pseudonyme Spieler-ID für Spielstände (pro Spiel, nie die Konto-ID).
- `bearer`: Spiel-Token für eigene spätere Aufrufe (Shop, Cloud-Speicher), nur solange angemeldet.
- Läuft die Frist ab, meldet `start()` das von selbst über `onChange`, auch beim Offline-Start ohne Token. `canRecover` ist dann `false`: „Erneut versuchen“ hilft nicht, nur ein neuer Start über den Launcher.
- `check()` prüft einmal (nie ein Wurf), `start()` prüft und wiederholt alle ~15 min, `stop()` löscht das Token aus dem Speicher.
- Das Token steht nie im Zustand, nie in Fehlern, nie im Log.

`npm install && npm test && npm run typecheck`
