/** The browser side of beat matching: a worker for exact timers, and a tap that hears what both songs play. */
import { HEAR_SEC, LEAD_SEC, lineUp, locate, type BlendPlan, type Clip, type Ears, type Located } from './beatMatch';

type LocateArgs = Parameters<typeof locate>;
export type WorkerRequest = { id: number; sleep: number } | { id: number; locate: LocateArgs };
export interface WorkerReply { id: number; result: Located | null }

let worker: Worker | null = null;
let nextId = 0;
const waiting = new Map<number, { done: (result: Located | null) => void; without: () => void }>();

function ask(request: { sleep: number } | { locate: LocateArgs }, without: (done: (result: Located | null) => void) => void): Promise<Located | null> {
  return new Promise((done) => {
    if (typeof Worker !== 'function') return without(done);
    if (!worker) {
      worker = new Worker(new URL('./beatMatch.worker.ts', import.meta.url), { type: 'module' });
      worker.onmessage = ({ data }: MessageEvent<WorkerReply>) => {
        waiting.get(data.id)?.done(data.result);
        waiting.delete(data.id);
      };
      // It couldn't be loaded: do everything here.
      worker.onerror = () => {
        const left = [...waiting.values()];
        waiting.clear();
        for (const { without: here } of left) here();
      };
    }
    nextId += 1;
    waiting.set(nextId, { done, without: () => without(done) });
    worker.postMessage({ id: nextId, ...request });
  });
}

export async function sleep(ms: number): Promise<void> {
  await ask({ sleep: ms }, (done) => { setTimeout(() => done(null), ms); });
}

const search = (...args: LocateArgs) => ask({ locate: args }, (done) => done(locate(...args)));

/** Resolves once `ready()`, checked on each of the events; false after `ms` or when stopped. */
function until(element: HTMLMediaElement, events: string[], ready: () => boolean, ms: number, signal: AbortSignal): Promise<boolean> {
  return new Promise((resolve) => {
    const finish = (result: boolean) => {
      for (const name of events) element.removeEventListener(name, check);
      signal.removeEventListener('abort', stop);
      resolve(result);
    };
    const check = () => { if (ready()) finish(true); };
    const stop = () => finish(false);
    for (const name of events) element.addEventListener(name, check);
    signal.addEventListener('abort', stop);
    void sleep(ms).then(stop);
    check();
  });
}

interface Chunk { from: number; outgoing: Float32Array; incoming: Float32Array }

const BUFFER = 4096;
/** Kept sound: what is compared, with room to spare. */
const KEEP_SEC = 2;
const CLOCK_SEC = 120;

/**
 * Records both songs, thinned out to about 6 kHz, with the audio clock time of every sample. A script processor
 * because worklets don't exist on plain-HTTP pages; its buffers can get lost while the page is busy, so a third
 * channel carries the clock itself.
 */
class Tap {
  readonly sampleRate: number;
  private readonly step: number;
  private readonly processor: ScriptProcessorNode;
  private readonly clock: ConstantSourceNode;
  private readonly merger: ChannelMergerNode;
  private readonly silent: GainNode;
  private chunks: Chunk[] = [];

  constructor(private readonly context: AudioContext, private readonly outgoing: AudioNode, private readonly incoming: AudioNode) {
    this.step = 2 ** Math.max(0, Math.round(Math.log2(context.sampleRate / 6000)));
    this.sampleRate = context.sampleRate / this.step;
    const start = context.currentTime;
    this.clock = context.createConstantSource();
    this.clock.offset.setValueAtTime(0, start);
    this.clock.offset.linearRampToValueAtTime(CLOCK_SEC, start + CLOCK_SEC);
    this.merger = context.createChannelMerger(3);
    this.processor = context.createScriptProcessor(BUFFER, 3, 1);
    this.silent = context.createGain();
    this.silent.gain.value = 0;
    outgoing.connect(this.merger, 0, 0);
    incoming.connect(this.merger, 0, 1);
    this.clock.connect(this.merger, 0, 2);
    this.merger.connect(this.processor);
    this.processor.connect(this.silent);
    this.silent.connect(context.destination);
    this.processor.onaudioprocess = ({ inputBuffer }) => {
      const clock = inputBuffer.getChannelData(2)[0];
      if (clock > 0) this.add({ from: start + clock, outgoing: this.thin(inputBuffer.getChannelData(0)), incoming: this.thin(inputBuffer.getChannelData(1)) });
    };
    this.clock.start();
  }

  private thin(samples: Float32Array): Float32Array {
    const thinned = new Float32Array(samples.length / this.step);
    for (let i = 0; i < samples.length; i += 1) thinned[Math.floor(i / this.step)] += samples[i] / this.step;
    return thinned;
  }

  private add(chunk: Chunk): void {
    // A buffer went missing: what came before can't be joined to this one.
    if (this.chunks.length && Math.abs(chunk.from - this.endsAt()) > 0.001) this.chunks = [];
    this.chunks.push(chunk);
    while (this.chunks.length * BUFFER > (KEEP_SEC + 1) * this.context.sampleRate) this.chunks.shift();
  }

  /** Clock time at which the recording ends. */
  endsAt(): number {
    const last = this.chunks[this.chunks.length - 1];
    return last ? last.from + last.outgoing.length / this.sampleRate : 0;
  }

  /** The last `HEAR_SEC` of both songs, or null unless all of it was played after `since`. */
  latest(since: number): { at: number; outgoing: Float32Array; incoming: Float32Array } | null {
    const size = Math.round(HEAR_SEC * this.sampleRate);
    if (this.chunks.length * (BUFFER / this.step) < size || this.endsAt() - HEAR_SEC < since) return null;
    const join = (slot: 'outgoing' | 'incoming') => {
      const all = new Float32Array(this.chunks.length * (BUFFER / this.step));
      this.chunks.forEach((chunk, i) => all.set(chunk[slot], (i * BUFFER) / this.step));
      return all.slice(all.length - size);
    };
    return { at: this.endsAt(), outgoing: join('outgoing'), incoming: join('incoming') };
  }

  close(): void {
    this.processor.onaudioprocess = null;
    this.clock.stop();
    this.outgoing.disconnect(this.merger);
    this.incoming.disconnect(this.merger);
    for (const node of [this.clock, this.merger, this.processor, this.silent]) node.disconnect();
  }
}

export interface Slot {
  element: HTMLAudioElement;
  source: AudioNode;
}

export interface BlendOptions {
  context: AudioContext;
  plan: BlendPlan;
  outgoing: Slot;
  /** Already loading the next song, silently. */
  incoming: Slot;
  loadClip: (song: 'outgoing' | 'incoming', startSec: number, seconds: number, signal: AbortSignal) => Promise<Clip>;
  signal: AbortSignal;
}

/** Lines the next song up with the one playing; see `lineUp` for the answer. */
export async function lineUpSongs({ context, plan, outgoing, incoming, loadClip, signal }: BlendOptions): Promise<number | null> {
  let tap: Tap | null = null;
  let clips: { outgoing: Clip; incoming: Clip } | null = null;
  const now = () => context.currentTime;

  const prepare = async (entrySec: number): Promise<boolean> => {
    const ready = async () => {
      const { element } = incoming;
      const loading = ['loadedmetadata', 'canplay', 'seeked', 'progress'];
      if (!await until(element, loading, () => element.readyState >= 1, 8000, signal)) return false;
      element.currentTime = entrySec;
      return until(element, loading, () => !element.seeking && element.readyState >= 3 && Math.abs(element.currentTime - entrySec) < 1, 8000, signal);
    };
    const around = (song: 'outgoing' | 'incoming', startSec: number, rate: number) => {
      const from = Math.max(0, startSec - (LEAD_SEC + 2) * rate);
      return loadClip(song, from, startSec + 1.5 - from, signal);
    };
    const [loaded, out, into] = await Promise.all([
      ready(), around('outgoing', plan.outStartSec, plan.outRate), around('incoming', plan.inStartSec, plan.inRate),
    ]);
    clips = { outgoing: out, incoming: into };
    return loaded;
  };

  const hear: Ears['hear'] = async (since) => {
    tap ??= new Tap(context, outgoing.source, incoming.source);
    const giveUp = now() + 1.5;
    let sound = tap.latest(since);
    while (!sound) {
      if (signal.aborted || now() > giveUp) return null;
      await sleep(10);
      sound = tap.latest(since);
    }
    const { at } = sound;
    const { sampleRate } = tap;
    const find = (song: 'outgoing' | 'incoming', { element }: Slot, rate: number) => (
      search(sound[song], sampleRate, clips![song], rate, element.currentTime - (now() - at) * rate)
    );
    const [out, into] = await Promise.all([find('outgoing', outgoing, plan.outRate), find('incoming', incoming, plan.inRate)]);
    return out && into ? { at, outgoing: out, incoming: into } : null;
  };

  try {
    return await lineUp({ plan, outgoing: outgoing.element, incoming: incoming.element, prepare, ears: { now, sleep, hear }, signal });
  } catch (error) {
    if (!signal.aborted) console.warn('[Player] beat match failed', error);
    return null;
  } finally {
    (tap as Tap | null)?.close();
  }
}

/** Speed changes must move the pitch too: keeping it needs time-stretching, which can be heard on every beat. */
export function letPitchFollowSpeed(element: HTMLAudioElement | null): void {
  if (!element) return;
  element.preservesPitch = false;
  (element as HTMLAudioElement & { webkitPreservesPitch?: boolean }).webkitPreservesPitch = false;
}
