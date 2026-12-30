# Eigene Spiele aus der Grimoire-API

Ashen Crown und Archiv des Vergessens liegen in privaten Repos. Der Launcher holt sie deshalb nicht aus GitHub-Releases,
sondern über `GET /api/account/games/release?game=<slug>` (Anmeldung mit Scope `downloads:authorize`, Links 5 Minuten gültig).
Die signierte Paketprüfung bleibt unverändert. Alle anderen Repos laufen weiter über GitHub.

Zuordnung: `HOSTED` in `src-tauri/src/source.rs`, dazu `GAME_SLUGS` in der Website
(`worker/src/account/games.ts`, Beschreibung in `docs/GRIMOIRE_GAME_DOWNLOADS.md`).
