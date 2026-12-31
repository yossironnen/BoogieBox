/**
 * The crossfade ramp of the browser player. The gains are scheduled on the audio clock, so a fade finishes in a
 * hidden tab (where `requestAnimationFrame` stops) and works on iOS (where `audio.volume` can't be set).
 */

export type FadeDirection = 'in' | 'out';

/** Points in a scheduled curve: enough that the straight lines between them can't be heard. */
const CURVE_POINTS = 513;
/** How often the levels are set when there is no audio graph to schedule them on. */
const FALLBACK_STEP_MS = 50;

/** Equal-power gain at `progress` (0 to 1), the curve the desktop engine uses: no dip in the middle. */
export function crossfadeGainAt(progress: number, direction: FadeDirection): number {
  const p = Math.max(0, Math.min(1, progress));
  if (direction === 'out') return p === 1 ? 0 : Math.cos((p * Math.PI) / 2);
  return p === 1 ? 1 : Math.sin((p * Math.PI) / 2);
}

/** One gain node and its level over the fade. */
export interface FadeLane {
  node: GainNode;
  levelAt: (progress: number) => number;
}

/** The plain crossfade: the whole song fades. */
export function crossfadeLanes(outgoing: GainNode, incoming: GainNode): FadeLane[] {
  return [
    { node: outgoing, levelAt: (progress) => crossfadeGainAt(progress, 'out') },
    { node: incoming, levelAt: (progress) => crossfadeGainAt(progress, 'in') },
  ];
}

/** The rest of a lane from `progress` on. */
export function crossfadeCurve(progress: number, levelAt: FadeLane['levelAt']): Float32Array<ArrayBuffer> {
  const curve = new Float32Array(CURVE_POINTS);
  for (let i = 0; i < CURVE_POINTS; i += 1) curve[i] = levelAt(progress + ((1 - progress) * i) / (CURVE_POINTS - 1));
  return curve;
}

/** Drops whatever is scheduled on a gain and sets it. */
export function setGainNow(node: GainNode, value: number): void {
  node.gain.cancelScheduledValues(0);
  node.gain.setValueAtTime(value, node.context.currentTime);
}

export interface CrossfadeRampOptions {
  seconds: number;
  /** Null without an audio graph, then `onLevels` is called every few milliseconds. */
  lanes: FadeLane[] | null;
  onLevels?: (outgoing: number, incoming: number) => void;
  onDone: () => void;
}

/** One fade from a song to the next, which can be paused halfway. */
export class CrossfadeRamp {
  private readonly options: CrossfadeRampOptions;
  private seconds: number;
  private progress = 0;
  private startedAt: number | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(options: CrossfadeRampOptions) {
    this.options = options;
    this.seconds = options.seconds;
  }

  /**
   * Starts the fade, or goes on where `pause` stopped it.
   * `at`: the audio clock time to start at, instead of now. `within`: finish in at most this many seconds.
   */
  play({ at, within }: { at?: number; within?: number } = {}): void {
    if (this.startedAt != null || this.progress >= 1) return;
    const { lanes } = this.options;
    const left = Math.min(this.seconds * (1 - this.progress), within ?? Infinity);
    this.seconds = left / (1 - this.progress);
    const clock = lanes?.[0]?.node.context.currentTime ?? 0;
    const wait = at == null ? 0 : Math.max(0, at - clock);
    this.startedAt = performance.now() + (wait - this.progress * this.seconds) * 1000;
    for (const { node, levelAt } of lanes ?? []) {
      node.gain.cancelScheduledValues(0);
      if (wait > 0) node.gain.setValueAtTime(levelAt(this.progress), clock);
      node.gain.setValueCurveAtTime(crossfadeCurve(this.progress, levelAt), clock + wait, left);
    }
    this.tick();
  }

  /** Holds the levels where they are; returns how far the fade is (0 to 1). */
  pause(): number {
    if (this.startedAt != null) {
      this.progress = this.now();
      this.stopClock();
      this.applyLevels();
    }
    return this.progress;
  }

  /** Ends the fade without calling `onDone`; the caller sets the levels. */
  cancel(): void {
    this.stopClock();
    this.progress = 1;
  }

  private now(): number {
    if (this.startedAt == null) return this.progress;
    return Math.max(0, Math.min(1, (performance.now() - this.startedAt) / (this.seconds * 1000)));
  }

  private stopClock(): void {
    if (this.timer != null) clearTimeout(this.timer);
    this.timer = null;
    this.startedAt = null;
  }

  private applyLevels(): void {
    const { lanes, onLevels } = this.options;
    if (lanes) for (const { node, levelAt } of lanes) setGainNow(node, levelAt(this.progress));
    else onLevels?.(crossfadeGainAt(this.progress, 'out'), crossfadeGainAt(this.progress, 'in'));
  }

  // A timer only decides when the fade is over (and steps the levels without a graph), so a slow one does no harm.
  private tick = (): void => {
    this.timer = null;
    if (this.startedAt == null) return;
    this.progress = this.now();
    if (!this.options.lanes) this.applyLevels();
    if (this.progress >= 1) {
      this.stopClock();
      this.options.onDone();
      return;
    }
    const leftMs = this.startedAt + this.seconds * 1000 - performance.now();
    this.timer = setTimeout(this.tick, this.options.lanes ? Math.max(1, leftMs) : Math.min(FALLBACK_STEP_MS, leftMs));
  };
}
