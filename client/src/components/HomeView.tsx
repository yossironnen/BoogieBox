/**
 * Defines the Home View React component and related UI helpers.
 */

import FavouritesWidget from './FavouritesWidget';
import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api } from '../api';
import { useHomeData } from '../hooks/useHomeData';
import { homeSnapshot, invalidateHomeData, updateHomeData } from '../homeCache';
import { useScanActivityRefresh } from '../hooks/useScanActivityRefresh';
import { RECAP_TITLE } from '../recap/recap';
import { RecapIcon } from '../recap/recapIcons';
import type { Album, LatestAlbum, Artist, ClientEntityId, Genre, HomeGenreSummary, Library, ListeningDay, Stats, Track, Playlist, PlaylistTrack, HomeTopRated, UserListening } from '../types';
import type { EntityId } from '../entityId';
import { HYBRID_ARTWORK_HOVER, hybridHomeStyles } from '../hybridPreview';
import { useVintageStyle } from '../vintageThemes';
import ArtImage from './ArtImage';
import CommandBar from './CommandBar';
import SmartPlaylistEditor, { SmartIcon, lengthLabel } from './SmartPlaylistEditor';
import { SMART_IDEAS, genrePreset, type SmartIdeaId, type SmartPreset } from '../smartPlaylistRules';
import VintageRecord, { VINTAGE_SLEEVE_COVER_STYLE } from './VintageRecord';

function safeLocalStorageGet(key: string): string | null {
  try {
    if (typeof localStorage === 'undefined' || typeof localStorage.getItem !== 'function') return null;
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function safeLocalStorageSet(key: string, value: string): void {
  try {
    if (typeof localStorage === 'undefined' || typeof localStorage.setItem !== 'function') return;
    localStorage.setItem(key, value);
  } catch {}
}

// ─── Lazy-loaded album cover (reused from previous implementation) ───────────

function HomeAlbumCover({ albumId, title, size = 150 }: { albumId: ClientEntityId; title: string; size?: number }) {
  const [phase, setPhase] = useState<'idle' | 'loading' | 'image' | 'none'>('idle');
  const containerRef = useRef<HTMLDivElement>(null);
  const hasStarted = useRef(false);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting && !hasStarted.current) {
          hasStarted.current = true;
          observer.disconnect();
          setPhase('loading');
        }
      },
      { rootMargin: '200px' },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    if (phase === 'idle' && hasStarted.current) {
      setPhase('loading');
    }
  }, [phase, albumId]);

  if (phase === 'image' || phase === 'loading') {
    return (
      <ArtImage
        src={api.albumArtUrl(albumId, 300)}
        alt={title}
        imgStyle={{ width: size, height: size, objectFit: 'cover', display: 'block' }}
        onLoadStateChange={(state) => setPhase(state === 'loaded' ? 'image' : state === 'error' ? 'none' : 'loading')}
      />
    );
  }
  return (
    <div ref={containerRef} style={{
      width: size, height: size,
      backgroundColor: 'var(--bg)', color: 'var(--text-muted)',
      display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 13,
    }}>
      {phase === 'idle' ? '' : 'No Cover'}
    </div>
  );
}

// ─── Widget Card wrapper ─────────────────────────────────────────────────────

function WidgetCard({
  title, span, className, titleClassName, hybridDesign = false, hero = false,
  headerless = false, headerExtra, lead, testId, children,
}: {
  title: string;
  span?: boolean;
  className?: string;
  titleClassName?: string;
  hybridDesign?: boolean;
  /** Larger (italic in Vintage) title for the page's lead card. */
  hero?: boolean;
  /** No title row and no collapse toggle: the content brings its own header. */
  headerless?: boolean;
  /** Controls placed in the title row, before the collapse toggle. */
  headerExtra?: React.ReactNode;
  /** Content above the title row that stays visible when the card is collapsed. */
  lead?: React.ReactNode;
  testId?: string;
  children: React.ReactNode;
}) {
  const vintage = useVintageStyle();
  const storageKey = `boogiebox-pane-collapsed-${title}`;
  const [collapsed, setCollapsed] = React.useState(() =>
    safeLocalStorageGet(storageKey) === 'true'
  );

  const toggle = () => {
    const next = !collapsed;
    setCollapsed(next);
    safeLocalStorageSet(storageKey, String(next));
  };

  const isCollapsed = !headerless && collapsed;

  return (
    <div
      className={className}
      data-testid={testId}
      style={{
      backgroundColor: 'color-mix(in srgb, var(--surface) 92%, transparent)',
      border: '1px solid color-mix(in srgb, var(--border) 70%, transparent)',
      borderRadius: 18,
      padding: '20px 22px',
      gridColumn: span ? '1 / -1' : undefined,
      minWidth: 0,
      boxShadow: 'inset 0 1px 0 rgba(255,255,255,0.03)',
      ...(hybridDesign ? hybridHomeStyles.card : {}),
      ...(vintage ? vintage.styles.homeCard : {}),
    }}
    >
      {lead}
      {!headerless && (
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10, marginBottom: collapsed ? 0 : 16 }}>
        <div
          className={titleClassName}
          style={{
          fontSize: 20, fontWeight: 700, color: 'var(--text)',
          letterSpacing: -0.4,
          ...(hybridDesign ? hybridHomeStyles.cardTitle : {}),
          ...(vintage ? vintage.styles.homeCardTitle : {}),
          ...(vintage && hero ? vintage.styles.homeHeroTitle : {}),
        }}
        >
          {title}
        </div>
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, marginLeft: 'auto' }}>
          {!collapsed && headerExtra}
          <button
            onClick={toggle}
            title={collapsed ? 'Expand' : 'Collapse'}
            style={{
              background: 'none', border: 'none', cursor: 'pointer',
              color: 'var(--text-muted)', padding: '0 4px', lineHeight: 1,
              fontSize: 18, opacity: 0.7,
            }}
          >
            {collapsed ? '▸' : '▾'}
          </button>
        </div>
      </div>
      )}
      {!isCollapsed && children}
    </div>
  );
}

function StreakIcon({ size = 14, style }: { size?: number; style?: React.CSSProperties }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={style}>
      <path d="M12 2c1 3-2 4-2 7a3 3 0 0 0 6 0c1 2-1 4-1 4a6 6 0 1 1-9-8c0 2 1 3 2 3-1-3 1-5 4-6z" />
    </svg>
  );
}

function RecordStreakIcon({ size = 14, style }: { size?: number; style?: React.CSSProperties }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={style}>
      <path d="M8 21h8M12 17v4M7 4h10v5a5 5 0 0 1-10 0z" />
      <path d="M17 5h3v2a3 3 0 0 1-3 3M7 5H4v2a3 3 0 0 0 3 3" />
    </svg>
  );
}

function ListeningTimeIcon({ size = 14, style }: { size?: number; style?: React.CSSProperties }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={style}>
      <circle cx="12" cy="12" r="9" />
      <path d="M12 7v5l4 2" />
    </svg>
  );
}

function TopArtistIcon({ size = 14, style }: { size?: number; style?: React.CSSProperties }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={style}>
      <path d="M12 2 14.4 8.6 21 9.3 16 13.6 17.5 20.2 12 16.7 6.5 20.2 8 13.6 3 9.3 9.6 8.6z" />
    </svg>
  );
}

function GenreIcon({ size = 14, style }: { size?: number; style?: React.CSSProperties }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={style}>
      <path d="M20.6 12.4 12.6 20.4a2 2 0 0 1-2.8 0l-6.2-6.2a2 2 0 0 1 0-2.8L11.6 3.4a2 2 0 0 1 1.4-.6H19a2 2 0 0 1 2 2v6.2a2 2 0 0 1-.4 1.4z" />
      <circle cx="16" cy="8" r="1.4" fill="currentColor" stroke="none" />
    </svg>
  );
}

function GenreCollage({ albumIds, size = 48 }: { albumIds: ClientEntityId[]; size?: number }) {
  const ids = albumIds.slice(0, 4);
  const fallbackCount = Math.max(0, 4 - ids.length);
  return (
    <div style={{ ...H.smartGenreCollage, width: size, height: size, borderRadius: Math.round(size / 4) }}>
      {ids.map((albumId) => (
        <div key={albumId} style={H.smartGenreCollageTile}>
          <ArtImage src={api.albumArtUrl(albumId, 300)} alt="" imgStyle={H.smartGenreCollageArt} />
        </div>
      ))}
      {Array.from({ length: fallbackCount }, (_, index) => (
        <div key={`fallback-${index}`} style={{ ...H.smartGenreCollageTile, ...H.smartGenreCollageFallback }} />
      ))}
    </div>
  );
}



function PlusIcon({ size = 18, style }: { size?: number; style?: React.CSSProperties }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={style}>
      <path d="M12 5v14M5 12h14" />
    </svg>
  );
}

function ChevronUpIcon({ size = 14, style }: { size?: number; style?: React.CSSProperties }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={style}>
      <path d="m18 15-6-6-6 6" />
    </svg>
  );
}

function SearchIcon({ size = 14, style }: { size?: number; style?: React.CSSProperties }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={style}>
      <circle cx="11" cy="11" r="8" />
      <path d="m21 21-4.3-4.3" />
    </svg>
  );
}




// ─── Recent Albums Carousel ──────────────────────────────────────────────────

function PlayIcon({ size = 14 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <polygon points="5,3 19,12 5,21" />
    </svg>
  );
}

const RECENT_ALBUMS_LIMIT = 24;

function RecentAlbumsWidget({
  refreshKey,
  onOpenAlbum,
  onPlayTrack,
  hybridDesign,
}: {
  refreshKey: number;
  onOpenAlbum: (album: Album) => void;
  onPlayTrack: (track: Track, allTracks?: Track[]) => void;
  hybridDesign: boolean;
}) {
  const vintage = useVintageStyle();
  const { data: albums, loading } = useHomeData<LatestAlbum[]>(
    'latest:24', () => api.latestAlbums(RECENT_ALBUMS_LIMIT), [], refreshKey,
  );
  const [hoveredAlbumId, setHoveredAlbumId] = useState<ClientEntityId | null>(null);

  // Refresh all mounted Home widgets during scans, preserving visible data and scroll.
  useScanActivityRefresh(useCallback(() => invalidateHomeData(), []));

  if (loading) return <div style={H.widgetEmpty}>Loading...</div>;
  if (albums.length === 0) return <div style={H.widgetEmpty}>No albums yet</div>;

  return (
    <div style={{
      display: 'flex', gap: 12, overflowX: 'auto', paddingBottom: 8,
      // Room for the record peeking out of each sleeve (and its hover slide).
      ...(vintage ? vintage.styles.recentAlbumRow : {}),
    }}>
      {albums.map(album => (
        <button
          key={album.id}
          onClick={() => onOpenAlbum(album)}
          onMouseEnter={() => setHoveredAlbumId(album.id)}
          onMouseLeave={() => setHoveredAlbumId((prev) => (prev === album.id ? null : prev))}
          title={`${album.title} — ${album.album_artist || album.artist || 'Unknown Artist'}`}
          style={{
            flexShrink: 0, width: 150, border: '1px solid',
            borderColor: hybridDesign
              ? 'transparent'
              : hoveredAlbumId === album.id
              ? 'color-mix(in srgb, var(--accent) 34%, var(--border))'
              : 'var(--border)',
            borderRadius: 8,
            backgroundColor: hybridDesign
              ? 'transparent'
              : hoveredAlbumId === album.id
              ? 'color-mix(in srgb, var(--accent) 12%, var(--bg))'
              : 'var(--bg)',
            overflow: 'hidden',
            cursor: 'pointer', padding: 0, textAlign: 'left',
            fontFamily: 'inherit', color: 'inherit',
            ...(vintage ? vintage.styles.recentAlbumTile : {}),
          }}
        >
          <div
            data-hybrid-recent-album-art={hybridDesign ? album.id : undefined}
            style={{
              ...H.recentAlbumArtWrap,
              ...(hybridDesign ? H.recentAlbumArtWrapHybrid : {}),
              ...(hybridDesign && hoveredAlbumId === album.id
                ? H.recentAlbumArtWrapHybridHovered
                : {}),
              ...(vintage ? vintage.styles.recentAlbumSleeve : {}),
            }}
          >
            <VintageRecord albumId={album.id} hovered={hoveredAlbumId === album.id} />
            {vintage ? (
              <div style={{ ...VINTAGE_SLEEVE_COVER_STYLE, ...vintage.styles.sleeveCover }}>
                <HomeAlbumCover albumId={album.id} title={album.title} size={150} />
              </div>
            ) : (
              <HomeAlbumCover albumId={album.id} title={album.title} size={150} />
            )}
            {hybridDesign ? (
              <div
                data-hybrid-art-hover-overlay="recent-album"
                aria-hidden="true"
                style={{
                  ...H.recentAlbumArtHoverOverlay,
                  opacity: hoveredAlbumId === album.id ? 1 : 0,
                }}
              />
            ) : null}
            <span
              role="button"
              aria-label={`Play album ${album.title}`}
              title="Play album"
              style={{
                ...H.recentAlbumPlayBtn,
                opacity: hoveredAlbumId === album.id ? 1 : 0,
                pointerEvents: hoveredAlbumId === album.id ? 'auto' : 'none',
              }}
              onClick={async (e) => {
                e.stopPropagation();
                const tracks = await api.albumTracks(album.id);
                if (tracks.length > 0) onPlayTrack(tracks[0], tracks);
              }}
            >
              <PlayIcon size={14} />
            </span>
          </div>
          <div style={{ padding: '8px 10px' }}>
            <div style={{
              fontSize: 14, fontWeight: 600, color: 'var(--text)',
              overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
            }}>{album.title}</div>
            <div style={{
              fontSize: 13, color: 'var(--text-muted)', marginTop: 2,
              overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
            }}>{album.album_artist || album.artist || 'Unknown Artist'}</div>
          </div>
        </button>
      ))}
    </div>
  );
}

/** Top Artist Aria Label is part of this module's public API. */
export function topArtistAriaLabel(artistName: string): string {
  return `Open artist ${artistName}`;
}

/** Top Rated Album Aria Label is part of this module's public API. */
export function topRatedAlbumAriaLabel(album: Album): string {
  return `Open album ${album.title}`;
}

/** Top Rated Track Aria Label is part of this module's public API. */
export function topRatedTrackAriaLabel(track: Track): string {
  const title = track.title?.trim() || track.file_name;
  return `Play ranked track ${title}`;
}

/** Select Top Genres is part of this module's public API. */
export function selectTopGenres<T extends { track_count: number }>(genres: T[], limit = 10): T[] {
  return [...genres]
    .sort((a, b) => b.track_count - a.track_count)
    .slice(0, limit);
}

/** Top Genre Aria Label is part of this module's public API. */
export function topGenreAriaLabel(genreName: string): string {
  return `Open genre ${genreName}`;
}

/** Select Recently Played Tracks is part of this module's public API. */
export function selectRecentlyPlayedTracks(tracks: Track[], limit = 10): Track[] {
  return tracks
    .filter((track) => Boolean(track.last_played_at))
    .slice(0, limit);
}

/** Recently Played Aria Label is part of this module's public API. */
export function recentlyPlayedAriaLabel(track: Track): string {
  const title = track.title?.trim() || track.file_name;
  return `Play ${title}`;
}

/** Select Top Played Tracks is part of this module's public API. */
export function selectTopPlayedTracks(tracks: Track[], limit = 10): Track[] {
  return [...tracks]
    .filter((track) => Number(track.play_count ?? 0) > 0)
    .sort((a, b) => {
      const countDiff = Number(b.play_count ?? 0) - Number(a.play_count ?? 0);
      if (countDiff !== 0) return countDiff;
      const bPlayed = b.last_played_at ? Date.parse(b.last_played_at) : 0;
      const aPlayed = a.last_played_at ? Date.parse(a.last_played_at) : 0;
      if (bPlayed !== aPlayed) return bPlayed - aPlayed;
      return String(b.id).localeCompare(String(a.id));
    })
    .slice(0, limit);
}

/** Select Most Played Artists is part of this module's public API. */
export function selectMostPlayedArtists(artists: Artist[], limit = 10): Artist[] {
  return [...artists]
    .filter((artist) => Number(artist.play_count ?? 0) > 0)
    .sort((a, b) => {
      const countDiff = Number(b.play_count ?? 0) - Number(a.play_count ?? 0);
      if (countDiff !== 0) return countDiff;
      return a.name.localeCompare(b.name);
    })
    .slice(0, limit);
}

/** Top Played Track Aria Label is part of this module's public API. */
export function topPlayedTrackAriaLabel(track: Track): string {
  const title = track.title?.trim() || track.file_name;
  return `Play ${title}`;
}

/** Most Played Artist Aria Label is part of this module's public API. */
export function mostPlayedArtistAriaLabel(artistName: string): string {
  return `Open artist ${artistName}`;
}

function TopRatedWidget({
  refreshKey,
  onOpenArtist,
  onOpenAlbum,
  onPlayTrack,
}: {
  refreshKey: number;
  onOpenArtist: (artist: Artist) => void;
  onOpenAlbum: (album: Album) => void;
  onPlayTrack: (track: Track, allTracks?: Track[]) => void;
}) {
  const { data: items, loading } = useHomeData<HomeTopRated>(
    'top-rated:3', () => api.homeTopRated(3), { artists: [], albums: [], tracks: [] }, refreshKey,
  );
  const displayItems = useMemo(() => ({
    artists: items.artists.slice(0, 3),
    albums: items.albums.slice(0, 3),
    tracks: items.tracks.slice(0, 3),
  }), [items]);

  if (loading) return <div style={H.widgetEmpty}>Loading...</div>;
  if (!items.artists.length && !items.albums.length && !items.tracks.length) {
    return <div style={H.widgetEmpty}>Rate some artists, albums, or tracks to build your rankings</div>;
  }

  const renderSectionTitle = (title: string) => <div style={H.topRatedSectionTitle}>{title}</div>;
  const renderRating = (rating: number | null | undefined) => (
    <div style={H.topRatedRating}>{rating != null ? `${rating.toFixed(1)}★` : ''}</div>
  );
  const renderThumb = ({
    alt,
    src,
    fallback,
  }: {
    alt: string;
    src: string | null;
    fallback: string;
  }) => (
    <div style={{ ...H.topRatedThumbWrap, borderRadius: 8 }}>
      {src ? (
        <ArtImage
          src={src}
          alt={alt}
          imgStyle={{ ...H.topRatedThumbImage, borderRadius: 8 }}
        />
      ) : (
        <div style={{ ...H.topRatedThumbFallback, borderRadius: 8 }}>
          {fallback}
        </div>
      )}
    </div>
  );

  return (
    <div style={H.topRatedCard}>
      {displayItems.artists.length > 0 && (
        <div style={H.topRatedSection}>
          {renderSectionTitle('Artists')}
          <div style={H.topRatedSectionRows}>
            {displayItems.artists.map((artist, index) => (
              <button
                key={`artist-${artist.id}`}
                onClick={() => onOpenArtist(artist)}
                className="home-list-hover"
                style={H.topRatedRowButton}
                title={`Open ${artist.name}`}
                aria-label={topArtistAriaLabel(artist.name)}
              >
                <div style={H.topRatedRank}>{index + 1}</div>
                {renderThumb({
                  alt: artist.name,
                  src: api.artistPhotoUrl(artist.id, 300),
                  fallback: 'A',
                })}
                <div style={H.topRatedTextWrap}>
                  <div style={H.topRatedPrimary}>{artist.name}</div>
                  <div style={H.topRatedSecondary}>
                    {`${Number(artist.album_count ?? 0).toLocaleString()} albums • ${Number(artist.track_count ?? 0).toLocaleString()} tracks`}
                  </div>
                </div>
                {renderRating(artist.rating)}
              </button>
            ))}
          </div>
        </div>
      )}
      {displayItems.albums.length > 0 && (
        <div style={H.topRatedSection}>
          {renderSectionTitle('Albums')}
          <div style={H.topRatedSectionRows}>
            {displayItems.albums.map((album, index) => (
              <button
                key={`album-${album.id}-${index}`}
                onClick={() => onOpenAlbum(album)}
                className="home-list-hover"
                style={H.topRatedRowButton}
                title={`Open ${album.title}`}
                aria-label={topRatedAlbumAriaLabel(album)}
              >
                <div style={H.topRatedRank}>{index + 1}</div>
                {renderThumb({
                  alt: album.title,
                  src: api.albumArtUrl(album.id, 300),
                  fallback: 'AL',
                })}
                <div style={H.topRatedTextWrap}>
                  <div style={H.topRatedPrimary}>{album.title}</div>
                  <div style={H.topRatedSecondary}>{album.album_artist || album.artist || 'Unknown Artist'}</div>
                </div>
                {renderRating(album.rating)}
              </button>
            ))}
          </div>
        </div>
      )}
      {displayItems.tracks.length > 0 && (
        <div style={H.topRatedSection}>
          {renderSectionTitle('Tracks')}
          <div style={H.topRatedSectionRows}>
            {displayItems.tracks.map((track, index) => {
              const title = track.title || track.file_name;
              const artist = track.artist || 'Unknown Artist';
              return (
                <button
                  key={`track-${track.id}`}
                  onClick={() => onPlayTrack(track, displayItems.tracks)}
                  className="home-list-hover"
                  style={H.topRatedRowButton}
                  title={`Play ${title}`}
                  aria-label={topRatedTrackAriaLabel(track)}
                >
                  <div style={H.topRatedRank}>{index + 1}</div>
                  {renderThumb({
                    alt: track.album || title,
                    src: track.album_id ? api.albumArtUrl(track.album_id, 300) : null,
                    fallback: 'TR',
                  })}
                  <div style={H.topRatedTextWrap}>
                    <div style={H.topRatedPrimary}>{title}</div>
                    <div style={H.topRatedSecondary}>{track.album ? `${artist} • ${track.album}` : artist}</div>
                  </div>
                  {renderRating(track.rating)}
                </button>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}

// ─── Genre Breakdown Widget ──────────────────────────────────────────────────

function useGenreCovers(genres: HomeGenreSummary[]): Record<string, ClientEntityId[]> {
  const labels = genres.slice(0, 6).map(genre => genre.label);
  const key = `covers:${JSON.stringify(labels)}`;
  return useHomeData<Record<string, ClientEntityId[]>>(
    key,
    async () => {
      const previous = homeSnapshot(key).data as Record<string, ClientEntityId[]> | undefined;
      return Object.fromEntries(await Promise.all(labels.map(async label => (
        [label, await api.homeGenreCovers(label).catch(() => previous?.[label] ?? [])] as const
      ))));
    },
    {}, 0, labels.length > 0,
  ).data;
}

function HomeGenresWidget({
  genres,
  onOpenGenre,
  onBrowseMusic,
}: {
  genres: HomeGenreSummary[];
  onOpenGenre: (genre: string) => void;
  onBrowseMusic: () => void;
}) {
  const items = useMemo(() => selectTopGenres(genres, 6), [genres]);
  const genreAlbumIds = useGenreCovers(genres);

  if (genres.length === 0) return <div style={H.widgetEmpty}>No genre data yet</div>;

  const max = items[0]?.track_count || 1;

  return (
    <div style={H.genreDiscoveryWrap}>
      <div style={H.genreDiscoveryIntro}>
        Jump into the sounds you actually have.
      </div>
      <div style={H.genreDiscoveryList}>
        {items.map((item) => (
          <button
            key={item.canonical_key}
            onClick={() => onOpenGenre(item.label)}
            className="home-list-hover"
            style={H.genreDiscoveryRow}
            title={`Browse ${item.label}`}
            aria-label={topGenreAriaLabel(item.label)}
          >
            <div style={H.genreDiscoveryThumb}>
              {genreAlbumIds[item.label]?.[0]
                ? <ArtImage src={api.albumArtUrl(genreAlbumIds[item.label][0], 300)} alt="" imgStyle={H.genreDiscoveryThumbImg} wrapperStyle={H.genreDiscoveryThumbWrap} />
                : <GenreIcon size={16} style={H.genreDiscoveryIcon} />}
            </div>
            <div style={H.genreDiscoveryText}>
              <div style={H.genreDiscoveryName}>{item.label}</div>
              <div style={H.genreDiscoveryMeta}>
                {`${item.artist_count.toLocaleString()} artists • ${item.album_count.toLocaleString()} albums`}
              </div>
            </div>
            <div style={H.genreDiscoveryBarRail}>
              <div
                style={{
                  ...H.genreDiscoveryBarFill,
                  width: `${Math.max(8, (item.track_count / max) * 100)}%`,
                }}
              />
            </div>
            <div style={H.genreDiscoveryCount}>{item.track_count.toLocaleString()}</div>
          </button>
        ))}
      </div>
      <button
        type="button"
        onClick={onBrowseMusic}
        style={H.genreDiscoveryFooterBtn}
        aria-label="Browse all genres in music"
      >
        Browse all genres
      </button>
    </div>
  );
}

const SMART_IDEA_ICONS: Record<SmartIdeaId, string> = {
  recently_added: 'M4 5h16v16H4zM4 10h16M12 13v5M9.5 15.5h5',
  forgotten_favourites: 'm12 3 2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9z',
  never_played: 'M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0zM12 7v5l3 2',
  most_played: 'M9 18V5l12-2v13M6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM18 19a3 3 0 1 0 0-6 3 3 0 0 0 0 6z',
};

function SmartIdeaIcon({ id, size = 22 }: { id: SmartIdeaId; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" style={H.smartIdeaIcon}>
      <path d={SMART_IDEA_ICONS[id]} />
    </svg>
  );
}

function smartCardMeta(playlist: Playlist): string {
  const count = `${playlist.track_count.toLocaleString()} track${playlist.track_count === 1 ? '' : 's'}`;
  return playlist.total_duration ? `${count} · ${lengthLabel(playlist.total_duration)}` : count;
}

/** Home's smart playlist starters: genre cards, ideas and the user's own smart playlists. */
function HomeSmartPlaylistsPanel({
  quickGenres,
  allGenres,
  onOpenPlaylist,
  onOpenPlaylists,
  onPlayPlaylist,
}: {
  quickGenres: HomeGenreSummary[];
  allGenres: Genre[];
  onOpenPlaylist: (playlistId: EntityId) => void;
  onOpenPlaylists: () => void;
  onPlayPlaylist: (playlist: Playlist, tracks: PlaylistTrack[]) => void;
}) {
  const { data: playlists } = useHomeData<Playlist[]>('playlists', () => api.playlists.list(), []);
  const [pickedGenres, setPickedGenres] = useState<string[]>([]);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [genreSearch, setGenreSearch] = useState('');
  const [editor, setEditor] = useState<{ preset: SmartPreset | null } | null>(null);
  const [status, setStatus] = useState<{ playlist: Playlist; played: boolean } | null>(null);
  const genreAlbumIds = useGenreCovers(quickGenres);

  const mine = useMemo(() => playlists
    .filter(p => p.kind === 'smart')
    .sort((a, b) => String(b.updated_at ?? '').localeCompare(String(a.updated_at ?? '')))
    .slice(0, 4), [playlists]);

  const filteredGenres = useMemo(() => {
    const query = genreSearch.trim().toLowerCase();
    if (!query) return allGenres;
    return allGenres.filter((genre) => genre.genre.toLowerCase().includes(query));
  }, [allGenres, genreSearch]);

  const toggleGenre = (genreName: string) => {
    setPickedGenres((current) => (
      current.includes(genreName) ? current.filter((value) => value !== genreName) : [...current, genreName]
    ));
  };

  /** Plays a smart playlist from its freshly refreshed tracks; false when it has none. */
  const play = async (playlist: Playlist): Promise<boolean> => {
    try {
      const snapshot = await api.playlists.snapshot(playlist.id);
      if (!snapshot.tracks.length) return false;
      onPlayPlaylist(snapshot.playlist, snapshot.tracks);
      return true;
    } catch (error) {
      console.error('Could not play smart playlist', error);
      return false;
    }
  };

  const remember = (created: Playlist) => {
    setEditor(null);
    updateHomeData<Playlist[]>('playlists', (previous = []) => (
      previous.some(p => p.id === created.id) ? previous : [created, ...previous]
    ));
  };

  return (
    <section aria-labelledby="home-smart-title" style={H.smartPanel}>
      <div style={H.smartPanelHead}>
        <div style={H.smartHeaderLeft}>
          <div style={H.smartHeaderIconWrap}><SmartIcon size={20} /></div>
          <h3 id="home-smart-title" style={H.smartLabel}>Smart playlists</h3>
        </div>
        <div style={H.smartHeaderActions}>
          <button type="button" style={H.smartLinkBtn} onClick={onOpenPlaylists}>See all</button>
          <button
            type="button"
            style={H.smartIconBtn}
            onClick={() => setEditor({ preset: null })}
            aria-label="New smart playlist"
            aria-haspopup="dialog"
            title="New smart playlist"
          >
            <PlusIcon size={17} />
          </button>
        </div>
      </div>

      {mine.length > 0 && (
        <>
          <div style={H.smartSectionLabel}>Your smart playlists</div>
          <div style={H.smartMineGrid}>
            {mine.map((playlist) => (
              <div key={playlist.id} style={H.smartMineCard}>
                <GenreCollage albumIds={playlist.art_album_ids ?? []} size={44} />
                <button
                  type="button"
                  style={H.smartMineOpen}
                  onClick={() => onOpenPlaylist(playlist.id)}
                  aria-label={`${playlist.name} — Smart playlist · ${smartCardMeta(playlist)}`}
                  title={`Open ${playlist.name}`}
                >
                  <span style={H.smartMineName}>{playlist.name}</span>
                  <span style={H.smartMineMeta}>Smart · {smartCardMeta(playlist)}</span>
                </button>
                <button
                  type="button"
                  style={H.smartPlayBtn}
                  onClick={() => { void play(playlist); }}
                  aria-label={`Play ${playlist.name}`}
                  title={`Play ${playlist.name}`}
                >
                  <PlayIcon size={15} />
                </button>
              </div>
            ))}
          </div>
        </>
      )}

      <div style={H.smartSectionLabel}>Start from a genre</div>
      {!pickerOpen && (
        <div style={H.smartQuickGrid}>
          {quickGenres.slice(0, 5).map((genre) => {
            const albumIds = genreAlbumIds[genre.label];
            return (
              <button
                key={genre.canonical_key}
                type="button"
                onClick={() => setEditor({ preset: genrePreset([genre.label]) })}
                style={H.smartGenreCard}
                aria-label={`New smart playlist from ${genre.label}`}
                title={`New smart playlist from ${genre.label} (${genre.track_count.toLocaleString()} tracks)`}
              >
                {albumIds?.length
                  ? <GenreCollage albumIds={albumIds} size={22} />
                  : <span style={H.smartGenreCardIcon}><GenreIcon size={13} /></span>}
                <span style={H.smartGenreCardName}>{genre.label}</span>
              </button>
            );
          })}
          <button
            type="button"
            onClick={() => setPickerOpen(true)}
            style={H.smartMoreCard}
            aria-label="More genres"
            title="Browse all genres"
          >
            <PlusIcon size={14} />
            More genres
          </button>
        </div>
      )}

      {pickerOpen && (
        <>
          <button
            type="button"
            onClick={() => { setPickerOpen(false); setGenreSearch(''); }}
            style={H.smartBrowseToggle}
            aria-expanded={pickerOpen}
            aria-label="Hide genre browser"
          >
            <ChevronUpIcon size={14} />
            Hide genre browser
          </button>

          <div style={H.smartPickerBox}>
            <div style={H.smartPickerHead}>
              <div style={H.smartSearchRow}>
                <SearchIcon size={14} style={{ color: 'var(--text-muted)', flexShrink: 0 }} />
                <input
                  type="text"
                  value={genreSearch}
                  onChange={(event) => setGenreSearch(event.target.value)}
                  placeholder={`Search genres (${allGenres.length} total)`}
                  style={H.smartSearchInput}
                  aria-label="Search genres"
                />
              </div>
              <span style={H.smartPickerCount}>
                {pickedGenres.length
                  ? `${pickedGenres.length} genre${pickedGenres.length === 1 ? '' : 's'} selected`
                  : 'Select one or more genres'}
              </span>
              <button
                type="button"
                onClick={() => setEditor({ preset: genrePreset(pickedGenres) })}
                disabled={pickedGenres.length === 0}
                style={{ ...H.smartStartIconBtn, opacity: pickedGenres.length === 0 ? 0.5 : 1 }}
                aria-label={`New smart playlist from ${pickedGenres.length} genre${pickedGenres.length === 1 ? '' : 's'}`}
                title={`New smart playlist from ${pickedGenres.length} genre${pickedGenres.length === 1 ? '' : 's'}`}
              >
                <SmartIcon size={17} />
              </button>
            </div>

            <div style={H.smartChipScroll}>
              {filteredGenres.map((genre) => {
                const selected = pickedGenres.includes(genre.genre);
                return (
                  <button
                    key={genre.genre}
                    type="button"
                    onClick={() => toggleGenre(genre.genre)}
                    style={{ ...H.smartPickChip, ...(selected ? H.smartPickChipSelected : {}) }}
                    aria-pressed={selected}
                  >
                    <span style={{ ...H.smartPickChipIcon, ...(selected ? H.smartPickChipIconSelected : {}) }}>
                      <GenreIcon size={16} />
                    </span>
                    {genre.genre}
                    <span style={H.smartPickChipCount}>{genre.track_count.toLocaleString()}</span>
                  </button>
                );
              })}
              {filteredGenres.length === 0 && (
                <div style={H.widgetEmpty}>No genres match &quot;{genreSearch}&quot;</div>
              )}
            </div>
          </div>
        </>
      )}

      <div style={H.smartSectionLabel}>Ideas</div>
      <div style={H.smartIdeaGrid}>
        {SMART_IDEAS.map((idea) => (
          <button
            key={idea.id}
            type="button"
            style={H.smartIdeaCard}
            onClick={() => setEditor({ preset: idea.preset })}
            title={idea.description}
          >
            <SmartIdeaIcon id={idea.id} size={15} />
            <span style={H.smartIdeaName}>{idea.preset.name}</span>
          </button>
        ))}
      </div>

      {status && (
        <div role="status" style={H.smartStatus}>
          {status.played
            ? <><span style={{ color: 'var(--accent)', display: 'flex' }}><PlayIcon size={14} /></span>Created “{status.playlist.name}” and started playing.</>
            : <>No tracks match these rules.</>}
          <button type="button" style={{ ...H.smartLinkBtn, marginLeft: 'auto' }} onClick={() => onOpenPlaylist(status.playlist.id)}>
            Open playlist
          </button>
        </div>
      )}

      {editor && (
        <SmartPlaylistEditor
          preset={editor.preset}
          existingNames={playlists.map(p => p.name)}
          onClose={() => setEditor(null)}
          onSaved={(created) => { remember(created); onOpenPlaylist(created.id); }}
          onCreateAndPlay={(created) => {
            remember(created);
            void play(created).then(played => setStatus({ playlist: created, played }));
          }}
        />
      )}
    </section>
  );
}

// ─── Quick Playlists Widget ──────────────────────────────────────────────────

type PlaybackActivityTab = 'recently-played' | 'top-played-tracks' | 'most-played-artists';
type BoogieRangeDays = 7 | 30 | 90;

const DAY_MS = 24 * 60 * 60 * 1000;
const BOOGIE_RANGE_OPTIONS: ReadonlyArray<{ value: BoogieRangeDays; label: string }> = [
  { value: 7, label: '7D' },
  { value: 30, label: '30D' },
  { value: 90, label: '90D' },
];

const PLAYBACK_TAB_LABELS: Record<PlaybackActivityTab, string> = {
  'recently-played': 'Recently Played',
  'top-played-tracks': 'Top Played Tracks',
  'most-played-artists': 'Most Played Artists',
};

/** Boogie Snapshot is part of this module's public API. */
export interface BoogieSnapshot {
  /** Plays per day across the selected range, oldest first. */
  dailyCounts: number[];
  dailyLabels: string[];
  dailyDates: number[];
  /** Seconds listened per day, aligned with `dailyCounts`. */
  dailySeconds: number[];
  totalSeconds: number;
  /** Consecutive days up to today (or up to yesterday, until today is over), from the whole history. */
  currentStreak: number;
  /** The longest run of days that reaches into the range, counted in full. */
  longestStreak: number;
  /** Plays per day for the last STREAK_CHAIN_DAYS days, whatever the range. */
  chainCounts: number[];
  chainLabels: string[];
  topArtist: string;
  topArtistId: ClientEntityId | null;
  topArtistPlays: number;
}

/** Parse Track Timestamp is part of this module's public API. */
export function parseTrackTimestamp(value?: string | null): Date | null {
  if (!value) return null;
  const normalized = value.includes('T') ? value : value.replace(' ', 'T');
  const parsed = new Date(normalized);
  return Number.isNaN(parsed.getTime()) ? null : parsed;
}

const STREAK_CHAIN_DAYS = 14;

/** Local calendar day as `YYYY-MM-DD` (the shape `/api/user/listening` groups by). */
export function localDayKey(value: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${value.getFullYear()}-${pad(value.getMonth() + 1)}-${pad(value.getDate())}`;
}

/** Whole days since the epoch for a `YYYY-MM-DD` day, so runs of days are plain integer steps. */
function dayNumber(day: string): number {
  const [y, m, d] = day.split('-').map(Number);
  return Math.round(Date.UTC(y, (m || 1) - 1, d || 1) / DAY_MS);
}

function shiftDays(value: Date, days: number): Date {
  const shifted = new Date(value);
  shifted.setHours(12, 0, 0, 0);
  shifted.setDate(shifted.getDate() + days);
  return shifted;
}

function dateLabel(value: Date): string {
  return value.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
}

/** First local day of a 7/30/90-day range ending today. */
export function boogieRangeStartDay(rangeDays: BoogieRangeDays, now: Date = new Date()): string {
  return localDayKey(shiftDays(now, -(rangeDays - 1)));
}

/** Build Boogie Snapshot is part of this module's public API. */
export function buildBoogieSnapshot(
  listening: UserListening | null,
  rangeDays: BoogieRangeDays,
  now: Date = new Date(),
): BoogieSnapshot {
  const byDay = new Map<string, ListeningDay>();
  for (const entry of listening?.days ?? []) {
    if (entry.plays > 0) byDay.set(entry.day, entry);
  }
  const series = (length: number) => Array.from({ length }, (_, idx) => shiftDays(now, idx - (length - 1)));

  const rangeDates = series(rangeDays);
  const dailyCounts = rangeDates.map((day) => byDay.get(localDayKey(day))?.plays ?? 0);
  const dailySeconds = rangeDates.map((day) => Math.max(0, Math.floor(byDay.get(localDayKey(day))?.seconds ?? 0)));
  const chainDates = series(STREAK_CHAIN_DAYS);

  const today = dayNumber(localDayKey(now));
  const rangeStart = today - (rangeDays - 1);
  const played = new Set([...byDay.keys()].map(dayNumber).filter((day) => day <= today));

  let currentStreak = 0;
  for (let day = played.has(today) ? today : today - 1; played.has(day); day -= 1) currentStreak += 1;

  let longestStreak = 0;
  for (const day of played) {
    if (played.has(day - 1)) continue; // only start counting at the first day of a run
    let end = day;
    while (played.has(end + 1)) end += 1;
    if (end >= rangeStart) longestStreak = Math.max(longestStreak, end - day + 1);
  }

  const top = listening?.top_artist ?? null;
  return {
    dailyCounts,
    dailyLabels: rangeDates.map(dateLabel),
    dailyDates: rangeDates.map((day) => dayNumber(localDayKey(day)) * DAY_MS),
    dailySeconds,
    totalSeconds: dailySeconds.reduce((sum, value) => sum + value, 0),
    currentStreak,
    longestStreak,
    chainCounts: chainDates.map((day) => byDay.get(localDayKey(day))?.plays ?? 0),
    chainLabels: chainDates.map(dateLabel),
    topArtist: top?.name || 'No artist yet',
    topArtistId: top?.id ?? null,
    topArtistPlays: top?.plays ?? 0,
  };
}

/** Format Minutes is part of this module's public API. */
export function formatMinutes(minutes: number): string {
  if (minutes <= 0) return '0m';
  const hours = Math.floor(minutes / 60);
  const mins = minutes % 60;
  if (!hours) return `${mins}m`;
  return `${hours}h ${mins}m`;
}

function renderCompactMediaThumb({
  alt,
  src,
  shape = 'square',
  fallback,
}: {
  alt: string;
  src: string | null;
  shape?: 'square' | 'circle';
  fallback: string;
}) {
  return (
    <div style={{ ...H.topRatedThumbWrap, borderRadius: shape === 'circle' ? '50%' : 8 }}>
      {src ? (
        <ArtImage
          src={src}
          alt={alt}
          imgStyle={{ ...H.topRatedThumbImage, borderRadius: shape === 'circle' ? '50%' : 8 }}
        />
      ) : (
        <div style={{ ...H.topRatedThumbFallback, borderRadius: shape === 'circle' ? '50%' : 8 }}>
          {fallback}
        </div>
      )}
    </div>
  );
}

function usePrefersReducedMotion(): boolean {
  const [prefersReducedMotion, setPrefersReducedMotion] = useState(false);

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const media = window.matchMedia('(prefers-reduced-motion: reduce)');
    const onChange = () => setPrefersReducedMotion(media.matches);
    onChange();

    if (typeof media.addEventListener === 'function') {
      media.addEventListener('change', onChange);
      return () => media.removeEventListener('change', onChange);
    }

    media.addListener(onChange);
    return () => media.removeListener(onChange);
  }, []);

  return prefersReducedMotion;
}

function AnimatedMetricNumber({
  value,
  reducedMotion,
  formatter,
  testId,
}: {
  value: number;
  reducedMotion: boolean;
  formatter: (value: number) => string;
  testId?: string;
}) {
  const [displayValue, setDisplayValue] = useState(value);
  const previousValueRef = useRef(value);

  useEffect(() => {
    if (reducedMotion) {
      setDisplayValue(value);
      previousValueRef.current = value;
      return;
    }

    const from = previousValueRef.current;
    const to = value;
    if (from === to) {
      setDisplayValue(to);
      return;
    }

    const durationMs = 400;
    const startTime = performance.now();
    let rafId = 0;

    const animate = (timestamp: number) => {
      const elapsed = timestamp - startTime;
      const progress = Math.min(1, elapsed / durationMs);
      const eased = 1 - Math.pow(1 - progress, 3);
      const nextValue = Math.round(from + ((to - from) * eased));
      setDisplayValue(nextValue);
      if (progress < 1) {
        rafId = window.requestAnimationFrame(animate);
      } else {
        previousValueRef.current = to;
      }
    };

    rafId = window.requestAnimationFrame(animate);
    return () => window.cancelAnimationFrame(rafId);
  }, [reducedMotion, value]);

  return <span data-testid={testId}>{formatter(displayValue)}</span>;
}

/** Shuffles a copy of a track list (Fisher–Yates). */
function shuffledTracks(tracks: Track[]): Track[] {
  const copy = [...tracks];
  for (let i = copy.length - 1; i > 0; i -= 1) {
    const j = Math.floor(Math.random() * (i + 1));
    [copy[i], copy[j]] = [copy[j], copy[i]];
  }
  return copy;
}

interface HeroAlbum {
  albumId: ClientEntityId;
  title: string;
  artist: string;
  /** Present when the album is in the Recent Albums list; otherwise fetched on open. */
  album: Album | null;
  /** Pill text and region name: the last played album, or the newest one when nothing was played. */
  label: 'Continue listening' | 'New in your library';
}

/**
 * Picks the album of the last played track; with no played album, the newest album
 * in the library so the card never sits empty. Null only when there are no albums.
 */
export function pickHeroAlbum(recent: Track[], latest: LatestAlbum[]): HeroAlbum | null {
  const last = selectRecentlyPlayedTracks(recent, recent.length).find(track => track.album_id);
  if (last?.album_id) {
    return {
      albumId: last.album_id,
      title: last.album || last.title || last.file_name,
      artist: last.artist || 'Unknown Artist',
      album: latest.find(album => album.id === last.album_id) ?? null,
      label: 'Continue listening',
    };
  }
  const newest = latest[0];
  if (!newest) return null;
  return {
    albumId: newest.id,
    title: newest.title,
    artist: newest.album_artist || newest.artist || 'Unknown Artist',
    album: newest,
    label: 'New in your library',
  };
}

/** Home's lead: the album you were last listening to (or the newest one), with Play and Shuffle. */
function ContinueListeningHero({
  refreshKey,
  onOpenAlbum,
  onPlayTrack,
}: {
  refreshKey: number;
  onOpenAlbum: (album: Album) => void;
  onPlayTrack: (track: Track, allTracks?: Track[]) => void;
}) {
  const { data: recent } = useHomeData<Track[]>(
    'recent:500', () => api.recentlyPlayed(500), [],
  );
  const { data: latest } = useHomeData<LatestAlbum[]>(
    'latest:24', () => api.latestAlbums(RECENT_ALBUMS_LIMIT), [], refreshKey,
  );
  const hero = useMemo(() => pickHeroAlbum(recent, latest), [recent, latest]);
  if (!hero) return null;

  const open = async () => {
    try {
      onOpenAlbum(hero.album ?? await api.album(hero.albumId));
    } catch (error) {
      console.error('Could not open album', error);
    }
  };
  const play = async (shuffle: boolean) => {
    try {
      const tracks = await api.albumTracks(hero.albumId);
      if (!tracks.length) return;
      const queue = shuffle ? shuffledTracks(tracks) : tracks;
      onPlayTrack(queue[0], queue);
    } catch (error) {
      console.error('Could not play album', error);
    }
  };

  return (
    <section aria-label={hero.label} style={H.hero}>
      <div aria-hidden="true" style={H.heroGlow} />
      <button
        type="button"
        onClick={() => { void open(); }}
        style={H.heroCoverBtn}
        title={`Open ${hero.title}`}
        // The title next to it opens the same album; keep one control for keyboards and screen readers.
        aria-hidden="true"
        tabIndex={-1}
      >
        <HomeAlbumCover albumId={hero.albumId} title={hero.title} size={132} />
      </button>
      <div style={H.heroBody}>
        <span style={H.heroPill}>
          <span aria-hidden="true" style={H.heroPillDot} />
          {hero.label}
        </span>
        <button type="button" onClick={() => { void open(); }} style={H.heroTitle} title={`Open ${hero.title}`}>
          {hero.title}
        </button>
        <div style={H.heroArtist}>{hero.artist}</div>
        <div style={H.heroActions}>
          <button type="button" onClick={() => { void play(false); }} style={H.heroPlayBtn}>
            <PlayIcon size={14} />
            Play album
          </button>
          <button type="button" onClick={() => { void play(true); }} style={H.heroShuffleBtn}>
            <ShuffleIcon size={15} />
            Shuffle
          </button>
        </div>
      </div>
    </section>
  );
}

function ShuffleIcon({ size = 14 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M16 3h5v5M4 20 21 3M21 16v5h-5M15 15l6 6M4 4l5 5" />
    </svg>
  );
}

function RecentTabIcon() {
  return <ListeningTimeIcon size={15} />;
}

function TopTracksTabIcon() {
  return (
    <svg width={15} height={15} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M9 18V5l12-2v13" /><circle cx="6" cy="18" r="3" /><circle cx="18" cy="16" r="3" />
    </svg>
  );
}

function TopArtistsTabIcon() {
  return (
    <svg width={15} height={15} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <circle cx="12" cy="8" r="4" /><path d="M4 21a8 8 0 0 1 16 0" />
    </svg>
  );
}

const PLAYBACK_TAB_ICONS: Record<PlaybackActivityTab, () => React.ReactElement> = {
  'recently-played': RecentTabIcon,
  'top-played-tracks': TopTracksTabIcon,
  'most-played-artists': TopArtistsTabIcon,
};

/** Record-ring wording under the longest streak: how far the current run is from the record. */
export function recordStreakNote(current: number, longest: number): string {
  if (longest <= 0) return 'Play something to start a streak';
  if (current >= longest) return "You're on your record run";
  const gap = longest - current;
  return `${gap} more day${gap === 1 ? '' : 's'} ties your record`;
}

/** Current streak graphic: the last days of the range as dots, played days lit, today ringed. */
function StreakDayChain({ counts, labels }: { counts: number[]; labels: string[] }) {
  const days = Math.min(STREAK_CHAIN_DAYS, counts.length);
  const recent = counts.slice(-days);
  const recentLabels = labels.slice(-days);
  const played = recent.filter((count) => count > 0).length;
  return (
    <div
      role="img"
      aria-label={`Played on ${played} of the last ${days} days`}
      data-testid="boogie-streak-chain"
      style={H.boogieChain}
    >
      {recent.map((count, idx) => {
        const isToday = idx === recent.length - 1;
        return (
          <span
            key={recentLabels[idx] ?? idx}
            data-played={count > 0 ? 'true' : 'false'}
            title={`${recentLabels[idx]}${isToday ? ' (today)' : ''}: ${count} play${count === 1 ? '' : 's'}`}
            style={{
              ...H.boogieChainDot,
              ...(count > 0 ? H.boogieChainDotOn : null),
              ...(isToday ? (count > 0 ? H.boogieChainDotTodayOn : H.boogieChainDotToday) : null),
            }}
          />
        );
      })}
    </div>
  );
}

/** Longest streak graphic: the current run as a share of the record. */
function RecordRing({ current, longest }: { current: number; longest: number }) {
  const r = 30;
  const circumference = 2 * Math.PI * r;
  const share = longest > 0 ? Math.min(1, current / longest) : 0;
  return (
    <svg
      width="78"
      height="78"
      viewBox="0 0 78 78"
      role="img"
      aria-label={`Current streak ${current} of record ${longest} days`}
      data-testid="boogie-record-ring"
      style={H.boogieRing}
    >
      <circle cx="39" cy="39" r={r} fill="none" stroke="color-mix(in srgb, var(--border) 85%, transparent)" strokeWidth="8" />
      {share > 0 && (
        <circle
          cx="39"
          cy="39"
          r={r}
          fill="none"
          stroke="var(--accent)"
          strokeWidth="8"
          strokeLinecap="round"
          strokeDasharray={`${circumference * share} ${circumference}`}
          transform="rotate(-90 39 39)"
          style={{ transition: 'stroke-dasharray 0.5s ease' }}
        />
      )}
      <text x="39" y="44" textAnchor="middle" fill="var(--text)" fontSize="15" fontWeight="700">
        {`${current}/${longest}`}
      </text>
    </svg>
  );
}

/** Listening time graphic: minutes per day across the range. */
function DailyListeningBars({ seconds, labels }: { seconds: number[]; labels: string[] }) {
  const max = Math.max(0, ...seconds);
  return (
    <div
      role="img"
      aria-label={`Minutes listened per day, last ${seconds.length} days`}
      data-testid="boogie-daily-bars"
      style={{ ...H.boogieBars, gap: seconds.length > 40 ? 1 : 3 }}
    >
      {seconds.map((value, idx) => (
        <span
          key={labels[idx] ?? idx}
          title={`${labels[idx]}: ${formatMinutes(Math.round(value / 60))}`}
          style={{
            ...H.boogieBar,
            ...(value > 0 ? H.boogieBarOn : null),
            height: value > 0 && max > 0 ? `${Math.max(8, (value / max) * 100)}%` : 3,
          }}
        />
      ))}
    </div>
  );
}

/** "Let's Boogie!": listening streaks, time and top artist over 7/30/90 days, as a 2x2 tile grid. */
function BoogieStatsCard({
  hybridDesign,
  onOpenArtist,
  onOpenRecap,
}: {
  hybridDesign: boolean;
  onOpenArtist: (artist: Artist) => void;
  onOpenRecap?: () => void;
}) {
  const [rangeDays, setRangeDays] = useState<BoogieRangeDays>(30);
  const [boogieTransitionKey, setBoogieTransitionKey] = useState(0);
  const reducedMotion = usePrefersReducedMotion();
  const fromDay = boogieRangeStartDay(rangeDays);
  const { data: fetchedListening } = useHomeData<UserListening | null>(
    `listening:${fromDay}`, () => api.userListening(fromDay), null,
  );
  // Keep the previous range on screen while the next one loads, so the tiles don't blank out.
  const lastListening = useRef<UserListening | null>(null);
  if (fetchedListening) lastListening.current = fetchedListening;
  const listening = fetchedListening ?? lastListening.current;

  const boogieSnapshot = useMemo(
    () => buildBoogieSnapshot(listening, rangeDays),
    [rangeDays, listening],
  );
  const totalMinutes = Math.round(boogieSnapshot.totalSeconds / 60);
  const topArtistId = boogieSnapshot.topArtistId;
  const canOpenTopArtist = topArtistId != null && boogieSnapshot.topArtistPlays > 0;
  const [topArtistPhotoLoaded, setTopArtistPhotoLoaded] = useState(false);
  useEffect(() => setTopArtistPhotoLoaded(false), [topArtistId]);
  const showTopArtistPhoto = topArtistId != null && topArtistPhotoLoaded;

  const openTopArtist = async () => {
    if (topArtistId == null) return;
    try {
      onOpenArtist(await api.artist(topArtistId));
    } catch {
      // Ignore lookup failures from this shortcut.
    }
  };

  const rangePicker = (
    <div role="radiogroup" aria-label="Boogie date range" style={H.boogieRangeGroup}>
      {BOOGIE_RANGE_OPTIONS.map((option) => {
        const isActive = option.value === rangeDays;
        return (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={isActive}
            aria-label={`Set Boogie date range to last ${option.value} days`}
            className={`boogie-range-btn ${isActive ? 'is-active' : ''}`}
            onClick={() => {
              if (option.value === rangeDays) return;
              setRangeDays(option.value);
              setBoogieTransitionKey((value) => value + 1);
            }}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
  const recapButton = onOpenRecap && (
    <button type="button" className="icon-action-btn" data-tip={RECAP_TITLE} aria-label={RECAP_TITLE} style={H.recapButton} onClick={onOpenRecap}>
      <RecapIcon size={18} />
    </button>
  );

  return (
    <WidgetCard
      title="Let's Boogie!"
      className="boogie-section"
      titleClassName="boogie-title"
      hero
      hybridDesign={hybridDesign}
      headerExtra={<>{rangePicker}{recapButton}</>}
    >
      <div
        className="boogie-panel"
        data-testid="boogie-visual-section"
        data-transition-key={boogieTransitionKey}
        data-reduced-motion={reducedMotion ? 'true' : 'false'}
        style={H.boogieStatsPanel}
      >
        <div className="boogie-metrics-bento" style={H.boogieMetricsRow} data-testid="boogie-metrics">
          <div style={H.boogieMetricTile}>
            <div style={H.boogieMetricHead}>
              <span style={H.boogieMetricIconWrap}><StreakIcon size={18} /></span>
              <div style={H.boogieMetricLabel}>Current streak</div>
            </div>
            <StreakDayChain counts={boogieSnapshot.chainCounts} labels={boogieSnapshot.chainLabels} />
            <div style={H.boogieMetricValue}>
              <AnimatedMetricNumber
                value={boogieSnapshot.currentStreak}
                reducedMotion={reducedMotion}
                formatter={(value) => `${value}`}
                testId="boogie-current-streak"
              />
              <span style={H.boogieMetricUnit}>{boogieSnapshot.currentStreak === 1 ? 'day' : 'days'}</span>
            </div>
          </div>
          <div style={H.boogieMetricTile}>
            <div style={H.boogieMetricHead}>
              <span style={H.boogieMetricIconWrap}><RecordStreakIcon size={18} /></span>
              <div style={H.boogieMetricLabel}>Longest streak</div>
            </div>
            <RecordRing current={boogieSnapshot.currentStreak} longest={boogieSnapshot.longestStreak} />
            <div>
              <div style={H.boogieMetricValue}>
                <AnimatedMetricNumber
                  value={boogieSnapshot.longestStreak}
                  reducedMotion={reducedMotion}
                  formatter={(value) => `${value}`}
                  testId="boogie-longest-streak"
                />
                <span style={H.boogieMetricUnit}>{boogieSnapshot.longestStreak === 1 ? 'day' : 'days'}</span>
              </div>
              <div style={H.boogieMetricSubValue} data-testid="boogie-record-note">
                {recordStreakNote(boogieSnapshot.currentStreak, boogieSnapshot.longestStreak)}
              </div>
            </div>
          </div>
          <div style={H.boogieMetricTile}>
            <div style={H.boogieMetricHead}>
              <span style={H.boogieMetricIconWrap}><ListeningTimeIcon size={18} /></span>
              <div style={H.boogieMetricLabel}>Listening time</div>
            </div>
            <DailyListeningBars seconds={boogieSnapshot.dailySeconds} labels={boogieSnapshot.dailyLabels} />
            <div style={H.boogieMetricValue}>
              <AnimatedMetricNumber
                value={totalMinutes}
                reducedMotion={reducedMotion}
                formatter={formatMinutes}
                testId="boogie-total-time"
              />
            </div>
          </div>
          <div
            style={{ ...H.boogieMetricTile, ...H.boogieArtistTile, ...(showTopArtistPhoto ? H.boogieArtistTileLit : null) }}
            data-testid="boogie-top-artist-tile"
            data-photo={showTopArtistPhoto ? 'true' : 'false'}
          >
            {topArtistId != null && (
              <div style={{ ...H.boogieArtistPhotoLayer, opacity: topArtistPhotoLoaded ? 1 : 0 }} aria-hidden="true">
                <ArtImage
                  key={String(topArtistId)}
                  src={api.artistPhotoUrl(topArtistId, 300)}
                  alt=""
                  imgStyle={H.boogieArtistPhoto}
                  wrapperStyle={{ width: '100%', height: '100%' }}
                  onLoadStateChange={(state) => setTopArtistPhotoLoaded(state === 'loaded')}
                />
                <div style={H.boogieArtistPhotoShade} />
              </div>
            )}
            <div style={{ ...H.boogieMetricHead, ...H.boogieArtistTileLayer }}>
              <span style={{ ...H.boogieMetricIconWrap, ...(showTopArtistPhoto ? H.boogieMetricIconWrapLit : null) }}>
                <TopArtistIcon size={18} />
              </span>
              <div style={{ ...H.boogieMetricLabel, ...(showTopArtistPhoto ? H.boogieLitMuted : null) }}>Top artist</div>
            </div>
            <div style={{ minWidth: 0, ...H.boogieArtistTileLayer }}>
              {canOpenTopArtist ? (
                <button
                  type="button"
                  style={{
                    ...H.boogieMetricArtistValue,
                    ...H.boogieMetricArtistButton,
                    ...(showTopArtistPhoto ? H.boogieLitText : null),
                  }}
                  title={`Open ${boogieSnapshot.topArtist}`}
                  aria-label={topArtistAriaLabel(boogieSnapshot.topArtist)}
                  onClick={openTopArtist}
                >
                  {boogieSnapshot.topArtist}
                </button>
              ) : (
                <div style={H.boogieMetricArtistValue} title={boogieSnapshot.topArtist}>
                  {boogieSnapshot.topArtist}
                </div>
              )}
              <div style={{ ...H.boogieMetricSubValue, ...(showTopArtistPhoto ? H.boogieLitMuted : null) }}>
                <AnimatedMetricNumber
                  value={boogieSnapshot.topArtistPlays}
                  reducedMotion={reducedMotion}
                  formatter={(value) => `${value} plays`}
                  testId="boogie-top-artist-plays"
                />
              </div>
            </div>
          </div>
        </div>
      </div>
    </WidgetCard>
  );
}

/** Rows shown per Home listening activity tab. */
const ACTIVITY_ROWS = 5;

/** Recently Played / Top Played Tracks / Most Played Artists, as tabs over compact rows. */
function PlaybackActivityWidget({
  onPlayTrack,
  onOpenArtist,
}: {
  onPlayTrack: (track: Track, allTracks?: Track[]) => void;
  onOpenArtist: (artist: Artist) => void;
}) {
  const [tab, setTab] = useState<PlaybackActivityTab>('recently-played');
  const { data: heatmapTracks, loading: recentLoading } = useHomeData<Track[]>(
    'recent:500', () => api.recentlyPlayed(500), [], 0, tab === 'recently-played',
  );
  const recentTracks = useMemo(() => selectRecentlyPlayedTracks(heatmapTracks, 10), [heatmapTracks]);
  const { data: allTopTracks, loading: topTracksLoading } = useHomeData<Track[]>(
    'top-played:10', () => api.topPlayedTracks(10), [], 0, tab === 'top-played-tracks',
  );
  const topTracks = useMemo(() => selectTopPlayedTracks(allTopTracks, 10), [allTopTracks]);
  const { data: allTopArtists, loading: topArtistsLoading } = useHomeData<Artist[]>(
    'most-played:10', () => api.mostPlayedArtists(10), [], 0, tab === 'most-played-artists',
  );
  const topArtists = useMemo(() => selectMostPlayedArtists(allTopArtists, 10), [allTopArtists]);

  const fmtDur = (seconds: number | null) => {
    if (!seconds || seconds <= 0) return '';
    const m = Math.floor(seconds / 60);
    const s = Math.floor(seconds % 60);
    return `${m}:${String(s).padStart(2, '0')}`;
  };

  const renderTrackRows = (tracks: Track[], valueRenderer: (track: Track) => string, aria: (track: Track) => string) => (
    <div style={H.topRatedSectionRows}>
      {tracks.slice(0, ACTIVITY_ROWS).map(track => {
        const title = track.title || track.file_name;
        const artist = track.artist || 'Unknown Artist';
        const album = track.album || '';
        return (
          <button
            key={track.id}
            onClick={() => onPlayTrack(track)}
            className="home-list-hover"
            style={H.topRatedRowButton}
            title={`Play ${title}`}
            aria-label={aria(track)}
          >
            {renderCompactMediaThumb({
              alt: album || title,
              src: track.album_id ? api.albumArtUrl(track.album_id, 300) : null,
              fallback: 'TR',
            })}
            <div style={H.topRatedTextWrap}>
              <div style={{ ...H.topRatedPrimary, display: 'flex', alignItems: 'center', gap: 4 }}>
                <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{title}</span>
                {track.has_deep_analysis && (
                  <span style={{ fontSize: 11, color: 'var(--accent)', opacity: 0.55, flexShrink: 0 }} title="Sonic Fingerprint available">✦</span>
                )}
              </div>
              <div style={H.topRatedSecondary}>
                {album ? `${artist} • ${album}` : artist}
              </div>
            </div>
            <div style={H.topRatedRating}>
              {valueRenderer(track)}
            </div>
          </button>
        );
      })}
    </div>
  );

  const renderArtistRows = (artists: Artist[]) => (
    <div style={H.topRatedSectionRows}>
      {artists.slice(0, ACTIVITY_ROWS).map(artist => {
        const plays = Number(artist.play_count ?? 0);
        const playsLabel = plays.toLocaleString();
        return (
          <button
            key={artist.id}
            onClick={() => onOpenArtist(artist)}
            className="home-list-hover"
            style={H.topRatedRowButton}
            title={`Open ${artist.name}`}
            aria-label={mostPlayedArtistAriaLabel(artist.name)}
          >
            {renderCompactMediaThumb({
              alt: artist.name,
              src: api.artistPhotoUrl(artist.id, 300),
              shape: 'circle',
              fallback: 'A',
            })}
            <div style={H.topRatedTextWrap}>
              <div style={H.topRatedPrimary}>{artist.name}</div>
              <div style={H.topRatedSecondary}>
                {`${Number(artist.album_count ?? 0).toLocaleString()} albums • ${Number(artist.track_count ?? 0).toLocaleString()} tracks`}
              </div>
            </div>
            <div style={{ ...H.topRatedRating, width: 84 }}>
              {playsLabel} plays
            </div>
          </button>
        );
      })}
    </div>
  );

  const isLoading = tab === 'recently-played'
    ? recentLoading
    : tab === 'top-played-tracks'
      ? topTracksLoading
      : topArtistsLoading;

  return (
    <div style={H.activityPanel}>
      <div style={H.tabGroup} role="tablist" aria-label="Playback activity views">
        {(Object.keys(PLAYBACK_TAB_LABELS) as PlaybackActivityTab[]).map((tabId) => {
          const isActive = tabId === tab;
          return (
            <button
              key={tabId}
              type="button"
              role="tab"
              aria-selected={isActive}
              onClick={() => setTab(tabId)}
              style={{
                ...H.tabButton,
                ...(isActive ? H.tabButtonActive : {}),
              }}
            >
              {React.createElement(PLAYBACK_TAB_ICONS[tabId])}
              {PLAYBACK_TAB_LABELS[tabId]}
            </button>
          );
        })}
      </div>

      {isLoading && <div style={H.widgetEmpty}>Loading...</div>}
      {!isLoading && tab === 'recently-played' && (
        recentTracks.length
          ? renderTrackRows(recentTracks, (track) => fmtDur(track.duration), recentlyPlayedAriaLabel)
          : <div style={H.widgetEmpty}>No recently played songs yet</div>
      )}

      {!isLoading && tab === 'top-played-tracks' && (
        topTracks.length
          ? renderTrackRows(topTracks, (track) => String(Number(track.play_count ?? 0)), topPlayedTrackAriaLabel)
          : <div style={H.widgetEmpty}>No played songs yet</div>
      )}

      {!isLoading && tab === 'most-played-artists' && (
        topArtists.length
          ? renderArtistRows(topArtists)
          : <div style={H.widgetEmpty}>No played artists yet</div>
      )}
    </div>
  );
}

function homePlaylistFallbackTiles(count: number): number[] {
  return Array.from({ length: Math.max(0, 4 - count) }, (_, index) => index);
}

function QuickPlaylistsWidget({
  onOpenPlaylist,
  onPlayTrack,
}: {
  onOpenPlaylist: (playlistId: EntityId) => void;
  onPlayTrack: (track: Track, allTracks?: Track[]) => void;
}) {
  const { data: playlists, loading } = useHomeData<
    Array<Pick<Playlist, 'id' | 'name' | 'track_count' | 'total_duration' | 'art_album_ids'>>
  >('playlists', () => api.playlists.list(), []);
  const [creating, setCreating] = useState(false);
  const [error, setError] = useState('');
  const [hoveredPlaylistId, setHoveredPlaylistId] = useState<EntityId | null>(null);


  const createPlaylist = async () => {
    const normalizeName = (value: string) => value.trim().replace(/\s+/g, ' ').toLowerCase();
    const rawName = window.prompt('Playlist name', 'New Playlist');
    if (rawName == null) return;
    const name = rawName.trim();
    if (!name) return;
    const normalized = normalizeName(name);
    if (playlists.some((playlist) => normalizeName(playlist.name) === normalized)) {
      setError('A playlist with this name already exists');
      return;
    }
    setCreating(true);
    setError('');
    try {
      const created = await api.playlists.create(name);
      const playlistId = created?.id;
      if (!playlistId) {
        throw new Error('Could not create playlist');
      }
      updateHomeData<typeof playlists>('playlists', (previous = []) => (
        previous.some(playlist => playlist.id === playlistId) ? previous : [
          { ...created, name: created.name || name, track_count: 0, total_duration: 0, art_album_ids: [] },
          ...previous,
        ]
      ));
      onOpenPlaylist(playlistId);
    } catch (e: any) {
      setError(e?.message || 'Could not create playlist');
    } finally {
      setCreating(false);
    }
  };

  const newPlaylistCard = (
    <button
      type="button"
      onClick={createPlaylist}
      disabled={creating}
      style={{
        flexShrink: 0, width: 150, border: '1px dashed color-mix(in srgb, var(--border) 90%, transparent)',
        borderRadius: 8, background: 'transparent', overflow: 'hidden',
        cursor: creating ? 'default' : 'pointer', padding: 0, textAlign: 'left',
        fontFamily: 'inherit', color: 'var(--text-muted)', opacity: creating ? 0.7 : 1,
      }}
      aria-label="Create playlist from home"
      title="Create playlist"
    >
      <div style={{ ...H.recentAlbumArtWrap, display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
        <PlusIcon size={26} />
      </div>
      <div style={{ padding: '8px 10px' }}>
        <div style={{ fontSize: 14, fontWeight: 600, color: 'var(--text-muted)' }}>New Playlist</div>
      </div>
    </button>
  );

  if (loading) return <div style={H.widgetEmpty}>Loading...</div>;

  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
      {error && <div style={H.errorText}>{error}</div>}
      <div style={{ display: 'flex', gap: 12, overflowX: 'auto', paddingBottom: 8 }}>
        {newPlaylistCard}
        {playlists.map(pl => {
          const artIds = (typeof pl.art_album_ids === 'string'
            ? (pl.art_album_ids as string).split(',').filter(Boolean)
            : (pl.art_album_ids ?? [])
          ).slice(0, 4);
          const metaText = [
            `${pl.track_count} track${pl.track_count !== 1 ? 's' : ''}`,
            pl.total_duration ? formatMinutes(Math.round(pl.total_duration / 60)) : '',
          ].filter(Boolean).join(' · ');
          return (
            <button
              key={pl.id}
              type="button"
              onClick={() => onOpenPlaylist(pl.id)}
              onMouseEnter={() => setHoveredPlaylistId(pl.id)}
              onMouseLeave={() => setHoveredPlaylistId((prev) => (prev === pl.id ? null : prev))}
              aria-label={`Open playlist ${pl.name}`}
              title={pl.name}
              style={{
                flexShrink: 0, width: 150, border: '1px solid',
                borderColor: hoveredPlaylistId === pl.id ? 'color-mix(in srgb, var(--accent) 34%, var(--border))' : 'var(--border)',
                borderRadius: 8,
                backgroundColor: hoveredPlaylistId === pl.id ? 'color-mix(in srgb, var(--accent) 12%, var(--bg))' : 'var(--bg)',
                overflow: 'hidden', cursor: 'pointer', padding: 0, textAlign: 'left',
                fontFamily: 'inherit', color: 'inherit',
              }}
            >
              <div style={H.recentAlbumArtWrap}>
                <div style={H.homePlaylistCollage} aria-label={`${pl.name} artwork`}>
                  {artIds.map((albumId, index) => (
                    <div key={`${pl.id}-art-${albumId}-${index}`} style={H.playlistCardCollageTile}>
                      <ArtImage src={api.albumArtUrl(albumId, 300)} alt="" imgStyle={H.playlistCardCollageArt} />
                    </div>
                  ))}
                  {homePlaylistFallbackTiles(artIds.length).map((tile) => (
                    <div
                      key={`${pl.id}-fallback-${tile}`}
                      style={{ ...H.playlistCardCollageTile, ...H.playlistCardCollageFallback }}
                      aria-hidden
                    />
                  ))}
                </div>
                <span
                  role="button"
                  aria-label={`Play playlist ${pl.name}`}
                  title="Play playlist"
                  style={{
                    ...H.recentAlbumPlayBtn,
                    opacity: hoveredPlaylistId === pl.id ? 1 : 0,
                    pointerEvents: hoveredPlaylistId === pl.id ? 'auto' : 'none',
                  }}
                  onClick={async (e) => {
                    e.stopPropagation();
                    const tracks = await api.playlists.tracks(pl.id);
                    if (tracks.length > 0) onPlayTrack(tracks[0], tracks);
                  }}
                >
                  <PlayIcon size={14} />
                </span>
              </div>
              <div style={{ padding: '8px 10px' }}>
                <div style={{
                  fontSize: 14, fontWeight: 600, color: 'var(--text)',
                  overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
                }}>{pl.name}</div>
                <div style={{
                  fontSize: 13, color: 'var(--text-muted)', marginTop: 2,
                  overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
                }}>{metaText}</div>
              </div>
            </button>
          );
        })}
      </div>
      {playlists.length === 0 && <div style={H.widgetEmpty}>No playlists yet.</div>}
    </div>
  );
}

// ─── Recently Added Video Widget ─────────────────────────────────────────────

function VideoPosterCard({
  posterPath,
  title,
  meta,
  onClick,
}: {
  posterPath: string | null | undefined;
  title: string;
  meta: string;
  onClick: () => void;
}) {
  const [hovered, setHovered] = useState(false);
  return (
    <button
      type="button"
      onClick={onClick}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      style={{
        flexShrink: 0,
        width: 100,
        border: `1px solid ${hovered ? 'color-mix(in srgb, var(--accent) 34%, var(--border))' : 'var(--border)'}`,
        borderRadius: 8,
        backgroundColor: hovered ? 'color-mix(in srgb, var(--accent) 12%, var(--bg))' : 'var(--bg)',
        overflow: 'hidden', cursor: 'pointer', padding: 0, textAlign: 'left',
        fontFamily: 'inherit', color: 'inherit',
        transition: 'background 0.12s, border-color 0.12s',
      }}
    >
      <div style={{ width: 100, height: 150, overflow: 'hidden', backgroundColor: 'var(--surface)', position: 'relative' }}>
        {posterPath ? (
          <img
            src={posterPath}
            alt=""
            style={{ width: '100%', height: '100%', objectFit: 'cover', display: 'block' }}
          />
        ) : (
          <div style={{
            width: '100%', height: '100%', display: 'flex', alignItems: 'center', justifyContent: 'center',
            color: 'var(--text-muted)', fontSize: 12,
          }}>
            No Poster
          </div>
        )}
      </div>
      <div style={{ padding: '6px 8px' }}>
        <div style={{
          fontSize: 13, fontWeight: 600, color: 'var(--text)',
          overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
        }}>{title}</div>
        <div style={{
          fontSize: 12, color: 'var(--text-muted)', marginTop: 2,
          overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
        }}>{meta}</div>
      </div>
    </button>
  );
}

// ─── HomeView (Dashboard) ────────────────────────────────────────────────────

/** Home View is part of this module's public API. */
export default function HomeView({
  stats,
  libraries = [],
  refreshKey = 0,
  onOpenAlbum,
  onOpenArtist,
  onOpenGenre,
  onBrowseMusic,
  onBrowseAlbums,
  onOpenPlaylist,
  onPlayTrack,
  onOpenPlaylists,
  onPlayPlaylist,
  onOpenFavourites,
  onOpenRecap,
  hybridDesign = false,
}: {
  stats: Stats | null;
  libraries?: Library[];
  refreshKey?: number;
  onOpenAlbum: (album: Album) => void;
  onOpenArtist: (artist: Artist) => void;
  onOpenGenre: (genre: string) => void;
  onBrowseMusic: () => void;
  /** Opens Browse at the Albums list (Recent Albums "View all"); falls back to `onBrowseMusic`. */
  onBrowseAlbums?: () => void;
  onOpenPlaylist: (playlistId: EntityId) => void;
  onPlayTrack: (track: Track, allTracks?: Track[]) => void;
  /** Opens the Playlists view (Home "See all"). */
  /** Opens the Listening recap (button in "Let's Boogie!"). */
  onOpenRecap?: () => void;
  onOpenPlaylists: () => void;
  /** Plays a playlist's tracks as a playlist queue. */
  onPlayPlaylist: (playlist: Playlist, tracks: PlaylistTrack[]) => void;
  /** Opens Browse → Favourites (the widget is hidden without it). */
  onOpenFavourites?: () => void;
  hybridDesign?: boolean;
}) {
  const { data: allGenres } = useHomeData<Genre[]>('genres', () => api.genres(), [], refreshKey);
  const { data: homeGenres } = useHomeData<HomeGenreSummary[]>(
    'home-genres:6', () => api.homeGenres(6), [], refreshKey,
  );

  if (stats && stats.total_tracks === 0) {
    return (
      <div style={H.empty}>
        <figure style={H.noMusicCard} data-testid="home-no-music">
          <img src="/no_music.webp" alt="No music in your library. How sad!" style={H.noMusicImage} />
          <figcaption style={H.noMusicHint}>Add a library and run a scan.</figcaption>
        </figure>
      </div>
    );
  }

  return (
    <div style={H.shell}>
      <CommandBar watermark="BoogieBox">{null}</CommandBar>
      <div
        data-ui-design={hybridDesign ? 'hybrid' : undefined}
        style={{ ...H.root, ...(hybridDesign ? hybridHomeStyles.root : {}) }}
      >
        <div style={{ ...H.grid, ...(hybridDesign ? hybridHomeStyles.grid : {}) }}>
          <div className="home-bento" data-testid="home-bento">
            <WidgetCard
              title="Recent Albums"
              hybridDesign={hybridDesign}
              lead={<ContinueListeningHero refreshKey={refreshKey} onOpenAlbum={onOpenAlbum} onPlayTrack={onPlayTrack} />}
              headerExtra={<button type="button" style={H.smartLinkBtn} onClick={onBrowseAlbums ?? onBrowseMusic}>View all</button>}
            >
              <RecentAlbumsWidget
                refreshKey={refreshKey}
                onOpenAlbum={onOpenAlbum}
                onPlayTrack={onPlayTrack}
                hybridDesign={hybridDesign}
              />
            </WidgetCard>

            <BoogieStatsCard hybridDesign={hybridDesign} onOpenArtist={onOpenArtist} onOpenRecap={onOpenRecap} />

            <WidgetCard title="Listening activity" headerless hybridDesign={hybridDesign}>
              <PlaybackActivityWidget onPlayTrack={onPlayTrack} onOpenArtist={onOpenArtist} />
            </WidgetCard>

            <WidgetCard title="Smart playlists" headerless hybridDesign={hybridDesign}>
              <HomeSmartPlaylistsPanel
                quickGenres={homeGenres}
                allGenres={allGenres}
                onOpenPlaylist={onOpenPlaylist}
                onOpenPlaylists={onOpenPlaylists}
                onPlayPlaylist={onPlayPlaylist}
              />
            </WidgetCard>
          </div>


          <WidgetCard title="Playlists" span hybridDesign={hybridDesign}>
            <QuickPlaylistsWidget onOpenPlaylist={onOpenPlaylist} onPlayTrack={onPlayTrack} />
          </WidgetCard>

          {onOpenFavourites && (
            <WidgetCard title="Favourites" span hybridDesign={hybridDesign}>
              <FavouritesWidget onOpenAlbum={onOpenAlbum} onPlayTrack={onPlayTrack} onOpenFavourites={onOpenFavourites} />
            </WidgetCard>
          )}

          <WidgetCard title="Top Rated" hybridDesign={hybridDesign}>
            <TopRatedWidget
              refreshKey={refreshKey}
              onOpenArtist={onOpenArtist}
              onOpenAlbum={onOpenAlbum}
              onPlayTrack={onPlayTrack}
            />
          </WidgetCard>

          <WidgetCard title="Genres" hybridDesign={hybridDesign}>
            <HomeGenresWidget
              genres={homeGenres}
              onOpenGenre={onOpenGenre}
              onBrowseMusic={onBrowseMusic}
            />
          </WidgetCard>
        </div>
      </div>
    </div>
  );
}

// ─── Styles ──────────────────────────────────────────────────────────────────

const H: Record<string, React.CSSProperties> = {
  shell: { flex: 1, display: 'flex', flexDirection: 'column', minHeight: 0 },
  root: { flex: 1, overflowY: 'auto', padding: 20 },
  grid: {
    display: 'grid',
    gridTemplateColumns: 'repeat(2, 1fr)',
    gap: 18,
  },
  empty: {
    flex: 1, display: 'flex', alignItems: 'center', justifyContent: 'center',
    color: 'var(--text-muted)', padding: 24,
  },
  noMusicCard: {
    margin: 0, padding: 16, maxWidth: 460, width: '100%',
    display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 14,
    background: 'var(--surface)', border: '1px solid var(--border)', borderRadius: 16,
  },
  noMusicImage: {
    display: 'block', width: '100%', height: 'auto', borderRadius: 10,
  },
  noMusicHint: {
    fontSize: 14, color: 'var(--text-muted)', textAlign: 'center',
  },
  smartHeaderActions: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    flexShrink: 0,
  },
  activityPanel: {
    display: 'flex',
    flexDirection: 'column',
    gap: 12,
  },
  hero: {
    position: 'relative',
    overflow: 'hidden',
    display: 'flex',
    alignItems: 'center',
    gap: 22,
    padding: 18,
    marginBottom: 22,
    borderRadius: 16,
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    background: 'linear-gradient(120deg, color-mix(in srgb, var(--accent) 10%, var(--surface)) 0%, color-mix(in srgb, var(--surface) 80%, var(--bg)) 70%)',
  },
  heroGlow: {
    position: 'absolute',
    inset: 0,
    pointerEvents: 'none',
    background: 'radial-gradient(circle at 0% 0%, color-mix(in srgb, var(--accent) 16%, transparent) 0%, transparent 55%)',
  },
  heroCoverBtn: {
    position: 'relative',
    flexShrink: 0,
    padding: 0,
    border: 'none',
    borderRadius: 12,
    overflow: 'hidden',
    cursor: 'pointer',
    background: 'none',
    boxShadow: '0 10px 28px rgba(0,0,0,0.35)',
  },
  heroBody: {
    position: 'relative',
    minWidth: 0,
    display: 'flex',
    flexDirection: 'column',
    alignItems: 'flex-start',
    gap: 6,
  },
  heroPill: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 6,
    padding: '3px 10px',
    borderRadius: 999,
    border: '1px solid color-mix(in srgb, var(--accent) 45%, var(--border))',
    background: 'color-mix(in srgb, var(--accent) 12%, var(--bg))',
    color: 'var(--accent)',
    fontSize: 11,
    fontWeight: 700,
    letterSpacing: 1,
    textTransform: 'uppercase',
  },
  heroPillDot: {
    width: 6,
    height: 6,
    borderRadius: 999,
    background: 'var(--accent)',
  },
  heroTitle: {
    maxWidth: '100%',
    padding: 0,
    border: 'none',
    background: 'none',
    color: 'var(--text)',
    fontFamily: 'inherit',
    fontSize: 26,
    fontWeight: 700,
    letterSpacing: -0.5,
    lineHeight: 1.2,
    textAlign: 'left',
    cursor: 'pointer',
    whiteSpace: 'nowrap',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
  },
  heroArtist: {
    color: 'var(--text-muted)',
    fontSize: 14,
    maxWidth: '100%',
    whiteSpace: 'nowrap',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
  },
  heroActions: {
    display: 'flex',
    flexWrap: 'wrap',
    gap: 10,
    marginTop: 8,
  },
  heroPlayBtn: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 8,
    padding: '9px 18px',
    borderRadius: 999,
    border: 'none',
    background: 'var(--accent)',
    color: 'var(--on-accent, #fff)',
    fontSize: 14,
    fontWeight: 700,
    fontFamily: 'inherit',
    cursor: 'pointer',
  },
  heroShuffleBtn: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 8,
    padding: '8px 16px',
    borderRadius: 999,
    border: '1px solid color-mix(in srgb, var(--border) 90%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 70%, var(--bg))',
    color: 'var(--text)',
    fontSize: 14,
    fontWeight: 700,
    fontFamily: 'inherit',
    cursor: 'pointer',
  },
  tabGroup: {
    display: 'flex',
    alignSelf: 'flex-start',
    maxWidth: '100%',
    gap: 6,
    flexWrap: 'wrap',
    padding: 6,
    borderRadius: 999,
    backgroundColor: 'color-mix(in srgb, var(--surface) 74%, var(--bg))',
    border: '1px solid color-mix(in srgb, var(--text-muted) 20%, var(--border))',
  },
  tabButton: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 7,
    border: '1px solid transparent',
    backgroundColor: 'transparent',
    color: 'color-mix(in srgb, var(--text-muted) 82%, var(--accent))',
    borderRadius: 999,
    padding: '7px 12px',
    fontSize: 13,
    fontWeight: 700,
    letterSpacing: 0.2,
    cursor: 'pointer',
    fontFamily: 'inherit',
  },
  tabButtonActive: {
    color: 'color-mix(in srgb, var(--accent) 40%, var(--text))',
    border: '1px solid color-mix(in srgb, var(--accent) 30%, var(--border))',
    backgroundColor: 'color-mix(in srgb, var(--surface) 72%, var(--bg))',
    boxShadow: 'inset 0 0 0 1px color-mix(in srgb, var(--accent) 18%, transparent)',
  },
  listRowButton: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    backgroundColor: 'color-mix(in srgb, var(--accent) 8%, var(--bg))',
    border: '1px solid color-mix(in srgb, var(--accent) 28%, var(--border))',
    borderRadius: 8,
    cursor: 'pointer',
    textAlign: 'left',
    padding: '6px 8px',
    fontFamily: 'inherit',
    color: 'var(--text)',
    width: '100%',
  },
  topRatedSection: {
    display: 'flex',
    flexDirection: 'column',
    gap: 5,
    paddingTop: 2,
  },
  topRatedCard: {
    display: 'flex',
    flexDirection: 'column',
    gap: 8,
  },
  topRatedSectionRows: {
    display: 'flex',
    flexDirection: 'column',
    gap: 5,
  },
  topRatedSectionTitle: {
    color: 'var(--text-muted)',
    fontSize: 14,
    letterSpacing: 0.2,
    fontWeight: 700,
    paddingTop: 1,
  },
  topRatedRank: {
    width: 18,
    color: 'var(--text-muted)',
    fontSize: 13,
    fontVariantNumeric: 'tabular-nums',
    flexShrink: 0,
    textAlign: 'center',
  },
  topRatedRowButton: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    backgroundColor: 'color-mix(in srgb, var(--surface) 70%, var(--bg))',
    border: '1px solid color-mix(in srgb, var(--border) 78%, transparent)',
    borderRadius: 12,
    cursor: 'pointer',
    textAlign: 'left',
    padding: '8px 10px',
    fontFamily: 'inherit',
    color: 'var(--text)',
    width: '100%',
    minWidth: 0,
  },
  topRatedThumbWrap: {
    width: 32,
    height: 32,
    overflow: 'hidden',
    flexShrink: 0,
    border: '1px solid color-mix(in srgb, var(--text-muted) 20%, var(--border))',
    backgroundColor: 'var(--bg)',
  },
  topRatedThumbImage: {
    width: '100%',
    height: '100%',
    objectFit: 'cover',
    display: 'block',
  },
  topRatedThumbFallback: {
    width: '100%',
    height: '100%',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    color: 'var(--text-muted)',
    fontSize: 11,
    fontWeight: 700,
    letterSpacing: 0.4,
  },
  topRatedTextWrap: {
    minWidth: 0,
    flex: 1,
    display: 'flex',
    flexDirection: 'column',
    gap: 2,
  },
  topRatedPrimary: {
    fontSize: 15,
    color: 'var(--text)',
    fontWeight: 600,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  topRatedSecondary: {
    fontSize: 13,
    color: 'var(--text-muted)',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  topRatedRating: {
    width: 52,
    fontSize: 13,
    color: 'var(--text-muted)',
    textAlign: 'right',
    fontVariantNumeric: 'tabular-nums',
    flexShrink: 0,
  },
  listRowTitle: {
    width: 140,
    fontSize: 14,
    color: 'var(--accent)',
    fontWeight: 600,
    textDecoration: 'underline',
    textUnderlineOffset: 2,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    flexShrink: 0,
  },
  listRowSubTitle: {
    flex: 1,
    fontSize: 13,
    color: 'var(--text-muted)',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  listRowValue: {
    width: 48,
    fontSize: 13,
    color: 'var(--text-muted)',
    textAlign: 'right',
    fontVariantNumeric: 'tabular-nums',
    flexShrink: 0,
  },
  listRowChevron: {
    color: 'var(--accent)',
    display: 'flex',
    alignItems: 'center',
    flexShrink: 0,
  },
  createPlaylistBtn: {
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    alignSelf: 'flex-start',
    backgroundColor: 'color-mix(in srgb, var(--accent) 18%, var(--surface))',
    color: 'var(--text)',
    border: '1px solid color-mix(in srgb, var(--accent) 24%, var(--border))',
    borderRadius: 999,
    padding: '8px 14px',
    cursor: 'pointer',
    fontSize: 14,
    fontWeight: 700,
    letterSpacing: 0.3,
    fontFamily: 'inherit',
  },
  homePlaylistCollage: {
    width: '100%',
    height: '100%',
    display: 'grid',
    gridTemplateColumns: 'repeat(2, 1fr)',
    gridTemplateRows: 'repeat(2, 1fr)',
    gap: 1,
    background: 'color-mix(in srgb, var(--surface) 86%, var(--bg))',
  },
  playlistCardCollage: {
    width: 34,
    height: 34,
    borderRadius: 8,
    overflow: 'hidden',
    display: 'grid',
    gridTemplateColumns: 'repeat(2, 1fr)',
    gridTemplateRows: 'repeat(2, 1fr)',
    gap: 1,
    flexShrink: 0,
    background: 'color-mix(in srgb, var(--surface) 86%, var(--bg))',
    border: '1px solid color-mix(in srgb, var(--border) 78%, transparent)',
    boxShadow: 'inset 0 1px 0 rgba(255,255,255,0.05)',
  },
  playlistCardCollageTile: {
    minWidth: 0,
    minHeight: 0,
    background: 'color-mix(in srgb, var(--surface) 90%, var(--bg))',
  },
  playlistCardCollageArt: {
    width: '100%',
    height: '100%',
    objectFit: 'cover',
    display: 'block',
  },
  playlistCardCollageFallback: {
    background: 'linear-gradient(135deg, color-mix(in srgb, var(--accent) 20%, var(--surface)) 0%, color-mix(in srgb, var(--text-muted) 16%, var(--bg)) 100%)',
  },
  genreDiscoveryWrap: {
    display: 'flex',
    flexDirection: 'column',
    gap: 12,
  },
  genreDiscoveryIntro: {
    color: 'var(--text-muted)',
    fontSize: 14,
    lineHeight: 1.5,
  },
  genreDiscoveryList: {
    display: 'flex',
    flexDirection: 'column',
    gap: 8,
  },
  genreDiscoveryRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    width: '100%',
    border: '1px solid color-mix(in srgb, var(--border) 82%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 72%, var(--bg))',
    borderRadius: 10,
    padding: '10px 12px',
    cursor: 'pointer',
    textAlign: 'left',
    fontFamily: 'inherit',
    color: 'var(--text)',
  },
  genreDiscoveryIcon: {
    color: 'var(--accent)',
    opacity: 0.85,
    flexShrink: 0,
  },
  genreDiscoveryThumb: {
    width: 32,
    height: 32,
    borderRadius: 8,
    overflow: 'hidden',
    flexShrink: 0,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    background: 'color-mix(in srgb, var(--accent) 16%, var(--bg))',
  },
  genreDiscoveryThumbImg: {
    width: '100%',
    height: '100%',
    objectFit: 'cover',
    display: 'block',
  },
  genreDiscoveryThumbWrap: {
    display: 'block',
    width: '100%',
    height: '100%',
  },
  genreDiscoveryText: {
    width: 132,
    minWidth: 0,
  },
  genreDiscoveryName: {
    fontSize: 15,
    fontWeight: 700,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  genreDiscoveryMeta: {
    color: 'var(--text-muted)',
    fontSize: 13,
    marginTop: 3,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  genreDiscoveryBarRail: {
    flex: 1,
    height: 8,
    borderRadius: 999,
    background: 'color-mix(in srgb, var(--surface) 70%, var(--bg))',
    overflow: 'hidden',
  },
  genreDiscoveryBarFill: {
    height: '100%',
    borderRadius: 999,
    background: 'linear-gradient(90deg, color-mix(in srgb, var(--accent) 82%, white) 0%, color-mix(in srgb, var(--accent) 58%, var(--surface)) 100%)',
  },
  genreDiscoveryCount: {
    width: 44,
    flexShrink: 0,
    textAlign: 'right',
    fontSize: 13,
    color: 'var(--text-muted)',
    fontVariantNumeric: 'tabular-nums',
  },
  genreDiscoveryFooterBtn: {
    alignSelf: 'flex-start',
    border: '1px solid color-mix(in srgb, var(--border) 82%, transparent)',
    background: 'transparent',
    color: 'var(--accent)',
    borderRadius: 999,
    padding: '6px 12px',
    cursor: 'pointer',
    fontSize: 14,
    fontWeight: 700,
    fontFamily: 'inherit',
  },
  smartPanel: {
    display: 'flex',
    flexDirection: 'column',
    gap: 10,
  },
  smartPanelHead: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 12,
  },
  smartHeaderLeft: {
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    minWidth: 0,
  },
  smartHeaderIconWrap: {
    width: 40,
    height: 40,
    borderRadius: 12,
    flexShrink: 0,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    background: 'color-mix(in srgb, var(--accent) 20%, var(--bg))',
    color: 'var(--accent)',
  },
  smartLabel: {
    margin: 0,
    color: 'var(--text)',
    fontSize: 16,
    letterSpacing: -0.2,
    fontWeight: 700,
  },
  smartSectionLabel: {
    fontSize: 11,
    fontWeight: 700,
    letterSpacing: 1.2,
    textTransform: 'uppercase',
    color: 'var(--text-muted)',
    marginTop: 4,
  },
  smartLinkBtn: {
    border: 'none',
    background: 'none',
    padding: '4px 2px',
    color: 'var(--accent)',
    fontSize: 13,
    fontWeight: 700,
    fontFamily: 'inherit',
    cursor: 'pointer',
  },
  smartIdeaGrid: {
    display: 'flex',
    flexWrap: 'wrap',
    gap: 8,
  },
  smartIdeaCard: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 7,
    padding: '7px 12px 7px 10px',
    borderRadius: 999,
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 78%, var(--bg))',
    color: 'var(--text)',
    cursor: 'pointer',
    fontFamily: 'inherit',
  },
  smartIdeaIcon: {
    flexShrink: 0,
    color: 'var(--accent)',
    opacity: 0.85,
  },
  smartIdeaName: {
    fontSize: 13,
    fontWeight: 700,
    whiteSpace: 'nowrap',
  },
  smartMineGrid: {
    display: 'flex',
    flexDirection: 'column',
    gap: 8,
  },
  smartMineCard: {
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    padding: 10,
    borderRadius: 14,
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 78%, var(--bg))',
  },
  smartMineOpen: {
    flex: 1,
    minWidth: 0,
    border: 'none',
    background: 'none',
    padding: 0,
    textAlign: 'left',
    color: 'var(--text)',
    cursor: 'pointer',
    fontFamily: 'inherit',
  },
  smartMineName: {
    display: 'block',
    fontSize: 13.5,
    fontWeight: 700,
    whiteSpace: 'nowrap',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
  },
  smartMineMeta: {
    display: 'block',
    fontSize: 12,
    color: 'var(--text-muted)',
    marginTop: 2,
  },
  smartPlayBtn: {
    width: 38,
    height: 38,
    flexShrink: 0,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    padding: 0,
    borderRadius: 999,
    border: 'none',
    background: 'var(--accent)',
    color: 'var(--on-accent, #fff)',
    cursor: 'pointer',
  },
  smartIconBtn: {
    width: 34,
    height: 34,
    flexShrink: 0,
    borderRadius: 10,
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 78%, var(--bg))',
    color: 'var(--text-muted)',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    cursor: 'pointer',
  },
  smartQuickGrid: {
    display: 'flex',
    flexWrap: 'wrap',
    gap: 8,
  },
  smartGenreCard: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 8,
    maxWidth: '100%',
    padding: '5px 12px 5px 5px',
    borderRadius: 999,
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 78%, var(--bg))',
    color: 'var(--text)',
    cursor: 'pointer',
    fontFamily: 'inherit',
  },
  smartGenreCardIcon: {
    width: 22,
    height: 22,
    flexShrink: 0,
    borderRadius: 6,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    background: 'color-mix(in srgb, var(--accent) 16%, var(--bg))',
    color: 'var(--accent)',
  },
  smartGenreCollage: {
    width: 48,
    height: 48,
    borderRadius: 12,
    overflow: 'hidden',
    display: 'grid',
    gridTemplateColumns: 'repeat(2, 1fr)',
    gridTemplateRows: 'repeat(2, 1fr)',
    gap: 1,
    background: 'color-mix(in srgb, var(--border) 60%, transparent)',
  },
  smartGenreCollageTile: {
    minWidth: 0,
    minHeight: 0,
    background: 'color-mix(in srgb, var(--surface) 90%, var(--bg))',
  },
  smartGenreCollageArt: {
    width: '100%',
    height: '100%',
    objectFit: 'cover',
    display: 'block',
  },
  smartGenreCollageFallback: {
    background: 'linear-gradient(135deg, color-mix(in srgb, var(--accent) 20%, var(--surface)) 0%, color-mix(in srgb, var(--text-muted) 16%, var(--bg)) 100%)',
  },
  smartGenreCardName: {
    fontSize: 13,
    fontWeight: 700,
    whiteSpace: 'nowrap',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    minWidth: 0,
  },
  smartMoreCard: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 6,
    padding: '7px 12px',
    borderRadius: 999,
    border: '1px dashed color-mix(in srgb, var(--border) 90%, transparent)',
    background: 'transparent',
    color: 'var(--text-muted)',
    fontSize: 13,
    fontWeight: 700,
    cursor: 'pointer',
    fontFamily: 'inherit',
  },
  smartBrowseToggle: {
    width: '100%',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    gap: 8,
    padding: 10,
    borderRadius: 12,
    border: '1px solid color-mix(in srgb, var(--accent) 45%, var(--border))',
    background: 'transparent',
    color: 'var(--accent)',
    fontSize: 13,
    fontWeight: 600,
    fontFamily: 'inherit',
    cursor: 'pointer',
  },
  smartPickerBox: {
    borderRadius: 14,
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 60%, var(--bg))',
    padding: 12,
  },
  smartPickerHead: {
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    marginBottom: 10,
    flexWrap: 'wrap',
  },
  smartSearchRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    background: 'color-mix(in srgb, var(--bg) 70%, var(--surface))',
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    borderRadius: 10,
    padding: '7px 10px',
    width: 280,
    maxWidth: '100%',
    flexShrink: 0,
  },
  smartSearchInput: {
    background: 'none',
    border: 'none',
    outline: 'none',
    color: 'var(--text)',
    fontSize: 13,
    width: '100%',
    fontFamily: 'inherit',
  },
  smartPickerCount: {
    fontSize: 12,
    color: 'var(--text-muted)',
    flex: 1,
  },
  smartStartIconBtn: {
    width: 40,
    height: 40,
    flexShrink: 0,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    padding: 0,
    borderRadius: 12,
    border: 'none',
    background: 'var(--accent)',
    color: 'var(--on-accent, #fff)',
    cursor: 'pointer',
    boxShadow: '0 4px 12px color-mix(in srgb, var(--accent) 38%, transparent)',
  },
  smartChipScroll: {
    display: 'flex',
    flexWrap: 'wrap',
    gap: 8,
    maxHeight: 220,
    overflowY: 'auto',
  },
  smartPickChip: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 6,
    padding: '7px 10px 7px 8px',
    borderRadius: 999,
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 78%, var(--bg))',
    color: 'var(--text)',
    fontSize: 12.5,
    fontFamily: 'inherit',
    cursor: 'pointer',
  },
  smartPickChipSelected: {
    borderColor: 'color-mix(in srgb, var(--accent) 65%, var(--border))',
    background: 'color-mix(in srgb, var(--accent) 18%, var(--bg))',
  },
  smartPickChipIcon: {
    display: 'flex',
    color: 'var(--text-muted)',
  },
  smartPickChipIconSelected: {
    color: 'var(--accent)',
  },
  smartPickChipCount: {
    color: 'var(--text-muted)',
  },
  smartStatus: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    padding: '8px 12px',
    borderRadius: 10,
    background: 'color-mix(in srgb, var(--accent) 10%, var(--bg))',
    color: 'var(--text)',
    fontSize: 13,
  },
  errorText: {
    color: '#ef4444',
    fontSize: 13,
  },
  boogieRangeGroup: {
    display: 'flex',
    alignItems: 'center',
    gap: 4,
  },
  // Narrow, so the card's title stays on one line.
  recapButton: {
    width: 30,
    height: 30,
    flexShrink: 0,
  },
  boogieMetricsRow: {
    display: 'grid',
    gridTemplateColumns: 'repeat(2, minmax(0, 1fr))',
    gridAutoRows: '1fr',
    gap: 12,
    flex: 1,
  },
  boogieMetricTile: {
    minWidth: 0,
    minHeight: 132,
    display: 'flex',
    flexDirection: 'column',
    justifyContent: 'space-between',
    gap: 14,
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    backgroundColor: 'color-mix(in srgb, var(--surface) 78%, var(--bg))',
    borderRadius: 14,
    padding: '14px 14px 12px',
  },
  boogieMetricHead: {
    display: 'flex',
    alignItems: 'flex-start',
    gap: 10,
    minWidth: 0,
  },
  boogieMetricIconWrap: {
    width: 32,
    height: 32,
    flexShrink: 0,
    borderRadius: 9,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    background: 'color-mix(in srgb, var(--accent) 16%, var(--bg))',
    color: 'var(--accent)',
  },
  boogieChain: {
    display: 'grid',
    gridTemplateColumns: 'repeat(7, minmax(0, 1fr))',
    gap: 6,
    maxWidth: 196,
  },
  boogieChainDot: {
    aspectRatio: '1',
    borderRadius: '50%',
    background: 'color-mix(in srgb, var(--border) 80%, transparent)',
    transition: 'background-color 0.3s ease',
  },
  boogieChainDotOn: {
    background: 'var(--accent)',
  },
  boogieChainDotToday: {
    boxShadow: '0 0 0 2px var(--bg), 0 0 0 3px color-mix(in srgb, var(--accent) 60%, transparent)',
  },
  boogieChainDotTodayOn: {
    boxShadow: '0 0 0 2px var(--bg), 0 0 0 3px var(--accent), 0 0 12px color-mix(in srgb, var(--accent) 70%, transparent)',
  },
  boogieRing: {
    alignSelf: 'center',
    flexShrink: 0,
  },
  boogieBars: {
    display: 'flex',
    alignItems: 'flex-end',
    height: 64,
  },
  boogieBar: {
    flex: 1,
    minWidth: 0,
    borderRadius: '3px 3px 0 0',
    background: 'color-mix(in srgb, var(--border) 80%, transparent)',
    transition: 'height 0.4s ease',
  },
  boogieBarOn: {
    background: 'color-mix(in srgb, var(--accent) 85%, transparent)',
  },
  boogieArtistTile: {
    position: 'relative',
    overflow: 'hidden',
    transition: 'border-color 0.3s ease',
  },
  boogieArtistTileLit: {
    borderColor: 'color-mix(in srgb, var(--accent) 45%, transparent)',
  },
  boogieArtistTileLayer: {
    position: 'relative',
    zIndex: 1,
  },
  boogieArtistPhotoLayer: {
    position: 'absolute',
    inset: 0,
    transition: 'opacity 0.4s ease',
  },
  boogieArtistPhoto: {
    width: '100%',
    height: '100%',
    objectFit: 'cover',
    objectPosition: 'center 25%',
    display: 'block',
  },
  boogieArtistPhotoShade: {
    position: 'absolute',
    inset: 0,
    background: 'linear-gradient(180deg, rgba(0,0,0,0.35) 0%, rgba(0,0,0,0.05) 40%, rgba(0,0,0,0.82) 100%)',
  },
  boogieMetricIconWrapLit: {
    background: 'rgba(0,0,0,0.45)',
    backdropFilter: 'blur(6px)',
  },
  boogieLitText: {
    color: '#fff',
    textShadow: '0 1px 3px rgba(0,0,0,0.6)',
  },
  boogieLitMuted: {
    color: 'rgba(255,255,255,0.82)',
    textShadow: '0 1px 3px rgba(0,0,0,0.6)',
  },
  boogieStatsPanel: {
    display: 'flex',
    flexDirection: 'column',
    flex: 1,
  },
  boogieMetricLabel: {
    fontSize: 13,
    fontWeight: 700,
    letterSpacing: 0.2,
    color: 'var(--text-muted)',
  },
  boogieMetricValue: {
    display: 'flex',
    alignItems: 'baseline',
    gap: 4,
    fontSize: 28,
    color: 'var(--text)',
    fontWeight: 700,
    fontVariantNumeric: 'tabular-nums',
    lineHeight: 1.1,
  },
  boogieMetricUnit: {
    color: 'var(--text-muted)',
    fontSize: 13,
    letterSpacing: 0.2,
  },
  boogieMetricArtistValue: {
    marginTop: 4,
    color: 'var(--text)',
    fontSize: 15,
    fontWeight: 700,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    minHeight: 18,
  },
  boogieMetricArtistButton: {
    display: 'block',
    width: '100%',
    padding: 0,
    border: 'none',
    background: 'transparent',
    textAlign: 'left',
    cursor: 'pointer',
    fontFamily: 'inherit',
    textDecoration: 'underline',
    textUnderlineOffset: 2,
  },
  boogieMetricSubValue: {
    marginTop: 2,
    color: 'var(--text-muted)',
    fontSize: 13,
    minHeight: 14,
  },
  widgetEmpty: {
    color: 'var(--text-muted)', fontSize: 15, padding: '10px 0',
  },
  recentAlbumArtWrap: {
    position: 'relative',
    width: 150,
    height: 150,
  },
  recentAlbumArtWrapHybrid: {
    overflow: 'hidden',
    borderRadius: 14,
    border: '1px solid transparent',
    boxShadow: 'var(--shadow-subtle)',
    transition: 'outline-color 120ms ease, filter 120ms ease',
  },
  recentAlbumArtWrapHybridHovered: {
    outline: HYBRID_ARTWORK_HOVER.outline,
    outlineOffset: -2,
    filter: HYBRID_ARTWORK_HOVER.filter,
  },
  recentAlbumArtHoverOverlay: {
    position: 'absolute',
    inset: 0,
    zIndex: 1,
    borderRadius: 'inherit',
    background: HYBRID_ARTWORK_HOVER.wash,
    pointerEvents: 'none',
    transition: 'opacity 120ms ease',
  },
  recentAlbumPlayBtn: {
    position: 'absolute',
    top: '50%',
    left: '50%',
    transform: 'translate(-50%, -50%)',
    width: 44,
    height: 44,
    borderRadius: 999,
    border: '1px solid color-mix(in srgb, var(--accent) 42%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 52%, transparent)',
    backdropFilter: 'blur(1.5px)',
    color: 'var(--accent)',
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    cursor: 'pointer',
    transition: 'opacity 120ms ease',
    zIndex: 2,
  },
};
