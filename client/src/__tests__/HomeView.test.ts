/**
 * Tests Home View.Test behavior for BoogieBox regressions.
 */

import { describe, it, expect } from 'vitest';
import {
  boogieRangeStartDay,
  buildBoogieSnapshot,
  localDayKey,
  formatMinutes,
  mostPlayedArtistAriaLabel,
  parseTrackTimestamp,
  pickHeroAlbum,
  recentlyPlayedAriaLabel,
  recordStreakNote,
  selectMostPlayedArtists,
  selectRecentlyPlayedTracks,
  selectTopGenres,
  selectTopPlayedTracks,
  topArtistAriaLabel,
  topGenreAriaLabel,
  topRatedAlbumAriaLabel,
  topRatedTrackAriaLabel,
  topPlayedTrackAriaLabel,
} from '../components/HomeView';
import type { LatestAlbum, Track, UserListening } from '../types';

// HomeView dashboard widget logic tests
// The widgets are internal components, so we test the data transformation logic
// that powers them (sorting, slicing, formatting).

describe('HomeView Dashboard', () => {
  describe('Top rated widget labels', () => {
    it('should build accessible artist link labels', () => {
      expect(topArtistAriaLabel('Daft Punk')).toBe('Open artist Daft Punk');
    });

    it('should build accessible album and ranked-track labels', () => {
      expect(topRatedAlbumAriaLabel({ id: '1', title: 'Discovery', track_count: 14 } as any)).toBe('Open album Discovery');
      expect(topRatedTrackAriaLabel({ id: '2', title: 'Digital Love', file_name: 'digital-love.mp3' } as any)).toBe('Play ranked track Digital Love');
    });
  });

  describe('Genre sorting logic', () => {
    it('should sort genres by track_count descending and take top 10', () => {
      const genres = [
        { genre: 'Rock', track_count: 500 },
        { genre: 'Jazz', track_count: 200 },
        { genre: 'Pop', track_count: 800 },
        { genre: 'Classical', track_count: 150 },
        { genre: 'Electronic', track_count: 300 },
      ];

      const sorted = [...genres]
        .sort((a, b) => b.track_count - a.track_count)
        .slice(0, 10)
        .map(g => ({ label: g.genre, value: g.track_count }));

      expect(sorted[0]).toEqual({ label: 'Pop', value: 800 });
      expect(sorted[1]).toEqual({ label: 'Rock', value: 500 });
      expect(sorted[4]).toEqual({ label: 'Classical', value: 150 });
    });

    it('should return top genres with preserved genre names for browse navigation', () => {
      const genres = [
        { genre: 'Rock', track_count: 10 },
        { genre: 'Ambient', track_count: 30 },
        { genre: 'Disco', track_count: 20 },
      ];
      const top = selectTopGenres(genres, 2);
      expect(top.map(g => g.genre)).toEqual(['Ambient', 'Disco']);
    });

    it('should build accessible genre link labels', () => {
      expect(topGenreAriaLabel('Synthwave')).toBe('Open genre Synthwave');
    });
  });

  describe('Recently played track list logic', () => {
    it('should filter out tracks without a last_played_at timestamp', () => {
      const tracks = [
        { id: '1', title: 'A', file_name: 'a.mp3', last_played_at: '2026-02-25 10:00:00' },
        { id: '2', title: 'B', file_name: 'b.mp3', last_played_at: null },
        { id: '3', title: 'C', file_name: 'c.mp3' },
      ] as any[];
      const result = selectRecentlyPlayedTracks(tracks as any, 10);
      expect(result.map(t => t.id)).toEqual(['1']);
    });

    it('should cap recently played to the requested limit', () => {
      const tracks = Array.from({ length: 12 }, (_, i) => ({
        id: i + 1,
        title: `Track ${i + 1}`,
        file_name: `track-${i + 1}.mp3`,
        last_played_at: `2026-02-25 10:${String(i).padStart(2, '0')}:00`,
      })) as any[];
      const result = selectRecentlyPlayedTracks(tracks as any, 10);
      expect(result).toHaveLength(10);
    });

    it('should build accessible recently played row labels', () => {
      const label = recentlyPlayedAriaLabel({
        id: '1',
        title: 'Song Name',
        file_name: 'song.mp3',
      } as any);
      expect(label).toBe('Play Song Name');
    });
  });

  describe('Top played stats logic', () => {
    it('should include only tracks with play_count > 0 and sort by play_count descending', () => {
      const tracks = [
        { id: '1', title: 'A', file_name: 'a.mp3', play_count: 2, last_played_at: '2026-02-25 10:00:00' },
        { id: '2', title: 'B', file_name: 'b.mp3', play_count: 0, last_played_at: '2026-02-25 10:10:00' },
        { id: '3', title: 'C', file_name: 'c.mp3', play_count: 8, last_played_at: '2026-02-25 10:20:00' },
      ] as any[];
      const result = selectTopPlayedTracks(tracks as any, 10);
      expect(result.map((track) => track.id)).toEqual(['3', '1']);
    });

    it('should include only artists with play_count > 0 and sort by play_count descending', () => {
      const artists = [
        { id: '1', name: 'Alpha', play_count: 4, track_count: 2, album_count: 1 },
        { id: '2', name: 'Bravo', play_count: 0, track_count: 8, album_count: 2 },
        { id: '3', name: 'Charlie', play_count: 11, track_count: 5, album_count: 3 },
      ] as any[];
      const result = selectMostPlayedArtists(artists as any, 10);
      expect(result.map((artist) => artist.id)).toEqual(['3', '1']);
    });

    it('should build accessible labels for top-played rows', () => {
      expect(topPlayedTrackAriaLabel({ id: '7', title: 'Night Drive', file_name: 'night.mp3' } as any)).toBe('Play Night Drive');
      expect(mostPlayedArtistAriaLabel('The Avalanches')).toBe('Open artist The Avalanches');
    });
  });

  describe('Bar chart percentage calculation', () => {
    it('should calculate bar width as percentage of max value', () => {
      const items = [
        { label: 'A', value: 100 },
        { label: 'B', value: 50 },
        { label: 'C', value: 25 },
      ];
      const max = items[0].value;
      const widths = items.map(i => (i.value / max) * 100);
      expect(widths).toEqual([100, 50, 25]);
    });

    it('should handle max of 0 without NaN', () => {
      const max = Math.max(0, 1); // fallback to 1
      expect((0 / max) * 100).toBe(0);
    });
  });

  describe('Boogie day bucketing', () => {
    const listening = (days: Array<[string, number, number]>, top: UserListening['top_artist'] = null): UserListening => ({
      days: days.map(([day, plays, seconds]) => ({ day, plays, seconds })),
      top_artist: top,
    });
    const NOW = new Date('2026-03-12T12:00:00');

    it('lays the range out by local day and sums plays and seconds inside it', () => {
      expect(localDayKey(NOW)).toBe('2026-03-12');
      expect(boogieRangeStartDay(7, NOW)).toBe('2026-03-06');
      expect(boogieRangeStartDay(30, NOW)).toBe('2026-02-11');

      const snapshot = buildBoogieSnapshot(listening([
        ['2026-01-01', 9, 9000], // outside the range
        ['2026-03-08', 2, 240],
        ['2026-03-10', 1, 61.9],
        ['2026-03-11', 0, 500], // zero plays is no play
      ]), 7, NOW);
      expect(snapshot.dailyCounts).toEqual([0, 0, 2, 0, 1, 0, 0]);
      expect(snapshot.dailySeconds).toEqual([0, 0, 240, 0, 61, 0, 0]);
      expect(snapshot.totalSeconds).toBe(301);
      expect(snapshot.dailyLabels).toHaveLength(7);
      expect(snapshot.chainCounts).toHaveLength(14);
      expect(snapshot.chainCounts.slice(-7)).toEqual([0, 0, 2, 0, 1, 0, 0]);
    });

    it('counts streaks from the whole history, whatever the range', () => {
      // 9 days in a row up to today, and a 12-day run back in January.
      const run = (start: number, length: number, month: string) => Array.from({ length }, (_, idx) => (
        [`2026-${month}-${String(start + idx).padStart(2, '0')}`, 1, 60] as [string, number, number]
      ));
      const history = listening([...run(1, 12, '01'), ...run(4, 9, '03')]);

      const week = buildBoogieSnapshot(history, 7, NOW);
      expect(week.currentStreak).toBe(9);
      expect(week.longestStreak).toBe(9); // the record run is outside 7 days; today's run counts in full
      const quarter = buildBoogieSnapshot(history, 90, NOW);
      expect(quarter.currentStreak).toBe(9);
      expect(quarter.longestStreak).toBe(12);
    });

    it('keeps a streak alive through today until the day is over, and breaks it after a missed day', () => {
      expect(buildBoogieSnapshot(listening([['2026-03-10', 1, 1], ['2026-03-11', 1, 1]]), 7, NOW).currentStreak).toBe(2);
      expect(buildBoogieSnapshot(listening([['2026-03-09', 1, 1], ['2026-03-10', 1, 1]]), 7, NOW).currentStreak).toBe(0);
      expect(buildBoogieSnapshot(listening([['2026-03-13', 1, 1]]), 7, NOW).currentStreak).toBe(0); // future days are ignored
    });

    it('takes the top artist from the server and falls back when there is none', () => {
      const snapshot = buildBoogieSnapshot(listening([['2026-03-12', 3, 600]], { id: 'ar-1', name: 'Alpha', plays: 3 }), 7, NOW);
      expect(snapshot.topArtist).toBe('Alpha');
      expect(snapshot.topArtistId).toBe('ar-1');
      expect(snapshot.topArtistPlays).toBe(3);

      const empty = buildBoogieSnapshot(null, 7, NOW);
      expect(empty.topArtist).toBe('No artist yet');
      expect(empty.topArtistId).toBeNull();
      expect(empty.topArtistPlays).toBe(0);
      expect(empty.currentStreak).toBe(0);
      expect(empty.longestStreak).toBe(0);
    });

    it('parses track timestamps', () => {
      expect(parseTrackTimestamp(null)).toBeNull();
      expect(parseTrackTimestamp('not-a-date')).toBeNull();
      expect(parseTrackTimestamp('2026-03-12 10:00:00')).not.toBeNull();
      expect(parseTrackTimestamp('2026-03-12T10:00:00')).not.toBeNull();
    });

    it('words the record ring note from the current and longest streaks', () => {
      expect(recordStreakNote(0, 0)).toBe('Play something to start a streak');
      expect(recordStreakNote(1, 2)).toBe('1 more day ties your record');
      expect(recordStreakNote(0, 5)).toBe('5 more days ties your record');
      expect(recordStreakNote(4, 4)).toBe("You're on your record run");
    });

    it('uses all tie breakers and filename label fallbacks', () => {
      const tiedTracks = [
        { id: '1', title: '', file_name: 'one.mp3', play_count: 2, last_played_at: null },
        { id: '3', title: null, file_name: 'three.mp3', play_count: 2, last_played_at: '2026-01-01' },
        { id: '2', title: 'Two', file_name: 'two.mp3', play_count: 2, last_played_at: '2026-01-01' },
        { id: '0', title: 'Zero', file_name: 'zero.mp3', play_count: null },
      ] as any[];
      expect(selectTopPlayedTracks(tiedTracks as any).map(track => track.id)).toEqual(['3', '2', '1']);
      expect(topRatedTrackAriaLabel(tiedTracks[0] as any)).toBe('Play ranked track one.mp3');
      expect(recentlyPlayedAriaLabel(tiedTracks[0] as any)).toBe('Play one.mp3');
      expect(topPlayedTrackAriaLabel(tiedTracks[0] as any)).toBe('Play one.mp3');

      const tiedArtists = [
        { id: '1', name: 'Zulu', play_count: 2, track_count: 1, album_count: 1 },
        { id: '2', name: 'Alpha', play_count: 2, track_count: 1, album_count: 1 },
      ] as any[];
      expect(selectMostPlayedArtists(tiedArtists as any).map(artist => artist.name)).toEqual(['Alpha', 'Zulu']);
    });

    it('formats zero, minute-only, and hour-plus listening totals', () => {
      expect(formatMinutes(0)).toBe('0m');
      expect(formatMinutes(-2)).toBe('0m');
      expect(formatMinutes(45)).toBe('45m');
      expect(formatMinutes(125)).toBe('2h 5m');
    });
  });

  describe('Continue listening hero', () => {
    const played = (id: string, album_id: string | null, album: string | null, last_played_at: string | null) =>
      ({ id, title: id, file_name: `${id}.mp3`, artist: 'Artist', album, album_id, last_played_at }) as unknown as Track;

    it('uses the album of the newest played track that has one', () => {
      const hero = pickHeroAlbum(
        [played('a', null, null, '2026-12-13'), played('b', 'alb-2', 'Second', '2026-12-12'), played('c', 'alb-3', 'Third', '2026-12-11')],
        [],
      );
      expect(hero).toEqual({ albumId: 'alb-2', title: 'Second', artist: 'Artist', album: null, label: 'Continue listening' });
    });

    it('reuses the Recent Albums entry when the album is there', () => {
      const latest = [{ id: 'alb-2', title: 'Second' }] as unknown as LatestAlbum[];
      expect(pickHeroAlbum([played('b', 'alb-2', 'Second', '2026-12-12')], latest)?.album).toBe(latest[0]);
    });

    it('falls back to the newest album when no played track has an album', () => {
      const latest = [
        { id: 'new-1', title: 'Fresh', artist: 'Track Artist', album_artist: 'Album Artist' },
        { id: 'new-2', title: 'Older' },
      ] as unknown as LatestAlbum[];
      const hero = pickHeroAlbum([played('a', null, null, '2026-12-13'), played('u', 'alb-1', 'Unplayed', null)], latest);
      expect(hero).toEqual({ albumId: 'new-1', title: 'Fresh', artist: 'Album Artist', album: latest[0], label: 'New in your library' });
      expect(pickHeroAlbum([], [{ id: 'x', title: 'X', artist: null, album_artist: null }] as unknown as LatestAlbum[])?.artist).toBe('Unknown Artist');
    });

    it('shows nothing when nothing was played and there are no albums', () => {
      expect(pickHeroAlbum([played('a', null, null, '2026-12-13')], [])).toBeNull();
    });
  });
});
