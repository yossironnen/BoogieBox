/**
 * Album versions (plan `wip/album-editions-plan.md` D2, decisions E3 and E6): one card per edition group with a
 * "{n} versions" badge, the card showing the group's primary edition. Copy approved in plan §11.
 */

import type { Album, ClientEntityId, VersionInfo } from './types';

/** Browse › Albums › Filters › Versions. */
export type VersionsMode = 'group' | 'all';

export const VERSIONS_MODE_KEY = 'boogiebox.browse.versions';

export function readVersionsMode(): VersionsMode {
  try {
    return localStorage.getItem(VERSIONS_MODE_KEY) === 'all' ? 'all' : 'group';
  } catch {
    return 'group';
  }
}

export function writeVersionsMode(mode: VersionsMode): void {
  try {
    localStorage.setItem(VERSIONS_MODE_KEY, mode);
  } catch {
    // Private mode: the choice lasts for the session only.
  }
}

/**
 * Decision E6: the version a grouped card shows — the one the user pinned, else the one with the most of the
 * user's plays, else the original (earliest year), else the one with the most tracks.
 */
export function primaryVersion(members: VersionInfo[]): VersionInfo {
  const pinned = members.find(member => member.pinned);
  if (pinned) return pinned;
  return [...members].sort((a, b) =>
    (b.plays - a.plays)
    || ((a.year ?? 9999) - (b.year ?? 9999))
    || (b.trackCount - a.trackCount)
    || String(a.albumId).localeCompare(String(b.albumId)),
  )[0];
}

/**
 * Folds albums of one edition group into one card: the primary edition, in the place of the group's first
 * album in the list, with `version_count`. Only versions present in `albums` count (filters can hide some);
 * a group with one version present stays as it is.
 */
export function groupAlbumVersions(albums: Album[], index: VersionInfo[]): Album[] {
  if (!index.length) return albums;
  const infoById = new Map<string, VersionInfo>(index.map(info => [String(info.albumId), info]));
  const present = new Map<string, VersionInfo[]>();
  for (const album of albums) {
    const info = infoById.get(String(album.id));
    if (!info) continue;
    const members = present.get(info.group) ?? [];
    members.push(info);
    present.set(info.group, members);
  }
  const shown = new Map<string, { id: ClientEntityId; count: number }>();
  for (const [group, members] of present) {
    if (members.length > 1) shown.set(group, { id: primaryVersion(members).albumId, count: members.length });
  }
  if (!shown.size) return albums;
  const byId = new Map(albums.map(album => [String(album.id), album]));
  const placed = new Set<string>();
  const result: Album[] = [];
  for (const album of albums) {
    const info = infoById.get(String(album.id));
    const card = info && shown.get(info.group);
    if (!info || !card) {
      result.push(album);
      continue;
    }
    if (placed.has(info.group)) continue;
    placed.add(info.group);
    const primary = byId.get(String(card.id)) ?? album;
    result.push({ ...primary, version_count: card.count });
  }
  return result;
}

/** "{year} · originally {original year}" when the edition is a later release; else the year alone. */
export function editionYearLine(year: number | null | undefined, originalYear: number | null | undefined): string | null {
  if (!year) return originalYear ? String(originalYear) : null;
  if (originalYear && originalYear < year) return `${year} · originally ${originalYear}`;
  return String(year);
}

/** Card subtitle on the "Other versions" strip: "{label} · {year} · {n} tracks". */
export function versionCardSubtitle(version: { label: string | null; year: number | null; trackCount: number }): string {
  const tracks = `${version.trackCount} ${version.trackCount === 1 ? 'track' : 'tracks'}`;
  return [version.label, version.year, tracks].filter(part => part !== null && part !== '').join(' · ');
}
