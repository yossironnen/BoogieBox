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
    credits::{self, provider, view, ReviewOutcome},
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
        .route(
            "/api/admin/artist-credits/rules",
            get(get_rules_handler).put(put_rules_handler),
        )
        .route("/api/admin/artist-credits/preview", post(preview_handler))
        .route("/api/admin/editions/preview", get(editions_preview_handler))
        .with_state(state)
}

/// Album editions (phase D0): which albums the edition scanner would split and group. Changes nothing.
async fn editions_preview_handler(State(state): State<SharedState>, _admin: AdminUser) -> Response {
    let Some(db) = get_db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    match tokio::task::spawn_blocking(move || {
        boogiebox_db::editions::preview(&db.lock().unwrap_or_else(|p| p.into_inner()))
    })
    .await
    {
        Ok(Ok(report)) => (StatusCode::OK, Json(report)).into_response(),
        _ => error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
}

async fn get_rules_handler(State(state): State<SharedState>, _admin: AdminUser) -> Response {
    let Some(db) = get_db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    match tokio::task::spawn_blocking(move || {
        view::credit_rules(&db.lock().unwrap_or_else(|p| p.into_inner()))
    })
    .await
    {
        Ok(Ok(rules)) => (StatusCode::OK, Json(rules)).into_response(),
        _ => error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
}

/// Saves the separators, the title "(feat. X)" switch and the never-split list (applied from the next scan).
async fn put_rules_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
    Json(rules): Json<view::CreditRules>,
) -> Response {
    if rules.exceptions.len() > 2000 {
        return error(StatusCode::BAD_REQUEST, "Too many never-split names");
    }
    let Some(db) = get_db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    match tokio::task::spawn_blocking(move || {
        view::save_credit_rules(&db.lock().unwrap_or_else(|p| p.into_inner()), rules)
    })
    .await
    {
        Ok(Ok(saved)) => (StatusCode::OK, Json(saved)).into_response(),
        _ => error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
}

#[derive(Debug, serde::Deserialize)]
struct PreviewRequest {
    rules: view::CreditRules,
    names: Vec<String>,
}

/// How unsaved rules read some artist names.
async fn preview_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
    Json(request): Json<PreviewRequest>,
) -> Response {
    if request.rules.exceptions.len() > 2000 {
        return error(StatusCode::BAD_REQUEST, "Too many never-split names");
    }
    let Some(db) = get_db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    let names: Vec<String> = request
        .names
        .into_iter()
        .take(view::PREVIEW_LIMIT)
        .map(|n| n.chars().take(256).collect())
        .collect();
    match tokio::task::spawn_blocking(move || {
        view::preview(
            &db.lock().unwrap_or_else(|p| p.into_inner()),
            request.rules,
            &names,
        )
    })
    .await
    {
        Ok(Ok(lines)) => (StatusCode::OK, Json(lines)).into_response(),
        _ => error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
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

    fn json_request(
        method: &str,
        uri: &str,
        cookie: &str,
        body: serde_json::Value,
    ) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .header("cookie", cookie)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    #[tokio::test]
    async fn rules_save_and_preview_for_admins_only() {
        let (app, pool) = new_test_app_with_pool("credit-rules");
        let cookie = admin_cookie(&pool);
        let (status, body) =
            send(app.clone(), get("/api/admin/artist-credits/rules", &cookie)).await;
        assert_eq!(status, StatusCode::OK);
        let rules = json_body(&body);
        assert_eq!(
            rules["separators"],
            serde_json::json!(["feat.", "ft.", "featuring", ";"])
        );
        assert_eq!(rules["titleFeat"], true);
        assert_eq!(rules["available"].as_array().unwrap().len(), 10);

        let next = serde_json::json!({
            "separators": ["feat.", "&"], "titleFeat": false, "exceptions": ["Simon & Garfunkel"]
        });
        let user = seed_user_session(&pool, "u1");
        let (status, _) = send(
            app.clone(),
            json_request(
                "PUT",
                "/api/admin/artist-credits/rules",
                &user,
                next.clone(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = send(
            app.clone(),
            json_request(
                "PUT",
                "/api/admin/artist-credits/rules",
                &cookie,
                next.clone(),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (_, body) = send(app.clone(), get("/api/admin/artist-credits/rules", &cookie)).await;
        assert_eq!(json_body(&body)["exceptions"][0], "Simon & Garfunkel");

        let (status, body) = send(
            app,
            json_request(
                "POST",
                "/api/admin/artist-credits/preview",
                &cookie,
                serde_json::json!({ "rules": next, "names": ["A & B", "Simon & Garfunkel"] }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let lines = json_body(&body);
        assert_eq!(lines[0]["credits"].as_array().unwrap().len(), 2);
        assert_eq!(lines[1]["kept"], "neverSplit");
    }

    #[tokio::test]
    async fn track_and_artist_credits_are_readable_by_any_user() {
        let (app, pool) = new_test_app_with_pool("credit-reads");
        pool.lock()
            .unwrap()
            .execute_batch(
                "INSERT INTO libraries(id, name, path) VALUES('lib', 'Lib', '/m');
                 INSERT INTO artists(id, name) VALUES('a1', 'Main'), ('a2', 'Guest');
                 INSERT INTO albums(id, title, artist_id, album_artist) VALUES('al', 'Album', 'a1', 'Main');
                 INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, artist_credit)
                   VALUES('t1', 'lib', 'a1', 'al', 'Song', '/m/1.mp3', 'Main feat. Guest');
                 DELETE FROM track_artists;
                 INSERT INTO track_artists(track_id, artist_id, role, sub_role, position, credited_name, source)
                   VALUES('t1', 'a1', 'main', '', 0, 'Main', 'split'), ('t1', 'a2', 'featured', '', 0, 'Guest', 'split');",
            )
            .unwrap();
        let cookie = seed_user_session(&pool, "u1");
        let (status, body) = send(app.clone(), get("/api/tracks/t1/credits", &cookie)).await;
        assert_eq!(status, StatusCode::OK);
        let view = json_body(&body);
        assert_eq!(view["creditText"], "Main feat. Guest");
        assert_eq!(view["credits"][1]["role"], "featured");
        let (status, _) = send(app.clone(), get("/api/tracks/nope/credits", &cookie)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (_, body) = send(app.clone(), get("/api/artists/a2/credits", &cookie)).await;
        let credits = json_body(&body);
        assert_eq!(credits["counts"]["featured"], 1);
        assert_eq!(credits["tracks"][0]["roles"][0], "featured");
        assert_eq!(credits["tracks"][0]["artists"][1]["name"], "Guest");
        let (_, body) = send(app.clone(), get("/api/artists/a2/tracks", &cookie)).await;
        assert_eq!(json_body(&body).as_array().unwrap().len(), 1);
        let (_, body) = send(
            app.clone(),
            get("/api/artists/a2/tracks?scope=main", &cookie),
        )
        .await;
        assert!(json_body(&body).as_array().unwrap().is_empty());
        let (status, _) = send(
            app.clone(),
            get("/api/artists/a2/tracks?scope=bad", &cookie),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (_, body) = send(app.clone(), get("/api/albums/al/tracks", &cookie)).await;
        assert_eq!(json_body(&body)[0]["artists"][0]["role"], "main");

        // Search results and playlist tracks carry the same links.
        pool.lock()
            .unwrap()
            .execute(
                "INSERT INTO tracks_fts(rowid, track_id, title, artist, album, genre, composer, file_path)
                 SELECT rowid, id, title, artist_credit, 'Album', '', '', file_path FROM tracks WHERE id = 't1'",
                [],
            )
            .unwrap();
        let (_, body) = send(app.clone(), get("/api/search?q=Song", &cookie)).await;
        assert_eq!(json_body(&body)["tracks"][0]["artists"][1]["name"], "Guest");
        pool.lock()
            .unwrap()
            .execute_batch(
                "INSERT INTO playlists(id, name, user_id) VALUES('p1', 'Party', 'u1');
                 INSERT INTO playlist_tracks(id, playlist_id, track_id, position) VALUES('pt1', 'p1', 't1', 0);",
            )
            .unwrap();
        let (status, body) = send(app, get("/api/playlists/p1/tracks", &cookie)).await;
        assert_eq!(status, StatusCode::OK);
        let rows = json_body(&body);
        assert_eq!(rows[0]["artists"][0]["name"], "Main");
        assert_eq!(rows[0]["artists"][1]["role"], "featured");
    }

    #[tokio::test]
    async fn the_editions_report_is_admin_only() {
        let (app, pool) = new_test_app_with_pool("editions-preview");
        let user = seed_user_session(&pool, "u1");
        let (status, _) = send(app.clone(), get("/api/admin/editions/preview", &user)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let cookie = admin_cookie(&pool);
        let (status, body) = send(app, get("/api/admin/editions/preview", &cookie)).await;
        assert_eq!(status, StatusCode::OK);
        let report = json_body(&body);
        assert_eq!(report["tracksTotal"], 0);
        assert!(report["splits"].as_array().unwrap().is_empty());
        assert!(report["groups"].as_array().unwrap().is_empty());
        assert!(report["merges"].as_array().unwrap().is_empty());
        assert!(report["copies"].as_array().unwrap().is_empty());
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
