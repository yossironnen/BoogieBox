/**
 * "{n} copies" chip on an album track row (decision E15, plan `wip/album-editions-plan.md` D2): the row is the
 * preferred copy of a track the album holds in more than one file. Copy approved in plan §11.
 */

import type { CSSProperties } from 'react';
import type { Track } from '../types';

const chip: CSSProperties = {
  display: 'inline-flex', alignItems: 'center', gap: 5, marginLeft: 8, padding: '1px 8px', borderRadius: 999,
  fontSize: 11.5, lineHeight: '18px', border: '1px solid var(--border)', background: 'var(--surface-2, var(--surface))',
  color: 'var(--text-muted)', verticalAlign: 'middle', whiteSpace: 'nowrap', flexShrink: 0,
};

export function CopiesIcon({ size = 12 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"
      strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="8" y="8" width="12" height="12" rx="2" />
      <path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2" />
    </svg>
  );
}

/** The chip for a track that stands for other copies; nothing otherwise. */
export default function CopiesChip({ track }: { track: Pick<Track, 'copies'> }) {
  const others = track.copies?.length ?? 0;
  if (!others) return null;
  const title = track.copies!.map(copy => `${copy.format ?? ''} · ${copy.folder}`).join('\n');
  return (
    <span style={chip} title={title} data-testid="copies-chip">
      <CopiesIcon />
      {others + 1} copies
    </span>
  );
}
