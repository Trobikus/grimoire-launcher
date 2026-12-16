import { isPermissionGranted, requestPermission, sendNotification } from '@tauri-apps/plugin-notification';
import { api } from './api';

const STORAGE_KEY = 'grimoire.notified';

function readNotified(): Set<string> {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return new Set(raw ? (JSON.parse(raw) as string[]) : []);
  } catch {
    return new Set();
  }
}

/**
 * Zeigt eine Desktop-Benachrichtigung, aber nur
 * - wenn sie in den Einstellungen an ist,
 * - wenn das Launcher-Fenster gerade nicht im Vordergrund ist (sonst genügen Badge und Banner) und
 * - höchstens einmal pro `key` (z. B. Spiel-ID plus Version), auch über Neustarts hinweg.
 * Fehler (z. B. keine Berechtigung, Entwicklungsmodus) bleiben still.
 */
export async function notifyOnce(key: string, title: string, body: string): Promise<void> {
  try {
    if (document.hasFocus()) return;
    const notified = readNotified();
    if (notified.has(key)) return;
    const settings = await api.getSettings();
    if (!settings.notifications) return;

    let granted = await isPermissionGranted();
    if (!granted) granted = (await requestPermission()) === 'granted';
    if (!granted) return;

    sendNotification({ title, body });
    notified.add(key);
    // Nur die letzten 200 Schlüssel behalten, damit der Speicher nicht endlos wächst.
    localStorage.setItem(STORAGE_KEY, JSON.stringify([...notified].slice(-200)));
  } catch (err) {
    console.info('[notify] Benachrichtigung nicht möglich:', err);
  }
}
