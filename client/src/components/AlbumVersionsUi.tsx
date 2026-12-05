/**
 * Album versions UI (plan `wip/album-editions-plan.md` D2, mockup frames A–C and E): the "{n} versions" badge,
 * the edition label chip, the "Other versions" strip and "Show this version first". Copy approved in plan §11.
 */

import { useCallback, useEffect, useState, type CSSProperties } from 'react';
import { api } from '../api';
import type { AlbumVersion, AlbumVersions, ClientEntityId } from '../types';
import ArtImage from './ArtImage';
import { versionCardSubtitle } from '../albumVersions';

export function LayersIcon({ size = 14 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"
      strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="m12 3 9 5-9 5-9-5 9-5Z" />
      <path d="m3 13 9 5 9-5" />
    </svg>
  );
}

export function PinIcon({ size = 15 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"
      strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M12 17v5M9 3h6l-1 7 4 3H6l4-3Z" />
    </svg>
  );
}

const badge: CSSProperties = {
  position: 'absolute', top: 8, left: 8, zIndex: 2, display: 'inline-flex', alignItems: 'center', gap: 5,
  fontSize: 11.5, fontWeight: 600, padding: '3px 8px', borderRadius: 999, pointerEvents: 'none',
  background: 'rgba(9,9,11,.78)', border: '1px solid color-mix(in srgb, var(--accent) 55%, transparent)',
  color: 'color-mix(in srgb, var(--accent) 35%, #fff)',
};

/** "{n} versions" over a grouped album card's cover. */
export function VersionsBadge({ count }: { count?: number }) {
  if (!count || count < 2) return null;
  return (
    <span style={badge} data-testid="versions-badge">
      <LayersIcon size={12} />
      {count} versions
    </span>
  );
}

const inlineChip: CSSProperties = {
  display: 'inline-flex', alignItems: 'center', gap: 5, marginLeft: 8, padding: '1px 8px', borderRadius: 999,
  fontSize: 11.5, border: '1px solid color-mix(in srgb, var(--accent) 45%, var(--border))',
  color: 'var(--text-muted)', verticalAlign: 'middle', whiteSpace: 'nowrap', flexShrink: 0,
};

/** "{n} versions" beside a grouped album's title in list rows. */
export function VersionsChip({ count }: { count?: number }) {
  if (!count || count < 2) return null;
  return (
    <span style={inlineChip} data-testid="versions-chip">
      <LayersIcon size={12} />
      {count} versions
    </span>
  );
}

const labelChip: CSSProperties = {
  display: 'inline-flex', alignItems: 'center', gap: 6, fontSize: 13, padding: '3px 9px', borderRadius: 999,
  border: '1px solid color-mix(in srgb, var(--accent) 50%, transparent)',
  background: 'color-mix(in srgb, var(--accent) 10%, transparent)',
  color: 'color-mix(in srgb, var(--accent) 35%, var(--text))',
};

/** The edition label under an album title ("2010 Deluxe"). */
export function EditionLabel({ label }: { label?: string | null }) {
  if (!label) return null;
  return (
    <span style={labelChip} data-testid="edition-label">
      <LayersIcon size={13} />
      {label}
    </span>
  );
}

/** An album's versions and the user's pin, reloaded when the album changes. */
export function useAlbumVersions(albumId: ClientEntityId | null | undefined) {
  const [versions, setVersions] = useState<AlbumVersions | null>(null);
  useEffect(() => {
    if (albumId == null) {
      setVersions(null);
      return;
    }
    let cancelled = false;
    api.albumVersions(albumId)
      .then(next => { if (!cancelled) setVersions(next); })
      .catch(() => { if (!cancelled) setVersions(null); });
    return () => { cancelled = true; };
  }, [albumId]);
  const togglePin = useCallback(async () => {
    if (albumId == null || !versions) return;
    const next = versions.pinned
      ? await api.unpinAlbumVersion(albumId)
      : await api.pinAlbumVersion(albumId);
    setVersions(current => (current ? { ...current, pinned: next.pinned } : current));
  }, [albumId, versions]);
  return { versions, togglePin };
}

/** "Show this version first" / "Stop showing this version first" (icon button; the label is the tooltip). */
export function PinVersionButton({ pinned, onToggle }: { pinned: boolean; onToggle: () => void }) {
  const label = pinned ? 'Stop showing this version first' : 'Show this version first';
  return (
    <button
      type="button"
      className={`icon-action-btn${pinned ? ' icon-action-btn--primary' : ''}`}
      data-tip={label}
      aria-label={label}
      aria-pressed={pinned}
      onClick={onToggle}
    >
      <PinIcon />
    </button>
  );
}

/** The same toggle as a bare icon beside the mobile album title (next to the heart). */
export function PinVersionToggle({ pinned, onToggle, size = 18 }: { pinned: boolean; onToggle: () => void; size?: number }) {
  const label = pinned ? 'Stop showing this version first' : 'Show this version first';
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={pinned}
      title={label}
      onClick={(e) => { e.stopPropagation(); onToggle(); }}
      style={{
        display: 'inline-flex', alignItems: 'center', justifyContent: 'center', padding: 4, marginLeft: 2,
        border: 'none', borderRadius: 6, background: 'transparent', cursor: 'pointer', verticalAlign: 'middle',
        color: pinned ? 'var(--accent)' : 'var(--text-muted)',
      }}
    >
      <PinIcon size={size} />
    </button>
  );
}

const strip: CSSProperties = { display: 'flex', gap: 12, overflowX: 'auto', paddingBottom: 4 };
const card: CSSProperties = {
  display: 'flex', gap: 10, alignItems: 'center', width: 230, flexShrink: 0, padding: 10, borderRadius: 10,
  border: '1px solid var(--border)', background: 'var(--surface)', color: 'var(--text)', textAlign: 'left',
  cursor: 'pointer', fontFamily: 'inherit',
};
const heading: CSSProperties = {
  display: 'flex', alignItems: 'center', gap: 8, fontSize: 15, fontWeight: 600, color: 'var(--text)', margin: '4px 0 10px',
};

/** "Other versions": every version of the album, the current one outlined; a click opens that version. */
export function OtherVersionsStrip({ current, versions, onOpen, compact = false }: {
  current: ClientEntityId;
  versions: AlbumVersion[];
  onOpen: (version: AlbumVersion) => void;
  compact?: boolean;
}) {
  if (versions.length < 2) return null;
  return (
    <section aria-label="Other versions" data-testid="other-versions">
      <div style={heading}>
        <span style={{ color: 'var(--accent)', opacity: 0.85, display: 'inline-flex' }}><LayersIcon size={16} /></span>
        Other versions
      </div>
      <div style={compact ? { display: 'grid', gap: 8 } : strip}>
        {versions.map(version => {
          const isCurrent = String(version.id) === String(current);
          return (
            <button
              key={String(version.id)}
              type="button"
              style={{
                ...card,
                ...(compact ? { width: '100%' } : {}),
                borderColor: isCurrent ? 'var(--accent)' : 'var(--border)',
                cursor: isCurrent ? 'default' : 'pointer',
              }}
              aria-current={isCurrent ? 'true' : undefined}
              onClick={() => { if (!isCurrent) onOpen(version); }}
            >
              <span style={{ width: 48, height: 48, borderRadius: 6, overflow: 'hidden', flexShrink: 0, background: 'var(--bg)' }}>
                <ArtImage
                  src={api.albumArtUrl(version.id, 300)}
                  alt=""
                  imgStyle={{ width: '100%', height: '100%', objectFit: 'cover', display: 'block' }}
                  fallback={<span style={{ display: 'flex', width: '100%', height: '100%', alignItems: 'center', justifyContent: 'center', color: 'var(--text-muted)' }}><LayersIcon size={18} /></span>}
                />
              </span>
              <span style={{ minWidth: 0 }}>
                <span style={{ display: 'block', fontSize: 13, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                  {version.title}
                </span>
                <span style={{ display: 'block', fontSize: 11.5, color: 'var(--text-muted)', marginTop: 2 }}>
                  {versionCardSubtitle(version)}
                </span>
              </span>
            </button>
          );
        })}
      </div>
    </section>
  );
}
