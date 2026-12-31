import { useEffect, type ReactNode } from 'react';
import type { CatalogEntry, Game } from '../types';
import { storePageFor, type StoreMedia } from '../storePages';
import { bundledCover } from '../coverArt';
import { Cover } from './Cover';
import { MediaCarousel } from './MediaCarousel';

interface StorePageProps {
  entry: CatalogEntry;
  /** Bibliothekseintrag, falls das Spiel schon hinzugefügt wurde. */
  game: Game | null;
  /** Neueste bekannte Version, sobald die Abfrage fertig ist. */
  latestTag: string | null;
  /** Zustandsmarke, Hauptknopf und Fortschritt kommen aus dem Store, damit Karte und Seite gleich reagieren. */
  badge: ReactNode;
  action: ReactNode;
  progress: ReactNode;
  onBack: () => void;
}

/** Shopseite eines Spiels: Karussell, Kaufkasten, Beschreibung und Eckdaten. */
export function StorePage({ entry, game, latestTag, badge, action, progress, onBack }: StorePageProps) {
  const content = storePageFor(entry.name);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onBack();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onBack]);

  // Ohne eigene Inhalte bleibt das mitgelieferte Deckbild das einzige Bild.
  const fallbackCover = bundledCover(entry.title, entry.name);
  const media: StoreMedia[] =
    content?.media ?? (fallbackCover ? [{ type: 'image', src: fallbackCover, alt: `Deckbild von ${entry.title}` }] : []);
  const about = content?.about ?? (entry.description ? [entry.description] : []);
  const facts = [
    ...(content?.facts ?? []),
    { label: 'Entwickler', value: 'Grimoire Interactive' },
    ...(latestTag ? [{ label: 'Aktuelle Version', value: latestTag }] : []),
    ...(game?.install ? [{ label: 'Installiert', value: game.install.tag }] : []),
  ];

  return (
    <section className="storepage">
      <button type="button" className="detail__back storepage__back" onClick={onBack}>
        ← Zum Store
      </button>

      <header className="storepage__head">
        <h2 className="storepage__title">{entry.title}</h2>
        {content?.tagline && <p className="storepage__tagline">{content.tagline}</p>}
      </header>

      <div className="storepage__top">
        <div className="storepage__media">
          {media.length > 0 ? (
            <MediaCarousel media={media} title={entry.title} />
          ) : (
            <Cover game={game} title={entry.title} coverUrl={entry.coverUrl} className="storepage__cover-only" />
          )}
          {content?.mediaNote && <p className="storepage__note">{content.mediaNote}</p>}
        </div>

        <aside className="storepage__buy" aria-label="Installation">
          <div className="storepage__cover-wrap">
            <Cover game={game} title={entry.title} coverUrl={entry.coverUrl} coverPath={game?.coverPath} className="storepage__cover" />
            {badge}
          </div>
          {!content && entry.description && <p className="storepage__summary">{entry.description}</p>}
          {content && (
            <>
              <div className="storepage__status">{content.status}</div>
              <ul className="storepage__tags" aria-label="Schlagworte">
                {content.tags.map((tag) => (
                  <li key={tag}>{tag}</li>
                ))}
              </ul>
            </>
          )}
          {progress}
          <div className="storepage__action">{action}</div>
        </aside>
      </div>

      <div className="storepage__body">
        <div className="storepage__about">
          <h3 className="storepage__section">Über dieses Spiel</h3>
          {about.map((text) => (
            <p key={text}>{text}</p>
          ))}

          {content && content.highlights.length > 0 && (
            <>
              <h3 className="storepage__section">Das erwartet dich</h3>
              <ul className="storepage__highlights">
                {content.highlights.map((text) => (
                  <li key={text}>{text}</li>
                ))}
              </ul>
            </>
          )}
        </div>

        <aside className="storepage__facts" aria-label="Eckdaten">
          <h3 className="storepage__section">Eckdaten</h3>
          <dl>
            {facts.map((fact) => (
              <div key={fact.label} className="storepage__fact">
                <dt>{fact.label}</dt>
                <dd>{fact.value}</dd>
              </div>
            ))}
          </dl>
        </aside>
      </div>
    </section>
  );
}
