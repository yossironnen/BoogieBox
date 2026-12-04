//! Credits from MusicBrainz recordings (phase A2). The files win: a provider never replaces credits a file
//! lists one per artist (`tag`, `mbid`) or a role tag. An exact lookup (the file carries the recording id)
//! may replace an unsplit or rule-split artist text and fill roles the file has no tag for. A lookup by
//! search may only split names the artist text already contains.

use super::{add, Credit, CreditContext, CreditRole, CreditTags, ResolvedCredit};
use crate::jobs::JobError;
use crate::music::EntityId;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Days before a cached recording's credits are fetched again.
pub const CACHE_DAYS: i64 = 180;

/// One credit a provider gives for a recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCredit {
    /// Role on the recording.
    pub role: CreditRole,
    /// The artist's own name at the provider.
    pub name: String,
    /// The name as credited on this recording (may differ, e.g. "Pharrell" for "Pharrell Williams").
    #[serde(default)]
    pub credited: String,
    /// MusicBrainz artist id.
    pub mbid: Option<String>,
    /// Instrument or vocal part for a performer.
    #[serde(default)]
    pub sub_role: String,
}

/// How a track's recording id was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupKind {
    /// The file's tags carry it.
    Exact,
    /// A strict MusicBrainz search found it.
    Matched,
    /// The album matched a Discogs release and the track a tracklist title (search rules apply).
    Discogs,
}

impl LookupKind {
    fn source(self) -> &'static str {
        match self {
            Self::Exact => "mb_recording",
            Self::Matched => "mb_search",
            Self::Discogs => "discogs",
        }
    }
}

/// A library's provider-credit switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySwitches {
    /// MusicBrainz credits for recording ids from tags (default on).
    pub exact: bool,
    /// MusicBrainz credits for recording ids a search found (default off).
    pub matched: bool,
    /// Credits from Discogs tracklists (default off; needs a Discogs token).
    pub discogs: bool,
}

/// The library's switches; `None` when the library (or, on an old schema, the columns) doesn't exist.
pub fn library_switches(
    conn: &Connection,
    library_id: &EntityId,
) -> rusqlite::Result<Option<LibrarySwitches>> {
    if !crate::column_exists(conn, "libraries", "credit_lookup_exact")? {
        return Ok(None);
    }
    let discogs = if crate::column_exists(conn, "libraries", "credit_lookup_discogs")? {
        "credit_lookup_discogs"
    } else {
        "0"
    };
    conn.query_row(
        &format!(
            "SELECT credit_lookup_exact, credit_lookup_matched, {discogs} FROM libraries WHERE id = ?1"
        ),
        [library_id],
        |row| {
            Ok(LibrarySwitches {
                exact: row.get::<_, i64>(0)? != 0,
                matched: row.get::<_, i64>(1)? != 0,
                discogs: row.get::<_, i64>(2)? != 0,
            })
        },
    )
    .optional()
}

/// Saves the library's switches and re-links its tracks that have provider credits cached, so turning a
/// source on or off takes effect without a rescan. Returns `false` when the library doesn't exist.
pub fn set_library_switches(
    conn: &Connection,
    library_id: &EntityId,
    switches: LibrarySwitches,
) -> Result<bool, JobError> {
    let changed = conn.execute(
        "UPDATE libraries SET credit_lookup_exact = ?1, credit_lookup_matched = ?2, credit_lookup_discogs = ?3
         WHERE id = ?4",
        params![
            switches.exact,
            switches.matched,
            switches.discogs,
            library_id
        ],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    let tracks: Vec<EntityId> = conn
        .prepare(&format!(
            "SELECT t.id FROM tracks t LEFT JOIN albums a ON a.id = t.album_id
             WHERE t.library_id = ?1
               AND (EXISTS (SELECT 1 FROM provider_credit_cache c WHERE c.recording_id = t.musicbrainz_recording_id)
                    OR EXISTS (SELECT 1 FROM discogs_credit_cache d
                               WHERE {}))",
            super::discogs::CACHE_MATCHES_ALBUM_SQL
        ))?
        .query_map([library_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let ctx = CreditContext::load(conn)?;
    for track_id in tracks {
        apply_to_track(conn, &track_id, &ctx)?;
    }
    Ok(true)
}

fn performer(role: CreditRole) -> bool {
    matches!(role, CreditRole::Main | CreditRole::Featured)
}

fn mentions(text: &str, name: &str) -> bool {
    !name.trim().is_empty() && text.to_lowercase().contains(&name.trim().to_lowercase())
}

/// Merges a recording's provider credits into the credits read from a file.
pub fn merge_provider_credits(
    file: Vec<Credit>,
    provider: &[ProviderCredit],
    kind: LookupKind,
    credit_text: &str,
) -> Vec<Credit> {
    // Performers a file lists one by one stay; so do those a MusicBrainz recording already gave (Discogs
    // merges after MusicBrainz).
    let file_listed = file.iter().any(|c| {
        performer(c.role) && matches!(c.source, "tag" | "mbid" | "mb_recording" | "mb_search")
    });
    let provider_performers: Vec<&ProviderCredit> =
        provider.iter().filter(|p| performer(p.role)).collect();
    let replace = !file_listed
        && !provider_performers.is_empty()
        && match kind {
            LookupKind::Exact => true,
            LookupKind::Matched | LookupKind::Discogs => {
                provider_performers.len() > 1
                    && provider_performers.iter().all(|p| {
                        mentions(credit_text, &p.credited) || mentions(credit_text, &p.name)
                    })
            }
        };
    let to_credit = |p: &ProviderCredit| Credit {
        role: p.role,
        name: p.name.clone(),
        mbid: p.mbid.clone(),
        sub_role: p.sub_role.clone(),
        source: kind.source(),
    };
    let mut out: Vec<Credit> = Vec::new();
    if replace && kind == LookupKind::Exact {
        for p in &provider_performers {
            add(&mut out, to_credit(p));
        }
    } else if replace {
        // A split keeps the text's spelling ("D-Mob", not the provider's "D Mob", so no second artist row)
        // and its order (the first named stays the track's artist).
        let lower = credit_text.to_lowercase();
        let mut split: Vec<(usize, Credit)> = provider_performers
            .iter()
            .map(|p| {
                let spelling = if mentions(credit_text, &p.credited) {
                    &p.credited
                } else {
                    &p.name
                };
                let at = lower
                    .find(&spelling.trim().to_lowercase())
                    .unwrap_or(usize::MAX);
                let mut credit = to_credit(p);
                credit.name = spelling.trim().to_owned();
                (at, credit)
            })
            .collect();
        split.sort_by_key(|(at, c)| (c.role != CreditRole::Main, *at));
        for (_, credit) in split {
            add(&mut out, credit);
        }
    } else {
        for c in file.iter().filter(|c| performer(c.role)) {
            add(&mut out, c.clone());
        }
    }
    for c in file.iter().filter(|c| !performer(c.role)) {
        add(&mut out, c.clone());
    }
    if kind == LookupKind::Exact {
        for p in provider.iter().filter(|p| !performer(p.role)) {
            let tagged = file
                .iter()
                .any(|c| c.role == p.role && c.source == "role_tag");
            if !tagged {
                add(&mut out, to_credit(p));
            }
        }
    }
    out
}

/// Cached credits for a recording (`None` when never fetched; an empty list when MusicBrainz gave none).
pub fn cached_credits(
    conn: &Connection,
    recording_id: &str,
) -> rusqlite::Result<Option<Vec<ProviderCredit>>> {
    if !crate::table_exists(conn, "provider_credit_cache") {
        return Ok(None);
    }
    let payload: Option<String> = conn
        .query_row(
            "SELECT payload FROM provider_credit_cache WHERE recording_id = ?1",
            [recording_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(payload.map(|raw| serde_json::from_str(&raw).unwrap_or_default()))
}

/// Stores a recording's credits (an empty list marks it checked).
pub fn store_credits(
    conn: &Connection,
    recording_id: &str,
    credits: &[ProviderCredit],
) -> rusqlite::Result<()> {
    let payload = serde_json::to_string(credits).unwrap_or_else(|_| "[]".to_owned());
    conn.execute(
        "INSERT INTO provider_credit_cache(recording_id, payload, fetched_at) VALUES(?1, ?2, datetime('now'))
         ON CONFLICT(recording_id) DO UPDATE SET payload = excluded.payload, fetched_at = excluded.fetched_at",
        params![recording_id, payload],
    )?;
    Ok(())
}

/// Credits for a scanned track: the file's own, merged with the cached recording credits when the library
/// allows that kind of lookup. Nothing is fetched here.
pub fn with_cached_provider_credits(
    conn: &Connection,
    file: Vec<Credit>,
    recording: Option<(&str, LookupKind)>,
    ctx: &CreditContext,
    credit_text: &str,
) -> rusqlite::Result<Vec<Credit>> {
    let Some((recording_id, kind)) = recording else {
        return Ok(file);
    };
    let allowed = match kind {
        LookupKind::Exact => ctx.exact_lookups,
        LookupKind::Matched => ctx.matched_lookups,
        LookupKind::Discogs => ctx.discogs_lookups,
    };
    if !allowed {
        return Ok(file);
    }
    Ok(match cached_credits(conn, recording_id)? {
        Some(provider) => merge_provider_credits(file, &provider, kind, credit_text),
        None => file,
    })
}

/// SQL true for an artist text the rules (any separator, on or off) could split.
pub(crate) const MAY_SPLIT_SQL: &str =
    "(LOWER(t.artist_credit) LIKE '% feat%' OR LOWER(t.artist_credit) LIKE '% ft%'
     OR LOWER(t.artist_credit) LIKE '%(feat%' OR LOWER(t.artist_credit) LIKE '%(ft%'
     OR t.artist_credit LIKE '%&%' OR t.artist_credit LIKE '%,%' OR t.artist_credit LIKE '%;%'
     OR t.artist_credit LIKE '%/%' OR LOWER(t.artist_credit) LIKE '% x %'
     OR LOWER(t.artist_credit) LIKE '% vs%' OR LOWER(t.artist_credit) LIKE '% with %')";

fn candidates_where() -> String {
    format!(
        "t.musicbrainz_recording_id IS NOT NULL
         AND ((t.musicbrainz_recording_source = 'tag' AND l.credit_lookup_exact = 1)
              OR (t.musicbrainz_recording_source = 'search' AND l.credit_lookup_matched = 1 AND {MAY_SPLIT_SQL}))"
    )
}

/// Recording ids whose credits were never fetched, or not for [`CACHE_DAYS`] days, for tracks whose library
/// allows the lookup. A search-found id counts only when the artist text could be split.
pub fn list_recordings_needing_credits(
    conn: &Connection,
    limit: i64,
) -> rusqlite::Result<Vec<String>> {
    let sql = format!(
        "SELECT DISTINCT t.musicbrainz_recording_id
         FROM tracks t JOIN libraries l ON l.id = t.library_id
         LEFT JOIN provider_credit_cache c ON c.recording_id = t.musicbrainz_recording_id
         WHERE {} AND (c.recording_id IS NULL OR c.fetched_at < datetime('now', ?1))
         LIMIT ?2",
        candidates_where()
    );
    conn.prepare(&sql)?
        .query_map(params![format!("-{CACHE_DAYS} days"), limit], |row| {
            row.get(0)
        })?
        .collect()
}

/// `(checked, total)` recordings for the lookup's progress line.
pub fn credit_lookup_progress(conn: &Connection) -> rusqlite::Result<(i64, i64)> {
    let sql = format!(
        "SELECT COUNT(DISTINCT t.musicbrainz_recording_id),
                COUNT(DISTINCT CASE WHEN c.recording_id IS NOT NULL THEN t.musicbrainz_recording_id END)
         FROM tracks t JOIN libraries l ON l.id = t.library_id
         LEFT JOIN provider_credit_cache c ON c.recording_id = t.musicbrainz_recording_id
         WHERE {}",
        candidates_where()
    );
    conn.query_row(&sql, [], |row| {
        Ok((row.get::<_, i64>(1)?, row.get::<_, i64>(0)?))
    })
}

/// Re-links every track of a recording using its cached credits. Returns how many tracks changed.
pub fn apply_to_recording(conn: &Connection, recording_id: &str) -> Result<usize, JobError> {
    let tracks: Vec<EntityId> = conn
        .prepare("SELECT id FROM tracks WHERE musicbrainz_recording_id = ?1")?
        .query_map([recording_id], |row| row.get(0))?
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

/// Re-links one track without its file: the file's credits come from the links the last scan wrote (artist
/// lists, role tags) or from splitting the stored artist text again, then the cached provider credits merge in.
/// `(artist_credit, title, recording id, recording source, library, main artist, album artist, album)`.
type TrackRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    EntityId,
    Option<EntityId>,
    Option<String>,
    Option<String>,
);

pub(crate) fn apply_to_track(
    conn: &Connection,
    track_id: &EntityId,
    ctx: &CreditContext,
) -> Result<bool, JobError> {
    let row: Option<TrackRow> = conn
        .query_row(
            "SELECT t.artist_credit, t.title, t.musicbrainz_recording_id, t.musicbrainz_recording_source,
                    t.library_id, t.artist_id, a.album_artist, a.title
             FROM tracks t LEFT JOIN albums a ON a.id = t.album_id WHERE t.id = ?1",
            [track_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )
        .optional()?;
    let Some((
        credit_text,
        title,
        recording_id,
        source,
        library_id,
        current_main,
        album_artist,
        album,
    )) = row
    else {
        return Ok(false);
    };
    let recording = match (recording_id.as_deref(), source.as_deref()) {
        (Some(id), Some("tag")) => Some((id, LookupKind::Exact)),
        (Some(id), Some("search")) => Some((id, LookupKind::Matched)),
        _ => None,
    };
    let mut lib_ctx = ctx.clone();
    lib_ctx.use_library_switches(conn, &library_id)?;

    let stored: Vec<(String, String, String, String)> = conn
        .prepare(
            "SELECT role, credited_name, sub_role, source FROM track_artists
             WHERE track_id = ?1 AND source IN ('tag', 'mbid', 'role_tag')
             ORDER BY position",
        )?
        .query_map([track_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut file: Vec<Credit> = Vec::new();
    let listed = stored
        .iter()
        .any(|(role, _, _, _)| role == "main" || role == "featured");
    if listed {
        for role in [CreditRole::Main, CreditRole::Featured] {
            for (r, name, sub_role, source) in &stored {
                if r == role.as_str() {
                    add(
                        &mut file,
                        Credit {
                            role,
                            name: name.clone(),
                            mbid: None,
                            sub_role: sub_role.clone(),
                            source: if source == "mbid" { "mbid" } else { "tag" },
                        },
                    );
                }
            }
        }
    } else {
        for credit in super::track_credits(&credit_text, &title, &CreditTags::default(), ctx) {
            if performer(credit.role) {
                add(&mut file, credit);
            }
        }
    }
    for (role, name, sub_role, _) in stored.iter().filter(|(_, _, _, s)| s == "role_tag") {
        if let Some(role) = CreditRole::parse(role) {
            add(
                &mut file,
                Credit {
                    role,
                    name: name.clone(),
                    mbid: None,
                    sub_role: sub_role.clone(),
                    source: "role_tag",
                },
            );
        }
    }

    let merged = with_cached_provider_credits(conn, file, recording, &lib_ctx, &credit_text)?;
    let merged = super::discogs::with_cached_discogs_credits(
        conn,
        merged,
        super::discogs::TrackAlbum {
            album_artist: album_artist.as_deref().unwrap_or_default(),
            album: album.as_deref().unwrap_or_default(),
            title: &title,
        },
        &lib_ctx,
        &credit_text,
    )?;
    let mut resolved = super::resolve_credits(conn, merged)?;
    // A locked (edited or merged) main artist stays.
    let locked: Option<String> = match &current_main {
        Some(main) => conn
            .query_row(
                "SELECT name FROM artists WHERE id = ?1 AND metadata_locked = 1",
                [main],
                |row| row.get(0),
            )
            .optional()?,
        None => None,
    };
    if let (Some(name), Some(main)) = (locked, &current_main) {
        resolved.retain(|r| r.credit.role != CreditRole::Main);
        resolved.insert(
            0,
            ResolvedCredit {
                credit: Credit {
                    role: CreditRole::Main,
                    name,
                    mbid: None,
                    sub_role: String::new(),
                    source: "tag",
                },
                artist_id: main.clone(),
            },
        );
    }
    let Some(new_main) = resolved
        .iter()
        .find(|r| r.credit.role == CreditRole::Main)
        .map(|r| r.artist_id.clone())
    else {
        return Ok(false);
    };
    let before: Vec<(String, String, String, String)> = links(conn, track_id)?;
    super::replace_track_artists(conn, track_id, &resolved)?;
    conn.execute(
        "UPDATE tracks SET artist_id = ?1 WHERE id = ?2 AND artist_id IS NOT ?1",
        params![new_main, track_id],
    )?;
    let after = links(conn, track_id)?;
    if before != after {
        refresh_fts_artist(conn, track_id, &credit_text, &resolved)?;
    }
    Ok(before != after)
}

fn links(
    conn: &Connection,
    track_id: &EntityId,
) -> rusqlite::Result<Vec<(String, String, String, String)>> {
    conn.prepare(
        "SELECT CAST(artist_id AS TEXT), role, sub_role, source FROM track_artists
         WHERE track_id = ?1 ORDER BY role, artist_id, sub_role",
    )?
    .query_map([track_id], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?
    .collect()
}

/// Search finds the track by every main and featured artist, as after a scan.
fn refresh_fts_artist(
    conn: &Connection,
    track_id: &EntityId,
    credit_text: &str,
    resolved: &[ResolvedCredit],
) -> rusqlite::Result<()> {
    let mut text = credit_text.trim().to_owned();
    for credit in resolved
        .iter()
        .map(|r| &r.credit)
        .filter(|c| performer(c.role))
    {
        if !text.to_lowercase().contains(&credit.name.to_lowercase()) {
            text.push(' ');
            text.push_str(&credit.name);
        }
    }
    conn.execute(
        "UPDATE tracks_fts SET artist = ?1 WHERE rowid = (SELECT rowid FROM tracks WHERE id = ?2)",
        params![text, track_id],
    )?;
    Ok(())
}

/// Migration `2026-12-04-provider-credits`: the per-recording credit cache, where a track's recording id came
/// from, and the per-library lookup switches (exact on, search matches off).
pub(crate) fn ensure_provider_credits_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS provider_credit_cache (
           recording_id TEXT PRIMARY KEY,
           payload      TEXT NOT NULL,
           fetched_at   TEXT NOT NULL DEFAULT (datetime('now'))
         ) WITHOUT ROWID;",
    )?;
    if crate::table_exists(conn, "tracks")
        && !crate::column_exists(conn, "tracks", "musicbrainz_recording_source")?
    {
        // Unknown for ids already stored: the next scan marks those from tags.
        conn.execute_batch("ALTER TABLE tracks ADD COLUMN musicbrainz_recording_source TEXT;")?;
    }
    if crate::table_exists(conn, "libraries") {
        for (column, default) in [("credit_lookup_exact", 1), ("credit_lookup_matched", 0)] {
            if !crate::column_exists(conn, "libraries", column)? {
                conn.execute_batch(&format!(
                    "ALTER TABLE libraries ADD COLUMN {column} INTEGER NOT NULL DEFAULT {default};"
                ))?;
            }
        }
    }
    Ok(())
}

/// Reads the credits of a MusicBrainz recording (`/ws/2/recording/{id}?inc=artist-credits+artist-rels+
/// work-rels+work-level-rels`): the artist credit (names after a "feat." join phrase are featured), then
/// remixer, producer, conductor, instrument and vocal relations, and the composers and writers of the works
/// it performs.
pub fn parse_musicbrainz_recording(data: &serde_json::Value) -> Vec<ProviderCredit> {
    let mut out: Vec<ProviderCredit> = Vec::new();
    let push = |out: &mut Vec<ProviderCredit>, credit: ProviderCredit| {
        let key = super::norm(&credit.name);
        if key.is_empty() {
            return;
        }
        let dup = out.iter().any(|c| {
            super::norm(&c.name) == key
                && c.sub_role == credit.sub_role
                && (c.role == credit.role
                    || (credit.role == CreditRole::Featured && c.role == CreditRole::Main))
        });
        if !dup {
            out.push(credit);
        }
    };
    let mut featured = false;
    for credit in data["artist-credit"].as_array().into_iter().flatten() {
        let name = credit["artist"]["name"]
            .as_str()
            .or_else(|| credit["name"].as_str())
            .unwrap_or_default();
        push(
            &mut out,
            ProviderCredit {
                role: if featured {
                    CreditRole::Featured
                } else {
                    CreditRole::Main
                },
                name: name.trim().to_owned(),
                credited: credit["name"].as_str().unwrap_or(name).trim().to_owned(),
                mbid: credit["artist"]["id"].as_str().map(str::to_ascii_lowercase),
                sub_role: String::new(),
            },
        );
        let join = credit["joinphrase"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase();
        if [
            " feat",
            "feat.",
            " ft.",
            " ft ",
            "featuring",
            "(feat",
            "(ft",
        ]
        .iter()
        .any(|marker| join.contains(marker))
        {
            featured = true;
        }
    }
    let artist_relation = |rel: &serde_json::Value| -> Option<(String, Option<String>)> {
        let name = rel["artist"]["name"].as_str()?.trim().to_owned();
        Some((
            name,
            rel["artist"]["id"].as_str().map(str::to_ascii_lowercase),
        ))
    };
    for rel in data["relations"].as_array().into_iter().flatten() {
        let kind = rel["type"].as_str().unwrap_or_default();
        if rel["target-type"].as_str() == Some("work") {
            for work_rel in rel["work"]["relations"].as_array().into_iter().flatten() {
                if matches!(work_rel["type"].as_str(), Some("composer" | "writer")) {
                    if let Some((name, mbid)) = artist_relation(work_rel) {
                        push(
                            &mut out,
                            ProviderCredit {
                                role: CreditRole::Composer,
                                credited: name.clone(),
                                name,
                                mbid,
                                sub_role: String::new(),
                            },
                        );
                    }
                }
            }
            continue;
        }
        let role = match kind {
            "remixer" => CreditRole::Remixer,
            "producer" => CreditRole::Producer,
            "conductor" => CreditRole::Conductor,
            "instrument" | "vocal" => CreditRole::Performer,
            _ => continue,
        };
        let Some((name, mbid)) = artist_relation(rel) else {
            continue;
        };
        let sub_role = if role == CreditRole::Performer {
            rel["attributes"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|a| a.as_str())
                .unwrap_or(if kind == "vocal" {
                    "vocals"
                } else {
                    "instrument"
                })
                .to_lowercase()
        } else {
            String::new()
        };
        push(
            &mut out,
            ProviderCredit {
                role,
                credited: name.clone(),
                name,
                mbid,
                sub_role,
            },
        );
    }
    out
}

#[cfg(test)]
mod tests;
