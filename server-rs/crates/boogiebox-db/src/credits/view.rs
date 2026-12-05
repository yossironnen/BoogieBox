//! What the app shows of artist credits (multi-artist phase C): the linked names on track rows, a track's
//! credits for Track Info, an artist's Credits section, and the split rules with their preview.

use super::{
    disabled_separators_in, norm, track_credits, CreditContext, CreditTags, SplitRules,
    ALL_SEPARATORS, SEPARATORS_SETTING, TITLE_FEAT_SETTING,
};
use crate::music::{id_to_value, map_track, EntityId, TrackRow, TRACK_COLS};
use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A main or featured artist of a track, for showing each name as a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ArtistLink {
    pub id: EntityId,
    pub name: String,
    /// `main` or `featured`.
    pub role: String,
}

/// Fills `artists` on each row: main then featured artists, in credit order. Rows without links keep `None`.
pub fn attach_artist_links(conn: &Connection, rows: &mut [TrackRow]) -> rusqlite::Result<()> {
    let ids: Vec<&EntityId> = rows.iter().map(|r| &r.id).collect();
    let mut by_track = artist_links(conn, &ids)?;
    for row in rows.iter_mut() {
        row.artists = by_track.remove(&row.id.to_string());
    }
    Ok(())
}

/// Main then featured artists of each track, in credit order, keyed by track id. Tracks without links are absent.
pub fn artist_links(
    conn: &Connection,
    track_ids: &[&EntityId],
) -> rusqlite::Result<HashMap<String, Vec<ArtistLink>>> {
    let mut by_track: HashMap<String, Vec<ArtistLink>> = HashMap::new();
    if track_ids.is_empty() || !crate::table_exists(conn, "track_artists") {
        return Ok(by_track);
    }
    for chunk in track_ids.chunks(500) {
        let ph = vec!["?"; chunk.len()].join(", ");
        let sql = format!(
            "SELECT CAST(ta.track_id AS TEXT), ta.artist_id, ar.name, ta.role
             FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id
             WHERE ta.track_id IN ({ph}) AND ta.role IN ('main', 'featured')
             ORDER BY ta.track_id, ta.role = 'featured', ta.position"
        );
        let ids: Vec<Value> = chunk.iter().map(|id| id_to_value(id)).collect();
        let mut stmt = conn.prepare(&sql)?;
        let links = stmt.query_map(params_from_iter(ids), |row| {
            Ok((
                row.get::<_, String>(0)?,
                ArtistLink {
                    id: row.get(1)?,
                    name: row.get(2)?,
                    role: row.get(3)?,
                },
            ))
        })?;
        for link in links {
            let (track, link) = link?;
            by_track.entry(track).or_default().push(link);
        }
    }
    Ok(by_track)
}

/// One credit for Track Info.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackCredit {
    pub role: String,
    pub sub_role: String,
    pub artist_id: EntityId,
    pub name: String,
    /// The name as the file (or provider) wrote it.
    pub credited_name: String,
    pub mbid: Option<String>,
    /// `tag`, `mbid`, `text`, `split`, `role_tag`, `mb_recording`, `mb_search` or `discogs`.
    pub source: String,
}

/// A track's credits: the tagged artist text and every credit, main first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackCredits {
    pub credit_text: String,
    pub credits: Vec<TrackCredit>,
}

const ROLE_ORDER_SQL: &str =
    "CASE ta.role WHEN 'main' THEN 0 WHEN 'featured' THEN 1 WHEN 'composer' THEN 2
     WHEN 'remixer' THEN 3 WHEN 'conductor' THEN 4 WHEN 'producer' THEN 5 ELSE 6 END";

/// `None` when the track doesn't exist.
pub fn track_credits_view(
    conn: &Connection,
    track_id: &EntityId,
) -> rusqlite::Result<Option<TrackCredits>> {
    let text: Option<String> = conn
        .query_row(
            "SELECT COALESCE(NULLIF(t.artist_credit, ''), ar.name, '') FROM tracks t
             LEFT JOIN artists ar ON ar.id = t.artist_id WHERE t.id = ?1",
            [track_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(credit_text) = text else {
        return Ok(None);
    };
    let credits = conn
        .prepare(&format!(
            "SELECT ta.role, ta.sub_role, ta.artist_id, ar.name, ta.credited_name, ar.musicbrainz_artist_id, ta.source
             FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id
             WHERE ta.track_id = ?1 ORDER BY {ROLE_ORDER_SQL}, ta.position, ta.sub_role"
        ))?
        .query_map([track_id], |row| {
            Ok(TrackCredit {
                role: row.get(0)?,
                sub_role: row.get(1)?,
                artist_id: row.get(2)?,
                name: row.get(3)?,
                credited_name: row.get(4)?,
                mbid: row
                    .get::<_, Option<String>>(5)?
                    .filter(|m| !m.trim().is_empty()),
                source: row.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Some(TrackCredits {
        credit_text,
        credits,
    }))
}

/// A track an artist is credited on, with their roles on it.
#[derive(Debug, Clone, Serialize)]
pub struct CreditedTrack {
    #[serde(flatten)]
    pub track: TrackRow,
    pub roles: Vec<String>,
}

/// An artist's Credits section: tracks they are credited on other than as the track's own artist, and how
/// many tracks each role covers (also for the header stats).
#[derive(Debug, Clone, Serialize)]
pub struct ArtistCredits {
    /// Tracks per role (`featured`, `composer`, ...; `main` counts duets where someone else comes first).
    pub counts: HashMap<String, i64>,
    /// Every track the artist is credited on as main or featured artist, their own included (for Play).
    pub performed_tracks: i64,
    pub tracks: Vec<CreditedTrack>,
}

/// Most tracks listed in an artist's Credits section.
pub const ARTIST_CREDITS_LIMIT: i64 = 500;

pub fn artist_credits(
    conn: &Connection,
    user_id: &str,
    artist_id: &EntityId,
    library_ids: &[EntityId],
) -> rusqlite::Result<ArtistCredits> {
    let lib_where = if library_ids.is_empty() {
        String::new()
    } else {
        format!(
            "AND t.library_id IN ({})",
            vec!["?"; library_ids.len()].join(", ")
        )
    };
    // Credits other than the plain "this is my track" link.
    let credited = format!(
        "FROM track_artists ta JOIN tracks t ON t.id = ta.track_id
         WHERE ta.artist_id = ?1 AND NOT (ta.role = 'main' AND t.artist_id IS ?1) {lib_where}"
    );
    let mut base: Vec<Value> = vec![id_to_value(artist_id)];
    base.extend(library_ids.iter().map(id_to_value));

    let mut counts: HashMap<String, i64> = HashMap::new();
    let mut stmt = conn.prepare(&format!(
        "SELECT ta.role, COUNT(DISTINCT ta.track_id) {credited} GROUP BY ta.role"
    ))?;
    for row in stmt.query_map(params_from_iter(base.clone()), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })? {
        let (role, count) = row?;
        counts.insert(role, count);
    }
    let performed_tracks: i64 = conn.query_row(
        &format!(
            "SELECT COUNT(DISTINCT t.id) FROM tracks t
             WHERE (t.artist_id = ?1 OR EXISTS (SELECT 1 FROM track_artists ta WHERE ta.track_id = t.id
                    AND ta.artist_id = ?1 AND ta.role IN ('main', 'featured'))) {lib_where}"
        ),
        params_from_iter(base.clone()),
        |row| row.get(0),
    )?;

    let mut roles: HashMap<String, Vec<String>> = HashMap::new();
    let mut stmt = conn.prepare(&format!(
        "SELECT CAST(ta.track_id AS TEXT), ta.role {credited}
         ORDER BY CASE ta.role WHEN 'main' THEN 0 WHEN 'featured' THEN 1 WHEN 'composer' THEN 2
                  WHEN 'remixer' THEN 3 WHEN 'conductor' THEN 4 WHEN 'producer' THEN 5 ELSE 6 END"
    ))?;
    for row in stmt.query_map(params_from_iter(base.clone()), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })? {
        let (track, role) = row?;
        let list = roles.entry(track).or_default();
        if !list.contains(&role) {
            list.push(role);
        }
    }

    let mut params: Vec<Value> = vec![Value::Text(user_id.to_owned())];
    params.extend(base);
    params.push(Value::Integer(ARTIST_CREDITS_LIMIT));
    let lib_where_shifted = if library_ids.is_empty() {
        String::new()
    } else {
        format!(
            "AND t.library_id IN ({})",
            vec!["?"; library_ids.len()].join(", ")
        )
    };
    let sql = format!(
        "SELECT {TRACK_COLS}, trr.rating
         FROM tracks t
         LEFT JOIN artists ar ON ar.id = t.artist_id
         LEFT JOIN albums al ON al.id = t.album_id
         LEFT JOIN track_ratings trr ON trr.track_id = t.id AND trr.user_id = ?
         LEFT JOIN libraries l ON l.id = t.library_id
         WHERE t.id IN (SELECT ta.track_id FROM track_artists ta JOIN tracks t2 ON t2.id = ta.track_id
                        WHERE ta.artist_id = ? AND NOT (ta.role = 'main' AND t2.artist_id IS ta.artist_id))
           {lib_where_shifted}
         ORDER BY COALESCE(al.year, t.year, 0) DESC, al.title COLLATE NOCASE, COALESCE(t.disc_number, 1),
                  COALESCE(t.track_number, 9999), t.title
         LIMIT ?"
    );
    let mut rows: Vec<TrackRow> = conn
        .prepare(&sql)?
        .query_map(params_from_iter(params), map_track)?
        .collect::<rusqlite::Result<_>>()?;
    attach_artist_links(conn, &mut rows)?;
    let tracks = rows
        .into_iter()
        .map(|track| {
            let roles = roles.remove(&track.id.to_string()).unwrap_or_default();
            CreditedTrack { track, roles }
        })
        .collect();
    Ok(ArtistCredits {
        counts,
        performed_tracks,
        tracks,
    })
}

/// Most tracks the artist page's Play queues.
pub const ARTIST_PLAY_LIMIT: usize = 2000;

/// The artist page's Play: every track the artist performs on, their own albums first, or (`main_only`) only
/// the tracks that are theirs.
pub fn artist_play_tracks(
    conn: &Connection,
    user_id: &str,
    artist_id: &EntityId,
    library_ids: &[EntityId],
    main_only: bool,
) -> rusqlite::Result<Vec<TrackRow>> {
    let mut ids = artist_performed_track_ids(conn, artist_id, library_ids)?;
    if main_only {
        let own: std::collections::HashSet<String> = conn
            .prepare("SELECT CAST(id AS TEXT) FROM tracks WHERE artist_id = ?1")?
            .query_map([artist_id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        ids.retain(|id| own.contains(&id.to_string()));
    }
    ids.truncate(ARTIST_PLAY_LIMIT);
    let mut rows: Vec<TrackRow> = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(500) {
        let ph = vec!["?"; chunk.len()].join(", ");
        let sql = format!(
            "SELECT {TRACK_COLS}, trr.rating
             FROM tracks t
             LEFT JOIN artists ar ON ar.id = t.artist_id
             LEFT JOIN albums al ON al.id = t.album_id
             LEFT JOIN track_ratings trr ON trr.track_id = t.id AND trr.user_id = ?
             LEFT JOIN libraries l ON l.id = t.library_id
             WHERE t.id IN ({ph})"
        );
        let mut values: Vec<Value> = vec![Value::Text(user_id.to_owned())];
        values.extend(chunk.iter().map(id_to_value));
        let found: Vec<TrackRow> = conn
            .prepare(&sql)?
            .query_map(params_from_iter(values), map_track)?
            .collect::<rusqlite::Result<_>>()?;
        let mut by_id: HashMap<String, TrackRow> =
            found.into_iter().map(|r| (r.id.to_string(), r)).collect();
        rows.extend(chunk.iter().filter_map(|id| by_id.remove(&id.to_string())));
    }
    Ok(rows)
}

/// Every track an artist performs on (their own and those they are a main or featured artist on), album
/// order, for "Play" on the artist page.
pub fn artist_performed_track_ids(
    conn: &Connection,
    artist_id: &EntityId,
    library_ids: &[EntityId],
) -> rusqlite::Result<Vec<EntityId>> {
    let lib_where = if library_ids.is_empty() {
        String::new()
    } else {
        format!(
            "AND t.library_id IN ({})",
            vec!["?"; library_ids.len()].join(", ")
        )
    };
    let mut values: Vec<Value> = vec![id_to_value(artist_id)];
    values.extend(library_ids.iter().map(id_to_value));
    conn.prepare(&format!(
        "SELECT t.id FROM tracks t LEFT JOIN albums al ON al.id = t.album_id
         WHERE (t.artist_id = ?1 OR EXISTS (SELECT 1 FROM track_artists ta WHERE ta.track_id = t.id
                AND ta.artist_id = ?1 AND ta.role IN ('main', 'featured'))) {lib_where}
         ORDER BY al.artist_id IS NOT ?1, COALESCE(al.year, 0), al.title COLLATE NOCASE,
                  COALESCE(t.disc_number, 1), COALESCE(t.track_number, 9999), t.title"
    ))?
    .query_map(params_from_iter(values), |row| row.get(0))?
    .collect()
}

// -- Split rules (Settings › Artist credits) ----------------------------------------------------

/// The split rules and the never-split list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreditRules {
    /// Enabled separators.
    pub separators: Vec<String>,
    /// "(feat. X)" in a title adds X as featured.
    pub title_feat: bool,
    /// Never-split names, as entered.
    pub exceptions: Vec<String>,
}

/// The rules plus every separator that can be turned on.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreditRulesView {
    #[serde(flatten)]
    pub rules: CreditRules,
    pub available: Vec<&'static str>,
}

fn exception_names(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    if !crate::table_exists(conn, "artist_split_exceptions") {
        return Ok(Vec::new());
    }
    let has_display = crate::column_exists(conn, "artist_split_exceptions", "name")?;
    let col = if has_display {
        "COALESCE(NULLIF(name, ''), name_normalized)"
    } else {
        "name_normalized"
    };
    conn.prepare(&format!(
        "SELECT {col} FROM artist_split_exceptions ORDER BY name_normalized"
    ))?
    .query_map([], |row| row.get(0))?
    .collect()
}

pub fn credit_rules(conn: &Connection) -> rusqlite::Result<CreditRulesView> {
    let rules = SplitRules::load(conn);
    Ok(CreditRulesView {
        rules: CreditRules {
            separators: rules.separators,
            title_feat: rules.title_feat,
            exceptions: exception_names(conn)?,
        },
        available: ALL_SEPARATORS.to_vec(),
    })
}

/// Only known separators are kept; names are trimmed, de-duplicated and capped at 128 characters.
pub fn normalized_rules(rules: CreditRules) -> CreditRules {
    let separators = ALL_SEPARATORS
        .iter()
        .filter(|known| {
            rules
                .separators
                .iter()
                .any(|s| s.trim().eq_ignore_ascii_case(known))
        })
        .map(|s| (*s).to_owned())
        .collect();
    let mut exceptions: Vec<String> = Vec::new();
    for name in rules.exceptions {
        let name: String = name.trim().chars().take(128).collect();
        if !name.is_empty() && !exceptions.iter().any(|e| norm(e) == norm(&name)) {
            exceptions.push(name);
        }
    }
    CreditRules {
        separators,
        title_feat: rules.title_feat,
        exceptions,
    }
}

/// Saves the rules and replaces the never-split list. They apply from the next scan.
pub fn save_credit_rules(conn: &Connection, rules: CreditRules) -> rusqlite::Result<CreditRules> {
    let rules = normalized_rules(rules);
    let tx = conn.unchecked_transaction()?;
    for (key, value) in [
        (
            SEPARATORS_SETTING,
            serde_json::to_string(&rules.separators).unwrap_or_else(|_| "[]".to_owned()),
        ),
        (TITLE_FEAT_SETTING, rules.title_feat.to_string()),
    ] {
        tx.execute(
            "INSERT INTO settings(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
    }
    if crate::table_exists(&tx, "artist_split_exceptions") {
        let has_display = crate::column_exists(&tx, "artist_split_exceptions", "name")?;
        tx.execute("DELETE FROM artist_split_exceptions", [])?;
        for name in &rules.exceptions {
            if has_display {
                tx.execute(
                    "INSERT OR IGNORE INTO artist_split_exceptions(name_normalized, name) VALUES(?1, ?2)",
                    params![norm(name), name],
                )?;
            } else {
                tx.execute(
                    "INSERT OR IGNORE INTO artist_split_exceptions(name_normalized) VALUES(?1)",
                    [norm(name)],
                )?;
            }
        }
    }
    tx.commit()?;
    Ok(rules)
}

/// How the given rules read one artist text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewLine {
    pub text: String,
    /// `(name, role)` in order.
    pub credits: Vec<PreviewCredit>,
    /// `neverSplit` or `knownArtist` when that keeps an enabled separator from splitting it.
    pub kept: Option<&'static str>,
    /// Separators in the text that are off.
    pub off: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PreviewCredit {
    pub name: String,
    pub role: &'static str,
}

/// Most names one preview reads.
pub const PREVIEW_LIMIT: usize = 20;

/// Reads each text with unsaved rules, as a scan of a file with no artist-list tag would.
pub fn preview(
    conn: &Connection,
    rules: CreditRules,
    texts: &[String],
) -> rusqlite::Result<Vec<PreviewLine>> {
    let rules = normalized_rules(rules);
    let split = SplitRules {
        separators: rules.separators.clone(),
        title_feat: rules.title_feat,
    };
    let ctx = CreditContext::load_with(conn, split.clone(), Some(&rules.exceptions))?;
    Ok(texts
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .take(PREVIEW_LIMIT)
        .map(|text| PreviewLine {
            text: text.to_owned(),
            credits: track_credits(text, "", &CreditTags::default(), &ctx)
                .into_iter()
                .map(|c| PreviewCredit {
                    name: c.name,
                    role: c.role.as_str(),
                })
                .collect(),
            kept: ctx.protection(text),
            off: disabled_separators_in(text, &split),
        })
        .collect())
}

#[cfg(test)]
mod tests;
