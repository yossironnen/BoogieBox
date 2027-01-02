//! Walks every API route without a sign-in. Routes are read from the source, so a new one is covered by itself: it
//! either asks for a session or is added to `OPEN`, with a reason (ADR-0018).

use crate::test_support::{new_test_app_with_pool, seed_user_session, send};
use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode},
};
use std::{collections::BTreeSet, net::SocketAddr, path::Path};

/// Routes that answer without a session.
const OPEN: &[(&str, &str, &str)] = &[
    (
        "GET",
        "/api/system/status",
        "the page asks it before sign-in",
    ),
    ("POST", "/api/system/setup", "first run only"),
    (
        "POST",
        "/api/system/select-folder",
        "first run only, on the server machine",
    ),
    ("POST", "/api/system/backups/inspect", "first run only"),
    ("POST", "/api/system/setup-restore", "first run only"),
    ("ANY", "/api/{*path}", "answers 404"),
    ("GET", "/api/auth/users", "names on the sign-in page"),
    ("POST", "/api/auth/login", "signs in"),
    (
        "POST",
        "/api/auth/logout",
        "ends the caller's own session, if any",
    ),
    (
        "GET",
        "/api/playback-settings",
        "player settings, read only",
    ),
    (
        "GET",
        "/api/albums/{id}/art",
        "media controls load covers without a session",
    ),
    (
        "GET",
        "/api/albums/{id}/cover",
        "a cover; refreshing it needs a session",
    ),
    (
        "GET",
        "/api/artists/{id}/photo",
        "a photo; refreshing it needs a session",
    ),
    (
        "GET",
        "/api/scrobble/librefm/callback",
        "carries a one-time sign-in value",
    ),
    ("GET", "/media/n/{token}", "the token is the permission"),
    ("GET", "/media/r/{token}", "the token is the permission"),
];

/// Jukebox guests have a pass of their own, checked in `routes/jukebox_routes.rs`.
const GUEST_ROUTES: &str = "/api/jukebox/guest/";

/// Files whose routes have their own rules: DLNA (own port, open by design) and Subsonic (signs in per call).
const OWN_RULES: &[&str] = &["dlna.rs", "subsonic"];

const METHODS: &[&str] = &["any", "get", "post", "put", "patch", "delete"];

fn sources(dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("source folder").flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if OWN_RULES.contains(&name.as_str()) || name == "route_access_tests.rs" {
            continue;
        }
        if entry.path().is_dir() {
            sources(&entry.path(), out);
        } else if name.ends_with(".rs") {
            let bytes = std::fs::read(entry.path()).expect("source file");
            let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
            // Test modules build small routers of their own.
            let tests = text.match_indices("#[cfg(test)]\n").find(|(i, mark)| {
                let line = text[i + mark.len()..].lines().next().unwrap_or_default();
                line.contains("mod ") && line.ends_with('{')
            });
            out.push(text[..tests.map_or(text.len(), |(i, _)| i)].to_owned());
        }
    }
}

/// `(METHOD, path)` of every `.route("path", get(..).post(..))`.
fn routes() -> BTreeSet<(String, String)> {
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    let mut found = BTreeSet::new();
    for code in &files {
        for call in code.split(".route(").skip(1) {
            let mut depth = 1;
            let end = call
                .find(|c| {
                    depth += match c {
                        '(' => 1,
                        ')' => -1,
                        _ => 0,
                    };
                    depth == 0
                })
                .expect("closing bracket");
            let mut parts = call[..end].splitn(3, '"');
            let (before, path, handlers) = (parts.next(), parts.next(), parts.next());
            assert_eq!(
                before.map(str::trim),
                Some(""),
                "path is not a literal: {call:.60}"
            );
            let (path, handlers) = (path.expect("path"), handlers.expect("handlers"));
            let before = found.len();
            for method in METHODS {
                let used = handlers.match_indices(&format!("{method}(")).any(|(i, _)| {
                    !handlers[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_')
                });
                if used {
                    found.insert((method.to_uppercase(), path.to_owned()));
                }
            }
            assert!(found.len() > before, "no method found for {path}");
        }
    }
    found
}

fn request(method: &str, path: &str, cookie: Option<&str>) -> Request<Body> {
    let uri: String = path
        .split('/')
        .map(|part| if part.starts_with('{') { "1" } else { part })
        .collect::<Vec<_>>()
        .join("/");
    let mut builder = Request::builder()
        .method(if method == "ANY" { "GET" } else { method })
        .uri(uri)
        .header("content-type", "application/json")
        .extension(ConnectInfo(SocketAddr::from(([192, 168, 1, 20], 5000))));
    if let Some(cookie) = cookie {
        builder = builder.header("cookie", cookie);
    }
    // Creating a folder reads its body before it refuses, so the body must fit it.
    builder
        .body(Body::from(r#"{"parent":"","name":""}"#))
        .expect("request")
}

#[tokio::test]
async fn every_route_asks_for_a_session_unless_listed() {
    let (app, _pool) = new_test_app_with_pool("route-access");
    let routes = routes();
    assert!(routes.len() > 200, "only {} routes found", routes.len());
    let mut wrong = Vec::new();
    for (method, path) in &routes {
        if path.starts_with(GUEST_ROUTES) {
            // Switched off, a guest route looks as if it didn't exist.
            let (status, _) = send(app.clone(), request(method, path, None)).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {path}");
            continue;
        }
        let open = OPEN.iter().any(|(m, p, _)| m == method && p == path);
        let (status, _) = send(app.clone(), request(method, path, None)).await;
        if !open && !matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            wrong.push(format!("{method} {path}: {status}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    for (method, path, _) in OPEN {
        assert!(
            routes.contains(&((*method).to_owned(), (*path).to_owned())),
            "{method} {path} no longer exists"
        );
    }
}

#[tokio::test]
async fn switching_the_database_is_for_admins_and_refreshing_a_picture_for_users() {
    let (app, pool) = new_test_app_with_pool("route-access-roles");
    let user = seed_user_session(&pool, "user-1");
    let switch = request("POST", "/api/system/switch-db", Some(&user));
    assert_eq!(send(app.clone(), switch).await.0, StatusCode::FORBIDDEN);
    for path in [
        "/api/albums/1/cover?refresh=1",
        "/api/artists/1/photo?refresh=1",
    ] {
        let (status, _) = send(app.clone(), request("GET", path, None)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        let (status, _) = send(app.clone(), request("GET", path, Some(&user))).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_guests_pass_opens_nothing_but_the_guest_routes() {
    use crate::routes::remote_session_routes::tests::routes::setup_state;
    use crate::test_support::{build_test_state, json_body, seed_session, send_full, temp_db_path};
    let state = build_test_state(&temp_db_path("route-access-guest"));
    let jukebox = state.jukebox.clone();
    let (app, pool, _) = setup_state(state, "route-access-guest").await;
    boogiebox_db::upsert_setting(&pool.lock().unwrap(), crate::jukebox::SETTING, "true").unwrap();
    let host = seed_session(&pool, "alice", "Alice", "admin");
    let post = |path: &str, cookie: &str, body: &str| {
        Request::builder()
            .method("POST")
            .uri(path)
            .header("cookie", cookie)
            .header("content-type", "application/json")
            .extension(ConnectInfo(SocketAddr::from(([192, 168, 1, 20], 5000))))
            .body(Body::from(body.to_owned()))
            .expect("request")
    };
    let load = r#"{"items":[{"kind":"track","id":"t1"}]}"#;
    send(
        app.clone(),
        post("/api/remote/sessions/a/load", &host, load),
    )
    .await;
    let (_, opened) = send(app.clone(), post("/api/jukebox/a", &host, "{}")).await;
    let code = json_body(&opened)["code"].clone();
    let join = serde_json::json!({"code": code, "name": "Ann"}).to_string();
    let (_, headers, _) = send_full(app.clone(), post("/api/jukebox/guest/join", "", &join)).await;
    let set_cookie = headers["set-cookie"].to_str().unwrap();
    let pass = set_cookie.split(';').next().unwrap().to_owned();
    let (status, _) = send(
        app.clone(),
        request("GET", "/api/jukebox/guest/state", Some(&pass)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the pass works");

    // The pass's value as a session token is worth nothing either.
    let as_session = pass.replace("bb_guest=", "bb_session=");
    for (method, path) in routes() {
        if path.starts_with(GUEST_ROUTES) {
            continue;
        }
        let (without, _) = send(app.clone(), request(&method, &path, None)).await;
        for cookie in [&pass, &as_session] {
            let (with, _) = send(app.clone(), request(&method, &path, Some(cookie))).await;
            assert_eq!(with, without, "{method} {path}");
        }
    }
    jukebox.end_all();
}
