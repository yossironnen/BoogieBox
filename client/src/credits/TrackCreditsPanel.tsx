/**
 * Track Info → Credits: every credited artist by role, where each credit came from (a tag, MusicBrainz,
 * Discogs, or split from the artist text) and whether the artist has a MusicBrainz ID. Read-only: fixes go
 * through the tags, the split rules or a merge.
 */

import React, { useEffect, useState } from 'react';
import { api } from '../api';
import type { ClientEntityId, CreditRole, TrackCredit, TrackCredits } from '../types';
import { CreditRoleIcon, CreditSourceIcon } from './CreditIcons';
import { ROLE_ORDER, roleLabel, sourceLabel } from './creditWording';

interface RoleRow {
  role: CreditRole;
  credits: TrackCredit[];
  sources: string[];
}

/** Credits grouped by role in display order, each with its distinct sources. */
export function groupCredits(credits: TrackCredit[]): RoleRow[] {
  return ROLE_ORDER.map((role) => {
    const list = credits.filter((c) => c.role === role);
    return { role, credits: list, sources: [...new Set(list.map((c) => c.source))] };
  }).filter((row) => row.credits.length > 0);
}

const chip: React.CSSProperties = {
  display: 'inline-flex', alignItems: 'center', gap: 5, fontSize: 12, fontWeight: 600,
  borderRadius: 20, padding: '3px 9px', border: '1px solid var(--border)', background: 'var(--bg)',
  color: 'var(--text-muted)', whiteSpace: 'nowrap',
};

export function TrackCreditsPanel({
  trackId,
  onOpenArtist,
}: {
  trackId: ClientEntityId;
  onOpenArtist?: (artistId: ClientEntityId, name: string) => void;
}) {
  const [view, setView] = useState<TrackCredits | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setView(null);
    setError(null);
    api.trackCredits(trackId)
      .then((v) => { if (!cancelled) setView(v); })
      .catch((e: any) => { if (!cancelled) setError(e?.message || 'Could not load credits'); });
    return () => { cancelled = true; };
  }, [trackId]);

  if (error) return <div style={{ fontSize: 14, color: '#f87171' }}>{error}</div>;
  if (!view) return <div style={{ fontSize: 14, color: 'var(--text-muted)' }}>Loading…</div>;
  const rows = groupCredits(view.credits);

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 14 }}>
      <div>
        <div style={{ fontSize: 11.5, fontWeight: 700, color: 'var(--text-muted)', textTransform: 'uppercase', letterSpacing: 0.8, marginBottom: 4 }}>
          Credited as
        </div>
        <div style={{ fontSize: 15 }}>{view.creditText || '—'}</div>
      </div>
      {rows.length === 0 && (
        <div style={{ fontSize: 14, color: 'var(--text-muted)' }}>No credits yet. The next scan reads them from the tags.</div>
      )}
      {rows.map((row) => (
        <div
          key={row.role}
          data-testid={`credit-row-${row.role}`}
          style={{ display: 'grid', gridTemplateColumns: '120px 1fr', gap: 12, alignItems: 'start', paddingTop: 12, borderTop: '1px solid var(--border)' }}
        >
          <span style={{ ...chip, color: 'var(--text)', justifySelf: 'start' }}>
            <CreditRoleIcon role={row.role} size={13} style={{ color: 'var(--accent)', opacity: 0.85 }} />
            {roleLabel(row.role)}
          </span>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 6, minWidth: 0 }}>
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: '4px 12px', fontSize: 15 }}>
              {row.credits.map((credit) => (
                <span key={`${credit.artistId}-${credit.subRole}`} style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                  {onOpenArtist ? (
                    <button
                      type="button"
                      onClick={() => onOpenArtist(credit.artistId, credit.name)}
                      style={{ background: 'none', border: 'none', padding: 0, font: 'inherit', color: 'var(--accent)', cursor: 'pointer' }}
                    >
                      {credit.name}
                    </button>
                  ) : credit.name}
                  {credit.subRole && <span style={{ fontSize: 13, color: 'var(--text-muted)' }}>({credit.subRole})</span>}
                  {credit.mbid && (
                    <span title={`MusicBrainz ID ${credit.mbid}`} style={{ fontSize: 10.5, fontWeight: 700, letterSpacing: 0.5, color: 'var(--accent)', border: '1px solid color-mix(in srgb, var(--accent) 45%, transparent)', borderRadius: 4, padding: '0 4px' }}>
                      MBID
                    </span>
                  )}
                </span>
              ))}
            </div>
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
              {row.sources.map((source) => (
                <span key={source} style={chip}>
                  <CreditSourceIcon source={source} />
                  {sourceLabel(source, view.creditText)}
                </span>
              ))}
            </div>
          </div>
        </div>
      ))}
    </div>
  );
}
