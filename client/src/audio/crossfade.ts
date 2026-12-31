/**
 * The crossfade ramp of the browser player. The gains are scheduled on the audio clock, so a fade finishes in a
 * hidden tab (where `requestAnimationFrame` stops) and works on iOS (where `audio.volume` can't be set).
 */

export type FadeDirection = 'in' | 'out';

/** Points in a scheduled curve: enough that the straight lines between them can't be heard. */
const CURVE_POINTS = 65;
/** How often the levels are set when there is no audio graph to schedule them on. */
const FALLBACK_STEP_MS = 50;

/** Equal-power gain at `progress` (0 to 1), the curve the desktop engine uses: no dip in the middle. */
export function crossfadeGainAt(progress: number, direction: FadeDirection): number {
  const p = Math.max(0, Math.min(1, progress));
  if (direction === 'out') return p === 1 ? 0 : Math.cos((p * Math.PI) / 2);
  return p === 1 ? 1 : Math.sin((p * Math.PI) / 2);
}

/** The rest of the curve from `progress` on. */
export function crossfadeCurve(progress: number, direction: FadeDirection): Float32Array<ArrayBuffer> {
  const curve = new Float32Array(CURVE_POINTS);
  for (let i = 0; i < CURVE_POINTS; i += 1) {
    curve[i] = crossfadeGainAt(progress + ((1 - progress) * i) / (CURVE_POINTS - 1), direction);
  }
  return curve;
}

/** Drops whatever is scheduled on a gain and sets it. */
export function setGainNow(node: GainNode, value: number): void {
  node.gain.cancelScheduledValues(0);
  node.gain.setValueAtTime(value, node.context.currentTime);
}

export interface CrossfadeRampOptions {
  seconds: number;
  /** Gains of the two songs; null without an audio graph, then `onLevels` is called every few milliseconds. */
  gains: { outgoing: GainNode; incoming: GainNode } | null;
  onLevels: (outgoing: number, incoming: number) => void;
  onDone: () => void;
}

/** One crossfade: fades the outgoing song out and the incoming one in, and can be paused halfway. */
export class CrossfadeRamp {
  private readonly options: CrossfadeRampOptions;
  private progress = 0;
  private startedAt: number | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;

  constructor(options: CrossfadeRampOptions) {
    this.options = options;
  }

  /** Starts the fade, or goes on where `pause` stopped it. */
  play(): void {
    if (this.startedAt != null || this.progress >= 1) return;
    const { gains, seconds } = this.options;
    this.startedAt = performance.now() - this.progress * seconds * 1000;
    if (gains) {
      const left = seconds * (1 - this.progress);
      for (const [node, direction] of [[gains.outgoing, 'out'], [gains.incoming, 'in']] as const) {
        node.gain.cancelScheduledValues(0);
        node.gain.setValueCurveAtTime(crossfadeCurve(this.progress, direction), node.context.currentTime, left);
      }
    }
    this.tick();
  }

  /** Holds both levels where they are. */
  pause(): void {
    if (this.startedAt == null) return;
    this.progress = this.now();
    this.stopClock();
    this.applyLevels();
  }

  /** Ends the fade without calling `onDone`; the caller sets the levels. */
  cancel(): void {
    this.stopClock();
    this.progress = 1;
  }

  private now(): number {
    if (this.startedAt == null) return this.progress;
    return Math.min(1, (performance.now() - this.startedAt) / (this.options.seconds * 1000));
  }

  private stopClock(): void {
    if (this.timer != null) clearTimeout(this.timer);
    this.timer = null;
    this.startedAt = null;
  }

  private applyLevels(): void {
    const outgoing = crossfadeGainAt(this.progress, 'out');
    const incoming = crossfadeGainAt(this.progress, 'in');
    const { gains, onLevels } = this.options;
    if (gains) {
      setGainNow(gains.outgoing, outgoing);
      setGainNow(gains.incoming, incoming);
    } else {
      onLevels(outgoing, incoming);
    }
  }

  // A timer only decides when the fade is over (and steps the levels without a graph), so a slow one does no harm.
  private tick = (): void => {
    this.timer = null;
    if (this.startedAt == null) return;
    this.progress = this.now();
    if (!this.options.gains) this.applyLevels();
    if (this.progress >= 1) {
      this.stopClock();
      this.options.onDone();
      return;
    }
    const leftMs = this.options.seconds * 1000 * (1 - this.progress);
    this.timer = setTimeout(this.tick, this.options.gains ? Math.max(1, leftMs) : Math.min(FALLBACK_STEP_MS, leftMs));
  };
}
