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

/** Fortschritt eines laufenden Downloads. */
export interface InstallProgress {
  gameId: string;
  downloaded: number;
  total: number | null;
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
}

/** Zustand der Kontoanmeldung (ohne Token: die bleiben im Backend). */
export type AuthStatus =
  | { state: 'signedOut'; reason?: 'expired' | 'offlineExpired' | null }
  | { state: 'signedIn'; username: string; displayName: string | null; offline: boolean };
