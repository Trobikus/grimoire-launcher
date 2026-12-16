interface SkeletonProps {
  /** Anzahl der Platzhalter-Karten. */
  count?: number;
  label?: string;
}

/** Lade-Platzhalter im Kartenraster (statt grauem "wird geladen…"-Text). */
export function SkeletonGrid({ count = 6, label = 'Wird geladen…' }: SkeletonProps) {
  return (
    <div className="skeleton-grid" role="status" aria-label={label}>
      {Array.from({ length: count }, (_, i) => (
        <div key={i} className="skeleton-card" aria-hidden="true">
          <div className="skeleton skeleton-card__cover" />
          <div className="skeleton skeleton-card__line" />
          <div className="skeleton skeleton-card__line skeleton-card__line--short" />
        </div>
      ))}
    </div>
  );
}
