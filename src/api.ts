import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import type {
  AuthStatus,
  DownloadItem,
  Game,
  GameInput,
  GamePatch,
  InstallFinished,
  InstallSpace,
  ReleaseInfo,
  ReleaseNote,
  RunningSession,
  Settings,
  Uninstalled,
  VerifyProgress,
  VerifyReport,
} from './types';

/** Fehlertext des Backends, wenn der Nutzer eine Dateiprüfung selbst abgebrochen hat (kein Fehler). */
export const VERIFY_CANCELLED = 'verify:cancelled';

const IMAGE_FILTER = [{ name: 'Bild', extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp'] }];

async function pickFile(filter: { name: string; extensions: string[] }): Promise<string | null> {
  const selected = await open({ multiple: false, directory: false, filters: [filter] });
  return typeof selected === 'string' && selected.length > 0 ? selected : null;
}

export const api = {
  // ---------------------------------------------------------------- Kontoanmeldung

  authStatus: () => invoke<AuthStatus>('auth_status'),
  /** Öffnet die Anmeldung im Systembrowser und wartet auf die Rückkehr. */
  authLogin: () => invoke<AuthStatus>('auth_login'),
  authCancelLogin: () => invoke<void>('auth_cancel_login'),
  authLogout: () => invoke<void>('auth_logout'),

  listGames: () => invoke<Game[]>('list_games'),
  getTracking: () => invoke<RunningSession | null>('get_tracking'),
  addGame: (input: GameInput) => invoke<Game>('add_game', { input }),
  updateGame: (id: string, patch: GamePatch) => invoke<Game>('update_game', { id, patch }),
  removeGame: (id: string) => invoke<void>('remove_game', { id }),
  launchGame: (id: string) => invoke<RunningSession>('launch_game', { id }),
  /**
   * Beendet ein laufendes Spiel. Ohne `force` wird es gebeten, sich zu schließen (es kann noch speichern);
   * mit `force` wird es sofort beendet.
   */
  stopGame: (id: string, force = false) => invoke<void>('stop_game', { id, force }),
  /** Löscht die Spieldateien; Eintrag, Spielzeit und Verlauf bleiben. */
  uninstallGame: (id: string) => invoke<Uninstalled>('uninstall_game', { id }),
  /** Größe der Installation in Bytes (null, wenn nicht installiert oder nicht ermittelbar). */
  getInstallSize: (id: string) => invoke<number | null>('get_install_size', { id }),
  /** Prüft die Spieldateien; Fortschritt per `onVerifyProgress`. Bei Abbruch: Fehler `VERIFY_CANCELLED`. */
  verifyGame: (id: string) => invoke<VerifyReport>('verify_game', { id }),
  cancelVerify: (id: string) => invoke<void>('cancel_verify', { id }),
  /** Lädt das Spiel neu und ersetzt die Installation (über die Download-Warteschlange). */
  repairGame: (id: string) => invoke<void>('repair_game', { id }),
  onVerifyProgress: (callback: (progress: VerifyProgress) => void): Promise<UnlistenFn> =>
    listen<VerifyProgress>('verify:progress', (event) => callback(event.payload)),
  openGameFolder: (id: string) => invoke<void>('open_game_folder', { id }),
  /** Kopiert ein Bild in die Bibliothek und liefert den dortigen Pfad. */
  importCover: (path: string) => invoke<string>('import_cover', { path }),
  /** Lädt ein Deckbild von einer URL herunter und liefert den lokalen Pfad in covers/. */
  importCoverFromUrl: (url: string) => invoke<string>('import_cover_from_url', { url }),
  /** Ruft den Store-Katalog (eingebaut + remote ergänzt) ab. */
  getCatalog: () => invoke<import('./types').CatalogEntry[]>('get_catalog'),

  // ---------------------------------------------------------------- Einstellungen

  getSettings: () => invoke<Settings>('get_settings'),
  setSettings: (settings: Settings) => invoke<Settings>('set_settings', { settings }),
  getAutostart: () => invoke<boolean>('get_autostart'),
  setAutostart: (enabled: boolean) => invoke<boolean>('set_autostart', { enabled }),

  /** Ordner-Auswahldialog; liefert null bei Abbruch. */
  pickFolder: async (): Promise<string | null> => {
    const selected = await open({ multiple: false, directory: true });
    return typeof selected === 'string' && selected.length > 0 ? selected : null;
  },
  pickExecutable: () => pickFile({ name: 'Programm', extensions: ['exe'] }),
  pickImage: () => pickFile(IMAGE_FILTER[0]),

  // ------------------------------------------------------------- GitHub-Releases

  /** Neuestes Release eines Repos samt OS-passendem Asset (mit Cache). */
  fetchLatestRelease: (owner: string, name: string, assetPattern?: string | null) =>
    invoke<ReleaseInfo>('fetch_latest_release', { owner, name, assetPattern: assetPattern ?? null }),
  /**
   * Stellt Download + Installation in die Warteschlange (ein pausierter oder gescheiterter Download wird
   * fortgesetzt). Fortschritt per `onDownloadsChanged`, Ergebnis per `onInstallFinished`.
   */
  installGame: (id: string) => invoke<void>('install_game', { id }),
  /**
   * Automatisches Update: wie `installGame`, aber nur für installierte Spiele mit eingeschalteten automatischen
   * Updates, und ein vorhandener Eintrag der Download-Liste wird nie angefasst (dann schlägt der Aufruf fehl).
   */
  startAutoUpdate: (id: string) => invoke<void>('install_game', { id, auto: true }),
  /** Schaltet die automatischen Updates eines Spiels ein oder aus. */
  setAutoUpdate: (id: string, enabled: boolean) => invoke<Game>('set_auto_update', { id, enabled }),
  /** Die neuesten Versionen mit ihren Patchnotizen, neueste zuerst (leer, wenn es keine gibt). */
  fetchReleaseNotes: (owner: string, name: string) => invoke<ReleaseNote[]>('fetch_release_notes', { owner, name }),

  // ------------------------------------------------------------------ Downloads

  getDownloads: () => invoke<DownloadItem[]>('get_downloads'),
  pauseDownload: (id: string) => invoke<void>('pause_download', { id }),
  resumeDownload: (id: string) => invoke<void>('resume_download', { id }),
  /** Bricht ab und verwirft das bisher Geladene. */
  cancelDownload: (id: string) => invoke<void>('cancel_download', { id }),
  /** Zieht einen Download vor; der laufende reiht sich dahinter wieder ein. */
  prioritizeDownload: (id: string) => invoke<void>('prioritize_download', { id }),
  getInstallSpace: () => invoke<InstallSpace>('get_install_space'),
  /** Die ganze Liste bei jeder Änderung (Fortschritt, Zustand, Reihenfolge). */
  onDownloadsChanged: (callback: (items: DownloadItem[]) => void): Promise<UnlistenFn> =>
    listen<DownloadItem[]>('downloads:changed', (event) => callback(event.payload)),
  onInstallFinished: (callback: (result: InstallFinished) => void): Promise<UnlistenFn> =>
    listen<InstallFinished>('install:finished', (event) => callback(event.payload)),

  onLibraryChanged: (callback: () => void): Promise<UnlistenFn> =>
    listen('library:changed', () => callback()),
  onTrackingChanged: (callback: (session: RunningSession | null) => void): Promise<UnlistenFn> =>
    listen<RunningSession | null>('tracking:changed', (event) => callback(event.payload)),
};

export function errorMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err instanceof Error) return err.message;
  return String(err);
}
