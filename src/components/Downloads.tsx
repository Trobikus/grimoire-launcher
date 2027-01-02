import { useEffect, useState } from 'react';
import './Downloads.css';
import { api, errorMessage } from '../api';
import type { DownloadItem, Game, InstallSpace } from '../types';
import { formatBytes, formatEta, formatSpeed } from '../format';
import { isActive, limitOptionsFor, percentOf, stateLabel } from '../downloads';
import { Cover } from './Cover';
import { CloseIcon, DownloadIcon, PauseIcon, PlayIcon, RetryIcon, UpIcon } from './Icons';

/** Eine in dieser Sitzung abgeschlossene Installation. */
export interface CompletedDownload {
  gameId: string;
  tag: string;
  isUpdate: boolean;
  /** Reparatur einer bestehenden Installation. */
  isRepair: boolean;
  /** Vom Launcher von selbst eingespielt (automatisches Update). */
  isAuto: boolean;
}

/** Art des Eintrags: Reparatur, (automatisches) Update oder Erstinstallation. */
function kindLabel(item: { isUpdate: boolean; isRepair: boolean; isAuto: boolean }): string {
  return item.isRepair ? 'Reparatur' : item.isAuto ? 'Automatisches Update' : item.isUpdate ? 'Update' : 'Installation';
}

interface DownloadsProps {
  downloads: DownloadItem[];
  games: Game[];
  completed: CompletedDownload[];
  /** Geschwindigkeit der letzten Sekunden (Bytes/s), älteste zuerst – für den Verlauf. */
  speedHistory: number[];
  /** Läuft gerade ein Spiel? Dann wird kein zweites gestartet. */
  gameRunning: boolean;
  onOpenGame: (id: string) => void;
  onPlay: (id: string) => void;
  onClearCompleted: () => void;
  onOpenStore: () => void;
  onError: (message: string) => void;
}

/** Verlauf der Geschwindigkeit als Fläche (letzte Minute). */
function SpeedChart({ history }: { history: number[] }) {
  const width = 600;
  const height = 64;
  const peak = Math.max(...history, 1);
  const step = history.length > 1 ? width / (history.length - 1) : width;
  const points = history.map((value, index) => `${(index * step).toFixed(1)},${(height - (value / peak) * (height - 6)).toFixed(1)}`);
  const line = points.join(' ');
  const area = `0,${height} ${line} ${((history.length - 1) * step).toFixed(1)},${height}`;
  return (
    <svg className="dl-chart" viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-hidden="true" focusable="false">
      <defs>
        <linearGradient id="dl-chart-fill" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#e1c77f" stopOpacity="0.34" />
          <stop offset="1" stopColor="#e1c77f" stopOpacity="0" />
        </linearGradient>
      </defs>
      {history.length > 1 && (
        <>
          <polygon points={area} fill="url(#dl-chart-fill)" />
          <polyline points={line} fill="none" stroke="#e1c77f" strokeWidth="1.5" vectorEffect="non-scaling-stroke" />
        </>
      )}
    </svg>
  );
}

function sizeText(item: DownloadItem): string {
  if (item.total && item.downloaded === 0) return formatBytes(item.total);
  if (item.total) return `${formatBytes(item.downloaded)} von ${formatBytes(item.total)}`;
  if (item.downloaded > 0) return formatBytes(item.downloaded);
  return 'Größe wird ermittelt…';
}

export function Downloads({
  downloads,
  games,
  completed,
  speedHistory,
  gameRunning,
  onOpenGame,
  onPlay,
  onClearCompleted,
  onOpenStore,
  onError,
}: DownloadsProps) {
  const [limit, setLimit] = useState<number | null>(null);
  const [space, setSpace] = useState<InstallSpace | null>(null);
  /** Eintrag, für den gerade „Wirklich verwerfen?“ gefragt wird. */
  const [confirmCancel, setConfirmCancel] = useState<string | null>(null);

  useEffect(() => {
    let disposed = false;
    api
      .getSettings()
      .then((settings) => !disposed && setLimit(settings.downloadLimitKbps))
      .catch((err) => onError(errorMessage(err)));
    return () => {
      disposed = true;
    };
  }, [onError]);

  // Freier Speicher: beim Öffnen und immer, wenn sich die Liste ändert (ein Spiel wurde fertig oder verworfen).
  const listKey = downloads.map((d) => `${d.gameId}:${d.state}`).join('|');
  useEffect(() => {
    let disposed = false;
    api
      .getInstallSpace()
      .then((value) => !disposed && setSpace(value))
      .catch(() => undefined);
    return () => {
      disposed = true;
    };
  }, [listKey, completed.length]);

  const run = (action: Promise<unknown>) => {
    action.catch((err) => onError(errorMessage(err)));
  };

  const changeLimit = async (value: number) => {
    const previous = limit;
    setLimit(value);
    try {
      const settings = await api.getSettings();
      const saved = await api.setSettings({ ...settings, downloadLimitKbps: value });
      setLimit(saved.downloadLimitKbps);
    } catch (err) {
      setLimit(previous);
      onError(errorMessage(err));
    }
  };

  const gameOf = (id: string) => games.find((g) => g.id === id) ?? null;
  const titleOf = (id: string) => gameOf(id)?.title ?? 'Unbekanntes Spiel';

  const active = downloads.find(isActive) ?? null;
  const waiting = downloads.filter((d) => d !== active);
  const pausable = downloads.filter((d) => d.state === 'queued' || d.state === 'preparing' || d.state === 'downloading');
  const resumable = downloads.filter((d) => d.state === 'paused');
  const activePercent = percentOf(active);

  const requestCancel = (item: DownloadItem) => {
    // Ohne bereits geladene Daten geht nichts verloren: sofort entfernen.
    if (item.downloaded === 0 || item.state === 'failed') run(api.cancelDownload(item.gameId));
    else setConfirmCancel(item.gameId);
  };

  const cancelControls = (item: DownloadItem) =>
    confirmCancel === item.gameId ? (
      <>
        <span className="dl-confirm">Bisher Geladenes verwerfen?</span>
        <button
          type="button"
          className="btn btn--danger dl-btn"
          onClick={() => {
            setConfirmCancel(null);
            run(api.cancelDownload(item.gameId));
          }}
        >
          Verwerfen
        </button>
        <button type="button" className="btn btn--ghost dl-btn" onClick={() => setConfirmCancel(null)}>
          Behalten
        </button>
      </>
    ) : null;

  const summary =
    downloads.length === 0
      ? 'Keine Downloads in der Liste'
      : [
          active ? '1 aktiv' : null,
          waiting.filter((d) => d.state === 'queued').length > 0 ? `${waiting.filter((d) => d.state === 'queued').length} in der Warteschlange` : null,
          resumable.length > 0 ? `${resumable.length} pausiert` : null,
          downloads.filter((d) => d.state === 'failed').length > 0 ? `${downloads.filter((d) => d.state === 'failed').length} fehlgeschlagen` : null,
        ]
          .filter(Boolean)
          .join(' · ');

  return (
    <section className="downloads" aria-labelledby="downloads-title">
      <header className="downloads__head">
        <div>
          <h1 id="downloads-title" className="downloads__title">
            Downloads
          </h1>
          <p className="downloads__summary">{summary}</p>
        </div>
        <div className="downloads__tools">
          <label className="downloads__limit">
            <span>Limit</span>
            <select
              value={limit ?? 0}
              disabled={limit === null}
              onChange={(e) => void changeLimit(Number(e.target.value))}
              aria-label="Bandbreitenlimit für Downloads"
            >
              {limitOptionsFor(limit ?? 0).map((option) => (
                <option key={option.value} value={option.value}>
                  {option.label}
                </option>
              ))}
            </select>
          </label>
          {pausable.length > 0 && (
            <button type="button" className="btn dl-btn" onClick={() => pausable.forEach((d) => run(api.pauseDownload(d.gameId)))}>
              <PauseIcon /> Alle pausieren
            </button>
          )}
          {pausable.length === 0 && resumable.length > 0 && (
            <button type="button" className="btn dl-btn" onClick={() => resumable.forEach((d) => run(api.resumeDownload(d.gameId)))}>
              <PlayIcon /> Alle fortsetzen
            </button>
          )}
        </div>
      </header>

      <div className="dl-stats">
        <div className="dl-stat">
          <div className="dl-stat__label">Geschwindigkeit</div>
          <div className="dl-stat__value">{active && active.state === 'downloading' ? formatSpeed(active.speedBps) : '—'}</div>
          <div className="dl-stat__sub">{limit ? `begrenzt auf ${limitOptionsFor(limit).find((o) => o.value === limit)?.label}` : 'ohne Limit'}</div>
        </div>
        <div className="dl-stat">
          <div className="dl-stat__label">Restzeit</div>
          <div className="dl-stat__value">
            {active && active.state === 'downloading' && active.etaSeconds !== null ? formatEta(active.etaSeconds) : '—'}
          </div>
          <div className="dl-stat__sub">für den aktuellen Download</div>
        </div>
        <div className="dl-stat">
          <div className="dl-stat__label">Freier Speicher</div>
          <div className="dl-stat__value">{space && space.freeBytes !== null ? formatBytes(space.freeBytes) : '—'}</div>
          <div className="dl-stat__sub dl-stat__sub--path" title={space?.path}>
            {space ? space.path : 'im Installationsordner'}
          </div>
        </div>
      </div>

      {active && (
        <article className="dl-active" aria-label={`Aktueller Download: ${titleOf(active.gameId)}`}>
          <Cover game={gameOf(active.gameId)} title={titleOf(active.gameId)} id={active.gameId} className="dl-active__cover" />
          <div className="dl-active__body">
            <div className="dl-active__top">
              <div className="dl-active__heading">
                <button type="button" className="dl-title" onClick={() => onOpenGame(active.gameId)}>
                  {titleOf(active.gameId)}
                </button>
                <div className="dl-meta">
                  {kindLabel(active)}
                  {active.tag ? ` · ${active.tag}` : ''}
                </div>
              </div>
              <div className="dl-actions">
                {cancelControls(active) ?? (
                  <>
                    <button
                      type="button"
                      className="btn dl-btn"
                      disabled={active.state === 'verifying' || active.state === 'installing'}
                      title={
                        active.state === 'verifying' || active.state === 'installing'
                          ? 'Der Download ist fertig und wird installiert'
                          : undefined
                      }
                      onClick={() => run(api.pauseDownload(active.gameId))}
                    >
                      <PauseIcon /> Pausieren
                    </button>
                    <button type="button" className="btn btn--ghost dl-btn" onClick={() => requestCancel(active)}>
                      <CloseIcon /> Abbrechen
                    </button>
                  </>
                )}
              </div>
            </div>

            {active.state === 'downloading' && <SpeedChart history={speedHistory} />}

            <div
              className={`dl-bar dl-bar--big${activePercent === null || active.state !== 'downloading' ? ' dl-bar--busy' : ''}`}
              role="progressbar"
              aria-label={`Fortschritt ${titleOf(active.gameId)}`}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={activePercent ?? undefined}
            >
              <div className="dl-bar__fill" style={{ width: `${activePercent ?? 100}%` }} />
            </div>
            <div className="dl-active__foot">
              <span className="dl-active__state">
                {stateLabel(active)}
                {active.state === 'downloading' && activePercent !== null ? ` · ${activePercent} %` : ''}
              </span>
              <span>{sizeText(active)}</span>
            </div>
          </div>
        </article>
      )}

      {waiting.length > 0 && (
        <>
          <h2 className="downloads__heading">{active ? 'Warteschlange' : 'Liste'}</h2>
          <ul className="dl-list">
            {waiting.map((item, index) => {
              const percent = percentOf(item);
              return (
                <li key={item.gameId} className={`dl-row dl-row--${item.state}`}>
                  <span className="dl-row__pos" aria-hidden="true">
                    {index + 1}
                  </span>
                  <Cover game={gameOf(item.gameId)} title={titleOf(item.gameId)} id={item.gameId} className="dl-row__cover" />
                  <div className="dl-row__body">
                    <div className="dl-row__line">
                      <button type="button" className="dl-title dl-title--small" onClick={() => onOpenGame(item.gameId)}>
                        {titleOf(item.gameId)}
                      </button>
                      <span className={`dl-chip dl-chip--${item.state}`}>{stateLabel(item)}</span>
                    </div>
                    <div className="dl-meta">
                      {kindLabel(item)}
                      {item.tag ? ` · ${item.tag}` : ''}
                      {item.total || item.downloaded > 0 ? ` · ${sizeText(item)}` : ''}
                      {percent !== null && item.downloaded > 0 ? ` (${percent} %)` : ''}
                    </div>
                    {item.state === 'failed' && item.error ? (
                      <p className="dl-row__error" role="alert">
                        {item.error}
                      </p>
                    ) : (
                      <div className="dl-bar" aria-hidden="true">
                        <div className="dl-bar__fill" style={{ width: `${percent ?? 0}%` }} />
                      </div>
                    )}
                  </div>
                  <div className="dl-actions">
                    {cancelControls(item) ?? (
                      <>
                        {item.state === 'queued' && (
                          <>
                            {active && (
                              <button
                                type="button"
                                className="btn dl-btn"
                                title="Diesen Download vorziehen; der laufende reiht sich dahinter wieder ein"
                                onClick={() => run(api.prioritizeDownload(item.gameId))}
                              >
                                <UpIcon /> Jetzt laden
                              </button>
                            )}
                            <button type="button" className="btn dl-btn" onClick={() => run(api.pauseDownload(item.gameId))}>
                              <PauseIcon /> Pausieren
                            </button>
                          </>
                        )}
                        {item.state === 'paused' && (
                          <button type="button" className="btn btn--primary dl-btn" onClick={() => run(api.resumeDownload(item.gameId))}>
                            <PlayIcon /> Fortsetzen
                          </button>
                        )}
                        {item.state === 'failed' && (
                          <button type="button" className="btn btn--primary dl-btn" onClick={() => run(api.resumeDownload(item.gameId))}>
                            <RetryIcon /> Erneut versuchen
                          </button>
                        )}
                        <button
                          type="button"
                          className="btn btn--ghost dl-btn"
                          onClick={() => requestCancel(item)}
                          aria-label={`${item.state === 'failed' ? 'Entfernen' : 'Abbrechen'}: ${titleOf(item.gameId)}`}
                        >
                          <CloseIcon /> {item.state === 'failed' ? 'Entfernen' : 'Abbrechen'}
                        </button>
                      </>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        </>
      )}

      {completed.length > 0 && (
        <>
          <div className="downloads__heading-row">
            <h2 className="downloads__heading">Abgeschlossen</h2>
            <button type="button" className="btn btn--ghost dl-btn" onClick={onClearCompleted}>
              Liste leeren
            </button>
          </div>
          <ul className="dl-list">
            {completed.map((done) => {
              const game = gameOf(done.gameId);
              if (!game) return null;
              return (
                <li key={`${done.gameId}:${done.tag}`} className="dl-row dl-row--done">
                  <span className="dl-row__pos dl-row__pos--done" aria-hidden="true">
                    ✓
                  </span>
                  <Cover game={game} className="dl-row__cover" />
                  <div className="dl-row__body">
                    <div className="dl-row__line">
                      <button type="button" className="dl-title dl-title--small" onClick={() => onOpenGame(done.gameId)}>
                        {game.title}
                      </button>
                      <span className="dl-chip dl-chip--done">{done.isRepair ? 'Repariert' : done.isAuto ? 'Automatisch aktualisiert' : done.isUpdate ? 'Aktualisiert' : 'Installiert'}</span>
                    </div>
                    <div className="dl-meta">Version {done.tag}</div>
                  </div>
                  <div className="dl-actions">
                    <button
                      type="button"
                      className="btn btn--primary dl-btn"
                      disabled={gameRunning}
                      title={gameRunning ? 'Es läuft bereits ein Spiel' : undefined}
                      onClick={() => onPlay(done.gameId)}
                    >
                      <PlayIcon /> Spielen
                    </button>
                  </div>
                </li>
              );
            })}
          </ul>
        </>
      )}

      {downloads.length === 0 && completed.length === 0 && (
        <div className="dl-empty">
          <DownloadIcon width={40} height={40} />
          <h2 className="dl-empty__title">Hier ist es gerade ruhig</h2>
          <p className="muted">Spiele, die du installierst oder aktualisierst, erscheinen hier mit Fortschritt, Geschwindigkeit und Restzeit.</p>
          <button type="button" className="btn btn--primary" onClick={onOpenStore}>
            Zum Store
          </button>
        </div>
      )}
    </section>
  );
}
