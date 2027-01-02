/**
 * Defines Index behavior for BoogieBox.
 */

import type { BlendPlan } from '../audio/beatMatch';
import type { EntityId } from '../entityId';

/** Client Entity Id is part of this module's public API. */
export type ClientEntityId = EntityId;

/** Library Folder is part of this module's public API. */
export interface LibraryFolder {
  id: ClientEntityId;
  library_id: ClientEntityId;
  path: string;
  position: number;
  added_at?: string | null;
}

/** Library is part of this module's public API. */
export interface Library {
  id: ClientEntityId;
  path: string | null;
  primary_path?: string | null;
  name: string;
  library_type?: 'music';
  scanner_profile?: string;
  metadata_mode?: string;
  added_at: string;
  last_scan: string | null;
  track_count: number;
  folder_count?: number;
  folders?: LibraryFolder[];
  /** Missing tracks the last scan kept instead of deleting (offline folder, unreadable folder, mass removal). */
  missing_kept?: number;
  missing_kept_reason?: MissingKeptReason | null;
  /** The server scans folders of this library by itself when their files change (on by default). */
  watch_enabled?: boolean;
}

/** Why a scan kept tracks whose files it could not find. */
export type MissingKeptReason = 'folder_unavailable' | 'mass_removal' | 'unreadable_folder';

/** Track is part of this module's public API. */
export interface Track {
  id: ClientEntityId;
  file_path?: string;
  file_name: string;
  file_size: number | null;
  format: string | null;
  duration: number | null;
  bitrate: number | null;
  sample_rate: number | null;
  channels: number | null;
  /** Source bit depth (lossless files); only on the single-track detail (`api.track`). */
  bits_per_sample?: number | null;
  title: string | null;
  artist: string | null;
  album: string | null;
  library_name: string | null;
  track_number: number | null;
  disc_number: number | null;
  year: number | null;
  genre: string | null;
  composer: string | null;
  comment: string | null;
  bpm: number | null;
  bpm_detected?: number | null;
  bpm_source?: string | null;
  bpm_confidence?: number | null;
  album_id?: ClientEntityId | null;
  /** Up to 4 album ids for a 2x2 collage cover — set only on synthesized
   * BoogieMix tracks (see `mixOutputToTrack` in PlaylistsView.tsx), where a
   * single `album_id` can't represent a mix spanning several albums. */
  cover_album_ids?: ClientEntityId[] | null;
  scanned_at: string;
  last_played_at?: string | null;
  play_count?: number | null;
  rating?: number | null;
  has_deep_analysis?: boolean;
  /** When set, `getPreferredTrackStreamUrl` uses this instead of deriving a
   * library-track stream URL from `id` — lets a non-library playable (e.g. a
   * rendered BoogieMix output) be queued/played through the normal Player
   * flow. See `mixOutputToTrack` in PlaylistsView.tsx. */
  stream_url_override?: string;
  /** When set, Player seeks here once the track has loaded (reuses the same
   * `pendingSeekRef` mechanism as remember-progress playlists) — lets the
   * Mix Story timeline's click-to-seek start playback already positioned at
   * the clicked point instead of always restarting at 0:00. */
  startAtSec?: number;
  /** Why this track is in an Artist Radio queue (set only by `/artists/:id/radio`). */
  radio_reason?: RadioReason | null;
  /** Name of the jukebox guest who asked for it (Play On queues). */
  requested_by?: string | null;
  /** Play On queue entry id; set only on tracks mirrored from a renderer session (`remote/remoteBridge.ts`). */
  remoteQid?: number;
  /** A live stream with no fixed length (an internet radio station, see `radioStations.ts`). */
  live?: boolean;
  /** Main then featured artists, each a link. Only on album track lists, the track detail and an
   * artist's credits; elsewhere show `artist` (the tagged text). */
  artists?: ArtistLink[];
  /** The track's other files (decision E15). On album track lists the preferred copy carries the copies it
   * stands for (they are left out of the list); on the track detail, every other copy. */
  copies?: TrackCopy[];
}

/** Another file holding the same track of the same album. */
export interface TrackCopy {
  id: ClientEntityId;
  format: string | null;
  /** The folder the file sits in. */
  folder: string;
}

/** What an artist did on a track. */
export type CreditRole = 'main' | 'featured' | 'composer' | 'remixer' | 'conductor' | 'producer' | 'performer';

/** A main or featured artist of a track. */
export interface ArtistLink {
  id: ClientEntityId;
  name: string;
  role: 'main' | 'featured';
}

/** One credit in Track Info (`GET /tracks/:id/credits`). */
export interface TrackCredit {
  role: CreditRole;
  /** Instrument or vocal part for a performer. */
  subRole: string;
  artistId: ClientEntityId;
  name: string;
  creditedName: string;
  mbid: string | null;
  /** `tag`, `mbid`, `text`, `split`, `role_tag`, `mb_recording`, `mb_search` or `discogs`. */
  source: string;
}

/** Response of `GET /tracks/:id/credits`. */
export interface TrackCredits {
  creditText: string;
  credits: TrackCredit[];
}

/** A track in an artist's Credits section, with the artist's roles on it. */
export interface CreditedTrack extends Track {
  roles: CreditRole[];
}

/** Response of `GET /artists/:id/credits`. */
export interface ArtistCredits {
  /** Tracks per role, other than the artist's own tracks. */
  counts: Partial<Record<CreditRole, number>>;
  /** Every track the artist performs on (own + main/featured elsewhere). */
  performed_tracks: number;
  tracks: CreditedTrack[];
}

/** Split rules and the never-split list (`/admin/artist-credits/rules`). */
export interface CreditRules {
  separators: string[];
  titleFeat: boolean;
  exceptions: string[];
}

export interface CreditRulesView extends CreditRules {
  /** Every separator that can be turned on. */
  available: string[];
}

/** How the rules read one name (`/admin/artist-credits/preview`). */
export interface CreditPreviewLine {
  text: string;
  credits: { name: string; role: CreditRole }[];
  kept: 'neverSplit' | 'knownArtist' | null;
  off: string[];
}

/** A library's online credit sources. */
export interface LibraryCreditSwitches {
  exact: boolean;
  matched: boolean;
  discogs: boolean;
}

/** Album editions report (`GET /admin/editions/preview`): what the edition scanner would do. */
export interface EditionsPreview {
  /** Album rows that are one album spelled differently; the survivor first. */
  merges: {
    key: string;
    albums: {
      id: ClientEntityId; title: string; albumArtist: string; trackCount: number; locked: boolean; survivor: boolean;
    }[];
  }[];
  /** Tracks held in more than one file; the preferred copy first. */
  copies: {
    albumId: ClientEntityId;
    albumTitle: string;
    albumArtist: string;
    discNumber: number;
    trackNumber: number;
    title: string;
    copies: { trackId: ClientEntityId; format: string; folder: string; duration: number; preferred: boolean }[];
  }[];
  tracksTotal: number;
  tracksWithReleaseId: number;
  tracksWithVersion: number;
  splits: {
    albumId: ClientEntityId;
    title: string;
    albumArtist: string;
    locked: boolean;
    editions: { key: string; label: string; trackCount: number; year: number | null }[];
    untaggedTracks: number;
  }[];
  groups: {
    key: string;
    albums: { id: ClientEntityId; title: string; label: string | null; year: number | null; trackCount: number }[];
  }[];
}

/** A combined artist ("A feat. B") from older scans that carries user data. */
export interface CombinedArtistReview {
  id: string;
  name: string;
  creditedTo: { name: string; role: CreditRole }[];
  rating: number | null;
  favourite: boolean;
  locked: boolean;
  mergeMaster: boolean;
}

/** Why a track is in an Artist Radio queue — rendered as a chip in the queue. */
export interface RadioReason {
  kind: 'seed' | 'similar' | 'mood' | 'style';
  /** Seed/similar: the seed artist's name; mood: the mood bucket; style: the shared tag. */
  label: string;
}

/** The closed set of mood buckets Artist Radio can be built around. */
export type RadioMoodBucket =
  | 'chill'
  | 'melancholic'
  | 'uplifting'
  | 'energetic'
  | 'dark'
  | 'dreamy'
  | 'romantic'
  | 'aggressive';

/** Artist Radio focus: the artist and artists like it, or lean on moods. */
export type RadioFocus = 'similar' | 'mood';

/** User-chosen Artist Radio options (all optional server-side; these are the defaults). */
export interface ArtistRadioOptions {
  focus: RadioFocus;
  /** Empty = auto-pick from the artist. */
  moods: RadioMoodBucket[];
  /** 0 = familiar … 1 = adventurous. */
  variety: number;
}

/** Response of `GET /artists/:id/radio`. */
export interface ArtistRadioResponse {
  artist: string;
  tags: string[];
  moods: RadioMoodBucket[];
  mix: { seed: number; similar: number; mood: number };
  coverage: { tagged: number; candidates: number };
  /** Set when the queue was built from less data than usual (never an error). */
  degraded: string | null;
  tracks: Track[];
}

/** Response of `GET /artists/:id/radio/options` — what the options popover offers. */
export interface ArtistRadioOptionsSnapshot {
  tags: string[];
  autoMoods: RadioMoodBucket[];
  moods: Array<{ bucket: RadioMoodBucket; available: boolean; auto: boolean }>;
  /** Library-wide background tagging progress. */
  libraryTagProgress: { tagged: number; candidates: number };
}

/** Response of `GET /radio/metadata/status` (Settings). */
export interface RadioMetadataStatus {
  mode: 'off' | 'lazy' | 'full';
  keylessEnabled: boolean;
  tracksChecked: number;
  tracksTotal: number;
  artistsTagged: number;
  artistsTotal: number;
  /** MusicBrainz recordings whose credits were fetched, of those the library settings ask for. */
  creditRecordingsChecked?: number;
  creditRecordingsTotal?: number;
  /** Albums looked up on Discogs for credits. */
  creditAlbumsChecked?: number;
  creditAlbumsTotal?: number;
  /** Albums whose details (release type, label, styles) were looked up, of those that can be. */
  albumDetailsChecked?: number;
  albumDetailsTotal?: number;
}

/** Artist is part of this module's public API. */
export interface Artist {
  id: ClientEntityId;
  name: string;
  track_count: number;
  album_count: number;
  rating?: number | null;
  play_count?: number | null;
  metadata_locked?: number;
  /** Set while a merge master is waiting on its one-shot post-merge online
   * identity match (artist consolidation §6.5) — `None` outside the artist
   * detail fetch, same as `metadata_locked`. */
  identity_lock_pending?: number;
  description?: string | null;
  styles?: string[];
}

/** One name absorbed into a merge master (artist consolidation). */
export interface ArtistMergeMember {
  id: ClientEntityId;
  original_name: string;
  album_count: number;
  track_count: number;
}

/** Whether — and from what — an artist is currently a merge master. */
export interface ArtistMergeInfo {
  merged: boolean;
  members: ArtistMergeMember[];
}

/** Result of splitting one or more merge members back out. */
export interface UnmergeResult {
  master: Artist | null;
  new_artist_ids: ClientEntityId[];
}

/** A collection-owned artist resolved from provider similarity metadata. */
export interface SimilarArtist extends Artist {
  score: number;
  providers: Array<'deezer' | 'listenbrainz'>;
}

/** Similar artists response for one local source artist. */
export interface SimilarArtistsResponse {
  sourceArtistId: ClientEntityId;
  artists: SimilarArtist[];
}

/** `GET /api/albums/{id}/sounds-like`: albums by other artists that sound like it, closest first. */
export interface SimilarAlbumsResponse {
  albums: Array<Album & { similarity: number }>;
}

/** Artist Browse Page is part of this module's public API. */
export interface ArtistBrowsePage {
  items: Artist[];
  total: number;
  limit: number;
  offset: number;
  has_more: boolean;
}

/** Album is part of this module's public API. */
export interface Album {
  id: ClientEntityId;
  title: string;
  artist: string | null;
  album_artist: string | null;
  year: number | null;
  genre: string | null;
  releaseType?: 'album' | 'single' | 'ep' | 'compilation';
  track_count: number;
  total_duration?: number | null;
  metadata_locked?: number;
  description?: string | null;
  label?: string | null;
  rating?: number | null;
  /** Edition label from the title ("2010 Deluxe"); on the grid, the artist page and the album detail. */
  edition_label?: string | null;
  /** The edition group's original year; on the grid, the artist page and the album detail. */
  original_year?: number | null;
  /** Set by `groupAlbumVersions`: how many versions this card stands for (2 or more). */
  version_count?: number;
  /** Album detail only: the provider that filled each field (`musicbrainz`, `discogs`, `spotify`), `legacy`
   *  for a value from before sources were kept, null when the files or a person set it. */
  detailSources?: { releaseType: string | null; label: string | null; year: string | null };
}

/** One album of an edition group that holds more than one album (`/api/album-versions`). */
export interface VersionInfo {
  albumId: ClientEntityId;
  group: string;
  label: string | null;
  year: number | null;
  originalYear: number | null;
  trackCount: number;
  /** The user's plays of the album's tracks. */
  plays: number;
  /** The user shows this version first. */
  pinned: boolean;
}

/** One version on the album page's "Other versions" strip. */
export interface AlbumVersion {
  id: ClientEntityId;
  title: string;
  label: string | null;
  year: number | null;
  trackCount: number;
  format: string | null;
}

/** An album's edition details and every version of it, itself included (`/api/albums/{id}/versions`). */
export interface AlbumVersions {
  label: string | null;
  originalYear: number | null;
  pinned: boolean;
  versions: AlbumVersion[];
}

/** Latest Album is part of this module's public API. */
export interface LatestAlbum extends Album {
  added_at: string | null;
  latest_scanned_at: string | null;
}

/** Genre is part of this module's public API. */
export interface Genre {
  genre: string;
  track_count: number;
}

/** Home Genre Summary is part of this module's public API. */
export interface HomeGenreSummary {
  label: string;
  canonical_key: string;
  track_count: number;
  artist_count: number;
  album_count: number;
  raw_labels: string[];
}

/** Stats is part of this module's public API. */
export interface Stats {
  total_tracks: number;
  total_artists: number;
  total_albums: number;
  total_libraries: number;
  total_hours: number | null;
  total_gb: number | null;
}

/** Scan Job is part of this module's public API. */
export interface ScanJob {
  id: ClientEntityId;
  library_id: ClientEntityId;
  started_at: string;
  finished_at: string | null;
  status: 'pending' | 'running' | 'done' | 'failed' | 'error';
  files_found: number;
  files_scanned: number;
  errors: number;
  currentFile?: string;
  queue_position?: number | null;
  running_job?: {
    id: ClientEntityId;
    library_id: ClientEntityId;
    started_at: string;
    library_name: string;
  } | null;
}

/** Search Top Result is part of this module's public API. */
export interface SearchTopResult {
  type: 'track' | 'artist' | 'album';
  id: ClientEntityId;
  title: string;
  subtitle?: string | null;
  image_url?: string | null;
  library_id?: ClientEntityId | null;
  library_type?: 'music' | null;
  year?: number | null;
  score: number;
  match_reason?: 'exact' | 'prefix' | 'fts' | 'metadata' | 'library';
}

/** Search Group Summary is part of this module's public API. */
export interface SearchGroupSummary {
  total: number;
  has_more: boolean;
}

/** Search Result is part of this module's public API. */
export interface SearchResult {
  tracks: Track[];
  total: number;
  page: number;
  limit: number;
  hasMore?: boolean;
  artists: Artist[];
  albums: Album[];
  top_results?: SearchTopResult[];
  groups?: {
    tracks: SearchGroupSummary;
    artists: SearchGroupSummary;
    albums: SearchGroupSummary;
  };
}

/** Home Top Rated is part of this module's public API. */
export interface HomeTopRated {
  artists: Artist[];
  albums: Album[];
  tracks: Track[];
}

/** Sort Field is part of this module's public API. */
export type SortField = 'title' | 'artist' | 'album' | 'year' | 'duration' | 'bitrate' | 'genre' | 'rating' | 'relevance';
/** Sort Order is part of this module's public API. */
export type SortOrder = 'asc' | 'desc';

/** App Settings is part of this module's public API. */
export interface AppSettings {
  // Theme colors
  colorBg: string;
  colorSurface: string;
  colorBorder: string;
  colorAccent: string;
  colorText: string;
  colorTextMuted: string;
  bgTexture: string;
  fontFamily: string;
  // DLNA
  dlnaEnabled: string;
  dlnaFriendlyName: string;
  dlnaPort: string;
  // Crossfade
  crossfadeMode: string;
  crossfadeDuration: string;
  crossfadeBeatMatch: string;
  // Shared playback settings (admin-controlled, applies to all users)
  vinylMode: string;
  transcodeQuality: string;
  replayGainEnabled: string;
  // Waveforms
  waveformGenerateOnMissing: string;
  waveformBackgroundEnabled: string;
  waveformBackgroundFrequencyHours: string;
  waveformBackgroundBatchSize: string;
  bpmBackgroundEnabled: string;
  bpmBackgroundFrequencyHours: string;
  scanDebugLoggingEnabled: string;
  deepmixDebugLoggingEnabled: string;
  boogiemixOutputFolder: string;
  boogiemixDeepAnalysisBackgroundMode: string;
  boogiemixDeepAnalysisPauseBackground: string;
  boogiemixDeepAnalysisMaxDurationMins: string;
  boogiemixDeepAnalysisModel: string;
  boogiemixHighQualityWaitMs: string;
  boogiemixBpmWaitMs: string;
  boogiemixWaveformWaitMs: string;
}

/** Scan Schedule is part of this module's public API. */
export interface ScanSchedule {
  id: ClientEntityId;
  library_id: ClientEntityId;
  library_name: string;
  library_path: string;
  enabled: number;
  frequency_hours: number;
  last_run: string | null;
  next_run: string | null;
  created_at: string;
}

/** Admin Queue Entry is part of this module's public API. */
export interface AdminQueueEntry {
  id: ClientEntityId;
  status: string;
  library_id: ClientEntityId | null;
  library_name: string | null;
  job_type: string | null;
  files_scanned: number | null;
  files_found: number | null;
  errors: number | null;
  started_at: string | null;
  finished_at: string | null;
  current_step: string | null;
  playlist_name: string | null;
  track_title: string | null;
  error_message: string | null;
}

/** Admin Post Scan Job Type is part of this module's public API. */
export type AdminPostScanJobType =
  | 'refresh_library_mappings'
  | 'cache_artist_images'
  | 'cache_album_images'
  | 'warm_track_lyrics';

/** Admin Queue Snapshot is part of this module's public API. */
export interface AdminQueueSnapshot {
  fetched_at: string;
  queues: {
    scan: AdminQueueEntry[];
    postScan: AdminQueueEntry[];
    mix: AdminQueueEntry[];
    deepAnalysis: AdminQueueEntry[];
  };
}

/** DEFAULT SETTINGS is part of this module's public API. */
export const DEFAULT_SETTINGS: AppSettings = {
  colorBg:        '#161312',
  colorSurface:   '#211c1a',
  colorBorder:    '#3a2f2b',
  colorAccent:    '#d08b52',
  colorText:      '#f2ece5',
  colorTextMuted: '#b6a79b',
  bgTexture:      'none',
  fontFamily:     'Aptos, "Segoe UI Variable", "Segoe UI", Inter, system-ui, sans-serif',
  dlnaEnabled:      'false',
  dlnaFriendlyName: 'BoogieBox',
  dlnaPort:         '8200',
  crossfadeMode:     'off',
  crossfadeDuration: '2',
  crossfadeBeatMatch: 'false',
  vinylMode: 'standard',
  transcodeQuality: 'high',
  replayGainEnabled: 'false',
  waveformGenerateOnMissing: 'true',
  waveformBackgroundEnabled: 'false',
  waveformBackgroundFrequencyHours: '24',
  waveformBackgroundBatchSize: '100',
  bpmBackgroundEnabled: 'false',
  bpmBackgroundFrequencyHours: '24',
  scanDebugLoggingEnabled: 'false',
  deepmixDebugLoggingEnabled: 'false',
  boogiemixOutputFolder: '',
  boogiemixDeepAnalysisBackgroundMode: 'off',
  boogiemixDeepAnalysisPauseBackground: 'false',
  boogiemixDeepAnalysisMaxDurationMins: '15',
  boogiemixDeepAnalysisModel: 'mdx_extra_q',
  boogiemixHighQualityWaitMs: '20000',
  boogiemixBpmWaitMs: '15000',
  boogiemixWaveformWaitMs: '15000',
};

/** FONT OPTIONS is part of this module's public API. */
export const FONT_OPTIONS = [
  { label: 'Aptos / Segoe',    value: 'Aptos, "Segoe UI Variable", "Segoe UI", Inter, system-ui, sans-serif' },
  { label: 'Manrope',          value: 'Manrope, "Segoe UI Variable", "Segoe UI", Inter, system-ui, sans-serif' },
  { label: 'Plus Jakarta Sans', value: '"Plus Jakarta Sans", "Segoe UI Variable", "Segoe UI", Inter, system-ui, sans-serif' },
  { label: 'Space Grotesk',    value: '"Space Grotesk", "Segoe UI Variable", "Segoe UI", Inter, system-ui, sans-serif' },
  { label: 'IBM Plex Mono',    value: 'IBM Plex Mono' },
  { label: 'Fira Code',        value: 'Fira Code' },
  { label: 'JetBrains Mono',   value: 'JetBrains Mono' },
  { label: 'Source Code Pro',  value: 'Source Code Pro' },
  { label: 'Roboto Mono',      value: 'Roboto Mono' },
  { label: 'Inter',            value: 'Inter' },
  { label: 'System UI',        value: 'system-ui, sans-serif' },
];

/** Playlist is part of this module's public API. */
export interface Playlist {
  id: EntityId;
  name: string;
  description: string | null;
  created_at: string | null;
  updated_at: string | null;
  track_count: number;
  total_duration: number | null;
  art_album_ids?: ClientEntityId[];
  remember_progress?: number;
  /** `smart` playlists pick their own tracks from rules. */
  kind?: 'manual' | 'smart';
}

/** `GET /api/playlists/{id}/snapshot`: a playlist and its tracks from one read. */
export interface PlaylistSnapshot {
  playlist: Playlist;
  tracks: PlaylistTrack[];
  /** Smart playlists only. */
  membershipRevision: number | null;
  /** Set when a smart playlist couldn't be refreshed and the last result is shown. */
  refreshError: string | null;
}

/** `POST /api/playlists/smart-preview`. */
export interface SmartPlaylistPreview {
  trackCount: number;
  totalDuration: number;
  /** The first 20 tracks. */
  tracks: PlaylistTrack[];
  missingLibraryIds: string[];
}

/** Playlist Track is part of this module's public API. */
export interface PlaylistTrack extends Track {
  position: number;
  playlist_track_id: ClientEntityId | null;
  progress_seconds?: number;
  /** The album's own owning artist — distinct from `artist` (this track's
   * performer) for a compilation, where the album is "Various Artists" but
   * each track has its own real artist. */
  album_artist_id?: ClientEntityId | null;
  album_artist_name?: string | null;
}

/** Boogie Mix Transition is part of this module's public API. */
export interface BoogieMixTransition {
  step_index: number;
  from_track_id: ClientEntityId;
  to_track_id: ClientEntityId;
  crossfade_sec: number;
  from_outro_start_sec: number | null;
  to_intro_start_sec: number | null;
  phrase_aware: number;
  reason: string | null;
}

/** Boogie Mix Log is part of this module's public API. */
export interface BoogieMixLog {
  level: 'info' | 'warn' | 'error';
  message: string;
  created_at: string;
}

/** Boogie Mix Job is part of this module's public API. */
/** BoogieMix output file format: MP3 320 kbps or 16-bit FLAC. */
export type BoogieMixFormat = 'mp3' | 'flac';

export interface BoogieMixJob {
  id: ClientEntityId;
  /** `null` once the source playlist has been deleted. */
  playlist_id: EntityId | null;
  user_id: EntityId;
  requested_name?: string | null;
  status: 'pending' | 'analyzing' | 'planning' | 'rendering' | 'done' | 'failed' | 'canceled';
  progress_percent: number;
  current_step: string;
  last_message: string | null;
  cancel_requested: number;
  default_crossfade_sec: number;
  output_id: ClientEntityId | null;
  mix_style?: 'chill_blend' | 'club_blend' | 'long_build' | 'safe_mix';
  mix_quality?: 'standard' | 'high_quality';
  /** File format of the finished mix (older jobs: absent, MP3). */
  output_format?: BoogieMixFormat;
  order_mode?: 'style' | 'playlist';
  used_deep_analysis?: boolean | number;
  deep_analysis_status?: string | null;
  deep_analysis_ready_count?: number;
  deep_analysis_total_count?: number;
  deep_analysis_missing_reason?: string | null;
  started_at: string | null;
  finished_at: string | null;
  created_at: string;
  updated_at: string;
  transitions: BoogieMixTransition[];
  logs: BoogieMixLog[];
  mix_strategy?: string | null;
  planner_provider?: string | null;
  plan_summary?: {
    style: string | null;
    energyCurvePhases: string[];
    orderedTrackIds: ClientEntityId[];
    anthemTrackId: ClientEntityId | null;
  } | null;
}

/** Boogie Mix Output is part of this module's public API. */
export interface BoogieMixOutput {
  id: ClientEntityId;
  job_id: ClientEntityId;
  /** `null` once the source playlist has been deleted (mix survives it). */
  playlist_id: EntityId | null;
  file_name: string;
  /** User-facing, editable mix name. */
  name: string;
  /** Live playlist name when `playlist_id` is set, else a durable snapshot. */
  playlist_name: string | null;
  /** JSON array (up to 4) of album ids for the 2x2 collage cover, or null. */
  cover_album_ids: string | null;
  duration_sec: number | null;
  file_size_bytes: number | null;
  format: string;
  created_at: string;
}

/** One track's position/trim/crossfade + snapshot within a rendered mix —
 * mirrors the server's `MixOutputTrackRow`
 * (wip/boogiemix-story-timeline-plan.md §4.1). */
export interface MixOutputTrackRow {
  stepIndex: number;
  /** `null` — a live pointer with no FK — means the track is no longer in
   * the library; `title`/`artistName`/etc. are still the snapshot taken at
   * render time. */
  trackId: ClientEntityId | null;
  albumId: ClientEntityId | null;
  title: string;
  artistName: string;
  albumName: string;
  trackDurationSec: number;
  bpm: number | null;
  keyEstimate: string | null;
  outputStartSec: number;
  outputEndSec: number;
  sourceTrimStartSec: number;
  sourceTrimEndSec: number;
  crossfadeInSec: number;
  crossfadeOutSec: number;
  transitionOutKind: string | null;
  transitionOutConfidence: number | null;
  transitionOutPhraseAligned: boolean;
  transitionOutReason: string | null;
  /** Downsampled snapshots (~120 points), `null` when unavailable at
   * render time — the timeline falls back to a flat fill for that track. */
  waveformPeaksJson: string | null;
  energyCurveJson: string | null;
  sectionMarkersJson: string | null;
}

/** `GET /api/boogiemix/outputs/{id}/timeline` response
 * (wip/boogiemix-story-timeline-plan.md §4.3). */
export interface MixTimelineResponse {
  outputId: ClientEntityId;
  available: boolean;
  tier: 'full' | 'reconstructed' | 'unavailable';
  durationSec: number;
  tracks: MixOutputTrackRow[];
}

/** Boogie Mix Deep Analysis Status is part of this module's public API. */
export interface BoogieMixDeepAnalysisStatus {
  enabled: boolean;
  runtime: {
    pythonAvailable: boolean;
    ffmpegAvailable: boolean;
    demucsCallable: boolean;
    torchAvailable: boolean;
    gpuAvailable: boolean;
    enabled: boolean;
    details: string[];
    missingCapabilities: string[];
    summary: string;
    python: BoogieMixRuntimeComponentStatus;
    ffmpeg: BoogieMixRuntimeComponentStatus;
    demucs: BoogieMixRuntimeComponentStatus;
    torch: BoogieMixRuntimeComponentStatus;
    gpu: BoogieMixRuntimeComponentStatus;
  } | null;
  queue: {
    pending: number;
    running: number;
    failed: number;
    skipped: number;
    done: number;
  };
  cache: {
    analyzedTracks: number;
    estimatedBytes: number;
    oldestCreatedAt: string | null;
    newestCreatedAt: string | null;
  };
  controls?: {
    backgroundMode: 'off' | 'playlists_only' | 'favorites_and_playlists' | 'all_music';
    pauseBackground: boolean;
  };
  /** Why recent tracks got no beat grid, while that lasts. */
  beatGrid?: BeatGridWarning | null;
  /** Tracks the background mode still has to analyse, queued ones included (asked with `remaining`; null when
   *  the mode is off). The server reuses a count for up to a minute. */
  backgroundRemaining?: number | null;
}

/** Beat tracking problem the latest analyses hit, and how many tracks in a row. */
export interface BeatGridWarning {
  problem: 'ffmpeg_missing' | 'madmom_missing' | 'failed' | 'timeout' | (string & {});
  tracks: number;
}

/** Where an in-app deep-analysis setup run stands (`GET /api/boogiemix/deep-analysis/setup`). */
export type BoogieMixSetupState = 'idle' | 'running' | 'succeeded' | 'failed' | 'cancelled';

/** In-app deep-analysis setup (Windows; Linux reports `supported: false`). */
export interface BoogieMixSetupSnapshot {
  supported: boolean;
  state: BoogieMixSetupState;
  /** What the current or last run sets up: the whole environment, or only the Deep Analysis 2.0 sound model. */
  kind: 'full' | 'sound_model' | null;
  step: { index: number; total: number; key: string } | null;
  /** How far the current step is (0–100), when the step reports it. */
  stepPercent: number | null;
  startedAtMs: number | null;
  finishedAtMs: number | null;
  /** Reason key, e.g. `exit_code`, `verify_failed`; the client owns the wording. */
  error: string | null;
  exitCode: number | null;
  lines: string[];
  /** Whether the environment set up from Settings is there. */
  installed: boolean;
  freeBytes: number | null;
  requiredBytes: number;
  /** Whether the Deep Analysis 2.0 sound model is downloaded. */
  soundModel: 'ready' | 'missing';
  soundModelRequiredBytes: number;
}

/** A "Sounds Like This" entry: the track and how close its sound profile is (cosine, −1..1). */
export type SoundsLikeTrack = Track & { similarity: number };

/** `GET /tracks/{id}/sounds-like`. */
export interface SoundsLikeResult {
  seed: Track;
  tracks: SoundsLikeTrack[];
}

/** A stop on a sound journey: how alike it sounds to the start and to the end (library percentiles, 0–1). */
export type SoundJourneyTrack = Track & { to_start: number; to_end: number };

/** `GET /tracks/{id}/journey?to=`: the start first and the end last. */
export interface SoundJourneyResult {
  tracks: SoundJourneyTrack[];
}

/** `GET /playlists/{id}/suggestions`: tracks that sound like the playlist's last additions, best first. */
export interface PlaylistSuggestionsResult {
  tracks: SoundsLikeTrack[];
}

/** `GET /playlists/{id}/smooth-order`: every track of the playlist once, in an order where each leads into the next. */
export interface SmoothOrderResult {
  trackIds: ClientEntityId[];
  /** Tracks with a sound profile; the others come last. */
  profiled: number;
  total: number;
}

/** `GET /tracks/{id}/sound-radio`: `tracks` starts with the seed. */
export interface SoundRadioResult {
  seed: Track;
  tracks: Track[];
}

/** `GET /boogiemix/sound-profiles/status`: Deep Analysis 2.0 sound profiles. */
export interface SoundProfilesStatus {
  modelReady: boolean;
  profiled: number;
  /** Tracks that need a profile (copies share their preferred track's). */
  total: number;
  /** A batch is being profiled now. */
  running: boolean;
  /** Files given up on since the server started. */
  failed: number;
  paused: boolean;
  /** Why the lane is waiting, when it is. */
  hold: 'disabled' | 'paused' | 'no_model' | 'setup' | 'scan' | 'mix_render' | 'deep_analysis' | null;
}

/** Per-playlist deep analysis progress returned by the progress endpoint. */
export interface PlaylistDeepAnalysisProgress {
  total: number;
  pending: number;
  running: number;
  done: number;
  failed: number;
  skipped: number;
  notQueued: number;
  /** Tracks with any saved deep-analysis cache row. */
  analyzedCached?: number;
  /** Tracks with real (non-synthetic) Demucs analysis stored. */
  analyzedReal: number;
  /** Tracks with saved synthetic fallback rows. */
  analyzedFallback?: number;
}

/** Boogie Mix Runtime Component Status is part of this module's public API. */
export interface BoogieMixRuntimeComponentStatus {
  available: boolean;
  version: string | null;
  detail: string | null;
}

// ─── Crossfade ─────────────────────────────────────────────────────────────

/** Crossfade Mode is part of this module's public API. */
export type CrossfadeMode = 'off' | 'zerogap' | 'crossfade';

/** Crossfade Config is part of this module's public API. */
export interface CrossfadeConfig {
  mode: CrossfadeMode;
  duration: number;
  source: 'global' | 'override';
  /** Line up the beats of songs that crossfade, where possible. */
  beatMatch?: boolean;
}

/** Where two songs meet on the beat, or why they can't. */
export type BlendAnswer =
  | ({ matched: true; reason?: undefined } & BlendPlan)
  | { matched: false; reason: string };

/** Crossfade Override is part of this module's public API. */
export interface CrossfadeOverride {
  id: ClientEntityId;
  entity_type: 'album' | 'playlist';
  entity_id: ClientEntityId;
  mode: CrossfadeMode;
  duration: number;
}

/** Track Waveform is part of this module's public API. */
export interface TrackWaveform {
  trackId: ClientEntityId;
  sampleCount: number;
  durationSeconds: number | null;
  points: number[];
  updatedAt: string;
}

/** Track Waveform Lookup Response is part of this module's public API. */
export type TrackWaveformLookupResponse =
  | { status: 'ready'; waveform: TrackWaveform }
  | { status: 'missing' | 'generating' }
  | { status: 'error'; error: string };

/** Waveform Map Run Result is part of this module's public API. */
export interface WaveformMapRunResult {
  started: boolean;
  inProgress: boolean;
  reason: string;
  startedAt: string;
  finishedAt: string;
  batchSize: number;
  totalMissing: number;
  processed: number;
  generated: number;
  skipped: number;
  errors: number;
}

/** Waveform Mapping Status is part of this module's public API. */
export interface WaveformMappingStatus {
  enabled: boolean;
  generateOnMissing: boolean;
  frequencyHours: number;
  batchSize: number;
  lastRun: string | null;
  nextRun: string | null;
  inProgress: boolean;
  totalTracks: number;
  mappedTracks: number;
  missingTracks: number;
  activeRun: {
    reason: string;
    startedAt: string;
    totalMissing: number;
    processed: number;
    generated: number;
    skipped: number;
    errors: number;
  } | null;
}

/** Bpm Analysis Status is part of this module's public API. */
export interface BpmAnalysisStatus {
  enabled: boolean;
  backgroundEnabled: boolean;
  frequencyHours: number;
  lastRun: string | null;
  nextRun: string | null;
  spotifyFallbackEnabled: boolean;
  totalTracks: number;
  analyzedTracks: number;
  missingTracks: number;
  inProgress: boolean;
  activeRun: {
    processed: number;
    analyzed: number;
    skipped: number;
    errors: number;
  } | null;
}

/** Bpm Batch Result is part of this module's public API. */
export interface BpmBatchResult {
  processed: number;
  analyzed: number;
  skipped: number;
  errors: number;
}

/** Queue Source Type is part of this module's public API. */
export type QueueSourceType = 'album' | 'playlist' | 'library' | 'search' | 'single' | 'radio' | 'favourites' | 'station';

/** Queue Source is part of this module's public API. */
export interface QueueSource {
  type: QueueSourceType;
  id: ClientEntityId;
  rememberProgress?: boolean;
}

// ─── About and top songs ───────────────────────────────────────────────────

export type AboutSource = 'wikipedia' | 'theaudiodb';

/** `GET /api/artists/{id}/about`, `/api/albums/{id}/about`: a bio or description and the artist's stats. */
export interface About {
  /** `null`: no source had a text. */
  source: AboutSource | null;
  summary: string;
  full: string | null;
  url: string | null;
  /** ListenBrainz counts (artists only). */
  stats: { listens: number; listeners: number } | null;
}

/** `GET /api/artists/{id}/top-songs`: ListenBrainz listen counts, else Deezer's order. */
export interface ArtistTopSongs {
  source: 'listenbrainz' | 'deezer' | null;
  tracks: { name: string; listens: number | null; url: string | null }[];
}

// ─── Auth / Users ──────────────────────────────────────────────────────────

/** Auth User is part of this module's public API. */
export interface AuthUser {
  id: EntityId;
  username: string;
  role: 'admin' | 'user';
  canManageLibraries: boolean;
  canEditMetadata: boolean;
}

/** Login User is part of this module's public API. */
export interface LoginUser {
  id: EntityId;
  username: string;
}

/** Admin User is part of this module's public API. */
export interface AdminUser {
  id: EntityId;
  username: string;
  role: 'admin' | 'user';
  hasPin: boolean;
  /** A Subsonic password for third-party apps is set. */
  hasSubsonicPassword?: boolean;
  hasSubsonicApiKey?: boolean;
  canManageLibraries: boolean;
  canEditMetadata: boolean;
  created_at: string;
}

/** Provider Usage Row is part of this module's public API. */
export interface ProviderUsageRow {
  provider: string;
  entity_type: string;
  usage_type: string;
  count: number;
  last_used_at: string;
}

/** Provider Usage Provider Summary is part of this module's public API. */
export interface ProviderUsageProviderSummary {
  provider: string;
  total_count: number;
  last_used_at: string | null;
  usage_breakdown: Record<string, number>;
}

/** Provider Usage Snapshot is part of this module's public API. */
export interface ProviderUsageSnapshot {
  fetched_at: string;
  providers: ProviderUsageProviderSummary[];
  rows: ProviderUsageRow[];
}

/** One local day of listening (`GET /api/user/listening`). */
export interface ListeningDay {
  /** Local calendar day, `YYYY-MM-DD`. */
  day: string;
  plays: number;
  seconds: number;
}

/** Every day the user listened, plus the top artist from the requested day on. */
export interface UserListening {
  days: ListeningDay[];
  top_artist: { id: ClientEntityId; name: string; plays: number } | null;
}

/** History Entry is part of this module's public API. */
export interface HistoryEntry {
  id: ClientEntityId;
  track_id: ClientEntityId;
  played_at: string;
  title: string | null;
  artist: string | null;
  album: string | null;
}

// ─── Sonic Fingerprint ─────────────────────────────────────────────────────

/** A detected structural section within a track (intro, verse, chorus, etc.). */
export interface TrackSection {
  kind: string;
  start: number;
  end: number;
  confidence: number;
  vocalDensity: number;
  drumDensity: number;
  energy: number;
}

/** A time window of stem activity (vocals, drums, or bass). */
export interface StemWindow {
  start: number;
  end: number;
  strength: number;
  average: number;
}

/** A time window suitable for DJ transitions. */
export interface TransitionWindow {
  role: string;
  start: number;
  end: number;
  score: number;
  vocalRisk: number;
  drumContinuity: number;
  bassRisk: number;
  energy: number;
  recommendedMinCrossfade?: number;
  recommendedMaxCrossfade?: number;
  recommended?: boolean;
}

/** Refined intro/outro boundary timestamps. */
export interface IntroOutroRefined {
  introEnd: number | null;
  outroStart: number | null;
}

/** Full Sonic Fingerprint payload returned by GET /api/tracks/:id/sonic-fingerprint. */
export interface SonicFingerprint {
  trackId: string;
  bpmDetected: number | null;
  energyScoreRefined: number;
  confidence: number;
  sourceDurationSec: number | null;
  demucsModel: string;
  usedGpu: boolean;
  analysisSchemaVersion: number;
  sectionJson: TrackSection[];
  vocalWindowsJson: StemWindow[];
  drumWindowsJson: StemWindow[];
  bassWindowsJson: StemWindow[];
  transitionWindowsJson: TransitionWindow[];
  introOutroRefinedJson: IntroOutroRefined;
  phraseBoundariesJson: number[];
}

/** Metadata Search Result is part of this module's public API. */
/** A metadata data kind whose sources an admin can order (ADR-0016). */
export type ProviderOrderKindKey = 'albumCovers' | 'albumDetails' | 'artistPhotos';

/** One provider in a kind's order, and whether it can be asked now. */
export interface ProviderOrderProvider {
  id: string;
  name: string;
  needsKey: boolean;
  /** `needs_key`: Discogs/Spotify not set up; `keyless_off`: the free sources switch is off. */
  status: 'ready' | 'needs_key' | 'keyless_off';
}

export interface ProviderOrderKind {
  key: ProviderOrderKindKey;
  /** In the current order (custom, or the built-in one in automatic mode). */
  providers: ProviderOrderProvider[];
  /** The built-in order (provider ids). */
  defaultOrder: string[];
}

/** `GET /api/integrations/provider-order`. */
export interface ProviderOrderStatus {
  mode: 'auto' | 'custom';
  kinds: ProviderOrderKind[];
}

export interface MetadataSearchResult {
  provider: 'musicbrainz' | 'discogs' | 'spotify' | 'deezer';
  type: 'artist' | 'album';
  title: string;
  artist?: string;
  year?: number | string;
  genre?: string;
  tags?: string[];
  image?: string;
  url?: string;
  releaseType?: 'album' | 'single' | 'ep' | 'compilation';
  /** Tells namesakes apart, e.g. "90s US grunge band · United States". */
  disambiguation?: string;
  /** The provider's own id (MusicBrainz release group, Discogs release, Spotify album); applying an
   *  album result sends it back so the server caches that result's cover. */
  providerId?: string;
}

/** One metadata-search provider that failed instead of contributing results
 * (rate limit or otherwise) — surfaced so the popup can tell that apart
 * from a genuine "no matches". */
export interface ProviderSearchWarning {
  provider: string;
  reason: 'rate_limited' | 'unavailable';
}

// ── Backups (F03) ───────────────────────────────────────────────────────────

export type BackupReason = 'scheduled' | 'manual' | 'pre-migration' | 'pre-restore';
export type BackupSchedule = 'off' | 'daily' | 'weekly';

export interface BackupSettings {
  schedule: BackupSchedule;
  /** 0 = Sunday … 6 = Saturday. */
  day: number;
  /** Local HH:MM. */
  time: string;
  keep: number;
  /** Empty = the data folder's `backups` folder. */
  path: string;
  includeAllArtwork: boolean;
  includeMixes: boolean;
}

export interface BackupSummary {
  name: string;
  path: string;
  /** UTC RFC 3339. */
  createdAt: string;
  reason: BackupReason;
  appVersion: string;
  sizeBytes: number;
  counts: { tracks: number; albums: number; playlists: number; users: number };
  keyIncluded: boolean;
  artworkCount: number;
  mixCount: number;
  libraryRoots: string[];
  /** Library roots that don't exist on this server. */
  missingRoots: string[];
}

export interface BackupFailure {
  at: string;
  message: string;
}

export interface BackupsOverview {
  folder: string;
  settings: BackupSettings;
  running: { kind: 'backup' | 'restore'; step: string } | null;
  lastFailure: BackupFailure | null;
  /** Local `YYYY-MM-DDTHH:MM`. */
  nextRun: string | null;
  stale: boolean;
  backups: BackupSummary[];
}

export interface BackupHealth {
  state: 'ok' | 'failed' | 'stale' | 'off';
  schedule: BackupSchedule;
  lastBackupAt: string | null;
  lastFailure: BackupFailure | null;
}

/** The newest BoogieBox release the server's daily GitHub check found. */
export interface LatestRelease {
  version: string;
  /** GitHub release page (What's New notes). */
  url: string;
  publishedAt: string | null;
}

/** `GET /api/admin/updates`. */
export interface UpdateStatus {
  enabled: boolean;
  currentVersion: string;
  latest: LatestRelease | null;
  updateAvailable: boolean;
  /** Unix seconds of the last check attempt. */
  checkedAt: number | null;
  /** The release an admin skipped; the sidebar notice stays hidden until a newer one. */
  skippedVersion?: string | null;
}

export interface PathRemap {
  from: string;
  to: string;
}

// ── Playlist import (M3U/M3U8) ───────────────────────────────────────────────

export type PlaylistImportStatus = 'matched' | 'ambiguous' | 'unmatched' | 'remote' | 'duplicate';

export interface PlaylistImportCandidate {
  trackId: string;
  title: string;
  artist: string | null;
  album: string | null;
  year: number | null;
  duration: number | null;
}

export interface PlaylistImportEntry {
  line: number;
  raw: string;
  status: PlaylistImportStatus;
  trackId?: string;
  /** "Artist – Title" from #EXTINF, else the file name. */
  label: string;
  candidates?: PlaylistImportCandidate[];
  /** The candidate closest in duration, when the file gives one. */
  suggestedTrackId?: string;
}

/** A folder swap; `gain` is how many more lines it finds. */
export interface PlaylistImportRemap extends PathRemap {
  gain: number;
}

export interface PlaylistImportPreview {
  entries: PlaylistImportEntry[];
  totals: Record<PlaylistImportStatus, number>;
  suggestedRemaps: PlaylistImportRemap[];
  appliedRemaps: PlaylistImportRemap[];
}

export interface RestoreResult {
  ok: boolean;
  savedTo?: string;
  pending?: boolean;
  error?: string;
}

// ─── Admin Logs view ─────────────────────────────────────────────────────────

export type LogLevel = 'trace' | 'debug' | 'info' | 'warn' | 'error';
export type LogSourceId = 'server' | 'scan' | 'deep';

export interface LogFileInfo {
  key: string;
  name: string;
  size: number;
  modifiedMs: number | null;
  /** The file being written now. */
  current: boolean;
}

export interface LogSource {
  id: LogSourceId;
  /** Debug logs: whether their toggle is on. */
  enabled: boolean;
  /** Newest first. */
  files: LogFileInfo[];
}

export interface LogList {
  folder: string | null;
  sources: LogSource[];
}

export interface LogLine {
  offset: number;
  ts?: string;
  level?: LogLevel;
  target?: string;
  /** Secrets masked by the server. */
  text: string;
}

export interface LogLinesPage {
  lines: LogLine[];
  /** The next older page's `before`. */
  start: number;
  /** Where following starts. */
  end: number;
  size: number;
  more: boolean;
  /** Reading stopped at the server's limit before a full page was found. */
  truncated: boolean;
}

/** Library-wide loudness data progress (admin). */
export interface LoudnessStatus {
  tagged: number;
  measured: number;
  remaining: number;
  failed: number;
  enabled: boolean;
  running: boolean;
}
