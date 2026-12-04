/**
 * "Go to artist" chooser: when a track credits several artists, the artist line opens this list instead
 * of a combined artist. Desktop shows it as a menu above the anchor; mobile as a bottom sheet.
 */

import React, { useEffect, useRef } from 'react';
import type { ArtistLink } from '../types';
import { CreditRoleIcon } from './CreditIcons';
import { roleLabel } from './creditWording';

export interface ArtistChooserProps {
  artists: ArtistLink[];
  onChoose: (artist: ArtistLink) => void;
  /** Adds an "album" row when set. */
  album?: { title: string; onOpen: () => void } | null;
  onClose: () => void;
  variant?: 'menu' | 'sheet';
}

const itemStyle: React.CSSProperties = {
  display: 'flex',
  alignItems: 'center',
  gap: 10,
  width: '100%',
  padding: '9px 12px',
  border: 'none',
  borderRadius: 8,
  background: 'transparent',
  color: 'var(--text)',
  font: 'inherit',
  fontSize: 14,
  textAlign: 'left',
  cursor: 'pointer',
};

const roleChip: React.CSSProperties = {
  marginLeft: 'auto',
  fontSize: 11.5,
  color: 'var(--text-muted)',
};

export function ArtistChooser({ artists, onChoose, album, onClose, variant = 'menu' }: ArtistChooserProps) {
  const ref = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') onClose(); };
    const onDown = (event: MouseEvent) => {
      if (ref.current && !ref.current.contains(event.target as Node)) onClose();
    };
    document.addEventListener('keydown', onKey);
    document.addEventListener('mousedown', onDown);
    ref.current?.querySelector<HTMLButtonElement>('button')?.focus();
    return () => {
      document.removeEventListener('keydown', onKey);
      document.removeEventListener('mousedown', onDown);
    };
  }, [onClose]);

  const sheet = variant === 'sheet';
  const box: React.CSSProperties = sheet
    ? {
      position: 'fixed', left: 0, right: 0, bottom: 0, zIndex: 1000,
      background: 'var(--surface)',
      borderTopLeftRadius: 16, borderTopRightRadius: 16, padding: '10px 12px calc(16px + env(safe-area-inset-bottom))',
      boxShadow: '0 -8px 30px rgba(0,0,0,0.45)',
    }
    : {
      position: 'absolute', bottom: 'calc(100% + 6px)', left: 0, zIndex: 1000, minWidth: 220, maxWidth: 320,
      background: 'var(--surface)', border: '1px solid var(--border)',
      borderRadius: 10, padding: 6, boxShadow: '0 10px 30px rgba(0,0,0,0.45)',
    };

  return (
    <div ref={ref} role="menu" aria-label="Go to artist" style={box} onClick={(event) => event.stopPropagation()}>
      {sheet && (
        <div style={{ width: 36, height: 4, borderRadius: 2, background: 'var(--text-muted)', opacity: 0.4, margin: '0 auto 10px' }} />
      )}
      <div style={{ fontSize: 11.5, textTransform: 'uppercase', letterSpacing: '0.06em', color: 'var(--text-muted)', padding: '4px 12px 6px' }}>
        Go to artist
      </div>
      {artists.map((artist) => (
        <button
          key={String(artist.id)}
          type="button"
          role="menuitem"
          style={itemStyle}
          onClick={() => { onChoose(artist); onClose(); }}
          onMouseEnter={(event) => { event.currentTarget.style.background = 'color-mix(in srgb, var(--accent) 14%, transparent)'; }}
          onMouseLeave={(event) => { event.currentTarget.style.background = 'transparent'; }}
        >
          <CreditRoleIcon role={artist.role} size={16} style={{ color: 'var(--accent)', opacity: 0.85 }} />
          <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{artist.name}</span>
          <span style={roleChip}>{roleLabel(artist.role)}</span>
        </button>
      ))}
      {album && (
        <button
          type="button"
          role="menuitem"
          style={itemStyle}
          onClick={() => { album.onOpen(); onClose(); }}
          onMouseEnter={(event) => { event.currentTarget.style.background = 'color-mix(in srgb, var(--accent) 14%, transparent)'; }}
          onMouseLeave={(event) => { event.currentTarget.style.background = 'transparent'; }}
        >
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"
            strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ color: 'var(--accent)', opacity: 0.85, flexShrink: 0 }}>
            <circle cx="12" cy="12" r="9" /><circle cx="12" cy="12" r="2" />
          </svg>
          <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{album.title}</span>
          <span style={roleChip}>Album</span>
        </button>
      )}
    </div>
  );
}
