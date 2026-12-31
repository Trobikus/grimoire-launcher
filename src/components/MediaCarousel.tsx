import { useCallback, useEffect, useRef, useState } from 'react';
import type { StoreMedia } from '../storePages';
import { isAllowedVideoSrc } from '../storePages';
import { useFocusTrap } from '../hooks/useFocusTrap';

/** Sekunden, nach denen das Karussell von selbst weiterblättert. */
const AUTO_ADVANCE_MS = 6000;

interface MediaCarouselProps {
  media: StoreMedia[];
  /** Spieltitel, für die Beschriftung der Bedienelemente. */
  title: string;
}

function prefersReducedMotion(): boolean {
  return typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/**
 * Bilderkarussell der Shopseite: große Bühne, Pfeile, Vorschauleiste und Großansicht.
 * Blättert von selbst weiter, solange niemand damit arbeitet und kein Trailer läuft.
 */
export function MediaCarousel({ media, title }: MediaCarouselProps) {
  const items = media.filter((m) => m.type === 'image' || isAllowedVideoSrc(m.src));
  const [index, setIndex] = useState(0);
  const [paused, setPaused] = useState(false);
  const [videoActive, setVideoActive] = useState(false);
  const [zoomed, setZoomed] = useState(false);
  const thumbsRef = useRef<HTMLDivElement>(null);

  const count = items.length;
  const current = items[Math.min(index, count - 1)];

  const go = useCallback(
    (next: number) => {
      if (count === 0) return;
      setVideoActive(false);
      setIndex(((next % count) + count) % count);
    },
    [count],
  );

  // Selbstständiges Weiterblättern; hält an bei Maus/Fokus, laufendem Trailer, Großansicht und „weniger Bewegung“.
  useEffect(() => {
    if (count < 2 || paused || videoActive || zoomed || prefersReducedMotion()) return;
    const timer = window.setTimeout(() => go(index + 1), AUTO_ADVANCE_MS);
    return () => window.clearTimeout(timer);
  }, [count, paused, videoActive, zoomed, index, go]);

  // Aktives Vorschaubild in den sichtbaren Bereich der Leiste holen (ohne die Seite zu verschieben).
  useEffect(() => {
    const strip = thumbsRef.current;
    const active = strip?.children[index] as HTMLElement | undefined;
    if (!strip || !active) return;
    const left = active.offsetLeft - (strip.clientWidth - active.clientWidth) / 2;
    strip.scrollTo({ left, behavior: prefersReducedMotion() ? 'auto' : 'smooth' });
  }, [index]);

  if (!current) return null;

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowLeft') {
      e.preventDefault();
      go(index - 1);
    } else if (e.key === 'ArrowRight') {
      e.preventDefault();
      go(index + 1);
    }
  };

  return (
    <div
      className="carousel"
      role="group"
      aria-roledescription="Karussell"
      aria-label={`Bilder zu ${title}`}
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => setPaused(false)}
      onFocus={() => setPaused(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setPaused(false);
      }}
      onKeyDown={onKeyDown}
    >
      <div className="carousel__stage">
        {current.type === 'video' ? (
          <video
            key={current.src}
            className="carousel__media"
            src={current.src}
            poster={current.poster}
            controls
            preload="metadata"
            aria-label={current.alt}
            onPlay={() => setVideoActive(true)}
            onEnded={() => setVideoActive(false)}
          />
        ) : (
          <button
            type="button"
            className="carousel__zoom"
            onClick={() => setZoomed(true)}
            aria-label={`${current.alt} – vergrößern`}
          >
            <img key={current.src} className="carousel__media" src={current.src} alt={current.alt} draggable={false} />
          </button>
        )}

        {count > 1 && (
          <>
            <button type="button" className="carousel__arrow carousel__arrow--prev" onClick={() => go(index - 1)} aria-label="Vorheriges Bild">
              ‹
            </button>
            <button type="button" className="carousel__arrow carousel__arrow--next" onClick={() => go(index + 1)} aria-label="Nächstes Bild">
              ›
            </button>
          </>
        )}
      </div>

      <div className="carousel__meta" aria-live="polite">
        <span className="carousel__caption">{current.caption ?? ''}</span>
        <span className="carousel__counter">
          {index + 1} / {count}
        </span>
      </div>

      {count > 1 && (
        <div className="carousel__thumbs" ref={thumbsRef}>
          {items.map((item, i) => (
            <button
              key={item.src}
              type="button"
              className={`carousel__thumb ${i === index ? 'carousel__thumb--active' : ''}`}
              onClick={() => go(i)}
              aria-label={`${item.type === 'video' ? 'Trailer' : 'Bild'} ${i + 1}: ${item.alt}`}
              aria-current={i === index ? 'true' : undefined}
            >
              <img src={item.type === 'video' ? item.poster : item.src} alt="" draggable={false} loading="lazy" />
              {item.type === 'video' && (
                <span className="carousel__play" aria-hidden="true">
                  ▶
                </span>
              )}
            </button>
          ))}
        </div>
      )}

      {zoomed && current.type === 'image' && (
        <Lightbox
          src={current.src}
          alt={current.alt}
          caption={current.caption}
          position={`${index + 1} / ${count}`}
          onPrev={count > 1 ? () => go(index - 1) : null}
          onNext={count > 1 ? () => go(index + 1) : null}
          onClose={() => setZoomed(false)}
        />
      )}
    </div>
  );
}

interface LightboxProps {
  src: string;
  alt: string;
  caption?: string;
  position: string;
  onPrev: (() => void) | null;
  onNext: (() => void) | null;
  onClose: () => void;
}

/** Großansicht eines Bildes über der ganzen Seite. Esc schließt, Pfeiltasten blättern. */
function Lightbox({ src, alt, caption, position, onPrev, onNext, onClose }: LightboxProps) {
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      // Nur die Großansicht schließen, nicht auch die Shopseite dahinter.
      e.preventDefault();
      e.stopPropagation();
      e.nativeEvent.stopImmediatePropagation();
      onClose();
    } else if (e.key === 'ArrowLeft' && onPrev) {
      e.preventDefault();
      e.stopPropagation();
      onPrev();
    } else if (e.key === 'ArrowRight' && onNext) {
      e.preventDefault();
      e.stopPropagation();
      onNext();
    }
  };

  return (
    <div
      className="lightbox"
      role="dialog"
      aria-modal="true"
      aria-label={alt}
      ref={ref}
      tabIndex={-1}
      onKeyDown={onKeyDown}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <button type="button" className="lightbox__close" onClick={onClose} aria-label="Großansicht schließen">
        ×
      </button>
      {onPrev && (
        <button type="button" className="carousel__arrow carousel__arrow--prev lightbox__arrow" onClick={onPrev} aria-label="Vorheriges Bild">
          ‹
        </button>
      )}
      <figure className="lightbox__figure">
        <img key={src} className="lightbox__img" src={src} alt={alt} draggable={false} />
        <figcaption className="lightbox__caption">
          <span>{caption ?? ''}</span>
          <span>{position}</span>
        </figcaption>
      </figure>
      {onNext && (
        <button type="button" className="carousel__arrow carousel__arrow--next lightbox__arrow" onClick={onNext} aria-label="Nächstes Bild">
          ›
        </button>
      )}
    </div>
  );
}
