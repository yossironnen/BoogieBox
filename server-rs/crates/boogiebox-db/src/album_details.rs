//! Album details filled from online providers (release type, label, year, styles): which albums still lack
//! them, and storing an answer with the provider it came from. The order providers are asked in lives in the
//! server (`provider_order`, ADR-0016); this module only keeps the data and the "already checked" cursor.

use rusqlite::{params, Connection, OptionalExtension};

use crate::music::EntityId;

/// Migration `2026-12-17-album-detail-sources`: each provider-filled album field remembers its source, and a
/// cursor records when an album was last checked. Values already there count as `legacy` and are never
/// replaced by a provider (decision D2); the scan's default release type `album` has no source and still counts
/// as unknown.
pub(crate) fn ensure_album_detail_sources_schema(conn: &Connection) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "albums") {
        return Ok(());
    }
    for column in ["release_type_source", "label_source", "year_source"] {
        if !crate::column_exists(conn, "albums", column)? {
            conn.execute_batch(&format!("ALTER TABLE albums ADD COLUMN {column} TEXT;"))?;
        }
    }
    conn.execute_batch(
        "UPDATE albums SET release_type_source = 'legacy'
           WHERE release_type_source IS NULL AND TRIM(COALESCE(release_type, '')) NOT IN ('', 'album');
         UPDATE albums SET label_source = 'legacy'
           WHERE label_source IS NULL AND TRIM(COALESCE(label, '')) <> '';
         UPDATE albums SET year_source = 'legacy'
           WHERE year_source IS NULL AND COALESCE(year, 0) > 0;
         CREATE TABLE IF NOT EXISTS album_details_sync (
           album_id TEXT PRIMARY KEY,
           checked_at TEXT NOT NULL,
           outcome TEXT NOT NULL
         );",
    )
}

/// Migration `2026-12-18-retry-album-release-groups`: release groups are now found for more library title
/// forms ("Disc 1", editions, "<artist> presents", a single sharing the album's title), so albums checked
/// without finding one are asked again on the next pass instead of after 90 days.
pub(crate) fn retry_albums_without_release_group(conn: &Connection) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "album_details_sync") {
        return Ok(());
    }
    conn.execute(
        "DELETE FROM album_details_sync
          WHERE outcome <> 'complete'
            AND album_id IN (SELECT id FROM albums
                              WHERE TRIM(COALESCE(musicbrainz_release_group_id, '')) = '')",
        [],
    )?;
    Ok(())
}

/// An album some detail is missing for.
#[derive(Debug, Clone)]
pub struct AlbumDetailsTarget {
    /// Album id.
    pub album_id: EntityId,
    /// Album title.
    pub title: String,
    /// Album artist, else the main artist's name.
    pub artist: String,
    /// MusicBrainz release group, when the files or an earlier lookup gave one.
    pub release_group_id: Option<String>,
    /// Tracks the album holds (tells an album from a single of the same title).
    pub track_count: i64,
    /// No release type yet (or only the scan's default `album`).
    pub needs_release_type: bool,
    /// No record label.
    pub needs_label: bool,
    /// No year from the tracks' tags and none stored.
    pub needs_year: bool,
    /// No styles from any source.
    pub needs_styles: bool,
}

impl AlbumDetailsTarget {
    /// True while any detail is still missing.
    pub fn needs_any(&self) -> bool {
        self.needs_release_type || self.needs_label || self.needs_year || self.needs_styles
    }
}

const NEEDS_RELEASE_TYPE: &str = "(TRIM(COALESCE(al.release_type, '')) = ''
     OR (al.release_type = 'album' AND al.release_type_source IS NULL))";
const NEEDS_LABEL: &str = "TRIM(COALESCE(al.label, '')) = ''";
const NEEDS_YEAR: &str = "(COALESCE(al.year, 0) <= 0
     AND NOT EXISTS (SELECT 1 FROM tracks ty WHERE ty.album_id = al.id AND COALESCE(ty.year, 0) > 0))";
const NEEDS_STYLES: &str = "NOT EXISTS (SELECT 1 FROM album_styles s WHERE s.album_id = al.id)";

/// Albums missing at least one detail, newest first: never checked, or checked more than `recheck_days` ago
/// without getting everything. Locked albums (a person edited them) are left alone.
pub fn list_albums_needing_details(
    conn: &Connection,
    recheck_days: i64,
    limit: i64,
) -> rusqlite::Result<Vec<AlbumDetailsTarget>> {
    let sql = format!(
        "SELECT al.id, COALESCE(al.title, ''),
                COALESCE(NULLIF(al.album_artist, ''), ar.name, ''),
                al.musicbrainz_release_group_id,
                {NEEDS_RELEASE_TYPE}, {NEEDS_LABEL}, {NEEDS_YEAR}, {NEEDS_STYLES},
                (SELECT COUNT(*) FROM tracks tc WHERE tc.album_id = al.id)
           FROM albums al
           LEFT JOIN artists ar ON ar.id = al.artist_id
           LEFT JOIN album_details_sync sy ON sy.album_id = al.id
          WHERE COALESCE(al.metadata_locked, 0) = 0
            AND TRIM(COALESCE(al.title, '')) <> ''
            AND EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = al.id)
            AND ({NEEDS_RELEASE_TYPE} OR {NEEDS_LABEL} OR {NEEDS_YEAR} OR {NEEDS_STYLES})
            AND (sy.album_id IS NULL
                 OR (sy.outcome <> 'complete' AND sy.checked_at < datetime('now', ?1)))
          ORDER BY al.added_at DESC, al.id
          LIMIT ?2"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(
        params![format!("-{} days", recheck_days.max(1)), limit],
        |r| {
            Ok(AlbumDetailsTarget {
                album_id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                release_group_id: r.get(3)?,
                needs_release_type: r.get(4)?,
                needs_label: r.get(5)?,
                needs_year: r.get(6)?,
                needs_styles: r.get(7)?,
                track_count: r.get(8)?,
            })
        },
    )?;
    rows.collect()
}

/// One provider's answer for the fields it was asked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlbumDetailsAnswer {
    /// `album`, `single`, `ep` or `compilation`.
    pub release_type: Option<String>,
    /// Record label.
    pub label: Option<String>,
    /// Release year.
    pub year: Option<i64>,
    /// Styles as (tag, kind) pairs, already normalised.
    pub styles: Vec<(String, String)>,
}

/// Stores `answer` from `source`, filling only fields that are still empty (another provider, a scan or a
/// person may have filled one meanwhile). Returns how many fields it filled.
pub fn apply_album_details(
    conn: &Connection,
    album_id: &EntityId,
    source: &str,
    answer: &AlbumDetailsAnswer,
) -> rusqlite::Result<usize> {
    let mut filled = 0;
    if let Some(release_type) = &answer.release_type {
        filled += conn.execute(
            &format!(
                "UPDATE albums AS al SET release_type = ?1, release_type_source = ?2
                  WHERE al.id = ?3 AND COALESCE(al.metadata_locked, 0) = 0 AND {NEEDS_RELEASE_TYPE}"
            ),
            params![release_type, source, album_id],
        )?;
    }
    if let Some(label) = answer
        .label
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        filled += conn.execute(
            &format!(
                "UPDATE albums AS al SET label = ?1, label_source = ?2
                  WHERE al.id = ?3 AND COALESCE(al.metadata_locked, 0) = 0 AND {NEEDS_LABEL}"
            ),
            params![label, source, album_id],
        )?;
    }
    if let Some(year) = answer.year.filter(|y| *y > 0) {
        filled += conn.execute(
            &format!(
                "UPDATE albums AS al SET year = ?1, year_source = ?2
                  WHERE al.id = ?3 AND COALESCE(al.metadata_locked, 0) = 0 AND {NEEDS_YEAR}"
            ),
            params![year, source, album_id],
        )?;
    }
    if !answer.styles.is_empty() {
        let empty: bool = conn.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM album_styles WHERE album_id = ?1)",
            params![album_id],
            |r| r.get(0),
        )?;
        if empty {
            crate::radio::replace_album_styles(conn, album_id, source, &answer.styles)?;
            filled += 1;
        }
    }
    Ok(filled)
}

/// Remembers that `album_id` was checked: `complete` (nothing missing any more; never asked again) or
/// `partial` (asked again after the recheck interval).
pub fn mark_album_details_checked(
    conn: &Connection,
    album_id: &EntityId,
    complete: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO album_details_sync(album_id, checked_at, outcome) VALUES (?1, datetime('now'), ?2)
         ON CONFLICT(album_id) DO UPDATE SET checked_at = excluded.checked_at, outcome = excluded.outcome",
        params![album_id, if complete { "complete" } else { "partial" }],
    )?;
    Ok(())
}

/// A metadata source was set up, turned on or moved: albums checked without getting everything are due on the
/// next pass instead of after the recheck wait, and albums remembered as having no cover are asked again.
/// Returns how many albums became due.
pub fn retry_after_source_change(conn: &Connection) -> rusqlite::Result<usize> {
    let due = if crate::table_exists(conn, "album_details_sync") {
        conn.execute(
            "DELETE FROM album_details_sync WHERE outcome <> 'complete'",
            [],
        )?
    } else {
        0
    };
    if crate::table_exists(conn, "lastfm_cache") {
        conn.execute(
            "DELETE FROM lastfm_cache WHERE cache_key LIKE 'art-miss:%'",
            [],
        )?;
    }
    Ok(due)
}

/// Keeps a MusicBrainz release group found by search on the album, like one from the files (a scan only
/// fills an empty one).
pub fn keep_release_group(
    conn: &Connection,
    album_id: &EntityId,
    release_group_id: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE albums SET musicbrainz_release_group_id = ?1
          WHERE id = ?2 AND musicbrainz_release_group_id IS NULL",
        params![release_group_id, album_id],
    )?;
    Ok(())
}

/// Asks the post-scan cover lane to look again at `album_ids` (they just gained a MusicBrainz release group,
/// so Cover Art Archive may have their cover). Per library: a pending full sweep already covers them; a
/// pending targeted job gets them added; otherwise a new targeted job is queued (even beside a running one,
/// which may already be past them). Their "no art" markers are cleared so the grid asks again too. Returns
/// how many libraries got new or extended work.
pub fn queue_album_cover_refresh(
    conn: &Connection,
    album_ids: &[EntityId],
) -> rusqlite::Result<usize> {
    let mut by_library: Vec<(EntityId, Vec<String>)> = Vec::new();
    for album_id in album_ids {
        conn.execute(
            "DELETE FROM lastfm_cache WHERE cache_key LIKE 'art-miss:music-art:album:' || ?1 || ':%'",
            params![album_id],
        )?;
        let library: Option<EntityId> = conn
            .query_row(
                "SELECT library_id FROM tracks WHERE album_id = ?1 LIMIT 1",
                params![album_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(library) = library else { continue };
        match by_library.iter_mut().find(|(l, _)| *l == library) {
            Some((_, ids)) => ids.push(album_id.to_string()),
            None => by_library.push((library, vec![album_id.to_string()])),
        }
    }
    let mut queued = 0;
    for (library, ids) in by_library {
        let pending: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT id, payload FROM post_scan_jobs
                  WHERE library_id = ?1 AND job_type = 'cache_album_images' AND status = 'pending'
                  ORDER BY (payload IS NULL) DESC, id LIMIT 1",
                params![library],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match pending {
            Some((_, None)) => {}
            Some((job_id, Some(payload))) => {
                let mut value: serde_json::Value =
                    serde_json::from_str(&payload).unwrap_or_else(|_| serde_json::json!({}));
                let mut merged: Vec<String> = value["albumIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
                for id in ids {
                    if !merged.contains(&id) {
                        merged.push(id);
                    }
                }
                value["albumIds"] = serde_json::json!(merged);
                conn.execute(
                    "UPDATE post_scan_jobs SET payload = ?1 WHERE id = ?2 AND status = 'pending'",
                    params![value.to_string(), job_id],
                )?;
                queued += 1;
            }
            None => {
                conn.execute(
                    "INSERT INTO post_scan_jobs(id, library_id, job_type, payload, status)
                     VALUES (?1, ?2, 'cache_album_images', ?3, 'pending')",
                    params![
                        uuid::Uuid::now_v7().to_string(),
                        library,
                        serde_json::json!({ "albumIds": ids }).to_string()
                    ],
                )?;
                queued += 1;
            }
        }
    }
    Ok(queued)
}

/// Albums looked up so far, of those that can be (not locked, with a title and tracks): for Settings and the
/// Activity page.
pub fn album_details_progress(conn: &Connection) -> rusqlite::Result<(i64, i64)> {
    if !crate::table_exists(conn, "album_details_sync") {
        return Ok((0, 0));
    }
    conn.query_row(
        "SELECT COUNT(sy.album_id), COUNT(*)
           FROM albums al
           LEFT JOIN album_details_sync sy ON sy.album_id = al.id
          WHERE COALESCE(al.metadata_locked, 0) = 0
            AND TRIM(COALESCE(al.title, '')) <> ''
            AND EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = al.id)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
}

/// Release type, its source, label, its source, year, its source.
pub type AlbumDetailsRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
);

/// The album's details as they stand (tests and diagnostics).
pub fn album_details_row(
    conn: &Connection,
    album_id: &EntityId,
) -> rusqlite::Result<Option<AlbumDetailsRow>> {
    conn.query_row(
        "SELECT release_type, release_type_source, label, label_source, year, year_source
           FROM albums WHERE id = ?1",
        params![album_id],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        },
    )
    .optional()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::coerce_entity_id;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::initialize_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO libraries(id, path, name) VALUES ('lib', 'C:/m', 'Lib');
             INSERT INTO artists(id, name) VALUES ('ar', 'Green Day');
             INSERT INTO albums(id, title, artist_id, release_type, added_at)
               VALUES ('a1', 'Dookie', 'ar', 'album', '2026-01-02'),
                      ('a2', 'Kerplunk', 'ar', 'ep', '2026-01-01');
             INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, year)
               VALUES ('t1', 'lib', 'ar', 'a1', 'Basket Case', 'C:/m/1.mp3', NULL),
                      ('t2', 'lib', 'ar', 'a2', 'Welcome', 'C:/m/2.mp3', 1991);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn the_default_album_type_counts_as_unknown_until_a_provider_sets_it() {
        let conn = db();
        let due = list_albums_needing_details(&conn, 90, 10).unwrap();
        let a1 = due
            .iter()
            .find(|t| t.album_id == coerce_entity_id("a1"))
            .unwrap();
        assert!(a1.needs_release_type && a1.needs_label && a1.needs_year && a1.needs_styles);
        let a2 = due
            .iter()
            .find(|t| t.album_id == coerce_entity_id("a2"))
            .unwrap();
        assert!(!a2.needs_release_type, "ep from before counts (legacy)");
        assert!(!a2.needs_year, "the tracks' year tag counts");

        let answer = AlbumDetailsAnswer {
            release_type: Some("album".into()),
            label: Some("Reprise".into()),
            year: Some(1994),
            styles: vec![("punk".into(), "genre".into())],
        };
        assert_eq!(
            apply_album_details(&conn, &coerce_entity_id("a1"), "musicbrainz", &answer).unwrap(),
            4
        );
        let row = album_details_row(&conn, &coerce_entity_id("a1"))
            .unwrap()
            .unwrap();
        assert_eq!(row.1.as_deref(), Some("musicbrainz"));
        assert_eq!(row.2.as_deref(), Some("Reprise"));
        assert_eq!(row.4, Some(1994));

        // A lower provider never overwrites a field the first one filled.
        let later = AlbumDetailsAnswer {
            release_type: Some("compilation".into()),
            label: Some("Lookout!".into()),
            ..Default::default()
        };
        assert_eq!(
            apply_album_details(&conn, &coerce_entity_id("a1"), "discogs", &later).unwrap(),
            0
        );
        let due = list_albums_needing_details(&conn, 90, 10).unwrap();
        assert!(
            due.iter().all(|t| t.album_id != coerce_entity_id("a1")),
            "nothing missing any more"
        );
    }

    #[test]
    fn the_album_detail_says_where_each_filled_value_came_from() {
        let conn = db();
        let answer = AlbumDetailsAnswer {
            release_type: Some("album".into()),
            label: Some("Reprise".into()),
            ..Default::default()
        };
        apply_album_details(&conn, &coerce_entity_id("a1"), "musicbrainz", &answer).unwrap();
        let album = crate::music::get_album(&conn, "u", &coerce_entity_id("a1"))
            .unwrap()
            .unwrap();
        assert_eq!(
            album.detail_sources,
            Some(crate::music::AlbumDetailSources {
                release_type: Some("musicbrainz".into()),
                label: Some("musicbrainz".into()),
                year: None,
            })
        );
    }

    #[test]
    fn albums_without_a_release_group_are_asked_again_after_the_matching_change() {
        let conn = db();
        assert_eq!(
            list_albums_needing_details(&conn, 90, 10).unwrap()[0].track_count,
            1
        );
        conn.execute(
            "UPDATE albums SET musicbrainz_release_group_id = 'rg' WHERE id = 'a2'",
            [],
        )
        .unwrap();
        mark_album_details_checked(&conn, &coerce_entity_id("a1"), false).unwrap();
        mark_album_details_checked(&conn, &coerce_entity_id("a2"), false).unwrap();
        retry_albums_without_release_group(&conn).unwrap();
        let left: Vec<String> = conn
            .prepare("SELECT album_id FROM album_details_sync")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(left, vec!["a2".to_owned()], "a1 found no release group");
    }

    #[test]
    fn a_new_source_makes_incomplete_albums_due_and_forgets_missing_covers() {
        let conn = db();
        mark_album_details_checked(&conn, &coerce_entity_id("a1"), false).unwrap();
        mark_album_details_checked(&conn, &coerce_entity_id("a2"), true).unwrap();
        conn.execute(
            "INSERT INTO lastfm_cache(cache_key, data, fetched_at, expires_at)
             VALUES ('art-miss:music-art:album:a1:300', '1', datetime('now'), datetime('now', '+1 day'))",
            [],
        )
        .unwrap();
        assert_eq!(retry_after_source_change(&conn).unwrap(), 1);
        let due = list_albums_needing_details(&conn, 90, 10).unwrap();
        assert!(due.iter().any(|t| t.album_id == coerce_entity_id("a1")));
        let complete: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM album_details_sync WHERE album_id = 'a2'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(complete, 1, "a complete album stays checked");
        let misses: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM lastfm_cache WHERE cache_key LIKE 'art-miss:%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(misses, 0);
    }

    #[test]
    fn progress_counts_checked_albums_of_those_that_can_be() {
        let conn = db();
        assert_eq!(album_details_progress(&conn).unwrap(), (0, 2));
        mark_album_details_checked(&conn, &coerce_entity_id("a1"), false).unwrap();
        assert_eq!(album_details_progress(&conn).unwrap(), (1, 2));
        conn.execute("UPDATE albums SET metadata_locked = 1 WHERE id = 'a2'", [])
            .unwrap();
        assert_eq!(album_details_progress(&conn).unwrap(), (1, 1));
    }

    #[test]
    fn checked_albums_wait_for_the_recheck_and_complete_ones_never_return() {
        let conn = db();
        mark_album_details_checked(&conn, &coerce_entity_id("a1"), false).unwrap();
        mark_album_details_checked(&conn, &coerce_entity_id("a2"), true).unwrap();
        assert!(list_albums_needing_details(&conn, 90, 10)
            .unwrap()
            .is_empty());
        conn.execute(
            "UPDATE album_details_sync SET checked_at = datetime('now', '-91 days')",
            [],
        )
        .unwrap();
        let due = list_albums_needing_details(&conn, 90, 10).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].album_id, coerce_entity_id("a1"));
    }

    #[test]
    fn cover_refresh_merges_into_a_pending_targeted_job_and_relies_on_a_full_sweep() {
        let conn = db();
        conn.execute(
            "INSERT INTO lastfm_cache(cache_key, data, fetched_at, expires_at)
             VALUES ('art-miss:music-art:album:a1:300', '1', datetime('now'), datetime('now', '+1 day'))",
            [],
        )
        .unwrap();
        let jobs = |conn: &Connection| -> Vec<Option<String>> {
            let mut stmt = conn
                .prepare("SELECT payload FROM post_scan_jobs WHERE job_type = 'cache_album_images' ORDER BY id")
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };

        assert_eq!(
            queue_album_cover_refresh(&conn, &[coerce_entity_id("a1")]).unwrap(),
            1
        );
        assert_eq!(jobs(&conn), [Some(r#"{"albumIds":["a1"]}"#.to_owned())]);
        let misses: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM lastfm_cache WHERE cache_key LIKE 'art-miss:%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(misses, 0);

        queue_album_cover_refresh(&conn, &[coerce_entity_id("a2"), coerce_entity_id("a1")])
            .unwrap();
        assert_eq!(
            jobs(&conn),
            [Some(r#"{"albumIds":["a1","a2"]}"#.to_owned())],
            "merged, no duplicate"
        );

        conn.execute("UPDATE post_scan_jobs SET status = 'running'", [])
            .unwrap();
        queue_album_cover_refresh(&conn, &[coerce_entity_id("a2")]).unwrap();
        assert_eq!(
            jobs(&conn).len(),
            2,
            "a running job may be past it: a new one is queued"
        );

        conn.execute("UPDATE post_scan_jobs SET status = 'done'", [])
            .unwrap();
        conn.execute(
            "INSERT INTO post_scan_jobs(id, library_id, job_type, payload, status)
             VALUES ('full', 'lib', 'cache_album_images', NULL, 'pending')",
            [],
        )
        .unwrap();
        assert_eq!(
            queue_album_cover_refresh(&conn, &[coerce_entity_id("a1")]).unwrap(),
            0
        );
        assert_eq!(jobs(&conn).len(), 3, "the pending full sweep covers it");
    }

    #[test]
    fn locked_albums_are_skipped_and_existing_values_are_legacy() {
        let conn = Connection::open_in_memory().unwrap();
        crate::initialize_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO albums(id, title, release_type, label, year, metadata_locked)
               VALUES ('x', 'X', 'single', 'Sire', 1989, 0), ('y', 'Y', 'album', NULL, NULL, 1);
             UPDATE albums SET release_type_source = NULL, label_source = NULL, year_source = NULL;",
        )
        .unwrap();
        ensure_album_detail_sources_schema(&conn).unwrap();
        let row = album_details_row(&conn, &coerce_entity_id("x"))
            .unwrap()
            .unwrap();
        assert_eq!(
            (row.1.as_deref(), row.3.as_deref(), row.5.as_deref()),
            (Some("legacy"), Some("legacy"), Some("legacy"))
        );
        let answer = AlbumDetailsAnswer {
            release_type: Some("ep".into()),
            ..Default::default()
        };
        assert_eq!(
            apply_album_details(&conn, &coerce_entity_id("y"), "musicbrainz", &answer).unwrap(),
            0
        );
    }
}
