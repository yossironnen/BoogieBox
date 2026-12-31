import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api, setStreamDirect } from '../api';
import { lineUpSongs } from '../audio/beatMatchTools';
import type { Track } from '../types';
import Player, { type PlayerState, type PlayerTransportControls } from './Player';

vi.mock('../audio/beatMatchTools', () => ({
  lineUpSongs: vi.fn(),
  letPitchFollowSpeed: vi.fn(),
  sleep: (ms: number) => new Promise((resolve) => { setTimeout(resolve, ms); }),
}));
vi.mock('../audio/VinylFxEngine', () => ({ playNeedleDrop: vi.fn(), preloadVinylFx: vi.fn() }));

function track(id: string): Track {
  return {
    id, file_path: `D:\\Music\\track-${id}.mp3`, file_name: `track-${id}.mp3`, file_size: 1000, format: 'mp3',
    duration: 100, title: `Track ${id}`, artist: 'Artist', album: 'Album', album_id: 'album-1',
    library_name: 'Music', scanned_at: '2026-07-24T00:00:00Z',
  } as Track;
}

/** An AudioContext whose gains record what they were set to; sources remember their element. */
function installAudioContext() {
  const contexts: any[] = [];
  const sources: { element: HTMLMediaElement; disconnect: ReturnType<typeof vi.fn> }[] = [];
  const node = (context: any, extra = {}) => ({ context, connect: vi.fn(), disconnect: vi.fn(), ...extra });
  const gains: any[] = [];
  class FakeContext {
    currentTime = 0;
    destination = {};
    state = 'running';
    constructor() { contexts.push(this); }
    resume = vi.fn().mockResolvedValue(undefined);
    close = vi.fn().mockResolvedValue(undefined);
    createMediaElementSource = (element: HTMLMediaElement) => {
      const source = node(this, { element }) as any;
      sources.push(source);
      return source;
    };
    createBiquadFilter = () => node(this, { frequency: { value: 0 }, Q: { value: 0 }, gain: { value: 0 } });
    createAnalyser = () => node(this, { frequencyBinCount: 8, getByteTimeDomainData: vi.fn(), getByteFrequencyData: vi.fn() });
    createChannelMerger = () => node(this);
    createGain = () => {
      const param: any = { value: 1, setTargetAtTime: vi.fn(), cancelScheduledValues: vi.fn() };
      param.setValueAtTime = vi.fn((value: number) => { param.value = value; });
      param.setValueCurveAtTime = vi.fn((curve: Float32Array) => { param.value = curve[0]; });
      const gain = node(this, { gain: param });
      gains.push(gain);
      return gain;
    };
  }
  (window as any).AudioContext = FakeContext;
  // Each slot makes three gains: levelling, fade, bass. Slot A comes first.
  const gain = (slot: 'A' | 'B', index: number) => gains[(slot === 'A' ? 0 : 3) + index].gain;
  return { contexts, sources, fade: (slot: 'A' | 'B') => gain(slot, 1), bass: (slot: 'A' | 'B') => gain(slot, 2) };
}

function setMedia(media: HTMLMediaElement, values: { currentTime?: number; duration?: number; ended?: boolean }) {
  for (const [key, value] of Object.entries(values)) {
    Object.defineProperty(media, key, { configurable: true, writable: true, value });
  }
}

describe('Player crossfade', () => {
  let latest: PlayerState;
  let setPlayer: (next: PlayerState) => void;
  let controls: PlayerTransportControls | null;

  function Harness({ initial }: { initial: PlayerState }) {
    const [state, setState] = useState(initial);
    latest = state;
    setPlayer = setState;
    return <Player state={state} onStateChange={setState} ffmpegAvailable onTransportControlsChange={(c) => { controls = c; }} />;
  }

  /** Renders a queue and plays the first song to one second before its end, so the next one is loading. */
  async function nearTheEnd(ids = ['1', '2', '3'], mode: 'crossfade' | 'zerogap' = 'crossfade') {
    vi.mocked(api.crossfade.config).mockResolvedValue({ mode, duration: 4, source: 'global' });
    const { container } = render(<Harness initial={{ queue: ids.map(track), currentIndex: 0, isPlaying: true, playToken: 1 }} />);
    await waitFor(() => expect(api.crossfade.config).toHaveBeenCalled());
    await act(async () => { await Promise.resolve(); });
    const [a, b] = Array.from(container.querySelectorAll('audio'));
    setMedia(a, { currentTime: mode === 'crossfade' ? 96 : 99.8, duration: 100 });
    setMedia(b, { currentTime: 0, duration: 100 });
    vi.useFakeTimers();
    fireEvent.timeUpdate(a);
    return { container, a, b };
  }

  const wait = (ms: number) => act(() => { vi.advanceTimersByTime(ms); });

  beforeEach(() => {
    vi.restoreAllMocks();
    setStreamDirect(false);
    localStorage.clear();
    controls = null;
    vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
    vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
    vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
    vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
    // A hidden tab: animation frames never come.
    vi.stubGlobal('requestAnimationFrame', vi.fn(() => 1));
    vi.stubGlobal('cancelAnimationFrame', vi.fn());
    vi.spyOn(api.userSettings, 'get').mockResolvedValue({ volume: '0.8' });
    vi.spyOn(api.userSettings, 'update').mockResolvedValue({ ok: true });
    vi.spyOn(api.crossfade, 'config').mockResolvedValue({ mode: 'crossfade', duration: 4, source: 'global' });
    vi.spyOn(api, 'trackWaveform').mockResolvedValue({ status: 'missing', waveform: null } as any);
    vi.spyOn(api, 'trackSonicFingerprint').mockResolvedValue(null);
    vi.spyOn(api, 'trackLyrics').mockResolvedValue({ lyrics: '', source: 'cache', synced: [] });
  });

  afterEach(() => {
    vi.useRealTimers();
    delete (window as any).AudioContext;
    vi.unstubAllGlobals();
  });

  it('finishes in a hidden tab, on one shared audio clock, without touching the volume', async () => {
    const audio = installAudioContext();
    const { a, b } = await nearTheEnd();
    expect(audio.contexts).toHaveLength(1);
    expect(audio.fade('B').value).toBe(0);
    fireEvent.canPlay(b);
    expect(audio.fade('A').setValueCurveAtTime).toHaveBeenCalledWith(expect.any(Float32Array), 0, 4);
    expect(audio.fade('B').setValueCurveAtTime).toHaveBeenCalledWith(expect.any(Float32Array), 0, 4);
    expect([a.volume, b.volume]).toEqual([0.8, 0.8]);
    expect(latest.currentIndex).toBe(0);
    wait(4100);
    expect(latest).toMatchObject({ currentIndex: 1, isPlaying: true, playToken: 1 });
    expect(audio.fade('B').value).toBe(1);
  });

  it('fades by volume when there is no audio graph', async () => {
    const { a, b } = await nearTheEnd();
    fireEvent.canPlay(b);
    expect(b.volume).toBe(0);
    wait(2000);
    expect(a.volume).toBeCloseTo(0.8 * Math.SQRT1_2, 1);
    expect(b.volume).toBeCloseTo(0.8 * Math.SQRT1_2, 1);
    wait(2100);
    expect(latest.currentIndex).toBe(1);
    expect(b.volume).toBeCloseTo(0.8, 5);
  });

  it('stays paused when paused halfway, and goes on from there', async () => {
    installAudioContext();
    const { b } = await nearTheEnd();
    fireEvent.canPlay(b);
    wait(2000);
    act(() => controls!.togglePlay());
    wait(30_000);
    expect(latest).toMatchObject({ currentIndex: 0, isPlaying: false });
    act(() => controls!.togglePlay());
    wait(1900);
    expect(latest.currentIndex).toBe(0);
    wait(200);
    expect(latest).toMatchObject({ currentIndex: 1, isPlaying: true });
  });

  it('waits with the fade when paused before the next song was ready', async () => {
    const audio = installAudioContext();
    const { b } = await nearTheEnd();
    act(() => controls!.togglePlay());
    fireEvent.canPlay(b);
    expect(audio.fade('B').setValueCurveAtTime).not.toHaveBeenCalled();
    act(() => controls!.togglePlay());
    expect(audio.fade('B').setValueCurveAtTime).toHaveBeenCalledTimes(1);
  });

  it('is back at full level after a skip halfway, and no late event starts the old fade again', async () => {
    const audio = installAudioContext();
    const { b } = await nearTheEnd();
    fireEvent.canPlay(b);
    wait(2000);
    act(() => controls!.next());
    expect(latest).toMatchObject({ currentIndex: 1, playToken: 2 });
    expect(audio.fade('A').value).toBe(1);
    fireEvent.canPlay(b);
    wait(10_000);
    expect(latest).toMatchObject({ currentIndex: 1, playToken: 2 });
  });

  it('stays in the song when the user seeks back during the fade', async () => {
    const audio = installAudioContext();
    const { a, b } = await nearTheEnd();
    fireEvent.canPlay(b);
    wait(1000);
    act(() => controls!.seek(30));
    wait(10_000);
    expect(latest.currentIndex).toBe(0);
    expect(a.currentTime).toBe(30);
    expect(audio.fade('A').value).toBe(1);
  });

  it('follows volume changes during the fade', async () => {
    installAudioContext();
    const { a, b } = await nearTheEnd();
    fireEvent.canPlay(b);
    act(() => controls!.setVolume(0.3));
    expect([a.volume, b.volume]).toEqual([0.3, 0.3]);
    act(() => controls!.toggleMute());
    expect([a.muted, b.muted]).toEqual([true, true]);
  });

  it('shortens the fade to the time left after a slow load', async () => {
    const audio = installAudioContext();
    const { a, b } = await nearTheEnd();
    setMedia(a, { currentTime: 98.5 });
    fireEvent.canPlay(b);
    expect(audio.fade('A').setValueCurveAtTime).toHaveBeenCalledWith(expect.any(Float32Array), 0, 1.5);
  });

  it('starts the next song the ordinary way when it never got ready', async () => {
    installAudioContext();
    const { a } = await nearTheEnd();
    fireEvent.ended(a);
    expect(latest).toMatchObject({ currentIndex: 1, isPlaying: true, playToken: 2 });
  });

  it('plays to the end when the next song fails to load', async () => {
    const audio = installAudioContext();
    const { a, b } = await nearTheEnd();
    fireEvent.error(b);
    setMedia(a, { currentTime: 97 });
    fireEvent.timeUpdate(a);
    expect(b.getAttribute('src')).toBeNull();
    expect(audio.fade('A').value).toBe(1);
    fireEvent.ended(a);
    expect(latest).toMatchObject({ currentIndex: 1, playToken: 2 });
  });

  it('keeps queue edits made during the fade', async () => {
    installAudioContext();
    const { b } = await nearTheEnd();
    fireEvent.canPlay(b);
    act(() => setPlayer({ ...latest, queue: [track('1'), track('9'), track('2'), track('3')] }));
    wait(4100);
    expect(latest.queue.map((t) => t.id)).toEqual(['1', '9', '2', '3']);
    expect(latest.currentIndex).toBe(2);
  });

  it('stays with the song playing when the next one is removed from the queue', async () => {
    const audio = installAudioContext();
    const { b } = await nearTheEnd();
    fireEvent.canPlay(b);
    wait(1000);
    act(() => setPlayer({ ...latest, queue: [track('1'), track('3')] }));
    wait(10_000);
    expect(latest.currentIndex).toBe(0);
    expect(audio.fade('A').value).toBe(1);
  });

  it('starts at the asked position when the second slot plays', async () => {
    installAudioContext();
    const { b } = await nearTheEnd();
    fireEvent.canPlay(b);
    wait(4100);
    act(() => setPlayer({
      ...latest, currentIndex: 2, playToken: 5, resumeAt: { playToken: 5, trackId: '3', sec: 42 },
    }));
    fireEvent.canPlay(b);
    expect(b.currentTime).toBe(42);
  });

  it('builds the audio graph again after the queue was emptied', async () => {
    const audio = installAudioContext();
    const { container } = await nearTheEnd();
    act(() => setPlayer({ queue: [], currentIndex: 0, isPlaying: false, playToken: 1 }));
    act(() => setPlayer({ queue: [track('7')], currentIndex: 0, isPlaying: true, playToken: 2 }));
    const elements = Array.from(container.querySelectorAll('audio'));
    expect(audio.sources.slice(-2).map((s) => s.element)).toEqual(elements);
    expect(audio.sources[0].disconnect).toHaveBeenCalled();
    expect(audio.contexts).toHaveLength(1);
  });

  it('zero-gap goes on with the first song when the queue repeats', async () => {
    installAudioContext();
    vi.mocked(api.crossfade.config).mockResolvedValue({ mode: 'zerogap', duration: 4, source: 'global' });
    const { container } = render(<Harness initial={{ queue: [track('1'), track('2')], currentIndex: 1, isPlaying: true, playToken: 1 }} />);
    await act(async () => { await Promise.resolve(); });
    fireEvent.click(screen.getByLabelText('Repeat off'));
    fireEvent.click(screen.getByLabelText('Repeat track'));
    const [a] = Array.from(container.querySelectorAll('audio'));
    setMedia(a, { currentTime: 99.8, duration: 100 });
    fireEvent.timeUpdate(a);
    fireEvent.ended(a);
    expect(latest).toMatchObject({ currentIndex: 0, isPlaying: true });
  });

  describe('on the beat', () => {
    const PLAN = { outStartSec: 80, inStartSec: 12, lengthSec: 16, outRate: 1.01, inRate: 0.98, beatSec: 0.5 };
    let answer: (startAt: number | null) => Promise<void>;
    let options: Parameters<typeof lineUpSongs>[0];

    /** Plays the first of two songs that match to 20 seconds before their blend. */
    async function nearTheBlend() {
      vi.useFakeTimers();
      vi.mocked(lineUpSongs).mockReset().mockImplementation((given) => {
        options = given;
        return new Promise((resolve) => { answer = async (startAt) => { await act(async () => { resolve(startAt); }); }; });
      });
      vi.spyOn(api.crossfade, 'config').mockResolvedValue({ mode: 'crossfade', duration: 4, source: 'global', beatMatch: true });
      vi.spyOn(api.crossfade, 'plan').mockResolvedValue({ matched: true, ...PLAN });
      vi.spyOn(api.crossfade, 'upcoming').mockResolvedValue({ queued: 0 });
      const { container } = render(<Harness initial={{ queue: ['1', '2', '3'].map(track), currentIndex: 0, isPlaying: true, playToken: 1 }} />);
      await act(async () => { await vi.advanceTimersByTimeAsync(100); });
      await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
      const [a, b] = Array.from(container.querySelectorAll('audio'));
      for (const element of [a, b]) Object.defineProperty(element, 'paused', { configurable: true, value: false });
      setMedia(a, { currentTime: 40, duration: 100 });
      setMedia(b, { currentTime: 0, duration: 100 });
      fireEvent.timeUpdate(a);
      expect(lineUpSongs).not.toHaveBeenCalled();
      setMedia(a, { currentTime: 60 });
      fireEvent.timeUpdate(a);
      expect(lineUpSongs).toHaveBeenCalledTimes(1);
      a.playbackRate = PLAN.outRate;
      b.playbackRate = PLAN.inRate;
      return { a, b };
    }

    const waitLong = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });

    it('blends where the beats meet, hands the bass over, then eases back to normal speed', async () => {
      const { fade, bass } = installAudioContext();
      const { a, b } = await nearTheBlend();
      expect(options.plan).toMatchObject(PLAN);
      expect(fade('B').value).toBe(0);
      await answer(2);
      expect(fade('B').setValueCurveAtTime).toHaveBeenLastCalledWith(expect.any(Float32Array), 2, 16);
      expect(bass('A').setValueCurveAtTime).toHaveBeenLastCalledWith(expect.any(Float32Array), 2, 16);
      await waitLong(17_800);
      expect(latest.currentIndex).toBe(0);
      await waitLong(400);
      expect(latest).toMatchObject({ currentIndex: 1, isPlaying: true });
      expect([fade('B').value, bass('B').value]).toEqual([1, 0]);
      expect(b.playbackRate).toBeCloseTo(PLAN.inRate, 2);
      await waitLong(8500);
      expect(b.playbackRate).toBe(1);
      expect(a.getAttribute('src')).toBeNull();
    });

    it('goes back to normal speed and fades the plain way when the beats cannot be lined up', async () => {
      const { fade } = installAudioContext();
      const { a, b } = await nearTheBlend();
      await answer(null);
      expect(b.getAttribute('src')).toBeNull();
      await waitLong(8500);
      expect(a.playbackRate).toBe(1);
      fireEvent.timeUpdate(a);
      expect(lineUpSongs).toHaveBeenCalledTimes(1);
      setMedia(a, { currentTime: 96 });
      fireEvent.timeUpdate(a);
      fireEvent.canPlay(b);
      expect(fade('B').setValueCurveAtTime).toHaveBeenLastCalledWith(expect.any(Float32Array), 0, 4);
      await waitLong(4100);
      expect(latest.currentIndex).toBe(1);
    });

    it('stays in the song when paused early in the blend, and finishes quickly when paused late', async () => {
      const { fade } = installAudioContext();
      const first = await nearTheBlend();
      await answer(0);
      await waitLong(4000);
      act(() => controls!.togglePlay());
      expect(fade('A').value).toBe(1);
      expect(first.b.getAttribute('src')).toBeNull();
      act(() => controls!.togglePlay());
      setMedia(first.a, { currentTime: 65 });
      fireEvent.timeUpdate(first.a);
      expect(lineUpSongs).toHaveBeenCalledTimes(2);
      await answer(0);
      await waitLong(12_000);
      act(() => controls!.togglePlay());
      await waitLong(30_000);
      expect(latest).toMatchObject({ currentIndex: 0, isPlaying: false });
      act(() => controls!.togglePlay());
      await waitLong(1100);
      expect(latest).toMatchObject({ currentIndex: 1, isPlaying: true });
    });

    it('stops when another song comes next', async () => {
      installAudioContext();
      const { b } = await nearTheBlend();
      act(() => setPlayer({ ...latest, queue: ['1', '9', '2', '3'].map(track) }));
      expect(options.signal.aborted).toBe(true);
      expect(b.getAttribute('src')).toBeNull();
      await answer(1);
      await waitLong(30_000);
      expect(latest.currentIndex).toBe(0);
    });
  });
});
