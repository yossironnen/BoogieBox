import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import type { Playlist, SearchResult, SoundJourneyTrack, Track } from '../types';
import JourneyPanel, {
  JOURNEY_END_NO_PROFILE, JOURNEY_FROM_QUEUE, JOURNEY_PLAY_LABEL, JOURNEY_SAME_SONG, JOURNEY_SEARCH_PLACEHOLDER,
  journeyPlaylistName, journeyPosition,
} from './JourneyPanel';
import { savedAsPlaylistText } from '../saveAsPlaylist';
import { NO_PROFILE_TEXT } from './SoundsLikePanel';
import { JOURNEY_EVENT, openJourney, type JourneyRequest } from './soundsLike';

function track(id: string, title: string, artist = 'Artist'): Track {
  return { id, title, artist, album: 'Album', file_name: `${id}.flac`, duration: 245 } as Track;
}

function stop(id: string, title: string, toStart: number, toEnd: number): SoundJourneyTrack {
  return { ...track(id, title), to_start: toStart, to_end: toEnd };
}

const START = track('a', 'Start Song');
const END = track('z', 'End Song');
const PATH = [stop('a', 'Start Song', 1, 0.1), stop('m', 'Middle', 0.6, 0.6), stop('z', 'End Song', 0.1, 1)];

function renderPanel(overrides: Partial<React.ComponentProps<typeof JourneyPanel>> = {}) {
  const props = {
    request: { trackId: 'a' } as JourneyRequest,
    variant: 'modal' as const,
    queue: [START, END, track('boogiemix:1', 'A Mix')],
    onPlay: vi.fn(),
    onQueue: vi.fn(),
    onClose: vi.fn(),
    ...overrides,
  };
  render(<JourneyPanel {...props} />);
  return props;
}

describe('sound journeys', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    vi.spyOn(api, 'track').mockResolvedValue(START);
  });

  it('fires the journey event', () => {
    const seen: JourneyRequest[] = [];
    const listener = (e: Event) => seen.push((e as CustomEvent<JourneyRequest>).detail);
    window.addEventListener(JOURNEY_EVENT, listener);
    openJourney('t1');
    window.removeEventListener(JOURNEY_EVENT, listener);
    expect(seen).toEqual([{ trackId: 't1' }]);
  });

  it('names the playlist after both ends and places stops between them', () => {
    expect(journeyPlaylistName(START, END)).toBe('Journey: Start Song → End Song');
    expect(savedAsPlaylistText('X')).toBe('Saved as playlist “X”.');
    expect(journeyPosition(PATH[0])).toBeCloseTo(0.091, 2);
    expect(journeyPosition(PATH[1])).toBe(0.5);
    expect(journeyPosition(stop('x', 'x', -1, -1))).toBe(0.5);
  });

  it('offers queue songs as destinations (not the start, not mixes) and builds the journey', async () => {
    const journey = vi.spyOn(api, 'soundJourney').mockResolvedValue({ tracks: PATH });
    const props = renderPanel();
    expect(await screen.findByRole('dialog', { name: 'Sound Journey' })).toBeInTheDocument();
    const queueList = screen.getByRole('list', { name: JOURNEY_FROM_QUEUE });
    expect(queueList).toHaveTextContent('End Song');
    expect(queueList).not.toHaveTextContent('Start Song');
    expect(queueList).not.toHaveTextContent('A Mix');

    fireEvent.click(screen.getByRole('button', { name: /End Song/ }));
    await screen.findByText('Middle');
    expect(journey).toHaveBeenLastCalledWith('a', 'z', 25);

    fireEvent.click(screen.getByRole('button', { name: '40 tracks' }));
    await waitFor(() => expect(journey).toHaveBeenLastCalledWith('a', 'z', 40));

    fireEvent.click(await screen.findByRole('button', { name: JOURNEY_PLAY_LABEL }));
    expect(props.onPlay).toHaveBeenCalledWith(PATH, PATH[0], { type: 'radio', id: 'a' });
    expect(props.onClose).toHaveBeenCalled();
  });

  it('searches for a destination, adds the journey to the queue and saves it as a playlist', async () => {
    vi.spyOn(api, 'search').mockResolvedValue({ tracks: [START, END] } as SearchResult);
    vi.spyOn(api, 'soundJourney').mockResolvedValue({ tracks: PATH });
    const create = vi.spyOn(api.playlists, 'create').mockResolvedValue({ id: 9 } as unknown as Playlist);
    const add = vi.spyOn(api.playlists, 'addTracks').mockResolvedValue({});
    const props = renderPanel({ queue: [] });
    fireEvent.change(screen.getByRole('searchbox', { name: JOURNEY_SEARCH_PLACEHOLDER }), { target: { value: 'end' } });
    const results = await screen.findByRole('list', { name: JOURNEY_SEARCH_PLACEHOLDER });
    expect(results).not.toHaveTextContent('Start Song');
    fireEvent.click(screen.getByRole('button', { name: /End Song/ }));
    await screen.findByText('Middle');

    fireEvent.click(screen.getByRole('button', { name: 'Save as playlist' }));
    expect(await screen.findByText('Saved as playlist “Journey: Start Song → End Song”.')).toBeInTheDocument();
    expect(create).toHaveBeenCalledWith('Journey: Start Song → End Song');
    expect(add).toHaveBeenCalledWith(9, ['a', 'm', 'z']);

    fireEvent.click(screen.getByRole('button', { name: 'Add to queue' }));
    expect(props.onQueue).toHaveBeenCalledWith(PATH);
  });

  it('numbers the playlist when the name is taken and keeps the journey when saving fails', async () => {
    vi.spyOn(api, 'soundJourney').mockResolvedValue({ tracks: PATH });
    const create = vi.spyOn(api.playlists, 'create')
      .mockRejectedValueOnce(new Error('A playlist with this name already exists'))
      .mockResolvedValueOnce({ id: 10 } as unknown as Playlist)
      .mockRejectedValueOnce(new Error('Server error 500'));
    vi.spyOn(api.playlists, 'addTracks').mockResolvedValue({});
    renderPanel();
    fireEvent.click(await screen.findByRole('button', { name: /End Song/ }));
    await screen.findByText('Middle');
    fireEvent.click(screen.getByRole('button', { name: 'Save as playlist' }));
    expect(await screen.findByText('Saved as playlist “Journey: Start Song → End Song (2)”.')).toBeInTheDocument();
    expect(create).toHaveBeenNthCalledWith(2, 'Journey: Start Song → End Song (2)');

    fireEvent.click(screen.getByRole('button', { name: '15 tracks' }));
    await screen.findByText('Middle');
    fireEvent.click(await screen.findByRole('button', { name: 'Save as playlist' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Server error 500');
    expect(screen.getByText('Middle')).toBeInTheDocument();
  });

  it('asks again when the destination has no profile or is the same song', async () => {
    const journey = vi.spyOn(api, 'soundJourney').mockRejectedValueOnce(new Error('no_profile_end'));
    renderPanel();
    fireEvent.click(await screen.findByRole('button', { name: /End Song/ }));
    expect(await screen.findByText(JOURNEY_END_NO_PROFILE)).toBeInTheDocument();
    journey.mockRejectedValueOnce(new Error('same_song'));
    fireEvent.click(screen.getByRole('button', { name: /End Song/ }));
    expect(await screen.findByText(JOURNEY_SAME_SONG)).toBeInTheDocument();
  });

  it('says when the start has no sound profile, and shows other errors', async () => {
    vi.spyOn(api, 'soundJourney').mockRejectedValueOnce(new Error('no_profile_start'));
    renderPanel();
    fireEvent.click(await screen.findByRole('button', { name: /End Song/ }));
    expect(await screen.findByText(NO_PROFILE_TEXT)).toBeInTheDocument();
  });

  it('shows server errors as they come, in a bottom sheet on mobile', async () => {
    vi.spyOn(api, 'soundJourney').mockRejectedValueOnce(new Error('Server error 500'));
    renderPanel({ variant: 'sheet' });
    fireEvent.click(await screen.findByRole('button', { name: /End Song/ }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Server error 500');
  });
});
