/**
 * Beat-matched transitions (ADR-0017): both songs are bent to one tempo, the next one starts silently a few seconds
 * early and is nudged until its beat falls on the beat of the one playing. A browser's playback position is up to
 * 150 ms off, so where the songs are is measured from their sound, by finding it in a clip the server cut.
 */
import type { FadeLane } from './crossfade';

/** Where two songs meet (`GET /api/crossfade/plan`). Rates are playback speeds, 1 = as recorded. */
export interface BlendPlan {
  outStartSec: number;
  inStartSec: number;
  lengthSec: number;
  outRate: number;
  inRate: number;
  beatSec: number;
}

/** A stretch of a song as recorded, mono. */
export interface Clip {
  startSec: number;
  sampleRate: number;
  samples: Float32Array;
}

/** A song's position at the end of what was heard, and how well the sound matched (1 = the same). */
export interface Located {
  positionSec: number;
  match: number;
}

/** How much sound is compared, and how far from the reported position it is looked for. */
export const HEAR_SEC = 0.5;
export const SEARCH_SEC = 0.25;
/** The next song starts this long before the blend, silently. The server only offers songs that have it. */
export const LEAD_SEC = 4;
/** The blend is prepared from this long before it... */
export const PREPARE_SEC = 25;
/** ...and not any later than this: loading, bending the tempo and lining up need the time. */
export const LATEST_PREPARE_SEC = 9;
/** The tempo is bent this slowly, so it can't be heard as a jump. */
export const BEND_SEC = 8;
const SHORTEST_BEND_SEC = 2;
const BEND_STEPS = 32;
/** Beats this close are lined up; a flam is heard from about 15 ms. */
const LINED_UP_SEC = 0.002;
const ACCEPTED_SEC = 0.01;
/** Below this the sound found isn't the sound heard. */
const MIN_MATCH = 0.6;
const SILENCE = 1e-6;

/** Finds the end of `heard` in the clip, near `guessSec`. Null for silence or when the clip doesn't cover it. */
export function locate(heard: Float32Array, heardRate: number, clip: Clip, playbackRate: number, guessSec: number): Located | null {
  const n = heard.length;
  const step = playbackRate / heardRate;
  const reach = Math.floor(SEARCH_SEC / step);
  let heardEnergy = 0;
  for (let i = 0; i < n; i += 1) heardEnergy += heard[i] * heard[i];
  if (!n || heardEnergy < SILENCE) return null;

  // The clip at the rate it is heard, from the earliest place looked at to the latest.
  const size = n + 2 * reach;
  const recorded = new Float32Array(size);
  const energy = new Float64Array(size + 1);
  const first = (guessSec - (n + reach - 0.5) * step - clip.startSec) * clip.sampleRate - 0.5;
  const stride = step * clip.sampleRate;
  if (first < 0 || first + size * stride >= clip.samples.length) return null;
  for (let i = 0; i < size; i += 1) {
    const at = first + i * stride;
    const whole = Math.floor(at);
    const part = at - whole;
    recorded[i] = clip.samples[whole] * (1 - part) + (clip.samples[whole + 1] ?? 0) * part;
    energy[i + 1] = energy[i] + recorded[i] * recorded[i];
  }
  const matchAt = (offset: number): number => {
    let sum = 0;
    for (let i = 0; i < n; i += 1) sum += heard[i] * recorded[i + offset];
    const total = energy[offset + n] - energy[offset];
    return total > SILENCE ? sum / Math.sqrt(total * heardEnergy) : 0;
  };
  let best = 0;
  const matches = new Float64Array(2 * reach + 1);
  for (let offset = 0; offset <= 2 * reach; offset += 1) {
    matches[offset] = matchAt(offset);
    if (matches[offset] > matches[best]) best = offset;
  }
  const before = matches[best - 1] ?? matches[best];
  const after = matches[best + 1] ?? matches[best];
  const bend = before - 2 * matches[best] + after;
  const between = bend < 0 ? Math.max(-0.5, Math.min(0.5, (before - after) / (2 * bend))) : 0;
  return { positionSec: guessSec + (best - reach + between) * step, match: matches[best] };
}

/** The parts of a media element used here. */
export type Deck = Pick<HTMLMediaElement, 'currentTime' | 'playbackRate' | 'play'>;

/** What was heard at a moment of the audio clock. */
export interface Heard {
  at: number;
  outgoing: Located;
  incoming: Located;
}

export interface Ears {
  /** The audio clock, in seconds. */
  now: () => number;
  /** Not slowed down in a hidden tab. */
  sleep: (ms: number) => Promise<void>;
  /** Measures both songs from sound played after `since` only; null when it can't tell. */
  hear: (since: number) => Promise<Heard | null>;
}

const clamp = (value: number, low: number, high: number) => Math.max(low, Math.min(high, value));

/** Moves the playback speed to `rate` in small steps. False when stopped before the end. */
export async function easeRate(deck: Pick<Deck, 'playbackRate'>, rate: number, seconds: number, sleep: Ears['sleep'], signal: AbortSignal): Promise<boolean> {
  const from = deck.playbackRate;
  if (Math.abs(rate - from) < 1e-5) return !signal.aborted;
  for (let i = 1; i <= BEND_STEPS; i += 1) {
    await sleep((seconds * 1000) / BEND_STEPS);
    if (signal.aborted) return false;
    deck.playbackRate = i === BEND_STEPS ? rate : from + ((rate - from) * i) / BEND_STEPS;
  }
  return true;
}

export interface LineUpOptions {
  plan: BlendPlan;
  outgoing: Deck;
  incoming: Deck;
  /** Loads the next song at a position and readies the ears; false when it can't. */
  prepare: (entrySec: number) => Promise<boolean>;
  ears: Ears;
  signal: AbortSignal;
}

/**
 * Bends the song playing, starts the next one and nudges it onto the beat. Returns the audio clock time at which the
 * blend must begin, or null when the beats couldn't be lined up in time (or `signal` stopped it).
 */
export async function lineUp({ plan, outgoing, incoming, prepare, ears, signal }: LineUpOptions): Promise<number | null> {
  /** Seconds until the blend, going by the reported position: good enough to know what there is time for. */
  const left = () => (plan.outStartSec - outgoing.currentTime) / outgoing.playbackRate;

  if (!await prepare(plan.inStartSec - LEAD_SEC * plan.inRate) || signal.aborted) return null;
  const room = left() - LEAD_SEC - 0.3;
  if (room < SHORTEST_BEND_SEC) return null;
  if (!await easeRate(outgoing, plan.outRate, Math.min(BEND_SEC, room), ears.sleep, signal)) return null;
  while (left() > LEAD_SEC) {
    await ears.sleep(clamp((left() - LEAD_SEC) * 1000, 1, 100));
    if (signal.aborted) return null;
  }
  incoming.playbackRate = plan.inRate;
  await incoming.play();

  let since = ears.now() + 0.12;
  let latest: { error: number; startAt: number } | null = null;
  while (!signal.aborted && left() > 0.7) {
    const heard = await ears.hear(since);
    if (signal.aborted) return null;
    if (!heard || Math.min(heard.outgoing.match, heard.incoming.match) < MIN_MATCH) {
      since = ears.now();
      await ears.sleep(50);
      continue;
    }
    const untilOut = (plan.outStartSec - heard.outgoing.positionSec) / plan.outRate;
    const untilIn = (plan.inStartSec - heard.incoming.positionSec) / plan.inRate;
    // Above 0: the next song is ahead.
    const error = untilOut - untilIn;
    latest = { error, startAt: heard.at + untilOut };
    if (Math.abs(error) <= LINED_UP_SEC) break;
    const nudge = clamp(Math.abs(error) / 0.3, 0.01, 0.15);
    const seconds = Math.abs(error) / nudge;
    // Only when there is time left to check the result.
    if (latest.startAt - ears.now() - seconds < 0.9) break;
    latest = null;
    incoming.playbackRate = plan.inRate * (1 - Math.sign(error) * nudge);
    await ears.sleep(seconds * 1000);
    incoming.playbackRate = plan.inRate;
    since = ears.now() + 0.08;
  }
  if (signal.aborted || !latest || Math.abs(latest.error) > ACCEPTED_SEC || latest.startAt <= ears.now()) return null;
  return latest.startAt;
}

/** The gain nodes of a slot: the whole song, and an extra share of its bass. */
export interface BlendGains {
  fade: GainNode;
  bass: GainNode;
}

const rise = (x: number) => Math.sin((Math.PI / 2) * clamp(x, 0, 1));

/**
 * Levels of both songs in a beat-matched blend, `progress` 0 to 1. Everything above the bass overlaps for the whole
 * blend, the bass changes hands within one beat halfway: two basslines at once sound muddy.
 */
export function blendLevels(progress: number, beatsLong: number): { out: number; outBass: number; in: number; inBass: number } {
  const p = clamp(progress, 0, 1);
  const out = rise(2 - 2 * p);
  const incoming = rise(2 * p);
  // Both at full level halfway would clip.
  const both = Math.hypot(out, incoming);
  const swap = clamp((p - 0.5) * beatsLong + 0.5, 0, 1);
  return { out: out / both, outBass: rise(1 - swap), in: incoming / both, inBass: rise(swap) };
}

/** `bass` adds what the bass has over the rest of the song (less, when it is negative). */
export function blendLanes(outgoing: BlendGains, incoming: BlendGains, plan: BlendPlan): FadeLane[] {
  const beats = plan.lengthSec / plan.beatSec;
  const lane = (node: GainNode, pick: (levels: ReturnType<typeof blendLevels>) => number): FadeLane => ({
    node, levelAt: (progress) => pick(blendLevels(progress, beats)),
  });
  return [
    lane(outgoing.fade, (l) => l.out),
    lane(outgoing.bass, (l) => l.outBass - l.out),
    lane(incoming.fade, (l) => l.in),
    lane(incoming.bass, (l) => l.inBass - l.in),
  ];
}
