import { describe, expect, it } from 'vitest';
import type { Track } from '../types';
import type { SavedPlayQueue } from './playQueueTypes';
import {
  MAX_RESTORE_AGE_MS,
  changedAtMs,
  clientName,
  isNewerElsewhere,
  isPersistableQueue,
  isTooOldToRestore,
  keptWindow,
  queueSignature,
  restoredQueue,
  webStateOf,
  webStateSignature,
} from './queuePersistence';

const track = (id: string, extra: Partial<Track> = {}) => ({ id, title: id, ...extra }) as Track;

function saved(over: Partial<SavedPlayQueue> = {}): SavedPlayQueue {
  return {
    entries: [
      { id: 't1', kind: 'track', track: track('t1') },
      { id: 'boogiemix:m1', kind: 'mix' },
      { id: 'radio:s1', kind: 'radio' },
      { id: 't2', kind: 'track', track: track('t2') },
    ],
    currentIndex: 3,
    positionSec: 42,
    webState: { queueSource: { type: 'album', id: 'al1' }, shuffled: true, repeatMode: 'all' },
    revision: 4,
    changedAt: '2026-12-10 10:00:00',
    changedBy: 'BoogieBox web',
    deviceId: 'dev-a',
    ...over,
  };
}

describe('queue persistence helpers', () => {
  it('restores entries, position, source, shuffle and repeat', () => {
    const items = new Map([['boogiemix:m1', track('boogiemix:m1')], ['radio:s1', track('radio:s1', { live: true })]]);
    const restored = restoredQueue(saved(), items)!;
    expect(restored.queue.map((t) => t.id)).toEqual(['t1', 'boogiemix:m1', 'radio:s1', 't2']);
    expect(restored).toMatchObject({
      currentIndex: 3, positionSec: 42, shuffled: true, repeatMode: 'all', queueSource: { type: 'album', id: 'al1' },
    });
  });

  it('drops entries it cannot build and moves the current entry on, from the start', () => {
    // The mix is current and gone: the station after it becomes current, without a position.
    const restored = restoredQueue(saved({ currentIndex: 1 }), new Map([['radio:s1', track('radio:s1', { live: true })]]))!;
    expect(restored.queue.map((t) => t.id)).toEqual(['t1', 'radio:s1', 't2']);
    expect(restored.currentIndex).toBe(1);
    expect(restored.positionSec).toBe(0);
    // The last entry gone: the one before it.
    const last = restoredQueue(saved({
      entries: [{ id: 't1', kind: 'track', track: track('t1') }, { id: 'radio:x', kind: 'radio' }],
      currentIndex: 1,
    }), new Map())!;
    expect(last.currentIndex).toBe(0);
    expect(restoredQueue(saved({ entries: [{ id: 'radio:x', kind: 'radio' }], currentIndex: 0 }), new Map())).toBeNull();
  });

  it('restores a live station without a position, and defaults bad web state', () => {
    const items = new Map([['radio:s1', track('radio:s1', { live: true })]]);
    const restored = restoredQueue(saved({ currentIndex: 2, webState: { repeatMode: 'nope' as never } }), items)!;
    expect(restored.positionSec).toBe(0);
    expect(restored.repeatMode).toBe('off');
    expect(restored.shuffled).toBe(false);
    expect(restored.queueSource).toBeUndefined();
    expect(restoredQueue(saved({ currentIndex: null }), items)!.currentIndex).toBe(0);
  });

  it('keeps 1,000 entries around the current one, like the server', () => {
    expect(keptWindow(10, 5)).toEqual([0, 10]);
    expect(keptWindow(1500, 50)).toEqual([0, 1000]);
    expect(keptWindow(1500, 400)).toEqual([300, 1300]);
    expect(keptWindow(1500, 1499)).toEqual([500, 1500]);
    expect(keptWindow(1500, null)).toEqual([0, 1000]);
  });

  it('never saves a queue mirrored from a Play On speaker', () => {
    expect(isPersistableQueue([track('t1')])).toBe(true);
    expect(isPersistableQueue([track('t1', { remoteQid: 3 })])).toBe(false);
  });

  it('signatures change with order and web state', () => {
    expect(queueSignature([track('a'), track('b')])).not.toBe(queueSignature([track('b'), track('a')]));
    expect(webStateSignature(webStateOf(undefined, false, 'off')))
      .not.toBe(webStateSignature(webStateOf(undefined, true, 'off')));
  });

  it('reads server times as UTC and applies the 30-day rule', () => {
    const at = changedAtMs('2026-12-10 10:00:00')!;
    expect(new Date(at).toISOString()).toBe('2026-12-10T10:00:00.000Z');
    expect(isTooOldToRestore('2026-12-10 10:00:00', at + MAX_RESTORE_AGE_MS - 1)).toBe(false);
    expect(isTooOldToRestore('2026-12-10 10:00:00', at + MAX_RESTORE_AGE_MS + 1)).toBe(true);
    expect(isTooOldToRestore('garbage', at)).toBe(false);
  });

  it('takes a queue saved elsewhere, not its own', () => {
    expect(isNewerElsewhere(saved(), null, 'dev-a', null)).toBe(true);
    expect(isNewerElsewhere(saved(), 3, 'dev-a', null)).toBe(true);
    expect(isNewerElsewhere(saved(), 4, 'dev-a', { currentIndex: 0, positionSec: 0 })).toBe(false);
    // Same revision moved on by another device.
    expect(isNewerElsewhere(saved(), 4, 'dev-b', { currentIndex: 3, positionSec: 42 })).toBe(false);
    expect(isNewerElsewhere(saved(), 4, 'dev-b', { currentIndex: 2, positionSec: 42 })).toBe(true);
    expect(isNewerElsewhere(saved(), 4, 'dev-b', { currentIndex: 3, positionSec: 10 })).toBe(true);
  });

  it('names the client', () => {
    expect(clientName({ mobile: false, desktopApp: false })).toBe('BoogieBox web');
    expect(clientName({ mobile: true, desktopApp: false })).toBe('BoogieBox mobile');
    expect(clientName({ mobile: false, desktopApp: true })).toBe('BoogieBox desktop');
  });
});
