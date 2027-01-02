//! Guest jukebox routes (ADR-0018): `/api/jukebox/{udn}…` for the host, `/api/jukebox/guest/*` for guests.
//!
//! The guest routes are the only ones that know a guest's pass ([`JukeboxGuest`]). They answer `404` while an admin
//! hasn't switched the jukebox on, and nobody from outside the home network.

use std::{
    convert::Infallible,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use axum::{
    extract::{ConnectInfo, FromRef, FromRequestParts, Path, Query, State},
    http::{request::Parts, HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{delete, get, post},
    Json, Router,
};
use axum_extra::extract::{
    cookie::{Cookie, SameSite},
    CookieJar,
};
use futures_util::stream::{self, Stream};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::broadcast::{self, error::RecvError};

use crate::{
    auth::AuthenticatedUser,
    jukebox::{self, GuestRef, JukeboxManager, Refusal, SongView},
    remote::{queue::QueueItem, RemoteManager},
    routes::{
        artwork_routes::{album_art_handler, ArtParams},
        remote_session_routes::{controller, gate, id_string, resolve_items, ItemRef},
        subsonic_routes::server_urls,
    },
    upnp::device::is_lan_ip,
    DbPool, SharedState,
};

/// Cookie with a guest's pass. Sent to the guest routes only.
const GUEST_COOKIE: &str = "bb_guest";
const GUEST_PATH: &str = "/api/jukebox/guest";
const KEEP_ALIVE: Duration = Duration::from_secs(15);
const MAX_SEARCH_CHARS: usize = 100;
const SEARCH_RESULTS: i64 = 30;
/// Headers a proxy names the real caller in.
const FORWARDING_HEADERS: &[&str] = &[
    "x-forwarded-for",
    "x-real-ip",
    "forwarded",
    "cf-connecting-ip",
    "true-client-ip",
];

/// Jukebox router.
pub fn jukebox_router(state: SharedState) -> Router {
    Router::new()
        .route(
            "/api/jukebox/{udn}",
            get(host_state_handler)
                .post(start_handler)
                .patch(update_handler)
                .delete(end_handler),
        )
        .route(
            "/api/jukebox/{udn}/requests/{id}/{decision}",
            post(decide_handler),
        )
        .route("/api/jukebox/{udn}/guests/{id}", delete(block_handler))
        .route("/api/jukebox/guest/join", post(join_handler))
        .route("/api/jukebox/guest/state", get(guest_state_handler))
        .route("/api/jukebox/guest/events", get(guest_events_handler))
        .route("/api/jukebox/guest/search", get(search_handler))
        .route("/api/jukebox/guest/art/{album_id}", get(art_handler))
        .route("/api/jukebox/guest/requests", post(request_handler))
        .route("/api/jukebox/guest/requests/{id}", delete(withdraw_handler))
        .with_state(state)
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "code": code, "error": message }))).into_response()
}

fn refusal(r: Refusal) -> Response {
    use StatusCode as S;
    let (status, code, message) = match r {
        Refusal::NoSession => (
            S::CONFLICT,
            "no_session",
            "Play something on this speaker first",
        ),
        Refusal::Ended => (S::GONE, "ended", "The jukebox has ended"),
        Refusal::TooManyGuests => (S::CONFLICT, "too_many_guests", "Too many guests"),
        Refusal::AlreadyQueued => (
            S::CONFLICT,
            "already_queued",
            "This song is already in the queue",
        ),
        Refusal::PlayedRecently => (S::CONFLICT, "played_recently", "This song played recently"),
        Refusal::TooManyWaiting => (S::CONFLICT, "too_many_waiting", "You have 3 songs waiting"),
        Refusal::QueueFull => (S::CONFLICT, "queue_full", "The queue is full"),
        Refusal::NotWaiting => (
            S::NOT_FOUND,
            "not_waiting",
            "This song is no longer waiting",
        ),
        Refusal::Speaker => (S::BAD_GATEWAY, "speaker", "The speaker did not respond"),
    };
    error(status, code, message)
}

fn done(result: Result<(), Refusal>) -> Response {
    match result {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(r) => refusal(r),
    }
}

fn hub(state: &SharedState) -> JukeboxManager {
    state
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .jukebox
        .clone()
}

async fn switched_on(db: &DbPool) -> bool {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        jukebox::is_enabled(&db.lock().unwrap_or_else(|p| p.into_inner()))
    })
    .await
    .unwrap_or(false)
}

fn switched_off() -> Response {
    error(StatusCode::NOT_FOUND, "disabled", "Not found")
}

// ── host ─────────────────────────────────────────────────────────────────────

/// Play On's own checks, then the jukebox switch.
// `Response` is the early-return error here (axum idiom, cold path); boxing it buys nothing.
#[allow(clippy::result_large_err)]
async fn host_gate(
    state: &SharedState,
    user: &AuthenticatedUser,
    udn: &str,
    rate_limited: bool,
) -> Result<(RemoteManager, JukeboxManager), Response> {
    let (db, remote) = gate(state, user, Some(udn), rate_limited).await?;
    if !switched_on(&db).await {
        return Err(switched_off());
    }
    Ok((remote, hub(state)))
}

/// The panel's data. `urls` are this server's addresses on the network, for the QR code.
fn host_body(remote: &RemoteManager, hub: &JukeboxManager, udn: &str, user_id: &str) -> Value {
    match hub.host_view(udn, user_id) {
        Some(view) => {
            let mut body = serde_json::to_value(view).unwrap_or_default();
            body["active"] = true.into();
            body["urls"] = server_urls(remote.http_port()).into();
            body
        }
        None => json!({ "active": false }),
    }
}

async fn host_state_handler(
    user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path(udn): Path<String>,
) -> Response {
    match host_gate(&state, &user, &udn, false).await {
        Ok((remote, hub)) => Json(host_body(&remote, &hub, &udn, &user.id)).into_response(),
        Err(r) => r,
    }
}

#[derive(Debug, Default, Deserialize)]
struct StartBody {
    #[serde(default)]
    approve: Option<bool>,
}

async fn start_handler(
    user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path(udn): Path<String>,
    Json(body): Json<StartBody>,
) -> Response {
    let (remote, hub) = match host_gate(&state, &user, &udn, true).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    match hub.start(&remote, &udn, &controller(&user), body.approve) {
        Ok(code) => {
            let mut body = host_body(&remote, &hub, &udn, &user.id);
            body["code"] = code.into();
            Json(body).into_response()
        }
        Err(r) => refusal(r),
    }
}

#[derive(Debug, Deserialize)]
struct UpdateBody {
    approve: bool,
}

async fn update_handler(
    user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path(udn): Path<String>,
    Json(body): Json<UpdateBody>,
) -> Response {
    match host_gate(&state, &user, &udn, true).await {
        Ok((_, hub)) => done(hub.set_approve(&udn, &user.id, body.approve)),
        Err(r) => r,
    }
}

async fn end_handler(
    user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path(udn): Path<String>,
) -> Response {
    match host_gate(&state, &user, &udn, true).await {
        Ok((_, hub)) => done(hub.end_own(&udn, &user.id)),
        Err(r) => r,
    }
}

async fn decide_handler(
    user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path((udn, id, decision)): Path<(String, u64, String)>,
) -> Response {
    let approve = match decision.as_str() {
        "approve" => true,
        "decline" => false,
        _ => return error(StatusCode::NOT_FOUND, "not_found", "Not found"),
    };
    match host_gate(&state, &user, &udn, true).await {
        Ok((_, hub)) => done(hub.decide(&udn, &user.id, id, approve).await),
        Err(r) => r,
    }
}

async fn block_handler(
    user: AuthenticatedUser,
    State(state): State<SharedState>,
    Path((udn, guest_id)): Path<(String, String)>,
) -> Response {
    match host_gate(&state, &user, &udn, true).await {
        Ok((_, hub)) => done(hub.block(&udn, &user.id, &guest_id).await),
        Err(r) => r,
    }
}

// ── guests ───────────────────────────────────────────────────────────────────

/// Addresses named in a forwarding header, `None` when one can't be read.
fn forwarded_addresses(name: &str, value: &str) -> Option<Vec<IpAddr>> {
    let address = |raw: &str| -> Option<IpAddr> {
        let raw = raw.trim().trim_matches('"');
        raw.parse::<IpAddr>()
            .ok()
            .or_else(|| raw.parse::<SocketAddr>().ok().map(|s| s.ip()))
            .or_else(|| raw.strip_prefix('[')?.strip_suffix(']')?.parse().ok())
    };
    if name != "forwarded" {
        return value.split(',').map(address).collect();
    }
    value
        .split([',', ';'])
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            key.trim()
                .eq_ignore_ascii_case("for")
                .then(|| address(value))
        })
        .collect()
}

/// True when the caller, and everyone a proxy says it speaks for, is on the home network.
fn from_lan(peer: IpAddr, headers: &HeaderMap) -> bool {
    let lan = |ip: IpAddr| is_lan_ip(ip.to_canonical());
    lan(peer)
        && FORWARDING_HEADERS.iter().all(|name| {
            headers.get_all(*name).iter().all(|value| {
                value
                    .to_str()
                    .ok()
                    .and_then(|v| forwarded_addresses(name, v))
                    .is_some_and(|all| all.into_iter().all(lan))
            })
        })
}

/// Someone on the home network while the jukebox is switched on.
struct LanCaller {
    ip: IpAddr,
    db: DbPool,
    remote: RemoteManager,
    hub: JukeboxManager,
}

impl<S> FromRequestParts<S> for LanCaller
where
    S: Send + Sync,
    SharedState: FromRef<S>,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        let (db, remote, hub) = {
            let shared = SharedState::from_ref(state);
            let s = shared.read().unwrap_or_else(|p| p.into_inner());
            (s.db.clone(), s.remote.clone(), s.jukebox.clone())
        };
        let Some(db) = db else {
            return Err(switched_off());
        };
        if !switched_on(&db).await {
            return Err(switched_off());
        }
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip());
        match peer {
            Some(ip) if from_lan(ip, &parts.headers) => Ok(Self {
                ip,
                db,
                remote,
                hub,
            }),
            _ => Err(error(StatusCode::FORBIDDEN, "not_on_network", "Forbidden")),
        }
    }
}

/// A guest with a valid pass. Never accepts a user's session, and no other route accepts the pass.
struct JukeboxGuest {
    guest: GuestRef,
    caller: LanCaller,
}

impl<S> FromRequestParts<S> for JukeboxGuest
where
    S: Send + Sync,
    SharedState: FromRef<S>,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        let caller = LanCaller::from_request_parts(parts, state).await?;
        let jar = CookieJar::from_headers(&parts.headers);
        let Some(pass) = jar.get(GUEST_COOKIE).map(Cookie::value) else {
            return Err(error(
                StatusCode::UNAUTHORIZED,
                "not_joined",
                "Unauthorized",
            ));
        };
        match caller.hub.guest(pass) {
            Some(guest) => Ok(Self { guest, caller }),
            None => Err(refusal(Refusal::Ended)),
        }
    }
}

impl JukeboxGuest {
    /// Play On's per-user limit, per guest.
    // See `host_gate`.
    #[allow(clippy::result_large_err)]
    fn allow_change(&self) -> Result<(), Response> {
        let key = format!("guest:{}", self.guest.guest_id);
        if self.caller.remote.allow_request(&key) {
            Ok(())
        } else {
            Err(too_many_requests())
        }
    }
}

fn too_many_requests() -> Response {
    error(
        StatusCode::TOO_MANY_REQUESTS,
        "too_many_requests",
        "Too many requests",
    )
}

#[derive(Debug, Deserialize)]
struct JoinBody {
    code: String,
    name: String,
}

async fn join_handler(caller: LanCaller, jar: CookieJar, Json(body): Json<JoinBody>) -> Response {
    if !caller.hub.allow_join(caller.ip) {
        return too_many_requests();
    }
    let Some(name) = jukebox::clean_name(&body.name) else {
        return error(StatusCode::BAD_REQUEST, "invalid_name", "Invalid name");
    };
    let old_pass = jar.get(GUEST_COOKIE).map(|c| c.value().to_owned());
    match caller.hub.join(&body.code, &name, old_pass.as_deref()) {
        Ok(joined) => {
            let cookie = Cookie::build((GUEST_COOKIE, joined.pass))
                .http_only(true)
                .same_site(SameSite::Strict)
                .secure(false) // plain HTTP on the home network, like the sign-in cookie
                .max_age(time::Duration::seconds(joined.expires_in.as_secs() as i64))
                .path(GUEST_PATH)
                .build();
            // Only the new cookie: the jar would send the caller's others back with it.
            let jar = CookieJar::new().add(cookie);
            (jar, Json(json!({ "ok": true }))).into_response()
        }
        Err(r) => refusal(r),
    }
}

async fn guest_state_handler(g: JukeboxGuest) -> Response {
    match g.caller.hub.guest_view(&g.guest) {
        Some(view) => Json(view).into_response(),
        None => refusal(Refusal::Ended),
    }
}

async fn guest_events_handler(g: JukeboxGuest) -> Response {
    let Some((changes, slot)) = g.caller.hub.listen(&g.guest) else {
        return too_many_requests();
    };
    Sse::new(guest_stream(g.caller.hub, g.guest, changes, slot))
        .keep_alive(KeepAlive::new().interval(KEEP_ALIVE).text("keep-alive"))
        .into_response()
}

/// `state` events with the whole page, whenever it changes, and a last `ended`.
fn guest_stream(
    hub: JukeboxManager,
    guest: GuestRef,
    changes: broadcast::Receiver<String>,
    slot: Arc<()>,
) -> impl Stream<Item = Result<Event, Infallible>> {
    struct Listening {
        hub: JukeboxManager,
        guest: GuestRef,
        changes: broadcast::Receiver<String>,
        sent: Option<String>,
        _slot: Arc<()>,
    }
    let start = Listening {
        hub,
        guest,
        changes,
        sent: None,
        _slot: slot,
    };
    stream::unfold(Some(start), |listening| async move {
        let mut l = listening?;
        loop {
            let Some(view) = l.hub.guest_view(&l.guest) else {
                return Some((Ok(Event::default().event("ended").data("{}")), None));
            };
            let body = serde_json::to_string(&view).unwrap_or_else(|_| "{}".into());
            if l.sent.as_ref() != Some(&body) {
                let event = Event::default().event("state").data(&body);
                l.sent = Some(body);
                return Some((Ok(event), Some(l)));
            }
            loop {
                match l.changes.recv().await {
                    Ok(udn) if udn != l.guest.udn => {}
                    Ok(_) | Err(RecvError::Lagged(_)) => break,
                    Err(RecvError::Closed) => return None,
                }
            }
        }
    })
}

#[derive(Debug, Deserialize)]
struct SearchParams {
    #[serde(default)]
    q: String,
}

async fn search_handler(g: JukeboxGuest, Query(params): Query<SearchParams>) -> Response {
    let query = params.q.trim().to_owned();
    if query.chars().count() > MAX_SEARCH_CHARS {
        return error(StatusCode::BAD_REQUEST, "too_long", "Search is too long");
    }
    if !g.caller.hub.allow_search(&g.guest) {
        return too_many_requests();
    }
    let db = g.caller.db;
    let found = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::subsonic::search_songs(&conn, &query, None, 0, SEARCH_RESULTS)
    })
    .await;
    let Ok(Ok(found)) = found else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error",
        );
    };
    let songs: Vec<SongView> = found
        .into_iter()
        .map(|s| SongView {
            id: s.id,
            title: s.title,
            artist: s.artist,
            album: s.album,
            album_id: s.album_id,
            duration: Some(s.duration).filter(|d| *d > 0.0),
        })
        .collect();
    Json(json!({ "songs": songs })).into_response()
}

async fn art_handler(
    _guest: JukeboxGuest,
    state: State<SharedState>,
    album_id: Path<String>,
    headers: HeaderMap,
) -> Response {
    let params = ArtParams {
        size: Some("300".into()),
        refresh: None,
    };
    album_art_handler(state, album_id, Query(params), headers).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestBody {
    track_id: Value,
}

async fn request_handler(g: JukeboxGuest, Json(body): Json<RequestBody>) -> Response {
    if let Err(r) = g.allow_change() {
        return r;
    }
    let unknown = || error(StatusCode::NOT_FOUND, "unknown_song", "Not found");
    if id_string(&body.track_id).is_none() {
        return unknown();
    }
    let song = ItemRef {
        kind: "track".into(),
        id: body.track_id,
        radio_reason: None,
    };
    // The user only matters for mixes, which guests can't ask for.
    let item: QueueItem = match resolve_items(&g.caller.db, vec![song], "").await {
        Ok(mut items) => items.remove(0),
        Err(_) => return unknown(),
    };
    match g.caller.hub.request(&g.guest, item).await {
        Ok(status) => Json(json!({ "status": status })).into_response(),
        Err(r) => refusal(r),
    }
}

async fn withdraw_handler(g: JukeboxGuest, Path(id): Path<String>) -> Response {
    if let Err(r) = g.allow_change() {
        return r;
    }
    done(g.caller.hub.withdraw(&g.guest, &id).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        jukebox::{JOINS_PER_MINUTE, MAX_GUESTS},
        remote::{session::Command, RemoteEvent},
        routes::remote_session_routes::tests::routes::setup_state,
        test_support::{build_test_state, seed_session, send_full, temp_db_path},
    };
    use axum::{body::Body, http::Request};

    struct Party {
        app: Router,
        db: DbPool,
        remote: RemoteManager,
        alice: String,
    }

    /// Alice plays `t1` on speaker `a`, and the library has more songs: `s0`..`s79`.
    async fn party(prefix: &str, lifetime: Duration) -> Party {
        let mut state = build_test_state(&temp_db_path(prefix));
        state.jukebox = JukeboxManager::with_lifetime(lifetime);
        let (app, db, remote) = setup_state(state, prefix).await;
        {
            let conn = db.lock().unwrap();
            let path: String = conn
                .query_row("SELECT file_path FROM tracks WHERE id = 't2'", [], |r| {
                    r.get(0)
                })
                .unwrap();
            for i in 0..80 {
                let (id, title) = (format!("s{i}"), format!("Song {i}"));
                let file = format!("{path}.{id}.flac");
                std::fs::write(&file, b"flac").unwrap();
                conn.execute(
                    "INSERT INTO tracks(id, library_id, file_path, title, duration)
                     VALUES(?1, 'lib1', ?2, ?3, 200)",
                    [&id, &file, &title],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO tracks_fts(track_id, title, artist, album, genre, composer, file_path)
                     VALUES(?1, ?2, '', '', '', '', ?3)",
                    [&id, &title, &file],
                )
                .unwrap();
            }
            boogiebox_db::upsert_setting(&conn, jukebox::SETTING, "true").unwrap();
        }
        let alice = seed_session(&db, "alice", "Alice", "user");
        let p = Party {
            app,
            db,
            remote,
            alice,
        };
        let load = json!({"items":[{"kind":"track","id":"t1"}]});
        let (status, _) = p
            .call("POST", "/api/remote/sessions/a/load", &p.alice, Some(load))
            .await;
        assert_eq!(status, StatusCode::OK);
        p
    }

    impl Party {
        async fn raw(
            &self,
            method: &str,
            uri: &str,
            headers: &[(&str, &str)],
            ip: &str,
            body: Option<Value>,
        ) -> (StatusCode, HeaderMap, Value) {
            let mut b = Request::builder()
                .method(method)
                .uri(uri)
                .header("content-type", "application/json")
                .extension(ConnectInfo(SocketAddr::new(ip.parse().unwrap(), 5000)));
            for (k, v) in headers {
                b = b.header(*k, *v);
            }
            let body = body.map_or(Body::empty(), |v| Body::from(v.to_string()));
            let (status, headers, body) = send_full(self.app.clone(), b.body(body).unwrap()).await;
            let json = serde_json::from_slice(&body).unwrap_or(Value::Null);
            (status, headers, json)
        }

        async fn call(
            &self,
            method: &str,
            uri: &str,
            cookie: &str,
            body: Option<Value>,
        ) -> (StatusCode, Value) {
            let (status, _, body) = self
                .raw(method, uri, &[("cookie", cookie)], "192.168.1.20", body)
                .await;
            (status, body)
        }

        async fn open(&self, body: Value) -> String {
            let (status, body) = self
                .call("POST", "/api/jukebox/a", &self.alice, Some(body))
                .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body["code"].as_str().unwrap().to_owned()
        }

        /// Joins from an address of their own and returns the cookie.
        async fn join(&self, code: &str, name: &str, n: usize) -> String {
            let (status, headers, body) = self
                .raw(
                    "POST",
                    "/api/jukebox/guest/join",
                    &[],
                    &format!("192.168.1.{}", 50 + n),
                    Some(json!({"code": code, "name": name})),
                )
                .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let cookie = headers["set-cookie"].to_str().unwrap();
            for part in ["HttpOnly", "SameSite=Strict", "Path=/api/jukebox/guest"] {
                assert!(cookie.contains(part), "{cookie}");
            }
            cookie.split(';').next().unwrap().to_owned()
        }

        async fn ask(&self, guest: &str, track: &str) -> (StatusCode, Value) {
            self.call(
                "POST",
                "/api/jukebox/guest/requests",
                guest,
                Some(json!({"trackId": track})),
            )
            .await
        }

        async fn state(&self, guest: &str) -> (StatusCode, Value) {
            self.call("GET", "/api/jukebox/guest/state", guest, None)
                .await
        }

        async fn host(&self) -> Value {
            self.call("GET", "/api/jukebox/a", &self.alice, None)
                .await
                .1
        }

        fn queue(&self) -> Vec<String> {
            let s = self.remote.session("a").unwrap().snapshot();
            s.queue.iter().map(|e| e.item.title().to_owned()).collect()
        }

        /// Waits for something the server does on its own.
        async fn until(&self, what: &str, check: impl Fn(&Self) -> bool) {
            for _ in 0..200 {
                if check(self) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("never happened: {what}");
        }

        async fn until_ended(&self, guest: &str) {
            for _ in 0..200 {
                if self.state(guest).await.0 == StatusCode::GONE {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("the jukebox goes on");
        }
    }

    const HOURS: Duration = Duration::from_secs(3600);

    #[tokio::test]
    async fn a_party_from_start_to_end() {
        let p = party("jukebox-party", HOURS).await;
        assert_eq!(p.host().await, json!({"active": false}));
        let code = p.open(json!({})).await;
        assert_eq!(code.len(), 32);
        let ann = p.join(&code, " Ann ", 1).await;
        let ben = p.join(&code, "Ben", 2).await;

        let (_, found) = p
            .call("GET", "/api/jukebox/guest/search?q=song%207", &ann, None)
            .await;
        let song = &found["songs"][0];
        assert!(song["title"].as_str().unwrap().starts_with("Song 7"));
        let fields: Vec<&str> = song
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            fields,
            ["album", "albumId", "artist", "duration", "id", "title"]
        );

        assert_eq!(
            p.ask(&ann, "s1").await,
            (StatusCode::OK, json!({"status": "added"}))
        );
        p.ask(&ann, "s2").await;
        p.ask(&ben, "s3").await;
        assert_eq!(p.queue(), ["Angel", "Song 1", "Song 3", "Song 2"]);

        let (_, seen) = p.state(&ann).await;
        assert_eq!(seen["name"], "Ann");
        assert_eq!(seen["nowPlaying"]["title"], "Angel");
        assert_eq!(seen["upNext"][0]["mine"], true);
        assert_eq!(seen["upNext"][1]["mine"], false);
        assert_eq!(seen["requests"].as_array().unwrap().len(), 2);
        let text = seen.to_string();
        for secret in ["Ben", "Alice", "alice", "flac", "guestId"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }

        // Each can take back their own songs only.
        let id = seen["requests"][0]["requestId"].as_str().unwrap();
        let uri = format!("/api/jukebox/guest/requests/{id}");
        assert_eq!(
            p.call("DELETE", &uri, &ben, None).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(p.call("DELETE", &uri, &ann, None).await.0, StatusCode::OK);
        assert_eq!(p.queue(), ["Angel", "Song 3", "Song 2"]);

        let host = p.host().await;
        assert_eq!(host["active"], true);
        assert!(host.get("code").is_none(), "shown once");
        assert_eq!(host["guests"][0]["name"], "Ann");
        assert_eq!(host["guests"][0]["waiting"], 1);

        // Blocking: no pass, no songs.
        let uri = format!(
            "/api/jukebox/a/guests/{}",
            host["guests"][1]["id"].as_str().unwrap()
        );
        assert_eq!(
            p.call("DELETE", &uri, &p.alice, None).await.0,
            StatusCode::OK
        );
        assert_eq!(p.state(&ben).await.0, StatusCode::GONE);
        assert_eq!(p.queue(), ["Angel", "Song 2"]);

        // A new code: the old one is dead, the guests stay.
        let number = p.host().await["codeNumber"].clone();
        let new_code = p.open(json!({})).await;
        assert_ne!(p.host().await["codeNumber"], number);
        let join = Some(json!({"code": code, "name": "Cat"}));
        let (status, _) = p.call("POST", "/api/jukebox/guest/join", "", join).await;
        assert_eq!(status, StatusCode::GONE);
        assert_eq!(p.state(&ann).await.0, StatusCode::OK);
        // Scanning again keeps the guest and changes the name.
        let join = Some(json!({"code": new_code, "name": "Anna"}));
        p.call("POST", "/api/jukebox/guest/join", &ann, join).await;
        let guests = p.host().await["guests"].clone();
        assert_eq!(guests.as_array().unwrap().len(), 1);
        assert_eq!(guests[0]["name"], "Anna");

        // Nothing of the code or a pass is kept.
        let dump = format!("{:?}", p.remote.session("a").unwrap().snapshot());
        assert!(!dump.contains(&new_code));

        assert_eq!(
            p.call("DELETE", "/api/jukebox/a", &p.alice, None).await.0,
            StatusCode::OK
        );
        p.until("the requests left the queue", |p| p.queue() == ["Angel"])
            .await;
        assert_eq!(p.host().await["active"], false);
    }

    #[tokio::test]
    async fn refusals_and_limits() {
        let p = party("jukebox-limits", HOURS).await;
        let code = p.open(json!({})).await;
        let ann = p.join(&code, "Ann", 0).await;
        let refused = |r: (StatusCode, Value)| r.1["code"].as_str().unwrap_or("-").to_owned();

        assert_eq!(
            refused(p.ask(&ann, "t1").await),
            "already_queued",
            "playing"
        );
        assert_eq!(refused(p.ask(&ann, "nope").await), "unknown_song");
        assert_eq!(refused(p.ask(&ann, "../x").await), "unknown_song");
        p.ask(&ann, "s0").await;
        let ben = p.join(&code, "Ben", 1).await;
        assert_eq!(refused(p.ask(&ben, "s0").await), "already_queued");
        // At once, and still no more than three.
        let all =
            futures_util::future::join_all(["s1", "s2", "s3", "s4"].map(|s| p.ask(&ann, s))).await;
        let added = all.iter().filter(|r| r.0 == StatusCode::OK).count();
        assert_eq!(added, 2);
        assert_eq!(refused(p.ask(&ann, "s9").await), "too_many_waiting");

        // A song that has just played.
        let alice = crate::remote::session::Controller {
            user_id: "alice".into(),
            username: "Alice".into(),
        };
        let session = p.remote.session("a").unwrap();
        session.send(Command::Next, alice, false).await.unwrap();
        for _ in 0..200 {
            if refused(p.ask(&ben, "t1").await) == "played_recently" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
        assert_eq!(refused(p.ask(&ben, "t1").await), "played_recently");

        // Searches.
        let search = "/api/jukebox/guest/search?q=song";
        for expected in [200, 200, 429] {
            let (status, _) = p.call("GET", search, &ben, None).await;
            assert_eq!(status.as_u16(), expected);
        }
        let long = format!("/api/jukebox/guest/search?q={}", "x".repeat(101));
        assert_eq!(
            p.call("GET", &long, &ann, None).await.0,
            StatusCode::BAD_REQUEST
        );

        // Guests, and the songs of all of them.
        let mut guests = vec![];
        for n in 2..MAX_GUESTS {
            guests.push(p.join(&code, "Guest", n).await);
        }
        let join = Some(json!({"code": code, "name": "Late"}));
        let late = p.call("POST", "/api/jukebox/guest/join", "", join).await;
        assert_eq!(refused(late), "too_many_guests");
        let mut full = 0;
        for (n, g) in guests.iter().enumerate() {
            for k in 0..3 {
                let r = refused(p.ask(g, &format!("s{}", 10 + (n * 3 + k) % 70)).await);
                full += usize::from(r == "queue_full");
            }
        }
        assert!(full > 0);
        // Besides the song that played and the one playing.
        assert_eq!(p.queue().len(), 2 + jukebox::MAX_WAITING);

        // Joining, per address; wrong codes count.
        let wrong = || Some(json!({"code": "wrong", "name": "X"}));
        let mut last = StatusCode::OK;
        for _ in 0..=JOINS_PER_MINUTE {
            let join = "/api/jukebox/guest/join";
            last = p.raw("POST", join, &[], "10.9.9.9", wrong()).await.0;
        }
        assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
        let bad = Some(json!({"code": code, "name": "a\nb"}));
        let (status, _) = p.call("POST", "/api/jukebox/guest/join", "", bad).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn the_host_approves_and_declines() {
        let p = party("jukebox-approve", HOURS).await;
        let mut events = p.remote.subscribe();
        let code = p.open(json!({"approve": true})).await;
        let ann = p.join(&code, "Ann", 1).await;
        for s in ["s1", "s2", "s3"] {
            assert_eq!(p.ask(&ann, s).await.1, json!({"status": "waiting"}));
        }
        assert_eq!(p.ask(&ann, "s4").await.1["code"], "too_many_waiting");
        assert_eq!(p.ask(&ann, "s1").await.1["code"], "already_queued");
        assert_eq!(p.queue(), ["Angel"]);
        let pending = p.host().await["pending"].clone();
        assert_eq!(pending[0]["name"], "Ann");
        assert_eq!(pending[0]["song"]["title"], "Song 1");
        let uri =
            |i: usize, what: &str| format!("/api/jukebox/a/requests/{}/{what}", pending[i]["id"]);
        // Bob isn't the host.
        let bob = seed_session(&p.db, "bob", "Bob", "admin");
        let (status, _) = p.call("POST", &uri(0, "approve"), &bob, None).await;
        assert_eq!(status, StatusCode::GONE);
        assert_eq!(
            p.call("GET", "/api/jukebox/a", &bob, None).await.1["active"],
            false
        );
        for (i, what) in [(0, "approve"), (1, "decline")] {
            let (status, _) = p.call("POST", &uri(i, what), &p.alice, None).await;
            assert_eq!(status, StatusCode::OK);
        }
        let (status, _) = p.call("POST", &uri(0, "approve"), &p.alice, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "decided already");
        assert_eq!(p.queue(), ["Angel", "Song 1"]);
        let (_, seen) = p.state(&ann).await;
        assert_eq!(seen["requests"][0]["status"], "added");
        assert_eq!(seen["requests"][1]["status"], "waiting");
        // The guest takes the last one back before the host decides.
        let id = seen["requests"][1]["requestId"].as_str().unwrap();
        let take_back = format!("/api/jukebox/guest/requests/{id}");
        assert_eq!(
            p.call("DELETE", &take_back, &ann, None).await.0,
            StatusCode::OK
        );
        assert_eq!(p.host().await["pending"], json!([]));
        // Approval off: straight in.
        let off = Some(json!({"approve": false}));
        assert_eq!(
            p.call("PATCH", "/api/jukebox/a", &p.alice, off).await.0,
            StatusCode::OK
        );
        assert_eq!(p.ask(&ann, "s5").await.1["status"], "added");

        let mut told = 0;
        while let Ok(e) = events.try_recv() {
            if let RemoteEvent::Jukebox { host_user_id, .. } = &e {
                assert_eq!(host_user_id, "alice");
                let json = serde_json::to_value(&e).unwrap();
                assert_eq!(json, json!({"type": "jukebox", "udn": "a"}));
                told += 1;
            }
        }
        assert!(told > 0);
    }

    #[tokio::test]
    async fn it_ends_when_the_speaker_or_the_permission_is_gone() {
        // Only on a speaker the user is using.
        let p = party("jukebox-ends", HOURS).await;
        for (udn, cookie) in [
            ("b", p.alice.clone()),
            ("a", seed_session(&p.db, "bob", "Bob", "user")),
        ] {
            let uri = format!("/api/jukebox/{udn}");
            let (status, body) = p.call("POST", &uri, &cookie, Some(json!({}))).await;
            assert_eq!(
                (status, &body["code"]),
                (StatusCode::CONFLICT, &json!("no_session"))
            );
        }
        let bob = seed_session(&p.db, "bob", "Bob", "user");
        let admin = seed_session(&p.db, "root", "Root", "admin");
        let play = |cookie: String| {
            let p = &p;
            async move {
                let load = json!({"items":[{"kind":"track","id":"t1"}], "takeover": true});
                p.call("POST", "/api/remote/sessions/a/load", &cookie, Some(load))
                    .await
            }
        };
        let start = || async {
            play(p.alice.clone()).await;
            let code = p.open(json!({})).await;
            let guest = p.join(&code, "Ann", 1).await;
            p.ask(&guest, "s1").await;
            assert_eq!(p.queue(), ["Angel", "Song 1"]);
            guest
        };

        // Another user takes over: the guests' songs don't follow into their music.
        let guest = start().await;
        play(bob.clone()).await;
        p.until_ended(&guest).await;
        p.until("requests gone", |p| p.queue() == ["Angel"]).await;
        assert_eq!(
            p.call("GET", "/api/jukebox/a", &bob, None).await.1["active"],
            false
        );

        // The host moves the music to another speaker.
        let guest = start().await;
        let to = Some(json!({"toUdn": "b", "takeover": true}));
        let (status, _) = p
            .call("POST", "/api/remote/sessions/a/transfer", &p.alice, to)
            .await;
        assert_eq!(status, StatusCode::OK);
        p.until_ended(&guest).await;
        assert_eq!(p.remote.session("b").unwrap().snapshot().queue.len(), 1);

        // An admin switches it off: everything answers as if it never existed.
        let guest = start().await;
        let off = Some(json!({"guestJukeboxEnabled": "false"}));
        let (status, body) = p.call("PUT", "/api/settings", &admin, off).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(p.state(&guest).await.0, StatusCode::NOT_FOUND);
        assert_eq!(
            p.call("GET", "/api/jukebox/a", &p.alice, None).await.0,
            StatusCode::NOT_FOUND
        );
        p.until("requests gone", |p| p.queue() == ["Angel"]).await;
        boogiebox_db::upsert_setting(&p.db.lock().unwrap(), jukebox::SETTING, "true").unwrap();
        assert_eq!(
            p.state(&guest).await.0,
            StatusCode::GONE,
            "over, not paused"
        );

        // The host's account is removed.
        let guest = start().await;
        let (status, _) = p
            .call("DELETE", "/api/admin/users/alice", &admin, None)
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(p.state(&guest).await.0, StatusCode::GONE);
    }

    #[tokio::test]
    async fn it_ends_by_itself() {
        let p = party("jukebox-expiry", Duration::from_millis(1500)).await;
        let code = p.open(json!({})).await;
        let guest = p.join(&code, "Ann", 1).await;
        p.ask(&guest, "s1").await;
        assert_eq!(p.state(&guest).await.0, StatusCode::OK);
        p.until_ended(&guest).await;
        p.until("requests gone", |p| p.queue() == ["Angel"]).await;
        let join = Some(json!({"code": code, "name": "Ben"}));
        let (status, _) = p.call("POST", "/api/jukebox/guest/join", "", join).await;
        assert_eq!(status, StatusCode::GONE);
    }

    #[tokio::test]
    async fn guests_follow_changes_as_they_happen() {
        use futures_util::StreamExt;
        let p = party("jukebox-events", HOURS).await;
        let code = p.open(json!({})).await;
        let ann = p.join(&code, "Ann", 1).await;
        let listen = || {
            let request = Request::builder()
                .uri("/api/jukebox/guest/events")
                .header("cookie", &ann)
                .extension(ConnectInfo(SocketAddr::from(([192, 168, 1, 51], 5000))))
                .body(Body::empty())
                .unwrap();
            tower::ServiceExt::oneshot(p.app.clone(), request)
        };
        let response = listen().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut events = response.into_body().into_data_stream();
        let mut next = async || {
            let wait = tokio::time::timeout(Duration::from_secs(5), events.next());
            let chunk = wait.await.expect("an event in time");
            chunk.map(|c| String::from_utf8(c.unwrap().to_vec()).unwrap())
        };
        assert!(next().await.unwrap().contains("Angel"));
        p.ask(&ann, "s1").await;
        let text = next().await.unwrap();
        assert!(
            text.contains("event: state") && text.contains("Song 1"),
            "{text}"
        );
        // Not without end: a guest can hold only so many.
        let mut held = vec![];
        for _ in 1..jukebox::MAX_STREAMS_PER_GUEST {
            held.push(listen().await.unwrap());
        }
        assert!(held.iter().all(|r| r.status() == StatusCode::OK));
        assert_eq!(
            listen().await.unwrap().status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        drop(held);
        assert_eq!(listen().await.unwrap().status(), StatusCode::OK);

        p.call("DELETE", "/api/jukebox/a", &p.alice, None).await;
        let mut last = next().await;
        while let Some(text) = last.filter(|t| !t.contains("event: ended")) {
            assert!(text.contains("event: state"), "{text}");
            last = next().await;
        }
        assert_eq!(next().await, None, "and the stream closes");
    }

    #[tokio::test]
    async fn only_the_home_network_and_only_with_a_pass() {
        let p = party("jukebox-network", HOURS).await;
        let code = p.open(json!({})).await;
        let ann = p.join(&code, "Ann", 1).await;
        let uri = "/api/jukebox/guest/state";
        // A user's session is not a pass, and a made-up pass is none either.
        assert_eq!(
            p.call("GET", uri, &p.alice, None).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            p.call("GET", uri, "bb_guest=abc", None).await.0,
            StatusCode::GONE
        );
        for (ip, forwarded, expected) in [
            ("192.168.1.20", None, 200),
            ("::ffff:192.168.1.20", None, 200),
            ("8.8.8.8", None, 403),
            ("2001:db8::1", None, 403),
            ("127.0.0.1", Some(("x-forwarded-for", "192.168.1.9")), 200),
            (
                "127.0.0.1",
                Some(("x-forwarded-for", "192.168.1.9, 8.8.8.8")),
                403,
            ),
            ("127.0.0.1", Some(("x-forwarded-for", "unknown")), 403),
            ("127.0.0.1", Some(("x-real-ip", "8.8.8.8")), 403),
            ("127.0.0.1", Some(("cf-connecting-ip", "8.8.8.8")), 403),
            (
                "127.0.0.1",
                Some(("forwarded", "for=10.0.0.5;proto=http")),
                200,
            ),
            (
                "127.0.0.1",
                Some(("forwarded", "for=\"[fd00::5]:80\"")),
                200,
            ),
            (
                "127.0.0.1",
                Some(("forwarded", "proto=http;For=\"[2001:db8::1]:80\"")),
                403,
            ),
            ("127.0.0.1", Some(("forwarded", "for=_hidden")), 403),
        ] {
            let mut headers = vec![("cookie", ann.as_str())];
            headers.extend(forwarded);
            let (status, _, _) = p.raw("GET", uri, &headers, ip, None).await;
            assert_eq!(status.as_u16(), expected, "{ip} {forwarded:?}");
        }
        // Covers come through the guest's own route.
        let art = "/api/jukebox/guest/art/nope";
        assert_eq!(
            p.call("GET", art, "", None).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            p.call("GET", art, &ann, None).await.0,
            StatusCode::NOT_FOUND
        );
    }
}
