import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { MobileArtistCredits, MobileArtistStats } from './MobileArtistCredits';
import type { ArtistCredits } from '../../types';

vi.mock('../../api', () => ({ api: { albumArtUrl: vi.fn(() => '/cover.jpg') } }));

const base = {
  file_name: 'x.mp3', file_size: 1, format: 'mp3', duration: 100, bitrate: null, sample_rate: null, channels: null,
  album: 'Album', album_id: 'al', library_name: null, track_number: 1, disc_number: 1, year: null, genre: null,
  composer: null, comment: null, bpm: null, scanned_at: '',
};

const credits: ArtistCredits = {
  counts: { featured: 1, composer: 1 },
  performed_tracks: 4,
  tracks: [
    { ...base, id: 't1', title: 'Guest Spot', artist: 'Other feat. Me', roles: ['featured'] },
    { ...base, id: 't2', title: 'Written', artist: 'Someone', roles: ['composer'] },
  ],
};

describe('MobileArtistCredits', () => {
  it('filters credits by role and plays from a row', () => {
    const onPlay = vi.fn();
    render(<MobileArtistCredits credits={credits} onPlay={onPlay} />);
    expect(screen.getAllByRole('tab').map((t) => t.textContent)).toEqual(['All', 'Featured', 'Composer']);
    fireEvent.click(screen.getByRole('tab', { name: 'Composer' }));
    expect(screen.queryByText('Guest Spot')).not.toBeInTheDocument();
    fireEvent.click(screen.getByText('Written'));
    expect(onPlay).toHaveBeenCalledWith([expect.objectContaining({ id: 't2' })], 0);
  });

  it('shows icon stats including featured-on and written counts', () => {
    render(<MobileArtistStats albums={2} tracks={3} credits={credits} />);
    expect(screen.getByLabelText('4 tracks')).toBeInTheDocument();
    expect(screen.getByLabelText('1 featured on')).toBeInTheDocument();
    expect(screen.getByLabelText('1 written')).toBeInTheDocument();
  });
});
