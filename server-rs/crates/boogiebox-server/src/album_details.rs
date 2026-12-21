//! Album details from online providers: release type, record label, year (only when the tracks have no year
//! tag) and styles. Runs inside the radio metadata scheduler in small batches, through the shared MusicBrainz
//! queue (user requests first). Each album asks the providers in the order `provider_order` gives
//! (MusicBrainz, then Discogs and Spotify when set up; ADR-0016) and stops asking once nothing is missing.
//! The first confident answer for a field wins; a later provider only fills what is still empty, and a value
//! already there before (`legacy`) or a locked album is never touched.

use crate::{
    mix_priority_gate,
    provider_order::{effective_order, Availability, DataKind, Provider},
    providers::{
        lucene_terms, musicbrainz_background_json, search_discogs_metadata,
        search_spotify_metadata, spotify_paused, MetadataSearchResult, ProviderFetchError,
        ProviderSearchFailure,
    },
    radio_metadata::{with_throttle_retries, Outcome},
    DbPool,
};
use boogiebox_db::album_details::{
    apply_album_details, keep_release_group, list_albums_needing_details,
    mark_album_details_checked, queue_album_cover_refresh, AlbumDetailsAnswer, AlbumDetailsTarget,
};
use reqwest::Client;
use serde_json::Value;
use title_match::{artist_key, title_keys, type_for_tracks};
use tokio_util::sync::CancellationToken;

/// Albums per scheduler pass.
const ALBUM_BATCH: usize = 10;
/// An album that still lacks something after every provider was asked is asked again after this long.
const RECHECK_DAYS: i64 = 90;
const ERRORS_BEFORE_BACKOFF: usize = 3;
/// Most styles kept per album.
const MAX_STYLES: usize = 8;

static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True while a batch is being looked up (the Activity page shows the pass then).
pub fn is_running() -> bool {
    RUNNING.load(std::sync::atomic::Ordering::Relaxed)
}

struct RunningFlag;

impl RunningFlag {
    fn raise() -> Self {
        RUNNING.store(true, std::sync::atomic::Ordering::Relaxed);
        Self
    }
}

impl Drop for RunningFlag {
    fn drop(&mut self) {
        RUNNING.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Discogs allows 60 requests a minute per token, shared with the Discogs credits pass.
fn discogs_pause() -> std::time::Duration {
    std::time::Duration::from_millis(if cfg!(test) { 0 } else { 2000 })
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

/// What is still missing for one album while its providers are asked.
#[derive(Clone, Copy, Debug)]
struct Needs {
    release_type: bool,
    label: bool,
    year: bool,
    styles: bool,
}

impl Needs {
    fn of(target: &AlbumDetailsTarget) -> Self {
        Self {
            release_type: target.needs_release_type,
            label: target.needs_label,
            year: target.needs_year,
            styles: target.needs_styles,
        }
    }

    fn any(self) -> bool {
        self.release_type || self.label || self.year || self.styles
    }

    /// True when `provider` can give something still needed: Spotify's album search knows no label or styles.
    fn any_from(self, provider: Provider) -> bool {
        match provider {
            Provider::Spotify => self.release_type || self.year,
            _ => self.any(),
        }
    }

    /// Keeps only the fields still needed, and marks the ones `answer` fills as done.
    fn take(&mut self, mut answer: AlbumDetailsAnswer) -> AlbumDetailsAnswer {
        if !self.release_type {
            answer.release_type = None;
        }
        if !self.label {
            answer.label = None;
        }
        if !self.year {
            answer.year = None;
        }
        if !self.styles {
            answer.styles.clear();
        }
        self.release_type &= answer.release_type.is_none();
        self.label &= answer.label.is_none();
        self.year &= answer.year.is_none();
        self.styles &= answer.styles.is_empty();
        answer
    }
}

/// `album`, `single`, `ep` or `compilation` from a provider's own word for it.
fn normalized_type(value: &str) -> Option<String> {
    boogiebox_db::playlists::normalize_release_type(Some(value)).map(str::to_owned)
}

/// A MusicBrainz release group's type: a compilation is marked by its secondary types; otherwise the primary
/// type (album, single, EP). Broadcast and Other say nothing useful.
fn musicbrainz_type(group: &Value) -> Option<String> {
    let compilation = group["secondary-types"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|t| {
            t.as_str()
                .is_some_and(|t| t.eq_ignore_ascii_case("compilation"))
        });
    if compilation {
        return Some("compilation".to_owned());
    }
    match group["primary-type"]
        .as_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "album" => Some("album".to_owned()),
        "single" => Some("single".to_owned()),
        "ep" => Some("ep".to_owned()),
        _ => None,
    }
}

fn credit_names(group: &Value) -> (String, Vec<String>) {
    let credits = group["artist-credit"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let joined: String = credits
        .iter()
        .map(|c| {
            format!(
                "{}{}",
                c["name"].as_str().unwrap_or_default(),
                c["joinphrase"].as_str().unwrap_or_default()
            )
        })
        .collect();
    let names = credits
        .iter()
        .filter_map(|c| c["name"].as_str().or_else(|| c["artist"]["name"].as_str()))
        .map(artist_key)
        .collect();
    (artist_key(&joined), names)
}

/// The release group in a search answer that is clearly this album: score 90+, a title of the same form
/// (`title_match::title_keys`) and credited to the album's artist. When several fit and disagree on the type,
/// the album's track count picks one (`title_match::type_for_tracks`); none is taken when that doesn't settle it.
fn pick_release_group(data: &Value, title: &str, artist: &str, track_count: i64) -> Option<String> {
    let wanted_titles = title_keys(title, artist);
    let wanted_artist = artist_key(artist);
    if wanted_titles.is_empty() || wanted_artist.is_empty() {
        return None;
    }
    let fits: Vec<&Value> = data["release-groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|g| g["score"].as_i64().unwrap_or(0) >= 90)
        .filter(|g| {
            g["title"]
                .as_str()
                .is_some_and(|t| !title_keys(t, artist).is_disjoint(&wanted_titles))
        })
        .filter(|g| {
            let (joined, names) = credit_names(g);
            joined == wanted_artist || names.contains(&wanted_artist)
        })
        .collect();
    let first_type = musicbrainz_type(fits.first()?);
    let chosen = if fits.iter().all(|g| musicbrainz_type(g) == first_type) {
        fits.first().copied()
    } else {
        type_for_tracks(title, track_count)
            .iter()
            .find_map(|wanted| {
                fits.iter()
                    .find(|g| musicbrainz_type(g).as_deref() == Some(*wanted))
                    .copied()
            })
    };
    chosen?["id"]
        .as_str()
        .filter(|id| crate::providers::is_valid_mbid(id))
        .map(str::to_ascii_lowercase)
}

fn genres_as_styles(group: &Value) -> Vec<(String, String)> {
    let mut genres: Vec<(&str, i64)> = group["genres"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|g| Some((g["name"].as_str()?, g["count"].as_i64().unwrap_or(0))))
        .collect();
    genres.sort_by_key(|g| std::cmp::Reverse(g.1));
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, _) in genres {
        if let Some(tag) = crate::tag_taxonomy::normalize_tag(name, &[]) {
            if !out.iter().any(|(t, _)| *t == tag) {
                out.push((tag, "genre".to_owned()));
            }
        }
    }
    out.truncate(MAX_STYLES);
    out
}

/// The label of the release group's earliest official release that names one.
fn earliest_label(data: &Value) -> Option<String> {
    let mut releases: Vec<&Value> = data["releases"].as_array().into_iter().flatten().collect();
    releases.sort_by_key(|r| {
        r["date"]
            .as_str()
            .filter(|d| !d.is_empty())
            .unwrap_or("9999")
            .to_owned()
    });
    releases.iter().find_map(|r| {
        r["label-info"].as_array()?.iter().find_map(|li| {
            let name = li["label"]["name"].as_str()?.trim();
            let useless = name.is_empty()
                || name.eq_ignore_ascii_case("[no label]")
                || name.eq_ignore_ascii_case("not on label");
            (!useless).then(|| name.to_owned())
        })
    })
}

fn year_of(date: &str) -> Option<i64> {
    crate::post_scan::parse_provider_year(date)
}

/// One MusicBrainz request, sent again while it is throttled.
async fn musicbrainz(
    http: &Client,
    path_and_query: &str,
    what: &str,
) -> Result<Option<Value>, ProviderFetchError> {
    with_throttle_retries(|| musicbrainz_background_json(http, path_and_query, what)).await
}

async fn ask_musicbrainz(
    db: &DbPool,
    http: &Client,
    target: &AlbumDetailsTarget,
    needs: Needs,
) -> Result<AlbumDetailsAnswer, ProviderFetchError> {
    let mut answer = AlbumDetailsAnswer::default();
    let group_id = match &target.release_group_id {
        Some(id) => Some(id.clone()),
        None => {
            let terms = lucene_terms(&target.title);
            let artist: String = target
                .artist
                .chars()
                .filter(|c| !matches!(c, '"' | '\\'))
                .collect();
            if terms.is_empty() || artist.trim().is_empty() {
                return Ok(answer);
            }
            let query = format!("releasegroup:({terms}) AND artist:\"{}\"", artist.trim());
            let path = format!(
                "release-group/?query={}&limit=10",
                crate::providers::urlencoding::encode(&query)
            );
            let data = musicbrainz(http, &path, "album_details_search").await?;
            let found = data.and_then(|d| {
                pick_release_group(&d, &target.title, &target.artist, target.track_count)
            });
            if let Some(id) = &found {
                let (album_id, id) = (target.album_id.clone(), id.clone());
                // Cover Art Archive answers by release group: the cover lane can now try it for this album.
                let kept = blocking(db, move |conn| {
                    keep_release_group(conn, &album_id, &id)?;
                    queue_album_cover_refresh(conn, std::slice::from_ref(&album_id))
                })
                .await;
                if let Some(Err(error)) = kept {
                    tracing::warn!("album details: could not keep a release group: {error}");
                }
            }
            found
        }
    };
    let Some(group_id) = group_id else {
        return Ok(answer);
    };
    if let Some(group) = musicbrainz(
        http,
        &format!("release-group/{group_id}?inc=genres"),
        "album_details_group",
    )
    .await?
    {
        answer.release_type = musicbrainz_type(&group);
        answer.year = group["first-release-date"].as_str().and_then(year_of);
        answer.styles = genres_as_styles(&group);
    }
    if needs.label {
        let releases = musicbrainz(
            http,
            &format!("release?release-group={group_id}&inc=labels&status=official&limit=25"),
            "album_details_labels",
        )
        .await?;
        answer.label = releases.as_ref().and_then(earliest_label);
    }
    Ok(answer)
}

fn search_failure(failure: ProviderSearchFailure) -> ProviderFetchError {
    match failure {
        ProviderSearchFailure::RateLimited => ProviderFetchError::RateLimited,
        ProviderSearchFailure::Unavailable => {
            ProviderFetchError::Failed("provider unavailable".to_owned())
        }
    }
}

/// Search hits naming exactly this album (artist and title equal once normalised).
fn matching<'a>(
    results: &'a [MetadataSearchResult],
    target: &AlbumDetailsTarget,
) -> Vec<&'a MetadataSearchResult> {
    let norm = crate::post_scan::normalize_match_text;
    let (artist, title) = (norm(&target.artist), norm(&target.title));
    results
        .iter()
        .filter(|r| r.artist.as_deref().is_some_and(|a| norm(a) == artist))
        .filter(|r| r.title.as_deref().is_some_and(|t| norm(t) == title))
        .collect()
}

/// A type only when every matching hit (pressings, editions) says the same.
fn agreed_type(hits: &[&MetadataSearchResult]) -> Option<String> {
    let types: Vec<String> = hits
        .iter()
        .filter_map(|r| r.release_type.as_deref())
        .filter_map(normalized_type)
        .collect();
    let first = types.first()?;
    types.iter().all(|t| t == first).then(|| first.clone())
}

/// The earliest year among the hits: reissues carry later years.
fn earliest_year(hits: &[&MetadataSearchResult]) -> Option<i64> {
    hits.iter()
        .filter_map(|r| r.year.as_deref())
        .filter_map(year_of)
        .min()
}

async fn ask_discogs(
    http: &Client,
    token: &str,
    target: &AlbumDetailsTarget,
) -> Result<AlbumDetailsAnswer, ProviderFetchError> {
    let results = search_discogs_metadata(http, token, &target.artist, &target.title)
        .await
        .map_err(search_failure)?;
    let hits = matching(&results, target);
    let extras = || hits.iter().filter_map(|r| r.extra.as_ref());
    Ok(AlbumDetailsAnswer {
        release_type: agreed_type(&hits),
        // Different pressings carry different labels; Discogs ranks the most relevant first.
        label: extras().find_map(crate::post_scan::extract_discogs_label),
        year: earliest_year(&hits),
        styles: extras()
            .map(crate::post_scan::extract_discogs_styles)
            .find(|s| !s.is_empty())
            .unwrap_or_default(),
    })
}

async fn ask_spotify(
    http: &Client,
    (client_id, secret): (&str, &str),
    target: &AlbumDetailsTarget,
) -> Result<AlbumDetailsAnswer, ProviderFetchError> {
    let results =
        search_spotify_metadata(http, client_id, secret, &target.artist, Some(&target.title))
            .await
            .map_err(search_failure)?;
    let hits = matching(&results, target);
    Ok(AlbumDetailsAnswer {
        release_type: agreed_type(&hits),
        year: earliest_year(&hits),
        ..Default::default()
    })
}

async fn ask(
    db: &DbPool,
    http: &Client,
    provider: Provider,
    availability: &Availability,
    target: &AlbumDetailsTarget,
    needs: Needs,
) -> Result<AlbumDetailsAnswer, ProviderFetchError> {
    match provider {
        Provider::MusicBrainz => ask_musicbrainz(db, http, target, needs).await,
        Provider::Discogs => {
            let token = availability.discogs_token.as_deref().unwrap_or_default();
            let answer = ask_discogs(http, token, target).await;
            tokio::time::sleep(discogs_pause()).await;
            answer
        }
        Provider::Spotify => match &availability.spotify {
            Some((id, secret)) => ask_spotify(http, (id, secret), target).await,
            None => Ok(AlbumDetailsAnswer::default()),
        },
        // Not album-details sources (`default_order(AlbumDetails)` never lists them).
        Provider::CoverArtArchive | Provider::Deezer | Provider::TheAudioDb => {
            Ok(AlbumDetailsAnswer::default())
        }
    }
}

/// Fills details for one batch of albums. Returns how many albums were finished and, when the pass must stop,
/// the outcome that decides the scheduler's wait.
pub async fn run_batch(
    db: &DbPool,
    http: &Client,
    cancel: &CancellationToken,
) -> (usize, Option<Outcome>) {
    let Some((availability, targets)) = blocking(db, |conn| {
        (
            Availability::load(conn),
            list_albums_needing_details(conn, RECHECK_DAYS, ALBUM_BATCH as i64).unwrap_or_default(),
        )
    })
    .await
    else {
        return (0, None);
    };
    let order = effective_order(DataKind::AlbumDetails, &availability);
    if order.is_empty() || targets.is_empty() {
        return (0, None);
    }
    let _running = RunningFlag::raise();
    let (mut done, mut errors) = (0, 0);
    let mut throttled = crate::radio_metadata::ThrottledItems::default();
    'albums: for target in targets {
        if cancel.is_cancelled() {
            return (done, Some(Outcome::Idle));
        }
        if mix_priority_gate::is_active() {
            return (done, Some(Outcome::Gated));
        }
        let mut needs = Needs::of(&target);
        // Spotify is an extra: an album it can't be asked about is finished with what the others know. It used
        // to wait for Spotify, so once the app's quota was used up the same newest albums were asked for on
        // every pass and none was ever done (production, 2026-12-21).
        let (mut answered, mut spotify_missing) = (false, false);
        for provider in &order {
            if !needs.any_from(*provider) {
                continue;
            }
            let is_spotify = *provider == Provider::Spotify;
            let app = availability.spotify.as_ref().map(|(id, _)| id.as_str());
            if is_spotify && app.is_some_and(spotify_paused) {
                spotify_missing = true;
                continue;
            }
            let answer = ask(db, http, *provider, &availability, &target, needs).await;
            if let (true, Err(error)) = (is_spotify, &answer) {
                tracing::debug!("album details: going on without spotify: {error}");
                spotify_missing = true;
                continue;
            }
            if !matches!(answer, Err(ProviderFetchError::RateLimited)) {
                throttled.clear();
            }
            match answer {
                // Still throttled after its retries (or a keyed provider's rate limit): the album waits, unstamped,
                // and the batch goes on; only throttled albums in a row back the step off.
                Err(ProviderFetchError::RateLimited) => {
                    if let Some(outcome) = throttled.hit() {
                        return (done, Some(outcome));
                    }
                    continue 'albums;
                }
                Ok(answer) => {
                    answered = true;
                    let answer = needs.take(answer);
                    let (album_id, source) = (target.album_id.clone(), provider.id());
                    let stored = blocking(db, move |conn| {
                        apply_album_details(conn, &album_id, source, &answer)
                    })
                    .await;
                    if let Some(Err(error)) = stored {
                        tracing::warn!("album details: could not store an answer: {error}");
                    }
                }
                Err(error) => {
                    tracing::debug!("album details: {} failed: {error}", provider.id());
                    errors += 1;
                    if errors >= ERRORS_BEFORE_BACKOFF {
                        return (done, Some(Outcome::Backoff));
                    }
                    continue 'albums;
                }
            }
        }
        // Reached only when every provider but Spotify answered (a failure skips to the next album, unstamped).
        // With Spotify as the only provider nobody was asked, so the album waits for it after all.
        if answered || !spotify_missing {
            let (album_id, complete) = (target.album_id.clone(), !needs.any());
            blocking(db, move |conn| {
                mark_album_details_checked(conn, &album_id, complete)
            })
            .await;
            done += 1;
        }
    }
    (done, throttled.finish(done))
}

#[cfg(test)]
mod tests;
pub(crate) mod title_match;
