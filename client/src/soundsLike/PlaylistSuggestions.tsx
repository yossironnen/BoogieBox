/**
 * Suggestions under a manual playlist: tracks that sound like the ones added to it last, six at a time. Adding one
 * puts the next in its place. Used by the desktop and mobile playlist views; give it `key={playlist.id}`.
 */

import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { api } from '../api';
import ArtImage from '../components/ArtImage';
import { hybridMediaStyles, hybridMobileContentStyles } from '../hybridPreview';
import { RefreshIcon } from '../remote/OutputIcon';
import type { ClientEntityId, SoundsLikeTrack, Track } from '../types';
import { formatDuration, SoundWaveIcon } from './SoundsLikePanel';
import { useSoundProfilesAvailable } from './soundsLike';

/** Suggestions on screen at once. */
const GROUP = 6;
/** How far below the screen the section may be when it starts loading. */
const LOAD_MARGIN = '300px';
const ALREADY_IN_PLAYLIST = 'Track already in playlist';

interface Props {
  playlistId: ClientEntityId;
  /** The playlist's tracks as shown; none of them is suggested. */
  tracks: Track[];
  mobile?: boolean;
  /** Keeps the section's state but shows nothing. */
  hidden?: boolean;
  onPlay: (track: Track) => void;
  /** A track was added: load the playlist again, in place. */
  onAdded: () => void;
}

/** What is on screen, and what is left to show next. */
interface Pool {
  shown: SoundsLikeTrack[];
  rest: SoundsLikeTrack[];
}

const EMPTY: Pool = { shown: [], rest: [] };

/** The element that scrolls `el`, or null for the page itself. */
function scrollParent(el: HTMLElement | null): HTMLElement | null {
  for (let at = el?.parentElement ?? null; at && at !== document.body; at = at.parentElement) {
    if (/auto|scroll/.test(getComputedStyle(at).overflowY)) return at;
  }
  return null;
}

/** Where `el` sits in the content of its scroller, whatever the scroll position. */
function contentTop(el: HTMLElement): number {
  return el.getBoundingClientRect().top + (scrollParent(el)?.scrollTop ?? window.scrollY);
}

const trackTitle = (track: Track) => track.title || track.file_name;

export default function PlaylistSuggestions({ playlistId, tracks, mobile = false, hidden = false, onPlay, onAdded }: Props) {
  const available = useSoundProfilesAvailable();
  const [pool, setPool] = useState<Pool>(EMPTY);
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState<ReadonlySet<string>>(new Set());
  const [error, setError] = useState('');
  /** Another set exists: more than one group came back, or a track added since changes the answer. */
  const [more, setMore] = useState(false);
  const alive = useRef(true);
  const asked = useRef(false);
  const savingRef = useRef(new Set<string>());
  const section = useRef<HTMLElement | null>(null);
  const topBeforeAdd = useRef<number | null>(null);
  const members = useMemo(() => new Set(tracks.map((track) => String(track.id))), [tracks]);
  const membersRef = useRef(members);
  membersRef.current = members;

  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  const load = useCallback(() => {
    setLoading(true);
    api.playlists.suggestions(playlistId)
      .then(({ tracks: found }) => {
        if (!alive.current) return;
        const fresh = found.filter((track) => !membersRef.current.has(String(track.id)));
        setPool({ shown: fresh.slice(0, GROUP), rest: fresh.slice(GROUP) });
        setMore(fresh.length > GROUP);
      })
      // The section is an extra: without an answer it keeps what it has, or stays out of sight.
      .catch(() => {})
      .finally(() => { if (alive.current) setLoading(false); });
  }, [playlistId]);

  // Loads when the end of the track list comes near the screen, so opening a playlist doesn't load the sound index.
  const active = available && !hidden && tracks.length > 0;
  const watch = useCallback((el: HTMLElement | null) => {
    if (!el || asked.current) return undefined;
    const start = () => {
      asked.current = true;
      load();
    };
    if (typeof IntersectionObserver === 'undefined') {
      start();
      return undefined;
    }
    const observer = new IntersectionObserver((entries) => {
      if (!entries.some((entry) => entry.isIntersecting)) return;
      observer.disconnect();
      start();
    }, { root: scrollParent(el), rootMargin: LOAD_MARGIN });
    observer.observe(el);
    return () => observer.disconnect();
  }, [load]);
  const sentinel = useRef<HTMLDivElement | null>(null);
  useEffect(() => (active ? watch(sentinel.current) : undefined), [active, watch]);

  // An added track makes the list above one row longer: scroll by as much, so the rows stay under the pointer.
  useLayoutEffect(() => {
    const before = topBeforeAdd.current;
    topBeforeAdd.current = null;
    if (before == null || !section.current) return;
    const moved = contentTop(section.current) - before;
    if (moved !== 0) (scrollParent(section.current) ?? window).scrollBy({ top: moved, behavior: 'instant' });
  }, [tracks]);

  const add = async (track: SoundsLikeTrack) => {
    const id = String(track.id);
    if (savingRef.current.has(id)) return;
    savingRef.current.add(id);
    setSaving(new Set(savingRef.current));
    setError('');
    let added = true;
    try {
      await api.playlists.addTrack(playlistId, track.id);
    } catch (e) {
      added = e instanceof Error && e.message === ALREADY_IN_PLAYLIST;
    }
    if (!alive.current) return;
    savingRef.current.delete(id);
    setSaving(new Set(savingRef.current));
    if (!added) {
      setError('Couldn’t add this track.');
      return;
    }
    setPool((current) => {
      const { shown, rest } = current;
      // Refreshed meanwhile: its place is taken already.
      if (!shown.some((row) => String(row.id) === id)) return current;
      const next = rest.findIndex((candidate) => !membersRef.current.has(String(candidate.id)));
      return {
        shown: shown.flatMap((row) => {
          if (String(row.id) !== id) return [row];
          return next < 0 ? [] : [rest[next]];
        }),
        rest: next < 0 ? [] : rest.slice(next + 1),
      };
    });
    setMore(true);
    if (section.current) topBeforeAdd.current = contentTop(section.current);
    onAdded();
  };

  const refresh = () => {
    if (loading) return;
    setError('');
    const rest = pool.rest.filter((track) => !members.has(String(track.id)));
    if (rest.length) setPool({ shown: rest.slice(0, GROUP), rest: rest.slice(GROUP) });
    else load();
  };

  const rows = pool.shown.filter((track) => !members.has(String(track.id)));
  // The last one shown was added: the playlist's newest tracks have changed, so ask again.
  const usedUp = more && !loading && !rows.length && asked.current;
  useEffect(() => {
    if (!usedUp) return;
    setMore(false);
    load();
  }, [usedUp, load]);

  if (!active) return null;
  if (!rows.length) return <div ref={sentinel} aria-hidden="true" style={{ height: 1 }} />;

  return (
    <section ref={section} aria-label="Suggestions" data-testid="playlist-suggestions" style={mobile ? S.mobileSection : S.section}>
      <div style={mobile ? hybridMobileContentStyles.sectionHeader : S.header}>
        <h2 style={mobile ? { ...hybridMobileContentStyles.sectionTitle, ...S.heading } : { ...S.title, ...S.heading }}>
          <span style={S.headingIcon}><SoundWaveIcon size={mobile ? 18 : 16} /></span>Suggestions
        </h2>
        {more && (
          <button
            type="button"
            className="icon-action-btn"
            style={mobile ? S.mobileButton : undefined}
            data-tip={mobile ? undefined : 'Refresh suggestions'}
            aria-label="Refresh suggestions"
            aria-busy={loading || undefined}
            onClick={refresh}
          >
            {loading ? <span className="icon-action-spinner" aria-hidden="true" /> : <RefreshIcon size={mobile ? 18 : 16} />}
          </button>
        )}
      </div>
      {error && <div role="alert" style={S.error}>{error}</div>}
      <div style={mobile ? hybridMobileContentStyles.list : undefined}>
        {rows.map((track, slot) => {
          const busy = saving.has(String(track.id));
          const addLabel = `Add ${trackTitle(track)} to this playlist`;
          return (
            // By place, not by track: after an Add the button in this place keeps the keyboard focus.
            <div key={slot} data-suggestion={String(track.id)} style={{ ...(mobile ? S.mobileRow : S.row), ...(busy ? S.busy : null) }}>
              <button
                type="button"
                style={mobile ? S.mobileMain : S.main}
                aria-label={`Play ${trackTitle(track)}`}
                onClick={() => onPlay(track)}
              >
                <span style={mobile ? S.mobileArt : S.art}>
                  {track.album_id ? (
                    <ArtImage key={String(track.album_id)} src={api.albumArtUrl(track.album_id, 300)} alt="" imgStyle={S.artImage} />
                  ) : null}
                </span>
                <span style={S.text}>
                  <span style={mobile ? S.mobileTitle : S.rowTitle}>{trackTitle(track)}</span>
                  <span style={S.rowSub}>{[track.artist, track.album].filter(Boolean).join(' · ')}</span>
                </span>
                <span style={S.duration}>{formatDuration(track.duration)}</span>
              </button>
              <button
                type="button"
                className="icon-action-btn"
                style={mobile ? S.mobileButton : undefined}
                title={addLabel}
                aria-label={addLabel}
                aria-busy={busy || undefined}
                onClick={(event) => {
                  // The second click of a double click would add the track that just took this place.
                  if (event.detail <= 1) void add(track);
                }}
              >
                {busy ? <span className="icon-action-spinner" aria-hidden="true" /> : <AddIcon />}
              </button>
            </div>
          );
        })}
      </div>
    </section>
  );
}

function AddIcon() {
  return (
    <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M12 5v14M5 12h14" />
    </svg>
  );
}

const ellipsis: React.CSSProperties = { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' };
const main: React.CSSProperties = {
  flex: 1, minWidth: 0, display: 'flex', alignItems: 'center', gap: 12, border: 'none', background: 'transparent',
  color: 'var(--text)', textAlign: 'left', fontFamily: 'inherit', cursor: 'pointer',
};
const art: React.CSSProperties = { display: 'block', overflow: 'hidden', flexShrink: 0, background: 'var(--surface-subtle)' };

const S: Record<string, React.CSSProperties> = {
  // The browser must not pick a row in here to hold the scroll position by: the layout effect above does it.
  section: { padding: '18px 0 20px', marginTop: 10, borderTop: '1px solid var(--divider-subtle)', overflowAnchor: 'none' },
  mobileSection: { marginTop: 22, overflowAnchor: 'none' },
  header: { display: 'flex', alignItems: 'center', gap: 8, minHeight: 34, margin: '0 12px 6px', padding: '0 12px' },
  heading: { display: 'inline-flex', alignItems: 'center', gap: 8 },
  title: { margin: 0, fontSize: 16, fontWeight: 750, color: 'var(--text)' },
  headingIcon: { display: 'inline-flex', color: 'var(--accent)', opacity: 0.85 },
  error: { margin: '0 24px 8px', fontSize: 14, color: 'var(--danger)' },
  row: { display: 'flex', alignItems: 'center', gap: 8, ...hybridMediaStyles.listRow, padding: '4px 12px' },
  mobileRow: {
    display: 'flex', alignItems: 'center', minHeight: 68, border: '1px solid var(--divider-subtle)', borderRadius: 14,
    background: 'var(--surface)', overflow: 'hidden',
  },
  busy: { opacity: 0.55 },
  main: { ...main, padding: '5px 0', borderRadius: 8 },
  mobileMain: { ...main, gap: 10, padding: '8px 10px' },
  art: { ...art, width: 32, height: 32, borderRadius: 6 },
  mobileArt: { ...art, width: 48, height: 48, borderRadius: 11 },
  artImage: { width: '100%', height: '100%', objectFit: 'cover', display: 'block' },
  text: { flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 2 },
  rowTitle: { ...ellipsis, fontSize: 14, fontWeight: 500 },
  mobileTitle: { ...ellipsis, fontSize: 15, fontWeight: 750 },
  rowSub: { ...ellipsis, fontSize: 12, color: 'var(--text-muted)' },
  duration: { fontSize: 13, color: 'var(--text-muted)', fontVariantNumeric: 'tabular-nums', flexShrink: 0 },
  mobileButton: { width: 44, height: 44, flexShrink: 0 },
};
