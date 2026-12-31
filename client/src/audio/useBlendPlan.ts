import { useEffect, useState } from 'react';
import { api } from '../api';
import { isLibraryTrackId } from '../radioStations';
import type { Track } from '../types/index';
import type { BlendPlan } from './beatMatch';

/** Skipping through songs asks nothing. */
const SETTLE_MS = 2000;
/** The next song may be analysed while this one plays. */
const ASK_AGAIN_MS = 60_000;
/** Songs after this one that are analysed first. */
const UPCOMING = 5;

export interface PlannedBlend {
  from: string;
  to: string;
  plan: BlendPlan;
}

/** The plan for blending the current song into the next one, while beat matching is on. */
export function useBlendPlan({ enabled, queue, currentIndex, nextIndex, seconds }: {
  enabled: boolean;
  queue: readonly Track[];
  currentIndex: number;
  /** -1 when nothing follows. */
  nextIndex: number;
  seconds: number;
}): PlannedBlend | null {
  const [planned, setPlanned] = useState<PlannedBlend | null>(null);
  const idAt = (index: number) => (isLibraryTrackId(queue[index]?.id) ? String(queue[index].id) : '');
  const from = enabled ? idAt(currentIndex) : '';
  const to = enabled ? idAt(nextIndex) : '';
  const upcoming = to ? queue.slice(nextIndex, nextIndex + UPCOMING).map((track) => String(track.id)).filter(isLibraryTrackId).join('\n') : '';

  useEffect(() => {
    setPlanned(null);
    if (!from || !to || from === to) return undefined;
    let timer: ReturnType<typeof setTimeout>;
    let stopped = false;
    const ask = async () => {
      const answer = await api.crossfade.plan(from, to, seconds).catch(() => null);
      if (stopped) return;
      if (answer?.matched) setPlanned({ from, to, plan: answer });
      else if (answer?.reason === 'no_grid') timer = setTimeout(ask, ASK_AGAIN_MS);
    };
    timer = setTimeout(ask, SETTLE_MS);
    return () => { stopped = true; clearTimeout(timer); };
  }, [from, to, seconds]);

  useEffect(() => {
    if (!upcoming) return undefined;
    const timer = setTimeout(() => { api.crossfade.upcoming(upcoming.split('\n')).catch(() => {}); }, SETTLE_MS);
    return () => clearTimeout(timer);
  }, [upcoming]);

  // Between a song change and the effect above, the old pair's plan is still here.
  return planned?.from === from && planned.to === to ? planned : null;
}
