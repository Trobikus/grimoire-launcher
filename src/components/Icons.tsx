import type { SVGProps } from 'react';

/** Eigene Linien-Icons (24x24, 1.6 px Strich, erben die Textfarbe). */
function Icon({ children, ...props }: SVGProps<SVGSVGElement>) {
  return (
    <svg
      width="20"
      height="20"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      {...props}
    >
      {children}
    </svg>
  );
}

/** Bibliothek: drei Bücher im Regal. */
export const LibraryIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M4 4v16M9 4v16M14.5 5.5l4 14.2M4 20h8" />
    <path d="M9 4h0" />
  </Icon>
);

/** Store: Einkaufstasche. */
export const StoreIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M5 8h14l-1 12H6L5 8Z" />
    <path d="M9 8V6.5a3 3 0 0 1 6 0V8" />
  </Icon>
);

/** Shop: Edelstein. */
export const ShopIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M6 4h12l3 5-9 11L3 9l3-5Z" />
    <path d="M3 9h18M9 4l3 5 3-5M12 9v11" />
  </Icon>
);

/** Einstellungen: drei Regler. */
export const SettingsIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M4 7h9M17 7h3M4 17h3M11 17h9" />
    <circle cx="15" cy="7" r="2" />
    <circle cx="9" cy="17" r="2" />
  </Icon>
);

/** Suche: Lupe. */
export const SearchIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <circle cx="11" cy="11" r="6.5" />
    <path d="M16 16l4.5 4.5" />
  </Icon>
);

/** Downloads: Pfeil in eine Ablage. */
export const DownloadIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M12 4v11M7.5 10.5 12 15l4.5-4.5" />
    <path d="M4.5 17v2.5h15V17" />
  </Icon>
);

/** Pausieren: zwei Balken. */
export const PauseIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon width="16" height="16" {...p}>
    <path d="M9 5v14M15 5v14" />
  </Icon>
);

/** Fortsetzen / Spielen: Dreieck. */
export const PlayIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon width="16" height="16" {...p}>
    <path d="M8 5.5v13l10-6.5-10-6.5Z" />
  </Icon>
);

/** Abbrechen / Entfernen: Kreuz. */
export const CloseIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon width="16" height="16" {...p}>
    <path d="M6 6l12 12M18 6 6 18" />
  </Icon>
);

/** Erneut versuchen: Kreispfeil. */
export const RetryIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon width="16" height="16" {...p}>
    <path d="M19 12a7 7 0 1 1-2.2-5.1" />
    <path d="M19 4.5V8h-3.5" />
  </Icon>
);

/** Vorziehen: Pfeil nach oben. */
export const UpIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon width="16" height="16" {...p}>
    <path d="M12 19V6M6.5 11.5 12 6l5.5 5.5" />
  </Icon>
);

/** Ordner. */
export const FolderIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M3.5 7.5a2 2 0 0 1 2-2h3.6l2 2.2h7.4a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2V7.5Z" />
  </Icon>
);

/** Dateien prüfen: Schild mit Haken. */
export const ShieldCheckIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M12 3.5 5 6v5.5c0 4.2 2.8 7.4 7 9 4.2-1.6 7-4.8 7-9V6l-7-2.5Z" />
    <path d="m9 12 2.2 2.2L15.2 10" />
  </Icon>
);

/** Deinstallieren: Papierkorb. */
export const TrashIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M4.5 7h15M9.5 7V5a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v2M6.5 7l.8 12a1 1 0 0 0 1 1h7.4a1 1 0 0 0 1-1l.8-12" />
    <path d="M10 11v5.5M14 11v5.5" />
  </Icon>
);

/** Aus der Bibliothek entfernen: Buch mit Minus. */
export const RemoveIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M6 4.5h10.5a1.5 1.5 0 0 1 1.5 1.5v13.5H7.5A1.5 1.5 0 0 1 6 18V4.5Z" />
    <path d="M9.5 11.5h5" />
  </Icon>
);

/** Details: Kreis mit „i“. */
export const InfoIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <circle cx="12" cy="12" r="8.5" />
    <path d="M12 11v5.5M12 7.8v.2" />
  </Icon>
);

/** Bearbeiten: Stift. */
export const EditIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <path d="M4.5 19.5l.9-4L15.8 5.1a1.6 1.6 0 0 1 2.3 0l.8.8a1.6 1.6 0 0 1 0 2.3L8.5 18.6l-4 .9Z" />
    <path d="M14 7l3 3" />
  </Icon>
);

/** Spiel beenden: Quadrat. */
export const StopIcon = (p: SVGProps<SVGSVGElement>) => (
  <Icon {...p}>
    <rect x="5" y="5" width="14" height="14" rx="2" />
  </Icon>
);
