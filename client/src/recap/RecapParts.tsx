/** What the desktop and the phone page of the Listening recap both show. */
import React from 'react';
import { api } from '../api';
import ArtImage from '../components/ArtImage';
import { ClockIcon, DownloadIcon, PlayIcon } from '../components/activityIcons';
import { hybridHomeStyles } from '../hybridPreview';
import { SAVE_AS_PLAYLIST_LABEL } from '../saveAsPlaylist';
import { useVintageStyle } from '../vintageThemes';
import RecapChart from './RecapChart';
import {
  AlbumIcon, CalendarIcon, GenreIcon, NewArtistIcon, NoteIcon, PersonIcon, PlaylistAddIcon, StreakIcon, SunIcon,
} from './recapIcons';
import {
  formatHours, formatPlays, historyNote, hourName, monthName, NOT_ENOUGH_PLAYS, periodName, RECAP_TITLE, type Recap,
  type RecapEntry,
} from './recap';
import type { RecapState } from './useRecap';

export const PLAY_TOP_SONGS = 'Play top songs';
export const SAVE_IMAGE = 'Save image';
/** Rows per list; the songs the buttons use go further down. */
const ROWS = 10;

/** Play, save as playlist, save image. On the phone they are bigger and have no tooltips. */
export function RecapButtons({ state, phone = false }: { state: RecapState; phone?: boolean }) {
  const { canUseSongs, imageUrl, playTopSongs, saveTopSongs } = state;
  const button = (label: string, kind = '') => ({
    className: `icon-action-btn${kind}`, 'aria-label': label, ...(phone ? { style: S.phoneButton } : { 'data-tip': label }),
  });
  const image = button(SAVE_IMAGE);
  return (
    <>
      <button type="button" {...button(PLAY_TOP_SONGS, ' icon-action-btn--primary')} disabled={!canUseSongs}
        onClick={playTopSongs}>
        <PlayIcon />
      </button>
      <button type="button" {...button(SAVE_AS_PLAYLIST_LABEL)} disabled={!canUseSongs} onClick={saveTopSongs}>
        <PlaylistAddIcon />
      </button>
      {imageUrl
        ? <a {...image} href={imageUrl} download><DownloadIcon /></a>
        : <button type="button" {...image} disabled><DownloadIcon /></button>}
    </>
  );
}

export function RecapYears({ state, style, chipStyle }: {
  state: RecapState; style?: React.CSSProperties; chipStyle?: React.CSSProperties;
}) {
  const { years, period, setPeriod } = state;
  return (
    <div role="radiogroup" aria-label={RECAP_TITLE} style={{ ...S.chips, ...style }}>
      {years?.map(({ year }) => {
        const active = period?.year === year;
        return (
          <button key={year} type="button" role="radio" aria-checked={active}
            style={{ ...S.chip, ...chipStyle, ...(active ? S.chipActive : {}) }}
            onClick={() => setPeriod({ year, month: null })}>
            <CalendarIcon size={14} />{year}
          </button>
        );
      })}
    </div>
  );
}

export function RecapMonths({ state, style, chipStyle }: {
  state: RecapState; style?: React.CSSProperties; chipStyle?: React.CSSProperties;
}) {
  const { months, period, setPeriod } = state;
  if (!period || !months.length) return null;
  return (
    <div role="group" aria-label={String(period.year)} style={{ ...S.chips, ...style }}>
      {months.map((month) => {
        const active = period.month === month;
        return (
          <button key={month} type="button" aria-pressed={active} aria-label={periodName({ year: period.year, month })}
            style={{ ...S.chip, ...chipStyle, ...(active ? S.chipActive : {}) }}
            onClick={() => setPeriod({ year: period.year, month: active ? null : month })}>
            {monthName(month, 'short')}
          </button>
        );
      })}
    </div>
  );
}

/** Messages, tiles, charts and lists of the chosen period. */
export function RecapContent({ state }: { state: RecapState }) {
  const { recap, loading, message, openArtist, openAlbum, playSong } = state;
  return (
    <>
      {recap?.historyFrom && recap.enough && (
        <p style={S.note}><ClockIcon size={14} />{historyNote(recap.historyFrom)}</p>
      )}
      {message && (
        <p role={message.failed ? 'alert' : 'status'} style={{ ...S.note, ...(message.failed ? S.failed : {}) }}>
          {message.text}
        </p>
      )}
      {!loading && !message?.failed && !recap?.enough && <p style={S.empty}>{NOT_ENOUGH_PLAYS}</p>}
      {recap?.enough && (
        <div style={{ ...S.content, opacity: loading ? 0.5 : 1 }} aria-busy={loading}>
          <Tiles recap={recap} />
          <div style={S.charts}>
            {recap.byMonth.length > 0 && (
              <Card>
                <RecapChart title="By month" icon={<CalendarIcon />} bars={recap.byMonth}
                  name={(month) => monthName(month)} tick={(month) => monthName(month, 'short')} />
              </Card>
            )}
            <Card>
              <RecapChart title="By time of day" icon={<SunIcon />} bars={recap.byHour}
                name={hourName} tick={(hour) => (hour % 6 === 0 ? hourName(hour) : '')} />
            </Card>
            {recap.byDecade.length > 0 && (
              <Card>
                <RecapChart title="By decade" icon={<AlbumIcon />} bars={recap.byDecade}
                  name={(decade) => `${decade}s`} tick={(decade) => `${decade}s`} />
              </Card>
            )}
          </div>
          <div style={S.lists}>
            <TopList title="Top artists" icon={<PersonIcon />} entries={recap.artists} onOpen={openArtist}
              art={(entry) => entry.id != null && api.artistPhotoUrl(entry.id, 300)} round />
            <TopList title="Top albums" icon={<AlbumIcon />} entries={recap.albums} onOpen={openAlbum}
              art={(entry) => entry.albumId != null && api.albumArtUrl(entry.albumId, 300)} />
            <TopList title="Top songs" icon={<NoteIcon />} entries={recap.tracks} onOpen={playSong}
              art={(entry) => entry.albumId != null && api.albumArtUrl(entry.albumId, 300)} />
            <TopList title="Top genres" icon={<GenreIcon />} entries={recap.genres} wide />
          </div>
        </div>
      )}
    </>
  );
}

function Card({ wide = false, children }: { wide?: boolean; children: React.ReactNode }) {
  const vintage = useVintageStyle();
  return (
    <section style={{ ...hybridHomeStyles.card, ...(vintage ? vintage.styles.homeCard : {}), ...S.card, ...(wide ? S.wide : {}) }}>
      {children}
    </section>
  );
}

function Tiles({ recap }: { recap: Recap }) {
  const days = (count: number) => `${count} ${count === 1 ? 'day' : 'days'}`;
  const tiles: [string, string, React.ReactNode][] = [
    ['Listening time', formatHours(recap.seconds), <ClockIcon size={20} key="i" />],
    ['Songs played', recap.plays.toLocaleString(), <NoteIcon size={20} key="i" />],
    ['Days with music', recap.activeDays.toLocaleString(), <CalendarIcon size={20} key="i" />],
    ['Longest streak', days(recap.longestStreak), <StreakIcon size={20} key="i" />],
  ];
  if (recap.newArtists) {
    tiles.push(['New artists', recap.newArtists.count.toLocaleString(), <NewArtistIcon size={20} key="i" />]);
  }
  return (
    <div style={S.tiles}>
      {tiles.map(([label, value, icon]) => (
        <div key={label} style={S.tile}>
          <span style={S.icon}>{icon}</span>
          <span style={S.tileText}><span style={S.tileValue}>{value}</span><span style={S.muted}>{label}</span></span>
        </div>
      ))}
    </div>
  );
}

function TopList({ title, icon, entries, art, round = false, wide = false, onOpen }: {
  title: string;
  icon: React.ReactNode;
  entries: RecapEntry[];
  /** Picture of a row; lists without one leave it out. */
  art?: (entry: RecapEntry) => string | false;
  round?: boolean;
  /** Across the page, rows side by side. */
  wide?: boolean;
  onOpen?: (id: NonNullable<RecapEntry['id']>) => void;
}) {
  if (!entries.length) return null;
  return (
    <Card wide={wide}>
      <h2 style={S.h2}><span style={S.icon}>{icon}</span>{title}</h2>
      <ol style={wide ? S.wideList : S.list} aria-label={title}>
        {entries.slice(0, ROWS).map((entry, index) => {
          const { id } = entry;
          const row = (
            <>
              <span style={S.rank}>{index + 1}</span>
              {art && (
                <span style={{ ...S.thumb, ...(round ? S.round : {}) }}>
                  <ArtImage src={art(entry) || null} alt="" imgStyle={S.thumbImage} fallback={icon} />
                </span>
              )}
              <span style={S.names}>
                <span style={S.name}>{entry.name}</span>
                {entry.artist && <span style={{ ...S.muted, ...S.cut }}>{entry.artist}</span>}
              </span>
              <span style={S.plays}>{formatPlays(entry.plays)}</span>
            </>
          );
          return (
            <li key={`${id ?? entry.name}-${index}`}>
              {id != null && onOpen
                ? <button type="button" className="home-list-hover" style={{ ...S.row, ...S.rowButton }} onClick={() => onOpen(id)}>{row}</button>
                : <div style={S.row}>{row}</div>}
            </li>
          );
        })}
      </ol>
    </Card>
  );
}

const S: Record<string, React.CSSProperties> = {
  phoneButton: { width: 44, height: 44 },
  icon: { display: 'inline-flex', flexShrink: 0, color: 'var(--accent)', opacity: 0.85 },
  chips: { display: 'flex', flexWrap: 'wrap', gap: 8 },
  chip: {
    display: 'inline-flex', alignItems: 'center', gap: 7, minHeight: 34, padding: '0 13px', borderRadius: 999,
    border: '1px solid var(--border)', background: 'var(--surface)', color: 'var(--text-muted)', cursor: 'pointer',
    fontFamily: 'inherit', fontSize: 13, fontWeight: 600,
  },
  chipActive: {
    borderColor: 'var(--accent)', color: 'var(--accent)', background: 'color-mix(in srgb, var(--accent) 12%, transparent)',
  },
  note: { margin: 0, display: 'inline-flex', alignItems: 'center', gap: 7, fontSize: 13, color: 'var(--text-muted)' },
  failed: { color: 'var(--danger)' },
  empty: { margin: 0, padding: '48px 0', textAlign: 'center', fontSize: 15, color: 'var(--text-muted)' },
  content: { display: 'flex', flexDirection: 'column', gap: 16, transition: 'opacity 150ms ease' },
  tiles: { display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(150px, 100%), 1fr))', gap: 12 },
  tile: {
    display: 'flex', alignItems: 'center', gap: 12, padding: '14px 16px', borderRadius: 16,
    border: '1px solid var(--divider-subtle)', background: 'var(--surface)',
  },
  tileText: { display: 'flex', flexDirection: 'column', gap: 2, minWidth: 0 },
  tileValue: { fontSize: 22, fontWeight: 700, color: 'var(--text)', lineHeight: 1.1 },
  muted: { fontSize: 13, color: 'var(--text-muted)' },
  cut: { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  charts: { display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(320px, 100%), 1fr))', gap: 16 },
  lists: { display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(320px, 100%), 1fr))', gap: 16, alignItems: 'start' },
  card: { minWidth: 0, display: 'flex', flexDirection: 'column', gap: 14 },
  h2: { margin: 0, display: 'inline-flex', alignItems: 'center', gap: 8, fontSize: 16, color: 'var(--text)' },
  list: { listStyle: 'none', margin: 0, padding: 0, display: 'flex', flexDirection: 'column', gap: 2 },
  wide: { gridColumn: '1 / -1' },
  wideList: {
    listStyle: 'none', margin: 0, padding: 0, display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(200px, 1fr))',
    gap: '2px 16px',
  },
  row: {
    display: 'flex', alignItems: 'center', gap: 10, width: '100%', minHeight: 48, padding: '4px 6px', boxSizing: 'border-box',
    borderRadius: 10, color: 'var(--text)', fontFamily: 'inherit', textAlign: 'left',
  },
  rowButton: { border: 'none', background: 'transparent', cursor: 'pointer' },
  rank: { width: 20, flexShrink: 0, textAlign: 'right', fontSize: 13, color: 'var(--text-muted)', fontVariantNumeric: 'tabular-nums' },
  thumb: {
    width: 38, height: 38, flexShrink: 0, borderRadius: 8, overflow: 'hidden', display: 'flex', alignItems: 'center',
    justifyContent: 'center', background: 'var(--surface-hover)', color: 'var(--text-muted)',
  },
  round: { borderRadius: '50%' },
  thumbImage: { width: 38, height: 38, objectFit: 'cover', display: 'block' },
  names: { flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 1 },
  name: { fontSize: 14, fontWeight: 600, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  plays: { flexShrink: 0, fontSize: 13, color: 'var(--text-muted)', fontVariantNumeric: 'tabular-nums' },
};
