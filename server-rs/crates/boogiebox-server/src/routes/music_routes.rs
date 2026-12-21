//! Defines Rust API routes for Music Routes server behavior.

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post, put},
    Extension, Json, Router,
};
use boogiebox_db::boogiemix::get_track_sonic_fingerprint;
use boogiebox_db::music::{
    album_change_cursor, coerce_entity_id, get_album, get_artist, get_artist_merge_info,
    get_artist_name, get_home_top_rated, get_track, interleave_by_artist, list_album_tracks,
    list_albums, list_albums_by_group_tracks, list_albums_latest, list_artist_albums,
    list_artist_appears_on, list_artists, list_artists_most_played, list_auto_dj_candidates,
    list_genres, list_home_genre_summaries, list_recently_played, list_top_played,
    lock_artist_identity, merge_artists, normalize_artist_release_types, search_music,
    unmerge_artists, update_track_metadata, ArtistList, ArtistMergeError, EntityId,
    ListAlbumsParams, ListArtistsParams, SearchMusicParams, TrackMetadataUpdate,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::{
    artist_radio::{
        build_radio, radio_options, BuiltRadio, Coverage, Focus, MixShares, RadioOptions,
        RadioReason, DEFAULT_VARIETY,
    },
    auth::AuthenticatedUser,
    home_cache::HomeQueryCache,
    radio_metadata::{radio_metadata_status, spawn_lazy_tag_fetch},
    similar_artists::{
        gather_related_candidates, resolve_local_similar_artists, SimilarArtistResult,
    },
    tag_taxonomy::MOOD_BUCKETS,
    DbPool, ErrorResponse, SharedState,
};

/// Documents the Music Router public API surface.
pub fn music_router(state: SharedState) -> Router {
    Router::new()
        // Search
        .route("/api/search", get(search_handler))
        // Genres
        .route("/api/genres", get(genres_handler))
        .route("/api/home/genres", get(home_genres_handler))
        // Home
        .route("/api/home/top-rated", get(home_top_rated_handler))
        .route("/api/home/genre-covers", get(home_genre_covers_handler))
        // Artists - specific routes BEFORE parameterized ones
        .route("/api/artists/most-played", get(artists_most_played_handler))
        .route("/api/artists/merge", post(merge_artists_handler))
        .route("/api/artists", get(list_artists_handler))
        .route("/api/artists/{id}", get(get_artist_handler))
        .route("/api/artists/{id}/similar", get(similar_artists_handler))
        .route("/api/artists/{id}/albums", get(artist_albums_handler))
        .route("/api/artists/{id}/credits", get(artist_credits_handler))
        .route("/api/artists/{id}/tracks", get(artist_tracks_handler))
        .route(
            "/api/artists/{id}/appears-on",
            get(artist_appears_on_handler),
        )
        .route("/api/artists/{id}/radio", get(artist_radio_handler))
        .route(
            "/api/artists/{id}/radio/options",
            get(artist_radio_options_handler),
        )
        .route(
            "/api/radio/metadata/status",
            get(radio_metadata_status_handler),
        )
        .route(
            "/api/artists/{id}/release-types/resolve",
            post(resolve_artist_release_types_handler),
        )
        .route(
            "/api/artists/{id}/merge-info",
            get(artist_merge_info_handler),
        )
        .route("/api/artists/{id}/unmerge", post(unmerge_artist_handler))
        .route(
            "/api/artists/{id}/lock-identity",
            post(lock_artist_identity_handler),
        )
        // Albums - specific routes BEFORE parameterized ones
        .route("/api/albums/latest", get(albums_latest_handler))
        .route(
            "/api/albums/by-group/tracks",
            get(albums_by_group_tracks_handler),
        )
        .route(
            "/api/albums/change-cursor",
            get(album_change_cursor_handler),
        )
        .route("/api/albums", get(list_albums_handler))
        .route("/api/albums/{id}", get(get_album_handler))
        .route("/api/albums/{id}/tracks", get(album_tracks_handler))
        .route("/api/albums/{id}/sounds-like", get(similar_albums_handler))
        .route("/api/album-versions", get(album_versions_index_handler))
        .route("/api/albums/{id}/versions", get(album_versions_handler))
        .route(
            "/api/albums/{id}/version-pin",
            put(pin_album_version_handler).delete(unpin_album_version_handler),
        )
        // Tracks — specific sub-routes BEFORE parameterized {id}
        .route("/api/tracks/recently-played", get(recently_played_handler))
        .route("/api/tracks/top-played", get(top_played_handler))
        .route(
            "/api/tracks/{id}/sonic-fingerprint",
            get(track_sonic_fingerprint_handler),
        )
        .route("/api/tracks/{id}", get(get_track_handler))
        .route("/api/tracks/{id}/metadata", put(track_metadata_handler))
        .route("/api/tracks/{id}/credits", get(track_credits_handler))
        .route("/api/tracks/{id}/sounds-like", get(sounds_like_handler))
        .route("/api/tracks/{id}/sound-radio", get(sound_radio_handler))
        .route("/api/tracks/{id}/journey", get(journey_handler))
        // Library radio ("Play library radio"). `/api/auto-dj/tracks` is the pre-0.9.57 path, kept one release.
        .route("/api/library-radio/tracks", get(library_radio_handler))
        .route("/api/auto-dj/tracks", get(library_radio_handler))
        .layer(Extension(HomeQueryCache::default()))
        .with_state(state)
}

pub(super) async fn cached_home_query<T: Serialize>(
    state: SharedState,
    cache: HomeQueryCache,
    key: String,
    load: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<T> + Send + 'static,
) -> axum::response::Response {
    let Some(db) = get_db(&state) else {
        return setup_required();
    };
    match tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        cache.read(&db, &conn, key, load)
    })
    .await
    {
        Ok(Some(body)) => (
            StatusCode::OK,
            [
                (axum::http::header::CONTENT_TYPE, "application/json"),
                (axum::http::header::CACHE_CONTROL, "private, no-store"),
            ],
            body,
        )
            .into_response(),
        _ => internal_error(),
    }
}

#[derive(Deserialize)]
struct GenreCoversQuery {
    genre: String,
}

async fn home_genre_covers_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Extension(cache): Extension<HomeQueryCache>,
    Query(q): Query<GenreCoversQuery>,
) -> impl IntoResponse {
    // Cap cache keys and SQL input; missing genre is rejected by the extractor.
    let genre = q.genre.trim().to_lowercase();
    if genre.is_empty() || genre.len() > 512 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let key = format!("{}:covers:{genre}", user.id);
    cached_home_query(state, cache, key, move |conn| {
        boogiebox_db::music::list_home_genre_covers(conn, &genre)
    })
    .await
}

// -- Query param structs -------------------------------------------------------

#[derive(Debug, Deserialize)]
struct SearchQuery {
    q: Option<String>,
    library_id: Option<String>,
    genre: Option<String>,
    year: Option<String>,
    format: Option<String>,
    sort: Option<String>,
    order: Option<String>,
    page: Option<String>,
    limit: Option<String>,
    search_mode: Option<String>,
    include_artists: Option<String>,
    include_albums: Option<String>,
    include_total: Option<String>,
    sonic_fingerprint_only: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LimitQuery {
    limit: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SimilarArtistsResponse {
    source_artist_id: EntityId,
    artists: Vec<SimilarArtistResult>,
}

#[derive(Debug, Deserialize)]
struct ArtistBrowseQuery {
    library_id: Option<String>,
    library_ids: Option<String>,
    genres: Option<String>,
    limit: Option<String>,
    offset: Option<String>,
    q: Option<String>,
    starts_with: Option<String>,
    order: Option<String>,
    view: Option<String>,
    paged: Option<String>,
    sonic_fingerprint_only: Option<String>,
    hide_compilation_only: Option<String>,
    include_featured: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AlbumBrowseQuery {
    library_id: Option<String>,
    library_ids: Option<String>,
    genres: Option<String>,
    group_by: Option<String>,
    sonic_fingerprint_only: Option<String>,
    after_album_rowid: Option<u64>,
    through_album_rowid: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct AlbumByGroupQuery {
    title: Option<String>,
    album_artist: Option<String>,
    library_id: Option<String>,
    library_ids: Option<String>,
    /// The opened album: only rows of its edition (D4 splits share a title and album artist).
    album_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ArtistAlbumsQuery {
    library_id: Option<String>,
    library_ids: Option<String>,
}

#[derive(Debug, Deserialize)]
struct LibraryRadioQuery {
    genres: Option<String>,
    library_id: Option<String>,
    limit: Option<String>,
}

#[derive(Debug, Serialize)]
struct RadioTrackOut {
    #[serde(flatten)]
    track: boogiebox_db::music::TrackRow,
    radio_reason: RadioReason,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArtistRadioResponse {
    artist: String,
    /// The seed artist's leading tags (kept from v1).
    tags: Vec<String>,
    /// Mood buckets in effect (requested or auto-picked).
    moods: Vec<String>,
    mix: MixShares,
    coverage: Coverage,
    degraded: Option<String>,
    tracks: Vec<RadioTrackOut>,
}

#[derive(Deserialize)]
struct SoundsLikeQuery {
    limit: Option<String>,
    library_ids: Option<String>,
    library_id: Option<String>,
}

#[derive(Serialize)]
struct SoundsLikeTrackOut {
    #[serde(flatten)]
    track: boogiebox_db::music::TrackRow,
    /// Cosine similarity of the two sound profiles (−1..1, rounded to 3 places).
    similarity: f32,
}

#[derive(Serialize)]
struct SoundsLikeResponse {
    seed: boogiebox_db::music::TrackRow,
    tracks: Vec<SoundsLikeTrackOut>,
}

#[derive(Serialize)]
struct SoundRadioResponse {
    seed: boogiebox_db::music::TrackRow,
    /// The seed first, then the radio.
    tracks: Vec<boogiebox_db::music::TrackRow>,
}

/// Default and largest list lengths for "Sounds Like This" and Sound Radio.
const SOUNDS_LIKE_LIMITS: (i64, i64) = (50, 200);
const SOUND_RADIO_LIMITS: (i64, i64) = (60, 200);
/// Tracks per artist: the list shows more artists, the radio allows a little more of each.
const SOUNDS_LIKE_PER_ARTIST: usize = 2;
const SOUND_RADIO_PER_ARTIST: usize = 3;

/// Runs a "sounds like" pick for a track: `Err` is the response (404 unknown track, 409 `no_profile`).
async fn track_sounds_like(
    state: &SharedState,
    user_id: &str,
    id: &str,
    q: &SoundsLikeQuery,
    options: crate::sound_profiles::PickOptions,
) -> Result<crate::sound_profiles::SoundsLike, Box<axum::response::Response>> {
    let db = get_db(state).ok_or_else(|| Box::new(setup_required()))?;
    let libraries: Vec<String> =
        parse_library_ids(q.library_ids.as_deref(), q.library_id.as_deref())
            .iter()
            .map(ToString::to_string)
            .collect();
    let libraries = (!libraries.is_empty()).then(|| libraries.into_iter().collect());
    let picked = crate::sound_profiles::sounds_like(
        &db,
        user_id,
        crate::sound_profiles::SoundSeed::Track(id.to_string()),
        libraries,
        options,
    )
    .await
    .map_err(|e| {
        tracing::warn!("[sound-profiles] sounds like failed: {e}");
        Box::new(internal_error())
    })?;
    match picked {
        Some(found) if found.seed.is_some() => Ok(found),
        _ => {
            let track_id = id.to_string();
            let exists = tokio::task::spawn_blocking(move || {
                let conn = db.lock().unwrap_or_else(|p| p.into_inner());
                boogiebox_db::sound_profiles::profile_owner(&conn, &track_id)
            })
            .await
            .ok()
            .and_then(Result::ok)
            .flatten()
            .is_some();
            Err(Box::new(if exists {
                conflict("no_profile")
            } else {
                not_found("Track not found")
            }))
        }
    }
}

/// `GET /api/tracks/{id}/sounds-like`: tracks whose sound profile is closest to this track's.
async fn sounds_like_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<SoundsLikeQuery>,
) -> axum::response::Response {
    let limit = parse_limit(
        q.limit.as_deref(),
        SOUNDS_LIKE_LIMITS.0,
        SOUNDS_LIKE_LIMITS.1,
    ) as usize;
    let options = crate::sound_profiles::PickOptions {
        limit,
        per_artist: SOUNDS_LIKE_PER_ARTIST,
    };
    let found = match track_sounds_like(&state, &user.id, &id, &q, options).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    let Some(seed) = found.seed else {
        return internal_error();
    };
    let body = SoundsLikeResponse {
        seed,
        tracks: found
            .tracks
            .into_iter()
            .map(|(c, score)| SoundsLikeTrackOut {
                track: c.track,
                similarity: (score * 1000.0).round() / 1000.0,
            })
            .collect(),
    };
    (StatusCode::OK, Json(body)).into_response()
}

#[derive(Serialize)]
struct SimilarAlbumOut {
    #[serde(flatten)]
    album: boogiebox_db::music::AlbumRow,
    /// Cosine similarity of the two albums' average profiles (−1..1, rounded to 3 places).
    similarity: f32,
}

#[derive(Serialize)]
struct SimilarAlbumsResponse {
    albums: Vec<SimilarAlbumOut>,
}

/// `GET /api/albums/{id}/sounds-like`: albums by other artists whose average sound is closest to this album's.
/// Empty when it has no sound profiles; 404 for an unknown album.
async fn similar_albums_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<LimitQuery>,
) -> axum::response::Response {
    let Some(db) = get_db(&state) else {
        return setup_required();
    };
    let limit = parse_limit(q.limit.as_deref(), 12, 50) as usize;
    match crate::album_similarity::similar_albums(&db, &user.id, &coerce_entity_id(&id), limit)
        .await
    {
        Ok(Some(found)) => {
            let albums = found
                .into_iter()
                .map(|(album, score)| SimilarAlbumOut {
                    album,
                    similarity: (score * 1000.0).round() / 1000.0,
                })
                .collect();
            (StatusCode::OK, Json(SimilarAlbumsResponse { albums })).into_response()
        }
        Ok(None) => not_found("Album not found"),
        Err(e) => {
            tracing::warn!("[sound-profiles] similar albums failed: {e}");
            internal_error()
        }
    }
}

/// `GET /api/tracks/{id}/sound-radio`: a queue that starts with the track and goes on with tracks that sound like
/// it, shuffled a little inside similarity bands.
async fn sound_radio_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<SoundsLikeQuery>,
) -> axum::response::Response {
    let limit = parse_limit(
        q.limit.as_deref(),
        SOUND_RADIO_LIMITS.0,
        SOUND_RADIO_LIMITS.1,
    ) as usize;
    let options = crate::sound_profiles::PickOptions {
        limit: limit * 2,
        per_artist: SOUND_RADIO_PER_ARTIST,
    };
    let found = match track_sounds_like(&state, &user.id, &id, &q, options).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    let Some(seed) = found.seed else {
        return internal_error();
    };
    let mut rng = rand::rng();
    let mut next = move || rand::RngExt::random::<f64>(&mut rng);
    let ordered = crate::sound_profiles::radio_order(
        found.tracks,
        |(c, _)| c.artist_id.clone().unwrap_or_default(),
        &mut next,
    );
    let mut tracks = vec![seed.clone()];
    tracks.extend(ordered.into_iter().take(limit).map(|(c, _)| c.track));
    (StatusCode::OK, Json(SoundRadioResponse { seed, tracks })).into_response()
}

#[derive(Deserialize)]
struct JourneyQuery {
    to: Option<String>,
    count: Option<String>,
    library_ids: Option<String>,
    library_id: Option<String>,
}

#[derive(Serialize)]
struct JourneyTrackOut {
    #[serde(flatten)]
    track: boogiebox_db::music::TrackRow,
    /// How alike it sounds to the start and to the end: library percentiles (0–1, -1 without a library scale).
    to_start: f64,
    to_end: f64,
}

#[derive(Serialize)]
struct JourneyResponse {
    /// The start first and the end last.
    tracks: Vec<JourneyTrackOut>,
}

/// Default journey length (the two ends included).
const JOURNEY_DEFAULT: i64 = 25;

/// `GET /api/tracks/{id}/journey?to={trackId}`: a path of tracks from this track to `to` through sound profiles.
/// 404 for an unknown track; 409 `no_profile_start` / `no_profile_end` / `same_song`.
async fn journey_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<JourneyQuery>,
) -> axum::response::Response {
    use crate::sound_journey::{journey, End, Journey, MAX_TRACKS, MIN_TRACKS};
    let Some(db) = get_db(&state) else {
        return setup_required();
    };
    let Some(to) = q.to.as_deref().map(str::trim).filter(|t| !t.is_empty()) else {
        return bad_request("to is required");
    };
    let count = q
        .count
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(JOURNEY_DEFAULT)
        .clamp(MIN_TRACKS as i64, MAX_TRACKS as i64) as usize;
    let libraries: Vec<String> =
        parse_library_ids(q.library_ids.as_deref(), q.library_id.as_deref())
            .iter()
            .map(ToString::to_string)
            .collect();
    let libraries = (!libraries.is_empty()).then(|| libraries.into_iter().collect());
    let stops = match journey(&db, &user.id, &id, to, count, libraries).await {
        Ok(Journey::Path(stops)) => stops,
        Ok(Journey::Unknown(_)) => return not_found("Track not found"),
        Ok(Journey::SameSong) => return conflict("same_song"),
        Ok(Journey::NoProfile(End::Start)) => return conflict("no_profile_start"),
        Ok(Journey::NoProfile(End::End)) => return conflict("no_profile_end"),
        Err(e) => {
            tracing::warn!("[sound-profiles] journey failed: {e}");
            return internal_error();
        }
    };
    let ids: Vec<String> = stops.iter().map(|s| s.id.clone()).collect();
    let user_id = user.id.clone();
    let rows = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::sound_profiles::sound_candidates(&conn, &user_id, &ids)
    })
    .await;
    let rows = match rows {
        Ok(Ok(rows)) => rows,
        _ => return internal_error(),
    };
    let mut by_id: std::collections::HashMap<String, boogiebox_db::music::TrackRow> = rows
        .into_iter()
        .map(|c| (c.track.id.to_string(), c.track))
        .collect();
    let tracks = stops
        .into_iter()
        .filter_map(|s| {
            by_id.remove(&s.id).map(|track| JourneyTrackOut {
                track,
                to_start: s.to_start,
                to_end: s.to_end,
            })
        })
        .collect();
    (StatusCode::OK, Json(JourneyResponse { tracks })).into_response()
}

// -- Helpers -------------------------------------------------------------------

fn get_db(state: &SharedState) -> Option<DbPool> {
    state.read().unwrap_or_else(|p| p.into_inner()).db.clone()
}

fn parse_limit(raw: Option<&str>, default: i64, max: i64) -> i64 {
    raw.and_then(|s| s.parse::<i64>().ok())
        .map(|n| n.clamp(1, max))
        .unwrap_or(default)
}

fn parse_genres(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw else { return vec![] };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for part in raw.split(',').map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let lower = part.to_lowercase();
        if seen.insert(lower) {
            out.push(part.to_owned());
        }
    }
    out
}

fn parse_library_ids(raw_ids: Option<&str>, raw_id: Option<&str>) -> Vec<EntityId> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for src in [raw_id, raw_ids].iter().flatten() {
        for part in src.split(',').map(|p| p.trim()).filter(|p| !p.is_empty()) {
            if seen.insert(part.to_owned()) {
                out.push(coerce_entity_id(part));
            }
        }
    }
    out
}

fn bad_request(msg: impl Into<String>) -> axum::response::Response {
    (
        StatusCode::BAD_REQUEST,
        Json(ErrorResponse {
            error: msg.into(),
            setup_required: None,
        }),
    )
        .into_response()
}

fn forbidden(msg: impl Into<String>) -> axum::response::Response {
    (
        StatusCode::FORBIDDEN,
        Json(ErrorResponse {
            error: msg.into(),
            setup_required: None,
        }),
    )
        .into_response()
}

/// Admins, and users granted the "Allow metadata editing" permission, may edit
/// track/album/artist tag metadata. Mirrors the same check in
/// `playlist_routes.rs` (album/artist metadata edit) — kept as a local copy
/// since each route module owns its small helpers here (see `get_db`,
/// `setup_required`, etc. above).
fn can_edit_metadata(user: &AuthenticatedUser) -> bool {
    user.is_admin() || user.can_edit_metadata
}

fn not_found(msg: impl Into<String>) -> axum::response::Response {
    (
        StatusCode::NOT_FOUND,
        Json(ErrorResponse {
            error: msg.into(),
            setup_required: None,
        }),
    )
        .into_response()
}

fn setup_required() -> axum::response::Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(ErrorResponse {
            error: "Database not configured".into(),
            setup_required: Some(true),
        }),
    )
        .into_response()
}

fn internal_error() -> axum::response::Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(ErrorResponse {
            error: "Internal server error".into(),
            setup_required: None,
        }),
    )
        .into_response()
}

fn conflict(msg: impl Into<String>) -> axum::response::Response {
    (
        StatusCode::CONFLICT,
        Json(ErrorResponse {
            error: msg.into(),
            setup_required: None,
        }),
    )
        .into_response()
}

/// Maps artist merge/unmerge validation errors to HTTP responses. Matches
/// the variant directly (not its rendered `Display` text) — see the
/// `boogiemix_routes.rs` bug this pattern was adopted to avoid.
fn map_merge_error(err: ArtistMergeError) -> axum::response::Response {
    match err {
        ArtistMergeError::TooFewArtists
        | ArtistMergeError::EmptyName
        | ArtistMergeError::VariousArtistsNotMergeable
        | ArtistMergeError::InvalidMaster
        | ArtistMergeError::NoMembersSelected
        | ArtistMergeError::IdentityNotPending => bad_request(err.to_string()),
        ArtistMergeError::ArtistNotFound | ArtistMergeError::NotAMergeMaster => {
            not_found(err.to_string())
        }
        ArtistMergeError::AlreadyMerged => conflict(err.to_string()),
        ArtistMergeError::Db(_) => internal_error(),
    }
}

// -- Search --------------------------------------------------------------------

async fn search_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Query(q): Query<SearchQuery>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };

    let query_str = q.q.as_deref().unwrap_or("").to_owned();
    let sort = q.sort.as_deref().unwrap_or("title").to_owned();
    let order = q.order.as_deref().unwrap_or("asc").to_owned();
    let page = q
        .page
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(1)
        .max(1);
    let limit = q
        .limit
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(50)
        .clamp(1, 200);
    let search_mode = q.search_mode.as_deref().unwrap_or("default");
    let is_mobile_tracks = search_mode == "mobile_tracks";
    let include_artists = q
        .include_artists
        .as_deref()
        .map(|s| s == "true" || s == "1")
        .unwrap_or(!is_mobile_tracks);
    let include_albums = q
        .include_albums
        .as_deref()
        .map(|s| s == "true" || s == "1")
        .unwrap_or(!is_mobile_tracks);
    let include_total = q
        .include_total
        .as_deref()
        .map(|s| s == "true" || s == "1")
        .unwrap_or(!is_mobile_tracks);
    let library_id = q.library_id.as_deref().map(|s| {
        s.parse::<i64>()
            .map(EntityId::Int)
            .unwrap_or_else(|_| EntityId::Str(s.to_owned()))
    });
    let genre = q.genre.clone();
    let year: Option<i64> = q.year.as_deref().and_then(|s| s.parse().ok());
    let format = q.format.clone();
    let sonic_fingerprint_only = q
        .sonic_fingerprint_only
        .as_deref()
        .map(|s| s == "true" || s == "1")
        .unwrap_or(false);
    let user_id = user.id.clone();

    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().expect("db");
        search_music(
            &conn,
            SearchMusicParams {
                user_id: &user_id,
                q: &query_str,
                library_id,
                genre: genre.as_deref(),
                year,
                format: format.as_deref(),
                sort: &sort,
                order: &order,
                page,
                limit,
                include_artists,
                include_albums,
                include_total,
                mobile_tracks_mode: is_mobile_tracks,
                sonic_fingerprint_only,
            },
        )
    })
    .await;

    match result {
        Ok(Ok(v)) => (StatusCode::OK, Json(v)).into_response(),
        _ => internal_error(),
    }
}

// -- Genres --------------------------------------------------------------------

async fn genres_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Extension(cache): Extension<HomeQueryCache>,
) -> impl IntoResponse {
    let user_id = user.id;
    let key = format!("{user_id}:genres");
    cached_home_query(state, cache, key, list_genres).await
}

async fn home_genres_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Extension(cache): Extension<HomeQueryCache>,
    Query(q): Query<LimitQuery>,
) -> impl IntoResponse {
    let limit = parse_limit(q.limit.as_deref(), 12, 12) as usize;
    let user_id = user.id;
    let key = format!("{user_id}:home-genres:{limit}");
    cached_home_query(state, cache, key, move |conn| {
        list_home_genre_summaries(conn, limit)
    })
    .await
}

// -- Home top-rated ------------------------------------------------------------

async fn home_top_rated_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Extension(cache): Extension<HomeQueryCache>,
    Query(q): Query<LimitQuery>,
) -> impl IntoResponse {
    let limit = parse_limit(q.limit.as_deref(), 5, 500);
    let user_id = user.id;
    let key = format!("{user_id}:top-rated:{limit}");
    cached_home_query(state, cache, key, move |conn| {
        get_home_top_rated(conn, &user_id, limit)
    })
    .await
}

// -- Artists -------------------------------------------------------------------

async fn list_artists_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Query(q): Query<ArtistBrowseQuery>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };

    let genres = parse_genres(q.genres.as_deref());
    let library_ids = parse_library_ids(q.library_ids.as_deref(), q.library_id.as_deref());
    let page_limit: Option<i64> = match q.limit.as_deref() {
        Some(s) => match s.parse::<i64>() {
            Ok(n) if (1..=500).contains(&n) => Some(n),
            Ok(_) => return bad_request("limit must be between 1 and 500"),
            Err(_) => return bad_request("limit must be an integer"),
        },
        None => None,
    };
    let page_offset: i64 = match q.offset.as_deref() {
        Some(s) => match s.parse::<i64>() {
            Ok(n) if n >= 0 => n,
            _ => return bad_request("offset must be a non-negative integer"),
        },
        None => 0,
    };
    let order_dir = match q.order.as_deref().unwrap_or("asc") {
        "asc" => "ASC",
        "desc" => "DESC",
        _ => return bad_request("order must be asc or desc"),
    };
    let full_view = match q.view.as_deref().unwrap_or("full") {
        "full" => true,
        "summary" => false,
        _ => return bad_request("view must be full or summary"),
    };
    let starts_with: Option<String> = match q.starts_with.as_deref() {
        Some(s) => {
            let n = s.trim().to_uppercase();
            if n.len() != 1 || !n.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                return bad_request("starts_with must be a single letter A-Z");
            }
            Some(n)
        }
        None => None,
    };
    let name_query: Option<String> = match q.q.as_deref() {
        Some(s) => {
            let t = s.trim().to_owned();
            if t.is_empty() {
                None
            } else if t.len() > 120 {
                return bad_request("q must be 120 characters or fewer");
            } else {
                Some(t)
            }
        }
        None => None,
    };
    let wants_paged = q
        .paged
        .as_deref()
        .is_some_and(|v| matches!(v, "1" | "true" | "yes"))
        || page_limit.is_some()
        || page_offset > 0;
    let sonic_fingerprint_only = q
        .sonic_fingerprint_only
        .as_deref()
        .map(|s| s == "true" || s == "1")
        .unwrap_or(false);
    let hide_compilation_only = q
        .hide_compilation_only
        .as_deref()
        .map(|s| s == "true" || s == "1")
        .unwrap_or(false);
    let include_featured = q
        .include_featured
        .as_deref()
        .map(|s| s == "true" || s == "1")
        .unwrap_or(false);

    let user_id = user.id.clone();
    let result = tokio::task::spawn_blocking(move || {
        let conn = db.lock().expect("db");
        list_artists(
            &conn,
            ListArtistsParams {
                user_id: &user_id,
                genres: &genres,
                library_ids: &library_ids,
                starts_with: starts_with.as_deref(),
                name_query: name_query.as_deref(),
                order_dir,
                full_view,
                page_limit: if wants_paged {
                    page_limit.or(Some(100))
                } else {
                    page_limit
                },
                page_offset,
                sonic_fingerprint_only,
                hide_compilation_only,
                include_featured,
            },
        )
    })
    .await;

    match result {
        Ok(Ok(ArtistList::Page(page))) => (StatusCode::OK, Json(page)).into_response(),
        Ok(Ok(ArtistList::All(rows))) => (StatusCode::OK, Json(rows)).into_response(),
        _ => internal_error(),
    }
}

async fn get_artist_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let artist_id = coerce_entity_id(&id);
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        get_artist(&db.lock().expect("db"), &user_id, &artist_id)
    })
    .await
    {
        Ok(Ok(Some(artist))) => (StatusCode::OK, Json(artist)).into_response(),
        Ok(Ok(None)) => not_found("Artist not found"),
        _ => internal_error(),
    }
}

// -- Artist consolidation (merge/unmerge) --------------------------------------
// See wip/artist-consolidation-implementation-plan.md.

#[derive(Debug, Deserialize)]
struct MergeArtistsPayload {
    artist_ids: Vec<String>,
    master_name: String,
    master_artist_id: Option<String>,
}

/// `POST /api/artists/merge` — merges 2+ artist rows into one. Requires
/// "Allow metadata editing" (or admin).
async fn merge_artists_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Json(payload): Json<MergeArtistsPayload>,
) -> impl IntoResponse {
    if !can_edit_metadata(&user) {
        return forbidden("Forbidden");
    }
    let db = match get_db(&state) {
        Some(db) => db,
        None => return setup_required(),
    };
    let artist_ids: Vec<EntityId> = payload
        .artist_ids
        .iter()
        .map(|id| coerce_entity_id(id))
        .collect();
    let master_artist_id = payload.master_artist_id.as_deref().map(coerce_entity_id);
    let master_name = payload.master_name;
    let acting_user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        merge_artists(
            &db.lock().expect("db"),
            &artist_ids,
            &master_name,
            master_artist_id.as_ref(),
            &acting_user_id,
        )
    })
    .await
    {
        Ok(Ok(artist)) => (StatusCode::OK, Json(artist)).into_response(),
        Ok(Err(e)) => map_merge_error(e),
        Err(_) => internal_error(),
    }
}

/// `GET /api/artists/{id}/merge-info` — whether `id` is a merge master and,
/// if so, which names were absorbed into it. Powers the "Merged from" panel
/// and the unmerge modal's member checklist. No permission gate — read-only.
async fn artist_merge_info_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(db) => db,
        None => return setup_required(),
    };
    let artist_id = coerce_entity_id(&id);
    match tokio::task::spawn_blocking(move || {
        get_artist_merge_info(&db.lock().expect("db"), &artist_id)
    })
    .await
    {
        Ok(Ok(info)) => (StatusCode::OK, Json(info)).into_response(),
        _ => internal_error(),
    }
}

#[derive(Debug, Deserialize)]
struct UnmergePayload {
    member_ids: Vec<String>,
}

/// `POST /api/artists/{id}/unmerge` — splits the given merge members back
/// out into their own artist rows. Requires "Allow metadata editing" (or
/// admin).
async fn unmerge_artist_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Json(payload): Json<UnmergePayload>,
) -> impl IntoResponse {
    if !can_edit_metadata(&user) {
        return forbidden("Forbidden");
    }
    let db = match get_db(&state) {
        Some(db) => db,
        None => return setup_required(),
    };
    let master_id = coerce_entity_id(&id);
    let member_ids: Vec<EntityId> = payload
        .member_ids
        .iter()
        .map(|id| coerce_entity_id(id))
        .collect();
    let acting_user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        unmerge_artists(
            &db.lock().expect("db"),
            &master_id,
            &member_ids,
            &acting_user_id,
        )
    })
    .await
    {
        Ok(Ok(result)) => (StatusCode::OK, Json(result)).into_response(),
        Ok(Err(e)) => map_merge_error(e),
        Err(_) => internal_error(),
    }
}

/// `POST /api/artists/{id}/lock-identity` — manually locks a merge master
/// still waiting on its post-merge online identity match (§6.5's "Lock
/// now"). Requires "Allow metadata editing" (or admin).
async fn lock_artist_identity_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if !can_edit_metadata(&user) {
        return forbidden("Forbidden");
    }
    let db = match get_db(&state) {
        Some(db) => db,
        None => return setup_required(),
    };
    let artist_id = coerce_entity_id(&id);
    let acting_user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        lock_artist_identity(&db.lock().expect("db"), &artist_id, &acting_user_id)
    })
    .await
    {
        Ok(Ok(artist)) => (StatusCode::OK, Json(artist)).into_response(),
        Ok(Err(e)) => map_merge_error(e),
        Err(_) => internal_error(),
    }
}

async fn similar_artists_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<LimitQuery>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(db) => db,
        None => return setup_required(),
    };
    let http_client = state
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .http_client
        .clone();
    let artist_id = coerce_entity_id(&id);
    let limit = parse_limit(q.limit.as_deref(), 12, 50) as usize;
    let related = match gather_related_candidates(&db, &http_client, &artist_id, None).await {
        Ok(Some(related)) => related,
        Ok(None) => return not_found("Artist not found"),
        Err(_) => return internal_error(),
    };

    let user_id = user.id;
    let response_source_id = artist_id.clone();
    match tokio::task::spawn_blocking(move || {
        let conn = db.lock().expect("db");
        resolve_local_similar_artists(
            &conn,
            &user_id,
            &artist_id,
            &related.deezer,
            &related.listenbrainz,
            limit,
        )
    })
    .await
    {
        Ok(Ok(artists)) => (
            StatusCode::OK,
            Json(SimilarArtistsResponse {
                source_artist_id: response_source_id,
                artists,
            }),
        )
            .into_response(),
        _ => internal_error(),
    }
}

async fn artists_most_played_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Extension(cache): Extension<HomeQueryCache>,
    Query(q): Query<LimitQuery>,
) -> impl IntoResponse {
    let limit = parse_limit(q.limit.as_deref(), 10, 500);
    let user_id = user.id;
    let key = format!("{user_id}:most-played:{limit}");
    cached_home_query(state, cache, key, move |conn| {
        list_artists_most_played(conn, &user_id, limit)
    })
    .await
}

async fn artist_albums_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<ArtistAlbumsQuery>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let artist_id = coerce_entity_id(&id);
    let library_ids = parse_library_ids(q.library_ids.as_deref(), q.library_id.as_deref());
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        list_artist_albums(&db.lock().expect("db"), &user_id, &artist_id, &library_ids)
    })
    .await
    {
        Ok(Ok(rows)) => (StatusCode::OK, Json(rows)).into_response(),
        _ => internal_error(),
    }
}

/// An artist's Credits section (tracks they are credited on other than as the track's own artist).
async fn artist_credits_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<ArtistAlbumsQuery>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let artist_id = coerce_entity_id(&id);
    let library_ids = parse_library_ids(q.library_ids.as_deref(), q.library_id.as_deref());
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        boogiebox_db::credits::view::artist_credits(
            &db.lock().unwrap_or_else(|p| p.into_inner()),
            &user_id,
            &artist_id,
            &library_ids,
        )
    })
    .await
    {
        Ok(Ok(credits)) => (StatusCode::OK, Json(credits)).into_response(),
        _ => internal_error(),
    }
}

#[derive(Debug, Deserialize)]
struct ArtistTracksQuery {
    library_id: Option<String>,
    library_ids: Option<String>,
    /// `all` (default: every track the artist performs on) or `main` (only their own tracks).
    scope: Option<String>,
}

/// The artist page's Play: every track the artist performs on, their own albums first.
async fn artist_tracks_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<ArtistTracksQuery>,
) -> impl IntoResponse {
    let main_only = match q.scope.as_deref().unwrap_or("all") {
        "all" => false,
        "main" => true,
        _ => return bad_request("scope must be all or main"),
    };
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let artist_id = coerce_entity_id(&id);
    let library_ids = parse_library_ids(q.library_ids.as_deref(), q.library_id.as_deref());
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        boogiebox_db::credits::view::artist_play_tracks(
            &db.lock().unwrap_or_else(|p| p.into_inner()),
            &user_id,
            &artist_id,
            &library_ids,
            main_only,
        )
    })
    .await
    {
        Ok(Ok(rows)) => (StatusCode::OK, Json(rows)).into_response(),
        _ => internal_error(),
    }
}

/// A track's credits for Track Info: the tagged artist text and every credited artist with role and source.
async fn track_credits_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let track_id = coerce_entity_id(&id);
    match tokio::task::spawn_blocking(move || {
        boogiebox_db::credits::view::track_credits_view(
            &db.lock().unwrap_or_else(|p| p.into_inner()),
            &track_id,
        )
    })
    .await
    {
        Ok(Ok(Some(view))) => (StatusCode::OK, Json(view)).into_response(),
        Ok(Ok(None)) => not_found("Track not found"),
        _ => internal_error(),
    }
}

async fn artist_appears_on_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<ArtistAlbumsQuery>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let artist_id = coerce_entity_id(&id);
    let library_ids = parse_library_ids(q.library_ids.as_deref(), q.library_id.as_deref());
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        let conn = db.lock().expect("db");
        let artist_name = conn
            .query_row(
                "SELECT name FROM artists WHERE id=?",
                rusqlite::params![&artist_id],
                |r| r.get::<_, String>(0),
            )
            .ok();
        match artist_name {
            None => Ok(None),
            Some(name) => {
                list_artist_appears_on(&conn, &user_id, &artist_id, &name, &library_ids).map(Some)
            }
        }
    })
    .await
    {
        Ok(Ok(Some(rows))) => (StatusCode::OK, Json(rows)).into_response(),
        Ok(Ok(None)) => not_found("Artist not found"),
        _ => internal_error(),
    }
}

// -- Albums --------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct ArtistRadioQuery {
    limit: Option<String>,
    focus: Option<String>,
    moods: Option<String>,
    variety: Option<String>,
}

/// Validates the radio query string; the error text is safe to show the user.
fn parse_radio_query(q: ArtistRadioQuery) -> Result<RadioOptions, &'static str> {
    let limit = parse_limit(q.limit.as_deref(), 100, 300).max(10) as usize;
    let focus = match q.focus.as_deref().map(str::trim) {
        None | Some("") => Focus::Similar,
        Some(value) => Focus::parse(value).ok_or("focus must be 'similar' or 'mood'")?,
    };
    let mut moods: Vec<String> = Vec::new();
    if let Some(raw) = q.moods.as_deref() {
        for part in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let bucket = part.to_lowercase();
            if !MOOD_BUCKETS.contains(&bucket.as_str()) {
                return Err("moods contains an unknown mood");
            }
            if !moods.contains(&bucket) {
                moods.push(bucket);
            }
        }
    }
    let variety = match q.variety.as_deref().map(str::trim) {
        None | Some("") => DEFAULT_VARIETY,
        Some(value) => {
            let parsed: f64 = value
                .parse()
                .map_err(|_| "variety must be a number between 0 and 1")?;
            if !parsed.is_finite() || !(0.0..=1.0).contains(&parsed) {
                return Err("variety must be a number between 0 and 1");
            }
            parsed
        }
    };
    Ok(RadioOptions {
        limit,
        focus,
        moods,
        variety,
    })
}

/// How long a radio launch waits on a provider for similar artists before
/// falling back to stale/empty data (the queue is still built either way).
const RADIO_SIMILAR_NETWORK_BUDGET: Duration = Duration::from_secs(4);

async fn artist_radio_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Query(q): Query<ArtistRadioQuery>,
) -> impl IntoResponse {
    let options = match parse_radio_query(q) {
        Ok(options) => options,
        Err(message) => return bad_request(message),
    };
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let http_client = state
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .http_client
        .clone();
    let artist_id = coerce_entity_id(&id);

    let built = build_radio(
        &db,
        &http_client,
        &user.id,
        &artist_id,
        &options,
        RADIO_SIMILAR_NETWORK_BUDGET,
    )
    .await;
    let BuiltRadio { artist, tags, plan } = match built {
        Ok(Some(built)) => built,
        Ok(None) => return not_found("Artist not found"),
        Err(_) => return internal_error(),
    };

    // Enrich the tracks about to play in the background so the next launch is richer.
    let queued_ids: Vec<EntityId> = plan
        .tracks
        .iter()
        .map(|p| p.track.track.id.clone())
        .collect();
    spawn_lazy_tag_fetch(db, http_client, queued_ids);

    let body = ArtistRadioResponse {
        artist,
        tags,
        moods: plan.moods,
        mix: plan.mix,
        coverage: plan.coverage,
        degraded: plan.degraded,
        tracks: plan
            .tracks
            .into_iter()
            .map(|p| RadioTrackOut {
                track: p.track.track,
                radio_reason: p.reason,
            })
            .collect(),
    };
    (StatusCode::OK, Json(body)).into_response()
}

async fn artist_radio_options_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let artist_id = coerce_entity_id(&id);
    match tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        if get_artist_name(&conn, &artist_id)?.is_none() {
            return Ok::<_, rusqlite::Error>(None);
        }
        radio_options(&conn, &artist_id).map(Some)
    })
    .await
    {
        Ok(Ok(Some(options))) => (StatusCode::OK, Json(options)).into_response(),
        Ok(Ok(None)) => not_found("Artist not found"),
        _ => internal_error(),
    }
}

async fn radio_metadata_status_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    match tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        radio_metadata_status(&conn)
    })
    .await
    {
        Ok(Ok(status)) => (StatusCode::OK, Json(status)).into_response(),
        _ => internal_error(),
    }
}

async fn resolve_artist_release_types_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let artist_id = coerce_entity_id(&id);

    match tokio::task::spawn_blocking(move || {
        let conn = db.lock().expect("db");
        if get_artist_name(&conn, &artist_id)?.is_none() {
            return Ok::<_, rusqlite::Error>(None);
        }
        let updated = normalize_artist_release_types(&conn, &artist_id)?;
        Ok(Some(updated))
    })
    .await
    {
        Ok(Ok(Some(updated))) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true, "updated": updated })),
        )
            .into_response(),
        Ok(Ok(None)) => not_found("Artist not found"),
        _ => internal_error(),
    }
}

async fn list_albums_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Query(q): Query<AlbumBrowseQuery>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let genres = parse_genres(q.genres.as_deref());
    let library_ids = parse_library_ids(q.library_ids.as_deref(), q.library_id.as_deref());
    let by_album_artist = q.group_by.as_deref() == Some("album_artist");
    let sonic_fingerprint_only = q
        .sonic_fingerprint_only
        .as_deref()
        .map(|s| s == "true" || s == "1")
        .unwrap_or(false);
    let after_album_rowid = q
        .after_album_rowid
        .map(|value| value.min(i64::MAX as u64) as i64);
    let through_album_rowid = q
        .through_album_rowid
        .map(|value| value.min(i64::MAX as u64) as i64);
    let user_id = user.id;
    let requested_at = std::time::Instant::now();
    let result = tokio::task::spawn_blocking(move || {
        let lock_wait_start = std::time::Instant::now();
        let conn = db.lock().expect("db");
        let mutex_wait = lock_wait_start.elapsed();
        let query_start = std::time::Instant::now();
        let rows = list_albums(
            &conn,
            ListAlbumsParams {
                user_id: &user_id,
                library_ids: &library_ids,
                genres: &genres,
                by_album_artist,
                sonic_fingerprint_only,
                after_album_rowid,
                through_album_rowid,
            },
        );
        (rows, mutex_wait, query_start.elapsed())
    })
    .await;
    match result {
        Ok((Ok(rows), mutex_wait, sql_time)) => {
            let serialize_start = std::time::Instant::now();
            let body = match serde_json::to_vec(&rows) {
                Ok(b) => b,
                Err(_) => return internal_error(),
            };
            tracing::debug!(
                route = "list_albums",
                row_count = rows.len(),
                mutex_wait_ms = mutex_wait.as_secs_f64() * 1000.0,
                sql_ms = sql_time.as_secs_f64() * 1000.0,
                serialize_ms = serialize_start.elapsed().as_secs_f64() * 1000.0,
                total_ms = requested_at.elapsed().as_secs_f64() * 1000.0,
                "album route timing"
            );
            (
                StatusCode::OK,
                [(axum::http::header::CONTENT_TYPE, "application/json")],
                body,
            )
                .into_response()
        }
        _ => internal_error(),
    }
}

async fn album_change_cursor_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    match tokio::task::spawn_blocking(move || album_change_cursor(&db.lock().expect("db"))).await {
        Ok(Ok(cursor)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "cursor": cursor })),
        )
            .into_response(),
        _ => internal_error(),
    }
}

async fn albums_latest_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Extension(cache): Extension<HomeQueryCache>,
    Query(q): Query<LimitQuery>,
) -> impl IntoResponse {
    let limit = parse_limit(q.limit.as_deref(), 60, 200);
    let user_id = user.id;
    let key = format!("{user_id}:latest:{limit}");
    cached_home_query(state, cache, key, move |conn| {
        list_albums_latest(conn, &user_id, limit)
    })
    .await
}

async fn albums_by_group_tracks_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Query(q): Query<AlbumByGroupQuery>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let title = match q.title.as_deref() {
        None | Some("") => return bad_request("title required"),
        Some(t) if t.len() > 500 => return bad_request("title must be 500 characters or fewer"),
        Some(t) => t.to_owned(),
    };
    let album_artist = q.album_artist.as_deref().unwrap_or("").to_owned();
    let library_ids = parse_library_ids(q.library_ids.as_deref(), q.library_id.as_deref());
    let edition_of = q
        .album_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .map(coerce_entity_id);
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        list_albums_by_group_tracks(
            &db.lock().expect("db"),
            &user_id,
            &title,
            &album_artist,
            &library_ids,
            edition_of.as_ref(),
        )
    })
    .await
    {
        Ok(Ok(rows)) => (StatusCode::OK, Json(rows)).into_response(),
        _ => internal_error(),
    }
}

async fn get_album_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let album_id = coerce_entity_id(&id);
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        get_album(&db.lock().expect("db"), &user_id, &album_id)
    })
    .await
    {
        Ok(Ok(Some(album))) => (StatusCode::OK, Json(album)).into_response(),
        Ok(Ok(None)) => not_found("Album not found"),
        _ => internal_error(),
    }
}

/// Every album that shares its edition group with another, for grouping album cards (plan D2, E6).
async fn album_versions_index_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        boogiebox_db::editions::versions_index(&db.lock().expect("db"), &user_id)
    })
    .await
    {
        Ok(Ok(rows)) => (StatusCode::OK, Json(rows)).into_response(),
        _ => internal_error(),
    }
}

/// An album's edition label, original year, the user's pin, and every version of it.
async fn album_versions_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let album_id = coerce_entity_id(&id);
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        boogiebox_db::editions::album_versions(&db.lock().expect("db"), &user_id, &album_id)
    })
    .await
    {
        Ok(Ok(Some(versions))) => (StatusCode::OK, Json(versions)).into_response(),
        Ok(Ok(None)) => not_found("Album not found"),
        _ => internal_error(),
    }
}

async fn set_album_version_pin(
    state: SharedState,
    user_id: String,
    id: String,
    pinned: bool,
) -> axum::response::Response {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let album_id = coerce_entity_id(&id);
    match tokio::task::spawn_blocking(move || {
        boogiebox_db::editions::set_version_pin(
            &db.lock().expect("db"),
            &user_id,
            &album_id,
            pinned,
        )
    })
    .await
    {
        Ok(Ok(Some(()))) => (
            StatusCode::OK,
            Json(serde_json::json!({ "pinned": pinned })),
        )
            .into_response(),
        Ok(Ok(None)) => not_found("Album not found"),
        _ => internal_error(),
    }
}

/// "Show this version first": the album is the card its edition group shows for this user (E6).
async fn pin_album_version_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> axum::response::Response {
    set_album_version_pin(state, user.id, id, true).await
}

/// "Stop showing this version first".
async fn unpin_album_version_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> axum::response::Response {
    set_album_version_pin(state, user.id, id, false).await
}

async fn album_tracks_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let album_id = coerce_entity_id(&id);
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        list_album_tracks(&db.lock().expect("db"), &user_id, &album_id)
    })
    .await
    {
        Ok(Ok(rows)) => (StatusCode::OK, Json(rows)).into_response(),
        _ => internal_error(),
    }
}

// -- Tracks --------------------------------------------------------------------

async fn recently_played_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Extension(cache): Extension<HomeQueryCache>,
    Query(q): Query<LimitQuery>,
) -> impl IntoResponse {
    let limit = parse_limit(q.limit.as_deref(), 500, 500);
    let user_id = user.id;
    let key = format!("{user_id}:recent:{limit}");
    cached_home_query(state, cache, key, move |conn| {
        list_recently_played(conn, limit)
    })
    .await
}

async fn top_played_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Extension(cache): Extension<HomeQueryCache>,
    Query(q): Query<LimitQuery>,
) -> impl IntoResponse {
    let limit = parse_limit(q.limit.as_deref(), 10, 500);
    let user_id = user.id;
    let key = format!("{user_id}:top-played:{limit}");
    cached_home_query(state, cache, key, move |conn| list_top_played(conn, limit)).await
}

async fn get_track_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let track_id = coerce_entity_id(&id);
    let user_id = user.id;
    match tokio::task::spawn_blocking(move || {
        get_track(&db.lock().expect("db"), &user_id, &track_id)
    })
    .await
    {
        Ok(Ok(Some(track))) => (StatusCode::OK, Json(track)).into_response(),
        Ok(Ok(None)) => not_found("Not found"),
        _ => internal_error(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackMetadataPayload {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    genre: Option<String>,
    composer: Option<String>,
    comment: Option<String>,
    track_number: Option<serde_json::Value>,
    disc_number: Option<serde_json::Value>,
    year: Option<serde_json::Value>,
}

fn parse_metadata_int(value: Option<serde_json::Value>) -> Option<i64> {
    match value {
        Some(serde_json::Value::Number(number)) => number.as_i64(),
        Some(serde_json::Value::String(raw)) => raw.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// `PUT /api/tracks/{id}/metadata` — edits a track's tag metadata (title, artist,
/// album, genre, composer, comment, track/disc number, year) from the Track Info
/// popup. Database-only: never touches the source file's own tags. Renaming
/// artist/album resolves-or-creates the target row the same way the scanner
/// does (see `update_track_metadata`).
async fn track_metadata_handler(
    State(state): State<SharedState>,
    user: AuthenticatedUser,
    Path(id): Path<String>,
    Json(payload): Json<TrackMetadataPayload>,
) -> impl IntoResponse {
    if !can_edit_metadata(&user) {
        return forbidden("Forbidden");
    }
    if let Some(title) = &payload.title {
        if title.trim().is_empty() {
            return bad_request("Title is required");
        }
    }
    let db = match get_db(&state) {
        Some(db) => db,
        None => return setup_required(),
    };
    let track_id = coerce_entity_id(&id);
    let update = TrackMetadataUpdate {
        title: payload.title,
        artist: payload.artist,
        album: payload.album,
        genre: payload.genre,
        composer: payload.composer,
        comment: payload.comment,
        track_number: parse_metadata_int(payload.track_number),
        disc_number: parse_metadata_int(payload.disc_number),
        year: parse_metadata_int(payload.year),
    };
    match tokio::task::spawn_blocking(move || {
        update_track_metadata(&db.lock().expect("db"), &track_id, update)
    })
    .await
    {
        Ok(Ok(Some(result))) => (StatusCode::OK, Json(result)).into_response(),
        Ok(Ok(None)) => not_found("Track not found"),
        _ => internal_error(),
    }
}

async fn track_sonic_fingerprint_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };
    let track_id = coerce_entity_id(&id);
    match tokio::task::spawn_blocking(move || {
        get_track_sonic_fingerprint(&db.lock().expect("db"), &track_id)
    })
    .await
    {
        Ok(Ok(Some(fp))) => (StatusCode::OK, Json(fp)).into_response(),
        Ok(Ok(None)) => not_found("not_analyzed"),
        _ => internal_error(),
    }
}

// -- Library radio -------------------------------------------------------------

async fn library_radio_handler(
    State(state): State<SharedState>,
    _user: AuthenticatedUser,
    Query(q): Query<LibraryRadioQuery>,
) -> impl IntoResponse {
    let db = match get_db(&state) {
        Some(d) => d,
        None => return setup_required(),
    };

    let genres = parse_genres(q.genres.as_deref());
    let library_id = q
        .library_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(coerce_entity_id);
    if genres.is_empty() && library_id.is_none() {
        return bad_request("A library or at least one genre is required");
    }

    let limit = parse_limit(q.limit.as_deref(), 200, 500);
    let candidate_limit = (limit * 4).max(80);

    match tokio::task::spawn_blocking(move || {
        let candidates = list_auto_dj_candidates(
            &db.lock().expect("db"),
            &genres,
            library_id.as_ref(),
            candidate_limit,
        )?;
        Ok::<_, rusqlite::Error>(interleave_by_artist(candidates, limit as usize))
    })
    .await
    {
        Ok(Ok(tracks)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "tracks": tracks })),
        )
            .into_response(),
        _ => internal_error(),
    }
}

#[cfg(test)]
mod similar_artist_route_tests {
    use super::*;
    use crate::{providers::RelatedArtistCandidate, AppState};
    use axum::{
        body::{to_bytes, Body},
        http::Request,
    };
    use boogiebox_db::{artwork::save_lastfm_cache, initialize_schema};
    use rusqlite::Connection;
    use serde_json::Value;
    use std::sync::{Arc, Mutex, RwLock};
    use tower::ServiceExt;

    fn candidate(external_id: &str, name: &str, rank: usize) -> RelatedArtistCandidate {
        RelatedArtistCandidate {
            external_id: Some(external_id.to_owned()),
            name: name.to_owned(),
            url: None,
            image_url: None,
            match_score: Some(0.9),
            rank,
        }
    }

    fn test_app() -> axum::Router {
        let conn = Connection::open_in_memory().expect("memory db");
        initialize_schema(&conn).expect("schema");
        conn.execute_batch(
            "INSERT INTO users(id, username) VALUES('user-1', 'user');
             INSERT INTO sessions(token, user_id, expires_at)
               VALUES('session-1', 'user-1', datetime('now', '+1 day'));
             INSERT INTO artists(id, name, lastfm_mbid, deezer_artist_id) VALUES
               ('source', 'Source', 'source-mbid', 'source-deezer'),
               ('related', 'Related', 'related-mbid', 'related-deezer'),
               ('unowned', 'Unowned', 'unowned-mbid', 'unowned-deezer');
             INSERT INTO albums(id, title, album_artist, artist_id) VALUES
               ('source-album', 'Source Album', 'Source', 'source'),
               ('related-album', 'Related Album', 'Related', 'related');",
        )
        .expect("fixtures");
        let listenbrainz = serde_json::to_string(&vec![
            candidate("related-mbid", "Related", 1),
            candidate("unowned-mbid", "Unowned", 2),
        ])
        .expect("listenbrainz cache");
        let deezer = serde_json::to_string(&vec![candidate("related-deezer", "Related", 1)])
            .expect("deezer cache");
        save_lastfm_cache(
            &conn,
            "artist-similar:listenbrainz:source",
            &listenbrainz,
            7,
        );
        save_lastfm_cache(&conn, "artist-similar:deezer:source", &deezer, 7);

        let shared = Arc::new(RwLock::new(AppState {
            setup_required: false,
            db: Some(Arc::new(Mutex::new(conn))),
            ..AppState::default()
        }));
        music_router(shared)
    }

    #[tokio::test]
    async fn similar_artists_route_requires_authentication() {
        let response = test_app()
            .oneshot(
                Request::builder()
                    .uri("/api/artists/source/similar")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn album_change_cursor_route_returns_authenticated_snapshot() {
        let response = test_app()
            .oneshot(
                Request::builder()
                    .uri("/api/albums/change-cursor")
                    .header("cookie", "bb_session=session-1")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let json: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(json["cursor"], 2);
    }

    #[tokio::test]
    async fn similar_artists_route_returns_only_owned_cached_matches() {
        let response = test_app()
            .oneshot(
                Request::builder()
                    .uri("/api/artists/source/similar?limit=1")
                    .header("cookie", "bb_session=session-1")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let json: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(json["sourceArtistId"], "source");
        assert_eq!(json["artists"].as_array().expect("artists").len(), 1);
        assert_eq!(json["artists"][0]["id"], "related");
        assert_eq!(
            json["artists"][0]["providers"],
            serde_json::json!(["deezer", "listenbrainz"])
        );
    }
}

#[cfg(test)]
mod browse_route_tests {
    use crate::test_support::{json_body, new_test_app_with_pool, seed_user_session, send};
    use crate::DbPool;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use rusqlite::params;
    use uuid::Uuid;

    /// Seeds one library/artist/album/track with a genre tag, returning their ids.
    fn seed_music(pool: &DbPool) -> (String, String, String) {
        let conn = pool.lock().unwrap();
        let library_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO libraries(id, path, name) VALUES (?, '/music', 'Lib')",
            params![library_id],
        )
        .unwrap();
        let artist_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO artists(id, name) VALUES (?, 'Artist')",
            params![artist_id],
        )
        .unwrap();
        let album_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO albums(id, title, artist_id, album_artist, genre) VALUES (?, 'Album', ?, 'Artist', 'Rock')",
            params![album_id, artist_id],
        )
        .unwrap();
        let track_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, genre, album_artist) \
             VALUES (?, ?, ?, ?, 'Track', ?, 'Rock', 'Artist')",
            params![
                track_id,
                library_id,
                artist_id,
                album_id,
                format!("/music/{track_id}.mp3")
            ],
        )
        .unwrap();
        (artist_id, album_id, track_id)
    }

    #[tokio::test]
    async fn home_cover_route_is_authenticated_bounded_and_refreshed_after_changes() {
        let (app, pool) = new_test_app_with_pool("home-cover-cache");
        let cookie = seed_user_session(&pool, "home-user");
        let (_, album_id, track_id) = seed_music(&pool);
        let request = |uri: &str, auth: bool| {
            let req = Request::builder().uri(uri);
            let req = if auth {
                req.header("cookie", &cookie)
            } else {
                req
            };
            req.body(Body::empty()).unwrap()
        };
        assert_eq!(
            send(
                app.clone(),
                request("/api/home/genre-covers?genre=Rock", false)
            )
            .await
            .0,
            StatusCode::UNAUTHORIZED
        );
        for uri in [
            "/api/home/genre-covers",
            "/api/home/genre-covers?genre=%20",
            &format!("/api/home/genre-covers?genre={}", "x".repeat(513)),
        ] {
            assert_eq!(
                send(app.clone(), request(uri, true)).await.0,
                StatusCode::BAD_REQUEST
            );
        }
        for _ in 0..2 {
            let (status, body) = send(
                app.clone(),
                request("/api/home/genre-covers?genre=Rock", true),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(json_body(&body), serde_json::json!([album_id]));
        }
        pool.lock()
            .unwrap()
            .execute("UPDATE tracks SET genre='Jazz' WHERE id=?", [&track_id])
            .unwrap();
        let (_, body) = send(
            app.clone(),
            request("/api/home/genre-covers?genre=Rock", true),
        )
        .await;
        assert_eq!(json_body(&body), serde_json::json!([]));
        let (_, body) = send(app, request("/api/home/genre-covers?genre=Jazz", true)).await;
        assert_eq!(json_body(&body), serde_json::json!([album_id]));
    }

    #[tokio::test]
    async fn search_and_browse_routes_require_authentication() {
        let (app, _pool) = new_test_app_with_pool("music-auth");
        for path in ["/api/search", "/api/genres", "/api/artists", "/api/albums"] {
            let (status, _) = send(
                app.clone(),
                Request::builder().uri(path).body(Body::empty()).unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
        }
    }

    #[tokio::test]
    async fn browse_and_lookup_routes_cover_the_seeded_music() {
        let (app, pool) = new_test_app_with_pool("music-browse");
        let cookie = seed_user_session(&pool, "u1");
        let (artist_id, album_id, track_id) = seed_music(&pool);

        let get = |path: String, app: axum::Router, cookie: String| async move {
            send(
                app,
                Request::builder()
                    .uri(path)
                    .header("cookie", cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
        };

        let (search_status, search_body) =
            get("/api/search?q=Track".into(), app.clone(), cookie.clone()).await;
        assert_eq!(search_status, StatusCode::OK);
        assert!(search_body.len() > 2);

        let (genres_status, _) = get("/api/genres".into(), app.clone(), cookie.clone()).await;
        assert_eq!(genres_status, StatusCode::OK);

        let (home_genres_status, _) =
            get("/api/home/genres".into(), app.clone(), cookie.clone()).await;
        assert_eq!(home_genres_status, StatusCode::OK);

        let (home_top_status, _) =
            get("/api/home/top-rated".into(), app.clone(), cookie.clone()).await;
        assert_eq!(home_top_status, StatusCode::OK);

        let (artists_status, artists_body) =
            get("/api/artists".into(), app.clone(), cookie.clone()).await;
        assert_eq!(artists_status, StatusCode::OK);
        assert_eq!(json_body(&artists_body).as_array().unwrap().len(), 1);

        let (most_played_status, _) = get(
            "/api/artists/most-played".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(most_played_status, StatusCode::OK);

        let (artist_status, artist_body) = get(
            format!("/api/artists/{artist_id}"),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(artist_status, StatusCode::OK);
        assert_eq!(json_body(&artist_body)["name"], "Artist");

        let (artist_missing_status, _) = get(
            "/api/artists/does-not-exist".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(artist_missing_status, StatusCode::NOT_FOUND);

        let (artist_albums_status, artist_albums_body) = get(
            format!("/api/artists/{artist_id}/albums"),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(artist_albums_status, StatusCode::OK);
        assert_eq!(json_body(&artist_albums_body).as_array().unwrap().len(), 1);

        let (appears_on_status, _) = get(
            format!("/api/artists/{artist_id}/appears-on"),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(appears_on_status, StatusCode::OK);

        let (appears_on_missing_status, _) = get(
            "/api/artists/does-not-exist/appears-on".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(appears_on_missing_status, StatusCode::NOT_FOUND);

        // No tags yet -> radio degrades to the artist's own tracks instead of failing.
        let (radio_status, radio_body) = get(
            format!("/api/artists/{artist_id}/radio"),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(radio_status, StatusCode::OK);
        assert!(json_body(&radio_body)["degraded"].is_string());

        let (release_types_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!("/api/artists/{artist_id}/release-types/resolve"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(release_types_status, StatusCode::OK);

        let (albums_status, albums_body) =
            get("/api/albums".into(), app.clone(), cookie.clone()).await;
        assert_eq!(albums_status, StatusCode::OK);
        assert_eq!(json_body(&albums_body).as_array().unwrap().len(), 1);

        let (albums_latest_status, _) =
            get("/api/albums/latest".into(), app.clone(), cookie.clone()).await;
        assert_eq!(albums_latest_status, StatusCode::OK);

        let (cursor_status, _) = get(
            "/api/albums/change-cursor".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(cursor_status, StatusCode::OK);

        let (by_group_status, by_group_body) = get(
            "/api/albums/by-group/tracks?title=Album&album_artist=Artist".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(by_group_status, StatusCode::OK);
        assert_eq!(json_body(&by_group_body).as_array().unwrap().len(), 1);

        let (by_group_missing_title_status, _) = get(
            "/api/albums/by-group/tracks".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(by_group_missing_title_status, StatusCode::BAD_REQUEST);

        let (album_status, album_body) = get(
            format!("/api/albums/{album_id}"),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(album_status, StatusCode::OK);
        assert_eq!(json_body(&album_body)["title"], "Album");

        let (album_missing_status, _) = get(
            "/api/albums/does-not-exist".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(album_missing_status, StatusCode::NOT_FOUND);

        let (album_tracks_status, album_tracks_body) = get(
            format!("/api/albums/{album_id}/tracks"),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(album_tracks_status, StatusCode::OK);
        assert_eq!(json_body(&album_tracks_body).as_array().unwrap().len(), 1);

        // Versions (plan D2): an album without an edition group has no other versions and can't be pinned.
        let (versions_status, versions_body) = get(
            format!("/api/albums/{album_id}/versions"),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(versions_status, StatusCode::OK);
        assert_eq!(json_body(&versions_body)["pinned"], false);
        let (index_status, index_body) =
            get("/api/album-versions".into(), app.clone(), cookie.clone()).await;
        assert_eq!(index_status, StatusCode::OK);
        assert!(json_body(&index_body).as_array().unwrap().is_empty());
        let (unknown_status, _) = get(
            "/api/albums/nope/versions".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(unknown_status, StatusCode::NOT_FOUND);
        let (pin_status, _) = send(
            app.clone(),
            Request::builder()
                .method("PUT")
                .uri(format!("/api/albums/{album_id}/version-pin"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(pin_status, StatusCode::NOT_FOUND);

        let (recently_played_status, _) = get(
            "/api/tracks/recently-played".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(recently_played_status, StatusCode::OK);

        let (top_played_status, _) =
            get("/api/tracks/top-played".into(), app.clone(), cookie.clone()).await;
        assert_eq!(top_played_status, StatusCode::OK);

        let (track_status, track_body) = get(
            format!("/api/tracks/{track_id}"),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(track_status, StatusCode::OK);
        assert_eq!(json_body(&track_body)["title"], "Track");

        let (track_missing_status, _) = get(
            "/api/tracks/does-not-exist".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(track_missing_status, StatusCode::NOT_FOUND);

        // Not analyzed yet -> 404, not 500.
        let (fingerprint_status, _) = get(
            format!("/api/tracks/{track_id}/sonic-fingerprint"),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(fingerprint_status, StatusCode::NOT_FOUND);

        let (radio_missing_scope_status, _) = get(
            "/api/library-radio/tracks".into(),
            app.clone(),
            cookie.clone(),
        )
        .await;
        assert_eq!(radio_missing_scope_status, StatusCode::BAD_REQUEST);

        // The pre-0.9.57 path still answers for one release.
        for path in ["/api/library-radio/tracks", "/api/auto-dj/tracks"] {
            let (radio_status, radio_body) =
                get(format!("{path}?genres=Rock"), app.clone(), cookie.clone()).await;
            assert_eq!(radio_status, StatusCode::OK, "{path}");
            assert_eq!(
                json_body(&radio_body)["tracks"].as_array().unwrap().len(),
                1
            );
        }

        // Track metadata edit requires the edit-metadata permission.
        let (metadata_forbidden_status, _) = send(
            app.clone(),
            Request::builder()
                .method("PUT")
                .uri(format!("/api/tracks/{track_id}/metadata"))
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(r#"{"title":"New Title"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(metadata_forbidden_status, StatusCode::FORBIDDEN);

        pool.lock()
            .unwrap()
            .execute("UPDATE users SET can_edit_metadata = 1 WHERE id = 'u1'", [])
            .unwrap();

        let (metadata_status, metadata_body) = send(
            app.clone(),
            Request::builder()
                .method("PUT")
                .uri(format!("/api/tracks/{track_id}/metadata"))
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(r#"{"title":"New Title"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(metadata_status, StatusCode::OK);
        assert_eq!(json_body(&metadata_body)["ok"], true);

        let updated_title: String = pool
            .lock()
            .unwrap()
            .query_row(
                "SELECT title FROM tracks WHERE id = ?",
                params![track_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(updated_title, "New Title");

        let (metadata_bad_title_status, _) = send(
            app,
            Request::builder()
                .method("PUT")
                .uri(format!("/api/tracks/{track_id}/metadata"))
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"title":"  "}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(metadata_bad_title_status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn list_artists_validates_query_params() {
        let (app, pool) = new_test_app_with_pool("music-artists-validate");
        let cookie = seed_user_session(&pool, "u1");

        for (query, label) in [
            ("limit=0", "limit out of range"),
            ("offset=-1", "negative offset"),
            ("order=sideways", "bad order"),
            ("view=huge", "bad view"),
            ("starts_with=AB", "multi-char starts_with"),
        ] {
            let (status, _) = send(
                app.clone(),
                Request::builder()
                    .uri(format!("/api/artists?{query}"))
                    .header("cookie", cookie.clone())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        }
    }

    // -- Artist consolidation (merge/unmerge) routes -----------------------
    // See wip/artist-consolidation-implementation-plan.md.

    /// Seeds a library (so a merge has somewhere to scope its post-merge
    /// enrichment job to — see §6.5) plus two duplicate artist rows.
    fn seed_duplicate_artists(pool: &DbPool) -> (String, String) {
        let conn = pool.lock().unwrap();
        conn.execute(
            "INSERT INTO libraries(id, path, name) VALUES ('lib-merge-test', '/music-merge', 'Music')",
            [],
        )
        .unwrap();
        let a1 = Uuid::now_v7().to_string();
        let a2 = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO artists(id, name) VALUES (?, 'Madonna')",
            params![a1],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO artists(id, name) VALUES (?, 'Madonna Ciccone')",
            params![a2],
        )
        .unwrap();
        (a1, a2)
    }

    #[tokio::test]
    async fn merge_artists_route_requires_edit_metadata_permission() {
        let (app, pool) = new_test_app_with_pool("music-merge-forbidden");
        let cookie = seed_user_session(&pool, "u1");
        let (a1, a2) = seed_duplicate_artists(&pool);

        let (status, _) = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/artists/merge")
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(format!(
                    r#"{{"artist_ids":["{a1}","{a2}"],"master_name":"Madonna","master_artist_id":"{a1}"}}"#
                )))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn merge_artists_route_merges_and_powers_merge_info_and_unmerge() {
        let (app, pool) = new_test_app_with_pool("music-merge-happy");
        let cookie = seed_user_session(&pool, "u1");
        let (a1, a2) = seed_duplicate_artists(&pool);
        pool.lock()
            .unwrap()
            .execute("UPDATE users SET can_edit_metadata = 1 WHERE id = 'u1'", [])
            .unwrap();

        let (merge_status, merge_body) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/artists/merge")
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(format!(
                    r#"{{"artist_ids":["{a1}","{a2}"],"master_name":"Madonna","master_artist_id":"{a1}"}}"#
                )))
                .unwrap(),
        )
        .await;
        assert_eq!(merge_status, StatusCode::OK);
        let merged = json_body(&merge_body);
        assert_eq!(merged["name"], "Madonna");
        assert_eq!(merged["album_count"], 0);

        let (info_status, info_body) = send(
            app.clone(),
            Request::builder()
                .uri(format!("/api/artists/{a1}/merge-info"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(info_status, StatusCode::OK);
        let info = json_body(&info_body);
        assert_eq!(info["merged"], true);
        assert_eq!(info["members"].as_array().unwrap().len(), 1);
        let member_id = info["members"][0]["id"].as_str().unwrap().to_string();

        // Fewer than 2 artist_ids is rejected with 400.
        let (bad_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/artists/merge")
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(format!(
                    r#"{{"artist_ids":["{a1}"],"master_name":"Madonna","master_artist_id":"{a1}"}}"#
                )))
                .unwrap(),
        )
        .await;
        assert_eq!(bad_status, StatusCode::BAD_REQUEST);

        // Unmerge without permission is rejected.
        pool.lock()
            .unwrap()
            .execute("UPDATE users SET can_edit_metadata = 0 WHERE id = 'u1'", [])
            .unwrap();
        let (unmerge_forbidden_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!("/api/artists/{a1}/unmerge"))
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"member_ids":["{member_id}"]}}"#)))
                .unwrap(),
        )
        .await;
        assert_eq!(unmerge_forbidden_status, StatusCode::FORBIDDEN);

        pool.lock()
            .unwrap()
            .execute("UPDATE users SET can_edit_metadata = 1 WHERE id = 'u1'", [])
            .unwrap();
        let (unmerge_status, unmerge_body) = send(
            app,
            Request::builder()
                .method("POST")
                .uri(format!("/api/artists/{a1}/unmerge"))
                .header("cookie", cookie)
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"member_ids":["{member_id}"]}}"#)))
                .unwrap(),
        )
        .await;
        assert_eq!(unmerge_status, StatusCode::OK);
        let unmerged = json_body(&unmerge_body);
        assert_eq!(unmerged["new_artist_ids"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn lock_artist_identity_route_requires_permission_and_pending_state() {
        let (app, pool) = new_test_app_with_pool("music-lock-identity");
        let cookie = seed_user_session(&pool, "u1");
        let (a1, a2) = seed_duplicate_artists(&pool);

        let (forbidden_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!("/api/artists/{a1}/lock-identity"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(forbidden_status, StatusCode::FORBIDDEN);

        pool.lock()
            .unwrap()
            .execute("UPDATE users SET can_edit_metadata = 1 WHERE id = 'u1'", [])
            .unwrap();

        // Not (yet) a merge master waiting on a match — nothing pending.
        let (not_pending_status, _) = send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri(format!("/api/artists/{a1}/lock-identity"))
                .header("cookie", cookie.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(not_pending_status, StatusCode::BAD_REQUEST);

        send(
            app.clone(),
            Request::builder()
                .method("POST")
                .uri("/api/artists/merge")
                .header("cookie", cookie.clone())
                .header("content-type", "application/json")
                .body(Body::from(format!(
                    r#"{{"artist_ids":["{a1}","{a2}"],"master_name":"Madonna","master_artist_id":"{a1}"}}"#
                )))
                .unwrap(),
        )
        .await;

        let (locked_status, locked_body) = send(
            app,
            Request::builder()
                .method("POST")
                .uri(format!("/api/artists/{a1}/lock-identity"))
                .header("cookie", cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(locked_status, StatusCode::OK);
        assert_eq!(json_body(&locked_body)["metadata_locked"].as_i64(), Some(1));
    }
}

#[cfg(test)]
mod sounds_like_route_tests {
    use super::*;
    use crate::{sound_profiles::test_profile, AppState};
    use axum::{
        body::{to_bytes, Body},
        http::Request,
    };
    use boogiebox_db::initialize_schema;
    use rusqlite::Connection;
    use serde_json::Value;
    use std::sync::{Arc, Mutex, RwLock};
    use tower::ServiceExt;

    /// Tilts (half-precision bits) along the second axis: a larger one is further from the seed.
    const TILT: [(&str, u16); 8] = [
        ("s2", 0x2E66),   // 0.1: the seed's own album
        ("dup", 0x3266),  // 0.2: the seed's song on a compilation
        ("b1", 0x34CD),   // 0.3
        ("b2", 0x3800),   // 0.5
        ("b3", 0x399A),   // 0.7: a third track by B
        ("c1", 0x3C00),   // 1.0: another library
        ("z1", 0x4000),   // 2.0
        ("seed", 0x0000), // the seed itself
    ];

    fn app() -> axum::Router {
        let conn = Connection::open_in_memory().expect("memory db");
        initialize_schema(&conn).expect("schema");
        conn.execute_batch(
            "INSERT INTO users(id, username) VALUES('user-1', 'user');
             INSERT INTO sessions(token, user_id, expires_at)
               VALUES('session-1', 'user-1', datetime('now', '+1 day'));
             INSERT INTO libraries(id, path, name) VALUES('lib', '/m', 'Music'), ('lib2', '/n', 'More');
             INSERT INTO artists(id, name) VALUES ('a', 'Ay'), ('b', 'Bee'), ('c', 'Cee'), ('z', 'Zed');
             INSERT INTO albums(id, title, album_artist, artist_id) VALUES
               ('a-album', 'A', 'Ay', 'a'), ('comp', 'Comp', 'Various', NULL), ('b-album', 'B', 'Bee', 'b'),
               ('c-album', 'C', 'Cee', 'c'), ('z-album', 'Z', 'Zed', 'z');",
        )
        .expect("fixtures");
        for (id, library, artist, album, title, copy_of) in [
            (
                "seed",
                "lib",
                "a",
                "a-album",
                "Seed Song (Original Mix)",
                None,
            ),
            ("s2", "lib", "a", "a-album", "Second", None),
            ("dup", "lib", "a", "comp", "Seed Song (Extended Mix)", None),
            ("b1", "lib", "b", "b-album", "One", None),
            ("b2", "lib", "b", "b-album", "Two", None),
            ("b3", "lib", "b", "b-album", "Three", None),
            ("c1", "lib2", "c", "c-album", "Uno", None),
            ("z1", "lib", "z", "z-album", "Far", None),
            (
                "seed-copy",
                "lib",
                "a",
                "a-album",
                "Seed Song (Original Mix)",
                Some("seed"),
            ),
            ("bare", "lib", "z", "z-album", "No Profile", None),
        ] {
            conn.execute(
                "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, copy_of)
                 VALUES(?1, ?2, ?3, ?4, ?5, '/m/' || ?1 || '.flac', ?6)",
                rusqlite::params![id, library, artist, album, title, copy_of],
            )
            .expect("track");
        }
        let profiles: Vec<(String, Vec<u8>)> = TILT
            .iter()
            .map(|(id, tilt)| (id.to_string(), test_profile(*tilt)))
            .collect();
        boogiebox_db::sound_profiles::record_profiles(
            &conn,
            crate::sound_profiles::MODEL_ID,
            crate::sound_profiles::MODEL_VERSION,
            &profiles,
        )
        .expect("profiles");
        music_router(Arc::new(RwLock::new(AppState {
            setup_required: false,
            db: Some(Arc::new(Mutex::new(conn))),
            ..AppState::default()
        })))
    }

    async fn get(app: &axum::Router, uri: &str) -> (StatusCode, Value) {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header("cookie", "bb_session=session-1")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    fn ids(list: &Value) -> Vec<&str> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn sounds_like_lists_the_nearest_tracks_with_the_picking_rules() {
        let _guard = crate::sound_profiles::LANE_TEST_LOCK.lock().await;
        crate::sound_profiles::reset_index();
        let app = app();
        let (status, body) = get(&app, "/api/tracks/seed/sounds-like").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["seed"]["id"], "seed");
        // Own album, the same song elsewhere and B's third track are left out; best match first.
        assert_eq!(ids(&body["tracks"]), ["b1", "b2", "c1", "z1"]);
        let first = body["tracks"][0]["similarity"].as_f64().unwrap();
        let last = body["tracks"][3]["similarity"].as_f64().unwrap();
        assert!(first > last && first < 1.0, "{first} {last}");
        assert_eq!(body["tracks"][0]["artist"], "Bee");

        // A copy uses its preferred track's profile; the library filter and the limit apply.
        let (_, copy) = get(
            &app,
            "/api/tracks/seed-copy/sounds-like?library_ids=lib&limit=2",
        )
        .await;
        assert_eq!(copy["seed"]["id"], "seed-copy");
        assert_eq!(ids(&copy["tracks"]), ["b1", "b2"]);
        let (_, other_lib) = get(&app, "/api/tracks/seed/sounds-like?library_ids=lib2").await;
        assert_eq!(ids(&other_lib["tracks"]), ["c1"]);

        assert_eq!(
            get(&app, "/api/tracks/bare/sounds-like").await,
            (
                StatusCode::CONFLICT,
                serde_json::json!({ "error": "no_profile" })
            )
        );
        assert_eq!(
            get(&app, "/api/tracks/nope/sounds-like").await.0,
            StatusCode::NOT_FOUND
        );
        crate::sound_profiles::reset_index();
    }

    #[tokio::test]
    async fn sound_radio_starts_with_the_seed_and_allows_three_per_artist() {
        let _guard = crate::sound_profiles::LANE_TEST_LOCK.lock().await;
        crate::sound_profiles::reset_index();
        let app = app();
        let (status, body) = get(&app, "/api/tracks/seed/sound-radio?limit=10").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let mut tracks = ids(&body["tracks"]);
        assert_eq!(tracks[0], "seed");
        tracks.sort_unstable();
        assert_eq!(tracks, ["b1", "b2", "b3", "c1", "seed", "z1"]);
        let (_, short) = get(&app, "/api/tracks/seed/sound-radio?limit=2").await;
        assert_eq!(short["tracks"].as_array().unwrap().len(), 3);
        assert_eq!(
            get(&app, "/api/tracks/bare/sound-radio").await.0,
            StatusCode::CONFLICT
        );
        crate::sound_profiles::reset_index();
    }

    #[tokio::test]
    async fn journey_runs_from_the_track_to_the_destination_with_the_picking_rules() {
        let _guard = crate::sound_profiles::LANE_TEST_LOCK.lock().await;
        crate::sound_profiles::reset_index();
        let app = app();
        let (status, body) = get(&app, "/api/tracks/seed/journey?to=z1&count=4").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let path = ids(&body["tracks"]);
        assert_eq!(path.len(), 4, "{path:?}");
        assert_eq!((path[0], path[3]), ("seed", "z1"));
        // The start's album, the same song elsewhere and copies stay out; never one artist twice in a row.
        for left_out in ["s2", "dup", "seed-copy", "bare"] {
            assert!(!path.contains(&left_out), "{path:?}");
        }
        assert_ne!(path[1].chars().next(), path[2].chars().next(), "{path:?}");
        assert_eq!(body["tracks"][0]["to_start"], 1.0);
        assert_eq!(body["tracks"][3]["to_end"], 1.0);
        assert_eq!(body["tracks"][0]["artist"], "Ay");

        // The library filter applies to the tracks between the ends.
        let (_, lib) = get(
            &app,
            "/api/tracks/seed/journey?to=z1&count=5&library_ids=lib",
        )
        .await;
        assert!(!ids(&lib["tracks"]).contains(&"c1"));

        let conflict = |error: &str| (StatusCode::CONFLICT, serde_json::json!({ "error": error }));
        assert_eq!(
            get(&app, "/api/tracks/seed/journey?to=seed").await,
            conflict("same_song")
        );
        assert_eq!(
            get(&app, "/api/tracks/seed/journey?to=seed-copy").await,
            conflict("same_song")
        );
        assert_eq!(
            get(&app, "/api/tracks/seed/journey?to=bare").await,
            conflict("no_profile_end")
        );
        assert_eq!(
            get(&app, "/api/tracks/bare/journey?to=seed").await,
            conflict("no_profile_start")
        );
        assert_eq!(
            get(&app, "/api/tracks/seed/journey?to=nope").await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get(&app, "/api/tracks/seed/journey").await.0,
            StatusCode::BAD_REQUEST
        );
        crate::sound_profiles::reset_index();
    }

    #[tokio::test]
    async fn similar_albums_lists_other_artists_albums() {
        let _guard = crate::sound_profiles::LANE_TEST_LOCK.lock().await;
        crate::sound_profiles::reset_index();
        let app = app();
        // "comp" is by Various; "z-album" has a profile for half of its tracks; "a-album" holds a copy.
        let (status, body) = get(&app, "/api/albums/a-album/sounds-like").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let mut listed = ids(&body["albums"]);
        listed.sort_unstable();
        assert_eq!(listed, ["b-album", "c-album", "z-album"]);
        assert_eq!(body["albums"][0]["id"], "b-album");
        assert_eq!(body["albums"][0]["album_artist"], "Bee");
        let score = body["albums"][0]["similarity"].as_f64().unwrap();
        assert!(score > 0.5 && score <= 1.0, "{score}");

        let (_, one) = get(&app, "/api/albums/a-album/sounds-like?limit=1").await;
        assert_eq!(ids(&one["albums"]), ["b-album"]);
        assert_eq!(
            get(&app, "/api/albums/nope/sounds-like").await.0,
            StatusCode::NOT_FOUND
        );
        crate::sound_profiles::reset_index();
    }

    #[tokio::test]
    async fn sounds_like_routes_require_authentication() {
        let app = app();
        for uri in [
            "/api/tracks/seed/sounds-like",
            "/api/tracks/seed/sound-radio",
            "/api/tracks/seed/journey?to=z1",
            "/api/albums/a-album/sounds-like",
        ] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{uri}");
        }
    }
}

#[cfg(test)]
mod artist_radio_route_tests {
    use super::*;
    use crate::{providers::RelatedArtistCandidate, AppState};
    use axum::{
        body::{to_bytes, Body},
        http::Request,
    };
    use boogiebox_db::{artwork::save_lastfm_cache, initialize_schema};
    use rusqlite::Connection;
    use serde_json::Value;
    use std::sync::{Arc, Mutex, RwLock};
    use tower::ServiceExt;

    /// Radio launches start a background MusicBrainz tag lookup (`spawn_lazy_tag_fetch`) that doesn't hold
    /// `ENV_LOCK`, so it can reach another test's mock server through the shared
    /// `BOOGIEBOX_MUSICBRAINZ_API_BASE`. Track-tag sync is off here; the keyless switch stays on because
    /// the ListenBrainz similar-artist cache needs it.
    fn app() -> axum::Router {
        app_with_track_tag_sync(Some("off"))
    }

    fn app_with_track_tag_sync(mode: Option<&str>) -> axum::Router {
        let conn = Connection::open_in_memory().expect("memory db");
        initialize_schema(&conn).expect("schema");
        if let Some(mode) = mode {
            conn.execute(
                "INSERT OR REPLACE INTO settings(key, value) VALUES ('radioTrackTagSync', ?1)",
                [mode],
            )
            .expect("track tag sync setting");
        }
        conn.execute_batch(
            "INSERT INTO users(id, username) VALUES('user-1', 'user');
             INSERT INTO sessions(token, user_id, expires_at)
               VALUES('session-1', 'user-1', datetime('now', '+1 day'));
             INSERT INTO libraries(id, path, name) VALUES('lib', '/m', 'Music');
             INSERT INTO artists(id, name, lastfm_mbid) VALUES
               ('seed', 'Seed', 'seed-mbid'), ('sim', 'Similar', 'sim-mbid'), ('other', 'Other', NULL);
             INSERT INTO albums(id, title, album_artist, artist_id) VALUES
               ('a-seed', 'S', 'Seed', 'seed'), ('a-sim', 'X', 'Similar', 'sim'), ('a-other', 'O', 'Other', 'other');
             INSERT INTO artist_styles(artist_id, style, kind, bucket, weight) VALUES
               ('seed', 'trip-hop', 'genre', NULL, 1.0),
               ('seed', 'melancholy', 'mood', 'melancholic', 0.8),
               ('other', 'trip-hop', 'genre', NULL, 0.9);",
        )
        .expect("fixtures");
        for (id, artist, album) in [
            ("s1", "seed", "a-seed"),
            ("s2", "seed", "a-seed"),
            ("x1", "sim", "a-sim"),
            ("o1", "other", "a-other"),
            ("o2", "other", "a-other"),
        ] {
            conn.execute(
                "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path)
                 VALUES(?1, 'lib', ?2, ?3, ?1, '/m/' || ?1 || '.mp3')",
                rusqlite::params![id, artist, album],
            )
            .expect("track");
        }
        let similar = serde_json::to_string(&vec![RelatedArtistCandidate {
            external_id: Some("sim-mbid".into()),
            name: "Similar".into(),
            url: None,
            image_url: None,
            match_score: Some(0.9),
            rank: 1,
        }])
        .unwrap();
        save_lastfm_cache(&conn, "artist-similar:deezer:seed", "[]", 7);
        save_lastfm_cache(&conn, "artist-similar:listenbrainz:seed", &similar, 7);
        music_router(Arc::new(RwLock::new(AppState {
            setup_required: false,
            db: Some(Arc::new(Mutex::new(conn))),
            ..AppState::default()
        })))
    }

    async fn get(app: &axum::Router, uri: &str, authed: bool) -> (StatusCode, Value) {
        let mut request = Request::builder().uri(uri);
        if authed {
            request = request.header("cookie", "bb_session=session-1");
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::empty()).expect("request"))
            .await
            .expect("response");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[tokio::test]
    async fn radio_routes_require_authentication() {
        let app = app();
        for uri in [
            "/api/artists/seed/radio",
            "/api/artists/seed/radio/options",
            "/api/radio/metadata/status",
        ] {
            assert_eq!(
                get(&app, uri, false).await.0,
                StatusCode::UNAUTHORIZED,
                "{uri}"
            );
        }
    }

    #[tokio::test]
    async fn radio_route_validates_query_and_unknown_artists() {
        let app = app();
        for query in [
            "focus=bogus",
            "moods=chill,nope",
            "variety=2",
            "variety=-0.1",
            "variety=abc",
            "variety=NaN",
        ] {
            let (status, body) = get(&app, &format!("/api/artists/seed/radio?{query}"), true).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
            assert!(body["error"].is_string());
        }
        assert_eq!(
            get(&app, "/api/artists/missing/radio", true).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            get(&app, "/api/artists/missing/radio/options", true)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn radio_route_returns_an_explained_queue_with_mix_and_moods() {
        let app = app();
        let (status, body) = get(&app, "/api/artists/seed/radio?limit=10", true).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["artist"], "Seed");
        assert_eq!(body["moods"], serde_json::json!(["melancholic"]));
        assert!(body["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t == "trip-hop"));
        assert_eq!(body["degraded"], Value::Null);
        assert_eq!(body["coverage"]["candidates"], 5);

        let tracks = body["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 5);
        assert_eq!(
            tracks[0]["radio_reason"]["kind"], "seed",
            "opens with the seed artist"
        );
        let kinds: Vec<&str> = tracks
            .iter()
            .map(|t| t["radio_reason"]["kind"].as_str().unwrap())
            .collect();
        assert!(kinds.contains(&"similar"));
        assert!(kinds.contains(&"style"));
        assert!(
            tracks[0]["title"].is_string(),
            "track fields stay flattened"
        );
        let mix = &body["mix"];
        let total = mix["seed"].as_f64().unwrap()
            + mix["similar"].as_f64().unwrap()
            + mix["mood"].as_f64().unwrap();
        assert!((total - 1.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn radio_route_accepts_focus_moods_and_variety_options() {
        let app = app();
        let (status, body) = get(
            &app,
            "/api/artists/seed/radio?focus=mood&moods=dreamy,chill&variety=0.9&limit=10",
            true,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["moods"], serde_json::json!(["dreamy", "chill"]));
        assert!(!body["tracks"].as_array().unwrap().is_empty());
        // An artist with no similar data or tags still gets a (degraded) queue.
        let (status, body) = get(&app, "/api/artists/other/radio", true).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!body["tracks"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn radio_options_and_status_routes_describe_the_metadata_state() {
        // Default settings; these routes start no background lookups.
        let app = app_with_track_tag_sync(None);
        let (status, body) = get(&app, "/api/artists/seed/radio/options", true).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["autoMoods"], serde_json::json!(["melancholic"]));
        assert_eq!(body["moods"].as_array().unwrap().len(), 8);
        assert_eq!(body["moods"][1]["bucket"], "melancholic");
        assert_eq!(body["moods"][1]["auto"], true);
        assert_eq!(body["libraryTagProgress"]["candidates"], 5);

        let (status, body) = get(&app, "/api/radio/metadata/status", true).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["mode"], "full");
        assert_eq!(body["keylessEnabled"], true);
        assert!(body.get("lastfmConfigured").is_none());
        assert_eq!(body["tracksTotal"], 5);
        assert_eq!(body["artistsTagged"], 2);
    }

    #[tokio::test]
    async fn radio_routes_report_setup_required_without_a_database() {
        let mut state = crate::test_support::build_test_state(&crate::test_support::temp_db_path(
            "radio-no-database",
        ));
        state.db = None;
        state.setup_required = true;
        let app = music_router(Arc::new(RwLock::new(state)));
        // The auth extractor reports setup required when there is no database.
        assert_eq!(
            get(&app, "/api/artists/seed/radio", true).await.0,
            StatusCode::SERVICE_UNAVAILABLE
        );
    }

    #[test]
    fn parse_radio_query_applies_defaults_and_clamps_limit() {
        let parse = |limit: Option<&str>,
                     focus: Option<&str>,
                     moods: Option<&str>,
                     variety: Option<&str>| {
            parse_radio_query(ArtistRadioQuery {
                limit: limit.map(str::to_owned),
                focus: focus.map(str::to_owned),
                moods: moods.map(str::to_owned),
                variety: variety.map(str::to_owned),
            })
        };
        let defaults = parse(None, None, None, None).unwrap();
        assert_eq!((defaults.limit, defaults.focus), (100, Focus::Similar));
        assert!(defaults.moods.is_empty());
        assert_eq!(defaults.variety, DEFAULT_VARIETY);
        assert_eq!(parse(Some("1"), None, None, None).unwrap().limit, 10);
        assert_eq!(parse(Some("9999"), None, None, None).unwrap().limit, 300);
        assert_eq!(
            parse(
                None,
                Some(" mood "),
                Some(" Chill ,, chill,dark"),
                Some(" 0.2 ")
            )
            .unwrap()
            .moods,
            vec!["chill", "dark"]
        );
        assert_eq!(
            parse(None, Some(""), Some(""), Some("")).unwrap().focus,
            Focus::Similar
        );
    }
}
