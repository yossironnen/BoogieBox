/**
 * Defines the Browse View React component and related UI helpers.
 */

import React, { useState, useEffect, useLayoutEffect, useCallback, useMemo, useRef } from 'react';
import FavouritesView from './FavouritesView';
import RadioStationsView from './RadioStationsView';
import { HeartIcon, RadioIcon } from './FavouriteIcons';
import type { RadioStation } from '../radioStations';
import { api } from '../api';
import type { About, AboutSource, Artist, ArtistCredits, ArtistLink, ArtistRadioOptions, ArtistTopSongs, Album, AlbumVersion, ClientEntityId, Track, Genre, Library, SimilarArtist, ArtistMergeInfo, UnmergeResult, VersionInfo } from '../types';
import { ArtistLinks, WRAP_LINKS } from '../credits/ArtistLinks';
import { ArtistCreditsSection } from '../credits/ArtistCreditsSection';
import { CreditRoleIcon } from '../credits/CreditIcons';
import { sameArtistText } from '../credits/creditWording';
import type { EntityId } from '../entityId';
import { KebabButton } from './ContextMenu';
import MetadataRefreshModal from './MetadataRefreshModal';
import MetadataEditModal from './MetadataEditModal';
import MergeArtistsModal from './MergeArtistsModal';
import UnmergeModal from './UnmergeModal';
import ArtistPhotoPicker from './ArtistPhotoPicker';
import { getArtistPhotoVersion, bumpArtistPhotoVersion } from '../artistPhotoVersion';
import ConfirmModal from './ConfirmModal';
import { useAdaptiveAccentEnabled } from '../hooks/useAdaptiveAccent';
import { useScanActivityRefresh } from '../hooks/useScanActivityRefresh';
import { useContainerSize } from '../hooks/useContainerSize';
import CommandBar from './CommandBar';
import { groupArtistDiscographyByReleaseType } from '../releaseTypes';
import { findTopTrackMatch } from '../artistTrackMatching';
import ArtImage from './ArtImage';
import CopiesChip from './CopiesChip';
import { EditionLabel, LayersIcon, OtherVersionsStrip, PinVersionButton, VersionsBadge, VersionsChip, useAlbumVersions } from './AlbumVersionsUi';
import { editionYearLine, groupAlbumVersions, readVersionsMode, writeVersionsMode, type VersionsMode } from '../albumVersions';
import { ArtistRadioSplitButton } from './ArtistRadioControls';
import StarRating from './StarRating';
import { HYBRID_ARTWORK_HOVER, hybridBrowseStyles } from '../hybridPreview';
import { useVintageStyle } from '../vintageThemes';
import VintageRecord, { VINTAGE_SLEEVE_COVER_STYLE } from './VintageRecord';

const ALPHA_RAIL_LETTERS = ['#', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('')];
const ROOT_SCROLL_BY_VIEW: Record<string, number> = {};
const ROOT_ANCHOR_BY_VIEW: Record<string, ClientEntityId> = {};

/** True for the compilation pseudo-artist — excluded from merge selection
 * eligibility (artist consolidation, plan §8 decision #4). */
export function isVariousArtistsName(name: string | null | undefined): boolean {
  return (name ?? '').trim().toLowerCase() === 'various artists';
}

export function toAlphaBucket(raw: string | null | undefined): string {
  const normalized = (raw ?? '').trim();
  if (!normalized) return '#';
  const first = normalized[0].toUpperCase();
  return first >= 'A' && first <= 'Z' ? first : '#';
}

export function buildLetterFirstIndexMap<T>(
  items: T[],
  getName: (item: T) => string | null | undefined,
): Record<string, number> {
  const map: Record<string, number> = {};
  items.forEach((item, idx) => {
    const letter = toAlphaBucket(getName(item));
    if (map[letter] === undefined) {
      map[letter] = idx;
    }
  });
  return map;
}

// ─── Row virtualization (root Browse windowing, plan Phase 2) ─────────────────
// True windowing for the root album grid/list: only rows near the viewport are
// mounted, so React tree size stays proportional to viewport size rather than
// collection size. See wip/large-dataset-album-artwork-performance-plan.md §7.
//
// If the scroll container's measured width is 0 (not yet laid out — e.g. jsdom
// tests without a ResizeObserver-driven layout, or a container hidden at mount),
// callers must render the full unwindowed list instead of guessing a window from
// unknown dimensions. This keeps existing non-visual tests unaffected and only
// activates windowing once a container has been really measured.

const GRID_OVERSCAN_ROWS = 3;
const LIST_OVERSCAN_ROWS = 6;
// Below this size, always use the plain unwindowed render — small libraries
// don't have a DOM-size problem, and it keeps the (still DOM-measurement-based)
// fallback path simple. At or above it, ALWAYS use the windowed algorithm, even
// before the container's real size has been measured (using degenerate
// defaults — 1 column, 0 viewport height — until useLayoutEffect corrects
// them). This is what actually matters: a purely props-driven `windowed` flag
// (not one that waits on state from an effect) guarantees a large collection
// is never rendered in full, not even for the transient first render pass
// before measurement lands — which a measurement-only gate cannot guarantee,
// since React's very first render always runs before any effect has fired.
const WINDOWING_SIZE_THRESHOLD = 200;

/** Number of grid columns for a given scroll-container width, replicating the
 * `repeat(auto-fill, minmax(minTile, 1fr))` CSS grid track algorithm so the
 * windowed layout matches what CSS auto-fill would have produced. */
export function computeGridColumns(containerWidth: number, minTile: number, gap: number, paddingX: number): number {
  const available = containerWidth - paddingX * 2;
  if (available <= 0) return 1;
  const cols = Math.floor((available + gap) / (minTile + gap));
  return Math.max(1, cols);
}

/** Pixel width of one column once `columns` is known, matching the `1fr` track
 * sizing CSS grid would compute for the same container. */
export function computeGridTileWidth(containerWidth: number, columns: number, gap: number, paddingX: number): number {
  const available = containerWidth - paddingX * 2;
  const width = (available - gap * (columns - 1)) / columns;
  return Math.max(0, width);
}

/** Inclusive [startRow, endRow] of rows to mount for a scrolled window, with overscan. */
export function computeVisibleRowRange(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  totalRows: number,
  overscanRows: number,
): [number, number] {
  if (totalRows <= 0 || rowHeight <= 0) return [0, -1];
  const first = Math.max(0, Math.floor(scrollTop / rowHeight) - overscanRows);
  const last = Math.min(totalRows - 1, Math.ceil((scrollTop + viewportHeight) / rowHeight) + overscanRows);
  return [first, last];
}

// ─── Helpers ─────────────────────────────────────────────────────────────────

/** Sort Artists is part of this module's public API. */
export function sortArtists(
  artists: import('../types').Artist[],
  dir: 'asc' | 'desc',
): import('../types').Artist[] {
  const copy = [...artists];
  copy.sort((a, b) => {
    const cmp = (a.name || '').localeCompare(b.name || '', undefined, { sensitivity: 'base' });
    return dir === 'asc' ? cmp : -cmp;
  });
  return copy;
}

export function parseSortDir(value: string | null): 'asc' | 'desc' {
  return value === 'desc' ? 'desc' : 'asc';
}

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


/** Sort Albums is part of this module's public API. */
export function sortAlbums(
  albums: import('../types').Album[],
  field: 'title' | 'year' | 'rating',
  dir: 'asc' | 'desc',
): import('../types').Album[] {
  const copy = [...albums];
  copy.sort((a, b) => {
    if (field === 'title') {
      const cmp = (a.title || '').localeCompare(b.title || '', undefined, { sensitivity: 'base' });
      return dir === 'asc' ? cmp : -cmp;
    } else if (field === 'year') {
      // Undated albums always sink to the bottom regardless of direction, so
      // they are compared by title rather than against each other numerically.
      // A reissue sorts with its original (plan D2).
      const ay = a.original_year ?? a.year ?? null;
      const by = b.original_year ?? b.year ?? null;
      if (ay == null && by == null) {
        return (a.title || '').localeCompare(b.title || '', undefined, { sensitivity: 'base' });
      }
      if (ay == null) return 1;
      if (by == null) return -1;
      const cmp = ay - by;
      if (cmp !== 0) return dir === 'asc' ? cmp : -cmp;
      return (a.title || '').localeCompare(b.title || '', undefined, { sensitivity: 'base' });
    }
    const ar = a.rating;
    const br = b.rating;
    if (ar == null && br == null) {
      return (a.title || '').localeCompare(b.title || '', undefined, { sensitivity: 'base' });
    }
    if (ar == null) return 1;
    if (br == null) return -1;
    const cmp = ar - br;
    if (cmp !== 0) return dir === 'asc' ? cmp : -cmp;
    return (a.title || '').localeCompare(b.title || '', undefined, { sensitivity: 'base' });
  });
  return copy;
}

type RatingFilter = 'all' | 'rated' | 'unrated' | 'gte4' | 'gte3';
type TrackSortMode = 'album' | 'rating';
const RATING_FILTER_OPTIONS: Array<[RatingFilter, string]> = [
  ['all', 'All'],
  ['rated', 'Rated'],
  ['unrated', 'Unrated'],
  ['gte4', '4+'],
  ['gte3', '3+'],
];

export function matchesRatingFilter(rating: number | null | undefined, filter: RatingFilter): boolean {
  if (filter === 'all') return true;
  if (filter === 'rated') return rating != null;
  if (filter === 'unrated') return rating == null;
  if (filter === 'gte4') return (rating ?? 0) >= 4;
  if (filter === 'gte3') return (rating ?? 0) >= 3;
  return true;
}

export function getRatingFilterLabel(filter: RatingFilter): string {
  return RATING_FILTER_OPTIONS.find(([value]) => value === filter)?.[1] ?? 'All';
}

export function getAlbumSortLabel(field: 'title' | 'year' | 'rating', dir: 'asc' | 'desc'): string {
  const label = field === 'title' ? 'Name' : field === 'year' ? 'Year' : 'Rating';
  return `${label} ${dir === 'asc' ? '↑' : '↓'}`;
}

export function filterAlbumsByRating(albums: Album[], filter: RatingFilter): Album[] {
  return albums.filter((album) => matchesRatingFilter(album.rating ?? null, filter));
}

export function filterArtistsByRating(artists: Artist[], filter: RatingFilter): Artist[] {
  return artists.filter((artist) => matchesRatingFilter(artist.rating ?? null, filter));
}

export function sortTracks(tracks: Track[], mode: TrackSortMode, dir: 'asc' | 'desc'): Track[] {
  const copy = [...tracks];
  if (mode === 'album') {
    copy.sort((a, b) => {
      const ad = a.disc_number ?? 1;
      const bd = b.disc_number ?? 1;
      if (ad !== bd) return ad - bd;
      const at = a.track_number ?? Number.MAX_SAFE_INTEGER;
      const bt = b.track_number ?? Number.MAX_SAFE_INTEGER;
      if (at !== bt) return at - bt;
      return (a.title || a.file_name || '').localeCompare(b.title || b.file_name || '', undefined, { sensitivity: 'base' });
    });
    return copy;
  }
  copy.sort((a, b) => {
    const ar = a.rating;
    const br = b.rating;
    if (ar == null && br == null) {
      const at = a.track_number ?? Number.MAX_SAFE_INTEGER;
      const bt = b.track_number ?? Number.MAX_SAFE_INTEGER;
      if (at !== bt) return at - bt;
      return (a.title || a.file_name || '').localeCompare(b.title || b.file_name || '', undefined, { sensitivity: 'base' });
    }
    if (ar == null) return 1;
    if (br == null) return -1;
    const cmp = ar - br;
    if (cmp !== 0) return dir === 'asc' ? cmp : -cmp;
    const at = a.track_number ?? Number.MAX_SAFE_INTEGER;
    const bt = b.track_number ?? Number.MAX_SAFE_INTEGER;
    return at - bt;
  });
  return copy;
}

export function filterTracksByRating(tracks: Track[], filter: RatingFilter): Track[] {
  return tracks.filter((track) => matchesRatingFilter(track.rating ?? null, filter));
}

export function getAlbumDisplayArtist(album: Album, groupBy: 'artist' | 'album_artist'): string | null {
  return groupBy === 'album_artist'
    ? (album.album_artist || album.artist || null)
    : (album.artist || null);
}

/** Toggle Genre Selection is part of this module's public API. */
export function toggleGenreSelection(selectedGenres: string[], genre: string): string[] {
  const trimmed = genre.trim();
  if (!trimmed) return selectedGenres;
  const normalized = trimmed.toLowerCase();
  const exists = selectedGenres.some((value) => value.trim().toLowerCase() === normalized);
  if (exists) {
    return selectedGenres.filter((value) => value.trim().toLowerCase() !== normalized);
  }
  return [...selectedGenres, trimmed];
}

/** To Single Genre Selection is part of this module's public API. */
export function toSingleGenreSelection(genre: string): string[] {
  const trimmed = genre.trim();
  return trimmed ? [trimmed] : [];
}

/** Toggle Library Selection is part of this module's public API. */
export function toggleLibrarySelection(selectedLibraryIds: ClientEntityId[], libraryId: ClientEntityId): ClientEntityId[] {
  const normalized = String(libraryId).trim();
  if (!normalized) return selectedLibraryIds;
  if (selectedLibraryIds.some((id) => String(id) === normalized)) {
    return selectedLibraryIds.filter((id) => String(id) !== normalized);
  }
  return [...selectedLibraryIds, libraryId];
}

// ─── Command bar filter chips (wip/browse-command-bar-plan.md §5.6–5.8) ──────

export type BrowseFilterChipKey = 'library' | 'genre' | 'rating' | 'groupBy' | 'versions';

export interface BrowseFilterChipModel {
  key: BrowseFilterChipKey;
  /** Visible label: the first value only. */
  label: string;
  /** Number of further values folded behind the label ("+4"). */
  extraCount: number;
  /** Every value, for the hover title. */
  title: string;
}

/** One chip per filter type, never one per value. Sonic Fingerprint, view mode
 * and sort are deliberately absent: their own controls show their state. */
export function buildBrowseFilterChips(state: {
  tab: 'artists' | 'albums';
  selectedGenres: string[];
  /** Names of user-selected libraries; empty when none or when sidebar-forced. */
  libraryNames: string[];
  ratingFilter: RatingFilter;
  groupBy: 'artist' | 'album_artist';
  /** Browse › Albums › Versions; "Group" is the default and shows no chip. */
  versionsMode?: VersionsMode;
}): BrowseFilterChipModel[] {
  const chips: BrowseFilterChipModel[] = [];
  const multi = (key: BrowseFilterChipKey, kind: string, values: string[]) => {
    if (!values.length) return;
    chips.push({ key, label: values[0], extraCount: values.length - 1, title: `${kind}: ${values.join(', ')}` });
  };
  multi('library', 'Library', state.libraryNames);
  multi('genre', 'Genre', state.selectedGenres);
  if (state.ratingFilter !== 'all') {
    const label = getRatingFilterLabel(state.ratingFilter);
    chips.push({ key: 'rating', label, extraCount: 0, title: `Rating: ${label}` });
  }
  if (state.tab === 'albums' && state.groupBy !== 'album_artist') {
    chips.push({ key: 'groupBy', label: 'Group: Artist', extraCount: 0, title: 'Albums grouped by track artist' });
  }
  if (state.tab === 'albums' && state.versionsMode === 'all') {
    chips.push({ key: 'versions', label: 'Show all', extraCount: 0, title: 'Versions: Show all' });
  }
  return chips;
}

/** How many chips fit in `available` px without wrapping. When not all fit,
 * room is reserved for the "+N filters" overflow chip. Zero widths (no layout,
 * e.g. jsdom) mean "unmeasured": every chip is shown. */
export function fitChipCount(chipWidths: number[], available: number, moreChipWidth: number, gap = 8): number {
  if (available <= 0 || chipWidths.every((width) => width <= 0)) return chipWidths.length;
  const total = chipWidths.reduce((sum, width, index) => sum + width + (index ? gap : 0), 0);
  if (total <= available) return chipWidths.length;
  let used = moreChipWidth;
  let count = 0;
  for (const width of chipWidths) {
    if (used + gap + width > available) break;
    used += gap + width;
    count += 1;
  }
  return count;
}

const INCLUDE_FEATURED_KEY = 'boogiebox.browse.includeFeaturedArtists';

/** Server-side filter identity of a root list fetch. A tab's count is only shown
 * while its loaded list was fetched under the current key (cache-only counts,
 * plan §5.4). */
export function buildRootListFilterKey(tab: 'artists' | 'albums', state: {
  genres: string[];
  libraryIds: ClientEntityId[] | undefined;
  sonicFingerprintOnly: boolean;
  groupBy: 'artist' | 'album_artist';
  hideCompilationOnlyArtists: boolean;
  /** Artists credited only as featured are listed too. */
  includeFeatured?: boolean;
}): string {
  return JSON.stringify([
    tab,
    [...state.genres].map((genre) => genre.toLowerCase()).sort(),
    (state.libraryIds ?? []).map(String).sort(),
    state.sonicFingerprintOnly,
    tab === 'albums' ? state.groupBy : [state.hideCompilationOnlyArtists, !!state.includeFeatured],
  ]);
}

/** Should Apply Browse Root Fetch Result is part of this module's public API. */
export function shouldApplyBrowseRootFetchResult(fetchToken: number, activeToken: number): boolean {
  return fetchToken === activeToken;
}

export function fmtDur(s: number | null | undefined): string {
  if (!s) return '';
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = Math.floor(s % 60);
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${sec}s`;
  return `${sec}s`;
}

export function fmtTrackDur(s: number | null): string {
  if (!s) return '–';
  const m = Math.floor(s / 60);
  const sec = Math.floor(s % 60);
  return `${m}:${String(sec).padStart(2, '0')}`;
}

// ─── Icons ────────────────────────────────────────────────────────────────────

export function matchesAlbumRatingTarget(candidate: Album, target: Album): boolean {
  if (candidate.id === target.id) return true;
  return (candidate.title ?? '').trim().toLowerCase() === (target.title ?? '').trim().toLowerCase()
    && (candidate.album_artist ?? '').trim().toLowerCase() === (target.album_artist ?? '').trim().toLowerCase();
}

export function applyAlbumRating(list: Album[], target: Album, rating: number | null): Album[] {
  return list.map((album) => (
    matchesAlbumRatingTarget(album, target)
      ? { ...album, rating }
      : album
  ));
}

/** Merge scan-discovered albums without replacing unchanged collection objects. */
export function mergeAlbumChanges(
  current: Album[],
  changes: Album[],
  groupBy: 'artist' | 'album_artist',
): Album[] {
  if (!changes.length) return current;
  // Editions of one album split by release (D4) share a title and album artist; their labels tell them apart.
  const keyFor = (album: Album) => groupBy === 'album_artist'
    ? `${album.title}\u0000${album.album_artist ?? ''}\u0000${album.edition_label ?? ''}`
    : String(album.id);
  const next = [...current];
  const indexes = new Map(next.map((album, index) => [keyFor(album), index]));
  for (const album of changes) {
    const key = keyFor(album);
    const index = indexes.get(key);
    if (index == null) {
      indexes.set(key, next.length);
      next.push(album);
    } else {
      next[index] = album;
    }
  }
  return next;
}

export function applyTrackRating(list: Track[], trackId: ClientEntityId, rating: number | null): Track[] {
  return list.map((track) => (track.id === trackId ? { ...track, rating } : track));
}

export function applyArtistRating(list: Artist[], artistId: ClientEntityId, rating: number | null): Artist[] {
  return list.map((artist) => (artist.id === artistId ? { ...artist, rating } : artist));
}

const ChevronRight = () => (
  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5">
    <polyline points="9 18 15 12 9 6" />
  </svg>
);
const ChevronDown = () => (
  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5">
    <polyline points="6 9 12 15 18 9" />
  </svg>
);
const BackIcon = () => (
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
    <polyline points="15 18 9 12 15 6" />
  </svg>
);
const PlayIcon = ({ size = 12 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" fill="currentColor">
    <polygon points="5,3 19,12 5,21" />
  </svg>
);
const AlbumIcon = () => (
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5">
    <circle cx="12" cy="12" r="10" /><circle cx="12" cy="12" r="3" />
  </svg>
);
const ArtistIcon = ({ size = 14 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5">
    <path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2" /><circle cx="12" cy="7" r="4" />
  </svg>
);
// Icon-only album action buttons (Play/Queue/Vinyl/Edit/Refresh) — see .icon-action-btn in base.css.
const QueueIcon = () => (
  <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round">
    <line x1="3" y1="6" x2="15" y2="6" /><line x1="3" y1="12" x2="15" y2="12" /><line x1="3" y1="18" x2="11" y2="18" />
    <line x1="18" y1="15" x2="18" y2="21" /><line x1="15" y1="18" x2="21" y2="18" />
  </svg>
);
const VinylIcon = () => (
  <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8">
    <circle cx="12" cy="12" r="9" /><circle cx="12" cy="12" r="3.2" /><circle cx="12" cy="12" r="1" fill="currentColor" stroke="none" />
  </svg>
);
// Same glyph as the player's own shuffle button (Player.tsx ShuffleIcon) for consistency.
const ShuffleIcon = () => (
  <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
    <polyline points="16 3 21 3 21 8" /><line x1="4" y1="20" x2="21" y2="3" />
    <polyline points="21 16 21 21 16 21" /><line x1="15" y1="15" x2="21" y2="21" /><line x1="4" y1="4" x2="9" y2="9" />
  </svg>
);
const EditIcon = () => (
  <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
    <path d="M12 20h9" /><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z" />
  </svg>
);
// Download-cloud, not a plain reload glyph — this pulls fresh metadata from
// an online provider (MusicBrainz/Discogs/etc.), it doesn't just re-render the page.
const RefreshIcon = () => (
  <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
    <path d="M8 17l4 4 4-4" /><path d="M12 12v9" /><path d="M20.88 18.09A5 5 0 0 0 18 9h-1.26A8 8 0 1 0 4 16.3" />
  </svg>
);

const FilterIcon = () => (
  <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
    <path d="M4 6h16M7 12h10M10 18h4" />
  </svg>
);
const SelectModeIcon = () => (
  <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
    <rect x="3" y="5" width="6" height="6" rx="1" /><path d="M11 8h10" />
    <rect x="3" y="14" width="6" height="6" rx="1" /><path d="M11 17h10" />
  </svg>
);
const GridViewIcon = () => (
  <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
    <rect x="3" y="3" width="7" height="7" rx="1" /><rect x="14" y="3" width="7" height="7" rx="1" />
    <rect x="3" y="14" width="7" height="7" rx="1" /><rect x="14" y="14" width="7" height="7" rx="1" />
  </svg>
);
const TableViewIcon = () => (
  <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
    <line x1="3" y1="6" x2="21" y2="6" /><line x1="3" y1="12" x2="21" y2="12" /><line x1="3" y1="18" x2="21" y2="18" />
  </svg>
);
const XIcon = ({ size = 13 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round">
    <line x1="18" y1="6" x2="6" y2="18" /><line x1="6" y1="6" x2="18" y2="18" />
  </svg>
);
const TrashIcon = () => (
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
    <path d="M3 6h18M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2m3 0-1 14a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1L5 6" />
  </svg>
);

// Command bar chip icons (one generic glyph per filter type — genres share the tag).
const TagIcon = () => (
  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M20.6 13.4 13.4 20.6a2 2 0 0 1-2.8 0L3 13V3h10l7.6 7.6a2 2 0 0 1 0 2.8z" /><circle cx="7.5" cy="7.5" r="1.5" />
  </svg>
);
const StarIcon = () => (
  <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
    <path d="M12 2.5l2.9 6.1 6.6.8-4.9 4.5 1.3 6.6L12 17.2l-5.9 3.3 1.3-6.6-4.9-4.5 6.6-.8z" />
  </svg>
);
const FolderIcon = () => (
  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
  </svg>
);
const GroupIcon = () => (
  <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <rect x="3" y="3" width="8" height="8" rx="1" /><rect x="13" y="13" width="8" height="8" rx="1" /><path d="M7 11v4a2 2 0 0 0 2 2h4" />
  </svg>
);
const SortIcon = () => (
  <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M7 4v16M3 16l4 4 4-4M14 6h7M14 12h5M14 18h3" />
  </svg>
);

// ─── Breadcrumb ───────────────────────────────────────────────────────────────

// Rendered inside the drill-down CommandBar, which supplies padding and border.
// Never wraps: the middle crumbs truncate with an ellipsis instead.
function Breadcrumb({ items }: { items: { label: string; onClick: () => void }[] }) {
  return (
    <nav aria-label="Breadcrumb" style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0, flexWrap: 'nowrap' }}>
      {items.map((item, i) => {
        const last = i === items.length - 1;
        return (
          <React.Fragment key={i}>
            {i > 0 && <span style={{ color: 'var(--text-muted)', fontSize: 13, flexShrink: 0 }}>/</span>}
            <button
              onClick={item.onClick}
              title={item.label}
              style={{
                background: 'none', border: 'none', padding: '2px 6px', borderRadius: 4,
                color: last ? 'var(--text)' : 'var(--accent)',
                cursor: last ? 'default' : 'pointer',
                fontSize: 14, fontFamily: 'inherit', fontWeight: last ? 600 : 400,
                minWidth: 0, flexShrink: i === 0 ? 0 : 1,
                overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
              }}
            >
              {item.label}
            </button>
          </React.Fragment>
        );
      })}
    </nav>
  );
}

// ─── Command bar filter chips ─────────────────────────────────────────────────

const FILTER_CHIP_GAP = 8;
const MORE_CHIP_WIDTH = 96;
const CLEAR_ALL_WIDTH = 34;
const FILTER_CHIP_KIND: Record<BrowseFilterChipKey, string> = {
  library: 'Library',
  genre: 'Genre',
  rating: 'Rating',
  groupBy: 'Group by',
  versions: 'Versions',
};
const FILTER_CHIP_ICON: Record<BrowseFilterChipKey, React.ReactNode> = {
  library: <FolderIcon />,
  genre: <TagIcon />,
  rating: <StarIcon />,
  groupBy: <GroupIcon />,
  versions: <LayersIcon size={13} />,
};

interface FilterChipView extends BrowseFilterChipModel {
  onOpen: () => void;
  onClear: () => void;
  open?: boolean;
  /** Rendered under the chip while `open`. */
  popover?: React.ReactNode;
  anchorRef?: React.Ref<HTMLDivElement>;
}

function FilterChipFace({ chip, measuring = false }: { chip: FilterChipView; measuring?: boolean }) {
  const kind = FILTER_CHIP_KIND[chip.key];
  const content = (
    <>
      {FILTER_CHIP_ICON[chip.key]}
      <span style={L.cmdChipLabel}>{chip.label}</span>
      {chip.extraCount > 0 && <span style={L.cmdChipMore}>+{chip.extraCount}</span>}
    </>
  );
  if (measuring) {
    return (
      <span style={L.cmdChip}>
        <span style={L.cmdChipMain}>{content}</span>
        <span style={L.cmdChipClear}><XIcon size={9} /></span>
      </span>
    );
  }
  return (
    <span style={{ ...L.cmdChip, ...(chip.open ? L.cmdChipOpen : {}) }}>
      <button
        type="button"
        style={L.cmdChipMain}
        onClick={chip.onOpen}
        title={chip.title}
        aria-label={`${kind} filter: ${chip.label}${chip.extraCount > 0 ? ` and ${chip.extraCount} more` : ''}`}
        aria-haspopup="dialog"
        aria-expanded={chip.open ?? false}
      >
        {content}
      </button>
      <button
        type="button"
        style={L.cmdChipClear}
        onClick={chip.onClear}
        title={`Clear ${kind.toLowerCase()} filter`}
        aria-label={`Clear ${kind.toLowerCase()} filter`}
      >
        <XIcon size={9} />
      </button>
    </span>
  );
}

/** Active filter chips for the command bar. Never wraps: chips that do not fit
 * fold into a "+N filters" chip that opens the Refine dialog. */
function FilterChipZone({ chips, onClearAll, onOpenMore }: {
  chips: FilterChipView[];
  onClearAll: () => void;
  onOpenMore: () => void;
}) {
  const zoneRef = useRef<HTMLDivElement | null>(null);
  const measureRef = useRef<HTMLDivElement | null>(null);
  const { size, attachRef } = useContainerSize(zoneRef);
  const [widths, setWidths] = useState<number[]>([]);
  const signature = chips.map((chip) => `${chip.key}:${chip.label}:${chip.extraCount}`).join('|');

  useLayoutEffect(() => {
    const row = measureRef.current;
    if (!row) return;
    setWidths(Array.from(row.children).map((child) => (child as HTMLElement).offsetWidth));
  }, [signature]);

  if (!chips.length) return <div ref={attachRef} style={L.cmdChipZone} />;

  const showClearAll = chips.length >= 2;
  const measured = widths.length === chips.length ? widths : chips.map(() => 0);
  const reserved = showClearAll ? CLEAR_ALL_WIDTH + FILTER_CHIP_GAP : 0;
  const visibleCount = fitChipCount(measured, size.width - reserved, MORE_CHIP_WIDTH, FILTER_CHIP_GAP);
  const hiddenCount = chips.length - visibleCount;

  return (
    <div ref={attachRef} style={L.cmdChipZone}>
      <div aria-hidden="true" style={L.cmdChipMeasureClip}>
        <div ref={measureRef} style={L.cmdChipMeasureRow}>
          {chips.map((chip) => <FilterChipFace key={chip.key} chip={chip} measuring />)}
        </div>
      </div>
      {chips.slice(0, visibleCount).map((chip) => (
        <div key={chip.key} ref={chip.anchorRef} style={L.cmdChipWrap}>
          <FilterChipFace chip={chip} />
          {chip.open && chip.popover}
        </div>
      ))}
      {hiddenCount > 0 && (
        <button
          type="button"
          style={{ ...L.cmdChip, ...L.cmdChipMain, ...L.cmdChipOverflow }}
          onClick={onOpenMore}
          title={chips.slice(visibleCount).map((chip) => chip.title).join('\n')}
          aria-label={`${hiddenCount} more filter${hiddenCount === 1 ? '' : 's'}`}
        >
          +{hiddenCount} filter{hiddenCount === 1 ? '' : 's'}
        </button>
      )}
      {showClearAll && (
        <button
          type="button"
          style={L.cmdClearAll}
          onClick={onClearAll}
          title="Clear all refine filters"
          aria-label="Clear all refine filters"
        >
          <TrashIcon />
        </button>
      )}
    </div>
  );
}

function QuickJumpRail({
  availableLetters,
  activeLetter,
  onJump,
}: {
  availableLetters: Set<string>;
  activeLetter: string;
  onJump: (letter: string) => void;
}) {
  return (
    <div style={L.alphaRail} aria-label="Alphabet quick jump">
      {ALPHA_RAIL_LETTERS.map((letter) => {
        const enabled = availableLetters.has(letter);
        const active = enabled && activeLetter === letter;
        return (
          <button
            key={letter}
            style={{
              ...L.alphaRailLetter,
              ...(enabled ? {} : L.alphaRailLetterDisabled),
              ...(active ? L.alphaRailLetterActive : {}),
            }}
            onClick={() => enabled && onJump(letter)}
            disabled={!enabled}
            title={enabled ? `Jump to ${letter}` : `No entries for ${letter}`}
            aria-label={enabled ? `Jump to ${letter}` : `${letter} unavailable`}
          >
            {letter}
          </button>
        );
      })}
    </div>
  );
}

// ─── Artist List ──────────────────────────────────────────────────────────────

function ArtistList({
  artists, loading, onSelect, onPlay, alphabeticalJump = false, sortDir = 'asc', initialScrollTop = 0, onScrollTopChange,
  selectMode = false, selectedIds, onToggleSelect,
}: {
  artists: Artist[]; loading: boolean; onSelect: (a: Artist) => void; onPlay: (a: Artist) => void;
  alphabeticalJump?: boolean; sortDir?: 'asc' | 'desc';
  initialScrollTop?: number;
  onScrollTopChange?: (top: number) => void;
  /** Artist consolidation multi-select (see wip/artist-consolidation-implementation-plan.md). */
  selectMode?: boolean;
  selectedIds?: Set<ClientEntityId>;
  onToggleSelect?: (a: Artist) => void;
}) {
  const listRef = useRef<HTMLDivElement | null>(null);
  const anchorRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const [activeLetter, setActiveLetter] = useState('#');
  const [hoveredArtistId, setHoveredArtistId] = useState<ClientEntityId | null>(null);
  const letterFirstIndexMap = useMemo(() => buildLetterFirstIndexMap(artists, (artist) => artist.name), [artists]);
  const availableLetters = useMemo(() => new Set(Object.keys(letterFirstIndexMap)), [letterFirstIndexMap]);

  useEffect(() => {
    const container = listRef.current;
    if (!container) return;
    if (initialScrollTop > 0) container.scrollTop = initialScrollTop;
  }, [initialScrollTop, artists.length]);

  useEffect(() => {
    const container = listRef.current;
    if (!container) return;
    const onScroll = () => onScrollTopChange?.(container.scrollTop);
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      container.removeEventListener('scroll', onScroll);
    };
  }, [onScrollTopChange]);

  useEffect(() => {
    if (!alphabeticalJump) return;
    const container = listRef.current;
    if (!container) return;
    let rafId = 0;
    const updateActiveLetter = () => {
      const y = container.scrollTop + 2;
      let nextActive: string | null = null;
      const letters = sortDir === 'desc' ? [...ALPHA_RAIL_LETTERS].reverse() : ALPHA_RAIL_LETTERS;
      for (const letter of letters) {
        const anchor = anchorRefs.current[letter];
        if (!anchor) continue;
        if (anchor.offsetTop <= y) nextActive = letter;
        else break;
      }
      if (!nextActive) {
        nextActive = letters.find((letter) => !!anchorRefs.current[letter]) ?? '#';
      }
      setActiveLetter((prev) => (prev === nextActive ? prev : nextActive!));
    };
    const onScroll = () => {
      onScrollTopChange?.(container.scrollTop);
      if (rafId) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = 0;
        updateActiveLetter();
      });
    };
    updateActiveLetter();
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      container.removeEventListener('scroll', onScroll);
      if (rafId) window.cancelAnimationFrame(rafId);
    };
  }, [alphabeticalJump, sortDir, artists, onScrollTopChange]);

  const jumpToLetter = useCallback((letter: string) => {
    const container = listRef.current;
    const anchor = anchorRefs.current[letter];
    if (!container || !anchor) return;
    container.scrollTo({ top: anchor.offsetTop, behavior: 'smooth' });
  }, []);

  if (loading && !artists.length) return <div style={L.empty}>Loading...</div>;
  if (!artists.length) return <div style={L.empty}>No artists found.</div>;

  return (
    <div style={L.alphaShellFill}>
      <div ref={listRef} style={{ ...L.list, ...(alphabeticalJump ? L.alphaScrollable : {}) }}>
        {artists.map((artist, i) => {
          const selectable = selectMode && !isVariousArtistsName(artist.name);
          const selected = selectMode && !!selectedIds?.has(artist.id);
          const handleActivate = () => {
            if (selectMode) {
              if (selectable) onToggleSelect?.(artist);
              return;
            }
            const container = listRef.current;
            if (container) onScrollTopChange?.(container.scrollTop);
            onSelect(artist);
          };
          return (
          <div
            key={artist.id}
            ref={letterFirstIndexMap[toAlphaBucket(artist.name)] === i
              ? (el) => { anchorRefs.current[toAlphaBucket(artist.name)] = el; }
              : undefined}
            style={{
              ...L.row,
              backgroundColor: selected
                ? 'color-mix(in srgb, var(--accent) 14%, var(--surface))'
                : i % 2 === 0 ? 'transparent' : 'rgba(255,255,255,0.018)',
              ...(selectMode && !selectable ? { opacity: 0.5 } : {}),
            }}
            onClick={handleActivate}
            onMouseEnter={() => setHoveredArtistId(artist.id)}
            onMouseLeave={() => setHoveredArtistId((prev) => (prev === artist.id ? null : prev))}
            title={selectMode && !selectable ? 'Not eligible for merging' : undefined}
          >
            {selectMode && (
              <div
                aria-hidden="true"
                style={{
                  width: 17, height: 17, borderRadius: 4, flexShrink: 0,
                  background: selected ? 'var(--accent)' : 'transparent',
                  border: `1.5px solid ${selected ? 'var(--accent)' : 'var(--border)'}`,
                  display: 'flex', alignItems: 'center', justifyContent: 'center',
                  opacity: selectable ? 1 : 0.45,
                }}
              >
                {selected && (
                  <svg width="11" height="11" viewBox="0 0 24 24" fill="none" style={{ stroke: 'var(--on-accent, #fff)' }} strokeWidth="3" strokeLinecap="round" strokeLinejoin="round">
                    <polyline points="20 6 9 17 4 12" />
                  </svg>
                )}
              </div>
            )}
            <div style={L.rowIcon}><ArtistIcon /></div>
            <div style={{ flex: 1, minWidth: 0 }}>
              <div style={L.primaryText}>
                {artist.name}
                {!!artist.metadata_locked && <LockBadge />}
              </div>
            </div>
            <div style={L.meta}>{artist.album_count} {artist.album_count === 1 ? 'album' : 'albums'}</div>
            <div style={L.meta}>{artist.track_count} tracks</div>
            {!selectMode && (
              <KebabButton
                target={{ kind: 'artist', artistId: artist.id, name: artist.name }}
                callbacks={{ onPlay: () => onPlay(artist), onOpen: () => onSelect(artist) }}
                visible={hoveredArtistId === artist.id}
              />
            )}
            <div style={L.chevron}><ChevronRight /></div>
          </div>
          );
        })}
      </div>
      {alphabeticalJump && (
        <QuickJumpRail availableLetters={availableLetters} activeLetter={activeLetter} onJump={jumpToLetter} />
      )}
    </div>
  );
}
// Root album list row height (must track `L.row`'s padding + content, see the
// `containIntrinsicSize: 'auto 46px'` size hint on that style — the row is a
// single fixed-height flex row, so this is exact, not an estimate).
const LIST_ROW_HEIGHT = 46;

/** Exported for direct windowing tests only (root Browse renders it internally). */
export function AlbumList({
  albums, loading, onSelect, onPlay, onQueue, showArtist = false, showThumbnail = false, groupBy = 'artist', fill = true, alphabeticalJump = false, initialScrollTop = 0, initialAnchorId, onScrollTopChange, onAnchorChange,
}: {
  albums: Album[]; loading: boolean;
  onSelect: (a: Album) => void;
  onPlay: (a: Album) => void;
  onQueue: (a: Album) => void;
  showArtist?: boolean;
  showThumbnail?: boolean;
  groupBy?: 'artist' | 'album_artist';
  fill?: boolean;
  alphabeticalJump?: boolean;
  initialScrollTop?: number;
  initialAnchorId?: ClientEntityId;
  onScrollTopChange?: (top: number) => void;
  onAnchorChange?: (id: ClientEntityId) => void;
}) {
  const listRef = useRef<HTMLDivElement | null>(null);
  const anchorRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const [activeLetter, setActiveLetter] = useState('#');
  const [hoveredAlbumId, setHoveredAlbumId] = useState<ClientEntityId | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [focusedIndex, setFocusedIndex] = useState<number | null>(null);
  const letterFirstIndexMap = useMemo(() => buildLetterFirstIndexMap(albums, (album) => album.title), [albums]);
  const availableLetters = useMemo(() => new Set(Object.keys(letterFirstIndexMap)), [letterFirstIndexMap]);

  // Only the root ("fill") usage is windowed — the embedded artist-detail
  // sections render a handful of albums in normal document flow (`fill=false`)
  // and are left exactly as before. Like AlbumGrid, windowing further requires
  // a real measured height (see useContainerSize); unmeasured environments
  // (tests, a hidden container at mount) fall back to the original unwindowed
  // render below.
  const { size: containerSize, attachRef: attachListRef } = useContainerSize(listRef);
  const windowed = fill && (containerSize.height > 0 || albums.length >= WINDOWING_SIZE_THRESHOLD);
  const totalRows = windowed ? albums.length : 0;
  const canvasHeight = windowed ? totalRows * LIST_ROW_HEIGHT : 0;

  useEffect(() => {
    const container = listRef.current;
    if (!container) return;
    if (initialScrollTop > 0) {
      container.scrollTop = initialScrollTop;
      setScrollTop(initialScrollTop);
    }
  }, [initialScrollTop, albums.length]);

  useEffect(() => {
    if (!initialAnchorId || windowed) return;
    const container = listRef.current;
    if (!container) return;
    const node = container.querySelector<HTMLElement>(`[data-root-anchor-id="${initialAnchorId}"]`);
    if (!node) return;
    if (typeof node.scrollIntoView === 'function') {
      node.scrollIntoView({ block: 'nearest' });
    }
  }, [initialAnchorId, albums.length, windowed]);

  useEffect(() => {
    if (!initialAnchorId || !windowed) return;
    const container = listRef.current;
    if (!container) return;
    const idx = albums.findIndex((a) => a.id === initialAnchorId);
    if (idx < 0) return;
    const top = idx * LIST_ROW_HEIGHT;
    container.scrollTop = top;
    setScrollTop(top);
  }, [initialAnchorId, albums, windowed]);

  useEffect(() => {
    const container = listRef.current;
    if (!container) return;
    const onScroll = () => onScrollTopChange?.(container.scrollTop);
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      onScrollTopChange?.(container.scrollTop);
      container.removeEventListener('scroll', onScroll);
    };
  }, [onScrollTopChange]);

  useEffect(() => {
    if (!windowed) return;
    const container = listRef.current;
    if (!container) return;
    let rafId = 0;
    const onScroll = () => {
      if (rafId) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = 0;
        setScrollTop(container.scrollTop);
      });
    };
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      container.removeEventListener('scroll', onScroll);
      if (rafId) window.cancelAnimationFrame(rafId);
    };
  }, [windowed]);

  useEffect(() => {
    if (!alphabeticalJump || !fill || windowed) return;
    const container = listRef.current;
    if (!container) return;
    let rafId = 0;
    const updateActiveLetter = () => {
      const y = container.scrollTop + 2;
      let nextActive: string | null = null;
      for (const letter of ALPHA_RAIL_LETTERS) {
        const anchor = anchorRefs.current[letter];
        if (!anchor) continue;
        if (anchor.offsetTop <= y) nextActive = letter;
        else break;
      }
      if (!nextActive) {
        nextActive = ALPHA_RAIL_LETTERS.find((letter) => !!anchorRefs.current[letter]) ?? '#';
      }
      setActiveLetter((prev) => (prev === nextActive ? prev : nextActive!));
    };
    const onScroll = () => {
      onScrollTopChange?.(container.scrollTop);
      if (rafId) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = 0;
        updateActiveLetter();
      });
    };
    updateActiveLetter();
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      container.removeEventListener('scroll', onScroll);
      if (rafId) window.cancelAnimationFrame(rafId);
    };
  }, [alphabeticalJump, fill, albums, onScrollTopChange, windowed]);

  useEffect(() => {
    if (!alphabeticalJump || !windowed) return;
    const currentRow = Math.floor(scrollTop / LIST_ROW_HEIGHT);
    let nextActive: string | null = null;
    for (const letter of ALPHA_RAIL_LETTERS) {
      const idx = letterFirstIndexMap[letter];
      if (idx === undefined) continue;
      if (idx <= currentRow) nextActive = letter;
      else break;
    }
    if (!nextActive) {
      nextActive = ALPHA_RAIL_LETTERS.find((letter) => letterFirstIndexMap[letter] !== undefined) ?? '#';
    }
    setActiveLetter((prev) => (prev === nextActive ? prev : nextActive!));
  }, [alphabeticalJump, windowed, scrollTop, letterFirstIndexMap]);

  const jumpToLetter = useCallback((letter: string) => {
    const container = listRef.current;
    if (!container) return;
    if (windowed) {
      const idx = letterFirstIndexMap[letter];
      if (idx === undefined) return;
      container.scrollTo({ top: idx * LIST_ROW_HEIGHT, behavior: 'smooth' });
      return;
    }
    const anchor = anchorRefs.current[letter];
    if (!anchor) return;
    container.scrollTo({ top: anchor.offsetTop, behavior: 'smooth' });
  }, [windowed, letterFirstIndexMap]);

  if (loading && !albums.length) return <div style={L.empty}>Loading...</div>;
  if (!albums.length) return <div style={L.empty}>No albums found.</div>;

  const renderRow = (album: Album, i: number, extraStyle: React.CSSProperties | undefined, attachAnchorRef: boolean) => {
    const displayArtist = groupBy === 'album_artist'
      ? (album.album_artist || album.artist)
      : album.artist;

    return (
      <div
        key={album.id}
        ref={attachAnchorRef && fill && letterFirstIndexMap[toAlphaBucket(album.title)] === i
          ? (el: HTMLDivElement | null) => { anchorRefs.current[toAlphaBucket(album.title)] = el; }
          : undefined}
        data-root-anchor-id={attachAnchorRef ? album.id : undefined}
        style={{
          ...L.row,
          ...extraStyle,
          backgroundColor: hoveredAlbumId === album.id
            ? 'color-mix(in srgb, var(--accent) 14%, transparent)'
            : i % 2 === 0 ? 'transparent' : 'rgba(255,255,255,0.018)',
        }}
        onClick={() => {
          const container = listRef.current;
          if (container) onScrollTopChange?.(container.scrollTop);
          onAnchorChange?.(album.id);
          onSelect(album);
        }}
        onMouseEnter={() => setHoveredAlbumId(album.id)}
        onMouseLeave={() => setHoveredAlbumId((prev) => (prev === album.id ? null : prev))}
        onFocus={() => setFocusedIndex(i)}
        onBlur={() => setFocusedIndex((prev) => (prev === i ? null : prev))}
      >
        <div style={L.rowIcon}>
          {showThumbnail
            ? (
              <div style={L.rowThumb}>
                <AlbumTileImage albumId={album.id} title={album.title} />
              </div>
            )
            : <AlbumIcon />}
        </div>
        <div style={{ flex: 1, minWidth: 0 }}>
          <div style={{ display: 'flex', alignItems: 'center', minWidth: 0 }}>
            <span style={{ ...L.primaryText, minWidth: 0 }}>{album.title}</span>
            <VersionsChip count={album.version_count} />
          </div>
          {showArtist && displayArtist && (
            <div style={L.secondaryText}>{displayArtist}</div>
          )}
        </div>
        {album.year && <div style={L.meta}>{album.year}</div>}
        <div style={L.meta}>{album.track_count} tracks{album.total_duration ? ` · ${fmtDur(album.total_duration)}` : ''}</div>
        <button
          style={L.playBtn}
          title="Play album"
          aria-label={`Play ${album.title}`}
          onClick={e => { e.stopPropagation(); onPlay(album); }}
        >
          <PlayIcon />
        </button>
        <KebabButton
          target={{ kind: 'album', albumId: album.id, title: album.title }}
          callbacks={{ onPlay: () => onPlay(album), onQueue: () => onQueue(album) }}
          visible={hoveredAlbumId === album.id}
        />
        <div style={L.chevron}><ChevronRight /></div>
      </div>
    );
  };

  let listBody: React.ReactNode;
  if (windowed) {
    let [startRow, endRow] = computeVisibleRowRange(scrollTop, containerSize.height, LIST_ROW_HEIGHT, totalRows, LIST_OVERSCAN_ROWS);
    if (focusedIndex != null) {
      if (focusedIndex < startRow) startRow = focusedIndex;
      if (focusedIndex > endRow) endRow = focusedIndex;
    }
    const items: React.ReactNode[] = [];
    for (let i = startRow; i <= endRow; i++) {
      items.push(renderRow(albums[i], i, { position: 'absolute', top: i * LIST_ROW_HEIGHT, left: 0, right: 0 }, false));
    }
    listBody = <div style={{ position: 'relative', height: canvasHeight }}>{items}</div>;
  } else {
    listBody = albums.map((album, i) => renderRow(album, i, undefined, true));
  }

  return (
    <div style={fill ? L.alphaShellFill : L.alphaShellStatic}>
      <div
        ref={attachListRef}
        style={fill
          ? { ...L.list, ...(alphabeticalJump ? L.alphaScrollable : {}), ...(windowed ? { position: 'relative' } : {}) }
          : L.listStack}
      >
        {listBody}
      </div>
      {alphabeticalJump && fill && (
        <QuickJumpRail availableLetters={availableLetters} activeLetter={activeLetter} onJump={jumpToLetter} />
      )}
    </div>
  );
}
function AlbumCover({ albumId, title, refreshToken = 0, adaptiveAccentEnabled = false }: {
  albumId: ClientEntityId; title: string; refreshToken?: number;
  adaptiveAccentEnabled?: boolean;
}) {
  const [phase, setPhase] = useState<'loading' | 'image' | 'none'>('loading');
  const [imgEl, setImgEl] = useState<HTMLImageElement | null>(null);
  const artUrl = api.albumArtUrl(albumId, 800, refreshToken || undefined);
  useAdaptiveAccentEnabled(phase === 'image' ? artUrl : null, adaptiveAccentEnabled, imgEl);

  const SIZE = 160;

  return (
    <div style={{ ...L.coverBox, width: SIZE, height: SIZE, position: 'relative' }}>
      <ArtImage
        src={artUrl}
        alt={title}
        eager={true}
        fetchPriority="high"
        wrapperStyle={{ width: SIZE, height: SIZE }}
        fallback={(
          <div style={L.coverPlaceholder}>
            <AlbumIcon />
            {phase === 'none' ? (
              <div style={{ fontSize: 11, marginTop: 6, color: 'var(--text-muted)', textAlign: 'center', lineHeight: 1.4 }}>
                No cover found
              </div>
            ) : null}
          </div>
        )}
        imgStyle={{ width: SIZE, height: SIZE, objectFit: 'cover', borderRadius: 6, display: 'block' }}
        onImageReady={setImgEl}
        onLoadStateChange={(state) => setPhase(state === 'loaded' ? 'image' : state === 'error' ? 'none' : 'loading')}
      />
    </div>
  );
}

// ─── About (bio) ───────────────────────────────────────────────────────────────



type ArtistTopSongsResponse = ArtistTopSongs;
type TopSong = ArtistTopSongs['tracks'][number];

type ArtistPhotoPhase = 'loading' | 'local' | 'none';

/** Parse Artist Photo Payload is part of this module's public API. */
export function parseArtistPhotoPayload(data: any): { url: string; source: 'deezer' | 'spotify' } | null {
  if (typeof data?.url !== 'string' || !data.url) return null;
  const source = data?.source === 'spotify' ? 'spotify' : data?.source === 'deezer' ? 'deezer' : null;
  if (!source) return null;
  return { url: data.url, source };
}

const ABOUT_LINK: Record<AboutSource, string> = {
  wikipedia: 'Wikipedia ↗',
  theaudiodb: 'TheAudioDB ↗',
};

/**
 * An artist's bio or an album's description (Wikipedia, else TheAudioDB) with the
 * artist's ListenBrainz stats. Hidden when there's nothing to show.
 */
function AboutBlock({ kind, id, description }: {
  kind: 'artist' | 'album';
  id: EntityId;
  description?: string | null;
}) {
  const [state, setState] = useState<'loading' | 'ok' | 'empty'>('loading');
  const [info, setInfo] = useState<About | null>(null);
  const [expanded, setExpanded] = useState(false);
  const hasCustomDesc = !!description?.trim();

  useEffect(() => {
    if (hasCustomDesc) return undefined;
    let current = true;
    setState('loading');
    setInfo(null);
    setExpanded(false);
    (kind === 'artist' ? api.artistAbout(id) : api.albumAbout(id))
      .then(data => {
        if (!current) return;
        setInfo(data);
        setState((data?.source && data.summary) || data?.stats ? 'ok' : 'empty');
      })
      .catch(() => { if (current) setState('empty'); });
    return () => { current = false; };
  }, [kind, id, hasCustomDesc]);

  if (hasCustomDesc) return (
    <div style={L.bioWrap}>
      <div style={L.bioText}>{description!.trim()}</div>
    </div>
  );

  if (state === 'loading') return (
    <div style={L.bioWrap}>
      <div style={L.bioLoading}>
        <span style={L.bioLoadingDot} />
        Loading info…
      </div>
    </div>
  );

  // Nothing anywhere: no block at all.
  if (state === 'empty' || !info) return null;

  const text = info.source ? (expanded && info.full ? info.full : info.summary) : '';

  return (
    <div style={L.bioWrap}>
      {info.stats && (
        <>
          <div style={L.bioStats}>
            <div style={L.bioStat}>
              <span style={L.bioStatVal}>{info.stats.listeners.toLocaleString()}</span>
              <span style={L.bioStatLbl}>listeners</span>
            </div>
            <div style={L.bioStat}>
              <span style={L.bioStatVal}>{info.stats.listens.toLocaleString()}</span>
              <span style={L.bioStatLbl}>listens</span>
            </div>
          </div>
          <div style={{ ...L.bioCredit, marginTop: -6, marginBottom: 10 }}>Stats from ListenBrainz</div>
        </>
      )}

      {text && <div style={L.bioText}>{text}</div>}

      {info.source === 'wikipedia' && text && (
        <div style={L.bioCredit}>
          From{' '}
          {info.url
            ? <a href={info.url} target="_blank" rel="noreferrer" style={L.bioCreditLink}>Wikipedia</a>
            : 'Wikipedia'}
          ,{' '}
          <a href="https://creativecommons.org/licenses/by-sa/4.0/" target="_blank" rel="noreferrer" style={L.bioCreditLink}>CC BY-SA</a>
        </div>
      )}
      {info.source === 'theaudiodb' && text && <div style={L.bioCredit}>From TheAudioDB</div>}

      {info.source && text && (
        <div style={{ display: 'flex', gap: 10, alignItems: 'center', marginTop: 8, flexWrap: 'wrap' }}>
          {info.full && info.full !== info.summary && (
            <button
              style={L.bioExpandBtn}
              onClick={() => setExpanded(e => !e)}
            >
              {expanded ? 'Show less' : 'Read more'}
            </button>
          )}
          {info.url && (
            <a
              href={info.url}
              target="_blank"
              rel="noreferrer"
              style={L.bioLink}
            >
              {ABOUT_LINK[info.source]}
            </a>
          )}
        </div>
      )}
    </div>
  );
}

const TOP_SONGS_SOURCE: Record<'listenbrainz' | 'deezer', string> = {
  listenbrainz: 'Listens on ListenBrainz',
  deezer: 'Ranked by Deezer',
};

const HeadphonesIcon = () => (
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M3 18v-6a9 9 0 0 1 18 0v6" /><path d="M21 19a2 2 0 0 1-2 2h-1v-7h3zM3 19a2 2 0 0 0 2 2h1v-7H3z" />
  </svg>
);
const MusicNoteIcon = () => (
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M9 18V5l12-2v13" /><circle cx="6" cy="18" r="3" /><circle cx="18" cy="16" r="3" />
  </svg>
);
const NotOwnedIcon = () => (
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <circle cx="12" cy="12" r="9" /><path d="M5.6 5.6l12.8 12.8" />
  </svg>
);
const PlayingBarsIcon = () => (
  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M5 20v-8M12 20V4M19 20v-11" />
  </svg>
);

/**
 * An artist's "Top 5 Songs": ListenBrainz listen counts, else Deezer's order. Songs in the library play on click,
 * followed by the other ones in the library; the rest are only listed.
 */
function ArtistTopSongs({
  artistId, onPlay, playingTrackId,
}: {
  artistId: EntityId;
  onPlay: (track: Track, queue: Track[]) => void;
  playingTrackId: string | null;
}) {
  const [state, setState] = useState<'loading' | 'ok' | 'empty'>('loading');
  const [songs, setSongs] = useState<TopSong[]>([]);
  const [source, setSource] = useState<ArtistTopSongsResponse['source']>(null);
  // The artist's library tracks; null until they are known.
  const [libraryTracks, setLibraryTracks] = useState<Track[] | null>(null);
  const [libraryFailed, setLibraryFailed] = useState(false);

  useEffect(() => {
    let current = true;
    setState('loading');
    setSongs([]);
    setSource(null);
    setLibraryTracks(null);
    setLibraryFailed(false);
    api.artistTopSongs(artistId)
      .then(data => {
        if (!current) return;
        const list = Array.isArray(data?.tracks) ? data.tracks.filter(t => t?.name) : [];
        setSongs(list);
        setSource(list.length ? data.source : null);
        setState(list.length ? 'ok' : 'empty');
        if (!list.length) return;
        api.artistTracks(artistId)
          .then(tracks => { if (current) setLibraryTracks(tracks); })
          .catch(() => { if (current) setLibraryFailed(true); });
      })
      .catch(() => { if (current) setState('empty'); });
    return () => { current = false; };
  }, [artistId]);

  const matches = useMemo(
    () => songs.map(song => (libraryTracks ? findTopTrackMatch(libraryTracks, song.name) : null)),
    [songs, libraryTracks],
  );
  const queue = useMemo(
    () => matches.filter((track, idx): track is Track => (
      track !== null && matches.findIndex(other => other?.id === track.id) === idx
    )),
    [matches],
  );
  const ownedCount = matches.filter(Boolean).length;

  return (
    <div style={L.topTracksWrap}>
      <div style={L.topTracksHead}>
        <div style={L.topTracksTitle}>Top 5 Songs</div>
        <button
          style={{ ...L.btnSecondary, padding: '5px 10px', fontSize: 14, opacity: queue.length ? 1 : 0.6, cursor: queue.length ? 'pointer' : 'default' }}
          onClick={() => onPlay(queue[0], queue)}
          disabled={!queue.length}
          title={queue.length ? 'Play the top songs in your library' : 'No top songs in your library'}
        >
          <PlayIcon /> Play Top 5
        </button>
      </div>
      {state === 'ok' && source && (
        <div style={{ ...L.topTracksHint, ...L.topTracksFacts }}>
          <span style={L.topTracksFact}><span style={L.topTracksFactIcon}><HeadphonesIcon /></span>{TOP_SONGS_SOURCE[source]}</span>
          {libraryTracks && (
            <span style={L.topTracksFact}><span style={L.topTracksFactIcon}><MusicNoteIcon /></span>{ownedCount} of {songs.length} in your library</span>
          )}
          {libraryFailed && <span>Could not check your library.</span>}
        </div>
      )}
      {state === 'loading' && <div style={L.topTracksHint}>Loading top songs…</div>}
      {state === 'empty' && <div style={L.topTracksHint}>No top songs found.</div>}
      {state === 'ok' && (
        <div style={L.topTracksList}>
          {songs.map((song, idx) => {
            const track = matches[idx];
            const missing = libraryTracks !== null && !track;
            const playing = track !== null && playingTrackId === String(track.id);
            const listens = song.listens != null && (
              <span className="top-song-listens">
                <HeadphonesIcon /><span>{song.listens.toLocaleString()} listens</span>
              </span>
            );
            const key = `${song.name}-${idx}`;
            if (!track) {
              return (
                <div key={key} className={`top-song-row${missing ? ' top-song-row--missing' : ''}`}>
                  <span className="top-song-lead">{idx + 1}</span>
                  <span className="top-song-name">{song.name}</span>
                  {missing && <span className="top-song-tag"><NotOwnedIcon />Not in library</span>}
                  {listens}
                </div>
              );
            }
            return (
              <button
                key={key}
                type="button"
                className={`top-song-row top-song-row--playable${playing ? ' top-song-row--playing' : ''}`}
                onClick={() => onPlay(track, queue)}
                title={`Play ${song.name}`}
                aria-label={`Play ${song.name}`}
                aria-current={playing ? 'true' : undefined}
              >
                <span className="top-song-lead">
                  {playing ? <PlayingBarsIcon /> : (
                    <>
                      <span className="top-song-rank">{idx + 1}</span>
                      <span className="top-song-play"><PlayIcon size={14} /></span>
                    </>
                  )}
                </span>
                <span className="top-song-name">{song.name}</span>
                {listens}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

function ArtistPhoto({ artistId, artist, refreshToken = 0, adaptiveAccentEnabled = false, onChangePhoto }: {
  artistId: ClientEntityId;
  artist: string;
  refreshToken?: number;
  adaptiveAccentEnabled?: boolean;
  onChangePhoto?: () => void;
}) {
  const [phase, setPhase] = useState<ArtistPhotoPhase>('loading');
  const [imgEl, setImgEl] = useState<HTMLImageElement | null>(null);
  const [hovered, setHovered] = useState(false);
  const imgSrc = api.artistPhotoUrl(artistId, 800, refreshToken || undefined);
  useAdaptiveAccentEnabled(phase !== 'none' && phase !== 'loading' ? imgSrc : null, adaptiveAccentEnabled, imgEl);

  return (
    <div
      style={{ ...L.artistHeaderIcon, overflow: 'hidden', position: 'relative', padding: 0 }}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
    >
      <ArtImage
        src={imgSrc}
        alt={artist}
        eager={true}
        fetchPriority="high"
        imgStyle={{ width: '100%', height: '100%', objectFit: 'cover' }}
        fallback={<div style={L.artistHeaderPlaceholder}><ArtistIcon size={56} /></div>}
        onImageReady={setImgEl}
        onLoadStateChange={(state) => {
          if (state === 'loaded') setPhase('local');
          else if (state === 'error') setPhase('none');
          else setPhase('loading');
        }}
      />
      {onChangePhoto && hovered && (
        <button
          type="button"
          onClick={onChangePhoto}
          style={L.artistPhotoChangeOverlay}
          aria-label="Change artist photo"
          title="Change artist photo"
        >
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
            <path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z" />
            <circle cx="12" cy="13" r="4" />
          </svg>
          Change photo
        </button>
      )}
    </div>
  );
}

function ArtistTileImage({ artistId, artist }: { artistId: ClientEntityId; artist: string }) {
  const version = getArtistPhotoVersion(artistId);
  return (
    <ArtImage
      src={api.artistPhotoUrl(artistId, 300, version || undefined)}
      alt={artist}
      imgStyle={L.gridArtImg}
      fallback={<div style={L.gridArtPlaceholder}><ArtistIcon /></div>}
    />
  );
}

/** A small tile of "Similar Artists" and "Sonically Similar": round for artists, square for albums. */
function SimilarTile({ name, subtitle, square = false, image, onSelect }: {
  name: string;
  subtitle?: string | null;
  square?: boolean;
  image: React.ReactNode;
  onSelect: () => void;
}) {
  const [active, setActive] = useState(false);
  return (
    <button
      type="button"
      style={{ ...L.similarCard, ...(active ? L.similarCardActive : {}) }}
      onClick={onSelect}
      onMouseEnter={() => setActive(true)}
      onMouseLeave={() => setActive(false)}
      onFocus={() => setActive(true)}
      onBlur={() => setActive(false)}
      title={subtitle ? `${name} – ${subtitle}` : undefined}
    >
      <span style={{ ...L.similarArt, ...(square ? L.similarArtSquare : {}) }}>{image}</span>
      <span style={L.similarName}>{name}</span>
      {subtitle && <span style={L.similarSubtitle}>{subtitle}</span>}
    </button>
  );
}

function SimilarArtistsSection({ artistId, onSelect }: {
  artistId: ClientEntityId;
  onSelect: (artist: Artist) => void;
}) {
  const [artists, setArtists] = useState<SimilarArtist[]>([]);

  useEffect(() => {
    let cancelled = false;
    setArtists([]);
    api.artistSimilar(artistId, 12)
      .then(response => {
        if (!cancelled) setArtists(response.artists);
      })
      .catch(() => {
        if (!cancelled) setArtists([]);
      });
    return () => {
      cancelled = true;
    };
  }, [artistId]);

  if (artists.length === 0) return null;

  return (
    <section style={L.similarSection}>
      <div style={L.sectionHeading}>similar artists</div>
      <div style={L.similarGrid}>
        {artists.map(artist => (
          <SimilarTile
            key={artist.id}
            name={artist.name}
            image={<ArtistTileImage artistId={artist.id} artist={artist.name} />}
            onSelect={() => onSelect(artist)}
          />
        ))}
      </div>
    </section>
  );
}

function AlbumTileImage({ albumId, title }: { albumId: ClientEntityId; title: string }) {
  return (
    <ArtImage
      src={api.albumArtUrl(albumId, 300)}
      alt={title}
      imgStyle={L.gridArtImg}
      fallback={<div style={L.gridArtPlaceholder}><AlbumIcon /></div>}
    />
  );
}

/** Albums that sound like this one (sound profiles), under the album's tracks; nothing without any. */
function SimilarAlbumsSection({ albumId, onSelect }: {
  albumId: ClientEntityId;
  onSelect: (album: Album) => void;
}) {
  const [albums, setAlbums] = useState<Album[]>([]);

  useEffect(() => {
    let cancelled = false;
    setAlbums([]);
    api.albumSoundsLike(albumId, 12)
      .then(response => { if (!cancelled) setAlbums(response.albums); })
      .catch(() => {});
    return () => { cancelled = true; };
  }, [albumId]);

  if (albums.length === 0) return null;

  return (
    <section style={L.similarSection}>
      <div style={L.sectionHeading}>Sonically Similar</div>
      <div style={L.similarGrid}>
        {albums.map(album => (
          <SimilarTile
            key={album.id}
            name={album.title}
            subtitle={getAlbumDisplayArtist(album, 'album_artist')}
            square
            image={<AlbumTileImage albumId={album.id} title={album.title} />}
            onSelect={() => onSelect(album)}
          />
        ))}
      </div>
    </section>
  );
}

function ArtistGrid({
  artists, loading, onSelect, onPlay, alphabeticalJump = false, sortDir = 'asc', initialScrollTop = 0, initialAnchorId, onScrollTopChange, onAnchorChange, hybridPreview = false,
  selectMode = false, selectedIds, onToggleSelect,
}: {
  artists: Artist[]; loading: boolean; onSelect: (a: Artist) => void; onPlay: (a: Artist) => void;
  alphabeticalJump?: boolean; sortDir?: 'asc' | 'desc';
  initialScrollTop?: number;
  initialAnchorId?: ClientEntityId;
  onScrollTopChange?: (top: number) => void;
  onAnchorChange?: (id: ClientEntityId) => void;
  hybridPreview?: boolean;
  /** Artist consolidation multi-select (see wip/artist-consolidation-implementation-plan.md). */
  selectMode?: boolean;
  selectedIds?: Set<ClientEntityId>;
  onToggleSelect?: (a: Artist) => void;
}) {
  const gridRef = useRef<HTMLDivElement | null>(null);
  const anchorRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const [activeLetter, setActiveLetter] = useState('#');
  const [hoveredArtistId, setHoveredArtistId] = useState<ClientEntityId | null>(null);
  const letterFirstIndexMap = useMemo(() => buildLetterFirstIndexMap(artists, (artist) => artist.name), [artists]);
  const availableLetters = useMemo(() => new Set(Object.keys(letterFirstIndexMap)), [letterFirstIndexMap]);

  useEffect(() => {
    const container = gridRef.current;
    if (!container) return;
    if (initialScrollTop > 0) container.scrollTop = initialScrollTop;
  }, [initialScrollTop, artists.length]);
  useEffect(() => {
    if (!initialAnchorId) return;
    const container = gridRef.current;
    if (!container) return;
    const node = container.querySelector<HTMLElement>(`[data-root-anchor-id="${initialAnchorId}"]`);
    if (!node) return;
    if (typeof node.scrollIntoView === 'function') {
      node.scrollIntoView({ block: 'nearest' });
    }
  }, [initialAnchorId, artists.length]);

  useEffect(() => {
    const container = gridRef.current;
    if (!container) return;
    const onScroll = () => onScrollTopChange?.(container.scrollTop);
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      container.removeEventListener('scroll', onScroll);
    };
  }, [onScrollTopChange]);

  useEffect(() => {
    if (!alphabeticalJump) return;
    const container = gridRef.current;
    if (!container) return;
    let rafId = 0;
    const updateActiveLetter = () => {
      const y = container.scrollTop + 2;
      let nextActive: string | null = null;
      const letters = sortDir === 'desc' ? [...ALPHA_RAIL_LETTERS].reverse() : ALPHA_RAIL_LETTERS;
      for (const letter of letters) {
        const anchor = anchorRefs.current[letter];
        if (!anchor) continue;
        if (anchor.offsetTop <= y) nextActive = letter;
        else break;
      }
      if (!nextActive) {
        nextActive = letters.find((letter) => !!anchorRefs.current[letter]) ?? '#';
      }
      setActiveLetter((prev) => (prev === nextActive ? prev : nextActive!));
    };
    const onScroll = () => {
      onScrollTopChange?.(container.scrollTop);
      if (rafId) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = 0;
        updateActiveLetter();
      });
    };
    updateActiveLetter();
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      container.removeEventListener('scroll', onScroll);
      if (rafId) window.cancelAnimationFrame(rafId);
    };
  }, [alphabeticalJump, sortDir, artists, onScrollTopChange]);

  const jumpToLetter = useCallback((letter: string) => {
    const container = gridRef.current;
    const anchor = anchorRefs.current[letter];
    if (!container || !anchor) return;
    container.scrollTo({ top: anchor.offsetTop, behavior: 'smooth' });
  }, []);

  if (loading && !artists.length) return <div style={L.empty}>Loading...</div>;
  if (!artists.length) return <div style={L.empty}>No artists found.</div>;

  return (
    <div style={L.alphaShellFill}>
      <div ref={gridRef} style={{ ...L.gridWrap, ...(alphabeticalJump ? L.alphaScrollable : {}) }}>
        {artists.map((artist, i) => {
          const selectable = selectMode && !isVariousArtistsName(artist.name);
          const selected = selectMode && !!selectedIds?.has(artist.id);
          const handleActivate = () => {
            if (selectMode) {
              if (selectable) onToggleSelect?.(artist);
              return;
            }
            const container = gridRef.current;
            if (container) onScrollTopChange?.(container.scrollTop);
            onAnchorChange?.(artist.id);
            onSelect(artist);
          };
          return (
          <div
            role="button"
            tabIndex={0}
            key={artist.id}
            ref={letterFirstIndexMap[toAlphaBucket(artist.name)] === i
              ? (el) => { anchorRefs.current[toAlphaBucket(artist.name)] = el; }
              : undefined}
            data-root-anchor-id={artist.id}
            style={{
              ...L.gridTileBtn,
              ...(hybridPreview
                ? {
                    backgroundColor: 'transparent',
                    borderColor: 'transparent',
                    boxShadow: 'none',
                  }
                : {
                    backgroundColor: selected
                      ? 'color-mix(in srgb, var(--accent) 14%, var(--surface))'
                      : hoveredArtistId === artist.id
                        ? 'color-mix(in srgb, var(--accent) 14%, var(--surface))'
                        : 'var(--surface)',
                    borderColor: selected
                      ? 'color-mix(in srgb, var(--accent) 34%, var(--border))'
                      : hoveredArtistId === artist.id
                        ? 'color-mix(in srgb, var(--accent) 34%, var(--border))'
                        : 'var(--border)',
                  }),
              ...(selectMode && !selectable ? { opacity: 0.5 } : {}),
            }}
            onClick={handleActivate}
            onMouseEnter={() => setHoveredArtistId(artist.id)}
            onMouseLeave={() => setHoveredArtistId((prev) => (prev === artist.id ? null : prev))}
            onKeyDown={(event) => {
              if (event.key === 'Enter' || event.key === ' ') {
                event.preventDefault();
                handleActivate();
              }
            }}
            title={selectMode && !selectable ? 'Not eligible for merging' : artist.name}
          >
            <div style={{
              ...L.gridArt,
              ...(hybridPreview && hoveredArtistId === artist.id ? L.gridArtHovered : {}),
              ...(selected ? { outline: '2px solid var(--accent)', outlineOffset: -2 } : {}),
            }}>
              <ArtistTileImage artistId={artist.id} artist={artist.name} />
              {hybridPreview && (
                <div
                  data-hybrid-art-hover-overlay="artist"
                  aria-hidden="true"
                  style={{
                    ...L.gridArtHoverOverlay,
                    opacity: hoveredArtistId === artist.id ? 1 : 0,
                  }}
                />
              )}
              {selectMode ? (
                <div
                  aria-hidden="true"
                  style={{
                    position: 'absolute', top: 8, left: 8, zIndex: 2,
                    width: 20, height: 20, borderRadius: 5,
                    background: selected ? 'var(--accent)' : 'color-mix(in srgb, var(--surface) 72%, transparent)',
                    backdropFilter: 'blur(2px)',
                    border: `1.5px solid ${selected ? 'var(--accent)' : 'var(--border)'}`,
                    display: 'flex', alignItems: 'center', justifyContent: 'center',
                    opacity: selectable ? 1 : 0.45,
                  }}
                >
                  {selected && (
                    <svg width="11" height="11" viewBox="0 0 24 24" fill="none" style={{ stroke: 'var(--on-accent, #fff)' }} strokeWidth="3" strokeLinecap="round" strokeLinejoin="round">
                      <polyline points="20 6 9 17 4 12" />
                    </svg>
                  )}
                </div>
              ) : (
                <KebabButton
                  target={{ kind: 'artist', artistId: artist.id, name: artist.name }}
                  callbacks={{ onPlay: () => onPlay(artist), onOpen: () => onSelect(artist) }}
                  visible={hoveredArtistId === artist.id}
                  style={L.gridArtKebabBtn}
                />
              )}
            </div>
            <div style={L.gridTitle}>
              {artist.name}
              {!!artist.metadata_locked && <LockBadge />}
            </div>
          </div>
          );
        })}
      </div>
      {alphabeticalJump && (
        <QuickJumpRail availableLetters={availableLetters} activeLetter={activeLetter} onJump={jumpToLetter} />
      )}
    </div>
  );
}
// Root album grid layout constants (must track `L.gridWrap`/`L.gridTileBtn`
// below): minmax(160px,1fr) columns, 12px gap, 16px container padding on every
// side. Metadata height is the non-art part of a tile (padding + border +
// title + optional artist link + rating row), rounded up from the styled
// line-heights for safety headroom against font-rendering variance across
// platforms — see Phase 2 manual verification in the performance plan.
const GRID_MIN_TILE = 160;
const GRID_GAP = 12;
const GRID_PADDING_X = 16;
const GRID_METADATA_HEIGHT_WITH_ARTIST = 92;
const GRID_METADATA_HEIGHT_NO_ARTIST = 72;

/** Exported for direct windowing tests only (root Browse and the artist page render it internally). */
export function AlbumGrid({
  albums, loading, onSelect, onPlay, onQueue, onArtistSelect, showArtist = false, showYear = false, groupBy = 'artist', fill = true, alphabeticalJump = false, initialScrollTop = 0, initialAnchorId, onScrollTopChange, onAnchorChange, hybridPreview = false,
}: {
  albums: Album[]; loading: boolean; onSelect: (a: Album) => void;
  onPlay: (a: Album) => void;
  onQueue: (a: Album) => void;
  onArtistSelect?: (artistName: string, album: Album) => void;
  showArtist?: boolean;
  showYear?: boolean;
  groupBy?: 'artist' | 'album_artist';
  /** False: natural height inside a page that scrolls itself (artist page), without windowing or the letter rail. */
  fill?: boolean;
  alphabeticalJump?: boolean;
  initialScrollTop?: number;
  initialAnchorId?: ClientEntityId;
  onScrollTopChange?: (top: number) => void;
  onAnchorChange?: (id: ClientEntityId) => void;
  hybridPreview?: boolean;
}) {
  const gridRef = useRef<HTMLDivElement | null>(null);
  const anchorRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const [activeLetter, setActiveLetter] = useState('#');
  const [hoveredAlbumId, setHoveredAlbumId] = useState<ClientEntityId | null>(null);
  const [hoveredArtistLinkId, setHoveredArtistLinkId] = useState<ClientEntityId | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const vintage = useVintageStyle();
  const [focusedIndex, setFocusedIndex] = useState<number | null>(null);
  const letterFirstIndexMap = useMemo(() => buildLetterFirstIndexMap(albums, (album) => album.title), [albums]);
  const availableLetters = useMemo(() => new Set(Object.keys(letterFirstIndexMap)), [letterFirstIndexMap]);

  // Windowing only activates once the container has a real measured width (see
  // useContainerSize) — unmeasured environments (tests, a hidden container at
  // mount) fall back to the original unwindowed render below.
  const { size: containerSize, attachRef: attachGridRef } = useContainerSize(gridRef);
  const windowed = fill && (containerSize.width > 0 || albums.length >= WINDOWING_SIZE_THRESHOLD);
  const metadataHeight = showArtist ? GRID_METADATA_HEIGHT_WITH_ARTIST : GRID_METADATA_HEIGHT_NO_ARTIST;
  const columns = windowed ? computeGridColumns(containerSize.width, GRID_MIN_TILE, GRID_GAP, GRID_PADDING_X) : 0;
  const tileWidth = windowed ? computeGridTileWidth(containerSize.width, columns, GRID_GAP, GRID_PADDING_X) : 0;
  const rowHeight = windowed ? tileWidth + metadataHeight + GRID_GAP : 0;
  const totalRows = windowed ? Math.ceil(albums.length / Math.max(1, columns)) : 0;
  const canvasHeight = windowed && totalRows > 0 ? totalRows * rowHeight - GRID_GAP : 0;

  // Initial scroll position restore — same DOM assignment either way; also
  // syncs the windowed-mode scrollTop state so the first windowed render
  // already reflects the restored position instead of waiting for a scroll event.
  useEffect(() => {
    const container = gridRef.current;
    if (!container) return;
    if (initialScrollTop > 0) {
      container.scrollTop = initialScrollTop;
      setScrollTop(initialScrollTop);
    }
  }, [initialScrollTop, albums.length]);

  // Initial anchor restore — unwindowed: DOM measurement (existing behavior).
  useEffect(() => {
    if (!initialAnchorId || windowed) return;
    const container = gridRef.current;
    if (!container) return;
    const node = container.querySelector<HTMLElement>(`[data-root-anchor-id="${initialAnchorId}"]`);
    if (!node) return;
    if (typeof node.scrollIntoView === 'function') {
      node.scrollIntoView({ block: 'nearest' });
    }
  }, [initialAnchorId, albums.length, windowed]);

  // Initial anchor restore — windowed: maps the album id to its current sorted
  // index, then to a row offset, with no DOM dependency (plan §7 item 3).
  useEffect(() => {
    if (!initialAnchorId || !windowed || columns <= 0 || rowHeight <= 0) return;
    const container = gridRef.current;
    if (!container) return;
    const idx = albums.findIndex((a) => a.id === initialAnchorId);
    if (idx < 0) return;
    const top = Math.floor(idx / columns) * rowHeight;
    container.scrollTop = top;
    setScrollTop(top);
  }, [initialAnchorId, albums, windowed, columns, rowHeight]);

  useEffect(() => {
    const container = gridRef.current;
    if (!container) return;
    const onScroll = () => onScrollTopChange?.(container.scrollTop);
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      container.removeEventListener('scroll', onScroll);
    };
  }, [onScrollTopChange]);

  // Windowed-mode scroll tracking: keeps `scrollTop` state (which drives the
  // rendered row window below) in sync, rAF-throttled like the alpha-jump
  // active-letter tracker below.
  useEffect(() => {
    if (!windowed) return;
    const container = gridRef.current;
    if (!container) return;
    let rafId = 0;
    const onScroll = () => {
      if (rafId) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = 0;
        setScrollTop(container.scrollTop);
      });
    };
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      container.removeEventListener('scroll', onScroll);
      if (rafId) window.cancelAnimationFrame(rafId);
    };
  }, [windowed]);

  // Alpha-rail active-letter tracking — unwindowed: DOM offsetTop measurement
  // (existing behavior).
  useEffect(() => {
    if (!alphabeticalJump || windowed) return;
    const container = gridRef.current;
    if (!container) return;
    let rafId = 0;
    const updateActiveLetter = () => {
      const y = container.scrollTop + 2;
      let nextActive: string | null = null;
      for (const letter of ALPHA_RAIL_LETTERS) {
        const anchor = anchorRefs.current[letter];
        if (!anchor) continue;
        if (anchor.offsetTop <= y) nextActive = letter;
        else break;
      }
      if (!nextActive) {
        nextActive = ALPHA_RAIL_LETTERS.find((letter) => !!anchorRefs.current[letter]) ?? '#';
      }
      setActiveLetter((prev) => (prev === nextActive ? prev : nextActive!));
    };
    const onScroll = () => {
      onScrollTopChange?.(container.scrollTop);
      if (rafId) return;
      rafId = window.requestAnimationFrame(() => {
        rafId = 0;
        updateActiveLetter();
      });
    };
    updateActiveLetter();
    container.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      container.removeEventListener('scroll', onScroll);
      if (rafId) window.cancelAnimationFrame(rafId);
    };
  }, [alphabeticalJump, albums, onScrollTopChange, windowed]);

  // Alpha-rail active-letter tracking — windowed: derived from the row index
  // math instead of measuring DOM anchors that may not be mounted.
  useEffect(() => {
    if (!alphabeticalJump || !windowed || columns <= 0 || rowHeight <= 0) return;
    const currentRow = Math.floor(scrollTop / rowHeight);
    let nextActive: string | null = null;
    for (const letter of ALPHA_RAIL_LETTERS) {
      const idx = letterFirstIndexMap[letter];
      if (idx === undefined) continue;
      const row = Math.floor(idx / columns);
      if (row <= currentRow) nextActive = letter;
      else break;
    }
    if (!nextActive) {
      nextActive = ALPHA_RAIL_LETTERS.find((letter) => letterFirstIndexMap[letter] !== undefined) ?? '#';
    }
    setActiveLetter((prev) => (prev === nextActive ? prev : nextActive!));
  }, [alphabeticalJump, windowed, scrollTop, columns, rowHeight, letterFirstIndexMap]);

  const jumpToLetter = useCallback((letter: string) => {
    const container = gridRef.current;
    if (!container) return;
    if (windowed && columns > 0 && rowHeight > 0) {
      const idx = letterFirstIndexMap[letter];
      if (idx === undefined) return;
      const top = Math.floor(idx / columns) * rowHeight;
      container.scrollTo({ top, behavior: 'smooth' });
      return;
    }
    const anchor = anchorRefs.current[letter];
    if (!anchor) return;
    container.scrollTo({ top: anchor.offsetTop, behavior: 'smooth' });
  }, [windowed, columns, rowHeight, letterFirstIndexMap]);

  if (loading && !albums.length) return <div style={L.empty}>Loading...</div>;
  if (!albums.length) return <div style={L.empty}>No albums found.</div>;

  const renderTile = (album: Album, index: number, extraStyle: React.CSSProperties | undefined, attachAnchorRef: boolean) => {
    const displayArtist = getAlbumDisplayArtist(album, groupBy);
    return (
      <div
        role="button"
        tabIndex={0}
        key={album.id}
        ref={attachAnchorRef && letterFirstIndexMap[toAlphaBucket(album.title)] === index
          ? (el: HTMLDivElement | null) => { anchorRefs.current[toAlphaBucket(album.title)] = el; }
          : undefined}
        data-root-anchor-id={attachAnchorRef ? album.id : undefined}
        style={{
          ...L.gridTileBtn,
          ...extraStyle,
          ...(hybridPreview
            ? {
                backgroundColor: 'transparent',
                borderColor: 'transparent',
                boxShadow: 'none',
              }
            : {
                backgroundColor: hoveredAlbumId === album.id
                  ? 'color-mix(in srgb, var(--accent) 14%, var(--surface))'
                  : 'var(--surface)',
                borderColor: hoveredAlbumId === album.id
                  ? 'color-mix(in srgb, var(--accent) 34%, var(--border))'
                  : 'var(--border)',
              }),
        }}
        onClick={() => {
          const container = gridRef.current;
          if (container) onScrollTopChange?.(container.scrollTop);
          onAnchorChange?.(album.id);
          onSelect(album);
        }}
        onMouseEnter={() => setHoveredAlbumId(album.id)}
        onMouseLeave={() => setHoveredAlbumId((prev) => (prev === album.id ? null : prev))}
        onFocus={() => setFocusedIndex(index)}
        onBlur={() => setFocusedIndex((prev) => (prev === index ? null : prev))}
        onKeyDown={(event) => {
          if (event.key === 'Enter' || event.key === ' ') {
            event.preventDefault();
            const container = gridRef.current;
            if (container) onScrollTopChange?.(container.scrollTop);
            onAnchorChange?.(album.id);
            onSelect(album);
          }
        }}
        title={album.title}
      >
        <div style={{
          ...L.gridArt,
          ...(hybridPreview && !vintage && hoveredAlbumId === album.id ? L.gridArtHovered : {}),
          ...(vintage ? L.gridArtVintage : {}),
        }}>
          {vintage ? (
            // The sleeve is smaller than the (unchanged) art box, so the record peeks into the
            // remaining room and the windowed grid's tile/row maths stay as they are.
            <div style={{ ...L.gridVintageSleeve, ...vintage.styles.gridSleeve }}>
              <VintageRecord albumId={album.id} hovered={hoveredAlbumId === album.id} compact />
              <div style={{ ...VINTAGE_SLEEVE_COVER_STYLE, ...vintage.styles.sleeveCover, ...L.gridVintageCover }}>
                <AlbumTileImage albumId={album.id} title={album.title} />
              </div>
            </div>
          ) : (
            <AlbumTileImage albumId={album.id} title={album.title} />
          )}
          <VersionsBadge count={album.version_count} />
          {hybridPreview && !vintage && (
            <div
              data-hybrid-art-hover-overlay="album"
              aria-hidden="true"
              style={{
                ...L.gridArtHoverOverlay,
                opacity: hoveredAlbumId === album.id ? 1 : 0,
              }}
            />
          )}
          <KebabButton
            target={{ kind: 'album', albumId: album.id, title: album.title }}
            callbacks={{ onPlay: () => onPlay(album), onQueue: () => onQueue(album) }}
            visible={hoveredAlbumId === album.id}
            style={L.gridArtKebabBtn}
          />
          <button
            type="button"
            style={{
              ...L.gridArtPlayBtn,
              opacity: hoveredAlbumId === album.id ? 1 : 0,
              pointerEvents: hoveredAlbumId === album.id ? 'auto' : 'none',
            }}
            title="Play album"
            aria-label={`Play album ${album.title}`}
            onClick={(e) => {
              e.stopPropagation();
              onPlay(album);
            }}
          >
            <PlayIcon size={14} />
          </button>
        </div>
        <div style={L.gridTitle}>{album.title}</div>
        {showYear && album.year && <div style={L.gridYear}>{album.year}</div>}
        {showArtist && displayArtist && (
          <button
            type="button"
            style={{
              ...L.gridArtistLink,
              color: hoveredArtistLinkId === album.id ? 'var(--accent)' : 'var(--text-muted)',
              textDecoration: hoveredArtistLinkId === album.id ? 'underline' : 'none',
              textUnderlineOffset: hoveredArtistLinkId === album.id ? 2 : undefined,
            }}
            onClick={(event) => {
              event.stopPropagation();
              onArtistSelect?.(displayArtist, album);
            }}
            onMouseEnter={() => setHoveredArtistLinkId(album.id)}
            onMouseLeave={() => setHoveredArtistLinkId((prev) => (prev === album.id ? null : prev))}
            onFocus={() => setHoveredArtistLinkId(album.id)}
            onBlur={() => setHoveredArtistLinkId((prev) => (prev === album.id ? null : prev))}
            title={`Open artist ${displayArtist}`}
            aria-label={`Open artist ${displayArtist}`}
          >
            {displayArtist}
          </button>
        )}
        <div style={L.gridRatingWrap}>
          <StarRating
            value={album.rating ?? null}
            ariaLabel={`${album.title} album rating`}
            size="compact"
            subdued={true}
            showValue={true}
          />
        </div>
      </div>
    );
  };

  let gridBody: React.ReactNode;
  if (windowed) {
    let [startRow, endRow] = computeVisibleRowRange(scrollTop, containerSize.height, rowHeight, totalRows, GRID_OVERSCAN_ROWS);
    // Keep the focused tile mounted even if scrolled outside the window, so
    // tab/keyboard focus is never dropped onto an unmounted card.
    if (focusedIndex != null && columns > 0) {
      const focusedRow = Math.floor(focusedIndex / columns);
      if (focusedRow < startRow) startRow = focusedRow;
      if (focusedRow > endRow) endRow = focusedRow;
    }
    const startIndex = Math.max(0, startRow * columns);
    const endIndex = Math.min(albums.length, (endRow + 1) * columns);
    const items: React.ReactNode[] = [];
    for (let i = startIndex; i < endIndex; i++) {
      const row = Math.floor(i / columns);
      const col = i % columns;
      items.push(renderTile(albums[i], i, {
        position: 'absolute',
        top: row * rowHeight,
        left: col * (tileWidth + GRID_GAP),
        width: tileWidth,
      }, false));
    }
    gridBody = <div style={{ position: 'relative', height: canvasHeight }}>{items}</div>;
  } else {
    gridBody = albums.map((album, i) => renderTile(album, i, undefined, true));
  }

  return (
    <div style={fill ? L.alphaShellFill : L.alphaShellStatic}>
      <div
        ref={attachGridRef}
        style={{
          ...L.gridWrap,
          ...(fill ? {} : L.gridWrapStatic),
          ...(alphabeticalJump && fill ? L.alphaScrollable : {}),
          ...(windowed ? { display: 'block' } : {}),
        }}
      >
        {gridBody}
      </div>
      {alphabeticalJump && fill && (
        <QuickJumpRail availableLetters={availableLetters} activeLetter={activeLetter} onJump={jumpToLetter} />
      )}
    </div>
  );
}
/** One album section of the artist page, as tiles or as the table. Nothing when it has no albums. */
function ArtistAlbumSection({ title, view, albums, loading = false, showArtist = false, groupBy, hybridPreview, onSelect, onPlay, onQueue, onArtistSelect }: {
  title: string;
  view: RootViewMode;
  albums: Album[];
  loading?: boolean;
  showArtist?: boolean;
  groupBy: 'artist' | 'album_artist';
  hybridPreview: boolean;
  onSelect: (a: Album) => void;
  onPlay: (a: Album) => void;
  onQueue: (a: Album) => void;
  onArtistSelect?: (artistName: string) => void;
}) {
  if (!albums.length && !loading) return null;
  const shared = { albums, loading, showArtist, groupBy, onSelect, onPlay, onQueue, fill: false };
  return (
    <>
      <div style={L.sectionHeading}>{title}</div>
      {view === 'grid'
        ? <AlbumGrid {...shared} showYear onArtistSelect={onArtistSelect} hybridPreview={hybridPreview} />
        : <AlbumList {...shared} showThumbnail />}
    </>
  );
}

function LockBadge() {
  return (
    <span title="Custom metadata — protected from auto-scan" style={{ display: 'inline-flex', alignItems: 'center', gap: 4, fontSize: 13, color: 'var(--accent)', verticalAlign: 'middle', marginLeft: 8 }}>
      <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round"><rect x="3" y="11" width="18" height="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>
    </span>
  );
}

const ARTIST_STAT_ICONS = {
  album: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 14a2 2 0 1 0 0-4 2 2 0 0 0 0 4z',
  track: 'M9 18V5l12-2v13M6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM18 19a3 3 0 1 0 0-6 3 3 0 0 0 0 6z',
};

/** Header stats: albums and tracks, plus featured-on and written counts when the artist has them. */
function ArtistStats({ artist, credits }: { artist: Artist; credits?: ArtistCredits | null }) {
  const featured = credits?.counts.featured ?? 0;
  const written = credits?.counts.composer ?? 0;
  const tracks = Math.max(artist.track_count, credits?.performed_tracks ?? 0);
  const stat = (key: string, icon: React.ReactNode, value: number, label: string) => (
    <span key={key} data-testid={`artist-stat-${key}`} style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}>
      {icon}
      <b style={{ color: 'var(--text)', fontWeight: 700 }}>{value}</b> {label}
    </span>
  );
  const svg = (path: string) => (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round"
      strokeLinejoin="round" aria-hidden="true" style={{ color: 'var(--accent)', opacity: 0.85 }}>
      <path d={path} />
    </svg>
  );
  const accent = { color: 'var(--accent)', opacity: 0.85 };
  return (
    <div style={{ ...L.albumMeta, display: 'flex', flexWrap: 'wrap', gap: '4px 16px', alignItems: 'center' }}>
      {stat('albums', svg(ARTIST_STAT_ICONS.album), artist.album_count, artist.album_count === 1 ? 'album' : 'albums')}
      {stat('tracks', svg(ARTIST_STAT_ICONS.track), tracks, tracks === 1 ? 'track' : 'tracks')}
      {featured > 0 && stat('featured', <CreditRoleIcon role="featured" size={15} style={accent} />, featured, 'featured on')}
      {written > 0 && stat('written', <CreditRoleIcon role="composer" size={15} style={accent} />, written, 'written')}
    </div>
  );
}

function ArtistHeader({
  artist, onPlayRadio, radioLoading, radioNotice, onRefreshed, onRateArtist, adaptiveAccentEnabled, canEditMetadata = false,
  credits, onPlayCredited,
}: {
  artist: Artist;
  /** The artist's credits (header stats and Play). */
  credits?: ArtistCredits | null;
  /** Play every track the artist performs on (`all`), or only their own (`main`); `shuffle` shuffles. */
  onPlayCredited?: (scope: 'all' | 'main', shuffle: boolean) => void;
  onPlayRadio: (options: ArtistRadioOptions) => void;
  radioLoading: boolean;
  /** Non-blocking note when the last radio was built from less data than usual. */
  radioNotice?: string | null;
  onRefreshed: () => void;
  onRateArtist: (rating: number | null) => void | Promise<void>;
  adaptiveAccentEnabled: boolean;
  canEditMetadata?: boolean;
}) {
  const [showMeta, setShowMeta] = useState(false);
  const [showEdit, setShowEdit] = useState(false);
  const [showPhotoPicker, setShowPhotoPicker] = useState(false);
  const [photoToken, setPhotoToken] = useState(() => getArtistPhotoVersion(artist.id));
  const [mergeInfo, setMergeInfo] = useState<ArtistMergeInfo | null>(null);
  const [showUnmerge, setShowUnmerge] = useState(false);
  const [lockingIdentity, setLockingIdentity] = useState(false);

  useEffect(() => {
    let cancelled = false;
    setMergeInfo(null);
    api.getArtistMergeInfo(artist.id).then((info) => {
      if (!cancelled) setMergeInfo(info);
    }).catch(() => {});
    return () => { cancelled = true; };
  }, [artist.id]);

  // Covers the case where `artist` changes without this component remounting
  // (e.g. clicking through to a similar artist) — the lazy `useState` above
  // only runs once per mount, so without this the photo version would keep
  // whichever artist's version it was initialized with.
  useEffect(() => {
    setPhotoToken(getArtistPhotoVersion(artist.id));
  }, [artist.id]);

  const handleLockNow = async () => {
    if (lockingIdentity) return;
    setLockingIdentity(true);
    try {
      await api.lockArtistIdentity(artist.id);
      onRefreshed();
    } catch {
      // Surfaced only via the state staying pending — not critical enough
      // to interrupt the page with an error banner.
    } finally {
      setLockingIdentity(false);
    }
  };

  return (
    <div style={L.artistHeader}>
      <div style={L.artistHeaderLeft}>
        <ArtistPhoto
          artistId={artist.id}
          artist={artist.name}
          refreshToken={photoToken}
          adaptiveAccentEnabled={adaptiveAccentEnabled}
          onChangePhoto={canEditMetadata ? () => setShowPhotoPicker(true) : undefined}
        />
        <div>
          <div style={L.albumTitle}>
            {artist.name}
            {!!artist.metadata_locked && <LockBadge />}
          </div>
          <ArtistStats artist={artist} credits={credits} />
          {!!artist.identity_lock_pending && (
            <div style={{ display: 'flex', alignItems: 'center', gap: 10, fontSize: 14, color: 'var(--text-muted)', marginTop: 6 }}>
              <span style={{ width: 6, height: 6, borderRadius: '50%', backgroundColor: 'var(--accent)', opacity: 0.6, animation: 'pulse 1.2s ease-in-out infinite' }} />
              <span>Matching artist metadata online…</span>
              {canEditMetadata && (
                <button
                  onClick={handleLockNow}
                  disabled={lockingIdentity}
                  style={{ background: 'none', border: 'none', padding: 0, color: 'var(--accent)', cursor: lockingIdentity ? 'default' : 'pointer', fontSize: 13, fontFamily: 'inherit' }}
                >
                  {lockingIdentity ? 'Locking…' : 'Lock now'}
                </button>
              )}
            </div>
          )}
          {!!mergeInfo?.merged && !!mergeInfo.members.length && (
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 14, color: 'var(--text-muted)', marginTop: 6, flexWrap: 'wrap' }}>
              <span>
                Merged from: {mergeInfo.members.map((m, i) => (
                  <React.Fragment key={String(m.id)}>
                    {i > 0 ? ', ' : ''}<span style={{ color: 'var(--text)' }}>{m.original_name}</span>
                  </React.Fragment>
                ))}
              </span>
              {canEditMetadata && (
                <>
                  <span style={{ opacity: 0.4 }}>·</span>
                  <button
                    onClick={() => setShowUnmerge(true)}
                    style={{ background: 'none', border: 'none', padding: 0, color: 'var(--accent)', cursor: 'pointer', fontSize: 14, fontFamily: 'inherit' }}
                  >
                    Unmerge
                  </button>
                </>
              )}
            </div>
          )}
          {!!artist.styles?.length && (
            <div style={{ ...L.bioTags, marginTop: 8 }}>
              {artist.styles.map(style => (
                <span key={style} style={L.bioTag}>{style}</span>
              ))}
            </div>
          )}
          <div style={{ marginTop: 10 }}>
            <StarRating
              value={artist.rating ?? null}
              onChange={onRateArtist}
              ariaLabel={`${artist.name} artist rating`}
              showValue={true}
            />
          </div>
          <div style={{ display: 'flex', gap: 6, marginTop: 12, alignItems: 'center', flexWrap: 'wrap' }}>
            {onPlayCredited && (
              <>
                <button
                  className="icon-action-btn icon-action-btn--primary"
                  data-tip="Play"
                  aria-label={`Play ${artist.name}`}
                  onClick={() => onPlayCredited('all', false)}
                >
                  <PlayIcon size={15} />
                </button>
                <button
                  className="icon-action-btn"
                  data-tip="Shuffle"
                  aria-label={`Shuffle everything ${artist.name} is on`}
                  onClick={() => onPlayCredited('all', true)}
                >
                  <ShuffleIcon />
                </button>
              </>
            )}
            <ArtistRadioSplitButton
              artistId={artist.id}
              artistName={artist.name}
              loading={radioLoading}
              onStart={onPlayRadio}
            />
            <button className="icon-action-btn" data-tip="Edit" aria-label="Edit artist" onClick={() => setShowEdit(true)}>
              <EditIcon />
            </button>
            <button className="icon-action-btn" data-tip="Refresh Metadata" aria-label="Refresh metadata" onClick={() => setShowMeta(true)}>
              <RefreshIcon />
            </button>
          </div>
          {onPlayCredited && (credits?.counts.featured ?? 0) > 0 && (
            <div style={{ fontSize: 13, color: 'var(--text-muted)', marginTop: 8 }}>
              Play includes featured tracks ·{' '}
              <button
                type="button"
                onClick={() => onPlayCredited('main', false)}
                style={{ background: 'none', border: 'none', padding: 0, font: 'inherit', color: 'var(--accent)', cursor: 'pointer' }}
              >
                Main tracks only
              </button>
            </div>
          )}
          {radioNotice && (
            <div role="status" data-testid="radio-notice" style={{ marginTop: 8, fontSize: 13, color: 'var(--text-muted)', maxWidth: 520 }}>
              {radioNotice}
            </div>
          )}
        </div>
      </div>
      <AboutBlock kind="artist" id={artist.id} />
      {showMeta && (
        <MetadataRefreshModal
          mode="artist"
          entityId={artist.id}
          initialArtist={artist.name}
          onClose={() => setShowMeta(false)}
          onApplied={() => { setShowMeta(false); onRefreshed(); }}
        />
      )}
      {showEdit && (
        <MetadataEditModal
          mode="artist"
          entityId={artist.id}
          initialData={artist}
          onClose={() => setShowEdit(false)}
          onSaved={() => { setShowEdit(false); setPhotoToken(bumpArtistPhotoVersion(artist.id)); onRefreshed(); }}
        />
      )}
      {showUnmerge && mergeInfo?.merged && (
        <UnmergeModal
          artistId={artist.id}
          artistName={artist.name}
          members={mergeInfo.members}
          onClose={() => setShowUnmerge(false)}
          onUnmerged={() => { setShowUnmerge(false); onRefreshed(); }}
        />
      )}
      {showPhotoPicker && (
        <ArtistPhotoPicker
          artistId={artist.id}
          artistName={artist.name}
          onClose={() => setShowPhotoPicker(false)}
          onSelected={() => { setPhotoToken(bumpArtistPhotoVersion(artist.id)); onRefreshed(); }}
        />
      )}
    </div>
  );
}



function TrackList({
  tracks, loading, album,
  onPlayTrack, onQueueTrack, onPlayAll, onShuffle, onQueueAll, onPlayVinyl, onRefreshed, onArtistClick, onRateAlbum, onRateTrack, adaptiveAccentEnabled,
  onOpenArtist, onOpenVersion, onVersionPinChanged, onOpenAlbum,
}: {
  tracks: Track[]; loading: boolean; album: Album;
  onPlayTrack: (t: Track) => void;
  onQueueTrack: (t: Track) => void;
  onPlayAll: () => void;
  onShuffle: () => void;
  onQueueAll: () => void;
  onPlayVinyl: () => void;
  onRefreshed: (mergedIntoId?: ClientEntityId) => void;
  onArtistClick?: () => void;
  onRateAlbum: (rating: number | null) => void | Promise<void>;
  onRateTrack: (track: Track, rating: number | null) => void | Promise<void>;
  adaptiveAccentEnabled: boolean;
  /** Opens one of a track's credited artists. */
  onOpenArtist?: (artist: ArtistLink) => void;
  /** Opens another version of this album ("Other versions"). */
  onOpenVersion?: (version: AlbumVersion) => void;
  /** The user pinned or unpinned this version. */
  onVersionPinChanged?: () => void;
  /** Opens an album from "Sonically Similar". */
  onOpenAlbum: (album: Album) => void;
}) {
  const { versions, togglePin } = useAlbumVersions(album.id);
  const [showMeta, setShowMeta] = useState(false);
  const [showEdit, setShowEdit] = useState(false);
  const [coverRefreshToken, setCoverRefreshToken] = useState(0);
  const [hoveredTrackId, setHoveredTrackId] = useState<ClientEntityId | null>(null);
  if (loading) return <div style={L.empty}>Loading…</div>;
  if (!tracks.length) return <div style={L.empty}>No tracks found.</div>;

  const totalDur = tracks.reduce((acc, t) => acc + (t.duration ?? 0), 0);
  const artistName = album.album_artist || album.artist || '';

  return (
    <div style={{ display: 'flex', flexDirection: 'column', minHeight: 0, flex: 1 }}>
      {/* Album header: cover+meta on left, About text on right */}
      <div style={L.albumHeader}>
        {/* Left pane: art + title + buttons */}
        <div style={{ display: 'flex', alignItems: 'flex-start', gap: 20, flexShrink: 0 }}>
          <AlbumCover albumId={album.id} title={album.title} refreshToken={coverRefreshToken} adaptiveAccentEnabled={adaptiveAccentEnabled} />
          <div style={{ minWidth: 0, maxWidth: 360 }}>
            <div style={L.albumTitle}>{album.title}{!!album.metadata_locked && <LockBadge />}</div>
            {(versions?.label ?? album.edition_label) && (
              <div style={{ margin: '0 0 8px' }}><EditionLabel label={versions?.label ?? album.edition_label} /></div>
            )}
            <div style={L.albumRatingRow}>
              <StarRating
                value={album.rating ?? null}
                onChange={onRateAlbum}
                ariaLabel={`${album.title} album rating`}
                size="hero"
                showValue={true}
              />
            </div>
            <div style={L.albumMeta}>
              {(() => {
                const displayArtist = album.album_artist && album.album_artist !== album.artist
                  ? `${album.album_artist} (Album Artist)` : album.artist;
                const yearLine = editionYearLine(album.year, versions?.originalYear ?? album.original_year);
                const rest = [yearLine, album.label, `${tracks.length} tracks`, fmtDur(totalDur)].filter(Boolean).join(' · ');
                return (<>
                  {displayArtist && onArtistClick
                    ? <button onClick={onArtistClick} style={{ background: 'none', border: 'none', padding: 0, color: 'var(--accent)', cursor: 'pointer', fontSize: 'inherit', fontFamily: 'inherit', textDecoration: 'none' }} onMouseEnter={e => (e.currentTarget.style.textDecoration = 'underline')} onMouseLeave={e => (e.currentTarget.style.textDecoration = 'none')}>{displayArtist}</button>
                    : displayArtist}
                  {displayArtist && rest ? ' · ' : ''}{rest}
                </>);
              })()}
            </div>
            <div style={{ display: 'flex', gap: 6, marginTop: 14 }}>
              <button className="icon-action-btn icon-action-btn--primary" data-tip="Play All" aria-label="Play All" onClick={onPlayAll}>
                <PlayIcon size={15} />
              </button>
              <button className="icon-action-btn" data-tip="Shuffle Play" aria-label="Shuffle play all tracks" onClick={onShuffle}>
                <ShuffleIcon />
              </button>
              <button className="icon-action-btn" data-tip="Queue All" aria-label="Queue all tracks" onClick={onQueueAll}>
                <QueueIcon />
              </button>
              <button className="icon-action-btn" data-tip="Vinyl Mode" aria-label="Play in Vinyl Mode" onClick={onPlayVinyl}>
                <VinylIcon />
              </button>
              <button className="icon-action-btn" data-tip="Edit" aria-label="Edit album" onClick={() => setShowEdit(true)}>
                <EditIcon />
              </button>
              <button className="icon-action-btn" data-tip="Refresh Metadata" aria-label="Refresh metadata" onClick={() => setShowMeta(true)}>
                <RefreshIcon />
              </button>
              {versions && versions.versions.length > 1 && (
                <PinVersionButton
                  pinned={versions.pinned}
                  onToggle={() => { void togglePin().then(() => onVersionPinChanged?.()).catch(() => {}); }}
                />
              )}
            </div>
          </div>
        </div>
        {/* Right pane: album description */}
        <AboutBlock kind="album" id={album.id} />
      </div>
      {showMeta && (
        <MetadataRefreshModal
          mode="album"
          entityId={album.id}
          initialArtist={artistName}
          initialAlbum={album.title}
          onClose={() => setShowMeta(false)}
          onApplied={(mergedIntoId) => { setShowMeta(false); setCoverRefreshToken((v) => v + 1); onRefreshed(mergedIntoId); }}
        />
      )}
      {showEdit && (
        <MetadataEditModal
          mode="album"
          entityId={album.id}
          initialData={album}
          onClose={() => setShowEdit(false)}
          onSaved={() => { setShowEdit(false); setCoverRefreshToken((v) => v + 1); onRefreshed(); }}
        />
      )}

      {versions && versions.versions.length > 1 && onOpenVersion && (
        <div style={{ padding: '4px 0 12px' }}>
          <OtherVersionsStrip current={album.id} versions={versions.versions} onOpen={onOpenVersion} />
        </div>
      )}

      {/* Track rows */}
      <div style={{ flex: 1, overflowY: 'auto', paddingBottom: 0 }}>
        {tracks.map((track, i) => (
          <div
            key={track.id}
            style={{
              ...L.trackRow,
              backgroundColor: hoveredTrackId === track.id
                ? 'color-mix(in srgb, var(--accent) 14%, transparent)'
                : i % 2 === 0 ? 'transparent' : 'rgba(255,255,255,0.018)',
            }}
            onClick={() => onPlayTrack(track)}
            onMouseEnter={() => setHoveredTrackId(track.id)}
            onMouseLeave={() => setHoveredTrackId((prev) => (prev === track.id ? null : prev))}
          >
            <div style={L.trackNum}>
              {track.track_number ?? <span style={{ opacity: 0.3 }}>–</span>}
            </div>
            <button
              style={L.playRowBtn}
              onClick={e => { e.stopPropagation(); onPlayTrack(track); }}
              title="Play"
            >
              <PlayIcon />
            </button>
            <div style={{ flex: 1, minWidth: 0 }}>
              <div style={{ display: 'flex', alignItems: 'center', minWidth: 0 }}>
                <span style={{ ...L.trackTitle, minWidth: 0 }}>{track.title || track.file_name}</span>
                <CopiesChip track={track} />
              </div>
              {track.artist && !sameArtistText(track.artist, album.album_artist || album.artist) && (
                <div style={track.artists?.length ? { ...L.secondaryText, ...WRAP_LINKS } : L.secondaryText}>
                  <ArtistLinks text={track.artist} artists={track.artists} onOpenArtist={onOpenArtist} />
                </div>
              )}
            </div>
            {track.bitrate && (
              <div style={L.meta}>{track.bitrate}k</div>
            )}
            <div
              style={L.trackRatingCell}
              onClick={(event) => event.stopPropagation()}
              onMouseDown={(event) => event.stopPropagation()}
            >
              <StarRating
                value={track.rating ?? null}
                onChange={(rating) => onRateTrack(track, rating)}
                ariaLabel={`${track.title || track.file_name} track rating`}
                size="compact"
                subdued={hoveredTrackId !== track.id && !track.rating}
              />
            </div>
            {track.has_deep_analysis && (
              <span style={{ fontSize: 12, color: 'var(--accent)', opacity: 0.55, flexShrink: 0 }} title="Sonic Fingerprint available — AI stem analysis complete">✦</span>
            )}
            <div style={{ ...L.meta, minWidth: 44, textAlign: 'right', fontVariantNumeric: 'tabular-nums' }}>
              {fmtTrackDur(track.duration)}
            </div>
            <KebabButton
              target={{ kind: 'track', trackId: track.id, title: track.title || track.file_name }}
              callbacks={{ onPlay: () => onPlayTrack(track), onQueue: () => onQueueTrack(track) }}
              visible={hoveredTrackId === track.id}
            />
          </div>
        ))}
        <SimilarAlbumsSection albumId={album.id} onSelect={onOpenAlbum} />
      </div>
    </div>
  );
}

// ─── Browse View (top-level) ──────────────────────────────────────────────────

type BrowseTab = 'artists' | 'albums';
/** Root views that are not the artist/album library lists. */
export type BrowseSpecial = 'favourites' | 'radio';
type RootViewMode = 'table' | 'grid';
const ARTIST_ALBUM_VIEW_KEY = 'browse_artist_album_view';
type DrillState =
  | { level: 'root' }
  | { level: 'artist'; artist: Artist }
  | { level: 'album'; album: Album; artist: Artist | null };

interface Props {
  libraries: Library[];
  playTrack: (track: Track, allTracks?: Track[], source?: import('../types').QueueSource) => void;
  playAlbumInVinylMode: (tracks: Track[], albumId: ClientEntityId) => void;
  addToQueue: (track: Track) => void;
  openAlbumRequest?: { album: Album; token: number } | null;
  openArtistRequest?: { artist: Artist; token: number } | null;
  openGenreRequest?: { genre: string; token: number } | null;
  resetRequest?: number | null;
  adaptiveAccentEnabled?: boolean;
  forcedLibraryIds?: ClientEntityId[] | null;
  hybridPreview?: boolean;
  hideCompilationOnlyArtists?: boolean;
  /** Admins, and users granted "Allow metadata editing", may merge/unmerge
   * duplicate artists (artist consolidation). Mirrors the server's
   * `can_edit_metadata` check — see `music_routes.rs`. */
  canEditMetadata?: boolean;
  /** Admins add, edit and delete radio stations. */
  isAdmin?: boolean;
  /** Plays an internet radio station (App decides where). */
  onPlayRadioStation?: (station: RadioStation) => void;
  /** Station playing now, for the Radio tab. */
  playingStationId?: string | null;
  /** Track playing now, for the artist page's Top 5 Songs. */
  playingTrackId?: string | null;
  /** Opens Favourites or Radio at the root (e.g. from Home). */
  openSpecialRequest?: { special: BrowseSpecial; token: number } | null;
  /** Opens the Albums list at the root (Home's Recent Albums "View all"). */
  openAlbumsRequest?: { token: number } | null;
}

/** The last "open the Albums list" request applied; kept across remounts so a request only applies once. */
let handledAlbumsRequestToken: number | null = null;

/** Browse View is part of this module's public API. */
export default function BrowseView({
  libraries,
  playTrack,
  playAlbumInVinylMode,
  addToQueue,
  openAlbumRequest,
  openArtistRequest,
  openGenreRequest,
  resetRequest,
  adaptiveAccentEnabled = true,
  forcedLibraryIds = null,
  hybridPreview = false,
  hideCompilationOnlyArtists = true,
  canEditMetadata = false,
  isAdmin = false,
  onPlayRadioStation,
  playingStationId = null,
  playingTrackId = null,
  openSpecialRequest = null,
  openAlbumsRequest = null,
}: Props) {
  const [tab, setTab]         = useState<BrowseTab>('artists');
  const [special, setSpecial] = useState<BrowseSpecial | null>(null);
  const [rootViewMode, setRootViewMode] = useState<RootViewMode>(() =>
    (safeLocalStorageGet('browse_root_view_mode') as RootViewMode) || 'grid'
  );
  const setPersistedRootViewMode = useCallback((mode: RootViewMode) => {
    safeLocalStorageSet('browse_root_view_mode', mode);
    setRootViewMode(mode);
  }, []);
  // The artist page's own tiles/table choice; tiles unless the table was picked.
  const [artistAlbumView, setArtistAlbumViewState] = useState<RootViewMode>(() =>
    safeLocalStorageGet(ARTIST_ALBUM_VIEW_KEY) === 'table' ? 'table' : 'grid'
  );
  const setArtistAlbumView = useCallback((mode: RootViewMode) => {
    safeLocalStorageSet(ARTIST_ALBUM_VIEW_KEY, mode);
    setArtistAlbumViewState(mode);
  }, []);
  // Artist consolidation multi-select (see wip/artist-consolidation-implementation-plan.md).
  const [artistSelectMode, setArtistSelectMode] = useState(false);
  const [selectedArtistIds, setSelectedArtistIds] = useState<Set<ClientEntityId>>(new Set());
  const [showMergeModal, setShowMergeModal] = useState(false);
  const toggleArtistSelected = useCallback((artist: Artist) => {
    setSelectedArtistIds((prev) => {
      const next = new Set(prev);
      if (next.has(artist.id)) next.delete(artist.id); else next.add(artist.id);
      return next;
    });
  }, []);
  const exitArtistSelectMode = useCallback(() => {
    setArtistSelectMode(false);
    setSelectedArtistIds(new Set());
  }, []);
  const [groupBy, setGroupBy] = useState<'artist' | 'album_artist'>('album_artist');
  const [drill, setDrill]     = useState<DrillState>({ level: 'root' });
  const [genreOptions, setGenreOptions] = useState<Genre[]>([]);
  const [selectedGenres, setSelectedGenres] = useState<string[]>([]);
  const [selectedLibraryIds, setSelectedLibraryIds] = useState<ClientEntityId[]>([]);
  const [genreFilterOpen, setGenreFilterOpen] = useState(false);
  const [libraryFilterOpen, setLibraryFilterOpen] = useState(false);
  const [refineOpen, setRefineOpen] = useState(false);
  const [sortMenuOpen, setSortMenuOpen] = useState(false);
  const [genreChipOpen, setGenreChipOpen] = useState(false);
  const genreFilterRef = useRef<HTMLDivElement | null>(null);
  const libraryFilterRef = useRef<HTMLDivElement | null>(null);
  const refinePanelRef = useRef<HTMLDivElement | null>(null);
  const sortMenuRef = useRef<HTMLDivElement | null>(null);
  const genreChipRef = useRef<HTMLDivElement | null>(null);
  const rootFetchTokenRef = useRef(0);
  // Filter key each tab's loaded root list was fetched under (cache-only tab counts).
  const rootLoadedKeyRef = useRef<Partial<Record<BrowseTab, string>>>({});
  const albumChangeCursorRef = useRef<number | null>(null);
  // Guards drill-down (artist/album) fetches the same way rootFetchTokenRef guards the
  // root lists: a slow background refresh must not overwrite a newer navigation's data.
  const drillFetchTokenRef = useRef(0);
  const releaseTypeResolvedArtistRef = useRef<Set<ClientEntityId>>(new Set());
  // Artist sort — persisted across sessions
  const [artistSortDir, _setArtistSortDir] = useState<'asc' | 'desc'>(() =>
    parseSortDir(safeLocalStorageGet('browse_artist_sort_dir'))
  );
  const setArtistSortDir = useCallback((d: 'asc' | 'desc') => {
    safeLocalStorageSet('browse_artist_sort_dir', d);
    _setArtistSortDir(d);
  }, []);

  // Album sort — persisted across sessions
  const [albumSortField, _setAlbumSortField] = useState<'title' | 'year' | 'rating'>(() =>
    (safeLocalStorageGet('browse_album_sort_field') as 'title' | 'year' | 'rating') || 'title'
  );
  const [albumSortDir, _setAlbumSortDir] = useState<'asc' | 'desc'>(() =>
    parseSortDir(safeLocalStorageGet('browse_album_sort_dir'))
  );
  const setAlbumSortField = useCallback((f: 'title' | 'year' | 'rating') => {
    safeLocalStorageSet('browse_album_sort_field', f);
    _setAlbumSortField(f);
  }, []);
  const setAlbumSortDir = useCallback((d: 'asc' | 'desc') => {
    safeLocalStorageSet('browse_album_sort_dir', d);
    _setAlbumSortDir(d);
  }, []);
  const [artists, setArtists] = useState<Artist[]>([]);
  const [allAlbums, setAllAlbums] = useState<Album[]>([]);
  const [artistAlbums, setArtistAlbums] = useState<Album[]>([]);
  // Versions of one album fold into one card (plan D2, decision E6).
  const [versionsMode, setVersionsModeState] = useState<VersionsMode>(readVersionsMode);
  const setVersionsMode = useCallback((mode: VersionsMode) => {
    writeVersionsMode(mode);
    setVersionsModeState(mode);
  }, []);
  const [versionIndex, setVersionIndex] = useState<VersionInfo[]>([]);
  const refreshVersionIndex = useCallback(() => {
    api.albumVersionsIndex().then(setVersionIndex).catch(() => {});
  }, []);
  useEffect(() => {
    if (versionsMode === 'group') refreshVersionIndex();
  }, [allAlbums, artistAlbums, versionsMode, refreshVersionIndex]);
  const groupedAllAlbums = useMemo(
    () => (versionsMode === 'group' ? groupAlbumVersions(allAlbums, versionIndex) : allAlbums),
    [allAlbums, versionIndex, versionsMode],
  );
  const groupedArtistAlbums = useMemo(
    () => (versionsMode === 'group' ? groupAlbumVersions(artistAlbums, versionIndex) : artistAlbums),
    [artistAlbums, versionIndex, versionsMode],
  );
  const [appearsOnAlbums, setAppearsOnAlbums] = useState<Album[]>([]);
  const [artistCredits, setArtistCredits] = useState<ArtistCredits | null>(null);
  const [albumTracks, setAlbumTracks]   = useState<Track[]>([]);
  const [sonicFingerprintOnly, setSonicFingerprintOnly] = useState(false);
  // Artists credited only as featured are hidden from the list by default (decision D3).
  const [includeFeatured, setIncludeFeatured] = useState<boolean>(() => {
    try { return localStorage.getItem(INCLUDE_FEATURED_KEY) === 'true'; } catch { return false; }
  });
  useEffect(() => {
    try { localStorage.setItem(INCLUDE_FEATURED_KEY, String(includeFeatured)); } catch { /* private mode */ }
  }, [includeFeatured]);
  const [artistRatingFilter, setArtistRatingFilter] = useState<RatingFilter>('all');
  const [albumRatingFilter, setAlbumRatingFilter] = useState<RatingFilter>('all');
  const [loading, setLoading] = useState(false);
  // Metadata refresh overrides — updated in-place without touching drill or re-fetching tracks
  const [currentAlbum, setCurrentAlbum] = useState<Album | null>(null);
  const [currentArtist, setCurrentArtist] = useState<Artist | null>(null);
  const [artistRadioLoading, setArtistRadioLoading] = useState(false);
  const [artistRadioNotice, setArtistRadioNotice] = useState<string | null>(null);
  const [infoAlert, setInfoAlert] = useState<string | null>(null);
  const isLibraryScopeForced = Boolean(forcedLibraryIds && forcedLibraryIds.length > 0);
  const forcedLibraryScopeKey = (forcedLibraryIds ?? []).join(',');
  const activeLibraryIds = useMemo(
    () => selectedLibraryIds.length ? selectedLibraryIds : undefined,
    [selectedLibraryIds],
  );

  // Sorted artist list (client-side, derived from artists)
  const filteredArtists = useMemo(
    () => filterArtistsByRating(artists, artistRatingFilter),
    [artists, artistRatingFilter],
  );
  const sortedArtists = useMemo(
    () => sortArtists(filteredArtists, artistSortDir),
    [filteredArtists, artistSortDir],
  );
  const selectedArtists = useMemo(
    () => sortedArtists.filter((a) => selectedArtistIds.has(a.id)),
    [sortedArtists, selectedArtistIds],
  );

  // Sorted album list (client-side, derived from allAlbums)
  const filteredAlbums = useMemo(
    () => filterAlbumsByRating(groupedAllAlbums, albumRatingFilter),
    [groupedAllAlbums, albumRatingFilter],
  );
  const filteredArtistAlbums = useMemo(
    () => filterAlbumsByRating(groupedArtistAlbums, albumRatingFilter),
    [groupedArtistAlbums, albumRatingFilter],
  );
  const filteredAppearsOnAlbums = useMemo(
    () => filterAlbumsByRating(appearsOnAlbums, albumRatingFilter),
    [appearsOnAlbums, albumRatingFilter],
  );
  const sortedAlbums = useMemo(
    () => sortAlbums(filteredAlbums, albumSortField, albumSortDir),
    [filteredAlbums, albumSortField, albumSortDir],
  );
  const sortedArtistAlbums = useMemo(
    () => sortAlbums(filteredArtistAlbums, albumSortField, albumSortDir),
    [filteredArtistAlbums, albumSortField, albumSortDir],
  );
  const sortedAppearsOnAlbums = useMemo(
    () => sortAlbums(filteredAppearsOnAlbums, albumSortField, albumSortDir),
    [filteredAppearsOnAlbums, albumSortField, albumSortDir],
  );
  const artistAlbumSections = useMemo(
    () => groupArtistDiscographyByReleaseType(sortedArtistAlbums),
    [sortedArtistAlbums],
  );

  useEffect(() => {
    api.genres().then(setGenreOptions).catch(() => setGenreOptions([]));
  }, []);

  useEffect(() => {
    if (!forcedLibraryIds || forcedLibraryIds.length === 0) {
      setSelectedLibraryIds([]);
      setLibraryFilterOpen(false);
      return;
    }
    setSelectedLibraryIds((prev) => {
      if (prev.length === forcedLibraryIds.length && prev.every((id, index) => id === forcedLibraryIds[index])) {
        return prev;
      }
      return [...forcedLibraryIds];
    });
    setLibraryFilterOpen(false);
  }, [forcedLibraryIds, forcedLibraryScopeKey]);

  // Load root-level data. `showLoading` is false for background refreshes (e.g. while a
  // library scan keeps adding artists/albums) so the list updates in place instead of
  // flashing skeletons and losing the user's scroll position.
  const loadRootData = useCallback((showLoading: boolean) => {
    if (drill.level !== 'root') return;
    const fetchToken = ++rootFetchTokenRef.current;
    const requestKey = buildRootListFilterKey(tab, {
      genres: selectedGenres,
      libraryIds: activeLibraryIds,
      sonicFingerprintOnly,
      groupBy,
      hideCompilationOnlyArtists,
      includeFeatured,
    });
    if (showLoading) setLoading(true);
    if (tab === 'artists') {
      api.artists({ genres: selectedGenres, library_ids: activeLibraryIds, sonic_fingerprint_only: sonicFingerprintOnly || undefined, hide_compilation_only: hideCompilationOnlyArtists, include_featured: includeFeatured || undefined })
        .then((rows) => {
          if (!shouldApplyBrowseRootFetchResult(fetchToken, rootFetchTokenRef.current)) return;
          rootLoadedKeyRef.current.artists = requestKey;
          setArtists(rows);
        })
        .catch(() => {})
        .finally(() => {
          if (!shouldApplyBrowseRootFetchResult(fetchToken, rootFetchTokenRef.current)) return;
          setLoading(false);
        });
    } else {
      return (async () => {
        let cursor: number | null = null;
        try {
          cursor = (await api.albumChangeCursor()).cursor;
        } catch {}
        try {
          const rows = await api.albums({ group_by: groupBy, genres: selectedGenres, library_ids: activeLibraryIds, sonic_fingerprint_only: sonicFingerprintOnly || undefined });
          if (!shouldApplyBrowseRootFetchResult(fetchToken, rootFetchTokenRef.current)) return;
          albumChangeCursorRef.current = cursor;
          rootLoadedKeyRef.current.albums = requestKey;
          setAllAlbums(rows);
        } catch {
          // Keep the last successful collection visible across transient failures.
        } finally {
          if (shouldApplyBrowseRootFetchResult(fetchToken, rootFetchTokenRef.current)) {
            setLoading(false);
          }
        }
      })();
    }
  }, [activeLibraryIds, drill.level, tab, groupBy, selectedGenres, sonicFingerprintOnly, hideCompilationOnlyArtists, includeFeatured]);

  const loadRootAlbumChanges = useCallback(async () => {
    if (drill.level !== 'root' || tab !== 'albums') return;
    const after = albumChangeCursorRef.current;
    if (after == null) {
      await loadRootData(false);
      return;
    }
    const fetchToken = rootFetchTokenRef.current;
    try {
      const through = (await api.albumChangeCursor()).cursor;
      if (through <= after) return;
      const rows = await api.albums({
        group_by: groupBy,
        genres: selectedGenres,
        library_ids: activeLibraryIds,
        sonic_fingerprint_only: sonicFingerprintOnly || undefined,
        after_album_rowid: after,
        through_album_rowid: through,
      });
      if (!shouldApplyBrowseRootFetchResult(fetchToken, rootFetchTokenRef.current)) return;
      albumChangeCursorRef.current = through;
      if (rows.length) {
        setAllAlbums((current) => mergeAlbumChanges(current, rows, groupBy));
      }
    } catch {
      // Do not advance the cursor after a failed delta; the next poll retries the same range.
    }
  }, [activeLibraryIds, drill.level, groupBy, loadRootData, selectedGenres, sonicFingerprintOnly, tab]);

  useEffect(() => {
    loadRootData(true);
  }, [loadRootData]);

  // Load artist's albums and "appears on" compilations when drilling into artist
  const loadArtistData = useCallback((showLoading: boolean) => {
    if (drill.level !== 'artist') return;
    const fetchToken = ++drillFetchTokenRef.current;
    if (showLoading) {
      setLoading(true);
      setAppearsOnAlbums([]);
    }
    const artistAlbumsPromise = activeLibraryIds
      ? api.artistAlbums(drill.artist.id, activeLibraryIds)
      : api.artistAlbums(drill.artist.id);
    const artistAppearsOnPromise = activeLibraryIds
      ? api.artistAppearsOn(drill.artist.id, activeLibraryIds)
      : api.artistAppearsOn(drill.artist.id);
    Promise.all([
      artistAlbumsPromise,
      artistAppearsOnPromise,
    ]).then(([albums, appearsOn]) => {
      if (fetchToken !== drillFetchTokenRef.current) return;
      setArtistAlbums(albums);
      setAppearsOnAlbums(appearsOn);
    }).catch(() => {}).finally(() => {
      if (fetchToken !== drillFetchTokenRef.current) return;
      setLoading(false);
    });
  }, [drill, activeLibraryIds]);

  useEffect(() => {
    loadArtistData(true);
  }, [loadArtistData]);

  // The artist's credits (header stats, Play, Credits section); loaded beside the albums, never blocking them.
  useEffect(() => {
    if (drill.level !== 'artist') { setArtistCredits(null); return; }
    let cancelled = false;
    setArtistCredits(null);
    api.artistCredits(drill.artist.id, activeLibraryIds ?? undefined)
      .then((credits) => { if (!cancelled) setArtistCredits(credits); })
      .catch(() => {});
    return () => { cancelled = true; };
  }, [drill, activeLibraryIds]);

  useEffect(() => {
    if (drill.level !== 'artist') return;
    const artistId = drill.artist.id;
    if (releaseTypeResolvedArtistRef.current.has(artistId)) return;
    if (typeof (api as any).resolveArtistReleaseTypes !== 'function') return;
    const hasResolvable = artistAlbums.some((album) => !album.metadata_locked && (!album.releaseType || album.releaseType === 'album'));
    if (!hasResolvable) return;
    releaseTypeResolvedArtistRef.current.add(artistId);
    api.resolveArtistReleaseTypes(artistId)
      .then((result) => {
        if (!result.updated) return;
        const refreshAlbums = activeLibraryIds
          ? api.artistAlbums(artistId, activeLibraryIds)
          : api.artistAlbums(artistId);
        refreshAlbums.then(setArtistAlbums).catch(() => {});
      })
      .catch(() => {});
  }, [drill, artistAlbums, activeLibraryIds]);

  // Helper: fetch tracks for an album, merging across split rows when in album_artist mode
  const fetchAlbumTracks = useCallback(async (album: Album, mode: 'artist' | 'album_artist') => {
    if (mode === 'album_artist') {
      return api.albumTracksByGroup(album.title, album.album_artist, activeLibraryIds ?? undefined, album.id);
    }
    return activeLibraryIds ? api.albumTracks(album.id, activeLibraryIds) : api.albumTracks(album.id);
  }, [activeLibraryIds]);

  // Load album tracks when drilling into album
  const loadAlbumTracks = useCallback((showLoading: boolean) => {
    if (drill.level !== 'album') return;
    const fetchToken = ++drillFetchTokenRef.current;
    if (showLoading) setLoading(true);
    // Use groupBy at the time of drilling — preserved in the closure via drill state
    const mode = drill.level === 'album' ? (drill as any)._groupBy ?? groupBy : groupBy;
    fetchAlbumTracks(drill.album, mode)
      .then((tracks) => {
        if (fetchToken !== drillFetchTokenRef.current) return;
        setAlbumTracks(tracks);
      })
      .catch(() => {})
      .finally(() => {
        if (fetchToken !== drillFetchTokenRef.current) return;
        setLoading(false);
      });
  }, [drill, fetchAlbumTracks, groupBy]);

  useEffect(() => {
    loadAlbumTracks(true);
  }, [loadAlbumTracks]);

  // Keep whichever level the user is looking at current while a library scan is running.
  useScanActivityRefresh(useCallback(({ scanActive, scanFinished }) => {
    if (drill.level === 'root' && tab === 'albums') {
      if (scanFinished) return loadRootData(false);
      if (scanActive) return loadRootAlbumChanges();
      return;
    }
    if (drill.level === 'root') loadRootData(false);
    else if (drill.level === 'artist') loadArtistData(false);
    else loadAlbumTracks(false);
  }, [drill.level, tab, loadRootData, loadRootAlbumChanges, loadArtistData, loadAlbumTracks]));

  const goRoot   = useCallback(() => { setCurrentArtist(null); setCurrentAlbum(null); setDrill({ level: 'root' }); }, []);
  useEffect(() => {
    if (!openSpecialRequest) return;
    goRoot();
    setSpecial(openSpecialRequest.special);
  }, [openSpecialRequest, goRoot]);
  const goArtist = useCallback((artist: Artist) => { setCurrentArtist(artist); setCurrentAlbum(null); setDrill({ level: 'artist', artist }); }, []);
  // A credited artist's link (track rows, Credits section).
  const openArtistLink = useCallback((link: ArtistLink) => {
    api.artist(link.id)
      .then(goArtist)
      .catch(() => goArtist({ id: link.id, name: link.name, track_count: 0, album_count: 0 }));
  }, [goArtist]);
  const goArtistByName = useCallback((artistName: string) => {
    const normalizedName = artistName.trim().toLowerCase();
    if (!normalizedName) return;
    const existingArtist = artists.find((artist) => artist.name.trim().toLowerCase() === normalizedName);
    if (existingArtist) {
      goArtist(existingArtist);
      return;
    }
    api.artists({ library_ids: activeLibraryIds })
      .then((allArtists) => {
        const matchedArtist = allArtists.find((artist) => artist.name.trim().toLowerCase() === normalizedName);
        if (matchedArtist) goArtist(matchedArtist);
      })
      .catch(() => {});
  }, [activeLibraryIds, artists, goArtist]);
  const goAlbum  = useCallback((album: Album, artist: Artist | null = null, mode?: 'artist' | 'album_artist') => {
    setCurrentArtist(null);
    setCurrentAlbum(album);
    const d: any = { level: 'album', album, artist, _groupBy: mode };
    setDrill(d);
  }, []);

  const playAlbum = useCallback(async (album: Album) => {
    const tracks = await fetchAlbumTracks(album, groupBy);
    if (tracks.length) {
      playTrack(tracks[0], tracks, { type: 'album', id: album.id });
    }
  }, [playTrack, fetchAlbumTracks, groupBy]);

  const queueAlbum = useCallback(async (album: Album) => {
    const tracks = await fetchAlbumTracks(album, groupBy);
    tracks.forEach(t => addToQueue(t));
  }, [addToQueue, fetchAlbumTracks, groupBy]);

  const updateAlbumRatingLocally = useCallback((target: Album, rating: number | null) => {
    setAllAlbums((prev) => applyAlbumRating(prev, target, rating));
    setArtistAlbums((prev) => applyAlbumRating(prev, target, rating));
    setAppearsOnAlbums((prev) => applyAlbumRating(prev, target, rating));
    setCurrentAlbum((prev) => (prev && matchesAlbumRatingTarget(prev, target) ? { ...prev, rating } : prev));
  }, []);

  const updateTrackRatingLocally = useCallback((trackId: ClientEntityId, rating: number | null) => {
    setAlbumTracks((prev) => applyTrackRating(prev, trackId, rating));
  }, []);

  const updateArtistRatingLocally = useCallback((artistId: ClientEntityId, rating: number | null) => {
    setArtists((prev) => applyArtistRating(prev, artistId, rating));
    setCurrentArtist((prev) => (prev && prev.id === artistId ? { ...prev, rating } : prev));
  }, []);

  const handleAlbumRatingChange = useCallback(async (target: Album, rating: number | null) => {
    const response = await api.setAlbumRating(target.id, rating);
    updateAlbumRatingLocally(target, response.rating);
  }, [updateAlbumRatingLocally]);

  const handleTrackRatingChange = useCallback(async (track: Track, rating: number | null) => {
    const response = await api.setTrackRating(track.id, rating);
    updateTrackRatingLocally(track.id, response.rating);
  }, [updateTrackRatingLocally]);

  const handleArtistRatingChange = useCallback(async (target: Artist, rating: number | null) => {
    const response = await api.setArtistRating(target.id, rating);
    updateArtistRatingLocally(target.id, response.rating);
  }, [updateArtistRatingLocally]);

  const toggleGenreFilterSelection = useCallback((genre: string) => {
    setSelectedGenres((prev) => toggleGenreSelection(prev, genre));
  }, []);

  const clearGenreFilter = useCallback(() => {
    setSelectedGenres([]);
  }, []);

  const toggleLibraryFilterSelection = useCallback((libraryId: ClientEntityId) => {
    if (isLibraryScopeForced) return;
    setSelectedLibraryIds((prev) => toggleLibrarySelection(prev, libraryId));
  }, [isLibraryScopeForced]);

  const clearLibraryFilter = useCallback(() => {
    if (isLibraryScopeForced) return;
    setSelectedLibraryIds([]);
  }, [isLibraryScopeForced]);

  const clearBrowseRefinements = useCallback(() => {
    setSelectedGenres([]);
    setGenreFilterOpen(false);
    setSonicFingerprintOnly(false);
    if (tab === 'artists') {
      setArtistRatingFilter('all');
      setArtistSortDir('asc');
      setIncludeFeatured(false);
    } else {
      setAlbumRatingFilter('all');
      setAlbumSortField('title');
      setAlbumSortDir('asc');
      setGroupBy('album_artist');
      setVersionsMode('group');
    }
    setPersistedRootViewMode('grid');
  }, [setAlbumSortDir, setAlbumSortField, setArtistSortDir, setPersistedRootViewMode, setVersionsMode, tab]);

  const rootScrollViewKey = `${tab}:${rootViewMode}`;
  const rootInitialScrollTop = ROOT_SCROLL_BY_VIEW[rootScrollViewKey] ?? 0;
  const rootInitialAnchorId = ROOT_ANCHOR_BY_VIEW[rootScrollViewKey];
  const handleRootScrollTopChange = useCallback((top: number) => {
    ROOT_SCROLL_BY_VIEW[rootScrollViewKey] = top;
  }, [rootScrollViewKey]);
  const handleRootAnchorChange = useCallback((id: ClientEntityId) => {
    ROOT_ANCHOR_BY_VIEW[rootScrollViewKey] = id;
  }, [rootScrollViewKey]);

  useEffect(() => {
    if (!genreFilterOpen && !libraryFilterOpen && !refineOpen && !sortMenuOpen && !genreChipOpen) return;
    const handleMouseDown = (event: MouseEvent) => {
      if (genreFilterRef.current && !genreFilterRef.current.contains(event.target as Node)) {
        setGenreFilterOpen(false);
      }
      if (libraryFilterRef.current && !libraryFilterRef.current.contains(event.target as Node)) {
        setLibraryFilterOpen(false);
      }
      if (refinePanelRef.current && !refinePanelRef.current.contains(event.target as Node)) {
        setRefineOpen(false);
      }
      if (sortMenuRef.current && !sortMenuRef.current.contains(event.target as Node)) {
        setSortMenuOpen(false);
      }
      if (genreChipRef.current && !genreChipRef.current.contains(event.target as Node)) {
        setGenreChipOpen(false);
      }
    };
    const handleEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setGenreFilterOpen(false);
        setLibraryFilterOpen(false);
        setRefineOpen(false);
        setSortMenuOpen(false);
        setGenreChipOpen(false);
      }
    };
    document.addEventListener('mousedown', handleMouseDown);
    document.addEventListener('keydown', handleEscape);
    return () => {
      document.removeEventListener('mousedown', handleMouseDown);
      document.removeEventListener('keydown', handleEscape);
    };
  }, [genreFilterOpen, libraryFilterOpen, refineOpen, sortMenuOpen, genreChipOpen]);

  const playArtistRadio = useCallback(async (artist: Artist, options: Partial<ArtistRadioOptions> = {}) => {
    setArtistRadioLoading(true);
    setArtistRadioNotice(null);
    try {
      const result = await api.artistRadio(artist.id, { limit: 120, ...options });
      if (!result.tracks.length) {
        setInfoAlert(`No radio tracks found for "${artist.name}".`);
        return;
      }
      setArtistRadioNotice(result.degraded);
      playTrack(result.tracks[0], result.tracks, { type: 'radio', id: artist.id });
    } catch (e: any) {
      setInfoAlert(e.message || 'Failed to build artist radio.');
    } finally {
      setArtistRadioLoading(false);
    }
  }, [playTrack]);

  // Artist page Play: every track the artist performs on (featured included), or only their own.
  const playCredited = useCallback(async (artist: Artist, scope: 'all' | 'main', shuffle: boolean) => {
    try {
      const tracks = await api.artistTracks(artist.id, scope, activeLibraryIds ?? undefined);
      if (!tracks.length) {
        setInfoAlert(`No tracks found for "${artist.name}".`);
        return;
      }
      const list = [...tracks];
      if (shuffle) {
        for (let i = list.length - 1; i > 0; i--) {
          const j = Math.floor(Math.random() * (i + 1));
          [list[i], list[j]] = [list[j], list[i]];
        }
      }
      playTrack(list[0], list);
    } catch (e: any) {
      setInfoAlert(e.message || 'Could not load the artist\'s tracks.');
    }
  }, [playTrack, activeLibraryIds]);

  // Allow external navigation (Home tiles / Search) to open an album directly.
  useEffect(() => {
    if (!openAlbumRequest) return;
    setTab('albums');
    setCurrentAlbum(openAlbumRequest.album);
    const d: any = {
      level: 'album',
      album: openAlbumRequest.album,
      artist: null,
      _groupBy: 'album_artist',
    };
    setDrill(d);
  }, [openAlbumRequest]);

  // Allow external navigation (Search) to open an artist directly.
  useEffect(() => {
    if (!openArtistRequest) return;
    setTab('artists');
    setCurrentArtist(openArtistRequest.artist);
    setDrill({ level: 'artist', artist: openArtistRequest.artist });
  }, [openArtistRequest]);

  // Allow external navigation (Home genres) to open browse with a selected genre filter.
  useEffect(() => {
    if (!openGenreRequest) return;
    const nextSelection = toSingleGenreSelection(openGenreRequest.genre);
    if (!nextSelection.length) return;
    setTab('artists');
    setDrill({ level: 'root' });
    setSelectedGenres(nextSelection);
    setGenreFilterOpen(false);
    setLibraryFilterOpen(false);
  }, [openGenreRequest]);

  // Allow external navigation (sidebar "Browse Music" / library click while drilled in) to reset to root.
  // Seeded with the mount-time value so a stale token left over from an earlier sidebar
  // click doesn't fire on remount and clobber an openAlbumRequest/openArtistRequest that
  // is navigating to a specific album/artist in this same mount.
  const seenResetRequestRef = useRef(resetRequest);
  useEffect(() => {
    if (resetRequest == null) return;
    if (seenResetRequestRef.current === resetRequest) return;
    seenResetRequestRef.current = resetRequest;
    goRoot();
    clearBrowseRefinements();
  }, [resetRequest, goRoot, clearBrowseRefinements]);

  // Home's Recent Albums "View all": the Albums list at the root, once per request (Browse remounts on every visit).
  useEffect(() => {
    if (!openAlbumsRequest || handledAlbumsRequestToken === openAlbumsRequest.token) return;
    handledAlbumsRequestToken = openAlbumsRequest.token;
    setSpecial(null);
    goRoot();
    clearBrowseRefinements();
    setTab('albums');
  }, [openAlbumsRequest, goRoot, clearBrowseRefinements]);

  // Build breadcrumb
  const breadcrumb = (() => {
    const crumbs: { label: string; onClick: () => void }[] = [
      { label: 'Browse', onClick: goRoot },
    ];
    if (drill.level === 'artist') {
      crumbs.push({ label: drill.artist.name, onClick: () => {} });
    }
    if (drill.level === 'album') {
      if (drill.artist) {
        crumbs.push({ label: drill.artist.name, onClick: () => goArtist(drill.artist!) });
      }
      crumbs.push({ label: drill.album.title, onClick: () => {} });
    }
    return crumbs;
  })();

  const selectedGenreSet = useMemo(
    () => new Set(selectedGenres.map((value) => value.toLowerCase())),
    [selectedGenres],
  );
  const genreSummary = selectedGenres.length === 0
    ? 'All'
    : `${selectedGenres.length} selected`;
  const selectedLibrarySet = useMemo(
    () => new Set(selectedLibraryIds),
    [selectedLibraryIds],
  );
  const musicLibraries = libraries;
  const forcedLibraryLabel = isLibraryScopeForced && selectedLibraryIds.length === 1
    ? libraries.find((library) => library.id === selectedLibraryIds[0])?.name ?? 'Scoped'
    : null;
  const librarySummary = forcedLibraryLabel
    ? forcedLibraryLabel
    : selectedLibraryIds.length === 0
      ? 'All'
      : `${selectedLibraryIds.length} selected`;

  // Shared by the Refine dialog (every genre) and the genre chip popover (selected only).
  const renderGenreChecklist = (items: { genre: string; track_count?: number }[]) => items.map((genreItem) => (
    <label key={genreItem.genre} style={L.genreOptionRow}>
      <input
        type="checkbox"
        checked={selectedGenreSet.has(genreItem.genre.toLowerCase())}
        onChange={() => toggleGenreFilterSelection(genreItem.genre)}
      />
      <span style={L.genreOptionName}>{genreItem.genre}</span>
      {genreItem.track_count != null && <span style={L.genreOptionCount}>{genreItem.track_count}</span>}
    </label>
  ));

  const genreFilterControl = (
    <div ref={genreFilterRef} style={{ ...L.toggleWrap, ...L.genreWrap }} title="Filter by genre">
      <span style={L.toggleLabel}>Genre</span>
      <button
        style={L.genreTriggerBtn}
        onClick={() => setGenreFilterOpen((open) => !open)}
        aria-label="Genre filter menu"
        aria-haspopup="menu"
        aria-expanded={genreFilterOpen}
      >
        <span style={L.genreTriggerText}>{genreSummary}</span>
        <span style={{ display: 'flex', alignItems: 'center', opacity: 0.7 }}><ChevronDown /></span>
      </button>
      {genreFilterOpen && (
        <div style={L.genrePopover} role="menu" aria-label="Genre filter options">
          <div style={L.genrePopoverHead}>
            <span style={L.genrePopoverTitle}>Select genres</span>
            {selectedGenres.length > 0 && (
              <button style={L.clearIconBtn} onClick={clearGenreFilter} title="Clear genre selection" aria-label="Clear genre selection">
                <XIcon />
              </button>
            )}
          </div>
          <div style={L.genrePopoverList}>
            {genreOptions.length === 0 && (
              <div style={L.genreEmpty}>No genres available.</div>
            )}
            {renderGenreChecklist(genreOptions)}
          </div>
        </div>
      )}
    </div>
  );

  const libraryFilterControl = (
    <div ref={libraryFilterRef} style={{ ...L.toggleWrap, ...L.genreWrap }} title="Filter by library">
      <span style={L.toggleLabel}>Library</span>
      <button
        style={{ ...L.genreTriggerBtn, ...(isLibraryScopeForced ? L.genreTriggerBtnDisabled : {}) }}
        onClick={() => {
          if (isLibraryScopeForced) return;
          setLibraryFilterOpen((open) => !open);
        }}
        aria-label={isLibraryScopeForced ? 'Library filter locked to sidebar selection' : 'Library filter menu'}
        aria-haspopup="menu"
        aria-expanded={isLibraryScopeForced ? false : libraryFilterOpen}
        disabled={isLibraryScopeForced}
      >
        <span style={L.genreTriggerText}>{librarySummary}</span>
        <span style={{ display: 'flex', alignItems: 'center', opacity: 0.7 }}><ChevronDown /></span>
      </button>
      {isLibraryScopeForced && forcedLibraryLabel && (
        <div style={L.libraryScopeHint}>Sidebar scoped</div>
      )}
      {libraryFilterOpen && !isLibraryScopeForced && (
        <div style={L.genrePopover} role="menu" aria-label="Library filter options">
          <div style={L.genrePopoverHead}>
            <span style={L.genrePopoverTitle}>Select libraries</span>
            {selectedLibraryIds.length > 0 && (
              <button style={L.clearIconBtn} onClick={clearLibraryFilter} title="Clear library selection" aria-label="Clear library selection">
                <XIcon />
              </button>
            )}
          </div>
          <div style={L.genrePopoverList}>
            {musicLibraries.length === 0 && (
              <div style={L.genreEmpty}>No libraries available.</div>
            )}
            {musicLibraries.map((library) => (
              <label key={library.id} style={L.genreOptionRow}>
                <input
                  type="checkbox"
                  checked={selectedLibrarySet.has(library.id)}
                  onChange={() => toggleLibraryFilterSelection(library.id)}
                />
                <span style={L.genreOptionName}>{library.name}</span>
              </label>
            ))}
          </div>
        </div>
      )}
    </div>
  );

  const albumSortControl = (
    <div style={L.toggleWrap} title="Sort albums — click active button to flip direction">
      <span style={L.toggleLabel}>Sort</span>
      <div style={L.togglePill}>
        <button
          style={{ ...L.toggleOpt, ...(albumSortField === 'title' ? L.toggleOptActive : {}) }}
          onClick={() => {
            if (albumSortField === 'title') setAlbumSortDir(albumSortDir === 'asc' ? 'desc' : 'asc');
            else setAlbumSortField('title');
          }}
        >
          Name{albumSortField === 'title' ? (albumSortDir === 'asc' ? ' ↑' : ' ↓') : ''}
        </button>
        <button
          style={{ ...L.toggleOpt, ...(albumSortField === 'year' ? L.toggleOptActive : {}) }}
          onClick={() => {
            if (albumSortField === 'year') setAlbumSortDir(albumSortDir === 'asc' ? 'desc' : 'asc');
            else setAlbumSortField('year');
          }}
        >
          Year{albumSortField === 'year' ? (albumSortDir === 'asc' ? ' ↑' : ' ↓') : ''}
        </button>
        <button
          style={{ ...L.toggleOpt, ...(albumSortField === 'rating' ? L.toggleOptActive : {}) }}
          onClick={() => {
            if (albumSortField === 'rating') setAlbumSortDir(albumSortDir === 'asc' ? 'desc' : 'asc');
            else setAlbumSortField('rating');
          }}
        >
          Rating{albumSortField === 'rating' ? (albumSortDir === 'asc' ? ' ↑' : ' ↓') : ''}
        </button>
      </div>
    </div>
  );

  const artistAlbumViewControl = (
    <div style={{ ...L.toggleWrap, marginLeft: 'auto' }}>
      <div style={L.togglePill}>
        {([['grid', 'Grid view'], ['table', 'Table view']] as Array<[RootViewMode, string]>).map(([mode, label]) => (
          <button
            key={mode}
            type="button"
            style={{ ...L.toggleOpt, display: 'flex', padding: '6px 11px', ...(artistAlbumView === mode ? L.toggleOptActive : {}) }}
            onClick={() => setArtistAlbumView(mode)}
            title={label}
            aria-label={label}
            aria-pressed={artistAlbumView === mode}
          >
            {mode === 'grid' ? <GridViewIcon /> : <TableViewIcon />}
          </button>
        ))}
      </div>
    </div>
  );

  const albumRatingFilterControl = (
    <div style={L.toggleWrap} title="Filter albums by rating">
      <span style={L.toggleLabel}>Rating</span>
      <div style={L.togglePill}>
        {RATING_FILTER_OPTIONS.map(([value, label]) => (
          <button
            key={value}
            style={{ ...L.toggleOpt, ...(albumRatingFilter === value ? L.toggleOptActive : {}) }}
            onClick={() => setAlbumRatingFilter(value)}
          >
            {label}
          </button>
        ))}
      </div>
    </div>
  );

  const artistRatingFilterControl = (
    <div style={L.toggleWrap} title="Filter artists by rating">
      <span style={L.toggleLabel}>Rating</span>
      <div style={L.togglePill}>
        {RATING_FILTER_OPTIONS.map(([value, label]) => (
          <button
            key={value}
            style={{ ...L.toggleOpt, ...(artistRatingFilter === value ? L.toggleOptActive : {}) }}
            onClick={() => setArtistRatingFilter(value)}
          >
            {label}
          </button>
        ))}
      </div>
    </div>
  );

  const featuredArtistsControl = (
    <div style={L.toggleWrap} title="Artists credited only as featured on other artists' tracks">
      <span style={{ ...L.toggleLabel, display: 'inline-flex', alignItems: 'center', gap: 5 }}>
        <CreditRoleIcon role="featured" size={13} />Featured
      </span>
      <div style={L.togglePill}>
        {([[false, 'Hide'], [true, 'Show']] as const).map(([value, label]) => (
          <button
            key={label}
            style={{ ...L.toggleOpt, ...(includeFeatured === value ? L.toggleOptActive : {}) }}
            onClick={() => setIncludeFeatured(value)}
            aria-pressed={includeFeatured === value}
          >
            {label}
          </button>
        ))}
      </div>
    </div>
  );

  const libraryRefineActive = !isLibraryScopeForced && selectedLibraryIds.length > 0;
  const artistRefineActive = includeFeatured
    || artistRatingFilter !== 'all'
    || artistSortDir !== 'asc'
    || selectedGenres.length > 0
    || libraryRefineActive;
  const albumRefineActive = albumRatingFilter !== 'all'
    || albumSortField !== 'title'
    || albumSortDir !== 'asc'
    || selectedGenres.length > 0
    || libraryRefineActive
    || groupBy !== 'album_artist';
  const refineActive = tab === 'artists' ? artistRefineActive : albumRefineActive;
  const artistSortDefault = artistSortDir === 'asc';
  const albumSortDefault = albumSortField === 'title' && albumSortDir === 'asc';
  const sortIsDefault = tab === 'artists' ? artistSortDefault : albumSortDefault;
  const filterChipModels = buildBrowseFilterChips({
    tab,
    selectedGenres,
    libraryNames: libraryRefineActive
      ? selectedLibraryIds.map((id) => libraries.find((library) => library.id === id)?.name ?? String(id))
      : [],
    ratingFilter: tab === 'artists' ? artistRatingFilter : albumRatingFilter,
    groupBy,
    versionsMode,
  });
  const openRefine = () => {
    setGenreChipOpen(false);
    setSortMenuOpen(false);
    setRefineOpen(true);
  };
  const filterChips: FilterChipView[] = filterChipModels.map((chip) => {
    switch (chip.key) {
      case 'library':
        return { ...chip, onOpen: openRefine, onClear: clearLibraryFilter };
      case 'genre':
        return {
          ...chip,
          open: genreChipOpen,
          anchorRef: genreChipRef,
          onOpen: () => {
            setRefineOpen(false);
            setSortMenuOpen(false);
            setGenreChipOpen((open) => !open);
          },
          onClear: () => {
            setGenreChipOpen(false);
            clearGenreFilter();
          },
          popover: (
            <div style={L.cmdGenrePopover} role="dialog" aria-label="Selected genres">
              <div style={L.cmdGenrePopoverHead}>
                <TagIcon />
                <span>Genres</span>
                <span style={L.cmdGenrePopoverCount}>{selectedGenres.length} selected</span>
              </div>
              <div style={L.genrePopoverList}>
                {renderGenreChecklist(selectedGenres.map((genre) => ({
                  genre,
                  track_count: genreOptions.find((option) => option.genre.toLowerCase() === genre.toLowerCase())?.track_count,
                })))}
              </div>
              <div style={L.cmdGenrePopoverFoot}>
                <button type="button" style={L.cmdTextBtn} onClick={() => { setGenreChipOpen(false); clearGenreFilter(); }}>
                  Clear genres
                </button>
                <button type="button" style={{ ...L.cmdTextBtn, color: 'var(--accent)' }} onClick={openRefine}>
                  <FilterIcon />
                  All filters
                </button>
              </div>
            </div>
          ),
        };
      case 'rating':
        return {
          ...chip,
          onOpen: openRefine,
          onClear: () => (tab === 'artists' ? setArtistRatingFilter('all') : setAlbumRatingFilter('all')),
        };
      case 'groupBy':
        return { ...chip, onOpen: openRefine, onClear: () => setGroupBy('album_artist') };
      case 'versions':
        return { ...chip, onOpen: openRefine, onClear: () => setVersionsMode('group') };
    }
  });
  // Badge count on the Filters icon: everything the Refine dialog controls.
  // Sonic Fingerprint and View have their own buttons, so they are not counted.
  const refineBadgeCount = filterChipModels.length + (sortIsDefault ? 0 : 1);

  const sortLabel = tab === 'artists'
    ? `Name ${artistSortDir === 'asc' ? '↑' : '↓'}`
    : getAlbumSortLabel(albumSortField, albumSortDir);
  const sortChip = (
    <div ref={sortMenuRef} style={L.cmdChipWrap}>
      <button
        type="button"
        style={{ ...L.cmdChip, ...L.cmdChipMain, ...(sortIsDefault ? L.cmdChipGhost : {}), ...(sortMenuOpen ? L.cmdChipOpen : {}) }}
        onClick={() => {
          if (tab === 'artists') {
            setArtistSortDir(artistSortDir === 'asc' ? 'desc' : 'asc');
            return;
          }
          setRefineOpen(false);
          setGenreChipOpen(false);
          setSortMenuOpen((open) => !open);
        }}
        title={tab === 'artists' ? 'Sort artists by name - click to flip direction' : 'Sort albums'}
        aria-label={`Sort: ${sortLabel}`}
        aria-haspopup={tab === 'albums' ? 'dialog' : undefined}
        aria-expanded={tab === 'albums' ? sortMenuOpen : undefined}
      >
        <SortIcon />
        <span style={L.cmdChipLabel}>{sortLabel}</span>
      </button>
      {tab === 'albums' && sortMenuOpen && (
        <div style={L.cmdSortPopover} role="dialog" aria-label="Sort albums">
          {albumSortControl}
        </div>
      )}
    </div>
  );

  // Tab counts are cache-only (plan §5.4): a number shows only while that tab's
  // loaded list was fetched under the current filters; never a stale count.
  const tabCount = (target: BrowseTab): number | null => {
    const key = buildRootListFilterKey(target, {
      genres: selectedGenres,
      libraryIds: activeLibraryIds,
      sonicFingerprintOnly,
      groupBy,
      hideCompilationOnlyArtists,
      includeFeatured,
    });
    if (rootLoadedKeyRef.current[target] !== key) return null;
    return target === 'artists' ? sortedArtists.length : sortedAlbums.length;
  };

  const refineControl = (
    <div ref={refinePanelRef} style={{ ...L.toggleWrap, ...L.refineWrap }} title="Browse refinements">
      <button
        style={{
          ...L.compactButton,
          ...L.iconOnlyButton,
          position: 'relative',
          ...(refineActive || refineOpen ? L.compactButtonActive : {}),
        }}
        onClick={() => setRefineOpen((open) => !open)}
        title={refineBadgeCount > 0 ? `Filters — ${refineBadgeCount} active` : 'Filters'}
        aria-label="Browse refine options"
        aria-haspopup="dialog"
        aria-expanded={refineOpen}
      >
        <FilterIcon />
        {refineBadgeCount > 0 && <span style={L.refineBadge}>{refineBadgeCount}</span>}
      </button>
      {refineOpen && (
        <div style={L.refinePopover} role="dialog" aria-label="Browse refine options">
          <div style={L.refinePopoverHead}>
            <div>
              <div style={L.refinePopoverTitle}>Refine {tab === 'artists' ? 'Artists' : 'Albums'}</div>
              <div style={L.refinePopoverMeta}>Advanced browse controls live here instead of staying pinned in the header.</div>
            </div>
            <button style={L.clearFilterBtn} onClick={clearBrowseRefinements}>
              Reset
            </button>
          </div>
          <div style={L.refinePopoverBody}>
            {tab === 'albums' && (
              <div style={L.refineSection}>
                <div style={L.refineSectionTitle}>Layout</div>
                <div style={L.refineSectionBody}>
                  <div style={{ ...L.toggleWrap, padding: 0 }} title="Choose how albums are grouped">
                    <span style={L.toggleLabel}>Group by</span>
                    <div style={L.togglePill}>
                      <button
                        style={{ ...L.toggleOpt, ...(groupBy === 'artist' ? L.toggleOptActive : {}) }}
                        onClick={() => setGroupBy('artist')}
                      >
                        Artist
                      </button>
                      <button
                        style={{ ...L.toggleOpt, ...(groupBy === 'album_artist' ? L.toggleOptActive : {}) }}
                        onClick={() => setGroupBy('album_artist')}
                      >
                        Album Artist
                      </button>
                    </div>
                  </div>
                  <div style={{ ...L.toggleWrap, padding: 0 }} title="Versions of one album as one card, or each as its own">
                    <span style={{ ...L.toggleLabel, display: 'inline-flex', alignItems: 'center', gap: 6 }}>
                      <LayersIcon size={13} />Versions
                    </span>
                    <div style={L.togglePill}>
                      <button
                        style={{ ...L.toggleOpt, ...(versionsMode === 'group' ? L.toggleOptActive : {}) }}
                        onClick={() => setVersionsMode('group')}
                      >
                        Group
                      </button>
                      <button
                        style={{ ...L.toggleOpt, ...(versionsMode === 'all' ? L.toggleOptActive : {}) }}
                        onClick={() => setVersionsMode('all')}
                      >
                        Show all
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            )}
            <div style={L.refineSection}>
              <div style={L.refineSectionTitle}>Sorting</div>
              <div style={L.refineSectionBody}>
                {tab === 'artists' ? (
                  <div style={{ ...L.toggleWrap, padding: 0 }} title="Sort artists by name - click to flip direction">
                    <span style={L.toggleLabel}>Sort</span>
                    <div style={L.togglePill}>
                      <button
                        style={{ ...L.toggleOpt, ...L.toggleOptActive }}
                        onClick={() => setArtistSortDir(artistSortDir === 'asc' ? 'desc' : 'asc')}
                      >
                        Name{artistSortDir === 'asc' ? ' ↑' : ' ↓'}
                      </button>
                    </div>
                  </div>
                ) : albumSortControl}
              </div>
            </div>
            <div style={L.refineSection}>
              <div style={L.refineSectionTitle}>Filters</div>
              <div style={L.refineSectionBody}>
                {tab === 'artists' ? artistRatingFilterControl : albumRatingFilterControl}
                {tab === 'artists' && featuredArtistsControl}
                {genreFilterControl}
                {libraryFilterControl}
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );

  return (
    <div
      data-hybrid-preview-surface={hybridPreview ? 'browse' : undefined}
      style={{
        flex: 1,
        display: 'flex',
        flexDirection: 'column',
        minHeight: 0,
        ...(hybridPreview ? hybridBrowseStyles.root : {}),
        ...(hybridPreview ? {
          '--browse-card-background': 'transparent',
          '--browse-card-border-color': 'transparent',
          '--browse-card-radius': '14px',
          '--browse-art-border-color': 'transparent',
          '--browse-art-radius': '14px',
          '--browse-art-shadow': 'var(--shadow-subtle)',
          '--browse-art-hover-outline': HYBRID_ARTWORK_HOVER.outline,
          '--browse-art-hover-filter': HYBRID_ARTWORK_HOVER.filter,
          '--browse-row-border': 'none',
          '--browse-row-radius': '10px',
          '--browse-row-margin': '2px 12px',
        } as React.CSSProperties : {}),
      }}
    >
      {/* Command bar — tabs, sort, filter chips, library totals, actions (root only) */}
      {drill.level === 'root' && (
        <>
          <CommandBar
            watermark="Browse"
            style={hybridPreview ? hybridBrowseStyles.toolbar : undefined}
            actions={special ? undefined : (
              <>
                <button
                  style={{
                    ...L.compactButton,
                    ...L.iconOnlyButton,
                    fontSize: 16,
                    ...(sonicFingerprintOnly ? {
                      ...L.compactButtonActive,
                      color: 'var(--accent)',
                      borderColor: 'color-mix(in srgb, var(--accent) 50%, var(--border))',
                    } : {}),
                  }}
                  onClick={() => setSonicFingerprintOnly(v => !v)}
                  title="Show only artists/albums with Sonic Fingerprint (AI stem analysis)"
                  aria-label="Filter by Sonic Fingerprint"
                  aria-pressed={sonicFingerprintOnly}
                >
                  ✦
                </button>
                {tab === 'artists' && canEditMetadata && (
                  <button
                    style={{
                      ...L.compactButton,
                      ...L.iconOnlyButton,
                      position: 'relative',
                      ...(artistSelectMode ? {
                        ...L.compactButtonActive,
                        color: 'var(--accent)',
                        borderColor: 'color-mix(in srgb, var(--accent) 50%, var(--border))',
                      } : {}),
                    }}
                    onClick={() => (artistSelectMode ? exitArtistSelectMode() : setArtistSelectMode(true))}
                    title={artistSelectMode ? `Select artists to merge — ${selectedArtistIds.size} selected` : 'Select artists to merge duplicate entries'}
                    aria-label="Select artists to merge"
                    aria-pressed={artistSelectMode}
                  >
                    <SelectModeIcon />
                    {artistSelectMode && selectedArtistIds.size > 0 && (
                      <span style={L.refineBadge}>{selectedArtistIds.size}</span>
                    )}
                  </button>
                )}
                <span style={L.toolbarDivider} />
                <button
                  style={{
                    ...L.compactButton,
                    ...L.iconOnlyButton,
                    ...(rootViewMode === 'table' ? L.compactButtonActive : {}),
                  }}
                  onClick={() => setPersistedRootViewMode(rootViewMode === 'grid' ? 'table' : 'grid')}
                  title={rootViewMode === 'grid' ? 'Table view' : 'Grid view'}
                  aria-label={rootViewMode === 'grid' ? 'Switch to table view' : 'Switch to grid view'}
                  aria-pressed={rootViewMode === 'table'}
                >
                  {rootViewMode === 'grid' ? <GridViewIcon /> : <TableViewIcon />}
                </button>
                {refineControl}
              </>
            )}
          >
            <div style={L.cmdSeg} role="group" aria-label="Browse by">
              {(['artists', 'albums'] as BrowseTab[]).map((t) => {
                const label = t === 'artists' ? 'Artists' : 'Albums';
                const count = tabCount(t);
                const active = special === null && tab === t;
                return (
                  <button
                    key={t}
                    type="button"
                    style={{ ...L.cmdSegBtn, ...(active ? L.cmdSegBtnActive : {}) }}
                    onClick={() => { setSpecial(null); setTab(t); }}
                    aria-pressed={active}
                    aria-label={label}
                    title={count != null ? `${count.toLocaleString()} ${label.toLowerCase()}` : label}
                  >
                    {t === 'artists' ? <ArtistIcon size={15} /> : <AlbumIcon />}
                    {label}
                    {count != null && (
                      <span style={{ ...L.cmdSegCount, ...(active ? L.cmdSegCountActive : {}) }}>{count.toLocaleString()}</span>
                    )}
                  </button>
                );
              })}
              {([['favourites', 'Favourites'], ['radio', 'Radio']] as Array<[BrowseSpecial, string]>).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  style={{ ...L.cmdSegBtn, ...(special === id ? L.cmdSegBtnActive : {}) }}
                  onClick={() => setSpecial(id)}
                  aria-pressed={special === id}
                  aria-label={label}
                  title={label}
                >
                  {id === 'favourites' ? <HeartIcon size={15} /> : <RadioIcon size={15} />}
                  {label}
                </button>
              ))}
            </div>
            {!special && sortChip}
            {!special && <FilterChipZone chips={filterChips} onClearAll={clearBrowseRefinements} onOpenMore={openRefine} />}
          </CommandBar>
          {!special && tab === 'artists' && artistSelectMode && (
            <div style={L.artistSelectBar}>
              <div style={L.artistSelectBarText}>
                <span style={{ fontWeight: 700 }}>{selectedArtistIds.size} artist{selectedArtistIds.size === 1 ? '' : 's'} selected</span>
                <span style={{ color: 'var(--text-muted)' }}> — select 2 or more to merge them into one</span>
              </div>
              <div style={{ display: 'flex', gap: 10 }}>
                <button style={L.artistSelectBarClear} onClick={exitArtistSelectMode} title="Exit select mode" aria-label="Exit select mode">
                  <XIcon />
                </button>
                <button
                  style={{ ...L.artistSelectBarMerge, ...(selectedArtistIds.size < 2 ? L.artistSelectBarMergeDisabled : {}) }}
                  disabled={selectedArtistIds.size < 2}
                  onClick={() => setShowMergeModal(true)}
                >
                  Merge {selectedArtistIds.size || ''} Artists
                </button>
              </div>
            </div>
          )}
        </>
      )}
      {/* Breadcrumb — visible when drilled in */}
      {drill.level !== 'root' && (
        <CommandBar watermark="Browse" style={hybridPreview ? hybridBrowseStyles.toolbar : undefined}>
          <Breadcrumb items={breadcrumb} />
        </CommandBar>
      )}

      {/* Content */}
      {drill.level === 'root' && special === 'favourites' && (
        <FavouritesView
          playTrack={playTrack}
          addToQueue={addToQueue}
          onOpenAlbum={(album) => goAlbum(album, null, 'album_artist')}
          onOpenArtist={goArtist}
          onPlayAlbum={(album) => { void playAlbum(album); }}
          onPlayArtist={(artist) => { void playArtistRadio(artist); }}
        />
      )}
      {drill.level === 'root' && special === 'radio' && (
        <RadioStationsView
          isAdmin={isAdmin}
          onPlayStation={(station) => onPlayRadioStation?.(station)}
          playingStationId={playingStationId}
        />
      )}
      {drill.level === 'root' && !special && tab === 'artists' && (
        rootViewMode === 'table'
          ? <ArtistList artists={sortedArtists} loading={loading} onSelect={goArtist} onPlay={playArtistRadio} alphabeticalJump={artistSortDir === 'asc' && artistRatingFilter === 'all'} sortDir={artistSortDir} initialScrollTop={rootInitialScrollTop} onScrollTopChange={handleRootScrollTopChange} selectMode={artistSelectMode} selectedIds={selectedArtistIds} onToggleSelect={toggleArtistSelected} />
          : <ArtistGrid artists={sortedArtists} loading={loading} onSelect={goArtist} onPlay={playArtistRadio} alphabeticalJump={artistSortDir === 'asc' && artistRatingFilter === 'all'} sortDir={artistSortDir} initialScrollTop={rootInitialScrollTop} initialAnchorId={rootInitialAnchorId} onScrollTopChange={handleRootScrollTopChange} onAnchorChange={handleRootAnchorChange} hybridPreview={hybridPreview} selectMode={artistSelectMode} selectedIds={selectedArtistIds} onToggleSelect={toggleArtistSelected} />
      )}
      {drill.level === 'root' && !special && tab === 'albums' && (
        rootViewMode === 'table'
          ? (
            <AlbumList
              albums={sortedAlbums} loading={loading} showArtist
              groupBy={groupBy}
              alphabeticalJump={albumSortField === 'title' && albumSortDir === 'asc' && albumRatingFilter === 'all'}
              initialScrollTop={rootInitialScrollTop}
              initialAnchorId={rootInitialAnchorId}
              onScrollTopChange={handleRootScrollTopChange}
              onAnchorChange={handleRootAnchorChange}
              onSelect={a => goAlbum(a, null, groupBy)}
              onPlay={playAlbum}
              onQueue={queueAlbum}
            />
          )
          : (
            <AlbumGrid
              albums={sortedAlbums}
              loading={loading}
              onPlay={playAlbum}
              onQueue={queueAlbum}
              onArtistSelect={(artistName) => goArtistByName(artistName)}
              showArtist
              groupBy={groupBy}
              alphabeticalJump={albumSortField === 'title' && albumSortDir === 'asc' && albumRatingFilter === 'all'}
              initialScrollTop={rootInitialScrollTop}
              initialAnchorId={rootInitialAnchorId}
              onScrollTopChange={handleRootScrollTopChange}
              onAnchorChange={handleRootAnchorChange}
              onSelect={a => goAlbum(a, null, groupBy)}
              hybridPreview={hybridPreview}
            />
          )
      )}
      {drill.level === 'artist' && (
        <div style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
          <div style={L.artistDetailScroll}>
            <ArtistHeader
              artist={currentArtist ?? drill.artist}
              onPlayRadio={(options) => playArtistRadio(drill.artist, options)}
              radioLoading={artistRadioLoading}
              radioNotice={artistRadioNotice}
              onRateArtist={(rating) => handleArtistRatingChange(currentArtist ?? drill.artist, rating)}
              onRefreshed={() => {
                api.artist(drill.artist.id).then(setCurrentArtist).catch(() => {});
              }}
              adaptiveAccentEnabled={adaptiveAccentEnabled}
              canEditMetadata={canEditMetadata}
              credits={artistCredits}
              onPlayCredited={(scope, shuffle) => { void playCredited(currentArtist ?? drill.artist, scope, shuffle); }}
            />
            <ArtistTopSongs
              artistId={drill.artist.id}
              onPlay={playTrack}
              playingTrackId={playingTrackId}
            />
            <div style={{ display: 'flex', alignItems: 'center', gap: 6, flexWrap: 'wrap', marginBottom: 12 }}>
              {albumSortControl}
              {albumRatingFilterControl}
              {artistAlbumViewControl}
            </div>
            {([
              ['Albums', artistAlbumSections.album],
              ['Singles & EPs', artistAlbumSections.single],
              ['Compilations', artistAlbumSections.compilation],
            ] as Array<[string, Album[]]>).map(([title, albums]) => (
              <ArtistAlbumSection
                key={title}
                title={title}
                view={artistAlbumView}
                albums={albums}
                loading={loading && title === 'Albums'}
                groupBy="artist"
                hybridPreview={hybridPreview}
                onSelect={a => goAlbum(a, drill.artist, 'artist')}
                onPlay={playAlbum}
                onQueue={queueAlbum}
              />
            ))}
            <ArtistAlbumSection
              title="Appears On"
              view={artistAlbumView}
              albums={sortedAppearsOnAlbums}
              showArtist
              groupBy="album_artist"
              hybridPreview={hybridPreview}
              onSelect={a => goAlbum(a, drill.artist, 'album_artist')}
              onPlay={playAlbum}
              onQueue={queueAlbum}
              onArtistSelect={goArtistByName}
            />
            <ArtistCreditsSection
              credits={artistCredits}
              headingStyle={L.sectionHeading}
              onPlay={(tracks, start) => playTrack(tracks[start], tracks)}
              onOpenArtist={openArtistLink}
            />
            <SimilarArtistsSection artistId={drill.artist.id} onSelect={goArtist} />
          </div>
        </div>
      )}
      {drill.level === 'album' && (
        <TrackList
          tracks={albumTracks} loading={loading} album={currentAlbum ?? drill.album}
          onPlayTrack={t => playTrack(t, albumTracks, { type: 'album', id: drill.album.id })}
          onQueueTrack={t => addToQueue(t)}
          onPlayAll={() => { if (albumTracks.length) playTrack(albumTracks[0], albumTracks, { type: 'album', id: drill.album.id }); }}
          onShuffle={() => {
            if (!albumTracks.length) return;
            const shuffled = [...albumTracks];
            for (let i = shuffled.length - 1; i > 0; i--) {
              const j = Math.floor(Math.random() * (i + 1));
              [shuffled[i], shuffled[j]] = [shuffled[j], shuffled[i]];
            }
            playTrack(shuffled[0], shuffled, { type: 'album', id: drill.album.id });
          }}
          onQueueAll={() => albumTracks.forEach(t => addToQueue(t))}
          onPlayVinyl={() => playAlbumInVinylMode(albumTracks, drill.album.id)}
          onRefreshed={(mergedIntoId) => { api.album(mergedIntoId ?? drill.album.id).then(setCurrentAlbum).catch(() => {}); }}
          onRateAlbum={(rating) => handleAlbumRatingChange(currentAlbum ?? drill.album, rating)}
          onRateTrack={handleTrackRatingChange}
          adaptiveAccentEnabled={adaptiveAccentEnabled}
          onOpenArtist={openArtistLink}
          onOpenVersion={(version) => {
            const mode = (drill as any)._groupBy;
            api.album(version.id).then((next) => goAlbum(next, drill.artist, mode)).catch(() => {});
          }}
          onVersionPinChanged={refreshVersionIndex}
          onOpenAlbum={(next) => goAlbum(next, null, 'album_artist')}
          onArtistClick={() => {
            if (drill.artist) { goArtist(drill.artist); return; }
            const name = drill.album.album_artist || drill.album.artist;
            const found = artists.find(a => a.name === name);
            if (found) { goArtist(found); return; }
            if (name) api.artists().then(all => { const a = all.find(x => x.name === name); if (a) goArtist(a); }).catch(() => {});
          }}
        />
      )}
      {showMergeModal && selectedArtists.length >= 2 && (
        <MergeArtistsModal
          artists={selectedArtists}
          onClose={() => setShowMergeModal(false)}
          onMerged={() => {
            setShowMergeModal(false);
            exitArtistSelectMode();
            api.artists({ genres: selectedGenres, library_ids: activeLibraryIds, sonic_fingerprint_only: sonicFingerprintOnly || undefined, hide_compilation_only: hideCompilationOnlyArtists, include_featured: includeFeatured || undefined })
              .then(setArtists)
              .catch(() => {});
          }}
        />
      )}
      {infoAlert && (
        <ConfirmModal
          title="Playback"
          message={infoAlert}
          confirmLabel="OK"
          cancelLabel={null}
          onConfirm={() => setInfoAlert(null)}
          onCancel={() => setInfoAlert(null)}
        />
      )}
    </div>
  );
}

// ─── Styles ───────────────────────────────────────────────────────────────────

const L: Record<string, React.CSSProperties> = {
  // ── Command bar (wip/browse-command-bar-plan.md) ──
  cmdSeg: {
    display: 'inline-flex',
    flexShrink: 0,
    padding: 3,
    borderRadius: 11,
    border: '1px solid var(--border)',
    background: 'color-mix(in srgb, var(--surface) 84%, var(--bg))',
  },
  cmdSegBtn: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 7,
    padding: '6px 12px',
    borderRadius: 8,
    border: 'none',
    background: 'transparent',
    color: 'var(--text-muted)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 14,
    fontWeight: 600,
    whiteSpace: 'nowrap',
  },
  cmdSegBtnActive: {
    background: 'color-mix(in srgb, var(--accent) 20%, transparent)',
    color: 'var(--text)',
  },
  cmdSegCount: {
    fontSize: 12,
    fontWeight: 500,
    fontVariantNumeric: 'tabular-nums',
    color: 'var(--text-muted)',
  },
  cmdSegCountActive: {
    color: 'color-mix(in srgb, var(--text) 70%, transparent)',
  },
  cmdChipZone: {
    position: 'relative',
    flex: '1 1 auto',
    minWidth: 0,
    display: 'flex',
    alignItems: 'center',
    gap: 8,
    flexWrap: 'nowrap',
  },
  cmdChipWrap: {
    position: 'relative',
    flexShrink: 0,
  },
  cmdChip: {
    display: 'inline-flex',
    alignItems: 'center',
    flexShrink: 0,
    borderRadius: 999,
    background: 'color-mix(in srgb, var(--accent) 14%, transparent)',
    border: '1px solid color-mix(in srgb, var(--accent) 30%, var(--border))',
    color: 'var(--text)',
    whiteSpace: 'nowrap',
  },
  cmdChipGhost: {
    background: 'transparent',
    border: '1px solid var(--border)',
    color: 'var(--text-muted)',
  },
  cmdChipOpen: {
    boxShadow: '0 0 0 2px color-mix(in srgb, var(--accent) 45%, transparent)',
  },
  cmdChipMain: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 6,
    padding: '5px 4px 5px 10px',
    border: 'none',
    background: 'none',
    color: 'inherit',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 13,
    fontWeight: 600,
    whiteSpace: 'nowrap',
  },
  cmdChipLabel: {
    maxWidth: 160,
    overflow: 'hidden',
    textOverflow: 'ellipsis',
  },
  cmdChipMore: {
    padding: '1px 6px',
    borderRadius: 6,
    fontSize: 12,
    fontVariantNumeric: 'tabular-nums',
    background: 'color-mix(in srgb, var(--accent) 35%, transparent)',
  },
  cmdChipClear: {
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    padding: '5px 9px 5px 4px',
    border: 'none',
    background: 'none',
    color: 'var(--text-muted)',
    cursor: 'pointer',
  },
  cmdChipOverflow: {
    padding: '5px 10px',
    background: 'transparent',
    border: '1px dashed var(--border)',
    color: 'var(--text-muted)',
  },
  cmdChipMeasureClip: {
    position: 'absolute',
    left: 0,
    top: 0,
    width: 0,
    height: 0,
    overflow: 'hidden',
    visibility: 'hidden',
    pointerEvents: 'none',
  },
  cmdChipMeasureRow: {
    display: 'flex',
    gap: 8,
    width: 'max-content',
  },
  cmdClearAll: {
    width: 30,
    height: 30,
    flexShrink: 0,
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    padding: 0,
    borderRadius: 999,
    border: '1px solid var(--border)',
    background: 'transparent',
    color: 'var(--text-muted)',
    cursor: 'pointer',
  },
  cmdGenrePopover: {
    position: 'absolute',
    top: 'calc(100% + 8px)',
    left: 0,
    zIndex: 25,
    width: 260,
    maxHeight: 320,
    display: 'flex',
    flexDirection: 'column',
    background: 'var(--surface)',
    border: '1px solid var(--border)',
    borderRadius: 10,
    boxShadow: '0 16px 36px rgba(0, 0, 0, 0.4)',
  },
  cmdGenrePopoverHead: {
    display: 'flex',
    alignItems: 'center',
    gap: 7,
    padding: '9px 12px',
    borderBottom: '1px solid var(--border)',
    fontSize: 14,
    fontWeight: 700,
    color: 'var(--text)',
  },
  cmdGenrePopoverCount: {
    marginLeft: 'auto',
    fontSize: 12,
    fontWeight: 500,
    color: 'var(--text-muted)',
    fontVariantNumeric: 'tabular-nums',
  },
  cmdGenrePopoverFoot: {
    display: 'flex',
    justifyContent: 'space-between',
    gap: 8,
    padding: '8px 10px',
    borderTop: '1px solid var(--border)',
  },
  cmdTextBtn: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 5,
    padding: '4px 6px',
    border: 'none',
    background: 'none',
    color: 'var(--text-muted)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 13,
    fontWeight: 600,
  },
  cmdSortPopover: {
    position: 'absolute',
    top: 'calc(100% + 8px)',
    left: 0,
    zIndex: 25,
    padding: '10px 4px',
    background: 'var(--surface)',
    border: '1px solid var(--border)',
    borderRadius: 10,
    boxShadow: '0 16px 36px rgba(0, 0, 0, 0.4)',
  },
  // Artist consolidation multi-select contextual bar (see
  // wip/artist-consolidation-implementation-plan.md).
  artistSelectBar: {
    display: 'flex', alignItems: 'center', justifyContent: 'space-between',
    padding: '12px 24px',
    background: 'color-mix(in srgb, var(--accent) 10%, var(--surface))',
    borderBottom: '1px solid color-mix(in srgb, var(--accent) 28%, var(--border))',
    flexShrink: 0, fontSize: 14.5, color: 'var(--text)',
  },
  artistSelectBarText: { display: 'flex', alignItems: 'center', gap: 8 },
  artistSelectBarClear: {
    width: 34, height: 34, padding: 0, flexShrink: 0,
    display: 'flex', alignItems: 'center', justifyContent: 'center',
    background: 'var(--bg)', border: '1px solid var(--border)',
    borderRadius: 999, color: 'var(--text-muted)', cursor: 'pointer', fontSize: 14,
    fontFamily: 'inherit', fontWeight: 700,
  },
  artistSelectBarMerge: {
    padding: '8px 16px', background: 'var(--accent)', border: 'none',
    borderRadius: 999, color: 'var(--on-accent, #fff)', cursor: 'pointer', fontSize: 14,
    fontFamily: 'inherit', fontWeight: 700,
    boxShadow: '0 0 0 1px color-mix(in srgb, var(--accent) 52%, transparent), 0 4px 12px color-mix(in srgb, var(--accent) 30%, transparent)',
  },
  artistSelectBarMergeDisabled: {
    opacity: 0.5, cursor: 'not-allowed', boxShadow: 'none',
  },
  toggleWrap: {
    display: 'flex', alignItems: 'center', gap: 8,
    padding: '0 16px',
  },
  refineWrap: {
    position: 'relative',
    paddingLeft: 0,
    paddingRight: 0,
  },
  toggleLabel: {
    fontSize: 13, color: 'var(--text-muted)',
    textTransform: 'uppercase' as const, letterSpacing: 0.7, whiteSpace: 'nowrap' as const,
  },
  compactButton: {
    padding: '9px 14px',
    background: 'rgba(255,255,255,0.04)',
    color: 'var(--text)',
    border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
    borderRadius: 999,
    cursor: 'pointer',
    fontSize: 14,
    fontFamily: 'inherit',
    whiteSpace: 'nowrap',
    fontWeight: 700,
  },
  compactButtonActive: {
    background: 'color-mix(in srgb, var(--accent) 15%, transparent)',
    color: 'var(--text)',
    border: '1px solid color-mix(in srgb, var(--accent) 30%, var(--border))',
  },
  iconOnlyButton: {
    padding: 0,
    width: 34,
    height: 34,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
  },
  toolbarDivider: {
    width: 1, height: 20, background: 'var(--border)', margin: '0 2px', flexShrink: 0,
  },
  refineBadge: {
    position: 'absolute', top: -5, right: -5,
    minWidth: 15, height: 15, padding: '0 4px',
    display: 'flex', alignItems: 'center', justifyContent: 'center',
    fontSize: 10, fontWeight: 700, lineHeight: 1,
    background: 'var(--accent)', color: 'var(--bg)', borderRadius: 999,
  },
  togglePill: {
    display: 'flex', backgroundColor: 'var(--bg)',
    border: '1px solid var(--border)', borderRadius: 6, overflow: 'hidden',
  },
  toggleOpt: {
    padding: '5px 12px', backgroundColor: 'transparent', border: 'none',
    color: 'var(--text-muted)', cursor: 'pointer', fontSize: 13,
    fontFamily: 'inherit', whiteSpace: 'nowrap' as const, transition: 'all 0.15s',
  },
  toggleOptActive: {
    backgroundColor: 'var(--accent)', color: 'var(--on-accent, #fff)',
  },
  sectionHeading: {
    padding: '16px 20px 8px',
    fontSize: 16,
    fontWeight: 600,
    color: 'var(--text-muted)',
    letterSpacing: 0.5,
    textTransform: 'uppercase',
  },
  genreWrap: {
    position: 'relative',
  },
  genreTriggerBtn: {
    minWidth: 124,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 10,
    padding: '5px 10px',
    background: 'var(--bg)',
    color: 'var(--text)',
    border: '1px solid var(--border)',
    borderRadius: 6,
    cursor: 'pointer',
    fontSize: 13,
    fontFamily: 'inherit',
    whiteSpace: 'nowrap',
  },
  genreTriggerBtnDisabled: {
    opacity: 0.72,
    cursor: 'default',
  },
  genreTriggerText: {
    overflow: 'hidden',
    textOverflow: 'ellipsis',
  },
  libraryScopeHint: {
    marginTop: 6,
    fontSize: 13,
    color: 'var(--text-muted)',
  },
  genrePopover: {
    position: 'absolute',
    top: 'calc(100% + 6px)',
    right: 16,
    zIndex: 20,
    width: 280,
    maxHeight: 280,
    display: 'flex',
    flexDirection: 'column',
    background: 'var(--surface)',
    border: '1px solid var(--border)',
    borderRadius: 8,
    boxShadow: '0 10px 28px rgba(0, 0, 0, 0.35)',
  },
  genrePopoverHead: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    padding: '8px 10px',
    borderBottom: '1px solid var(--border)',
    gap: 8,
  },
  genrePopoverTitle: {
    fontSize: 13,
    color: 'var(--text-muted)',
    letterSpacing: 0.5,
    textTransform: 'uppercase',
    whiteSpace: 'nowrap',
  },
  genrePopoverList: {
    overflowY: 'auto',
    padding: 8,
    display: 'flex',
    flexDirection: 'column',
    gap: 4,
  },
  genreEmpty: {
    color: 'var(--text-muted)',
    fontSize: 13,
    padding: '4px 2px',
  },
  genreOptionRow: {
    display: 'grid',
    gridTemplateColumns: '16px minmax(0, 1fr) auto',
    alignItems: 'center',
    gap: 8,
    padding: '5px 6px',
    borderRadius: 6,
    cursor: 'pointer',
    color: 'var(--text)',
    fontSize: 14,
  },
  genreOptionName: {
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  genreOptionCount: {
    color: 'var(--text-muted)',
    fontSize: 13,
    fontVariantNumeric: 'tabular-nums',
  },
  clearFilterBtn: {
    padding: '5px 10px',
    background: 'transparent',
    color: 'var(--text-muted)',
    border: '1px solid var(--border)',
    borderRadius: 6,
    cursor: 'pointer',
    fontSize: 13,
    fontFamily: 'inherit',
    whiteSpace: 'nowrap',
  },
  clearIconBtn: {
    width: 24, height: 24, padding: 0, flexShrink: 0,
    display: 'flex', alignItems: 'center', justifyContent: 'center',
    background: 'transparent', color: 'var(--text-muted)',
    border: '1px solid var(--border)', borderRadius: 999, cursor: 'pointer',
  },
  refinePopover: {
    position: 'absolute',
    top: 'calc(100% + 8px)',
    right: 0,
    zIndex: 25,
    width: 460,
    maxWidth: 'min(460px, calc(100vw - 32px))',
    background: 'var(--surface)',
    border: '1px solid var(--border)',
    borderRadius: 8,
    display: 'flex',
    flexDirection: 'column',
    // No overflow clipping: the genre/library menus nested inside must be able
    // to extend past the popover's bottom edge.
  },
  refinePopoverHead: {
    display: 'flex',
    alignItems: 'flex-start',
    justifyContent: 'space-between',
    gap: 12,
    padding: '12px 14px',
    borderBottom: '1px solid var(--border)',
  },
  refinePopoverTitle: {
    fontSize: 15,
    fontWeight: 600,
    color: 'var(--text)',
  },
  refinePopoverMeta: {
    marginTop: 4,
    fontSize: 13,
    lineHeight: 1.4,
    color: 'var(--text-muted)',
    maxWidth: 260,
  },
  refinePopoverBody: {
    padding: 12,
    display: 'grid',
    gap: 12,
  },
  refineSection: {
    display: 'grid',
    gap: 8,
    padding: 12,
    border: '1px solid var(--border)',
    borderRadius: 8,
    background: 'var(--bg)',
  },
  refineSectionTitle: {
    fontSize: 13,
    color: 'var(--text-muted)',
    textTransform: 'uppercase',
    letterSpacing: 0.6,
  },
  refineSectionBody: {
    display: 'grid',
    gap: 10,
  },
  alphaShellFill: { position: 'relative', flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column' },
  alphaShellStatic: { position: 'relative' },
  alphaScrollable: {
    paddingRight: 42,
    scrollbarGutter: 'stable',
  },
  alphaRail: {
    position: 'absolute',
    top: 8,
    right: 14,
    bottom: 8,
    width: 18,
    display: 'flex',
    flexDirection: 'column',
    alignItems: 'center',
    justifyContent: 'space-between',
    zIndex: 6,
    pointerEvents: 'none',
  },
  alphaRailLetter: {
    width: 18,
    height: 14,
    border: 'none',
    borderRadius: 4,
    background: 'transparent',
    color: 'var(--text-muted)',
    fontSize: 11,
    lineHeight: '16px',
    fontWeight: 600,
    padding: 0,
    cursor: 'pointer',
    fontFamily: 'inherit',
    pointerEvents: 'auto',
  },
  alphaRailLetterActive: {
    background: 'color-mix(in srgb, var(--accent) 18%, transparent)',
    color: 'var(--accent)',
  },
  alphaRailLetterDisabled: {
    opacity: 0.28,
    cursor: 'default',
  },
  list: { flex: 1, overflowY: 'auto', paddingBottom: 0 },
  listStack: { flex: '0 0 auto' },
  artistDetailScroll: { flex: 1, minHeight: 0, overflowY: 'auto' },
  similarSection: {
    padding: '8px 0 24px',
  },
  similarGrid: {
    display: 'grid',
    gridTemplateColumns: 'repeat(auto-fill, minmax(116px, 1fr))',
    gap: 12,
    padding: '0 20px',
  },
  similarCard: {
    minWidth: 0,
    display: 'grid',
    gap: 8,
    padding: 8,
    border: '1px solid transparent',
    borderRadius: 12,
    background: 'transparent',
    color: 'var(--text)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    textAlign: 'left',
    outline: 'none',
    transition: 'background 120ms ease, border-color 120ms ease, transform 120ms ease',
  },
  similarCardActive: {
    borderColor: 'color-mix(in srgb, var(--accent) 36%, var(--border))',
    background: 'color-mix(in srgb, var(--accent) 8%, var(--surface))',
    transform: 'translateY(-2px)',
  },
  similarArt: {
    width: '100%',
    aspectRatio: '1 / 1',
    overflow: 'hidden',
    borderRadius: '50%',
    background: 'var(--bg)',
    boxShadow: 'var(--shadow-subtle)',
  },
  similarName: {
    overflow: 'hidden',
    fontSize: 15,
    fontWeight: 700,
    lineHeight: 1.25,
    textAlign: 'center',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  similarArtSquare: { borderRadius: 10 },
  similarSubtitle: {
    marginTop: -5,
    overflow: 'hidden',
    fontSize: 13,
    lineHeight: 1.25,
    color: 'var(--text-muted)',
    textAlign: 'center',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  gridWrap: {
    flex: 1,
    overflowY: 'auto',
    padding: 16,
    display: 'grid',
    gridTemplateColumns: 'repeat(auto-fill, minmax(160px, 1fr))',
    gap: 12,
    alignContent: 'start',
  },
  gridTileBtn: {
    background: 'var(--browse-card-background, var(--surface))',
    border: '1px solid var(--browse-card-border-color, var(--border))',
    borderRadius: 'var(--browse-card-radius, 8px)',
    padding: 10,
    cursor: 'pointer',
    color: 'var(--text)',
    textAlign: 'left',
    fontFamily: 'inherit',
    minWidth: 0,
    // See L.row: same off-screen layout/paint skip for grid tiles. Column width
    // still comes from the grid track (minmax(160px, 1fr)), not from this box's
    // intrinsic size, so containment doesn't disturb the auto-fill column count.
    contentVisibility: 'auto',
    containIntrinsicSize: 'auto 200px',
  },
  gridArt: {
    position: 'relative',
    width: '100%',
    aspectRatio: '1 / 1',
    borderRadius: 'var(--browse-art-radius, 6px)',
    overflow: 'hidden',
    background: 'var(--bg)',
    border: '1px solid var(--browse-art-border-color, var(--border))',
    boxShadow: 'var(--browse-art-shadow, none)',
    transition: 'outline-color 120ms ease, filter 120ms ease',
  },
  // Vintage: the art box becomes transparent room for sleeve + record (same size as normal).
  gridArtVintage: {
    background: 'transparent',
    border: 'none',
    borderRadius: 0,
    boxShadow: 'none',
    overflow: 'visible',
  },
  // Position and width come from the vintage style's gridSleeve.
  gridVintageSleeve: {
    position: 'absolute',
    aspectRatio: '1 / 1',
  },
  gridVintageCover: {
    width: '100%',
    height: '100%',
    borderRadius: 2,
    overflow: 'hidden',
    background: 'var(--bg)',
  },
  gridArtHovered: {
    outline: 'var(--browse-art-hover-outline, none)',
    outlineOffset: -2,
    filter: 'var(--browse-art-hover-filter, none)',
  },
  gridArtHoverOverlay: {
    position: 'absolute',
    inset: 0,
    zIndex: 1,
    borderRadius: 'inherit',
    background: HYBRID_ARTWORK_HOVER.wash,
    pointerEvents: 'none',
    transition: 'opacity 120ms ease',
  },
  gridArtImg: {
    width: '100%',
    height: '100%',
    display: 'block',
    objectFit: 'cover',
  },
  gridArtPlaceholder: {
    width: '100%',
    height: '100%',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    color: 'var(--text-muted)',
    opacity: 0.6,
  },
  // Lines the covers up with the section headings (20px) around the tile's own 10px padding.
  gridWrapStatic: { flex: 'none', overflowY: 'visible', padding: '0 10px 8px' },
  gridYear: { marginTop: 3, fontSize: 13, color: 'var(--text-muted)' },
  gridTitle: {
    marginTop: 8,
    fontSize: 14,
    fontWeight: 600,
    color: 'var(--text)',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  gridArtistLink: {
    marginTop: 4,
    padding: 0,
    border: 'none',
    background: 'transparent',
    color: 'var(--text-muted)',
    fontSize: 13,
    lineHeight: 1.35,
    textAlign: 'left' as const,
    cursor: 'pointer',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap' as const,
  },
  gridRatingWrap: {
    marginTop: 6,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'flex-start',
    width: '100%',
  },
  empty: { padding: 40, textAlign: 'center', color: 'var(--text-muted)', fontSize: 15 },
  row: {
    display: 'flex', alignItems: 'center', gap: 12, padding: '10px 16px',
    cursor: 'pointer', borderBottom: 'var(--browse-row-border, 1px solid var(--border))',
    borderRadius: 'var(--browse-row-radius, 0)',
    margin: 'var(--browse-row-margin, 0)',
    transition: 'background 0.1s',
    // Skip layout/paint for off-screen rows so large libraries (10k+ artists/albums)
    // don't pay full-list layout cost on every render; `auto` remembers each row's
    // real rendered size once measured, so this is a placeholder only for rows that
    // have never been on-screen yet.
    contentVisibility: 'auto',
    containIntrinsicSize: 'auto 46px',
  },
  rowIcon: { color: 'var(--text-muted)', flexShrink: 0, display: 'flex', alignItems: 'center' },
  rowThumb: {
    width: 36,
    height: 36,
    borderRadius: 4,
    overflow: 'hidden',
    border: '1px solid var(--border)',
    background: 'var(--surface)',
  },
  gridArtPlayBtn: {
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
  gridArtKebabBtn: {
    position: 'absolute',
    top: 8,
    right: 8,
    zIndex: 2,
    background: 'color-mix(in srgb, var(--surface) 72%, transparent)',
    backdropFilter: 'blur(2px)',
  },
  primaryText: { fontSize: 15, fontWeight: 500, color: 'var(--text)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  secondaryText: { fontSize: 13, color: 'var(--text-muted)', marginTop: 2, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  meta: { fontSize: 13, color: 'var(--text-muted)', flexShrink: 0, whiteSpace: 'nowrap' },
  chevron: { color: 'var(--text-muted)', flexShrink: 0, display: 'flex', alignItems: 'center', opacity: 0.4 },
  playBtn: {
    display: 'flex', alignItems: 'center', justifyContent: 'center',
    width: 28, height: 28, padding: 0,
    background: 'color-mix(in srgb, var(--accent) 15%, transparent)',
    color: 'var(--accent)', border: '1px solid color-mix(in srgb, var(--accent) 30%, transparent)',
    borderRadius: 999, cursor: 'pointer', flexShrink: 0,
  },
  albumHeader: {
    display: 'flex', alignItems: 'flex-start',
    gap: 20, padding: '20px 20px', borderBottom: '1px solid var(--border)',
    flexShrink: 0,
    background: 'linear-gradient(135deg, color-mix(in srgb, var(--accent-primary) 13%, var(--surface)) 0%, var(--surface) 70%)',
    transition: 'background 300ms ease',
  },
  albumTitle: { fontSize: 22, fontWeight: 700, color: 'var(--text)', marginBottom: 6, lineHeight: 1.2 },
  albumRatingRow: { display: 'flex', alignItems: 'center', marginBottom: 8 },
  albumMeta: { fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.6 },
  coverBox: {
    flexShrink: 0, borderRadius: 6, overflow: 'hidden',
    backgroundColor: 'var(--border)',
    border: '1px solid var(--border)',
  },
  coverPlaceholder: {
    width: '100%', height: '100%',
    display: 'flex', flexDirection: 'column',
    alignItems: 'center', justifyContent: 'center',
    color: 'var(--text-muted)', opacity: 0.4,
  },
  btnPrimary: {
    display: 'flex', alignItems: 'center', gap: 6,
    backgroundColor: 'var(--accent)', color: 'var(--on-accent, #fff)', border: 'none',
    borderRadius: 6, padding: '8px 16px', cursor: 'pointer',
    fontSize: 15, fontFamily: 'inherit', fontWeight: 600,
  },
  btnSecondary: {
    display: 'flex', alignItems: 'center', gap: 6,
    backgroundColor: 'transparent', color: 'var(--text-muted)',
    border: '1px solid var(--border)',
    borderRadius: 6, padding: '7px 14px', cursor: 'pointer',
    fontSize: 15, fontFamily: 'inherit',
  },
  trackRow: {
    display: 'flex', alignItems: 'center', gap: 10, padding: '8px 16px',
    borderBottom: '1px solid var(--border)', transition: 'background 0.1s',
    cursor: 'default',
  },
  trackNum: {
    width: 28, textAlign: 'right', fontSize: 14,
    color: 'var(--text-muted)', flexShrink: 0, fontVariantNumeric: 'tabular-nums',
  },
  playRowBtn: {
    background: 'transparent', border: 'none', color: 'var(--text-muted)',
    cursor: 'pointer', padding: '2px 4px', borderRadius: 4,
    display: 'flex', alignItems: 'center', flexShrink: 0, opacity: 0.6,
  },
  trackRatingCell: {
    minWidth: 90,
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    flexShrink: 0,
  },
  trackTitle: {
    fontSize: 15, fontWeight: 500, color: 'var(--text)',
    overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap',
  },
  // ── Artist header ──
  artistHeader: {
    display: 'flex', alignItems: 'flex-start', gap: 20,
    padding: '20px 20px', borderBottom: '1px solid var(--border)', flexShrink: 0,
    background: 'linear-gradient(135deg, color-mix(in srgb, var(--accent-primary) 13%, var(--surface)) 0%, var(--surface) 70%)',
    transition: 'background 300ms ease',
  },
  artistHeaderLeft: {
    display: 'flex', alignItems: 'center', gap: 20, flexShrink: 0,
    minWidth: 240, maxWidth: 520,
  },
  artistHeaderIcon: {
    // Matches AlbumCover's 160px size and 6px corner radius so the artist
    // and album pages read as one visual system side by side.
    width: 160, height: 160, borderRadius: 6,
    backgroundColor: 'color-mix(in srgb, var(--accent) 12%, transparent)',
    border: '1px solid color-mix(in srgb, var(--accent) 25%, transparent)',
    display: 'flex', alignItems: 'center', justifyContent: 'center',
    color: 'var(--accent)', flexShrink: 0,
  },
  artistHeaderPlaceholder: {
    width: '100%',
    height: '100%',
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    color: 'var(--accent)',
  },
  artistPhotoChangeOverlay: {
    position: 'absolute', inset: 0, border: 'none', borderRadius: 6,
    background: 'rgba(0,0,0,0.55)', color: '#fff',
    display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 8,
    fontSize: 12.5, fontWeight: 600, fontFamily: 'inherit', cursor: 'pointer',
  },
  // ── About (bio) pane ──
  bioWrap: {
    flex: 1, minWidth: 0, borderLeft: '1px solid var(--border)',
    paddingLeft: 20, paddingRight: 4, display: 'flex', flexDirection: 'column', gap: 10,
    maxHeight: 280, overflowY: 'auto',
  },

  bioLoading: {
    display: 'flex', alignItems: 'center', gap: 8,
    fontSize: 14, color: 'var(--text-muted)',
  },
  bioLoadingDot: {
    width: 6, height: 6, borderRadius: '50%',
    backgroundColor: 'var(--accent)', opacity: 0.6,
    animation: 'pulse 1.2s ease-in-out infinite',
  },
  bioCredit: { fontSize: 12, color: 'var(--text-muted)', marginTop: 6 },
  bioCreditLink: { color: 'inherit', textDecoration: 'underline' },
  bioStats: { display: 'flex', gap: 20 },
  bioStat: { display: 'flex', flexDirection: 'column', gap: 1 },
  bioStatVal: {
    fontSize: 17, fontWeight: 700, color: 'var(--text)',
    fontVariantNumeric: 'tabular-nums',
  },
  bioStatLbl: {
    fontSize: 12, color: 'var(--text-muted)',
    textTransform: 'uppercase', letterSpacing: 0.8,
  },
  bioTags: { display: 'flex', flexWrap: 'wrap', gap: 5 },
  bioTag: {
    fontSize: 12, padding: '2px 8px', borderRadius: 20,
    backgroundColor: 'color-mix(in srgb, var(--accent) 10%, transparent)',
    color: 'var(--accent)',
    border: '1px solid color-mix(in srgb, var(--accent) 20%, transparent)',
    textTransform: 'lowercase', letterSpacing: 0.3,
  },
  bioText: {
    fontSize: 14, color: 'var(--text-muted)', lineHeight: 1.7,
    display: '-webkit-box', WebkitBoxOrient: 'vertical',
    overflow: 'hidden',
  },
  bioExpandBtn: {
    fontSize: 13, color: 'var(--accent)', background: 'transparent',
    border: 'none', cursor: 'pointer', padding: 0, fontFamily: 'inherit',
    textDecoration: 'underline', textUnderlineOffset: 2,
  },
  bioLink: {
    fontSize: 13, color: 'var(--text-muted)',
    textDecoration: 'none', opacity: 0.6,
  },
  topTracksWrap: {
    borderBottom: '1px solid var(--border)',
    padding: '14px 20px',
    display: 'flex',
    flexDirection: 'column',
    gap: 8,
    flexShrink: 0,
  },
  topTracksTitle: {
    fontSize: 14,
    color: 'var(--text)',
    textTransform: 'uppercase',
    letterSpacing: 0.8,
    fontWeight: 700,
  },
  topTracksHead: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 10,
  },
  topTracksHint: {
    fontSize: 14,
    color: 'var(--text-muted)',
  },
  topTracksList: {
    display: 'flex',
    flexDirection: 'column',
    gap: 6,
  },
  topTracksFacts: { display: 'flex', alignItems: 'center', flexWrap: 'wrap', gap: '4px 18px' },
  topTracksFact: { display: 'flex', alignItems: 'center', gap: 6 },
  topTracksFactIcon: { display: 'flex', color: 'var(--accent)', opacity: 0.85 },
};
