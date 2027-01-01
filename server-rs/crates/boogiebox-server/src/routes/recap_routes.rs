//! Listening recap of the signed-in user (wip/year-recap-guest-jukebox-plan.md, part A).
//!
//! - `GET /api/user/recap/periods?clock=`: years with plays or a kept recap, newest first, each with its months.
//! - `GET /api/user/recap?year=2026[&month=12]&clock=`: that year or month. A finished year is kept on its first visit
//!   and served from there afterwards.
//!
//! - `GET /api/user/recap/image`, same parameters: that recap as a PNG to download (`recap_image.rs`).
//!
//! `clock` is the listener's UTC offset in minutes at the start of the period, then `unixSeconds:offset` for every
//! change in it: `-300,1772953200:-240,1793512800:-300`. Without it, UTC.

use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use boogiebox_db::recap::{self, LocalClock, RecapPeriod};
use serde::{Deserialize, Serialize};

use crate::recap_image::{recap_image_name, render_recap_image};
use crate::{auth::AuthenticatedUser, DbPool, ErrorResponse, SharedState};

/// Longest `clock` accepted.
const MAX_CLOCK_CHARS: usize = 200;

pub fn recap_router(state: SharedState) -> Router {
    Router::new()
        .route("/api/user/recap", get(recap_handler))
        .route("/api/user/recap/image", get(image_handler))
        .route("/api/user/recap/periods", get(periods_handler))
        .with_state(state)
}

fn error(status: StatusCode, message: &str) -> Response {
    let body = ErrorResponse {
        error: message.to_owned(),
        setup_required: None,
    };
    (status, Json(body)).into_response()
}

fn db(state: &SharedState) -> Option<DbPool> {
    state.read().unwrap_or_else(|p| p.into_inner()).db.clone()
}

fn parse_clock(raw: Option<&str>) -> Option<LocalClock> {
    let raw = raw.unwrap_or("0");
    if raw.len() > MAX_CLOCK_CHARS {
        return None;
    }
    let mut parts = raw.split(',');
    let first = parts.next()?.parse().ok()?;
    let changes = parts
        .map(|part| {
            let (at, offset) = part.split_once(':')?;
            Some((at.parse().ok()?, offset.parse().ok()?))
        })
        .collect::<Option<Vec<(i64, i64)>>>()?;
    LocalClock::new(first, &changes)
}

#[derive(Debug, Deserialize)]
struct PeriodsParams {
    clock: Option<String>,
}

#[derive(Debug, Serialize)]
struct PeriodsResponse {
    years: Vec<recap::RecapYear>,
}

async fn periods_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Query(params): Query<PeriodsParams>,
) -> Response {
    let Some(db) = db(&state) else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    let Some(clock) = parse_clock(params.clock.as_deref()) else {
        return error(StatusCode::BAD_REQUEST, "invalid clock");
    };
    let years = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        recap::recap_periods(&conn, &user.id, &clock)
    })
    .await;
    match years {
        Ok(Ok(years)) => Json(PeriodsResponse { years }).into_response(),
        _ => error(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
}

#[derive(Debug, Deserialize)]
struct RecapParams {
    year: i64,
    month: Option<u32>,
    clock: Option<String>,
}

async fn recap_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Query(params): Query<RecapParams>,
) -> Response {
    match requested_recap(&state, user, params, |recap| recap).await {
        Ok(recap) => Json(recap).into_response(),
        Err(response) => *response,
    }
}

async fn image_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Query(params): Query<RecapParams>,
) -> Response {
    let folder = state
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .db_folder
        .clone()
        .unwrap_or_default();
    let image = requested_recap(&state, user, params, move |recap| {
        (
            recap_image_name(&recap),
            render_recap_image(&recap, &folder),
        )
    });
    match image.await {
        Ok((name, png)) => {
            let headers = [
                (header::CONTENT_TYPE, "image/png".to_owned()),
                (header::CACHE_CONTROL, "private, no-store".to_owned()),
                (
                    header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{name}\""),
                ),
            ];
            (headers, png).into_response()
        }
        Err(response) => *response,
    }
}

/// Works out the recap a request asks for and hands it to `then`, both off the async threads.
async fn requested_recap<T: Send + 'static>(
    state: &SharedState,
    user: AuthenticatedUser,
    params: RecapParams,
    then: impl FnOnce(recap::Recap) -> T + Send + 'static,
) -> Result<T, Box<Response>> {
    let refuse = |status, message| Err(Box::new(error(status, message)));
    let Some(db) = db(state) else {
        return refuse(StatusCode::SERVICE_UNAVAILABLE, "Database not configured");
    };
    let Some(period) = RecapPeriod::new(params.year, params.month) else {
        return refuse(StatusCode::BAD_REQUEST, "invalid period");
    };
    let Some(clock) = parse_clock(params.clock.as_deref()) else {
        return refuse(StatusCode::BAD_REQUEST, "invalid clock");
    };
    let now = crate::plays::unix_now();
    let result = tokio::task::spawn_blocking(move || {
        recap_for(&db, &user.id, period, &clock, now)
            .inspect_err(|err| {
                tracing::warn!("Listening recap failed: {err}");
            })
            .map(then)
    })
    .await;
    match result {
        Ok(Ok(found)) => Ok(found),
        _ => refuse(StatusCode::INTERNAL_SERVER_ERROR, "Internal server error"),
    }
}

fn recap_for(
    db: &DbPool,
    user_id: &str,
    period: RecapPeriod,
    clock: &LocalClock,
    now: i64,
) -> rusqlite::Result<recap::Recap> {
    let lock = || db.lock().unwrap_or_else(|p| p.into_inner());
    let data = {
        let conn = lock();
        if let Some(kept) = recap::kept_recap(&conn, user_id, period)? {
            return Ok(kept);
        }
        recap::load_recap_data(&conn, user_id, period, clock)?
    };
    // Worked out with the database free for everyone else.
    let recap = recap::build_recap(&data, period, clock);
    recap::keep_recap(&lock(), user_id, period, clock, &recap, now)?;
    Ok(recap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{new_test_app_with_pool, seed_recap_plays, seed_user_session, send};
    use axum::{
        body::{to_bytes, Body},
        http::Request,
    };
    use serde_json::{json, Value};
    use tower::ServiceExt;

    async fn get_json(app: &Router, cookie: &str, uri: &str) -> (StatusCode, Value) {
        let request = Request::builder()
            .uri(uri)
            .header("cookie", cookie)
            .body(Body::empty())
            .unwrap();
        let (status, body) = send(app.clone(), request).await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[test]
    fn clocks_are_an_offset_and_its_changes() {
        let clock = LocalClock::new(-300, &[(1_772_953_200, -240)]);
        assert_eq!(parse_clock(Some("-300,1772953200:-240")), clock);
        assert_eq!(parse_clock(None), LocalClock::new(0, &[]));
        for bad in ["", "x", "0,", "0,5", "0,5:x", "0,9:1,8:2"] {
            assert_eq!(parse_clock(Some(bad)), None, "{bad}");
        }
        assert_eq!(parse_clock(Some(&"1".repeat(201))), None);
    }

    #[tokio::test]
    async fn a_recap_needs_a_session_and_valid_input() {
        let (app, pool) = new_test_app_with_pool("recap-input");
        let cookie = seed_user_session(&pool, "u1");
        for uri in [
            "/api/user/recap?year=2025",
            "/api/user/recap/image?year=2025",
            "/api/user/recap/periods",
        ] {
            let (status, _) = get_json(&app, "", uri).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        }
        for query in [
            "",
            "?year=x",
            "?year=0",
            "?year=2025&month=13",
            "?year=2025&clock=x",
        ] {
            for path in ["recap", "recap/image"] {
                let uri = format!("/api/user/{path}{query}");
                let (status, _) = get_json(&app, &cookie, &uri).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
            }
        }
    }

    #[tokio::test]
    async fn users_get_their_own_recap_and_a_finished_year_is_kept() {
        let (app, pool) = new_test_app_with_pool("recap-own");
        let cookie = seed_user_session(&pool, "u1");
        let other = seed_user_session(&pool, "u2");
        seed_recap_plays(&pool, "u1", "2025", 25);

        let (status, periods) = get_json(&app, &cookie, "/api/user/recap/periods").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(periods, json!({"years": [{"year": 2025, "months": [3]}]}));
        let (_, periods) = get_json(&app, &other, "/api/user/recap/periods").await;
        assert_eq!(periods, json!({ "years": [] }));

        let uri = "/api/user/recap?year=2025&clock=60";
        let (_, recap) = get_json(&app, &cookie, uri).await;
        assert_eq!(
            (&recap["plays"], &recap["enough"]),
            (&json!(25), &json!(true))
        );
        assert_eq!(recap["historyFrom"], json!("2025-03-01"));
        assert_eq!(
            recap["byMonth"][2],
            json!({"key": 3, "plays": 25, "seconds": 2500})
        );
        let (_, none) = get_json(&app, &other, uri).await;
        assert_eq!(
            (&none["plays"], &none["enough"]),
            (&json!(0), &json!(false))
        );

        // These tests run long after January 2026, so the year was kept and outlives its plays.
        pool.lock()
            .unwrap()
            .execute("DELETE FROM play_history", [])
            .unwrap();
        assert_eq!(get_json(&app, &cookie, uri).await.1, recap);
        let (_, month) = get_json(&app, &cookie, "/api/user/recap?year=2025&month=3").await;
        assert_eq!(month["plays"], json!(0));
    }

    #[tokio::test]
    async fn the_image_is_a_download_of_the_callers_own_recap() {
        let (app, pool) = new_test_app_with_pool("recap-image");
        let cookie = seed_user_session(&pool, "u1");
        let other = seed_user_session(&pool, "u2");
        seed_recap_plays(&pool, "u1", "2025", 25);
        let mut images = Vec::new();
        for cookie in [&cookie, &other] {
            let request = Request::builder()
                .uri("/api/user/recap/image?year=2025&month=3")
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let headers = response.headers();
            assert_eq!(headers[header::CONTENT_TYPE], "image/png");
            assert_eq!(headers[header::CACHE_CONTROL], "private, no-store");
            assert_eq!(
                headers[header::CONTENT_DISPOSITION],
                "attachment; filename=\"Listening recap March 2025.png\""
            );
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            assert!(body.starts_with(b"\x89PNG"));
            images.push(body);
        }
        assert_ne!(images[0], images[1]);
    }
}
