import { describe, expect, it } from 'vitest';
import type { Album, VersionInfo } from './types';
import { editionYearLine, groupAlbumVersions, primaryVersion, versionCardSubtitle } from './albumVersions';

const album = (id: string, title: string, year: number | null = null): Album => ({
  id, title, artist: 'FGTH', album_artist: 'FGTH', year, genre: null, track_count: 10,
});
const info = (albumId: string, over: Partial<VersionInfo> = {}): VersionInfo => ({
  albumId, group: 'g', label: null, year: 1984, originalYear: 1984, trackCount: 10, plays: 0, pinned: false, ...over,
});

describe('primaryVersion (E6)', () => {
  it('prefers the pin, then plays, then the original, then the most tracks', () => {
    const original = info('o', { year: 1984, trackCount: 11 });
    const deluxe = info('d', { year: 2010, trackCount: 28 });
    expect(primaryVersion([deluxe, original]).albumId).toBe('o');
    expect(primaryVersion([original, { ...deluxe, plays: 2 }]).albumId).toBe('d');
    expect(primaryVersion([{ ...original, plays: 9 }, { ...deluxe, pinned: true }]).albumId).toBe('d');
    expect(primaryVersion([info('a', { trackCount: 5 }), info('b', { trackCount: 9 })]).albumId).toBe('b');
  });
});

describe('groupAlbumVersions', () => {
  const index = [
    info('o', { year: 1984 }),
    info('d', { year: 2010, label: '2010 Deluxe' }),
    info('x', { group: 'other', year: 2000 }),
    info('y', { group: 'other', year: 2001 }),
  ];

  it('folds a group into its primary card at the first member\'s place, with the count', () => {
    const grouped = groupAlbumVersions(
      [album('d', 'Pleasuredome (2010 Deluxe)', 2010), album('s', 'Single'), album('o', 'Pleasuredome', 1984)],
      index,
    );
    expect(grouped.map(a => [a.id, a.version_count])).toEqual([['o', 2], ['s', undefined]]);
  });

  it('leaves a group alone when filters hide all but one version', () => {
    const albums = [album('x', 'X'), album('s', 'Single')];
    expect(groupAlbumVersions(albums, index)).toBe(albums);
  });

  it('returns the list unchanged without an index', () => {
    const albums = [album('o', 'Pleasuredome')];
    expect(groupAlbumVersions(albums, [])).toBe(albums);
  });
});

describe('wording', () => {
  it('adds the original year only to later editions', () => {
    expect(editionYearLine(2010, 1984)).toBe('2010 · originally 1984');
    expect(editionYearLine(1984, 1984)).toBe('1984');
    expect(editionYearLine(null, 1984)).toBe('1984');
    expect(editionYearLine(null, null)).toBeNull();
  });

  it('builds the version card subtitle from the parts it has', () => {
    expect(versionCardSubtitle({ label: '2010 Deluxe', year: 2010, trackCount: 28 })).toBe('2010 Deluxe · 2010 · 28 tracks');
    expect(versionCardSubtitle({ label: null, year: 1984, trackCount: 1 })).toBe('1984 · 1 track');
  });
});
