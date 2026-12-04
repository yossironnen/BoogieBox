/**
 * Artist credits: role names, the order roles are shown in, where a credit came from, and how a track's
 * artist text is cut into linked names. Shared by desktop and mobile.
 */

import type { ArtistLink, CreditRole, TrackCredit } from '../types';

export const ROLE_ORDER: CreditRole[] = ['main', 'featured', 'composer', 'remixer', 'conductor', 'producer', 'performer'];

export const ROLE_LABEL: Record<CreditRole, string> = {
  main: 'Main',
  featured: 'Featured',
  composer: 'Composer',
  remixer: 'Remixer',
  conductor: 'Conductor',
  producer: 'Producer',
  performer: 'Performer',
};

/** Roles shown on an artist page (D4); producer and performer appear only in Track Info. */
export const ARTIST_PAGE_ROLES: CreditRole[] = ['main', 'featured', 'composer', 'remixer', 'conductor'];

export function roleLabel(role: string): string {
  return ROLE_LABEL[role as CreditRole] ?? role;
}

/** Where a credit came from, for Track Info. */
export function sourceLabel(source: string, creditText: string): string {
  switch (source) {
    case 'tag': return 'Artist list in the tags';
    case 'mbid': return 'MusicBrainz ID in the tags';
    case 'text': return 'Artist tag';
    case 'split': return creditText ? `Split from "${creditText}"` : 'Split from the artist tag';
    case 'role_tag': return 'Role tag';
    case 'mb_recording': return 'MusicBrainz recording';
    case 'mb_search': return 'MusicBrainz match';
    case 'discogs': return 'Discogs';
    default: return source;
  }
}

/** Same artist text, ignoring case and outer spaces (a track row hides an artist equal to the album's). */
export function sameArtistText(a: string | null | undefined, b: string | null | undefined): boolean {
  return (a ?? '').trim().toLowerCase() === (b ?? '').trim().toLowerCase();
}

/** A run of the artist text: plain, or one artist's name as a link. */
export type LinkSegment = { text: string; link?: ArtistLink };

function synthesized(artists: ArtistLink[]): LinkSegment[] {
  const out: LinkSegment[] = [];
  const main = artists.filter((a) => a.role === 'main');
  const featured = artists.filter((a) => a.role === 'featured');
  main.forEach((a, i) => {
    if (i > 0) out.push({ text: ' & ' });
    out.push({ text: a.name, link: a });
  });
  featured.forEach((a, i) => {
    out.push({ text: i === 0 ? (main.length ? ' feat. ' : '') : ', ' });
    out.push({ text: a.name, link: a });
  });
  return out;
}

/**
 * Cuts the tagged artist text ("Daft Punk feat. Pharrell Williams & Nile Rodgers") into plain runs and
 * linked names, keeping the text as tagged. A featured artist the text doesn't name (taken from the title)
 * is left out; when no main artist is found in the text, the names are listed instead.
 */
export function linkSegments(text: string | null | undefined, artists: ArtistLink[] | null | undefined): LinkSegment[] {
  const value = text ?? '';
  if (!artists?.length) return value ? [{ text: value }] : [];
  const lower = value.toLowerCase();
  const found: { start: number; end: number; link: ArtistLink }[] = [];
  for (const link of artists) {
    const name = link.name.trim().toLowerCase();
    if (!name) continue;
    let from = 0;
    while (from <= lower.length) {
      const at = lower.indexOf(name, from);
      if (at < 0) break;
      const end = at + name.length;
      if (!found.some((f) => at < f.end && end > f.start)) {
        found.push({ start: at, end, link });
        break;
      }
      from = at + 1;
    }
  }
  if (!found.some((f) => f.link.role === 'main')) return synthesized(artists);
  found.sort((a, b) => a.start - b.start);
  const out: LinkSegment[] = [];
  let pos = 0;
  for (const f of found) {
    if (f.start > pos) out.push({ text: value.slice(pos, f.start) });
    out.push({ text: value.slice(f.start, f.end), link: f.link });
    pos = f.end;
  }
  if (pos < value.length) out.push({ text: value.slice(pos) });
  return out;
}

/** The main and featured artists of a track's credits (Track Info shape), main first. */
export function creditedPerformers(credits: TrackCredit[]): ArtistLink[] {
  return performers(
    credits
      .filter((c) => c.role === 'main' || c.role === 'featured')
      .map((c) => ({ id: c.artistId, name: c.name, role: c.role as 'main' | 'featured' })),
  );
}

/** The distinct main and featured artists, main first, for an "open artist" chooser. */
export function performers(artists: ArtistLink[] | null | undefined): ArtistLink[] {
  const seen = new Set<string>();
  const out: ArtistLink[] = [];
  for (const role of ['main', 'featured'] as const) {
    for (const a of artists ?? []) {
      const key = String(a.id);
      if (a.role === role && !seen.has(key)) {
        seen.add(key);
        out.push(a);
      }
    }
  }
  return out;
}
