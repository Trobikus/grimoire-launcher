import { useCallback, useEffect, useRef, useState, type MouseEvent, type ReactNode } from 'react';
import './App.css';
import { api, errorMessage, VERIFY_CANCELLED } from './api';
import type { VerifyView } from './verify';
import type { CatalogEntry, DownloadItem, Game, GameInput, GamePatch, RunningSession } from './types';
import { formatPlaytime, formatSpeed } from './format';
import { isActive, isBusy, percentOf, stateLabel } from './downloads';
import { isNewerVersion } from './version';
import { attemptKey, autoUpdateActions } from './autoUpdate';
import { gameMenuEntries, type GameMenuAction, type StopView } from './gameMenu';
import { notifyOnce } from './notify';
import { Library } from './components/Library';
import { GameDetail } from './components/GameDetail';
import { GameForm } from './components/GameForm';
import { SkeletonGrid } from './components/Skeleton';
import {
  CloseIcon,
  DownloadIcon,
  EditIcon,
  FolderIcon,
  InfoIcon,
  LibraryIcon,
  PlayIcon,
  RemoveIcon,
  RetryIcon,
  SettingsIcon,
  ShieldCheckIcon,
  ShopIcon,
  StopIcon,
  StoreIcon,
  TrashIcon,
  UpIcon,
} from './components/Icons';
import { ContextMenu, type ContextMenuEntry } from './components/ContextMenu';
import { GameActionDialog, type GameActionKind } from './components/GameActionDialog';
import { Downloads, type CompletedDownload } from './components/Downloads';
import { Store } from './components/Store';
import { Settings } from './components/Settings';
import { SHOP_PURCHASES_ENABLED, SHOP_VISIBLE, ShopPage, shopApi } from './features/shop';
import { UpdateBanner, useAppVersion } from './components/UpdateBanner';

type Editing = { mode: 'add' } | { mode: 'edit'; game: Game } | null;
type Tab = 'library' | 'store' | 'shop' | 'downloads' | 'settings';

/** Rechtsklick-Menü einer Spielkarte: für welches Spiel, wo, und wohin der Fokus danach zurückkehrt. */
interface CardMenu {
  gameId: string;
  x: number;
  y: number;
  keyboard: boolean;
  anchor: HTMLElement;
}

/** „Spiel beenden“ wurde für dieses Spiel angefragt. */
interface StopRequest extends StopView {
  gameId: string;
}

const STOP_IDLE: StopView = { phase: 'idle', message: null };
/** So lange hat ein Spiel Zeit, auf „Spiel beenden“ zu reagieren, bevor das erzwungene Beenden angeboten wird. */
const STOP_GRACE_MS = 8000;

const MENU_ICONS: Record<GameMenuAction, ReactNode> = {
  play: <PlayIcon />,
  stop: <StopIcon />,
  stopAgain: <StopIcon />,
  forceStop: <CloseIcon />,
  install: <DownloadIcon />,
  retry: <RetryIcon />,
  update: <UpIcon />,
  showDownload: <DownloadIcon />,
  details: <InfoIcon />,
  openFolder: <FolderIcon />,
  verify: <ShieldCheckIcon />,
  cancelVerify: <CloseIcon />,
  edit: <EditIcon />,
  uninstall: <TrashIcon />,
  remove: <RemoveIcon />,
};

/** So oft wird ein wartendes automatisches Update ohne Ergebnis von selbst fortgesetzt, bevor der Launcher es lässt. */
const AUTO_RESUME_LIMIT = 3;

/** So viele Sekunden Geschwindigkeitsverlauf zeigt die Download-Seite. */
const SPEED_HISTORY_SECONDS = 60;

function App() {
  const [tab, setTab] = useState<Tab>('library');
  const [storeReset, setStoreReset] = useState(0);
  const [initialTabSet, setInitialTabSet] = useState(false);
  const [games, setGames] = useState<Game[]>([]);
  const [tracking, setTracking] = useState<RunningSession | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [editing, setEditing] = useState<Editing>(null);
  const [error, setError] = useState<string | null>(null);
  /** Kurze Bestätigung einer gelungenen Aktion (z. B. „… wurde deinstalliert“). */
  const [notice, setNotice] = useState<string | null>(null);
  /** „Dateien prüfen“: laufende Prüfung oder ihr Ergebnis (höchstens eine gleichzeitig). */
  const [verify, setVerify] = useState<VerifyView | null>(null);
  const [loaded, setLoaded] = useState(false);
  /** Offenes Rechtsklick-Menü einer Spielkarte. */
  const [menu, setMenu] = useState<CardMenu | null>(null);
  const menuRef = useRef<CardMenu | null>(null);
  menuRef.current = menu;
  /** Offene Rückfrage (Deinstallieren, Entfernen, Beenden erzwingen) – aus der Spielansicht oder dem Rechtsklick-Menü. */
  const [dialog, setDialog] = useState<{ kind: GameActionKind; gameId: string } | null>(null);
  /** Laufende Bitte „Spiel beenden“ (es läuft immer nur ein Spiel). */
  const [stop, setStop] = useState<StopRequest | null>(null);
  /** Spiel, dessen Ansicht gerade offen ist (für Meldungen aus Zeitgebern). */
  const viewedIdRef = useRef<string | null>(null);
  /** Download-Liste (Warteschlange) mit Fortschritt je Spiel; kommt vollständig vom Backend. */
  const [downloads, setDownloads] = useState<DownloadItem[]>([]);
  /** In dieser Sitzung abgeschlossene Installationen (neueste zuerst). */
  const [completed, setCompleted] = useState<CompletedDownload[]>([]);
  const [speedHistory, setSpeedHistory] = useState<number[]>([]);
  const downloadsRef = useRef<DownloadItem[]>([]);
  /** Die Download-Liste ist vom Backend geladen (vorher weiß der Launcher nicht, was schon unterwegs ist). */
  const [downloadsReady, setDownloadsReady] = useState(false);
  /** Automatische Updates: in dieser Sitzung schon angestoßene Versionen (Spiel@Version). */
  const autoAttemptedRef = useRef(new Set<string>());
  /** Automatische Updates: Spiele, für die gerade ein Aufruf ans Backend läuft. */
  const autoBusyRef = useRef(new Set<string>());
  /** Automatische Updates: wie oft ein wartender Eintrag je Spiel schon fortgesetzt wurde. */
  const autoResumesRef = useRef<Record<string, number>>({});
  /** Zuletzt gesehener Stand je Spiel – auch nachdem der Eintrag die Liste verlassen hat. */
  const lastSeenRef = useRef<Record<string, DownloadItem>>({});
  /** gameId -> neueste bekannte Version (für die Update-Badges auf den Karten). */
  const [latestTags, setLatestTags] = useState<Record<string, string>>({});
  const appVersion = useAppVersion();
  const gamesRef = useRef<Game[]>([]);
  gamesRef.current = games;

  // Fehlermeldungen blenden sich nach einer Weile selbst aus.
  useEffect(() => {
    if (!error) return;
    const t = window.setTimeout(() => setError(null), 12000);
    return () => window.clearTimeout(t);
  }, [error]);

  useEffect(() => {
    if (!notice) return;
    const t = window.setTimeout(() => setNotice(null), 7000);
    return () => window.clearTimeout(t);
  }, [notice]);

  const refresh = useCallback(async () => {
    const [list, session] = await Promise.all([api.listGames(), api.getTracking()]);
    setGames(list);
    setTracking(session);
  }, []);

  // Initial laden + auf Backend-Events reagieren (Bibliothek geändert, Sitzung gestartet/beendet).
  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    refresh()
      .then(() => setLoaded(true))
      .catch((err) => setError(errorMessage(err)));

    api.onLibraryChanged(() => api.listGames().then(setGames).catch((err) => setError(errorMessage(err)))).then((un) => {
      if (disposed) un();
      else unlisteners.push(un);
    });
    api.onTrackingChanged((session) => {
      setTracking(session);
      api.listGames().then(setGames).catch((err) => setError(errorMessage(err)));
    }).then((un) => {
      if (disposed) un();
      else unlisteners.push(un);
    });

    const applyDownloads = (items: DownloadItem[]) => {
      downloadsRef.current = items;
      for (const item of items) lastSeenRef.current[item.gameId] = item;
      setDownloads(items);
    };
    // Erst zuhören, dann den Stand holen: so geht keine Änderung dazwischen verloren.
    api.onDownloadsChanged(applyDownloads).then((un) => {
      if (disposed) {
        un();
        return;
      }
      unlisteners.push(un);
      api
        .getDownloads()
        .then((items) => {
          if (disposed) return;
          applyDownloads(items);
          setDownloadsReady(true);
        })
        .catch((err) => setError(errorMessage(err)));
    });

    api.onInstallFinished((result) => {
      const last = lastSeenRef.current[result.gameId];
      const isAuto = last?.isAuto ?? false;
      const title = gamesRef.current.find((g) => g.id === result.gameId)?.title ?? 'Das Spiel';
      delete autoResumesRef.current[result.gameId];
      if (result.error) {
        if (isAuto) {
          // Ein automatisches Update scheitert nie still: Meldung im Launcher und, im Hintergrund, auf dem Desktop.
          setError(`Automatisches Update von ${title} fehlgeschlagen: ${result.error}`);
          void notifyOnce(
            `game-update-failed:${result.gameId}:${last?.tag ?? ''}`,
            `Update für ${title} fehlgeschlagen`,
            'Details stehen im Launcher auf der Seite „Downloads“.',
          );
        } else {
          setError(`Installation fehlgeschlagen: ${result.error}`);
        }
      } else if (result.tag) {
        const tag = result.tag;
        // Neuinstallation: Version direkt übernehmen.
        setLatestTags((prev) => ({ ...prev, [result.gameId]: tag }));
        const isUpdate = last?.isUpdate ?? false;
        const isRepair = last?.isRepair ?? false;
        setCompleted((prev) => [{ gameId: result.gameId, tag, isUpdate, isRepair, isAuto }, ...prev.filter((c) => c.gameId !== result.gameId)]);
        if (isAuto) {
          setNotice(`${title} wurde automatisch auf ${tag} aktualisiert.`);
          void notifyOnce(`game-updated:${result.gameId}:${tag}`, `${title} wurde aktualisiert`, `Version ${tag} ist installiert.`);
        }
        // Die Spieldateien sind neu: Ein altes Prüfergebnis gilt nicht mehr.
        setVerify((prev) => (prev && prev.gameId === result.gameId && prev.phase !== 'running' ? null : prev));
      }
      api.listGames().then(setGames).catch((err) => setError(errorMessage(err)));
    }).then((un) => {
      if (disposed) un();
      else unlisteners.push(un);
    });

    api.onVerifyProgress((progress) => {
      setVerify((prev) => (prev && prev.phase === 'running' && prev.gameId === progress.gameId ? { ...prev, progress } : prev));
    }).then((un) => {
      if (disposed) un();
      else unlisteners.push(un);
    });

    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !editing) setSelectedId(null);
    };
    window.addEventListener('keydown', onKey);

    return () => {
      disposed = true;
      unlisteners.forEach((un) => un());
      window.removeEventListener('keydown', onKey);
    };
    // `editing` nur im Key-Handler relevant; kein erneutes Anmelden der Listener nötig.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refresh]);

  // Geschwindigkeitsverlauf für die Download-Seite: einmal pro Sekunde, solange etwas lädt.
  const downloading = downloads.some((d) => d.state === 'downloading');
  useEffect(() => {
    if (!downloading) {
      setSpeedHistory([]);
      return;
    }
    const sample = () => {
      const current = downloadsRef.current.find((d) => d.state === 'downloading');
      setSpeedHistory((prev) => [...prev, current?.speedBps ?? 0].slice(-SPEED_HISTORY_SECONDS));
    };
    sample();
    const timer = window.setInterval(sample, 1000);
    return () => window.clearInterval(timer);
  }, [downloading]);

  // Beim allerersten Start (wenn die Bibliothek noch leer ist): Direkt den Store-Tab zeigen
  useEffect(() => {
    if (loaded && !initialTabSet) {
      if (games.length === 0) {
        setTab('store');
      }
      setInitialTabSet(true);
    }
  }, [loaded, games.length, initialTabSet]);

  // Neue Spielversion gefunden: einmal pro Spiel und Version benachrichtigen (nur bei nicht fokussiertem Fenster).
  // Spiele mit automatischen Updates melden sich erst, wenn die Version installiert ist (siehe onInstallFinished).
  useEffect(() => {
    for (const game of games) {
      const latest = latestTags[game.id];
      if (game.repo && game.install && !game.autoUpdate && latest && isNewerVersion(latest, game.install.tag)) {
        void notifyOnce(`game:${game.id}:${latest}`, `Update für ${game.title}`, `Version ${latest} ist verfügbar.`);
      }
    }
  }, [games, latestTags]);

  const selected = games.find((g) => g.id === selectedId) ?? null;
  const runningGame = tracking ? games.find((g) => g.id === tracking.gameId) ?? null : null;
  const totalSeconds = games.reduce((sum, g) => sum + g.stats.totalSeconds, 0);
  const downloadOf = (id: string | null | undefined) => (id ? downloads.find((d) => d.gameId === id) ?? null : null);
  const activeDownload = downloads.find(isActive) ?? null;
  const activeDownloadGame = activeDownload ? games.find((g) => g.id === activeDownload.gameId) ?? null : null;
  const activePercent = percentOf(activeDownload);

  viewedIdRef.current = tab === 'library' ? selectedId : null;
  const runningId = tracking?.gameId ?? null;

  // Das Spiel ist beendet: Beenden-Zustand und eine offene „Erzwingen“-Rückfrage zurücksetzen.
  useEffect(() => {
    setStop((current) => (current && current.gameId !== runningId ? null : current));
    setDialog((current) => (current?.kind === 'force' && current.gameId !== runningId ? null : current));
  }, [runningId]);

  // Reagiert das Spiel nicht auf die Bitte, wird nach einer Frist das erzwungene Beenden angeboten.
  const stopWaitingFor = stop?.phase === 'requested' ? stop.gameId : null;
  useEffect(() => {
    if (!stopWaitingFor) return;
    const timer = window.setTimeout(() => {
      setStop((current) => (current?.gameId === stopWaitingFor && current.phase === 'requested' ? { ...current, phase: 'unresponsive' } : current));
      // In der Spielansicht steht der Hinweis direkt am Knopf; überall sonst braucht es eine Meldung.
      if (viewedIdRef.current !== stopWaitingFor) {
        const title = gamesRef.current.find((g) => g.id === stopWaitingFor)?.title ?? 'Das Spiel';
        setError(
          `${title} hat sich noch nicht geschlossen. Vielleicht wartet es auf eine Eingabe von dir. Per Rechtsklick auf das Spiel kannst du noch einmal bitten oder das Beenden erzwingen.`,
        );
      }
    }, STOP_GRACE_MS);
    return () => window.clearTimeout(timer);
  }, [stopWaitingFor]);

  // Läuft kein Spiel mehr (oder ein anderes), darf ein wartendes Update wieder von vorn versucht werden.
  useEffect(() => {
    autoResumesRef.current = {};
  }, [runningId]);

  // Automatische Updates: neue Versionen von selbst in die Warteschlange stellen, unterbrochene fortsetzen.
  // Was zu tun ist, entscheidet autoUpdate.ts; Fehler der Installation selbst meldet onInstallFinished.
  useEffect(() => {
    if (!loaded || !downloadsReady) return;
    const resumeBlocked = new Set(
      Object.entries(autoResumesRef.current)
        .filter(([, count]) => count >= AUTO_RESUME_LIMIT)
        .map(([id]) => id),
    );
    const actions = autoUpdateActions({ games, latestTags, downloads, runningId, attempted: autoAttemptedRef.current, resumeBlocked });
    for (const action of actions) {
      if (autoBusyRef.current.has(action.gameId)) continue;
      autoBusyRef.current.add(action.gameId);
      let call: Promise<void>;
      if (action.kind === 'start') {
        autoAttemptedRef.current.add(attemptKey(action.gameId, action.tag));
        call = api.startAutoUpdate(action.gameId);
      } else {
        autoResumesRef.current[action.gameId] = (autoResumesRef.current[action.gameId] ?? 0) + 1;
        call = api.resumeDownload(action.gameId);
      }
      call
        // Nicht gestartet (z. B. läuft das Spiel seit eben doch): kein Fehler für den Nutzer. Der Hinweis in der
        // Spielansicht und das Update-Abzeichen bleiben, und „Aktualisieren“ geht weiterhin von Hand.
        .catch((err) => console.info('[auto-update] nicht gestartet:', errorMessage(err)))
        .finally(() => autoBusyRef.current.delete(action.gameId));
    }
  }, [loaded, downloadsReady, games, latestTags, downloads, runningId]);

  // Das Rechtsklick-Menü gehört zur Bibliotheksübersicht: Verlässt man sie oder verschwindet das Spiel, schließt es.
  const menuGame = menu && tab === 'library' && !selected ? (games.find((g) => g.id === menu.gameId) ?? null) : null;
  useEffect(() => {
    if (menu && !menuGame) setMenu(null);
  }, [menu, menuGame]);
  const menuEntries: ContextMenuEntry[] = menuGame
    ? gameMenuEntries({
        game: menuGame,
        isRunning: runningId === menuGame.id,
        otherRunning: runningId !== null && runningId !== menuGame.id,
        stopPhase: stop?.gameId === menuGame.id ? stop.phase : 'idle',
        download: downloadOf(menuGame.id),
        verifying: verify?.phase === 'running' && verify.gameId === menuGame.id,
        verifyBusyElsewhere: Boolean(verify && verify.phase === 'running' && verify.gameId !== menuGame.id),
        updateTag:
          menuGame.install && isNewerVersion(latestTags[menuGame.id] ?? null, menuGame.install.tag) ? latestTags[menuGame.id] : null,
      }).map((entry) => (entry === 'separator' ? entry : { ...entry, id: entry.action, icon: MENU_ICONS[entry.action] }))
    : [];
  const dialogGame = dialog ? (games.find((g) => g.id === dialog.gameId) ?? null) : null;

  // Dezente Hintergrund-Prüfung beim Start: Für jedes Repo-Spiel die neueste
  // Version holen (Backend cachet 10 Minuten). Fehler bleiben still.
  useEffect(() => {
    if (!loaded) return;
    let disposed = false;
    const run = async () => {
      // Immer die aktuelle Bibliothek nehmen, damit neu hinzugefügte Spiele mitgeprüft werden.
      for (const game of gamesRef.current.filter((g) => g.repo)) {
        if (disposed) return;
        if (!game.repo) continue;
        try {
          const info = await api.fetchLatestRelease(game.repo.owner, game.repo.name, game.repo.assetPattern);
          if (!disposed) setLatestTags((prev) => ({ ...prev, [game.id]: info.tag }));
        } catch {
          // Still: kein Rate-Limit-Burn, keine Fehler-Toast beim Start.
        }
      }
    };
    void run();
    // Danach alle 30 Minuten erneut, damit neue Spiel-Versionen auch bei offenem Launcher auffallen.
    const timer = window.setInterval(() => void run(), 30 * 60 * 1000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [loaded]);

  const handleSave = async (input: GameInput) => {
    if (editing?.mode === 'edit') {
      const patch: GamePatch = { ...input };
      await api.updateGame(editing.game.id, patch);
    } else {
      await api.addGame(input);
    }
    setEditing(null);
  };

  const handlePlayId = async (id: string) => {
    try {
      await api.launchGame(id);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  // Fehler dieser drei Aktionen zeigt die Rückfrage in der Spielansicht selbst an (sie bleibt dafür offen).
  const handleRemove = async (id: string) => {
    const title = gamesRef.current.find((g) => g.id === id)?.title ?? 'Das Spiel';
    await api.removeGame(id);
    setSelectedId((current) => (current === id ? null : current));
    // Die Liste sofort nachziehen, damit die Rückfrage nicht auf das Ereignis des Backends warten muss.
    setGames((prev) => prev.filter((g) => g.id !== id));
    setCompleted((prev) => prev.filter((c) => c.gameId !== id));
    setVerify((prev) => (prev?.gameId === id ? null : prev));
    setNotice(`${title} wurde aus der Bibliothek entfernt.`);
  };

  const handleUninstall = async (id: string) => {
    const title = gamesRef.current.find((g) => g.id === id)?.title ?? 'Das Spiel';
    const result = await api.uninstallGame(id);
    setCompleted((prev) => prev.filter((c) => c.gameId !== id));
    setVerify((prev) => (prev?.gameId === id ? null : prev));
    setGames(await api.listGames());
    if (result.leftover) {
      setError(
        `${title} wurde deinstalliert, aber einige Dateien ließen sich nicht löschen (${result.leftover}). Der Launcher räumt sie beim nächsten Start weg.`,
      );
    } else {
      setNotice(`${title} wurde deinstalliert. Spielzeit und Verlauf bleiben erhalten.`);
    }
  };

  /** Bittet das Spiel, sich zu schließen. Reagiert es nicht, wird nach einer Frist das erzwungene Beenden angeboten. */
  const requestStop = async (id: string) => {
    setStop({ gameId: id, phase: 'requested', message: null });
    try {
      await api.stopGame(id, false);
    } catch (err) {
      setStop((prev) => (prev?.gameId === id ? { gameId: id, phase: 'unresponsive', message: errorMessage(err) } : prev));
    }
  };

  const stopOf = (id: string): StopView => (stop?.gameId === id ? stop : STOP_IDLE);

  const confirmAction = (kind: GameActionKind, id: string): Promise<void> => {
    if (kind === 'uninstall') return handleUninstall(id);
    if (kind === 'remove') return handleRemove(id);
    return api.stopGame(id, true);
  };

  const openMenu = (id: string, event: MouseEvent<HTMLElement>) => {
    event.preventDefault();
    const anchor = event.currentTarget;
    // Menütaste bzw. Umschalt+F10: kein Mauszeiger, also an der Karte ausrichten.
    const keyboard = event.button !== 2 && event.detail === 0;
    const rect = anchor.getBoundingClientRect();
    setMenu({
      gameId: id,
      x: keyboard ? rect.left + 24 : event.clientX,
      y: keyboard ? rect.top + 24 : event.clientY,
      keyboard,
      anchor,
    });
  };

  const closeMenu = useCallback(() => {
    // Der Fokus kehrt zur Karte zurück (sofern es sie noch gibt).
    const anchor = menuRef.current?.anchor;
    setMenu(null);
    if (anchor?.isConnected) anchor.focus({ preventScroll: true });
  }, []);

  const runMenuAction = (id: string, action: GameMenuAction) => {
    const game = gamesRef.current.find((g) => g.id === id);
    closeMenu();
    if (!game) return;
    switch (action) {
      case 'play':
        void handlePlayId(id);
        break;
      case 'stop':
      case 'stopAgain':
        void requestStop(id);
        break;
      case 'forceStop':
        setDialog({ kind: 'force', gameId: id });
        break;
      case 'install':
      case 'retry':
      case 'update':
        void handleInstall(id);
        break;
      case 'showDownload':
        setTab('downloads');
        setSelectedId(null);
        break;
      case 'details':
        setSelectedId(id);
        break;
      case 'openFolder':
        void handleOpenFolder(id);
        break;
      case 'verify':
        // Fortschritt und Ergebnis der Prüfung stehen in der Spielansicht.
        setSelectedId(id);
        void handleVerify(id);
        break;
      case 'cancelVerify':
        void handleCancelVerify(id);
        break;
      case 'edit':
        setEditing({ mode: 'edit', game });
        break;
      case 'uninstall':
        setDialog({ kind: 'uninstall', gameId: id });
        break;
      case 'remove':
        setDialog({ kind: 'remove', gameId: id });
        break;
    }
  };

  const handleVerify = async (id: string) => {
    setVerify({ gameId: id, phase: 'running', progress: null, cancelling: false });
    try {
      const report = await api.verifyGame(id);
      setVerify({ gameId: id, phase: 'done', report });
    } catch (err) {
      const message = errorMessage(err);
      // Selbst abgebrochen (oder von einer startenden Installation beendet): kein Fehler.
      setVerify(message === VERIFY_CANCELLED ? null : { gameId: id, phase: 'error', message });
    }
  };

  const handleCancelVerify = async (id: string) => {
    setVerify((prev) => (prev && prev.phase === 'running' && prev.gameId === id ? { ...prev, cancelling: true } : prev));
    try {
      await api.cancelVerify(id);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const handleRepair = async (id: string) => {
    try {
      await api.repairGame(id);
      setVerify((prev) => (prev?.gameId === id ? null : prev));
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const handleOpenFolder = async (id: string) => {
    try {
      await api.openGameFolder(id);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const handleSetAutoUpdate = async (id: string, enabled: boolean) => {
    try {
      const updated = await api.setAutoUpdate(id, enabled);
      setGames((prev) => prev.map((g) => (g.id === id ? updated : g)));
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  const handleInstall = async (id: string) => {
    try {
      await api.installGame(id);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  // Installation direkt aus dem Store: Legt Bibliothekseintrag an, lädt Cover, startet Download.
  const handleStoreInstall = async (entry: CatalogEntry) => {
    try {
      let existingGame = games.find(
        (g) =>
          g.repo &&
          g.repo.owner.toLowerCase() === entry.owner.toLowerCase() &&
          g.repo.name.toLowerCase() === entry.name.toLowerCase()
      );

      let targetId = existingGame?.id;
      if (!existingGame) {
        let localCoverPath: string | null = null;
        if (entry.coverUrl) {
          try {
            localCoverPath = await api.importCoverFromUrl(entry.coverUrl);
          } catch (err) {
            console.warn('[store] Cover-Download nicht möglich:', err);
          }
        }

        const created = await api.addGame({
          title: entry.title,
          description: entry.description,
          exePath: '',
          args: '',
          workingDir: null,
          coverPath: localCoverPath,
          repo: {
            owner: entry.owner,
            name: entry.name,
            assetPattern: entry.assetPattern ?? null,
          },
        });
        targetId = created.id;
        const updatedList = await api.listGames();
        setGames(updatedList);
      }

      if (!targetId) return;

      await api.installGame(targetId);
    } catch (err) {
      setError(errorMessage(err));
    }
  };

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <img className="brand__mark" src="/favicon.svg" alt="" width={44} height={44} />
          <div className="brand__text">
            <div className="brand__studio">Grimoire Interactive</div>
            <div className="brand__name">
              Launcher{appVersion ? <span className="brand__version">v{appVersion}</span> : null}
            </div>
          </div>
        </div>

        <nav className="sidebar__nav" aria-label="Hauptnavigation">
          <button
            type="button"
            className={`nav-btn ${tab === 'library' ? 'nav-btn--active' : ''}`}
            aria-current={tab === 'library' ? 'page' : undefined}
            onClick={() => {
              setTab('library');
              setSelectedId(null);
            }}
          >
            <LibraryIcon /> Bibliothek
          </button>
          <button
            type="button"
            className={`nav-btn ${tab === 'store' ? 'nav-btn--active' : ''}`}
            aria-current={tab === 'store' ? 'page' : undefined}
            onClick={() => {
              setTab('store');
              setSelectedId(null);
              setStoreReset((n) => n + 1);
              setStoreReset((n) => n + 1);
            }}
          >
            <StoreIcon /> Store
          </button>
          {SHOP_VISIBLE && (
            <button
              type="button"
              className={`nav-btn ${tab === 'shop' ? 'nav-btn--active' : ''}`}
              aria-current={tab === 'shop' ? 'page' : undefined}
              onClick={() => {
                setTab('shop');
                setSelectedId(null);
              }}
            >
              <ShopIcon /> Shop
            </button>
          )}
          <button
            type="button"
            className={`nav-btn ${tab === 'downloads' ? 'nav-btn--active' : ''}`}
            aria-current={tab === 'downloads' ? 'page' : undefined}
            onClick={() => {
              setTab('downloads');
              setSelectedId(null);
            }}
          >
            <DownloadIcon /> Downloads
            {downloads.length > 0 && (
              <span className="nav-btn__badge" aria-label={`${downloads.length} ${downloads.length === 1 ? 'Eintrag' : 'Einträge'}`}>
                {downloads.length}
              </span>
            )}
          </button>
          <button
            type="button"
            className={`nav-btn ${tab === 'settings' ? 'nav-btn--active' : ''}`}
            aria-current={tab === 'settings' ? 'page' : undefined}
            onClick={() => {
              setTab('settings');
              setSelectedId(null);
            }}
          >
            <SettingsIcon /> Einstellungen
          </button>
        </nav>

        <div className="app__status">
          {activeDownload && (
            <button
              type="button"
              className="side-dl"
              onClick={() => {
                setTab('downloads');
                setSelectedId(null);
              }}
              aria-label={`Download ${activeDownloadGame?.title ?? ''} anzeigen`}
            >
              <span className="side-dl__title">{activeDownloadGame?.title ?? 'Download'}</span>
              <span className={`dl-bar${activePercent === null || activeDownload.state !== 'downloading' ? ' dl-bar--busy' : ''}`} aria-hidden="true">
                <span className="dl-bar__fill" style={{ display: 'block', width: `${activePercent ?? 100}%` }} />
              </span>
              <span className="side-dl__meta">
                {activeDownload.state === 'downloading' ? (
                  <>
                    <span>{activePercent !== null ? `${activePercent} %` : 'Lädt…'}</span>
                    <span>{formatSpeed(activeDownload.speedBps)}</span>
                  </>
                ) : (
                  <span>{stateLabel(activeDownload)}</span>
                )}
              </span>
            </button>
          )}
          {runningGame ? (
            <button
              type="button"
              className="app__live app__live--link"
              onClick={() => {
                setTab('library');
                setSelectedId(runningGame.id);
              }}
              title="Zum laufenden Spiel (dort lässt es sich beenden)"
            >
              <span className="pulse" />
              {runningGame.title} läuft
            </button>
          ) : games.length > 0 ? (
            <span className="app__summary">
              {games.length} {games.length === 1 ? 'Spiel' : 'Spiele'} · {formatPlaytime(totalSeconds)}
            </span>
          ) : null}
        </div>
      </aside>

      <div className="app__content">
      <UpdateBanner blocked={Boolean(tracking) || downloads.some(isBusy)} />

      {error && (
        <div className="alert alert--toast" role="alert">
          {error}
          <button type="button" className="alert__close" onClick={() => setError(null)} aria-label="Meldung schließen">
            ×
          </button>
        </div>
      )}

      {notice && !error && (
        <div className="alert alert--toast alert--ok" role="status">
          {notice}
          <button type="button" className="alert__close" onClick={() => setNotice(null)} aria-label="Meldung schließen">
            ×
          </button>
        </div>
      )}

      <main className="app__main">
        {!loaded ? (
          <SkeletonGrid label="Bibliothek wird geladen…" />
        ) : tab === 'settings' ? (
          <Settings appVersion={appVersion} onError={setError} />
        ) : tab === 'downloads' ? (
          <Downloads
            downloads={downloads}
            games={games}
            completed={completed}
            speedHistory={speedHistory}
            gameRunning={Boolean(tracking)}
            onOpenGame={(id) => {
              setTab('library');
              setSelectedId(id);
            }}
            onPlay={handlePlayId}
            onClearCompleted={() => setCompleted([])}
            onOpenStore={() => {
              setTab('store');
              setStoreReset((n) => n + 1);
            }}
            onError={setError}
          />
        ) : tab === 'shop' && SHOP_VISIBLE ? (
          <ShopPage api={shopApi} purchasesEnabled={SHOP_PURCHASES_ENABLED} online onError={setError} />
        ) : tab === 'store' ? (
          <Store
            games={games}
            downloads={downloads}
            onOpenDownloads={() => setTab('downloads')}
            latestTags={latestTags}
            resetSignal={storeReset}
            onInstallStoreGame={handleStoreInstall}
            onOpenGame={(id) => {
              setTab('library');
              setSelectedId(id);
            }}
            onError={setError}
          />
        ) : selected ? (
          <GameDetail
            key={selected.id}
            game={selected}
            running={tracking}
            download={downloadOf(selected.id)}
            verify={verify?.gameId === selected.id ? verify : null}
            verifyBusyElsewhere={Boolean(verify && verify.phase === 'running' && verify.gameId !== selected.id)}
            onAskUninstall={() => setDialog({ kind: 'uninstall', gameId: selected.id })}
            stop={stopOf(selected.id)}
            onRequestStop={() => void requestStop(selected.id)}
            onAskForceStop={() => setDialog({ kind: 'force', gameId: selected.id })}
            onVerify={() => void handleVerify(selected.id)}
            onCancelVerify={() => void handleCancelVerify(selected.id)}
            onDismissVerify={() => setVerify(null)}
            onRepair={() => void handleRepair(selected.id)}
            latestTag={latestTags[selected.id] ?? null}
            onSetAutoUpdate={(enabled) => handleSetAutoUpdate(selected.id, enabled)}
            onOpenDownloads={() => {
              setTab('downloads');
              setSelectedId(null);
            }}
            onBack={() => setSelectedId(null)}
            onPlay={() => void handlePlayId(selected.id)}
            onInstall={() => void handleInstall(selected.id)}
            onEdit={() => setEditing({ mode: 'edit', game: selected })}
            onAskRemove={() => setDialog({ kind: 'remove', gameId: selected.id })}
            onOpenFolder={() => void handleOpenFolder(selected.id)}
          />
        ) : (
          <Library
            games={games}
            running={tracking}
            latestTags={latestTags}
            onOpen={setSelectedId}
            onPlay={handlePlayId}
            onAdd={() => setEditing({ mode: 'add' })}
            onMenu={openMenu}
            stoppingId={stop?.phase === 'requested' && tracking?.gameId === stop.gameId ? stop.gameId : null}
          />
        )}
      </main>

      </div>

      {menuGame && menu && (
        <ContextMenu
          key={`${menu.gameId}:${menu.x}:${menu.y}`}
          x={menu.x}
          y={menu.y}
          title={menuGame.title}
          entries={menuEntries}
          keyboard={menu.keyboard}
          onSelect={(action) => runMenuAction(menuGame.id, action as GameMenuAction)}
          onClose={closeMenu}
        />
      )}

      {dialogGame && dialog && (
        <GameActionDialog
          key={`${dialog.kind}:${dialog.gameId}`}
          game={dialogGame}
          kind={dialog.kind}
          onConfirm={() => confirmAction(dialog.kind, dialog.gameId)}
          onClose={() => setDialog(null)}
        />
      )}

      {editing && (
        <GameForm
          game={editing.mode === 'edit' ? editing.game : null}
          onSave={handleSave}
          onClose={() => setEditing(null)}
        />
      )}
    </div>
  );
}

export default App;
