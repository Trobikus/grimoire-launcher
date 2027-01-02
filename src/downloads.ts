/** Gemeinsame Helfer für die Download-Anzeige (Download-Seite, Spieldetail, Store, Seitenleiste). */
import type { DownloadItem, DownloadState } from './types';

/** Zustände, in denen der Eintrag gerade bearbeitet wird (es lädt, prüft oder installiert). */
const ACTIVE: readonly DownloadState[] = ['preparing', 'downloading', 'verifying', 'installing'];

export function isActive(item: DownloadItem): boolean {
  return ACTIVE.includes(item.state);
}

/** Der Eintrag ist unterwegs (läuft, wartet oder pausiert) – also nicht gescheitert. */
export function isPending(item: DownloadItem | null | undefined): item is DownloadItem {
  return Boolean(item) && item!.state !== 'failed';
}

/** Der Eintrag läuft oder startet von selbst: Solange darf sich der Launcher nicht selbst aktualisieren. */
export function isBusy(item: DownloadItem): boolean {
  return isActive(item) || item.state === 'queued';
}

/** Fortschritt in Prozent (0–100) oder null, solange die Gesamtgröße unbekannt ist. */
export function percentOf(item: DownloadItem | null | undefined): number | null {
  if (!item || !item.total) return null;
  return Math.min(100, Math.floor((item.downloaded / item.total) * 100));
}

export function stateLabel(item: DownloadItem): string {
  switch (item.state) {
    case 'queued':
      return 'In der Warteschlange';
    case 'preparing':
      return 'Wird vorbereitet…';
    case 'downloading':
      return 'Wird heruntergeladen';
    case 'paused':
      return item.waitsForGame ? 'Wartet auf Spielende' : 'Pausiert';
    case 'verifying':
      return 'Wird geprüft…';
    case 'installing':
      return 'Wird installiert…';
    case 'failed':
      return 'Fehlgeschlagen';
  }
}

/** Auswahl für das Bandbreitenlimit in KB/s (0 = unbegrenzt). */
export const LIMIT_OPTIONS: ReadonlyArray<{ value: number; label: string }> = [
  { value: 0, label: 'Unbegrenzt' },
  { value: 512, label: '512 KB/s' },
  { value: 1024, label: '1 MB/s' },
  { value: 2048, label: '2 MB/s' },
  { value: 5120, label: '5 MB/s' },
  { value: 10240, label: '10 MB/s' },
  { value: 25600, label: '25 MB/s' },
  { value: 51200, label: '50 MB/s' },
];

/** Die Auswahl, ergänzt um einen gespeicherten Wert, der nicht in der Liste steht. */
export function limitOptionsFor(current: number): ReadonlyArray<{ value: number; label: string }> {
  if (LIMIT_OPTIONS.some((option) => option.value === current)) return LIMIT_OPTIONS;
  const label = current >= 1024 ? `${new Intl.NumberFormat('de-DE', { maximumFractionDigits: 1 }).format(current / 1024)} MB/s` : `${current} KB/s`;
  return [...LIMIT_OPTIONS, { value: current, label }].sort((a, b) => a.value - b.value);
}
