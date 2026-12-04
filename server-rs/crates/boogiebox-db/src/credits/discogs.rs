//! Credits from Discogs tracklists (multi-artist phase A2). A library opts in (off by default) and needs a
//! Discogs token. The album is matched to a Discogs release by artist and title, and each track to a
//! tracklist entry by title, so the search rules apply: the credits may only split names the track's artist
//! text already contains, never add an artist or a role, and never override an artist list, a MusicBrainz id
//! or MusicBrainz recording credits. Releases are cached per album (artist and title, as albums are grouped)
//! for [`super::provider::CACHE_DAYS`] days.

use super::provider::{
    apply_to_track, merge_provider_credits, LookupKind, ProviderCredit, CACHE_DAYS,
};
use super::{Credit, CreditContext, CreditRole};
use crate::jobs::JobError;
use crate::music::EntityId;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// SQL true when cache row `d` belongs to album `a` (keys are the album's lowercased artist and title).
pub(crate) const CACHE_MATCHES_ALBUM_SQL: &str =
    "d.album_artist_key = LOWER(TRIM(a.album_artist)) AND d.album_key = LOWER(TRIM(a.title))";

/// One tracklist entry's performers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscogsTrack {
    /// The title as [`title_key`] gives it.
    pub title: String,
    /// Main and featured artists.
    pub credits: Vec<ProviderCredit>,
}

/// The album a track belongs to, as the scan or the stored album row names it.
#[derive(Debug, Clone, Copy)]
pub struct TrackAlbum<'a> {
    /// Album artist text (empty means "Unknown Artist", as albums are stored).
    pub album_artist: &'a str,
    /// Album title (empty means "Unknown Album").
    pub album: &'a str,
    /// Track title.
    pub title: &'a str,
}

/// An album whose Discogs credits are due: its stored artist and title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscogsCandidate {
    /// Album artist as stored.
    pub album_artist: String,
    /// Album title as stored.
    pub album: String,
}

fn defaulted<'a>(value: &'a str, default: &'a str) -> &'a str {
    let value = value.trim();
    if value.is_empty() {
        default
    } else {
        value
    }
}

/// The cache key of an album: its artist and title lowercased as SQLite's `LOWER(TRIM(..))` does.
pub fn album_key(album_artist: &str, album: &str) -> (String, String) {
    (
        defaulted(album_artist, "Unknown Artist").to_ascii_lowercase(),
        defaulted(album, "Unknown Album").to_ascii_lowercase(),
    )
}

/// A title for matching a tag title to a tracklist title: bracketed parts dropped, letters and digits only.
pub fn title_key(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut depth = 0u32;
    for c in title.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            c if c.is_alphanumeric() => out.extend(c.to_lowercase()),
            _ => out.push(' '),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A Discogs artist name without its numbered disambiguation ("Diplo (2)") or variation mark ("*").
fn clean_name(name: &str) -> String {
    let mut name = name.trim().trim_end_matches('*').trim_end();
    if let Some(open) = name.rfind(" (") {
        let inner = &name[open + 2..];
        if inner.ends_with(')') && inner[..inner.len() - 1].chars().all(|c| c.is_ascii_digit()) {
            name = name[..open].trim_end();
        }
    }
    name.to_owned()
}

fn featuring_join(join: &str) -> bool {
    let join = join.trim().to_lowercase();
    join.starts_with("feat")
        || join == "ft"
        || join.starts_with("ft.")
        || join.contains("(feat")
        || join.contains("(ft")
}

fn credit(role: CreditRole, artist: &Value) -> Option<ProviderCredit> {
    let name = clean_name(artist["name"].as_str()?);
    if name.is_empty() {
        return None;
    }
    let credited = artist["anv"]
        .as_str()
        .map(clean_name)
        .filter(|anv| !anv.is_empty())
        .unwrap_or_else(|| name.clone());
    Some(ProviderCredit {
        role,
        name,
        credited,
        mbid: None,
        sub_role: String::new(),
    })
}

fn push(out: &mut Vec<ProviderCredit>, credit: ProviderCredit) {
    let key = super::norm(&credit.name);
    if !out.iter().any(|c| super::norm(&c.name) == key) {
        out.push(credit);
    }
}

/// Main and featured artists from a Discogs `artists` list: names after a featuring join are featured.
fn performers(artists: &Value, out: &mut Vec<ProviderCredit>) {
    let mut featured = false;
    for artist in artists.as_array().into_iter().flatten() {
        let role = if featured {
            CreditRole::Featured
        } else {
            CreditRole::Main
        };
        if let Some(credit) = credit(role, artist) {
            push(out, credit);
        }
        if featuring_join(artist["join"].as_str().unwrap_or_default()) {
            featured = true;
        }
    }
}

fn featuring_role(artist: &Value) -> bool {
    artist["role"]
        .as_str()
        .is_some_and(|role| role.to_lowercase().starts_with("featuring"))
}

/// Whether a release-level credit's `tracks` field ("A1, A2", "3") names this position. Ranges are not
/// read: a credit is taken only when it names the track.
fn names_position(tracks: &str, position: &str) -> bool {
    let position = position.trim();
    !position.is_empty()
        && tracks
            .split(',')
            .any(|entry| entry.trim().eq_ignore_ascii_case(position))
}

/// Reads the performers of every track of a Discogs release (`/releases/{id}`): the track's own artists
/// (compilations), else the release artists, plus "Featuring" credits on the track or naming its position.
/// Titles that appear twice on the release are dropped, since a track could not tell them apart.
pub fn parse_discogs_release(data: &Value) -> Vec<DiscogsTrack> {
    let mut entries: Vec<&Value> = Vec::new();
    for entry in data["tracklist"].as_array().into_iter().flatten() {
        match entry["type_"].as_str().unwrap_or("track") {
            "track" => entries.push(entry),
            "index" => entries.extend(entry["sub_tracks"].as_array().into_iter().flatten()),
            _ => {}
        }
    }
    let release_featuring: Vec<&Value> = data["extraartists"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| featuring_role(a))
        .collect();
    let mut tracks: Vec<DiscogsTrack> = Vec::new();
    let mut ambiguous: Vec<String> = Vec::new();
    for entry in entries {
        let title = title_key(entry["title"].as_str().unwrap_or_default());
        if title.is_empty() {
            continue;
        }
        let mut credits = Vec::new();
        let own = entry["artists"].as_array().is_some_and(|a| !a.is_empty());
        performers(
            if own {
                &entry["artists"]
            } else {
                &data["artists"]
            },
            &mut credits,
        );
        let position = entry["position"].as_str().unwrap_or_default();
        let featuring =
            entry["extraartists"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|a| featuring_role(a))
                .chain(release_featuring.iter().copied().filter(|a| {
                    names_position(a["tracks"].as_str().unwrap_or_default(), position)
                }));
        for artist in featuring {
            if let Some(credit) = credit(CreditRole::Featured, artist) {
                push(&mut credits, credit);
            }
        }
        if tracks.iter().any(|t| t.title == title) {
            ambiguous.push(title);
        } else {
            tracks.push(DiscogsTrack { title, credits });
        }
    }
    tracks.retain(|t| !ambiguous.contains(&t.title));
    tracks
}

/// The cached performers for a track, when its album's release was fetched and the title matched.
pub fn cached_track_credits(
    conn: &Connection,
    track: TrackAlbum<'_>,
) -> rusqlite::Result<Option<Vec<ProviderCredit>>> {
    if !crate::table_exists(conn, "discogs_credit_cache") {
        return Ok(None);
    }
    let (artist_key, key) = album_key(track.album_artist, track.album);
    let payload: Option<String> = conn
        .query_row(
            "SELECT payload FROM discogs_credit_cache WHERE album_artist_key = ?1 AND album_key = ?2",
            params![artist_key, key],
            |row| row.get(0),
        )
        .optional()?;
    let Some(payload) = payload else {
        return Ok(None);
    };
    let tracks: Vec<DiscogsTrack> = serde_json::from_str(&payload).unwrap_or_default();
    let title = title_key(track.title);
    Ok(tracks
        .into_iter()
        .find(|t| t.title == title)
        .map(|t| t.credits))
}

/// Merges the album's cached Discogs credits into a track's credits when the library allows it.
pub fn with_cached_discogs_credits(
    conn: &Connection,
    credits: Vec<Credit>,
    track: TrackAlbum<'_>,
    ctx: &CreditContext,
    credit_text: &str,
) -> rusqlite::Result<Vec<Credit>> {
    if !ctx.discogs_lookups {
        return Ok(credits);
    }
    Ok(match cached_track_credits(conn, track)? {
        Some(provider) => {
            merge_provider_credits(credits, &provider, LookupKind::Discogs, credit_text)
        }
        None => credits,
    })
}

/// Stores an album's release (`None` and no tracks mark it checked with no match).
pub fn store_release(
    conn: &Connection,
    album: &DiscogsCandidate,
    release_id: Option<i64>,
    tracks: &[DiscogsTrack],
) -> rusqlite::Result<()> {
    let (artist_key, key) = album_key(&album.album_artist, &album.album);
    let payload = serde_json::to_string(tracks).unwrap_or_else(|_| "[]".to_owned());
    conn.execute(
        "INSERT INTO discogs_credit_cache(album_artist_key, album_key, release_id, payload, fetched_at)
         VALUES(?1, ?2, ?3, ?4, datetime('now'))
         ON CONFLICT(album_artist_key, album_key) DO UPDATE SET
           release_id = excluded.release_id, payload = excluded.payload, fetched_at = excluded.fetched_at",
        params![artist_key, key, release_id, payload],
    )?;
    Ok(())
}

/// SQL for the tracks a Discogs release could help: in a library that opted in, on a named album, with an
/// artist text the rules could split, no performers from an artist list, a MusicBrainz id or a MusicBrainz
/// recording, and no MusicBrainz recording lookup still due.
fn candidates_from() -> String {
    format!(
        "FROM tracks t
         JOIN libraries l ON l.id = t.library_id
         JOIN albums a ON a.id = t.album_id
         LEFT JOIN discogs_credit_cache d ON {CACHE_MATCHES_ALBUM_SQL}
         WHERE l.credit_lookup_discogs = 1
           AND a.title <> 'Unknown Album' AND a.album_artist <> 'Unknown Artist'
           AND {}
           AND NOT EXISTS (SELECT 1 FROM track_artists ta WHERE ta.track_id = t.id
                           AND ta.role IN ('main', 'featured')
                           AND ta.source IN ('tag', 'mbid', 'mb_recording', 'mb_search'))
           AND NOT (t.musicbrainz_recording_source IS 'tag' AND l.credit_lookup_exact = 1
                    AND NOT EXISTS (SELECT 1 FROM provider_credit_cache pc
                                    WHERE pc.recording_id = t.musicbrainz_recording_id))",
        super::provider::MAY_SPLIT_SQL
    )
}

/// Albums whose Discogs release was never looked up, or not for [`CACHE_DAYS`] days.
pub fn list_albums_needing_discogs_credits(
    conn: &Connection,
    limit: i64,
) -> rusqlite::Result<Vec<DiscogsCandidate>> {
    let sql = format!(
        "SELECT MIN(a.album_artist), MIN(a.title) {}
           AND (d.album_key IS NULL OR d.fetched_at < datetime('now', ?1))
         GROUP BY LOWER(TRIM(a.album_artist)), LOWER(TRIM(a.title))
         LIMIT ?2",
        candidates_from()
    );
    conn.prepare(&sql)?
        .query_map(params![format!("-{CACHE_DAYS} days"), limit], |row| {
            Ok(DiscogsCandidate {
                album_artist: row.get(0)?,
                album: row.get(1)?,
            })
        })?
        .collect()
}

/// `(checked, total)` albums for the Discogs lookup's progress line.
pub fn discogs_credit_progress(conn: &Connection) -> rusqlite::Result<(i64, i64)> {
    if !crate::table_exists(conn, "discogs_credit_cache") {
        return Ok((0, 0));
    }
    let sql = format!(
        "SELECT COUNT(DISTINCT LOWER(TRIM(a.album_artist)) || char(31) || LOWER(TRIM(a.title))),
                COUNT(DISTINCT CASE WHEN d.album_key IS NOT NULL
                      THEN LOWER(TRIM(a.album_artist)) || char(31) || LOWER(TRIM(a.title)) END)
         {}",
        candidates_from()
    );
    conn.query_row(&sql, [], |row| {
        Ok((row.get::<_, i64>(1)?, row.get::<_, i64>(0)?))
    })
}

/// Re-links every track of the album with its cached credits. Returns how many tracks changed.
pub fn apply_to_album(conn: &Connection, album: &DiscogsCandidate) -> Result<usize, JobError> {
    let (artist_key, key) = album_key(&album.album_artist, &album.album);
    let tracks: Vec<EntityId> = conn
        .prepare(
            "SELECT t.id FROM tracks t JOIN albums a ON a.id = t.album_id
             WHERE LOWER(TRIM(a.album_artist)) = ?1 AND LOWER(TRIM(a.title)) = ?2",
        )?
        .query_map(params![artist_key, key], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let ctx = CreditContext::load(conn)?;
    let mut changed = 0;
    for track_id in tracks {
        if apply_to_track(conn, &track_id, &ctx)? {
            changed += 1;
        }
    }
    Ok(changed)
}

/// Migration `2026-12-05-discogs-credits`: the per-album release cache and the library switch (off).
pub(crate) fn ensure_discogs_credits_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS discogs_credit_cache (
           album_artist_key TEXT NOT NULL,
           album_key        TEXT NOT NULL,
           release_id       INTEGER,
           payload          TEXT NOT NULL,
           fetched_at       TEXT NOT NULL DEFAULT (datetime('now')),
           PRIMARY KEY (album_artist_key, album_key)
         ) WITHOUT ROWID;",
    )?;
    if crate::table_exists(conn, "libraries")
        && !crate::column_exists(conn, "libraries", "credit_lookup_discogs")?
    {
        conn.execute_batch(
            "ALTER TABLE libraries ADD COLUMN credit_lookup_discogs INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
