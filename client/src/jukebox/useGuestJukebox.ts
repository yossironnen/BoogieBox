/**
 * A guest's connection to the jukebox: joining, and a live copy of what the page shows.
 */

import { useCallback, useEffect, useRef, useState } from 'react';
import { guestApi, GuestError } from './guestApi';
import type { GuestState } from './jukeboxTypes';

const RETRY_MS = 3000;

export type GuestPhase =
  | 'loading'
  /** A scanned code, not used yet. */
  | 'join'
  | 'in'
  /** Opened without a code. */
  | 'scan'
  | 'ended'
  /** Not on the home network. */
  | 'outside';

function scannedCode(): string {
  return window.location.hash.slice(1).trim();
}

export interface GuestJukebox {
  phase: GuestPhase;
  state: GuestState | null;
  join: (name: string) => Promise<void>;
  /** Call with an error of any request: notices that the jukebox is over. */
  failed: (error: unknown) => string;
  refresh: () => void;
}

export function useGuestJukebox(): GuestJukebox {
  const [phase, setPhase] = useState<GuestPhase>(() => (scannedCode() ? 'join' : 'loading'));
  const [state, setState] = useState<GuestState | null>(null);
  const phaseRef = useRef(phase);
  phaseRef.current = phase;

  const failed = useCallback((error: unknown): string => {
    if (error instanceof GuestError) {
      const next: GuestPhase | null = error.code === 'ended' || error.code === 'disabled' ? 'ended'
        : error.code === 'not_joined' ? 'scan'
        : error.code === 'not_on_network' ? 'outside'
        : null;
      if (next) setPhase(next);
      return error.message;
    }
    return 'Network request failed';
  }, []);

  const load = useCallback(async () => {
    try {
      const next = await guestApi.state();
      setState(next);
      if (phaseRef.current !== 'join') setPhase('in');
    } catch (error) {
      failed(error);
    }
  }, [failed]);

  // Another code scanned in the same tab.
  useEffect(() => {
    const onHash = () => { if (scannedCode()) setPhase('join'); };
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  }, []);

  useEffect(() => {
    if (phase !== 'loading') return undefined;
    void load();
    const retry = setInterval(() => void load(), RETRY_MS);
    return () => clearInterval(retry);
  }, [load, phase]);

  useEffect(() => {
    if (phase !== 'in') return undefined;
    let source: EventSource | null = null;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let over = false;
    const open = () => {
      const stream = new EventSource(guestApi.eventsUrl, { withCredentials: true });
      source = stream;
      stream.addEventListener('state', (message) => {
        try { setState(JSON.parse((message as MessageEvent<string>).data) as GuestState); } catch { /* malformed frame */ }
      });
      stream.addEventListener('ended', () => { stream.close(); setPhase('ended'); });
      stream.onerror = () => {
        // The browser reconnects by itself unless the server refused. The state says why.
        if (stream.readyState !== EventSource.CLOSED || over) return;
        void load();
        if (!timer) timer = setTimeout(() => { timer = null; if (!over) open(); }, RETRY_MS);
      };
    };
    open();
    // A phone that slept may hold a dead stream without knowing it.
    const onVisible = () => {
      if (document.hidden) return;
      source?.close();
      if (timer) { clearTimeout(timer); timer = null; }
      void load();
      open();
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      over = true;
      source?.close();
      if (timer) clearTimeout(timer);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, [load, phase]);

  const join = useCallback(async (name: string) => {
    await guestApi.join(scannedCode(), name);
    // The pass is in a cookie now. Without the code in the address, a reload goes straight back in.
    window.history.replaceState(null, '', window.location.pathname);
    setPhase('loading');
  }, []);

  return { phase, state, join, failed, refresh: () => void load() };
}
