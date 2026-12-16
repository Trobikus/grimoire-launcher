import { isNewerVersion } from '../version';
import { useEffect, useState } from 'react';
import type { CatalogEntry, Game, InstallProgress } from '../types';
import { api, errorMessage } from '../api';
import { SkeletonGrid } from './Skeleton';
import { Cover } from './Cover';
import { formatBytes } from '../format';

interface StoreProps {
  games: Game[];
  installingIds: Set<string>;
  installProgress: InstallProgress | null;
  latestTags: Record<string, string>;
  onInstallStoreGame: (entry: CatalogEntry) => Promise<void>;
  onOpenGame: (id: string) => void;
  onError: (msg: string) => void;
}

interface ReleaseStatus {
  tag: string | null;
  noRelease: boolean;
  loading: boolean;
}

export function Store({
  games,
  installingIds,
  installProgress,
  latestTags,
  onInstallStoreGame,
  onOpenGame,
  onError,
}: StoreProps) {
  const [catalog, setCatalog] = useState<CatalogEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [releaseStatus, setReleaseStatus] = useState<Record<string, ReleaseStatus>>({});
  const [actionPending, setActionPending] = useState<Record<string, boolean>>({});

  useEffect(() => {
    let disposed = false;
    api
      .getCatalog()
      .then((entries) => {
        if (disposed) return;
        setCatalog(entries);
        setLoading(false);

        // Release-Informationen für alle Katalogeinträge abrufen
        entries.forEach(async (entry) => {
          const key = `${entry.owner}/${entry.name}`.toLowerCase();
          setReleaseStatus((prev) => ({
            ...prev,
            [key]: { tag: null, noRelease: false, loading: true },
          }));

          try {
            const info = await api.fetchLatestRelease(entry.owner, entry.name, entry.assetPattern);
            if (!disposed) {
              setReleaseStatus((prev) => ({
                ...prev,
                [key]: { tag: info.tag, noRelease: false, loading: false },
              }));
            }
          } catch (err) {
            const msg = errorMessage(err);
            const isNoRelease =
              msg.includes('nicht gefunden') ||
              msg.includes('404') ||
              msg.includes('keine Dateien') ||
              msg.includes('ohne Versions-Tag');
            if (!disposed) {
              setReleaseStatus((prev) => ({
                ...prev,
                [key]: { tag: null, noRelease: isNoRelease, loading: false },
              }));
            }
          }
        });
      })
      .catch((err) => {
        if (!disposed) {
          onError(errorMessage(err));
          setLoading(false);
        }
      });

    return () => {
      disposed = true;
    };
  }, [onError]);

  const handleAction = async (entry: CatalogEntry) => {
    const key = `${entry.owner}/${entry.name}`.toLowerCase();
    setActionPending((prev) => ({ ...prev, [key]: true }));
    try {
      await onInstallStoreGame(entry);
    } finally {
      setActionPending((prev) => ({ ...prev, [key]: false }));
    }
  };

  return (
    <section className="store">
      <header className="store__head">
        <div>
          <h2 className="store__title">Store</h2>
          <p className="store__summary">
            Entdecke Spiele von Grimoire Interactive – Installation mit einem Klick, fertig eingerichtet.
          </p>
        </div>
      </header>

      {loading ? (
        <SkeletonGrid label="Katalog wird geladen…" />
      ) : (
        <div className="store__grid">
          {catalog.map((entry) => {
            const key = `${entry.owner}/${entry.name}`.toLowerCase();
            const game = games.find(
              (g) =>
                g.repo &&
                g.repo.owner.toLowerCase() === entry.owner.toLowerCase() &&
                g.repo.name.toLowerCase() === entry.name.toLowerCase()
            );

            const isInstalling = Boolean(game && installingIds.has(game.id));
            const isInstalled = Boolean(game && game.install);
            const rel = releaseStatus[key];
            const latestTag = rel?.tag ?? (game ? latestTags[game.id] : null);
            const updateAvailable = Boolean(isInstalled && game?.install && isNewerVersion(latestTag, game.install.tag));
            const noRelease = Boolean(rel?.noRelease);
            const isPending = Boolean(actionPending[key]);

            const currentProgress =
              game && installProgress?.gameId === game.id ? installProgress : null;
            const progressPct =
              currentProgress && currentProgress.total
                ? Math.min(100, Math.round((currentProgress.downloaded / currentProgress.total) * 100))
                : null;

            return (
              <div key={key} className="store-card">
                <div className="store-card__cover-wrap">
                  <Cover
                    game={game ?? null}
                    title={entry.title}
                    coverUrl={entry.coverUrl}
                    coverPath={game?.coverPath}
                    className="store-card__cover"
                  />
                  {isInstalling && (
                    <div className="store-card__badge store-card__badge--installing">
                      <span className="pulse" />
                      Wird installiert…
                    </div>
                  )}
                  {!isInstalling && updateAvailable && (
                    <div className="store-card__badge store-card__badge--update">Update</div>
                  )}
                  {!isInstalling && isInstalled && !updateAvailable && (
                    <div className="store-card__badge store-card__badge--installed">✓ Installiert</div>
                  )}
                  {!isInstalling && !isInstalled && noRelease && (
                    <div className="store-card__badge store-card__badge--norelease">Noch kein Release</div>
                  )}
                </div>

                <div className="store-card__content">
                  <div className="store-card__header">
                    <h3 className="store-card__title">{entry.title}</h3>
                    <span className="store-card__author">{entry.owner}</span>
                  </div>

                  <p className="store-card__description">{entry.description}</p>

                  {isInstalling && currentProgress && (
                    <div className="store-card__progress">
                      <div className="store-card__progress-bar">
                        <div
                          className="store-card__progress-fill"
                          style={{ width: `${progressPct ?? 100}%` }}
                        />
                      </div>
                      <div className="store-card__progress-text">
                        <span>{formatBytes(currentProgress.downloaded)}</span>
                        {currentProgress.total ? (
                          <span>von {formatBytes(currentProgress.total)} ({progressPct}%)</span>
                        ) : null}
                      </div>
                    </div>
                  )}

                  <div className="store-card__actions">
                    {isInstalling ? (
                      <button type="button" className="btn btn--disabled" disabled>
                        <span className="pulse" />
                        {progressPct !== null ? `${progressPct}%` : 'Installiert…'}
                      </button>
                    ) : updateAvailable ? (
                      <button
                        type="button"
                        className="btn btn--accent"
                        disabled={isPending}
                        onClick={() => handleAction(entry)}
                      >
                        Update installieren
                      </button>
                    ) : isInstalled ? (
                      <button
                        type="button"
                        className="btn btn--subtle"
                        onClick={() => game && onOpenGame(game.id)}
                      >
                        In Bibliothek anzeigen
                      </button>
                    ) : noRelease ? (
                      <button type="button" className="btn btn--disabled" disabled title="Für dieses Spiel ist noch kein öffentliches Release verfügbar">
                        Noch kein Release
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="btn btn--primary"
                        disabled={isPending}
                        onClick={() => handleAction(entry)}
                      >
                        <span className="btn__icon">↓</span> Installieren
                      </button>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}
