/**
 * Mobile artist page → Credits (frame F): tracks the artist is featured on, wrote, remixed or conducted,
 * filtered by role pills; a row plays from that track.
 */

import { useMemo, useState, type CSSProperties, type ReactNode } from 'react';
import { api } from '../../api';
import ArtImage from '../../components/ArtImage';
import { CreditRoleIcon } from '../../credits/CreditIcons';
import { creditsForPage } from '../../credits/ArtistCreditsSection';
import { roleLabel } from '../../credits/creditWording';
import { hybridMobileContentStyles } from '../../hybridPreview';
import type { ArtistCredits, CreditRole, Track } from '../../types';

type Filter = CreditRole | 'all';

const pill = (active: boolean): CSSProperties => ({
  display: 'inline-flex', alignItems: 'center', gap: 6, padding: '6px 12px', borderRadius: 999,
  border: `1px solid ${active ? 'var(--accent)' : 'var(--border)'}`,
  background: active ? 'color-mix(in srgb, var(--accent) 16%, transparent)' : 'transparent',
  color: active ? 'var(--text)' : 'var(--text-muted)', fontSize: 13, fontWeight: 600, fontFamily: 'inherit',
});

/** Header stats for the mobile artist page: albums, tracks, featured on, written — each with its icon. */
export function MobileArtistStats({ albums, tracks, credits }: { albums: number; tracks: number; credits: ArtistCredits | null }) {
  const accent = { color: 'var(--accent)', opacity: 0.85 };
  const items: Array<[string, ReactNode, number]> = [
    ['albums', <svg key="a" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" style={accent} aria-hidden="true"><circle cx="12" cy="12" r="9" /><circle cx="12" cy="12" r="2" /></svg>, albums],
    ['tracks', <svg key="t" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" style={accent} aria-hidden="true"><path d="M9 18V5l12-2v13M6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM18 19a3 3 0 1 0 0-6 3 3 0 0 0 0 6z" /></svg>, Math.max(tracks, credits?.performed_tracks ?? 0)],
  ];
  const featured = credits?.counts.featured ?? 0;
  const written = credits?.counts.composer ?? 0;
  if (featured) items.push(['featured on', <CreditRoleIcon key="f" role="featured" size={14} style={accent} />, featured]);
  if (written) items.push(['written', <CreditRoleIcon key="w" role="composer" size={14} style={accent} />, written]);
  return (
    <span style={{ display: 'inline-flex', flexWrap: 'wrap', gap: '2px 12px' }}>
      {items.map(([label, icon, value]) => (
        <span key={label} aria-label={`${value} ${label}`} style={{ display: 'inline-flex', alignItems: 'center', gap: 4 }}>
          {icon}<b>{value}</b>
        </span>
      ))}
    </span>
  );
}

export function MobileArtistCredits({
  credits,
  onPlay,
}: {
  credits: ArtistCredits | null;
  onPlay: (tracks: Track[], start: number) => void;
}) {
  const [filter, setFilter] = useState<Filter>('all');
  const { tracks, roles } = useMemo(() => creditsForPage(credits), [credits]);
  const shown = filter === 'all' ? tracks : tracks.filter((t) => t.roles.includes(filter));
  if (!tracks.length) return null;
  return (
    <section aria-label="Credits" style={{ display: 'grid', gap: 10 }}>
      <h2 style={{ margin: 0, fontSize: 16, fontWeight: 700 }}>Credits</h2>
      <div role="tablist" aria-label="Credit roles" style={{ display: 'flex', gap: 6, overflowX: 'auto' }}>
        {(['all', ...roles] as Filter[]).map((role) => (
          <button key={role} type="button" role="tab" aria-selected={filter === role} style={pill(filter === role)} onClick={() => setFilter(role)}>
            <CreditRoleIcon role={role} size={14} />{role === 'all' ? 'All' : roleLabel(role)}
          </button>
        ))}
      </div>
      <div style={hybridMobileContentStyles.list}>
        {shown.map((track, i) => (
          <button
            key={String(track.id)}
            type="button"
            style={hybridMobileContentStyles.listRow}
            onClick={() => onPlay(shown, i)}
          >
            <span style={hybridMobileContentStyles.listArtwork}>
              {track.album_id ? (
                <ArtImage src={api.albumArtUrl(track.album_id, 300)} alt="" imgStyle={hybridMobileContentStyles.listArtworkImage} />
              ) : null}
            </span>
            <span style={hybridMobileContentStyles.listMeta}>
              <span style={hybridMobileContentStyles.listTitle}>{track.title || track.file_name}</span>
              <span style={hybridMobileContentStyles.listSubtitle}>{track.artist}</span>
            </span>
            <span aria-label={track.roles.map(roleLabel).join(', ')} style={{ display: 'inline-flex', gap: 4, color: 'var(--accent)', opacity: 0.85 }}>
              {track.roles.map((role) => <CreditRoleIcon key={role} role={role} size={15} />)}
            </span>
          </button>
        ))}
      </div>
    </section>
  );
}
