/**
 * Defines the Player React component and related UI helpers.
 */

import React, { useEffect, useMemo, useRef, useState, useCallback } from 'react';
import type { ClientEntityId, Track, TrackWaveform, CrossfadeConfig, CrossfadeMode, QueueSource, SonicFingerprint } from '../types';
import { DEFAULT_SETTINGS } from '../types';
import { api, type SavedEqView } from '../api';
import WaveformBar, { type WaveformBarStatus } from './WaveformBar';
import SonicFingerprintPanel from './SonicFingerprintPanel';
import VinylTurntable from './VinylTurntable';
import { PlaylistArtwork } from './PlaylistsView';
import { playNeedleDrop, preloadVinylFx } from '../audio/VinylFxEngine';
import { dbToLinear, pickGainDb, sameAlbum, type LoudnessMode, type TrackLoudness } from '../audio/loudness';
import {
  isBuiltinEqProfileName, parseStoredEqProfiles, parseStoredEqGains,
  type BuiltinEqProfileName,
  type ParametricEqBand, type ParametricEqProfile,
  DEFAULT_PARAMETRIC_BANDS, BUILTIN_PARAMETRIC_PRESETS,
  isBuiltinParametricPresetName, parseStoredParametricBands, parseStoredParametricProfiles,
  applyParametricEqToFilters, normalizeParametricBand,
  mapGraphicProfileToParametricPreset, migrateGraphicGainsToParametricBands,
  migrateGraphicProfileToParametricProfile,
} from '../audio/eq';
import ParametricEqEditor from './ParametricEqEditor';
import SavedEqPanel from './SavedEqPanel';
import RotaryKnob from './RotaryKnob';
import { getVintagePageVars, useVintageStyle } from '../vintageThemes';
import { RadioReasonChip } from './ArtistRadioControls';
import { useAdaptiveAccentEnabled } from '../hooks/useAdaptiveAccent';
import {
  DESKTOP_PLAYER_DOCK_HEIGHT,
  DESKTOP_PLAYER_POPUP_GAP,
  DESKTOP_VINYL_PLAYER_DOCK_HEIGHT,
  hybridAudioPanelStyles,
  hybridControlStyles,
  hybridPlayerStyles,
} from '../hybridPreview';
import { usePlayOnContext, type PlayerRemoteView, type PlayOnApi, type PlayOnNotice } from '../remote/usePlayOn';
import { OutputIcon, RefreshIcon } from '../remote/OutputIcon';
import { isLibraryTrackId, isLiveTrack } from '../radioStations';
import { canSoundsLike, openSoundsLike, useSoundProfilesAvailable } from '../soundsLike/soundsLike';
import { RadioIcon } from './FavouriteIcons';
import { OutputPickerList, pickerRenderers } from '../remote/OutputPicker';
import JukeboxPanel, { JUKEBOX_TITLE, JukeboxButton, RequestedBy } from '../jukebox/JukeboxPanel';
import { useJukebox, type JukeboxControls } from '../jukebox/useJukebox';
import { nextIndexAfter, useNativePlayer, type NativeSound } from '../native/useNativePlayer';
import { setNativeBitPerfect, useNativeAudio } from '../native/useNativeAudio';
import { pureModeOn, type NativeItemSound } from '../native/nativeTypes';
import { isNativeAnalyser, NativeAnalyser } from '../native/nativeAnalyser';
import { useNativeMediaControls } from '../native/useNativeMediaControls';
import { BADGE_ICONS, InfoCircleIcon } from '../native/NativeIcons';
import type { NativeBadge } from '../native/nativeFormat';
import { useMediaSession } from '../platform/mediaSession';
import { METADATA_SAVED_EVENT } from '../metadataEvents';
import { CROSSFADE_SAVED_EVENT } from '../crossfadeEvents';
import { LATEST_PREPARE_SEC, PREPARE_SEC, blendLanes, easeRate, type BlendPlan } from '../audio/beatMatch';
import { letPitchFollowSpeed, lineUpSongs, sleep as exactSleep } from '../audio/beatMatchTools';
import { CrossfadeRamp, crossfadeLanes, setGainNow } from '../audio/crossfade';
import { useBlendPlan } from '../audio/useBlendPlan';
import {
  sleepStopsAfterCurrent,
  sleepTimerBadge,
  sleepTimerLabel,
  useLocalSleepTimer,
  useSleepClock,
  type SleepTimerControls,
} from '../audio/sleepTimer';
import { MoonIcon, SleepTimerPanel } from './SleepTimerControl';
import { ArtistChooser } from '../credits/ArtistChooser';
import { creditedPerformers } from '../credits/creditWording';
import type { ArtistLink } from '../types';
import { ArtistLinks, WRAP_LINKS } from '../credits/ArtistLinks';

/** Player State is part of this module's public API. */
export interface PlayerState {
  queue: Track[];
  currentIndex: number;
  isPlaying: boolean;
  /** Monotonically increasing counter. Incrementing forces the Player to
   *  reload and play the current track even when the track ID hasn't changed
   *  (e.g. clicking Play All on the same album, or retrying after an error). */
  playToken: number;
  queueSource?: QueueSource;
  /** One-shot start position for the current track (Play On handoff back to this browser). Applies only while
   *  `playToken` and the current track still match, so later skips don't inherit it. */
  resumeAt?: { playToken: number; trackId: ClientEntityId; sec: number };
}
/** Playback Snapshot is part of this module's public API. */
export interface PlaybackSnapshot {
  currentTrack: Track | null;
  currentTime: number;
  duration: number;
  isPlaying: boolean;
  volume: number;
  muted: boolean;
  loading: boolean;
  audioError: string | null;
  /** The desktop app's Hi-Res engine is playing: what goes to the device, e.g. "FLAC · 24-bit · 192 kHz → 24-bit ·
   *  192 kHz · exclusive" (for the server's Activity page). */
  nativeOutput?: string | null;
}
/** Player EQ Controls exposes the active audio graph's EQ state to alternate control surfaces. */
export interface PlayerEqControls {
  bands: ParametricEqBand[];
  profile: string;
  customProfiles: ParametricEqProfile[];
  autoEqEnabled: boolean;
  autoEqCurrentPreset: BuiltinEqProfileName;
  /** "Use my saved EQ". */
  savedEqEnabled: boolean;
  /** Whose saved curve the song playing now uses, if any. */
  savedEqScope: 'track' | 'album' | null;
  onAutoEqEnabledChange: (enabled: boolean) => void;
  onSavedEqEnabledChange: (enabled: boolean) => void;
  /** Auto EQ decides the curve and the song has no saved one, so the curve controls are locked (D8). */
  locked: boolean;
  savedEq: SavedEqStatus;
  /** Saves the curve playing now for the song or its album. False when it couldn't be saved. */
  onSaveSavedEq: (scope: 'track' | 'album') => Promise<boolean>;
  onRemoveSavedEq: (scope: 'track' | 'album') => Promise<boolean>;
  /** While a panel watches, the player looks up the song's saved curves even with the switch off. Returns the stop. */
  watchSavedEq: () => () => void;
  onBandsChange: (bands: ParametricEqBand[]) => void;
  onProfileChange: (name: string, bands: ParametricEqBand[]) => void;
  onSaveProfile: (name: string, bands: ParametricEqBand[]) => Promise<string | null>;
  onDeleteProfile: (name: string) => Promise<void>;
}
/** What the Equalizer's saved EQ block shows for the song playing now. */
export interface SavedEqStatus {
  hasTrack: boolean;
  hasAlbum: boolean;
  /** The saved curve playing now was changed and not saved again. */
  edited: boolean;
  canSave: boolean;
  canSaveAlbum: boolean;
  /** Play On: the EQ isn't heard on the speaker. */
  browserOnly: boolean;
}
/** Seek and volume for alternate control surfaces; routes to the browser audio or the Play On renderer. */
export interface PlayerTransportControls {
  seek: (seconds: number) => void;
  /** 0–1. */
  setVolume: (volume: number) => void;
  toggleMute: () => void;
  togglePlay: () => void;
  previous: () => void;
  next: () => void;
  /** Seek relative to the current position (no-op where seeking is unavailable). */
  seekBy: (deltaSeconds: number) => void;
  /** Change the volume by a 0–1 step. */
  nudgeVolume: (delta: number) => void;
}
interface PlayerProps {
  state: PlayerState;
  onStateChange: (s: PlayerState) => void;
  ffmpegAvailable: boolean | null;
  onOpenArtist?: (artistName: string) => void;
  /** Opens a credited artist by id; with several credited artists the artist line offers a choice. */
  onOpenArtistById?: (artistId: ClientEntityId, name: string) => void;
  onOpenAlbum?: (albumName: string, artistName?: string | null) => void;
  playbackMode?: 'standard' | 'vinyl';
  vinylHardcore?: boolean;
  vinylNeedleDrop?: boolean;
  vinylAnalogFxDisabled?: boolean;
  vinylNeedleDropIntensity?: number;
  /** Loudness levelling for this browser's playback (per-user setting). */
  loudnessMode?: LoudnessMode;
  loudnessPreampDb?: number;
  headless?: boolean;
  onPlaybackSnapshotChange?: (snapshot: PlaybackSnapshot) => void;
  onEqControlsChange?: (controls: PlayerEqControls | null) => void;
  onTransportControlsChange?: (controls: PlayerTransportControls | null) => void;
  /** Sleep timer for alternate control surfaces (this browser's, or the Play On speaker's). */
  onSleepTimerChange?: (controls: SleepTimerControls | null) => void;
  hybridPreview?: boolean;
  adaptiveAccentEnabled?: boolean;
  /** Shuffle and repeat owned by the caller (kept with the saved play queue); local state when left out. */
  shuffled?: boolean;
  repeatMode?: 'off' | 'one' | 'all';
  onShuffledChange?: (shuffled: boolean) => void;
  onRepeatModeChange?: (mode: 'off' | 'one' | 'all') => void;
}

export function resolveDesktopPlayerDockHeight(isVinylMode: boolean): number {
  return isVinylMode ? DESKTOP_VINYL_PLAYER_DOCK_HEIGHT : DESKTOP_PLAYER_DOCK_HEIGHT;
}

/** Fmt is part of this module's public API. */
export function fmt(s: number): string {
  if (!isFinite(s) || isNaN(s)) return '0:00';
  const m = Math.floor(s / 60); const sec = Math.floor(s % 60);
  return `${m}:${String(sec).padStart(2, '0')}`;
}

/** Get Track Meta Display is part of this module's public API. */
export function getTrackMetaDisplay(track: Track | null): { artist: string; album: string } {
  const artist = (track?.artist ?? '').trim();
  const album = (track?.album ?? '').trim();
  return { artist, album };
}

/** Truncate Track Title is part of this module's public API. */
export function truncateTrackTitle(title: string, maxChars: number): string {
  if (maxChars <= 0) return '';
  if (title.length <= maxChars) return title;
  if (maxChars <= 3) return '.'.repeat(maxChars);
  return `${title.slice(0, maxChars - 3).trimEnd()}...`;
}

const TRANSCODE_EXTS = new Set(['.flac','.m4a','.aac','.wma','.alac','.ape','.aiff','.aif']);
function getTrackExtension(track: Track | null): string {
  const source = track?.file_name || track?.file_path || '';
  const dot = source.lastIndexOf('.');
  return dot >= 0 ? source.slice(dot).toLowerCase() : '';
}

/** Get Transcode Warning is part of this module's public API. */
export function getTranscodeWarning(track: Track | null, ffmpegAvailable: boolean | null) {
  const ext = getTrackExtension(track);
  if (!ext) return null;
  if (!TRANSCODE_EXTS.has(ext)) return null;
  if (ffmpegAvailable === false) return `${ext.slice(1).toUpperCase()} requires ffmpeg (not installed)`;
  return null;
}

/** Get Transcode Fallback Url is part of this module's public API. */
export function getTranscodeFallbackUrl(streamUrl: string): string | null {
  if (!streamUrl) return null;
  try {
    const baseHref = typeof window !== 'undefined' ? window.location.href : 'http://localhost';
    const url = new URL(streamUrl, baseHref);
    if (url.searchParams.get('noTranscode') !== '1') return null;
    url.searchParams.delete('noTranscode');
    const isAbsolute = /^[a-zA-Z][a-zA-Z\d+\-.]*:/.test(streamUrl) || streamUrl.startsWith('//');
    if (isAbsolute) return url.toString();
    return `${url.pathname}${url.search}${url.hash}`;
  } catch {
    return null;
  }
}

/** Build Playback Debug Info is part of this module's public API. */
export function buildPlaybackDebugInfo(track: Track | null, url: string): {
  trackId: ClientEntityId | null;
  title: string;
  ext: string;
  url: string;
} {
  const ext = getTrackExtension(track);
  return {
    trackId: track?.id ?? null,
    title: track?.title || track?.file_name || '',
    ext,
    url,
  };
}

/** Get Preferred Track Stream Url is part of this module's public API. */
/** Synthetic tracks made from a rendered BoogieMix output (see
 * `mixOutputToTrack` in PlaylistsView.tsx) use a `boogiemix:`-prefixed id
 * with no matching `tracks` row — per-track fetches (waveform, sonic
 * fingerprint, lyrics, EQ profile) must skip these rather than 404. */
export function isBoogieMixSyntheticTrackId(id: string | number | null | undefined): boolean {
  return typeof id === 'string' && id.startsWith('boogiemix:');
}

/** Any playable without a `tracks` row: a BoogieMix render or an internet radio station. */
export function isSyntheticTrackId(id: string | number | null | undefined): boolean {
  return id != null && !isLibraryTrackId(id);
}

export function getPreferredTrackStreamUrl(track: Track): string {
  if (track.stream_url_override) {
    return track.stream_url_override;
  }
  const url = api.trackStreamUrl(track.id);
  const ext = getTrackExtension(track);
  const fallbackUrl = getTranscodeFallbackUrl(url);
  const preferredUrl = TRANSCODE_EXTS.has(ext) ? (fallbackUrl ?? url) : url;
  if (preferredUrl !== url) {
    console.info('[Player] forcing transcode stream for browser-risk audio', {
      trackId: track.id,
      ext,
      requestedUrl: url,
      preferredUrl,
    });
  }
  return preferredUrl;
}

// ─── Crossfade helpers (exported for testing) ────────────────────────────────

/** Compute how many seconds before end of track to trigger the transition. */
export function computeTransitionThreshold(mode: CrossfadeMode, crossfadeDuration: number): number {
  if (mode === 'crossfade') return crossfadeDuration;
  if (mode === 'zerogap') return 0.3;
  return 0; // 'off'
}

/** What counts as bass when it changes hands in a beat-matched blend. */
const BLEND_BASS_HZ = 180;
/** How long a song takes to get back to its own speed after a blend. */
const RATE_EASE_SEC = 8;
/** A blend paused past its middle is finished this quickly: the beats no longer line up. */
const PAUSED_BLEND_SEC = 1;

/** Shortest fade, for a next song that was slow to load. */
const MIN_CROSSFADE_SEC = 0.5;

/** Clamp crossfade duration so it never exceeds half the track length. */
export function clampCrossfadeDuration(requestedDuration: number, trackDuration: number): number {
  if (trackDuration <= 0) return 0;
  const maxAllowed = Math.floor(trackDuration / 2);
  return Math.min(requestedDuration, Math.max(maxAllowed, 1));
}

/**
 * Where the song that just faded in is in the queue, which may have been edited meanwhile: its planned place, else
 * the next place it is found after the current song, else anywhere. -1 when it was removed.
 */
export function findTransitionIndex(queue: readonly { id: ClientEntityId }[], trackId: ClientEntityId, plannedIndex: number, currentIndex: number): number {
  const isIt = (track: { id: ClientEntityId } | undefined) => !!track && String(track.id) === String(trackId);
  if (isIt(queue[plannedIndex])) return plannedIndex;
  const later = queue.findIndex((track, i) => i > currentIndex && isIt(track));
  return later >= 0 ? later : queue.findIndex(isIt);
}

type Slot = 'A' | 'B';
const otherSlot = (slot: Slot): Slot => (slot === 'A' ? 'B' : 'A');

/** One slot's part of the audio graph: source -> levelling -> EQ -> fade -> destination. */
interface SlotGraph {
  element: HTMLAudioElement;
  source: MediaElementAudioSourceNode;
  loudness: GainNode;
  filters: BiquadFilterNode[];
  /** VU meter tap, after levelling. */
  analyser: AnalyserNode;
  fade: GainNode;
  /** A second, bass-only way to the output, closed except in a beat-matched blend. */
  lowpass: BiquadFilterNode;
  bass: GainNode;
}

/** A handover to the next song, from loading it in the standby slot until it takes over. */
interface Transition {
  kind: 'crossfade' | 'zerogap' | 'beat';
  nextIndex: number;
  track: Track;
  url: string;
  /** The next song can play, but playback was paused before the fade began. */
  ready: boolean;
  ramp: CrossfadeRamp | null;
  /** Starts the fade once the next song can play. */
  start: () => void;
  /** Stops the fade and the listeners. */
  release: () => void;
}

function toComparablePlaybackUrl(url: string): string {
  if (!url) return '';
  try {
    const baseHref = typeof window !== 'undefined' ? window.location.href : 'http://localhost';
    const parsed = new URL(url, baseHref);
    return `${parsed.pathname}${parsed.search}${parsed.hash}`;
  } catch {
    return url;
  }
}

/** Should Preserve Transition Playback is part of this module's public API. */
export function shouldPreserveTransitionPlayback({
  handoffInProgress,
  expectedUrl,
  loadedUrl,
  currentAudioSrc,
}: {
  handoffInProgress: boolean;
  expectedUrl: string;
  loadedUrl: string;
  currentAudioSrc: string;
}): boolean {
  if (!handoffInProgress) return false;
  const expected = toComparablePlaybackUrl(expectedUrl);
  if (!expected) return false;
  const loaded = toComparablePlaybackUrl(loadedUrl);
  const current = toComparablePlaybackUrl(currentAudioSrc);
  return loaded === expected || current === expected;
}

const PlayIcon   = () => <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor"><polygon points="5,3 19,12 5,21"/></svg>;
const PauseIcon  = () => <svg width="20" height="20" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16"/><rect x="14" y="4" width="4" height="16"/></svg>;
const PrevIcon   = () => <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="19,20 9,12 19,4"/><rect x="5" y="4" width="3" height="16"/></svg>;
const NextIcon   = () => <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="5,4 15,12 5,20"/><rect x="16" y="4" width="3" height="16"/></svg>;
const VolumeIcon = ({ muted }: { muted: boolean }) => muted
  ? <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><line x1="23" y1="9" x2="17" y2="15"/><line x1="17" y1="9" x2="23" y2="15"/></svg>
  : <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/><path d="M19.07 4.93a10 10 0 0 1 0 14.14"/></svg>;
const EqIcon = () => <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="2" y1="14" x2="6" y2="14"/><line x1="10" y1="12" x2="14" y2="12"/><line x1="18" y1="16" x2="22" y2="16"/></svg>;
const QueueIcon  = () => <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><line x1="8" y1="6" x2="21" y2="6"/><line x1="8" y1="12" x2="21" y2="12"/><line x1="8" y1="18" x2="21" y2="18"/><line x1="3" y1="6" x2="3.01" y2="6"/><line x1="3" y1="12" x2="3.01" y2="12"/><line x1="3" y1="18" x2="3.01" y2="18"/></svg>;
const CloseIcon  = () => <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>;
const ShuffleIcon   = () => <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round"><polyline points="16 3 21 3 21 8"/><line x1="4" y1="20" x2="21" y2="3"/><polyline points="21 16 21 21 16 21"/><line x1="15" y1="15" x2="21" y2="21"/><line x1="4" y1="4" x2="9" y2="9"/></svg>;
const RepeatOneIcon = () => <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round"><polyline points="17 1 21 5 17 9"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 23 3 19 7 15"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/><text x="10.5" y="14.5" fontSize="6" fontWeight="bold" fill="currentColor" stroke="none">1</text></svg>;
const RepeatAllIcon = () => <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round"><polyline points="17 1 21 5 17 9"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 23 3 19 7 15"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/></svg>;
const LyricsIcon = () => <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round"><path d="M4 5h16"/><path d="M4 10h16"/><path d="M4 15h10"/><path d="M4 20h8"/></svg>;

/** PLAYER THEME TOKENS is part of this module's public API. */
export const PLAYER_THEME_TOKENS = {
  bg: 'var(--bg)',
  surface: 'var(--surface)',
  border: 'var(--border)',
  accent: 'var(--accent)',
  text: 'var(--text)',
  textMuted: 'var(--text-muted)',
  font: 'var(--font), monospace',
} as const;

/** PLAYER LAYOUT is part of this module's public API. */
export const PLAYER_LAYOUT = {
  trackTitleMaxChars: 35,
  // Track info sizes to its text between these bounds (no fixed vw width, so no dead gap).
  trackInfoMinWidth: 160,
  trackInfoMaxWidth: 320,
  // The progress area takes all remaining width (no cap), down to this minimum.
  progressMinWidth: 180,
  // Below this dock width the VU meters are hidden so nothing overlaps.
  metersMinDockWidth: 1080,
} as const;

/**
 * Whether the VU meters fit the dock. Unmeasured (0) shows them; a measured dock
 * narrower than PLAYER_LAYOUT.metersMinDockWidth hides them instead of overlapping.
 */
export function shouldShowDockMeters(dockWidth: number): boolean {
  return dockWidth === 0 || dockWidth >= PLAYER_LAYOUT.metersMinDockWidth;
}

const WAVEFORM_POLL_INTERVAL_MS = 1400;
const WAVEFORM_POLL_MAX_ATTEMPTS = 24;
/** A curve for one playback slot, in place of the user's own EQ: Auto EQ's, or one the user saved. */
interface SlotEq {
  source: 'auto' | 'track' | 'album';
  /** Auto EQ's preset; `Manual` for a saved curve. */
  preset: BuiltinEqProfileName;
  profile: string;
  bands: ParametricEqBand[];
  /** A saved curve changed in the panel and not saved again (D5). */
  edited?: boolean;
}

function slotEqForPreset(preset: BuiltinEqProfileName): SlotEq {
  const profile = mapGraphicProfileToParametricPreset(preset);
  const bands = BUILTIN_PARAMETRIC_PRESETS[profile] ?? BUILTIN_PARAMETRIC_PRESETS.Manual;
  return { source: 'auto', preset, profile, bands: bands.map((band) => ({ ...band })) };
}

/** The saved curve a song plays with, or null when it has none the player can use. */
function slotEqForSaved(view: SavedEqView | null | undefined): SlotEq | null {
  if (!view?.scope || !Array.isArray(view.bands) || view.bands.length !== DEFAULT_PARAMETRIC_BANDS.length) return null;
  const bands = view.bands.map((band, i) => normalizeParametricBand(band, DEFAULT_PARAMETRIC_BANDS[i]));
  if (bands.some((band) => !band)) return null;
  return { source: view.scope, preset: 'Manual', profile: 'Manual', bands: bands as ParametricEqBand[] };
}

const USER_EQ_SETTINGS_KEY = 'eqProfiles';
const USER_AUTO_EQ_ENABLED_SETTINGS_KEY = 'autoEqEnabled';
const USER_SAVED_EQ_ENABLED_SETTINGS_KEY = 'userSavedEqEnabled';
const USER_EQ_SELECTED_PROFILE_SETTINGS_KEY = 'eqSelectedProfile';
const USER_EQ_GAINS_SETTINGS_KEY = 'eqGains';
const USER_VOLUME_SETTINGS_KEY = 'volume';
const USER_MUTED_SETTINGS_KEY = 'muted';
const USER_EQ_MODE_SETTINGS_KEY = 'eqMode';
const USER_PARAMETRIC_EQ_BANDS_SETTINGS_KEY = 'parametricEqBands';
const USER_PARAMETRIC_EQ_PROFILES_SETTINGS_KEY = 'parametricEqProfiles';
const USER_PARAMETRIC_EQ_SELECTED_PROFILE_SETTINGS_KEY = 'parametricEqSelectedProfile';

function parseStoredVolume(raw: string | undefined): number | null {
  if (raw == null) return null;
  const parsed = Number(raw);
  if (!Number.isFinite(parsed)) return null;
  return Math.max(0, Math.min(1, parsed));
}

interface NeedleMeterThemeVars {
  bg: string;
  surface: string;
  border: string;
  accent: string;
  text: string;
  textMuted: string;
  /** Vintage meter face tokens (set on :root only while a Vintage style is active). */
  vuFace?: string;
  vuInk?: string;
  vuHot?: string;
  vuRing?: string;
}

/** Needle Meter Palette is part of this module's public API. */
export interface NeedleMeterPalette {
  plateTop: string;
  plateMid: string;
  plateBottom: string;
  bezel: string;
  arcGreenStart: string;
  arcGreenEnd: string;
  arcYellowStart: string;
  arcYellowEnd: string;
  arcRedStart: string;
  arcRedEnd: string;
  arcBorder: string;
  tickLow: string;
  tickWarn: string;
  tickHot: string;
  labelNormal: string;
  labelHot: string;
  vuLabel: string;
  channelLabel: string;
  needleShadow: string;
  needleStart: string;
  needleMid: string;
  needleEnd: string;
  pivotTop: string;
  pivotMid: string;
  pivotBottom: string;
  pivotStroke: string;
}

/** Hifi Meter Palette is part of this module's public API. */
export interface HifiMeterPalette {
  frameTop: string;
  frameBottom: string;
  frameStroke: string;
  glassTop: string;
  glassBottom: string;
  glassGlow: string;
  dialTop: string;
  dialCenter: string;
  dialBottom: string;
  dialEdge: string;
  scaleLine: string;
  tickMajor: string;
  tickMinor: string;
  scaleText: string;
  unitText: string;
  channelText: string;
  needleShadow: string;
  needleCore: string;
  needleHighlight: string;
  pivotOuter: string;
  pivotInner: string;
  pivotStroke: string;
}

const DEFAULT_NEEDLE_THEME_VARS: NeedleMeterThemeVars = {
  bg: DEFAULT_SETTINGS.colorBg,
  surface: DEFAULT_SETTINGS.colorSurface,
  border: DEFAULT_SETTINGS.colorBorder,
  accent: DEFAULT_SETTINGS.colorAccent,
  text: DEFAULT_SETTINGS.colorText,
  textMuted: DEFAULT_SETTINGS.colorTextMuted,
};

/** DARK DEFAULT NEEDLE PALETTE is part of this module's public API. */
export const DARK_DEFAULT_NEEDLE_PALETTE: NeedleMeterPalette = {
  plateTop: '#1c1a14',
  plateMid: '#16140e',
  plateBottom: '#0e0c08',
  bezel: '#3a3020',
  arcGreenStart: 'rgba(22,163,74,0.25)',
  arcGreenEnd: 'rgba(34,197,94,0.55)',
  arcYellowStart: 'rgba(180,130,0,0.35)',
  arcYellowEnd: 'rgba(234,179,8,0.70)',
  arcRedStart: 'rgba(180,30,30,0.45)',
  arcRedEnd: 'rgba(239,68,68,0.85)',
  arcBorder: 'rgba(255,255,255,0.07)',
  tickLow: 'rgba(200,190,160,0.55)',
  tickWarn: 'rgba(234,190,8,0.75)',
  tickHot: 'rgba(239,100,100,0.85)',
  labelNormal: 'rgba(210,200,170,0.70)',
  labelHot: 'rgba(255,120,120,0.90)',
  vuLabel: 'rgba(255,220,100,0.55)',
  channelLabel: 'rgba(255,255,255,0.28)',
  needleShadow: 'rgba(0,0,0,0.6)',
  needleStart: '#c0b060',
  needleMid: '#e8d080',
  needleEnd: '#ff4444',
  pivotTop: '#e0c060',
  pivotMid: '#a08020',
  pivotBottom: '#302010',
  pivotStroke: '#604010',
};

/** DARK DEFAULT HIFI PALETTE is part of this module's public API. */
export const DARK_DEFAULT_HIFI_PALETTE: HifiMeterPalette = {
  frameTop: '#090a0c',
  frameBottom: '#020203',
  frameStroke: '#2b2f33',
  glassTop: 'rgba(255,255,255,0.06)',
  glassBottom: 'rgba(0,0,0,0.15)',
  glassGlow: 'rgba(11,180,255,0.16)',
  dialTop: '#0baeff',
  dialCenter: '#03a3f3',
  dialBottom: '#077fca',
  dialEdge: '#023a68',
  scaleLine: 'rgba(6,33,62,0.88)',
  tickMajor: 'rgba(4,25,50,0.92)',
  tickMinor: 'rgba(6,36,66,0.74)',
  scaleText: 'rgba(3,24,46,0.92)',
  unitText: 'rgba(7,41,72,0.80)',
  channelText: 'rgba(14,64,106,0.78)',
  needleShadow: 'rgba(0,0,0,0.48)',
  needleCore: '#0a1118',
  needleHighlight: '#9ecff0',
  pivotOuter: '#0e1116',
  pivotInner: '#9bb6cc',
  pivotStroke: '#d7ecff',
};

interface Rgb {
  r: number;
  g: number;
  b: number;
}

const WARM_YELLOW: Rgb = { r: 234, g: 179, b: 8 };
const WARNING_RED: Rgb = { r: 239, g: 68, b: 68 };
const BLACK: Rgb = { r: 0, g: 0, b: 0 };
const WHITE: Rgb = { r: 255, g: 255, b: 255 };
const ELECTRIC_BLUE: Rgb = { r: 3, g: 163, b: 243 };

function normalizeThemeValue(v: string): string {
  return v.trim().toLowerCase();
}

function isDarkDefaultTheme(vars: NeedleMeterThemeVars): boolean {
  return normalizeThemeValue(vars.bg) === normalizeThemeValue(DEFAULT_NEEDLE_THEME_VARS.bg)
    && normalizeThemeValue(vars.surface) === normalizeThemeValue(DEFAULT_NEEDLE_THEME_VARS.surface)
    && normalizeThemeValue(vars.border) === normalizeThemeValue(DEFAULT_NEEDLE_THEME_VARS.border)
    && normalizeThemeValue(vars.accent) === normalizeThemeValue(DEFAULT_NEEDLE_THEME_VARS.accent)
    && normalizeThemeValue(vars.text) === normalizeThemeValue(DEFAULT_NEEDLE_THEME_VARS.text)
    && normalizeThemeValue(vars.textMuted) === normalizeThemeValue(DEFAULT_NEEDLE_THEME_VARS.textMuted);
}

function clampByte(v: number): number {
  return Math.max(0, Math.min(255, Math.round(v)));
}

function parseColorToRgb(raw: string): Rgb | null {
  const value = raw.trim().toLowerCase();
  if (!value) return null;
  if (value.startsWith('#')) {
    const hex = value.slice(1);
    if (/^[0-9a-f]{3}$/.test(hex)) {
      return {
        r: parseInt(hex[0] + hex[0], 16),
        g: parseInt(hex[1] + hex[1], 16),
        b: parseInt(hex[2] + hex[2], 16),
      };
    }
    if (/^[0-9a-f]{6}$/.test(hex)) {
      return {
        r: parseInt(hex.slice(0, 2), 16),
        g: parseInt(hex.slice(2, 4), 16),
        b: parseInt(hex.slice(4, 6), 16),
      };
    }
    return null;
  }
  const rgb = value.match(/^rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})(?:\s*,\s*[0-9.]+\s*)?\)$/);
  if (!rgb) return null;
  return {
    r: clampByte(Number(rgb[1])),
    g: clampByte(Number(rgb[2])),
    b: clampByte(Number(rgb[3])),
  };
}

function mixRgb(from: Rgb, to: Rgb, amount: number): Rgb {
  const t = Math.max(0, Math.min(1, amount));
  return {
    r: clampByte(from.r + (to.r - from.r) * t),
    g: clampByte(from.g + (to.g - from.g) * t),
    b: clampByte(from.b + (to.b - from.b) * t),
  };
}

function rgbString(rgb: Rgb): string {
  return `rgb(${rgb.r},${rgb.g},${rgb.b})`;
}

function rgbaString(rgb: Rgb, alpha: number): string {
  const a = Math.max(0, Math.min(1, alpha));
  return `rgba(${rgb.r},${rgb.g},${rgb.b},${a.toFixed(2)})`;
}

function getThemeRgb(value: string, fallbackHex: string): Rgb {
  return parseColorToRgb(value) ?? parseColorToRgb(fallbackHex)!;
}

/** Viz Mode is part of this module's public API. */
export type VizMode = 'bars' | 'needle' | 'hifi' | 'wave';

/** Wave style sub-mode for the wave visualizer. */
export type WaveStyle = 'freq' | 'mirror' | 'scope' | 'fill';

const WAVE_STYLE_KEY = 'bb_wave_style';

function normalizeWaveStyle(v: string | null | undefined): WaveStyle {
  if (v === 'freq' || v === 'mirror' || v === 'scope' || v === 'fill') return v;
  return 'freq';
}

function getNextWaveStyle(s: WaveStyle): WaveStyle {
  if (s === 'freq')   return 'mirror';
  if (s === 'mirror') return 'scope';
  if (s === 'scope')  return 'fill';
  return 'freq';
}

function waveStyleLabel(s: WaveStyle): string {
  if (s === 'freq')   return 'FREQ';
  if (s === 'mirror') return 'MIR';
  if (s === 'scope')  return 'SCP';
  return 'FILL';
}

/** Meter shown until the user picks one (the choice is kept in localStorage `vizMode`). */
const DEFAULT_VIZ_MODE: VizMode = 'needle';

/** Normalize Viz Mode is part of this module's public API. */
export function normalizeVizMode(value: string | null | undefined): VizMode {
  if (value === 'needle' || value === 'hifi' || value === 'wave' || value === 'bars') return value;
  return DEFAULT_VIZ_MODE;
}

/** Get Next Viz Mode is part of this module's public API. */
export function getNextVizMode(mode: VizMode): VizMode {
  if (mode === 'bars') return 'needle';
  if (mode === 'needle') return 'hifi';
  if (mode === 'hifi') return 'wave';
  return 'bars';
}

/**
 * Get Viz Mode Toggle Title is part of this module's public API.
 *
 * @deprecated Since 0.8.330: the player bar uses `VizModeSelector` (one icon button per mode)
 * instead of a single cycle button, so nothing in the UI calls this any more. Kept temporarily
 * for API compatibility and its unit test. Remove it together with the test in
 * `__tests__/Player.test.ts` ("getVizModeToggleTitle …") once nothing depends on it.
 * Use `getVizModeLabel` for new code.
 */
export function getVizModeToggleTitle(mode: VizMode): string {
  if (mode === 'bars') return 'Switch to needle meter';
  if (mode === 'needle') return 'Switch to HiFi meter';
  if (mode === 'hifi') return 'Switch to visualizer';
  return 'Switch to bar meter';
}

/** Visualizer modes in selector display order. */
export const VIZ_MODES: readonly VizMode[] = ['bars', 'needle', 'hifi', 'wave'];

/** Accessible label (title + aria-label) for a visualizer mode selector button. */
export function getVizModeLabel(mode: VizMode): string {
  if (mode === 'bars') return 'Bar meter';
  if (mode === 'needle') return 'Needle meter';
  if (mode === 'hifi') return 'HiFi meter';
  return 'Visualizer';
}

interface VintageMeterColors { face: Rgb; ink: Rgb; hot: Rgb; ring: Rgb }

function getVintageMeterColors(vars: NeedleMeterThemeVars): VintageMeterColors | null {
  if (!vars.vuFace) return null;
  const face = parseColorToRgb(vars.vuFace);
  if (!face) return null;
  const ink = parseColorToRgb(vars.vuInk ?? '') ?? BLACK;
  const hot = parseColorToRgb(vars.vuHot ?? '') ?? WARNING_RED;
  const ring = parseColorToRgb(vars.vuRing ?? '') ?? hot;
  return { face, ink, hot, ring };
}

/** Cream/amber VU face with ink scale and a hot red zone (Vintage themes). */
function resolveVintageNeedlePalette({ face, ink, hot, ring }: VintageMeterColors): NeedleMeterPalette {
  const warn = mixRgb(ink, hot, 0.5);
  return {
    plateTop: rgbString(mixRgb(face, WHITE, 0.18)),
    plateMid: rgbString(face),
    plateBottom: rgbString(mixRgb(face, ink, 0.12)),
    bezel: rgbString(ring),
    arcGreenStart: rgbaString(ink, 0.10),
    arcGreenEnd: rgbaString(ink, 0.28),
    arcYellowStart: rgbaString(warn, 0.30),
    arcYellowEnd: rgbaString(warn, 0.50),
    arcRedStart: rgbaString(hot, 0.55),
    arcRedEnd: rgbaString(hot, 0.90),
    arcBorder: rgbaString(ink, 0.45),
    tickLow: rgbaString(ink, 0.80),
    tickWarn: rgbaString(warn, 0.85),
    tickHot: rgbaString(hot, 0.95),
    labelNormal: rgbaString(ink, 0.85),
    labelHot: rgbString(hot),
    vuLabel: rgbaString(ink, 0.80),
    channelLabel: rgbaString(ink, 0.60),
    needleShadow: 'rgba(0,0,0,0.35)',
    needleStart: rgbString(ink),
    needleMid: rgbString(ink),
    needleEnd: rgbString(mixRgb(ink, hot, 0.3)),
    pivotTop: rgbString(mixRgb(ink, face, 0.3)),
    pivotMid: rgbString(ink),
    pivotBottom: rgbString(BLACK),
    pivotStroke: rgbString(ring),
  };
}

/** HiFi meter with the same amber face as the Vintage needle meter. */
function resolveVintageHifiPalette({ face, ink, hot, ring }: VintageMeterColors): HifiMeterPalette {
  return {
    frameTop: rgbString(mixRgb(ink, face, 0.08)),
    frameBottom: rgbString(mixRgb(ink, BLACK, 0.3)),
    frameStroke: rgbString(ring),
    glassTop: 'rgba(255,255,255,0.10)',
    glassBottom: 'rgba(0,0,0,0.08)',
    glassGlow: rgbaString(mixRgb(face, WHITE, 0.3), 0.35),
    dialTop: rgbString(mixRgb(face, WHITE, 0.15)),
    dialCenter: rgbString(face),
    dialBottom: rgbString(mixRgb(face, hot, 0.12)),
    dialEdge: rgbString(mixRgb(ring, ink, 0.3)),
    scaleLine: rgbaString(ink, 0.85),
    tickMajor: rgbaString(ink, 0.90),
    tickMinor: rgbaString(ink, 0.70),
    scaleText: rgbaString(ink, 0.90),
    unitText: rgbaString(ink, 0.75),
    channelText: rgbaString(ink, 0.70),
    needleShadow: 'rgba(0,0,0,0.40)',
    needleCore: rgbString(ink),
    needleHighlight: rgbString(hot),
    pivotOuter: rgbString(ink),
    pivotInner: rgbString(ring),
    pivotStroke: rgbString(face),
  };
}

/** Resolve Needle Meter Palette is part of this module's public API. */
export function resolveNeedleMeterPalette(vars: NeedleMeterThemeVars): NeedleMeterPalette {
  const vintage = getVintageMeterColors(vars);
  if (vintage) return resolveVintageNeedlePalette(vintage);
  if (isDarkDefaultTheme(vars)) {
    return { ...DARK_DEFAULT_NEEDLE_PALETTE };
  }

  const bg = getThemeRgb(vars.bg, DEFAULT_NEEDLE_THEME_VARS.bg);
  const surface = getThemeRgb(vars.surface, DEFAULT_NEEDLE_THEME_VARS.surface);
  const border = getThemeRgb(vars.border, DEFAULT_NEEDLE_THEME_VARS.border);
  const accent = getThemeRgb(vars.accent, DEFAULT_NEEDLE_THEME_VARS.accent);
  const text = getThemeRgb(vars.text, DEFAULT_NEEDLE_THEME_VARS.text);
  const textMuted = getThemeRgb(vars.textMuted, DEFAULT_NEEDLE_THEME_VARS.textMuted);

  return {
    plateTop: rgbString(mixRgb(surface, text, 0.06)),
    plateMid: rgbString(mixRgb(surface, bg, 0.42)),
    plateBottom: rgbString(mixRgb(bg, BLACK, 0.12)),
    bezel: rgbString(mixRgb(border, textMuted, 0.18)),
    arcGreenStart: DARK_DEFAULT_NEEDLE_PALETTE.arcGreenStart,
    arcGreenEnd: DARK_DEFAULT_NEEDLE_PALETTE.arcGreenEnd,
    arcYellowStart: DARK_DEFAULT_NEEDLE_PALETTE.arcYellowStart,
    arcYellowEnd: DARK_DEFAULT_NEEDLE_PALETTE.arcYellowEnd,
    arcRedStart: DARK_DEFAULT_NEEDLE_PALETTE.arcRedStart,
    arcRedEnd: DARK_DEFAULT_NEEDLE_PALETTE.arcRedEnd,
    arcBorder: rgbaString(mixRgb(border, text, 0.30), 0.22),
    tickLow: rgbaString(mixRgb(textMuted, text, 0.15), 0.72),
    tickWarn: rgbaString(mixRgb(WARM_YELLOW, text, 0.22), 0.82),
    tickHot: rgbaString(mixRgb(WARNING_RED, text, 0.12), 0.90),
    labelNormal: rgbaString(mixRgb(textMuted, text, 0.30), 0.90),
    labelHot: rgbaString(mixRgb(WARNING_RED, text, 0.15), 0.94),
    vuLabel: rgbaString(mixRgb(accent, text, 0.35), 0.78),
    channelLabel: rgbaString(mixRgb(textMuted, text, 0.20), 0.72),
    needleShadow: 'rgba(0,0,0,0.45)',
    needleStart: rgbString(mixRgb(accent, border, 0.36)),
    needleMid: rgbString(mixRgb(accent, text, 0.24)),
    needleEnd: rgbString(mixRgb(WARNING_RED, text, 0.08)),
    pivotTop: rgbString(mixRgb(accent, text, 0.34)),
    pivotMid: rgbString(mixRgb(accent, border, 0.50)),
    pivotBottom: rgbString(mixRgb(border, bg, 0.56)),
    pivotStroke: rgbString(mixRgb(border, textMuted, 0.28)),
  };
}

/** Resolve Hifi Meter Palette is part of this module's public API. */
export function resolveHifiMeterPalette(vars: NeedleMeterThemeVars): HifiMeterPalette {
  const vintage = getVintageMeterColors(vars);
  if (vintage) return resolveVintageHifiPalette(vintage);
  if (isDarkDefaultTheme(vars)) {
    return { ...DARK_DEFAULT_HIFI_PALETTE };
  }

  const bg = getThemeRgb(vars.bg, DEFAULT_NEEDLE_THEME_VARS.bg);
  const surface = getThemeRgb(vars.surface, DEFAULT_NEEDLE_THEME_VARS.surface);
  const border = getThemeRgb(vars.border, DEFAULT_NEEDLE_THEME_VARS.border);
  const accent = getThemeRgb(vars.accent, DEFAULT_NEEDLE_THEME_VARS.accent);
  const text = getThemeRgb(vars.text, DEFAULT_NEEDLE_THEME_VARS.text);
  const textMuted = getThemeRgb(vars.textMuted, DEFAULT_NEEDLE_THEME_VARS.textMuted);
  const blueBase = mixRgb(ELECTRIC_BLUE, accent, 0.28);

  return {
    frameTop: rgbString(mixRgb(surface, bg, 0.56)),
    frameBottom: rgbString(mixRgb(bg, BLACK, 0.22)),
    frameStroke: rgbString(mixRgb(border, textMuted, 0.22)),
    glassTop: rgbaString(text, 0.08),
    glassBottom: rgbaString(bg, 0.24),
    glassGlow: rgbaString(blueBase, 0.16),
    dialTop: rgbString(mixRgb(blueBase, text, 0.12)),
    dialCenter: rgbString(blueBase),
    dialBottom: rgbString(mixRgb(blueBase, bg, 0.24)),
    dialEdge: rgbString(mixRgb(blueBase, border, 0.54)),
    scaleLine: rgbaString(mixRgb(bg, blueBase, 0.35), 0.88),
    tickMajor: rgbaString(mixRgb(bg, blueBase, 0.32), 0.92),
    tickMinor: rgbaString(mixRgb(bg, blueBase, 0.26), 0.74),
    scaleText: rgbaString(mixRgb(bg, text, 0.30), 0.92),
    unitText: rgbaString(mixRgb(bg, textMuted, 0.26), 0.82),
    channelText: rgbaString(mixRgb(bg, textMuted, 0.24), 0.76),
    needleShadow: 'rgba(0,0,0,0.48)',
    needleCore: rgbString(mixRgb(bg, text, 0.08)),
    needleHighlight: rgbString(mixRgb(text, blueBase, 0.30)),
    pivotOuter: rgbString(mixRgb(bg, border, 0.22)),
    pivotInner: rgbString(mixRgb(text, blueBase, 0.20)),
    pivotStroke: rgbString(mixRgb(text, blueBase, 0.10)),
  };
}

function readNeedleThemeVarsFromCss(): NeedleMeterThemeVars {
  if (typeof window === 'undefined' || typeof document === 'undefined') {
    return { ...DEFAULT_NEEDLE_THEME_VARS };
  }
  const styles = getComputedStyle(document.documentElement);
  const read = (name: string, fallback: string) => {
    const value = styles.getPropertyValue(name).trim();
    return value || fallback;
  };
  return {
    bg: read('--bg', DEFAULT_NEEDLE_THEME_VARS.bg),
    surface: read('--surface', DEFAULT_NEEDLE_THEME_VARS.surface),
    border: read('--border', DEFAULT_NEEDLE_THEME_VARS.border),
    accent: read('--accent', DEFAULT_NEEDLE_THEME_VARS.accent),
    text: read('--text', DEFAULT_NEEDLE_THEME_VARS.text),
    textMuted: read('--text-muted', DEFAULT_NEEDLE_THEME_VARS.textMuted),
    vuFace: read('--vu-face', '') || undefined,
    vuInk: read('--vu-ink', '') || undefined,
    vuHot: read('--vu-hot', '') || undefined,
    vuRing: read('--vu-ring', '') || undefined,
  };
}

// ─────────────────────────────────────────────────────────────────────────────
// MODE 1 — Horizontal bar-graph VU meter
// ─────────────────────────────────────────────────────────────────────────────

function drawBarMeter(
  ctx: CanvasRenderingContext2D, w: number, h: number,
  level: number, peak: number, label: string,
) {
  ctx.clearRect(0, 0, w, h);
  const padL = 5, padR = 5, padT = 5, padB = 16;
  const mw = w - padL - padR, mh = h - padT - padB;

  const bg = ctx.createLinearGradient(padL, padT, padL, padT + mh);
  bg.addColorStop(0, '#1e1e1e'); bg.addColorStop(1, '#0f0f0f');
  ctx.fillStyle = bg;
  beginRoundedRect(ctx, padL, padT, mw, mh, 3); ctx.fill();
  ctx.strokeStyle = '#2a2a2a'; ctx.lineWidth = 1;
  beginRoundedRect(ctx, padL, padT, mw, mh, 3); ctx.stroke();

  const DB_MIN = -24, DB_MAX = 3;
  const dbToX = (db: number) =>
    padL + 2 + Math.max(0, Math.min(1, (db - DB_MIN) / (DB_MAX - DB_MIN))) * (mw - 4);

  // Zone fills
  const gG = ctx.createLinearGradient(dbToX(-24), 0, dbToX(-6), 0);
  gG.addColorStop(0, 'rgba(34,197,94,0.08)'); gG.addColorStop(1, 'rgba(34,197,94,0.16)');
  ctx.fillStyle = gG; ctx.fillRect(dbToX(-24), padT+2, dbToX(-6)-dbToX(-24), mh-4);

  const yG = ctx.createLinearGradient(dbToX(-6), 0, dbToX(0), 0);
  yG.addColorStop(0, 'rgba(234,179,8,0.10)'); yG.addColorStop(1, 'rgba(234,179,8,0.22)');
  ctx.fillStyle = yG; ctx.fillRect(dbToX(-6), padT+2, dbToX(0)-dbToX(-6), mh-4);

  const rG = ctx.createLinearGradient(dbToX(0), 0, dbToX(3), 0);
  rG.addColorStop(0, 'rgba(239,68,68,0.16)'); rG.addColorStop(1, 'rgba(239,68,68,0.32)');
  ctx.fillStyle = rG; ctx.fillRect(dbToX(0), padT+2, dbToX(3)-dbToX(0), mh-4);

  ctx.strokeStyle = 'rgba(255,255,255,0.05)'; ctx.lineWidth = 1;
  [dbToX(-6), dbToX(0)].forEach(x => {
    ctx.beginPath(); ctx.moveTo(x, padT+2); ctx.lineTo(x, padT+mh-2); ctx.stroke();
  });

  // Ticks
  const marks = [{db:-24,m:true},{db:-18,m:true},{db:-12,m:true},{db:-9,m:false},{db:-6,m:true},{db:-3,m:false},{db:0,m:true},{db:3,m:true}];
  const tZH = mh * 0.42;
  marks.forEach(({db, m}) => {
    const x = dbToX(db);
    ctx.strokeStyle = db>=0 ? 'rgba(239,80,80,0.55)' : db>=-6 ? 'rgba(234,200,8,0.45)' : 'rgba(255,255,255,0.18)';
    ctx.lineWidth = m ? 1.5 : 0.8;
    ctx.beginPath(); ctx.moveTo(x, padT+2); ctx.lineTo(x, padT+2+(m?tZH:tZH*0.5)); ctx.stroke();
    if (m) {
      ctx.fillStyle = db>=0 ? 'rgba(255,120,120,0.8)' : 'rgba(255,255,255,0.28)';
      ctx.font = `${db>=0?'bold ':''}6.5px monospace`; ctx.textAlign = 'center';
      ctx.fillText(db>=0?`+${db}`:`${db}`, x, padT+mh-3);
    }
  });

  // Active bar
  const lDb = level > 0 ? Math.max(DB_MIN, 20*Math.log10(level)) : DB_MIN;
  const barRight = Math.min(dbToX(DB_MAX), Math.max(dbToX(DB_MIN), dbToX(lDb)));
  const barY = padT + mh*0.16, barH = mh*0.52;

  if (barRight > dbToX(DB_MIN)+1) {
    const bG = ctx.createLinearGradient(dbToX(DB_MIN), 0, barRight, 0);
    if (lDb < -6) { bG.addColorStop(0,'#16a34a'); bG.addColorStop(0.7,'#22c55e'); bG.addColorStop(1,'#4ade80'); }
    else if (lDb < 0) { bG.addColorStop(0,'#16a34a'); bG.addColorStop(0.45,'#22c55e'); bG.addColorStop(0.75,'#eab308'); bG.addColorStop(1,'#facc15'); }
    else { bG.addColorStop(0,'#16a34a'); bG.addColorStop(0.4,'#22c55e'); bG.addColorStop(0.65,'#eab308'); bG.addColorStop(0.82,'#facc15'); bG.addColorStop(1,'#ef4444'); }
    ctx.fillStyle = bG; ctx.fillRect(dbToX(DB_MIN)+1, barY, barRight-dbToX(DB_MIN)-1, barH);
    const sh = ctx.createLinearGradient(0, barY, 0, barY+barH);
    sh.addColorStop(0,'rgba(255,255,255,0.20)'); sh.addColorStop(0.35,'rgba(255,255,255,0.06)'); sh.addColorStop(1,'rgba(0,0,0,0.08)');
    ctx.fillStyle = sh; ctx.fillRect(dbToX(DB_MIN)+1, barY, barRight-dbToX(DB_MIN)-1, barH);
  }

  // Peak
  const pDb = peak > 0 ? Math.max(DB_MIN, 20*Math.log10(peak)) : DB_MIN;
  const pX = Math.min(dbToX(DB_MAX), Math.max(dbToX(DB_MIN), dbToX(pDb)));
  if (pX > dbToX(DB_MIN)+2) {
    const pc = pDb>=0 ? '#ef4444' : pDb>=-6 ? '#facc15' : '#86efac';
    ctx.shadowColor = pc; ctx.shadowBlur = 5; ctx.fillStyle = pc;
    ctx.fillRect(pX-1.5, barY-1, 3, barH+2); ctx.shadowBlur = 0;
  }

  ctx.fillStyle = 'rgba(255,255,255,0.30)'; ctx.font = 'bold 7px monospace';
  ctx.textAlign = 'center'; ctx.fillText(label, w/2, h-4);
}

/** Begin Rounded Rect is part of this module's public API. */
export function beginRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number,
) {
  const rr = Math.max(0, Math.min(radius, Math.min(width, height) / 2));
  const anyCtx = ctx as CanvasRenderingContext2D & {
    roundRect?: (x: number, y: number, width: number, height: number, radius: number) => void;
  };

  ctx.beginPath();
  if (typeof anyCtx.roundRect === 'function') {
    anyCtx.roundRect(x, y, width, height, rr);
    return;
  }

  // Safari versions without CanvasRenderingContext2D.roundRect
  // still support arcTo, so build a rounded rectangle manually.
  ctx.moveTo(x + rr, y);
  ctx.lineTo(x + width - rr, y);
  ctx.arcTo(x + width, y, x + width, y + rr, rr);
  ctx.lineTo(x + width, y + height - rr);
  ctx.arcTo(x + width, y + height, x + width - rr, y + height, rr);
  ctx.lineTo(x + rr, y + height);
  ctx.arcTo(x, y + height, x, y + height - rr, rr);
  ctx.lineTo(x, y + rr);
  ctx.arcTo(x, y, x + rr, y, rr);
  ctx.closePath();
}

/** Get Synthetic Vu Level is part of this module's public API. */
export function getSyntheticVuLevel(
  isPlaying: boolean,
  analyserPresent: boolean,
  timeSeconds: number,
  channel: 'left' | 'right',
): number | null {
  if (!isPlaying || analyserPresent) return null;
  const phase = channel === 'left' ? 0 : Math.PI * 0.35;
  const wobble = (Math.sin(timeSeconds * 2.2 + phase) + 1) * 0.5;
  return 0.04 + wobble * 0.12;
}

/** Should Resume Audio Context is part of this module's public API. */
export function shouldResumeAudioContext(state: AudioContextState | string): boolean {
  return state !== 'running';
}

// ─────────────────────────────────────────────────────────────────────────────
// MODE 2 — Analog needle VU meter (arc dial)
// ─────────────────────────────────────────────────────────────────────────────

function drawNeedleMeter(
  ctx: CanvasRenderingContext2D, w: number, h: number,
  level: number,  // 0–1 smoothed
  label: string,
) {
  ctx.clearRect(0, 0, w, h);
  const palette = resolveNeedleMeterPalette(readNeedleThemeVarsFromCss());

  // Arc sweeps from -145° to -35° (left to right), centred on straight-up
  // In canvas coords: angles measured from +x axis
  const DEG_MIN = 215;   // degrees — far left  (−VU)
  const DEG_MAX = 325;   // degrees — far right (+VU)
  const degToRad = (d: number) => (d * Math.PI) / 180;

  // Pivot sits just below the bottom edge, like a real VU meter face, so the
  // arc can span the full width of the short (66px) dock canvas instead of
  // being shrunk by the height. Only the top of the pivot jewel shows.
  const cx = w / 2;
  const cy = h * 1.02;
  const R  = Math.min(
    cx / Math.abs(Math.cos(degToRad(DEG_MIN))) * 0.90,   // horizontal fit
    cy - 6,                                                // vertical fit (6px top margin)
  );

  // Map 0–1 level → angle
  // We use a slightly non-linear mapping to mimic real VU ballistics
  const levelAngle = (lv: number) => {
    const t = Math.pow(Math.max(0, Math.min(1, lv)), 0.85);
    return degToRad(DEG_MIN + t * (DEG_MAX - DEG_MIN));
  };

  // ── Background plate ──
  const bgG = ctx.createLinearGradient(0, 0, 0, h);
  bgG.addColorStop(0, palette.plateTop);
  bgG.addColorStop(0.5, palette.plateMid);
  bgG.addColorStop(1, palette.plateBottom);
  ctx.fillStyle = bgG;
  beginRoundedRect(ctx, 0, 0, w, h, 4); ctx.fill();

  // Outer bezel ring
  ctx.strokeStyle = palette.bezel; ctx.lineWidth = 1.5;
  beginRoundedRect(ctx, 0.75, 0.75, w-1.5, h-1.5, 3.5); ctx.stroke();

  // ── Arc color zones ──
  // We split the arc: green zone, yellow zone, red zone
  const arcThick = Math.min(w, h) * 0.13;         // band thickness
  const arcR = R - arcThick * 0.3;

  // Helper: draw arc sector
  const drawArc = (aStart: number, aEnd: number, color1: string, color2: string, thick: number) => {
    const grad = ctx.createRadialGradient(cx, cy, arcR - thick * 0.5, cx, cy, arcR + thick * 0.4);
    grad.addColorStop(0, color1); grad.addColorStop(1, color2);
    ctx.beginPath();
    ctx.arc(cx, cy, arcR, aStart, aEnd);
    ctx.arc(cx, cy, arcR - thick, aEnd, aStart, true);
    ctx.closePath();
    ctx.fillStyle = grad; ctx.fill();
  };

  // Green: min → 80% of range
  const greenEnd = degToRad(DEG_MIN + 0.76 * (DEG_MAX - DEG_MIN));
  drawArc(degToRad(DEG_MIN), greenEnd, palette.arcGreenStart, palette.arcGreenEnd, arcThick);

  // Yellow: 80–92%
  const yellowEnd = degToRad(DEG_MIN + 0.92 * (DEG_MAX - DEG_MIN));
  drawArc(greenEnd, yellowEnd, palette.arcYellowStart, palette.arcYellowEnd, arcThick);

  // Red: 92–100%
  drawArc(yellowEnd, degToRad(DEG_MAX), palette.arcRedStart, palette.arcRedEnd, arcThick);

  // Arc border lines (inner & outer)
  ctx.strokeStyle = palette.arcBorder; ctx.lineWidth = 0.8;
  ctx.beginPath(); ctx.arc(cx, cy, arcR,              degToRad(DEG_MIN), degToRad(DEG_MAX)); ctx.stroke();
  ctx.beginPath(); ctx.arc(cx, cy, arcR - arcThick,   degToRad(DEG_MIN), degToRad(DEG_MAX)); ctx.stroke();

  // ── Tick marks & scale labels ──
  // VU scale: -20, -10, -7, -5, -3, -2, -1, 0, +1, +2, +3 (non-linear!)
  // Map VU positions to our 0–1 range
  const vuScale = [
    { vu: -20, t: 0.00, major: true  },
    { vu: -10, t: 0.20, major: true  },
    { vu:  -7, t: 0.35, major: false },
    { vu:  -5, t: 0.46, major: true  },
    { vu:  -3, t: 0.57, major: false },
    { vu:  -2, t: 0.63, major: false },
    { vu:  -1, t: 0.70, major: false },
    { vu:   0, t: 0.76, major: true  },
    { vu:   1, t: 0.83, major: false },
    { vu:   2, t: 0.89, major: false },
    { vu:   3, t: 0.96, major: true  },
  ];

  const tickRO = arcR + arcThick * 0.18;   // outer tick radius
  const tickRI_maj = arcR - arcThick * 1.5;
  const tickRI_min = arcR - arcThick * 0.8;
  const labelR = arcR - arcThick * 2.4;

  vuScale.forEach(({ vu, t, major }) => {
    const angle = degToRad(DEG_MIN + t * (DEG_MAX - DEG_MIN));
    const cos = Math.cos(angle), sin = Math.sin(angle);
    const ri = major ? tickRI_maj : tickRI_min;
    const isRed = vu >= 0;
    const isYellow = vu >= -3 && vu < 0;

    ctx.strokeStyle = isRed
      ? palette.tickHot
      : isYellow
      ? palette.tickWarn
      : palette.tickLow;
    ctx.lineWidth = major ? 1.8 : 0.9;
    ctx.beginPath();
    ctx.moveTo(cx + tickRO * cos, cy + tickRO * sin);
    ctx.lineTo(cx + ri * cos,     cy + ri * sin);
    ctx.stroke();

    if (major) {
      const lx = cx + labelR * cos;
      const ly = cy + labelR * sin;
      ctx.fillStyle = isRed ? palette.labelHot : palette.labelNormal;
      ctx.font = `${isRed ? 'bold ' : ''}${major && Math.abs(vu) <= 3 ? 7.5 : 6.5}px monospace`;
      ctx.textAlign = 'center'; ctx.textBaseline = 'middle';
      ctx.fillText(vu > 0 ? `+${vu}` : `${vu}`, lx, ly);
    }
  });

  ctx.textBaseline = 'alphabetic';

  // ── "VU" label ──
  ctx.fillStyle = palette.vuLabel;
  ctx.font = 'bold 9px monospace';
  ctx.textAlign = 'center';
  ctx.fillText('VU', cx, h * 0.72);

  // ── Channel label (L / R) ──
  // Bottom-left corner: the bottom-centre is taken by the pivot jewel.
  ctx.fillStyle = palette.channelLabel;
  ctx.font = 'bold 7px monospace';
  ctx.textAlign = 'left';
  ctx.fillText(label, 6, h - 5);

  // ── Needle ──
  const angle = levelAngle(level);
  const nLen  = arcR - arcThick * 0.15;
  const nTip  = { x: cx + nLen * Math.cos(angle),  y: cy + nLen * Math.sin(angle)  };
  const nBase = { x: cx + (arcThick*0.7) * Math.cos(angle + Math.PI), y: cy + (arcThick*0.7) * Math.sin(angle + Math.PI) };

  // Needle shadow
  ctx.shadowColor = palette.needleShadow; ctx.shadowBlur = 4; ctx.shadowOffsetX = 1; ctx.shadowOffsetY = 1;

  // Needle body
  ctx.beginPath();
  const perpAngle = angle + Math.PI / 2;
  const hw = 1.2; // half-width at base
  ctx.moveTo(nBase.x + hw * Math.cos(perpAngle), nBase.y + hw * Math.sin(perpAngle));
  ctx.lineTo(nTip.x, nTip.y);
  ctx.lineTo(nBase.x - hw * Math.cos(perpAngle), nBase.y - hw * Math.sin(perpAngle));
  ctx.closePath();
  const nGrad = ctx.createLinearGradient(nBase.x, nBase.y, nTip.x, nTip.y);
  nGrad.addColorStop(0, palette.needleStart);
  nGrad.addColorStop(0.3, palette.needleMid);
  nGrad.addColorStop(1, palette.needleEnd);
  ctx.fillStyle = nGrad; ctx.fill();

  ctx.shadowColor = 'transparent'; ctx.shadowBlur = 0; ctx.shadowOffsetX = 0; ctx.shadowOffsetY = 0;

  // Pivot jewel
  const pivotR = 4;
  const pivGrad = ctx.createRadialGradient(cx - pivotR*0.3, cy - pivotR*0.3, 0.5, cx, cy, pivotR);
  pivGrad.addColorStop(0, palette.pivotTop);
  pivGrad.addColorStop(0.5, palette.pivotMid);
  pivGrad.addColorStop(1, palette.pivotBottom);
  ctx.beginPath(); ctx.arc(cx, cy, pivotR, 0, Math.PI*2);
  ctx.fillStyle = pivGrad; ctx.fill();
  ctx.strokeStyle = palette.pivotStroke; ctx.lineWidth = 0.5;
  ctx.stroke();
}

// ─────────────────────────────────────────────────────────────────────────────
// Shared audio meter canvas — reads from analyser, calls draw fn
// ─────────────────────────────────────────────────────────────────────────────

function drawHifiMeter(
  ctx: CanvasRenderingContext2D, w: number, h: number,
  level: number,
  label: string,
) {
  ctx.clearRect(0, 0, w, h);
  const palette = resolveHifiMeterPalette(readNeedleThemeVarsFromCss());

  const frameG = ctx.createLinearGradient(0, 0, 0, h);
  frameG.addColorStop(0, palette.frameTop);
  frameG.addColorStop(1, palette.frameBottom);
  ctx.fillStyle = frameG;
  beginRoundedRect(ctx, 0.5, 0.5, w - 1, h - 1, 4);
  ctx.fill();
  ctx.strokeStyle = palette.frameStroke;
  ctx.lineWidth = 1.1;
  beginRoundedRect(ctx, 0.5, 0.5, w - 1, h - 1, 4);
  ctx.stroke();

  const glass = ctx.createLinearGradient(0, 0, 0, h * 0.44);
  glass.addColorStop(0, palette.glassTop);
  glass.addColorStop(1, palette.glassBottom);
  ctx.fillStyle = glass;
  beginRoundedRect(ctx, 1.5, 1.5, w - 3, h * 0.5, 3.5);
  ctx.fill();

  // Dial fills the face (3px bezel) so it isn't squashed on the short 66px
  // dock canvas; the channel label sits inside the dial's bottom-left corner.
  const dialX = 3;
  const dialY = 3;
  const dialW = w - 6;
  const dialH = h - 6;
  const dialGrad = ctx.createLinearGradient(0, dialY, 0, dialY + dialH);
  dialGrad.addColorStop(0, palette.dialTop);
  dialGrad.addColorStop(0.52, palette.dialCenter);
  dialGrad.addColorStop(1, palette.dialBottom);
  ctx.fillStyle = dialGrad;
  beginRoundedRect(ctx, dialX, dialY, dialW, dialH, 3);
  ctx.fill();

  const glow = ctx.createRadialGradient(w / 2, dialY + dialH * 0.45, 2, w / 2, dialY + dialH * 0.5, dialW * 0.52);
  glow.addColorStop(0, palette.glassGlow);
  glow.addColorStop(1, 'rgba(0,0,0,0)');
  ctx.fillStyle = glow;
  beginRoundedRect(ctx, dialX, dialY, dialW, dialH, 3);
  ctx.fill();
  ctx.strokeStyle = palette.dialEdge;
  ctx.lineWidth = 1;
  beginRoundedRect(ctx, dialX + 0.5, dialY + 0.5, dialW - 1, dialH - 1, 2.5);
  ctx.stroke();

  const curveY = (t: number) => dialY + dialH * 0.63 - Math.sin(t * Math.PI) * dialH * 0.20;
  ctx.strokeStyle = palette.scaleLine;
  ctx.lineWidth = 1.25;
  ctx.beginPath();
  for (let i = 0; i <= 40; i++) {
    const t = i / 40;
    const x = dialX + t * dialW;
    const y = curveY(t);
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.stroke();

  const ticks = [0.08, 0.18, 0.28, 0.38, 0.50, 0.62, 0.72, 0.82, 0.92];
  ticks.forEach((t, idx) => {
    const x = dialX + t * dialW;
    const y = curveY(t);
    const yL = curveY(Math.max(0, t - 0.01));
    const yR = curveY(Math.min(1, t + 0.01));
    const tangent = Math.atan2(yR - yL, dialW * 0.02);
    const normal = tangent + Math.PI / 2;
    const major = idx % 2 === 0;
    const len = major ? 7.8 : 4.6;
    ctx.strokeStyle = major ? palette.tickMajor : palette.tickMinor;
    ctx.lineWidth = major ? 1 : 0.8;
    ctx.beginPath();
    ctx.moveTo(x, y);
    ctx.lineTo(x + Math.cos(normal) * len, y + Math.sin(normal) * len);
    ctx.stroke();
  });

  const wattLabels = [
    { t: 0.11, text: '.012' },
    { t: 0.28, text: '.12' },
    { t: 0.44, text: '1.2' },
    { t: 0.58, text: '12' },
    { t: 0.73, text: '120' },
    { t: 0.88, text: '1.2kW' },
  ];
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillStyle = palette.scaleText;
  ctx.font = 'bold 5.8px monospace';
  wattLabels.forEach(({ t, text }) => {
    ctx.fillText(text, dialX + t * dialW, curveY(t) - 8.7);
  });

  const dbLabels = [
    { t: 0.12, text: '-50' },
    { t: 0.28, text: '-40' },
    { t: 0.43, text: '-30' },
    { t: 0.58, text: '-20' },
    { t: 0.73, text: '-10' },
    { t: 0.86, text: '0' },
    { t: 0.94, text: '+3' },
  ];
  ctx.font = '5px monospace';
  dbLabels.forEach(({ t, text }) => {
    ctx.fillText(text, dialX + t * dialW, curveY(t) + 6.6);
  });

  ctx.fillStyle = palette.unitText;
  ctx.font = 'bold 4.8px monospace';
  ctx.fillText('WATTS', w / 2, dialY + dialH * 0.14);
  ctx.font = 'bold 4.9px monospace';
  ctx.fillText('DECIBELS', w / 2, dialY + dialH * 0.77);
  ctx.fillText('POWER OUTPUT', w / 2, dialY + dialH * 0.94);

  const DEG_MIN = 205;
  const DEG_MAX = 335;
  const degToRad = (d: number) => (d * Math.PI) / 180;
  const clamped = Math.max(0, Math.min(1, level));
  const ang = degToRad(DEG_MIN + Math.pow(clamped, 0.78) * (DEG_MAX - DEG_MIN));
  const cx = w / 2;
  const cy = dialY + dialH * 0.84;
  const needleLen = Math.min(dialW * 0.44, dialH * 0.76);
  const tipX = cx + Math.cos(ang) * needleLen;
  const tipY = cy + Math.sin(ang) * needleLen;

  ctx.shadowColor = palette.needleShadow;
  ctx.shadowBlur = 3.5;
  ctx.lineWidth = 1.25;
  ctx.strokeStyle = palette.needleCore;
  ctx.beginPath();
  ctx.moveTo(cx - Math.cos(ang) * 4.2, cy - Math.sin(ang) * 4.2);
  ctx.lineTo(tipX, tipY);
  ctx.stroke();
  ctx.shadowBlur = 0;

  ctx.lineWidth = 0.55;
  ctx.strokeStyle = palette.needleHighlight;
  ctx.beginPath();
  ctx.moveTo(cx, cy);
  ctx.lineTo(cx + Math.cos(ang) * (needleLen * 0.96), cy + Math.sin(ang) * (needleLen * 0.96));
  ctx.stroke();

  ctx.beginPath();
  ctx.arc(cx, cy, 3.4, 0, Math.PI * 2);
  ctx.fillStyle = palette.pivotOuter;
  ctx.fill();
  ctx.beginPath();
  ctx.arc(cx, cy, 1.6, 0, Math.PI * 2);
  ctx.fillStyle = palette.pivotInner;
  ctx.fill();
  ctx.strokeStyle = palette.pivotStroke;
  ctx.lineWidth = 0.5;
  ctx.beginPath();
  ctx.arc(cx, cy, 3.4, 0, Math.PI * 2);
  ctx.stroke();

  ctx.fillStyle = palette.channelText;
  ctx.font = 'bold 6px monospace';
  ctx.textAlign = 'left';
  ctx.fillText(label, dialX + 4, h - 8);
}

function MeterCanvas({
  analyser, channel, label, isPlaying, mode, width, height,
}: {
  analyser: AnalyserNode | null;
  channel: 'left' | 'right';
  label: string;
  isPlaying: boolean;
  mode: VizMode;
  width: number;
  height: number;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const rafRef    = useRef<number>(0);
  const peakRef   = useRef(0);
  const peakTtl   = useRef(0);
  const levelRef  = useRef(0);
  const dataArr   = useRef<Uint8Array<ArrayBuffer> | null>(null);

  useEffect(() => {
    if (analyser) dataArr.current = new Uint8Array(analyser.frequencyBinCount);
  }, [analyser]);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    // Needle-style modes share slower attack/decay than bar mode.
    const ATTACK      = mode === 'bars' ? 0.30 : 0.18;
    const DECAY       = mode === 'bars' ? 0.07 : 0.05;
    const PEAK_HOLD   = 55;
    const PEAK_DECAY  = 0.965;

    const draw = () => {
      rafRef.current = requestAnimationFrame(draw);
      let raw = 0;

      if (analyser && dataArr.current && isPlaying) {
        analyser.getByteTimeDomainData(dataArr.current);
        let sum = 0;
        for (let i = 0; i < dataArr.current.length; i++) {
          const v = (dataArr.current[i] - 128) / 128;
          sum += v * v;
        }
        raw = Math.sqrt(sum / dataArr.current.length);
      }

      // Fallback only when analyser is unavailable; otherwise always trust
      // measured audio so motion reflects real program material.
      const synthetic = getSyntheticVuLevel(
        isPlaying,
        Boolean(analyser),
        performance.now() / 1000,
        channel,
      );
      if (synthetic !== null) {
        raw = synthetic;
      }

      const target = isPlaying ? raw : 0;
      const s = target > levelRef.current ? ATTACK : DECAY;
      levelRef.current = levelRef.current * (1 - s) + target * s;

      if (levelRef.current >= peakRef.current) {
        peakRef.current = levelRef.current;
        peakTtl.current = PEAK_HOLD;
      } else {
        if (peakTtl.current > 0) {
          peakTtl.current -= 1;
        } else {
          peakRef.current *= PEAK_DECAY;
        }
      }

      try {
        if (mode === 'bars') {
          drawBarMeter(ctx, canvas.width, canvas.height, levelRef.current, peakRef.current, label);
        } else if (mode === 'needle') {
          drawNeedleMeter(ctx, canvas.width, canvas.height, levelRef.current, label);
        } else {
          drawHifiMeter(ctx, canvas.width, canvas.height, levelRef.current, label);
        }
      } catch (e) {
        console.error('[VU meter draw error]', e);
      }
    };

    draw();
    return () => cancelAnimationFrame(rafRef.current);
  }, [analyser, channel, label, isPlaying, mode]);

  return (
    <canvas
      ref={canvasRef}
      width={width}
      height={height}
      style={{ display: 'block', imageRendering: 'pixelated' }}
    />
  );
}

function WaveVisualizer({
  analyser, isPlaying, style, width, height,
}: {
  analyser: AnalyserNode | null;
  isPlaying: boolean;
  style: WaveStyle;
  width: number;
  height: number;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const rafRef    = useRef<number>(0);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !analyser) return;
    const ctx2d = canvas.getContext('2d')!;

    // Resolve CSS variables via documentElement — same approach as readNeedleThemeVarsFromCss().
    const cs     = getComputedStyle(document.documentElement);
    const accent = cs.getPropertyValue('--accent').trim() || '#4a9eff';
    const border = cs.getPropertyValue('--border').trim() || 'rgba(255,255,255,0.12)';
    // Derive a semi-transparent fill variant from the resolved accent.
    const accentFill = (() => {
      const tmp = document.createElement('canvas');
      tmp.width = tmp.height = 1;
      const t = tmp.getContext('2d')!;
      t.fillStyle = accent;
      t.fillRect(0, 0, 1, 1);
      const [r, g, b] = t.getImageData(0, 0, 1, 1).data;
      return `rgba(${r},${g},${b},0.55)`;
    })();

    const isFreq = style === 'freq' || style === 'mirror';
    const fftSize = isFreq ? 256 : 1024;
    if (analyser.fftSize !== fftSize) analyser.fftSize = fftSize;
    const bufLen = isFreq ? analyser.frequencyBinCount : analyser.fftSize;
    const buf    = new Uint8Array(bufLen);

    const drawIdle = () => {
      ctx2d.clearRect(0, 0, width, height);
      ctx2d.fillStyle = border;
      ctx2d.fillRect(0, height / 2 - 1, width, 2);
    };

    const drawFreqBars = () => {
      analyser.getByteFrequencyData(buf);
      ctx2d.clearRect(0, 0, width, height);
      const barW = (width / bufLen) * 2.2;
      for (let i = 0, x = 0; i < bufLen && x < width; i++, x += barW) {
        const v    = buf[i] / 255;
        const barH = v * height;
        if (barH < 1) continue;
        const grad = ctx2d.createLinearGradient(0, height - barH, 0, height);
        grad.addColorStop(0, accent);
        grad.addColorStop(1, 'rgba(0,0,0,0.15)');
        ctx2d.fillStyle = grad;
        ctx2d.fillRect(x, height - barH, Math.max(1, barW - 1), barH);
      }
    };

    const drawMirrorBars = () => {
      analyser.getByteFrequencyData(buf);
      ctx2d.clearRect(0, 0, width, height);
      const mid  = height / 2;
      const barW = (width / bufLen) * 2.2;
      for (let i = 0, x = 0; i < bufLen && x < width; i++, x += barW) {
        const v    = buf[i] / 255;
        const half = v * mid;
        if (half < 1) continue;
        const grad = ctx2d.createLinearGradient(0, mid - half, 0, mid + half);
        grad.addColorStop(0,   'rgba(0,0,0,0.1)');
        grad.addColorStop(0.5, accent);
        grad.addColorStop(1,   'rgba(0,0,0,0.1)');
        ctx2d.fillStyle = grad;
        ctx2d.fillRect(x, mid - half, Math.max(1, barW - 1), half * 2);
      }
    };

    const drawScope = () => {
      analyser.getByteTimeDomainData(buf);
      ctx2d.clearRect(0, 0, width, height);
      ctx2d.strokeStyle = accent;
      ctx2d.lineWidth   = 1.5;
      ctx2d.beginPath();
      const sliceW = width / bufLen;
      for (let i = 0; i < bufLen; i++) {
        const y = (buf[i] / 128.0) * (height / 2);
        if (i === 0) ctx2d.moveTo(0, y);
        else         ctx2d.lineTo(i * sliceW, y);
      }
      ctx2d.stroke();
    };

    const drawFill = () => {
      analyser.getByteTimeDomainData(buf);
      ctx2d.clearRect(0, 0, width, height);
      const sliceW = width / bufLen;

      // filled area
      const areaGrad = ctx2d.createLinearGradient(0, 0, 0, height);
      areaGrad.addColorStop(0, accentFill);
      areaGrad.addColorStop(1, 'rgba(0,0,0,0)');
      ctx2d.fillStyle = areaGrad;
      ctx2d.beginPath();
      ctx2d.moveTo(0, height);
      for (let i = 0; i < bufLen; i++) {
        ctx2d.lineTo(i * sliceW, (buf[i] / 128.0) * (height / 2));
      }
      ctx2d.lineTo(width, height);
      ctx2d.closePath();
      ctx2d.fill();

      // outline on top
      ctx2d.strokeStyle = accent;
      ctx2d.lineWidth   = 1.5;
      ctx2d.beginPath();
      for (let i = 0; i < bufLen; i++) {
        const y = (buf[i] / 128.0) * (height / 2);
        if (i === 0) ctx2d.moveTo(0, y);
        else         ctx2d.lineTo(i * sliceW, y);
      }
      ctx2d.stroke();
    };

    const drawMap: Record<WaveStyle, () => void> = {
      freq: drawFreqBars, mirror: drawMirrorBars, scope: drawScope, fill: drawFill,
    };

    const loop = () => {
      rafRef.current = requestAnimationFrame(loop);
      drawMap[style]();
    };

    if (isPlaying) loop(); else drawIdle();
    return () => cancelAnimationFrame(rafRef.current);
  }, [analyser, isPlaying, style, width, height]);

  return <canvas ref={canvasRef} width={width} height={height} style={{ display: 'block' }} />;
}

// ─────────────────────────────────────────────────────────────────────────────
// VizModeSelector — one icon button per visualizer mode (under the meters)
// ─────────────────────────────────────────────────────────────────────────────

const VIZ_ICON_PROPS = {
  width: 12, height: 12, viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor',
  strokeWidth: 2.5, strokeLinecap: 'round', strokeLinejoin: 'round', 'aria-hidden': true,
} as const;

function VizModeIcon({ mode }: { mode: VizMode }) {
  if (mode === 'bars') return <svg {...VIZ_ICON_PROPS}><path d="M5 20V10M12 20V4M19 20v-7" /></svg>;
  if (mode === 'needle') return <svg {...VIZ_ICON_PROPS}><path d="M4 17a8 8 0 0 1 16 0" /><path d="M12 17l4-6" /></svg>;
  if (mode === 'hifi') return <svg {...VIZ_ICON_PROPS}><rect x="3" y="6" width="18" height="12" rx="2" /><circle cx="9" cy="12" r="2" /><path d="M15 10h3M15 14h3" /></svg>;
  return <svg {...VIZ_ICON_PROPS}><path d="M2 12c2-4 4-4 6 0s4 4 6 0 4-4 6 0" /></svg>;
}

function VizModeSelector({ mode, onSelect }: { mode: VizMode; onSelect: (m: VizMode) => void }) {
  return (
    <div role="group" aria-label="Visualizer mode" style={P.vizSelector}>
      {VIZ_MODES.map(m => {
        const active = m === mode;
        const label = getVizModeLabel(m);
        return (
          <button
            key={m}
            type="button"
            aria-label={label}
            title={label}
            aria-pressed={active}
            onClick={() => onSelect(m)}
            style={{ ...P.vizSelectorBtn, ...(active ? P.vizSelectorBtnActive : {}) }}
          >
            <VizModeIcon mode={m} />
          </button>
        );
      })}
    </div>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// StereoVU — manages Web Audio graph, renders both channels + mode selector
// ─────────────────────────────────────────────────────────────────────────────

function StereoVU({
  analyser, isPlaying, mode, onSelectMode,
}: {
  analyser: AnalyserNode | null;
  isPlaying: boolean;
  mode: VizMode;
  onSelectMode: (mode: VizMode) => void;
}) {
  // The analyser is created and owned by Player (tapped off the same
  // MediaElementAudioSourceNode the parametric EQ chain uses for the active
  // slot) and swapped in here as it changes. A <audio> element may only ever
  // be associated with ONE MediaElementAudioSourceNode for its lifetime, so
  // this component must not create its own — doing so throws on the second
  // caller and previously left the meter stuck on its synthetic fallback
  // animation whenever the EQ chain's setup won that race.
  const analyserL = analyser;
  const analyserR = analyser;

  // TEMP DIAGNOSTIC — remove once the iPad/Safari VU meter fix is confirmed.
  // Enable with ?vudebug=1 in the URL; no effect otherwise on any platform.
  const vuDebugOn = typeof window !== 'undefined' && new URLSearchParams(window.location.search).get('vudebug') === '1';

  // Merged mono analyser for the wave visualizer
  const mergedAnalyserRef = useRef<AnalyserNode | null>(null);
  useEffect(() => {
    if (!analyserL || !analyserR) return;
    if (isNativeAnalyser(analyserL)) {
      // The desktop engine's stand-in is already a mono mix.
      mergedAnalyserRef.current = analyserL;
      return () => { mergedAnalyserRef.current = null; };
    }
    const audioCtx = analyserL.context;
    const merger   = audioCtx.createChannelMerger(2);
    analyserL.connect(merger, 0, 0);
    analyserR.connect(merger, 0, 1);
    const merged = audioCtx.createAnalyser();
    merged.fftSize = 256;
    merged.smoothingTimeConstant = 0.78;
    merger.connect(merged);
    mergedAnalyserRef.current = merged;
    return () => {
      try { merger.disconnect(); merged.disconnect(); } catch {}
      mergedAnalyserRef.current = null;
    };
  }, [analyserL, analyserR]);

  // Wave sub-style state
  const [waveStyle, setWaveStyle] = useState<WaveStyle>(() =>
    normalizeWaveStyle(localStorage.getItem(WAVE_STYLE_KEY))
  );
  const cycleWaveStyle = useCallback(() => {
    setWaveStyle(s => {
      const next = getNextWaveStyle(s);
      localStorage.setItem(WAVE_STYLE_KEY, next);
      return next;
    });
  }, []);

  // Canvas sizes per mode
  const isNeedleLike = mode !== 'bars';
  const mW = 112;
  // 66 + 4 gap + 22 selector row fits the 116px desktop dock.
  const mH = 66;

  const miniButtonStyle: React.CSSProperties = {
    background: 'color-mix(in srgb, var(--text) 6%, transparent)',
    border: `1px solid ${PLAYER_THEME_TOKENS.border}`,
    borderRadius: 3, padding: '1px 5px',
    color: PLAYER_THEME_TOKENS.textMuted, fontSize: 10, fontFamily: PLAYER_THEME_TOKENS.font,
    cursor: 'pointer', letterSpacing: 0.5, lineHeight: '14px',
  };

  return (
    <div style={{
      display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center', gap: 4,
      padding: '0 8px',
      borderLeft: `1px solid ${PLAYER_THEME_TOKENS.border}`,
      borderRight: `1px solid ${PLAYER_THEME_TOKENS.border}`,
      height: '100%', position: 'relative',
    }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: isNeedleLike ? 2 : 3 }}>
      {mode === 'bars' && (
        <div style={{
          writingMode: 'vertical-rl', fontSize: 9, fontWeight: 700,
          letterSpacing: 3, color: PLAYER_THEME_TOKENS.textMuted, userSelect: 'none',
          fontFamily: PLAYER_THEME_TOKENS.font, marginRight: 1, textTransform: 'uppercase',
        }}>VU</div>
      )}

      {mode === 'wave' ? (
        <div style={{ position: 'relative' }}>
          <WaveVisualizer
            analyser={mergedAnalyserRef.current}
            isPlaying={isPlaying}
            style={waveStyle}
            width={mW * 2 + 8}
            height={mH}
          />
          {/* Sub-style cycle button — bottom-left of the visualizer canvas */}
          <button
            onClick={cycleWaveStyle}
            title={`Wave style: ${waveStyle} — click to change`}
            style={{ position: 'absolute', bottom: 6, left: 6, ...miniButtonStyle }}
          >
            {waveStyleLabel(waveStyle)}
          </button>
        </div>
      ) : (
        <>
          <MeterCanvas analyser={analyserL} channel="left"  label="L" isPlaying={isPlaying} mode={mode} width={mW} height={mH} />
          <MeterCanvas analyser={analyserR} channel="right" label="R" isPlaying={isPlaying} mode={mode} width={mW} height={mH} />
        </>
      )}
      </div>
      <VizModeSelector mode={mode} onSelect={onSelectMode} />
      {vuDebugOn && (
        <div style={{
          position: 'fixed', left: 4, bottom: 4, zIndex: 9999,
          background: 'rgba(0,0,0,0.85)', color: '#0f0', fontSize: 13,
          fontFamily: 'monospace', padding: '4px 6px', borderRadius: 4,
          maxWidth: '90vw', wordBreak: 'break-all', pointerEvents: 'none',
        }}>
          VU: analyser={analyser ? 'set' : 'null'} | ctx={analyser?.context.state ?? 'none'}
        </div>
      )}
    </div>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// Slider
// ─────────────────────────────────────────────────────────────────────────────

function Slider({ value, max, onChange, onSeekStart, onSeekEnd, color = PLAYER_THEME_TOKENS.accent, thin = false, vertical = false, verticalHeight = 64, fill, trackHeight, trackStyle, thumbStyle }: {
  value: number; max: number; onChange: (v: number) => void;
  onSeekStart?: () => void; onSeekEnd?: () => void;
  color?: string; thin?: boolean; vertical?: boolean; verticalHeight?: number;
  /** CSS background for the filled part (overrides `color`), e.g. Vintage stripes. */
  fill?: string;
  /** Horizontal track thickness in px (overrides `thin`). */
  trackHeight?: number;
  /** Horizontal track / thumb overrides (e.g. the Vintage tuning dial). */
  trackStyle?: React.CSSProperties;
  thumbStyle?: React.CSSProperties;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const dragging = useRef(false);
  const calc = useCallback((e: MouseEvent | React.MouseEvent) => {
    const rect = ref.current!.getBoundingClientRect();
    if (vertical) {
      return Math.max(0, Math.min(1, 1 - (e.clientY - rect.top) / rect.height)) * max;
    }
    return Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width)) * max;
  }, [max, vertical]);
  const onMouseDown = (e: React.MouseEvent) => {
    dragging.current = true; onSeekStart?.(); onChange(calc(e));
    const move = (ev: MouseEvent) => { if (dragging.current) onChange(calc(ev)); };
    const up   = (ev: MouseEvent) => {
      if (dragging.current) { dragging.current = false; onChange(calc(ev)); onSeekEnd?.(); }
      window.removeEventListener('mousemove', move); window.removeEventListener('mouseup', up);
    };
    window.addEventListener('mousemove', move); window.addEventListener('mouseup', up);
  };
  const pct = max > 0 ? Math.min(100, (value / max) * 100) : 0;
  const h = trackHeight ?? (thin ? 3 : 4);
  if (vertical) {
    return (
      <div ref={ref} onMouseDown={onMouseDown} style={{ width: h+8, height: verticalHeight, display: 'flex', justifyContent: 'center', cursor: 'pointer', userSelect: 'none' }}>
        <div style={{ width: h, flex: 1, backgroundColor: PLAYER_THEME_TOKENS.border, borderRadius: h, position: 'relative' }}>
          <div style={{ position: 'absolute', left: 0, bottom: 0, width: '100%', height: `${pct}%`, backgroundColor: color, borderRadius: h }} />
          <div style={{ position: 'absolute', left: '50%', bottom: `${pct}%`, transform: 'translate(-50%, 50%)', width: thin?10:12, height: thin?10:12, backgroundColor: PLAYER_THEME_TOKENS.text, borderRadius: '50%', boxShadow: '0 1px 4px rgba(0,0,0,0.35)' }} />
        </div>
      </div>
    );
  }
  return (
    <div ref={ref} onMouseDown={onMouseDown} style={{ flex: 1, height: h+8, display: 'flex', alignItems: 'center', cursor: 'pointer', userSelect: 'none' }}>
      <div style={{ flex: 1, height: h, backgroundColor: PLAYER_THEME_TOKENS.border, borderRadius: h, position: 'relative', ...trackStyle }}>
        <div style={{ position: 'absolute', left: 0, top: 0, height: '100%', width: `${pct}%`, background: fill ?? color, borderRadius: h }} />
        <div style={{ position: 'absolute', top: '50%', left: `${pct}%`, transform: 'translate(-50%,-50%)', width: thin?10:12, height: thin?10:12, backgroundColor: PLAYER_THEME_TOKENS.text, borderRadius: '50%', boxShadow: '0 1px 4px rgba(0,0,0,0.35)', ...thumbStyle }} />
      </div>
    </div>
  );
}

// ─────────────────────────────────────────────────────────────────────────────
// Queue Panel
// ─────────────────────────────────────────────────────────────────────────────

function QueuePanel({ queue, currentIndex, onSelect, onRemove, onClear, onClose, onOpenArtist, lockSelect, lockEdit, jukebox, onOpenJukebox, bottom = DESKTOP_PLAYER_DOCK_HEIGHT }: {
  queue: Track[]; currentIndex: number;
  onSelect: (i: number) => void; onRemove: (i: number) => void;
  onClear: () => void; onClose: () => void;
  /** Opens a credited artist; without it the artist line stays text. */
  onOpenArtist?: (artist: ArtistLink) => void;
  lockSelect?: boolean;
  lockEdit?: boolean;
  /** Guest jukebox on the speaker that plays this queue, when it is allowed. */
  jukebox?: JukeboxControls | null;
  onOpenJukebox?: () => void;
  bottom?: number;
}) {
  const popupBottom = bottom + DESKTOP_PLAYER_POPUP_GAP;
  return (
    <div
      role="dialog"
      aria-label="Playback queue"
      data-ui-region="playback-queue"
      style={{
        ...hybridAudioPanelStyles.popup,
        position: 'fixed',
        right: 12,
        bottom: popupBottom,
        width: 352,
        display: 'flex',
        flexDirection: 'column',
        maxHeight: `calc(100vh - ${popupBottom + 12}px)`,
        zIndex: 200,
        fontFamily: PLAYER_THEME_TOKENS.font,
      }}
    >
      <div style={hybridAudioPanelStyles.header}>
        <span style={hybridAudioPanelStyles.title}>Up next <span style={{ color: 'var(--text-muted)', fontWeight: 600 }}>· {queue.length}</span></span>
        <div style={hybridAudioPanelStyles.headerActions}>
          {jukebox && onOpenJukebox ? (
            <JukeboxButton jukebox={jukebox} onClick={onOpenJukebox} style={{ width: 32, minWidth: 32, height: 32 }} />
          ) : null}
          <button
            type="button"
            disabled={lockEdit}
            onClick={onClear}
            style={{
              ...hybridControlStyles.secondaryButton,
              minHeight: 32,
              padding: '6px 10px',
              ...(lockEdit ? hybridControlStyles.disabled : {}),
            }}
          >
            Clear
          </button>
          <button type="button" aria-label="Close queue" onClick={onClose} style={{ ...hybridControlStyles.iconButton, width: 32, minWidth: 32, height: 32 }}>
            <CloseIcon />
          </button>
        </div>
      </div>
      <div role="listbox" aria-label="Queued tracks" style={hybridAudioPanelStyles.list}>
        {queue.length === 0 && <div style={hybridAudioPanelStyles.empty}>Your queue is empty.</div>}
        {queue.map((track, i) => (
          <div
            key={`${track.id}-${i}`}
            role="option"
            aria-selected={i === currentIndex}
            tabIndex={lockSelect ? -1 : 0}
            style={{
              ...hybridAudioPanelStyles.listRow,
              ...(i === currentIndex ? hybridAudioPanelStyles.listRowActive : {}),
              cursor: lockSelect ? 'default' : 'pointer',
            }}
            onClick={() => { if (!lockSelect) onSelect(i); }}
            onKeyDown={(event) => {
              if (lockSelect || (event.key !== 'Enter' && event.key !== ' ')) return;
              event.preventDefault();
              onSelect(i);
            }}
          >
            <div style={{ flex: 1, minWidth: 0 }}>
              <div style={{ fontSize: 14, fontWeight: i === currentIndex ? 700 : 550, color: PLAYER_THEME_TOKENS.text, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{track.title || track.file_name}</div>
              <div style={{ fontSize: 13, color: PLAYER_THEME_TOKENS.textMuted, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', ...(track.artists?.length && onOpenArtist ? WRAP_LINKS : {}) }}>
                {track.artists?.length && onOpenArtist
                  ? <ArtistLinks text={track.artist} artists={track.artists} onOpenArtist={onOpenArtist} />
                  : track.artist || 'Unknown artist'}
              </div>
              {track.requested_by ? <RequestedBy name={track.requested_by} /> : null}
            </div>
            {track.radio_reason ? <RadioReasonChip reason={track.radio_reason} /> : null}
            <button
              type="button"
              aria-label={`Remove ${track.title || track.file_name} from queue`}
              disabled={lockEdit}
              onClick={e => { e.stopPropagation(); if (!lockEdit) onRemove(i); }}
              style={{
                ...hybridControlStyles.iconButton,
                width: 30,
                minWidth: 30,
                height: 30,
                background: 'transparent',
                ...(lockEdit ? hybridControlStyles.disabled : {}),
              }}
            >
              <CloseIcon />
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}

/** The host's guest jukebox panel, in the queue panel's place. */
function JukeboxPopup({ jukebox, onClose, bottom }: { jukebox: JukeboxControls; onClose: () => void; bottom: number }) {
  const popupBottom = bottom + DESKTOP_PLAYER_POPUP_GAP;
  return (
    <div
      role="dialog"
      aria-label={JUKEBOX_TITLE}
      data-ui-region="guest-jukebox"
      style={{
        ...hybridAudioPanelStyles.popup,
        position: 'fixed',
        right: 12,
        bottom: popupBottom,
        width: 352,
        display: 'flex',
        flexDirection: 'column',
        maxHeight: `calc(100vh - ${popupBottom + 12}px)`,
        zIndex: 200,
        fontFamily: PLAYER_THEME_TOKENS.font,
      }}
    >
      <div style={hybridAudioPanelStyles.header}>
        <span style={hybridAudioPanelStyles.title}>{JUKEBOX_TITLE}</span>
        <button type="button" aria-label="Close" onClick={onClose} style={{ ...hybridControlStyles.iconButton, width: 32, minWidth: 32, height: 32 }}>
          <CloseIcon />
        </button>
      </div>
      <div style={hybridAudioPanelStyles.body}>
        <JukeboxPanel jukebox={jukebox} />
      </div>
    </div>
  );
}

/** Play On picker popup, positioned and styled like the queue panel (plan 8.6). */
function OutputPanel({ playOn, onClose, anchorRef, popupVars, bottom = DESKTOP_PLAYER_DOCK_HEIGHT }: {
  playOn: PlayOnApi;
  onClose: () => void;
  anchorRef: React.RefObject<HTMLElement | null>;
  popupVars: React.CSSProperties;
  bottom?: number;
}) {
  const panelRef = useRef<HTMLDivElement | null>(null);
  const { watchRenderers } = playOn;
  useEffect(() => watchRenderers(), [watchRenderers]);
  useEffect(() => {
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (target && (panelRef.current?.contains(target) || anchorRef.current?.contains(target))) return;
      onClose();
    };
    const onKeyDown = (event: KeyboardEvent) => { if (event.key === 'Escape') onClose(); };
    window.addEventListener('pointerdown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [anchorRef, onClose]);
  const popupBottom = bottom + DESKTOP_PLAYER_POPUP_GAP;
  const count = 1 + pickerRenderers(playOn.renderers).length;
  return (
    <div
      ref={panelRef}
      role="dialog"
      aria-label="Play on"
      data-ui-region="play-on"
      style={{
        ...popupVars,
        ...hybridAudioPanelStyles.popup,
        position: 'fixed',
        right: 12,
        bottom: popupBottom,
        width: 352,
        display: 'flex',
        flexDirection: 'column',
        maxHeight: `calc(100vh - ${popupBottom + 12}px)`,
        zIndex: 200,
        fontFamily: PLAYER_THEME_TOKENS.font,
      }}
    >
      <div style={hybridAudioPanelStyles.header}>
        <span style={hybridAudioPanelStyles.title}>Play on <span style={{ color: 'var(--text-muted)', fontWeight: 600 }}>· {count}</span></span>
        <div style={hybridAudioPanelStyles.headerActions}>
          <button
            type="button"
            aria-label="Search for speakers"
            title="Search for speakers"
            disabled={playOn.discovering}
            onClick={playOn.refreshRenderers}
            style={{ ...hybridControlStyles.iconButton, width: 32, minWidth: 32, height: 32 }}
          >
            <RefreshIcon style={playOn.discovering ? { animation: 'sidebarScanSpin 1.15s linear infinite' } : undefined} />
          </button>
          <button type="button" aria-label="Close" onClick={onClose} style={{ ...hybridControlStyles.iconButton, width: 32, minWidth: 32, height: 32 }}>
            <CloseIcon />
          </button>
        </div>
      </div>
      <OutputPickerList
        playOn={playOn}
        onPicked={onClose}
        onOpenSettings={playOn.openSettings ? () => { onClose(); playOn.openSettings?.(); } : undefined}
        onOpenAudioSettings={playOn.openAudioSettings ? () => { onClose(); playOn.openAudioSettings?.(); } : undefined}
      />
    </div>
  );
}

/** The Hi-Res output's format badge, left of the time; its tooltip lists File, To the DAC and Device. */
function NativeFormatBadge({ badge }: { badge: NativeBadge }) {
  const [open, setOpen] = useState(false);
  const Icon = BADGE_ICONS[badge.icon];
  const tipId = 'native-format-tip';
  return (
    <span style={{ position: 'relative', display: 'inline-flex', flexShrink: 0 }}>
      <button
        type="button"
        aria-describedby={open ? tipId : undefined}
        onMouseEnter={() => setOpen(true)}
        onMouseLeave={() => setOpen(false)}
        onFocus={() => setOpen(true)}
        onBlur={() => setOpen(false)}
        style={{
          display: 'inline-flex', alignItems: 'center', gap: 5, padding: '3px 9px', borderRadius: 999, font: 'inherit',
          fontSize: 12, fontWeight: 700, whiteSpace: 'nowrap', cursor: 'default',
          border: badge.accent ? '1px solid color-mix(in srgb, var(--accent) 55%, transparent)' : '1px solid var(--border)',
          background: badge.accent ? 'var(--accent-soft, color-mix(in srgb, var(--accent) 14%, transparent))' : 'transparent',
          color: badge.accent ? 'var(--accent)' : 'var(--text-muted)',
        }}
      >
        <Icon size={13} />
        {badge.label}
      </button>
      {open ? (
        <span
          id={tipId}
          role="tooltip"
          style={{
            position: 'absolute', bottom: 'calc(100% + 8px)', left: 0, zIndex: 50, width: 280, padding: '10px 12px',
            borderRadius: 10, background: 'var(--surface, #18181b)', border: '1px solid var(--border)',
            boxShadow: '0 10px 24px rgba(0,0,0,0.35)', fontSize: 12, color: 'var(--text)', display: 'grid', gap: 6,
          }}
        >
          <span style={{ display: 'grid', gridTemplateColumns: '78px 1fr', rowGap: 4 }}>
            {badge.rows.map(([k, v]) => (
              <React.Fragment key={k}>
                <span style={{ color: 'var(--text-muted)' }}>{k}</span>
                <span>{v}</span>
              </React.Fragment>
            ))}
          </span>
          <span style={{ color: badge.accent ? 'var(--accent)' : 'var(--text-muted)' }}>{badge.note}</span>
        </span>
      ) : null}
    </span>
  );
}

/** Inline Play On notice in the dock progress-row slot (no toasts, plan 8.7). */
function PlayOnNoticeLine({ notice }: { notice: PlayOnNotice }) {
  const color = notice.tone === 'danger' ? 'var(--danger, #ef4444)'
    : notice.tone === 'warning' ? 'var(--warning, #f59e0b)'
      : PLAYER_THEME_TOKENS.textMuted;
  return (
    <div role="status" style={{ flex: 1, minWidth: 0, display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 10, fontSize: 13, minHeight: 22 }}>
      <span style={{ color, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{notice.text}</span>
      {notice.action ? (
        <button
          type="button"
          onClick={notice.action.run}
          style={{ ...hybridControlStyles.secondaryButton, flexShrink: 0, minHeight: 28, padding: '4px 10px', fontSize: 13 }}
        >
          {notice.action.label}
        </button>
      ) : null}
    </div>
  );
}

/** Renderer position now: extrapolated while playing, clamped to the duration. */
export function remotePositionAt(remote: PlayerRemoteView, now: number, fallbackDuration = 0): number {
  const duration = remote.durationSec ?? fallbackDuration;
  const elapsed = remote.status === 'playing' ? Math.max(0, now - remote.positionAt) / 1000 : 0;
  const position = remote.positionSec + elapsed;
  return duration > 0 ? Math.min(position, duration) : position;
}

function PlayerAdaptiveAccent({ imageUrl, enabled }: { imageUrl: string | null; enabled: boolean }) {
  useAdaptiveAccentEnabled(imageUrl, enabled);
  return null;
}

// ─────────────────────────────────────────────────────────────────────────────
// Player
// ─────────────────────────────────────────────────────────────────────────────

/** Player is part of this module's public API. */
export default function Player({
  state,
  onStateChange,
  ffmpegAvailable,
  onOpenArtist,
  onOpenArtistById,
  onOpenAlbum,
  playbackMode = 'standard',
  vinylHardcore = false,
  vinylNeedleDrop = false,
  vinylAnalogFxDisabled = false,
  vinylNeedleDropIntensity = 0.65,
  loudnessMode = 'off',
  loudnessPreampDb = 0,
  headless = false,
  onPlaybackSnapshotChange,
  onEqControlsChange,
  onTransportControlsChange,
  onSleepTimerChange,
  hybridPreview = false,
  adaptiveAccentEnabled = true,
  shuffled: shuffledProp,
  repeatMode: repeatModeProp,
  onShuffledChange,
  onRepeatModeChange,
}: PlayerProps) {
  const audioRef    = useRef<HTMLAudioElement | null>(null);
  const audioBRef   = useRef<HTMLAudioElement | null>(null);
  const activeSlotRef = useRef<'A' | 'B'>('A');
  const [audioElForVu, setAudioElForVu] = useState<HTMLAudioElement | null>(null);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration,    setDuration]    = useState(0);
  const [volume,      setVolume]      = useState(0.5);
  const [muted,       setMuted]       = useState(false);
  const vintage = useVintageStyle();
  const ctrlBtn: React.CSSProperties = vintage ? { ...P.ctrlBtn, ...vintage.styles.dockCtrlBtn } : P.ctrlBtn;
  // Popups rendered inside the dark-scoped dock get the page palette back (matches the queue panel).
  const dockPopupVars = useMemo(
    () => (vintage ? getVintagePageVars(vintage) as React.CSSProperties : {}),
    [vintage],
  );
  const [eqOpen,      setEqOpen]      = useState(false);
  const [autoEqEnabled, setAutoEqEnabled] = useState(false);
  // "Use my saved EQ": off until the user turns it on (or, from phase 4, saves a first curve).
  const [savedEqEnabled, setSavedEqEnabled] = useState(false);
  // The curve the song in the active slot plays: Auto EQ's or a saved one. `parametricBands` is always the
  // user's own EQ.
  const [slotEqPlaying, setSlotEqPlaying] = useState<SlotEq | null>(null);
  const [savedEqWatchers, setSavedEqWatchers] = useState(0);
  // The saved curves of the song playing now, for the panel.
  const [currentSavedView, setCurrentSavedView] = useState<{ id: string; view: SavedEqView } | null>(null);
  const [savedEqRevision, setSavedEqRevision] = useState(0);
  const [parametricBands, setParametricBands] = useState<ParametricEqBand[]>(() => DEFAULT_PARAMETRIC_BANDS.map((b) => ({ ...b })));
  const [parametricProfile, setParametricProfile] = useState<string>('Manual');
  const [customParametricProfiles, setCustomParametricProfiles] = useState<ParametricEqProfile[]>([]);
  const [newParametricProfileName, setNewParametricProfileName] = useState('');
  const [showQueue,   setShowQueue]   = useState(false);
  const [localRepeatMode, setLocalRepeatMode] = useState<'off' | 'one' | 'all'>('off');
  const [localShuffled,   setLocalShuffled]   = useState(false);
  const repeatMode = repeatModeProp ?? localRepeatMode;
  const shuffled = shuffledProp ?? localShuffled;
  const setRepeatMode = useCallback((mode: 'off' | 'one' | 'all') => {
    if (onRepeatModeChange) onRepeatModeChange(mode);
    else setLocalRepeatMode(mode);
  }, [onRepeatModeChange]);
  const setShuffled = useCallback((next: boolean) => {
    if (onShuffledChange) onShuffledChange(next);
    else setLocalShuffled(next);
  }, [onShuffledChange]);
  const [lyricsOpen,  setLyricsOpen]  = useState(false);
  const [lyricsLoading, setLyricsLoading] = useState(false);
  const [lyricsText, setLyricsText] = useState('');
  const [lyricsError, setLyricsError] = useState<string | null>(null);
  const [lyricsSource, setLyricsSource] = useState<'cache' | 'lrclib' | 'lyrics.ovh' | null>(null);
  const [lyricsTrackId, setLyricsTrackId] = useState<ClientEntityId | null>(null);
  const [lyricsSynced, setLyricsSynced] = useState<Array<{ time: number; text: string }>>([]);
  const [karaokeMode, setKaraokeMode] = useState(false);
  const lyricsBodyRef = useRef<HTMLDivElement | null>(null);
  const syncedLineRefs = useRef<Array<HTMLDivElement | null>>([]);
  const repeatModeRef = useRef<'off' | 'one' | 'all'>('off');
  repeatModeRef.current = repeatMode;
  const [seeking,     setSeeking]     = useState(false);
  const [loading,     setLoading]     = useState(false);
  const [audioError,  setAudioError]  = useState<string | null>(null);
  const [waveform,    setWaveform]    = useState<TrackWaveform | null>(null);
  const [waveformStatus, setWaveformStatus] = useState<WaveformBarStatus>('loading');
  const [sonicFingerprint, setSonicFingerprint] = useState<SonicFingerprint | null>(null);
  const [sonicFingerprintChecked, setSonicFingerprintChecked] = useState(false);
  const [showSonicFingerprint, setShowSonicFingerprint] = useState(false);
  const [audioReady,  setAudioReady]  = useState(false);
  const dockRef = useRef<HTMLDivElement | null>(null);
  const [dockWidth, setDockWidth] = useState(0);
  useEffect(() => {
    const el = dockRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return undefined;
    const update = () => setDockWidth(el.clientWidth);
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => observer.disconnect();
  }, [headless]);
  const showMeters = shouldShowDockMeters(dockWidth);
  const [vizMode,     setVizMode]     = useState<VizMode>(() => {
    try { return normalizeVizMode(localStorage.getItem('vizMode')); } catch { return DEFAULT_VIZ_MODE; }
  });
  const seekValueRef = useRef(0);
  const waveformPollRef = useRef<number | null>(null);
  const waveformTrackIdRef = useRef<ClientEntityId | null>(null);
  // Tracks the stream URL that was last loaded into the audio element.
  // Used to detect when the noTranscode cookie changed so we can reload the
  // src before playing, even when currentTrack?.id hasn't changed.
  const loadedUrlRef = useRef('');
  // Set during zero-gap/crossfade handoff so index changes do not force-reload
  // a standby track that is already in-progress.
  const handoffInProgressRef = useRef(false);
  // If direct streaming fails for the current track, retry once with server
  // transcoding and keep that URL for pause/resume on the same track.
  const forceTranscodeForTrackRef = useRef(false);
  const lastNeedleDropTokenRef = useRef(-1);
  const wasPlayingRef = useRef(false);
  const eqPopupRef = useRef<HTMLDivElement | null>(null);
  // Both slots share one AudioContext, so a crossfade follows one clock. A media element can only ever have ONE
  // MediaElementAudioSourceNode, so everything that needs its sound (EQ, levelling, VU meter) uses this graph:
  // creating a second one throws (and once left the VU meter stuck on its synthetic fallback animation).
  const audioCtxRef = useRef<AudioContext | null>(null);
  const slotGraphRef = useRef<Record<Slot, SlotGraph | null>>({ A: null, B: null });
  // Fade level of each slot, 1 for the song playing. Without a graph it is part of the element's volume.
  const slotFadeRef = useRef<Record<Slot, number>>({ A: 1, B: 1 });
  // The volume and mute the user hears, sleep fade included.
  const outputLevelRef = useRef({ volume: 1, muted: false });
  // Loudness levelling: one gain per slot, set for the track loaded into that slot (wip/loudness-levelling-plan.md §7).
  const loudnessCacheRef = useRef(new Map<string, { data: TrackLoudness | null; at: number }>());
  const slotLoudnessRef = useRef<Record<'A' | 'B', { track: Track | null; albumContext: boolean }>>({
    A: { track: null, albumContext: false },
    B: { track: null, albumContext: false },
  });
  const slotGainDbRef = useRef<Record<'A' | 'B', number>>({ A: 0, B: 0 });
  /** Called when a slot's gain or curve changes (the desktop engine follows them). */
  const slotSoundChangedRef = useRef<() => void>(() => {});
  const [slotGainDb, setSlotGainDb] = useState<Record<'A' | 'B', number>>({ A: 0, B: 0 });
  const loudnessPrefsRef = useRef({ mode: loudnessMode, preampDb: loudnessPreampDb });
  loudnessPrefsRef.current = { mode: loudnessMode, preampDb: loudnessPreampDb };
  const [analyserForVu, setAnalyserForVu] = useState<AnalyserNode | null>(null);
  const autoEqLoadedRef = useRef(false);

  // Keeps the VU meter's analyser in lockstep with whichever audio element is
  // currently active (mirrors setAudioElForVu). Returns null if the EQ chain
  // (and therefore the analyser tap) hasn't been created for that element yet
  // — it will follow once the first user-gesture EQ setup runs.
  const selectVuElement = useCallback((el: HTMLAudioElement | null) => {
    setAudioElForVu(el);
    const { A, B } = slotGraphRef.current;
    const graph = el && [A, B].find((candidate) => candidate?.element === el);
    setAnalyserForVu(graph ? graph.analyser : null);
  }, []);

  // ─── Progress-tracking refs ─────────────────────────────────────────────
  const currentTimeRef = useRef(0);       // stale-closure-safe current time
  const pendingSeekRef = useRef<number | null>(null); // seek to apply on canplay
  const currentIndexRef = useRef(0);
  const progressMapRef = useRef(new Map<ClientEntityId, number>()); // trackId→saved seconds (session cache)
  const lastProgressSaveTimeRef = useRef(-Infinity);        // throttle periodic saves

  // ─── Crossfade state ───────────────────────────────────────────────────
  const [crossfadeConfig, setCrossfadeConfig] = useState<CrossfadeConfig>({ mode: 'off', duration: 2, source: 'global' });
  const transitionRef = useRef<Transition | null>(null); // the handover in progress, crossfade or zero-gap
  const crossfadeTriggeredRef = useRef(false); // one try per song
  const beatMatchFailedRef = useRef(false); // this song gets a plain crossfade
  const rateEaseRef = useRef<AbortController | null>(null); // the song playing is on its way back to normal speed
  const isPlayingRef = useRef(state.isPlaying);
  isPlayingRef.current = state.isPlaying;
  const stateRef = useRef(state);
  stateRef.current = state;

  const getActiveAudio = useCallback(() =>
    activeSlotRef.current === 'A' ? audioRef.current : audioBRef.current,
  []);
  const getStandbyAudio = useCallback(() =>
    activeSlotRef.current === 'A' ? audioBRef.current : audioRef.current,
  []);

  // Each slot has its own curve, so a crossfade doesn't change the outgoing song's sound.
  const slotEqRef = useRef<Record<'A' | 'B', SlotEq | null>>({ A: null, B: null });
  const slotEqLookupRef = useRef<Record<'A' | 'B', number>>({ A: 0, B: 0 });
  const autoEqPresetCacheRef = useRef(new Map<string, BuiltinEqProfileName>());
  const savedEqCacheRef = useRef(new Map<string, SavedEqView>());
  const userBandsRef = useRef(parametricBands);
  userBandsRef.current = parametricBands;
  const autoEqEnabledRef = useRef(autoEqEnabled);
  autoEqEnabledRef.current = autoEqEnabled;
  const savedEqEnabledRef = useRef(savedEqEnabled);
  savedEqEnabledRef.current = savedEqEnabled;
  // Whether the user has set the switch yet: until then the first save turns it on (D4).
  const savedEqStoredRef = useRef(false);
  const savedEqInflightRef = useRef(new Map<string, Promise<SavedEqView>>());
  const savedEqGenerationRef = useRef(0);

  /** One lookup per song at a time. The answer is kept unless the saved curves were forgotten meanwhile. */
  const lookupSavedView = useCallback((trackId: Track['id']) => {
    const id = String(trackId);
    const pending = savedEqInflightRef.current.get(id);
    if (pending) return pending;
    const generation = savedEqGenerationRef.current;
    const request = api.savedEq.get(trackId).then((view) => {
      if (view && savedEqGenerationRef.current === generation) savedEqCacheRef.current.set(id, view);
      return view;
    }).finally(() => {
      if (savedEqInflightRef.current.get(id) === request) savedEqInflightRef.current.delete(id);
    });
    savedEqInflightRef.current.set(id, request);
    return request;
  }, []);

  const forgetSavedViews = useCallback(() => {
    savedEqGenerationRef.current += 1;
    savedEqCacheRef.current.clear();
    savedEqInflightRef.current.clear();
  }, []);

  const applySlotEq = useCallback((slot: 'A' | 'B') => {
    slotSoundChangedRef.current();
    const graph = slotGraphRef.current[slot];
    if (!graph) return;
    applyParametricEqToFilters(graph.filters, slotEqRef.current[slot]?.bands ?? userBandsRef.current, audioCtxRef.current?.currentTime);
  }, []);

  const showActiveSlotEq = useCallback(() => {
    const eq = slotEqRef.current[activeSlotRef.current];
    const allowed = !!eq && (eq.source === 'auto' ? autoEqEnabledRef.current : savedEqEnabledRef.current);
    setSlotEqPlaying(allowed ? eq : null);
  }, []);

  /**
   * Chooses the curve for the song a slot is about to play, in this order: the curve saved for the song, the one
   * saved for its album (both while "Use my saved EQ" is on), Auto EQ's (while on), the user's own EQ. Until the
   * answers come the slot plays the user's own EQ, or with `keepCurrent` (asking again about the same song) keeps
   * the curve it has. Answers are kept for the session.
   */
  const resolveSlotEq = useCallback((slot: 'A' | 'B', track: Track | null, keepCurrent = false) => {
    const lookup = ++slotEqLookupRef.current[slot];
    const current = () => slotEqLookupRef.current[slot] === lookup;
    const settle = (eq: SlotEq | null) => {
      slotEqRef.current[slot] = eq;
      applySlotEq(slot);
      if (activeSlotRef.current === slot) showActiveSlotEq();
    };
    const useSaved = savedEqEnabledRef.current && typeof api.savedEq?.get === 'function';
    const useAuto = autoEqEnabledRef.current && typeof (api as any).trackEqProfile === 'function';
    if (!track || (!useSaved && !useAuto) || isRemoteRef.current || isSyntheticTrackId(track.id)) {
      settle(null);
      return;
    }
    const id = String(track.id);

    // `undefined`: an answer isn't cached yet.
    const fromCache = (): SlotEq | null | undefined => {
      if (useSaved) {
        const view = savedEqCacheRef.current.get(id);
        if (view === undefined) return undefined;
        const saved = slotEqForSaved(view);
        if (saved) return saved;
      }
      if (!useAuto) return null;
      const preset = autoEqPresetCacheRef.current.get(id);
      return preset ? slotEqForPreset(preset) : undefined;
    };
    const cached = fromCache();
    if (cached !== undefined) {
      settle(cached);
      return;
    }
    if (!keepCurrent) settle(null);

    void (async () => {
      if (useSaved) {
        let view = savedEqCacheRef.current.get(id);
        if (view === undefined) {
          try {
            view = await lookupSavedView(track.id);
          } catch {
            // Not cached, so the next song change asks again. Meanwhile Auto EQ or the user's own EQ plays.
          }
          if (!current()) return;
        }
        const saved = slotEqForSaved(view);
        if (saved) {
          settle(saved);
          return;
        }
      }
      if (!useAuto) {
        if (current()) settle(null);
        return;
      }
      let preset = autoEqPresetCacheRef.current.get(id);
      if (!preset) {
        try {
          const result = await (api as any).trackEqProfile(track.id);
          const name = result?.eqProfile as string;
          // Flat rather than keeping another song's curve.
          preset = isBuiltinEqProfileName(name) ? name : 'Manual';
          autoEqPresetCacheRef.current.set(id, preset);
        } catch {
          if (current() && !keepCurrent) settle(slotEqForPreset('Manual'));
          return;
        }
      }
      if (current()) settle(slotEqForPreset(preset));
    })();
  }, [applySlotEq, lookupSavedView, showActiveSlotEq]);

  // A genre edit can change what Auto EQ picks: forget its answers and ask again for the songs in both slots.
  useEffect(() => {
    const onSaved = () => {
      autoEqPresetCacheRef.current.clear();
      forgetSavedViews();
      resolveSlotEq('A', slotLoudnessRef.current.A.track, true);
      resolveSlotEq('B', slotLoudnessRef.current.B.track, true);
      setSavedEqRevision((n) => n + 1);
    };
    window.addEventListener(METADATA_SAVED_EVENT, onSaved);
    return () => window.removeEventListener(METADATA_SAVED_EVENT, onSaved);
  }, [forgetSavedViews, resolveSlotEq]);

  /** Sets a slot's levelling gain from its track's cached loudness and the user's mode. */
  const applySlotGain = useCallback((slot: 'A' | 'B') => {
    const { track, albumContext } = slotLoudnessRef.current[slot];
    const data = track ? loudnessCacheRef.current.get(String(track.id))?.data ?? null : null;
    const { mode, preampDb } = loudnessPrefsRef.current;
    const db = pickGainDb(mode, preampDb, data, albumContext);
    slotGainDbRef.current[slot] = db;
    slotSoundChangedRef.current();
    const node = slotGraphRef.current[slot]?.loudness;
    const ctx = audioCtxRef.current;
    // A 50 ms time constant moves to the new gain without a click.
    if (node && ctx) node.gain.setTargetAtTime(dbToLinear(db), ctx.currentTime, 0.05);
    setSlotGainDb(prev => (prev[slot] === db ? prev : { ...prev, [slot]: db }));
  }, []);

  /** Records which queue item a slot is about to play and levels it (fetching its values once). */
  const assignSlotTrack = useCallback((slot: 'A' | 'B', items: Track[], index: number) => {
    const track = items[index] ?? null;
    const albumContext = !!track && (sameAlbum(track, items[index - 1]) || sameAlbum(track, items[index + 1]));
    slotLoudnessRef.current[slot] = { track, albumContext };
    applySlotGain(slot);
    resolveSlotEq(slot, track);
    if (!track || loudnessPrefsRef.current.mode === 'off') return;
    const now = Date.now();
    const wanted = [index, index + 1, index + 2]
      .map(i => items[i])
      .filter((t): t is Track => !!t && (isLibraryTrackId(t.id) || isBoogieMixSyntheticTrackId(t.id)))
      .map(t => String(t.id))
      .filter(id => {
        const cached = loudnessCacheRef.current.get(id);
        // Tracks without values yet are asked again after 5 minutes (the lane may have measured them).
        return !cached || (cached.data == null && now - cached.at > 5 * 60_000);
      });
    if (wanted.length === 0) return;
    for (const id of wanted) loudnessCacheRef.current.set(id, { data: null, at: now });
    api.trackLoudness(wanted).then(found => {
      for (const id of wanted) loudnessCacheRef.current.set(id, { data: found?.[id] ?? null, at: Date.now() });
      if (slotLoudnessRef.current[slot].track === track) applySlotGain(slot);
    }).catch(() => {
      for (const id of wanted) loudnessCacheRef.current.delete(id);
    });
  }, [applySlotGain, resolveSlotEq]);

  const { queue, currentIndex, isPlaying, playToken, queueSource } = state;

  useEffect(() => {
    for (const slot of ['A', 'B'] as const) {
      const { track } = slotLoudnessRef.current[slot];
      const index = track ? queue.findIndex(t => t.id === track.id) : -1;
      if (index >= 0) assignSlotTrack(slot, queue, index);
      else applySlotGain(slot);
    }
  // Only the user's levelling choice re-levels; queue edits are picked up on the next load.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [loudnessMode, loudnessPreampDb]);

  // Play On: while a renderer is the target the <audio> elements stay silent and controls drive the session.
  const playOn = usePlayOnContext();
  const jukebox = useJukebox(headless ? null : playOn?.jukeboxUdn ?? null);
  const refreshJukebox = jukebox?.refresh;
  const [showJukebox, setShowJukebox] = useState(false);
  const jukeboxGone = !jukebox;
  useEffect(() => { if (jukeboxGone) setShowJukebox(false); }, [jukeboxGone]);
  const isRemote = playOn?.target.kind === 'renderer';
  const remote = isRemote ? playOn?.remoteView ?? null : null;
  const remoteActions = playOn?.remoteActions ?? null;
  const isRemoteRef = useRef(isRemote);
  isRemoteRef.current = isRemote;
  // The desktop app's own Hi-Res engine plays: the <audio> elements stay silent too, but the queue stays here.
  const isNative = playOn?.target.kind === 'native';
  const offBrowser = isRemote || isNative;
  const offBrowserRef = useRef(offBrowser);
  offBrowserRef.current = offBrowser;
  const nativeSeekRef = useRef<(sec: number) => void>(() => {});
  const nativeAudio = useNativeAudio();
  const [outputOpen, setOutputOpen] = useState(false);
  const outputButtonRef = useRef<HTMLButtonElement | null>(null);
  const closeOutput = useCallback(() => setOutputOpen(false), []);
  const isVinylMode = playbackMode === 'vinyl';
  const playerDockHeight = resolveDesktopPlayerDockHeight(isVinylMode);
  currentIndexRef.current = currentIndex;

  // Always-fresh saveProgress — avoids stale closures in useCallback handlers
  // `atSec` overrides the position (the desktop engine moved on: the song before it finished).
  const saveProgressRef = useRef<(idx: number, atSec?: number) => void>(() => {});
  saveProgressRef.current = (idx: number, atSec?: number) => {
    // Speakers keep no progress; the desktop engine does (its position arrives in currentTimeRef).
    if (offBrowserRef.current && !isNative) return;
    if (queueSource?.type !== 'playlist' || !queueSource.rememberProgress) return;
    const track = queue[idx];
    if (!track) return;
    // Read directly from the audio element — always accurate even after a seek
    // that hasn't yet fired a timeupdate event.
    const activeAudio = activeSlotRef.current === 'A' ? audioRef.current : audioBRef.current;
    const seconds = Math.floor(atSec ?? (isNative ? currentTimeRef.current : (activeAudio?.currentTime ?? currentTimeRef.current)));
    const trackDuration = track.duration ?? 0;
    const nearEnd = trackDuration > 0 && (trackDuration - seconds) < 10;
    const finalSeconds = (seconds <= 3 || nearEnd) ? 0 : seconds;
    progressMapRef.current.set(track.id, finalSeconds);
    api.playlists.saveTrackProgress(String(queueSource.id), track.id, finalSeconds).catch(() => {});
  };

  /** Where a remember-progress playlist left this song (null: from the start). */
  const savedProgressRef = useRef<(track: Track) => number | null>(() => null);
  savedProgressRef.current = (track: Track) => {
    if (queueSource?.type !== 'playlist' || !queueSource.rememberProgress) return null;
    const localSaved = progressMapRef.current.get(track.id);
    const dbSaved = (track as any).progress_seconds ?? 0;
    const saved = localSaved !== undefined ? localSaved : dbSaved;
    return saved > 3 ? saved : null;
  };

  const currentTrack = queue[currentIndex] ?? null;
  const currentTrackMeta = getTrackMetaDisplay(currentTrack);
  const [artistChooser, setArtistChooser] = useState<ArtistLink[] | null>(null);
  useEffect(() => { setArtistChooser(null); }, [currentTrack?.id]);
  const soundProfilesAvailable = useSoundProfilesAvailable();
  // The artist line opens the credited artist; with several, it offers a choice instead of a combined name.
  const openCurrentArtist = useCallback(async () => {
    const name = currentTrackMeta.artist;
    if (onOpenArtistById && currentTrack && isLibraryTrackId(currentTrack.id) && !currentTrack.stream_url_override) {
      try {
        const view = await api.trackCredits(currentTrack.id);
        const list = creditedPerformers(view.credits);
        if (list.length === 1) { onOpenArtistById(list[0].id, list[0].name); return; }
        if (list.length > 1) { setArtistChooser(list); return; }
      } catch {
        // Fall back to the name lookup.
      }
    }
    if (name) onOpenArtist?.(name);
  }, [currentTrack, currentTrackMeta.artist, onOpenArtist, onOpenArtistById]);
  const currentTrackAlbumArt = currentTrack?.album_id ? api.albumArtUrl(currentTrack.album_id, 300) : null;
  // BoogieMix tracks carry a multi-album collage snapshot (mixOutputToTrack)
  // instead of one album's art — show the actual 2x2 collage in the playbar
  // rather than falling back to a single album image.
  const currentTrackCoverAlbumIds = (currentTrack?.cover_album_ids?.length ?? 0) >= 2
    ? currentTrack!.cover_album_ids!
    : null;
  const currentTrackTitle = truncateTrackTitle(
    currentTrack?.title || currentTrack?.file_name || '-',
    PLAYER_LAYOUT.trackTitleMaxChars,
  );
  const waveformPoints = waveform?.points?.length ? waveform.points : null;
  const showWaveformProgress = waveformStatus === 'ready' || waveformStatus === 'loading' || waveformStatus === 'generating';
  const liveTrack = isLiveTrack(currentTrack);

  // Auto EQ or saved EQ turned on or off, or playback moved to or from a speaker: both slots choose again.
  useEffect(() => {
    resolveSlotEq('A', slotLoudnessRef.current.A.track);
    resolveSlotEq('B', slotLoudnessRef.current.B.track);
  }, [autoEqEnabled, savedEqEnabled, isRemote, isNative, resolveSlotEq]);

  // The active slot changes with the song; the panel follows it.
  useEffect(() => {
    showActiveSlotEq();
  }, [autoEqEnabled, savedEqEnabled, currentTrack?.id, playToken, showActiveSlotEq]);

  // While the Equalizer is open: does the song playing now, or its album, have a saved curve?
  const savedEqTrackId = currentTrack && !isRemote && !liveTrack && isLibraryTrackId(currentTrack.id)
    ? String(currentTrack.id)
    : null;
  const savedEqWatched = savedEqWatchers > 0;
  useEffect(() => {
    if (!savedEqWatched || !savedEqTrackId || typeof api.savedEq?.get !== 'function') {
      setCurrentSavedView(null);
      return;
    }
    const cached = savedEqCacheRef.current.get(savedEqTrackId);
    if (cached) {
      setCurrentSavedView({ id: savedEqTrackId, view: cached });
      return;
    }
    let cancelled = false;
    lookupSavedView(savedEqTrackId).then((view) => {
      if (!cancelled) setCurrentSavedView(view ? { id: savedEqTrackId, view } : null);
    }).catch(() => {
      if (!cancelled) setCurrentSavedView(null);
    });
    return () => { cancelled = true; };
  }, [lookupSavedView, savedEqRevision, savedEqTrackId, savedEqWatched]);

  // Seeking during a fade stays in the song that was playing (set below, where the fade is).
  const restartTransitionRef = useRef<() => void>(() => {});
  const seekToTime = useCallback((timeSeconds: number, commit: boolean) => {
    if (isVinylMode && vinylHardcore) {
      if (commit) setSeeking(false);
      return;
    }
    if (isRemote && !remote?.canSeek) {
      if (commit) setSeeking(false);
      return;
    }
    const target = Math.max(0, Math.min(Math.max(duration || 0, 0), timeSeconds));
    seekValueRef.current = target;
    currentTimeRef.current = target;
    setCurrentTime(target);
    if (isRemote) {
      if (commit && Number.isFinite(target)) remoteActions?.seek(target);
    } else if (isNative) {
      if (commit && Number.isFinite(target)) nativeSeekRef.current(target);
    } else {
      const active = getActiveAudio();
      if (active && Number.isFinite(target)) {
        restartTransitionRef.current();
        active.currentTime = target;
      }
    }
    if (commit) {
      setSeeking(false);
    }
  }, [duration, getActiveAudio, isNative, isRemote, isVinylMode, remote?.canSeek, remoteActions, vinylHardcore]);

  const shouldRunVinylFx = isVinylMode && vinylNeedleDrop && !vinylAnalogFxDisabled;
  const userSettingsApi = (api as { userSettings?: { get?: () => Promise<Record<string, string>>; update?: (updates: Record<string, string>) => Promise<{ ok: boolean }> } }).userSettings;
  const canPersistUserEqProfiles = typeof userSettingsApi?.get === 'function' && typeof userSettingsApi?.update === 'function';

  const persistCustomParametricProfiles = useCallback(async (profiles: ParametricEqProfile[]) => {
    if (!canPersistUserEqProfiles) return;
    await userSettingsApi!.update!({ [USER_PARAMETRIC_EQ_PROFILES_SETTINGS_KEY]: JSON.stringify(profiles) });
  }, [canPersistUserEqProfiles, userSettingsApi]);

  /**
   * While a saved curve plays, an edit changes only what plays now; Save keeps it (D5). False when the edit is
   * to the user's own EQ.
   */
  const editPlayingSlotEq = useCallback((bands: ParametricEqBand[], profile: string) => {
    const slot = activeSlotRef.current;
    const eq = slotEqRef.current[slot];
    if (!eq || eq.source === 'auto' || !savedEqEnabledRef.current) return false;
    slotEqRef.current[slot] = { ...eq, bands: bands.map((band) => ({ ...band })), profile, edited: true };
    applySlotEq(slot);
    showActiveSlotEq();
    return true;
  }, [applySlotEq, showActiveSlotEq]);

  /** Renames what plays now when it's a saved curve. False when it's the user's own EQ. */
  const relabelPlayingSlotEq = useCallback((profile: string) => {
    const slot = activeSlotRef.current;
    const eq = slotEqRef.current[slot];
    if (!eq || eq.source === 'auto' || !savedEqEnabledRef.current) return false;
    slotEqRef.current[slot] = { ...eq, profile };
    showActiveSlotEq();
    return true;
  }, [showActiveSlotEq]);

  const changeParametricBands = useCallback((bands: ParametricEqBand[]) => {
    if (editPlayingSlotEq(bands, 'Manual')) return;
    setParametricBands(bands);
    setParametricProfile('Manual');
  }, [editPlayingSlotEq]);

  const changeParametricProfile = useCallback((name: string, bands: ParametricEqBand[]) => {
    if (editPlayingSlotEq(bands, name)) return;
    setParametricProfile(name);
    setParametricBands(bands.map((band) => ({ ...band })));
  }, [editPlayingSlotEq]);

  const saveParametricProfile = useCallback(async (name: string, bands: ParametricEqBand[]) => {
    if (!name) return 'Enter a profile name.';
    if (isBuiltinParametricPresetName(name)) return 'Built-in preset names are reserved.';
    if (customParametricProfiles.some((profile) => profile.name.toLowerCase() === name.toLowerCase())) {
      return 'A custom profile with this name already exists.';
    }
    const next = [...customParametricProfiles, { name, bands: bands.map((band) => ({ ...band })) }];
    await persistCustomParametricProfiles(next);
    setCustomParametricProfiles(next);
    if (!relabelPlayingSlotEq(name)) setParametricProfile(name);
    setNewParametricProfileName('');
    return null;
  }, [customParametricProfiles, persistCustomParametricProfiles, relabelPlayingSlotEq]);

  const deleteParametricProfile = useCallback(async (name: string) => {
    const next = customParametricProfiles.filter((profile) => profile.name !== name);
    await persistCustomParametricProfiles(next);
    setCustomParametricProfiles(next);
    // A saved curve playing keeps its bands; the user's own EQ keeps its bands too if it used the profile.
    if (relabelPlayingSlotEq('Manual')) {
      setParametricProfile((current) => (current === name ? 'Manual' : current));
      return;
    }
    setParametricProfile('Manual');
    setParametricBands(BUILTIN_PARAMETRIC_PRESETS.Manual.map((band) => ({ ...band })));
  }, [customParametricProfiles, persistCustomParametricProfiles, relabelPlayingSlotEq]);

  const autoEqCurrentPreset: BuiltinEqProfileName = slotEqPlaying?.source === 'auto' ? slotEqPlaying.preset : 'Manual';
  const savedEqScope = slotEqPlaying && slotEqPlaying.source !== 'auto' ? slotEqPlaying.source : null;
  const shownBands = slotEqPlaying?.bands ?? parametricBands;
  const shownProfile = slotEqPlaying?.profile ?? parametricProfile;

  const changeSavedEqEnabled = useCallback((enabled: boolean) => {
    savedEqStoredRef.current = true;
    setSavedEqEnabled(enabled);
    if (canPersistUserEqProfiles) {
      userSettingsApi!.update!({ [USER_SAVED_EQ_ENABLED_SETTINGS_KEY]: String(enabled) }).catch(() => {});
    }
  }, [canPersistUserEqProfiles, userSettingsApi]);

  const eqLocked = autoEqEnabled && !savedEqScope;
  const savedEqView = currentSavedView && currentSavedView.id === savedEqTrackId ? currentSavedView.view : null;
  const currentAlbumId = currentTrack?.album_id != null ? String(currentTrack.album_id) : null;
  const savedEqAlbumId = savedEqTrackId ? (savedEqView?.albumId ?? currentAlbumId) : null;
  const canUseSavedEq = typeof api.savedEq?.saveForTrack === 'function';
  const savedEq = useMemo<SavedEqStatus>(() => ({
    hasTrack: !!savedEqView?.hasTrack,
    hasAlbum: !!savedEqView?.hasAlbum,
    edited: !!slotEqPlaying?.edited,
    canSave: canUseSavedEq && !!savedEqTrackId,
    canSaveAlbum: canUseSavedEq && !!savedEqTrackId && !!savedEqAlbumId,
    browserOnly: isRemote,
  }), [canUseSavedEq, isRemote, savedEqAlbumId, savedEqTrackId, savedEqView, slotEqPlaying]);

  /** After a save or remove: asks again about the song playing now, then both slots choose again. */
  const refreshSavedEq = useCallback(async (trackId: string) => {
    forgetSavedViews();
    try {
      await lookupSavedView(trackId);
    } catch {
      // The slots ask again themselves.
    }
    resolveSlotEq('A', slotLoudnessRef.current.A.track, true);
    resolveSlotEq('B', slotLoudnessRef.current.B.track, true);
    setSavedEqRevision((n) => n + 1);
  }, [forgetSavedViews, lookupSavedView, resolveSlotEq]);

  const saveSavedEq = useCallback(async (scope: 'track' | 'album') => {
    const trackId = savedEqTrackId;
    const entityId = scope === 'track' ? trackId : savedEqAlbumId;
    if (!trackId || !entityId) return false;
    const bands = shownBands.map((band) => ({ ...band }));
    try {
      if (scope === 'track') await api.savedEq.saveForTrack(entityId, bands);
      else await api.savedEq.saveForAlbum(entityId, bands);
    } catch {
      return false;
    }
    // The first save turns the switch on, so the user hears what they saved (D4).
    if (!savedEqStoredRef.current) {
      savedEqEnabledRef.current = true;
      changeSavedEqEnabled(true);
    }
    await refreshSavedEq(trackId);
    return true;
  }, [changeSavedEqEnabled, refreshSavedEq, savedEqAlbumId, savedEqTrackId, shownBands]);

  const removeSavedEq = useCallback(async (scope: 'track' | 'album') => {
    const trackId = savedEqTrackId;
    const entityId = scope === 'track' ? trackId : savedEqAlbumId;
    if (!trackId || !entityId) return false;
    try {
      if (scope === 'track') await api.savedEq.removeForTrack(entityId);
      else await api.savedEq.removeForAlbum(entityId);
    } catch {
      return false;
    }
    await refreshSavedEq(trackId);
    return true;
  }, [refreshSavedEq, savedEqAlbumId, savedEqTrackId]);

  const watchSavedEq = useCallback(() => {
    setSavedEqWatchers((n) => n + 1);
    return () => setSavedEqWatchers((n) => Math.max(0, n - 1));
  }, []);

  const eqControls = useMemo<PlayerEqControls>(() => ({
    bands: shownBands,
    profile: shownProfile,
    customProfiles: customParametricProfiles,
    autoEqEnabled,
    autoEqCurrentPreset,
    savedEqEnabled,
    savedEqScope,
    onAutoEqEnabledChange: setAutoEqEnabled,
    onSavedEqEnabledChange: changeSavedEqEnabled,
    locked: eqLocked,
    savedEq,
    onSaveSavedEq: saveSavedEq,
    onRemoveSavedEq: removeSavedEq,
    watchSavedEq,
    onBandsChange: changeParametricBands,
    onProfileChange: changeParametricProfile,
    onSaveProfile: saveParametricProfile,
    onDeleteProfile: deleteParametricProfile,
  }), [
    autoEqCurrentPreset,
    autoEqEnabled,
    changeParametricBands,
    changeSavedEqEnabled,
    eqLocked,
    removeSavedEq,
    saveSavedEq,
    savedEq,
    savedEqEnabled,
    savedEqScope,
    watchSavedEq,
    changeParametricProfile,
    customParametricProfiles,
    deleteParametricProfile,
    saveParametricProfile,
    shownBands,
    shownProfile,
  ]);

  useEffect(() => {
    onEqControlsChange?.(eqControls);
  }, [eqControls, onEqControlsChange]);

  useEffect(() => () => {
    onEqControlsChange?.(null);
  }, [onEqControlsChange]);

  useEffect(() => {
    if (!canPersistUserEqProfiles) return;
    let cancelled = false;
    userSettingsApi!.get!().then((settings) => {
      if (cancelled) return;

      // ── Graphic EQ ────────────────────────────────────────────────────────
      const storedCustomProfiles = parseStoredEqProfiles(settings[USER_EQ_SETTINGS_KEY]);
      const storedProfileRaw = String(settings[USER_EQ_SELECTED_PROFILE_SETTINGS_KEY] ?? '').trim();
      const storedGains = parseStoredEqGains(settings[USER_EQ_GAINS_SETTINGS_KEY]);

      // ── Parametric EQ ─────────────────────────────────────────────────────
      const storedParamBands = parseStoredParametricBands(settings[USER_PARAMETRIC_EQ_BANDS_SETTINGS_KEY]);
      const storedParamProfiles = parseStoredParametricProfiles(settings[USER_PARAMETRIC_EQ_PROFILES_SETTINGS_KEY]);
      const migratedProfiles = storedCustomProfiles
        .map(migrateGraphicProfileToParametricProfile)
        .filter((profile): profile is ParametricEqProfile => profile !== null)
        .filter((profile) => !storedParamProfiles.some((existing) => existing.name.toLowerCase() === profile.name.toLowerCase()));
      const nextParamProfiles = [...storedParamProfiles, ...migratedProfiles];
      setCustomParametricProfiles(nextParamProfiles);

      const storedParamProfile = String(settings[USER_PARAMETRIC_EQ_SELECTED_PROFILE_SETTINGS_KEY] ?? '').trim();
      if (storedParamBands) {
        setParametricBands(storedParamBands);
        if (storedParamProfile) setParametricProfile(storedParamProfile);
      } else {
        let migratedBands: ParametricEqBand[] | null = null;
        let migratedProfile = 'Manual';
        if (isBuiltinEqProfileName(storedProfileRaw)) {
          migratedProfile = mapGraphicProfileToParametricPreset(storedProfileRaw);
          migratedBands = (BUILTIN_PARAMETRIC_PRESETS[migratedProfile] ?? BUILTIN_PARAMETRIC_PRESETS.Manual).map((band) => ({ ...band }));
        } else {
          const legacyCustom = storedCustomProfiles.find((profile) => profile.name === storedProfileRaw);
          migratedBands = migrateGraphicGainsToParametricBands(storedGains ?? legacyCustom?.gains ?? null);
          if (legacyCustom && migratedBands) migratedProfile = legacyCustom.name;
        }
        if (migratedBands) {
          setParametricBands(migratedBands);
          setParametricProfile(migratedProfile);
          userSettingsApi!.update!({
            [USER_PARAMETRIC_EQ_BANDS_SETTINGS_KEY]: JSON.stringify(migratedBands),
            [USER_PARAMETRIC_EQ_SELECTED_PROFILE_SETTINGS_KEY]: migratedProfile,
            [USER_PARAMETRIC_EQ_PROFILES_SETTINGS_KEY]: JSON.stringify(nextParamProfiles),
            [USER_EQ_MODE_SETTINGS_KEY]: 'parametric',
          }).catch(() => {});
        } else if (storedParamProfile) {
          setParametricProfile(storedParamProfile);
        }
      }

      // ── Common ────────────────────────────────────────────────────────────
      if (settings[USER_AUTO_EQ_ENABLED_SETTINGS_KEY] !== undefined) {
        setAutoEqEnabled(settings[USER_AUTO_EQ_ENABLED_SETTINGS_KEY] === 'true');
      } else {
        setAutoEqEnabled(false);
      }
      setSavedEqEnabled(settings[USER_SAVED_EQ_ENABLED_SETTINGS_KEY] === 'true');
      savedEqStoredRef.current = settings[USER_SAVED_EQ_ENABLED_SETTINGS_KEY] !== undefined;
      const storedVolume = parseStoredVolume(settings[USER_VOLUME_SETTINGS_KEY]);
      if (storedVolume != null) {
        setVolume(storedVolume);
      } else {
        setVolume(0.5);
      }
      if (settings[USER_MUTED_SETTINGS_KEY] !== undefined) {
        setMuted(settings[USER_MUTED_SETTINGS_KEY] === 'true');
      } else {
        setMuted(false);
      }
      autoEqLoadedRef.current = true;
    }).catch(() => {
      if (cancelled) return;
      setCustomParametricProfiles([]);
      setAutoEqEnabled(false);
      setSavedEqEnabled(false);
      setVolume(0.5);
      setMuted(false);
      autoEqLoadedRef.current = true;
    });
    return () => {
      cancelled = true;
      autoEqLoadedRef.current = false;
    };
  }, [canPersistUserEqProfiles, userSettingsApi]);

  useEffect(() => {
    if (!canPersistUserEqProfiles || !autoEqLoadedRef.current) return;
    userSettingsApi!.update!({ [USER_AUTO_EQ_ENABLED_SETTINGS_KEY]: String(autoEqEnabled) }).catch(() => {});
  }, [autoEqEnabled, canPersistUserEqProfiles, userSettingsApi]);

  useEffect(() => {
    if (!canPersistUserEqProfiles || !autoEqLoadedRef.current) return;
    userSettingsApi!.update!({ [USER_VOLUME_SETTINGS_KEY]: String(volume) }).catch(() => {});
  }, [volume, canPersistUserEqProfiles, userSettingsApi]);

  useEffect(() => {
    if (!canPersistUserEqProfiles || !autoEqLoadedRef.current) return;
    userSettingsApi!.update!({ [USER_MUTED_SETTINGS_KEY]: String(muted) }).catch(() => {});
  }, [muted, canPersistUserEqProfiles, userSettingsApi]);

  useEffect(() => {
    if (!canPersistUserEqProfiles || !autoEqLoadedRef.current) return;
    userSettingsApi!.update!({ [USER_PARAMETRIC_EQ_BANDS_SETTINGS_KEY]: JSON.stringify(parametricBands) }).catch(() => {});
  }, [parametricBands, canPersistUserEqProfiles, userSettingsApi]);

  useEffect(() => {
    if (!canPersistUserEqProfiles || !autoEqLoadedRef.current) return;
    userSettingsApi!.update!({ [USER_PARAMETRIC_EQ_SELECTED_PROFILE_SETTINGS_KEY]: parametricProfile }).catch(() => {});
  }, [parametricProfile, canPersistUserEqProfiles, userSettingsApi]);

  useEffect(() => {
    const onPointerDown = (event: PointerEvent) => {
      if (!eqOpen) return;
      const target = event.target as Node | null;
      if (target && eqPopupRef.current?.contains(target)) return;
      setEqOpen(false);
    };
    window.addEventListener('pointerdown', onPointerDown);
    return () => window.removeEventListener('pointerdown', onPointerDown);
  }, [eqOpen]);

  /** Sets a slot's volume: the fade is part of it only when there is no gain node to do it. */
  const writeSlotVolume = useCallback((slot: Slot) => {
    const audio = slot === 'A' ? audioRef.current : audioBRef.current;
    if (!audio) return;
    const { volume: level, muted: silent } = outputLevelRef.current;
    audio.volume = slotGraphRef.current[slot]?.element === audio ? level : level * slotFadeRef.current[slot];
    audio.muted = silent;
  }, []);

  /** Jumps a slot's fade to a level, ending any ramp on it. */
  const setSlotFade = useCallback((slot: Slot, level: number) => {
    slotFadeRef.current[slot] = level;
    const graph = slotGraphRef.current[slot];
    if (graph) {
      setGainNow(graph.fade, level);
      setGainNow(graph.bass, 0);
    }
    writeSlotVolume(slot);
  }, [writeSlotVolume]);

  const ensureEqForElement = useCallback((audio: HTMLAudioElement | null, slot: Slot) => {
    if (!audio) return;
    const previous = slotGraphRef.current[slot];
    if (previous?.element === audio) return;
    // Emptying the queue removes the elements; the next song plays through new ones.
    if (previous) for (const node of [previous.source, previous.loudness, ...previous.filters, previous.fade, previous.lowpass, previous.bass]) node.disconnect();

    const AudioContextCtor = window.AudioContext || (window as any).webkitAudioContext;
    if (typeof AudioContextCtor !== 'function') return;
    const ctx = audioCtxRef.current ?? new AudioContextCtor() as AudioContext;
    audioCtxRef.current = ctx;
    const source = ctx.createMediaElementSource(audio);

    const parametricFilters = DEFAULT_PARAMETRIC_BANDS.map(() => {
      const filter = ctx.createBiquadFilter();
      filter.type = 'peaking';
      filter.frequency.value = 1000;
      filter.Q.value = 1;
      filter.gain.value = 0;
      return filter;
    });

    // source -> loudness gain -> parametric[0..6] -> fade -> destination
    //                                             \-> lowpass -> bass -> destination (beat-matched blends only)
    const loudnessGain = ctx.createGain();
    loudnessGain.gain.value = dbToLinear(slotGainDbRef.current[slot]);
    source.connect(loudnessGain);
    loudnessGain.connect(parametricFilters[0]);
    for (let i = 0; i < parametricFilters.length - 1; i += 1) parametricFilters[i].connect(parametricFilters[i + 1]);
    const fade = ctx.createGain();
    fade.gain.value = slotFadeRef.current[slot];
    parametricFilters[parametricFilters.length - 1].connect(fade);
    fade.connect(ctx.destination);
    const lowpass = ctx.createBiquadFilter();
    lowpass.type = 'lowpass';
    lowpass.frequency.value = BLEND_BASS_HZ;
    lowpass.Q.value = -3.01; // in dB: no bump at the corner
    const bass = ctx.createGain();
    bass.gain.value = 0;
    parametricFilters[parametricFilters.length - 1].connect(lowpass);
    lowpass.connect(bass);
    bass.connect(ctx.destination);

    // VU meter tap — parallel branch after the levelling gain, silent (not
    // connected onward), so it doesn't affect the audible EQ chain above.
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 2048;
    analyser.smoothingTimeConstant = 0.4;
    loudnessGain.connect(analyser);

    slotGraphRef.current[slot] = { element: audio, source, loudness: loudnessGain, filters: parametricFilters, analyser, fade, lowpass, bass };
    writeSlotVolume(slot);

    if (activeSlotRef.current === slot) setAnalyserForVu(analyser);

    applyParametricEqToFilters(parametricFilters, slotEqRef.current[slot]?.bands ?? userBandsRef.current);
  }, [writeSlotVolume]);

  // The user's own EQ changed: slots using it follow.
  useEffect(() => {
    applySlotEq('A');
    applySlotEq('B');
  }, [applySlotEq, parametricBands]);

  const ensureEqContextsRunning = useCallback(() => {
    void audioCtxRef.current?.resume().catch(() => {});
  }, []);

  const unlockedStandbyRef = useRef<HTMLAudioElement | null>(null);
  useEffect(() => {
    const onUserGesture = (event: Event) => {
      ensureEqForElement(audioRef.current, 'A');
      ensureEqForElement(audioBRef.current, 'B');
      ensureEqContextsRunning();
      // iOS only lets an element start by itself later if a tap touched it: load the empty standby slot once.
      const standby = getStandbyAudio();
      if (event.type === 'click' && standby && standby !== unlockedStandbyRef.current && !transitionRef.current && !standby.getAttribute('src')) {
        unlockedStandbyRef.current = standby;
        standby.load();
      }
    };
    const opts: AddEventListenerOptions = { passive: true };
    window.addEventListener('touchstart', onUserGesture, opts);
    window.addEventListener('pointerdown', onUserGesture, opts);
    window.addEventListener('click', onUserGesture, opts);
    return () => {
      window.removeEventListener('touchstart', onUserGesture);
      window.removeEventListener('pointerdown', onUserGesture);
      window.removeEventListener('click', onUserGesture);
    };
  }, [ensureEqContextsRunning, ensureEqForElement, getStandbyAudio]);

  useEffect(() => {
    return () => {
      transitionRef.current?.release();
      transitionRef.current = null;
      const graphs = slotGraphRef.current;
      slotGraphRef.current = { A: null, B: null };
      try {
        for (const graph of [graphs.A, graphs.B]) {
          if (graph) for (const node of [graph.source, graph.loudness, ...graph.filters, graph.fade, graph.lowpass, graph.bass]) node.disconnect();
        }
      } catch {}
      void audioCtxRef.current?.close().catch(() => {});
      audioCtxRef.current = null;
    };
  }, []);

  const runVinylRamp = useCallback((audio: HTMLAudioElement | null) => {
    if (!audio || !isVinylMode || transitionRef.current) return;
    const target = muted ? 0 : volume;
    if (target <= 0) return;
    const floor = Math.min(0.12, target);
    const rampMs = 400;
    const started = performance.now();
    audio.volume = floor;
    const tick = () => {
      const p = Math.min(1, (performance.now() - started) / rampMs);
      audio.volume = floor + (target - floor) * p;
      if (p < 1 && isVinylMode) window.setTimeout(tick, 16);
    };
    // A timer, not an animation frame: a song starting in a hidden tab would stay at the low volume.
    window.setTimeout(tick, 16);
  }, [isVinylMode, muted, volume]);

  const triggerVinylNeedleDrop = useCallback((audio: HTMLAudioElement | null, intensityOverride?: number) => {
    if (!audio || !isVinylMode) return;
    if (shouldRunVinylFx) {
      const fxIntensity = typeof intensityOverride === 'number' ? intensityOverride : vinylNeedleDropIntensity;
      void playNeedleDrop(fxIntensity);
    }
    if (!vinylAnalogFxDisabled) {
      runVinylRamp(audio);
    }
  }, [isVinylMode, runVinylRamp, shouldRunVinylFx, vinylAnalogFxDisabled, vinylNeedleDropIntensity]);

  // Stable ref so load-track effect doesn't rerun when volume changes triggerVinylNeedleDrop identity
  const triggerVinylNeedleDropRef = useRef(triggerVinylNeedleDrop);
  triggerVinylNeedleDropRef.current = triggerVinylNeedleDrop;

  const selectVizMode = useCallback((next: VizMode) => {
    setVizMode(next);
    try { localStorage.setItem('vizMode', next); } catch {}
  }, []);

  // ─── Fetch crossfade config when queue source changes, or the setting is saved ──
  useEffect(() => {
    if (isRemote) return undefined;
    const load = () => {
      if (queueSource && (queueSource.type === 'album' || queueSource.type === 'playlist')) {
        api.crossfade.config(queueSource.type, queueSource.id).then(setCrossfadeConfig).catch(() => {});
      } else {
        api.crossfade.config().then(setCrossfadeConfig).catch(() => {});
      }
    };
    load();
    window.addEventListener(CROSSFADE_SAVED_EVENT, load);
    return () => window.removeEventListener(CROSSFADE_SAVED_EVENT, load);
  }, [isRemote, queueSource]);

  const stopWaveformPoll = useCallback(() => {
    if (waveformPollRef.current != null) {
      window.clearTimeout(waveformPollRef.current);
      waveformPollRef.current = null;
    }
  }, []);

  useEffect(() => {
    stopWaveformPoll();
    setWaveform(null);
    if (!currentTrack || isSyntheticTrackId(currentTrack.id)) {
      setWaveformStatus('missing');
      return;
    }

    let cancelled = false;
    const trackId = currentTrack.id;
    waveformTrackIdRef.current = trackId;
    setWaveformStatus('loading');

    const loadWaveform = async (attempt = 0) => {
      if (cancelled || waveformTrackIdRef.current !== trackId) return;
      try {
        const response = await api.trackWaveform(trackId);
        if (cancelled || waveformTrackIdRef.current !== trackId) return;

        if (response.status === 'ready') {
          setWaveform(response.waveform);
          setWaveformStatus('ready');
          stopWaveformPoll();
          return;
        }

        if (response.status === 'generating') {
          setWaveform(null);
          setWaveformStatus('generating');
          if (attempt >= WAVEFORM_POLL_MAX_ATTEMPTS) {
            setWaveformStatus('missing');
            return;
          }
          waveformPollRef.current = window.setTimeout(() => {
            void loadWaveform(attempt + 1);
          }, WAVEFORM_POLL_INTERVAL_MS);
          return;
        }

        if (response.status === 'missing') {
          setWaveform(null);
          setWaveformStatus('missing');
          return;
        }

        setWaveform(null);
        setWaveformStatus('error');
      } catch {
        if (!cancelled) {
          setWaveform(null);
          setWaveformStatus('error');
        }
      }
    };

    void loadWaveform();

    return () => {
      cancelled = true;
      stopWaveformPoll();
    };
  }, [currentTrack, stopWaveformPoll]);

  // ─── Load sonic fingerprint when track changes ─────────────────────────
  useEffect(() => {
    setSonicFingerprint(null);
    setSonicFingerprintChecked(false);
    setShowSonicFingerprint(false);
    if (!currentTrack || isSyntheticTrackId(currentTrack.id)) return;
    let cancelled = false;
    api.trackSonicFingerprint(currentTrack.id).then(fp => {
      if (!cancelled) { setSonicFingerprint(fp); setSonicFingerprintChecked(true); }
    }).catch(() => {
      if (!cancelled) { setSonicFingerprint(null); setSonicFingerprintChecked(true); }
    });
    return () => { cancelled = true; };
  }, [currentTrack]);

  // ─── Handover to the next song (crossfade, zero-gap) ───────────────────
  /** Brings a song back from the tempo of a blend to its own. */
  const easeRateBack = useCallback((audio: HTMLAudioElement | null) => {
    rateEaseRef.current?.abort();
    if (!audio || audio.playbackRate === 1) return;
    if (audio.paused) {
      audio.playbackRate = 1;
      return;
    }
    const ease = new AbortController();
    rateEaseRef.current = ease;
    void easeRate(audio, 1, RATE_EASE_SEC, exactSleep, ease.signal);
  }, []);

  /** Drops the handover: the song playing is back at full level and the standby slot is empty. */
  const cancelCrossfade = useCallback(() => {
    transitionRef.current?.release();
    transitionRef.current = null;
    crossfadeTriggeredRef.current = false;
    handoffInProgressRef.current = false;
    setSlotFade(activeSlotRef.current, 1);
    easeRateBack(getActiveAudio());
    const standby = getStandbyAudio();
    if (standby) {
      standby.pause();
      standby.removeAttribute('src');
      standby.load();
    }
  }, [easeRateBack, getActiveAudio, getStandbyAudio, setSlotFade]);

  restartTransitionRef.current = () => {
    if (transitionRef.current) cancelCrossfade();
    crossfadeTriggeredRef.current = false;
    beatMatchFailedRef.current = false;
  };

  const playNextRef = useRef<() => void>(() => {});
  /** The next song can't be handed over to: let this one finish, then start the next the ordinary way. */
  const failTransition = useCallback((transition: Transition) => {
    if (transitionRef.current !== transition) return;
    cancelCrossfade();
    crossfadeTriggeredRef.current = true;
    if (getActiveAudio()?.ended) playNextRef.current();
  }, [cancelCrossfade, getActiveAudio]);

  /** Loads the next song into the standby slot at the given fade level. */
  const prepareTransition = useCallback((kind: Transition['kind'], nextIndex: number, level: number): Transition | null => {
    const standby = getStandbyAudio();
    const track = queue[nextIndex];
    if (!standby || !track) return null;
    const slot = otherSlot(activeSlotRef.current);
    const transition: Transition = {
      kind, nextIndex, track, url: getPreferredTrackStreamUrl(track), ready: false, ramp: null,
      start: () => {}, release: () => {},
    };
    transitionRef.current = transition;
    assignSlotTrack(slot, queue, nextIndex);
    setSlotFade(slot, level);
    standby.src = transition.url;
    standby.load();
    return transition;
  }, [assignSlotTrack, getStandbyAudio, queue, setSlotFade]);

  /** The next song takes over: swap the slots and move the queue on without a new playToken (it already plays). */
  const completeTransition = useCallback((transition: Transition) => {
    const active = getActiveAudio();
    const standby = getStandbyAudio();
    if (!standby) return;
    transition.release();
    transitionRef.current = null;
    crossfadeTriggeredRef.current = false;
    beatMatchFailedRef.current = false;
    if (active) {
      active.pause();
      active.removeAttribute('src');
      active.load();
    }
    activeSlotRef.current = otherSlot(activeSlotRef.current);
    setSlotFade(activeSlotRef.current, 1);
    easeRateBack(standby);
    selectVuElement(standby);
    loadedUrlRef.current = transition.url;
    handoffInProgressRef.current = true;
    const latest = stateRef.current;
    const found = findTransitionIndex(latest.queue, transition.track.id, transition.nextIndex, latest.currentIndex);
    onStateChange({ ...latest, currentIndex: Math.max(0, found), isPlaying: true });
  }, [easeRateBack, getActiveAudio, getStandbyAudio, onStateChange, selectVuElement, setSlotFade]);
  const completeTransitionRef = useRef(completeTransition);
  completeTransitionRef.current = completeTransition;

  const beginCrossfade = useCallback((nextIndex: number) => {
    const active = getActiveAudio();
    const standby = getStandbyAudio();
    if (!active || !standby) return;
    const wanted = clampCrossfadeDuration(crossfadeConfig.duration, active.duration);
    if (wanted <= 0) return;
    const outgoing = activeSlotRef.current;
    const incoming = otherSlot(outgoing);
    const transition = prepareTransition('crossfade', nextIndex, 0);
    if (!transition) return;

    transition.start = () => {
      if (transitionRef.current !== transition || transition.ramp) return;
      if (!isPlayingRef.current) {
        transition.ready = true;
        return;
      }
      // The next song took a moment to load: fade in the time that is left, so the old one doesn't stop halfway.
      const left = active.duration - active.currentTime;
      const seconds = Number.isFinite(left) ? Math.max(MIN_CROSSFADE_SEC, Math.min(wanted, left)) : wanted;
      const from = slotGraphRef.current[outgoing];
      const to = slotGraphRef.current[incoming];
      transition.ramp = new CrossfadeRamp({
        seconds,
        lanes: from && to ? crossfadeLanes(from.fade, to.fade) : null,
        onLevels: (outLevel, inLevel) => {
          setSlotFade(outgoing, outLevel);
          setSlotFade(incoming, inLevel);
        },
        onDone: () => completeTransitionRef.current(transition),
      });
      standby.play().catch((err) => {
        if (err?.name !== 'AbortError') failTransition(transition);
      });
      transition.ramp.play();
    };
    transition.release = () => {
      standby.removeEventListener('canplay', transition.start);
      transition.ramp?.cancel();
    };
    standby.addEventListener('canplay', transition.start, { once: true });
  }, [getActiveAudio, getStandbyAudio, crossfadeConfig.duration, prepareTransition, setSlotFade, failTransition]);

  /**
   * Blends into the next song on the beat. When the beats can't be lined up in time nothing has been heard of the
   * next song yet, and this one gets the plain crossfade at its end.
   */
  const beginBeatBlend = useCallback((nextIndex: number, plan: BlendPlan) => {
    const context = audioCtxRef.current;
    const from = slotGraphRef.current[activeSlotRef.current];
    const to = slotGraphRef.current[otherSlot(activeSlotRef.current)];
    const playing = queue[stateRef.current.currentIndex];
    if (!context || !from || !to || !playing || from.element !== getActiveAudio() || to.element !== getStandbyAudio()) {
      beatMatchFailedRef.current = true;
      return;
    }
    rateEaseRef.current?.abort();
    const transition = prepareTransition('beat', nextIndex, 0);
    if (!transition) return;
    const stop = new AbortController();
    transition.release = () => {
      stop.abort();
      transition.ramp?.cancel();
    };
    void lineUpSongs({
      context,
      plan,
      outgoing: from,
      incoming: to,
      loadClip: (song, start, seconds, signal) => api.crossfade.reference((song === 'outgoing' ? playing : transition.track).id, start, seconds, signal),
      signal: stop.signal,
    }).then((startAt) => {
      if (transitionRef.current !== transition) return;
      console.info('[Player] beat match', { linedUp: startAt != null, inSec: startAt == null ? null : startAt - context.currentTime });
      if (startAt == null) {
        cancelCrossfade();
        beatMatchFailedRef.current = true;
        return;
      }
      transition.ramp = new CrossfadeRamp({
        seconds: plan.lengthSec,
        lanes: blendLanes(from, to, plan),
        onDone: () => completeTransitionRef.current(transition),
      });
      transition.ramp.play({ at: startAt });
    });
  }, [cancelCrossfade, getActiveAudio, getStandbyAudio, prepareTransition, queue]);

  /** Loads the next song so it can start the moment this one ends (see `handleEnded`). */
  const beginZeroGap = useCallback((nextIndex: number) => {
    prepareTransition('zerogap', nextIndex, 1);
  }, [prepareTransition]);

  const finalizeZeroGap = useCallback((transition: Transition) => {
    getStandbyAudio()?.play().catch(() => {});
    completeTransition(transition);
  }, [completeTransition, getStandbyAudio]);

  // The song fading in was taken out of the queue, or another one comes next and this one can't be heard yet.
  const nextIndex = currentIndex + 1 < queue.length ? currentIndex + 1 : repeatMode === 'all' ? 0 : -1;
  const nextTrackId = queue[nextIndex] ? String(queue[nextIndex].id) : '';
  useEffect(() => {
    const transition = transitionRef.current;
    if (!transition) return;
    const id = String(transition.track.id);
    if (transition.ramp ? !queue.some((track) => String(track.id) === id) : nextTrackId !== id) cancelCrossfade();
  }, [cancelCrossfade, nextTrackId, queue]);

  const plannedBlend = useBlendPlan({
    enabled: !isRemote && !(isNative && pureModeOn(nativeAudio.settings)) && crossfadeConfig.mode === 'crossfade' && !!crossfadeConfig.beatMatch && repeatMode !== 'one',
    queue,
    currentIndex,
    nextIndex,
    seconds: crossfadeConfig.duration,
  });

  // A beat-matched blend ends before the song does, so "repeat one" chosen meanwhile has to stop it.
  useEffect(() => {
    if (repeatMode === 'one' && transitionRef.current?.kind === 'beat') cancelCrossfade();
  }, [cancelCrossfade, repeatMode]);

  // Cancel crossfade when playToken changes (user skipped)
  useEffect(() => {
    cancelCrossfade();
    beatMatchFailedRef.current = false;
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playToken]);

  // Load track and start playback. Depends on playToken which increments on
  // every explicit play action (Play, Play All, queue click), so even clicking
  // play on the same track forces a fresh load + play.
  useEffect(() => {
    if (offBrowser) return;
    const audio = activeSlotRef.current === 'A' ? audioRef.current : audioBRef.current;
    if (!audio || !currentTrack) return;
    const url = getPreferredTrackStreamUrl(currentTrack);
    forceTranscodeForTrackRef.current = false;
    if (shouldPreserveTransitionPlayback({
      handoffInProgress: handoffInProgressRef.current,
      expectedUrl: url,
      loadedUrl: loadedUrlRef.current,
      currentAudioSrc: audio.currentSrc || audio.src,
    })) {
      loadedUrlRef.current = url;
      handoffInProgressRef.current = false;
      setLoading(false);
      setAudioError(null);
      return;
    }
    handoffInProgressRef.current = false;
    rateEaseRef.current?.abort();
    console.info('[Player] load-track', {
      playToken,
      isPlaying,
      ...buildPlaybackDebugInfo(currentTrack, url),
    });
    loadedUrlRef.current = url;
    assignSlotTrack(activeSlotRef.current, queue, currentIndex);
    audio.src = url;
    // Set pending seek for remember-progress playlists
    const resumeAt = state.resumeAt;
    if (resumeAt && resumeAt.playToken === playToken && String(resumeAt.trackId) === String(currentTrack.id)) {
      // Play On handoff back to this browser: continue where the renderer was.
      pendingSeekRef.current = resumeAt.sec;
    } else if (queueSource?.type === 'playlist' && queueSource.rememberProgress) {
      pendingSeekRef.current = savedProgressRef.current(currentTrack);
    } else if (currentTrack.startAtSec != null && currentTrack.startAtSec > 0) {
      // Mix Story timeline click-to-seek (MixStoryView.tsx): playTrack() is
      // called fresh for the clicked position, so this is really "start
      // already seeked to X" rather than a live seek of already-playing
      // audio — same onCanPlay-driven mechanism as remember-progress above.
      pendingSeekRef.current = currentTrack.startAtSec;
    } else {
      pendingSeekRef.current = null;
    }
    lastProgressSaveTimeRef.current = -Infinity;
    audio.load(); setCurrentTime(0); setDuration(currentTrack.duration ?? 0); setLoading(true); setAudioError(null);
    if (isPlaying) {
      ensureEqForElement(audioRef.current, 'A');
      ensureEqForElement(audioBRef.current, 'B');
      ensureEqContextsRunning();
      if (isVinylMode && playToken !== lastNeedleDropTokenRef.current) {
        lastNeedleDropTokenRef.current = playToken;
        triggerVinylNeedleDropRef.current(audio);
      }
      audio.play().catch((err) => {
        console.warn('[Player] play() rejected after load', {
          ...buildPlaybackDebugInfo(currentTrack, url),
          error: err instanceof Error ? err.message : String(err),
        });
      });
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playToken, currentTrack?.id, isVinylMode, offBrowser]);

  // Handle pause/resume toggling (user clicks pause then play without changing track).
  useEffect(() => {
    if (offBrowser) return;
    const audio = getActiveAudio();
    if (!audio || !currentTrack) return;
    if (isPlaying) {
      ensureEqForElement(audioRef.current, 'A');
      ensureEqForElement(audioBRef.current, 'B');
      ensureEqContextsRunning();
      const transition = transitionRef.current;
      // Paused during a fade: both songs go on from there.
      if (transition?.ramp) {
        getStandbyAudio()?.play().catch(() => {});
        transition.ramp.play(transition.kind === 'beat' ? { within: PAUSED_BLEND_SEC } : {});
        if (audio.ended) return;
      } else if (transition?.ready) {
        transition.start();
      }
      const preferredUrl = getPreferredTrackStreamUrl(currentTrack);
      const expectedUrl = forceTranscodeForTrackRef.current
        ? (getTranscodeFallbackUrl(preferredUrl) ?? preferredUrl)
        : preferredUrl;
      console.info('[Player] resume-check', {
        ...buildPlaybackDebugInfo(currentTrack, expectedUrl),
        loadedUrl: loadedUrlRef.current,
        hasAudioError: Boolean(audio.error),
        forceTranscodeForTrack: forceTranscodeForTrackRef.current,
      });
      if (loadedUrlRef.current !== expectedUrl || audio.error) {
        console.info('[Player] reload-before-play', {
          ...buildPlaybackDebugInfo(currentTrack, expectedUrl),
          reason: loadedUrlRef.current !== expectedUrl ? 'url_changed' : 'audio_error',
        });
        loadedUrlRef.current = expectedUrl;
        audio.src = expectedUrl;
        audio.load();
        setCurrentTime(0); setDuration(currentTrack.duration ?? 0); setLoading(true); setAudioError(null);
      }
      audio.play().catch((err) => {
        console.warn('[Player] play() rejected on resume', {
          ...buildPlaybackDebugInfo(currentTrack, expectedUrl),
          error: err instanceof Error ? err.message : String(err),
        });
      });
    } else {
      console.info('[Player] pause', {
        ...buildPlaybackDebugInfo(currentTrack, loadedUrlRef.current),
      });
      audio.pause();
      saveProgressRef.current(currentIndexRef.current);
      const transition = transitionRef.current;
      const progress = transition?.ramp?.pause() ?? 0;
      if (transition?.kind === 'beat' && progress < 0.5) {
        // The beats won't line up after a pause: stay with this song, which still has its plain crossfade.
        cancelCrossfade();
      } else if (transition?.ramp) {
        getStandbyAudio()?.pause();
      }
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isPlaying, ensureEqForElement, ensureEqContextsRunning, offBrowser]);

  // Entering Play On or the desktop engine: silence and unload both slots; something else plays now.
  useEffect(() => {
    if (!offBrowser) return;
    cancelCrossfade();
    rateEaseRef.current?.abort();
    for (const audio of [audioRef.current, audioBRef.current]) {
      if (!audio) continue;
      audio.pause();
      audio.removeAttribute('src');
      audio.load();
    }
    loadedUrlRef.current = '';
    setLoading(false);
    setAudioError(null);
    setEqOpen(false);
  }, [cancelCrossfade, offBrowser]);

  // Renderer position, interpolated between server ticks (paused while the user drags a seek bar).
  useEffect(() => {
    if (!remote || seeking) return undefined;
    const fallbackDuration = currentTrack?.duration ?? 0;
    setDuration(remote.durationSec ?? fallbackDuration);
    const tick = () => {
      const t = remotePositionAt(remote, Date.now(), fallbackDuration);
      currentTimeRef.current = t;
      setCurrentTime(t);
    };
    tick();
    if (remote.status !== 'playing') return undefined;
    const id = window.setInterval(tick, 250);
    return () => window.clearInterval(id);
  }, [currentTrack?.duration, remote, seeking]);

  // This browser's sleep timer: fades out over the last seconds, then pauses and restores the volume.
  const localSleep = useLocalSleepTimer(() => {
    cancelCrossfade();
    getActiveAudio()?.pause();
    onStateChange({ ...state, isPlaying: false });
  });
  const cancelLocalSleep = localSleep.cancel;
  useEffect(() => {
    if (isRemote) cancelLocalSleep();
  }, [cancelLocalSleep, isRemote]);

  // Desktop engine: slot A stands for the song playing and slot B for the next one, so levelling and saved/Auto EQ
  // work out each song's gain and curve just as they do in the browser.
  const [slotSoundRev, setSlotSoundRev] = useState(0);
  slotSoundChangedRef.current = () => {
    if (offBrowserRef.current) setSlotSoundRev((n) => n + 1);
  };
  useEffect(() => {
    if (!isNative) return;
    activeSlotRef.current = 'A';
    assignSlotTrack('A', queue, currentIndex);
    const next = nextIndexAfter(currentIndex, queue.length, repeatMode);
    if (next != null) assignSlotTrack('B', queue, next);
    showActiveSlotEq();
  }, [isNative, queue, currentIndex, repeatMode, assignSlotTrack, showActiveSlotEq]);
  const nativePure = pureModeOn(nativeAudio.settings);
  const nativeSound = useMemo<NativeSound | undefined>(() => {
    if (!isNative) return undefined;
    const items: Record<string, NativeItemSound> = {};
    for (const slot of ['A', 'B'] as const) {
      const track = slotLoudnessRef.current[slot].track;
      if (!track) continue;
      const eq = slotEqRef.current[slot];
      const allowed = !!eq && (eq.source === 'auto' ? autoEqEnabled : savedEqEnabled);
      items[String(track.id)] = { gainDb: slotGainDbRef.current[slot], eq: allowed && eq ? eq.bands : null };
    }
    return {
      settings: {
        pure: nativePure,
        eq: parametricBands,
        itemEq: autoEqEnabled || savedEqEnabled,
        levelling: loudnessMode !== 'off',
        crossfadeSec: crossfadeConfig.mode === 'crossfade' ? crossfadeConfig.duration : 0,
      },
      items,
    };
  // slotSoundRev: a slot's gain or curve changed (kept in refs).
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isNative, slotSoundRev, nativePure, parametricBands, autoEqEnabled, savedEqEnabled, loudnessMode, crossfadeConfig.mode, crossfadeConfig.duration]);
  const nativeAnalyser = useMemo(() => new NativeAnalyser(), []);

  // End-of-track/album timers stop at the end of this song.
  const sleepNextEntry = currentIndex + 1 < queue.length ? queue[currentIndex + 1] : repeatMode === 'all' ? queue[0] : null;
  const sleepStopsNow = !isRemote && sleepStopsAfterCurrent(localSleep.timer, queue[currentIndex], sleepNextEntry);

  // Desktop engine: the queue stays here; the engine plays the current song and the next one (gapless).
  const native = useNativePlayer({
    enabled: isNative,
    queue,
    currentIndex,
    isPlaying,
    playToken,
    resumeAt: state.resumeAt,
    volume: muted ? 0 : volume * localSleep.fade,
    repeatMode: repeatMode as 'off' | 'one' | 'all',
    deviceName: nativeAudio.device?.name ?? null,
    onAdvance: (index) => {
      saveProgressRef.current(currentIndexRef.current, 0);
      onStateChange({ ...state, currentIndex: index, isPlaying: true });
    },
    stopAfterCurrent: sleepStopsNow,
    onFinished: () => {
      if (sleepStopsNow) cancelLocalSleep();
      saveProgressRef.current(currentIndexRef.current, 0);
      onStateChange({ ...state, isPlaying: false });
    },
    startAt: (track) => savedProgressRef.current(track),
    notify: (text, tone) => playOn?.notify({ text, tone }),
    sound: nativeSound,
    // The song has to play to its end when the sleep timer stops there.
    blend: sleepStopsNow ? null : plannedBlend,
    onLevels: (wave) => nativeAnalyser.push(wave),
  });
  nativeSeekRef.current = native.seek;
  const nativeOutputLine = isNative && native.badge
    ? `${native.badge.rows[0]?.[1] ?? ''} → ${native.badge.rows[1]?.[1] ?? ''}`
    : null;
  useEffect(() => {
    setNativeBitPerfect(Boolean(isNative && native.badge?.accent));
  }, [isNative, native.badge?.accent]);
  useEffect(() => {
    if (!isNative || seeking) return;
    currentTimeRef.current = native.positionSec;
    setCurrentTime(native.positionSec);
    setDuration(native.durationSec ?? currentTrack?.duration ?? 0);
  }, [currentTrack?.duration, isNative, native.durationSec, native.positionSec, seeking]);
  // Remember-progress playlists: save every 5 s of play, as the browser player does. Only when the engine reports
  // something new, and only for the song it is playing (a queue move must not file the last song's spot).
  useEffect(() => {
    const t = native.positionSec;
    if (!isNative || seeking || !isPlaying || native.status !== 'playing' || t <= 0) return;
    if (native.trackId == null || native.trackId !== String(queue[currentIndexRef.current]?.id)) return;
    if (Math.abs(t - lastProgressSaveTimeRef.current) < 5) return;
    lastProgressSaveTimeRef.current = t;
    saveProgressRef.current(currentIndexRef.current);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [native.positionSec, native.status, native.trackId]);
  // Paused on This PC: save where it stopped.
  const nativeWasPlayingRef = useRef(false);
  useEffect(() => {
    if (!isNative) {
      nativeWasPlayingRef.current = false;
      return;
    }
    if (nativeWasPlayingRef.current && !isPlaying) saveProgressRef.current(currentIndexRef.current);
    nativeWasPlayingRef.current = isPlaying;
  }, [isNative, isPlaying]);
  useEffect(() => {
    if (isNative) setAudioError(native.error);
  }, [isNative, native.error]);
  const [sleepOpen, setSleepOpen] = useState(false);
  const sleepButtonRef = useRef<HTMLButtonElement | null>(null);
  const sleepPopupRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    if (!sleepOpen) return undefined;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (target && (sleepPopupRef.current?.contains(target) || sleepButtonRef.current?.contains(target))) return;
      setSleepOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setSleepOpen(false);
    };
    window.addEventListener('pointerdown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [sleepOpen]);

  // The audio elements mount with the first queued track, after the saved volume loaded.
  const hasAudio = queue.length > 0;
  useEffect(() => {
    outputLevelRef.current = { volume: volume * localSleep.fade, muted };
    writeSlotVolume('A');
    writeSlotVolume('B');
  }, [volume, muted, writeSlotVolume, localSleep.fade, hasAudio]);
  useEffect(() => {
    letPitchFollowSpeed(audioRef.current);
    letPitchFollowSpeed(audioBRef.current);
  }, [hasAudio]);

  useEffect(() => {
    if (!isVinylMode || !shouldRunVinylFx) return;
    void preloadVinylFx();
  }, [isVinylMode, shouldRunVinylFx]);

  useEffect(() => { setAudioReady(true); }, []);

  useEffect(() => {
    const transitionedToPlaying = !wasPlayingRef.current && isPlaying;
    wasPlayingRef.current = isPlaying;
    if (!transitionedToPlaying || !isVinylMode || offBrowser) return;
    const audio = getActiveAudio();
    triggerVinylNeedleDrop(audio, 0.8 * vinylNeedleDropIntensity);
  }, [getActiveAudio, isPlaying, offBrowser, isVinylMode, triggerVinylNeedleDrop, vinylNeedleDropIntensity]);

  const playIndex = (i: number) => { saveProgressRef.current(currentIndex); onStateChange({ ...state, currentIndex: i, isPlaying: true, playToken: playToken + 1 }); };
  const playNext  = useCallback(() => {
    saveProgressRef.current(currentIndexRef.current);
    if (repeatModeRef.current === 'one') {
      onStateChange({ ...state, isPlaying: true, playToken: playToken + 1 });
    } else if (currentIndex < queue.length - 1) {
      onStateChange({ ...state, currentIndex: currentIndex + 1, isPlaying: true, playToken: playToken + 1 });
    } else if (repeatModeRef.current === 'all') {
      onStateChange({ ...state, currentIndex: 0, isPlaying: true, playToken: playToken + 1 });
    } else {
      onStateChange({ ...state, isPlaying: false });
    }
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [currentIndex, queue.length, state]);
  playNextRef.current = playNext;

  const toggleShuffle = () => {
    if (isVinylMode) return;
    if (remote) {
      remoteActions?.setShuffle(!remote.shuffle);
      return;
    }
    const next = !shuffled;
    setShuffled(next);
    if (next && queue.length > 1) {
      const current = queue[currentIndex];
      const rest = queue.filter((_, i) => i !== currentIndex);
      for (let i = rest.length - 1; i > 0; i--) {
        const j = Math.floor(Math.random() * (i + 1));
        [rest[i], rest[j]] = [rest[j], rest[i]];
      }
      const newQueue = [...rest.slice(0, currentIndex), current, ...rest.slice(currentIndex)];
      onStateChange({ ...state, queue: newQueue });
    }
  };
  const playPrev = () => {
    if (isRemote) {
      remoteActions?.prev();
      return;
    }
    const active = getActiveAudio();
    if ((active?.currentTime ?? 0) > 3) { restartTransitionRef.current(); if (active) active.currentTime = 0; }
    else if (currentIndex > 0) playIndex(currentIndex - 1);
  };
  const removeFromQueue = (i: number) => {
    const nq = queue.filter((_, idx) => idx !== i);
    let ni = currentIndex;
    if (i < currentIndex) ni--; else if (i === currentIndex) ni = Math.min(currentIndex, nq.length - 1);
    onStateChange({ queue: nq, currentIndex: Math.max(0, ni), isPlaying: i === currentIndex ? false : isPlaying, playToken });
  };
  const clearQueue = () => {
    cancelCrossfade();
    getActiveAudio()?.pause();
    onStateChange({ queue: [], currentIndex: 0, isPlaying: false, playToken });
  };

  useEffect(() => {
    if (isVinylMode && shuffled) {
      setShuffled(false);
    }
  }, [isVinylMode, shuffled, setShuffled]);

  const cycleRepeatMode = useCallback(() => {
    const cycle = (mode: 'off' | 'one' | 'all') => (mode === 'off' ? 'one' : mode === 'one' ? 'all' : 'off');
    if (remote) {
      remoteActions?.setRepeat(cycle(remote.repeat));
      return;
    }
    setRepeatMode(cycle(repeatModeRef.current));
  }, [remote, remoteActions, setRepeatMode]);

  // What the controls show and change: the renderer's state while it is the target.
  const shownShuffle = remote ? remote.shuffle : shuffled;
  const shownRepeat = remote ? remote.repeat : repeatMode;
  const shownVolume = remote ? remote.volume ?? 0 : volume;
  const shownMuted = remote ? remote.muted : muted;
  const shownLoading = isRemote ? remote?.status === 'loading' : isNative ? native.status === 'loading' : loading;
  const volumeLocked = isRemote && !(remote?.canSetVolume && remote.volume != null);
  const volumeLockedTitle = `${remote?.deviceName ?? 'This speaker'}'s volume is fixed`;
  const playNextClick = () => {
    if (isRemote) remoteActions?.next();
    else playNext();
  };
  const changeVolume = (value: number) => {
    if (isRemote) {
      if (volumeLocked) return;
      remoteActions?.setVolume(value);
      if (remote?.muted) remoteActions?.setMuted(false);
      return;
    }
    setVolume(value);
    setMuted(false);
  };
  const toggleMuted = () => {
    if (isRemote) {
      if (!volumeLocked) remoteActions?.setMuted(!remote?.muted);
      return;
    }
    setMuted((m) => !m);
  };

  const togglePlay = () => {
    if (queue.length > 0) onStateChange({ ...state, isPlaying: !isPlaying });
  };
  const seekBy = (deltaSeconds: number) => {
    if (liveTrack || !(duration > 0)) return;
    seekToTime(currentTimeRef.current + deltaSeconds, true);
  };
  const nudgeVolume = (delta: number) => {
    if (volumeLocked) return;
    changeVolume(Math.max(0, Math.min(1, (shownMuted ? 0 : shownVolume) + delta)));
  };

  // One stable object; the handlers it calls are refreshed every render.
  const transportHandlersRef = useRef({ seekToTime, changeVolume, toggleMuted, togglePlay, playPrev, playNextClick, seekBy, nudgeVolume });
  transportHandlersRef.current = { seekToTime, changeVolume, toggleMuted, togglePlay, playPrev, playNextClick, seekBy, nudgeVolume };
  const transportControls = useMemo<PlayerTransportControls>(() => ({
    seek: (seconds) => transportHandlersRef.current.seekToTime(seconds, true),
    setVolume: (value) => transportHandlersRef.current.changeVolume(value),
    toggleMute: () => transportHandlersRef.current.toggleMuted(),
    togglePlay: () => transportHandlersRef.current.togglePlay(),
    previous: () => transportHandlersRef.current.playPrev(),
    next: () => transportHandlersRef.current.playNextClick(),
    seekBy: (delta) => transportHandlersRef.current.seekBy(delta),
    nudgeVolume: (delta) => transportHandlersRef.current.nudgeVolume(delta),
  }), []);
  useEffect(() => {
    onTransportControlsChange?.(transportControls);
    return () => onTransportControlsChange?.(null);
  }, [onTransportControlsChange, transportControls]);

  // End-of-track/album timers stop here instead of advancing (also blocks the crossfade/zerogap start).
  const sleepStopsRef = useRef(false);
  sleepStopsRef.current = sleepStopsNow;
  useEffect(() => {
    if (sleepStopsNow && transitionRef.current?.kind === 'beat') cancelCrossfade();
  }, [cancelCrossfade, sleepStopsNow]);
  const stopForSleep = () => {
    localSleep.cancel();
    onStateChange({ ...state, isPlaying: false });
  };
  const remoteSleep = remote ? remote.sleep : null;
  const sleepControls = useMemo<SleepTimerControls>(() => (
    isRemote
      ? {
        timer: remoteSleep,
        local: false,
        start: (mode, minutes) => remoteActions?.setSleep(mode, minutes),
        cancel: () => remoteActions?.clearSleep(),
      }
      : { timer: localSleep.timer, local: true, start: localSleep.start, cancel: localSleep.cancel }
  ), [isRemote, localSleep.cancel, localSleep.start, localSleep.timer, remoteActions, remoteSleep]);
  useEffect(() => { onSleepTimerChange?.(sleepControls); }, [onSleepTimerChange, sleepControls]);
  useEffect(() => () => onSleepTimerChange?.(null), [onSleepTimerChange]);
  const sleepNow = useSleepClock(sleepControls.timer?.mode === 'minutes');
  const sleepBadge = sleepTimerBadge(sleepControls.timer, sleepNow);
  const sleepLabel = sleepTimerLabel(sleepControls.timer, sleepNow);

  useEffect(() => {
    if (!lyricsOpen || !currentTrack?.id) return;
    if (isSyntheticTrackId(currentTrack.id)) return;
    if (lyricsTrackId === currentTrack.id && (lyricsText || lyricsError)) return;
    let cancelled = false;
    setLyricsLoading(true);
    setLyricsError(null);
    setLyricsText('');
    setLyricsSource(null);
    setLyricsSynced([]);
    api.trackLyrics(currentTrack.id)
      .then((result) => {
        if (cancelled) return;
        setLyricsTrackId(currentTrack.id);
        setLyricsText(result.lyrics);
        setLyricsSource(result.source);
        setLyricsSynced(Array.isArray(result.synced) ? result.synced : []);
      })
      .catch((e: any) => {
        if (cancelled) return;
        setLyricsTrackId(currentTrack.id);
        setLyricsError(e.message || 'Lyrics not found');
      })
      .finally(() => {
        if (!cancelled) setLyricsLoading(false);
      });
    return () => { cancelled = true; };
  }, [lyricsOpen, currentTrack?.id, lyricsTrackId, lyricsText, lyricsError]);

  const activeSyncedLyricIndex = (() => {
    if (!lyricsSynced.length) return -1;
    let idx = -1;
    for (let i = 0; i < lyricsSynced.length; i++) {
      if (currentTime >= lyricsSynced[i].time) idx = i;
      else break;
    }
    return idx;
  })();

  useEffect(() => {
    if (!lyricsOpen || !karaokeMode || activeSyncedLyricIndex < 0) return;
    const activeLine = syncedLineRefs.current[activeSyncedLyricIndex];
    if (!lyricsBodyRef.current || !activeLine) return;
    activeLine.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }, [lyricsOpen, karaokeMode, activeSyncedLyricIndex]);

  useEffect(() => {
    onPlaybackSnapshotChange?.({
      currentTrack,
      currentTime,
      duration,
      isPlaying,
      volume: shownVolume,
      muted: shownMuted,
      loading: shownLoading,
      audioError,
      nativeOutput: nativeOutputLine,
    });
  }, [audioError, currentTime, currentTrack, duration, isPlaying, nativeOutputLine, onPlaybackSnapshotChange, shownLoading, shownMuted, shownVolume]);

  const mediaActions = {
    play: () => onStateChange({ ...state, isPlaying: true }),
    pause: () => onStateChange({ ...state, isPlaying: false }),
    stop: () => {
      onStateChange({ ...state, isPlaying: false });
      if (!liveTrack) seekToTime(0, true);
    },
    previous: playPrev,
    next: playNextClick,
    seekTo: (seconds: number) => seekToTime(seconds, true),
  };
  // On "This PC" the desktop app shows the song in Windows' media controls; the page's Media Session stays off.
  useNativeMediaControls(
    {
      enabled: isNative,
      track: currentTrack,
      live: liveTrack,
      albumOverride: isBoogieMixSyntheticTrackId(currentTrack?.id) ? 'BoogieMix' : null,
    },
    { ...mediaActions, toggle: () => onStateChange({ ...state, isPlaying: !isPlaying }) },
  );
  useMediaSession(
    {
      track: isNative ? null : currentTrack,
      isPlaying,
      position: currentTime,
      duration,
      canSeek: !liveTrack && !(isVinylMode && vinylHardcore) && !(isRemote && !remote?.canSeek),
      albumOverride: isBoogieMixSyntheticTrackId(currentTrack?.id) ? 'BoogieMix' : null,
    },
    mediaActions,
  );

  /** Starts loading the next song when this one is close enough to its end. */
  const maybeBeginTransition = (audio: HTMLAudioElement) => {
    if (repeatMode === 'one' || crossfadeConfig.mode === 'off' || !(audio.duration > 0)) return;
    if (crossfadeTriggeredRef.current || transitionRef.current || sleepStopsRef.current) return;
    if (nextIndex < 0) return;
    const blend = plannedBlend;
    if (blend && !beatMatchFailedRef.current && blend.from === String(currentTrack?.id) && blend.to === nextTrackId) {
      const until = blend.plan.outStartSec - audio.currentTime;
      if (until <= PREPARE_SEC && until >= LATEST_PREPARE_SEC) {
        beginBeatBlend(nextIndex, blend.plan);
        return;
      }
    }
    const threshold = computeTransitionThreshold(crossfadeConfig.mode, clampCrossfadeDuration(crossfadeConfig.duration, audio.duration));
    const remaining = audio.duration - audio.currentTime;
    if (remaining > threshold || remaining <= 0) return;
    crossfadeTriggeredRef.current = true;
    if (crossfadeConfig.mode === 'crossfade') beginCrossfade(nextIndex);
    else beginZeroGap(nextIndex);
  };

  const handleEnded = (audio: HTMLAudioElement) => {
    const transition = transitionRef.current;
    if (sleepStopsRef.current) {
      if (transition) cancelCrossfade();
      setCurrentTime((prev) => Math.max(prev, duration));
      stopForSleep();
      return;
    }
    // The fade is running and takes over by itself.
    if (transition?.ramp) return;
    setCurrentTime((prev) => Math.max(prev, duration));
    console.info('[Player] ended', {
      ...buildPlaybackDebugInfo(currentTrack, loadedUrlRef.current),
    });
    if (repeatMode === 'one') {
      if (transition) cancelCrossfade();
      audio.currentTime = 0;
      audio.play().catch(() => {});
    } else if (transition?.kind === 'zerogap') {
      finalizeZeroGap(transition);
    } else {
      // Also when the next song never got ready to fade in.
      if (transition) cancelCrossfade();
      playNext();
    }
  };

  const handleActiveError = (audio: HTMLAudioElement) => {
    // It starts over from the beginning, at its own speed.
    if (transitionRef.current?.kind === 'beat' && !transitionRef.current.ramp) cancelCrossfade();
    const code = audio.error?.code ?? 0;
    const fallbackUrl = !forceTranscodeForTrackRef.current
      ? getTranscodeFallbackUrl(loadedUrlRef.current || audio.currentSrc || audio.src)
      : null;
    if (fallbackUrl) {
      console.warn('[Player] stream error, retrying with transcoding', {
        ...buildPlaybackDebugInfo(currentTrack, loadedUrlRef.current || audio.currentSrc || audio.src),
        code,
        fallbackUrl,
      });
      forceTranscodeForTrackRef.current = true;
      loadedUrlRef.current = fallbackUrl;
      audio.src = fallbackUrl;
      audio.load();
      setLoading(true);
      setAudioError('Direct stream failed, retrying with transcoding...');
      if (isPlaying) {
        audio.play().catch((err) => {
          console.warn('[Player] play() rejected during fallback retry', {
            ...buildPlaybackDebugInfo(currentTrack, fallbackUrl),
            error: err instanceof Error ? err.message : String(err),
          });
        });
      }
      return;
    }
    const ext = getTrackExtension(currentTrack).replace(/^\./, '').toUpperCase();
    const msgs: Record<number, string> = { 1:'Playback aborted', 2:'Network error — check server', 3:`Cannot decode this ${ext} file`, 4:`${ext} is not supported by your browser` };
    console.error('[Player] fatal audio error', {
      ...buildPlaybackDebugInfo(currentTrack, loadedUrlRef.current || audio.currentSrc || audio.src),
      code,
      message: msgs[code] ?? 'Playback error',
      forceTranscodeForTrack: forceTranscodeForTrackRef.current,
    });
    setAudioError(msgs[audio.error?.code ?? 0] ?? 'Playback error'); setLoading(false);
    // Streams require a session; an expired one surfaces as a media error, not a 401.
    const failedUrl = loadedUrlRef.current;
    api.auth.sessionValid().then((valid) => {
      if (!valid && loadedUrlRef.current === failedUrl) setAudioError('Session expired. Sign in again.');
    }).catch(() => {});
    // Stop playback on error so isPlaying transitions false→true on the
    // next Play All / play action, ensuring the isPlaying effect fires and
    // can pick up any stream URL changes (e.g. noTranscode toggle).
    onStateChange({ ...state, isPlaying: false });
  };

  /** Media events of a slot. Only the slot that plays drives the player; the standby's errors end its handover. */
  const slotHandlers = (slot: Slot): React.AudioHTMLAttributes<HTMLAudioElement> => {
    const whenActive = (handle: (audio: HTMLAudioElement) => void) => (e: React.SyntheticEvent<HTMLAudioElement>) => {
      if (activeSlotRef.current === slot) handle(e.currentTarget);
    };
    return {
      onTimeUpdate: whenActive((audio) => {
        localSleep.check();
        const t = audio.currentTime;
        if (!seeking) { currentTimeRef.current = t; setCurrentTime(t); }
        if (!seeking && t > 0 && t - lastProgressSaveTimeRef.current >= 5) {
          lastProgressSaveTimeRef.current = t;
          saveProgressRef.current(currentIndexRef.current);
        }
        if (!seeking) maybeBeginTransition(audio);
      }),
      onDurationChange: whenActive((audio) => { if (!currentTrack?.duration) setDuration(audio.duration); }),
      onEnded: whenActive(handleEnded),
      onCanPlay: whenActive((audio) => {
        console.info('[Player] can-play', {
          ...buildPlaybackDebugInfo(currentTrack, loadedUrlRef.current),
        });
        const pending = pendingSeekRef.current;
        if (pending !== null) {
          pendingSeekRef.current = null;
          const target = audio.duration > 0 ? Math.min(pending, audio.duration - 1) : pending;
          audio.currentTime = target;
          currentTimeRef.current = target;
          setCurrentTime(target);
        }
        setLoading(false); setAudioError(null);
      }),
      onWaiting: whenActive(() => {
        console.info('[Player] waiting', {
          ...buildPlaybackDebugInfo(currentTrack, loadedUrlRef.current),
        });
        setLoading(true);
      }),
      onError: (e) => {
        if (activeSlotRef.current === slot) handleActiveError(e.currentTarget);
        else if (transitionRef.current && e.currentTarget.getAttribute('src')) failTransition(transitionRef.current);
      },
    };
  };

  if (queue.length === 0) return null;

  return (
    <>
      {hybridPreview && (
        <PlayerAdaptiveAccent
          imageUrl={currentTrackAlbumArt}
          enabled={adaptiveAccentEnabled}
        />
      )}
      {showQueue && showJukebox && jukebox ? (
        <JukeboxPopup jukebox={jukebox} onClose={() => setShowJukebox(false)} bottom={playerDockHeight} />
      ) : showQueue && (
        <QueuePanel queue={queue} currentIndex={currentIndex}
          onSelect={playIndex} onRemove={removeFromQueue}
          onClear={clearQueue} onClose={() => setShowQueue(false)}
          onOpenArtist={onOpenArtistById ? (artist) => { onOpenArtistById(artist.id, artist.name); setShowQueue(false); } : undefined}
          lockSelect={isVinylMode && vinylHardcore}
          lockEdit={isVinylMode}
          jukebox={jukebox}
          onOpenJukebox={() => { refreshJukebox?.(); setShowJukebox(true); }}
          bottom={playerDockHeight}
        />
      )}
      {outputOpen && playOn && !headless && (
        <OutputPanel
          playOn={playOn}
          onClose={closeOutput}
          anchorRef={outputButtonRef}
          popupVars={dockPopupVars}
          bottom={playerDockHeight}
        />
      )}

      {/* Two slots: one plays, the other loads and fades in the next song. */}
      <audio
        data-loudness-gain={slotGainDb.A}
        ref={(el) => {
          audioRef.current = el;
          if (activeSlotRef.current === 'A') selectVuElement(el);
        }}
        {...slotHandlers('A')}
        preload="auto"
      />
      <audio
        data-loudness-gain={slotGainDb.B}
        ref={audioBRef}
        {...slotHandlers('B')}
        preload="auto"
      />

      {headless ? null : (

      <div
        ref={dockRef}
        data-hybrid-preview-surface={hybridPreview ? 'player' : undefined}
        data-vintage-dock={vintage ? vintage.id : undefined}
        style={{
          ...P.bar,
          ...(hybridPreview ? hybridPlayerStyles.bar : {}),
          // Vintage: the dock is its own surface (dark on Record Shop, aluminium on Hi-Fi Console), so its palette is scoped here.
          ...(vintage ? { ...(vintage.dockVars as React.CSSProperties), ...vintage.styles.dockBar } : {}),
          ...(isVinylMode ? P.barVinyl : {}),
        }}
      >
        {/* Album art */}
        <div style={{
          ...P.albumArtWrap,
          ...(hybridPreview ? hybridPlayerStyles.albumArtWrap : {}),
          ...(vintage ? vintage.styles.dockAlbumArtWrap : {}),
        }}>
          {currentTrackCoverAlbumIds ? (
            <PlaylistArtwork albumIds={currentTrackCoverAlbumIds} compact responsive />
          ) : currentTrackAlbumArt ? (
            <img
              src={currentTrackAlbumArt}
              alt={currentTrackMeta.album ? `${currentTrackMeta.album} cover` : 'Album cover'}
              style={P.albumArt}
            />
          ) : (
            <div style={P.albumArtPlaceholder} aria-hidden="true" />
          )}
        </div>

        {/* Track info */}
        <div style={P.trackInfo}>
          <div style={P.trackTitleRow}>
            <div style={P.trackTitle}>{currentTrackTitle}</div>
            {currentTrack && canSoundsLike(currentTrack.id, soundProfilesAvailable) && (
              <button
                type="button"
                style={P.soundsLikeButton}
                onClick={() => openSoundsLike(currentTrack.id)}
                title="Sounds Like This"
                aria-label="Sounds Like This"
              >
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M3 12h1M7 8v8M11 4v16M15 7v10M19 10v4" />
                </svg>
              </button>
            )}
          </div>
          {!offBrowser && getTranscodeWarning(currentTrack, ffmpegAvailable)
            ? <div style={{ fontSize: 12, color: '#f59e0b', marginTop: 2 }}>⚠ {getTranscodeWarning(currentTrack, ffmpegAvailable)}</div>
            : (
              <div style={P.trackSub}>
                {currentTrackMeta.artist ? (
                  onOpenArtist || onOpenArtistById ? (
                    <span style={{ position: 'relative' }}>
                      <button
                        type="button"
                        style={P.trackArtistLink}
                        onClick={() => { void openCurrentArtist(); }}
                        title={`Open ${currentTrackMeta.artist}`}
                        aria-label={`Open artist ${currentTrackMeta.artist}`}
                        aria-haspopup="menu"
                      >
                        {currentTrackMeta.artist}
                      </button>
                      {artistChooser && (
                        <ArtistChooser
                          artists={artistChooser}
                          onChoose={(artist) => onOpenArtistById?.(artist.id, artist.name)}
                          onClose={() => setArtistChooser(null)}
                        />
                      )}
                    </span>
                  ) : (
                    <span style={P.trackSubText}>{currentTrackMeta.artist}</span>
                  )
                ) : (
                  <span style={P.trackSubText}>Unknown artist</span>
                )}
                {currentTrackMeta.album && (
                  <>
                    <span style={P.trackSubText}> · </span>
                    {onOpenAlbum ? (
                      <button
                        type="button"
                        style={P.trackAlbumLink}
                        onClick={() => onOpenAlbum(currentTrackMeta.album, currentTrackMeta.artist || null)}
                        title={`Open album ${currentTrackMeta.album}`}
                        aria-label={`Open album ${currentTrackMeta.album}`}
                      >
                        {currentTrackMeta.album}
                      </button>
                    ) : (
                      <span style={P.trackSubText}>{currentTrackMeta.album}</span>
                    )}
                  </>
                )}
                {isRemote && playOn?.deviceName && (
                  <>
                    <span style={P.trackSubText}> · </span>
                    <button
                      type="button"
                      style={P.playingOnLink}
                      onClick={() => { setShowQueue(false); setOutputOpen(true); }}
                      title={`Playing on ${playOn.deviceName} · change`}
                      aria-label={`Playing on ${playOn.deviceName}. Change speaker`}
                    >
                      <OutputIcon size={12} style={{ flexShrink: 0 }} />
                      <span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{playOn.deviceName}</span>
                    </button>
                  </>
                )}
              </div>
            )
          }
        </div>

        {/* Transport */}
        <div style={P.controls}>
          <button style={ctrlBtn} aria-label="Previous track" onClick={playPrev}><PrevIcon /></button>
          <button style={{ ...ctrlBtn, ...P.playBtn, ...(vintage ? vintage.styles.dockPlayBtn : {}) }} aria-label={isPlaying ? 'Pause' : 'Play'} onClick={() => onStateChange({ ...state, isPlaying: !isPlaying })}>
            {shownLoading ? <span style={{ fontSize: 14, lineHeight: 1 }}>•••</span> : isPlaying ? <PauseIcon /> : <PlayIcon />}
          </button>
          <button style={ctrlBtn} aria-label="Next track" onClick={playNextClick}><NextIcon /></button>
        </div>

                {/* Progress */}
        {isVinylMode ? (
          <div style={P.vinylArea}>
            <VinylTurntable
              albumArtUrl={currentTrackAlbumArt}
              title={currentTrackTitle}
              isPlaying={isPlaying}
              currentTime={currentTime}
              duration={duration || 0}
              seekDisabled={vinylHardcore}
              onSeek={(seconds, commit) => seekToTime(seconds, commit)}
              onSeekStart={() => setSeeking(true)}
              onSeekEnd={(seconds) => {
                seekToTime(seconds, true);
                if (isPlaying && !offBrowser) {
                  const active = getActiveAudio();
                  if (active) {
                    if (!vinylHardcore) {
                      triggerVinylNeedleDrop(active, 0.9 * vinylNeedleDropIntensity);
                    }
                    active.play().catch(() => {});
                  }
                }
              }}
            />
            <div style={{ display: 'flex', flexDirection: 'column', gap: 2, minWidth: 120 }}>
              <span style={P.timeLabel}>{fmt(currentTime)} / {fmt(duration)}</span>
              <span style={{ ...P.timeLabel, color: 'var(--accent)' }}>
                Vinyl Mode{vinylNeedleDrop ? ' + Needle Drop' : ''}
              </span>
              {vinylHardcore && <span style={P.timeLabel}>Hardcore: seeking/jumping disabled</span>}
            </div>
          </div>
        ) : (
          /* Wrapper takes the progress-area flex slot; stacks badge row, panel, waveform vertically */
          <div
            data-testid="player-progress-area"
            style={{
              flex: '1 1 0',
              minWidth: PLAYER_LAYOUT.progressMinWidth,
              display: 'flex',
              flexDirection: 'column',
              gap: 2,
            }}
          >
            {/* Sonic Fingerprint badge row */}
            {sonicFingerprintChecked && (
              <div
                data-testid="sonic-fingerprint-badge-row"
                // One line only: wrapping made the dock content taller than the bar.
                style={{ display: 'flex', alignItems: 'center', gap: 5, flexWrap: 'nowrap', overflow: 'hidden', minWidth: 0 }}
              >
                {sonicFingerprint ? (
                  <>
                    {sonicFingerprint.bpmDetected != null && (
                      <span
                        style={P.fpBadge}
                        data-testid="fp-badge-bpm"
                        title="Beats per minute — detected by AI stem analysis"
                      >
                        ♩ {Math.round(sonicFingerprint.bpmDetected)} BPM
                      </span>
                    )}
                    <span
                      style={P.fpBadge}
                      data-testid="fp-badge-energy"
                      title="Energy score — overall intensity derived from stem activity (0–100%)"
                    >
                      ⚡ {Math.round(sonicFingerprint.energyScoreRefined * 100)}%
                    </span>
                    <span
                      style={P.fpBadge}
                      data-testid="fp-badge-confidence"
                      title="Analysis confidence — how reliable the AI stem analysis is (values below 30% indicate synthetic fallback data; real Demucs analysis required for full detail)"
                    >
                      ◎ {Math.round(sonicFingerprint.confidence * 100)}%
                    </span>
                    <button
                      style={{
                        ...P.fpBadge,
                        cursor: 'pointer',
                        ...(showSonicFingerprint ? hybridAudioPanelStyles.badgeAccent : {}),
                      }}
                      data-testid="fp-toggle-button"
                      onClick={() => setShowSonicFingerprint(v => !v)}
                      title="Show or hide the full Sonic Fingerprint panel — stem heatmap, energy curve, and section map"
                      aria-label={showSonicFingerprint ? 'Hide Sonic Fingerprint' : 'Show Sonic Fingerprint'}
                    >
                      {showSonicFingerprint ? 'Hide Fingerprint' : 'Sonic Fingerprint ✦'}
                    </button>
                  </>
                ) : (
                  <span
                    style={{ ...P.fpBadge, opacity: 0.45 }}
                    data-testid="fp-badge-unavailable"
                    title="This track has not been deep-analyzed yet. Run BoogieMix High Quality on a playlist containing this track to generate its Sonic Fingerprint."
                  >
                    ✦ No Sonic Fingerprint
                  </span>
                )}
              </div>
            )}

            {/* Expandable Sonic Fingerprint panel — rendered as a fixed popup above the player bar */}
            {sonicFingerprint && showSonicFingerprint && (
              <div style={{
                ...dockPopupVars,
                position: 'fixed',
                bottom: playerDockHeight + DESKTOP_PLAYER_POPUP_GAP,
                left: 12,
                right: 12,
                zIndex: 99,
              }}>
                <SonicFingerprintPanel
                  fingerprint={sonicFingerprint}
                  waveformPoints={waveformPoints}
                  waveformStatus={waveformStatus}
                  duration={duration || 0}
                  currentTime={currentTime}
                  onSeek={(time) => seekToTime(time, false)}
                  onSeekStart={() => setSeeking(true)}
                  onSeekEnd={(time) => seekToTime(time, true)}
                  onClose={() => setShowSonicFingerprint(false)}
                />
              </div>
            )}

            {/* Standard progress row: time + waveform/slider + time */}
            <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
              {audioError
                ? <span style={{ color: '#ef4444', fontSize: 13, flex: 1, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>? {audioError}</span>
                : playOn?.notice ? <PlayOnNoticeLine notice={playOn.notice} />
                : <>
                    {isNative && native.badge ? <NativeFormatBadge badge={native.badge} /> : null}
                    <span style={P.timeLabel}>{fmt(currentTime)}</span>
                    {liveTrack ? (
                      <div style={{ flex: 1, display: 'flex', alignItems: 'center' }}>
                        <span style={P.liveBadge} title="Live stream: no seeking">
                          <RadioIcon size={12} /> Live
                        </span>
                      </div>
                    ) : showWaveformProgress ? (
                      <WaveformBar
                        points={waveformPoints}
                        duration={duration || 0}
                        currentTime={currentTime}
                        status={waveformStatus}
                        onSeek={(time) => seekToTime(time, false)}
                        onSeekStart={() => setSeeking(true)}
                        onSeekEnd={(time) => seekToTime(time, true)}
                        sections={sonicFingerprint?.sectionJson}
                        transitionWindows={sonicFingerprint?.transitionWindowsJson}
                      />
                    ) : (
                      <Slider value={currentTime} max={duration || 1}
                        fill={vintage?.styles.dockProgress.fill}
                        trackHeight={vintage?.styles.dockProgress.trackHeight}
                        trackStyle={vintage?.styles.dockProgress.track}
                        thumbStyle={vintage?.styles.dockProgress.thumb}
                        onChange={v => { seekValueRef.current = v; setCurrentTime(v); }}
                        onSeekStart={() => setSeeking(true)}
                        onSeekEnd={() => {
                          if (offBrowser) { seekToTime(seekValueRef.current, true); return; }
                          setSeeking(false);
                          const a = getActiveAudio();
                          restartTransitionRef.current();
                          if (a) a.currentTime = seekValueRef.current;
                        }} />
                    )}
                    {!liveTrack && <span style={P.timeLabel}>{fmt(duration)}</span>}
                  </>
              }
            </div>
          </div>
        )}

        <div style={P.rightCluster} data-testid="player-right-cluster">
          {/* Visualizer */}
          {audioReady && showMeters && (
            // Play On: the meters can't hear the renderer, so they rest in their idle state, dimmed. The desktop
            // engine sends its levels, so they move as usual.
            <div style={{ display: 'flex', alignItems: 'center', ...(isRemote ? { opacity: hybridControlStyles.disabled.opacity } : {}) }}>
              <StereoVU
                analyser={isRemote ? null : isNative ? (nativeAnalyser as unknown as AnalyserNode) : analyserForVu}
                isPlaying={isRemote ? false : isPlaying}
                mode={vizMode}
                onSelectMode={selectVizMode}
              />
            </div>
          )}

          {/* Playback modes + Volume + Queue */}
          <div style={P.rightControls} data-testid="player-right-controls">
            <div style={P.modeControls}>
              {/* Shuffle */}
              <button
                style={{ ...ctrlBtn, color: shownShuffle ? PLAYER_THEME_TOKENS.accent : PLAYER_THEME_TOKENS.textMuted, ...(shownShuffle ? P.ctrlBtnActive : {}) }}
                title="Shuffle queue"
                disabled={isVinylMode}
                onClick={toggleShuffle}
              ><ShuffleIcon /></button>
              <button
                style={{ ...ctrlBtn, color: shownRepeat !== 'off' ? PLAYER_THEME_TOKENS.accent : PLAYER_THEME_TOKENS.textMuted, ...(shownRepeat !== 'off' ? P.ctrlBtnActive : {}) }}
                title={shownRepeat === 'off' ? 'Repeat off' : shownRepeat === 'one' ? 'Repeat track' : 'Repeat queue'}
                aria-label={shownRepeat === 'off' ? 'Repeat off' : shownRepeat === 'one' ? 'Repeat track' : 'Repeat queue'}
                onClick={cycleRepeatMode}
              >
                {shownRepeat === 'one' ? <RepeatOneIcon /> : <RepeatAllIcon />}
              </button>
              <button
                style={{ ...ctrlBtn, color: lyricsOpen ? PLAYER_THEME_TOKENS.accent : PLAYER_THEME_TOKENS.textMuted, ...(lyricsOpen ? P.ctrlBtnActive : {}) }}
                title="Show lyrics"
                aria-label="Show lyrics"
                onClick={() => {
                  setLyricsOpen((open) => !open);
                  setLyricsError(null);
                }}
              ><LyricsIcon /></button>
            </div>
            {/* Divider */}
            <div style={{ width: 1, height: 20, backgroundColor: PLAYER_THEME_TOKENS.border, flexShrink: 0 }} />
            {/* Volume icon */}
            <div style={P.volumeStack}>
              <button
                style={{ ...ctrlBtn, ...(volumeLocked ? hybridControlStyles.disabled : {}) }}
                disabled={volumeLocked}
                title={volumeLocked ? volumeLockedTitle : shownMuted ? 'Unmute' : 'Mute'}
                aria-label={shownMuted ? 'Unmute' : 'Mute'}
                onClick={toggleMuted}
              ><VolumeIcon muted={shownMuted} /></button>
              <button
                style={{
                  ...ctrlBtn,
                  color: eqOpen ? PLAYER_THEME_TOKENS.accent : PLAYER_THEME_TOKENS.textMuted,
                  ...(eqOpen ? P.ctrlBtnActive : {}),
                  ...(isRemote ? hybridControlStyles.disabled : {}),
                }}
                disabled={isRemote}
                title={isRemote ? 'EQ applies to this browser only' : 'Equalizer'}
                aria-label="Equalizer"
                onClick={() => setEqOpen((open) => !open)}
              >
                <EqIcon />
              </button>
              <button
                ref={sleepButtonRef}
                type="button"
                style={{
                  ...ctrlBtn,
                  position: 'relative',
                  color: sleepControls.timer || sleepOpen ? PLAYER_THEME_TOKENS.accent : PLAYER_THEME_TOKENS.textMuted,
                  ...(sleepControls.timer || sleepOpen ? P.ctrlBtnActive : {}),
                }}
                title={sleepLabel}
                aria-label={sleepLabel}
                aria-expanded={sleepOpen}
                onClick={() => setSleepOpen((open) => !open)}
              >
                <MoonIcon />
                {sleepBadge ? <span style={P.sleepBadge} aria-hidden="true">{sleepBadge}</span> : null}
              </button>
            </div>
            <div
              title={volumeLocked ? volumeLockedTitle : undefined}
              style={{ display: 'flex', alignItems: 'center', ...(volumeLocked ? hybridControlStyles.disabled : {}) }}
            >
              <div style={{ display: 'flex', alignItems: 'center', ...(volumeLocked ? { pointerEvents: 'none' } : {}) }}>
                {vintage ? (
                  <RotaryKnob
                    value={shownMuted ? 0 : shownVolume}
                    muted={shownMuted}
                    onChange={changeVolume}
                    onToggleMute={toggleMuted}
                  />
                ) : (
                  /* Vertical volume slider */
                  <Slider
                    value={shownMuted ? 0 : shownVolume} max={1}
                    onChange={changeVolume}
                    color={PLAYER_THEME_TOKENS.textMuted} thin
                    vertical verticalHeight={60}
                  />
                )}
              </div>
            </div>
            {eqOpen && (
              <div style={{ ...dockPopupVars, ...P.eqPopup, bottom: playerDockHeight + DESKTOP_PLAYER_POPUP_GAP }} ref={eqPopupRef} role="dialog" aria-label="Equalizer">
                <div style={P.eqHeader}>
                  <strong style={{ fontSize: 14 }}>Equalizer</strong>
                  <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 13 }}>
                    <span style={{ color: PLAYER_THEME_TOKENS.textMuted }}>Auto EQ</span>
                    <input type="checkbox" checked={autoEqEnabled} onChange={(e) => setAutoEqEnabled(e.currentTarget.checked)} />
                  </label>
                  <button style={P.eqCloseBtn} onClick={() => setEqOpen(false)} aria-label="Close equalizer"><CloseIcon /></button>
                </div>
                {isNative && nativePure && (
                  <div role="note" style={{ display: 'flex', gap: 8, alignItems: 'flex-start', fontSize: 12, padding: '8px 10px', borderRadius: 8, background: 'var(--accent-soft, color-mix(in srgb, var(--accent) 16%, transparent))', color: PLAYER_THEME_TOKENS.text }}>
                    <InfoCircleIcon />
                    <span>
                      Pure mode is on, so the EQ is off for This PC.
                      {playOn?.openAudioSettings ? (
                        <>
                          {' '}
                          <button
                            type="button"
                            onClick={() => { setEqOpen(false); playOn.openAudioSettings?.(); }}
                            style={{ padding: 0, border: 0, background: 'none', font: 'inherit', color: PLAYER_THEME_TOKENS.accent, textDecoration: 'underline', cursor: 'pointer' }}
                          >
                            Audio output settings
                          </button>
                        </>
                      ) : null}
                    </span>
                  </div>
                )}
                {eqLocked && (
                  <div style={{ fontSize: 12, color: PLAYER_THEME_TOKENS.textMuted }}>
                    Auto EQ active - preset: <strong style={{ color: PLAYER_THEME_TOKENS.text }}>{autoEqCurrentPreset}</strong>
                    <span> {'->'} <strong style={{ color: PLAYER_THEME_TOKENS.text }}>{mapGraphicProfileToParametricPreset(autoEqCurrentPreset)}</strong></span>
                  </div>
                )}
                <SavedEqPanel controls={eqControls} />
                <ParametricEqEditor
                  bands={shownBands}
                  profile={shownProfile}
                  customProfiles={customParametricProfiles}
                  locked={eqLocked}
                  newProfileName={newParametricProfileName}
                  onBandsChange={changeParametricBands}
                  onProfileChange={changeParametricProfile}
                  onNewProfileNameChange={setNewParametricProfileName}
                  onSaveProfile={saveParametricProfile}
                  onDeleteProfile={deleteParametricProfile}
                  accentColor={PLAYER_THEME_TOKENS.accent}
                />
              </div>
            )}
            {sleepOpen && (
              <div style={{ ...dockPopupVars, ...P.sleepPopup, bottom: playerDockHeight + DESKTOP_PLAYER_POPUP_GAP }} ref={sleepPopupRef} role="dialog" aria-label="Sleep timer">
                <strong style={{ fontSize: 14 }}>Sleep timer</strong>
                <SleepTimerPanel controls={sleepControls} onDone={() => setSleepOpen(false)} />
              </div>
            )}
            {/* Play On */}
            {playOn?.available && (
              <button
                ref={outputButtonRef}
                type="button"
                style={{
                  ...ctrlBtn,
                  color: outputOpen || isRemote ? PLAYER_THEME_TOKENS.accent : PLAYER_THEME_TOKENS.textMuted,
                  ...(outputOpen || isRemote ? P.ctrlBtnActive : {}),
                }}
                onClick={() => { setShowQueue(false); setOutputOpen((open) => !open); }}
                title={isRemote && playOn.deviceName ? `Playing on ${playOn.deviceName}` : 'Play on…'}
                aria-label={isRemote && playOn.deviceName ? `Playing on ${playOn.deviceName}` : 'Play on…'}
                aria-expanded={outputOpen}
              >
                <OutputIcon />
              </button>
            )}
            {/* Queue */}
            <button
              style={{ ...ctrlBtn, position: 'relative', color: showQueue ? PLAYER_THEME_TOKENS.accent : PLAYER_THEME_TOKENS.textMuted, ...(showQueue ? P.ctrlBtnActive : {}) }}
              onClick={() => { setOutputOpen(false); setShowJukebox(false); setShowQueue(q => !q); }}
              title="Playback queue"
              aria-label="Playback queue"
            >
              <QueueIcon />
              {/* A guest's request waits for the host. */}
              {jukebox?.open?.pending.length ? (
                <span data-testid="jukebox-waiting" style={{ position: 'absolute', top: 3, right: 3, width: 8, height: 8, borderRadius: '50%', background: 'var(--accent)' }} />
              ) : null}
            </button>
          </div>
          {lyricsOpen && (
            <div
              style={{ ...dockPopupVars, ...P.lyricsPopup, bottom: playerDockHeight + DESKTOP_PLAYER_POPUP_GAP }}
              role="dialog"
              aria-label="Lyrics popup"
            >
              <div style={P.lyricsHeader}>
                <strong style={hybridAudioPanelStyles.title}>Lyrics</strong>
                <div style={hybridAudioPanelStyles.headerActions}>
                  {lyricsSource && <span style={P.lyricsSource}>Source: {lyricsSource}</span>}
                  <label style={P.karaokeToggle}>
                    <input
                      type="checkbox"
                      checked={karaokeMode}
                      onChange={(e) => setKaraokeMode(e.target.checked)}
                      disabled={!lyricsSynced.length}
                    />
                    <span>Karaoke</span>
                  </label>
                  <button
                    type="button"
                    aria-label="Close lyrics"
                    onClick={() => setLyricsOpen(false)}
                    style={{ ...hybridControlStyles.iconButton, width: 30, minWidth: 30, height: 30 }}
                  >
                    <CloseIcon />
                  </button>
                </div>
              </div>
              <div style={P.lyricsBody} ref={lyricsBodyRef}>
                {lyricsLoading && <div style={P.lyricsMuted}>Loading lyrics…</div>}
                {!lyricsLoading && lyricsError && <div style={P.lyricsError}>{lyricsError}</div>}
                {!lyricsLoading && !lyricsError && karaokeMode && lyricsSynced.length > 0 && (
                  <div style={P.syncedLyricsWrap}>
                    {lyricsSynced.map((line, idx) => (
                      <div
                        key={`${line.time}-${idx}`}
                        ref={(el) => { syncedLineRefs.current[idx] = el; }}
                        style={{
                          ...P.syncedLine,
                          ...(idx === activeSyncedLyricIndex ? P.syncedLineActive : {}),
                        }}
                      >
                        {line.text}
                      </div>
                    ))}
                  </div>
                )}
                {!lyricsLoading && !lyricsError && (!karaokeMode || lyricsSynced.length === 0) && (
                  <pre style={P.lyricsText}>{lyricsText || 'Lyrics not available.'}</pre>
                )}
              </div>
            </div>
          )}
        </div>
      </div>
      )}
    </>
  );
}

const P: Record<string, React.CSSProperties> = {
  // Visualizer mode selector — shared segmented-control look, sized down for the dock.
  vizSelector: {
    ...hybridControlStyles.segmentedGroup,
    padding: 2,
    borderRadius: 9,
  },
  vizSelectorBtn: {
    ...hybridControlStyles.segment,
    width: 30, height: 22, minHeight: 22, padding: 0, borderRadius: 7,
    display: 'flex', alignItems: 'center', justifyContent: 'center',
  },
  vizSelectorBtnActive: {
    ...hybridControlStyles.segmentActive,
  },
  bar: {
    height: DESKTOP_PLAYER_DOCK_HEIGHT,
    minHeight: DESKTOP_PLAYER_DOCK_HEIGHT,
    flexShrink: 0,
    background: [
      `radial-gradient(circle at top left, color-mix(in srgb, ${PLAYER_THEME_TOKENS.accent} 18%, transparent) 0%, transparent 32%)`,
      `linear-gradient(180deg, color-mix(in srgb, ${PLAYER_THEME_TOKENS.surface} 96%, ${PLAYER_THEME_TOKENS.bg}) 0%, color-mix(in srgb, ${PLAYER_THEME_TOKENS.surface} 88%, ${PLAYER_THEME_TOKENS.bg}) 100%)`,
    ].join(','),
    borderTop: `1px solid color-mix(in srgb, ${PLAYER_THEME_TOKENS.border} 78%, transparent)`,
    display: 'flex', alignItems: 'center', gap: 12, padding: '0 20px',
    zIndex: 100, fontFamily: PLAYER_THEME_TOKENS.font,
    boxShadow: '0 -16px 30px rgba(0,0,0,0.16)',
  },
  barVinyl: {
    height: DESKTOP_VINYL_PLAYER_DOCK_HEIGHT,
    minHeight: DESKTOP_VINYL_PLAYER_DOCK_HEIGHT,
  },
  albumArtWrap: {
    width: 62,
    height: 62,
    borderRadius: 16,
    overflow: 'hidden',
    border: `1px solid color-mix(in srgb, ${PLAYER_THEME_TOKENS.border} 72%, transparent)`,
    flexShrink: 0,
    backgroundColor: PLAYER_THEME_TOKENS.surface,
    boxShadow: '0 14px 24px rgba(0,0,0,0.14)',
  },
  albumArt: {
    width: '100%',
    height: '100%',
    objectFit: 'cover',
    display: 'block',
  },
  albumArtPlaceholder: {
    width: '100%',
    height: '100%',
    background: `linear-gradient(135deg, ${PLAYER_THEME_TOKENS.border}, color-mix(in srgb, ${PLAYER_THEME_TOKENS.border} 65%, transparent))`,
  },
  trackInfo: {
    flex: '0 1 auto',
    maxWidth: PLAYER_LAYOUT.trackInfoMaxWidth,
    minWidth: PLAYER_LAYOUT.trackInfoMinWidth,
    overflow: 'hidden',
  },
  trackTitle:   { fontSize: 16, fontWeight: 700, color: PLAYER_THEME_TOKENS.text, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  trackTitleRow: { display: 'flex', alignItems: 'center', gap: 6, minWidth: 0 },
  soundsLikeButton: {
    flexShrink: 0, display: 'inline-flex', alignItems: 'center', justifyContent: 'center', width: 22, height: 22,
    padding: 0, border: 'none', borderRadius: 6, background: 'transparent', color: PLAYER_THEME_TOKENS.textMuted,
    cursor: 'pointer',
  },
  trackSub:     { display: 'flex', alignItems: 'center', fontSize: 13, marginTop: 4, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  trackSubText: { color: PLAYER_THEME_TOKENS.textMuted, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' },
  trackArtistLink: {
    background: 'transparent',
    border: 'none',
    padding: 0,
    margin: 0,
    fontSize: 13,
    fontFamily: 'inherit',
    color: PLAYER_THEME_TOKENS.accent,
    textDecoration: 'underline',
    cursor: 'pointer',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    maxWidth: '100%',
  },
  playingOnLink: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 4,
    minWidth: 0,
    background: 'transparent',
    border: 'none',
    padding: 0,
    margin: 0,
    fontSize: 13,
    fontFamily: 'inherit',
    color: PLAYER_THEME_TOKENS.accent,
    cursor: 'pointer',
    whiteSpace: 'nowrap',
    overflow: 'hidden',
  },
  trackAlbumLink: {
    background: 'transparent',
    border: 'none',
    padding: 0,
    margin: 0,
    fontSize: 13,
    fontFamily: 'inherit',
    color: PLAYER_THEME_TOKENS.accent,
    textDecoration: 'underline',
    cursor: 'pointer',
    overflow: 'hidden',
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
    maxWidth: '100%',
  },
  controls:     { display: 'flex', alignItems: 'center', gap: 8, flexShrink: 0 },
  ctrlBtn:      { background: 'rgba(255,255,255,0.03)', border: `1px solid color-mix(in srgb, ${PLAYER_THEME_TOKENS.border} 62%, transparent)`, color: PLAYER_THEME_TOKENS.textMuted, cursor: 'pointer', padding: 8, borderRadius: 999, display: 'flex', alignItems: 'center' },
  ctrlBtnActive: { background: `color-mix(in srgb, ${PLAYER_THEME_TOKENS.accent} 18%, transparent)`, boxShadow: `inset 0 1px 3px color-mix(in srgb, ${PLAYER_THEME_TOKENS.accent} 30%, transparent)` },
  playBtn:      { backgroundColor: PLAYER_THEME_TOKENS.accent, color: 'var(--on-accent, #fff)', borderRadius: '50%', width: 44, height: 44, justifyContent: 'center', padding: 0, transition: 'background-color 300ms ease, box-shadow 300ms ease', boxShadow: '0 0 18px color-mix(in srgb, var(--accent-primary, var(--accent)) 35%, transparent)' },
  progressArea: {
    flex: '1 1 0',
    minWidth: PLAYER_LAYOUT.progressMinWidth,
    display: 'flex',
    alignItems: 'center',
    gap: 10,
  },
  fpBadge: {
    ...hybridAudioPanelStyles.badge,
    whiteSpace: 'nowrap' as const,
    fontVariantNumeric: 'tabular-nums',
    cursor: 'default',
    fontFamily: 'inherit',
  },
  vinylArea: {
    flex: '1 1 0',
    display: 'flex',
    alignItems: 'center',
    gap: 12,
    minWidth: 220,
  },
  timeLabel:    { fontSize: 13, color: PLAYER_THEME_TOKENS.textMuted, flexShrink: 0, fontVariantNumeric: 'tabular-nums', minWidth: 36 },
  liveBadge:    { display: 'inline-flex', alignItems: 'center', gap: 5, padding: '2px 8px', borderRadius: 999, fontSize: 11, fontWeight: 700, letterSpacing: 0.6, textTransform: 'uppercase', color: 'var(--accent)', border: '1px solid color-mix(in srgb, var(--accent) 50%, transparent)' },
  rightCluster: { display: 'flex', alignItems: 'center', gap: 8, flexShrink: 0, marginLeft: 'auto' },
  rightControls:{ display: 'flex', alignItems: 'center', gap: 8, flexShrink: 0, position: 'relative' },
  volumeStack: { display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 2 },
  modeControls: { display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 4, flexShrink: 0 },
  eqPopup: {
    ...hybridAudioPanelStyles.popup,
    position: 'fixed',
    right: 20,
    width: 560,
    zIndex: 220,
    display: 'flex',
    flexDirection: 'column',
    padding: 12,
    gap: 12,
  },
  sleepPopup: {
    ...hybridAudioPanelStyles.popup,
    position: 'fixed',
    right: 20,
    width: 340,
    zIndex: 220,
    display: 'flex',
    flexDirection: 'column',
    padding: 14,
    gap: 10,
  },
  sleepBadge: {
    position: 'absolute',
    top: -4,
    right: -6,
    minWidth: 16,
    padding: '0 3px',
    borderRadius: 6,
    background: PLAYER_THEME_TOKENS.accent,
    color: 'var(--on-accent, #fff)',
    fontSize: 9,
    fontWeight: 700,
    lineHeight: '13px',
    textAlign: 'center',
    pointerEvents: 'none',
  },
  eqHeader: {
    ...hybridAudioPanelStyles.header,
    minHeight: 38,
    margin: '-12px -12px 0',
    padding: '8px 8px 8px 14px',
  },
  eqCloseBtn: {
    ...hybridControlStyles.iconButton,
    width: 30,
    minWidth: 30,
    height: 30,
  },
  eqProfileLabel: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
  },
  eqCustomRow: {
    display: 'flex',
    alignItems: 'center',
    gap: 8,
  },
  eqInput: {
    flex: 1,
    minWidth: 140,
    backgroundColor: 'var(--bg)',
    border: `1px solid ${PLAYER_THEME_TOKENS.border}`,
    color: PLAYER_THEME_TOKENS.text,
    borderRadius: 6,
    padding: '5px 8px',
    fontSize: 14,
    fontFamily: 'inherit',
    outline: 'none',
  },
  eqActionBtn: {
    backgroundColor: 'var(--bg)',
    border: `1px solid ${PLAYER_THEME_TOKENS.border}`,
    color: PLAYER_THEME_TOKENS.text,
    borderRadius: 6,
    padding: '5px 10px',
    fontSize: 14,
    fontFamily: 'inherit',
    cursor: 'pointer',
  },
  eqStatus: {
    fontSize: 12,
    color: PLAYER_THEME_TOKENS.textMuted,
  },
  eqSelect: {
    backgroundColor: 'var(--bg)',
    border: `1px solid ${PLAYER_THEME_TOKENS.border}`,
    color: PLAYER_THEME_TOKENS.text,
    borderRadius: 6,
    padding: '5px 8px',
    fontSize: 14,
    fontFamily: 'inherit',
  },
  eqBands: {
    display: 'flex',
    alignItems: 'flex-start',
    justifyContent: 'space-between',
    gap: 8,
  },
  eqBandCol: {
    display: 'flex',
    flexDirection: 'column',
    alignItems: 'center',
    gap: 4,
    minWidth: 44,
  },
  eqBandLabel: {
    fontSize: 12,
    color: PLAYER_THEME_TOKENS.textMuted,
  },
  eqDbLabel: {
    fontSize: 12,
    color: PLAYER_THEME_TOKENS.textMuted,
    minWidth: 34,
    textAlign: 'center',
  },
  lyricsPopup: {
    ...hybridAudioPanelStyles.popup,
    position: 'fixed',
    right: 20,
    bottom: DESKTOP_PLAYER_DOCK_HEIGHT + DESKTOP_PLAYER_POPUP_GAP,
    width: 360,
    maxHeight: 320,
    zIndex: 200,
    display: 'flex',
    flexDirection: 'column',
  },
  lyricsHeader: {
    ...hybridAudioPanelStyles.header,
    color: PLAYER_THEME_TOKENS.text,
  },
  lyricsSource: {
    ...hybridAudioPanelStyles.badge,
  },
  lyricsBody: {
    ...hybridAudioPanelStyles.body,
  },
  lyricsText: {
    margin: 0,
    whiteSpace: 'pre-wrap',
    fontFamily: PLAYER_THEME_TOKENS.font,
    fontSize: 13,
    color: PLAYER_THEME_TOKENS.text,
    lineHeight: 1.45,
  },
  lyricsMuted: {
    fontSize: 13,
    color: PLAYER_THEME_TOKENS.textMuted,
  },
  lyricsError: {
    fontSize: 13,
    color: 'var(--danger)',
  },
  karaokeToggle: {
    display: 'inline-flex',
    alignItems: 'center',
    gap: 4,
    fontSize: 12,
    color: PLAYER_THEME_TOKENS.textMuted,
  },
  syncedLyricsWrap: {
    display: 'flex',
    flexDirection: 'column',
    gap: 4,
  },
  syncedLine: {
    padding: '7px 9px',
    borderRadius: 8,
    fontSize: 14,
    color: PLAYER_THEME_TOKENS.textMuted,
    lineHeight: 1.4,
    transition: 'color 120ms ease, background 120ms ease',
  },
  syncedLineActive: {
    color: PLAYER_THEME_TOKENS.accent,
    fontWeight: 700,
    background: 'var(--accent-soft)',
  },
};
