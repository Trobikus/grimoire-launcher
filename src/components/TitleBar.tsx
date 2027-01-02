import { useEffect, useState, type MouseEvent } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import './TitleBar.css';

/** Fehler der Fenstersteuerung nur protokollieren: Eine Meldung im Fenster würde hier niemandem helfen. */
const report = (action: string) => (err: unknown) => console.error(`[fenster] ${action} fehlgeschlagen:`, err);

/**
 * Eigener Titelbalken: Das Fenster hat keinen Rahmen vom Betriebssystem (`decorations: false`), also kommen Ziehen,
 * Doppelklick zum Maximieren und die drei Fensterknöpfe von hier.
 *
 * „Schließen“ bittet das Fenster nur, sich zu schließen. Ob der Launcher dabei im Tray weiterläuft, entscheidet wie
 * bisher das Backend anhand der Einstellung „Beim Schließen in den Tray“ (siehe `on_window_event` in lib.rs).
 */
export function TitleBar() {
  const [maximized, setMaximized] = useState(false);
  const [focused, setFocused] = useState(true);

  useEffect(() => {
    const win = getCurrentWindow();
    let disposed = false;
    let timer: number | undefined;
    const unlisteners: Array<() => void> = [];
    const keep = (un: () => void) => {
      if (disposed) un();
      else unlisteners.push(un);
    };

    const sync = () =>
      win
        .isMaximized()
        .then((value) => {
          if (!disposed) setMaximized(value);
        })
        .catch(report('Fensterzustand lesen'));
    void sync();
    // Beim Ziehen am Rand kommen viele Größenänderungen hintereinander: erst nach einer kurzen Ruhe nachfragen.
    win
      .onResized(() => {
        window.clearTimeout(timer);
        timer = window.setTimeout(() => void sync(), 80);
      })
      .then(keep)
      .catch(report('Größenänderungen beobachten'));
    win
      .onFocusChanged(({ payload }) => setFocused(payload))
      .then(keep)
      .catch(report('Fensterfokus beobachten'));

    return () => {
      disposed = true;
      window.clearTimeout(timer);
      unlisteners.forEach((un) => un());
    };
  }, []);

  const toggleMaximize = () => {
    getCurrentWindow().toggleMaximize().catch(report('Maximieren'));
  };

  const onDragAreaMouseDown = (event: MouseEvent) => {
    if (event.button !== 0) return;
    event.preventDefault();
    // Zweiter Klick eines Doppelklicks: maximieren bzw. wiederherstellen. Sonst beginnt das Verschieben.
    if (event.detail === 2) toggleMaximize();
    else getCurrentWindow().startDragging().catch(report('Verschieben'));
  };

  return (
    <header className={`titlebar${focused ? '' : ' titlebar--inactive'}`}>
      <div className="titlebar__drag" onMouseDown={onDragAreaMouseDown}>
        <img className="titlebar__mark" src="/favicon.svg" alt="" width={18} height={18} draggable={false} />
        <span className="titlebar__title">Grimoire Launcher</span>
      </div>
      {/* Wie bei Systemfenstern nicht in der Tab-Reihenfolge; per Tastatur gehen Alt+F4 und Win+Pfeiltasten. */}
      <div className="titlebar__controls">
        <button
          type="button"
          className="titlebar__btn"
          tabIndex={-1}
          aria-label="Minimieren"
          title="Minimieren"
          onClick={() => getCurrentWindow().minimize().catch(report('Minimieren'))}
        >
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" focusable="false">
            <path d="M0 5h10" />
          </svg>
        </button>
        <button
          type="button"
          className="titlebar__btn"
          tabIndex={-1}
          aria-label={maximized ? 'Verkleinern' : 'Maximieren'}
          title={maximized ? 'Verkleinern' : 'Maximieren'}
          onClick={toggleMaximize}
        >
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" focusable="false">
            {maximized ? <path d="M2.5 2.5v-2h7v7h-2M0.5 2.5h7v7h-7z" /> : <path d="M0.5 0.5h9v9h-9z" />}
          </svg>
        </button>
        <button
          type="button"
          className="titlebar__btn titlebar__btn--close"
          tabIndex={-1}
          aria-label="Schließen"
          title="Schließen"
          onClick={() => getCurrentWindow().close().catch(report('Schließen'))}
        >
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" focusable="false">
            <path d="M0.5 0.5l9 9M9.5 0.5l-9 9" />
          </svg>
        </button>
      </div>
    </header>
  );
}
