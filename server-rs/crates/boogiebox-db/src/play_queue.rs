//! The user's one saved play queue, shared by the web player (desktop page, mobile shell, desktop app) and
//! Subsonic apps (`getPlayQueue`/`savePlayQueue`). Stored in `subsonic_play_queues`, one row per user
//! (`wip/browser-queue-persistence-plan.md`).
//!
//! Entry ids are stored in the Subsonic forms: a library track id, `mx-<output id>` for a BoogieMix output and
//! `radio:<station id>` for an internet radio station (Subsonic reads drop ids they can't resolve). The web
//! uses `boogiemix:<output id>` for mixes; [`to_stored_id`] and [`to_web_id`] convert.
//!
//! `revision` goes up on every queue change from any client, so a web page can tell whether the queue it
//! shows is still the saved one. Position saves never change it.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use crate::subsonic::MAX_PLAY_QUEUE;

/// Stored id prefix of a BoogieMix output (the Subsonic song id of a mix).
pub const STORED_MIX_PREFIX: &str = "mx-";
/// Web id prefix of a BoogieMix output.
pub const WEB_MIX_PREFIX: &str = "boogiemix:";
/// Id prefix of an internet radio station (same on the web and in storage).
pub const RADIO_PREFIX: &str = "radio:";
/// Longest `device_id` / `changed_by` stored.
const MAX_LABEL_CHARS: usize = 64;
/// Largest `web_state` JSON stored; anything larger is dropped.
const MAX_WEB_STATE_BYTES: usize = 4096;
/// Entries kept before the current one when a longer queue is cut to [`MAX_PLAY_QUEUE`].
const KEEP_BEFORE_CURRENT: usize = 100;

/// Migration `2026-12-20-play-queue-web-fields`: who saved the queue (a web device; NULL = a Subsonic app),
/// the web player's extra state and the change counter.
pub fn ensure_play_queue_web_columns(conn: &Connection) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "subsonic_play_queues") {
        return Ok(());
    }
    for (column, definition) in [
        ("device_id", "TEXT"),
        ("web_state", "TEXT"),
        ("revision", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        if !crate::column_exists(conn, "subsonic_play_queues", column)? {
            conn.execute_batch(&format!(
                "ALTER TABLE subsonic_play_queues ADD COLUMN {column} {definition};"
            ))?;
        }
    }
    Ok(())
}

/// A web id as stored (`boogiemix:<id>` → `mx-<id>`; everything else unchanged).
pub fn to_stored_id(web_id: &str) -> String {
    match web_id.strip_prefix(WEB_MIX_PREFIX) {
        Some(output) => format!("{STORED_MIX_PREFIX}{output}"),
        None => web_id.to_owned(),
    }
}

/// A stored id as the web uses it (`mx-<id>` → `boogiemix:<id>`; everything else unchanged).
pub fn to_web_id(stored_id: &str) -> String {
    match stored_id.strip_prefix(STORED_MIX_PREFIX) {
        Some(output) => format!("{WEB_MIX_PREFIX}{output}"),
        None => stored_id.to_owned(),
    }
}

fn label(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.chars().take(MAX_LABEL_CHARS).collect())
}

/// One web save of the whole queue.
#[derive(Debug, Clone, Copy)]
pub struct WebQueueSave<'a> {
    /// Web ids in queue order (a track may repeat).
    pub ids: &'a [String],
    pub current_idx: Option<usize>,
    pub position_ms: i64,
    /// Queue source, shuffle and repeat, as the web player sends them (JSON).
    pub web_state: Option<&'a str>,
    pub device_id: &'a str,
    /// "BoogieBox web", "BoogieBox mobile" or "BoogieBox desktop".
    pub client: &'a str,
}

/// The part of a queue longer than [`MAX_PLAY_QUEUE`] that is kept: up to [`KEEP_BEFORE_CURRENT`] entries
/// before the current one and the rest after it. Returns `(start, end)`.
pub fn kept_window(len: usize, current_idx: Option<usize>) -> (usize, usize) {
    if len <= MAX_PLAY_QUEUE {
        return (0, len);
    }
    let current = current_idx.unwrap_or(0).min(len - 1);
    let start = current
        .saturating_sub(KEEP_BEFORE_CURRENT)
        .min(len - MAX_PLAY_QUEUE);
    (start, start + MAX_PLAY_QUEUE)
}

/// Replaces the user's saved queue with the web player's and returns the new revision. Empty `ids` delete it
/// (revision 0).
pub fn save_web_play_queue(
    conn: &Connection,
    user_id: &str,
    save: WebQueueSave<'_>,
) -> rusqlite::Result<i64> {
    if save.ids.is_empty() {
        clear_play_queue(conn, user_id)?;
        return Ok(0);
    }
    let (start, end) = kept_window(save.ids.len(), save.current_idx);
    let stored: Vec<String> = save.ids[start..end]
        .iter()
        .map(|id| to_stored_id(id))
        .collect();
    let ids = serde_json::to_string(&stored).unwrap_or_else(|_| "[]".to_owned());
    let current = save
        .current_idx
        .and_then(|i| i.checked_sub(start))
        .filter(|i| *i < stored.len())
        .map(|i| i as i64);
    let web_state = save
        .web_state
        .filter(|state| state.len() <= MAX_WEB_STATE_BYTES);
    conn.execute(
        "INSERT INTO subsonic_play_queues(user_id, track_ids, current_idx, position_ms, changed_at, changed_by,
                                          device_id, web_state, revision)
         VALUES (?1, ?2, ?3, ?4, datetime('now'), ?5, ?6, ?7, 1)
         ON CONFLICT(user_id) DO UPDATE SET
           track_ids = excluded.track_ids, current_idx = excluded.current_idx,
           position_ms = excluded.position_ms, changed_at = excluded.changed_at,
           changed_by = excluded.changed_by, device_id = excluded.device_id,
           web_state = excluded.web_state, revision = subsonic_play_queues.revision + 1",
        params![
            user_id,
            ids,
            current,
            save.position_ms.max(0),
            label(save.client),
            label(save.device_id),
            web_state,
        ],
    )?;
    conn.query_row(
        "SELECT revision FROM subsonic_play_queues WHERE user_id = ?1",
        [user_id],
        |row| row.get(0),
    )
}

/// Empties the user's saved queue. The row stays with an empty list (read as "no queue") so the revision keeps
/// counting up: a client still holding an older revision can't write into the next queue.
pub(crate) fn clear_play_queue(conn: &Connection, user_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE subsonic_play_queues
            SET track_ids = '[]', current_idx = NULL, position_ms = 0, device_id = NULL, web_state = NULL,
                changed_at = datetime('now'), revision = revision + 1
          WHERE user_id = ?1",
        [user_id],
    )?;
    Ok(())
}

/// Stores the queue without its entries that no longer exist, if `revision` is still the saved queue's, and
/// returns the new revision (`None`: another client changed it first). Who saved it last and when stay as
/// they were. Positions the web player sends count only the entries it was given, so the stored list must
/// match them.
pub fn store_cleaned_queue(
    conn: &Connection,
    user_id: &str,
    revision: i64,
    stored_ids: &[String],
    current_idx: Option<usize>,
    position_ms: i64,
) -> rusqlite::Result<Option<i64>> {
    let ids = serde_json::to_string(stored_ids).unwrap_or_else(|_| "[]".to_owned());
    let current = current_idx
        .filter(|i| *i < stored_ids.len())
        .map(|i| i as i64);
    let changed = conn.execute(
        "UPDATE subsonic_play_queues
            SET track_ids = ?3, current_idx = ?4, position_ms = ?5, revision = revision + 1
          WHERE user_id = ?1 AND revision = ?2",
        params![user_id, revision, ids, current, position_ms.max(0)],
    )?;
    Ok((changed > 0).then_some(revision + 1))
}

/// Moves the saved queue's current entry and position, if `revision` is still the saved queue's. Returns
/// `false` (nothing changed) when another client changed the queue since, there is no queue, or
/// `current_idx` is outside it.
pub fn save_play_queue_position(
    conn: &Connection,
    user_id: &str,
    revision: i64,
    current_idx: usize,
    position_ms: i64,
    device_id: &str,
    client: &str,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE subsonic_play_queues
            SET current_idx = ?3, position_ms = ?4, device_id = ?5, changed_by = ?6, changed_at = datetime('now')
          WHERE user_id = ?1 AND revision = ?2 AND ?3 < json_array_length(track_ids)",
        params![
            user_id,
            revision,
            current_idx as i64,
            position_ms.max(0),
            label(device_id),
            label(client),
        ],
    )?;
    Ok(changed > 0)
}

/// The saved queue as the web player reads it (stored ids, unresolved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedWebQueue {
    pub ids: Vec<String>,
    pub current_idx: Option<usize>,
    pub position_ms: i64,
    /// `YYYY-MM-DD HH:MM:SS`, UTC.
    pub changed_at: String,
    pub changed_by: Option<String>,
    /// The web device that saved it last; `None` after a Subsonic app saved it.
    pub device_id: Option<String>,
    pub web_state: Option<String>,
    pub revision: i64,
}

/// The user's saved queue, if any.
pub fn get_web_play_queue(
    conn: &Connection,
    user_id: &str,
) -> rusqlite::Result<Option<SavedWebQueue>> {
    conn.query_row(
        "SELECT track_ids, current_idx, position_ms, changed_at, changed_by, device_id, web_state, revision
           FROM subsonic_play_queues WHERE user_id = ?1 AND json_array_length(track_ids) > 0",
        [user_id],
        |row| {
            let raw: String = row.get(0)?;
            Ok(SavedWebQueue {
                ids: serde_json::from_str(&raw).unwrap_or_default(),
                current_idx: row
                    .get::<_, Option<i64>>(1)?
                    .and_then(|i| usize::try_from(i).ok()),
                position_ms: row.get(2)?,
                changed_at: row.get(3)?,
                changed_by: row.get(4)?,
                device_id: row.get(5)?,
                web_state: row.get(6)?,
                revision: row.get(7)?,
            })
        },
    )
    .optional()
}

/// One saved entry that still exists, as the web player needs it.
#[derive(Debug, Clone, PartialEq)]
pub enum QueueEntry {
    /// A library track, in the same shape as playlist track lists.
    Track(Value),
    /// A BoogieMix output of this user (web id `boogiemix:<id>`).
    Mix(String),
    /// An internet radio station (web id `radio:<id>`).
    Radio(String),
}

/// Resolves stored ids, in order; `None` for an entry that no longer exists (or is another user's mix).
pub fn resolve_entries(
    conn: &Connection,
    user_id: &str,
    stored_ids: &[String],
) -> rusqlite::Result<Vec<Option<QueueEntry>>> {
    let mut track_ids: Vec<String> = stored_ids
        .iter()
        .filter(|id| !id.starts_with(STORED_MIX_PREFIX) && !id.starts_with(RADIO_PREFIX))
        .cloned()
        .collect();
    track_ids.sort();
    track_ids.dedup();
    let mut tracks = std::collections::HashMap::new();
    for row in crate::playlists::track_rows_by_ids(conn, &track_ids)? {
        let value = serde_json::to_value(&row).unwrap_or(Value::Null);
        tracks.insert(row.id.to_string(), value);
    }
    let mut mixes = conn.prepare("SELECT 1 FROM mix_outputs WHERE id = ?1 AND user_id = ?2")?;
    let mut stations = conn.prepare("SELECT 1 FROM internet_radio_stations WHERE id = ?1")?;
    stored_ids
        .iter()
        .map(|id| {
            if let Some(output) = id.strip_prefix(STORED_MIX_PREFIX) {
                let found = mixes
                    .query_row(
                        params![
                            crate::music::id_to_value(&crate::music::coerce_entity_id(output)),
                            user_id
                        ],
                        |_| Ok(()),
                    )
                    .optional()?;
                Ok(found.map(|()| QueueEntry::Mix(output.to_owned())))
            } else if let Some(station) = id.strip_prefix(RADIO_PREFIX) {
                let found = stations.query_row([station], |_| Ok(())).optional()?;
                Ok(found.map(|()| QueueEntry::Radio(station.to_owned())))
            } else {
                Ok(tracks.get(id).cloned().map(QueueEntry::Track))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::initialize_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO users(id, username, role) VALUES ('u1', 'Alice', 'user'), ('u2', 'bob', 'user');
             INSERT INTO libraries(id, path, name) VALUES ('lib1', '/m', 'Music');
             INSERT INTO artists(id, name) VALUES ('ar1', 'The Band');
             INSERT INTO tracks(id, library_id, artist_id, title, file_path, duration)
               VALUES ('t1', 'lib1', 'ar1', 'One', '/m/1.flac', 100), ('t2', 'lib1', 'ar1', 'Two', '/m/2.flac', 200);
             INSERT INTO internet_radio_stations(id, name, stream_url) VALUES ('s1', 'Station', 'http://radio/1');",
        )
        .unwrap();
        conn
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn save<'a>(list: &'a [String], current: Option<usize>, device: &'a str) -> WebQueueSave<'a> {
        WebQueueSave {
            ids: list,
            current_idx: current,
            position_ms: 12_000,
            web_state: Some(r#"{"shuffled":true}"#),
            device_id: device,
            client: "BoogieBox web",
        }
    }

    #[test]
    fn migration_adds_columns_once() {
        let conn = db();
        // An upgraded database: the table as phase 3 created it, with a queue an app saved.
        conn.execute_batch(
            "DROP TABLE subsonic_play_queues;
             CREATE TABLE subsonic_play_queues (
               user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE, track_ids TEXT NOT NULL,
               current_idx INTEGER, position_ms INTEGER NOT NULL DEFAULT 0,
               changed_at TEXT NOT NULL DEFAULT (datetime('now')), changed_by TEXT);
             INSERT INTO subsonic_play_queues(user_id, track_ids, current_idx) VALUES ('u1', '[\"t1\"]', 0);",
        )
        .unwrap();
        ensure_play_queue_web_columns(&conn).unwrap();
        ensure_play_queue_web_columns(&conn).unwrap();
        let q = get_web_play_queue(&conn, "u1").unwrap().unwrap();
        assert_eq!((q.ids, q.revision, q.device_id), (ids(&["t1"]), 0, None));
        for column in ["device_id", "web_state", "revision"] {
            assert!(crate::column_exists(&conn, "subsonic_play_queues", column).unwrap());
        }
    }

    #[test]
    fn web_save_stores_subsonic_ids_and_bumps_the_revision() {
        let conn = db();
        let list = ids(&["t1", "boogiemix:m1", "radio:s1", "t1"]);
        assert_eq!(
            save_web_play_queue(&conn, "u1", save(&list, Some(3), "dev-a")).unwrap(),
            1
        );
        let q = get_web_play_queue(&conn, "u1").unwrap().unwrap();
        assert_eq!(q.ids, ids(&["t1", "mx-m1", "radio:s1", "t1"]));
        assert_eq!(
            (q.current_idx, q.position_ms, q.revision),
            (Some(3), 12_000, 1)
        );
        assert_eq!(q.device_id.as_deref(), Some("dev-a"));
        assert_eq!(q.changed_by.as_deref(), Some("BoogieBox web"));
        assert_eq!(q.web_state.as_deref(), Some(r#"{"shuffled":true}"#));
        // The Subsonic reader sees the same queue.
        let subsonic = crate::subsonic::get_play_queue(&conn, "u1")
            .unwrap()
            .unwrap();
        assert_eq!(subsonic.track_ids, q.ids);

        assert_eq!(
            save_web_play_queue(&conn, "u1", save(&list, None, "dev-b")).unwrap(),
            2
        );
        assert_eq!(
            save_web_play_queue(&conn, "u1", save(&[], None, "dev-b")).unwrap(),
            0
        );
        assert_eq!(get_web_play_queue(&conn, "u1").unwrap(), None);
    }

    #[test]
    fn subsonic_save_clears_web_fields_and_bumps_the_revision() {
        let conn = db();
        let list = ids(&["t1", "t2"]);
        save_web_play_queue(&conn, "u1", save(&list, Some(0), "dev-a")).unwrap();
        crate::subsonic::save_play_queue(&conn, "u1", &list, Some(1), 5_000, Some("Amperfy"))
            .unwrap();
        let q = get_web_play_queue(&conn, "u1").unwrap().unwrap();
        assert_eq!((q.revision, q.device_id, q.web_state), (2, None, None));
        assert_eq!(q.changed_by.as_deref(), Some("Amperfy"));
        // A first save by an app starts at revision 1.
        crate::subsonic::save_play_queue(&conn, "u2", &list, None, 0, None).unwrap();
        assert_eq!(
            get_web_play_queue(&conn, "u2").unwrap().unwrap().revision,
            1
        );
    }

    #[test]
    fn position_saves_only_against_the_current_revision() {
        let conn = db();
        let list = ids(&["t1", "t2"]);
        let revision = save_web_play_queue(&conn, "u1", save(&list, Some(0), "dev-a")).unwrap();
        assert!(save_play_queue_position(
            &conn,
            "u1",
            revision,
            1,
            33_000,
            "dev-b",
            "BoogieBox mobile"
        )
        .unwrap());
        let q = get_web_play_queue(&conn, "u1").unwrap().unwrap();
        assert_eq!(
            (q.current_idx, q.position_ms, q.revision),
            (Some(1), 33_000, revision)
        );
        assert_eq!(q.device_id.as_deref(), Some("dev-b"));
        // Stale revision, index past the end, no queue: nothing changes.
        assert!(!save_play_queue_position(&conn, "u1", revision + 1, 0, 1, "dev-a", "x").unwrap());
        assert!(!save_play_queue_position(&conn, "u1", revision, 2, 1, "dev-a", "x").unwrap());
        assert!(!save_play_queue_position(&conn, "u2", 1, 0, 1, "dev-a", "x").unwrap());
        assert_eq!(
            get_web_play_queue(&conn, "u1")
                .unwrap()
                .unwrap()
                .position_ms,
            33_000
        );
    }

    #[test]
    fn long_queues_keep_a_window_around_the_current_entry() {
        assert_eq!(kept_window(10, Some(5)), (0, 10));
        assert_eq!(kept_window(1500, Some(50)), (0, 1000));
        assert_eq!(kept_window(1500, Some(400)), (300, 1300));
        assert_eq!(kept_window(1500, Some(1499)), (500, 1500));
        assert_eq!(kept_window(1500, None), (0, 1000));

        let conn = db();
        let list: Vec<String> = (0..1500).map(|i| format!("t{i}")).collect();
        save_web_play_queue(&conn, "u1", save(&list, Some(400), "dev-a")).unwrap();
        let q = get_web_play_queue(&conn, "u1").unwrap().unwrap();
        assert_eq!(q.ids.len(), 1000);
        assert_eq!(q.ids[0], "t300");
        assert_eq!(q.current_idx, Some(100));
    }

    #[test]
    fn oversized_web_state_and_labels_are_trimmed() {
        let conn = db();
        let list = ids(&["t1"]);
        let big = format!("\"{}\"", "x".repeat(MAX_WEB_STATE_BYTES));
        let long_device = "d".repeat(200);
        let mut request = save(&list, Some(0), &long_device);
        request.web_state = Some(&big);
        save_web_play_queue(&conn, "u1", request).unwrap();
        let q = get_web_play_queue(&conn, "u1").unwrap().unwrap();
        assert_eq!(q.web_state, None);
        assert_eq!(q.device_id.unwrap().len(), MAX_LABEL_CHARS);
    }

    #[test]
    fn resolve_drops_missing_entries_and_other_users_mixes() {
        let conn = db();
        conn.execute_batch(
            "INSERT INTO playlists(id, user_id, name) VALUES ('p1', 'u1', 'A'), ('p2', 'u2', 'B');
             INSERT INTO mix_jobs(id, playlist_id, user_id, status)
               VALUES ('j1', 'p1', 'u1', 'completed'), ('j2', 'p2', 'u2', 'completed');
             INSERT INTO mix_outputs(id, job_id, playlist_id, user_id, file_path, file_name)
               VALUES ('m1', 'j1', 'p1', 'u1', '/x/m1.mp3', 'm1.mp3'),
                      ('m2', 'j2', 'p2', 'u2', '/x/m2.mp3', 'm2.mp3');",
        )
        .unwrap();
        let stored = ids(&[
            "t1",
            "gone",
            "mx-m1",
            "mx-m2",
            "radio:s1",
            "radio:nope",
            "t1",
        ]);
        let entries = resolve_entries(&conn, "u1", &stored).unwrap();
        assert!(matches!(&entries[0], Some(QueueEntry::Track(v)) if v["title"] == "One"));
        assert_eq!(entries[1], None);
        assert_eq!(entries[2], Some(QueueEntry::Mix("m1".into())));
        assert_eq!(entries[3], None);
        assert_eq!(entries[4], Some(QueueEntry::Radio("s1".into())));
        assert_eq!(entries[5], None);
        assert_eq!(entries[6], entries[0]);
    }

    #[test]
    fn ids_convert_between_web_and_stored_forms() {
        assert_eq!(to_stored_id("boogiemix:7"), "mx-7");
        assert_eq!(to_web_id("mx-7"), "boogiemix:7");
        assert_eq!(to_stored_id("radio:s"), "radio:s");
        assert_eq!(to_web_id("t1"), "t1");
    }
}
