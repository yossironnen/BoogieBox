/**
 * Requests of the guest page. Kept apart from `api.ts`, so the page loads none of the signed-in app.
 */

import type { GuestRequestStatus, GuestState, JukeboxSong } from './jukeboxTypes';

const BASE = `${import.meta.env.VITE_API_URL || ''}/api/jukebox/guest`;

export class GuestError extends Error {
  constructor(message: string, readonly status: number, readonly code: string | null) {
    super(message);
    this.name = 'GuestError';
  }
}

async function request<T>(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const res = await fetch(`${BASE}${path}`, {
    method,
    credentials: 'include',
    signal,
    ...(body === undefined ? {} : { headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }),
  });
  const data = await res.json().catch(() => null) as (T & { error?: string; code?: string }) | null;
  if (!res.ok || data == null) throw new GuestError(data?.error ?? `Server error ${res.status}`, res.status, data?.code ?? null);
  return data;
}

export const guestApi = {
  join: (code: string, name: string) => request<{ ok: boolean }>('POST', '/join', { code, name }),
  state: () => request<GuestState>('GET', '/state'),
  search: (q: string, signal: AbortSignal) =>
    request<{ songs: JukeboxSong[] }>('GET', `/search?q=${encodeURIComponent(q)}`, undefined, signal),
  ask: (trackId: string) => request<{ status: GuestRequestStatus }>('POST', '/requests', { trackId }),
  withdraw: (requestId: string) => request<{ ok: boolean }>('DELETE', `/requests/${encodeURIComponent(requestId)}`),
  eventsUrl: `${BASE}/events`,
  artUrl: (albumId: string) => `${BASE}/art/${encodeURIComponent(albumId)}`,
};
