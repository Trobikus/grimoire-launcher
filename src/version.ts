/**
 * Versionsvergleich für Spiel-Updates. Tags wie `v1.2.0`, `1.2`, `ashen-crown-v1.10.3`
 * oder `v2.0.0-beta.1` werden als SemVer gelesen; unlesbare Tags gelten bei
 * Abweichung als Update (wie bisher).
 */
type Parsed = { core: number[]; pre: string | null };

function parse(tag: string): Parsed | null {
  const match = /(\d+(?:\.\d+){0,3})(?:-([0-9A-Za-z.-]+))?/.exec(tag.trim());
  if (!match) return null;
  return { core: match[1].split('.').map(Number), pre: match[2] ?? null };
}

function comparePre(a: string | null, b: string | null): number {
  if (a === b) return 0;
  if (a === null) return 1; // Release > Vorabversion
  if (b === null) return -1;
  const pa = a.split('.');
  const pb = b.split('.');
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    if (pa[i] === undefined) return -1;
    if (pb[i] === undefined) return 1;
    const na = /^\d+$/.test(pa[i]) ? Number(pa[i]) : NaN;
    const nb = /^\d+$/.test(pb[i]) ? Number(pb[i]) : NaN;
    if (!Number.isNaN(na) && !Number.isNaN(nb)) {
      if (na !== nb) return na < nb ? -1 : 1;
    } else if (pa[i] !== pb[i]) {
      return pa[i] < pb[i] ? -1 : 1;
    }
  }
  return 0;
}

/** < 0: a älter, 0: gleich, > 0: a neuer. `null`, wenn ein Tag nicht lesbar ist. */
export function compareVersions(a: string, b: string): number | null {
  const pa = parse(a);
  const pb = parse(b);
  if (!pa || !pb) return null;
  for (let i = 0; i < Math.max(pa.core.length, pb.core.length); i++) {
    const x = pa.core[i] ?? 0;
    const y = pb.core[i] ?? 0;
    if (x !== y) return x < y ? -1 : 1;
  }
  return comparePre(pa.pre, pb.pre);
}

/** Ist `latest` ein Update gegenüber `installed`? */
export function isNewerVersion(latest: string | null | undefined, installed: string | null | undefined): boolean {
  if (!latest || !installed || latest === installed) return false;
  const cmp = compareVersions(latest, installed);
  return cmp === null ? true : cmp > 0;
}
