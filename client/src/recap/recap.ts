/** Listening recap: wire types, the listener's clock and wording (`/api/user/recap`). */
import type { ClientEntityId } from '../types';

export const RECAP_TITLE = 'Listening recap';
export const NOT_ENOUGH_PLAYS = 'Not enough plays in this period yet';

export interface RecapEntry {
  /** `null` for genres and for music that is no longer in the library. */
  id: ClientEntityId | null;
  name: string;
  artist: string | null;
  albumId: ClientEntityId | null;
  plays: number;
  seconds: number;
}

export interface RecapBar {
  /** Month 1–12, hour 0–23 or the first year of a decade. */
  key: number;
  plays: number;
  seconds: number;
}

/** `GET /api/user/recap`. */
export interface Recap {
  year: number;
  month: number | null;
  enough: boolean;
  /** Local day the history starts, when that is inside the period (`YYYY-MM-DD`). */
  historyFrom: string | null;
  plays: number;
  skipped: number;
  seconds: number;
  activeDays: number;
  longestStreak: number;
  newArtists: { count: number; top: RecapEntry[] } | null;
  artists: RecapEntry[];
  albums: RecapEntry[];
  tracks: RecapEntry[];
  genres: RecapEntry[];
  byMonth: RecapBar[];
  byHour: RecapBar[];
  byDecade: RecapBar[];
}

/** One year of `GET /api/user/recap/periods`, newest first. */
export interface RecapYear {
  year: number;
  months: number[];
}

export interface RecapPeriod {
  year: number;
  /** 1–12, or `null` for the whole year. */
  month: number | null;
}

/**
 * This device's UTC offset at the start of the period and at every change in it, as the server wants it:
 * `-300,1772953200:-240,1793512800:-300`.
 */
export function recapClock({ year, month }: RecapPeriod): string {
  const offsetAt = (ms: number) => -new Date(ms).getTimezoneOffset();
  const end = new Date(month ? year : year + 1, month ?? 0, 1).getTime();
  let at = new Date(year, month ? month - 1 : 0, 1).getTime();
  let offset = offsetAt(at);
  const parts = [String(offset)];
  while (at < end) {
    let after = Math.min(at + 86_400_000, end);
    const next = after;
    if (offsetAt(after) !== offset) {
      let before = at;
      while (after - before > 1000) {
        const middle = before + Math.floor((after - before) / 2000) * 1000;
        if (middle === before) break;
        if (offsetAt(middle) === offset) before = middle;
        else after = middle;
      }
      offset = offsetAt(after);
      parts.push(`${Math.round(after / 1000)}:${offset}`);
    }
    at = next;
  }
  return parts.join(',');
}

/** The period to open with: the newest year, but last year's while the new one has only just begun. */
export function firstPeriod(years: RecapYear[], now: Date = new Date()): RecapPeriod | null {
  const justBegun = years[0]?.year === now.getFullYear() && now.getMonth() === 0;
  const year = (justBegun && years[1]) || years[0];
  return year ? { year: year.year, month: null } : null;
}

export function monthName(month: number, style: 'long' | 'short' = 'long'): string {
  return new Date(2000, month - 1, 1).toLocaleDateString(undefined, { month: style });
}

/** "2026" or "December 2026". */
export function periodName({ year, month }: RecapPeriod): string {
  return month ? `${monthName(month)} ${year}` : String(year);
}

export function topSongsPlaylistName(period: RecapPeriod): string {
  return `Top songs ${periodName(period)}`;
}

/** "History starts on August 6, 2026". */
export function historyNote(day: string): string {
  const [y, m, d] = day.split('-').map(Number);
  const date = new Date(y, m - 1, d).toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric' });
  return `History starts on ${date}`;
}

/** Whole hours (the recap is an estimate), minutes below one hour. */
export function formatHours(seconds: number): string {
  if (seconds < 3600) return `${Math.round(seconds / 60)}m`;
  const hours = Math.round(seconds / 3600);
  return `${hours.toLocaleString()} ${hours === 1 ? 'hour' : 'hours'}`;
}

export function formatPlays(plays: number): string {
  return `${plays.toLocaleString()} ${plays === 1 ? 'play' : 'plays'}`;
}

export function hourName(hour: number): string {
  return new Date(2000, 0, 1, hour).toLocaleTimeString(undefined, { hour: 'numeric' });
}
