import { useEffect, useState } from 'react';
import './Settings.css';
import { api, errorMessage } from '../api';
import { useAuth } from '../auth';
import type { GameStartAction, Settings as SettingsData } from '../types';
import { limitOptionsFor } from '../downloads';

interface Props {
  appVersion: string | null;
  onError: (message: string) => void;
}

const GAME_START_OPTIONS: Array<{ value: GameStartAction; label: string }> = [
  { value: 'keep', label: 'Launcher geöffnet lassen' },
  { value: 'minimize', label: 'Launcher minimieren' },
  { value: 'tray', label: 'Launcher in den Tray verstecken' },
];

export function Settings({ appVersion, onError }: Props) {
  const [settings, setSettings] = useState<SettingsData | null>(null);
  const [autostart, setAutostart] = useState<boolean | null>(null);
  const { account, logout } = useAuth();

  useEffect(() => {
    let disposed = false;
    api
      .getSettings()
      .then((value) => !disposed && setSettings(value))
      .catch((err) => onError(errorMessage(err)));
    // Autostart ist nicht überall verfügbar (z. B. Entwicklungsbuild); dann bleibt der Schalter gesperrt.
    api
      .getAutostart()
      .then((value) => !disposed && setAutostart(value))
      .catch(() => undefined);
    return () => {
      disposed = true;
    };
  }, [onError]);

  const update = async (patch: Partial<SettingsData>) => {
    if (!settings) return;
    const next = { ...settings, ...patch };
    setSettings(next);
    try {
      setSettings(await api.setSettings(next));
    } catch (err) {
      // Ungültige Eingabe (z. B. Ordner nicht beschreibbar): alten Stand wiederherstellen.
      setSettings(settings);
      onError(errorMessage(err));
    }
  };

  const chooseFolder = async () => {
    try {
      const folder = await api.pickFolder();
      if (folder) await update({ installDir: folder });
    } catch (err) {
      onError(errorMessage(err));
    }
  };

  const toggleAutostart = async (enabled: boolean) => {
    try {
      setAutostart(await api.setAutostart(enabled));
    } catch (err) {
      onError(errorMessage(err));
    }
  };

  if (!settings) return <p className="muted">Einstellungen werden geladen…</p>;

  return (
    <section className="settings" aria-labelledby="settings-title">
      <h1 id="settings-title" className="settings__title">
        Einstellungen
      </h1>

      <div className="settings__group">
        <h2 className="settings__heading">Konto</h2>
        <div className="settings__row settings__row--static">
          <span className="settings__text">
            <span className="settings__label">Angemeldet als {account.displayName ?? account.username}</span>
            <span className="settings__hint">
              {account.offline
                ? 'Offline: Die Anmeldung wird bestätigt, sobald der Launcher wieder eine Verbindung hat.'
                : `Grimoire-Konto ${account.username}`}
            </span>
          </span>
          <span className="settings__actions">
            <button type="button" className="btn" onClick={() => void logout().catch((err) => onError(errorMessage(err)))}>
              Abmelden
            </button>
          </span>
        </div>
      </div>

      <div className="settings__group">
        <h2 className="settings__heading">Start und Fenster</h2>

        <label className="settings__row">
          <span className="settings__text">
            <span className="settings__label">Mit dem Computer starten</span>
            <span className="settings__hint">Der Launcher startet unauffällig im Tray, sobald du dich anmeldest.</span>
          </span>
          <input
            type="checkbox"
            checked={autostart === true}
            disabled={autostart === null}
            onChange={(e) => void toggleAutostart(e.target.checked)}
          />
        </label>

        <label className="settings__row">
          <span className="settings__text">
            <span className="settings__label">Beim Schließen im Tray weiterlaufen</span>
            <span className="settings__hint">
              Das Fenster wird nur versteckt. Über das Tray-Icon kannst du es öffnen oder den Launcher beenden.
            </span>
          </span>
          <input
            type="checkbox"
            checked={settings.closeToTray}
            onChange={(e) => void update({ closeToTray: e.target.checked })}
          />
        </label>

        <label className="settings__row">
          <span className="settings__text">
            <span className="settings__label">Über neue Versionen benachrichtigen</span>
            <span className="settings__hint">
              Meldung auf dem Desktop bei Spiel- und Launcher-Updates, solange das Fenster nicht im Vordergrund ist.
            </span>
          </span>
          <input
            type="checkbox"
            checked={settings.notifications}
            onChange={(e) => void update({ notifications: e.target.checked })}
          />
        </label>

        <label className="settings__row">
          <span className="settings__text">
            <span className="settings__label">Wenn ein Spiel startet</span>
            <span className="settings__hint">Die Spielzeit wird in jedem Fall weitergemessen.</span>
          </span>
          <select
            value={settings.onGameStart}
            onChange={(e) => void update({ onGameStart: e.target.value as GameStartAction })}
          >
            {GAME_START_OPTIONS.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </label>
      </div>

      <div className="settings__group">
        <h2 className="settings__heading">Spiele</h2>

        <div className="settings__row settings__row--static">
          <span className="settings__text">
            <span className="settings__label">Installationsordner</span>
            <span className="settings__hint">
              {settings.installDir ? (
                <code className="settings__path">{settings.installDir}</code>
              ) : (
                'Standard: im Datenordner des Launchers'
              )}
            </span>
            <span className="settings__hint">
              Gilt für neue Installationen. Bereits installierte Spiele bleiben an ihrem Ort.
            </span>
          </span>
          <span className="settings__actions">
            <button type="button" className="btn" onClick={() => void chooseFolder()}>
              Ändern…
            </button>
            {settings.installDir && (
              <button type="button" className="btn" onClick={() => void update({ installDir: null })}>
                Zurücksetzen
              </button>
            )}
          </span>
        </div>
      </div>

      <div className="settings__group">
        <h2 className="settings__heading">Downloads</h2>

        <label className="settings__row">
          <span className="settings__text">
            <span className="settings__label">Download-Geschwindigkeit begrenzen</span>
            <span className="settings__hint">
              Lässt Bandbreite für anderes frei. Gilt sofort, auch für einen laufenden Download.
            </span>
          </span>
          <select
            value={settings.downloadLimitKbps}
            onChange={(e) => void update({ downloadLimitKbps: Number(e.target.value) })}
          >
            {limitOptionsFor(settings.downloadLimitKbps).map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </label>
      </div>

      <div className="settings__group">
        <h2 className="settings__heading">Über</h2>
        <p className="settings__about">
          Grimoire Launcher{appVersion ? ` ${appVersion}` : ''} · Updates kommen automatisch über die GitHub-Releases.
        </p>
      </div>
    </section>
  );
}
