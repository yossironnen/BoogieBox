//! Admin review of combined artist names ("A feat. B") that older scans made and that carry user data:
//! list them, split one onto its main artist, or keep it as one artist. Also each library's switches for
//! credits from MusicBrainz and Discogs.

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use boogiebox_db::{
    credits::{self, provider, ReviewOutcome},
    music::coerce_entity_id,
};

use crate::{auth::AdminUser, DbPool, ErrorResponse, OkResponse, SharedState};

/// Routes under `/api/admin/artist-credits`.
pub fn artist_credit_router(state: SharedState) -> Router {
    Router::new()
        .route("/api/admin/artist-credits/review", get(list_review_handler))
        .route(
            "/api/admin/artist-credits/review/{id}/split",
            post(split_handler),
        )
        .route(
            "/api/admin/artist-credits/review/{id}/keep",
            post(keep_handler),
        )
        .route(
            "/api/admin/artist-credits/libraries/{id}",
            get(get_switches_handler).put(put_switches_handler),
        )
        .with_state(state)
}

/// A library's provider-credit switches (MusicBrainz exact ids, MusicBrainz search matches, Discogs).
async fn get_switches_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
    Path(id): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        provider::library_switches(&conn, &coerce_entity_id(&id))
    })
    .await;
    match result {
        Ok(Ok(Some(switches))) => (StatusCode::OK, Json(switches)).into_response(),
        Ok(Ok(None)) => error(StatusCode::NOT_FOUND, "Library not found"),
        _ => error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
}

/// Saves the switches; tracks with cached credits are re-linked at once.
async fn put_switches_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
    Path(id): Path<String>,
    Json(switches): Json<provider::LibrarySwitches>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        provider::set_library_switches(&conn, &coerce_entity_id(&id), switches)
            .map_err(|e| e.to_string())
    })
    .await;
    match result {
        Ok(Ok(true)) => (StatusCode::OK, Json(switches)).into_response(),
        Ok(Ok(false)) => error(StatusCode::NOT_FOUND, "Library not found"),
        Ok(Err(err)) => {
            tracing::error!("Saving credit lookup switches failed: {err}");
            error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
        }
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
}

fn get_db(state: &SharedState) -> Option<DbPool> {
    state.read().unwrap_or_else(|p| p.into_inner()).db.clone()
}

fn error(status: StatusCode, message: &str) -> Response {
    (
        status,
        Json(ErrorResponse {
            error: message.into(),
            setup_required: (status == StatusCode::SERVICE_UNAVAILABLE).then_some(true),
        }),
    )
        .into_response()
}

async fn list_review_handler(State(state): State<SharedState>, _admin: AdminUser) -> Response {
    let Some(db) = get_db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        credits::list_combined_artist_review(&conn)
    })
    .await;
    match result {
        Ok(Ok(items)) => (StatusCode::OK, Json(items)).into_response(),
        _ => error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
}

async fn split_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
    Path(id): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        credits::split_combined_artist(&conn, &coerce_entity_id(&id)).map_err(|e| e.to_string())
    })
    .await;
    outcome(result.map_err(|e| e.to_string()).and_then(|r| r))
}

async fn keep_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
    Path(id): Path<String>,
) -> Response {
    let Some(db) = get_db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        credits::keep_combined_artist(&conn, &coerce_entity_id(&id)).map_err(|e| e.to_string())
    })
    .await;
    outcome(result.map_err(|e| e.to_string()).and_then(|r| r))
}

fn outcome(result: Result<ReviewOutcome, String>) -> Response {
    match result {
        Ok(ReviewOutcome::Done) => (StatusCode::OK, Json(OkResponse { ok: true })).into_response(),
        Ok(ReviewOutcome::NotFound) => error(
            StatusCode::NOT_FOUND,
            "That artist isn't waiting for review",
        ),
        Err(err) => {
            tracing::error!("Artist credit review failed: {err}");
            error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error")
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::{
        json_body, new_test_app_with_pool, seed_admin_session, seed_user_session, send,
    };
    use axum::body::Body;
    use axum::http::{Request, StatusCode};

    fn admin_cookie(pool: &crate::DbPool) -> String {
        let admin_id: String = pool
            .lock()
            .unwrap()
            .query_row("SELECT id FROM users WHERE role='admin' LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        seed_admin_session(pool, &admin_id)
    }

    /// A combined artist with no tracks left and a rating on it.
    fn seed_rated_combined_artist(pool: &crate::DbPool) {
        let conn = pool.lock().unwrap();
        let admin_id: String = conn
            .query_row("SELECT id FROM users WHERE role='admin' LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        conn.execute(
            "INSERT INTO artists(id, name) VALUES('old-1', 'E feat. F')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO artist_ratings(user_id, artist_id, rating) VALUES(?1, 'old-1', 4)",
            [admin_id],
        )
        .unwrap();
    }

    fn get(uri: &str, cookie: &str) -> Request<Body> {
        Request::builder()
            .uri(uri)
            .header("cookie", cookie)
            .body(Body::empty())
            .unwrap()
    }

    fn post(uri: &str, cookie: &str) -> Request<Body> {
        Request::builder()
            .method("POST")
            .uri(uri)
            .header("cookie", cookie)
            .body(Body::empty())
            .unwrap()
    }

    #[tokio::test]
    async fn review_is_admin_only() {
        let (app, pool) = new_test_app_with_pool("credit-review-forbidden");
        let cookie = seed_user_session(&pool, "u1");
        let (status, _) = send(app, get("/api/admin/artist-credits/review", &cookie)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn review_lists_then_split_removes_the_combined_artist() {
        let (app, pool) = new_test_app_with_pool("credit-review-split");
        seed_rated_combined_artist(&pool);
        let cookie = admin_cookie(&pool);
        let (status, body) = send(
            app.clone(),
            get("/api/admin/artist-credits/review", &cookie),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let items = json_body(&body);
        assert_eq!(items[0]["name"], "E feat. F");
        assert_eq!(items[0]["creditedTo"][1]["role"], "featured");
        assert_eq!(items[0]["rating"], 4.0);

        let (status, _) = send(
            app.clone(),
            post("/api/admin/artist-credits/review/old-1/split", &cookie),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send(
            app.clone(),
            post("/api/admin/artist-credits/review/old-1/split", &cookie),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let main_rating: f64 = pool
            .lock()
            .unwrap()
            .query_row(
                "SELECT r.rating FROM artist_ratings r JOIN artists ar ON ar.id = r.artist_id
                 WHERE ar.name = 'E'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(main_rating, 4.0);
    }

    #[tokio::test]
    async fn library_switches_read_and_save_for_admins_only() {
        let (app, pool) = new_test_app_with_pool("credit-switches");
        pool.lock()
            .unwrap()
            .execute(
                "INSERT INTO libraries(id, name, path) VALUES('lib-1', 'Lib', '/music')",
                [],
            )
            .unwrap();
        let cookie = admin_cookie(&pool);
        let uri = "/api/admin/artist-credits/libraries/lib-1";
        let (status, body) = send(app.clone(), get(uri, &cookie)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            json_body(&body),
            serde_json::json!({"exact": true, "matched": false, "discogs": false})
        );
        let put = |cookie: &str| {
            Request::builder()
                .method("PUT")
                .uri(uri)
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"exact":true,"matched":true,"discogs":true}"#,
                ))
                .unwrap()
        };
        let user = seed_user_session(&pool, "u1");
        let (status, _) = send(app.clone(), put(&user)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = send(app.clone(), put(&cookie)).await;
        assert_eq!(status, StatusCode::OK);
        let (_, body) = send(app.clone(), get(uri, &cookie)).await;
        assert_eq!(json_body(&body)["discogs"], true);
        let (status, _) = send(
            app,
            get("/api/admin/artist-credits/libraries/missing", &cookie),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn keep_adds_the_name_to_the_never_split_list() {
        let (app, pool) = new_test_app_with_pool("credit-review-keep");
        seed_rated_combined_artist(&pool);
        let cookie = admin_cookie(&pool);
        let (status, _) = send(
            app,
            post("/api/admin/artist-credits/review/old-1/keep", &cookie),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let kept: i64 = pool
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM artist_split_exceptions WHERE name_normalized = 'e feat. f'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 1);
    }
}
