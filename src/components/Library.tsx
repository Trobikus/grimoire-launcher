import type { Game, RunningSession } from '../types';
import { formatPlaytime } from '../format';
import { GameCard, gameIsRunning } from './GameCard';

interface LibraryProps {
  games: Game[];
  running: RunningSession | null;
  /** gameId -> neueste bekannte Version des verknüpften Repos. */
  latestTags: Record<string, string>;
  onOpen: (id: string) => void;
  onAdd: () => void;
}

export function Library({ games, running, latestTags, onOpen, onAdd }: LibraryProps) {
  const totalSeconds = games.reduce((sum, g) => sum + g.stats.totalSeconds, 0);
  const sorted = [...games].sort((a, b) => {
    const ta = a.stats.lastPlayedAt ? Date.parse(a.stats.lastPlayedAt) : 0;
    const tb = b.stats.lastPlayedAt ? Date.parse(b.stats.lastPlayedAt) : 0;
    if (tb !== ta) return tb - ta; // zuletzt gespielt zuerst
    return a.title.localeCompare(b.title, 'de');
  });

  return (
    <section className="library">
      <header className="library__head">
        <div>
          <h2 className="library__title">Bibliothek</h2>
          <p className="library__summary">
            {games.length === 0
              ? 'Noch keine Spiele'
              : `${games.length} ${games.length === 1 ? 'Spiel' : 'Spiele'} · ${formatPlaytime(totalSeconds)} insgesamt`}
          </p>
        </div>
        <button type="button" className="btn btn--primary" onClick={onAdd}>
          <span className="btn__icon">+</span> Spiel hinzufügen
        </button>
      </header>

      {games.length === 0 ? (
        <div className="empty">
          <div className="empty__mark">G</div>
          <h3>Deine Bibliothek ist noch leer</h3>
          <p>Füge dein erstes Spiel hinzu – der Launcher misst ab dem ersten Start, wie lange du spielst.</p>
          <button type="button" className="btn btn--primary" onClick={onAdd}>
            <span className="btn__icon">+</span> Erstes Spiel hinzufügen
          </button>
        </div>
      ) : (
        <div className="grid">
          {sorted.map((game) => (
            <GameCard key={game.id} game={game} running={gameIsRunning(running, game.id)} latestTag={latestTags[game.id] ?? null} onOpen={onOpen} />
          ))}
        </div>
      )}
    </section>
  );
}
