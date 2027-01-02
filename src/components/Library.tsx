import { useMemo, useState, type MouseEvent } from 'react';
import type { Game, RunningSession } from '../types';
import { formatPlaytime, formatRelativeDay } from '../format';
import { isNewerVersion } from '../version';
import { GameCard, gameIsRunning } from './GameCard';
import { Cover } from './Cover';
import { SearchIcon } from './Icons';

interface LibraryProps {
  games: Game[];
  running: RunningSession | null;
  /** gameId -> neueste bekannte Version des verknüpften Repos. */
  latestTags: Record<string, string>;
  onOpen: (id: string) => void;
  onPlay: (id: string) => void;
  onAdd: () => void;
  /** Rechtsklick (oder Menütaste) auf eine Spielkarte oder auf „Weiterspielen“. */
  onMenu: (id: string, event: MouseEvent<HTMLElement>) => void;
  /** Spiel, das gerade gebeten wurde, sich zu schließen (null = keines). */
  stoppingId: string | null;
}

type Sort = 'recent' | 'title' | 'playtime';
type Filter = 'all' | 'installed' | 'updates';

const SORT_LABELS: Record<Sort, string> = {
  recent: 'Zuletzt gespielt',
  title: 'Name',
  playtime: 'Spielzeit',
};

const FILTER_LABELS: Record<Filter, string> = {
  all: 'Alle',
  installed: 'Installiert',
  updates: 'Updates',
};

const lastPlayed = (g: Game) => (g.stats.lastPlayedAt ? Date.parse(g.stats.lastPlayedAt) : 0);
const isInstalled = (g: Game) => (g.repo ? Boolean(g.install) : Boolean(g.exePath));

export function Library({ games, running, latestTags, onOpen, onPlay, onAdd, onMenu, stoppingId }: LibraryProps) {
  const [query, setQuery] = useState('');
  const [sort, setSort] = useState<Sort>('recent');
  const [filter, setFilter] = useState<Filter>('all');

  const totalSeconds = games.reduce((sum, g) => sum + g.stats.totalSeconds, 0);
  const hasUpdate = (g: Game) => Boolean(g.repo && g.install && isNewerVersion(latestTags[g.id] ?? null, g.install.tag));

  // Hero: das zuletzt gespielte, installierte Spiel (nur wenn es schon einmal gespielt wurde).
  const hero = useMemo(() => {
    const played = games.filter((g) => lastPlayed(g) > 0 && isInstalled(g));
    return played.sort((a, b) => lastPlayed(b) - lastPlayed(a))[0] ?? null;
  }, [games]);

  const visible = useMemo(() => {
    const q = query.trim().toLocaleLowerCase('de');
    const list = games.filter((g) => {
      if (q && !g.title.toLocaleLowerCase('de').includes(q)) return false;
      if (filter === 'installed') return isInstalled(g);
      if (filter === 'updates') return hasUpdate(g);
      return true;
    });
    return list.sort((a, b) => {
      if (sort === 'title') return a.title.localeCompare(b.title, 'de');
      if (sort === 'playtime' && b.stats.totalSeconds !== a.stats.totalSeconds) return b.stats.totalSeconds - a.stats.totalSeconds;
      if (sort === 'recent' && lastPlayed(b) !== lastPlayed(a)) return lastPlayed(b) - lastPlayed(a);
      return a.title.localeCompare(b.title, 'de');
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [games, query, sort, filter, latestTags]);

  const filtering = query.trim() !== '' || filter !== 'all';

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
        <>
          {hero && !filtering && (
            <div className="hero" onContextMenu={(event) => onMenu(hero.id, event)}>
              <Cover game={hero} className="hero__cover" />
              <div className="hero__body">
                <div className="hero__eyebrow">Weiterspielen</div>
                <h3 className="hero__title">{hero.title}</h3>
                <p className="hero__meta">
                  {formatPlaytime(hero.stats.totalSeconds)} gespielt · {formatRelativeDay(hero.stats.lastPlayedAt)}
                </p>
                <div className="hero__actions">
                  {gameIsRunning(running, hero.id) ? (
                    <span className="app__live">
                      <span className="pulse" /> {stoppingId === hero.id ? 'Wird beendet…' : 'Läuft gerade'}
                    </span>
                  ) : (
                    <button type="button" className="btn btn--primary" onClick={() => onPlay(hero.id)}>
                      ▶ Spielen
                    </button>
                  )}
                  <button type="button" className="btn" onClick={() => onOpen(hero.id)}>
                    Details
                  </button>
                </div>
              </div>
            </div>
          )}

          <div className="toolbar">
            <label className="search">
              <SearchIcon />
              <input
                type="search"
                className="search__input"
                placeholder="Bibliothek durchsuchen"
                aria-label="Bibliothek durchsuchen"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </label>
            <div className="chips" role="group" aria-label="Filter">
              {(Object.keys(FILTER_LABELS) as Filter[]).map((f) => (
                <button
                  key={f}
                  type="button"
                  className={`chip${filter === f ? ' chip--active' : ''}`}
                  aria-pressed={filter === f}
                  onClick={() => setFilter(f)}
                >
                  {FILTER_LABELS[f]}
                </button>
              ))}
            </div>
            <label className="sort">
              <span className="muted">Sortieren</span>
              <select className="input sort__select" value={sort} onChange={(e) => setSort(e.target.value as Sort)}>
                {(Object.keys(SORT_LABELS) as Sort[]).map((s) => (
                  <option key={s} value={s}>
                    {SORT_LABELS[s]}
                  </option>
                ))}
              </select>
            </label>
          </div>

          {visible.length === 0 ? (
            <div className="empty empty--compact">
              <h3>Nichts gefunden</h3>
              <p>Zu dieser Suche oder diesem Filter passt kein Spiel.</p>
              <button
                type="button"
                className="btn"
                onClick={() => {
                  setQuery('');
                  setFilter('all');
                }}
              >
                Zurücksetzen
              </button>
            </div>
          ) : (
            <div className="grid">
              {visible.map((game) => (
                <GameCard
                  key={game.id}
                  game={game}
                  running={gameIsRunning(running, game.id)}
                  latestTag={latestTags[game.id] ?? null}
                  stopping={stoppingId === game.id}
                  onOpen={onOpen}
                  onMenu={onMenu}
                />
              ))}
            </div>
          )}
        </>
      )}
    </section>
  );
}
