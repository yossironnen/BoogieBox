/**
 * Tests Mobile Action Sheets.Test behavior for BoogieBox regressions.
 */

import React from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../../api';
import type { ArtistLink, Playlist } from '../../types';
import { MobilePlaylistEditorSheet, useMobileTrackActions } from './MobileActionSheets';
import { favouritesStore } from '../../favourites';
import { SOUNDS_LIKE_EVENT, resetSoundProfilesAvailability, type SoundsLikeRequest } from '../../soundsLike/soundsLike';
vi.mock('../../api', () => ({
  api: {
    albumArtUrl: vi.fn((albumId: string, size: number) => `/api/albums/${albumId}/art?size=${size}`),
    playlists: {
      create: vi.fn(),
      addTrack: vi.fn(),
    },
    favourites: { ids: vi.fn(), add: vi.fn().mockResolvedValue({ ok: true }), remove: vi.fn().mockResolvedValue({ ok: true }) },
    boogiemix: { soundProfilesStatus: vi.fn().mockResolvedValue({ profiled: 0, total: 0 }) },
  },
}));

const playlists: Playlist[] = [
  {
    id: '1',
    name: 'Night Drive',
    description: null,
    created_at: '2026-01-01',
    updated_at: '2026-01-01',
    track_count: 2,
    total_duration: 500,
    art_album_ids: ['3'],
  },
];

function Harness({ artists, onOpenArtist }: { artists?: ArtistLink[]; onOpenArtist?: (artist: ArtistLink) => void } = {}) {
  const actions = useMobileTrackActions({
    playlists,
    onPlayTrack: vi.fn(),
    onAddToQueue: vi.fn(),
    onOpenArtist,
  });

  return (
    <div>
      <button
        type="button"
        onClick={() => actions.openForTrack({
          id: '22',
          file_path: 'x',
          file_name: 'neon.mp3',
          file_size: 1,
          format: 'MP3',
          duration: 200,
          bitrate: 320,
          sample_rate: 44100,
          channels: 2,
          title: 'Neon',
          artist: 'Artist',
          album: 'Album',
          library_name: 'Main',
          track_number: 1,
          disc_number: 1,
          year: 2025,
          genre: 'Electronic',
          composer: null,
          comment: null,
          bpm: null,
          scanned_at: '2026-01-01',
          artists,
        })}
      >
        Open
      </button>
      {actions.actionsSheet}
      {actions.pickerSheet}
      {actions.createSheet}
    </div>
  );
}

describe('MobileActionSheets', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('blocks duplicate playlist names in the editor sheet', async () => {
    const onSubmit = vi.fn();
    render(
      <MobilePlaylistEditorSheet
        open={true}
        mode="create"
        existingPlaylists={playlists}
        onClose={() => {}}
        onSubmit={onSubmit}
      />,
    );

    fireEvent.change(screen.getByPlaceholderText('Late-night mix'), { target: { value: ' night   drive ' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create playlist' }));

    expect(await screen.findByText('A playlist with this name already exists.')).toBeInTheDocument();
    expect(onSubmit).not.toHaveBeenCalled();
  });

  it('creates a playlist from the picker flow and adds the active track', async () => {
    vi.mocked(api.playlists.create).mockResolvedValue({
      id: '7',
      name: 'Fresh Picks',
      description: null,
      created_at: '2026-01-01',
      updated_at: '2026-01-01',
      track_count: 0,
      total_duration: 0,
    });
    vi.mocked(api.playlists.addTrack).mockResolvedValue({ ok: true });

    render(<Harness />);

    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    fireEvent.click(screen.getByRole('button', { name: 'Add To Playlist' }));
    expect(document.querySelector('img[src*="/api/albums/3/art?size=300"]')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'New Playlist' }));
    fireEvent.change(screen.getByPlaceholderText('Late-night mix'), { target: { value: 'Fresh Picks' } });
    fireEvent.click(screen.getByRole('button', { name: 'Create playlist' }));

    await waitFor(() => expect(api.playlists.create).toHaveBeenCalledWith('Fresh Picks', ''));
    await waitFor(() => expect(api.playlists.addTrack).toHaveBeenCalledWith('7', '22'));
  });

  it('adds the track to Favourites and back out', async () => {
    favouritesStore.reset();
    render(<Harness />);
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Add To Favourites' }));
    await waitFor(() => expect(api.favourites.add).toHaveBeenCalledWith('track', '22'));
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Remove From Favourites' }));
    await waitFor(() => expect(api.favourites.remove).toHaveBeenCalledWith('track', '22'));
  });

  it('Go To Artist opens a single credited artist, or the chooser when there are several', async () => {
    const onOpenArtist = vi.fn();
    const main: ArtistLink = { id: 'm', name: 'Main Act', role: 'main' };
    const guest: ArtistLink = { id: 'g', name: 'Guest', role: 'featured' };
    const { unmount } = render(<Harness artists={[main]} onOpenArtist={onOpenArtist} />);
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Go To Artist' }));
    expect(onOpenArtist).toHaveBeenCalledWith(main);
    unmount();

    onOpenArtist.mockClear();
    render(<Harness artists={[main, guest]} onOpenArtist={onOpenArtist} />);
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    const entry = await screen.findByRole('button', { name: 'Go To Artist' });
    expect(entry).toHaveTextContent('Main Act, Guest');
    fireEvent.click(entry);
    const chooser = await screen.findByRole('menu', { name: 'Go to artist' });
    fireEvent.click(within(chooser).getByRole('menuitem', { name: /Guest/ }));
    expect(onOpenArtist).toHaveBeenCalledWith(guest);
    await waitFor(() => expect(screen.queryByRole('menu', { name: 'Go to artist' })).not.toBeInTheDocument());
  });

  it('offers Sounds Like This and Sound Radio once sound profiles exist', async () => {
    resetSoundProfilesAvailability();
    vi.mocked(api.boogiemix.soundProfilesStatus).mockResolvedValueOnce({
      modelReady: true, profiled: 5, total: 9, running: false, failed: 0, paused: false, hold: null,
    });
    const seen: SoundsLikeRequest[] = [];
    const listener = (e: Event) => seen.push((e as CustomEvent<SoundsLikeRequest>).detail);
    window.addEventListener(SOUNDS_LIKE_EVENT, listener);
    render(<Harness />);
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    expect(await screen.findByRole('button', { name: 'Sounds Like This' })).toBeInTheDocument();
    expect(screen.getByText('Tracks with a similar sound')).toBeInTheDocument();
    expect(screen.getByText('Play this track, then similar ones')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Journey From Here' })).toBeInTheDocument();
    expect(screen.getByText('A path of tracks to a song you pick')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Sound Radio' }));
    window.removeEventListener(SOUNDS_LIKE_EVENT, listener);
    expect(seen).toEqual([{ trackId: '22', mode: 'radio' }]);
    resetSoundProfilesAvailability();
  });

  it('has no Go To Artist entry without credited artists or a handler', async () => {
    render(<Harness onOpenArtist={vi.fn()} />);
    fireEvent.click(screen.getByRole('button', { name: 'Open' }));
    await screen.findByRole('button', { name: 'Add To Queue' });
    expect(screen.queryByRole('button', { name: 'Go To Artist' })).toBeNull();
  });
});
