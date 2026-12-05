/**
 * Tests Mobile Browse View.Test behavior for BoogieBox regressions.
 */

import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import MobileBrowseView, { clearMobileArtistBrowseCache } from './MobileBrowseView';
import type { ClientEntityId } from '../../types';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    artists: vi.fn(),
    artistAlbums: vi.fn(),
    artistSimilar: vi.fn(),
    artistCredits: vi.fn(),
    artistRadio: vi.fn(),
    artistRadioOptions: vi.fn(),
    albumTracks: vi.fn(),
    album: vi.fn(),
    albumVersions: vi.fn(),
    albumVersionsIndex: vi.fn(),
    pinAlbumVersion: vi.fn(),
    unpinAlbumVersion: vi.fn(),
    albumArtUrl: vi.fn((albumId: ClientEntityId, size: number) => `/api/albums/${albumId}/art?size=${size}`),
    artistPhotoUrl: vi.fn((artistId: ClientEntityId, size: number) => `/api/artists/${artistId}/photo?size=${size}`),
    playlists: {
      list: vi.fn(),
      addTrack: vi.fn(),
      create: vi.fn(),
    },
    setTrackRating: vi.fn(),
    favourites: { ids: vi.fn(), list: vi.fn(), add: vi.fn(), remove: vi.fn() },
    radioStations: { list: vi.fn(), streamUrl: vi.fn() },
  },
}));

vi.mock('../../api', () => ({ api: apiMock }));

describe('MobileBrowseView', () => {
  beforeEach(() => {
    clearMobileArtistBrowseCache();
    vi.clearAllMocks();
    apiMock.albumVersionsIndex.mockResolvedValue([]);
    apiMock.albumVersions.mockResolvedValue({ label: null, originalYear: null, pinned: false, versions: [] });
    apiMock.artists.mockResolvedValue([]);
    apiMock.artistAlbums.mockResolvedValue([]);
    apiMock.artistSimilar.mockResolvedValue({ sourceArtistId: '2', artists: [] });
    apiMock.artistCredits.mockResolvedValue({ counts: {}, performed_tracks: 0, tracks: [] });
    apiMock.albumTracks.mockResolvedValue([]);
    apiMock.playlists.list.mockResolvedValue([{ id: '77', name: 'Pocket Mix', track_count: 2, total_duration: 500, created_at: '2026-01-01', updated_at: '2026-01-01', description: null }]);
    apiMock.playlists.addTrack.mockResolvedValue({ ok: true });
    apiMock.playlists.create.mockResolvedValue({ id: '88', name: 'Fresh Playlist', track_count: 0, total_duration: 0, created_at: '2026-01-01', updated_at: '2026-01-01', description: null });
    apiMock.setTrackRating.mockResolvedValue({ ok: true });
    window.localStorage.clear();
    apiMock.artistRadioOptions.mockResolvedValue({
      tags: ['trip-hop'],
      autoMoods: ['melancholic'],
      moods: [{ bucket: 'melancholic', available: true, auto: true }],
      libraryTagProgress: { tagged: 5, candidates: 10 },
    });
  });

  it('renders artists and opens an artist album grid', async () => {
    const onSelectionChange = vi.fn();
    apiMock.artists.mockResolvedValue([{ id: '7', name: 'Neon Skyline', track_count: 14, album_count: 2 }]);

    render(
      <MobileBrowseView
        onPlayTrack={() => {}}
        onAddToQueue={() => {}}
        selection={{ artist: null, album: null, tracks: [] }}
        onSelectionChange={onSelectionChange}
      />,
    );

    fireEvent.click(await screen.findByRole('button', { name: /Neon Skyline/i }));
    expect(screen.getByRole('heading', { name: 'Artists' })).toBeInTheDocument();
    expect(screen.getByLabelText('Artists')).toBeInTheDocument();
    expect(apiMock.artistPhotoUrl).toHaveBeenCalledWith('7', 300);
    expect(onSelectionChange).toHaveBeenCalledWith({
      artist: { id: '7', name: 'Neon Skyline', track_count: 14, album_count: 2 },
      album: null,
      tracks: [],
    });
  });

  it('renders album art for a selected artist', async () => {
    apiMock.artistAlbums.mockResolvedValue([
      { id: '11', title: 'Big Album', artist: 'Artist', album_artist: 'Artist', year: 2020, genre: null, track_count: 12 },
    ]);

    render(
      <MobileBrowseView
        onPlayTrack={() => {}}
        onAddToQueue={() => {}}
        selection={{ artist: { id: '2', name: 'Artist', track_count: 10, album_count: 1 }, album: null, tracks: [] }}
        onSelectionChange={() => {}}
      />,
    );

    expect(await screen.findByRole('button', { name: /Big Album/i })).toBeInTheDocument();
    expect(apiMock.albumArtUrl).toHaveBeenCalledWith('11', 300);
  });

  it('renders owned similar artists and opens the selected artist', async () => {
    const onSelectionChange = vi.fn();
    apiMock.artistSimilar.mockResolvedValue({
      sourceArtistId: '2',
      artists: [{ id: '3', name: 'Kindred Artist', track_count: 8, album_count: 2, score: 1, providers: ['deezer'] }],
    });

    render(
      <MobileBrowseView
        onPlayTrack={() => {}}
        onAddToQueue={() => {}}
        selection={{ artist: { id: '2', name: 'Artist', track_count: 10, album_count: 1 }, album: null, tracks: [] }}
        onSelectionChange={onSelectionChange}
      />,
    );

    expect(await screen.findByRole('heading', { name: 'similar artists' })).toBeInTheDocument();
    expect(apiMock.artistSimilar).toHaveBeenCalledWith('2', 12);
    fireEvent.click(screen.getByRole('button', { name: 'Kindred Artist' }));
    expect(onSelectionChange).toHaveBeenCalledWith({
      artist: expect.objectContaining({ id: '3', name: 'Kindred Artist' }),
      album: null,
      tracks: [],
    });
  });

  it('groups versions on the artist page and shows the label, original year and other versions on the album', async () => {
    apiMock.artistAlbums.mockResolvedValue([
      { id: 'o', title: 'Pleasuredome', artist: 'FGTH', album_artist: 'FGTH', year: 1984, original_year: 1984, genre: null, track_count: 11 },
      { id: 'd', title: 'Pleasuredome (2010 Deluxe)', artist: 'FGTH', album_artist: 'FGTH', year: 2010, original_year: 1984, edition_label: '2010 Deluxe', genre: null, track_count: 28 },
    ]);
    apiMock.albumVersionsIndex.mockResolvedValue([
      { albumId: 'o', group: 'g', label: null, year: 1984, originalYear: 1984, trackCount: 11, plays: 0, pinned: false },
      { albumId: 'd', group: 'g', label: '2010 Deluxe', year: 2010, originalYear: 1984, trackCount: 28, plays: 0, pinned: false },
    ]);
    const artist = { id: '2', name: 'FGTH', track_count: 39, album_count: 2 };
    const { unmount } = render(
      <MobileBrowseView onPlayTrack={() => {}} onAddToQueue={() => {}} selection={{ artist, album: null, tracks: [] }} onSelectionChange={() => {}} />,
    );
    expect(await screen.findByTestId('versions-badge')).toHaveTextContent('2 versions');
    expect(screen.queryByRole('button', { name: /2010 Deluxe/ })).toBeNull();
    unmount();

    apiMock.albumVersions.mockResolvedValue({
      label: '2010 Deluxe', originalYear: 1984, pinned: false,
      versions: [
        { id: 'o', title: 'Pleasuredome', label: null, year: 1984, trackCount: 11, format: 'MP3' },
        { id: 'd', title: 'Pleasuredome (2010 Deluxe)', label: '2010 Deluxe', year: 2010, trackCount: 28, format: 'FLAC' },
      ],
    });
    const onSelectionChange = vi.fn();
    apiMock.album.mockResolvedValue({ id: 'o', title: 'Pleasuredome', artist: 'FGTH', album_artist: 'FGTH', year: 1984, genre: null, track_count: 11 });
    render(
      <MobileBrowseView
        onPlayTrack={() => {}}
        onAddToQueue={() => {}}
        selection={{ artist, album: { id: 'd', title: 'Pleasuredome (2010 Deluxe)', artist: 'FGTH', album_artist: 'FGTH', year: 2010, genre: null, track_count: 28 }, tracks: [] }}
        onSelectionChange={onSelectionChange}
      />,
    );
    expect(await screen.findByTestId('edition-label')).toHaveTextContent('2010 Deluxe');
    expect(screen.getByText(/2010 · originally 1984 • 28 tracks/)).toBeInTheDocument();
    apiMock.pinAlbumVersion.mockResolvedValue({ pinned: true });
    fireEvent.click(screen.getByRole('button', { name: 'Show this version first' }));
    expect(await screen.findByRole('button', { name: 'Stop showing this version first' })).toHaveAttribute('aria-pressed', 'true');
    expect(apiMock.pinAlbumVersion).toHaveBeenCalledWith('d');
    fireEvent.click(screen.getByText('Pleasuredome'));
    await waitFor(() => expect(onSelectionChange).toHaveBeenCalledWith(expect.objectContaining({ album: expect.objectContaining({ id: 'o' }) })));
  });

  it('loads album tracks and opens mobile track actions', async () => {
    const onSelectionChange = vi.fn();
    apiMock.albumTracks.mockResolvedValue([
      { id: '99', file_path: 'x', file_name: 'anthem.mp3', file_size: 1, format: 'MP3', duration: 120, bitrate: 320, sample_rate: 44100, channels: 2, title: 'Anthem', artist: 'Artist', album: 'Big Album', library_name: 'Main', track_number: 1, disc_number: 1, year: 2020, genre: 'Rock', composer: null, comment: null, bpm: null, scanned_at: '2026-01-01', album_id: '11' },
    ]);

    render(
      <MobileBrowseView
        onPlayTrack={() => {}}
        onAddToQueue={() => {}}
        selection={{
          artist: { id: '2', name: 'Artist', track_count: 10, album_count: 1 },
          album: { id: '11', title: 'Big Album', artist: 'Artist', album_artist: 'Artist', year: 2020, genre: null, track_count: 12 },
          tracks: [],
        }}
        onSelectionChange={onSelectionChange}
      />,
    );

    expect(await screen.findByText('Anthem')).toBeInTheDocument();
    await waitFor(() => expect(onSelectionChange).toHaveBeenCalledWith(expect.objectContaining({ tracks: expect.any(Array) })));

    fireEvent.click(screen.getByRole('button', { name: 'More actions for Anthem' }));
    fireEvent.click(await screen.findByRole('button', { name: /Add to Playlist/i }));
    fireEvent.click(await screen.findByRole('button', { name: 'Pocket Mix' }));
    await waitFor(() => expect(apiMock.playlists.addTrack).toHaveBeenCalledWith('77', '99'));
  });

  it('renders unknown metadata, highlights playback, rates tracks, and navigates both back levels', async () => {
    const onSelectionChange = vi.fn();
    const onPlayTrack = vi.fn();
    apiMock.playlists.list.mockRejectedValue(new Error('ignored'));
    const sparseTrack = {
      id: '100', file_path: 'x', file_name: 'unknown.mp3', file_size: 1, format: 'MP3',
      duration: null, bitrate: null, sample_rate: null, channels: null, title: '',
      artist: '', album: '', library_name: 'Main', track_number: null, disc_number: null,
      year: null, genre: null, composer: null, comment: null, bpm: null, scanned_at: '2026-01-01',
      rating: null,
    };
    apiMock.albumTracks.mockResolvedValue([sparseTrack]);
    const artist = { id: '2', name: 'Fallback Artist', track_count: 1, album_count: 1 };
    const album = { id: '11', title: 'Unknown Year Album', artist: null, album_artist: null, year: null, genre: null, track_count: 1 };
    const view = render(
      <MobileBrowseView
        onPlayTrack={onPlayTrack}
        onAddToQueue={vi.fn()}
        selection={{ artist, album, tracks: [] }}
        onSelectionChange={onSelectionChange}
        playbackSnapshot={{ currentTrack: sparseTrack, currentTime: 0, duration: 0, isPlaying: true, volume: 1, muted: false, loading: false, audioError: null } as any}
      />,
    );

    const trackButton = (await screen.findByText('unknown.mp3')).closest('button');
    if (!trackButton) throw new Error('Track play button not found');
    const ratingButton = screen.getByRole('button', { name: 'Set rating to 1 stars' });
    expect(trackButton).not.toContainElement(ratingButton);
    expect(screen.getByLabelText('Album tracks')).toBeInTheDocument();
    expect(screen.getByText('Fallback Artist')).toBeInTheDocument();
    fireEvent.click(trackButton);
    expect(onPlayTrack).toHaveBeenCalled();
    fireEvent.click(ratingButton);
    await waitFor(() => expect(apiMock.setTrackRating).toHaveBeenCalledWith('100', 1));
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(onSelectionChange).toHaveBeenCalledWith(expect.objectContaining({ album: null, tracks: [] }));

    view.rerender(
      <MobileBrowseView
        onPlayTrack={onPlayTrack}
        onAddToQueue={vi.fn()}
        selection={{ artist, album: null, tracks: [] }}
        onSelectionChange={onSelectionChange}
      />,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(onSelectionChange).toHaveBeenCalledWith({ artist: null, album: null, tracks: [] });
  });

  it('shows semantic empty and request-failure feedback', async () => {
    const first = render(
      <MobileBrowseView
        onPlayTrack={vi.fn()}
        onAddToQueue={vi.fn()}
        selection={{ artist: null, album: null, tracks: [] }}
        onSelectionChange={vi.fn()}
      />,
    );
    await waitFor(() => {
      expect(screen.getByRole('status')).toHaveTextContent('No artists are available yet');
    });
    first.unmount();

    apiMock.artists.mockRejectedValueOnce(new Error('offline'));
    render(
      <MobileBrowseView
        onPlayTrack={vi.fn()}
        onAddToQueue={vi.fn()}
        selection={{ artist: null, album: null, tracks: [] }}
        onSelectionChange={vi.fn()}
      />,
    );
    expect(await screen.findByRole('alert')).toHaveTextContent('Artists could not be loaded');
  });

  describe('Artist Radio', () => {
    const artist = { id: '2', name: 'Artist', track_count: 10, album_count: 1 };
    const radioTracks = [
      { id: 't1', title: 'One', artist: 'Artist', radio_reason: { kind: 'seed', label: 'Artist' } },
      { id: 't2', title: 'Two', artist: 'Other', radio_reason: { kind: 'similar', label: 'Artist' } },
    ];
    const response = (over: Record<string, unknown> = {}) => ({
      artist: 'Artist', tags: [], moods: [], mix: { seed: 0.3, similar: 0.45, mood: 0.25 },
      coverage: { tagged: 0, candidates: 2 }, degraded: null, tracks: radioTracks, ...over,
    });
    const renderArtist = (onPlayTrack = vi.fn()) => {
      render(
        <MobileBrowseView
          onPlayTrack={onPlayTrack}
          onAddToQueue={() => {}}
          selection={{ artist, album: null, tracks: [] }}
          onSelectionChange={() => {}}
        />,
      );
      return onPlayTrack;
    };

    it('starts a radio from the artist page and queues it with the radio source', async () => {
      apiMock.artistRadio.mockResolvedValue(response({ degraded: 'Not enough tag data yet.' }));
      const onPlayTrack = renderArtist();

      fireEvent.click(await screen.findByRole('button', { name: /Play Artist Radio/ }));
      await waitFor(() => expect(onPlayTrack).toHaveBeenCalledWith(radioTracks[0], radioTracks, { type: 'radio', id: '2' }));
      expect(apiMock.artistRadio).toHaveBeenCalledWith('2', { limit: 120, focus: 'similar', moods: [], variety: 0.45 });
      expect(await screen.findByTestId('radio-notice')).toHaveTextContent('Not enough tag data yet.');
    });

    it('starts with the options chosen in the bottom sheet', async () => {
      apiMock.artistRadio.mockResolvedValue(response());
      const onPlayTrack = renderArtist();

      fireEvent.click(await screen.findByRole('button', { name: 'Radio options' }));
      const sheet = await screen.findByRole('dialog', { name: /Artist Radio options/ });
      fireEvent.click(screen.getByRole('button', { name: /^Mood$/ }));
      fireEvent.click(screen.getByRole('button', { name: 'Start radio' }));

      await waitFor(() => expect(onPlayTrack).toHaveBeenCalled());
      expect(apiMock.artistRadio).toHaveBeenCalledWith('2', { limit: 120, focus: 'mood', moods: [], variety: 0.45 });
      expect(sheet).not.toBeInTheDocument();
    });

    it('explains an empty radio and a failed request without playing anything', async () => {
      apiMock.artistRadio
        .mockResolvedValueOnce(response({ tracks: [], degraded: 'No tracks found for this artist.' }))
        .mockRejectedValueOnce(new Error('radio offline'))
        .mockRejectedValueOnce('boom');
      const onPlayTrack = renderArtist();
      const start = () => fireEvent.click(screen.getByRole('button', { name: /Play Artist Radio/ }));

      start();
      expect(await screen.findByTestId('radio-notice')).toHaveTextContent('No radio tracks found for "Artist".');
      start();
      await waitFor(() => expect(screen.getByTestId('radio-notice')).toHaveTextContent('radio offline'));
      start();
      await waitFor(() => expect(screen.getByTestId('radio-notice')).toHaveTextContent('Failed to build artist radio.'));
      expect(onPlayTrack).not.toHaveBeenCalled();
    });

    it('does not offer a radio on the artist list', async () => {
      apiMock.artists.mockResolvedValue([{ id: '7', name: 'Neon Skyline', track_count: 14, album_count: 2 }]);
      render(
        <MobileBrowseView onPlayTrack={() => {}} onAddToQueue={() => {}} selection={{ artist: null, album: null, tracks: [] }} onSelectionChange={() => {}} />,
      );
      await screen.findByRole('button', { name: /Neon Skyline/i });
      expect(screen.queryByRole('button', { name: /Play Artist Radio/ })).toBeNull();
    });
  });

  it('switches to Favourites and Radio and hearts the open album', async () => {
    apiMock.favourites.list.mockResolvedValue({ tracks: [], albums: [], artists: [] });
    apiMock.favourites.add.mockResolvedValue({ ok: true });
    const station = { id: 's1', name: 'Jazz FM', streamUrl: 'http://j/s', homepageUrl: null };
    apiMock.radioStations.list.mockResolvedValue([station]);
    const onPlayRadioStation = vi.fn();
    const { rerender } = render(
      <MobileBrowseView
        onPlayTrack={() => {}}
        onAddToQueue={() => {}}
        selection={{ artist: null, album: null, tracks: [] }}
        onSelectionChange={() => {}}
        onPlayRadioStation={onPlayRadioStation}
      />,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Favourites' }));
    expect(await screen.findByRole('heading', { name: 'Favourites' })).toBeInTheDocument();
    expect(await screen.findByText(/Add songs, albums and artists/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Radio' }));
    fireEvent.click(await screen.findByText('Jazz FM'));
    expect(onPlayRadioStation).toHaveBeenCalledWith(station);

    const album = { id: '9', title: 'Night Moves', artist: 'Neon', album_artist: 'Neon', year: 2020, genre: null, track_count: 1 };
    rerender(
      <MobileBrowseView
        onPlayTrack={() => {}}
        onAddToQueue={() => {}}
        selection={{ artist: null, album, tracks: [] }}
        onSelectionChange={() => {}}
      />,
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Add Night Moves to Favourites' }));
    await waitFor(() => expect(apiMock.favourites.add).toHaveBeenCalledWith('album', '9'));
  });
});
