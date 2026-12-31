//! Defines SQLite data access and schema helpers for Boogiemix.

use crate::music::{coerce_entity_id, EntityId};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::{NoContext, Timestamp, Uuid};

fn new_id() -> String {
    Uuid::new_v7(Timestamp::now(NoContext)).to_string()
}

pub use crate::jobs::JobError;

// ── Types ────────────────────────────────────────────────────────────────────

/// Public Mix Track Input data shape used by BoogieBox.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MixTrackInput {
    /// Documents the Track Id public API surface.
    pub track_id: EntityId,
    /// Documents the File Path public API surface.
    pub file_path: String,
    /// Documents the Title public API surface.
    pub title: Option<String>,
    /// Documents the Artist public API surface.
    pub artist: Option<String>,
    /// Documents the Duration public API surface.
    pub duration: Option<f64>,
    /// Documents the Bpm public API surface.
    pub bpm: Option<f64>,
    /// Documents the Bpm Detected public API surface.
    pub bpm_detected: Option<f64>,
    /// Documents the File Size public API surface.
    pub file_size: Option<i64>,
    /// Documents the Scanned At public API surface.
    pub scanned_at: Option<String>,
    /// Documents the Position public API surface.
    pub position: i64,
}

/// Public Track Mix Analysis data shape used by BoogieBox.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackMixAnalysis {
    /// Documents the Track Id public API surface.
    pub track_id: EntityId,
    /// Documents the Duration Sec public API surface.
    pub duration_sec: f64,
    /// Documents the Bpm Estimate public API surface.
    pub bpm_estimate: Option<f64>,
    /// Documents the Loudness Lufs public API surface.
    pub loudness_lufs: Option<f64>,
    /// Documents the Key Estimate public API surface.
    pub key_estimate: Option<String>,
    /// Documents the Beat Grid Sec public API surface.
    pub beat_grid_sec: Option<f64>,
    /// Documents the Phrase Bars public API surface.
    pub phrase_bars: Option<i64>,
    /// Documents the Intro Start Sec public API surface.
    pub intro_start_sec: f64,
    /// Documents the Intro End Sec public API surface.
    pub intro_end_sec: f64,
    /// Documents the Outro Start Sec public API surface.
    pub outro_start_sec: f64,
    /// Documents the Outro End Sec public API surface.
    pub outro_end_sec: f64,
    /// Documents the Low Energy Start Sec public API surface.
    pub low_energy_start_sec: Option<f64>,
    /// Documents the Low Energy End Sec public API surface.
    pub low_energy_end_sec: Option<f64>,
    /// Documents the High Energy Start Sec public API surface.
    pub high_energy_start_sec: Option<f64>,
    /// Documents the High Energy End Sec public API surface.
    pub high_energy_end_sec: Option<f64>,
    /// Documents the Confidence public API surface.
    pub confidence: f64,
}

/// Public Mix Job Row data shape used by BoogieBox.
#[derive(Debug, Clone, Serialize)]
pub struct MixJobRow {
    /// Documents the Id public API surface.
    pub id: EntityId,
    /// Documents the Playlist Id public API surface. `None` once the source
    /// playlist has been deleted (`ON DELETE SET NULL`).
    pub playlist_id: Option<EntityId>,
    /// Documents the User Id public API surface.
    pub user_id: EntityId,
    /// Documents the Status public API surface.
    pub status: String,
    /// Documents the Progress Percent public API surface.
    pub progress_percent: i64,
    /// Documents the Current Step public API surface.
    pub current_step: String,
    /// Documents the Last Message public API surface.
    pub last_message: Option<String>,
    /// Documents the Default Crossfade Sec public API surface.
    pub default_crossfade_sec: i64,
    /// Documents the Mix Style public API surface.
    pub mix_style: String,
    /// Documents the Mix Quality public API surface.
    pub mix_quality: String,
    /// `mp3` or `flac`.
    pub output_format: String,
    /// Documents the Order Mode public API surface.
    pub order_mode: String,
    /// Documents the Mix Strategy public API surface.
    pub mix_strategy: Option<String>,
    /// Documents the Planner Provider public API surface.
    pub planner_provider: Option<String>,
    /// Documents the Used Deep Analysis public API surface.
    pub used_deep_analysis: bool,
    /// Documents the Deep Analysis Status public API surface.
    pub deep_analysis_status: Option<String>,
    /// Documents the Cancel Requested public API surface.
    pub cancel_requested: bool,
    /// Documents the Output Id public API surface.
    pub output_id: Option<EntityId>,
    /// User-supplied mix name from the start popup; `None`/empty falls back
    /// to a server-computed default at output-creation time.
    pub requested_name: Option<String>,
    /// Documents the Started At public API surface.
    pub started_at: Option<String>,
    /// Documents the Finished At public API surface.
    pub finished_at: Option<String>,
    /// Documents the Created At public API surface.
    pub created_at: Option<String>,
    /// Documents the Updated At public API surface.
    pub updated_at: Option<String>,
}

/// Public Mix Output Row data shape used by BoogieBox.
#[derive(Debug, Clone, Serialize)]
pub struct MixOutputRow {
    /// Documents the Id public API surface.
    pub id: EntityId,
    /// Documents the Job Id public API surface.
    pub job_id: EntityId,
    /// Documents the Playlist Id public API surface. `None` once the source
    /// playlist has been deleted (`ON DELETE SET NULL`) — the client uses
    /// this to decide whether `playlist_name` is a clickable live link or
    /// plain snapshot text.
    pub playlist_id: Option<EntityId>,
    /// Documents the File Name public API surface.
    pub file_name: String,
    /// User-facing mix name, editable after creation.
    pub name: String,
    /// Resolved playlist label: a live join when `playlist_id` is still
    /// set, otherwise the `source_playlist_name` snapshot.
    pub playlist_name: Option<String>,
    /// JSON array (up to 4) of album ids used to render the 2x2 collage
    /// cover, snapshotted at mix-creation time. `None` for pre-existing rows.
    pub cover_album_ids: Option<String>,
    /// Documents the Duration Sec public API surface.
    pub duration_sec: f64,
    /// Documents the File Size Bytes public API surface.
    pub file_size_bytes: i64,
    /// Documents the Format public API surface.
    pub format: String,
    /// Documents the Created At public API surface.
    pub created_at: Option<String>,
}

/// Public Mix Transition Row data shape used by BoogieBox.
#[derive(Debug, Clone, Serialize)]
pub struct MixTransitionRow {
    /// Documents the Step Index public API surface.
    pub step_index: i64,
    /// Documents the From Track Id public API surface.
    pub from_track_id: EntityId,
    /// Documents the To Track Id public API surface.
    pub to_track_id: EntityId,
    /// Documents the Crossfade Sec public API surface.
    pub crossfade_sec: f64,
    /// Documents the From Outro Start Sec public API surface.
    pub from_outro_start_sec: f64,
    /// Documents the To Intro Start Sec public API surface.
    pub to_intro_start_sec: f64,
    /// Documents the Phrase Aware public API surface.
    pub phrase_aware: bool,
    /// Documents the Reason public API surface.
    pub reason: String,
}

/// Public Mix Job Log Row data shape used by BoogieBox.
#[derive(Debug, Clone, Serialize)]
pub struct MixJobLogRow {
    /// Documents the Level public API surface.
    pub level: String,
    /// Documents the Message public API surface.
    pub message: String,
    /// Documents the Created At public API surface.
    pub created_at: Option<String>,
}

/// Public Deep Analysis Row data shape used by BoogieBox.
#[derive(Debug, Clone, Serialize)]
pub struct DeepAnalysisRow {
    /// Documents the Track Id public API surface.
    pub track_id: EntityId,
    /// Documents the Analysis Version public API surface.
    pub analysis_version: i64,
    /// Documents the Analysis Schema Version public API surface.
    pub analysis_schema_version: i64,
    /// Documents the Demucs Model public API surface.
    pub demucs_model: String,
    /// Documents the Used Gpu public API surface.
    pub used_gpu: bool,
    /// Documents the Stem Feature Json public API surface.
    pub stem_feature_json: String,
    /// Documents the Vocal Windows Json public API surface.
    pub vocal_windows_json: String,
    /// Documents the Drum Windows Json public API surface.
    pub drum_windows_json: String,
    /// Documents the Bass Windows Json public API surface.
    pub bass_windows_json: String,
    /// Documents the Section Json public API surface.
    pub section_json: String,
    /// Documents the Phrase Boundaries Json public API surface.
    pub phrase_boundaries_json: String,
    /// Documents the Intro Outro Refined Json public API surface.
    pub intro_outro_refined_json: String,
    /// Documents the Energy Score Refined public API surface.
    pub energy_score_refined: f64,
    /// Documents the Transition Hints Json public API surface.
    pub transition_hints_json: String,
    /// Documents the Transition Windows Json public API surface.
    pub transition_windows_json: String,
    /// Documents the Confidence public API surface.
    pub confidence: f64,
    /// Documents the Feature Size Bytes public API surface.
    pub feature_size_bytes: i64,
    /// Documents the Source Duration Sec public API surface.
    pub source_duration_sec: Option<f64>,
    /// Documents the Last Used At public API surface.
    pub last_used_at: Option<String>,
    /// Documents the Processing Time Ms public API surface.
    pub processing_time_ms: i64,
}

/// Public Deep Analysis Queue Status data shape used by BoogieBox.
#[derive(Debug, Clone, Serialize)]
pub struct DeepAnalysisQueueStatus {
    /// Documents the Pending public API surface.
    pub pending: i64,
    /// Documents the Running public API surface.
    pub running: i64,
    /// Documents the Failed public API surface.
    pub failed: i64,
    /// Documents the Skipped public API surface.
    pub skipped: i64,
    /// Documents the Done public API surface.
    pub done: i64,
}

/// Per-playlist deep analysis progress counts.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDeepAnalysisProgress {
    pub total: i64,
    pub pending: i64,
    pub running: i64,
    pub done: i64,
    pub failed: i64,
    pub skipped: i64,
    pub not_queued: i64,
    /// Tracks with any saved deep-analysis cache row.
    pub analyzed_cached: i64,
    /// Tracks with real (non-synthetic) deep analysis stored.
    pub analyzed_real: i64,
    /// Tracks with saved synthetic fallback rows.
    pub analyzed_fallback: i64,
}

/// Public Deep Analysis Cache Status data shape used by BoogieBox.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeepAnalysisCacheStatus {
    /// Documents the Analyzed Tracks public API surface.
    pub analyzed_tracks: i64,
    /// Documents the Estimated Bytes public API surface.
    pub estimated_bytes: i64,
    /// Documents the Oldest Created At public API surface.
    pub oldest_created_at: Option<String>,
    /// Documents the Newest Created At public API surface.
    pub newest_created_at: Option<String>,
}

/// Public Claimed Deep Analysis Job data shape used by BoogieBox.
#[derive(Debug, Clone)]
pub struct ClaimedDeepAnalysisJob {
    /// Documents the Id public API surface.
    pub id: EntityId,
    /// Documents the Track Id public API surface.
    pub track_id: EntityId,
    /// Documents the File Fingerprint public API surface.
    pub file_fingerprint: String,
    /// Documents the File Path public API surface.
    pub file_path: String,
    /// Documents the Duration public API surface.
    pub duration: Option<f64>,
    /// Track title for logging.
    pub title: Option<String>,
    /// Track artist for logging.
    pub artist: Option<String>,
    /// Queue priority the job was claimed at; used for preemption decisions.
    pub priority: i64,
}

/// Public Stem Window data shape used by BoogieBox.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StemWindow {
    /// Documents the Start public API surface.
    pub start: f64,
    /// Documents the End public API surface.
    pub end: f64,
    /// Documents the Strength public API surface.
    pub strength: f64,
    /// Documents the Average public API surface.
    pub average: f64,
}

/// Public Track Section data shape used by BoogieBox.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrackSection {
    /// Documents the Kind public API surface.
    pub kind: String,
    /// Documents the Start public API surface.
    pub start: f64,
    /// Documents the End public API surface.
    pub end: f64,
    /// Documents the Confidence public API surface.
    pub confidence: f64,
    /// Documents the Vocal Density public API surface.
    pub vocal_density: f64,
    /// Documents the Drum Density public API surface.
    pub drum_density: f64,
    /// Documents the Energy public API surface.
    pub energy: f64,
}

/// Public Transition Window data shape used by BoogieBox.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TransitionWindow {
    /// Documents the Role public API surface.
    pub role: String,
    /// Documents the Start public API surface.
    pub start: f64,
    /// Documents the End public API surface.
    pub end: f64,
    /// Documents the Score public API surface.
    pub score: f64,
    /// Documents the Vocal Risk public API surface.
    pub vocal_risk: f64,
    /// Documents the Drum Continuity public API surface.
    pub drum_continuity: f64,
    /// Documents the Bass Risk public API surface.
    pub bass_risk: f64,
    /// Documents the Energy public API surface.
    pub energy: f64,
    /// Documents the Recommended Min Crossfade public API surface.
    pub recommended_min_crossfade: f64,
    /// Documents the Recommended Max Crossfade public API surface.
    pub recommended_max_crossfade: f64,
    /// Mean vocals RMS over the first 4s of the window (Phase 1).
    pub vocals_rms: Option<f64>,
    /// Mean drums RMS over the first 4s of the window (Phase 1).
    pub drums_rms: Option<f64>,
    /// Mean bass RMS over the first 4s of the window (Phase 1).
    pub bass_rms: Option<f64>,
    /// Mean other-stem RMS over the first 4s of the window (Phase 1).
    pub other_rms: Option<f64>,
}

/// Public Stem Summary data shape used by BoogieBox.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StemSummary {
    /// Documents the Vocal Density public API surface.
    pub vocal_density: f64,
    /// Documents the Drum Density public API surface.
    pub drum_density: f64,
    /// Documents the Bass Density public API surface.
    pub bass_density: f64,
    /// Documents the Other Density public API surface.
    pub other_density: f64,
    /// Documents the Instrumental Ratio public API surface.
    pub instrumental_ratio: f64,
    /// Documents the Has Long Intro public API surface.
    pub has_long_intro: bool,
    /// Documents the Has Long Outro public API surface.
    pub has_long_outro: bool,
}

/// The deep analysis key: madmom's CNN key model, or the Krumhansl-Schmuckler chroma method (see `method`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct KeyNeural {
    /// Musical key name, e.g. "F#".
    pub key: String,
    /// "major" or "minor".
    pub mode: String,
    /// Correlation confidence [0..1].
    pub confidence: f64,
    /// Camelot Wheel code, e.g. "11A".
    pub camelot: Option<String>,
    /// How the key was found (since 0.9.177): `"cnn"` (madmom's CNN key model) or `"ks"` (Krumhansl-Schmuckler, when
    /// madmom can't run); `None` for analyses made before, whose key [`relabel_old_key`] corrects on load.
    pub method: Option<String>,
}

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Deep analyses before 0.9.177 named the key 3 semitones too high: the worker counted chroma bins from A but named
/// keys from C. The fix is a relabelling, so moving the tonic down 3 semitones (3 steps on the Camelot wheel, same
/// letter) gives exactly the key the fixed worker finds for the same audio.
fn relabel_old_key(mut key: KeyNeural) -> KeyNeural {
    if key.method.is_some() {
        return key;
    }
    if let Some(code) = key.camelot.as_deref() {
        let (number, letter) = code.split_at(code.len().saturating_sub(1));
        key.camelot = number
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=12).contains(n))
            .map(|n| format!("{}{letter}", (n + 2) % 12 + 1));
    }
    if let Some(i) = NOTE_NAMES.iter().position(|name| *name == key.key) {
        key.key = NOTE_NAMES[(i + 9) % 12].to_string();
    }
    key
}

/// Vocal-activity-derived mix cue points.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VocalCuePoints {
    /// Suggested intro end (first vocal-free gap end), seconds.
    #[serde(alias = "intro_end_sec")]
    pub intro_end_sec: Option<f64>,
    /// Suggested outro start (last vocal-free gap start), seconds.
    #[serde(alias = "outro_start_sec")]
    pub outro_start_sec: Option<f64>,
    /// Detection confidence [0..1]; use only when >= 0.6.
    pub confidence: f64,
}

/// Neural mel-spectrogram energy/mood embedding (Phase 4).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NeuralEmbedding {
    /// Perceptual energy from mel-spectrogram log-power, normalized to [0,1].
    #[serde(alias = "energy_neural")]
    pub energy_neural: f64,
    /// Onset-regularity danceability proxy, normalized to [0,1].
    pub danceability: f64,
    /// Valence (future model placeholder).
    pub valence: Option<f64>,
    /// 16-dimensional PCA-projected mel embedding.
    #[serde(alias = "embedding_16d")]
    pub embedding_16d: Vec<f64>,
    /// Model identifier for cache invalidation.
    #[serde(alias = "model_version")]
    pub model_version: String,
}

/// Neural beat grid from madmom (Phase 3).
///
/// The worker writes this object with snake_case keys, so every multi-word
/// field needs an explicit `alias`: without them `rename_all = "camelCase"`
/// silently dropped `bpm_neural` and `phrase_boundaries_neural` on every
/// analysed track, which is why phrase-aware transition snapping never fired.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BeatGrid {
    /// Beat timestamps in seconds, capped at 2000 entries.
    pub beats: Vec<f64>,
    /// Median-derived BPM from neural beat tracking.
    #[serde(alias = "bpm_neural")]
    pub bpm_neural: f64,
    /// Bar-one timestamps. Real downbeats when `downbeats_real` is set,
    /// otherwise every 4th beat — an arbitrary bar phase that must not be
    /// trusted for bar-level alignment.
    pub downbeats: Vec<f64>,
    /// 4-bar phrase boundaries, derived from `downbeats`.
    #[serde(alias = "phrase_boundaries_neural")]
    pub phrase_boundaries_neural: Vec<f64>,
    /// True when `downbeats` came from real downbeat tracking rather than
    /// `beats[::4]`. Absent (false) on analyses cached before downbeat
    /// tracking was added.
    #[serde(alias = "downbeats_real")]
    pub downbeats_real: bool,
}

/// Public Deep Track Features data shape used by BoogieBox.
#[derive(Debug, Clone)]
pub struct DeepTrackFeatures {
    /// Documents the Track Id public API surface.
    pub track_id: EntityId,
    /// Documents the Analysis Schema Version public API surface.
    pub analysis_schema_version: i64,
    /// Documents the Confidence public API surface.
    pub confidence: f64,
    /// Documents the Energy Refined public API surface.
    pub energy_refined: f64,
    /// Documents the Used Gpu public API surface.
    pub used_gpu: bool,
    /// Documents the Demucs Model public API surface.
    pub demucs_model: String,
    /// Documents the Vocal Windows public API surface.
    pub vocal_windows: Vec<StemWindow>,
    /// Documents the Drum Windows public API surface.
    pub drum_windows: Vec<StemWindow>,
    /// Documents the Bass Windows public API surface.
    pub bass_windows: Vec<StemWindow>,
    /// Documents the Sections public API surface.
    pub sections: Vec<TrackSection>,
    /// Documents the Phrase Boundaries public API surface.
    pub phrase_boundaries: Vec<f64>,
    /// Documents the Transition Windows public API surface.
    pub transition_windows: Vec<TransitionWindow>,
    /// Documents the Bpm Refined public API surface.
    pub bpm_refined: Option<f64>,
    /// Documents the Summary public API surface.
    pub summary: StemSummary,
    /// Neural key detection result (Phase 5).
    pub key_neural: Option<KeyNeural>,
    /// Vocal-activity cue points for intro/outro (Phase 2).
    pub cue_points: Option<VocalCuePoints>,
    /// Neural beat grid from madmom (Phase 3).
    pub beat_grid: Option<BeatGrid>,
    /// Neural mel energy/mood embedding (Phase 4).
    pub neural_embedding: Option<NeuralEmbedding>,
}

const DEEP_ANALYSIS_VERSION: i64 = 1;
/// Documents the MAX DEEP ANALYSIS FEATURE BYTES public API surface.
pub const MAX_DEEP_ANALYSIS_FEATURE_BYTES: usize = 64 * 1024;
/// Documents the DEEP ANALYSIS PRIORITY BACKGROUND public API surface.
pub const DEEP_ANALYSIS_PRIORITY_BACKGROUND: i64 = 10;
/// Documents the DEEP ANALYSIS PRIORITY MANUAL public API surface.
pub const DEEP_ANALYSIS_PRIORITY_MANUAL: i64 = 70;
/// Documents the DEEP ANALYSIS PRIORITY PLAYLIST MIX public API surface.
pub const DEEP_ANALYSIS_PRIORITY_PLAYLIST_MIX: i64 = 90;
/// Failures after which the background sweep stops re-queueing a track until
/// its file changes. Manual and forced runs still retry it.
pub const DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS: i64 = 3;

// ── Mix Job CRUD ──────────────────────────────────────────────────────────────

/// Documents the Enqueue Mix Job public API surface.
#[allow(clippy::too_many_arguments)]
pub fn enqueue_mix_job(
    conn: &Connection,
    playlist_id: &EntityId,
    user_id: &EntityId,
    crossfade_sec: i64,
    mix_style: &str,
    mix_quality: &str,
    output_format: &str,
    order_mode: &str,
    requested_name: Option<&str>,
) -> Result<EntityId, JobError> {
    let kind = conn
        .query_row(
            "SELECT kind FROM playlists WHERE id=?1 AND user_id=?2",
            params![playlist_id, user_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let Some(kind) = kind else {
        return Err(JobError::LibraryNotFound); // reuse for "playlist not found"
    };
    if kind == "smart" {
        return enqueue_smart_mix_job(
            conn,
            playlist_id,
            user_id,
            crossfade_sec,
            mix_style,
            mix_quality,
            output_format,
            order_mode,
            requested_name,
        );
    }
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id=?1",
        params![playlist_id],
        |r| r.get(0),
    )?;
    if count < 2 {
        return Err(JobError::EmptyFolders); // reuse for "needs at least 2 tracks"
    }
    insert_mix_job(
        conn,
        playlist_id,
        user_id,
        crossfade_sec,
        mix_style,
        mix_quality,
        output_format,
        order_mode,
        requested_name,
    )
}

/// A smart playlist's mix works from the tracks picked when it was requested: they are evaluated and copied
/// into `mix_job_tracks` with the job, so a later refresh (or a removed track) cannot change it.
#[allow(clippy::too_many_arguments)]
fn enqueue_smart_mix_job(
    conn: &Connection,
    playlist_id: &EntityId,
    user_id: &EntityId,
    crossfade_sec: i64,
    mix_style: &str,
    mix_quality: &str,
    output_format: &str,
    order_mode: &str,
    requested_name: Option<&str>,
) -> Result<EntityId, JobError> {
    let tx = conn.unchecked_transaction()?;
    let owner = user_id.to_string();
    // Rules that can't be evaluated right now (timed out, stored by a newer build) mix the last result.
    if let Err(crate::smart_playlists::SmartError::Db(e)) =
        crate::smart_playlists::ensure_fresh(conn, playlist_id, &owner, false)
    {
        return Err(JobError::Db(e));
    }
    let tracks = load_playlist_tracks_for_mix(conn, playlist_id)?;
    if tracks.len() < 2 {
        return Err(JobError::EmptyFolders);
    }
    let (definition_revision, membership_revision) = conn.query_row(
        "SELECT edit_revision, membership_revision FROM smart_playlist_definitions WHERE playlist_id=?1",
        params![playlist_id],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
    )?;
    let job_id = insert_mix_job(
        conn,
        playlist_id,
        user_id,
        crossfade_sec,
        mix_style,
        mix_quality,
        output_format,
        order_mode,
        requested_name,
    )?;
    conn.execute(
        "UPDATE mix_jobs SET input_snapshot=1, source_definition_revision=?2,
                source_membership_revision=?3
         WHERE id=?1",
        params![job_id, definition_revision, membership_revision],
    )?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO mix_job_tracks(job_id, position, track_id, file_path, title, artist, duration,
                                    bpm, bpm_detected, file_size, scanned_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?;
    for t in &tracks {
        insert.execute(params![
            job_id,
            t.position,
            t.track_id,
            t.file_path,
            t.title,
            t.artist,
            t.duration,
            t.bpm,
            t.bpm_detected,
            t.file_size,
            t.scanned_at,
        ])?;
    }
    drop(insert);
    tx.commit()?;
    Ok(job_id)
}

#[allow(clippy::too_many_arguments)]
fn insert_mix_job(
    conn: &Connection,
    playlist_id: &EntityId,
    user_id: &EntityId,
    crossfade_sec: i64,
    mix_style: &str,
    mix_quality: &str,
    output_format: &str,
    order_mode: &str,
    requested_name: Option<&str>,
) -> Result<EntityId, JobError> {
    let job_id = new_id();
    // Must match the route-handler and renderer clamps (4-60s) so UI options up
    // to the 45s "long build" blend aren't silently truncated before storage.
    let crossfade = crossfade_sec.clamp(4, 60);
    let style = if ["chill_blend", "club_blend", "long_build", "safe_mix"].contains(&mix_style) {
        mix_style
    } else {
        "club_blend"
    };
    let quality = if mix_quality == "high_quality" {
        "high_quality"
    } else {
        "standard"
    };
    let format = mix_output_format(output_format);
    let order = if order_mode == "playlist" {
        "playlist"
    } else {
        "style"
    };
    let name = requested_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    conn.execute(
        "INSERT INTO mix_jobs(id, playlist_id, user_id, status, progress_percent, current_step,
          default_crossfade_sec, mix_style, mix_quality, order_mode, cancel_requested, requested_name,
          output_format)
         VALUES(?1, ?2, ?3, 'pending', 0, 'queued', ?4, ?5, ?6, ?7, 0, ?8, ?9)",
        params![
            job_id,
            playlist_id,
            user_id,
            crossfade,
            style,
            quality,
            order,
            name,
            format,
        ],
    )?;
    Ok(coerce_entity_id(&job_id))
}

/// A mix's file format: `flac` (16-bit) when asked for, otherwise `mp3` (320 kbps).
pub fn mix_output_format(value: &str) -> &'static str {
    if value.trim().eq_ignore_ascii_case("flac") {
        "flac"
    } else {
        "mp3"
    }
}

/// Migration `2026-12-19-mix-output-format`: `mix_jobs.output_format` (`mp3` or `flac`); earlier jobs were MP3.
pub fn ensure_mix_output_format_column(conn: &Connection) -> rusqlite::Result<()> {
    if crate::table_exists(conn, "mix_jobs")
        && !crate::column_exists(conn, "mix_jobs", "output_format")?
    {
        conn.execute_batch(
            "ALTER TABLE mix_jobs ADD COLUMN output_format TEXT NOT NULL DEFAULT 'mp3';",
        )?;
    }
    Ok(())
}

/// Documents the Claim Next Mix Job public API surface.
pub fn claim_next_mix_job(conn: &Connection) -> Result<Option<EntityId>, JobError> {
    let row: Option<String> = conn
        .query_row(
            "SELECT id FROM mix_jobs WHERE status='pending' AND cancel_requested=0
             ORDER BY id ASC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let Some(id) = row else {
        return Ok(None);
    };
    let changed = conn.execute(
        "UPDATE mix_jobs
         SET status='analyzing', started_at=COALESCE(started_at, datetime('now')),
             current_step='analyzing', updated_at=datetime('now')
         WHERE id=?1 AND status='pending' AND cancel_requested=0",
        params![id],
    )?;
    Ok(if changed > 0 {
        Some(coerce_entity_id(&id))
    } else {
        None
    })
}

/// Documents the Cancel Mix Job public API surface.
pub fn cancel_mix_job(
    conn: &Connection,
    job_id: &EntityId,
    user_id: &EntityId,
) -> Result<bool, JobError> {
    let row: Option<String> = conn
        .query_row(
            "SELECT status FROM mix_jobs WHERE id=?1 AND user_id=?2",
            params![job_id, user_id],
            |r| r.get(0),
        )
        .optional()?;
    let Some(status) = row else {
        return Ok(false);
    };
    if matches!(
        status.as_str(),
        "rendering" | "done" | "failed" | "canceled"
    ) {
        return Ok(false);
    }
    conn.execute(
        "UPDATE mix_jobs
         SET cancel_requested=1, status='canceled', current_step='canceled',
             finished_at=datetime('now'), updated_at=datetime('now')
         WHERE id=?1 AND user_id=?2",
        params![job_id, user_id],
    )?;
    Ok(true)
}

/// Documents the Get Mix Job public API surface.
pub fn get_mix_job(
    conn: &Connection,
    job_id: &EntityId,
    user_id: &EntityId,
) -> Result<Option<MixJobRow>, JobError> {
    conn.query_row(
        "SELECT id, playlist_id, user_id, status, progress_percent, current_step, last_message,
                default_crossfade_sec, mix_style, mix_quality, order_mode, mix_strategy,
                planner_provider, used_deep_analysis, deep_analysis_status, cancel_requested,
                output_id, requested_name, started_at, finished_at, created_at, updated_at,
                output_format
         FROM mix_jobs WHERE id=?1 AND user_id=?2",
        params![job_id, user_id],
        |r| {
            Ok(MixJobRow {
                id: coerce_entity_id(&r.get::<_, String>(0)?),
                playlist_id: r.get::<_, Option<String>>(1)?.map(|s| coerce_entity_id(&s)),
                user_id: coerce_entity_id(&r.get::<_, String>(2)?),
                status: r.get(3)?,
                progress_percent: r.get(4)?,
                current_step: r.get(5)?,
                last_message: r.get(6)?,
                default_crossfade_sec: r.get(7)?,
                mix_style: r.get(8)?,
                mix_quality: r.get(9)?,
                order_mode: r.get(10)?,
                mix_strategy: r.get(11)?,
                planner_provider: r.get(12)?,
                used_deep_analysis: r.get::<_, i64>(13)? != 0,
                deep_analysis_status: r.get(14)?,
                cancel_requested: r.get::<_, i64>(15)? != 0,
                output_id: r
                    .get::<_, Option<String>>(16)?
                    .map(|s| coerce_entity_id(&s)),
                requested_name: r.get(17)?,
                started_at: r.get(18)?,
                finished_at: r.get(19)?,
                created_at: r.get(20)?,
                updated_at: r.get(21)?,
                output_format: r.get(22)?,
            })
        },
    )
    .optional()
    .map_err(JobError::Db)
}

/// Returns the most recently created job for a playlist (regardless of
/// status), so a client that lost track of a job id — e.g. after remounting
/// its BoogieMix panel — can reattach to it.
pub fn get_latest_mix_job_for_playlist(
    conn: &Connection,
    playlist_id: &EntityId,
    user_id: &EntityId,
) -> Result<Option<MixJobRow>, JobError> {
    conn.query_row(
        "SELECT id, playlist_id, user_id, status, progress_percent, current_step, last_message,
                default_crossfade_sec, mix_style, mix_quality, order_mode, mix_strategy,
                planner_provider, used_deep_analysis, deep_analysis_status, cancel_requested,
                output_id, requested_name, started_at, finished_at, created_at, updated_at,
                output_format
         FROM mix_jobs WHERE playlist_id=?1 AND user_id=?2
         -- rowid, not created_at: two jobs enqueued within the same second (or
         -- even the same UUIDv7 millisecond, whose low bits aren't guaranteed
         -- monotonic) still insert in a strict, gap-free rowid order.
         ORDER BY rowid DESC LIMIT 1",
        params![playlist_id, user_id],
        |r| {
            Ok(MixJobRow {
                id: coerce_entity_id(&r.get::<_, String>(0)?),
                playlist_id: r.get::<_, Option<String>>(1)?.map(|s| coerce_entity_id(&s)),
                user_id: coerce_entity_id(&r.get::<_, String>(2)?),
                status: r.get(3)?,
                progress_percent: r.get(4)?,
                current_step: r.get(5)?,
                last_message: r.get(6)?,
                default_crossfade_sec: r.get(7)?,
                mix_style: r.get(8)?,
                mix_quality: r.get(9)?,
                order_mode: r.get(10)?,
                mix_strategy: r.get(11)?,
                planner_provider: r.get(12)?,
                used_deep_analysis: r.get::<_, i64>(13)? != 0,
                deep_analysis_status: r.get(14)?,
                cancel_requested: r.get::<_, i64>(15)? != 0,
                output_id: r
                    .get::<_, Option<String>>(16)?
                    .map(|s| coerce_entity_id(&s)),
                requested_name: r.get(17)?,
                started_at: r.get(18)?,
                finished_at: r.get(19)?,
                created_at: r.get(20)?,
                updated_at: r.get(21)?,
                output_format: r.get(22)?,
            })
        },
    )
    .optional()
    .map_err(JobError::Db)
}

/// Documents the Update Mix Job Progress public API surface.
pub fn update_mix_job_progress(
    conn: &Connection,
    job_id: &EntityId,
    step: &str,
    percent: i64,
    message: Option<&str>,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE mix_jobs SET current_step=?1, progress_percent=?2, last_message=?3,
          updated_at=datetime('now') WHERE id=?4",
        params![step, percent.clamp(0, 100), message, job_id],
    )?;
    Ok(())
}

/// Documents the Set Mix Job Status public API surface.
pub fn set_mix_job_status(
    conn: &Connection,
    job_id: &EntityId,
    status: &str,
    step: &str,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE mix_jobs SET status=?1, current_step=?2, updated_at=datetime('now') WHERE id=?3",
        params![status, step, job_id],
    )?;
    Ok(())
}

/// Documents the Fail Mix Job public API surface.
pub fn fail_mix_job(conn: &Connection, job_id: &EntityId, message: &str) -> Result<(), JobError> {
    conn.execute(
        "UPDATE mix_jobs SET status='failed', current_step='failed', last_message=?1,
          finished_at=datetime('now'), updated_at=datetime('now') WHERE id=?2",
        params![message, job_id],
    )?;
    Ok(())
}

/// Documents the Complete Mix Job public API surface.
pub fn complete_mix_job(
    conn: &Connection,
    job_id: &EntityId,
    output_id: &EntityId,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE mix_jobs SET status='done', current_step='done', progress_percent=100,
          output_id=?1, finished_at=datetime('now'), updated_at=datetime('now') WHERE id=?2",
        params![output_id, job_id],
    )?;
    Ok(())
}

/// Documents the Update Mix Job Plan Info public API surface.
pub fn update_mix_job_plan_info(
    conn: &Connection,
    job_id: &EntityId,
    strategy: &str,
    provider: &str,
    used_deep: bool,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE mix_jobs SET mix_strategy=?1, planner_provider=?2, used_deep_analysis=?3,
          deep_analysis_status=?4, updated_at=datetime('now') WHERE id=?5",
        params![
            strategy,
            provider,
            if used_deep { 1i64 } else { 0i64 },
            if used_deep {
                "used"
            } else {
                "fallback_standard"
            },
            job_id
        ],
    )?;
    Ok(())
}

/// Cancels any user's queued or analysing/planning mix job (admin, Activity page). Same states as
/// [`cancel_mix_job`]: a render in progress or a finished job cannot be cancelled.
pub fn cancel_mix_job_as_admin(conn: &Connection, job_id: &EntityId) -> Result<bool, JobError> {
    Ok(conn.execute(
        "UPDATE mix_jobs
         SET cancel_requested=1, status='canceled', current_step='canceled',
             finished_at=datetime('now'), updated_at=datetime('now')
         WHERE id=?1 AND status IN ('pending','analyzing','planning')",
        params![job_id],
    )? > 0)
}

/// Documents the Reset Orphaned Mix Jobs public API surface.
pub fn reset_orphaned_mix_jobs(conn: &Connection) -> Result<usize, JobError> {
    Ok(conn.execute(
        "UPDATE mix_jobs SET status='failed', current_step='failed',
          last_message='Server restarted during mix job', finished_at=datetime('now'),
          updated_at=datetime('now')
         WHERE status IN ('analyzing','planning','rendering')",
        [],
    )?)
}

/// Documents the Is Mix Job Canceled public API surface.
pub fn is_mix_job_canceled(conn: &Connection, job_id: &EntityId) -> Result<bool, JobError> {
    let v: Option<i64> = conn
        .query_row(
            "SELECT cancel_requested FROM mix_jobs WHERE id=?1",
            params![job_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(v.unwrap_or(0) != 0)
}

// ── Mix Job Logs ──────────────────────────────────────────────────────────────

/// Documents the Append Mix Job Log public API surface.
pub fn append_mix_job_log(
    conn: &Connection,
    job_id: &EntityId,
    level: &str,
    message: &str,
) -> Result<(), JobError> {
    conn.execute(
        "INSERT INTO mix_job_logs(job_id, level, message) VALUES(?1, ?2, ?3)",
        params![job_id, level, message],
    )?;
    Ok(())
}

/// Documents the Get Mix Job Logs public API surface.
pub fn get_mix_job_logs(
    conn: &Connection,
    job_id: &EntityId,
) -> Result<Vec<MixJobLogRow>, JobError> {
    let mut stmt = conn.prepare(
        "SELECT level, message, created_at FROM mix_job_logs
         WHERE job_id=?1 ORDER BY id ASC LIMIT 200",
    )?;
    let rows = stmt.query_map(params![job_id], |r| {
        Ok(MixJobLogRow {
            level: r.get(0)?,
            message: r.get(1)?,
            created_at: r.get(2)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

// ── Mix Transitions ───────────────────────────────────────────────────────────

/// Documents the Persist Mix Transitions public API surface.
pub fn persist_mix_transitions(
    conn: &Connection,
    job_id: &EntityId,
    transitions: &[MixTransitionRow],
) -> Result<(), JobError> {
    conn.execute(
        "DELETE FROM mix_transitions WHERE job_id=?1",
        params![job_id],
    )?;
    for t in transitions {
        conn.execute(
            "INSERT INTO mix_transitions(
               job_id, step_index, from_track_id, to_track_id, crossfade_sec,
               from_outro_start_sec, to_intro_start_sec, phrase_aware, reason)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                job_id,
                t.step_index,
                t.from_track_id,
                t.to_track_id,
                t.crossfade_sec,
                t.from_outro_start_sec,
                t.to_intro_start_sec,
                if t.phrase_aware { 1i64 } else { 0i64 },
                t.reason,
            ],
        )?;
    }
    Ok(())
}

/// Documents the Get Mix Transitions public API surface.
pub fn get_mix_transitions(
    conn: &Connection,
    job_id: &EntityId,
) -> Result<Vec<MixTransitionRow>, JobError> {
    let mut stmt = conn.prepare(
        "SELECT step_index, from_track_id, to_track_id, crossfade_sec,
                from_outro_start_sec, to_intro_start_sec, phrase_aware, reason
         FROM mix_transitions WHERE job_id=?1 ORDER BY step_index ASC",
    )?;
    let rows = stmt.query_map(params![job_id], |r| {
        Ok(MixTransitionRow {
            step_index: r.get(0)?,
            from_track_id: coerce_entity_id(&r.get::<_, String>(1)?),
            to_track_id: coerce_entity_id(&r.get::<_, String>(2)?),
            crossfade_sec: r.get(3)?,
            from_outro_start_sec: r.get(4)?,
            to_intro_start_sec: r.get(5)?,
            phrase_aware: r.get::<_, i64>(6)? != 0,
            reason: r.get(7)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

// ── BoogieMix Plans ───────────────────────────────────────────────────────────

/// Documents the Get Latest Mix Plan public API surface.
pub fn get_latest_mix_plan(
    conn: &Connection,
    playlist_id: &EntityId,
) -> Result<Option<String>, JobError> {
    conn.query_row(
        "SELECT normalized_plan FROM boogiemix_plans
         WHERE playlist_id=?1 AND validation_result='valid'
         ORDER BY id DESC LIMIT 1",
        params![playlist_id],
        |r| r.get(0),
    )
    .optional()
    .map_err(JobError::Db)
}

/// Documents the Persist Mix Plan public API surface.
pub fn persist_mix_plan(
    conn: &Connection,
    playlist_id: &EntityId,
    provider: &str,
    raw_response: Option<&str>,
    normalized_plan: &str,
    validation_result: &str,
) -> Result<(), JobError> {
    conn.execute(
        "INSERT INTO boogiemix_plans(playlist_id, provider, raw_ai_response, normalized_plan, validation_result)
         VALUES(?1,?2,?3,?4,?5)",
        params![playlist_id, provider, raw_response, normalized_plan, validation_result],
    )?;
    Ok(())
}

// ── Mix Outputs ───────────────────────────────────────────────────────────────

/// Parses the first album id out of a mix's `cover_album_ids` JSON (ids may be strings or numbers).
pub fn first_cover_album_id(json: Option<&str>) -> Option<String> {
    let ids: Vec<serde_json::Value> = serde_json::from_str(json?).ok()?;
    ids.into_iter().find_map(|v| match v {
        serde_json::Value::String(s) if !s.is_empty() => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn create_mix_output(
    conn: &Connection,
    job_id: &EntityId,
    playlist_id: &EntityId,
    user_id: &EntityId,
    file_path: &str,
    file_name: &str,
    name: &str,
    cover_album_ids: Option<&str>,
    source_playlist_name: &str,
    duration_sec: f64,
    file_size_bytes: u64,
) -> Result<EntityId, JobError> {
    let output_id = new_id();
    // The file's own extension, so the stored format (Subsonic's suffix and content type) can't disagree with it.
    let format = mix_output_format(
        std::path::Path::new(file_name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default(),
    );
    conn.execute(
        "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name,
          name, cover_album_ids, source_playlist_name, duration_sec, file_size_bytes, format)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            output_id,
            job_id,
            playlist_id,
            user_id,
            file_path,
            file_name,
            name,
            cover_album_ids,
            source_playlist_name,
            duration_sec,
            file_size_bytes as i64,
            format
        ],
    )?;
    Ok(coerce_entity_id(&output_id))
}

/// One track's snapshot within a rendered mix
/// (wip/boogiemix-story-timeline-plan.md §4.1) — written once at render
/// time by [`persist_mix_output_tracks`] and read back verbatim by
/// [`get_mix_output_tracks`]; never re-derived from `tracks`/
/// `track_deep_analysis`, so it survives later edits or deletes of the
/// source track.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixOutputTrackRow {
    /// Documents the Step Index public API surface.
    pub step_index: i64,
    /// Live pointer, no FK — `None`/a miss means the track is no longer in
    /// the library.
    pub track_id: Option<EntityId>,
    /// Live pointer, no FK — same "may dangle" contract as `track_id`.
    pub album_id: Option<EntityId>,
    /// Documents the Title public API surface.
    pub title: String,
    /// Documents the Artist Name public API surface.
    pub artist_name: String,
    /// Documents the Album Name public API surface.
    pub album_name: String,
    /// Documents the Track Duration Sec public API surface.
    pub track_duration_sec: f64,
    /// Documents the Bpm public API surface.
    pub bpm: Option<f64>,
    /// Documents the Key Estimate public API surface.
    pub key_estimate: Option<String>,
    /// Documents the Output Start Sec public API surface.
    pub output_start_sec: f64,
    /// Documents the Output End Sec public API surface.
    pub output_end_sec: f64,
    /// Documents the Source Trim Start Sec public API surface.
    pub source_trim_start_sec: f64,
    /// Documents the Source Trim End Sec public API surface.
    pub source_trim_end_sec: f64,
    /// Documents the Crossfade In Sec public API surface.
    pub crossfade_in_sec: f64,
    /// Documents the Crossfade Out Sec public API surface.
    pub crossfade_out_sec: f64,
    /// Documents the Transition Out Kind public API surface.
    pub transition_out_kind: Option<String>,
    /// Documents the Transition Out Confidence public API surface.
    pub transition_out_confidence: Option<f64>,
    /// Documents the Transition Out Phrase Aligned public API surface.
    pub transition_out_phrase_aligned: bool,
    /// Documents the Transition Out Reason public API surface.
    pub transition_out_reason: Option<String>,
    /// Downsampled waveform snapshot (JSON array), `None` when the source
    /// track had no waveform data at render time.
    pub waveform_peaks_json: Option<String>,
    /// Downsampled energy-curve snapshot (JSON array), `None` when deep
    /// analysis wasn't available at render time.
    pub energy_curve_json: Option<String>,
    /// Downsampled section-markers snapshot (JSON array), `None` when deep
    /// analysis wasn't available at render time.
    pub section_markers_json: Option<String>,
}

/// Replaces (delete + reinsert) every `mix_output_tracks` row for
/// `output_id` — idempotent, so a retried/re-run persistence call can't
/// duplicate rows.
pub fn persist_mix_output_tracks(
    conn: &Connection,
    output_id: &EntityId,
    rows: &[MixOutputTrackRow],
) -> Result<(), JobError> {
    conn.execute(
        "DELETE FROM mix_output_tracks WHERE output_id=?1",
        params![output_id],
    )?;
    for row in rows {
        conn.execute(
            "INSERT INTO mix_output_tracks(
                output_id, step_index, track_id, album_id, title, artist_name, album_name,
                track_duration_sec, bpm, key_estimate,
                output_start_sec, output_end_sec, source_trim_start_sec, source_trim_end_sec,
                crossfade_in_sec, crossfade_out_sec,
                transition_out_kind, transition_out_confidence, transition_out_phrase_aligned,
                transition_out_reason, waveform_peaks_json, energy_curve_json, section_markers_json
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23)",
            params![
                output_id,
                row.step_index,
                row.track_id,
                row.album_id,
                row.title,
                row.artist_name,
                row.album_name,
                row.track_duration_sec,
                row.bpm,
                row.key_estimate,
                row.output_start_sec,
                row.output_end_sec,
                row.source_trim_start_sec,
                row.source_trim_end_sec,
                row.crossfade_in_sec,
                row.crossfade_out_sec,
                row.transition_out_kind,
                row.transition_out_confidence,
                row.transition_out_phrase_aligned,
                row.transition_out_reason,
                row.waveform_peaks_json,
                row.energy_curve_json,
                row.section_markers_json,
            ],
        )?;
    }
    Ok(())
}

fn map_mix_output_track_row(r: &rusqlite::Row) -> rusqlite::Result<MixOutputTrackRow> {
    Ok(MixOutputTrackRow {
        step_index: r.get(0)?,
        track_id: r.get::<_, Option<String>>(1)?.map(|s| coerce_entity_id(&s)),
        album_id: r.get::<_, Option<String>>(2)?.map(|s| coerce_entity_id(&s)),
        title: r.get(3)?,
        artist_name: r.get(4)?,
        album_name: r.get(5)?,
        track_duration_sec: r.get(6)?,
        bpm: r.get(7)?,
        key_estimate: r.get(8)?,
        output_start_sec: r.get(9)?,
        output_end_sec: r.get(10)?,
        source_trim_start_sec: r.get(11)?,
        source_trim_end_sec: r.get(12)?,
        crossfade_in_sec: r.get(13)?,
        crossfade_out_sec: r.get(14)?,
        transition_out_kind: r.get(15)?,
        transition_out_confidence: r.get(16)?,
        transition_out_phrase_aligned: r.get(17)?,
        transition_out_reason: r.get(18)?,
        waveform_peaks_json: r.get(19)?,
        energy_curve_json: r.get(20)?,
        section_markers_json: r.get(21)?,
    })
}

/// Ordered per-track breakdown for a rendered mix, empty when
/// [`persist_mix_output_tracks`] has never run for this `output_id` (a
/// legacy mix, or one the reconstruction path in the timeline route hasn't
/// backfilled yet).
pub fn get_mix_output_tracks(
    conn: &Connection,
    output_id: &EntityId,
) -> Result<Vec<MixOutputTrackRow>, JobError> {
    let mut stmt = conn.prepare(
        "SELECT step_index, track_id, album_id, title, artist_name, album_name,
                track_duration_sec, bpm, key_estimate,
                output_start_sec, output_end_sec, source_trim_start_sec, source_trim_end_sec,
                crossfade_in_sec, crossfade_out_sec,
                transition_out_kind, transition_out_confidence, transition_out_phrase_aligned,
                transition_out_reason, waveform_peaks_json, energy_curve_json, section_markers_json
         FROM mix_output_tracks WHERE output_id=?1 ORDER BY step_index ASC",
    )?;
    let rows = stmt
        .query_map(params![output_id], map_mix_output_track_row)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Track id (as a string) -> (album id, album title), the lookup shape
/// [`load_track_album_info`] returns.
pub type TrackAlbumInfoMap = HashMap<String, (Option<EntityId>, Option<String>)>;

/// Album id + title for each of the given track ids, keyed by track id
/// (as a string, for cheap lookup from render-time code that already holds
/// `EntityId`s). Missing/unlinked albums are simply absent from the map.
pub fn load_track_album_info(
    conn: &Connection,
    track_ids: &[EntityId],
) -> Result<TrackAlbumInfoMap, JobError> {
    let mut map = HashMap::new();
    if track_ids.is_empty() {
        return Ok(map);
    }
    let placeholders = std::iter::repeat_n("?", track_ids.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT t.id, t.album_id, al.title
         FROM tracks t
         LEFT JOIN albums al ON al.id = t.album_id
         WHERE t.id IN ({placeholders})"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(track_ids.iter()), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    for row in rows {
        let (track_id, album_id, album_title) = row?;
        map.insert(
            track_id,
            (album_id.map(|s| coerce_entity_id(&s)), album_title),
        );
    }
    Ok(map)
}

/// `(title, artist, duration_sec, bpm, album_id, album_name)`, the lookup
/// shape [`load_live_track_snapshot`] returns.
type LiveTrackSnapshot = (String, String, f64, Option<f64>, Option<EntityId>, String);

/// Live snapshot of one track for the reconstruction path below. `None`
/// when the track no longer exists — the caller falls back to an "Unknown
/// track" placeholder rather than failing the whole reconstruction.
fn load_live_track_snapshot(
    conn: &Connection,
    track_id: &EntityId,
) -> Result<Option<LiveTrackSnapshot>, JobError> {
    conn.query_row(
        "SELECT t.title, COALESCE(COALESCE(NULLIF(t.artist_credit, ''), ar.name), ''), COALESCE(t.duration, 0),
                COALESCE(t.bpm_detected, t.bpm), t.album_id, COALESCE(al.title, '')
         FROM tracks t
         LEFT JOIN artists ar ON ar.id = t.artist_id
         LEFT JOIN albums al ON al.id = t.album_id
         WHERE t.id = ?1",
        params![track_id],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, Option<String>>(4)?.map(|s| coerce_entity_id(&s)),
                r.get(5)?,
            ))
        },
    )
    .optional()
    .map_err(JobError::Db)
}

/// Approximate duration assumed for a reconstructed track whose row no
/// longer exists in `tracks` — there's no way to know its real length once
/// it's gone, so the timeline just needs *a* plausible span rather than a
/// broken/zero one.
const RECONSTRUCTED_FALLBACK_DURATION_SEC: f64 = 240.0;

/// Lazily reconstructs an approximate `mix_output_tracks` snapshot for a
/// legacy mix (one rendered before this table existed) from its durable
/// `mix_transitions` chain, persists it so this only ever runs once per
/// output, and returns it. Empty when `mix_transitions` itself has nothing
/// for this `job_id` either (the "Unavailable" tier).
///
/// Timing here is a **deliberate approximation**, not a re-derivation of
/// the real render: the beat-aligned arithmetic `render_mix` uses needs
/// tempo/rhythm grid data that was never stored anywhere durable, only
/// consumed transiently at render time. This just chains each track's
/// current duration and its transition's `crossfade_sec`
/// (`start[i] = start[i-1] + duration[i-1] - crossfade_sec[i-1]`), which is
/// exactly what §4.2 promises for this tier: track blocks and crossfade
/// zones, no waveform.
pub fn reconstruct_mix_output_tracks(
    conn: &Connection,
    output_id: &EntityId,
    job_id: &EntityId,
) -> Result<Vec<MixOutputTrackRow>, JobError> {
    let transitions = get_mix_transitions(conn, job_id)?;
    if transitions.is_empty() {
        return Ok(Vec::new());
    }

    let mut ordered_track_ids: Vec<EntityId> = vec![transitions[0].from_track_id.clone()];
    ordered_track_ids.extend(transitions.iter().map(|t| t.to_track_id.clone()));

    let mut rows = Vec::with_capacity(ordered_track_ids.len());
    let mut cursor = 0.0_f64;
    for (i, track_id) in ordered_track_ids.iter().enumerate() {
        let snapshot = load_live_track_snapshot(conn, track_id)?;
        let (title, artist_name, duration, bpm, album_id, album_name) = match snapshot {
            Some((title, artist, duration, bpm, album_id, album_name)) => (
                if title.trim().is_empty() {
                    "Unknown track".to_string()
                } else {
                    title
                },
                artist,
                if duration > 0.0 {
                    duration
                } else {
                    RECONSTRUCTED_FALLBACK_DURATION_SEC
                },
                bpm,
                album_id,
                album_name,
            ),
            None => (
                "Unknown track".to_string(),
                String::new(),
                RECONSTRUCTED_FALLBACK_DURATION_SEC,
                None,
                None,
                String::new(),
            ),
        };

        let incoming = if i > 0 { transitions.get(i - 1) } else { None };
        let outgoing = transitions.get(i);
        let crossfade_in = incoming.map(|t| t.crossfade_sec).unwrap_or(0.0);
        let crossfade_out = outgoing.map(|t| t.crossfade_sec).unwrap_or(0.0);

        let output_start = cursor;
        let output_end = output_start + duration;
        cursor = output_end - crossfade_out;

        rows.push(MixOutputTrackRow {
            step_index: i as i64,
            track_id: Some(track_id.clone()),
            album_id,
            title,
            artist_name,
            album_name,
            track_duration_sec: duration,
            bpm,
            key_estimate: None,
            output_start_sec: output_start,
            output_end_sec: output_end,
            source_trim_start_sec: 0.0,
            source_trim_end_sec: duration,
            crossfade_in_sec: crossfade_in,
            crossfade_out_sec: crossfade_out,
            // No structured `kind`/confidence was ever stored for old
            // transitions — only the raw diagnostic `reason` text.
            transition_out_kind: None,
            transition_out_confidence: None,
            transition_out_phrase_aligned: outgoing.map(|t| t.phrase_aware).unwrap_or(false),
            transition_out_reason: outgoing.map(|t| t.reason.clone()),
            waveform_peaks_json: None,
            energy_curve_json: None,
            section_markers_json: None,
        });
    }

    persist_mix_output_tracks(conn, output_id, &rows)?;
    Ok(rows)
}

/// Full `GET /timeline` response shape
/// (wip/boogiemix-story-timeline-plan.md §4.3).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MixTimelineResponse {
    /// Documents the Output Id public API surface.
    pub output_id: EntityId,
    /// Documents the Available public API surface.
    pub available: bool,
    /// `"full"` | `"reconstructed"` | `"unavailable"` — see §4.2's tier table.
    pub tier: String,
    /// Documents the Duration Sec public API surface.
    pub duration_sec: f64,
    /// Documents the Tracks public API surface.
    pub tracks: Vec<MixOutputTrackRow>,
}

/// Resolves the Story/Timeline breakdown for one mix output, trying each
/// tier from §4.2 in order: an existing snapshot ("full"), then a lazy
/// reconstruction from `mix_transitions` ("reconstructed"), then
/// `available: false` ("unavailable") if even that has nothing. `Ok(None)`
/// specifically means the output doesn't exist or isn't owned by
/// `user_id` — the route handler maps that to 404, distinct from a real,
/// owned output that just has no timeline data (`available: false`, still
/// a 200).
pub fn get_mix_timeline(
    conn: &Connection,
    output_id: &EntityId,
    user_id: &EntityId,
) -> Result<Option<MixTimelineResponse>, JobError> {
    let owned: Option<(String, f64)> = conn
        .query_row(
            "SELECT job_id, duration_sec FROM mix_outputs WHERE id=?1 AND user_id=?2",
            params![output_id, user_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((job_id_str, duration_sec)) = owned else {
        return Ok(None);
    };
    let job_id = coerce_entity_id(&job_id_str);

    let full = get_mix_output_tracks(conn, output_id)?;
    if !full.is_empty() {
        return Ok(Some(MixTimelineResponse {
            output_id: output_id.clone(),
            available: true,
            tier: "full".to_string(),
            duration_sec,
            tracks: full,
        }));
    }

    let reconstructed = reconstruct_mix_output_tracks(conn, output_id, &job_id)?;
    if !reconstructed.is_empty() {
        return Ok(Some(MixTimelineResponse {
            output_id: output_id.clone(),
            available: true,
            tier: "reconstructed".to_string(),
            duration_sec,
            tracks: reconstructed,
        }));
    }

    Ok(Some(MixTimelineResponse {
        output_id: output_id.clone(),
        available: false,
        tier: "unavailable".to_string(),
        duration_sec,
        tracks: Vec::new(),
    }))
}

const MIX_OUTPUT_SELECT: &str = "SELECT mo.id, mo.job_id, mo.playlist_id, mo.file_name, mo.name,
          CASE WHEN mo.playlist_id IS NOT NULL THEN p.name ELSE NULLIF(mo.source_playlist_name, '') END,
          mo.cover_album_ids, mo.duration_sec, mo.file_size_bytes, mo.format, mo.created_at
         FROM mix_outputs mo
         LEFT JOIN playlists p ON p.id = mo.playlist_id";

fn map_mix_output_row(r: &rusqlite::Row) -> rusqlite::Result<MixOutputRow> {
    Ok(MixOutputRow {
        id: coerce_entity_id(&r.get::<_, String>(0)?),
        job_id: coerce_entity_id(&r.get::<_, String>(1)?),
        playlist_id: r.get::<_, Option<String>>(2)?.map(|s| coerce_entity_id(&s)),
        file_name: r.get(3)?,
        name: r.get(4)?,
        playlist_name: r.get(5)?,
        cover_album_ids: r.get(6)?,
        duration_sec: r.get(7)?,
        file_size_bytes: r.get(8)?,
        format: r.get(9)?,
        created_at: r.get(10)?,
    })
}

/// Documents the List Mix Outputs public API surface.
pub fn list_mix_outputs(
    conn: &Connection,
    playlist_id: &EntityId,
    user_id: &EntityId,
) -> Result<Vec<MixOutputRow>, JobError> {
    let sql = format!(
        "{MIX_OUTPUT_SELECT} WHERE mo.playlist_id=?1 AND mo.user_id=?2 ORDER BY mo.created_at DESC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![playlist_id, user_id], map_mix_output_row)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// Lists all of a user's rendered mixes, regardless of source playlist —
/// unscoped counterpart of `list_mix_outputs`, backing the Mixes library.
pub fn list_all_mix_outputs(
    conn: &Connection,
    user_id: &EntityId,
) -> Result<Vec<MixOutputRow>, JobError> {
    let sql = format!("{MIX_OUTPUT_SELECT} WHERE mo.user_id=?1 ORDER BY mo.created_at DESC");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![user_id], map_mix_output_row)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// Single-row counterpart of `list_all_mix_outputs`, for the story-image
/// route (needs the output's name/cover/duration to compose the poster).
/// `None` for a missing or unowned output.
pub fn get_mix_output(
    conn: &Connection,
    output_id: &EntityId,
    user_id: &EntityId,
) -> Result<Option<MixOutputRow>, JobError> {
    let sql = format!("{MIX_OUTPUT_SELECT} WHERE mo.id=?1 AND mo.user_id=?2");
    conn.query_row(&sql, params![output_id, user_id], map_mix_output_row)
        .optional()
        .map_err(JobError::Db)
}

/// Renames a mix output. Returns `false` if no matching row exists for this
/// user (not found / not owned).
pub fn rename_mix_output(
    conn: &Connection,
    output_id: &EntityId,
    user_id: &EntityId,
    name: &str,
) -> Result<bool, JobError> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(false);
    }
    let changed = conn.execute(
        "UPDATE mix_outputs SET name=?1 WHERE id=?2 AND user_id=?3",
        params![name, output_id, user_id],
    )?;
    Ok(changed > 0)
}

/// Deletes a mix output row and returns its `file_path` so the caller can
/// remove the rendered file from disk. Returns `None` if no matching row
/// exists for this user.
///
/// Also deletes the output's `mix_jobs` row: `mix_outputs.job_id` cascades
/// from `mix_jobs`, not the other way around, so without this the job (and,
/// via *its* cascades, `mix_transitions`/`mix_job_logs`) would be orphaned
/// forever every time a mix is deleted
/// (wip/boogiemix-story-timeline-plan.md §4.2.1).
pub fn delete_mix_output(
    conn: &Connection,
    output_id: &EntityId,
    user_id: &EntityId,
) -> Result<Option<String>, JobError> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT file_path, job_id FROM mix_outputs WHERE id=?1 AND user_id=?2",
            params![output_id, user_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((file_path, job_id)) = row else {
        return Ok(None);
    };
    conn.execute(
        "DELETE FROM mix_outputs WHERE id=?1 AND user_id=?2",
        params![output_id, user_id],
    )?;
    // mix_transitions/mix_job_logs cascade off mix_jobs.id (lib.rs schema),
    // so this one delete cleans up all three tables.
    conn.execute("DELETE FROM mix_jobs WHERE id=?1", params![job_id])?;
    Ok(Some(file_path))
}

/// Documents the Get Mix Output File public API surface.
pub fn get_mix_output_file(
    conn: &Connection,
    output_id: &EntityId,
    user_id: &EntityId,
) -> Result<Option<(String, String)>, JobError> {
    conn.query_row(
        "SELECT file_path, file_name FROM mix_outputs WHERE id=?1 AND user_id=?2",
        params![output_id, user_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
    .map_err(JobError::Db)
}

/// Resolves up to 4 distinct `album_id`s for the given track ids, preserving
/// input order and skipping tracks with no album — mirrors the client's
/// `buildPlaylistCollageAlbumIds` (`PlaylistsView.tsx`) so a rendered mix's
/// collage matches the tracks that were actually mixed.
pub fn collage_album_ids_for_tracks(
    conn: &Connection,
    track_ids: &[EntityId],
) -> Result<Vec<EntityId>, JobError> {
    let mut out: Vec<EntityId> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for track_id in track_ids {
        if out.len() >= 4 {
            break;
        }
        let album_id: Option<String> = conn
            .query_row(
                "SELECT album_id FROM tracks WHERE id=?1",
                params![track_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        if let Some(album_id) = album_id {
            if seen.insert(album_id.clone()) {
                out.push(coerce_entity_id(&album_id));
            }
        }
    }
    Ok(out)
}

// ── Playlist Tracks for Mix ───────────────────────────────────────────────────

/// Documents the Load Playlist Tracks For Mix public API surface.
pub fn load_playlist_tracks_for_mix(
    conn: &Connection,
    playlist_id: &EntityId,
) -> Result<Vec<MixTrackInput>, JobError> {
    let mut stmt = conn.prepare(
        "SELECT t.id, t.file_path, t.title, COALESCE(NULLIF(t.artist_credit, ''), ar.name), t.duration, t.bpm, t.bpm_detected,
                t.file_size, t.scanned_at, pt.position
         FROM playlist_tracks pt
         JOIN tracks t ON t.id=pt.track_id
         LEFT JOIN artists ar ON ar.id=t.artist_id
         WHERE pt.playlist_id=?1
         ORDER BY pt.position ASC, pt.id ASC",
    )?;
    let rows = stmt.query_map(params![playlist_id], |r| {
        Ok(MixTrackInput {
            track_id: coerce_entity_id(&r.get::<_, String>(0)?),
            file_path: r.get(1)?,
            title: r.get(2)?,
            artist: r.get(3)?,
            duration: r.get(4)?,
            bpm: r.get(5)?,
            bpm_detected: r.get(6)?,
            file_size: r.get(7)?,
            scanned_at: r.get(8)?,
            position: r.get(9)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// Shown when a mix's saved track list no longer matches the library.
pub const MIX_SNAPSHOT_TRACK_MISSING: &str =
    "A track in this mix is no longer in your library. Start a new mix.";

/// A job's input tracks: its saved snapshot when it has one (smart playlists), else the playlist's current
/// tracks. `None` when the snapshot is empty or one of its tracks left the library or moved; such a job
/// fails rather than fall back to whatever the playlist holds now.
pub fn load_mix_job_inputs(
    conn: &Connection,
    job_id: &EntityId,
    playlist_id: &EntityId,
) -> Result<Option<Vec<MixTrackInput>>, JobError> {
    let snapshot: i64 = conn.query_row(
        "SELECT input_snapshot FROM mix_jobs WHERE id=?1",
        params![job_id],
        |r| r.get(0),
    )?;
    if snapshot == 0 {
        return load_playlist_tracks_for_mix(conn, playlist_id).map(Some);
    }
    let mut stmt = conn.prepare(
        "SELECT m.track_id, m.file_path, m.title, m.artist, m.duration, m.bpm, m.bpm_detected,
                m.file_size, m.scanned_at, m.position, t.file_path
         FROM mix_job_tracks m
         LEFT JOIN tracks t ON t.id=m.track_id
         WHERE m.job_id=?1
         ORDER BY m.position ASC",
    )?;
    let rows = stmt.query_map(params![job_id], |r| {
        let current_path: Option<String> = r.get(10)?;
        Ok((
            MixTrackInput {
                track_id: coerce_entity_id(&r.get::<_, String>(0)?),
                file_path: r.get(1)?,
                title: r.get(2)?,
                artist: r.get(3)?,
                duration: r.get(4)?,
                bpm: r.get(5)?,
                bpm_detected: r.get(6)?,
                file_size: r.get(7)?,
                scanned_at: r.get(8)?,
                position: r.get(9)?,
            },
            current_path,
        ))
    })?;
    let mut tracks = Vec::new();
    for row in rows {
        let (track, current_path) = row?;
        if current_path.as_deref() != Some(track.file_path.as_str()) {
            return Ok(None);
        }
        tracks.push(track);
    }
    Ok((!tracks.is_empty()).then_some(tracks))
}

// ── Track Mix Analysis ────────────────────────────────────────────────────────

/// Documents the Get Cached Mix Analysis public API surface.
pub fn get_cached_mix_analysis(
    conn: &Connection,
    track_id: &EntityId,
) -> Result<Option<TrackMixAnalysis>, JobError> {
    conn.query_row(
        "SELECT track_id, duration_sec, bpm_estimate, loudness_lufs, key_estimate, beat_grid_sec,
                phrase_bars, intro_start_sec, intro_end_sec, outro_start_sec, outro_end_sec,
                low_energy_start_sec, low_energy_end_sec, high_energy_start_sec, high_energy_end_sec,
                confidence
         FROM track_mix_analysis WHERE track_id=?1",
        params![track_id],
        |r| {
            Ok(TrackMixAnalysis {
                track_id: coerce_entity_id(&r.get::<_, String>(0)?),
                duration_sec: r.get(1)?,
                bpm_estimate: r.get(2)?,
                loudness_lufs: r.get(3)?,
                key_estimate: r.get(4)?,
                beat_grid_sec: r.get(5)?,
                phrase_bars: r.get(6)?,
                intro_start_sec: r.get(7)?,
                intro_end_sec: r.get(8)?,
                outro_start_sec: r.get(9)?,
                outro_end_sec: r.get(10)?,
                low_energy_start_sec: r.get(11)?,
                low_energy_end_sec: r.get(12)?,
                high_energy_start_sec: r.get(13)?,
                high_energy_end_sec: r.get(14)?,
                confidence: r.get(15)?,
            })
        },
    )
    .optional()
    .map_err(JobError::Db)
}

/// Documents the Upsert Mix Analysis public API surface.
pub fn upsert_mix_analysis(conn: &Connection, a: &TrackMixAnalysis) -> Result<(), JobError> {
    conn.execute(
        "INSERT INTO track_mix_analysis(
           track_id, duration_sec, bpm_estimate, loudness_lufs, key_estimate, beat_grid_sec,
           phrase_bars, intro_start_sec, intro_end_sec, outro_start_sec, outro_end_sec,
           low_energy_start_sec, low_energy_end_sec, high_energy_start_sec, high_energy_end_sec,
           confidence, analysis_version, analyzed_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,1,datetime('now'))
         ON CONFLICT(track_id) DO UPDATE SET
           duration_sec=excluded.duration_sec, bpm_estimate=excluded.bpm_estimate,
           loudness_lufs=excluded.loudness_lufs, key_estimate=excluded.key_estimate,
           beat_grid_sec=excluded.beat_grid_sec, phrase_bars=excluded.phrase_bars,
           intro_start_sec=excluded.intro_start_sec, intro_end_sec=excluded.intro_end_sec,
           outro_start_sec=excluded.outro_start_sec, outro_end_sec=excluded.outro_end_sec,
           low_energy_start_sec=excluded.low_energy_start_sec,
           low_energy_end_sec=excluded.low_energy_end_sec,
           high_energy_start_sec=excluded.high_energy_start_sec,
           high_energy_end_sec=excluded.high_energy_end_sec,
           confidence=excluded.confidence, analysis_version=1, analyzed_at=datetime('now')",
        params![
            a.track_id,
            a.duration_sec,
            a.bpm_estimate,
            a.loudness_lufs,
            a.key_estimate,
            a.beat_grid_sec,
            a.phrase_bars,
            a.intro_start_sec,
            a.intro_end_sec,
            a.outro_start_sec,
            a.outro_end_sec,
            a.low_energy_start_sec,
            a.low_energy_end_sec,
            a.high_energy_start_sec,
            a.high_energy_end_sec,
            a.confidence,
        ],
    )?;
    Ok(())
}

// ── Deep Analysis ─────────────────────────────────────────────────────────────

/// Documents the Get Deep Analysis Queue Status public API surface.
pub fn get_deep_analysis_queue_status(
    conn: &Connection,
) -> Result<DeepAnalysisQueueStatus, JobError> {
    conn.query_row(
        "SELECT
           SUM(CASE WHEN status='pending' THEN 1 ELSE 0 END),
           SUM(CASE WHEN status='running' THEN 1 ELSE 0 END),
           SUM(CASE WHEN status='failed'  THEN 1 ELSE 0 END),
           SUM(CASE WHEN status='skipped' THEN 1 ELSE 0 END),
           SUM(CASE WHEN status='done'    THEN 1 ELSE 0 END)
         FROM deep_analysis_jobs",
        [],
        |r| {
            Ok(DeepAnalysisQueueStatus {
                pending: r.get::<_, Option<i64>>(0)?.unwrap_or(0),
                running: r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                failed: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                skipped: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                done: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
            })
        },
    )
    .map_err(JobError::Db)
}

/// Documents the Get Deep Analysis Cache Status public API surface.
pub fn get_deep_analysis_cache_status(
    conn: &Connection,
) -> Result<DeepAnalysisCacheStatus, JobError> {
    conn.query_row(
        "SELECT
           COUNT(*),
           COALESCE(SUM(feature_size_bytes), 0),
           MIN(COALESCE(last_used_at, created_at)),
           MAX(COALESCE(last_used_at, created_at))
         FROM track_deep_analysis",
        [],
        |r| {
            Ok(DeepAnalysisCacheStatus {
                analyzed_tracks: r.get::<_, Option<i64>>(0)?.unwrap_or(0),
                estimated_bytes: r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                oldest_created_at: r.get(2)?,
                newest_created_at: r.get(3)?,
            })
        },
    )
    .map_err(JobError::Db)
}

/// Returns per-playlist deep analysis progress counts.
pub fn get_playlist_deep_analysis_progress(
    conn: &Connection,
    playlist_id: &EntityId,
) -> Result<PlaylistDeepAnalysisProgress, JobError> {
    let row = conn
        .query_row(
            "SELECT
           COUNT(DISTINCT pt.track_id),
           COUNT(DISTINCT CASE WHEN daj.status='pending' THEN pt.track_id END),
           COUNT(DISTINCT CASE WHEN daj.status='running' THEN pt.track_id END),
           COUNT(DISTINCT CASE WHEN daj.status='done'    THEN pt.track_id END),
           COUNT(DISTINCT CASE WHEN daj.status='failed'  THEN pt.track_id END),
           COUNT(DISTINCT CASE WHEN daj.status='skipped' THEN pt.track_id END),
           COUNT(DISTINCT CASE WHEN daj.track_id IS NULL THEN pt.track_id END),
           COUNT(DISTINCT CASE WHEN tda.track_id IS NOT NULL THEN pt.track_id END),
           COUNT(DISTINCT CASE WHEN tda.confidence > 0.25 THEN pt.track_id END),
           COUNT(DISTINCT CASE WHEN tda.track_id IS NOT NULL AND tda.confidence <= 0.25 THEN pt.track_id END)
         FROM playlist_tracks pt
         LEFT JOIN deep_analysis_jobs daj ON daj.track_id = pt.track_id
         LEFT JOIN track_deep_analysis tda ON tda.track_id = pt.track_id
         WHERE pt.playlist_id = ?1",
            params![playlist_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                ))
            },
        )
        .map_err(JobError::Db)?;
    Ok(PlaylistDeepAnalysisProgress {
        total: row.0,
        pending: row.1,
        running: row.2,
        done: row.3,
        failed: row.4,
        skipped: row.5,
        not_queued: row.6,
        analyzed_cached: row.7,
        analyzed_real: row.8,
        analyzed_fallback: row.9,
    })
}

fn compact_feature_size(json_fields: &[&str]) -> usize {
    json_fields.iter().map(|field| field.len()).sum()
}

fn validate_deep_feature_json(label: &str, raw: &str) -> Result<(), JobError> {
    serde_json::from_str::<serde_json::Value>(raw).map_err(|err| {
        JobError::Db(rusqlite::Error::InvalidParameterName(format!(
            "invalid deep-analysis JSON field {label}: {err}"
        )))
    })?;
    Ok(())
}

/// Resets any jobs left in 'running' state back to 'pending'.
/// Called on server startup to recover from a previous unclean shutdown.
pub fn reset_stale_deep_analysis_jobs(conn: &Connection) -> Result<usize, rusqlite::Error> {
    let changed = conn.execute(
        "UPDATE deep_analysis_jobs
         SET status='pending', started_at=NULL, updated_at=datetime('now')
         WHERE status='running'",
        [],
    )?;
    Ok(changed)
}

/// Documents the Claim Next Deep Analysis Job public API surface.
pub fn claim_next_deep_analysis_job(
    conn: &Connection,
) -> Result<Option<ClaimedDeepAnalysisJob>, JobError> {
    claim_next_deep_analysis_job_with_background(conn, true)
}

/// Documents the Claim Next Deep Analysis Job With Background public API surface.
pub fn claim_next_deep_analysis_job_with_background(
    conn: &Connection,
    include_background: bool,
) -> Result<Option<ClaimedDeepAnalysisJob>, JobError> {
    claim_next_deep_analysis_job_filtered(conn, include_background, i64::MIN)
}

/// Claims the next pending job, ignoring anything below `min_priority`.
/// The floor lets the worker keep the machine dedicated to the highest
/// priority tier currently running (for example a user-requested playlist
/// deep analysis) instead of starting lower-priority work alongside it.
pub fn claim_next_deep_analysis_job_filtered(
    conn: &Connection,
    include_background: bool,
    min_priority: i64,
) -> Result<Option<ClaimedDeepAnalysisJob>, JobError> {
    let row: Option<String> = conn
        .query_row(
            "SELECT id FROM deep_analysis_jobs
             WHERE status='pending'
               AND (?1 OR priority > ?2)
               AND priority >= ?3
             ORDER BY priority DESC, id ASC
             LIMIT 1",
            params![
                include_background,
                DEEP_ANALYSIS_PRIORITY_BACKGROUND,
                min_priority
            ],
            |r| r.get(0),
        )
        .optional()?;
    let Some(id) = row else {
        return Ok(None);
    };
    let changed = conn.execute(
        "UPDATE deep_analysis_jobs
         SET status='running', started_at=COALESCE(started_at, datetime('now')),
             updated_at=datetime('now')
         WHERE id=?1 AND status='pending'",
        params![id],
    )?;
    if changed == 0 {
        return Ok(None);
    }

    let claimed = conn
        .query_row(
            "SELECT j.id, j.track_id, j.file_fingerprint, t.file_path, t.duration,
                    t.title, COALESCE(NULLIF(t.artist_credit, ''), ar.name), j.priority
             FROM deep_analysis_jobs j
             JOIN tracks t ON t.id=j.track_id
             LEFT JOIN artists ar ON ar.id=t.artist_id
             WHERE j.id=?1",
            params![id],
            |r| {
                Ok(ClaimedDeepAnalysisJob {
                    id: coerce_entity_id(&r.get::<_, String>(0)?),
                    track_id: coerce_entity_id(&r.get::<_, String>(1)?),
                    file_fingerprint: r.get(2)?,
                    file_path: r.get(3)?,
                    duration: r.get(4)?,
                    title: r.get(5)?,
                    artist: r.get(6)?,
                    priority: r.get(7)?,
                })
            },
        )
        .optional()?;
    if claimed.is_none() {
        conn.execute(
            "UPDATE deep_analysis_jobs
             SET status='failed', error_message='track_missing',
                 finished_at=datetime('now'), updated_at=datetime('now')
             WHERE id=?1",
            params![id],
        )?;
    }
    Ok(claimed)
}

/// Highest priority currently waiting in the deep-analysis queue, if any.
/// Used to decide whether a running lower-priority job should be preempted.
pub fn max_pending_deep_analysis_priority(conn: &Connection) -> Result<Option<i64>, JobError> {
    let value: Option<i64> = conn
        .query_row(
            "SELECT MAX(priority) FROM deep_analysis_jobs WHERE status='pending'",
            [],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten();
    Ok(value)
}

/// Returns a running job to the pending queue without marking it failed, so a
/// preempted job is retried once the higher-priority work is finished.
pub fn requeue_deep_analysis_job(conn: &Connection, job_id: &EntityId) -> Result<(), JobError> {
    conn.execute(
        "UPDATE deep_analysis_jobs
         SET status='pending', started_at=NULL, error_message=NULL,
             updated_at=datetime('now')
         WHERE id=?1",
        params![job_id],
    )?;
    Ok(())
}

/// Documents the Complete Deep Analysis Job public API surface.
pub fn complete_deep_analysis_job(conn: &Connection, job_id: &EntityId) -> Result<(), JobError> {
    conn.execute(
        "UPDATE deep_analysis_jobs
         SET status='done', error_message=NULL, attempts=0, finished_at=datetime('now'),
             updated_at=datetime('now')
         WHERE id=?1",
        params![job_id],
    )?;
    Ok(())
}

/// Marks a job failed and returns how many times it has now failed for the
/// current file.
pub fn fail_deep_analysis_job(
    conn: &Connection,
    job_id: &EntityId,
    error: &str,
) -> Result<i64, JobError> {
    conn.execute(
        "UPDATE deep_analysis_jobs
         SET status='failed', error_message=?1, attempts=attempts + 1,
             finished_at=datetime('now'), updated_at=datetime('now')
         WHERE id=?2",
        params![error, job_id],
    )?;
    let attempts = conn
        .query_row(
            "SELECT attempts FROM deep_analysis_jobs WHERE id=?1",
            params![job_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    Ok(attempts)
}

/// Documents the Skip Deep Analysis Job public API surface.
pub fn skip_deep_analysis_job(
    conn: &Connection,
    job_id: &EntityId,
    reason: &str,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE deep_analysis_jobs
         SET status='skipped', error_message=?1, finished_at=datetime('now'),
             updated_at=datetime('now')
         WHERE id=?2",
        params![reason, job_id],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_deep_analysis(
    conn: &Connection,
    track_id: &EntityId,
    analysis_version: i64,
    analysis_schema_version: i64,
    demucs_model: &str,
    used_gpu: bool,
    file_fingerprint: &str,
    stem_feature_json: &str,
    vocal_windows_json: &str,
    drum_windows_json: &str,
    bass_windows_json: &str,
    section_json: &str,
    phrase_boundaries_json: &str,
    intro_outro_refined_json: &str,
    energy_score_refined: f64,
    transition_hints_json: &str,
    transition_windows_json: &str,
    confidence: f64,
    source_duration_sec: Option<f64>,
    processing_time_ms: i64,
) -> Result<(), JobError> {
    let json_fields = [
        ("stem_feature_json", stem_feature_json),
        ("vocal_windows_json", vocal_windows_json),
        ("drum_windows_json", drum_windows_json),
        ("bass_windows_json", bass_windows_json),
        ("section_json", section_json),
        ("phrase_boundaries_json", phrase_boundaries_json),
        ("intro_outro_refined_json", intro_outro_refined_json),
        ("transition_hints_json", transition_hints_json),
        ("transition_windows_json", transition_windows_json),
    ];
    for (label, raw) in &json_fields {
        validate_deep_feature_json(label, raw)?;
    }
    let feature_size_bytes = compact_feature_size(&json_fields.map(|(_, raw)| raw));
    if feature_size_bytes > MAX_DEEP_ANALYSIS_FEATURE_BYTES {
        return Err(JobError::Db(rusqlite::Error::InvalidParameterName(
            format!("deep-analysis feature payload too large: {feature_size_bytes} bytes"),
        )));
    }

    conn.execute(
        "INSERT INTO track_deep_analysis(
          track_id, analysis_version, analysis_schema_version, demucs_model, used_gpu,
          file_fingerprint, stem_feature_json, vocal_windows_json, drum_windows_json,
          bass_windows_json, section_json, phrase_boundaries_json, intro_outro_refined_json,
          energy_score_refined, transition_hints_json, transition_windows_json, confidence,
          feature_size_bytes, source_duration_sec, processing_time_ms, last_used_at, created_at
        ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,datetime('now'),datetime('now'))
        ON CONFLICT(track_id) DO UPDATE SET
          analysis_version=excluded.analysis_version,
          analysis_schema_version=excluded.analysis_schema_version,
          demucs_model=excluded.demucs_model,
          used_gpu=excluded.used_gpu,
          file_fingerprint=excluded.file_fingerprint,
          stem_feature_json=excluded.stem_feature_json,
          vocal_windows_json=excluded.vocal_windows_json,
          drum_windows_json=excluded.drum_windows_json,
          bass_windows_json=excluded.bass_windows_json,
          section_json=excluded.section_json,
          phrase_boundaries_json=excluded.phrase_boundaries_json,
          intro_outro_refined_json=excluded.intro_outro_refined_json,
          energy_score_refined=excluded.energy_score_refined,
          transition_hints_json=excluded.transition_hints_json,
          transition_windows_json=excluded.transition_windows_json,
          confidence=excluded.confidence,
          feature_size_bytes=excluded.feature_size_bytes,
          source_duration_sec=excluded.source_duration_sec,
          processing_time_ms=excluded.processing_time_ms,
          last_used_at=excluded.last_used_at,
          created_at=excluded.created_at",
        params![
            track_id,
            analysis_version,
            analysis_schema_version,
            demucs_model,
            if used_gpu { 1i64 } else { 0i64 },
            file_fingerprint,
            stem_feature_json,
            vocal_windows_json,
            drum_windows_json,
            bass_windows_json,
            section_json,
            phrase_boundaries_json,
            intro_outro_refined_json,
            energy_score_refined,
            transition_hints_json,
            transition_windows_json,
            confidence.clamp(0.0, 1.0),
            feature_size_bytes as i64,
            source_duration_sec,
            processing_time_ms,
        ],
    )?;
    Ok(())
}

/// Documents the Build Deep Analysis Fingerprint public API surface.
pub fn build_deep_analysis_fingerprint(track: &MixTrackInput) -> String {
    format!(
        "{}|{}|{}",
        track.file_path,
        track.file_size.unwrap_or(-1),
        track.scanned_at.as_deref().unwrap_or("")
    )
}

/// Documents the Should Skip Deep Analysis public API surface.
pub fn should_skip_deep_analysis(
    track: &MixTrackInput,
    max_duration_secs: Option<f64>,
) -> Option<&'static str> {
    if track.duration.is_some_and(|duration| duration < 45.0) {
        return Some("too_short");
    }
    if let (Some(max), Some(duration)) = (max_duration_secs, track.duration) {
        if max > 0.0 && duration > max {
            return Some("too_long");
        }
    }
    let ext = std::path::Path::new(&track.file_path)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase());
    match ext.as_deref() {
        Some("mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg") => None,
        Some(_) => Some("unsupported_format"),
        None => None,
    }
}

/// Documents the Queue Missing Deep Analysis For Tracks public API surface.
pub fn queue_missing_deep_analysis_for_tracks(
    conn: &Connection,
    tracks: &[MixTrackInput],
    force: bool,
) -> Result<usize, JobError> {
    queue_missing_deep_analysis_for_tracks_with_priority(
        conn,
        tracks,
        force,
        DEEP_ANALYSIS_PRIORITY_PLAYLIST_MIX,
    )
}

/// Documents the Queue Missing Deep Analysis For Tracks With Priority public API surface.
pub fn queue_missing_deep_analysis_for_tracks_with_priority(
    conn: &Connection,
    tracks: &[MixTrackInput],
    force: bool,
    priority: i64,
) -> Result<usize, JobError> {
    let mut queued = 0usize;
    let priority = priority.clamp(DEEP_ANALYSIS_PRIORITY_BACKGROUND, 100);
    for track in tracks {
        if should_skip_deep_analysis(track, None).is_some() {
            continue;
        }
        let fingerprint = build_deep_analysis_fingerprint(track);
        let existing: Option<(i64, String)> = conn
            .query_row(
                "SELECT analysis_version, file_fingerprint
                 FROM track_deep_analysis WHERE track_id=?1",
                params![track.track_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let stale = existing
            .map(|(version, existing_fingerprint)| {
                version != DEEP_ANALYSIS_VERSION || existing_fingerprint != fingerprint
            })
            .unwrap_or(true);
        if force || stale {
            conn.execute(
                "INSERT INTO deep_analysis_jobs(track_id, status, priority, file_fingerprint, created_at, updated_at)
                 VALUES(?1, 'pending', ?2, ?3, datetime('now'), datetime('now'))
                 ON CONFLICT(track_id) DO UPDATE SET
                   status=CASE
                     WHEN deep_analysis_jobs.status='running' THEN deep_analysis_jobs.status
                     ELSE 'pending'
                   END,
                   priority=MAX(deep_analysis_jobs.priority, excluded.priority),
                   attempts=CASE
                     WHEN deep_analysis_jobs.file_fingerprint != excluded.file_fingerprint THEN 0
                     ELSE deep_analysis_jobs.attempts
                   END,
                   file_fingerprint=excluded.file_fingerprint,
                   updated_at=datetime('now')",
                params![track.track_id, priority, fingerprint],
            )?;
            queued += 1;
        }
    }
    Ok(queued)
}

/// Documents the Queue Playlist Deep Analysis public API surface.
pub fn queue_playlist_deep_analysis(
    conn: &Connection,
    playlist_id: &EntityId,
    force: bool,
) -> Result<usize, JobError> {
    let tracks = load_playlist_tracks_for_mix(conn, playlist_id)?;
    // A user-initiated playlist deep analysis outranks library-manual and
    // background work, and preempts anything lower already running.
    queue_missing_deep_analysis_for_tracks_with_priority(
        conn,
        &tracks,
        force,
        DEEP_ANALYSIS_PRIORITY_PLAYLIST_MIX,
    )
}

/// Documents the Queue Library Deep Analysis public API surface.
pub fn queue_library_deep_analysis(
    conn: &Connection,
    library_id: &EntityId,
    force: bool,
) -> Result<usize, JobError> {
    let tracks = load_library_tracks_for_deep_analysis(conn, library_id, None, force)?;
    queue_missing_deep_analysis_for_tracks_with_priority(
        conn,
        &tracks,
        force,
        DEEP_ANALYSIS_PRIORITY_MANUAL,
    )
}

/// Documents the Queue Background Deep Analysis Batch public API surface.
///
/// `max_duration_secs` is the deep-analysis length limit: longer tracks would only be skipped again, and when they
/// are the newest the batch `LIMIT` keeps picking them and the sweep never reaches anything else.
pub fn queue_background_deep_analysis_batch(
    conn: &Connection,
    mode: &str,
    batch_size: usize,
    max_duration_secs: Option<f64>,
) -> Result<usize, JobError> {
    if mode == "off" || batch_size == 0 {
        return Ok(0);
    }
    let Some(scope) = background_mode_scope(mode) else {
        return Ok(0);
    };
    let tracks = load_scoped_deep_analysis_tracks(
        conn,
        scope,
        Some(batch_size),
        false,
        false,
        max_duration_secs,
    )?;
    queue_missing_deep_analysis_for_tracks_with_priority(
        conn,
        &tracks,
        false,
        DEEP_ANALYSIS_PRIORITY_BACKGROUND,
    )
}

/// Force-queues deep analysis for every track in the collection, regardless
/// of the currently selected background mode and regardless of whether a
/// track is already analysed.
///
/// Queued at `DEEP_ANALYSIS_PRIORITY_BACKGROUND`, not `..._MANUAL`: this is
/// the collection-wide sibling of the periodic background sweep above (it
/// shares `background_mode_scope`'s "all_music" scope), not of the per-library
/// manual actions, so `Pause Background` governs it the same way it governs
/// routine background analysis — a run this large needs to be pausable
/// through the control the user already knows.
pub fn queue_all_deep_analysis(conn: &Connection, force: bool) -> Result<usize, JobError> {
    let tracks = load_scoped_deep_analysis_tracks(conn, ALL_MUSIC_SCOPE, None, force, true, None)?;
    queue_missing_deep_analysis_for_tracks_with_priority(
        conn,
        &tracks,
        force,
        DEEP_ANALYSIS_PRIORITY_BACKGROUND,
    )
}

/// Documents the Clear Deep Analysis Cache public API surface.
pub fn clear_deep_analysis_cache(conn: &Connection) -> Result<(usize, usize), JobError> {
    let deleted_cache = conn.execute("DELETE FROM track_deep_analysis", [])?;
    let deleted_jobs = conn.execute(
        "DELETE FROM deep_analysis_jobs WHERE status IN ('pending','done','failed','skipped')",
        [],
    )?;
    Ok((deleted_cache, deleted_jobs))
}

/// Library tracks eligible for deep analysis.
///
/// `force` decides whether tracks that already hold a current analysis are
/// included. Without it the staleness test lives in this SQL, which means a
/// caller asking `queue_missing_deep_analysis_for_tracks` to force gets an
/// already-empty list on a fully analysed library and silently queues nothing —
/// so the two must be driven from the same flag.
fn load_library_tracks_for_deep_analysis(
    conn: &Connection,
    library_id: &EntityId,
    limit: Option<usize>,
    force: bool,
) -> Result<Vec<MixTrackInput>, JobError> {
    let mut sql = base_deep_track_select(if force {
        "WHERE t.library_id=?1 AND ?2 IS NOT NULL"
    } else {
        "WHERE t.library_id=?1
           AND (tda.track_id IS NULL OR tda.analysis_version != ?2 OR tda.file_fingerprint != (t.file_path || '|' || COALESCE(t.file_size, -1) || '|' || COALESCE(t.scanned_at, '')))"
    });
    append_limit(&mut sql, limit);
    query_deep_track_inputs(conn, &sql, params![library_id, DEEP_ANALYSIS_VERSION])
}

/// SQL scope for the "all_music" background mode — also `queue_all_deep_analysis`'s
/// scope, since forcing the whole collection is that same mode with the
/// staleness check bypassed rather than a different selection.
const ALL_MUSIC_SCOPE: &str = "1=1";

/// Maps a `boogiemixDeepAnalysisBackgroundMode` setting value to the SQL
/// fragment selecting the tracks it covers. `None` for `"off"` or anything
/// unrecognised, which callers treat as "queue nothing".
fn background_mode_scope(mode: &str) -> Option<&'static str> {
    Some(match mode {
        "playlists_only" => "EXISTS(SELECT 1 FROM playlist_tracks pt WHERE pt.track_id=t.id)",
        "favorites_and_playlists" => {
            "(EXISTS(SELECT 1 FROM playlist_tracks pt WHERE pt.track_id=t.id)
              OR EXISTS(SELECT 1 FROM track_ratings tr WHERE tr.track_id=t.id AND tr.rating >= 4)
              OR EXISTS(SELECT 1 FROM play_history ph WHERE ph.track_id=t.id AND ph.played_at >= datetime('now','-180 days')))"
        }
        "all_music" => ALL_MUSIC_SCOPE,
        _ => return None,
    })
}

/// Tracks matching `scope`, eligible for deep analysis.
///
/// Always excludes tracks with a job already pending/running, so neither the
/// periodic background sweep nor a manual force-all ever double-queues a
/// track mid-flight. `force` decides whether an already-current analysis is
/// still included — see `load_library_tracks_for_deep_analysis` above for why
/// this can't live purely in the caller: a caller asking to force gets an
/// already-empty list from a non-force-aware query and silently queues
/// nothing.
///
/// Without `retry_given_up`, a track whose job failed
/// `DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS` times on the current file is left
/// out. Otherwise the newest-first `LIMIT` keeps picking the same broken files
/// and the sweep never reaches the rest of the collection.
fn load_scoped_deep_analysis_tracks(
    conn: &Connection,
    scope: &str,
    limit: Option<usize>,
    force: bool,
    retry_given_up: bool,
    max_duration_secs: Option<f64>,
) -> Result<Vec<MixTrackInput>, JobError> {
    let mut sql = base_deep_track_select(&scoped_deep_analysis_where(
        scope,
        force,
        retry_given_up,
        true,
    ));
    append_limit(&mut sql, limit);
    query_deep_track_inputs(
        conn,
        &sql,
        params![DEEP_ANALYSIS_VERSION, max_duration_secs],
    )
}

/// The `WHERE` clause picking tracks that still need deep analysis in `scope` (`?1` analysis version, `?2` longest
/// duration in seconds or NULL). `skip_queued` leaves out tracks already pending or running.
fn scoped_deep_analysis_where(
    scope: &str,
    force: bool,
    retry_given_up: bool,
    skip_queued: bool,
) -> String {
    let staleness = if force {
        "?1 IS NOT NULL"
    } else {
        "tda.track_id IS NULL OR tda.analysis_version != ?1 OR tda.file_fingerprint != (t.file_path || '|' || COALESCE(t.file_size, -1) || '|' || COALESCE(t.scanned_at, ''))"
    };
    let given_up = if retry_given_up {
        String::new()
    } else {
        format!(
            "AND NOT EXISTS(SELECT 1 FROM deep_analysis_jobs j WHERE j.track_id=t.id AND j.status='failed'
                AND j.attempts >= {DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS}
                AND j.file_fingerprint = (t.file_path || '|' || COALESCE(t.file_size, -1) || '|' || COALESCE(t.scanned_at, '')))"
        )
    };
    let queued = if skip_queued {
        "AND NOT EXISTS(SELECT 1 FROM deep_analysis_jobs j WHERE j.track_id=t.id AND j.status IN ('pending','running'))"
    } else {
        ""
    };
    format!(
        "WHERE {scope}
           AND {DEEP_ELIGIBLE_SQL}
           AND (?2 IS NULL OR t.duration IS NULL OR t.duration <= ?2)
           {queued}
           {given_up}
           AND ({staleness})"
    )
}

/// How many tracks the background mode still has to analyse, the ones queued now included: the same tracks its
/// batches pick (in scope, long enough, a supported format, not over `max_duration_secs`, not given up after
/// [`DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS`] failures). `None` when the mode is off. About 160 ms on a
/// 59,000-track library, so callers should not run it on every poll.
pub fn count_background_deep_analysis_remaining(
    conn: &Connection,
    mode: &str,
    max_duration_secs: Option<f64>,
) -> Result<Option<i64>, JobError> {
    let Some(scope) = background_mode_scope(mode) else {
        return Ok(None);
    };
    let sql = format!(
        "SELECT COUNT(*) FROM tracks t
         LEFT JOIN track_deep_analysis tda ON tda.track_id=t.id
         {}",
        scoped_deep_analysis_where(scope, false, false, false)
    );
    let count = conn.query_row(
        &sql,
        params![DEEP_ANALYSIS_VERSION, max_duration_secs],
        |r| r.get(0),
    )?;
    Ok(Some(count))
}

/// SQL mirror of `should_skip_deep_analysis(track, None)`. Without it the
/// background sweep's `LIMIT` keeps returning the same unanalysable tracks,
/// the Rust filter drops them all, and nothing new is ever queued.
const DEEP_ELIGIBLE_SQL: &str = "(t.duration IS NULL OR t.duration >= 45.0)
           AND (lower(t.file_path) GLOB '*.mp3' OR lower(t.file_path) GLOB '*.wav'
             OR lower(t.file_path) GLOB '*.flac' OR lower(t.file_path) GLOB '*.m4a'
             OR lower(t.file_path) GLOB '*.aac' OR lower(t.file_path) GLOB '*.ogg')";

fn base_deep_track_select(where_clause: &str) -> String {
    format!(
        "SELECT t.id, t.file_path, t.title, COALESCE(NULLIF(t.artist_credit, ''), ar.name), t.duration, t.bpm, t.bpm_detected,
                t.file_size, t.scanned_at, 0
         FROM tracks t
         LEFT JOIN artists ar ON ar.id=t.artist_id
         LEFT JOIN track_deep_analysis tda ON tda.track_id=t.id
         {where_clause}
         ORDER BY t.scanned_at DESC, t.id ASC"
    )
}

fn append_limit(sql: &mut String, limit: Option<usize>) {
    if let Some(limit) = limit {
        sql.push_str(&format!(" LIMIT {}", limit.min(5000)));
    }
}

fn query_deep_track_inputs<P>(
    conn: &Connection,
    sql: &str,
    params: P,
) -> Result<Vec<MixTrackInput>, JobError>
where
    P: rusqlite::Params,
{
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params, |r| {
        Ok(MixTrackInput {
            track_id: coerce_entity_id(&r.get::<_, String>(0)?),
            file_path: r.get(1)?,
            title: r.get(2)?,
            artist: r.get(3)?,
            duration: r.get(4)?,
            bpm: r.get(5)?,
            bpm_detected: r.get(6)?,
            file_size: r.get(7)?,
            scanned_at: r.get(8)?,
            position: r.get(9)?,
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// Documents the Count Deep Analysis Ready public API surface.
pub fn count_deep_analysis_ready(
    conn: &Connection,
    track_ids: &[EntityId],
) -> Result<usize, JobError> {
    if track_ids.is_empty() {
        return Ok(0);
    }
    // IN clause built with parameterized `?` placeholders — no user data in SQL text.
    let placeholders = std::iter::repeat_n("?", track_ids.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql =
        format!("SELECT COUNT(*) FROM track_deep_analysis WHERE track_id IN ({placeholders})");
    let count: i64 = conn.query_row(&sql, rusqlite::params_from_iter(track_ids.iter()), |r| {
        r.get(0)
    })?;
    Ok(count.max(0) as usize)
}

/// Documents the Count Playlist Deep Analysis Ready public API surface.
pub fn count_playlist_deep_analysis_ready(
    conn: &Connection,
    playlist_id: &EntityId,
) -> Result<(i64, i64), JobError> {
    conn.query_row(
        "SELECT
           COUNT(pt.track_id),
           SUM(CASE WHEN tda.track_id IS NOT NULL THEN 1 ELSE 0 END)
         FROM playlist_tracks pt
         JOIN tracks t ON t.id=pt.track_id
         LEFT JOIN track_deep_analysis tda ON tda.track_id=pt.track_id
         WHERE pt.playlist_id=?1",
        params![playlist_id],
        |r| {
            let total = r.get::<_, Option<i64>>(0)?.unwrap_or(0);
            let ready = r.get::<_, Option<i64>>(1)?.unwrap_or(0);
            Ok((ready, total))
        },
    )
    .map_err(JobError::Db)
}

/// Documents the Get Deep Analysis For Track public API surface.
pub fn get_deep_analysis_for_track(
    conn: &Connection,
    track_id: &EntityId,
) -> Result<Option<DeepAnalysisRow>, JobError> {
    conn.query_row(
        "SELECT track_id, analysis_version, analysis_schema_version, demucs_model, used_gpu,
                stem_feature_json, vocal_windows_json, drum_windows_json, bass_windows_json,
                section_json, phrase_boundaries_json, intro_outro_refined_json,
                energy_score_refined, transition_hints_json, transition_windows_json,
                confidence, feature_size_bytes, source_duration_sec, last_used_at, processing_time_ms
         FROM track_deep_analysis WHERE track_id=?1",
        params![track_id],
        |r| {
            Ok(DeepAnalysisRow {
                track_id: coerce_entity_id(&r.get::<_, String>(0)?),
                analysis_version: r.get(1)?,
                analysis_schema_version: r.get(2)?,
                demucs_model: r.get(3)?,
                used_gpu: r.get::<_, i64>(4)? != 0,
                stem_feature_json: r.get(5)?,
                vocal_windows_json: r.get(6)?,
                drum_windows_json: r.get(7)?,
                bass_windows_json: r.get(8)?,
                section_json: r.get(9)?,
                phrase_boundaries_json: r.get(10)?,
                intro_outro_refined_json: r.get(11)?,
                energy_score_refined: r.get(12)?,
                transition_hints_json: r.get(13)?,
                transition_windows_json: r.get(14)?,
                confidence: r.get(15)?,
                feature_size_bytes: r.get(16)?,
                source_duration_sec: r.get(17)?,
                last_used_at: r.get(18)?,
                processing_time_ms: r.get(19)?,
            })
        },
    )
    .optional()
    .map_err(JobError::Db)
}

/// Documents the Load Deep Track Features public API surface.
pub fn load_deep_track_features(
    conn: &Connection,
    track_id: &EntityId,
) -> Result<Option<DeepTrackFeatures>, JobError> {
    let Some(row) = get_deep_analysis_for_track(conn, track_id)? else {
        return Ok(None);
    };
    let vocal_windows: Vec<StemWindow> =
        serde_json::from_str(&row.vocal_windows_json).unwrap_or_default();
    let drum_windows: Vec<StemWindow> =
        serde_json::from_str(&row.drum_windows_json).unwrap_or_default();
    let bass_windows: Vec<StemWindow> =
        serde_json::from_str(&row.bass_windows_json).unwrap_or_default();
    let sections: Vec<TrackSection> = serde_json::from_str(&row.section_json).unwrap_or_default();
    let phrase_boundaries: Vec<f64> =
        serde_json::from_str(&row.phrase_boundaries_json).unwrap_or_default();
    let transition_windows: Vec<TransitionWindow> =
        serde_json::from_str(&row.transition_windows_json).unwrap_or_default();
    let hints: serde_json::Value =
        serde_json::from_str(&row.transition_hints_json).unwrap_or(serde_json::Value::Null);
    let bpm_refined = hints.get("bpmRefined").and_then(|v| v.as_f64());
    let key_neural: Option<KeyNeural> = hints
        .get("keyNeural")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .map(relabel_old_key);
    let cue_points: Option<VocalCuePoints> = hints
        .get("cuePoints")
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    let beat_grid: Option<BeatGrid> = hints
        .get("beatGrid")
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    let neural_embedding: Option<NeuralEmbedding> = hints
        .get("neuralEmbedding")
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    let stem: serde_json::Value =
        serde_json::from_str(&row.stem_feature_json).unwrap_or(serde_json::Value::Null);
    let summary: StemSummary = stem
        .get("summary")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    Ok(Some(DeepTrackFeatures {
        track_id: row.track_id,
        analysis_schema_version: row.analysis_schema_version,
        confidence: row.confidence,
        energy_refined: row.energy_score_refined,
        used_gpu: row.used_gpu,
        demucs_model: row.demucs_model,
        vocal_windows,
        drum_windows,
        bass_windows,
        sections,
        phrase_boundaries,
        transition_windows,
        bpm_refined,
        summary,
        key_neural,
        cue_points,
        beat_grid,
        neural_embedding,
    }))
}

/// What beat matching reads of a track (`live_blend` in the server), the analysis still as stored so that it can be
/// parsed without holding the database.
#[derive(Debug, Clone)]
pub struct BlendRow {
    pub id: String,
    pub duration: f64,
    pub album_id: Option<String>,
    pub disc_number: i64,
    pub track_number: Option<i64>,
    /// Length of the file the analysis was made on.
    pub analysed_duration: Option<f64>,
    hints_json: Option<String>,
    drum_windows_json: Option<String>,
}

impl BlendRow {
    pub fn beat_grid(&self) -> Option<BeatGrid> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Hints {
            beat_grid: Option<BeatGrid>,
        }
        serde_json::from_str::<Hints>(self.hints_json.as_deref()?)
            .ok()?
            .beat_grid
    }

    pub fn drum_windows(&self) -> Vec<StemWindow> {
        self.drum_windows_json
            .as_deref()
            .and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default()
    }
}

/// The rows of `ids` that exist, in no particular order.
pub fn blend_rows(conn: &Connection, ids: &[String]) -> rusqlite::Result<Vec<BlendRow>> {
    let marks = vec!["?"; ids.len()].join(",");
    // Only `?` placeholders are built into the text.
    conn.prepare(&format!(
        "SELECT t.id, COALESCE(t.duration, 0), t.album_id, COALESCE(t.disc_number, 1), t.track_number,
                da.source_duration_sec, da.transition_hints_json, da.drum_windows_json
         FROM tracks t
         LEFT JOIN track_deep_analysis da ON da.track_id = t.id
         WHERE t.id IN ({marks})"
    ))?
    .query_map(rusqlite::params_from_iter(ids), |r| {
        Ok(BlendRow {
            id: r.get(0)?,
            duration: r.get(1)?,
            album_id: r.get(2)?,
            disc_number: r.get(3)?,
            track_number: r.get(4)?,
            analysed_duration: r.get(5)?,
            hints_json: r.get(6)?,
            drum_windows_json: r.get(7)?,
        })
    })?
    .collect()
}

/// Every track with a deep analysis, in id order.
pub fn analysed_track_ids(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT track_id FROM track_deep_analysis ORDER BY track_id")?
        .query_map([], |r| r.get(0))?
        .collect()
}

/// Queues the ones of `ids` that lack a current analysis as background work, under the background sweep's rules: a
/// supported format, long enough, not over `max_duration_secs`, not given up on, not queued already.
pub fn queue_upcoming_deep_analysis(
    conn: &Connection,
    ids: &[String],
    max_duration_secs: Option<f64>,
) -> Result<usize, JobError> {
    let sql = base_deep_track_select(&scoped_deep_analysis_where("t.id = ?3", false, false, true));
    let mut queued = 0;
    for id in ids {
        let tracks = query_deep_track_inputs(
            conn,
            &sql,
            params![DEEP_ANALYSIS_VERSION, max_duration_secs, id],
        )?;
        queued += queue_missing_deep_analysis_for_tracks_with_priority(
            conn,
            &tracks,
            false,
            DEEP_ANALYSIS_PRIORITY_BACKGROUND,
        )?;
    }
    Ok(queued)
}

/// Documents the Touch Deep Analysis Last Used public API surface.
pub fn touch_deep_analysis_last_used(
    conn: &Connection,
    track_ids: &[EntityId],
) -> Result<(), JobError> {
    if track_ids.is_empty() {
        return Ok(());
    }
    let placeholders = std::iter::repeat_n("?", track_ids.len())
        .collect::<Vec<_>>()
        .join(",");
    // IN clause built with parameterized `?` placeholders — no user data in SQL text.
    let sql = format!(
        "UPDATE track_deep_analysis SET last_used_at=datetime('now') WHERE track_id IN ({placeholders})"
    );
    conn.execute(&sql, rusqlite::params_from_iter(track_ids.iter()))?;
    Ok(())
}

/// Documents the Get Mix Output Dir From DB public API surface.
pub fn get_mix_output_dir_from_db(conn: &Connection) -> Option<String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key='boogiemixOutputFolder'",
        [],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|v: String| {
        if v.trim().is_empty() {
            None
        } else {
            Some(v.trim().to_string())
        }
    })
}

/// Public Sonic Fingerprint data shape returned by the per-track fingerprint endpoint.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SonicFingerprintRow {
    /// Documents the Track Id public API surface.
    pub track_id: String,
    /// BPM from the tracks table (detected by FFmpeg/BPM analysis).
    pub bpm_detected: Option<f64>,
    /// Overall energy score (0–1) from deep analysis.
    pub energy_score_refined: f64,
    /// Confidence score (0–1) from deep analysis.
    pub confidence: f64,
    /// Source audio duration in seconds.
    pub source_duration_sec: Option<f64>,
    /// Demucs model used for stem separation.
    pub demucs_model: String,
    /// Whether GPU was used during analysis.
    pub used_gpu: bool,
    /// Schema version of the stored analysis data.
    pub analysis_schema_version: i64,
    /// JSON array of TrackSection objects.
    pub section_json: String,
    /// JSON array of StemWindow objects for vocals.
    pub vocal_windows_json: String,
    /// JSON array of StemWindow objects for drums.
    pub drum_windows_json: String,
    /// JSON array of StemWindow objects for bass.
    pub bass_windows_json: String,
    /// JSON array of TransitionWindow objects.
    pub transition_windows_json: String,
    /// JSON object with introEnd / outroStart timestamps.
    pub intro_outro_refined_json: String,
    /// JSON array of phrase boundary timestamps (seconds).
    pub phrase_boundaries_json: String,
}

/// Returns the sonic fingerprint for the given track, or None if no deep analysis exists.
pub fn get_track_sonic_fingerprint(
    conn: &Connection,
    track_id: &EntityId,
) -> Result<Option<SonicFingerprintRow>, JobError> {
    let id_str = match track_id {
        EntityId::Str(s) => s.clone(),
        EntityId::Int(n) => n.to_string(),
    };
    conn.query_row(
        "SELECT tda.track_id, tda.analysis_schema_version, tda.demucs_model, tda.used_gpu,
                tda.energy_score_refined, tda.confidence, tda.source_duration_sec,
                tda.section_json, tda.vocal_windows_json, tda.drum_windows_json,
                tda.bass_windows_json, tda.transition_windows_json,
                tda.intro_outro_refined_json, tda.phrase_boundaries_json,
                t.bpm_detected
         FROM track_deep_analysis tda
         JOIN tracks t ON t.id = tda.track_id
         WHERE tda.track_id = ?1",
        params![id_str],
        |r| {
            Ok(SonicFingerprintRow {
                track_id: r.get::<_, String>(0)?,
                analysis_schema_version: r.get(1)?,
                demucs_model: r.get(2)?,
                used_gpu: r.get::<_, i64>(3)? != 0,
                energy_score_refined: r.get(4)?,
                confidence: r.get(5)?,
                source_duration_sec: r.get(6)?,
                section_json: r.get(7)?,
                vocal_windows_json: r.get(8)?,
                drum_windows_json: r.get(9)?,
                bass_windows_json: r.get(10)?,
                transition_windows_json: r.get(11)?,
                intro_outro_refined_json: r.get(12)?,
                phrase_boundaries_json: r.get(13)?,
                bpm_detected: r.get(14)?,
            })
        },
    )
    .optional()
    .map_err(JobError::Db)
}

/// Documents the Get Setting public API surface.
pub fn get_setting(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM settings WHERE key=?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_album_id_parsing() {
        assert_eq!(
            first_cover_album_id(Some(r#"["al1","al2"]"#)).as_deref(),
            Some("al1")
        );
        assert_eq!(first_cover_album_id(Some("[42]")).as_deref(), Some("42"));
        assert_eq!(
            first_cover_album_id(Some(r#"["",null,"x"]"#)).as_deref(),
            Some("x")
        );
        assert_eq!(first_cover_album_id(Some("not json")), None);
        assert_eq!(first_cover_album_id(None), None);
    }

    fn track(id: &str, path: &str, duration: Option<f64>) -> MixTrackInput {
        MixTrackInput {
            track_id: EntityId::Str(id.to_string()),
            file_path: path.to_string(),
            title: Some("Song".to_string()),
            artist: Some("Artist".to_string()),
            duration,
            bpm: None,
            bpm_detected: None,
            file_size: Some(1234),
            scanned_at: Some("2026-05-24 12:00:00".to_string()),
            position: 0,
        }
    }

    fn setup_deep_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE artists(id TEXT PRIMARY KEY, name TEXT);
            CREATE TABLE libraries(id TEXT PRIMARY KEY, name TEXT);
            CREATE TABLE tracks(
              id TEXT PRIMARY KEY,
              artist_credit TEXT NOT NULL DEFAULT '',
              library_id TEXT DEFAULT 'lib1',
              artist_id TEXT,
              file_path TEXT,
              title TEXT DEFAULT 'Song',
              duration REAL,
              bpm REAL,
              bpm_detected REAL,
              file_size INTEGER DEFAULT 1234,
              scanned_at TEXT DEFAULT '2026-05-24 12:00:00'
            );
            CREATE TABLE playlists(id TEXT PRIMARY KEY);
            CREATE TABLE playlist_tracks(id TEXT PRIMARY KEY, playlist_id TEXT, track_id TEXT, position INTEGER);
            CREATE TABLE track_ratings(user_id TEXT, track_id TEXT, rating REAL);
            CREATE TABLE play_history(id TEXT PRIMARY KEY, user_id TEXT, track_id TEXT, played_at TEXT);
            CREATE TABLE track_deep_analysis (
              track_id TEXT PRIMARY KEY,
              analysis_version INTEGER NOT NULL DEFAULT 1,
              analysis_schema_version INTEGER NOT NULL DEFAULT 1,
              file_fingerprint TEXT NOT NULL DEFAULT '',
              demucs_model TEXT NOT NULL DEFAULT 'htdemucs',
              used_gpu INTEGER NOT NULL DEFAULT 0,
              stem_feature_json TEXT NOT NULL DEFAULT '{}',
              vocal_windows_json TEXT NOT NULL DEFAULT '[]',
              drum_windows_json TEXT NOT NULL DEFAULT '[]',
              bass_windows_json TEXT NOT NULL DEFAULT '[]',
              section_json TEXT NOT NULL DEFAULT '[]',
              phrase_boundaries_json TEXT NOT NULL DEFAULT '[]',
              intro_outro_refined_json TEXT NOT NULL DEFAULT '{}',
              energy_score_refined REAL NOT NULL DEFAULT 0.5,
              transition_hints_json TEXT NOT NULL DEFAULT '{}',
              transition_windows_json TEXT NOT NULL DEFAULT '[]',
              confidence REAL NOT NULL DEFAULT 0.0,
              feature_size_bytes INTEGER NOT NULL DEFAULT 0,
              source_duration_sec REAL,
              processing_time_ms INTEGER NOT NULL DEFAULT 0,
              last_used_at TEXT,
              created_at TEXT
            );
            CREATE TABLE deep_analysis_jobs (
              -- Matches the real schema's random default. A constant here made
              -- the fixture silently unable to hold more than one queued job.
              id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
              track_id TEXT NOT NULL UNIQUE,
              status TEXT NOT NULL DEFAULT 'pending',
              priority INTEGER NOT NULL DEFAULT 50,
              file_fingerprint TEXT NOT NULL DEFAULT '',
              error_message TEXT,
              attempts INTEGER NOT NULL DEFAULT 0,
              started_at TEXT,
              finished_at TEXT,
              created_at TEXT,
              updated_at TEXT
            );
            INSERT INTO libraries(id, name) VALUES('lib1', 'Library');
            INSERT INTO playlists(id) VALUES('playlist-1');
            INSERT INTO tracks(id, file_path, duration)
            VALUES('t1', 'D:\Music\one.mp3', 180),('t2', 'D:\Music\two.mp3', 180),('t3', 'D:\Music\three.mp3', 180);
            INSERT INTO playlist_tracks(id, playlist_id, track_id, position)
            VALUES('pt1', 'playlist-1', 't1', 0);
            "#,
        )
        .unwrap();
        conn
    }

    #[test]
    fn queues_missing_deep_analysis_for_supported_stale_tracks() {
        let conn = setup_deep_db();
        let tracks = vec![
            track("t1", "D:\\Music\\one.mp3", Some(180.0)),
            track("t2", "D:\\Music\\short.mp3", Some(30.0)),
            track("t3", "D:\\Music\\clip.txt", Some(180.0)),
        ];

        let queued = queue_missing_deep_analysis_for_tracks(&conn, &tracks, false).unwrap();

        assert_eq!(queued, 1);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM deep_analysis_jobs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn playlist_mix_priority_outranks_background_priority() {
        let conn = setup_deep_db();
        let tracks = vec![track("t1", "D:\\Music\\one.mp3", Some(180.0))];

        queue_missing_deep_analysis_for_tracks_with_priority(
            &conn,
            &tracks,
            false,
            DEEP_ANALYSIS_PRIORITY_BACKGROUND,
        )
        .unwrap();
        queue_missing_deep_analysis_for_tracks(&conn, &tracks, true).unwrap();

        let priority: i64 = conn
            .query_row(
                "SELECT priority FROM deep_analysis_jobs WHERE track_id='t1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(priority, DEEP_ANALYSIS_PRIORITY_PLAYLIST_MIX);
    }

    #[test]
    fn background_queue_uses_playlist_scope_and_low_priority() {
        let conn = setup_deep_db();

        let queued =
            queue_background_deep_analysis_batch(&conn, "playlists_only", 10, None).unwrap();

        assert_eq!(queued, 1);
        let priority: i64 = conn
            .query_row(
                "SELECT priority FROM deep_analysis_jobs WHERE track_id='t1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(priority, DEEP_ANALYSIS_PRIORITY_BACKGROUND);
    }

    #[test]
    fn background_queue_limit_skips_unanalysable_tracks() {
        let conn = setup_deep_db();
        conn.execute_batch(
            "INSERT INTO tracks(id, file_path, duration, scanned_at) VALUES
               ('short', 'D:\\Music\\intro.mp3', 20, '2026-09-01 00:00:00'),
               ('opus', 'D:\\Music\\song.OPUS', 200, '2026-09-01 00:00:00');",
        )
        .unwrap();

        let queued = queue_background_deep_analysis_batch(&conn, "all_music", 1, None).unwrap();

        assert_eq!(queued, 1);
        let queued_ids: Vec<String> = conn
            .prepare("SELECT track_id FROM deep_analysis_jobs")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            queued_ids.iter().all(|id| id.starts_with('t')),
            "{queued_ids:?}"
        );
    }

    #[test]
    fn keys_from_before_the_fix_move_down_three_semitones() {
        let old = |key: &str, mode: &str, camelot: &str| KeyNeural {
            key: key.into(),
            mode: mode.into(),
            confidence: 0.8,
            camelot: Some(camelot.into()),
            method: None,
        };
        // Stored as C minor (5A) for an A minor track (8A), and so on round the wheel.
        for (stored, fixed) in [
            (old("C", "minor", "5A"), ("A", "8A")),
            (old("D#", "major", "5B"), ("C", "8B")),
            (old("A", "minor", "8A"), ("F#", "11A")),
            (old("F", "minor", "4A"), ("D", "7A")),
            (old("G#", "minor", "1A"), ("F", "4A")),
            (old("F#", "major", "2B"), ("D#", "5B")),
            (old("B", "major", "1B"), ("G#", "4B")),
            (old("E", "major", "12B"), ("C#", "3B")),
        ] {
            let got = relabel_old_key(stored);
            assert_eq!(
                (got.key.as_str(), got.camelot.as_deref()),
                (fixed.0, Some(fixed.1))
            );
        }
        let new = KeyNeural {
            method: Some("ks".into()),
            ..old("A", "minor", "8A")
        };
        assert_eq!(relabel_old_key(new).camelot.as_deref(), Some("8A"));
        assert_eq!(relabel_old_key(old("?", "minor", "13A")).camelot, None);
    }

    #[test]
    fn background_queue_limit_passes_over_tracks_past_the_length_limit() {
        let conn = setup_deep_db();
        conn.execute_batch(
            "INSERT INTO tracks(id, file_path, duration, scanned_at) VALUES
               ('long1', 'D:\\Music\\set1.flac', 4000, '2026-12-01 00:00:00'),
               ('long2', 'D:\\Music\\set2.flac', 5000, '2026-12-01 00:00:00');",
        )
        .unwrap();

        // The two long sets are the newest; the limit must not let them hold the batch.
        let queued =
            queue_background_deep_analysis_batch(&conn, "all_music", 1, Some(1800.0)).unwrap();

        assert_eq!(queued, 1);
        let queued_ids: Vec<String> = conn
            .prepare("SELECT track_id FROM deep_analysis_jobs")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            queued_ids.iter().all(|id| id.starts_with('t')),
            "{queued_ids:?}"
        );
        // Without a limit (or a higher one) they are eligible again.
        let long_queued =
            queue_background_deep_analysis_batch(&conn, "all_music", 10, Some(6000.0)).unwrap();
        assert!(long_queued >= 2);
    }

    fn job_id_for(conn: &Connection, track_id: &str) -> EntityId {
        let id: String = conn
            .query_row(
                "SELECT id FROM deep_analysis_jobs WHERE track_id=?1",
                params![track_id],
                |r| r.get(0),
            )
            .unwrap();
        coerce_entity_id(&id)
    }

    fn job_status_and_attempts(conn: &Connection, track_id: &str) -> (String, i64) {
        conn.query_row(
            "SELECT status, attempts FROM deep_analysis_jobs WHERE track_id=?1",
            params![track_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    }

    #[test]
    fn background_sweep_gives_up_on_a_track_after_max_failures() {
        let conn = setup_deep_db();
        queue_background_deep_analysis_batch(&conn, "all_music", 10, None).unwrap();
        let t1 = job_id_for(&conn, "t1");
        for expected in 1..=DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS {
            assert_eq!(
                fail_deep_analysis_job(&conn, &t1, "boom").unwrap(),
                expected
            );
        }
        fail_deep_analysis_job(&conn, &job_id_for(&conn, "t2"), "boom").unwrap();
        fail_deep_analysis_job(&conn, &job_id_for(&conn, "t3"), "boom").unwrap();

        queue_background_deep_analysis_batch(&conn, "all_music", 10, None).unwrap();

        assert_eq!(job_status_and_attempts(&conn, "t1").0, "failed");
        assert_eq!(job_status_and_attempts(&conn, "t2"), ("pending".into(), 1));
        assert_eq!(job_status_and_attempts(&conn, "t3"), ("pending".into(), 1));
    }

    #[test]
    fn background_sweep_retries_a_given_up_track_once_its_file_changes() {
        let conn = setup_deep_db();
        queue_background_deep_analysis_batch(&conn, "all_music", 10, None).unwrap();
        let t1 = job_id_for(&conn, "t1");
        for _ in 0..DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS {
            fail_deep_analysis_job(&conn, &t1, "boom").unwrap();
        }
        conn.execute("UPDATE tracks SET file_size=5678 WHERE id='t1'", [])
            .unwrap();

        queue_background_deep_analysis_batch(&conn, "all_music", 10, None).unwrap();

        assert_eq!(job_status_and_attempts(&conn, "t1"), ("pending".into(), 0));
    }

    #[test]
    fn remaining_count_follows_the_background_batches_rules() {
        let conn = setup_deep_db();
        conn.execute_batch(
            "INSERT INTO tracks(id, file_path, duration) VALUES
               ('short', 'D:\\Music\\jingle.mp3', 30),
               ('text', 'D:\\Music\\notes.txt', 180),
               ('set', 'D:\\Music\\set.flac', 4000);",
        )
        .unwrap();
        let remaining = |mode: &str, max: Option<f64>| {
            count_background_deep_analysis_remaining(&conn, mode, max).unwrap()
        };
        assert_eq!(remaining("off", None), None);
        // t1–t3 and the long set; never the jingle or the text file.
        assert_eq!(remaining("all_music", None), Some(4));
        assert_eq!(remaining("all_music", Some(900.0)), Some(3));
        assert_eq!(remaining("playlists_only", Some(900.0)), Some(1));

        // Queued tracks are still to do; done and given-up ones are not.
        queue_background_deep_analysis_batch(&conn, "all_music", 10, Some(900.0)).unwrap();
        assert_eq!(remaining("all_music", Some(900.0)), Some(3));
        for _ in 0..DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS {
            fail_deep_analysis_job(&conn, &job_id_for(&conn, "t1"), "boom").unwrap();
        }
        conn.execute_batch(
            "INSERT INTO track_deep_analysis(track_id, analysis_version, file_fingerprint)
             SELECT t.id, 1, t.file_path || '|' || COALESCE(t.file_size, -1) || '|' || COALESCE(t.scanned_at, '')
             FROM tracks t WHERE t.id = 't2';",
        )
        .unwrap();
        assert_eq!(remaining("all_music", Some(900.0)), Some(1));
    }

    #[test]
    fn analyse_all_still_retries_a_given_up_track() {
        let conn = setup_deep_db();
        queue_background_deep_analysis_batch(&conn, "all_music", 10, None).unwrap();
        let t1 = job_id_for(&conn, "t1");
        for _ in 0..DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS {
            fail_deep_analysis_job(&conn, &t1, "boom").unwrap();
        }

        queue_all_deep_analysis(&conn, false).unwrap();

        assert_eq!(job_status_and_attempts(&conn, "t1").0, "pending");
    }

    #[test]
    fn completing_a_job_clears_its_failure_count() {
        let conn = setup_deep_db();
        queue_background_deep_analysis_batch(&conn, "all_music", 10, None).unwrap();
        let t1 = job_id_for(&conn, "t1");
        fail_deep_analysis_job(&conn, &t1, "boom").unwrap();

        complete_deep_analysis_job(&conn, &t1).unwrap();

        assert_eq!(job_status_and_attempts(&conn, "t1"), ("done".into(), 0));
    }

    #[test]
    fn paused_claim_skips_background_jobs() {
        let conn = setup_deep_db();
        queue_background_deep_analysis_batch(&conn, "playlists_only", 10, None).unwrap();

        let claimed = claim_next_deep_analysis_job_with_background(&conn, false).unwrap();

        assert!(claimed.is_none());
    }

    /// Marks every track in the fixture library as already analysed with a
    /// current version and a matching fingerprint.
    fn mark_library_analysed(conn: &Connection) {
        conn.execute_batch(
            "INSERT INTO track_deep_analysis(track_id, analysis_version, file_fingerprint)
             SELECT t.id, 1,
                    t.file_path || '|' || COALESCE(t.file_size, -1) || '|' || COALESCE(t.scanned_at, '')
             FROM tracks t;",
        )
        .unwrap();
    }

    fn pending_job_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM deep_analysis_jobs", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn library_deep_analysis_queues_nothing_when_everything_is_current() {
        let conn = setup_deep_db();
        mark_library_analysed(&conn);

        let queued = queue_library_deep_analysis(&conn, &coerce_entity_id("lib1"), false).unwrap();

        assert_eq!(queued, 0);
        assert_eq!(pending_job_count(&conn), 0);
    }

    #[test]
    fn forcing_library_deep_analysis_requeues_already_analysed_tracks() {
        // Regression: the force flag was passed to the queueing step but the
        // track query filtered analysed tracks out first, so on a fully
        // analysed library the request reached an empty list and silently
        // queued nothing. Both halves have to be driven from the same flag.
        let conn = setup_deep_db();
        mark_library_analysed(&conn);

        let queued = queue_library_deep_analysis(&conn, &coerce_entity_id("lib1"), true).unwrap();

        assert_eq!(queued, 3, "every track in the library should be re-queued");
        assert_eq!(pending_job_count(&conn), 3);
    }

    #[test]
    fn library_deep_analysis_still_picks_up_stale_tracks_without_forcing() {
        let conn = setup_deep_db();
        mark_library_analysed(&conn);
        conn.execute(
            "UPDATE track_deep_analysis SET file_fingerprint='moved' WHERE track_id='t2'",
            [],
        )
        .unwrap();

        let queued = queue_library_deep_analysis(&conn, &coerce_entity_id("lib1"), false).unwrap();

        assert_eq!(queued, 1);
        let track_id: String = conn
            .query_row("SELECT track_id FROM deep_analysis_jobs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(track_id, "t2");
    }

    #[test]
    fn queue_all_deep_analysis_queues_nothing_when_everything_is_current() {
        let conn = setup_deep_db();
        mark_library_analysed(&conn);

        let queued = queue_all_deep_analysis(&conn, false).unwrap();

        assert_eq!(queued, 0);
        assert_eq!(pending_job_count(&conn), 0);
    }

    #[test]
    fn forcing_all_deep_analysis_requeues_already_analysed_tracks() {
        let conn = setup_deep_db();
        mark_library_analysed(&conn);

        let queued = queue_all_deep_analysis(&conn, true).unwrap();

        assert_eq!(
            queued, 3,
            "every track in the collection should be re-queued"
        );
        assert_eq!(pending_job_count(&conn), 3);
    }

    #[test]
    fn queue_all_deep_analysis_still_picks_up_stale_tracks_without_forcing() {
        let conn = setup_deep_db();
        mark_library_analysed(&conn);
        conn.execute(
            "UPDATE track_deep_analysis SET file_fingerprint='moved' WHERE track_id='t2'",
            [],
        )
        .unwrap();

        let queued = queue_all_deep_analysis(&conn, false).unwrap();

        assert_eq!(queued, 1);
        let track_id: String = conn
            .query_row("SELECT track_id FROM deep_analysis_jobs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(track_id, "t2");
    }

    #[test]
    fn queue_all_deep_analysis_covers_every_library_not_just_one() {
        // The whole distinction from queue_library_deep_analysis: no library_id
        // filter at all. Add a second library with its own track and confirm a
        // force-all run reaches it too.
        let conn = setup_deep_db();
        conn.execute_batch(
            "INSERT INTO libraries(id, name) VALUES('lib2', 'Second Library');
             INSERT INTO tracks(id, library_id, file_path, duration)
             VALUES('t4', 'lib2', 'D:\\Music\\four.mp3', 200);",
        )
        .unwrap();
        mark_library_analysed(&conn); // covers t1-t4, since it selects from all tracks

        let queued = queue_all_deep_analysis(&conn, true).unwrap();

        assert_eq!(queued, 4);
        let track_ids: Vec<String> = conn
            .prepare("SELECT track_id FROM deep_analysis_jobs ORDER BY track_id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(track_ids.contains(&"t4".to_string()), "{track_ids:?}");
    }

    #[test]
    fn queue_all_deep_analysis_runs_at_background_priority() {
        // Deliberately background, not manual: this is the collection-wide
        // sibling of the periodic background sweep, not of the per-library
        // manual actions, so Pause/Resume Background has to be able to stop
        // it — a run this large needs to be pausable through the control the
        // user already knows.
        let conn = setup_deep_db();

        queue_all_deep_analysis(&conn, false).unwrap();

        let priority: i64 = conn
            .query_row("SELECT priority FROM deep_analysis_jobs LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(priority, DEEP_ANALYSIS_PRIORITY_BACKGROUND);

        let claimed_while_paused =
            claim_next_deep_analysis_job_with_background(&conn, false).unwrap();
        assert!(
            claimed_while_paused.is_none(),
            "a paused background worker must not claim a force-all job"
        );
    }

    #[test]
    fn playlist_deep_analysis_request_outranks_library_manual_work() {
        let conn = setup_deep_db();

        queue_playlist_deep_analysis(&conn, &coerce_entity_id("playlist-1"), true).unwrap();

        let priority: i64 = conn
            .query_row(
                "SELECT priority FROM deep_analysis_jobs WHERE track_id='t1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(priority, DEEP_ANALYSIS_PRIORITY_PLAYLIST_MIX);
        assert!(priority > DEEP_ANALYSIS_PRIORITY_MANUAL);
    }

    #[test]
    fn claim_floor_holds_lower_priority_jobs_until_the_tier_clears() {
        let conn = setup_deep_db();
        conn.execute_batch(
            "INSERT INTO deep_analysis_jobs(id, track_id, status, priority)
             VALUES('job-bg', 't1', 'pending', 10),('job-mix', 't2', 'pending', 90);",
        )
        .unwrap();

        let claimed = claim_next_deep_analysis_job_filtered(&conn, true, 90)
            .unwrap()
            .unwrap();
        assert_eq!(claimed.track_id, coerce_entity_id("t2"));
        assert_eq!(claimed.priority, 90);

        // Nothing else may start while the playlist tier is the running floor.
        assert!(claim_next_deep_analysis_job_filtered(&conn, true, 90)
            .unwrap()
            .is_none());
        // Without the floor the background job is claimable again.
        assert!(claim_next_deep_analysis_job_filtered(&conn, true, i64::MIN)
            .unwrap()
            .is_some());
    }

    #[test]
    fn requeue_returns_a_preempted_job_to_pending_with_its_priority() {
        let conn = setup_deep_db();
        conn.execute_batch(
            "INSERT INTO deep_analysis_jobs(id, track_id, status, priority)
             VALUES('job-bg', 't1', 'pending', 10);",
        )
        .unwrap();
        let claimed = claim_next_deep_analysis_job_filtered(&conn, true, i64::MIN)
            .unwrap()
            .unwrap();

        requeue_deep_analysis_job(&conn, &claimed.id).unwrap();

        let (status, priority, started): (String, i64, Option<String>) = conn
            .query_row(
                "SELECT status, priority, started_at FROM deep_analysis_jobs WHERE id='job-bg'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(status, "pending");
        assert_eq!(priority, 10);
        assert!(started.is_none());
    }

    #[test]
    fn max_pending_priority_reports_the_highest_waiting_tier() {
        let conn = setup_deep_db();
        assert_eq!(max_pending_deep_analysis_priority(&conn).unwrap(), None);
        conn.execute_batch(
            "INSERT INTO deep_analysis_jobs(id, track_id, status, priority)
             VALUES('job-bg', 't1', 'pending', 10),
                   ('job-mix', 't2', 'pending', 90),
                   ('job-run', 't3', 'running', 95);",
        )
        .unwrap();

        assert_eq!(max_pending_deep_analysis_priority(&conn).unwrap(), Some(90));
    }

    #[test]
    fn counts_ready_deep_analysis_rows() {
        let conn = setup_deep_db();
        conn.execute(
            "INSERT INTO track_deep_analysis(track_id, analysis_version, file_fingerprint)
             VALUES('t1', 1, 'x')",
            [],
        )
        .unwrap();

        let ready = count_deep_analysis_ready(
            &conn,
            &[
                EntityId::Str("t1".to_string()),
                EntityId::Str("t2".to_string()),
            ],
        )
        .unwrap();

        assert_eq!(ready, 1);
    }

    #[test]
    fn playlist_progress_counts_cached_real_and_fallback_rows() {
        let conn = setup_deep_db();
        conn.execute_batch(
            r#"
            INSERT INTO playlist_tracks(id, playlist_id, track_id, position)
            VALUES('pt2', 'playlist-1', 't2', 1);
            INSERT INTO track_deep_analysis(track_id, analysis_version, file_fingerprint, confidence)
            VALUES('t1', 1, 'fp-real', 0.82),
                  ('t2', 1, 'fp-fallback', 0.2);
            INSERT INTO deep_analysis_jobs(id, track_id, status, priority, file_fingerprint)
            VALUES('job-real', 't1', 'done', 70, 'fp-real'),
                  ('job-fallback', 't2', 'done', 70, 'fp-fallback');
            "#,
        )
        .unwrap();

        let progress =
            get_playlist_deep_analysis_progress(&conn, &EntityId::Str("playlist-1".into()))
                .unwrap();

        assert_eq!(progress.total, 2);
        assert_eq!(progress.done, 2);
        assert_eq!(progress.analyzed_cached, 2);
        assert_eq!(progress.analyzed_real, 1);
        assert_eq!(progress.analyzed_fallback, 1);
    }

    #[test]
    fn claims_and_completes_deep_analysis_job_with_uuid_track_id() {
        let conn = setup_deep_db();
        let track = track("t1", "D:\\Music\\one.mp3", Some(180.0));
        assert_eq!(
            queue_missing_deep_analysis_for_tracks(&conn, &[track], false).unwrap(),
            1
        );

        let job = claim_next_deep_analysis_job(&conn).unwrap().unwrap();

        assert_eq!(job.track_id, EntityId::Str("t1".to_string()));
        assert_eq!(job.file_path, "D:\\Music\\one.mp3");

        upsert_deep_analysis(
            &conn,
            &job.track_id,
            1,
            2,
            "htdemucs",
            false,
            &job.file_fingerprint,
            "{}",
            "[]",
            "[]",
            "[]",
            "[]",
            "[]",
            "{}",
            0.7,
            "{}",
            "[]",
            0.8,
            Some(180.0),
            123,
        )
        .unwrap();
        complete_deep_analysis_job(&conn, &job.id).unwrap();

        assert_eq!(
            count_deep_analysis_ready(&conn, &[job.track_id]).unwrap(),
            1
        );
        let status = get_deep_analysis_queue_status(&conn).unwrap();
        assert_eq!(status.done, 1);
    }

    #[test]
    fn deep_analysis_queue_status_counts_skipped_jobs() {
        let conn = setup_deep_db();
        conn.execute(
            "INSERT INTO deep_analysis_jobs(track_id, status, priority, file_fingerprint)
             VALUES('track-skipped','skipped',0,'fp')",
            [],
        )
        .unwrap();

        let status = get_deep_analysis_queue_status(&conn).unwrap();

        assert_eq!(status.skipped, 1);
    }

    #[test]
    fn deep_analysis_cache_status_estimates_payload_bytes() {
        let conn = setup_deep_db();
        conn.execute(
            "INSERT INTO track_deep_analysis(
               track_id, analysis_version, file_fingerprint, stem_feature_json,
               vocal_windows_json, drum_windows_json, intro_outro_refined_json,
               transition_hints_json, feature_size_bytes, created_at
             ) VALUES('track-1',1,'fp','{}','[]','[]','{}','{}',10,'2026-05-26 10:00:00')",
            [],
        )
        .unwrap();

        let status = get_deep_analysis_cache_status(&conn).unwrap();

        assert_eq!(status.analyzed_tracks, 1);
        assert!(status.estimated_bytes > 0);
        assert_eq!(
            status.newest_created_at.as_deref(),
            Some("2026-05-26 10:00:00")
        );
    }

    #[test]
    fn upsert_deep_analysis_stores_schema_v2_compact_features() {
        let conn = setup_deep_db();

        upsert_deep_analysis(
            &conn,
            &EntityId::Str("t1".to_string()),
            1,
            2,
            "htdemucs",
            true,
            "fp",
            r#"{"energy":[0.1]}"#,
            r#"[{"start":1,"end":2}]"#,
            "[]",
            r#"[{"start":3,"end":4}]"#,
            r#"[{"kind":"intro","start":0,"end":16}]"#,
            "[0,16,32]",
            "{}",
            0.7,
            "{}",
            r#"[{"role":"intro","start":0,"end":16,"score":0.8}]"#,
            0.9,
            Some(180.0),
            123,
        )
        .unwrap();

        let row = get_deep_analysis_for_track(&conn, &EntityId::Str("t1".to_string()))
            .unwrap()
            .unwrap();

        assert_eq!(row.analysis_schema_version, 2);
        assert_eq!(row.bass_windows_json, r#"[{"start":3,"end":4}]"#);
        assert_eq!(row.section_json, r#"[{"kind":"intro","start":0,"end":16}]"#);
        assert_eq!(row.phrase_boundaries_json, "[0,16,32]");
        assert_eq!(row.confidence, 0.9);
        assert!(row.feature_size_bytes > 0);
        assert_eq!(row.source_duration_sec, Some(180.0));
        assert!(row.last_used_at.is_some());
    }

    #[test]
    fn upsert_deep_analysis_rejects_oversized_feature_payloads() {
        let conn = setup_deep_db();
        let oversized = format!(
            r#"{{"blob":"{}"}}"#,
            "x".repeat(MAX_DEEP_ANALYSIS_FEATURE_BYTES)
        );

        let result = upsert_deep_analysis(
            &conn,
            &EntityId::Str("t1".to_string()),
            1,
            2,
            "htdemucs",
            false,
            "fp",
            &oversized,
            "[]",
            "[]",
            "[]",
            "[]",
            "[]",
            "{}",
            0.5,
            "{}",
            "[]",
            0.5,
            Some(180.0),
            10,
        );

        assert!(result.is_err());
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM track_deep_analysis", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn sonic_fingerprint_returns_none_for_unanalyzed_track() {
        let conn = setup_deep_db();
        let track_id = EntityId::Str("t1".to_string());
        let result = get_track_sonic_fingerprint(&conn, &track_id).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn sonic_fingerprint_returns_row_with_bpm_join() {
        let conn = setup_deep_db();
        // Give t1 a BPM value
        conn.execute("UPDATE tracks SET bpm_detected=128.5 WHERE id='t1'", [])
            .unwrap();
        conn.execute(
            "INSERT INTO track_deep_analysis(
               track_id, analysis_version, analysis_schema_version, file_fingerprint,
               energy_score_refined, confidence, source_duration_sec,
               section_json, vocal_windows_json, drum_windows_json, bass_windows_json,
               transition_windows_json, intro_outro_refined_json, phrase_boundaries_json
             ) VALUES('t1', 1, 2, 'fp1', 0.75, 0.88, 180.0,
               '[{\"kind\":\"intro\"}]', '[{\"start\":0}]', '[]', '[]', '[]', '{}', '[]')",
            [],
        )
        .unwrap();
        let track_id = EntityId::Str("t1".to_string());
        let row = get_track_sonic_fingerprint(&conn, &track_id)
            .unwrap()
            .expect("should have a row");
        assert_eq!(row.track_id, "t1");
        assert!((row.bpm_detected.unwrap() - 128.5).abs() < 0.01);
        assert!((row.energy_score_refined - 0.75).abs() < 0.01);
        assert!((row.confidence - 0.88).abs() < 0.01);
        assert_eq!(row.analysis_schema_version, 2);
        assert!(row.section_json.contains("intro"));
    }

    #[test]
    fn sonic_fingerprint_returns_none_for_unknown_track_id() {
        let conn = setup_deep_db();
        let track_id = EntityId::Str("does-not-exist".to_string());
        let result = get_track_sonic_fingerprint(&conn, &track_id).unwrap();
        assert!(result.is_none());
    }

    fn setup_mix_jobs_db() -> Connection {
        let conn = setup_deep_db();
        conn.execute_batch(
            r#"
            ALTER TABLE playlists ADD COLUMN user_id TEXT;
            ALTER TABLE playlists ADD COLUMN kind TEXT NOT NULL DEFAULT 'manual';
            UPDATE playlists SET user_id = 'user-1';
            INSERT INTO playlist_tracks(id, playlist_id, track_id, position)
            VALUES('pt2', 'playlist-1', 't2', 1);
            CREATE TABLE mix_jobs(
              id TEXT PRIMARY KEY,
              playlist_id TEXT,
              user_id TEXT,
              status TEXT,
              progress_percent INTEGER,
              current_step TEXT,
              default_crossfade_sec INTEGER,
              mix_style TEXT,
              mix_quality TEXT,
              order_mode TEXT,
              cancel_requested INTEGER,
              requested_name TEXT
            );
            "#,
        )
        .unwrap();
        ensure_mix_output_format_column(&conn).unwrap();
        ensure_mix_output_format_column(&conn).unwrap();
        conn
    }

    #[test]
    fn enqueue_mix_job_persists_long_build_45s_crossfade_unclamped() {
        // Regression: enqueue_mix_job used to clamp crossfade_sec to a max of 20,
        // silently truncating the UI's 45s "long build" blend option before it
        // ever reached the renderer (which already supports up to 60s).
        let conn = setup_mix_jobs_db();
        let job_id = enqueue_mix_job(
            &conn,
            &EntityId::Str("playlist-1".into()),
            &EntityId::Str("user-1".into()),
            45,
            "long_build",
            "high_quality",
            "mp3",
            "style",
            None,
        )
        .unwrap();
        let stored: i64 = conn
            .query_row(
                "SELECT default_crossfade_sec FROM mix_jobs WHERE id=?1",
                params![job_id.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, 45);
    }

    #[test]
    fn enqueue_mix_job_clamps_crossfade_to_four_to_sixty_range() {
        let conn = setup_mix_jobs_db();
        let job_id = enqueue_mix_job(
            &conn,
            &EntityId::Str("playlist-1".into()),
            &EntityId::Str("user-1".into()),
            9999,
            "club_blend",
            "standard",
            "mp3",
            "playlist",
            None,
        )
        .unwrap();
        let stored: i64 = conn
            .query_row(
                "SELECT default_crossfade_sec FROM mix_jobs WHERE id=?1",
                params![job_id.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, 60);
    }

    #[test]
    fn enqueue_mix_job_whitelists_order_mode() {
        let conn = setup_mix_jobs_db();
        let job_id = enqueue_mix_job(
            &conn,
            &EntityId::Str("playlist-1".into()),
            &EntityId::Str("user-1".into()),
            8,
            "club_blend",
            "standard",
            "mp3",
            "bogus",
            Some("My Mix"),
        )
        .unwrap();
        let stored: String = conn
            .query_row(
                "SELECT order_mode FROM mix_jobs WHERE id=?1",
                params![job_id.to_string()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, "style");
    }

    #[test]
    fn enqueue_mix_job_stores_flac_when_asked_and_mp3_otherwise() {
        let conn = setup_mix_jobs_db();
        for (asked, stored) in [
            ("flac", "flac"),
            ("FLAC", "flac"),
            ("mp3", "mp3"),
            ("wav", "mp3"),
            ("", "mp3"),
        ] {
            let job_id = enqueue_mix_job(
                &conn,
                &EntityId::Str("playlist-1".into()),
                &EntityId::Str("user-1".into()),
                8,
                "club_blend",
                "standard",
                asked,
                "style",
                None,
            )
            .unwrap();
            let format: String = conn
                .query_row(
                    "SELECT output_format FROM mix_jobs WHERE id=?1",
                    params![job_id.to_string()],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(format, stored, "{asked}");
        }
    }

    /// A fresh database gets `mix_jobs.output_format`, and a mix output's stored format follows its file.
    #[test]
    fn mix_outputs_store_the_format_of_their_file() {
        let dir = std::env::temp_dir().join(format!("mix-output-format-test-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::init_db(&dir).unwrap().connection;
        assert!(crate::column_exists(&conn, "mix_jobs", "output_format").unwrap());
        conn.execute_batch(
            "INSERT INTO users(id, username) VALUES('user-1', 'tester');
             INSERT INTO playlists(id, name, user_id) VALUES('playlist-1', 'Road Trip', 'user-1');",
        )
        .unwrap();
        let user = EntityId::Str("user-1".into());
        let playlist = EntityId::Str("playlist-1".into());
        for (n, (file, expected)) in [("mix.flac", "flac"), ("mix.mp3", "mp3"), ("mix", "mp3")]
            .into_iter()
            .enumerate()
        {
            let job = EntityId::Str(format!("job-{n}"));
            conn.execute(
                "INSERT INTO mix_jobs(id, playlist_id, user_id, status) VALUES(?1, 'playlist-1', 'user-1', 'done')",
                params![job.to_string()],
            )
            .unwrap();
            let id = create_mix_output(
                &conn,
                &job,
                &playlist,
                &user,
                file,
                file,
                "Mix",
                None,
                "Road Trip",
                60.0,
                10,
            )
            .unwrap();
            let format: String = conn
                .query_row(
                    "SELECT format FROM mix_outputs WHERE id=?1",
                    params![id.to_string()],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(format, expected, "{file}");
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Regression for §4.2.1 (wip/boogiemix-story-timeline-plan.md):
    /// deleting a mix output used to leave its `mix_jobs` row — and, via
    /// that row's own cascades, `mix_transitions`/`mix_job_logs` — orphaned
    /// forever. Needs the real schema (for the cascade FKs), so this uses
    /// `init_db` rather than the hand-rolled fixtures above.
    #[test]
    fn delete_mix_output_also_removes_its_job_transitions_and_logs() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("delete-mix-output-test-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::init_db(&dir).unwrap().connection;

        conn.execute(
            "INSERT INTO users(id, username) VALUES('user-1', 'tester')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mix_jobs(id, playlist_id, user_id, status) \
             VALUES('job-1', NULL, 'user-1', 'completed')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name) \
             VALUES('output-1', 'job-1', NULL, 'user-1', '/tmp/mix.mp3', 'mix.mp3')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mix_transitions(job_id, step_index, from_track_id, to_track_id) \
             VALUES('job-1', 0, 't1', 't2')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mix_job_logs(job_id, level, message) VALUES('job-1', 'info', 'started')",
            [],
        )
        .unwrap();

        let deleted = delete_mix_output(
            &conn,
            &EntityId::Str("output-1".into()),
            &EntityId::Str("user-1".into()),
        )
        .unwrap();
        assert_eq!(deleted, Some("/tmp/mix.mp3".to_string()));

        let jobs: i64 = conn
            .query_row("SELECT COUNT(*) FROM mix_jobs", [], |r| r.get(0))
            .unwrap();
        let transitions: i64 = conn
            .query_row("SELECT COUNT(*) FROM mix_transitions", [], |r| r.get(0))
            .unwrap();
        let logs: i64 = conn
            .query_row("SELECT COUNT(*) FROM mix_job_logs", [], |r| r.get(0))
            .unwrap();
        let outputs: i64 = conn
            .query_row("SELECT COUNT(*) FROM mix_outputs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(jobs, 0, "the job row must be cleaned up, not orphaned");
        assert_eq!(transitions, 0, "cascades off mix_jobs.id");
        assert_eq!(logs, 0, "cascades off mix_jobs.id");
        assert_eq!(outputs, 0);
    }

    #[test]
    fn delete_mix_output_returns_none_for_an_unknown_output() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("delete-mix-output-missing-test-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::init_db(&dir).unwrap().connection;
        let deleted = delete_mix_output(
            &conn,
            &EntityId::Str("does-not-exist".into()),
            &EntityId::Str("user-1".into()),
        )
        .unwrap();
        assert_eq!(deleted, None);
    }

    /// Common fixture for the `mix_output_tracks` tests below: a user, one
    /// completed job+output, and one library track/album so
    /// `load_track_album_info` has something real to resolve.
    fn setup_mix_output_tracks_db(dir_suffix: &str) -> (Connection, EntityId) {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("mix-output-tracks-test-{dir_suffix}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::init_db(&dir).unwrap().connection;

        conn.execute(
            "INSERT INTO users(id, username) VALUES('user-1', 'tester')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO libraries(id, path, name) VALUES('lib-1', '/music', 'Lib')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO albums(id, title, artist_id) VALUES('album-1', 'Album One', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id, library_id, title, file_path, album_id) \
             VALUES('t1', 'lib-1', 'Song One', '/music/one.mp3', 'album-1')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mix_jobs(id, playlist_id, user_id, status) \
             VALUES('job-1', NULL, 'user-1', 'completed')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name) \
             VALUES('output-1', 'job-1', NULL, 'user-1', '/tmp/mix.mp3', 'mix.mp3')",
            [],
        )
        .unwrap();
        (conn, EntityId::Str("output-1".into()))
    }

    fn sample_output_track_row(step_index: i64, track_id: &str) -> MixOutputTrackRow {
        MixOutputTrackRow {
            step_index,
            track_id: Some(EntityId::Str(track_id.to_string())),
            album_id: Some(EntityId::Str("album-1".to_string())),
            title: "Song One".to_string(),
            artist_name: "Artist One".to_string(),
            album_name: "Album One".to_string(),
            track_duration_sec: 240.0,
            bpm: Some(124.0),
            key_estimate: Some("8A".to_string()),
            output_start_sec: step_index as f64 * 200.0,
            output_end_sec: step_index as f64 * 200.0 + 220.0,
            source_trim_start_sec: 0.0,
            source_trim_end_sec: 240.0,
            crossfade_in_sec: if step_index > 0 { 8.0 } else { 0.0 },
            crossfade_out_sec: 8.0,
            transition_out_kind: Some("beatmatch".to_string()),
            transition_out_confidence: None,
            transition_out_phrase_aligned: true,
            transition_out_reason: Some("deep:club_blend|kind:beatmatch".to_string()),
            waveform_peaks_json: Some("[0.1,0.2,0.3]".to_string()),
            energy_curve_json: None,
            section_markers_json: None,
        }
    }

    #[test]
    fn persist_and_get_mix_output_tracks_round_trips_every_field() {
        let (conn, output_id) = setup_mix_output_tracks_db("round-trip");
        let rows = vec![
            sample_output_track_row(0, "t1"),
            sample_output_track_row(1, "t2"),
        ];
        persist_mix_output_tracks(&conn, &output_id, &rows).unwrap();

        let loaded = get_mix_output_tracks(&conn, &output_id).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].step_index, 0);
        assert_eq!(loaded[1].step_index, 1);
        assert_eq!(loaded[0].track_id, Some(EntityId::Str("t1".to_string())));
        assert_eq!(
            loaded[0].album_id,
            Some(EntityId::Str("album-1".to_string()))
        );
        assert_eq!(loaded[0].title, "Song One");
        assert_eq!(loaded[0].bpm, Some(124.0));
        assert_eq!(loaded[0].key_estimate.as_deref(), Some("8A"));
        assert_eq!(loaded[0].output_end_sec, 220.0);
        assert_eq!(loaded[0].crossfade_in_sec, 0.0);
        assert_eq!(loaded[1].crossfade_in_sec, 8.0);
        assert!(loaded[0].transition_out_phrase_aligned);
        assert_eq!(loaded[0].transition_out_kind.as_deref(), Some("beatmatch"));
        assert_eq!(
            loaded[0].waveform_peaks_json.as_deref(),
            Some("[0.1,0.2,0.3]")
        );
        assert_eq!(loaded[0].energy_curve_json, None);
    }

    #[test]
    fn persist_mix_output_tracks_is_idempotent_not_additive() {
        let (conn, output_id) = setup_mix_output_tracks_db("idempotent");
        persist_mix_output_tracks(&conn, &output_id, &[sample_output_track_row(0, "t1")]).unwrap();
        // Re-persisting (e.g. a retried job) must replace, not append.
        persist_mix_output_tracks(&conn, &output_id, &[sample_output_track_row(0, "t1")]).unwrap();

        let loaded = get_mix_output_tracks(&conn, &output_id).unwrap();
        assert_eq!(
            loaded.len(),
            1,
            "re-persisting must replace, not duplicate, rows"
        );
    }

    #[test]
    fn get_mix_output_tracks_is_empty_for_a_legacy_output_with_no_snapshot() {
        let (conn, output_id) = setup_mix_output_tracks_db("legacy");
        let loaded = get_mix_output_tracks(&conn, &output_id).unwrap();
        assert!(
            loaded.is_empty(),
            "no rows persisted yet must read back as empty, not an error"
        );
    }

    #[test]
    fn load_track_album_info_resolves_linked_album_and_ignores_unknown_ids() {
        let (conn, _output_id) = setup_mix_output_tracks_db("album-info");
        let ids = vec![
            EntityId::Str("t1".to_string()),
            EntityId::Str("does-not-exist".to_string()),
        ];
        let info = load_track_album_info(&conn, &ids).unwrap();
        assert_eq!(info.len(), 1, "only the real track resolves");
        let (album_id, album_name) = info.get("t1").expect("t1 present");
        assert_eq!(
            album_id.as_ref(),
            Some(&EntityId::Str("album-1".to_string()))
        );
        assert_eq!(album_name.as_deref(), Some("Album One"));
    }

    #[test]
    fn load_track_album_info_is_empty_for_an_empty_id_list() {
        let (conn, _output_id) = setup_mix_output_tracks_db("album-info-empty");
        let info = load_track_album_info(&conn, &[]).unwrap();
        assert!(info.is_empty());
    }

    /// Adds a second track + a chain of `mix_transitions` (t1 -> t2 -> t3,
    /// t3 pointing at a track id that was never inserted, simulating a
    /// since-deleted track) on top of `setup_mix_output_tracks_db`'s
    /// user/track/job/output fixture — everything the timeline
    /// reconstruction/tier tests below need.
    fn setup_timeline_db(dir_suffix: &str) -> (Connection, EntityId, EntityId) {
        let (conn, output_id) = setup_mix_output_tracks_db(dir_suffix);
        conn.execute(
            "INSERT INTO tracks(id, library_id, title, file_path, duration) \
             VALUES('t2', 'lib-1', 'Song Two', '/music/two.mp3', 200)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mix_transitions(job_id, step_index, from_track_id, to_track_id, crossfade_sec) \
             VALUES('job-1', 0, 't1', 't2', 8.0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO mix_transitions(job_id, step_index, from_track_id, to_track_id, crossfade_sec) \
             VALUES('job-1', 1, 't2', 't-deleted', 6.0)",
            [],
        )
        .unwrap();
        (conn, output_id, EntityId::Str("job-1".to_string()))
    }

    #[test]
    fn reconstruct_mix_output_tracks_chains_durations_and_flags_a_deleted_track() {
        let (conn, output_id, job_id) = setup_timeline_db("reconstruct");
        let rows = reconstruct_mix_output_tracks(&conn, &output_id, &job_id).unwrap();

        assert_eq!(rows.len(), 3, "t1, t2, and the deleted track all get a row");
        assert_eq!(rows[0].title, "Song One");
        assert_eq!(rows[0].output_start_sec, 0.0);
        assert_eq!(rows[0].track_duration_sec, 240.0, "t1's real duration");
        assert_eq!(rows[0].crossfade_out_sec, 8.0);
        // t2 starts 8s (the crossfade) before t1 would otherwise end.
        assert_eq!(rows[1].output_start_sec, 240.0 - 8.0);
        assert_eq!(rows[1].track_duration_sec, 200.0, "t2's real duration");

        let deleted = &rows[2];
        assert_eq!(
            deleted.track_id,
            Some(EntityId::Str("t-deleted".to_string()))
        );
        assert_eq!(deleted.title, "Unknown track");
        assert_eq!(
            deleted.track_duration_sec, 240.0,
            "falls back to the fixed placeholder duration, not zero/panic"
        );

        // Reconstruction persists what it built — a second read finds the
        // same rows without needing mix_transitions again.
        let persisted = get_mix_output_tracks(&conn, &output_id).unwrap();
        assert_eq!(persisted.len(), 3);
    }

    #[test]
    fn reconstruct_mix_output_tracks_is_empty_without_any_transitions() {
        let (conn, output_id) = setup_mix_output_tracks_db("reconstruct-empty");
        let rows =
            reconstruct_mix_output_tracks(&conn, &output_id, &EntityId::Str("job-1".to_string()))
                .unwrap();
        assert!(rows.is_empty());
    }

    #[test]
    fn get_mix_timeline_returns_full_tier_when_a_snapshot_already_exists() {
        let (conn, output_id) = setup_mix_output_tracks_db("timeline-full");
        persist_mix_output_tracks(&conn, &output_id, &[sample_output_track_row(0, "t1")]).unwrap();

        let timeline = get_mix_timeline(&conn, &output_id, &EntityId::Str("user-1".to_string()))
            .unwrap()
            .expect("output exists and is owned");
        assert!(timeline.available);
        assert_eq!(timeline.tier, "full");
        assert_eq!(timeline.tracks.len(), 1);
    }

    #[test]
    fn get_mix_timeline_falls_back_to_reconstructed_tier() {
        let (conn, output_id, _job_id) = setup_timeline_db("timeline-reconstructed");
        let timeline = get_mix_timeline(&conn, &output_id, &EntityId::Str("user-1".to_string()))
            .unwrap()
            .expect("output exists and is owned");
        assert!(timeline.available);
        assert_eq!(timeline.tier, "reconstructed");
        assert_eq!(timeline.tracks.len(), 3);
    }

    #[test]
    fn get_mix_timeline_is_unavailable_with_neither_snapshot_nor_transitions() {
        let (conn, output_id) = setup_mix_output_tracks_db("timeline-unavailable");
        let timeline = get_mix_timeline(&conn, &output_id, &EntityId::Str("user-1".to_string()))
            .unwrap()
            .expect("output exists and is owned");
        assert!(!timeline.available);
        assert_eq!(timeline.tier, "unavailable");
        assert!(timeline.tracks.is_empty());
    }

    #[test]
    fn get_mix_timeline_returns_none_for_an_unowned_or_missing_output() {
        let (conn, output_id) = setup_mix_output_tracks_db("timeline-unowned");
        assert!(get_mix_timeline(
            &conn,
            &output_id,
            &EntityId::Str("someone-else".to_string())
        )
        .unwrap()
        .is_none());
        assert!(get_mix_timeline(
            &conn,
            &EntityId::Str("does-not-exist".to_string()),
            &EntityId::Str("user-1".to_string())
        )
        .unwrap()
        .is_none());
    }
}
