//! Defines Rust API routes for Playback Routes server behavior.

use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path;

use crate::activity;
use crate::{
    auth::AuthenticatedUser,
    bpm_analysis, ffmpeg, media_serve, plays,
    providers::{fetch_lrclib_lyrics, fetch_lyricsovh},
    waveform_map, DbPool, ErrorResponse, OkResponse, SharedState,
};

// -- Router --------------------------------------------------------------------

/// Documents the Playback Router public API surface.
pub fn playback_router(state: SharedState) -> Router {
    Router::new()
        .route("/api/user/history", get(user_history_handler))
        .route("/api/user/listening", get(user_listening_handler))
        .route("/api/tracks/{id}/stream", get(stream_track_handler))
        .route("/api/tracks/{id}/played", post(track_played_handler))
        .route("/api/tracks/{id}/scrobble", post(track_scrobble_handler))
        .route("/api/tracks/{id}/lyrics", get(track_lyrics_handler))
        .route("/api/tracks/{id}/waveform", get(track_waveform_handler))
        .route(
            "/api/tracks/{id}/waveform/generate",
            post(track_waveform_generate_handler),
        )
        .route("/api/tracks/{id}/eq-profile", get(track_eq_profile_handler))
        .route(
            "/api/tracks/{id}/saved-eq",
            get(track_saved_eq_handler)
                .put(save_track_eq_handler)
                .delete(remove_track_eq_handler),
        )
        .route(
            "/api/albums/{id}/saved-eq",
            put(save_album_eq_handler).delete(remove_album_eq_handler),
        )
        .route(
            "/api/waveforms/map/status",
            get(waveform_map_status_handler),
        )
        .route("/api/waveforms/map/run", post(waveform_map_run_handler))
        .route("/api/bpm/status", get(bpm_status_handler))
        .route("/api/bpm/run", post(bpm_run_handler))
        .with_state(state)
}

// -- Query params --------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StreamParams {
    no_transcode: Option<String>,
}

/// `POST /api/tracks/{id}/played?output=native&client=NAME`: the desktop app's own engine played it.
#[derive(Debug, Default, Deserialize)]
struct PlayedParams {
    output: Option<String>,
    client: Option<String>,
}

impl PlayedParams {
    /// Who played it: the web player, or the desktop app's engine on the named PC.
    fn player(&self) -> (plays::PlaySource, String) {
        if self.output.as_deref() != Some("native") {
            return (plays::PlaySource::Web, plays::WEB_CLIENT.to_owned());
        }
        let client = self.client.as_deref().map(str::trim).unwrap_or_default();
        let client = if client.is_empty() {
            "Desktop app"
        } else {
            client
        };
        (plays::PlaySource::Desktop, client.to_owned())
    }
}

#[derive(Debug, Deserialize)]
struct UserHistoryParams {
    limit: Option<i64>,
}

/// `GET /api/user/listening?tz_offset_minutes=120&from_day=2026-11-14`
#[derive(Debug, Default, Deserialize)]
struct UserListeningParams {
    /// Minutes the listener's clock is ahead of UTC.
    tz_offset_minutes: Option<i64>,
    /// First local day (`YYYY-MM-DD`) counted for the top artist.
    from_day: Option<String>,
}

/// A `YYYY-MM-DD` day, or nothing.
fn valid_day(value: Option<&str>) -> Option<&str> {
    let value = value?.trim();
    let bytes = value.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(idx, byte)| match idx {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    shaped.then_some(value)
}

/// Home "Let's Boogie!": every day the user listened (plays, seconds) and the top artist from `from_day`.
#[derive(Debug, Serialize)]
struct UserListeningResponse {
    days: Vec<boogiebox_db::playback::ListeningDayRow>,
    top_artist: Option<boogiebox_db::playback::ListeningTopArtistRow>,
}

// -- Handlers ------------------------------------------------------------------

async fn stream_track_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    req_headers: HeaderMap,
    Path(id): Path<String>,
    Query(params): Query<StreamParams>,
) -> Response {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response().into_response(),
    };

    let skip_transcode = params.no_transcode.as_deref() == Some("1");
    let range_header = req_headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let track_id = id.clone();
    let track = match tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::playback::get_track_for_stream(&conn, &track_id)
    })
    .await
    {
        Ok(Ok(Some(t))) => t,
        Ok(Ok(None)) => {
            return (
                StatusCode::NOT_FOUND,
                Json(ErrorResponse {
                    error: "Track not found".into(),
                    setup_required: None,
                }),
            )
                .into_response();
        }
        _ => return internal_error().into_response(),
    };

    let file_path = path::Path::new(&track.file_path).to_path_buf();
    let track_ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let needs_transcode = ffmpeg::needs_audio_transcode(&file_path);
    tracing::info!(
        track_id = %id,
        ext = %track_ext,
        skip_transcode,
        needs_transcode,
        has_range = range_header.is_some(),
        range = range_header.as_deref().unwrap_or(""),
        "audio stream request"
    );
    if !file_path.exists() {
        tracing::warn!(track_id = %id, ext = %track_ext, "audio stream file missing on disk");
        return (
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: "File not found on disk".into(),
                setup_required: None,
            }),
        )
            .into_response();
    }

    // Transcode path
    if !skip_transcode && needs_transcode {
        // The web player levels in the browser (wip/loudness-levelling-plan.md D4), so this
        // transcode never adds gain of its own.
        let quality = {
            let db = match get_db(&state) {
                Some(d) => d,
                None => return setup_required_response().into_response(),
            };
            tokio::task::spawn_blocking(move || {
                let conn = db.lock().unwrap_or_else(|p| p.into_inner());
                conn.query_row(
                    "SELECT value FROM settings WHERE key='transcodeQuality'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .unwrap_or_else(|_| "high".into())
            })
            .await
            .unwrap_or_else(|_| "high".into())
        };
        let kbps = ffmpeg::bitrate_for_quality(&quality);
        let resp = media_serve::serve_mp3_transcode(media_serve::Mp3Transcode {
            file_path: &file_path,
            duration: track.duration,
            range: range_header.as_deref(),
            bitrate_kbps: kbps,
            start_seconds: 0.0,
            loudness: ffmpeg::LoudnessFilter::None,
            head_only: false,
            log_id: &id,
            log_ext: &track_ext,
            extra: &[],
        })
        .await;
        let delivery = activity::DeliveryInfo::transcode(&file_path, "MP3", Some(kbps));
        return track_web_stream(&state, &user, &id, delivery, resp);
    }

    // Native file stream
    tracing::info!(
        track_id = %id,
        ext = %track_ext,
        skip_transcode,
        needs_transcode,
        "audio stream using native file response"
    );
    let mime = ffmpeg::audio_mime_type(&file_path);
    let resp = media_serve::serve_file(&file_path, mime, &req_headers, false, &[]).await;
    let delivery = activity::DeliveryInfo::original(&file_path);
    track_web_stream(&state, &user, &id, delivery, resp)
}

/// Lists a web player stream on the Activity page while its body is sent.
fn track_web_stream(
    state: &SharedState,
    user: &AuthenticatedUser,
    track_id: &str,
    delivery: activity::DeliveryInfo,
    resp: Response,
) -> Response {
    activity::hub_of(state).track_response(
        activity::TransferMeta {
            source: activity::Source::Web,
            kind: activity::TransferKind::Stream,
            user_id: Some(user.id.clone()),
            username: Some(user.username.clone()),
            client: String::new(),
            item_id: track_id.to_owned(),
            delivery: Some(delivery),
        },
        resp,
        false,
    )
}

async fn user_history_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Query(params): Query<UserHistoryParams>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };
    let user_id = user.id;
    let limit = params.limit.unwrap_or(50).clamp(1, 200);

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::playback::list_user_history(&conn, &user_id, limit)
    })
    .await;

    match result {
        Ok(Ok(rows)) => (StatusCode::OK, Json(rows)).into_response(),
        _ => internal_error(),
    }
}

async fn user_listening_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Query(params): Query<UserListeningParams>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };
    let user_id = user.id;
    let offset = params.tz_offset_minutes.unwrap_or(0);
    let from_day = valid_day(params.from_day.as_deref()).map(str::to_owned);

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let days = boogiebox_db::playback::list_listening_days(&conn, &user_id, offset)?;
        let top_artist = match from_day {
            Some(day) => {
                boogiebox_db::playback::listening_top_artist(&conn, &user_id, offset, &day)?
            }
            None => None,
        };
        Ok::<_, rusqlite::Error>(UserListeningResponse { days, top_artist })
    })
    .await;

    match result {
        Ok(Ok(body)) => (StatusCode::OK, Json(body)).into_response(),
        _ => internal_error(),
    }
}

async fn track_played_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(params): Query<PlayedParams>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let user_id = user.id.clone();
    let track_id = id.clone();
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let updated = boogiebox_db::playback::increment_track_play_count(&conn, &id)?;
        if updated {
            let _ = boogiebox_db::playback::insert_play_history(&conn, &user_id, &id);
        }
        Ok::<bool, rusqlite::Error>(updated)
    })
    .await;

    match result {
        Ok(Ok(true)) => {
            if let Some(env) = plays::PlayEnv::from_state(&state) {
                let (source, client) = params.player();
                plays::play_started(&env, source, &user.id, &user.username, &track_id, &client);
            }
            (StatusCode::OK, Json(OkResponse { ok: true })).into_response()
        }
        Ok(Ok(false)) => (
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: "Track not found".into(),
                setup_required: None,
            }),
        )
            .into_response(),
        _ => internal_error(),
    }
}

/// `POST /api/tracks/{id}/scrobble` body: when the play started (Unix seconds; default now).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScrobbleBody {
    started_at: Option<i64>,
}

/// The web player calls this once a track has played long enough to count (half its length or 4 minutes);
/// the play is queued for the user's scrobbling accounts. Play counts are recorded by `/played`.
async fn track_scrobble_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    body: Option<Json<ScrobbleBody>>,
) -> impl IntoResponse {
    let Some(env) = plays::PlayEnv::from_state(&state) else {
        return setup_required_response();
    };
    let now = plays::unix_now();
    // Plausible start times only: up to two weeks back (the queue's age limit), never in the future.
    let started_at = body
        .and_then(|Json(b)| b.started_at)
        .filter(|t| *t >= now - boogiebox_db::scrobble::QUEUE_MAX_AGE_SECS && *t <= now + 60)
        .unwrap_or(now)
        .min(now);
    let (db, track_id) = (env.db.clone(), id.clone());
    let exists = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::playback::get_track_for_stream(&conn, &track_id).map(|t| t.is_some())
    })
    .await;
    match exists {
        Ok(Ok(true)) => {
            plays::play_finished(&env, &user.id, &id, started_at).await;
            (StatusCode::OK, Json(OkResponse { ok: true })).into_response()
        }
        Ok(Ok(false)) => (
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: "Track not found".into(),
                setup_required: None,
            }),
        )
            .into_response(),
        _ => internal_error(),
    }
}

async fn track_lyrics_handler(
    _user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };
    let http_client = state
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .http_client
        .clone();
    match resolve_track_lyrics(&db, &http_client, &id).await {
        Ok(Some(found)) => {
            let mut obj = serde_json::json!({
                "lyrics": found.lyrics,
                "source": found.source,
            });
            if let Some(synced) = found.synced {
                obj["syncedLyrics"] = synced;
            }
            (StatusCode::OK, Json(obj)).into_response()
        }
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(ErrorResponse {
                error: "Lyrics not found".into(),
                setup_required: None,
            }),
        )
            .into_response(),
        Err(()) => internal_error(),
    }
}

/// Lyrics for one track. `synced` is the `[{time, text}]` array when the source had timestamps.
pub(crate) struct ResolvedLyrics {
    pub lyrics: String,
    pub source: Option<String>,
    pub synced: Option<Value>,
}

/// Cache first, then LRCLIB, then lyrics.ovh (provider results are cached). `Ok(None)` when nothing is
/// found or the track is unknown; `Err` only for a cache read failure. Shared with Subsonic lyrics.
pub(crate) async fn resolve_track_lyrics(
    db: &DbPool,
    http_client: &reqwest::Client,
    id: &str,
) -> Result<Option<ResolvedLyrics>, ()> {
    let cache_db = db.clone();
    let cache_id = id.to_owned();
    let cached = tokio::task::spawn_blocking(move || {
        let conn = cache_db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::playback::get_track_lyrics_cached(&conn, &cache_id)
    })
    .await;
    match cached {
        Ok(Ok(Some(row))) => {
            return Ok(Some(ResolvedLyrics {
                lyrics: row.lyrics,
                source: row.source,
                synced: row
                    .synced_lyrics
                    .and_then(|raw| serde_json::from_str::<Value>(&raw).ok()),
            }))
        }
        Ok(Ok(None)) => {}
        _ => return Err(()),
    }

    // Cache miss - try LRCLIB then lyrics.ovh
    let info_db = db.clone();
    let info_id = id.to_owned();
    let track_info = tokio::task::spawn_blocking(move || {
        let conn = info_db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::artwork::get_track_for_lyrics(&conn, &info_id)
    })
    .await
    .ok()
    .flatten();
    let Some(info) = track_info else {
        return Ok(None);
    };
    let (artist, title) = (info.artist, info.title);

    let (result, synced_json) =
        if let Some(result) = fetch_lrclib_lyrics(http_client, &artist, &title).await {
            let synced_json = result
                .synced
                .as_ref()
                .and_then(|s| serde_json::to_string(s).ok());
            (result, synced_json)
        } else if let Some(result) = fetch_lyricsovh(http_client, &artist, &title).await {
            (result, None)
        } else {
            return Ok(None);
        };

    let save_db = db.clone();
    let save_id = id.to_owned();
    let (lyrics, source) = (result.lyrics.clone(), result.source.clone());
    let save_synced = synced_json.clone();
    tokio::task::spawn_blocking(move || {
        let conn = save_db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::artwork::upsert_cached_lyrics(
            &conn,
            &save_id,
            &artist,
            &title,
            &lyrics,
            &source,
            save_synced.as_deref(),
        );
    })
    .await
    .ok();

    Ok(Some(ResolvedLyrics {
        lyrics: result.lyrics,
        source: Some(result.source),
        synced: result.synced.and_then(|s| serde_json::to_value(s).ok()),
    }))
}

#[derive(Serialize)]
struct WaveformResponse {
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    waveform: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

async fn track_waveform_handler(
    _user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let id_clone = id.clone();
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let waveform = boogiebox_db::playback::get_track_waveform(&conn, &id_clone)?;
        let settings = boogiebox_db::playback::get_waveform_settings(&conn);
        Ok::<_, rusqlite::Error>((waveform, settings))
    })
    .await;

    match result {
        Ok(Ok((Some(row), _))) => {
            let waveform_val =
                serde_json::from_str::<Value>(&row.waveform_json).unwrap_or(Value::Null);
            (
                StatusCode::OK,
                Json(WaveformResponse {
                    status: "ready".into(),
                    waveform: Some(waveform_val),
                    error: None,
                }),
            )
                .into_response()
        }
        Ok(Ok((None, settings))) => {
            if settings.generate_on_missing {
                // Spawn background generation, return 'generating' immediately
                let db2 = match get_db(&state) {
                    Some(d) => d,
                    None => return setup_required_response(),
                };
                let ffmpeg_path = ffmpeg::resolve_ffmpeg();
                tokio::spawn(async move {
                    let id_bg = id.clone();
                    let db3 = db2.clone();
                    let file_path_opt = tokio::task::spawn_blocking(move || {
                        let conn = db3.lock().unwrap_or_else(|p| p.into_inner());
                        boogiebox_db::playback::get_track_for_stream(&conn, &id_bg)
                            .ok()
                            .flatten()
                            .map(|t| t.file_path)
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some(fp) = file_path_opt {
                        let fpath = path::Path::new(&fp);
                        if let Ok(peaks) = ffmpeg::generate_waveform(&ffmpeg_path, fpath).await {
                            let json =
                                serde_json::to_string(&peaks).unwrap_or_else(|_| "[]".into());
                            let len = peaks.len() as i64;
                            let _ = tokio::task::spawn_blocking(move || {
                                let conn = db2.lock().unwrap_or_else(|p| p.into_inner());
                                boogiebox_db::playback::save_track_waveform(
                                    &conn, &id, len, None, &json,
                                )
                            })
                            .await;
                        }
                    }
                });
                (
                    StatusCode::OK,
                    Json(WaveformResponse {
                        status: "generating".into(),
                        waveform: None,
                        error: None,
                    }),
                )
                    .into_response()
            } else {
                (
                    StatusCode::OK,
                    Json(WaveformResponse {
                        status: "missing".into(),
                        waveform: None,
                        error: None,
                    }),
                )
                    .into_response()
            }
        }
        _ => internal_error(),
    }
}

async fn track_waveform_generate_handler(
    _user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let id_clone = id.clone();
    let track = match tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::playback::get_track_for_stream(&conn, &id_clone)
    })
    .await
    {
        Ok(Ok(Some(t))) => t,
        Ok(Ok(None)) => {
            return (
                StatusCode::NOT_FOUND,
                Json(WaveformResponse {
                    status: "missing".into(),
                    waveform: None,
                    error: Some("Track not found or file is unavailable".into()),
                }),
            )
                .into_response();
        }
        _ => return internal_error(),
    };

    let file_path = path::Path::new(&track.file_path).to_path_buf();
    if !file_path.exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(WaveformResponse {
                status: "missing".into(),
                waveform: None,
                error: Some("Track not found or file is unavailable".into()),
            }),
        )
            .into_response();
    }

    let ffmpeg_path = ffmpeg::resolve_ffmpeg();
    match ffmpeg::generate_waveform(&ffmpeg_path, &file_path).await {
        Ok(peaks) => {
            let json = serde_json::to_string(&peaks).unwrap_or_else(|_| "[]".into());
            let waveform_val = serde_json::to_value(&peaks).unwrap_or(Value::Null);
            let db2 = match get_db(&state) {
                Some(d) => d,
                None => return setup_required_response(),
            };
            let id_clone2 = id.clone();
            let len = peaks.len() as i64;
            let dur = track.duration;
            let json_save = json.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let conn = db2.lock().unwrap_or_else(|p| p.into_inner());
                boogiebox_db::playback::save_track_waveform(&conn, &id_clone2, len, dur, &json_save)
            })
            .await;
            (
                StatusCode::OK,
                Json(WaveformResponse {
                    status: "ready".into(),
                    waveform: Some(waveform_val),
                    error: None,
                }),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(WaveformResponse {
                status: "error".into(),
                waveform: None,
                error: Some(e),
            }),
        )
            .into_response(),
    }
}

async fn track_eq_profile_handler(
    _user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::playback::get_track_eq_profile(&conn, &id)
    })
    .await;

    match result {
        Ok(Ok(profile)) => (StatusCode::OK, Json(profile)).into_response(),
        _ => internal_error(),
    }
}

// -- Saved EQ (per user, per song or album) ----------------------------------------

use boogiebox_db::{
    music::coerce_entity_id,
    saved_eq::{self, Scope},
};

fn bad_request(message: String) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(ErrorResponse {
            error: message,
            setup_required: None,
        }),
    )
        .into_response()
}

fn not_found(what: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(ErrorResponse {
            error: format!("{what} not found"),
            setup_required: None,
        }),
    )
        .into_response()
}

fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Track => "Track",
        Scope::Album => "Album",
    }
}

/// The curve the signed-in user saved for this song, or for its album.
async fn track_saved_eq_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return setup_required_response();
    };
    let track_id = coerce_entity_id(&id);
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        saved_eq::saved_eq_for_track(&conn, &user.id, &track_id)
    })
    .await;
    match result {
        Ok(Ok(Some(view))) => (StatusCode::OK, Json(view)).into_response(),
        Ok(Ok(None)) => not_found("Track"),
        _ => internal_error(),
    }
}

async fn save_curve(
    state: SharedState,
    user: AuthenticatedUser,
    scope: Scope,
    id: String,
    body: Value,
) -> Response {
    let bands = match saved_eq::validate_bands(body.get("bands").unwrap_or(&Value::Null)) {
        Ok(bands) => bands,
        Err(message) => return bad_request(message),
    };
    let Some(db) = get_db(&state) else {
        return setup_required_response();
    };
    let entity_id = coerce_entity_id(&id);
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        saved_eq::save(&conn, &user.id, scope, &entity_id, &bands)
    })
    .await;
    match result {
        Ok(Ok(true)) => (StatusCode::OK, Json(OkResponse { ok: true })).into_response(),
        Ok(Ok(false)) => not_found(scope_name(scope)),
        _ => internal_error(),
    }
}

async fn remove_curve(
    state: SharedState,
    user: AuthenticatedUser,
    scope: Scope,
    id: String,
) -> Response {
    let Some(db) = get_db(&state) else {
        return setup_required_response();
    };
    let entity_id = coerce_entity_id(&id);
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        saved_eq::remove(&conn, &user.id, scope, &entity_id)
    })
    .await;
    match result {
        Ok(Ok(true)) => (StatusCode::OK, Json(OkResponse { ok: true })).into_response(),
        Ok(Ok(false)) => not_found(scope_name(scope)),
        _ => internal_error(),
    }
}

async fn save_track_eq_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    save_curve(state, user, Scope::Track, id, body).await
}

async fn remove_track_eq_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> Response {
    remove_curve(state, user, Scope::Track, id).await
}

async fn save_album_eq_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> Response {
    save_curve(state, user, Scope::Album, id, body).await
}

async fn remove_album_eq_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> Response {
    remove_curve(state, user, Scope::Album, id).await
}

use crate::auth::AdminUser;

async fn waveform_map_status_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::playback::get_waveform_map_status(&conn)
    })
    .await;

    match result {
        Ok(Ok(status)) => (StatusCode::OK, Json(status)).into_response(),
        _ => internal_error(),
    }
}

async fn waveform_map_run_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    match waveform_map::run_waveform_map_batch(db, "manual").await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                error,
                setup_required: None,
            }),
        )
            .into_response(),
    }
}

async fn bpm_status_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::playback::get_bpm_analysis_status(&conn)
    })
    .await;

    match result {
        Ok(Ok(mut status)) => {
            status.active_run =
                bpm_analysis::active_run().map(|run| boogiebox_db::playback::BpmActiveRun {
                    processed: run.processed,
                    analyzed: run.analyzed,
                    skipped: run.skipped,
                    errors: run.errors,
                });
            status.in_progress = status.active_run.is_some();
            (StatusCode::OK, Json(status)).into_response()
        }
        _ => internal_error(),
    }
}

async fn bpm_run_handler(State(state): State<SharedState>, _admin: AdminUser) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    match bpm_analysis::run_bpm_analysis_batch(db, "manual").await {
        Ok(result) => (StatusCode::OK, Json(result)).into_response(),
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                error,
                setup_required: None,
            }),
        )
            .into_response(),
    }
}

// -- Helpers -------------------------------------------------------------------

fn get_db(state: &SharedState) -> Option<DbPool> {
    state.read().unwrap_or_else(|p| p.into_inner()).db.clone()
}

fn setup_required_response() -> axum::response::Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(ErrorResponse {
            error: "Database not configured".into(),
            setup_required: Some(true),
        }),
    )
        .into_response()
}

fn internal_error() -> axum::response::Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorResponse {
            error: "Internal server error".into(),
            setup_required: None,
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    #[test]
    fn valid_day_accepts_only_yyyy_mm_dd() {
        assert_eq!(super::valid_day(Some(" 2026-12-13 ")), Some("2026-12-13"));
        assert_eq!(super::valid_day(Some("2026-1-13")), None);
        assert_eq!(super::valid_day(Some("2026/12/13")), None);
        assert_eq!(super::valid_day(Some("2026-12-13'")), None);
        assert_eq!(super::valid_day(None), None);
    }

    use crate::test_support::{
        json_body, new_test_app_with_pool, seed_admin_session, seed_user_session, send, send_full,
    };
    use crate::DbPool;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use rusqlite::params;
    use tower::ServiceExt;
    use uuid::Uuid;

    /// Seeds one library/artist/album/track whose file lives on real disk with real
    /// bytes and a `.mp3` extension, so `stream_track_handler` takes the native-file
    /// streaming path (no ffmpeg transcode spawn — see `ffmpeg::needs_audio_transcode`
    /// / the accepted-gap note in wip/server-rust-coverage-gap-plan.md).
    fn seed_streamable_track(pool: &DbPool) -> (String, std::path::PathBuf) {
        let conn = pool.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("playback-route-test-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let track_path = dir.join("track.mp3");
        std::fs::write(&track_path, b"fake mp3 bytes for streaming tests").unwrap();

        let library_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO libraries(id, path, name) VALUES (?, ?, 'Lib')",
            params![library_id, dir.to_string_lossy()],
        )
        .unwrap();
        let artist_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO artists(id, name) VALUES (?, 'Artist')",
            params![artist_id],
        )
        .unwrap();
        let album_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO albums(id, title, artist_id) VALUES (?, 'Album', ?)",
            params![album_id, artist_id],
        )
        .unwrap();
        let track_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path) \
             VALUES (?, ?, ?, ?, 'Track', ?)",
            params![
                track_id,
                library_id,
                artist_id,
                album_id,
                track_path.to_string_lossy()
            ],
        )
        .unwrap();
        (track_id, track_path)
    }

    #[tokio::test]
    async fn stream_track_serves_full_file_and_404s_for_missing_track() {
        let (app, pool) = new_test_app_with_pool("playback-stream");
        let cookie = seed_user_session(&pool, "u1");
        let (track_id, _path) = seed_streamable_track(&pool);

        let (status, body) = send(
            app.clone(),
            Request::builder()
                .uri(format!("/api/tracks/{track_id}/stream"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, b"fake mp3 bytes for streaming tests");

        let (missing_status, _) = send(
            app,
            Request::builder()
                .uri("/api/tracks/does-not-exist/stream")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(missing_status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn stream_track_requires_a_session() {
        let (app, pool) = new_test_app_with_pool("playback-stream-auth");
        let (track_id, _path) = seed_streamable_track(&pool);

        let (status, body) = send(
            app,
            Request::builder()
                .uri(format!("/api/tracks/{track_id}/stream"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_ne!(body, b"fake mp3 bytes for streaming tests");
    }

    #[tokio::test]
    async fn stream_track_works_for_user_without_pin_after_login() {
        let (app, pool) = new_test_app_with_pool("playback-stream-no-pin");
        let (track_id, _path) = seed_streamable_track(&pool);
        pool.lock()
            .unwrap()
            .execute(
                "INSERT INTO users(id, username, role, pin_hash) VALUES ('np', 'nopin', 'user', NULL)",
                [],
            )
            .unwrap();

        let (login_status, login_headers, _) = send_full(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/auth/login")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"userId":"np","pin":""}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(login_status, StatusCode::OK);
        let cookie = login_headers
            .get(axum::http::header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .expect("login sets bb_session cookie")
            .to_owned();

        let (status, body) = send(
            app,
            Request::builder()
                .uri(format!("/api/tracks/{track_id}/stream"))
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, b"fake mp3 bytes for streaming tests");
    }

    #[tokio::test]
    async fn stream_track_supports_byte_ranges_and_conditional_requests() {
        let (app, pool) = new_test_app_with_pool("playback-stream-range");
        let cookie = seed_user_session(&pool, "u1");
        let (track_id, _path) = seed_streamable_track(&pool);

        let (range_status, range_body) = send(
            app.clone(),
            Request::builder()
                .uri(format!("/api/tracks/{track_id}/stream"))
                .header("cookie", cookie.clone())
                .header("range", "bytes=0-3")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(range_status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(range_body, b"fake");

        let (full_status, full_resp_headers) = {
            let resp = axum::Router::clone(&app)
                .oneshot(
                    Request::builder()
                        .uri(format!("/api/tracks/{track_id}/stream"))
                        .header("cookie", cookie.clone())
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            (resp.status(), resp.headers().clone())
        };
        assert_eq!(full_status, StatusCode::OK);
        let etag = full_resp_headers
            .get(axum::http::header::ETAG)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();

        let not_modified = axum::Router::clone(&app)
            .oneshot(
                Request::builder()
                    .uri(format!("/api/tracks/{track_id}/stream"))
                    .header("cookie", cookie)
                    .header("if-none-match", etag)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);
    }

    #[test]
    fn played_params_name_the_desktop_engine() {
        use crate::plays;
        let p = |output: Option<&str>, client: Option<&str>| {
            super::PlayedParams {
                output: output.map(str::to_owned),
                client: client.map(str::to_owned),
            }
            .player()
        };
        assert_eq!(
            p(None, None),
            (plays::PlaySource::Web, plays::WEB_CLIENT.to_owned())
        );
        assert_eq!(
            p(None, Some("PC")),
            (plays::PlaySource::Web, plays::WEB_CLIENT.to_owned())
        );
        assert_eq!(
            p(Some("native"), Some(" STUDIO-PC ")),
            (plays::PlaySource::Desktop, "STUDIO-PC".to_owned())
        );
        assert_eq!(
            p(Some("native"), Some("")),
            (plays::PlaySource::Desktop, "Desktop app".to_owned())
        );
    }

    #[tokio::test]
    async fn track_played_increments_count_and_history_and_404s_for_missing() {
        let (app, pool) = new_test_app_with_pool("playback-played");
        let cookie = seed_user_session(&pool, "u1");
        let (track_id, _path) = seed_streamable_track(&pool);

        let (status, body) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!("/api/tracks/{track_id}/played"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json_body(&body)["ok"], true);

        let (history_status, history_body) = send(
            app.clone(),
            Request::builder()
                .uri("/api/user/history")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(history_status, StatusCode::OK);
        assert_eq!(json_body(&history_body).as_array().unwrap().len(), 1);

        let (listening_status, listening_body) = send(
            app.clone(),
            Request::builder()
                .uri("/api/user/listening?tz_offset_minutes=0&from_day=2000-01-01")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(listening_status, StatusCode::OK);
        let listening = json_body(&listening_body);
        assert_eq!(listening["days"].as_array().unwrap().len(), 1);
        assert_eq!(listening["days"][0]["plays"], 1);
        assert!(listening["top_artist"].is_object() || listening["top_artist"].is_null());

        let (bad_day_status, bad_day_body) = send(
            app.clone(),
            Request::builder()
                .uri("/api/user/listening?from_day=2000-01-01'--")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(bad_day_status, StatusCode::OK);
        assert!(json_body(&bad_day_body)["top_artist"].is_null());

        let (missing_status, _) = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/tracks/does-not-exist/played")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(missing_status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn track_lyrics_returns_cached_value_and_404s_for_missing_track_without_network() {
        let (app, pool) = new_test_app_with_pool("playback-lyrics");
        let (track_id, _path) = seed_streamable_track(&pool);
        let cookie = seed_user_session(&pool, "user-1");

        pool.lock()
            .unwrap()
            .execute(
                "INSERT INTO lyrics_cache(track_id, artist, title, lyrics, source) \
                 VALUES (?, 'Artist', 'Track', 'la la la', 'lrclib')",
                params![track_id],
            )
            .unwrap();

        let (status, body) = send(
            app.clone(),
            Request::builder()
                .uri(format!("/api/tracks/{track_id}/lyrics"))
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json_body(&body)["lyrics"], "la la la");

        // A track that doesn't exist at all returns 404 immediately (no cache to check,
        // no network fetch attempted) — this is the only lyrics path safe to exercise
        // without a live LRCLIB/lyrics.ovh call (see accepted gaps in the coverage plan).
        let (missing_status, _) = send(
            app,
            Request::builder()
                .uri("/api/tracks/does-not-exist/lyrics")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(missing_status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn track_waveform_reports_missing_then_ready_after_saving() {
        let (app, pool) = new_test_app_with_pool("playback-waveform");
        let (track_id, _path) = seed_streamable_track(&pool);
        let cookie = seed_user_session(&pool, "user-1");
        // Fresh DBs seed waveformGenerateOnMissing=true (see seed_default_settings in
        // boogiebox-db/lib.rs); disable it so the "missing" branch is deterministic and
        // doesn't fire a background ffmpeg waveform-generation spawn.
        pool.lock()
            .unwrap()
            .execute(
                "UPDATE settings SET value='false' WHERE key='waveformGenerateOnMissing'",
                [],
            )
            .unwrap();

        let (missing_status, missing_body) = send(
            app.clone(),
            Request::builder()
                .uri(format!("/api/tracks/{track_id}/waveform"))
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(missing_status, StatusCode::OK);
        assert_eq!(json_body(&missing_body)["status"], "missing");

        boogiebox_db::playback::save_track_waveform(
            &pool.lock().unwrap(),
            &track_id,
            3,
            Some(1.5),
            "[1,2,3]",
        )
        .unwrap();

        let (ready_status, ready_body) = send(
            app,
            Request::builder()
                .uri(format!("/api/tracks/{track_id}/waveform"))
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(ready_status, StatusCode::OK);
        assert_eq!(json_body(&ready_body)["status"], "ready");
    }

    #[tokio::test]
    async fn track_waveform_generate_404s_when_track_or_file_is_missing() {
        let (app, pool) = new_test_app_with_pool("playback-waveform-generate");
        let (track_id, path) = seed_streamable_track(&pool);
        let cookie = seed_user_session(&pool, "user-1");
        std::fs::remove_file(&path).unwrap();

        let (missing_file_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!("/api/tracks/{track_id}/waveform/generate"))
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(missing_file_status, StatusCode::NOT_FOUND);

        let (missing_track_status, _) = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/tracks/does-not-exist/waveform/generate")
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(missing_track_status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn track_eq_profile_returns_default_for_seeded_track() {
        let (app, pool) = new_test_app_with_pool("playback-eq-profile");
        let (track_id, _path) = seed_streamable_track(&pool);
        let cookie = seed_user_session(&pool, "user-1");
        let (status, body) = send(
            app,
            Request::builder()
                .uri(format!("/api/tracks/{track_id}/eq-profile"))
                .header("cookie", &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json_body(&body)["eqProfile"], "Manual");
    }

    #[tokio::test]
    async fn saved_eq_routes_save_read_and_remove_per_user() {
        let (app, pool) = new_test_app_with_pool("playback-saved-eq");
        let (track_id, _path) = seed_streamable_track(&pool);
        let album_id: String = pool
            .lock()
            .unwrap()
            .query_row(
                "SELECT album_id FROM tracks WHERE id = ?",
                [&track_id],
                |r| r.get(0),
            )
            .unwrap();
        let alice = seed_user_session(&pool, "alice");
        let bob = seed_user_session(&pool, "bob");
        let bands = |gain: f64| {
            serde_json::json!((1..=7).map(|i| serde_json::json!({
                "id": format!("b{i}"), "label": format!("Band {i}"), "enabled": true, "type": "peaking",
                "frequencyHz": 100 * i, "gainDb": gain, "q": 1.0,
            })).collect::<Vec<_>>())
        };
        let call = |method: &str, uri: String, cookie: &str, body: Option<serde_json::Value>| {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header("cookie", cookie);
            if body.is_some() {
                req = req.header("content-type", "application/json");
            }
            req.body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
                .unwrap()
        };
        let track_uri = format!("/api/tracks/{track_id}/saved-eq");
        let album_uri = format!("/api/albums/{album_id}/saved-eq");

        let (status, body) = send(app.clone(), call("GET", track_uri.clone(), &alice, None)).await;
        assert_eq!(status, StatusCode::OK);
        let view = json_body(&body);
        assert_eq!(view["scope"], serde_json::Value::Null);
        assert_eq!(view["albumId"], album_id);

        let (status, _) = send(
            app.clone(),
            call(
                "PUT",
                album_uri.clone(),
                &alice,
                Some(serde_json::json!({ "bands": bands(2.0) })),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send(
            app.clone(),
            call(
                "PUT",
                track_uri.clone(),
                &alice,
                Some(serde_json::json!({ "bands": bands(-3.0) })),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (_, body) = send(app.clone(), call("GET", track_uri.clone(), &alice, None)).await;
        let view = json_body(&body);
        assert_eq!(view["scope"], "track");
        assert_eq!(view["bands"][0]["gainDb"], -3.0);
        assert_eq!(
            (view["hasTrack"].clone(), view["hasAlbum"].clone()),
            (true.into(), true.into())
        );

        // Bob has none of Alice's curves.
        let (_, body) = send(app.clone(), call("GET", track_uri.clone(), &bob, None)).await;
        assert_eq!(json_body(&body)["scope"], serde_json::Value::Null);

        let (status, _) = send(app.clone(), call("DELETE", track_uri.clone(), &alice, None)).await;
        assert_eq!(status, StatusCode::OK);
        let (_, body) = send(app.clone(), call("GET", track_uri.clone(), &alice, None)).await;
        assert_eq!(json_body(&body)["scope"], "album");

        // Bad bands, unknown ids and no session.
        let mut wrong = bands(0.0);
        wrong[0]["gainDb"] = serde_json::json!(40);
        let (status, body) = send(
            app.clone(),
            call(
                "PUT",
                track_uri.clone(),
                &alice,
                Some(serde_json::json!({ "bands": wrong })),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(json_body(&body)["error"], "band 1 gain is out of range");
        let (status, _) = send(
            app.clone(),
            call(
                "PUT",
                track_uri.clone(),
                &alice,
                Some(serde_json::json!({})),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        for (method, uri) in [
            ("GET", "/api/tracks/nope/saved-eq"),
            ("DELETE", "/api/tracks/nope/saved-eq"),
            ("DELETE", "/api/albums/nope/saved-eq"),
        ] {
            let (status, _) = send(app.clone(), call(method, uri.into(), &alice, None)).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}");
        }
        let (status, _) = send(
            app.clone(),
            call(
                "PUT",
                "/api/albums/nope/saved-eq".into(),
                &alice,
                Some(serde_json::json!({ "bands": bands(1.0) })),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(
            app,
            Request::builder()
                .uri(track_uri)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn waveform_map_and_bpm_admin_routes_are_reachable_on_an_empty_library() {
        let (app, pool) = new_test_app_with_pool("playback-admin-batches");
        let cookie = seed_admin_session(&pool, "admin1");

        for (method, path) in [
            ("GET", "/api/waveforms/map/status"),
            ("POST", "/api/waveforms/map/run"),
            ("GET", "/api/bpm/status"),
            ("POST", "/api/bpm/run"),
        ] {
            let (status, _) = send(
                app.clone(),
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header("cookie", cookie.clone())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{method} {path}");
        }

        let (forbidden_status, _) = send(
            app,
            Request::builder()
                .uri("/api/waveforms/map/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(forbidden_status, StatusCode::UNAUTHORIZED);
    }
}
