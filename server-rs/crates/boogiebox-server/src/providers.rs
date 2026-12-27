//! Defines Rust server support logic for Providers.

use reqwest::Client;
use serde_json::Value;
use std::time::Instant;

const USER_AGENT: &str = "BoogieBox/1.0";

/// Resolves a provider's API base URL, checking an env var override first so tests
/// can point requests at a local `wiremock` server instead of the real provider
/// (see `wip/server-rust-coverage-gap-plan.md` Phase 3). Production code paths never
/// set these env vars, so this is a no-op outside tests.
fn provider_base_url(env_var: &str, default: &'static str) -> String {
    std::env::var(env_var).unwrap_or_else(|_| default.to_owned())
}

fn discogs_api_base() -> String {
    provider_base_url("BOOGIEBOX_DISCOGS_API_BASE", "https://api.discogs.com")
}

fn deezer_api_base() -> String {
    provider_base_url("BOOGIEBOX_DEEZER_API_BASE", "https://api.deezer.com")
}

fn spotify_accounts_base() -> String {
    provider_base_url(
        "BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE",
        "https://accounts.spotify.com",
    )
}

fn spotify_api_base() -> String {
    provider_base_url("BOOGIEBOX_SPOTIFY_API_BASE", "https://api.spotify.com")
}

fn lrclib_api_base() -> String {
    provider_base_url("BOOGIEBOX_LRCLIB_API_BASE", "https://lrclib.net")
}

fn lyrics_ovh_api_base() -> String {
    provider_base_url("BOOGIEBOX_LYRICS_OVH_API_BASE", "https://api.lyrics.ovh")
}

/// Logs an outbound metadata-provider request. Only visible when scan debug
/// logging is enabled — routed via this module's target to `scan-debug.log`.
fn log_request(provider: &str, action: &str, detail: &str) -> Instant {
    tracing::debug!("provider call → {provider} {action} {detail}");
    Instant::now()
}

/// Logs the outcome of an outbound metadata-provider request: HTTP status
/// (when available) and elapsed time.
fn log_response(provider: &str, action: &str, start: Instant, status: impl std::fmt::Display) {
    tracing::debug!(
        "provider call ← {provider} {action} status={status} elapsed_ms={}",
        start.elapsed().as_millis()
    );
}

/// A conservatively validated provider artist result. Identity and image are
/// returned together so callers cannot persist an ID from a different hit.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtistProviderMatch {
    pub external_id: String,
    pub canonical_name: String,
    pub image_url: Option<String>,
    pub confidence: f64,
}

/// Provider-neutral related artist candidate used by the local resolver.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct RelatedArtistCandidate {
    pub external_id: Option<String>,
    pub name: String,
    pub url: Option<String>,
    pub image_url: Option<String>,
    pub match_score: Option<f64>,
    pub rank: usize,
}

pub(crate) fn normalize_artist_name(value: &str) -> String {
    value
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn valid_artist_image(value: &str) -> bool {
    !value.is_empty()
        && !value.contains("spacer")
        && !value.contains("artist_default")
        && !value.contains("default_avatar")
        && !value.starts_with("https://st.discogs.com")
}

/// Discogs `format` search-result entries mix physical media (Vinyl, CD) with
/// release-type descriptors (Album, EP, Single, Compilation). Scans for a
/// known descriptor rather than assuming the first entry is the type.
fn discogs_release_type_from_formats(formats: &[Value]) -> Option<String> {
    const KNOWN_TYPES: &[(&str, &str)] = &[
        ("compilation", "Compilation"),
        ("maxi-single", "Single"),
        ("ep", "EP"),
        ("single", "Single"),
        ("album", "Album"),
    ];
    formats.iter().filter_map(|v| v.as_str()).find_map(|entry| {
        let lower = entry.to_ascii_lowercase();
        KNOWN_TYPES
            .iter()
            .find(|(needle, _)| lower == *needle)
            .map(|(_, label)| (*label).to_owned())
    })
}

// ── Discogs ───────────────────────────────────────────────────────────────────

fn normalize_discogs_token(value: &str) -> String {
    let lower = value.to_lowercase();
    let no_brackets = regex_strip_brackets(&lower);
    let alphanum: String = no_brackets
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
        .collect();
    alphanum.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn regex_strip_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth_sq = 0u32;
    let mut depth_paren = 0u32;
    for c in s.chars() {
        match c {
            '[' => depth_sq += 1,
            ']' => {
                depth_sq = depth_sq.saturating_sub(1);
            }
            '(' => depth_paren += 1,
            ')' => {
                depth_paren = depth_paren.saturating_sub(1);
            }
            _ => {
                if depth_sq == 0 && depth_paren == 0 {
                    out.push(c);
                }
            }
        }
    }
    out
}

fn score_release_title_match(result: &Value, artist_name: &str, album_title: &str) -> i32 {
    let raw_title = result["title"].as_str().unwrap_or("");

    let (left, right) = if raw_title.contains(" - ") {
        let parts: Vec<&str> = raw_title.splitn(2, " - ").collect();
        (parts[0], parts.get(1).copied().unwrap_or(""))
    } else {
        ("", raw_title)
    };

    let target_artist = normalize_discogs_token(artist_name);
    let target_album = normalize_discogs_token(album_title);
    let result_artist = normalize_discogs_token(left);
    let result_album = normalize_discogs_token(right);

    let mut score = 0i32;
    if !result_album.is_empty() && !target_album.is_empty() {
        if result_album == target_album {
            score += 6;
        } else if result_album.contains(&target_album) || target_album.contains(&result_album) {
            score += 3;
        }
    }
    if !result_artist.is_empty() && !target_artist.is_empty() {
        if result_artist == target_artist {
            score += 4;
        } else if result_artist.contains(&target_artist) || target_artist.contains(&result_artist) {
            score += 2;
        }
    }
    if result["year"].is_number() {
        score += 1;
    }
    score
}

fn score_discogs_cover_result(result: &Value, artist_name: &str, album_title: &str) -> i32 {
    let cover = result["cover_image"].as_str().unwrap_or("");
    if cover.is_empty() || cover.contains("spacer") || cover.starts_with("https://st.discogs.com") {
        return -1;
    }
    score_release_title_match(result, artist_name, album_title)
}

fn pick_discogs_cover_image(
    results: &[Value],
    artist_name: &str,
    album_title: &str,
) -> Option<String> {
    let placeholder = "https://st.discogs.com";
    let mut scored: Vec<(&Value, i32)> = results
        .iter()
        .map(|r| (r, score_discogs_cover_result(r, artist_name, album_title)))
        .filter(|(_, s)| *s >= 0)
        .collect();
    scored.sort_by_key(|(_, s)| std::cmp::Reverse(*s));

    let hit = scored.first().map(|(r, _)| *r).or_else(|| {
        results.iter().find(|r| {
            let cover = r["cover_image"].as_str().unwrap_or("");
            !cover.is_empty() && !cover.contains("spacer") && !cover.starts_with(placeholder)
        })
    })?;

    hit["cover_image"].as_str().map(str::to_owned)
}

/// Documents the Search Discogs Album Cover public API surface.
pub async fn search_discogs_album_cover(
    client: &Client,
    token: &str,
    artist_name: &str,
    album_title: &str,
) -> Option<String> {
    let q = format!("{} {}", artist_name, album_title);
    let url = format!(
        "{}/database/search?type=release&q={}&per_page=3&page=1",
        discogs_api_base(),
        urlencoding::encode(q.trim())
    );

    let t0 = log_request("discogs", "album_cover", &q);
    let resp = client
        .get(&url)
        .header("Authorization", format!("Discogs token={token}"))
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .ok()?;
    log_response("discogs", "album_cover", t0, resp.status());

    if !resp.status().is_success() {
        return None;
    }

    let data: Value = resp.json().await.ok()?;
    let results = data["results"].as_array()?;
    pick_discogs_cover_image(results, artist_name, album_title)
}

fn pick_discogs_artist_match(results: &[Value], artist_name: &str) -> Option<ArtistProviderMatch> {
    let target = normalize_artist_name(artist_name);
    results.iter().find_map(|result| {
        let canonical_name = result["title"].as_str()?.trim();
        if normalize_artist_name(canonical_name) != target {
            return None;
        }
        let external_id = result["id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| result["id"].as_i64().map(|value| value.to_string()))?;
        let image_url = result["cover_image"]
            .as_str()
            .filter(|value| valid_artist_image(value))
            .or_else(|| {
                result["thumb"]
                    .as_str()
                    .filter(|value| valid_artist_image(value))
            })
            .map(str::to_owned);
        Some(ArtistProviderMatch {
            external_id,
            canonical_name: canonical_name.to_owned(),
            image_url,
            confidence: 0.9,
        })
    })
}

/// Searches Discogs for a conservatively validated artist identity.
pub async fn search_discogs_artist_match(
    client: &Client,
    token: &str,
    artist_name: &str,
) -> Option<ArtistProviderMatch> {
    let url = format!(
        "{}/database/search?type=artist&q={}&per_page=3&page=1",
        discogs_api_base(),
        urlencoding::encode(artist_name.trim())
    );

    let t0 = log_request("discogs", "artist_match", artist_name);
    let resp = client
        .get(&url)
        .header("Authorization", format!("Discogs token={token}"))
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .ok()?;
    log_response("discogs", "artist_match", t0, resp.status());

    if !resp.status().is_success() {
        return None;
    }

    let data: Value = resp.json().await.ok()?;
    let results = data["results"].as_array()?;
    pick_discogs_artist_match(results, artist_name)
}

/// Documents the Search Discogs Artist Image public API surface.
pub async fn search_discogs_artist_image(
    client: &Client,
    token: &str,
    artist_name: &str,
) -> Option<String> {
    search_discogs_artist_match(client, token, artist_name)
        .await?
        .image_url
}

// ── Deezer ────────────────────────────────────────────────────────────────────

fn pick_deezer_artist_match(artists: &[Value], artist_name: &str) -> Option<ArtistProviderMatch> {
    let target = normalize_artist_name(artist_name);
    artists.iter().find_map(|artist| {
        let canonical_name = artist["name"].as_str()?.trim();
        if normalize_artist_name(canonical_name) != target {
            return None;
        }
        let external_id = artist["id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| artist["id"].as_i64().map(|value| value.to_string()))?;
        let image_url = artist["picture_xl"]
            .as_str()
            .or_else(|| artist["picture_big"].as_str())
            .or_else(|| artist["picture_medium"].as_str())
            .filter(|value| valid_artist_image(value))
            .map(str::to_owned);
        Some(ArtistProviderMatch {
            external_id,
            canonical_name: canonical_name.to_owned(),
            image_url,
            confidence: 0.9,
        })
    })
}

/// Searches Deezer for a conservatively validated artist identity.
pub async fn search_deezer_artist_match(
    client: &Client,
    artist_name: &str,
) -> Option<ArtistProviderMatch> {
    let url = format!(
        "{}/search/artist?q={}",
        deezer_api_base(),
        urlencoding::encode(artist_name.trim())
    );

    let t0 = log_request("deezer", "artist_match", artist_name);
    let resp = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .ok()?;
    log_response("deezer", "artist_match", t0, resp.status());

    if !resp.status().is_success() {
        return None;
    }

    let data: Value = resp.json().await.ok()?;
    let artists = data["data"].as_array()?;
    pick_deezer_artist_match(artists, artist_name)
}

/// Deezer's front cover (1000×1000) for an album, when a search hit's artist and title match the album's
/// exactly after normalising (case, punctuation, bracketed extras). Deezer's empty placeholder is skipped.
pub async fn search_deezer_album_cover(
    client: &Client,
    artist: &str,
    title: &str,
) -> Option<String> {
    let (artist, title) = (artist.trim(), title.trim());
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    let query = format!("artist:\"{artist}\" album:\"{title}\"");
    let url = format!(
        "{}/search/album?q={}&limit=10",
        deezer_api_base(),
        urlencoding::encode(&query)
    );
    let t0 = log_request("deezer", "album_cover", &query);
    let resp = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .timeout(PROVIDER_TIMEOUT)
        .send()
        .await
        .ok()?;
    log_response("deezer", "album_cover", t0, resp.status());
    if !resp.status().is_success() {
        return None;
    }
    let data: Value = resp.json().await.ok()?;
    let (want_artist, want_title) = (
        crate::post_scan::normalize_match_text(artist),
        crate::post_scan::normalize_match_text(title),
    );
    if want_artist.is_empty() || want_title.is_empty() {
        return None;
    }
    data["data"].as_array()?.iter().find_map(|album| {
        let same_title = album["title"]
            .as_str()
            .is_some_and(|t| crate::post_scan::normalize_match_text(t) == want_title);
        let same_artist = album["artist"]["name"]
            .as_str()
            .is_some_and(|a| crate::post_scan::normalize_match_text(a) == want_artist);
        let cover = album["cover_xl"].as_str()?;
        // An album with no artwork gets a placeholder whose path has an empty image hash ("/cover//").
        (same_title && same_artist && !cover.is_empty() && !cover.contains("/cover//"))
            .then(|| cover.to_owned())
    })
}

/// Cover Art Archive front covers for an album, by its MusicBrainz release id first (the exact edition),
/// then its release group; largest first.
pub fn cover_art_archive_album_urls(
    release_id: Option<&str>,
    release_group_id: Option<&str>,
) -> Vec<String> {
    let base = cover_art_archive_base();
    let mut urls = Vec::new();
    for (kind, id) in [("release", release_id), ("release-group", release_group_id)] {
        if let Some(id) = id.map(str::trim).filter(|id| is_valid_mbid(id)) {
            urls.push(format!("{base}/{kind}/{id}/front-1200"));
            urls.push(format!("{base}/{kind}/{id}/front-500"));
        }
    }
    urls
}

/// Documents the Search Deezer Artist Image public API surface.
pub async fn search_deezer_artist_image(client: &Client, artist_name: &str) -> Option<String> {
    search_deezer_artist_match(client, artist_name)
        .await?
        .image_url
}

// ── Spotify ───────────────────────────────────────────────────────────────────

/// Documents the Get Spotify Access Token public API surface.
pub async fn get_spotify_access_token(
    client: &Client,
    client_id: &str,
    client_secret: &str,
) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let credentials = STANDARD.encode(format!("{client_id}:{client_secret}"));
    let t0 = log_request("spotify", "access_token", "client_credentials");
    let resp = client
        .post(format!("{}/api/token", spotify_accounts_base()))
        .header("Authorization", format!("Basic {credentials}"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body("grant_type=client_credentials")
        .send()
        .await
        .ok()?;
    log_response("spotify", "access_token", t0, resp.status());

    if !resp.status().is_success() {
        return None;
    }

    let data: Value = resp.json().await.ok()?;
    data["access_token"].as_str().map(str::to_owned)
}

fn pick_spotify_artist_match(artists: &[Value], artist_name: &str) -> Option<ArtistProviderMatch> {
    let target = normalize_artist_name(artist_name);
    artists.iter().find_map(|artist| {
        let canonical_name = artist["name"].as_str()?.trim();
        if normalize_artist_name(canonical_name) != target {
            return None;
        }
        let external_id = artist["id"].as_str()?.trim();
        if external_id.is_empty() {
            return None;
        }
        let image_url = artist["images"]
            .as_array()
            .and_then(|images| images.first())
            .and_then(|image| image["url"].as_str())
            .filter(|value| valid_artist_image(value))
            .map(str::to_owned);
        Some(ArtistProviderMatch {
            external_id: external_id.to_owned(),
            canonical_name: canonical_name.to_owned(),
            image_url,
            confidence: 0.9,
        })
    })
}

/// Searches Spotify with an already acquired client-credentials token.
pub async fn search_spotify_artist_match_with_token(
    client: &Client,
    client_id: &str,
    token: &str,
    artist_name: &str,
) -> Option<ArtistProviderMatch> {
    if spotify_paused(client_id) {
        return None;
    }
    let url = format!(
        "{}/v1/search?type=artist&limit=3&q={}",
        spotify_api_base(),
        urlencoding::encode(artist_name.trim())
    );
    let t0 = log_request("spotify", "artist_match", artist_name);
    let resp = client
        .get(&url)
        .header("Authorization", format!("Bearer {token}"))
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .ok()?;
    log_response("spotify", "artist_match", t0, resp.status());
    note_spotify_pause(client_id, &resp);
    if !resp.status().is_success() {
        return None;
    }
    let data: Value = resp.json().await.ok()?;
    pick_spotify_artist_match(data["artists"]["items"].as_array()?, artist_name)
}

/// Until when Spotify asked an app (its client id) to stop: it answers 429 for hours once the app's quota is
/// used up, and every request sent meanwhile is wasted. Kept in memory; a restart asks once and learns it again.
static SPOTIFY_PAUSE: std::sync::Mutex<Option<(String, std::time::Instant)>> =
    std::sync::Mutex::new(None);

/// Longest Spotify pause believed.
const SPOTIFY_MAX_PAUSE: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// True while Spotify's quota pause for this app lasts. Other keys are not affected.
pub(crate) fn spotify_paused(client_id: &str) -> bool {
    SPOTIFY_PAUSE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .is_some_and(|(id, until)| id == client_id && std::time::Instant::now() < *until)
}

/// Remembers the pause a throttled Spotify answer asks for.
fn note_spotify_pause(client_id: &str, response: &reqwest::Response) {
    let Some(pause) = crate::musicbrainz_gate::retry_after(response) else {
        return;
    };
    let pause = pause.min(SPOTIFY_MAX_PAUSE);
    tracing::info!(
        "Spotify's request quota is used up; not asking it for {} minutes",
        pause.as_secs().div_ceil(60)
    );
    *SPOTIFY_PAUSE.lock().unwrap_or_else(|p| p.into_inner()) =
        Some((client_id.to_owned(), std::time::Instant::now() + pause));
}

#[cfg(test)]
pub(crate) fn clear_spotify_pause() {
    *SPOTIFY_PAUSE.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// Searches Spotify for a conservatively validated artist identity.
pub async fn search_spotify_artist_match(
    client: &Client,
    client_id: &str,
    client_secret: &str,
    artist_name: &str,
) -> Option<ArtistProviderMatch> {
    if spotify_paused(client_id) {
        return None;
    }
    let token = get_spotify_access_token(client, client_id, client_secret).await?;
    search_spotify_artist_match_with_token(client, client_id, &token, artist_name).await
}

/// Documents the Search Spotify Artist Image public API surface.
pub async fn search_spotify_artist_image(
    client: &Client,
    client_id: &str,
    client_secret: &str,
    artist_name: &str,
) -> Option<String> {
    search_spotify_artist_match(client, client_id, client_secret, artist_name)
        .await?
        .image_url
}

// ── Metadata search (multi-provider) ─────────────────────────────────────────

/// Why a metadata-search provider was skipped in the failover chain (§
/// "Refresh Metadata rate-limit messaging" — previously a 429 from any
/// provider silently looked identical to "no matches", with nothing
/// distinguishing it from a genuine empty result for the user).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderSearchFailure {
    RateLimited,
    Unavailable,
}

/// One provider's failure during a metadata search, surfaced to the client
/// alongside whatever results the rest of the chain did find.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProviderSearchWarning {
    pub provider: String,
    pub reason: ProviderSearchFailure,
}

/// Public Metadata Search Result data shape used by BoogieBox.
#[derive(Debug, serde::Serialize)]
pub struct MetadataSearchResult {
    /// Documents the Provider public API surface.
    pub provider: String,
    /// Documents the Title public API surface.
    pub title: Option<String>,
    /// Documents the Artist public API surface.
    pub artist: Option<String>,
    /// Documents the Year public API surface.
    pub year: Option<String>,
    /// The client reads `releaseType`.
    #[serde(rename = "releaseType")]
    pub release_type: Option<String>,
    /// Documents the Genre public API surface.
    pub genre: Option<String>,
    /// The client reads `image`.
    #[serde(rename = "image")]
    pub cover_url: Option<String>,
    /// The provider's own id for this result (MusicBrainz release group, Discogs release, Spotify album).
    /// Refresh Metadata sends it back so the server can cache that result's cover.
    #[serde(rename = "providerId", skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    /// Tells namesakes apart (MusicBrainz disambiguation and area).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disambiguation: Option<String>,
    /// Documents the Tracklist public API surface.
    pub tracklist: Option<Vec<Value>>,
    /// Documents the Description public API surface.
    pub description: Option<String>,
    /// Documents the Extra public API surface.
    pub extra: Option<Value>,
}

/// Combines the results of every provider it is given keys for, without stopping early. The album-details
/// pass (`album_details`) calls it with one provider's keys at a time, in the order `provider_order` gives.
pub async fn search_metadata_combined(
    client: &Client,
    discogs_token: Option<&str>,
    spotify_client_id: Option<&str>,
    spotify_client_secret: Option<&str>,
    artist: &str,
    album: Option<&str>,
) -> Vec<MetadataSearchResult> {
    let mut results = Vec::new();

    if let Some(token) = discogs_token {
        if let Some(album_title) = album {
            if let Ok(discogs_results) =
                search_discogs_metadata(client, token, artist, album_title).await
            {
                results.extend(discogs_results);
            }
        }
    }

    if let (Some(id), Some(secret)) = (spotify_client_id, spotify_client_secret) {
        if let Ok(spotify_results) =
            search_spotify_metadata(client, id, secret, artist, album).await
        {
            results.extend(spotify_results);
        }
    }

    results
}

/// Searches for artist/album metadata as a failover chain — MusicBrainz
/// first (keyless, several candidates), then Discogs (album searches only;
/// Discogs has no artist-only search wired up here), then Spotify — stopping
/// at the first provider that returns at least one match. A provider that errors (rate limit or
/// otherwise) doesn't stop the chain, but its failure is recorded and
/// returned alongside whatever the rest of the chain found, so the client
/// can tell "genuinely no matches" apart from "a provider failed".
pub async fn search_metadata(
    client: &Client,
    musicbrainz: bool,
    discogs_token: Option<&str>,
    spotify_client_id: Option<&str>,
    spotify_client_secret: Option<&str>,
    artist: &str,
    album: Option<&str>,
) -> (Vec<MetadataSearchResult>, Vec<ProviderSearchWarning>) {
    let mut warnings = Vec::new();

    if musicbrainz {
        match search_musicbrainz_metadata(client, artist, album).await {
            Ok(results) if !results.is_empty() => return (results, warnings),
            Ok(_) => {}
            Err(reason) => warnings.push(ProviderSearchWarning {
                provider: "musicbrainz".to_owned(),
                reason,
            }),
        }
    }

    if let Some(token) = discogs_token {
        if let Some(album_title) = album {
            match search_discogs_metadata(client, token, artist, album_title).await {
                Ok(results) if !results.is_empty() => return (results, warnings),
                Ok(_) => {}
                Err(reason) => warnings.push(ProviderSearchWarning {
                    provider: "discogs".to_owned(),
                    reason,
                }),
            }
        }
    }

    if let (Some(id), Some(secret)) = (spotify_client_id, spotify_client_secret) {
        match search_spotify_metadata(client, id, secret, artist, album).await {
            Ok(results) if !results.is_empty() => return (results, warnings),
            Ok(_) => {}
            Err(reason) => warnings.push(ProviderSearchWarning {
                provider: "spotify".to_owned(),
                reason,
            }),
        }
    }

    (Vec::new(), warnings)
}

/// Search words with Lucene syntax and operators removed, lowercased so a title word like "AND" stays a word.
pub(crate) fn lucene_terms(text: &str) -> String {
    text.chars()
        .map(|c| {
            if matches!(
                c,
                '+' | '-'
                    | '&'
                    | '|'
                    | '!'
                    | '('
                    | ')'
                    | '{'
                    | '}'
                    | '['
                    | ']'
                    | '^'
                    | '"'
                    | '~'
                    | '*'
                    | '?'
                    | ':'
                    | '\\'
                    | '/'
            ) {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lowest MusicBrainz search score a Refresh Metadata candidate may have.
const MUSICBRAINZ_MIN_CANDIDATE_SCORE: i64 = 50;

/// Cover Art Archive front image for a release group (the browser loads it; 404 when there is none).
fn cover_art_archive_front(release_group_id: &str) -> String {
    format!("https://coverartarchive.org/release-group/{release_group_id}/front-250")
}

fn cover_art_archive_base() -> String {
    provider_base_url("BOOGIEBOX_COVERART_API_BASE", "https://coverartarchive.org")
}

/// Keys a Refresh Metadata cover download may need (Discogs and Spotify answer by id only with a key).
pub struct CoverKeys<'a> {
    /// Discogs personal access token.
    pub discogs_token: Option<&'a str>,
    /// Spotify app client id.
    pub spotify_id: Option<&'a str>,
    /// Spotify app client secret.
    pub spotify_secret: Option<&'a str>,
}

/// Where to download the cover of one Refresh Metadata result, largest first. Built from the provider's
/// own id, never from a URL the client sends. Empty for a malformed id, an unknown provider, or a
/// provider whose key isn't set.
pub async fn album_cover_urls_for_result(
    client: &Client,
    provider: &str,
    provider_id: &str,
    keys: &CoverKeys<'_>,
) -> Vec<String> {
    let id = provider_id.trim();
    match provider {
        "musicbrainz" if is_valid_mbid(id) => {
            let base = cover_art_archive_base();
            ["front-1200", "front-500", "front"]
                .iter()
                .map(|size| format!("{base}/release-group/{id}/{size}"))
                .collect()
        }
        "discogs" if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => {
            let Some(token) = keys.discogs_token else {
                return Vec::new();
            };
            let url = format!("{}/releases/{id}", discogs_api_base());
            let Ok(release) = discogs_get(client, token, &url).await else {
                return Vec::new();
            };
            let images = release["images"].as_array().cloned().unwrap_or_default();
            let primary = images.iter().find(|img| img["type"] == "primary");
            primary
                .or(images.first())
                .and_then(|img| img["uri"].as_str())
                .filter(|uri| !uri.is_empty())
                .map(|uri| vec![uri.to_owned()])
                .unwrap_or_default()
        }
        "spotify"
            if !id.is_empty()
                && id.len() <= 64
                && id.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            let (Some(cid), Some(secret)) = (keys.spotify_id, keys.spotify_secret) else {
                return Vec::new();
            };
            if spotify_paused(cid) {
                return Vec::new();
            }
            let Some(token) = get_spotify_access_token(client, cid, secret).await else {
                return Vec::new();
            };
            let response = client
                .get(format!("{}/v1/albums/{id}", spotify_api_base()))
                .header("Authorization", format!("Bearer {token}"))
                .header("User-Agent", USER_AGENT)
                .timeout(PROVIDER_TIMEOUT)
                .send()
                .await;
            let Ok(response) = response else {
                return Vec::new();
            };
            note_spotify_pause(cid, &response);
            if !response.status().is_success() {
                return Vec::new();
            }
            let album: Value = response.json().await.unwrap_or(Value::Null);
            // Spotify lists images largest first.
            album["images"]
                .as_array()
                .and_then(|imgs| imgs.first())
                .and_then(|img| img["url"].as_str())
                .map(|url| vec![url.to_owned()])
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// The most voted tag of a MusicBrainz search hit.
fn musicbrainz_top_tag(item: &Value) -> Option<String> {
    item["tags"]
        .as_array()?
        .iter()
        .filter_map(|tag| Some((tag["count"].as_i64().unwrap_or(0), tag["name"].as_str()?)))
        .max_by_key(|(count, _)| *count)
        .map(|(_, name)| name.to_owned())
}

/// Joins the non-empty parts that tell namesakes apart.
fn musicbrainz_disambiguation(parts: &[Option<&str>]) -> Option<String> {
    let joined = parts
        .iter()
        .flatten()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    (!joined.is_empty()).then_some(joined)
}

/// Album, single, EP or compilation from a release group's primary and secondary types.
fn musicbrainz_release_type(item: &Value) -> Option<String> {
    let compilation = item["secondary-types"]
        .as_array()
        .is_some_and(|types| types.iter().any(|t| t.as_str() == Some("Compilation")));
    if compilation {
        return Some("compilation".to_owned());
    }
    item["primary-type"]
        .as_str()
        .map(str::to_ascii_lowercase)
        .filter(|kind| matches!(kind.as_str(), "album" | "single" | "ep"))
}

/// Refresh Metadata candidates from MusicBrainz: up to five artists, or
/// release groups when `album` is given, best search score first.
async fn search_musicbrainz_metadata(
    client: &Client,
    artist: &str,
    album: Option<&str>,
) -> Result<Vec<MetadataSearchResult>, ProviderSearchFailure> {
    let artist_name: String = artist
        .chars()
        .filter(|c| !matches!(c, '"' | '\\'))
        .collect::<String>()
        .trim()
        .to_owned();
    let artist_terms = lucene_terms(artist);
    let album_terms = album.map(lucene_terms).filter(|terms| !terms.is_empty());
    if artist_name.is_empty() || artist_terms.is_empty() {
        return Ok(Vec::new());
    }
    // Loose terms, not an exact phrase: tag titles carry extras ("Ep", "[Bonus Tracks]",
    // "Pres.") that a phrase never matches. On 20 library albums: 19 found vs 10.
    let (entity, query, subject) = match (&album_terms, album) {
        (Some(terms), Some(title)) => (
            "release-group",
            format!("releasegroup:({terms}) AND artist:\"{artist_name}\""),
            format!("{artist_name} — {title}"),
        ),
        _ => (
            "artist",
            format!("artist:({artist_terms})"),
            artist_name.clone(),
        ),
    };
    let album_title = album_terms;
    let url = format!(
        "{}/{entity}/?query={}&fmt=json&limit=5",
        musicbrainz_api_base(),
        urlencoding::encode(&query)
    );
    let t0 = log_request("musicbrainz", "metadata_search", &subject);
    let response = crate::musicbrainz_gate::send(
        client
            .get(&url)
            .header("User-Agent", MUSICBRAINZ_USER_AGENT)
            .timeout(PROVIDER_TIMEOUT),
        crate::musicbrainz_gate::Priority::Foreground,
    )
    .await
    .map_err(|_| ProviderSearchFailure::Unavailable)?;
    log_response("musicbrainz", "metadata_search", t0, response.status());
    check_metabrainz_status(&response).map_err(|error| match error {
        ProviderFetchError::RateLimited => ProviderSearchFailure::RateLimited,
        _ => ProviderSearchFailure::Unavailable,
    })?;
    let data: Value = response
        .json()
        .await
        .map_err(|_| ProviderSearchFailure::Unavailable)?;
    let key = if album_title.is_some() {
        "release-groups"
    } else {
        "artists"
    };
    let hits = data[key]
        .as_array()
        .ok_or(ProviderSearchFailure::Unavailable)?;
    let confident = hits.iter().filter(|item| {
        item["score"].as_i64().unwrap_or(0) >= MUSICBRAINZ_MIN_CANDIDATE_SCORE
            && item["id"].as_str().is_some_and(is_valid_mbid)
    });
    let results = if album_title.is_some() {
        confident
            .map(|item| {
                let credit = item["artist-credit"].as_array().map(|credits| {
                    credits
                        .iter()
                        .map(|c| {
                            format!(
                                "{}{}",
                                c["name"]
                                    .as_str()
                                    .or_else(|| c["artist"]["name"].as_str())
                                    .unwrap_or(""),
                                c["joinphrase"].as_str().unwrap_or("")
                            )
                        })
                        .collect::<String>()
                });
                MetadataSearchResult {
                    provider: "musicbrainz".to_owned(),
                    title: optional_nonempty_json_string(&item["title"]),
                    artist: credit
                        .map(|c| c.trim().to_owned())
                        .filter(|c| !c.is_empty()),
                    year: item["first-release-date"]
                        .as_str()
                        .and_then(|date| date.get(..4))
                        .map(str::to_owned),
                    release_type: musicbrainz_release_type(item),
                    genre: musicbrainz_top_tag(item),
                    cover_url: item["id"].as_str().map(cover_art_archive_front),
                    provider_id: item["id"].as_str().map(str::to_owned),
                    disambiguation: musicbrainz_disambiguation(&[item["disambiguation"].as_str()]),
                    tracklist: None,
                    description: None,
                    extra: Some(item.clone()),
                }
            })
            .collect()
    } else {
        confident
            .map(|item| MetadataSearchResult {
                provider: "musicbrainz".to_owned(),
                title: optional_nonempty_json_string(&item["name"]),
                artist: optional_nonempty_json_string(&item["name"]),
                year: item["life-span"]["begin"]
                    .as_str()
                    .and_then(|date| date.get(..4))
                    .map(str::to_owned),
                release_type: None,
                genre: musicbrainz_top_tag(item),
                cover_url: None,
                provider_id: None,
                disambiguation: musicbrainz_disambiguation(&[
                    item["disambiguation"].as_str(),
                    item["area"]["name"].as_str(),
                ]),
                tracklist: None,
                description: None,
                extra: Some(item.clone()),
            })
            .collect()
    };
    Ok(results)
}

pub(crate) async fn search_discogs_metadata(
    client: &Client,
    token: &str,
    artist: &str,
    album: &str,
) -> Result<Vec<MetadataSearchResult>, ProviderSearchFailure> {
    let q = format!("{} {}", artist, album);
    let url = format!(
        "{}/database/search?type=release&q={}&per_page=5&page=1",
        discogs_api_base(),
        urlencoding::encode(q.trim())
    );

    let t0 = log_request("discogs", "metadata_search", &q);
    let resp = client
        .get(&url)
        .header("Authorization", format!("Discogs token={token}"))
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .map_err(|_| ProviderSearchFailure::Unavailable)?;
    log_response("discogs", "metadata_search", t0, resp.status());

    if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(ProviderSearchFailure::RateLimited);
    }
    if !resp.status().is_success() {
        return Err(ProviderSearchFailure::Unavailable);
    }

    let data: Value = resp
        .json()
        .await
        .map_err(|_| ProviderSearchFailure::Unavailable)?;
    let items = data["results"]
        .as_array()
        .ok_or(ProviderSearchFailure::Unavailable)?;
    tracing::debug!(
        "provider result discogs metadata_search query={q:?} hits={}",
        items.len()
    );

    let results = items
        .iter()
        .map(|item| {
            let raw_title = item["title"].as_str().unwrap_or("");
            let (result_artist, result_title) = if raw_title.contains(" - ") {
                let parts: Vec<&str> = raw_title.splitn(2, " - ").collect();
                (
                    Some(parts[0].trim().to_owned()),
                    Some(parts.get(1).copied().unwrap_or("").trim().to_owned()),
                )
            } else {
                (None, Some(raw_title.trim().to_owned()))
            };

            let cover_url = item["cover_image"]
                .as_str()
                .filter(|c| {
                    !c.is_empty()
                        && !c.contains("spacer")
                        && !c.starts_with("https://st.discogs.com")
                })
                .map(str::to_owned);

            MetadataSearchResult {
                provider: "discogs".to_owned(),
                title: result_title,
                artist: result_artist,
                year: item["year"].as_str().map(str::to_owned),
                release_type: item["format"]
                    .as_array()
                    .and_then(|f| discogs_release_type_from_formats(f)),
                genre: item["genre"]
                    .as_array()
                    .and_then(|g| g.first())
                    .and_then(|v| v.as_str())
                    .map(str::to_owned),
                cover_url,
                provider_id: item["id"].as_u64().map(|id| id.to_string()),
                disambiguation: None,
                tracklist: None,
                description: None,
                extra: Some(item.clone()),
            }
        })
        .collect();

    Ok(results)
}

pub(crate) async fn search_spotify_metadata(
    client: &Client,
    client_id: &str,
    client_secret: &str,
    artist: &str,
    album: Option<&str>,
) -> Result<Vec<MetadataSearchResult>, ProviderSearchFailure> {
    if spotify_paused(client_id) {
        return Err(ProviderSearchFailure::RateLimited);
    }
    let token = get_spotify_access_token(client, client_id, client_secret)
        .await
        .ok_or(ProviderSearchFailure::Unavailable)?;

    let q = if let Some(al) = album {
        format!("artist:{} album:{}", artist, al)
    } else {
        format!("artist:{}", artist)
    };

    let search_type = if album.is_some() { "album" } else { "artist" };
    let url = format!(
        "{}/v1/search?type={search_type}&limit=5&q={}",
        spotify_api_base(),
        urlencoding::encode(&q)
    );

    let t0 = log_request("spotify", "metadata_search", &q);
    let resp = client
        .get(&url)
        .header("Authorization", format!("Bearer {token}"))
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .map_err(|_| ProviderSearchFailure::Unavailable)?;
    log_response("spotify", "metadata_search", t0, resp.status());
    note_spotify_pause(client_id, &resp);

    if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(ProviderSearchFailure::RateLimited);
    }
    if !resp.status().is_success() {
        return Err(ProviderSearchFailure::Unavailable);
    }

    let data: Value = resp
        .json()
        .await
        .map_err(|_| ProviderSearchFailure::Unavailable)?;

    if album.is_some() {
        let items = data["albums"]["items"]
            .as_array()
            .ok_or(ProviderSearchFailure::Unavailable)?;
        let results = items
            .iter()
            .map(|item| {
                let cover_url = item["images"]
                    .as_array()
                    .and_then(|imgs| imgs.first())
                    .and_then(|img| img["url"].as_str())
                    .map(str::to_owned);

                MetadataSearchResult {
                    provider: "spotify".to_owned(),
                    title: item["name"].as_str().map(str::to_owned),
                    artist: item["artists"]
                        .as_array()
                        .and_then(|a| a.first())
                        .and_then(|a| a["name"].as_str())
                        .map(str::to_owned),
                    year: item["release_date"]
                        .as_str()
                        .map(|d| d.chars().take(4).collect()),
                    release_type: item["album_type"].as_str().map(str::to_owned),
                    genre: None,
                    cover_url,
                    provider_id: item["id"].as_str().map(str::to_owned),
                    disambiguation: None,
                    tracklist: None,
                    description: None,
                    extra: Some(item.clone()),
                }
            })
            .collect();
        Ok(results)
    } else {
        let items = data["artists"]["items"]
            .as_array()
            .ok_or(ProviderSearchFailure::Unavailable)?;
        let results = items
            .iter()
            .map(|item| {
                let cover_url = item["images"]
                    .as_array()
                    .and_then(|imgs| imgs.first())
                    .and_then(|img| img["url"].as_str())
                    .map(str::to_owned);

                MetadataSearchResult {
                    provider: "spotify".to_owned(),
                    title: item["name"].as_str().map(str::to_owned),
                    artist: item["name"].as_str().map(str::to_owned),
                    year: None,
                    release_type: None,
                    genre: item["genres"]
                        .as_array()
                        .and_then(|g| g.first())
                        .and_then(|v| v.as_str())
                        .map(str::to_owned),
                    cover_url,
                    provider_id: None,
                    disambiguation: None,
                    tracklist: None,
                    description: None,
                    extra: Some(item.clone()),
                }
            })
            .collect();
        Ok(results)
    }
}

// ── Image download ────────────────────────────────────────────────────────────

/// Documents the Download Image public API surface.
pub async fn download_image(client: &Client, url: &str) -> Option<(Vec<u8>, String)> {
    fetch_image(client, url, None).await
}

/// Downloads an image, giving up after `timeout`. A 404 is logged at debug level only: Cover Art Archive
/// answers 404 for every release without a front cover, which is routine.
pub async fn download_image_within(
    client: &Client,
    url: &str,
    timeout: std::time::Duration,
) -> Option<(Vec<u8>, String)> {
    fetch_image(client, url, Some(timeout)).await
}

async fn fetch_image(
    client: &Client,
    url: &str,
    timeout: Option<std::time::Duration>,
) -> Option<(Vec<u8>, String)> {
    let t0 = log_request("image", "download", url);
    let mut request = client.get(url).header("User-Agent", USER_AGENT);
    if let Some(timeout) = timeout {
        request = request.timeout(timeout);
    }
    let resp = match request.send().await {
        Ok(r) => r,
        Err(err) => {
            // `.ok()?` here would silently swallow the real cause (timeout,
            // TLS, DNS, connection refused) — log it so a provider-specific
            // download failure (e.g. Deezer failing while Discogs succeeds)
            // is diagnosable from server logs instead of a bare "not found".
            tracing::warn!("provider call ← image download failed url={url} error={err}");
            return None;
        }
    };
    log_response("image", "download", t0, resp.status());

    if timeout.is_some() && resp.status() == reqwest::StatusCode::NOT_FOUND {
        tracing::debug!("provider call ← image not found url={url}");
        return None;
    }
    if !resp.status().is_success() {
        tracing::warn!(
            "provider call ← image download non-success url={url} status={}",
            resp.status()
        );
        return None;
    }

    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();

    let ext = if content_type.contains("image/png") {
        ".png"
    } else if content_type.contains("image/webp") {
        ".webp"
    } else {
        ".jpg"
    };

    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() {
        return None;
    }
    Some((bytes.to_vec(), ext.to_owned()))
}

// ── Lyrics providers ──────────────────────────────────────────────────────────

/// Public Lyrics Result data shape used by BoogieBox.
#[derive(Debug)]
pub struct LyricsResult {
    /// Documents the Lyrics public API surface.
    pub lyrics: String,
    /// Documents the Source public API surface.
    pub source: String,
    /// Documents the Synced public API surface.
    pub synced: Option<Vec<SyncedLine>>,
}

/// Public Synced Line data shape used by BoogieBox.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct SyncedLine {
    /// Documents the Time public API surface.
    pub time: f64,
    /// Documents the Text public API surface.
    pub text: String,
}

fn clean_text(input: &str) -> String {
    let normalized = input.replace("\r\n", "\n");
    // Collapse 3+ newlines to 2
    let mut result = String::new();
    let mut newline_count = 0usize;
    for c in normalized.chars() {
        if c == '\n' {
            newline_count += 1;
            if newline_count <= 2 {
                result.push(c);
            }
        } else {
            newline_count = 0;
            result.push(c);
        }
    }
    result.trim().to_owned()
}

fn parse_synced_lyrics(raw: &str) -> Vec<SyncedLine> {
    let mut parsed = Vec::new();
    for line in raw.split('\n') {
        let line = line.trim();
        // Match [MM:SS.mmm] or [MM:SS]
        if !line.starts_with('[') {
            continue;
        }
        let close = match line.find(']') {
            Some(i) => i,
            None => continue,
        };
        let timestamp = &line[1..close];
        let text = line[close + 1..].trim().to_owned();
        if text.is_empty() {
            continue;
        }
        let parts: Vec<&str> = timestamp.splitn(2, ':').collect();
        if parts.len() != 2 {
            continue;
        }
        let min: f64 = parts[0].parse().unwrap_or(-1.0);
        let sec_str = parts[1];
        let (sec_int, ms_frac) = if let Some(dot) = sec_str.find('.') {
            let s: f64 = sec_str[..dot].parse().unwrap_or(-1.0);
            let ms_raw = &sec_str[dot + 1..];
            let ms: f64 = match ms_raw.len() {
                3 => ms_raw.parse::<f64>().unwrap_or(0.0),
                2 => ms_raw.parse::<f64>().unwrap_or(0.0) * 10.0,
                1 => ms_raw.parse::<f64>().unwrap_or(0.0) * 100.0,
                _ => 0.0,
            };
            (s, ms / 1000.0)
        } else {
            (sec_str.parse().unwrap_or(-1.0), 0.0)
        };
        if min < 0.0 || sec_int < 0.0 {
            continue;
        }
        parsed.push(SyncedLine {
            time: min * 60.0 + sec_int + ms_frac,
            text,
        });
    }
    parsed.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    parsed
}

/// What a lyrics provider said about one song.
#[derive(Debug)]
pub enum LyricsAnswer {
    /// The lyrics.
    Found(LyricsResult),
    /// The provider answered and has no lyrics for this song.
    NotFound,
    /// No usable answer (unreachable, rate limited, server error); says nothing about the song.
    Failed,
}

impl LyricsAnswer {
    fn found(self) -> Option<LyricsResult> {
        match self {
            Self::Found(lyrics) => Some(lyrics),
            Self::NotFound | Self::Failed => None,
        }
    }

    /// The answer an unsuccessful HTTP status stands for: a refused name counts as not found.
    fn from_error_status(status: reqwest::StatusCode) -> Self {
        match status.as_u16() {
            400 | 404 | 422 => Self::NotFound,
            _ => Self::Failed,
        }
    }
}

/// Lyrics from LRCLIB, or `None` when it has none or did not answer.
pub async fn fetch_lrclib_lyrics(
    client: &Client,
    artist: &str,
    title: &str,
) -> Option<LyricsResult> {
    ask_lrclib_lyrics(client, artist, title).await.found()
}

/// Asks LRCLIB for a song's lyrics, telling "has none" from "did not answer".
pub async fn ask_lrclib_lyrics(client: &Client, artist: &str, title: &str) -> LyricsAnswer {
    let url = format!(
        "{}/api/get?artist_name={}&track_name={}",
        lrclib_api_base(),
        urlencoding::encode(artist),
        urlencoding::encode(title)
    );

    let t0 = log_request("lrclib", "lyrics", &format!("{artist} — {title}"));
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
    else {
        return LyricsAnswer::Failed;
    };
    log_response("lrclib", "lyrics", t0, resp.status());

    if !resp.status().is_success() {
        return LyricsAnswer::from_error_status(resp.status());
    }

    let Ok(data) = resp.json::<Value>().await else {
        return LyricsAnswer::Failed;
    };
    let plain = data["plainLyrics"]
        .as_str()
        .map(clean_text)
        .filter(|s| !s.is_empty());
    let synced_raw = data["syncedLyrics"].as_str().unwrap_or("");
    let synced_lines = if !synced_raw.is_empty() {
        let lines = parse_synced_lyrics(synced_raw);
        if lines.is_empty() {
            None
        } else {
            Some(lines)
        }
    } else {
        None
    };

    if let Some(lyrics) = plain {
        return LyricsAnswer::Found(LyricsResult {
            lyrics,
            source: "lrclib".to_owned(),
            synced: synced_lines,
        });
    }
    if let Some(ref synced) = synced_lines {
        let lyrics = synced
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        return LyricsAnswer::Found(LyricsResult {
            lyrics,
            source: "lrclib".to_owned(),
            synced: synced_lines,
        });
    }
    LyricsAnswer::NotFound
}

/// Lyrics from lyrics.ovh, or `None` when it has none or did not answer.
pub async fn fetch_lyricsovh(client: &Client, artist: &str, title: &str) -> Option<LyricsResult> {
    ask_lyricsovh(client, artist, title).await.found()
}

/// Asks lyrics.ovh for a song's lyrics, telling "has none" from "did not answer".
pub async fn ask_lyricsovh(client: &Client, artist: &str, title: &str) -> LyricsAnswer {
    let url = format!(
        "{}/v1/{}/{}",
        lyrics_ovh_api_base(),
        urlencoding::encode(artist),
        urlencoding::encode(title)
    );

    let t0 = log_request("lyrics.ovh", "lyrics", &format!("{artist} — {title}"));
    let Ok(resp) = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
    else {
        return LyricsAnswer::Failed;
    };
    log_response("lyrics.ovh", "lyrics", t0, resp.status());

    if !resp.status().is_success() {
        return LyricsAnswer::from_error_status(resp.status());
    }

    let Ok(data) = resp.json::<Value>().await else {
        return LyricsAnswer::Failed;
    };
    let Some(lyrics) = data["lyrics"]
        .as_str()
        .map(clean_text)
        .filter(|s| !s.is_empty())
    else {
        return LyricsAnswer::NotFound;
    };

    LyricsAnswer::Found(LyricsResult {
        lyrics,
        source: "lyrics.ovh".to_owned(),
        synced: None,
    })
}

// ── Shared JSON helpers ──────────────────────────────────────────────────────

pub(crate) fn optional_nonempty_json_string(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn parse_deezer_related_artists(data: &Value) -> Vec<RelatedArtistCandidate> {
    data["data"]
        .as_array()
        .map(|artists| {
            artists
                .iter()
                .enumerate()
                .filter_map(|(index, artist)| {
                    let name = optional_nonempty_json_string(&artist["name"])?;
                    let external_id = artist["id"]
                        .as_str()
                        .map(str::to_owned)
                        .or_else(|| artist["id"].as_i64().map(|value| value.to_string()));
                    let image_url = artist["picture_xl"]
                        .as_str()
                        .or_else(|| artist["picture_big"].as_str())
                        .or_else(|| artist["picture_medium"].as_str())
                        .filter(|value| valid_artist_image(value))
                        .map(str::to_owned);
                    Some(RelatedArtistCandidate {
                        external_id,
                        name,
                        url: optional_nonempty_json_string(&artist["link"]),
                        image_url,
                        match_score: None,
                        rank: index + 1,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Fetches Deezer's ordered related-artist list.
pub async fn fetch_deezer_related_artists(
    client: &Client,
    artist_id: &str,
    limit: usize,
) -> Result<Vec<RelatedArtistCandidate>, String> {
    let url = format!(
        "{}/artist/{}/related?limit={}",
        deezer_api_base(),
        urlencoding::encode(artist_id.trim()),
        limit.clamp(1, 100)
    );
    let t0 = log_request("deezer", "related_artists", artist_id);
    let response = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    log_response("deezer", "related_artists", t0, response.status());
    if !response.status().is_success() {
        return Err(format!("Deezer returned {}", response.status().as_u16()));
    }
    let data: Value = response.json().await.map_err(|error| error.to_string())?;
    if data["error"].is_object() {
        return Err("Deezer request failed".to_owned());
    }
    let candidates = parse_deezer_related_artists(&data);
    tracing::debug!(
        "provider result deezer related_artists artist_id={artist_id:?} hits={}",
        candidates.len()
    );
    Ok(candidates)
}

// -- Artist Radio metadata (wip/artist-radio-v2-plan.md §3) ---------------------

/// Why a tag/similarity lookup produced nothing. `RateLimited` must stay
/// distinguishable from "the provider has no data" so callers can back off
/// instead of negative-caching a miss that was really a throttle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderFetchError {
    RateLimited,
    /// The provider wants a (valid) sign-in for this request.
    Refused,
    Failed(String),
}

impl std::fmt::Display for ProviderFetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProviderFetchError::RateLimited => write!(f, "provider rate limit exceeded"),
            ProviderFetchError::Refused => write!(f, "provider refused the sign-in"),
            ProviderFetchError::Failed(message) => write!(f, "{message}"),
        }
    }
}

const PROVIDER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// MusicBrainz requires a descriptive User-Agent with contact information.
pub(crate) const MUSICBRAINZ_USER_AGENT: &str = concat!(
    "BoogieBox/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/yossironnen/BoogieBox )"
);

/// ListenBrainz Labs similar-artists algorithm (session-based, 9000 days).
const LISTENBRAINZ_SIMILAR_ALGORITHM: &str =
    "session_based_days_9000_session_300_contribution_5_threshold_15_limit_50_skip_30";

pub(crate) fn musicbrainz_api_base() -> String {
    provider_base_url(
        "BOOGIEBOX_MUSICBRAINZ_API_BASE",
        "https://musicbrainz.org/ws/2",
    )
}

pub(crate) fn listenbrainz_api_base() -> String {
    provider_base_url(
        "BOOGIEBOX_LISTENBRAINZ_API_BASE",
        "https://api.listenbrainz.org",
    )
}

/// One of an artist's most played songs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopSong {
    pub name: String,
    /// ListenBrainz listen count (Deezer gives an order, not a count).
    pub listens: Option<u64>,
    #[serde(skip)]
    pub recording_mbid: Option<String>,
    /// The song's page: the MusicBrainz recording, or the Deezer track.
    pub url: Option<String>,
}

/// An artist's songs by ListenBrainz listen count, most listened first (all ListenBrainz has, no limit).
/// ListenBrainz answers 401 to most of these requests without a user token (since December 2026).
pub async fn fetch_listenbrainz_top_recordings(
    client: &Client,
    artist_mbid: &str,
    token: Option<&str>,
) -> Result<Vec<TopSong>, ProviderFetchError> {
    if !is_valid_mbid(artist_mbid) {
        return Err(ProviderFetchError::Failed(
            "invalid MusicBrainz id".to_owned(),
        ));
    }
    let url = format!(
        "{}/1/popularity/top-recordings-for-artist/{artist_mbid}",
        listenbrainz_api_base()
    );
    let t0 = log_request("listenbrainz", "top_recordings", artist_mbid);
    let mut request = client
        .get(&url)
        .header("User-Agent", MUSICBRAINZ_USER_AGENT)
        .timeout(PROVIDER_TIMEOUT);
    if let Some(token) = token {
        request = request.header("Authorization", format!("Token {token}"));
    }
    let response = request
        .send()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    log_response("listenbrainz", "top_recordings", t0, response.status());
    if matches!(response.status().as_u16(), 401 | 403) {
        return Err(ProviderFetchError::Refused);
    }
    check_metabrainz_status(&response)?;
    let data: Value = response
        .json()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    let mut songs: Vec<TopSong> = data
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let name = optional_nonempty_json_string(&row["recording_name"])?;
                    let listens = row["total_listen_count"].as_u64().filter(|n| *n > 0)?;
                    let mbid = optional_nonempty_json_string(&row["recording_mbid"])
                        .filter(|id| is_valid_mbid(id))
                        .map(|id| id.to_ascii_lowercase());
                    Some(TopSong {
                        url: mbid
                            .as_deref()
                            .map(|id| format!("https://musicbrainz.org/recording/{id}")),
                        name,
                        listens: Some(listens),
                        recording_mbid: mbid,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    songs.sort_by_key(|song| std::cmp::Reverse(song.listens));
    Ok(songs)
}

/// Deezer's top songs for an artist, in Deezer's order.
pub async fn fetch_deezer_artist_top(
    client: &Client,
    deezer_artist_id: &str,
    limit: usize,
) -> Result<Vec<TopSong>, ProviderFetchError> {
    let url = format!(
        "{}/artist/{}/top?limit={}",
        deezer_api_base(),
        urlencoding::encode(deezer_artist_id.trim()),
        limit.clamp(1, 100)
    );
    let t0 = log_request("deezer", "artist_top", deezer_artist_id);
    let response = client
        .get(&url)
        .header("User-Agent", USER_AGENT)
        .timeout(PROVIDER_TIMEOUT)
        .send()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    log_response("deezer", "artist_top", t0, response.status());
    if response.status().as_u16() == 429 {
        return Err(ProviderFetchError::RateLimited);
    }
    if !response.status().is_success() {
        return Err(ProviderFetchError::Failed(format!(
            "Deezer returned {}",
            response.status().as_u16()
        )));
    }
    let data: Value = response
        .json()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    if data["error"].is_object() {
        // Deezer's code 4 is its quota.
        return Err(if data["error"]["code"].as_i64() == Some(4) {
            ProviderFetchError::RateLimited
        } else {
            ProviderFetchError::Failed("Deezer request failed".to_owned())
        });
    }
    Ok(data["data"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    Some(TopSong {
                        name: optional_nonempty_json_string(&row["title"])?,
                        listens: None,
                        recording_mbid: None,
                        url: optional_nonempty_json_string(&row["link"]),
                    })
                })
                .take(limit)
                .collect()
        })
        .unwrap_or_default())
}

fn listenbrainz_labs_api_base() -> String {
    provider_base_url(
        "BOOGIEBOX_LISTENBRAINZ_LABS_API_BASE",
        "https://labs.api.listenbrainz.org",
    )
}

/// MusicBrainz IDs are UUIDs; reject anything else before it reaches a URL path.
pub fn is_valid_mbid(value: &str) -> bool {
    value.len() == 36 && value.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn json_count(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
        .unwrap_or(0)
}

fn parse_tag_counts(tags: &Value) -> Vec<(String, u64)> {
    tags.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|t| {
                    let name = t["name"].as_str()?.trim().to_owned();
                    (!name.is_empty()).then(|| (name, json_count(&t["count"])))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// MusicBrainz and ListenBrainz signal throttling with HTTP 429/503.
pub(crate) fn check_metabrainz_status(
    response: &reqwest::Response,
) -> Result<(), ProviderFetchError> {
    match response.status().as_u16() {
        429 | 503 => Err(ProviderFetchError::RateLimited),
        code if !response.status().is_success() => {
            Err(ProviderFetchError::Failed(format!("returned {code}")))
        }
        _ => Ok(()),
    }
}

/// The artist a name search settled on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistMatch {
    pub id: String,
    /// Tags as `(name, votes)`; `None` when the answer had no tag list.
    pub tags: Option<Vec<(String, u64)>>,
}

/// Resolves an artist name to a MusicBrainz ID. Only an unambiguous exact
/// (normalized) name match with a high search score is accepted; namesakes
/// produce `Ok(None)` rather than a guess. The answer carries the artist's tags when it lists any.
pub async fn search_musicbrainz_artist(
    client: &Client,
    artist_name: &str,
) -> Result<Option<ArtistMatch>, ProviderFetchError> {
    let cleaned: String = artist_name
        .chars()
        .filter(|c| !matches!(c, '"' | '\\'))
        .collect();
    if cleaned.trim().is_empty() {
        return Ok(None);
    }
    let query = format!("artist:\"{}\"", cleaned.trim());
    let url = format!(
        "{}/artist/?query={}&fmt=json&limit=5",
        musicbrainz_api_base(),
        urlencoding::encode(&query)
    );
    let t0 = log_request("musicbrainz", "artist_search", artist_name);
    let response = crate::musicbrainz_gate::send(
        client
            .get(&url)
            .header("User-Agent", MUSICBRAINZ_USER_AGENT)
            .timeout(PROVIDER_TIMEOUT),
        crate::musicbrainz_gate::Priority::Background,
    )
    .await
    .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    log_response("musicbrainz", "artist_search", t0, response.status());
    check_metabrainz_status(&response)?;
    let data: Value = response
        .json()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    let wanted = normalize_artist_name(&cleaned);
    let matches: Vec<&Value> = data["artists"]
        .as_array()
        .map(|artists| {
            artists
                .iter()
                .filter(|artist| {
                    artist["name"]
                        .as_str()
                        .is_some_and(|name| normalize_artist_name(name) == wanted)
                        && artist["score"].as_i64().unwrap_or(0) >= 90
                })
                .collect()
        })
        .unwrap_or_default();
    if matches.len() != 1 {
        return Ok(None);
    }
    let artist = matches[0];
    Ok(artist["id"]
        .as_str()
        .filter(|id| is_valid_mbid(id))
        .map(|id| ArtistMatch {
            id: id.to_owned(),
            tags: artist["tags"]
                .is_array()
                .then(|| parse_tag_counts(&artist["tags"])),
        }))
}

/// Results per page of a recording search, the most MusicBrainz gives.
pub const RECORDING_SEARCH_PAGE: usize = 100;

/// A recording a search found, credited to the artist asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingHit {
    pub id: String,
    pub title: String,
    /// MusicBrainz's search score, 0 to 100.
    pub score: i64,
    pub tags: Vec<(String, u64)>,
}

/// One page of a recording search.
#[derive(Debug, Default)]
pub struct RecordingPage {
    pub hits: Vec<RecordingHit>,
    /// Results on this page, other artists' included.
    pub returned: usize,
    /// Results on all pages.
    pub total: usize,
}

/// Searches MusicBrainz for songs of one artist by title, several at once. Only recordings whose artist credit
/// names `artist_name` are returned; matching them to the titles is the caller's job.
pub async fn search_musicbrainz_recordings(
    client: &Client,
    artist_name: &str,
    titles: &[&str],
    offset: usize,
) -> Result<RecordingPage, ProviderFetchError> {
    let clean = |text: &str| -> String {
        text.chars()
            .filter(|c| !matches!(c, '"' | '\\'))
            .collect::<String>()
            .trim()
            .to_owned()
    };
    let artist = clean(artist_name);
    let songs: Vec<String> = titles
        .iter()
        .map(|title| clean(title))
        .filter(|title| !title.is_empty())
        .map(|title| format!("\"{title}\""))
        .collect();
    let recording = match songs.as_slice() {
        _ if artist.is_empty() => return Ok(RecordingPage::default()),
        [] => return Ok(RecordingPage::default()),
        [song] => song.clone(),
        songs => format!("({})", songs.join(" OR ")),
    };
    let query = format!("artist:\"{artist}\" AND recording:{recording}");
    let path = format!(
        "recording/?query={}&limit={RECORDING_SEARCH_PAGE}&offset={offset}",
        urlencoding::encode(&query)
    );
    let Some(data) = musicbrainz_background_json(client, &path, "recording_search").await? else {
        return Ok(RecordingPage::default());
    };
    let wanted_artist = normalize_artist_name(&artist);
    let rows = data["recordings"].as_array().map_or(&[][..], Vec::as_slice);
    let hits = rows
        .iter()
        .filter(|rec| {
            rec["artist-credit"].as_array().is_some_and(|credits| {
                credits.iter().any(|c| {
                    c["name"]
                        .as_str()
                        .or_else(|| c["artist"]["name"].as_str())
                        .is_some_and(|n| normalize_artist_name(n) == wanted_artist)
                })
            })
        })
        .filter_map(|rec| {
            Some(RecordingHit {
                id: rec["id"]
                    .as_str()
                    .filter(|id| is_valid_mbid(id))?
                    .to_ascii_lowercase(),
                title: rec["title"].as_str()?.to_owned(),
                score: rec["score"].as_i64().unwrap_or(0),
                tags: parse_tag_counts(&rec["tags"]),
            })
        })
        .collect();
    let total = data["count"].as_u64().unwrap_or(0) as usize;
    Ok(RecordingPage {
        hits,
        returned: rows.len(),
        total: total.max(rows.len()),
    })
}

/// Fetches MusicBrainz's user-voted genres/tags for a recording as `(name, votes)`.
pub async fn fetch_musicbrainz_recording_tags(
    client: &Client,
    mbid: &str,
) -> Result<Vec<(String, u64)>, ProviderFetchError> {
    fetch_musicbrainz_entity_tags(client, "recording", mbid).await
}

/// Fetches MusicBrainz's user-voted genres/tags for an artist as `(name, votes)`.
pub async fn fetch_musicbrainz_artist_tags(
    client: &Client,
    mbid: &str,
) -> Result<Vec<(String, u64)>, ProviderFetchError> {
    fetch_musicbrainz_entity_tags(client, "artist", mbid).await
}

/// A MusicBrainz web-service GET from a background pass (`path_and_query` after `/ws/2/`, `fmt=json` added),
/// through the shared queue. `Ok(None)` for 404; a 429/503 is [`ProviderFetchError::RateLimited`].
pub(crate) async fn musicbrainz_background_json(
    client: &Client,
    path_and_query: &str,
    what: &str,
) -> Result<Option<Value>, ProviderFetchError> {
    let separator = if path_and_query.contains('?') {
        '&'
    } else {
        '?'
    };
    let url = format!(
        "{}/{path_and_query}{separator}fmt=json",
        musicbrainz_api_base()
    );
    let t0 = log_request("musicbrainz", what, path_and_query);
    let response = crate::musicbrainz_gate::send(
        client
            .get(&url)
            .header("User-Agent", MUSICBRAINZ_USER_AGENT)
            .timeout(PROVIDER_TIMEOUT),
        crate::musicbrainz_gate::Priority::Background,
    )
    .await
    .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    log_response("musicbrainz", what, t0, response.status());
    if response.status().as_u16() == 404 {
        return Ok(None);
    }
    check_metabrainz_status(&response)?;
    response
        .json()
        .await
        .map(Some)
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))
}

async fn fetch_musicbrainz_entity_tags(
    client: &Client,
    entity: &str,
    mbid: &str,
) -> Result<Vec<(String, u64)>, ProviderFetchError> {
    if !is_valid_mbid(mbid) {
        return Err(ProviderFetchError::Failed(
            "invalid MusicBrainz id".to_owned(),
        ));
    }
    let url = format!(
        "{}/{entity}/{mbid}?inc=tags+genres&fmt=json",
        musicbrainz_api_base()
    );
    let t0 = log_request("musicbrainz", &format!("{entity}_tags"), mbid);
    let response = crate::musicbrainz_gate::send(
        client
            .get(&url)
            .header("User-Agent", MUSICBRAINZ_USER_AGENT)
            .timeout(PROVIDER_TIMEOUT),
        crate::musicbrainz_gate::Priority::Background,
    )
    .await
    .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    log_response(
        "musicbrainz",
        &format!("{entity}_tags"),
        t0,
        response.status(),
    );
    if response.status().as_u16() == 404 {
        return Ok(Vec::new());
    }
    check_metabrainz_status(&response)?;
    let data: Value = response
        .json()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    let mut merged: Vec<(String, u64)> = parse_tag_counts(&data["tags"]);
    for (name, count) in parse_tag_counts(&data["genres"]) {
        match merged.iter_mut().find(|(existing, _)| *existing == name) {
            Some(entry) => entry.1 = entry.1.max(count),
            None => merged.push((name, count)),
        }
    }
    Ok(merged)
}

/// Fetches a MusicBrainz recording's credits: artist credit with join phrases, artist relations (remixer,
/// producer, conductor, instruments, vocals) and the composers and writers of its works. A recording
/// MusicBrainz doesn't know gives no credits.
pub async fn fetch_musicbrainz_recording_credits(
    client: &Client,
    mbid: &str,
) -> Result<Vec<boogiebox_db::credits::provider::ProviderCredit>, ProviderFetchError> {
    if !is_valid_mbid(mbid) {
        return Ok(Vec::new());
    }
    let url = format!(
        "{}/recording/{mbid}?inc=artist-credits+artist-rels+work-rels+work-level-rels&fmt=json",
        musicbrainz_api_base()
    );
    let t0 = log_request("musicbrainz", "recording_credits", mbid);
    let response = crate::musicbrainz_gate::send(
        client
            .get(&url)
            .header("User-Agent", MUSICBRAINZ_USER_AGENT)
            .timeout(PROVIDER_TIMEOUT),
        crate::musicbrainz_gate::Priority::Background,
    )
    .await
    .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    log_response("musicbrainz", "recording_credits", t0, response.status());
    if response.status().as_u16() == 404 {
        return Ok(Vec::new());
    }
    check_metabrainz_status(&response)?;
    let data: Value = response
        .json()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    Ok(boogiebox_db::credits::provider::parse_musicbrainz_recording(&data))
}

/// Album-artist spellings Discogs lists as "Various".
fn discogs_artist_key(name: &str) -> String {
    let key = boogiebox_db::credits::discogs::title_key(name);
    match key.as_str() {
        "various artists" | "various" | "va" | "v a" => "various".to_owned(),
        _ => key,
    }
}

/// True when a Discogs search hit ("Artist - Title") names exactly this album; brackets, punctuation and
/// Discogs' numbered name suffixes are ignored.
fn discogs_release_matches(result: &Value, album_artist: &str, album: &str) -> bool {
    let Some((left, right)) = result["title"].as_str().and_then(|t| t.split_once(" - ")) else {
        return false;
    };
    let title_key = boogiebox_db::credits::discogs::title_key;
    let artist = discogs_artist_key(album_artist);
    let title = title_key(album);
    !artist.is_empty()
        && !title.is_empty()
        && discogs_artist_key(left) == artist
        && title_key(right) == title
}

async fn discogs_get(client: &Client, token: &str, url: &str) -> Result<Value, ProviderFetchError> {
    let response = client
        .get(url)
        .header("Authorization", format!("Discogs token={token}"))
        .header("User-Agent", USER_AGENT)
        .timeout(PROVIDER_TIMEOUT)
        .send()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    match response.status().as_u16() {
        429 => return Err(ProviderFetchError::RateLimited),
        404 => return Ok(Value::Null),
        status if !(200..300).contains(&status) => {
            return Err(ProviderFetchError::Failed(format!("Discogs HTTP {status}")))
        }
        _ => {}
    }
    response
        .json()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))
}

/// The Discogs release that names exactly this album, best ranked first; `None` when no hit matches.
pub async fn find_discogs_release_id(
    client: &Client,
    token: &str,
    album_artist: &str,
    album: &str,
) -> Result<Option<i64>, ProviderFetchError> {
    let artist = if discogs_artist_key(album_artist) == "various" {
        "Various"
    } else {
        album_artist
    };
    let url = format!(
        "{}/database/search?type=release&artist={}&release_title={}&per_page=10&page=1",
        discogs_api_base(),
        urlencoding::encode(artist.trim()),
        urlencoding::encode(album.trim())
    );
    let t0 = log_request("discogs", "credit_release_search", album);
    let data = discogs_get(client, token, &url).await;
    log_response(
        "discogs",
        "credit_release_search",
        t0,
        if data.is_ok() { "ok" } else { "error" },
    );
    Ok(data?["results"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|hit| discogs_release_matches(hit, album_artist, album))
        .and_then(|hit| hit["id"].as_i64()))
}

/// The performers of every track of a Discogs release (an unknown release gives none).
pub async fn fetch_discogs_release_credits(
    client: &Client,
    token: &str,
    release_id: i64,
) -> Result<Vec<boogiebox_db::credits::discogs::DiscogsTrack>, ProviderFetchError> {
    let url = format!("{}/releases/{release_id}", discogs_api_base());
    let t0 = log_request("discogs", "release_credits", &release_id.to_string());
    let data = discogs_get(client, token, &url).await;
    log_response(
        "discogs",
        "release_credits",
        t0,
        if data.is_ok() { "ok" } else { "error" },
    );
    Ok(boogiebox_db::credits::discogs::parse_discogs_release(
        &data?,
    ))
}

fn parse_listenbrainz_similar_artists(
    data: &Value,
    source_mbid: &str,
    limit: usize,
) -> Vec<RelatedArtistCandidate> {
    let Some(items) = data.as_array() else {
        return Vec::new();
    };
    let usable: Vec<(&Value, String)> = items
        .iter()
        .filter_map(|item| {
            let id = item["artist_mbid"].as_str()?.trim();
            let name = item["name"].as_str()?.trim();
            (!name.is_empty() && is_valid_mbid(id) && !id.eq_ignore_ascii_case(source_mbid))
                .then(|| (item, id.to_owned()))
        })
        .collect();
    let top = usable
        .iter()
        .map(|(item, _)| item["score"].as_f64().unwrap_or(0.0))
        .fold(0.0_f64, f64::max);
    usable
        .into_iter()
        .take(limit.clamp(1, 100))
        .enumerate()
        .map(|(index, (item, id))| RelatedArtistCandidate {
            match_score: (top > 0.0)
                .then(|| (item["score"].as_f64().unwrap_or(0.0) / top).clamp(0.0, 1.0)),
            url: Some(format!("https://musicbrainz.org/artist/{id}")),
            external_id: Some(id),
            name: item["name"].as_str().unwrap_or_default().trim().to_owned(),
            image_url: None,
            rank: index + 1,
        })
        .collect()
}

/// Fetches ListenBrainz Labs' similar artists for a MusicBrainz artist id.
/// Scores are normalized against the strongest hit so they read as 0..1.
pub async fn fetch_listenbrainz_similar_artists(
    client: &Client,
    mbid: &str,
    limit: usize,
) -> Result<Vec<RelatedArtistCandidate>, ProviderFetchError> {
    if !is_valid_mbid(mbid) {
        return Err(ProviderFetchError::Failed(
            "invalid MusicBrainz id".to_owned(),
        ));
    }
    let url = format!(
        "{}/similar-artists/json?artist_mbids={mbid}&algorithm={LISTENBRAINZ_SIMILAR_ALGORITHM}",
        listenbrainz_labs_api_base()
    );
    let t0 = log_request("listenbrainz", "similar_artists", mbid);
    let response = client
        .get(&url)
        .header("User-Agent", MUSICBRAINZ_USER_AGENT)
        .timeout(PROVIDER_TIMEOUT)
        .send()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    log_response("listenbrainz", "similar_artists", t0, response.status());
    check_metabrainz_status(&response)?;
    let data: Value = response
        .json()
        .await
        .map_err(|error| ProviderFetchError::Failed(error.to_string()))?;
    Ok(parse_listenbrainz_similar_artists(&data, mbid, limit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_artist_pickers_require_exact_normalized_names() {
        let deezer = serde_json::json!([
            {"id": 1, "name": "Massive Attack Tribute", "picture_xl": "https://img/wrong.jpg"},
            {"id": 2, "name": "Massive-Attack", "picture_xl": "https://img/right.jpg"}
        ]);
        let selected = pick_deezer_artist_match(deezer.as_array().unwrap(), "Massive Attack")
            .expect("exact normalized match");
        assert_eq!(selected.external_id, "2");
        assert_eq!(selected.image_url.as_deref(), Some("https://img/right.jpg"));

        let spotify = serde_json::json!([
            {"id": "wrong", "name": "Portishead Tribute", "images": [{"url": "https://img/wrong.jpg"}]},
            {"id": "right", "name": "Portishead", "images": [{"url": "https://img/right.jpg"}]}
        ]);
        assert_eq!(
            pick_spotify_artist_match(spotify.as_array().unwrap(), "Portishead")
                .unwrap()
                .external_id,
            "right"
        );
        assert!(pick_spotify_artist_match(spotify.as_array().unwrap(), "Tricky").is_none());
    }

    #[test]
    fn discogs_picker_keeps_selected_identity_and_image_together() {
        let results = serde_json::json!([
            {"id": 11, "title": "UNKLE Tribute", "cover_image": "https://img/wrong.jpg"},
            {"id": 22, "title": "UNKLE", "cover_image": "https://img/right.jpg", "thumb": "https://img/thumb.jpg"}
        ]);
        let selected = pick_discogs_artist_match(results.as_array().unwrap(), "UNKLE").unwrap();
        assert_eq!(selected.external_id, "22");
        assert_eq!(selected.canonical_name, "UNKLE");
        assert_eq!(selected.image_url.as_deref(), Some("https://img/right.jpg"));
    }

    #[test]
    fn related_artist_parsers_preserve_rank_score_and_ids() {
        let deezer = serde_json::json!({"data": [
            {"id": 27, "name": "Daft Punk", "link": "https://deezer.com/artist/27", "picture_big": "https://img/dp.jpg"}
        ]});
        let related = parse_deezer_related_artists(&deezer);
        assert_eq!(related[0].external_id.as_deref(), Some("27"));
        assert_eq!(related[0].rank, 1);
        assert_eq!(related[0].match_score, None);

        assert!(parse_deezer_related_artists(&serde_json::json!({})).is_empty());
    }
}

/// Phase 3 of wip/server-rust-coverage-gap-plan.md: exercises the real HTTP-fetch
/// functions (as opposed to `mod tests` above, which only covers offline
/// parsing/picker logic) against a local `wiremock` server, via the
/// `BOOGIEBOX_*_API_BASE` env var overrides added to each `*_api_base()` helper.
///
/// These tests mutate process-wide env vars, so every test here holds `ENV_LOCK`
/// for its whole body to serialize against every other test in this module —
/// otherwise two tests running concurrently (the default) could each point their
/// providers at the other's mock server.
#[cfg(test)]
pub(crate) mod provider_fetch_tests {
    use super::*;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// `pub(crate)` so other modules' tests (e.g. `post_scan.rs`, which drives
    /// these same provider-fetch functions through its orchestration lanes) can
    /// serialize against this module's tests instead of racing on the same
    /// process-wide `BOOGIEBOX_*_API_BASE` env vars via a second, unrelated lock.
    pub(crate) static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn search_discogs_album_cover_returns_first_valid_cover() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DISCOGS_API_BASE", server.uri());

        Mock::given(method("GET"))
            .and(path("/database/search"))
            .and(query_param("type", "release"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "results": [{ "cover_image": "https://images.example/cover.jpg" }]
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let cover = search_discogs_album_cover(&client, "tok", "Artist", "Album").await;
        assert_eq!(cover.as_deref(), Some("https://images.example/cover.jpg"));

        std::env::remove_var("BOOGIEBOX_DISCOGS_API_BASE");
    }

    #[tokio::test]
    async fn search_discogs_album_cover_returns_none_on_server_error() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DISCOGS_API_BASE", server.uri());

        Mock::given(method("GET"))
            .and(path("/database/search"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let client = Client::new();
        let cover = search_discogs_album_cover(&client, "tok", "Artist", "Album").await;
        assert!(cover.is_none());

        std::env::remove_var("BOOGIEBOX_DISCOGS_API_BASE");
    }

    #[tokio::test]
    async fn search_deezer_artist_match_and_image_use_the_first_exact_hit() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());

        Mock::given(method("GET"))
            .and(path("/search/artist"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [
                    {"id": 1, "name": "Daft Punk Tribute", "picture_xl": "https://img/wrong.jpg"},
                    {"id": 27, "name": "Daft Punk", "picture_xl": "https://img/right.jpg"}
                ]
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let matched = search_deezer_artist_match(&client, "Daft Punk")
            .await
            .unwrap();
        assert_eq!(matched.external_id, "27");

        let image = search_deezer_artist_image(&client, "Daft Punk").await;
        assert_eq!(image.as_deref(), Some("https://img/right.jpg"));

        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
    }

    #[tokio::test]
    async fn get_spotify_access_token_succeeds_and_fails() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE", server.uri());

        Mock::given(method("POST"))
            .and(path("/api/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "access_token": "tok123" })),
            )
            .mount(&server)
            .await;

        let client = Client::new();
        let token = get_spotify_access_token(&client, "id", "secret").await;
        assert_eq!(token.as_deref(), Some("tok123"));

        std::env::remove_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE");
    }

    #[tokio::test]
    async fn search_metadata_combines_discogs_and_spotify_results() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DISCOGS_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_SPOTIFY_API_BASE", server.uri());

        Mock::given(method("GET"))
            .and(path("/database/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "results": [{ "title": "Artist - Album", "cover_image": "https://images.example/cover.jpg" }]
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "access_token": "tok123" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "albums": { "items": [] }
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let results = search_metadata_combined(
            &client,
            Some("discogs-tok"),
            Some("spotify-id"),
            Some("spotify-secret"),
            "Artist",
            Some("Album"),
        )
        .await;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].provider, "discogs");
        assert_eq!(results[0].title.as_deref(), Some("Album"));

        std::env::remove_var("BOOGIEBOX_DISCOGS_API_BASE");
        std::env::remove_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE");
        std::env::remove_var("BOOGIEBOX_SPOTIFY_API_BASE");
    }

    // -- search_metadata failover chain (MusicBrainz -> Discogs -> Spotify)

    #[tokio::test]
    async fn search_metadata_falls_through_when_musicbrainz_has_nothing() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_SPOTIFY_API_BASE", server.uri());

        Mock::given(method("GET"))
            .and(path("/artist/"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": [{ "id": "79239441-bfd5-4981-a70c-55c3f15c1287", "score": 30, "name": "Madonnas" }]
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "access_token": "tok123" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": { "items": [{ "name": "Madonna", "images": [] }] }
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let (results, warnings) = search_metadata(
            &client,
            true,
            None,
            Some("spotify-id"),
            Some("spotify-secret"),
            "Madonna",
            None,
        )
        .await;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].provider, "spotify");
        assert!(
            warnings.is_empty(),
            "a low-score (not erroring) MusicBrainz search isn't a warning"
        );

        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        std::env::remove_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE");
        std::env::remove_var("BOOGIEBOX_SPOTIFY_API_BASE");
    }

    #[tokio::test]
    async fn search_metadata_records_a_rate_limit_warning_and_keeps_failing_over() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_SPOTIFY_API_BASE", server.uri());

        Mock::given(method("GET"))
            .and(path("/artist/"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "access_token": "tok123" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": { "items": [] }
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let (results, warnings) = search_metadata(
            &client,
            true,
            None,
            Some("spotify-id"),
            Some("spotify-secret"),
            "Madonna",
            None,
        )
        .await;
        assert!(results.is_empty());
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].provider, "musicbrainz");
        assert_eq!(warnings[0].reason, ProviderSearchFailure::RateLimited);

        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        std::env::remove_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE");
        std::env::remove_var("BOOGIEBOX_SPOTIFY_API_BASE");
    }

    #[tokio::test]
    async fn musicbrainz_metadata_search_lists_artist_namesakes_to_pick_from() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        Mock::given(method("GET"))
            .and(path("/artist/"))
            .and(query_param("query", "artist:(nirvana)"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": [
                    { "id": "5b11f4ce-a62d-471e-81fc-a69a8278c7da", "score": 100, "name": "Nirvana",
                      "disambiguation": "90s US grunge band", "area": { "name": "United States" },
                      "life-span": { "begin": "1987" },
                      "tags": [{ "count": 3, "name": "rock" }, { "count": 9, "name": "grunge" }] },
                    { "id": "9282c8b4-ca0b-4c6b-b7e3-4f7762dfc4d6", "score": 100, "name": "Nirvana",
                      "disambiguation": "60s band from the UK", "area": { "name": "United Kingdom" } },
                    { "id": "not-an-id", "score": 100, "name": "Broken" },
                    { "id": "0d8ba0c2-1d43-4de0-bc0e-b0b2b1a4a6f1", "score": 20, "name": "Nirvana Tribute" }
                ]
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let (results, warnings) =
            search_metadata(&client, true, None, None, None, "Nirvana", None).await;
        assert!(warnings.is_empty());
        assert_eq!(results.len(), 2, "bad ids and weak scores are dropped");
        assert!(results.iter().all(|r| r.provider == "musicbrainz"));
        assert_eq!(results[0].title.as_deref(), Some("Nirvana"));
        assert_eq!(results[0].year.as_deref(), Some("1987"));
        assert_eq!(results[0].genre.as_deref(), Some("grunge"));
        assert_eq!(
            results[0].disambiguation.as_deref(),
            Some("90s US grunge band · United States")
        );
        assert_eq!(
            results[1].disambiguation.as_deref(),
            Some("60s band from the UK · United Kingdom")
        );
        let json = serde_json::to_value(&results[0]).unwrap();
        assert!(json.get("image").is_some() && json.get("releaseType").is_some());
        assert!(json.get("cover_url").is_none());

        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }

    #[tokio::test]
    async fn musicbrainz_metadata_search_maps_release_groups_for_albums() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let rg = "1b022e01-4da6-387b-8658-8678046e4cef";
        Mock::given(method("GET"))
            .and(path("/release-group/"))
            .and(query_param(
                "query",
                "releasegroup:(nevermind) AND artist:\"Nirvana\"",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "release-groups": [
                    { "id": rg, "score": 100, "title": "Nevermind", "primary-type": "Album",
                      "first-release-date": "1991-09-24",
                      "artist-credit": [{ "name": "Nirvana", "joinphrase": "" }],
                      "tags": [{ "count": 5, "name": "grunge" }] },
                    { "id": "6e8a7b7c-0b2a-4a4a-9b1a-0d6d3c3e2f11", "score": 90, "title": "Nevermind Hits",
                      "primary-type": "Album", "secondary-types": ["Compilation"],
                      "artist-credit": [{ "name": "Nirvana", "joinphrase": " & " }, { "name": "Friends" }] },
                    { "id": "3c2f9a1e-5b8d-4e6f-a7c9-1d2e3f4a5b6c", "score": 80, "title": "Nevermind Live",
                      "primary-type": "Broadcast", "first-release-date": "" }
                ]
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let (results, _) = search_metadata(
            &client,
            true,
            None,
            None,
            None,
            "Nirvana",
            Some("Nevermind"),
        )
        .await;
        assert_eq!(results.len(), 3);
        assert_eq!(results[0].year.as_deref(), Some("1991"));
        assert_eq!(results[0].release_type.as_deref(), Some("album"));
        assert_eq!(results[0].genre.as_deref(), Some("grunge"));
        assert_eq!(
            results[0].cover_url.as_deref(),
            Some(format!("https://coverartarchive.org/release-group/{rg}/front-250").as_str())
        );
        assert_eq!(results[0].provider_id.as_deref(), Some(rg));
        assert_eq!(results[1].release_type.as_deref(), Some("compilation"));
        assert_eq!(results[1].artist.as_deref(), Some("Nirvana & Friends"));
        assert_eq!(results[2].release_type, None);
        assert_eq!(results[2].year, None);

        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }

    #[test]
    fn lucene_terms_drop_query_syntax_and_operators() {
        assert_eq!(
            lucene_terms("Chase (Us 12\" Promo) AND [Bonus: Tracks] && C+C / Vol.2?"),
            "chase us 12 promo and bonus tracks c c vol.2"
        );
        assert_eq!(lucene_terms(" ()  "), "");
    }

    #[tokio::test]
    async fn search_metadata_maps_a_spotify_429_to_a_rate_limited_warning() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_SPOTIFY_API_BASE", server.uri());

        Mock::given(method("POST"))
            .and(path("/api/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "access_token": "tok123" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/search"))
            .respond_with(ResponseTemplate::new(429))
            .mount(&server)
            .await;

        let client = Client::new();
        // No Discogs token — Spotify is the only provider in
        // the chain, matching the real regression this was found from.
        let (results, warnings) = search_metadata(
            &client,
            false,
            None,
            Some("spotify-id"),
            Some("spotify-secret"),
            "Madonna",
            None,
        )
        .await;
        assert!(results.is_empty());
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].provider, "spotify");
        assert_eq!(warnings[0].reason, ProviderSearchFailure::RateLimited);

        std::env::remove_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE");
        std::env::remove_var("BOOGIEBOX_SPOTIFY_API_BASE");
    }

    #[tokio::test]
    async fn fetch_lrclib_lyrics_returns_plain_lyrics_and_none_when_missing() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_LRCLIB_API_BASE", server.uri());

        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "plainLyrics": "la la la"
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let result = fetch_lrclib_lyrics(&client, "Artist", "Title")
            .await
            .unwrap();
        assert_eq!(result.lyrics, "la la la");
        assert_eq!(result.source, "lrclib");

        std::env::remove_var("BOOGIEBOX_LRCLIB_API_BASE");
    }

    #[tokio::test]
    async fn fetch_lrclib_lyrics_returns_none_on_404() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_LRCLIB_API_BASE", server.uri());

        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;

        let client = Client::new();
        assert!(fetch_lrclib_lyrics(&client, "Artist", "Title")
            .await
            .is_none());

        std::env::remove_var("BOOGIEBOX_LRCLIB_API_BASE");
    }

    #[tokio::test]
    async fn lyrics_answers_tell_no_lyrics_from_no_answer() {
        let _guard = ENV_LOCK.lock().await;
        let client = Client::new();
        for (status, body, not_found) in [
            (404, serde_json::json!({}), true),
            (200, serde_json::json!({ "instrumental": true }), true),
            (429, serde_json::json!({}), false),
            (503, serde_json::json!({}), false),
        ] {
            let server = MockServer::start().await;
            std::env::set_var("BOOGIEBOX_LRCLIB_API_BASE", server.uri());
            std::env::set_var("BOOGIEBOX_LYRICS_OVH_API_BASE", server.uri());
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(status).set_body_json(body))
                .mount(&server)
                .await;
            for answer in [
                ask_lrclib_lyrics(&client, "Artist", "Title").await,
                ask_lyricsovh(&client, "Artist", "Title").await,
            ] {
                assert_eq!(
                    matches!(answer, LyricsAnswer::NotFound),
                    not_found,
                    "status {status}: {answer:?}"
                );
                assert_eq!(matches!(answer, LyricsAnswer::Failed), !not_found);
            }
        }
        std::env::remove_var("BOOGIEBOX_LRCLIB_API_BASE");
        std::env::remove_var("BOOGIEBOX_LYRICS_OVH_API_BASE");
    }

    #[tokio::test]
    async fn fetch_lyricsovh_returns_lyrics() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_LYRICS_OVH_API_BASE", server.uri());

        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "lyrics": "fallback lyrics"
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let result = fetch_lyricsovh(&client, "Artist", "Title").await.unwrap();
        assert_eq!(result.lyrics, "fallback lyrics");
        assert_eq!(result.source, "lyrics.ovh");

        std::env::remove_var("BOOGIEBOX_LYRICS_OVH_API_BASE");
    }

    #[tokio::test]
    async fn fetch_deezer_related_artists_parses_and_errors_on_server_failure() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_DEEZER_API_BASE", server.uri());

        Mock::given(method("GET"))
            .and(path("/artist/27/related"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [{"id": 5, "name": "Related Artist", "link": "https://deezer.com/artist/5", "picture_big": "https://img/r.jpg"}]
            })))
            .mount(&server)
            .await;

        let client = Client::new();
        let related = fetch_deezer_related_artists(&client, "27", 10)
            .await
            .unwrap();
        assert_eq!(related.len(), 1);
        assert_eq!(related[0].name, "Related Artist");

        std::env::remove_var("BOOGIEBOX_DEEZER_API_BASE");
    }

    const MBID_A: &str = "10adbe5e-a2c0-4bf3-8249-2b4cbf6e6ca8";
    const MBID_B: &str = "8f6bd1e4-fbe1-4f50-aa9b-94c450ec0f11";

    #[tokio::test]
    async fn search_musicbrainz_artist_accepts_only_one_confident_exact_match() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let client = Client::new();

        Mock::given(method("GET"))
            .and(path("/artist/"))
            .and(query_param("query", "artist:\"Massive Attack\""))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": [
                    { "id": MBID_A, "name": "Massive Attack", "score": 100,
                      "tags": [{ "name": "trip hop", "count": 7 }] },
                    { "id": MBID_B, "name": "Massive Attack Tribute", "score": 95 }
                ]
            })))
            .mount(&server)
            .await;
        assert_eq!(
            search_musicbrainz_artist(&client, "Massive Attack")
                .await
                .unwrap(),
            Some(ArtistMatch {
                id: MBID_A.to_owned(),
                tags: Some(vec![("trip hop".to_owned(), 7)])
            })
        );

        // Two exact namesakes → ambiguous → no guess.
        Mock::given(method("GET"))
            .and(path("/artist/"))
            .and(query_param("query", "artist:\"Nirvana\""))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": [
                    { "id": MBID_A, "name": "Nirvana", "score": 100 },
                    { "id": MBID_B, "name": "Nirvana", "score": 98 }
                ]
            })))
            .mount(&server)
            .await;
        assert_eq!(
            search_musicbrainz_artist(&client, "Nirvana").await.unwrap(),
            None
        );

        // Low score, throttling, and blank/quote-only names.
        Mock::given(method("GET"))
            .and(path("/artist/"))
            .and(query_param("query", "artist:\"Weak\""))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "artists": [{ "id": MBID_A, "name": "Weak", "score": 60 }]
            })))
            .mount(&server)
            .await;
        assert_eq!(
            search_musicbrainz_artist(&client, "Weak").await.unwrap(),
            None
        );
        Mock::given(method("GET"))
            .and(path("/artist/"))
            .and(query_param("query", "artist:\"Busy\""))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        assert_eq!(
            search_musicbrainz_artist(&client, "Busy").await,
            Err(ProviderFetchError::RateLimited)
        );
        assert_eq!(
            search_musicbrainz_artist(&client, "\"\"").await.unwrap(),
            None
        );

        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }

    #[tokio::test]
    async fn a_spotify_quota_pause_stops_requests_for_that_app_only() {
        let _guard = ENV_LOCK.lock().await;
        clear_spotify_pause();
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_SPOTIFY_API_BASE", server.uri());
        std::env::set_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE", server.uri());
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({ "access_token": "token" })),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "13366"))
            .mount(&server)
            .await;
        let client = Client::new();
        let search = |id: &'static str| {
            let client = client.clone();
            async move {
                search_spotify_metadata(&client, id, "secret", "Artist", Some("Album"))
                    .await
                    .unwrap_err()
            }
        };
        assert_eq!(
            search("paused-app").await,
            ProviderSearchFailure::RateLimited
        );
        assert!(spotify_paused("paused-app"));
        let sent = server.received_requests().await.unwrap().len();
        assert_eq!(
            search("paused-app").await,
            ProviderSearchFailure::RateLimited
        );
        assert_eq!(
            search_spotify_artist_match(&client, "paused-app", "secret", "Artist").await,
            None
        );
        assert_eq!(
            search_spotify_artist_match_with_token(&client, "paused-app", "t", "Artist").await,
            None
        );
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            sent,
            "nothing is sent during the pause"
        );
        assert!(!spotify_paused("other-app"));
        search("other-app").await;
        assert!(server.received_requests().await.unwrap().len() > sent);
        clear_spotify_pause();
        std::env::remove_var("BOOGIEBOX_SPOTIFY_API_BASE");
        std::env::remove_var("BOOGIEBOX_SPOTIFY_ACCOUNTS_BASE");
    }

    #[tokio::test]
    async fn recording_search_asks_for_several_titles_and_keeps_only_the_artists_recordings() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let client = Client::new();
        Mock::given(method("GET"))
            .and(path("/recording/"))
            .and(query_param(
                "query",
                "artist:\"AC DC\" AND recording:(\"T.N.T.\" OR \"Jailbreak\")",
            ))
            .and(query_param("limit", "100"))
            .and(query_param("offset", "100"))
            .and(query_param("fmt", "json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "count": 103,
                "recordings": [
                    { "id": MBID_A.to_uppercase(), "score": 88, "title": "T.N.T.",
                      "tags": [{ "name": "hard rock", "count": 3 }, { "name": "bad", "count": -1 }],
                      "artist-credit": [{ "artist": { "name": "AC DC" } }] },
                    { "id": MBID_B, "score": 80, "title": "Jailbreak", "artist-credit": [{ "name": "Thin Lizzy" }] },
                    { "id": "bad", "score": 80, "title": "Jailbreak", "artist-credit": [{ "name": "AC DC" }] }
                ]
            })))
            .expect(1)
            .mount(&server)
            .await;
        let page = search_musicbrainz_recordings(
            &client,
            "\"AC DC\"",
            &["T.N.T.", "\"\"", "Jailbreak"],
            100,
        )
        .await
        .unwrap();
        assert_eq!((page.returned, page.total), (3, 103));
        assert_eq!(
            page.hits,
            vec![RecordingHit {
                id: MBID_A.to_owned(),
                title: "T.N.T.".to_owned(),
                score: 88,
                tags: vec![("hard rock".to_owned(), 3), ("bad".to_owned(), 0)],
            }]
        );
        // Nothing to search for: no request.
        for (artist, title) in [("\"", "Song"), ("Artist", "\"\"")] {
            let page = search_musicbrainz_recordings(&client, artist, &[title], 0)
                .await
                .unwrap();
            assert_eq!((page.returned, page.total), (0, 0));
        }
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }

    #[tokio::test]
    async fn fetch_musicbrainz_artist_tags_merges_tags_and_genres() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let client = Client::new();

        Mock::given(method("GET"))
            .and(path(format!("/artist/{MBID_A}")))
            .and(query_param("inc", "tags genres")) // `+` decodes to a space in query strings
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "tags": [{ "name": "downtempo", "count": 12 }, { "name": "british", "count": 5 }],
                "genres": [{ "name": "downtempo", "count": 14 }, { "name": "trip hop", "count": 9 }]
            })))
            .mount(&server)
            .await;
        let tags = fetch_musicbrainz_artist_tags(&client, MBID_A)
            .await
            .unwrap();
        assert_eq!(
            tags,
            vec![
                ("downtempo".to_owned(), 14),
                ("british".to_owned(), 5),
                ("trip hop".to_owned(), 9)
            ]
        );

        Mock::given(method("GET"))
            .and(path(format!("/artist/{MBID_B}")))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        assert!(fetch_musicbrainz_artist_tags(&client, MBID_B)
            .await
            .unwrap()
            .is_empty());

        // A malformed id never reaches the network.
        assert!(matches!(
            fetch_musicbrainz_artist_tags(&client, "../../etc").await,
            Err(ProviderFetchError::Failed(_))
        ));
        assert!(!is_valid_mbid("not-a-uuid"));
        assert!(is_valid_mbid(MBID_A));

        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
    }

    #[tokio::test]
    async fn fetch_listenbrainz_similar_artists_normalizes_scores_and_skips_self() {
        let _guard = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_LISTENBRAINZ_LABS_API_BASE", server.uri());
        let client = Client::new();

        Mock::given(method("GET"))
            .and(path("/similar-artists/json"))
            .and(query_param("artist_mbids", MBID_A))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                { "artist_mbid": MBID_A, "name": "Massive Attack", "score": 9999 },
                { "artist_mbid": MBID_B, "name": "Portishead", "score": 8000 },
                { "artist_mbid": "a74b1b7f-71a5-4011-9441-d0b5e4122711", "name": "Radiohead", "score": 4000 },
                { "artist_mbid": "bad", "name": "Skipped", "score": 1 },
                { "artist_mbid": "cb67438a-7f50-4f2b-a6f1-2bb2729fd538", "name": " ", "score": 1 }
            ])))
            .mount(&server)
            .await;
        let similar = fetch_listenbrainz_similar_artists(&client, MBID_A, 10)
            .await
            .unwrap();
        assert_eq!(similar.len(), 2);
        assert_eq!(similar[0].name, "Portishead");
        assert_eq!(similar[0].external_id.as_deref(), Some(MBID_B));
        assert_eq!(similar[0].rank, 1);
        assert_eq!(similar[0].match_score, Some(1.0));
        assert!((similar[1].match_score.unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(
            fetch_listenbrainz_similar_artists(&client, MBID_A, 1)
                .await
                .unwrap()
                .len(),
            1
        );

        Mock::given(method("GET"))
            .and(query_param("artist_mbids", MBID_B))
            .respond_with(ResponseTemplate::new(429))
            .mount(&server)
            .await;
        assert_eq!(
            fetch_listenbrainz_similar_artists(&client, MBID_B, 5).await,
            Err(ProviderFetchError::RateLimited)
        );
        assert!(matches!(
            fetch_listenbrainz_similar_artists(&client, "nope", 5).await,
            Err(ProviderFetchError::Failed(_))
        ));
        assert!(parse_listenbrainz_similar_artists(&serde_json::json!({}), MBID_A, 5).is_empty());
        assert_eq!(
            format!("{}", ProviderFetchError::Failed("boom".to_owned())),
            "boom"
        );
        assert!(format!("{}", ProviderFetchError::RateLimited).contains("rate limit"));

        std::env::remove_var("BOOGIEBOX_LISTENBRAINZ_LABS_API_BASE");
    }

    #[tokio::test]
    async fn download_image_returns_bytes_and_extension() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/cover.png"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(vec![1u8, 2, 3, 4])
                    .insert_header("content-type", "image/png"),
            )
            .mount(&server)
            .await;

        let client = Client::new();
        let (bytes, ext) = download_image(&client, &format!("{}/cover.png", server.uri()))
            .await
            .unwrap();
        assert_eq!(bytes, vec![1, 2, 3, 4]);
        assert_eq!(ext, ".png");
    }
}

// ── URL encoding helper ───────────────────────────────────────────────────────

pub(crate) mod urlencoding {
    /// Documents the Encode public API surface.
    pub fn encode(s: &str) -> String {
        let mut out = String::new();
        for byte in s.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(byte as char);
                }
                _ => {
                    out.push('%');
                    out.push_str(&format!("{byte:02X}"));
                }
            }
        }
        out
    }
}
