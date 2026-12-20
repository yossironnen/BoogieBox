//! Defines Rust API routes for Boogiemix Routes server behavior.

use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
    Json, Router,
};
use boogiebox_db::{
    boogiemix::{
        cancel_mix_job, clear_deep_analysis_cache, count_playlist_deep_analysis_ready,
        delete_mix_output, enqueue_mix_job, get_deep_analysis_cache_status,
        get_deep_analysis_queue_status, get_latest_mix_job_for_playlist, get_mix_job,
        get_mix_job_logs, get_mix_output, get_mix_output_file, get_mix_timeline,
        get_mix_transitions, get_playlist_deep_analysis_progress, get_setting,
        list_all_mix_outputs, list_mix_outputs, queue_all_deep_analysis,
        queue_library_deep_analysis, queue_playlist_deep_analysis, rename_mix_output,
        DeepAnalysisCacheStatus, DeepAnalysisQueueStatus, MixJobLogRow, MixJobRow,
        MixTransitionRow,
    },
    jobs::JobError,
    music::coerce_entity_id,
    smart_playlists, upsert_setting,
};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::fs::File;
use tokio::process::Command;
use tokio::time::timeout;
use tokio_util::io::ReaderStream;

use crate::{
    auth::{AdminUser, AuthenticatedUser},
    ffmpeg::{parse_byte_range, resolve_ffmpeg},
    DbPool, ErrorResponse, OkResponse, SharedState,
};

/// Body of a BoogieMix job request.
///
/// Fields carry an explicit snake_case alias alongside the struct-wide
/// camelCase rename: the client posts `default_crossfade_sec`, so without the
/// alias the field never deserialized and every mix silently fell back to the
/// 8 s default — the playlist UI's blend-length selector (up to "45s blend")
/// had no effect on the rendered mix at all.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnqueueRequest {
    #[serde(default, alias = "playlist_id")]
    playlist_id: Option<serde_json::Value>,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    quality: Option<String>,
    /// `mp3` (default) or `flac`.
    #[serde(default, alias = "output_format")]
    format: Option<String>,
    #[serde(default, alias = "default_crossfade_sec")]
    default_crossfade_sec: Option<i64>,
    #[serde(default, alias = "order_mode")]
    order_mode: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

/// Body of `PATCH /api/boogiemix/outputs/{outputId}`.
#[derive(Debug, Deserialize)]
struct RenameOutputRequest {
    name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DeepRuntimeStatus {
    python_available: bool,
    ffmpeg_available: bool,
    demucs_callable: bool,
    torch_available: bool,
    gpu_available: bool,
    madmom_available: bool,
    enabled: bool,
    details: Vec<String>,
    missing_capabilities: Vec<String>,
    summary: String,
    python: RuntimeComponentStatus,
    ffmpeg: RuntimeComponentStatus,
    demucs: RuntimeComponentStatus,
    torch: RuntimeComponentStatus,
    gpu: RuntimeComponentStatus,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeComponentStatus {
    available: bool,
    version: Option<String>,
    detail: Option<String>,
}

#[derive(Debug, Serialize)]
struct DeepAnalysisStatusResponse {
    enabled: bool,
    runtime: DeepRuntimeStatus,
    queue: DeepAnalysisQueueStatus,
    cache: DeepAnalysisCacheStatus,
    controls: DeepAnalysisControls,
    /// Why recent tracks got no beat grid, while that lasts.
    #[serde(rename = "beatGrid")]
    beat_grid: Option<crate::deep_analysis::BeatGridWarning>,
    /// Tracks the background mode still has to analyse (`?remaining=true` only; null when the mode is off).
    #[serde(
        rename = "backgroundRemaining",
        skip_serializing_if = "Option::is_none"
    )]
    background_remaining: Option<Option<i64>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DeepAnalysisControls {
    background_mode: String,
    pause_background: bool,
}

#[derive(Debug, Default, Deserialize)]
struct DeepAnalysisStatusQuery {
    #[serde(default)]
    remaining: bool,
}

/// How long a remaining count is reused. Counting takes about 160 ms on a 59,000-track library and holds the
/// database the whole time, while Settings asks for the status every 3 s during analysis.
const REMAINING_COUNT_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// The last remaining count: (background mode, longest duration in seconds, when counted, count).
type RemainingCount = (String, Option<f64>, std::time::Instant, Option<i64>);

static REMAINING_COUNT: std::sync::Mutex<Option<RemainingCount>> = std::sync::Mutex::new(None);

/// The background mode's remaining count, counted again once [`REMAINING_COUNT_TTL`] has passed or the mode or
/// the length limit changed.
fn background_remaining(conn: &rusqlite::Connection, mode: &str) -> Result<Option<i64>, String> {
    let max_secs = crate::deep_analysis::max_duration_secs_from_setting(
        get_setting(conn, "boogiemixDeepAnalysisMaxDurationMins").as_deref(),
    );
    let mut cached = REMAINING_COUNT.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((cached_mode, cached_max, at, count)) = cached.as_ref() {
        if cached_mode == mode && *cached_max == max_secs && at.elapsed() < REMAINING_COUNT_TTL {
            return Ok(*count);
        }
    }
    let count =
        boogiebox_db::boogiemix::count_background_deep_analysis_remaining(conn, mode, max_secs)
            .map_err(|e| e.to_string())?;
    *cached = Some((mode.to_owned(), max_secs, std::time::Instant::now(), count));
    Ok(count)
}

/// Documents the Boogiemix Router public API surface.
pub fn boogiemix_router(state: SharedState) -> Router {
    Router::new()
        .route(
            "/api/playlists/{id}/boogiemix/jobs",
            post(enqueue_for_playlist_handler),
        )
        .route("/api/boogiemix/create", post(create_handler))
        .route("/api/boogiemix/jobs/{jobId}", get(get_job_handler))
        .route(
            "/api/boogiemix/jobs/{jobId}/cancel",
            post(cancel_job_handler),
        )
        .route(
            "/api/playlists/{id}/boogiemix/outputs",
            get(list_outputs_handler),
        )
        .route(
            "/api/playlists/{id}/boogiemix/latest-job",
            get(latest_job_for_playlist_handler),
        )
        .route("/api/boogiemix/outputs", get(list_all_outputs_handler))
        .route(
            "/api/boogiemix/outputs/{outputId}",
            patch(rename_output_handler).delete(delete_output_handler),
        )
        .route(
            "/api/boogiemix/outputs/{outputId}/file",
            get(download_output_handler),
        )
        .route(
            "/api/boogiemix/outputs/{outputId}/play",
            get(play_output_handler),
        )
        .route(
            "/api/boogiemix/outputs/{outputId}/timeline",
            get(get_timeline_handler),
        )
        .route(
            "/api/boogiemix/outputs/{outputId}/story-image",
            get(get_story_image_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/status",
            get(deep_analysis_status_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/playlists/{playlistId}/queue",
            post(queue_playlist_deep_analysis_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/playlists/{playlistId}/progress",
            get(playlist_deep_analysis_progress_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/libraries/{libraryId}/queue",
            post(queue_library_deep_analysis_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/all/queue",
            post(queue_all_deep_analysis_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/pause",
            post(pause_deep_analysis_background_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/resume",
            post(resume_deep_analysis_background_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/cache/clear",
            post(clear_deep_analysis_cache_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/setup",
            get(deep_setup_status_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/setup/install",
            post(deep_setup_install_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/setup/cancel",
            post(deep_setup_cancel_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/setup/remove",
            post(deep_setup_remove_handler),
        )
        .route(
            "/api/boogiemix/deep-analysis/setup/sound-model",
            post(deep_setup_sound_model_handler),
        )
        .route(
            "/api/boogiemix/sound-profiles/status",
            get(sound_profiles_status_handler),
        )
        .with_state(state)
}

fn get_db(state: &SharedState) -> Option<DbPool> {
    state.read().unwrap_or_else(|p| p.into_inner()).db.clone()
}

fn db_not_configured() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(ErrorResponse {
            error: "Database not configured".into(),
            setup_required: Some(true),
        }),
    )
        .into_response()
}

fn not_found(msg: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(ErrorResponse {
            error: msg.into(),
            setup_required: None,
        }),
    )
        .into_response()
}

fn internal_error(msg: &str) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorResponse {
            error: msg.into(),
            setup_required: None,
        }),
    )
        .into_response()
}

fn resolve_style(s: Option<&str>) -> &'static str {
    match s {
        Some("chill_blend") => "chill_blend",
        Some("long_build") => "long_build",
        Some("safe_mix") => "safe_mix",
        _ => "club_blend",
    }
}

fn resolve_quality(s: Option<&str>) -> &'static str {
    if s == Some("high_quality") {
        "high_quality"
    } else {
        "standard"
    }
}

fn resolve_order_mode(s: Option<&str>) -> &'static str {
    if s == Some("playlist") {
        "playlist"
    } else {
        "style"
    }
}

// -- Handlers ------------------------------------------------------------------

async fn enqueue_for_playlist_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(playlist_id_raw): Path<String>,
    Json(body): Json<EnqueueRequest>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let playlist_id = coerce_entity_id(&playlist_id_raw);
    let user_id = coerce_entity_id(&user.id);
    let crossfade = body.default_crossfade_sec.unwrap_or(8).clamp(4, 60);
    let style = resolve_style(body.style.as_deref());
    let quality = resolve_quality(body.quality.as_deref());
    let order_mode = resolve_order_mode(body.order_mode.as_deref());

    let result = match db.lock() {
        Ok(conn) => match enqueue_mix_job(
            &conn,
            &playlist_id,
            &user_id,
            crossfade,
            style,
            quality,
            boogiebox_db::boogiemix::mix_output_format(body.format.as_deref().unwrap_or_default()),
            order_mode,
            body.name.as_deref(),
        ) {
            Ok(job_id) => (
                StatusCode::CREATED,
                Json(serde_json::json!({ "jobId": job_id })),
            )
                .into_response(),
            Err(e) => {
                // Match the JobError variant directly rather than sniffing its Display
                // text: `EmptyFolders` (reused here for "playlist needs >= 2 tracks")
                // renders as "At least one folder is required", which never contained
                // the literal substrings this branch used to check for — so this path
                // always 500'd instead of 400ing (found via coverage testing 2026-08-21).
                let status = match e {
                    JobError::LibraryNotFound | JobError::EmptyFolders => StatusCode::BAD_REQUEST,
                    _ => StatusCode::INTERNAL_SERVER_ERROR,
                };
                (
                    status,
                    Json(ErrorResponse {
                        error: e.to_string(),
                        setup_required: None,
                    }),
                )
                    .into_response()
            }
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

async fn create_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Json(body): Json<EnqueueRequest>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let Some(playlist_id_str) = body.playlist_id.as_ref().and_then(|v| {
        v.as_str()
            .map(str::to_owned)
            .or_else(|| v.as_i64().map(|n| n.to_string()))
    }) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(ErrorResponse {
                error: "playlist_id is required".into(),
                setup_required: None,
            }),
        )
            .into_response();
    };

    let playlist_id = coerce_entity_id(&playlist_id_str);
    let user_id = coerce_entity_id(&user.id);
    let crossfade = body.default_crossfade_sec.unwrap_or(8).clamp(4, 60);
    let style = resolve_style(body.style.as_deref());
    let quality = resolve_quality(body.quality.as_deref());
    let order_mode = resolve_order_mode(body.order_mode.as_deref());

    let result = match db.lock() {
        Ok(conn) => match enqueue_mix_job(
            &conn,
            &playlist_id,
            &user_id,
            crossfade,
            style,
            quality,
            boogiebox_db::boogiemix::mix_output_format(body.format.as_deref().unwrap_or_default()),
            order_mode,
            body.name.as_deref(),
        ) {
            Ok(job_id) => (
                StatusCode::CREATED,
                Json(serde_json::json!({ "jobId": job_id })),
            )
                .into_response(),
            Err(e) => {
                // See the matching note in `enqueue_for_playlist_handler`: match the
                // JobError variant directly, not its Display text.
                let status = match e {
                    JobError::LibraryNotFound | JobError::EmptyFolders => StatusCode::BAD_REQUEST,
                    _ => StatusCode::INTERNAL_SERVER_ERROR,
                };
                (
                    status,
                    Json(ErrorResponse {
                        error: e.to_string(),
                        setup_required: None,
                    }),
                )
                    .into_response()
            }
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

/// Builds the full job response (transitions, logs, plan summary, deep-analysis
/// counts) shared by the by-id and latest-for-playlist lookups.
fn full_job_response(conn: &rusqlite::Connection, job: MixJobRow) -> Response {
    let deep_counts = job
        .playlist_id
        .as_ref()
        .and_then(|pid| count_playlist_deep_analysis_ready(conn, pid).ok())
        .unwrap_or((0, 0));
    let transitions = get_mix_transitions(conn, &job.id).unwrap_or_default();
    let logs = get_mix_job_logs(conn, &job.id).unwrap_or_default();
    let plan_summary: Option<serde_json::Value> = job
        .playlist_id
        .as_ref()
        .and_then(|pid| {
            conn.query_row(
                "SELECT normalized_plan FROM boogiemix_plans \
                 WHERE playlist_id=?1 ORDER BY id DESC LIMIT 1",
                rusqlite::params![pid],
                |r| r.get::<_, String>(0),
            )
            .ok()
        })
        .and_then(|raw| {
            let parsed: serde_json::Value = serde_json::from_str(&raw).ok()?;
            let plan = &parsed["plan"];
            Some(serde_json::json!({
                "style": plan["style"],
                "energyCurvePhases": plan.get("energyCurvePhases").unwrap_or(&plan["energy_curve_phases"]),
                "orderedTrackIds": plan.get("orderedTrackIds").unwrap_or(&plan["ordered_track_ids"]),
                "anthemTrackId": plan.get("anthemTrackId").unwrap_or(&plan["anthem_track_id"]),
            }))
        });

    (
        StatusCode::OK,
        Json(job_response(
            job,
            transitions,
            logs,
            plan_summary,
            deep_counts,
        )),
    )
        .into_response()
}

async fn get_job_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(job_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let job_id = coerce_entity_id(&job_id_raw);
    let user_id = coerce_entity_id(&user.id);

    let result = match db.lock() {
        Ok(conn) => match get_mix_job(&conn, &job_id, &user_id) {
            Ok(Some(job)) => full_job_response(&conn, job),
            Ok(None) => not_found("Job not found"),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

/// Returns the most recently created/updated BoogieMix job for a playlist, if
/// any — lets the client panel reattach to an in-progress (or just-finished)
/// job after a remount (switching playlists, or leaving and returning to the
/// page) without the client having to remember the job id itself.
async fn latest_job_for_playlist_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(playlist_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let playlist_id = coerce_entity_id(&playlist_id_raw);
    let user_id = coerce_entity_id(&user.id);

    let result = match db.lock() {
        Ok(conn) => match get_latest_mix_job_for_playlist(&conn, &playlist_id, &user_id) {
            Ok(Some(job)) => full_job_response(&conn, job),
            Ok(None) => (StatusCode::OK, Json(serde_json::json!(null))).into_response(),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

async fn cancel_job_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(job_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let job_id = coerce_entity_id(&job_id_raw);
    let user_id = coerce_entity_id(&user.id);

    let result = match db.lock() {
        Ok(conn) => match cancel_mix_job(&conn, &job_id, &user_id) {
            Ok(true) => (StatusCode::OK, Json(OkResponse { ok: true })).into_response(),
            Ok(false) => (
                StatusCode::CONFLICT,
                Json(ErrorResponse {
                    error: "Job cannot be canceled in current state".into(),
                    setup_required: None,
                }),
            )
                .into_response(),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

async fn list_outputs_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(playlist_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let playlist_id = coerce_entity_id(&playlist_id_raw);
    let user_id = coerce_entity_id(&user.id);

    let result = match db.lock() {
        Ok(conn) => {
            let exists = conn
                .query_row(
                    "SELECT 1 FROM playlists WHERE id=?1 AND user_id=?2",
                    rusqlite::params![playlist_id, user_id],
                    |_| Ok(()),
                )
                .is_ok();
            if !exists {
                not_found("Playlist not found")
            } else {
                match list_mix_outputs(&conn, &playlist_id, &user_id) {
                    Ok(rows) => (StatusCode::OK, Json(rows)).into_response(),
                    Err(e) => internal_error(&e.to_string()),
                }
            }
        }
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

async fn list_all_outputs_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let user_id = coerce_entity_id(&user.id);
    let result = match db.lock() {
        Ok(conn) => match list_all_mix_outputs(&conn, &user_id) {
            Ok(rows) => (StatusCode::OK, Json(rows)).into_response(),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

async fn rename_output_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(output_id_raw): Path<String>,
    Json(body): Json<RenameOutputRequest>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let output_id = coerce_entity_id(&output_id_raw);
    let user_id = coerce_entity_id(&user.id);
    let result = match db.lock() {
        Ok(conn) => match rename_mix_output(&conn, &output_id, &user_id, &body.name) {
            Ok(true) => (StatusCode::OK, Json(OkResponse { ok: true })).into_response(),
            Ok(false) => not_found("Output not found"),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

async fn delete_output_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(output_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let output_id = coerce_entity_id(&output_id_raw);
    let user_id = coerce_entity_id(&user.id);
    let file_path = match db.lock() {
        Ok(conn) => match delete_mix_output(&conn, &output_id, &user_id) {
            Ok(Some(path)) => path,
            Ok(None) => return not_found("Output not found"),
            Err(e) => return internal_error(&e.to_string()),
        },
        Err(_) => return internal_error("DB lock failed"),
    };
    // Best-effort file removal — a missing file on disk (already cleaned up,
    // manually removed, etc.) doesn't block the DB row from being deleted.
    let _ = tokio::fs::remove_file(&file_path).await;
    (StatusCode::OK, Json(OkResponse { ok: true })).into_response()
}

/// Looks up a mix output's file path + name for `user_id`. Shared by the
/// download and inline-play handlers so both enforce the same ownership
/// check.
///
/// Deliberately does NOT require the resolved path to sit inside the
/// *currently* configured mix-output folder: `file_path` is entirely
/// server-generated at render time (never client-supplied), so re-validating
/// it against today's setting adds no safety — it only breaks playback for
/// mixes rendered before an admin last changed "BoogieMix output folder" in
/// Settings, even though the file is untouched at the path the DB recorded.
/// Both callers already treat a genuinely missing file as 404 on open, which
/// is the actual failure mode that matters here.
// `Response` is the early-return error here (axum idiom, cold path); boxing it buys nothing.
#[allow(clippy::result_large_err)]
async fn resolve_output_for_serving(
    db: &DbPool,
    output_id_raw: &str,
    user_id_raw: &str,
) -> Result<(PathBuf, String), Response> {
    let output_id = coerce_entity_id(output_id_raw);
    let user_id = coerce_entity_id(user_id_raw);

    let row = match db.lock() {
        Ok(conn) => get_mix_output_file(&conn, &output_id, &user_id),
        Err(_) => return Err(internal_error("DB lock failed")),
    };

    let (file_path, file_name) = match row {
        Ok(Some(r)) => r,
        Ok(None) => return Err(not_found("Output not found")),
        Err(e) => return Err(internal_error(&e.to_string())),
    };

    Ok((PathBuf::from(file_path), file_name))
}

async fn download_output_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(output_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };

    let (file_path, file_name) =
        match resolve_output_for_serving(&db, &output_id_raw, &user.id).await {
            Ok(v) => v,
            Err(resp) => return resp,
        };

    let file = match File::open(&file_path).await {
        Ok(f) => f,
        Err(_) => return not_found("Output file missing on disk"),
    };

    let safe_name = sanitize_filename(&file_name);
    let size = file.metadata().await.map(|m| m.len()).ok();
    let stream = ReaderStream::new(file);
    let body = Body::from_stream(stream);

    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            crate::ffmpeg::audio_mime_type(&file_path),
        )
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{safe_name}\""),
        );
    if let Some(size) = size {
        builder = builder.header(header::CONTENT_LENGTH, size);
    }
    let resp = builder
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    track_mix_response(
        &state,
        &user,
        &output_id_raw,
        crate::activity::Source::MixFile,
        crate::activity::TransferKind::Download,
        resp,
    )
}

/// Lists a BoogieMix download or web playback on the Activity page while its body is sent.
fn track_mix_response(
    state: &SharedState,
    user: &AuthenticatedUser,
    output_id: &str,
    source: crate::activity::Source,
    kind: crate::activity::TransferKind,
    resp: Response,
) -> Response {
    crate::activity::hub_of(state).track_response(
        crate::activity::TransferMeta {
            source,
            kind,
            user_id: Some(user.id.clone()),
            username: Some(user.username.clone()),
            client: String::new(),
            item_id: format!("mx-{}", output_id.trim()),
            delivery: None,
        },
        resp,
        false,
    )
}

/// Streams a finished BoogieMix render inline (no forced download), with
/// `Range` support so the client's `<audio>` element can seek/scrub exactly
/// as it does for library tracks (`playback_routes.rs::stream_track_handler`).
async fn play_output_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(output_id_raw): Path<String>,
    req_headers: axum::http::HeaderMap,
) -> Response {
    let resp = play_output(&state, &user, &output_id_raw, req_headers).await;
    track_mix_response(
        &state,
        &user,
        &output_id_raw,
        crate::activity::Source::Web,
        crate::activity::TransferKind::Stream,
        resp,
    )
}

async fn play_output(
    state: &SharedState,
    user: &AuthenticatedUser,
    output_id_raw: &str,
    req_headers: axum::http::HeaderMap,
) -> Response {
    let Some(db) = get_db(state) else {
        return db_not_configured();
    };

    let (file_path, _file_name) =
        match resolve_output_for_serving(&db, output_id_raw, &user.id).await {
            Ok(v) => v,
            Err(resp) => return resp,
        };

    let meta = match tokio::fs::metadata(&file_path).await {
        Ok(m) => m,
        Err(_) => return not_found("Output file missing on disk"),
    };
    let file_size = meta.len();

    let range_header = req_headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    if let Some(rh) = range_header {
        return match parse_byte_range(&rh, file_size) {
            None => Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{file_size}"))
                .header(header::ACCEPT_RANGES, "bytes")
                .body(Body::empty())
                .unwrap_or_else(|_| internal_error("range build failed")),
            Some((start, end)) => {
                let mut file = match File::open(&file_path).await {
                    Ok(f) => f,
                    Err(_) => return internal_error("Failed to open output file"),
                };
                if tokio::io::AsyncSeekExt::seek(&mut file, std::io::SeekFrom::Start(start))
                    .await
                    .is_err()
                {
                    return internal_error("Failed to seek output file");
                }
                let len = end - start + 1;
                let reader = tokio::io::AsyncReadExt::take(file, len);
                Response::builder()
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(
                        header::CONTENT_RANGE,
                        format!("bytes {start}-{end}/{file_size}"),
                    )
                    .header(header::ACCEPT_RANGES, "bytes")
                    .header(header::CONTENT_LENGTH, len.to_string())
                    .header(
                        header::CONTENT_TYPE,
                        crate::ffmpeg::audio_mime_type(&file_path),
                    )
                    .body(Body::from_stream(ReaderStream::new(reader)))
                    .unwrap_or_else(|_| internal_error("range build failed"))
            }
        };
    }

    let file = match File::open(&file_path).await {
        Ok(f) => f,
        Err(_) => return not_found("Output file missing on disk"),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            crate::ffmpeg::audio_mime_type(&file_path),
        )
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, file_size.to_string())
        .body(Body::from_stream(ReaderStream::new(file)))
        .unwrap_or_else(|_| internal_error("response build failed"))
}

/// Returns the Story/Timeline breakdown for a rendered mix
/// (wip/boogiemix-story-timeline-plan.md §4.3): the ordered track list with
/// each track's real position/trim/crossfade in the finished file, falling
/// back through the tiers `get_mix_timeline` implements (full snapshot,
/// lazily reconstructed from `mix_transitions`, or `available: false`) so a
/// legacy mix degrades gracefully instead of erroring. A genuinely missing
/// or unowned output is the only case that 404s.
async fn get_timeline_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(output_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let output_id = coerce_entity_id(&output_id_raw);
    let user_id = coerce_entity_id(&user.id);

    let result = match db.lock() {
        Ok(conn) => match get_mix_timeline(&conn, &output_id, &user_id) {
            Ok(Some(timeline)) => (StatusCode::OK, Json(timeline)).into_response(),
            Ok(None) => not_found("Output not found"),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

/// Returns the shareable "story image" PNG for a rendered mix
/// (wip/boogiemix-story-timeline-plan.md §4.4.2, Phase 3), generating it on
/// first request and caching the result on disk (same SHA-1 shard
/// convention as `artwork_cache.rs`) keyed by `output_id` + a hash of
/// `(name, track_count)` so a rename or a legacy-mix reconstruction
/// invalidates the cache.
async fn get_story_image_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(output_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let output_id = coerce_entity_id(&output_id_raw);
    let user_id = coerce_entity_id(&user.id);

    let (output, tracks) = {
        let conn = match db.lock() {
            Ok(c) => c,
            Err(_) => return internal_error("DB lock failed"),
        };
        let output = match get_mix_output(&conn, &output_id, &user_id) {
            Ok(Some(o)) => o,
            Ok(None) => return not_found("Output not found"),
            Err(e) => return internal_error(&e.to_string()),
        };
        let timeline = match get_mix_timeline(&conn, &output_id, &user_id) {
            Ok(Some(t)) => t,
            Ok(None) => return not_found("Output not found"),
            Err(e) => return internal_error(&e.to_string()),
        };
        (output, timeline.tracks)
    };

    let db_folder = state
        .read()
        .expect("state lock")
        .db_folder
        .clone()
        .unwrap_or_else(|| PathBuf::from("."));
    let cache_root = db_folder.join("art").join("mix-story");
    let cache_key = format!(
        "boogiemix-story:{}:{}:{}",
        output_id,
        output.name,
        tracks.len()
    );

    let item_dir = crate::artwork_cache::cache_item_dir(&cache_root, &cache_key);
    if let Some(cached_path) = crate::artwork_cache::find_existing_cached_image(&item_dir) {
        if let Ok(bytes) = tokio::fs::read(&cached_path).await {
            return png_response(bytes);
        }
    }

    let Some(dest_path) = crate::artwork_cache::get_assigned_cache_file_path(
        &cache_root,
        &cache_key,
        "png",
        ".png",
        true,
    ) else {
        return internal_error("Failed to allocate story-image cache path");
    };

    let bytes = match tokio::task::spawn_blocking(move || {
        crate::story_image::render_story_image(&output, &tracks, &db_folder)
    })
    .await
    {
        Ok(bytes) => bytes,
        Err(_) => return internal_error("Story image render task panicked"),
    };

    let _ = tokio::fs::write(&dest_path, &bytes).await;
    png_response(bytes)
}

fn png_response(bytes: Vec<u8>) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "image/png")
        .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| internal_error("response build failed"))
}

async fn deep_analysis_status_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
    Query(query): Query<DeepAnalysisStatusQuery>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let db_status = tokio::task::spawn_blocking(move || match db.lock() {
        Ok(conn) => match get_deep_analysis_queue_status(&conn) {
            Ok(queue) => {
                let enabled = parse_bool_setting(
                    get_setting(&conn, "boogiemixDeepAnalysisEnabled").as_deref(),
                    true,
                );
                let controls = DeepAnalysisControls {
                    background_mode: normalize_background_mode(
                        get_setting(&conn, "boogiemixDeepAnalysisBackgroundMode").as_deref(),
                    ),
                    pause_background: parse_bool_setting(
                        get_setting(&conn, "boogiemixDeepAnalysisPauseBackground").as_deref(),
                        false,
                    ),
                };
                let cache = get_deep_analysis_cache_status(&conn).map_err(|e| e.to_string())?;
                let remaining = if query.remaining {
                    Some(background_remaining(&conn, &controls.background_mode)?)
                } else {
                    None
                };
                Ok((enabled, controls, queue, cache, remaining))
            }
            Err(e) => Err(e.to_string()),
        },
        Err(_) => Err("DB lock failed".to_string()),
    })
    .await;
    let (enabled, controls, queue, cache, background_remaining) = match db_status {
        Ok(Ok(status)) => status,
        Ok(Err(e)) => return internal_error(&e),
        Err(e) => return internal_error(&e.to_string()),
    };
    let runtime = cached_deep_runtime().await;
    (
        StatusCode::OK,
        Json(DeepAnalysisStatusResponse {
            enabled,
            runtime,
            queue,
            cache,
            controls,
            beat_grid: crate::deep_analysis::beat_grid_warning(),
            background_remaining,
        }),
    )
        .into_response()
}

async fn queue_playlist_deep_analysis_handler(
    State(state): State<SharedState>,
    AdminUser(_user): AdminUser,
    Path(playlist_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let playlist_id = coerce_entity_id(&playlist_id_raw);
    let result = match db.lock() {
        Ok(conn) => {
            // A smart playlist queues the tracks it picks now; `membershipRevision` names that selection.
            let revision = match smart_playlists::refresh_for_owner(&conn, &playlist_id) {
                Ok(revision) => revision,
                Err(e) => return internal_error(&e.to_string()),
            };
            match queue_playlist_deep_analysis(&conn, &playlist_id, true) {
                Ok(queued) => {
                    let mut body = serde_json::json!({ "queued": queued });
                    if let Some(revision) = revision {
                        body["membershipRevision"] = revision.into();
                    }
                    (StatusCode::OK, Json(body)).into_response()
                }
                Err(e) => internal_error(&e.to_string()),
            }
        }
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

/// Collection-wide sibling of `queue_library_deep_analysis_handler`. `force`
/// works the same way — without it this only picks up tracks missing or
/// stale analysis (equivalent to a manual nudge of the `all_music` background
/// sweep), and with it every track in the collection is re-queued regardless
/// of existing analysis. The UI only ever calls this with `force=true`; the
/// non-force shape is kept for symmetry with the library route and so it has
/// a sane default if called directly.
async fn queue_all_deep_analysis_handler(
    State(state): State<SharedState>,
    AdminUser(_user): AdminUser,
    Query(query): Query<DeepAnalysisQueueQuery>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let result = match db.lock() {
        Ok(conn) => match queue_all_deep_analysis(&conn, query.force) {
            Ok(queued) => (
                StatusCode::OK,
                Json(serde_json::json!({ "queued": queued })),
            )
                .into_response(),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

async fn playlist_deep_analysis_progress_handler(
    State(state): State<SharedState>,
    AdminUser(_user): AdminUser,
    Path(playlist_id_raw): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let playlist_id = coerce_entity_id(&playlist_id_raw);
    let result = match db.lock() {
        // Progress counts the smart playlist's stored tracks without refreshing them, so the total only moves
        // when the playlist itself refreshes; `membershipRevision` then changes too.
        Ok(conn) => match get_playlist_deep_analysis_progress(&conn, &playlist_id) {
            Ok(progress) => {
                let mut body = serde_json::to_value(progress).unwrap_or_default();
                match smart_playlists::membership_revision(&conn, &playlist_id) {
                    Ok(Some(revision)) => body["membershipRevision"] = revision.into(),
                    Ok(None) => {}
                    Err(e) => return internal_error(&e.to_string()),
                }
                (StatusCode::OK, Json(body)).into_response()
            }
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

/// Query string for the library deep-analysis queue: `?force=true` re-analyses
/// tracks that already hold a current analysis.
///
/// Forcing is opt-in because a whole-library re-analysis is hours of GPU work,
/// and because the default (queue what is missing) is what the Settings button
/// is for. Before this flag existed the handler asked to force unconditionally,
/// but the track query filtered analysed tracks out first, so the request
/// reached an empty list and queued nothing at all on a fully analysed library.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeepAnalysisQueueQuery {
    #[serde(default)]
    force: bool,
}

async fn queue_library_deep_analysis_handler(
    State(state): State<SharedState>,
    AdminUser(_user): AdminUser,
    Path(library_id_raw): Path<String>,
    Query(query): Query<DeepAnalysisQueueQuery>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let library_id = coerce_entity_id(&library_id_raw);
    let result = match db.lock() {
        Ok(conn) => match queue_library_deep_analysis(&conn, &library_id, query.force) {
            Ok(queued) => (
                StatusCode::OK,
                Json(serde_json::json!({ "queued": queued })),
            )
                .into_response(),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

// ── In-app deep-analysis setup (Windows) ───────────────────────────────────────

async fn deep_setup_status_handler(AdminUser(_user): AdminUser) -> Response {
    let snapshot = crate::boogiemix_setup::snapshot(crate::boogiemix_setup::hub()).await;
    (StatusCode::OK, Json(snapshot)).into_response()
}

/// Whether deep-analysis jobs are running now (setup and remove wait for them).
async fn deep_jobs_running(state: &SharedState) -> Result<bool, Box<Response>> {
    let Some(db) = get_db(state) else {
        return Err(Box::new(db_not_configured()));
    };
    let result = tokio::task::spawn_blocking(move || match db.lock() {
        Ok(conn) => get_deep_analysis_queue_status(&conn)
            .map(|q| q.running > 0)
            .map_err(|e| e.to_string()),
        Err(_) => Err("DB lock failed".to_string()),
    })
    .await;
    match result {
        Ok(Ok(running)) => Ok(running),
        Ok(Err(e)) => Err(Box::new(internal_error(&e))),
        Err(e) => Err(Box::new(internal_error(&e.to_string()))),
    }
}

fn setup_conflict(key: &str) -> Response {
    (
        StatusCode::CONFLICT,
        Json(ErrorResponse {
            error: key.to_string(),
            setup_required: None,
        }),
    )
        .into_response()
}

async fn setup_result(result: Result<(), &'static str>) -> Response {
    match result {
        Ok(()) => {
            let snapshot = crate::boogiemix_setup::snapshot(crate::boogiemix_setup::hub()).await;
            (StatusCode::OK, Json(snapshot)).into_response()
        }
        Err(crate::boogiemix_setup::errors::REMOVE_FAILED) => {
            internal_error(crate::boogiemix_setup::errors::REMOVE_FAILED)
        }
        Err(key) => setup_conflict(key),
    }
}

async fn deep_setup_install_handler(
    State(state): State<SharedState>,
    AdminUser(_user): AdminUser,
) -> Response {
    if !crate::boogiemix_setup::supported() {
        return setup_conflict(crate::boogiemix_setup::errors::NOT_SUPPORTED);
    }
    let jobs_running = match deep_jobs_running(&state).await {
        Ok(running) => running,
        Err(response) => return *response,
    };
    setup_result(crate::boogiemix_setup::install(crate::boogiemix_setup::hub(), jobs_running).await)
        .await
}

async fn deep_setup_cancel_handler(AdminUser(_user): AdminUser) -> Response {
    setup_result(crate::boogiemix_setup::hub().cancel()).await
}

/// Deep Analysis 2.0 sound profiles: how many tracks have one and what the lane is doing.
async fn sound_profiles_status_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    match crate::sound_profiles::status(&db).await {
        Ok(status) => (StatusCode::OK, Json(status)).into_response(),
        Err(e) => internal_error(&e),
    }
}

/// Downloads the Deep Analysis 2.0 sound model on its own (Windows and Linux).
async fn deep_setup_sound_model_handler(AdminUser(_user): AdminUser) -> Response {
    setup_result(crate::boogiemix_setup::install_sound_model(crate::boogiemix_setup::hub()).await)
        .await
}

async fn deep_setup_remove_handler(
    State(state): State<SharedState>,
    AdminUser(_user): AdminUser,
) -> Response {
    if !crate::boogiemix_setup::supported() {
        return setup_conflict(crate::boogiemix_setup::errors::NOT_SUPPORTED);
    }
    let jobs_running = match deep_jobs_running(&state).await {
        Ok(running) => running,
        Err(response) => return *response,
    };
    setup_result(crate::boogiemix_setup::remove(crate::boogiemix_setup::hub(), jobs_running).await)
        .await
}

async fn pause_deep_analysis_background_handler(
    State(state): State<SharedState>,
    AdminUser(_user): AdminUser,
) -> Response {
    update_deep_analysis_pause(state, true)
}

async fn resume_deep_analysis_background_handler(
    State(state): State<SharedState>,
    AdminUser(_user): AdminUser,
) -> Response {
    update_deep_analysis_pause(state, false)
}

fn update_deep_analysis_pause(state: SharedState, paused: bool) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let result = match db.lock() {
        Ok(conn) => match upsert_setting(
            &conn,
            "boogiemixDeepAnalysisPauseBackground",
            if paused { "true" } else { "false" },
        ) {
            Ok(()) => (StatusCode::OK, Json(OkResponse { ok: true })).into_response(),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

async fn clear_deep_analysis_cache_handler(
    State(state): State<SharedState>,
    AdminUser(_user): AdminUser,
) -> Response {
    let Some(db) = get_db(&state) else {
        return db_not_configured();
    };
    let result = match db.lock() {
        Ok(conn) => match clear_deep_analysis_cache(&conn) {
            Ok((deleted_cache_rows, deleted_job_rows)) => (
                StatusCode::OK,
                Json(serde_json::json!({
                    "ok": true,
                    "deletedCacheRows": deleted_cache_rows,
                    "deletedJobRows": deleted_job_rows,
                })),
            )
                .into_response(),
            Err(e) => internal_error(&e.to_string()),
        },
        Err(_) => internal_error("DB lock failed"),
    };
    result
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '"' | '\'' | '\\' | '/' | '\0' | '\r' | '\n' => '_',
            c => c,
        })
        .collect()
}

fn job_response(
    job: MixJobRow,
    transitions: Vec<MixTransitionRow>,
    logs: Vec<MixJobLogRow>,
    plan_summary: Option<serde_json::Value>,
    deep_counts: (i64, i64),
) -> serde_json::Value {
    let missing_reason = deep_analysis_missing_reason(&job, deep_counts);
    let mut value = serde_json::to_value(job).unwrap_or_else(|_| serde_json::json!({}));
    if let serde_json::Value::Object(ref mut map) = value {
        map.insert(
            "transitions".to_string(),
            serde_json::to_value(transitions).unwrap_or_else(|_| serde_json::json!([])),
        );
        map.insert(
            "logs".to_string(),
            serde_json::to_value(logs).unwrap_or_else(|_| serde_json::json!([])),
        );
        map.insert(
            "plan_summary".to_string(),
            plan_summary.unwrap_or(serde_json::Value::Null),
        );
        map.insert(
            "deep_analysis_ready_count".to_string(),
            serde_json::json!(deep_counts.0),
        );
        map.insert(
            "deep_analysis_total_count".to_string(),
            serde_json::json!(deep_counts.1),
        );
        map.insert(
            "deep_analysis_missing_reason".to_string(),
            missing_reason
                .map(serde_json::Value::String)
                .unwrap_or(serde_json::Value::Null),
        );
    }
    value
}

fn deep_analysis_missing_reason(job: &MixJobRow, deep_counts: (i64, i64)) -> Option<String> {
    if job.mix_quality != "high_quality" || job.used_deep_analysis {
        return None;
    }
    match job.deep_analysis_status.as_deref() {
        Some("disabled") => Some("Deep analysis is disabled.".to_string()),
        Some("unavailable") => Some(
            "Deep analysis dependencies are unavailable; standard analysis was used.".to_string(),
        ),
        Some("timeout") => Some(
            "Deep analysis did not finish before planning; standard analysis was used.".to_string(),
        ),
        Some("partial") => Some(format!(
            "Deep analysis was partially ready ({}/{} tracks); standard analysis filled the gaps.",
            deep_counts.0, deep_counts.1
        )),
        Some("fallback_standard") | None => {
            if deep_counts.0 == 0 {
                Some(
                    "Deep analysis was not ready for this playlist; standard analysis was used."
                        .to_string(),
                )
            } else {
                Some(format!(
                    "Deep analysis was partially ready ({}/{} tracks); standard analysis filled the gaps.",
                    deep_counts.0, deep_counts.1
                ))
            }
        }
        Some(other) => Some(format!("Deep analysis status: {other}.")),
    }
}

fn parse_bool_setting(raw: Option<&str>, default_value: bool) -> bool {
    match raw.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if v == "true" => true,
        Some(v) if v == "false" => false,
        _ => default_value,
    }
}

const DEEP_RUNTIME_TTL: Duration = Duration::from_secs(5 * 60);

static DEEP_RUNTIME_CACHE: tokio::sync::Mutex<Option<(Instant, DeepRuntimeStatus)>> =
    tokio::sync::Mutex::const_new(None);

/// Probing spawns several Python interpreters (torch/CUDA imports take seconds,
/// much longer on a cold disk), so every client's status poll shares one
/// result and concurrent callers wait on a single probe.
async fn cached_deep_runtime() -> DeepRuntimeStatus {
    let mut cache = DEEP_RUNTIME_CACHE.lock().await;
    if let Some((checked_at, status)) = cache.as_ref() {
        if checked_at.elapsed() < DEEP_RUNTIME_TTL {
            return status.clone();
        }
    }
    let status = detect_deep_runtime().await;
    *cache = Some((Instant::now(), status.clone()));
    status
}

/// Drops the cached probe so the next status call sees a just-installed or removed environment.
pub(crate) async fn invalidate_deep_runtime_cache() {
    *DEEP_RUNTIME_CACHE.lock().await = None;
}

async fn detect_deep_runtime() -> DeepRuntimeStatus {
    let mut details = Vec::new();
    let mut missing_capabilities = Vec::new();
    let python = detect_python().await;
    let python_available = python.is_some();
    let python_version = if let Some(invocation) = python.as_ref() {
        python_string(
            invocation,
            "import sys; print(f'{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}')",
        )
        .await
    } else {
        None
    };
    let python_detail = match python.as_ref() {
        Some(invocation) => Some(format!("Using {}", invocation.display_name)),
        None => {
            missing_capabilities.push("python".to_string());
            Some("Python 3.10+ was not found.".to_string())
        }
    };
    details.push(if python_available {
        "python:ok".to_string()
    } else {
        "python:missing".to_string()
    });

    let ffmpeg_available =
        command_success(resolve_ffmpeg(), ["-version"], Duration::from_secs(5)).await;
    if !ffmpeg_available {
        missing_capabilities.push("ffmpeg".to_string());
    }
    details.push(
        if ffmpeg_available {
            "ffmpeg:ok"
        } else {
            "ffmpeg:missing"
        }
        .to_string(),
    );

    let mut demucs_callable = false;
    let mut torch_available = false;
    let mut gpu_available = false;
    let mut madmom_available = false;
    let mut demucs_version = None;
    let mut torch_version = None;
    if let Some(invocation) = python.as_ref() {
        // Query a real version string rather than importlib.util.find_spec():
        // find_spec only confirms the package's files are on disk, not that
        // `import` actually succeeds — a package present but broken (e.g. a
        // syntax/runtime error, an ABI-incompatible compiled extension, or an
        // incompatible Python/numpy version) still reports find_spec() truthy
        // while every real import fails. python_string() returns None when
        // the subprocess raises, so a successful version fetch is proof the
        // import genuinely works.
        demucs_version = python_string(
            invocation,
            "import demucs; print(getattr(demucs, '__version__', 'installed'))",
        )
        .await;
        demucs_callable = demucs_version.is_some();
        if !demucs_callable {
            missing_capabilities.push("demucs".to_string());
        }
        details.push(
            if demucs_callable {
                "demucs:ok"
            } else {
                "demucs:missing"
            }
            .to_string(),
        );

        torch_version = python_string(
            invocation,
            "import torch; print(getattr(torch, '__version__', 'installed'))",
        )
        .await;
        torch_available = torch_version.is_some();
        if !torch_available {
            missing_capabilities.push("torch".to_string());
        }
        details.push(
            if torch_available {
                "torch:ok"
            } else {
                "torch:missing"
            }
            .to_string(),
        );

        if torch_available {
            gpu_available = python_bool(
                invocation,
                "import torch; print('true' if torch.cuda.is_available() else 'false')",
            )
            .await;
        }
        details.push(if gpu_available { "gpu:cuda" } else { "gpu:cpu" }.to_string());

        // madmom 0.16.1 needs the same collections/numpy compatibility shims
        // boogiemix_demucs_worker.py applies before importing it, so this
        // check reflects whether the worker's actual import will succeed.
        madmom_available = python_bool(
            invocation,
            "import collections, collections.abc\n\
             if not hasattr(collections, 'MutableSequence'):\n\
             \x20   collections.MutableSequence = collections.abc.MutableSequence\n\
             import numpy as _np\n\
             if not hasattr(_np, 'float'):\n\
             \x20   _np.float = float\n\
             if not hasattr(_np, 'int'):\n\
             \x20   _np.int = int\n\
             if not hasattr(_np, 'bool'):\n\
             \x20   _np.bool = bool\n\
             import madmom\n\
             print('true')",
        )
        .await;
        details.push(
            if madmom_available {
                "madmom:ok"
            } else {
                "madmom:missing"
            }
            .to_string(),
        );
    }
    let enabled = python_available && ffmpeg_available && demucs_callable && torch_available;
    let summary = runtime_summary(enabled, &missing_capabilities, gpu_available);

    DeepRuntimeStatus {
        python_available,
        ffmpeg_available,
        demucs_callable,
        torch_available,
        gpu_available,
        madmom_available,
        enabled,
        details,
        missing_capabilities,
        summary,
        python: RuntimeComponentStatus {
            available: python_available,
            version: python_version,
            detail: python_detail,
        },
        ffmpeg: RuntimeComponentStatus {
            available: ffmpeg_available,
            version: None,
            detail: if ffmpeg_available {
                Some("FFmpeg command is available.".to_string())
            } else {
                Some("FFmpeg command is unavailable.".to_string())
            },
        },
        demucs: RuntimeComponentStatus {
            available: demucs_callable,
            version: demucs_version,
            detail: if demucs_callable {
                Some("Demucs can be imported by the selected Python runtime.".to_string())
            } else {
                Some("Demucs is missing from the selected Python runtime.".to_string())
            },
        },
        torch: RuntimeComponentStatus {
            available: torch_available,
            version: torch_version,
            detail: if torch_available {
                Some("Torch can be imported by the selected Python runtime.".to_string())
            } else {
                Some("Torch is missing from the selected Python runtime.".to_string())
            },
        },
        gpu: RuntimeComponentStatus {
            available: gpu_available,
            version: None,
            detail: if gpu_available {
                Some("CUDA is available to Torch.".to_string())
            } else {
                Some("CUDA is unavailable; CPU deep analysis can still run.".to_string())
            },
        },
    }
}

fn normalize_background_mode(raw: Option<&str>) -> String {
    match raw.unwrap_or("off") {
        "playlists_only" | "favorites_and_playlists" | "all_music" => raw.unwrap().to_string(),
        _ => "off".to_string(),
    }
}

fn runtime_summary(enabled: bool, missing: &[String], gpu_available: bool) -> String {
    if enabled {
        if gpu_available {
            "Ready with GPU acceleration.".to_string()
        } else {
            "Ready using CPU analysis.".to_string()
        }
    } else if missing.is_empty() {
        "Deep analysis runtime is unavailable.".to_string()
    } else {
        format!("Missing: {}.", missing.join(", "))
    }
}

#[derive(Debug, Clone)]
struct PythonInvocation {
    command: PathBuf,
    base_args: Vec<String>,
    display_name: String,
}

async fn detect_python() -> Option<PythonInvocation> {
    let mut candidates = python_candidates();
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
        if python_min_version(&candidate).await {
            return Some(candidate);
        }
    }
    None
}

fn python_candidates() -> Vec<PythonInvocation> {
    // Check both the dev layout (repo-root/Services/...) and the installed layout
    // (exe-dir/resources/Services/...) for the managed venv Python.
    // Windows venv: .venv/Scripts/python.exe  Linux venv: .venv/bin/python
    #[cfg(windows)]
    let venv_python: &[&str] = &["Scripts", "python.exe"];
    #[cfg(not(windows))]
    let venv_python: &[&str] = &["bin", "python"];

    let base_rels: &[&[&str]] = &[
        &["Services", "boogiemix", "python", ".venv"],
        &["resources", "Services", "boogiemix", "python", ".venv"],
    ];
    let mut dirs = Vec::new();
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(parent) = current_exe.parent() {
            dirs.push(parent.to_path_buf());
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd);
    }
    // Dev runs only: an installed server must not find the repo's venv on the machine that built it.
    if let Some(source_root) = crate::server_config::source_tree_root() {
        dirs.push(source_root);
    }

    // The managed environment from in-app setup (ProgramData) comes first.
    let mut candidates: Vec<PythonInvocation> = crate::boogiemix_setup::installed_managed_python()
        .into_iter()
        .map(|path| PythonInvocation {
            display_name: path.display().to_string(),
            command: path,
            base_args: Vec::new(),
        })
        .collect();
    for dir in dirs {
        for base in base_rels {
            let venv_root = base.iter().fold(dir.clone(), |p, s| p.join(s));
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

async fn python_min_version(invocation: &PythonInvocation) -> bool {
    let script = "import sys; print('true' if sys.version_info >= (3, 10) else 'false')";
    python_bool(invocation, script).await
}

async fn python_bool(invocation: &PythonInvocation, script: &str) -> bool {
    let mut args = invocation.base_args.clone();
    args.push("-c".to_string());
    args.push(script.to_string());
    let output = command_output(&invocation.command, args, Duration::from_secs(10)).await;
    output
        .map(|stdout| stdout.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

async fn python_string(invocation: &PythonInvocation, script: &str) -> Option<String> {
    let mut args = invocation.base_args.clone();
    args.push("-c".to_string());
    args.push(script.to_string());
    command_output(&invocation.command, args, Duration::from_secs(10))
        .await
        .map(|stdout| stdout.trim().to_string())
        .filter(|stdout| !stdout.is_empty())
}

async fn command_success<I, S>(command: PathBuf, args: I, duration: Duration) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    command_output(&command, args, duration).await.is_some()
}

async fn command_output<I, S>(command: &PathBuf, args: I, duration: Duration) -> Option<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let mut cmd = Command::new(command);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = timeout(duration, cmd.output()).await.ok()?.ok()?;
    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use boogiebox_db::music::EntityId;

    #[test]
    fn enqueue_request_accepts_the_snake_case_body_the_client_sends() {
        // Regression: the struct-wide camelCase rename meant the client's
        // `default_crossfade_sec` never bound, so every mix rendered at the 8s
        // default and the playlist UI's blend-length selector did nothing.
        let snake: EnqueueRequest =
            serde_json::from_str(r#"{"style":"long_build","default_crossfade_sec":45}"#).unwrap();
        assert_eq!(snake.default_crossfade_sec, Some(45));
        assert_eq!(snake.style.as_deref(), Some("long_build"));

        let camel: EnqueueRequest = serde_json::from_str(r#"{"defaultCrossfadeSec":32}"#).unwrap();
        assert_eq!(camel.default_crossfade_sec, Some(32));

        let omitted: EnqueueRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(omitted.default_crossfade_sec, None);
    }

    #[test]
    fn enqueue_request_accepts_snake_and_camel_order_mode() {
        let snake: EnqueueRequest = serde_json::from_str(r#"{"order_mode":"playlist"}"#).unwrap();
        assert_eq!(snake.order_mode.as_deref(), Some("playlist"));

        let camel: EnqueueRequest = serde_json::from_str(r#"{"orderMode":"playlist"}"#).unwrap();
        assert_eq!(camel.order_mode.as_deref(), Some("playlist"));

        let omitted: EnqueueRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(omitted.order_mode, None);
    }

    #[test]
    fn resolve_order_mode_whitelists_playlist_and_defaults_to_style() {
        assert_eq!(resolve_order_mode(Some("playlist")), "playlist");
        assert_eq!(resolve_order_mode(Some("style")), "style");
        assert_eq!(resolve_order_mode(Some("bogus")), "style");
        assert_eq!(resolve_order_mode(None), "style");
    }

    #[test]
    fn boogiemix_job_response_is_flat_client_contract() {
        let job = MixJobRow {
            id: EntityId::Str("job-1".to_string()),
            playlist_id: Some(EntityId::Str("playlist-1".to_string())),
            user_id: EntityId::Str("user-1".to_string()),
            status: "pending".to_string(),
            progress_percent: 0,
            current_step: "queued".to_string(),
            last_message: None,
            default_crossfade_sec: 8,
            mix_style: "club_blend".to_string(),
            mix_quality: "standard".to_string(),
            output_format: "mp3".to_string(),
            order_mode: "style".to_string(),
            mix_strategy: None,
            planner_provider: None,
            used_deep_analysis: false,
            deep_analysis_status: None,
            cancel_requested: false,
            output_id: None,
            requested_name: None,
            started_at: None,
            finished_at: None,
            created_at: Some("2026-05-24 12:00:00".to_string()),
            updated_at: Some("2026-05-24 12:00:00".to_string()),
        };

        let value = job_response(
            job,
            Vec::new(),
            Vec::new(),
            Some(serde_json::json!({"style":"club_blend"})),
            (0, 0),
        );

        assert_eq!(value["id"], "job-1");
        assert!(value.get("job").is_none());
        assert_eq!(value["transitions"], serde_json::json!([]));
        assert_eq!(value["logs"], serde_json::json!([]));
        assert_eq!(value["plan_summary"]["style"], "club_blend");
    }

    #[test]
    fn parse_bool_setting_matches_node_defaults() {
        assert!(parse_bool_setting(Some(" true "), false));
        assert!(!parse_bool_setting(Some("FALSE"), true));
        assert!(parse_bool_setting(Some("bogus"), true));
        assert!(!parse_bool_setting(None, false));
    }

    #[test]
    fn high_quality_fallback_reason_mentions_standard_path() {
        let job = MixJobRow {
            id: EntityId::Str("job-1".to_string()),
            playlist_id: Some(EntityId::Str("playlist-1".to_string())),
            user_id: EntityId::Str("user-1".to_string()),
            status: "done".to_string(),
            progress_percent: 100,
            current_step: "done".to_string(),
            last_message: None,
            default_crossfade_sec: 8,
            mix_style: "club_blend".to_string(),
            mix_quality: "high_quality".to_string(),
            output_format: "mp3".to_string(),
            order_mode: "style".to_string(),
            mix_strategy: None,
            planner_provider: None,
            used_deep_analysis: false,
            deep_analysis_status: Some("fallback_standard".to_string()),
            cancel_requested: false,
            output_id: None,
            requested_name: None,
            started_at: None,
            finished_at: None,
            created_at: None,
            updated_at: None,
        };

        let reason = deep_analysis_missing_reason(&job, (0, 4)).unwrap();

        assert!(reason.contains("standard analysis"));
    }

    #[test]
    fn runtime_summary_lists_missing_capabilities() {
        let missing = vec!["torch".to_string(), "demucs".to_string()];

        assert_eq!(
            runtime_summary(false, &missing, false),
            "Missing: torch, demucs."
        );
        assert_eq!(
            runtime_summary(true, &[], false),
            "Ready using CPU analysis."
        );
    }
}

#[cfg(test)]
mod route_tests {
    use crate::test_support::{
        json_body, new_test_app_with_pool, seed_admin_session, seed_user_session, send,
    };
    use crate::DbPool;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use rusqlite::params;
    use uuid::Uuid;

    /// Seeds a playlist owned by `user_id` with 2 tracks (the minimum `enqueue_mix_job`
    /// requires), returning the playlist id.
    fn seed_playlist_with_two_tracks(pool: &DbPool, user_id: &str) -> String {
        let conn = pool.lock().unwrap();
        let library_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO libraries(id, path, name) VALUES (?, '/music', 'Lib')",
            params![library_id],
        )
        .unwrap();
        let artist_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO artists(id, name) VALUES (?, 'Artist')",
            params![artist_id],
        )
        .unwrap();
        let playlist_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO playlists(id, user_id, name) VALUES (?, ?, 'Mix Source')",
            params![playlist_id, user_id],
        )
        .unwrap();
        for n in 0..2 {
            let track_id = Uuid::now_v7().to_string();
            conn.execute(
                "INSERT INTO tracks(id, library_id, artist_id, title, file_path) \
                 VALUES (?, ?, ?, ?, ?)",
                params![
                    track_id,
                    library_id,
                    artist_id,
                    format!("Track {n}"),
                    format!("/music/{track_id}.mp3")
                ],
            )
            .unwrap();
            let pt_id = Uuid::now_v7().to_string();
            conn.execute(
                "INSERT INTO playlist_tracks(id, playlist_id, track_id, position) VALUES (?, ?, ?, ?)",
                params![pt_id, playlist_id, track_id, n],
            )
            .unwrap();
        }
        playlist_id
    }

    #[tokio::test]
    async fn enqueue_for_playlist_requires_two_tracks_and_a_real_playlist() {
        let (app, pool) = new_test_app_with_pool("boogiemix-enqueue");
        let cookie = seed_user_session(&pool, "u1");

        let (missing_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/playlists/does-not-exist/boogiemix/jobs")
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(r#"{}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(missing_status, StatusCode::BAD_REQUEST);

        // Playlist with 0 tracks -> EmptyFolders (reused as "needs at least 2 tracks").
        pool.lock()
            .unwrap()
            .execute(
                "INSERT INTO playlists(id, user_id, name) VALUES ('empty-pl', 'u1', 'Empty')",
                [],
            )
            .unwrap();
        let (too_few_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/playlists/empty-pl/boogiemix/jobs")
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(r#"{}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(too_few_status, StatusCode::BAD_REQUEST);

        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");
        let (status, body) = send(
            app,
            Request::builder()
                .method("POST")
                .uri(format!("/api/playlists/{playlist_id}/boogiemix/jobs"))
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"style":"long_build","quality":"high_quality"}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(json_body(&body)["jobId"].is_string());
    }

    #[tokio::test]
    async fn create_handler_requires_playlist_id_in_body() {
        let (app, pool) = new_test_app_with_pool("boogiemix-create");
        let cookie = seed_user_session(&pool, "u1");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        let (missing_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/boogiemix/create")
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(r#"{}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(missing_status, StatusCode::BAD_REQUEST);

        let (status, body) = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/boogiemix/create")
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"playlistId":"{playlist_id}"}}"#)))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert!(json_body(&body)["jobId"].is_string());
    }

    #[tokio::test]
    async fn get_job_returns_full_response_and_404s_for_missing_job() {
        let (app, pool) = new_test_app_with_pool("boogiemix-get-job");
        let cookie = seed_user_session(&pool, "u1");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        let (_, create_body) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!("/api/playlists/{playlist_id}/boogiemix/jobs"))
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(r#"{}"#))
                .unwrap(),
        )
        .await;
        let job_id = json_body(&create_body)["jobId"]
            .as_str()
            .unwrap()
            .to_owned();

        let (status, body) = send(
            app.clone(),
            Request::builder()
                .uri(format!("/api/boogiemix/jobs/{job_id}"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json_body(&body)["status"], "pending");

        let (missing_status, _) = send(
            app.clone(),
            Request::builder()
                .uri("/api/boogiemix/jobs/does-not-exist")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(missing_status, StatusCode::NOT_FOUND);

        let (cancel_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!("/api/boogiemix/jobs/{job_id}/cancel"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(cancel_status, StatusCode::OK);

        // Cancelling an already-cancelled job is a conflict, not success.
        let (recancel_status, _) = send(
            app,
            Request::builder()
                .method("POST")
                .uri(format!("/api/boogiemix/jobs/{job_id}/cancel"))
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(recancel_status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn list_outputs_404s_for_unowned_playlist_and_ok_for_owned() {
        let (app, pool) = new_test_app_with_pool("boogiemix-outputs");
        let cookie = seed_user_session(&pool, "u1");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        let (missing_status, _) = send(
            app.clone(),
            Request::builder()
                .uri("/api/playlists/does-not-exist/boogiemix/outputs")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(missing_status, StatusCode::NOT_FOUND);

        let (status, body) = send(
            app,
            Request::builder()
                .uri(format!("/api/playlists/{playlist_id}/boogiemix/outputs"))
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(json_body(&body).as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn latest_job_for_playlist_returns_null_then_the_most_recent_job() {
        let (app, pool) = new_test_app_with_pool("boogiemix-latest-job");
        let cookie = seed_user_session(&pool, "u1");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        // No jobs yet: 200 with a null body, not a 404 — an empty playlist
        // history isn't an error the client's reattach-on-mount check needs to catch.
        let (empty_status, empty_body) = send(
            app.clone(),
            Request::builder()
                .uri(format!("/api/playlists/{playlist_id}/boogiemix/latest-job"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(empty_status, StatusCode::OK);
        assert!(json_body(&empty_body).is_null());

        let create_job = || {
            let app = app.clone();
            let cookie = cookie.clone();
            let playlist_id = playlist_id.clone();
            async move {
                let (_, body) = send(
                    app,
                    Request::builder()
                        .method("POST")
                        .uri(format!("/api/playlists/{playlist_id}/boogiemix/jobs"))
                        .header("cookie", cookie)
                        .header("content-type", "application/json")
                        .body(Body::from(r#"{}"#))
                        .unwrap(),
                )
                .await;
                json_body(&body)["jobId"].as_str().unwrap().to_owned()
            }
        };
        let _first_job_id = create_job().await;
        let second_job_id = create_job().await;

        let (status, body) = send(
            app,
            Request::builder()
                .uri(format!("/api/playlists/{playlist_id}/boogiemix/latest-job"))
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json_body(&body)["id"], second_job_id);
        assert_eq!(json_body(&body)["status"], "pending");
    }

    #[tokio::test]
    async fn download_output_404s_for_unknown_output_id() {
        let (app, pool) = new_test_app_with_pool("boogiemix-download");
        let cookie = seed_user_session(&pool, "u1");
        let (status, _) = send(
            app,
            Request::builder()
                .uri("/api/boogiemix/outputs/does-not-exist/file")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn play_output_404s_for_unknown_output_id() {
        let (app, pool) = new_test_app_with_pool("boogiemix-play");
        let cookie = seed_user_session(&pool, "u1");
        let (status, _) = send(
            app,
            Request::builder()
                .uri("/api/boogiemix/outputs/does-not-exist/play")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn play_output_serves_inline_and_supports_range() {
        let (app, pool) = new_test_app_with_pool("boogiemix-play-range");
        let cookie = seed_user_session(&pool, "u1");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        // Write a fake mix output file under a temp out-dir and register a DB row.
        let out_dir = std::env::temp_dir().join(format!("boogiemix-play-test-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&out_dir).unwrap();
        let file_path = out_dir.join("mix.mp3");
        std::fs::write(&file_path, vec![0u8; 1000]).unwrap();

        let output_id = Uuid::now_v7().to_string();
        let job_id = Uuid::now_v7().to_string();
        {
            let conn = pool.lock().unwrap();
            conn.execute(
                "INSERT INTO mix_jobs(id, playlist_id, user_id, status, default_crossfade_sec, mix_style, mix_quality) \
                 VALUES (?, ?, 'u1', 'done', 8, 'club_blend', 'standard')",
                params![job_id, playlist_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name, duration_sec, file_size_bytes) \
                 VALUES (?, ?, ?, 'u1', ?, 'mix.mp3', 60.0, 1000)",
                params![
                    output_id,
                    job_id,
                    playlist_id,
                    file_path.to_string_lossy().to_string()
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT OR REPLACE INTO settings(key, value) VALUES ('boogiemixOutputFolder', ?)",
                params![out_dir.to_string_lossy().to_string()],
            )
            .unwrap();
        }

        let (status, headers, body) = crate::test_support::send_full(
            app.clone(),
            Request::builder()
                .uri(format!("/api/boogiemix/outputs/{output_id}/play"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers.get("content-disposition").is_none());
        assert_eq!(body.len(), 1000);

        let (range_status, range_headers, range_body) = crate::test_support::send_full(
            app,
            Request::builder()
                .uri(format!("/api/boogiemix/outputs/{output_id}/play"))
                .header("cookie", cookie)
                .header("range", "bytes=0-99")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(range_status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(range_body.len(), 100);
        assert_eq!(
            range_headers
                .get("content-range")
                .unwrap()
                .to_str()
                .unwrap(),
            "bytes 0-99/1000"
        );

        std::fs::remove_dir_all(&out_dir).ok();
    }

    /// Regression test: an admin changing the "BoogieMix output folder"
    /// setting must not break playback/download of mixes rendered under the
    /// *previous* folder. `resolve_output_for_serving` used to re-derive the
    /// trusted directory from the live setting and reject anything outside
    /// it — so this file, sitting untouched at its original recorded path,
    /// would 400 the instant the setting changed even though nothing about
    /// the file itself was wrong.
    #[tokio::test]
    async fn play_and_download_still_work_after_the_output_folder_setting_changes() {
        let (app, pool) = new_test_app_with_pool("boogiemix-folder-relocated");
        let cookie = seed_user_session(&pool, "u1");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        // File physically lives under `old_dir` — the folder that was
        // configured when the mix was rendered.
        let old_dir = std::env::temp_dir().join(format!("boogiemix-old-out-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&old_dir).unwrap();
        let file_path = old_dir.join("mix.mp3");
        std::fs::write(&file_path, vec![0u8; 500]).unwrap();

        let output_id = Uuid::now_v7().to_string();
        let job_id = Uuid::now_v7().to_string();
        {
            let conn = pool.lock().unwrap();
            conn.execute(
                "INSERT INTO mix_jobs(id, playlist_id, user_id, status, default_crossfade_sec, mix_style, mix_quality) \
                 VALUES (?, ?, 'u1', 'done', 8, 'club_blend', 'standard')",
                params![job_id, playlist_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name, duration_sec, file_size_bytes) \
                 VALUES (?, ?, ?, 'u1', ?, 'mix.mp3', 60.0, 500)",
                params![
                    output_id,
                    job_id,
                    playlist_id,
                    file_path.to_string_lossy().to_string()
                ],
            )
            .unwrap();
            // Admin then repoints the setting at a *different* folder — the
            // file itself never moved.
            let new_dir =
                std::env::temp_dir().join(format!("boogiemix-new-out-{}", Uuid::now_v7()));
            std::fs::create_dir_all(&new_dir).unwrap();
            conn.execute(
                "INSERT OR REPLACE INTO settings(key, value) VALUES ('boogiemixOutputFolder', ?)",
                params![new_dir.to_string_lossy().to_string()],
            )
            .unwrap();
        }

        let (play_status, _, play_body) = crate::test_support::send_full(
            app.clone(),
            Request::builder()
                .uri(format!("/api/boogiemix/outputs/{output_id}/play"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(play_status, StatusCode::OK);
        assert_eq!(play_body.len(), 500);

        let (download_status, _, download_body) = crate::test_support::send_full(
            app,
            Request::builder()
                .uri(format!("/api/boogiemix/outputs/{output_id}/file"))
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(download_status, StatusCode::OK);
        assert_eq!(download_body.len(), 500);

        std::fs::remove_dir_all(&old_dir).ok();
    }

    #[tokio::test]
    async fn mix_output_survives_playlist_deletion_and_is_listed_in_outputs() {
        let (app, pool) = new_test_app_with_pool("boogiemix-survives-playlist-delete");
        let cookie = seed_user_session(&pool, "u1");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        let output_id = Uuid::now_v7().to_string();
        let job_id = Uuid::now_v7().to_string();
        {
            let conn = pool.lock().unwrap();
            conn.execute(
                "INSERT INTO mix_jobs(id, playlist_id, user_id, status, default_crossfade_sec, mix_style, mix_quality) \
                 VALUES (?, ?, 'u1', 'done', 8, 'club_blend', 'standard')",
                params![job_id, playlist_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name, name, source_playlist_name, duration_sec, file_size_bytes) \
                 VALUES (?, ?, ?, 'u1', '/tmp/mix.mp3', 'mix.mp3', 'My Mix', 'Mix Source', 60.0, 1000)",
                params![output_id, job_id, playlist_id],
            )
            .unwrap();
            conn.execute("DELETE FROM playlists WHERE id=?1", params![playlist_id])
                .unwrap();
        }

        let (status, body) = send(
            app,
            Request::builder()
                .uri("/api/boogiemix/outputs")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let rows = json_body(&body);
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], output_id);
        assert_eq!(rows[0]["name"], "My Mix");
        assert_eq!(rows[0]["playlist_id"], serde_json::Value::Null);
        assert_eq!(rows[0]["playlist_name"], "Mix Source");
    }

    #[tokio::test]
    async fn rename_and_delete_output_handlers_work_and_are_ownership_scoped() {
        let (app, pool) = new_test_app_with_pool("boogiemix-rename-delete-output");
        let cookie = seed_user_session(&pool, "u1");
        let other_cookie = seed_user_session(&pool, "u2");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        let out_dir =
            std::env::temp_dir().join(format!("boogiemix-rename-delete-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&out_dir).unwrap();
        let file_path = out_dir.join("mix.mp3");
        std::fs::write(&file_path, vec![0u8; 10]).unwrap();

        let output_id = Uuid::now_v7().to_string();
        let job_id = Uuid::now_v7().to_string();
        {
            let conn = pool.lock().unwrap();
            conn.execute(
                "INSERT INTO mix_jobs(id, playlist_id, user_id, status, default_crossfade_sec, mix_style, mix_quality) \
                 VALUES (?, ?, 'u1', 'done', 8, 'club_blend', 'standard')",
                params![job_id, playlist_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name, name, duration_sec, file_size_bytes) \
                 VALUES (?, ?, ?, 'u1', ?, 'mix.mp3', 'Old Name', 60.0, 1000)",
                params![output_id, job_id, playlist_id, file_path.to_string_lossy().to_string()],
            )
            .unwrap();
        }

        // Another user can't rename it.
        let (forbidden_status, _) = send(
            app.clone(),
            Request::builder()
                .method("PATCH")
                .uri(format!("/api/boogiemix/outputs/{output_id}"))
                .header("cookie", other_cookie)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"Hijacked"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(forbidden_status, StatusCode::NOT_FOUND);

        let (rename_status, _) = send(
            app.clone(),
            Request::builder()
                .method("PATCH")
                .uri(format!("/api/boogiemix/outputs/{output_id}"))
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name":"New Name"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(rename_status, StatusCode::OK);

        let (delete_status, _) = send(
            app,
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/boogiemix/outputs/{output_id}"))
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(delete_status, StatusCode::OK);
        assert!(!file_path.exists());

        std::fs::remove_dir_all(&out_dir).ok();
    }

    #[tokio::test]
    async fn timeline_handler_404s_for_a_missing_or_unowned_output() {
        let (app, pool) = new_test_app_with_pool("boogiemix-timeline-404");
        let cookie = seed_user_session(&pool, "u1");
        let other_cookie = seed_user_session(&pool, "u2");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        let output_id = Uuid::now_v7().to_string();
        let job_id = Uuid::now_v7().to_string();
        {
            let conn = pool.lock().unwrap();
            conn.execute(
                "INSERT INTO mix_jobs(id, playlist_id, user_id, status, default_crossfade_sec, mix_style, mix_quality) \
                 VALUES (?, ?, 'u1', 'done', 8, 'club_blend', 'standard')",
                params![job_id, playlist_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name, name, duration_sec, file_size_bytes) \
                 VALUES (?, ?, ?, 'u1', '/tmp/mix.mp3', 'mix.mp3', 'My Mix', 60.0, 1000)",
                params![output_id, job_id, playlist_id],
            )
            .unwrap();
        }

        // Unknown output id.
        let (missing_status, _) = send(
            app.clone(),
            Request::builder()
                .uri("/api/boogiemix/outputs/does-not-exist/timeline")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(missing_status, StatusCode::NOT_FOUND);

        // Real output, wrong user.
        let (forbidden_status, _) = send(
            app,
            Request::builder()
                .uri(format!("/api/boogiemix/outputs/{output_id}/timeline"))
                .header("cookie", other_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(forbidden_status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn timeline_handler_returns_reconstructed_tier_from_mix_transitions() {
        let (app, pool) = new_test_app_with_pool("boogiemix-timeline-reconstructed");
        let cookie = seed_user_session(&pool, "u1");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        let output_id = Uuid::now_v7().to_string();
        let job_id = Uuid::now_v7().to_string();
        let track_ids: Vec<String> = {
            let conn = pool.lock().unwrap();
            conn.execute(
                "INSERT INTO mix_jobs(id, playlist_id, user_id, status, default_crossfade_sec, mix_style, mix_quality) \
                 VALUES (?, ?, 'u1', 'done', 8, 'club_blend', 'standard')",
                params![job_id, playlist_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name, name, duration_sec, file_size_bytes) \
                 VALUES (?, ?, ?, 'u1', '/tmp/mix.mp3', 'mix.mp3', 'My Mix', 60.0, 1000)",
                params![output_id, job_id, playlist_id],
            )
            .unwrap();
            let mut stmt = conn
                .prepare(
                    "SELECT track_id FROM playlist_tracks WHERE playlist_id=?1 ORDER BY position",
                )
                .unwrap();
            let ids: Vec<String> = stmt
                .query_map(params![playlist_id], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            conn.execute(
                "INSERT INTO mix_transitions(job_id, step_index, from_track_id, to_track_id, crossfade_sec) \
                 VALUES (?, 0, ?, ?, 8.0)",
                params![job_id, ids[0], ids[1]],
            )
            .unwrap();
            ids
        };

        let (status, body) = send(
            app,
            Request::builder()
                .uri(format!("/api/boogiemix/outputs/{output_id}/timeline"))
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let json = json_body(&body);
        assert_eq!(json["available"], true);
        assert_eq!(json["tier"], "reconstructed");
        let tracks = json["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0]["trackId"], track_ids[0]);
        assert_eq!(tracks[1]["trackId"], track_ids[1]);
    }

    #[tokio::test]
    async fn story_image_handler_returns_a_cached_png_and_404s_for_unowned_output() {
        let (app, pool) = new_test_app_with_pool("boogiemix-story-image");
        let cookie = seed_user_session(&pool, "u1");
        let other_cookie = seed_user_session(&pool, "u2");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");

        let output_id = Uuid::now_v7().to_string();
        let job_id = Uuid::now_v7().to_string();
        {
            let conn = pool.lock().unwrap();
            conn.execute(
                "INSERT INTO mix_jobs(id, playlist_id, user_id, status, default_crossfade_sec, mix_style, mix_quality) \
                 VALUES (?, ?, 'u1', 'done', 8, 'club_blend', 'standard')",
                params![job_id, playlist_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name, name, duration_sec, file_size_bytes) \
                 VALUES (?, ?, ?, 'u1', '/tmp/mix.mp3', 'mix.mp3', 'My Mix', 60.0, 1000)",
                params![output_id, job_id, playlist_id],
            )
            .unwrap();
        }

        // Wrong user 404s, same as the other output-scoped routes.
        let (forbidden_status, _) = send(
            app.clone(),
            Request::builder()
                .uri(format!("/api/boogiemix/outputs/{output_id}/story-image"))
                .header("cookie", other_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(forbidden_status, StatusCode::NOT_FOUND);

        // First request generates and returns a real PNG.
        let (status, body) = send(
            app.clone(),
            Request::builder()
                .uri(format!("/api/boogiemix/outputs/{output_id}/story-image"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            body.len() > 8 && &body[0..8] == b"\x89PNG\r\n\x1a\n",
            "response must be a real PNG"
        );

        // Second request hits the on-disk cache and returns byte-identical output.
        let (status2, body2) = send(
            app,
            Request::builder()
                .uri(format!("/api/boogiemix/outputs/{output_id}/story-image"))
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status2, StatusCode::OK);
        assert_eq!(
            body, body2,
            "cached response must match the first render exactly"
        );
    }

    #[tokio::test]
    async fn deep_analysis_status_route_requires_auth_and_returns_ok() {
        let (app, pool) = new_test_app_with_pool("boogiemix-deep-status");
        let (unauth_status, _) = send(
            app.clone(),
            Request::builder()
                .uri("/api/boogiemix/deep-analysis/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(unauth_status, StatusCode::UNAUTHORIZED);

        let cookie = seed_user_session(&pool, "u1");
        let status_of = |uri: &'static str| {
            let (app, cookie) = (app.clone(), cookie.clone());
            async move {
                let (status, body) = send(
                    app,
                    Request::builder()
                        .uri(uri)
                        .header("cookie", cookie)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await;
                assert_eq!(status, StatusCode::OK);
                json_body(&body)
            }
        };
        let body = status_of("/api/boogiemix/deep-analysis/status").await;
        assert!(body["runtime"].is_object());
        assert!(body.get("beatGrid").is_some_and(|v| v.is_null()));
        assert!(
            body.get("backgroundRemaining").is_none(),
            "only counted when asked"
        );

        // Asked for: null while the background mode is off, a count once it is on.
        let body = status_of("/api/boogiemix/deep-analysis/status?remaining=true").await;
        assert!(body.get("backgroundRemaining").is_some_and(|v| v.is_null()));
        pool.lock()
            .unwrap()
            .execute(
                "INSERT INTO settings(key, value, updated_at)
                 VALUES('boogiemixDeepAnalysisBackgroundMode', 'all_music', datetime('now'))
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [],
            )
            .unwrap();
        let body = status_of("/api/boogiemix/deep-analysis/status?remaining=true").await;
        assert_eq!(body["backgroundRemaining"], serde_json::json!(0));
    }

    #[tokio::test]
    async fn deep_setup_routes_are_admin_only() {
        let (app, pool) = new_test_app_with_pool("boogiemix-setup-auth");
        let user_cookie = seed_user_session(&pool, "u1");
        for (method, uri) in [
            ("GET", "/api/boogiemix/deep-analysis/setup"),
            ("POST", "/api/boogiemix/deep-analysis/setup/install"),
            ("POST", "/api/boogiemix/deep-analysis/setup/cancel"),
            ("POST", "/api/boogiemix/deep-analysis/setup/remove"),
            ("POST", "/api/boogiemix/deep-analysis/setup/sound-model"),
        ] {
            let (unauth, _) = send(
                app.clone(),
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(unauth, StatusCode::UNAUTHORIZED, "{uri}");
            let (user, _) = send(
                app.clone(),
                Request::builder()
                    .method(method)
                    .uri(uri)
                    .header("cookie", user_cookie.clone())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(user, StatusCode::FORBIDDEN, "{uri}");
        }
    }

    #[tokio::test]
    async fn deep_setup_status_and_idle_cancel_for_admin() {
        let (app, pool) = new_test_app_with_pool("boogiemix-setup-admin");
        let cookie = seed_admin_session(&pool, "admin1");
        let (status, body) = send(
            app.clone(),
            Request::builder()
                .uri("/api/boogiemix/deep-analysis/setup")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let json = json_body(&body);
        assert_eq!(json["supported"], crate::boogiemix_setup::supported());
        assert_eq!(
            json["requiredBytes"],
            crate::boogiemix_setup::REQUIRED_FREE_BYTES
        );
        assert!(json["lines"].is_array());

        // Nothing is running in tests, so cancel has nothing to stop.
        let (status, body) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/boogiemix/deep-analysis/setup/cancel")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(json_body(&body)["error"], "not_running");

        // Install/remove would touch the real ProgramData environment on Windows; only Linux is checked here.
        if !crate::boogiemix_setup::supported() {
            for uri in [
                "/api/boogiemix/deep-analysis/setup/install",
                "/api/boogiemix/deep-analysis/setup/remove",
            ] {
                let (status, body) = send(
                    app.clone(),
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .header("cookie", cookie.clone())
                        .body(Body::empty())
                        .unwrap(),
                )
                .await;
                assert_eq!(status, StatusCode::CONFLICT, "{uri}");
                assert_eq!(json_body(&body)["error"], "not_supported", "{uri}");
            }
        }
    }

    #[tokio::test]
    async fn setup_result_maps_keys_to_status_codes() {
        let conflict = super::setup_result(Err(crate::boogiemix_setup::errors::JOBS_RUNNING)).await;
        assert_eq!(conflict.status(), StatusCode::CONFLICT);
        let failed = super::setup_result(Err(crate::boogiemix_setup::errors::REMOVE_FAILED)).await;
        assert_eq!(failed.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let ok = super::setup_result(Ok(())).await;
        assert_eq!(ok.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn smart_playlists_mix_and_analyse_a_fixed_selection() {
        let (app, pool) = new_test_app_with_pool("boogiemix-smart");
        let user_cookie = seed_user_session(&pool, "u1");
        let admin_cookie = seed_admin_session(&pool, "admin1");
        seed_playlist_with_two_tracks(&pool, "u1");
        let smart_id = {
            let conn = pool.lock().unwrap();
            let rules = boogiebox_db::smart_playlists::parse_definition(
                r#"{"schemaVersion":1,"root":{"mode":"all","children":[
                    {"field":"artist","operator":"is","value":"Artist"}]}}"#,
            )
            .unwrap();
            boogiebox_db::smart_playlists::create_smart_playlist(&conn, "Smart", "", "u1", &rules)
                .unwrap()
                .id
                .to_string()
        };
        let request = |method: &str, uri: String, cookie: &str| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap()
        };

        let (status, body) = send(
            app.clone(),
            request(
                "POST",
                format!("/api/playlists/{smart_id}/boogiemix/jobs"),
                &user_cookie,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let job_id = json_body(&body)["jobId"].as_str().unwrap().to_owned();
        let saved: i64 = pool
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM mix_job_tracks WHERE job_id = ?1",
                [&job_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(saved, 2);

        let (status, body) = send(
            app.clone(),
            request(
                "POST",
                format!("/api/boogiemix/deep-analysis/playlists/{smart_id}/queue"),
                &admin_cookie,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json_body(&body)["membershipRevision"], 1);

        let (status, body) = send(
            app,
            request(
                "GET",
                format!("/api/boogiemix/deep-analysis/playlists/{smart_id}/progress"),
                &admin_cookie,
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let progress = json_body(&body);
        assert_eq!(progress["membershipRevision"], 1);
        assert_eq!(progress["total"], 2);
    }

    #[tokio::test]
    async fn deep_analysis_admin_routes_are_admin_gated_and_reachable() {
        let (app, pool) = new_test_app_with_pool("boogiemix-deep-admin");
        let user_cookie = seed_user_session(&pool, "u1");
        let playlist_id = seed_playlist_with_two_tracks(&pool, "u1");
        let library_id: String = pool
            .lock()
            .unwrap()
            .query_row("SELECT id FROM libraries LIMIT 1", [], |r| r.get(0))
            .unwrap();

        let (forbidden_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/boogiemix/deep-analysis/playlists/{playlist_id}/queue"
                ))
                .header("cookie", user_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(forbidden_status, StatusCode::FORBIDDEN);

        let admin_cookie = seed_admin_session(&pool, "admin1");

        let (queue_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/boogiemix/deep-analysis/playlists/{playlist_id}/queue"
                ))
                .header("cookie", admin_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(queue_status, StatusCode::OK);

        let (progress_status, _) = send(
            app.clone(),
            Request::builder()
                .uri(format!(
                    "/api/boogiemix/deep-analysis/playlists/{playlist_id}/progress"
                ))
                .header("cookie", admin_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(progress_status, StatusCode::OK);

        let (lib_queue_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!(
                    "/api/boogiemix/deep-analysis/libraries/{library_id}/queue"
                ))
                .header("cookie", admin_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(lib_queue_status, StatusCode::OK);

        let (pause_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/boogiemix/deep-analysis/pause")
                .header("cookie", admin_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(pause_status, StatusCode::OK);

        let (resume_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/boogiemix/deep-analysis/resume")
                .header("cookie", admin_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resume_status, StatusCode::OK);

        let (clear_status, clear_body) = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/boogiemix/deep-analysis/cache/clear")
                .header("cookie", admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(clear_status, StatusCode::OK);
        assert_eq!(json_body(&clear_body)["ok"], true);
    }
}
