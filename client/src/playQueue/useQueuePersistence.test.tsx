import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PlayerState } from '../components/Player';
import type { Track } from '../types';
import type { SavedPlayQueue } from './playQueueTypes';
import { POSITION_SAVE_INTERVAL_MS, SAVE_DEBOUNCE_MS } from './queuePersistence';
import { useQueuePersistence, type QueuePersistenceOptions } from './useQueuePersistence';

const getQueue = vi.fn();
const saveQueue = vi.fn();
const savePosition = vi.fn();
vi.mock('../api', () => ({
  api: {
    playQueue: {
      get: (...a: unknown[]) => getQueue(...a),
      save: (...a: unknown[]) => saveQueue(...a),
      position: (...a: unknown[]) => savePosition(...a),
    },
    boogiemix: { listAllOutputs: () => Promise.resolve([]) },
    radioStations: { list: () => Promise.resolve([]), streamUrl: (id: string) => `/radio/${id}` },
  },
}));
vi.mock('../components/PlaylistsView', () => ({ mixOutputToTrack: () => ({ id: 'mix' }) }));

const track = (id: string, extra: Partial<Track> = {}) => ({ id, title: id, ...extra }) as Track;
const state = (ids: string[], currentIndex = 0, isPlaying = false, playToken = 1): PlayerState =>
  ({ queue: ids.map((id) => track(id)), currentIndex, isPlaying, playToken });

function savedQueue(over: Partial<SavedPlayQueue> = {}): SavedPlayQueue {
  return {
    entries: [{ id: 't1', kind: 'track', track: track('t1') }, { id: 't2', kind: 'track', track: track('t2') }],
    currentIndex: 1,
    positionSec: 30,
    webState: { shuffled: true, repeatMode: 'one' },
    revision: 5,
    changedAt: new Date().toISOString().slice(0, 19).replace('T', ' '),
    changedBy: 'Amperfy',
    deviceId: null,
    ...over,
  };
}

let position = 0;
function setup(initial: Partial<QueuePersistenceOptions> = {}) {
  const onRestore = vi.fn();
  const base: QueuePersistenceOptions = {
    userId: 'u1',
    playsHere: true,
    playerState: state([]),
    shuffled: false,
    repeatMode: 'off',
    getPosition: () => position,
    clientName: 'BoogieBox web',
    onRestore,
    ...initial,
  };
  const hook = renderHook((opts: QueuePersistenceOptions) => useQueuePersistence(opts), { initialProps: base });
  const update = (change: Partial<QueuePersistenceOptions>) => {
    Object.assign(base, change);
    hook.rerender({ ...base });
  };
  return { ...hook, onRestore, update, options: base };
}

async function flush(ms = 0) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms); });
}

describe('useQueuePersistence', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    position = 0;
    getQueue.mockReset().mockResolvedValue({ queue: null });
    saveQueue.mockReset().mockResolvedValue({ revision: 1 });
    savePosition.mockReset().mockResolvedValue({ saved: true });
  });
  afterEach(() => vi.useRealTimers());

  it('restores the saved queue paused at its position, with shuffle and repeat, and saves nothing back', async () => {
    getQueue.mockResolvedValue({ queue: savedQueue() });
    const { onRestore, update } = setup();
    await flush();
    expect(onRestore).toHaveBeenCalledTimes(1);
    const [restoredState, restored] = onRestore.mock.calls[0];
    expect(restoredState).toMatchObject({
      currentIndex: 1, isPlaying: false, playToken: 2, resumeAt: { playToken: 2, trackId: 't2', sec: 30 },
    });
    expect(restored).toMatchObject({ shuffled: true, repeatMode: 'one' });
    // The app applies it; nothing is saved back, not even the 0 position while the track loads.
    update({ playerState: restoredState, shuffled: true, repeatMode: 'one' });
    await flush(SAVE_DEBOUNCE_MS * 2);
    window.dispatchEvent(new Event('pagehide'));
    expect(saveQueue).not.toHaveBeenCalled();
    expect(savePosition).not.toHaveBeenCalled();
  });

  it('does not restore over a queue that already plays here, or while a speaker is the target', async () => {
    getQueue.mockResolvedValue({ queue: savedQueue() });
    const playing = setup({ playerState: state(['x'], 0, true) });
    await flush();
    expect(playing.onRestore).not.toHaveBeenCalled();
    playing.unmount();
    const speaker = setup({ playsHere: false });
    await flush();
    expect(speaker.onRestore).not.toHaveBeenCalled();
  });

  it('does not restore a queue unchanged for over 30 days', async () => {
    getQueue.mockResolvedValue({ queue: savedQueue({ changedAt: '2020-01-01 00:00:00' }) });
    const { onRestore } = setup();
    await flush();
    expect(onRestore).not.toHaveBeenCalled();
  });

  it('saves queue changes after the debounce, and clearing sends an empty queue', async () => {
    const { update } = setup();
    await flush();
    position = 12;
    update({ shuffled: true, playerState: { ...state(['a', 'b', 'c'], 1), queueSource: { type: 'album', id: 'al' } } });
    expect(saveQueue).not.toHaveBeenCalled();
    await flush(SAVE_DEBOUNCE_MS);
    expect(saveQueue).toHaveBeenCalledTimes(1);
    expect(saveQueue.mock.calls[0][0]).toMatchObject({
      ids: ['a', 'b', 'c'], currentIndex: 1, positionSec: 12, client: 'BoogieBox web',
      webState: { queueSource: { type: 'album', id: 'al' }, shuffled: true, repeatMode: 'off' },
    });
    expect(typeof saveQueue.mock.calls[0][0].deviceId).toBe('string');

    update({ playerState: state([], 0) });
    await flush(SAVE_DEBOUNCE_MS);
    expect(saveQueue.mock.calls[1][0]).toMatchObject({ ids: [], currentIndex: null, webState: null });
  });

  it('saves the position while playing, on pause, on a track change and as a beacon on close', async () => {
    const { update } = setup();
    await flush();
    update({ playerState: state(['a', 'b'], 0, true) });
    await flush(SAVE_DEBOUNCE_MS);
    expect(saveQueue).toHaveBeenCalledTimes(1);

    position = 15;
    await flush(POSITION_SAVE_INTERVAL_MS);
    expect(savePosition).toHaveBeenLastCalledWith(
      expect.objectContaining({ revision: 1, currentIndex: 0, positionSec: 15 }), { closing: false });

    position = 40;
    update({ playerState: state(['a', 'b'], 0, false) });
    expect(savePosition).toHaveBeenLastCalledWith(expect.objectContaining({ positionSec: 40 }), { closing: false });

    position = 0;
    update({ playerState: state(['a', 'b'], 1, false) });
    await flush(SAVE_DEBOUNCE_MS);
    expect(savePosition).toHaveBeenLastCalledWith(expect.objectContaining({ currentIndex: 1, positionSec: 0 }), { closing: false });
    expect(saveQueue).toHaveBeenCalledTimes(1);

    window.dispatchEvent(new Event('pagehide'));
    expect(savePosition).toHaveBeenLastCalledWith(expect.objectContaining({ currentIndex: 1 }), { closing: true });
  });

  it('stops saving the position once another device changed the queue, and claims it again on play', async () => {
    const { update } = setup();
    await flush();
    update({ playerState: state(['a'], 0, true) });
    await flush(SAVE_DEBOUNCE_MS);
    savePosition.mockResolvedValue({ saved: false });
    position = 20;
    await flush(POSITION_SAVE_INTERVAL_MS);
    const calls = savePosition.mock.calls.length;
    position = 50;
    await flush(POSITION_SAVE_INTERVAL_MS);
    expect(savePosition.mock.calls.length).toBe(calls);

    update({ playerState: state(['a'], 0, false) });
    update({ playerState: state(['a'], 0, true) });
    await flush();
    expect(saveQueue).toHaveBeenCalledTimes(2);
  });

  it('never saves a Play On mirror, or anything while a speaker is the target', async () => {
    const { update } = setup();
    await flush();
    update({ playerState: { ...state(['a']), queue: [track('a', { remoteQid: 1 })] } });
    await flush(SAVE_DEBOUNCE_MS);
    update({ playsHere: false, playerState: state(['b'], 0, true) });
    await flush(POSITION_SAVE_INTERVAL_MS);
    expect(saveQueue).not.toHaveBeenCalled();
    expect(savePosition).not.toHaveBeenCalled();
  });

  it('a paused page coming back takes a newer queue from another device; a playing page keeps its own', async () => {
    const { update, onRestore } = setup();
    await flush();
    update({ playerState: state(['a'], 0, false) });
    await flush(SAVE_DEBOUNCE_MS);
    getQueue.mockResolvedValue({ queue: savedQueue({ revision: 9, deviceId: 'phone' }) });

    update({ playerState: state(['a'], 0, true) });
    window.dispatchEvent(new Event('focus'));
    await flush();
    expect(onRestore).not.toHaveBeenCalled();

    update({ playerState: state(['a'], 0, false) });
    await flush(5_000);
    window.dispatchEvent(new Event('focus'));
    await flush();
    expect(onRestore).toHaveBeenCalledTimes(1);
    expect(onRestore.mock.calls[0][0]).toMatchObject({ isPlaying: false, currentIndex: 1 });
  });

  it('does nothing when signed out', async () => {
    setup({ userId: null, playerState: state(['a'], 0, true) });
    await flush(POSITION_SAVE_INTERVAL_MS);
    expect(getQueue).not.toHaveBeenCalled();
    expect(saveQueue).not.toHaveBeenCalled();
  });
});
