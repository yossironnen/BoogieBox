import { describe, expect, it, vi } from 'vitest';
import { blendLanes, blendLevels, easeRate, lineUp, locate, type BlendPlan, type Clip, type Ears } from './beatMatch';

/** Noise with some memory, like music: neighbouring samples are alike, distant ones aren't. */
function clipOf(seconds: number, startSec: number, sampleRate = 12_000): Clip {
  const samples = new Float32Array(seconds * sampleRate);
  let seed = 7;
  for (let i = 1; i < samples.length; i += 1) {
    seed = (seed * 16807) % 2147483647;
    samples[i] = samples[i - 1] * 0.8 + (seed / 2147483647 - 0.5) * 0.2;
  }
  return { startSec, sampleRate, samples };
}

/** What a tap at 6 kHz records of the clip when the song ends up at `positionSec`. */
function heardAt(clip: Clip, positionSec: number, rate: number, volume = 0.3): Float32Array {
  const heard = new Float32Array(3000);
  for (let i = 0; i < heard.length; i += 1) {
    const at = (positionSec - (heard.length - i - 0.5) * (rate / 6000) - clip.startSec) * clip.sampleRate - 0.5;
    const whole = Math.floor(at);
    heard[i] = volume * (clip.samples[whole] * (1 - at + whole) + clip.samples[whole + 1] * (at - whole));
  }
  return heard;
}

describe('locate', () => {
  const clip = clipOf(6, 100);

  it('finds a song well within a millisecond, whatever the volume and speed', () => {
    for (const [position, rate, guess] of [[103, 1, 103.2], [102.4567, 1.027, 102.3], [103.3, 0.975, 103.3]]) {
      const found = locate(heardAt(clip, position, rate), 6000, clip, rate, guess)!;
      expect(Math.abs(found.positionSec - position)).toBeLessThan(0.0002);
      expect(found.match).toBeGreaterThan(0.8);
    }
  });

  it('says so when it is another sound, and gives up on silence and outside the clip', () => {
    expect(locate(heardAt(clipOf(6, 100, 11_000), 103, 1), 6000, clip, 1, 103)!.match).toBeLessThan(0.5);
    expect(locate(new Float32Array(3000), 6000, clip, 1, 103)).toBeNull();
    expect(locate(heardAt(clip, 103, 1), 6000, clip, 1, 100.1)).toBeNull();
    expect(locate(heardAt(clip, 103, 1), 6000, clip, 1, 106)).toBeNull();
  });
});

const PLAN: BlendPlan = { outStartSec: 200, inStartSec: 30, lengthSec: 16, outRate: 1.01, inRate: 0.985, beatSec: 0.5 };

/** Two songs on a simulated clock. The next one starts late, and positions are reported wrong, as in a real browser. */
function world({ startsLate = 0.14, reportedOff = 0.12, match = 0.95, deaf = false, startAt = 180 } = {}) {
  let now = 50;
  const song = (positionSec: number) => {
    let position = positionSec;
    let rate = 1;
    let playing = false;
    let holdUntil = 0;
    return {
      start(delay: number) { playing = true; holdUntil = now + delay; },
      run(to: number) { if (playing) position += Math.max(0, to - Math.max(now, holdUntil)) * rate; },
      get position() { return position; },
      set position(value: number) { position = value; },
      get rate() { return rate; },
      set rate(value: number) { rate = value; },
    };
  };
  const a = song(startAt);
  const b = song(0);
  a.start(0);
  const deck = (which: ReturnType<typeof song>, off: number) => ({
    get currentTime() { return which.position + off; },
    set currentTime(value: number) { which.position = value; },
    get playbackRate() { return which.rate; },
    set playbackRate(value: number) { which.rate = value; },
    play: vi.fn(async () => { which.start(startsLate); }),
  });
  const pass = (seconds: number) => { a.run(now + seconds); b.run(now + seconds); now += seconds; };
  const ears: Ears = {
    now: () => now,
    // Timers are a little late.
    sleep: async (ms) => { pass(ms / 1000 + 0.002); },
    hear: async (since) => {
      pass(Math.max(0, since + 0.5 - now) + 0.09);
      if (deaf) return null;
      return { at: now, outgoing: { positionSec: a.position, match }, incoming: { positionSec: b.position, match } };
    },
  };
  const outgoing = deck(a, reportedOff);
  const incoming = deck(b, 0);
  const prepare = vi.fn(async (entry: number) => { pass(1); b.position = entry; return true; });
  return { a, b, outgoing, incoming, ears, prepare, pass, now: () => now };
}

describe('lineUp', () => {
  const run = (w: ReturnType<typeof world>, signal = new AbortController().signal) => (
    lineUp({ plan: PLAN, outgoing: w.outgoing, incoming: w.incoming, prepare: w.prepare, ears: w.ears, signal })
  );

  it('has both songs at their meeting point at the same moment, at the planned speeds', async () => {
    const w = world();
    const at = (await run(w))!;
    expect(at).toBeGreaterThan(w.now());
    w.pass(at - w.now());
    expect(Math.abs(w.a.position - PLAN.outStartSec)).toBeLessThan(0.0005);
    expect(Math.abs(w.b.position - PLAN.inStartSec) / PLAN.inRate).toBeLessThan(0.01);
    expect([w.a.rate, w.b.rate]).toEqual([PLAN.outRate, PLAN.inRate]);
  });

  it('gives up when the sound is not recognised or not heard', async () => {
    expect(await run(world({ match: 0.3 }))).toBeNull();
    expect(await run(world({ deaf: true }))).toBeNull();
  });

  it('gives up without starting the next song when there is no time to bend the tempo or it does not load', async () => {
    const late = world({ startAt: 195 });
    expect(await run(late)).toBeNull();
    const broken = world();
    broken.prepare.mockResolvedValue(false);
    expect(await run(broken)).toBeNull();
    for (const w of [late, broken]) {
      expect(w.incoming.play).not.toHaveBeenCalled();
      expect(w.a.rate).toBe(1);
    }
  });

  it('stops touching the songs once stopped', async () => {
    const w = world();
    const stop = new AbortController();
    const sleep = w.ears.sleep;
    let naps = 0;
    w.ears.sleep = async (ms) => { naps += 1; if (naps === 10) stop.abort(); return sleep(ms); };
    expect(await run(w, stop.signal)).toBeNull();
    expect(naps).toBe(10);
    expect(w.incoming.play).not.toHaveBeenCalled();
  });
});

describe('easeRate', () => {
  it('gets there in steps too small to hear', async () => {
    const steps: number[] = [];
    const deck = { set playbackRate(rate: number) { steps.push(rate); }, get playbackRate() { return steps[steps.length - 1] ?? 1.03; } };
    expect(await easeRate(deck, 1, 8, async () => {}, new AbortController().signal)).toBe(true);
    expect(steps[steps.length - 1]).toBe(1);
    [1.03, ...steps].reduce((before, rate) => { expect(before - rate).toBeLessThan(0.002); return rate; });
  });
});

describe('blend levels', () => {
  it('starts with one song and ends with the other, bass included', () => {
    expect(blendLevels(0, 32)).toEqual({ out: 1, outBass: 1, in: 0, inBass: 0 });
    const end = blendLevels(1, 32);
    expect(end).toMatchObject({ in: 1, inBass: 1 });
    expect(end.out).toBeCloseTo(0, 10);
    expect(end.outBass).toBeCloseTo(0, 10);
  });

  it('never gets louder than one song, and has one bassline except in the middle beat', () => {
    for (let p = 0; p <= 1; p += 0.01) {
      const l = blendLevels(p, 32);
      expect(l.out ** 2 + l.in ** 2).toBeCloseTo(1, 6);
      expect(l.outBass ** 2 + l.inBass ** 2).toBeCloseTo(1, 6);
      if (Math.abs(p - 0.5) > 0.5 / 32) expect(Math.min(l.outBass, l.inBass)).toBeCloseTo(0, 6);
    }
    expect(blendLevels(0.25, 32).in).toBeGreaterThan(0.5);
  });

  it('leaves the bass way closed at both ends', () => {
    const gains = () => ({ fade: {} as GainNode, bass: {} as GainNode });
    for (const { levelAt } of [blendLanes(gains(), gains(), PLAN)].flatMap((lanes) => [lanes[1], lanes[3]])) {
      expect(levelAt(0)).toBeCloseTo(0, 10);
      expect(levelAt(1)).toBeCloseTo(0, 10);
    }
  });
});
