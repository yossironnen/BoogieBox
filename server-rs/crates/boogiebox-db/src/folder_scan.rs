//! Folder scans: the parts of a library a scan is limited to, which libraries are watched for changes, and
//! the lookups the watcher and the scanner share.

use crate::{
    jobs::{self, scan_path_identity, JobError},
    music::EntityId,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::MAIN_SEPARATOR;

/// One folder a scan is limited to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanScope {
    /// Folder path, spelled like the library folder it sits in.
    pub path: String,
    /// `true` covers every subfolder; `false` only the files directly in the folder.
    pub deep: bool,
}

/// How scope paths compare: as the file system tells them apart, without a trailing separator. Unlike
/// `normalize_scan_path` this keeps `ABC` and `abc` apart on Linux, where they are two folders.
fn comparable(path: &str) -> String {
    let mut key = scan_path_identity(path);
    if cfg!(windows) {
        key = key.replace('/', "\\");
    }
    while key.len() > 1 && key.ends_with(MAIN_SEPARATOR) {
        key.pop();
    }
    key
}

/// Whether a file name can follow `folder` directly: `/`, or a whole drive, which is stored as `D:`.
fn joins_directly(folder: &str) -> bool {
    folder.ends_with(MAIN_SEPARATOR) || (cfg!(windows) && folder.ends_with(':'))
}

fn is_under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with(MAIN_SEPARATOR) || joins_directly(folder))
}

/// Scan scopes prepared for testing many paths.
#[derive(Debug, Clone)]
pub struct ScopeFilter(Vec<(String, bool)>);

impl ScopeFilter {
    pub fn new(scopes: &[ScanScope]) -> Self {
        Self(
            scopes
                .iter()
                .map(|scope| (comparable(&scope.path), scope.deep))
                .collect(),
        )
    }

    /// Everything in and below `folder`.
    pub fn deep(folder: &str) -> Self {
        Self(vec![(comparable(folder), true)])
    }

    /// Whether a scan of these scopes looks at `file_path`.
    pub fn covers(&self, file_path: &str) -> bool {
        let path = comparable(file_path);
        self.0.iter().any(|(folder, deep)| {
            if *deep {
                path == *folder || is_under(&path, folder)
            } else {
                is_under(&path, folder)
                    && !path[folder.len()..]
                        .trim_start_matches(MAIN_SEPARATOR)
                        .contains(MAIN_SEPARATOR)
            }
        })
    }
}

/// Drops duplicates and scopes that lie inside another deep scope.
pub fn collapse_scopes(scopes: Vec<ScanScope>) -> Vec<ScanScope> {
    let mut keyed: Vec<(String, ScanScope)> = scopes
        .into_iter()
        .map(|scope| (comparable(&scope.path), scope))
        .collect();
    // A folder's deep scope sorts before its shallow one, so the dedup keeps the deep one.
    keyed.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.deep.cmp(&a.1.deep)));
    keyed.dedup_by(|later, first| later.0 == first.0);
    let deep: Vec<String> = keyed
        .iter()
        .filter(|(_, scope)| scope.deep)
        .map(|(key, _)| key.clone())
        .collect();
    keyed
        .into_iter()
        .filter(|(key, _)| !deep.iter().any(|folder| is_under(key, folder)))
        .map(|(_, scope)| scope)
        .collect()
}

/// Scopes as stored in `scan_jobs.scope_paths`; anything unreadable means the whole library.
pub(crate) fn parse_scopes(stored: Option<&str>) -> Option<Vec<ScanScope>> {
    serde_json::from_str::<Vec<ScanScope>>(stored?)
        .ok()
        .filter(|scopes| !scopes.is_empty())
}

/// Queues a scan of `scopes` only. `None` while the library has another scan queued or running: the
/// caller keeps its changes and asks again.
pub fn enqueue_folder_scan(
    conn: &Connection,
    library_id: &EntityId,
    scopes: &[ScanScope],
) -> Result<Option<EntityId>, JobError> {
    if scopes.is_empty() || has_active_scan(conn, library_id)? {
        return Ok(None);
    }
    let stored = serde_json::to_string(scopes)
        .map_err(|err| JobError::Db(rusqlite::Error::ToSqlConversionFailure(Box::new(err))))?;
    let job_id = EntityId::Str(jobs::new_id());
    conn.execute(
        "INSERT INTO scan_jobs(id, library_id, status, scope_paths) VALUES(?1, ?2, 'pending', ?3)",
        params![job_id, library_id, stored],
    )?;
    Ok(Some(job_id))
}

/// Whether any scan of the library is queued or running.
pub fn has_active_scan(conn: &Connection, library_id: &EntityId) -> Result<bool, JobError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM scan_jobs
          WHERE library_id=?1 AND status IN ('pending','running'))",
        [library_id],
        |row| row.get(0),
    )?)
}

/// Whether a scan of the whole library, still to run or started after a change `age_secs` ago, picks that
/// change up anyway.
pub fn full_scan_covers(
    conn: &Connection,
    library_id: &EntityId,
    age_secs: u64,
) -> Result<bool, JobError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM scan_jobs
          WHERE library_id=?1 AND scope_paths IS NULL
            AND (status='pending'
                 OR (status='running'
                     AND CAST(strftime('%s','now') AS INTEGER) - CAST(strftime('%s', started_at) AS INTEGER)
                         < ?2)))",
        params![library_id, i64::try_from(age_secs).unwrap_or(i64::MAX)],
        |row| row.get(0),
    )?)
}

/// A library watched for changes, with its folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedLibrary {
    pub id: EntityId,
    pub folders: Vec<String>,
}

/// Libraries to watch: switched on and scanned at least once (the first scan is the user's to start).
pub fn watched_libraries(conn: &Connection) -> Result<Vec<WatchedLibrary>, JobError> {
    let ids: Vec<EntityId> = conn
        .prepare(
            "SELECT id FROM libraries WHERE watch_enabled=1 AND last_scan IS NOT NULL ORDER BY id",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ids.into_iter()
        .map(|id| {
            let folders = jobs::library_folder_paths(conn, &id)?;
            Ok(WatchedLibrary { id, folders })
        })
        .collect()
}

/// Switches watching for changes on or off for one library.
pub fn set_library_watch(
    conn: &Connection,
    library_id: &EntityId,
    enabled: bool,
) -> Result<(), JobError> {
    let changed = conn.execute(
        "UPDATE libraries SET watch_enabled=?1 WHERE id=?2",
        params![enabled, library_id],
    )?;
    if changed == 0 {
        return Err(JobError::LibraryNotFound);
    }
    Ok(())
}

/// What the library holds at a path that is gone from disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TracksAt {
    Nothing,
    /// The path is a track's file.
    File,
    /// The path is a folder with tracks somewhere below it.
    Folder,
}

/// See [`TracksAt`]. Uses the `file_path` index.
pub fn tracks_at(
    conn: &Connection,
    library_id: &EntityId,
    path: &str,
) -> Result<TracksAt, JobError> {
    let file: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM tracks WHERE file_path=?1 AND library_id=?2",
            params![path, library_id],
            |row| row.get(0),
        )
        .optional()?;
    if file.is_some() {
        return Ok(TracksAt::File);
    }
    let folder = path.trim_end_matches(MAIN_SEPARATOR);
    // Everything that starts with "folder/": up to the character after the separator.
    let after = char::from(MAIN_SEPARATOR as u8 + 1);
    let below: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tracks
          WHERE file_path > ?1 AND file_path < ?2 AND library_id=?3)",
        params![
            format!("{folder}{MAIN_SEPARATOR}"),
            format!("{folder}{after}"),
            library_id
        ],
        |row| row.get(0),
    )?;
    Ok(if below {
        TracksAt::Folder
    } else {
        TracksAt::Nothing
    })
}

/// `(file path, file size)` of every track the library has below `folder`.
pub fn stored_files_under(
    conn: &Connection,
    library_id: &EntityId,
    folder: &str,
) -> Result<Vec<(String, i64)>, JobError> {
    let filter = ScopeFilter::deep(folder);
    let mut stmt =
        conn.prepare("SELECT file_path, COALESCE(file_size, 0) FROM tracks WHERE library_id=?1")?;
    let rows = stmt.query_map([library_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut files = Vec::new();
    for row in rows {
        let (path, size): (String, i64) = row?;
        if filter.covers(&path) {
            files.push((path, size));
        }
    }
    Ok(files)
}

/// What identifies a track whose file is gone, to find it again under another path.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackFingerprint {
    pub id: EntityId,
    pub file_path: String,
    pub file_size: i64,
    pub duration: f64,
    pub title: String,
    pub artist: String,
}

/// Fingerprints of the tracks in `ids` (unknown ids are skipped).
pub fn track_fingerprints(
    conn: &Connection,
    ids: &[EntityId],
) -> Result<Vec<TrackFingerprint>, JobError> {
    let mut stmt = conn.prepare(
        "SELECT id, file_path, COALESCE(file_size, 0), COALESCE(duration, 0.0), title,
                COALESCE(artist_credit, '')
         FROM tracks WHERE id=?1",
    )?;
    let mut found = Vec::with_capacity(ids.len());
    for id in ids {
        found.extend(
            stmt.query_row([id], |row| {
                Ok(TrackFingerprint {
                    id: row.get(0)?,
                    file_path: row.get(1)?,
                    file_size: row.get(2)?,
                    duration: row.get(3)?,
                    title: row.get(4)?,
                    artist: row.get(5)?,
                })
            })
            .optional()?,
        );
    }
    Ok(found)
}

/// Points a track at the new place of its file, so it keeps its id and with it plays, ratings, playlists
/// and analysis. `false` when another track already has that path.
pub fn move_track_file(
    conn: &Connection,
    track_id: &EntityId,
    new_path: &str,
) -> Result<bool, JobError> {
    Ok(conn.execute(
        "UPDATE OR IGNORE tracks SET file_path=?1 WHERE id=?2",
        params![new_path, track_id],
    )? > 0)
}

/// Migration `2026-12-31-folder-watch`: the per-library switch and the folders a scan is limited to.
pub(crate) fn ensure_folder_watch_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
    for (table, column, definition) in [
        ("libraries", "watch_enabled", "INTEGER NOT NULL DEFAULT 1"),
        ("scan_jobs", "scope_paths", "TEXT"),
    ] {
        if crate::table_exists(conn, table) && !crate::column_exists(conn, table, column)? {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {column} {definition}"
            ))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        init_db,
        jobs::{
            claim_next_scan_job, claim_scan_job, create_library, enqueue_scan_job,
            CreateLibraryInput,
        },
    };

    /// A path built with this system's separator.
    fn p(parts: &[&str]) -> String {
        let sep = MAIN_SEPARATOR.to_string();
        let root = if cfg!(windows) { "D:\\" } else { "/" };
        format!("{root}{}", parts.join(&sep))
    }

    fn scope(parts: &[&str], deep: bool) -> ScanScope {
        ScanScope {
            path: p(parts),
            deep,
        }
    }

    fn library(prefix: &str) -> (Connection, EntityId) {
        let dir = std::env::temp_dir().join(format!("folder-scan-{prefix}-{}", jobs::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = init_db(&dir).unwrap().connection;
        let library = create_library(
            &conn,
            CreateLibraryInput {
                folders: vec![p(&["music"])],
                name: Some("Watched".into()),
                library_type: None,
                scanner_profile: None,
                metadata_mode: None,
            },
        )
        .unwrap();
        (conn, library.id)
    }

    fn add_track(conn: &Connection, library_id: &EntityId, id: &str, path: &str) {
        conn.execute_batch(
            "INSERT OR IGNORE INTO artists(id, name) VALUES('ar', 'Artist');
             INSERT OR IGNORE INTO albums(id, title, album_artist) VALUES('al', 'Album', 'Artist');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_name, file_path, file_size,
                                artist_credit)
             VALUES(?1, ?2, 'ar', 'al', ?1, ?1, ?3, 7, 'Artist')",
            params![id, library_id, path],
        )
        .unwrap();
    }

    #[test]
    fn scopes_cover_whole_folders_or_only_their_own_files() {
        let deep = ScopeFilter::new(&[scope(&["music", "Album"], true)]);
        assert!(deep.covers(&p(&["music", "Album", "1.mp3"])));
        assert!(deep.covers(&p(&["music", "Album", "CD1", "1.mp3"])));
        assert!(!deep.covers(&p(&["music", "Album 2", "1.mp3"])));
        assert!(!deep.covers(&p(&["music", "1.mp3"])));

        let shallow = ScopeFilter::new(&[scope(&["music", "Album"], false)]);
        assert!(shallow.covers(&p(&["music", "Album", "1.mp3"])));
        assert!(!shallow.covers(&p(&["music", "Album", "CD1", "1.mp3"])));

        // Files right in a drive or file system root.
        let root = ScopeFilter::new(&[scope(&[], false)]);
        assert!(root.covers(&p(&["1.mp3"])));
        assert!(!root.covers(&p(&["music", "1.mp3"])));
        assert!(ScopeFilter::deep(&p(&[])).covers(&p(&["music", "1.mp3"])));
        if cfg!(windows) {
            let drive = [ScanScope {
                path: "D:".into(),
                deep: false,
            }];
            assert!(ScopeFilter::new(&drive).covers("D:1.mp3"));
            assert!(!ScopeFilter::new(&drive).covers("D:music\\1.mp3"));
            assert!(ScopeFilter::deep("D:").covers("D:music\\1.mp3"));
        }

        // Letter case matters only where the file system says so.
        assert_eq!(deep.covers(&p(&["music", "ALBUM", "1.mp3"])), cfg!(windows));
    }

    #[test]
    fn collapse_drops_duplicates_and_nested_scopes() {
        let collapsed = collapse_scopes(vec![
            scope(&["music", "A", "CD1"], false),
            scope(&["music", "A"], false),
            scope(&["music", "A"], true),
            scope(&["music", "B"], false),
            scope(&["music", "B", "CD1"], false),
            scope(&["music", "B"], false),
        ]);
        assert_eq!(
            collapsed,
            vec![
                scope(&["music", "A"], true),
                scope(&["music", "B"], false),
                scope(&["music", "B", "CD1"], false),
            ]
        );
    }

    #[test]
    fn folder_scan_waits_for_other_scans_and_a_full_scan_takes_a_queued_one_over() {
        let (conn, library_id) = library("queue");
        let scopes = [scope(&["music", "A"], true)];
        assert!(enqueue_folder_scan(&conn, &library_id, &[])
            .unwrap()
            .is_none());
        let job = enqueue_folder_scan(&conn, &library_id, &scopes)
            .unwrap()
            .unwrap();
        assert!(has_active_scan(&conn, &library_id).unwrap());
        assert!(enqueue_folder_scan(&conn, &library_id, &scopes)
            .unwrap()
            .is_none());
        assert!(!full_scan_covers(&conn, &library_id, 60).unwrap());

        // A user's Scan is for the whole library, so the queued folder scan becomes that.
        let full = enqueue_scan_job(&conn, &library_id.to_string()).unwrap();
        assert_eq!(full, job);
        assert!(full_scan_covers(&conn, &library_id, 0).unwrap());
        let claimed = claim_scan_job(&conn, &full).unwrap().unwrap();
        assert!(claimed.scopes.is_none());
        // Running: it covers a change from before it started, not one made since.
        conn.execute(
            "UPDATE scan_jobs SET started_at=datetime('now', '-10 seconds')",
            [],
        )
        .unwrap();
        assert!(full_scan_covers(&conn, &library_id, 60).unwrap());
        assert!(!full_scan_covers(&conn, &library_id, 5).unwrap());
    }

    #[test]
    fn a_full_scan_queues_behind_a_running_folder_scan() {
        let (conn, library_id) = library("behind");
        let folder_job = enqueue_folder_scan(&conn, &library_id, &[scope(&["music", "A"], false)])
            .unwrap()
            .unwrap();
        let claimed = claim_scan_job(&conn, &folder_job).unwrap().unwrap();
        assert_eq!(claimed.scopes, Some(vec![scope(&["music", "A"], false)]));

        let full = enqueue_scan_job(&conn, &library_id.to_string()).unwrap();
        assert_ne!(full, folder_job);
        assert_eq!(
            enqueue_scan_job(&conn, &library_id.to_string()).unwrap(),
            full
        );
        assert!(claim_scan_job(&conn, &full).unwrap().is_none());
        assert!(claim_next_scan_job(&conn).unwrap().is_none());

        conn.execute(
            "UPDATE scan_jobs SET status='done' WHERE id=?1",
            [&folder_job],
        )
        .unwrap();
        assert!(claim_scan_job(&conn, &full).unwrap().is_some());
    }

    #[test]
    fn unreadable_scopes_mean_the_whole_library() {
        assert_eq!(parse_scopes(None), None);
        assert_eq!(parse_scopes(Some("not json")), None);
        assert_eq!(parse_scopes(Some("[]")), None);
    }

    #[test]
    fn libraries_are_watched_after_their_first_scan_while_switched_on() {
        let (conn, library_id) = library("watched");
        assert!(watched_libraries(&conn).unwrap().is_empty());
        conn.execute("UPDATE libraries SET last_scan=datetime('now')", [])
            .unwrap();
        let watched = watched_libraries(&conn).unwrap();
        assert_eq!(watched.len(), 1);
        assert_eq!(watched[0].folders, vec![p(&["music"])]);

        set_library_watch(&conn, &library_id, false).unwrap();
        assert!(watched_libraries(&conn).unwrap().is_empty());
        assert!(matches!(
            set_library_watch(&conn, &EntityId::Str("nope".into()), true),
            Err(JobError::LibraryNotFound)
        ));
    }

    #[test]
    fn finds_what_the_library_has_at_a_missing_path() {
        let (conn, library_id) = library("at");
        let file = p(&["music", "A", "1.mp3"]);
        add_track(&conn, &library_id, "t1", &file);
        add_track(&conn, &library_id, "t2", &p(&["music", "A-side", "2.mp3"]));
        let at = |path: &str| tracks_at(&conn, &library_id, path).unwrap();
        assert_eq!(at(&file), TracksAt::File);
        assert_eq!(at(&p(&["music", "A"])), TracksAt::Folder);
        assert_eq!(at(&p(&["music", "A", "cover.jpg"])), TracksAt::Nothing);
        assert_eq!(at(&p(&["music", "A-"])), TracksAt::Nothing);

        assert_eq!(
            stored_files_under(&conn, &library_id, &p(&["music", "A"])).unwrap(),
            vec![(file, 7)]
        );
    }

    #[test]
    fn moving_a_track_never_takes_another_tracks_path() {
        let (conn, library_id) = library("move");
        let (one, two) = (p(&["music", "1.mp3"]), p(&["music", "2.mp3"]));
        add_track(&conn, &library_id, "t1", &one);
        add_track(&conn, &library_id, "t2", &two);
        let id = EntityId::Str("t1".into());
        assert!(!move_track_file(&conn, &id, &two).unwrap());
        let moved = p(&["music", "new.mp3"]);
        assert!(move_track_file(&conn, &id, &moved).unwrap());
        let found = track_fingerprints(&conn, &[id, EntityId::Str("gone".into())]).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].file_path, moved);
        assert_eq!(found[0].artist, "Artist");
    }
}
