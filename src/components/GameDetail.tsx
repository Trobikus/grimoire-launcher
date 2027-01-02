import { isNewerVersion } from '../version';
import { useEffect, useState } from 'react';
import type { Game, DownloadItem, ReleaseInfo, RunningSession } from '../types';
import { api, errorMessage } from '../api';
import type { StopView } from '../gameMenu';
import { isActive, isPending, percentOf, stateLabel } from '../downloads';
import { damageSummary, fileCount, verifyPercent, type VerifyView } from '../verify';
import { autoUpdateNote } from '../autoUpdate';
import { FolderIcon, RemoveIcon, RetryIcon, ShieldCheckIcon, StopIcon, TrashIcon } from './Icons';
import { PatchNotes } from './PatchNotes';
import './Downloads.css';
import { formatBytes, formatClock, formatEta, formatSpeed, formatDateTime, formatDaysAgo, formatPlaytimeLong, formatRelativeDay } from '../format';
import { Cover } from './Cover';
import { gameIsRunning } from './GameCard';

interface GameDetailProps {
  game: Game;
  running: RunningSession | null;
  /** Eintrag dieses Spiels in der Download-Liste (null = nichts unterwegs). */
  download: DownloadItem | null;
  /** Stand von „Dateien prüfen“ für dieses Spiel (null = nichts zu zeigen). */
  verify: VerifyView | null;
  /** Es wird gerade ein anderes Spiel geprüft (es läuft immer nur eine Prüfung). */
  verifyBusyElsewhere: boolean;
  onOpenDownloads: () => void;
  onBack: () => void;
  onPlay: () => void;
  onInstall: () => void;
  onEdit: () => void;
  /** Öffnet die Rückfrage „Aus Bibliothek entfernen“. */
  onAskRemove: () => void;
  /** Öffnet die Rückfrage „Deinstallieren“. */
  onAskUninstall: () => void;
  onOpenFolder: () => void;
  /** Stand von „Spiel beenden“ für dieses Spiel. */
  stop: StopView;
  /** Bittet das laufende Spiel, sich zu schließen. */
  onRequestStop: () => void;
  /** Öffnet die Rückfrage „Beenden erzwingen“. */
  onAskForceStop: () => void;
  onVerify: () => void;
  onCancelVerify: () => void;
  /** Blendet das Prüfergebnis aus. */
  onDismissVerify: () => void;
  onRepair: () => void;
  /** Neueste bekannte Version (null = noch nicht geprüft). */
  latestTag: string | null;
  /** Schaltet die automatischen Updates dieses Spiels ein oder aus; Fehler meldet der Aufrufer selbst. */
  onSetAutoUpdate: (enabled: boolean) => Promise<void>;
}

/** So viele betroffene Dateien zeigt das Prüfergebnis namentlich. */
const LISTED_FILES = 6;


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

export function GameDetail({
  game,
  running,
  download,
  verify,
  verifyBusyElsewhere,
  onOpenDownloads,
  onBack,
  onPlay,
  onInstall,
  onEdit,
  onAskRemove,
  onAskUninstall,
  onOpenFolder,
  stop,
  onRequestStop,
  onAskForceStop,
  onVerify,
  onCancelVerify,
  onDismissVerify,
  onRepair,
  latestTag,
  onSetAutoUpdate,
}: GameDetailProps) {
  const isRunning = gameIsRunning(running, game.id);
  const now = useNow(isRunning);
  const [installSize, setInstallSize] = useState<number | null>(null);
  const [check, setCheck] = useState<CheckState>({ status: 'idle' });
  /** Der Schalter „Automatische Updates“ wird gerade gespeichert. */
  const [savingAuto, setSavingAuto] = useState(false);
  const elapsedSeconds = isRunning && running ? Math.max(0, Math.floor((now - Date.parse(running.start)) / 1000)) : 0;
  const recent = [...game.history].sort((a, b) => Date.parse(b.start) - Date.parse(a.start)).slice(0, 8);

  const repo = game.repo;
  const installed = game.install;
  const notInstalled = Boolean(repo) && !installed;
  // „Unterwegs“ heißt: lädt, wartet oder pausiert. Ein gescheiterter Download lässt sich erneut starten.
  const installing = isPending(download);
  const failed = download?.state === 'failed' ? download : null;
  const progressPercent = percentOf(download);
  const installedAt = installed?.installedAt ?? null;
  const verifying = verify?.phase === 'running';
  // Der Spielordner wird gerade ersetzt (Prüfen/Installieren des Downloads) bzw. es wird aktiv geladen.
  const swapping = download?.state === 'verifying' || download?.state === 'installing';
  const downloadActive = Boolean(download && isActive(download));

  // Belegter Speicherplatz der Installation (für die Kennzahl).
  useEffect(() => {
    let disposed = false;
    setInstallSize(null);
    if (!repo || !installedAt) return;
    api
      .getInstallSize(game.id)
      .then((size) => !disposed && setInstallSize(size))
      .catch(() => undefined);
    return () => {
      disposed = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [game.id, installedAt]);

  const playtime = game.stats.totalSeconds > 0 ? formatPlaytimeLong(game.stats.totalSeconds) : null;
  // Warum „Dateien prüfen“ bzw. „Deinstallieren“/„Entfernen“ gerade nicht gehen (null = möglich).
  const verifyBlocked = isRunning
    ? 'Beende das Spiel, um die Dateien zu prüfen.'
    : swapping
      ? 'Das Spiel wird gerade installiert.'
      : verifying
        ? 'Die Prüfung läuft bereits.'
        : verifyBusyElsewhere
          ? 'Es wird gerade ein anderes Spiel geprüft.'
          : null;
  const changeBlocked = isRunning
    ? 'Beende das Spiel zuerst.'
    : downloadActive
      ? 'Brich zuerst den laufenden Download ab (Seite „Downloads“).'
      : verifying
        ? 'Warte, bis die Dateiprüfung fertig ist, oder brich sie ab.'
        : null;
  const manageHint = changeBlocked ?? (repo && installed ? verifyBlocked : null);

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

  const toggleAutoUpdate = async (enabled: boolean) => {
    setSavingAuto(true);
    try {
      await onSetAutoUpdate(enabled);
    } finally {
      setSavingAuto(false);
    }
  };
  const autoNote = autoUpdateNote(game, latestTag, download, isRunning);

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
          <nav className="manage" aria-label="Spiel verwalten">
            <div className="manage__title">Verwalten</div>
            {game.exePath ? (
              <button type="button" className="manage__item" onClick={onOpenFolder} title={game.workingDir}>
                <FolderIcon /> Installationsordner öffnen
              </button>
            ) : null}
            {repo && installed && (
              <>
                <label className="manage__switch">
                  <span className="manage__switch-label">
                    <RetryIcon /> Automatische Updates
                  </span>
                  <span className="switch">
                    <input
                      type="checkbox"
                      role="switch"
                      checked={game.autoUpdate}
                      disabled={savingAuto}
                      aria-describedby="auto-update-hint"
                      onChange={(e) => void toggleAutoUpdate(e.target.checked)}
                    />
                    <span className="switch__track" aria-hidden="true" />
                  </span>
                </label>
                <p className="manage__hint manage__hint--auto" id="auto-update-hint">
                  {game.autoUpdate
                    ? (autoNote ?? 'Neue Versionen installiert der Launcher von selbst – nie, während das Spiel läuft.')
                    : 'Aus: Neue Versionen installierst du selbst über „Auf Updates prüfen“.'}
                </p>
                <button type="button" className="manage__item" onClick={onVerify} disabled={verifyBlocked !== null} title={verifyBlocked ?? undefined}>
                  <ShieldCheckIcon /> Dateien prüfen
                </button>
                <button
                  type="button"
                  className="manage__item"
                  onClick={onAskUninstall}
                  disabled={changeBlocked !== null}
                  title={changeBlocked ?? undefined}
                >
                  <TrashIcon /> Deinstallieren
                </button>
              </>
            )}
            <button
              type="button"
              className="manage__item manage__item--danger"
              onClick={onAskRemove}
              disabled={changeBlocked !== null}
              title={changeBlocked ?? undefined}
            >
              <RemoveIcon /> Aus Bibliothek entfernen
            </button>
            {manageHint && <p className="manage__hint">{manageHint}</p>}
          </nav>
        </aside>

        <div className="detail__main">
          <h2 className="detail__title">{game.title}</h2>
          {game.description && <p className="detail__desc">{game.description}</p>}

          <div className="detail__actions">
            {notInstalled ? (
              <div className="installbox">
                {!installing && (
                  <button type="button" className="btn btn--primary" onClick={startInstall}>
                    {failed ? '↻ Erneut versuchen' : '⬇ Installieren'}
                  </button>
                )}
                <p className="muted installbox__meta">
                  Quelle: <code>{repo!.owner}/{repo!.name}</code> ·{' '}
                  {playtime ? 'nicht installiert – Spielzeit und Verlauf sind erhalten' : 'noch nicht installiert'}
                </p>
              </div>
            ) : isRunning ? (
              <>
                <div className="live" role="status">
                  <span className="pulse" />
                  <div>
                    <div className="live__label">Läuft seit</div>
                    <div className="live__clock">{formatClock(elapsedSeconds)}</div>
                  </div>
                </div>
                <div className="stopbox">
                  {stop.phase === 'idle' && (
                    <button type="button" className="btn" onClick={onRequestStop}>
                      <StopIcon /> Spiel beenden
                    </button>
                  )}
                  {stop.phase === 'requested' && (
                    <button type="button" className="btn" disabled>
                      <StopIcon /> Wird beendet…
                    </button>
                  )}
                  {stop.phase === 'unresponsive' && (
                    <>
                      <p className="stopbox__note" role="status">
                        {stop.message ?? 'Das Spiel hat sich noch nicht geschlossen. Vielleicht wartet es auf eine Eingabe von dir.'}
                      </p>
                      <button type="button" className="btn btn--ghost" onClick={onRequestStop}>
                        Noch einmal bitten
                      </button>
                      <button type="button" className="btn btn--danger" onClick={onAskForceStop}>
                        Beenden erzwingen
                      </button>
                    </>
                  )}
                </div>
              </>
            ) : (
              <button type="button" className="btn btn--play" onClick={onPlay}>
                ▶ Spielen
              </button>
            )}

            {installing && download && (
              <div className="dlbox">
                <div className="dlbox__line">
                  <span className="dlbox__state">
                    {stateLabel(download)}
                    {progressPercent !== null && download.downloaded > 0 ? ` · ${progressPercent} %` : ''}
                  </span>
                  <span>
                    {download.state === 'downloading' && download.speedBps > 0
                      ? `${formatSpeed(download.speedBps)}${download.etaSeconds !== null ? ` · noch ${formatEta(download.etaSeconds)}` : ''}`
                      : download.total
                        ? `${formatBytes(download.downloaded)} von ${formatBytes(download.total)}`
                        : ''}
                  </span>
                </div>
                <div
                  className={`dl-bar dl-bar--big${download.state === 'preparing' || download.state === 'verifying' || download.state === 'installing' ? ' dl-bar--busy' : ''}`}
                  role="progressbar"
                  aria-label={`Download ${game.title}`}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={progressPercent ?? undefined}
                >
                  <div
                    className="dl-bar__fill"
                    style={{ width: `${download.state === 'verifying' || download.state === 'installing' || download.state === 'preparing' ? 100 : (progressPercent ?? 0)}%` }}
                  />
                </div>
                <button type="button" className="dlbox__link" onClick={onOpenDownloads}>
                  In den Downloads anzeigen
                </button>
              </div>
            )}

            {failed && (
              <div className="dlbox">
                <p className="dlbox__error" role="alert">
                  {failed.error ?? 'Der Download ist fehlgeschlagen.'}
                </p>
                {installed && (
                  <button type="button" className="btn dl-btn" onClick={startInstall}>
                    ↻ Erneut versuchen
                  </button>
                )}
                <button type="button" className="dlbox__link" onClick={onOpenDownloads}>
                  In den Downloads anzeigen
                </button>
              </div>
            )}

            {repo && installed && !installing && !failed && (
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
              <button type="button" className="btn" onClick={onEdit}>
                Bearbeiten
              </button>
            )}
          </div>

          {verify?.phase === 'running' && (
            <div className="verifybox" role="status">
              <div className="dlbox__line">
                <span className="dlbox__state">Dateien werden geprüft… {verifyPercent(verify.progress)} %</span>
                {verify.progress && (
                  <span>
                    {verify.progress.checkedFiles} von {fileCount(verify.progress.totalFiles)} · {formatBytes(verify.progress.checkedBytes)} von{' '}
                    {formatBytes(verify.progress.totalBytes)}
                  </span>
                )}
              </div>
              <div
                className={`dl-bar dl-bar--big${verify.progress ? '' : ' dl-bar--busy'}`}
                role="progressbar"
                aria-label={`Dateiprüfung ${game.title}`}
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={verifyPercent(verify.progress)}
              >
                <div className="dl-bar__fill" style={{ width: `${verify.progress ? verifyPercent(verify.progress) : 100}%` }} />
              </div>
              <button type="button" className="dlbox__link" onClick={onCancelVerify} disabled={verify.cancelling}>
                {verify.cancelling ? 'Wird abgebrochen…' : 'Prüfung abbrechen'}
              </button>
            </div>
          )}

          {verify?.phase === 'done' && verify.report.status === 'ok' && (
            <div className="verifybox verifybox--ok" role="status">
              <div className="verifybox__head">
                <ShieldCheckIcon />
                <div>
                  <div className="verifybox__title">Alle {fileCount(verify.report.totalFiles)} sind in Ordnung</div>
                  <div className="verifybox__sub">
                    {formatBytes(verify.report.totalBytes)} geprüft{verify.report.tag ? ` · Version ${verify.report.tag}` : ''}
                  </div>
                </div>
              </div>
              <div className="verifybox__actions">
                <button type="button" className="btn btn--ghost" onClick={onDismissVerify}>
                  Schließen
                </button>
              </div>
            </div>
          )}

          {verify?.phase === 'done' && verify.report.status === 'damaged' && (
            <div className="verifybox verifybox--damaged" role="alert">
              <div className="verifybox__head">
                <ShieldCheckIcon />
                <div>
                  <div className="verifybox__title">
                    {verify.report.missingCount + verify.report.changedCount === 1
                      ? '1 Datei muss repariert werden'
                      : `${fileCount(verify.report.missingCount + verify.report.changedCount)} müssen repariert werden`}
                  </div>
                  <div className="verifybox__sub">
                    {damageSummary(verify.report)}
                    {verify.report.tag ? ` · ${fileCount(verify.report.totalFiles)} geprüft` : ''}
                  </div>
                </div>
              </div>
              <ul className="verifybox__files">
                {[...verify.report.missing.map((path) => ({ path, kind: 'fehlt' })), ...verify.report.changed.map((path) => ({ path, kind: 'verändert' }))]
                  .slice(0, LISTED_FILES)
                  .map((file) => (
                    <li key={`${file.kind}:${file.path}`}>
                      <code>{file.path}</code>
                      <span>{file.kind}</span>
                    </li>
                  ))}
                {verify.report.missingCount + verify.report.changedCount > LISTED_FILES && (
                  <li className="verifybox__more">und {fileCount(verify.report.missingCount + verify.report.changedCount - LISTED_FILES)} mehr</li>
                )}
              </ul>
              <p className="verifybox__note">
                „Reparieren“ lädt das Spiel neu herunter und ersetzt die Spieldateien. Spielzeit und Verlauf bleiben erhalten.
              </p>
              <div className="verifybox__actions">
                <button type="button" className="btn btn--primary" onClick={onRepair}>
                  Reparieren
                </button>
                <button type="button" className="btn btn--ghost" onClick={onDismissVerify}>
                  Schließen
                </button>
              </div>
            </div>
          )}

          {verify?.phase === 'done' && verify.report.status === 'noBaseline' && (
            <div className="verifybox" role="status">
              <div className="verifybox__head">
                <ShieldCheckIcon />
                <div>
                  <div className="verifybox__title">Die Startdatei ist vorhanden</div>
                  <div className="verifybox__sub">Eine vollständige Prüfung ist für diese Installation noch nicht möglich.</div>
                </div>
              </div>
              <p className="verifybox__note">
                Das Spiel wurde mit einer älteren Launcher-Version installiert, die noch keine Prüfliste angelegt hat. „Neu installieren“ lädt das Spiel
                neu herunter; danach lässt sich jede einzelne Datei prüfen. Spielzeit und Verlauf bleiben erhalten.
              </p>
              <div className="verifybox__actions">
                <button type="button" className="btn" onClick={onRepair}>
                  Neu installieren
                </button>
                <button type="button" className="btn btn--ghost" onClick={onDismissVerify}>
                  Schließen
                </button>
              </div>
            </div>
          )}

          {verify?.phase === 'error' && (
            <div className="verifybox verifybox--damaged" role="alert">
              <div className="verifybox__head">
                <ShieldCheckIcon />
                <div>
                  <div className="verifybox__title">Die Prüfung ist fehlgeschlagen</div>
                  <div className="verifybox__sub">{verify.message}</div>
                </div>
              </div>
              <div className="verifybox__actions">
                <button type="button" className="btn" onClick={onVerify} disabled={verifyBlocked !== null}>
                  Erneut prüfen
                </button>
                <button type="button" className="btn btn--ghost" onClick={onDismissVerify}>
                  Schließen
                </button>
              </div>
            </div>
          )}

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
            {installed && installSize !== null && (
              <div className="stat">
                <div className="stat__label">Speicherplatz</div>
                <div className="stat__value">{formatBytes(installSize)}</div>
                <div className="stat__sub">auf diesem PC belegt</div>
              </div>
            )}
          </div>

          {repo && <PatchNotes repo={repo} installedTag={installed?.tag ?? null} />}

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
