/**
 * Tests the metadata source order setting (Settings → Integrations, ADR-0016).
 */

import React from 'react';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import ProviderOrderSetting from './ProviderOrderSetting';
import type { ProviderOrderStatus } from '../types';

const { apiMock } = vi.hoisted(() => ({
  apiMock: {
    integrations: { providerOrder: vi.fn() },
    settings: { update: vi.fn() },
    radioMetadataStatus: vi.fn(),
  },
}));

vi.mock('../api', () => ({ api: apiMock }));

function status(mode: 'auto' | 'custom', covers = ['coverartarchive', 'deezer', 'discogs']): ProviderOrderStatus {
  const names: Record<string, string> = {
    coverartarchive: 'Cover Art Archive', deezer: 'Deezer', discogs: 'Discogs', musicbrainz: 'MusicBrainz',
    spotify: 'Spotify', theaudiodb: 'TheAudioDB',
  };
  const provider = (id: string) => ({
    id, name: names[id], needsKey: id === 'discogs' || id === 'spotify',
    status: (id === 'discogs' || id === 'spotify' ? 'needs_key' : 'ready') as 'ready' | 'needs_key',
  });
  return {
    mode,
    kinds: [
      { key: 'albumCovers', providers: covers.map(provider), defaultOrder: ['coverartarchive', 'deezer', 'discogs'] },
      { key: 'albumDetails', providers: ['musicbrainz', 'discogs', 'spotify'].map(provider), defaultOrder: ['musicbrainz', 'discogs', 'spotify'] },
      { key: 'artistPhotos', providers: ['deezer', 'theaudiodb', 'discogs', 'spotify'].map(provider), defaultOrder: ['deezer', 'theaudiodb', 'discogs', 'spotify'] },
    ],
  };
}

function savedOrder(call = 0) {
  return JSON.parse(apiMock.settings.update.mock.calls[call][0].metadataProviderOrder);
}

describe('ProviderOrderSetting', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    apiMock.settings.update.mockResolvedValue({ ok: true });
    apiMock.radioMetadataStatus.mockResolvedValue({ albumDetailsChecked: 0, albumDetailsTotal: 0 });
  });

  it('shows the recommended order read-only in automatic mode and marks sources that are not set up', async () => {
    apiMock.integrations.providerOrder.mockResolvedValue(status('auto'));
    render(<ProviderOrderSetting />);

    const covers = await screen.findByLabelText('Album covers');
    const rows = within(covers).getAllByRole('listitem').map((li) => li.textContent);
    expect(rows[0]).toContain('Cover Art Archive');
    expect(rows[2]).toContain('Discogs');
    expect(rows[2]).toContain('Not set up');
    expect(screen.queryByRole('button', { name: /Move .* up/ })).not.toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'Automatic' })).toHaveAttribute('aria-checked', 'true');
    expect(screen.queryByText(/albums looked up/)).not.toBeInTheDocument();
  });

  it('shows how many albums the details pass has looked up', async () => {
    apiMock.integrations.providerOrder.mockResolvedValue(status('auto'));
    apiMock.radioMetadataStatus.mockResolvedValue({ albumDetailsChecked: 120, albumDetailsTotal: 415 });
    render(<ProviderOrderSetting />);
    expect(await screen.findByText(/Album details: 120 of 415 albums looked up/)).toHaveTextContent('(28%)');
  });

  it('switches to a custom order and saves a move', async () => {
    apiMock.integrations.providerOrder.mockResolvedValueOnce(status('auto')).mockResolvedValue(status('custom'));
    render(<ProviderOrderSetting />);

    fireEvent.click(await screen.findByRole('radio', { name: 'Custom order' }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledTimes(1));
    expect(savedOrder(0)).toMatchObject({ mode: 'custom', albumCovers: ['coverartarchive', 'deezer', 'discogs'] });

    const covers = await screen.findByLabelText('Album covers');
    fireEvent.click(await within(covers).findByRole('button', { name: 'Move Discogs up' }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledTimes(2));
    expect(savedOrder(1).albumCovers).toEqual(['coverartarchive', 'discogs', 'deezer']);
    expect(within(covers).getByRole('button', { name: 'Move Cover Art Archive up' })).toBeDisabled();
  });

  it('resets a custom order and goes back to automatic', async () => {
    apiMock.integrations.providerOrder.mockResolvedValue(status('custom', ['discogs', 'deezer', 'coverartarchive']));
    render(<ProviderOrderSetting />);

    fireEvent.click(await screen.findByRole('button', { name: 'Reset to recommended order' }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledTimes(1));
    expect(savedOrder(0)).toMatchObject({ mode: 'custom', albumCovers: ['coverartarchive', 'deezer', 'discogs'] });

    fireEvent.click(screen.getByRole('radio', { name: 'Automatic' }));
    await waitFor(() => expect(apiMock.settings.update).toHaveBeenCalledTimes(2));
    expect(savedOrder(1)).toEqual({ mode: 'auto' });
  });

  it('compact mode has arrows but no drag handles, and shows a save error', async () => {
    apiMock.integrations.providerOrder.mockResolvedValue(status('custom'));
    apiMock.settings.update.mockRejectedValue(new Error('Not allowed'));
    render(<ProviderOrderSetting compact />);

    const details = await screen.findByLabelText('Album details');
    expect(within(details).getAllByRole('listitem')[0]).not.toHaveAttribute('draggable', 'true');
    fireEvent.click(within(details).getByRole('button', { name: 'Move Discogs up' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Not allowed');
  });
});
