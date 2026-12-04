import { fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { ArtistCredits, CreditedTrack } from '../types';
import { ArtistCreditsSection, creditsForPage } from './ArtistCreditsSection';
import { ArtistChooser } from './ArtistChooser';

function track(id: string, title: string, roles: CreditedTrack['roles']): CreditedTrack {
  return {
    id, title, roles, file_name: `${id}.mp3`, file_size: 1, format: 'mp3', duration: 125, bitrate: null,
    sample_rate: null, channels: null, artist: 'Daft Punk feat. Nile Rodgers', album: 'RAM', library_name: null,
    track_number: 1, disc_number: 1, year: 2013, genre: null, composer: null, comment: null, bpm: null, scanned_at: '',
    artists: [{ id: 'dp', name: 'Daft Punk', role: 'main' }, { id: 'nr', name: 'Nile Rodgers', role: 'featured' }],
  };
}

const credits: ArtistCredits = {
  counts: { featured: 1, composer: 2, producer: 1 },
  performed_tracks: 3,
  tracks: [
    track('t1', 'Get Lucky', ['featured', 'composer']),
    track('t2', 'Lose Yourself', ['composer']),
    track('t3', 'Let\'s Dance', ['producer']),
  ],
};

describe('ArtistCreditsSection', () => {
  it('offers pills only for roles shown on artist pages and filters by them', () => {
    const { tracks, roles } = creditsForPage(credits);
    expect(roles).toEqual(['featured', 'composer']);
    expect(tracks.map((t) => t.id)).toEqual(['t1', 't2']);

    const onPlay = vi.fn();
    render(<ArtistCreditsSection credits={credits} onPlay={onPlay} />);
    const tabs = within(screen.getByRole('tablist', { name: 'Credit roles' })).getAllByRole('tab');
    expect(tabs.map((t) => t.textContent)).toEqual(['All2', 'Featured1', 'Composer2']);
    expect(screen.queryByText('Let\'s Dance')).not.toBeInTheDocument();

    fireEvent.click(tabs[1]);
    expect(screen.getAllByRole('row')).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: 'Play these credits' }));
    expect(onPlay).toHaveBeenCalledWith([expect.objectContaining({ id: 't1' })], 0);
  });

  it('links every credited artist and plays from a row', () => {
    const onPlay = vi.fn();
    const onOpenArtist = vi.fn();
    render(<ArtistCreditsSection credits={credits} onPlay={onPlay} onOpenArtist={onOpenArtist} />);
    fireEvent.click(screen.getAllByRole('button', { name: 'Open artist Nile Rodgers' })[0]);
    expect(onOpenArtist).toHaveBeenCalledWith({ id: 'nr', name: 'Nile Rodgers', role: 'featured' });
    expect(onPlay).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText('Lose Yourself'));
    expect(onPlay).toHaveBeenCalledWith(expect.any(Array), 1);
  });

  it('renders nothing when the artist has no credits to show', () => {
    const { container } = render(<ArtistCreditsSection credits={{ counts: {}, performed_tracks: 0, tracks: [] }} onPlay={vi.fn()} />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe('ArtistChooser', () => {
  it('lists the artists with their roles, the album, and closes on Escape', () => {
    const onChoose = vi.fn();
    const onClose = vi.fn();
    const onOpenAlbum = vi.fn();
    render(
      <ArtistChooser
        artists={[{ id: 'dp', name: 'Daft Punk', role: 'main' }, { id: 'nr', name: 'Nile Rodgers', role: 'featured' }]}
        album={{ title: 'RAM', onOpen: onOpenAlbum }}
        onChoose={onChoose}
        onClose={onClose}
      />,
    );
    const items = screen.getAllByRole('menuitem');
    expect(items.map((i) => i.textContent)).toEqual(['Daft PunkMain', 'Nile RodgersFeatured', 'RAMAlbum']);
    fireEvent.click(items[1]);
    expect(onChoose).toHaveBeenCalledWith({ id: 'nr', name: 'Nile Rodgers', role: 'featured' });
    expect(onClose).toHaveBeenCalled();
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(2);
  });
});
