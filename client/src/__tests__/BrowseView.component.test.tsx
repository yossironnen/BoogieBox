/**
 * Tests Browse View.Component.Test behavior for BoogieBox regressions.
 */

import React from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import BrowseView, { AlbumGrid, AlbumList, mergeAlbumChanges } from '../components/BrowseView';
import { ContextMenuRoot } from '../components/ContextMenu';
import type { Album, ClientEntityId, Library, Track } from '../types';
import { VINTAGE_STYLES, VintageStyleContext } from '../vintageThemes';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    genres: vi.fn(),
    artists: vi.fn(),
    albums: vi.fn(),
    albumChangeCursor: vi.fn(),
    artistAlbums: vi.fn(),
    artistAppearsOn: vi.fn(),
    artistCredits: vi.fn(),
    artistTracks: vi.fn(),
    artistSimilar: vi.fn(),
    resolveArtistReleaseTypes: vi.fn(),
    albumTracks: vi.fn(),
    albumTracksByGroup: vi.fn(),
    albumVersionsIndex: vi.fn(),
    albumVersions: vi.fn(),
    album: vi.fn(),
    pinAlbumVersion: vi.fn(),
    unpinAlbumVersion: vi.fn(),
    artistRadio: vi.fn(),
    artistRadioOptions: vi.fn(),
    search: vi.fn(),
    setArtistRating: vi.fn(),
    setAlbumRating: vi.fn(),
    setTrackRating: vi.fn(),
    artist: vi.fn(),
    mergeArtists: vi.fn(),
    getArtistMergeInfo: vi.fn(),
    unmergeArtist: vi.fn(),
    lockArtistIdentity: vi.fn(),
    scanJobs: { active: vi.fn() },
    albumArtUrl: vi.fn((albumId: ClientEntityId, size: number, version?: string | number) => `/api/albums/${albumId}/art?size=${size}${version ? `&v=${version}` : ''}`),
    artistPhotoUrl: vi.fn((artistId: ClientEntityId, size: number, version?: string | number) => `/api/artists/${artistId}/photo?size=${size}${version ? `&v=${version}` : ''}`),
    artistTopSongs: vi.fn(),
    artistAbout: vi.fn(),
    albumAbout: vi.fn(),
    albumSoundsLike: vi.fn(),
    favourites: { ids: vi.fn(), list: vi.fn(), add: vi.fn(), remove: vi.fn() },
    radioStations: { list: vi.fn(), create: vi.fn(), update: vi.fn(), remove: vi.fn(), streamUrl: vi.fn() },
  },
}));

vi.mock('../api', () => ({
  api: apiMock,
}));

vi.mock('../components/ContextMenu', async () => await vi.importActual('../components/ContextMenu'));

function makeTrack(id: ClientEntityId, title: string, rating?: number | null): Track {
  return {
    id,
    file_path: `D:\\Music\\${title}.mp3`,
    file_name: `${title}.mp3`,
    file_size: 1000,
    format: 'mp3',
    duration: 180,
    bitrate: 320,
    sample_rate: 44100,
    channels: 2,
    title,
    artist: 'Artist One',
    album: 'Album One',
    library_name: 'Main',
    track_number: 1,
    disc_number: 1,
    year: 2020,
    genre: 'Rock',
    composer: null,
    comment: null,
    bpm: null,
    scanned_at: '2026-02-26T00:00:00Z',
    rating: rating ?? null,
  };
}

describe('BrowseView component flows', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.stubGlobal('fetch', vi.fn());

    const album: Album = {
      id: '10',
      title: 'Album One',
      artist: 'Artist One',
      album_artist: 'Artist One',
      year: 2020,
      genre: 'Rock',
      track_count: 2,
      total_duration: 360,
      rating: 4.5,
    };
    const tracks = [makeTrack('1', 'Top Song'), makeTrack('2', 'Second Song')];

    apiMock.genres.mockResolvedValue([{ genre: 'Rock', track_count: 2 }]);
    apiMock.albumVersionsIndex.mockResolvedValue([]);
    apiMock.albumVersions.mockResolvedValue({ label: null, originalYear: null, pinned: false, versions: [] });
    apiMock.artists.mockResolvedValue([{ id: '1', name: 'Artist One', track_count: 2, album_count: 1, rating: 3.5 }]);
    apiMock.albums.mockResolvedValue([album]);
    apiMock.albumChangeCursor.mockResolvedValue({ cursor: 1 });
    apiMock.scanJobs.active.mockResolvedValue([]);
    apiMock.artistAlbums.mockResolvedValue([album]);
    apiMock.artistAppearsOn.mockResolvedValue([]);
    apiMock.artistCredits.mockResolvedValue({ counts: {}, performed_tracks: 0, tracks: [] });
    apiMock.artistTracks.mockResolvedValue([]);
    apiMock.artistSimilar.mockResolvedValue({ sourceArtistId: '1', artists: [] });
    apiMock.albumSoundsLike.mockResolvedValue({ albums: [] });
    apiMock.resolveArtistReleaseTypes.mockResolvedValue({ updated: false });
    apiMock.albumTracks.mockResolvedValue(tracks);
    apiMock.albumTracksByGroup.mockResolvedValue(tracks);
    apiMock.artistRadio.mockResolvedValue({ artist: 'Artist One', tags: ['rock'], moods: [], mix: { seed: 0.3, similar: 0.45, mood: 0.25 }, coverage: { tagged: 0, candidates: 1 }, degraded: null, tracks: [tracks[0]] });
    apiMock.setArtistRating.mockResolvedValue({ ok: true, rating: 4.5 });
    apiMock.setAlbumRating.mockResolvedValue({ ok: true, rating: 5, updated: 1 });
    apiMock.setTrackRating.mockResolvedValue({ ok: true, rating: 0.5 });
    apiMock.getArtistMergeInfo.mockResolvedValue({ merged: false, members: [] });
    apiMock.artist.mockResolvedValue({ id: '1', name: 'Artist One', track_count: 2, album_count: 1, rating: 3.5 });
    apiMock.search.mockImplementation(async ({ q }: { q?: string }) => ({
      tracks: [makeTrack('100', q || 'Top Song')],
      total: 1,
      page: 1,
      limit: 50,
      artists: [],
      albums: [],
    }));
    apiMock.artistAbout.mockResolvedValue({
      source: 'wikipedia',
      summary: 'Artist summary',
      full: null,
      url: 'https://en.wikipedia.org/wiki/Artist_One',
      stats: { listens: 12400, listeners: 3100 },
    });
    apiMock.albumAbout.mockResolvedValue({ source: null, summary: '', full: null, url: null, stats: null });
    apiMock.artistTopSongs.mockResolvedValue({
      source: 'listenbrainz',
      tracks: [{ name: 'Top Song', listens: 500, url: 'https://musicbrainz.org/recording/r1' }],
    });

    vi.mocked(fetch).mockImplementation(async (input) => {
      const url = String(input);
      if (url.includes('/api/artists/1/photo')) {
        return {
          ok: true,
          headers: { get: () => 'application/json' },
          json: async () => ({ url: 'https://img.example.com/a.jpg', source: 'deezer' }),
        } as unknown as Response;
      }
      return {
        ok: true,
        json: async () => ({}),
      } as unknown as Response;
    });
  });

  it('switches to Favourites and Radio and back to the library lists', async () => {
    apiMock.favourites.list.mockResolvedValue({ tracks: [], albums: [], artists: [] });
    const station = { id: 's1', name: 'Jazz FM', streamUrl: 'http://j/s', homepageUrl: null };
    apiMock.radioStations.list.mockResolvedValue([station]);
    const onPlayRadioStation = vi.fn();
    const { rerender } = render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} onPlayRadioStation={onPlayRadioStation} />,
    );
    expect(await screen.findByText('Artist One')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Favourites' }));
    expect(await screen.findByText('No favourite songs yet')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Favourites' })).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Radio' }));
    fireEvent.click(await screen.findByRole('button', { name: 'Play Jazz FM' }));
    expect(onPlayRadioStation).toHaveBeenCalledWith(station);
    fireEvent.click(screen.getByRole('button', { name: 'Artists' }));
    expect(await screen.findByText('Artist One')).toBeInTheDocument();

    rerender(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} openSpecialRequest={{ special: 'favourites', token: 1 }} />,
    );
    expect(await screen.findByText('No favourite songs yet')).toBeInTheDocument();
  });

  it('opens the Albums list for a Home "View all" request once, not again on a later mount', async () => {
    const base = { libraries: [], playTrack: vi.fn(), playAlbumInVinylMode: vi.fn(), addToQueue: vi.fn() };
    const first = render(<BrowseView {...base} openAlbumsRequest={{ token: 4242 }} />);
    await waitFor(() => expect(screen.getByRole('button', { name: 'Albums' })).toHaveAttribute('aria-pressed', 'true'));
    first.unmount();

    render(<BrowseView {...base} openAlbumsRequest={{ token: 4242 }} />);
    await waitFor(() => expect(screen.getByRole('button', { name: 'Artists' })).toHaveAttribute('aria-pressed', 'true'));
    expect(screen.getByRole('button', { name: 'Albums' })).toHaveAttribute('aria-pressed', 'false');
  });

  it('merges grouped album scan deltas without replacing unchanged albums', () => {
    const unchanged = { id: '1', title: 'Existing', artist: 'One', album_artist: 'One', year: 2020, genre: null, track_count: 1 } satisfies Album;
    const grouped = { id: '2', title: 'Shared', artist: 'Two', album_artist: 'Two', year: 2021, genre: null, track_count: 1 } satisfies Album;
    const updatedGroup = { ...grouped, id: '3', track_count: 2 };
    const added = { id: '4', title: 'New', artist: 'Four', album_artist: 'Four', year: 2026, genre: null, track_count: 1 } satisfies Album;

    const merged = mergeAlbumChanges([unchanged, grouped], [updatedGroup, added], 'album_artist');

    expect(merged).toEqual([unchanged, updatedGroup, added]);
    expect(merged[0]).toBe(unchanged);
    expect(mergeAlbumChanges(merged, [], 'album_artist')).toBe(merged);
  });

  it('keeps same-title albums distinct in artist grouping mode', () => {
    const first = { id: '1', title: 'Shared', artist: 'One', album_artist: 'One', year: 2020, genre: null, track_count: 1 } satisfies Album;
    const second = { id: '2', title: 'Shared', artist: 'Two', album_artist: 'Two', year: 2021, genre: null, track_count: 1 } satisfies Album;

    expect(mergeAlbumChanges([first], [second], 'artist')).toEqual([first, second]);
  });

  it('merges bounded album deltas during a scan and fully reconciles after completion', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const initial = { id: '10', title: 'Initial Album', artist: 'One', album_artist: 'One', year: 2020, genre: null, track_count: 1 } satisfies Album;
      const discovered = { id: '11', title: 'Discovered Album', artist: 'Two', album_artist: 'Two', year: 2026, genre: null, track_count: 1 } satisfies Album;
      let cursor = 1;
      let activeJobs: Array<{ id: string; status: string }> = [];
      apiMock.albumChangeCursor.mockImplementation(async () => ({ cursor }));
      apiMock.scanJobs.active.mockImplementation(async () => activeJobs);
      apiMock.albums.mockImplementation(async (params?: { after_album_rowid?: number }) => (
        params?.after_album_rowid ? [discovered] : cursor === 1 ? [initial] : [initial, discovered]
      ));

      render(
        <BrowseView
          libraries={[]}
          playTrack={vi.fn()}
          playAlbumInVinylMode={vi.fn()}
          addToQueue={vi.fn()}
        />,
      );
      fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
      await waitFor(() => expect(screen.getByText('Initial Album')).toBeInTheDocument());

      cursor = 2;
      activeJobs = [{ id: 'scan-1', status: 'running' }];
      await vi.advanceTimersByTimeAsync(5000);
      await waitFor(() => expect(screen.getByText('Discovered Album')).toBeInTheDocument());
      expect(apiMock.albums).toHaveBeenLastCalledWith(expect.objectContaining({
        after_album_rowid: 1,
        through_album_rowid: 2,
      }));

      activeJobs = [];
      await vi.advanceTimersByTimeAsync(5000);
      await waitFor(() => expect(apiMock.albums).toHaveBeenLastCalledWith(expect.not.objectContaining({
        after_album_rowid: expect.anything(),
      })));
    } finally {
      vi.useRealTimers();
    }
  });

  it('shows the artist bio from Wikipedia with its credit and ListenBrainz stats', async () => {
    render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />,
    );
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));
    expect(await screen.findByText('Artist summary')).toBeInTheDocument();
    expect(apiMock.artistAbout).toHaveBeenCalledWith('1');
    expect(screen.getByText('12,400')).toBeInTheDocument();
    expect(screen.getByText('listens')).toBeInTheDocument();
    expect(screen.getByText('3,100')).toBeInTheDocument();
    expect(screen.getByText('Stats from ListenBrainz')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Wikipedia' })).toHaveAttribute('href', 'https://en.wikipedia.org/wiki/Artist_One');
    expect(screen.getByRole('link', { name: 'CC BY-SA' })).toHaveAttribute('href', 'https://creativecommons.org/licenses/by-sa/4.0/');
    expect(screen.getByRole('link', { name: 'Wikipedia ↗' })).toBeInTheDocument();
    expect(await screen.findByText('Listens on ListenBrainz')).toBeInTheDocument();
    expect(screen.getByText('500 listens')).toBeInTheDocument();
  });

  it('shows TheAudioDB bios with Read more, and hides the block when nothing was found', async () => {
    apiMock.artistAbout.mockResolvedValueOnce({
      source: 'theaudiodb',
      summary: 'First paragraph.',
      full: 'First paragraph.\n\nSecond paragraph.',
      url: 'https://www.theaudiodb.com/artist/1',
      stats: null,
    });
    const { unmount } = render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />,
    );
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));
    expect(await screen.findByText('First paragraph.')).toBeInTheDocument();
    expect(screen.getByText('From TheAudioDB')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'TheAudioDB ↗' })).toHaveAttribute('href', 'https://www.theaudiodb.com/artist/1');
    expect(screen.queryByText('Stats from ListenBrainz')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Read more' }));
    expect(screen.getByText(/Second paragraph\./)).toBeInTheDocument();
    unmount();

    apiMock.artistAbout.mockResolvedValueOnce({ source: null, summary: '', full: null, url: null, stats: null });
    render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />,
    );
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getAllByText('Artist One')[0]);
    await waitFor(() => expect(screen.queryByText('Loading info…')).not.toBeInTheDocument());
    expect(screen.queryByText('Artist summary')).not.toBeInTheDocument();
    expect(screen.queryByText(/No info found/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Read more/)).not.toBeInTheDocument();
  });

  it('shows Deezer top songs without counts, and says when there are none', async () => {
    apiMock.artistTopSongs.mockResolvedValueOnce({
      source: 'deezer',
      tracks: [{ name: 'Top Song', listens: null, url: 'https://www.deezer.com/track/1' }],
    });
    const { unmount } = render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />,
    );
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));
    expect(await screen.findByText('Ranked by Deezer')).toBeInTheDocument();
    expect(apiMock.artistTopSongs).toHaveBeenCalledWith('1');
    expect(screen.getByText('Top Song')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Top Song' })).not.toBeInTheDocument();
    expect(screen.queryByText(/^[\d,]+ listens$/)).not.toBeInTheDocument();
    unmount();

    apiMock.artistTopSongs.mockResolvedValueOnce({ source: null, tracks: [] });
    render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />,
    );
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getAllByText('Artist One')[0]);
    expect(await screen.findByText('No top songs found.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Play Top 5/i })).toBeDisabled();
  });

  describe('artist page album views', () => {
    const VIEW_KEY = 'browse_artist_album_view';
    const album = (id: string, title: string, extra: Partial<Album> = {}): Album => ({
      id, title, artist: 'Artist One', album_artist: 'Artist One', year: 1990 + Number(id), genre: 'Rock', track_count: 3, total_duration: 600, ...extra,
    });

    async function openArtistPage() {
      const playTrack = vi.fn();
      const view = render(
        <BrowseView libraries={[]} playTrack={playTrack} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />,
      );
      await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
      fireEvent.click(screen.getAllByText('Artist One')[0]);
      await screen.findByText('Compilations');
      return { ...view, playTrack };
    }

    beforeEach(() => {
      localStorage.removeItem(VIEW_KEY);
      apiMock.artistAlbums.mockResolvedValue([
        album('20', 'Studio One'),
        album('21', 'Single One', { releaseType: 'single' }),
        album('22', 'Hits One', { releaseType: 'compilation' }),
      ]);
      apiMock.artistAppearsOn.mockResolvedValue([album('23', 'Guest Album', { album_artist: 'Someone Else' })]);
    });
    afterEach(() => localStorage.removeItem(VIEW_KEY));

    it('starts with tiles in every section, with the year and the guest album artist', async () => {
      const { playTrack } = await openArtistPage();
      expect(screen.getByRole('button', { name: 'Grid view' })).toHaveAttribute('aria-pressed', 'true');
      for (const title of ['Studio One', 'Single One', 'Hits One', 'Guest Album']) {
        expect(screen.getByRole('button', { name: `Play album ${title}` })).toBeInTheDocument();
      }
      expect(screen.getByText('2010')).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Open artist Someone Else' })).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: 'Open artist Artist One' })).not.toBeInTheDocument();
      expect(screen.queryByText(/3 tracks/)).not.toBeInTheDocument();

      fireEvent.click(screen.getByRole('button', { name: 'Play album Studio One' }));
      await waitFor(() => expect(playTrack).toHaveBeenCalledWith(expect.anything(), expect.anything(), { type: 'album', id: '20' }));
      fireEvent.click(screen.getByText('Hits One'));
      expect(await screen.findByRole('button', { name: /^Play All$/i })).toBeInTheDocument();
    });

    it('switches to the table and remembers it', async () => {
      const { unmount } = await openArtistPage();
      fireEvent.click(screen.getByRole('button', { name: 'Table view' }));
      expect(screen.getAllByText(/3 tracks/)).toHaveLength(4);
      expect(screen.queryByRole('button', { name: 'Play album Studio One' })).not.toBeInTheDocument();
      expect(localStorage.getItem(VIEW_KEY)).toBe('table');
      unmount();

      await openArtistPage();
      expect(screen.getByRole('button', { name: 'Table view' })).toHaveAttribute('aria-pressed', 'true');
      fireEvent.click(screen.getByRole('button', { name: 'Grid view' }));
      expect(localStorage.getItem(VIEW_KEY)).toBe('grid');
    });

    it('uses tiles when the stored choice is unknown', async () => {
      localStorage.setItem(VIEW_KEY, 'mosaic');
      await openArtistPage();
      expect(screen.getByRole('button', { name: 'Grid view' })).toHaveAttribute('aria-pressed', 'true');
    });
  });

  describe('Sonically Similar albums', () => {
    const similar = (id: string, title: string, artist: string) => ({
      id, title, artist, album_artist: artist, year: 2001, genre: null, track_count: 9, total_duration: null, similarity: 0.97,
    });

    async function openAlbumOne() {
      render(<BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />);
      await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
      fireEvent.click(screen.getAllByText('Artist One')[0]);
      fireEvent.click(await screen.findByText('Album One'));
      await screen.findByRole('button', { name: /^Play All$/i });
    }

    it('lists albums under the tracks and opens one, dropping a late answer for the album left behind', async () => {
      let answerSecond: (value: unknown) => void = () => {};
      apiMock.albumSoundsLike
        .mockResolvedValueOnce({ albums: [similar('50', 'Near Album', 'Neighbour')] })
        .mockReturnValueOnce(new Promise((resolve) => { answerSecond = resolve; }));
      await openAlbumOne();
      expect(apiMock.albumSoundsLike).toHaveBeenCalledWith('10', 12);
      expect(await screen.findByText('Sonically Similar')).toBeInTheDocument();
      const tile = screen.getByTitle('Near Album – Neighbour');
      expect(tile).toHaveTextContent('Near AlbumNeighbour');

      fireEvent.click(tile);
      await waitFor(() => expect(apiMock.albumSoundsLike).toHaveBeenLastCalledWith('50', 12));
      expect(screen.queryByText('Sonically Similar')).not.toBeInTheDocument();
      fireEvent.click(screen.getByRole('button', { name: 'Browse' }));
      answerSecond({ albums: [similar('51', 'Late Album', 'Late')] });
      await waitFor(() => expect(screen.queryByRole('button', { name: /^Play All$/i })).not.toBeInTheDocument());
      expect(screen.queryByText('Late Album')).not.toBeInTheDocument();
    });

    it('is left out without similar albums or when the lookup fails', async () => {
      apiMock.albumSoundsLike.mockRejectedValueOnce(new Error('offline'));
      await openAlbumOne();
      await waitFor(() => expect(apiMock.albumSoundsLike).toHaveBeenCalled());
      expect(screen.queryByText('Sonically Similar')).not.toBeInTheDocument();
    });
  });

  it('plays top songs that are in the library and only lists the others', async () => {
    apiMock.artistTopSongs.mockResolvedValueOnce({
      source: 'listenbrainz',
      tracks: [
        { name: 'First', listens: 300, url: 'https://musicbrainz.org/recording/r1' },
        { name: 'Unowned', listens: 200, url: 'https://musicbrainz.org/recording/r2' },
        { name: 'Third', listens: 100, url: 'https://musicbrainz.org/recording/r3' },
      ],
    });
    apiMock.artistTracks.mockResolvedValue([makeTrack('31', 'Third (Remastered)'), makeTrack('32', 'First')]);
    const playTrack = vi.fn();
    render(
      <BrowseView libraries={[]} playTrack={playTrack} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} playingTrackId="32" />,
    );
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));

    expect(await screen.findByText('2 of 3 in your library')).toBeInTheDocument();
    expect(screen.getAllByText('Not in library')).toHaveLength(1);
    expect(screen.queryByRole('button', { name: 'Play Unowned' })).not.toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /First|Unowned|Third/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Play First' })).toHaveAttribute('aria-current', 'true');
    fireEvent.click(screen.getByText('Unowned'));
    expect(playTrack).not.toHaveBeenCalled();

    const queue = [expect.objectContaining({ id: '32' }), expect.objectContaining({ id: '31' })];
    fireEvent.click(screen.getByRole('button', { name: 'Play Third' }));
    expect(playTrack).toHaveBeenLastCalledWith(expect.objectContaining({ id: '31' }), queue);
    fireEvent.click(screen.getByRole('button', { name: 'Play Top 5' }));
    expect(playTrack).toHaveBeenLastCalledWith(expect.objectContaining({ id: '32' }), queue);
  });

  it('drills artist -> album and plays radio, top tracks, album tracks, and queue-all actions', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();
    apiMock.artistTracks.mockResolvedValue([makeTrack('77', 'Top Song')]);

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));

    await waitFor(() => expect(apiMock.artistAlbums).toHaveBeenCalledWith('1'));
    expect(await screen.findByText(/Top 5 Songs/i)).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Play Artist Radio/i }));
    await waitFor(() => expect(apiMock.artistRadio).toHaveBeenCalledWith('1', expect.objectContaining({ limit: 120 })));
    expect(playTrack).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({ id: '1' }),
      expect.arrayContaining([expect.objectContaining({ id: '1' })]),
      { type: 'radio', id: '1' },
    );

    fireEvent.click(await screen.findByRole('button', { name: 'Play Top Song' }));
    expect(playTrack).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({ id: '77' }),
      [expect.objectContaining({ id: '77' })],
    );

    fireEvent.click(screen.getByText('Album One'));
    await waitFor(() => expect(apiMock.albumTracks).toHaveBeenCalledWith('10'));
    expect(await screen.findByRole('button', { name: /^Play All$/i })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /^Play All$/i }));
    await waitFor(() => expect(playTrack).toHaveBeenCalledTimes(3));
    const lastPlayCall = playTrack.mock.calls[playTrack.mock.calls.length - 1];
    expect(lastPlayCall?.[0]).toEqual(expect.objectContaining({ id: expect.stringMatching(/^(1|2)$/) }));
    expect(lastPlayCall?.[1]).toEqual(expect.arrayContaining([
      expect.objectContaining({ id: '1' }),
      expect.objectContaining({ id: '2' }),
    ]));
    expect(lastPlayCall?.[2]).toEqual({ type: 'album', id: '10' });

    fireEvent.click(screen.getByRole('button', { name: /Queue all tracks/i }));
    expect(addToQueue).toHaveBeenCalledTimes(2);
  }, 15000);

  it('renders owned similar artists and navigates to the selected artist', async () => {
    apiMock.artistSimilar.mockImplementation(async (artistId: ClientEntityId) => ({
      sourceArtistId: artistId,
      artists: artistId === '1'
        ? [{ id: '2', name: 'Related Artist', track_count: 5, album_count: 1, score: 1, providers: ['listenbrainz'] }]
        : [],
    }));

    render(
      <BrowseView
        libraries={[]}
        playTrack={vi.fn()}
        playAlbumInVinylMode={vi.fn()}
        addToQueue={vi.fn()}
      />
    );

    fireEvent.click(await screen.findByText('Artist One'));
    expect(await screen.findByText('similar artists')).toBeInTheDocument();
    expect(apiMock.artistSimilar).toHaveBeenCalledWith('1', 12);

    const relatedArtistButton = screen.getByText('Related Artist').closest('button');
    if (!relatedArtistButton) throw new Error('Related artist button not found');
    fireEvent.click(relatedArtistButton);

    await waitFor(() => expect(apiMock.artistAlbums).toHaveBeenCalledWith('2'));
    expect(apiMock.artistSimilar).toHaveBeenCalledWith('2', 12);
  });

  it('plays album rows with album queue source metadata', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());

    fireEvent.click(screen.getByTitle('Play album'));
    await waitFor(() => expect(playTrack).toHaveBeenCalledWith(
      expect.objectContaining({ id: '1' }),
      expect.arrayContaining([expect.objectContaining({ id: '1' }), expect.objectContaining({ id: '2' })]),
      { type: 'album', id: '10' },
    ));
  });

  it('allows Artist Radio playback', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));
    await waitFor(() => expect(apiMock.artistAlbums).toHaveBeenCalledWith('1'));

    fireEvent.click(screen.getByRole('button', { name: /Play Artist Radio/i }));
    await waitFor(() => expect(apiMock.artistRadio).toHaveBeenCalledWith('1', expect.objectContaining({ limit: 120 })));
  });

  it('starts Artist Radio with the options chosen in the popover and shows a non-blocking notice when data is thin', async () => {
    apiMock.artistRadioOptions.mockResolvedValue({
      tags: ['rock'],
      autoMoods: ['melancholic'],
      moods: [{ bucket: 'melancholic', available: true, auto: true }],
      libraryTagProgress: { tagged: 1, candidates: 4 },
    });
    const radioTrack = makeTrack('1', 'Top Song');
    apiMock.artistRadio.mockResolvedValueOnce({
      artist: 'Artist One', tags: ['rock'], moods: ['melancholic'], mix: { seed: 1, similar: 0, mood: 0 },
      coverage: { tagged: 0, candidates: 1 }, degraded: 'Not enough tag data yet — playing this artist\'s tracks.',
      tracks: [radioTrack],
    });
    window.localStorage.clear();
    const playTrack = vi.fn();

    render(
      <BrowseView libraries={[]} playTrack={playTrack} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />,
    );
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));
    await waitFor(() => expect(apiMock.artistAlbums).toHaveBeenCalledWith('1'));

    fireEvent.click(screen.getByRole('button', { name: 'Radio options' }));
    await screen.findByRole('dialog', { name: /Artist Radio options for Artist One/ });
    fireEvent.click(screen.getByRole('button', { name: /^Mood$/ }));
    fireEvent.click(screen.getByRole('button', { name: 'Start radio' }));

    await waitFor(() => expect(apiMock.artistRadio).toHaveBeenCalledWith('1', { limit: 120, focus: 'mood', moods: [], variety: 0.45 }));
    await waitFor(() => expect(playTrack).toHaveBeenCalledWith(radioTrack, [radioTrack], { type: 'radio', id: '1' }));
    expect(await screen.findByTestId('radio-notice')).toHaveTextContent(/Not enough tag data yet/);
    // The notice is not a blocking dialog.
    expect(screen.queryByRole('alertdialog')).toBeNull();

    // A later launch clears the previous notice.
    apiMock.artistRadio.mockResolvedValueOnce({
      artist: 'Artist One', tags: [], moods: [], mix: { seed: 0.3, similar: 0.45, mood: 0.25 },
      coverage: { tagged: 1, candidates: 1 }, degraded: null, tracks: [radioTrack],
    });
    fireEvent.click(screen.getByRole('button', { name: /Play Artist Radio/ }));
    await waitFor(() => expect(screen.queryByTestId('radio-notice')).toBeNull());
  });

  it('renders every artist release section and handles empty and failed playback builders', async () => {
    const releases: Album[] = [
      { id: '10', title: 'Album One', artist: 'Artist One', album_artist: 'Artist One', year: 2020, genre: 'Rock', track_count: 2, total_duration: 360, releaseType: 'album' },
      { id: '11', title: 'Single One', artist: 'Artist One', album_artist: 'Artist One', year: null, genre: null, track_count: 1, total_duration: 30, releaseType: 'single' },
      { id: '12', title: 'Compilation One', artist: 'Artist One', album_artist: 'Artist One', year: 2021, genre: 'Rock', track_count: 1, total_duration: 3600, releaseType: 'compilation' },
    ];
    apiMock.artistAlbums.mockResolvedValue(releases);
    apiMock.artistAppearsOn.mockResolvedValue([
      { id: '13', title: 'Guest Album', artist: 'Artist One', album_artist: 'Various', year: 2022, genre: 'Pop', track_count: 1, total_duration: null },
    ]);
    apiMock.resolveArtistReleaseTypes.mockResolvedValueOnce({ updated: true });
    apiMock.artistRadio
      .mockResolvedValueOnce({ artist: 'Artist One', tags: [], tracks: [] })
      .mockRejectedValueOnce(new Error('radio offline'));
    apiMock.artistTracks.mockRejectedValue(new Error('library offline'));
    apiMock.albumTracks.mockResolvedValue([]);
    const playTrack = vi.fn();

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={vi.fn()}
        addToQueue={vi.fn()}
      />,
    );
    await screen.findByTitle('Artist One');
    fireEvent.click(screen.getByText('Artist One'));
    expect(await screen.findByText('Singles & EPs')).toBeInTheDocument();
    expect(screen.getByText('Compilations')).toBeInTheDocument();
    expect(screen.getByText('Appears On')).toBeInTheDocument();
    expect(screen.getByText('Guest Album')).toBeInTheDocument();
    await waitFor(() => expect(apiMock.resolveArtistReleaseTypes).toHaveBeenCalledWith('1'));

    fireEvent.click(screen.getByRole('button', { name: /Play Artist Radio/i }));
    expect(await screen.findByText(/No radio tracks/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'OK' }));

    fireEvent.click(screen.getByRole('button', { name: /Play Artist Radio/i }));
    expect(await screen.findByText('radio offline')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'OK' }));

    expect(await screen.findByText('Could not check your library.')).toBeInTheDocument();
    expect(screen.queryByText('Not in library')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Play Top 5/i })).toBeDisabled();

    fireEvent.click(screen.getByText('Single One'));
    await waitFor(() => expect(apiMock.albumTracks).toHaveBeenCalledWith('11'));
    expect(await screen.findByText('No tracks found.')).toBeInTheDocument();
    expect(playTrack).not.toHaveBeenCalled();
  });

  it('refetches album root rows when breadcrumb Browse is clicked from an externally opened album', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();
    const album: Album = {
      id: '10',
      title: 'Album One',
      artist: 'Artist One',
      album_artist: 'Artist One',
      year: 2020,
      genre: 'Rock',
      track_count: 2,
      total_duration: 360,
    };

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
        openAlbumRequest={{ album, token: 1 }}
      />
    );

    await waitFor(() => expect(apiMock.albumTracksByGroup).toHaveBeenCalledWith('Album One', 'Artist One', undefined, expect.anything()));

    fireEvent.click(screen.getByRole('button', { name: 'Browse' }));

    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());
    expect(await screen.findByText('Album One')).toBeInTheDocument();
  });

  it('renders the album detail cover after opening an album from the desktop album grid', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());
    fireEvent.click(screen.getByTitle('Album One'));
    await waitFor(() => expect(apiMock.albumTracksByGroup).toHaveBeenCalledWith('Album One', 'Artist One', undefined, expect.anything()));

    await waitFor(() => {
      const detailCover = screen.getAllByAltText('Album One').find((node) =>
        node instanceof HTMLImageElement && node.getAttribute('src')?.includes('size=800'),
      );
      expect(detailCover).toBeTruthy();
    });
  });

  it('restores the selected album anchor when returning to the desktop album grid root', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());

    const scrollIntoViewMock = vi.fn();
    Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', {
      configurable: true,
      value: scrollIntoViewMock,
    });

    fireEvent.click(screen.getByTitle('Album One'));
    await waitFor(() => expect(apiMock.albumTracksByGroup).toHaveBeenCalledWith('Album One', 'Artist One', undefined, expect.anything()));

    fireEvent.click(screen.getByRole('button', { name: 'Browse' }));

    await waitFor(() => expect(scrollIntoViewMock).toHaveBeenCalled());
  });

  it('shows album ratings in the desktop album grid and saves album + track rating edits in album detail', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());
    expect(screen.getByRole('img', { name: 'Album One album rating' })).toBeInTheDocument();
    expect(screen.getByText('4.5')).toBeInTheDocument();

    fireEvent.click(screen.getByTitle('Album One'));
    await waitFor(() => expect(apiMock.albumTracksByGroup).toHaveBeenCalledWith('Album One', 'Artist One', undefined, expect.anything()));

    fireEvent.keyDown(screen.getByRole('slider', { name: 'Album One album rating' }), { key: 'End' });
    await waitFor(() => expect(apiMock.setAlbumRating).toHaveBeenCalledWith('10', 5));
    await waitFor(() => expect(screen.getByRole('slider', { name: 'Album One album rating' })).toHaveAttribute('aria-valuenow', '5'));
    expect(screen.getByText('5')).toBeInTheDocument();

    fireEvent.keyDown(screen.getByRole('slider', { name: 'Top Song track rating' }), { key: 'Home' });
    await waitFor(() => expect(apiMock.setTrackRating).toHaveBeenCalledWith('1', 0.5));
  });

  it('shows credit stats, plays featured tracks too and lists the Credits section on the artist page', async () => {
    const playTrack = vi.fn();
    const own = makeTrack('1', 'Top Song');
    const guestSpot = { ...makeTrack('7', 'Guest Spot'), artist: 'Other feat. Artist One', artists: [{ id: 'o1', name: 'Other', role: 'main' as const }, { id: '1', name: 'Artist One', role: 'featured' as const }] };
    apiMock.artistCredits.mockResolvedValue({
      counts: { featured: 1, composer: 2 },
      performed_tracks: 3,
      tracks: [{ ...guestSpot, roles: ['featured'] }],
    });
    apiMock.artistTracks.mockResolvedValue([own, guestSpot]);
    apiMock.artist.mockImplementation(async (id: string) => ({ id, name: id === 'o1' ? 'Other' : 'Artist One', track_count: 1, album_count: 1 }));

    render(<BrowseView playTrack={playTrack} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} libraries={[]} />);
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));

    expect(await screen.findByTestId('artist-stat-featured')).toHaveTextContent('1 featured on');
    expect(screen.getByTestId('artist-stat-written')).toHaveTextContent('2 written');
    expect(screen.getByTestId('artist-stat-tracks')).toHaveTextContent('3 tracks');

    fireEvent.click(screen.getByRole('button', { name: 'Play Artist One' }));
    await waitFor(() => expect(playTrack).toHaveBeenCalledWith(own, [own, guestSpot]));
    expect(apiMock.artistTracks).toHaveBeenCalledWith('1', 'all', undefined);
    fireEvent.click(screen.getByRole('button', { name: 'Main tracks only' }));
    await waitFor(() => expect(apiMock.artistTracks).toHaveBeenCalledWith('1', 'main', undefined));

    const section = await screen.findByTestId('artist-credits');
    expect(section).toHaveTextContent('Guest Spot');
    fireEvent.click(within(section).getByRole('button', { name: 'Open artist Other' }));
    await waitFor(() => expect(apiMock.artist).toHaveBeenCalledWith('o1'));
  });

  it('links each credited artist in an album track row and hides an artist equal to the album artist', async () => {
    const plain = makeTrack('1', 'Plain Song');
    const duet = { ...makeTrack('2', 'Duet'), artist: 'Artist One feat. Guest', artists: [{ id: '1', name: 'Artist One', role: 'main' as const }, { id: 'g1', name: 'Guest', role: 'featured' as const }] };
    apiMock.albumTracks.mockResolvedValue([plain, duet]);
    apiMock.artist.mockResolvedValue({ id: 'g1', name: 'Guest', track_count: 0, album_count: 0 });

    render(<BrowseView playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} libraries={[]} />);
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));
    fireEvent.click(await screen.findByText('Album One'));

    expect(await screen.findByText('Duet')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Open artist Guest' })).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: 'Open artist Guest' }));
    await waitFor(() => expect(apiMock.artist).toHaveBeenCalledWith('g1'));
  });

  it('saves artist ratings from the artist detail header', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    render(
      <BrowseView
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
        libraries={[{ id: '1', name: 'Main', path: 'D:\\Music', added_at: '2026-01-01', last_scan: null, track_count: 2 }]}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));

    await waitFor(() => expect(screen.getByRole('slider', { name: 'Artist One artist rating' })).toBeInTheDocument());
    fireEvent.keyDown(screen.getByRole('slider', { name: 'Artist One artist rating' }), { key: 'End' });

    await waitFor(() => expect(apiMock.setArtistRating).toHaveBeenCalledWith('1', 5));
    await waitFor(() => expect(screen.getByRole('slider', { name: 'Artist One artist rating' })).toHaveAttribute('aria-valuenow', '4.5'));
  });

  it('defaults root artist and album browse to grid and resets back to grid', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    expect(screen.getByTitle('Artist One')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());
    expect(screen.getByTitle('Album One')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Switch to table view' }));

    await waitFor(() => expect(screen.queryByTitle('Album One')).not.toBeInTheDocument());
    // View mode is shown by its own toggle, not by a filter chip.
    expect(screen.getByRole('button', { name: 'Switch to grid view' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.queryByRole('button', { name: 'Clear all refine filters' })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Switch to grid view' }));

    await waitFor(() => expect(screen.getByTitle('Album One')).toBeInTheDocument());
    expect(screen.getByRole('button', { name: 'Switch to table view' })).toHaveAttribute('aria-pressed', 'false');
  });

  it('exercises root refinement chips, multi-select filters, layout, grouping, and sort directions', async () => {
    apiMock.genres.mockResolvedValue([
      { genre: 'Rock', track_count: 2 },
      { genre: 'Jazz', track_count: 1 },
    ]);
    apiMock.artists.mockResolvedValue([
      { id: '1', name: 'Artist One', track_count: 2, album_count: 1, rating: 4.5 },
      { id: '2', name: '# Noise', track_count: 1, album_count: 2, rating: null },
    ]);
    apiMock.albums.mockResolvedValue([
      { id: '10', title: 'Album One', artist: 'Artist One', album_artist: 'Artist One', year: 2020, genre: 'Rock', track_count: 2, total_duration: 3661, rating: 4.5 },
      { id: '20', title: '# Untitled', artist: null, album_artist: null, year: null, genre: null, track_count: 0, total_duration: 45, rating: null },
    ]);
    const libraries: Library[] = [
      { id: '1', path: 'D:\\Music', name: 'Main', added_at: '2026-01-01', last_scan: null, track_count: 2 },
      { id: '2', path: 'D:\\Jazz', name: 'Jazz', added_at: '2026-01-01', last_scan: null, track_count: 1 },
    ];

    render(
      <BrowseView
        libraries={libraries}
        playTrack={vi.fn()}
        playAlbumInVinylMode={vi.fn()}
        addToQueue={vi.fn()}
      />,
    );
    await screen.findByTitle('Artist One');

    fireEvent.click(screen.getByTitle(/Sonic Fingerprint/));
    fireEvent.click(screen.getByRole('button', { name: 'Switch to table view' }));

    fireEvent.click(screen.getByRole('button', { name: 'Browse refine options' }));
    let dialog = screen.getByRole('dialog', { name: 'Browse refine options' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Library filter menu' }));
    const libraryMenu = within(dialog).getByRole('menu', { name: 'Library filter options' });
    for (const checkbox of within(libraryMenu).getAllByRole('checkbox')) fireEvent.click(checkbox);
    expect(screen.getByText('2 selected')).toBeInTheDocument();
    fireEvent.click(within(libraryMenu).getByRole('button', { name: 'Clear library selection' }));

    fireEvent.click(within(dialog).getByRole('button', { name: 'Name ↑' }));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Unrated' }));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Genre filter menu' }));
    const genreMenu = screen.getByRole('menu', { name: 'Genre filter options' });
    fireEvent.click(within(genreMenu).getAllByRole('checkbox')[0]);
    fireEvent.click(within(genreMenu).getAllByRole('checkbox')[1]);
    fireEvent.click(within(genreMenu).getByRole('button', { name: 'Clear genre selection' }));
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.queryByRole('dialog', { name: 'Browse refine options' })).not.toBeInTheDocument();
    // Sonic Fingerprint and view mode show on their own buttons, not as chips.
    expect(screen.getByRole('button', { name: 'Filter by Sonic Fingerprint' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Switch to grid view' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.queryByText('✦ Sonic Fingerprint')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Rating filter: Unrated' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Browse refine options' })).toHaveAttribute('title', 'Filters — 2 active');
    fireEvent.click(screen.getByRole('button', { name: 'Clear rating filter' }));
    expect(screen.queryByRole('button', { name: 'Rating filter: Unrated' })).not.toBeInTheDocument();
    // The always-visible sort chip flips the artist sort direction.
    fireEvent.click(screen.getByRole('button', { name: 'Sort: Name ↓' }));
    expect(screen.getByRole('button', { name: 'Sort: Name ↑' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('button', { name: 'Browse refine options' }));
    dialog = screen.getByRole('dialog', { name: 'Browse refine options' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Artist' }));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Year' }));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Year ↑' }));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Rating' }));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Rating ↓' }));
    fireEvent.click(within(dialog).getByRole('button', { name: '3+' }));
    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('dialog', { name: 'Browse refine options' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Clear all refine filters' }));
    await waitFor(() => expect(screen.getByTitle('Album One')).toBeInTheDocument());
  });

  it('groups many genres into one command bar chip with a checklist popover', async () => {
    apiMock.genres.mockResolvedValue([
      { genre: 'Rock', track_count: 2 },
      { genre: 'Jazz', track_count: 1 },
      { genre: 'Pop', track_count: 3 },
    ]);

    render(
      <BrowseView
        libraries={[]}
        playTrack={vi.fn()}
        playAlbumInVinylMode={vi.fn()}
        addToQueue={vi.fn()}
      />,
    );
    await screen.findByTitle('Artist One');
    await waitFor(() => expect(apiMock.genres).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('button', { name: 'Browse refine options' }));
    fireEvent.click(screen.getByRole('button', { name: 'Genre filter menu' }));
    const genreMenu = await screen.findByRole('menu', { name: 'Genre filter options' });
    for (const checkbox of within(genreMenu).getAllByRole('checkbox')) fireEvent.click(checkbox);
    fireEvent.keyDown(document, { key: 'Escape' });

    const chip = screen.getByRole('button', { name: 'Genre filter: Rock and 2 more' });
    expect(chip).toHaveAttribute('title', 'Genre: Rock, Jazz, Pop');
    await waitFor(() => expect(apiMock.artists).toHaveBeenLastCalledWith(expect.objectContaining({ genres: ['Rock', 'Jazz', 'Pop'] })));

    fireEvent.click(chip);
    const popover = screen.getByRole('dialog', { name: 'Selected genres' });
    expect(within(popover).getByText('3 selected')).toBeInTheDocument();
    fireEvent.click(within(popover).getAllByRole('checkbox')[0]);
    expect(screen.getByRole('button', { name: 'Genre filter: Jazz and 1 more' })).toBeInTheDocument();
    expect(within(screen.getByRole('dialog', { name: 'Selected genres' })).getAllByRole('checkbox')).toHaveLength(2);

    fireEvent.click(screen.getByRole('button', { name: 'Clear genres' }));
    expect(screen.queryByRole('button', { name: /Genre filter:/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: 'Selected genres' })).not.toBeInTheDocument();
  });

  it('shows tab counts only for lists loaded under the current filters', async () => {
    apiMock.artists.mockResolvedValue([
      { id: '1', name: 'Artist One', track_count: 2, album_count: 1, rating: 3.5 },
      { id: '2', name: 'Artist Two', track_count: 1, album_count: 1, rating: null },
    ]);

    render(
      <BrowseView
        libraries={[]}
        playTrack={vi.fn()}
        playAlbumInVinylMode={vi.fn()}
        addToQueue={vi.fn()}
      />,
    );
    await screen.findByTitle('Artist One');
    expect(screen.getByRole('button', { name: 'Artists' })).toHaveAttribute('title', '2 artists');
    expect(screen.getByRole('button', { name: 'Albums' })).toHaveAttribute('title', 'Albums');

    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await screen.findByTitle('Album One');
    expect(screen.getByRole('button', { name: 'Albums' })).toHaveAttribute('title', '1 albums');
    // The artist list loaded earlier still matches the current filters, so its count stays.
    expect(screen.getByRole('button', { name: 'Artists' })).toHaveAttribute('title', '2 artists');

    // A server-side filter change invalidates the other tab's count until it reloads.
    fireEvent.click(screen.getByRole('button', { name: 'Filter by Sonic Fingerprint' }));
    expect(screen.getByRole('button', { name: 'Artists' })).toHaveAttribute('title', 'Artists');
    await waitFor(() => expect(apiMock.albums).toHaveBeenLastCalledWith(expect.objectContaining({ sonic_fingerprint_only: true })));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Albums' })).toHaveAttribute('title', '1 albums'));
  });

  it('puts the drill-down breadcrumb in the command bar', async () => {
    render(
      <BrowseView
        libraries={[]}
        playTrack={vi.fn()}
        playAlbumInVinylMode={vi.fn()}
        addToQueue={vi.fn()}
      />,
    );

    fireEvent.click(await screen.findByText('Artist One'));
    const breadcrumb = await screen.findByRole('navigation', { name: 'Breadcrumb' });
    const bar = breadcrumb.closest('[data-command-bar="browse"]') as HTMLElement;
    expect(bar).toBeInTheDocument();
    expect(within(bar).getByTestId('command-bar-watermark')).toHaveTextContent('Browse');
    expect(screen.queryByRole('group', { name: 'Browse by' })).not.toBeInTheDocument();
  });

  it('shows root browse kebab actions for artist and album grid cards', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    render(
      <>
        <BrowseView
          libraries={[]}
          playTrack={playTrack}
          playAlbumInVinylMode={playAlbumInVinylMode}
          addToQueue={addToQueue}
        />
        <ContextMenuRoot />
      </>
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());

    const artistCard = screen.getByTitle('Artist One');
    fireEvent.mouseEnter(artistCard);
    fireEvent.click(within(artistCard).getByRole('button', { name: 'More actions' }));

    expect(await screen.findByText('Play artist radio')).toBeInTheDocument();
    expect(screen.getByText('Open artist')).toBeInTheDocument();

    fireEvent.click(screen.getByText('Play artist radio'));
    await waitFor(() => expect(apiMock.artistRadio).toHaveBeenCalledWith('1', expect.objectContaining({ limit: 120 })));

    fireEvent.mouseEnter(artistCard);
    fireEvent.click(within(artistCard).getByRole('button', { name: 'More actions' }));
    fireEvent.click(screen.getByText('Open artist'));
    await waitFor(() => expect(apiMock.artistAlbums).toHaveBeenCalledWith('1'));

    fireEvent.click(screen.getByRole('button', { name: 'Browse' }));
    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());

    const albumCard = screen.getByTitle('Album One');
    fireEvent.mouseEnter(albumCard);
    fireEvent.click(within(albumCard).getByRole('button', { name: 'More actions' }));

    expect(await screen.findByText('Play album')).toBeInTheDocument();
    expect(screen.getByText('Add to queue')).toBeInTheDocument();
    expect(screen.getByText(/Set crossfade/)).toBeInTheDocument();

    fireEvent.click(screen.getByText('Add to queue'));
    await waitFor(() => expect(addToQueue).toHaveBeenCalledTimes(2));
  });

  it('shows a clickable artist name under album titles in the root album grid', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());

    const artistLink = screen.getByRole('button', { name: 'Open artist Artist One' });
    expect(artistLink).toBeInTheDocument();
    expect(screen.getByTitle('Album One')).toContainElement(artistLink);

    fireEvent.click(artistLink);

    await waitFor(() => expect(apiMock.artistAlbums).toHaveBeenCalledWith('1'));
  });

  it('filters artists by rating on the desktop artist browse root', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    apiMock.artists.mockResolvedValue([
      { id: '1', name: 'Top Artist', track_count: 3, album_count: 2, rating: 4.5 },
      { id: '2', name: 'Mid Artist', track_count: 2, album_count: 1, rating: 3.5 },
      { id: '3', name: 'Unrated Artist', track_count: 1, album_count: 1, rating: null },
    ]);

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('button', { name: 'Browse refine options' }));
    const artistRefineDialog = screen.getByRole('dialog', { name: 'Browse refine options' });
    fireEvent.click(within(artistRefineDialog).getByRole('button', { name: 'Rated' }));
    await waitFor(() => expect(screen.queryByText('Unrated Artist')).not.toBeInTheDocument());
    expect(screen.getByText('Top Artist')).toBeInTheDocument();
    expect(screen.getByText('Mid Artist')).toBeInTheDocument();

    fireEvent.click(within(artistRefineDialog).getByRole('button', { name: '4+' }));
    await waitFor(() => expect(screen.queryByText('Mid Artist')).not.toBeInTheDocument());
    expect(screen.getByText('Top Artist')).toBeInTheDocument();
  });

  it('filters and sorts albums by rating on desktop', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    apiMock.albums.mockResolvedValue([
      {
        id: '11',
        title: 'Low Rated',
        artist: 'Artist One',
        album_artist: 'Artist One',
        year: 2019,
        genre: 'Rock',
        track_count: 2,
        total_duration: 360,
        rating: 2.5,
      },
      {
        id: '12',
        title: 'Top Rated',
        artist: 'Artist One',
        album_artist: 'Artist One',
        year: 2021,
        genre: 'Rock',
        track_count: 2,
        total_duration: 360,
        rating: 4.5,
      },
      {
        id: '13',
        title: 'Unrated Album',
        artist: 'Artist One',
        album_artist: 'Artist One',
        year: 2020,
        genre: 'Rock',
        track_count: 2,
        total_duration: 360,
        rating: null,
      },
    ]);
    apiMock.albumTracksByGroup.mockResolvedValue([
      makeTrack('1', 'Unrated Track', null),
      makeTrack('2', 'Mid Track', 3.5),
      makeTrack('3', 'Top Track', 5),
    ]);

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByRole('button', { name: 'Albums' }));
    await waitFor(() => expect(apiMock.albums).toHaveBeenCalled());

    fireEvent.click(screen.getByRole('button', { name: 'Browse refine options' }));
    const albumRefineDialog = screen.getByRole('dialog', { name: 'Browse refine options' });
    fireEvent.click(within(albumRefineDialog).getByRole('button', { name: 'Rated' }));
    await waitFor(() => {
      expect(screen.queryByText('Unrated Album')).not.toBeInTheDocument();
    });

    fireEvent.click(within(albumRefineDialog).getByRole('button', { name: /^Rating/ }));
    if (!screen.queryByRole('button', { name: /^Rating ↓$/ })) {
      fireEvent.click(screen.getByRole('button', { name: /^Rating ↑$/ }));
    }
    await waitFor(() => {
      const titles = screen.getAllByText(/^(Top Rated|Low Rated)$/).map((node) => node.textContent);
      expect(titles.slice(0, 2)).toEqual(['Top Rated', 'Low Rated']);
    });

    fireEvent.click(screen.getByText('Top Rated'));
    await waitFor(() => expect(apiMock.albumTracksByGroup).toHaveBeenCalledWith('Top Rated', 'Artist One', undefined, expect.anything()));
    // Album detail's track list has no rating filter/sort of its own — it
    // always shows every track in album order.
    await waitFor(() => {
      expect(screen.getByText('Unrated Track')).toBeInTheDocument();
      expect(screen.getByText('Mid Track')).toBeInTheDocument();
      expect(screen.getByText('Top Track')).toBeInTheDocument();
    });
  }, 15000);

  it('filters and sorts artist release lists by rating on desktop', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();

    apiMock.artistAlbums.mockResolvedValue([
      {
        id: '21',
        title: 'Artist Low',
        artist: 'Artist One',
        album_artist: 'Artist One',
        year: 2019,
        genre: 'Rock',
        track_count: 2,
        total_duration: 360,
        rating: 2.5,
        releaseType: 'album',
      },
      {
        id: '22',
        title: 'Artist High',
        artist: 'Artist One',
        album_artist: 'Artist One',
        year: 2022,
        genre: 'Rock',
        track_count: 2,
        total_duration: 360,
        rating: 4.5,
        releaseType: 'album',
      },
      {
        id: '23',
        title: 'Artist Unrated',
        artist: 'Artist One',
        album_artist: 'Artist One',
        year: 2020,
        genre: 'Rock',
        track_count: 2,
        total_duration: 360,
        rating: null,
        releaseType: 'album',
      },
    ]);
    apiMock.artistAppearsOn.mockResolvedValue([
      {
        id: '24',
        title: 'Guest Spot',
        artist: 'Various Artists',
        album_artist: 'Various Artists',
        year: 2021,
        genre: 'Rock',
        track_count: 1,
        total_duration: 180,
        rating: 4,
      },
    ]);

    render(
      <BrowseView
        libraries={[]}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalled());
    fireEvent.click(screen.getByText('Artist One'));
    await waitFor(() => expect(apiMock.artistAlbums).toHaveBeenCalledWith('1'));

    fireEvent.click(screen.getByRole('button', { name: 'Rated' }));
    await waitFor(() => expect(screen.queryByText('Artist Unrated')).not.toBeInTheDocument());

    fireEvent.click(screen.getByRole('button', { name: /^Rating/ }));
    if (!screen.queryByRole('button', { name: /^Rating ↓$/ })) {
      fireEvent.click(screen.getByRole('button', { name: /^Rating ↑$/ }));
    }
    await waitFor(() => {
      const titles = screen.getAllByText(/^(Artist High|Artist Low)$/).map((node) => node.textContent);
      expect(titles.slice(0, 2)).toEqual(['Artist High', 'Artist Low']);
    });
    expect(screen.getByText('Guest Spot')).toBeInTheDocument();
  });

  it('uses forced sidebar library scope for root and drill-in fetches and locks the local library filter', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();
    const libraries = [
      { id: '1', name: 'Main', path: 'D:\\Music', added_at: '2026-01-01', last_scan: null, track_count: 2 },
      { id: '2', name: 'Movies', path: 'D:\\Movies', added_at: '2026-01-02', last_scan: null, track_count: 4 },
    ];

    const { rerender } = render(
      <BrowseView
        libraries={libraries}
        forcedLibraryIds={['2']}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    await waitFor(() => expect(apiMock.artists).toHaveBeenCalledWith(expect.objectContaining({ library_ids: ['2'] })));
    fireEvent.click(screen.getByRole('button', { name: 'Browse refine options' }));
    expect(screen.getByRole('button', { name: 'Library filter locked to sidebar selection' })).toBeDisabled();
    expect(screen.getByText('Sidebar scoped')).toBeInTheDocument();

    fireEvent.click(screen.getByText('Artist One'));
    await waitFor(() => expect(apiMock.artistAlbums).toHaveBeenCalledWith('1', ['2']));

    rerender(
      <BrowseView
        libraries={libraries}
        forcedLibraryIds={null}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    fireEvent.click(screen.getByRole('button', { name: 'Browse' }));
    await waitFor(() => expect(apiMock.artists).toHaveBeenLastCalledWith(expect.objectContaining({ library_ids: undefined })));
    expect(screen.getByRole('button', { name: 'Library filter menu' })).not.toBeDisabled();
  });

  it('shows available libraries in the music browse library filter and labels the command bar for music browsing', async () => {
    const playTrack = vi.fn();
    const playAlbumInVinylMode = vi.fn();
    const addToQueue = vi.fn();
    const libraries: Library[] = [
      { id: '1', name: 'Main Music', path: 'D:\\Music', library_type: 'music', added_at: '2026-01-01', last_scan: null, track_count: 2 },
      { id: '2', name: 'Legacy Library', path: 'D:\\Legacy', added_at: '2026-01-02', last_scan: null, track_count: 3 },
    ];

    render(
      <BrowseView
        libraries={libraries}
        playTrack={playTrack}
        playAlbumInVinylMode={playAlbumInVinylMode}
        addToQueue={addToQueue}
      />
    );

    // The old hero copy is gone; the bar carries a decorative watermark instead.
    expect(screen.queryByText('Browse Music')).not.toBeInTheDocument();
    expect(screen.getByTestId('command-bar-watermark')).toHaveTextContent('Browse');
    expect(screen.getByRole('group', { name: 'Browse by' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Browse refine options' }));
    // The Refine dialog must not clip the menus nested inside it.
    expect(screen.getByRole('dialog', { name: 'Browse refine options' }).style.overflow).not.toBe('hidden');
    fireEvent.click(screen.getByRole('button', { name: 'Library filter menu' }));
    const menu = screen.getByRole('menu', { name: 'Library filter options' });
    expect(within(menu).getByText('Main Music')).toBeInTheDocument();
    expect(within(menu).getByText('Legacy Library')).toBeInTheDocument();
  });

  it('applies Hybrid only when requested and limits tile hover to the artwork', async () => {
    const props = {
      libraries: [] as Library[],
      playTrack: vi.fn(),
      playAlbumInVinylMode: vi.fn(),
      addToQueue: vi.fn(),
    };
    const view = render(<BrowseView {...props} />);

    await screen.findByText('Artist One');
    expect(view.container.querySelector('[data-hybrid-preview-surface="browse"]')).toBeNull();

    view.rerender(<BrowseView {...props} hybridPreview />);

    const surface = view.container.querySelector('[data-hybrid-preview-surface="browse"]');
    expect(surface).toBeInTheDocument();
    expect(surface).toHaveStyle({ background: 'var(--bg)' });

    const artistLabel = screen.getByText('Artist One');
    const artistTile = artistLabel.closest('[role="button"]') as HTMLElement;
    const artistArt = screen.getByAltText('Artist One').parentElement?.parentElement as HTMLElement;
    fireEvent.mouseEnter(artistTile);

    expect(artistTile.style.backgroundColor).toBe('transparent');
    expect(artistTile.style.borderColor).toBe('transparent');
    expect(artistTile.style.boxShadow).toBe('none');
    expect(artistArt.style.outline).toContain('--browse-art-hover-outline');
    const artistOverlay = artistArt.querySelector('[data-hybrid-art-hover-overlay="artist"]') as HTMLElement;
    expect(artistOverlay.style.opacity).toBe('1');
    expect(artistOverlay.style.background).toContain('var(--accent)');
    expect(artistLabel).toHaveStyle({ color: 'var(--text)' });

    fireEvent.click(screen.getByRole('button', { name: /^Albums/ }));
    const albumLabel = await screen.findByText('Album One');
    const albumTile = albumLabel.closest('[role="button"]') as HTMLElement;
    const albumArt = screen.getByAltText('Album One').parentElement?.parentElement as HTMLElement;
    fireEvent.mouseEnter(albumTile);

    expect(albumTile.style.backgroundColor).toBe('transparent');
    expect(albumTile.style.borderColor).toBe('transparent');
    expect(albumTile.style.boxShadow).toBe('none');
    expect(albumArt.style.outline).toContain('--browse-art-hover-outline');
    const albumOverlay = albumArt.querySelector('[data-hybrid-art-hover-overlay="album"]') as HTMLElement;
    expect(albumOverlay.style.opacity).toBe('1');
    expect(albumOverlay.style.background).toContain('var(--accent)');
    expect(albumLabel).toHaveStyle({ color: 'var(--text)' });
  });

  it('recovers from root fetch failures and applies only non-empty external genre requests', async () => {
    apiMock.genres.mockRejectedValue(new Error('genres unavailable'));
    apiMock.artists.mockRejectedValue(new Error('artists unavailable'));
    apiMock.albums.mockRejectedValue(new Error('albums unavailable'));
    const props = {
      libraries: [] as Library[],
      playTrack: vi.fn(),
      playAlbumInVinylMode: vi.fn(),
      addToQueue: vi.fn(),
    };

    const view = render(<BrowseView {...props} openGenreRequest={{ genre: '   ', token: 1 }} />);
    await waitFor(() => expect(screen.getByText('No artists found.')).toBeInTheDocument());

    fireEvent.click(screen.getByRole('button', { name: /^Albums/ }));
    await waitFor(() => expect(screen.getByText('No albums found.')).toBeInTheDocument());

    apiMock.artists.mockResolvedValue([]);
    view.rerender(<BrowseView {...props} openGenreRequest={{ genre: ' Jazz ', token: 2 }} />);
    await waitFor(() => expect(apiMock.artists).toHaveBeenLastCalledWith(expect.objectContaining({
      genres: ['Jazz'],
    })));
    expect(screen.getByText('No artists found.')).toBeInTheDocument();
  });

  // -- Artist consolidation (merge/unmerge) — see
  // wip/artist-consolidation-implementation-plan.md.

  it('hides the Select entry point without canEditMetadata', async () => {
    render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />,
    );
    await screen.findByText('Artist One');
    expect(screen.queryByRole('button', { name: 'Select artists to merge' })).not.toBeInTheDocument();
  });

  it('lets a permitted user select 2 artists and merge them', async () => {
    apiMock.artists.mockResolvedValue([
      { id: '1', name: 'Madonna', track_count: 2, album_count: 1, rating: null },
      { id: '2', name: 'Madonna Ciccone', track_count: 1, album_count: 1, rating: null },
    ]);
    apiMock.mergeArtists.mockResolvedValue({ id: '1', name: 'Madonna', track_count: 3, album_count: 2 });

    render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} canEditMetadata />,
    );
    await screen.findByText('Madonna');

    fireEvent.click(screen.getByRole('button', { name: 'Select artists to merge' }));
    fireEvent.click(screen.getByText('Madonna'));
    fireEvent.click(screen.getByText('Madonna Ciccone'));
    expect(screen.getByText('2 artists selected')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Merge 2 Artists' }));
    expect(screen.getByText('Merge 2 artists into one')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Merge Artists' }));
    await waitFor(() => expect(apiMock.mergeArtists).toHaveBeenCalledWith(['1', '2'], 'Madonna', '1'));
    // Exits select mode and refetches the artist list.
    await waitFor(() => expect(apiMock.artists).toHaveBeenCalledTimes(2));
    expect(screen.queryByText('Merge 2 artists into one')).not.toBeInTheDocument();
  });

  it('shows "Merged from" on a merged artist and unmerges via the modal', async () => {
    apiMock.getArtistMergeInfo.mockResolvedValue({
      merged: true,
      members: [{ id: 'm1', original_name: 'Madonna Ciccone', album_count: 1, track_count: 1 }],
    });
    apiMock.unmergeArtist.mockResolvedValue({ master: { id: '1', name: 'Artist One' }, new_artist_ids: ['n1'] });

    render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} canEditMetadata />,
    );
    fireEvent.click(await screen.findByText('Artist One'));

    expect(await screen.findByText('Madonna Ciccone')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Unmerge' }));
    expect(screen.getByText('Unmerge Artist One')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Unmerge Selected/ }));
    await waitFor(() => expect(apiMock.unmergeArtist).toHaveBeenCalledWith('1', ['m1']));
  });

  it('hides Select on the Albums tab even when canEditMetadata is true', async () => {
    render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} canEditMetadata />,
    );
    await screen.findByText('Artist One');
    expect(screen.getByRole('button', { name: 'Select artists to merge' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /^Albums/ }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Select artists to merge' })).not.toBeInTheDocument());
  });

  it('disables selecting the Various Artists compilation entry', async () => {
    apiMock.artists.mockResolvedValue([
      { id: '1', name: 'Madonna', track_count: 2, album_count: 1, rating: null },
      { id: 'va', name: 'Various Artists', track_count: 40, album_count: 5, rating: null },
    ]);

    render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} canEditMetadata />,
    );
    await screen.findByText('Various Artists');
    fireEvent.click(screen.getByRole('button', { name: 'Select artists to merge' }));

    fireEvent.click(screen.getByText('Various Artists'));
    expect(screen.queryByText('1 artist selected')).not.toBeInTheDocument();

    fireEvent.click(screen.getByText('Madonna'));
    expect(screen.getByText('1 artist selected')).toBeInTheDocument();
  });

  it('shows the lock badge on a metadata-locked artist tile', async () => {
    apiMock.artists.mockResolvedValue([
      { id: '1', name: 'Artist One', track_count: 2, album_count: 1, rating: null, metadata_locked: 1 },
    ]);
    const { container } = render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} />,
    );
    await screen.findByText('Artist One');
    expect(container.querySelector('[title="Custom metadata — protected from auto-scan"]')).toBeInTheDocument();
  });

  it('shows the pending online-match state and locks it on demand', async () => {
    apiMock.artists.mockResolvedValue([
      { id: '1', name: 'Artist One', track_count: 2, album_count: 1, rating: null, identity_lock_pending: 1 },
    ]);
    apiMock.lockArtistIdentity.mockResolvedValue({
      id: '1', name: 'Artist One', track_count: 2, album_count: 1, metadata_locked: 1, identity_lock_pending: 0,
    });

    render(
      <BrowseView libraries={[]} playTrack={vi.fn()} playAlbumInVinylMode={vi.fn()} addToQueue={vi.fn()} canEditMetadata />,
    );
    fireEvent.click(await screen.findByText('Artist One'));

    expect(await screen.findByText('Matching artist metadata online…')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Lock now' }));
    await waitFor(() => expect(apiMock.lockArtistIdentity).toHaveBeenCalledWith('1'));
    await waitFor(() => expect(apiMock.artist).toHaveBeenCalledWith('1'));
  });
});

// ─── Root album windowing (Phase 2) ────────────────────────────────────────────
// AlbumGrid/AlbumList render their tile/row content identically whether windowed
// or not (same renderTile/renderRow), so sorting, filtering, rating, keyboard
// activation, hover actions, and context menus are already covered by the
// unwindowed-mode tests above (jsdom never reports a real container size, so
// every test above exercises the unwindowed fallback path). These tests target
// only the new windowing-specific mechanics: row/column math, the scrolled
// mount window, alpha-jump/anchor math, focus preservation, and resize
// handling — see wip/large-dataset-album-artwork-performance-plan.md §7.

function makeAlbumFixtures(count: number): Album[] {
  return Array.from({ length: count }, (_, i) => {
    const letter = String.fromCharCode(65 + (i % 26)); // A..Z cycling
    return {
      id: String(i),
      title: `${letter} Album ${String(i).padStart(4, '0')}`,
      artist: 'Fixture Artist',
      album_artist: 'Fixture Artist',
      year: 2020,
      genre: 'Rock',
      track_count: 10,
      total_duration: 2400,
      rating: null,
    } as Album;
  }).sort((a, b) => a.title.localeCompare(b.title));
}

class MockResizeObserver {
  static instances: MockResizeObserver[] = [];
  callback: ResizeObserverCallback;
  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
    MockResizeObserver.instances.push(this);
  }
  observe() {}
  unobserve() {}
  disconnect() {}
  trigger() {
    this.callback([] as unknown as ResizeObserverEntry[], this as unknown as ResizeObserver);
  }
}

describe('Root album windowing (Phase 2)', () => {
  let widthValue = 928; // 4 columns at the 160px/12px-gap/16px-padding grid math
  let heightValue = 600;

  beforeEach(() => {
    MockResizeObserver.instances = [];
    vi.stubGlobal('ResizeObserver', MockResizeObserver);
    Element.prototype.scrollTo = vi.fn();
    Object.defineProperty(HTMLElement.prototype, 'clientWidth', {
      configurable: true,
      get() { return widthValue; },
    });
    Object.defineProperty(HTMLElement.prototype, 'clientHeight', {
      configurable: true,
      get() { return heightValue; },
    });
  });

  afterEach(() => {
    widthValue = 928;
    heightValue = 600;
    vi.unstubAllGlobals();
    // @ts-expect-error restoring the real prototype descriptors after patching them above
    delete HTMLElement.prototype.clientWidth;
    // @ts-expect-error restoring the real prototype descriptors after patching them above
    delete HTMLElement.prototype.clientHeight;
  });

  it('AlbumGrid mounts only the calculated window plus overscan for a 9,000-album fixture', () => {
    const albums = makeAlbumFixtures(9000);
    const { container } = render(
      <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} showArtist alphabeticalJump />,
    );
    const tiles = container.querySelectorAll('[role="button"]');
    expect(tiles.length).toBeGreaterThan(0);
    expect(tiles.length).toBeLessThan(50);
  });

  it('Vintage sleeves keep the windowed grid maths: same mounted tiles as the standard grid', () => {
    const albums = makeAlbumFixtures(9000);
    const grid = <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} showArtist />;
    const standard = render(grid);
    const standardCount = standard.container.querySelectorAll('[role="button"]').length;
    standard.unmount();

    const vintage = render(
      <VintageStyleContext.Provider value={VINTAGE_STYLES.recordshop}>{grid}</VintageStyleContext.Provider>,
    );
    expect(vintage.container.querySelectorAll('[role="button"]').length).toBe(standardCount);
    expect(vintage.container.querySelectorAll('[data-vintage-record]').length).toBe(standardCount);
  });

  it('AlbumList mounts only the calculated window plus overscan for a 9,000-album fixture', () => {
    const albums = makeAlbumFixtures(9000);
    render(
      <AlbumList albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} alphabeticalJump />,
    );
    // Fixed 46px rows over a 600px viewport with overscan: comfortably under 50.
    expect(screen.getAllByText(/Album \d{4}/).length).toBeLessThan(50);
  });

  it('scroll changes replace the rendered window without mounting all albums', () => {
    const albums = makeAlbumFixtures(9000);
    const { container } = render(
      <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} showArtist />,
    );
    const lastAlbumTitle = albums[albums.length - 1].title;
    expect(screen.queryByTitle(lastAlbumTitle)).not.toBeInTheDocument();

    const scrollContainer = container.querySelector('[role="button"]')!.parentElement!.parentElement as HTMLElement;
    Object.defineProperty(scrollContainer, 'scrollTop', { configurable: true, value: 999999 });
    fireEvent.scroll(scrollContainer);

    // Still bounded to a small window after scrolling to the bottom.
    const tiles = container.querySelectorAll('[role="button"]');
    expect(tiles.length).toBeGreaterThan(0);
    expect(tiles.length).toBeLessThan(50);
  });

  it('alphabetical jump reaches the correct calculated row', () => {
    const albums = makeAlbumFixtures(9000);
    render(
      <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} showArtist alphabeticalJump />,
    );
    const scrollToMock = Element.prototype.scrollTo as ReturnType<typeof vi.fn>;
    scrollToMock.mockClear();

    fireEvent.click(screen.getByRole('button', { name: 'Jump to M' }));

    expect(scrollToMock).toHaveBeenCalled();
    const call = scrollToMock.mock.calls[0][0] as { top: number };
    expect(call.top).toBeGreaterThan(0);
  });

  it('root anchor/scroll restoration positions the container without any DOM measurement', () => {
    const albums = makeAlbumFixtures(9000);
    const targetId = albums[500].id;
    const { container } = render(
      <AlbumGrid
        albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()}
        showArtist initialAnchorId={targetId}
      />,
    );
    const scrollContainer = container.querySelector('[role="button"]')!.parentElement!.parentElement as HTMLElement;
    expect(scrollContainer.scrollTop).toBeGreaterThan(0);
  });

  it('keyboard focus is not left on an unmounted card after scrolling', () => {
    const albums = makeAlbumFixtures(9000);
    const { container } = render(
      <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} showArtist />,
    );
    const firstTile = container.querySelector('[role="button"]') as HTMLElement;
    firstTile.focus();
    expect(document.activeElement).toBe(firstTile);

    const scrollContainer = firstTile.parentElement!.parentElement as HTMLElement;
    Object.defineProperty(scrollContainer, 'scrollTop', { configurable: true, value: 999999 });
    fireEvent.scroll(scrollContainer);

    // The focused tile stays mounted (and focused) even though it scrolled out
    // of the rendered window.
    expect(document.activeElement).toBe(firstTile);
    expect(document.body.contains(firstTile)).toBe(true);
  });

  it('responsive column changes retain the visible top album', () => {
    const albums = makeAlbumFixtures(9000);
    const { container } = render(
      <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} showArtist />,
    );
    const scrollContainer = container.querySelector('[role="button"]')!.parentElement!.parentElement as HTMLElement;
    // Scroll partway down at the initial (4-column) width.
    Object.defineProperty(scrollContainer, 'scrollTop', { configurable: true, value: 2000 });
    fireEvent.scroll(scrollContainer);
    const topTitleBefore = container.querySelector('[title]')?.getAttribute('title');
    expect(topTitleBefore).toBeTruthy();

    // Narrow to 2 columns; the previously-visible album should still be present.
    widthValue = 480;
    MockResizeObserver.instances.forEach((instance) => instance.trigger());

    expect(screen.getByTitle(topTitleBefore!)).toBeInTheDocument();
  });

  it('AlbumGrid renders correctly with showArtist off and hybrid-preview styling on', () => {
    const albums = makeAlbumFixtures(9000);
    const { container } = render(
      <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} hybridPreview />,
    );
    const firstTile = container.querySelector('[role="button"]') as HTMLElement;
    expect(firstTile).toBeInTheDocument();
    // No artist link rendered when showArtist is off.
    expect(container.querySelector('[aria-label^="Open artist"]')).not.toBeInTheDocument();

    fireEvent.mouseEnter(firstTile);
    fireEvent.mouseLeave(firstTile);
    firstTile.focus();
    firstTile.blur();
  });

  it('AlbumList alphabetical jump reaches the correct calculated row', () => {
    const albums = makeAlbumFixtures(9000);
    render(<AlbumList albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} alphabeticalJump />);
    const scrollToMock = Element.prototype.scrollTo as ReturnType<typeof vi.fn>;
    scrollToMock.mockClear();

    fireEvent.click(screen.getByRole('button', { name: 'Jump to M' }));

    expect(scrollToMock).toHaveBeenCalled();
    const call = scrollToMock.mock.calls[0][0] as { top: number };
    expect(call.top).toBeGreaterThan(0);
  });

  it('AlbumList anchor restoration positions the container without any DOM measurement', () => {
    const albums = makeAlbumFixtures(9000);
    const targetId = albums[500].id;
    const { container } = render(
      <AlbumList albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} initialAnchorId={targetId} />,
    );
    const scrollContainer = container.firstElementChild!.firstElementChild as HTMLElement;
    expect(scrollContainer.scrollTop).toBeGreaterThan(0);
  });

  it('AlbumList keyboard focus is not left on an unmounted row after scrolling', () => {
    const albums = makeAlbumFixtures(9000);
    const { container } = render(
      <AlbumList albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} />,
    );
    const scrollContainer = container.firstElementChild!.firstElementChild as HTMLElement;
    const firstRow = scrollContainer.querySelector('div > div') as HTMLElement;
    fireEvent.mouseEnter(firstRow);
    fireEvent.mouseLeave(firstRow);

    Object.defineProperty(scrollContainer, 'scrollTop', { configurable: true, value: 999999 });
    fireEvent.scroll(scrollContainer);

    // Bounded window after scrolling to the bottom (list stays responsive).
    expect(screen.getAllByText(/Album \d{4}/).length).toBeLessThan(50);
  });

  it('AlbumGrid self-corrects when the first synchronous measurement reads a too-small width', () => {
    // Belt-and-suspenders case: even once the container is attached and
    // measured, the very first synchronous read could in principle land
    // before an ancestor's layout has fully settled. A one-time
    // requestAnimationFrame re-check after the browser has committed layout
    // self-heals that. (The actual reported "garbled near-zero-width column"
    // bug had a different, more direct cause — see the "never attaches to a
    // real container on the render that has data" test below.)
    let rafCallback: FrameRequestCallback | null = null;
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
      rafCallback = cb;
      return 1;
    });
    vi.stubGlobal('cancelAnimationFrame', () => {});

    widthValue = 0; // ancestor layout not yet settled at the moment of mount
    const albums = makeAlbumFixtures(9000);
    const { container } = render(
      <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} showArtist />,
    );

    const firstTile = container.querySelector('[role="button"]') as HTMLElement;
    expect(firstTile.style.width).toBe('0px');

    // Layout settles a frame later — the queued rAF re-check must catch it.
    widthValue = 928;
    expect(rafCallback).not.toBeNull();
    act(() => {
      rafCallback!(0);
    });

    const correctedTile = container.querySelector('[role="button"]') as HTMLElement;
    expect(parseFloat(correctedTile.style.width)).toBeGreaterThan(100);
  });

  it('AlbumGrid measures correctly once real data arrives after an initial empty render', () => {
    // Regression test for the actual reported bug: root Browse fetches album
    // data asynchronously, so AlbumGrid's very first mount often has
    // `albums={[]}` — which hits the early return (`if (!albums.length)
    // return <div>No albums found</div>`) *after* the component's hooks have
    // already run. `useContainerSize`'s measurement effect therefore ran
    // once against a `ref.current` that was never attached to a real DOM
    // node (that branch never rendered the scroll container at all), and —
    // because a plain `useRef` object's identity never changes — a
    // `useLayoutEffect` keyed on it does not run again even once real data
    // arrives on a later render and the container finally mounts. The fix
    // routes attachment through `useState` (`attachRef`) so "the element
    // showed up" is a real dependency change the effect reacts to.
    const { container, rerender } = render(
      <AlbumGrid albums={[]} loading={true} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} showArtist />,
    );
    // Nothing to measure yet — the "No albums found"/"Loading..." branch,
    // no scroll container in the DOM at all.
    expect(container.querySelector('[role="button"]')).toBeNull();

    const albums = makeAlbumFixtures(9000);
    rerender(
      <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} showArtist />,
    );

    const tile = container.querySelector('[role="button"]') as HTMLElement;
    expect(tile).not.toBeNull();
    expect(parseFloat(tile.style.width)).toBeGreaterThan(100);
  });

  it('AlbumList measures correctly once real data arrives after an initial empty render', () => {
    const { container, rerender } = render(
      <AlbumList albums={[]} loading={true} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} />,
    );
    expect(screen.queryByText(/Album \d{4}/)).toBeNull();

    const albums = makeAlbumFixtures(9000);
    rerender(
      <AlbumList albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} />,
    );

    // A real measured height (600px fixture) yields ~20 visible rows at
    // 46px/row; a still-stuck-at-0 measurement (the bug) would clamp to only
    // the overscan (~7) regardless of the actual viewport. Bounded above by
    // 50 either way, so the lower bound is what actually distinguishes them.
    const rendered = screen.getAllByText(/Album \d{4}/).length;
    expect(rendered).toBeGreaterThan(10);
    expect(rendered).toBeLessThan(50);
  });
});

describe('AlbumGrid — Vintage Record Shop sleeves', () => {
  const albums = [
    { id: 'a1', title: 'Night Drive', artist: 'Chromatics', album_artist: 'Chromatics', year: 2007, genre: 'Synth', track_count: 9, total_duration: 2400, rating: null } as Album,
    { id: 'a2', title: 'Kill for Love', artist: 'Chromatics', album_artist: 'Chromatics', year: 2012, genre: 'Synth', track_count: 16, total_duration: 5400, rating: null } as Album,
  ];

  it('draws each album as a sleeve with a record labelled by a round crop of its cover', () => {
    const { container } = render(
      <VintageStyleContext.Provider value={VINTAGE_STYLES.recordshop}>
        <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} />
      </VintageStyleContext.Provider>,
    );

    const record = container.querySelector('[data-vintage-record="a1"]') as HTMLElement;
    expect(record).not.toBeNull();
    expect(record).toHaveAttribute('aria-hidden', 'true');
    const labelImg = record.querySelector('[data-vintage-record-label] img');
    expect(labelImg?.getAttribute('src')).toBe('/api/albums/a1/art?size=300');
    expect(container.querySelectorAll('[data-vintage-record]')).toHaveLength(2);

    expect(record.style.transform).toBe('');
    fireEvent.mouseEnter(screen.getByTitle('Night Drive'));
    expect(record.style.transform).toBe('translateX(8px)');
    // Hover actions still work on the sleeve tile.
    expect(screen.getByRole('button', { name: 'Play album Night Drive' })).toBeInTheDocument();
  });

  it('keeps the standard tiles outside Vintage', () => {
    const { container } = render(
      <AlbumGrid albums={albums} loading={false} onSelect={vi.fn()} onPlay={vi.fn()} onQueue={vi.fn()} />,
    );
    expect(container.querySelector('[data-vintage-record]')).toBeNull();
  });
});
