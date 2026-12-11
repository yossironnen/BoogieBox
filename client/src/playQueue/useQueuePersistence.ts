/**
 * Keeps the user's play queue on the server so it survives reloads and follows them between devices
 * (wip/browser-queue-persistence-plan.md). One saved queue per user, shared with Subsonic apps.
 *
 * - Restores once after sign-in, paused (nothing autoplays), unless something already plays here.
 * - Saves the whole queue when its entries, source, shuffle or repeat change; the current entry and position
 *   every 10 s while playing, on pause and when the page closes.
 * - A paused page that comes back into view takes a newer queue saved by another device (decision R3); a
 *   playing page is never replaced. A page whose position save is refused (another device changed the queue)
 *   stops saving position until it is used again, and saves its whole queue when playback starts here.
 */
import { useCallback, useEffect, useRef } from 'react';
import { api } from '../api';
import type { PlayerState } from '../components/Player';
import { mixOutputToTrack } from '../components/PlaylistsView';
import { radioStationTrack } from '../radioStations';
import type { Track } from '../types';
import type { RepeatMode, SavedPlayQueue } from './playQueueTypes';
import {
  MAX_SAVED_ENTRIES,
  PICK_UP_MIN_INTERVAL_MS,
  POSITION_SAVE_INTERVAL_MS,
  SAVE_DEBOUNCE_MS,
  deviceId,
  isNewerElsewhere,
  isPersistableQueue,
  isTooOldToRestore,
  keptWindow,
  queueIds,
  queueSignature,
  restoredQueue,
  webStateOf,
  webStateSignature,
  type RestoredQueue,
} from './queuePersistence';

export interface QueuePersistenceOptions {
  /** Signed-in user; `null` turns persistence off. */
  userId: string | null;
  /** This page (or the desktop app's engine) plays; `false` while a Play On speaker is the target. */
  playsHere: boolean;
  playerState: PlayerState;
  shuffled: boolean;
  repeatMode: RepeatMode;
  /** Current position of the playing item, in seconds. */
  getPosition: () => number;
  /** "BoogieBox web", "BoogieBox mobile" or "BoogieBox desktop". */
  clientName: string;
  /** Applies a restored queue: player state (paused, `resumeAt` set) plus shuffle and repeat. */
  onRestore: (state: PlayerState, restored: RestoredQueue) => void;
}

/** Mix and station items for the saved entries that need them (one list request per kind, only when used). */
async function buildItems(saved: SavedPlayQueue): Promise<Map<string, Track>> {
  const items = new Map<string, Track>();
  const kinds = new Set(saved.entries.map((entry) => entry.kind));
  const [outputs, stations] = await Promise.all([
    kinds.has('mix') ? api.boogiemix.listAllOutputs().catch(() => []) : Promise.resolve([]),
    kinds.has('radio') ? api.radioStations.list().catch(() => []) : Promise.resolve([]),
  ]);
  for (const output of outputs) {
    items.set(`boogiemix:${output.id}`, mixOutputToTrack(output, output.playlist_name || output.name));
  }
  for (const station of stations) items.set(`radio:${station.id}`, radioStationTrack(station));
  return items;
}

export function useQueuePersistence(options: QueuePersistenceOptions): void {
  const optionsRef = useRef(options);
  optionsRef.current = options;
  const ownDevice = useRef<string>('');
  if (!ownDevice.current) ownDevice.current = deviceId();

  /** `restoring` until the first read is done: nothing is saved before, or the empty start would clear it. */
  const phaseRef = useRef<'off' | 'restoring' | 'ready'>('off');
  /** Revision of the saved queue this page shows; null when there is none (or it is unknown). */
  const revisionRef = useRef<number | null>(null);
  /** Queue + web state as last saved or restored. */
  const savedSigRef = useRef<string>('');
  /** First saved index of the queue (queues over 1,000 entries are saved around the current one). */
  const windowStartRef = useRef(0);
  const lastPositionRef = useRef<{ index: number; sec: number } | null>(null);
  /** Another device changed the queue since this page saved it. */
  const staleRef = useRef(false);
  /** Played or moved since the queue was restored. Until then the player's position (0 while the restored
   *  track loads) must not overwrite the saved one. */
  const touchedRef = useRef(true);
  const lastPickUpRef = useRef(0);
  const saveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const { userId, playsHere, playerState, shuffled, repeatMode } = options;
  const persistable = isPersistableQueue(playerState.queue);
  const signature = `${queueSignature(playerState.queue)}\u0002${webStateSignature(
    webStateOf(playerState.queueSource, shuffled, repeatMode))}`;

  const canSave = useCallback(() => {
    const o = optionsRef.current;
    return phaseRef.current === 'ready' && o.userId != null && o.playsHere && isPersistableQueue(o.playerState.queue);
  }, []);

  const saveQueue = useCallback(async () => {
    if (!canSave()) return;
    const o = optionsRef.current;
    const { queue, currentIndex, queueSource } = o.playerState;
    const sig = `${queueSignature(queue)}\u0002${webStateSignature(webStateOf(queueSource, o.shuffled, o.repeatMode))}`;
    const [start, end] = keptWindow(queue.length, queue.length ? currentIndex : null);
    const positionSec = queue.length ? o.getPosition() : 0;
    try {
      const { revision } = await api.playQueue.save({
        ids: queueIds(queue.slice(start, end)),
        currentIndex: queue.length ? currentIndex - start : null,
        positionSec,
        webState: queue.length ? webStateOf(queueSource, o.shuffled, o.repeatMode) : null,
        deviceId: ownDevice.current,
        client: o.clientName,
      });
      revisionRef.current = revision > 0 ? revision : null;
      savedSigRef.current = sig;
      windowStartRef.current = start;
      lastPositionRef.current = queue.length ? { index: currentIndex, sec: positionSec } : null;
      staleRef.current = false;
      touchedRef.current = true;
    } catch { /* the next change or position save tries again */ }
  }, [canSave]);

  const savePosition = useCallback((closing = false) => {
    if (!canSave() || staleRef.current || revisionRef.current == null || !touchedRef.current) return;
    const o = optionsRef.current;
    const { queue, currentIndex } = o.playerState;
    if (!queue.length) return;
    const index = currentIndex - windowStartRef.current;
    if (index < 0 || index >= Math.min(queue.length - windowStartRef.current, MAX_SAVED_ENTRIES)) {
      // The current entry left the saved part of a long queue: save the queue around it instead.
      if (!closing) void saveQueue();
      return;
    }
    const sec = o.getPosition();
    const last = lastPositionRef.current;
    if (!closing && last && last.index === currentIndex && Math.abs(last.sec - sec) < 1) return;
    lastPositionRef.current = { index: currentIndex, sec };
    const request = api.playQueue.position({
      revision: revisionRef.current, currentIndex: index, positionSec: sec,
      deviceId: ownDevice.current, client: o.clientName,
    }, { closing });
    request.then((result) => {
      if (result && !result.saved) staleRef.current = true;
    }).catch(() => {});
  }, [canSave, saveQueue]);

  const applySaved = useCallback(async (saved: SavedPlayQueue) => {
    const restored = restoredQueue(saved, await buildItems(saved));
    const o = optionsRef.current;
    if (!restored || o.playerState.isPlaying) return false;
    const playToken = o.playerState.playToken + 1;
    const current = restored.queue[restored.currentIndex];
    o.onRestore({
      queue: restored.queue,
      currentIndex: restored.currentIndex,
      isPlaying: false,
      playToken,
      ...(restored.queueSource ? { queueSource: restored.queueSource } : {}),
      ...(restored.positionSec > 0 ? { resumeAt: { playToken, trackId: current.id, sec: restored.positionSec } } : {}),
    }, restored);
    revisionRef.current = saved.revision;
    windowStartRef.current = 0;
    savedSigRef.current = `${queueSignature(restored.queue)}\u0002${webStateSignature(
      webStateOf(restored.queueSource, restored.shuffled, restored.repeatMode))}`;
    lastPositionRef.current = { index: restored.currentIndex, sec: restored.positionSec };
    staleRef.current = false;
    touchedRef.current = false;
    return true;
  }, []);

  // Restore once per sign-in.
  useEffect(() => {
    if (!userId) {
      phaseRef.current = 'off';
      revisionRef.current = null;
      savedSigRef.current = '';
      return;
    }
    let cancelled = false;
    phaseRef.current = 'restoring';
    void (async () => {
      try {
        const { queue: saved } = await api.playQueue.get();
        if (cancelled) return;
        const o = optionsRef.current;
        const busy = o.playerState.queue.length > 0 || !o.playsHere;
        if (saved && !busy && !isTooOldToRestore(saved.changedAt, Date.now())) {
          await applySaved(saved);
        } else if (saved) {
          // Something else is shown here: it becomes the saved queue at its next change.
          revisionRef.current = saved.revision;
        }
      } catch { /* start empty; the first change saves */ }
      if (!cancelled) phaseRef.current = 'ready';
    })();
    return () => { cancelled = true; };
  }, [userId, applySaved]);

  // Queue, source, shuffle or repeat changed: save the queue. Only the current entry moved: save the position.
  const currentIndex = playerState.currentIndex;
  useEffect(() => {
    if (!userId || !playsHere || !persistable || phaseRef.current !== 'ready') return;
    if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
    saveTimerRef.current = setTimeout(() => {
      saveTimerRef.current = null;
      if (signature !== savedSigRef.current) void saveQueue();
      else if (lastPositionRef.current?.index !== optionsRef.current.playerState.currentIndex) {
        touchedRef.current = true;
        savePosition();
      }
    }, SAVE_DEBOUNCE_MS);
    return () => {
      if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
    };
  }, [userId, playsHere, persistable, signature, currentIndex, saveQueue, savePosition]);

  // Position while playing; on pause; a page another device took over claims the queue again when it plays.
  const isPlaying = playerState.isPlaying;
  const wasPlayingRef = useRef(isPlaying);
  useEffect(() => {
    const was = wasPlayingRef.current;
    wasPlayingRef.current = isPlaying;
    if (!userId || !playsHere) return;
    if (isPlaying) touchedRef.current = true;
    if (was && !isPlaying) savePosition();
    if (!was && isPlaying && staleRef.current) void saveQueue();
    if (!isPlaying) return;
    const timer = setInterval(() => savePosition(), POSITION_SAVE_INTERVAL_MS);
    return () => clearInterval(timer);
  }, [userId, playsHere, isPlaying, savePosition, saveQueue]);

  // Closing: last position as a beacon. Coming back while paused: take a newer queue from another device.
  useEffect(() => {
    if (!userId) return;
    const pickUp = async () => {
      const o = optionsRef.current;
      if (phaseRef.current !== 'ready' || !o.playsHere || o.playerState.isPlaying) return;
      const now = Date.now();
      if (now - lastPickUpRef.current < PICK_UP_MIN_INTERVAL_MS) return;
      lastPickUpRef.current = now;
      try {
        const { queue: saved } = await api.playQueue.get();
        if (!saved || isTooOldToRestore(saved.changedAt, Date.now())) return;
        const p = optionsRef.current.playerState;
        const shown = p.queue.length
          ? { currentIndex: p.currentIndex - windowStartRef.current, positionSec: optionsRef.current.getPosition() }
          : null;
        if (isNewerElsewhere(saved, revisionRef.current, ownDevice.current, shown)) await applySaved(saved);
      } catch { /* keep what is shown */ }
    };
    const onVisibility = () => {
      if (document.visibilityState === 'hidden') savePosition(true);
      else void pickUp();
    };
    const onPageHide = () => savePosition(true);
    const onFocus = () => { void pickUp(); };
    document.addEventListener('visibilitychange', onVisibility);
    window.addEventListener('pagehide', onPageHide);
    window.addEventListener('focus', onFocus);
    return () => {
      document.removeEventListener('visibilitychange', onVisibility);
      window.removeEventListener('pagehide', onPageHide);
      window.removeEventListener('focus', onFocus);
    };
  }, [userId, savePosition, applySaved]);
}
