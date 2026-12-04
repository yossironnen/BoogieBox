import { describe, expect, it } from 'vitest';
import type { ArtistLink, TrackCredit } from '../types';
import { creditedPerformers, linkSegments, performers, sameArtistText, sourceLabel } from './creditWording';

const main = (id: string, name: string): ArtistLink => ({ id, name, role: 'main' });
const feat = (id: string, name: string): ArtistLink => ({ id, name, role: 'featured' });

describe('linkSegments', () => {
  it('keeps the tagged text and links each name in it', () => {
    const segments = linkSegments('Daft Punk feat. Pharrell Williams & Nile Rodgers', [
      main('1', 'Daft Punk'), feat('2', 'Pharrell Williams'), feat('3', 'Nile Rodgers'),
    ]);
    expect(segments.map((s) => [s.text, s.link?.id ?? null])).toEqual([
      ['Daft Punk', '1'], [' feat. ', null], ['Pharrell Williams', '2'], [' & ', null], ['Nile Rodgers', '3'],
    ]);
  });

  it('matches names case-insensitively in text order, and leaves out a featured name from the title', () => {
    const segments = linkSegments('UB40 & chrissie hynde', [main('2', 'Chrissie Hynde'), main('1', 'Ub40'), feat('9', 'Title Guest')]);
    expect(segments.map((s) => [s.text, s.link?.id ?? null])).toEqual([
      ['UB40', '1'], [' & ', null], ['chrissie hynde', '2'],
    ]);
  });

  it('lists the names when the text names no main artist, and shows plain text without links', () => {
    expect(linkSegments('Something else', [main('1', 'A'), main('2', 'B'), feat('3', 'C')]).map((s) => s.text).join(''))
      .toBe('A & B feat. C');
    expect(linkSegments('Plain', undefined)).toEqual([{ text: 'Plain' }]);
    expect(linkSegments(null, [])).toEqual([]);
  });

  it('does not link the same text twice when two names overlap', () => {
    const segments = linkSegments('Ann & Annie', [main('1', 'Ann'), main('2', 'Annie')]);
    expect(segments.filter((s) => s.link).map((s) => s.text)).toEqual(['Ann', 'Annie']);
  });
});

describe('credit helpers', () => {
  it('lists performers main first without duplicates', () => {
    expect(performers([feat('2', 'B'), main('1', 'A'), main('1', 'A')]).map((a) => a.id)).toEqual(['1', '2']);
    const credits: TrackCredit[] = [
      { role: 'composer', subRole: '', artistId: '9', name: 'W', creditedName: 'W', mbid: null, source: 'role_tag' },
      { role: 'featured', subRole: '', artistId: '2', name: 'B', creditedName: 'B', mbid: null, source: 'split' },
      { role: 'main', subRole: '', artistId: '1', name: 'A', creditedName: 'A', mbid: null, source: 'split' },
    ];
    expect(creditedPerformers(credits).map((a) => [a.id, a.role])).toEqual([['1', 'main'], ['2', 'featured']]);
  });

  it('names where a credit came from', () => {
    expect(sourceLabel('split', 'A feat. B')).toBe('Split from "A feat. B"');
    expect(sourceLabel('mb_recording', '')).toBe('MusicBrainz recording');
    expect(sourceLabel('discogs', '')).toBe('Discogs');
    expect(sameArtistText(' Daft Punk ', 'daft punk')).toBe(true);
    expect(sameArtistText('A', null)).toBe(false);
  });
});
