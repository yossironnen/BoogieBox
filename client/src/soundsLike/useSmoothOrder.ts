/**
 * Smooth Order: plays a playlist so that each track leads into the next. The server works out the order from sound
 * profiles; the playlist itself is never changed.
 */

import { useCallback, useEffect, useRef, useState } from 'react';
import { api } from '../api';
import type { ClientEntityId, PlaylistTrack } from '../types';
import { useSoundProfilesAvailable } from './soundsLike';

export const SMOOTH_ORDER_LABEL = 'Smooth Order';
export const SMOOTH_ORDER_ACTION = 'Play in smooth order';
const MIN_TRACKS = 3;
const MAX_TRACKS = 500;
const TOO_MANY = `Smooth Order works on up to ${MAX_TRACKS} tracks`;
const TOO_FEW = `Smooth Order needs at least ${MIN_TRACKS} tracks`;

/** Why a playlist of this length can't be ordered, or null when it can. */
export function smoothOrderLimit(trackCount: number): string | null {
  if (trackCount > MAX_TRACKS) return TOO_MANY;
  return trackCount < MIN_TRACKS ? TOO_FEW : null;
}

/** `tracks` in the order of `trackIds`; tracks the answer doesn't know go last, as listed. */
export function inSmoothOrder<T extends { id: unknown }>(tracks: T[], trackIds: ClientEntityId[]): T[] {
  const place = new Map(trackIds.map((id, index) => [String(id), index]));
  const at = (track: T) => place.get(String(track.id)) ?? trackIds.length;
  return [...tracks].sort((a, b) => at(a) - at(b));
}

function failureMessage(error: unknown): string {
  const code = error instanceof Error ? error.message : '';
  if (code === 'no_profile') return 'These tracks don’t have sound profiles yet.';
  if (code === 'too_many_tracks') return TOO_MANY;
  return 'Couldn’t work out a smooth order.';
}

export interface SmoothOrder {
  /** False until the server has sound profiles: the button is left out. */
  available: boolean;
  /** Why the button is off, or null. */
  limit: string | null;
  busy: boolean;
  start: () => void;
}

/** `onError` gets the message to show, or an empty string when a new try starts. */
export function useSmoothOrder({ playlistId, tracks, onPlay, onError }: {
  playlistId: ClientEntityId | null;
  tracks: PlaylistTrack[];
  onPlay: (ordered: PlaylistTrack[]) => void;
  onError: (message: string) => void;
}): SmoothOrder {
  const available = useSoundProfilesAvailable();
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);
  // Leaving the playlist drops an answer still on its way.
  const visitRef = useRef(0);
  const latest = useRef({ tracks, onPlay, onError });
  latest.current = { tracks, onPlay, onError };
  const limit = smoothOrderLimit(tracks.length);

  useEffect(() => () => {
    visitRef.current += 1;
    busyRef.current = false;
    setBusy(false);
  }, [playlistId]);

  const start = useCallback(() => {
    if (playlistId == null || busyRef.current || smoothOrderLimit(latest.current.tracks.length)) return;
    const visit = visitRef.current;
    busyRef.current = true;
    setBusy(true);
    latest.current.onError('');
    const settle = (then: () => void) => {
      if (visit !== visitRef.current) return;
      busyRef.current = false;
      setBusy(false);
      then();
    };
    api.playlists.smoothOrder(playlistId).then(
      ({ trackIds }) => settle(() => {
        const ordered = inSmoothOrder(latest.current.tracks, trackIds);
        if (ordered.length) latest.current.onPlay(ordered);
      }),
      (error) => settle(() => latest.current.onError(failureMessage(error))),
    );
  }, [playlistId]);

  return { available, limit, busy, start };
}
