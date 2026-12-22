import { useEffect, useMemo, useState } from 'react';
import './shop.css';
import type { ShopApi, ShopItem } from './types';

const eur = (cents: number) => (cents / 100).toLocaleString('de-DE', { style: 'currency', currency: 'EUR' });

interface Props {
  api: ShopApi;
  /** Solange der Server-Teil nicht live ist, sind Käufe aus (Schalter in `index.ts`). */
  purchasesEnabled: boolean;
  /** Käufe laufen nur online und nur mit bestätigtem Konto (siehe Spiel-Anmeldung). */
  online: boolean;
  onError: (message: string) => void;
}

export function ShopPage({ api, purchasesEnabled, online, onError }: Props) {
  const [items, setItems] = useState<ShopItem[] | null>(null);
  const [game, setGame] = useState<string>('all');

  useEffect(() => {
    let disposed = false;
    api
      .listItems()
      .then((list) => !disposed && setItems(list))
      .catch((err) => onError(err instanceof Error ? err.message : String(err)));
    return () => {
      disposed = true;
    };
  }, [api, onError]);

  const games = useMemo(() => {
    const map = new Map<string, string>();
    for (const i of items ?? []) map.set(i.gameId, i.gameTitle);
    return [...map.entries()];
  }, [items]);
  const shown = (items ?? []).filter((i) => game === 'all' || i.gameId === game);

  const buy = async (item: ShopItem) => {
    try {
      const { checkoutUrl } = await api.startCheckout(item.id);
      window.open(checkoutUrl, '_blank', 'noopener,noreferrer');
    } catch (err) {
      onError(err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <section className="shop" aria-labelledby="shop-title">
      <header className="shop__head">
        <h1 id="shop-title" className="shop__title">Shop</h1>
        <p className="shop__sub">Kosmetik für deine Spiele. Alles, was du kaufst, gehört deinem Konto und ist in jedem Start sofort da.</p>
      </header>

      {!purchasesEnabled && (
        <p className="shop__notice" role="status">Vorschau: Der Shop ist noch nicht freigeschaltet. Käufe sind noch nicht möglich.</p>
      )}
      {purchasesEnabled && !online && (
        <p className="shop__notice" role="status">Du bist offline. Käufe sind nur mit Verbindung möglich.</p>
      )}

      <div className="shop__filters" role="group" aria-label="Spiel filtern">
        <button type="button" className={`chip ${game === 'all' ? 'chip--active' : ''}`} onClick={() => setGame('all')}>Alle</button>
        {games.map(([id, title]) => (
          <button key={id} type="button" className={`chip ${game === id ? 'chip--active' : ''}`} onClick={() => setGame(id)}>
            {title}
          </button>
        ))}
      </div>

      <ul className="shop__grid">
        {shown.map((item) => (
          <li key={item.id} className="shop-card">
            <div className="shop-card__art" style={{ background: `linear-gradient(145deg, ${item.tint[0]}, ${item.tint[1]})` }} aria-hidden="true">
              <span className="shop-card__game">{item.gameTitle}</span>
            </div>
            <div className="shop-card__body">
              <h2 className="shop-card__title">{item.title}</h2>
              <p className="shop-card__desc">{item.description}</p>
              <ul className="shop-card__list">
                {item.contents.map((c) => (
                  <li key={c}>{c}</li>
                ))}
              </ul>
              <div className="shop-card__foot">
                <span className="shop-card__price">{eur(item.priceCents)}</span>
                {item.owned ? (
                  <span className="shop-card__owned">✓ In deinem Konto</span>
                ) : (
                  <button type="button" className="btn btn--primary" disabled={!purchasesEnabled || !online} onClick={() => void buy(item)}>
                    {purchasesEnabled ? 'Kaufen' : 'Bald verfügbar'}
                  </button>
                )}
              </div>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
