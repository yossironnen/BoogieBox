/**
 * Artist page → Credits (frame A): tracks the artist is credited on other than as the track's own artist
 * (featured, composer, remixer, conductor, a duet's second artist), filtered by role pills.
 */

import React, { useMemo, useState } from 'react';
import type { ArtistCredits, ArtistLink, CreditRole, CreditedTrack, Track } from '../types';
import { ArtistLinks } from './ArtistLinks';
import { CreditRoleIcon } from './CreditIcons';
import { ARTIST_PAGE_ROLES, roleLabel } from './creditWording';

type Filter = CreditRole | 'all';

/** Tracks with a role shown on artist pages, and the pills to offer (only roles with tracks). */
export function creditsForPage(credits: ArtistCredits | null) {
  const tracks = (credits?.tracks ?? [])
    .map((t) => ({ ...t, roles: t.roles.filter((r) => ARTIST_PAGE_ROLES.includes(r)) }))
    .filter((t) => t.roles.length > 0);
  const roles = ARTIST_PAGE_ROLES.filter((role) => tracks.some((t) => t.roles.includes(role)));
  return { tracks, roles };
}

function fmtDur(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds)) return '';
  const total = Math.round(seconds);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
}

const pill = (active: boolean): React.CSSProperties => ({
  display: 'inline-flex', alignItems: 'center', gap: 6, padding: '5px 12px', borderRadius: 999,
  border: `1px solid ${active ? 'var(--accent)' : 'var(--border)'}`,
  background: active ? 'color-mix(in srgb, var(--accent) 16%, transparent)' : 'transparent',
  color: active ? 'var(--text)' : 'var(--text-muted)', fontSize: 13, fontWeight: 600, cursor: 'pointer',
  fontFamily: 'inherit',
});

const roleBadge: React.CSSProperties = {
  display: 'inline-flex', alignItems: 'center', gap: 4, fontSize: 12, color: 'var(--text-muted)',
  border: '1px solid var(--border)', borderRadius: 999, padding: '1px 8px', whiteSpace: 'nowrap',
};

export function ArtistCreditsSection({
  credits,
  onPlay,
  onOpenArtist,
  headingStyle,
}: {
  credits: ArtistCredits | null;
  onPlay: (tracks: Track[], start: number) => void;
  onOpenArtist?: (artist: ArtistLink) => void;
  headingStyle?: React.CSSProperties;
}) {
  const [filter, setFilter] = useState<Filter>('all');
  const { tracks, roles } = useMemo(() => creditsForPage(credits), [credits]);
  const shown: CreditedTrack[] = useMemo(
    () => (filter === 'all' ? tracks : tracks.filter((t) => t.roles.includes(filter))),
    [tracks, filter],
  );
  if (!tracks.length) return null;
  const count = (role: Filter) => (role === 'all' ? tracks.length : tracks.filter((t) => t.roles.includes(role)).length);

  return (
    <section aria-label="Credits" data-testid="artist-credits">
      <div style={headingStyle}>Credits</div>
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10, marginBottom: 10, flexWrap: 'wrap' }}>
        <div role="tablist" aria-label="Credit roles" style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
          {(['all', ...roles] as Filter[]).map((role) => (
            <button
              key={role}
              type="button"
              role="tab"
              aria-selected={filter === role}
              style={pill(filter === role)}
              onClick={() => setFilter(role)}
            >
              <CreditRoleIcon role={role} size={14} />
              {role === 'all' ? 'All' : roleLabel(role)}
              <span style={{ opacity: 0.7, fontVariantNumeric: 'tabular-nums' }}>{count(role)}</span>
            </button>
          ))}
        </div>
        <button
          type="button"
          className="icon-action-btn icon-action-btn--primary"
          data-tip="Play these credits"
          aria-label="Play these credits"
          onClick={() => { if (shown.length) onPlay(shown, 0); }}
        >
          <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M7 4v16l13-8z" /></svg>
        </button>
      </div>
      <div role="table" style={{ display: 'flex', flexDirection: 'column' }}>
        {shown.map((track, i) => (
          <div
            key={String(track.id)}
            role="row"
            onClick={() => onPlay(shown, i)}
            style={{
              display: 'grid', gridTemplateColumns: 'minmax(0, 1.3fr) minmax(0, 1.4fr) auto minmax(0, 1fr) 48px',
              gap: 12, alignItems: 'center', padding: '8px 10px', borderRadius: 8, cursor: 'pointer',
              background: i % 2 ? 'rgba(255,255,255,0.018)' : 'transparent',
            }}
            onMouseEnter={(event) => { event.currentTarget.style.background = 'color-mix(in srgb, var(--accent) 14%, transparent)'; }}
            onMouseLeave={(event) => { event.currentTarget.style.background = i % 2 ? 'rgba(255,255,255,0.018)' : 'transparent'; }}
          >
            <span role="cell" style={{ fontSize: 15, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
              {track.title || track.file_name}
            </span>
            <span role="cell" style={{ fontSize: 14, color: 'var(--text-muted)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
              <ArtistLinks text={track.artist} artists={track.artists} onOpenArtist={onOpenArtist} />
            </span>
            <span role="cell" style={{ display: 'flex', gap: 4 }}>
              {track.roles.map((role) => (
                <span key={role} style={roleBadge}>
                  <CreditRoleIcon role={role} size={12} style={{ color: 'var(--accent)', opacity: 0.85 }} />
                  {roleLabel(role)}
                </span>
              ))}
            </span>
            <span role="cell" style={{ fontSize: 14, color: 'var(--text-muted)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
              {track.album}
            </span>
            <span role="cell" style={{ fontSize: 14, color: 'var(--text-muted)', textAlign: 'right', fontVariantNumeric: 'tabular-nums' }}>
              {fmtDur(track.duration)}
            </span>
          </div>
        ))}
      </div>
    </section>
  );
}
