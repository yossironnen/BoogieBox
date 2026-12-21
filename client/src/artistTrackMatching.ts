/**
 * Matches an artist's online top songs to that artist's tracks in the library.
 */

import type { Track } from './types';

/** Lower case, without accents and punctuation; keeps letters of every script. */
function normalizeTitle(value: string): string {
  return value
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N}]+/gu, ' ')
    .trim();
}

/** The title without a version note at its end: "Song (2016 Remaster)" and "Song - Live" give "Song". */
function withoutVersion(title: string): string {
  let base = title.trim();
  while (/[)\]]$/.test(base)) {
    const open = Math.max(base.lastIndexOf('('), base.lastIndexOf('['));
    if (open <= 0) break;
    base = base.slice(0, open).trim();
  }
  const dash = base.search(/\s[-–—]\s/);
  return dash > 0 ? base.slice(0, dash) : base;
}

/** The tagged title, or the file name without its track number and extension. */
function trackTitle(track: Track): string {
  return track.title || track.file_name.replace(/\.[^.]+$/, '').replace(/^\d+[\s._-]+/, '');
}

const ALTERED_VERSION = /\b(live|remix|demo|instrumental|karaoke|acoustic)\b/i;

/**
 * The artist's track for a top song: the same title, else another version of it (studio versions first), else
 * the plain title when the top song names a version. `null` when the library doesn't have it.
 */
export function findTopTrackMatch(artistTracks: Track[], songName: string): Track | null {
  const target = normalizeTitle(songName);
  if (!target) return null;
  const same = (title: string, wanted: string) => normalizeTitle(title) === wanted;

  const exact = artistTracks.find((track) => same(trackTitle(track), target));
  if (exact) return exact;

  const versions = artistTracks.filter((track) => same(withoutVersion(trackTitle(track)), target));
  if (versions.length) return versions.find((track) => !ALTERED_VERSION.test(trackTitle(track))) ?? versions[0];

  const plain = normalizeTitle(withoutVersion(songName));
  return (plain && artistTracks.find((track) => same(trackTitle(track), plain))) || null;
}
