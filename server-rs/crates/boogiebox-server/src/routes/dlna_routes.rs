//! Defines Rust API routes for Dlna Routes server behavior.

use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::Serialize;

use crate::{
    auth::{AdminUser, AuthenticatedUser},
    dlna, ErrorResponse, OkResponse, SharedState,
};

/// Documents the DLNA Router public API surface.
pub fn dlna_router(state: SharedState) -> Router {
    Router::new()
        .route("/api/dlna/status", get(dlna_status_handler))
        .route("/api/dlna/restart", post(dlna_restart_handler))
        .with_state(state)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DlnaStatusResponse {
    running: bool,
    port: Option<u16>,
    friendly_name: Option<String>,
}

async fn dlna_status_handler(
    _user: AuthenticatedUser,
    State(state): State<SharedState>,
) -> impl IntoResponse {
    let state_r = state.read().unwrap_or_else(|p| p.into_inner());
    let mgr = state_r.dlna_manager.lock().expect("dlna lock");
    (
        StatusCode::OK,
        Json(DlnaStatusResponse {
            running: mgr.running,
            port: mgr.port,
            friendly_name: mgr.friendly_name.clone(),
        }),
    )
}

async fn dlna_restart_handler(
    _admin: AdminUser,
    State(state): State<SharedState>,
) -> impl IntoResponse {
    let (db, dlna_manager) = {
        let s = state.read().unwrap_or_else(|p| p.into_inner());
        (s.db.clone(), s.dlna_manager.clone())
    };
    match db {
        Some(db) => {
            dlna::restart_dlna(dlna_manager, db).await;
            (StatusCode::OK, Json(OkResponse { ok: true })).into_response()
        }
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ErrorResponse {
                error: "Database not configured".into(),
                setup_required: Some(true),
            }),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::{
        json_body, new_test_app_with_pool, seed_admin_session, seed_user_session, send,
    };
    use axum::{
        body::Body,
        http::{Request, StatusCode},
    };

    fn request(method: &str, uri: &str, cookie: &str) -> Request<Body> {
        Request::builder()
            .method(method)
            .uri(uri)
            .header("cookie", cookie)
            .body(Body::empty())
            .expect("request should build")
    }

    #[tokio::test]
    async fn any_signed_in_user_reads_the_dlna_status() {
        let (app, pool) = new_test_app_with_pool("dlna-status");
        let cookie = seed_user_session(&pool, "user-1");
        let (status, body) = send(app, request("GET", "/api/dlna/status", &cookie)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json_body(&body)["running"], false);
    }

    #[tokio::test]
    async fn only_admins_restart_dlna() {
        // dlnaEnabled defaults to "false", so start_dlna returns early: no SSDP or HTTP bind.
        let (app, pool) = new_test_app_with_pool("dlna-restart");
        let user = seed_user_session(&pool, "user-1");
        let (status, _) = send(app.clone(), request("POST", "/api/dlna/restart", &user)).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let admin = seed_admin_session(&pool, "admin-1");
        let (status, _) = send(app, request("POST", "/api/dlna/restart", &admin)).await;
        assert_eq!(status, StatusCode::OK);
    }
}
