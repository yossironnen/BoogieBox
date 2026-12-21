use super::*;
use boogiebox_db::album_details::album_details_row;
use boogiebox_db::music::coerce_entity_id;
use rusqlite::params;
use wiremock::matchers::{method, path, query_param_contains};
use wiremock::{Mock, MockServer, ResponseTemplate};

const RG: &str = "10adbe5e-a2c0-4bf3-8249-2b4cbf6e6ca8";

fn db(settings: &[(&str, &str)]) -> DbPool {
    // A bare database: the full test app starts background workers that would call the mocked providers.
    let pool =
        crate::test_support::build_test_state(&crate::test_support::temp_db_path("album-details"))
            .db
            .expect("test db");
    {
        let conn = pool.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO libraries(id, path, name) VALUES ('lib', 'C:/m', 'Lib');
             INSERT INTO artists(id, name) VALUES ('ar', 'Various Artists');
             INSERT INTO albums(id, title, artist_id, release_type, added_at)
               VALUES ('al', 'Now That''s What I Call Music 4', 'ar', 'album', '2026-01-01');
             INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path)
               VALUES ('t', 'lib', 'ar', 'al', 'Song', 'C:/m/1.mp3');",
        )
        .unwrap();
        for (k, v) in settings {
            conn.execute(
                "INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)",
                params![k, v],
            )
            .unwrap();
        }
    }
    pool
}

fn group_hit() -> serde_json::Value {
    serde_json::json!({ "release-groups": [{
        "id": RG, "score": 100, "title": "Now That's What I Call Music! 4",
        "primary-type": "Album", "secondary-types": ["Compilation"],
        "artist-credit": [{ "name": "Various Artists" }]
    }]})
}

async fn mount_musicbrainz(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/release-group/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(group_hit()))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/release-group/{RG}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": RG, "primary-type": "Album", "secondary-types": ["Compilation"],
            "first-release-date": "1984-11-26",
            "genres": [{ "name": "pop", "count": 3 }, { "name": "synth-pop", "count": 5 }]
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/release"))
        .and(query_param_contains("release-group", RG))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "releases": [
            { "date": "1985-03-01", "label-info": [{ "label": { "name": "Later Label" } }] },
            { "date": "1984-11-26", "label-info": [{ "label": { "name": "[no label]" } }, { "label": { "name": "EMI" } }] }
        ]})))
        .mount(server)
        .await;
}

fn row(
    pool: &DbPool,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let conn = pool.lock().unwrap();
    let r = album_details_row(&conn, &coerce_entity_id("al"))
        .unwrap()
        .unwrap();
    (r.0, r.1, r.2, r.3)
}

fn styles(pool: &DbPool) -> Vec<(String, String)> {
    let conn = pool.lock().unwrap();
    let mut stmt = conn
        .prepare("SELECT tag, source FROM album_styles WHERE album_id = 'al' ORDER BY rowid")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn checked(pool: &DbPool) -> Option<String> {
    pool.lock()
        .unwrap()
        .query_row(
            "SELECT outcome FROM album_details_sync WHERE album_id = 'al'",
            [],
            |r| r.get(0),
        )
        .ok()
}

#[tokio::test]
async fn musicbrainz_fills_type_label_and_styles_and_keeps_the_release_group() {
    let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
        .lock()
        .await;
    let server = MockServer::start().await;
    std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
    mount_musicbrainz(&server).await;
    let pool = db(&[]);

    let (done, stop) = run_batch(&pool, &Client::new(), &CancellationToken::new()).await;
    std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    assert_eq!((done, stop.is_none()), (1, true));
    assert_eq!(
        row(&pool),
        (
            Some("compilation".into()),
            Some("musicbrainz".into()),
            Some("EMI".into()),
            Some("musicbrainz".into())
        ),
        "earliest official release's first real label"
    );
    let tags: Vec<String> = styles(&pool).into_iter().map(|(t, _)| t).collect();
    assert_eq!(
        tags.first().map(String::as_str),
        Some("synthpop"),
        "most voted genre first"
    );
    let rg: Option<String> = pool
        .lock()
        .unwrap()
        .query_row(
            "SELECT musicbrainz_release_group_id FROM albums WHERE id = 'al'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rg.as_deref(), Some(RG));
    // The year comes from the tracks' tag when there is one; here there is none, so MusicBrainz gave it.
    let year: Option<i64> = pool
        .lock()
        .unwrap()
        .query_row("SELECT year FROM albums WHERE id = 'al'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(year, Some(1984));
    assert_eq!(checked(&pool).as_deref(), Some("complete"));
}

#[tokio::test]
async fn discogs_fills_what_musicbrainz_left_and_never_overwrites_it() {
    let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
        .lock()
        .await;
    let server = MockServer::start().await;
    std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
    std::env::set_var("BOOGIEBOX_DISCOGS_API_BASE", server.uri());
    // MusicBrainz knows the album but has no label for it.
    Mock::given(method("GET"))
        .and(path("/release-group/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(group_hit()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/release-group/{RG}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": RG, "primary-type": "Album", "secondary-types": ["Compilation"],
            "first-release-date": "1984", "genres": [{ "name": "pop", "count": 1 }]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/release"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "releases": [] })),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/database/search"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "results": [{
                "title": "Various Artists - Now That's What I Call Music 4",
                "format": ["Vinyl", "LP", "Album"],
                "label": ["Virgin"], "year": "1984", "style": ["Synth-pop"]
            }]})),
        )
        .mount(&server)
        .await;
    let pool = db(&[("discogsToken", "tok")]);

    run_batch(&pool, &Client::new(), &CancellationToken::new()).await;
    std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    std::env::remove_var("BOOGIEBOX_DISCOGS_API_BASE");
    let (release_type, type_source, label, label_source) = row(&pool);
    assert_eq!(
        (release_type.as_deref(), type_source.as_deref()),
        (Some("compilation"), Some("musicbrainz")),
        "Discogs' \"album\" doesn't replace MusicBrainz's compilation"
    );
    assert_eq!(
        (label.as_deref(), label_source.as_deref()),
        (Some("Virgin"), Some("discogs"))
    );
    assert!(styles(&pool)
        .iter()
        .all(|(_, source)| source == "musicbrainz"));
    assert_eq!(checked(&pool).as_deref(), Some("complete"));
}

#[tokio::test]
async fn nothing_is_asked_without_a_usable_provider_and_a_throttle_is_never_remembered() {
    let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
        .lock()
        .await;
    let server = MockServer::start().await;
    std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;

    let off = db(&[("radioKeylessProviders", "false")]);
    assert_eq!(
        run_batch(&off, &Client::new(), &CancellationToken::new())
            .await
            .0,
        0
    );
    assert!(checked(&off).is_none());

    let throttled = db(&[]);
    let (done, stop) = run_batch(&throttled, &Client::new(), &CancellationToken::new()).await;
    std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    assert_eq!(done, 0);
    assert!(matches!(stop, Some(Outcome::Backoff)));
    assert!(
        checked(&throttled).is_none(),
        "asked again on the next pass"
    );
    assert_eq!(row(&throttled).1, None);
}

#[test]
fn a_search_needs_one_clear_match() {
    let two_types = serde_json::json!({ "release-groups": [
        { "id": RG, "score": 100, "title": "Gold", "primary-type": "Album",
          "secondary-types": ["Compilation"], "artist-credit": [{ "name": "ABBA" }] },
        { "id": "20adbe5e-a2c0-4bf3-8249-2b4cbf6e6ca8", "score": 95, "title": "Gold", "primary-type": "Single",
          "artist-credit": [{ "name": "ABBA" }] }
    ]});
    assert_eq!(
        pick_release_group(&two_types, "Gold", "ABBA", 19).as_deref(),
        Some(RG),
        "types disagree: 19 tracks are the compilation"
    );
    assert_eq!(
        pick_release_group(&two_types, "Gold", "ABBA", 2).as_deref(),
        Some("20adbe5e-a2c0-4bf3-8249-2b4cbf6e6ca8"),
        "two tracks are the single"
    );
    let no_wanted_type = serde_json::json!({ "release-groups": [
        { "id": RG, "score": 100, "title": "Gold", "primary-type": "Other", "artist-credit": [{ "name": "ABBA" }] },
        { "id": "20adbe5e-a2c0-4bf3-8249-2b4cbf6e6ca8", "score": 95, "title": "Gold", "primary-type": "Single",
          "artist-credit": [{ "name": "ABBA" }] }
    ]});
    assert_eq!(
        pick_release_group(&no_wanted_type, "Gold", "ABBA", 12),
        None,
        "12 tracks and neither is an album"
    );
    let other_artist = serde_json::json!({ "release-groups": [
        { "id": RG, "score": 100, "title": "Gold", "primary-type": "Album", "artist-credit": [{ "name": "Spandau Ballet" }] }
    ]});
    assert_eq!(pick_release_group(&other_artist, "Gold", "ABBA", 19), None);
    let joint_and_article = serde_json::json!({ "release-groups": [
        { "id": RG, "score": 100, "title": "Greatest Hits", "primary-type": "Album", "secondary-types": ["Compilation"],
          "artist-credit": [{ "name": "The Smashing Pumpkins" }] }
    ]});
    assert_eq!(
        pick_release_group(
            &joint_and_article,
            "Greatest Hits Disc 1",
            "Smashing Pumpkins",
            18
        )
        .as_deref(),
        Some(RG)
    );
    let ep_suffix = serde_json::json!({ "release-groups": [
        { "id": RG, "score": 98, "title": "Lifeforms", "primary-type": "EP", "artist-credit": [{ "name": "The Future Sound of London" }] }
    ]});
    assert_eq!(
        pick_release_group(&ep_suffix, "Lifeforms Ep", "The Future Sound Of London", 7).as_deref(),
        Some(RG)
    );
}

/// Settings for a Spotify app, and a Spotify whose quota is used up.
const SPOTIFY: [(&str, &str); 2] = [
    ("spotifyClientId", "album-app"),
    ("spotifyClientSecret", "secret"),
];

async fn mount_spotify(server: &MockServer, search: ResponseTemplate, searches: u64) {
    std::env::set_var("BOOGIEBOX_SPOTIFY_API_BASE", server.uri());
    std::env::set_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE", server.uri());
    Mock::given(method("POST"))
        .and(path("/api/token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "access_token": "t" })),
        )
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/search"))
        .respond_with(search)
        .expect(searches)
        .mount(server)
        .await;
}

fn unset_spotify() {
    crate::providers::clear_spotify_pause();
    std::env::remove_var("BOOGIEBOX_SPOTIFY_API_BASE");
    std::env::remove_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE");
    std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
}

fn quota_used_up() -> ResponseTemplate {
    ResponseTemplate::new(429).insert_header("Retry-After", "13366")
}

/// Production 0.9.247: Spotify's quota was used up, and no album was finished for hours.
#[tokio::test]
async fn albums_are_finished_without_spotify_while_its_quota_is_used_up() {
    let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
        .lock()
        .await;
    crate::providers::clear_spotify_pause();
    let server = MockServer::start().await;
    std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
    // MusicBrainz knows neither album; Spotify is asked about the first one only.
    Mock::given(method("GET"))
        .and(path("/release-group/"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "release-groups": [] })),
        )
        .mount(&server)
        .await;
    mount_spotify(&server, quota_used_up(), 1).await;
    let pool = db(&SPOTIFY);
    pool.lock()
        .unwrap()
        .execute_batch(
            "INSERT INTO albums(id, title, artist_id, release_type, added_at)
               VALUES ('al2', 'Second Album', 'ar', 'album', '2026-01-02');
             INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path)
               VALUES ('t2', 'lib', 'ar', 'al2', 'Other Song', 'C:/m/2.mp3');",
        )
        .unwrap();

    let (done, stop) = run_batch(&pool, &Client::new(), &CancellationToken::new()).await;
    unset_spotify();
    assert_eq!(done, 2);
    assert!(stop.is_none(), "Spotify's quota doesn't back the step off");
    assert_eq!(checked(&pool).as_deref(), Some("partial"));
}

#[tokio::test]
async fn spotify_is_not_asked_for_what_it_never_knows() {
    let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
        .lock()
        .await;
    crate::providers::clear_spotify_pause();
    let server = MockServer::start().await;
    std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
    // MusicBrainz gives type and year, but no label and no styles.
    Mock::given(method("GET"))
        .and(path("/release-group/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(group_hit()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/release-group/{RG}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": RG, "primary-type": "Album", "first-release-date": "1984-11-26"
        })))
        .mount(&server)
        .await;
    mount_spotify(&server, quota_used_up(), 0).await;
    let pool = db(&SPOTIFY);
    let (done, _) = run_batch(&pool, &Client::new(), &CancellationToken::new()).await;
    unset_spotify();
    assert_eq!(done, 1);
    assert_eq!(checked(&pool).as_deref(), Some("partial"));
}

#[tokio::test]
async fn with_spotify_alone_an_album_waits_for_its_quota() {
    let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
        .lock()
        .await;
    crate::providers::clear_spotify_pause();
    let server = MockServer::start().await;
    mount_spotify(&server, quota_used_up(), 1).await;
    let mut settings = SPOTIFY.to_vec();
    settings.push(("radioKeylessProviders", "false"));
    let pool = db(&settings);
    for _ in 0..2 {
        let (done, stop) = run_batch(&pool, &Client::new(), &CancellationToken::new()).await;
        assert_eq!(done, 0);
        assert!(stop.is_none());
    }
    unset_spotify();
    assert!(checked(&pool).is_none(), "nobody was asked, so not stamped");
}

#[tokio::test]
async fn throttles_between_answers_never_add_up_to_a_backoff() {
    let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
        .lock()
        .await;
    let server = MockServer::start().await;
    std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
    // Every request is throttled twice before it is answered: six throttles for the album, never three in a row.
    for p in [
        "/release-group/".to_owned(),
        format!("/release-group/{RG}"),
        "/release".to_owned(),
    ] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(2)
            .with_priority(1)
            .mount(&server)
            .await;
    }
    mount_musicbrainz(&server).await;
    let pool = db(&[]);

    let (done, stop) = run_batch(&pool, &Client::new(), &CancellationToken::new()).await;
    std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    assert_eq!(done, 1);
    assert!(stop.is_none());
    assert_eq!(row(&pool).0.as_deref(), Some("compilation"));
}

#[tokio::test]
async fn a_throttled_album_is_skipped_and_the_batch_goes_on() {
    let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
        .lock()
        .await;
    let server = MockServer::start().await;
    std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
    // MusicBrainz sheds every search for one album; the other is answered.
    Mock::given(method("GET"))
        .and(path("/release-group/"))
        .and(query_param_contains("query", "shed album"))
        .respond_with(ResponseTemplate::new(503))
        .with_priority(1)
        .mount(&server)
        .await;
    mount_musicbrainz(&server).await;
    let pool = db(&[]);
    pool.lock()
        .unwrap()
        .execute_batch(
            "INSERT INTO albums(id, title, artist_id, release_type, added_at)
               VALUES ('shed', 'Shed Album', 'ar', 'album', '2026-01-02');
             INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path)
               VALUES ('t2', 'lib', 'ar', 'shed', 'Other Song', 'C:/m/2.mp3');",
        )
        .unwrap();

    let (done, stop) = run_batch(&pool, &Client::new(), &CancellationToken::new()).await;
    std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    assert_eq!(done, 1);
    assert!(
        stop.is_none(),
        "one throttled album doesn't back the step off"
    );
    assert_eq!(checked(&pool).as_deref(), Some("complete"));
    let shed_checked: i64 = pool
        .lock()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM album_details_sync WHERE album_id = 'shed'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(shed_checked, 0, "the throttled album waits, unstamped");
}

#[tokio::test]
async fn a_release_group_found_by_search_queues_a_cover_lookup() {
    let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
        .lock()
        .await;
    let server = MockServer::start().await;
    std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
    mount_musicbrainz(&server).await;
    let pool = db(&[]);

    run_batch(&pool, &Client::new(), &CancellationToken::new()).await;
    std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    let payload: Option<String> = pool
        .lock()
        .unwrap()
        .query_row(
            "SELECT payload FROM post_scan_jobs WHERE job_type = 'cache_album_images' AND status = 'pending'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(payload.as_deref(), Some(r#"{"albumIds":["al"]}"#));
}
