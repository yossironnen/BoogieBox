import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import type { Album, Artist, Playlist, Track } from '../types';
import MobileRecapView from '../mobile/views/MobileRecapView';
import { PLAY_TOP_SONGS, SAVE_IMAGE } from './RecapParts';
import RecapView from './RecapView';
import { NOT_ENOUGH_PLAYS, type Recap, type RecapEntry, type RecapPeriod } from './recap';

function entry(id: string | null, name: string, plays: number, artist: string | null = null): RecapEntry {
  return { id, name, artist, albumId: id && `al-${id}`, plays, seconds: plays * 200 };
}

function recap(over: Partial<Recap> = {}): Recap {
  const bars = (keys: number[]) => keys.map((key) => ({ key, plays: key === 8 ? 9 : 0, seconds: key === 8 ? 7200 : 0 }));
  return {
    year: 2025, month: null, enough: true, historyFrom: null, plays: 1234, skipped: 5, seconds: 261_720, activeDays: 96,
    longestStreak: 32, newArtists: { count: 7, top: [] },
    artists: [entry('ar1', 'Kate Bush', 156)],
    albums: [entry('al1', 'Reverence', 29, 'Faithless')],
    tracks: [entry('t1', 'The Fog', 6, 'Kate Bush'), entry(null, 'Gone Song', 5, 'Nobody'), entry('t2', 'Egypt', 4, 'Kate Bush')],
    genres: [entry(null, 'Pop', 602)],
    byMonth: bars(Array.from({ length: 12 }, (_, i) => i + 1)),
    byHour: bars(Array.from({ length: 24 }, (_, i) => i)),
    byDecade: [{ key: 1980, plays: 9, seconds: 7200 }],
    ...over,
  };
}

const track = (id: unknown) => ({ id, title: `Title ${id}` }) as Track;

function renderView() {
  const props = { onOpenArtist: vi.fn(), onOpenAlbum: vi.fn(), onPlayTrack: vi.fn() };
  render(<RecapView {...props} />);
  return props;
}

describe('RecapView', () => {
  let get: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    vi.restoreAllMocks();
    vi.spyOn(api.recap, 'periods').mockResolvedValue([{ year: 2025, months: [3, 8] }, { year: 2024, months: [] }]);
    get = vi.spyOn(api.recap, 'get').mockImplementation(async (p: RecapPeriod) => recap(p)) as never;
    vi.spyOn(api, 'track').mockImplementation(async (id) => track(id));
  });

  it('shows the newest year: tiles, lists and charts', async () => {
    renderView();
    expect(await screen.findByText('73 hours')).toBeInTheDocument();
    expect(get).toHaveBeenCalledWith({ year: 2025, month: null });
    for (const text of ['Songs played', 'Days with music', '32 days', 'New artists', 'By month', 'By time of day', '156 plays']) {
      expect(screen.getByText(text)).toBeInTheDocument();
    }
    expect(screen.queryByText(/History starts/)).not.toBeInTheDocument();
    // The highest column is named until one is pointed at.
    const readout = screen.getAllByTestId('recap-readout')[0];
    expect(readout).toHaveTextContent('2 hours 9 plays');
    fireEvent.keyDown(screen.getByRole('group', { name: 'By month' }), { key: 'ArrowLeft' });
    expect(readout).toHaveTextContent('0m 0 plays');
  });

  it('leaves out what a period does not have', async () => {
    get.mockResolvedValue(recap({ newArtists: null, historyFrom: '2025-08-06', byMonth: [], byDecade: [] }));
    renderView();
    expect(await screen.findByText(/^History starts on/)).toBeInTheDocument();
    for (const text of ['New artists', 'By month', 'By decade']) expect(screen.queryByText(text)).not.toBeInTheDocument();
  });

  it('switches to a month and back, and to another year', async () => {
    renderView();
    const months = within(await screen.findByRole('group', { name: '2025' }));
    const [march] = months.getAllByRole('button');
    fireEvent.click(march);
    await waitFor(() => expect(get).toHaveBeenLastCalledWith({ year: 2025, month: 3 }));
    expect(march).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(march);
    await waitFor(() => expect(get).toHaveBeenLastCalledWith({ year: 2025, month: null }));
    fireEvent.click(screen.getByRole('radio', { name: '2024' }));
    await waitFor(() => expect(get).toHaveBeenLastCalledWith({ year: 2024, month: null }));
  });

  it('ignores an answer for a period that was left', async () => {
    let answerSlow: (r: Recap) => void = () => {};
    get.mockImplementation((p: RecapPeriod) => (p.year === 2025
      ? new Promise<Recap>((resolve) => { answerSlow = resolve; })
      : Promise.resolve(recap({ year: 2024, plays: 42 }))));
    renderView();
    fireEvent.click(await screen.findByRole('radio', { name: '2024' }));
    expect(await screen.findByText('42')).toBeInTheDocument();
    answerSlow(recap({ plays: 9999 }));
    await Promise.resolve();
    expect(screen.queryByText('9,999')).not.toBeInTheDocument();
  });

  it('opens artists and albums; music that is gone is not a button', async () => {
    vi.spyOn(api, 'artist').mockResolvedValue({ id: 'ar1' } as unknown as Artist);
    vi.spyOn(api, 'album').mockResolvedValue({ id: 'al1' } as unknown as Album);
    const props = renderView();
    fireEvent.click(await screen.findByRole('button', { name: /Kate Bush.*156 plays/ }));
    await waitFor(() => expect(props.onOpenArtist).toHaveBeenCalledWith({ id: 'ar1' }));
    fireEvent.click(screen.getByRole('button', { name: /Reverence/ }));
    await waitFor(() => expect(props.onOpenAlbum).toHaveBeenCalledWith({ id: 'al1' }));
    fireEvent.click(screen.getByRole('button', { name: /The Fog/ }));
    await waitFor(() => expect(props.onPlayTrack).toHaveBeenCalledWith(track('t1')));
    expect(screen.getByText('Gone Song')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Gone Song/ })).not.toBeInTheDocument();
  });

  it('plays the top songs that still exist', async () => {
    vi.spyOn(api, 'track').mockImplementation(async (id) => {
      if (id === 't1') throw new Error('Not found');
      return track(id);
    });
    const props = renderView();
    await screen.findByText('73 hours');
    fireEvent.click(screen.getByRole('button', { name: PLAY_TOP_SONGS }));
    await waitFor(() => expect(props.onPlayTrack).toHaveBeenCalledWith(track('t2'), [track('t2')]));
  });

  it('saves the top songs under a free name', async () => {
    const create = vi.spyOn(api.playlists, 'create')
      .mockRejectedValueOnce(new Error('A playlist with this name already exists'))
      .mockResolvedValue({ id: 'p1' } as unknown as Playlist);
    const add = vi.spyOn(api.playlists, 'addTracks').mockResolvedValue({});
    renderView();
    await screen.findByText('73 hours');
    fireEvent.click(screen.getByRole('button', { name: 'Save as playlist' }));
    expect(await screen.findByRole('status')).toHaveTextContent('Saved as playlist “Top songs 2025 (2)”.');
    expect(create).toHaveBeenCalledTimes(2);
    expect(add).toHaveBeenCalledWith('p1', ['t1', 't2']);
  });

  it('says when there is too little to show', async () => {
    get.mockResolvedValue(recap({ enough: false }));
    renderView();
    expect(await screen.findByText(NOT_ENOUGH_PLAYS)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: PLAY_TOP_SONGS })).toBeDisabled();
  });

  it('says so too when nothing was ever played', async () => {
    vi.spyOn(api.recap, 'periods').mockResolvedValue([]);
    renderView();
    expect(await screen.findByText(NOT_ENOUGH_PLAYS)).toBeInTheDocument();
    expect(get).not.toHaveBeenCalled();
  });

  it('shows a failed load instead of old numbers', async () => {
    renderView();
    await screen.findByText('73 hours');
    get.mockRejectedValue(new Error('Internal server error'));
    fireEvent.click(screen.getByRole('radio', { name: '2024' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Internal server error');
    expect(screen.queryByText('73 hours')).not.toBeInTheDocument();
  });

  it('offers the shown period as an image to save', async () => {
    renderView();
    const image = await screen.findByRole('link', { name: SAVE_IMAGE });
    expect(image).toHaveAttribute('download');
    const url = (href: string | null) => new URL(href ?? '', 'http://server');
    expect(url(image.getAttribute('href')).pathname).toBe('/api/user/recap/image');
    expect(url(image.getAttribute('href')).searchParams.get('month')).toBeNull();
    fireEvent.click(within(screen.getByRole('group', { name: '2025' })).getAllByRole('button')[0]);
    await waitFor(() => {
      const { searchParams } = url(screen.getByRole('link', { name: SAVE_IMAGE }).getAttribute('href'));
      expect([searchParams.get('year'), searchParams.get('month')]).toEqual(['2025', '3']);
      expect(searchParams.get('clock')).toBeTruthy();
    });
  });

  it('has no image of a period with too little to show', async () => {
    get.mockResolvedValue(recap({ enough: false }));
    renderView();
    await screen.findByText(NOT_ENOUGH_PLAYS);
    expect(screen.queryByRole('link', { name: SAVE_IMAGE })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: SAVE_IMAGE })).toBeDisabled();
  });

  it('works on the phone: period as the title, the same lists and buttons, and a way back', async () => {
    const props = { onBack: vi.fn(), onOpenArtist: vi.fn(), onOpenAlbum: vi.fn(), onPlayTrack: vi.fn() };
    render(<MobileRecapView {...props} />);
    expect(await screen.findByRole('heading', { level: 1, name: '2025' })).toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: /The Fog/ }));
    await waitFor(() => expect(props.onPlayTrack).toHaveBeenCalledWith(track('t1')));
    for (const name of [PLAY_TOP_SONGS, 'Save as playlist']) {
      expect(await screen.findByRole('button', { name })).toBeEnabled();
    }
    expect(screen.getByRole('link', { name: SAVE_IMAGE })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(props.onBack).toHaveBeenCalled();
  });
});
