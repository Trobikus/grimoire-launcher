import { useState } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import type { Game } from '../types';

const PLACEHOLDER_TONES = [
  'linear-gradient(145deg, #3b2a7a, #1d1640)',
  'linear-gradient(145deg, #1f4e6e, #122036)',
  'linear-gradient(145deg, #6e2a5a, #2a1226)',
  'linear-gradient(145deg, #2a6e4a, #102a1e)',
  'linear-gradient(145deg, #7a5a2a, #2e2212)',
];

function toneFor(id: string): string {
  let hash = 0;
  for (const ch of id) hash = (hash * 31 + ch.charCodeAt(0)) >>> 0;
  return PLACEHOLDER_TONES[hash % PLACEHOLDER_TONES.length];
}

interface CoverProps {
  game?: Game | null;
  title?: string;
  coverPath?: string | null;
  coverUrl?: string | null;
  id?: string;
  className?: string;
}

/** Deckbild eines Spiels; ohne Bild ein farbiges Platzhalter-Panel mit Anfangsbuchstabe. */
export function Cover({ game, title, coverPath, coverUrl, id, className }: CoverProps) {
  const [loadError, setLoadError] = useState(false);
  const cls = className ? `cover ${className}` : 'cover';

  const effectiveTitle = title ?? game?.title ?? '';
  const effectivePath = coverPath ?? game?.coverPath;
  const effectiveUrl = coverUrl;
  const effectiveId = id ?? game?.id ?? effectiveTitle;

  if (effectivePath && !loadError) {
    return (
      <img
        className={cls}
        src={convertFileSrc(effectivePath)}
        alt=""
        draggable={false}
        onError={() => setLoadError(true)}
      />
    );
  }

  if (effectiveUrl && !loadError) {
    return (
      <img
        className={cls}
        src={effectiveUrl}
        alt=""
        draggable={false}
        onError={() => setLoadError(true)}
      />
    );
  }

  return (
    <div className={`${cls} cover--placeholder`} style={{ background: toneFor(effectiveId) }} aria-hidden="true">
      <span>{(effectiveTitle.trim().charAt(0) || '?').toUpperCase()}</span>
    </div>
  );
}
