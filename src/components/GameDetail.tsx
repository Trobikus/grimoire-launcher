import { isNewerVersion } from '../version';
import { useEffect, useState } from 'react';
import type { Game, InstallProgress, ReleaseInfo, RunningSession } from '../types';
import { api, errorMessage } from '../api';
import { formatBytes, formatClock, formatDateTime, formatDaysAgo, formatPlaytimeLong, formatRelativeDay } from '../format';
import { Cover } from './Cover';
import { gameIsRunning } from './GameCard';

interface GameDetailProps {
  game: Game;
  running: RunningSession | null;
  /** Installation läuft gerade (Doppelschutz aus dem Backend). */
  installing: boolean;
  /** Fortschritt des laufenden Downloads dieses Spiels, sonst `null`. */
  installProgress: InstallProgress | null;
  onBack: () => void;
  onPlay: () => void;
  onInstall: () => void;
  onEdit: () => void;
  onRemove: () => void;
  onOpenFolder: () => void;
}

/** Läuft die Sitzung, tickt die Uhr jede Sekunde, sonst nicht. */
function useNow(active: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [active]);
  return now;
}

type CheckState =
  | { status: 'idle' }
  | { status: 'checking' }
  | { status: 'uptodate'; info: ReleaseInfo }
  | { status: 'update'; info: ReleaseInfo }
  | { status: 'error'; message: string };

export function GameDetail({ game, running, installing, installProgress, onBack, onPlay, onInstall, onEdit, onRemove, onOpenFolder }: GameDetailProps) {
  const isRunning = gameIsRunning(running, game.id);
  const now = useNow(isRunning);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [check, setCheck] = useState<CheckState>({ status: 'idle' });
  const elapsedSeconds = isRunning && running ? Math.max(0, Math.floor((now - Date.parse(running.start)) / 1000)) : 0;
  const recent = [...game.history].sort((a, b) => Date.parse(b.start) - Date.parse(a.start)).slice(0, 8);

  const repo = game.repo;
  const installed = game.install;
  const notInstalled = Boolean(repo) && !installed;
  const progressPercent =
    installProgress && installProgress.total
      ? Math.min(100, Math.round((installProgress.downloaded / installProgress.total) * 100))
      : null;

  const checkUpdate = async () => {
    if (!repo) return;
    setCheck({ status: 'checking' });
    try {
      const info = await api.fetchLatestRelease(repo.owner, repo.name, repo.assetPattern);
      if (installed && !isNewerVersion(info.tag, installed.tag)) {
        setCheck({ status: 'uptodate', info });
      } else {
        setCheck({ status: 'update', info });
      }
    } catch (err) {
      setCheck({ status: 'error', message: errorMessage(err) });
    }
  };

  const startInstall = () => {
    setCheck({ status: 'idle' });
    onInstall();
  };

  return (
    <section className="detail">
      <div className="detail__banner" aria-hidden="true">
        <Cover game={game} className="detail__banner-img" />
      </div>
      <button type="button" className="detail__back" onClick={onBack}>
        ← Zur Bibliothek
      </button>

      <div className="detail__layout">
        <aside className="detail__side">
          <Cover game={game} className="cover--large" />
          {game.exePath ? (
            <button type="button" className="detail__folder" onClick={onOpenFolder} title={game.workingDir}>
              Installationsordner öffnen
            </button>
          ) : null}
        </aside>

        <div className="detail__main">
          <h2 className="detail__title">{game.title}</h2>
          {game.description && <p className="detail__desc">{game.description}</p>}

          <div className="detail__actions">
            {notInstalled ? (
              <div className="installbox">
                <button type="button" className="btn btn--primary" onClick={startInstall} disabled={installing}>
                  {installing ? 'Installieren…' : '⬇ Installieren'}
                </button>
                <p className="muted installbox__meta">
                  Quelle: <code>{repo!.owner}/{repo!.name}</code> · noch nicht installiert
                </p>
              </div>
            ) : isRunning ? (
              <div className="live" role="status">
                <span className="pulse" />
                <div>
                  <div className="live__label">Läuft seit</div>
                  <div className="live__clock">{formatClock(elapsedSeconds)}</div>
                </div>
              </div>
            ) : (
              <button type="button" className="btn btn--play" onClick={onPlay}>
                ▶ Spielen
              </button>
            )}

            {installing && (
              <div className="progress" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={progressPercent ?? undefined}>
                <div className="progress__bar" style={{ width: `${progressPercent ?? 8}%` }} />
                <span className="progress__label">
                  {progressPercent !== null
                    ? `${progressPercent} %`
                    : installProgress
                      ? formatBytes(installProgress.downloaded)
                      : 'Vorbereiten…'}
                </span>
              </div>
            )}

            {repo && installed && !installing && (
              <div className="versionbox">
                <span className="versionbox__tag" title={installed.assetName}>
                  ✓ {installed.tag}
                </span>
                {check.status === 'idle' && (
                  <button type="button" className="btn btn--ghost" onClick={checkUpdate}>
                    Auf Updates prüfen
                  </button>
                )}
                {check.status === 'checking' && <span className="muted">Prüfe…</span>}
                {check.status === 'uptodate' && <span className="versionbox__ok">Auf dem neuesten Stand</span>}
                {check.status === 'update' && (
                  <button type="button" className="btn btn--primary" onClick={startInstall}>
                    ⬆ Auf {check.info.tag} aktualisieren
                  </button>
                )}
                {check.status === 'error' && (
                  <>
                    <span className="versionbox__error" role="alert">{check.message}</span>
                    <button type="button" className="btn btn--ghost" onClick={checkUpdate}>
                      Erneut prüfen
                    </button>
                  </>
                )}
              </div>
            )}

            {!isRunning && (
              <>
                <button type="button" className="btn" onClick={onEdit}>
                  Bearbeiten
                </button>
                {confirmRemove ? (
                  <>
                    <button type="button" className="btn btn--danger" onClick={onRemove}>
                      Wirklich entfernen
                    </button>
                    <button type="button" className="btn btn--ghost" onClick={() => setConfirmRemove(false)}>
                      Abbrechen
                    </button>
                  </>
                ) : (
                  <button type="button" className="btn btn--ghost" onClick={() => setConfirmRemove(true)}>
                    Entfernen
                  </button>
                )}
              </>
            )}
          </div>

          <div className="stats">
            <div className="stat stat--hero">
              <div className="stat__label">Gesamtspielzeit</div>
              <div className="stat__value stat__value--big">{formatPlaytimeLong(game.stats.totalSeconds)}</div>
            </div>
            <div className="stat">
              <div className="stat__label">Zuletzt gespielt</div>
              <div className="stat__value">{formatRelativeDay(game.stats.lastPlayedAt)}</div>
              <div className="stat__sub">{game.stats.lastPlayedAt ? formatDateTime(game.stats.lastPlayedAt) : 'Noch nie gestartet'}</div>
            </div>
            <div className="stat">
              <div className="stat__label">Erstmalig gespielt</div>
              <div className="stat__value">{formatDateTime(game.stats.firstPlayedAt)}</div>
              <div className="stat__sub">{game.stats.firstPlayedAt ? formatDaysAgo(game.stats.firstPlayedAt, new Date(now)) : 'Noch nie gestartet'}</div>
            </div>
            <div className="stat">
              <div className="stat__label">Sitzungen</div>
              <div className="stat__value">{game.stats.sessions}</div>
            </div>
            {installed && (
              <div className="stat">
                <div className="stat__label">Installierte Version</div>
                <div className="stat__value">{installed.tag}</div>
                <div className="stat__sub">{formatDateTime(installed.installedAt)}</div>
              </div>
            )}
          </div>

          <h3 className="detail__section">Letzte Sitzungen</h3>
          {recent.length === 0 ? (
            <p className="muted">Noch keine Sitzungen aufgezeichnet.</p>
          ) : (
            <table className="sessions">
              <thead>
                <tr>
                  <th>Gestartet</th>
                  <th>Beendet</th>
                  <th className="num">Dauer</th>
                </tr>
              </thead>
              <tbody>
                {recent.map((s) => (
                  <tr key={s.start}>
                    <td>{formatDateTime(s.start)}</td>
                    <td>{formatDateTime(s.end)}</td>
                    <td className="num">{formatPlaytimeLong(s.seconds)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>
    </section>
  );
}
