//! Scrobble forwarding storage: each user's connected Libre.fm / ListenBrainz / own-server account
//! (encrypted secret) and the
//! delivery queue the server's forwarder drains. Times are Unix seconds supplied by the caller.
//! See wip/opensubsonic-api-implementation-plan.md §15.5 (2.5-3).

use rusqlite::{params, params_from_iter, types::Value, Connection, OptionalExtension};

use crate::music::{coerce_entity_id, id_to_value};

/// Most queued plays kept per user and service (the oldest are dropped beyond this).
pub const MAX_QUEUED_PER_ACCOUNT: i64 = 1000;
/// Queued plays older than this are dropped (services refuse very old timestamps anyway).
pub const QUEUE_MAX_AGE_SECS: i64 = 14 * 24 * 3600;
/// Queued plays are dropped after this many failed attempts.
pub const MAX_ATTEMPTS: i64 = 20;

/// A scrobbling service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScrobbleService {
    ListenBrainz,
    /// Libre.fm: the Last.fm scrobbling protocol at another address.
    LibreFm,
    /// The user's own ListenBrainz-compatible server (Maloja, Koito) at `api_base`.
    OwnServer,
}

impl ScrobbleService {
    pub const ALL: [ScrobbleService; 3] = [
        ScrobbleService::ListenBrainz,
        ScrobbleService::LibreFm,
        ScrobbleService::OwnServer,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ScrobbleService::ListenBrainz => "listenbrainz",
            ScrobbleService::LibreFm => "librefm",
            ScrobbleService::OwnServer => "server",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "listenbrainz" => Some(ScrobbleService::ListenBrainz),
            "librefm" => Some(ScrobbleService::LibreFm),
            "server" => Some(ScrobbleService::OwnServer),
            _ => None,
        }
    }
}

/// Creates the scrobble tables (part of migration `2026-10-19-subsonic-phase-2-5`).
pub fn ensure_scrobble_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS scrobble_accounts (
           user_id           TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
           service           TEXT NOT NULL CHECK(service IN ('lastfm','listenbrainz')),
           secret_enc        BLOB NOT NULL,
           secret_nonce      BLOB NOT NULL,
           account_name      TEXT,
           needs_reconnect   INTEGER NOT NULL DEFAULT 0,
           connected_at      TEXT NOT NULL DEFAULT (datetime('now')),
           last_scrobble_at  TEXT,
           PRIMARY KEY (user_id, service)
         ) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS scrobble_queue (
           id               INTEGER PRIMARY KEY AUTOINCREMENT,
           user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
           service          TEXT NOT NULL,
           artist           TEXT NOT NULL,
           title            TEXT NOT NULL,
           album            TEXT,
           duration_secs    INTEGER,
           played_at        INTEGER NOT NULL,
           attempts         INTEGER NOT NULL DEFAULT 0,
           next_attempt_at  INTEGER NOT NULL DEFAULT 0,
           created_at       INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_scrobble_queue_due ON scrobble_queue(next_attempt_at);
         CREATE INDEX IF NOT EXISTS idx_scrobble_queue_account ON scrobble_queue(user_id, service, id);",
    )
}

/// Migration `2026-11-22-scrobble-targets`: rebuilds `scrobble_accounts` without the two-service CHECK (the
/// app checks service names) and adds `api_base`, the own server's address. Rows are kept as they are.
pub fn ensure_scrobble_targets_schema(conn: &Connection) -> rusqlite::Result<()> {
    ensure_scrobble_schema(conn)?;
    let has_api_base: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('scrobble_accounts') WHERE name = 'api_base')",
        [],
        |row| row.get(0),
    )?;
    if has_api_base {
        return Ok(());
    }
    let has_users: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'users')",
        [],
        |row| row.get(0),
    )?;
    if !has_users {
        // Only partial databases (old-schema test fixtures): DROP TABLE would check the users foreign key.
        return conn.execute_batch("ALTER TABLE scrobble_accounts ADD COLUMN api_base TEXT");
    }
    // Copy out, drop, recreate, copy back: no ALTER TABLE ... RENAME, which re-checks the whole schema.
    conn.execute_batch(
        "CREATE TEMP TABLE scrobble_accounts_copy AS
           SELECT user_id, service, secret_enc, secret_nonce, account_name, needs_reconnect, connected_at,
                  last_scrobble_at
           FROM main.scrobble_accounts;
         DROP TABLE main.scrobble_accounts;
         CREATE TABLE main.scrobble_accounts (
           user_id           TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
           service           TEXT NOT NULL,
           secret_enc        BLOB NOT NULL,
           secret_nonce      BLOB NOT NULL,
           account_name      TEXT,
           needs_reconnect   INTEGER NOT NULL DEFAULT 0,
           connected_at      TEXT NOT NULL DEFAULT (datetime('now')),
           last_scrobble_at  TEXT,
           api_base          TEXT,
           PRIMARY KEY (user_id, service)
         ) WITHOUT ROWID;
         INSERT INTO main.scrobble_accounts(user_id, service, secret_enc, secret_nonce, account_name,
                                            needs_reconnect, connected_at, last_scrobble_at)
           SELECT user_id, service, secret_enc, secret_nonce, account_name, needs_reconnect, connected_at,
                  last_scrobble_at
           FROM temp.scrobble_accounts_copy;
         DROP TABLE temp.scrobble_accounts_copy;",
    )
}

/// Migration `2026-11-23-remove-lastfm` (scrobbling part): Last.fm accounts and their queued plays.
pub fn remove_lastfm_accounts(conn: &Connection) -> rusqlite::Result<()> {
    let has_users: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'users')",
        [],
        |row| row.get(0),
    )?;
    if !has_users {
        // Only partial databases (old-schema test fixtures): any change to these tables checks the users key.
        return Ok(());
    }
    conn.execute_batch(
        "DELETE FROM scrobble_queue WHERE service = 'lastfm';
         DELETE FROM scrobble_accounts WHERE service = 'lastfm';",
    )
}

// ── Accounts ───────────────────────────────────────────────────────────────────

/// A stored account with its encrypted secret (Libre.fm session key or ListenBrainz token).
#[derive(Debug, Clone, PartialEq)]
pub struct ScrobbleAccount {
    pub user_id: String,
    pub service: ScrobbleService,
    pub secret_enc: Vec<u8>,
    pub secret_nonce: Vec<u8>,
    pub account_name: Option<String>,
    pub needs_reconnect: bool,
    /// The own server's address (`None` for the other services).
    pub api_base: Option<String>,
}

/// What the Settings UI shows for one connected account (never the secret).
#[derive(Debug, Clone, PartialEq)]
pub struct ScrobbleAccountStatus {
    pub service: ScrobbleService,
    pub account_name: Option<String>,
    pub needs_reconnect: bool,
    pub connected_at: String,
    pub last_scrobble_at: Option<String>,
    pub pending: i64,
    /// The own server's address.
    pub api_base: Option<String>,
}

/// Stores (or replaces) a user's account and clears any reconnect flag.
pub fn upsert_account(
    conn: &Connection,
    user_id: &str,
    service: ScrobbleService,
    secret_enc: &[u8],
    secret_nonce: &[u8],
    account_name: Option<&str>,
) -> rusqlite::Result<()> {
    upsert_account_at(
        conn,
        user_id,
        service,
        secret_enc,
        secret_nonce,
        account_name,
        None,
    )
}

/// [`upsert_account`] with the server address an own-server account sends to.
pub fn upsert_account_at(
    conn: &Connection,
    user_id: &str,
    service: ScrobbleService,
    secret_enc: &[u8],
    secret_nonce: &[u8],
    account_name: Option<&str>,
    api_base: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO scrobble_accounts(user_id, service, secret_enc, secret_nonce, account_name, api_base)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(user_id, service) DO UPDATE SET
           secret_enc = excluded.secret_enc, secret_nonce = excluded.secret_nonce,
           account_name = excluded.account_name, api_base = excluded.api_base, needs_reconnect = 0,
           connected_at = datetime('now')",
        params![user_id, service.as_str(), secret_enc, secret_nonce, account_name, api_base],
    )?;
    Ok(())
}

/// Disconnects an account and drops its queued plays. True when an account existed.
pub fn delete_account(
    conn: &Connection,
    user_id: &str,
    service: ScrobbleService,
) -> rusqlite::Result<bool> {
    conn.execute(
        "DELETE FROM scrobble_queue WHERE user_id = ?1 AND service = ?2",
        params![user_id, service.as_str()],
    )?;
    let n = conn.execute(
        "DELETE FROM scrobble_accounts WHERE user_id = ?1 AND service = ?2",
        params![user_id, service.as_str()],
    )?;
    Ok(n > 0)
}

/// Drops every stored account and queued play (a new encryption key makes the secrets unreadable).
pub fn clear_all_accounts(conn: &Connection) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM scrobble_queue", [])?;
    conn.execute("DELETE FROM scrobble_accounts", [])
}

/// One account with its encrypted secret.
pub fn get_account(
    conn: &Connection,
    user_id: &str,
    service: ScrobbleService,
) -> rusqlite::Result<Option<ScrobbleAccount>> {
    conn.query_row(
        "SELECT secret_enc, secret_nonce, account_name, needs_reconnect, api_base
         FROM scrobble_accounts WHERE user_id = ?1 AND service = ?2",
        params![user_id, service.as_str()],
        |row| {
            Ok(ScrobbleAccount {
                user_id: user_id.to_owned(),
                service,
                secret_enc: row.get(0)?,
                secret_nonce: row.get(1)?,
                account_name: row.get(2)?,
                needs_reconnect: row.get::<_, i64>(3)? != 0,
                api_base: row.get(4)?,
            })
        },
    )
    .optional()
}

/// The ListenBrainz account server-wide lookups sign in with: an admin's before anyone else's, then the one
/// connected first. Accounts that have to reconnect are left out.
pub fn server_listenbrainz_account(conn: &Connection) -> rusqlite::Result<Option<ScrobbleAccount>> {
    let user: Option<String> = conn
        .query_row(
            "SELECT a.user_id FROM scrobble_accounts a
             LEFT JOIN users u ON u.id = a.user_id
             WHERE a.service = ?1 AND a.needs_reconnect = 0
             ORDER BY u.role IS 'admin' DESC, a.connected_at, a.user_id
             LIMIT 1",
            [ScrobbleService::ListenBrainz.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    match user {
        Some(user) => get_account(conn, &user, ScrobbleService::ListenBrainz),
        None => Ok(None),
    }
}

/// The user's accounts for the Settings UI, in service order.
pub fn list_accounts(
    conn: &Connection,
    user_id: &str,
) -> rusqlite::Result<Vec<ScrobbleAccountStatus>> {
    let mut stmt = conn.prepare(
        "SELECT a.service, a.account_name, a.needs_reconnect, a.connected_at, a.last_scrobble_at,
                (SELECT COUNT(*) FROM scrobble_queue q WHERE q.user_id = a.user_id AND q.service = a.service),
                a.api_base
         FROM scrobble_accounts a WHERE a.user_id = ?1 ORDER BY a.service",
    )?;
    let rows = stmt.query_map([user_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            ScrobbleAccountStatus {
                service: ScrobbleService::ListenBrainz,
                account_name: row.get(1)?,
                needs_reconnect: row.get::<_, i64>(2)? != 0,
                connected_at: row.get(3)?,
                last_scrobble_at: row.get(4)?,
                pending: row.get(5)?,
                api_base: row.get(6)?,
            },
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (service, mut status) = row?;
        if let Some(service) = ScrobbleService::parse(&service) {
            status.service = service;
            out.push(status);
        }
    }
    Ok(out)
}

/// Services a user can currently scrobble to (connected and not waiting for a reconnect).
pub fn active_services(conn: &Connection, user_id: &str) -> rusqlite::Result<Vec<ScrobbleService>> {
    let mut stmt = conn.prepare(
        "SELECT service FROM scrobble_accounts WHERE user_id = ?1 AND needs_reconnect = 0 ORDER BY service",
    )?;
    let rows = stmt.query_map([user_id], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        if let Some(s) = ScrobbleService::parse(&row?) {
            out.push(s);
        }
    }
    Ok(out)
}

/// Flags an account whose credentials the service rejected.
pub fn mark_needs_reconnect(
    conn: &Connection,
    user_id: &str,
    service: ScrobbleService,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE scrobble_accounts SET needs_reconnect = 1 WHERE user_id = ?1 AND service = ?2",
        params![user_id, service.as_str()],
    )?;
    Ok(())
}

/// Records a successful delivery time.
pub fn mark_delivered(
    conn: &Connection,
    user_id: &str,
    service: ScrobbleService,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE scrobble_accounts SET last_scrobble_at = datetime('now') WHERE user_id = ?1 AND service = ?2",
        params![user_id, service.as_str()],
    )?;
    Ok(())
}

// ── Queue ──────────────────────────────────────────────────────────────────────

/// What a scrobble says about a play.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScrobbleTrack {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration_secs: Option<i64>,
    /// MusicBrainz ids of the credited main and featured artists, in credit order (ListenBrainz only).
    pub artist_mbids: Vec<String>,
    /// MusicBrainz recording id, only when the file's tags carry it (ListenBrainz only).
    pub recording_mbid: Option<String>,
}

fn join_mbids(mbids: &[String]) -> String {
    mbids.join(",")
}

fn split_mbids(raw: Option<String>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
        .collect()
}

/// MusicBrainz ids of a track's main and featured artists, main first, in credit order.
fn credited_artist_mbids(conn: &Connection, track: &Value) -> rusqlite::Result<Vec<String>> {
    if !crate::table_exists(conn, "track_artists") {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT ar.musicbrainz_artist_id FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id
         WHERE ta.track_id = ?1 AND ta.role IN ('main', 'featured')
           AND ar.musicbrainz_artist_id IS NOT NULL AND ar.musicbrainz_artist_id <> ''
         ORDER BY ta.role = 'featured', ta.position",
    )?;
    let mut out: Vec<String> = Vec::new();
    for mbid in stmt.query_map([track], |row| row.get::<_, String>(0))? {
        let mbid = mbid?.trim().to_ascii_lowercase();
        if !out.contains(&mbid) {
            out.push(mbid);
        }
    }
    Ok(out)
}

/// Migration `2026-12-06-scrobble-mbids`: queued plays keep their MusicBrainz ids.
pub(crate) fn ensure_scrobble_mbids_schema(conn: &Connection) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "scrobble_queue") {
        return Ok(());
    }
    if !crate::column_exists(conn, "scrobble_queue", "artist_mbids")? {
        conn.execute_batch(
            "ALTER TABLE scrobble_queue ADD COLUMN artist_mbids TEXT NOT NULL DEFAULT '';",
        )?;
    }
    if !crate::column_exists(conn, "scrobble_queue", "recording_mbid")? {
        conn.execute_batch("ALTER TABLE scrobble_queue ADD COLUMN recording_mbid TEXT;")?;
    }
    Ok(())
}

/// One queued play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedScrobble {
    pub id: i64,
    pub user_id: String,
    pub service: ScrobbleService,
    pub track: ScrobbleTrack,
    pub played_at: i64,
    pub attempts: i64,
}

/// Artist, title, album and duration of a library track (`None` without a title or artist).
pub fn track_meta(conn: &Connection, track_id: &str) -> rusqlite::Result<Option<ScrobbleTrack>> {
    let id = id_to_value(&coerce_entity_id(track_id));
    let row = conn
        .query_row(
            &format!(
                "SELECT COALESCE(NULLIF(t.artist_credit, ''), ar.name), t.title, al.title, t.duration, {}
                 FROM tracks t
                 LEFT JOIN artists ar ON ar.id = t.artist_id
                 LEFT JOIN albums al ON al.id = t.album_id
                 WHERE t.id = ?1",
                if crate::column_exists(conn, "tracks", "musicbrainz_recording_source")? {
                    "CASE WHEN t.musicbrainz_recording_source = 'tag' THEN t.musicbrainz_recording_id END"
                } else {
                    "NULL"
                }
            ),
            [&id],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<f64>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((artist, title, album, duration, recording)) = row else {
        return Ok(None);
    };
    let clean = |s: Option<String>| s.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let (Some(artist), Some(title)) = (clean(artist), clean(title)) else {
        return Ok(None);
    };
    Ok(Some(ScrobbleTrack {
        artist,
        title,
        album: clean(album),
        duration_secs: duration
            .filter(|d| d.is_finite() && *d > 0.0)
            .map(|d| d.round() as i64),
        artist_mbids: credited_artist_mbids(conn, &id)?,
        recording_mbid: clean(recording).map(|r| r.to_ascii_lowercase()),
    }))
}

/// Queues a play for delivery and trims the account's queue to [`MAX_QUEUED_PER_ACCOUNT`].
pub fn enqueue(
    conn: &Connection,
    user_id: &str,
    service: ScrobbleService,
    track: &ScrobbleTrack,
    played_at: i64,
    now: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO scrobble_queue(user_id, service, artist, title, album, duration_secs, played_at,
                                    next_attempt_at, created_at, artist_mbids, recording_mbid)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8, ?9, ?10)",
        params![
            user_id,
            service.as_str(),
            track.artist,
            track.title,
            track.album,
            track.duration_secs,
            played_at,
            now,
            join_mbids(&track.artist_mbids),
            track.recording_mbid
        ],
    )?;
    conn.execute(
        "DELETE FROM scrobble_queue WHERE user_id = ?1 AND service = ?2 AND id NOT IN
           (SELECT id FROM scrobble_queue WHERE user_id = ?1 AND service = ?2 ORDER BY id DESC LIMIT ?3)",
        params![user_id, service.as_str(), MAX_QUEUED_PER_ACCOUNT],
    )?;
    Ok(())
}

/// Plays due for delivery, grouped by account (user, service) and oldest first within each.
pub fn due(conn: &Connection, now: i64, limit: i64) -> rusqlite::Result<Vec<QueuedScrobble>> {
    let mut stmt = conn.prepare(
        "SELECT q.id, q.user_id, q.service, q.artist, q.title, q.album, q.duration_secs, q.played_at, q.attempts,
                q.artist_mbids, q.recording_mbid
         FROM scrobble_queue q
         JOIN scrobble_accounts a ON a.user_id = q.user_id AND a.service = q.service AND a.needs_reconnect = 0
         WHERE q.next_attempt_at <= ?1
         ORDER BY q.user_id, q.service, q.played_at, q.id
         LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![now, limit], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            ScrobbleTrack {
                artist: row.get(3)?,
                title: row.get(4)?,
                album: row.get(5)?,
                duration_secs: row.get(6)?,
                artist_mbids: split_mbids(row.get(9)?),
                recording_mbid: row.get(10)?,
            },
            row.get::<_, i64>(7)?,
            row.get::<_, i64>(8)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, user_id, service, track, played_at, attempts) = row?;
        if let Some(service) = ScrobbleService::parse(&service) {
            out.push(QueuedScrobble {
                id,
                user_id,
                service,
                track,
                played_at,
                attempts,
            });
        }
    }
    Ok(out)
}

fn id_list(ids: &[i64]) -> (String, Vec<Value>) {
    (
        vec!["?"; ids.len()].join(","),
        ids.iter().map(|id| Value::Integer(*id)).collect(),
    )
}

/// Removes delivered (or permanently refused) plays.
pub fn remove(conn: &Connection, ids: &[i64]) -> rusqlite::Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let (ph, values) = id_list(ids);
    conn.execute(
        &format!("DELETE FROM scrobble_queue WHERE id IN ({ph})"),
        params_from_iter(values),
    )
}

/// Schedules another attempt for plays that failed temporarily.
pub fn defer(conn: &Connection, ids: &[i64], next_attempt_at: i64) -> rusqlite::Result<usize> {
    if ids.is_empty() {
        return Ok(0);
    }
    let (ph, mut values) = id_list(ids);
    values.insert(0, Value::Integer(next_attempt_at));
    conn.execute(
        &format!(
            "UPDATE scrobble_queue SET attempts = attempts + 1, next_attempt_at = ? WHERE id IN ({ph})"
        ),
        params_from_iter(values),
    )
}

/// Drops plays that are too old or failed too often.
pub fn prune(conn: &Connection, now: i64) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM scrobble_queue WHERE created_at < ?1 OR attempts >= ?2",
        params![now - QUEUE_MAX_AGE_SECS, MAX_ATTEMPTS],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::initialize_schema(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO users(id, username, role) VALUES ('u1', 'alice', 'user'), ('u2', 'bob', 'user');
             INSERT INTO libraries(id, path, name) VALUES ('lib1', '/m', 'Music');
             INSERT INTO artists(id, name) VALUES ('ar1', 'The Band');
             INSERT INTO albums(id, title, artist_id) VALUES ('al1', 'First', 'ar1');
             INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, duration) VALUES
               ('t1', 'lib1', 'ar1', 'al1', 'Opening', '/m/1.flac', 200.4),
               ('t2', 'lib1', NULL, 'al1', 'No Artist', '/m/2.flac', 10);",
        )
        .unwrap();
        conn
    }

    fn track() -> ScrobbleTrack {
        ScrobbleTrack {
            artist: "The Band".into(),
            title: "Opening".into(),
            album: Some("First".into()),
            duration_secs: Some(200),
            ..Default::default()
        }
    }

    #[test]
    fn service_names_round_trip() {
        for s in ScrobbleService::ALL {
            assert_eq!(ScrobbleService::parse(s.as_str()), Some(s));
        }
        assert_eq!(ScrobbleService::parse("spotify"), None);
    }

    #[test]
    fn targets_migration_keeps_rows_and_takes_the_new_services() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE users(id TEXT PRIMARY KEY); INSERT INTO users(id) VALUES ('u1');",
        )
        .unwrap();
        ensure_scrobble_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO scrobble_accounts(user_id, service, secret_enc, secret_nonce, account_name, needs_reconnect)
             VALUES ('u1', 'lastfm', x'01', x'02', 'al', 1)",
            [],
        )
        .unwrap();
        assert!(
            upsert_account(&conn, "u1", ScrobbleService::LibreFm, b"x", b"y", None).is_err(),
            "the old CHECK refuses new services"
        );
        ensure_scrobble_targets_schema(&conn).unwrap();
        ensure_scrobble_targets_schema(&conn).unwrap();
        let kept: (String, i64, Vec<u8>, Option<String>) = conn
            .query_row(
                "SELECT account_name, needs_reconnect, secret_enc, api_base FROM scrobble_accounts
                 WHERE user_id = 'u1' AND service = 'lastfm'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(kept, ("al".to_owned(), 1, vec![1], None));
        upsert_account_at(
            &conn,
            "u1",
            ScrobbleService::OwnServer,
            b"tok",
            b"n",
            None,
            Some("http://maloja.lan:42010/apis/listenbrainz"),
        )
        .unwrap();
        upsert_account(
            &conn,
            "u1",
            ScrobbleService::LibreFm,
            b"sk",
            b"n",
            Some("lf"),
        )
        .unwrap();
        let own = get_account(&conn, "u1", ScrobbleService::OwnServer)
            .unwrap()
            .unwrap();
        assert_eq!(
            own.api_base.as_deref(),
            Some("http://maloja.lan:42010/apis/listenbrainz")
        );
        let list = list_accounts(&conn, "u1").unwrap();
        assert_eq!(list.len(), 2, "a row for an unknown service is skipped");
        assert!(list
            .iter()
            .any(|a| a.service == ScrobbleService::OwnServer && a.api_base.is_some()));
    }

    #[test]
    fn lastfm_removal_drops_only_lastfm_accounts_and_plays() {
        let conn = db();
        conn.execute_batch(
            "INSERT INTO scrobble_accounts(user_id, service, secret_enc, secret_nonce)
               VALUES ('u1', 'lastfm', x'01', x'02');
             INSERT INTO scrobble_queue(user_id, service, artist, title, played_at, created_at)
               VALUES ('u1', 'lastfm', 'a', 't', 1, 1);",
        )
        .unwrap();
        upsert_account(&conn, "u1", ScrobbleService::LibreFm, b"c", b"n", None).unwrap();
        enqueue(&conn, "u1", ScrobbleService::LibreFm, &track(), 5, 5).unwrap();
        remove_lastfm_accounts(&conn).unwrap();
        let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(
            count("SELECT COUNT(*) FROM scrobble_accounts WHERE service = 'lastfm'"),
            0
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM scrobble_queue WHERE service = 'lastfm'"),
            0
        );
        assert_eq!(count("SELECT COUNT(*) FROM scrobble_accounts"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM scrobble_queue"), 1);
    }

    #[test]
    fn accounts_upsert_list_reconnect_and_delete() {
        let conn = db();
        assert!(get_account(&conn, "u1", ScrobbleService::LibreFm)
            .unwrap()
            .is_none());
        upsert_account(
            &conn,
            "u1",
            ScrobbleService::LibreFm,
            b"ct",
            b"nonce",
            Some("al"),
        )
        .unwrap();
        upsert_account(
            &conn,
            "u1",
            ScrobbleService::ListenBrainz,
            b"ct2",
            b"n2",
            None,
        )
        .unwrap();
        let acct = get_account(&conn, "u1", ScrobbleService::LibreFm)
            .unwrap()
            .unwrap();
        assert_eq!(acct.secret_enc, b"ct");
        assert_eq!(acct.account_name.as_deref(), Some("al"));
        assert!(!acct.needs_reconnect);
        assert_eq!(
            active_services(&conn, "u1").unwrap(),
            [ScrobbleService::LibreFm, ScrobbleService::ListenBrainz]
        );

        mark_needs_reconnect(&conn, "u1", ScrobbleService::LibreFm).unwrap();
        assert_eq!(
            active_services(&conn, "u1").unwrap(),
            [ScrobbleService::ListenBrainz]
        );
        enqueue(
            &conn,
            "u1",
            ScrobbleService::ListenBrainz,
            &track(),
            100,
            100,
        )
        .unwrap();
        mark_delivered(&conn, "u1", ScrobbleService::ListenBrainz).unwrap();
        let list = list_accounts(&conn, "u1").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].service, ScrobbleService::LibreFm);
        assert!(list[0].needs_reconnect);
        assert_eq!(list[1].pending, 1);
        assert!(list[1].last_scrobble_at.is_some());

        // Reconnecting clears the flag.
        upsert_account(
            &conn,
            "u1",
            ScrobbleService::LibreFm,
            b"ct3",
            b"n3",
            Some("al"),
        )
        .unwrap();
        assert!(
            !get_account(&conn, "u1", ScrobbleService::LibreFm)
                .unwrap()
                .unwrap()
                .needs_reconnect
        );

        assert!(delete_account(&conn, "u1", ScrobbleService::ListenBrainz).unwrap());
        assert!(!delete_account(&conn, "u1", ScrobbleService::ListenBrainz).unwrap());
        assert_eq!(list_accounts(&conn, "u1").unwrap()[0].pending, 0);
        assert_eq!(clear_all_accounts(&conn).unwrap(), 1);
        assert!(list_accounts(&conn, "u1").unwrap().is_empty());
    }

    #[test]
    fn track_meta_needs_artist_and_title() {
        let conn = db();
        let meta = track_meta(&conn, "t1").unwrap().unwrap();
        assert_eq!(meta, track());
        assert!(track_meta(&conn, "t2").unwrap().is_none());
        assert!(track_meta(&conn, "missing").unwrap().is_none());
    }

    #[test]
    fn track_meta_lists_credited_artist_ids_and_a_tagged_recording_and_the_queue_keeps_them() {
        let conn = db();
        conn.execute_batch(
            "INSERT INTO artists(id, name, musicbrainz_artist_id) VALUES ('ar2', 'Guest', 'MB-GUEST'),
                    ('ar3', 'No Id', NULL);
             UPDATE artists SET musicbrainz_artist_id = 'mb-band' WHERE id = 'ar1';
             DELETE FROM track_artists WHERE track_id = 't1';
             INSERT INTO track_artists(track_id, artist_id, role, sub_role, position, credited_name, source) VALUES
               ('t1', 'ar2', 'featured', '', 0, 'Guest', 'split'),
               ('t1', 'ar1', 'main', '', 0, 'The Band', 'split'),
               ('t1', 'ar3', 'main', '', 1, 'No Id', 'split');
             UPDATE tracks SET musicbrainz_recording_id = 'REC-1', musicbrainz_recording_source = 'tag'
             WHERE id = 't1';",
        )
        .unwrap();
        let meta = track_meta(&conn, "t1").unwrap().unwrap();
        assert_eq!(meta.artist_mbids, vec!["mb-band", "mb-guest"]);
        assert_eq!(meta.recording_mbid.as_deref(), Some("rec-1"));
        upsert_account(&conn, "u1", ScrobbleService::ListenBrainz, b"c", b"n", None).unwrap();
        enqueue(&conn, "u1", ScrobbleService::ListenBrainz, &meta, 10, 10).unwrap();
        assert_eq!(due(&conn, 10, 5).unwrap()[0].track, meta);
        // A search-found recording id is not sent.
        conn.execute(
            "UPDATE tracks SET musicbrainz_recording_source = 'search' WHERE id = 't1'",
            [],
        )
        .unwrap();
        assert!(track_meta(&conn, "t1")
            .unwrap()
            .unwrap()
            .recording_mbid
            .is_none());
    }

    #[test]
    fn queue_due_defer_remove_prune_and_cap() {
        let conn = db();
        upsert_account(&conn, "u1", ScrobbleService::LibreFm, b"c", b"n", None).unwrap();
        enqueue(&conn, "u1", ScrobbleService::LibreFm, &track(), 300, 1000).unwrap();
        enqueue(&conn, "u1", ScrobbleService::LibreFm, &track(), 200, 1000).unwrap();
        // No account → never due.
        enqueue(&conn, "u2", ScrobbleService::LibreFm, &track(), 100, 1000).unwrap();
        let due_now = due(&conn, 1000, 50).unwrap();
        assert_eq!(due_now.len(), 2);
        assert_eq!(due_now[0].played_at, 200, "oldest play first");
        assert!(due(&conn, 999, 50).unwrap().is_empty());

        defer(&conn, &[due_now[0].id], 2000).unwrap();
        let later = due(&conn, 1500, 50).unwrap();
        assert_eq!(later.len(), 1);
        assert_eq!(due(&conn, 2000, 50).unwrap()[0].attempts, 1);
        assert_eq!(remove(&conn, &[due_now[1].id]).unwrap(), 1);
        assert_eq!(remove(&conn, &[]).unwrap(), 0);
        assert_eq!(defer(&conn, &[], 1).unwrap(), 0);

        // Too old and too many attempts are pruned.
        conn.execute(
            "UPDATE scrobble_queue SET attempts = ?1 WHERE id = ?2",
            params![MAX_ATTEMPTS, due_now[0].id],
        )
        .unwrap();
        assert_eq!(prune(&conn, 1000).unwrap(), 1);
        assert_eq!(prune(&conn, 1000 + QUEUE_MAX_AGE_SECS + 1).unwrap(), 1);

        for i in 0..(MAX_QUEUED_PER_ACCOUNT + 3) {
            enqueue(&conn, "u1", ScrobbleService::LibreFm, &track(), i, 5000).unwrap();
        }
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM scrobble_queue WHERE user_id = 'u1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, MAX_QUEUED_PER_ACCOUNT);
        let oldest: i64 = conn
            .query_row(
                "SELECT MIN(played_at) FROM scrobble_queue WHERE user_id = 'u1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(oldest, 3);
    }
}
