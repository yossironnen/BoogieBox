//! Defines Rust server support logic for Post Scan.

use crate::{
    artwork_cache::{
        build_album_art_cache_key, build_artist_art_cache_key, cache_item_dir,
        ext_from_content_type, find_existing_cached_image, get_assigned_cache_file_path,
    },
    image_thumb::generate_thumbnail,
    providers::{
        ask_lrclib_lyrics, ask_lyricsovh, download_image, get_spotify_access_token,
        search_deezer_artist_match, search_discogs_artist_match,
        search_spotify_artist_match_with_token, ArtistProviderMatch, LyricsAnswer,
    },
    tag_taxonomy::normalize_tag,
    DbPool,
};
use boogiebox_db::{
    artwork::{
        get_album_for_art, get_artist_for_art, get_setting, save_lyrics_miss,
        tracks_needing_lyrics, upsert_cached_lyrics, TrackNeedingLyrics,
    },
    jobs::{ClaimedPostScanJob, JobError, PostScanLane},
    music::{
        coerce_entity_id, get_artist_external_identity, list_artists_needing_external_identity,
        persist_artist_identity_if_missing, ArtistExternalIdentity, ArtistIdentityProvider,
        EntityId,
    },
};
use reqwest::Client;
use std::{
    future::Future,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const ARTIST_THUMB_SIZES: &[u32] = &[300, 800];
const ALBUM_THUMB_SIZES: &[u32] = &[300, 800];

/// How often a running job reports that it is alive. Well under the shortest stale timeout, so a long job is
/// never marked failed, and a second one started beside it, while it still works.
const JOB_HEARTBEAT: Duration = Duration::from_secs(60);

/// How long one lyrics run may take before the other follow-up jobs get their turn.
const LYRICS_RUN_BUDGET: Duration = Duration::from_secs(15 * 60);

/// How long a song no provider has lyrics for is left alone.
const LYRICS_MISS_DAYS: i64 = 30;

/// The same when only LRCLIB answered.
const LYRICS_PARTIAL_MISS_DAYS: i64 = 7;

/// A lyrics provider that fails this many times in a row is not asked again in the same run.
const LYRICS_MAX_FAILURES: u32 = 5;

/// How a follow-up job ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobOutcome {
    Done,
    /// Its time was up with work left; it goes back to the end of the queue.
    OutOfTime,
}

/// Default between-item delay shared by the post-scan lanes that call an
/// external provider once (or a couple of times) per artist/album/track — a
/// full-library sweep otherwise fires requests back-to-back with no
/// throttling at all, which can trip a provider's own rate limit on a big
/// library. A rate-limited miss isn't a dead end (these lanes only stamp
/// their "last checked" timestamp on an actual persisted match, so a miss
/// stays eligible for the next scan/sweep) but it's still wasted requests
/// and a needless wall of "not found" results. Overridable (mirrors the
/// `BOOGIEBOX_*_API_BASE` pattern) so tests don't eat real wall-clock time —
/// see `fixture()`, which sets it to 0.
fn provider_sweep_delay() -> Duration {
    delay_from_env_or("BOOGIEBOX_PROVIDER_SWEEP_DELAY_MS", 1000)
}

fn delay_from_env_or(var: &str, default_ms: u64) -> Duration {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_millis(default_ms))
}

// -- State ---------------------------------------------------------------------

/// Public Post Scan State data shape used by BoogieBox.
#[derive(Clone)]
pub struct PostScanState {
    /// Documents the DB public API surface.
    pub db: DbPool,
    /// Documents the Http Client public API surface.
    pub http_client: Client,
    /// Documents the DB Folder public API surface.
    pub db_folder: Option<PathBuf>,
    /// Cancelled when the active database is switched, so stale workers stop touching the old pool.
    pub cancel: CancellationToken,
}

// -- Scheduler -----------------------------------------------------------------

/// Documents the Start Post Scan Scheduler public API surface.
pub fn start_post_scan_scheduler(state: PostScanState) {
    {
        let conn = state
            .db
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = boogiebox_db::jobs::enqueue_missing_artist_identity_backfill_jobs(&conn);
    }
    tokio::spawn(async move {
        run_one_pending_music_post_scan(&state).await;
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            tokio::select! {
                _ = state.cancel.cancelled() => break,
                _ = interval.tick() => run_one_pending_music_post_scan(&state).await,
            }
        }
    });
}

/// Documents the Run One Pending Music Post Scan Owned public API surface.
pub async fn run_one_pending_music_post_scan_owned(state: PostScanState) {
    run_one_pending_music_post_scan(&state).await;
}

/// Documents the Run One Pending Music Post Scan public API surface.
pub async fn run_one_pending_music_post_scan(state: &PostScanState) {
    run_one_pending_post_scan_in_lane(state, PostScanLane::Music).await;
}

async fn run_one_pending_post_scan_in_lane(state: &PostScanState, lane: PostScanLane) {
    let db = state.db.clone();
    let claimed = match tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        boogiebox_db::jobs::claim_next_post_scan_job(&conn, lane)
    })
    .await
    {
        Ok(Ok(Some(job))) => job,
        Ok(Ok(None)) => return,
        Ok(Err(err)) => {
            tracing::warn!("post-scan claim failed: {err}");
            return;
        }
        Err(err) => {
            tracing::error!("post-scan spawn failed: {err}");
            return;
        }
    };

    tracing::debug!(
        "post-scan started: {} ({:?})",
        claimed.job_type,
        claimed.job_id
    );
    let result = with_heartbeat(
        &state.db,
        &claimed.job_id,
        JOB_HEARTBEAT,
        process_post_scan_job(state, &claimed),
    )
    .await;
    let finished = result.as_ref().map(|o| *o).map_err(|e| e.to_string());

    let db = state.db.clone();
    let job_id = claimed.job_id.clone();
    let _ = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        match finished {
            Ok(JobOutcome::Done) => boogiebox_db::jobs::mark_post_scan_done(&conn, &job_id),
            Ok(JobOutcome::OutOfTime) => boogiebox_db::jobs::requeue_post_scan_job(&conn, &job_id),
            Err(ref msg) => boogiebox_db::jobs::mark_post_scan_failed(&conn, &job_id, msg),
        }
    })
    .await;

    if let Err(err) = result {
        tracing::warn!("post-scan job {} failed: {}", claimed.job_type, err);
    }
}

/// Runs `work`, marking the job alive every `every` until it ends.
async fn with_heartbeat<T>(
    db: &DbPool,
    job_id: &EntityId,
    every: Duration,
    work: impl Future<Output = T>,
) -> T {
    tokio::pin!(work);
    let mut beat = tokio::time::interval(every);
    beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            result = &mut work => return result,
            _ = beat.tick() => {
                let db = db.clone();
                let job_id = job_id.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let conn = db.lock().unwrap_or_else(|p| p.into_inner());
                    boogiebox_db::jobs::touch_post_scan_job(&conn, &job_id)
                })
                .await;
            }
        }
    }
}

async fn process_post_scan_job(
    state: &PostScanState,
    job: &ClaimedPostScanJob,
) -> Result<JobOutcome, JobError> {
    let finished = match job.job_type.as_str() {
        "refresh_library_mappings" => {
            let db = state.db.clone();
            let library_id = job.library_id.clone();
            tokio::task::spawn_blocking(move || {
                let conn = db.lock().unwrap_or_else(|p| p.into_inner());
                boogiebox_db::jobs::refresh_library_entity_mappings(&conn, &library_id)
            })
            .await
            .expect("spawn ok")
        }
        "cache_artist_images" => {
            run_cache_artist_images(state, &job.library_id, job.payload.as_deref()).await
        }
        "cache_album_images" => {
            run_cache_album_images(state, &job.library_id, job.payload.as_deref()).await
        }
        "enrich_artist_external_ids" => {
            run_enrich_artist_external_ids(
                state,
                &job.job_id,
                &job.library_id,
                job.payload.as_deref(),
            )
            .await
        }
        "warm_track_lyrics" => {
            return run_warm_track_lyrics(
                state,
                &job.library_id,
                job.payload.as_deref(),
                LYRICS_RUN_BUDGET,
            )
            .await;
        }
        // Album details moved to the metadata scheduler (`album_details`, ADR-0016); jobs queued by older builds
        // finish here without work.
        "sync_discogs_album_metadata" => Ok(()),
        other => Err(JobError::UnsupportedPostScanJob(other.to_owned())),
    };
    finished.map(|()| JobOutcome::Done)
}

// -- Helpers -------------------------------------------------------------------

async fn get_setting_value(db: &DbPool, key: &str) -> Option<String> {
    let db = db.clone();
    let key = key.to_owned();
    tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        get_setting(&conn, &key)
    })
    .await
    .ok()
    .flatten()
}

async fn persist_artist_provider_match(
    db: &DbPool,
    artist_id: &str,
    provider: ArtistIdentityProvider,
    matched: &ArtistProviderMatch,
) {
    let db = db.clone();
    let artist_id = coerce_entity_id(artist_id);
    let external_id = matched.external_id.clone();
    let _ = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        persist_artist_identity_if_missing(&conn, &artist_id, provider, Some(&external_id))
    })
    .await;
}

async fn get_library_entity_ids(
    db: &DbPool,
    query: &'static str,
    library_id: EntityId,
) -> Vec<String> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        let mut stmt = match conn.prepare(query) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([&library_id], |row| row.get::<_, EntityId>(0))
            .ok()
            .map(|it| {
                it.flatten()
                    .map(|id| match id {
                        EntityId::Int(n) => n.to_string(),
                        EntityId::Str(s) => s,
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

fn parse_entity_ids_from_payload(payload: Option<&str>, key: &str) -> Vec<String> {
    let payload = match payload {
        Some(p) if !p.is_empty() => p,
        _ => return Vec::new(),
    };
    let v: serde_json::Value = match serde_json::from_str(payload) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    v[key]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|id| {
                    id.as_str()
                        .map(str::to_owned)
                        .or_else(|| id.as_u64().map(|n| n.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn art_original_root(db_folder: &Path, entity: &str) -> PathBuf {
    db_folder.join("art").join(entity).join("original")
}

fn art_thumb_root(db_folder: &Path, entity: &str, size: u32) -> PathBuf {
    db_folder
        .join("art")
        .join(entity)
        .join("thumb")
        .join(size.to_string())
}

/// Freshness-aware thumbnail generation (plan §8.3 item 1): a full reconciliation
/// sweep over an already-cached library must not decode+resize+re-encode every
/// original on every run — on the 43k-track library this took 14-17 minutes for
/// no-op work. Only a missing, empty, or stale (older than its original)
/// destination is regenerated.
fn generate_cached_thumbs(
    src: &Path,
    thumb_root_fn: impl Fn(u32) -> PathBuf,
    cache_key: &str,
    sizes: &[u32],
) {
    let src_modified = std::fs::metadata(src).and_then(|m| m.modified()).ok();
    for &size in sizes {
        let root = thumb_root_fn(size);
        if let Some(dest) =
            get_assigned_cache_file_path(&root, cache_key, &format!("thumb-{size}"), ".jpg", true)
        {
            if thumb_is_fresh(&dest, src_modified) {
                continue;
            }
            let _ = generate_thumbnail(src, &dest, size);
        }
    }
}

/// True if `dest` already exists, is non-empty, and is at least as new as the
/// original it would be regenerated from.
fn thumb_is_fresh(dest: &Path, src_modified: Option<std::time::SystemTime>) -> bool {
    let dest_meta = match std::fs::metadata(dest) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if dest_meta.len() == 0 {
        return false;
    }
    match (dest_meta.modified(), src_modified) {
        (Ok(dest_modified), Some(src_modified)) => dest_modified >= src_modified,
        // Can't compare mtimes (unsupported platform, or the original's mtime
        // is unavailable) — a non-empty destination is treated as fresh rather
        // than paying for an unconditional rewrite every sweep.
        (Ok(_), None) => true,
        (Err(_), _) => false,
    }
}

// -- cache_artist_images -------------------------------------------------------

async fn run_cache_artist_images(
    state: &PostScanState,
    library_id: &EntityId,
    payload: Option<&str>,
) -> Result<(), JobError> {
    let db_folder = match &state.db_folder {
        Some(f) => f.clone(),
        None => return Ok(()),
    };

    let artist_ids = parse_entity_ids_from_payload(payload, "artistIds");
    let artist_ids = if artist_ids.is_empty() {
        get_library_entity_ids(
            &state.db,
            // Featured artists get photos too (decision D6).
            "SELECT artist_id FROM tracks WHERE library_id=?1 AND artist_id IS NOT NULL
             UNION SELECT ta.artist_id FROM track_artists ta JOIN tracks t ON t.id = ta.track_id
             WHERE t.library_id=?1 AND ta.role IN ('main', 'featured')",
            library_id.clone(),
        )
        .await
    } else {
        artist_ids
    };

    for artist_id in &artist_ids {
        let cache_key = build_artist_art_cache_key(artist_id);
        let art_root = art_original_root(&db_folder, "artist");
        let item_dir = cache_item_dir(&art_root, &cache_key);

        // Already cached - ensure thumbnails exist
        if let Some(cached) = find_existing_cached_image(&item_dir) {
            let ck = cache_key.clone();
            let df = db_folder.clone();
            let cached_path = cached.clone();
            tokio::task::spawn_blocking(move || {
                generate_cached_thumbs(
                    &cached_path,
                    |sz| art_thumb_root(&df, "artist", sz),
                    &ck,
                    ARTIST_THUMB_SIZES,
                );
            })
            .await
            .ok();
            continue;
        }

        let artist = {
            let db = state.db.clone();
            let id = artist_id.clone();
            tokio::task::spawn_blocking(move || {
                let conn = db.lock().unwrap_or_else(|p| p.into_inner());
                get_artist_for_art(&conn, &id)
            })
            .await
            .ok()
            .flatten()
        };
        let Some(artist) = artist else { continue };
        if artist.metadata_locked {
            continue;
        }

        // The online providers in order (artist_photo_sources). Every validated artist match on the way is
        // kept, also from a provider that had no photo.
        let found = crate::artist_photo_sources::find_artist_photo(
            &state.db,
            &state.http_client,
            artist_id,
            &artist.name,
        )
        .await;
        for (provider, matched) in &found.identities {
            persist_artist_provider_match(&state.db, artist_id, *provider, matched).await;
        }
        // Conservative against provider rate limits during a full-library sweep — see
        // provider_sweep_delay(). Only once a provider was actually asked.
        if found.asked_online {
            tokio::time::sleep(provider_sweep_delay()).await;
        }

        let Some(url) = found.url else { continue };

        if let Some((bytes, content_type)) = download_image(&state.http_client, &url).await {
            let ext = ext_from_content_type(&content_type);
            let ck = cache_key.clone();
            let df = db_folder.clone();
            let art_r = art_root.clone();
            tokio::task::spawn_blocking(move || {
                let _ = std::fs::create_dir_all(&item_dir);
                if let Some(dest) = get_assigned_cache_file_path(&art_r, &ck, "original", ext, true)
                {
                    if std::fs::write(&dest, &bytes).is_ok() {
                        generate_cached_thumbs(
                            &dest,
                            |sz| art_thumb_root(&df, "artist", sz),
                            &ck,
                            ARTIST_THUMB_SIZES,
                        );
                    }
                }
            })
            .await
            .ok();
        }
    }
    Ok(())
}

// -- cache_album_images --------------------------------------------------------

async fn run_cache_album_images(
    state: &PostScanState,
    library_id: &EntityId,
    payload: Option<&str>,
) -> Result<(), JobError> {
    let db_folder = match &state.db_folder {
        Some(f) => f.clone(),
        None => return Ok(()),
    };

    let album_ids = parse_entity_ids_from_payload(payload, "albumIds");
    let album_ids = if album_ids.is_empty() {
        // Plan §8.3 item 4: order the full reconciliation sweep by most
        // recently added first, so albums likely to be visible on Home/Recent
        // right now get their art warmed soonest, instead of in arbitrary
        // insertion order across the whole library.
        get_library_entity_ids(
            &state.db,
            "SELECT DISTINCT al.id FROM albums al JOIN tracks t ON t.album_id = al.id \
             WHERE t.library_id=?1 ORDER BY al.added_at DESC",
            library_id.clone(),
        )
        .await
    } else {
        album_ids
    };

    for album_id in &album_ids {
        let cache_key = build_album_art_cache_key(album_id);
        let art_root = art_original_root(&db_folder, "album");
        let item_dir = cache_item_dir(&art_root, &cache_key);

        if let Some(cached) = find_existing_cached_image(&item_dir) {
            let ck = cache_key.clone();
            let df = db_folder.clone();
            let cached_path = cached.clone();
            tokio::task::spawn_blocking(move || {
                generate_cached_thumbs(
                    &cached_path,
                    |sz| art_thumb_root(&df, "album", sz),
                    &ck,
                    ALBUM_THUMB_SIZES,
                );
            })
            .await
            .ok();
            continue;
        }

        let album = {
            let db = state.db.clone();
            let id = album_id.clone();
            tokio::task::spawn_blocking(move || {
                let conn = db.lock().unwrap_or_else(|p| p.into_inner());
                get_album_for_art(&conn, &id)
            })
            .await
            .ok()
            .flatten()
        };
        let Some(album) = album else { continue };
        if album.metadata_locked {
            continue;
        }

        // Local sources, then the online providers in order (album_art_sources).
        let subject = crate::album_art_sources::CoverSubject {
            album_id,
            title: &album.title,
            artist: &album.artist,
            track_path: &album.file_path,
        };
        let outcome = crate::album_art_sources::cache_album_cover(
            &state.db,
            &state.http_client,
            &art_root,
            &cache_key,
            &subject,
            crate::album_art_sources::Pace::Background,
        )
        .await;
        if let Some(cached) = outcome.cached {
            let (ck, df) = (cache_key.clone(), db_folder.clone());
            tokio::task::spawn_blocking(move || {
                generate_cached_thumbs(
                    &cached,
                    |sz| art_thumb_root(&df, "album", sz),
                    &ck,
                    ALBUM_THUMB_SIZES,
                );
            })
            .await
            .ok();
        }
        if outcome.asked_online {
            tokio::time::sleep(provider_sweep_delay()).await;
        }
    }
    Ok(())
}

// -- enrich_artist_external_ids ----------------------------------------------

async fn run_enrich_artist_external_ids(
    state: &PostScanState,
    job_id: &EntityId,
    library_id: &EntityId,
    payload: Option<&str>,
) -> Result<(), JobError> {
    let requested_ids = parse_entity_ids_from_payload(payload, "artistIds");
    let artists: Vec<ArtistExternalIdentity> = if requested_ids.is_empty() {
        let db = state.db.clone();
        let library_id = library_id.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let stale_before: String =
                conn.query_row("SELECT datetime('now', '-30 days')", [], |row| row.get(0))?;
            list_artists_needing_external_identity(&conn, &library_id, &stale_before)
        })
        .await
        .expect("identity selection task")?
    } else {
        let db = state.db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            requested_ids
                .iter()
                .map(|id| get_artist_external_identity(&conn, &coerce_entity_id(id)))
                .collect::<rusqlite::Result<Vec<_>>>()
                .map(|rows| rows.into_iter().flatten().collect())
        })
        .await
        .expect("targeted identity task")?
    };

    let discogs_token = get_setting_value(&state.db, "discogsToken").await;
    let spotify_id = get_setting_value(&state.db, "spotifyClientId").await;
    let spotify_secret = get_setting_value(&state.db, "spotifyClientSecret").await;
    let spotify_token = match (spotify_id.as_deref(), spotify_secret.as_deref()) {
        (Some(id), Some(secret)) => get_spotify_access_token(&state.http_client, id, secret).await,
        _ => None,
    };

    for artist in artists {
        if artist.deezer_artist_id.is_none() {
            if let Some(matched) =
                search_deezer_artist_match(&state.http_client, &artist.name).await
            {
                persist_artist_provider_match(
                    &state.db,
                    &artist.artist_id.to_string(),
                    ArtistIdentityProvider::Deezer,
                    &matched,
                )
                .await;
            }
        }

        if artist.discogs_artist_id.is_none() {
            if let Some(token) = discogs_token.as_deref() {
                if let Some(matched) =
                    search_discogs_artist_match(&state.http_client, token, &artist.name).await
                {
                    persist_artist_provider_match(
                        &state.db,
                        &artist.artist_id.to_string(),
                        ArtistIdentityProvider::Discogs,
                        &matched,
                    )
                    .await;
                }
            }
        }

        if artist.spotify_artist_id.is_none() {
            if let Some((client_id, token)) = spotify_id.as_deref().zip(spotify_token.as_deref()) {
                if let Some(matched) = search_spotify_artist_match_with_token(
                    &state.http_client,
                    client_id,
                    token,
                    &artist.name,
                )
                .await
                {
                    persist_artist_provider_match(
                        &state.db,
                        &artist.artist_id.to_string(),
                        ArtistIdentityProvider::Spotify,
                        &matched,
                    )
                    .await;
                }
            }
        }

        // This lane can call up to three providers per artist (Deezer,
        // Discogs, Spotify) — one pause per artist iteration still
        // bounds how fast any single one of them gets hit across the sweep.
        tokio::time::sleep(provider_sweep_delay()).await;

        finalize_pending_identity_lock(&state.db, &artist.artist_id).await;

        let db = state.db.clone();
        let job_id = job_id.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let conn = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            boogiebox_db::jobs::touch_post_scan_job(&conn, &job_id)
        })
        .await;
    }
    Ok(())
}

/// After a provider lookup pass for one artist, locks it if it was a merge
/// master waiting on its one-shot post-merge identity match (§6.5) and now
/// has one. See `music::finalize_pending_identity_lock`.
async fn finalize_pending_identity_lock(db: &DbPool, artist_id: &EntityId) {
    let db = db.clone();
    let artist_id = artist_id.clone();
    let _ = tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        boogiebox_db::music::finalize_pending_identity_lock(&conn, &artist_id)
    })
    .await;
}

// -- warm_track_lyrics ---------------------------------------------------------

/// Looks up lyrics for the library's tracks that have none, until `budget` is used up. Found lyrics and songs
/// without any are both remembered, so the next run continues with the rest.
async fn run_warm_track_lyrics(
    state: &PostScanState,
    library_id: &EntityId,
    payload: Option<&str>,
    budget: Duration,
) -> Result<JobOutcome, JobError> {
    let started = Instant::now();
    let mut tracks = {
        let db = state.db.clone();
        let library_id = library_id.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.lock().unwrap_or_else(|p| p.into_inner());
            tracks_needing_lyrics(&conn, &library_id)
        })
        .await
        .expect("lyrics selection task")?
    };
    let requested = parse_entity_ids_from_payload(payload, "trackIds");
    if !requested.is_empty() {
        tracks.retain(|track| requested.contains(&track.id));
    }

    let mut lrclib_failures = 0;
    let mut ovh_failures = 0;
    let mut progress = false;
    let mut left = tracks.len();
    for track in tracks {
        if state.cancel.is_cancelled() {
            break;
        }
        left -= 1;

        let answer = ask_lrclib_lyrics(&state.http_client, &track.artist, &track.title).await;
        let lrclib_failed = matches!(answer, LyricsAnswer::Failed);
        lrclib_failures = if lrclib_failed {
            lrclib_failures + 1
        } else {
            0
        };
        let answer = match answer {
            LyricsAnswer::Found(lyrics) => LyricsAnswer::Found(lyrics),
            _ if ovh_failures >= LYRICS_MAX_FAILURES => LyricsAnswer::Failed,
            _ => {
                let answer = ask_lyricsovh(&state.http_client, &track.artist, &track.title).await;
                ovh_failures = if matches!(answer, LyricsAnswer::Failed) {
                    ovh_failures + 1
                } else {
                    0
                };
                answer
            }
        };
        // Without an answer from LRCLIB nothing is known about the song, so a miss is not remembered.
        let miss_days = match (&answer, lrclib_failed) {
            (LyricsAnswer::NotFound, false) => Some(LYRICS_MISS_DAYS),
            (LyricsAnswer::Failed, false) => Some(LYRICS_PARTIAL_MISS_DAYS),
            _ => None,
        };
        if miss_days.is_some() || matches!(answer, LyricsAnswer::Found(_)) {
            progress = true;
            save_lyrics_answer(&state.db, track, answer, miss_days).await?;
        }

        if lrclib_failures >= LYRICS_MAX_FAILURES {
            tracing::warn!(
                "Lyrics lookup stopped: LRCLIB does not answer; {left} track(s) wait for the next scan"
            );
            break;
        }
        // Going on later only helps when this run got somewhere.
        if left > 0 && progress && started.elapsed() >= budget {
            tracing::info!("Lyrics lookup paused for other jobs; {left} track(s) left");
            return Ok(JobOutcome::OutOfTime);
        }
        tokio::time::sleep(provider_sweep_delay()).await;
    }
    Ok(JobOutcome::Done)
}

/// Stores found lyrics, or remembers for `miss_days` that there are none.
async fn save_lyrics_answer(
    db: &DbPool,
    track: TrackNeedingLyrics,
    answer: LyricsAnswer,
    miss_days: Option<i64>,
) -> Result<(), JobError> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        if let LyricsAnswer::Found(found) = answer {
            let synced_json = found
                .synced
                .as_ref()
                .and_then(|s| serde_json::to_string(s).ok());
            upsert_cached_lyrics(
                &conn,
                &track.id,
                &track.artist,
                &track.title,
                &found.lyrics,
                &found.source,
                synced_json.as_deref(),
            );
        } else if let Some(days) = miss_days {
            save_lyrics_miss(&conn, &track.artist, &track.title, days)?;
        }
        Ok(())
    })
    .await
    .expect("lyrics save task")
}

// -- album detail parsing (used by `album_details`) ------------------------------

/// Discogs' search results list the label credit inline (no release-detail
/// fetch needed) but mix in pressing/distribution/mastering credits after the
/// releasing label itself, so this takes the first entry as a heuristic.
pub(crate) fn extract_discogs_label(extra: &serde_json::Value) -> Option<String> {
    extra["label"].as_array()?.iter().find_map(|l| {
        let name = l.as_str()?.trim();
        if name.is_empty() || name.eq_ignore_ascii_case("not on label") {
            None
        } else {
            Some(name.to_owned())
        }
    })
}

/// Providers report the release year in two shapes: Discogs sends a bare year
/// ("1995") while Spotify sends a full release date ("1995-06-12"), so take the
/// leading four digits of either. Values outside the era of recorded music are
/// provider junk rather than real metadata.
pub(crate) fn parse_provider_year(value: &str) -> Option<i64> {
    let digits: String = value
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.len() != 4 {
        return None;
    }
    digits.parse::<i64>().ok().filter(|y| *y >= 1860)
}

/// Lowercases, drops bracketed extras and turns punctuation into spaces, so two spellings of a title or
/// artist compare equal.
pub(crate) fn normalize_match_text(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    let stripped = regex_strip_parens(&lower);
    let alphanum: String = stripped
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    alphanum.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn regex_strip_parens(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0u32;
    for c in s.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// A Discogs release's `genre` and `style` arrays as normalized `(tag, kind)`
/// pairs (kind = `genre` | `style`), deduplicated and capped.
pub(crate) fn extract_discogs_styles(extra: &serde_json::Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (field, kind) in [("style", "style"), ("genre", "genre")] {
        let Some(values) = extra[field].as_array() else {
            continue;
        };
        for value in values.iter().filter_map(|v| v.as_str()) {
            let Some(tag) = normalize_tag(value, &[]) else {
                continue;
            };
            if !out.iter().any(|(existing, _)| *existing == tag) {
                out.push((tag, kind.to_owned()));
            }
        }
    }
    out.truncate(8);
    out
}

#[cfg(test)]
mod tests {
    use super::{parse_provider_year, persist_artist_provider_match};
    use crate::{providers::ArtistProviderMatch, DbPool};
    use boogiebox_db::{
        initialize_schema,
        music::{coerce_entity_id, get_artist_external_identity, ArtistIdentityProvider},
    };
    use std::sync::{Arc, Mutex};

    #[test]
    fn parses_bare_and_dated_provider_years() {
        // Discogs sends a bare year, Spotify a full release date.
        assert_eq!(parse_provider_year("1995"), Some(1995));
        assert_eq!(parse_provider_year("1995-06-12"), Some(1995));
        assert_eq!(parse_provider_year("  2001  "), Some(2001));
    }

    #[test]
    fn rejects_provider_junk_years() {
        assert_eq!(parse_provider_year(""), None);
        assert_eq!(parse_provider_year("0"), None);
        assert_eq!(parse_provider_year("0000"), None);
        assert_eq!(parse_provider_year("95"), None);
        assert_eq!(parse_provider_year("unknown"), None);
        // A leading run shorter or longer than four digits is not a year.
        assert_eq!(parse_provider_year("19952"), None);
    }

    #[tokio::test]
    async fn opportunistic_helpers_persist_selected_provider() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        initialize_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO artists(id, name) VALUES('artist-1', 'Massive Attack')",
            [],
        )
        .unwrap();
        let db: DbPool = Arc::new(Mutex::new(conn));
        let artist_id = coerce_entity_id("artist-1");
        let matched = ArtistProviderMatch {
            external_id: "deezer-1".to_owned(),
            canonical_name: "Massive Attack".to_owned(),
            image_url: Some("https://img/artist.jpg".to_owned()),
            confidence: 0.9,
        };
        persist_artist_provider_match(&db, "artist-1", ArtistIdentityProvider::Deezer, &matched)
            .await;

        let identity = {
            let conn = db.lock().unwrap();
            get_artist_external_identity(&conn, &artist_id)
                .unwrap()
                .unwrap()
        };
        assert_eq!(identity.deezer_artist_id.as_deref(), Some("deezer-1"));
    }

    // -- offline pure-logic tests ------------------------------------------------

    // These two mutate process-global env vars that `fixture()` also sets
    // (to "0", for every other test in this module) — guarded by the same
    // ENV_LOCK the provider-API-base overrides use, since cargo test runs
    // tests in parallel within one process.

    #[tokio::test]
    async fn delay_from_env_or_parses_overrides_and_falls_back_on_absence_or_junk() {
        use super::delay_from_env_or;
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        std::env::remove_var("BOOGIEBOX_TEST_DELAY_MS");
        assert_eq!(
            delay_from_env_or("BOOGIEBOX_TEST_DELAY_MS", 1000),
            std::time::Duration::from_millis(1000)
        );

        std::env::set_var("BOOGIEBOX_TEST_DELAY_MS", "42");
        assert_eq!(
            delay_from_env_or("BOOGIEBOX_TEST_DELAY_MS", 1000),
            std::time::Duration::from_millis(42)
        );

        std::env::set_var("BOOGIEBOX_TEST_DELAY_MS", "not-a-number");
        assert_eq!(
            delay_from_env_or("BOOGIEBOX_TEST_DELAY_MS", 1000),
            std::time::Duration::from_millis(1000)
        );

        std::env::remove_var("BOOGIEBOX_TEST_DELAY_MS");
    }

    #[tokio::test]
    async fn provider_sweep_delay_defaults_and_overrides() {
        use super::provider_sweep_delay;
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        std::env::remove_var("BOOGIEBOX_PROVIDER_SWEEP_DELAY_MS");
        assert_eq!(
            provider_sweep_delay(),
            std::time::Duration::from_millis(1000)
        );

        std::env::set_var("BOOGIEBOX_PROVIDER_SWEEP_DELAY_MS", "25");
        assert_eq!(provider_sweep_delay(), std::time::Duration::from_millis(25));

        // Restore the "always instant in tests" default every other test relies on.
        std::env::set_var("BOOGIEBOX_PROVIDER_SWEEP_DELAY_MS", "0");
    }

    #[test]
    fn parse_entity_ids_from_payload_handles_all_shapes() {
        use super::parse_entity_ids_from_payload;
        assert!(parse_entity_ids_from_payload(None, "artistIds").is_empty());
        assert!(parse_entity_ids_from_payload(Some(""), "artistIds").is_empty());
        assert!(parse_entity_ids_from_payload(Some("not json"), "artistIds").is_empty());
        assert!(parse_entity_ids_from_payload(Some("{}"), "artistIds").is_empty());
        assert!(parse_entity_ids_from_payload(Some(r#"{"artistIds":[]}"#), "artistIds").is_empty());
        let ids = parse_entity_ids_from_payload(Some(r#"{"artistIds":["a1","a2"]}"#), "artistIds");
        assert_eq!(ids, vec!["a1".to_string(), "a2".to_string()]);
        // numeric ids coerce to strings too.
        let ids = parse_entity_ids_from_payload(Some(r#"{"artistIds":[5,6]}"#), "artistIds");
        assert_eq!(ids, vec!["5".to_string(), "6".to_string()]);
    }

    #[test]
    fn art_root_helpers_build_expected_paths() {
        use super::{art_original_root, art_thumb_root};
        let base = std::path::Path::new("/data");
        assert_eq!(
            art_original_root(base, "artist"),
            std::path::PathBuf::from("/data/art/artist/original")
        );
        assert_eq!(
            art_thumb_root(base, "album", 300),
            std::path::PathBuf::from("/data/art/album/thumb/300")
        );
    }

    fn thumb_freshness_temp_dir(prefix: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("post-scan-thumb-freshness-{prefix}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn thumb_is_fresh_requires_non_empty_and_at_least_as_new_as_source() {
        use super::thumb_is_fresh;
        let dir = thumb_freshness_temp_dir("basic");
        let dest = dir.join("dest.jpg");

        assert!(
            !thumb_is_fresh(&dest, Some(std::time::SystemTime::now())),
            "a missing destination is never fresh"
        );

        std::fs::write(&dest, []).unwrap();
        assert!(
            !thumb_is_fresh(&dest, Some(std::time::SystemTime::now())),
            "an empty destination must not be fresh"
        );

        std::fs::write(&dest, b"not empty").unwrap();
        let dest_modified = std::fs::metadata(&dest).unwrap().modified().unwrap();

        let older_src = dest_modified - std::time::Duration::from_secs(60);
        assert!(
            thumb_is_fresh(&dest, Some(older_src)),
            "a destination newer than its source is fresh"
        );

        let newer_src = dest_modified + std::time::Duration::from_secs(60);
        assert!(
            !thumb_is_fresh(&dest, Some(newer_src)),
            "a destination older than its source is not fresh"
        );

        assert!(
            thumb_is_fresh(&dest, None),
            "an existing non-empty destination is fresh when the source mtime is unavailable"
        );
    }

    #[test]
    fn generate_cached_thumbs_skips_a_fresh_destination_and_regenerates_a_stale_one() {
        use super::{generate_cached_thumbs, get_assigned_cache_file_path};
        use image::{ImageBuffer, Rgb};

        let dir = thumb_freshness_temp_dir("sweep");
        let source = dir.join("original.png");
        let buf: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(20, 20, Rgb([1, 2, 3]));
        buf.save(&source).unwrap();

        let thumb_dir = dir.join("thumb");
        let cache_key = "freshness-sweep-key";
        generate_cached_thumbs(&source, |_size| thumb_dir.clone(), cache_key, &[300]);

        let dest = get_assigned_cache_file_path(&thumb_dir, cache_key, "thumb-300", ".jpg", false)
            .expect("thumb should have been generated");
        let first_write_time = std::fs::metadata(&dest).unwrap().modified().unwrap();

        // A second sweep over the same, unchanged original must not touch the
        // destination at all (the 14-17 minute no-op-rewrite bug this fixes).
        std::thread::sleep(std::time::Duration::from_millis(20));
        generate_cached_thumbs(&source, |_size| thumb_dir.clone(), cache_key, &[300]);
        let unchanged_write_time = std::fs::metadata(&dest).unwrap().modified().unwrap();
        assert_eq!(
            first_write_time, unchanged_write_time,
            "a fresh thumbnail must not be rewritten"
        );

        // Touch the original forward in time past the thumbnail and sweep
        // again: now it must regenerate.
        let future = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&source)
            .unwrap();
        file.set_modified(future).unwrap();
        drop(file);

        generate_cached_thumbs(&source, |_size| thumb_dir.clone(), cache_key, &[300]);
        let regenerated_write_time = std::fs::metadata(&dest).unwrap().modified().unwrap();
        assert!(
            regenerated_write_time > unchanged_write_time,
            "a stale thumbnail (older than its source) must be regenerated"
        );
    }

    #[test]
    fn extract_discogs_styles_normalizes_dedupes_and_prefers_styles_first() {
        use super::extract_discogs_styles;
        let extra = serde_json::json!({
            "style": ["Trip Hop", "Downtempo", "trip-hop", "  "],
            "genre": ["Electronic", "Downtempo"]
        });
        assert_eq!(
            extract_discogs_styles(&extra),
            vec![
                ("trip-hop".to_string(), "style".to_string()),
                ("downtempo".to_string(), "style".to_string()),
                ("electronic".to_string(), "genre".to_string()),
            ]
        );
        assert!(extract_discogs_styles(&serde_json::json!({})).is_empty());
        let many = serde_json::json!({ "style": (0..20).map(|i| format!("style {i}")).collect::<Vec<_>>() });
        assert_eq!(extract_discogs_styles(&many).len(), 8);
    }

    #[test]
    fn extract_discogs_label_skips_blank_and_not_on_label() {
        use super::extract_discogs_label;
        assert_eq!(
            extract_discogs_label(
                &serde_json::json!({"label": ["Not On Label", "  ", "Real Records"]})
            ),
            Some("Real Records".to_string())
        );
        assert_eq!(
            extract_discogs_label(&serde_json::json!({"label": ["Not on label"]})),
            None
        );
        assert_eq!(extract_discogs_label(&serde_json::json!({})), None);
    }

    #[test]
    fn normalize_match_text_strips_parens_and_punctuation() {
        use super::normalize_match_text;
        assert_eq!(
            normalize_match_text("The Beatles (Remastered) [2009]"),
            "the beatles"
        );
        assert_eq!(normalize_match_text("Sigur Rós"), "sigur r s");
    }

    // -- end-to-end fixture -------------------------------------------------------

    struct Fixture {
        state: super::PostScanState,
        library_id: String,
        artist_id: String,
        album_id: String,
        track_id: String,
        dir: std::path::PathBuf,
    }

    fn fixture(prefix: &str) -> Fixture {
        // Tests always want the real between-item throttling (see
        // provider_sweep_delay()/discogs_album_metadata_sync_delay()) turned
        // off — same value for every test, so no ENV_LOCK-style guard is
        // needed the way the provider-API-base overrides need one.
        std::env::set_var("BOOGIEBOX_PROVIDER_SWEEP_DELAY_MS", "0");
        std::env::set_var("BOOGIEBOX_DISCOGS_ALBUM_SYNC_DELAY_MS", "0");

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("post-scan-test-{prefix}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = boogiebox_db::init_db(&dir).unwrap().connection;

        let library_id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO libraries(id, path, name) VALUES (?, ?, 'Lib')",
            rusqlite::params![library_id, dir.to_string_lossy()],
        )
        .unwrap();
        let artist_id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO artists(id, name) VALUES (?, 'Test Artist')",
            rusqlite::params![artist_id],
        )
        .unwrap();
        let album_id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO albums(id, title, artist_id) VALUES (?, 'Test Album', ?)",
            rusqlite::params![album_id, artist_id],
        )
        .unwrap();
        let track_id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path) \
             VALUES (?, ?, ?, ?, 'Test Track', ?)",
            rusqlite::params![
                track_id,
                library_id,
                artist_id,
                album_id,
                dir.join("Test Track.mp3").to_string_lossy()
            ],
        )
        .unwrap();

        let db: DbPool = Arc::new(Mutex::new(conn));
        let state = super::PostScanState {
            db,
            http_client: reqwest::Client::new(),
            db_folder: Some(dir.clone()),
            cancel: tokio_util::sync::CancellationToken::new(),
        };
        Fixture {
            state,
            library_id,
            artist_id,
            album_id,
            track_id,
            dir,
        }
    }

    fn set_setting(f: &Fixture, key: &str, value: &str) {
        let conn = f.state.db.lock().unwrap();
        let changed = conn
            .execute(
                "UPDATE settings SET value = ? WHERE key = ?",
                rusqlite::params![value, key],
            )
            .unwrap();
        if changed == 0 {
            conn.execute(
                "INSERT INTO settings(key, value) VALUES (?, ?)",
                rusqlite::params![key, value],
            )
            .unwrap();
        }
    }

    // -- process_post_scan_job dispatch ------------------------------------------

    #[tokio::test]
    async fn process_post_scan_job_dispatches_refresh_library_mappings() {
        let f = fixture("dispatch-refresh");
        let job = boogiebox_db::jobs::ClaimedPostScanJob {
            job_id: boogiebox_db::music::coerce_entity_id("job-1"),
            library_id: boogiebox_db::music::coerce_entity_id(&f.library_id),
            job_type: "refresh_library_mappings".to_string(),
            payload: None,
        };
        let result = super::process_post_scan_job(&f.state, &job).await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn process_post_scan_job_rejects_unsupported_job_type() {
        let f = fixture("dispatch-unsupported");
        let job = boogiebox_db::jobs::ClaimedPostScanJob {
            job_id: boogiebox_db::music::coerce_entity_id("job-1"),
            library_id: boogiebox_db::music::coerce_entity_id(&f.library_id),
            job_type: "totally_unknown_job".to_string(),
            payload: None,
        };
        let result = super::process_post_scan_job(&f.state, &job).await;
        assert!(matches!(
            result,
            Err(boogiebox_db::jobs::JobError::UnsupportedPostScanJob(_))
        ));
    }

    #[tokio::test]
    async fn run_one_pending_music_post_scan_runs_a_queued_job_to_completion() {
        let f = fixture("lane-e2e");
        {
            let conn = f.state.db.lock().unwrap();
            boogiebox_db::jobs::enqueue_post_scan_job(
                &conn,
                &f.library_id,
                "refresh_library_mappings",
                None,
            )
            .unwrap();
        }
        super::run_one_pending_music_post_scan(&f.state).await;
        let status: String = {
            let conn = f.state.db.lock().unwrap();
            conn.query_row(
                "SELECT status FROM post_scan_jobs WHERE library_id = ?",
                rusqlite::params![f.library_id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(status, "done");
    }

    #[tokio::test]
    async fn run_one_pending_music_post_scan_marks_unsupported_job_failed() {
        let f = fixture("lane-failed");
        {
            let conn = f.state.db.lock().unwrap();
            // `claim_next_post_scan_job` only ever selects from the fixed
            // `MUSIC_POST_SCAN_JOB_TYPES` allow-list, so an arbitrary job_type
            // (even inserted directly, bypassing `enqueue_post_scan_job`'s own
            // check) is simply never claimed — it can't reach this failure path.
            // `refresh_library_mappings` itself no-ops when `artist_libraries`/
            // `album_libraries` don't exist, so force a real failure via
            // `enrich_artist_external_ids`'s auto-select query instead, which
            // propagates a real SQL error (`?`) when its `artists` table is gone.
            boogiebox_db::jobs::enqueue_post_scan_job(
                &conn,
                &f.library_id,
                "enrich_artist_external_ids",
                None,
            )
            .unwrap();
            conn.execute("DROP TABLE artists", []).unwrap();
        }
        super::run_one_pending_music_post_scan(&f.state).await;
        let (status, error_log): (String, Option<String>) = {
            let conn = f.state.db.lock().unwrap();
            conn.query_row(
                "SELECT status, error_log FROM post_scan_jobs WHERE library_id = ?",
                rusqlite::params![f.library_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(status, "failed");
        assert!(error_log.is_some());
    }

    #[tokio::test]
    async fn run_one_pending_music_post_scan_is_a_noop_with_nothing_queued() {
        let f = fixture("lane-empty");
        // Should return promptly without panicking when the queue is empty.
        super::run_one_pending_music_post_scan(&f.state).await;
    }

    // -- run_cache_artist_images ---------------------------------------------------

    #[tokio::test]
    async fn cache_artist_images_noop_without_db_folder() {
        let mut f = fixture("artist-images-no-folder");
        f.state.db_folder = None;
        let result = super::run_cache_artist_images(&f.state, &f.library_id_entity(), None).await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn cache_artist_images_skips_metadata_locked_artist() {
        let f = fixture("artist-images-locked");
        {
            let conn = f.state.db.lock().unwrap();
            conn.execute(
                "UPDATE artists SET metadata_locked = 1 WHERE id = ?",
                rusqlite::params![f.artist_id],
            )
            .unwrap();
        }
        let result = super::run_cache_artist_images(&f.state, &f.library_id_entity(), None).await;
        assert!(result.is_ok());
        // No art directory should have been created since the artist was skipped.
        assert!(!f.dir.join("art").join("artist").exists());
    }

    #[tokio::test]
    async fn cache_artist_images_downloads_from_deezer_match() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = wiremock::MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());

        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/search/artist"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{"id": 99, "name": "Test Artist", "picture_xl": format!("{}/cover.png", server.uri())}]
            })))
            .mount(&server)
            .await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/cover.png"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_bytes(vec![1u8, 2, 3, 4])
                    .insert_header("content-type", "image/png"),
            )
            .mount(&server)
            .await;

        let f = fixture("artist-images-deezer");
        let result = super::run_cache_artist_images(&f.state, &f.library_id_entity(), None).await;
        assert!(result.is_ok());
        assert!(f.dir.join("art").join("artist").join("original").exists());

        let identity = {
            let conn = f.state.db.lock().unwrap();
            boogiebox_db::music::get_artist_external_identity(
                &conn,
                &boogiebox_db::music::coerce_entity_id(&f.artist_id),
            )
            .unwrap()
            .unwrap()
        };
        assert_eq!(identity.deezer_artist_id.as_deref(), Some("99"));

        // Running again should hit the "already cached" branch instead of
        // re-fetching from the provider.
        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
        let result = super::run_cache_artist_images(&f.state, &f.library_id_entity(), None).await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn cache_artist_images_with_no_provider_match_leaves_no_art() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = wiremock::MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/search/artist"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "data": [] })),
            )
            .mount(&server)
            .await;

        let f = fixture("artist-images-nomatch");
        let payload = format!(r#"{{"artistIds":["{}"]}}"#, f.artist_id);
        let result =
            super::run_cache_artist_images(&f.state, &f.library_id_entity(), Some(&payload)).await;
        assert!(result.is_ok());
        assert!(!f.dir.join("art").join("artist").join("original").exists());

        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
    }

    // -- run_cache_album_images ------------------------------------------------

    #[tokio::test]
    async fn cache_album_images_uses_folder_jpg_when_present() {
        let f = fixture("album-images-folder-jpg");
        let folder = f.dir.clone();
        std::fs::write(folder.join("folder.jpg"), vec![9u8, 9, 9]).unwrap();

        let result = super::run_cache_album_images(&f.state, &f.library_id_entity(), None).await;
        assert!(result.is_ok());
        assert!(f.dir.join("art").join("album").join("original").exists());
    }

    #[tokio::test]
    async fn cache_album_images_sweep_visits_most_recently_added_album_first() {
        use super::get_library_entity_ids;

        let f = fixture("album-images-order");
        // `f.album_id` was just inserted with the default `added_at` ('now').
        // Add an older second album/track in the same library.
        let older_album_id = uuid::Uuid::now_v7().to_string();
        let older_track_id = uuid::Uuid::now_v7().to_string();
        {
            let conn = f.state.db.lock().unwrap();
            conn.execute(
                "INSERT INTO albums(id, title, artist_id, added_at) \
                 VALUES (?, 'Older Album', ?, '2020-01-01T00:00:00Z')",
                rusqlite::params![older_album_id, f.artist_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path) \
                 VALUES (?, ?, ?, ?, 'Older Track', ?)",
                rusqlite::params![
                    older_track_id,
                    f.library_id,
                    f.artist_id,
                    older_album_id,
                    f.dir.join("older.mp3").to_string_lossy()
                ],
            )
            .unwrap();
        }

        let ids = get_library_entity_ids(
            &f.state.db,
            "SELECT DISTINCT al.id FROM albums al JOIN tracks t ON t.album_id = al.id \
             WHERE t.library_id=?1 ORDER BY al.added_at DESC",
            f.library_id_entity(),
        )
        .await;

        assert_eq!(
            ids,
            vec![f.album_id.clone(), older_album_id],
            "the more recently added album must sort first"
        );
    }

    #[tokio::test]
    async fn cache_album_images_skips_metadata_locked_album() {
        let f = fixture("album-images-locked");
        {
            let conn = f.state.db.lock().unwrap();
            conn.execute(
                "UPDATE albums SET metadata_locked = 1 WHERE id = ?",
                rusqlite::params![f.album_id],
            )
            .unwrap();
        }
        let result = super::run_cache_album_images(&f.state, &f.library_id_entity(), None).await;
        assert!(result.is_ok());
        assert!(!f.dir.join("art").join("album").exists());
    }

    #[tokio::test]
    async fn cache_album_images_falls_back_to_discogs_when_no_folder_jpg() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = wiremock::MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DISCOGS_API_BASE", server.uri());
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/database/search"))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "results": [{ "cover_image": format!("{}/cover.png", server.uri()) }]
                })),
            )
            .mount(&server)
            .await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/cover.png"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_bytes(vec![1u8, 2, 3])
                    .insert_header("content-type", "image/png"),
            )
            .mount(&server)
            .await;

        let f = fixture("album-images-discogs");
        set_setting(&f, "discogsToken", "tok123");

        let result = super::run_cache_album_images(&f.state, &f.library_id_entity(), None).await;
        assert!(result.is_ok());
        assert!(f.dir.join("art").join("album").join("original").exists());

        std::env::remove_var("BOOGIEBOX_DISCOGS_API_BASE");
    }

    // -- run_enrich_artist_external_ids -------------------------------------------

    #[tokio::test]
    async fn enrich_artist_external_ids_targets_requested_ids() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = wiremock::MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/search/artist"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "data": [] })),
            )
            .mount(&server)
            .await;

        let f = fixture("enrich-targeted");
        let payload = format!(r#"{{"artistIds":["{}"]}}"#, f.artist_id);
        let result = super::run_enrich_artist_external_ids(
            &f.state,
            &boogiebox_db::music::coerce_entity_id("job-1"),
            &f.library_id_entity(),
            Some(&payload),
        )
        .await;
        assert!(result.is_ok());

        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
    }

    #[tokio::test]
    async fn enrich_artist_external_ids_locks_a_pending_merge_master_on_a_provider_hit() {
        // § artist consolidation, §6.5: a merge master with no adoptable
        // identity is left `identity_lock_pending` instead of
        // `metadata_locked`; this lane must flip it to locked once a
        // provider match lands, and leave it pending on a miss.
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = wiremock::MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/search/artist"))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{"id": 42, "name": "Test Artist", "picture_xl": "https://img/test.jpg"}]
            })))
            .mount(&server)
            .await;

        let f = fixture("enrich-pending-merge-hit");
        {
            let conn = f.state.db.lock().unwrap();
            conn.execute(
                "UPDATE artists SET identity_lock_pending = 1 WHERE id = ?1",
                [&f.artist_id],
            )
            .unwrap();
        }

        let payload = format!(r#"{{"artistIds":["{}"]}}"#, f.artist_id);
        let result = super::run_enrich_artist_external_ids(
            &f.state,
            &boogiebox_db::music::coerce_entity_id("job-1"),
            &f.library_id_entity(),
            Some(&payload),
        )
        .await;
        assert!(result.is_ok());

        let (locked, pending): (i64, i64) = {
            let conn = f.state.db.lock().unwrap();
            conn.query_row(
                "SELECT metadata_locked, identity_lock_pending FROM artists WHERE id = ?1",
                [&f.artist_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(locked, 1, "a provider match landed — must lock now");
        assert_eq!(pending, 0);

        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
    }

    #[tokio::test]
    async fn enrich_artist_external_ids_leaves_a_pending_merge_master_unlocked_on_a_miss() {
        // A guaranteed, deterministic miss (never a real network call): the
        // mocked Deezer search returns no results, and no Discogs/Spotify
        // keys are configured, so every provider branch is skipped.
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = wiremock::MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/search/artist"))
            .respond_with(
                wiremock::ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "data": [] })),
            )
            .mount(&server)
            .await;

        let f = fixture("enrich-pending-merge-miss");
        {
            let conn = f.state.db.lock().unwrap();
            conn.execute(
                "UPDATE artists SET identity_lock_pending = 1 WHERE id = ?1",
                [&f.artist_id],
            )
            .unwrap();
        }

        let payload = format!(r#"{{"artistIds":["{}"]}}"#, f.artist_id);
        let result = super::run_enrich_artist_external_ids(
            &f.state,
            &boogiebox_db::music::coerce_entity_id("job-1"),
            &f.library_id_entity(),
            Some(&payload),
        )
        .await;
        assert!(result.is_ok());
        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");

        let (locked, pending): (i64, i64) = {
            let conn = f.state.db.lock().unwrap();
            conn.query_row(
                "SELECT metadata_locked, identity_lock_pending FROM artists WHERE id = ?1",
                [&f.artist_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(locked, 0);
        assert_eq!(
            pending, 1,
            "a miss must leave identity_lock_pending set so the periodic backfill sweep retries"
        );
    }

    #[tokio::test]
    async fn enrich_artist_external_ids_falls_back_to_stale_scan_when_no_payload() {
        let f = fixture("enrich-stale");
        // No provider keys configured at all, so every provider branch is
        // skipped and the job only exercises the stale-artist selection query.
        let result = super::run_enrich_artist_external_ids(
            &f.state,
            &boogiebox_db::music::coerce_entity_id("job-1"),
            &f.library_id_entity(),
            None,
        )
        .await;
        assert!(result.is_ok());
    }

    // -- run_warm_track_lyrics -----------------------------------------------------

    #[tokio::test]
    async fn warm_track_lyrics_skips_unknown_and_already_cached_tracks() {
        let f = fixture("lyrics-skip");
        {
            let conn = f.state.db.lock().unwrap();
            conn.execute(
                "INSERT INTO lyrics_cache(track_id, artist, title, lyrics, source, fetched_at, updated_at) \
                 VALUES (?, 'Test Artist', 'Test Track', 'la', 'lrclib', datetime('now'), datetime('now'))",
                rusqlite::params![f.track_id],
            )
            .unwrap();
        }
        let payload = format!(r#"{{"trackIds":["{}", "does-not-exist"]}}"#, f.track_id);
        // No mock server mounted — proves both the missing-track and
        // already-cached branches short-circuit before any HTTP fetch.
        let result = super::run_warm_track_lyrics(
            &f.state,
            &f.library_id_entity(),
            Some(&payload),
            super::LYRICS_RUN_BUDGET,
        )
        .await;
        assert_eq!(result.unwrap(), super::JobOutcome::Done);
    }

    #[tokio::test]
    async fn warm_track_lyrics_fetches_from_lrclib_then_falls_back_to_lyricsovh() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = wiremock::MockServer::start().await;
        std::env::set_var("BOOGIEBOX_LRCLIB_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_LYRICS_OVH_API_BASE", server.uri());
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path("/api/get"))
            .respond_with(wiremock::ResponseTemplate::new(404))
            .mount(&server)
            .await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .respond_with(
                wiremock::ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "lyrics": "fallback lyrics"
                })),
            )
            .mount(&server)
            .await;

        let f = fixture("lyrics-fallback");
        let result = super::run_warm_track_lyrics(
            &f.state,
            &f.library_id_entity(),
            None,
            super::LYRICS_RUN_BUDGET,
        )
        .await;
        assert_eq!(result.unwrap(), super::JobOutcome::Done);
        let stored: String = {
            let conn = f.state.db.lock().unwrap();
            conn.query_row(
                "SELECT lyrics FROM lyrics_cache WHERE track_id = ?",
                rusqlite::params![f.track_id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(stored, "fallback lyrics");

        std::env::remove_var("BOOGIEBOX_LRCLIB_API_BASE");
        std::env::remove_var("BOOGIEBOX_LYRICS_OVH_API_BASE");
    }

    /// Points both lyrics providers at one mock server that always answers `status`.
    async fn lyrics_server(status: u16) -> wiremock::MockServer {
        let server = wiremock::MockServer::start().await;
        std::env::set_var("BOOGIEBOX_LRCLIB_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_LYRICS_OVH_API_BASE", server.uri());
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .respond_with(wiremock::ResponseTemplate::new(status))
            .mount(&server)
            .await;
        server
    }

    async fn requests(server: &wiremock::MockServer) -> usize {
        server.received_requests().await.unwrap().len()
    }

    fn add_tracks(f: &Fixture, count: usize) {
        let conn = f.state.db.lock().unwrap();
        for n in 0..count {
            conn.execute(
                "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path)
                 VALUES (?1, ?2, ?3, ?4, ?1, ?1)",
                rusqlite::params![format!("extra-{n}"), f.library_id, f.artist_id, f.album_id],
            )
            .unwrap();
        }
    }

    #[tokio::test]
    async fn a_lyrics_run_out_of_time_goes_back_in_the_queue_and_never_asks_a_miss_twice() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = lyrics_server(404).await;
        let f = fixture("lyrics-budget");
        add_tracks(&f, 2);
        let run = |budget| {
            let (state, library) = (f.state.clone(), f.library_id_entity());
            async move {
                super::run_warm_track_lyrics(&state, &library, None, budget)
                    .await
                    .unwrap()
            }
        };

        // No time at all still handles one track per run (two requests: both providers).
        let none = std::time::Duration::ZERO;
        assert_eq!(run(none).await, super::JobOutcome::OutOfTime);
        assert_eq!(requests(&server).await, 2);
        assert_eq!(run(none).await, super::JobOutcome::OutOfTime);
        assert_eq!(run(none).await, super::JobOutcome::Done);
        assert_eq!(requests(&server).await, 6);
        assert_eq!(run(super::LYRICS_RUN_BUDGET).await, super::JobOutcome::Done);
        assert_eq!(requests(&server).await, 6, "misses are not asked again");

        std::env::remove_var("BOOGIEBOX_LRCLIB_API_BASE");
        std::env::remove_var("BOOGIEBOX_LYRICS_OVH_API_BASE");
    }

    #[tokio::test]
    async fn a_lyrics_run_stops_when_the_providers_do_not_answer_and_remembers_no_miss() {
        let _guard = crate::providers::provider_fetch_tests::ENV_LOCK
            .lock()
            .await;
        let server = lyrics_server(503).await;
        let f = fixture("lyrics-outage");
        add_tracks(&f, 20);
        let outcome = super::run_warm_track_lyrics(
            &f.state,
            &f.library_id_entity(),
            None,
            std::time::Duration::ZERO,
        )
        .await
        .unwrap();
        assert_eq!(outcome, super::JobOutcome::Done);
        assert_eq!(
            requests(&server).await,
            2 * super::LYRICS_MAX_FAILURES as usize
        );
        let waiting = {
            let conn = f.state.db.lock().unwrap();
            boogiebox_db::artwork::tracks_needing_lyrics(&conn, &f.library_id_entity()).unwrap()
        };
        assert_eq!(waiting.len(), 21);

        std::env::remove_var("BOOGIEBOX_LRCLIB_API_BASE");
        std::env::remove_var("BOOGIEBOX_LYRICS_OVH_API_BASE");
    }

    #[tokio::test]
    async fn a_long_job_keeps_its_heartbeat_fresh() {
        let f = fixture("job-heartbeat");
        let job_id = boogiebox_db::music::coerce_entity_id("long-job");
        let set_old_heartbeat = |db: &DbPool| {
            db.lock()
                .unwrap()
                .execute(
                    "UPDATE post_scan_jobs SET heartbeat_at=datetime('now', '-5 hours')",
                    [],
                )
                .unwrap()
        };
        f.state
            .db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO post_scan_jobs(id, library_id, job_type, status, started_at)
                 VALUES('long-job', ?, 'cache_album_images', 'running', datetime('now', '-5 hours'))",
                rusqlite::params![f.library_id],
            )
            .unwrap();
        let every = std::time::Duration::from_millis(20);
        let result = super::with_heartbeat(&f.state.db, &job_id, every, async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            set_old_heartbeat(&f.state.db);
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            7
        })
        .await;
        assert_eq!(result, 7);

        let conn = f.state.db.lock().unwrap();
        // A claim recovers stale jobs first; this one is alive, so the lane stays busy.
        assert!(boogiebox_db::jobs::claim_next_post_scan_job(
            &conn,
            boogiebox_db::jobs::PostScanLane::Music
        )
        .unwrap()
        .is_none());
        let status: String = conn
            .query_row("SELECT status FROM post_scan_jobs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(status, "running");
    }

    impl Fixture {
        fn library_id_entity(&self) -> boogiebox_db::music::EntityId {
            boogiebox_db::music::coerce_entity_id(&self.library_id)
        }
    }
}
