//! The signed-in user's saved play queue for the web player (`wip/browser-queue-persistence-plan.md`). The
//! same queue Subsonic apps read and write with `getPlayQueue`/`savePlayQueue`.
//!
//! - `GET /api/play-queue`: `{ queue: null }` or the queue with entries that still exist; the current entry
//!   moves to the next one that exists when it is gone (position 0 then).
//! - `PUT /api/play-queue`: replaces the queue (`ids` empty = clear) and returns the new `revision`.
//! - `POST /api/play-queue/position`: current entry + position against a `revision`; `{ saved: false }` when
//!   another client changed the queue since. POST so a closing page can send it with `sendBeacon`.

use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use boogiebox_db::play_queue::{self, QueueEntry, SavedWebQueue, WebQueueSave};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{auth::AuthenticatedUser, ErrorResponse, SharedState};

/// Most ids one save may send (the server keeps the 1,000 around the current one).
const MAX_REQUEST_IDS: usize = 10_000;
/// Longest single entry id accepted.
const MAX_ID_CHARS: usize = 200;

pub fn play_queue_router(state: SharedState) -> Router {
    Router::new()
        .route("/api/play-queue", get(get_handler).put(save_handler))
        .route("/api/play-queue/position", post(position_handler))
        .with_state(state)
}

fn error(status: StatusCode, message: &str) -> Response {
    (
        status,
        Json(ErrorResponse {
            error: message.to_owned(),
            setup_required: None,
        }),
    )
        .into_response()
}

fn db(state: &SharedState) -> Option<crate::DbPool> {
    state.read().unwrap_or_else(|p| p.into_inner()).db.clone()
}

fn seconds_to_ms(seconds: f64) -> i64 {
    if seconds.is_finite() && seconds > 0.0 {
        (seconds * 1000.0).round().min(i64::MAX as f64) as i64
    } else {
        0
    }
}

// -- GET -------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EntryBody {
    /// Web id: track id, `boogiemix:<output id>` or `radio:<station id>`.
    id: String,
    kind: &'static str,
    /// The track row, for `kind: "track"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    track: Option<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QueueBody {
    entries: Vec<EntryBody>,
    current_index: Option<usize>,
    position_sec: f64,
    web_state: Option<Value>,
    revision: i64,
    /// `YYYY-MM-DD HH:MM:SS`, UTC.
    changed_at: String,
    changed_by: Option<String>,
    device_id: Option<String>,
}

#[derive(Serialize)]
struct GetBody {
    queue: Option<QueueBody>,
}

/// Keeps the entries that still exist; the current entry moves to the next existing one (or the last one
/// before it) when it is gone, and then the saved position no longer applies.
fn queue_body(saved: SavedWebQueue, resolved: Vec<Option<QueueEntry>>) -> QueueBody {
    let mut entries = Vec::new();
    let mut current_index = None;
    let mut current_moved = false;
    for (i, (stored_id, entry)) in saved.ids.iter().zip(resolved).enumerate() {
        let Some(entry) = entry else {
            if saved.current_idx == Some(i) {
                current_moved = true;
            }
            continue;
        };
        if saved.current_idx == Some(i) || (current_moved && current_index.is_none()) {
            current_index = Some(entries.len());
        }
        let (kind, track) = match entry {
            QueueEntry::Track(row) => ("track", Some(row)),
            QueueEntry::Mix(_) => ("mix", None),
            QueueEntry::Radio(_) => ("radio", None),
        };
        entries.push(EntryBody {
            id: play_queue::to_web_id(stored_id),
            kind,
            track,
        });
    }
    if current_moved && current_index.is_none() && !entries.is_empty() {
        current_index = Some(entries.len() - 1);
    }
    let position_ms = if current_moved || current_index.is_none() {
        0
    } else {
        saved.position_ms
    };
    QueueBody {
        entries,
        current_index,
        position_sec: position_ms as f64 / 1000.0,
        web_state: saved
            .web_state
            .as_deref()
            .and_then(|raw| serde_json::from_str(raw).ok()),
        revision: saved.revision,
        changed_at: saved.changed_at,
        changed_by: saved.changed_by,
        device_id: saved.device_id,
    }
}

async fn get_handler(State(state): State<SharedState>, user: AuthenticatedUser) -> Response {
    let Some(db) = db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not ready");
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let Some(saved) = play_queue::get_web_play_queue(&conn, &user.id)? else {
            return Ok(None);
        };
        let resolved = play_queue::resolve_entries(&conn, &user.id, &saved.ids)?;
        let kept: Option<Vec<String>> = resolved.iter().any(Option::is_none).then(|| {
            saved
                .ids
                .iter()
                .zip(&resolved)
                .filter(|(_, entry)| entry.is_some())
                .map(|(id, _)| id.clone())
                .collect()
        });
        let revision = saved.revision;
        let mut body = queue_body(saved, resolved);
        if let Some(kept) = kept {
            // Store what the page is given, so the positions it sends back point at the same entries.
            let position_ms = (body.position_sec * 1000.0).round() as i64;
            if let Some(next) = play_queue::store_cleaned_queue(
                &conn,
                &user.id,
                revision,
                &kept,
                body.current_index,
                position_ms,
            )? {
                body.revision = next;
            }
        }
        Ok::<_, rusqlite::Error>(Some(body))
    })
    .await;
    match result {
        Ok(Ok(queue)) => Json(GetBody { queue }).into_response(),
        _ => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not read the play queue",
        ),
    }
}

// -- PUT -------------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveBody {
    ids: Vec<String>,
    current_index: Option<usize>,
    #[serde(default)]
    position_sec: f64,
    #[serde(default)]
    web_state: Option<Value>,
    #[serde(default)]
    device_id: String,
    #[serde(default)]
    client: String,
}

#[derive(Serialize)]
struct RevisionBody {
    revision: i64,
}

async fn save_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Json(body): Json<SaveBody>,
) -> Response {
    if body.ids.len() > MAX_REQUEST_IDS {
        return error(StatusCode::BAD_REQUEST, "Too many queue entries");
    }
    if body
        .ids
        .iter()
        .any(|id| id.trim().is_empty() || id.chars().count() > MAX_ID_CHARS)
    {
        return error(StatusCode::BAD_REQUEST, "Invalid queue entry id");
    }
    if body.current_index.is_some_and(|i| i >= body.ids.len()) {
        return error(StatusCode::BAD_REQUEST, "currentIndex is outside the queue");
    }
    let Some(db) = db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not ready");
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let web_state = body
            .web_state
            .filter(|value| !value.is_null())
            .map(|value| value.to_string());
        play_queue::save_web_play_queue(
            &conn,
            &user.id,
            WebQueueSave {
                ids: &body.ids,
                current_idx: body.current_index,
                position_ms: seconds_to_ms(body.position_sec),
                web_state: web_state.as_deref(),
                device_id: &body.device_id,
                client: &body.client,
            },
        )
    })
    .await;
    match result {
        Ok(Ok(revision)) => Json(RevisionBody { revision }).into_response(),
        _ => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not save the play queue",
        ),
    }
}

// -- POST position ---------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PositionBody {
    revision: i64,
    current_index: usize,
    #[serde(default)]
    position_sec: f64,
    #[serde(default)]
    device_id: String,
    #[serde(default)]
    client: String,
}

#[derive(Serialize)]
struct SavedBody {
    saved: bool,
}

async fn position_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Json(body): Json<PositionBody>,
) -> Response {
    let Some(db) = db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not ready");
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        play_queue::save_play_queue_position(
            &conn,
            &user.id,
            body.revision,
            body.current_index,
            seconds_to_ms(body.position_sec),
            &body.device_id,
            &body.client,
        )
    })
    .await;
    match result {
        Ok(Ok(saved)) => Json(SavedBody { saved }).into_response(),
        _ => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not save the play position",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{json_body, new_test_app_with_pool, seed_user_session, send};
    use axum::{body::Body, http::Request};

    fn request(
        method: &str,
        uri: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> Request<Body> {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(cookie) = cookie {
            builder = builder.header("cookie", cookie);
        }
        match body {
            Some(body) => builder
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        }
    }

    fn seed(pool: &crate::DbPool) {
        pool.lock()
            .unwrap()
            .execute_batch(
                "INSERT INTO libraries(id, path, name) VALUES ('lib1', '/m', 'Music');
                 INSERT INTO tracks(id, library_id, title, file_path, duration)
                   VALUES ('t1', 'lib1', 'One', '/m/1.flac', 100), ('t2', 'lib1', 'Two', '/m/2.flac', 200),
                          ('t3', 'lib1', 'Three', '/m/3.flac', 300);
                 INSERT INTO internet_radio_stations(id, name, stream_url) VALUES ('s1', 'Station', 'http://radio/1');",
            )
            .unwrap();
    }

    #[tokio::test]
    async fn saves_restores_and_tracks_the_revision() {
        let (app, pool) = new_test_app_with_pool("play-queue-roundtrip");
        seed(&pool);
        let user = seed_user_session(&pool, "u1");

        let (status, body) = send(
            app.clone(),
            request("GET", "/api/play-queue", Some(&user), None),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(json_body(&body)["queue"].is_null());

        let save = serde_json::json!({
            "ids": ["t1", "radio:s1", "t2", "t1"],
            "currentIndex": 2,
            "positionSec": 61.5,
            "webState": { "shuffled": true, "repeatMode": "all" },
            "deviceId": "dev-a",
            "client": "BoogieBox web"
        });
        let (status, body) = send(
            app.clone(),
            request("PUT", "/api/play-queue", Some(&user), Some(save)),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json_body(&body)["revision"], 1);

        let (_, body) = send(
            app.clone(),
            request("GET", "/api/play-queue", Some(&user), None),
        )
        .await;
        let queue = &json_body(&body)["queue"];
        assert_eq!(queue["currentIndex"], 2);
        assert_eq!(queue["positionSec"], 61.5);
        assert_eq!(queue["revision"], 1);
        assert_eq!(queue["deviceId"], "dev-a");
        assert_eq!(queue["webState"]["repeatMode"], "all");
        let entries = queue["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0]["kind"], "track");
        assert_eq!(entries[0]["track"]["title"], "One");
        assert_eq!(entries[1]["kind"], "radio");
        assert_eq!(entries[1]["id"], "radio:s1");
        assert!(entries[1].get("track").is_none());

        // Position against the current revision is saved; a stale one is not.
        let position = |revision: i64, index: usize| serde_json::json!({ "revision": revision, "currentIndex": index, "positionSec": 9, "deviceId": "dev-b" });
        let (status, body) = send(
            app.clone(),
            request(
                "POST",
                "/api/play-queue/position",
                Some(&user),
                Some(position(1, 3)),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json_body(&body)["saved"], true);
        let (_, body) = send(
            app.clone(),
            request(
                "POST",
                "/api/play-queue/position",
                Some(&user),
                Some(position(7, 0)),
            ),
        )
        .await;
        assert_eq!(json_body(&body)["saved"], false);
        let (_, body) = send(
            app.clone(),
            request("GET", "/api/play-queue", Some(&user), None),
        )
        .await;
        let queue = &json_body(&body)["queue"];
        assert_eq!(
            (queue["currentIndex"].clone(), queue["positionSec"].clone()),
            (3.into(), 9.0.into())
        );
        assert_eq!(queue["deviceId"], "dev-b");

        // Clearing empties it.
        let clear = serde_json::json!({ "ids": [], "currentIndex": null, "deviceId": "dev-a" });
        let (_, body) = send(
            app.clone(),
            request("PUT", "/api/play-queue", Some(&user), Some(clear)),
        )
        .await;
        assert_eq!(json_body(&body)["revision"], 0);
        let (_, body) = send(app, request("GET", "/api/play-queue", Some(&user), None)).await;
        assert!(json_body(&body)["queue"].is_null());
    }

    #[tokio::test]
    async fn deleted_current_track_moves_to_the_next_one_from_the_start() {
        let (app, pool) = new_test_app_with_pool("play-queue-missing");
        seed(&pool);
        let user = seed_user_session(&pool, "u1");
        let save = serde_json::json!({ "ids": ["t1", "t2", "t3"], "currentIndex": 1, "positionSec": 50, "deviceId": "d" });
        send(
            app.clone(),
            request("PUT", "/api/play-queue", Some(&user), Some(save)),
        )
        .await;
        pool.lock()
            .unwrap()
            .execute("DELETE FROM tracks WHERE id = 't2'", [])
            .unwrap();
        let (_, body) = send(
            app.clone(),
            request("GET", "/api/play-queue", Some(&user), None),
        )
        .await;
        let queue = &json_body(&body)["queue"];
        assert_eq!(queue["entries"].as_array().unwrap().len(), 2);
        assert_eq!(queue["currentIndex"], 1);
        assert_eq!(queue["entries"][1]["id"], "t3");
        assert_eq!(queue["positionSec"], 0.0);

        // The last entry gone: the one before it becomes current.
        pool.lock()
            .unwrap()
            .execute("DELETE FROM tracks WHERE id = 't3'", [])
            .unwrap();
        let (_, body) = send(app, request("GET", "/api/play-queue", Some(&user), None)).await;
        let queue = &json_body(&body)["queue"];
        assert_eq!(queue["currentIndex"], 0);
        assert_eq!(queue["entries"][0]["id"], "t1");
    }

    #[tokio::test]
    async fn positions_after_a_deleted_entry_land_on_the_entry_the_page_shows() {
        let (app, pool) = new_test_app_with_pool("play-queue-shift");
        seed(&pool);
        let user = seed_user_session(&pool, "u1");
        let save = serde_json::json!({ "ids": ["t1", "t2", "t3"], "currentIndex": 2, "positionSec": 5, "deviceId": "d" });
        send(
            app.clone(),
            request("PUT", "/api/play-queue", Some(&user), Some(save)),
        )
        .await;
        pool.lock()
            .unwrap()
            .execute("DELETE FROM tracks WHERE id = 't1'", [])
            .unwrap();
        let (_, body) = send(
            app.clone(),
            request("GET", "/api/play-queue", Some(&user), None),
        )
        .await;
        let queue = &json_body(&body)["queue"];
        assert_eq!(queue["revision"], 2, "the cleaned queue is stored");
        assert_eq!(queue["currentIndex"], 1);
        assert_eq!(queue["positionSec"], 5.0);

        let position = serde_json::json!({ "revision": 2, "currentIndex": 1, "positionSec": 30, "deviceId": "d" });
        let (_, body) = send(
            app.clone(),
            request(
                "POST",
                "/api/play-queue/position",
                Some(&user),
                Some(position),
            ),
        )
        .await;
        assert_eq!(json_body(&body)["saved"], true);
        let (_, body) = send(app, request("GET", "/api/play-queue", Some(&user), None)).await;
        let queue = &json_body(&body)["queue"];
        assert_eq!(queue["revision"], 2);
        assert_eq!(
            queue["entries"][queue["currentIndex"].as_u64().unwrap() as usize]["id"],
            "t3"
        );
        assert_eq!(queue["positionSec"], 30.0);
    }

    #[tokio::test]
    async fn a_stale_revision_cannot_write_into_a_queue_saved_after_a_clear() {
        let (app, pool) = new_test_app_with_pool("play-queue-clear-revision");
        seed(&pool);
        let user = seed_user_session(&pool, "u1");
        let put = |ids: Value| {
            request(
                "PUT",
                "/api/play-queue",
                Some(&user),
                Some(serde_json::json!({
                    "ids": ids,
                    "currentIndex": if ids.as_array().unwrap().is_empty() { Value::Null } else { 0.into() },
                    "deviceId": "d"
                })),
            )
        };
        let (_, body) = send(app.clone(), put(serde_json::json!(["t1", "t2"]))).await;
        assert_eq!(json_body(&body)["revision"], 1);
        send(app.clone(), put(serde_json::json!([]))).await;
        let (_, body) = send(app.clone(), put(serde_json::json!(["t3", "t2"]))).await;
        assert_eq!(json_body(&body)["revision"], 3);

        let stale = serde_json::json!({ "revision": 1, "currentIndex": 1, "positionSec": 9, "deviceId": "old" });
        let (_, body) = send(
            app,
            request("POST", "/api/play-queue/position", Some(&user), Some(stale)),
        )
        .await;
        assert_eq!(json_body(&body)["saved"], false);
    }

    #[tokio::test]
    async fn rejects_bad_saves_and_needs_a_session() {
        let (app, pool) = new_test_app_with_pool("play-queue-invalid");
        let user = seed_user_session(&pool, "u1");
        for body in [
            serde_json::json!({ "ids": ["t1"], "currentIndex": 1 }),
            serde_json::json!({ "ids": [""], "currentIndex": 0 }),
            serde_json::json!({ "ids": ["x".repeat(201)], "currentIndex": 0 }),
        ] {
            let (status, _) = send(
                app.clone(),
                request("PUT", "/api/play-queue", Some(&user), Some(body)),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }
        let (status, _) = send(app.clone(), request("GET", "/api/play-queue", None, None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = send(
            app,
            request(
                "POST",
                "/api/play-queue/position",
                None,
                Some(serde_json::json!({ "revision": 1, "currentIndex": 0 })),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn seconds_convert_safely() {
        assert_eq!(seconds_to_ms(1.2345), 1235);
        assert_eq!(seconds_to_ms(-3.0), 0);
        assert_eq!(seconds_to_ms(f64::NAN), 0);
    }
}
