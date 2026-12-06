import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import type { SoundProfilesStatus, Track } from '../types';
import SoundsLikePanel, { NO_PROFILE_TEXT } from './SoundsLikePanel';
import {
  SOUNDS_LIKE_EVENT, canSoundsLike, openSoundsLike, resetSoundProfilesAvailability, soundProfilesAvailable,
  startSoundRadio, type SoundsLikeRequest,
} from './soundsLike';

function status(profiled: number): SoundProfilesStatus {
  return { modelReady: true, profiled, total: 100, running: false, failed: 0, paused: false, hold: null };
}

function track(id: string, title: string, artist = 'Artist'): Track {
  return { id, title, artist, album: 'Album', file_name: `${id}.flac`, duration: 245 } as Track;
}

describe('sounds like events and availability', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    resetSoundProfilesAvailability();
  });

  it('fires the event for the list and for the radio', () => {
    const seen: SoundsLikeRequest[] = [];
    const listener = (e: Event) => seen.push((e as CustomEvent<SoundsLikeRequest>).detail);
    window.addEventListener(SOUNDS_LIKE_EVENT, listener);
    openSoundsLike('t1');
    startSoundRadio('t2');
    window.removeEventListener(SOUNDS_LIKE_EVENT, listener);
    expect(seen).toEqual([{ trackId: 't1', mode: 'list' }, { trackId: 't2', mode: 'radio' }]);
  });

  it('asks the server once and keeps the answer', async () => {
    const call = vi.spyOn(api.boogiemix, 'soundProfilesStatus').mockResolvedValue(status(3));
    expect(await soundProfilesAvailable()).toBe(true);
    expect(await soundProfilesAvailable()).toBe(true);
    expect(call).toHaveBeenCalledTimes(1);
    resetSoundProfilesAvailability();
    call.mockResolvedValue(status(0));
    expect(await soundProfilesAvailable()).toBe(false);
    resetSoundProfilesAvailability();
    call.mockRejectedValue(new Error('Server error 500'));
    expect(await soundProfilesAvailable()).toBe(false);
  });

  it('offers the entries only for library tracks once profiles exist', () => {
    expect(canSoundsLike('t1', true)).toBe(true);
    expect(canSoundsLike('t1', false)).toBe(false);
    expect(canSoundsLike('boogiemix:7', true)).toBe(false);
    expect(canSoundsLike(null, true)).toBe(false);
  });
});

describe('SoundsLikePanel', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('lists the tracks, plays from a row and starts Sound Radio', async () => {
    const seed = track('seed', 'Seed Song');
    const list = [{ ...track('b1', 'One', 'Bee'), similarity: 0.93 }, { ...track('c1', 'Uno', 'Cee'), similarity: 0.88 }];
    vi.spyOn(api, 'soundsLike').mockResolvedValue({ seed, tracks: list });
    const radio = [seed, track('c1', 'Uno', 'Cee'), track('b1', 'One', 'Bee')];
    vi.spyOn(api, 'soundRadio').mockResolvedValue({ seed, tracks: radio });
    const onPlay = vi.fn();
    const onClose = vi.fn();
    render(<SoundsLikePanel request={{ trackId: 'seed', mode: 'list' }} variant="modal" onPlay={onPlay} onClose={onClose} />);

    expect(await screen.findByRole('dialog', { name: 'Sounds Like This' })).toBeInTheDocument();
    expect(await screen.findByText('One')).toBeInTheDocument();
    expect(screen.getByText('Seed Song')).toBeInTheDocument();
    expect(screen.getByText('Bee · Album')).toBeInTheDocument();
    expect(screen.getAllByText('4:05')).toHaveLength(2);

    fireEvent.click(screen.getByRole('button', { name: 'Play Uno' }));
    expect(onPlay).toHaveBeenLastCalledWith(list, list[1], { type: 'radio', id: 'seed' });
    expect(onClose).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: 'Sound Radio' }));
    await waitFor(() => expect(onPlay).toHaveBeenLastCalledWith(radio, seed, { type: 'radio', id: 'seed' }));
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('says when the track has no sound profile', async () => {
    vi.spyOn(api, 'soundsLike').mockRejectedValue(new Error('no_profile'));
    render(<SoundsLikePanel request={{ trackId: 'bare', mode: 'list' }} variant="modal" onPlay={vi.fn()} onClose={vi.fn()} />);
    expect(await screen.findByText(NO_PROFILE_TEXT)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Sound Radio' })).not.toBeInTheDocument();
  });

  it('shows other errors as they come', async () => {
    vi.spyOn(api, 'soundsLike').mockRejectedValue(new Error('Server error 500'));
    render(<SoundsLikePanel request={{ trackId: 't', mode: 'list' }} variant="sheet" onPlay={vi.fn()} onClose={vi.fn()} />);
    expect(await screen.findByRole('alert')).toHaveTextContent('Server error 500');
  });

  it('starts Sound Radio without showing anything, and shows the panel only when it cannot', async () => {
    const seed = track('seed', 'Seed Song');
    vi.spyOn(api, 'soundRadio').mockResolvedValueOnce({ seed, tracks: [seed] });
    const onPlay = vi.fn();
    const onClose = vi.fn();
    const { container, rerender } = render(
      <SoundsLikePanel request={{ trackId: 'seed', mode: 'radio' }} variant="modal" onPlay={onPlay} onClose={onClose} />,
    );
    expect(container).toBeEmptyDOMElement();
    await waitFor(() => expect(onPlay).toHaveBeenCalledWith([seed], seed, { type: 'radio', id: 'seed' }));
    expect(onClose).toHaveBeenCalled();
    expect(container).toBeEmptyDOMElement();

    vi.spyOn(api, 'soundRadio').mockRejectedValueOnce(new Error('no_profile'));
    await act(async () => {
      rerender(<SoundsLikePanel request={{ trackId: 'bare', mode: 'radio' }} variant="modal" onPlay={onPlay} onClose={onClose} />);
    });
    expect(await screen.findByText(NO_PROFILE_TEXT)).toBeInTheDocument();
  });

  it('uses a bottom sheet on mobile', async () => {
    const seed = track('seed', 'Seed Song');
    vi.spyOn(api, 'soundsLike').mockResolvedValue({ seed, tracks: [] });
    const onClose = vi.fn();
    render(<SoundsLikePanel request={{ trackId: 'seed', mode: 'list' }} variant="sheet" onPlay={vi.fn()} onClose={onClose} />);
    expect(await screen.findByText('Seed Song · Artist')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalled();
  });
});
