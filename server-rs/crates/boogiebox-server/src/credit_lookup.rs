//! Background lookup of MusicBrainz recording credits (multi-artist phase A2). Runs inside the radio metadata
//! scheduler, under its main metadata switch, in small batches through the shared MusicBrainz queue (user
//! requests first). Each recording is fetched once and cached for 180 days; its tracks are re-linked at
//! once, and later scans merge the cache in, so a restart loses nothing. Discogs tracklist credits follow
//! the same pattern per album, for libraries that opt in.

use crate::{
    mix_priority_gate,
    providers::{
        fetch_discogs_release_credits, fetch_musicbrainz_recording_credits,
        find_discogs_release_id, ProviderFetchError,
    },
    radio_metadata::Outcome,
    DbPool,
};
use boogiebox_db::credits::{discogs, provider};
use reqwest::Client;
use tokio_util::sync::CancellationToken;

const RECORDING_BATCH: i64 = 20;
const ERRORS_BEFORE_BACKOFF: usize = 3;
/// MusicBrainz limits every BoogieBox install together, so about one request in eight gets a 503 even at the
/// 1.1 s pace (measured 2026-12-03). A throttled recording is asked again after a short pause; only the
/// third throttle in a batch backs the whole pass off.
const THROTTLES_BEFORE_BACKOFF: usize = 3;

fn throttle_pause() -> std::time::Duration {
    std::time::Duration::from_millis(if cfg!(test) { 0 } else { 5000 })
}

async fn blocking<T, F>(db: &DbPool, work: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(&rusqlite::Connection) -> T + Send + 'static,
{
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        work(&conn)
    })
    .await
    .ok()
}

/// Fetches credits for one batch of recordings. Returns how many were done and, when the pass must stop,
/// the outcome that decides the scheduler's wait.
pub async fn run_batch(
    db: &DbPool,
    http: &Client,
    cancel: &CancellationToken,
) -> (usize, Option<Outcome>) {
    let recordings = blocking(db, |conn| {
        provider::list_recordings_needing_credits(conn, RECORDING_BATCH)
    })
    .await
    .and_then(Result::ok)
    .unwrap_or_default();
    let mut done = 0;
    let mut errors = 0;
    let mut throttles = 0;
    let mut stop = None;
    'recordings: for recording in recordings {
        if cancel.is_cancelled() {
            stop = Some(Outcome::Idle);
            break;
        }
        if mix_priority_gate::is_active() {
            stop = Some(Outcome::Gated);
            break;
        }
        let fetched = loop {
            match fetch_musicbrainz_recording_credits(http, &recording).await {
                // A throttle is never stored as "no credits": pause, then ask again.
                Err(ProviderFetchError::RateLimited) => {
                    throttles += 1;
                    if throttles >= THROTTLES_BEFORE_BACKOFF {
                        stop = Some(Outcome::Backoff);
                        break 'recordings;
                    }
                    tokio::select! {
                        _ = cancel.cancelled() => {
                            stop = Some(Outcome::Idle);
                            break 'recordings;
                        }
                        _ = tokio::time::sleep(throttle_pause()) => {}
                    }
                }
                other => break other,
            }
        };
        match fetched {
            Ok(credits) => {
                let result = blocking(db, move |conn| {
                    provider::store_credits(conn, &recording, &credits)?;
                    provider::apply_to_recording(conn, &recording).map_err(to_rusqlite)
                })
                .await;
                if let Some(Err(error)) = result {
                    tracing::warn!("credit lookup: could not apply credits: {error}");
                }
                done += 1;
            }
            Err(error) => {
                tracing::debug!("credit lookup: MusicBrainz recording failed: {error}");
                errors += 1;
                if errors >= ERRORS_BEFORE_BACKOFF {
                    stop = Some(Outcome::Backoff);
                    break 'recordings;
                }
            }
        }
    }
    if done > 0 {
        prune_emptied_artists(db).await;
    }
    (done, stop)
}

/// Combined artists the new credits emptied go now (or wait in the review list).
async fn prune_emptied_artists(db: &DbPool) {
    blocking(db, |conn| {
        if let Err(error) = boogiebox_db::jobs::prune_orphaned_music_entities(conn) {
            tracing::warn!("credit lookup: prune failed: {error}");
        }
        let _ = boogiebox_db::refresh_denormalized_counts(conn);
    })
    .await;
}

const DISCOGS_ALBUM_BATCH: i64 = 5;

/// Discogs allows 60 requests a minute per token, shared with the album metadata lane (one search every
/// 1.5 s), so this pass asks at most once every 2 s.
fn discogs_pause() -> std::time::Duration {
    std::time::Duration::from_millis(if cfg!(test) { 0 } else { 2000 })
}

/// Waits between Discogs requests; false when cancelled meanwhile.
async fn discogs_wait(cancel: &CancellationToken) -> bool {
    tokio::select! {
        _ = cancel.cancelled() => false,
        _ = tokio::time::sleep(discogs_pause()) => true,
    }
}

fn to_rusqlite(error: boogiebox_db::jobs::JobError) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(std::io::Error::other(error.to_string())))
}

/// Fetches Discogs tracklist credits for one batch of albums in libraries that opted in (two requests per
/// album: the release search and the release). Needs the Discogs token; without it nothing is asked.
pub async fn run_discogs_batch(
    db: &DbPool,
    http: &Client,
    cancel: &CancellationToken,
) -> (usize, Option<Outcome>) {
    let work = blocking(db, |conn| {
        let token = boogiebox_db::artwork::get_setting(conn, "discogsToken")
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())?;
        let albums =
            discogs::list_albums_needing_discogs_credits(conn, DISCOGS_ALBUM_BATCH).ok()?;
        Some((token, albums))
    })
    .await
    .flatten();
    let Some((token, albums)) = work else {
        return (0, None);
    };
    let mut done = 0;
    let mut errors = 0;
    let mut stop = None;
    for album in albums {
        if cancel.is_cancelled() {
            stop = Some(Outcome::Idle);
            break;
        }
        if mix_priority_gate::is_active() {
            stop = Some(Outcome::Gated);
            break;
        }
        let fetched =
            match find_discogs_release_id(http, &token, &album.album_artist, &album.album).await {
                Ok(Some(release_id)) => {
                    if !discogs_wait(cancel).await {
                        stop = Some(Outcome::Idle);
                        break;
                    }
                    fetch_discogs_release_credits(http, &token, release_id)
                        .await
                        .map(|tracks| (Some(release_id), tracks))
                }
                Ok(None) => Ok((None, Vec::new())),
                Err(error) => Err(error),
            };
        match fetched {
            Ok((release_id, tracks)) => {
                let result = blocking(db, move |conn| {
                    discogs::store_release(conn, &album, release_id, &tracks)?;
                    if tracks.is_empty() {
                        return Ok(0);
                    }
                    discogs::apply_to_album(conn, &album).map_err(to_rusqlite)
                })
                .await;
                if let Some(Err(error)) = result {
                    tracing::warn!("credit lookup: could not apply Discogs credits: {error}");
                }
                done += 1;
            }
            // Discogs throttles by the minute: try again after the scheduler's backoff.
            Err(ProviderFetchError::RateLimited) => {
                stop = Some(Outcome::Backoff);
                break;
            }
            Err(error) => {
                tracing::debug!("credit lookup: Discogs release failed: {error}");
                errors += 1;
                if errors >= ERRORS_BEFORE_BACKOFF {
                    stop = Some(Outcome::Backoff);
                    break;
                }
            }
        }
        if !discogs_wait(cancel).await {
            stop = Some(Outcome::Idle);
            break;
        }
    }
    if done > 0 {
        prune_emptied_artists(db).await;
    }
    (done, stop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::provider_fetch_tests::ENV_LOCK;
    use boogiebox_db::init_db;
    use std::sync::{Arc, Mutex};
    use wiremock::{
        matchers::{method, path},
        Mock, MockServer, ResponseTemplate,
    };

    const REC: &str = "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56";

    fn temp_db() -> DbPool {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("credit-lookup-test-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        Arc::new(Mutex::new(init_db(&dir).unwrap().connection))
    }

    /// One library and one track "Skrillex & Diplo" whose tags carry the recording id.
    fn seed(db: &DbPool) -> String {
        let conn = db.lock().unwrap();
        let library = boogiebox_db::jobs::create_library(
            &conn,
            boogiebox_db::jobs::CreateLibraryInput {
                folders: vec!["/music".into()],
                name: Some("Lib".into()),
                library_type: None,
                scanner_profile: None,
                metadata_mode: None,
            },
        )
        .unwrap();
        let input = boogiebox_db::jobs::ScannedTrackInput {
            library_id: library.id,
            file_path: "/music/a.mp3".into(),
            file_name: "a.mp3".into(),
            file_size: 1,
            format: "mp3".into(),
            title: "Where Are Ü Now".into(),
            artist: "Skrillex & Diplo".into(),
            album: "Album".into(),
            album_artist: "Jack Ü".into(),
            genre: String::new(),
            composer: String::new(),
            track_number: None,
            disc_number: None,
            year: None,
            comment: None,
            bpm: None,
            duration: 100.0,
            bitrate: None,
            sample_rate: None,
            channels: None,
            bits_per_sample: None,
            loudness: None,
            musicbrainz: boogiebox_db::jobs::MusicBrainzIds {
                recording: Some(REC.into()),
                ..Default::default()
            },
            credits: Default::default(),
            edition: Default::default(),
        };
        boogiebox_db::jobs::upsert_scanned_track(&conn, &input)
            .unwrap()
            .to_string()
    }

    fn links(db: &DbPool, track: &str) -> Vec<(String, String)> {
        db.lock()
            .unwrap()
            .prepare(
                "SELECT ar.name, ta.role FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id
                 WHERE ta.track_id = ?1 ORDER BY ta.role DESC, ta.position",
            )
            .unwrap()
            .query_map([track], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[tokio::test]
    async fn a_batch_fetches_caches_and_relinks_then_has_nothing_left() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/recording/{REC}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artist-credit": [
                    {"name": "Skrillex", "joinphrase": " & ", "artist": {"id": "ae002c5d-aac6-490b-a39a-30aa9e2edf2b", "name": "Skrillex"}},
                    {"name": "Diplo", "joinphrase": "", "artist": {"id": "6fd6a0cd-8b3a-4df1-a4bf-5f1f8d1ab4f2", "name": "Diplo"}}
                ],
                "relations": [
                    {"type": "vocal", "target-type": "artist", "attributes": ["lead vocals"],
                     "artist": {"id": "1c4f7b6f-1c32-4c1a-8f0b-8a3b2d9e0f11", "name": "Justin Bieber"}}
                ]
            })))
            .expect(1)
            .mount(&server)
            .await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let db = temp_db();
        let track = seed(&db);

        let (done, stop) = run_batch(&db, &Client::new(), &CancellationToken::new()).await;
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        assert_eq!((done, stop), (1, None));
        assert_eq!(
            links(&db, &track),
            vec![
                ("Justin Bieber".into(), "performer".into()),
                ("Skrillex".into(), "main".into()),
                ("Diplo".into(), "main".into()),
            ]
        );
        // Cached: the next batch asks MusicBrainz nothing (the mock expects one call).
        let (done, _) = run_batch(&db, &Client::new(), &CancellationToken::new()).await;
        assert_eq!(done, 0);
    }

    #[tokio::test]
    async fn one_throttle_is_retried_and_the_recording_still_done() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artist-credit": [{"name": "Skrillex", "joinphrase": "", "artist": {"name": "Skrillex"}}]
            })))
            .mount(&server)
            .await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let db = temp_db();
        seed(&db);
        let (done, stop) = run_batch(&db, &Client::new(), &CancellationToken::new()).await;
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        assert_eq!((done, stop), (1, None));
    }

    /// A track "Skrillex & Diplo" on the album "Jack Ü" with no recording id, in a library that opted in to
    /// Discogs credits.
    fn seed_discogs(db: &DbPool, token: Option<&str>) -> String {
        let track = seed(db);
        let conn = db.lock().unwrap();
        conn.execute_batch(
            "UPDATE tracks SET musicbrainz_recording_id = NULL, musicbrainz_recording_source = NULL;
             UPDATE albums SET title = 'Jack Ü' ;
             UPDATE libraries SET credit_lookup_discogs = 1;",
        )
        .unwrap();
        if let Some(token) = token {
            conn.execute(
                "INSERT OR REPLACE INTO settings(key, value) VALUES('discogsToken', ?1)",
                [token],
            )
            .unwrap();
        }
        track
    }

    #[tokio::test]
    async fn discogs_finds_the_release_and_splits_the_track() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/database/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "results": [
                    {"id": 1, "title": "Jack Ü - Jack Ü Remixes"},
                    {"id": 7, "title": "Jack Ü (2) - Jack Ü"}
                ]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/releases/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": [{"name": "Jack Ü", "join": ""}],
                "tracklist": [{"position": "1", "title": "Where Are Ü Now",
                    "artists": [{"name": "Skrillex", "join": "&"}, {"name": "Diplo (2)", "join": ""}]}]
            })))
            .expect(1)
            .mount(&server)
            .await;
        std::env::set_var("BOOGIEBOX_DISCOGS_API_BASE", server.uri());
        let db = temp_db();
        let track = seed_discogs(&db, Some("tok"));
        let (done, stop) = run_discogs_batch(&db, &Client::new(), &CancellationToken::new()).await;
        // Checked: the next batch asks nothing (each mock expects one call).
        let again = run_discogs_batch(&db, &Client::new(), &CancellationToken::new()).await;
        std::env::remove_var("BOOGIEBOX_DISCOGS_API_BASE");
        assert_eq!((done, stop), (1, None));
        assert_eq!(again, (0, None));
        assert_eq!(
            links(&db, &track),
            vec![
                ("Skrillex".into(), "main".into()),
                ("Diplo".into(), "main".into())
            ]
        );
    }

    #[tokio::test]
    async fn discogs_asks_nothing_without_a_token_and_backs_off_when_throttled() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        std::env::set_var("BOOGIEBOX_DISCOGS_API_BASE", server.uri());
        let db = temp_db();
        seed_discogs(&db, None);
        let none = run_discogs_batch(&db, &Client::new(), &CancellationToken::new()).await;
        db.lock()
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO settings(key, value) VALUES('discogsToken', 'tok')",
                [],
            )
            .unwrap();
        let throttled = run_discogs_batch(&db, &Client::new(), &CancellationToken::new()).await;
        std::env::remove_var("BOOGIEBOX_DISCOGS_API_BASE");
        assert_eq!(none, (0, None));
        assert_eq!(throttled, (0, Some(Outcome::Backoff)));
        let pending = discogs::list_albums_needing_discogs_credits(&db.lock().unwrap(), 5).unwrap();
        assert_eq!(pending.len(), 1);
    }

    #[tokio::test]
    async fn a_throttle_backs_off_without_marking_the_recording_checked() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let db = temp_db();
        seed(&db);
        let (done, stop) = run_batch(&db, &Client::new(), &CancellationToken::new()).await;
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        assert_eq!((done, stop), (0, Some(Outcome::Backoff)));
        let pending = provider::list_recordings_needing_credits(&db.lock().unwrap(), 5).unwrap();
        assert_eq!(pending, vec![REC]);
    }
}
