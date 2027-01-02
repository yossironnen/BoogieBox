import React from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import GuestPage from './GuestPage';
import type { GuestState, JukeboxSong } from './jukeboxTypes';

class FakeEventSource {
  static CLOSED = 2;
  static all: FakeEventSource[] = [];
  readyState = 1;
  onerror: (() => void) | null = null;
  private handlers = new Map<string, (event: { data: string }) => void>();
  constructor(readonly url: string) { FakeEventSource.all.push(this); }
  addEventListener(name: string, handler: (event: { data: string }) => void) { this.handlers.set(name, handler); }
  close() { this.readyState = 2; }
  emit(name: string, data: unknown) { act(() => this.handlers.get(name)?.({ data: JSON.stringify(data) })); }
}

const song = (id: string, over: Partial<JukeboxSong> = {}): JukeboxSong => ({
  id, title: `Song ${id}`, artist: 'Tycho', album: 'Dive', albumId: null, duration: 185, ...over,
});
const STATE: GuestState = {
  name: 'Sam', maxWaiting: 3, nowPlaying: song('now'), paused: false,
  upNext: [{ ...song('mine'), mine: true }, { ...song('other'), mine: false }],
  requests: [{ requestId: 'q7', status: 'added', song: song('mine') }],
};

type Reply = { status?: number; body: unknown };
let routes: Record<string, (body: unknown) => Reply>;
let calls: Array<{ key: string; body: unknown }>;

function open(hash = '') {
  window.history.replaceState(null, '', `/jukebox${hash}`);
  return render(<GuestPage />);
}

describe('GuestPage', () => {
  beforeEach(() => {
    FakeEventSource.all = [];
    calls = [];
    localStorage.clear();
    routes = {
      'GET /state': () => ({ body: STATE }),
      'POST /join': () => ({ body: { ok: true } }),
    };
    vi.stubGlobal('EventSource', FakeEventSource);
    vi.stubGlobal('fetch', vi.fn(async (url: string, init: RequestInit = {}) => {
      const key = `${init.method} ${url.replace('/api/jukebox/guest', '')}`;
      const body: unknown = init.body ? JSON.parse(init.body as string) : undefined;
      calls.push({ key, body });
      const reply = routes[key]?.(body) ?? { status: 500, body: { error: `no route ${key}` } };
      return { ok: (reply.status ?? 200) < 400, status: reply.status ?? 200, json: async () => reply.body };
    }));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
    window.history.replaceState(null, '', '/');
  });

  it('joins with the scanned code, then drops it from the address', async () => {
    open('#abc123');
    expect(calls).toHaveLength(0);
    const join = screen.getByRole('button', { name: 'Join' });
    expect(join).toBeDisabled();
    fireEvent.change(screen.getByLabelText('Your name'), { target: { value: ' Sam ' } });
    fireEvent.click(join);
    expect(await screen.findByText('Song now')).toBeInTheDocument();
    expect(calls[0]).toEqual({ key: 'POST /join', body: { code: 'abc123', name: 'Sam' } });
    expect(window.location.hash).toBe('');
    expect(localStorage.getItem('boogiebox.jukeboxName')).toBe('Sam');

    // Coming back: straight in. Another code: the name is filled in.
    act(() => { window.location.hash = '#def456'; window.dispatchEvent(new HashChangeEvent('hashchange')); });
    expect(await screen.findByLabelText('Your name')).toHaveValue('Sam');
  });

  it('shows why joining failed and when the code is over', async () => {
    routes['POST /join'] = () => ({ status: 409, body: { code: 'too_many_guests', error: 'Too many guests' } });
    open('#abc');
    fireEvent.change(screen.getByLabelText('Your name'), { target: { value: 'Sam' } });
    fireEvent.click(screen.getByRole('button', { name: 'Join' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Too many guests');
    routes['POST /join'] = () => ({ status: 410, body: { code: 'ended', error: 'The jukebox has ended' } });
    fireEvent.click(screen.getByRole('button', { name: 'Join' }));
    expect(await screen.findByText('The jukebox has ended')).toBeInTheDocument();
  });

  it.each([
    [401, 'not_joined', 'Scan to ask for songs'],
    [403, 'not_on_network', 'Guests need to be on the same network.'],
    [404, 'disabled', 'The jukebox has ended'],
  ])('explains a %i (%s)', async (status, code, text) => {
    routes['GET /state'] = () => ({ status, body: { code, error: 'x' } });
    open();
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(FakeEventSource.all).toHaveLength(0);
  });

  it('follows the queue and ends with the jukebox', async () => {
    open();
    const next = await screen.findByRole('region', { name: 'Up next' });
    expect(within(next).getAllByRole('listitem')).toHaveLength(2);
    const stream = FakeEventSource.all[0];
    stream.emit('state', { ...STATE, nowPlaying: song('later'), upNext: [], requests: [] });
    expect(screen.getByText('Song later')).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Up next' })).toBeNull();
    stream.emit('ended', {});
    expect(screen.getByText('The jukebox has ended')).toBeInTheDocument();
    expect(stream.readyState).toBe(2);
  });

  it('notices a refused stream', async () => {
    open();
    await screen.findByText('Song now');
    routes['GET /state'] = () => ({ status: 410, body: { code: 'ended', error: 'x' } });
    const stream = FakeEventSource.all[0];
    stream.readyState = 2;
    act(() => stream.onerror?.());
    expect(await screen.findByText('The jukebox has ended')).toBeInTheDocument();
  });

  it('searches, asks and shows what came of it', async () => {
    let searches = 0;
    routes['GET /search?q=so'] = () => {
      searches += 1;
      return searches === 1
        ? { status: 429, body: { code: 'too_many_requests', error: 'Too many requests' } }
        : { body: { songs: [song('1'), song('2'), song('3')] } };
    };
    routes['GET /search?q=zzz'] = () => ({ body: { songs: [] } });
    routes['POST /requests'] = (body) => {
      const id = (body as { trackId: string }).trackId;
      if (id === '1') return { body: { status: 'added' } };
      if (id === '2') return { body: { status: 'waiting' } };
      return { status: 409, body: { code: 'too_many_waiting', error: 'You have 3 songs waiting' } };
    };
    open();
    fireEvent.change(await screen.findByRole('searchbox'), { target: { value: 'so' } });
    const add = await screen.findByRole('button', { name: 'Add Song 1' }, { timeout: 3000 });
    fireEvent.click(add);
    await waitFor(() => expect(add).toBeDisabled());
    const row = (id: string) => screen.getByRole('button', { name: `Add Song ${id}` }).closest('li') as HTMLElement;
    expect(await within(row('1')).findByText('Added')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Add Song 2' }));
    expect(await within(row('2')).findByText('Waiting for the host')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Add Song 3' }));
    expect(await within(row('3')).findByText('You have 3 songs waiting')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add Song 3' })).toBeEnabled();

    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'zzz' } });
    expect(await screen.findByText('No songs found.')).toBeInTheDocument();
  });

  it('takes a request back', async () => {
    routes['DELETE /requests/q7'] = () => ({ status: 404, body: { code: 'not_waiting', error: 'This song is no longer waiting' } });
    open();
    fireEvent.click(await screen.findByRole('button', { name: 'Remove Song mine' }));
    expect(await screen.findByText('This song is no longer waiting')).toBeInTheDocument();
    routes['DELETE /requests/q7'] = () => ({ body: { ok: true } });
    routes['GET /state'] = () => ({ body: { ...STATE, requests: [] } });
    fireEvent.click(screen.getByRole('button', { name: 'Remove Song mine' }));
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Your requests' })).toBeNull());
    expect(screen.queryByText('This song is no longer waiting')).toBeNull();
  });
});
