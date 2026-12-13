//! End-to-end `/rest` and credential-API tests against the full router and a temp database.

use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    Router,
};
use rusqlite::params;
use serde_json::Value as Json;

use crate::test_support::{
    json_body, new_test_app_with_pool, seed_admin_session, seed_user_session, send, send_full,
};
use crate::DbPool;

const PASSWORD: &str = "Groove!2026";

struct Fixture {
    app: Router,
    pool: DbPool,
    cookie: String,
    lib_dir: std::path::PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.lib_dir);
    }
}

fn seed_library(pool: &DbPool) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("bb-subsonic-lib-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(dir.join("Band/Album")).unwrap();
    std::fs::write(dir.join("Band/Album/01.mp3"), b"0123456789abcdef").unwrap();
    std::fs::write(dir.join("Band/Album/02.mp3"), b"second track bytes").unwrap();
    let outside =
        std::env::temp_dir().join(format!("bb-subsonic-outside-{}.mp3", uuid::Uuid::now_v7()));
    std::fs::write(&outside, b"outside").unwrap();
    let conn = pool.lock().unwrap();
    conn.execute(
        "INSERT INTO libraries(id, path, name, last_scan) VALUES ('lib1', ?1, 'Music', '2026-05-01 00:00:00')",
        params![dir.to_string_lossy()],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO artists(id, name) VALUES ('ar1', 'The Band'), ('ar2', 'Guest');
         INSERT INTO albums(id, title, artist_id, year, added_at) VALUES ('al1', 'Album', 'ar1', 2001, '2026-01-01 00:00:00');",
    )
    .unwrap();
    for (id, artist, title, file, n, genre) in [
        (
            "t1",
            "ar1",
            "Opening",
            dir.join("Band/Album/01.mp3"),
            1,
            "Rock",
        ),
        (
            "t2",
            "ar2",
            "Closing",
            dir.join("Band/Album/02.mp3"),
            2,
            "Rock, Pop",
        ),
        ("t3", "ar1", "Escapee", outside.clone(), 3, "Rock"),
    ] {
        conn.execute(
            "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, track_number, duration,
                                bitrate, genre, year, file_size)
             VALUES (?1, 'lib1', ?2, 'al1', ?3, ?4, ?5, 10, 320, ?6, 2001, 16)",
            params![id, artist, title, file.to_string_lossy(), n, genre],
        )
        .unwrap();
    }
    dir
}

impl Fixture {
    async fn new(prefix: &str) -> Self {
        let (app, pool) = new_test_app_with_pool(prefix);
        let cookie = seed_user_session(&pool, "u1");
        let lib_dir = seed_library(&pool);
        pool.lock()
            .unwrap()
            .execute(
                "INSERT INTO settings(key, value) VALUES ('subsonicApiEnabled', 'true')",
                [],
            )
            .unwrap();
        let fx = Fixture {
            app,
            pool,
            cookie,
            lib_dir,
        };
        let (status, body) = fx
            .put_password(
                &fx.cookie.clone(),
                "/api/subsonic/credentials/password",
                PASSWORD,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        fx
    }

    async fn put_password(&self, cookie: &str, uri: &str, password: &str) -> (StatusCode, Vec<u8>) {
        send(
            self.app.clone(),
            Request::builder()
                .method("PUT")
                .uri(uri)
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(
                    serde_json::json!({ "password": password }).to_string(),
                ))
                .unwrap(),
        )
        .await
    }

    /// GET `/rest/{method}` as u1 with JSON output.
    async fn rest(&self, method: &str, query: &str) -> Json {
        let (status, body) = send(
            self.app.clone(),
            Request::builder()
                .uri(format!(
                    "/rest/{method}?u=u1&p={}&v=1.16.1&c=test&f=json&{query}",
                    urlencode(PASSWORD)
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        json_body(&body)["subsonic-response"].clone()
    }

    async fn raw(&self, uri: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        send_full(
            self.app.clone(),
            Request::builder().uri(uri).body(Body::empty()).unwrap(),
        )
        .await
    }

    fn auth(&self) -> String {
        format!("u=u1&p={}&v=1.16.1&c=test", urlencode(PASSWORD))
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[tokio::test]
async fn disabled_api_and_missing_credentials_fail_with_subsonic_errors() {
    let (app, _pool) = new_test_app_with_pool("subsonic-disabled");
    let (status, body) = send(
        app.clone(),
        Request::builder()
            .uri("/rest/ping.view?u=a&p=b")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let xml = String::from_utf8(body).unwrap();
    assert!(
        xml.contains("status=\"failed\"") && xml.contains("code=\"0\""),
        "{xml}"
    );
    let (_, body) = send(
        app,
        Request::builder()
            .uri("/rest/getOpenSubsonicExtensions?f=json")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(json_body(&body)["subsonic-response"]["status"], "failed");
}

#[tokio::test]
async fn extensions_are_listed_without_credentials_when_enabled() {
    let fx = Fixture::new("subsonic-extensions").await;
    let (_, body) = send(
        fx.app.clone(),
        Request::builder()
            .uri("/rest/getOpenSubsonicExtensions.view?f=json")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let root = &json_body(&body)["subsonic-response"];
    assert_eq!(root["status"], "ok");
    assert_eq!(root["openSubsonicExtensions"][0]["versions"][0], 1);
    assert!(root["openSubsonicExtensions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["name"] == "sonicSimilarity" && x["versions"][0] == 1));
    // Everything else still needs credentials.
    let (_, body) = send(
        fx.app.clone(),
        Request::builder()
            .uri("/rest/getArtists?f=json")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(json_body(&body)["subsonic-response"]["error"]["code"], 10);
}

#[tokio::test]
async fn credentials_api_enforces_rules_and_reports_status() {
    let fx = Fixture::new("subsonic-creds").await;
    for (pw, rule) in [("short!", "too_short"), ("NoSymbols1", "needs_symbol")] {
        let (status, body) = fx
            .put_password(&fx.cookie, "/api/subsonic/credentials/password", pw)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(json_body(&body)["rule"], rule);
    }
    let (status, body) = send(
        fx.app.clone(),
        Request::builder()
            .uri("/api/subsonic/credentials")
            .header("cookie", fx.cookie.clone())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let info = json_body(&body);
    assert_eq!(info["enabled"], true);
    assert_eq!(info["hasPassword"], true);
    assert!(info.get("password").is_none());
    assert!(info["serverUrls"].is_array());

    // Wrong password is rejected; the right one works; clearing disconnects.
    let (_, body) = send(
        fx.app.clone(),
        Request::builder()
            .uri("/rest/ping?u=u1&p=nope&f=json")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(json_body(&body)["subsonic-response"]["error"]["code"], 40);
    assert_eq!(fx.rest("ping", "").await["status"], "ok");
    let (status, _) = send(
        fx.app.clone(),
        Request::builder()
            .method("DELETE")
            .uri("/api/subsonic/credentials/password")
            .header("cookie", fx.cookie.clone())
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fx.rest("ping", "").await["error"]["code"], 40);
}

#[tokio::test]
async fn admin_can_set_others_password_but_users_cannot() {
    let fx = Fixture::new("subsonic-admin").await;
    let admin = seed_admin_session(&fx.pool, "boss");
    let (status, _) = fx
        .put_password(
            &fx.cookie,
            "/api/admin/users/boss/subsonic-password",
            "Hijack!123",
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = fx
        .put_password(
            &admin,
            "/api/admin/users/u1/subsonic-password",
            "Reset!2026",
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = fx
        .put_password(
            &admin,
            "/api/admin/users/ghost/subsonic-password",
            "Reset!2026",
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, body) = send(
        fx.app.clone(),
        Request::builder()
            .uri("/rest/ping?u=u1&p=Reset!2026&f=json")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(json_body(&body)["subsonic-response"]["status"], "ok");
    let (status, body) = send(
        fx.app.clone(),
        Request::builder()
            .uri("/api/admin/users")
            .header("cookie", admin)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let users = json_body(&body);
    let u1 = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == "u1")
        .unwrap()
        .clone();
    assert_eq!(u1["hasSubsonicPassword"], true);
}

#[tokio::test]
async fn system_and_browsing_methods() {
    let fx = Fixture::new("subsonic-browse").await;
    let ping = fx.rest("ping", "").await;
    assert_eq!(ping["version"], "1.16.1");
    assert_eq!(ping["type"], "boogiebox");
    assert_eq!(ping["openSubsonic"], true);
    assert_eq!(fx.rest("getLicense", "").await["license"]["valid"], true);
    assert_eq!(
        fx.rest("getOpenSubsonicExtensions", "").await["openSubsonicExtensions"][0]["name"],
        "formPost"
    );

    let folders = fx.rest("getMusicFolders", "").await;
    assert_eq!(folders["musicFolders"]["musicFolder"][0]["id"], 1);
    assert_eq!(folders["musicFolders"]["musicFolder"][0]["name"], "Music");

    let user = fx.rest("getUser", "username=u1").await;
    assert_eq!(user["user"]["streamRole"], true);
    assert_eq!(user["user"]["folder"][0], 1);
    assert_eq!(
        fx.rest("getUser", "username=someoneelse").await["error"]["code"],
        50
    );

    let artists = fx.rest("getArtists", "").await;
    let index = &artists["artists"]["index"][0];
    assert_eq!(index["name"], "B"); // "The Band" sorts under B
    assert_eq!(index["artist"][0]["id"], "ar1");
    assert_eq!(index["artist"][0]["albumCount"], 1);
    assert_eq!(
        fx.rest("getArtists", "musicFolderId=9").await["error"]["code"],
        70
    );
    assert_eq!(
        fx.rest("getIndexes", "").await["indexes"]["lastModified"],
        1_777_593_600_000i64
    );
    assert!(
        fx.rest("getIndexes", "ifModifiedSince=1777593600000").await["indexes"]["index"].is_null()
    );

    let artist = fx.rest("getArtist", "id=ar1").await;
    assert_eq!(artist["artist"]["album"][0]["id"], "al1");
    assert_eq!(fx.rest("getArtist", "id=nope").await["error"]["code"], 70);
    assert_eq!(fx.rest("getArtist", "").await["error"]["code"], 10);

    let album = fx.rest("getAlbum", "id=al1").await["album"].clone();
    assert_eq!(album["songCount"], 3);
    let song = &album["song"][0];
    assert_eq!(song["id"], "t1");
    assert_eq!(song["coverArt"], "al-al1");
    assert_eq!(song["path"], "The Band/Album/01 - Opening.mp3");
    assert!(!album
        .to_string()
        .contains(&fx.lib_dir.to_string_lossy().replace('\\', "\\\\")));

    assert_eq!(fx.rest("getSong", "id=t2").await["song"]["artist"], "Guest");
    let genres = fx.rest("getGenres", "").await;
    let names: Vec<String> = genres["genres"]["genre"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["value"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["Pop", "Rock"]);

    let dir = fx.rest("getMusicDirectory", "id=ar1").await;
    assert_eq!(dir["directory"]["child"][0]["isDir"], true);
    let dir = fx.rest("getMusicDirectory", "id=al1").await;
    assert_eq!(dir["directory"]["child"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn lists_search_and_playlists() {
    let fx = Fixture::new("subsonic-lists").await;
    let list = fx.rest("getAlbumList2", "type=newest&size=5").await;
    assert_eq!(list["albumList2"]["album"][0]["id"], "al1");
    assert_eq!(
        fx.rest("getAlbumList", "type=alphabeticalByName").await["albumList"]["album"][0]["isDir"],
        true
    );
    assert_eq!(
        fx.rest("getAlbumList2", "type=byYear").await["error"]["code"],
        10
    );
    assert_eq!(
        fx.rest("getAlbumList2", "type=weird").await["error"]["code"],
        0
    );
    assert_eq!(
        fx.rest("getRandomSongs", "size=2").await["randomSongs"]["song"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        fx.rest("getSongsByGenre", "genre=Pop").await["songsByGenre"]["song"][0]["id"],
        "t2"
    );

    // Sync shape: empty query pages through every song in a stable order.
    let page1 = fx
        .rest(
            "search3",
            "query=%22%22&songCount=2&songOffset=0&artistCount=0&albumCount=0",
        )
        .await;
    let page2 = fx.rest("search3", "query=&songCount=2&songOffset=2").await;
    let ids: Vec<String> = page1["searchResult3"]["song"]
        .as_array()
        .unwrap()
        .iter()
        .chain(page2["searchResult3"]["song"].as_array().unwrap())
        .map(|s| s["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, ["t1", "t2", "t3"]);
    assert!(page1["searchResult3"]["artist"].is_null());
    assert_eq!(page2["searchResult3"]["album"][0]["id"], "al1");
    assert_eq!(
        fx.rest("search2", "query=band").await["searchResult2"]["artist"][0]["id"],
        "ar1"
    );

    assert!(fx.rest("getStarred2", "").await["starred2"].is_object());
    assert!(fx.rest("getNowPlaying", "").await["nowPlaying"].is_object());

    {
        let conn = fx.pool.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO users(id, username, role) VALUES ('u2', 'other', 'user');
             INSERT INTO playlists(id, user_id, name, description) VALUES ('p1', 'u1', 'Mine', 'desc'), ('p2', 'u2', 'Theirs', '');
             INSERT INTO playlist_tracks(id, playlist_id, track_id, position) VALUES ('pt1', 'p1', 't2', 0), ('pt2', 'p1', 't1', 1);",
        )
        .unwrap();
    }
    let lists = fx.rest("getPlaylists", "").await;
    let pl = &lists["playlists"]["playlist"];
    assert_eq!(pl.as_array().unwrap().len(), 1);
    assert_eq!(pl[0]["owner"], "u1");
    assert_eq!(pl[0]["songCount"], 2);
    assert_eq!(pl[0]["coverArt"], "al-al1");
    let one = fx.rest("getPlaylist", "id=p1").await;
    assert_eq!(one["playlist"]["entry"][0]["id"], "t2");
    assert_eq!(fx.rest("getPlaylist", "id=p2").await["error"]["code"], 70);
    assert_eq!(
        fx.rest("getPlaylists", "username=other").await["error"]["code"],
        50
    );
}

#[tokio::test]
async fn streaming_download_scrobble_and_cover_art() {
    let fx = Fixture::new("subsonic-media").await;
    let (status, headers, body) = fx.raw(&format!("/rest/stream?{}&id=t1", fx.auth())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mpeg");
    assert_eq!(body, b"0123456789abcdef");

    let (status, _, body) = send_full(
        fx.app.clone(),
        Request::builder()
            .uri(format!("/rest/stream.view?{}&id=t1", fx.auth()))
            .header(header::RANGE, "bytes=0-3")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body, b"0123");

    let (status, headers, _) = fx.raw(&format!("/rest/download?{}&id=t2", fx.auth())).await;
    assert_eq!(status, StatusCode::OK);
    let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(disposition.contains("02 - Closing.mp3"), "{disposition}");

    // Transcodes (HEAD: headers only, no encoder spawned). 10 s at 128 kbps = 160000 bytes.
    let resp = tower::ServiceExt::oneshot(
        fx.app.clone(),
        Request::builder()
            .method("HEAD")
            .uri(format!("/rest/stream?{}&id=t1&maxBitRate=128", fx.auth()))
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(resp.headers()[header::CONTENT_TYPE], "audio/mpeg");
    assert_eq!(resp.headers()[header::CONTENT_LENGTH], "160000");
    let resp = tower::ServiceExt::oneshot(
        fx.app.clone(),
        Request::builder()
            .method("HEAD")
            .uri(format!("/rest/stream?{}&id=t1", fx.auth()))
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(resp.headers()[header::CONTENT_LENGTH], "16");

    // A track whose file sits outside its library is never served.
    let (_, _, body) = fx.raw(&format!("/rest/stream?{}&id=t3", fx.auth())).await;
    assert!(String::from_utf8_lossy(&body).contains("code=\"70\""));

    // POST form + scrobble with a client timestamp.
    let (status, body) = send(
        fx.app.clone(),
        Request::builder()
            .method("POST")
            .uri("/rest/scrobble")
            .header("content-type", "application/x-www-form-urlencoded")
            .body(Body::from(format!(
                "{}&f=json&id=t1&id=t2&time=1780000000000&time=1780000300000",
                fx.auth()
            )))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_body(&body)["subsonic-response"]["status"], "ok");
    // A resend of the same play is ignored.
    assert_eq!(
        fx.rest("scrobble", "id=t1&time=1780000005000").await["status"],
        "ok"
    );
    assert_eq!(
        fx.rest("scrobble", "id=t1&submission=false").await["status"],
        "ok"
    );
    assert_eq!(fx.rest("scrobble", "id=missing").await["error"]["code"], 70);
    {
        let conn = fx.pool.lock().unwrap();
        let history: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM play_history WHERE user_id = 'u1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(history, 2);
        let plays: i64 = conn
            .query_row("SELECT play_count FROM tracks WHERE id = 't1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(plays, 1);
    }
    let song = fx.rest("getSong", "id=t1").await;
    assert_eq!(song["song"]["played"], "2026-05-28T20:26:40Z");

    // No cached art in the test data folder → Subsonic "not found", never an HTML page.
    let (status, headers, body) = fx
        .raw(&format!(
            "/rest/getCoverArt?{}&id=al-al1&size=64",
            fx.auth()
        ))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .starts_with("text/xml"));
    assert!(String::from_utf8_lossy(&body).contains("code=\"70\""));
}

#[tokio::test]
async fn unknown_and_unsupported_methods_return_subsonic_errors() {
    let fx = Fixture::new("subsonic-unknown").await;
    assert_eq!(
        fx.rest("getPodcasts", "").await["error"]["message"],
        "Not supported by BoogieBox"
    );
    let unknown = fx.rest("doesNotExist", "").await;
    assert_eq!(unknown["error"]["code"], 0);
    let (_, headers, _) = fx.raw(&format!("/rest/doesNotExist?{}", fx.auth())).await;
    assert!(headers[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .starts_with("text/xml"));
    let jsonp = send(
        fx.app.clone(),
        Request::builder()
            .uri(format!("/rest/ping?{}&f=jsonp&callback=cb", fx.auth()))
            .body(Body::empty())
            .unwrap(),
    )
    .await
    .1;
    assert!(String::from_utf8(jsonp).unwrap().starts_with("cb({"));
}

// ── Phase 2 ──────────────────────────────────────────────────────────────────

fn data_folder(pool: &DbPool) -> std::path::PathBuf {
    let file: String = pool
        .lock()
        .unwrap()
        .query_row(
            "SELECT file FROM pragma_database_list WHERE name = 'main'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    std::path::PathBuf::from(file)
        .parent()
        .unwrap()
        .to_path_buf()
}

#[tokio::test]
async fn stars_and_ratings_round_trip() {
    let fx = Fixture::new("subsonic-stars").await;
    assert_eq!(
        fx.rest("star", "id=t1&albumId=al1&artistId=ar1").await["status"],
        "ok"
    );
    // A bare id resolves to an album when it is not a song.
    assert_eq!(fx.rest("star", "id=al1").await["status"], "ok");
    let starred = fx.rest("getStarred2", "").await["starred2"].clone();
    assert_eq!(starred["song"][0]["id"], "t1");
    assert_eq!(starred["album"][0]["id"], "al1");
    assert_eq!(starred["artist"][0]["id"], "ar1");
    assert!(fx.rest("getSong", "id=t1").await["song"]["starred"].is_string());
    assert_eq!(fx.rest("unstar", "id=t1").await["status"], "ok");
    assert!(fx.rest("getStarred2", "").await["starred2"]["song"].is_null());
    assert_eq!(fx.rest("star", "id=nope").await["error"]["code"], 70);
    assert_eq!(fx.rest("star", "albumId=ar1").await["error"]["code"], 70);
    assert_eq!(fx.rest("star", "").await["error"]["code"], 10);

    assert_eq!(fx.rest("setRating", "id=t1&rating=4").await["status"], "ok");
    assert_eq!(fx.rest("getSong", "id=t1").await["song"]["userRating"], 4);
    assert_eq!(
        fx.rest("setRating", "id=al1&rating=2").await["status"],
        "ok"
    );
    assert_eq!(
        fx.rest("getAlbum", "id=al1").await["album"]["userRating"],
        2
    );
    assert_eq!(fx.rest("setRating", "id=t1&rating=0").await["status"], "ok");
    assert!(fx.rest("getSong", "id=t1").await["song"]["userRating"].is_null());
    assert_eq!(
        fx.rest("setRating", "id=t1&rating=7").await["error"]["code"],
        0
    );
    assert_eq!(fx.rest("setRating", "id=t1").await["error"]["code"], 10);
    assert_eq!(
        fx.rest("setRating", "id=zz&rating=3").await["error"]["code"],
        70
    );
}

#[tokio::test]
async fn album_ids_merged_away_by_a_scan_answer_as_the_album_they_became() {
    let fx = Fixture::new("subsonic-album-alias").await;
    fx.pool
        .lock()
        .unwrap()
        .execute_batch(
            "INSERT INTO album_aliases(old_id, album_id) VALUES ('al-old', 'al1');
             UPDATE albums SET edition_label = '2010 Deluxe', original_year = 1984 WHERE id = 'al1';",
        )
        .unwrap();
    let album = fx.rest("getAlbum", "id=al-old").await["album"].clone();
    assert_eq!(album["id"], "al1");
    assert_eq!(album["version"], "2010 Deluxe");
    assert_eq!(album["originalReleaseDate"]["year"], 1984);
    assert_eq!(fx.rest("star", "albumId=al-old").await["status"], "ok");
    assert_eq!(fx.rest("star", "id=al-old").await["status"], "ok");
    assert_eq!(
        fx.rest("getStarred2", "").await["starred2"]["album"][0]["id"],
        "al1"
    );
    assert_eq!(
        fx.rest("setRating", "id=al-old&rating=3").await["status"],
        "ok"
    );
    assert_eq!(
        fx.rest("getAlbum", "id=al1").await["album"]["userRating"],
        3
    );
}

#[tokio::test]
async fn playlists_can_be_created_edited_and_deleted() {
    let fx = Fixture::new("subsonic-playlist-writes").await;
    let created = fx
        .rest("createPlaylist", "name=Road&songId=t1&songId=t2&songId=t1")
        .await;
    let pl = &created["playlist"];
    assert_eq!(pl["name"], "Road");
    assert_eq!(pl["songCount"], 2);
    let id = pl["id"].as_str().unwrap().to_owned();
    // BoogieBox names are unique per user; apps don't expect that.
    assert_eq!(
        fx.rest("createPlaylist", "name=Road").await["playlist"]["name"],
        "Road (2)"
    );

    let update = format!(
        "playlistId={id}&name=Renamed&comment=Long+drive&songIndexToRemove=0&songIdToAdd=t3"
    );
    assert_eq!(fx.rest("updatePlaylist", &update).await["status"], "ok");
    let pl = fx.rest("getPlaylist", &format!("id={id}")).await["playlist"].clone();
    assert_eq!(pl["name"], "Renamed");
    assert_eq!(pl["comment"], "Long drive");
    let entries: Vec<&str> = pl["entry"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert_eq!(entries, ["t2", "t3"]);

    // createPlaylist with playlistId replaces the entries.
    let replaced = fx
        .rest("createPlaylist", &format!("playlistId={id}&songId=t3"))
        .await;
    assert_eq!(replaced["playlist"]["songCount"], 1);
    assert_eq!(
        fx.rest("updatePlaylist", &format!("playlistId={id}&name=Road+(2)"))
            .await["error"]["code"],
        0
    );
    assert_eq!(
        fx.rest(
            "updatePlaylist",
            &format!("playlistId={id}&songIndexToRemove=x")
        )
        .await["error"]["code"],
        0
    );

    {
        let conn = fx.pool.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO users(id, username, role) VALUES ('u2', 'other', 'user');
             INSERT INTO playlists(id, user_id, name) VALUES ('p2', 'u2', 'Theirs');",
        )
        .unwrap();
    }
    assert_eq!(
        fx.rest("updatePlaylist", "playlistId=p2&name=Mine").await["error"]["code"],
        70
    );
    assert_eq!(
        fx.rest("deletePlaylist", "id=p2").await["error"]["code"],
        70
    );
    assert_eq!(
        fx.rest("deletePlaylist", &format!("id={id}")).await["status"],
        "ok"
    );
    assert_eq!(
        fx.rest("getPlaylist", &format!("id={id}")).await["error"]["code"],
        70
    );
    assert_eq!(fx.rest("createPlaylist", "").await["error"]["code"], 10);
}

#[tokio::test]
async fn smart_playlists_are_read_only_and_refresh_on_open() {
    let fx = Fixture::new("subsonic-smart-playlist").await;
    let id = {
        let conn = fx.pool.lock().unwrap();
        let rules = boogiebox_db::smart_playlists::parse_definition(
            r#"{"schemaVersion":1,
                "root":{"mode":"all","children":[{"field":"genre","operator":"is","value":"Pop"}]},
                "sort":[{"field":"title","direction":"asc"}]}"#,
        )
        .unwrap();
        boogiebox_db::smart_playlists::create_smart_playlist(&conn, "Pop", "", "u1", &rules)
            .unwrap()
            .id
            .to_string()
    };
    let entries = |pl: &serde_json::Value| -> Vec<String> {
        pl["entry"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|e| e["id"].as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    let listed = fx.rest("getPlaylists", "").await;
    let smart = listed["playlists"]["playlist"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == id.as_str())
        .unwrap()
        .clone();
    assert_eq!(smart["readonly"], true);
    let pl = fx.rest("getPlaylist", &format!("id={id}")).await["playlist"].clone();
    assert_eq!(entries(&pl), ["t2"]);

    for (method, query) in [
        ("updatePlaylist", format!("playlistId={id}&songIdToAdd=t1")),
        (
            "updatePlaylist",
            format!("playlistId={id}&songIndexToRemove=0"),
        ),
        ("createPlaylist", format!("playlistId={id}&songId=t1")),
    ] {
        let error = fx.rest(method, &query).await["error"].clone();
        assert_eq!(error["code"], 50, "{method} {query}");
        assert_eq!(error["message"], "Smart playlists are read-only");
    }
    assert_eq!(
        fx.rest("updatePlaylist", &format!("playlistId={id}&name=Poppy"))
            .await["status"],
        "ok"
    );

    fx.pool
        .lock()
        .unwrap()
        .execute("UPDATE tracks SET genre = 'Pop' WHERE id = 't1'", [])
        .unwrap();
    let pl = fx.rest("getPlaylist", &format!("id={id}")).await["playlist"].clone();
    assert_eq!(pl["name"], "Poppy");
    assert_eq!(entries(&pl), ["t2", "t1"], "Closing, Opening by title");
}

#[tokio::test]
async fn boogiemix_playlist_lists_and_streams_own_mixes_only() {
    let fx = Fixture::new("subsonic-boogiemix").await;
    let mix_dir = data_folder(&fx.pool).join("mix-outputs");
    std::fs::create_dir_all(&mix_dir).unwrap();
    let inside = mix_dir.join("friday.mp3");
    std::fs::write(&inside, b"mix bytes").unwrap();
    let outside = std::env::temp_dir().join(format!("bb-mix-outside-{}.mp3", uuid::Uuid::now_v7()));
    std::fs::write(&outside, b"nope").unwrap();
    {
        let conn = fx.pool.lock().unwrap();
        conn.execute_batch("INSERT INTO users(id, username, role) VALUES ('u2', 'other', 'user');")
            .unwrap();
        conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        for (id, user, path, name, created) in [
            (
                "m1",
                "u1",
                inside.to_string_lossy().into_owned(),
                "Friday",
                "2026-01-01 00:00:00",
            ),
            (
                "m2",
                "u1",
                outside.to_string_lossy().into_owned(),
                "Escaped",
                "2026-01-02 00:00:00",
            ),
            (
                "m3",
                "u2",
                inside.to_string_lossy().into_owned(),
                "Theirs",
                "2026-01-03 00:00:00",
            ),
        ] {
            conn.execute(
                "INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name, name, cover_album_ids,
                                         source_playlist_name, duration_sec, file_size_bytes, format, created_at)
                 VALUES (?1, ?1, NULL, ?2, ?3, 'f.mp3', ?4, '[\"al1\"]', 'Party', 1800, 9, 'mp3', ?5)",
                params![id, user, path, name, created],
            )
            .unwrap();
        }
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    }

    let lists = fx.rest("getPlaylists", "").await;
    let mix_pl = lists["playlists"]["playlist"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "bm-mixes")
        .unwrap()
        .clone();
    assert_eq!(mix_pl["name"], "BoogieMix");
    assert_eq!(mix_pl["readonly"], true);
    assert_eq!(mix_pl["songCount"], 2);
    assert_eq!(mix_pl["coverArt"], "al-al1");

    let entries = fx.rest("getPlaylist", "id=bm-mixes").await["playlist"]["entry"].clone();
    assert_eq!(entries[0]["id"], "mx-m2");
    assert_eq!(entries[1]["id"], "mx-m1");
    assert_eq!(entries[1]["album"], "BoogieMix");
    assert_eq!(entries[1]["coverArt"], "al-al1");
    assert_eq!(entries[1]["comment"], "Mixed from Party");
    assert_eq!(entries[1]["path"], "BoogieMix/Friday.mp3");
    assert_eq!(
        fx.rest("getSong", "id=mx-m1").await["song"]["title"],
        "Friday"
    );
    assert_eq!(fx.rest("getSong", "id=mx-m3").await["error"]["code"], 70);

    let (status, _, body) = fx
        .raw(&format!("/rest/stream?{}&id=mx-m1", fx.auth()))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"mix bytes");
    let (_, headers, _) = fx
        .raw(&format!("/rest/download?{}&id=mx-m1", fx.auth()))
        .await;
    assert!(headers[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .contains("Friday.mp3"));
    let (_, _, body) = fx
        .raw(&format!("/rest/stream?{}&id=mx-m2", fx.auth()))
        .await;
    assert!(
        String::from_utf8_lossy(&body).contains("code=\"70\""),
        "outside the mix folder"
    );
    let (_, _, body) = fx
        .raw(&format!("/rest/stream?{}&id=mx-m3", fx.auth()))
        .await;
    assert!(
        String::from_utf8_lossy(&body).contains("code=\"70\""),
        "another user's mix"
    );

    assert_eq!(fx.rest("scrobble", "id=mx-m1").await["status"], "ok");
    let history: i64 = fx
        .pool
        .lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM play_history", [], |r| r.get(0))
        .unwrap();
    assert_eq!(history, 0, "mixes are not counted as plays");
    assert_eq!(
        fx.rest("updatePlaylist", "playlistId=bm-mixes&name=x")
            .await["error"]["code"],
        50
    );
    assert_eq!(
        fx.rest("deletePlaylist", "id=bm-mixes").await["error"]["code"],
        50
    );
    assert_eq!(
        fx.rest("createPlaylist", "playlistId=bm-mixes&songId=t1")
            .await["error"]["code"],
        50
    );
    assert_eq!(fx.rest("star", "id=mx-m1").await["error"]["code"], 0);
    assert_eq!(
        fx.rest("setRating", "id=mx-m1&rating=3").await["error"]["code"],
        0
    );
    let _ = std::fs::remove_file(&outside);
}

#[tokio::test]
async fn lyrics_info_similar_top_and_now_playing() {
    let fx = Fixture::new("subsonic-info").await;
    {
        let conn = fx.pool.lock().unwrap();
        conn.execute_batch(
            r#"INSERT INTO lyrics_cache(track_id, artist, title, lyrics, synced_lyrics, source) VALUES
                 ('t1', 'The Band', 'Opening', 'Hello
World', '[{"time":1.5,"text":"Hello"},{"time":3,"text":"World"}]', 'lrclib');
               UPDATE artists SET description = 'A band.' WHERE id = 'ar1';
               UPDATE albums SET description = 'Notes.' WHERE id = 'al1';
               UPDATE tracks SET play_count = 9 WHERE id = 't3';"#,
        )
        .unwrap();
    }
    let lyrics = fx.rest("getLyrics", "artist=the+band&title=opening").await;
    assert_eq!(lyrics["lyrics"]["value"], "Hello\nWorld");
    assert!(fx.rest("getLyrics", "artist=x&title=y").await["lyrics"]["value"].is_null());

    let structured =
        fx.rest("getLyricsBySongId", "id=t1").await["lyricsList"]["structuredLyrics"][0].clone();
    assert_eq!(structured["synced"], true);
    assert_eq!(structured["displayTitle"], "Opening");
    assert_eq!(structured["line"][0]["start"], 1500);
    assert_eq!(structured["line"][1]["value"], "World");
    assert_eq!(
        fx.rest("getLyricsBySongId", "id=nope").await["error"]["code"],
        70
    );
    let ext = fx.rest("getOpenSubsonicExtensions", "").await;
    assert!(ext["openSubsonicExtensions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == "songLyrics"));

    let info = fx.rest("getArtistInfo2", "id=ar1").await["artistInfo2"].clone();
    assert_eq!(info["biography"], "A band.");
    assert_eq!(
        fx.rest("getArtistInfo", "id=ar1&count=0").await["artistInfo"]["biography"],
        "A band."
    );
    assert_eq!(
        fx.rest("getArtistInfo2", "id=zz").await["error"]["code"],
        70
    );
    assert_eq!(
        fx.rest("getAlbumInfo2", "id=al1").await["albumInfo"]["notes"],
        "Notes."
    );

    // Instant Mix: an Artist Radio queue seeded from the song's artist (offline: no provider ids in the fixture).
    let similar = fx.rest("getSimilarSongs2", "id=t1&count=5").await;
    assert!(similar["similarSongs2"].is_object());
    let similar_ids: Vec<&str> = similar["similarSongs2"]["song"]
        .as_array()
        .map(|a| a.iter().filter_map(|s| s["id"].as_str()).collect())
        .unwrap_or_default();
    assert!(similar_ids.iter().all(|id| ["t1", "t2", "t3"].contains(id)));
    assert!(fx.rest("getSimilarSongs", "id=al1").await["similarSongs"].is_object());
    assert_eq!(
        fx.rest("getSimilarSongs2", "id=zz").await["error"]["code"],
        70
    );

    let top = fx.rest("getTopSongs", "artist=The+Band&count=2").await["topSongs"]["song"].clone();
    assert_eq!(top[0]["id"], "t3");
    assert!(fx.rest("getTopSongs", "artist=Nobody").await["topSongs"].is_object());

    assert!(fx.rest("getNowPlaying", "").await["nowPlaying"]["entry"].is_null());
    assert_eq!(
        fx.rest("scrobble", "id=t2&submission=false").await["status"],
        "ok"
    );
    let now = fx.rest("getNowPlaying", "").await["nowPlaying"]["entry"][0].clone();
    assert_eq!(now["id"], "t2");
    assert_eq!(now["username"], "u1");
    assert_eq!(now["playerName"], "test");
    assert_eq!(now["minutesAgo"], 0);
}

// ── Phase 2.5 ────────────────────────────────────────────────────────────────

async fn rest_as(fx: &Fixture, user: &str, method: &str, query: &str) -> Json {
    let (status, body) = send(
        fx.app.clone(),
        Request::builder()
            .uri(format!(
                "/rest/{method}?u={user}&p={}&v=1.16.1&c=test&f=json&{query}",
                urlencode(PASSWORD)
            ))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    json_body(&body)["subsonic-response"].clone()
}

fn list_len(value: &Json) -> usize {
    value.as_array().map_or(0, Vec::len)
}

fn queued(pool: &DbPool) -> i64 {
    pool.lock()
        .unwrap()
        .query_row("SELECT COUNT(*) FROM scrobble_queue", [], |r| r.get(0))
        .unwrap()
}

#[tokio::test]
async fn per_user_play_counts_and_web_now_playing() {
    let fx = Fixture::new("subsonic-p25-plays").await;
    assert_eq!(fx.rest("getSong", "id=t1").await["song"]["playCount"], 0);
    assert_eq!(
        fx.rest("scrobble", "id=t1&submission=true").await["status"],
        "ok"
    );
    let song = fx.rest("getSong", "id=t1").await["song"].clone();
    assert_eq!(song["playCount"], 1);
    assert!(song["played"].is_string());
    assert_eq!(fx.rest("getAlbum", "id=al1").await["album"]["playCount"], 1);
    assert_eq!(
        fx.rest("getAlbumList2", "type=frequent").await["albumList2"]["album"][0]["id"],
        "al1"
    );

    // Another user's plays don't show up in u1's counts.
    let admin = seed_admin_session(&fx.pool, "a1");
    let (status, _) = fx
        .put_password(&admin, "/api/subsonic/credentials/password", PASSWORD)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        rest_as(&fx, "a1", "getSong", "id=t1").await["song"]["playCount"],
        0
    );

    // The web player's plays appear in getNowPlaying as "BoogieBox".
    let (status, _) = send(
        fx.app.clone(),
        Request::builder()
            .method("POST")
            .uri("/api/tracks/t2/played")
            .header("cookie", &fx.cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let now = fx.rest("getNowPlaying", "").await["nowPlaying"]["entry"][0].clone();
    assert_eq!(now["id"], "t2");
    assert_eq!(now["playerName"], "BoogieBox");
    assert_eq!(now["playCount"], 1, "the web play counts too");

    // A finished web play (threshold reached) is queued for connected services only.
    let scrobble = |track: &str| {
        Request::builder()
            .method("POST")
            .uri(format!("/api/tracks/{track}/scrobble"))
            .header("cookie", &fx.cookie)
            .header("content-type", "application/json")
            .body(Body::from(r#"{"startedAt": 1}"#))
            .unwrap()
    };
    assert_eq!(send(fx.app.clone(), scrobble("t2")).await.0, StatusCode::OK);
    assert_eq!(
        send(fx.app.clone(), scrobble("nope")).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(queued(&fx.pool), 0, "no account connected");
    boogiebox_db::scrobble::upsert_account(
        &fx.pool.lock().unwrap(),
        "u1",
        boogiebox_db::scrobble::ScrobbleService::ListenBrainz,
        b"x",
        b"y",
        None,
    )
    .unwrap();
    assert_eq!(send(fx.app.clone(), scrobble("t2")).await.0, StatusCode::OK);
    assert_eq!(queued(&fx.pool), 1);
    // An app's scrobble is queued once; a resent (duplicate) one is not queued again.
    let at = (crate::plays::unix_now() - 1000) * 1000;
    let play = format!("id=t1&time={at}");
    assert_eq!(fx.rest("scrobble", &play).await["status"], "ok");
    assert_eq!(queued(&fx.pool), 2);
    assert_eq!(fx.rest("scrobble", &play).await["status"], "ok");
    assert_eq!(queued(&fx.pool), 2);
}

#[tokio::test]
async fn internet_radio_and_jukebox() {
    let fx = Fixture::new("subsonic-p25-radio").await;
    let stations = |v: Json| v["internetRadioStations"]["internetRadioStation"].clone();
    assert_eq!(
        list_len(&stations(fx.rest("getInternetRadioStations", "").await)),
        0
    );
    let create = "name=Jazz&streamUrl=http%3A%2F%2Fjazz.example%2Flive&homepageUrl=https%3A%2F%2Fjazz.example";
    assert_eq!(
        fx.rest("createInternetRadioStation", create).await["error"]["code"],
        50
    );

    let admin = seed_admin_session(&fx.pool, "a1");
    fx.put_password(&admin, "/api/subsonic/credentials/password", PASSWORD)
        .await;
    assert_eq!(
        rest_as(&fx, "a1", "createInternetRadioStation", create).await["status"],
        "ok"
    );
    let bad = "name=Bad&streamUrl=file%3A%2F%2F%2Fetc";
    assert_eq!(
        rest_as(&fx, "a1", "createInternetRadioStation", bad).await["error"]["code"],
        0
    );
    let list = stations(fx.rest("getInternetRadioStations", "").await);
    assert_eq!(list_len(&list), 1);
    assert_eq!(list[0]["streamUrl"], "http://jazz.example/live");
    assert_eq!(list[0]["homePageUrl"], "https://jazz.example");
    let id = list[0]["id"].as_str().unwrap().to_owned();
    let update = format!("id={id}&name=Jazz+24&streamUrl=http%3A%2F%2Fjazz.example%2F24");
    assert_eq!(
        rest_as(&fx, "a1", "updateInternetRadioStation", &update).await["status"],
        "ok"
    );
    assert_eq!(
        stations(fx.rest("getInternetRadioStations", "").await)[0]["name"],
        "Jazz 24"
    );
    let delete = format!("id={id}");
    assert_eq!(
        fx.rest("deleteInternetRadioStation", &delete).await["error"]["code"],
        50
    );
    assert_eq!(
        rest_as(&fx, "a1", "deleteInternetRadioStation", &delete).await["status"],
        "ok"
    );
    assert_eq!(
        rest_as(&fx, "a1", "deleteInternetRadioStation", &delete).await["error"]["code"],
        70
    );

    // Jukebox: off until a Play On speaker is chosen and Play On is on.
    assert_eq!(
        fx.rest("getUser", "username=u1").await["user"]["jukeboxRole"],
        false
    );
    let off = fx.rest("jukeboxControl", "action=get").await;
    assert_eq!(
        off["error"]["message"],
        "The jukebox speaker is not available"
    );
}

#[tokio::test]
async fn opus_and_aac_streams_are_unsized() {
    let fx = Fixture::new("subsonic-p25-codecs").await;
    let head = |query: &str| {
        Request::builder()
            .method("HEAD")
            .uri(format!("/rest/stream?{}&id=t1&{query}", fx.auth()))
            .body(Body::empty())
            .unwrap()
    };
    let (status, headers, _) = send_full(fx.app.clone(), head("format=aac&maxBitRate=128")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/aac");
    assert_eq!(headers[header::ACCEPT_RANGES], "none");
    let (status, headers, _) = send_full(fx.app.clone(), head("format=opus")).await;
    assert_eq!(status, StatusCode::OK);
    let ct = headers[header::CONTENT_TYPE].to_str().unwrap().to_owned();
    assert!(
        ct == "audio/ogg" || ct == "audio/mpeg",
        "opus, or mp3 without libopus: {ct}"
    );
}

/// `method` on `uri` with an optional cookie; returns status, headers and body.
async fn call(
    fx: &Fixture,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut b = Request::builder().method(method).uri(uri);
    if let Some(c) = cookie {
        b = b.header("cookie", c);
    }
    send_full(fx.app.clone(), b.body(Body::empty()).unwrap()).await
}

async fn rest_with_key(fx: &Fixture, method: &str, key: &str) -> Json {
    let (_, _, body) = call(
        fx,
        "GET",
        &format!("/rest/{method}?apiKey={key}&v=1.16.1&c=keyapp&f=json"),
        None,
    )
    .await;
    json_body(&body)["subsonic-response"].clone()
}

#[tokio::test]
async fn api_key_is_shown_once_works_alone_and_can_be_replaced_or_revoked() {
    let fx = Fixture::new("subsonic-p3-apikey").await;
    let cookie = fx.cookie.clone();
    let (status, headers, body) = call(
        &fx,
        "POST",
        "/api/subsonic/credentials/api-key",
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let key = json_body(&body)["apiKey"].as_str().unwrap().to_owned();
    assert!(key.starts_with("bbk_"));

    // Status reports the key without revealing it.
    let (_, _, body) = call(&fx, "GET", "/api/subsonic/credentials", Some(&cookie)).await;
    let info = json_body(&body);
    assert_eq!(info["hasApiKey"], true);
    assert!(info["apiKeyCreatedAt"].is_string());
    assert!(!String::from_utf8_lossy(&body).contains(&key));

    assert_eq!(rest_with_key(&fx, "ping", &key).await["status"], "ok");
    assert_eq!(
        rest_with_key(&fx, "tokenInfo", &key).await["tokenInfo"]["username"],
        "u1"
    );
    assert_eq!(fx.rest("tokenInfo", "").await["error"]["code"], 0);
    assert_eq!(
        rest_with_key(&fx, "ping", "bbk_nope").await["error"]["code"],
        44
    );

    // Replacing signs out the old key at once.
    let (_, _, body) = call(
        &fx,
        "POST",
        "/api/subsonic/credentials/api-key",
        Some(&cookie),
    )
    .await;
    let replacement = json_body(&body)["apiKey"].as_str().unwrap().to_owned();
    assert_ne!(replacement, key);
    assert_eq!(rest_with_key(&fx, "ping", &key).await["error"]["code"], 44);
    assert_eq!(
        rest_with_key(&fx, "ping", &replacement).await["status"],
        "ok"
    );

    // Users cannot revoke others' keys; admins can.
    let admin = seed_admin_session(&fx.pool, "boss");
    let (status, _, _) = call(
        &fx,
        "DELETE",
        "/api/admin/users/boss/subsonic-api-key",
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, _, body) = call(&fx, "GET", "/api/admin/users", Some(&admin)).await;
    let users = json_body(&body);
    let u1 = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == "u1")
        .unwrap()
        .clone();
    assert_eq!(u1["hasSubsonicApiKey"], true);
    let (status, _, _) = call(
        &fx,
        "DELETE",
        "/api/admin/users/u1/subsonic-api-key",
        Some(&admin),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        rest_with_key(&fx, "ping", &replacement).await["error"]["code"],
        44
    );
    let (status, _, _) = call(
        &fx,
        "DELETE",
        "/api/subsonic/credentials/api-key",
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The Subsonic password still works throughout.
    assert_eq!(fx.rest("ping", "").await["status"], "ok");

    let ext = fx.rest("getOpenSubsonicExtensions", "").await;
    assert!(ext["openSubsonicExtensions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == "apiKeyAuthentication"));
}

#[tokio::test]
async fn play_queue_round_trips_by_id_and_by_index() {
    let fx = Fixture::new("subsonic-p3-queue").await;
    assert!(fx.rest("getPlayQueue", "").await["playQueue"].is_null());

    // The same song twice; `current` picks its first occurrence. Unknown mixes drop out on read.
    let saved = fx
        .rest(
            "savePlayQueue",
            "id=t1&id=t2&id=t1&id=mx-999&current=t2&position=5000",
        )
        .await;
    assert_eq!(saved["status"], "ok");
    let q = fx.rest("getPlayQueue", "").await["playQueue"].clone();
    assert_eq!(q["current"], "t2");
    assert_eq!(q["position"], 5000);
    assert_eq!(q["username"], "u1");
    assert_eq!(q["changedBy"], "test");
    assert_eq!(list_len(&q["entry"]), 3);
    assert_eq!(q["entry"][2]["id"], "t1");

    // Index-based: the second t1 is current, which the id-based read reports as "t1".
    fx.rest(
        "savePlayQueueByIndex",
        "id=t1&id=t2&id=t1&currentIndex=2&position=7000",
    )
    .await;
    let q = fx.rest("getPlayQueueByIndex", "").await["playQueueByIndex"].clone();
    assert_eq!(q["currentIndex"], 2);
    assert_eq!(q["position"], 7000);
    assert_eq!(
        fx.rest("getPlayQueue", "").await["playQueue"]["current"],
        "t1"
    );

    // A deleted song drops out and the current index shifts with it.
    fx.pool
        .lock()
        .unwrap()
        .execute_batch(
            "PRAGMA foreign_keys = OFF; DELETE FROM tracks WHERE id = 't2'; PRAGMA foreign_keys = ON;",
        )
        .unwrap();
    let q = fx.rest("getPlayQueueByIndex", "").await["playQueueByIndex"].clone();
    assert_eq!(list_len(&q["entry"]), 2);
    assert_eq!(q["currentIndex"], 1);
    // ... and when the current entry itself is gone, so are the index and position.
    fx.rest(
        "savePlayQueueByIndex",
        "id=t1&id=t2&currentIndex=1&position=9000",
    )
    .await;
    let q = fx.rest("getPlayQueueByIndex", "").await["playQueueByIndex"].clone();
    assert!(q["currentIndex"].is_null());
    assert_eq!(q["position"], 0);

    assert_eq!(
        fx.rest("savePlayQueueByIndex", "id=t1&currentIndex=1")
            .await["error"]["code"],
        0
    );
    let too_many: String = (0..1001).map(|_| "id=t1&").collect();
    assert_eq!(
        fx.rest("savePlayQueue", &too_many).await["error"]["code"],
        0
    );

    // No ids clears it.
    fx.rest("savePlayQueue", "").await;
    assert!(fx.rest("getPlayQueue", "").await["playQueue"].is_null());

    let ext = fx.rest("getOpenSubsonicExtensions", "").await;
    assert!(ext["openSubsonicExtensions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == "indexBasedQueue"));
}

#[tokio::test]
async fn a_queue_saved_by_the_web_player_reads_in_apps_without_radio_entries() {
    let fx = Fixture::new("subsonic-web-queue").await;
    let ids: Vec<String> = ["t1", "radio:s1", "t2"].map(String::from).to_vec();
    boogiebox_db::play_queue::save_web_play_queue(
        &fx.pool.lock().unwrap(),
        "u1",
        boogiebox_db::play_queue::WebQueueSave {
            ids: &ids,
            current_idx: Some(2),
            position_ms: 4000,
            web_state: None,
            device_id: "dev-a",
            client: "BoogieBox web",
        },
    )
    .unwrap();
    let q = fx.rest("getPlayQueueByIndex", "").await["playQueueByIndex"].clone();
    assert_eq!(list_len(&q["entry"]), 2);
    assert_eq!(q["currentIndex"], 1);
    assert_eq!(q["position"], 4000);
    assert_eq!(q["changedBy"], "BoogieBox web");
}

#[tokio::test]
async fn scan_status_and_start_scan_for_library_managers_only() {
    let fx = Fixture::new("subsonic-p3-scan").await;
    let idle = fx.rest("getScanStatus", "").await["scanStatus"].clone();
    assert_eq!(idle["scanning"], false);
    assert_eq!(idle["count"], 3);
    assert!(idle["lastScan"].is_null());

    // A plain user may look but not start one.
    assert_eq!(fx.rest("startScan", "").await["error"]["code"], 50);

    let manager = crate::test_support::seed_user_session(&fx.pool, "m1");
    fx.pool
        .lock()
        .unwrap()
        .execute(
            "UPDATE users SET can_manage_libraries = 1 WHERE id = 'm1'",
            [],
        )
        .unwrap();
    fx.put_password(&manager, "/api/subsonic/credentials/password", PASSWORD)
        .await;
    let started = rest_as(&fx, "m1", "startScan", "fullScan=true").await;
    assert_eq!(started["status"], "ok");
    assert_eq!(started["scanStatus"]["scanning"], true);
    let queued: i64 = fx
        .pool
        .lock()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM scan_jobs WHERE library_id = 'lib1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(queued, 1);
}

#[tokio::test]
async fn time_offset_starts_transcodes_and_is_ignored_for_raw() {
    let fx = Fixture::new("subsonic-p3-offset").await;
    let req = |method: &str, query: &str, range: Option<&str>| {
        let mut b = Request::builder()
            .method(method)
            .uri(format!("/rest/stream?{}&id=t1&{query}", fx.auth()));
        if let Some(r) = range {
            b = b.header(header::RANGE, r);
        }
        b.body(Body::empty()).unwrap()
    };

    // t1 is 10 s; from 4 s at 128 kbps the rest is 6 s = 96000 bytes, with no byte ranges.
    let (status, headers, _) = send_full(
        fx.app.clone(),
        req("HEAD", "maxBitRate=128&timeOffset=4", Some("bytes=0-")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_LENGTH], "96000");
    assert_eq!(headers[header::ACCEPT_RANGES], "none");

    // Past the end: an empty stream.
    let (status, headers, body) = send_full(
        fx.app.clone(),
        req("GET", "maxBitRate=128&timeOffset=10", None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "audio/mpeg");
    assert!(body.is_empty());

    // Raw delivery ignores it; ranges still work.
    let (status, _, body) = send_full(
        fx.app.clone(),
        req("GET", "timeOffset=4", Some("bytes=0-3")),
    )
    .await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(body, b"0123");

    let (_, _, body) = send_full(
        fx.app.clone(),
        req("GET", "maxBitRate=128&timeOffset=abc", None),
    )
    .await;
    assert!(String::from_utf8_lossy(&body).contains("code=\"0\""));

    let ext = fx.rest("getOpenSubsonicExtensions", "").await;
    assert!(ext["openSubsonicExtensions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == "transcodeOffset"));
}

#[tokio::test]
async fn multi_artist_songs_list_every_artist_album_artist_and_contributor() {
    let fx = Fixture::new("subsonic-credits").await;
    fx.pool
        .lock()
        .unwrap()
        .execute_batch(
            "INSERT INTO artists(id, name) VALUES ('ar3', 'Featured Singer'), ('ar4', 'Writer'),
                    ('ar5', 'Guitarist'), ('ar6', 'Co-Owner');
             DELETE FROM track_artists WHERE track_id = 't1';
             INSERT INTO track_artists(track_id, artist_id, role, sub_role, position, credited_name, source) VALUES
               ('t1', 'ar1', 'main', '', 0, 'The Band', 'split'),
               ('t1', 'ar3', 'featured', '', 0, 'Featured Singer', 'split'),
               ('t1', 'ar4', 'composer', '', 0, 'Writer', 'role_tag'),
               ('t1', 'ar5', 'performer', 'guitar', 0, 'Guitarist', 'role_tag');
             DELETE FROM album_artists WHERE album_id = 'al1';
             INSERT INTO album_artists(album_id, artist_id, role, position) VALUES
               ('al1', 'ar1', 'main', 0), ('al1', 'ar6', 'main', 1);",
        )
        .unwrap();

    let song = fx.rest("getSong", "id=t1").await["song"].clone();
    let names = |list: &Json| -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|a| a["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&song["artists"]), vec!["The Band", "Featured Singer"]);
    assert_eq!(names(&song["albumArtists"]), vec!["The Band", "Co-Owner"]);
    assert_eq!(song["displayComposer"], "Writer");
    assert_eq!(song["contributors"][0]["role"], "composer");
    assert_eq!(song["contributors"][0]["artist"]["id"], "ar4");
    assert_eq!(song["contributors"][1]["role"], "performer");
    assert_eq!(song["contributors"][1]["subRole"], "guitar");
    // A song without links keeps its one stored artist.
    let other = fx.rest("getSong", "id=t2").await["song"].clone();
    assert_eq!(names(&other["artists"]), vec!["Guest"]);

    let album = fx.rest("getAlbum", "id=al1").await["album"].clone();
    assert_eq!(names(&album["artists"]), vec!["The Band", "Co-Owner"]);
    // The second album artist is an artist with this album.
    let co_owner = fx.rest("getArtist", "id=ar6").await;
    assert_eq!(co_owner["artist"]["album"][0]["id"], "al1");

    // Search finds an artist credited only as featured; their page lists the album they appear on.
    let found = fx
        .rest("search3", "query=Featured&songCount=0&albumCount=0")
        .await;
    assert_eq!(found["searchResult3"]["artist"][0]["id"], "ar3");
    assert_eq!(found["searchResult3"]["artist"][0]["albumCount"], 0);
    let featured = fx.rest("getArtist", "id=ar3").await;
    assert_eq!(featured["artist"]["album"][0]["id"], "al1");
    // The full artist list stays album artists only.
    let listed: Vec<String> = fx.rest("getArtists", "").await["artists"]["index"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|i| names(&i["artist"]))
        .collect();
    assert!(listed.contains(&"Co-Owner".to_owned()));
    assert!(!listed.contains(&"Featured Singer".to_owned()));
}

#[tokio::test]
async fn instant_mix_uses_sound_profiles_when_the_seed_has_one() {
    let _guard = crate::sound_profiles::LANE_TEST_LOCK.lock().await;
    crate::sound_profiles::reset_index();
    let fx = Fixture::new("subsonic-sound-mix").await;
    {
        let conn = fx.pool.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO albums(id, title, artist_id) VALUES ('al2', 'Other Album', 'ar2');
             INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, duration)
               VALUES ('t4', 'lib1', 'ar2', 'al2', 'Near', '/x/t4.mp3', 10),
                      ('t5', 'lib1', 'ar2', 'al2', 'Nearer', '/x/t5.mp3', 10);",
        )
        .unwrap();
        let profiles: Vec<(String, Vec<u8>)> = [
            ("t1", 0u16),
            ("t2", 0x2E66),
            ("t3", 0x3266),
            ("t4", 0x3800),
            ("t5", 0x34CD),
        ]
        .iter()
        .map(|(id, tilt)| (id.to_string(), crate::sound_profiles::test_profile(*tilt)))
        .collect();
        boogiebox_db::sound_profiles::record_profiles(
            &conn,
            crate::sound_profiles::MODEL_ID,
            crate::sound_profiles::MODEL_VERSION,
            &profiles,
        )
        .unwrap();
    }
    let ids = |value: &Json, container: &str| -> Vec<String> {
        let mut ids: Vec<String> = value[container]["song"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s["id"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        ids.sort();
        ids
    };
    // A song: its own album is left out. An album or an artist: their own tracks are left out.
    let song = fx.rest("getSimilarSongs2", "id=t1&count=5").await;
    assert_eq!(ids(&song, "similarSongs2"), ["t4", "t5"]);
    let album = fx.rest("getSimilarSongs", "id=al1&count=5").await;
    assert_eq!(ids(&album, "similarSongs"), ["t4", "t5"]);
    let artist = fx.rest("getSimilarSongs2", "id=ar1&count=5").await;
    assert_eq!(ids(&artist, "similarSongs2"), ["t2", "t4", "t5"]);
    crate::sound_profiles::reset_index();
}

/// Records `test_profile` tilts for these tracks (t4/t5 on a second album by ar2 are added first).
fn seed_sound_profiles(fx: &Fixture, tilts: &[(&str, u16)]) {
    let conn = fx.pool.lock().unwrap();
    conn.execute_batch(
        "INSERT INTO albums(id, title, artist_id) VALUES ('al2', 'Other Album', 'ar2');
         INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, duration)
           VALUES ('t4', 'lib1', 'ar2', 'al2', 'Near', '/x/t4.mp3', 10),
                  ('t5', 'lib1', 'ar2', 'al2', 'Nearer', '/x/t5.mp3', 10);",
    )
    .unwrap();
    let profiles: Vec<(String, Vec<u8>)> = tilts
        .iter()
        .map(|(id, tilt)| (id.to_string(), crate::sound_profiles::test_profile(*tilt)))
        .collect();
    boogiebox_db::sound_profiles::record_profiles(
        &conn,
        crate::sound_profiles::MODEL_ID,
        crate::sound_profiles::MODEL_VERSION,
        &profiles,
    )
    .unwrap();
}

#[tokio::test]
async fn sonic_similar_tracks_lists_sound_matches_with_similarity() {
    let _guard = crate::sound_profiles::LANE_TEST_LOCK.lock().await;
    crate::sound_profiles::reset_index();
    let fx = Fixture::new("subsonic-sonic-similar").await;
    seed_sound_profiles(
        &fx,
        &[
            ("t1", 0u16),
            ("t2", 0x2E66),
            ("t3", 0x3266),
            ("t4", 0x3800),
            ("t5", 0x34CD),
        ],
    );

    // The seed's own album is left out; the rest come most alike first, each a full song entry.
    let value = fx.rest("getSonicSimilarTracks", "id=t1&count=5").await;
    let matches = value["sonicMatch"].as_array().expect("sonicMatch array");
    let ids: Vec<&str> = matches
        .iter()
        .map(|m| m["entry"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["t5", "t4"]);
    let scores: Vec<f64> = matches
        .iter()
        .map(|m| m["similarity"].as_f64().unwrap())
        .collect();
    assert!(scores.iter().all(|s| (0.0..=1.0).contains(s)), "{scores:?}");
    assert!(scores[0] >= scores[1], "{scores:?}");
    assert_eq!(matches[0]["entry"]["title"], "Nearer");
    assert!(matches[0]["entry"]["isDir"].is_boolean());

    // count limits the list.
    let one = fx.rest("getSonicSimilarTracks", "id=t1&count=1").await;
    assert_eq!(one["sonicMatch"].as_array().unwrap().len(), 1);

    // XML: <sonicMatch similarity="…"><entry id="t5" …/></sonicMatch>.
    let (status, _, body) = call(
        &fx,
        "GET",
        &format!(
            "/rest/getSonicSimilarTracks?u=u1&p={}&v=1.16.1&c=test&id=t1&count=5",
            urlencode(PASSWORD)
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let xml = String::from_utf8(body).unwrap();
    assert!(xml.contains("<sonicMatch similarity=\""), "{xml}");
    assert!(xml.contains("><entry id=\"t5\""), "{xml}");
    assert!(xml.contains("</entry></sonicMatch>"), "{xml}");

    // Only songs: an album id, an unknown id and a missing id are errors.
    assert_eq!(
        fx.rest("getSonicSimilarTracks", "id=al1").await["error"]["code"],
        70
    );
    assert_eq!(
        fx.rest("getSonicSimilarTracks", "id=nope").await["error"]["code"],
        70
    );
    assert_eq!(
        fx.rest("getSonicSimilarTracks", "").await["error"]["code"],
        10
    );
    crate::sound_profiles::reset_index();
}

#[tokio::test]
async fn sonic_similar_tracks_without_a_profile_fall_back_to_artist_radio() {
    let _guard = crate::sound_profiles::LANE_TEST_LOCK.lock().await;
    crate::sound_profiles::reset_index();
    let fx = Fixture::new("subsonic-sonic-fallback").await;
    let value = fx.rest("getSonicSimilarTracks", "id=t1&count=5").await;
    let matches = value["sonicMatch"].as_array().expect("sonicMatch array");
    assert!(!matches.is_empty());
    for m in matches {
        assert_eq!(m["similarity"].as_f64(), Some(-1.0));
        assert!(["t1", "t2", "t3"].contains(&m["entry"]["id"].as_str().unwrap()));
    }
    crate::sound_profiles::reset_index();
}

#[tokio::test]
async fn find_sonic_path_walks_from_the_start_song_to_the_end_song() {
    let _guard = crate::sound_profiles::LANE_TEST_LOCK.lock().await;
    crate::sound_profiles::reset_index();
    let fx = Fixture::new("subsonic-sonic-path").await;
    {
        let conn = fx.pool.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO artists(id, name) VALUES ('ar3', 'Three'), ('ar4', 'Four'), ('ar5', 'Five');
             INSERT INTO albums(id, title, artist_id) VALUES ('al3', 'A3', 'ar3'), ('al4', 'A4', 'ar4'),
                                                             ('al5', 'A5', 'ar5');
             INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, duration)
               VALUES ('t6', 'lib1', 'ar3', 'al3', 'Step One', '/x/t6.mp3', 10),
                      ('t7', 'lib1', 'ar4', 'al4', 'Step Two', '/x/t7.mp3', 10),
                      ('t8', 'lib1', 'ar5', 'al5', 'Step Three', '/x/t8.mp3', 10),
                      ('t9', 'lib1', 'ar5', 'al5', 'Unheard', '/x/t9.mp3', 10);",
        )
        .unwrap();
    }
    // Tilts (f16): t1 0, t6 0.1, t7 0.25, t8 0.375, t4 0.5; t2/t3 share the start's album, t5 the end's.
    seed_sound_profiles(
        &fx,
        &[
            ("t1", 0u16),
            ("t2", 0x2E66),
            ("t3", 0x3266),
            ("t4", 0x3800),
            ("t5", 0x34CD),
            ("t6", 0x2E66),
            ("t7", 0x3400),
            ("t8", 0x3600),
        ],
    );

    let value = fx
        .rest("findSonicPath", "startSongId=t1&endSongId=t4&count=5")
        .await;
    let matches = value["sonicMatch"].as_array().expect("sonicMatch array");
    let ids: Vec<&str> = matches
        .iter()
        .map(|m| m["entry"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["t1", "t6", "t7", "t8", "t4"]);
    let scores: Vec<f64> = matches
        .iter()
        .map(|m| m["similarity"].as_f64().unwrap())
        .collect();
    assert_eq!(scores[0], 1.0);
    assert!(scores.windows(2).all(|w| w[0] >= w[1]), "{scores:?}");

    // Fewer usable tracks than asked: still start … end.
    let long = fx
        .rest("findSonicPath", "startSongId=t1&endSongId=t4&count=40")
        .await;
    let long_ids: Vec<&str> = long["sonicMatch"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["entry"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(long_ids.first(), Some(&"t1"));
    assert_eq!(long_ids.last(), Some(&"t4"));

    let error = |v: &Json| (v["error"]["code"].clone(), v["error"]["message"].clone());
    let no_profile = fx
        .rest("findSonicPath", "startSongId=t1&endSongId=t9")
        .await;
    assert_eq!(error(&no_profile).0, 0);
    assert!(error(&no_profile).1.as_str().unwrap().contains("end song"));
    let same = fx
        .rest("findSonicPath", "startSongId=t1&endSongId=t1")
        .await;
    assert_eq!(error(&same).0, 0);
    assert_eq!(
        error(
            &fx.rest("findSonicPath", "startSongId=al1&endSongId=t4")
                .await
        )
        .0,
        70
    );
    assert_eq!(
        error(&fx.rest("findSonicPath", "startSongId=t1").await).0,
        10
    );
    crate::sound_profiles::reset_index();
}
