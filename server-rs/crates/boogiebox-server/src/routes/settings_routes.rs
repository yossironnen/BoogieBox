//! Defines Rust API routes for Settings Routes server behavior.

use axum::{extract::State, http::StatusCode, response::IntoResponse, routing::get, Json, Router};
use serde_json::Value;
use std::collections::HashMap;

use crate::{
    auth::{AdminUser, AuthenticatedUser},
    settings::{
        normalize_settings_payload, validate_user_setting_value, ALLOWED_USER_SETTING_KEYS,
        PLAYBACK_SETTINGS_KEYS, USER_SETTING_MAX_VALUE_LEN,
    },
    DbPool, ErrorResponse, OkResponse, SharedState,
};

// -- Router --------------------------------------------------------------------

/// Documents the Settings Router public API surface.
pub fn settings_router(state: SharedState) -> Router {
    Router::new()
        .route(
            "/api/settings",
            get(get_settings_handler).put(put_settings_handler),
        )
        .route("/api/playback-settings", get(playback_settings_handler))
        .route(
            "/api/user/settings",
            get(get_user_settings_handler).put(put_user_settings_handler),
        )
        .with_state(state)
}

// -- Handlers ------------------------------------------------------------------

async fn get_settings_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::get_all_settings(&conn)
    })
    .await;

    match result {
        Ok(Ok(map)) => (StatusCode::OK, Json(map)).into_response(),
        _ => internal_error(),
    }
}

/// Settings that add or reorder metadata sources (ADR-0016).
const SOURCE_KEYS: &[&str] = &[
    "discogsToken",
    "spotifyClientId",
    "spotifyClientSecret",
    "radioKeylessProviders",
    "metadataProviderOrder",
];

#[derive(Debug, PartialEq, Eq)]
enum SourcesChange {
    None,
    /// Album details may be found now (Spotify gives no covers).
    Details,
    /// Album details and covers may be found now.
    WithCovers,
}

/// Whether saving `validated` sets up, turns on or reorders a metadata source. Clearing a key or turning the
/// free sources off finds nothing new.
fn metadata_sources_change(
    conn: &rusqlite::Connection,
    validated: &HashMap<String, String>,
) -> SourcesChange {
    let mut change = SourcesChange::None;
    for key in SOURCE_KEYS {
        let Some(value) = validated.get(*key) else {
            continue;
        };
        let before = boogiebox_db::artwork::get_setting(conn, key).unwrap_or_default();
        let adds = match *key {
            "radioKeylessProviders" => value == "true",
            "metadataProviderOrder" => true,
            _ => !value.trim().is_empty(),
        };
        if before.trim() == value.trim() || !adds {
            continue;
        }
        if key.starts_with("spotify") {
            if change == SourcesChange::None {
                change = SourcesChange::Details;
            }
        } else {
            change = SourcesChange::WithCovers;
        }
    }
    change
}

/// Albums the background pass checked without getting everything are due again, and when covers may be found
/// now every library gets a cover sweep (it skips albums that already have one).
fn retry_metadata_after_source_change(
    conn: &rusqlite::Connection,
    covers: bool,
) -> rusqlite::Result<()> {
    let due = boogiebox_db::album_details::retry_after_source_change(conn)?;
    tracing::info!("metadata sources changed: {due} albums are due for another look");
    if covers {
        let libraries: Vec<String> = conn
            .prepare("SELECT id FROM libraries")?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for library in libraries {
            if let Err(error) = boogiebox_db::jobs::enqueue_post_scan_job(
                conn,
                &library,
                "cache_album_images",
                None,
            ) {
                tracing::warn!("metadata sources changed: could not queue a cover sweep: {error}");
            }
        }
    }
    Ok(())
}

async fn put_settings_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    // Convert JSON values to strings (settings are stored as TEXT)
    let str_map: HashMap<String, String> = payload
        .into_iter()
        .map(|(k, v)| {
            let s = match &v {
                Value::String(s) => s.clone(),
                other => other.to_string().trim_matches('"').to_owned(),
            };
            (k, s)
        })
        .collect();

    let validated = match normalize_settings_payload(&str_map) {
        Ok(m) => m,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse {
                    error: e,
                    setup_required: None,
                }),
            )
                .into_response();
        }
    };

    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    const DLNA_KEYS: &[&str] = &[
        "dlnaEnabled",
        "dlnaFriendlyName",
        "dlnaPort",
        "dlnaMediaMode",
    ];
    let dlna_changed = validated.keys().any(|k| DLNA_KEYS.contains(&k.as_str()));
    // remotePollMs / remoteReleaseStopsRenderer are read per session; only discovery settings need a restart.
    const REMOTE_RESTART_KEYS: &[&str] = &["remotePlaybackEnabled", "remoteInterfaceIp"];
    let remote_changed = validated
        .keys()
        .any(|k| REMOTE_RESTART_KEYS.contains(&k.as_str()));
    let scan_debug_toggle = validated
        .get("scanDebugLoggingEnabled")
        .map(|v| v == "true");
    let deep_debug_toggle = validated
        .get("deepmixDebugLoggingEnabled")
        .map(|v| v == "true");
    let jukebox_off = validated
        .get(crate::jukebox::SETTING)
        .is_some_and(|v| v != "true");
    let subsonic_changed = validated.keys().any(|k| k.starts_with("subsonic"));

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let sources = metadata_sources_change(&conn, &validated);
        for (key, value) in &validated {
            boogiebox_db::upsert_setting(&conn, key, value)?;
        }
        if sources != SourcesChange::None {
            retry_metadata_after_source_change(&conn, sources == SourcesChange::WithCovers)?;
        }
        Ok::<_, rusqlite::Error>(sources != SourcesChange::None)
    })
    .await;

    match result {
        Ok(Ok(sources_changed)) => {
            if sources_changed {
                crate::radio_metadata::wake();
            }
            if let Some(enabled) = scan_debug_toggle {
                crate::logging::set_scan_debug_enabled(enabled);
            }
            if let Some(enabled) = deep_debug_toggle {
                crate::logging::set_deep_debug_enabled(enabled);
            }
            if subsonic_changed {
                state
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .subsonic
                    .invalidate_settings();
            }
            if jukebox_off {
                let jukebox = state
                    .read()
                    .unwrap_or_else(|p| p.into_inner())
                    .jukebox
                    .clone();
                jukebox.end_all();
            }
            if remote_changed {
                let (remote, remote_db, cancel) = {
                    let s = state.read().unwrap_or_else(|p| p.into_inner());
                    (s.remote.clone(), s.db.clone(), s.worker_cancel.clone())
                };
                if let Some(remote_db) = remote_db {
                    crate::remote::start_in_background(remote, remote_db, cancel);
                }
            }
            if dlna_changed {
                let (dlna_manager, dlna_db) = {
                    let s = state.read().unwrap_or_else(|p| p.into_inner());
                    (s.dlna_manager.clone(), s.db.clone())
                };
                if let Some(dlna_db) = dlna_db {
                    tokio::spawn(crate::dlna::restart_dlna(dlna_manager, dlna_db));
                }
            }
            (StatusCode::OK, Json(OkResponse { ok: true })).into_response()
        }
        _ => internal_error(),
    }
}

async fn playback_settings_handler(State(state): State<SharedState>) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::get_settings_by_keys(&conn, PLAYBACK_SETTINGS_KEYS)
    })
    .await;

    match result {
        Ok(Ok(map)) => {
            let mut public = HashMap::new();
            public.insert(
                "transcodeQuality".to_string(),
                map.get("transcodeQuality")
                    .cloned()
                    .unwrap_or_else(|| "high".into()),
            );
            public.insert(
                "replayGainEnabled".to_string(),
                map.get("replayGainEnabled")
                    .cloned()
                    .unwrap_or_else(|| "false".into()),
            );
            // Lets every user see whether Play On speakers are levelled (an admin choice).
            public.insert(
                "loudnessPlayOnMode".to_string(),
                map.get("loudnessPlayOnMode")
                    .cloned()
                    .unwrap_or_else(|| "off".into()),
            );
            public.insert(
                "vinylMode".to_string(),
                map.get("vinylMode")
                    .cloned()
                    .unwrap_or_else(|| "standard".into()),
            );
            (StatusCode::OK, Json(public)).into_response()
        }
        _ => internal_error(),
    }
}

async fn get_user_settings_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::get_user_settings(&conn, &user.id)
    })
    .await;

    match result {
        Ok(Ok(map)) => (StatusCode::OK, Json(map)).into_response(),
        _ => internal_error(),
    }
}

async fn put_user_settings_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    // Validate allowed keys and value length before writing
    for (key, val) in &payload {
        if !ALLOWED_USER_SETTING_KEYS.contains(&key.as_str()) {
            // Silently skip unknown keys (matches Node behavior)
            continue;
        }
        let v_str = match val {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        if v_str.len() > USER_SETTING_MAX_VALUE_LEN {
            return (
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse {
                    error: format!("Value too long for key: {key}"),
                    setup_required: None,
                }),
            )
                .into_response();
        }
        if let Err(error) = validate_user_setting_value(key, &v_str) {
            return (
                StatusCode::BAD_REQUEST,
                Json(ErrorResponse {
                    error,
                    setup_required: None,
                }),
            )
                .into_response();
        }
    }

    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required_response(),
    };

    let user_id = user.id.clone();
    let payload_clone: Vec<(String, String)> = payload
        .into_iter()
        .filter(|(k, _)| ALLOWED_USER_SETTING_KEYS.contains(&k.as_str()))
        .map(|(k, v)| {
            let s = match &v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            (k, s)
        })
        .collect();

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        for (key, value) in &payload_clone {
            boogiebox_db::upsert_user_setting(&conn, &user_id, key, value)?;
        }
        Ok::<_, rusqlite::Error>(())
    })
    .await;

    match result {
        Ok(Ok(())) => (StatusCode::OK, Json(OkResponse { ok: true })).into_response(),
        _ => internal_error(),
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
    use crate::test_support::{
        json_body, new_test_app_with_pool, seed_admin_session, seed_user_session, send,
    };
    use axum::body::Body;
    use axum::http::{Request, StatusCode};

    #[test]
    fn setting_up_a_source_makes_incomplete_albums_due_and_queues_a_cover_sweep() {
        use super::{metadata_sources_change, retry_metadata_after_source_change, SourcesChange};
        use std::collections::HashMap;
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        boogiebox_db::initialize_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO libraries(id, path, name) VALUES ('lib', 'C:/m', 'Lib');
             INSERT INTO settings(key, value) VALUES ('discogsToken', 'old')
               ON CONFLICT(key) DO UPDATE SET value = excluded.value;
             INSERT INTO settings(key, value) VALUES ('radioKeylessProviders', 'false')
               ON CONFLICT(key) DO UPDATE SET value = excluded.value;",
        )
        .unwrap();
        let change = |pairs: &[(&str, &str)]| {
            let map: HashMap<String, String> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            metadata_sources_change(&conn, &map)
        };
        assert_eq!(
            change(&[("discogsToken", "new")]),
            SourcesChange::WithCovers
        );
        assert_eq!(
            change(&[("discogsToken", "old")]),
            SourcesChange::None,
            "saved again unchanged"
        );
        assert_eq!(
            change(&[("discogsToken", "")]),
            SourcesChange::None,
            "a cleared key finds nothing"
        );
        assert_eq!(change(&[("spotifyClientId", "id")]), SourcesChange::Details);
        assert_eq!(
            change(&[("radioKeylessProviders", "true")]),
            SourcesChange::WithCovers
        );
        assert_eq!(change(&[("lyricsEnabled", "true")]), SourcesChange::None);

        retry_metadata_after_source_change(&conn, true).unwrap();
        let sweeps: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM post_scan_jobs WHERE job_type = 'cache_album_images' AND library_id = 'lib'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sweeps, 1);
    }

    #[tokio::test]
    async fn get_settings_requires_admin() {
        let (app, pool) = new_test_app_with_pool("settings-admin-only");
        let user_cookie = seed_user_session(&pool, "u1");
        let (status, _) = send(
            app,
            Request::builder()
                .uri("/api/settings")
                .header("cookie", user_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn admin_can_get_and_put_settings() {
        let (app, pool) = new_test_app_with_pool("settings-admin");
        let admin_cookie = seed_admin_session(&pool, "admin1");

        let (get_status, body) = send(
            app.clone(),
            Request::builder()
                .uri("/api/settings")
                .header("cookie", admin_cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(get_status, StatusCode::OK);
        let json = json_body(&body);
        assert!(json.is_object());

        let (put_status, _) = send(
            app.clone(),
            Request::builder()
                .method("PUT")
                .uri("/api/settings")
                .header("cookie", admin_cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(r#"{"discogsToken":"abc123"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(put_status, StatusCode::OK);

        let (get2_status, body2) = send(
            app,
            Request::builder()
                .uri("/api/settings")
                .header("cookie", admin_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(get2_status, StatusCode::OK);
        let json2 = json_body(&body2);
        assert_eq!(json2["discogsToken"], "abc123");
    }

    #[tokio::test]
    async fn put_settings_rejects_invalid_payload() {
        let (app, pool) = new_test_app_with_pool("settings-invalid");
        let admin_cookie = seed_admin_session(&pool, "admin1");
        let (status, _) = send(
            app,
            Request::builder()
                .method("PUT")
                .uri("/api/settings")
                .header("cookie", admin_cookie)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"dlnaPort":"not-a-number"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn playback_settings_route_has_public_defaults_and_no_auth_required() {
        let (app, _pool) = new_test_app_with_pool("settings-playback");
        let (status, body) = send(
            app,
            Request::builder()
                .uri("/api/playback-settings")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let json = json_body(&body);
        assert_eq!(json["transcodeQuality"], "high");
        assert!(json.get("lastfmConfigured").is_none());
        assert_eq!(json["loudnessPlayOnMode"], "off");
    }

    #[tokio::test]
    async fn user_settings_round_trip_and_reject_bad_values() {
        let (app, pool) = new_test_app_with_pool("settings-user");
        let cookie = seed_user_session(&pool, "u1");

        let (put_status, _) = send(
            app.clone(),
            Request::builder()
                .method("PUT")
                .uri("/api/user/settings")
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"uiThemeMode":"dark","unknownKey":"ignored-not-error"}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(put_status, StatusCode::OK);

        let (get_status, body) = send(
            app.clone(),
            Request::builder()
                .uri("/api/user/settings")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(get_status, StatusCode::OK);
        let json = json_body(&body);
        assert_eq!(json["uiThemeMode"], "dark");
        assert!(json.get("unknownKey").is_none());

        let (bad_status, bad_body) = send(
            app,
            Request::builder()
                .method("PUT")
                .uri("/api/user/settings")
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"uiThemeMode":"neon"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(bad_status, StatusCode::BAD_REQUEST);
        let bad_json = json_body(&bad_body);
        assert!(bad_json["error"].as_str().unwrap().contains("uiThemeMode"));
    }

    #[tokio::test]
    async fn user_settings_accept_vintage_theme_and_reject_unknown_style() {
        let (app, pool) = new_test_app_with_pool("settings-user-vintage");
        let cookie = seed_user_session(&pool, "u1");

        let (put_status, _) = send(
            app.clone(),
            Request::builder()
                .method("PUT")
                .uri("/api/user/settings")
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"uiThemeMode":"vintage","uiVintageStyle":"recordshop"}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(put_status, StatusCode::OK);

        let (get_status, body) = send(
            app.clone(),
            Request::builder()
                .uri("/api/user/settings")
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(get_status, StatusCode::OK);
        let json = json_body(&body);
        assert_eq!(json["uiThemeMode"], "vintage");
        assert_eq!(json["uiVintageStyle"], "recordshop");

        let (bad_status, bad_body) = send(
            app,
            Request::builder()
                .method("PUT")
                .uri("/api/user/settings")
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"uiVintageStyle":"walnut"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(bad_status, StatusCode::BAD_REQUEST);
        let bad_json = json_body(&bad_body);
        assert!(bad_json["error"]
            .as_str()
            .unwrap()
            .contains("uiVintageStyle"));
    }

    #[tokio::test]
    async fn user_settings_require_authentication() {
        let (app, _pool) = new_test_app_with_pool("settings-user-auth");
        let (status, _) = send(
            app,
            Request::builder()
                .uri("/api/user/settings")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}
