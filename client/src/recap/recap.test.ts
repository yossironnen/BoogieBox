import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  firstPeriod, formatHours, formatPlays, historyNote, periodName, recapClock, topSongsPlaylistName,
} from './recap';

const unix = (iso: string) => Date.parse(iso) / 1000;
// US Eastern in 2026, whatever this machine's own zone is.
const SPRING = unix('2026-03-08T07:00:00Z');
const AUTUMN = unix('2026-11-01T06:00:00Z');

/** Local midnights are still built in the machine's zone, so changes are checked by instant, not by local date. */
function easternClock() {
  vi.spyOn(Date.prototype, 'getTimezoneOffset').mockImplementation(function offset(this: Date) {
    const at = this.getTime() / 1000;
    return at >= SPRING && at < AUTUMN ? 240 : 300;
  });
}

describe('listening recap helpers', () => {
  afterEach(() => vi.restoreAllMocks());

  it('sends the offset and the moment of every clock change in the period', () => {
    easternClock();
    expect(recapClock({ year: 2026, month: null })).toBe(`-300,${SPRING}:-240,${AUTUMN}:-300`);
    expect(recapClock({ year: 2026, month: 3 })).toBe(`-300,${SPRING}:-240`);
    expect(recapClock({ year: 2026, month: 7 })).toBe('-240');
    expect(recapClock({ year: 2026, month: 12 })).toBe('-300');
  });

  it('opens with the newest year, except in January', () => {
    const years = [{ year: 2027, months: [1] }, { year: 2026, months: [8] }];
    expect(firstPeriod(years, new Date(2027, 0, 31))).toEqual({ year: 2026, month: null });
    expect(firstPeriod(years, new Date(2027, 1, 1))).toEqual({ year: 2027, month: null });
    expect(firstPeriod([years[0]], new Date(2027, 0, 2))).toEqual({ year: 2027, month: null });
    expect(firstPeriod([])).toBeNull();
  });

  it('words periods, hours and plays', () => {
    expect(periodName({ year: 2026, month: null })).toBe('2026');
    expect(periodName({ year: 2026, month: 12 })).toMatch(/2026$/);
    expect(topSongsPlaylistName({ year: 2026, month: null })).toBe('Top songs 2026');
    expect(historyNote('2026-08-06')).toMatch(/^History starts on .*2026/);
    expect([formatHours(1500), formatHours(3600), formatHours(261_720)]).toEqual(['25m', '1 hour', '73 hours']);
    expect([formatPlays(1), formatPlays(2)]).toEqual(['1 play', '2 plays']);
  });
});
