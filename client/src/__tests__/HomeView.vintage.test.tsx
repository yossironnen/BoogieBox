import { invalidateHomeData } from '../homeCache';
/**
 * Tests the Home view under the Vintage Record Shop style: sticker stat tiles and
 * Recent Albums drawn as sleeves with a record whose label is a round crop of the cover.
 */

import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import HomeView from '../components/HomeView';
import type { Stats } from '../types';
import { VINTAGE_STYLES, VintageStyleContext } from '../vintageThemes';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    latestAlbums: vi.fn(),
    albumArtUrl: vi.fn((id: string, size: number) => `/api/albums/${id}/art?size=${size}`),
    albumTracks: vi.fn(),
    homeTopRated: vi.fn(),
    homeGenres: vi.fn(),
    genres: vi.fn(),
    recentlyPlayed: vi.fn(),
    userListening: vi.fn(() => Promise.resolve({ days: [], top_artist: null })),
    topPlayedTracks: vi.fn(),
    mostPlayedArtists: vi.fn(),
    scanJobs: { active: vi.fn() },
    playlists: { list: vi.fn(), create: vi.fn() },
    crossfade: { config: vi.fn(), upsertOverride: vi.fn(), removeOverride: vi.fn() },
  },
}));

vi.mock('../api', () => ({ api: apiMock }));

const STATS: Stats = {
  total_tracks: 20,
  total_artists: 5,
  total_albums: 4,
  total_libraries: 1,
  total_hours: 12,
  total_gb: 3.4,
};

function album(id: string, title: string) {
  return { id, title, artist: 'Chromatics', album_artist: 'Chromatics', year: 2026, track_count: 9 };
}

function renderHome(vintage: boolean, style = VINTAGE_STYLES.recordshop) {
  const view = (
    <HomeView
      stats={STATS}
      onOpenAlbum={() => {}}
      onOpenArtist={() => {}}
      onOpenGenre={() => {}}
      onBrowseMusic={() => {}}
      onOpenPlaylist={() => {}}
      onPlayTrack={() => {}}
      onOpenPlaylists={() => {}}
      onPlayPlaylist={() => {}}
    />
  );
  return render(
    vintage
      ? <VintageStyleContext.Provider value={style}>{view}</VintageStyleContext.Provider>
      : view,
  );
}

describe('HomeView — Vintage Record Shop', () => {
  beforeEach(() => {
    invalidateHomeData(true);
    vi.clearAllMocks();
    Object.defineProperty(window, 'matchMedia', {
      writable: true,
      value: vi.fn().mockImplementation((query: string) => ({
        matches: false, media: query, onchange: null,
        addEventListener: vi.fn(), removeEventListener: vi.fn(),
        addListener: vi.fn(), removeListener: vi.fn(), dispatchEvent: vi.fn(),
      })),
    });
    Object.defineProperty(window, 'IntersectionObserver', {
      writable: true,
      configurable: true,
      value: class { observe() {} disconnect() {} unobserve() {} },
    });
    apiMock.latestAlbums.mockResolvedValue([album('1', 'Night Drive')]);
    apiMock.homeTopRated.mockResolvedValue({ artists: [], albums: [], tracks: [] });
    apiMock.homeGenres.mockResolvedValue([]);
    apiMock.genres.mockResolvedValue([]);
    apiMock.recentlyPlayed.mockResolvedValue([]);
    apiMock.topPlayedTracks.mockResolvedValue([]);
    apiMock.mostPlayedArtists.mockResolvedValue([]);
    apiMock.scanJobs.active.mockResolvedValue([]);
    apiMock.playlists.list.mockResolvedValue([]);
    apiMock.crossfade.config.mockResolvedValue({ mode: 'off', duration: 2, source: 'global' });
  });

  it('draws each recent album as a sleeve with a record labelled by a round crop of the cover', async () => {
    const { container } = renderHome(true);
    const tile = await screen.findByTitle(/^Night Drive —/);

    const record = container.querySelector('[data-vintage-record="1"]') as HTMLElement;
    expect(record).not.toBeNull();
    expect(record).toHaveAttribute('aria-hidden', 'true');
    const label = record.querySelector('[data-vintage-record-label]') as HTMLElement;
    expect(label.style.borderRadius).toBe('50%');
    expect(label.querySelector('img')?.getAttribute('src')).toBe('/api/albums/1/art?size=300');
    expect(apiMock.albumArtUrl).toHaveBeenCalledWith('1', 300);

    expect(record.style.transform).toBe('');
    fireEvent.mouseEnter(tile);
    expect(record.style.transform).toBe('translateX(12px)');
  });

  it('Hi-Fi Console: the record rises out of the top', async () => {
    const { container } = renderHome(true, VINTAGE_STYLES.hificonsole);
    const tile = await screen.findByTitle(/^Night Drive —/);

    const record = container.querySelector('[data-vintage-record="1"]') as HTMLElement;
    expect(record.style.top).toBe('-22%');
    fireEvent.mouseEnter(tile);
    expect(record.style.transform).toBe('translateY(-10px)');
  });

  it('keeps the standard look outside Vintage', async () => {
    const { container } = renderHome(false);
    await screen.findByTitle(/^Night Drive —/);

    expect(container.querySelector('[data-vintage-record]')).toBeNull();
  });
});
