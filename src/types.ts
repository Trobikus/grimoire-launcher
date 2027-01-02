export interface GameStats {
  totalSeconds: number;
  sessions: number;
  firstPlayedAt: string | null;
  lastPlayedAt: string | null;
}

export interface SessionRecord {
  start: string;
  end: string;
  seconds: number;
}

/** Verknüpfung mit einem öffentlichen GitHub-Repo, dessen Releases installiert werden. */
export interface RepoLink {
  owner: string;
  name: string;
  /** Optionaler Teilstring, der den Asset-Dateinamen eingrenzt (z. B. „portable“). */
  assetPattern?: string | null;
}

/** Letzte über den Launcher installierte Release-Version. */
export interface InstallInfo {
  tag: string;
  assetName: string;
  installedAt: string;
}

export interface Game {
  id: string;
  title: string;
  description: string;
  /** Bei Repo-Spielen erst nach der Installation gesetzt. */
  exePath: string;
  args: string;
  workingDir: string;
  coverPath: string | null;
  addedAt: string;
  stats: GameStats;
  history: SessionRecord[];
  repo: RepoLink | null;
  install: InstallInfo | null;
  /** Automatische Updates: Neue Versionen werden von selbst eingespielt (nie, während das Spiel läuft). */
  autoUpdate: boolean;
}

export interface RunningSession {
  gameId: string;
  pid: number;
  start: string;
  lastSeen: string;
}

export interface GameInput {
  title: string;
  exePath: string;
  args: string;
  workingDir: string | null;
  description: string;
  coverPath: string | null;
  repo: RepoLink | null;
}

/** Teilaktualisierung: `undefined` = nicht ändern, `null` bei coverPath/repo = entfernen. */
export type GamePatch = Partial<Omit<GameInput, 'coverPath'>> & { coverPath?: string | null };

// ---------------------------------------------------------------- GitHub

/** Ein Release-Asset (Datei) mit Download-URL. */
export interface AssetInfo {
  name: string;
  size: number;
  url: string;
}

/** Neuestes Release eines Repos samt ausgewähltem Asset. */
export interface ReleaseInfo {
  tag: string;
  name: string | null;
  publishedAt: string | null;
  asset: AssetInfo | null;
  assetCount: number;
}

/** Zustand eines Eintrags der Download-Liste. */
export type DownloadState = 'queued' | 'preparing' | 'downloading' | 'paused' | 'verifying' | 'installing' | 'failed';

/** Ein Eintrag der Download-Liste (Warteschlange); es lädt immer nur einer gleichzeitig. */
export interface DownloadItem {
  gameId: string;
  state: DownloadState;
  downloaded: number;
  /** Gesamtgröße in Bytes; null, solange unbekannt. */
  total: number | null;
  /** Geglättete Geschwindigkeit in Bytes pro Sekunde. */
  speedBps: number;
  /** Geschätzte Restzeit in Sekunden; null, wenn nicht schätzbar. */
  etaSeconds: number | null;
  /** Version, die geladen wird (sobald bekannt). */
  tag: string | null;
  /** Fehlermeldung bei `failed`. */
  error: string | null;
  /** Aktualisierung eines installierten Spiels (sonst Erstinstallation). */
  isUpdate: boolean;
  /** Reparatur: Die Installation wird neu geladen und ersetzt (nach „Dateien prüfen“). */
  isRepair: boolean;
  /** Automatisches Update (vom Launcher gestartet). Endet, sobald der Nutzer den Eintrag selbst pausiert. */
  isAuto: boolean;
  /** Das automatische Update ist geladen und wartet nur noch darauf, dass das Spiel beendet wird. */
  waitsForGame: boolean;
}

/** Patchnotizen einer Version (Text ihres GitHub-Releases, Markdown). */
export interface ReleaseNote {
  tag: string;
  name: string | null;
  publishedAt: string | null;
  /** Leer, wenn das Release keinen Text hat. */
  body: string;
  /** Der Text war zu lang und wurde gekürzt. */
  truncated: boolean;
}

// ---------------------------------------------------------------- Dateien prüfen

/** Fortschritt einer laufenden Dateiprüfung. */
export interface VerifyProgress {
  gameId: string;
  checkedFiles: number;
  totalFiles: number;
  checkedBytes: number;
  totalBytes: number;
}

/**
 * `ok`: alles stimmt. `damaged`: Dateien fehlen oder weichen ab. `noBaseline`: Die Installation stammt aus
 * einer älteren Launcher-Version ohne Prüfliste; nur die Startdatei wurde geprüft (sie ist vorhanden).
 */
export type VerifyStatus = 'ok' | 'damaged' | 'noBaseline';

/** Ergebnis von „Dateien prüfen“. */
export interface VerifyReport {
  gameId: string;
  status: VerifyStatus;
  tag: string | null;
  totalFiles: number;
  totalBytes: number;
  missingCount: number;
  changedCount: number;
  /** Fehlende Dateien (gekürzt; die Zähler stimmen). */
  missing: string[];
  /** Abweichende Dateien (gekürzt; die Zähler stimmen). */
  changed: string[];
}

/** Ergebnis einer Deinstallation. */
export interface Uninstalled {
  game: Game;
  /** Ordner mit Resten, die sich nicht löschen ließen (sonst null). */
  leftover: string | null;
}

/** Freier Speicherplatz am Installationsort. */
export interface InstallSpace {
  path: string;
  freeBytes: number | null;
}

/** Ergebnis einer Installation. */
export interface InstallFinished {
  gameId: string;
  error: string | null;
  tag: string | null;
}

// ---------------------------------------------------------------- Store-Katalog

/** Ein Eintrag im Store-Katalog (eingebaut oder aus catalog.json). */
export interface CatalogEntry {
  owner: string;
  name: string;
  title: string;
  description: string;
  assetPattern?: string | null;
  coverUrl?: string | null;
}

// ---------------------------------------------------------------- Einstellungen

export type GameStartAction = 'keep' | 'minimize' | 'tray';

/** Einstellungen des Launchers (settings.json). */
export interface Settings {
  closeToTray: boolean;
  onGameStart: GameStartAction;
  /** Eigener Ordner für neue Installationen; null = Standardordner. */
  installDir: string | null;
  /** Desktop-Benachrichtigungen über neue Versionen (nur bei nicht fokussiertem Fenster). */
  notifications: boolean;
  /** Bandbreitenlimit für Spiel-Downloads in KB/s; 0 = unbegrenzt. */
  downloadLimitKbps: number;
}

/** Zustand der Kontoanmeldung (ohne Token: die bleiben im Backend). */
export type AuthStatus =
  | { state: 'signedOut'; reason?: 'expired' | 'offlineExpired' | null }
  | { state: 'signedIn'; username: string; displayName: string | null; offline: boolean };
