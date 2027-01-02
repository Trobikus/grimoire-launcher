/** Zustand von „Dateien prüfen“ für die Oberfläche (es läuft höchstens eine Prüfung gleichzeitig). */
import type { VerifyProgress, VerifyReport } from './types';

export type VerifyView =
  | { gameId: string; phase: 'running'; progress: VerifyProgress | null; cancelling: boolean }
  | { gameId: string; phase: 'done'; report: VerifyReport }
  | { gameId: string; phase: 'error'; message: string };

const numberFormat = new Intl.NumberFormat('de-DE');

/** „1 Datei“ / „1.204 Dateien“. */
export function fileCount(count: number): string {
  return `${numberFormat.format(count)} ${count === 1 ? 'Datei' : 'Dateien'}`;
}

/** Fortschritt in Prozent (0–100), nach Datenmenge; bei lauter leeren Dateien nach Anzahl. */
export function verifyPercent(progress: VerifyProgress | null): number {
  if (!progress) return 0;
  if (progress.totalBytes > 0) return Math.min(100, Math.floor((progress.checkedBytes / progress.totalBytes) * 100));
  if (progress.totalFiles > 0) return Math.min(100, Math.floor((progress.checkedFiles / progress.totalFiles) * 100));
  return 0;
}

/** Kurze Zusammenfassung eines Schadens: „2 fehlen, 1 weicht vom Original ab“. */
export function damageSummary(report: VerifyReport): string {
  const parts: string[] = [];
  if (report.missingCount > 0) parts.push(report.missingCount === 1 ? '1 fehlt' : `${numberFormat.format(report.missingCount)} fehlen`);
  if (report.changedCount > 0) {
    parts.push(report.changedCount === 1 ? '1 weicht vom Original ab' : `${numberFormat.format(report.changedCount)} weichen vom Original ab`);
  }
  return parts.join(', ');
}
