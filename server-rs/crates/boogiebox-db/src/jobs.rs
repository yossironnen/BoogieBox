//! Defines SQLite data access and schema helpers for Jobs.

use crate::folder_scan::{parse_scopes, ScanScope, ScopeFilter};
use crate::music::{coerce_entity_id, EntityId, LibraryRow};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::Serialize;
use uuid::{NoContext, Timestamp, Uuid};

pub(crate) fn new_id() -> String {
    Uuid::new_v7(Timestamp::now(NoContext)).to_string()
}

fn id(raw: &str) -> EntityId {
    coerce_entity_id(raw)
}

fn is_unique_error(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(e, _)
            if e.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
    )
}

/// Public Job Error data shape used by BoogieBox.
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    #[error("Library name is required")]
    EmptyLibraryName,
    #[error("At least one folder is required")]
    EmptyFolders,
    #[error("Library not found")]
    LibraryNotFound,
    #[error("Folder not found")]
    FolderNotFound,
    #[error("Libraries must keep at least one folder. Remove the library instead.")]
    LastFolder,
    #[error("Library name already exists. Please choose a unique name.")]
    DuplicateLibraryName,
    #[error("This folder is already assigned to another library.")]
    DuplicateFolder,
    #[error("Job not found")]
    JobNotFound,
    #[error("Scan job not found or not active")]
    ScanJobNotActive,
    #[error("Post-scan job not found or not active")]
    PostScanJobNotActive,
    #[error("Post-scan job not found or not pending")]
    PostScanJobNotPending,
    #[error("Post-scan job not found or not retryable")]
    PostScanJobNotRetryable,
    #[error("Unsupported post-scan job type for this library: {0}")]
    UnsupportedPostScanJob(String),
    #[error("Minimum frequency is 0.5 hours (30 minutes)")]
    ScheduleTooFrequent,
    #[error("Scan job was cancelled")]
    ScanCancelled,
    #[error(transparent)]
    Db(#[from] rusqlite::Error),
}

/// Public Create Library Input data shape used by BoogieBox.
#[derive(Debug, Clone)]
pub struct CreateLibraryInput {
    /// Documents the Folders public API surface.
    pub folders: Vec<String>,
    /// Documents the Name public API surface.
    pub name: Option<String>,
    /// Documents the Library Type public API surface.
    pub library_type: Option<String>,
    /// Documents the Scanner Profile public API surface.
    pub scanner_profile: Option<String>,
    /// Documents the Metadata Mode public API surface.
    pub metadata_mode: Option<String>,
}

/// Public Scan Job Row data shape used by BoogieBox.
#[derive(Debug, Serialize)]
pub struct ScanJobRow {
    /// Documents the Id public API surface.
    pub id: EntityId,
    /// Documents the Library Id public API surface.
    pub library_id: EntityId,
    /// Documents the Status public API surface.
    pub status: String,
    /// Documents the Created At public API surface.
    pub created_at: Option<String>,
    /// Documents the Updated At public API surface.
    pub updated_at: Option<String>,
    /// Documents the Started At public API surface.
    pub started_at: Option<String>,
    /// Documents the Finished At public API surface.
    pub finished_at: Option<String>,
    /// Documents the Files Found public API surface.
    pub files_found: i64,
    /// Documents the Files Scanned public API surface.
    pub files_scanned: i64,
    /// Documents the Errors public API surface.
    pub errors: i64,
    /// Documents the Error Log public API surface.
    pub error_log: Option<String>,
}

/// Public Scan Job Detail data shape used by BoogieBox.
#[derive(Debug, Serialize)]
pub struct ScanJobDetail {
    #[serde(flatten)]
    pub job: ScanJobRow,
    /// Documents the Queue Position public API surface.
    pub queue_position: Option<i64>,
    /// Documents the Running Job public API surface.
    pub running_job: Option<RunningJobRow>,
}

/// Public Running Job Row data shape used by BoogieBox.
#[derive(Debug, Serialize)]
pub struct RunningJobRow {
    /// Documents the Id public API surface.
    pub id: EntityId,
    /// Documents the Library Id public API surface.
    pub library_id: EntityId,
    /// Documents the Started At public API surface.
    pub started_at: Option<String>,
    /// Documents the Library Name public API surface.
    pub library_name: String,
}

/// Public Schedule Row data shape used by BoogieBox.
#[derive(Debug, Serialize)]
pub struct ScheduleRow {
    /// Documents the Id public API surface.
    pub id: EntityId,
    /// Documents the Library Id public API surface.
    pub library_id: EntityId,
    /// Documents the Enabled public API surface.
    pub enabled: i64,
    /// Documents the Frequency Hours public API surface.
    pub frequency_hours: f64,
    /// Documents the Last Run public API surface.
    pub last_run: Option<String>,
    /// Documents the Next Run public API surface.
    pub next_run: Option<String>,
    /// Documents the Created At public API surface.
    pub created_at: Option<String>,
    /// Documents the Updated At public API surface.
    pub updated_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library_path: Option<String>,
}

/// Public Queue Snapshot data shape used by BoogieBox.
#[derive(Debug, Serialize)]
pub struct QueueSnapshot {
    /// Documents the Fetched At public API surface.
    pub fetched_at: String,
    /// Documents the Queues public API surface.
    pub queues: QueueGroups,
}

/// Public Queue Groups data shape used by BoogieBox.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueGroups {
    /// Documents the Scan public API surface.
    pub scan: Vec<QueueRow>,
    /// Documents the Post Scan public API surface.
    pub post_scan: Vec<QueueRow>,
    /// Documents the Mix public API surface.
    pub mix: Vec<QueueRow>,
    /// Documents the Deep Analysis public API surface.
    pub deep_analysis: Vec<QueueRow>,
}

/// Public Queue Row data shape used by BoogieBox.
#[derive(Debug, Serialize)]
pub struct QueueRow {
    /// Documents the Id public API surface.
    pub id: EntityId,
    /// Documents the Status public API surface.
    pub status: String,
    /// Documents the Library Id public API surface.
    pub library_id: Option<EntityId>,
    /// Documents the Library Name public API surface.
    pub library_name: Option<String>,
    /// Documents the Job Type public API surface.
    pub job_type: Option<String>,
    /// Documents the Files Scanned public API surface.
    pub files_scanned: Option<i64>,
    /// Documents the Files Found public API surface.
    pub files_found: Option<i64>,
    /// Documents the Errors public API surface.
    pub errors: Option<i64>,
    /// Documents the Started At public API surface.
    pub started_at: Option<String>,
    /// Documents the Finished At public API surface.
    pub finished_at: Option<String>,
    /// Documents the Heartbeat At public API surface.
    pub heartbeat_at: Option<String>,
    /// Documents the Current Step public API surface.
    pub current_step: Option<String>,
    /// Documents the Playlist Name public API surface.
    pub playlist_name: Option<String>,
    /// Documents the Track Title public API surface.
    pub track_title: Option<String>,
    /// Documents the Error Message public API surface.
    pub error_message: Option<String>,
}

/// Public Claimed Scan Job data shape used by BoogieBox.
#[derive(Debug, Clone)]
pub struct ClaimedScanJob {
    /// Documents the Job Id public API surface.
    pub job_id: EntityId,
    /// Documents the Library Id public API surface.
    pub library_id: EntityId,
    /// Documents the Library Type public API surface.
    pub library_type: String,
    /// Documents the Folders public API surface.
    pub folders: Vec<String>,
    /// The folders this scan is limited to; `None` scans the whole library.
    pub scopes: Option<Vec<ScanScope>>,
}

/// Public Post Scan Lane data shape used by BoogieBox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostScanLane {
    Music,
}

const MUSIC_POST_SCAN_JOB_TYPES: &[&str] = &[
    "refresh_library_mappings",
    "cache_album_images",
    "cache_artist_images",
    "enrich_artist_external_ids",
    "warm_track_lyrics",
    // No longer queued (album details run in the metadata scheduler); kept so jobs from older builds finish.
    "sync_discogs_album_metadata",
];

/// Public Claimed Post Scan Job data shape used by BoogieBox.
#[derive(Debug, Clone)]
pub struct ClaimedPostScanJob {
    /// Documents the Job Id public API surface.
    pub job_id: EntityId,
    /// Documents the Library Id public API surface.
    pub library_id: EntityId,
    /// Documents the Job Type public API surface.
    pub job_type: String,
    /// Documents the Payload public API surface.
    pub payload: Option<String>,
}

/// MusicBrainz ids a file's tags carry (Picard and other taggers), lower-case UUIDs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MusicBrainzIds {
    /// The track artist, only when the tag names exactly one artist (a "feat." credit lists several).
    pub artist: Option<String>,
    /// The album artist, only when the tag names exactly one.
    pub album_artist: Option<String>,
    /// The release group (the album across its editions).
    pub release_group: Option<String>,
    /// The release (one edition).
    pub release: Option<String>,
    /// The recording (the song as recorded).
    pub recording: Option<String>,
}

/// Public Scanned Track Input data shape used by BoogieBox.
#[derive(Debug, Clone)]
pub struct ScannedTrackInput {
    /// Documents the Library Id public API surface.
    pub library_id: EntityId,
    /// Documents the File Path public API surface.
    pub file_path: String,
    /// Documents the File Name public API surface.
    pub file_name: String,
    /// Documents the File Size public API surface.
    pub file_size: i64,
    /// Documents the Format public API surface.
    pub format: String,
    /// Documents the Title public API surface.
    pub title: String,
    /// Documents the Artist public API surface.
    pub artist: String,
    /// Documents the Album public API surface.
    pub album: String,
    /// Documents the Album Artist public API surface.
    pub album_artist: String,
    /// Documents the Genre public API surface.
    pub genre: String,
    /// Documents the Composer public API surface.
    pub composer: String,
    /// Documents the Track Number public API surface.
    pub track_number: Option<i64>,
    /// Documents the Disc Number public API surface.
    pub disc_number: Option<i64>,
    /// Documents the Year public API surface.
    pub year: Option<i64>,
    /// Documents the Comment public API surface.
    pub comment: Option<String>,
    /// Documents the Bpm public API surface.
    pub bpm: Option<i64>,
    /// Documents the Duration public API surface.
    pub duration: f64,
    /// Documents the Bitrate public API surface.
    pub bitrate: Option<i64>,
    /// Documents the Sample Rate public API surface.
    pub sample_rate: Option<i64>,
    /// Documents the Channels public API surface.
    pub channels: Option<i64>,
    /// Source bit depth for lossless formats (FLAC, WAV, AIFF, ALAC); `None` for lossy files.
    pub bits_per_sample: Option<i64>,
    /// ReplayGain values from the file's tags, if it has any.
    pub loudness: Option<crate::loudness::LoudnessTags>,
    /// MusicBrainz ids from the file's tags.
    pub musicbrainz: MusicBrainzIds,
    /// Artist lists and role tags for multi-artist credits (`artist` holds the credit text as tagged).
    pub credits: crate::credits::CreditTags,
    /// Version tag and original year (album editions, ADR-0013).
    pub edition: crate::editions::EditionTags,
}

/// Documents the Create Library public API surface.
pub fn create_library(
    conn: &Connection,
    input: CreateLibraryInput,
) -> Result<LibraryRow, JobError> {
    let folders = normalize_folders(input.folders);
    if folders.is_empty() {
        return Err(JobError::EmptyFolders);
    }
    let primary_path = folders[0].clone();
    let name = normalize_library_name(
        input
            .name
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| path_display_name(&primary_path)),
    );
    if name.is_empty() {
        return Err(JobError::EmptyLibraryName);
    }
    if is_library_name_taken(conn, &name, None)? {
        return Err(JobError::DuplicateLibraryName);
    }

    let library_id = new_id();
    let library_type = parse_library_type(input.library_type.as_deref());
    let scanner_profile = defaulted(input.scanner_profile.as_deref(), "default");
    let metadata_mode = defaulted(input.metadata_mode.as_deref(), "path_only");
    conn.execute(
        "INSERT INTO libraries(id, path, name, library_type, scanner_profile, metadata_mode)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            library_id,
            primary_path,
            name,
            library_type,
            scanner_profile,
            metadata_mode
        ],
    )
    .map_err(|err| {
        if is_unique_error(&err) {
            JobError::DuplicateFolder
        } else {
            JobError::Db(err)
        }
    })?;

    for (position, folder) in folders.iter().enumerate() {
        insert_library_folder(conn, &id(&library_id), folder, position as i64)?;
    }
    upsert_schedule(conn, &id(&library_id), true, 24.0)?;
    get_library(conn, &id(&library_id))?.ok_or(JobError::LibraryNotFound)
}

/// Documents the Rename Library public API surface.
pub fn rename_library(
    conn: &Connection,
    library_id: &str,
    name: &str,
) -> Result<LibraryRow, JobError> {
    let library_id = id(library_id);
    let next_name = normalize_library_name(name);
    if next_name.is_empty() {
        return Err(JobError::EmptyLibraryName);
    }
    if is_library_name_taken(conn, &next_name, Some(&library_id))? {
        return Err(JobError::DuplicateLibraryName);
    }
    let changed = conn.execute(
        "UPDATE libraries SET name=?1 WHERE id=?2",
        params![next_name, library_id],
    )?;
    if changed == 0 {
        return Err(JobError::LibraryNotFound);
    }
    get_library(conn, &library_id)?.ok_or(JobError::LibraryNotFound)
}

/// Documents the Delete Library public API surface.
pub fn delete_library(conn: &Connection, library_id: &str) -> Result<(), JobError> {
    conn.execute("DELETE FROM libraries WHERE id=?1", [id(library_id)])?;
    Ok(())
}

/// Documents the Add Library Folder public API surface.
pub fn add_library_folder(
    conn: &Connection,
    library_id: &str,
    path: &str,
) -> Result<LibraryRow, JobError> {
    let library_id = id(library_id);
    let Some(_) = get_library(conn, &library_id)? else {
        return Err(JobError::LibraryNotFound);
    };
    let normalized = normalize_path(path);
    if normalized.is_empty() {
        return Err(JobError::EmptyFolders);
    }
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM library_folders WHERE library_id=?1",
        [&library_id],
        |row| row.get(0),
    )?;
    insert_library_folder(conn, &library_id, &normalized, position)?;
    get_library(conn, &library_id)?.ok_or(JobError::LibraryNotFound)
}

/// Documents the Remove Library Folder public API surface.
pub fn remove_library_folder(
    conn: &Connection,
    library_id: &str,
    folder_id: &str,
) -> Result<LibraryRow, JobError> {
    let library_id = id(library_id);
    let folder_id = id(folder_id);
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM library_folders WHERE library_id=?1",
        [&library_id],
        |row| row.get(0),
    )?;
    if count <= 1 {
        return Err(JobError::LastFolder);
    }
    let changed = conn.execute(
        "DELETE FROM library_folders WHERE id=?1 AND library_id=?2",
        params![folder_id, library_id],
    )?;
    if changed == 0 {
        return Err(JobError::FolderNotFound);
    }
    if let Some(path) = conn
        .query_row(
            "SELECT path FROM library_folders WHERE library_id=?1 ORDER BY position ASC, id ASC LIMIT 1",
            [&library_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    {
        conn.execute(
            "UPDATE libraries SET path=?1 WHERE id=?2",
            params![path, library_id],
        )?;
    }
    get_library(conn, &library_id)?.ok_or(JobError::LibraryNotFound)
}

/// Documents the Enqueue Scan Job public API surface.
pub fn enqueue_scan_job(conn: &Connection, library_id: &str) -> Result<EntityId, JobError> {
    let library_id = id(library_id);
    enqueue_scan_job_for_id(conn, &library_id)
}

fn enqueue_scan_job_for_id(conn: &Connection, library_id: &EntityId) -> Result<EntityId, JobError> {
    // A queued folder scan becomes the whole-library scan asked for here. A running one doesn't count: the
    // new job runs after it.
    conn.execute(
        "UPDATE scan_jobs SET scope_paths=NULL WHERE library_id=?1 AND status='pending'",
        [library_id],
    )?;
    let exists: Option<EntityId> = conn
        .query_row(
            "SELECT id FROM scan_jobs
             WHERE library_id=?1 AND status IN ('pending','running') AND scope_paths IS NULL
             ORDER BY id LIMIT 1",
            [library_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(existing) = exists {
        return Ok(existing);
    }
    let job_id = new_id();
    conn.execute(
        "INSERT INTO scan_jobs(id, library_id, status) VALUES(?1, ?2, 'pending')",
        params![job_id, library_id],
    )?;
    Ok(id(&job_id))
}

/// Documents the Enqueue Due Scheduled Scans public API surface.
pub fn enqueue_due_scheduled_scans(conn: &Connection) -> Result<Vec<EntityId>, JobError> {
    let due: Vec<(EntityId, f64)> = {
        let mut stmt = conn.prepare(
            "SELECT library_id, COALESCE(frequency_hours, 24)
             FROM scan_schedules
             WHERE enabled=1
               AND (next_run IS NULL OR TRIM(next_run) = '' OR datetime(next_run) <= datetime('now'))
             ORDER BY COALESCE(next_run, created_at, '') ASC, id ASC",
        )?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };

    let mut queued = Vec::new();
    for (library_id, frequency_hours) in due {
        let job_id = enqueue_scan_job_for_id(conn, &library_id)?;
        conn.execute(
            "UPDATE scan_schedules
             SET last_run=datetime('now'),
                 next_run=datetime('now', '+' || ?1 || ' hours'),
                 updated_at=datetime('now')
             WHERE library_id=?2",
            params![frequency_hours.max(0.5), library_id],
        )?;
        queued.push(job_id);
    }
    Ok(queued)
}

/// Documents the Claim Next Scan Job public API surface.
///
/// Claims whichever pending job is oldest, regardless of library. Used by the
/// background scheduler tick, where "some due library" is the point.
pub fn claim_next_scan_job(conn: &Connection) -> Result<Option<ClaimedScanJob>, JobError> {
    let Some(job_id) = conn
        .query_row(
            "SELECT id FROM scan_jobs p WHERE status='pending'
               AND NOT EXISTS (SELECT 1 FROM scan_jobs r
                                WHERE r.status='running' AND r.library_id=p.library_id)
             ORDER BY created_at ASC, id ASC LIMIT 1",
            [],
            |row| row.get::<_, EntityId>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    claim_scan_job(conn, &job_id)
}

/// Claims a specific pending scan job by id, ignoring queue order.
///
/// Used when the caller already knows which job it wants to run — e.g. a
/// user clicking "Scan" on one library. Without this, that request would go
/// through `claim_next_scan_job` instead, which claims whatever job is
/// globally oldest; if another library had an older job still pending (a due
/// schedule, a recovered stale job, etc.), the click would silently start
/// that other library's scan while the clicked library's own job sat queued
/// behind it — the requested library's scan never actually starting despite
/// the UI showing "Scanning...".
///
/// `None` also while another scan of the same library runs: two at once would prune each other's new tracks.
pub fn claim_scan_job(
    conn: &Connection,
    job_id: &EntityId,
) -> Result<Option<ClaimedScanJob>, JobError> {
    let changed = conn.execute(
        "UPDATE scan_jobs
         SET status='running', started_at=datetime('now'), updated_at=datetime('now')
         WHERE id=?1 AND status='pending'
           AND NOT EXISTS (SELECT 1 FROM scan_jobs r
                            WHERE r.status='running' AND r.library_id=scan_jobs.library_id)",
        [job_id],
    )?;
    if changed == 0 {
        return Ok(None);
    }

    let (library_id, library_type, scopes): (EntityId, String, Option<String>) = conn.query_row(
        "SELECT l.id, COALESCE(l.library_type, 'music'), sj.scope_paths
         FROM scan_jobs sj JOIN libraries l ON l.id = sj.library_id
         WHERE sj.id=?1",
        [job_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let folders = library_folder_paths(conn, &library_id)?;
    Ok(Some(ClaimedScanJob {
        job_id: job_id.clone(),
        library_id,
        library_type,
        folders,
        scopes: parse_scopes(scopes.as_deref()),
    }))
}

/// Whether a scan job still waits to run.
pub fn is_scan_pending(conn: &Connection, job_id: &EntityId) -> Result<bool, JobError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM scan_jobs WHERE id=?1 AND status='pending')",
        [job_id],
        |row| row.get(0),
    )?)
}

/// Documents the Recover Stale Scan Jobs public API surface.
pub fn recover_stale_scan_jobs(conn: &Connection, timeout_minutes: i64) -> Result<usize, JobError> {
    Ok(conn.execute(
        "UPDATE scan_jobs
         SET status='pending', started_at=NULL, updated_at=datetime('now'),
             error_log='Recovered stale scan job after missing heartbeat'
         WHERE status='running'
           AND COALESCE(updated_at, started_at, created_at) < datetime('now', ?1)",
        [format!("-{} minutes", timeout_minutes.max(1))],
    )?)
}

/// Reset all running scan jobs to pending on startup (server crash/restart recovery).
/// Documents the Reset Orphaned Scan Jobs public API surface.
pub fn reset_orphaned_scan_jobs(conn: &Connection) -> Result<usize, JobError> {
    Ok(conn.execute(
        "UPDATE scan_jobs
         SET status='pending', started_at=NULL, updated_at=datetime('now'),
             error_log='Recovered: server restarted during scan'
         WHERE status='running'",
        [],
    )?)
}

/// Reset all running post-scan jobs to failed on startup (server crash/restart recovery).
/// Documents the Reset Orphaned Post Scan Jobs public API surface.
pub fn reset_orphaned_post_scan_jobs(conn: &Connection) -> Result<usize, JobError> {
    Ok(conn.execute(
        "UPDATE post_scan_jobs
         SET status='failed', finished_at=datetime('now'),
             error_log=COALESCE(NULLIF(error_log,''),'Server restarted during post-scan job')
         WHERE status='running'",
        [],
    )?)
}

/// Documents the Update Scan Progress public API surface.
pub fn update_scan_progress(
    conn: &Connection,
    job_id: &EntityId,
    files_found: i64,
    files_scanned: i64,
    errors: i64,
) -> Result<(), JobError> {
    if is_scan_cancelled(conn, job_id)? {
        return Err(JobError::ScanCancelled);
    }
    conn.execute(
        "UPDATE scan_jobs
         SET files_found=?1, files_scanned=?2, errors=?3, updated_at=datetime('now')
         WHERE id=?4 AND status='running'",
        params![files_found, files_scanned, errors, job_id],
    )?;
    Ok(())
}

/// Documents the Is Scan Cancelled public API surface.
pub fn is_scan_cancelled(conn: &Connection, job_id: &EntityId) -> Result<bool, rusqlite::Error> {
    let status: Option<String> = conn
        .query_row(
            "SELECT status FROM scan_jobs WHERE id=?1",
            [job_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(matches!(status.as_deref(), Some("cancelled")))
}

/// Documents the Mark Scan Cancelled public API surface.
pub fn mark_scan_cancelled(
    conn: &Connection,
    job_id: &EntityId,
    message: &str,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE scan_jobs
         SET status='cancelled', finished_at=datetime('now'), updated_at=datetime('now'), error_log=?1
         WHERE id=?2",
        params![message, job_id],
    )?;
    Ok(())
}

/// Documents the Mark Scan Failed public API surface.
pub fn mark_scan_failed(
    conn: &Connection,
    job_id: &EntityId,
    message: &str,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE scan_jobs
         SET status='failed', finished_at=datetime('now'), updated_at=datetime('now'), error_log=?1
         WHERE id=?2",
        params![message, job_id],
    )?;
    Ok(())
}

/// Documents the Mark Scan Done public API surface.
pub fn mark_scan_done(
    conn: &Connection,
    job_id: &EntityId,
    library_id: &EntityId,
    files_found: i64,
    files_scanned: i64,
    errors: i64,
    error_log: Option<&str>,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE scan_jobs
         SET status='done', finished_at=datetime('now'), updated_at=datetime('now'),
             files_found=?1, files_scanned=?2, errors=?3, error_log=?4
         WHERE id=?5 AND status <> 'cancelled'",
        params![files_found, files_scanned, errors, error_log, job_id],
    )?;
    conn.execute(
        "UPDATE libraries SET last_scan=datetime('now') WHERE id=?1",
        [library_id],
    )?;
    crate::refresh_denormalized_counts(conn)?;
    crate::refresh_stats_cache(conn)?;
    Ok(())
}

/// Inserts or updates a scanned track with the default credit rules (tests and one-off callers; the scanner
/// loads the rules once per scan and calls [`upsert_scanned_track_with`]).
pub fn upsert_scanned_track(
    conn: &Connection,
    input: &ScannedTrackInput,
) -> Result<EntityId, JobError> {
    upsert_scanned_track_with(conn, input, &crate::credits::CreditContext::default())
}

/// Inserts or updates a scanned track: its credits (main, featured, roles) become `track_artists` links,
/// `tracks.artist_id` is the first main artist and `tracks.artist_credit` keeps the artist text as tagged.
pub fn upsert_scanned_track_with(
    conn: &Connection,
    input: &ScannedTrackInput,
    ctx: &crate::credits::CreditContext,
) -> Result<EntityId, JobError> {
    use crate::credits::{self, provider::LookupKind, CreditRole};
    // MusicBrainz credits cached for this recording merge in (the files win): exactly when the tags carry the
    // recording id, cautiously when a search found it.
    let stored_recording: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT musicbrainz_recording_id, musicbrainz_recording_source FROM tracks WHERE file_path=?1",
            [&input.file_path],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let recording = match (&input.musicbrainz.recording, &stored_recording) {
        (Some(id), _) => Some((id.as_str(), LookupKind::Exact)),
        (None, Some((Some(id), Some(source)))) if source == "search" => {
            Some((id.as_str(), LookupKind::Matched))
        }
        _ => None,
    };
    let file_credits = credits::track_credits(&input.artist, &input.title, &input.credits, ctx);
    let with_musicbrainz = credits::provider::with_cached_provider_credits(
        conn,
        file_credits,
        recording,
        ctx,
        &input.artist,
    )?;
    let mut track_credits = credits::resolve_credits(
        conn,
        credits::discogs::with_cached_discogs_credits(
            conn,
            with_musicbrainz,
            credits::discogs::TrackAlbum {
                album_artist: &input.album_artist,
                album: &input.album,
                title: &input.title,
            },
            ctx,
            &input.artist,
        )?,
    )?;
    let album_credits = credits::resolve_credits(
        conn,
        credits::album_credits(&input.album_artist, &input.credits, ctx),
    )?;
    let main_artist = match track_credits
        .iter()
        .find(|c| c.credit.role == CreditRole::Main)
    {
        Some(main) => main.artist_id.clone(),
        None => upsert_artist(conn, &input.artist)?,
    };
    let album_owner = album_credits
        .iter()
        .find(|c| c.credit.role == CreditRole::Main)
        .map(|c| c.credit.name.clone());
    // Which edition of the album this file is (D4): release id, else version tag.
    let edition = crate::editions::edition_key(
        input.musicbrainz.release.as_deref(),
        input.edition.version.as_deref(),
    );
    // A rescan re-derives artist/album purely from the file's raw tags, which
    // would silently undo a locked (user-edited) album/artist the moment its
    // title stops matching those tags: the track gets moved to a fresh
    // tag-matched row and the edited one, now empty, is left behind (or
    // pruned). If this file's track already belongs to a locked album/artist,
    // keep that link instead of re-resolving it from the tags.
    let existing_track: Option<(EntityId, EntityId, EntityId)> = conn
        .query_row(
            "SELECT id, artist_id, album_id FROM tracks WHERE file_path=?1",
            [&input.file_path],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;

    let (track_id, artist_id, album_id, album_locked) = match existing_track {
        Some((track_id, existing_artist_id, existing_album_id)) => {
            let artist_locked: i64 = conn
                .query_row(
                    "SELECT metadata_locked FROM artists WHERE id=?1",
                    [&existing_artist_id],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(0);
            let album_locked: i64 = conn
                .query_row(
                    "SELECT metadata_locked FROM albums WHERE id=?1",
                    [&existing_album_id],
                    |row| row.get(0),
                )
                .optional()?
                .unwrap_or(0);
            let artist_id = if artist_locked == 1 {
                // A locked (edited or merged) artist stays the main credit.
                let locked_name: String = conn.query_row(
                    "SELECT name FROM artists WHERE id=?1",
                    [&existing_artist_id],
                    |row| row.get(0),
                )?;
                track_credits.retain(|c| c.credit.role != CreditRole::Main);
                track_credits.insert(
                    0,
                    credits::ResolvedCredit {
                        credit: credits::Credit {
                            role: CreditRole::Main,
                            name: locked_name,
                            mbid: None,
                            sub_role: String::new(),
                            source: "tag",
                        },
                        artist_id: existing_artist_id.clone(),
                    },
                );
                existing_artist_id
            } else {
                main_artist
            };
            let (album_id, album_kept) = if album_locked == 1 {
                (existing_album_id, true)
            } else {
                (
                    upsert_album_owned(
                        conn,
                        &input.album,
                        &input.album_artist,
                        album_owner.as_deref(),
                        &edition,
                    )?,
                    false,
                )
            };
            (track_id, artist_id, album_id, album_kept)
        }
        None => {
            let album_id = upsert_album_owned(
                conn,
                &input.album,
                &input.album_artist,
                album_owner.as_deref(),
                &edition,
            )?;
            (EntityId::Str(new_id()), main_artist, album_id, false)
        }
    };

    conn.execute(
        "INSERT INTO tracks(
            id, library_id, artist_id, album_id, title, file_name, album_artist,
            genre, composer, duration, bitrate, sample_rate, channels,
            file_path, file_size, format,
            track_number, disc_number, year, comment, bpm, bits_per_sample,
            musicbrainz_recording_id, artist_credit, musicbrainz_recording_source, scanned_at, added_at,
            musicbrainz_release_id, album_version, original_year
         ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,
                  CASE WHEN ?23 IS NOT NULL THEN 'tag' END,datetime('now'),datetime('now'),?25,?26,?27)
         ON CONFLICT(file_path) DO UPDATE SET
            library_id=excluded.library_id,
            artist_id=excluded.artist_id,
            artist_credit=excluded.artist_credit,
            album_id=excluded.album_id,
            title=excluded.title,
            file_name=excluded.file_name,
            album_artist=excluded.album_artist,
            genre=excluded.genre,
            composer=excluded.composer,
            duration=excluded.duration,
            bitrate=excluded.bitrate,
            sample_rate=excluded.sample_rate,
            channels=excluded.channels,
            bits_per_sample=excluded.bits_per_sample,
            file_size=excluded.file_size,
            format=excluded.format,
            track_number=excluded.track_number,
            disc_number=excluded.disc_number,
            year=excluded.year,
            comment=excluded.comment,
            bpm=excluded.bpm,
            -- A tag wins; without one, an id the metadata lane found stays.
            musicbrainz_recording_id=COALESCE(excluded.musicbrainz_recording_id, tracks.musicbrainz_recording_id),
            musicbrainz_recording_source=CASE
                WHEN excluded.musicbrainz_recording_id IS NOT NULL THEN 'tag'
                ELSE tracks.musicbrainz_recording_source
            END,
            musicbrainz_release_id=excluded.musicbrainz_release_id,
            album_version=excluded.album_version,
            original_year=excluded.original_year,
            scanned_at=CASE
                WHEN tracks.file_size IS excluded.file_size THEN tracks.scanned_at
                ELSE datetime('now')
            END",
        params![
            track_id,
            input.library_id,
            artist_id,
            album_id,
            input.title,
            input.file_name,
            input.album_artist,
            input.genre,
            input.composer,
            input.duration,
            input.bitrate,
            input.sample_rate,
            input.channels,
            input.file_path,
            input.file_size,
            input.format,
            input.track_number,
            input.disc_number,
            input.year,
            input.comment,
            input.bpm,
            input.bits_per_sample,
            input.musicbrainz.recording,
            input.artist.trim(),
            input.musicbrainz.release,
            input.edition.version,
            input.edition.original_year,
        ],
    )?;
    credits::replace_track_artists(conn, &track_id, &track_credits)?;
    if !album_locked {
        credits::replace_album_artists(conn, &album_id, &album_credits)?;
    }
    record_musicbrainz_ids(conn, &artist_id, &album_id, &input.musicbrainz)?;
    // Search finds a track by every main and featured artist, not only by the credit text.
    let mut fts_artist = input.artist.trim().to_owned();
    for credit in track_credits
        .iter()
        .map(|c| &c.credit)
        .filter(|c| matches!(c.role, CreditRole::Main | CreditRole::Featured))
    {
        if !fts_artist
            .to_lowercase()
            .contains(&credit.name.to_lowercase())
        {
            fts_artist.push(' ');
            fts_artist.push_str(&credit.name);
        }
    }
    refresh_track_fts(conn, &track_id, input, &fts_artist)?;
    crate::loudness::record_scanned_tags(
        conn,
        &track_id,
        input.file_size,
        input.loudness.as_ref(),
    )?;
    Ok(track_id)
}

/// Fills the artist's and album's MusicBrainz ids from a file's tags. An id already stored is kept (the first file
/// wins; an exact-name MusicBrainz search may have set it before), and the artist's search is marked done.
fn record_musicbrainz_ids(
    conn: &Connection,
    artist_id: &EntityId,
    album_id: &EntityId,
    ids: &MusicBrainzIds,
) -> rusqlite::Result<()> {
    let set_artist = |artist: &EntityId, mbid: &str| {
        conn.execute(
            "UPDATE artists
             SET musicbrainz_artist_id = ?1, musicbrainz_identity_checked_at = datetime('now')
             WHERE id = ?2 AND musicbrainz_artist_id IS NULL",
            params![mbid, artist],
        )
    };
    if let Some(mbid) = ids.artist.as_deref() {
        set_artist(artist_id, mbid)?;
    }
    if let Some(mbid) = ids.album_artist.as_deref() {
        let owner: Option<EntityId> = conn
            .query_row(
                "SELECT artist_id FROM albums WHERE id = ?1",
                [album_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if let Some(owner) = owner {
            set_artist(&owner, mbid)?;
        }
    }
    if ids.release_group.is_some() || ids.release.is_some() {
        conn.execute(
            "UPDATE albums
             SET musicbrainz_release_group_id = COALESCE(musicbrainz_release_group_id, ?1),
                 musicbrainz_release_id = COALESCE(musicbrainz_release_id, ?2)
             WHERE id = ?3
               AND ((?1 IS NOT NULL AND musicbrainz_release_group_id IS NULL)
                 OR (?2 IS NOT NULL AND musicbrainz_release_id IS NULL))",
            params![ids.release_group, ids.release, album_id],
        )?;
    }
    Ok(())
}

/// A scan skips its prune when the tracks it would remove number more than this **and** more than
/// [`PRUNE_BRAKE_MAX_PERCENT`] of the library.
pub const PRUNE_BRAKE_MIN_TRACKS: usize = 200;
/// See [`PRUNE_BRAKE_MIN_TRACKS`].
pub const PRUNE_BRAKE_MAX_PERCENT: usize = 25;

/// What a scan's prune must not remove. Deleting a track cascades to its play history, ratings,
/// playlist entries and analysis, so anything the scan could not actually look at is kept.
#[derive(Debug, Clone)]
pub struct PruneGuard {
    /// Folders the scan could not list (unavailable library folders and unreadable subfolders),
    /// normalised with [`normalize_scan_path`]. Tracks under them are always kept.
    pub protected_prefixes: Vec<String>,
    /// Mass-removal brake floor; see [`PRUNE_BRAKE_MIN_TRACKS`].
    pub brake_min_tracks: usize,
    /// The folders a folder scan looked at; tracks elsewhere are left alone. `None` = whole library.
    pub scope: Option<ScopeFilter>,
}

impl PruneGuard {
    /// Whether the scan looked at this path at all.
    pub fn in_scope(&self, file_path: &str) -> bool {
        self.scope.as_ref().is_none_or(|s| s.covers(file_path))
    }

    /// Whether the path sits under a folder the scan could not list.
    pub fn protects(&self, file_path: &str) -> bool {
        let normalized = normalize_scan_path(file_path);
        self.protected_prefixes
            .iter()
            .any(|prefix| is_under_prefix(&normalized, prefix))
    }
}

impl Default for PruneGuard {
    fn default() -> Self {
        Self {
            scope: None,
            protected_prefixes: Vec::new(),
            brake_min_tracks: PRUNE_BRAKE_MIN_TRACKS,
        }
    }
}

/// Result of [`prune_missing_tracks`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PruneOutcome {
    /// Tracks deleted.
    pub removed: usize,
    /// Missing tracks kept because they sit under a protected folder.
    pub kept_protected: usize,
    /// Missing tracks kept because removing them would have tripped the mass-removal brake.
    pub kept_braked: usize,
    /// Tracks in the library before the prune.
    pub total: usize,
}

/// Lowercases `path` and turns it into a `/`-separated path without a trailing separator, so
/// Windows, UNC and Linux paths compare by prefix the same way the scanner's seen-set does.
pub fn normalize_scan_path(path: &str) -> String {
    let mut normalized = path.replace('\\', "/").to_ascii_lowercase();
    while normalized.len() > 1 && normalized.ends_with('/') {
        normalized.pop();
    }
    normalized
}

/// How the file system tells paths apart: case-insensitive on Windows, exact elsewhere (`Song.flac` and
/// `song.flac` are two files on Linux). Scans compare seen and stored paths by this.
pub fn scan_path_identity(path: &str) -> String {
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_owned()
    }
}

/// Points tracks whose file was renamed by case only (`song.flac` → `Song.flac`, Windows) at the new
/// spelling, so the scan updates the same row (id, ratings, plays) instead of adding a duplicate. A no-op
/// where paths are case-sensitive. Returns how many rows moved.
pub fn adopt_case_renamed_paths(
    conn: &Connection,
    library_id: &EntityId,
    scanned: &[String],
) -> Result<usize, JobError> {
    if !cfg!(windows) {
        return Ok(0);
    }
    adopt_renamed_paths_by(conn, library_id, scanned, scan_path_identity)
}

fn adopt_renamed_paths_by(
    conn: &Connection,
    library_id: &EntityId,
    scanned: &[String],
    identity: fn(&str) -> String,
) -> Result<usize, JobError> {
    let stored: Vec<String> = conn
        .prepare("SELECT file_path FROM tracks WHERE library_id=?1")?
        .query_map([library_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let exact: std::collections::HashSet<&str> = stored.iter().map(String::as_str).collect();
    // identity -> the one stored spelling (None when two stored rows share it: leave those alone).
    let mut by_identity: std::collections::HashMap<String, Option<&str>> =
        std::collections::HashMap::new();
    for path in &stored {
        by_identity
            .entry(identity(path))
            .and_modify(|slot| *slot = None)
            .or_insert(Some(path.as_str()));
    }
    let mut moved = 0;
    for new_path in scanned {
        if exact.contains(new_path.as_str()) {
            continue;
        }
        if let Some(Some(old_path)) = by_identity.get(&identity(new_path)) {
            moved += conn.execute(
                "UPDATE tracks SET file_path=?1 WHERE file_path=?2 AND library_id=?3",
                params![new_path, old_path, library_id],
            )?;
        }
    }
    Ok(moved)
}

fn is_under_prefix(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/') || prefix.ends_with('/'))
}

/// Deletes the tracks in `library_id` the scan did not see, except those `guard` protects. When
/// the remaining set trips the mass-removal brake, nothing is deleted.
pub fn prune_missing_tracks(
    conn: &Connection,
    library_id: &EntityId,
    seen_paths: &std::collections::HashSet<String>,
    guard: &PruneGuard,
) -> Result<PruneOutcome, JobError> {
    let existing: Vec<(EntityId, String, i64)> = {
        let mut stmt =
            conn.prepare("SELECT id, file_path, rowid FROM tracks WHERE library_id=?1")?;
        let rows = stmt
            .query_map([library_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    let mut outcome = PruneOutcome {
        total: existing.len(),
        ..PruneOutcome::default()
    };
    let mut doomed = Vec::new();
    for (track_id, file_path, track_rowid) in existing {
        if seen_paths.contains(&scan_path_identity(&file_path)) || !guard.in_scope(&file_path) {
            continue;
        }
        if guard.protects(&file_path) {
            outcome.kept_protected += 1;
        } else {
            doomed.push((track_id, track_rowid));
        }
    }
    if doomed.len() > guard.brake_min_tracks
        && doomed.len() * 100 > outcome.total * PRUNE_BRAKE_MAX_PERCENT
    {
        outcome.kept_braked = doomed.len();
        return Ok(outcome);
    }
    outcome.removed = delete_tracks(conn, &doomed)?;
    Ok(outcome)
}

/// Deletes `(track id, track rowid)` pairs and their FTS rows; returns how many tracks went.
pub fn delete_tracks(conn: &Connection, tracks: &[(EntityId, i64)]) -> Result<usize, JobError> {
    let mut removed = 0;
    for (track_id, track_rowid) in tracks {
        // See `refresh_track_fts`: delete by rowid, not the UNINDEXED
        // `track_id` column, to avoid a full scan of the FTS table.
        conn.execute("DELETE FROM tracks_fts WHERE rowid=?1", [track_rowid])?;
        removed += conn.execute("DELETE FROM tracks WHERE id=?1", [track_id])?;
    }
    Ok(removed)
}

/// Every track in `library_id` as `(id, rowid, file path)`, for the admin "remove missing
/// tracks" action, which checks the files without holding the database lock.
pub fn library_track_paths(
    conn: &Connection,
    library_id: &EntityId,
) -> Result<Vec<(EntityId, i64, String)>, JobError> {
    let mut stmt = conn.prepare("SELECT id, rowid, file_path FROM tracks WHERE library_id=?1")?;
    let rows = stmt
        .query_map([library_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Why the last scan kept tracks it could not find (stored in `libraries.missing_kept_reason`).
pub const MISSING_KEPT_FOLDER_UNAVAILABLE: &str = "folder_unavailable";
/// See [`MISSING_KEPT_FOLDER_UNAVAILABLE`].
pub const MISSING_KEPT_MASS_REMOVAL: &str = "mass_removal";
/// See [`MISSING_KEPT_FOLDER_UNAVAILABLE`].
pub const MISSING_KEPT_UNREADABLE_FOLDER: &str = "unreadable_folder";

/// Records how many missing tracks the last scan kept and why (`0`/`None` clears it).
pub fn set_library_missing_kept(
    conn: &Connection,
    library_id: &EntityId,
    count: usize,
    reason: Option<&str>,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE libraries SET missing_kept=?1, missing_kept_reason=?2 WHERE id=?3",
        params![count as i64, reason.filter(|_| count > 0), library_id],
    )?;
    Ok(())
}

/// Deletes albums and artists left with no tracks after a scan — e.g. the
/// stale "Singles and EPs"/"Compilations" folder-name entries a mistagging
/// bug used to create, once a rescan re-derives the real tags and moves the
/// tracks to the correct album/artist. Skips anything the user has locked
/// via metadata_locked, and skips artists that still own an album or are
/// directly credited on a track (the compilation-contributor case), even if
/// that album currently has zero tracks of its own.
pub fn prune_orphaned_music_entities(conn: &Connection) -> Result<(usize, usize), JobError> {
    let albums_pruned = conn.execute(
        "DELETE FROM albums
         WHERE metadata_locked = 0
           AND NOT EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = albums.id)",
        [],
    )?;
    // Also keeps artists credited on a track or album (featured, composer…) and combined names such as
    // "A feat. B" that carry user data, which wait in the admin review list.
    let artists_pruned = crate::credits::prune_orphan_artists(conn)?;
    Ok((albums_pruned, artists_pruned))
}

/// Documents the Enqueue Default Music Post Scan Jobs public API surface.
pub fn enqueue_default_music_post_scan_jobs(
    conn: &Connection,
    library_id: &EntityId,
) -> Result<Vec<EntityId>, JobError> {
    let mut ids = Vec::new();
    for job_type in [
        "refresh_library_mappings",
        "cache_album_images",
        "cache_artist_images",
        "enrich_artist_external_ids",
        "warm_track_lyrics",
    ] {
        ids.push(enqueue_post_scan_job_for_id(
            conn, library_id, job_type, None,
        )?);
    }
    Ok(ids)
}

/// Enqueues one idempotent external-identity backfill job for each music
/// library containing an artist with at least one missing provider ID.
pub fn enqueue_missing_artist_identity_backfill_jobs(conn: &Connection) -> Result<usize, JobError> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT l.id
         FROM libraries l
         JOIN tracks t ON t.library_id=l.id
         JOIN artists ar ON ar.id=t.artist_id
         WHERE l.library_type='music' AND (
           ar.deezer_artist_id IS NULL OR
           ar.spotify_artist_id IS NULL OR ar.discogs_artist_id IS NULL
         )
         ORDER BY l.id",
    )?;
    let library_ids: Vec<EntityId> = stmt
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for library_id in &library_ids {
        enqueue_post_scan_job_for_id(conn, library_id, "enrich_artist_external_ids", None)?;
    }
    Ok(library_ids.len())
}

/// Claims the next follow-up job, or nothing while one is running. Jobs that have not run yet go first; a job
/// put back by [`requeue_post_scan_job`] continues after them.
pub fn claim_next_post_scan_job(
    conn: &Connection,
    lane: PostScanLane,
) -> Result<Option<ClaimedPostScanJob>, JobError> {
    recover_stale_post_scan_jobs(conn, lane)?;
    if has_running_post_scan_job_in_lane(conn, lane)? {
        return Ok(None);
    }

    let job_types = runnable_post_scan_job_types(lane);
    if job_types.is_empty() {
        return Ok(None);
    }
    let placeholders = vec!["?"; job_types.len()].join(",");
    let select_sql = format!(
        "SELECT id, library_id, job_type, payload
         FROM post_scan_jobs
         WHERE status='pending' AND job_type IN ({placeholders})
         ORDER BY COALESCE(started_at, ''), id LIMIT 1"
    );
    let Some(job) = conn
        .query_row(&select_sql, params_from_iter(job_types), |row| {
            Ok(ClaimedPostScanJob {
                job_id: row.get(0)?,
                library_id: row.get(1)?,
                job_type: row.get(2)?,
                payload: row.get(3)?,
            })
        })
        .optional()?
    else {
        return Ok(None);
    };

    let changed = conn.execute(
        "UPDATE post_scan_jobs
         SET status='running', started_at=datetime('now'), heartbeat_at=datetime('now'), finished_at=NULL
         WHERE id=?1 AND status='pending'",
        [&job.job_id],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    Ok(Some(job))
}

/// Documents the Touch Post Scan Job public API surface.
pub fn touch_post_scan_job(conn: &Connection, job_id: &EntityId) -> Result<(), JobError> {
    conn.execute(
        "UPDATE post_scan_jobs SET heartbeat_at=datetime('now') WHERE id=?1 AND status='running'",
        [job_id],
    )?;
    Ok(())
}

/// Puts a running job that used up its time back in the queue. It keeps `started_at`, which places it behind
/// every job that has not run yet. Does nothing if an admin has stopped the job meanwhile.
pub fn requeue_post_scan_job(conn: &Connection, job_id: &EntityId) -> Result<(), JobError> {
    conn.execute(
        "UPDATE post_scan_jobs SET status='pending', heartbeat_at=NULL
         WHERE id=?1 AND status='running'",
        [job_id],
    )?;
    Ok(())
}

/// Documents the Mark Post Scan Done public API surface.
pub fn mark_post_scan_done(conn: &Connection, job_id: &EntityId) -> Result<(), JobError> {
    conn.execute(
        "UPDATE post_scan_jobs
         SET status='done', finished_at=datetime('now'), heartbeat_at=NULL, error_log=NULL
         WHERE id=?1",
        [job_id],
    )?;
    Ok(())
}

/// Documents the Mark Post Scan Failed public API surface.
pub fn mark_post_scan_failed(
    conn: &Connection,
    job_id: &EntityId,
    message: &str,
) -> Result<(), JobError> {
    conn.execute(
        "UPDATE post_scan_jobs
         SET status='failed', finished_at=datetime('now'), heartbeat_at=NULL, error_log=?1
         WHERE id=?2",
        params![message, job_id],
    )?;
    Ok(())
}

/// Documents the Refresh Library Entity Mappings public API surface.
pub fn refresh_library_entity_mappings(
    conn: &Connection,
    library_id: &EntityId,
) -> Result<(), JobError> {
    if table_exists(conn, "artist_libraries")? {
        conn.execute(
            "DELETE FROM artist_libraries WHERE library_id=?1",
            [library_id],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO artist_libraries(artist_id, library_id)
             SELECT DISTINCT artist_id, library_id
             FROM tracks
             WHERE library_id=?1 AND artist_id IS NOT NULL",
            [library_id],
        )?;
    }
    if table_exists(conn, "album_libraries")? {
        conn.execute(
            "DELETE FROM album_libraries WHERE library_id=?1",
            [library_id],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO album_libraries(album_id, library_id)
             SELECT DISTINCT album_id, library_id
             FROM tracks
             WHERE library_id=?1 AND album_id IS NOT NULL",
            [library_id],
        )?;
    }
    Ok(())
}

/// Documents the List Active Scan Jobs public API surface.
pub fn list_active_scan_jobs(conn: &Connection) -> Result<Vec<ScanJobRow>, rusqlite::Error> {
    scan_jobs_from_sql(
        conn,
        "SELECT id, library_id, status, created_at, updated_at, started_at, finished_at,
                COALESCE(files_found,0), COALESCE(files_scanned,0), COALESCE(errors,0), error_log
         FROM scan_jobs
         WHERE status IN ('pending', 'running')
         ORDER BY CASE status WHEN 'running' THEN 0 ELSE 1 END, started_at DESC, id DESC",
        [],
    )
}

/// Documents the Get Scan Job Detail public API surface.
pub fn get_scan_job_detail(conn: &Connection, job_id: &str) -> Result<ScanJobDetail, JobError> {
    let job_id = id(job_id);
    let job = scan_job_by_id(conn, &job_id)?.ok_or(JobError::JobNotFound)?;
    let queue_position = if job.status == "pending" {
        Some(conn.query_row(
            "SELECT COUNT(*) FROM scan_jobs
             WHERE status='pending'
               AND (COALESCE(created_at, '') < COALESCE(?1, '')
                    OR (COALESCE(created_at, '') = COALESCE(?2, '') AND id <= ?3))",
            params![job.created_at, job.created_at, job_id],
            |row| row.get(0),
        )?)
    } else {
        None
    };
    let running_job = conn
        .query_row(
            "SELECT sj.id, sj.library_id, sj.started_at, l.name
             FROM scan_jobs sj JOIN libraries l ON l.id = sj.library_id
             WHERE sj.status='running'
             ORDER BY sj.started_at ASC, sj.id ASC LIMIT 1",
            [],
            |row| {
                Ok(RunningJobRow {
                    id: row.get(0)?,
                    library_id: row.get(1)?,
                    started_at: row.get(2)?,
                    library_name: row.get(3)?,
                })
            },
        )
        .optional()?;
    Ok(ScanJobDetail {
        job,
        queue_position,
        running_job,
    })
}

/// Documents the List Library Scan Jobs public API surface.
pub fn list_library_scan_jobs(
    conn: &Connection,
    library_id: &str,
) -> Result<Vec<ScanJobRow>, rusqlite::Error> {
    let library_id = id(library_id);
    scan_jobs_from_sql(
        conn,
        "SELECT id, library_id, status, created_at, updated_at, started_at, finished_at,
                COALESCE(files_found,0), COALESCE(files_scanned,0), COALESCE(errors,0), error_log
         FROM scan_jobs WHERE library_id=?1 ORDER BY started_at DESC LIMIT 20",
        [&library_id],
    )
}

/// Documents the Cancel Scan Job public API surface.
pub fn cancel_scan_job(conn: &Connection, job_id: &str) -> Result<(), JobError> {
    let changed = conn.execute(
        "UPDATE scan_jobs
         SET status='cancelled', finished_at=datetime('now'), error_log='Cancelled by admin'
         WHERE id=?1 AND status IN ('pending','running')",
        [id(job_id)],
    )?;
    if changed == 0 {
        return Err(JobError::ScanJobNotActive);
    }
    Ok(())
}

/// Documents the Upsert Schedule public API surface.
pub fn upsert_schedule(
    conn: &Connection,
    library_id: &EntityId,
    enabled: bool,
    frequency_hours: f64,
) -> Result<ScheduleRow, JobError> {
    if frequency_hours < 0.5 {
        return Err(JobError::ScheduleTooFrequent);
    }
    let schedule_id = existing_schedule_id(conn, library_id)?.unwrap_or_else(new_id);
    let next_expr = if enabled {
        "datetime('now', '+' || ?4 || ' hours')"
    } else {
        "NULL"
    };
    let sql = format!(
        "INSERT INTO scan_schedules(id, library_id, enabled, frequency_hours, next_run)
         VALUES(?1, ?2, ?3, ?4, {next_expr})
         ON CONFLICT(library_id) DO UPDATE SET
           enabled=excluded.enabled,
           frequency_hours=excluded.frequency_hours,
           next_run=excluded.next_run,
           updated_at=datetime('now')"
    );
    conn.execute(
        &sql,
        params![schedule_id, library_id, enabled as i64, frequency_hours],
    )?;
    get_schedule(conn, library_id)?.ok_or(JobError::LibraryNotFound)
}

/// Documents the Get Schedule public API surface.
pub fn get_schedule(
    conn: &Connection,
    library_id: &EntityId,
) -> Result<Option<ScheduleRow>, rusqlite::Error> {
    conn.query_row(
        "SELECT id, library_id, enabled, COALESCE(frequency_hours, 24), last_run, next_run, created_at, updated_at,
                NULL, NULL
         FROM scan_schedules WHERE library_id=?1",
        [library_id],
        map_schedule,
    )
    .optional()
}

/// Documents the List Schedules public API surface.
pub fn list_schedules(conn: &Connection) -> Result<Vec<ScheduleRow>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT ss.id, ss.library_id, ss.enabled, COALESCE(ss.frequency_hours, 24), ss.last_run,
                ss.next_run, ss.created_at, ss.updated_at, l.name, l.path
         FROM scan_schedules ss JOIN libraries l ON l.id = ss.library_id
         ORDER BY l.name",
    )?;
    let rows = stmt.query_map([], map_schedule)?.collect();
    rows
}

/// Documents the Delete Schedule public API surface.
pub fn delete_schedule(conn: &Connection, library_id: &str) -> Result<(), rusqlite::Error> {
    conn.execute(
        "DELETE FROM scan_schedules WHERE library_id=?1",
        [id(library_id)],
    )?;
    Ok(())
}

/// Documents the Queue Snapshot public API surface.
pub fn queue_snapshot(conn: &Connection) -> Result<QueueSnapshot, rusqlite::Error> {
    Ok(QueueSnapshot {
        fetched_at: conn.query_row("SELECT datetime('now')", [], |row| row.get(0))?,
        queues: QueueGroups {
            scan: queue_rows(
                conn,
                "SELECT sj.id, sj.status, sj.library_id, l.name, NULL,
                        sj.files_scanned, sj.files_found, sj.errors, sj.started_at, sj.finished_at,
                        NULL, NULL, NULL, NULL, sj.error_log
                 FROM scan_jobs sj JOIN libraries l ON l.id = sj.library_id
                 WHERE sj.status IN ('pending', 'running') ORDER BY sj.id",
            )?,
            post_scan: queue_rows(
                conn,
                "SELECT psj.id, psj.status, psj.library_id, l.name, psj.job_type,
                        NULL, NULL, NULL, psj.started_at, psj.finished_at,
                        psj.heartbeat_at, NULL, NULL, NULL, psj.error_log
                 FROM post_scan_jobs psj JOIN libraries l ON l.id = psj.library_id
                 WHERE psj.status IN ('pending', 'running') ORDER BY psj.id",
            )?,
            mix: Vec::new(),
            deep_analysis: Vec::new(),
        },
    })
}

/// Documents the Fail Post Scan Job public API surface.
pub fn fail_post_scan_job(conn: &Connection, job_id: &str) -> Result<(), JobError> {
    let changed = conn.execute(
        "UPDATE post_scan_jobs
         SET status='failed', finished_at=datetime('now'), error_log='Marked failed by admin'
         WHERE id=?1 AND status IN ('pending','running')",
        [id(job_id)],
    )?;
    if changed == 0 {
        return Err(JobError::PostScanJobNotActive);
    }
    Ok(())
}

/// Documents the Cancel Post Scan Job public API surface.
pub fn cancel_post_scan_job(conn: &Connection, job_id: &str) -> Result<(), JobError> {
    let changed = conn.execute(
        "UPDATE post_scan_jobs
         SET status='cancelled', finished_at=datetime('now'), error_log='Cancelled by admin'
         WHERE id=?1 AND status='pending'",
        [id(job_id)],
    )?;
    if changed == 0 {
        return Err(JobError::PostScanJobNotPending);
    }
    Ok(())
}

/// Documents the Retry Post Scan Job public API surface.
pub fn retry_post_scan_job(conn: &Connection, job_id: &str) -> Result<(), JobError> {
    let changed = conn.execute(
        "UPDATE post_scan_jobs
         SET status='pending', started_at=NULL, heartbeat_at=NULL, finished_at=NULL, error_log=NULL
         WHERE id=?1 AND status IN ('failed','cancelled')",
        [id(job_id)],
    )?;
    if changed == 0 {
        return Err(JobError::PostScanJobNotRetryable);
    }
    Ok(())
}

/// Documents the Enqueue Post Scan Job public API surface.
pub fn enqueue_post_scan_job(
    conn: &Connection,
    library_id: &str,
    job_type: &str,
    payload: Option<String>,
) -> Result<EntityId, JobError> {
    let library_id = id(library_id);
    let library_type: Option<String> = conn
        .query_row(
            "SELECT library_type FROM libraries WHERE id=?1",
            [&library_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(library_type) = library_type else {
        return Err(JobError::LibraryNotFound);
    };
    if !allowed_post_scan_job_types(&library_type).contains(&job_type) {
        return Err(JobError::UnsupportedPostScanJob(job_type.to_owned()));
    }
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM post_scan_jobs
             WHERE library_id=?1 AND job_type=?2 AND status IN ('pending','running')
             ORDER BY id LIMIT 1",
            params![library_id, job_type],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok(existing);
    }
    let job_id = new_id();
    conn.execute(
        "INSERT INTO post_scan_jobs(id, library_id, job_type, payload, status)
         VALUES(?1, ?2, ?3, ?4, 'pending')",
        params![job_id, library_id, job_type, payload],
    )?;
    Ok(id(&job_id))
}

fn enqueue_post_scan_job_for_id(
    conn: &Connection,
    library_id: &EntityId,
    job_type: &str,
    payload: Option<String>,
) -> Result<EntityId, JobError> {
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM post_scan_jobs
             WHERE library_id=?1 AND job_type=?2 AND status IN ('pending','running')
             ORDER BY id LIMIT 1",
            params![library_id, job_type],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok(existing);
    }
    let job_id = new_id();
    conn.execute(
        "INSERT INTO post_scan_jobs(id, library_id, job_type, payload, status)
         VALUES(?1, ?2, ?3, ?4, 'pending')",
        params![job_id, library_id, job_type, payload],
    )?;
    Ok(id(&job_id))
}

fn get_library(
    conn: &Connection,
    library_id: &EntityId,
) -> Result<Option<LibraryRow>, rusqlite::Error> {
    Ok(crate::music::list_libraries(conn)?
        .into_iter()
        .find(|library| &library.id == library_id))
}

pub(crate) fn library_folder_paths(
    conn: &Connection,
    library_id: &EntityId,
) -> Result<Vec<String>, rusqlite::Error> {
    let mut folders: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT path FROM library_folders WHERE library_id=?1 ORDER BY position ASC, id ASC",
        )?;
        let rows = stmt
            .query_map([library_id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    if folders.is_empty() {
        if let Some(path) = conn
            .query_row(
                "SELECT path FROM libraries WHERE id=?1",
                [library_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            folders.push(path);
        }
    }
    Ok(folders)
}

/// Recognizes common "various artists" tag spellings so compilations don't get
/// fragmented across near-duplicate artist entries ("VA", "Various", "V/A", ...).
pub(crate) fn canonical_compilation_artist_name(name: &str) -> Option<String> {
    let compact: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase();
    match compact.as_str() {
        "variousartists" | "various" | "va" => Some("Various Artists".to_string()),
        _ => None,
    }
}

/// Finds an existing artist by case-insensitive name match, or creates one.
/// Shared by the scanner and by the track-metadata edit path (Track Info popup)
/// so a manual artist rename resolves the same way an auto-scan would.
pub(crate) fn upsert_artist(conn: &Connection, name: &str) -> Result<EntityId, JobError> {
    let normalized = defaulted(Some(name), "Unknown Artist");
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM artists WHERE LOWER(TRIM(name))=LOWER(TRIM(?1)) LIMIT 1",
            [&normalized],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok(existing);
    }
    // A merged artist (see `music::merge_artists`) keeps every constituent
    // name resolvable to its master row via this alias table, so a rescan
    // whose tag text still says a pre-merge name doesn't recreate the old
    // duplicate row instead of resolving back to the merge.
    if let Some(resolved) = conn
        .query_row(
            "SELECT artist_id FROM artist_name_aliases WHERE alias_name_normalized = LOWER(TRIM(?1))",
            [&normalized],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok(resolved);
    }
    let artist_id = EntityId::Str(new_id());
    conn.execute(
        "INSERT INTO artists(id, name) VALUES(?1, ?2)",
        params![artist_id, normalized],
    )?;
    Ok(artist_id)
}

/// Finds an existing album by case-insensitive (title, album_artist) match, else an unlocked album with the same
/// match key (a spelling variant, decision E9), or creates one owned by `owner`:
/// the first main album artist when the album-artist text credits several ("A feat. B" is owned by A).
/// `None` owns it by the whole album-artist text. Shared by the scanner and by the track-metadata edit path
/// (Track Info popup) so a manual album rename resolves the same way an auto-scan would.
pub(crate) fn upsert_album_owned(
    conn: &Connection,
    title: &str,
    album_artist: &str,
    owner: Option<&str>,
    edition: &str,
) -> Result<EntityId, JobError> {
    let title = defaulted(Some(title), "Unknown Album");
    let album_artist = defaulted(Some(album_artist), "Unknown Artist");
    // Exact spelling first; among split editions (D4), the row holding this track's edition, else the first.
    let exact = album_rows(
        conn,
        "SELECT id, {EDITION} FROM albums
         WHERE LOWER(TRIM(title))=LOWER(TRIM(?1))
           AND LOWER(TRIM(album_artist))=LOWER(TRIM(?2))
         ORDER BY id",
        params![title, album_artist],
    )?;
    if let Some(existing) = crate::editions::pick_edition_row(&exact, edition) {
        return Ok(existing);
    }
    let key = crate::editions::match_key(&album_artist, &title);
    let spelled = album_rows(
        conn,
        "SELECT id, {EDITION} FROM albums WHERE match_key = ?1 AND COALESCE(metadata_locked, 0) = 0
         ORDER BY id",
        params![key],
    )?;
    if let Some(existing) = crate::editions::pick_edition_row(&spelled, edition) {
        return Ok(existing);
    }
    // The album is owned by the artist named in its own album_artist tag, not
    // necessarily by whichever track's artist happens to create the row first
    // (that track's artist may just be one of many contributors on a compilation).
    // Various-artists taggers use inconsistent spellings ("VA", "Various", "V/A"),
    // so collapse them to one canonical artist rather than fragmenting compilations
    // across several near-duplicate artist entries.
    let owning_artist_name = canonical_compilation_artist_name(&album_artist)
        .or_else(|| owner.map(str::to_owned))
        .unwrap_or_else(|| album_artist.clone());
    let owning_artist_id = upsert_artist(conn, &owning_artist_name)?;
    let album_id = EntityId::Str(new_id());
    conn.execute(
        "INSERT INTO albums(id, title, album_artist, artist_id, match_key) VALUES(?1, ?2, ?3, ?4, ?5)",
        params![album_id, title, album_artist, owning_artist_id, key],
    )?;
    Ok(album_id)
}

/// Album rows `(id, edition_key)` a query finds; `{EDITION}` reads `''` on a database without D4's column.
fn album_rows(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params + Clone,
) -> Result<Vec<(EntityId, String)>, JobError> {
    let read = |edition: &str| -> rusqlite::Result<Vec<(EntityId, String)>> {
        conn.prepare_cached(&sql.replace("{EDITION}", edition))?
            .query_map(params.clone(), |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    };
    match read("edition_key") {
        Err(rusqlite::Error::SqliteFailure(_, Some(message)))
            if message.contains("no such column") =>
        {
            Ok(read("''")?)
        }
        other => Ok(other?),
    }
}

fn refresh_track_fts(
    conn: &Connection,
    track_id: &EntityId,
    input: &ScannedTrackInput,
    fts_artist: &str,
) -> Result<(), JobError> {
    // `tracks_fts.track_id` is `UNINDEXED` (no b-tree), so a `WHERE track_id=?`
    // predicate is a full scan of the FTS table on every rescanned track.
    // Pinning the FTS row's `rowid` to this track's own `tracks.rowid` turns
    // the delete-then-reinsert into a direct rowid lookup instead — real
    // per-track identity, not a coincidental insertion-order alignment (see
    // the migration that fixed this table's `content=''` misconfiguration in
    // `lib.rs::rebuild_tracks_fts_as_non_contentless` for the full history).
    let track_rowid: i64 =
        conn.query_row("SELECT rowid FROM tracks WHERE id=?1", [track_id], |row| {
            row.get(0)
        })?;
    conn.execute("DELETE FROM tracks_fts WHERE rowid=?1", [track_rowid])?;
    conn.execute(
        "INSERT INTO tracks_fts(rowid, track_id, title, artist, album, genre, composer, file_path)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            track_rowid,
            track_id,
            input.title,
            fts_artist,
            input.album,
            input.genre,
            input.composer,
            input.file_path
        ],
    )?;
    Ok(())
}

fn insert_library_folder(
    conn: &Connection,
    library_id: &EntityId,
    path: &str,
    position: i64,
) -> Result<(), JobError> {
    conn.execute(
        "INSERT INTO library_folders(id, library_id, path, position) VALUES(?1, ?2, ?3, ?4)",
        params![new_id(), library_id, path, position],
    )
    .map_err(|err| {
        if is_unique_error(&err) {
            JobError::DuplicateFolder
        } else {
            JobError::Db(err)
        }
    })?;
    Ok(())
}

fn normalize_folders(folders: Vec<String>) -> Vec<String> {
    let mut result = Vec::new();
    for folder in folders {
        let normalized = normalize_path(&folder);
        if !normalized.is_empty()
            && !result
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&normalized))
        {
            result.push(normalized);
        }
    }
    result
}

fn normalize_path(path: &str) -> String {
    path.trim().trim_end_matches(['\\', '/']).to_owned()
}

fn normalize_library_name(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn path_display_name(path: &str) -> &str {
    path.trim()
        .trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("Library")
}

fn parse_library_type(raw: Option<&str>) -> &'static str {
    let _ = raw;
    "music"
}

fn defaulted(raw: Option<&str>, default_value: &str) -> String {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(default_value)
        .to_owned()
}

fn is_library_name_taken(
    conn: &Connection,
    name: &str,
    exclude_id: Option<&EntityId>,
) -> Result<bool, rusqlite::Error> {
    let count: i64 = if let Some(exclude_id) = exclude_id {
        conn.query_row(
            "SELECT COUNT(*) FROM libraries WHERE LOWER(TRIM(name))=LOWER(TRIM(?1)) AND id<>?2",
            params![name, exclude_id],
            |row| row.get(0),
        )?
    } else {
        conn.query_row(
            "SELECT COUNT(*) FROM libraries WHERE LOWER(TRIM(name))=LOWER(TRIM(?1))",
            [name],
            |row| row.get(0),
        )?
    };
    Ok(count > 0)
}

fn scan_job_by_id(
    conn: &Connection,
    job_id: &EntityId,
) -> Result<Option<ScanJobRow>, rusqlite::Error> {
    scan_jobs_from_sql(
        conn,
        "SELECT id, library_id, status, created_at, updated_at, started_at, finished_at,
                COALESCE(files_found,0), COALESCE(files_scanned,0), COALESCE(errors,0), error_log
         FROM scan_jobs WHERE id=?1",
        [job_id],
    )
    .map(|mut rows| rows.pop())
}

fn scan_jobs_from_sql<P>(
    conn: &Connection,
    sql: &str,
    params: P,
) -> Result<Vec<ScanJobRow>, rusqlite::Error>
where
    P: rusqlite::Params,
{
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt
        .query_map(params, |row| {
            Ok(ScanJobRow {
                id: row.get(0)?,
                library_id: row.get(1)?,
                status: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
                started_at: row.get(5)?,
                finished_at: row.get(6)?,
                files_found: row.get(7)?,
                files_scanned: row.get(8)?,
                errors: row.get(9)?,
                error_log: row.get(10)?,
            })
        })?
        .collect();
    rows
}

fn existing_schedule_id(
    conn: &Connection,
    library_id: &EntityId,
) -> Result<Option<String>, rusqlite::Error> {
    conn.query_row(
        "SELECT id FROM scan_schedules WHERE library_id=?1",
        [library_id],
        |row| row.get(0),
    )
    .optional()
}

fn map_schedule(row: &rusqlite::Row<'_>) -> rusqlite::Result<ScheduleRow> {
    Ok(ScheduleRow {
        id: row.get(0)?,
        library_id: row.get(1)?,
        enabled: row.get(2)?,
        frequency_hours: row.get(3)?,
        last_run: row.get(4)?,
        next_run: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        library_name: row.get(8)?,
        library_path: row.get(9)?,
    })
}

fn queue_rows(conn: &Connection, sql: &str) -> Result<Vec<QueueRow>, rusqlite::Error> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(QueueRow {
                id: row.get(0)?,
                status: row.get(1)?,
                library_id: row.get(2)?,
                library_name: row.get(3)?,
                job_type: row.get(4)?,
                files_scanned: row.get(5)?,
                files_found: row.get(6)?,
                errors: row.get(7)?,
                started_at: row.get(8)?,
                finished_at: row.get(9)?,
                heartbeat_at: row.get(10)?,
                current_step: row.get(11)?,
                playlist_name: row.get(12)?,
                track_title: row.get(13)?,
                error_message: row.get(14)?,
            })
        })?
        .collect();
    rows
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, rusqlite::Error> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1",
            [table],
            |row| row.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn runnable_post_scan_job_types(lane: PostScanLane) -> &'static [&'static str] {
    match lane {
        PostScanLane::Music => MUSIC_POST_SCAN_JOB_TYPES,
    }
}

fn lane_post_scan_job_types(lane: PostScanLane) -> &'static [&'static str] {
    match lane {
        PostScanLane::Music => MUSIC_POST_SCAN_JOB_TYPES,
    }
}

fn has_running_post_scan_job_in_lane(
    conn: &Connection,
    lane: PostScanLane,
) -> Result<bool, rusqlite::Error> {
    let job_types = lane_post_scan_job_types(lane);
    if job_types.is_empty() {
        return Ok(false);
    }
    let placeholders = vec!["?"; job_types.len()].join(",");
    let sql = format!(
        "SELECT 1 FROM post_scan_jobs
         WHERE status='running' AND job_type IN ({placeholders})
         LIMIT 1"
    );
    Ok(conn
        .query_row(&sql, params_from_iter(job_types), |_| Ok(()))
        .optional()?
        .is_some())
}

fn recover_stale_post_scan_jobs(conn: &Connection, lane: PostScanLane) -> Result<usize, JobError> {
    let mut total = 0;
    for job_type in lane_post_scan_job_types(lane) {
        let timeout = post_scan_stale_timeout_minutes(job_type);
        total += conn.execute(
            "UPDATE post_scan_jobs
             SET status='failed',
                 finished_at=datetime('now'),
                 error_log=COALESCE(NULLIF(error_log, ''), ?1)
             WHERE status='running'
               AND finished_at IS NULL
               AND job_type=?2
               AND COALESCE(heartbeat_at, started_at) < datetime('now', ?3)",
            params![
                format!("Recovered stale post-scan job after {timeout} minutes without heartbeat"),
                job_type,
                format!("-{timeout} minutes")
            ],
        )?;
    }
    Ok(total)
}

fn post_scan_stale_timeout_minutes(job_type: &str) -> i64 {
    match job_type {
        "warm_track_lyrics" => 120,
        "sync_discogs_album_metadata" => 180,
        "enrich_artist_external_ids" => 120,
        "refresh_library_mappings" => 15,
        _ => 30,
    }
}

fn allowed_post_scan_job_types(_library_type: &str) -> &'static [&'static str] {
    MUSIC_POST_SCAN_JOB_TYPES
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::init_db;
    use std::time::SystemTime;

    /// Real, fully-migrated temp database plus one seeded music library, so the
    /// scan/post-scan job lifecycle functions can be exercised against production
    /// schema/constraints instead of a hand-rolled subset.
    struct Fixture {
        conn: Connection,
        library_id: EntityId,
        _dir: std::path::PathBuf,
    }

    fn fixture(prefix: &str) -> Fixture {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("jobs-test-{prefix}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let initialized = init_db(&dir).expect("init test db");
        let conn = initialized.connection;

        let library = create_library(
            &conn,
            CreateLibraryInput {
                folders: vec![dir.join("music").to_string_lossy().into_owned()],
                name: Some("Test Library".to_string()),
                library_type: None,
                scanner_profile: None,
                metadata_mode: None,
            },
        )
        .expect("create test library");

        Fixture {
            conn,
            library_id: library.id,
            _dir: dir,
        }
    }

    fn scanned_track(library_id: &EntityId, file_path: &str, title: &str) -> ScannedTrackInput {
        ScannedTrackInput {
            library_id: library_id.clone(),
            file_path: file_path.to_string(),
            file_name: format!("{title}.mp3"),
            file_size: 1000,
            format: "mp3".to_string(),
            title: title.to_string(),
            artist: "Test Artist".to_string(),
            album: "Test Album".to_string(),
            album_artist: "Test Artist".to_string(),
            genre: "Rock".to_string(),
            composer: "".to_string(),
            track_number: Some(1),
            disc_number: Some(1),
            year: Some(2020),
            comment: None,
            bpm: None,
            duration: 180.0,
            bitrate: Some(320),
            sample_rate: Some(44100),
            channels: Some(2),
            bits_per_sample: None,
            loudness: None,
            musicbrainz: Default::default(),
            credits: Default::default(),
            edition: Default::default(),
        }
    }

    #[test]
    fn scan_job_lifecycle_claim_progress_and_done() {
        let f = fixture("scan-lifecycle");
        let job_id = enqueue_scan_job(&f.conn, &f.library_id.to_string()).unwrap();

        // Enqueueing again while pending reuses the same job, not a duplicate.
        let same_job_id = enqueue_scan_job(&f.conn, &f.library_id.to_string()).unwrap();
        assert_eq!(job_id, same_job_id);

        let claimed = claim_next_scan_job(&f.conn)
            .unwrap()
            .expect("job should be claimable");
        assert_eq!(claimed.job_id, job_id);
        assert_eq!(claimed.library_id, f.library_id);

        assert!(!is_scan_cancelled(&f.conn, &job_id).unwrap());
        update_scan_progress(&f.conn, &job_id, 10, 5, 0).unwrap();

        mark_scan_done(&f.conn, &job_id, &f.library_id, 10, 10, 0, None).unwrap();
        let detail = get_scan_job_detail(&f.conn, &job_id.to_string()).unwrap();
        assert_eq!(detail.job.status, "done");
        assert_eq!(detail.job.files_scanned, 10);
    }

    #[test]
    fn claim_scan_job_by_id_ignores_older_pending_jobs_in_other_libraries() {
        let f = fixture("scan-claim-specific");
        let other_library = create_library(
            &f.conn,
            CreateLibraryInput {
                folders: vec!["/other".to_string()],
                name: Some("Other Library".to_string()),
                library_type: None,
                scanner_profile: None,
                metadata_mode: None,
            },
        )
        .unwrap();
        let older_job = enqueue_scan_job(&f.conn, &other_library.id.to_string()).unwrap();
        let target_job = enqueue_scan_job(&f.conn, &f.library_id.to_string()).unwrap();

        let claimed = claim_scan_job(&f.conn, &target_job).unwrap().unwrap();
        assert_eq!(claimed.job_id, target_job);
        // The older job in the other library is untouched (still pending).
        let older_detail = get_scan_job_detail(&f.conn, &older_job.to_string()).unwrap();
        assert_eq!(older_detail.job.status, "pending");
    }

    #[test]
    fn claim_next_scan_job_returns_none_when_queue_is_empty() {
        let f = fixture("scan-claim-empty");
        assert!(claim_next_scan_job(&f.conn).unwrap().is_none());
    }

    #[test]
    fn update_scan_progress_rejects_writes_after_cancellation() {
        let f = fixture("scan-cancel");
        let job_id = enqueue_scan_job(&f.conn, &f.library_id.to_string()).unwrap();
        claim_scan_job(&f.conn, &job_id).unwrap();
        mark_scan_cancelled(&f.conn, &job_id, "user requested").unwrap();
        assert!(is_scan_cancelled(&f.conn, &job_id).unwrap());

        let result = update_scan_progress(&f.conn, &job_id, 1, 1, 0);
        assert!(matches!(result, Err(JobError::ScanCancelled)));
    }

    #[test]
    fn mark_scan_done_keeps_a_cancelled_status() {
        let f = fixture("scan-done-after-cancel");
        let job_id = enqueue_scan_job(&f.conn, &f.library_id.to_string()).unwrap();
        claim_scan_job(&f.conn, &job_id).unwrap();
        mark_scan_cancelled(&f.conn, &job_id, "user requested").unwrap();
        mark_scan_done(&f.conn, &job_id, &f.library_id, 1, 1, 0, None).unwrap();
        assert!(is_scan_cancelled(&f.conn, &job_id).unwrap());
    }

    #[test]
    fn case_only_rename_reuses_the_track_row() {
        let f = fixture("case-rename");
        let old = upsert_scanned_track(
            &f.conn,
            &scanned_track(&f.library_id, "D:/Music/song.flac", "Song"),
        )
        .unwrap();
        let scanned = vec!["D:/Music/Song.flac".to_string()];
        let moved =
            adopt_renamed_paths_by(&f.conn, &f.library_id, &scanned, |p| p.to_lowercase()).unwrap();
        assert_eq!(moved, 1);
        let renewed = upsert_scanned_track(
            &f.conn,
            &scanned_track(&f.library_id, "D:/Music/Song.flac", "Song"),
        )
        .unwrap();
        assert_eq!(renewed, old);
        let count: i64 = f
            .conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[cfg(not(windows))]
    #[test]
    fn case_variants_are_separate_files_where_paths_are_case_sensitive() {
        let f = fixture("case-variants");
        for (path, title) in [("/music/Song.flac", "A"), ("/music/song.flac", "B")] {
            upsert_scanned_track(&f.conn, &scanned_track(&f.library_id, path, title)).unwrap();
        }
        let seen: std::collections::HashSet<String> = [scan_path_identity("/music/song.flac")]
            .into_iter()
            .collect();
        let outcome =
            prune_missing_tracks(&f.conn, &f.library_id, &seen, &PruneGuard::default()).unwrap();
        assert_eq!(outcome.removed, 1);
    }

    #[test]
    fn mark_scan_failed_sets_status_and_error_log() {
        let f = fixture("scan-failed");
        let job_id = enqueue_scan_job(&f.conn, &f.library_id.to_string()).unwrap();
        claim_scan_job(&f.conn, &job_id).unwrap();
        mark_scan_failed(&f.conn, &job_id, "disk error").unwrap();
        let detail = get_scan_job_detail(&f.conn, &job_id.to_string()).unwrap();
        assert_eq!(detail.job.status, "failed");
    }

    #[test]
    fn recover_stale_and_reset_orphaned_scan_jobs() {
        let f = fixture("scan-recover");
        let job_id = enqueue_scan_job(&f.conn, &f.library_id.to_string()).unwrap();
        claim_scan_job(&f.conn, &job_id).unwrap();

        // Freshly claimed job is not yet stale at a 30-minute timeout.
        assert_eq!(recover_stale_scan_jobs(&f.conn, 30).unwrap(), 0);

        // reset_orphaned_scan_jobs recovers every running job unconditionally
        // (simulating a server restart mid-scan).
        assert_eq!(reset_orphaned_scan_jobs(&f.conn).unwrap(), 1);
        let detail = get_scan_job_detail(&f.conn, &job_id.to_string()).unwrap();
        assert_eq!(detail.job.status, "pending");
    }

    #[test]
    fn enqueue_due_scheduled_scans_only_queues_due_libraries() {
        let f = fixture("scan-schedule-due");
        // create_library seeds an enabled schedule with next_run 24h out (not due
        // yet) — force it into the past to simulate a due schedule.
        f.conn
            .execute(
                "UPDATE scan_schedules SET next_run = datetime('now', '-1 hours') WHERE library_id = ?1",
                [&f.library_id],
            )
            .unwrap();
        let queued = enqueue_due_scheduled_scans(&f.conn).unwrap();
        assert_eq!(queued.len(), 1);

        // Running again immediately should not queue a second job: next_run was
        // just pushed into the future.
        let queued_again = enqueue_due_scheduled_scans(&f.conn).unwrap();
        assert!(queued_again.is_empty());
    }

    #[test]
    fn scanned_musicbrainz_ids_fill_artist_album_and_track_once() {
        let f = fixture("upsert-mbids");
        let ids = MusicBrainzIds {
            artist: Some("b7ffd2af-418f-4be2-bdd1-22f8b48613da".into()),
            album_artist: Some("b7ffd2af-418f-4be2-bdd1-22f8b48613da".into()),
            release_group: Some("1dc4c347-a1db-32aa-b14f-bc9cc507b843".into()),
            release: Some("f4a31f0a-51dd-4fa7-986d-3095c40c5ed9".into()),
            recording: Some("e8f9b188-f819-4e43-ab0f-4bd26ce9ff56".into()),
        };
        let mut input = scanned_track(&f.library_id, "/music/mb1.flac", "One");
        input.musicbrainz = ids.clone();
        let track = upsert_scanned_track(&f.conn, &input).unwrap();
        let stored = |f: &Fixture| -> (
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            bool,
        ) {
            f.conn
                .query_row(
                    "SELECT ar.musicbrainz_artist_id, al.musicbrainz_release_group_id, al.musicbrainz_release_id,
                            t.musicbrainz_recording_id, ar.musicbrainz_identity_checked_at IS NOT NULL
                     FROM tracks t JOIN artists ar ON ar.id = t.artist_id JOIN albums al ON al.id = t.album_id
                     WHERE t.file_path = '/music/mb1.flac'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .unwrap()
        };
        assert_eq!(
            stored(&f),
            (
                ids.artist.clone(),
                ids.release_group.clone(),
                ids.release.clone(),
                ids.recording.clone(),
                true
            )
        );

        // Another file of the same artist and album with other ids: what's stored stays (first file wins).
        let mut other = scanned_track(&f.library_id, "/music/mb2.flac", "Two");
        other.musicbrainz = MusicBrainzIds {
            artist: Some("0383dadf-2a4e-4d10-a46a-e9e041da8eb3".into()),
            release_group: Some("00000000-0000-4000-8000-000000000000".into()),
            ..MusicBrainzIds::default()
        };
        upsert_scanned_track(&f.conn, &other).unwrap();
        assert_eq!(stored(&f).0, ids.artist);
        assert_eq!(stored(&f).1, ids.release_group);

        // A rescan without the tag keeps the recording id (the metadata lane may have found it); a tag wins.
        let mut rescanned = scanned_track(&f.library_id, "/music/mb1.flac", "One");
        rescanned.musicbrainz = MusicBrainzIds::default();
        assert_eq!(upsert_scanned_track(&f.conn, &rescanned).unwrap(), track);
        assert_eq!(stored(&f).3, ids.recording);
        assert_eq!(stored(&f).0, ids.artist, "artist and album ids stay");
        rescanned.musicbrainz.recording = Some("0383dadf-2a4e-4d10-a46a-e9e041da8eb3".into());
        upsert_scanned_track(&f.conn, &rescanned).unwrap();
        assert_eq!(
            stored(&f).3.as_deref(),
            Some("0383dadf-2a4e-4d10-a46a-e9e041da8eb3")
        );
    }

    #[test]
    fn upsert_scanned_track_inserts_then_updates_by_file_path() {
        let f = fixture("upsert-track");
        let path = "/music/track.mp3";
        let track_id =
            upsert_scanned_track(&f.conn, &scanned_track(&f.library_id, path, "Song One")).unwrap();

        let mut updated_input = scanned_track(&f.library_id, path, "Song One (Remastered)");
        updated_input.year = Some(2021);
        let updated_id = upsert_scanned_track(&f.conn, &updated_input).unwrap();
        assert_eq!(
            track_id, updated_id,
            "same file_path must update, not duplicate"
        );

        let title: String = f
            .conn
            .query_row("SELECT title FROM tracks WHERE id=?1", [&track_id], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(title, "Song One (Remastered)");

        // Rescans keep the date the track was first added, even when the file changed.
        f.conn
            .execute(
                "UPDATE tracks SET added_at = '2020-01-01 00:00:00' WHERE id=?1",
                [&track_id],
            )
            .unwrap();
        let mut changed_file = scanned_track(&f.library_id, path, "Song One (Remastered)");
        changed_file.file_size = 2000;
        upsert_scanned_track(&f.conn, &changed_file).unwrap();
        let added_at: String = f
            .conn
            .query_row(
                "SELECT added_at FROM tracks WHERE id=?1",
                [&track_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(added_at, "2020-01-01 00:00:00");

        let count: i64 = f
            .conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn bit_depth_column_is_added_to_an_older_database_and_filled_by_a_rescan() {
        let f = fixture("bits-upgrade");
        let path = "/music/hires.flac";
        let id = upsert_scanned_track(&f.conn, &scanned_track(&f.library_id, path, "Hi")).unwrap();
        // A database from before the column: the migration is not recorded, the column is missing.
        f.conn
            .execute_batch(
                "ALTER TABLE tracks DROP COLUMN bits_per_sample;
                 DELETE FROM schema_migrations WHERE id = '2026-11-14-track-bits-per-sample';",
            )
            .unwrap();
        crate::initialize_schema(&f.conn).unwrap();

        let track_id = crate::music::coerce_entity_id(&id.to_string());
        let before = crate::music::get_track(&f.conn, "u", &track_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            before.bits_per_sample, None,
            "existing rows wait for a rescan"
        );

        let mut rescanned = scanned_track(&f.library_id, path, "Hi");
        rescanned.bits_per_sample = Some(24);
        upsert_scanned_track(&f.conn, &rescanned).unwrap();
        let after = crate::music::get_track(&f.conn, "u", &track_id)
            .unwrap()
            .unwrap();
        assert_eq!(after.bits_per_sample, Some(24));
        assert_eq!(after.file_path.as_deref(), Some(path));
    }

    #[test]
    fn upsert_scanned_track_rescan_keeps_a_locked_album_association() {
        // Regression guard: a user edits an album's title (via the metadata
        // edit modal or "Refresh Metadata") and that album gets locked. The
        // file's raw tags still say the old title. A rescan must NOT move the
        // track back to a fresh tag-matched album — that would silently
        // revert the edit and orphan the locked row.
        let f = fixture("upsert-track-locked-album");
        let path = "/music/locked.mp3";
        let track_id =
            upsert_scanned_track(&f.conn, &scanned_track(&f.library_id, path, "Song One")).unwrap();

        let album_id: EntityId = f
            .conn
            .query_row(
                "SELECT album_id FROM tracks WHERE id=?1",
                [&track_id],
                |r| r.get(0),
            )
            .unwrap();
        f.conn
            .execute(
                "UPDATE albums SET title='Edited Title', metadata_locked=1 WHERE id=?1",
                [&album_id],
            )
            .unwrap();

        // Rescan the same file; its tags still report "Test Album", not the
        // edited title.
        upsert_scanned_track(&f.conn, &scanned_track(&f.library_id, path, "Song One")).unwrap();

        let (rescanned_album_id, title): (EntityId, String) = f
            .conn
            .query_row(
                "SELECT al.id, al.title FROM tracks t JOIN albums al ON al.id = t.album_id WHERE t.id=?1",
                [&track_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            rescanned_album_id, album_id,
            "track must stay on the locked album"
        );
        assert_eq!(
            title, "Edited Title",
            "locked album title must survive the rescan"
        );

        let album_count: i64 = f
            .conn
            .query_row("SELECT COUNT(*) FROM albums", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            album_count, 1,
            "rescan must not create a duplicate tag-matched album"
        );
    }

    #[test]
    fn upsert_scanned_track_rescan_does_not_leak_a_stale_fts_row() {
        // Regression guard for the contentless-tracks_fts bug: a rescan of the
        // same file (same file_path) must delete-then-reinsert its FTS row by
        // rowid (an O(1) lookup pinned to `tracks.rowid`, not a scan of the
        // UNINDEXED `track_id` column), so the index never grows past one row
        // per real track no matter how many times a track is rescanned.
        let f = fixture("upsert-track-fts-no-leak");
        let path = "/music/rescan.mp3";
        let track_id = upsert_scanned_track(
            &f.conn,
            &scanned_track(&f.library_id, path, "Original Title"),
        )
        .unwrap();

        let fts_count = |conn: &Connection| -> i64 {
            conn.query_row("SELECT COUNT(*) FROM tracks_fts", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(fts_count(&f.conn), 1);

        // Rescan the same file three more times (as a real periodic rescan
        // would, whether or not the tags changed).
        for _ in 0..3 {
            upsert_scanned_track(
                &f.conn,
                &scanned_track(&f.library_id, path, "Updated Title"),
            )
            .unwrap();
        }

        assert_eq!(
            fts_count(&f.conn),
            1,
            "repeated rescans of the same track must not leak duplicate FTS rows"
        );

        // The single remaining row must reflect the fresh title, not the
        // first-scan content the old (broken) delete would have left stale.
        let title: String = f
            .conn
            .query_row(
                "SELECT title FROM tracks_fts WHERE track_id=?1",
                [&track_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(title, "Updated Title");

        // The FTS row's rowid is pinned to the track's own rowid, not
        // whatever SQLite happened to auto-assign.
        let track_rowid: i64 = f
            .conn
            .query_row("SELECT rowid FROM tracks WHERE id=?1", [&track_id], |r| {
                r.get(0)
            })
            .unwrap();
        let fts_rowid: i64 = f
            .conn
            .query_row(
                "SELECT rowid FROM tracks_fts WHERE track_id=?1",
                [&track_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(fts_rowid, track_rowid);
    }

    #[test]
    fn prune_missing_tracks_removes_tracks_not_in_seen_paths() {
        let f = fixture("prune-missing");
        let kept_path = "/music/kept.mp3";
        let removed_path = "/music/removed.mp3";
        upsert_scanned_track(&f.conn, &scanned_track(&f.library_id, kept_path, "Kept")).unwrap();
        upsert_scanned_track(
            &f.conn,
            &scanned_track(&f.library_id, removed_path, "Removed"),
        )
        .unwrap();

        let mut seen = std::collections::HashSet::new();
        seen.insert(kept_path.to_string());
        let outcome =
            prune_missing_tracks(&f.conn, &f.library_id, &seen, &PruneGuard::default()).unwrap();
        assert_eq!(outcome.removed, 1);
        assert_eq!(outcome.total, 2);

        let remaining: i64 = f
            .conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, 1);

        // The pruned track's FTS row must go with it, not linger forever.
        let remaining_fts: i64 = f
            .conn
            .query_row("SELECT COUNT(*) FROM tracks_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining_fts, 1);
    }

    fn insert_tracks(f: &Fixture, paths: &[String]) {
        for path in paths {
            upsert_scanned_track(&f.conn, &scanned_track(&f.library_id, path, path)).unwrap();
        }
    }

    fn track_total(f: &Fixture) -> i64 {
        f.conn
            .query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn normalize_scan_path_unifies_separators_case_and_trailing_slashes() {
        assert_eq!(
            normalize_scan_path(r"\\NAS\Share\Music\"),
            "//nas/share/music"
        );
        assert_eq!(normalize_scan_path(r"D:\Music\Rock"), "d:/music/rock");
        assert_eq!(normalize_scan_path("/srv/music/"), "/srv/music");
        assert_eq!(normalize_scan_path("/"), "/");
    }

    #[test]
    fn is_under_prefix_matches_whole_path_segments_only() {
        assert!(is_under_prefix(
            "//nas/share/music/a.mp3",
            "//nas/share/music"
        ));
        assert!(is_under_prefix("//nas/share/music", "//nas/share/music"));
        assert!(!is_under_prefix(
            "//nas/share/music2/a.mp3",
            "//nas/share/music"
        ));
        assert!(is_under_prefix("/srv/a.mp3", "/"));
        assert!(!is_under_prefix("/other/a.mp3", "/srv"));
    }

    #[test]
    fn prune_keeps_tracks_under_protected_unc_prefix_with_different_case() {
        let f = fixture("prune-protected");
        let offline = vec![
            r"\\NAS\Share\Music\Album\01.mp3".to_string(),
            r"\\NAS\Share\Music\Album\02.mp3".to_string(),
        ];
        let local = r"D:\Local\gone.mp3".to_string();
        insert_tracks(&f, &offline);
        insert_tracks(&f, std::slice::from_ref(&local));

        let guard = PruneGuard {
            protected_prefixes: vec![normalize_scan_path(r"\\nas\share\MUSIC\")],
            ..PruneGuard::default()
        };
        let outcome =
            prune_missing_tracks(&f.conn, &f.library_id, &Default::default(), &guard).unwrap();
        assert_eq!(outcome.kept_protected, 2);
        assert_eq!(outcome.removed, 1);
        assert_eq!(track_total(&f), 2);
    }

    #[test]
    fn prune_brake_skips_mass_removal_but_allows_small_removals() {
        let f = fixture("prune-brake");
        let paths: Vec<String> = (0..20).map(|i| format!("/music/{i:02}.mp3")).collect();
        insert_tracks(&f, &paths);
        let guard = PruneGuard {
            brake_min_tracks: 1,
            ..PruneGuard::default()
        };

        // 2 of 20 missing (10%): pruned normally.
        let seen: std::collections::HashSet<String> = paths[2..].iter().cloned().collect();
        let outcome = prune_missing_tracks(&f.conn, &f.library_id, &seen, &guard).unwrap();
        assert_eq!(outcome.removed, 2);
        assert_eq!(outcome.kept_braked, 0);

        // 9 of the remaining 18 missing (50%): braked, nothing deleted.
        let seen: std::collections::HashSet<String> = paths[11..].iter().cloned().collect();
        let outcome = prune_missing_tracks(&f.conn, &f.library_id, &seen, &guard).unwrap();
        assert_eq!(outcome.removed, 0);
        assert_eq!(outcome.kept_braked, 9);
        assert_eq!(track_total(&f), 18);
    }

    #[test]
    fn prune_brake_needs_both_the_floor_and_the_percentage() {
        let f = fixture("prune-brake-floor");
        let paths: Vec<String> = (0..10).map(|i| format!("/music/{i}.mp3")).collect();
        insert_tracks(&f, &paths);
        // Every track missing, but under the default 200-track floor: pruned.
        let outcome = prune_missing_tracks(
            &f.conn,
            &f.library_id,
            &Default::default(),
            &PruneGuard::default(),
        )
        .unwrap();
        assert_eq!(outcome.removed, 10);
    }

    #[test]
    fn set_library_missing_kept_records_and_clears() {
        let f = fixture("missing-kept");
        set_library_missing_kept(&f.conn, &f.library_id, 7, Some(MISSING_KEPT_MASS_REMOVAL))
            .unwrap();
        let row: (i64, Option<String>) = f
            .conn
            .query_row(
                "SELECT missing_kept, missing_kept_reason FROM libraries WHERE id=?1",
                [&f.library_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, (7, Some(MISSING_KEPT_MASS_REMOVAL.to_string())));

        set_library_missing_kept(&f.conn, &f.library_id, 0, Some(MISSING_KEPT_MASS_REMOVAL))
            .unwrap();
        let row: (i64, Option<String>) = f
            .conn
            .query_row(
                "SELECT missing_kept, missing_kept_reason FROM libraries WHERE id=?1",
                [&f.library_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, (0, None));
    }

    #[test]
    fn library_track_paths_and_delete_tracks_round_trip() {
        let f = fixture("delete-tracks");
        insert_tracks(
            &f,
            &["/music/a.mp3".to_string(), "/music/b.mp3".to_string()],
        );
        let rows = library_track_paths(&f.conn, &f.library_id).unwrap();
        assert_eq!(rows.len(), 2);
        let doomed: Vec<(EntityId, i64)> = rows
            .into_iter()
            .filter(|(_, _, path)| path.ends_with("a.mp3"))
            .map(|(id, rowid, _)| (id, rowid))
            .collect();
        assert_eq!(delete_tracks(&f.conn, &doomed).unwrap(), 1);
        assert_eq!(track_total(&f), 1);
    }

    #[test]
    fn prune_orphaned_music_entities_removes_trackless_albums_and_artists() {
        let f = fixture("prune-orphaned");
        let path = "/music/only-track.mp3";
        upsert_scanned_track(&f.conn, &scanned_track(&f.library_id, path, "Only Track")).unwrap();
        // Delete the track directly (bypassing prune_missing_tracks) to leave an
        // orphaned album+artist behind, matching the "stale mistag" scenario.
        f.conn.execute("DELETE FROM tracks", []).unwrap();

        let (albums_pruned, artists_pruned) = prune_orphaned_music_entities(&f.conn).unwrap();
        assert_eq!(albums_pruned, 1);
        assert_eq!(artists_pruned, 1);
    }

    #[test]
    fn post_scan_job_lifecycle_enqueue_claim_touch_and_complete() {
        let f = fixture("post-scan-lifecycle");
        let job_ids = enqueue_default_music_post_scan_jobs(&f.conn, &f.library_id).unwrap();
        assert_eq!(
            job_ids.len(),
            5,
            "album details run in the metadata scheduler, not here"
        );

        let claimed = claim_next_post_scan_job(&f.conn, PostScanLane::Music)
            .unwrap()
            .expect("one job should be claimable");
        assert_eq!(claimed.library_id, f.library_id);

        touch_post_scan_job(&f.conn, &claimed.job_id).unwrap();
        mark_post_scan_done(&f.conn, &claimed.job_id).unwrap();

        let status: String = f
            .conn
            .query_row(
                "SELECT status FROM post_scan_jobs WHERE id=?1",
                [&claimed.job_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status, "done");
    }

    #[test]
    fn claim_next_post_scan_job_returns_none_while_another_job_is_running_in_the_lane() {
        let f = fixture("post-scan-lane-busy");
        enqueue_default_music_post_scan_jobs(&f.conn, &f.library_id).unwrap();
        let first = claim_next_post_scan_job(&f.conn, PostScanLane::Music)
            .unwrap()
            .unwrap();
        // A second claim while the first job is still 'running' must not also
        // start running (avoids two post-scan jobs racing on the same library).
        let second = claim_next_post_scan_job(&f.conn, PostScanLane::Music).unwrap();
        assert!(second.is_none());

        mark_post_scan_failed(&f.conn, &first.job_id, "boom").unwrap();
        let status: String = f
            .conn
            .query_row(
                "SELECT status FROM post_scan_jobs WHERE id=?1",
                [&first.job_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status, "failed");
    }

    #[test]
    fn a_requeued_post_scan_job_continues_after_the_jobs_still_waiting() {
        let f = fixture("post-scan-requeue");
        let job_ids = enqueue_default_music_post_scan_jobs(&f.conn, &f.library_id).unwrap();
        let claim = || {
            claim_next_post_scan_job(&f.conn, PostScanLane::Music)
                .unwrap()
                .map(|job| job.job_id)
        };
        let first = claim().expect("a job to claim");
        requeue_post_scan_job(&f.conn, &first).unwrap();
        for _ in 1..job_ids.len() {
            let next = claim().expect("a waiting job");
            assert_ne!(next, first);
            mark_post_scan_done(&f.conn, &next).unwrap();
        }
        assert_eq!(claim(), Some(first.clone()));

        // Stopped by an admin while running: it stays stopped.
        fail_post_scan_job(&f.conn, &first.to_string()).unwrap();
        requeue_post_scan_job(&f.conn, &first).unwrap();
        assert_eq!(claim(), None);
    }

    #[test]
    fn reset_orphaned_post_scan_jobs_marks_running_jobs_failed() {
        let f = fixture("post-scan-orphaned");
        enqueue_default_music_post_scan_jobs(&f.conn, &f.library_id).unwrap();
        claim_next_post_scan_job(&f.conn, PostScanLane::Music).unwrap();
        let reset = reset_orphaned_post_scan_jobs(&f.conn).unwrap();
        assert_eq!(reset, 1);
    }

    #[test]
    fn enqueue_missing_artist_identity_backfill_jobs_targets_libraries_with_gaps() {
        let f = fixture("post-scan-backfill");
        upsert_scanned_track(
            &f.conn,
            &scanned_track(&f.library_id, "/music/backfill.mp3", "Backfill Track"),
        )
        .unwrap();
        // Freshly scanned artists have no external identity set on any provider.
        let queued = enqueue_missing_artist_identity_backfill_jobs(&f.conn).unwrap();
        assert_eq!(queued, 1);
    }

    #[test]
    fn library_crud_rejects_duplicate_names_and_removing_the_last_folder() {
        let f = fixture("library-crud");
        let dup = create_library(
            &f.conn,
            CreateLibraryInput {
                folders: vec!["/some/other/path".to_string()],
                name: Some("Test Library".to_string()),
                library_type: None,
                scanner_profile: None,
                metadata_mode: None,
            },
        );
        assert!(matches!(dup, Err(JobError::DuplicateLibraryName)));

        let folder_id: EntityId = f
            .conn
            .query_row(
                "SELECT id FROM library_folders WHERE library_id=?1",
                [&f.library_id],
                |r| r.get(0),
            )
            .unwrap();
        let removed =
            remove_library_folder(&f.conn, &f.library_id.to_string(), &folder_id.to_string());
        assert!(matches!(removed, Err(JobError::LastFolder)));

        let renamed =
            rename_library(&f.conn, &f.library_id.to_string(), "Renamed Library").unwrap();
        assert_eq!(renamed.name, "Renamed Library");

        delete_library(&f.conn, &f.library_id.to_string()).unwrap();
        let count: i64 = f
            .conn
            .query_row("SELECT COUNT(*) FROM libraries", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn schedule_crud_round_trips_and_deletes() {
        let f = fixture("schedule-crud");
        let schedule = upsert_schedule(&f.conn, &f.library_id, true, 12.0).unwrap();
        assert_eq!(schedule.frequency_hours, 12.0);

        let fetched = get_schedule(&f.conn, &f.library_id).unwrap().unwrap();
        assert_eq!(fetched.frequency_hours, 12.0);

        let all = list_schedules(&f.conn).unwrap();
        assert_eq!(all.len(), 1);

        delete_schedule(&f.conn, &f.library_id.to_string()).unwrap();
        assert_eq!(list_schedules(&f.conn).unwrap().len(), 0);
    }

    #[test]
    fn queue_snapshot_reflects_pending_scan_and_post_scan_jobs() {
        let f = fixture("queue-snapshot");
        enqueue_scan_job(&f.conn, &f.library_id.to_string()).unwrap();
        enqueue_default_music_post_scan_jobs(&f.conn, &f.library_id).unwrap();
        let snapshot = queue_snapshot(&f.conn).unwrap();
        assert!(!snapshot.queues.scan.is_empty());
        assert!(!snapshot.queues.post_scan.is_empty());
    }

    #[test]
    fn cancel_fail_and_retry_post_scan_job_state_transitions() {
        let f = fixture("post-scan-cancel-retry");
        let job_ids = enqueue_default_music_post_scan_jobs(&f.conn, &f.library_id).unwrap();
        let job_id = job_ids[0].to_string();

        cancel_post_scan_job(&f.conn, &job_id).unwrap();
        let status: String = f
            .conn
            .query_row(
                "SELECT status FROM post_scan_jobs WHERE id=?1",
                [&job_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status, "cancelled");

        // Cancelled jobs can be retried back to pending.
        retry_post_scan_job(&f.conn, &job_id).unwrap();
        let status_after_retry: String = f
            .conn
            .query_row(
                "SELECT status FROM post_scan_jobs WHERE id=?1",
                [&job_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status_after_retry, "pending");
    }

    // -- Artist consolidation: alias resolution (§6.3) --------------------

    #[test]
    fn upsert_artist_resolves_via_alias_instead_of_creating_a_duplicate() {
        let f = fixture("alias-resolution");
        // Simulate a merge having already happened: a master artist exists,
        // and the pre-merge name is registered as an alias pointing at it.
        let master_id = upsert_artist(&f.conn, "Madonna").unwrap();
        f.conn
            .execute(
                "INSERT INTO artist_name_aliases(alias_name_normalized, artist_id) VALUES('madonna ciccone', ?1)",
                params![master_id],
            )
            .unwrap();

        let resolved = upsert_artist(&f.conn, "Madonna Ciccone").unwrap();
        assert_eq!(resolved, master_id);

        let artist_count: i64 = f
            .conn
            .query_row("SELECT COUNT(*) FROM artists", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            artist_count, 1,
            "alias should resolve, not create a duplicate row"
        );
    }

    #[test]
    fn upsert_scanned_track_rescan_resolves_pre_merge_name_via_alias() {
        let f = fixture("alias-rescan");
        let master_id = upsert_artist(&f.conn, "Madonna").unwrap();
        f.conn
            .execute(
                "INSERT INTO artist_name_aliases(alias_name_normalized, artist_id) VALUES('madonna ciccone', ?1)",
                params![master_id],
            )
            .unwrap();

        let mut input = scanned_track(&f.library_id, "D:\\Music\\track.mp3", "Song");
        input.artist = "Madonna Ciccone".to_string();
        upsert_scanned_track(&f.conn, &input).unwrap();

        let track_artist: EntityId = f
            .conn
            .query_row(
                "SELECT artist_id FROM tracks WHERE file_path = ?1",
                [&input.file_path],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            track_artist, master_id,
            "a rescan whose tag text still says a pre-merge name must resolve back \
             to the merge master, not recreate the old duplicate artist row"
        );
    }
}
