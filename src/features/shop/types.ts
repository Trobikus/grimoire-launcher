/** Ein Kosmetik-Artikel im Shop. Preis nur zur Anzeige: Abgerechnet wird immer der Preis, den der Server kennt. */
export interface ShopItem {
  id: string;
  /** Spiel, zu dem der Artikel gehört (Produkt-ID, z. B. "grimoire.ashen-crown"). */
  gameId: string;
  gameTitle: string;
  title: string;
  description: string;
  /** Preis in Cent (EUR). */
  priceCents: number;
  /** Farbverlauf für das Platzhalterbild, bis es echte Bilder gibt. */
  tint: [string, string];
  /** Enthaltene Dinge, nur zur Anzeige. */
  contents: string[];
  owned: boolean;
}

/**
 * Schnittstelle zwischen Oberfläche und Server. Die Oberfläche kennt nur diese zwei Aufrufe;
 * der echte Zugriff (Worker `/api/market/...`) kommt später als zweite Umsetzung dazu.
 */
export interface ShopApi {
  listItems(): Promise<ShopItem[]>;
  /** Startet den Kauf: liefert die Bezahlseite, die im Systembrowser geöffnet wird. Nie Zahlungsdaten im Launcher. */
  startCheckout(itemId: string): Promise<{ checkoutUrl: string }>;
}
