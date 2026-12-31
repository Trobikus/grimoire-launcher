import { useCallback, useEffect, useRef, useState } from 'react';
import './App.css';
import { api, errorMessage } from './api';
import type { CatalogEntry, Game, GameInput, GamePatch, InstallProgress, RunningSession } from './types';
import { formatPlaytime } from './format';
import { isNewerVersion } from './version';
import { notifyOnce } from './notify';
import { Library } from './components/Library';
import { GameDetail } from './components/GameDetail';
import { GameForm } from './components/GameForm';
import { SkeletonGrid } from './components/Skeleton';
import { LibraryIcon, SettingsIcon, ShopIcon, StoreIcon } from './components/Icons';
import { Store } from './components/Store';
import { Settings } from './components/Settings';
import { SHOP_PURCHASES_ENABLED, SHOP_VISIBLE, ShopPage, shopApi } from './features/shop';
import { UpdateBanner, useAppVersion } from './components/UpdateBanner';

type Editing = { mode: 'add' } | { mode: 'edit'; game: Game } | null;
type Tab = 'library' | 'store' | 'shop' | 'settings';

function App() {
  const [tab, setTab] = useState<Tab>('library');
  const [storeReset, setStoreReset] = useState(0);
  const [initialTabSet, setInitialTabSet] = useState(false);
  const [games, setGames] = useState<Game[]>([]);
  const [tracking, setTracking] = useState<RunningSession | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [editing, setEditing] = useState<Editing>(null);
  const [error, setError] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [installProgress, setInstallProgress] = useState<InstallProgress | null>(null);
  const [installingIds, setInstallingIds] = useState<Set<string>>(new Set());
  /** gameId -> neueste bekannte Version (für die Update-Badges auf den Karten). */
  const [latestTags, setLatestTags] = useState<Record<string, string>>({});
  const appVersion = useAppVersion();
  const gamesRef = useRef<Game[]>([]);
  gamesRef.current = games;

  // Fehlermeldungen blenden sich nach einer Weile selbst aus.
  useEffect(() => {
    if (!error) return;
    const t = window.setTimeout(() => setError(null), 12000);
    return () => window.clearTimeout(t);
  }, [error]);

  const refresh = useCallback(async () => {
    const [list, session] = await Promise.all([api.listGames(), api.getTracking()]);
    setGames(list);
    setTracking(session);
  }, []);

  // Initial laden + auf Backend-Events reagieren (Bibliothek geändert, Sitzung gestartet/beendet).
  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    refresh()
      .then(() => setLoaded(true))
      .catch((err) => setError(errorMessage(err)));

    api.onLibraryChanged(() => api.listGames().then(setGames).catch((err) => setError(errorMessage(err)))).then((un) => {
      if (disposed) un();
      else unlisteners.push(un);
    });
    api.onTrackingChanged((session) => {
      setTracking(session);
      api.listGames().then(setGames).catch((err) => setError(errorMessage(err)));
    }).then((un) => {
      if (disposed) un();
      else unlisteners.push(un);
    });

    api.onInstallProgress((progress) => {
      setInstallProgress(progress);
      setInstallingIds((prev) => new Set(prev).add(progress.gameId));
    }).then((un) => {
      if (disposed) un();
      else unlisteners.push(un);
    });

    api.onInstallFinished((result) => {
      setInstallingIds((prev) => {
        const next = new Set(prev);
        next.delete(result.gameId);
        return next;
      });
      setInstallProgress(null);
      if (result.error) {
        setError(`Installation fehlgeschlagen: ${result.error}`);
      } else if (result.tag) {
        // Neuinstallation: Version direkt übernehmen.
        setLatestTags((prev) => ({ ...prev, [result.gameId]: result.tag! }));
      }
      api.listGames().then(setGames).catch((err) => setError(errorMessage(err)));
    }).then((un) => {
      if (disposed) un();
      else unlisteners.push(un);
    });

    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !editing) setSelectedId(null);
    };
    window.addEventListener('keydown', onKey);

    return () => {
      disposed = true;
      unlisteners.forEach((un) => un());
      window.removeEventListener('keydown', onKey);
    };
    // `editing` nur im Key-Handler relevant; kein erneutes Anmelden der Listener nötig.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refresh]);

  // Beim allerersten Start (wenn die Bibliothek noch leer ist): Direkt den Store-Tab zeigen
  useEffect(() => {
    if (loaded && !initialTabSet) {
      if (games.length === 0) {
        setTab('store');
      }
      setInitialTabSet(true);
    }
  }, [loaded, games.length, initialTabSet]);

  // Neue Spielversion gefunden: einmal pro Spiel und Version benachrichtigen (nur bei nicht fokussiertem Fenster).
  useEffect(() => {
    for (const game of games) {
      const latest = latestTags[game.id];
      if (game.repo && game.install && latest && isNewerVersion(latest, game.install.tag)) {
        void notifyOnce(`game:${game.id}:${latest}`, `Update für ${game.title}`, `Version ${latest} ist verfügbar.`);
      }
    }
  }, [games, latestTags]);

  const selected = games.find((g) => g.id === selectedId) ?? null;
  const runningGame = tracking ? games.find((g) => g.id === tracking.gameId) ?? null : null;
  const totalSeconds = games.reduce((sum, g) => sum + g.stats.totalSeconds, 0);

  // Dezente Hintergrund-Prüfung beim Start: Für jedes Repo-Spiel die neueste
  // Version holen (Backend cachet 10 Minuten). Fehler bleiben still.
  useEffect(() => {
    if (!loaded) return;
    let disposed = false;
    const run = async () => {
      // Immer die aktuelle Bibliothek nehmen, damit neu hinzugefügte Spiele mitgeprüft werden.
      for (const game of gamesRef.current.filter((g) => g.repo)) {
        if (disposed) return;
        if (!game.repo) continue;
        try {
          const info = await api.fetchLatestRelease(game.repo.owner, game.repo.name, game.repo.assetPattern);
          if (!disposed) setLatestTags((prev) => ({ ...prev, [game.id]: info.tag }));
        } catch {
          // Still: kein Rate-Limit-Burn, keine Fehler-Toast beim Start.
        }
      }
    };
    void run();
    // Danach alle 30 Minuten erneut, damit neue Spiel-Versionen auch bei offenem Launcher auffallen.
    const timer = window.setInterval(() => void run(), 30 * 60 * 1000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [loaded]);

  const handleSave = async (input: GameInput) => {
    if (editing?.mode === 'edit') {
      const patch: GamePatch = { ...input };
      await api.updateGame(editing.game.id, patch);
    } else {
      await api.addGame(input);
    }
    setEditing(null);
  };

  const handlePlay = async () => {
    if (!selected) return;
    try {
      await api.launchGame(selected.id);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const handlePlayId = async (id: string) => {
    try {
      await api.launchGame(id);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const handleRemove = async () => {
    if (!selected) return;
    try {
      await api.removeGame(selected.id);
      setSelectedId(null);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const handleOpenFolder = async () => {
    if (!selected) return;
    try {
      await api.openGameFolder(selected.id);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const handleInstall = async () => {
    if (!selected) return;
    try {
      await api.installGame(selected.id);
      setInstallingIds((prev) => new Set(prev).add(selected.id));
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  // Installation direkt aus dem Store: Legt Bibliothekseintrag an, lädt Cover, startet Download.
  const handleStoreInstall = async (entry: CatalogEntry) => {
    try {
      let existingGame = games.find(
        (g) =>
          g.repo &&
          g.repo.owner.toLowerCase() === entry.owner.toLowerCase() &&
          g.repo.name.toLowerCase() === entry.name.toLowerCase()
      );

      let targetId = existingGame?.id;
      if (!existingGame) {
        let localCoverPath: string | null = null;
        if (entry.coverUrl) {
          try {
            localCoverPath = await api.importCoverFromUrl(entry.coverUrl);
          } catch (err) {
            console.warn('[store] Cover-Download nicht möglich:', err);
          }
        }

        const created = await api.addGame({
          title: entry.title,
          description: entry.description,
          exePath: '',
          args: '',
          workingDir: null,
          coverPath: localCoverPath,
          repo: {
            owner: entry.owner,
            name: entry.name,
            assetPattern: entry.assetPattern ?? null,
          },
        });
        targetId = created.id;
        const updatedList = await api.listGames();
        setGames(updatedList);
      }

      if (!targetId) return;

      await api.installGame(targetId);
      setInstallingIds((prev) => new Set(prev).add(targetId!));
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <img className="brand__mark" src="/favicon.svg" alt="" width={44} height={44} />
          <div className="brand__text">
            <div className="brand__studio">Grimoire Interactive</div>
            <div className="brand__name">
              Launcher{appVersion ? <span className="brand__version">v{appVersion}</span> : null}
            </div>
          </div>
        </div>

        <nav className="sidebar__nav" aria-label="Hauptnavigation">
          <button
            type="button"
            className={`nav-btn ${tab === 'library' ? 'nav-btn--active' : ''}`}
            aria-current={tab === 'library' ? 'page' : undefined}
            onClick={() => {
              setTab('library');
              setSelectedId(null);
            }}
          >
            <LibraryIcon /> Bibliothek
          </button>
          <button
            type="button"
            className={`nav-btn ${tab === 'store' ? 'nav-btn--active' : ''}`}
            aria-current={tab === 'store' ? 'page' : undefined}
            onClick={() => {
              setTab('store');
              setSelectedId(null);
              setStoreReset((n) => n + 1);
              setStoreReset((n) => n + 1);
            }}
          >
            <StoreIcon /> Store
          </button>
          {SHOP_VISIBLE && (
            <button
              type="button"
              className={`nav-btn ${tab === 'shop' ? 'nav-btn--active' : ''}`}
              aria-current={tab === 'shop' ? 'page' : undefined}
              onClick={() => {
                setTab('shop');
                setSelectedId(null);
              }}
            >
              <ShopIcon /> Shop
            </button>
          )}
          <button
            type="button"
            className={`nav-btn ${tab === 'settings' ? 'nav-btn--active' : ''}`}
            aria-current={tab === 'settings' ? 'page' : undefined}
            onClick={() => {
              setTab('settings');
              setSelectedId(null);
            }}
          >
            <SettingsIcon /> Einstellungen
          </button>
        </nav>

        <div className="app__status">
          {runningGame ? (
            <span className="app__live">
              <span className="pulse" />
              {runningGame.title} läuft
            </span>
          ) : games.length > 0 ? (
            <span className="app__summary">
              {games.length} {games.length === 1 ? 'Spiel' : 'Spiele'} · {formatPlaytime(totalSeconds)}
            </span>
          ) : null}
        </div>
      </aside>

      <div className="app__content">
      <UpdateBanner blocked={Boolean(tracking) || installingIds.size > 0} />

      {error && (
        <div className="alert alert--toast" role="alert">
          {error}
          <button type="button" className="alert__close" onClick={() => setError(null)} aria-label="Meldung schließen">
            ×
          </button>
        </div>
      )}

      <main className="app__main">
        {!loaded ? (
          <SkeletonGrid label="Bibliothek wird geladen…" />
        ) : tab === 'settings' ? (
          <Settings appVersion={appVersion} onError={setError} />
        ) : tab === 'shop' && SHOP_VISIBLE ? (
          <ShopPage api={shopApi} purchasesEnabled={SHOP_PURCHASES_ENABLED} online onError={setError} />
        ) : tab === 'store' ? (
          <Store
            games={games}
            installingIds={installingIds}
            installProgress={installProgress}
            latestTags={latestTags}
            resetSignal={storeReset}
            onInstallStoreGame={handleStoreInstall}
            onOpenGame={(id) => {
              setTab('library');
              setSelectedId(id);
            }}
            onError={setError}
          />
        ) : selected ? (
          <GameDetail
            game={selected}
            running={tracking}
            installing={installingIds.has(selected.id)}
            installProgress={installProgress?.gameId === selected.id ? installProgress : null}
            onBack={() => setSelectedId(null)}
            onPlay={handlePlay}
            onInstall={handleInstall}
            onEdit={() => setEditing({ mode: 'edit', game: selected })}
            onRemove={handleRemove}
            onOpenFolder={handleOpenFolder}
          />
        ) : (
          <Library
            games={games}
            running={tracking}
            latestTags={latestTags}
            onOpen={setSelectedId}
            onPlay={handlePlayId}
            onAdd={() => setEditing({ mode: 'add' })}
          />
        )}
      </main>

      </div>

      {editing && (
        <GameForm
          game={editing.mode === 'edit' ? editing.game : null}
          onSave={handleSave}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}

export default App;
