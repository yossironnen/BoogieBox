import { invalidateHomeData } from '../homeCache';
/**
 * Tests Home View.Playback Tabs.Test behavior for BoogieBox regressions.
 */

import React from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import HomeView from '../components/HomeView';
import type { Artist, ClientEntityId, Playlist, PlaylistTrack, Stats } from '../types';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    latestAlbums: vi.fn(),
    album: vi.fn(),
    albumTracks: vi.fn(),
    homeTopRated: vi.fn(),
    homeGenres: vi.fn(),
    albumArtUrl: vi.fn((albumId: ClientEntityId, size: number) => `/api/albums/${albumId}/art?size=${size}`),
    artistPhotoUrl: vi.fn((artistId: ClientEntityId, size: number) => `/api/artists/${artistId}/photo?size=${size}`) ,
    genres: vi.fn(),
    albums: vi.fn(),
    homeGenreCovers: vi.fn(),
    recentlyPlayed: vi.fn(),
    topPlayedTracks: vi.fn(),
    mostPlayedArtists: vi.fn(),
    artists: vi.fn(),
    artist: vi.fn(),
    userListening: vi.fn(),
    playlists: {
      list: vi.fn(),
      create: vi.fn(),
      snapshot: vi.fn(),
    },
  },
}));

vi.mock('../api', () => ({
  api: apiMock,
}));

// The rule editor has its own tests; here it reports what Home opened it with and saves on request.
vi.mock('../components/SmartPlaylistEditor', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../components/SmartPlaylistEditor')>();
  const created = { id: 'new', name: 'Rock', description: '', created_at: null, updated_at: null, track_count: 2, total_duration: 300, kind: 'smart' };
  return {
    ...actual,
    default: (props: any) => (
      <div role="dialog" aria-label="Smart editor" data-preset={JSON.stringify(props.preset)}>
        <button type="button" onClick={() => props.onSaved(created)}>stub create</button>
        <button type="button" onClick={() => props.onCreateAndPlay(created)}>stub create and play</button>
        <button type="button" onClick={props.onClose}>stub close</button>
      </div>
    ),
  };
});

const STATS: Stats = {
  total_tracks: 1,
  total_artists: 1,
  total_albums: 1,
  total_libraries: 1,
  total_hours: 1,
  total_gb: 1,
};

function mockIntersectionObserver(): void {
  class FakeIntersectionObserver {
    observe(): void {}
    disconnect(): void {}
    unobserve(): void {}
  }
  Object.defineProperty(window, 'IntersectionObserver', {
    writable: true,
    configurable: true,
    value: FakeIntersectionObserver,
  });
}

function renderHome(
  onOpenPlaylist?: (playlistId: string) => void,
  onPlayPlaylist?: (playlist: Playlist, tracks: PlaylistTrack[]) => void,
  refreshKey = 0,
  onBrowseMusic?: () => void,
  onOpenArtist?: (artist: Artist) => void,
  stats: Stats | null = STATS,
){
  return render(
    <HomeView
      stats={stats}
      refreshKey={refreshKey}
      onOpenAlbum={() => {}}
      onOpenArtist={onOpenArtist ?? (() => {})}
      onOpenGenre={() => {}}
      onBrowseMusic={onBrowseMusic ?? (() => {})}
      onOpenPlaylist={onOpenPlaylist ?? (() => {})}
      onPlayTrack={() => {}}
      onOpenPlaylists={onOpenPlaylists}
      onPlayPlaylist={onPlayPlaylist ?? (() => {})}
    />
  );
}

let onOpenPlaylists = vi.fn();
const ROCK = { label: 'Rock', canonical_key: 'rock', track_count: 3, artist_count: 2, album_count: 1, raw_labels: ['Rock'] };
const presetOf = () => JSON.parse(screen.getByRole('dialog', { name: 'Smart editor' }).getAttribute('data-preset') ?? 'null');
const smartRow = (id: string, updated_at: string): Playlist => ({
  id, name: `Smart ${id}`, description: '', created_at: null, updated_at, track_count: 3, total_duration: 3720, kind: 'smart',
});

describe('HomeView playback activity tabs', () => {
  beforeEach(() => {
    invalidateHomeData(true);
    vi.clearAllMocks();
    localStorage.clear();
    mockIntersectionObserver();
    apiMock.latestAlbums.mockResolvedValue([]);
    apiMock.albumTracks.mockResolvedValue([]);
    apiMock.homeTopRated.mockResolvedValue({ artists: [], albums: [], tracks: [] });
    apiMock.homeGenres.mockResolvedValue([]);
    apiMock.genres.mockResolvedValue([]);
    apiMock.homeGenreCovers.mockResolvedValue([]);
    apiMock.recentlyPlayed.mockResolvedValue([]);
    apiMock.userListening.mockResolvedValue({ days: [], top_artist: null });
    apiMock.topPlayedTracks.mockResolvedValue([]);
    apiMock.mostPlayedArtists.mockResolvedValue([]);
    apiMock.artists.mockResolvedValue([]);
    apiMock.playlists.list.mockResolvedValue([]);
    apiMock.playlists.create.mockResolvedValue({ id: '1', name: 'New Playlist' });
    onOpenPlaylists = vi.fn();
  });

  it('keeps successful genre covers when another genre fails, then retries on refresh', async () => {
    const genres = ['Rock', 'Jazz'].map(label => ({ label, canonical_key: label.toLowerCase(), track_count: 1, artist_count: 1, album_count: 1, raw_labels: [label] }));
    apiMock.homeGenres.mockResolvedValue(genres);
    apiMock.homeGenreCovers.mockImplementation((label: string) => label === 'Jazz' ? Promise.reject(new Error('offline')) : Promise.resolve(['301']));
    renderHome();
    const rock = await screen.findByRole('button', { name: 'Open genre Rock' });
    await waitFor(() => expect(within(rock).getByRole('presentation')).toHaveAttribute('src', '/api/albums/301/art?size=300'));
    expect(within(screen.getByRole('button', { name: 'Open genre Jazz' })).queryByRole('presentation')).toBeNull();
    expect(apiMock.homeGenreCovers.mock.calls.filter(([label]) => label === 'Rock')).toHaveLength(1);
    expect(apiMock.albums).not.toHaveBeenCalled();
    apiMock.homeGenreCovers.mockImplementation((label: string) => label === 'Rock' ? Promise.reject(new Error('offline')) : Promise.resolve(['302']));
    act(() => invalidateHomeData());
    await waitFor(() => expect(within(screen.getByRole('button', { name: 'Open genre Jazz' })).getByRole('presentation')).toHaveAttribute('src', '/api/albums/302/art?size=300'));
    expect(within(rock).getByRole('presentation')).toHaveAttribute('src', '/api/albums/301/art?size=300');
  });

  it('renders cached rankings with missing optional metadata and keeps them during a failed refresh', async () => {
    apiMock.homeTopRated.mockResolvedValue({
      artists: [{ id: 'ar', name: 'Minimal Artist', rating: null }],
      albums: [{ id: 'al', title: 'Minimal Album', rating: null }],
      tracks: [{ id: 'tr', title: '', file_name: 'fallback.mp3', artist: null, album: null, album_id: null, rating: null }],
    });
    const view = renderHome();
    const track = await screen.findByRole('button', { name: 'Play ranked track fallback.mp3' });
    expect(within(track).getByText('Unknown Artist')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open artist Minimal Artist' })).toHaveTextContent('0 albums');
    expect(screen.getByRole('button', { name: 'Open album Minimal Album' })).toHaveTextContent('Unknown Artist');
    view.unmount();
    apiMock.homeTopRated.mockRejectedValue(new Error('offline'));
    renderHome();
    expect(screen.getByRole('button', { name: 'Play ranked track fallback.mp3' })).toBeInTheDocument();
    await waitFor(() => expect(apiMock.homeTopRated).toHaveBeenCalledTimes(2));
    expect(screen.getByRole('button', { name: 'Play ranked track fallback.mp3' })).toBeInTheDocument();
  });

  it('keeps playback fallbacks and fingerprint indicators after cached activity loads', async () => {
    apiMock.recentlyPlayed.mockResolvedValue([
      { id: 'one', title: '', file_name: 'fallback-recent.mp3', artist: null, album: null, album_id: null, duration: 0, last_played_at: new Date().toISOString(), has_deep_analysis: true },
    ]);
    apiMock.mostPlayedArtists.mockResolvedValue([{ id: 'ar', name: 'Minimal Artist', play_count: 2 }]);
    renderHome();
    const row = await screen.findByRole('button', { name: 'Play fallback-recent.mp3' });
    expect(within(row).getByText('Unknown Artist')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('tab', { name: 'Most Played Artists' }));
    const artist = await screen.findByRole('button', { name: 'Open artist Minimal Artist' });
    expect(artist).toHaveTextContent('0 albums');
    expect(artist).toHaveTextContent('2 plays');
  });

  it('preserves playlist artwork and hover controls for legacy cached playlist shapes', async () => {
    apiMock.playlists.list.mockResolvedValue([{ id: 'pl', name: 'Legacy', track_count: 1, total_duration: 3600, art_album_ids: '301,,302' }]);
    renderHome();
    const card = await screen.findByRole('button', { name: 'Open playlist Legacy' });
    expect(card).toHaveTextContent('1 track');
    expect(card).toHaveTextContent('1h 0m');
    const play = within(card).getByRole('button', { name: 'Play playlist Legacy' });
    fireEvent.mouseEnter(card);
    expect(play).toHaveStyle({ opacity: 1 });
    fireEvent.mouseLeave(card);
    expect(play).toHaveStyle({ opacity: 0 });
  });

  it('refetches top played tracks each time the tab is reselected', async () => {
    renderHome(undefined, undefined, 0);

    expect(screen.getByText("Let's Boogie!")).toBeInTheDocument();

    await waitFor(() => expect(apiMock.recentlyPlayed).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByRole('tab', { name: 'Top Played Tracks' })).toBeInTheDocument());

    fireEvent.click(screen.getByRole('tab', { name: 'Top Played Tracks' }));
    await waitFor(() => expect(apiMock.topPlayedTracks).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByRole('tab', { name: 'Recently Played' })).toBeInTheDocument());

    fireEvent.click(screen.getByRole('tab', { name: 'Recently Played' }));
    await waitFor(() => expect(apiMock.recentlyPlayed).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByRole('tab', { name: 'Top Played Tracks' })).toBeInTheDocument());

    fireEvent.click(screen.getByRole('tab', { name: 'Top Played Tracks' }));
    await waitFor(() => expect(apiMock.topPlayedTracks).toHaveBeenCalledTimes(2));
  });

  it('refetches most played artists each time the tab is reselected', async () => {
    renderHome(undefined, undefined, 0);

    await waitFor(() => expect(apiMock.recentlyPlayed).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByRole('tab', { name: 'Most Played Artists' })).toBeInTheDocument());

    fireEvent.click(screen.getByRole('tab', { name: 'Most Played Artists' }));
    await waitFor(() => expect(apiMock.mostPlayedArtists).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByRole('tab', { name: 'Recently Played' })).toBeInTheDocument());

    fireEvent.click(screen.getByRole('tab', { name: 'Recently Played' }));
    await waitFor(() => expect(apiMock.recentlyPlayed).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByRole('tab', { name: 'Most Played Artists' })).toBeInTheDocument());

    fireEvent.click(screen.getByRole('tab', { name: 'Most Played Artists' }));
    await waitFor(() => expect(apiMock.mostPlayedArtists).toHaveBeenCalledTimes(2));
  });

  it('shows artist total play counts instead of track totals in Most Played Artists view', async () => {
    apiMock.mostPlayedArtists.mockResolvedValue([
      { id: '7', name: 'Tycho', play_count: 12, track_count: 3, album_count: 2 },
    ]);

    renderHome(undefined, undefined, 0);

    await waitFor(() => expect(apiMock.recentlyPlayed).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByRole('tab', { name: 'Most Played Artists' })).toBeInTheDocument());
    fireEvent.click(screen.getByRole('tab', { name: 'Most Played Artists' }));
    await waitFor(() => expect(apiMock.mostPlayedArtists).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.getByText('12 plays')).toBeInTheDocument());
    expect(screen.getAllByText('12 plays')).toHaveLength(1);
    expect(screen.queryByText('3 tracks')).not.toBeInTheDocument();
  });

  const localDay = (offset: number) => {
    const d = new Date();
    d.setHours(12, 0, 0, 0);
    d.setDate(d.getDate() - offset);
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  };

  it('draws the streak day chain, record ring and daily listening bars from the listening history', async () => {
    apiMock.userListening.mockResolvedValue({
      days: [
        { day: localDay(40), plays: 1, seconds: 60 },
        { day: localDay(39), plays: 1, seconds: 60 },
        { day: localDay(4), plays: 1, seconds: 300 },
        { day: localDay(3), plays: 1, seconds: 300 },
        { day: localDay(0), plays: 2, seconds: 600 },
      ],
      top_artist: null,
    });

    renderHome();

    const chain = await screen.findByTestId('boogie-streak-chain');
    await waitFor(() => expect(chain).toHaveAccessibleName('Played on 3 of the last 14 days'));
    const dots = chain.querySelectorAll('span');
    expect(dots).toHaveLength(14);
    expect(dots[13]).toHaveAttribute('data-played', 'true');
    expect(dots[12]).toHaveAttribute('data-played', 'false');
    expect(apiMock.userListening).toHaveBeenCalledWith(localDay(29));

    expect(screen.getByTestId('boogie-record-ring')).toHaveAccessibleName('Current streak 1 of record 2 days');
    expect(screen.getByTestId('boogie-record-note')).toHaveTextContent('1 more day ties your record');

    const bars = screen.getByTestId('boogie-daily-bars');
    expect(bars.querySelectorAll('span')).toHaveLength(30);
    expect((bars.lastElementChild as HTMLElement).style.height).toBe('100%');

    fireEvent.click(screen.getByRole('radio', { name: 'Set Boogie date range to last 7 days' }));
    await waitFor(() => expect(screen.getByTestId('boogie-daily-bars').querySelectorAll('span')).toHaveLength(7));
    expect(apiMock.userListening).toHaveBeenCalledWith(localDay(6));
    // The chain always covers 14 days, whatever the range.
    expect(screen.getByTestId('boogie-streak-chain').querySelectorAll('span')).toHaveLength(14);
  });

  it('shows the top artist photo and opens that artist', async () => {
    const onOpenArtist = vi.fn();
    apiMock.userListening.mockResolvedValue({
      days: [{ day: localDay(0), plays: 11, seconds: 3000 }],
      top_artist: { id: 'ar-1', name: 'Faithless', plays: 11 },
    });
    apiMock.artist.mockResolvedValue({ id: 'ar-1', name: 'Faithless', track_count: 40, album_count: 4 });

    renderHome(undefined, undefined, 0, undefined, onOpenArtist);

    const tile = await screen.findByTestId('boogie-top-artist-tile');
    const photo = await waitFor(() => {
      const img = tile.querySelector('img');
      expect(img).not.toBeNull();
      return img as HTMLImageElement;
    });
    expect(photo.getAttribute('src')).toContain('/api/artists/ar-1/photo');
    expect(tile).toHaveAttribute('data-photo', 'false');
    fireEvent.load(photo);
    await waitFor(() => expect(tile).toHaveAttribute('data-photo', 'true'));
    await waitFor(() => expect(screen.getByTestId('boogie-top-artist-plays')).toHaveTextContent('11 plays'), { timeout: 3000 });

    fireEvent.click(within(tile).getByRole('button', { name: 'Open artist Faithless' }));
    await waitFor(() => expect(onOpenArtist).toHaveBeenCalledWith(expect.objectContaining({ id: 'ar-1', name: 'Faithless' })));
    expect(apiMock.artist).toHaveBeenCalledWith('ar-1');
  });

  it('shows no artist and no photo before anything was played', async () => {
    renderHome();
    const tile = await screen.findByTestId('boogie-top-artist-tile');
    await waitFor(() => expect(apiMock.userListening).toHaveBeenCalled());
    expect(within(tile).getByText('No artist yet')).toBeInTheDocument();
    expect(tile.querySelector('img')).toBeNull();
    expect(within(tile).queryByRole('button')).toBeNull();
  });

  it('uses distinct active/inactive styling for playback view tabs', async () => {
    renderHome();

    await waitFor(() => expect(apiMock.recentlyPlayed).toHaveBeenCalledTimes(1));
    const tablist = screen.getByRole('tablist', { name: 'Playback activity views' });
    const recentTab = screen.getByRole('tab', { name: 'Recently Played' });
    const topTracksTab = screen.getByRole('tab', { name: 'Top Played Tracks' });

    expect(tablist.getAttribute('style')).toContain('background-color: color-mix(in srgb, var(--surface) 74%, var(--bg))');
    expect(recentTab.getAttribute('style')).toContain('background-color: color-mix(in srgb, var(--surface) 72%, var(--bg))');
    expect(topTracksTab.getAttribute('style')).toContain('background-color: transparent');

    fireEvent.click(topTracksTab);
    await waitFor(() => expect(apiMock.topPlayedTracks).toHaveBeenCalledTimes(1));
    expect(topTracksTab.getAttribute('style')).toContain('background-color: color-mix(in srgb, var(--surface) 72%, var(--bg))');
    expect(recentTab.getAttribute('style')).toContain('background-color: transparent');
  });

  it('creates a playlist from home pane and opens the created playlist id', async () => {
    const onOpenPlaylist = vi.fn();
    const promptSpy = vi.spyOn(window, 'prompt').mockReturnValue('Road Trip');
    apiMock.playlists.create.mockResolvedValue({ id: '42', name: 'Road Trip' });

    renderHome(onOpenPlaylist);

    await waitFor(() => expect(screen.getByRole('button', { name: 'Create playlist from home' })).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Create playlist from home' }));

    await waitFor(() => expect(apiMock.playlists.create).toHaveBeenCalledWith('Road Trip'));
    await waitFor(() => expect(onOpenPlaylist).toHaveBeenCalledWith('42'));

    promptSpy.mockRestore();
  });

  it('opens an existing playlist from the Home playlists pane', async () => {
    const onOpenPlaylist = vi.fn();
    apiMock.playlists.list.mockResolvedValue([{ id: '42', name: 'Road Trip', track_count: 5, art_album_ids: ['301', '302'] }]);

    renderHome(onOpenPlaylist);

    await waitFor(() => expect(screen.getByRole('button', { name: 'Open playlist Road Trip' })).toBeInTheDocument());
    expect(screen.getByLabelText('Road Trip artwork')).toBeInTheDocument();
    expect(apiMock.albumArtUrl).toHaveBeenCalledWith('301', 300);
    expect(apiMock.albumArtUrl).toHaveBeenCalledWith('302', 300);
    fireEvent.click(screen.getByRole('button', { name: 'Open playlist Road Trip' }));

    expect(onOpenPlaylist).toHaveBeenCalledWith('42');
  });

  it('updates the Home playlists pane with the newly created playlist immediately', async () => {
    const promptSpy = vi.spyOn(window, 'prompt').mockReturnValue('New Mix');
    apiMock.playlists.list.mockResolvedValue([]);
    apiMock.playlists.create.mockResolvedValue({ id: '77', name: 'New Mix' });

    renderHome();

    await waitFor(() => expect(screen.getByRole('button', { name: 'Create playlist from home' })).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Create playlist from home' }));

    await waitFor(() => expect(apiMock.playlists.create).toHaveBeenCalledWith('New Mix'));
    await waitFor(() => expect(screen.getByText('New Mix')).toBeInTheDocument());

    promptSpy.mockRestore();
  });

  it('prevents creating a duplicate playlist name from the Home pane', async () => {
    const promptSpy = vi.spyOn(window, 'prompt').mockReturnValue('road trip');
    apiMock.playlists.list.mockResolvedValue([{ id: '1', name: 'Road   Trip', track_count: 5 }]);

    renderHome();

    await waitFor(() => expect(screen.getByRole('button', { name: 'Create playlist from home' })).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Create playlist from home' }));

    expect(apiMock.playlists.create).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.getByText('A playlist with this name already exists')).toBeInTheDocument());

    promptSpy.mockRestore();
  });

  it('shows a genre\'s sampled album covers as a collage on its smart playlist card', async () => {
    apiMock.homeGenres.mockResolvedValue([ROCK]);
    apiMock.homeGenreCovers.mockResolvedValue(['301', '302']);

    renderHome();

    await waitFor(() => expect(apiMock.homeGenreCovers).toHaveBeenCalledWith('Rock'));
    const card = await screen.findByRole('button', { name: 'New smart playlist from Rock' });
    const sources = within(card).getAllByRole('presentation').map((img) => img.getAttribute('src'));
    expect(sources.sort()).toEqual(['/api/albums/301/art?size=300', '/api/albums/302/art?size=300']);
  });

  it('opens the smart playlist editor from a genre card, an idea, the picker and the header', async () => {
    apiMock.homeGenres.mockResolvedValue([ROCK]);
    apiMock.genres.mockResolvedValue([{ genre: 'Rock', track_count: 3 }, { genre: 'Jazz', track_count: 2 }]);
    renderHome();
    expect(screen.queryByText(/Auto DJ/i)).toBeNull();

    fireEvent.click(await screen.findByRole('button', { name: 'New smart playlist from Rock' }));
    expect(presetOf()).toMatchObject({
      name: 'Rock',
      definition: { root: { mode: 'all', children: [{ field: 'genre', operator: 'is', value: 'Rock' }] } },
    });
    fireEvent.click(screen.getByRole('button', { name: 'stub close' }));

    fireEvent.click(screen.getByRole('button', { name: /^Forgotten favourites/ }));
    expect(presetOf()).toMatchObject({ name: 'Forgotten favourites' });
    expect(presetOf().definition.root.children).toEqual([
      { field: 'rating', operator: 'gte', value: 4 },
      { field: 'last_played_at', operator: 'not_in_last_days', value: 90 },
    ]);
    fireEvent.click(screen.getByRole('button', { name: 'stub close' }));
    for (const idea of ['Recently added', 'Never played', 'Most played']) {
      expect(screen.getByRole('button', { name: new RegExp(`^${idea}`) })).toBeInTheDocument();
    }

    fireEvent.click(screen.getByRole('button', { name: 'More genres' }));
    expect(screen.getByRole('button', { name: 'New smart playlist from 0 genres' })).toBeDisabled();
    fireEvent.change(screen.getByRole('textbox', { name: 'Search genres' }), { target: { value: 'zzz' } });
    expect(screen.getByText('No genres match "zzz"')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('textbox', { name: 'Search genres' }), { target: { value: '' } });
    fireEvent.click(screen.getByRole('button', { name: /^Rock/, pressed: false }));
    fireEvent.click(screen.getByRole('button', { name: /^Jazz/, pressed: false }));
    fireEvent.click(screen.getByRole('button', { name: /^Jazz/, pressed: true }));
    expect(screen.getByText('1 genre selected')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /^Jazz/, pressed: false }));
    expect(screen.getByText('2 genres selected')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'New smart playlist from 2 genres' }));
    expect(presetOf()).toMatchObject({ name: 'Rock, Jazz', definition: { root: { mode: 'any' } } });
    fireEvent.click(screen.getByRole('button', { name: 'stub close' }));
    fireEvent.click(screen.getByRole('button', { name: 'Hide genre browser' }));

    fireEvent.click(screen.getByRole('button', { name: 'New smart playlist' }));
    expect(presetOf()).toBeNull();
  });

  it('creates and plays a smart playlist from Home, or opens it after a plain create', async () => {
    const onOpenPlaylist = vi.fn();
    const onPlayPlaylist = vi.fn();
    const tracks = [{ id: 't1', title: 'One' }, { id: 't2', title: 'Two' }];
    apiMock.homeGenres.mockResolvedValue([ROCK]);
    apiMock.playlists.snapshot.mockResolvedValue({ playlist: { id: 'new', name: 'Rock' }, tracks, membershipRevision: 1, refreshError: null });
    renderHome(onOpenPlaylist, onPlayPlaylist);

    fireEvent.click(await screen.findByRole('button', { name: 'New smart playlist from Rock' }));
    fireEvent.click(screen.getByRole('button', { name: 'stub create and play' }));
    expect(await screen.findByRole('status')).toHaveTextContent('Created “Rock” and started playing.');
    expect(apiMock.playlists.snapshot).toHaveBeenCalledWith('new');
    expect(onPlayPlaylist).toHaveBeenCalledWith({ id: 'new', name: 'Rock' }, tracks);
    expect(screen.queryByRole('dialog', { name: 'Smart editor' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Open playlist' }));
    expect(onOpenPlaylist).toHaveBeenCalledWith('new');

    apiMock.playlists.snapshot.mockResolvedValue({ playlist: { id: 'new', name: 'Rock' }, tracks: [], membershipRevision: 1, refreshError: null });
    fireEvent.click(screen.getByRole('button', { name: 'New smart playlist from Rock' }));
    fireEvent.click(screen.getByRole('button', { name: 'stub create and play' }));
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('No tracks match these rules.'));
    expect(onPlayPlaylist).toHaveBeenCalledTimes(1);

    onOpenPlaylist.mockClear();
    fireEvent.click(screen.getByRole('button', { name: 'New smart playlist from Rock' }));
    fireEvent.click(screen.getByRole('button', { name: 'stub create' }));
    expect(onOpenPlaylist).toHaveBeenCalledWith('new');
  });

  it('lists the newest smart playlists with play, open and "See all"', async () => {
    const onOpenPlaylist = vi.fn();
    const onPlayPlaylist = vi.fn();
    apiMock.playlists.list.mockResolvedValue([
      smartRow('a', '2026-10-01'), smartRow('b', '2026-10-05'), smartRow('c', '2026-10-03'),
      smartRow('d', '2026-10-04'), smartRow('e', '2026-10-02'),
      { id: 'm', name: 'Manual', description: '', created_at: null, updated_at: '2026-10-09', track_count: 1, total_duration: 60, kind: 'manual' },
    ]);
    const tracks = [{ id: 't1' }];
    apiMock.playlists.snapshot
      .mockResolvedValueOnce({ playlist: smartRow('b', '2026-10-05'), tracks, membershipRevision: 1, refreshError: null })
      .mockRejectedValueOnce(new Error('offline'));
    const logged = vi.spyOn(console, 'error').mockImplementation(() => {});
    renderHome(onOpenPlaylist, onPlayPlaylist);

    const open = await screen.findAllByRole('button', { name: /— Smart playlist · 3 tracks · 1h 2m$/ });
    expect(open.map((button) => button.textContent)).toEqual([
      'Smart bSmart · 3 tracks · 1h 2m', 'Smart dSmart · 3 tracks · 1h 2m',
      'Smart cSmart · 3 tracks · 1h 2m', 'Smart eSmart · 3 tracks · 1h 2m',
    ]);
    fireEvent.click(open[0]);
    expect(onOpenPlaylist).toHaveBeenCalledWith('b');

    fireEvent.click(screen.getByRole('button', { name: 'Play Smart b' }));
    await waitFor(() => expect(onPlayPlaylist).toHaveBeenCalledWith(expect.objectContaining({ id: 'b' }), tracks));
    fireEvent.click(screen.getByRole('button', { name: 'Play Smart d' }));
    await waitFor(() => expect(logged).toHaveBeenCalledWith('Could not play smart playlist', expect.any(Error)));
    expect(onPlayPlaylist).toHaveBeenCalledTimes(1);
    logged.mockRestore();

    fireEvent.click(screen.getByRole('button', { name: 'See all' }));
    expect(onOpenPlaylists).toHaveBeenCalled();
  });

  it('hides "Your smart playlists" when there are none', async () => {
    apiMock.playlists.list.mockResolvedValue([{ id: 'm', name: 'Manual', track_count: 1, total_duration: 0, kind: 'manual' }]);
    renderHome();
    expect(await screen.findByText('Smart playlists')).toBeInTheDocument();
    expect(screen.queryByText('Your smart playlists')).toBeNull();
  });

  it('shows a random sampled album cover as the Genres panel row thumbnail', async () => {
    apiMock.homeGenres.mockResolvedValue([{ label: 'Rock', canonical_key: 'rock', track_count: 3, artist_count: 2, album_count: 1, raw_labels: ['Rock'] }]);
    apiMock.homeGenreCovers.mockResolvedValue(['301']);

    renderHome();

    await waitFor(() => expect(apiMock.homeGenreCovers).toHaveBeenCalledWith('Rock'));
    const row = await screen.findByRole('button', { name: 'Open genre Rock' });
    expect(within(row).getByRole('presentation')).toHaveAttribute('src', '/api/albums/301/art?size=300');
  });

  it('keeps the Genres panel album-art fetch alive across an unrelated Home re-render', async () => {
    // Regression guard: HomeView re-renders whenever any of its many
    // independent top-level fetches settle (e.g. `allGenres` here), which
    // cascades down to HomeGenresWidget. The genre-thumbnail effect must not
    // be keyed on a value that gets a fresh identity on every such render —
    // if it were, an unrelated re-render landing while the album fetch is
    // still in flight would tear down and rebuild that effect, silently
    // dropping the in-flight fetch's result.
    apiMock.homeGenres.mockResolvedValue([{ label: 'Rock', canonical_key: 'rock', track_count: 3, artist_count: 2, album_count: 1, raw_labels: ['Rock'] }]);

    let resolveAlbums!: (albums: unknown[]) => void;
    apiMock.homeGenreCovers.mockReturnValue(new Promise((resolve) => { resolveAlbums = resolve; }));
    let resolveAllGenres!: (genres: unknown[]) => void;
    apiMock.genres.mockReturnValue(new Promise((resolve) => { resolveAllGenres = resolve; }));

    renderHome();

    await waitFor(() => expect(apiMock.homeGenreCovers).toHaveBeenCalledWith('Rock'));

    // An unrelated top-level Home fetch (allGenres) resolves while the genre
    // album-art fetch above is still pending, forcing a HomeView re-render.
    // Wrapped in act so the resulting state update/re-render is fully
    // flushed before we resolve the album fetch below — a bare `await
    // Promise.resolve()` isn't a strong enough guarantee.
    await act(async () => {
      resolveAllGenres([{ genre: 'Rock', track_count: 3 }]);
      await Promise.resolve();
    });

    // The album-art fetch resolves afterwards; its result must still land.
    resolveAlbums(['301']);

    const row = await screen.findByRole('button', { name: 'Open genre Rock' });
    await waitFor(() => expect(within(row).getByRole('presentation')).toHaveAttribute('src', '/api/albums/301/art?size=300'));
  });

  it('opens music browse from the new Genres footer CTA', async () => {
    const onBrowseMusic = vi.fn();
    apiMock.homeGenres.mockResolvedValue([{ label: 'Rock', canonical_key: 'rock', track_count: 3, artist_count: 2, album_count: 1, raw_labels: ['Rock'] }]);

    renderHome(undefined, undefined, 0, onBrowseMusic);

    fireEvent.click(await screen.findByRole('button', { name: 'Browse all genres in music' }));
    expect(onBrowseMusic).toHaveBeenCalledTimes(1);
  });

  it('opens ranked artists and albums, and starts ranked track playback from Home Top Rated', async () => {
    const onOpenArtist = vi.fn();
    const onOpenAlbum = vi.fn();
    const onPlayTrack = vi.fn();
    const rankedTrack = {
      id: '71',
      file_path: 'ranked.mp3',
      file_name: 'ranked.mp3',
      file_size: null,
      format: 'mp3',
      duration: 201,
      bitrate: null,
      sample_rate: null,
      channels: null,
      title: 'Ranked Track',
      artist: 'Ranked Artist',
      album: 'Ranked Album',
      library_name: null,
      track_number: null,
      disc_number: null,
      year: null,
      genre: null,
      composer: null,
      comment: null,
      bpm: null,
      scanned_at: '2026-03-22 12:00:00',
      rating: 4.5,
    };
    apiMock.homeTopRated.mockResolvedValue({
      artists: [{ id: '5', name: 'Boards of Canada', track_count: 12, album_count: 3, rating: 5 }],
      albums: [{ id: '6', title: 'Music Has the Right to Children', artist: 'Boards of Canada', album_artist: 'Boards of Canada', track_count: 18, rating: 4.5 }],
      tracks: [rankedTrack],
    });

    render(
      <HomeView
        stats={STATS}
        refreshKey={0}
        onOpenAlbum={onOpenAlbum}
        onOpenArtist={onOpenArtist}
        onOpenGenre={() => {}}
        onBrowseMusic={() => {}}
        onOpenPlaylist={() => {}}
        onPlayTrack={onPlayTrack}
        onOpenPlaylists={() => {}}
        onPlayPlaylist={() => {}}
      />,
    );

    await waitFor(() => expect(apiMock.homeTopRated).toHaveBeenCalledWith(3));

    fireEvent.click(screen.getByRole('button', { name: 'Open artist Boards of Canada' }));
    expect(onOpenArtist).toHaveBeenCalledWith(expect.objectContaining({ id: '5', name: 'Boards of Canada' }));

    fireEvent.click(screen.getByRole('button', { name: 'Open album Music Has the Right to Children' }));
    expect(onOpenAlbum).toHaveBeenCalledWith(expect.objectContaining({ id: '6', title: 'Music Has the Right to Children' }));

    fireEvent.click(screen.getByRole('button', { name: 'Play ranked track Ranked Track' }));
    expect(onPlayTrack).toHaveBeenCalledWith(rankedTrack, [rankedTrack]);
  });

  it('shows the Top Rated empty state when the user has no ratings yet', async () => {
    apiMock.homeTopRated.mockResolvedValue({ artists: [], albums: [], tracks: [] });

    renderHome();

    await waitFor(() => expect(apiMock.homeTopRated).toHaveBeenCalledWith(3));
    await waitFor(() => expect(screen.getByText('Rate some artists, albums, or tracks to build your rankings')).toBeInTheDocument());
  });

  it('leads with the last played album: opens it, plays it in order and shuffled', async () => {
    const onPlayTrack = vi.fn();
    const onOpenAlbum = vi.fn();
    const albumTracks = [{ id: 't1', title: 'One' }, { id: 't2', title: 'Two' }, { id: 't3', title: 'Three' }];
    apiMock.recentlyPlayed.mockResolvedValue([
      { id: 'r0', title: 'Loose single', file_name: 'single.mp3', artist: 'Nobody', album: null, album_id: null, last_played_at: '2026-12-13 10:05:00' },
      { id: 'r1', title: 'Insomnia', file_name: 'insomnia.mp3', artist: 'Faithless', album: 'Reverence', album_id: 'alb-9', last_played_at: '2026-12-13 10:00:00' },
    ]);
    apiMock.album.mockResolvedValue({ id: 'alb-9', title: 'Reverence' });
    apiMock.albumTracks.mockResolvedValue(albumTracks);
    render(
      <HomeView
        stats={STATS}
        onOpenAlbum={onOpenAlbum}
        onOpenArtist={() => {}}
        onOpenGenre={() => {}}
        onBrowseMusic={() => {}}
        onOpenPlaylist={() => {}}
        onPlayTrack={onPlayTrack}
        onOpenPlaylists={() => {}}
        onPlayPlaylist={() => {}}
      />,
    );

    const hero = await screen.findByRole('region', { name: 'Continue listening' });
    expect(within(hero).getByText('Faithless')).toBeInTheDocument();
    fireEvent.click(within(hero).getByRole('button', { name: 'Reverence' }));
    await waitFor(() => expect(onOpenAlbum).toHaveBeenCalledWith({ id: 'alb-9', title: 'Reverence' }));
    expect(apiMock.album).toHaveBeenCalledWith('alb-9');

    fireEvent.click(within(hero).getByRole('button', { name: 'Play album' }));
    await waitFor(() => expect(onPlayTrack).toHaveBeenCalledWith(albumTracks[0], albumTracks));
    expect(apiMock.albumTracks).toHaveBeenCalledWith('alb-9');

    fireEvent.click(within(hero).getByRole('button', { name: 'Shuffle' }));
    await waitFor(() => expect(onPlayTrack).toHaveBeenCalledTimes(2));
    const [first, queue] = onPlayTrack.mock.calls[1];
    expect(queue).toHaveLength(3);
    expect([...queue].map((t: { id: string }) => t.id).sort()).toEqual(['t1', 't2', 't3']);
    expect(first).toBe(queue[0]);
  });

  it('shows the no-music picture only when the library has no tracks', () => {
    const props = {
      onOpenAlbum: () => {}, onOpenArtist: () => {}, onOpenGenre: () => {}, onBrowseMusic: () => {},
      onOpenPlaylist: () => {}, onPlayTrack: () => {}, onOpenPlaylists: () => {}, onPlayPlaylist: () => {},
    };
    const view = render(<HomeView stats={{ ...STATS, total_tracks: 0 }} {...props} />);
    expect(screen.getByRole('img', { name: 'No music in your library. How sad!' })).toHaveAttribute('src', '/no_music.webp');
    expect(screen.getByText('Add a library and run a scan.')).toBeInTheDocument();
    expect(screen.queryByTestId('home-bento')).toBeNull();

    view.rerender(<HomeView stats={STATS} {...props} />);
    expect(screen.queryByTestId('home-no-music')).toBeNull();
    view.rerender(<HomeView stats={null} {...props} />);
    expect(screen.queryByTestId('home-no-music')).toBeNull();
  });

  it('has no hero without plays or albums, and View all opens Browse', async () => {
    const onBrowseMusic = vi.fn();
    renderHome(undefined, undefined, 0, onBrowseMusic);
    await waitFor(() => expect(apiMock.recentlyPlayed).toHaveBeenCalled());
    expect(screen.queryByRole('region', { name: 'Continue listening' })).toBeNull();
    expect(screen.queryByRole('region', { name: 'New in your library' })).toBeNull();
    fireEvent.click(await screen.findByRole('button', { name: 'View all' }));
    expect(onBrowseMusic).toHaveBeenCalled();
  });

  it('refetches recent albums when the home refresh key changes', async () => {
    apiMock.latestAlbums
      .mockResolvedValueOnce([])
      .mockResolvedValueOnce([
        {
          id: '11',
          title: 'Fresh Arrival',
          artist: 'New Artist',
          album_artist: 'New Artist',
          year: 2026,
          genre: 'Rock',
          track_count: 8,
          total_duration: 1800,
          added_at: '2026-03-19 10:00:00',
          latest_scanned_at: '2026-03-19 10:00:00',
        },
      ]);

    const view = renderHome(undefined, undefined, 0);

    await waitFor(() => expect(screen.getByText('No albums yet')).toBeInTheDocument());
    expect(apiMock.latestAlbums).toHaveBeenCalledTimes(1);

    view.rerender(
      <HomeView
        stats={STATS}
        refreshKey={1}
        onOpenAlbum={() => {}}
        onOpenArtist={() => {}}
        onOpenGenre={() => {}}
        onBrowseMusic={() => {}}
        onOpenPlaylist={() => {}}
        onPlayTrack={() => {}}
        onOpenPlaylists={() => {}}
        onPlayPlaylist={() => {}}
      />,
    );

    await waitFor(() => expect(apiMock.latestAlbums).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.getByTitle('Fresh Arrival — New Artist')).toBeInTheDocument());
    // Nothing played yet: the newest album leads the card.
    const hero = screen.getByRole('region', { name: 'New in your library' });
    expect(within(hero).getByRole('button', { name: 'Fresh Arrival' })).toBeInTheDocument();
    expect(within(hero).getByText('New Artist')).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Continue listening' })).toBeNull();
  });

  it('persists collapsed dashboard panes and expands a previously collapsed pane', async () => {
    localStorage.setItem('boogiebox-pane-collapsed-Recent Albums', 'true');
    renderHome();

    expect(screen.getByTitle('Expand')).toBeInTheDocument();
    fireEvent.click(screen.getByTitle('Expand'));
    expect(screen.queryByTitle('Expand')).not.toBeInTheDocument();
    expect(localStorage.getItem('boogiebox-pane-collapsed-Recent Albums')).toBe('false');

    const collapseButtons = screen.getAllByTitle('Collapse');
    expect(collapseButtons).toHaveLength(5);
    for (const button of collapseButtons) fireEvent.click(button);

    expect(screen.getAllByTitle('Expand')).toHaveLength(5);
    expect(localStorage.getItem('boogiebox-pane-collapsed-Genres')).toBe('true');
  });

  it('shows null-stat and rejected-service fallbacks without breaking the dashboard', async () => {
    apiMock.latestAlbums.mockRejectedValue(new Error('albums unavailable'));
    apiMock.homeTopRated.mockRejectedValue(new Error('ratings unavailable'));
    apiMock.homeGenres.mockRejectedValue(new Error('genres unavailable'));
    apiMock.genres.mockRejectedValue(new Error('genres unavailable'));
    apiMock.recentlyPlayed.mockRejectedValue(new Error('history unavailable'));

    renderHome(undefined, undefined, 0, undefined, undefined, null);

    expect(screen.getByText('Recent Albums')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByText('No albums yet')).toBeInTheDocument());
    await waitFor(() => expect(screen.getByText('Rate some artists, albums, or tracks to build your rankings')).toBeInTheDocument());
    await waitFor(() => expect(screen.getByText('No genre data yet')).toBeInTheDocument());
    await waitFor(() => expect(screen.getByText(/No playlists yet/i)).toBeInTheDocument());
  });

  it('handles recent-album hover, unknown artists, empty playback, and successful playback', async () => {
    const onOpenAlbum = vi.fn();
    const onPlayTrack = vi.fn();
    const track = {
      id: 'track-1',
      title: 'Playable',
      file_name: 'playable.mp3',
    };
    apiMock.latestAlbums.mockResolvedValue([
      { id: '11', title: 'Mystery Album', artist: null, album_artist: null },
      { id: '12', title: 'Playable Album', artist: 'Known Artist', album_artist: null },
    ]);
    apiMock.albumTracks
      .mockResolvedValueOnce([])
      .mockResolvedValueOnce([track]);

    render(
      <HomeView
        stats={STATS}
        onOpenAlbum={onOpenAlbum}
        onOpenArtist={() => {}}
        onOpenGenre={() => {}}
        onBrowseMusic={() => {}}
        onOpenPlaylist={() => {}}
        onPlayTrack={onPlayTrack}
        onOpenPlaylists={() => {}}
        onPlayPlaylist={() => {}}
      />,
    );

    const mystery = await screen.findByTitle('Mystery Album — Unknown Artist');
    fireEvent.mouseEnter(mystery);
    fireEvent.click(screen.getByRole('button', { name: 'Play album Mystery Album' }));
    await waitFor(() => expect(apiMock.albumTracks).toHaveBeenCalledWith('11'));
    expect(onPlayTrack).not.toHaveBeenCalled();
    fireEvent.mouseLeave(mystery);
    fireEvent.click(mystery);
    expect(onOpenAlbum).toHaveBeenCalledWith(expect.objectContaining({ id: '11' }));

    const playable = screen.getByTitle('Playable Album — Known Artist');
    fireEvent.mouseEnter(playable);
    fireEvent.click(screen.getByRole('button', { name: 'Play album Playable Album' }));
    await waitFor(() => expect(onPlayTrack).toHaveBeenCalledWith(track, [track]));
  });

  it('handles cancelled, blank, id-less, and rejected Home playlist creation', async () => {
    apiMock.playlists.list.mockResolvedValue([]);
    apiMock.playlists.create
      .mockResolvedValueOnce({ name: 'Missing ID' })
      .mockRejectedValueOnce({});
    const promptSpy = vi.spyOn(window, 'prompt')
      .mockReturnValueOnce(null)
      .mockReturnValueOnce('   ')
      .mockReturnValueOnce('Missing ID')
      .mockReturnValueOnce('Rejected');
    renderHome();
    const create = await screen.findByRole('button', { name: 'Create playlist from home' });

    fireEvent.click(create);
    fireEvent.click(create);
    expect(apiMock.playlists.create).not.toHaveBeenCalled();
    fireEvent.click(create);
    expect(await screen.findByText('Could not create playlist')).toBeInTheDocument();
    fireEvent.click(create);
    expect(await screen.findByText('Could not create playlist')).toBeInTheDocument();
    promptSpy.mockRestore();
  });
});

