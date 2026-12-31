import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import type { Track } from '../types';
import { useBlendPlan } from './useBlendPlan';

const PLAN = { outStartSec: 200, inStartSec: 30, lengthSec: 16, outRate: 1.01, inRate: 0.985, beatSec: 0.5 };
const queue = ['a', 'b', 'radio:1', 'c'].map((id) => ({ id }) as Track);
const wait = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });

describe('useBlendPlan', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(api.crossfade, 'plan').mockResolvedValue({ matched: true, ...PLAN });
    vi.spyOn(api.crossfade, 'upcoming').mockResolvedValue({ queued: 0 });
  });
  afterEach(() => { vi.useRealTimers(); vi.restoreAllMocks(); });

  const start = (props: Partial<Parameters<typeof useBlendPlan>[0]> = {}) => renderHook(
    (p) => useBlendPlan(p),
    { initialProps: { enabled: true, queue, currentIndex: 0, nextIndex: 1, seconds: 8, ...props } },
  );

  it('asks once the song settles and forgets the plan with the pair', async () => {
    const { result, rerender } = start();
    await wait(1000);
    expect(api.crossfade.plan).not.toHaveBeenCalled();
    await wait(1500);
    expect(api.crossfade.plan).toHaveBeenCalledWith('a', 'b', 8);
    expect(api.crossfade.upcoming).toHaveBeenCalledWith(['b', 'c']);
    expect(result.current.current).toMatchObject({ from: 'a', to: 'b', plan: PLAN });
    // A radio station has no beats to match.
    rerender({ enabled: true, queue, currentIndex: 1, nextIndex: 2, seconds: 8 });
    expect(result.current.current).toBeNull();
    await wait(5000);
    expect(api.crossfade.plan).toHaveBeenCalledTimes(1);
  });

  it('does nothing while beat matching is off', async () => {
    start({ enabled: false });
    await wait(5000);
    expect(api.crossfade.plan).not.toHaveBeenCalled();
    expect(api.crossfade.upcoming).not.toHaveBeenCalled();
  });

  it('asks again only while the next song may still be analysed', async () => {
    vi.mocked(api.crossfade.plan).mockResolvedValueOnce({ matched: false, reason: 'no_grid' });
    const { result, unmount } = start();
    await wait(62_500);
    expect(result.current.current).toMatchObject({ to: 'b' });
    unmount();
    vi.mocked(api.crossfade.plan).mockClear().mockResolvedValue({ matched: false, reason: 'tempo' });
    start();
    await wait(200_000);
    expect(api.crossfade.plan).toHaveBeenCalledTimes(1);
  });
});
