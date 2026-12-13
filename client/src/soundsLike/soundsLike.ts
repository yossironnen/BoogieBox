/**
 * Deep Analysis 2.0 "Sounds Like This" and Sound Radio (wip/deep-analysis-2-plan.md §4.4): the events any track
 * surface fires (App owns the panel that answers them), and whether the server has any sound profiles yet, so
 * menus can leave both entries out until it does.
 */

import { useEffect, useState } from 'react';
import { api } from '../api';
import { isLibraryTrackId } from '../radioStations';
import type { ClientEntityId } from '../types';

export const SOUNDS_LIKE_EVENT = 'boogiebox:soundslike';

/** `list` opens "Sounds Like This"; `radio` starts Sound Radio. */
export type SoundsLikeMode = 'list' | 'radio';

export interface SoundsLikeRequest {
  trackId: ClientEntityId;
  mode: SoundsLikeMode;
}

function dispatch(request: SoundsLikeRequest) {
  window.dispatchEvent(new CustomEvent<SoundsLikeRequest>(SOUNDS_LIKE_EVENT, { detail: request }));
}

/** Opens "Sounds Like This" for a track. */
export function openSoundsLike(trackId: ClientEntityId) {
  dispatch({ trackId, mode: 'list' });
}

/** Starts Sound Radio from a track. */
export function startSoundRadio(trackId: ClientEntityId) {
  dispatch({ trackId, mode: 'radio' });
}

export const JOURNEY_EVENT = 'boogiebox:journey';

export interface JourneyRequest {
  /** Where the journey starts; the destination is picked in the panel. */
  trackId: ClientEntityId;
}

/** Opens a sound journey from a track (the panel asks where to). */
export function openJourney(trackId: ClientEntityId) {
  window.dispatchEvent(new CustomEvent<JourneyRequest>(JOURNEY_EVENT, { detail: { trackId } }));
}

/** How long the "any profiles yet" answer is kept. */
const AVAILABILITY_TTL_MS = 5 * 60_000;
let cached: { at: number; available: boolean } | null = null;
let pending: Promise<boolean> | null = null;

/** Whether any track has a sound profile (asked at most every five minutes; a failed check counts as no). */
export function soundProfilesAvailable(): Promise<boolean> {
  if (cached && Date.now() - cached.at < AVAILABILITY_TTL_MS) return Promise.resolve(cached.available);
  if (!pending) {
    pending = Promise.resolve()
      .then(() => api.boogiemix.soundProfilesStatus())
      .then((status) => status.profiled > 0)
      .catch(() => false)
      .then((available) => {
        cached = { at: Date.now(), available };
        pending = null;
        return available;
      });
  }
  return pending;
}

/** Forgets the cached answer (tests). */
export function resetSoundProfilesAvailability() {
  cached = null;
  pending = null;
}

/** The cached answer right away, refreshed in the background. */
export function useSoundProfilesAvailable(): boolean {
  const [available, setAvailable] = useState(() => cached?.available ?? false);
  useEffect(() => {
    let alive = true;
    void soundProfilesAvailable().then((value) => { if (alive) setAvailable(value); });
    return () => { alive = false; };
  }, []);
  return available;
}

/** Whether a track can offer the two entries: profiles exist and it is a library track (not a mix or a station). */
export function canSoundsLike(trackId: ClientEntityId | null | undefined, available: boolean): boolean {
  return available && isLibraryTrackId(trackId);
}
