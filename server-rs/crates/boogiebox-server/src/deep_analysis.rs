//! Defines Rust server support logic for Deep Analysis.

use crate::{ffmpeg::resolve_ffmpeg, mix_priority_gate, post_scan::PostScanState};
use boogiebox_db::{
    boogiemix::{
        claim_next_deep_analysis_job_filtered, complete_deep_analysis_job, fail_deep_analysis_job,
        get_deep_analysis_queue_status, get_setting, max_pending_deep_analysis_priority,
        queue_background_deep_analysis_batch, requeue_deep_analysis_job,
        reset_stale_deep_analysis_jobs, should_skip_deep_analysis, skip_deep_analysis_job,
        upsert_deep_analysis, ClaimedDeepAnalysisJob, MixTrackInput,
        DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS,
    },
    music::set_track_bpm_detected,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::Command,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

macro_rules! dlog {
    ($enabled:expr, $($arg:tt)*) => {
        if $enabled {
            tracing::debug!($($arg)*);
        }
    };
}

const DEEP_ANALYSIS_VERSION: i64 = 1;
const MODEL_HEAVY: &str = "mdx_extra_q";
const MODEL_LIGHT: &str = "htdemucs";
const MODEL_HPSS: &str = "hpss";
const DEFAULT_TIMEOUT_MS: u64 = 90 * 60 * 1000;

#[derive(Debug, Clone)]
struct DeepSettings {
    enabled: bool,
    max_concurrent: usize,
    timeout_ms: u64,
    prefer_gpu: bool,
    use_madmom: bool,
    cleanup_temp: bool,
    temp_dir: PathBuf,
    background_mode: String,
    pause_background: bool,
    max_duration_secs: Option<f64>,
    debug_logging: bool,
    preferred_model: String,
}

#[derive(Debug, Clone)]
struct RuntimeStatus {
    python: Option<PythonInvocation>,
    ffmpeg_available: bool,
    demucs_callable: bool,
    torch_available: bool,
    gpu_available: bool,
}

impl RuntimeStatus {
    fn enabled(&self) -> bool {
        self.python.is_some()
            && self.ffmpeg_available
            && self.demucs_callable
            && self.torch_available
    }
}

#[derive(Debug, Clone)]
struct PythonInvocation {
    command: PathBuf,
    base_args: Vec<String>,
    display_name: String,
}

const RUNTIME_CACHE_SECS: u64 = 60;
/// After a background discovery pass finds nothing to queue, wait this long
/// before scanning the library again; the pass is a full-table query.
const EMPTY_DISCOVERY_BACKOFF: Duration = Duration::from_secs(15 * 60);
/// Marker error returned when a job was stopped to free the machine for
/// higher-priority work; such a job is requeued rather than failed.
const PREEMPTED: &str = "preempted_by_higher_priority";

/// One in-flight deep-analysis job, tracked so higher-priority work
/// (a user-requested playlist analysis) can pause it.
#[derive(Clone)]
struct RunningJob {
    priority: i64,
    cancel: CancellationToken,
}

type RunningJobs = Arc<Mutex<HashMap<String, RunningJob>>>;

/// Snapshot of the running set: (count, highest running priority).
fn running_snapshot(running: &RunningJobs) -> (usize, i64) {
    match running.lock() {
        Ok(map) => (
            map.len(),
            map.values().map(|j| j.priority).max().unwrap_or(i64::MIN),
        ),
        Err(_) => (usize::MAX, i64::MIN),
    }
}

/// Cancels every running job ranked below `min_priority` so the higher-priority
/// request gets the machine. Cancelled jobs return to the pending queue.
fn preempt_below(running: &RunningJobs, min_priority: i64) {
    let Ok(map) = running.lock() else {
        return;
    };
    for (job_id, job) in map.iter() {
        if job.priority < min_priority && !job.cancel.is_cancelled() {
            tracing::info!(
                "[boogiemix:deep] pausing job {job_id} (priority {}) for pending priority {min_priority}",
                job.priority
            );
            job.cancel.cancel();
        }
    }
}

/// Documents the Start Deep Analysis Worker public API surface.
pub fn start_deep_analysis_worker(state: PostScanState) {
    tokio::spawn(async move {
        // Reset any jobs left in 'running' state from a previous unclean shutdown.
        let reset =
            on_db(&state, |state| {
                state.db.lock().map_err(|e| e.to_string()).and_then(|conn| {
                    reset_stale_deep_analysis_jobs(&conn).map_err(|e| e.to_string())
                })
            })
            .await;
        match reset {
            Some(Ok(0)) | None => {}
            Some(Ok(n)) => {
                tracing::info!(
                    "[boogiemix:deep] reset {n} stale running jobs to pending on startup"
                )
            }
            Some(Err(e)) => tracing::warn!("[boogiemix:deep] stale job reset failed: {e}"),
        }
        let running: RunningJobs = Arc::new(Mutex::new(HashMap::new()));
        let mut last_runtime: Option<(Instant, RuntimeStatus)> = None;
        let mut last_empty_discovery: Option<Instant> = None;
        let mut interval = tokio::time::interval(Duration::from_millis(1200));
        loop {
            tokio::select! {
                _ = state.cancel.cancelled() => break,
                _ = interval.tick() => {
                    run_tick(&state, running.clone(), &mut last_runtime, &mut last_empty_discovery)
                        .await
                }
            }
        }
    });
}

async fn run_tick(
    state: &PostScanState,
    running: RunningJobs,
    last_runtime: &mut Option<(Instant, RuntimeStatus)>,
    last_empty_discovery: &mut Option<Instant>,
) {
    // In-app setup rebuilds the environment; no job may start on a half-built one. (A sound model download
    // leaves the environment alone.)
    if crate::boogiemix_setup::hub().is_rebuilding() {
        *last_runtime = None;
        // Idle Demucs hosts run from the environment being rebuilt.
        crate::demucs_host::shutdown_all();
        return;
    }
    let settings = match on_db(state, load_settings).await {
        Some(Ok(settings)) => settings,
        None => return,
        Some(Err(err)) => {
            tracing::warn!("[boogiemix:deep] settings unavailable: {err}");
            return;
        }
    };
    let dbg = settings.debug_logging;
    let (current_active, highest_running) = running_snapshot(&running);
    if !settings.enabled {
        dlog!(
            dbg,
            "[boogiemix:deep] tick skipped: deep analysis disabled in settings"
        );
        return;
    }

    // A user-requested playlist deep analysis outranks background/library work:
    // pause anything lower that is already running so it gets the machine, and
    // hold the claim floor at the highest running tier so nothing lower starts
    // alongside it.
    let max_pending = on_db(state, |state| match state.db.lock() {
        Ok(conn) => max_pending_deep_analysis_priority(&conn).unwrap_or(None),
        Err(_) => None,
    })
    .await
    .flatten();
    if let Some(pending_priority) = max_pending {
        preempt_below(&running, pending_priority);
    }
    let claim_floor = highest_running;

    if current_active >= settings.max_concurrent {
        dlog!(
            dbg,
            "[boogiemix:deep] tick skipped: at concurrency limit ({current_active}/{max})",
            max = settings.max_concurrent
        );
        return;
    }

    // Enqueue background jobs before checking queue, so newly-queued work is visible.
    if should_discover_background_batch(&settings) && discovery_due(*last_empty_discovery) {
        dlog!(
            dbg,
            "[boogiemix:deep] checking background batch queue (mode={})",
            settings.background_mode
        );
        let mode = settings.background_mode.clone();
        match on_db(state, move |state| {
            maybe_queue_background_batch(state, &mode)
        })
        .await
        {
            Some(Ok(Some(0))) => *last_empty_discovery = Some(Instant::now()),
            Some(Ok(_)) => *last_empty_discovery = None,
            Some(Err(err)) => tracing::warn!("[boogiemix:deep] background queue failed: {err}"),
            None => {}
        }
    }

    // M-05: Check queue before spawning Python runtime detection processes.
    if !on_db(state, has_queued_jobs).await.unwrap_or(false) {
        dlog!(
            dbg,
            "[boogiemix:deep] tick: no pending or running jobs in queue"
        );
        return;
    }

    // H-01: Cache RuntimeStatus for 60 s to avoid spawning Python on every tick.
    let runtime = match last_runtime.as_ref() {
        Some((checked_at, rt)) if checked_at.elapsed().as_secs() < RUNTIME_CACHE_SECS => {
            dlog!(
                dbg,
                "[boogiemix:deep] using cached runtime status (age={}s)",
                checked_at.elapsed().as_secs()
            );
            rt.clone()
        }
        _ => {
            dlog!(
                dbg,
                "[boogiemix:deep] detecting Python runtime (cache expired or first tick)"
            );
            let rt = detect_runtime_with_debug(dbg).await;
            *last_runtime = Some((Instant::now(), rt.clone()));
            rt
        }
    };
    if !runtime.enabled() {
        if dbg {
            tracing::debug!(
                "[boogiemix:deep] runtime not usable — python={}, ffmpeg={}, demucs={}, torch={}, gpu={}",
                runtime.python.as_ref().map(|p| p.display_name.as_str()).unwrap_or("missing"),
                runtime.ffmpeg_available,
                runtime.demucs_callable,
                runtime.torch_available,
                runtime.gpu_available,
            );
        }
        return;
    }
    dlog!(
        dbg,
        "[boogiemix:deep] runtime ready — python={}, gpu={}",
        runtime
            .python
            .as_ref()
            .map(|p| p.display_name.as_str())
            .unwrap_or("?"),
        runtime.gpu_available,
    );

    while running_snapshot(&running).0 < settings.max_concurrent {
        // While the sound-profile lane has tracks to do, background jobs wait for it (jobs someone asked for don't).
        let include_background = !settings.pause_background && !crate::sound_profiles::wants_cpu();
        let claimed = on_db(state, move |state| {
            claim_job(state, include_background, claim_floor)
        })
        .await
        .unwrap_or_else(|| Err("claim task failed".into()));
        let job = match claimed {
            Ok(Some(job)) => job,
            Ok(None) => {
                dlog!(dbg, "[boogiemix:deep] no more claimable jobs this tick");
                break;
            }
            Err(err) => {
                tracing::warn!("[boogiemix:deep] claim failed: {err}");
                break;
            }
        };
        dlog!(
            dbg,
            "[boogiemix:deep] claimed job {} for track {} (duration={:?}s, fingerprint={})",
            job.id,
            job.track_id,
            job.duration,
            &job.file_fingerprint[..job.file_fingerprint.len().min(20)]
        );
        let cancel = CancellationToken::new();
        let job_key = job.id.to_string();
        if let Ok(mut map) = running.lock() {
            map.insert(
                job_key.clone(),
                RunningJob {
                    priority: job.priority,
                    cancel: cancel.clone(),
                },
            );
        }
        let state = state.clone();
        let settings = settings.clone();
        let runtime = runtime.clone();
        let running = running.clone();
        tokio::spawn(async move {
            if let Err(err) =
                process_job(&state, &settings, &runtime, job.clone(), cancel.clone()).await
            {
                let preempted = err == PREEMPTED;
                let track = describe_job_track(&job);
                if preempted {
                    tracing::info!(
                        "[boogiemix:deep] job {} paused and requeued for higher-priority work",
                        job.id
                    );
                } else {
                    tracing::error!("[boogiemix:deep] job {} failed for {track}: {err}", job.id);
                }
                let job_id = job.id.clone();
                let db = state.db.clone();
                let attempts = tokio::task::spawn_blocking(move || {
                    let conn = db.lock().ok()?;
                    if preempted {
                        let _ = requeue_deep_analysis_job(&conn, &job_id);
                        None
                    } else {
                        fail_deep_analysis_job(&conn, &job_id, &err).ok()
                    }
                })
                .await
                .ok()
                .flatten();
                if attempts == Some(DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS) {
                    tracing::warn!(
                        "[boogiemix:deep] giving up on {track} after {DEEP_ANALYSIS_MAX_BACKGROUND_ATTEMPTS} failed attempts; background analysis skips it until the file changes (a manual or forced run still retries it)"
                    );
                }
            }
            if let Ok(mut map) = running.lock() {
                map.remove(&job_key);
            }
        });
    }
}

/// Whether this tick should look for more generic background work to queue.
/// A BoogieMix build's own pre-render wait outranks discovering *new*
/// background work — stand down while one is in flight
/// (wip/boogiemix-story-timeline-plan.md §4.7). Jobs already
/// pending/running are unaffected by this — they still get claimed/preempted
/// via the existing priority mechanics in `run_tick`.
fn should_discover_background_batch(settings: &DeepSettings) -> bool {
    !settings.pause_background
        && settings.background_mode != "off"
        && !mix_priority_gate::is_active()
}

fn has_queued_jobs(state: &PostScanState) -> bool {
    match state.db.lock() {
        Ok(conn) => match get_deep_analysis_queue_status(&conn) {
            Ok(status) => status.pending > 0 || status.running > 0,
            Err(_) => true,
        },
        Err(_) => true,
    }
}

/// Runs a DB-bound step on the blocking pool so waiting for the shared
/// connection never parks a Tokio worker that is serving HTTP requests.
async fn on_db<T, F>(state: &PostScanState, f: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(&PostScanState) -> T + Send + 'static,
{
    let state = state.clone();
    tokio::task::spawn_blocking(move || f(&state)).await.ok()
}

fn discovery_due(last_empty: Option<Instant>) -> bool {
    last_empty.is_none_or(|at| at.elapsed() >= EMPTY_DISCOVERY_BACKOFF)
}

/// Returns `None` when the queue already has work (discovery skipped), or the
/// number of newly queued jobs.
fn maybe_queue_background_batch(
    state: &PostScanState,
    mode: &str,
) -> Result<Option<usize>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let status = get_deep_analysis_queue_status(&conn).map_err(|e| e.to_string())?;
    if status.pending > 0 || status.running > 0 {
        return Ok(None);
    }
    let max_duration_secs = max_duration_secs_from_setting(
        get_setting(&conn, "boogiemixDeepAnalysisMaxDurationMins").as_deref(),
    );
    let queued = queue_background_deep_analysis_batch(&conn, mode, 10, max_duration_secs)
        .map_err(|e| e.to_string())?;
    if queued > 0 {
        tracing::info!("[boogiemix:deep] queued {queued} background deep-analysis jobs");
    }
    Ok(Some(queued))
}

fn claim_job(
    state: &PostScanState,
    include_background: bool,
    min_priority: i64,
) -> Result<Option<ClaimedDeepAnalysisJob>, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    claim_next_deep_analysis_job_filtered(&conn, include_background, min_priority)
        .map_err(|e| e.to_string())
}

async fn process_job(
    state: &PostScanState,
    settings: &DeepSettings,
    runtime: &RuntimeStatus,
    job: ClaimedDeepAnalysisJob,
    cancel: CancellationToken,
) -> Result<(), String> {
    let dbg = settings.debug_logging;
    dlog!(
        dbg,
        "[boogiemix:deep] START job={} track={} | \"{}\" — {} | file={:?} | duration={:.1}s",
        job.id,
        job.track_id,
        job.artist.as_deref().unwrap_or("?"),
        job.title.as_deref().unwrap_or("?"),
        job.file_path,
        job.duration.unwrap_or(0.0)
    );

    let track = MixTrackInput {
        track_id: job.track_id.clone(),
        file_path: job.file_path.clone(),
        title: None,
        artist: None,
        duration: job.duration,
        bpm: None,
        bpm_detected: None,
        file_size: None,
        scanned_at: None,
        position: 0,
    };
    if let Some(reason) = should_skip_deep_analysis(&track, settings.max_duration_secs) {
        dlog!(dbg, "[boogiemix:deep] job {} skipped: {reason}", job.id);
        let conn = state.db.lock().map_err(|e| e.to_string())?;
        skip_deep_analysis_job(&conn, &job.id, reason).map_err(|e| e.to_string())?;
        return Ok(());
    }

    let Some(python) = runtime.python.as_ref() else {
        return Err("runtime_unavailable".into());
    };
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — python={}",
        job.id,
        python.display_name
    );

    let temp_dir_create = std::fs::create_dir_all(&settings.temp_dir);
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — temp_dir={:?} create={:?}",
        job.id,
        settings.temp_dir,
        temp_dir_create.is_ok()
    );
    temp_dir_create.map_err(|e| e.to_string())?;

    let use_gpu = settings.prefer_gpu && runtime.gpu_available;
    // No GPU → force HPSS (fast CPU path). GPU → honour user preference.
    let demucs_model = if !use_gpu {
        MODEL_HPSS
    } else {
        match settings.preferred_model.as_str() {
            MODEL_LIGHT => MODEL_LIGHT,
            MODEL_HPSS => MODEL_HPSS,
            _ => MODEL_HEAVY,
        }
    };
    let model_reason = if !use_gpu {
        format!(
            "forced=hpss (no GPU: prefer_gpu={} gpu_available={})",
            settings.prefer_gpu, runtime.gpu_available
        )
    } else {
        format!(
            "setting={} → resolved={demucs_model}",
            settings.preferred_model
        )
    };
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — MODEL: {demucs_model} ({model_reason})",
        job.id
    );
    // Beat tracking is deliberately NOT tied to the model/GPU decision above.
    //
    // It used to be (`use_madmom && demucs_model != MODEL_HPSS`), which meant a
    // machine without a GPU — forced to HPSS just above — silently got no beat
    // grid at all: no downbeats, no tempo, so no phrase snapping and no
    // beat-matched transitions, with no way for the user to opt back in. That
    // coupling never held technically either: madmom has no GPU backend, so the
    // GPU was never what made it affordable.
    //
    // The cost is real but bounded: the model ensemble runs side by side in
    // one process (madmom_batch.py, ~4 s for a 4-minute track here), beside
    // the separation when the machine has CPUs to spare. `run_python_worker_with_debug` is already given a budget of
    // `max(duration * 5s, base)`, so a machine slow enough to matter fails
    // cleanly on that timeout rather than hanging, and `boogiemixUseMadmom`
    // stays as the honest switch for anyone who still wants it off.
    let use_madmom = settings.use_madmom;
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — use_madmom={use_madmom} (settings={} model={demucs_model})",
        job.id,
        settings.use_madmom
    );
    // Demucs runs in a resident host process (demucs_host.rs) that keeps its model loaded between tracks.
    let demucs_via_host = demucs_model != MODEL_HPSS && host_script_path().is_some();
    let payload = serde_json::json!({
        "track_id": job.track_id,
        "file_path": job.file_path,
        "duration_sec": job.duration,
        "analysis_version": DEEP_ANALYSIS_VERSION,
        "demucs_model": demucs_model,
        "use_gpu": use_gpu,
        "use_madmom": use_madmom,
        "cleanup_temp": settings.cleanup_temp,
        "temp_root": settings.temp_dir,
        "demucs_via_host": demucs_via_host,
        // The worker sizes how much of one analysis runs at once by the CPUs per running analysis.
        "max_concurrent": settings.max_concurrent,
    });
    let host = demucs_via_host.then(|| HostContext {
        python: python.clone(),
        rules: crate::demucs_host::RequestRules {
            job_file: job.file_path.clone(),
            temp_dir: settings.temp_dir.clone(),
            model: demucs_model.to_string(),
            device: if use_gpu { "cuda" } else { "cpu" }.to_string(),
        },
    });
    let analysis_secs = job.duration.unwrap_or(300.0);
    let effective_timeout_ms = ((analysis_secs * 5_000.0) as u64).max(settings.timeout_ms);
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — timeout={:.1}min (track={:.1}s base={:.1}min) python={} madmom={}",
        job.id,
        effective_timeout_ms as f64 / 60_000.0,
        analysis_secs,
        settings.timeout_ms as f64 / 60_000.0,
        python.display_name,
        settings.use_madmom
    );
    let worker_script = worker_script_path();
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — worker_script={:?}",
        job.id,
        worker_script
    );
    let start = Instant::now();
    let output = run_python_worker_with_debug(
        python,
        &payload,
        effective_timeout_ms,
        dbg,
        &job.id.to_string(),
        &cancel,
        host,
    )
    .await?;
    let processing_ms = start.elapsed().as_millis().min(i64::MAX as u128) as i64;
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — python worker returned in {}ms",
        job.id,
        processing_ms
    );
    let analysis_version = output["analysis_version"]
        .as_i64()
        .unwrap_or(DEEP_ANALYSIS_VERSION);
    let demucs_model = output["demucs_model"].as_str().unwrap_or(demucs_model);
    let used_gpu = output["used_gpu"].as_bool().unwrap_or(false);
    let energy = output["energy_score_refined"].as_f64().unwrap_or(0.5);
    let confidence = output["confidence"].as_f64().unwrap_or(0.0);
    let bpm_refined = output["bpm_refined"].as_f64();
    let used_demucs = output["used_demucs"].as_bool().unwrap_or(false);
    let schema_version = output["analysis_schema_version"].as_i64().unwrap_or(2);
    dlog!(dbg, "[boogiemix:deep] job {} — output summary: schema_v={} analysis_v={} model={} used_gpu={} used_demucs={} confidence={:.3} energy={:.3} bpm_refined={:?}",
        job.id, schema_version, analysis_version, demucs_model, used_gpu, used_demucs, confidence, energy, bpm_refined);

    // If Demucs failed internally the worker still exits 0 with fallback data.
    // Treat this as a job failure so it retries rather than storing junk.
    // Only applies when a Demucs model was actually requested — HPSS mode
    // (forced on no-GPU machines) never runs Demucs by design.
    if demucs_model != MODEL_HPSS && !used_demucs {
        let demucs_err = demucs_error_tail(&output, 200);
        tracing::warn!(
            "[boogiemix:deep] job {} — demucs fallback for {}, marking failed: {demucs_err}",
            job.id,
            describe_job_track(&job)
        );
        return Err(format!("demucs_fallback: {demucs_err}"));
    }

    // Merge key_neural and cue_points into transition_hints_json so they are
    // stored without requiring a DB schema change.
    let hints_json = {
        let base = json_field(&output, "transition_hints_json", "{}");
        let mut hints: serde_json::Value =
            serde_json::from_str(&base).unwrap_or(serde_json::Value::Object(Default::default()));
        if let Some(obj) = hints.as_object_mut() {
            if let Some(kn) = output.get("key_neural") {
                if !kn.is_null() {
                    obj.insert("keyNeural".to_string(), kn.clone());
                }
            }
            if let Some(cp) = output.get("cue_points") {
                if !cp.is_null() {
                    obj.insert("cuePoints".to_string(), cp.clone());
                }
            }
            if let Some(bg) = output.get("beat_grid") {
                if !bg.is_null() {
                    obj.insert("beatGrid".to_string(), bg.clone());
                }
            }
            if let Some(ne) = output.get("neural_embedding") {
                if !ne.is_null() {
                    obj.insert("neuralEmbedding".to_string(), ne.clone());
                }
            }
        }
        serde_json::to_string(&hints).unwrap_or(base)
    };

    let conn = state.db.lock().map_err(|e| e.to_string())?;
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — writing deep analysis to DB for track {}",
        job.id,
        job.track_id
    );
    let upsert_result = upsert_deep_analysis(
        &conn,
        &job.track_id,
        analysis_version,
        schema_version,
        demucs_model,
        used_gpu,
        &job.file_fingerprint,
        &json_field(&output, "stem_feature_json", "{}"),
        &json_field(&output, "vocal_windows_json", "[]"),
        &json_field(&output, "drum_windows_json", "[]"),
        &json_field(&output, "bass_windows_json", "[]"),
        &json_field(&output, "section_json", "[]"),
        &json_field(&output, "phrase_boundaries_json", "[]"),
        &json_field(&output, "intro_outro_refined_json", "{}"),
        energy,
        &hints_json,
        &json_field(&output, "transition_windows_json", "[]"),
        confidence,
        job.duration,
        output["processing_time_ms"]
            .as_i64()
            .unwrap_or(processing_ms),
    );
    match &upsert_result {
        Ok(_) => dlog!(
            dbg,
            "[boogiemix:deep] job {} — DB upsert successful",
            job.id
        ),
        Err(e) => tracing::error!("[boogiemix:deep] job {} — DB upsert failed: {e}", job.id),
    }
    upsert_result.map_err(|e| e.to_string())?;

    // Write bpm_refined back to tracks.bpm_detected so it's available for
    // BPM matching without needing to reload deep features every time.
    tracing::debug!(track_id = %job.track_id, bpm_refined = ?bpm_refined, "deep analysis bpm_refined");
    if let Some(bpm) = bpm_refined.filter(|&b| (60.0..=220.0).contains(&b)) {
        match set_track_bpm_detected(&conn, &job.track_id, bpm, "deep_analysis") {
            Ok(_) => tracing::debug!(track_id = %job.track_id, bpm, "wrote bpm_detected to tracks"),
            Err(e) => {
                tracing::warn!(track_id = %job.track_id, bpm, err = %e, "failed to write bpm_detected")
            }
        }
    }

    let complete_result = complete_deep_analysis_job(&conn, &job.id);
    match &complete_result {
        Ok(_) => dlog!(
            dbg,
            "[boogiemix:deep] job {} — marked complete in DB",
            job.id
        ),
        Err(e) => tracing::error!(
            "[boogiemix:deep] job {} — failed to mark complete: {e}",
            job.id
        ),
    }
    complete_result.map_err(|e| e.to_string())?;
    tracing::info!("[boogiemix:deep] job {} completed: track={} confidence={:.3} energy={:.3} processing_ms={}",
        job.id, job.track_id, confidence, energy, processing_ms);
    note_beat_grid(
        output["beat_grid_status"].as_str(),
        output["beat_grid_detail"].as_str().unwrap_or(""),
        &describe_job_track(&job),
    );
    Ok(())
}

// ── Beat-grid warnings ───────────────────────────────────────────────────────────
//
// An analysis without a beat grid still succeeds (mixes fall back to BPM tags and the BPM lane), so a broken beat
// tracker went unnoticed: one server stored 40,618 analyses without a grid because FFmpeg wasn't on the service's
// PATH. The worker now says why a grid is missing; real problems become warnings in the server log (the admin Logs
// page), at most once an hour for each kind, with how many tracks it hit meanwhile.

const BEAT_GRID_WARN_EVERY: Duration = Duration::from_secs(60 * 60);

/// Counts occurrences of one problem and says when to warn again.
#[derive(Debug, Default)]
struct WarnGate {
    last: Option<Instant>,
    since: u64,
}

impl WarnGate {
    /// Counts one occurrence; `Some(count since the last warning)` when a warning is due: the first time, then
    /// once per `every`.
    fn hit(&mut self, now: Instant, every: Duration) -> Option<u64> {
        self.since += 1;
        if self
            .last
            .is_some_and(|at| now.saturating_duration_since(at) < every)
        {
            return None;
        }
        self.last = Some(now);
        Some(std::mem::take(&mut self.since))
    }
}

static BEAT_GRID_GATES: std::sync::LazyLock<Mutex<HashMap<&'static str, WarnGate>>> =
    std::sync::LazyLock::new(Default::default);

/// The kind of problem and what it means, for a worker's `beat_grid_status`; `None` when nothing is wrong: a grid,
/// a track without a beat, beat tracking switched off, or a worker too old to say.
fn beat_grid_problem(status: &str) -> Option<(&'static str, &'static str)> {
    match status {
        "ffmpeg_missing" => Some((
            "ffmpeg_missing",
            "the deep-analysis worker can't run FFmpeg, which madmom needs to read audio",
        )),
        "madmom_missing" => Some((
            "madmom_missing",
            "madmom isn't installed in the deep-analysis Python environment (run Deep Analysis setup again)",
        )),
        "timeout" => Some(("timeout", "beat tracking timed out")),
        "failed" => Some(("failed", "beat tracking failed")),
        _ => None,
    }
}

/// Failed or timed-out beat tracking shows in Settings once this many tracks in a row hit it, so one bad file
/// doesn't. A missing FFmpeg or madmom hits every track, so it shows at once.
const BEAT_GRID_SHOW_AFTER: u64 = 3;

/// The problem the latest tracks hit, and how many in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BeatGridStreak {
    kind: &'static str,
    tracks: u64,
}

static BEAT_GRID_STREAK: Mutex<Option<BeatGridStreak>> = Mutex::new(None);

/// What Settings shows while beat tracking isn't working (`GET /api/boogiemix/deep-analysis/status`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BeatGridWarning {
    pub problem: &'static str,
    pub tracks: u64,
}

/// The streak after one more track: a problem extends or starts one; a grid, a track without a beat or beat
/// tracking switched off ends it; a worker too old to say leaves it.
fn next_streak(current: Option<BeatGridStreak>, status: Option<&str>) -> Option<BeatGridStreak> {
    let Some(status) = status else {
        return current;
    };
    let (kind, _) = beat_grid_problem(status)?;
    let tracks = current
        .filter(|streak| streak.kind == kind)
        .map_or(1, |streak| streak.tracks + 1);
    Some(BeatGridStreak { kind, tracks })
}

fn streak_warning(streak: Option<BeatGridStreak>) -> Option<BeatGridWarning> {
    let streak = streak?;
    let every_track = matches!(streak.kind, "ffmpeg_missing" | "madmom_missing");
    (every_track || streak.tracks >= BEAT_GRID_SHOW_AFTER).then_some(BeatGridWarning {
        problem: streak.kind,
        tracks: streak.tracks,
    })
}

/// The beat tracking problem to show in Settings, if there is one now.
pub fn beat_grid_warning() -> Option<BeatGridWarning> {
    streak_warning(*BEAT_GRID_STREAK.lock().unwrap_or_else(|p| p.into_inner()))
}

fn note_beat_grid(status: Option<&str>, detail: &str, track: &str) {
    {
        let mut streak = BEAT_GRID_STREAK.lock().unwrap_or_else(|p| p.into_inner());
        *streak = next_streak(*streak, status);
    }
    let Some((kind, problem)) = status.and_then(beat_grid_problem) else {
        return;
    };
    tracing::debug!("[boogiemix:deep] no beat grid for {track}: {kind}: {detail}");
    let due = BEAT_GRID_GATES
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .entry(kind)
        .or_default()
        .hit(Instant::now(), BEAT_GRID_WARN_EVERY);
    if let Some(count) = due {
        tracing::warn!(
            "[boogiemix:deep] no beat grid: {problem}. Mixes fall back to BPM tags and the BPM lane. \
             {count} track(s) since the last warning; latest {track}: {detail}"
        );
    }
}

/// `"Artist - Title" (path)` for log lines, so an admin can find the file.
fn describe_job_track(job: &ClaimedDeepAnalysisJob) -> String {
    let name = match (job.artist.as_deref(), job.title.as_deref()) {
        (Some(artist), Some(title)) => format!("\"{artist} - {title}\""),
        (None, Some(title)) => format!("\"{title}\""),
        _ => "track".to_string(),
    };
    format!("{name} ({})", job.file_path)
}

/// Last `max_chars` of the worker's `demucsError`. The worker sends
/// `transition_hints_json` as an object, older builds as a JSON string.
/// The tail is kept because Python tracebacks end with the actual error.
fn demucs_error_tail(output: &Value, max_chars: usize) -> String {
    let hints = match &output["transition_hints_json"] {
        Value::String(s) => serde_json::from_str::<Value>(s).unwrap_or(Value::Null),
        v => v.clone(),
    };
    let err = hints["demucsError"]
        .as_str()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .unwrap_or("demucs did not run");
    let skip = err.chars().count().saturating_sub(max_chars);
    err.chars().skip(skip).collect()
}

fn json_field(output: &Value, key: &str, fallback: &str) -> String {
    match output.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(v) => serde_json::to_string(v).unwrap_or_else(|_| fallback.to_string()),
        None => fallback.to_string(),
    }
}

/// What a job's worker needs to have its separations run on a resident Demucs host.
struct HostContext {
    python: PythonInvocation,
    rules: crate::demucs_host::RequestRules,
}

/// The environment every BoogieMix Python process gets from the server (worker and Demucs host).
fn apply_python_env(cmd: &mut Command) {
    let model_cache_dir = model_cache_path();
    cmd.env("TORCH_HOME", &model_cache_dir)
        .env("XDG_CACHE_HOME", &model_cache_dir)
        // Disable numba JIT to prevent LLVM cache-write hangs on first run on clean machines.
        .env("NUMBA_DISABLE_JIT", "1")
        // Prevent OpenBLAS/OMP from spinning up thread pools when spawned from Rust —
        // on Windows this can deadlock during numpy initialization in a subprocess.
        .env("OMP_NUM_THREADS", "1")
        .env("OPENBLAS_NUM_THREADS", "1")
        .env("MKL_NUM_THREADS", "1")
        .env("BLAS_NUM_THREADS", "1");
    // madmom (the beat grid) and the worker's own ffmpeg/ffprobe calls run them by name, and the Windows service
    // has no FFmpeg on PATH: without this every beat grid came back empty.
    if let Some(path) = crate::ffmpeg::path_with_ffmpeg() {
        cmd.env("PATH", path);
    }
}

/// The Demucs host command (`demucs_host.py` beside the worker), or None when the script is missing.
fn host_command(python: &PythonInvocation) -> Option<Command> {
    let script = host_script_path()?;
    let mut cmd = Command::new(&python.command);
    cmd.args(&python.base_args).arg(script);
    apply_python_env(&mut cmd);
    Some(cmd)
}

async fn run_python_worker_with_debug(
    python: &PythonInvocation,
    payload: &Value,
    timeout_ms: u64,
    dbg: bool,
    job_id: &str,
    cancel: &CancellationToken,
    host: Option<HostContext>,
) -> Result<Value, String> {
    use tokio::io::AsyncWriteExt;
    let script = worker_script_path().ok_or_else(|| "worker_script_missing".to_string())?;
    let mut args = python.base_args.clone();
    args.push(script.display().to_string());
    // One line: with a Demucs host the worker keeps reading stdin for the host's replies.
    let mut payload_bytes = payload.to_string().into_bytes();
    payload_bytes.push(b'\n');

    dlog!(
        dbg,
        "[boogiemix:deep] job {} — spawning python: {:?} {:?}",
        job_id,
        python.command,
        args
    );
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — payload_bytes={} timeout_ms={}",
        job_id,
        payload_bytes.len(),
        timeout_ms
    );

    dlog!(
        dbg,
        "[boogiemix:deep] job {} — TORCH_HOME={:?} demucs_host={}",
        job_id,
        model_cache_path(),
        host.is_some()
    );

    let mut cmd = Command::new(&python.command);
    cmd.args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    apply_python_env(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| {
        tracing::error!("[boogiemix:deep] job {} — spawn failed: {e}", job_id);
        e.to_string()
    })?;
    let pid = child.id();
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — python pid={:?}",
        job_id,
        pid
    );

    let mut stdin = child.stdin.take();
    if let Some(writer) = stdin.as_mut() {
        let write_result = writer.write_all(&payload_bytes).await;
        let _ = writer.flush().await;
        dlog!(
            dbg,
            "[boogiemix:deep] job {} — stdin write result: {:?}",
            job_id,
            write_result.is_ok()
        );
    }
    if host.is_none() {
        // EOF signals the worker to start processing; with a Demucs host stdin stays open for its replies.
        stdin = None;
    }
    dlog!(
        dbg,
        "[boogiemix:deep] job {} — waiting for python (timeout={}ms)…",
        job_id,
        timeout_ms
    );

    // Stream stderr line-by-line in real-time so we can see which step hangs.
    let stderr_stream = child.stderr.take();
    let job_id_log = job_id.to_string();
    let stderr_task: tokio::task::JoinHandle<String> = tokio::spawn(async move {
        let mut buf = String::new();
        if let Some(stderr) = stderr_stream {
            let mut reader = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = reader.next_line().await {
                dlog!(dbg, "[boogiemix:deep] job {} [py] {}", job_id_log, line);
                buf.push_str(&line);
                buf.push('\n');
            }
        }
        buf
    });

    // Collect stdout (answering the worker's Demucs requests on the way) and wait for exit under the timeout,
    // unless higher-priority work preempts this job first. A request still running on a host when the job is
    // preempted or times out is dropped, which stops that host.
    let stdout = child.stdout.take();
    let host_ref = host.as_ref();
    let serve = move |request| async move {
        match host_ref {
            Some(h) => {
                crate::demucs_host::serve_request(
                    &h.python.command,
                    || host_command(&h.python),
                    &h.rules,
                    request,
                )
                .await
            }
            None => serde_json::json!({"ok": false, "error": "no demucs host for this job"}),
        }
    };
    let mut worker_output = String::new();
    let wait_result = tokio::select! {
        biased;
        _ = cancel.cancelled() => None,
        result = timeout(Duration::from_millis(timeout_ms), async {
            if let Some(stdout) = stdout {
                match crate::demucs_host::relay(BufReader::new(stdout), stdin.as_mut(), serve).await {
                    Ok(output) => worker_output = output,
                    Err(e) => tracing::warn!("[boogiemix:deep] job {} — reading the worker failed: {e}", job_id),
                }
            }
            child.wait().await
        }) => Some(result),
    };
    drop(stdin);

    let Some(wait_result) = wait_result else {
        // Kill the worker (and the madmom runs it started) so its slot (and CPU/GPU) frees up immediately; the job
        // itself is returned to the pending queue by the caller.
        tracing::info!(
            "[boogiemix:deep] job {} — preempted, killing python (pid={:?})",
            job_id,
            pid
        );
        crate::boogiemix_setup::kill_tree(&mut child).await;
        let _ = stderr_task.await;
        return Err(PREEMPTED.to_string());
    };
    if wait_result.is_err() {
        crate::boogiemix_setup::kill_tree(&mut child).await;
    }

    let stderr_raw = stderr_task.await.unwrap_or_default();

    match wait_result {
        Err(_) => {
            tracing::error!(
                "[boogiemix:deep] job {} — TIMEOUT after {}ms (pid={:?})",
                job_id,
                timeout_ms,
                pid
            );
            Err("process_timeout".to_string())
        }
        Ok(Err(e)) => {
            tracing::error!("[boogiemix:deep] job {} — wait error: {e}", job_id);
            Err(e.to_string())
        }
        Ok(Ok(status)) => {
            let stdout_len = worker_output.len();
            dlog!(
                dbg,
                "[boogiemix:deep] job {} — exit_status={} stdout_bytes={} stderr_bytes={}",
                job_id,
                status,
                stdout_len,
                stderr_raw.len()
            );
            if status.success() {
                let stdout = worker_output.as_str();
                let parse_result = serde_json::from_str(stdout.trim());
                match parse_result {
                    Ok(v) => {
                        dlog!(dbg, "[boogiemix:deep] job {} — JSON parse OK", job_id);
                        Ok(v)
                    }
                    Err(e) => {
                        let preview: String = stdout.trim().chars().take(200).collect();
                        tracing::error!("[boogiemix:deep] job {} — JSON parse error: {e}; stdout preview: {preview}", job_id);
                        Err(format!("invalid worker JSON: {e}"))
                    }
                }
            } else {
                let tail: String = stderr_raw
                    .chars()
                    .rev()
                    .take(2000)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                tracing::error!(
                    "[boogiemix:deep] job {} — python exited with {status}; stderr tail:\n{tail}",
                    job_id
                );
                Err(tail)
            }
        }
    }
}

fn load_settings(state: &PostScanState) -> Result<DeepSettings, String> {
    let conn = state.db.lock().map_err(|e| e.to_string())?;
    let enabled = parse_bool(
        get_setting(&conn, "boogiemixDeepAnalysisEnabled").as_deref(),
        true,
    );
    let max_concurrent = get_setting(&conn, "boogiemixDeepAnalysisMaxConcurrent")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 4);
    let timeout_ms = get_setting(&conn, "boogiemixDeepAnalysisTimeoutMs")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(DEFAULT_TIMEOUT_MS)
        .clamp(30_000, 4 * 60 * 60_000);
    let prefer_gpu = parse_bool(
        get_setting(&conn, "boogiemixDeepAnalysisPreferGpu").as_deref(),
        true,
    );
    let use_madmom = parse_bool(get_setting(&conn, "boogiemixUseMadmom").as_deref(), true);
    let cleanup_temp = parse_bool(
        get_setting(&conn, "boogiemixDeepAnalysisCleanupTemp").as_deref(),
        true,
    );
    let temp_dir = get_setting(&conn, "boogiemixDeepAnalysisTempDir")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("boogiemix-demucs"));
    let background_mode = normalize_background_mode(
        get_setting(&conn, "boogiemixDeepAnalysisBackgroundMode").as_deref(),
    );
    let pause_background = parse_bool(
        get_setting(&conn, "boogiemixDeepAnalysisPauseBackground").as_deref(),
        false,
    );
    let max_duration_secs = max_duration_secs_from_setting(
        get_setting(&conn, "boogiemixDeepAnalysisMaxDurationMins").as_deref(),
    );
    let debug_logging = parse_bool(
        get_setting(&conn, "deepmixDebugLoggingEnabled").as_deref(),
        false,
    );
    let preferred_model = get_setting(&conn, "boogiemixDeepAnalysisModel")
        .map(|v| v.trim().to_string())
        .filter(|v| matches!(v.as_str(), MODEL_HEAVY | MODEL_LIGHT | MODEL_HPSS))
        .unwrap_or_else(|| MODEL_HEAVY.to_string());
    Ok(DeepSettings {
        enabled,
        max_concurrent,
        timeout_ms,
        prefer_gpu,
        use_madmom,
        cleanup_temp,
        temp_dir,
        background_mode,
        pause_background,
        max_duration_secs,
        debug_logging,
        preferred_model,
    })
}

async fn detect_runtime_with_debug(dbg: bool) -> RuntimeStatus {
    dlog!(
        dbg,
        "[boogiemix:deep] detect_runtime: probing Python candidates"
    );
    let python = detect_python_with_debug(dbg).await;
    let ffmpeg_path = resolve_ffmpeg();
    let ffmpeg_available =
        command_success(ffmpeg_path.clone(), ["-version"], Duration::from_secs(5)).await;
    dlog!(
        dbg,
        "[boogiemix:deep] detect_runtime: ffmpeg={:?} available={}",
        ffmpeg_path,
        ffmpeg_available
    );
    let mut demucs_callable = false;
    let mut torch_available = false;
    let mut gpu_available = false;
    if let Some(invocation) = python.as_ref() {
        dlog!(
            dbg,
            "[boogiemix:deep] detect_runtime: checking demucs importability"
        );
        demucs_callable = python_bool(
            invocation,
            "import importlib.util; print('true' if importlib.util.find_spec('demucs') else 'false')",
        )
        .await;
        dlog!(
            dbg,
            "[boogiemix:deep] detect_runtime: demucs_callable={}",
            demucs_callable
        );
        dlog!(
            dbg,
            "[boogiemix:deep] detect_runtime: checking torch importability"
        );
        torch_available = python_bool(
            invocation,
            "import importlib.util; print('true' if importlib.util.find_spec('torch') else 'false')",
        )
        .await;
        dlog!(
            dbg,
            "[boogiemix:deep] detect_runtime: torch_available={}",
            torch_available
        );
        if torch_available {
            dlog!(
                dbg,
                "[boogiemix:deep] detect_runtime: checking CUDA availability"
            );
            gpu_available = python_bool(
                invocation,
                "import torch; print('true' if torch.cuda.is_available() else 'false')",
            )
            .await;
            dlog!(
                dbg,
                "[boogiemix:deep] detect_runtime: gpu_available={}",
                gpu_available
            );
        }
    } else {
        dlog!(
            dbg,
            "[boogiemix:deep] detect_runtime: no suitable Python found — skipping package checks"
        );
    }
    RuntimeStatus {
        python,
        ffmpeg_available,
        demucs_callable,
        torch_available,
        gpu_available,
    }
}

async fn detect_python_with_debug(dbg: bool) -> Option<PythonInvocation> {
    let mut candidates = python_candidates();
    dlog!(
        dbg,
        "[boogiemix:deep] detect_python: venv candidates found: {}",
        candidates.len()
    );
    for c in &candidates {
        dlog!(dbg, "[boogiemix:deep]   candidate venv: {:?}", c.command);
    }
    candidates.push(PythonInvocation {
        command: PathBuf::from("python"),
        base_args: Vec::new(),
        display_name: "python".to_string(),
    });
    candidates.push(PythonInvocation {
        command: PathBuf::from("py"),
        base_args: vec!["-3".to_string()],
        display_name: "py -3".to_string(),
    });

    for candidate in candidates {
        dlog!(
            dbg,
            "[boogiemix:deep] detect_python: probing {:?}",
            candidate.command
        );
        if python_min_version(&candidate).await {
            dlog!(
                dbg,
                "[boogiemix:deep] detect_python: selected {}",
                candidate.display_name
            );
            tracing::debug!(
                "[boogiemix:deep] using Python runtime {}",
                candidate.display_name
            );
            return Some(candidate);
        } else {
            dlog!(
                dbg,
                "[boogiemix:deep] detect_python: {:?} failed version check",
                candidate.command
            );
        }
    }
    dlog!(
        dbg,
        "[boogiemix:deep] detect_python: no suitable Python found"
    );
    None
}

/// The Python deep analysis uses (command and leading arguments), for the sound-profile worker and the sound
/// model download.
pub(crate) async fn python_command() -> Option<(PathBuf, Vec<String>)> {
    detect_python_with_debug(false)
        .await
        .map(|p| (p.command, p.base_args))
}

fn python_candidates() -> Vec<PythonInvocation> {
    // Check both the dev layout (repo-root/Services/...) and the installed layout
    // (exe-dir/resources/Services/...) for the managed venv python.
    // Windows venv: .venv/Scripts/python.exe  Linux venv: .venv/bin/python
    #[cfg(windows)]
    let venv_python: &[&str] = &["Scripts", "python.exe"];
    #[cfg(not(windows))]
    let venv_python: &[&str] = &["bin", "python"];

    let base_rels: &[&[&str]] = &[
        &["Services", "boogiemix", "python", ".venv"],
        &["resources", "Services", "boogiemix", "python", ".venv"],
    ];

    // The managed environment from in-app setup (ProgramData) comes first.
    let mut candidates: Vec<PythonInvocation> = crate::boogiemix_setup::installed_managed_python()
        .into_iter()
        .map(|path| PythonInvocation {
            display_name: path.display().to_string(),
            command: path,
            base_args: Vec::new(),
        })
        .collect();
    for root in candidate_roots() {
        for base in base_rels {
            let venv_root: PathBuf = base.iter().fold(root.clone(), |p, s| p.join(s));
            let path = venv_python.iter().fold(venv_root, |p, s| p.join(s));
            if path.is_file() {
                candidates.push(PythonInvocation {
                    display_name: path.display().to_string(),
                    command: path,
                    base_args: Vec::new(),
                });
            }
        }
    }
    candidates
}

fn worker_script_path() -> Option<PathBuf> {
    let rels: &[&[&str]] = &[
        &[
            "Services",
            "boogiemix",
            "python",
            "boogiemix_demucs_worker.py",
        ],
        &[
            "resources",
            "Services",
            "boogiemix",
            "python",
            "boogiemix_demucs_worker.py",
        ],
    ];
    for root in candidate_roots() {
        for rel in rels {
            let path = rel.iter().fold(root.clone(), |p, s| p.join(s));
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// `demucs_host.py` beside the worker script (an install from before 0.9.228 has no host and keeps one Demucs
/// process per separation).
fn host_script_path() -> Option<PathBuf> {
    worker_script_path()
        .map(|worker| worker.with_file_name("demucs_host.py"))
        .filter(|path| path.is_file())
}

pub(crate) fn model_cache_path() -> PathBuf {
    // Prefer ProgramData (writable by service accounts) over the install dir.
    #[cfg(windows)]
    {
        if let Ok(pd) = std::env::var("PROGRAMDATA") {
            let p = PathBuf::from(pd).join("BoogieBox").join("model-cache");
            return p;
        }
    }
    // Linux / fallback: ~/.cache/boogiebox/model-cache
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home)
            .join(".cache")
            .join("boogiebox")
            .join("model-cache");
    }
    std::env::temp_dir().join("boogiebox-model-cache")
}

pub(crate) fn candidate_roots() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(parent) = current_exe.parent() {
            dirs.push(parent.to_path_buf());
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd);
    }
    // Dev runs only: an installed server must not find the repo's Python environment on the machine that built it.
    if let Some(source_root) = crate::server_config::source_tree_root() {
        dirs.push(source_root.canonicalize().unwrap_or(source_root));
    }
    dirs
}

async fn python_min_version(invocation: &PythonInvocation) -> bool {
    python_bool(
        invocation,
        "import sys; print('true' if sys.version_info >= (3, 10) else 'false')",
    )
    .await
}

async fn python_bool(invocation: &PythonInvocation, script: &str) -> bool {
    let mut args = invocation.base_args.clone();
    args.push("-c".to_string());
    args.push(script.to_string());
    command_output(&invocation.command, args, Duration::from_secs(10))
        .await
        .map(|stdout| stdout.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

async fn command_success<I, S>(command: PathBuf, args: I, duration: Duration) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    command_output(&command, args, duration).await.is_ok()
}

async fn command_output<I, S>(command: &Path, args: I, duration: Duration) -> Result<String, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let mut cmd = Command::new(command);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let output = timeout(duration, cmd.output())
        .await
        .map_err(|_| "process_timeout".to_string())?
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(stderr.chars().take(500).collect())
    }
}

/// Settings shows 15 minutes when `boogiemixDeepAnalysisMaxDurationMins` was never saved, so an unset (or
/// unreadable) value means 15 here too; it used to mean "no limit", which queued hour-long DJ mixes.
const DEFAULT_MAX_DURATION_MINS: f64 = 15.0;

pub(crate) fn max_duration_secs_from_setting(raw: Option<&str>) -> Option<f64> {
    let mins = raw
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|mins| *mins > 0.0)
        .unwrap_or(DEFAULT_MAX_DURATION_MINS);
    Some(mins * 60.0)
}

fn parse_bool(raw: Option<&str>, default_value: bool) -> bool {
    match raw.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if v == "true" => true,
        Some(v) if v == "false" => false,
        _ => default_value,
    }
}

fn normalize_background_mode(raw: Option<&str>) -> String {
    match raw {
        Some(v @ ("playlists_only" | "favorites_and_playlists" | "all_music")) => v.to_string(),
        _ => "off".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beat_grid_warnings_come_once_an_hour_with_a_count() {
        let mut gate = WarnGate::default();
        let start = Instant::now();
        let hour = Duration::from_secs(3600);
        assert_eq!(gate.hit(start, hour), Some(1));
        assert_eq!(gate.hit(start + Duration::from_secs(60), hour), None);
        assert_eq!(gate.hit(start + Duration::from_secs(120), hour), None);
        assert_eq!(gate.hit(start + hour, hour), Some(3));
        assert_eq!(gate.hit(start + hour, hour), None);
    }

    #[test]
    fn only_real_beat_grid_problems_are_warned_about() {
        for status in ["ffmpeg_missing", "madmom_missing", "timeout", "failed"] {
            assert_eq!(
                beat_grid_problem(status).map(|(kind, _)| kind),
                Some(status)
            );
        }
        for status in ["ok", "no_beats", "off", ""] {
            assert_eq!(beat_grid_problem(status), None);
        }
    }

    #[test]
    fn settings_shows_a_missing_tool_at_once_and_failures_after_three_in_a_row() {
        let after = |statuses: &[Option<&str>]| {
            statuses
                .iter()
                .fold(None, |streak, status| next_streak(streak, *status))
        };
        let warning = |problem, tracks| Some(BeatGridWarning { problem, tracks });

        assert_eq!(
            streak_warning(after(&[Some("ffmpeg_missing")])),
            warning("ffmpeg_missing", 1)
        );
        assert_eq!(
            streak_warning(after(&[
                Some("madmom_missing"),
                None,
                Some("madmom_missing")
            ])),
            warning("madmom_missing", 2)
        );
        assert_eq!(
            streak_warning(after(&[Some("failed"), Some("failed")])),
            None
        );
        assert_eq!(
            streak_warning(after(&[Some("failed"); 3])),
            warning("failed", 3)
        );
        assert_eq!(
            streak_warning(after(&[Some("timeout"), Some("failed"), Some("failed")])),
            None
        );
        for done in ["ok", "no_beats", "off"] {
            assert_eq!(after(&[Some("ffmpeg_missing"), Some(done)]), None, "{done}");
        }
    }

    #[test]
    fn json_field_preserves_object_payloads() {
        let value = serde_json::json!({"stem_feature_json":{"a":1}});
        assert_eq!(json_field(&value, "stem_feature_json", "{}"), "{\"a\":1}");
    }

    #[test]
    fn max_duration_defaults_to_the_15_minutes_settings_shows() {
        assert_eq!(max_duration_secs_from_setting(None), Some(900.0));
        assert_eq!(max_duration_secs_from_setting(Some("")), Some(900.0));
        assert_eq!(max_duration_secs_from_setting(Some("junk")), Some(900.0));
        assert_eq!(max_duration_secs_from_setting(Some("0")), Some(900.0));
        assert_eq!(max_duration_secs_from_setting(Some(" 90 ")), Some(5400.0));
    }

    #[test]
    fn demucs_error_tail_reads_object_and_string_hints() {
        let obj = serde_json::json!({"transition_hints_json":{"demucsError":"Traceback\nAssertionError"}});
        assert_eq!(demucs_error_tail(&obj, 200), "Traceback\nAssertionError");
        let s = serde_json::json!({"transition_hints_json":"{\"demucsError\":\"boom\"}"});
        assert_eq!(demucs_error_tail(&s, 200), "boom");
        let none = serde_json::json!({"transition_hints_json":{"demucsError":null}});
        assert_eq!(demucs_error_tail(&none, 200), "demucs did not run");
    }

    #[test]
    fn demucs_error_tail_keeps_tail_on_char_boundary() {
        let v = serde_json::json!({"transition_hints_json":{"demucsError":"ééééxyz"}});
        assert_eq!(demucs_error_tail(&v, 4), "éxyz");
    }

    #[test]
    fn parse_bool_keeps_defaults_for_invalid_values() {
        assert!(parse_bool(Some("true"), false));
        assert!(!parse_bool(Some("FALSE"), true));
        assert!(parse_bool(Some("bogus"), true));
    }

    fn deep_settings_fixture() -> DeepSettings {
        DeepSettings {
            enabled: true,
            max_concurrent: 1,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            prefer_gpu: false,
            use_madmom: false,
            cleanup_temp: true,
            temp_dir: std::env::temp_dir(),
            background_mode: "all_music".to_string(),
            pause_background: false,
            max_duration_secs: None,
            debug_logging: false,
            preferred_model: MODEL_HEAVY.to_string(),
        }
    }

    #[tokio::test]
    async fn should_discover_background_batch_respects_pause_and_mode_and_priority_gate() {
        let _gate_guard = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;

        assert!(should_discover_background_batch(&deep_settings_fixture()));

        let paused = DeepSettings {
            pause_background: true,
            ..deep_settings_fixture()
        };
        assert!(!should_discover_background_batch(&paused));

        let off = DeepSettings {
            background_mode: "off".to_string(),
            ..deep_settings_fixture()
        };
        assert!(!should_discover_background_batch(&off));

        let _priority_guard = crate::mix_priority_gate::PriorityAnalysisGuard::acquire();
        assert!(
            !should_discover_background_batch(&deep_settings_fixture()),
            "a mix build holding the priority gate must suppress new background discovery"
        );
        drop(_priority_guard);
        assert!(should_discover_background_batch(&deep_settings_fixture()));
    }

    #[test]
    fn background_mode_defaults_to_off() {
        assert_eq!(normalize_background_mode(None), "off");
        assert_eq!(normalize_background_mode(Some("bogus")), "off");
        assert_eq!(
            normalize_background_mode(Some("favorites_and_playlists")),
            "favorites_and_playlists"
        );
    }

    #[test]
    fn worker_script_resolution_checks_source_layout() {
        let roots = candidate_roots();
        assert!(!roots.is_empty());
    }

    fn running_job() -> RunningJob {
        RunningJob {
            priority: 0,
            cancel: CancellationToken::new(),
        }
    }

    #[test]
    fn running_snapshot_reports_count_and_max_priority() {
        let running: RunningJobs = Arc::new(Mutex::new(HashMap::new()));
        assert_eq!(running_snapshot(&running), (0, i64::MIN));

        running.lock().unwrap().insert(
            "job-1".to_string(),
            RunningJob {
                priority: 5,
                ..running_job()
            },
        );
        running.lock().unwrap().insert(
            "job-2".to_string(),
            RunningJob {
                priority: 9,
                ..running_job()
            },
        );
        assert_eq!(running_snapshot(&running), (2, 9));
    }

    #[test]
    fn preempt_below_cancels_only_lower_priority_jobs() {
        let running: RunningJobs = Arc::new(Mutex::new(HashMap::new()));
        let low = running_job();
        let high = running_job();
        running.lock().unwrap().insert(
            "low".to_string(),
            RunningJob {
                priority: 1,
                cancel: low.cancel.clone(),
            },
        );
        running.lock().unwrap().insert(
            "high".to_string(),
            RunningJob {
                priority: 10,
                cancel: high.cancel.clone(),
            },
        );

        preempt_below(&running, 5);

        assert!(
            low.cancel.is_cancelled(),
            "priority 1 job should be preempted for a priority-5 request"
        );
        assert!(
            !high.cancel.is_cancelled(),
            "priority 10 job should keep running"
        );
    }

    #[test]
    fn load_settings_uses_seeded_defaults_and_respects_overrides() {
        use boogiebox_db::init_db;
        use std::time::SystemTime;

        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("deep-analysis-test-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let initialized = init_db(&dir).unwrap();
        let conn = initialized.connection;

        let state = PostScanState {
            db: Arc::new(std::sync::Mutex::new(conn)),
            http_client: reqwest::Client::default(),
            db_folder: Some(dir),
            cancel: CancellationToken::new(),
        };

        // `seed_default_settings` (boogiebox-db/lib.rs) seeds
        // boogiemixDeepAnalysisEnabled=true and the model to mdx_extra_q on every
        // fresh DB.
        let settings = load_settings(&state).expect("load settings on fresh db");
        assert!(settings.enabled);
        assert_eq!(settings.max_concurrent, 1);
        assert_eq!(settings.preferred_model, MODEL_HEAVY);
        assert_eq!(settings.background_mode, "off");

        {
            let conn = state.db.lock().unwrap();
            boogiebox_db::upsert_setting(&conn, "boogiemixDeepAnalysisMaxConcurrent", "3").unwrap();
            boogiebox_db::upsert_setting(&conn, "boogiemixDeepAnalysisModel", "htdemucs").unwrap();
            boogiebox_db::upsert_setting(&conn, "boogiemixDeepAnalysisBackgroundMode", "all_music")
                .unwrap();
        }
        let updated = load_settings(&state).expect("load settings after override");
        assert_eq!(updated.max_concurrent, 3);
        assert_eq!(updated.preferred_model, MODEL_LIGHT);
        assert_eq!(updated.background_mode, "all_music");
    }
    /// Two real deep analyses through the worker, the Demucs host and the relay, on the BoogieMix Python:
    /// `BOOGIEMIX_REAL_TRACK=<audio file> cargo test -p boogiebox-server real_worker_with_a_demucs_host -- --ignored
    /// --nocapture`. Needs a GPU. The second analysis reuses the host the first one started.
    #[tokio::test]
    #[ignore = "needs the BoogieMix Python, a GPU and BOOGIEMIX_REAL_TRACK"]
    async fn real_worker_with_a_demucs_host() {
        let track = std::env::var("BOOGIEMIX_REAL_TRACK").expect("BOOGIEMIX_REAL_TRACK");
        let python = detect_python_with_debug(false)
            .await
            .expect("BoogieMix Python");
        let temp_dir = std::env::temp_dir().join("boogiemix-demucs-harness");
        std::fs::create_dir_all(&temp_dir).unwrap();
        for run in 1..=2 {
            let payload = serde_json::json!({
                "track_id": format!("harness-{run}"),
                "file_path": track,
                "demucs_model": MODEL_HEAVY,
                "use_gpu": true,
                "use_madmom": true,
                "cleanup_temp": true,
                "temp_root": temp_dir,
                "demucs_via_host": true,
                "max_concurrent": 1,
            });
            let host = HostContext {
                python: python.clone(),
                rules: crate::demucs_host::RequestRules {
                    job_file: track.clone(),
                    temp_dir: temp_dir.clone(),
                    model: MODEL_HEAVY.into(),
                    device: "cuda".into(),
                },
            };
            let start = Instant::now();
            let output = run_python_worker_with_debug(
                &python,
                &payload,
                30 * 60_000,
                false,
                "harness",
                &CancellationToken::new(),
                Some(host),
            )
            .await
            .expect("worker output");
            println!(
                "run {run}: {:.1} s, used_demucs={} beat_grid={} key={}",
                start.elapsed().as_secs_f64(),
                output["used_demucs"],
                output["beat_grid_status"],
                output["key_neural"]["camelot"],
            );
            assert_eq!(output["used_demucs"], serde_json::json!(true), "{output}");
            assert_eq!(output["beat_grid_status"], serde_json::json!("ok"));
            assert_eq!(crate::demucs_host::idle_count(), 1);
        }
        crate::demucs_host::shutdown_all();
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}
