/**
 * Defines mobile Mobile Shell behavior for the BoogieBox React client.
 */

import type { LoudnessPrefs } from '../audio/loudness';
import type { RadioStation } from '../radioStations';
import type { AppSettings, Artist, Album, AuthUser, ClientEntityId, Library, Playlist, PlaylistTrack, QueueSource, Stats, Track } from '../types';
import type { PlaybackSnapshot, PlayerState } from '../components/Player';
import type { EntityId } from '../entityId';
import type { HybridThemeMode } from '../hybridPreview';

/** Mobile Tab Id is part of this module's public API. */
export type MobileTabId = 'home' | 'browse' | 'search' | 'playlists' | 'now-playing';

/** Mobile Active Video is part of this module's public API. */
export interface MobileActiveVideo {
  title: string;
  mediaFileId: ClientEntityId;
  resumeSeconds?: number | null;
}

/** Mobile Shared Props is part of this module's public API. */
export interface MobileSharedProps {
  currentUser: AuthUser;
  libraries: Library[];
  /** Library totals; null until loaded. Home shows the no-music picture when there are no tracks. */
  stats?: Stats | null;
  settings: AppSettings;
  hybridThemeMode: HybridThemeMode;
  adaptiveAccentEnabled: boolean;
  hideCompilationOnlyArtists: boolean;
  ffmpegAvailable: boolean | null;
  playbackMode: 'standard' | 'vinyl';
  vinylHardcore: boolean;
  vinylNeedleDrop: boolean;
  vinylAnalogFxDisabled: boolean;
  vinylNeedleDropIntensity: number;
  /** Loudness levelling for this browser (per-user). */
  loudness?: LoudnessPrefs;
  onLoudnessChange?: (change: Partial<LoudnessPrefs>) => void;
  playerState: PlayerState;
  playbackSnapshot: PlaybackSnapshot | null;
  openPlaylistId: EntityId | null;
  onPlaybackStateChange: (state: PlayerState) => void;
  /** Local playback position, for the Play On handoff to a renderer. */
  onPlaybackPosition?: (seconds: number) => void;
  onPlayTrack: (track: Track, allTracks?: Track[], source?: QueueSource) => void;
  onAddToQueue: (track: Track) => void;
  /** Replaces what comes next in the queue with a playlist's tracks. */
  onReplaceUpcoming?: (playlistId: ClientEntityId, tracks: Track[]) => void;
  /** Plays an internet radio station (in this browser). */
  onPlayRadioStation?: (station: RadioStation) => void;
  onConsumeOpenPlaylist: () => void;
  onSettingsChange: (settings: AppSettings) => void;
  onHybridThemeModeChange: (mode: HybridThemeMode) => void;
  onAdaptiveAccentEnabledChange: (enabled: boolean) => void;
  onPlaybackModeChange: (mode: 'standard' | 'vinyl') => void;
  onVinylHardcoreChange: (enabled: boolean) => void;
  onVinylNeedleDropChange: (enabled: boolean) => void;
  onVinylAnalogFxDisabledChange: (enabled: boolean) => void;
  onVinylNeedleDropIntensityChange: (intensity: number) => void;
}

/** Mobile Browse Selection is part of this module's public API. */
export interface MobileBrowseSelection {
  artist: Artist | null;
  album: Album | null;
  tracks: Track[];
}

/** Mobile Playlist Selection is part of this module's public API. */
export interface MobilePlaylistSelection {
  playlist: Playlist | null;
  tracks: PlaylistTrack[];
}
