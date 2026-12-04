import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import ArtistCreditSettings, { creditProgress } from './ArtistCreditSettings';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    creditRules: vi.fn(),
    saveCreditRules: vi.fn(),
    previewCreditRules: vi.fn(),
    libraryCreditSwitches: vi.fn(),
    saveLibraryCreditSwitches: vi.fn(),
    radioMetadataStatus: vi.fn(),
    combinedArtistReview: vi.fn(),
    splitCombinedArtist: vi.fn(),
    keepCombinedArtist: vi.fn(),
  },
}));

vi.mock('../api', () => ({ api: apiMock }));

const libraries = [{ id: 'lib-1', name: 'Music' }] as any;

describe('ArtistCreditSettings', () => {
  beforeEach(() => {
    Object.values(apiMock).forEach((m) => m.mockReset());
    apiMock.creditRules.mockResolvedValue({
      separators: ['feat.', ';'], titleFeat: true, exceptions: ['Simon & Garfunkel'], available: ['feat.', ';', '&'],
    });
    apiMock.saveCreditRules.mockImplementation(async (rules) => rules);
    apiMock.previewCreditRules.mockResolvedValue([
      { text: 'Calvin Harris feat. Rihanna', credits: [{ name: 'Calvin Harris', role: 'main' }, { name: 'Rihanna', role: 'featured' }], kept: null, off: [] },
      { text: 'Skrillex & Diplo', credits: [{ name: 'Skrillex & Diplo', role: 'main' }], kept: null, off: ['&'] },
    ]);
    apiMock.libraryCreditSwitches.mockResolvedValue({ exact: true, matched: false, discogs: false });
    apiMock.saveLibraryCreditSwitches.mockImplementation(async (_id, s) => s);
    apiMock.radioMetadataStatus.mockResolvedValue({
      mode: 'full', keylessEnabled: true, tracksChecked: 0, tracksTotal: 0, artistsTagged: 0, artistsTotal: 0,
      creditRecordingsChecked: 50, creditRecordingsTotal: 200, creditAlbumsChecked: 0, creditAlbumsTotal: 0,
    });
    apiMock.combinedArtistReview.mockResolvedValue([
      { id: 'old-1', name: 'Calvin Harris feat. Rihanna', creditedTo: [{ name: 'Calvin Harris', role: 'main' }, { name: 'Rihanna', role: 'featured' }], rating: 4, favourite: true, locked: false, mergeMaster: false },
    ]);
    apiMock.splitCombinedArtist.mockResolvedValue({ ok: true });
    apiMock.keepCombinedArtist.mockResolvedValue({ ok: true });
  });

  it('toggles separators, edits the never-split list and saves', async () => {
    render(<ArtistCreditSettings libraries={libraries} />);
    const amp = await screen.findByRole('button', { name: '&' });
    expect(amp).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();

    fireEvent.click(amp);
    fireEvent.change(screen.getByLabelText('Filter or add a never-split name'), { target: { value: 'Hall & Oates' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    fireEvent.click(screen.getByRole('button', { name: 'Remove Simon & Garfunkel' }));
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(apiMock.saveCreditRules).toHaveBeenCalledWith({
      separators: ['feat.', ';', '&'], titleFeat: true, exceptions: ['Hall & Oates'],
    }));
    expect(await screen.findByRole('status')).toHaveTextContent('Saved.');
  });

  it('previews names with the unsaved rules', async () => {
    vi.useFakeTimers();
    try {
      render(<ArtistCreditSettings libraries={libraries} />);
      await act(async () => { await Promise.resolve(); await Promise.resolve(); });
      fireEvent.change(screen.getByLabelText('Try an artist name'), { target: { value: 'A x B' } });
      await act(async () => { vi.advanceTimersByTime(300); await Promise.resolve(); });
      expect(apiMock.previewCreditRules).toHaveBeenLastCalledWith(
        expect.objectContaining({ separators: ['feat.', ';'] }),
        expect.arrayContaining(['A x B', 'Calvin Harris feat. Rihanna']),
      );
    } finally {
      vi.useRealTimers();
    }
    const preview = await screen.findByTestId('credit-preview');
    await waitFor(() => expect(preview).toHaveTextContent('& is off'));
  });

  it('saves a library\'s online sources and shows the lookup progress', async () => {
    render(<ArtistCreditSettings libraries={libraries} />);
    const discogs = await screen.findByRole('button', { name: 'Discogs matches' });
    await waitFor(() => expect(discogs).not.toBeDisabled());
    fireEvent.click(discogs);
    await waitFor(() => expect(apiMock.saveLibraryCreditSwitches).toHaveBeenCalledWith('lib-1', { exact: true, matched: false, discogs: true }));
    expect(screen.getByText(/50 of 200 recordings looked up \(25%\)/)).toBeInTheDocument();
    expect(creditProgress(0, 0)).toBeNull();
  });

  it('splits or keeps a combined artist from the review list', async () => {
    render(<ArtistCreditSettings libraries={libraries} />);
    const review = await screen.findByTestId('combined-artist-review');
    expect(review).toHaveTextContent('Favourite');
    fireEvent.click(within(review).getByRole('button', { name: 'Split' }));
    await waitFor(() => expect(apiMock.splitCombinedArtist).toHaveBeenCalledWith('old-1'));
    await waitFor(() => expect(screen.queryByTestId('combined-artist-review')).not.toBeInTheDocument());
  });
});
