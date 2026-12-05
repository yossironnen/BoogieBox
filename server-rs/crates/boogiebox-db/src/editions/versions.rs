//! D2: versions of one album (decision E3 groups, E6 primary edition) as the browse grid, the artist page and
//! the album page show them, and each user's pinned version ("Show this version first").

use crate::music::EntityId;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// Migration `2026-12-11-album-version-pins`: the version each user shows first, per edition group.
pub(crate) fn ensure_album_version_pins_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS user_album_version_pins (
           user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
           edition_group TEXT NOT NULL,
           album_id      TEXT NOT NULL,
           pinned_at     TEXT NOT NULL DEFAULT (datetime('now')),
           PRIMARY KEY (user_id, edition_group)
         ) WITHOUT ROWID;
         CREATE INDEX IF NOT EXISTS idx_user_album_version_pins_album
           ON user_album_version_pins(album_id);",
    )
}

/// One album of an edition group that holds more than one album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    pub album_id: EntityId,
    pub group: String,
    pub label: Option<String>,
    pub year: Option<i64>,
    pub original_year: Option<i64>,
    pub track_count: i64,
    /// The user's plays of the album's tracks.
    pub plays: i64,
    /// The user shows this version first.
    pub pinned: bool,
}

/// One version as the album page's "Other versions" strip shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumVersion {
    pub id: EntityId,
    pub title: String,
    pub label: Option<String>,
    pub year: Option<i64>,
    pub track_count: i64,
    /// The format most of its tracks have.
    pub format: Option<String>,
}

/// An album's edition details and every version of it (itself included, oldest first).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumVersions {
    pub label: Option<String>,
    pub original_year: Option<i64>,
    /// The user shows this version first.
    pub pinned: bool,
    pub versions: Vec<AlbumVersion>,
}

fn has_schema(conn: &Connection) -> rusqlite::Result<bool> {
    Ok(crate::column_exists(conn, "albums", "edition_group")?
        && crate::table_exists(conn, "user_album_version_pins"))
}

const PLAYS: &str = "COALESCE((SELECT SUM(s.play_count) FROM tracks t JOIN user_track_stats s
                                ON s.track_id = t.id AND s.user_id = ?1
                              WHERE t.album_id = al.id), 0)";

/// Every album that shares its edition group with another album, for grouping cards (decision E6).
pub fn versions_index(conn: &Connection, user_id: &str) -> rusqlite::Result<Vec<VersionInfo>> {
    if !has_schema(conn)? {
        return Ok(Vec::new());
    }
    let plays = if crate::table_exists(conn, "user_track_stats") {
        PLAYS
    } else {
        "0"
    };
    conn.prepare(&format!(
        "SELECT al.id, al.edition_group, al.edition_label, NULLIF(al.year, 0), al.original_year,
                COALESCE(al.track_count, 0), {plays},
                EXISTS (SELECT 1 FROM user_album_version_pins p
                        WHERE p.user_id = ?1 AND p.edition_group = al.edition_group
                          AND p.album_id = CAST(al.id AS TEXT))
         FROM albums al
         WHERE al.edition_group IN (
           SELECT edition_group FROM albums WHERE edition_group IS NOT NULL
           GROUP BY edition_group HAVING COUNT(*) > 1)
           AND EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = al.id)
         ORDER BY al.edition_group, al.id"
    ))?
    .query_map([user_id], |row| {
        Ok(VersionInfo {
            album_id: row.get(0)?,
            group: row.get(1)?,
            label: row.get(2)?,
            year: row.get(3)?,
            original_year: row.get(4)?,
            track_count: row.get(5)?,
            plays: row.get(6)?,
            pinned: row.get(7)?,
        })
    })?
    .collect()
}

/// An album's edition label, original year, pin, and every version in its group (itself included).
pub fn album_versions(
    conn: &Connection,
    user_id: &str,
    album_id: &EntityId,
) -> rusqlite::Result<Option<AlbumVersions>> {
    if !has_schema(conn)? {
        return Ok(None);
    }
    let Some((group, label, original_year)) = conn
        .query_row(
            "SELECT edition_group, edition_label, original_year FROM albums WHERE id = ?1",
            [album_id],
            |row| Ok((row.get::<_, Option<String>>(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let pinned = match &group {
        Some(group) => conn
            .query_row(
                "SELECT 1 FROM user_album_version_pins
                 WHERE user_id = ?1 AND edition_group = ?2 AND album_id = ?3",
                params![user_id, group, album_id.to_string()],
                |_| Ok(()),
            )
            .optional()?
            .is_some(),
        None => false,
    };
    let versions = match &group {
        Some(group) => conn
            .prepare(
                "SELECT al.id, COALESCE(al.title, ''), al.edition_label, NULLIF(al.year, 0),
                        COALESCE(al.track_count, 0),
                        (SELECT t.format FROM tracks t WHERE t.album_id = al.id AND t.copy_of IS NULL
                         GROUP BY UPPER(t.format) ORDER BY COUNT(*) DESC LIMIT 1)
                 FROM albums al
                 WHERE al.edition_group = ?1 AND EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = al.id)
                 ORDER BY COALESCE(NULLIF(al.year, 0), 9999), al.title, al.id",
            )?
            .query_map([group], |row| {
                Ok(AlbumVersion {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    label: row.get(2)?,
                    year: row.get(3)?,
                    track_count: row.get(4)?,
                    format: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?,
        None => Vec::new(),
    };
    Ok(Some(AlbumVersions {
        label,
        original_year,
        pinned,
        versions,
    }))
}

/// Pins (`pinned = true`) or unpins the version a user shows first in the album's group. `None` when the
/// album is unknown or has no group.
pub fn set_version_pin(
    conn: &Connection,
    user_id: &str,
    album_id: &EntityId,
    pinned: bool,
) -> rusqlite::Result<Option<()>> {
    if !has_schema(conn)? {
        return Ok(None);
    }
    let group: Option<String> = conn
        .query_row(
            "SELECT edition_group FROM albums WHERE id = ?1",
            [album_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let Some(group) = group else {
        return Ok(None);
    };
    if pinned {
        conn.execute(
            "INSERT INTO user_album_version_pins(user_id, edition_group, album_id) VALUES(?1, ?2, ?3)
             ON CONFLICT(user_id, edition_group) DO UPDATE SET
               album_id = excluded.album_id, pinned_at = datetime('now')",
            params![user_id, group, album_id.to_string()],
        )?;
    } else {
        conn.execute(
            "DELETE FROM user_album_version_pins
             WHERE user_id = ?1 AND edition_group = ?2 AND album_id = ?3",
            params![user_id, group, album_id.to_string()],
        )?;
    }
    Ok(Some(()))
}
