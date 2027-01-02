/** Deutsche Formatierung von Spielzeiten und Zeitstempeln (Steam-ähnlich). */

const hoursFormat = new Intl.NumberFormat('de-DE', { maximumFractionDigits: 1, minimumFractionDigits: 0 });

/** Kurzform für Karten: „42 Min.“, „3,5 Std.“ */
export function formatPlaytime(totalSeconds: number): string {
  if (totalSeconds < 60) return `${Math.max(0, Math.round(totalSeconds))} Sek.`;
  const minutes = totalSeconds / 60;
  if (minutes < 60) return `${Math.round(minutes)} Min.`;
  return `${hoursFormat.format(minutes / 60)} Std.`;
}

/** Langform für Details: „12 Std. 34 Min.“ */
export function formatPlaytimeLong(totalSeconds: number): string {
  const whole = Math.max(0, Math.round(totalSeconds));
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor((whole % 3600) / 60);
  const seconds = whole % 60;
  if (hours === 0 && minutes === 0) return `${seconds} Sek.`;
  if (hours === 0) return `${minutes} Min.`;
  if (minutes === 0) return `${hours} Std.`;
  return `${hours} Std. ${minutes} Min.`;
}

/** Laufzeit-Uhr „HH:MM:SS“ für die laufende Sitzung. */
export function formatClock(totalSeconds: number): string {
  const whole = Math.max(0, Math.floor(totalSeconds));
  const pad = (n: number) => n.toString().padStart(2, '0');
  return `${pad(Math.floor(whole / 3600))}:${pad(Math.floor((whole % 3600) / 60))}:${pad(whole % 60)}`;
}

function toDate(iso: string | null | undefined): Date | null {
  if (!iso) return null;
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? null : date;
}

function sameDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

/** „28. Nov. 2026, 14:32“ */
export function formatDateTime(iso: string | null | undefined): string {
  const date = toDate(iso);
  if (!date) return '—';
  return date.toLocaleString('de-DE', { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' });
}

/** „28. Nov. 2026“ (leer ohne gültiges Datum). */
export function formatDate(iso: string | null | undefined): string {
  const date = toDate(iso);
  if (!date) return '';
  return date.toLocaleDateString('de-DE', { day: 'numeric', month: 'short', year: 'numeric' });
}

/** „Heute, 14:32“, „Gestern, 20:05“, sonst volles Datum; „Noch nie gespielt“ ohne Datum. */
export function formatRelativeDay(iso: string | null | undefined, now: Date = new Date()): string {
  const date = toDate(iso);
  if (!date) return 'Noch nie gespielt';
  const time = date.toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' });
  if (sameDay(date, now)) return `Heute, ${time}`;
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (sameDay(date, yesterday)) return `Gestern, ${time}`;
  return formatDateTime(iso);
}

/** „heute“, „gestern“ oder „vor N Tagen“ – für die Unterzeile eines absoluten Datums. */
export function formatDaysAgo(iso: string | null | undefined, now: Date = new Date()): string {
  const date = toDate(iso);
  if (!date) return '—';
  if (sameDay(date, now)) return 'heute';
  const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const startOfDay = new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  const days = Math.round((startOfToday - startOfDay) / 86_400_000);
  if (days === 1) return 'gestern';
  if (days > 1) return `vor ${days} Tagen`;
  if (days === -1) return 'morgen';
  return `in ${-days} Tagen`;
}

/** Dateiname ohne Endung, z. B. „C:\Spiele\Nebelburg.exe“ → „Nebelburg“. */
export function titleFromPath(path: string): string {
  const file = path.split(/[\\/]/).pop() ?? '';
  return file.replace(/\.[^.]+$/, '').trim();
}

/** „1,2 MB“, „345,6 MB“ – für Download-Fortschritte. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const mb = bytes / (1024 * 1024);
  if (mb < 1) return `${(bytes / 1024).toFixed(0)} KB`;
  if (mb < 1024) return `${new Intl.NumberFormat('de-DE', { maximumFractionDigits: 1 }).format(mb)} MB`;
  return `${new Intl.NumberFormat('de-DE', { maximumFractionDigits: 2 }).format(mb / 1024)} GB`;
}

/** Ordner einer Datei (übergeordnetes Verzeichnis), wie ihn auch Rust als Standard nutzt. */
export function parentDir(path: string): string {
  const index = Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/'));
  return index > 0 ? path.slice(0, index) : '';
}

/** „3,4 MB/s“, „512 KB/s“ – Download-Geschwindigkeit. */
export function formatSpeed(bytesPerSecond: number): string {
  return `${formatBytes(Math.max(0, Math.round(bytesPerSecond)))}/s`;
}

/** Restzeit: „45 Sek.“, „3 Min.“, „1 Std. 20 Min.“ */
export function formatEta(seconds: number): string {
  const whole = Math.max(0, Math.round(seconds));
  if (whole < 60) return `${Math.max(1, whole)} Sek.`;
  const minutes = Math.round(whole / 60);
  if (minutes < 60) return `${minutes} Min.`;
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return rest === 0 ? `${hours} Std.` : `${hours} Std. ${rest} Min.`;
}
