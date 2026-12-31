use super::*;
use crate::test_support::{json_body, new_test_app_with_pool, seed_user_session, send};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use rusqlite::params;

/// A 240 s track, analysed when it has a tempo: a beat grid with real bar ones and drums throughout.
pub(crate) fn seed_track(pool: &DbPool, id: &str, bpm: Option<f64>) {
    let conn = pool.lock().unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO libraries(id, path, name) VALUES ('lib', '/music', 'Music')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tracks(id, library_id, title, file_path, duration, scanned_at)
         VALUES (?1, 'lib', ?1, '/music/' || ?1 || '.flac', 240, '2026-12-30')",
        [id],
    )
    .unwrap();
    if let Some(bpm) = bpm {
        analyse(&conn, id, bpm, 240.0);
    }
}

pub(crate) fn analyse(conn: &rusqlite::Connection, id: &str, bpm: f64, length: f64) {
    let beats: Vec<f64> = (0..)
        .map(|i| 0.3 + i as f64 * 60.0 / bpm)
        .take_while(|t| *t < length)
        .collect();
    let bars: Vec<f64> = beats.iter().copied().step_by(4).collect();
    let hints = serde_json::json!({ "beatGrid": {
        "beats": beats, "bpm_neural": bpm, "downbeats": bars, "downbeats_real": true,
    }});
    let drums =
        serde_json::json!([{ "start": 0.0, "end": length, "strength": 1.0, "average": 0.5 }]);
    conn.execute(
        "INSERT INTO track_deep_analysis(track_id, analysis_version, file_fingerprint, source_duration_sec,
           transition_hints_json, drum_windows_json) VALUES (?1, 1, '', ?2, ?3, ?4)",
        params![id, length, hints.to_string(), drums.to_string()],
    )
    .unwrap();
}

fn set(pool: &DbPool, key: &str, value: &str) {
    pool.lock()
        .unwrap()
        .execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES (?, ?)",
            [key, value],
        )
        .unwrap();
}

async fn get(app: &axum::Router, uri: &str, cookie: &str) -> (StatusCode, serde_json::Value) {
    let request = Request::builder()
        .uri(uri)
        .header("cookie", cookie)
        .body(Body::empty())
        .unwrap();
    let (status, body) = send(app.clone(), request).await;
    (status, json_body(&body))
}

async fn upcoming(app: &axum::Router, cookie: &str, ids: &[&str]) -> serde_json::Value {
    let request = Request::builder()
        .method("POST")
        .uri("/api/crossfade/upcoming")
        .header("cookie", cookie)
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({ "trackIds": ids }).to_string(),
        ))
        .unwrap();
    let (status, body) = send(app.clone(), request).await;
    assert_eq!(status, StatusCode::OK);
    json_body(&body)["queued"].clone()
}

#[tokio::test]
async fn plan_says_where_two_songs_meet_or_why_not() {
    let (app, pool) = new_test_app_with_pool("blend-plan");
    let cookie = seed_user_session(&pool, "u1");
    seed_track(&pool, "a", Some(124.0));
    seed_track(&pool, "b", Some(128.0));
    seed_track(&pool, "slow", Some(100.0));
    seed_track(&pool, "plain", None);

    let (status, plan) = get(&app, "/api/crossfade/plan?from=a&to=b&seconds=10", &cookie).await;
    assert_eq!(status, StatusCode::OK, "{plan}");
    assert_eq!(plan["matched"], true);
    let number = |key: &str| plan[key].as_f64().unwrap();
    assert!(number("outStartSec") > 200.0 && number("inStartSec") > 4.0);
    assert!((124.0 * number("outRate") - 128.0 * number("inRate")).abs() < 0.1);
    assert!((number("lengthSec") - 32.0 * number("beatSec")).abs() < 0.01);
    assert!(plan.get("reason").is_none());

    // A short crossfade blends over four bars.
    let (_, short) = get(&app, "/api/crossfade/plan?from=a&to=b&seconds=4", &cookie).await;
    assert!(short["lengthSec"].as_f64().unwrap() < 0.6 * number("lengthSec"));

    for (to, reason) in [("slow", "tempo"), ("plain", "no_grid")] {
        let (_, plan) = get(
            &app,
            &format!("/api/crossfade/plan?from=a&to={to}&seconds=10"),
            &cookie,
        )
        .await;
        assert_eq!(
            plan,
            serde_json::json!({ "matched": false, "reason": reason })
        );
    }
    let missing = get(
        &app,
        "/api/crossfade/plan?from=a&to=gone&seconds=10",
        &cookie,
    )
    .await;
    assert_eq!(missing.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn beats_measured_on_another_file_are_not_used() {
    let (app, pool) = new_test_app_with_pool("blend-other-file");
    let cookie = seed_user_session(&pool, "u1");
    seed_track(&pool, "a", Some(124.0));
    seed_track(&pool, "b", None);
    analyse(&pool.lock().unwrap(), "b", 124.0, 200.0);
    let (_, plan) = get(&app, "/api/crossfade/plan?from=a&to=b&seconds=10", &cookie).await;
    assert_eq!(plan["reason"], "no_grid");
}

#[tokio::test]
async fn every_route_needs_a_session() {
    let (app, _pool) = new_test_app_with_pool("blend-auth");
    for (method, uri) in [
        ("GET", "/api/crossfade/plan?from=a&to=b&seconds=4"),
        ("GET", "/api/crossfade/ready"),
        ("GET", "/api/crossfade/reference/a?start=0&seconds=4"),
        ("POST", "/api/crossfade/upcoming"),
    ] {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(r#"{"trackIds":[]}"#))
            .unwrap();
        let (status, _) = send(app.clone(), request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
    }
}

#[tokio::test]
async fn ready_is_the_share_of_the_whole_library() {
    let (app, pool) = new_test_app_with_pool("blend-ready");
    let cookie = seed_user_session(&pool, "u1");
    let (_, none) = get(&app, "/api/crossfade/ready", &cookie).await;
    assert_eq!(none["percent"], 0);
    for i in 0..4 {
        seed_track(&pool, &format!("t{i}"), (i < 3).then_some(120.0));
    }
    let (_, ready) = get(&app, "/api/crossfade/ready", &cookie).await;
    assert_eq!(ready["percent"], 75);
}

#[tokio::test]
async fn upcoming_songs_are_analysed_only_while_beat_matching_and_deep_analysis_are_on() {
    let (app, pool) = new_test_app_with_pool("blend-upcoming");
    let cookie = seed_user_session(&pool, "u1");
    seed_track(&pool, "a", None);
    seed_track(&pool, "b", None);
    assert_eq!(upcoming(&app, &cookie, &["a"]).await, 0);
    set(&pool, "crossfadeBeatMatch", "true");
    set(&pool, "boogiemixDeepAnalysisEnabled", "false");
    assert_eq!(upcoming(&app, &cookie, &["a"]).await, 0);
    set(&pool, "boogiemixDeepAnalysisEnabled", "true");
    assert_eq!(upcoming(&app, &cookie, &["a", "b", "gone"]).await, 2);
    // Already queued: not again.
    assert_eq!(upcoming(&app, &cookie, &["a", "b"]).await, 0);
    let priorities: Vec<i64> = pool
        .lock()
        .unwrap()
        .prepare("SELECT priority FROM deep_analysis_jobs")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let background = boogiebox_db::boogiemix::DEEP_ANALYSIS_PRIORITY_BACKGROUND;
    assert_eq!(priorities, [background, background]);
}

#[tokio::test]
async fn reference_clips_are_the_asked_stretch_of_the_file() {
    let (app, pool) = new_test_app_with_pool("blend-reference");
    let cookie = seed_user_session(&pool, "u1");
    seed_track(&pool, "a", None);
    let uri = |start: f64, seconds: f64| {
        format!("/api/crossfade/reference/a?start={start}&seconds={seconds}")
    };
    for (start, seconds) in [(-1.0, 4.0), (0.0, 0.0), (0.0, 41.0)] {
        assert_eq!(
            get(&app, &uri(start, seconds), &cookie).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    // The file isn't there.
    assert_eq!(
        get(&app, &uri(0.0, 1.0), &cookie).await.0,
        StatusCode::NOT_FOUND
    );

    if !crate::ffmpeg::ffmpeg_available() {
        eprintln!("skipped: ffmpeg not found");
        return;
    }
    let dir = std::env::temp_dir().join(format!("bb-ref-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    // One second of silence, then a loud second: a 16-bit mono WAV at 12 kHz.
    let mut wav = crate::media_serve::WavLayout::new(2.0, 12_000, 1, 16)
        .header()
        .to_vec();
    for i in 0..24_000 {
        let loud = i >= 12_000 && i % 20 < 10;
        wav.extend((if loud { 8000i16 } else { 0 }).to_le_bytes());
    }
    let file = dir.join("clip.wav");
    std::fs::write(&file, wav).unwrap();
    pool.lock()
        .unwrap()
        .execute("UPDATE tracks SET file_path = ?", [file.to_str().unwrap()])
        .unwrap();
    let request = Request::builder()
        .uri(uri(0.75, 0.5))
        .header("cookie", &cookie)
        .body(Body::empty())
        .unwrap();
    let (status, bytes) = send(app.clone(), request).await;
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(status, StatusCode::OK);
    let samples: Vec<i16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect();
    assert_eq!(samples.len(), 6000);
    let first_loud = samples.iter().position(|s| *s > 4000).unwrap();
    assert!((2995..=3005).contains(&first_loud), "{first_loud}");
}

/// Times readiness and the cues of a long playlist on a real library (read-only):
/// `LIVE_BLEND_HARNESS_DB=<copy> cargo test -p boogiebox-server blend_library_timing -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "needs a copy of a real library"]
async fn blend_library_timing() {
    let Ok(path) = std::env::var("LIVE_BLEND_HARNESS_DB") else {
        return;
    };
    let conn =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let ids = analysed_track_ids(&conn).unwrap();
    let db: DbPool = std::sync::Arc::new(std::sync::Mutex::new(conn));
    let at = Instant::now();
    let percent = ready_percent(&db).await.unwrap();
    println!("ready {percent} % in {:?}", at.elapsed());
    let step = (ids.len() / 500).max(1);
    let long: Vec<String> = ids.into_iter().skip(1).step_by(step).take(500).collect();
    let at = Instant::now();
    let songs = load_songs(&db, long, 8).await.unwrap();
    println!("{} songs in {:?}", songs.len(), at.elapsed());
}
