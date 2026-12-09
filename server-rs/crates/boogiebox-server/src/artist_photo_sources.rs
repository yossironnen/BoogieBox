//! Where an artist's photo comes from, for every path that fills one (the photo route, the post-scan lane and
//! the photo picker): the online providers in the order [`crate::provider_order`] gives (ADR-0016). Deezer,
//! Discogs and Spotify answer with a validated artist match whose id the post-scan lane keeps; TheAudioDB is
//! asked by the artist's MusicBrainz id only.

use crate::provider_order::{effective_order, Availability, DataKind, Provider};
use crate::providers::{
    search_deezer_artist_match, search_discogs_artist_match, search_spotify_artist_match,
    ArtistProviderMatch,
};
use crate::DbPool;
use boogiebox_db::music::ArtistIdentityProvider;

/// What asking the providers found.
#[derive(Debug, Default)]
pub struct ArtistPhotoOutcome {
    /// The photo to use, from the first provider that had one.
    pub url: Option<String>,
    /// Which provider that was.
    pub provider: Option<Provider>,
    /// Every validated artist match on the way (also those without a photo), for the caller to keep.
    pub identities: Vec<(ArtistIdentityProvider, ArtistProviderMatch)>,
    /// True when any provider was asked.
    pub asked_online: bool,
}

struct Context {
    availability: Availability,
    musicbrainz_id: Option<String>,
}

async fn context(db: &DbPool, artist_id: &str) -> Context {
    let (db, artist_id) = (db.clone(), artist_id.to_owned());
    tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let musicbrainz_id: Option<String> = conn
            .query_row(
                "SELECT musicbrainz_artist_id FROM artists WHERE id = ?1",
                [boogiebox_db::music::coerce_entity_id(&artist_id)],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        Context {
            availability: Availability::load(&conn),
            musicbrainz_id,
        }
    })
    .await
    .unwrap_or(Context {
        availability: Availability::default(),
        musicbrainz_id: None,
    })
}

/// One provider's answer: an artist match (Deezer, Discogs, Spotify) and/or a photo URL.
async fn ask(
    http: &reqwest::Client,
    provider: Provider,
    ctx: &Context,
    name: &str,
) -> (
    Option<(ArtistIdentityProvider, ArtistProviderMatch)>,
    Option<String>,
) {
    let matched = |identity: ArtistIdentityProvider, m: Option<ArtistProviderMatch>| {
        let url = m.as_ref().and_then(|m| m.image_url.clone());
        (m.map(|m| (identity, m)), url)
    };
    match provider {
        Provider::Deezer => matched(
            ArtistIdentityProvider::Deezer,
            search_deezer_artist_match(http, name).await,
        ),
        Provider::Discogs => match ctx.availability.discogs_token.as_deref() {
            Some(token) => matched(
                ArtistIdentityProvider::Discogs,
                search_discogs_artist_match(http, token, name).await,
            ),
            None => (None, None),
        },
        Provider::Spotify => match &ctx.availability.spotify {
            Some((id, secret)) => matched(
                ArtistIdentityProvider::Spotify,
                search_spotify_artist_match(http, id, secret, name).await,
            ),
            None => (None, None),
        },
        Provider::TheAudioDb => match ctx.musicbrainz_id.as_deref() {
            Some(mbid) => (
                None,
                crate::about::theaudiodb_artist_thumb(http, mbid)
                    .await
                    .ok()
                    .flatten(),
            ),
            None => (None, None),
        },
        // Not artist photo sources (`default_order(ArtistPhotos)` never lists them).
        Provider::MusicBrainz | Provider::CoverArtArchive => (None, None),
    }
}

/// True when `provider` would make a request for this artist (TheAudioDB needs a MusicBrainz id).
fn would_ask(provider: Provider, ctx: &Context) -> bool {
    provider != Provider::TheAudioDb || ctx.musicbrainz_id.is_some()
}

/// Asks the providers in order and stops at the first photo.
pub async fn find_artist_photo(
    db: &DbPool,
    http: &reqwest::Client,
    artist_id: &str,
    name: &str,
) -> ArtistPhotoOutcome {
    let ctx = context(db, artist_id).await;
    let mut outcome = ArtistPhotoOutcome::default();
    for provider in effective_order(DataKind::ArtistPhotos, &ctx.availability) {
        if !would_ask(provider, &ctx) {
            continue;
        }
        outcome.asked_online = true;
        let (identity, url) = ask(http, provider, &ctx, name).await;
        outcome.identities.extend(identity);
        if let Some(url) = url {
            outcome.url = Some(url);
            outcome.provider = Some(provider);
            break;
        }
    }
    outcome
}

/// Every provider's photo for the picker, asked at once and listed in the provider order.
pub async fn artist_photo_candidates(
    db: &DbPool,
    http: &reqwest::Client,
    artist_id: &str,
    name: &str,
) -> Vec<(&'static str, String)> {
    let ctx = context(db, artist_id).await;
    let order: Vec<Provider> = effective_order(DataKind::ArtistPhotos, &ctx.availability)
        .into_iter()
        .filter(|p| would_ask(*p, &ctx))
        .collect();
    let answers =
        futures_util::future::join_all(order.iter().map(|p| ask(http, *p, &ctx, name))).await;
    order
        .into_iter()
        .zip(answers)
        .filter_map(|(provider, (_, url))| url.map(|url| (provider.id(), url)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const MBID: &str = "10adbe5e-a2c0-4bf3-8249-2b4cbf6e6ca8";

    fn db(mbid: Option<&str>, settings: &[(&str, &str)]) -> DbPool {
        // A bare database: the full test app starts background workers that would call the mocked providers.
        let pool = crate::test_support::build_test_state(&crate::test_support::temp_db_path(
            "artist-photo",
        ))
        .db
        .expect("test db");
        {
            let conn = pool.lock().unwrap();
            conn.execute(
                "INSERT INTO artists(id, name, musicbrainz_artist_id) VALUES ('ar', 'Massive Attack', ?1)",
                params![mbid],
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

    async fn mount_theaudiodb(server: &MockServer) {
        Mock::given(method("GET"))
            .and(path("/artist-mb.php"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": [{ "strArtistThumb": "https://img.example/massive.jpg" }]
            })))
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn theaudiodb_answers_after_deezer_finds_nothing_and_only_with_a_musicbrainz_id() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_THEAUDIODB_API_BASE", server.uri());
        Mock::given(method("GET"))
            .and(path("/search/artist"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "data": [] })),
            )
            .mount(&server)
            .await;
        mount_theaudiodb(&server).await;

        let with_id = db(Some(MBID), &[]);
        let found =
            find_artist_photo(&with_id, &reqwest::Client::new(), "ar", "Massive Attack").await;
        assert_eq!(found.provider, Some(Provider::TheAudioDb));
        assert_eq!(
            found.url.as_deref(),
            Some("https://img.example/massive.jpg")
        );

        let without_id = db(None, &[]);
        let missed =
            find_artist_photo(&without_id, &reqwest::Client::new(), "ar", "Massive Attack").await;
        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
        std::env::remove_var("BOOGIEBOX_THEAUDIODB_API_BASE");
        assert!(missed.url.is_none());
        assert!(missed.asked_online, "Deezer was still asked");
    }

    #[tokio::test]
    async fn the_picker_lists_every_provider_with_a_photo_in_order() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_THEAUDIODB_API_BASE", server.uri());
        Mock::given(method("GET"))
            .and(path("/search/artist"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "data": [{
                    "id": 1, "name": "Massive Attack",
                    "picture_xl": "https://img.example/deezer.jpg", "nb_fan": 1000
                }]})),
            )
            .mount(&server)
            .await;
        mount_theaudiodb(&server).await;

        let pool = db(Some(MBID), &[]);
        let picks =
            artist_photo_candidates(&pool, &reqwest::Client::new(), "ar", "Massive Attack").await;
        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
        std::env::remove_var("BOOGIEBOX_THEAUDIODB_API_BASE");
        let providers: Vec<&str> = picks.iter().map(|(p, _)| *p).collect();
        assert_eq!(providers, ["deezer", "theaudiodb"]);
    }
}
