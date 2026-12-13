/**
 * Sound journeys (wip/sonic-similarity-journeys-plan.md §4.7): a path of tracks from one song to another through
 * sound profiles. The panel first asks where to (search, or a song from the queue), then shows the path with
 * play, add-to-queue and save-as-playlist. A modal on desktop, a bottom sheet on mobile.
 */

import React, { useCallback, useEffect, useMemo, useState } from 'react';
import { api } from '../api';
import MobileBottomSheet from '../mobile/components/MobileBottomSheet';
import { hybridControlStyles } from '../hybridPreview';
import { isLibraryTrackId } from '../radioStations';
import type { QueueSource, SoundJourneyTrack, Track } from '../types';
import { formatDuration, NO_PROFILE_TEXT, soundPanelStyles as S } from './SoundsLikePanel';
import type { JourneyRequest } from './soundsLike';

export const JOURNEY_TITLE = 'Sound Journey';
export const JOURNEY_MENU_LABEL = 'Journey from here…';
export const JOURNEY_PICK_TITLE = 'Where to?';
export const JOURNEY_SEARCH_PLACEHOLDER = 'Search for the destination song';
export const JOURNEY_FROM_QUEUE = 'From your queue';
export const JOURNEY_NO_RESULTS = 'No songs found.';
export const JOURNEY_END_NO_PROFILE = 'That song has no sound profile yet. Pick another.';
export const JOURNEY_SAME_SONG = 'Pick a different song to travel to.';
export const JOURNEY_PLAY_LABEL = 'Play journey';
export const JOURNEY_QUEUE_LABEL = 'Add to queue';
export const JOURNEY_SAVE_LABEL = 'Save as playlist';
export const JOURNEY_CHANGE_LABEL = 'Change destination';
export const JOURNEY_LENGTHS = [15, 25, 40] as const;
const DEFAULT_LENGTH = 25;
const SEARCH_DELAY_MS = 250;
const SEARCH_LIMIT = 20;
const QUEUE_SUGGESTIONS = 8;
const SAVE_ATTEMPTS = 20;
const NAME_TAKEN = /already exists/i;

export function journeyPlaylistName(start: Track, end: Track): string {
  const name = (t: Track) => t.title || t.file_name || 'Untitled';
  return `Journey: ${name(start)} → ${name(end)}`;
}

export function journeySavedText(name: string): string {
  return `Saved as playlist “${name}”.`;
}

type Phase = 'pick' | 'loading' | 'ready' | 'no_profile_start' | 'error';

interface Props {
  request: JourneyRequest;
  variant: 'modal' | 'sheet';
  /** Tracks in the current queue, offered as destinations before anything is typed. */
  queue: Track[];
  /** Plays `tracks` from `start` as the queue. */
  onPlay: (tracks: Track[], start: Track, source: QueueSource) => void;
  /** Adds `tracks` to the end of the queue. */
  onQueue: (tracks: Track[]) => void;
  onClose: () => void;
}

const ICON_PROPS = {
  viewBox: '0 0 24 24',
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth: 2,
  strokeLinecap: 'round' as const,
  strokeLinejoin: 'round' as const,
  'aria-hidden': true,
};

/** Two points joined by a winding path: the journey features' icon. */
export function JourneyIcon({ size = 16 }: { size?: number }) {
  return (
    <svg {...ICON_PROPS} width={size} height={size}>
      <circle cx="5" cy="19" r="2" />
      <circle cx="19" cy="5" r="2" />
      <path d="M7 19h7a3.5 3.5 0 0 0 0-7h-4a3.5 3.5 0 0 1 0-7h7" />
    </svg>
  );
}

function LengthIcon({ size = 12 }: { size?: number }) {
  return (
    <svg {...ICON_PROPS} width={size} height={size}>
      <path d="M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01" />
    </svg>
  );
}

function PlayIcon({ size = 16 }: { size?: number }) {
  return (
    <svg viewBox="0 0 24 24" width={size} height={size} fill="currentColor" aria-hidden>
      <path d="M7 4.5v15l12.5-7.5z" />
    </svg>
  );
}

function QueueIcon({ size = 16 }: { size?: number }) {
  return (
    <svg {...ICON_PROPS} width={size} height={size}>
      <path d="M3 6h13M3 12h13M3 18h8M18 15v6M15 18h6" />
    </svg>
  );
}

function SaveIcon({ size = 16 }: { size?: number }) {
  return (
    <svg {...ICON_PROPS} width={size} height={size}>
      <path d="M3 6h12M3 12h12M3 18h6M16 14l3 3 3-6" />
    </svg>
  );
}

function SearchIcon({ size = 16 }: { size?: number }) {
  return (
    <svg {...ICON_PROPS} width={size} height={size}>
      <circle cx="11" cy="11" r="7" />
      <path d="m20 20-3.5-3.5" />
    </svg>
  );
}

function errorText(error: unknown): string {
  return error instanceof Error && error.message ? error.message : String(error);
}

function trackLine(track: Track): string {
  return [track.artist, track.album].filter(Boolean).join(' · ');
}

/** How far along the way a stop sounds (0 = like the start, 1 = like the end). */
export function journeyPosition(stop: SoundJourneyTrack): number {
  const a = Math.max(0, stop.to_start);
  const b = Math.max(0, stop.to_end);
  return a + b > 0 ? b / (a + b) : 0.5;
}

/** The panel; App renders it while a request is open. */
export default function JourneyPanel({ request, variant, queue, onPlay, onQueue, onClose }: Props) {
  const { trackId } = request;
  const [phase, setPhase] = useState<Phase>('pick');
  const [start, setStart] = useState<Track | null>(null);
  const [destination, setDestination] = useState<Track | null>(null);
  const [length, setLength] = useState<number>(DEFAULT_LENGTH);
  const [stops, setStops] = useState<SoundJourneyTrack[]>([]);
  const [error, setError] = useState('');
  const [pickNote, setPickNote] = useState('');
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<Track[] | null>(null);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState('');
  const [saveError, setSaveError] = useState('');

  useEffect(() => {
    let alive = true;
    api.track(trackId).then((t) => { if (alive) setStart(t); }).catch(() => {});
    return () => { alive = false; };
  }, [trackId]);

  // Search as the user types (a short pause first).
  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setResults(null);
      return;
    }
    let alive = true;
    const timer = window.setTimeout(() => {
      api.search({ q, limit: SEARCH_LIMIT, page: 1, search_mode: 'mobile_tracks' })
        .then((found) => { if (alive) setResults(found.tracks ?? []); })
        .catch(() => { if (alive) setResults([]); });
    }, SEARCH_DELAY_MS);
    return () => { alive = false; window.clearTimeout(timer); };
  }, [query]);

  // Build the journey once a destination is picked (and again when the length changes).
  useEffect(() => {
    if (!destination) return;
    let alive = true;
    setPhase('loading');
    setSaved('');
    setSaveError('');
    api.soundJourney(trackId, destination.id, length)
      .then((result) => {
        if (!alive) return;
        setStops(result.tracks);
        setPhase('ready');
      })
      .catch((e: unknown) => {
        if (!alive) return;
        const message = errorText(e);
        if (message === 'no_profile_start') {
          setPhase('no_profile_start');
        } else if (message === 'no_profile_end' || message === 'same_song') {
          setPickNote(message === 'same_song' ? JOURNEY_SAME_SONG : JOURNEY_END_NO_PROFILE);
          setDestination(null);
          setPhase('pick');
        } else {
          setError(message);
          setPhase('error');
        }
      });
    return () => { alive = false; };
  }, [trackId, destination, length]);

  const suggestions = useMemo(
    () => queue
      .filter((t) => isLibraryTrackId(t.id) && String(t.id) !== String(trackId))
      .slice(0, QUEUE_SUGGESTIONS),
    [queue, trackId],
  );

  const choose = useCallback((track: Track) => {
    setPickNote('');
    setDestination(track);
  }, []);

  const source: QueueSource = { type: 'radio', id: trackId };
  const save = useCallback(async () => {
    const first = stops[0];
    const last = stops[stops.length - 1];
    if (!first || !last) return;
    setSaving(true);
    setSaveError('');
    try {
      const base = journeyPlaylistName(first, last);
      // The same two ends again: "(2)", "(3)", … until a name is free.
      for (let n = 1; n <= SAVE_ATTEMPTS; n += 1) {
        const name = n === 1 ? base : `${base} (${n})`;
        try {
          const playlist = await api.playlists.create(name);
          await api.playlists.addTracks(playlist.id, stops.map((t) => t.id));
          setSaved(journeySavedText(name));
          return;
        } catch (e) {
          if (!NAME_TAKEN.test(errorText(e)) || n === SAVE_ATTEMPTS) throw e;
        }
      }
    } catch (e) {
      setSaveError(errorText(e));
    } finally {
      setSaving(false);
    }
  }, [stops]);

  const pickList = (tracks: Track[], label: string) => (
    <ol style={S.list} aria-label={label}>
      {tracks.map((t) => (
        <li key={String(t.id)}>
          <button type="button" style={S.row} onClick={() => choose(t)}>
            <span style={S.rowMain}>
              <span style={S.rowTitle}>{t.title || t.file_name}</span>
              <span style={S.rowMeta}>{trackLine(t)}</span>
            </span>
            <span style={S.rowTime}>{formatDuration(t.duration)}</span>
          </button>
        </li>
      ))}
    </ol>
  );

  const picker = (
    <>
      <div style={J.pickTitle}>{JOURNEY_PICK_TITLE}</div>
      {pickNote && <div role="status" style={J.note}>{pickNote}</div>}
      <label style={J.searchBox}>
        <SearchIcon size={15} />
        <input
          type="search"
          value={query}
          autoFocus
          placeholder={JOURNEY_SEARCH_PLACEHOLDER}
          aria-label={JOURNEY_SEARCH_PLACEHOLDER}
          onChange={(e) => setQuery(e.target.value)}
          style={J.searchInput}
        />
      </label>
      {results !== null && (results.length
        ? pickList(results.filter((t) => String(t.id) !== String(trackId)), JOURNEY_SEARCH_PLACEHOLDER)
        : <div style={S.message}>{JOURNEY_NO_RESULTS}</div>)}
      {results === null && suggestions.length > 0 && (
        <>
          <div style={J.sectionLabel}>{JOURNEY_FROM_QUEUE}</div>
          {pickList(suggestions, JOURNEY_FROM_QUEUE)}
        </>
      )}
    </>
  );

  const journey = (
    <>
      <div style={J.lengthRow} role="group" aria-label="Journey length">
        {JOURNEY_LENGTHS.map((n) => (
          <button
            key={n}
            type="button"
            aria-pressed={length === n}
            style={{ ...J.lengthChip, ...(length === n ? J.lengthChipActive : null) }}
            onClick={() => setLength(n)}
          >
            <LengthIcon />{n} tracks
          </button>
        ))}
      </div>
      <div style={J.actions}>
        <button
          type="button"
          aria-label={JOURNEY_PLAY_LABEL}
          title={JOURNEY_PLAY_LABEL}
          style={hybridControlStyles.primaryButton}
          disabled={!stops.length}
          onClick={() => { onPlay(stops, stops[0], source); onClose(); }}
        >
          <PlayIcon />
        </button>
        <button
          type="button"
          style={J.action}
          disabled={!stops.length}
          onClick={() => { onQueue(stops); onClose(); }}
        >
          <QueueIcon />{JOURNEY_QUEUE_LABEL}
        </button>
        <button
          type="button"
          style={J.action}
          disabled={!stops.length || saving || Boolean(saved)}
          onClick={() => { void save(); }}
        >
          <SaveIcon />{JOURNEY_SAVE_LABEL}
        </button>
        <button
          type="button"
          style={{ ...J.action, marginLeft: 'auto' }}
          onClick={() => { setDestination(null); setPhase('pick'); }}
        >
          {JOURNEY_CHANGE_LABEL}
        </button>
      </div>
      {saved && <div role="status" style={J.note}>{saved}</div>}
      {saveError && <div role="alert" style={{ ...J.note, color: 'var(--danger)' }}>{saveError}</div>}
      <ol style={S.list} aria-label={JOURNEY_TITLE}>
        {stops.map((stop, i) => (
          <li key={String(stop.id)}>
            <button
              type="button"
              style={S.row}
              aria-label={`Play from ${stop.title || stop.file_name}`}
              onClick={() => { onPlay(stops, stop, source); onClose(); }}
            >
              <span style={J.stopNumber}>{i + 1}</span>
              <span style={S.rowMain}>
                <span style={S.rowTitle}>{stop.title || stop.file_name}</span>
                <span style={S.rowMeta}>{trackLine(stop)}</span>
              </span>
              <span style={J.track} aria-hidden>
                <span style={{ ...J.marker, left: `${Math.round(journeyPosition(stop) * 100)}%` }} />
              </span>
              <span style={S.rowTime}>{formatDuration(stop.duration)}</span>
            </button>
          </li>
        ))}
      </ol>
    </>
  );

  const body = (
    <>
      {phase === 'pick' && picker}
      {phase === 'loading' && <div style={S.message}>Loading…</div>}
      {phase === 'no_profile_start' && <div role="status" style={S.message}>{NO_PROFILE_TEXT}</div>}
      {phase === 'error' && <div role="alert" style={{ ...S.message, color: 'var(--danger)' }}>{error}</div>}
      {phase === 'ready' && journey}
    </>
  );

  const ends = start && (
    <span style={J.ends}>
      <span style={J.endName}>{start.title || start.file_name}</span>
      {destination && (
        <>
          <span aria-hidden style={J.arrow}>→</span>
          <span style={J.endName}>{destination.title || destination.file_name}</span>
        </>
      )}
    </span>
  );

  if (variant === 'sheet') {
    return (
      <MobileBottomSheet title={JOURNEY_TITLE} onClose={onClose}>
        <div style={{ padding: '0 16px' }}>
          {ends && <div style={S.seedLine}>{ends}</div>}
          {body}
        </div>
      </MobileBottomSheet>
    );
  }

  return (
    <div style={S.overlay} onClick={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div role="dialog" aria-modal="true" aria-label={JOURNEY_TITLE} style={S.dialog}>
        <div style={S.header}>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 3, minWidth: 0 }}>
            <span style={S.kind}>
              <JourneyIcon size={14} />{JOURNEY_TITLE}
            </span>
            {ends && <span style={S.title}>{ends}</span>}
          </div>
          <button type="button" aria-label="Close" onClick={onClose} style={S.close}>✕</button>
        </div>
        <div style={S.scroll}>{body}</div>
      </div>
    </div>
  );
}

const J: Record<string, React.CSSProperties> = {
  pickTitle: { fontSize: 15, fontWeight: 700, margin: '4px 0 10px' },
  note: { fontSize: 13.5, color: 'var(--text-muted)', margin: '0 0 10px' },
  searchBox: {
    display: 'flex', alignItems: 'center', gap: 8, padding: '0 12px', minHeight: 40, marginBottom: 10,
    border: '1px solid var(--border)', borderRadius: 10, background: 'var(--surface-subtle)',
    color: 'var(--text-muted)',
  },
  searchInput: {
    flex: 1, minWidth: 0, background: 'none', border: 'none', outline: 'none', color: 'var(--text)',
    fontFamily: 'inherit', fontSize: 14, padding: '9px 0',
  },
  sectionLabel: {
    fontSize: 11, fontWeight: 700, letterSpacing: 1.2, textTransform: 'uppercase', color: 'var(--text-muted)',
    margin: '6px 0 4px',
  },
  lengthRow: { display: 'flex', gap: 6, marginBottom: 10, flexWrap: 'wrap' },
  actions: { display: 'flex', gap: 8, marginBottom: 10, flexWrap: 'wrap' },
  action: { ...hybridControlStyles.secondaryButton, whiteSpace: 'nowrap' },
  lengthChip: {
    display: 'inline-flex', alignItems: 'center', gap: 6, minHeight: 30, padding: '0 12px', borderRadius: 999,
    border: '1px solid var(--border)', background: 'none', color: 'var(--text-muted)', cursor: 'pointer',
    fontFamily: 'inherit', fontSize: 12.5, fontWeight: 700, whiteSpace: 'nowrap',
  },
  lengthChipActive: {
    borderColor: 'var(--accent)', color: 'var(--accent)',
    background: 'color-mix(in srgb, var(--accent) 14%, transparent)',
  },
  ends: { display: 'inline-flex', alignItems: 'center', gap: 8, minWidth: 0, maxWidth: '100%' },
  endName: { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', minWidth: 0 },
  arrow: { color: 'var(--accent)', flexShrink: 0 },
  stopNumber: {
    width: 22, flexShrink: 0, textAlign: 'right', fontSize: 12, color: 'var(--text-muted)',
    fontVariantNumeric: 'tabular-nums',
  },
  track: {
    position: 'relative', width: 56, height: 4, borderRadius: 2, flexShrink: 0,
    background: 'var(--divider-subtle, var(--border))',
  },
  marker: {
    position: 'absolute', top: -3, width: 10, height: 10, marginLeft: -5, borderRadius: '50%',
    background: 'var(--accent)', opacity: 0.85,
  },
};
