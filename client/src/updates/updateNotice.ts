/**
 * Update notice wording: compares the server's cached GitHub check with the server and,
 * in the desktop app, with the app's own version.
 */

import type { UpdateStatus } from '../types';

function parseVersion(raw: string): [number, number, number] | null {
  const core = raw.trim().replace(/^[vV]/, '').split(/[-+]/)[0];
  const parts = core.split('.');
  if (parts.length !== 3 || parts.some((p) => !/^\d+$/.test(p))) return null;
  return [Number(parts[0]), Number(parts[1]), Number(parts[2])];
}

/** True when `candidate` is a higher version than `current` (both `x.y.z`, optional leading v). */
export function isNewerVersion(candidate: string, current: string): boolean {
  const a = parseVersion(candidate);
  const b = parseVersion(current);
  if (!a || !b) return false;
  for (let i = 0; i < 3; i += 1) {
    if (a[i] !== b[i]) return a[i] > b[i];
  }
  return false;
}

export interface UpdateNotice {
  version: string;
  url: string;
  title: string;
  /** What to update, e.g. "Update the server." */
  action: string;
  detail: string;
}

/** The notice to show, or null while everything is current or the check is off. */
export function describeUpdateNotice(status: UpdateStatus | null | undefined, desktopVersion: string | null): UpdateNotice | null {
  if (!status?.enabled || !status.latest) return null;
  const { version, url } = status.latest;
  const serverBehind = status.updateAvailable;
  const appBehind = desktopVersion != null && isNewerVersion(version, desktopVersion);
  if (!serverBehind && !appBehind) return null;
  const what = serverBehind && appBehind
    ? 'Update the server and this app.'
    : serverBehind
      ? 'Update the server.'
      : 'Update this app.';
  return { version, url, title: `BoogieBox ${version} is available`, action: what, detail: `${what} See what's new.` };
}

/** True when an admin skipped this release (or a newer one), so the sidebar stays quiet. */
export function isUpdateSkipped(notice: UpdateNotice, skippedVersion: string | null | undefined): boolean {
  if (!skippedVersion) return false;
  return !isNewerVersion(notice.version, skippedVersion);
}
