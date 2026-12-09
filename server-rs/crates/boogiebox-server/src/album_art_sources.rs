//! Where an album's cover comes from, in one place for every path that fills it (the cover route, the
//! grid's background fill and the post-scan lane). Local sources first, none of them a provider:
//! `folder.*`/`cover.*`/`front.*`, the cover embedded in the album's first track, then the folder's only
//! image. Then the online providers, in the order [`crate::provider_order`] gives (ADR-0016).

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::artwork_cache::{
    find_named_folder_cover, find_only_folder_image, get_assigned_cache_file_path,
};
use crate::provider_order::{effective_order, Availability, DataKind, Provider};
use crate::providers::{
    cover_art_archive_album_urls, download_image_within, search_deezer_album_cover,
    search_discogs_album_cover,
};
use crate::DbPool;

/// How long an online cover download may take.
#[derive(Clone, Copy, Debug)]
pub enum Pace {
    /// Someone is looking at the album: give up quickly (Cover Art Archive took up to 20 s in phase 0).
    OnDemand,
    /// The post-scan lane: nobody waits.
    Background,
}

impl Pace {
    fn image_timeout(self) -> Duration {
        match self {
            Self::OnDemand => Duration::from_secs(5),
            Self::Background => Duration::from_secs(20),
        }
    }
}

/// The album a cover is wanted for.
pub struct CoverSubject<'a> {
    /// Album id (for its stored MusicBrainz ids).
    pub album_id: &'a str,
    /// Album title.
    pub title: &'a str,
    /// Album artist (or the main artist).
    pub artist: &'a str,
    /// One of the album's tracks (its folder holds the album's images).
    pub track_path: &'a str,
}

/// What one fill attempt did.
#[derive(Debug, Default)]
pub struct CoverOutcome {
    /// The cached original, when a source had one.
    pub cached: Option<PathBuf>,
    /// Where it came from: `folder`, `embedded`, `folder-only-image`, or a provider id.
    pub source: Option<&'static str>,
    /// True when an online provider was asked (callers pace provider sweeps on it).
    pub asked_online: bool,
}

fn store(art_root: &Path, cache_key: &str, bytes: &[u8], ext: &str) -> Option<PathBuf> {
    let dest = get_assigned_cache_file_path(art_root, cache_key, "original", ext, true)?;
    std::fs::write(&dest, bytes).ok()?;
    Some(dest)
}

fn copy_into_cache(art_root: &Path, cache_key: &str, src: &Path) -> Option<PathBuf> {
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_else(|| ".jpg".to_owned());
    let dest = get_assigned_cache_file_path(art_root, cache_key, "original", &ext, true)?;
    std::fs::copy(src, &dest).ok()?;
    Some(dest)
}

/// Local sources only (blocking: reads the album folder and the track's tags).
fn local_cover(
    art_root: &Path,
    cache_key: &str,
    track_path: &Path,
) -> Option<(PathBuf, &'static str)> {
    if let Some(src) = find_named_folder_cover(track_path) {
        if let Some(dest) = copy_into_cache(art_root, cache_key, &src) {
            return Some((dest, "folder"));
        }
    }
    if let Some(cover) = crate::embedded_art::read_embedded_cover(track_path) {
        if let Some(dest) = store(art_root, cache_key, &cover.bytes, cover.ext) {
            return Some((dest, "embedded"));
        }
    }
    let src = find_only_folder_image(track_path)?;
    copy_into_cache(art_root, cache_key, &src).map(|dest| (dest, "folder-only-image"))
}

/// Finds the album's cover and caches it as the album's original. Returns where it came from, or nothing
/// when no source had one.
pub async fn cache_album_cover(
    db: &DbPool,
    http: &reqwest::Client,
    art_root: &Path,
    cache_key: &str,
    subject: &CoverSubject<'_>,
    pace: Pace,
) -> CoverOutcome {
    let local = {
        let (art_root, cache_key) = (art_root.to_path_buf(), cache_key.to_owned());
        let track_path = PathBuf::from(subject.track_path);
        tokio::task::spawn_blocking(move || local_cover(&art_root, &cache_key, &track_path))
            .await
            .ok()
            .flatten()
    };
    if let Some((path, source)) = local {
        return CoverOutcome {
            cached: Some(path),
            source: Some(source),
            asked_online: false,
        };
    }

    let (availability, release_id, release_group_id) = {
        let (db, album_id) = (db.clone(), subject.album_id.to_owned());
        tokio::task::spawn_blocking(move || {
            let conn = db.lock().unwrap_or_else(|p| p.into_inner());
            let ids: (Option<String>, Option<String>) = conn
                .query_row(
                    "SELECT musicbrainz_release_id, musicbrainz_release_group_id FROM albums WHERE id = ?1",
                    [boogiebox_db::music::coerce_entity_id(&album_id)],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap_or((None, None));
            (Availability::load(&conn), ids.0, ids.1)
        })
        .await
        .unwrap_or_default()
    };

    let timeout = pace.image_timeout();
    let mut outcome = CoverOutcome::default();
    for provider in effective_order(DataKind::AlbumCovers, &availability) {
        let urls: Vec<String> = match provider {
            Provider::CoverArtArchive => {
                cover_art_archive_album_urls(release_id.as_deref(), release_group_id.as_deref())
            }
            Provider::Deezer => {
                outcome.asked_online = true;
                search_deezer_album_cover(http, subject.artist, subject.title)
                    .await
                    .into_iter()
                    .collect()
            }
            // Not cover sources (`default_order(AlbumCovers)` never lists them).
            Provider::MusicBrainz | Provider::Spotify | Provider::TheAudioDb => Vec::new(),
            Provider::Discogs => {
                outcome.asked_online = true;
                let token = availability.discogs_token.as_deref().unwrap_or_default();
                search_discogs_album_cover(http, token, subject.artist, subject.title)
                    .await
                    .into_iter()
                    .collect()
            }
        };
        for url in urls {
            outcome.asked_online = true;
            let Some((bytes, ext)) = download_image_within(http, &url, timeout).await else {
                continue;
            };
            let (art_root, cache_key) = (art_root.to_path_buf(), cache_key.to_owned());
            let stored =
                tokio::task::spawn_blocking(move || store(&art_root, &cache_key, &bytes, &ext))
                    .await
                    .ok()
                    .flatten();
            if let Some(path) = stored {
                let (db, id) = (db.clone(), provider.id());
                let _ = tokio::task::spawn_blocking(move || {
                    let conn = db.lock().unwrap_or_else(|p| p.into_inner());
                    boogiebox_db::artwork::record_provider_usage(&conn, id, "album_art", "fetch");
                })
                .await;
                outcome.cached = Some(path);
                outcome.source = Some(provider.id());
                return outcome;
            }
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artwork_cache::{
        build_album_art_cache_key, cache_item_dir, find_existing_cached_image,
    };
    use rusqlite::params;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn png() -> Vec<u8> {
        use image::{ImageBuffer, Rgb};
        let buf: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(2, 2, Rgb([1, 2, 3]));
        let mut out = Vec::new();
        buf.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    struct Fixture {
        pool: DbPool,
        album_id: String,
        track_path: PathBuf,
        art_root: PathBuf,
    }

    fn fixture(prefix: &str, settings: &[(&str, &str)]) -> Fixture {
        // A bare database: the full test app starts background workers that would call the mocked providers.
        let pool =
            crate::test_support::build_test_state(&crate::test_support::temp_db_path(prefix))
                .db
                .expect("test db");
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let track_path = dir.join("01.mp3");
        std::fs::write(&track_path, b"not really audio").unwrap();
        let album_id = uuid::Uuid::now_v7().to_string();
        {
            let conn = pool.lock().unwrap();
            conn.execute(
                "INSERT INTO albums(id, title, album_artist) VALUES (?1, 'Dookie', 'Green Day')",
                params![album_id],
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
        Fixture {
            pool,
            album_id,
            track_path,
            art_root: dir.join("art"),
        }
    }

    async fn run(f: &Fixture, pace: Pace) -> CoverOutcome {
        run_titled(f, "Dookie", pace).await
    }

    async fn run_titled(f: &Fixture, title: &str, pace: Pace) -> CoverOutcome {
        let key = build_album_art_cache_key(&f.album_id);
        let track = f.track_path.to_string_lossy().into_owned();
        let subject = CoverSubject {
            album_id: &f.album_id,
            title,
            artist: "Green Day",
            track_path: &track,
        };
        cache_album_cover(
            &f.pool,
            &reqwest::Client::new(),
            &f.art_root,
            &key,
            &subject,
            pace,
        )
        .await
    }

    fn deezer_hit(server_uri: &str, title: &str) -> serde_json::Value {
        serde_json::json!({ "data": [{
            "title": title,
            "artist": { "name": "Green Day" },
            "cover_xl": format!("{server_uri}/deezer-cover.jpg"),
        }]})
    }

    #[tokio::test]
    async fn local_sources_win_named_image_then_only_image_and_ask_no_provider() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        let f = fixture("cover-local", &[]);
        let dir = f.track_path.parent().unwrap();

        std::fs::write(dir.join("00-green_day-dookie-cd-flac-1994.png"), png()).unwrap();
        let only = run(&f, Pace::Background).await;
        assert_eq!(only.source, Some("folder-only-image"));
        assert!(only
            .cached
            .as_ref()
            .unwrap()
            .to_string_lossy()
            .ends_with(".png"));

        std::fs::write(dir.join("Cover.jpg"), png()).unwrap();
        let named = run(&f, Pace::Background).await;
        assert_eq!(named.source, Some("folder"));
        assert!(!named.asked_online);
        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
        // Other tests in this process may reach the mock through the shared env var; only album searches
        // would come from here.
        let album_searches = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/search/album")
            .count();
        assert_eq!(album_searches, 0);
    }

    #[tokio::test]
    async fn cover_art_archive_by_stored_id_comes_before_deezer() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_COVERART_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        let rg = "10adbe5e-a2c0-4bf3-8249-2b4cbf6e6ca8";
        Mock::given(method("GET"))
            .and(path(format!("/release-group/{rg}/front-1200")))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/png")
                    .set_body_bytes(png()),
            )
            .mount(&server)
            .await;
        let f = fixture("cover-caa", &[]);
        f.pool
            .lock()
            .unwrap()
            .execute(
                "UPDATE albums SET musicbrainz_release_group_id = ?1 WHERE id = ?2",
                params![rg, f.album_id],
            )
            .unwrap();

        let outcome = run(&f, Pace::OnDemand).await;
        std::env::remove_var("BOOGIEBOX_COVERART_API_BASE");
        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
        assert_eq!(outcome.source, Some("coverartarchive"));
        let paths: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| r.url.path().to_owned())
            .collect();
        assert!(paths.contains(&format!("/release-group/{rg}/front-1200")));
        assert!(
            !paths.iter().any(|p| p == "/search/album"),
            "Deezer never asked"
        );
        let item = cache_item_dir(&f.art_root, &build_album_art_cache_key(&f.album_id));
        assert!(find_existing_cached_image(&item).is_some());
    }

    #[tokio::test]
    async fn deezer_needs_an_exact_match_then_discogs_runs_only_with_a_token() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_DISCOGS_API_BASE", server.uri());
        // Deezer only has a different album with a similar name.
        Mock::given(method("GET"))
            .and(path("/search/album"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(deezer_hit(&server.uri(), "Insomniac Live")),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/database/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "results": [{ "cover_image": format!("{}/discogs-cover.jpg", server.uri()) }]
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/discogs-cover.jpg"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/png")
                    .set_body_bytes(png()),
            )
            .mount(&server)
            .await;

        let keyless = fixture("cover-deezer-miss", &[]);
        let miss = run_titled(&keyless, "Insomniac", Pace::Background).await;
        assert!(
            miss.cached.is_none(),
            "no exact Deezer match and no Discogs token"
        );
        assert!(miss.asked_online);

        let keyed = fixture("cover-discogs", &[("discogsToken", "tok")]);
        let hit = run_titled(&keyed, "Insomniac", Pace::Background).await;
        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
        std::env::remove_var("BOOGIEBOX_DISCOGS_API_BASE");
        assert_eq!(hit.source, Some("discogs"));
    }

    #[tokio::test]
    async fn deezer_exact_match_is_cached_and_the_keyless_switch_turns_it_off() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        Mock::given(method("GET"))
            .and(path("/search/album"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(deezer_hit(&server.uri(), "Dookie")),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/deezer-cover.jpg"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "image/png")
                    .set_body_bytes(png()),
            )
            .mount(&server)
            .await;

        let on = fixture("cover-deezer", &[]);
        assert_eq!(run(&on, Pace::Background).await.source, Some("deezer"));
        let asked = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/search/album")
            .count();

        let off = fixture("cover-keyless-off", &[("radioKeylessProviders", "false")]);
        let outcome = run(&off, Pace::Background).await;
        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
        assert!(outcome.cached.is_none());
        assert!(!outcome.asked_online);
        let album_searches = |reqs: Vec<wiremock::Request>| {
            reqs.iter()
                .filter(|r| r.url.path() == "/search/album")
                .count()
        };
        assert_eq!(
            album_searches(server.received_requests().await.unwrap()),
            asked,
            "nothing asked while off"
        );
    }
}
