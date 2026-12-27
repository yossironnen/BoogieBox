//! Defines Rust server support logic for Bpm Analysis.

use crate::{ffmpeg, lane_failures::LaneFailures, mix_priority_gate, DbPool};
use boogiebox_db::playback::TrackStreamRow;
use serde::Serialize;
use std::{path, sync::Mutex, time::Duration};
use tokio_util::sync::CancellationToken;

const BPM_BATCH_SIZE: i64 = 50;

/// The library run in progress and what it did so far.
static ACTIVE_RUN: Mutex<Option<BpmBatchResult>> = Mutex::new(None);

/// What the library run in progress did so far; `None` when none runs (shown in Settings).
pub fn active_run() -> Option<BpmBatchResult> {
    *ACTIVE_RUN.lock().unwrap_or_else(|p| p.into_inner())
}

/// True while a library BPM run is going (shown on the Activity page).
pub fn is_running() -> bool {
    active_run().is_some()
}

/// The one library run allowed at a time. Dropping it ends the run, also when its future is dropped halfway
/// (a browser that leaves during a manual run).
struct ActiveRun;

impl ActiveRun {
    fn begin() -> Option<Self> {
        let mut active = ACTIVE_RUN.lock().unwrap_or_else(|p| p.into_inner());
        if active.is_some() {
            return None;
        }
        *active = Some(BpmBatchResult::default());
        Some(Self)
    }

    fn add(&self, batch: &BpmBatchResult) {
        let mut active = ACTIVE_RUN.lock().unwrap_or_else(|p| p.into_inner());
        let totals = active.get_or_insert_default();
        totals.processed += batch.processed;
        totals.analyzed += batch.analyzed;
        totals.skipped += batch.skipped;
        totals.errors += batch.errors;
    }

    fn totals(&self) -> BpmBatchResult {
        active_run().unwrap_or_default()
    }
}

impl Drop for ActiveRun {
    fn drop(&mut self) {
        *ACTIVE_RUN.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

/// Tracks FFmpeg keeps failing to decode; left alone until the server restarts.
static FAILURES: LaneFailures = LaneFailures::new("bpm");

/// Public Bpm Batch Result data shape used by BoogieBox.
#[derive(Debug, Default, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BpmBatchResult {
    /// Documents the Processed public API surface.
    pub processed: i64,
    /// Documents the Analyzed public API surface.
    pub analyzed: i64,
    /// Documents the Skipped public API surface.
    pub skipped: i64,
    /// Documents the Errors public API surface.
    pub errors: i64,
}

/// Documents the Start Bpm Analysis Scheduler public API surface.
pub fn start_bpm_analysis_scheduler(db: DbPool, cancel: CancellationToken) {
    tokio::spawn(async move {
        run_bpm_analysis_if_due(&db, &cancel).await;
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = interval.tick() => run_bpm_analysis_if_due(&db, &cancel).await,
            }
        }
    });
}

async fn run_bpm_analysis_if_due(db: &DbPool, cancel: &CancellationToken) {
    // A BoogieMix build's own targeted request outranks the generic
    // library sweep — stand down from claiming a new background batch while
    // one is in flight (wip/boogiemix-story-timeline-plan.md §4.7). Already
    // in-progress work is unaffected; this only skips *starting* a new tick.
    if mix_priority_gate::is_active() {
        return;
    }
    let db_check = db.clone();
    let due = tokio::task::spawn_blocking(move || {
        let conn = db_check.lock().unwrap_or_else(|p| p.into_inner());
        let settings = boogiebox_db::playback::get_bpm_settings(&conn);
        if !settings.enabled || !settings.background_enabled {
            return Ok(false);
        }
        let status = boogiebox_db::playback::get_bpm_analysis_status(&conn)?;
        // Only files the lane has given up on are left: nothing to do until the next restart.
        if status.missing_tracks <= FAILURES.count() as i64 {
            return Ok(false);
        }
        let due = match settings
            .next_run
            .as_deref()
            .filter(|v| !v.trim().is_empty())
        {
            None => true,
            Some(next_run) => {
                conn.query_row("SELECT datetime(?) <= datetime('now')", [next_run], |row| {
                    row.get::<_, i64>(0)
                })? != 0
            }
        };
        Ok::<bool, rusqlite::Error>(due)
    })
    .await;

    match due {
        Ok(Ok(true)) => match run_library_sweep(db, cancel).await {
            Ok(None) => {}
            Ok(Some(result)) => tracing::info!(
                processed = result.processed,
                analyzed = result.analyzed,
                skipped = result.skipped,
                errors = result.errors,
                "scheduled BPM analysis run finished"
            ),
            Err(error) => tracing::warn!("scheduled BPM analysis run failed: {error}"),
        },
        Ok(Ok(false)) => {}
        Ok(Err(error)) => tracing::warn!("scheduled BPM analysis due check failed: {error}"),
        Err(error) => tracing::warn!("scheduled BPM analysis due check task failed: {error}"),
    }
}

/// Analyzes one batch of library tracks right away (the "Run BPM Analysis" button). Does nothing while another
/// library run is going.
pub async fn run_bpm_analysis_batch(db: DbPool, reason: &str) -> Result<BpmBatchResult, String> {
    let Some(_run) = ActiveRun::begin() else {
        return Ok(BpmBatchResult::default());
    };
    tracing::info!(reason, "BPM analysis run started");
    let batch = run_one_batch(&db, String::new()).await?;
    if let Err(error) = mark_run_complete(&db).await {
        tracing::warn!("could not store the BPM analysis run time: {error}");
    }
    Ok(batch.result)
}

/// One batch of library tracks without a BPM, starting past `after_id`.
struct Batch {
    result: BpmBatchResult,
    /// Where the next batch starts; `None` when the end of the library was reached.
    next_after: Option<String>,
}

async fn run_one_batch(db: &DbPool, after_id: String) -> Result<Batch, String> {
    let (tracks, next_after) = blocking(db, move |conn| {
        let limit = BPM_BATCH_SIZE + FAILURES.count() as i64;
        let listed = boogiebox_db::playback::list_tracks_missing_bpm(conn, &after_id, limit)?;
        let last_listed = listed.last().map(|t| t.id.clone());
        let tracks = FAILURES.without_skipped(listed, |t| &t.id, BPM_BATCH_SIZE as usize);
        // A full batch may have left listed tracks behind: go on from the last one it took.
        let next_after = if tracks.len() == BPM_BATCH_SIZE as usize {
            tracks.last().map(|t| t.id.clone())
        } else {
            last_listed
        };
        Ok((tracks, next_after))
    })
    .await?;
    Ok(Batch {
        result: analyze_bpm_tracks(db, tracks).await,
        next_after,
    })
}

/// Sets when the next scheduled run is due, counted from now.
async fn mark_run_complete(db: &DbPool) -> Result<(), String> {
    blocking(db, |conn| {
        let settings = boogiebox_db::playback::get_bpm_settings(conn);
        boogiebox_db::playback::mark_bpm_analysis_run_complete(conn, settings.frequency_hours)
    })
    .await
}

/// Analyzes every library track without a BPM, batch after batch, once through the library. Stops early when
/// the server stops, a BoogieMix build has priority, or the admin turns the analysis off; the run then stays
/// due, so it goes on at a later tick (or after a restart) instead of waiting for the next scheduled time.
/// Returns `None` when another run is going.
async fn run_library_sweep(
    db: &DbPool,
    cancel: &CancellationToken,
) -> Result<Option<BpmBatchResult>, String> {
    let Some(run) = ActiveRun::begin() else {
        return Ok(None);
    };
    let mut after_id = String::new();
    loop {
        if cancel.is_cancelled() || mix_priority_gate::is_active() {
            return Ok(Some(run.totals()));
        }
        let wanted = blocking(db, |conn| {
            let settings = boogiebox_db::playback::get_bpm_settings(conn);
            Ok(settings.enabled && settings.background_enabled)
        })
        .await?;
        if !wanted {
            return Ok(Some(run.totals()));
        }
        let batch = run_one_batch(db, after_id).await?;
        run.add(&batch.result);
        match batch.next_after {
            Some(next) => after_id = next,
            None => break,
        }
    }
    mark_run_complete(db).await?;
    Ok(Some(run.totals()))
}

async fn blocking<T: Send + 'static>(
    db: &DbPool,
    work: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<T> + Send + 'static,
) -> Result<T, String> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        work(&conn)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Runs BPM detection + save for an already-resolved list of tracks. Shared
/// by the generic library-sweep batch and the targeted (explicit track-id)
/// variant below, so both stay in lockstep.
async fn analyze_bpm_tracks(db: &DbPool, tracks: Vec<TrackStreamRow>) -> BpmBatchResult {
    let ffmpeg_path = ffmpeg::resolve_ffmpeg();
    let mut processed = 0_i64;
    let mut analyzed = 0_i64;
    let mut skipped = 0_i64;
    let mut errors = 0_i64;

    for track in tracks {
        processed += 1;
        let file_path = path::Path::new(&track.file_path).to_path_buf();
        if !file_path.exists() {
            skipped += 1;
            // Not a warning: a sweep over a library whose share is offline would log every track.
            tracing::debug!(track_id = %track.id, "BPM analysis skipped missing file");
            continue;
        }

        match ffmpeg::detect_bpm(&ffmpeg_path, &file_path).await {
            Ok(Some(bpm)) => {
                let db_save = db.clone();
                let track_id = track.id.clone();
                match tokio::task::spawn_blocking(move || {
                    let conn = db_save.lock().unwrap_or_else(|p| p.into_inner());
                    boogiebox_db::playback::save_track_bpm_detected(
                        &conn,
                        &track_id,
                        bpm,
                        "ffmpeg_onset",
                        0.65,
                    )
                })
                .await
                {
                    Ok(Ok(())) => analyzed += 1,
                    _ => errors += 1,
                }
            }
            Ok(None) => {
                // No beat found: stop re-picking it every run (it used to hold a batch slot forever).
                skipped += 1;
                let db_save = db.clone();
                let track_id = track.id.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let conn = db_save.lock().unwrap_or_else(|p| p.into_inner());
                    boogiebox_db::playback::mark_track_bpm_not_found(&conn, &track_id)
                })
                .await;
            }
            Err(error) => {
                errors += 1;
                tracing::warn!(track_id = %track.id, error = %error, "BPM analysis failed");
                FAILURES.note_failure(&track.id, false);
            }
        }
    }

    BpmBatchResult {
        processed,
        analyzed,
        skipped,
        errors,
    }
}

/// Analyzes BPM for exactly the given track ids (whichever of them are
/// still missing it), bypassing the "due"/schedule/batch-size machinery
/// entirely — used by a BoogieMix build's pre-render wait to prioritize its
/// own tracks ahead of the general library sweep
/// (wip/boogiemix-story-timeline-plan.md §4.7). Deliberately does not use
/// the [`ActiveRun`] guard: a targeted call for a handful of
/// playlist tracks should never be blocked by an in-progress background
/// sweep, and the two writing the same `tracks` row is a harmless race
/// (last write wins), not a correctness issue.
pub async fn run_bpm_analysis_for_tracks(
    db: DbPool,
    track_ids: &[String],
) -> Result<BpmBatchResult, String> {
    if track_ids.is_empty() {
        return Ok(BpmBatchResult {
            processed: 0,
            analyzed: 0,
            skipped: 0,
            errors: 0,
        });
    }
    let ids = track_ids.to_vec();
    let tracks = tokio::task::spawn_blocking({
        let db = db.clone();
        move || {
            let conn = db.lock().unwrap_or_else(|p| p.into_inner());
            boogiebox_db::playback::list_tracks_missing_bpm_for_ids(&conn, &ids)
        }
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    Ok(analyze_bpm_tracks(&db, tracks).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use boogiebox_db::init_db;
    use rusqlite::params;
    use std::sync::{Arc, Mutex};
    use std::time::SystemTime;
    use uuid::Uuid;

    /// `ACTIVE_RUN` is a module-wide static: two tests calling
    /// `run_bpm_analysis_batch` concurrently (the default) could otherwise race
    /// on it, with one seeing "already running" and returning a no-op result.
    /// Every test that drives a batch run holds this (a `tokio::sync::Mutex` so
    /// the guard can be held across `.await`) for its duration.
    static RUN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn temp_db(prefix: &str) -> DbPool {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("bpm-analysis-test-{prefix}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        Arc::new(Mutex::new(init_db(&dir).unwrap().connection))
    }

    /// Seeds one track missing BPM data, whose file does not exist on disk —
    /// so `run_bpm_analysis_batch_inner` takes the "skipped: missing file"
    /// branch and never spawns a real ffmpeg subprocess (accepted gap; see
    /// wip/server-rust-coverage-gap-plan.md). Safe to call multiple times
    /// against the same db (e.g. to seed several tracks in one test) — the
    /// shared 'Lib' library is reused via `path`'s UNIQUE constraint rather
    /// than re-inserted.
    fn seed_track_missing_bpm(db: &DbPool) -> String {
        let conn = db.lock().unwrap();
        conn.execute(
            "INSERT INTO libraries(id, path, name) VALUES (lower(hex(randomblob(16))), '/music', 'Lib') \
             ON CONFLICT(path) DO NOTHING",
            [],
        )
        .unwrap();
        let library_id: String = conn
            .query_row("SELECT id FROM libraries WHERE path = '/music'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let track_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO tracks(id, library_id, title, file_path) \
             VALUES (?, ?, 'Track', ?)",
            params![
                track_id,
                library_id,
                format!("/does/not/exist-{track_id}.mp3")
            ],
        )
        .unwrap();
        track_id
    }

    #[tokio::test]
    async fn run_bpm_analysis_batch_on_empty_library_processes_nothing() {
        let _guard = RUN_LOCK.lock().await;
        let db = temp_db("empty");
        let result = run_bpm_analysis_batch(db, "test").await.unwrap();
        assert_eq!(result.processed, 0);
        assert_eq!(result.analyzed, 0);
        assert_eq!(result.skipped, 0);
        assert_eq!(result.errors, 0);
    }

    #[tokio::test]
    async fn run_bpm_analysis_batch_skips_tracks_missing_from_disk() {
        let _guard = RUN_LOCK.lock().await;
        let db = temp_db("missing-file");
        seed_track_missing_bpm(&db);
        let result = run_bpm_analysis_batch(db.clone(), "test").await.unwrap();
        assert_eq!(result.processed, 1);
        assert_eq!(result.skipped, 1);
        assert_eq!(result.analyzed, 0);
        assert_eq!(result.errors, 0);

        // The run should have recorded a completion timestamp for the schedule.
        let status = boogiebox_db::playback::get_bpm_analysis_status(&db.lock().unwrap()).unwrap();
        assert!(status.last_run.is_some());
    }

    /// An all-zero ".mp3" (a download that never finished): FFmpeg fails on it every time, so the lane
    /// tries it 3 times and then leaves it alone instead of failing and logging on every run.
    #[tokio::test]
    async fn a_file_ffmpeg_cannot_decode_is_left_alone_after_three_failures() {
        let _guard = RUN_LOCK.lock().await;
        FAILURES.clear();
        let db = temp_db("undecodable");
        let track_id = seed_track_missing_bpm(&db);
        let file = std::env::temp_dir().join(format!("bpm-zero-{track_id}.mp3"));
        std::fs::write(&file, vec![0_u8; 64 * 1024]).unwrap();
        db.lock()
            .unwrap()
            .execute(
                "UPDATE tracks SET file_path = ? WHERE id = ?",
                params![file.to_string_lossy(), track_id],
            )
            .unwrap();
        for _ in 0..crate::lane_failures::MAX_ATTEMPTS {
            let result = run_bpm_analysis_batch(db.clone(), "test").await.unwrap();
            assert_eq!((result.processed, result.errors), (1, 1));
        }
        let result = run_bpm_analysis_batch(db.clone(), "test").await.unwrap();
        assert_eq!(result.processed, 0, "left alone until the next restart");
        FAILURES.clear();
        let _ = std::fs::remove_file(&file);
    }

    #[tokio::test]
    async fn run_bpm_analysis_if_due_is_a_no_op_when_disabled_or_nothing_missing() {
        let _guard = RUN_LOCK.lock().await;
        let db = temp_db("if-due-disabled");
        // Fresh DB defaults: bpmAnalysisEnabled=true, bpmBackgroundEnabled=false
        // (see seed_default_settings in boogiebox-db/lib.rs) — background
        // scheduling is off, so this must not run a batch at all.
        run_bpm_analysis_if_due(&db, &CancellationToken::new()).await;
        let status = boogiebox_db::playback::get_bpm_analysis_status(&db.lock().unwrap()).unwrap();
        assert!(status.last_run.is_none(), "no batch should have run");

        // Enable background scheduling, but with no tracks missing BPM data.
        db.lock()
            .unwrap()
            .execute(
                "UPDATE settings SET value='true' WHERE key='bpmBackgroundEnabled'",
                [],
            )
            .unwrap();
        run_bpm_analysis_if_due(&db, &CancellationToken::new()).await;
        let status_after =
            boogiebox_db::playback::get_bpm_analysis_status(&db.lock().unwrap()).unwrap();
        assert!(
            status_after.last_run.is_none(),
            "no missing tracks means nothing to run"
        );
    }

    #[tokio::test]
    async fn run_bpm_analysis_if_due_runs_when_enabled_with_missing_tracks_and_no_next_run() {
        let _guard = RUN_LOCK.lock().await;
        let db = temp_db("if-due-runs");
        seed_track_missing_bpm(&db);
        db.lock()
            .unwrap()
            .execute(
                "UPDATE settings SET value='true' WHERE key='bpmBackgroundEnabled'",
                [],
            )
            .unwrap();

        run_bpm_analysis_if_due(&db, &CancellationToken::new()).await;
        let status = boogiebox_db::playback::get_bpm_analysis_status(&db.lock().unwrap()).unwrap();
        assert!(status.last_run.is_some(), "a due batch should have run");
    }

    fn enable_background(db: &DbPool) {
        db.lock()
            .unwrap()
            .execute(
                "UPDATE settings SET value='true' WHERE key='bpmBackgroundEnabled'",
                [],
            )
            .unwrap();
    }

    /// Production, 2026-12-27: a run did 50 tracks in 17 seconds and then waited two hours, 600 tracks a day.
    #[tokio::test]
    async fn a_due_run_goes_through_the_whole_library_not_one_batch() {
        let _guard = RUN_LOCK.lock().await;
        let _gate_guard = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        FAILURES.clear();
        let db = temp_db("sweep-all");
        let total = BPM_BATCH_SIZE * 2 + 5;
        for _ in 0..total {
            seed_track_missing_bpm(&db);
        }
        enable_background(&db);

        let result = run_library_sweep(&db, &CancellationToken::new())
            .await
            .unwrap()
            .expect("no other run");
        assert_eq!((result.processed, result.skipped), (total, total));
        assert!(!is_running());
        let status = boogiebox_db::playback::get_bpm_analysis_status(&db.lock().unwrap()).unwrap();
        assert!(status.next_run.is_some());
    }

    #[tokio::test]
    async fn a_sweep_goes_on_past_tracks_it_gave_up_on() {
        let _guard = RUN_LOCK.lock().await;
        let _gate_guard = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        FAILURES.clear();
        let db = temp_db("sweep-failures");
        let given_up = 7;
        for n in 0..(BPM_BATCH_SIZE * 2) {
            let id = seed_track_missing_bpm(&db);
            if n < given_up {
                FAILURES.note_failure(&id, true);
            }
        }
        enable_background(&db);
        let result = run_library_sweep(&db, &CancellationToken::new())
            .await
            .unwrap()
            .expect("no other run");
        FAILURES.clear();
        assert_eq!(result.processed, BPM_BATCH_SIZE * 2 - given_up);
    }

    #[tokio::test]
    async fn a_sweep_cut_short_stays_due() {
        let _guard = RUN_LOCK.lock().await;
        let _gate_guard = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        let db = temp_db("sweep-cut-short");
        seed_track_missing_bpm(&db);
        let next_run = |db: &DbPool| {
            boogiebox_db::playback::get_bpm_analysis_status(&db.lock().unwrap())
                .unwrap()
                .next_run
        };

        // Turned off by the admin.
        let result = run_library_sweep(&db, &CancellationToken::new())
            .await
            .unwrap()
            .expect("no other run");
        assert_eq!(result.processed, 0);
        assert!(next_run(&db).is_none());

        // The server stops.
        enable_background(&db);
        let cancel = CancellationToken::new();
        cancel.cancel();
        let result = run_library_sweep(&db, &cancel)
            .await
            .unwrap()
            .expect("no other run");
        assert_eq!(result.processed, 0);
        assert!(next_run(&db).is_none());
    }

    #[tokio::test]
    async fn only_one_library_run_at_a_time_and_a_dropped_one_frees_its_place() {
        let _guard = RUN_LOCK.lock().await;
        let db = temp_db("one-at-a-time");
        seed_track_missing_bpm(&db);
        let run = ActiveRun::begin().unwrap();
        assert!(is_running());
        let manual = run_bpm_analysis_batch(db.clone(), "test").await.unwrap();
        assert_eq!(manual.processed, 0);
        assert!(run_library_sweep(&db, &CancellationToken::new())
            .await
            .unwrap()
            .is_none());
        drop(run);
        assert!(!is_running());
    }

    #[tokio::test]
    async fn run_bpm_analysis_if_due_skips_while_priority_gate_is_active() {
        let _guard = RUN_LOCK.lock().await;
        let _gate_guard = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        let db = temp_db("if-due-gated");
        seed_track_missing_bpm(&db);
        db.lock()
            .unwrap()
            .execute(
                "UPDATE settings SET value='true' WHERE key='bpmBackgroundEnabled'",
                [],
            )
            .unwrap();

        let priority_guard = crate::mix_priority_gate::PriorityAnalysisGuard::acquire();
        run_bpm_analysis_if_due(&db, &CancellationToken::new()).await;
        drop(priority_guard);

        let status = boogiebox_db::playback::get_bpm_analysis_status(&db.lock().unwrap()).unwrap();
        assert!(
            status.last_run.is_none(),
            "a due background batch must not start while a mix build holds the priority gate"
        );
    }

    #[tokio::test]
    async fn run_bpm_analysis_for_tracks_only_touches_the_given_ids() {
        let _guard = RUN_LOCK.lock().await;
        let db = temp_db("targeted");
        let wanted = seed_track_missing_bpm(&db);
        let other = seed_track_missing_bpm(&db);

        let result = run_bpm_analysis_for_tracks(db.clone(), std::slice::from_ref(&wanted))
            .await
            .unwrap();
        assert_eq!(
            result.processed, 1,
            "only the requested track id is processed"
        );
        assert_eq!(
            result.skipped, 1,
            "its file is missing on disk, so it's skipped, not analyzed"
        );

        // The un-requested track is left completely alone: no bpm write attempt at all.
        let conn = db.lock().unwrap();
        let other_bpm_detected: Option<f64> = conn
            .query_row(
                "SELECT bpm_detected FROM tracks WHERE id = ?1",
                params![other],
                |r| r.get(0),
            )
            .unwrap();
        assert!(other_bpm_detected.is_none());
    }

    #[tokio::test]
    async fn run_bpm_analysis_for_tracks_is_a_no_op_for_an_empty_list() {
        let _guard = RUN_LOCK.lock().await;
        let db = temp_db("targeted-empty");
        let result = run_bpm_analysis_for_tracks(db, &[]).await.unwrap();
        assert_eq!(result.processed, 0);
        assert_eq!(result.analyzed, 0);
        assert_eq!(result.skipped, 0);
        assert_eq!(result.errors, 0);
    }
}
