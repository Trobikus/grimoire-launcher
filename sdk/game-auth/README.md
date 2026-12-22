# @grimoire/game-auth

Prüft in einem Spiel, ob das Konto, das das Spiel über den Grimoire Launcher gestartet hat, das Spiel besitzt. Keine Abhängigkeiten, nur `fetch`; läuft in Browser, Tauri/Electron-Webview, Node, Deno und Bun. Entwurf, siehe `docs/GAME_LOGIN.md` im Launcher-Repo.

```ts
import { EntitlementGuard, readLaunchContext } from './src/index.ts'

const guard = new EntitlementGuard({
  productId: 'grimoire.ashen-crown',
  launch: readLaunchContext(process.env, { consume: true }), // Node; in Tauri siehe docs/GAME_LOGIN.md
  onChange: (s) => console.log(s.status),
})
await guard.start()
if (!guard.canPlay) { /* Sperrbildschirm: guard.state.reason */ }
```

- `state`: `pending`, `verified`, `offline` (Netz weg, Frist läuft), `denied(reason)`.
- `canPlay`: `true` bei `verified` und `offline` innerhalb der Frist.
- `check()` prüft einmal (nie ein Wurf), `start()` prüft und wiederholt alle ~15 min, `stop()` löscht das Token aus dem Speicher.
- Das Token steht nie im Zustand, nie in Fehlern, nie im Log.

`npm install && npm test && npm run typecheck`
