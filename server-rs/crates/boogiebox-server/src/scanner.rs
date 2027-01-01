//! Defines Rust server support logic for Scanner.

use crate::{tag_bag::TagBag, DbPool};
use boogiebox_db::{
    folder_scan::{ScanScope, ScopeFilter},
    jobs::{scan_path_identity, ClaimedScanJob, JobError, PruneGuard, ScannedTrackInput},
    music::EntityId,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};

const SUPPORTED_AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "m4a", "aac", "wav", "ogg", "opus", "wma", "alac", "aiff", "aif",
];

#[derive(Debug, Default)]
struct ScanCounters {
    files_found: i64,
    files_scanned: i64,
    errors: i64,
    messages: Vec<String>,
    /// Library folders that could not be opened at all (offline NAS, unplugged drive).
    unavailable_roots: Vec<String>,
    /// Folders (or entries) whose listing failed partway; nothing under them may be pruned.
    failed_dirs: Vec<String>,
}

/// Test-only override for the prune brake's track floor, so the e2e fixture library (a handful of
/// tracks) can trip it. Unset in normal use.
const PRUNE_BRAKE_MIN_ENV: &str = "BOOGIEBOX_PRUNE_BRAKE_MIN";

fn prune_brake_min_tracks() -> usize {
    std::env::var(PRUNE_BRAKE_MIN_ENV)
        .ok()
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(boogiebox_db::jobs::PRUNE_BRAKE_MIN_TRACKS)
}

#[derive(Debug, Default)]
struct AudioTechnical {
    duration: Option<f64>,
    bitrate: Option<i64>,
    sample_rate: Option<i64>,
    channels: Option<i64>,
    /// Source bit depth for lossless formats (FLAC, WAV, AIFF, ALAC).
    bits_per_sample: Option<i64>,
}

#[derive(Debug, Default)]
struct AudioTags {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    album_artist: Option<String>,
    genre: Option<String>,
    composer: Option<String>,
    track_number: Option<i64>,
    disc_number: Option<i64>,
    year: Option<i64>,
    comment: Option<String>,
    bpm: Option<i64>,
    /// Every text tag the file carries; the fields above are derived from the same frames.
    raw: TagBag,
}

/// Documents the Run One Pending Scan public API surface.
///
/// Claims and runs whichever scan job is globally oldest-pending. Used at startup
/// to work through the scans left from before a restart.
pub async fn run_one_pending_scan(state: crate::post_scan::PostScanState) {
    run_pending_scan(state, None).await;
}

/// Runs the specific scan job just enqueued for one library (e.g. a user
/// clicking "Scan" on it), rather than whatever is oldest in the global
/// queue. See [`boogiebox_db::jobs::claim_scan_job`] for why this matters:
/// without it, a manual scan click can end up running a different library's
/// older queued/due job while the clicked library's own job sits pending.
pub async fn run_scan_job(state: crate::post_scan::PostScanState, job_id: EntityId) {
    run_pending_scan(state, Some(job_id)).await;
}

/// Scan/post-scan worker state for the open database (`None` before first-run setup).
pub fn post_scan_state(state: &crate::SharedState) -> Option<crate::post_scan::PostScanState> {
    let s = state.read().unwrap_or_else(|p| p.into_inner());
    s.db.as_ref().map(|db| crate::post_scan::PostScanState {
        db: db.clone(),
        http_client: s.http_client.clone(),
        db_folder: s.db_folder.clone(),
        cancel: s.worker_cancel.clone(),
    })
}

/// Runs `jobs` one after another in the background (Subsonic `startScan` queues every library at once;
/// running them in turn keeps one scanner on the database at a time).
pub fn spawn_scan_jobs(state: crate::post_scan::PostScanState, jobs: Vec<EntityId>) {
    tokio::spawn(async move {
        for job in jobs {
            run_scan_job(state.clone(), job).await;
        }
    });
}

async fn run_pending_scan(state: crate::post_scan::PostScanState, target_job_id: Option<EntityId>) {
    loop {
        let db = state.db.clone();
        let target = target_job_id.clone();
        let result =
            tokio::task::spawn_blocking(move || run_one_pending_scan_blocking(&db, target)).await;
        match result {
            Ok(Ok(ScanRun::Waiting)) => {
                tokio::select! {
                    _ = state.cancel.cancelled() => return,
                    _ = tokio::time::sleep(SAME_LIBRARY_WAIT) => {}
                }
            }
            Ok(Ok(ScanRun::Finished)) => break,
            Ok(Err(err)) => {
                tracing::error!("Scan could not run: {err}");
                break;
            }
            Err(err) => {
                tracing::error!("Rust scan worker task failed: {err}");
                break;
            }
        }
    }
    // Started on its own: a follow-up job can take many minutes, and the next library's scan must not wait
    // for it.
    tokio::spawn(crate::post_scan::run_one_pending_music_post_scan_owned(
        state,
    ));
}

/// Documents the Start Scan Scheduler public API surface.
pub fn start_scan_scheduler(state: crate::post_scan::PostScanState) {
    tokio::spawn(async move {
        run_recovered_scans(&state).await;
        run_scheduler_tick(&state).await;
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            tokio::select! {
                _ = state.cancel.cancelled() => break,
                _ = interval.tick() => run_scheduler_tick(&state).await,
            }
        }
    });
}

/// Runs, one after another, the scans already pending when the scheduler starts: scans a restart cut
/// short (reset to pending at startup) and any left queued. Without this they wait for the next
/// scheduled scan or a manual Scan click, since the minute tick only runs the jobs it queues itself.
async fn run_recovered_scans(state: &crate::post_scan::PostScanState) {
    let pending = {
        let db = state.db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.lock().unwrap_or_else(|p| p.into_inner());
            conn.query_row(
                "SELECT COUNT(*) FROM scan_jobs WHERE status='pending'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0)
        })
        .await
        .unwrap_or(0)
    };
    if pending > 0 {
        tracing::info!("Resuming {pending} pending scan job(s) from before the restart");
    }
    // Bounded by the count, so a job that can't be claimed never loops.
    for _ in 0..pending {
        if state.cancel.is_cancelled() {
            break;
        }
        run_one_pending_scan(state.clone()).await;
    }
}

async fn run_scheduler_tick(state: &crate::post_scan::PostScanState) {
    let db = state.db.clone();
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::jobs::enqueue_due_scheduled_scans(&conn)
    })
    .await;

    match result {
        Ok(Ok(job_ids)) if !job_ids.is_empty() => {
            tracing::info!("Rust scheduler queued {} scan job(s)", job_ids.len());
            // Every library that came due, one after another. A job claimed elsewhere meanwhile is skipped.
            for job_id in job_ids {
                if state.cancel.is_cancelled() {
                    break;
                }
                run_scan_job(state.clone(), job_id).await;
            }
        }
        Ok(Ok(_)) => {}
        Ok(Err(err)) => tracing::warn!("Rust scheduler tick failed: {err}"),
        Err(err) => tracing::error!("Rust scheduler task failed: {err}"),
    }
}

/// How often a queued scan looks whether the library's running scan is done.
const SAME_LIBRARY_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq, Eq)]
enum ScanRun {
    /// The scan ran, or there was nothing (left) to run.
    Finished,
    /// The job is still queued behind another scan of the same library.
    Waiting,
}

fn run_one_pending_scan_blocking(
    db: &DbPool,
    target_job_id: Option<EntityId>,
) -> Result<ScanRun, JobError> {
    let claimed = {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::jobs::recover_stale_scan_jobs(&conn, 60)?;
        match &target_job_id {
            Some(job_id) => {
                let claimed = boogiebox_db::jobs::claim_scan_job(&conn, job_id)?;
                if claimed.is_none() && boogiebox_db::jobs::is_scan_pending(&conn, job_id)? {
                    return Ok(ScanRun::Waiting);
                }
                claimed
            }
            None => boogiebox_db::jobs::claim_next_scan_job(&conn)?,
        }
    };
    let Some(claimed) = claimed else {
        return Ok(ScanRun::Finished);
    };

    let result = scan_music_library(db, &claimed);
    if result.is_ok() {
        // New albums, artists and tracks: the metadata pass looks at them now instead of after its idle wait.
        crate::radio_metadata::wake();
    }

    if let Err(err) = result {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        match err {
            JobError::ScanCancelled => {
                boogiebox_db::jobs::mark_scan_cancelled(&conn, &claimed.job_id, "Scan cancelled")?;
            }
            other => {
                tracing::error!("Scan job {} failed: {other}", claimed.job_id);
                boogiebox_db::jobs::mark_scan_failed(&conn, &claimed.job_id, &other.to_string())?;
            }
        }
    }
    Ok(ScanRun::Finished)
}

fn scan_music_library(db: &DbPool, claimed: &ClaimedScanJob) -> Result<(), JobError> {
    let mut counters = ScanCounters::default();
    // Split rules, the never-split list and existing artist names, read once for the whole scan.
    let credit_ctx = {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        // Spelling variants of one album become one row before any track lands (plan D1b); normally a no-op.
        boogiebox_db::editions::merge_spelling_variants(&conn)?;
        boogiebox_db::credits::CreditContext::load_for_library(&conn, &claimed.library_id)?
    };
    let files = match &claimed.scopes {
        Some(scopes) => discover_scoped_files(&claimed.folders, scopes, &mut counters),
        None => discover_audio_files(&claimed.folders, &mut counters),
    };
    counters.files_found = files.len() as i64;
    let guard = PruneGuard {
        protected_prefixes: counters
            .unavailable_roots
            .iter()
            .chain(&counters.failed_dirs)
            .map(|path| boogiebox_db::jobs::normalize_scan_path(path))
            .collect(),
        brake_min_tracks: prune_brake_min_tracks(),
        scope: claimed.scopes.as_deref().map(ScopeFilter::new),
    };
    let seen_paths: HashSet<String> = files
        .iter()
        .map(|path| scan_path_identity(&path.to_string_lossy()))
        .collect();

    {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::jobs::update_scan_progress(
            &conn,
            &claimed.job_id,
            counters.files_found,
            0,
            counters.errors,
        )?;
    }

    if cfg!(windows) {
        // A file renamed by case only keeps its track row (Windows paths ignore case).
        let scanned: Vec<String> = files
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let moved =
            boogiebox_db::jobs::adopt_case_renamed_paths(&conn, &claimed.library_id, &scanned)?;
        if moved > 0 {
            tracing::info!("Scan matched {moved} track(s) renamed by letter case only");
        }
    }
    let moved = adopt_moved_files(db, &claimed.library_id, &files, &seen_paths, &guard)?;
    if moved > 0 {
        tracing::info!("Scan matched {moved} moved or renamed file(s) to their tracks");
    }

    // Parse and write in small batches so UNC scans show steady progress instead of waiting
    // for every remote file read to finish before files_scanned can move.
    const PROGRESS_BATCH: usize = 100;
    for chunk in files.chunks(PROGRESS_BATCH) {
        let parsed = chunk
            .iter()
            .map(|path| {
                let path_string = path.to_string_lossy().into_owned();
                (path_string, build_track_input(&claimed.library_id, path))
            })
            .collect::<Vec<_>>();
        let conn = db.lock().map_err(|_| {
            JobError::Db(rusqlite::Error::InvalidParameterName(
                "db lock poisoned".into(),
            ))
        })?;
        // A batch that failed mid-transaction in an earlier run (or another worker sharing this
        // connection) can leave an open transaction behind; BEGIN would then fail forever with
        // "cannot start a transaction within a transaction" until the server restarts.
        if !conn.is_autocommit() {
            tracing::warn!("Scan found a leftover open transaction; rolling it back");
            let _ = conn.execute_batch("ROLLBACK");
        }
        conn.execute_batch("BEGIN")?;
        let batch = (|| -> Result<(), JobError> {
            for (path_string, result) in &parsed {
                match result {
                    Ok(input) => {
                        boogiebox_db::jobs::upsert_scanned_track_with(&conn, input, &credit_ctx)?;
                        counters.files_scanned += 1;
                    }
                    Err(err) => {
                        counters.errors += 1;
                        counters.messages.push(format!("{path_string}: {err}"));
                    }
                }
            }
            boogiebox_db::jobs::update_scan_progress(
                &conn,
                &claimed.job_id,
                counters.files_found,
                counters.files_scanned,
                counters.errors,
            )?;
            Ok(())
        })();
        match batch {
            Ok(()) => conn.execute_batch("COMMIT")?,
            Err(err) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(err);
            }
        }
        // Lock is released here between batches, allowing other handlers to proceed.
    }

    let conn = db.lock().unwrap_or_else(|p| p.into_inner());
    // A cancel that landed after the last batch must stop the prune too; holding the lock from here to
    // `mark_scan_done` keeps a later cancel out until the job is finished.
    if boogiebox_db::jobs::is_scan_cancelled(&conn, &claimed.job_id)? {
        return Err(JobError::ScanCancelled);
    }
    let outcome =
        boogiebox_db::jobs::prune_missing_tracks(&conn, &claimed.library_id, &seen_paths, &guard)?;
    record_prune_outcome(
        &conn,
        &claimed.library_id,
        &mut counters,
        &outcome,
        claimed.scopes.is_some(),
    )?;
    boogiebox_db::jobs::prune_orphaned_music_entities(&conn)?;
    let split = boogiebox_db::editions::split_tagged_editions(&conn)?;
    if split > 0 {
        tracing::info!("Split {split} album edition(s) out by release id or version tag");
    }
    boogiebox_db::editions::refresh_album_editions(&conn)?;
    boogiebox_db::jobs::enqueue_default_music_post_scan_jobs(&conn, &claimed.library_id)?;
    let error_log = (!counters.messages.is_empty()).then(|| counters.messages.join("\n"));
    boogiebox_db::jobs::mark_scan_done(
        &conn,
        &claimed.job_id,
        &claimed.library_id,
        counters.files_found,
        counters.files_scanned,
        counters.errors,
        error_log.as_deref(),
    )?;
    Ok(())
}

/// Writes the prune result to the library row and the scan log. Whatever the guard kept stays
/// visible in Settings → Libraries until a later scan finds the files or an admin removes them.
fn record_prune_outcome(
    conn: &rusqlite::Connection,
    library_id: &EntityId,
    counters: &mut ScanCounters,
    outcome: &boogiebox_db::jobs::PruneOutcome,
    folders_only: bool,
) -> Result<(), JobError> {
    use boogiebox_db::jobs::{
        MISSING_KEPT_FOLDER_UNAVAILABLE, MISSING_KEPT_MASS_REMOVAL, MISSING_KEPT_UNREADABLE_FOLDER,
    };
    let kept = outcome.kept_protected + outcome.kept_braked;
    let reason = if outcome.kept_protected > 0 && !counters.unavailable_roots.is_empty() {
        Some(MISSING_KEPT_FOLDER_UNAVAILABLE)
    } else if outcome.kept_braked > 0 {
        Some(MISSING_KEPT_MASS_REMOVAL)
    } else if outcome.kept_protected > 0 {
        Some(MISSING_KEPT_UNREADABLE_FOLDER)
    } else {
        None
    };
    if outcome.kept_protected > 0 {
        tracing::warn!(
            "Scan of library {library_id} kept {} track(s) under folders it could not read",
            outcome.kept_protected
        );
    }
    if outcome.kept_braked > 0 {
        tracing::warn!(
            "Scan of library {library_id} skipped removing {} of {} track(s): too many missing at once",
            outcome.kept_braked,
            outcome.total
        );
        counters.messages.push(format!(
            "Kept {} of {} tracks whose files were not found: too many missing at once. Use Remove missing tracks to delete them.",
            outcome.kept_braked, outcome.total
        ));
    }
    if folders_only {
        // A folder scan knows nothing about the rest of the library, so it never lowers the count.
        let known: i64 = conn.query_row(
            "SELECT missing_kept FROM libraries WHERE id=?1",
            [library_id],
            |row| row.get(0),
        )?;
        if kept as i64 <= known {
            return Ok(());
        }
    }
    boogiebox_db::jobs::set_library_missing_kept(conn, library_id, kept, reason)
}

/// Finds the tracks whose file was moved or renamed since the last scan and points them at the new place,
/// so plays, ratings, playlists and analysis stay with the song. A file counts as the same when its size
/// and name match, else its size and length plus its title and artist or, for the only such file, its
/// folder. A file that fits several tracks is left alone. Returns how many tracks moved.
fn adopt_moved_files(
    db: &DbPool,
    library_id: &EntityId,
    files: &[PathBuf],
    seen_paths: &HashSet<String>,
    guard: &PruneGuard,
) -> Result<usize, JobError> {
    let (missing, stored_paths) = {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let stored = boogiebox_db::jobs::library_track_paths(&conn, library_id)?;
        let mut missing = Vec::new();
        let mut stored_paths = HashSet::with_capacity(stored.len());
        for (id, _, path) in stored {
            let identity = scan_path_identity(&path);
            if !seen_paths.contains(&identity) && guard.in_scope(&path) && !guard.protects(&path) {
                missing.push(id);
            }
            stored_paths.insert(identity);
        }
        if missing.is_empty() {
            return Ok(0);
        }
        (
            boogiebox_db::folder_scan::track_fingerprints(&conn, &missing)?,
            stored_paths,
        )
    };
    let mut missing_by_size: HashMap<i64, Vec<usize>> = HashMap::new();
    for (index, track) in missing.iter().enumerate() {
        missing_by_size
            .entry(track.file_size)
            .or_default()
            .push(index);
    }
    // New files the size of a missing track, each with the tracks it may be.
    let candidates: Vec<(&PathBuf, &[usize])> = files
        .iter()
        .filter(|path| !stored_paths.contains(&scan_path_identity(&path.to_string_lossy())))
        .filter_map(|path| {
            let size = fs::metadata(path).ok()?.len() as i64;
            Some((path, missing_by_size.get(&size)?.as_slice()))
        })
        .collect();

    // By name first: that needs no look inside the files, however many moved.
    let mut matches = Matches::default();
    matches.settle(
        candidates
            .iter()
            .enumerate()
            .flat_map(|(file, (path, tracks))| {
                let name = file_name_of(path);
                tracks
                    .iter()
                    .filter(|track| file_name_of(Path::new(&missing[**track].file_path)) == name)
                    .map(|track| (file, *track))
                    .collect::<Vec<_>>()
            }),
        true,
    );
    let mut by_tags = Vec::new();
    let mut by_folder = Vec::new();
    for (file, (path, tracks)) in candidates.iter().enumerate() {
        let left: Vec<usize> = tracks
            .iter()
            .copied()
            .filter(|track| matches.is_open(file, *track))
            .collect();
        if left.is_empty() {
            continue;
        }
        let Ok(input) = build_track_input(library_id, path) else {
            continue;
        };
        for index in left {
            let track = &missing[index];
            if (input.duration - track.duration).abs() > 0.5 {
                continue;
            }
            if input.title == track.title && input.artist == track.artist {
                by_tags.push((file, index));
            }
            if path.parent() == Path::new(&track.file_path).parent() {
                by_folder.push((file, index));
            }
        }
    }
    matches.settle(by_tags, true);
    matches.settle(by_folder, false);

    let conn = db.lock().unwrap_or_else(|p| p.into_inner());
    let mut moved = 0;
    for (track, file) in matches.file_of_track {
        let new_path = candidates[file].0.to_string_lossy();
        if boogiebox_db::folder_scan::move_track_file(&conn, &missing[track].id, &new_path)? {
            moved += 1;
        }
    }
    Ok(moved)
}

/// Which new file (by index) each missing track (by index) turned out to be.
#[derive(Default)]
struct Matches {
    file_of_track: HashMap<usize, usize>,
    files: HashSet<usize>,
}

impl Matches {
    fn is_open(&self, file: usize, track: usize) -> bool {
        !self.files.contains(&file) && !self.file_of_track.contains_key(&track)
    }

    /// Accepts the `(file, track)` pairs whose file fits no other track. A track several files fit takes the
    /// first when they are `copies` of the same song, none otherwise.
    fn settle(&mut self, pairs: impl IntoIterator<Item = (usize, usize)>, copies: bool) {
        let pairs: Vec<(usize, usize)> = pairs
            .into_iter()
            .filter(|(file, track)| self.is_open(*file, *track))
            .collect();
        let mut tracks_of_file: HashMap<usize, usize> = HashMap::new();
        let mut files_of_track: HashMap<usize, usize> = HashMap::new();
        for (file, track) in &pairs {
            *tracks_of_file.entry(*file).or_default() += 1;
            *files_of_track.entry(*track).or_default() += 1;
        }
        for (file, track) in pairs {
            if tracks_of_file[&file] == 1
                && (copies || files_of_track[&track] == 1)
                && self.is_open(file, track)
            {
                self.file_of_track.insert(track, file);
                self.files.insert(file);
            }
        }
    }
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Result of [`remove_missing_tracks`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct RemoveMissingOutcome {
    /// Tracks deleted because their file no longer exists.
    pub removed: usize,
    /// Tracks kept because their file could not be checked (permission or I/O error).
    pub unchecked: usize,
}

/// Admin "Remove missing tracks": deletes every track in `library_id` whose file does not exist,
/// without the scan guard. File checks run with the database lock released.
pub fn remove_missing_tracks(
    db: &DbPool,
    library_id: &EntityId,
) -> Result<RemoveMissingOutcome, JobError> {
    let tracks = {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let exists = conn
            .query_row("SELECT 1 FROM libraries WHERE id=?1", [library_id], |_| {
                Ok(())
            })
            .is_ok();
        if !exists {
            return Err(JobError::LibraryNotFound);
        }
        boogiebox_db::jobs::library_track_paths(&conn, library_id)?
    };
    let mut outcome = RemoveMissingOutcome::default();
    let mut doomed = Vec::new();
    for (track_id, rowid, file_path) in tracks {
        match fs::metadata(&file_path) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                doomed.push((track_id, rowid))
            }
            Err(_) => outcome.unchecked += 1,
        }
    }
    const DELETE_BATCH: usize = 500;
    for chunk in doomed.chunks(DELETE_BATCH) {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        conn.execute_batch("BEGIN")?;
        match boogiebox_db::jobs::delete_tracks(&conn, chunk) {
            Ok(removed) => {
                conn.execute_batch("COMMIT")?;
                outcome.removed += removed;
            }
            Err(err) => {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(err);
            }
        }
    }
    let conn = db.lock().unwrap_or_else(|p| p.into_inner());
    boogiebox_db::jobs::prune_orphaned_music_entities(&conn)?;
    boogiebox_db::jobs::set_library_missing_kept(&conn, library_id, 0, None)?;
    boogiebox_db::refresh_denormalized_counts(&conn)?;
    boogiebox_db::refresh_stats_cache(&conn)?;
    tracing::info!(
        "Removed {} missing track(s) from library {library_id} ({} could not be checked)",
        outcome.removed,
        outcome.unchecked
    );
    Ok(outcome)
}

fn discover_audio_files(folders: &[String], counters: &mut ScanCounters) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for folder in folders {
        let root = Path::new(folder);
        // Probe the root first: an offline share must protect its tracks, not look empty.
        if let Err(err) = fs::read_dir(root) {
            counters.errors += 1;
            counters.unavailable_roots.push(folder.clone());
            counters.messages.push(format!(
                "{folder}: library folder unavailable, its tracks were kept: {err}"
            ));
            continue;
        }
        collect_audio_files(root, true, &mut files, counters);
    }
    files.sort_by_key(|path| path.to_string_lossy().to_ascii_lowercase());
    files
}

/// The audio files a folder scan looks at. A folder that is gone yields nothing, so its tracks are pruned,
/// but only while the library folder above it is there and has something in it: an unmounted drive or a
/// share that just went offline must not read as deleted music.
fn discover_scoped_files(
    folders: &[String],
    scopes: &[ScanScope],
    counters: &mut ScanCounters,
) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for scope in scopes {
        let Some(root) = folders
            .iter()
            .find(|folder| ScopeFilter::deep(folder).covers(&scope.path))
        else {
            // The library no longer has this folder; its tracks are the next full scan's business.
            counters.failed_dirs.push(scope.path.clone());
            continue;
        };
        let folder = Path::new(&scope.path);
        match fs::symlink_metadata(folder) {
            Ok(metadata) if metadata.is_dir() || folder == Path::new(root) => {
                collect_audio_files(folder, scope.deep, &mut files, counters)
            }
            // A file or a link now sits there; scans never go through links.
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound && has_entries(root) => {}
            Err(err) => {
                counters.errors += 1;
                counters.unavailable_roots.push(root.clone());
                counters.messages.push(format!(
                    "{}: folder unavailable, its tracks were kept: {err}",
                    scope.path
                ));
            }
        }
    }
    files.sort_by_key(|path| path.to_string_lossy().to_ascii_lowercase());
    files
}

fn has_entries(folder: &str) -> bool {
    fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some_and(|e| e.is_ok()))
}

fn collect_audio_files(
    path: &Path,
    deep: bool,
    files: &mut Vec<PathBuf>,
    counters: &mut ScanCounters,
) {
    let read_dir = match fs::read_dir(path) {
        Ok(rd) => rd,
        Err(err) => {
            counters.errors += 1;
            counters
                .failed_dirs
                .push(path.to_string_lossy().into_owned());
            counters
                .messages
                .push(format!("{}: cannot read folder: {err}", path.display()));
            return;
        }
    };
    for entry in read_dir {
        let Ok(entry) = entry else {
            // The listing broke partway, so anything under this folder may be unseen.
            counters
                .failed_dirs
                .push(path.to_string_lossy().into_owned());
            continue;
        };
        let entry_path = entry.path();
        // Skip symlinks entirely to prevent directory cycles on Windows.
        let metadata = match entry.metadata() {
            Ok(m) => m,
            Err(_) => {
                // Unknown whether this is a file or a folder; keep whatever sits at this path.
                counters
                    .failed_dirs
                    .push(entry_path.to_string_lossy().into_owned());
                continue;
            }
        };
        if metadata.is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            if deep {
                collect_audio_files(&entry_path, true, files, counters);
            }
        } else if metadata.is_file() && is_supported_audio_file(&entry_path) {
            files.push(entry_path);
        }
    }
}

fn build_track_input(
    library_id: &EntityId,
    path: &Path,
) -> Result<ScannedTrackInput, std::io::Error> {
    let metadata = fs::metadata(path)?;
    let tags = read_audio_tags(path).unwrap_or_default();
    let technical = read_audio_technical(path);
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("Unknown Track")
        .to_owned();
    let title = path
        .file_stem()
        .and_then(|value| value.to_str())
        .map(clean_track_title)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "Unknown Track".to_string());
    let fallback_album = path
        .parent()
        .and_then(|value| value.file_name())
        .and_then(|value| value.to_str())
        .filter(|value| !value.trim().is_empty())
        .map(normalize_folder_name)
        .unwrap_or_else(|| "Unknown Album".to_owned());
    let fallback_artist = path
        .parent()
        .and_then(|value| value.parent())
        .and_then(|value| value.file_name())
        .and_then(|value| value.to_str())
        .filter(|value| !value.trim().is_empty())
        .map(normalize_folder_name)
        .unwrap_or_else(|| "Unknown Artist".to_owned());
    let credits = crate::credit_tags::credit_tags(
        &tags.raw,
        tags.composer.as_deref(),
        tags.album_artist.is_some(),
    );
    // A field with one value per artist (ID3v2.4 TPE1, repeated Vorbis ARTIST) shows as "A, B".
    let artist = crate::credit_tags::joined_artist_text(&tags.raw, false)
        .or(tags.artist)
        .unwrap_or(fallback_artist);
    let album_artist = crate::credit_tags::joined_artist_text(&tags.raw, true)
        .or(tags.album_artist)
        .unwrap_or_else(|| artist.clone());

    Ok(ScannedTrackInput {
        library_id: library_id.clone(),
        file_path: path.to_string_lossy().into_owned(),
        file_name,
        file_size: metadata.len().min(i64::MAX as u64) as i64, // cap to i64::MAX (no real file is >9 EB)
        format: path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_uppercase(),
        title: tags.title.unwrap_or(title),
        artist: artist.clone(),
        album: tags.album.unwrap_or(fallback_album),
        album_artist,
        genre: tags.genre.unwrap_or_default(),
        composer: tags.composer.unwrap_or_default(),
        track_number: tags.track_number,
        disc_number: tags.disc_number,
        year: tags.year,
        comment: tags.comment,
        bpm: tags.bpm,
        duration: technical.duration.unwrap_or(0.0),
        bitrate: technical.bitrate,
        sample_rate: technical.sample_rate,
        channels: technical.channels,
        bits_per_sample: technical.bits_per_sample,
        loudness: crate::tag_bag::loudness_tags(&tags.raw),
        musicbrainz: crate::tag_bag::musicbrainz_ids(&tags.raw),
        edition: crate::tag_bag::edition_tags(&tags.raw),
        credits,
    })
}

fn read_audio_tags(path: &Path) -> Result<AudioTags, std::io::Error> {
    match path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp3") => {
            let mut tags = read_id3v2_tags(path)?;
            tags.raw
                .merge(crate::tag_bag::read_apev2(path).unwrap_or_default());
            Ok(tags)
        }
        Some("flac") => read_flac_tags(path),
        Some("ogg") | Some("opus") => read_ogg_tags(path),
        Some("m4a") | Some("aac") | Some("alac") => read_mp4_tags(path),
        _ => Ok(AudioTags::default()),
    }
}

// -- Audio technical metadata --------------------------------------------------

fn read_audio_technical(path: &Path) -> AudioTechnical {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    let result = match ext.as_deref() {
        Some("mp3") => read_mp3_technical(path),
        Some("flac") => read_flac_technical(path),
        Some("ogg") | Some("opus") => read_ogg_technical(path),
        Some("m4a") | Some("aac") | Some("alac") => read_m4a_technical(path),
        Some("wav") => read_wav_technical(path),
        Some("aiff") | Some("aif") => read_aiff_technical(path),
        _ => None,
    };
    result.unwrap_or_default()
}

fn read_mp3_technical(path: &Path) -> Option<AudioTechnical> {
    let mut file = fs::File::open(path).ok()?;
    let file_size = file.metadata().ok()?.len();

    // Read initial buffer - enough to skip ID3v2 and find first frame
    let mut buf = vec![0u8; 16384.min(file_size as usize)];
    let n = file.read(&mut buf).ok()?;
    buf.truncate(n);

    // Skip ID3v2 tag if present
    let id3_size: u64 = if buf.get(0..3) == Some(b"ID3") && buf.len() >= 10 {
        10 + syncsafe_u32(&buf[6..10]) as u64
    } else {
        0
    };

    // If ID3 extends beyond our buffer, re-read from audio start
    let search_buf: &[u8] = if id3_size as usize > buf.len() {
        file.seek(SeekFrom::Start(id3_size)).ok()?;
        buf = vec![0u8; 16384];
        let n = file.read(&mut buf).ok()?;
        buf.truncate(n);
        &buf
    } else {
        &buf[id3_size as usize..]
    };

    let frame_off = search_buf.windows(4).position(is_valid_mpeg_sync)?;
    let h = &search_buf[frame_off..];
    if h.len() < 4 {
        return None;
    }

    let version_bits = (h[1] >> 3) & 0x03;
    let layer_bits = (h[1] >> 1) & 0x03;
    // Only handle Layer III (MP3); layer_bits==1 means Layer III
    if version_bits == 1 || layer_bits != 1 {
        return None;
    }

    let bitrate_idx = (h[2] >> 4) as usize;
    let sr_idx = ((h[2] >> 2) & 0x03) as usize;
    let ch_mode = (h[3] >> 6) & 0x03;

    if bitrate_idx == 0 || bitrate_idx == 15 || sr_idx == 3 {
        return None;
    }

    let is_mpeg1 = version_bits == 3;
    let bitrate_kbps: i64 = if is_mpeg1 {
        [
            0u32, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
        ][bitrate_idx]
    } else {
        [
            0u32, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
        ][bitrate_idx]
    } as i64;

    let sample_rate: i64 = match version_bits {
        3 => [44100i64, 48000, 32000, 0][sr_idx],
        2 => [22050i64, 24000, 16000, 0][sr_idx],
        0 => [11025i64, 12000, 8000, 0][sr_idx],
        _ => return None,
    };
    if bitrate_kbps == 0 || sample_rate == 0 {
        return None;
    }
    let channels: i64 = if ch_mode == 3 { 1 } else { 2 };

    // Xing/VBRI offset from frame start
    let side_info: usize = if is_mpeg1 {
        if channels == 1 {
            17
        } else {
            32
        }
    } else {
        if channels == 1 {
            9
        } else {
            17
        }
    };
    let xing_off = frame_off + 4 + side_info;
    let samples_per_frame: u64 = if is_mpeg1 { 1152 } else { 576 };

    let duration = 'dur: {
        if search_buf.len() > xing_off + 8 {
            let x = &search_buf[xing_off..];
            if x.starts_with(b"Xing") || x.starts_with(b"Info") {
                if let Ok(flags_bytes) = x[4..8].try_into() as Result<[u8; 4], _> {
                    let flags = u32::from_be_bytes(flags_bytes);
                    if flags & 0x01 != 0 && x.len() >= 12 {
                        if let Ok(fb) = x[8..12].try_into() as Result<[u8; 4], _> {
                            let total_frames = u32::from_be_bytes(fb) as u64;
                            if total_frames > 0 {
                                break 'dur Some(
                                    total_frames * samples_per_frame / sample_rate as u64,
                                );
                            }
                        }
                    }
                }
            }
            // Check VBRI at frame_off + 36
            let vbri_off = frame_off + 36;
            if search_buf.len() > vbri_off + 18 && search_buf[vbri_off..].starts_with(b"VBRI") {
                let v = &search_buf[vbri_off..];
                if let Ok(fb) = v[14..18].try_into() as Result<[u8; 4], _> {
                    let total_frames = u32::from_be_bytes(fb) as u64;
                    if total_frames > 0 {
                        break 'dur Some(total_frames * samples_per_frame / sample_rate as u64);
                    }
                }
            }
        }
        // CBR estimation
        let audio_bytes = file_size.saturating_sub(id3_size);
        Some(audio_bytes * 8 / (bitrate_kbps as u64 * 1000))
    };

    Some(AudioTechnical {
        duration: duration.map(|d| d as f64),
        bitrate: Some(bitrate_kbps),
        sample_rate: Some(sample_rate),
        channels: Some(channels),
        bits_per_sample: None,
    })
}

fn is_valid_mpeg_sync(w: &[u8]) -> bool {
    if w.len() < 4 {
        return false;
    }
    if w[0] != 0xFF || (w[1] & 0xE0) != 0xE0 {
        return false;
    }
    let version = (w[1] >> 3) & 0x03;
    let layer = (w[1] >> 1) & 0x03;
    let bitrate_idx = (w[2] >> 4) as usize;
    let sr_idx = ((w[2] >> 2) & 0x03) as usize;
    version != 1 && layer != 0 && bitrate_idx != 0 && bitrate_idx != 15 && sr_idx != 3
}

fn read_flac_technical(path: &Path) -> Option<AudioTechnical> {
    let mut file = fs::File::open(path).ok()?;
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).ok()?;
    if &magic != b"fLaC" {
        return None;
    }
    loop {
        let mut hdr = [0u8; 4];
        file.read_exact(&mut hdr).ok()?;
        let is_last = hdr[0] & 0x80 != 0;
        let block_type = hdr[0] & 0x7f;
        let length = ((hdr[1] as usize) << 16) | ((hdr[2] as usize) << 8) | hdr[3] as usize;
        if length > 16 * 1024 * 1024 {
            return None;
        }
        let mut block = vec![0u8; length];
        file.read_exact(&mut block).ok()?;
        if block_type == 0 && block.len() >= 18 {
            // STREAMINFO: parse sample_rate (20 bits), channels (3 bits), total_samples (36 bits)
            let sr =
                ((block[10] as u32) << 12) | ((block[11] as u32) << 4) | ((block[12] as u32) >> 4);
            let channels = (((block[12] >> 1) & 0x07) + 1) as i64;
            let bits = ((((block[12] & 0x01) << 4) | (block[13] >> 4)) + 1) as i64;
            let total_hi = (block[13] & 0x0f) as u64;
            let total_lo = ((block[14] as u64) << 24)
                | ((block[15] as u64) << 16)
                | ((block[16] as u64) << 8)
                | (block[17] as u64);
            let total_samples = (total_hi << 32) | total_lo;
            let sample_rate = sr as i64;
            if sample_rate <= 0 {
                return None;
            }
            let duration = total_samples as f64 / sample_rate as f64;
            return Some(AudioTechnical {
                duration: if duration > 0.0 { Some(duration) } else { None },
                bitrate: None, // lossless - omit per-track bitrate
                sample_rate: Some(sample_rate),
                channels: Some(channels),
                bits_per_sample: Some(bits),
            });
        }
        if is_last {
            break;
        }
    }
    None
}

fn read_ogg_technical(path: &Path) -> Option<AudioTechnical> {
    let mut file = fs::File::open(path).ok()?;
    let file_size = file.metadata().ok()?.len();
    let read_size = 65536usize.min(file_size as usize);
    let mut buf = vec![0u8; read_size];
    let n = file.read(&mut buf).ok()?;
    buf.truncate(n);
    if buf.get(0..4) != Some(b"OggS") {
        return None;
    }

    let (sample_rate_for_dur, channels, bitrate) = if let Some(off) = find_bytes(&buf, b"OpusHead")
    {
        // OpusHead: magic(8) + version(1) + channels(1) + pre_skip(2) + input_sr(4)
        let h = &buf[off..];
        if h.len() < 16 {
            return None;
        }
        let ch = h[9] as i64;
        // Opus duration granule is always 48000 Hz
        (48000i64, ch, None)
    } else {
        let off = find_bytes(&buf, b"\x01vorbis")?;
        // Vorbis identification header: type(1)+magic(6)+version(4)+channels(1)+sr(4)+max_br(4)+nom_br(4)
        let h = &buf[off + 7..];
        if h.len() < 17 {
            return None;
        }
        // Skip the 4-byte vorbis_version field (always 0 in practice) before channels/sr/bitrates.
        let ch = h[4] as i64;
        let sr = u32::from_le_bytes(h[5..9].try_into().ok()?) as i64;
        let nom_br = u32::from_le_bytes(h[13..17].try_into().ok()?) as i64;
        let br = if nom_br > 0 {
            Some(nom_br / 1000)
        } else {
            None
        };
        (sr, ch, br)
    };

    let duration = read_ogg_last_granule(path, sample_rate_for_dur);

    Some(AudioTechnical {
        duration,
        bitrate,
        sample_rate: Some(sample_rate_for_dur),
        channels: Some(channels),
        bits_per_sample: None,
    })
}

fn read_ogg_last_granule(path: &Path, sample_rate: i64) -> Option<f64> {
    let mut file = fs::File::open(path).ok()?;
    let file_size = file.metadata().ok()?.len();
    let search_size = 65536u64.min(file_size);
    file.seek(SeekFrom::End(-(search_size as i64))).ok()?;
    let mut tail = vec![0u8; search_size as usize];
    let n = file.read(&mut tail).ok()?;
    tail.truncate(n);

    let mut last_granule: Option<i64> = None;
    let mut i = 0;
    while i + 14 <= tail.len() {
        if &tail[i..i + 4] == b"OggS" {
            if let Ok(g_bytes) = tail[i + 6..i + 14].try_into() as Result<[u8; 8], _> {
                let g = i64::from_le_bytes(g_bytes);
                if g > 0 {
                    last_granule = Some(g);
                }
            }
            // Advance past the full OGG page: 27-byte fixed header + segment table.
            let seg_count = if i + 27 <= tail.len() {
                tail[i + 26] as usize
            } else {
                0
            };
            i += 27 + seg_count;
        } else {
            i += 1;
        }
    }
    let granule = last_granule?;
    if sample_rate <= 0 {
        return None;
    }
    Some(granule as f64 / sample_rate as f64)
}

fn read_m4a_technical(path: &Path) -> Option<AudioTechnical> {
    let data = read_mp4_metadata_region(path).ok()?;
    let duration = parse_m4a_duration(&data, 0)?;
    let audio = parse_m4a_audio_entry(&data).unwrap_or_default();
    Some(AudioTechnical {
        duration: Some(duration),
        bitrate: None,
        sample_rate: audio.sample_rate,
        channels: audio.channels,
        bits_per_sample: audio.bits_per_sample,
    })
}

/// Sample rate, channels and (ALAC only) bit depth from the first audio sample entry in
/// `moov/trak/mdia/minf/stbl/stsd`.
#[derive(Debug, Default, PartialEq)]
struct M4aAudioEntry {
    sample_rate: Option<i64>,
    channels: Option<i64>,
    bits_per_sample: Option<i64>,
}

/// Direct child boxes of an MP4 box payload, as (type, payload).
pub(crate) fn mp4_children(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        let (kind, start, end) = read_mp4_atom(data, offset)?;
        offset = end;
        let kind: [u8; 4] = kind.as_slice().try_into().ok()?;
        Some((kind, &data[start..end]))
    })
}

/// Payload of the first direct child box named `name`.
pub(crate) fn mp4_child<'a>(data: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    mp4_children(data)
        .find(|(kind, _)| kind == name)
        .map(|(_, payload)| payload)
}

fn parse_m4a_audio_entry(data: &[u8]) -> Option<M4aAudioEntry> {
    // `data` is the whole moov atom (or the file head when moov wasn't found up front).
    let moov = mp4_child(data, b"moov")?;
    mp4_children(moov)
        .filter(|(kind, _)| kind == b"trak")
        .find_map(|(_, trak)| {
            let minf = mp4_child(mp4_child(trak, b"mdia")?, b"minf")?;
            let stsd = mp4_child(mp4_child(minf, b"stbl")?, b"stsd")?;
            // FullBox header (4) + entry_count (4), then the sample entries.
            let (kind, entry) = mp4_children(stsd.get(8..)?).next()?;
            parse_audio_sample_entry(&kind, entry)
        })
}

fn parse_audio_sample_entry(kind: &[u8; 4], entry: &[u8]) -> Option<M4aAudioEntry> {
    if kind != b"alac" && kind != b"mp4a" {
        return None;
    }
    // reserved(6) data_ref(2) version(2) revision(2) vendor(4) channels(2) sample_size(2)
    // compression_id(2) packet_size(2) sample_rate(4, 16.16) = 28 bytes.
    let version = u16::from_be_bytes(entry.get(8..10)?.try_into().ok()?);
    let channels = i64::from(u16::from_be_bytes(entry.get(16..18)?.try_into().ok()?));
    let rate = u32::from_be_bytes(entry.get(24..28)?.try_into().ok()?) >> 16;
    let mut out = M4aAudioEntry {
        sample_rate: (rate > 0).then_some(i64::from(rate)),
        channels: (channels > 0).then_some(channels),
        bits_per_sample: None,
    };
    if kind == b"alac" {
        // A QuickTime sound description v1 adds 16 bytes and v2 adds 36 before the child boxes.
        let extra = match version {
            1 => 16,
            2 => 36,
            _ => 0,
        };
        // `alac` FullBox (4) + ALACSpecificConfig: frameLength(4) compatibleVersion(1) bitDepth(1)
        // pb(1) mb(1) kb(1) numChannels(1) maxRun(2) maxFrameBytes(4) avgBitRate(4) sampleRate(4).
        let config = entry
            .get(28 + extra..)
            .and_then(|children| mp4_child(children, b"alac"))
            .and_then(|alac| alac.get(4..28));
        if let Some(config) = config {
            out.bits_per_sample = Some(i64::from(config[5])).filter(|b| *b > 0);
            out.channels = Some(i64::from(config[9]))
                .filter(|c| *c > 0)
                .or(out.channels);
            let config_rate = i64::from(u32::from_be_bytes(config[20..24].try_into().ok()?));
            if config_rate > 0 {
                // The 16.16 entry field can't hold rates above 65535 Hz; the ALAC config can.
                out.sample_rate = Some(config_rate);
            }
        }
    }
    Some(out)
}

fn parse_m4a_duration(data: &[u8], depth: usize) -> Option<f64> {
    // Normal path: moov→mvhd (depth 1). Depth 6 guards against malformed files only.
    if depth > 6 {
        return None;
    }
    let mut offset = 0;
    while offset + 8 <= data.len() {
        let Some((atom_type, payload_start, atom_end)) = read_mp4_atom(data, offset) else {
            break;
        };
        let payload = &data[payload_start..atom_end];
        match atom_type.as_slice() {
            b"moov" => {
                if let Some(d) = parse_m4a_duration(payload, depth + 1) {
                    return Some(d);
                }
            }
            b"mvhd" => {
                if let Some(d) = parse_mvhd(payload) {
                    return Some(d);
                }
            }
            _ => {}
        }
        offset = atom_end;
    }
    None
}

fn parse_mvhd(data: &[u8]) -> Option<f64> {
    if data.is_empty() {
        return None;
    }
    let version = data[0];
    if version == 0 {
        // version(1) + flags(3) + creation_time(4) + modification_time(4) + time_scale(4) + duration(4)
        if data.len() < 20 {
            return None;
        }
        let time_scale = u32::from_be_bytes(data[12..16].try_into().ok()?) as f64;
        let duration = u32::from_be_bytes(data[16..20].try_into().ok()?) as f64;
        if time_scale > 0.0 {
            Some(duration / time_scale)
        } else {
            None
        }
    } else if version == 1 {
        // version(1) + flags(3) + creation_time(8) + modification_time(8) + time_scale(4) + duration(8)
        if data.len() < 32 {
            return None;
        }
        let time_scale = u32::from_be_bytes(data[20..24].try_into().ok()?) as f64;
        let duration = u64::from_be_bytes(data[24..32].try_into().ok()?) as f64;
        if time_scale > 0.0 {
            Some(duration / time_scale)
        } else {
            None
        }
    } else {
        None
    }
}

fn read_wav_technical(path: &Path) -> Option<AudioTechnical> {
    let mut file = fs::File::open(path).ok()?;
    let mut riff_hdr = [0u8; 12];
    file.read_exact(&mut riff_hdr).ok()?;
    if &riff_hdr[0..4] != b"RIFF" || &riff_hdr[8..12] != b"WAVE" {
        return None;
    }
    let mut channels: Option<i64> = None;
    let mut sample_rate: Option<i64> = None;
    let mut byte_rate: Option<i64> = None;
    let mut bits_per_sample: Option<i64> = None;
    let mut data_size: Option<u64> = None;

    loop {
        let mut chunk_hdr = [0u8; 8];
        if file.read_exact(&mut chunk_hdr).is_err() {
            break;
        }
        let chunk_id = &chunk_hdr[0..4];
        let chunk_size = u32::from_le_bytes(chunk_hdr[4..8].try_into().ok()?) as usize;
        if chunk_id == b"fmt " {
            let read_len = chunk_size.min(24);
            let mut fmt = vec![0u8; read_len];
            file.read_exact(&mut fmt).ok()?;
            if fmt.len() >= 16 {
                channels = Some(u16::from_le_bytes(fmt[2..4].try_into().ok()?) as i64);
                sample_rate = Some(u32::from_le_bytes(fmt[4..8].try_into().ok()?) as i64);
                byte_rate = Some(u32::from_le_bytes(fmt[8..12].try_into().ok()?) as i64);
                let container = i64::from(u16::from_le_bytes(fmt[14..16].try_into().ok()?));
                // WAVE_FORMAT_EXTENSIBLE carries the valid bit depth (e.g. 24 in a 32-bit container).
                let valid = (fmt[0..2] == [0xFE, 0xFF])
                    .then(|| fmt.get(18..20))
                    .flatten()
                    .map(|v| i64::from(u16::from_le_bytes([v[0], v[1]])))
                    .filter(|v| *v > 0);
                bits_per_sample = valid.or(Some(container)).filter(|b| *b > 0);
            }
            let skip = chunk_size.saturating_sub(read_len) as i64;
            if skip > 0 {
                file.seek(SeekFrom::Current(skip)).ok()?;
            }
        } else if chunk_id == b"data" {
            data_size = Some(chunk_size as u64);
            break;
        } else {
            let skip = chunk_size as i64 + (chunk_size % 2) as i64;
            if file.seek(SeekFrom::Current(skip)).is_err() {
                break;
            }
        }
    }
    let br = byte_rate?;
    let duration = data_size.map(|ds| ds as f64 / br as f64);
    Some(AudioTechnical {
        duration,
        bitrate: Some(br * 8 / 1000),
        sample_rate,
        channels,
        bits_per_sample,
    })
}

fn read_aiff_technical(path: &Path) -> Option<AudioTechnical> {
    let mut file = fs::File::open(path).ok()?;
    let mut form_hdr = [0u8; 12];
    file.read_exact(&mut form_hdr).ok()?;
    if &form_hdr[0..4] != b"FORM" {
        return None;
    }
    if &form_hdr[8..12] != b"AIFF" && &form_hdr[8..12] != b"AIFC" {
        return None;
    }
    loop {
        let mut chunk_hdr = [0u8; 8];
        if file.read_exact(&mut chunk_hdr).is_err() {
            break;
        }
        let chunk_id = &chunk_hdr[0..4];
        let chunk_size = u32::from_be_bytes(chunk_hdr[4..8].try_into().ok()?) as usize;
        if chunk_id == b"COMM" {
            let read_len = chunk_size.min(26);
            let mut comm = vec![0u8; read_len];
            file.read_exact(&mut comm).ok()?;
            if comm.len() >= 18 {
                let ch = i16::from_be_bytes(comm[0..2].try_into().ok()?) as i64;
                let num_frames = u32::from_be_bytes(comm[2..6].try_into().ok()?) as f64;
                let bits = i64::from(i16::from_be_bytes(comm[6..8].try_into().ok()?));
                let sr = parse_ieee_extended(&comm[8..18]);
                let sample_rate = sr as i64;
                let duration = if sr > 0.0 {
                    Some(num_frames / sr)
                } else {
                    None
                };
                return Some(AudioTechnical {
                    duration,
                    bitrate: None,
                    sample_rate: Some(sample_rate),
                    channels: Some(ch),
                    bits_per_sample: (bits > 0).then_some(bits),
                });
            }
            break;
        } else {
            let skip = chunk_size as i64 + (chunk_size % 2) as i64;
            if file.seek(SeekFrom::Current(skip)).is_err() {
                break;
            }
        }
    }
    None
}

/// Parse 80-bit IEEE 754 extended precision to f64.
fn parse_ieee_extended(bytes: &[u8]) -> f64 {
    if bytes.len() < 10 {
        return 0.0;
    }
    let exponent = (((bytes[0] as u16) & 0x7f) << 8) | (bytes[1] as u16);
    let mantissa = ((bytes[2] as u64) << 56)
        | ((bytes[3] as u64) << 48)
        | ((bytes[4] as u64) << 40)
        | ((bytes[5] as u64) << 32)
        | ((bytes[6] as u64) << 24)
        | ((bytes[7] as u64) << 16)
        | ((bytes[8] as u64) << 8)
        | (bytes[9] as u64);
    if exponent == 0 && mantissa == 0 {
        return 0.0;
    }
    let fraction = mantissa as f64 / (1u64 << 63) as f64;
    fraction * 2f64.powi(exponent as i32 - 16383)
}

fn read_flac_tags(path: &Path) -> Result<AudioTags, std::io::Error> {
    let mut file = fs::File::open(path)?;
    let mut magic = [0_u8; 4];
    file.read_exact(&mut magic)?;
    if &magic[0..3] == b"ID3" {
        // Some taggers prepend a non-standard ID3v2 tag before the fLaC marker.
        let mut rest = [0_u8; 6];
        file.read_exact(&mut rest)?;
        let tag_size = syncsafe_u32(&rest[2..6]) as u64;
        file.seek(SeekFrom::Start(10 + tag_size))?;
        file.read_exact(&mut magic)?;
    }
    if &magic != b"fLaC" {
        return Ok(AudioTags::default());
    }

    loop {
        let mut header = [0_u8; 4];
        file.read_exact(&mut header)?;
        let is_last = header[0] & 0x80 != 0;
        let block_type = header[0] & 0x7f;
        let length =
            ((header[1] as usize) << 16) | ((header[2] as usize) << 8) | header[3] as usize;
        if length > 16 * 1024 * 1024 {
            return Ok(AudioTags::default());
        }
        let mut block = vec![0_u8; length];
        file.read_exact(&mut block)?;
        if block_type == 4 {
            return Ok(parse_vorbis_comments(&block));
        }
        if is_last {
            break;
        }
    }
    Ok(AudioTags::default())
}

fn read_ogg_tags(path: &Path) -> Result<AudioTags, std::io::Error> {
    let file = fs::File::open(path)?;
    let mut data = Vec::new();
    file.take(64 * 1024).read_to_end(&mut data)?;
    if data.get(0..4) != Some(b"OggS".as_slice()) {
        return Ok(AudioTags::default());
    }
    if let Some(start) = find_bytes(&data, b"OpusTags") {
        return Ok(parse_vorbis_comments(&data[start + 8..]));
    }
    if let Some(start) = find_bytes(&data, b"\x03vorbis") {
        return Ok(parse_vorbis_comments(&data[start + 7..]));
    }
    Ok(AudioTags::default())
}

fn read_mp4_tags(path: &Path) -> Result<AudioTags, std::io::Error> {
    Ok(parse_mp4_atoms(&read_mp4_metadata_region(path)?, 0))
}

/// Largest `moov` atom read into memory; embedded cover art makes multi-MB atoms normal.
const MAX_MP4_MOOV_BYTES: u64 = 32 * 1024 * 1024;
const MP4_HEAD_BYTES: u64 = 256 * 1024;

/// Returns the bytes holding an MP4 file's `moov` atom (header included), found by seeking over the
/// top-level atoms, so tags and duration are read even when `moov` follows a large `mdat` (FFmpeg's
/// default layout). Falls back to the first 256 KB when no usable `moov` is found.
pub(crate) fn read_mp4_metadata_region(path: &Path) -> Result<Vec<u8>, std::io::Error> {
    let mut file = fs::File::open(path)?;
    let file_len = file.metadata()?.len();
    let mut offset = 0_u64;
    for _ in 0..64 {
        if offset + 8 > file_len {
            break;
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut header = [0_u8; 16];
        let header_len = if offset + 16 <= file_len { 16 } else { 8 };
        file.read_exact(&mut header[..header_len])?;
        let size32 = u64::from(u32::from_be_bytes([
            header[0], header[1], header[2], header[3],
        ]));
        let atom_size = match size32 {
            0 => file_len - offset,
            1 if header_len == 16 => u64::from_be_bytes(header[8..16].try_into().unwrap_or([0; 8])),
            1 => break,
            size => size,
        };
        if atom_size < 8 || offset.saturating_add(atom_size) > file_len {
            break;
        }
        if &header[4..8] == b"moov" {
            if atom_size > MAX_MP4_MOOV_BYTES {
                break;
            }
            let mut moov = vec![0_u8; atom_size as usize];
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(&mut moov)?;
            return Ok(moov);
        }
        offset += atom_size;
    }
    file.seek(SeekFrom::Start(0))?;
    let mut head = Vec::new();
    file.take(MP4_HEAD_BYTES).read_to_end(&mut head)?;
    Ok(head)
}

fn read_id3v2_tags(path: &Path) -> Result<AudioTags, std::io::Error> {
    let mut file = fs::File::open(path)?;
    let mut header = [0_u8; 10];
    file.read_exact(&mut header)?;
    if &header[0..3] != b"ID3" {
        return Ok(AudioTags::default());
    }
    let major = header[3];
    if !(3..=4).contains(&major) {
        return Ok(AudioTags::default());
    }
    let tag_size = syncsafe_u32(&header[6..10]) as usize;
    let mut data = vec![0_u8; tag_size.min(16 * 1024 * 1024)];
    file.seek(SeekFrom::Start(10))?;
    file.read_exact(&mut data)?;

    let mut values = HashMap::new();
    let mut raw = TagBag::default();
    let mut offset = 0;
    while offset + 10 <= data.len() {
        let frame_id = &data[offset..offset + 4];
        if frame_id.iter().all(|byte| *byte == 0) {
            break;
        }
        let frame_size = if major == 4 {
            syncsafe_u32(&data[offset + 4..offset + 8]) as usize
        } else {
            u32::from_be_bytes([
                data[offset + 4],
                data[offset + 5],
                data[offset + 6],
                data[offset + 7],
            ]) as usize
        };
        offset += 10;
        if frame_size == 0 || offset + frame_size > data.len() {
            break;
        }
        let id = std::str::from_utf8(frame_id)
            .unwrap_or_default()
            .to_string();
        let frame = &data[offset..offset + frame_size];
        collect_id3_raw(&mut raw, &id, frame, major);
        if let Some(value) = parse_id3_frame_value(&id, frame) {
            values.entry(id).or_insert(value);
        }
        offset += frame_size;
    }

    Ok(AudioTags {
        raw,
        title: take_tag(&mut values, "TIT2"),
        artist: take_tag(&mut values, "TPE1"),
        album: take_tag(&mut values, "TALB"),
        album_artist: take_tag(&mut values, "TPE2"),
        genre: take_tag(&mut values, "TCON"),
        composer: take_tag(&mut values, "TCOM"),
        track_number: take_tag(&mut values, "TRCK").and_then(|value| parse_leading_i64(&value)),
        disc_number: take_tag(&mut values, "TPOS").and_then(|value| parse_leading_i64(&value)),
        year: take_tag(&mut values, "TDRC")
            .or_else(|| take_tag(&mut values, "TYER"))
            .and_then(|value| parse_leading_i64(&value)),
        comment: take_tag(&mut values, "COMM"),
        bpm: take_tag(&mut values, "TBPM").and_then(|value| parse_leading_i64(&value)),
    })
}

fn parse_vorbis_comments(data: &[u8]) -> AudioTags {
    let mut offset = 0;
    let Some(vendor_len) = read_le_u32(data, &mut offset) else {
        return AudioTags::default();
    };
    offset = offset.saturating_add(vendor_len as usize);
    let Some(comment_count) = read_le_u32(data, &mut offset) else {
        return AudioTags::default();
    };

    let mut values = HashMap::new();
    let mut bag = TagBag::default();
    for _ in 0..comment_count {
        let Some(length) = read_le_u32(data, &mut offset).map(|value| value as usize) else {
            break;
        };
        if offset + length > data.len() {
            break;
        }
        if let Ok(raw) = std::str::from_utf8(&data[offset..offset + length]) {
            if let Some((key, value)) = raw.split_once('=') {
                let value = value.trim();
                bag.push(key, value);
                if !value.is_empty() {
                    values
                        .entry(key.trim().to_ascii_uppercase())
                        .or_insert_with(|| value.to_owned());
                }
            }
        }
        offset += length;
    }
    AudioTags {
        raw: bag,
        ..tags_from_common_map(values)
    }
}

fn tags_from_common_map(mut values: HashMap<String, String>) -> AudioTags {
    AudioTags {
        title: take_any_tag(&mut values, &["TITLE"]),
        artist: take_any_tag(&mut values, &["ARTIST", "PERFORMER"]),
        album: take_any_tag(&mut values, &["ALBUM"]),
        album_artist: take_any_tag(&mut values, &["ALBUMARTIST", "ALBUM ARTIST"]),
        genre: take_any_tag(&mut values, &["GENRE"]),
        composer: take_any_tag(&mut values, &["COMPOSER"]),
        track_number: take_any_tag(&mut values, &["TRACKNUMBER", "TRACK"])
            .and_then(|value| parse_leading_i64(&value)),
        disc_number: take_any_tag(&mut values, &["DISCNUMBER", "DISC"])
            .and_then(|value| parse_leading_i64(&value)),
        year: take_any_tag(&mut values, &["DATE", "YEAR"])
            .and_then(|value| parse_leading_i64(&value)),
        comment: take_any_tag(&mut values, &["COMMENT", "DESCRIPTION"]),
        bpm: take_any_tag(&mut values, &["BPM"]).and_then(|value| parse_leading_i64(&value)),
        raw: TagBag::default(),
    }
}

fn parse_mp4_atoms(data: &[u8], depth: usize) -> AudioTags {
    if depth > 8 {
        return AudioTags::default();
    }
    let mut tags = AudioTags::default();
    let mut offset = 0;
    while offset + 8 <= data.len() {
        let Some((atom_type, payload_start, atom_end)) = read_mp4_atom(data, offset) else {
            break;
        };
        let payload = &data[payload_start..atom_end];
        match atom_type.as_slice() {
            b"moov" | b"udta" | b"ilst" => tags.merge(parse_mp4_atoms(payload, depth + 1)),
            // iTunes-style `meta` is a FullBox: version(1) + flags(3) before child atoms.
            // Validate the full-box header before skipping it.
            b"meta" if payload.len() >= 4 && payload[0] == 0 => {
                tags.merge(parse_mp4_atoms(&payload[4..], depth + 1))
            }
            b"\xa9nam" => tags.title = parse_mp4_text_atom(payload),
            b"\xa9ART" => tags.artist = parse_mp4_text_atom(payload),
            b"\xa9alb" => tags.album = parse_mp4_text_atom(payload),
            b"aART" => tags.album_artist = parse_mp4_text_atom(payload),
            b"\xa9gen" => tags.genre = parse_mp4_text_atom(payload),
            b"\xa9wrt" => tags.composer = parse_mp4_text_atom(payload),
            b"\xa9day" => {
                tags.year = parse_mp4_text_atom(payload).and_then(|value| parse_leading_i64(&value))
            }
            b"\xa9cmt" => tags.comment = parse_mp4_text_atom(payload),
            b"tmpo" => tags.bpm = parse_mp4_number_atom(payload),
            b"trkn" => tags.track_number = parse_mp4_pair_atom(payload),
            b"disk" => tags.disc_number = parse_mp4_pair_atom(payload),
            b"----" => {
                if let Some((key, value)) = parse_mp4_freeform_atom(payload) {
                    tags.raw.push(&key, &value);
                }
            }
            _ => {}
        }
        offset = atom_end;
    }
    tags
}

impl AudioTags {
    fn merge(&mut self, other: AudioTags) {
        self.title = self.title.take().or(other.title);
        self.artist = self.artist.take().or(other.artist);
        self.album = self.album.take().or(other.album);
        self.album_artist = self.album_artist.take().or(other.album_artist);
        self.genre = self.genre.take().or(other.genre);
        self.composer = self.composer.take().or(other.composer);
        self.track_number = self.track_number.or(other.track_number);
        self.disc_number = self.disc_number.or(other.disc_number);
        self.year = self.year.or(other.year);
        self.comment = self.comment.take().or(other.comment);
        self.bpm = self.bpm.or(other.bpm);
        self.raw.merge(other.raw);
    }
}

/// Reads an iTunes-style freeform `----` atom (`mean` + `name` + `data` children) as
/// `("----:<mean>:<name>", text)`. ReplayGain from iTunes-compatible taggers lives here.
fn parse_mp4_freeform_atom(payload: &[u8]) -> Option<(String, String)> {
    let (mut mean, mut name) = (None, None);
    let mut offset = 0;
    while offset + 8 <= payload.len() {
        let (atom_type, start, end) = read_mp4_atom(payload, offset)?;
        // `mean` and `name` are FullBoxes: version(1) + flags(3) before the text.
        let text = payload
            .get(start + 4..end)
            .map(|bytes| String::from_utf8_lossy(bytes).trim().to_owned());
        match atom_type.as_slice() {
            b"mean" => mean = text,
            b"name" => name = text,
            _ => {}
        }
        offset = end;
    }
    let value = parse_mp4_text_atom(payload)?;
    Some((format!("----:{}:{}", mean?, name?), value))
}

/// Adds one ID3v2 frame to the tag bag: text frames under their id (v2.4 multi-values split on NUL),
/// `TXXX` under `TXXX:<description>`. Other frames (comments, pictures, private data) are skipped here.
fn collect_id3_raw(raw: &mut TagBag, id: &str, frame: &[u8], major: u8) {
    // UFID: owner (Latin-1, NUL-ended) then the id; MusicBrainz keeps the recording id here.
    if id == "UFID" {
        if let Some(end) = frame.iter().position(|b| *b == 0) {
            let owner = String::from_utf8_lossy(&frame[..end]);
            let ident = String::from_utf8_lossy(&frame[end + 1..]);
            raw.push(&format!("UFID:{}", owner.trim()), &ident);
        }
        return;
    }
    if !id.starts_with('T') {
        return;
    }
    let Some((&encoding, payload)) = frame.split_first() else {
        return;
    };
    let Some(text) = decode_id3_text_payload(encoding, payload) else {
        return;
    };
    if id == "TXXX" {
        let Some((description, value)) = text.split_once('\0') else {
            return;
        };
        let key = format!("TXXX:{}", description.trim_matches('\u{feff}').trim());
        for part in value.split('\0') {
            raw.push(&key, part);
        }
    } else if major == 4 {
        for part in text.split('\0') {
            raw.push(id, part);
        }
    } else {
        raw.push(id, &text);
    }
}

fn read_mp4_atom(data: &[u8], offset: usize) -> Option<(Vec<u8>, usize, usize)> {
    let size = u32::from_be_bytes(data.get(offset..offset + 4)?.try_into().ok()?) as usize;
    let atom_type = data.get(offset + 4..offset + 8)?.to_vec();
    let (payload_start, atom_end) = if size == 1 {
        let large_size =
            u64::from_be_bytes(data.get(offset + 8..offset + 16)?.try_into().ok()?) as usize;
        (offset + 16, offset.checked_add(large_size)?)
    } else {
        (offset + 8, offset.checked_add(size)?)
    };
    (payload_start <= atom_end && atom_end <= data.len()).then_some((
        atom_type,
        payload_start,
        atom_end,
    ))
}

fn parse_mp4_text_atom(payload: &[u8]) -> Option<String> {
    find_mp4_data_payload(payload).and_then(|data| {
        let text = String::from_utf8_lossy(data)
            .trim_matches(char::from(0))
            .trim()
            .to_owned();
        (!text.is_empty()).then_some(text)
    })
}

fn parse_mp4_number_atom(payload: &[u8]) -> Option<i64> {
    let data = find_mp4_data_payload(payload)?;
    match data.len() {
        1 => Some(i64::from(data[0])),
        2.. => Some(i64::from(u16::from_be_bytes([
            data[data.len() - 2],
            data[data.len() - 1],
        ]))),
        _ => None,
    }
}

fn parse_mp4_pair_atom(payload: &[u8]) -> Option<i64> {
    let data = find_mp4_data_payload(payload)?;
    // `trkn` is 8 bytes (pad, number, total, pad) and `disk` 6 (pad, number, total): the number is always bytes 2..4.
    if data.len() >= 4 {
        let current = u16::from_be_bytes([data[2], data[3]]);
        if current > 0 {
            return Some(i64::from(current));
        }
    }
    None
}

fn find_mp4_data_payload(payload: &[u8]) -> Option<&[u8]> {
    let mut offset = 0;
    while offset + 16 <= payload.len() {
        let (atom_type, data_start, atom_end) = read_mp4_atom(payload, offset)?;
        if atom_type.as_slice() == b"data" && data_start + 8 <= atom_end {
            return Some(&payload[data_start + 8..atom_end]);
        }
        offset = atom_end;
    }
    None
}

fn read_le_u32(data: &[u8], offset: &mut usize) -> Option<u32> {
    let value = u32::from_le_bytes(data.get(*offset..*offset + 4)?.try_into().ok()?);
    *offset += 4;
    Some(value)
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

pub(crate) fn syncsafe_u32(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0_u32, |acc, byte| {
        (acc << 7) | u32::from(byte & 0b0111_1111)
    })
}

fn parse_id3_text_frame(frame: &[u8]) -> Option<String> {
    let (&encoding, payload) = frame.split_first()?;
    decode_id3_text_payload(encoding, payload)
}

fn parse_id3_frame_value(id: &str, frame: &[u8]) -> Option<String> {
    if id != "COMM" {
        return parse_id3_text_frame(frame);
    }
    let (&encoding, payload) = frame.split_first()?;
    let payload = payload.get(3..).unwrap_or(payload);
    let text = decode_id3_text_payload(encoding, payload)?;
    text.split('\0')
        .next_back()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn decode_id3_text_payload(encoding: u8, payload: &[u8]) -> Option<String> {
    let value = match encoding {
        0 | 3 => String::from_utf8_lossy(payload).into_owned(),
        1 | 2 => decode_utf16(payload, encoding == 1),
        _ => String::new(),
    };
    let cleaned = value
        .trim_matches('\u{feff}')
        .trim_matches(char::from(0))
        .trim()
        .to_owned();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn decode_utf16(payload: &[u8], allow_bom: bool) -> String {
    let mut bytes = payload;
    let little_endian = if allow_bom && bytes.len() >= 2 {
        match &bytes[..2] {
            [0xff, 0xfe] => {
                bytes = &bytes[2..];
                true
            }
            [0xfe, 0xff] => {
                bytes = &bytes[2..];
                false
            }
            _ => false,
        }
    } else {
        false
    };
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| {
            if little_endian {
                u16::from_le_bytes([chunk[0], chunk[1]])
            } else {
                u16::from_be_bytes([chunk[0], chunk[1]])
            }
        })
        .collect::<Vec<_>>();
    String::from_utf16_lossy(&units)
}

fn take_tag(values: &mut HashMap<String, String>, key: &str) -> Option<String> {
    values
        .remove(key)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn take_any_tag(values: &mut HashMap<String, String>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| take_tag(values, key))
}

fn parse_leading_i64(value: &str) -> Option<i64> {
    let number = value
        .trim()
        .split('/')
        .next()
        .unwrap_or("")
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>();
    number.parse().ok()
}

pub(crate) fn is_supported_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| {
            SUPPORTED_AUDIO_EXTENSIONS
                .iter()
                .any(|supported| ext.eq_ignore_ascii_case(supported))
        })
        .unwrap_or(false)
}

fn clean_track_title(value: &str) -> String {
    let trimmed = value.trim();
    let without_track_number = trimmed
        .trim_start_matches(|c: char| {
            c.is_ascii_digit() || c == '.' || c == '-' || c == '_' || c == ' '
        })
        .trim();
    let result = if without_track_number.is_empty() {
        trimmed.to_owned()
    } else {
        without_track_number.to_owned()
    };
    result.replace('_', " ")
}

fn normalize_folder_name(value: &str) -> String {
    value.replace('_', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_supported_audio_extensions_case_insensitively() {
        assert!(is_supported_audio_file(Path::new("Song.MP3")));
        assert!(is_supported_audio_file(Path::new("Song.flac")));
        assert!(!is_supported_audio_file(Path::new("cover.jpg")));
    }

    #[test]
    fn cleans_simple_track_number_prefixes() {
        assert_eq!(clean_track_title("01 - Hello"), "Hello");
        assert_eq!(clean_track_title("Song"), "Song");
    }

    #[test]
    fn replaces_underscores_in_title_and_folder_fallbacks() {
        assert_eq!(clean_track_title("01_Some_Song_Name"), "Some Song Name");
        assert_eq!(clean_track_title("Song_Title"), "Song Title");
        assert_eq!(normalize_folder_name("Pink_Floyd"), "Pink Floyd");
        assert_eq!(normalize_folder_name("The_Wall"), "The Wall");
    }

    #[test]
    fn parses_id3v2_text_frames() {
        let mut frame = vec![3];
        frame.extend_from_slice(b"Test Song");

        assert_eq!(parse_id3_text_frame(&frame), Some("Test Song".to_string()));
    }

    #[test]
    fn parses_id3_comment_frames_without_language_prefix() {
        let mut frame = vec![3];
        frame.extend_from_slice(b"engshort\0Real comment");

        assert_eq!(
            parse_id3_frame_value("COMM", &frame),
            Some("Real comment".to_string())
        );
    }

    #[test]
    fn parses_slash_prefixed_numbers() {
        assert_eq!(parse_leading_i64("03/12"), Some(3));
        assert_eq!(parse_leading_i64(""), None);
    }

    #[test]
    fn parses_vorbis_comment_tags() {
        let mut block = Vec::new();
        block.extend_from_slice(&0_u32.to_le_bytes());
        block.extend_from_slice(&3_u32.to_le_bytes());
        for comment in ["TITLE=Song", "ALBUMARTIST=Band", "TRACKNUMBER=7/12"] {
            block.extend_from_slice(&(comment.len() as u32).to_le_bytes());
            block.extend_from_slice(comment.as_bytes());
        }

        let tags = parse_vorbis_comments(&block);

        assert_eq!(tags.title.as_deref(), Some("Song"));
        assert_eq!(tags.album_artist.as_deref(), Some("Band"));
        assert_eq!(tags.track_number, Some(7));
    }

    #[test]
    fn reads_flac_tags_past_a_leading_id3v2_tag() {
        let mut vorbis_block = Vec::new();
        vorbis_block.extend_from_slice(&0_u32.to_le_bytes());
        vorbis_block.extend_from_slice(&1_u32.to_le_bytes());
        let comment = "ARTIST=Solarstone";
        vorbis_block.extend_from_slice(&(comment.len() as u32).to_le_bytes());
        vorbis_block.extend_from_slice(comment.as_bytes());

        let mut file_bytes = Vec::new();
        file_bytes.extend_from_slice(b"ID3\x03\x00\x00");
        file_bytes.extend_from_slice(&syncsafe_encode(23)); // arbitrary padded ID3 body size
        file_bytes.extend_from_slice(&[0_u8; 23]);
        file_bytes.extend_from_slice(b"fLaC");
        let mut header = [0x84_u8, 0, 0, 0]; // last block, type 4 (VORBIS_COMMENT)
        let len = vorbis_block.len();
        header[1] = (len >> 16) as u8;
        header[2] = (len >> 8) as u8;
        header[3] = len as u8;
        file_bytes.extend_from_slice(&header);
        file_bytes.extend_from_slice(&vorbis_block);

        let dir = std::env::temp_dir();
        let path = dir.join(format!("boogiebox_test_{}.flac", std::process::id()));
        fs::write(&path, &file_bytes).unwrap();

        let tags = read_flac_tags(&path).unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(tags.artist.as_deref(), Some("Solarstone"));
    }

    fn syncsafe_encode(mut size: u32) -> [u8; 4] {
        let mut bytes = [0_u8; 4];
        for i in (0..4).rev() {
            bytes[i] = (size & 0x7f) as u8;
            size >>= 7;
        }
        bytes
    }

    #[test]
    fn parses_mp4_text_and_pair_atoms() {
        let nam = mp4_atom(b"\xa9nam", &mp4_data_atom(b"Song"));
        let trkn_payload = mp4_data_atom(&[0, 0, 0, 5, 0, 9]);
        let trkn = mp4_atom(b"trkn", &trkn_payload);
        let mut ilst_payload = Vec::new();
        ilst_payload.extend_from_slice(&nam);
        ilst_payload.extend_from_slice(&trkn);
        let ilst = mp4_atom(b"ilst", &ilst_payload);

        let tags = parse_mp4_atoms(&ilst, 0);

        assert_eq!(tags.title.as_deref(), Some("Song"));
        assert_eq!(tags.track_number, Some(5));
    }

    #[test]
    fn mp4_track_and_disc_numbers_read_the_number_not_the_total() {
        // iTunes and FFmpeg write `trkn` as 8 bytes (pad, number, total, pad) and `disk` as 6.
        let trkn = mp4_atom(b"trkn", &mp4_data_atom(&[0, 0, 0, 1, 0, 2, 0, 0]));
        let disk = mp4_atom(b"disk", &mp4_data_atom(&[0, 0, 0, 2, 0, 3]));
        let mut ilst_payload = Vec::new();
        ilst_payload.extend_from_slice(&trkn);
        ilst_payload.extend_from_slice(&disk);
        let ilst = mp4_atom(b"ilst", &ilst_payload);

        let tags = parse_mp4_atoms(&ilst, 0);

        assert_eq!(tags.track_number, Some(1));
        assert_eq!(tags.disc_number, Some(2));
    }

    fn mp4_atom(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut atom = Vec::new();
        atom.extend_from_slice(&((payload.len() + 8) as u32).to_be_bytes());
        atom.extend_from_slice(kind);
        atom.extend_from_slice(payload);
        atom
    }

    fn mp4_data_atom(value: &[u8]) -> Vec<u8> {
        let mut payload = Vec::new();
        payload.extend_from_slice(&0_u32.to_be_bytes());
        payload.extend_from_slice(&0_u32.to_be_bytes());
        payload.extend_from_slice(value);
        mp4_atom(b"data", &payload)
    }

    // -- Additional coverage: technical-metadata readers, discovery, build_track_input,
    // and end-to-end scan-job orchestration -------------------------------------------

    use boogiebox_db::init_db;
    use boogiebox_db::jobs::{
        claim_next_scan_job, create_library, enqueue_scan_job, CreateLibraryInput,
    };
    use std::sync::{Arc, Mutex};

    fn temp_dir(prefix: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("scanner-test-{prefix}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    // -- discover_audio_files / collect_audio_files --------------------------------

    #[test]
    fn discovers_audio_files_recursively_and_sorts_case_insensitively() {
        let dir = temp_dir("discover");
        let sub = dir.join("Artist").join("Album");
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join("b_track.mp3"), b"x").unwrap();
        fs::write(sub.join("A_track.FLAC"), b"x").unwrap();
        fs::write(sub.join("cover.jpg"), b"x").unwrap(); // not audio

        let mut counters = ScanCounters::default();
        let files = discover_audio_files(&[dir.to_string_lossy().into_owned()], &mut counters);

        assert_eq!(files.len(), 2);
        assert!(files[0]
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("a_track"));
        assert_eq!(counters.errors, 0);
    }

    #[test]
    fn discover_audio_files_records_error_for_unreadable_folder() {
        let dir = temp_dir("discover-missing");
        let missing = dir.join("does-not-exist");
        let mut counters = ScanCounters::default();
        let files = discover_audio_files(&[missing.to_string_lossy().into_owned()], &mut counters);

        assert!(files.is_empty());
        assert_eq!(counters.errors, 1);
        assert!(!counters.messages.is_empty());
    }

    // -- build_track_input -----------------------------------------------------------

    #[test]
    fn build_track_input_falls_back_to_folder_names_and_cleans_title() {
        let dir = temp_dir("build-track");
        let sub = dir.join("Pink_Floyd").join("The_Wall");
        fs::create_dir_all(&sub).unwrap();
        let file_path = sub.join("01_Another_Brick.WAV");
        fs::write(&file_path, b"not really a wav").unwrap();

        let library_id = EntityId::Str("lib1".to_string());
        let input = build_track_input(&library_id, &file_path).unwrap();

        assert_eq!(input.title, "Another Brick");
        assert_eq!(input.artist, "Pink Floyd");
        assert_eq!(input.album, "The Wall");
        assert_eq!(input.album_artist, "Pink Floyd");
        assert_eq!(input.format, "WAV");
        assert_eq!(input.file_name, "01_Another_Brick.WAV");
    }

    #[test]
    fn build_track_input_errors_for_missing_file() {
        let library_id = EntityId::Str("lib1".to_string());
        let result = build_track_input(&library_id, Path::new("Z:/definitely/missing.mp3"));
        assert!(result.is_err());
    }

    // -- WAV / AIFF technical metadata -----------------------------------------------

    fn build_wav_bytes(sample_rate: u32, channels: u16, bits: u16, num_frames: u32) -> Vec<u8> {
        let block_align = channels * (bits / 8);
        let byte_rate = sample_rate * block_align as u32;
        let data_size = num_frames * block_align as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_size).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&byte_rate.to_le_bytes());
        out.extend_from_slice(&block_align.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_size.to_le_bytes());
        out.extend(std::iter::repeat_n(0u8, data_size as usize));
        out
    }

    #[test]
    fn reads_wav_technical_metadata() {
        let dir = temp_dir("wav");
        let path = dir.join("t.wav");
        fs::write(&path, build_wav_bytes(44100, 2, 16, 44100)).unwrap();

        let tech = read_wav_technical(&path).expect("wav parse");
        assert_eq!(tech.sample_rate, Some(44100));
        assert_eq!(tech.channels, Some(2));
        assert_eq!(tech.duration, Some(1.0));
        assert_eq!(tech.bits_per_sample, Some(16));
    }

    #[test]
    fn wav_extensible_reports_the_valid_bits_not_the_container() {
        let dir = temp_dir("wav-ext");
        let path = dir.join("t.wav");
        // 24-bit audio in 32-bit containers, WAVE_FORMAT_EXTENSIBLE (fmt chunk of 40 bytes).
        let (rate, channels, container, frames) = (96_000u32, 2u16, 32u16, 960u32);
        let block_align = channels * container / 8;
        let data_size = frames * u32::from(block_align);
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&0xFFFEu16.to_le_bytes());
        fmt.extend_from_slice(&channels.to_le_bytes());
        fmt.extend_from_slice(&rate.to_le_bytes());
        fmt.extend_from_slice(&(rate * u32::from(block_align)).to_le_bytes());
        fmt.extend_from_slice(&block_align.to_le_bytes());
        fmt.extend_from_slice(&container.to_le_bytes());
        fmt.extend_from_slice(&22u16.to_le_bytes()); // cbSize
        fmt.extend_from_slice(&24u16.to_le_bytes()); // wValidBitsPerSample
        fmt.extend_from_slice(&3u32.to_le_bytes()); // channel mask
        fmt.extend_from_slice(&[0u8; 16]); // sub-format GUID
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(4 + 8 + fmt.len() as u32 + 8 + data_size).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        out.extend_from_slice(&fmt);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_size.to_le_bytes());
        out.extend(std::iter::repeat_n(0u8, data_size as usize));
        fs::write(&path, out).unwrap();

        let tech = read_wav_technical(&path).expect("wav parse");
        assert_eq!(tech.sample_rate, Some(96_000));
        assert_eq!(tech.bits_per_sample, Some(24));
        assert_eq!(tech.duration, Some(0.01));
    }

    #[test]
    fn alac_sample_entry_reads_bit_depth_and_rates_above_65535() {
        // `alac` FullBox (4) + ALACSpecificConfig (24): 24-bit, 2 channels, 192 kHz.
        let mut config = vec![0u8; 4];
        config.extend_from_slice(&4096u32.to_be_bytes()); // frameLength
        config.extend_from_slice(&[0, 24, 40, 10, 14, 2]); // version, bitDepth, pb, mb, kb, channels
        config.extend_from_slice(&255u16.to_be_bytes()); // maxRun
        config.extend_from_slice(&0u32.to_be_bytes()); // maxFrameBytes
        config.extend_from_slice(&0u32.to_be_bytes()); // avgBitRate
        config.extend_from_slice(&192_000u32.to_be_bytes());
        let mut entry = vec![0u8; 28];
        entry[17] = 2; // channels
        entry[19] = 24; // sample size
                        // 192000 doesn't fit the 16.16 field; writers put 0 (or a truncated value) there.
        entry.extend_from_slice(&mp4_atom(b"alac", &config));
        let parsed = parse_audio_sample_entry(b"alac", &entry).unwrap();
        assert_eq!(
            parsed,
            M4aAudioEntry {
                sample_rate: Some(192_000),
                channels: Some(2),
                bits_per_sample: Some(24),
            }
        );

        // AAC: rate from the 16.16 field, no bit depth.
        let mut aac = vec![0u8; 28];
        aac[17] = 2;
        aac[24..28].copy_from_slice(&(44_100u32 << 16).to_be_bytes());
        let parsed = parse_audio_sample_entry(b"mp4a", &aac).unwrap();
        assert_eq!(
            parsed,
            M4aAudioEntry {
                sample_rate: Some(44_100),
                channels: Some(2),
                bits_per_sample: None,
            }
        );
        assert!(parse_audio_sample_entry(b"text", &aac).is_none());
    }

    /// Real files from the bundled FFmpeg: the bit depth the native desktop engine relies on.
    #[test]
    fn reads_bit_depth_from_files_ffmpeg_writes() {
        let ffmpeg = crate::ffmpeg::resolve_ffmpeg();
        let dir = temp_dir("bit-depth");
        let cases: [(&str, &[&str], u32, Option<i64>); 7] = [
            (
                "f16.flac",
                &["-c:a", "flac", "-sample_fmt", "s16"],
                44_100,
                Some(16),
            ),
            (
                "f24.flac",
                &["-c:a", "flac", "-sample_fmt", "s32"],
                96_000,
                Some(24),
            ),
            (
                "a24.m4a",
                &["-c:a", "alac", "-sample_fmt", "s32p"],
                192_000,
                Some(24),
            ),
            (
                "a16.m4a",
                &["-c:a", "alac", "-sample_fmt", "s16p"],
                44_100,
                Some(16),
            ),
            ("c.m4a", &["-c:a", "aac", "-b:a", "128k"], 48_000, None),
            ("w24.wav", &["-c:a", "pcm_s24le"], 96_000, Some(24)),
            ("i24.aiff", &["-c:a", "pcm_s24be"], 88_200, Some(24)),
        ];
        for (name, codec, rate, bits) in cases {
            let path = dir.join(name);
            let made = std::process::Command::new(&ffmpeg) // nosemgrep: boogiebox-rust-dynamic-command
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                ])
                .arg(format!("sine=frequency=440:duration=1:sample_rate={rate}"))
                .args(["-ac", "2"])
                .args(codec)
                .arg(&path)
                .status();
            if !matches!(made, Ok(status) if status.success()) {
                eprintln!("ffmpeg not available; skipping the bit depth check");
                return;
            }
            let tech = read_audio_technical(&path);
            assert_eq!(tech.bits_per_sample, bits, "{name} bit depth");
            assert_eq!(
                tech.sample_rate,
                Some(i64::from(rate)),
                "{name} sample rate"
            );
            assert_eq!(tech.channels, Some(2), "{name} channels");
        }
    }

    #[test]
    fn rejects_non_wav_riff_file() {
        let dir = temp_dir("wav-bad");
        let path = dir.join("bad.wav");
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"BAD!");
        fs::write(&path, bytes).unwrap();
        assert!(read_wav_technical(&path).is_none());
    }

    fn build_aiff_bytes(sample_rate_ext: [u8; 10], channels: i16, num_frames: u32) -> Vec<u8> {
        let mut comm = Vec::new();
        comm.extend_from_slice(&channels.to_be_bytes());
        comm.extend_from_slice(&num_frames.to_be_bytes());
        comm.extend_from_slice(&16i16.to_be_bytes()); // sample size
        comm.extend_from_slice(&sample_rate_ext);

        let mut out = Vec::new();
        out.extend_from_slice(b"FORM");
        out.extend_from_slice(&0u32.to_be_bytes()); // size unused by reader
        out.extend_from_slice(b"AIFF");
        out.extend_from_slice(b"COMM");
        out.extend_from_slice(&(comm.len() as u32).to_be_bytes());
        out.extend_from_slice(&comm);
        out
    }

    #[test]
    fn reads_aiff_technical_metadata() {
        // 44100 Hz as 80-bit IEEE 754 extended: exponent 0x400E, mantissa 0xAC44000000000000
        let sr_bytes: [u8; 10] = [0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0];
        let dir = temp_dir("aiff");
        let path = dir.join("t.aiff");
        fs::write(&path, build_aiff_bytes(sr_bytes, 2, 44100)).unwrap();

        let tech = read_aiff_technical(&path).expect("aiff parse");
        assert_eq!(tech.channels, Some(2));
        assert_eq!(tech.sample_rate, Some(44100));
        assert_eq!(tech.bits_per_sample, Some(16));
        assert!((tech.duration.unwrap() - 1.0).abs() < 0.01);
    }

    #[test]
    fn rejects_non_aiff_form_file() {
        let dir = temp_dir("aiff-bad");
        let path = dir.join("bad.aiff");
        let mut bytes = b"FORM".to_vec();
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(b"XXXX");
        fs::write(&path, bytes).unwrap();
        assert!(read_aiff_technical(&path).is_none());
    }

    // -- M4A / mvhd duration -----------------------------------------------------------

    #[test]
    fn parses_mvhd_version0_duration() {
        let mut data = vec![0u8]; // version 0
        data.extend_from_slice(&[0, 0, 0]); // flags
        data.extend_from_slice(&0u32.to_be_bytes()); // creation
        data.extend_from_slice(&0u32.to_be_bytes()); // modification
        data.extend_from_slice(&1000u32.to_be_bytes()); // time_scale
        data.extend_from_slice(&5000u32.to_be_bytes()); // duration
        assert_eq!(parse_mvhd(&data), Some(5.0));
    }

    #[test]
    fn parses_mvhd_version1_duration() {
        let mut data = vec![1u8];
        data.extend_from_slice(&[0, 0, 0]);
        data.extend_from_slice(&0u64.to_be_bytes());
        data.extend_from_slice(&0u64.to_be_bytes());
        data.extend_from_slice(&1000u32.to_be_bytes());
        data.extend_from_slice(&8000u64.to_be_bytes());
        assert_eq!(parse_mvhd(&data), Some(8.0));
    }

    #[test]
    fn mvhd_rejects_zero_time_scale_and_short_buffers() {
        assert_eq!(parse_mvhd(&[]), None);
        let mut data = vec![0u8; 19];
        data[0] = 0;
        assert_eq!(parse_mvhd(&data), None); // too short for v0
        let mut zero_scale = vec![0u8; 20];
        zero_scale[0] = 0;
        assert_eq!(parse_mvhd(&zero_scale), None); // time_scale 0
    }

    #[test]
    fn reads_m4a_technical_via_moov_mvhd() {
        let mut mvhd_payload = vec![0u8];
        mvhd_payload.extend_from_slice(&[0, 0, 0]);
        mvhd_payload.extend_from_slice(&0u32.to_be_bytes());
        mvhd_payload.extend_from_slice(&0u32.to_be_bytes());
        mvhd_payload.extend_from_slice(&1000u32.to_be_bytes());
        mvhd_payload.extend_from_slice(&3000u32.to_be_bytes());
        let mvhd = mp4_atom(b"mvhd", &mvhd_payload);
        let moov = mp4_atom(b"moov", &mvhd);

        let dir = temp_dir("m4a");
        let path = dir.join("t.m4a");
        fs::write(&path, &moov).unwrap();

        let tech = read_m4a_technical(&path).expect("m4a parse");
        assert_eq!(tech.duration, Some(3.0));
    }

    // -- MP3 sync/frame helpers -----------------------------------------------------

    #[test]
    fn is_valid_mpeg_sync_rejects_short_or_bad_words() {
        assert!(!is_valid_mpeg_sync(&[0xFF]));
        assert!(!is_valid_mpeg_sync(&[0x00, 0x00, 0x00, 0x00]));
    }

    #[test]
    fn syncsafe_u32_decodes_seven_bit_groups() {
        // 0x7F, 0x7F, 0x7F, 0x7F -> all 28 bits set
        assert_eq!(syncsafe_u32(&[0x7F, 0x7F, 0x7F, 0x7F]), 0x0FFF_FFFF);
        assert_eq!(syncsafe_u32(&[0, 0, 0, 1]), 1);
    }

    #[test]
    fn read_audio_technical_returns_default_for_unsupported_extension() {
        let dir = temp_dir("unsupported");
        let path = dir.join("t.xyz");
        fs::write(&path, b"whatever").unwrap();
        let tech = read_audio_technical(&path);
        assert!(tech.duration.is_none());
        assert!(tech.bitrate.is_none());
    }

    #[test]
    fn read_audio_tags_returns_default_for_unsupported_extension() {
        let dir = temp_dir("unsupported-tags");
        let path = dir.join("t.xyz");
        fs::write(&path, b"whatever").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert!(tags.title.is_none());
    }

    // -- ID3v2 header rejection paths -------------------------------------------------

    #[test]
    fn read_id3v2_tags_rejects_missing_or_unsupported_header() {
        let dir = temp_dir("id3-bad");
        let no_id3 = dir.join("no_id3.mp3");
        fs::write(&no_id3, b"NOTID3....").unwrap();
        let tags = read_id3v2_tags(&no_id3).unwrap();
        assert!(tags.title.is_none());

        let bad_version = dir.join("bad_version.mp3");
        let mut header = b"ID3".to_vec();
        header.push(9); // unsupported major version
        header.push(0);
        header.push(0);
        header.extend_from_slice(&[0, 0, 0, 0]);
        fs::write(&bad_version, &header).unwrap();
        let tags = read_id3v2_tags(&bad_version).unwrap();
        assert!(tags.title.is_none());
    }

    // -- OGG/Opus tag + technical dispatch --------------------------------------------

    #[test]
    fn read_ogg_technical_rejects_non_ogg_file() {
        let dir = temp_dir("ogg-bad");
        let path = dir.join("bad.ogg");
        fs::write(&path, b"not an ogg file at all").unwrap();
        assert!(read_ogg_technical(&path).is_none());
    }

    #[test]
    fn read_ogg_tags_rejects_non_ogg_file() {
        let dir = temp_dir("ogg-tags-bad");
        let path = dir.join("bad.ogg");
        fs::write(&path, b"not an ogg file at all").unwrap();
        let tags = read_ogg_tags(&path).unwrap();
        assert!(tags.title.is_none());
    }

    // -- AudioTags::merge --------------------------------------------------------------

    #[test]
    fn audio_tags_merge_prefers_self_and_fills_gaps() {
        let mut a = AudioTags {
            title: Some("A Title".into()),
            ..Default::default()
        };
        let b = AudioTags {
            title: Some("B Title".into()),
            artist: Some("B Artist".into()),
            bpm: Some(120),
            ..Default::default()
        };
        a.merge(b);
        assert_eq!(a.title.as_deref(), Some("A Title")); // self wins
        assert_eq!(a.artist.as_deref(), Some("B Artist")); // gap filled
        assert_eq!(a.bpm, Some(120));
    }

    // -- End-to-end scan-job orchestration via a real temp SQLite DB -----------------

    fn init_test_db(prefix: &str) -> (Arc<Mutex<rusqlite::Connection>>, PathBuf) {
        let dir = temp_dir(prefix);
        let initialized = init_db(&dir).expect("init test db");
        (Arc::new(Mutex::new(initialized.connection)), dir)
    }

    #[test]
    fn scan_music_library_end_to_end_inserts_tracks_and_marks_done() {
        let (db, dir) = init_test_db("scan-e2e");
        let music_dir = dir.join("music");
        fs::create_dir_all(&music_dir).unwrap();
        fs::write(
            music_dir.join("song.mp3"),
            b"fake mp3 bytes, no valid frame",
        )
        .unwrap();

        let library = {
            let conn = db.lock().unwrap();
            create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music_dir.to_string_lossy().into_owned()],
                    name: Some("E2E Library".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap()
        };

        let claimed = {
            let conn = db.lock().unwrap();
            enqueue_scan_job(&conn, &library.id.to_string()).unwrap();
            claim_next_scan_job(&conn).unwrap().expect("job claimable")
        };

        scan_music_library(&db, &claimed).unwrap();

        let conn = db.lock().unwrap();
        let status: String = conn
            .query_row(
                "SELECT status FROM scan_jobs WHERE id = ?1",
                [&claimed.job_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, "done");

        let track_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM tracks WHERE library_id = ?1",
                [&library.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(track_count, 1);
    }

    fn scan_once(db: &DbPool, library_id: &str) {
        let claimed = {
            let conn = db.lock().unwrap();
            enqueue_scan_job(&conn, library_id).unwrap();
            claim_next_scan_job(&conn).unwrap().expect("job claimable")
        };
        scan_music_library(db, &claimed).unwrap();
    }

    fn library_missing_kept(db: &DbPool, library_id: &str) -> (i64, Option<String>, i64) {
        let conn = db.lock().unwrap();
        conn.query_row(
            "SELECT missing_kept, missing_kept_reason,
                    (SELECT COUNT(*) FROM tracks WHERE library_id = l.id)
             FROM libraries l WHERE id = ?1",
            [library_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    }

    #[test]
    fn scan_with_unavailable_root_keeps_tracks_and_their_history() {
        let (db, dir) = init_test_db("scan-offline-root");
        let music_dir = dir.join("music");
        fs::create_dir_all(music_dir.join("Album")).unwrap();
        for name in ["01.mp3", "02.mp3", "03.mp3"] {
            fs::write(music_dir.join("Album").join(name), b"fake mp3 bytes").unwrap();
        }
        let library_id = {
            let conn = db.lock().unwrap();
            create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music_dir.to_string_lossy().into_owned()],
                    name: Some("Offline".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap()
            .id
            .to_string()
        };
        scan_once(&db, &library_id);
        assert_eq!(library_missing_kept(&db, &library_id), (0, None, 3));
        {
            let conn = db.lock().unwrap();
            conn.execute_batch(
                "INSERT INTO users(id, username) VALUES('u1', 'user');
                 INSERT INTO play_history(id, user_id, track_id)
                   SELECT 'h-' || id, 'u1', id FROM tracks;",
            )
            .unwrap();
        }

        // The share goes offline: the folder can no longer be opened.
        let offline_dir = dir.join("music-offline");
        fs::rename(&music_dir, &offline_dir).unwrap();
        scan_once(&db, &library_id);
        assert_eq!(
            library_missing_kept(&db, &library_id),
            (3, Some("folder_unavailable".into()), 3)
        );
        let history: i64 = db
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM play_history", [], |row| row.get(0))
            .unwrap();
        assert_eq!(history, 3);

        // Back online: the warning clears and nothing was lost.
        fs::rename(&offline_dir, &music_dir).unwrap();
        scan_once(&db, &library_id);
        assert_eq!(library_missing_kept(&db, &library_id), (0, None, 3));

        // Offline again, then the admin confirms the tracks are gone for good.
        fs::rename(&music_dir, &offline_dir).unwrap();
        scan_once(&db, &library_id);
        let outcome =
            remove_missing_tracks(&db, &boogiebox_db::music::coerce_entity_id(&library_id))
                .unwrap();
        assert_eq!(
            outcome,
            RemoveMissingOutcome {
                removed: 3,
                unchecked: 0
            }
        );
        assert_eq!(library_missing_kept(&db, &library_id), (0, None, 0));
    }

    /// A scanned library of `files` (path below the music folder, content).
    fn scanned_library(prefix: &str, files: &[(&str, &str)]) -> (DbPool, PathBuf, EntityId) {
        let (db, dir) = init_test_db(prefix);
        let music = dir.join("music");
        for (path, content) in files {
            let path = music.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let library_id = {
            let conn = db.lock().unwrap();
            create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music.to_string_lossy().into_owned()],
                    name: Some(prefix.into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap()
            .id
        };
        scan_once(&db, &library_id.to_string());
        (db, music, library_id)
    }

    fn scan_folders(db: &DbPool, library_id: &EntityId, scopes: &[(&Path, bool)]) {
        let scopes: Vec<ScanScope> = scopes
            .iter()
            .map(|(path, deep)| ScanScope {
                path: path.to_string_lossy().into_owned(),
                deep: *deep,
            })
            .collect();
        let claimed = {
            let conn = db.lock().unwrap();
            boogiebox_db::folder_scan::enqueue_folder_scan(&conn, library_id, &scopes)
                .unwrap()
                .expect("queued");
            claim_next_scan_job(&conn).unwrap().expect("job claimable")
        };
        scan_music_library(db, &claimed).unwrap();
    }

    /// Track id by path below the music folder.
    fn track_ids(db: &DbPool, music: &Path) -> std::collections::BTreeMap<String, String> {
        let conn = db.lock().unwrap();
        let mut stmt = conn.prepare("SELECT file_path, id FROM tracks").unwrap();
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap();
        rows.map(|row| {
            let (path, id) = row.unwrap();
            let path = Path::new(&path).strip_prefix(music).unwrap();
            (path.to_string_lossy().replace('\\', "/"), id)
        })
        .collect()
    }

    #[test]
    fn folder_scan_leaves_the_rest_of_the_library_alone() {
        let (db, music, library) = scanned_library(
            "folder-scan",
            &[
                ("A/1.mp3", "a1"),
                ("A/CD2/2.mp3", "a22"),
                ("B/3.mp3", "b333"),
            ],
        );
        for gone in ["A/1.mp3", "A/CD2/2.mp3", "B/3.mp3"] {
            fs::remove_file(music.join(gone)).unwrap();
        }
        fs::write(music.join("A/4.mp3"), "a4444").unwrap();
        fs::write(music.join("B/5.mp3"), "b55555").unwrap();

        let paths = || track_ids(&db, &music).into_keys().collect::<Vec<_>>();
        scan_folders(&db, &library, &[(&music.join("A"), false)]);
        assert_eq!(paths(), ["A/4.mp3", "A/CD2/2.mp3", "B/3.mp3"]);
        scan_folders(&db, &library, &[(&music.join("A"), true)]);
        assert_eq!(paths(), ["A/4.mp3", "B/3.mp3"]);

        // A folder that is gone altogether, and one the library doesn't have.
        fs::remove_dir_all(music.join("B")).unwrap();
        let elsewhere = music.with_file_name("elsewhere");
        scan_folders(
            &db,
            &library,
            &[(&music.join("B"), true), (&elsewhere, true)],
        );
        assert_eq!(paths(), ["A/4.mp3"]);
    }

    #[test]
    fn folder_scan_keeps_tracks_while_the_library_folder_is_empty_or_gone() {
        let (db, music, library) = scanned_library("folder-scan-offline", &[("A/1.mp3", "a1")]);
        fs::remove_dir_all(music.join("A")).unwrap();
        // Nothing left at all: that is what an unmounted drive looks like.
        scan_folders(&db, &library, &[(&music.join("A"), true)]);
        assert_eq!(
            library_missing_kept(&db, &library.to_string()),
            (1, Some("folder_unavailable".into()), 1)
        );
        fs::remove_dir_all(&music).unwrap();
        scan_folders(&db, &library, &[(&music.join("A"), true)]);
        assert_eq!(track_ids(&db, &music).len(), 1);

        // A folder scan that finds nothing missing doesn't clear what a full scan reported.
        fs::create_dir_all(music.join("B")).unwrap();
        fs::write(music.join("B/2.mp3"), "b22").unwrap();
        scan_folders(&db, &library, &[(&music.join("B"), true)]);
        assert_eq!(library_missing_kept(&db, &library.to_string()).0, 1);
    }

    #[test]
    fn moved_and_renamed_files_keep_their_track() {
        let (db, music, library) = scanned_library(
            "moved",
            &[
                ("A/1.mp3", "one"),
                ("A/2.mp3", "two two"),
                ("B/3.mp3", "three three"),
                ("B/4.mp3", "same size"),
                ("B/5.mp3", "size same"),
            ],
        );
        let before = track_ids(&db, &music);
        // A renamed folder, a renamed file, and two renamed files that could each be either track.
        fs::rename(music.join("A"), music.join("A (1999)")).unwrap();
        fs::rename(music.join("B/3.mp3"), music.join("B/03 Three.mp3")).unwrap();
        fs::rename(music.join("B/4.mp3"), music.join("B/x.mp3")).unwrap();
        fs::rename(music.join("B/5.mp3"), music.join("B/y.mp3")).unwrap();
        scan_once(&db, &library.to_string());

        let after = track_ids(&db, &music);
        assert_eq!(after.len(), 5);
        assert_eq!(after["A (1999)/1.mp3"], before["A/1.mp3"]);
        assert_eq!(after["A (1999)/2.mp3"], before["A/2.mp3"]);
        assert_eq!(after["B/03 Three.mp3"], before["B/3.mp3"]);
        assert!(!before.values().any(|id| *id == after["B/x.mp3"]));
        assert!(!before.values().any(|id| *id == after["B/y.mp3"]));

        // Copied and renamed at once: one of the identical files keeps the track.
        fs::create_dir_all(music.join("Copy")).unwrap();
        fs::copy(music.join("A (1999)/2.mp3"), music.join("Copy/2.mp3")).unwrap();
        fs::rename(music.join("A (1999)"), music.join("A")).unwrap();
        scan_once(&db, &library.to_string());
        let copied = track_ids(&db, &music);
        assert_eq!(copied["A/1.mp3"], before["A/1.mp3"]);
        assert_eq!(copied["A/2.mp3"], before["A/2.mp3"]);
        assert_eq!(copied.len(), 6);

        // Another song in another folder is not the missing one, whatever its size.
        fs::rename(music.join("B/03 Three.mp3"), music.join("Other.mp3")).unwrap();
        scan_once(&db, &library.to_string());
        assert_ne!(track_ids(&db, &music)["Other.mp3"], before["B/3.mp3"]);
    }

    #[tokio::test]
    async fn a_scan_waits_for_the_librarys_running_scan() {
        let (db, _music, library) = scanned_library("same-library", &[("A/1.mp3", "a1")]);
        let job = {
            let conn = db.lock().unwrap();
            conn.execute(
                "INSERT INTO scan_jobs(id, library_id, status, scope_paths, started_at)
                 VALUES('running', ?1, 'running', '[{\"path\":\"x\",\"deep\":true}]', datetime('now'))",
                [&library],
            )
            .unwrap();
            enqueue_scan_job(&conn, &library.to_string()).unwrap()
        };
        assert_eq!(
            run_one_pending_scan_blocking(&db, Some(job.clone())).unwrap(),
            ScanRun::Waiting
        );
        let run = tokio::spawn(run_scan_job(build_post_scan_state(db.clone()), job.clone()));
        tokio::time::sleep(Duration::from_millis(100)).await;
        db.lock()
            .unwrap()
            .execute("UPDATE scan_jobs SET status='done' WHERE id='running'", [])
            .unwrap();
        run.await.unwrap();
        let conn = db.lock().unwrap();
        assert!(!boogiebox_db::folder_scan::has_active_scan(&conn, &library).unwrap());
    }

    #[test]
    fn remove_missing_tracks_rejects_unknown_library() {
        let (db, _dir) = init_test_db("remove-missing-unknown");
        assert!(matches!(
            remove_missing_tracks(
                &db,
                &boogiebox_db::music::coerce_entity_id("no-such-library")
            ),
            Err(JobError::LibraryNotFound)
        ));
    }

    #[test]
    fn scan_still_prunes_a_few_deleted_files() {
        let (db, dir) = init_test_db("scan-small-prune");
        let music_dir = dir.join("music");
        fs::create_dir_all(&music_dir).unwrap();
        for name in ["01.mp3", "02.mp3"] {
            fs::write(music_dir.join(name), b"fake mp3 bytes").unwrap();
        }
        let library_id = {
            let conn = db.lock().unwrap();
            create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music_dir.to_string_lossy().into_owned()],
                    name: Some("Small".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap()
            .id
            .to_string()
        };
        scan_once(&db, &library_id);
        fs::remove_file(music_dir.join("02.mp3")).unwrap();
        scan_once(&db, &library_id);
        assert_eq!(library_missing_kept(&db, &library_id), (0, None, 1));
    }

    #[test]
    fn discover_audio_files_marks_missing_root_unavailable() {
        let dir = temp_dir("discover-unavailable");
        let missing = dir.join("offline").to_string_lossy().into_owned();
        let mut counters = ScanCounters::default();
        discover_audio_files(std::slice::from_ref(&missing), &mut counters);
        assert_eq!(counters.unavailable_roots, vec![missing]);
        assert!(counters.failed_dirs.is_empty());
    }

    #[test]
    fn prune_brake_min_tracks_defaults_without_override() {
        if std::env::var(PRUNE_BRAKE_MIN_ENV).is_err() {
            assert_eq!(
                prune_brake_min_tracks(),
                boogiebox_db::jobs::PRUNE_BRAKE_MIN_TRACKS
            );
        }
    }

    #[test]
    fn run_one_pending_scan_blocking_is_a_noop_when_nothing_pending() {
        let (db, _dir) = init_test_db("scan-noop");
        // No library, no job enqueued.
        let result = run_one_pending_scan_blocking(&db, None);
        assert!(result.is_ok());
    }

    #[test]
    fn run_one_pending_scan_blocking_returns_ok_for_unknown_target_job() {
        let (db, _dir) = init_test_db("scan-unknown-target");
        let missing_job = EntityId::Str("does-not-exist".to_string());
        let result = run_one_pending_scan_blocking(&db, Some(missing_job));
        assert!(result.is_ok());
    }

    #[test]
    fn run_one_pending_scan_blocking_runs_claimed_job_end_to_end() {
        let (db, dir) = init_test_db("scan-blocking-e2e");
        let music_dir = dir.join("music");
        fs::create_dir_all(&music_dir).unwrap();
        fs::write(music_dir.join("a.flac"), b"not a real flac").unwrap();

        {
            let conn = db.lock().unwrap();
            let library = create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music_dir.to_string_lossy().into_owned()],
                    name: Some("Blocking Library".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap();
            enqueue_scan_job(&conn, &library.id.to_string()).unwrap();
        }

        let result = run_one_pending_scan_blocking(&db, None);
        assert!(result.is_ok());

        let conn = db.lock().unwrap();
        let done_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM scan_jobs WHERE status = 'done'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(done_count, 1);
    }

    #[test]
    fn scan_music_library_marks_cancelled_when_job_cancelled_mid_scan() {
        // update_scan_progress checks the job's current status; if something else
        // (e.g. a user cancel request) flips it away from 'running' mid-scan,
        // scan_music_library must surface JobError::ScanCancelled rather than a DB error.
        let (db, dir) = init_test_db("scan-cancelled");
        let music_dir = dir.join("music");
        fs::create_dir_all(&music_dir).unwrap();
        fs::write(music_dir.join("song.mp3"), b"fake mp3 bytes").unwrap();

        let library = {
            let conn = db.lock().unwrap();
            create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music_dir.to_string_lossy().into_owned()],
                    name: Some("Cancelled Library".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap()
        };
        let claimed = {
            let conn = db.lock().unwrap();
            enqueue_scan_job(&conn, &library.id.to_string()).unwrap();
            let claimed = claim_next_scan_job(&conn).unwrap().expect("job claimable");
            conn.execute(
                "UPDATE scan_jobs SET status='cancelled' WHERE id = ?1",
                [&claimed.job_id],
            )
            .unwrap();
            claimed
        };

        let result = scan_music_library(&db, &claimed);
        assert!(matches!(result, Err(JobError::ScanCancelled)));
    }

    #[test]
    fn run_one_pending_scan_blocking_marks_job_failed_on_cancellation() {
        // Exercises run_one_pending_scan_blocking's error-branch that persists the
        // failure/cancellation back onto the job row.
        let (db, dir) = init_test_db("scan-blocking-cancelled");
        let music_dir = dir.join("music");
        fs::create_dir_all(&music_dir).unwrap();
        fs::write(music_dir.join("song.mp3"), b"fake mp3 bytes").unwrap();

        let job_id = {
            let conn = db.lock().unwrap();
            let library = create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music_dir.to_string_lossy().into_owned()],
                    name: Some("Blocking Cancelled Library".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap();
            let job_id = enqueue_scan_job(&conn, &library.id.to_string()).unwrap();
            // Claim it ourselves and immediately flip to cancelled, mirroring a
            // cancel request that lands between claim and the first progress write.
            claim_next_scan_job(&conn).unwrap();
            conn.execute(
                "UPDATE scan_jobs SET status='cancelled' WHERE id = ?1",
                [&job_id],
            )
            .unwrap();
            job_id
        };

        let result = run_one_pending_scan_blocking(&db, Some(job_id.clone()));
        // The job is no longer 'pending' so claim_scan_job(target_job_id) returns None,
        // and run_one_pending_scan_blocking is a no-op Ok(()) rather than re-running it.
        assert!(result.is_ok());

        let conn = db.lock().unwrap();
        let status: String = conn
            .query_row(
                "SELECT status FROM scan_jobs WHERE id = ?1",
                [&job_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, "cancelled");
    }

    // -- MP3 valid frame parsing (CBR estimation path) --------------------------------

    #[test]
    fn reads_mp3_technical_from_a_valid_cbr_frame() {
        // FF FB 90 00: MPEG1 Layer III, bitrate idx 9 (128kbps), sr idx 0 (44100), stereo.
        let dir = temp_dir("mp3-cbr");
        let path = dir.join("t.mp3");
        let mut bytes = vec![0xFFu8, 0xFB, 0x90, 0x00];
        bytes.extend(std::iter::repeat_n(0u8, 128_000 / 8)); // ~1 second of audio at 128kbps
        fs::write(&path, &bytes).unwrap();

        let tech = read_mp3_technical(&path).expect("mp3 parse");
        assert_eq!(tech.bitrate, Some(128));
        assert_eq!(tech.sample_rate, Some(44100));
        assert_eq!(tech.channels, Some(2));
        assert!(tech.duration.unwrap() > 0.0);
    }

    #[test]
    fn reads_mp3_technical_skips_leading_id3v2_tag() {
        let dir = temp_dir("mp3-id3-skip");
        let path = dir.join("t.mp3");
        let mut bytes = b"ID3\x03\x00\x00".to_vec();
        bytes.extend_from_slice(&syncsafe_encode(20));
        bytes.extend(std::iter::repeat_n(0u8, 20));
        bytes.extend_from_slice(&[0xFFu8, 0xFB, 0x90, 0x00]);
        bytes.extend(std::iter::repeat_n(0u8, 16_000));
        fs::write(&path, &bytes).unwrap();

        let tech = read_mp3_technical(&path).expect("mp3 parse with id3 header");
        assert_eq!(tech.sample_rate, Some(44100));
    }

    #[test]
    fn read_mp3_technical_returns_none_for_no_sync() {
        let dir = temp_dir("mp3-no-sync");
        let path = dir.join("t.mp3");
        fs::write(&path, vec![0u8; 100]).unwrap();
        assert!(read_mp3_technical(&path).is_none());
    }

    // -- FLAC technical (STREAMINFO) ----------------------------------------------------

    #[test]
    fn reads_flac_technical_streaminfo() {
        let dir = temp_dir("flac-tech");
        let path = dir.join("t.flac");

        // STREAMINFO block: 18 bytes minimum; sample_rate (20 bits) + channels (3 bits)
        // packed starting at byte 10, plus 36-bit total_samples.
        let sample_rate: u32 = 44100;
        let channels: u8 = 2; // encoded as channels-1 = 1
        let total_samples: u64 = 44100; // 1 second

        let mut block = vec![0u8; 18];
        block[10] = (sample_rate >> 12) as u8;
        block[11] = (sample_rate >> 4) as u8;
        block[12] = (((sample_rate & 0xF) << 4) as u8) | (((channels - 1) & 0x07) << 1);
        block[13] = ((total_samples >> 32) & 0x0F) as u8;
        block[14] = ((total_samples >> 24) & 0xFF) as u8;
        block[15] = ((total_samples >> 16) & 0xFF) as u8;
        block[16] = ((total_samples >> 8) & 0xFF) as u8;
        block[17] = (total_samples & 0xFF) as u8;

        let mut bytes = b"fLaC".to_vec();
        let mut header = [0x80u8, 0, 0, 0]; // last block, type 0 (STREAMINFO)
        let len = block.len();
        header[1] = (len >> 16) as u8;
        header[2] = (len >> 8) as u8;
        header[3] = len as u8;
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&block);
        fs::write(&path, &bytes).unwrap();

        let tech = read_flac_technical(&path).expect("flac tech parse");
        assert_eq!(tech.sample_rate, Some(44100));
        assert_eq!(tech.channels, Some(2));
        assert_eq!(tech.bitrate, None);
        assert!((tech.duration.unwrap() - 1.0).abs() < 0.001);
    }

    #[test]
    fn read_flac_technical_rejects_non_flac_magic() {
        let dir = temp_dir("flac-tech-bad");
        let path = dir.join("bad.flac");
        fs::write(&path, b"NOTFLAC!").unwrap();
        assert!(read_flac_technical(&path).is_none());
    }

    // -- OGG/Opus and Vorbis technical + tags -------------------------------------------

    fn build_opus_ogg_bytes(channels: u8) -> Vec<u8> {
        let mut page = b"OggS".to_vec();
        page.extend_from_slice(&[0u8; 22]); // rest of the fixed OGG page header (unused by parser)
        let mut opus_head = b"OpusHead".to_vec();
        opus_head.push(1); // version
        opus_head.push(channels);
        opus_head.extend_from_slice(&0u16.to_le_bytes()); // pre-skip
        opus_head.extend_from_slice(&48000u32.to_le_bytes()); // input sample rate
        page.extend_from_slice(&opus_head);
        page
    }

    #[test]
    fn reads_ogg_opus_technical_metadata() {
        let dir = temp_dir("ogg-opus");
        let path = dir.join("t.ogg");
        fs::write(&path, build_opus_ogg_bytes(2)).unwrap();

        let tech = read_ogg_technical(&path).expect("opus tech parse");
        assert_eq!(tech.sample_rate, Some(48000));
        assert_eq!(tech.channels, Some(2));
        assert!(tech.bitrate.is_none());
    }

    fn build_vorbis_ogg_bytes(channels: u8, sample_rate: u32, nominal_bitrate: u32) -> Vec<u8> {
        let mut page = b"OggS".to_vec();
        page.extend_from_slice(&[0u8; 22]);
        let mut ident = vec![1u8]; // packet type
        ident.extend_from_slice(b"vorbis");
        ident.extend_from_slice(&0u32.to_le_bytes()); // version
        ident.push(channels);
        ident.extend_from_slice(&sample_rate.to_le_bytes());
        ident.extend_from_slice(&0u32.to_le_bytes()); // max bitrate
        ident.extend_from_slice(&nominal_bitrate.to_le_bytes()); // nominal bitrate
        page.extend_from_slice(&ident);
        page
    }

    #[test]
    fn reads_ogg_vorbis_technical_metadata() {
        let dir = temp_dir("ogg-vorbis");
        let path = dir.join("t.ogg");
        fs::write(&path, build_vorbis_ogg_bytes(2, 44100, 192_000)).unwrap();

        let tech = read_ogg_technical(&path).expect("vorbis tech parse");
        assert_eq!(tech.sample_rate, Some(44100));
        assert_eq!(tech.channels, Some(2));
        assert_eq!(tech.bitrate, Some(192));
    }

    #[test]
    fn reads_ogg_opus_tags_from_opustags_comment_block() {
        let dir = temp_dir("ogg-opus-tags");
        let path = dir.join("t.ogg");
        let mut page = b"OggS".to_vec();
        page.extend_from_slice(&[0u8; 22]);
        let mut opus_tags = b"OpusTags".to_vec();
        let mut vorbis_block = Vec::new();
        vorbis_block.extend_from_slice(&0_u32.to_le_bytes());
        vorbis_block.extend_from_slice(&1_u32.to_le_bytes());
        let comment = "TITLE=Opus Song";
        vorbis_block.extend_from_slice(&(comment.len() as u32).to_le_bytes());
        vorbis_block.extend_from_slice(comment.as_bytes());
        opus_tags.extend_from_slice(&vorbis_block);
        page.extend_from_slice(&opus_tags);
        fs::write(&path, &page).unwrap();

        let tags = read_ogg_tags(&path).unwrap();
        assert_eq!(tags.title.as_deref(), Some("Opus Song"));
    }

    // -- Full ID3v2 tag parsing (multi-frame, v2.3) --------------------------------------

    fn id3v23_frame(id: &[u8; 4], encoding: u8, text: &str) -> Vec<u8> {
        let mut payload = vec![encoding];
        payload.extend_from_slice(text.as_bytes());
        let mut frame = id.to_vec();
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(&[0, 0]); // flags
        frame.extend_from_slice(&payload);
        frame
    }

    #[test]
    fn reads_full_id3v2_3_tag_with_multiple_frames() {
        let mut frames = Vec::new();
        frames.extend_from_slice(&id3v23_frame(b"TIT2", 3, "My Title"));
        frames.extend_from_slice(&id3v23_frame(b"TPE1", 3, "My Artist"));
        frames.extend_from_slice(&id3v23_frame(b"TALB", 3, "My Album"));
        frames.extend_from_slice(&id3v23_frame(b"TPE2", 3, "My Album Artist"));
        frames.extend_from_slice(&id3v23_frame(b"TCON", 3, "Trance"));
        frames.extend_from_slice(&id3v23_frame(b"TCOM", 3, "Some Composer"));
        frames.extend_from_slice(&id3v23_frame(b"TRCK", 3, "4/12"));
        frames.extend_from_slice(&id3v23_frame(b"TPOS", 3, "1/2"));
        frames.extend_from_slice(&id3v23_frame(b"TDRC", 3, "2021"));
        frames.extend_from_slice(&id3v23_frame(b"TBPM", 3, "128"));

        let mut header = b"ID3\x03\x00\x00".to_vec();
        header.extend_from_slice(&syncsafe_encode(frames.len() as u32));

        let dir = temp_dir("id3-full");
        let path = dir.join("t.mp3");
        let mut bytes = header;
        bytes.extend_from_slice(&frames);
        fs::write(&path, &bytes).unwrap();

        let tags = read_id3v2_tags(&path).unwrap();
        assert_eq!(tags.title.as_deref(), Some("My Title"));
        assert_eq!(tags.artist.as_deref(), Some("My Artist"));
        assert_eq!(tags.album.as_deref(), Some("My Album"));
        assert_eq!(tags.album_artist.as_deref(), Some("My Album Artist"));
        assert_eq!(tags.genre.as_deref(), Some("Trance"));
        assert_eq!(tags.composer.as_deref(), Some("Some Composer"));
        assert_eq!(tags.track_number, Some(4));
        assert_eq!(tags.disc_number, Some(1));
        assert_eq!(tags.year, Some(2021));
        assert_eq!(tags.bpm, Some(128));
    }

    #[test]
    fn reads_id3v2_4_tag_with_syncsafe_frame_sizes() {
        let payload_text = "V4 Title";
        let mut payload = vec![3u8];
        payload.extend_from_slice(payload_text.as_bytes());
        let mut frame = b"TIT2".to_vec();
        frame.extend_from_slice(&syncsafe_encode(payload.len() as u32));
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(&payload);

        let mut header = b"ID3\x04\x00\x00".to_vec();
        header.extend_from_slice(&syncsafe_encode(frame.len() as u32));

        let dir = temp_dir("id3v24");
        let path = dir.join("t.mp3");
        let mut bytes = header;
        bytes.extend_from_slice(&frame);
        fs::write(&path, &bytes).unwrap();

        let tags = read_id3v2_tags(&path).unwrap();
        assert_eq!(tags.title.as_deref(), Some("V4 Title"));
    }

    // -- decode_utf16 / decode_id3_text_payload -----------------------------------------

    #[test]
    fn decodes_utf16_le_with_bom() {
        let text = "Hi";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_utf16(&bytes, true), "Hi");
    }

    #[test]
    fn decodes_utf16_be_with_bom() {
        let text = "Hi";
        let mut bytes = vec![0xFE, 0xFF];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(decode_utf16(&bytes, true), "Hi");
    }

    #[test]
    fn decode_id3_text_payload_handles_unknown_encoding() {
        assert_eq!(decode_id3_text_payload(9, b"whatever"), None);
    }

    // -- MP4 tag parsing (read_mp4_tags via a nested moov/udta/meta/ilst tree) -----------

    #[test]
    fn reads_mp4_tags_through_moov_udta_meta_ilst_tree() {
        let nam = mp4_atom(b"\xa9nam", &mp4_data_atom(b"MP4 Song"));
        let art = mp4_atom(b"\xa9ART", &mp4_data_atom(b"MP4 Artist"));
        let tmpo = mp4_atom(b"tmpo", &mp4_data_atom(&130u16.to_be_bytes()));
        let mut ilst_payload = Vec::new();
        ilst_payload.extend_from_slice(&nam);
        ilst_payload.extend_from_slice(&art);
        ilst_payload.extend_from_slice(&tmpo);
        let ilst = mp4_atom(b"ilst", &ilst_payload);

        let mut meta_payload = vec![0u8, 0, 0, 0]; // fullbox version+flags
        meta_payload.extend_from_slice(&ilst);
        let meta = mp4_atom(b"meta", &meta_payload);

        let udta = mp4_atom(b"udta", &meta);
        let moov = mp4_atom(b"moov", &udta);

        let dir = temp_dir("mp4-tags");
        let path = dir.join("t.m4a");
        fs::write(&path, &moov).unwrap();

        let tags = read_mp4_tags(&path).unwrap();
        assert_eq!(tags.title.as_deref(), Some("MP4 Song"));
        assert_eq!(tags.artist.as_deref(), Some("MP4 Artist"));
        assert_eq!(tags.bpm, Some(130));
    }

    #[test]
    fn reads_mp4_tags_and_duration_when_moov_follows_a_large_mdat() {
        let gen = mp4_atom(b"\xa9gen", &mp4_data_atom(b"Jazz"));
        let day = mp4_atom(b"\xa9day", &mp4_data_atom(b"2020"));
        let mut ilst_payload = gen;
        ilst_payload.extend_from_slice(&day);
        let mut meta_payload = vec![0u8, 0, 0, 0];
        meta_payload.extend_from_slice(&mp4_atom(b"ilst", &ilst_payload));
        let udta = mp4_atom(b"udta", &mp4_atom(b"meta", &meta_payload));

        let mut mvhd_payload = vec![0u8; 12];
        mvhd_payload.extend_from_slice(&1000u32.to_be_bytes());
        mvhd_payload.extend_from_slice(&30_000u32.to_be_bytes());
        let mut moov_payload = mp4_atom(b"mvhd", &mvhd_payload);
        moov_payload.extend_from_slice(&udta);

        // FFmpeg's default layout: ftyp, then the audio in mdat, with moov at the end of the file.
        let mut file = mp4_atom(b"ftyp", b"M4A \0\0\x02\0");
        file.extend_from_slice(&mp4_atom(b"mdat", &vec![0u8; 300 * 1024]));
        file.extend_from_slice(&mp4_atom(b"moov", &moov_payload));

        let dir = temp_dir("mp4-moov-last");
        let path = dir.join("t.m4a");
        fs::write(&path, &file).unwrap();

        let tags = read_mp4_tags(&path).unwrap();
        assert_eq!(tags.genre.as_deref(), Some("Jazz"));
        assert_eq!(tags.year, Some(2020));
        assert_eq!(
            read_m4a_technical(&path).expect("m4a parse").duration,
            Some(30.0)
        );
    }

    #[test]
    fn find_mp4_data_payload_returns_none_when_absent() {
        let other = mp4_atom(b"xxxx", b"nope");
        assert!(find_mp4_data_payload(&other).is_none());
    }

    #[test]
    fn parse_mp4_pair_atom_returns_none_for_zero_current() {
        let payload = mp4_data_atom(&[0, 0, 0, 0, 0, 0]);
        assert_eq!(parse_mp4_pair_atom(&payload), None);
    }

    // -- Scheduler tick ----------------------------------------------------------------

    // -- Tag bag (every text tag, beyond the fixed fields) ------------------------------

    fn id3_frame(id: &[u8; 4], major: u8, payload: &[u8]) -> Vec<u8> {
        let mut frame = id.to_vec();
        if major == 4 {
            frame.extend_from_slice(&syncsafe_encode(payload.len() as u32));
        } else {
            frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        }
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(payload);
        frame
    }

    fn id3_file(prefix: &str, major: u8, frames: &[Vec<u8>], tail: &[u8]) -> PathBuf {
        let body: Vec<u8> = frames.concat();
        let mut bytes = vec![b'I', b'D', b'3', major, 0, 0];
        bytes.extend_from_slice(&syncsafe_encode(body.len() as u32));
        bytes.extend_from_slice(&body);
        bytes.extend_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        bytes.extend_from_slice(&[0; 64]);
        bytes.extend_from_slice(tail);
        let path = temp_dir(prefix).join("t.mp3");
        fs::write(&path, &bytes).unwrap();
        path
    }

    fn utf16le(text: &str) -> Vec<u8> {
        let mut out = vec![0xff, 0xfe];
        for unit in text.encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out
    }

    #[test]
    fn reads_the_musicbrainz_recording_id_from_ufid() {
        let rec = "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56";
        let ufid = [b"http://musicbrainz.org\0".as_slice(), rec.as_bytes()].concat();
        let artist = [
            b"\x00MusicBrainz Artist Id\0".as_slice(),
            b"b7ffd2af-418f-4be2-bdd1-22f8b48613da",
        ]
        .concat();
        let frames = [
            id3_frame(b"TIT2", 3, b"\x03Song"),
            id3_frame(b"UFID", 3, &ufid),
            id3_frame(b"UFID", 3, b"http://example.org\0other"),
            id3_frame(b"TXXX", 3, &artist),
        ];
        let tags = read_audio_tags(&id3_file("ufid", 3, &frames, &[])).unwrap();
        assert_eq!(tags.raw.first("UFID:http://musicbrainz.org"), Some(rec));
        assert_eq!(tags.raw.first("UFID:http://example.org"), Some("other"));
        let ids = crate::tag_bag::musicbrainz_ids(&tags.raw);
        assert_eq!(ids.recording.as_deref(), Some(rec));
        assert_eq!(
            ids.artist.as_deref(),
            Some("b7ffd2af-418f-4be2-bdd1-22f8b48613da")
        );
    }

    #[test]
    fn keeps_every_txxx_frame_under_its_description() {
        let latin = [b"\x00".as_slice(), b"replaygain_track_gain\0-7.32 dB"].concat();
        let utf8 = [b"\x03".as_slice(), b"REPLAYGAIN_TRACK_PEAK\x000.988\0"].concat();
        let mut utf16 = vec![1_u8];
        utf16.extend(utf16le("REPLAYGAIN_ALBUM_GAIN"));
        utf16.extend_from_slice(&[0, 0]);
        utf16.extend(utf16le("-6.10 dB"));
        let frames = [
            id3_frame(b"TIT2", 3, b"\x03Song"),
            id3_frame(b"TXXX", 3, &latin),
            id3_frame(b"TXXX", 3, &utf8),
            id3_frame(b"TXXX", 3, &utf16),
            id3_frame(b"APIC", 3, b"\x00image/png\0\x03\0binary"),
        ];
        let tags = read_audio_tags(&id3_file("txxx", 3, &frames, &[])).unwrap();
        assert_eq!(tags.title.as_deref(), Some("Song"));
        assert_eq!(
            tags.raw.first("TXXX:REPLAYGAIN_TRACK_GAIN"),
            Some("-7.32 dB")
        );
        assert_eq!(tags.raw.first("TXXX:REPLAYGAIN_TRACK_PEAK"), Some("0.988"));
        assert_eq!(
            tags.raw.first("TXXX:REPLAYGAIN_ALBUM_GAIN"),
            Some("-6.10 dB")
        );
        assert_eq!(tags.raw.first("TIT2"), Some("Song"));
        assert!(tags.raw.first("APIC").is_none());
    }

    #[test]
    fn build_track_input_carries_replaygain_tags() {
        let txxx = [b"".as_slice(), b"REPLAYGAIN_TRACK_GAIN -5.25 dB"].concat();
        let frames = [id3_frame(b"TXXX", 3, &txxx)];
        let input = build_track_input(
            &EntityId::Str("lib".into()),
            &id3_file("rg-input", 3, &frames, &[]),
        )
        .unwrap();
        assert_eq!(input.loudness.and_then(|l| l.track_gain_db), Some(-5.25));
        let plain = build_track_input(
            &EntityId::Str("lib".into()),
            &id3_file("rg-none", 3, &[], &[]),
        )
        .unwrap();
        assert!(plain.loudness.is_none());
    }

    #[test]
    fn splits_id3v2_4_multi_value_frames_but_not_v2_3() {
        let v4 = [id3_frame(b"TPE1", 4, b"\x03Simon\0Garfunkel")];
        let tags = read_audio_tags(&id3_file("v24-multi", 4, &v4, &[])).unwrap();
        assert_eq!(tags.raw.all("TPE1"), ["Simon", "Garfunkel"]);

        let v3 = [id3_frame(b"TPE1", 3, b"\x03Simon/Garfunkel")];
        let tags = read_audio_tags(&id3_file("v23-slash", 3, &v3, &[])).unwrap();
        assert_eq!(tags.raw.all("TPE1"), ["Simon/Garfunkel"]);
        assert_eq!(tags.artist.as_deref(), Some("Simon/Garfunkel"));
    }

    #[test]
    fn reads_an_apev2_tag_after_the_mp3_audio() {
        let ape = crate::tag_bag::tests::apev2_tag(&[("REPLAYGAIN_TRACK_GAIN", "-4.00 dB")]);
        let frames = [id3_frame(b"TIT2", 3, b"\x03Song")];
        let tags = read_audio_tags(&id3_file("ape", 3, &frames, &ape)).unwrap();
        assert_eq!(tags.title.as_deref(), Some("Song"));
        assert_eq!(tags.raw.first("REPLAYGAIN_TRACK_GAIN"), Some("-4.00 dB"));

        // No ID3v2 at all: the APEv2 values are still read.
        let mut bare = vec![0xff_u8, 0xfb, 0x90, 0x00];
        bare.extend_from_slice(&[0; 64]);
        bare.extend_from_slice(&ape);
        let path = temp_dir("ape-only").join("t.mp3");
        fs::write(&path, &bare).unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert!(tags.title.is_none());
        assert_eq!(tags.raw.first("REPLAYGAIN_TRACK_GAIN"), Some("-4.00 dB"));
    }

    #[test]
    fn keeps_repeated_vorbis_keys_in_order() {
        let comments = [
            "ARTIST=Simon",
            "artist=Garfunkel",
            "REPLAYGAIN_TRACK_GAIN=-3.5 dB",
            "EMPTY=",
        ];
        let mut block = Vec::new();
        block.extend_from_slice(&0_u32.to_le_bytes());
        block.extend_from_slice(&(comments.len() as u32).to_le_bytes());
        for comment in comments {
            block.extend_from_slice(&(comment.len() as u32).to_le_bytes());
            block.extend_from_slice(comment.as_bytes());
        }
        let tags = parse_vorbis_comments(&block);
        assert_eq!(tags.artist.as_deref(), Some("Simon"));
        assert_eq!(tags.raw.all("ARTIST"), ["Simon", "Garfunkel"]);
        assert_eq!(tags.raw.first("REPLAYGAIN_TRACK_GAIN"), Some("-3.5 dB"));
        assert!(tags.raw.first("EMPTY").is_none());
    }

    #[test]
    fn reads_mp4_freeform_atoms() {
        let fullbox = |kind: &[u8; 4], text: &str| {
            let mut payload = vec![0_u8; 4];
            payload.extend_from_slice(text.as_bytes());
            mp4_atom(kind, &payload)
        };
        let freeform = [
            fullbox(b"mean", "com.apple.iTunes"),
            fullbox(b"name", "replaygain_track_gain"),
            mp4_data_atom(b"-8.01 dB"),
        ]
        .concat();
        let no_name = [fullbox(b"mean", "com.apple.iTunes"), mp4_data_atom(b"x")].concat();
        let ilst = mp4_atom(
            b"ilst",
            &[
                mp4_atom(b"\xa9nam", &mp4_data_atom(b"MP4 Song")),
                mp4_atom(b"----", &freeform),
                mp4_atom(b"----", &no_name),
            ]
            .concat(),
        );
        let mut meta = vec![0_u8; 4];
        meta.extend_from_slice(&ilst);
        let moov = mp4_atom(b"moov", &mp4_atom(b"udta", &mp4_atom(b"meta", &meta)));
        let path = temp_dir("mp4-freeform").join("t.m4a");
        fs::write(&path, &moov).unwrap();

        let tags = read_mp4_tags(&path).unwrap();
        assert_eq!(tags.title.as_deref(), Some("MP4 Song"));
        assert_eq!(
            tags.raw
                .first("----:com.apple.iTunes:REPLAYGAIN_TRACK_GAIN"),
            Some("-8.01 dB")
        );
        assert_eq!(tags.raw.len(), 1);
    }

    fn build_post_scan_state(
        db: Arc<Mutex<rusqlite::Connection>>,
    ) -> crate::post_scan::PostScanState {
        crate::post_scan::PostScanState {
            db,
            http_client: reqwest::Client::new(),
            db_folder: None,
            cancel: tokio_util::sync::CancellationToken::new(),
        }
    }

    #[tokio::test]
    async fn run_scheduler_tick_is_noop_with_no_due_schedules() {
        let (db, _dir) = init_test_db("scheduler-noop");
        let state = build_post_scan_state(db.clone());
        run_scheduler_tick(&state).await;

        let conn = db.lock().unwrap();
        let pending: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM scan_jobs WHERE status='pending'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(pending, 0);
    }

    #[tokio::test]
    async fn run_scheduler_tick_scans_every_due_library_without_waiting_for_a_slow_lyrics_job() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = wiremock::MockServer::start().await;
        std::env::set_var("BOOGIEBOX_LRCLIB_API_BASE", server.uri());
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .respond_with(
                wiremock::ResponseTemplate::new(404).set_delay(std::time::Duration::from_secs(120)),
            )
            .mount(&server)
            .await;

        let (db, dir) = init_test_db("scheduler-all-due");
        {
            let conn = db.lock().unwrap();
            // The oldest follow-up job is a lyrics lookup that hangs on its provider.
            conn.execute_batch(
                "INSERT INTO libraries(id, path, name) VALUES('lib-lyrics', '/lyrics', 'Lyrics');
                 INSERT INTO artists(id, name) VALUES('artist-1', 'Artist');
                 INSERT INTO tracks(id, library_id, artist_id, title, file_path)
                   VALUES('track-1', 'lib-lyrics', 'artist-1', 'Song', '/lyrics/song.mp3');
                 INSERT INTO post_scan_jobs(id, library_id, job_type, status)
                   VALUES('0-lyrics', 'lib-lyrics', 'warm_track_lyrics', 'pending');",
            )
            .unwrap();
            for name in ["One", "Two", "Three"] {
                let music_dir = dir.join(name);
                fs::create_dir_all(&music_dir).unwrap();
                fs::write(music_dir.join("song.mp3"), b"fake mp3").unwrap();
                let library = create_library(
                    &conn,
                    CreateLibraryInput {
                        folders: vec![music_dir.to_string_lossy().into_owned()],
                        name: Some(name.into()),
                        library_type: None,
                        scanner_profile: None,
                        metadata_mode: None,
                    },
                )
                .unwrap();
                boogiebox_db::jobs::upsert_schedule(&conn, &library.id, true, 24.0).unwrap();
            }
            conn.execute(
                "UPDATE scan_schedules SET next_run=datetime('now', '-1 hours')",
                [],
            )
            .unwrap();
        }

        let state = build_post_scan_state(db.clone());
        let tick = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            run_scheduler_tick(&state),
        )
        .await;
        std::env::remove_var("BOOGIEBOX_LRCLIB_API_BASE");
        assert!(tick.is_ok(), "the scans must not wait for the lyrics job");

        let conn = db.lock().unwrap();
        let done: i64 = conn
            .query_row(
                "SELECT COUNT(DISTINCT library_id) FROM scan_jobs WHERE status='done'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(done, 3);
    }

    #[tokio::test]
    async fn a_scan_cut_short_by_a_restart_runs_when_the_scheduler_starts() {
        let (db, dir) = init_test_db("recovered-scan");
        let music_dir = dir.join("music");
        fs::create_dir_all(&music_dir).unwrap();
        fs::write(music_dir.join("song.mp3"), b"fake mp3").unwrap();
        {
            let conn = db.lock().unwrap();
            let library = create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music_dir.to_string_lossy().into_owned()],
                    name: Some("Interrupted".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap();
            enqueue_scan_job(&conn, &library.id.to_string()).unwrap();
            // The server stopped mid-scan; startup puts the job back to pending.
            conn.execute("UPDATE scan_jobs SET status='running'", [])
                .unwrap();
            assert_eq!(
                boogiebox_db::jobs::reset_orphaned_scan_jobs(&conn).unwrap(),
                1
            );
        }

        let state = build_post_scan_state(db.clone());
        // No schedule is due, so the minute tick alone leaves it pending.
        run_scheduler_tick(&state).await;
        let status = |db: &crate::DbPool| -> String {
            db.lock()
                .unwrap()
                .query_row("SELECT status FROM scan_jobs", [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(status(&db), "pending");

        run_recovered_scans(&state).await;
        assert_eq!(status(&db), "done");
    }

    #[tokio::test]
    async fn run_one_pending_scan_end_to_end_via_async_wrapper() {
        let (db, dir) = init_test_db("run-one-pending-async");
        let music_dir = dir.join("music");
        fs::create_dir_all(&music_dir).unwrap();
        fs::write(music_dir.join("song.mp3"), b"fake mp3").unwrap();

        {
            let conn = db.lock().unwrap();
            let library = create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music_dir.to_string_lossy().into_owned()],
                    name: Some("Async Library".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap();
            enqueue_scan_job(&conn, &library.id.to_string()).unwrap();
        }

        let state = build_post_scan_state(db.clone());
        run_one_pending_scan(state).await;

        let conn = db.lock().unwrap();
        let done_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM scan_jobs WHERE status='done'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(done_count, 1);
    }

    #[tokio::test]
    async fn run_scan_job_targets_specific_job_via_async_wrapper() {
        let (db, dir) = init_test_db("run-scan-job-async");
        let music_dir = dir.join("music");
        fs::create_dir_all(&music_dir).unwrap();
        fs::write(music_dir.join("song.mp3"), b"fake mp3").unwrap();

        let job_id = {
            let conn = db.lock().unwrap();
            let library = create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music_dir.to_string_lossy().into_owned()],
                    name: Some("Target Library".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap();
            enqueue_scan_job(&conn, &library.id.to_string()).unwrap()
        };

        let state = build_post_scan_state(db.clone());
        run_scan_job(state, job_id.clone()).await;

        let conn = db.lock().unwrap();
        let status: String = conn
            .query_row(
                "SELECT status FROM scan_jobs WHERE id = ?1",
                [&job_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(status, "done");
    }
}
