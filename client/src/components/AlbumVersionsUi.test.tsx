import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { EditionLabel, OtherVersionsStrip, PinVersionButton, VersionsBadge, VersionsChip, useAlbumVersions } from './AlbumVersionsUi';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    albumVersions: vi.fn(),
    pinAlbumVersion: vi.fn(),
    unpinAlbumVersion: vi.fn(),
    albumArtUrl: vi.fn((id: string, size: number) => `/api/albums/${id}/art?size=${size}`),
  },
}));
vi.mock('../api', () => ({ api: apiMock }));

const versions = [
  { id: 'o', title: 'Welcome To The Pleasuredome', label: null, year: 1984, trackCount: 11, format: 'MP3' },
  { id: 'd', title: 'Welcome To The Pleasuredome (2010 Deluxe)', label: '2010 Deluxe', year: 2010, trackCount: 28, format: 'FLAC' },
];

describe('versions badges and label', () => {
  it('shows "{n} versions" only for grouped cards', () => {
    const { rerender } = render(<VersionsBadge count={3} />);
    expect(screen.getByTestId('versions-badge')).toHaveTextContent('3 versions');
    rerender(<VersionsBadge count={1} />);
    expect(screen.queryByTestId('versions-badge')).toBeNull();
    rerender(<VersionsChip count={2} />);
    expect(screen.getByTestId('versions-chip')).toHaveTextContent('2 versions');
  });

  it('shows the edition label when there is one', () => {
    const { rerender } = render(<EditionLabel label="2010 Deluxe" />);
    expect(screen.getByTestId('edition-label')).toHaveTextContent('2010 Deluxe');
    rerender(<EditionLabel label={null} />);
    expect(screen.queryByTestId('edition-label')).toBeNull();
  });
});

describe('OtherVersionsStrip', () => {
  it('lists every version, marks the current one and opens another', () => {
    const onOpen = vi.fn();
    render(<OtherVersionsStrip current="d" versions={versions} onOpen={onOpen} />);
    expect(screen.getByText('Other versions')).toBeInTheDocument();
    expect(screen.getByText('1984 · 11 tracks')).toBeInTheDocument();
    expect(screen.getByText('2010 Deluxe · 2010 · 28 tracks')).toBeInTheDocument();
    const current = screen.getByRole('button', { current: true });
    fireEvent.click(current);
    expect(onOpen).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText('Welcome To The Pleasuredome'));
    expect(onOpen).toHaveBeenCalledWith(versions[0]);
  });

  it('shows nothing for an album with one version', () => {
    const { container } = render(<OtherVersionsStrip current="o" versions={[versions[0]]} onOpen={vi.fn()} />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe('pinning a version', () => {
  beforeEach(() => {
    apiMock.albumVersions.mockReset();
    apiMock.pinAlbumVersion.mockReset();
    apiMock.unpinAlbumVersion.mockReset();
  });

  function Harness() {
    const { versions: loaded, togglePin } = useAlbumVersions('d');
    if (!loaded) return null;
    return <PinVersionButton pinned={loaded.pinned} onToggle={() => { void togglePin(); }} />;
  }

  it('switches between "Show this version first" and "Stop showing this version first"', async () => {
    apiMock.albumVersions.mockResolvedValue({ label: '2010 Deluxe', originalYear: 1984, pinned: false, versions });
    apiMock.pinAlbumVersion.mockResolvedValue({ pinned: true });
    apiMock.unpinAlbumVersion.mockResolvedValue({ pinned: false });
    render(<Harness />);
    const button = await screen.findByRole('button', { name: 'Show this version first' });
    await act(async () => { fireEvent.click(button); });
    expect(apiMock.pinAlbumVersion).toHaveBeenCalledWith('d');
    const unpin = await screen.findByRole('button', { name: 'Stop showing this version first' });
    await act(async () => { fireEvent.click(unpin); });
    await waitFor(() => expect(apiMock.unpinAlbumVersion).toHaveBeenCalledWith('d'));
    expect(await screen.findByRole('button', { name: 'Show this version first' })).toBeInTheDocument();
  });
});
