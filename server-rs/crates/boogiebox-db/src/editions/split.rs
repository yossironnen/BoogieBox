//! D4: an album whose tracks carry two or more editions (MusicBrainz release id, else a version tag; decision E1)
//! splits into one album per edition. The first edition keeps the row and its untagged tracks; each later
//! edition gets a new row with a copy of the user data (E4). Locked albums never split (E5).

use super::edition_key;
use crate::music::EntityId;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;

/// Migration `2026-12-13-album-edition-key`: which edition an album row holds (`''` = not split).
pub(crate) fn ensure_album_edition_key_schema(conn: &Connection) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "albums") {
        return Ok(());
    }
    if !crate::column_exists(conn, "albums", "edition_key")? {
        conn.execute_batch("ALTER TABLE albums ADD COLUMN edition_key TEXT NOT NULL DEFAULT '';")?;
    }
    Ok(())
}

fn has_schema(conn: &Connection) -> rusqlite::Result<bool> {
    Ok(crate::column_exists(conn, "albums", "edition_key")?
        && crate::column_exists(conn, "tracks", "musicbrainz_release_id")?
        && crate::column_exists(conn, "tracks", "album_version")?)
}

/// One edition of an album: its tracks and earliest year.
struct Edition {
    tracks: Vec<EntityId>,
    year: Option<i64>,
    version: Option<String>,
}

/// The album row a scanned track belongs to among `candidates` (`(id, edition_key)`, oldest first): the row
/// holding the track's edition, else the first edition (the oldest row).
pub(crate) fn pick_edition_row(
    candidates: &[(EntityId, String)],
    track_key: &str,
) -> Option<EntityId> {
    if !track_key.is_empty() {
        if let Some((id, _)) = candidates.iter().find(|(_, key)| key == track_key) {
            return Some(id.clone());
        }
    }
    candidates.first().map(|(id, _)| id.clone())
}

/// Splits every unlocked album whose tracks carry two or more editions. Returns how many albums were created.
pub fn split_tagged_editions(conn: &Connection) -> rusqlite::Result<usize> {
    if !has_schema(conn)? {
        return Ok(0);
    }
    // Album → (its stored edition key, editions by key).
    let mut albums: BTreeMap<String, (EntityId, String, BTreeMap<String, Edition>)> =
        BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT t.album_id, al.edition_key, t.id, t.musicbrainz_release_id, t.album_version, NULLIF(t.year, 0)
             FROM tracks t JOIN albums al ON al.id = t.album_id
             WHERE COALESCE(al.metadata_locked, 0) = 0",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, EntityId>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, EntityId>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<i64>>(5)?,
            ))
        })?;
        for row in rows {
            let (album_id, stored, track_id, release, version, year) = row?;
            let key = edition_key(release.as_deref(), version.as_deref());
            let entry = albums
                .entry(album_id.to_string())
                .or_insert_with(|| (album_id.clone(), stored, BTreeMap::new()));
            let edition = entry.2.entry(key).or_insert(Edition {
                tracks: Vec::new(),
                year: None,
                version: None,
            });
            edition.tracks.push(track_id);
            edition.year = match (edition.year, year) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            if edition.version.is_none() {
                edition.version = version.filter(|v| !v.trim().is_empty());
            }
        }
    }
    let mut created = 0;
    for (_, (album_id, stored, editions)) in albums {
        let mut keyed: Vec<(&String, &Edition)> =
            editions.iter().filter(|(key, _)| !key.is_empty()).collect();
        if keyed.len() < 2 {
            // One edition (or none): remember it, so the next scan files its tracks here.
            let only = keyed
                .first()
                .map(|(key, _)| (*key).clone())
                .unwrap_or_default();
            if only != stored && !only.is_empty() {
                conn.execute(
                    "UPDATE albums SET edition_key = ?1 WHERE id = ?2",
                    params![only, album_id],
                )?;
            }
            continue;
        }
        // The edition this row already holds stays; otherwise the earliest (as the report orders them).
        keyed.sort_by(|a, b| {
            a.1.year
                .cmp(&b.1.year)
                .then(a.1.version.cmp(&b.1.version))
                .then(a.0.cmp(b.0))
        });
        let first = keyed
            .iter()
            .position(|(key, _)| **key == stored)
            .unwrap_or(0);
        let (first_key, _) = keyed.remove(first);
        conn.execute(
            "UPDATE albums SET edition_key = ?1 WHERE id = ?2",
            params![first_key, album_id],
        )?;
        for (key, edition) in keyed {
            let target = match sibling_with_key(conn, &album_id, key)? {
                Some(existing) => existing,
                None => {
                    created += 1;
                    new_edition_row(conn, &album_id, key, edition.year)?
                }
            };
            let mut move_track = conn.prepare("UPDATE tracks SET album_id = ?1 WHERE id = ?2")?;
            for track in &edition.tracks {
                move_track.execute(params![target, track])?;
            }
        }
    }
    Ok(created)
}

/// An album row with the same title and album artist that already holds `key`.
fn sibling_with_key(
    conn: &Connection,
    album_id: &EntityId,
    key: &str,
) -> rusqlite::Result<Option<EntityId>> {
    conn.query_row(
        "SELECT s.id FROM albums s JOIN albums al ON al.id = ?1
         WHERE s.id <> al.id AND s.edition_key = ?2
           AND LOWER(TRIM(s.title)) = LOWER(TRIM(al.title))
           AND LOWER(TRIM(COALESCE(s.album_artist, ''))) = LOWER(TRIM(COALESCE(al.album_artist, '')))
         ORDER BY s.id LIMIT 1",
        params![album_id, key],
        |row| row.get(0),
    )
    .optional()
}

/// A new album row for a later edition: the album's details, its own year, and a copy of the user data (E4).
fn new_edition_row(
    conn: &Connection,
    from: &EntityId,
    key: &str,
    year: Option<i64>,
) -> rusqlite::Result<EntityId> {
    let id = EntityId::Str(crate::jobs::new_id());
    let optional =
        |column: &str| -> rusqlite::Result<bool> { crate::column_exists(conn, "albums", column) };
    let mut columns = vec![
        "title",
        "album_artist",
        "artist_id",
        "genre",
        "description",
        "label",
    ];
    for column in ["release_type", "musicbrainz_release_group_id", "match_key"] {
        if optional(column)? {
            columns.push(column);
        }
    }
    let list = columns.join(", ");
    conn.execute(
        &format!(
            "INSERT INTO albums(id, year, edition_key, {list})
             SELECT ?1, COALESCE(?3, year), ?4, {list} FROM albums WHERE id = ?2"
        ),
        params![id, from, year, key],
    )?;
    copy_album_user_data(conn, from, &id)?;
    Ok(id)
}

fn id_text(id: &EntityId) -> String {
    id.to_string()
}

/// Decision E4: a later edition starts with the first edition's ratings, stars, saved EQ, styles and album
/// artists.
fn copy_album_user_data(conn: &Connection, from: &EntityId, to: &EntityId) -> rusqlite::Result<()> {
    let has = |table: &str| crate::table_exists(conn, table);
    if has("album_ratings") {
        conn.execute(
            "INSERT OR IGNORE INTO album_ratings(user_id, album_id, rating, updated_at)
             SELECT user_id, ?2, rating, updated_at FROM album_ratings WHERE album_id = ?1",
            params![from, to],
        )?;
    }
    if has("subsonic_stars") {
        conn.execute(
            "INSERT OR IGNORE INTO subsonic_stars(user_id, item_type, item_id, starred_at)
             SELECT user_id, 'album', ?2, starred_at FROM subsonic_stars
             WHERE item_type = 'album' AND item_id = ?1",
            params![id_text(from), id_text(to)],
        )?;
    }
    crate::saved_eq::carry_album_curves(conn, from, to)?;
    if has("album_styles") {
        conn.execute(
            "INSERT OR IGNORE INTO album_styles(album_id, tag, kind, source, updated_at)
             SELECT ?2, tag, kind, source, updated_at FROM album_styles WHERE album_id = ?1",
            params![from, to],
        )?;
    }
    if has("album_artists") {
        conn.execute(
            "INSERT OR IGNORE INTO album_artists(album_id, artist_id, role, position)
             SELECT ?2, artist_id, role, position FROM album_artists WHERE album_id = ?1",
            params![from, to],
        )?;
    }
    Ok(())
}
