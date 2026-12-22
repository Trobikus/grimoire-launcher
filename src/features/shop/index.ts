/**
 * Shop-Modul des Launchers (Kosmetik-Packs). Alles Shop-Spezifische liegt in diesem Ordner:
 *  - types.ts      Datenform und die Schnittstelle `ShopApi` zum Server
 *  - sampleApi.ts  Beispieldaten für die Vorschau (später durch die echte Umsetzung ersetzen)
 *  - ShopPage.tsx / shop.css  die Seite
 * Die App kennt nur diese Datei. Ausgeschaltet (Standard) taucht der Shop weder in der Navigation noch im Bundle-Verhalten auf.
 */
export { ShopPage } from './ShopPage';
export { sampleShopApi as shopApi } from './sampleApi';
export type { ShopApi, ShopItem } from './types';

/** Navigationseintrag nur sichtbar, wenn beim Bau `VITE_SHOP=1` gesetzt ist. Release-Builds setzen das nicht. */
export const SHOP_VISIBLE = import.meta.env.VITE_SHOP === '1';
/** Kaufen bleibt aus, bis Worker und Zahlungsanbieter live sind (eigener Schalter, später per Server-Antwort). */
export const SHOP_PURCHASES_ENABLED = false;
