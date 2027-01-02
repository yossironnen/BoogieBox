import React from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api, RemoteApiError } from '../api';
import type { RemoteEvent } from '../remote/remoteTypes';
import JukeboxPanel, { JukeboxButton } from './JukeboxPanel';
import { guestAddresses, guestLink, isLanAddress } from './jukeboxAddress';
import type { OpenJukebox } from './jukeboxTypes';
import { useJukebox } from './useJukebox';

let emit: (event: RemoteEvent) => void = () => {};
vi.mock('../remote/remoteEvents', () => ({
  subscribeRemoteEvents: (listener: (event: RemoteEvent) => void) => {
    emit = listener;
    return () => { emit = () => {}; };
  },
}));

const OPEN: OpenJukebox = {
  active: true, approve: false, codeNumber: 4, expiresAtMs: 0, guests: [], pending: [],
  urls: ['http://192.168.1.5:3001', 'http://10.0.0.5:3001'],
};
const song = { id: '1', title: 'Angel', artist: 'Massive Attack', album: null, albumId: null, duration: null };

function Host({ udn }: { udn: string | null }) {
  const jukebox = useJukebox(udn);
  return jukebox ? <><JukeboxButton jukebox={jukebox} onClick={() => {}} /><JukeboxPanel jukebox={jukebox} /></> : <p>no jukebox</p>;
}

describe('jukebox addresses', () => {
  it('prefers the address in use when phones can reach it', () => {
    expect(['10.0.0.2', '192.168.1.5', '172.20.0.1'].every(isLanAddress)).toBe(true);
    expect(['localhost', 'nas', '127.0.0.1', '8.8.8.8', '172.32.0.1', '10.0.0'].some(isLanAddress)).toBe(false);
    const urls = ['http://10.0.0.5:3001', 'http://192.168.1.5:3001'];
    expect(guestAddresses({ origin: 'http://192.168.1.5:3001', hostname: '192.168.1.5' }, urls)).toEqual([urls[1], urls[0]]);
    expect(guestAddresses({ origin: 'http://localhost:3001', hostname: 'localhost' }, urls)).toEqual(urls);
    expect(guestLink(urls[0], 'abc')).toBe('http://10.0.0.5:3001/jukebox#abc');
  });
});

describe('JukeboxPanel', () => {
  beforeEach(() => {
    vi.spyOn(api.jukebox, 'get').mockResolvedValue({ active: false });
  });
  afterEach(() => { vi.restoreAllMocks(); });

  it('is not offered when it is switched off or there is no speaker', async () => {
    vi.mocked(api.jukebox.get).mockRejectedValue(new RemoteApiError('Not found', 404, 'disabled', null));
    const { rerender } = render(<Host udn="off" />);
    await waitFor(() => expect(api.jukebox.get).toHaveBeenCalled());
    expect(screen.getByText('no jukebox')).toBeInTheDocument();
    rerender(<Host udn={null} />);
    expect(screen.getByText('no jukebox')).toBeInTheDocument();
  });

  it('starts with approval, shows the code and ends', async () => {
    const opened = { ...OPEN, approve: true };
    vi.spyOn(api.jukebox, 'start').mockImplementation(async () => {
      vi.mocked(api.jukebox.get).mockResolvedValue(opened);
      return { ...opened, code: 'c0de' };
    });
    vi.spyOn(api.jukebox, 'end').mockImplementation(async () => {
      vi.mocked(api.jukebox.get).mockResolvedValue({ active: false });
      return { ok: true };
    });
    render(<Host udn="a" />);
    fireEvent.click(await screen.findByRole('switch', { name: 'Approve each request' }));
    fireEvent.click(screen.getByRole('button', { name: 'Start' }));
    expect(await screen.findByText('Scan to ask for songs')).toBeInTheDocument();
    expect(api.jukebox.start).toHaveBeenCalledWith('a', true);
    const picker = screen.getByRole('combobox', { name: 'Address' });
    expect(picker).toHaveValue('http://192.168.1.5:3001');
    const qr = () => document.querySelector('svg path[fill="#000000"]')?.getAttribute('d');
    const first = qr();
    fireEvent.change(picker, { target: { value: 'http://10.0.0.5:3001' } });
    expect(qr()).not.toBe(first);

    // A new code made elsewhere: this one is dead, so it isn't shown any more.
    vi.mocked(api.jukebox.get).mockResolvedValue({ ...opened, codeNumber: 5 });
    act(() => emit({ type: 'jukebox', udn: 'a' }));
    expect(await screen.findByRole('button', { name: 'Show QR code' })).toBeInTheDocument();
    expect(screen.queryByText('Scan to ask for songs')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'End jukebox' }));
    expect(await screen.findByRole('button', { name: 'Start' })).toBeInTheDocument();
  });

  it('decides requests and blocks guests', async () => {
    vi.mocked(api.jukebox.get).mockResolvedValue({
      ...OPEN,
      approve: true,
      guests: [{ id: 'g1', name: 'Sam', waiting: 2 }, { id: 'g2', name: 'Kim', waiting: 0 }],
      pending: [{ id: 9, guestId: 'g1', name: 'Sam', song }],
    });
    vi.spyOn(api.jukebox, 'decide').mockResolvedValue({ ok: true });
    vi.spyOn(api.jukebox, 'block').mockResolvedValue({ ok: true });
    vi.spyOn(api.jukebox, 'setApprove').mockRejectedValue(new Error('The jukebox has ended'));
    render(<Host udn="b" />);
    const requests = await screen.findByRole('list', { name: 'Requests' });
    expect(requests).toHaveTextContent('Massive Attack · Sam');
    expect(screen.getByRole('button', { name: 'Guest jukebox, 1' })).toBeInTheDocument();
    fireEvent.click(within(requests).getByRole('button', { name: 'Approve Angel' }));
    await waitFor(() => expect(api.jukebox.decide).toHaveBeenCalledWith('b', 9, true));
    const decline = within(requests).getByRole('button', { name: 'Decline Angel' });
    await waitFor(() => expect(decline).toBeEnabled());
    fireEvent.click(decline);
    await waitFor(() => expect(api.jukebox.decide).toHaveBeenCalledWith('b', 9, false));
    const block = screen.getByRole('button', { name: 'Block guest Kim' });
    await waitFor(() => expect(block).toBeEnabled());
    fireEvent.click(block);
    await waitFor(() => expect(api.jukebox.block).toHaveBeenCalledWith('b', 'g2'));
    const approve = screen.getByRole('switch', { name: 'Approve each request' });
    await waitFor(() => expect(approve).toBeEnabled());
    fireEvent.click(approve);
    expect(await screen.findByRole('alert')).toHaveTextContent('The jukebox has ended');
  });
});
