import { useCallback, useEffect, useState } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import { check, type Update } from '@tauri-apps/plugin-updater';
import { relaunch } from '@tauri-apps/plugin-process';
import { notifyOnce } from '../notify';

/** Wie oft der Launcher im Hintergrund nach einer neuen Version fragt. */
const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;

type Phase =
  | { kind: 'idle' }
  | { kind: 'available'; update: Update }
  | { kind: 'downloading'; update: Update; received: number; total: number | null }
  | { kind: 'installing'; update: Update }
  | { kind: 'error'; update: Update; message: string };

/**
 * Selbstupdate des Launchers: prüft beim Start und danach alle 6 Stunden auf eine neue,
 * signierte Version und installiert sie auf Wunsch mit anschließendem Neustart.
 */
export function UpdateBanner({ blocked }: { blocked: boolean }) {
  const [phase, setPhase] = useState<Phase>({ kind: 'idle' });
  const [dismissed, setDismissed] = useState<string | null>(null);

  const runCheck = useCallback(async () => {
    try {
      const update = await check();
      if (update) {
        void notifyOnce(`launcher:${update.version}`, 'Launcher-Update verfügbar', `Grimoire Launcher ${update.version} kann installiert werden.`);
        setPhase((prev) => (prev.kind === 'idle' || prev.kind === 'available' ? { kind: 'available', update } : prev));
      }
    } catch (err) {
      // Kein Netz, Entwicklungsmodus oder noch kein Release: still ignorieren.
      console.info('[updater] Prüfung nicht möglich:', err);
    }
  }, []);

  useEffect(() => {
    runCheck();
    const timer = window.setInterval(runCheck, CHECK_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [runCheck]);

  if (phase.kind === 'idle' || dismissed === phase.update.version) return null;
  const { update } = phase;

  const install = async () => {
    let received = 0;
    let total: number | null = null;
    try {
      setPhase({ kind: 'downloading', update, received: 0, total: null });
      await update.downloadAndInstall((event) => {
        if (event.event === 'Started') {
          total = event.data.contentLength ?? null;
        } else if (event.event === 'Progress') {
          received += event.data.chunkLength;
          setPhase({ kind: 'downloading', update, received, total });
        } else if (event.event === 'Finished') {
          setPhase({ kind: 'installing', update });
        }
      });
      await relaunch();
    } catch (err) {
      setPhase({ kind: 'error', update, message: String(err) });
    }
  };

  const percent =
    phase.kind === 'downloading' && phase.total ? Math.min(100, Math.round((phase.received / phase.total) * 100)) : null;

  return (
    <div className="update-banner" role="status">
      <div className="update-banner__text">
        {phase.kind === 'available' && (
          <>
            <strong>Launcher-Update {update.version}</strong> ist verfügbar.
            {update.body ? <span className="update-banner__notes"> {firstLine(update.body)}</span> : null}
          </>
        )}
        {phase.kind === 'downloading' && <>Update {update.version} wird geladen{percent !== null ? ` … ${percent} %` : ' …'}</>}
        {phase.kind === 'installing' && <>Update {update.version} wird installiert, der Launcher startet gleich neu …</>}
        {phase.kind === 'error' && <>Update fehlgeschlagen: {phase.message}</>}
      </div>
      {percent !== null && (
        <div className="update-banner__bar" aria-hidden="true">
          <div style={{ width: `${percent}%` }} />
        </div>
      )}
      {(phase.kind === 'available' || phase.kind === 'error') && (
        <div className="update-banner__actions">
          <button
            type="button"
            className="btn btn--primary"
            onClick={install}
            disabled={blocked}
            title={blocked ? 'Bitte zuerst das laufende Spiel bzw. die Installation beenden.' : undefined}
          >
            {phase.kind === 'error' ? 'Erneut versuchen' : 'Jetzt aktualisieren'}
          </button>
          <button type="button" className="btn" onClick={() => setDismissed(update.version)}>
            Später
          </button>
        </div>
      )}
    </div>
  );
}

/** Version des Launchers für die Anzeige im Kopfbereich. */
export function useAppVersion(): string | null {
  const [version, setVersion] = useState<string | null>(null);
  useEffect(() => {
    getVersion().then(setVersion).catch(() => setVersion(null));
  }, []);
  return version;
}

function firstLine(text: string): string {
  const line = text.split(/\r?\n/).find((l) => l.trim().length > 0) ?? '';
  return line.length > 120 ? `${line.slice(0, 117)}…` : line;
}
