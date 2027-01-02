import { isNewerVersion } from '../version';
import type { MouseEvent } from 'react';
import type { Game, RunningSession } from '../types';
import { formatPlaytime, formatRelativeDay } from '../format';
import { Cover } from './Cover';

interface GameCardProps {
  game: Game;
  running: boolean;
  /** Neueste bekannte Version des verknüpften Repos (für den Update-Hinweis). */
  latestTag: string | null;
  /** Das Spiel wurde gebeten, sich zu schließen, läuft aber noch. */
  stopping?: boolean;
  onOpen: (id: string) => void;
  /** Rechtsklick (oder Menütaste) auf die Karte. */
  onMenu: (id: string, event: MouseEvent<HTMLElement>) => void;
}

export function GameCard({ game, running, latestTag, stopping, onOpen, onMenu }: GameCardProps) {
  const updateAvailable = Boolean(game.repo && game.install && isNewerVersion(latestTag, game.install.tag));
  const notInstalled = Boolean(game.repo) && !game.install;
  return (
    <button
      type="button"
      className={`card${running ? ' card--running' : ''}`}
      onClick={() => onOpen(game.id)}
      onContextMenu={(event) => onMenu(game.id, event)}
      aria-haspopup="menu"
      title={game.title}
    >
      <div className="card__cover">
        <Cover game={game} />
        {running && (
          <div className="card__live">
            <span className="pulse" />
            {stopping ? 'Wird beendet…' : 'Läuft gerade'}
          </div>
        )}
        {notInstalled && <div className="card__badge card__badge--install">Nicht installiert</div>}
        {!notInstalled && updateAvailable && <div className="card__badge card__badge--update">Update</div>}
      </div>
      <div className="card__body">
        <div className="card__title">{game.title}</div>
        <div className="card__meta">
          <span className="card__time">{formatPlaytime(game.stats.totalSeconds)}</span>
          <span className="card__dot">·</span>
          <span className="card__last">{formatRelativeDay(game.stats.lastPlayedAt)}</span>
        </div>
      </div>
    </button>
  );
}

export function gameIsRunning(running: RunningSession | null, gameId: string): boolean {
  return running?.gameId === gameId;
}
