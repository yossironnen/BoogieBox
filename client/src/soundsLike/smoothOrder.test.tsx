/**
 * Tests Smooth Order: the helpers, the desktop toolbar button and the mobile button.
 */

// @vitest-environment jsdom

import React, { useState } from 'react';
import '@testing-library/jest-dom/vitest';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import PlaylistsView from '../components/PlaylistsView';
import MobilePlaylistsView from '../mobile/views/MobilePlaylistsView';
import type { MobilePlaylistSelection } from '../mobile/mobileShell';
import type { Playlist, PlaylistTrack } from '../types';
import { resetSoundProfilesAvailability } from './soundsLike';
import { inSmoothOrder, smoothOrderLimit } from './useSmoothOrder';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    playlists: {
      list: vi.fn(),
      get: vi.fn(),
      tracks: vi.fn(),
      snapshot: vi.fn(),
      steer: vi.fn(),
      reorder: vi.fn(),
      smoothOrder: vi.fn(),
      suggestions: vi.fn(async () => ({ tracks: [] })),
      exportM3uUrl: vi.fn(() => '#export'),
    },
    search: vi.fn(),
    albumArtUrl: vi.fn(() => '/art'),
    boogiemix: {
      soundProfilesStatus: vi.fn(),
      listOutputs: vi.fn(),
      listAllOutputs: vi.fn(),
      latestJobForPlaylist: vi.fn(),
    },
  },
}));

vi.mock('../api', () => ({ api: apiMock }));

const playlist = {
  id: '7', name: 'Late Night Drive', description: '', kind: 'manual', track_count: 4, total_duration: 800,
  created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-02T00:00:00Z', art_album_ids: [], remember_progress: 1,
} as unknown as Playlist;

const track = (id: string) => ({
  id, playlist_track_id: `p${id}`, title: `Song ${id}`, artist: 'Someone', album: 'Album', album_id: 'a1', duration: 200,
}) as unknown as PlaylistTrack;
const many = (count: number) => Array.from({ length: count }, (_, i) => track(String(i + 1)));

const NAME = 'Play in smooth order';
const TOO_FEW = 'Smooth Order needs at least 3 tracks';
const TOO_MANY = 'Smooth Order works on up to 500 tracks';

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

const play = vi.fn();

function Mobile() {
  const [selection, setSelection] = useState<MobilePlaylistSelection>({ playlist, tracks: [] });
  return (
    <MobilePlaylistsView initialPlaylistId="7" selection={selection} onSelectionChange={setSelection}
      onPlayTrack={play} onPlayMixTrack={() => {}} onAddToQueue={() => {}} />
  );
}

const VIEWS = {
  desktop: () => render(<PlaylistsView playTrack={play} addToQueue={() => {}} initialPlaylistId="7" />),
  mobile: () => render(<Mobile />),
};

beforeEach(() => {
  vi.clearAllMocks();
  resetSoundProfilesAvailability();
  apiMock.playlists.list.mockResolvedValue([playlist]);
  apiMock.playlists.get.mockResolvedValue(playlist);
  apiMock.playlists.tracks.mockResolvedValue(many(4));
  apiMock.playlists.smoothOrder.mockResolvedValue({ trackIds: ['1', '3', '2'], profiled: 3, total: 3 });
  apiMock.boogiemix.soundProfilesStatus.mockResolvedValue({ profiled: 10 });
  apiMock.boogiemix.listOutputs.mockResolvedValue([]);
  apiMock.boogiemix.listAllOutputs.mockResolvedValue([]);
  apiMock.boogiemix.latestJobForPlaylist.mockResolvedValue(null);
});
afterEach(cleanup);

describe('smooth order helpers', () => {
  it('sorts by the answer and puts unknown tracks last, as listed', () => {
    const listed = many(5);
    expect(inSmoothOrder(listed, ['3', '1', '99', '5']).map((t) => t.id)).toEqual(['3', '1', '5', '2', '4']);
    expect(listed.map((t) => t.id)).toEqual(['1', '2', '3', '4', '5']);
  });

  it('allows 3 to 500 tracks', () => {
    expect(smoothOrderLimit(2)).toBe(TOO_FEW);
    expect(smoothOrderLimit(3)).toBeNull();
    expect(smoothOrderLimit(500)).toBeNull();
    expect(smoothOrderLimit(501)).toBe(TOO_MANY);
  });
});

describe.each(['desktop', 'mobile'] as const)('Smooth Order on %s', (view) => {
  const open = async () => {
    const result = VIEWS[view]();
    await screen.findByText('Song 1');
    return result;
  };

  it('plays the playlist in the returned order and never saves it', async () => {
    await open();
    fireEvent.click(await screen.findByRole('button', { name: NAME }));
    await waitFor(() => expect(play).toHaveBeenCalledTimes(1));
    expect(apiMock.playlists.smoothOrder).toHaveBeenCalledWith('7');
    const [first, ordered, source] = play.mock.calls[0];
    expect(first.id).toBe('1');
    expect(ordered.map((t: PlaylistTrack) => t.id)).toEqual(['1', '3', '2', '4']);
    // MobileApp adds the source itself.
    if (view === 'desktop') expect(source).toEqual({ type: 'playlist', id: '7', rememberProgress: true });
    expect(apiMock.playlists.reorder).not.toHaveBeenCalled();
  });

  it('ignores a second click while waiting', async () => {
    const answer = deferred<{ trackIds: string[] }>();
    apiMock.playlists.smoothOrder.mockReturnValue(answer.promise);
    await open();
    const button = await screen.findByRole('button', { name: NAME });
    fireEvent.click(button);
    fireEvent.click(button);
    expect(button).toHaveAttribute('aria-busy', 'true');
    await act(async () => answer.resolve({ trackIds: ['1', '2', '3', '4'] }));
    expect(apiMock.playlists.smoothOrder).toHaveBeenCalledTimes(1);
    expect(play).toHaveBeenCalledTimes(1);
    expect(button).not.toHaveAttribute('aria-busy');
  });

  it('plays nothing when the playlist was left meanwhile', async () => {
    const answer = deferred<{ trackIds: string[] }>();
    apiMock.playlists.smoothOrder.mockReturnValue(answer.promise);
    await open();
    fireEvent.click(await screen.findByRole('button', { name: NAME }));
    fireEvent.click(screen.getByRole('button', { name: view === 'desktop' ? 'Back to Playlists' : /back/i }));
    await waitFor(() => expect(screen.queryByText('Song 1')).not.toBeInTheDocument());
    await act(async () => answer.resolve({ trackIds: ['1', '2', '3', '4'] }));
    expect(play).not.toHaveBeenCalled();
  });

  it('is left out without sound profiles', async () => {
    apiMock.boogiemix.soundProfilesStatus.mockResolvedValue({ profiled: 0 });
    await open();
    await act(async () => {});
    expect(screen.queryByRole('button', { name: NAME })).not.toBeInTheDocument();
  });

  it.each([[2, TOO_FEW], [501, TOO_MANY]])('is off with %i tracks and says why', async (count, reason) => {
    apiMock.playlists.tracks.mockResolvedValue(many(count));
    const { container } = await open();
    // A plain selector: a role or label query goes through every element of 501 rows, which takes over a second.
    const button = await waitFor(() => {
      const found = container.querySelector<HTMLButtonElement>(`button[aria-label="${NAME}"]`);
      expect(found).not.toBeNull();
      return found!;
    });
    expect(button).toHaveAttribute('aria-disabled', 'true');
    expect(button).toHaveAttribute('aria-description', reason);
    if (view === 'desktop') expect(button).toHaveAttribute('data-tip', reason);
    fireEvent.click(button);
    if (view === 'mobile') expect(screen.getByRole('alert')).toHaveTextContent(reason);
    expect(apiMock.playlists.smoothOrder).not.toHaveBeenCalled();
  });

  it.each([
    ['no_profile', 'These tracks don’t have sound profiles yet.'],
    ['too_many_tracks', TOO_MANY],
    ['Server error 500', 'Couldn’t work out a smooth order.'],
  ])('explains %s, and the next try clears it', async (code, message) => {
    apiMock.playlists.smoothOrder.mockRejectedValueOnce(new Error(code));
    await open();
    const button = await screen.findByRole('button', { name: NAME });
    fireEvent.click(button);
    expect(await screen.findByRole('alert')).toHaveTextContent(message);
    expect(play).not.toHaveBeenCalled();
    fireEvent.click(button);
    await waitFor(() => expect(play).toHaveBeenCalledTimes(1));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});
