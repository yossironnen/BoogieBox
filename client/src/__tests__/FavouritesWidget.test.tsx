/**
 * Home → Favourites widget: favourite songs show their album art.
 */

import React from 'react';
import { render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import FavouritesWidget, { countLabel } from '../components/FavouritesWidget';
import { favouritesStore } from '../favourites';
import type { ClientEntityId } from '../types';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    albumArtUrl: vi.fn((albumId: ClientEntityId, size: number) => `/api/albums/${albumId}/art?size=${size}`),
    favourites: { ids: vi.fn(), list: vi.fn() },
  },
}));

vi.mock('../api', () => ({ api: apiMock }));

describe('FavouritesWidget', () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    apiMock.favourites.ids.mockResolvedValue({ tracks: ['t1', 't2'], albums: [], artists: [] });
    apiMock.favourites.list.mockResolvedValue({
      artists: [],
      albums: [],
      tracks: [
        { id: 't1', title: 'Knight On The Town', artist: 'Kula Shaker', album_id: 'al-1', file_name: 'a.mp3' },
        { id: 't2', title: 'Loose Song', artist: 'Nobody', album_id: null, file_name: 'b.mp3' },
      ],
    });
    await favouritesStore.load(true);
  });

  it('shows the album art left of each favourite song, and a placeholder without an album', async () => {
    render(<FavouritesWidget onOpenAlbum={vi.fn()} onPlayTrack={vi.fn()} onOpenFavourites={vi.fn()} />);

    const title = await screen.findByText('Knight On The Town');
    const row = title.parentElement!.parentElement as HTMLElement;
    const art = row.querySelector('img');
    expect(art).not.toBeNull();
    expect(art!.getAttribute('src')).toBe('/api/albums/al-1/art?size=300');
    // Play button, then art, then the title.
    expect(row.children[1].contains(art)).toBe(true);

    const loose = (await screen.findByText('Loose Song')).parentElement!.parentElement as HTMLElement;
    await waitFor(() => expect(loose.querySelector('img')).toBeNull());
    expect(loose.querySelector('svg circle')).not.toBeNull();
    expect(screen.getByText('2 songs')).toBeInTheDocument();
    expect(screen.getByText('0 albums')).toBeInTheDocument();
  });

  it('uses the singular for one', () => {
    expect(countLabel(1, 'song')).toBe('1 song');
    expect(countLabel(0, 'album')).toBe('0 albums');
    expect(countLabel(1200, 'artist')).toBe(`${(1200).toLocaleString()} artists`);
  });
});
