/**
 * Einträge des Rechtsklick-Menüs einer Spielkarte – je nach Zustand des Spiels.
 * Reine Logik ohne Oberfläche, damit sie sich ohne Browser testen lässt (tests/gameMenu.test.ts).
 */
import type { DownloadItem, Game } from './types';
import { isActive, isPending } from './downloads.ts';

export type GameMenuAction =
  | 'play'
  | 'stop'
  | 'stopAgain'
  | 'forceStop'
  | 'install'
  | 'retry'
  | 'update'
  | 'showDownload'
  | 'details'
  | 'openFolder'
  | 'verify'
  | 'cancelVerify'
  | 'edit'
  | 'uninstall'
  | 'remove';

/** Stand von „Spiel beenden“: nichts angefragt, höflich gebeten, oder das Spiel reagiert nicht. */
export type StopPhase = 'idle' | 'requested' | 'unresponsive';

/** Stand von „Spiel beenden“ samt Fehlermeldung des letzten Versuchs (für die Spielansicht). */
export interface StopView {
  phase: StopPhase;
  message: string | null;
}

export interface GameMenuItem {
  action: GameMenuAction;
  label: string;
  /** Rot hervorgehoben: Die Aktion löscht etwas oder lässt Fortschritt verloren gehen. */
  danger?: boolean;
  /** Der Eintrag ist gerade nicht wählbar. */
  disabled?: boolean;
  /** Warum er nicht wählbar ist (steht unter dem Eintrag). */
  reason?: string;
}

export type GameMenuEntry = GameMenuItem | 'separator';

export interface GameMenuContext {
  game: Game;
  /** Dieses Spiel läuft gerade. */
  isRunning: boolean;
  /** Ein anderes Spiel läuft gerade (es kann immer nur eines laufen). */
  otherRunning: boolean;
  stopPhase: StopPhase;
  /** Eintrag dieses Spiels in der Download-Liste (null = nichts unterwegs). */
  download: DownloadItem | null;
  /** Die Dateien dieses Spiels werden gerade geprüft. */
  verifying: boolean;
  /** Es wird gerade ein anderes Spiel geprüft (es läuft immer nur eine Prüfung). */
  verifyBusyElsewhere: boolean;
  /** Neuere verfügbare Version (null = keine bekannt oder schon aktuell). */
  updateTag: string | null;
}

const blocked = (reason: string | null): Pick<GameMenuItem, 'disabled' | 'reason'> => (reason ? { disabled: true, reason } : {});

export function gameMenuEntries(ctx: GameMenuContext): GameMenuEntry[] {
  const { game, isRunning, download, verifying } = ctx;
  const repo = game.repo;
  const installed = Boolean(repo && game.install);
  const notInstalled = Boolean(repo) && !game.install;
  const pending = isPending(download);
  const failed = download?.state === 'failed';
  // Der Spielordner wird gerade ersetzt (der Download wird geprüft oder installiert).
  const swapping = download?.state === 'verifying' || download?.state === 'installing';
  const downloadActive = Boolean(download && isActive(download));

  const entries: GameMenuEntry[] = [];

  if (isRunning) {
    if (ctx.stopPhase === 'unresponsive') {
      entries.push({ action: 'stopAgain', label: 'Noch einmal ums Beenden bitten' });
      entries.push({ action: 'forceStop', label: 'Beenden erzwingen…', danger: true });
    } else if (ctx.stopPhase === 'requested') {
      entries.push({ action: 'stop', label: 'Wird beendet…', disabled: true });
    } else {
      entries.push({ action: 'stop', label: 'Spiel beenden' });
    }
  } else if (notInstalled) {
    if (pending) entries.push({ action: 'showDownload', label: 'Download anzeigen' });
    else if (failed) entries.push({ action: 'retry', label: 'Erneut versuchen' });
    else entries.push({ action: 'install', label: 'Installieren' });
  } else {
    const playBlocked = ctx.otherRunning
      ? 'Es läuft bereits ein anderes Spiel.'
      : swapping
        ? 'Das Spiel wird gerade aktualisiert.'
        : verifying
          ? 'Die Dateien werden gerade geprüft.'
          : null;
    entries.push({ action: 'play', label: 'Spielen', ...blocked(playBlocked) });
    if (installed) {
      if (pending) entries.push({ action: 'showDownload', label: 'Download anzeigen' });
      else if (failed) entries.push({ action: 'retry', label: 'Download erneut versuchen' });
      else if (ctx.updateTag) entries.push({ action: 'update', label: `Auf ${ctx.updateTag} aktualisieren` });
    }
  }
  entries.push({ action: 'details', label: 'Details anzeigen' });

  const manage: GameMenuEntry[] = [];
  if (game.exePath) manage.push({ action: 'openFolder', label: 'Installationsordner öffnen' });
  if (installed) {
    if (verifying) {
      manage.push({ action: 'cancelVerify', label: 'Dateiprüfung abbrechen' });
    } else {
      const verifyBlocked = isRunning
        ? 'Beende das Spiel zuerst.'
        : swapping
          ? 'Das Spiel wird gerade installiert.'
          : ctx.verifyBusyElsewhere
            ? 'Es wird gerade ein anderes Spiel geprüft.'
            : null;
      manage.push({ action: 'verify', label: 'Dateien prüfen', ...blocked(verifyBlocked) });
    }
  }
  if (!isRunning) manage.push({ action: 'edit', label: 'Bearbeiten' });
  if (manage.length > 0) entries.push('separator', ...manage);

  const changeBlocked = isRunning
    ? 'Beende das Spiel zuerst.'
    : downloadActive
      ? 'Brich zuerst den laufenden Download ab.'
      : verifying
        ? 'Die Dateien werden gerade geprüft.'
        : null;
  entries.push('separator');
  if (installed) entries.push({ action: 'uninstall', label: 'Deinstallieren…', ...blocked(changeBlocked) });
  entries.push({ action: 'remove', label: 'Aus Bibliothek entfernen…', danger: true, ...blocked(changeBlocked) });

  return entries;
}
