/**
 * Tests the Suggestions section under a playlist, in the desktop and mobile playlist views.
 */

// @vitest-environment jsdom

import React, { useState } from 'react';
import '@testing-library/jest-dom/vitest';
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import PlaylistsView from '../components/PlaylistsView';
import MobilePlaylistsView from '../mobile/views/MobilePlaylistsView';
import type { MobilePlaylistSelection } from '../mobile/mobileShell';
import type { Playlist, PlaylistTrack, SoundsLikeTrack } from '../types';
import { resetSoundProfilesAvailability } from './soundsLike';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    playlists: {
      list: vi.fn(),
      get: vi.fn(),
      tracks: vi.fn(),
      snapshot: vi.fn(),
      steer: vi.fn(),
      summary: vi.fn(() => new Promise(() => {})),
      addTrack: vi.fn(),
      suggestions: vi.fn(),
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
  id: '7', name: 'Late Night Drive', description: '', kind: 'manual', track_count: 2, total_duration: 400,
  created_at: '2026-01-01T00:00:00Z', updated_at: '2026-01-02T00:00:00Z', art_album_ids: [], remember_progress: 1,
} as unknown as Playlist;

const track = (id: string) => ({
  id, playlist_track_id: `p${id}`, title: `Song ${id}`, artist: 'Someone', album: 'Album', album_id: 'a1', duration: 200,
}) as unknown as PlaylistTrack;
/** Suggestions s<from>…s<to>. */
const found = (from: number, to: number) => ({
  tracks: Array.from({ length: to - from + 1 }, (_, i) => ({ ...track(`s${from + i}`), similarity: 0.9 })) as unknown as SoundsLikeTrack[],
});

let stored: PlaylistTrack[] = [];
const play = vi.fn();

function Mobile() {
  const [selection, setSelection] = useState<MobilePlaylistSelection>({ playlist, tracks: [] });
  return (
    <MobilePlaylistsView initialPlaylistId="7" selection={selection} onSelectionChange={setSelection}
      onPlayTrack={() => {}} onPlayMixTrack={play} onAddToQueue={() => {}} />
  );
}

const VIEWS = {
  desktop: () => render(<PlaylistsView playTrack={play} addToQueue={() => {}} initialPlaylistId="7" />),
  mobile: () => render(<Mobile />),
};

const section = () => screen.findByRole('region', { name: 'Suggestions' });
const shown = () => Array.from(document.querySelectorAll('[data-suggestion]'), (row) => row.getAttribute('data-suggestion'));
const addButton = (id: string) => screen.getByRole('button', { name: `Add Song ${id} to this playlist` });
const refreshButton = () => screen.getByRole('button', { name: 'Refresh suggestions' });

beforeEach(() => {
  vi.clearAllMocks();
  resetSoundProfilesAvailability();
  stored = [track('1'), track('2')];
  apiMock.playlists.list.mockResolvedValue([playlist]);
  apiMock.playlists.get.mockResolvedValue(playlist);
  apiMock.playlists.tracks.mockImplementation(async () => [...stored]);
  apiMock.playlists.addTrack.mockImplementation(async (_: string, id: string) => {
    stored = [...stored, track(id)];
    return { ok: true };
  });
  apiMock.playlists.suggestions.mockResolvedValue(found(1, 9));
  apiMock.boogiemix.soundProfilesStatus.mockResolvedValue({ profiled: 10 });
  apiMock.boogiemix.listOutputs.mockResolvedValue([]);
  apiMock.boogiemix.listAllOutputs.mockResolvedValue([]);
  apiMock.boogiemix.latestJobForPlaylist.mockResolvedValue(null);
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe.each(['desktop', 'mobile'] as const)('Suggestions on %s', (view) => {
  const open = async () => {
    VIEWS[view]();
    await screen.findByText('Song 1');
  };
  const nothingShown = async () => {
    await act(async () => {});
    await act(async () => {});
    expect(screen.queryByRole('region', { name: 'Suggestions' })).not.toBeInTheDocument();
  };

  it('shows six and plays one on its own', async () => {
    await open();
    await section();
    expect(apiMock.playlists.suggestions).toHaveBeenCalledWith('7');
    expect(shown()).toEqual(['s1', 's2', 's3', 's4', 's5', 's6']);
    fireEvent.click(within(await section()).getByRole('button', { name: 'Play Song s2' }));
    expect(play).toHaveBeenCalledTimes(1);
    const [first, queue, source] = play.mock.calls[0];
    expect(first.id).toBe('s2');
    expect(queue.map((t: PlaylistTrack) => t.id)).toEqual(['s2']);
    expect(source, 'not played as part of the playlist').toBeUndefined();
  });

  it('puts the next one in the place of an added track, without a loading state', async () => {
    await open();
    await section();
    fireEvent.click(addButton('s2'));
    await waitFor(() => expect(shown()).toEqual(['s1', 's7', 's3', 's4', 's5', 's6']));
    expect(apiMock.playlists.addTrack).toHaveBeenCalledWith('7', 's2');
    expect(screen.queryByText('Loading…')).not.toBeInTheDocument();
    // Now a row of the playlist.
    expect(await screen.findByText('Song s2')).toBeInTheDocument();
    expect(apiMock.playlists.suggestions).toHaveBeenCalledTimes(1);
  });

  it('ignores the second click of a double click', async () => {
    await open();
    await section();
    fireEvent.click(addButton('s1'), { detail: 1 });
    await waitFor(() => expect(shown()[0]).toBe('s7'));
    fireEvent.click(addButton('s7'), { detail: 2 });
    await act(async () => {});
    expect(apiMock.playlists.addTrack).toHaveBeenCalledTimes(1);
  });

  it('counts a track that is already in the playlist as added', async () => {
    apiMock.playlists.addTrack.mockRejectedValue(new Error('Track already in playlist'));
    await open();
    await section();
    fireEvent.click(addButton('s1'));
    await waitFor(() => expect(shown()[0]).toBe('s7'));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('keeps the row and says so when adding fails', async () => {
    apiMock.playlists.addTrack.mockRejectedValueOnce(new Error('Server error 500'));
    await open();
    await section();
    fireEvent.click(addButton('s1'));
    expect(await screen.findByRole('alert')).toHaveTextContent('Couldn’t add this track.');
    expect(shown()[0]).toBe('s1');
    fireEvent.click(addButton('s1'));
    await waitFor(() => expect(shown()[0]).toBe('s7'));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('pages through what came back, then asks again', async () => {
    await open();
    await section();
    fireEvent.click(refreshButton());
    expect(shown()).toEqual(['s7', 's8', 's9']);
    apiMock.playlists.suggestions.mockResolvedValue(found(20, 27));
    fireEvent.click(refreshButton());
    await waitFor(() => expect(shown()).toEqual(['s20', 's21', 's22', 's23', 's24', 's25']));
    expect(apiMock.playlists.suggestions).toHaveBeenCalledTimes(2);
  });

  it('asks again when the last suggestion was added, and has no Refresh with nothing more to show', async () => {
    apiMock.playlists.suggestions.mockResolvedValueOnce(found(1, 1)).mockResolvedValueOnce(found(5, 6));
    await open();
    await section();
    expect(screen.queryByRole('button', { name: 'Refresh suggestions' })).not.toBeInTheDocument();
    fireEvent.click(addButton('s1'));
    await waitFor(() => expect(shown()).toEqual(['s5', 's6']));
    expect(apiMock.playlists.suggestions).toHaveBeenCalledTimes(2);
  });

  it.each([
    ['sound profiles', () => apiMock.boogiemix.soundProfilesStatus.mockResolvedValue({ profiled: 0 })],
    ['results', () => apiMock.playlists.suggestions.mockResolvedValue({ tracks: [] })],
    ['an answer', () => apiMock.playlists.suggestions.mockRejectedValue(new Error('Server error 500'))],
    ['anything but its own tracks', () => apiMock.playlists.suggestions.mockResolvedValue({ tracks: [track('1')] })],
  ])('stays out of sight without %s', async (_, arrange) => {
    arrange();
    await open();
    await nothingShown();
  });

  it('is not asked for in an empty playlist', async () => {
    stored = [];
    VIEWS[view]();
    await waitFor(() => expect(apiMock.playlists.tracks).toHaveBeenCalled());
    await nothingShown();
    expect(apiMock.playlists.suggestions).not.toHaveBeenCalled();
  });

  it('is not asked for in a smart playlist', async () => {
    const smart = { ...playlist, kind: 'smart' };
    apiMock.playlists.list.mockResolvedValue([smart]);
    apiMock.playlists.get.mockResolvedValue(smart);
    apiMock.playlists.snapshot.mockResolvedValue({ playlist: smart, tracks: stored, membershipRevision: 1, refreshError: null });
    apiMock.playlists.steer.mockRejectedValue(new Error('none'));
    await open();
    await waitFor(() => expect(apiMock.playlists.snapshot).toHaveBeenCalled());
    await nothingShown();
    expect(apiMock.playlists.suggestions).not.toHaveBeenCalled();
  });

  it('waits until the end of the list comes near the screen', async () => {
    let reach: (() => void) | null = null;
    vi.stubGlobal('IntersectionObserver', class {
      constructor(private callback: (entries: { isIntersecting: boolean }[]) => void) {}
      observe(el: Element) {
        if (el.getAttribute('aria-hidden')) reach = () => this.callback([{ isIntersecting: true }]);
      }
      unobserve() {}
      disconnect() {}
    });
    await open();
    await waitFor(() => expect(reach).not.toBeNull());
    expect(apiMock.playlists.suggestions).not.toHaveBeenCalled();
    act(() => reach!());
    await section();
    expect(apiMock.playlists.suggestions).toHaveBeenCalledTimes(1);
  });
});

it('hides on mobile while the playlist search has text, and comes back as it was', async () => {
  VIEWS.mobile();
  await section();
  fireEvent.click(refreshButton());
  const search = screen.getByPlaceholderText('Search this playlist');
  fireEvent.change(search, { target: { value: 'song' } });
  expect(screen.queryByRole('region', { name: 'Suggestions' })).not.toBeInTheDocument();
  fireEvent.change(search, { target: { value: '' } });
  expect(shown()).toEqual(['s7', 's8', 's9']);
  expect(apiMock.playlists.suggestions).toHaveBeenCalledTimes(1);
});
