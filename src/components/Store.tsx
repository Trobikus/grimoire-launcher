import { isNewerVersion } from '../version';
import { useEffect, useState } from 'react';
import type { CatalogEntry, DownloadItem, Game } from '../types';
import { isPending, percentOf, stateLabel } from '../downloads';
import './Downloads.css';
import { api, errorMessage } from '../api';
import { SkeletonGrid } from './Skeleton';
import { Cover } from './Cover';
import { formatBytes } from '../format';
import { StorePage } from './StorePage';

interface StoreProps {
  games: Game[];
  /** Download-Liste; der Eintrag eines Spiels bestimmt Fortschritt und Knopf. */
  downloads: DownloadItem[];
  onOpenDownloads: () => void;
  latestTags: Record<string, string>;
  onInstallStoreGame: (entry: CatalogEntry) => Promise<void>;
  onOpenGame: (id: string) => void;
  /** Ändert sich, wenn in der Navigation erneut „Store“ gewählt wird: dann zurück zur Übersicht. */
  resetSignal?: number;
  onError: (msg: string) => void;
}

interface ReleaseStatus {
  tag: string | null;
  noRelease: boolean;
  loading: boolean;
}

export function Store({
  games,
  downloads,
  onOpenDownloads,
  latestTags,
  onInstallStoreGame,
  onOpenGame,
  resetSignal,
  onError,
}: StoreProps) {
  const [catalog, setCatalog] = useState<CatalogEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [releaseStatus, setReleaseStatus] = useState<Record<string, ReleaseStatus>>({});
  const [actionPending, setActionPending] = useState<Record<string, boolean>>({});
  /** Schlüssel (`owner/name`) des Spiels, dessen Shopseite offen ist. */
  const [openKey, setOpenKey] = useState<string | null>(null);

  useEffect(() => {
    setOpenKey(null);
  }, [resetSignal]);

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

  /** Alles, was Karte und Shopseite über den Zustand eines Katalogeintrags wissen müssen. */
  const stateFor = (entry: CatalogEntry) => {
    const key = keyOf(entry);
    const game =
      games.find(
        (g) =>
          g.repo &&
          g.repo.owner.toLowerCase() === entry.owner.toLowerCase() &&
          g.repo.name.toLowerCase() === entry.name.toLowerCase(),
      ) ?? null;
    const download = game ? downloads.find((d) => d.gameId === game.id) ?? null : null;
    // „Unterwegs“: lädt, wartet oder pausiert. Ein gescheiterter Download lässt sich erneut starten.
    const isInstalling = isPending(download);
    const failed = download?.state === 'failed';
    const isInstalled = Boolean(game && game.install);
    const rel = releaseStatus[key];
    const latestTag = rel?.tag ?? (game ? latestTags[game.id] : null) ?? null;
    const updateAvailable = Boolean(isInstalled && game?.install && isNewerVersion(latestTag, game.install.tag));
    const noRelease = Boolean(rel?.noRelease);
    const progress = isInstalling ? download : null;
    const progressPct = percentOf(progress);
    return { key, game, isInstalling, failed, isInstalled, latestTag, updateAvailable, noRelease, isPending: Boolean(actionPending[key]), progress, progressPct };
  };
  type EntryState = ReturnType<typeof stateFor>;

  const renderBadge = (s: EntryState) =>
    s.isInstalling ? (
      <div className="store-card__badge store-card__badge--installing">
        {s.progress?.state !== 'paused' && s.progress?.state !== 'queued' && <span className="pulse" />}
        {s.progress ? stateLabel(s.progress) : 'Wird installiert…'}
      </div>
    ) : s.updateAvailable ? (
      <div className="store-card__badge store-card__badge--update">Update</div>
    ) : s.isInstalled ? (
      <div className="store-card__badge store-card__badge--installed">✓ Installiert</div>
    ) : s.noRelease ? (
      <div className="store-card__badge store-card__badge--norelease">Noch kein Release</div>
    ) : null;

  const renderProgress = (s: EntryState) =>
    s.isInstalling && s.progress ? (
      <div className="store-card__progress">
        <div className="store-card__progress-bar">
          <div className="store-card__progress-fill" style={{ width: `${s.progressPct ?? 0}%` }} />
        </div>
        <div className="store-card__progress-text">
          <span>{formatBytes(s.progress.downloaded)}</span>
          {s.progress.total ? (
            <span>
              von {formatBytes(s.progress.total)} ({s.progressPct}%)
            </span>
          ) : null}
        </div>
        <button type="button" className="dlbox__link" onClick={onOpenDownloads}>
          In den Downloads anzeigen
        </button>
      </div>
    ) : null;

  const renderAction = (entry: CatalogEntry, s: EntryState) =>
    s.isInstalling ? (
      <button type="button" className="btn btn--disabled" disabled>
        {s.progress?.state === 'downloading' && <span className="pulse" />}
        {s.progress?.state === 'downloading' && s.progressPct !== null ? `${s.progressPct}%` : s.progress ? stateLabel(s.progress) : 'Installiert…'}
      </button>
    ) : s.failed ? (
      <button type="button" className="btn btn--accent" disabled={s.isPending} onClick={() => handleAction(entry)}>
        ↻ Erneut versuchen
      </button>
    ) : s.updateAvailable ? (
      <button type="button" className="btn btn--accent" disabled={s.isPending} onClick={() => handleAction(entry)}>
        Update installieren
      </button>
    ) : s.isInstalled ? (
      <button type="button" className="btn btn--subtle" onClick={() => s.game && onOpenGame(s.game.id)}>
        In Bibliothek anzeigen
      </button>
    ) : s.noRelease ? (
      <button
        type="button"
        className="btn btn--disabled"
        disabled
        title="Für dieses Spiel ist noch kein öffentliches Release verfügbar"
      >
        Noch kein Release
      </button>
    ) : (
      <button type="button" className="btn btn--primary" disabled={s.isPending} onClick={() => handleAction(entry)}>
        <span className="btn__icon">↓</span> Installieren
      </button>
    );

  const openEntry = openKey ? catalog.find((e) => keyOf(e) === openKey) : undefined;
  if (openEntry) {
    const s = stateFor(openEntry);
    return (
      <StorePage
        entry={openEntry}
        game={s.game}
        latestTag={s.latestTag}
        badge={renderBadge(s)}
        action={renderAction(openEntry, s)}
        progress={renderProgress(s)}
        onBack={() => setOpenKey(null)}
      />
    );
  }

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
            const s = stateFor(entry);
            return (
              <div key={s.key} className="store-card">
                <button
                  type="button"
                  className="store-card__cover-wrap store-card__open"
                  onClick={() => setOpenKey(s.key)}
                  aria-label={`Shopseite von ${entry.title} öffnen`}
                >
                  <Cover
                    game={s.game}
                    title={entry.title}
                    coverUrl={entry.coverUrl}
                    coverPath={s.game?.coverPath}
                    className="store-card__cover"
                  />
                  {renderBadge(s)}
                </button>

                <div className="store-card__content">
                  <div className="store-card__header">
                    <h3 className="store-card__title">{entry.title}</h3>
                    <span className="store-card__author">{entry.owner}</span>
                  </div>

                  <p className="store-card__description">{entry.description}</p>

                  {renderProgress(s)}

                  <div className="store-card__actions">
                    <button type="button" className="btn btn--ghost" onClick={() => setOpenKey(s.key)}>
                      Zur Shopseite
                    </button>
                    {renderAction(entry, s)}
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

function keyOf(entry: CatalogEntry): string {
  return `${entry.owner}/${entry.name}`.toLowerCase();
}
