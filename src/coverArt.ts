import ashenCrown from './assets/covers/ashen-crown.webp';
import archiv from './assets/covers/archiv-des-vergessens.webp';
import thalmyra from './assets/covers/thalmyra.webp';

/** Mitgelieferte Cover für die eigenen Spiele. */
const BUNDLED: Array<{ match: RegExp; src: string }> = [
  { match: /ashen[\s_-]*crown/i, src: ashenCrown },
  { match: /archiv[\s_-]*des[\s_-]*vergessen/i, src: archiv },
  { match: /thalmyra/i, src: thalmyra },
];

/** Liefert das mitgelieferte Cover, wenn Titel oder Repo-Name zu einem bekannten Spiel passen. */
export function bundledCover(...names: Array<string | null | undefined>): string | null {
  for (const name of names) {
    if (!name) continue;
    const hit = BUNDLED.find((b) => b.match.test(name));
    if (hit) return hit.src;
  }
  return null;
}
