//! Admin update notice: the cached GitHub release check (`update_check.rs`) and a manual "check now".

use axum::{extract::State, http::StatusCode, response::IntoResponse, routing::get, Json, Router};

use crate::{auth::AdminUser, update_check, DbPool, SharedState};

/// Documents the Update Router public API surface.
pub fn update_router(state: SharedState) -> Router {
    Router::new()
        .route("/api/admin/updates", get(get_status_handler))
        .route(
            "/api/admin/updates/check",
            axum::routing::post(check_now_handler),
        )
        .with_state(state)
}

fn error(status: StatusCode, message: &str, code: &str) -> axum::response::Response {
    (
        status,
        Json(serde_json::json!({ "error": message, "code": code })),
    )
        .into_response()
}

fn get_db(state: &SharedState) -> Option<DbPool> {
    state.read().unwrap_or_else(|p| p.into_inner()).db.clone()
}

async fn get_status_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
) -> impl IntoResponse {
    let Some(db) = get_db(&state) else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Setup required",
            "setup_required",
        );
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        update_check::read_status(&conn)
    })
    .await;
    match result {
        Ok(status) => (StatusCode::OK, Json(status)).into_response(),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Internal error",
            "internal",
        ),
    }
}

async fn check_now_handler(
    State(state): State<SharedState>,
    _admin: AdminUser,
) -> impl IntoResponse {
    let Some(db) = get_db(&state) else {
        return error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Setup required",
            "setup_required",
        );
    };
    let enabled_db = db.clone();
    let enabled = tokio::task::spawn_blocking(move || {
        let conn = enabled_db.lock().unwrap_or_else(|p| p.into_inner());
        update_check::read_status(&conn).enabled
    })
    .await
    .unwrap_or(false);
    if !enabled {
        return error(
            StatusCode::CONFLICT,
            "Checking for updates is off",
            "disabled",
        );
    }
    match update_check::check_now(&db, &update_check::http_client(), &update_check::feed_url())
        .await
    {
        Ok(status) => (StatusCode::OK, Json(status)).into_response(),
        Err(err) => {
            tracing::info!("manual update check failed: {err}");
            error(
                StatusCode::BAD_GATEWAY,
                "Couldn't reach GitHub",
                "unreachable",
            )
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

    fn seed_admin_id(pool: &crate::DbPool) -> String {
        pool.lock()
            .unwrap()
            .query_row("SELECT id FROM users WHERE role='admin' LIMIT 1", [], |r| {
                r.get::<_, String>(0)
            })
            .expect("seed admin exists")
    }

    #[tokio::test]
    async fn update_status_is_admin_only() {
        let (app, pool) = new_test_app_with_pool("updates-forbidden");
        let cookie = seed_user_session(&pool, "u1");
        let (status, _) = send(
            app,
            Request::builder()
                .uri("/api/admin/updates")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn update_status_starts_on_with_nothing_cached() {
        let (app, pool) = new_test_app_with_pool("updates-status");
        let cookie = seed_admin_session(&pool, &seed_admin_id(&pool));
        let (status, body) = send(
            app,
            Request::builder()
                .uri("/api/admin/updates")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let json = json_body(&body);
        assert_eq!(json["enabled"], true);
        assert_eq!(json["currentVersion"], env!("CARGO_PKG_VERSION"));
        assert!(json["latest"].is_null());
        assert_eq!(json["updateAvailable"], false);
    }

    #[tokio::test]
    async fn check_now_is_refused_while_the_check_is_off() {
        let (app, pool) = new_test_app_with_pool("updates-check-off");
        boogiebox_db::upsert_setting(&pool.lock().unwrap(), "updateCheckEnabled", "false").unwrap();
        let cookie = seed_admin_session(&pool, &seed_admin_id(&pool));
        let (status, body) = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/admin/updates/check")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(json_body(&body)["code"], "disabled");
    }
}
