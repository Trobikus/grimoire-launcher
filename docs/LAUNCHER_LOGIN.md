# Kontoanmeldung im Launcher

Der Launcher verlangt beim ersten Öffnen die Anmeldung mit dem Grimoire-Konto, bevor Bibliothek oder Store erscheinen.

Das vollständige Design (Entscheidungen, Ablauf, Worker-Endpunkte, Bedrohungsmodell, offene Punkte) steht im Website-Repository:
`docs/GRIMOIRE_LAUNCHER_LOGIN.md` in `Grimoire-Interactive-Studio/Grimoire-Website`.

Launcher-seitig kurz:

- **Ablauf:** OAuth 2.0 Authorization Code + PKCE im Systembrowser, Rückkehr auf `http://127.0.0.1:<Zufallsport>/callback` (`src-tauri/src/auth.rs`). Das Passwort sieht der Launcher nie.
- **Token:** Zugriffstoken (1 h) und rotierendes Erneuerungstoken liegen in der Windows-Anmeldeinformationsverwaltung (`keyring`), nie in der Weboberfläche. Die Oberfläche kennt nur `signedOut` / `signedIn(username, offline)`.
- **Start:** Zugriffstoken noch gültig → ohne Netz weiter; sonst Erneuerung. Abgelehnt → Anmeldeseite. Offline → bis 14 Tage nach der letzten erfolgreichen Prüfung weiter (`OFFLINE_GRACE_MS`).
- **Sperre:** `AuthGate` (`src/auth.tsx`) umschließt `<App />`. Der Update-Banner läuft auch auf der Anmeldeseite, damit ein Fehler im Login per Selbstupdate behebbar bleibt.
- **Abmelden:** Einstellungen → Konto. Widerruft beim Server (bestmöglich) und löscht lokal in jedem Fall.
- **Grenze:** Die Sperre ist Bedienführung, kein Kopierschutz. Spieldateien liegen lokal.
- **Entwickeln:** Debug-Builds akzeptieren `GRIMOIRE_AUTH_BASE=http://127.0.0.1:<port>` für einen lokalen Worker (`npm run dev:api` im Website-Repo). Release-Builds ignorieren die Variable.
- **Veröffentlichen:** Erst Worker und Website mit Konto-System deployen, danach den Launcher releasen.
