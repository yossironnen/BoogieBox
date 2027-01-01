/**
 * Defines App behavior for BoogieBox.
 */

import { withUpcoming } from './smartSteer';
import { DEFAULT_LOUDNESS_PREFS, parseLoudnessMode, parseLoudnessPreamp, type LoudnessPrefs } from './audio/loudness';
import React, { useState, useEffect, useCallback, useRef, useMemo } from 'react';
import { api, getStreamDirect } from './api';
import type {
  Library, Track, Album, Artist, Stats, SearchResult,
  SortField, SortOrder, Genre, AppSettings, QueueSource, AuthUser, ClientEntityId, ArtistLink,
} from './types';
import type { EntityId } from './entityId';
import { DEFAULT_SETTINGS } from './types';
import Player, { type PlaybackSnapshot, type PlayerState, type PlayerTransportControls } from './components/Player';
import KeyboardShortcutsDialog from './components/KeyboardShortcutsDialog';
import RestoreScreen from './components/RestoreScreen';
import { useRestoreOverlay } from './restoreState';
import { useBackupHealth } from './hooks/useBackupHealth';
import { useDesktopAppVersion, useUpdateStatus } from './hooks/useUpdateStatus';
import { describeUpdateNotice, isUpdateSkipped } from './updates/updateNotice';
import UpdateIndicator from './components/UpdateIndicator';
import { SHORTCUT_SEEK_SECONDS, SHORTCUT_VOLUME_STEP, usePlayerShortcuts } from './hooks/usePlayerShortcuts';
import { createScrobbleTracker } from './scrobbling';
import { isLibraryTrackId, isLiveTrack, isRadioTrackId, radioStationTrack, type RadioStation } from './radioStations';
import { favouritesStore } from './favourites';
import { PlayOnContext, usePlayOn } from './remote/usePlayOn';
import { useQueuePersistence } from './playQueue/useQueuePersistence';
import { isTauriDesktop } from './platform';
import { clientName as queueClientName } from './playQueue/queuePersistence';
import type { RestoredQueue } from './playQueue/queuePersistence';
import type { RepeatMode } from './playQueue/playQueueTypes';
import { PlayOnTakeoverModal } from './remote/PlayOnTakeover';
import type { SettingsSectionRequest } from './components/SettingsPage';
import type { SidebarRowStyles } from './components/SettingsNav';
import BrowseView, { type BrowseSpecial } from './components/BrowseView';
import CommandBar from './components/CommandBar';
import PlaylistsView from './components/PlaylistsView';
import MixesView from './components/MixesView';
import HomeView from './components/HomeView';
import SetupView from './components/SetupView';
import LoginScreen from './components/LoginScreen';
import SidebarStatusPanel from './components/SidebarStatusPanel';
import BoogieBoxLogo from './components/BoogieBoxLogo';
import { ActivityIcon } from './components/activityIcons';
import { useActivityFeed } from './activity/useActivityFeed';
import { nativeClient, useWebPlayerHeartbeat } from './activity/useWebPlayerHeartbeat';
import { activeCount } from './activity/activityTypes';
import { ContextMenuRoot, KebabButton, TRACK_INFO_EVENT, type ContextMenuAction } from './components/ContextMenu';
import TrackInfoModal from './components/TrackInfoModal';
import SoundsLikePanel from './soundsLike/SoundsLikePanel';
import { JOURNEY_EVENT, SOUNDS_LIKE_EVENT, type JourneyRequest, type SoundsLikeRequest } from './soundsLike/soundsLike';
import JourneyPanel from './soundsLike/JourneyPanel';
import StarRating from './components/StarRating';
import { APP_VERSION } from './version';
import { parseServerDate } from './utils';
import { phase2 } from './uiPhase2';
import { useMobileShell } from './mobile/useMobileShell';
import { useScanActivityRefresh } from './hooks/useScanActivityRefresh';
import { useDeepAnalysisStatus } from './hooks/useDeepAnalysisStatus';
import { ArtistLinks, WRAP_LINKS } from './credits/ArtistLinks';
import {
  getClassicPreviewHref,
  getHybridSemanticTokens,
  hybridSearchStyles,
  hybridShellStyles,
  HYBRID_THEME_MODES,
  THEME_MODE_LABELS,
  HYBRID_SEMANTIC_TOKEN_KEYS,
  mountHybridFont,
  parseHybridPreview,
  parseHybridThemeMode,
  resolveHybridThemeSettings,
  type HybridThemeMode,
} from './hybridPreview';
import {
  applyVintageTokens,
  DEFAULT_VINTAGE_STYLE,
  getVintageStyle,
  mountVintageFonts,
  parseVintageStyle,
  VintageStyleContext,
  type VintageStyle,
} from './vintageThemes';

// Screens most sessions never open load on demand, which keeps the main bundle small: Settings, the admin
// Activity page, and the whole mobile shell on desktop.
const SettingsPage = React.lazy(() => import('./components/SettingsPage'));
const ActivityView = React.lazy(() => import('./components/ActivityView'));
const RecapView = React.lazy(() => import('./recap/RecapView'));
const MobileApp = React.lazy(() => import('./mobile/MobileApp'));

// ─── CSS Variable injection ───────────────────────────────────────────────────
// Injects theme as CSS custom properties on :root so ALL components pick them up.

function applyTheme(s: AppSettings) {
  const style = document.documentElement.style;
  const texture = getThemeTextureVars(s.bgTexture);
  style.setProperty('--bg',         s.colorBg);
  style.setProperty('--surface',    s.colorSurface);
  style.setProperty('--border',     s.colorBorder);
  style.setProperty('--accent',     s.colorAccent);
  style.setProperty('--accent-base', s.colorAccent);
  style.setProperty('--text',       s.colorText);
  style.setProperty('--text-muted', s.colorTextMuted);
  style.setProperty('--bg-texture', s.bgTexture);
  style.setProperty('--bg-texture-image', texture.image);
  style.setProperty('--bg-texture-size', texture.size);
  style.setProperty('--font',       s.fontFamily);
  // Also update body background immediately
  document.body.style.backgroundColor = s.colorBg;
  document.body.style.backgroundImage = texture.image;
  document.body.style.backgroundSize = texture.size;
  document.body.style.backgroundRepeat = s.bgTexture === 'wood' ? 'repeat' : 'no-repeat';
  document.body.style.color = s.colorText;
}

function applyHybridSemanticTokens(
  tokens: ReturnType<typeof getHybridSemanticTokens> | null,
): void {
  const style = document.documentElement.style;
  for (const key of HYBRID_SEMANTIC_TOKEN_KEYS) {
    if (tokens) style.setProperty(key, tokens[key]);
    else style.removeProperty(key);
  }
  // The theme's own value: useAdaptiveAccent replaces --on-accent to suit an artwork color.
  if (tokens) style.setProperty('--on-accent-base', tokens['--on-accent']);
  else style.removeProperty('--on-accent-base');
}

type ThemeSettings = Pick<AppSettings,
  'colorBg' | 'colorSurface' | 'colorBorder' | 'colorAccent' | 'colorText' | 'colorTextMuted' | 'bgTexture' | 'fontFamily'
>;

const THEME_COLOR_KEYS: Array<keyof ThemeSettings> = [
  'colorBg',
  'colorSurface',
  'colorBorder',
  'colorAccent',
  'colorText',
  'colorTextMuted',
];

const HEX_COLOR_RE = /^#[0-9a-fA-F]{6}$/;
/** THEME STORAGE KEY is part of this module's public API. */
export const THEME_STORAGE_KEY = 'boogiebox.theme.v1';
/** ADAPTIVE ACCENT STORAGE KEY is part of this module's public API. */
export const ADAPTIVE_ACCENT_STORAGE_KEY = 'boogiebox.theme.adaptiveAccent.v1';
/** HYBRID THEME MODE STORAGE KEY is part of this module's public API. */
export const HYBRID_THEME_MODE_STORAGE_KEY = 'boogiebox.ui.hybridThemeMode.v1';
export const VINTAGE_STYLE_STORAGE_KEY = 'boogiebox.ui.vintageStyle.v1';
const THEME_TEXTURE_VALUES = new Set(['none', 'wood']);
const WOOD_BG_TEXTURE = [
  'linear-gradient(90deg, rgba(255,255,255,0.05) 0%, rgba(255,255,255,0.01) 8%, rgba(0,0,0,0.07) 16%, rgba(255,255,255,0.02) 24%, rgba(0,0,0,0.06) 32%, rgba(255,255,255,0.02) 40%, rgba(0,0,0,0.08) 48%, rgba(255,255,255,0.03) 56%, rgba(0,0,0,0.07) 64%, rgba(255,255,255,0.02) 72%, rgba(0,0,0,0.06) 80%, rgba(255,255,255,0.02) 88%, rgba(0,0,0,0.08) 100%)',
  'linear-gradient(8deg, rgba(255,255,255,0.07) 0%, rgba(255,255,255,0.00) 38%, rgba(0,0,0,0.14) 100%)',
  'radial-gradient(circle at 14% 24%, rgba(255,255,255,0.08) 0%, rgba(255,255,255,0.00) 44%)',
].join(',');
const WOOD_BG_TEXTURE_SIZE = '300px 300px, 100% 100%, 100% 100%';

/** Get Theme Texture Vars is part of this module's public API. */
export function getThemeTextureVars(bgTexture: string): { image: string; size: string } {
  if (bgTexture === 'wood') return { image: WOOD_BG_TEXTURE, size: WOOD_BG_TEXTURE_SIZE };
  return { image: 'none', size: 'auto' };
}

/** Extract Theme Settings is part of this module's public API. */
export function extractThemeSettings(settings: AppSettings): ThemeSettings {
  return {
    colorBg: settings.colorBg,
    colorSurface: settings.colorSurface,
    colorBorder: settings.colorBorder,
    colorAccent: settings.colorAccent,
    colorText: settings.colorText,
    colorTextMuted: settings.colorTextMuted,
    bgTexture: settings.bgTexture,
    fontFamily: settings.fontFamily,
  };
}

/** Parse Theme Settings is part of this module's public API. */
export function parseThemeSettings(raw: string | null): Partial<ThemeSettings> | null {
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return null;
    const src = parsed as Record<string, unknown>;
    const out: Partial<ThemeSettings> = {};
    for (const key of THEME_COLOR_KEYS) {
      const value = src[key];
      if (typeof value === 'string' && HEX_COLOR_RE.test(value)) {
        (out as Record<string, string>)[key] = value;
      }
    }
    if (typeof src.bgTexture === 'string' && THEME_TEXTURE_VALUES.has(src.bgTexture)) {
      out.bgTexture = src.bgTexture;
    }
    if (typeof src.fontFamily === 'string' && src.fontFamily.trim()) {
      out.fontFamily = src.fontFamily;
    }
    return Object.keys(out).length ? out : null;
  } catch {
    return null;
  }
}

function themeKey(userId: EntityId) { return `${THEME_STORAGE_KEY}.u${userId}`; }
function accentKey(userId: EntityId) { return `${ADAPTIVE_ACCENT_STORAGE_KEY}.u${userId}`; }
function hybridThemeModeKey(userId: EntityId) {
  return `${HYBRID_THEME_MODE_STORAGE_KEY}.u${userId}`;
}
function vintageStyleKey(userId: EntityId) {
  return `${VINTAGE_STYLE_STORAGE_KEY}.u${userId}`;
}

function safeLocalStorageGet(key: string): string | null {
  if (typeof window === 'undefined') return null;
  try {
    const storage = window.localStorage;
    if (!storage || typeof storage.getItem !== 'function') return null;
    return storage.getItem(key);
  } catch {
    return null;
  }
}

function getStoredTheme(userId: EntityId): Partial<ThemeSettings> | null {
  return parseThemeSettings(safeLocalStorageGet(themeKey(userId)));
}

function getStoredAdaptiveAccentEnabled(userId: EntityId): boolean {
  const raw = safeLocalStorageGet(accentKey(userId));
  return raw !== 'false';
}

function getStoredHybridThemeMode(userId: EntityId): HybridThemeMode | null {
  return parseHybridThemeMode(safeLocalStorageGet(hybridThemeModeKey(userId)));
}

function getStoredVintageStyle(userId: EntityId): VintageStyle | null {
  return parseVintageStyle(safeLocalStorageGet(vintageStyleKey(userId)));
}

function saveVintageStyleToStorage(style: VintageStyle, userId: EntityId): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(vintageStyleKey(userId), style);
  } catch {
    // Best effort only (private mode/quota issues).
  }
}

function saveThemeToStorage(settings: AppSettings, userId: EntityId): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(themeKey(userId), JSON.stringify(extractThemeSettings(settings)));
  } catch {
    // Best effort only (private mode/quota issues).
  }
}

function saveAdaptiveAccentToStorage(enabled: boolean, userId: EntityId): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(accentKey(userId), enabled ? 'true' : 'false');
  } catch {
    // Best effort only.
  }
}

function saveHybridThemeModeToStorage(mode: HybridThemeMode, userId: EntityId): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(hybridThemeModeKey(userId), mode);
  } catch {
    // Best effort only (private mode/quota issues).
  }
}

// ─── Helpers ──────────────────────────────────────────────────────────────────

function fmt(seconds: number | null): string {
  if (seconds == null) return '–';
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = Math.floor(seconds % 60);
  if (h > 0) return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  return `${m}:${String(s).padStart(2, '0')}`;
}

function fmtSize(bytes: number | null): string {
  if (bytes == null) return '–';
  if (bytes > 1e9) return `${(bytes / 1e9).toFixed(1)} GB`;
  return `${(bytes / 1e6).toFixed(1)} MB`;
}

/** Fulfilled Value is part of this module's public API. */
export function fulfilledValue<T>(result: PromiseSettledResult<T>): T | null {
  return result.status === 'fulfilled' ? result.value : null;
}

/** Create Browse Genre Request is part of this module's public API. */
export function createBrowseGenreRequest(
  genre: string,
  token = Date.now(),
): { genre: string; token: number } | null {
  const trimmed = genre.trim();
  if (!trimmed) return null;
  return { genre: trimmed, token };
}

/** Should Record Track Play is part of this module's public API. */
export function shouldRecordTrackPlay(track: Pick<Track, 'id'> | null | undefined): track is Pick<Track, 'id'> {
  if (!track) return false;
  return track.id.trim().length > 0 && track.id !== '0' && !isRadioTrackId(track.id);
}

/** Normalize Artist Lookup Name is part of this module's public API. */
export function normalizeArtistLookupName(name: string): string {
  return name.trim().replace(/\s+/g, ' ').toLowerCase();
}

/** Find Artist By Name is part of this module's public API. */
export function findArtistByName(artists: Artist[], artistName: string): Artist | null {
  const needle = normalizeArtistLookupName(artistName);
  if (!needle) return null;
  return artists.find((artist) => normalizeArtistLookupName(artist.name) === needle) ?? null;
}

/** Normalize Album Lookup Title is part of this module's public API. */
export function normalizeAlbumLookupTitle(title: string): string {
  return title.trim().replace(/\s+/g, ' ').toLowerCase();
}

/** Find Album By Name is part of this module's public API. */
export function findAlbumByName(albums: Album[], albumTitle: string, artistName?: string | null): Album | null {
  const titleNeedle = normalizeAlbumLookupTitle(albumTitle);
  if (!titleNeedle) return null;

  const titleMatches = albums.filter((album) => normalizeAlbumLookupTitle(album.title) === titleNeedle);
  if (!titleMatches.length) return null;
  if (!artistName) return titleMatches[0];

  const artistNeedle = normalizeArtistLookupName(artistName);
  if (!artistNeedle) return titleMatches[0];

  const exactArtistMatch = titleMatches.find((album) => {
    const candidates = [album.album_artist, album.artist]
      .filter((value): value is string => Boolean(value && value.trim()))
      .map((value) => normalizeArtistLookupName(value));
    return candidates.includes(artistNeedle);
  });
  return exactArtistMatch ?? titleMatches[0];
}

// ─── Icons ────────────────────────────────────────────────────────────────────

const Icon = {
  Music: () => (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>
    </svg>
  ),
  Library: () => (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M3 9l9-7 9 7v11a2 2 0 01-2 2H5a2 2 0 01-2-2z"/><polyline points="9 22 9 12 15 12 15 22"/>
    </svg>
  ),
  Search: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/>
    </svg>
  ),
  Browse: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <rect x="3" y="3" width="7" height="7"/><rect x="14" y="3" width="7" height="7"/>
      <rect x="14" y="14" width="7" height="7"/><rect x="3" y="14" width="7" height="7"/>
    </svg>
  ),
  Film: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <rect x="2" y="4" width="20" height="16" rx="2"/>
      <polygon points="10,9 16,12 10,15" fill="currentColor" stroke="none"/>
    </svg>
  ),
  Home: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M3 10.5L12 3l9 7.5"/><path d="M5 9.5V21h14V9.5"/>
    </svg>
  ),
  Playlist: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/>
      <line x1="8" y1="18" x2="21" y2="18"/>
      <path d="M3 6h.01M3 12h.01M3 18h.01"/>
    </svg>
  ),
  Mixes: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <rect x="3" y="4" width="18" height="4" rx="1"/><rect x="3" y="10" width="12" height="4" rx="1"/>
      <rect x="3" y="16" width="15" height="4" rx="1"/>
    </svg>
  ),
  Galaxy: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="8" />
      <path d="M4 12h16M12 4c2 2 3 5 3 8s-1 6-3 8c-2-2-3-5-3-8s1-6 3-8z" />
    </svg>
  ),
  Settings: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="3"/>
      <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>
    </svg>
  ),
  Scan: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polyline points="23 4 23 10 17 10"/><polyline points="1 20 1 14 7 14"/>
      <path d="M3.51 9a9 9 0 0114.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0020.49 15"/>
    </svg>
  ),
  Plus: () => (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/>
    </svg>
  ),
  Trash: () => (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14H6L5 6"/>
      <path d="M10 11v6"/><path d="M14 11v6"/><path d="M9 6V4h6v2"/>
    </svg>
  ),
  X: () => (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/>
    </svg>
  ),
  Play: () => (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor">
      <polygon points="5,3 19,12 5,21"/>
    </svg>
  ),
  ChevronUp: () => (
    <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polyline points="18 15 12 9 6 15"/>
    </svg>
  ),
  ChevronDown: () => (
    <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polyline points="6 9 12 15 18 9"/>
    </svg>
  ),
  ChevronLeft: () => (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polyline points="15 18 9 12 15 6"/>
    </svg>
  ),
  ChevronRight: () => (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polyline points="9 18 15 12 9 6"/>
    </svg>
  ),
};

// ─── Library Manager ──────────────────────────────────────────────────────────

function ArtistRowIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M12 12c2.76 0 5-2.24 5-5s-2.24-5-5-5-5 2.24-5 5 2.24 5 5 5z" />
      <path d="M4 22c0-4.42 3.58-8 8-8s8 3.58 8 8" />
    </svg>
  );
}

function AlbumRowIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="9" />
      <circle cx="12" cy="12" r="2.5" />
      <path d="M12 3v4" />
    </svg>
  );
}

function SearchArtThumb({ src, alt, rounded, size = 32, fallback }: {
  src: string | null;
  alt: string;
  rounded?: boolean;
  size?: number;
  fallback: React.ReactNode;
}) {
  const [failed, setFailed] = useState(false);
  if (!src || failed) {
    return (
      <span style={{ ...S.quickIcon, width: size, height: size, justifyContent: 'center', background: 'color-mix(in srgb, var(--text) 6%, transparent)', borderRadius: rounded ? '50%' : 6, flexShrink: 0 }}>
        {fallback}
      </span>
    );
  }
  return (
    <img
      src={src}
      alt={alt}
      width={size}
      height={size}
      style={{ width: size, height: size, borderRadius: rounded ? '50%' : 6, objectFit: 'cover', flexShrink: 0 }}
      onError={() => setFailed(true)}
    />
  );
}

function OpenIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M7 17L17 7" />
      <path d="M8 7h9v9" />
    </svg>
  );
}

/** Sort Search Tracks is part of this module's public API. */
export function sortSearchTracks(tracks: Track[], field: SortField, order: SortOrder): Track[] {
  const direction = order === 'asc' ? 1 : -1;
  const sorted = [...tracks];
  sorted.sort((a, b) => {
    switch (field) {
      case 'year':
        return ((a.year ?? 0) - (b.year ?? 0)) * direction;
      case 'duration':
        return ((a.duration ?? 0) - (b.duration ?? 0)) * direction;
      case 'bitrate':
        return ((a.bitrate ?? 0) - (b.bitrate ?? 0)) * direction;
      case 'rating':
        return (((a.rating ?? 0) as number) - ((b.rating ?? 0) as number)) * direction;
      case 'artist':
        return (a.artist ?? '').localeCompare(b.artist ?? '') * direction;
      case 'album':
        return (a.album ?? '').localeCompare(b.album ?? '') * direction;
      case 'title':
      default:
        return (a.title ?? '').localeCompare(b.title ?? '') * direction;
    }
  });
  return sorted;
}

type SearchTrackField = 'title' | 'artist' | 'album' | 'genre' | 'year' | 'duration' | 'bitrate' | 'rating';

function TrackModal({
  track,
  onClose,
  onPlay,
  onQueue,
}: {
  track: Track;
  onClose: () => void;
  onPlay: () => void;
  onQueue: () => void;
}) {
  return (
    <div style={S.modalOverlay} onClick={onClose}>
      <div style={S.modal} onClick={(e) => e.stopPropagation()}>
        <div style={S.modalHeader}>
          <div>
            <div style={S.modalTitle}>{track.title || track.file_name}</div>
            <div style={S.modalSub}>{[track.artist, track.album, track.year].filter(Boolean).join(' · ') || 'Track details'}</div>
          </div>
          <button style={S.closeBtn} onClick={onClose} type="button">
            <Icon.X />
          </button>
        </div>
        <table style={S.metaTable}>
          <tbody>
            <tr><td style={S.metaLabel}>Artist</td><td>{track.artist || '–'}</td></tr>
            <tr><td style={S.metaLabel}>Album</td><td>{track.album || '–'}</td></tr>
            <tr><td style={S.metaLabel}>Genre</td><td>{track.genre || '–'}</td></tr>
            <tr><td style={S.metaLabel}>Year</td><td>{track.year || '–'}</td></tr>
            <tr><td style={S.metaLabel}>Duration</td><td>{fmt(track.duration)}</td></tr>
            <tr><td style={S.metaLabel}>Bitrate</td><td>{track.bitrate != null ? `${track.bitrate} kbps` : '–'}</td></tr>
            <tr><td style={S.metaLabel}>File</td><td style={{ wordBreak: 'break-all' }}>{track.file_name}</td></tr>
          </tbody>
        </table>
        <div style={{ display: 'flex', gap: 8, justifyContent: 'flex-end', marginTop: 16 }}>
          <button style={S.btnSecondary} onClick={onQueue} type="button">Queue</button>
          <button style={S.btnPrimary} onClick={onPlay} type="button">Play</button>
        </div>
      </div>
    </div>
  );
}

function SearchView({ libraries, playTrack, addToQueue, onOpenArtist, onOpenAlbum }: {
  libraries: Library[];
  playTrack: (track: Track, allTracks?: Track[]) => void;
  addToQueue: (track: Track) => void;
  onOpenArtist: (artist: Artist) => void;
  onOpenAlbum: (album: Album) => void;
}) {
  const [query, setQuery]         = useState('');
  const [libraryId, setLibraryId] = useState<ClientEntityId | undefined>();
  const [genre, setGenre]         = useState('');
  const [year, setYear]           = useState('');
  const [sonicFingerprintOnly, setSonicFingerprintOnly] = useState(false);
  const [sort, setSort]           = useState<SearchTrackField>('title');
  const [order, setOrder]         = useState<SortOrder>('asc');
  const [trackSortField, setTrackSortField] = useState<SearchTrackField>('title');
  const [trackSortDir, setTrackSortDir] = useState<SortOrder>('asc');
  const [page, setPage]           = useState(1);
  const [result, setResult]       = useState<SearchResult | null>(null);
  const [loading, setLoading]     = useState(false);
  const [genres, setGenres]       = useState<Genre[]>([]);
  const [selectedTrack, setSelectedTrack] = useState<Track | null>(null);
  const [hoveredTrackId, setHoveredTrackId] = useState<ClientEntityId | null>(null);
  const [searchFocused, setSearchFocused] = useState(false);
  const debounceRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const searchRequestSeqRef = useRef(0);

  useEffect(() => { api.genres().then(setGenres).catch(() => {}); }, []);

  const doSearch = useCallback(async (p = 1) => {
    const requestSeq = ++searchRequestSeqRef.current;
    setLoading(true);
    try {
      const res = await api.search({
        q: query, library_id: libraryId, genre: genre || undefined,
        year: year ? Number(year) : undefined, sort, order, page: p, limit: 100,
        search_mode: 'omni',
        mode: 'music',
        sonic_fingerprint_only: sonicFingerprintOnly || undefined,
      });
      if (requestSeq !== searchRequestSeqRef.current) return;
      setResult(res); setPage(p);
    } finally {
      if (requestSeq === searchRequestSeqRef.current) {
        setLoading(false);
      }
    }
  }, [
    query,
    libraryId,
    genre,
    year,
    sort,
    order,
    sonicFingerprintOnly,
  ]);

  useEffect(() => {
    clearTimeout(debounceRef.current);
    debounceRef.current = setTimeout(() => doSearch(1), 300);
    return () => clearTimeout(debounceRef.current);
  }, [doSearch]);

  const toggleSort = (field: SearchTrackField) => {
    if (sort === field) {
      const nextDir = order === 'asc' ? 'desc' : 'asc';
      setOrder(nextDir);
      setTrackSortDir(nextDir);
    } else {
      setSort(field);
      const nextDir = field === 'rating' ? 'desc' : 'asc';
      setOrder(nextDir);
      setTrackSortDir(nextDir);
    }
    setTrackSortField(field);
  };

  const SortIcon = ({ field }: { field: SearchTrackField }) => {
    if (trackSortField !== field) return null;
    return trackSortDir === 'asc' ? <Icon.ChevronUp /> : <Icon.ChevronDown />;
  };

  const cols: { label: string; field: SearchTrackField; style?: React.CSSProperties }[] = [
    { label: 'Title',  field: 'title',    style: { flex: 3 } },
    { label: 'Artist', field: 'artist',   style: { flex: 2 } },
    { label: 'Album',  field: 'album',    style: { flex: 2 } },
    { label: 'Genre',  field: 'genre',    style: { flex: 1 } },
    { label: 'Year',   field: 'year',     style: { width: 60 } },
    { label: 'Dur',    field: 'duration', style: { width: 75, textAlign: 'right' } },
    { label: 'Kbps',   field: 'bitrate',  style: { width: 55, textAlign: 'right' } },
  ];

  const onRateArtist = useCallback(async (artistId: ClientEntityId, rating: number | null) => {
    await api.setArtistRating(artistId, rating);
    setResult(prev => prev ? {
      ...prev,
      artists: prev.artists.map(a => a.id === artistId ? { ...a, rating } : a),
    } : prev);
  }, []);

  const onRateAlbum = useCallback(async (albumId: ClientEntityId, rating: number | null) => {
    await api.setAlbumRating(albumId, rating);
    setResult(prev => prev ? {
      ...prev,
      albums: prev.albums.map(al => al.id === albumId ? { ...al, rating } : al),
    } : prev);
  }, []);

  const onRateTrack = useCallback(async (trackId: ClientEntityId, rating: number | null) => {
    await api.setTrackRating(trackId, rating);
    setResult(prev => prev ? {
      ...prev,
      tracks: prev.tracks.map(t => t.id === trackId ? { ...t, rating } : t),
    } : prev);
  }, []);

  const totalPages = result ? Math.ceil(result.total / 100) : 1;
  const displayedArtists = useMemo(() => result?.artists ?? [], [result?.artists]);
  const displayedAlbums = useMemo(() => result?.albums ?? [], [result?.albums]);
  const displayedTopResults = result?.top_results ?? [];
  const displayedTracks = useMemo(() => {
    if (!result?.tracks) return [];
    return trackSortField === 'rating'
      ? sortSearchTracks(result.tracks, trackSortField, trackSortDir)
      : result.tracks;
  }, [result?.tracks, trackSortField, trackSortDir]);
  const hasArtists = displayedArtists.length > 0;
  const hasAlbums  = displayedAlbums.length > 0;
  const hasTopResults = displayedTopResults.length > 0;
  const showQuick  = query.trim().length > 0 && (hasTopResults || hasArtists || hasAlbums);

  const openTopResult = useCallback((item: NonNullable<SearchResult['top_results']>[number]) => {
    if (item.type === 'artist') {
      const artist = displayedArtists.find((candidate) => candidate.id === item.id);
      if (artist) onOpenArtist(artist);
      return;
    }
    if (item.type === 'album') {
      const album = displayedAlbums.find((candidate) => candidate.id === item.id);
      if (album) onOpenAlbum(album);
      return;
    }
    const track = displayedTracks.find((candidate) => candidate.id === item.id);
    if (track) playTrack(track, displayedTracks);
  }, [displayedAlbums, displayedArtists, displayedTracks, onOpenAlbum, onOpenArtist, playTrack]);
  const openArtistLink = useCallback((link: ArtistLink) => {
    api.artist(link.id).then(onOpenArtist).catch(() => {});
  }, [onOpenArtist]);

  return (
    <div
      data-ui-design="hybrid"
      style={{
        flex: 1,
        display: 'flex',
        flexDirection: 'column',
        minHeight: 0,
        ...hybridSearchStyles.root,
      }}
    >

      {/* ── Filter bar ── */}
      <CommandBar
        watermark="Search"
        style={hybridSearchStyles.filterBar}
        actions={(
          <button
            type="button"
            style={{
              padding: 0,
              width: 34,
              height: 34,
              flexShrink: 0,
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
              background: 'rgba(255,255,255,0.04)',
              color: 'var(--text)',
              border: '1px solid color-mix(in srgb, var(--border) 76%, transparent)',
              borderRadius: 999,
              cursor: 'pointer',
              fontSize: 16,
              fontFamily: 'inherit',
              fontWeight: 700,
              ...(sonicFingerprintOnly ? {
                color: 'var(--accent)',
                background: 'color-mix(in srgb, var(--accent) 15%, transparent)',
                border: '1px solid color-mix(in srgb, var(--accent) 50%, var(--border))',
              } : {}),
            }}
            onClick={() => setSonicFingerprintOnly(v => !v)}
            title="Show only tracks with Sonic Fingerprint (AI stem analysis)"
            aria-label="Filter by Sonic Fingerprint"
            aria-pressed={sonicFingerprintOnly}
          >
            ✦
          </button>
        )}
      >
        <div
          style={{
            ...S.searchWrap,
            ...S.commandSearchWrap,
            ...hybridSearchStyles.searchWrap,
            ...(searchFocused ? hybridSearchStyles.searchWrapFocused : {}),
          }}
        >
          <Icon.Search />
          <input style={S.searchInput} placeholder="Search titles, artists, albums..."
            data-global-search
            value={query} onChange={e => setQuery(e.target.value)}
            onFocus={() => setSearchFocused(true)}
            onBlur={() => setSearchFocused(false)}
            autoFocus />
          {query && <button type="button" aria-label="Clear search" style={S.clearBtn} onClick={() => setQuery('')}><Icon.X /></button>}
        </div>
        <select style={{ ...S.select, ...hybridSearchStyles.select, ...S.commandSelect, ...S.commandFiltersStart }} value={libraryId ?? ''} onChange={e => setLibraryId(e.target.value || undefined)}>
          <option value="">All Libraries</option>
          {libraries.map(l => <option key={l.id} value={l.id}>{l.name}</option>)}
        </select>
        <select style={{ ...S.select, ...hybridSearchStyles.select, ...S.commandSelect }} value={genre} onChange={e => setGenre(e.target.value)}>
          <option value="">All Genres</option>
          {genres.map(g => <option key={g.genre} value={g.genre}>{g.genre} ({g.track_count})</option>)}
        </select>
        <input style={{ ...S.select, ...hybridSearchStyles.select, width: 90, flexShrink: 0 }} placeholder="Year" value={year}
          onChange={e => setYear(e.target.value)} type="number" min="1900" max="2099" />
      </CommandBar>

      {/* ── Artists + Albums quick results ── */}
      {showQuick && (
        <div style={{ ...S.quickPanel, ...hybridSearchStyles.quickPanel }}>
          {hasTopResults && (
            <div style={{ ...S.quickSection, ...hybridSearchStyles.quickSection }}>
              <div style={S.quickSectionLabel}>Top Results</div>
              {displayedTopResults.map((item) => (
                <button type="button" key={`${item.type}-${item.id}`} style={{ ...S.quickRow, ...hybridSearchStyles.quickRow }} onClick={() => openTopResult(item)}>
                  <span style={S.quickIcon}>
                    {item.type === 'artist' ? <ArtistRowIcon /> : item.type === 'album' ? <AlbumRowIcon /> : <Icon.Music />}
                  </span>
                  <span style={S.quickName}>{item.title}</span>
                  <span style={S.quickMeta}>{item.subtitle || item.type}</span>
                  <span style={S.quickArrow}><OpenIcon /></span>
                </button>
              ))}
            </div>
          )}
          {hasArtists && (
            <div style={{ ...S.quickSection, ...hybridSearchStyles.quickSection }}>
              <div style={S.quickSectionLabel}>Artists</div>
              {displayedArtists.map(artist => (
                // A plain `role="button"` div, not a real `<button>`: StarRating renders its own
                // interactive `<button>` segments, and nesting a `<button>` inside a `<button>` is
                // invalid HTML (React warns "cannot be a descendant of" and it breaks assistive-tech
                // semantics) — this keeps the row's click/keyboard affordance without that nesting.
                <div
                  role="button"
                  tabIndex={0}
                  key={artist.id}
                  style={{ ...S.quickRow, ...hybridSearchStyles.quickRow, cursor: 'pointer' }}
                  onClick={() => onOpenArtist(artist)}
                  onKeyDown={e => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault();
                      onOpenArtist(artist);
                    }
                  }}
                >
                  <SearchArtThumb src={api.artistPhotoUrl(artist.id, 300)} alt="" rounded fallback={<ArtistRowIcon />} />
                  <span style={S.quickName}>{artist.name}</span>
                  <span style={S.quickMeta}>
                    {artist.album_count} {artist.album_count === 1 ? 'album' : 'albums'} · {artist.track_count} tracks
                  </span>
                  <span onClick={e => e.stopPropagation()} onMouseDown={e => e.stopPropagation()}>
                    <StarRating value={artist.rating ?? null} onChange={rating => onRateArtist(artist.id, rating)} ariaLabel={`${artist.name} artist rating`} size="compact" subdued={!artist.rating} />
                  </span>
                  <span style={S.quickArrow}><OpenIcon /></span>
                </div>
              ))}
            </div>
          )}
          {hasAlbums && (
            <div style={{ ...S.quickSection, ...hybridSearchStyles.quickSection }}>
              <div style={S.quickSectionLabel}>Albums</div>
              {displayedAlbums.map((album: Album) => (
                // See the artists row above: a `role="button"` div instead of a real `<button>`
                // so StarRating's own `<button>` segments don't end up nested inside another button.
                <div
                  role="button"
                  tabIndex={0}
                  key={album.id}
                  style={{ ...S.quickRow, ...hybridSearchStyles.quickRow, cursor: 'pointer' }}
                  onClick={() => onOpenAlbum(album)}
                  onKeyDown={e => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault();
                      onOpenAlbum(album);
                    }
                  }}
                >
                  <SearchArtThumb src={api.albumArtUrl(album.id, 300)} alt="" fallback={<AlbumRowIcon />} />
                  <span style={S.quickName}>{album.title}</span>
                  <span style={S.quickMeta}>
                    {[album.album_artist || album.artist, album.year].filter(Boolean).join(' · ')}
                    {album.track_count ? ` · ${album.track_count} tracks` : ''}
                  </span>
                  <span onClick={e => e.stopPropagation()} onMouseDown={e => e.stopPropagation()}>
                    <StarRating value={album.rating ?? null} onChange={rating => onRateAlbum(album.id, rating)} ariaLabel={`${album.title} album rating`} size="compact" subdued={!album.rating} />
                  </span>
                  <span style={S.quickArrow}><OpenIcon /></span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* ── Tracks section ── */}
      <div style={{ ...S.resultsMeta, ...hybridSearchStyles.resultsMeta }} aria-live="polite">
        <div style={S.resultsMetaRow}>
          {result != null && (
            <span style={S.muted}>
              {loading ? 'Loading…' : [
                displayedTopResults.length ? `${displayedTopResults.length} top result${displayedTopResults.length !== 1 ? 's' : ''}` : '',
                displayedArtists.length  ? `${displayedArtists.length} artist${displayedArtists.length !== 1 ? 's' : ''}` : '',
                displayedAlbums.length  ? `${displayedAlbums.length} album${displayedAlbums.length !== 1 ? 's' : ''}` : '',
                `${displayedTracks.length.toLocaleString()} track${displayedTracks.length !== 1 ? 's' : ''}`,
              ].filter(Boolean).join(' · ')}
              {result.total > 100 && ` · Page ${page} of ${totalPages}`}
            </span>
          )}
        </div>
      </div>

      {showQuick && (
        <div style={{ ...S.sectionDivider, ...hybridSearchStyles.sectionDivider }}>
          <span style={S.sectionDividerLabel}>Tracks</span>
        </div>
      )}

      <>
      <div style={{ ...S.tableHeader, ...hybridSearchStyles.tableHeader }}>
        <div style={{ ...S.thCell, width: 32, flexShrink: 0 }} />
        <div style={{ ...S.thCell, width: 32, flexShrink: 0 }} />
        {cols.map(col => (
          <div key={col.field} style={{ ...S.thCell, ...col.style }} onClick={() => toggleSort(col.field)}>
            {col.label} <SortIcon field={col.field} />
          </div>
        ))}
        <div style={{ ...S.thCell, width: 120, justifyContent: 'center' }} onClick={() => toggleSort('rating')}>
          Rating <SortIcon field="rating" />
        </div>
      </div>

      <div style={S.tableBody}>
        {!displayedTracks.length && !loading && (
          <div style={{ padding: '40px 20px', textAlign: 'center', color: 'var(--text-muted)' }}>
            {result != null ? 'No tracks found.' : 'Search your library above.'}
          </div>
        )}
        {displayedTracks.map((track: Track) => (
          <div key={track.id}
            style={{
              ...S.tableRow,
              ...hybridSearchStyles.tableRow,
              backgroundColor: hoveredTrackId === track.id
                ? 'color-mix(in srgb, var(--accent) 12%, transparent)'
                : 'transparent',
            }}
            onClick={() => playTrack(track, displayedTracks)}
            onMouseEnter={() => setHoveredTrackId(track.id)}
            onMouseLeave={() => setHoveredTrackId((prev) => (prev === track.id ? null : prev))}
          >
            <div style={{ ...S.tdCell, width: 32, flexShrink: 0 }}>
              <button style={S.playRowBtn} title="Play"
                onClick={e => { e.stopPropagation(); playTrack(track, displayedTracks); }}>
                <Icon.Play />
              </button>
            </div>
            <div style={{ ...S.tdCell, width: 32, flexShrink: 0 }}>
              <SearchArtThumb
                src={track.album_id != null ? api.albumArtUrl(track.album_id, 300) : null}
                alt=""
                size={28}
                fallback={<Icon.Music />}
              />
            </div>
            <div style={{ ...S.tdCell, flex: 3 }}><div style={S.trackTitle}>{track.title || track.file_name}</div></div>
            <div style={{ ...S.tdCell, flex: 2, color: 'var(--text-muted)', ...(track.artists?.length ? WRAP_LINKS : {}) }}>
              {track.artists?.length
                ? <ArtistLinks text={track.artist} artists={track.artists} onOpenArtist={openArtistLink} />
                : track.artist || '–'}
            </div>
            <div style={{ ...S.tdCell, flex: 2, color: 'var(--text-muted)' }}>{track.album || '–'}</div>
            <div style={{ ...S.tdCell, flex: 1, color: 'var(--text-muted)' }}>{track.genre || '–'}</div>
            <div style={{ ...S.tdCell, width: 60, color: 'var(--text-muted)' }}>{track.year || '–'}</div>
            <div style={{ ...S.tdCell, width: 75, textAlign: 'right', color: 'var(--text-muted)', fontVariantNumeric: 'tabular-nums' }}>{fmt(track.duration)}</div>
            <div style={{ ...S.tdCell, width: 55, textAlign: 'right', color: 'var(--text-muted)', fontVariantNumeric: 'tabular-nums' }}>
              {track.bitrate != null ? track.bitrate : '–'}
            </div>
            <div style={{ ...S.tdCell, width: 120, display: 'flex', justifyContent: 'center' }}
              onClick={e => e.stopPropagation()} onMouseDown={e => e.stopPropagation()}>
              <StarRating value={track.rating ?? null} onChange={rating => onRateTrack(track.id, rating)} ariaLabel={`${track.title || track.file_name} search rating`} size="compact" subdued={!track.rating} />
            </div>
            <div style={{ ...S.tdCell, width: 32, flexShrink: 0, display: 'flex', justifyContent: 'center' }}>
              <KebabButton
                target={{ kind: 'track', trackId: track.id, title: track.title || track.file_name }}
                callbacks={{ onPlay: () => playTrack(track, displayedTracks), onQueue: () => addToQueue(track) }}
                visible={hoveredTrackId === track.id}
              />
            </div>
          </div>
        ))}
      </div>
      </>

      {totalPages > 1 && (
        <div style={S.pagination}>
          <button style={S.pageBtn} disabled={page === 1} onClick={() => doSearch(page - 1)}>←</button>
          <span style={S.muted}>Page {page} / {totalPages}</span>
          <button style={S.pageBtn} disabled={page === totalPages} onClick={() => doSearch(page + 1)}>→</button>
        </div>
      )}

      {selectedTrack && (
        <TrackModal
          track={selectedTrack}
          onClose={() => setSelectedTrack(null)}
          onPlay={() => playTrack(selectedTrack, displayedTracks)}
          onQueue={() => addToQueue(selectedTrack)}
        />
      )}
    </div>
  );
}

// BrowseView moved to components/BrowseView.tsx

// ─── App Shell ────────────────────────────────────────────────────────────────

type View = 'home' | 'search' | 'browse' | 'settings' | 'playlists' | 'mixes' | 'activity' | 'recap';
type PlaybackMode = 'standard' | 'vinyl';
const VINYL_PLAYBACK_MODE_STORAGE_KEY = 'boogiebox.playback.vinyl.v1';
const VINYL_PREFS_STORAGE_KEY = 'boogiebox.playback.vinylPrefs.v1';
const SIDEBAR_COLLAPSED_STORAGE_KEY = 'boogiebox.sidebar.collapsed.v1';

function vinylPrefsKey(userId: EntityId) { return `${VINYL_PREFS_STORAGE_KEY}.u${userId}`; }

/** Vinyl on/off is a live playback toggle (from the album/player view), not a per-user preference. */
function getStoredPlaybackMode(): PlaybackMode {
  if (typeof window === 'undefined') return 'standard';
  try {
    const raw = window.localStorage.getItem(VINYL_PLAYBACK_MODE_STORAGE_KEY);
    if (!raw) return 'standard';
    const parsed = JSON.parse(raw) as Partial<{ playbackMode: PlaybackMode }>;
    return parsed.playbackMode === 'vinyl' ? 'vinyl' : 'standard';
  } catch {
    return 'standard';
  }
}

type VinylPrefs = {
  hardcore: boolean;
  needleDrop: boolean;
  analogFxDisabled: boolean;
  needleDropIntensity: number;
};

const DEFAULT_VINYL_PREFS: VinylPrefs = {
  hardcore: false,
  needleDrop: false,
  analogFxDisabled: false,
  needleDropIntensity: 0.65,
};

function getStoredVinylPrefs(userId: EntityId): VinylPrefs {
  const raw = safeLocalStorageGet(vinylPrefsKey(userId));
  if (!raw) return DEFAULT_VINYL_PREFS;
  try {
    const parsed = JSON.parse(raw) as Partial<VinylPrefs>;
    return {
      hardcore: parsed.hardcore === true,
      needleDrop: parsed.needleDrop === true,
      analogFxDisabled: parsed.analogFxDisabled === true,
      needleDropIntensity: Math.max(0, Math.min(1, Number.isFinite(parsed.needleDropIntensity) ? Number(parsed.needleDropIntensity) : 0.65)),
    };
  } catch {
    return DEFAULT_VINYL_PREFS;
  }
}

function saveVinylPrefsToStorage(prefs: VinylPrefs, userId: EntityId): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(vinylPrefsKey(userId), JSON.stringify(prefs));
  } catch {
    // Best effort only.
  }
}

function getStoredSidebarCollapsed(): boolean {
  if (typeof window === 'undefined') return false;
  try {
    return window.localStorage.getItem(SIDEBAR_COLLAPSED_STORAGE_KEY) === 'true';
  } catch {
    return false;
  }
}

/** App is part of this module's public API. */
export default function App() {
  const isMobileShell = useMobileShell();
  const initialHybridPreview = useMemo(
    () => parseHybridPreview(typeof window === 'undefined' ? '' : window.location.search),
    [],
  );
  const hybridPreviewActive = initialHybridPreview.enabled && !isMobileShell;
  const [hybridPreviewMode, setHybridPreviewMode] = useState<HybridThemeMode>(initialHybridPreview.mode);
  const [hybridThemeMode, setHybridThemeMode] = useState<HybridThemeMode>('dark');
  const chosenThemeMode = hybridPreviewActive ? hybridPreviewMode : hybridThemeMode;
  // Vintage restyles the desktop shell only: the mobile shell shows Dark instead.
  const activeHybridThemeMode = isMobileShell && chosenThemeMode === 'vintage' ? 'dark' : chosenThemeMode;
  const [vintageStyle, setVintageStyle] = useState<VintageStyle>(DEFAULT_VINTAGE_STYLE);
  const activeVintage = activeHybridThemeMode === 'vintage'
    ? getVintageStyle(vintageStyle)
    : null;
  const [currentUser, setCurrentUser] = useState<AuthUser | null | 'loading'>('loading');
  const [view, setView]         = useState<View>(() => hybridPreviewActive ? 'browse' : 'home');
  const [sidebarCollapsed, setSidebarCollapsed] = useState<boolean>(() => getStoredSidebarCollapsed());
  const [activeSidebarLibraryId, setActiveSidebarLibraryId] = useState<ClientEntityId | null>(null);
  const [browseResetRequest, setBrowseResetRequest] = useState<number | null>(null);
  const [playlistsResetRequest, setPlaylistsResetRequest] = useState<number | null>(null);
  const [mixesResetRequest, setMixesResetRequest] = useState<number | null>(null);
  const [hoveredSidebarLibraryId, setHoveredSidebarLibraryId] = useState<ClientEntityId | null>(null);
  // While Settings is open the left bar shows its section list (rendered into this element by SettingsPage).
  const [settingsSidebarSlot, setSettingsSidebarSlot] = useState<HTMLElement | null>(null);
  const [libraries, setLibraries] = useState<Library[]>([]);
  const [stats, setStats]       = useState<Stats | null>(null);
  const [homeRefreshKey, setHomeRefreshKey] = useState(0);
  const [ffmpegAvailable, setFfmpegAvailable] = useState<boolean | null>(null);
  const [setupRequired, setSetupRequired] = useState<boolean>(false);
  const [serverVersion, setServerVersion] = useState<string | null>(null);
  const [streamDirect, setStreamDirect] = useState(() => getStreamDirect());
  const [adaptiveAccentEnabled, setAdaptiveAccentEnabled] = useState<boolean>(true);
  // Vintage palettes are fixed: artwork-driven accents are ignored (the saved preference is kept).
  const effectiveAdaptiveAccent = adaptiveAccentEnabled && !activeVintage;
  const [hideCompilationOnlyArtists, setHideCompilationOnlyArtists] = useState<boolean>(true);
  const [playbackMode, setPlaybackMode] = useState<PlaybackMode>(() => getStoredPlaybackMode());
  const [vinylHardcore, setVinylHardcore] = useState<boolean>(() => DEFAULT_VINYL_PREFS.hardcore);
  const [vinylNeedleDrop, setVinylNeedleDrop] = useState<boolean>(() => DEFAULT_VINYL_PREFS.needleDrop);
  const [vinylAnalogFxDisabled, setVinylAnalogFxDisabled] = useState<boolean>(() => DEFAULT_VINYL_PREFS.analogFxDisabled);
  const [vinylNeedleDropIntensity, setVinylNeedleDropIntensity] = useState<number>(() => DEFAULT_VINYL_PREFS.needleDropIntensity);
  const [loudness, setLoudness] = useState<LoudnessPrefs>(DEFAULT_LOUDNESS_PREFS);
  // Loudness levelling is per-user and saved on the server; a pre-amp drag is saved once it settles.
  const loudnessSaveRef = useRef<{ updates: Record<string, string>; timer?: ReturnType<typeof setTimeout> }>({ updates: {} });
  const changeLoudness = useCallback((change: Partial<LoudnessPrefs>) => {
    setLoudness(prev => ({ ...prev, ...change }));
    const pending = loudnessSaveRef.current;
    if (change.mode != null) pending.updates.loudnessMode = change.mode;
    if (change.preampDb != null) pending.updates.loudnessPreampDb = String(change.preampDb);
    clearTimeout(pending.timer);
    pending.timer = setTimeout(() => {
      const updates = pending.updates;
      pending.updates = {};
      api.userSettings.update(updates).catch(() => {});
    }, change.mode != null ? 0 : 400);
  }, []);
  const [playerState, setPlayerState] = useState<PlayerState>({ queue: [], currentIndex: 0, isPlaying: false, playToken: 0 });
  const [settings, setSettings] = useState<AppSettings>(() => ({ ...DEFAULT_SETTINGS }));
  const [browseOpenAlbumRequest, setBrowseOpenAlbumRequest] =
    useState<{ album: Album; token: number } | null>(null);
  const [browseOpenArtistRequest, setBrowseOpenArtistRequest] =
    useState<{ artist: Artist; token: number } | null>(null);
  const [browseOpenGenreRequest, setBrowseOpenGenreRequest] =
    useState<{ genre: string; token: number } | null>(null);
  const [browseOpenSpecialRequest, setBrowseOpenSpecialRequest] =
    useState<{ special: BrowseSpecial; token: number } | null>(null);
  const [browseOpenAlbumsRequest, setBrowseOpenAlbumsRequest] = useState<{ token: number } | null>(null);
  const [openPlaylistRequest, setOpenPlaylistRequest] =
    useState<{ playlistId: EntityId; token: number } | null>(null);
  const [openMixesRequest, setOpenMixesRequest] =
    useState<{ playlistName: string; token: number } | null>(null);
  const [infoTrackId, setInfoTrackId] = useState<ClientEntityId | null>(null);
  const [soundsLikeRequest, setSoundsLikeRequest] = useState<SoundsLikeRequest | null>(null);
  const [journeyRequest, setJourneyRequest] = useState<JourneyRequest | null>(null);
  const [playbackSnapshot, setPlaybackSnapshot] = useState<PlaybackSnapshot | null>(null);
  const lastRecordedPlayKeyRef = useRef<string>('');
  const scrobbleTrackerRef = useRef(createScrobbleTracker());
  const localPositionRef = useRef(0);
  const [settingsSectionRequest, setSettingsSectionRequest] = useState<SettingsSectionRequest | null>(null);
  const isAdminUser = Boolean(currentUser && currentUser !== 'loading' && currentUser.role === 'admin');
  const openPlayOnSettings = useCallback(() => {
    setSettingsSectionRequest({ tab: 'advanced', anchor: 'advanced-play-on', token: Date.now() });
    setView('settings');
  }, []);
  const openAudioSettings = useCallback(() => {
    setSettingsSectionRequest({ tab: 'playback', anchor: 'user-audio-output', token: Date.now() });
    setView('settings');
  }, []);
  const openBackupSettings = useCallback(() => {
    setSettingsSectionRequest({ tab: 'advanced', anchor: 'advanced-backup', token: Date.now() });
    setView('settings');
  }, []);
  const setLocalPlayerState = useCallback((action: React.SetStateAction<PlayerState>, options?: { alreadyRecorded?: boolean }) => {
    // A Play On handoff continues a track the renderer already counted.
    if (options?.alreadyRecorded && typeof action !== 'function') {
      const current = action.queue[action.currentIndex];
      if (current) lastRecordedPlayKeyRef.current = `${action.playToken}:${action.currentIndex}:${current.id}`;
    }
    setPlayerState(action);
  }, []);
  const playOn = usePlayOn({
    enabled: currentUser !== 'loading' && currentUser !== null && !setupRequired,
    currentUserId: currentUser && currentUser !== 'loading' ? String(currentUser.id) : null,
    localState: playerState,
    setLocalState: setLocalPlayerState,
    getLocalPosition: () => localPositionRef.current,
    // The desktop shell navigates; the mobile Now Playing sheet opens its own settings panel instead.
    onOpenSettings: isAdminUser && !isMobileShell ? openPlayOnSettings : null,
    onOpenAudioSettings: isMobileShell ? null : openAudioSettings,
  });
  // This page (or the desktop app's own engine) plays: it records plays and scrobbles itself.
  const playsHere = playOn.target.kind !== 'renderer';
  // Shuffle and repeat live here so they are saved and restored with the queue.
  const [shuffleRepeat, setShuffleRepeat] = useState<{ shuffled: boolean; repeatMode: RepeatMode }>({ shuffled: false, repeatMode: 'off' });
  const setShuffled = useCallback((shuffled: boolean) => setShuffleRepeat((prev) => ({ ...prev, shuffled })), []);
  const setRepeatMode = useCallback((repeatMode: RepeatMode) => setShuffleRepeat((prev) => ({ ...prev, repeatMode })), []);
  const restoreSavedQueue = useCallback((state: PlayerState, restored: RestoredQueue) => {
    // Restored paused; the track was counted where it played.
    setLocalPlayerState(state, { alreadyRecorded: true });
    localPositionRef.current = restored.positionSec;
    setShuffleRepeat({ shuffled: restored.shuffled, repeatMode: restored.repeatMode });
  }, [setLocalPlayerState]);
  useQueuePersistence({
    userId: currentUser && currentUser !== 'loading' && !setupRequired ? String(currentUser.id) : null,
    playsHere,
    playerState,
    shuffled: shuffleRepeat.shuffled,
    repeatMode: shuffleRepeat.repeatMode,
    getPosition: () => localPositionRef.current,
    clientName: queueClientName({ mobile: isMobileShell, desktopApp: isTauriDesktop() }),
    onRestore: restoreSavedQueue,
  });
  const dispatchPlayerState = playOn.dispatch;
  const handlePlaybackSnapshot = useCallback((snapshot: PlaybackSnapshot) => {
    if (playsHere) {
      localPositionRef.current = snapshot.currentTime;
      // Scrobble once the track has played long enough (a speaker's session does this on the server).
      const track = snapshot.currentTrack;
      if (track && shouldRecordTrackPlay(track) && !isLiveTrack(track) && isLibraryTrackId(track.id)) {
        const due = scrobbleTrackerRef.current.observe(
          lastRecordedPlayKeyRef.current || null,
          String(track.id),
          track.duration ?? snapshot.duration,
          snapshot.currentTime,
          Date.now() / 1000,
        );
        if (due) api.scrobbleTrack(due.trackId, due.startedAt).catch(() => {});
      }
    }
    setPlaybackSnapshot(snapshot);
  }, [playsHere]);
  const handleMobilePlaybackPosition = useCallback((seconds: number) => {
    if (playsHere) localPositionRef.current = seconds;
  }, [playsHere]);
  const themeSaveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  // Apply the approved Hybrid foundation without overwriting saved Custom values.
  useEffect(() => mountHybridFont(), []);

  useEffect(() => {
    applyTheme(resolveHybridThemeSettings(settings, activeHybridThemeMode, vintageStyle));
    applyHybridSemanticTokens(getHybridSemanticTokens(settings, activeHybridThemeMode, vintageStyle));
    // Always written (or cleared) so vintage tokens never leak into Light/Dark/Custom.
    applyVintageTokens(activeVintage);
    return () => {
      applyHybridSemanticTokens(null);
      applyVintageTokens(null);
    };
  }, [activeHybridThemeMode, activeVintage, settings, vintageStyle]);

  useEffect(() => {
    if (activeVintage) void mountVintageFonts(activeVintage);
  }, [activeVintage]);

  const selectHybridPreviewMode = useCallback((mode: HybridThemeMode) => {
    setHybridPreviewMode(mode);
    if (typeof window === 'undefined') return;
    const url = new URL(window.location.href);
    url.searchParams.set('ui-preview-theme', mode);
    window.history.replaceState(window.history.state, '', `${url.pathname}${url.search}${url.hash}`);
  }, []);

  const selectHybridThemeMode = useCallback((mode: HybridThemeMode) => {
    setHybridThemeMode(mode);
    if (!currentUser || currentUser === 'loading') return;
    const userId = (currentUser as AuthUser).id;
    saveHybridThemeModeToStorage(mode, userId);
    api.userSettings.update({ uiThemeMode: mode }).catch(() => {});
  }, [currentUser]);

  const selectVintageStyle = useCallback((style: VintageStyle) => {
    setVintageStyle(style);
    if (!currentUser || currentUser === 'loading') return;
    const userId = (currentUser as AuthUser).id;
    saveVintageStyleToStorage(style, userId);
    api.userSettings.update({ uiVintageStyle: style }).catch(() => {});
  }, [currentUser]);

  // Per-user preferences are saved only when the user changes them (localStorage for instant load, server
  // for cross-browser sync). Saving from an effect would write the defaults over the saved values at sign-in.
  const changeSettings = useCallback((next: AppSettings) => {
    setSettings(next);
    if (!currentUser || currentUser === 'loading') return;
    saveThemeToStorage(next, (currentUser as AuthUser).id);
    if (themeSaveTimerRef.current) clearTimeout(themeSaveTimerRef.current);
    themeSaveTimerRef.current = setTimeout(() => {
      api.userSettings.update({ theme: JSON.stringify(extractThemeSettings(next)) }).catch(() => {});
    }, 1000);
  }, [currentUser]);

  const changeAdaptiveAccent = useCallback((enabled: boolean) => {
    setAdaptiveAccentEnabled(enabled);
    if (!currentUser || currentUser === 'loading') return;
    saveAdaptiveAccentToStorage(enabled, (currentUser as AuthUser).id);
    api.userSettings.update({ adaptiveAccent: String(enabled) }).catch(() => {});
  }, [currentUser]);

  // Vinyl on/off is a live playback toggle, shared across users on this device.
  useEffect(() => {
    if (typeof window === 'undefined') return;
    try {
      window.localStorage.setItem(VINYL_PLAYBACK_MODE_STORAGE_KEY, JSON.stringify({ playbackMode }));
    } catch {
      // Best effort only.
    }
  }, [playbackMode]);

  // Track Info popup: the kebab menu's "Info" action fires this from wherever a
  // track row is rendered (search, album, playlist, ...), so a single listener
  // here owns the popup instead of threading state through every call site.
  useEffect(() => {
    const onTrackInfo = (e: Event) => {
      const { trackId } = (e as CustomEvent).detail as { trackId: ClientEntityId };
      setInfoTrackId(trackId);
    };
    window.addEventListener(TRACK_INFO_EVENT, onTrackInfo);
    return () => window.removeEventListener(TRACK_INFO_EVENT, onTrackInfo);
  }, []);

  // "Sounds Like This" / Sound Radio: any track surface fires the event; this panel answers it on both shells.
  useEffect(() => {
    const onSoundsLike = (e: Event) => {
      setSoundsLikeRequest({ ...(e as CustomEvent<SoundsLikeRequest>).detail });
    };
    window.addEventListener(SOUNDS_LIKE_EVENT, onSoundsLike);
    return () => window.removeEventListener(SOUNDS_LIKE_EVENT, onSoundsLike);
  }, []);

  // Sound journeys: same pattern, one panel for both shells.
  useEffect(() => {
    const onJourney = (e: Event) => {
      setJourneyRequest({ ...(e as CustomEvent<JourneyRequest>).detail });
    };
    window.addEventListener(JOURNEY_EVENT, onJourney);
    return () => window.removeEventListener(JOURNEY_EVENT, onJourney);
  }, []);

  // Vinyl mode preferences (hardcore/needle-drop/analog FX) are per-user.
  const changeVinylPrefs = (change: Partial<VinylPrefs>) => {
    const prefs: VinylPrefs = {
      hardcore: vinylHardcore,
      needleDrop: vinylNeedleDrop,
      analogFxDisabled: vinylAnalogFxDisabled,
      needleDropIntensity: vinylNeedleDropIntensity,
      ...change,
    };
    setVinylHardcore(prefs.hardcore);
    setVinylNeedleDrop(prefs.needleDrop);
    setVinylAnalogFxDisabled(prefs.analogFxDisabled);
    setVinylNeedleDropIntensity(prefs.needleDropIntensity);
    if (!currentUser || currentUser === 'loading') return;
    saveVinylPrefsToStorage(prefs, (currentUser as AuthUser).id);
    api.userSettings.update({
      vinylHardcore: String(prefs.hardcore),
      vinylNeedleDrop: String(prefs.needleDrop),
      vinylAnalogFxDisabled: String(prefs.analogFxDisabled),
      vinylNeedleDropIntensity: String(prefs.needleDropIntensity),
    }).catch(() => {});
  };

  // Favourites (hearts) belong to the signed-in user.
  const favouritesUserId = currentUser && currentUser !== 'loading' ? String(currentUser.id) : null;
  useEffect(() => {
    if (favouritesUserId) void favouritesStore.load(true);
    else favouritesStore.reset();
  }, [favouritesUserId]);

  useEffect(() => {
    if (typeof document === 'undefined' || typeof window === 'undefined') return;
    const serverName = window.location.hostname?.trim() || 'localhost';
    document.title = `BoogieBox - ${serverName}`;
  }, []);

  useEffect(() => {
    if (typeof window === 'undefined') return;
    try {
      window.localStorage.setItem(SIDEBAR_COLLAPSED_STORAGE_KEY, sidebarCollapsed ? 'true' : 'false');
    } catch {
      // Best effort only.
    }
  }, [sidebarCollapsed]);

  // Check auth and setup state on startup
  useEffect(() => {
    api.auth.me().then(user => setCurrentUser(user)).catch(() => setCurrentUser(null));
    api.systemStatus().then(s => { setSetupRequired(s.setupRequired ?? false); if (s.version) setServerVersion(s.version); }).catch(() => {});
  }, []);

  // Load user-specific theme and shared server settings when user changes.
  useEffect(() => {
    if (!currentUser || currentUser === 'loading') return;
    const userId = (currentUser as AuthUser).id;
    // Apply localStorage immediately to avoid flash, then override with server (cross-browser source of truth).
    setSettings(prev => ({ ...DEFAULT_SETTINGS, ...prev, ...(getStoredTheme(userId) ?? {}) }));
    setAdaptiveAccentEnabled(getStoredAdaptiveAccentEnabled(userId));
    setHybridThemeMode(getStoredHybridThemeMode(userId) ?? 'dark');
    setVintageStyle(getStoredVintageStyle(userId) ?? DEFAULT_VINTAGE_STYLE);
    const storedVinylPrefs = getStoredVinylPrefs(userId);
    setVinylHardcore(storedVinylPrefs.hardcore);
    setVinylNeedleDrop(storedVinylPrefs.needleDrop);
    setVinylAnalogFxDisabled(storedVinylPrefs.analogFxDisabled);
    setVinylNeedleDropIntensity(storedVinylPrefs.needleDropIntensity);
    api.userSettings.get().then(userSettings => {
      if (userSettings.theme) {
        const serverTheme = parseThemeSettings(userSettings.theme);
        if (serverTheme) {
          setSettings(prev => ({ ...DEFAULT_SETTINGS, ...prev, ...serverTheme }));
          saveThemeToStorage({ ...DEFAULT_SETTINGS, ...serverTheme } as AppSettings, userId);
        }
      }
      if (userSettings.adaptiveAccent !== undefined) {
        const val = userSettings.adaptiveAccent !== 'false';
        setAdaptiveAccentEnabled(val);
        saveAdaptiveAccentToStorage(val, userId);
      }
      if (userSettings.hideCompilationOnlyArtists !== undefined) {
        setHideCompilationOnlyArtists(userSettings.hideCompilationOnlyArtists !== 'false');
      }
      setLoudness({
        mode: parseLoudnessMode(userSettings.loudnessMode),
        preampDb: parseLoudnessPreamp(userSettings.loudnessPreampDb),
      });
      const serverHybridThemeMode = parseHybridThemeMode(userSettings.uiThemeMode);
      if (serverHybridThemeMode) {
        setHybridThemeMode(serverHybridThemeMode);
        saveHybridThemeModeToStorage(serverHybridThemeMode, userId);
      }
      const serverVintageStyle = parseVintageStyle(userSettings.uiVintageStyle);
      if (serverVintageStyle) {
        setVintageStyle(serverVintageStyle);
        saveVintageStyleToStorage(serverVintageStyle, userId);
      }
      if (
        userSettings.vinylHardcore !== undefined
        || userSettings.vinylNeedleDrop !== undefined
        || userSettings.vinylAnalogFxDisabled !== undefined
        || userSettings.vinylNeedleDropIntensity !== undefined
      ) {
        const serverVinylPrefs: VinylPrefs = {
          hardcore: userSettings.vinylHardcore === 'true',
          needleDrop: userSettings.vinylNeedleDrop === 'true',
          analogFxDisabled: userSettings.vinylAnalogFxDisabled === 'true',
          needleDropIntensity: Math.max(0, Math.min(1, Number(userSettings.vinylNeedleDropIntensity) || 0.65)),
        };
        setVinylHardcore(serverVinylPrefs.hardcore);
        setVinylNeedleDrop(serverVinylPrefs.needleDrop);
        setVinylAnalogFxDisabled(serverVinylPrefs.analogFxDisabled);
        setVinylNeedleDropIntensity(serverVinylPrefs.needleDropIntensity);
        saveVinylPrefsToStorage(serverVinylPrefs, userId);
      }
    }).catch(() => {});
    api.playbackSettings().then(shared => {
      setSettings(prev => ({
        ...prev,
        ...(shared.transcodeQuality != null ? { transcodeQuality: shared.transcodeQuality } : {}),
        ...(shared.replayGainEnabled != null ? { replayGainEnabled: shared.replayGainEnabled } : {}),
      }));
    }).catch(() => {});
  }, [currentUser]);

  const playTrack = (track: Track, allTracks?: Track[], source?: QueueSource) => {
    const queue = allTracks ?? [track];
    const idx = Math.max(0, queue.findIndex(t => t.id === track.id));
    if (playbackMode === 'vinyl') {
      setPlaybackMode('standard');
    }
    dispatchPlayerState(prev => ({
      queue, currentIndex: idx, isPlaying: true, playToken: prev.playToken + 1,
      queueSource: source ?? { type: 'single', id: track.id },
    }));
  };

  const playAlbumInVinylMode = useCallback((tracks: Track[], albumId: ClientEntityId) => {
    if (!tracks.length) return;
    setPlaybackMode('vinyl');
    dispatchPlayerState(prev => ({
      queue: tracks,
      currentIndex: 0,
      isPlaying: true,
      playToken: prev.playToken + 1,
      queueSource: { type: 'album', id: albumId },
    }));
  }, [dispatchPlayerState]);

  const startLibraryRadio = useCallback(async (libraryId: ClientEntityId): Promise<void> => {
    const response = await api.libraryRadioTracks({ library_id: libraryId, limit: 200 });
    const queue = response.tracks ?? [];
    if (!queue.length) return;
    if (playbackMode === 'vinyl') setPlaybackMode('standard');
    dispatchPlayerState((prev) => ({
      queue,
      currentIndex: 0,
      isPlaying: true,
      playToken: prev.playToken + 1,
      queueSource: { type: 'library', id: libraryId },
    }));
  }, [dispatchPlayerState, playbackMode]);

  useEffect(() => {
    // On a renderer the server records plays itself.
    if (!playsHere) return;
    const current = playerState.queue[playerState.currentIndex];
    if (!shouldRecordTrackPlay(current)) return;
    const key = `${playerState.playToken}:${playerState.currentIndex}:${current.id}`;
    if (lastRecordedPlayKeyRef.current === key) return;
    lastRecordedPlayKeyRef.current = key;
    const recorded = playOn.target.kind === 'native'
      ? api.markTrackPlayed(current.id, nativeClient())
      : api.markTrackPlayed(current.id);
    recorded.catch(() => {});
  }, [playsHere, playOn.target.kind, playerState.playToken, playerState.currentIndex, playerState.queue]);

  // Radio plays in this browser or the desktop app's engine (speakers get library tracks, not station relays).
  const playRadioStation = (station: RadioStation) => {
    if (!playsHere) {
      playOn.notify({
        text: 'Radio plays in this browser',
        tone: 'muted',
        action: { label: 'Use this browser', run: () => playOn.selectTarget({ kind: 'local' }) },
      });
      return;
    }
    const track = radioStationTrack(station);
    playTrack(track, [track], { type: 'station', id: station.id });
  };
  const playingStationId = playbackSnapshot?.currentTrack && isRadioTrackId(playbackSnapshot.currentTrack.id)
    ? String(playbackSnapshot.currentTrack.id).slice('radio:'.length)
    : null;

  const addToQueue = (track: Track) =>
    dispatchPlayerState(prev => {
      if (playbackMode === 'vinyl') return prev;
      return { ...prev, queue: [...prev.queue, track] };
    });
  // A steering pill changed the playlist the queue came from, and the user asked to follow it.
  const replaceUpcoming = (playlistId: ClientEntityId, tracks: Track[]) =>
    dispatchPlayerState(prev => withUpcoming(prev, playlistId, tracks));
  const nowPlayingTrack = playOn.playerState.queue[playOn.playerState.currentIndex] ?? null;

  const openArtistFromPlayer = useCallback(async (artistName: string) => {
    const normalized = normalizeArtistLookupName(artistName);
    if (!normalized) return;
    try {
      const artists = await api.artists();
      const matchedArtist = findArtistByName(artists, artistName);
      if (!matchedArtist) return;
      setBrowseOpenArtistRequest({ artist: matchedArtist, token: Date.now() });
      setView('browse');
    } catch {
      // Ignore lookup failures from player shortcut navigation.
    }
  }, []);

  // A credited artist (a link in a track's artists, Track Info, the Now Playing chooser).
  const openArtistById = useCallback(async (artistId: ClientEntityId, name: string) => {
    let artist: Artist = { id: artistId, name, track_count: 0, album_count: 0 };
    try {
      artist = await api.artist(artistId);
    } catch {
      // Open with what we know; the page loads its albums by id either way.
    }
    setBrowseOpenArtistRequest({ artist, token: Date.now() });
    setView('browse');
  }, []);

  const openAlbumFromPlayer = useCallback(async (albumTitle: string, artistName?: string | null) => {
    const normalizedTitle = normalizeAlbumLookupTitle(albumTitle);
    if (!normalizedTitle) return;
    try {
      const albums = await api.albums({ group_by: 'album_artist' });
      const matchedAlbum = findAlbumByName(albums, albumTitle, artistName);
      if (!matchedAlbum) return;
      setBrowseOpenAlbumRequest({ album: matchedAlbum, token: Date.now() });
      setView('browse');
    } catch {
      // Ignore lookup failures from player shortcut navigation.
    }
  }, []);

  const refresh = useCallback(async () => {
    const [libsRes, statsRes, sysRes] = await Promise.allSettled([
      api.libraries.list(), api.stats(), api.systemStatus(),
    ]);
    const libs = fulfilledValue(libsRes);
    const st = fulfilledValue(statsRes);
    const sys = fulfilledValue(sysRes);
    if (libs) setLibraries(libs);
    if (st) setStats(st);
    setHomeRefreshKey((prev) => prev + 1);
    if (sys) {
      setFfmpegAvailable(sys.ffmpegAvailable);
      setSetupRequired(sys.setupRequired ?? false);
      if (sys.version) setServerVersion(sys.version);
    }
  }, []);

  useEffect(() => { refresh(); }, [refresh]);

  // Keep the library counters live during background scans. Stats are refreshed on
  // their own (not via `refresh`) so scan progress does not reset the Home widgets.
  const { activeJobs: activeScanJobs, refresh: refreshScanActivity } = useScanActivityRefresh(useCallback(async () => {
    const st = await api.stats();
    setStats(st);
  }, []));
  const { status: deepAnalysisStatus, refresh: refreshDeepAnalysisStatus } = useDeepAnalysisStatus(
    Boolean(currentUser && currentUser !== 'loading' && !isMobileShell),
  );

  // Admin Activity page: one live feed shared by the nav badge, the sidebar indicator and the page (desktop only).
  const signedIn = Boolean(currentUser && currentUser !== 'loading');
  const activityFeed = useActivityFeed(isAdminUser && !isMobileShell && !setupRequired);
  const activityActive = activeCount(activityFeed.snapshot?.totals);
  // Every desktop web player reports its position so admins see real progress and pauses.
  useWebPlayerHeartbeat(
    isMobileShell ? null : playbackSnapshot,
    signedIn && !isMobileShell && !setupRequired && playsHere,
  );
  useEffect(() => {
    if (view === 'activity' && (!isAdminUser || isMobileShell) && currentUser !== 'loading') setView('home');
  }, [view, isAdminUser, isMobileShell, currentUser]);

  const navItems: { id: View; label: string; icon: React.ReactNode; badge?: number }[] = [
    { id: 'home',         label: 'Home',         icon: <Icon.Home /> },
    { id: 'search',       label: 'Search',       icon: <Icon.Search /> },
    { id: 'browse',       label: 'Browse Music', icon: <Icon.Browse /> },
    { id: 'playlists',    label: 'Playlists',    icon: <Icon.Playlist /> },
    { id: 'mixes',        label: 'Mixes',        icon: <Icon.Mixes /> },
    ...(isAdminUser
      ? [{ id: 'activity' as View, label: 'Activity', icon: <ActivityIcon />, badge: activityActive }]
      : []),
    { id: 'settings',     label: 'Settings',     icon: <Icon.Settings /> },
  ];
  // One look for every row of the left bar, so Settings' drilled-in list matches the app menu.
  const sidebarRowStyles: SidebarRowStyles = {
    row: {
      ...S.navItem,
      ...hybridShellStyles.navItem,
      ...(sidebarCollapsed ? S.navItemCollapsed : {}),
      ...(activeVintage && !sidebarCollapsed ? activeVintage.styles.navItem : {}),
    },
    rowActive: {
      ...S.navItemActive,
      ...hybridShellStyles.navItemActive,
      ...(activeVintage
        ? (sidebarCollapsed ? activeVintage.styles.navItemActiveCollapsed : activeVintage.styles.navItemActive)
        : {}),
    },
    groupLabel: { ...S.sidebarSectionLabel, ...(activeVintage ? activeVintage.styles.sectionLabel : {}) },
  };

  const handleLogout = async () => {
    await api.auth.logout().catch(() => {});
    setCurrentUser(null);
  };

  const clearSidebarLibrarySelection = useCallback(() => {
    setActiveSidebarLibraryId(null);
  }, []);
  const activeSidebarLibrary = activeSidebarLibraryId != null
    ? libraries.find((library) => library.id === activeSidebarLibraryId) ?? null
    : null;
  const activeSidebarLibraryType = activeSidebarLibrary?.library_type ?? 'music';

  const openView = useCallback((nextView: View) => {
    if (nextView === 'browse') {
      setActiveSidebarLibraryId(null);
      setBrowseResetRequest(Date.now());
    } else {
      clearSidebarLibrarySelection();
    }
    if (nextView === 'playlists') {
      setPlaylistsResetRequest(Date.now());
    }
    if (nextView === 'mixes') {
      setMixesResetRequest(Date.now());
    }
    setView(nextView);
  }, [clearSidebarLibrarySelection]);

  const openLibraryBrowse = useCallback((libraryId: ClientEntityId) => {
    setActiveSidebarLibraryId(libraryId);
    setBrowseResetRequest(Date.now());
    setView('browse');
  }, []);

  const [transportControls, setTransportControls] = useState<PlayerTransportControls | null>(null);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const restoreOverlay = useRestoreOverlay();
  const backupHealth = useBackupHealth(isAdminUser && !isMobileShell && !setupRequired && view !== 'settings');
  const { status: updateStatus, skip: skipUpdate } = useUpdateStatus(isAdminUser && !isMobileShell && !setupRequired && view !== 'settings');
  const desktopAppVersion = useDesktopAppVersion();
  const pendingUpdate = describeUpdateNotice(updateStatus, desktopAppVersion);
  const updateNotice = pendingUpdate && !isUpdateSkipped(pendingUpdate, updateStatus?.skippedVersion) ? pendingUpdate : null;
  const focusSearch = useCallback(() => {
    const input = document.querySelector<HTMLInputElement>('[data-global-search]');
    if (input) input.focus();
    else openView('search');
  }, [openView]);
  usePlayerShortcuts(signedIn && !isMobileShell && !setupRequired && transportControls ? {
    togglePlay: transportControls.togglePlay,
    seekBack: () => transportControls.seekBy(-SHORTCUT_SEEK_SECONDS),
    seekForward: () => transportControls.seekBy(SHORTCUT_SEEK_SECONDS),
    previous: transportControls.previous,
    next: transportControls.next,
    volumeUp: () => transportControls.nudgeVolume(SHORTCUT_VOLUME_STEP),
    volumeDown: () => transportControls.nudgeVolume(-SHORTCUT_VOLUME_STEP),
    mute: transportControls.toggleMute,
    search: focusSearch,
    help: () => setShortcutsOpen(true),
  } : null);

  // A restore takes the whole window, signed in or not.
  if (restoreOverlay) return <RestoreScreen overlay={restoreOverlay} />;

  // Auth gate
  if (currentUser === 'loading') return null;
  if (setupRequired) {
    return <SetupView onComplete={() => { setSetupRequired(false); refresh(); }} />;
  }
  if (currentUser === null) {
    return <LoginScreen onLogin={user => { setCurrentUser(user); refresh(); }} />;
  }

  if (isMobileShell) {
    return (
      <PlayOnContext.Provider value={playOn}>
      <React.Suspense fallback={null}>
      <MobileApp
        currentUser={currentUser as AuthUser}
        libraries={libraries}
        stats={stats}
        settings={settings}
        hybridThemeMode={activeHybridThemeMode}
        adaptiveAccentEnabled={adaptiveAccentEnabled}
        hideCompilationOnlyArtists={hideCompilationOnlyArtists}
        ffmpegAvailable={ffmpegAvailable}
        playbackMode={playbackMode}
        vinylHardcore={vinylHardcore}
        vinylNeedleDrop={vinylNeedleDrop}
        vinylAnalogFxDisabled={vinylAnalogFxDisabled}
        vinylNeedleDropIntensity={vinylNeedleDropIntensity}
        loudness={loudness}
        onLoudnessChange={changeLoudness}
        playerState={playOn.playerState}
        playbackSnapshot={playbackSnapshot}
        openPlaylistId={openPlaylistRequest?.playlistId ?? null}
        onPlaybackStateChange={dispatchPlayerState}
        onPlaybackPosition={handleMobilePlaybackPosition}
        onPlayTrack={playTrack}
        onAddToQueue={addToQueue}
        onReplaceUpcoming={replaceUpcoming}
        onPlayRadioStation={playRadioStation}
        onConsumeOpenPlaylist={() => setOpenPlaylistRequest(null)}
        onSettingsChange={changeSettings}
        onHybridThemeModeChange={selectHybridThemeMode}
        onAdaptiveAccentEnabledChange={changeAdaptiveAccent}
        onPlaybackModeChange={setPlaybackMode}
        onVinylHardcoreChange={(hardcore) => changeVinylPrefs({ hardcore })}
        onVinylNeedleDropChange={(needleDrop) => changeVinylPrefs({ needleDrop })}
        onVinylAnalogFxDisabledChange={(analogFxDisabled) => changeVinylPrefs({ analogFxDisabled })}
        onVinylNeedleDropIntensityChange={(needleDropIntensity) => changeVinylPrefs({ needleDropIntensity })}
      />
      </React.Suspense>
      {soundsLikeRequest && (
        <SoundsLikePanel
          request={soundsLikeRequest}
          variant="sheet"
          onPlay={(tracks, start, source) => playTrack(start, tracks, source)}
          onClose={() => setSoundsLikeRequest(null)}
        />
      )}
      {journeyRequest && (
        <JourneyPanel
          request={journeyRequest}
          variant="sheet"
          queue={playOn.playerState.queue.slice(playOn.playerState.currentIndex + 1)}
          onPlay={(tracks, start, source) => playTrack(start, tracks, source)}
          onQueue={(tracks) => tracks.forEach(addToQueue)}
          onClose={() => setJourneyRequest(null)}
        />
      )}
      </PlayOnContext.Provider>
    );
  }

  return (
    <PlayOnContext.Provider value={playOn}>
    <VintageStyleContext.Provider value={activeVintage}>
    <div
      data-ui-design="hybrid"
      data-ui-theme={activeHybridThemeMode}
      data-ui-preview={hybridPreviewActive ? 'hybrid' : undefined}
      data-ui-preview-theme={hybridPreviewActive ? hybridPreviewMode : undefined}
      style={{ ...S.root, ...hybridShellStyles.root }}
    >
      {hybridPreviewActive && (
        <div style={hybridShellStyles.previewBar} aria-label="Hybrid preview controls">
          <span style={hybridShellStyles.previewLabel}>Hybrid preview</span>
          <div style={hybridShellStyles.previewModes} role="group" aria-label="Preview theme">
            {HYBRID_THEME_MODES.map((mode) => (
              <button
                key={mode}
                type="button"
                aria-pressed={hybridPreviewMode === mode}
                style={{
                  ...hybridShellStyles.previewMode,
                  ...(hybridPreviewMode === mode ? hybridShellStyles.previewModeActive : {}),
                }}
                onClick={() => selectHybridPreviewMode(mode)}
              >
                {THEME_MODE_LABELS[mode]}
              </button>
            ))}
          </div>
          <a
            href={getClassicPreviewHref(window.location.href)}
            style={hybridShellStyles.classicLink}
          >
            Exit preview
          </a>
        </div>
      )}
      {activeVintage && (
        <div aria-hidden="true" data-vintage-stripes style={S.vintageStripeBand}>
          {activeVintage.stripes.map((color) => (
            <div key={color} style={{ ...S.vintageStripe, backgroundColor: color }} />
          ))}
        </div>
      )}
      {/* Body row: sidebar + main */}
      <div style={S.body}>
        {/* Sidebar */}
        <aside style={{
          ...S.sidebar,
          ...hybridShellStyles.sidebar,
          ...(activeVintage ? activeVintage.styles.sidebar : {}),
          ...(view === 'settings' ? S.sidebarSettings : {}),
          ...(sidebarCollapsed ? S.sidebarCollapsed : {}),
        }}>
          <div
            style={{
              ...S.logo,
              ...hybridShellStyles.logo,
              ...(sidebarCollapsed ? S.logoCollapsed : {}),
            }}
            title={`BoogieBox v${serverVersion ?? APP_VERSION}`}
          >
            <BoogieBoxLogo size={40} style={S.logoMark} />
            {updateNotice && (
              <UpdateIndicator notice={updateNotice} collapsed={sidebarCollapsed} onSkip={skipUpdate} />
            )}
            {!sidebarCollapsed && (
              <div>
                <div style={activeVintage ? activeVintage.styles.logoText : undefined}>BoogieBox</div>
                <div style={S.logoMetaRow}>
                  <span style={S.logoVersion}>v{serverVersion ?? APP_VERSION}</span>
                  <a
                    href="https://ko-fi.com/yronnen"
                    target="_blank"
                    rel="noreferrer"
                    aria-label="Support BoogieBox on Ko-fi"
                    title="Support BoogieBox on Ko-fi"
                    style={S.logoKofiLink}
                  >
                    <img src="/kofi_symbol.png" alt="" aria-hidden="true" style={S.logoKofiImage} />
                  </a>
                </div>
              </div>
            )}
          </div>
          <button
            type="button"
            aria-label={sidebarCollapsed ? 'Expand left menu' : 'Collapse left menu'}
            title={sidebarCollapsed ? 'Expand menu' : 'Collapse menu'}
            style={{ ...S.sidebarToggle, ...(sidebarCollapsed ? S.sidebarToggleCollapsed : {}) }}
            onClick={() => setSidebarCollapsed((collapsed) => !collapsed)}
          >
            {sidebarCollapsed ? <Icon.ChevronRight /> : <Icon.ChevronLeft />}
          </button>
          <nav style={{ ...S.nav, ...(sidebarCollapsed ? S.navCollapsed : {}) }}>
            {view === 'settings' && <div ref={setSettingsSidebarSlot} />}
            {view !== 'settings' && navItems.map(({ id, label, icon, badge }) => {
              const isActive = view === id || (id === 'home' && view === 'recap');
              return (
                <button
                  key={id}
                  type="button"
                  aria-current={isActive ? 'page' : undefined}
                  aria-label={label}
                  title={label}
                  style={{ ...sidebarRowStyles.row, ...(isActive ? sidebarRowStyles.rowActive : {}) }}
                  onClick={() => openView(id)}
                >
                  {icon}
                  {!sidebarCollapsed && label}
                  {!sidebarCollapsed && badge ? (
                    <span style={S.navBadge} aria-label={`${badge} active`}>{badge > 99 ? '99+' : badge}</span>
                  ) : null}
                </button>
              );
            })}
            {view !== 'settings' && <div style={S.sidebarSection}>
              {!sidebarCollapsed && <div style={sidebarRowStyles.groupLabel}>Libraries</div>}
              <div style={S.libraryList}>
                {libraries.length === 0 ? (
                  !sidebarCollapsed && <div style={S.libraryEmpty}>No libraries yet</div>
                ) : (
                  libraries.map((library) => {
                    const isActive = view === 'browse' && activeSidebarLibraryId === library.id;
                    const runningScan = activeScanJobs.find(
                      (job) => job.library_id === library.id && job.status === 'running',
                    );
                    const isAdmin = currentUser.role === 'admin';
                    const canManageLibraries = isAdmin || currentUser.canManageLibraries;
                    const actions: ContextMenuAction[] = [
                      {
                        id: 'library-radio',
                        label: 'Play library radio',
                        icon: 'play',
                        disabled: library.track_count === 0,
                        onSelect: () => startLibraryRadio(library.id),
                      },
                      {
                        id: runningScan ? 'cancel-scan' : 'scan-library',
                        label: runningScan ? 'Cancel scan' : 'Scan library',
                        icon: runningScan ? 'cancel' : 'scan',
                        dividerBefore: true,
                        disabled: runningScan ? !isAdmin : !canManageLibraries,
                        onSelect: async () => {
                          if (runningScan) await api.admin.cancelScanJob(runningScan.id);
                          else await api.libraries.scan(library.id);
                          await refreshScanActivity();
                        },
                      },
                      {
                        id: 'deep-analysis',
                        label: 'Run deep analysis',
                        icon: 'deep-analysis',
                        disabled: !isAdmin,
                        onSelect: async () => {
                          await api.boogiemix.queueLibraryDeepAnalysis(library.id);
                          await refreshDeepAnalysisStatus();
                        },
                      },
                    ];
                    return (
                      <div
                        key={library.id}
                        style={{ ...S.libraryNavRow, ...(sidebarCollapsed ? S.libraryNavRowCollapsed : {}) }}
                        onMouseEnter={() => setHoveredSidebarLibraryId(library.id)}
                        onMouseLeave={() => setHoveredSidebarLibraryId(null)}
                      >
                        <button
                          type="button"
                          aria-pressed={isActive}
                          aria-label={library.name}
                          style={{
                            ...S.libraryNavItem,
                            ...(activeVintage ? activeVintage.styles.libraryItem : {}),
                            ...(sidebarCollapsed ? S.libraryNavItemCollapsed : {}),
                            ...(isActive ? S.libraryNavItemActive : {}),
                            ...(isActive && activeVintage ? activeVintage.styles.libraryItemActive : {}),
                          }}
                          onClick={() => openLibraryBrowse(library.id)}
                          title={library.name}
                        >
                          <span style={S.libraryNavIcon}><Icon.Browse /></span>
                          {!sidebarCollapsed && <span style={S.libraryNavText}>{library.name}</span>}
                        </button>
                        <KebabButton
                          target={{ kind: 'library', libraryId: library.id, name: library.name }}
                          callbacks={{ actions }}
                          style={{
                            ...S.libraryKebabButton,
                            ...(sidebarCollapsed ? S.libraryKebabButtonCollapsed : {}),
                            opacity: hoveredSidebarLibraryId === library.id ? 1 : 0.58,
                          }}
                        />
                      </div>
                    );
                  })
                )}
              </div>
            </div>}
          </nav>
          <SidebarStatusPanel
            currentUser={currentUser as AuthUser}
            collapsed={sidebarCollapsed}
            streamDirect={streamDirect}
            ffmpegAvailable={ffmpegAvailable}
            transcodeQuality={settings.transcodeQuality}
            activeScanJobs={activeScanJobs}
            libraries={libraries}
            deepAnalysisStatus={deepAnalysisStatus}
            stats={stats}
            onLogout={handleLogout}
            activity={isAdminUser ? activityFeed.snapshot : null}
            onOpenActivity={isAdminUser ? () => openView('activity') : undefined}
            backupHealth={backupHealth}
            onOpenBackup={openBackupSettings}
          />
        </aside>

        {/* Main */}
        <main style={{
          ...S.main,
          ...hybridShellStyles.main,
          ...(activeVintage ? activeVintage.styles.main : {}),
        }}>
          {view === 'home'      && (
            <HomeView
              stats={stats}
              libraries={libraries}
              refreshKey={homeRefreshKey}
              onOpenFavourites={() => {
                setBrowseOpenSpecialRequest({ special: 'favourites', token: Date.now() });
                clearSidebarLibrarySelection();
                setView('browse');
              }}
              onOpenArtist={(artist) => {
                setBrowseOpenArtistRequest({ artist, token: Date.now() });
                clearSidebarLibrarySelection();
                setView('browse');
              }}
              onOpenAlbum={async (album) => {
                let targetAlbum = album;
                try {
                  const browseAlbums = await api.albums({ group_by: 'album_artist' });
                  const exactById = browseAlbums.find((candidate) => candidate.id === album.id);
                  if (exactById) {
                    targetAlbum = exactById;
                  } else {
                    const resolved = findAlbumByName(
                      browseAlbums,
                      album.title,
                      album.album_artist || album.artist,
                    );
                    if (resolved) targetAlbum = resolved;
                  }
                } catch {
                  // Fallback to the Home payload when browse album lookup fails.
                }
                setBrowseOpenAlbumRequest({ album: targetAlbum, token: Date.now() });
                clearSidebarLibrarySelection();
                setView('browse');
              }}
              onOpenGenre={(genre) => {
                const request = createBrowseGenreRequest(genre);
                if (!request) return;
                setBrowseOpenGenreRequest(request);
                clearSidebarLibrarySelection();
                setView('browse');
              }}
              onBrowseMusic={() => {
                clearSidebarLibrarySelection();
                setView('browse');
              }}
              onBrowseAlbums={() => {
                setBrowseOpenAlbumsRequest({ token: Date.now() });
                clearSidebarLibrarySelection();
                setView('browse');
              }}
              onOpenPlaylist={(playlistId) => {
                setOpenPlaylistRequest({ playlistId, token: Date.now() });
                setView('playlists');
              }}
              onPlayTrack={(track, allTracks) => {
                playTrack(track, allTracks ?? [track]);
              }}
              onOpenPlaylists={() => setView('playlists')}
              onOpenRecap={() => setView('recap')}
              onPlayPlaylist={(playlist, tracks) => {
                if (tracks.length) {
                  playTrack(tracks[0], tracks, { type: 'playlist', id: playlist.id, rememberProgress: !!playlist.remember_progress });
                }
              }}
              hybridDesign
            />
          )}
          {view === 'search'    && (
            <SearchView
              libraries={libraries}
              playTrack={playTrack}
              addToQueue={addToQueue}
              onOpenArtist={artist => { setBrowseOpenArtistRequest({ artist, token: Date.now() }); clearSidebarLibrarySelection(); setView('browse'); }}
              onOpenAlbum={album   => { setBrowseOpenAlbumRequest({ album, token: Date.now() }); clearSidebarLibrarySelection(); setView('browse'); }}
            />
          )}
          {view === 'browse'    && (
              <BrowseView
                libraries={libraries}
                forcedLibraryIds={activeSidebarLibraryId ? [activeSidebarLibraryId] : null}
                playTrack={playTrack}
                playAlbumInVinylMode={playAlbumInVinylMode}
                addToQueue={addToQueue}
                openAlbumRequest={browseOpenAlbumRequest}
                openArtistRequest={browseOpenArtistRequest}
                openGenreRequest={browseOpenGenreRequest}
                openSpecialRequest={browseOpenSpecialRequest}
                openAlbumsRequest={browseOpenAlbumsRequest}
                resetRequest={browseResetRequest}
                adaptiveAccentEnabled={effectiveAdaptiveAccent}
                hybridPreview
                hideCompilationOnlyArtists={hideCompilationOnlyArtists}
                canEditMetadata={currentUser.role === 'admin' || currentUser.canEditMetadata}
                isAdmin={currentUser.role === 'admin'}
                onPlayRadioStation={playRadioStation}
                playingStationId={playingStationId}
                playingTrackId={playbackSnapshot?.currentTrack ? String(playbackSnapshot.currentTrack.id) : null}
              />
          )}
          {view === 'playlists' && (
            <PlaylistsView
              playTrack={playTrack}
              addToQueue={addToQueue}
              initialPlaylistId={openPlaylistRequest?.playlistId ?? null}
              onOpenArtist={artist => { setBrowseOpenArtistRequest({ artist, token: Date.now() }); clearSidebarLibrarySelection(); setView('browse'); }}
              onOpenAlbum={album   => { setBrowseOpenAlbumRequest({ album, token: Date.now() }); clearSidebarLibrarySelection(); setView('browse'); }}
              queueSource={playOn.playerState.queueSource}
              onReplaceUpcoming={replaceUpcoming}
              onOpenMixes={playlistName => { setOpenMixesRequest({ playlistName, token: Date.now() }); setView('mixes'); }}
              resetRequest={playlistsResetRequest}
            />
          )}
          {view === 'recap' && (
            <React.Suspense fallback={null}>
              <RecapView
                onPlayTrack={(track, allTracks) => playTrack(track, allTracks ?? [track])}
                onOpenArtist={artist => { setBrowseOpenArtistRequest({ artist, token: Date.now() }); clearSidebarLibrarySelection(); setView('browse'); }}
                onOpenAlbum={album => { setBrowseOpenAlbumRequest({ album, token: Date.now() }); clearSidebarLibrarySelection(); setView('browse'); }}
              />
            </React.Suspense>
          )}
          {view === 'activity' && isAdminUser && (
            <React.Suspense fallback={null}><ActivityView feed={activityFeed} /></React.Suspense>
          )}
          {view === 'mixes' && (
            <MixesView
              playTrack={playTrack}
              playbackSnapshot={playbackSnapshot}
              openRequest={openMixesRequest}
              resetRequest={mixesResetRequest}
              onOpenPlaylist={(playlistId) => {
                setOpenPlaylistRequest({ playlistId, token: Date.now() });
                setView('playlists');
              }}
            />
          )}
          {view === 'settings'  && (
            <React.Suspense fallback={null}>
            <SettingsPage
              currentUser={currentUser as AuthUser}
              onLogout={handleLogout}
              settings={settings}
              libraries={libraries}
              onLibrariesRefresh={refresh}
              onSettingsChange={changeSettings}
              onStreamDirectChange={setStreamDirect}
              loudness={loudness}
              onLoudnessChange={changeLoudness}
              adaptiveAccentEnabled={adaptiveAccentEnabled}
              onAdaptiveAccentEnabledChange={changeAdaptiveAccent}
              hybridThemeMode={hybridThemeMode}
              onHybridThemeModeChange={selectHybridThemeMode}
              vintageStyle={vintageStyle}
              onVintageStyleChange={selectVintageStyle}
              vinylHardcore={vinylHardcore}
              onVinylHardcoreChange={(hardcore) => changeVinylPrefs({ hardcore })}
              vinylNeedleDrop={vinylNeedleDrop}
              onVinylNeedleDropChange={(needleDrop) => changeVinylPrefs({ needleDrop })}
              vinylAnalogFxDisabled={vinylAnalogFxDisabled}
              onVinylAnalogFxDisabledChange={(analogFxDisabled) => changeVinylPrefs({ analogFxDisabled })}
              vinylNeedleDropIntensity={vinylNeedleDropIntensity}
              onVinylNeedleDropIntensityChange={(needleDropIntensity) => changeVinylPrefs({ needleDropIntensity })}
              sectionRequest={settingsSectionRequest}
              sidebarSlot={settingsSidebarSlot}
              sidebarCollapsed={sidebarCollapsed}
              sidebarRowStyles={sidebarRowStyles}
              onExitSettings={() => openView('home')}
            />
            </React.Suspense>
          )}
        </main>
      </div>

      <Player
        state={playOn.playerState}
        onStateChange={dispatchPlayerState}
        ffmpegAvailable={ffmpegAvailable}
        onOpenArtist={openArtistFromPlayer}
        onOpenArtistById={openArtistById}
        onOpenAlbum={openAlbumFromPlayer}
        playbackMode={playbackMode}
        vinylHardcore={vinylHardcore}
        vinylNeedleDrop={vinylNeedleDrop}
        vinylAnalogFxDisabled={vinylAnalogFxDisabled}
        vinylNeedleDropIntensity={vinylNeedleDropIntensity}
        loudnessMode={loudness.mode}
        loudnessPreampDb={loudness.preampDb}
        onPlaybackSnapshotChange={handlePlaybackSnapshot}
        onTransportControlsChange={setTransportControls}
        hybridPreview
        adaptiveAccentEnabled={effectiveAdaptiveAccent}
        shuffled={shuffleRepeat.shuffled}
        repeatMode={shuffleRepeat.repeatMode}
        onShuffledChange={setShuffled}
        onRepeatModeChange={setRepeatMode}
      />
      <ContextMenuRoot />
      {playOn.takeover && <PlayOnTakeoverModal prompt={playOn.takeover} />}
      {shortcutsOpen && <KeyboardShortcutsDialog onClose={() => setShortcutsOpen(false)} />}
      {infoTrackId && (
        <TrackInfoModal
          trackId={infoTrackId}
          onClose={() => setInfoTrackId(null)}
          onSaved={() => setHomeRefreshKey((prev) => prev + 1)}
          onOpenArtist={(id, name) => { void openArtistById(id, name); }}
        />
      )}
      {soundsLikeRequest && (
        <SoundsLikePanel
          request={soundsLikeRequest}
          variant="modal"
          onPlay={(tracks, start, source) => playTrack(start, tracks, source)}
          onClose={() => setSoundsLikeRequest(null)}
        />
      )}
      {journeyRequest && (
        <JourneyPanel
          request={journeyRequest}
          variant="modal"
          queue={playOn.playerState.queue.slice(playOn.playerState.currentIndex + 1)}
          onPlay={(tracks, start, source) => playTrack(start, tracks, source)}
          onQueue={(tracks) => tracks.forEach(addToQueue)}
          onClose={() => setJourneyRequest(null)}
        />
      )}
    </div>
    </VintageStyleContext.Provider>
    </PlayOnContext.Provider>
  );
}

// ─── Global styles (uses CSS vars set by applyTheme) ─────────────────────────

const S: Record<string, React.CSSProperties> = {
  root: {
    display: 'flex', flexDirection: 'column', height: '100vh',
    backgroundColor: 'var(--bg)',
    backgroundImage: [
      'radial-gradient(circle at top left, color-mix(in srgb, var(--accent) 15%, transparent) 0%, transparent 38%)',
      'radial-gradient(circle at 85% 12%, rgba(255,255,255,0.05) 0%, transparent 28%)',
      'linear-gradient(135deg, color-mix(in srgb, var(--surface) 40%, var(--bg)) 0%, var(--bg) 52%, color-mix(in srgb, var(--accent) 7%, var(--bg)) 100%)',
      'var(--bg-texture-image)',
    ].join(','),
    backgroundSize: 'auto, auto, auto, var(--bg-texture-size)',
    backgroundRepeat: 'repeat',
    color: 'var(--text)',
    fontFamily: 'var(--font), system-ui, sans-serif',
    fontSize: 15,
    overflow: 'hidden',
  },
  body: {
    display: 'flex', flexDirection: 'row', flex: 1, minHeight: 0, overflow: 'hidden',
  },
  vintageStripeBand: {
    display: 'flex',
    flexDirection: 'column',
    flexShrink: 0,
  },
  vintageStripe: {
    height: 4,
  },
  sidebar: {
    width: 224,
    backgroundColor: 'color-mix(in srgb, var(--surface) 92%, var(--bg))',
    borderRight: '1px solid color-mix(in srgb, var(--border) 72%, transparent)',
    display: 'flex', flexDirection: 'column', flexShrink: 0,
    minHeight: 0, overflowY: 'auto', overflowX: 'hidden',
    boxShadow: 'inset -1px 0 0 rgba(255,255,255,0.03)',
  },
  // Settings' section list carries a status next to each Advanced row, so the bar is a little wider there.
  sidebarSettings: {
    width: 264,
  },
  sidebarCollapsed: {
    width: 72,
  },
  logo: {
    position: 'relative',
    display: 'flex', alignItems: 'center', gap: 12,
    padding: '24px 18px 20px',
    borderBottom: '1px solid color-mix(in srgb, var(--border) 68%, transparent)',
    fontWeight: 700, fontSize: 22, color: 'var(--text)', letterSpacing: '-0.7px',
  },
  logoCollapsed: {
    justifyContent: 'center',
    padding: '20px 0 16px',
  },
  logoVersion: {
    fontSize: 13,
    color: 'var(--text-muted)',
    fontWeight: 500,
    letterSpacing: 0.2,
  },
  logoMetaRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 6,
    marginTop: 1,
  },
  logoKofiLink: {
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    width: 16,
    height: 16,
    borderRadius: 4,
    opacity: 0.5,
    lineHeight: 0,
  },
  logoKofiImage: {
    display: 'block',
    width: 13,
    height: 13,
    objectFit: 'contain',
  },
  logoMark: {
    color: 'var(--accent)',
    flexShrink: 0,
  },
  nav: { padding: '18px 12px', flex: 1 },
  navCollapsed: {
    padding: '14px 10px',
  },
  sidebarToggle: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    alignSelf: 'flex-end',
    width: 30,
    height: 30,
    margin: '8px 12px 0 0',
    backgroundColor: 'transparent',
    border: '1px solid color-mix(in srgb, var(--border) 70%, transparent)',
    color: 'var(--text-muted)',
    borderRadius: 6,
    cursor: 'pointer',
    fontFamily: 'inherit',
  },
  sidebarToggleCollapsed: {
    alignSelf: 'center',
    margin: '8px 0 0',
  },
  sidebarSection: {
    marginTop: 18,
    paddingTop: 14,
    borderTop: '1px solid color-mix(in srgb, var(--border) 58%, transparent)',
  },
  sidebarSectionLabel: {
    padding: '0 14px 10px',
    color: 'var(--text-muted)',
    fontSize: 12,
    fontWeight: 700,
    letterSpacing: 1.1,
    textTransform: 'uppercase',
  },
  libraryList: {
    display: 'flex',
    flexDirection: 'column',
    gap: 4,
  },
  libraryNavRow: {
    position: 'relative',
    display: 'flex',
    alignItems: 'center',
    width: '100%',
  },
  libraryNavRowCollapsed: {
    width: 48,
  },
  navItem: {
    display: 'flex', alignItems: 'center', gap: 12,
    width: '100%', padding: '11px 14px', marginBottom: 6,
    backgroundColor: 'transparent', border: 'none', color: 'var(--text-muted)',
    cursor: 'pointer', borderRadius: 14, fontSize: 16, textAlign: 'left',
    fontFamily: 'inherit', transition: 'all 0.15s',
    WebkitTapHighlightColor: 'transparent',
    letterSpacing: 0.1,
  },
  navItemCollapsed: {
    justifyContent: 'center',
    gap: 0,
    width: 48,
    height: 44,
    padding: 0,
    borderRadius: 10,
  },
  navBadge: {
    marginLeft: 'auto', minWidth: 20, height: 20, padding: '0 6px', borderRadius: 10, boxSizing: 'border-box',
    background: 'var(--accent)', color: 'var(--on-accent, #fff)', fontSize: 11, fontWeight: 700,
    display: 'inline-flex', alignItems: 'center', justifyContent: 'center', fontVariantNumeric: 'tabular-nums',
  },
  navItemActive: {
    backgroundColor: 'color-mix(in srgb, var(--accent) 16%, transparent)',
    color: 'color-mix(in srgb, var(--text) 78%, var(--accent))',
    boxShadow: 'inset 0 0 0 1px color-mix(in srgb, var(--accent) 20%, transparent)',
  },
  libraryNavItem: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    width: '100%',
    minWidth: 0,
    padding: '9px 14px',
    backgroundColor: 'transparent',
    border: 'none',
    color: 'var(--text-muted)',
    cursor: 'pointer',
    borderRadius: 12,
    fontSize: 15,
    textAlign: 'left',
    fontFamily: 'inherit',
    transition: 'all 0.15s',
    WebkitTapHighlightColor: 'transparent',
  },
  libraryNavItemCollapsed: {
    justifyContent: 'center',
    gap: 0,
    width: 48,
    height: 42,
    padding: 0,
    borderRadius: 10,
  },
  libraryKebabButton: {
    width: 28,
    height: 28,
    marginRight: 6,
  },
  libraryKebabButtonCollapsed: {
    position: 'absolute',
    right: -7,
    bottom: -4,
    width: 22,
    height: 22,
    marginRight: 0,
    backgroundColor: 'var(--surface)',
    boxShadow: '0 0 0 1px var(--border)',
  },
  libraryNavItemActive: {
    backgroundColor: 'color-mix(in srgb, var(--accent) 12%, transparent)',
    color: 'var(--text)',
    boxShadow: 'inset 0 0 0 1px color-mix(in srgb, var(--accent) 18%, transparent)',
  },
  libraryNavIcon: {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    width: 18,
    height: 18,
    flexShrink: 0,
    opacity: 0.8,
  },
  libraryNavText: {
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    minWidth: 0,
  },
  libraryEmpty: {
    padding: '4px 14px 0',
    color: 'var(--text-muted)',
    fontSize: 14,
  },
  main: {
    flex: 1,
    display: 'flex',
    flexDirection: 'column',
    minWidth: 0,
    overflow: 'hidden',
    backgroundColor: 'color-mix(in srgb, var(--bg) 88%, transparent)',
  },
  searchWrap: {
    display: 'flex',
    alignItems: 'center',
    gap: 10,
    flex: '1 1 260px',
    minWidth: 200,
    backgroundColor: 'color-mix(in srgb, var(--surface) 82%, var(--bg))',
    border: '1px solid color-mix(in srgb, var(--border) 74%, transparent)',
    borderRadius: 999,
    padding: '0 16px',
    minHeight: 38,
    boxShadow: '0 12px 24px rgba(0,0,0,0.08)',
  },
  searchModeBar: { display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' as const },
  searchModeBtn: {
    minHeight: 38,
    padding: '0 14px',
    borderRadius: 999,
    border: '1px solid color-mix(in srgb, var(--border) 72%, transparent)',
    background: 'color-mix(in srgb, var(--surface) 62%, var(--bg))',
    color: 'var(--text-muted)',
    cursor: 'pointer',
    fontFamily: 'inherit',
    fontSize: 14,
    fontWeight: 700,
  },
  searchModeBtnActive: {
    background: 'color-mix(in srgb, var(--accent) 18%, var(--surface))',
    color: 'var(--text)',
    borderColor: 'color-mix(in srgb, var(--accent) 44%, var(--border))',
  },
  searchInput: { flex: 1, minWidth: 0, background: 'transparent', border: 'none', outline: 'none', color: 'var(--text)', fontSize: 16, padding: '7px 0', fontFamily: 'inherit' },
  clearBtn: { background: 'transparent', border: 'none', color: 'var(--text-muted)', cursor: 'pointer', padding: 0 },
  select: {
    backgroundColor: 'color-mix(in srgb, var(--surface) 64%, var(--bg))',
    border: '1px solid color-mix(in srgb, var(--border) 70%, transparent)',
    color: 'var(--text-muted)',
    borderRadius: 999,
    padding: '9px 13px',
    fontSize: 15,
    fontFamily: 'inherit',
    outline: 'none',
  },
  // Search filter selects inside the CommandBar: shrink before anything wraps.
  commandSelect: { minWidth: 120, flex: '0 1 auto' },
  // Keep the centred "Search" watermark clear on wide bars: the input stops
  // short of the middle (~half the word's width + a gap) and the filters sit
  // flush right. On narrow bars `minWidth` wins and the controls overlap it.
  commandSearchWrap: { maxWidth: 'calc(50% - 185px)' },
  commandFiltersStart: { marginLeft: 'auto' },
  resultsMeta: { padding: '12px 20px 8px', flexShrink: 0 },
  resultsMetaRow: { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12, flexWrap: 'wrap' as const },
  muted: { color: 'var(--text-muted)' },
  tableHeader: { display: 'flex', padding: '10px 20px', borderBottom: '1px solid color-mix(in srgb, var(--border) 62%, transparent)', flexShrink: 0, background: 'color-mix(in srgb, var(--surface) 42%, transparent)' },
  thCell: { display: 'flex', alignItems: 'center', gap: 4, color: 'var(--text-muted)', fontSize: 13, textTransform: 'uppercase', letterSpacing: 0.9, cursor: 'pointer', userSelect: 'none', padding: '0 6px', fontWeight: 700 },
  tableBody: { flex: 1, overflowY: 'auto', minHeight: 0 },
  tableRow: { display: 'flex', padding: '10px 20px', cursor: 'pointer', borderBottom: '1px solid color-mix(in srgb, var(--border) 46%, transparent)', transition: 'background 0.1s' },
  tdCell: { padding: '0 4px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  trackTitle: { fontWeight: 700, color: 'var(--text)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  pagination: { display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 16, padding: 12, borderTop: '1px solid var(--border)', flexShrink: 0 },
  pageBtn: { background: 'var(--surface)', border: '1px solid var(--border)', color: 'var(--text-muted)', borderRadius: 6, padding: '4px 14px', cursor: 'pointer', fontFamily: 'inherit' },
  panel: { padding: 24, maxWidth: 800, flex: 1, overflowY: 'auto', paddingBottom: 24 },
  panelTitle: { fontSize: 20, fontWeight: 700, marginBottom: 20, color: 'var(--text)' },
  addForm: { display: 'flex', gap: 8, flexWrap: 'wrap', alignItems: 'center' },
  input: { flex: 1, backgroundColor: 'var(--bg)', border: '1px solid var(--border)', color: 'var(--text)', borderRadius: 6, padding: '8px 12px', fontSize: 15, fontFamily: 'inherit', outline: 'none' },
  btnPrimary: { display: 'flex', alignItems: 'center', gap: 6, backgroundColor: 'var(--accent)', color: 'var(--on-accent, #fff)', border: 'none', borderRadius: 6, padding: '8px 16px', cursor: 'pointer', fontSize: 15, fontFamily: 'inherit', fontWeight: 600 },
  btnSecondary: { display: 'flex', alignItems: 'center', gap: 6, backgroundColor: 'var(--bg)', color: 'var(--text-muted)', border: '1px solid var(--border)', borderRadius: 6, padding: '6px 12px', cursor: 'pointer', fontSize: 14, fontFamily: 'inherit' },
  btnDanger: { display: 'flex', alignItems: 'center', backgroundColor: 'transparent', color: 'var(--text-muted)', border: '1px solid var(--border)', borderRadius: 6, padding: '6px 8px', cursor: 'pointer' },
  errorMsg: { color: '#ef4444', marginTop: 8, fontSize: 14 },
  libCard: { backgroundColor: 'var(--surface)', border: '1px solid var(--border)', borderRadius: 8, padding: '14px 16px', marginBottom: 10 },
  libCardHeader: { display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: 12 },
  libName: { fontWeight: 600, color: 'var(--text)', marginBottom: 2 },
  libPath: { color: 'var(--accent)', fontSize: 14, marginBottom: 4 },
  libMeta: { color: 'var(--text-muted)', fontSize: 13 },
  libActions: { display: 'flex', gap: 6, flexShrink: 0 },
  progressWrap: { marginTop: 10 },
  progressBar: { height: 4, backgroundColor: 'var(--border)', borderRadius: 2, overflow: 'hidden' },
  progressFill: { height: '100%', transition: 'width 0.3s', borderRadius: 2 },
  progressText: { fontSize: 13, color: 'var(--text-muted)', marginTop: 4 },
  overlay: { position: 'fixed', inset: 0, backgroundColor: 'rgba(0,0,0,0.7)', display: 'flex', alignItems: 'center', justifyContent: 'center', zIndex: 100 },
  modal: { backgroundColor: 'var(--surface)', border: '1px solid var(--border)', borderRadius: 10, width: '90%', maxWidth: 600, maxHeight: '80vh', display: 'flex', flexDirection: 'column', overflow: 'hidden' },
  modalHeader: { display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', padding: '16px 20px', borderBottom: '1px solid var(--border)' },
  modalTitle: { fontWeight: 700, fontSize: 18, color: 'var(--text)', marginBottom: 4 },
  modalSub: { color: 'var(--text-muted)', fontSize: 15 },
  closeBtn: { background: 'transparent', border: 'none', color: 'var(--text-muted)', cursor: 'pointer', padding: 4, borderRadius: 4 },
  modalBody: { overflowY: 'auto', padding: '16px 20px' },
  metaTable: { width: '100%', borderCollapse: 'collapse' },
  metaLabel: { color: 'var(--text-muted)', fontSize: 13, textTransform: 'uppercase', letterSpacing: 0.8, padding: '5px 12px 5px 0', verticalAlign: 'top', width: 110, whiteSpace: 'nowrap' },
  metaValue: { color: 'var(--text)', padding: '5px 0', wordBreak: 'break-all', fontSize: 15 },
  tabBar: { display: 'flex', borderBottom: '1px solid var(--border)', flexShrink: 0 },
  tab: { padding: '10px 20px', background: 'transparent', border: 'none', color: 'var(--text-muted)', cursor: 'pointer', fontSize: 15, fontFamily: 'inherit', borderBottom: '2px solid transparent', marginBottom: -1 },
  tabActive: { color: 'var(--accent)', borderBottomColor: 'var(--accent)' },
  playRowBtn: { background: 'transparent', border: 'none', color: 'var(--text-muted)', cursor: 'pointer', padding: '2px 4px', borderRadius: 4, display: 'flex', alignItems: 'center', opacity: 0.6 },
  // ── Search quick results (artists + albums) ──
  quickPanel: { borderBottom: '1px solid color-mix(in srgb, var(--border) 62%, transparent)', flexShrink: 0, display: 'flex', gap: 8, flexDirection: 'column' as const, maxHeight: 320, overflowY: 'auto' as const, padding: '12px 16px 14px', background: 'color-mix(in srgb, var(--surface) 34%, transparent)' },
  quickSection: { ...phase2.tray, padding: '8px 0' },
  quickSectionLabel: { fontSize: 12, color: 'var(--text-muted)', textTransform: 'uppercase' as const, letterSpacing: 1, padding: '8px 16px 6px', fontWeight: 700 },
  quickRow: {
    display: 'flex', alignItems: 'center', gap: 10, width: '100%',
    padding: '10px 16px', background: 'transparent', border: 'none',
    color: 'var(--text)', cursor: 'pointer', fontFamily: 'inherit',
    textAlign: 'left' as const, transition: 'background 0.1s',
  },
  quickIcon: { color: 'var(--text-muted)', flexShrink: 0, display: 'flex', alignItems: 'center' },
  quickName: { fontSize: 15, fontWeight: 700, flex: 1, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' as const },
  quickMeta: { fontSize: 13, color: 'var(--text-muted)', flexShrink: 0, whiteSpace: 'nowrap' as const, fontWeight: 600 },
  quickArrow: { color: 'var(--text-muted)', flexShrink: 0, display: 'flex', alignItems: 'center', opacity: 0.5 },
  sectionDivider: { display: 'flex', alignItems: 'center', padding: '6px 16px 0', flexShrink: 0 },
  sectionDividerLabel: { fontSize: 12, color: 'var(--text-muted)', textTransform: 'uppercase' as const, letterSpacing: 1, fontWeight: 600 },
};
