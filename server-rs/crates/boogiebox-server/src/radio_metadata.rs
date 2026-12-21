//! Background and on-demand metadata enrichment for Artist Radio
//! (`wip/artist-radio-v2-plan.md` §3).
//!
//! Deliberately its own scheduler rather than a `post_scan` lane: the post-scan
//! lane runs exactly one job at a time, and a whole-library track-tag backfill
//! (hours) would starve artwork caching and every other lane. Like the BPM and
//! waveform sweeps it works in small bounded batches, stands down while a
//! BoogieMix build holds the priority gate, and keeps all of its progress in
//! the database (`track_tag_sync`, `artists.musicbrainz_*`, the provider cache) so a
//! restart resumes instead of starting over.

use crate::{
    mix_priority_gate,
    providers::{
        fetch_listenbrainz_top_recordings, fetch_musicbrainz_artist_tags, is_valid_mbid,
        search_musicbrainz_artist, ArtistMatch, ProviderFetchError,
    },
    tag_taxonomy::to_tag_inputs,
    track_tag_lookup::{look_up, Stop, TrackAnswer, GROUP_TRACKS},
    DbPool,
};
use boogiebox_db::{
    artwork::{get_setting, save_lastfm_cache},
    music::EntityId,
    popularity::{
        list_artists_needing_listenbrainz_popularity, store_listenbrainz_popularity,
        PopularityEntry,
    },
    radio::{
        insert_artist_tags_if_none, list_artists_needing_musicbrainz_id,
        list_artists_needing_musicbrainz_tags, list_track_groups_needing_tags, list_untagged_among,
        replace_track_tags, set_musicbrainz_identity, track_tag_progress, TagCandidate,
        SOURCE_MUSICBRAINZ,
    },
};
use reqwest::Client;
use serde::Serialize;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// Groups of tracks (each one artist's, looked up together) per pass.
const TRACK_GROUP_BATCH: usize = 25;
const ARTIST_BATCH: i64 = 20;
/// MusicBrainz recording tags carry a vote or two each (sampled on the dev library), so every tag counts.
const MIN_MUSICBRAINZ_TRACK_TAG_COUNT: u64 = 1;
const MAX_TRACK_TAGS: usize = 12;
const MB_TAG_CACHE_DAYS: i64 = 30;
const MB_ID_RECHECK_DAYS: i64 = 30;
/// Most tracks a single radio launch will enrich on demand.
pub const LAZY_MAX_TRACKS: usize = 60;
const ERRORS_BEFORE_BACKOFF: usize = 3;
/// MusicBrainz sheds load for everyone at once, so a large share of requests get a 503 even at the paced rate
/// (measured 2026-12-21: half to nearly all of the searches, with `Retry-After: 1`). A throttled request is sent
/// again in its next turn, which `musicbrainz_gate` keeps back as long as `Retry-After` says; only a request
/// throttled this many times in a row counts as a throttled item.
const THROTTLES_BEFORE_BACKOFF: usize = 5;
/// A throttled item is skipped (unstamped, asked again on a later pass) and the step goes on: only this many
/// throttled items in a row back the step off. Measured 2026-12-20, MusicBrainz shed about 70 % of searches
/// ("server is currently busy", `X-RateLimit-Who: global` / `search-shed`, `Retry-After: 1`), so even after its
/// retries one item in three stayed throttled; stopping at the first one ran each step for a couple of items
/// and then waited ten minutes.
const THROTTLED_ITEMS_BEFORE_BACKOFF: usize = 3;

const IDLE_WAIT: Duration = Duration::from_secs(5 * 60);
const BACKOFF_WAIT: Duration = Duration::from_secs(10 * 60);
const GATED_WAIT: Duration = Duration::from_secs(60);

static LAZY_RUNNING: AtomicBool = AtomicBool::new(false);

/// How long ListenBrainz isn't asked for listen counts after it refused the sign-in (or the lack of one).
const REFUSED_WAIT: Duration = Duration::from_secs(6 * 3600);

/// The sign-in ListenBrainz refused, and until when it isn't tried again. Another token ends the wait.
static LISTENBRAINZ_REFUSED: std::sync::Mutex<Option<(Option<String>, std::time::Instant)>> =
    std::sync::Mutex::new(None);

fn listenbrainz_refused(token: &Option<String>) -> bool {
    LISTENBRAINZ_REFUSED
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .is_some_and(|(refused, until)| refused == token && std::time::Instant::now() < *until)
}

fn note_listenbrainz_refusal(token: Option<String>) {
    tracing::info!(
        "ListenBrainz {}; listen counts wait for six hours",
        match token {
            Some(_) => "refused the connected account's token",
            None => "wants a connected ListenBrainz account for song listen counts",
        }
    );
    *LISTENBRAINZ_REFUSED
        .lock()
        .unwrap_or_else(|p| p.into_inner()) =
        Some((token, std::time::Instant::now() + REFUSED_WAIT));
}

fn delay_from_env_or(var: &str, default_ms: u64) -> Duration {
    std::env::var(var)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or(Duration::from_millis(default_ms))
}

/// One MusicBrainz request, sent again while it is throttled ([`THROTTLES_BEFORE_BACKOFF`] times in all; the
/// shared queue spaces them). A throttle is never taken as "nothing found".
pub(crate) async fn with_throttle_retries<T, F, Fut>(
    mut request: F,
) -> Result<T, ProviderFetchError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, ProviderFetchError>>,
{
    let mut attempt = 1;
    loop {
        match request().await {
            Err(ProviderFetchError::RateLimited) if attempt < THROTTLES_BEFORE_BACKOFF => {
                attempt += 1;
            }
            other => return other,
        }
    }
}

/// ListenBrainz asks for at most one request per second per application.
fn listenbrainz_delay() -> Duration {
    delay_from_env_or("BOOGIEBOX_LISTENBRAINZ_DELAY_MS", 1100)
}

/// `radioTrackTagSync` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncMode {
    Off,
    /// Only tracks in a launched radio's candidate pool.
    Lazy,
    /// Lazy plus a whole-library background backfill (the default).
    Full,
}

impl SyncMode {
    pub fn parse(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("off") => SyncMode::Off,
            Some("lazy") => SyncMode::Lazy,
            _ => SyncMode::Full,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataSettings {
    pub mode: SyncMode,
    /// The main metadata switch (see [`keyless_enabled`]).
    pub keyless: bool,
}

/// The main metadata switch (`radioKeylessProviders`, default on). Off: BoogieBox asks none of MusicBrainz,
/// ListenBrainz, Wikipedia/Wikidata or TheAudioDB; answers already saved are still shown.
pub fn keyless_enabled(conn: &rusqlite::Connection) -> bool {
    get_setting(conn, "radioKeylessProviders").is_none_or(|v| v != "false")
}

pub fn read_settings(conn: &rusqlite::Connection) -> MetadataSettings {
    MetadataSettings {
        mode: SyncMode::parse(get_setting(conn, "radioTrackTagSync").as_deref()),
        keyless: keyless_enabled(conn),
    }
}

/// What one scheduler pass achieved, which decides how long to sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Did work; there may be more.
    Progress,
    /// Nothing to do right now.
    Idle,
    /// A provider throttled or failed and nothing got done; wait longer before trying again.
    Backoff,
    /// A BoogieMix build has priority.
    Gated,
}

impl Outcome {
    fn wait(self) -> Duration {
        match self {
            Outcome::Progress => Duration::from_millis(500),
            Outcome::Idle => IDLE_WAIT,
            Outcome::Backoff => BACKOFF_WAIT,
            Outcome::Gated => GATED_WAIT,
        }
    }
}

static WAKE: std::sync::LazyLock<tokio::sync::Notify> =
    std::sync::LazyLock::new(tokio::sync::Notify::new);

/// Ends the scheduler's idle wait early (a scan finished: there may be new albums, artists and tracks). A backoff
/// after throttling is ended too, which is fine: a scan is rare and the next throttle backs off again. Called
/// before the scheduler waits, the next wait ends at once.
pub fn wake() {
    WAKE.notify_one();
}

/// Starts the background enrichment loop.
pub fn start_radio_metadata_scheduler(db: DbPool, http_client: Client, cancel: CancellationToken) {
    tokio::spawn(async move {
        loop {
            let outcome = run_one_pass(&db, &http_client, &cancel).await;
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = tokio::time::sleep(outcome.wait()) => {}
                _ = WAKE.notified() => {}
            }
        }
    });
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

/// One bounded pass: a batch of MusicBrainz artist work, then (when the mode is
/// `full`) ListenBrainz popularity and MusicBrainz track tags, then credits. Album details go first.
pub async fn run_one_pass(db: &DbPool, http: &Client, cancel: &CancellationToken) -> Outcome {
    if cancel.is_cancelled() {
        return Outcome::Idle;
    }
    if mix_priority_gate::is_active() {
        return Outcome::Gated;
    }
    let Some(settings) = blocking(db, read_settings).await else {
        return Outcome::Idle;
    };
    // Album details first (release type, label, year, styles): MusicBrainz, then Discogs/Spotify when set
    // up, in the order `provider_order` gives; each provider checks its own key or the keyless switch. Like
    // the later steps', the album step's own backoff ends only itself.
    let (albums_done, stop) = crate::album_details::run_batch(db, http, cancel).await;
    let mut backed_off = false;
    if let Some(outcome) = settle(stop, &mut backed_off) {
        return outcome;
    }
    run_other_steps(db, http, cancel, &settings, albums_done > 0, backed_off).await
}

/// Folds one step's stop into the pass: a backoff is remembered and the later steps still run; anything else
/// (cancelled, a BoogieMix build has priority) ends the pass.
fn settle(stop: Option<Outcome>, backed_off: &mut bool) -> Option<Outcome> {
    match stop {
        Some(Outcome::Backoff) => {
            *backed_off = true;
            None
        }
        other => other,
    }
}

/// The steps after album details: MusicBrainz artist ids and artist tags, ListenBrainz popularity and
/// MusicBrainz track tags (mode `full`), then credits. A step that backs off ends only itself: the later steps
/// still run (the MusicBrainz ones paced by the shared queue). The pass as a whole backs off only when no step
/// got anything done: with MusicBrainz shedding load nearly every pass has a step that backs off, and waiting
/// ten minutes each time left the scheduler idle 58 % of the time (production, 2026-12-21).
/// `progressed` and `backed_off` carry over from the album step.
async fn run_other_steps(
    db: &DbPool,
    http: &Client,
    cancel: &CancellationToken,
    settings: &MetadataSettings,
    mut progressed: bool,
    mut backed_off: bool,
) -> Outcome {
    if settings.keyless {
        let (done, stop) = run_musicbrainz_artist_ids(db, http, cancel).await;
        progressed |= done > 0;
        if let Some(outcome) = settle(stop, &mut backed_off) {
            return outcome;
        }
        let (done, stop) = run_musicbrainz_artist_tags(db, http, cancel).await;
        progressed |= done > 0;
        if let Some(outcome) = settle(stop, &mut backed_off) {
            return outcome;
        }
    }

    // Popularity for the "Popular" pill from ListenBrainz (signed in with the connected ListenBrainz account,
    // which it wants for most artists), for artists with a MusicBrainz id.
    if settings.keyless && settings.mode == SyncMode::Full {
        let artists = blocking(db, |conn| {
            list_artists_needing_listenbrainz_popularity(conn, ARTIST_BATCH)
        })
        .await
        .and_then(Result::ok)
        .unwrap_or_default();
        if !artists.is_empty() {
            let (done, stop) = process_listenbrainz_popularity(db, http, &artists, cancel).await;
            progressed |= done > 0;
            if let Some(outcome) = settle(stop, &mut backed_off) {
                return outcome;
            }
        }
    }

    // Track tags from MusicBrainz (no key), several songs of an artist per search.
    if settings.keyless && settings.mode == SyncMode::Full {
        let groups = blocking(db, |conn| {
            list_track_groups_needing_tags(
                conn,
                SOURCE_MUSICBRAINZ,
                TRACK_GROUP_BATCH,
                GROUP_TRACKS,
            )
        })
        .await
        .and_then(Result::ok)
        .unwrap_or_default();
        if !groups.is_empty() {
            let (done, stop) = process_musicbrainz_track_tags(db, http, &groups, cancel).await;
            progressed |= done > 0;
            if let Some(outcome) = settle(stop, &mut backed_off) {
                return outcome;
            }
        }
    }

    // Multi-artist credits from MusicBrainz recordings (library settings decide which tracks).
    if settings.keyless {
        let (done, stop) = crate::credit_lookup::run_batch(db, http, cancel).await;
        progressed |= done > 0;
        if let Some(outcome) = settle(stop, &mut backed_off) {
            return outcome;
        }
    }

    // Multi-artist credits from Discogs tracklists (libraries opt in; needs the Discogs token).
    let (done, stop) = crate::credit_lookup::run_discogs_batch(db, http, cancel).await;
    progressed |= done > 0;
    if let Some(outcome) = settle(stop, &mut backed_off) {
        return outcome;
    }

    if progressed {
        Outcome::Progress
    } else if backed_off {
        Outcome::Backoff
    } else {
        Outcome::Idle
    }
}

/// Why a step stops early, checked before each request: cancelled, or a BoogieMix build has priority.
pub(crate) fn interrupted(cancel: &CancellationToken) -> Option<Outcome> {
    if cancel.is_cancelled() {
        Some(Outcome::Idle)
    } else if mix_priority_gate::is_active() {
        Some(Outcome::Gated)
    } else {
        None
    }
}

/// Throttled items in a row within one step (see [`THROTTLED_ITEMS_BEFORE_BACKOFF`]).
#[derive(Debug, Default)]
pub(crate) struct ThrottledItems {
    in_a_row: usize,
    any: bool,
}

impl ThrottledItems {
    /// An item stayed throttled after its retries: skip it, or back the step off after enough in a row.
    pub(crate) fn hit(&mut self) -> Option<Outcome> {
        self.in_a_row += 1;
        self.any = true;
        (self.in_a_row >= THROTTLED_ITEMS_BEFORE_BACKOFF).then_some(Outcome::Backoff)
    }

    /// The provider answered.
    pub(crate) fn clear(&mut self) {
        self.in_a_row = 0;
    }

    /// At the end of a batch: back off when nothing got through and something was throttled.
    pub(crate) fn finish(&self, done: usize) -> Option<Outcome> {
        (done == 0 && self.any).then_some(Outcome::Backoff)
    }
}

/// Counts a failed request (not a throttle): the item stays unstamped and is asked again on a later pass, and
/// only [`ERRORS_BEFORE_BACKOFF`] failures in one batch back the step off, so one bad item can't stall the rest.
fn note_failure(errors: &mut usize, what: &str, error: &ProviderFetchError) -> Option<Outcome> {
    tracing::debug!("radio metadata: {what} failed: {error}");
    *errors += 1;
    (*errors >= ERRORS_BEFORE_BACKOFF).then_some(Outcome::Backoff)
}

/// Resolves MusicBrainz ids for a batch of artists lacking one. Returns how many artists were checked and, when
/// the step stopped early, why.
async fn run_musicbrainz_artist_ids(
    db: &DbPool,
    http: &Client,
    cancel: &CancellationToken,
) -> (usize, Option<Outcome>) {
    let needing_id = blocking(db, |conn| {
        list_artists_needing_musicbrainz_id(conn, MB_ID_RECHECK_DAYS, ARTIST_BATCH)
    })
    .await
    .and_then(Result::ok)
    .unwrap_or_default();
    let (mut done, mut errors, mut throttled) = (0, 0, ThrottledItems::default());
    for (artist_id, name, lastfm_mbid) in needing_id {
        if let Some(outcome) = interrupted(cancel) {
            return (done, Some(outcome));
        }
        // Last.fm's mbid is already a MusicBrainz id — no network needed.
        let resolved = match lastfm_mbid.filter(|m| is_valid_mbid(m)) {
            Some(id) => Ok(Some(ArtistMatch { id, tags: None })),
            None => with_throttle_retries(|| search_musicbrainz_artist(http, &name)).await,
        };
        if !matches!(resolved, Err(ProviderFetchError::RateLimited)) {
            throttled.clear();
        }
        match resolved {
            Ok(resolved) => {
                blocking(db, move |conn| {
                    let id = resolved.as_ref().map(|found| found.id.as_str());
                    let _ = set_musicbrainz_identity(conn, &artist_id, id);
                    // The search listed the artist's tags too: no lookup of their own needed.
                    if let Some(tags) = resolved.as_ref().and_then(|found| found.tags.as_ref()) {
                        store_artist_tags(conn, &artist_id, tags);
                    }
                })
                .await;
                done += 1;
            }
            Err(ProviderFetchError::RateLimited) => {
                if let Some(outcome) = throttled.hit() {
                    return (done, Some(outcome));
                }
            }
            Err(error) => {
                if let Some(outcome) =
                    note_failure(&mut errors, "MusicBrainz artist search", &error)
                {
                    return (done, Some(outcome));
                }
            }
        }
    }
    (done, throttled.finish(done))
}

/// Stores an artist's MusicBrainz tags unless it has tags already, and remembers that they were asked for.
fn store_artist_tags(conn: &rusqlite::Connection, artist_id: &EntityId, raw: &[(String, u64)]) {
    // MusicBrainz votes are small integers: keep tags with at least a
    // fifth of the leading tag's votes.
    let tags = to_tag_inputs(raw, 1, 0.2, 12, &[]);
    let _ = insert_artist_tags_if_none(conn, artist_id, &tags);
    // Cached even when empty: the cache entry is the "checked" marker.
    let cached = serde_json::to_string(raw).unwrap_or_else(|_| "[]".to_owned());
    let cache_key = format!("mb-artist-tags:{}", artist_id);
    save_lastfm_cache(conn, &cache_key, &cached, MB_TAG_CACHE_DAYS);
}

/// Fills artists that have a MusicBrainz id but no tags at all from MusicBrainz's genres/tags. Returns how many
/// artists were checked and, when the step stopped early, why.
async fn run_musicbrainz_artist_tags(
    db: &DbPool,
    http: &Client,
    cancel: &CancellationToken,
) -> (usize, Option<Outcome>) {
    let needing_tags = blocking(db, |conn| {
        list_artists_needing_musicbrainz_tags(conn, ARTIST_BATCH)
    })
    .await
    .and_then(Result::ok)
    .unwrap_or_default();
    let (mut done, mut errors, mut throttled) = (0, 0, ThrottledItems::default());
    for (artist_id, mbid) in needing_tags {
        if let Some(outcome) = interrupted(cancel) {
            return (done, Some(outcome));
        }
        let fetched = with_throttle_retries(|| fetch_musicbrainz_artist_tags(http, &mbid)).await;
        if !matches!(fetched, Err(ProviderFetchError::RateLimited)) {
            throttled.clear();
        }
        let raw = match fetched {
            Ok(raw) => raw,
            Err(ProviderFetchError::RateLimited) => {
                if let Some(outcome) = throttled.hit() {
                    return (done, Some(outcome));
                }
                continue;
            }
            Err(error) => {
                if let Some(outcome) = note_failure(&mut errors, "MusicBrainz artist tags", &error)
                {
                    return (done, Some(outcome));
                }
                continue;
            }
        };
        blocking(db, move |conn| store_artist_tags(conn, &artist_id, &raw)).await;
        done += 1;
    }
    (done, throttled.finish(done))
}

/// MusicBrainz tags for groups of tracks, each group one artist's (see [`crate::track_tag_lookup`]). A
/// recording id found on the way is kept on its track. Returns how many tracks were checked and, when the step
/// stopped early, why.
async fn process_musicbrainz_track_tags(
    db: &DbPool,
    http: &Client,
    groups: &[Vec<TagCandidate>],
    cancel: &CancellationToken,
) -> (usize, Option<Outcome>) {
    let (mut done, mut errors, mut throttled) = (0, 0, ThrottledItems::default());
    for group in groups {
        let ids: Vec<EntityId> = group.iter().map(|c| c.track_id.clone()).collect();
        let known = blocking(db, move |conn| known_recordings(conn, &ids))
            .await
            .unwrap_or_default();
        let (answers, stop) = look_up(http, group, &known, cancel).await;
        let answered: Vec<(TagCandidate, TrackAnswer)> = group
            .iter()
            .cloned()
            .zip(answers)
            .filter_map(|(candidate, answer)| Some((candidate, answer?)))
            .collect();
        if !answered.is_empty() || stop != Some(Stop::Throttled) {
            throttled.clear();
        }
        done += answered.len();
        blocking(db, move |conn| {
            for (candidate, answer) in &answered {
                if let Err(error) = store_track_answer(conn, candidate, answer) {
                    tracing::warn!("radio metadata: could not store track tags: {error}");
                }
            }
        })
        .await;
        // Tracks left without an answer are never stamped as "no tags": a later pass asks for them again.
        let stop = match stop {
            None => None,
            Some(Stop::Interrupted(outcome)) => Some(outcome),
            Some(Stop::Throttled) => throttled.hit(),
            Some(Stop::Failed(error)) => {
                note_failure(&mut errors, "MusicBrainz track tags", &error)
            }
        };
        if stop.is_some() {
            return (done, stop);
        }
    }
    (done, throttled.finish(done))
}

/// The MusicBrainz recording id each track already has.
fn known_recordings(conn: &rusqlite::Connection, tracks: &[EntityId]) -> Vec<Option<String>> {
    tracks
        .iter()
        .map(|id| {
            conn.query_row(
                "SELECT musicbrainz_recording_id FROM tracks WHERE id = ?1",
                [id],
                |row| row.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
            .filter(|id| is_valid_mbid(id))
            .map(|id| id.to_ascii_lowercase())
        })
        .collect()
}

fn store_track_answer(
    conn: &rusqlite::Connection,
    candidate: &TagCandidate,
    answer: &TrackAnswer,
) -> rusqlite::Result<()> {
    if let Some(id) = &answer.recording_id {
        conn.execute(
            "UPDATE tracks SET musicbrainz_recording_id = ?1, musicbrainz_recording_source = 'search'
             WHERE id = ?2 AND musicbrainz_recording_id IS NULL",
            rusqlite::params![id, candidate.track_id],
        )?;
    }
    let tags = to_tag_inputs(
        &answer.tags,
        MIN_MUSICBRAINZ_TRACK_TAG_COUNT,
        0.0,
        MAX_TRACK_TAGS,
        &[candidate.artist.as_str(), candidate.title.as_str()],
    );
    replace_track_tags(conn, &candidate.track_id, SOURCE_MUSICBRAINZ, &tags)
}

/// Tracks grouped by artist, in the order the artists first appear, [`GROUP_TRACKS`] per group at most.
fn group_by_artist(candidates: Vec<TagCandidate>) -> Vec<Vec<TagCandidate>> {
    let mut groups: Vec<Vec<TagCandidate>> = Vec::new();
    for candidate in candidates {
        match groups
            .iter_mut()
            .find(|group| group.len() < GROUP_TRACKS && group[0].artist == candidate.artist)
        {
            Some(group) => group.push(candidate),
            None => groups.push(vec![candidate]),
        }
    }
    groups
}

/// ListenBrainz listen counts for a batch of artists (`(artist id, MusicBrainz id)`), one request per artist.
async fn process_listenbrainz_popularity(
    db: &DbPool,
    http: &Client,
    artists: &[(EntityId, String)],
    cancel: &CancellationToken,
) -> (usize, Option<Outcome>) {
    let mut done = 0;
    let mut errors = 0;
    let token = crate::scrobbling::listenbrainz_token(db).await;
    if listenbrainz_refused(&token) {
        return (0, None);
    }
    for (artist_id, mbid) in artists {
        if cancel.is_cancelled() {
            return (done, Some(Outcome::Idle));
        }
        if mix_priority_gate::is_active() {
            return (done, Some(Outcome::Gated));
        }
        match fetch_listenbrainz_top_recordings(http, mbid, token.as_deref()).await {
            Ok(songs) => {
                let entries: Vec<PopularityEntry> = songs
                    .into_iter()
                    .filter_map(|song| {
                        Some(PopularityEntry {
                            title: song.name,
                            scrobbles: song.listens?,
                            listeners: None,
                            recording_mbid: song.recording_mbid,
                        })
                    })
                    .collect();
                let artist_id = artist_id.clone();
                blocking(db, move |conn| {
                    store_listenbrainz_popularity(conn, &artist_id, &entries)
                })
                .await;
                done += 1;
            }
            // Never recorded as "no data": the next pass retries the artist.
            Err(ProviderFetchError::RateLimited) => return (done, Some(Outcome::Backoff)),
            Err(ProviderFetchError::Refused) => {
                note_listenbrainz_refusal(token);
                return (done, None);
            }
            Err(error) => {
                tracing::debug!("radio metadata: ListenBrainz popularity failed: {error}");
                errors += 1;
                if errors >= ERRORS_BEFORE_BACKOFF {
                    return (done, Some(Outcome::Backoff));
                }
            }
        }
        tokio::time::sleep(listenbrainz_delay()).await;
    }
    (done, None)
}

struct LazyGuard;

impl Drop for LazyGuard {
    fn drop(&mut self) {
        LAZY_RUNNING.store(false, Ordering::SeqCst);
    }
}

/// Radio-launch path: enriches up to [`LAZY_MAX_TRACKS`] of the candidate
/// tracks with MusicBrainz track tags in the background (never blocks the
/// request). No-op when the mode is `off`, MusicBrainz is turned off, or a lazy
/// fetch is already running.
pub fn spawn_lazy_tag_fetch(db: DbPool, http_client: Client, track_ids: Vec<EntityId>) {
    if track_ids.is_empty()
        || LAZY_RUNNING
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
    {
        return;
    }
    tokio::spawn(async move {
        let _guard = LazyGuard;
        run_lazy_tag_fetch(&db, &http_client, &track_ids).await;
    });
}

async fn run_lazy_tag_fetch(db: &DbPool, http: &Client, track_ids: &[EntityId]) -> usize {
    let Some(settings) = blocking(db, read_settings).await else {
        return 0;
    };
    if settings.mode == SyncMode::Off || !settings.keyless {
        return 0;
    }
    let ids = track_ids.to_vec();
    let candidates = blocking(db, move |conn| {
        list_untagged_among(conn, SOURCE_MUSICBRAINZ, &ids, LAZY_MAX_TRACKS)
    })
    .await
    .and_then(Result::ok)
    .unwrap_or_default();
    let cancel = CancellationToken::new();
    process_musicbrainz_track_tags(db, http, &group_by_artist(candidates), &cancel)
        .await
        .0
}

/// Progress/coverage shown in Settings.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RadioMetadataStatus {
    pub mode: SyncMode,
    pub keyless_enabled: bool,
    pub tracks_checked: i64,
    pub tracks_total: i64,
    pub artists_tagged: i64,
    pub artists_total: i64,
    /// Recordings whose MusicBrainz credits were fetched, of those the library settings ask for.
    pub credit_recordings_checked: i64,
    pub credit_recordings_total: i64,
    /// Albums looked up on Discogs for credits, of those the library settings ask for.
    pub credit_albums_checked: i64,
    pub credit_albums_total: i64,
    /// Albums whose details (release type, label, styles) were looked up, of those that can be.
    pub album_details_checked: i64,
    pub album_details_total: i64,
}

pub fn radio_metadata_status(conn: &rusqlite::Connection) -> rusqlite::Result<RadioMetadataStatus> {
    let settings = read_settings(conn);
    let (tracks_checked, tracks_total) = track_tag_progress(conn, SOURCE_MUSICBRAINZ)?;
    let (credit_recordings_checked, credit_recordings_total) =
        boogiebox_db::credits::provider::credit_lookup_progress(conn)?;
    let (credit_albums_checked, credit_albums_total) =
        boogiebox_db::credits::discogs::discogs_credit_progress(conn)?;
    let (album_details_checked, album_details_total) =
        boogiebox_db::album_details::album_details_progress(conn)?;
    let artists_total: i64 = conn.query_row(
        "SELECT COUNT(*) FROM artists ar WHERE EXISTS (SELECT 1 FROM tracks t WHERE t.artist_id = ar.id)",
        [],
        |row| row.get(0),
    )?;
    let artists_tagged: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT s.artist_id) FROM artist_styles s
         JOIN artists ar ON ar.id = s.artist_id",
        [],
        |row| row.get(0),
    )?;
    Ok(RadioMetadataStatus {
        mode: settings.mode,
        keyless_enabled: settings.keyless,
        tracks_checked,
        tracks_total,
        artists_tagged,
        artists_total,
        credit_recordings_checked,
        credit_recordings_total,
        credit_albums_checked,
        credit_albums_total,
        album_details_checked,
        album_details_total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::provider_fetch_tests::ENV_LOCK;
    use boogiebox_db::init_db;
    use rusqlite::params;
    use std::{
        sync::{Arc, Mutex},
        time::SystemTime,
    };
    use wiremock::{
        matchers::{method, path, query_param},
        Mock, MockServer, ResponseTemplate,
    };

    const MBID: &str = "10adbe5e-a2c0-4bf3-8249-2b4cbf6e6ca8";

    fn temp_db() -> DbPool {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("radio-metadata-test-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        Arc::new(Mutex::new(init_db(&dir).unwrap().connection))
    }

    fn set_setting(db: &DbPool, key: &str, value: &str) {
        db.lock()
            .unwrap()
            .execute(
                "INSERT INTO settings(key, value, updated_at) VALUES(?1, ?2, datetime('now'))
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![key, value],
            )
            .unwrap();
    }

    /// Seeds one artist with one track; returns `(artist_id, track_id)`.
    fn seed(db: &DbPool, artist: &str, title: &str) -> (String, String) {
        let conn = db.lock().unwrap();
        conn.execute(
            "INSERT INTO libraries(id, path, name) VALUES ('lib', '/music', 'Lib')
             ON CONFLICT(path) DO NOTHING",
            [],
        )
        .unwrap();
        let artist_id = format!("artist-{artist}");
        conn.execute(
            "INSERT OR IGNORE INTO artists(id, name) VALUES(?1, ?2)",
            params![artist_id, artist],
        )
        .unwrap();
        let track_id = format!("track-{artist}-{title}");
        conn.execute(
            "INSERT INTO tracks(id, library_id, artist_id, title, file_path)
             VALUES(?1, 'lib', ?2, ?3, ?4)",
            params![track_id, artist_id, title, format!("/music/{track_id}.mp3")],
        )
        .unwrap();
        (artist_id, track_id)
    }

    fn fast_delays() {
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_DELAY_MS", "0");
        std::env::set_var("BOOGIEBOX_LISTENBRAINZ_DELAY_MS", "0");
        // Nothing here may reach the real ListenBrainz or MusicBrainz; tests that want them point these at
        // their mock after this.
        std::env::set_var("BOOGIEBOX_LISTENBRAINZ_API_BASE", "http://127.0.0.1:9");
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", "http://127.0.0.1:9");
    }

    fn quiet_musicbrainz(db: &DbPool) {
        set_setting(db, "radioKeylessProviders", "false");
    }

    #[test]
    fn sync_mode_parses_with_full_as_the_default() {
        assert_eq!(SyncMode::parse(Some("off")), SyncMode::Off);
        assert_eq!(SyncMode::parse(Some(" lazy ")), SyncMode::Lazy);
        assert_eq!(SyncMode::parse(Some("full")), SyncMode::Full);
        assert_eq!(SyncMode::parse(Some("bogus")), SyncMode::Full);
        assert_eq!(SyncMode::parse(None), SyncMode::Full);
        assert!(Outcome::Backoff.wait() > Outcome::Idle.wait());
        assert!(Outcome::Progress.wait() < Outcome::Gated.wait());
    }

    #[test]
    fn settings_default_to_full_with_keyless_providers_on() {
        let db = temp_db();
        let conn = db.lock().unwrap();
        let s = read_settings(&conn);
        assert_eq!(s.mode, SyncMode::Full);
        assert!(s.keyless);
    }

    fn scrobbles(db: &DbPool, track_id: &str) -> Option<i64> {
        db.lock()
            .unwrap()
            .query_row(
                "SELECT scrobbles FROM track_popularity WHERE track_id = ?1",
                [track_id],
                |r| r.get(0),
            )
            .ok()
    }

    #[tokio::test]
    async fn lazy_and_off_modes_skip_the_background_backfill() {
        let _env = ENV_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        fast_delays();
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let rec = "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56";
        Mock::given(method("GET"))
            .and(path(format!("/recording/{rec}")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    serde_json::json!({ "tags": [{ "name": "ambient", "count": 2 }] }),
                ),
            )
            .mount(&server)
            .await;
        let db = temp_db();
        let (artist, track) = seed(&db, "Artist", "Song");
        {
            // The artist is done with MusicBrainz, so only track tags would call it.
            let conn = db.lock().unwrap();
            conn.execute(
                "UPDATE artists SET musicbrainz_artist_id = ?1, musicbrainz_identity_checked_at = datetime('now')",
                [MBID],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO artist_styles(artist_id, style, kind, weight) VALUES (?1, 'ambient', 'genre', 1.0)",
                [&artist],
            )
            .unwrap();
            conn.execute(
                "UPDATE tracks SET musicbrainz_recording_id = ?1 WHERE id = ?2",
                params![rec, track],
            )
            .unwrap();
        }

        for mode in ["lazy", "off"] {
            set_setting(&db, "radioTrackTagSync", mode);
            assert_eq!(
                run_one_pass(&db, &Client::new(), &CancellationToken::new()).await,
                Outcome::Idle,
                "{mode}"
            );
        }
        assert!(server.received_requests().await.unwrap().is_empty());

        // Off, or with MusicBrainz turned off, the radio-start path does nothing...
        let id = EntityId::Str(track.clone());
        assert_eq!(
            run_lazy_tag_fetch(&db, &Client::new(), std::slice::from_ref(&id)).await,
            0
        );
        set_setting(&db, "radioTrackTagSync", "lazy");
        quiet_musicbrainz(&db);
        assert_eq!(
            run_lazy_tag_fetch(&db, &Client::new(), std::slice::from_ref(&id)).await,
            0
        );
        assert!(server.received_requests().await.unwrap().is_empty());
        // ...in `lazy` it tags the launched radio's tracks from MusicBrainz, once.
        set_setting(&db, "radioKeylessProviders", "true");
        assert_eq!(
            run_lazy_tag_fetch(&db, &Client::new(), std::slice::from_ref(&id)).await,
            1
        );
        assert_eq!(run_lazy_tag_fetch(&db, &Client::new(), &[id]).await, 0);
        let status = radio_metadata_status(&db.lock().unwrap()).unwrap();
        assert_eq!((status.tracks_checked, status.tracks_total), (1, 1));
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }

    /// Asks the real MusicBrainz for 50 seconds and prints the pace. Give it a copy of a data folder:
    /// `BOOGIEBOX_TAG_HARNESS_DIR=... cargo test -p boogiebox-server real_library_track_tag_pace -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "asks the real MusicBrainz; needs a copy of a library"]
    async fn real_library_track_tag_pace() {
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_DELAY_MS", "1100");
        let dir = std::env::var("BOOGIEBOX_TAG_HARNESS_DIR").expect("a copy of a data folder");
        let conn = init_db(std::path::Path::new(&dir)).unwrap().connection;
        conn.execute("DELETE FROM track_tag_sync", []).unwrap();
        let groups =
            list_track_groups_needing_tags(&conn, SOURCE_MUSICBRAINZ, 200, GROUP_TRACKS).unwrap();
        let db = Arc::new(Mutex::new(conn));
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(50)).await;
            stop.cancel();
        });
        let start = std::time::Instant::now();
        let result = process_musicbrainz_track_tags(&db, &Client::new(), &groups, &cancel).await;
        let tagged: i64 = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM track_tag_sync WHERE status = 'ok'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        println!("{result:?}, {tagged} with tags, in {:?}", start.elapsed());
    }

    #[tokio::test]
    async fn listen_counts_are_asked_for_with_the_connected_accounts_token() {
        use boogiebox_db::scrobble::{upsert_account, ScrobbleService};
        let _env = ENV_LOCK.lock().await;
        fast_delays();
        *LISTENBRAINZ_REFUSED.lock().unwrap() = None;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_LISTENBRAINZ_API_BASE", server.uri());
        // Signed in it answers; anyone else is refused.
        Mock::given(method("GET"))
            .and(wiremock::matchers::header(
                "Authorization",
                "Token lb-token-1234",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                { "recording_name": "Teardrop", "total_listen_count": 900 }
            ])))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(401))
            .with_priority(9)
            .expect(1)
            .mount(&server)
            .await;
        let db = temp_db();
        let (artist, track) = seed(&db, "Massive Attack", "Teardrop");
        let artists = vec![(EntityId::Str(artist), MBID.to_owned()); 2];
        let (http, cancel) = (Client::new(), CancellationToken::new());
        for _ in 0..2 {
            assert_eq!(
                process_listenbrainz_popularity(&db, &http, &artists, &cancel).await,
                (0, None),
                "refused once, then not asked again"
            );
        }
        {
            let conn = db.lock().unwrap();
            let dir = std::path::Path::new(conn.path().unwrap())
                .parent()
                .unwrap()
                .to_path_buf();
            let (key, _) = crate::subsonic::crypto::load_or_create_key(&dir).unwrap();
            let service = ScrobbleService::ListenBrainz;
            let (enc, nonce) =
                crate::scrobbling::seal(&key, "u1", service, "lb-token-1234").unwrap();
            conn.execute("INSERT INTO users(id, username) VALUES ('u1', 'alice')", [])
                .unwrap();
            upsert_account(&conn, "u1", service, &enc, &nonce, None).unwrap();
        }
        let connected = process_listenbrainz_popularity(&db, &http, &artists[..1], &cancel).await;
        std::env::remove_var("BOOGIEBOX_LISTENBRAINZ_API_BASE");
        *LISTENBRAINZ_REFUSED.lock().unwrap() = None;
        assert_eq!(connected, (1, None), "connecting an account ends the wait");
        assert_eq!(scrobbles(&db, &track), Some(900));
    }

    #[test]
    fn lazy_tracks_are_grouped_by_artist_in_small_groups() {
        let candidate = |artist: &str, n: usize| TagCandidate {
            track_id: EntityId::Int(n as i64),
            artist_id: None,
            artist: artist.to_owned(),
            title: format!("Song {n}"),
        };
        let mut tracks = vec![candidate("A", 0), candidate("B", 1)];
        tracks.extend((2..13).map(|n| candidate("A", n)));
        let groups = group_by_artist(tracks);
        let sizes: Vec<_> = groups
            .iter()
            .map(|g| (g[0].artist.as_str(), g.len()))
            .collect();
        assert_eq!(sizes, vec![("A", GROUP_TRACKS), ("B", 1), ("A", 2)]);
    }

    #[tokio::test]
    async fn an_artist_search_that_lists_tags_saves_the_tag_lookup() {
        let _env = ENV_LOCK.lock().await;
        fast_delays();
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        Mock::given(method("GET"))
            .and(path("/artist/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": [{ "id": MBID, "name": "Massive Attack", "score": 100,
                              "tags": [{ "name": "trip-hop", "count": 6 }, { "name": "rock", "count": 0 }] }]
            })))
            .expect(1)
            .mount(&server)
            .await;
        let db = temp_db();
        let (artist, _) = seed(&db, "Massive Attack", "Teardrop");
        let cancel = CancellationToken::new();
        assert_eq!(
            run_musicbrainz_artist_ids(&db, &Client::new(), &cancel).await,
            (1, None)
        );
        assert_eq!(
            run_musicbrainz_artist_tags(&db, &Client::new(), &cancel).await,
            (0, None),
            "nothing left to look up"
        );
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        let styles: i64 = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM artist_styles WHERE artist_id = ?1",
                [&artist],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(styles, 1);
    }

    #[tokio::test]
    async fn spawn_lazy_tag_fetch_is_single_flight_and_ignores_empty_input() {
        let db = temp_db();
        spawn_lazy_tag_fetch(db.clone(), Client::new(), Vec::new());
        assert!(!LAZY_RUNNING.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_finished_scan_ends_the_idle_wait() {
        let waiter = tokio::spawn(async {
            tokio::select! {
                _ = tokio::time::sleep(IDLE_WAIT) => false,
                _ = WAKE.notified() => true,
            }
        });
        wake();
        let woke = tokio::time::timeout(std::time::Duration::from_secs(5), waiter)
            .await
            .expect("woken well before the idle wait ends")
            .unwrap();
        assert!(woke);
    }

    #[tokio::test]
    async fn a_mix_build_gates_the_pass() {
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        let db = temp_db();
        let guard = crate::mix_priority_gate::PriorityAnalysisGuard::acquire();
        assert_eq!(
            run_one_pass(&db, &Client::new(), &CancellationToken::new()).await,
            Outcome::Gated
        );
        drop(guard);
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        assert_eq!(
            run_one_pass(&db, &Client::new(), &cancelled).await,
            Outcome::Idle
        );
    }

    #[tokio::test]
    async fn musicbrainz_pass_resolves_ids_fills_untagged_artists_and_caches_the_check() {
        let _env = ENV_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        fast_delays();
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        Mock::given(method("GET"))
            .and(path("/artist/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": [{ "id": MBID, "name": "Massive Attack", "score": 100 }]
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/artist/{MBID}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "tags": [
                    { "name": "downtempo", "count": 12 },
                    { "name": "chillout", "count": 6 },
                    { "name": "british", "count": 1 }
                ]
            })))
            .mount(&server)
            .await;

        let db = temp_db();
        set_setting(&db, "radioTrackTagSync", "off"); // MB artist work runs whatever the track-tag mode
        let (artist_id, _) = seed(&db, "Massive Attack", "Teardrop");
        // Already has a Last.fm mbid → resolved without a search call.
        let (with_lfm, _) = seed(&db, "Portishead", "Roads");
        db.lock()
            .unwrap()
            .execute(
                "UPDATE artists SET lastfm_mbid='8f6bd1e4-fbe1-4f50-aa9b-94c450ec0f11' WHERE id=?1",
                [&with_lfm],
            )
            .unwrap();

        let cancel = CancellationToken::new();
        // Pass 1 resolves ids for both artists and fetches tags for the artist
        // that had no tags; the Portishead tag fetch has no mock, so it 404s → empty.
        assert_eq!(
            run_one_pass(&db, &Client::new(), &cancel).await,
            Outcome::Progress
        );

        {
            let conn = db.lock().unwrap();
            let mbid: Option<String> = conn
                .query_row(
                    "SELECT musicbrainz_artist_id FROM artists WHERE id=?1",
                    [&artist_id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(mbid.as_deref(), Some(MBID));
            let mbid: Option<String> = conn
                .query_row(
                    "SELECT musicbrainz_artist_id FROM artists WHERE id=?1",
                    [&with_lfm],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                mbid.as_deref(),
                Some("8f6bd1e4-fbe1-4f50-aa9b-94c450ec0f11")
            );
            let styles: Vec<(String, Option<String>)> = conn
            .prepare(
                "SELECT style, bucket FROM artist_styles WHERE artist_id=?1 ORDER BY weight DESC",
            )
            .unwrap()
            .query_map([&artist_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
            assert_eq!(
                styles,
                vec![
                    ("downtempo".to_owned(), None),
                    ("chillout".to_owned(), Some("chill".to_owned())),
                ]
            );
            let cached: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM lastfm_cache WHERE cache_key LIKE 'mb-artist-tags:%'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(cached, 2, "even the empty check is cached");
        }

        // Nothing left: idle.
        assert_eq!(
            run_one_pass(&db, &Client::new(), &cancel).await,
            Outcome::Idle
        );
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }

    #[tokio::test]
    async fn listenbrainz_listen_counts_replace_last_fm_counts_by_recording_then_title() {
        let _env = ENV_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        fast_delays();
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_LISTENBRAINZ_API_BASE", server.uri());
        // Keyless MusicBrainz calls find nothing new (the artist already has its id).
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let rec = "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56";
        Mock::given(method("GET"))
            .and(path(format!("/1/popularity/top-recordings-for-artist/{MBID}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                { "recording_mbid": rec, "recording_name": "Retitled On The Release", "total_listen_count": 900 },
                { "recording_mbid": "0383dadf-2a4e-4d10-a46a-e9e041da8eb3", "recording_name": "Angel", "total_listen_count": 300 },
                { "recording_name": "Never Played", "total_listen_count": 0 }
            ])))
            .expect(1)
            .mount(&server)
            .await;
        let db = temp_db();
        let (_, teardrop) = seed(&db, "Massive Attack", "Teardrop");
        let (_, angel) = seed(&db, "Massive Attack", "Angel (2012 Remaster)");
        let (_, other) = seed(&db, "Massive Attack", "Obscure");
        {
            let conn = db.lock().unwrap();
            conn.execute(
                "UPDATE artists SET musicbrainz_artist_id = ?1, musicbrainz_identity_checked_at = datetime('now')",
                [MBID],
            )
            .unwrap();
            conn.execute(
                "UPDATE tracks SET musicbrainz_recording_id = ?1 WHERE id = ?2",
                params![rec, teardrop],
            )
            .unwrap();
            // Last.fm counted "Obscure" before: ListenBrainz replaces the artist's counts.
            conn.execute(
                "INSERT INTO track_popularity(track_id, scrobbles, source) VALUES (?1, 50, 'lastfm')",
                [&other],
            )
            .unwrap();
        }
        assert_eq!(
            run_one_pass(&db, &Client::new(), &CancellationToken::new()).await,
            Outcome::Progress
        );
        assert_eq!(
            scrobbles(&db, &teardrop),
            Some(900),
            "matched by recording id"
        );
        assert_eq!(scrobbles(&db, &angel), Some(300), "matched by title");
        assert_eq!(scrobbles(&db, &other), None);
        let source: String = db
            .lock()
            .unwrap()
            .query_row("SELECT source FROM artist_popularity_sync", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(source, "listenbrainz");
        // Done for this artist: the next pass doesn't ask again.
        run_one_pass(&db, &Client::new(), &CancellationToken::new()).await;
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        std::env::remove_var("BOOGIEBOX_LISTENBRAINZ_API_BASE");
    }

    #[tokio::test]
    async fn one_musicbrainz_search_tags_all_songs_of_an_artist() {
        let _env = ENV_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        fast_delays();
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_LISTENBRAINZ_API_BASE", server.uri());
        let found = "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56";
        let tagged = "0383dadf-2a4e-4d10-a46a-e9e041da8eb3";
        // One search for the artist's three songs; it carries the tags.
        Mock::given(method("GET"))
            .and(path("/recording/"))
            .and(query_param(
                "query",
                "artist:\"Massive Attack\" AND recording:(\"Angel\" OR \"Teardrop\" OR \"Unreleased\")",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "count": 3,
                "recordings": [
                    { "id": "11111111-1111-4111-8111-111111111111", "score": 100, "title": "Teardrop",
                      "tags": [{ "name": "pop", "count": 9 }],
                      "artist-credit": [{ "name": "Someone Else" }] },
                    { "id": found, "score": 100, "title": "Teardrop",
                      "artist-credit": [{ "name": "Massive Attack" }] },
                    { "id": "22222222-2222-4222-8222-222222222222", "score": 90, "title": "Teardrop",
                      "tags": [{ "name": "trip hop", "count": 1 }, { "name": "downtempo", "count": 1 }],
                      "artist-credit": [{ "name": "Massive Attack" }] }
                ]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/recording/{tagged}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "genres": [{ "name": "electronic", "count": 2 }]
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/1/popularity/top-recordings-for-artist/{MBID}"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&server)
            .await;
        let db = temp_db();
        let (artist, teardrop) = seed(&db, "Massive Attack", "Teardrop");
        let (_, angel) = seed(&db, "Massive Attack", "Angel");
        let (_, unreleased) = seed(&db, "Massive Attack", "Unreleased");
        {
            // The artist is done with MusicBrainz (id and tags), so only the track pass asks it.
            let conn = db.lock().unwrap();
            conn.execute(
                "UPDATE artists SET musicbrainz_artist_id = ?1, musicbrainz_identity_checked_at = datetime('now')",
                [MBID],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO artist_styles(artist_id, style, kind, weight) VALUES (?1, 'trip-hop', 'genre', 1.0)",
                [&artist],
            )
            .unwrap();
            conn.execute(
                "UPDATE tracks SET musicbrainz_recording_id = ?1 WHERE id = ?2",
                params![tagged, angel],
            )
            .unwrap();
        }
        run_one_pass(&db, &Client::new(), &CancellationToken::new()).await;

        let conn = db.lock().unwrap();
        let tags = |track: &str| -> Vec<String> {
            let mut stmt = conn
                .prepare("SELECT tag FROM track_tags WHERE track_id = ?1 AND source = 'musicbrainz' ORDER BY tag")
                .unwrap();
            stmt.query_map([track], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };
        assert_eq!(tags(&teardrop).len(), 2, "{:?}", tags(&teardrop));
        assert_eq!(tags(&angel).len(), 1, "{:?}", tags(&angel));
        assert!(tags(&unreleased).is_empty());
        let recording: Option<String> = conn
            .query_row(
                "SELECT musicbrainz_recording_id FROM tracks WHERE id = ?1",
                [&teardrop],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(recording.as_deref(), Some(found), "the id found is kept");
        let status: String = conn
            .query_row(
                "SELECT status FROM track_tag_sync WHERE track_id = ?1 AND source = 'musicbrainz'",
                [&unreleased],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status, "empty");
        drop(conn);
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        std::env::remove_var("BOOGIEBOX_LISTENBRAINZ_API_BASE");
    }

    /// Production 0.9.244 with MusicBrainz shedding most searches: the album step backed off and ended the pass,
    /// and every step stopped at its first throttled item. Now neither stops the tracks after them.
    #[tokio::test]
    async fn a_busy_musicbrainz_still_tags_the_tracks_it_answers_for() {
        let _env = ENV_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        fast_delays();
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let shed = "11111111-1111-4111-8111-111111111111";
        let answered = "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56";
        // Album and artist searches and one recording: always busy.
        for p in [
            "/release-group/".to_owned(),
            "/artist/".to_owned(),
            format!("/recording/{shed}"),
        ] {
            Mock::given(method("GET"))
                .and(path(p))
                .respond_with(ResponseTemplate::new(503))
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path(format!("/recording/{answered}")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    serde_json::json!({ "tags": [{ "name": "ambient", "count": 2 }] }),
                ),
            )
            .mount(&server)
            .await;
        let db = temp_db();
        let (artist, first) = seed(&db, "Artist", "Busy Song");
        let (_, second) = seed(&db, "Artist", "Song");
        {
            let conn = db.lock().unwrap();
            conn.execute(
                "INSERT INTO albums(id, title, artist_id, release_type, added_at)
                 VALUES ('al', 'Some Album', ?1, 'album', '2026-01-01')",
                [&artist],
            )
            .unwrap();
            conn.execute(
                "UPDATE tracks SET album_id = 'al', musicbrainz_recording_id = CASE id WHEN ?1 THEN ?2 ELSE ?3 END",
                params![first, shed, answered],
            )
            .unwrap();
        }

        assert_eq!(
            run_one_pass(&db, &Client::new(), &CancellationToken::new()).await,
            Outcome::Progress,
            "a track got done, so no ten-minute wait"
        );
        let conn = db.lock().unwrap();
        let synced: Vec<String> = conn
            .prepare("SELECT track_id FROM track_tag_sync")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            synced,
            vec![second],
            "the busy track waits, the next one is tagged"
        );
        let album_checked: i64 = conn
            .query_row("SELECT COUNT(*) FROM album_details_sync", [], |r| r.get(0))
            .unwrap();
        assert_eq!(album_checked, 0, "the throttled album waits, unstamped");
        drop(conn);
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }

    #[tokio::test]
    async fn musicbrainz_throttle_backs_off_and_disabling_keyless_makes_no_calls() {
        let _env = ENV_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        fast_delays();
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let db = temp_db();
        seed(&db, "Artist", "Song");

        assert_eq!(
            run_one_pass(&db, &Client::new(), &CancellationToken::new()).await,
            Outcome::Backoff
        );
        // The artist-id step and the track-tag step each send their first request, then again, and stop.
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            2 * THROTTLES_BEFORE_BACKOFF
        );
        let checked: i64 = db
            .lock()
            .unwrap()
            .query_row(
                "SELECT (SELECT COUNT(*) FROM track_tag_sync)
                      + (SELECT COUNT(*) FROM artists WHERE musicbrainz_identity_checked_at IS NOT NULL)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(checked, 0, "a throttle is never stamped as checked");

        set_setting(&db, "radioKeylessProviders", "false");
        assert_eq!(
            run_one_pass(&db, &Client::new(), &CancellationToken::new()).await,
            Outcome::Idle
        );
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            2 * THROTTLES_BEFORE_BACKOFF,
            "no new calls"
        );
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }

    /// Production 0.9.241: with thousands of artists waiting for an id, a throttle in that step ended every pass,
    /// so no track was ever tagged. Now a throttled request is asked again, and a step that still backs off ends
    /// only itself.
    #[tokio::test]
    async fn a_throttled_artist_step_no_longer_starves_track_tags() {
        let _env = ENV_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        fast_delays();
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let rec = "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56";
        // Artist search: always throttled.
        Mock::given(method("GET"))
            .and(path("/artist/"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        // The recording's tags: throttled once, then answered.
        Mock::given(method("GET"))
            .and(path(format!("/recording/{rec}")))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/recording/{rec}")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    serde_json::json!({ "tags": [{ "name": "ambient", "count": 2 }] }),
                ),
            )
            .mount(&server)
            .await;
        let db = temp_db();
        let (_, track) = seed(&db, "Artist", "Song");
        db.lock()
            .unwrap()
            .execute(
                "UPDATE tracks SET musicbrainz_recording_id = ?1 WHERE id = ?2",
                params![rec, track],
            )
            .unwrap();

        assert_eq!(
            run_one_pass(&db, &Client::new(), &CancellationToken::new()).await,
            Outcome::Progress,
            "the artist step's backoff doesn't make a pass that tagged a track wait"
        );
        let conn = db.lock().unwrap();
        let tags: Vec<String> = conn
            .prepare("SELECT tag FROM track_tags WHERE track_id = ?1 AND source = 'musicbrainz'")
            .unwrap()
            .query_map([&track], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(tags, vec!["ambient".to_owned()]);
        let artist_checked: Option<String> = conn
            .query_row(
                "SELECT musicbrainz_identity_checked_at FROM artists",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            artist_checked, None,
            "the throttled artist waits, unstamped"
        );
        drop(conn);
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }
}
