//! D1b: every scan merges album rows that are one album spelled differently (decisions E9–E12, E14), and keeps
//! each album's edition group, label and original year (decision E3).

use super::{edition_group, match_key, pick_survivor, strip_edition_words};
use crate::music::{coerce_entity_id, EntityId};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, HashMap};

/// What one merge pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MergeOutcome {
    /// Albums that took in other rows.
    pub albums_kept: usize,
    /// Rows merged away (each now an alias).
    pub albums_merged: usize,
}

/// Migration `2026-12-09-album-match-key`: the album match key (+ index), the edition columns and the alias
/// table; fills the key. Merges nothing: the next scan does (plan §5).
pub(crate) fn ensure_album_match_key_schema(conn: &Connection) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "albums") {
        return Ok(());
    }
    for (column, kind) in [
        ("match_key", "TEXT"),
        ("edition_group", "TEXT"),
        ("edition_label", "TEXT"),
        ("original_year", "INTEGER"),
    ] {
        if !crate::column_exists(conn, "albums", column)? {
            conn.execute_batch(&format!("ALTER TABLE albums ADD COLUMN {column} {kind};"))?;
        }
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_albums_match_key ON albums(match_key);
         CREATE TABLE IF NOT EXISTS album_aliases (
           old_id    TEXT PRIMARY KEY,
           album_id  TEXT NOT NULL,
           merged_at TEXT NOT NULL DEFAULT (datetime('now'))
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS idx_album_aliases_album ON album_aliases(album_id);",
    )?;
    sync_match_keys(conn)?;
    Ok(())
}

fn id_text(id: &EntityId) -> String {
    id.to_string()
}

/// Stores each album's match key where it is missing or stale (an edit renamed the album). Returns how many
/// rows changed.
pub fn sync_match_keys(conn: &Connection) -> rusqlite::Result<usize> {
    let rows: Vec<(EntityId, String, String, Option<String>)> = conn
        .prepare(
            "SELECT id, COALESCE(title, ''), COALESCE(album_artist, ''), match_key FROM albums",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut update = conn.prepare("UPDATE albums SET match_key = ?1 WHERE id = ?2")?;
    let mut changed = 0;
    for (id, title, album_artist, stored) in rows {
        let key = match_key(&album_artist, &title);
        if stored.as_deref() != Some(key.as_str()) {
            update.execute(params![key, id])?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// An album id as the library knows it now: the album itself, else the album it was merged into (decision
/// E12), else `None`.
pub fn resolve_album_id(conn: &Connection, id: &EntityId) -> rusqlite::Result<Option<EntityId>> {
    let exists = conn
        .query_row("SELECT 1 FROM albums WHERE id = ?1", [id], |_| Ok(()))
        .optional()?
        .is_some();
    if exists {
        return Ok(Some(id.clone()));
    }
    if !crate::table_exists(conn, "album_aliases") {
        return Ok(None);
    }
    let target: Option<String> = conn
        .query_row(
            "SELECT album_id FROM album_aliases WHERE old_id = ?1",
            [id_text(id)],
            |row| row.get(0),
        )
        .optional()?;
    let Some(target) = target else {
        return Ok(None);
    };
    let target = coerce_entity_id(&target);
    conn.query_row("SELECT id FROM albums WHERE id = ?1", [&target], |row| {
        row.get(0)
    })
    .optional()
}

/// The album a merged-away id now points at (decision E12), from the alias table only: `None` for any id that
/// was never merged away, including every live album id.
pub fn alias_target(conn: &Connection, raw: &str) -> rusqlite::Result<Option<String>> {
    if !crate::table_exists(conn, "album_aliases") {
        return Ok(None);
    }
    conn.query_row(
        "SELECT album_id FROM album_aliases WHERE old_id = ?1",
        [raw],
        |row| row.get(0),
    )
    .optional()
}

/// [`resolve_album_id`] for a raw id from a URL or an app.
pub fn resolve_album_id_text(conn: &Connection, raw: &str) -> rusqlite::Result<Option<EntityId>> {
    resolve_album_id(conn, &coerce_entity_id(raw))
}

struct Candidate {
    id: EntityId,
    track_count: i64,
}

/// Merges album rows that share a match key into one (decisions E9–E12, E14): the survivor keeps its id and
/// spelling (it holds the most tracks, so the spelling most tracks carry), takes in the others' user data and
/// tracks, and each merged-away id becomes an alias. Locked rows never merge. One transaction per album;
/// running it again changes nothing.
pub fn merge_spelling_variants(conn: &Connection) -> rusqlite::Result<MergeOutcome> {
    if !crate::column_exists(conn, "albums", "match_key")? {
        return Ok(MergeOutcome::default());
    }
    sync_match_keys(conn)?;
    // Editions a scan split apart (D4) stay apart: only rows holding the same edition merge.
    let edition = if crate::column_exists(conn, "albums", "edition_key")? {
        "al.edition_key"
    } else {
        "''"
    };
    let mut groups: BTreeMap<(String, String), Vec<Candidate>> = BTreeMap::new();
    let mut stmt = conn.prepare(&format!(
        "SELECT al.match_key, al.id, (SELECT COUNT(*) FROM tracks t WHERE t.album_id = al.id), {edition}
         FROM albums al
         WHERE COALESCE(al.metadata_locked, 0) = 0
           AND al.match_key IN (
             SELECT match_key FROM albums
             WHERE COALESCE(metadata_locked, 0) = 0 AND match_key IS NOT NULL
             GROUP BY match_key HAVING COUNT(*) > 1)"
    ))?;
    let rows = stmt.query_map([], |row| {
        Ok((
            (row.get::<_, String>(0)?, row.get::<_, String>(3)?),
            Candidate {
                id: row.get(1)?,
                track_count: row.get(2)?,
            },
        ))
    })?;
    for row in rows {
        let (key, candidate) = row?;
        groups.entry(key).or_default().push(candidate);
    }
    drop(stmt);

    let mut outcome = MergeOutcome::default();
    for ((key, _), rows) in groups {
        if rows.len() < 2 {
            continue;
        }
        let Some(at) = pick_survivor(&rows, |c| c.track_count, |c| id_text(&c.id)) else {
            continue;
        };
        let survivor = &rows[at].id;
        let merged: Vec<&EntityId> = rows
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != at)
            .map(|(_, c)| &c.id)
            .collect();
        conn.execute_batch("SAVEPOINT album_merge")?;
        let result = merged
            .iter()
            .try_for_each(|from| merge_album_into(conn, from, survivor));
        match result {
            Ok(()) => conn.execute_batch("RELEASE album_merge")?,
            Err(err) => {
                let _ = conn.execute_batch("ROLLBACK TO album_merge; RELEASE album_merge");
                return Err(err);
            }
        }
        tracing::info!(
            "Merged {} album row(s) into {survivor} (match key {key:?})",
            merged.len()
        );
        outcome.albums_kept += 1;
        outcome.albums_merged += merged.len();
    }
    Ok(outcome)
}

/// Moves one album row into another (decision E11): user data first, then tracks; the row goes and its id
/// becomes an alias.
fn merge_album_into(conn: &Connection, from: &EntityId, into: &EntityId) -> rusqlite::Result<()> {
    let has = |table: &str| crate::table_exists(conn, table);
    if has("album_ratings") {
        // The higher rating per user.
        conn.execute(
            "INSERT INTO album_ratings(user_id, album_id, rating, updated_at)
             SELECT user_id, ?2, rating, updated_at FROM album_ratings WHERE album_id = ?1
             ON CONFLICT(user_id, album_id) DO UPDATE SET
               rating = MAX(album_ratings.rating, excluded.rating),
               updated_at = MAX(album_ratings.updated_at, excluded.updated_at)",
            params![from, into],
        )?;
        conn.execute("DELETE FROM album_ratings WHERE album_id = ?1", [from])?;
    }
    if has("subsonic_stars") {
        // Stars and favourites: the union, the earliest date.
        conn.execute(
            "INSERT INTO subsonic_stars(user_id, item_type, item_id, starred_at)
             SELECT user_id, 'album', ?2, starred_at FROM subsonic_stars
             WHERE item_type = 'album' AND item_id = ?1
             ON CONFLICT(user_id, item_type, item_id) DO UPDATE SET
               starred_at = MIN(subsonic_stars.starred_at, excluded.starred_at)",
            params![id_text(from), id_text(into)],
        )?;
        conn.execute(
            "DELETE FROM subsonic_stars WHERE item_type = 'album' AND item_id = ?1",
            [id_text(from)],
        )?;
    }
    if has("user_saved_eq") {
        crate::saved_eq::carry_album_curves(conn, from, into)?;
        conn.execute(
            "DELETE FROM user_saved_eq WHERE scope = 'album' AND entity_id = ?1",
            [id_text(from)],
        )?;
    }
    if has("album_styles") {
        conn.execute(
            "INSERT OR IGNORE INTO album_styles(album_id, tag, kind, source, updated_at)
             SELECT ?2, tag, kind, source, updated_at FROM album_styles WHERE album_id = ?1",
            params![from, into],
        )?;
        conn.execute("DELETE FROM album_styles WHERE album_id = ?1", [from])?;
    }
    if has("lastfm_cache") {
        // About text and the styles-checked marker: the survivor's, else the merged row's.
        for prefix in ["about:album:", "album-styles-checked:"] {
            let (old_key, new_key) = (
                format!("{prefix}{}", id_text(from)),
                format!("{prefix}{}", id_text(into)),
            );
            conn.execute(
                "INSERT OR IGNORE INTO lastfm_cache(cache_key, data, fetched_at, expires_at)
                 SELECT ?2, data, fetched_at, expires_at FROM lastfm_cache WHERE cache_key = ?1",
                params![old_key, new_key],
            )?;
            conn.execute("DELETE FROM lastfm_cache WHERE cache_key = ?1", [old_key])?;
        }
    }
    // Album details: the survivor's, gaps filled from the merged row.
    conn.execute(
        "UPDATE albums SET
           year = COALESCE(albums.year, src.year),
           genre = COALESCE(NULLIF(TRIM(albums.genre), ''), src.genre),
           description = COALESCE(NULLIF(TRIM(albums.description), ''), src.description),
           label = COALESCE(NULLIF(TRIM(albums.label), ''), src.label),
           musicbrainz_release_group_id = COALESCE(albums.musicbrainz_release_group_id,
                                                   src.musicbrainz_release_group_id),
           musicbrainz_release_id = COALESCE(albums.musicbrainz_release_id, src.musicbrainz_release_id)
         FROM (SELECT year, genre, description, label, musicbrainz_release_group_id, musicbrainz_release_id
               FROM albums WHERE id = ?1) AS src
         WHERE albums.id = ?2",
        params![from, into],
    )?;
    if has("mix_output_tracks") {
        conn.execute(
            "UPDATE mix_output_tracks SET album_id = ?2 WHERE album_id = ?1",
            params![id_text(from), id_text(into)],
        )?;
    }
    if has("mix_outputs") && crate::column_exists(conn, "mix_outputs", "cover_album_ids")? {
        conn.execute(
            "UPDATE mix_outputs SET cover_album_ids = REPLACE(cover_album_ids, ?1, ?2)
             WHERE INSTR(cover_album_ids, ?1) > 0",
            params![
                format!("\"{}\"", id_text(from)),
                format!("\"{}\"", id_text(into))
            ],
        )?;
    }
    conn.execute(
        "UPDATE tracks SET album_id = ?2 WHERE album_id = ?1",
        params![from, into],
    )?;
    if has("user_album_version_pins") {
        conn.execute(
            "UPDATE user_album_version_pins SET album_id = ?2 WHERE album_id = ?1",
            params![id_text(from), id_text(into)],
        )?;
    }
    if has("album_artists") {
        conn.execute("DELETE FROM album_artists WHERE album_id = ?1", [from])?;
    }
    if has("album_aliases") {
        conn.execute(
            "UPDATE album_aliases SET album_id = ?2 WHERE album_id = ?1",
            params![id_text(from), id_text(into)],
        )?;
        conn.execute(
            "INSERT INTO album_aliases(old_id, album_id) VALUES(?1, ?2)
             ON CONFLICT(old_id) DO UPDATE SET album_id = excluded.album_id, merged_at = datetime('now')",
            params![id_text(from), id_text(into)],
        )?;
    }
    conn.execute("DELETE FROM albums WHERE id = ?1", [from])?;
    Ok(())
}

/// Stores each album's edition group, edition label and the group's original year (earliest original-year
/// tag, else earliest year), and which tracks are copies of another (D2). Returns how many album rows changed.
pub fn refresh_album_editions(conn: &Connection) -> rusqlite::Result<usize> {
    if !crate::column_exists(conn, "albums", "edition_group")? {
        return Ok(0);
    }
    super::refresh_track_copies(conn)?;
    // The album's release id is the one its tagged tracks agree on, none when they disagree; untagged albums
    // keep what a search found.
    conn.execute(
        "UPDATE albums SET musicbrainz_release_id = agreed.release_id
         FROM (SELECT album_id,
                      CASE WHEN COUNT(DISTINCT LOWER(TRIM(musicbrainz_release_id))) = 1
                           THEN LOWER(TRIM(MIN(musicbrainz_release_id))) END AS release_id
               FROM tracks
               WHERE NULLIF(TRIM(musicbrainz_release_id), '') IS NOT NULL
               GROUP BY album_id) AS agreed
         WHERE albums.id = agreed.album_id
           AND albums.musicbrainz_release_id IS NOT agreed.release_id",
        [],
    )?;
    struct Row {
        id: EntityId,
        group: String,
        label: Option<String>,
        tagged_original: Option<i64>,
        year: Option<i64>,
        stored: (Option<String>, Option<String>, Option<i64>),
    }
    // A split edition (D4) shares its title with the others: its label is its version tag, else its year.
    let split = if crate::column_exists(conn, "albums", "edition_key")? {
        "al.edition_key <> '' AND EXISTS (SELECT 1 FROM albums s WHERE s.id <> al.id
           AND s.edition_key <> '' AND s.match_key = al.match_key)"
    } else {
        "0"
    };
    let rows: Vec<Row> = conn
        .prepare(&format!(
            "SELECT al.id, COALESCE(al.title, ''), COALESCE(al.album_artist, ''),
                    al.musicbrainz_release_group_id,
                    (SELECT MIN(t.original_year) FROM tracks t WHERE t.album_id = al.id),
                    COALESCE((SELECT MIN(t.year) FROM tracks t WHERE t.album_id = al.id AND t.year > 0),
                             NULLIF(al.year, 0)),
                    al.edition_group, al.edition_label, al.original_year,
                    {split},
                    (SELECT MIN(NULLIF(TRIM(t.album_version), '')) FROM tracks t WHERE t.album_id = al.id)
             FROM albums al"
        ))?
        .query_map([], |row| {
            let title: String = row.get(1)?;
            let album_artist: String = row.get(2)?;
            let release_group: Option<String> = row.get(3)?;
            let year: Option<i64> = row.get(5)?;
            let is_split: bool = row.get(9)?;
            let version: Option<String> = row.get(10)?;
            let label = strip_edition_words(&title).1.or_else(|| {
                is_split
                    .then(|| version.or_else(|| year.map(|y| y.to_string())))
                    .flatten()
            });
            Ok(Row {
                id: row.get(0)?,
                group: edition_group(release_group.as_deref(), &album_artist, &title),
                label,
                tagged_original: row.get(4)?,
                year,
                stored: (row.get(6)?, row.get(7)?, row.get(8)?),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut original: HashMap<&str, Option<i64>> = HashMap::new();
    // The earliest original-year tag in the group wins; without one, the earliest year.
    let mut tagged: HashMap<&str, i64> = HashMap::new();
    let mut plain: HashMap<&str, i64> = HashMap::new();
    for r in &rows {
        if let Some(y) = r.tagged_original {
            tagged
                .entry(r.group.as_str())
                .and_modify(|v| *v = (*v).min(y))
                .or_insert(y);
        }
        if let Some(y) = r.year {
            plain
                .entry(r.group.as_str())
                .and_modify(|v| *v = (*v).min(y))
                .or_insert(y);
        }
    }
    for r in &rows {
        let group = r.group.as_str();
        original.insert(
            group,
            tagged.get(group).or_else(|| plain.get(group)).copied(),
        );
    }
    let mut update = conn.prepare(
        "UPDATE albums SET edition_group = ?1, edition_label = ?2, original_year = ?3 WHERE id = ?4",
    )?;
    let mut changed = 0;
    for r in &rows {
        let next = (
            Some(r.group.clone()),
            r.label.clone(),
            original.get(r.group.as_str()).copied().flatten(),
        );
        if next != r.stored {
            update.execute(params![next.0, next.1, next.2, r.id])?;
            changed += 1;
        }
    }
    Ok(changed)
}
