import { useEffect, useState } from 'react';
import type { Game } from '../types';
import { api, errorMessage } from '../api';
import { formatBytes, formatPlaytimeLong } from '../format';
import { ConfirmDialog } from './ConfirmDialog';

/** Rückfragen vor folgenreichen Aktionen an einem Spiel. */
export type GameActionKind = 'uninstall' | 'remove' | 'force';

interface GameActionDialogProps {
  game: Game;
  kind: GameActionKind;
  /** Führt die bestätigte Aktion aus; wirft bei Fehlern (die Rückfrage bleibt dann mit der Meldung offen). */
  onConfirm: () => Promise<void>;
  onClose: () => void;
}

/**
 * Rückfrage zu „Deinstallieren“, „Aus Bibliothek entfernen“ und „Beenden erzwingen“ – dieselbe für die Spielansicht
 * und das Rechtsklick-Menü der Spielkarten.
 */
export function GameActionDialog({ game, kind, onConfirm, onClose }: GameActionDialogProps) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [installSize, setInstallSize] = useState<number | null>(null);
  const repo = game.repo;
  const installed = game.install;
  const installedAt = installed?.installedAt ?? null;
  const playtime = game.stats.totalSeconds > 0 ? formatPlaytimeLong(game.stats.totalSeconds) : null;

  // Belegter Speicherplatz: So steht in der Rückfrage, wie viel frei wird.
  useEffect(() => {
    let disposed = false;
    setInstallSize(null);
    if (kind === 'force' || !repo || !installedAt) return;
    api
      .getInstallSize(game.id)
      .then((size) => !disposed && setInstallSize(size))
      .catch(() => undefined);
    return () => {
      disposed = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [game.id, installedAt, kind]);

  const confirm = async () => {
    setBusy(true);
    setError(null);
    try {
      await onConfirm();
      onClose();
    } catch (err) {
      setError(errorMessage(err));
      setBusy(false);
    }
  };

  if (kind === 'uninstall') {
    return (
      <ConfirmDialog
        title={`${game.title} deinstallieren?`}
        confirmLabel="Deinstallieren"
        busyLabel="Wird deinstalliert…"
        danger
        busy={busy}
        error={error}
        onConfirm={confirm}
        onCancel={onClose}
      >
        <p>
          Die Spieldateien werden von diesem PC gelöscht
          {installSize !== null && installSize > 0 ? (
            <>
              {' '}
              – <strong>{formatBytes(installSize)}</strong> werden frei
            </>
          ) : null}
          .
        </p>
        <ul className="confirm__list">
          <li className="confirm__keep">
            <strong>Bleibt erhalten:</strong> {playtime ? `deine Spielzeit (${playtime}), der Sitzungsverlauf` : 'Spielzeit, Sitzungsverlauf'} und der Eintrag in
            der Bibliothek. Du kannst das Spiel jederzeit neu installieren.
          </li>
          <li className="confirm__lose">
            <strong>Wird gelöscht:</strong> alles im Installationsordner – auch Spielstände oder Einstellungen, falls das Spiel sie dort ablegt.
          </li>
        </ul>
      </ConfirmDialog>
    );
  }

  if (kind === 'remove') {
    return (
      <ConfirmDialog
        title={`${game.title} aus der Bibliothek entfernen?`}
        confirmLabel="Endgültig entfernen"
        busyLabel="Wird entfernt…"
        danger
        busy={busy}
        error={error}
        onConfirm={confirm}
        onCancel={onClose}
      >
        <p>
          Der Eintrag wird samt {playtime ? <strong>Spielzeit ({playtime})</strong> : 'Spielzeit'} und Sitzungsverlauf endgültig gelöscht. Das lässt sich nicht
          rückgängig machen.
        </p>
        <ul className="confirm__list">
          {repo ? (
            installed && (
              <li className="confirm__lose">
                <strong>Wird gelöscht:</strong> auch die Spieldateien auf diesem PC
                {installSize !== null && installSize > 0 ? ` (${formatBytes(installSize)})` : ''}.
              </li>
            )
          ) : (
            <li className="confirm__keep">
              <strong>Bleibt erhalten:</strong> die Dateien des Spiels auf deinem PC. Es verschwindet nur aus dem Launcher.
            </li>
          )}
          {repo && installed && (
            <li className="confirm__keep">
              <strong>Nur Platz schaffen?</strong> Dann wähle stattdessen „Deinstallieren“ – dabei bleibt die Spielzeit erhalten.
            </li>
          )}
        </ul>
      </ConfirmDialog>
    );
  }

  return (
    <ConfirmDialog
      title={`${game.title} sofort beenden?`}
      confirmLabel="Beenden erzwingen"
      busyLabel="Wird beendet…"
      danger
      busy={busy}
      error={error}
      onConfirm={confirm}
      onCancel={onClose}
    >
      <p>
        Das Spiel wird ohne Rückfrage geschlossen. <strong>Nicht gespeicherter Fortschritt geht dabei verloren.</strong>
      </p>
      <p>Die bisherige Spielzeit dieser Sitzung wird wie gewohnt gezählt.</p>
    </ConfirmDialog>
  );
}
