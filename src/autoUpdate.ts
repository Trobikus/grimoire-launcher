/**
 * Automatische Updates: Was ist jetzt zu tun? Reine Logik ohne Oberfläche, damit sie sich ohne Browser testen
 * lässt (tests/autoUpdate.test.ts).
 *
 * Regeln:
 * - Nur installierte Repo-Spiele mit eingeschaltetem Schalter.
 * - Nie, während genau dieses Spiel läuft: Das Update beginnt erst, wenn es beendet ist.
 * - Ein vorhandener Eintrag der Download-Liste gehört dem Nutzer (er hat ihn gestartet, pausiert, oder er ist
 *   gescheitert) und wird nicht angefasst. Ausnahme: ein pausierter Eintrag, der noch als automatisch gilt. Den
 *   hat nicht der Nutzer angehalten, sondern ein Neustart des Launchers oder das laufende Spiel; er wird fortgesetzt.
 * - Jede Version wird pro Launcher-Sitzung höchstens einmal von selbst angestoßen. Scheitert sie oder bricht der
 *   Nutzer sie ab, gibt es keine Endlosschleife; der Fehler steht in der Download-Liste.
 */
import type { DownloadItem, Game } from './types';
import { isNewerVersion } from './version.ts';

export type AutoUpdateAction =
  /** Neue Version in die Warteschlange stellen. */
  | { kind: 'start'; gameId: string; tag: string }
  /** Ein unterbrochenes automatisches Update fortsetzen. */
  | { kind: 'resume'; gameId: string };

export interface AutoUpdateContext {
  games: readonly Game[];
  /** gameId -> neueste bekannte Version. */
  latestTags: Readonly<Record<string, string>>;
  downloads: readonly DownloadItem[];
  /** Spiel, das gerade läuft (null = keines). */
  runningId: string | null;
  /** Schlüssel (`attemptKey`) der Versionen, die in dieser Sitzung schon von selbst angestoßen wurden. */
  attempted: ReadonlySet<string>;
  /** Spiele, deren Eintrag vorerst nicht mehr von selbst fortgesetzt wird (zu viele Versuche ohne Ergebnis). */
  resumeBlocked: ReadonlySet<string>;
}

export function attemptKey(gameId: string, tag: string): string {
  return `${gameId}@${tag}`;
}

/** Gilt für dieses Spiel überhaupt ein automatisches Update? */
export function autoUpdateApplies(game: Game): boolean {
  return Boolean(game.repo && game.install && game.autoUpdate);
}

export function autoUpdateActions(ctx: AutoUpdateContext): AutoUpdateAction[] {
  const actions: AutoUpdateAction[] = [];
  for (const game of ctx.games) {
    if (!autoUpdateApplies(game) || ctx.runningId === game.id) continue;
    const download = ctx.downloads.find((d) => d.gameId === game.id);
    if (download) {
      if (download.state === 'paused' && download.isAuto && !ctx.resumeBlocked.has(game.id)) {
        actions.push({ kind: 'resume', gameId: game.id });
      }
      continue;
    }
    const latest = ctx.latestTags[game.id];
    if (latest && isNewerVersion(latest, game.install!.tag) && !ctx.attempted.has(attemptKey(game.id, latest))) {
      actions.push({ kind: 'start', gameId: game.id, tag: latest });
    }
  }
  return actions;
}

/**
 * Hinweis unter dem Schalter in der Spielansicht: Was passiert gerade mit dem automatischen Update?
 * `null`, wenn es nichts Besonderes zu sagen gibt.
 */
export function autoUpdateNote(game: Game, latest: string | null | undefined, download: DownloadItem | null, isRunning: boolean): string | null {
  if (!autoUpdateApplies(game)) return null;
  if (download?.waitsForGame) {
    const tag = download.tag ?? latest;
    return `${tag ? `Version ${tag}` : 'Die neue Version'} ist geladen und wird installiert, sobald du das Spiel beendest.`;
  }
  if (download) return null;
  if (isRunning && latest && isNewerVersion(latest, game.install!.tag)) {
    return `Version ${latest} wird geladen, sobald du das Spiel beendest.`;
  }
  return null;
}
