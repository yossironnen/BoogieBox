//! Deep Analysis 2.0 sound profiles (`wip/deep-analysis-2-plan.md` §4.3, ADR-0015): one 512-byte profile per track
//! (256 little-endian float16 numbers from the PANNs CNN14 model). Copies (`tracks.copy_of`) aren't profiled: the
//! preferred track's profile stands for all of them.
//!
//! A profile is redone when the model or its version changes, or when the track's length changes (a different
//! recording under the same path). Re-tagging changes the file but not the sound, so the file size isn't used.

use crate::music::{map_track, TrackRow, TRACK_COLS};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};

/// 256 float16 numbers.
pub const PROFILE_BYTES: usize = 512;

/// The fingerprint a profile is checked against: the track's length in tenths of a second. Computed in SQL only,
/// for picking and writing alike, so the two can never round differently.
const FINGERPRINT_SQL: &str = "'d' || CAST(ROUND(t.duration * 10) AS INTEGER)";

/// Migration `2026-12-14-track-sound-profiles`. Small rows in their own table: no overflow pages next to the
/// other per-track data (0.8.344 slowness notes).
pub fn ensure_sound_profiles_schema(conn: &Connection) -> rusqlite::Result<()> {
    if crate::table_exists(conn, "tracks") {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS track_sound_profiles (
               track_id         TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
               model            TEXT NOT NULL,
               model_version    INTEGER NOT NULL,
               file_fingerprint TEXT NOT NULL,
               profile          BLOB NOT NULL,
               created_at       TEXT NOT NULL
             );",
        )?;
    }
    Ok(())
}

/// One track the lane should profile.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileWork {
    pub track_id: String,
    pub file_path: String,
    /// Seconds (0 when unknown).
    pub duration: f64,
}

/// Tracks with no profile, or one from another model or version, or of a different length; newest first. Copies
/// are left out, and so are the ids in `skip` (files the lane gave up on or found missing).
pub fn tracks_needing_profiles(
    conn: &Connection,
    model: &str,
    model_version: i64,
    limit: usize,
    skip: &HashSet<String>,
) -> rusqlite::Result<Vec<ProfileWork>> {
    let sql = format!(
        "SELECT t.id, t.file_path, t.duration FROM tracks t
         LEFT JOIN track_sound_profiles p ON p.track_id = t.id
         WHERE t.copy_of IS NULL
           AND (p.track_id IS NULL OR p.model <> ?1 OR p.model_version <> ?2
                OR p.file_fingerprint <> {FINGERPRINT_SQL})
         ORDER BY t.added_at DESC, t.id
         LIMIT ?3"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(
        params![model, model_version, (limit + skip.len()) as i64],
        |row| {
            Ok(ProfileWork {
                track_id: row.get(0)?,
                file_path: row.get(1)?,
                duration: row.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
            })
        },
    )?;
    let mut out = Vec::new();
    for row in rows {
        let row = row?;
        if !skip.contains(&row.track_id) {
            out.push(row);
        }
        if out.len() == limit {
            break;
        }
    }
    Ok(out)
}

/// Of `ids` (a mix's tracks), the ones whose profile is missing or out of date, as the tracks that own the profile
/// (a copy's preferred track), each once, in the order of `ids`. Unknown ids are left out.
pub fn tracks_needing_profiles_among(
    conn: &Connection,
    model: &str,
    model_version: i64,
    ids: &[String],
) -> rusqlite::Result<Vec<ProfileWork>> {
    let mut found: HashMap<String, ProfileWork> = HashMap::new();
    for chunk in ids.chunks(IN_CHUNK) {
        // Numbered after ?1 and ?2: a bare `?` here would be numbered before them.
        let slots = (3..chunk.len() + 3)
            .map(|n| format!("?{n}"))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT s.id, t.id, t.file_path, t.duration FROM tracks s
             JOIN tracks t ON t.id = COALESCE(s.copy_of, s.id)
             LEFT JOIN track_sound_profiles p ON p.track_id = t.id
             WHERE s.id IN ({slots})
               AND (p.track_id IS NULL OR p.model <> ?1 OR p.model_version <> ?2
                    OR p.file_fingerprint <> {FINGERPRINT_SQL})"
        );
        let values: Vec<rusqlite::types::Value> = [
            rusqlite::types::Value::from(model.to_string()),
            rusqlite::types::Value::from(model_version),
        ]
        .into_iter()
        .chain(
            chunk
                .iter()
                .map(|id| rusqlite::types::Value::from(id.clone())),
        )
        .collect();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values), |row| {
            Ok((
                row.get::<_, String>(0)?,
                ProfileWork {
                    track_id: row.get(1)?,
                    file_path: row.get(2)?,
                    duration: row.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
                },
            ))
        })?;
        for row in rows {
            let (source, work) = row?;
            found.insert(source, work);
        }
    }
    let mut seen = HashSet::new();
    Ok(ids
        .iter()
        .filter_map(|id| found.get(id))
        .filter(|work| seen.insert(work.track_id.clone()))
        .cloned()
        .collect())
}

/// Stores profiles in one short transaction. A track deleted meanwhile is skipped; a profile of the wrong size
/// is refused. Returns how many were written.
pub fn record_profiles(
    conn: &Connection,
    model: &str,
    model_version: i64,
    rows: &[(String, Vec<u8>)],
) -> rusqlite::Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let mut written = 0;
    {
        let sql = format!(
            "INSERT INTO track_sound_profiles
               (track_id, model, model_version, file_fingerprint, profile, created_at)
             SELECT t.id, ?2, ?3, {FINGERPRINT_SQL}, ?4, datetime('now') FROM tracks t WHERE t.id = ?1
             ON CONFLICT(track_id) DO UPDATE SET
               model = excluded.model,
               model_version = excluded.model_version,
               file_fingerprint = excluded.file_fingerprint,
               profile = excluded.profile,
               created_at = excluded.created_at"
        );
        let mut stmt = tx.prepare_cached(&sql)?;
        for (track_id, profile) in rows {
            if profile.len() != PROFILE_BYTES {
                continue;
            }
            written += stmt.execute(params![track_id, model, model_version, profile])?;
        }
    }
    tx.commit()?;
    Ok(written)
}

/// Progress: tracks that need a profile (copies left out) and how many have one from this model and version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProfileCounts {
    pub profiled: i64,
    pub total: i64,
}

pub fn profile_counts(
    conn: &Connection,
    model: &str,
    model_version: i64,
) -> rusqlite::Result<ProfileCounts> {
    conn.query_row(
        "SELECT COUNT(*), COUNT(p.track_id) FROM tracks t
         LEFT JOIN track_sound_profiles p
           ON p.track_id = t.id AND p.model = ?1 AND p.model_version = ?2
         WHERE t.copy_of IS NULL",
        params![model, model_version],
        |row| {
            Ok(ProfileCounts {
                total: row.get(0)?,
                profiled: row.get(1)?,
            })
        },
    )
}

/// One page of stored profiles from this model and version, ordered by track id after `after` (exclusive), so
/// the index loads in short reads.
pub fn profiles_page(
    conn: &Connection,
    model: &str,
    model_version: i64,
    after: &str,
    limit: usize,
) -> rusqlite::Result<Vec<(String, Vec<u8>)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.track_id, p.profile FROM track_sound_profiles p
         JOIN tracks t ON t.id = p.track_id
         WHERE p.model = ?1 AND p.model_version = ?2 AND p.track_id > ?3
         ORDER BY p.track_id
         LIMIT ?4",
    )?;
    let rows = stmt.query_map(params![model, model_version, after, limit as i64], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    rows.collect()
}

/// The track whose profile stands for `track_id`: its preferred copy, or itself.
pub fn profile_owner(conn: &Connection, track_id: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT COALESCE(copy_of, id) FROM tracks WHERE id = ?1",
        [track_id],
        |row| row.get(0),
    )
    .optional()
}

/// A track that may go into a "sounds like" list: its row for the response and what the picking needs.
#[derive(Debug, Clone)]
pub struct SoundCandidate {
    pub track: TrackRow,
    pub artist_id: Option<String>,
    pub library_id: Option<String>,
}

const IN_CHUNK: usize = 400;

/// Rows for `ids` in that order (unknown ids left out), with the user's track rating and artist links.
pub fn sound_candidates(
    conn: &Connection,
    user_id: &str,
    ids: &[String],
) -> rusqlite::Result<Vec<SoundCandidate>> {
    let mut by_id: HashMap<String, SoundCandidate> = HashMap::with_capacity(ids.len());
    for chunk in ids.chunks(IN_CHUNK) {
        let slots = vec!["?"; chunk.len()].join(", ");
        let sql = format!(
            "SELECT {TRACK_COLS},
                    (SELECT r.rating FROM track_ratings r WHERE r.track_id = t.id AND r.user_id = ?1),
                    t.artist_id, t.library_id
             FROM tracks t
             LEFT JOIN artists ar ON ar.id = t.artist_id
             LEFT JOIN albums al ON al.id = t.album_id
             LEFT JOIN libraries l ON l.id = t.library_id
             WHERE t.id IN ({slots})"
        );
        let values = std::iter::once(user_id).chain(chunk.iter().map(String::as_str));
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values), |row| {
            Ok(SoundCandidate {
                track: map_track(row)?,
                artist_id: row.get(28)?,
                library_id: row.get(29)?,
            })
        })?;
        for row in rows {
            let row = row?;
            by_id.insert(row.track.id.to_string(), row);
        }
    }
    let mut out: Vec<SoundCandidate> = ids.iter().filter_map(|id| by_id.remove(id)).collect();
    let mut tracks: Vec<TrackRow> = out.iter().map(|c| c.track.clone()).collect();
    crate::credits::view::attach_artist_links(conn, &mut tracks)?;
    for (candidate, track) in out.iter_mut().zip(tracks) {
        candidate.track = track;
    }
    Ok(out)
}

/// What an album's average sound and its place in "Sonically Similar" need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumSoundSource {
    pub id: String,
    /// The album's version group (`albums.edition_group`).
    pub version_group: Option<String>,
    pub artist: String,
    pub release_type: String,
    /// For each of its tracks, the track whose profile stands for it (a copy's preferred track).
    pub profile_owners: Vec<String>,
}

/// Every album that has tracks, with what [`AlbumSoundSource`] holds.
pub fn album_sound_sources(conn: &Connection) -> rusqlite::Result<Vec<AlbumSoundSource>> {
    let mut owners: HashMap<String, Vec<String>> = HashMap::new();
    let mut stmt = conn
        .prepare("SELECT album_id, COALESCE(copy_of, id) FROM tracks WHERE album_id IS NOT NULL")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        owners.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    let mut stmt = conn.prepare(
        "SELECT al.id, al.edition_group, COALESCE(NULLIF(al.album_artist, ''), ar.name, ''), al.release_type
         FROM albums al LEFT JOIN artists ar ON ar.id = al.artist_id
         ORDER BY al.id",
    )?;
    let albums = stmt.query_map([], |row| {
        Ok(AlbumSoundSource {
            id: row.get(0)?,
            version_group: row.get(1)?,
            artist: row.get(2)?,
            release_type: row.get(3)?,
            profile_owners: Vec::new(),
        })
    })?;
    let mut out = Vec::new();
    for album in albums {
        let mut album = album?;
        if let Some(tracks) = owners.remove(&album.id) {
            album.profile_owners = tracks;
            out.push(album);
        }
    }
    Ok(out)
}

/// Preferred tracks (no copies) of an album, for a seed made of several tracks.
pub fn album_track_ids(conn: &Connection, album_id: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id FROM tracks WHERE album_id = ?1 AND copy_of IS NULL ORDER BY disc_number, track_number",
    )?;
    let rows = stmt.query_map([album_id], |row| row.get(0))?;
    rows.collect()
}

/// Up to `limit` preferred tracks by an artist (most played first), for a seed made of several tracks.
pub fn artist_track_ids(
    conn: &Connection,
    artist_id: &str,
    limit: usize,
) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id FROM tracks WHERE artist_id = ?1 AND copy_of IS NULL
         ORDER BY play_count DESC, id LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![artist_id, limit as i64], |row| row.get(0))?;
    rows.collect()
}

/// Whether a library scan is running (the lane waits for it).
pub fn scan_running(conn: &Connection) -> rusqlite::Result<bool> {
    if !crate::table_exists(conn, "scan_jobs") {
        return Ok(false);
    }
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM scan_jobs WHERE status = 'running')",
        [],
        |row| row.get(0),
    )
}

/// Whether deep analysis has work the lane gives way to: any job running, or one asked for by someone (above
/// background priority) waiting.
pub fn deep_analysis_busy(conn: &Connection) -> rusqlite::Result<bool> {
    if !crate::table_exists(conn, "deep_analysis_jobs") {
        return Ok(false);
    }
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM deep_analysis_jobs
                       WHERE status = 'running' OR (status = 'pending' AND priority > ?1))",
        [crate::boogiemix::DEEP_ANALYSIS_PRIORITY_BACKGROUND],
        |row| row.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = "panns-cnn14";

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE tracks (id TEXT PRIMARY KEY, file_path TEXT NOT NULL, duration REAL NOT NULL DEFAULT 0,
               added_at TEXT, copy_of TEXT);
             INSERT INTO tracks VALUES
               ('t1', '/m/1.flac', 200.04, '2026-01-01', NULL),
               ('t2', '/m/2.flac', 100.0, '2026-03-01', NULL),
               ('t3', '/m/3.flac', 300.0, '2026-02-01', NULL),
               ('t2b', '/m/2b.mp3', 100.0, '2026-04-01', 't2');",
        )
        .unwrap();
        ensure_sound_profiles_schema(&conn).unwrap();
        conn
    }

    fn ids(work: &[ProfileWork]) -> Vec<&str> {
        work.iter().map(|w| w.track_id.as_str()).collect()
    }

    fn profile(byte: u8) -> Vec<u8> {
        vec![byte; PROFILE_BYTES]
    }

    #[test]
    fn picks_tracks_without_profiles_newest_first_leaving_out_copies_and_skips() {
        let conn = db();
        let none = HashSet::new();
        let work = tracks_needing_profiles(&conn, MODEL, 1, 10, &none).unwrap();
        assert_eq!(ids(&work), ["t2", "t3", "t1"]);
        assert_eq!(work[2].duration, 200.04);
        let skip = HashSet::from(["t2".to_string()]);
        assert_eq!(
            ids(&tracks_needing_profiles(&conn, MODEL, 1, 1, &skip).unwrap()),
            ["t3"]
        );
    }

    #[test]
    fn a_mixs_tracks_needing_profiles_follow_its_order_through_copies() {
        let conn = db();
        let mix = |list: &[&str], version: i64| {
            let list: Vec<String> = list.iter().map(|s| (*s).to_string()).collect();
            tracks_needing_profiles_among(&conn, MODEL, version, &list).unwrap()
        };
        // A copy stands in for its preferred track, once; unknown ids are left out.
        assert_eq!(
            ids(&mix(&["t3", "t2b", "gone", "t2", "t1"], 1)),
            ["t3", "t2", "t1"]
        );
        record_profiles(&conn, MODEL, 1, &[("t2".into(), profile(2))]).unwrap();
        assert_eq!(ids(&mix(&["t2b", "t1"], 1)), ["t1"]);
        assert_eq!(mix(&["t1"], 1)[0].duration, 200.04);
        assert_eq!(
            ids(&mix(&["t2b"], 2)),
            ["t2"],
            "an old version counts as missing"
        );
        assert!(mix(&[], 1).is_empty());
    }

    #[test]
    fn a_stored_profile_counts_until_model_version_or_length_change() {
        let conn = db();
        let none = HashSet::new();
        let written = record_profiles(
            &conn,
            MODEL,
            1,
            &[
                ("t1".into(), profile(1)),
                ("t2".into(), profile(2)),
                ("gone".into(), profile(3)),
                ("t3".into(), vec![0; 10]),
            ],
        )
        .unwrap();
        assert_eq!(
            written, 2,
            "a deleted track and a short profile are skipped"
        );
        assert_eq!(
            ids(&tracks_needing_profiles(&conn, MODEL, 1, 10, &none).unwrap()),
            ["t3"]
        );
        assert_eq!(
            profile_counts(&conn, MODEL, 1).unwrap(),
            ProfileCounts {
                profiled: 2,
                total: 3
            }
        );
        // A new model version re-queues everything.
        assert_eq!(
            ids(&tracks_needing_profiles(&conn, MODEL, 2, 10, &none).unwrap()),
            ["t2", "t3", "t1"]
        );
        assert_eq!(profile_counts(&conn, MODEL, 2).unwrap().profiled, 0);
        // A tiny length difference keeps the profile; a real one re-queues the track.
        conn.execute("UPDATE tracks SET duration = 200.01 WHERE id = 't1'", [])
            .unwrap();
        assert_eq!(
            ids(&tracks_needing_profiles(&conn, MODEL, 1, 10, &none).unwrap()),
            ["t3"]
        );
        conn.execute("UPDATE tracks SET duration = 215 WHERE id = 't1'", [])
            .unwrap();
        assert_eq!(
            ids(&tracks_needing_profiles(&conn, MODEL, 1, 10, &none).unwrap()),
            ["t3", "t1"]
        );
        // Writing again replaces the row and its fingerprint.
        record_profiles(&conn, MODEL, 1, &[("t1".into(), profile(9))]).unwrap();
        assert_eq!(
            ids(&tracks_needing_profiles(&conn, MODEL, 1, 10, &none).unwrap()),
            ["t3"]
        );
        let stored: (Vec<u8>, String) = conn
            .query_row(
                "SELECT profile, file_fingerprint FROM track_sound_profiles WHERE track_id = 't1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(stored, (profile(9), "d2150".to_string()));
    }

    #[test]
    fn pages_through_current_profiles_and_deleting_a_track_drops_its_profile() {
        let conn = db();
        record_profiles(
            &conn,
            MODEL,
            1,
            &[
                ("t1".into(), profile(1)),
                ("t2".into(), profile(2)),
                ("t3".into(), profile(3)),
            ],
        )
        .unwrap();
        let first = profiles_page(&conn, MODEL, 1, "", 2).unwrap();
        assert_eq!(
            first.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            ["t1", "t2"]
        );
        let rest = profiles_page(&conn, MODEL, 1, "t2", 2).unwrap();
        assert_eq!(rest, vec![("t3".to_string(), profile(3))]);
        assert!(profiles_page(&conn, MODEL, 2, "", 10).unwrap().is_empty());
        conn.execute("DELETE FROM tracks WHERE id = 't3'", [])
            .unwrap();
        assert_eq!(profiles_page(&conn, MODEL, 1, "t2", 10).unwrap(), vec![]);
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM track_sound_profiles", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(left, 2);
    }

    #[test]
    fn a_copy_uses_its_preferred_tracks_profile() {
        let conn = db();
        assert_eq!(profile_owner(&conn, "t2b").unwrap().as_deref(), Some("t2"));
        assert_eq!(profile_owner(&conn, "t1").unwrap().as_deref(), Some("t1"));
        assert_eq!(profile_owner(&conn, "nope").unwrap(), None);
    }

    #[test]
    fn busy_checks_read_scans_and_deep_analysis_jobs() {
        let conn = db();
        assert!(!scan_running(&conn).unwrap());
        assert!(!deep_analysis_busy(&conn).unwrap());
        conn.execute_batch(
            "CREATE TABLE scan_jobs (id TEXT PRIMARY KEY, status TEXT);
             CREATE TABLE deep_analysis_jobs (id TEXT PRIMARY KEY, status TEXT, priority INTEGER);
             INSERT INTO scan_jobs VALUES ('s1', 'done');
             INSERT INTO deep_analysis_jobs VALUES ('d1', 'pending', 10), ('d2', 'done', 70);",
        )
        .unwrap();
        assert!(!scan_running(&conn).unwrap());
        assert!(
            !deep_analysis_busy(&conn).unwrap(),
            "waiting background work doesn't hold the lane"
        );
        conn.execute_batch(
            "UPDATE scan_jobs SET status = 'running';
             INSERT INTO deep_analysis_jobs VALUES ('d3', 'pending', 70);",
        )
        .unwrap();
        assert!(scan_running(&conn).unwrap());
        assert!(deep_analysis_busy(&conn).unwrap());
        conn.execute_batch(
            "UPDATE deep_analysis_jobs SET status = 'done' WHERE id = 'd3';
             UPDATE deep_analysis_jobs SET status = 'running' WHERE id = 'd1';",
        )
        .unwrap();
        assert!(deep_analysis_busy(&conn).unwrap());
    }

    #[test]
    fn the_migration_runs_on_a_fresh_database_and_again_without_harm() {
        let dir = std::env::temp_dir().join(format!(
            "sound-profiles-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::init_db(&dir).unwrap().connection;
        assert!(crate::table_exists(&conn, "track_sound_profiles"));
        let applied: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE id = '2026-12-14-track-sound-profiles'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(applied, 1);
        ensure_sound_profiles_schema(&conn).unwrap();
        drop(conn);
        let _ = std::fs::remove_dir_all(dir);
    }
}
