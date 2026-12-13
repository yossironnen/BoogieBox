/**
 * "Sounds Like This" (a list of tracks whose sound profile is closest to a track's) and Sound Radio (plays a
 * queue that starts with the track). One panel answers both: a modal on desktop, a bottom sheet on mobile. Sound
 * Radio shows the panel only when it can't start (no profile, or an error).
 */

import React, { useCallback, useEffect, useState } from 'react';
import { api } from '../api';
import MobileBottomSheet from '../mobile/components/MobileBottomSheet';
import { hybridControlStyles } from '../hybridPreview';
import type { QueueSource, SoundsLikeTrack, Track } from '../types';
import type { SoundsLikeRequest } from './soundsLike';

export const SOUNDS_LIKE_TITLE = 'Sounds Like This';
export const SOUND_RADIO_LABEL = 'Sound Radio';
export const NO_PROFILE_TEXT = 'This track has no sound profile yet.';
/** How many tracks the list shows. */
const LIST_LIMIT = 50;

type Phase = 'loading' | 'ready' | 'no_profile' | 'error';

interface Props {
  request: SoundsLikeRequest;
  variant: 'modal' | 'sheet';
  /** Plays `tracks` from `start` as the queue. */
  onPlay: (tracks: Track[], start: Track, source: QueueSource) => void;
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

/** Waveform glyph: the sound-profile features' icon. */
export function SoundWaveIcon({ size = 16 }: { size?: number }) {
  return (
    <svg {...ICON_PROPS} width={size} height={size}>
      <path d="M3 12h1M7 8v8M11 4v16M15 7v10M19 10v4" />
    </svg>
  );
}

export function formatDuration(seconds: number | null | undefined): string {
  if (!seconds || seconds <= 0) return '';
  const total = Math.round(seconds);
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
}

function isNoProfile(error: unknown): boolean {
  return error instanceof Error && error.message === 'no_profile';
}

function errorText(error: unknown): string {
  return error instanceof Error && error.message ? error.message : String(error);
}

/** The panel; App renders it while a request is open. */
export default function SoundsLikePanel({ request, variant, onPlay, onClose }: Props) {
  const [phase, setPhase] = useState<Phase>('loading');
  const [seed, setSeed] = useState<Track | null>(null);
  const [tracks, setTracks] = useState<SoundsLikeTrack[]>([]);
  const [error, setError] = useState('');
  const [radioBusy, setRadioBusy] = useState(false);
  const { trackId, mode } = request;

  const fail = useCallback((e: unknown) => {
    if (isNoProfile(e)) {
      setPhase('no_profile');
    } else {
      setError(errorText(e));
      setPhase('error');
    }
  }, []);

  const startRadio = useCallback(async () => {
    setRadioBusy(true);
    try {
      const radio = await api.soundRadio(trackId);
      if (!radio.tracks.length) {
        setPhase('no_profile');
        return;
      }
      onPlay(radio.tracks, radio.tracks[0], { type: 'radio', id: trackId });
      onClose();
    } catch (e) {
      fail(e);
    } finally {
      setRadioBusy(false);
    }
  }, [trackId, onPlay, onClose, fail]);

  useEffect(() => {
    let alive = true;
    setPhase('loading');
    setError('');
    if (mode === 'radio') {
      void startRadio();
      return () => { alive = false; };
    }
    api.soundsLike(trackId, LIST_LIMIT)
      .then((result) => {
        if (!alive) return;
        setSeed(result.seed);
        setTracks(result.tracks);
        setPhase('ready');
      })
      .catch((e: unknown) => { if (alive) fail(e); });
    return () => { alive = false; };
    // startRadio is stable per request; re-running on its identity would start the radio twice.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [trackId, mode, fail]);

  // Sound Radio stays out of sight while it starts.
  if (mode === 'radio' && (phase === 'loading' || phase === 'ready')) return null;

  const seedLine = seed ? [seed.title || seed.file_name, seed.artist].filter(Boolean).join(' · ') : '';
  const body = (
    <>
      {phase === 'loading' && <div style={S.message}>Loading…</div>}
      {phase === 'no_profile' && <div role="status" style={S.message}>{NO_PROFILE_TEXT}</div>}
      {phase === 'error' && <div role="alert" style={{ ...S.message, color: 'var(--danger)' }}>{error}</div>}
      {phase === 'ready' && (
        <>
          <div style={S.actions}>
            <button
              type="button"
              style={hybridControlStyles.primaryButton}
              disabled={radioBusy}
              onClick={() => { void startRadio(); }}
            >
              <SoundWaveIcon />{SOUND_RADIO_LABEL}
            </button>
          </div>
          <ol style={S.list} aria-label={SOUNDS_LIKE_TITLE}>
            {tracks.map((track) => (
              <li key={String(track.id)}>
                <button
                  type="button"
                  style={S.row}
                  aria-label={`Play ${track.title || track.file_name}`}
                  onClick={() => { onPlay(tracks, track, { type: 'radio', id: trackId }); onClose(); }}
                >
                  <span style={S.rowMain}>
                    <span style={S.rowTitle}>{track.title || track.file_name}</span>
                    <span style={S.rowMeta}>{[track.artist, track.album].filter(Boolean).join(' · ')}</span>
                  </span>
                  <span style={S.rowTime}>{formatDuration(track.duration)}</span>
                </button>
              </li>
            ))}
          </ol>
        </>
      )}
    </>
  );

  if (variant === 'sheet') {
    return (
      <MobileBottomSheet title={SOUNDS_LIKE_TITLE} onClose={onClose}>
        <div style={{ padding: '0 16px' }}>
          {seedLine && <div style={S.seedLine}>{seedLine}</div>}
          {body}
        </div>
      </MobileBottomSheet>
    );
  }

  return (
    <div style={S.overlay} onClick={(e) => { if (e.target === e.currentTarget) onClose(); }}>
      <div role="dialog" aria-modal="true" aria-label={SOUNDS_LIKE_TITLE} style={S.dialog}>
        <div style={S.header}>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 3, minWidth: 0 }}>
            <span style={S.kind}>
              <SoundWaveIcon size={14} />{SOUNDS_LIKE_TITLE}
            </span>
            {seed && <span style={S.title}>{seed.title || seed.file_name}</span>}
            {seed && (seed.artist || seed.album) && (
              <span style={S.subtitle}>{[seed.artist, seed.album].filter(Boolean).join(' · ')}</span>
            )}
          </div>
          <button type="button" aria-label="Close" onClick={onClose} style={S.close}>✕</button>
        </div>
        <div style={S.scroll}>{body}</div>
      </div>
    </div>
  );
}

/** Shared with the journey panel. */
export const soundPanelStyles: Record<string, React.CSSProperties> = {
  overlay: {
    position: 'fixed', inset: 0, zIndex: 2000, background: 'rgba(0,0,0,0.65)',
    display: 'flex', alignItems: 'center', justifyContent: 'center', padding: 24,
  },
  dialog: {
    width: '100%', maxWidth: 640, maxHeight: '90vh', background: 'var(--surface)', border: '1px solid var(--border)',
    borderRadius: 12, display: 'flex', flexDirection: 'column', overflow: 'hidden',
    fontFamily: 'var(--font), monospace', color: 'var(--text)',
  },
  header: {
    padding: '18px 24px', borderBottom: '1px solid var(--border)', display: 'flex', alignItems: 'flex-start',
    justifyContent: 'space-between', gap: 12,
  },
  kind: {
    display: 'inline-flex', alignItems: 'center', gap: 6, fontSize: 11, fontWeight: 700, letterSpacing: 1.4,
    textTransform: 'uppercase', color: 'var(--accent)',
  },
  title: { fontSize: 18, fontWeight: 700, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  subtitle: { fontSize: 13.5, color: 'var(--text-muted)' },
  close: {
    background: 'none', border: 'none', color: 'var(--text-muted)', cursor: 'pointer', fontSize: 20, lineHeight: 1,
    padding: 4, flexShrink: 0,
  },
  scroll: { overflowY: 'auto', padding: '12px 24px 18px' },
  seedLine: { fontSize: 14, color: 'var(--text-muted)', marginBottom: 10 },
  message: { fontSize: 14, color: 'var(--text-muted)', padding: '16px 0', lineHeight: 1.6 },
  actions: { display: 'flex', gap: 8, marginBottom: 10 },
  list: { listStyle: 'none', margin: 0, padding: 0 },
  row: {
    width: '100%', display: 'flex', alignItems: 'center', gap: 12, padding: '8px 6px', background: 'none',
    border: 'none', borderBottom: '1px solid var(--border)', color: 'var(--text)', cursor: 'pointer',
    textAlign: 'left', fontFamily: 'inherit',
  },
  rowMain: { display: 'flex', flexDirection: 'column', gap: 2, minWidth: 0, flex: 1 },
  rowTitle: { fontSize: 14, fontWeight: 600, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  rowMeta: { fontSize: 12.5, color: 'var(--text-muted)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  rowTime: { fontSize: 12.5, color: 'var(--text-muted)', fontVariantNumeric: 'tabular-nums', flexShrink: 0 },
};
const S = soundPanelStyles;
