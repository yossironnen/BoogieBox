/**
 * Settings › Libraries › Album editions (admin, phases D0 and D1a): a report of the albums the scanner would split,
 * merge (spelling variants of one album) and group as versions, and of the tracks held in more than one file.
 * Nothing changes until the scanner ships. Copy approved in `wip/album-editions-plan.md` §11.
 */

import React, { useState } from 'react';
import { api } from '../api';
import type { EditionsPreview } from '../types';

const card: React.CSSProperties = {
  padding: '16px 20px', borderRadius: 8, marginBottom: 12,
  backgroundColor: 'var(--surface)', border: '1px solid var(--border)', display: 'grid', gap: 12,
};
const heading: React.CSSProperties = { fontWeight: 600, fontSize: 14 };
const row: React.CSSProperties = {
  display: 'grid', gridTemplateColumns: 'minmax(0, 1.3fr) auto minmax(0, 2fr)', gap: 10, alignItems: 'center',
  padding: '8px 0', borderTop: '1px solid var(--border)', fontSize: 14,
};
const chip: React.CSSProperties = {
  display: 'inline-flex', alignItems: 'center', padding: '3px 9px', borderRadius: 999, fontSize: 12.5,
  border: '1px solid var(--border)', background: 'var(--bg)', color: 'var(--text)',
};

function Arrow() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"
      strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={{ color: 'var(--text-muted)' }}>
      <path d="M5 12h14M13 6l6 6-6 6" />
    </svg>
  );
}

function tracks(n: number): string {
  return `${n} ${n === 1 ? 'track' : 'tracks'}`;
}

type MergeAlbum = EditionsPreview['merges'][number]['albums'][number];

function mergeText(album: MergeAlbum): string {
  const text = `${album.title} — ${album.albumArtist} · ${tracks(album.trackCount)}`;
  return album.locked ? `${text} · Locked, won't merge` : text;
}

/** The last two folders of a path, enough to tell copies apart. */
function folderTail(folder: string): string {
  return folder.split(/[\\/]/).filter(Boolean).slice(-2).join('/');
}

function copiesSummary(n: number): string {
  return n === 1 ? '1 track has more than one copy' : `${n} tracks have more than one copy`;
}

export default function AlbumEditionsReport() {
  const [report, setReport] = useState<EditionsPreview | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const check = async () => {
    setLoading(true);
    setError(null);
    try {
      setReport(await api.editionsPreview());
    } catch (e: any) {
      // The server's own message; no new wording (ADR-0006).
      setError(typeof e?.message === 'string' && e.message ? e.message : null);
    } finally {
      setLoading(false);
    }
  };

  const empty = report && !report.splits.length && !report.merges.length && !report.groups.length
    && !report.copies.length;
  return (
    <div style={card} data-testid="album-editions-report">
      <div>
        <button
          type="button"
          onClick={() => { void check(); }}
          disabled={loading}
          style={{
            display: 'inline-flex', alignItems: 'center', gap: 7, padding: '7px 14px', borderRadius: 6, fontSize: 14,
            fontWeight: 600, cursor: loading ? 'default' : 'pointer', fontFamily: 'inherit',
            border: '1px solid var(--border)', background: 'var(--bg)', color: 'var(--text)',
          }}
        >
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"
            strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M3 12a9 9 0 0 1 15.5-6.2L21 8M21 3v5h-5M21 12a9 9 0 0 1-15.5 6.2L3 16M3 21v-5h5" />
          </svg>
          Check editions
        </button>
      </div>
      {error && <div role="alert" style={{ color: '#f87171', fontSize: 13.5 }}>{error}</div>}
      {empty && <div role="status" style={{ fontSize: 14, color: 'var(--text-muted)' }}>No albums would change.</div>}
      {report && report.splits.length > 0 && (
        <div>
          <div style={heading}>Albums the next scan would split</div>
          {report.splits.map((split) => (
            <div key={String(split.albumId)} style={row}>
              <span>{split.title} — {split.albumArtist}</span>
              <Arrow />
              <span style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                {split.editions.map((edition) => (
                  <span key={edition.key} style={chip}>{edition.label} · {tracks(edition.trackCount)}</span>
                ))}
              </span>
            </div>
          ))}
        </div>
      )}
      {report && report.merges.length > 0 && (
        <div>
          <div style={heading}>Albums the next scan would merge</div>
          {report.merges.map((merge) => (
            <div key={merge.key} style={row}>
              <span>{mergeText(merge.albums[0])}</span>
              <Arrow />
              <span style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                {merge.albums.slice(1).map((album) => (
                  <span key={String(album.id)} style={chip}>{mergeText(album)}</span>
                ))}
              </span>
            </div>
          ))}
        </div>
      )}
      {report && report.groups.length > 0 && (
        <div>
          <div style={heading}>Edition groups</div>
          {report.groups.map((group) => (
            <div key={group.key} style={row}>
              <span>{group.albums[0].title}</span>
              <Arrow />
              <span style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                {group.albums.map((album) => (
                  <span key={String(album.id)} style={chip}>
                    {album.label ?? album.year ?? album.title} · {tracks(album.trackCount)}
                  </span>
                ))}
              </span>
            </div>
          ))}
        </div>
      )}
      {report && report.copies.length > 0 && (
        <div>
          <div style={heading}>Duplicate copies</div>
          <div style={{ fontSize: 13.5, color: 'var(--text-muted)', margin: '4px 0 6px' }}>
            {copiesSummary(report.copies.length)}
          </div>
          <div style={{ maxHeight: 420, overflowY: 'auto' }}>
            {report.copies.map((set) => (
              <div key={`${String(set.albumId)}-${set.discNumber}-${set.trackNumber}-${String(set.copies[0].trackId)}`} style={row}>
                <span style={{ display: 'grid', gap: 2, minWidth: 0 }}>
                  <span>{set.discNumber > 1 ? `${set.discNumber}-` : ''}{set.trackNumber}. {set.title}</span>
                  <span style={{ fontSize: 12.5, color: 'var(--text-muted)' }}>{set.albumTitle} — {set.albumArtist}</span>
                </span>
                <Arrow />
                <span style={{ display: 'flex', flexWrap: 'wrap', gap: 6 }}>
                  {set.copies.map((copy) => (
                    <span key={String(copy.trackId)} style={chip} title={copy.folder}>
                      {copy.format} · {folderTail(copy.folder)}{copy.preferred ? ' · Preferred' : ''}
                    </span>
                  ))}
                </span>
              </div>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
