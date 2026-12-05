import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import AlbumEditionsReport from './AlbumEditionsReport';

const { apiMock } = vi.hoisted(() => ({ apiMock: { editionsPreview: vi.fn() } }));
vi.mock('../api', () => ({ api: apiMock }));

describe('AlbumEditionsReport', () => {
  beforeEach(() => apiMock.editionsPreview.mockReset());

  it('lists the albums that would split and the edition groups', async () => {
    apiMock.editionsPreview.mockResolvedValue({
      tracksTotal: 30, tracksWithReleaseId: 20, tracksWithVersion: 1, merges: [], copies: [],
      splits: [{
        albumId: 'al1', title: 'Abbey Road', albumArtist: 'The Beatles', locked: false, untaggedTracks: 0,
        editions: [
          { key: 'mb:a', label: '1987', trackCount: 17, year: 1987 },
          { key: 'mb:b', label: '2019 Remix', trackCount: 1, year: 2019 },
        ],
      }],
      groups: [{
        key: 't:x', albums: [
          { id: 'g1', title: 'Welcome To The Pleasuredome', label: null, year: 1984, trackCount: 11 },
          { id: 'g2', title: 'Welcome To The Pleasuredome (2010 Deluxe)', label: '2010 Deluxe', year: 2010, trackCount: 28 },
        ],
      }],
    });
    render(<AlbumEditionsReport />);
    expect(apiMock.editionsPreview).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Check editions' }));
    expect(await screen.findByText('Albums the next scan would split')).toBeInTheDocument();
    expect(screen.getByText('Abbey Road — The Beatles')).toBeInTheDocument();
    expect(screen.getByText('1987 · 17 tracks')).toBeInTheDocument();
    expect(screen.getByText('2019 Remix · 1 track')).toBeInTheDocument();
    expect(screen.getByText('Edition groups')).toBeInTheDocument();
    expect(screen.getByText('1984 · 11 tracks')).toBeInTheDocument();
    expect(screen.getByText('2010 Deluxe · 28 tracks')).toBeInTheDocument();
    expect(screen.getByTestId('editions-coverage')).toHaveTextContent('20 of 30 tracks have a release id · 1 have a version tag');
    expect(screen.queryByText("Locked, won't split")).toBeNull();
  });

  it('says when a split album is locked and how many untagged tracks stay', async () => {
    const split = (albumId: string, locked: boolean, untaggedTracks: number) => ({
      albumId, title: `Album ${albumId}`, albumArtist: 'A', locked, untaggedTracks,
      editions: [{ key: 'mb:a', label: '1987', trackCount: 3, year: 1987 }, { key: 'mb:b', label: '2019', trackCount: 2, year: 2019 }],
    });
    apiMock.editionsPreview.mockResolvedValue({
      tracksTotal: 12500, tracksWithReleaseId: 1205, tracksWithVersion: 0, merges: [], copies: [], groups: [],
      splits: [split('1', true, 2), split('2', false, 1)],
    });
    render(<AlbumEditionsReport />);
    fireEvent.click(screen.getByRole('button', { name: 'Check editions' }));
    expect(await screen.findByText("Locked, won't split")).toBeInTheDocument();
    expect(screen.getByText('2 untagged tracks stay with the first edition')).toBeInTheDocument();
    expect(screen.getByText('1 untagged track stays with the first edition')).toBeInTheDocument();
    expect(screen.getByTestId('editions-coverage')).toHaveTextContent(`${(1205).toLocaleString()} of ${(12500).toLocaleString()} tracks`);
  });

  it('lists the albums that would merge, locked rows and duplicate copies', async () => {
    apiMock.editionsPreview.mockResolvedValue({
      tracksTotal: 9, tracksWithReleaseId: 0, tracksWithVersion: 0, splits: [], groups: [],
      merges: [
        {
          key: 'madben kosme|escape', albums: [
            { id: 'm1', title: 'Escape', albumArtist: 'Madben & Kosme', trackCount: 2, locked: false, survivor: true },
            { id: 'm2', title: 'Escape', albumArtist: 'Madben, Kosme', trackCount: 1, locked: false, survivor: false },
          ],
        },
        {
          key: 'y|kept', albums: [
            { id: 'k1', title: 'Kept', albumArtist: 'Y', trackCount: 1, locked: false, survivor: false },
            { id: 'k2', title: 'Kept!', albumArtist: 'Y', trackCount: 1, locked: true, survivor: false },
          ],
        },
      ],
      copies: [{
        albumId: 'f1', albumTitle: 'Fantasy, Vol 5', albumArtist: 'Michael A', discNumber: 1, trackNumber: 2,
        title: 'Deep', copies: [
          { trackId: 't1', format: 'FLAC', folder: String.raw`\\nas\Music\Michael A\Fantasy`, duration: 300, preferred: true },
          { trackId: 't2', format: 'MP3', folder: '/music/mp3/Michael A/Fantasy (MP3)', duration: 301, preferred: false },
        ],
      }],
    });
    render(<AlbumEditionsReport />);
    fireEvent.click(screen.getByRole('button', { name: 'Check editions' }));
    expect(await screen.findByText('Albums the next scan would merge')).toBeInTheDocument();
    expect(screen.getByText('Escape — Madben & Kosme · 2 tracks')).toBeInTheDocument();
    expect(screen.getByText('Escape — Madben, Kosme · 1 track')).toBeInTheDocument();
    expect(screen.getByText("Kept! — Y · 1 track · Locked, won't merge")).toBeInTheDocument();
    expect(screen.getByText('Duplicate copies')).toBeInTheDocument();
    expect(screen.getByText('1 track has more than one copy')).toBeInTheDocument();
    expect(screen.getByText('2. Deep')).toBeInTheDocument();
    expect(screen.getByText('FLAC · Michael A/Fantasy · Preferred')).toBeInTheDocument();
    expect(screen.getByText('MP3 · Michael A/Fantasy (MP3)')).toBeInTheDocument();
    expect(screen.queryByText('No albums would change.')).toBeNull();
  });

  it('says when nothing would change', async () => {
    apiMock.editionsPreview.mockResolvedValue({ tracksTotal: 3, tracksWithReleaseId: 0, tracksWithVersion: 0, splits: [], merges: [], groups: [], copies: [] });
    render(<AlbumEditionsReport />);
    fireEvent.click(screen.getByRole('button', { name: 'Check editions' }));
    expect(await screen.findByRole('status')).toHaveTextContent('No albums would change.');
  });
});
