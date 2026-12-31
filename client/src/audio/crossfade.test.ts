import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CrossfadeRamp, crossfadeCurve, crossfadeGainAt, crossfadeLanes } from './crossfade';

function gainNode() {
  return {
    context: { currentTime: 10 },
    gain: { cancelScheduledValues: vi.fn(), setValueAtTime: vi.fn(), setValueCurveAtTime: vi.fn() },
  } as any;
}

describe('crossfade curve', () => {
  it('keeps the loudness of the blend steady', () => {
    for (let p = 0; p <= 1; p += 0.05) {
      expect(crossfadeGainAt(p, 'out') ** 2 + crossfadeGainAt(p, 'in') ** 2).toBeCloseTo(1, 6);
    }
  });

  it('starts and ends exactly, also outside the range', () => {
    expect([crossfadeGainAt(0, 'out'), crossfadeGainAt(1, 'out')]).toEqual([1, 0]);
    expect([crossfadeGainAt(0, 'in'), crossfadeGainAt(1, 'in')]).toEqual([0, 1]);
    expect(crossfadeGainAt(-1, 'in')).toBe(0);
    expect(crossfadeGainAt(2, 'out')).toBe(0);
  });

  it('goes on from the middle', () => {
    const curve = crossfadeCurve(0.5, (p) => crossfadeGainAt(p, 'in'));
    expect(curve[0]).toBeCloseTo(Math.SQRT1_2, 5);
    expect(curve[curve.length - 1]).toBe(1);
  });
});

describe('CrossfadeRamp', () => {
  beforeEach(() => { vi.useFakeTimers(); });
  afterEach(() => { vi.useRealTimers(); });

  it('schedules both gains on the audio clock and never needs an animation frame', () => {
    const raf = vi.spyOn(globalThis, 'requestAnimationFrame');
    const gains = { outgoing: gainNode(), incoming: gainNode() };
    const onDone = vi.fn();
    const onLevels = vi.fn();
    new CrossfadeRamp({ seconds: 4, lanes: crossfadeLanes(gains.outgoing, gains.incoming), onLevels, onDone }).play();
    expect(gains.outgoing.gain.setValueCurveAtTime).toHaveBeenCalledWith(expect.any(Float32Array), 10, 4);
    expect(gains.incoming.gain.setValueCurveAtTime).toHaveBeenCalledWith(expect.any(Float32Array), 10, 4);
    vi.advanceTimersByTime(3900);
    expect(onDone).not.toHaveBeenCalled();
    vi.advanceTimersByTime(200);
    expect(onDone).toHaveBeenCalledTimes(1);
    expect(onLevels).not.toHaveBeenCalled();
    expect(raf).not.toHaveBeenCalled();
  });

  it('holds its levels while paused, then plays the rest', () => {
    const gains = { outgoing: gainNode(), incoming: gainNode() };
    const onDone = vi.fn();
    const ramp = new CrossfadeRamp({ seconds: 4, lanes: crossfadeLanes(gains.outgoing, gains.incoming), onLevels: vi.fn(), onDone });
    ramp.play();
    vi.advanceTimersByTime(2000);
    ramp.pause();
    expect(gains.incoming.gain.setValueAtTime.mock.lastCall![0]).toBeCloseTo(Math.SQRT1_2, 3);
    vi.advanceTimersByTime(60_000);
    expect(onDone).not.toHaveBeenCalled();
    ramp.play();
    const [curve, , seconds] = gains.outgoing.gain.setValueCurveAtTime.mock.lastCall!;
    expect(curve[0]).toBeCloseTo(Math.SQRT1_2, 3);
    expect(seconds).toBeCloseTo(2, 3);
    vi.advanceTimersByTime(2100);
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it('starts at a moment of the audio clock, silent until then', () => {
    const gains = { outgoing: gainNode(), incoming: gainNode() };
    const onDone = vi.fn();
    new CrossfadeRamp({ seconds: 4, lanes: crossfadeLanes(gains.outgoing, gains.incoming), onDone }).play({ at: 12.5 });
    expect(gains.incoming.gain.setValueAtTime).toHaveBeenCalledWith(0, 10);
    expect(gains.incoming.gain.setValueCurveAtTime).toHaveBeenCalledWith(expect.any(Float32Array), 12.5, 4);
    vi.advanceTimersByTime(6400);
    expect(onDone).not.toHaveBeenCalled();
    vi.advanceTimersByTime(200);
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it('can finish the rest quickly after a pause', () => {
    const gains = { outgoing: gainNode(), incoming: gainNode() };
    const onDone = vi.fn();
    const ramp = new CrossfadeRamp({ seconds: 20, lanes: crossfadeLanes(gains.outgoing, gains.incoming), onDone });
    ramp.play();
    vi.advanceTimersByTime(12_000);
    expect(ramp.pause()).toBeCloseTo(0.6, 3);
    ramp.play({ within: 1 });
    expect(gains.outgoing.gain.setValueCurveAtTime.mock.lastCall![2]).toBeCloseTo(1, 6);
    vi.advanceTimersByTime(1100);
    expect(onDone).toHaveBeenCalledTimes(1);
  });

  it('does nothing after it was cancelled', () => {
    const onDone = vi.fn();
    const ramp = new CrossfadeRamp({ seconds: 1, lanes: null, onLevels: vi.fn(), onDone });
    ramp.play();
    ramp.cancel();
    ramp.play();
    vi.advanceTimersByTime(5000);
    expect(onDone).not.toHaveBeenCalled();
  });

  it('steps the levels itself without an audio graph', () => {
    const levels: number[] = [];
    new CrossfadeRamp({ seconds: 1, lanes: null, onLevels: (_, incoming) => levels.push(incoming), onDone: vi.fn() }).play();
    vi.advanceTimersByTime(1100);
    expect(levels.length).toBeGreaterThan(10);
    expect(levels[0]).toBe(0);
    expect(levels[levels.length - 1]).toBe(1);
  });
});
