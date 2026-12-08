/**
 * Admin-only update check result (cached by the server, refreshed every 30 minutes) and,
 * in the desktop app, the app's own version.
 */

import { useCallback, useEffect, useState } from 'react';
import { api } from '../api';
import { platform } from '../platform';
import type { UpdateStatus } from '../types';

const REFRESH_MS = 30 * 60_000;

export function useDesktopAppVersion(): string | null {
  const [version, setVersion] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    platform.appVersion()
      .then((next) => { if (!cancelled) setVersion(next); })
      .catch(() => {});
    return () => { cancelled = true; };
  }, []);
  return version;
}

export interface UpdateStatusState {
  status: UpdateStatus | null;
  /** Silences the sidebar notice for `version` until a newer release (server-wide setting). */
  skip: (version: string) => Promise<void>;
}

export function useUpdateStatus(enabled: boolean): UpdateStatusState {
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  useEffect(() => {
    if (!enabled) {
      setStatus(null);
      return undefined;
    }
    let cancelled = false;
    const load = () => {
      api.updates.status()
        .then((next) => { if (!cancelled) setStatus(next); })
        .catch(() => {});
    };
    load();
    const id = window.setInterval(load, REFRESH_MS);
    return () => { cancelled = true; window.clearInterval(id); };
  }, [enabled]);

  const skip = useCallback(async (version: string) => {
    setStatus((prev) => (prev ? { ...prev, skippedVersion: version } : prev));
    try {
      await api.settings.update({ updateSkippedVersion: version });
    } catch {
      api.updates.status().then(setStatus).catch(() => {});
    }
  }, []);

  return { status, skip };
}
