import { useCallback, useEffect, useRef, useState } from 'react';
import './App.css';
import { api, errorMessage, VERIFY_CANCELLED } from './api';
import type { VerifyView } from './verify';
import type { CatalogEntry, DownloadItem, Game, GameInput, GamePatch, RunningSession } from './types';
import { formatPlaytime, formatSpeed } from './format';
import { isActive, isBusy, percentOf, stateLabel } from './downloads';
import { isNewerVersion } from './version';
import { notifyOnce } from './notify';
import { Library } from './components/Library';
import { GameDetail } from './components/GameDetail';
import { GameForm } from './components/GameForm';
import { SkeletonGrid } from './components/Skeleton';
import { DownloadIcon, LibraryIcon, SettingsIcon, ShopIcon, StoreIcon } from './components/Icons';
import { Downloads, type CompletedDownload } from './components/Downloads';
import { Store } from './components/Store';
import { Settings } from './components/Settings';
import { SHOP_PURCHASES_ENABLED, SHOP_VISIBLE, ShopPage, shopApi } from './features/shop';
import { UpdateBanner, useAppVersion } from './components/UpdateBanner';

type Editing = { mode: 'add' } | { mode: 'edit'; game: Game } | null;
type Tab = 'library' | 'store' | 'shop' | 'downloads' | 'settings';

/** So viele Sekunden Geschwindigkeitsverlauf zeigt die Download-Seite. */
const SPEED_HISTORY_SECONDS = 60;

function App() {
  const [tab, setTab] = useState<Tab>('library');
  const [storeReset, setStoreReset] = useState(0);
  const [initialTabSet, setInitialTabSet] = useState(false);
  const [games, setGames] = useState<Game[]>([]);
  const [tracking, setTracking] = useState<RunningSession | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [editing, setEditing] = useState<Editing>(null);
  const [error, setError] = useState<string | null>(null);
  /** Kurze Bestätigung einer gelungenen Aktion (z. B. „… wurde deinstalliert“). */
  const [notice, setNotice] = useState<string | null>(null);
  /** „Dateien prüfen“: laufende Prüfung oder ihr Ergebnis (höchstens eine gleichzeitig). */
  const [verify, setVerify] = useState<VerifyView | null>(null);
  const [loaded, setLoaded] = useState(false);
  /** Download-Liste (Warteschlange) mit Fortschritt je Spiel; kommt vollständig vom Backend. */
  const [downloads, setDownloads] = useState<DownloadItem[]>([]);
  /** In dieser Sitzung abgeschlossene Installationen (neueste zuerst). */
  const [completed, setCompleted] = useState<CompletedDownload[]>([]);
  const [speedHistory, setSpeedHistory] = useState<number[]>([]);
  const downloadsRef = useRef<DownloadItem[]>([]);
  /** Zuletzt gesehener Stand je Spiel – auch nachdem der Eintrag die Liste verlassen hat. */
  const lastSeenRef = useRef<Record<string, DownloadItem>>({});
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

  useEffect(() => {
    if (!notice) return;
    const t = window.setTimeout(() => setNotice(null), 7000);
    return () => window.clearTimeout(t);
  }, [notice]);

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

    const applyDownloads = (items: DownloadItem[]) => {
      downloadsRef.current = items;
      for (const item of items) lastSeenRef.current[item.gameId] = item;
      setDownloads(items);
    };
    // Erst zuhören, dann den Stand holen: so geht keine Änderung dazwischen verloren.
    api.onDownloadsChanged(applyDownloads).then((un) => {
      if (disposed) {
        un();
        return;
      }
      unlisteners.push(un);
      api.getDownloads().then((items) => !disposed && applyDownloads(items)).catch((err) => setError(errorMessage(err)));
    });

    api.onInstallFinished((result) => {
      if (result.error) {
        setError(`Installation fehlgeschlagen: ${result.error}`);
      } else if (result.tag) {
        const tag = result.tag;
        // Neuinstallation: Version direkt übernehmen.
        setLatestTags((prev) => ({ ...prev, [result.gameId]: tag }));
        const isUpdate = lastSeenRef.current[result.gameId]?.isUpdate ?? false;
        const isRepair = lastSeenRef.current[result.gameId]?.isRepair ?? false;
        setCompleted((prev) => [{ gameId: result.gameId, tag, isUpdate, isRepair }, ...prev.filter((c) => c.gameId !== result.gameId)]);
        // Die Spieldateien sind neu: Ein altes Prüfergebnis gilt nicht mehr.
        setVerify((prev) => (prev && prev.gameId === result.gameId && prev.phase !== 'running' ? null : prev));
      }
      api.listGames().then(setGames).catch((err) => setError(errorMessage(err)));
    }).then((un) => {
      if (disposed) un();
      else unlisteners.push(un);
    });

    api.onVerifyProgress((progress) => {
      setVerify((prev) => (prev && prev.phase === 'running' && prev.gameId === progress.gameId ? { ...prev, progress } : prev));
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

  // Geschwindigkeitsverlauf für die Download-Seite: einmal pro Sekunde, solange etwas lädt.
  const downloading = downloads.some((d) => d.state === 'downloading');
  useEffect(() => {
    if (!downloading) {
      setSpeedHistory([]);
      return;
    }
    const sample = () => {
      const current = downloadsRef.current.find((d) => d.state === 'downloading');
      setSpeedHistory((prev) => [...prev, current?.speedBps ?? 0].slice(-SPEED_HISTORY_SECONDS));
    };
    sample();
    const timer = window.setInterval(sample, 1000);
    return () => window.clearInterval(timer);
  }, [downloading]);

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
  const downloadOf = (id: string | null | undefined) => (id ? downloads.find((d) => d.gameId === id) ?? null : null);
  const activeDownload = downloads.find(isActive) ?? null;
  const activeDownloadGame = activeDownload ? games.find((g) => g.id === activeDownload.gameId) ?? null : null;
  const activePercent = percentOf(activeDownload);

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

  // Fehler dieser drei Aktionen zeigt die Rückfrage in der Spielansicht selbst an (sie bleibt dafür offen).
  const handleRemove = async () => {
    if (!selected) return;
    const { id, title } = selected;
    await api.removeGame(id);
    setSelectedId(null);
    setCompleted((prev) => prev.filter((c) => c.gameId !== id));
    setVerify((prev) => (prev?.gameId === id ? null : prev));
    setNotice(`${title} wurde aus der Bibliothek entfernt.`);
  };

  const handleUninstall = async () => {
    if (!selected) return;
    const { id, title } = selected;
    const result = await api.uninstallGame(id);
    setCompleted((prev) => prev.filter((c) => c.gameId !== id));
    setVerify((prev) => (prev?.gameId === id ? null : prev));
    setGames(await api.listGames());
    if (result.leftover) {
      setError(
        `${title} wurde deinstalliert, aber einige Dateien ließen sich nicht löschen (${result.leftover}). Der Launcher räumt sie beim nächsten Start weg.`,
      );
    } else {
      setNotice(`${title} wurde deinstalliert. Spielzeit und Verlauf bleiben erhalten.`);
    }
  };

  const handleStop = async (force: boolean) => {
    if (!selected) return;
    await api.stopGame(selected.id, force);
  };

  const handleVerify = async (id: string) => {
    setVerify({ gameId: id, phase: 'running', progress: null, cancelling: false });
    try {
      const report = await api.verifyGame(id);
      setVerify({ gameId: id, phase: 'done', report });
    } catch (err) {
      const message = errorMessage(err);
      // Selbst abgebrochen (oder von einer startenden Installation beendet): kein Fehler.
      setVerify(message === VERIFY_CANCELLED ? null : { gameId: id, phase: 'error', message });
    }
  };

  const handleCancelVerify = async (id: string) => {
    setVerify((prev) => (prev && prev.phase === 'running' && prev.gameId === id ? { ...prev, cancelling: true } : prev));
    try {
      await api.cancelVerify(id);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const handleRepair = async (id: string) => {
    try {
      await api.repairGame(id);
      setVerify((prev) => (prev?.gameId === id ? null : prev));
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
            className={`nav-btn ${tab === 'downloads' ? 'nav-btn--active' : ''}`}
            aria-current={tab === 'downloads' ? 'page' : undefined}
            onClick={() => {
              setTab('downloads');
              setSelectedId(null);
            }}
          >
            <DownloadIcon /> Downloads
            {downloads.length > 0 && (
              <span className="nav-btn__badge" aria-label={`${downloads.length} ${downloads.length === 1 ? 'Eintrag' : 'Einträge'}`}>
                {downloads.length}
              </span>
            )}
          </button>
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
          {activeDownload && (
            <button
              type="button"
              className="side-dl"
              onClick={() => {
                setTab('downloads');
                setSelectedId(null);
              }}
              aria-label={`Download ${activeDownloadGame?.title ?? ''} anzeigen`}
            >
              <span className="side-dl__title">{activeDownloadGame?.title ?? 'Download'}</span>
              <span className={`dl-bar${activePercent === null || activeDownload.state !== 'downloading' ? ' dl-bar--busy' : ''}`} aria-hidden="true">
                <span className="dl-bar__fill" style={{ display: 'block', width: `${activePercent ?? 100}%` }} />
              </span>
              <span className="side-dl__meta">
                {activeDownload.state === 'downloading' ? (
                  <>
                    <span>{activePercent !== null ? `${activePercent} %` : 'Lädt…'}</span>
                    <span>{formatSpeed(activeDownload.speedBps)}</span>
                  </>
                ) : (
                  <span>{stateLabel(activeDownload)}</span>
                )}
              </span>
            </button>
          )}
          {runningGame ? (
            <button
              type="button"
              className="app__live app__live--link"
              onClick={() => {
                setTab('library');
                setSelectedId(runningGame.id);
              }}
              title="Zum laufenden Spiel (dort lässt es sich beenden)"
            >
              <span className="pulse" />
              {runningGame.title} läuft
            </button>
          ) : games.length > 0 ? (
            <span className="app__summary">
              {games.length} {games.length === 1 ? 'Spiel' : 'Spiele'} · {formatPlaytime(totalSeconds)}
            </span>
          ) : null}
        </div>
      </aside>

      <div className="app__content">
      <UpdateBanner blocked={Boolean(tracking) || downloads.some(isBusy)} />

      {error && (
        <div className="alert alert--toast" role="alert">
          {error}
          <button type="button" className="alert__close" onClick={() => setError(null)} aria-label="Meldung schließen">
            ×
          </button>
        </div>
      )}

      {notice && !error && (
        <div className="alert alert--toast alert--ok" role="status">
          {notice}
          <button type="button" className="alert__close" onClick={() => setNotice(null)} aria-label="Meldung schließen">
            ×
          </button>
        </div>
      )}

      <main className="app__main">
        {!loaded ? (
          <SkeletonGrid label="Bibliothek wird geladen…" />
        ) : tab === 'settings' ? (
          <Settings appVersion={appVersion} onError={setError} />
        ) : tab === 'downloads' ? (
          <Downloads
            downloads={downloads}
            games={games}
            completed={completed}
            speedHistory={speedHistory}
            gameRunning={Boolean(tracking)}
            onOpenGame={(id) => {
              setTab('library');
              setSelectedId(id);
            }}
            onPlay={handlePlayId}
            onClearCompleted={() => setCompleted([])}
            onOpenStore={() => {
              setTab('store');
              setStoreReset((n) => n + 1);
            }}
            onError={setError}
          />
        ) : tab === 'shop' && SHOP_VISIBLE ? (
          <ShopPage api={shopApi} purchasesEnabled={SHOP_PURCHASES_ENABLED} online onError={setError} />
        ) : tab === 'store' ? (
          <Store
            games={games}
            downloads={downloads}
            onOpenDownloads={() => setTab('downloads')}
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
            key={selected.id}
            game={selected}
            running={tracking}
            download={downloadOf(selected.id)}
            verify={verify?.gameId === selected.id ? verify : null}
            verifyBusyElsewhere={Boolean(verify && verify.phase === 'running' && verify.gameId !== selected.id)}
            onUninstall={handleUninstall}
            onStop={handleStop}
            onVerify={() => void handleVerify(selected.id)}
            onCancelVerify={() => void handleCancelVerify(selected.id)}
            onDismissVerify={() => setVerify(null)}
            onRepair={() => void handleRepair(selected.id)}
            onOpenDownloads={() => {
              setTab('downloads');
              setSelectedId(null);
            }}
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
