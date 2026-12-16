import { useState } from 'react';
import { convertFileSrc } from '@tauri-apps/api/core';
import type { Game } from '../types';
import { bundledCover } from '../coverArt';

const PLACEHOLDER_TONES = [
  'linear-gradient(145deg, #4a3a1a, #1a150a)',
  'linear-gradient(145deg, #3d2a2a, #170f0f)',
  'linear-gradient(145deg, #2f3a2a, #11160e)',
  'linear-gradient(145deg, #2a3340, #0f1218)',
  'linear-gradient(145deg, #40302a, #18110e)',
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

  // Mitgeliefertes Key-Art der eigenen Spiele hat Vorrang vor heruntergeladenen Icons.
  const bundled = bundledCover(effectiveTitle, game?.repo?.name);
  if (bundled) {
    return <img className={cls} src={bundled} alt="" draggable={false} />;
  }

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
