/**
 * Pure helpers for the saved play queue (wip/browser-queue-persistence-plan.md): what is saved, how a saved
 * queue becomes the player's queue again, and when it is too old to restore.
 */
import type { QueueSource, Track } from '../types';
import { isLiveTrack } from '../radioStations';
import type { PlayQueueWebState, RepeatMode, SavedPlayQueue } from './playQueueTypes';

/** Most entries the server keeps (`MAX_PLAY_QUEUE`). */
export const MAX_SAVED_ENTRIES = 1000;
/** Entries kept before the current one when a longer queue is cut (`KEEP_BEFORE_CURRENT` on the server). */
export const KEEP_BEFORE_CURRENT = 100;
/** A saved queue unchanged for longer than this is not restored (decision Q4). */
export const MAX_RESTORE_AGE_MS = 30 * 24 * 60 * 60 * 1000;
/** Position saves while playing. */
export const POSITION_SAVE_INTERVAL_MS = 10_000;
/** Queue changes are saved this long after the last one. */
export const SAVE_DEBOUNCE_MS = 500;
/** A returning page re-reads the saved queue at most this often. */
export const PICK_UP_MIN_INTERVAL_MS = 5_000;

const DEVICE_ID_KEY = 'boogiebox.deviceId';
let sessionDeviceId: string | null = null;

function randomId(): string {
  try {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return crypto.randomUUID();
  } catch { /* fall through */ }
  return `d${Date.now().toString(36)}${Math.random().toString(36).slice(2, 10)}`;
}

/** This browser's (or desktop app's) id, kept in `localStorage`; one per page load when storage is blocked. */
export function deviceId(): string {
  try {
    const stored = localStorage.getItem(DEVICE_ID_KEY);
    if (stored) return stored;
    const created = randomId();
    localStorage.setItem(DEVICE_ID_KEY, created);
    return created;
  } catch {
    sessionDeviceId ??= randomId();
    return sessionDeviceId;
  }
}

/** The `changedBy` name this client saves under. */
export function clientName(options: { mobile: boolean; desktopApp: boolean }): string {
  if (options.desktopApp) return 'BoogieBox desktop';
  return options.mobile ? 'BoogieBox mobile' : 'BoogieBox web';
}

/** Entry ids of a queue, in order. */
export function queueIds(queue: Track[]): string[] {
  return queue.map((track) => String(track.id));
}

/** Changes whenever the queue's entries or their order change. */
export function queueSignature(queue: Track[]): string {
  return queueIds(queue).join('\u0001');
}

/** A queue mirrored from a Play On speaker is already kept on the server; it is never saved here. */
export function isPersistableQueue(queue: Track[]): boolean {
  return !queue.some((track) => track.remoteQid != null);
}

/** The part of a longer queue that is saved: `[start, end)`, the same rule as the server. */
export function keptWindow(length: number, currentIndex: number | null): [number, number] {
  if (length <= MAX_SAVED_ENTRIES) return [0, length];
  const current = Math.min(Math.max(currentIndex ?? 0, 0), length - 1);
  const start = Math.min(Math.max(current - KEEP_BEFORE_CURRENT, 0), length - MAX_SAVED_ENTRIES);
  return [start, start + MAX_SAVED_ENTRIES];
}

export function webStateOf(queueSource: QueueSource | undefined, shuffled: boolean, repeatMode: RepeatMode): PlayQueueWebState {
  return { ...(queueSource ? { queueSource } : {}), shuffled, repeatMode };
}

export function webStateSignature(state: PlayQueueWebState): string {
  return JSON.stringify([state.queueSource?.type ?? null, state.queueSource?.id ?? null,
    state.queueSource?.rememberProgress ?? null, state.shuffled ?? false, state.repeatMode ?? 'off']);
}

/** `changedAt` (`YYYY-MM-DD HH:MM:SS`, UTC) as epoch ms, or null when unreadable. */
export function changedAtMs(changedAt: string): number | null {
  const ms = Date.parse(`${changedAt.trim().replace(' ', 'T')}Z`);
  return Number.isFinite(ms) ? ms : null;
}

export function isTooOldToRestore(changedAt: string, nowMs: number): boolean {
  const ms = changedAtMs(changedAt);
  return ms != null && nowMs - ms > MAX_RESTORE_AGE_MS;
}

function isRepeatMode(value: unknown): value is RepeatMode {
  return value === 'off' || value === 'one' || value === 'all';
}

/** A saved queue as the player's queue. */
export interface RestoredQueue {
  queue: Track[];
  currentIndex: number;
  positionSec: number;
  queueSource?: QueueSource;
  shuffled: boolean;
  repeatMode: RepeatMode;
}

/**
 * Builds the player's queue from a saved one. Mixes and stations come from `items` (built by the caller from
 * the mix and station lists); entries it can't build are dropped like the server drops missing tracks, and the
 * current entry moves to the next one that exists (or the last one before it), position 0. A live station
 * restores without a position. `null` when nothing is left.
 */
export function restoredQueue(saved: SavedPlayQueue, items: ReadonlyMap<string, Track>): RestoredQueue | null {
  const queue: Track[] = [];
  let currentIndex: number | null = null;
  let moved = false;
  saved.entries.forEach((entry, i) => {
    const track = entry.kind === 'track' ? entry.track ?? null : items.get(entry.id) ?? null;
    if (!track) {
      if (saved.currentIndex === i) moved = true;
      return;
    }
    if (saved.currentIndex === i || (moved && currentIndex == null)) currentIndex = queue.length;
    queue.push(track);
  });
  if (queue.length === 0) return null;
  if (currentIndex == null && moved) currentIndex = queue.length - 1;
  const index = currentIndex ?? 0;
  const keepsPosition = currentIndex != null && !moved && !isLiveTrack(queue[index]);
  const state = saved.webState ?? {};
  return {
    queue,
    currentIndex: index,
    positionSec: keepsPosition ? Math.max(0, saved.positionSec || 0) : 0,
    ...(state.queueSource ? { queueSource: state.queueSource } : {}),
    shuffled: state.shuffled === true,
    repeatMode: isRepeatMode(state.repeatMode) ? state.repeatMode : 'off',
  };
}

/** Whether a page showing `revision` (null: no saved queue known) should take this saved queue. */
export function isNewerElsewhere(saved: SavedPlayQueue, knownRevision: number | null, ownDeviceId: string,
  shown: { currentIndex: number; positionSec: number } | null): boolean {
  if (knownRevision == null || saved.revision !== knownRevision) return true;
  if (saved.deviceId === ownDeviceId) return false;
  // Same queue, moved on by another device (or an app).
  if (!shown) return true;
  return saved.currentIndex !== shown.currentIndex || Math.abs(saved.positionSec - shown.positionSec) > 2;
}
