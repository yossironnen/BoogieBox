/**
 * The host's side of the guest jukebox on one speaker: its state, kept current by the Play On event stream.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, RemoteApiError } from '../api';
import { subscribeRemoteEvents } from '../remote/remoteEvents';
import type { JukeboxState, OpenJukebox } from './jukeboxTypes';

const REFRESH_MS = 200;

/** Codes this page got. The server hands each one out once, so it is kept until the page is closed. */
const codes = new Map<string, { code: string; number: number }>();

export interface JukeboxControls {
  /** Null while it isn't open. */
  open: OpenJukebox | null;
  /** The code for the QR code; null when it was made on another device or before a reload. */
  code: string | null;
  busy: boolean;
  error: string | null;
  refresh: () => void;
  /** Opens it, or makes a new code for an open one. */
  start: (approve?: boolean) => void;
  end: () => void;
  setApprove: (approve: boolean) => void;
  decide: (requestId: number, approve: boolean) => void;
  block: (guestId: string) => void;
}

/** Controls for the jukebox on `udn`; null when an admin hasn't allowed it or this user can't open one there. */
export function useJukebox(udn: string | null): JukeboxControls | null {
  const [state, setState] = useState<{ udn: string; value: JukeboxState | null } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const udnRef = useRef(udn);
  udnRef.current = udn;
  const seqRef = useRef(0);

  const refresh = useCallback(() => {
    if (!udn) return;
    seqRef.current += 1;
    const seq = seqRef.current;
    const keep = (value: JukeboxState | null) => {
      if (seq === seqRef.current && udnRef.current === udn) setState({ udn, value });
    };
    api.jukebox.get(udn).then(keep).catch((e: unknown) => {
      if (e instanceof RemoteApiError && e.status === 404) keep(null);
    });
  }, [udn]);

  useEffect(() => {
    setError(null);
    if (!udn) return undefined;
    refresh();
    let timer: ReturnType<typeof setTimeout> | null = null;
    const unsubscribe = subscribeRemoteEvents((event) => {
      // `session`: a request played or was removed from the queue, which changes what a guest has waiting.
      const concerns = event.type === 'connected'
        || (event.type === 'jukebox' && event.udn === udn)
        || (event.type === 'session' && event.state.udn === udn);
      if (!concerns || timer) return;
      timer = setTimeout(() => { timer = null; refresh(); }, REFRESH_MS);
    });
    return () => {
      unsubscribe();
      if (timer) clearTimeout(timer);
    };
  }, [refresh, udn]);

  const run = useCallback((action: (speaker: string) => Promise<unknown>) => {
    if (!udn) return;
    setBusy(true);
    setError(null);
    action(udn)
      .catch((e: unknown) => setError(e instanceof Error ? e.message : String(e)))
      .finally(() => { setBusy(false); refresh(); });
  }, [refresh, udn]);

  const actions = useMemo(() => ({
    start: (approve?: boolean) => run(async (speaker) => {
      const { code, ...opened } = await api.jukebox.start(speaker, approve);
      codes.set(speaker, { code, number: opened.codeNumber });
      if (udnRef.current === speaker) setState({ udn: speaker, value: opened });
    }),
    end: () => run((speaker) => api.jukebox.end(speaker)),
    setApprove: (approve: boolean) => run((speaker) => api.jukebox.setApprove(speaker, approve)),
    decide: (requestId: number, approve: boolean) => run((speaker) => api.jukebox.decide(speaker, requestId, approve)),
    block: (guestId: string) => run((speaker) => api.jukebox.block(speaker, guestId)),
  }), [run]);

  const value = state && state.udn === udn ? state.value : null;
  if (!udn || !value) return null;
  const open = value.active ? value : null;
  const known = open ? codes.get(udn) : undefined;
  return {
    open,
    code: known && known.number === open?.codeNumber ? known.code : null,
    busy,
    error,
    refresh,
    ...actions,
  };
}
