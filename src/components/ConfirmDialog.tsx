import { useRef, type ReactNode } from 'react';
import { useFocusTrap } from '../hooks/useFocusTrap';

interface ConfirmDialogProps {
  title: string;
  children: ReactNode;
  /** Beschriftung des bestätigenden Knopfs, z. B. „Deinstallieren“. */
  confirmLabel: string;
  /** Rote Bestätigung für Aktionen, die etwas löschen oder verloren gehen lassen. */
  danger?: boolean;
  /** Die Aktion läuft: Knöpfe sperren, Beschriftung wechseln. */
  busy?: boolean;
  busyLabel?: string;
  /** Fehler der Aktion; der Dialog bleibt offen, damit man es erneut versuchen kann. */
  error?: string | null;
  onConfirm: () => void;
  onCancel: () => void;
}

/** Rückfrage vor einer folgenreichen Aktion. Der Fokus liegt zuerst auf „Abbrechen“; Escape schließt. */
export function ConfirmDialog({ title, children, confirmLabel, danger, busy, busyLabel, error, onConfirm, onCancel }: ConfirmDialogProps) {
  const dialogRef = useRef<HTMLDivElement>(null);
  useFocusTrap(dialogRef);
  const cancel = () => {
    if (!busy) onCancel();
  };
  return (
    <div
      className="modal"
      ref={dialogRef}
      role="alertdialog"
      aria-modal="true"
      aria-label={title}
      onKeyDown={(e) => {
        if (e.key === 'Escape') {
          e.stopPropagation();
          cancel();
        }
      }}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) cancel();
      }}
    >
      <div className="modal__panel modal__panel--confirm">
        <header className="modal__head">
          <h2>{title}</h2>
        </header>
        <div className="modal__body confirm__body">
          {children}
          {error && (
            <p className="confirm__error" role="alert">
              {error}
            </p>
          )}
        </div>
        <footer className="modal__foot">
          <button type="button" className="btn btn--ghost" onClick={cancel} disabled={busy}>
            Abbrechen
          </button>
          <button type="button" className={`btn ${danger ? 'btn--danger' : 'btn--primary'}`} onClick={onConfirm} disabled={busy}>
            {busy ? (busyLabel ?? 'Bitte warten…') : confirmLabel}
          </button>
        </footer>
      </div>
    </div>
  );
}
