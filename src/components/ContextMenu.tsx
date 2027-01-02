import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';

export interface ContextMenuItem {
  id: string;
  label: string;
  icon?: ReactNode;
  /** Rot hervorgehoben (löscht etwas oder lässt Fortschritt verloren gehen). */
  danger?: boolean;
  disabled?: boolean;
  /** Warum der Eintrag nicht wählbar ist; steht klein unter der Beschriftung. */
  reason?: string;
}

export type ContextMenuEntry = ContextMenuItem | 'separator';

interface ContextMenuProps {
  /** Gewünschte Position der linken oberen Ecke (Fensterkoordinaten); das Menü rückt bei Bedarf ins Fenster. */
  x: number;
  y: number;
  /** Überschrift und zugleich Name des Menüs für Screenreader, z. B. der Spieltitel. */
  title: string;
  entries: ContextMenuEntry[];
  /** Per Tastatur geöffnet: Der erste wählbare Eintrag ist sofort markiert. */
  keyboard?: boolean;
  onSelect: (id: string) => void;
  onClose: () => void;
}

/** Abstand, den das Menü zum Fensterrand hält. */
const EDGE = 8;

/**
 * Eigenes Rechtsklick-Menü im Launcher-Design. Pfeiltasten, Pos1/Ende, Enter/Leertaste und Escape funktionieren;
 * ein Klick daneben, Scrollen, eine Größenänderung oder der Wechsel in ein anderes Fenster schließen es.
 */
export function ContextMenu({ x, y, title, entries, keyboard, onSelect, onClose }: ContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [position, setPosition] = useState<{ left: number; top: number } | null>(null);
  const items = entries.filter((entry): entry is ContextMenuItem => entry !== 'separator');
  const enabled = items.filter((entry) => !entry.disabled);
  const [activeId, setActiveId] = useState<string | null>(() => (keyboard ? (enabled[0]?.id ?? null) : null));
  // Verschwindet der markierte Eintrag (der Zustand des Spiels hat sich geändert), gilt keine Markierung mehr.
  const active = enabled.some((entry) => entry.id === activeId) ? activeId : null;
  // Höhe und Breite hängen von den Einträgen ab: Ändern sie sich, wird neu eingepasst.
  const shape = entries.map((entry) => (entry === 'separator' ? '-' : `${entry.id}:${entry.disabled && entry.reason ? 1 : 0}`)).join('|');

  // Erst messen, dann zeigen: So springt das Menü nicht sichtbar, wenn es am Rand umbrechen muss.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const bar = document.querySelector<HTMLElement>('.titlebar');
    const minTop = (bar?.getBoundingClientRect().bottom ?? 0) + EDGE;
    const { width, height } = el.getBoundingClientRect();
    const left = Math.max(EDGE, Math.min(x, window.innerWidth - width - EDGE));
    // Passt es nach unten nicht, klappt es nach oben auf (wie ein Systemmenü).
    const top = y + height + EDGE > window.innerHeight ? y - height : y;
    setPosition({ left, top: Math.max(minTop, Math.min(top, window.innerHeight - height - EDGE)) });
  }, [x, y, shape]);

  // Erst fokussieren, wenn das Menü sichtbar ist (ein unsichtbares Element nimmt keinen Fokus an).
  const placed = position !== null;
  useEffect(() => {
    if (placed) ref.current?.focus({ preventScroll: true });
  }, [placed]);

  // Kein „scroll“-Listener: Ein noch auslaufendes Scrollen würde das frisch geöffnete Menü sofort wieder schließen.
  // Das Mausrad, ein Klick daneben (auch auf die Bildlaufleiste) und die Tastatur sind abgedeckt.
  useEffect(() => {
    const outside = (event: Event) => {
      if (!ref.current?.contains(event.target as Node)) onClose();
    };
    document.addEventListener('mousedown', outside, true);
    document.addEventListener('wheel', outside, true);
    window.addEventListener('resize', onClose);
    window.addEventListener('blur', onClose);
    return () => {
      document.removeEventListener('mousedown', outside, true);
      document.removeEventListener('wheel', outside, true);
        window.removeEventListener('resize', onClose);
      window.removeEventListener('blur', onClose);
    };
  }, [onClose]);

  const move = (step: 1 | -1) => {
    if (enabled.length === 0) return;
    const index = enabled.findIndex((entry) => entry.id === active);
    const next = index === -1 ? (step === 1 ? 0 : enabled.length - 1) : (index + step + enabled.length) % enabled.length;
    setActiveId(enabled[next].id);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    // Das Menü behält alle Tasten für sich (Escape soll z. B. nicht zusätzlich die Ansicht wechseln).
    event.stopPropagation();
    switch (event.key) {
      case 'Escape':
      case 'Tab':
        event.preventDefault();
        onClose();
        break;
      case 'ArrowDown':
        event.preventDefault();
        move(1);
        break;
      case 'ArrowUp':
        event.preventDefault();
        move(-1);
        break;
      case 'Home':
        event.preventDefault();
        setActiveId(enabled[0]?.id ?? null);
        break;
      case 'End':
        event.preventDefault();
        setActiveId(enabled[enabled.length - 1]?.id ?? null);
        break;
      case 'Enter':
      case ' ':
        event.preventDefault();
        if (active) onSelect(active);
        break;
    }
  };

  return (
    <div
      ref={ref}
      className="ctxmenu"
      role="menu"
      aria-label={title}
      aria-activedescendant={active ? `ctxmenu-${active}` : undefined}
      tabIndex={-1}
      style={position ? { left: position.left, top: position.top } : { left: 0, top: 0, visibility: 'hidden' }}
      onKeyDown={onKeyDown}
      onContextMenu={(event) => event.preventDefault()}
    >
      <div className="ctxmenu__title" role="presentation">
        {title}
      </div>
      {entries.map((entry, index) =>
        entry === 'separator' ? (
          <div key={`separator-${index}`} className="ctxmenu__separator" role="separator" />
        ) : (
          <div
            key={entry.id}
            id={`ctxmenu-${entry.id}`}
            role="menuitem"
            aria-disabled={entry.disabled || undefined}
            className={`ctxmenu__item${entry.danger ? ' ctxmenu__item--danger' : ''}${entry.id === active ? ' ctxmenu__item--active' : ''}`}
            onMouseEnter={() => setActiveId(entry.disabled ? null : entry.id)}
            onMouseLeave={() => setActiveId(null)}
            onClick={() => {
              if (!entry.disabled) onSelect(entry.id);
            }}
          >
            <span className="ctxmenu__icon">{entry.icon}</span>
            <span className="ctxmenu__text">
              <span className="ctxmenu__label">{entry.label}</span>
              {entry.disabled && entry.reason && <span className="ctxmenu__reason">{entry.reason}</span>}
            </span>
          </div>
        ),
      )}
    </div>
  );
}
