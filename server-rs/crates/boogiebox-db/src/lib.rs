//! SQLite initialization, migration, and shared database helpers for BoogieBox.

pub mod activity;
pub mod album_details;
pub mod artwork;
pub mod backup;
pub mod credits;
pub mod editions;
pub mod favourites;
pub mod folder_scan;
pub mod jobs;
pub mod loudness;
pub mod maintenance;
pub mod music;
pub mod play_queue;
pub mod playback;
pub mod playlist_import;
pub mod playlists;
pub mod popularity;
pub mod radio;
pub mod radio_stations;
pub mod recap;
pub mod remote;
pub mod saved_eq;
pub mod scrobble;
pub mod smart_playlists;
pub mod smart_steer;
pub mod smart_suggest;
pub mod sound_profiles;
pub mod subsonic;

use rusqlite::{params, Connection, OptionalExtension};
use std::{
    collections::HashMap,
    fs, io,
    io::Write as _,
    path::{Path, PathBuf},
};
use thiserror::Error;
use uuid::Uuid;

/// File name of the database inside its folder.
pub const DB_FILE_NAME: &str = "boogiebox.db";
const DEFAULT_BUSY_TIMEOUT_MS: u32 = 15_000;
const LOCAL_MMAP_SIZE: i64 = 268_435_456;
const CACHE_SIZE_KIB: i64 = -32_000;
const WAL_AUTO_CHECKPOINT_PAGES: u32 = 4_000;

/// Public Journal Mode data shape used by BoogieBox.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JournalMode {
    Wal,
    Delete,
}

impl JournalMode {
    fn as_sql(self) -> &'static str {
        match self {
            Self::Wal => "WAL",
            Self::Delete => "DELETE",
        }
    }
}

/// Public Init DB Error data shape used by BoogieBox.
#[derive(Debug, Error)]
pub enum InitDbError {
    #[error("dbFolder is required")]
    EmptyDbFolder,
    #[error("failed to create database directory {path}: {source}")]
    CreateDir { path: PathBuf, source: io::Error },
    #[error("failed to open database {path}: {source}")]
    Open {
        path: PathBuf,
        source: rusqlite::Error,
    },
    #[error("failed to configure database {path}: {source}")]
    Configure {
        path: PathBuf,
        source: rusqlite::Error,
    },
    #[error("failed to initialize schema in {path}: {source}")]
    Schema {
        path: PathBuf,
        source: rusqlite::Error,
    },
}

/// Public Initialized Database data shape used by BoogieBox.
#[derive(Debug)]
pub struct InitializedDatabase {
    /// Open rusqlite connection after schema initialization has completed.
    pub connection: Connection,
    /// Resolved path to the `boogiebox.db` file used for this connection.
    pub db_path: PathBuf,
    /// Journal mode selected for the database path, with DELETE used for network paths.
    pub journal_mode: JournalMode,
}

/// Resolves a configured database folder or direct DB path to `boogiebox.db`.
pub fn get_db_path(db_folder: &Path) -> Result<PathBuf, InitDbError> {
    let trimmed = db_folder.to_string_lossy().trim().to_string();
    if trimmed.is_empty() {
        return Err(InitDbError::EmptyDbFolder);
    }
    let path = PathBuf::from(trimmed);
    if path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(DB_FILE_NAME))
    {
        return Ok(path);
    }
    Ok(path.join(DB_FILE_NAME))
}

/// Returns whether the configured database location currently contains a DB file.
pub fn database_exists(db_folder: &Path) -> bool {
    get_db_path(db_folder).is_ok_and(|path| path.is_file())
}

/// Detects UNC or slash-prefixed network database paths that should avoid WAL mode.
pub fn is_network_db_path(db_path: &Path) -> bool {
    let path = db_path.to_string_lossy();
    path.starts_with(r"\\") || path.starts_with("//")
}

/// Selects the safest SQLite journal mode for local or network-backed databases.
pub fn get_preferred_journal_mode(db_path: &Path) -> JournalMode {
    if is_network_db_path(db_path) {
        JournalMode::Delete
    } else {
        JournalMode::Wal
    }
}

/// Opens, configures, migrates, and returns a ready-to-use BoogieBox database.
pub fn init_db(db_folder: &Path) -> Result<InitializedDatabase, InitDbError> {
    let db_path = get_db_path(db_folder)?;
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent).map_err(|source| InitDbError::CreateDir {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let existed = db_path.metadata().is_ok_and(|meta| meta.len() > 0);
    let connection = Connection::open(&db_path).map_err(|source| InitDbError::Open {
        path: db_path.clone(),
        source,
    })?;
    let journal_mode = configure_database_connection(&connection, &db_path).map_err(|source| {
        InitDbError::Configure {
            path: db_path.clone(),
            source,
        }
    })?;
    if existed {
        snapshot_before_migrations(&connection, &db_path);
    }
    initialize_schema(&connection).map_err(|source| InitDbError::Schema {
        path: db_path.clone(),
        source,
    })?;

    Ok(InitializedDatabase {
        connection,
        db_path,
        journal_mode,
    })
}

/// Documents the Configure Database Connection public API surface.
pub fn configure_database_connection(
    connection: &Connection,
    db_path: &Path,
) -> Result<JournalMode, rusqlite::Error> {
    let journal_mode = get_preferred_journal_mode(db_path);
    connection.pragma_update(None, "busy_timeout", DEFAULT_BUSY_TIMEOUT_MS)?;
    connection.pragma_update(None, "foreign_keys", "ON")?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "journal_mode", journal_mode.as_sql())?;
    connection.pragma_update(None, "cache_size", CACHE_SIZE_KIB)?;
    if !is_network_db_path(db_path) {
        connection.pragma_update(None, "mmap_size", LOCAL_MMAP_SIZE)?;
    }
    if journal_mode == JournalMode::Wal {
        connection.pragma_update(None, "wal_autocheckpoint", WAL_AUTO_CHECKPOINT_PAGES)?;
    }
    Ok(journal_mode)
}

/// Documents the Initialize Schema public API surface.
pub fn initialize_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS schema_migrations (
          id TEXT PRIMARY KEY,
          applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS settings (
          key TEXT PRIMARY KEY,
          value TEXT NOT NULL,
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS user_settings (
          user_id TEXT NOT NULL,
          key TEXT NOT NULL,
          value TEXT NOT NULL,
          updated_at TEXT NOT NULL DEFAULT (datetime('now')),
          PRIMARY KEY (user_id, key)
        );

        CREATE TABLE IF NOT EXISTS users (
          id TEXT PRIMARY KEY,
          username TEXT NOT NULL UNIQUE COLLATE NOCASE,
          pin_hash TEXT,
          role TEXT NOT NULL DEFAULT 'user' CHECK(role IN ('admin','user')),
          can_scan INTEGER NOT NULL DEFAULT 0,
          can_edit_metadata INTEGER NOT NULL DEFAULT 0,
          created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_users_role ON users(role);

        CREATE TABLE IF NOT EXISTS sessions (
          token TEXT PRIMARY KEY,
          user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          expires_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS libraries (
          id TEXT PRIMARY KEY,
          path TEXT NOT NULL UNIQUE,
          name TEXT NOT NULL,
          library_type TEXT NOT NULL DEFAULT 'music' CHECK(library_type = 'music'),
          scanner_profile TEXT NOT NULL DEFAULT 'default',
          metadata_mode TEXT NOT NULL DEFAULT 'path_only',
          added_at TEXT NOT NULL DEFAULT (datetime('now')),
          last_scan TEXT,
          missing_kept INTEGER NOT NULL DEFAULT 0,
          missing_kept_reason TEXT,
          watch_enabled INTEGER NOT NULL DEFAULT 1
        );

        CREATE TABLE IF NOT EXISTS library_folders (
          id TEXT PRIMARY KEY,
          library_id TEXT NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
          path TEXT NOT NULL,
          position INTEGER NOT NULL DEFAULT 0,
          added_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_library_folders_library_id
          ON library_folders(library_id, position, id);
        CREATE UNIQUE INDEX IF NOT EXISTS idx_library_folders_path_unique
          ON library_folders(LOWER(TRIM(path)));

        CREATE TABLE IF NOT EXISTS artists (
          id TEXT PRIMARY KEY,
          name TEXT NOT NULL,
          description TEXT,
          metadata_locked INTEGER NOT NULL DEFAULT 0,
          track_count INTEGER NOT NULL DEFAULT 0,
          album_count INTEGER NOT NULL DEFAULT 0,
          play_count INTEGER NOT NULL DEFAULT 0,
          lastfm_mbid TEXT,
          lastfm_canonical_name TEXT,
          lastfm_identity_checked_at TEXT,
          deezer_artist_id TEXT,
          deezer_identity_checked_at TEXT,
          spotify_artist_id TEXT,
          spotify_identity_checked_at TEXT,
          discogs_artist_id TEXT,
          discogs_identity_checked_at TEXT
        );
        -- External-identity indexes are created by the tracked migration after
        -- upgrade databases have received these columns. Do not create them
        -- in this bootstrap batch: CREATE TABLE IF NOT EXISTS does not add
        -- columns to an existing artists table.

        CREATE TABLE IF NOT EXISTS albums (
          id TEXT PRIMARY KEY,
          title TEXT NOT NULL,
          year INTEGER,
          genre TEXT,
          description TEXT,
          release_type TEXT NOT NULL DEFAULT 'album',
          metadata_locked INTEGER NOT NULL DEFAULT 0,
          album_artist TEXT NOT NULL DEFAULT '',
          artist_id TEXT REFERENCES artists(id) ON DELETE SET NULL,
          track_count INTEGER NOT NULL DEFAULT 0,
          total_duration_sec REAL NOT NULL DEFAULT 0,
          added_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_albums_added_at ON albums(added_at DESC);
        CREATE INDEX IF NOT EXISTS idx_albums_artist_id ON albums(artist_id);

        CREATE TABLE IF NOT EXISTS tracks (
          id TEXT PRIMARY KEY,
          library_id TEXT NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
          artist_id TEXT REFERENCES artists(id) ON DELETE SET NULL,
          album_id TEXT REFERENCES albums(id) ON DELETE SET NULL,
          title TEXT NOT NULL,
          file_name TEXT NOT NULL DEFAULT '',
          album_artist TEXT NOT NULL DEFAULT '',
          genre TEXT NOT NULL DEFAULT '',
          composer TEXT NOT NULL DEFAULT '',
          duration REAL NOT NULL DEFAULT 0,
          format TEXT,
          bitrate INTEGER,
          sample_rate INTEGER,
          channels INTEGER,
          file_path TEXT NOT NULL UNIQUE,
          file_size INTEGER NOT NULL DEFAULT 0,
          track_number INTEGER,
          disc_number INTEGER,
          year INTEGER,
          comment TEXT,
          bpm INTEGER,
          bpm_detected REAL,
          bpm_source TEXT,
          bpm_confidence REAL,
          bpm_analyzed_at TEXT,
          scanned_at TEXT NOT NULL DEFAULT (datetime('now')),
          added_at TEXT,
          last_played_at TEXT,
          play_count INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_tracks_library ON tracks(library_id);
        CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(artist_id);
        CREATE INDEX IF NOT EXISTS idx_tracks_album ON tracks(album_id);
        CREATE INDEX IF NOT EXISTS idx_tracks_title ON tracks(title);
        CREATE INDEX IF NOT EXISTS idx_tracks_genre ON tracks(genre);
        CREATE INDEX IF NOT EXISTS idx_tracks_year ON tracks(year);
        CREATE INDEX IF NOT EXISTS idx_tracks_last_played ON tracks(last_played_at);
        CREATE INDEX IF NOT EXISTS idx_tracks_play_count ON tracks(play_count);
        CREATE VIRTUAL TABLE IF NOT EXISTS tracks_fts USING fts5(
          track_id UNINDEXED,
          title, artist, album, genre, composer, file_path,
          tokenize='unicode61'
        );

        CREATE TABLE IF NOT EXISTS playlists (
          id TEXT PRIMARY KEY,
          user_id TEXT REFERENCES users(id) ON DELETE CASCADE,
          name TEXT NOT NULL,
          description TEXT,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now')),
          remember_progress INTEGER NOT NULL DEFAULT 0,
          kind TEXT NOT NULL DEFAULT 'manual' CHECK(kind IN ('manual','smart'))
        );
        CREATE INDEX IF NOT EXISTS idx_playlists_name_lower
          ON playlists(user_id, LOWER(TRIM(name)));

        CREATE TABLE IF NOT EXISTS playlist_tracks (
          id TEXT PRIMARY KEY,
          playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
          track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
          position INTEGER NOT NULL DEFAULT 0,
          added_at TEXT NOT NULL DEFAULT (datetime('now')),
          progress_seconds REAL NOT NULL DEFAULT 0,
          UNIQUE(playlist_id, track_id)
        );
        CREATE INDEX IF NOT EXISTS idx_pl_tracks_playlist ON playlist_tracks(playlist_id, position);

        CREATE TABLE IF NOT EXISTS crossfade_overrides (
          id TEXT PRIMARY KEY,
          entity_type TEXT NOT NULL CHECK(entity_type IN ('album','playlist','autodj')),
          entity_id TEXT NOT NULL,
          mode TEXT NOT NULL CHECK(mode IN ('off','zerogap','crossfade')),
          duration INTEGER NOT NULL DEFAULT 2
        );

        CREATE TABLE IF NOT EXISTS track_waveforms (
          track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
          sample_count INTEGER NOT NULL DEFAULT 0,
          duration_seconds REAL,
          waveform_json TEXT NOT NULL,
          version INTEGER NOT NULL DEFAULT 1,
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_track_waveforms_updated_at ON track_waveforms(updated_at);

        CREATE TABLE IF NOT EXISTS lyrics_cache (
          track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
          artist TEXT NOT NULL,
          title TEXT NOT NULL,
          lyrics TEXT NOT NULL,
          synced_lyrics TEXT,
          source TEXT NOT NULL DEFAULT 'lrclib',
          fetched_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_lyrics_cache_artist_title
          ON lyrics_cache(LOWER(TRIM(artist)), LOWER(TRIM(title)));

        CREATE TABLE IF NOT EXISTS play_history (
          id TEXT PRIMARY KEY,
          user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
          played_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_play_history_user ON play_history(user_id, played_at DESC);

        CREATE TABLE IF NOT EXISTS scan_jobs (
          id TEXT PRIMARY KEY,
          library_id TEXT REFERENCES libraries(id) ON DELETE CASCADE,
          status TEXT NOT NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now')),
          started_at TEXT,
          finished_at TEXT,
          files_found INTEGER DEFAULT 0,
          files_scanned INTEGER DEFAULT 0,
          errors INTEGER DEFAULT 0,
          error_log TEXT,
          scope_paths TEXT
        );

        CREATE TABLE IF NOT EXISTS scan_schedules (
          id TEXT PRIMARY KEY,
          library_id TEXT NOT NULL UNIQUE REFERENCES libraries(id) ON DELETE CASCADE,
          enabled INTEGER NOT NULL DEFAULT 1,
          frequency_hours REAL NOT NULL DEFAULT 24,
          last_run TEXT,
          next_run TEXT,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS post_scan_jobs (
          id TEXT PRIMARY KEY,
          library_id TEXT REFERENCES libraries(id) ON DELETE CASCADE,
          job_type TEXT NOT NULL,
          payload TEXT,
          status TEXT NOT NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now')),
          started_at TEXT,
          heartbeat_at TEXT,
          finished_at TEXT,
          error_log TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_post_scan_jobs_pending
          ON post_scan_jobs(id ASC) WHERE status = 'pending';

        CREATE TABLE IF NOT EXISTS provider_usage_stats (
          provider TEXT NOT NULL,
          entity_type TEXT NOT NULL,
          usage_type TEXT NOT NULL,
          count INTEGER NOT NULL DEFAULT 1,
          last_used_at TEXT NOT NULL DEFAULT (datetime('now')),
          PRIMARY KEY(provider, entity_type, usage_type)
        );
        CREATE INDEX IF NOT EXISTS idx_provider_usage_last_used
          ON provider_usage_stats(last_used_at DESC);

        CREATE TABLE IF NOT EXISTS stats_cache (
          id TEXT PRIMARY KEY,
          total_tracks INTEGER NOT NULL DEFAULT 0,
          total_artists INTEGER NOT NULL DEFAULT 0,
          total_albums INTEGER NOT NULL DEFAULT 0,
          total_libraries INTEGER NOT NULL DEFAULT 0,
          total_hours REAL NOT NULL DEFAULT 0,
          total_gb REAL NOT NULL DEFAULT 0,
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS track_mix_analysis (
          track_id          TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
          duration_sec      REAL NOT NULL,
          bpm_estimate      REAL,
          loudness_lufs     REAL,
          key_estimate      TEXT,
          beat_grid_sec     REAL,
          phrase_bars       INTEGER,
          intro_start_sec   REAL NOT NULL DEFAULT 0,
          intro_end_sec     REAL NOT NULL DEFAULT 12,
          outro_start_sec   REAL NOT NULL DEFAULT 0,
          outro_end_sec     REAL NOT NULL DEFAULT 0,
          low_energy_start_sec  REAL,
          low_energy_end_sec    REAL,
          high_energy_start_sec REAL,
          high_energy_end_sec   REAL,
          confidence        REAL NOT NULL DEFAULT 0.5,
          analysis_version  INTEGER NOT NULL DEFAULT 1,
          analyzed_at       TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_track_mix_analysis_analyzed_at
          ON track_mix_analysis(analyzed_at);

        CREATE TABLE IF NOT EXISTS mix_jobs (
          id                   TEXT PRIMARY KEY,
          playlist_id          TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
          user_id              TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          status               TEXT NOT NULL DEFAULT 'pending',
          progress_percent     INTEGER NOT NULL DEFAULT 0,
          current_step         TEXT NOT NULL DEFAULT 'queued',
          last_message         TEXT,
          default_crossfade_sec INTEGER NOT NULL DEFAULT 8,
          mix_style            TEXT NOT NULL DEFAULT 'club_blend',
          mix_quality          TEXT NOT NULL DEFAULT 'standard',
          order_mode           TEXT NOT NULL DEFAULT 'style',
          mix_strategy         TEXT,
          planner_provider     TEXT,
          used_deep_analysis   INTEGER NOT NULL DEFAULT 0,
          deep_analysis_status TEXT,
          cancel_requested     INTEGER NOT NULL DEFAULT 0,
          output_id            TEXT,
          started_at           TEXT,
          finished_at          TEXT,
          created_at           TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at           TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_mix_jobs_playlist
          ON mix_jobs(playlist_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_mix_jobs_user
          ON mix_jobs(user_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_mix_jobs_status
          ON mix_jobs(status, created_at);

        CREATE TABLE IF NOT EXISTS mix_outputs (
          id               TEXT PRIMARY KEY,
          job_id           TEXT NOT NULL UNIQUE REFERENCES mix_jobs(id) ON DELETE CASCADE,
          playlist_id      TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
          user_id          TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          file_path        TEXT NOT NULL,
          file_name        TEXT NOT NULL,
          duration_sec     REAL NOT NULL DEFAULT 0,
          file_size_bytes  INTEGER NOT NULL DEFAULT 0,
          format           TEXT NOT NULL DEFAULT 'mp3',
          created_at       TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_mix_outputs_playlist
          ON mix_outputs(playlist_id, created_at DESC);

        CREATE TABLE IF NOT EXISTS mix_transitions (
          id                   TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
          job_id               TEXT NOT NULL REFERENCES mix_jobs(id) ON DELETE CASCADE,
          step_index           INTEGER NOT NULL,
          from_track_id        TEXT NOT NULL,
          to_track_id          TEXT NOT NULL,
          crossfade_sec        REAL NOT NULL DEFAULT 8,
          from_outro_start_sec REAL NOT NULL DEFAULT 0,
          to_intro_start_sec   REAL NOT NULL DEFAULT 0,
          phrase_aware         INTEGER NOT NULL DEFAULT 0,
          reason               TEXT NOT NULL DEFAULT '',
          created_at           TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_mix_transitions_job
          ON mix_transitions(job_id, step_index);

        CREATE TABLE IF NOT EXISTS mix_job_logs (
          id         TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
          job_id     TEXT NOT NULL REFERENCES mix_jobs(id) ON DELETE CASCADE,
          level      TEXT NOT NULL DEFAULT 'info',
          message    TEXT NOT NULL,
          created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_mix_job_logs_job ON mix_job_logs(job_id, id);

        CREATE TABLE IF NOT EXISTS boogiemix_plans (
          id                TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
          playlist_id       TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
          provider          TEXT NOT NULL DEFAULT 'deterministic',
          raw_ai_response   TEXT,
          normalized_plan   TEXT NOT NULL,
          validation_result TEXT NOT NULL DEFAULT 'fallback',
          created_at        TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_boogiemix_plans_playlist
          ON boogiemix_plans(playlist_id, created_at DESC);

        CREATE TABLE IF NOT EXISTS track_deep_analysis (
          track_id                 TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
          analysis_version         INTEGER NOT NULL DEFAULT 1,
          analysis_schema_version  INTEGER NOT NULL DEFAULT 1,
          demucs_model             TEXT NOT NULL DEFAULT 'htdemucs',
          used_gpu                 INTEGER NOT NULL DEFAULT 0,
          file_fingerprint         TEXT NOT NULL DEFAULT '',
          stem_feature_json        TEXT NOT NULL DEFAULT '{}',
          vocal_windows_json       TEXT NOT NULL DEFAULT '[]',
          drum_windows_json        TEXT NOT NULL DEFAULT '[]',
          bass_windows_json        TEXT NOT NULL DEFAULT '[]',
          section_json             TEXT NOT NULL DEFAULT '[]',
          phrase_boundaries_json   TEXT NOT NULL DEFAULT '[]',
          intro_outro_refined_json TEXT NOT NULL DEFAULT '{}',
          energy_score_refined     REAL NOT NULL DEFAULT 0.5,
          transition_hints_json    TEXT NOT NULL DEFAULT '{}',
          transition_windows_json  TEXT NOT NULL DEFAULT '[]',
          confidence               REAL NOT NULL DEFAULT 0.0,
          feature_size_bytes       INTEGER NOT NULL DEFAULT 0,
          source_duration_sec      REAL,
          processing_time_ms       INTEGER NOT NULL DEFAULT 0,
          last_used_at             TEXT,
          created_at               TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_track_deep_analysis_track_id
          ON track_deep_analysis(track_id);
        CREATE INDEX IF NOT EXISTS idx_track_deep_analysis_created_at
          ON track_deep_analysis(created_at);
        -- idx_track_deep_analysis_last_used_at is created by the schema repair
        -- migration so upgrade DBs whose track_deep_analysis predates the
        -- last_used_at column do not fail this bootstrap step.

        CREATE TABLE IF NOT EXISTS deep_analysis_jobs (
          id               TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
          track_id         TEXT NOT NULL UNIQUE REFERENCES tracks(id) ON DELETE CASCADE,
          status           TEXT NOT NULL DEFAULT 'pending',
          priority         INTEGER NOT NULL DEFAULT 50,
          file_fingerprint TEXT NOT NULL DEFAULT '',
          error_message    TEXT,
          attempts         INTEGER NOT NULL DEFAULT 0,
          started_at       TEXT,
          finished_at      TEXT,
          created_at       TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at       TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_deep_analysis_jobs_status
          ON deep_analysis_jobs(status, priority DESC, id ASC);
        CREATE INDEX IF NOT EXISTS idx_deep_analysis_jobs_priority_status
          ON deep_analysis_jobs(status, priority DESC, updated_at ASC);
        "#,
    )?;

    seed_default_settings(connection)?;
    seed_admin_user(connection)?;
    run_tracked_migrations(connection)?;
    ensure_incremental_autovacuum(connection)?;
    refresh_denormalized_counts(connection)?;
    refresh_stats_cache(connection)?;
    Ok(())
}

/// Settings/schema_migrations id marking the one-time conversion to `auto_vacuum = INCREMENTAL`.
const INCREMENTAL_AUTOVACUUM_MIGRATION_ID: &str = "2026-09-01-enable-incremental-autovacuum";

/// One-time conversion to `auto_vacuum = INCREMENTAL` so weekly `PRAGMA incremental_vacuum`
/// sweeps (see `maintenance::run_incremental_vacuum`) can reclaim freed pages without a full
/// `VACUUM`. Tracked via `schema_migrations` like the migrations in [`run_tracked_migrations`],
/// but run separately here because `VACUUM` cannot execute inside an explicit transaction and
/// every migration in that list is wrapped in `BEGIN IMMEDIATE`/`COMMIT` by
/// [`apply_tracked_migration`]. Blocks startup — deliberately, since it only ever runs once per
/// database and is logged to both the server log and the terminal as an explicit exception to
/// the normal quiet-startup convention.
fn ensure_incremental_autovacuum(connection: &Connection) -> Result<(), rusqlite::Error> {
    let already_applied = connection
        .query_row(
            "SELECT id FROM schema_migrations WHERE id = ?1",
            [INCREMENTAL_AUTOVACUUM_MIGRATION_ID],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .is_some();
    if already_applied {
        return Ok(());
    }

    let page_count: i64 = connection.query_row("PRAGMA page_count", [], |row| row.get(0))?;
    let page_size: i64 = connection.query_row("PRAGMA page_size", [], |row| row.get(0))?;
    let approx_mb = (page_count * page_size) as f64 / 1_000_000.0;
    // tracing's server-log layer mirrors INFO+ to both `boogiebox-server.log` and stdout (see
    // `logging::init`'s `CappedFileWriter`), so this single call satisfies "log it and show it
    // on the terminal" without a separate `println!`. Tools that open a DB without initializing
    // a tracing subscriber (e.g. `probe-init`) simply won't see this line, which is fine — this
    // migration only runs once per database, on the real server's startup path.
    //
    // The `VACUUM` below can run long on a large existing database, and this is the very first
    // line of output a fresh startup produces — nothing has logged anything to stdout yet at
    // this point. Force an explicit OS-level flush right after logging it: without this, the
    // notice can sit in a buffer for the whole VACUUM and the terminal reads as blank/hung until
    // it (and whatever logs next) all lands at once when something else finally triggers a flush.
    tracing::info!(
        "Optimizing database (one-time, may take a while)... rebuilding ~{approx_mb:.0} MB to enable incremental auto-vacuum"
    );
    let _ = std::io::stdout().flush();

    connection.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    connection.execute_batch("VACUUM")?;
    connection.execute(
        "INSERT INTO schema_migrations(id, applied_at) VALUES(?1, datetime('now'))",
        [INCREMENTAL_AUTOVACUUM_MIGRATION_ID],
    )?;

    tracing::info!("Database optimization complete");
    let _ = std::io::stdout().flush();
    Ok(())
}

#[derive(Clone, Copy)]
struct Migration {
    id: &'static str,
    apply: fn(&Connection) -> Result<(), rusqlite::Error>,
}

fn tracked_migrations() -> Vec<Migration> {
    vec![
        Migration {
            id: "2026-05-23-users-schema-fix",
            apply: ensure_correct_users_schema,
        },
        Migration {
            id: "2026-05-23-users-permissions-columns",
            apply: ensure_user_permissions_columns,
        },
        Migration {
            id: "2026-05-23-library-name-uniqueness",
            apply: ensure_library_name_uniqueness,
        },
        Migration {
            id: "2026-05-23-playlist-name-uniqueness",
            apply: ensure_playlist_name_uniqueness,
        },
        Migration {
            id: "2026-05-23-playlist-mutation-schema",
            apply: ensure_playlist_mutation_schema,
        },
        Migration {
            id: "2026-05-23-music-metadata-edit-schema",
            apply: ensure_music_metadata_edit_schema,
        },
        Migration {
            id: "2026-05-23-add-ratings-and-album-added-at",
            apply: ensure_ratings_and_album_added_at,
        },
        Migration {
            id: "2026-05-23-typed-library-folders",
            apply: ensure_typed_library_and_folder_schema,
        },
        Migration {
            id: "2026-05-23-playback-and-music-ratings",
            apply: ensure_playback_and_music_rating_schema,
        },
        Migration {
            id: "2026-05-23-music-feature-tables",
            apply: ensure_music_feature_tables_schema,
        },
        Migration {
            id: "2026-05-24-provider-usage-and-art-tables",
            apply: ensure_provider_usage_and_art_tables,
        },
        Migration {
            id: "2026-05-24-job-schedule-schema",
            apply: ensure_job_schedule_schema,
        },
        Migration {
            id: "2026-05-24-track-scan-schema",
            apply: ensure_track_scan_schema,
        },
        Migration {
            id: "2026-05-24-boogiemix-schema",
            apply: ensure_boogiemix_schema,
        },
        Migration {
            id: "2026-05-25-remove-video-support",
            apply: remove_video_support_schema,
        },
        Migration {
            id: "2026-05-25-library-last-scan",
            apply: ensure_library_last_scan_column,
        },
        Migration {
            id: "2026-05-26-deep-analysis-feature-schema",
            apply: ensure_deep_analysis_feature_schema,
        },
        Migration {
            id: "2026-07-29-album-label-column",
            apply: ensure_album_label_column,
        },
        Migration {
            id: "2026-08-02-fix-compilation-album-ownership",
            apply: fix_compilation_album_ownership,
        },
        Migration {
            id: "2026-08-05-rename-can-scan-to-can-manage-libraries",
            apply: ensure_can_manage_libraries_column,
        },
        Migration {
            id: "2026-08-07-browse-performance-indexes",
            apply: ensure_browse_performance_indexes,
        },
        Migration {
            id: "2026-08-17-artist-external-identities",
            apply: ensure_artist_external_identity_schema,
        },
        Migration {
            id: "2026-08-24-artist-merge-schema",
            apply: ensure_artist_merge_schema,
        },
        Migration {
            id: "2026-08-31-rebuild-tracks-fts-non-contentless",
            apply: rebuild_tracks_fts_as_non_contentless,
        },
        Migration {
            id: "2026-09-15-boogiemix-order-mode",
            apply: ensure_boogiemix_order_mode_column,
        },
        Migration {
            id: "2026-09-15-mix-outputs-named-and-survives-playlist-deletion",
            apply: ensure_mix_outputs_named_and_survives_playlist_deletion,
        },
        Migration {
            id: "2026-09-16-purge-orphaned-mix-jobs",
            apply: purge_orphaned_mix_jobs,
        },
        Migration {
            id: "2026-09-16-mix-output-tracks-schema",
            apply: ensure_mix_output_tracks_schema,
        },
        Migration {
            id: "2026-09-21-radio-metadata-schema",
            apply: ensure_radio_metadata_schema,
        },
        Migration {
            id: "2026-09-27-home-stats-cache-invalidation",
            apply: ensure_stats_cache_invalidation,
        },
        Migration {
            id: "2026-09-30-deep-analysis-covering-indexes",
            apply: ensure_deep_analysis_covering_indexes,
        },
        Migration {
            id: "2026-10-12-upnp-renderers-schema",
            apply: remote::ensure_upnp_renderers_schema,
        },
        Migration {
            id: "2026-10-13-remote-sessions-schema",
            apply: remote::ensure_remote_sessions_schema,
        },
        Migration {
            id: "2026-10-18-subsonic-schema",
            apply: subsonic::ensure_subsonic_schema,
        },
        Migration {
            id: "2026-10-19-subsonic-phase-2-5",
            apply: subsonic::ensure_subsonic_phase_2_5_schema,
        },
        Migration {
            id: "2026-10-22-subsonic-phase-3",
            apply: subsonic::ensure_subsonic_phase_3_schema,
        },
        Migration {
            id: "2026-10-24-activity-events",
            apply: activity::ensure_activity_schema,
        },
        Migration {
            id: "2026-10-27-library-missing-kept",
            apply: ensure_library_missing_kept_columns,
        },
        Migration {
            id: "2026-10-29-smart-playlists",
            apply: smart_playlists::ensure_smart_playlists_schema,
        },
        Migration {
            id: "2026-10-30-remove-auto-dj-crossfade",
            apply: remove_auto_dj_crossfade_overrides,
        },
        Migration {
            id: "2026-11-01-track-loudness",
            apply: loudness::ensure_loudness_schema,
        },
        Migration {
            id: "2026-11-02-deep-analysis-attempts",
            apply: ensure_deep_analysis_attempts_column,
        },
        Migration {
            id: "2026-11-02-loudness-partial-album-tags",
            apply: loudness::reset_album_gains_beside_album_tags,
        },
        Migration {
            id: "2026-11-05-artists-genres",
            apply: ensure_artists_genres_column,
        },
        Migration {
            id: "2026-11-06-track-popularity",
            apply: popularity::ensure_track_popularity_schema,
        },
        Migration {
            id: "2026-11-08-user-saved-eq",
            apply: saved_eq::ensure_saved_eq_schema,
        },
        Migration {
            id: "2026-11-14-track-bits-per-sample",
            apply: ensure_track_bits_per_sample_column,
        },
        Migration {
            id: "2026-11-22-musicbrainz-ids",
            apply: ensure_musicbrainz_id_columns,
        },
        Migration {
            id: "2026-11-22-popularity-source",
            apply: popularity::ensure_popularity_source_column,
        },
        Migration {
            id: "2026-11-22-scrobble-targets",
            apply: scrobble::ensure_scrobble_targets_schema,
        },
        Migration {
            id: "2026-11-23-remove-lastfm",
            apply: remove_lastfm_data,
        },
        Migration {
            id: "2026-12-03-artist-credits",
            apply: credits::ensure_artist_credits_schema,
        },
        Migration {
            id: "2026-12-04-provider-credits",
            apply: credits::provider::ensure_provider_credits_schema,
        },
        Migration {
            id: "2026-12-05-discogs-credits",
            apply: credits::discogs::ensure_discogs_credits_schema,
        },
        Migration {
            id: "2026-12-06-scrobble-mbids",
            apply: scrobble::ensure_scrobble_mbids_schema,
        },
        Migration {
            id: "2026-12-07-split-exception-names",
            apply: credits::ensure_split_exception_names_schema,
        },
        Migration {
            id: "2026-12-08-track-edition-tags",
            apply: editions::ensure_track_edition_tags_schema,
        },
        Migration {
            id: "2026-12-09-album-match-key",
            apply: editions::ensure_album_match_key_schema,
        },
        Migration {
            id: "2026-12-10-track-copy-of",
            apply: editions::ensure_track_copy_of_schema,
        },
        Migration {
            id: "2026-12-11-album-version-pins",
            apply: editions::ensure_album_version_pins_schema,
        },
        Migration {
            id: "2026-12-12-smart-original-year",
            apply: smart_playlists::ensure_original_year_trigger,
        },
        Migration {
            id: "2026-12-13-album-edition-key",
            apply: editions::ensure_album_edition_key_schema,
        },
        Migration {
            id: "2026-12-14-track-sound-profiles",
            apply: sound_profiles::ensure_sound_profiles_schema,
        },
        Migration {
            id: "2026-12-15-remove-unused-provider-settings",
            apply: remove_unused_provider_settings,
        },
        Migration {
            id: "2026-12-16-retry-missing-album-art",
            apply: clear_album_art_misses,
        },
        Migration {
            id: "2026-12-17-album-detail-sources",
            apply: album_details::ensure_album_detail_sources_schema,
        },
        Migration {
            id: "2026-12-18-retry-album-release-groups",
            apply: album_details::retry_albums_without_release_group,
        },
        Migration {
            id: "2026-12-19-mix-output-format",
            apply: boogiemix::ensure_mix_output_format_column,
        },
        Migration {
            id: "2026-12-20-play-queue-web-fields",
            apply: play_queue::ensure_play_queue_web_columns,
        },
        Migration {
            id: "2026-12-21-retry-untagged-musicbrainz-tracks",
            apply: radio::retry_untagged_musicbrainz_tracks,
        },
        Migration {
            id: "2026-12-31-folder-watch",
            apply: folder_scan::ensure_folder_watch_schema,
        },
        Migration {
            id: "2027-01-01-listening-recaps",
            apply: recap::ensure_listening_recaps_table,
        },
    ]
}

/// Migration `2026-11-23-remove-lastfm`: Last.fm support is gone. Drops Last.fm scrobble accounts and queued
/// plays, the Last.fm key settings, queued Last.fm jobs (including the Last.fm-only artist styles job) and
/// cached Last.fm answers (bios, album info, top tracks, similar artists). Keeps Last.fm tags, popularity counts and artist ids until a keyless source replaces them,
/// and the `lastfm_cache` table, which is the shared provider cache.
fn remove_lastfm_data(connection: &Connection) -> Result<(), rusqlite::Error> {
    // Partial databases (old-schema test fixtures) may lack any of these tables.
    if table_exists(connection, "scrobble_accounts") {
        scrobble::remove_lastfm_accounts(connection)?;
    }
    let steps = [
        (
            "settings",
            "DELETE FROM settings WHERE key IN ('lastfmKey', 'lastfmSecret')",
        ),
        (
            "post_scan_jobs",
            "DELETE FROM post_scan_jobs
               WHERE job_type IN ('warm_lastfm_artist_info', 'warm_lastfm_album_info', 'sync_artist_styles')",
        ),
        (
            "lastfm_cache",
            "DELETE FROM lastfm_cache
               WHERE cache_key LIKE 'artist:%' OR cache_key LIKE 'album:%' OR cache_key LIKE 'toptracks:%'
                  OR cache_key LIKE 'artist-similar:lastfm:%'
                  OR (cache_key LIKE 'about:%'
                      AND CASE WHEN json_valid(data) THEN json_extract(data, '$.source') END = 'lastfm')",
        ),
    ];
    for (table, sql) in steps {
        if table_exists(connection, table) {
            connection.execute(sql, [])?;
        }
    }
    Ok(())
}

/// Migration `2026-12-15-remove-unused-provider-settings`: Genius credentials and the Spotify BPM fallback
/// switch were never read by anything; drops their stored values (a Genius secret included).
fn remove_unused_provider_settings(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "settings") {
        connection.execute(
            "DELETE FROM settings
               WHERE key IN ('geniusClientId', 'geniusClientSecret', 'bpmSpotifyFallbackEnabled')",
            [],
        )?;
    }
    Ok(())
}

/// Migration `2026-12-16-retry-missing-album-art`: album covers now come from more sources (cover/front
/// images, a folder's only image, Cover Art Archive, Deezer), so albums remembered as having no art are asked
/// again.
fn clear_album_art_misses(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "lastfm_cache") {
        connection.execute(
            "DELETE FROM lastfm_cache WHERE cache_key LIKE 'art-miss:%'",
            [],
        )?;
    }
    Ok(())
}

fn run_tracked_migrations(connection: &Connection) -> Result<(), rusqlite::Error> {
    for migration in tracked_migrations() {
        apply_tracked_migration(connection, migration)?;
    }
    Ok(())
}

/// Every migration id this build knows. A backup that applied any other id came from a newer build.
pub fn known_migration_ids() -> Vec<&'static str> {
    let mut ids: Vec<&'static str> = tracked_migrations().iter().map(|m| m.id).collect();
    ids.push(INCREMENTAL_AUTOVACUUM_MIGRATION_ID);
    ids
}

/// Known migrations not yet recorded in `schema_migrations` (all of them for a database without the table).
pub fn pending_migration_ids(connection: &Connection) -> Vec<&'static str> {
    let applied: std::collections::HashSet<String> =
        if table_exists(connection, "schema_migrations") {
            connection
                .prepare("SELECT id FROM schema_migrations")
                .and_then(|mut stmt| {
                    stmt.query_map([], |row| row.get::<_, String>(0))?
                        .collect::<Result<_, _>>()
                })
                .unwrap_or_default()
        } else {
            Default::default()
        };
    known_migration_ids()
        .into_iter()
        .filter(|id| !applied.contains(*id))
        .collect()
}

/// Before an upgrade migrates an existing database, keep a copy of it (tracked migrations run once per
/// database, so a bad one can't be undone any other way). Failures are logged, never fatal.
fn snapshot_before_migrations(connection: &Connection, db_path: &Path) {
    let has_user_tables = table_exists(connection, "users") || table_exists(connection, "tracks");
    if !has_user_tables {
        return;
    }
    let pending = pending_migration_ids(connection);
    if pending.is_empty() {
        return;
    }
    let Some(data_dir) = db_path.parent() else {
        return;
    };
    let configured = backup::configured_backup_path(db_path);
    let dir = backup::resolve_backup_dir(data_dir, configured.as_deref());
    let version = env!("CARGO_PKG_VERSION");
    let (stamp, created_at) = backup::utc_stamp(std::time::SystemTime::now());
    let result = (|| -> Result<PathBuf, backup::BackupError> {
        let partial = backup::begin_bundle(&dir, &backup::bundle_name(&stamp, version))?;
        let mut manifest = backup::snapshot_into_bundle(
            db_path,
            &partial,
            backup::BackupReason::PreMigration,
            version,
            &created_at,
        )?;
        manifest.key_included =
            backup::copy_key(&data_dir.join(backup::BUNDLE_KEY_FILE), &partial)?;
        let done = backup::finish_bundle(&partial, &manifest)?;
        backup::prune_backups(
            &dir,
            backup::PRE_MIGRATION_KEEP,
            &[backup::BackupReason::PreMigration],
        )?;
        Ok(done)
    })();
    match result {
        Ok(done) => tracing::info!(
            "Saved a backup before upgrading the database ({} pending migration(s)): {}",
            pending.len(),
            done.display()
        ),
        Err(err) => tracing::warn!(
            "Could not back up the database before upgrading it ({} pending migration(s)) in {}: {err}",
            pending.len(),
            dir.display()
        ),
    }
}

fn apply_tracked_migration(
    connection: &Connection,
    migration: Migration,
) -> Result<(), rusqlite::Error> {
    let already_applied = connection
        .query_row(
            "SELECT id FROM schema_migrations WHERE id = ?1",
            [migration.id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .is_some();
    if already_applied {
        return Ok(());
    }

    connection.execute_batch("BEGIN IMMEDIATE")?;
    let result = (migration.apply)(connection).and_then(|_| {
        connection.execute(
            "INSERT INTO schema_migrations(id, applied_at) VALUES(?1, datetime('now'))",
            [migration.id],
        )?;
        connection.execute_batch("COMMIT")
    });

    if result.is_err() {
        let _ = connection.execute_batch("ROLLBACK");
    }
    result
}

fn ensure_correct_users_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "users") {
        return Ok(());
    }
    // Only migrate if the old schema exists (uses 'name' instead of 'username').
    if !column_exists(connection, "users", "name")? {
        return Ok(());
    }
    // Build SELECT dynamically — older schemas may not have is_admin / can_scan / created_at.
    let role_expr = if column_exists(connection, "users", "is_admin")? {
        "CASE WHEN COALESCE(is_admin, 0) = 1 THEN 'admin' ELSE 'user' END"
    } else {
        "'user'"
    };
    let can_scan_expr = if column_exists(connection, "users", "can_scan")? {
        "COALESCE(can_scan, 0)"
    } else {
        "0"
    };
    let can_edit_expr = if column_exists(connection, "users", "can_edit_metadata")? {
        "COALESCE(can_edit_metadata, 0)"
    } else {
        "0"
    };
    let created_at_expr = if column_exists(connection, "users", "created_at")? {
        "created_at"
    } else {
        "datetime('now')"
    };
    let sql = format!(
        r#"
        PRAGMA foreign_keys = OFF;
        CREATE TABLE users_migrated (
          id TEXT PRIMARY KEY,
          username TEXT NOT NULL UNIQUE COLLATE NOCASE,
          pin_hash TEXT,
          role TEXT NOT NULL DEFAULT 'user' CHECK(role IN ('admin','user')),
          can_scan INTEGER NOT NULL DEFAULT 0,
          can_edit_metadata INTEGER NOT NULL DEFAULT 0,
          created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        INSERT INTO users_migrated(id, username, pin_hash, role, can_scan, can_edit_metadata, created_at)
        SELECT
          id,
          name,
          CASE WHEN pin_hash = '' THEN NULL ELSE pin_hash END,
          {role_expr},
          {can_scan_expr},
          {can_edit_expr},
          {created_at_expr}
        FROM users;
        DROP TABLE users;
        ALTER TABLE users_migrated RENAME TO users;
        CREATE INDEX IF NOT EXISTS idx_users_role ON users(role);
        PRAGMA foreign_keys = ON;
        "#
    );
    connection.execute_batch(&sql)
}

fn ensure_user_permissions_columns(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "users") {
        return Ok(());
    }
    if !column_exists(connection, "users", "can_scan")? {
        connection
            .execute_batch("ALTER TABLE users ADD COLUMN can_scan INTEGER NOT NULL DEFAULT 0")?;
    }
    if !column_exists(connection, "users", "can_edit_metadata")? {
        connection.execute_batch(
            "ALTER TABLE users ADD COLUMN can_edit_metadata INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    Ok(())
}

/// Renames the `can_scan` permission column to `can_manage_libraries`: the permission now
/// gates full library management (create/rename/delete libraries and folders, schedules),
/// not just enqueuing scans.
fn ensure_can_manage_libraries_column(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "users") {
        return Ok(());
    }
    if column_exists(connection, "users", "can_manage_libraries")? {
        return Ok(());
    }
    if column_exists(connection, "users", "can_scan")? {
        connection
            .execute_batch("ALTER TABLE users RENAME COLUMN can_scan TO can_manage_libraries")?;
    } else {
        connection.execute_batch(
            "ALTER TABLE users ADD COLUMN can_manage_libraries INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    Ok(())
}

fn ensure_library_name_uniqueness(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "libraries") {
        return Ok(());
    }

    let has_library_folders = table_exists(connection, "library_folders");
    let libraries = if has_library_folders {
        let mut statement = connection.prepare(
            r#"
            SELECT
              l.id,
              l.name,
              l.path,
              (
                SELECT lf.path
                FROM library_folders lf
                WHERE lf.library_id = l.id
                ORDER BY lf.position ASC, lf.id ASC
                LIMIT 1
              ) AS primary_path
            FROM libraries l
            ORDER BY datetime(added_at) ASC, id ASC
            "#,
        )?;
        let rows = statement.query_map([], |row| {
            Ok(LibraryNameRow {
                id: row.get(0)?,
                name: row.get(1)?,
                path: row.get(2)?,
                primary_path: row.get(3)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    } else {
        let mut statement = connection.prepare(
            r#"
            SELECT id, name, path, path AS primary_path
            FROM libraries
            ORDER BY datetime(added_at) ASC, id ASC
            "#,
        )?;
        let rows = statement.query_map([], |row| {
            Ok(LibraryNameRow {
                id: row.get(0)?,
                name: row.get(1)?,
                path: row.get(2)?,
                primary_path: row.get(3)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    let mut used_names = std::collections::HashSet::new();
    let mut canonical_names = std::collections::HashMap::new();
    let mut update = connection.prepare("UPDATE libraries SET name = ?1 WHERE id = ?2")?;

    for library in libraries {
        let fallback_source = library
            .primary_path
            .as_deref()
            .unwrap_or(&library.path)
            .trim_end_matches(['\\', '/']);
        let fallback_name = Path::new(fallback_source)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("Library");
        let normalized_current = normalize_library_name(&library.name)
            .unwrap_or_else(|| normalize_library_name(fallback_name).unwrap_or("Library".into()));
        let normalized_key = normalized_current.to_lowercase();
        let canonical_base = canonical_names
            .entry(normalized_key)
            .or_insert_with(|| normalized_current.clone())
            .clone();
        let unique_name = build_unique_library_name(&canonical_base, &mut used_names);
        if unique_name != library.name {
            update.execute(params![unique_name, library.id])?;
        }
    }

    connection.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_libraries_name_unique ON libraries(LOWER(TRIM(name)))",
    )?;
    Ok(())
}

fn ensure_playlist_name_uniqueness(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "playlists") {
        return Ok(());
    }

    connection.execute_batch(
        r#"
        DROP TRIGGER IF EXISTS trg_playlists_name_unique_insert;
        DROP TRIGGER IF EXISTS trg_playlists_name_unique_update;

        CREATE TRIGGER IF NOT EXISTS trg_playlists_name_unique_insert
        BEFORE INSERT ON playlists
        FOR EACH ROW
        BEGIN
          SELECT CASE
            WHEN EXISTS (
              SELECT 1 FROM playlists p
              WHERE LOWER(TRIM(p.name)) = LOWER(TRIM(NEW.name))
                AND p.user_id IS NEW.user_id
            )
            THEN RAISE(ABORT, 'duplicate playlist name')
          END;
        END;

        CREATE TRIGGER IF NOT EXISTS trg_playlists_name_unique_update
        BEFORE UPDATE OF name ON playlists
        FOR EACH ROW
        BEGIN
          SELECT CASE
            WHEN EXISTS (
              SELECT 1 FROM playlists p
              WHERE p.id != NEW.id
                AND LOWER(TRIM(p.name)) = LOWER(TRIM(NEW.name))
                AND p.user_id IS NEW.user_id
            )
            THEN RAISE(ABORT, 'duplicate playlist name')
          END;
        END;
        "#,
    )?;
    Ok(())
}

fn ensure_playlist_mutation_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "playlists") {
        if !column_exists(connection, "playlists", "description")? {
            connection.execute_batch("ALTER TABLE playlists ADD COLUMN description TEXT")?;
        }
        if !column_exists(connection, "playlists", "remember_progress")? {
            connection.execute_batch(
                "ALTER TABLE playlists ADD COLUMN remember_progress INTEGER NOT NULL DEFAULT 0",
            )?;
        }
    }

    if table_exists(connection, "playlist_tracks") {
        if !column_exists(connection, "playlist_tracks", "progress_seconds")? {
            connection.execute_batch(
                "ALTER TABLE playlist_tracks ADD COLUMN progress_seconds REAL NOT NULL DEFAULT 0",
            )?;
        }
        connection.execute_batch(
            r#"
            CREATE INDEX IF NOT EXISTS idx_pl_tracks_playlist
              ON playlist_tracks(playlist_id, position);
            CREATE UNIQUE INDEX IF NOT EXISTS idx_playlist_tracks_unique_track
              ON playlist_tracks(playlist_id, track_id);
            "#,
        )?;
    }

    Ok(())
}

fn ensure_music_metadata_edit_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "artists") && !column_exists(connection, "artists", "description")?
    {
        connection.execute_batch("ALTER TABLE artists ADD COLUMN description TEXT")?;
    }
    if table_exists(connection, "artists")
        && !column_exists(connection, "artists", "metadata_locked")?
    {
        connection.execute_batch(
            "ALTER TABLE artists ADD COLUMN metadata_locked INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    if table_exists(connection, "albums") && !column_exists(connection, "albums", "year")? {
        connection.execute_batch("ALTER TABLE albums ADD COLUMN year INTEGER")?;
    }
    if table_exists(connection, "albums") && !column_exists(connection, "albums", "genre")? {
        connection.execute_batch("ALTER TABLE albums ADD COLUMN genre TEXT")?;
    }
    if table_exists(connection, "albums") && !column_exists(connection, "albums", "description")? {
        connection.execute_batch("ALTER TABLE albums ADD COLUMN description TEXT")?;
    }
    if table_exists(connection, "albums") && !column_exists(connection, "albums", "release_type")? {
        connection.execute_batch(
            "ALTER TABLE albums ADD COLUMN release_type TEXT NOT NULL DEFAULT 'album'",
        )?;
    }
    if table_exists(connection, "albums")
        && !column_exists(connection, "albums", "metadata_locked")?
    {
        connection.execute_batch(
            "ALTER TABLE albums ADD COLUMN metadata_locked INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    if table_exists(connection, "albums") && column_exists(connection, "albums", "release_type")? {
        connection.execute_batch(
            "
            UPDATE albums
            SET release_type = 'album'
            WHERE release_type IS NULL OR TRIM(release_type) = '';
            ",
        )?;
    }
    Ok(())
}

fn ensure_artist_external_identity_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "artists") {
        return Ok(());
    }
    for (column, definition) in [
        ("lastfm_mbid", "TEXT"),
        ("lastfm_canonical_name", "TEXT"),
        ("lastfm_identity_checked_at", "TEXT"),
        ("deezer_artist_id", "TEXT"),
        ("deezer_identity_checked_at", "TEXT"),
        ("spotify_artist_id", "TEXT"),
        ("spotify_identity_checked_at", "TEXT"),
        ("discogs_artist_id", "TEXT"),
        ("discogs_identity_checked_at", "TEXT"),
        // Comma-separated or JSON-array genre tags, read by
        // `playback::get_track_eq_profile`'s artist-genres EQ-profile fallback. Was
        // referenced there without ever being added to the schema (discovered via
        // coverage work on 2026-08-21) — that fallback branch has always raised a
        // "no such column: ar.genres" error and silently fallen through to the
        // track-tags/default resolution instead of ever matching.
        ("genres", "TEXT"),
    ] {
        if !column_exists(connection, "artists", column)? {
            connection.execute_batch(&format!(
                "ALTER TABLE artists ADD COLUMN {column} {definition}"
            ))?;
        }
    }
    connection.execute_batch(
        r#"
        CREATE INDEX IF NOT EXISTS idx_artists_lastfm_mbid
          ON artists(lastfm_mbid) WHERE lastfm_mbid IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_artists_deezer_artist_id
          ON artists(deezer_artist_id) WHERE deezer_artist_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_artists_spotify_artist_id
          ON artists(spotify_artist_id) WHERE spotify_artist_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS idx_artists_discogs_artist_id
          ON artists(discogs_artist_id) WHERE discogs_artist_id IS NOT NULL;
        "#,
    )?;
    Ok(())
}

/// Backs Artist Radio v2 (`wip/artist-radio-v2-plan.md` §2): per-track/album
/// tags from external providers, a per-provider sync cursor (doubles as a
/// negative cache), weights/kinds on the existing artist tags, and a
/// MusicBrainz artist identity that doesn't depend on a Last.fm key.
fn ensure_radio_metadata_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "tracks") {
        connection.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS track_tags (
              track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
              tag TEXT NOT NULL COLLATE NOCASE,
              kind TEXT NOT NULL,
              bucket TEXT,
              weight REAL NOT NULL,
              source TEXT NOT NULL,
              updated_at TEXT NOT NULL DEFAULT (datetime('now')),
              PRIMARY KEY (track_id, tag, source)
            );
            CREATE INDEX IF NOT EXISTS idx_track_tags_tag ON track_tags(tag, weight DESC);

            CREATE TABLE IF NOT EXISTS track_tag_sync (
              track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
              source TEXT NOT NULL,
              checked_at TEXT NOT NULL DEFAULT (datetime('now')),
              status TEXT NOT NULL,
              PRIMARY KEY (track_id, source)
            );
            CREATE INDEX IF NOT EXISTS idx_track_tag_sync_source
              ON track_tag_sync(source, status, checked_at);
            "#,
        )?;
    }
    if table_exists(connection, "albums") {
        connection.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS album_styles (
              album_id TEXT NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
              tag TEXT NOT NULL COLLATE NOCASE,
              kind TEXT NOT NULL,
              source TEXT NOT NULL DEFAULT 'discogs',
              updated_at TEXT NOT NULL DEFAULT (datetime('now')),
              PRIMARY KEY (album_id, tag)
            );
            "#,
        )?;
    }
    if table_exists(connection, "artist_styles") {
        for (column, definition) in [
            ("kind", "TEXT NOT NULL DEFAULT 'genre'"),
            ("bucket", "TEXT"),
            ("weight", "REAL"),
        ] {
            if !column_exists(connection, "artist_styles", column)? {
                connection.execute_batch(&format!(
                    "ALTER TABLE artist_styles ADD COLUMN {column} {definition}"
                ))?;
            }
        }
    }
    if table_exists(connection, "artists") {
        for column in ["musicbrainz_artist_id", "musicbrainz_identity_checked_at"] {
            if !column_exists(connection, "artists", column)? {
                connection
                    .execute_batch(&format!("ALTER TABLE artists ADD COLUMN {column} TEXT"))?;
            }
        }
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_artists_musicbrainz_artist_id
               ON artists(musicbrainz_artist_id) WHERE musicbrainz_artist_id IS NOT NULL;",
        )?;
    }
    Ok(())
}

/// Backs the artist-consolidation feature (merge/unmerge duplicate artist
/// rows into one). `artist_merges`/`artist_merge_members`/`artist_merge_moves`
/// record enough to reverse a merge exactly; `artist_name_aliases` is
/// consulted by `jobs::upsert_artist` before it would create a new row, so a
/// rescan can't re-fragment a merge just because a track's tag text still
/// says a pre-merge name. `identity_lock_pending` lets a merge master that
/// started with no adoptable external identity (typically a custom-typed
/// name) get one real online matching pass — like a freshly-scanned artist —
/// before `metadata_locked` protects it from further auto-scan enrichment.
fn ensure_artist_merge_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "artists") {
        return Ok(());
    }
    if !column_exists(connection, "artists", "identity_lock_pending")? {
        connection.execute_batch(
            "ALTER TABLE artists ADD COLUMN identity_lock_pending INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS artist_merges (
          id TEXT PRIMARY KEY,
          master_artist_id TEXT NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
          merged_by_user_id TEXT,
          merged_at TEXT NOT NULL DEFAULT (datetime('now')),
          -- 1 when the master row was minted fresh for a custom-typed name (had
          -- no pre-merge identity of its own): if every member is later
          -- unmerged, the now-empty master row is deleted instead of kept.
          master_is_new INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_artist_merges_master
          ON artist_merges(master_artist_id);

        CREATE TABLE IF NOT EXISTS artist_merge_members (
          id TEXT PRIMARY KEY,
          merge_id TEXT NOT NULL REFERENCES artist_merges(id) ON DELETE CASCADE,
          original_name TEXT NOT NULL,
          original_artist_id TEXT NOT NULL,
          album_count_at_merge INTEGER NOT NULL DEFAULT 0,
          track_count_at_merge INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_artist_merge_members_merge_id
          ON artist_merge_members(merge_id);

        CREATE TABLE IF NOT EXISTS artist_merge_moves (
          merge_member_id TEXT NOT NULL REFERENCES artist_merge_members(id) ON DELETE CASCADE,
          entity_type TEXT NOT NULL CHECK (entity_type IN ('album','track')),
          entity_id TEXT NOT NULL,
          PRIMARY KEY (merge_member_id, entity_type, entity_id)
        );

        CREATE TABLE IF NOT EXISTS artist_name_aliases (
          alias_name_normalized TEXT PRIMARY KEY,
          artist_id TEXT NOT NULL REFERENCES artists(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_artist_name_aliases_artist_id
          ON artist_name_aliases(artist_id);
        "#,
    )?;
    Ok(())
}

/// One-time repair for a real production bug: `tracks_fts` was created as a
/// *contentless* FTS5 table (`content=''`), which means SQLite never stores
/// any column value — not even the `UNINDEXED` `track_id` column used to keep
/// the index in sync. Every scan's `DELETE FROM tracks_fts WHERE track_id=?`
/// therefore silently matched nothing, so re-scanning a library never removed
/// a track's previous FTS row: the index only ever grew. On the database this
/// was diagnosed against it held ~17.6x as many rows as real tracks (1.1M for
/// 63k tracks). Worse, `search_music`'s rowid-based fallback join (used
/// whenever no non-null `track_id` is found, which was always, on this
/// database) resolves matches by coincidental rowid alignment with
/// `tracks.rowid` — verified empirically to return wrong search results
/// (e.g. a "Lord*" search returning an unrelated track with no "Lord" in its
/// title) once a track has been rescanned even once.
///
/// The fix: drop the contentless table and recreate it as a normal
/// (non-contentless) FTS5 table, so column values — including `track_id` —
/// are actually stored and comparable, then backfill one row per real track
/// from current data. This makes both the ongoing per-scan delete-then-insert
/// (`refresh_track_fts`) and `search_music`'s primary `fts.track_id = t.id`
/// join correct going forward, and stops the index from growing unboundedly.
fn rebuild_tracks_fts_as_non_contentless(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "tracks_fts") || !table_exists(connection, "tracks") {
        return Ok(());
    }
    let is_contentless: bool = connection
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='tracks_fts'",
            [],
            |row| row.get::<_, String>(0),
        )
        .map(|sql| sql.contains("content=''"))
        .unwrap_or(false);
    if !is_contentless {
        return Ok(());
    }

    connection.execute_batch("DROP TABLE tracks_fts")?;
    connection.execute_batch(
        "CREATE VIRTUAL TABLE tracks_fts USING fts5(
           track_id UNINDEXED,
           title, artist, album, genre, composer, file_path,
           tokenize='unicode61'
         )",
    )?;
    connection.execute_batch(
        "INSERT INTO tracks_fts(rowid, track_id, title, artist, album, genre, composer, file_path)
         SELECT t.rowid, t.id, t.title, COALESCE(ar.name, t.album_artist, ''), COALESCE(al.title, ''),
                t.genre, t.composer, t.file_path
         FROM tracks t
         LEFT JOIN artists ar ON ar.id = t.artist_id
         LEFT JOIN albums al ON al.id = t.album_id",
    )?;
    Ok(())
}

fn ensure_album_label_column(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "albums") && !column_exists(connection, "albums", "label")? {
        connection.execute_batch("ALTER TABLE albums ADD COLUMN label TEXT")?;
    }
    Ok(())
}

/// Older scans stamped `albums.artist_id` from whichever track happened to be
/// scanned first, so a compilation could end up "owned" by one of its many
/// contributing artists instead of the artist named in its `album_artist` tag.
/// That falsely made the compilation look like a real release by that artist
/// (and made it appear twice: once as an "owned" album, once under "appears
/// on"). Realign every album's `artist_id` to the artist matching its
/// `album_artist` field, creating that artist if it doesn't exist yet.
fn fix_compilation_album_ownership(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "albums") || !table_exists(connection, "artists") {
        return Ok(());
    }
    if !column_exists(connection, "albums", "artist_id")?
        || !column_exists(connection, "albums", "album_artist")?
    {
        return Ok(());
    }
    let mismatched: Vec<(String, String)> = {
        let mut stmt = connection.prepare(
            "SELECT al.id, al.album_artist
             FROM albums al
             LEFT JOIN artists ar ON ar.id = al.artist_id
             WHERE TRIM(COALESCE(al.album_artist, '')) != ''
               AND (ar.id IS NULL OR LOWER(TRIM(ar.name)) != LOWER(TRIM(al.album_artist)))",
        )?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<(String, String)>, rusqlite::Error>>()?;
        rows
    };

    for (album_id, album_artist) in mismatched {
        let trimmed = album_artist.trim().to_string();
        if trimmed.is_empty() {
            continue;
        }
        let owning_name =
            crate::jobs::canonical_compilation_artist_name(&trimmed).unwrap_or(trimmed);
        let artist_id: String = match connection
            .query_row(
                "SELECT id FROM artists WHERE LOWER(TRIM(name)) = LOWER(TRIM(?1)) LIMIT 1",
                [&owning_name],
                |row| row.get(0),
            )
            .optional()?
        {
            Some(id) => id,
            None => {
                let id = Uuid::now_v7().to_string();
                connection.execute(
                    "INSERT INTO artists(id, name) VALUES(?1, ?2)",
                    params![id, owning_name],
                )?;
                id
            }
        };
        connection.execute(
            "UPDATE albums SET artist_id = ?1 WHERE id = ?2",
            params![artist_id, album_id],
        )?;
    }

    refresh_denormalized_counts(connection)?;
    Ok(())
}

fn ensure_ratings_and_album_added_at(connection: &Connection) -> Result<(), rusqlite::Error> {
    ensure_albums_added_at_schema(connection)?;
    ensure_artist_ratings_schema(connection)?;
    Ok(())
}

fn ensure_typed_library_and_folder_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    ensure_typed_library_schema(connection)?;
    ensure_library_folders_schema(connection)?;
    Ok(())
}

fn ensure_playback_and_music_rating_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    ensure_tracks_last_played_schema(connection)?;
    ensure_playback_count_schema(connection)?;
    ensure_music_ratings_schema(connection)?;
    Ok(())
}

fn ensure_music_feature_tables_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    ensure_crossfade_overrides_schema(connection)?;
    ensure_track_waveforms_schema(connection)?;
    ensure_lyrics_cache_schema(connection)?;
    ensure_play_history_schema(connection)?;
    Ok(())
}

fn ensure_deep_analysis_feature_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "track_deep_analysis") {
        return Ok(());
    }

    let columns = [
        (
            "analysis_schema_version",
            "ALTER TABLE track_deep_analysis ADD COLUMN analysis_schema_version INTEGER NOT NULL DEFAULT 1",
        ),
        (
            "confidence",
            "ALTER TABLE track_deep_analysis ADD COLUMN confidence REAL NOT NULL DEFAULT 0.0",
        ),
        (
            "feature_size_bytes",
            "ALTER TABLE track_deep_analysis ADD COLUMN feature_size_bytes INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "source_duration_sec",
            "ALTER TABLE track_deep_analysis ADD COLUMN source_duration_sec REAL",
        ),
        (
            "last_used_at",
            "ALTER TABLE track_deep_analysis ADD COLUMN last_used_at TEXT",
        ),
        (
            "section_json",
            "ALTER TABLE track_deep_analysis ADD COLUMN section_json TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "bass_windows_json",
            "ALTER TABLE track_deep_analysis ADD COLUMN bass_windows_json TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "phrase_boundaries_json",
            "ALTER TABLE track_deep_analysis ADD COLUMN phrase_boundaries_json TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "transition_windows_json",
            "ALTER TABLE track_deep_analysis ADD COLUMN transition_windows_json TEXT NOT NULL DEFAULT '[]'",
        ),
    ];

    for (column, sql) in columns {
        if !column_exists(connection, "track_deep_analysis", column)? {
            connection.execute_batch(sql)?;
        }
    }

    connection.execute_batch(
        r#"
        UPDATE track_deep_analysis
        SET feature_size_bytes =
          LENGTH(stem_feature_json) +
          LENGTH(vocal_windows_json) +
          LENGTH(drum_windows_json) +
          LENGTH(bass_windows_json) +
          LENGTH(section_json) +
          LENGTH(phrase_boundaries_json) +
          LENGTH(intro_outro_refined_json) +
          LENGTH(transition_hints_json) +
          LENGTH(transition_windows_json)
        WHERE feature_size_bytes = 0;

        CREATE INDEX IF NOT EXISTS idx_track_deep_analysis_track_id
          ON track_deep_analysis(track_id);
        CREATE INDEX IF NOT EXISTS idx_track_deep_analysis_last_used_at
          ON track_deep_analysis(last_used_at);
        "#,
    )?;
    if table_exists(connection, "deep_analysis_jobs") {
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_deep_analysis_jobs_priority_status
             ON deep_analysis_jobs(status, priority DESC, updated_at ASC)",
        )?;
    }
    Ok(())
}

fn ensure_albums_added_at_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "albums") {
        return Ok(());
    }

    if !column_exists(connection, "albums", "added_at")? {
        connection.execute_batch("ALTER TABLE albums ADD COLUMN added_at TEXT")?;
    }

    if table_exists(connection, "tracks") && column_exists(connection, "tracks", "scanned_at")? {
        connection.execute_batch(
            r#"
            UPDATE albums
            SET added_at = COALESCE(
              (
                SELECT MIN(t.scanned_at)
                FROM tracks t
                WHERE t.album_id = albums.id
                  AND t.scanned_at IS NOT NULL
                  AND TRIM(t.scanned_at) <> ''
              ),
              added_at,
              datetime('now')
            )
            WHERE added_at IS NULL OR TRIM(added_at) = ''
            "#,
        )?;
    }

    connection
        .execute_batch("CREATE INDEX IF NOT EXISTS idx_albums_added_at ON albums(added_at DESC)")?;
    Ok(())
}

fn ensure_artist_ratings_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !(table_exists(connection, "users") && table_exists(connection, "artists")) {
        return Ok(());
    }

    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS artist_ratings (
          user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          artist_id TEXT NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
          rating REAL NOT NULL CHECK(rating >= 0.5 AND rating <= 5 AND rating * 2 = CAST(rating * 2 AS INTEGER)),
          updated_at TEXT NOT NULL DEFAULT (datetime('now')),
          PRIMARY KEY (user_id, artist_id)
        )
        "#,
    )?;
    Ok(())
}

fn ensure_typed_library_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "libraries") {
        return Ok(());
    }

    if !column_exists(connection, "libraries", "library_type")? {
        connection.execute_batch(
            "ALTER TABLE libraries ADD COLUMN library_type TEXT NOT NULL DEFAULT 'music' CHECK(library_type = 'music')",
        )?;
    }
    if !column_exists(connection, "libraries", "scanner_profile")? {
        connection.execute_batch(
            "ALTER TABLE libraries ADD COLUMN scanner_profile TEXT NOT NULL DEFAULT 'default'",
        )?;
    }
    if !column_exists(connection, "libraries", "metadata_mode")? {
        connection.execute_batch(
            "ALTER TABLE libraries ADD COLUMN metadata_mode TEXT NOT NULL DEFAULT 'path_only'",
        )?;
    }

    connection.execute_batch(
        r#"
        UPDATE libraries
        SET library_type = 'music'
        WHERE library_type IS NULL OR TRIM(library_type) = '';

        UPDATE libraries
        SET scanner_profile = 'default'
        WHERE scanner_profile IS NULL OR TRIM(scanner_profile) = '';

        UPDATE libraries
        SET metadata_mode = 'path_only'
        WHERE metadata_mode IS NULL OR TRIM(metadata_mode) = '';

        CREATE INDEX IF NOT EXISTS idx_libraries_type ON libraries(library_type);
        "#,
    )?;

    Ok(())
}

fn ensure_library_folders_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "libraries") {
        return Ok(());
    }

    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS library_folders (
          id TEXT PRIMARY KEY,
          library_id TEXT NOT NULL REFERENCES libraries(id) ON DELETE CASCADE,
          path TEXT NOT NULL,
          position INTEGER NOT NULL DEFAULT 0,
          added_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_library_folders_library_id
          ON library_folders(library_id, position, id);
        CREATE UNIQUE INDEX IF NOT EXISTS idx_library_folders_path_unique
          ON library_folders(LOWER(TRIM(path)));
        CREATE UNIQUE INDEX IF NOT EXISTS idx_library_folders_library_position_unique
          ON library_folders(library_id, position);
        "#,
    )?;

    let mut select_libraries = connection
        .prepare("SELECT id, path FROM libraries ORDER BY datetime(added_at) ASC, id ASC")?;
    let libraries = select_libraries
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut has_folder =
        connection.prepare("SELECT 1 FROM library_folders WHERE library_id = ?1 LIMIT 1")?;
    let mut insert_folder = connection.prepare(
        "INSERT INTO library_folders(id, library_id, path, position) VALUES(?1, ?2, ?3, 0)",
    )?;
    for (library_id, library_path) in libraries {
        let normalized_path = library_path.trim();
        if normalized_path.is_empty() {
            continue;
        }
        let existing = has_folder
            .query_row([library_id.as_str()], |_| Ok(()))
            .optional()?
            .is_some();
        if existing {
            continue;
        }
        let folder_id = format!("folder-{library_id}");
        insert_folder.execute(params![folder_id, library_id, normalized_path])?;
    }

    let mut select_primary_folders = connection.prepare(
        r#"
        SELECT l.id, lf.path
        FROM libraries l
        LEFT JOIN library_folders lf
          ON lf.id = (
            SELECT inner_lf.id
            FROM library_folders inner_lf
            WHERE inner_lf.library_id = l.id
            ORDER BY inner_lf.position ASC, inner_lf.id ASC
            LIMIT 1
          )
        "#,
    )?;
    let primary_folders = select_primary_folders
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut update_library_path =
        connection.prepare("UPDATE libraries SET path = ?1 WHERE id = ?2")?;
    for (library_id, primary_path) in primary_folders {
        if let Some(primary_path) = primary_path.filter(|path| !path.trim().is_empty()) {
            update_library_path.execute(params![primary_path, library_id])?;
        }
    }

    Ok(())
}

fn ensure_tracks_last_played_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "tracks") {
        return Ok(());
    }

    if !column_exists(connection, "tracks", "last_played_at")? {
        connection.execute_batch("ALTER TABLE tracks ADD COLUMN last_played_at TEXT")?;
    }
    connection.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_tracks_last_played ON tracks(last_played_at)",
    )?;
    Ok(())
}

fn ensure_playback_count_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "tracks") {
        if !column_exists(connection, "tracks", "play_count")? {
            connection.execute_batch(
                "ALTER TABLE tracks ADD COLUMN play_count INTEGER NOT NULL DEFAULT 0",
            )?;
        }
        connection.execute_batch(
            r#"
            UPDATE tracks
            SET play_count = 0
            WHERE play_count IS NULL
            "#,
        )?;
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_tracks_play_count ON tracks(play_count)",
        )?;
    }

    if table_exists(connection, "artists") {
        if !column_exists(connection, "artists", "play_count")? {
            connection.execute_batch(
                "ALTER TABLE artists ADD COLUMN play_count INTEGER NOT NULL DEFAULT 0",
            )?;
        }
        connection.execute_batch(
            r#"
            UPDATE artists
            SET play_count = 0
            WHERE play_count IS NULL
            "#,
        )?;
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_artists_play_count ON artists(play_count)",
        )?;
    }

    Ok(())
}

/// Adds the browse/lookup indexes that back the correlated-subquery hot paths.
///
/// `albums.artist_id` is the important one: `list_artists` (and the
/// artists-with-albums counts used by home genre stats and the compilation
/// filter) correlate on it, so without an index every artist row triggers a
/// full scan of `albums`. The remaining four cover FK lookups that are cheap
/// today only because their tables are still small.
fn ensure_browse_performance_indexes(connection: &Connection) -> Result<(), rusqlite::Error> {
    // Guarded by column_exists: some legacy migration-chain fixtures predate
    // albums.artist_id. DBs created via initialize_schema always have it.
    if table_exists(connection, "albums") && column_exists(connection, "albums", "artist_id")? {
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_albums_artist_id ON albums(artist_id)",
        )?;
    }

    if table_exists(connection, "playlist_tracks")
        && column_exists(connection, "playlist_tracks", "track_id")?
    {
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_playlist_tracks_track ON playlist_tracks(track_id)",
        )?;
    }

    if table_exists(connection, "track_ratings")
        && column_exists(connection, "track_ratings", "track_id")?
    {
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_track_ratings_track ON track_ratings(track_id)",
        )?;
    }

    if table_exists(connection, "play_history")
        && column_exists(connection, "play_history", "track_id")?
    {
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_play_history_track ON play_history(track_id)",
        )?;
    }

    if table_exists(connection, "crossfade_overrides")
        && column_exists(connection, "crossfade_overrides", "entity_type")?
        && column_exists(connection, "crossfade_overrides", "entity_id")?
    {
        // upsert_crossfade_override deletes before inserting, so one row per
        // (entity_type, entity_id) is the intended invariant. Legacy DBs could
        // still carry duplicates, so collapse them before enforcing it.
        connection.execute_batch(
            r#"
            DELETE FROM crossfade_overrides
            WHERE rowid NOT IN (
              SELECT MIN(rowid) FROM crossfade_overrides GROUP BY entity_type, entity_id
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_crossfade_overrides_entity
              ON crossfade_overrides(entity_type, entity_id);
            "#,
        )?;
    }

    Ok(())
}

fn ensure_music_ratings_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "users") {
        return Ok(());
    }

    if table_exists(connection, "albums") {
        connection.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS album_ratings (
              user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
              album_id TEXT NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
              rating REAL NOT NULL CHECK(rating >= 0.5 AND rating <= 5 AND rating * 2 = CAST(rating * 2 AS INTEGER)),
              updated_at TEXT NOT NULL DEFAULT (datetime('now')),
              PRIMARY KEY (user_id, album_id)
            )
            "#,
        )?;
    }

    if table_exists(connection, "tracks") {
        connection.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS track_ratings (
              user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
              track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
              rating REAL NOT NULL CHECK(rating >= 0.5 AND rating <= 5 AND rating * 2 = CAST(rating * 2 AS INTEGER)),
              updated_at TEXT NOT NULL DEFAULT (datetime('now')),
              PRIMARY KEY (user_id, track_id)
            )
            "#,
        )?;
    }

    Ok(())
}

fn ensure_crossfade_overrides_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS crossfade_overrides (
          id TEXT PRIMARY KEY,
          entity_type TEXT NOT NULL CHECK(entity_type IN ('album','playlist','autodj')),
          entity_id TEXT NOT NULL,
          mode TEXT NOT NULL CHECK(mode IN ('off','zerogap','crossfade')),
          duration INTEGER NOT NULL DEFAULT 2
        )
        "#,
    )?;
    Ok(())
}

fn ensure_track_waveforms_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "tracks") {
        return Ok(());
    }

    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS track_waveforms (
          track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
          sample_count INTEGER NOT NULL DEFAULT 0,
          duration_seconds REAL,
          waveform_json TEXT NOT NULL,
          version INTEGER NOT NULL DEFAULT 1,
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_track_waveforms_updated_at ON track_waveforms(updated_at);
        "#,
    )?;
    Ok(())
}

fn ensure_lyrics_cache_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "tracks") {
        return Ok(());
    }

    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS lyrics_cache (
          track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
          artist TEXT NOT NULL,
          title TEXT NOT NULL,
          lyrics TEXT NOT NULL,
          synced_lyrics TEXT,
          source TEXT NOT NULL DEFAULT 'lrclib',
          fetched_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_lyrics_cache_artist_title
          ON lyrics_cache(LOWER(TRIM(artist)), LOWER(TRIM(title)));
        "#,
    )?;

    if !column_exists(connection, "lyrics_cache", "synced_lyrics")? {
        connection.execute_batch("ALTER TABLE lyrics_cache ADD COLUMN synced_lyrics TEXT")?;
    }

    Ok(())
}

fn ensure_play_history_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !(table_exists(connection, "users") && table_exists(connection, "tracks")) {
        return Ok(());
    }

    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS play_history (
          id TEXT PRIMARY KEY,
          user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
          played_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_play_history_user ON play_history(user_id, played_at DESC);
        "#,
    )?;
    Ok(())
}

fn remove_video_support_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    connection.execute_batch(
        r#"
        DROP TABLE IF EXISTS movie_ratings;
        DROP TABLE IF EXISTS show_ratings;
        DROP TABLE IF EXISTS video_artwork_assets;
        DROP TABLE IF EXISTS video_reviews;
        DROP TABLE IF EXISTS video_people;
        DROP TABLE IF EXISTS metadata_matches;
        DROP TABLE IF EXISTS video_playback_progress;
        DROP TABLE IF EXISTS audio_streams;
        DROP TABLE IF EXISTS subtitle_tracks;
        DROP TABLE IF EXISTS media_files;
        DROP TABLE IF EXISTS episodes;
        DROP TABLE IF EXISTS seasons;
        DROP TABLE IF EXISTS shows_fts;
        DROP TABLE IF EXISTS shows;
        DROP TABLE IF EXISTS movies_fts;
        DROP TABLE IF EXISTS movies;
        "#,
    )?;

    if table_exists(connection, "post_scan_jobs") {
        connection.execute_batch(
            r#"
            DELETE FROM post_scan_jobs
            WHERE job_type IN (
              'sync_video_metadata',
              'sync_video_title_metadata',
              'warm_video_filmography',
              'cache_video_filmography_artwork'
            );
            "#,
        )?;
    }
    if table_exists(connection, "libraries")
        && column_exists(connection, "libraries", "library_type")?
    {
        connection.execute(
            "DELETE FROM libraries WHERE library_type IN ('movies', 'tv')",
            [],
        )?;
    }
    if table_exists(connection, "scan_jobs") && table_exists(connection, "libraries") {
        connection.execute_batch(
            "DELETE FROM scan_jobs WHERE library_id NOT IN (SELECT id FROM libraries)",
        )?;
    }
    if table_exists(connection, "scan_schedules") && table_exists(connection, "libraries") {
        connection.execute_batch(
            "DELETE FROM scan_schedules WHERE library_id NOT IN (SELECT id FROM libraries)",
        )?;
    }
    if table_exists(connection, "post_scan_jobs") && table_exists(connection, "libraries") {
        connection.execute_batch(
            "DELETE FROM post_scan_jobs WHERE library_id NOT IN (SELECT id FROM libraries)",
        )?;
    }
    if table_exists(connection, "settings") {
        connection.execute_batch(
            r#"
            DELETE FROM settings
            WHERE key IN (
              'tmdbApiKey',
              'dlnaMediaTypes',
              'dlnaVideoTranscoding',
              'dlnaForceVideoTranscode'
            );
            "#,
        )?;
    }

    rebuild_music_only_stats_cache_table(connection)?;
    Ok(())
}

fn ensure_library_last_scan_column(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "libraries") {
        return Ok(());
    }
    if !column_exists(connection, "libraries", "last_scan")? {
        connection.execute_batch("ALTER TABLE libraries ADD COLUMN last_scan TEXT")?;
    }
    Ok(())
}

fn rebuild_music_only_stats_cache_table(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "stats_cache") {
        return Ok(());
    }

    connection.execute_batch(
        r#"
        CREATE TABLE stats_cache_music_only (
          id TEXT PRIMARY KEY,
          total_tracks INTEGER NOT NULL DEFAULT 0,
          total_artists INTEGER NOT NULL DEFAULT 0,
          total_albums INTEGER NOT NULL DEFAULT 0,
          total_libraries INTEGER NOT NULL DEFAULT 0,
          total_hours REAL NOT NULL DEFAULT 0,
          total_gb REAL NOT NULL DEFAULT 0,
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        INSERT INTO stats_cache_music_only(
          id, total_tracks, total_artists, total_albums,
          total_libraries, total_hours, total_gb, updated_at
        )
        SELECT
          id,
          COALESCE(total_tracks, 0),
          COALESCE(total_artists, 0),
          COALESCE(total_albums, 0),
          COALESCE(total_libraries, 0),
          COALESCE(total_hours, 0),
          COALESCE(total_gb, 0),
          COALESCE(NULLIF(updated_at, ''), datetime('now'))
        FROM stats_cache;
        DROP TABLE stats_cache;
        ALTER TABLE stats_cache_music_only RENAME TO stats_cache;
        "#,
    )?;
    Ok(())
}

/// Documents the Refresh Denormalized Counts public API surface.
pub fn refresh_denormalized_counts(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "artists") && table_exists(connection, "tracks") {
        connection.execute_batch(
            r#"
            UPDATE artists SET
              track_count = (SELECT COUNT(*) FROM tracks WHERE artist_id = artists.id),
              album_count = (
                SELECT COUNT(DISTINCT album_id)
                FROM tracks
                WHERE artist_id = artists.id
                  AND album_id IS NOT NULL
              )
            "#,
        )?;
    }

    if table_exists(connection, "albums") && table_exists(connection, "tracks") {
        // An album's count and length leave out duplicate copies (decision E15).
        let not_a_copy = if column_exists(connection, "tracks", "copy_of")? {
            "AND (t.copy_of IS NULL OR NOT EXISTS (
                   SELECT 1 FROM tracks p WHERE p.id = t.copy_of AND p.album_id = t.album_id))"
        } else {
            ""
        };
        connection.execute_batch(&format!(
            r#"
            UPDATE albums SET
              track_count = (SELECT COUNT(*) FROM tracks t WHERE t.album_id = albums.id {not_a_copy}),
              total_duration_sec = (
                SELECT COALESCE(SUM(t.duration), 0)
                FROM tracks t
                WHERE t.album_id = albums.id {not_a_copy}
              )
            "#
        ))?;

        // The scanner only ever wrote year/genre onto tracks, so every album row
        // kept a NULL year and browse could not sort by it. Derive both from the
        // album's own tracks: the earliest tagged year (remasters and reissues
        // often carry a later year on individual tracks, and the original release
        // year is what browse should sort by) and the most common non-empty genre.
        // Albums whose metadata was edited by hand are locked and left alone.
        if column_exists(connection, "albums", "metadata_locked")? {
            connection.execute_batch(
                r#"
                UPDATE albums SET
                  year = COALESCE(
                    (
                      SELECT MIN(t.year) FROM tracks t
                      WHERE t.album_id = albums.id AND t.year IS NOT NULL AND t.year > 0
                    ),
                    year
                  ),
                  genre = COALESCE(
                    (
                      SELECT TRIM(t.genre) FROM tracks t
                      WHERE t.album_id = albums.id AND TRIM(COALESCE(t.genre, '')) != ''
                      GROUP BY LOWER(TRIM(t.genre))
                      ORDER BY COUNT(*) DESC, LOWER(TRIM(t.genre)) ASC
                      LIMIT 1
                    ),
                    genre
                  )
                WHERE COALESCE(metadata_locked, 0) = 0
                "#,
            )?;
        }
    }

    Ok(())
}

// Invalidate the persisted singleton after changes to its source data. Triggers
// also cover cascades, scans, and external SQLite writers, not just HTTP handlers.
/// `confidence`, `energy_score_refined`, `feature_size_bytes` and `last_used_at`
/// sit after the large JSON columns, so reading them from the table walks each
/// row's overflow chain (~900 MB on a 60k-track library). These covering
/// indexes let the status/cache aggregate and the confidence lookups skip it.
fn ensure_deep_analysis_covering_indexes(connection: &Connection) -> rusqlite::Result<()> {
    let columns = [
        "confidence",
        "energy_score_refined",
        "feature_size_bytes",
        "created_at",
        "last_used_at",
    ];
    for column in columns {
        if !column_exists(connection, "track_deep_analysis", column)? {
            return Ok(());
        }
    }
    connection.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_track_deep_analysis_confidence
           ON track_deep_analysis(track_id, confidence, energy_score_refined);
         CREATE INDEX IF NOT EXISTS idx_track_deep_analysis_cache_status
           ON track_deep_analysis(feature_size_bytes, created_at, last_used_at);",
    )
}

fn ensure_stats_cache_invalidation(connection: &Connection) -> rusqlite::Result<()> {
    if !["stats_cache", "tracks", "albums", "artists", "libraries"]
        .iter()
        .all(|table| table_exists(connection, table))
    {
        return Ok(());
    }
    connection.execute_batch(
        "CREATE TRIGGER IF NOT EXISTS stats_tracks_insert AFTER INSERT ON tracks
           BEGIN DELETE FROM stats_cache; END;
         CREATE TRIGGER IF NOT EXISTS stats_tracks_delete AFTER DELETE ON tracks
           BEGIN DELETE FROM stats_cache; END;
         CREATE TRIGGER IF NOT EXISTS stats_tracks_update AFTER UPDATE OF duration, file_size, album_id ON tracks
           WHEN OLD.duration IS NOT NEW.duration OR OLD.file_size IS NOT NEW.file_size OR OLD.album_id IS NOT NEW.album_id
           BEGIN DELETE FROM stats_cache; END;
         CREATE TRIGGER IF NOT EXISTS stats_albums_insert AFTER INSERT ON albums
           BEGIN DELETE FROM stats_cache; END;
         CREATE TRIGGER IF NOT EXISTS stats_albums_delete AFTER DELETE ON albums
           BEGIN DELETE FROM stats_cache; END;
         CREATE TRIGGER IF NOT EXISTS stats_albums_update AFTER UPDATE OF artist_id ON albums
           WHEN OLD.artist_id IS NOT NEW.artist_id
           BEGIN DELETE FROM stats_cache; END;
         CREATE TRIGGER IF NOT EXISTS stats_artists_delete AFTER DELETE ON artists
           BEGIN DELETE FROM stats_cache; END;
         CREATE TRIGGER IF NOT EXISTS stats_libraries_insert AFTER INSERT ON libraries
           BEGIN DELETE FROM stats_cache; END;
         CREATE TRIGGER IF NOT EXISTS stats_libraries_delete AFTER DELETE ON libraries
           BEGIN DELETE FROM stats_cache; END;",
    )
}

/// Documents the Refresh Stats Cache public API surface.
pub fn refresh_stats_cache(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "stats_cache") {
        return Ok(());
    }

    let total_tracks = count_rows(connection, "tracks")?;
    // Artists that only appear via tracks on someone else's album (e.g. a track or
    // two on a Various Artists compilation) don't own any release of their own, so
    // they're excluded here to match what Browse shows by default.
    let total_artists = if column_exists(connection, "albums", "artist_id")? {
        count_where(
            connection,
            "artists",
            "EXISTS (SELECT 1 FROM albums al WHERE al.artist_id = artists.id)",
        )?
    } else {
        count_where(connection, "artists", "track_count > 0")?
    };
    let total_albums = count_where(connection, "albums", "track_count > 0")?;
    let total_libraries = count_rows(connection, "libraries")?;
    let total_hours = sum_real(connection, "tracks", "duration")? / 3600.0;
    let total_gb = sum_real(connection, "tracks", "file_size")? / 1_073_741_824.0;

    let stats_cache_id = connection
        .query_row("SELECT id FROM stats_cache LIMIT 1", [], |row| {
            row.get::<_, String>(0)
        })
        .optional()?
        .unwrap_or_else(|| "stats-cache".to_string());

    connection.execute(
        r#"
        INSERT INTO stats_cache(
          id, total_tracks, total_artists, total_albums,
          total_libraries, total_hours, total_gb, updated_at
        )
        VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, datetime('now'))
        ON CONFLICT(id) DO UPDATE SET
          total_tracks = excluded.total_tracks,
          total_artists = excluded.total_artists,
          total_albums = excluded.total_albums,
          total_libraries = excluded.total_libraries,
          total_hours = excluded.total_hours,
          total_gb = excluded.total_gb,
          updated_at = excluded.updated_at
        "#,
        params![
            stats_cache_id,
            total_tracks,
            total_artists,
            total_albums,
            total_libraries,
            total_hours,
            total_gb
        ],
    )?;

    Ok(())
}

#[derive(Debug)]
struct LibraryNameRow {
    id: String,
    name: String,
    path: String,
    primary_path: Option<String>,
}

fn normalize_library_name(name: &str) -> Option<String> {
    let normalized = name.split_whitespace().collect::<Vec<_>>().join(" ");
    (!normalized.is_empty()).then_some(normalized)
}

fn build_unique_library_name(
    base_name: &str,
    used_names: &mut std::collections::HashSet<String>,
) -> String {
    let mut candidate = base_name.to_string();
    let mut suffix = 2_u32;
    while !used_names.insert(candidate.to_lowercase()) {
        candidate = format!("{base_name} {suffix}");
        suffix += 1;
    }
    candidate
}

fn table_exists(connection: &Connection, table_name: &str) -> bool {
    connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1",
            [table_name],
            |_| Ok(()),
        )
        .is_ok()
}

fn column_exists(
    connection: &Connection,
    table_name: &str,
    column_name: &str,
) -> Result<bool, rusqlite::Error> {
    let pragma = format!("PRAGMA table_info({table_name})");
    let mut statement = connection.prepare(&pragma)?;
    let rows = statement.query_map([], |row| row.get::<_, String>(1))?;
    for row in rows {
        if row?.eq_ignore_ascii_case(column_name) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn count_rows(connection: &Connection, table_name: &str) -> Result<i64, rusqlite::Error> {
    if !table_exists(connection, table_name) {
        return Ok(0);
    }
    let sql = format!("SELECT COUNT(*) FROM {table_name}");
    connection.query_row(&sql, [], |row| row.get::<_, i64>(0))
}

fn count_where(
    connection: &Connection,
    table_name: &str,
    where_clause: &str,
) -> Result<i64, rusqlite::Error> {
    if !table_exists(connection, table_name) {
        return Ok(0);
    }
    let sql = format!("SELECT COUNT(*) FROM {table_name} WHERE {where_clause}");
    connection.query_row(&sql, [], |row| row.get::<_, i64>(0))
}

fn sum_real(
    connection: &Connection,
    table_name: &str,
    column_name: &str,
) -> Result<f64, rusqlite::Error> {
    if !(table_exists(connection, table_name)
        && column_exists(connection, table_name, column_name)?)
    {
        return Ok(0.0);
    }
    let sql = format!("SELECT COALESCE(SUM({column_name}), 0) FROM {table_name}");
    connection.query_row(&sql, [], |row| row.get::<_, f64>(0))
}

fn seed_admin_user(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "users") {
        return Ok(());
    }
    let admin_exists: bool = connection
        .query_row(
            "SELECT COUNT(*) FROM users WHERE role = 'admin'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap_or(0)
        > 0;
    if !admin_exists {
        let admin_id = Uuid::now_v7().to_string();
        connection.execute(
            "INSERT OR IGNORE INTO users(id, username, role) VALUES(?1, 'admin', 'admin')",
            [admin_id],
        )?;
    }
    // Assign existing playlists with no owner to the admin user
    if table_exists(connection, "playlists") && column_exists(connection, "playlists", "user_id")? {
        connection.execute_batch(
            r#"UPDATE playlists
               SET user_id = (SELECT id FROM users WHERE role='admin' LIMIT 1)
               WHERE user_id IS NULL"#,
        )?;
    }
    Ok(())
}

fn seed_default_settings(connection: &Connection) -> Result<(), rusqlite::Error> {
    let defaults = [
        ("discogsToken", ""),
        ("spotifyClientId", ""),
        ("spotifyClientSecret", ""),
        ("dlnaEnabled", "false"),
        ("dlnaFriendlyName", "BoogieBox"),
        ("dlnaPort", "8200"),
        ("dlnaMediaMode", "audio"),
        ("waveformGenerateOnMissing", "true"),
        ("waveformBackgroundEnabled", "false"),
        ("waveformBackgroundFrequencyHours", "24"),
        ("waveformBackgroundBatchSize", "100"),
        ("bpmAnalysisEnabled", "true"),
        ("bpmBackgroundEnabled", "false"),
        ("bpmBackgroundFrequencyHours", "24"),
        ("radioTrackTagSync", "full"),
        ("radioKeylessProviders", "true"),
        ("scanDebugLoggingEnabled", "false"),
        ("deepmixDebugLoggingEnabled", "false"),
        ("boogiemixOutputFolder", ""),
        ("boogiemixDeepAnalysisEnabled", "true"),
        ("boogiemixDeepAnalysisBackgroundMode", "off"),
        ("boogiemixDeepAnalysisPauseBackground", "false"),
        ("boogiemixDeepAnalysisModel", "mdx_extra_q"),
        ("boogiemixDebugCandidates", "false"),
    ];

    let mut statement = connection.prepare(
        "INSERT OR IGNORE INTO settings(key, value, updated_at) VALUES(?1, ?2, datetime('now'))",
    )?;
    for (key, value) in defaults {
        statement.execute((key, value))?;
    }
    Ok(())
}

// ── Public auth / user query types ──────────────────────────────────────────

/// Public Login User data shape used by BoogieBox.
#[derive(Debug)]
pub struct LoginUser {
    /// Documents the Id public API surface.
    pub id: String,
    /// Documents the Username public API surface.
    pub username: String,
}

/// Public Auth User Row data shape used by BoogieBox.
#[derive(Debug)]
pub struct AuthUserRow {
    /// Documents the Id public API surface.
    pub id: String,
    /// Documents the Username public API surface.
    pub username: String,
    /// Documents the Role public API surface.
    pub role: String,
    /// Documents the Pin Hash public API surface.
    pub pin_hash: Option<String>,
    /// Documents the Can Manage Libraries public API surface.
    pub can_manage_libraries: bool,
    /// Documents the Can Edit Metadata public API surface.
    pub can_edit_metadata: bool,
}

/// Public Session User data shape used by BoogieBox.
#[derive(Debug)]
pub struct SessionUser {
    /// Documents the User Id public API surface.
    pub user_id: String,
    /// Documents the Username public API surface.
    pub username: String,
    /// Documents the Role public API surface.
    pub role: String,
    /// Documents the Can Manage Libraries public API surface.
    pub can_manage_libraries: bool,
    /// Documents the Can Edit Metadata public API surface.
    pub can_edit_metadata: bool,
}

/// Public Admin User Row data shape used by BoogieBox.
#[derive(Debug)]
pub struct AdminUserRow {
    /// Documents the Id public API surface.
    pub id: String,
    /// Documents the Username public API surface.
    pub username: String,
    /// Documents the Role public API surface.
    pub role: String,
    /// Documents the Has Pin public API surface.
    pub has_pin: bool,
    /// Documents the Can Manage Libraries public API surface.
    pub can_manage_libraries: bool,
    /// Documents the Can Edit Metadata public API surface.
    pub can_edit_metadata: bool,
    /// Documents the Created At public API surface.
    pub created_at: String,
}

// ── Public auth / user query functions ──────────────────────────────────────

/// Documents the List Login Users public API surface.
pub fn list_login_users(conn: &Connection) -> Result<Vec<LoginUser>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT id, username FROM users ORDER BY username ASC")?;
    let rows = stmt.query_map([], |row| {
        Ok(LoginUser {
            id: row.get(0)?,
            username: row.get(1)?,
        })
    })?;
    rows.collect()
}

/// Documents the Get User For Auth public API surface.
pub fn get_user_for_auth(
    conn: &Connection,
    user_id: &str,
) -> Result<Option<AuthUserRow>, rusqlite::Error> {
    conn.query_row(
        r#"SELECT id, username, role, pin_hash,
                  COALESCE(can_manage_libraries, 0), COALESCE(can_edit_metadata, 0)
           FROM users WHERE id = ?1"#,
        [user_id],
        |row| {
            Ok(AuthUserRow {
                id: row.get(0)?,
                username: row.get(1)?,
                role: row.get(2)?,
                pin_hash: row.get(3)?,
                can_manage_libraries: row.get::<_, i64>(4)? != 0,
                can_edit_metadata: row.get::<_, i64>(5)? != 0,
            })
        },
    )
    .optional()
}

/// Documents the Create Session public API surface.
pub fn create_session(
    conn: &Connection,
    token: &str,
    user_id: &str,
    expires_at: &str,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO sessions(token, user_id, expires_at) VALUES(?1, ?2, ?3)",
        params![token, user_id, expires_at],
    )?;
    Ok(())
}

/// Documents the Get Session User public API surface.
pub fn get_session_user(
    conn: &Connection,
    token: &str,
) -> Result<Option<SessionUser>, rusqlite::Error> {
    conn.query_row(
        r#"SELECT s.user_id, u.username, u.role,
                  COALESCE(u.can_manage_libraries, 0), COALESCE(u.can_edit_metadata, 0)
           FROM sessions s
           JOIN users u ON u.id = s.user_id
           WHERE s.token = ?1 AND s.expires_at > datetime('now')"#,
        [token],
        |row| {
            Ok(SessionUser {
                user_id: row.get(0)?,
                username: row.get(1)?,
                role: row.get(2)?,
                can_manage_libraries: row.get::<_, i64>(3)? != 0,
                can_edit_metadata: row.get::<_, i64>(4)? != 0,
            })
        },
    )
    .optional()
}

/// Documents the Delete Session public API surface.
pub fn delete_session(conn: &Connection, token: &str) -> Result<(), rusqlite::Error> {
    conn.execute("DELETE FROM sessions WHERE token = ?1", [token])?;
    Ok(())
}

/// Documents the Delete Expired Sessions For User public API surface.
pub fn delete_expired_sessions_for_user(
    conn: &Connection,
    user_id: &str,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "DELETE FROM sessions WHERE user_id = ?1 AND expires_at <= datetime('now')",
        [user_id],
    )?;
    Ok(())
}

/// Documents the List Admin Users public API surface.
pub fn list_admin_users(conn: &Connection) -> Result<Vec<AdminUserRow>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        r#"SELECT id, username, role,
                  CASE WHEN pin_hash IS NOT NULL THEN 1 ELSE 0 END AS has_pin,
                  COALESCE(can_manage_libraries, 0), COALESCE(can_edit_metadata, 0), created_at
           FROM users
           ORDER BY role DESC, username ASC"#,
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(AdminUserRow {
            id: row.get(0)?,
            username: row.get(1)?,
            role: row.get(2)?,
            has_pin: row.get::<_, i64>(3)? != 0,
            can_manage_libraries: row.get::<_, i64>(4)? != 0,
            can_edit_metadata: row.get::<_, i64>(5)? != 0,
            created_at: row.get(6)?,
        })
    })?;
    rows.collect()
}

/// Documents the Create User public API surface.
pub fn create_user(
    conn: &Connection,
    id: &str,
    username: &str,
    role: &str,
    pin_hash: Option<&str>,
    can_manage_libraries: bool,
    can_edit_metadata: bool,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        "INSERT INTO users(id, username, role, pin_hash, can_manage_libraries, can_edit_metadata) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, username, role, pin_hash, can_manage_libraries as i64, can_edit_metadata as i64],
    )?;
    Ok(())
}

/// Documents the Update User Permissions public API surface.
pub fn update_user_permissions(
    conn: &Connection,
    user_id: &str,
    can_manage_libraries: bool,
    can_edit_metadata: bool,
) -> Result<bool, rusqlite::Error> {
    let changed = conn.execute(
        "UPDATE users SET can_manage_libraries = ?1, can_edit_metadata = ?2 WHERE id = ?3",
        params![
            can_manage_libraries as i64,
            can_edit_metadata as i64,
            user_id
        ],
    )?;
    Ok(changed > 0)
}

/// Documents the Update User Pin public API surface.
pub fn update_user_pin(
    conn: &Connection,
    user_id: &str,
    pin_hash: Option<&str>,
) -> Result<bool, rusqlite::Error> {
    let changed = conn.execute(
        "UPDATE users SET pin_hash = ?1 WHERE id = ?2",
        params![pin_hash, user_id],
    )?;
    Ok(changed > 0)
}

/// Documents the Delete User By Id public API surface.
pub fn delete_user_by_id(conn: &Connection, user_id: &str) -> Result<bool, rusqlite::Error> {
    let changed = conn.execute("DELETE FROM users WHERE id = ?1", [user_id])?;
    Ok(changed > 0)
}

/// Documents the Count Admin Users public API surface.
pub fn count_admin_users(conn: &Connection) -> Result<u64, rusqlite::Error> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM users WHERE role = 'admin'",
        [],
        |row| row.get(0),
    )?;
    Ok(count as u64)
}

/// Documents the Get All Settings public API surface.
pub fn get_all_settings(conn: &Connection) -> Result<HashMap<String, String>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut map = HashMap::new();
    for row in rows {
        let (k, v) = row?;
        map.insert(k, v);
    }
    Ok(map)
}

/// Documents the Get Settings By Keys public API surface.
pub fn get_settings_by_keys(
    conn: &Connection,
    keys: &[&str],
) -> Result<HashMap<String, String>, rusqlite::Error> {
    let mut map = HashMap::new();
    for &key in keys {
        let val: Option<String> = conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        if let Some(v) = val {
            map.insert(key.to_string(), v);
        }
    }
    Ok(map)
}

/// Documents the Upsert Setting public API surface.
pub fn upsert_setting(conn: &Connection, key: &str, value: &str) -> Result<(), rusqlite::Error> {
    conn.execute(
        r#"INSERT INTO settings(key, value, updated_at) VALUES(?1, ?2, datetime('now'))
           ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at"#,
        params![key, value],
    )?;
    Ok(())
}

/// Documents the Get User Settings public API surface.
pub fn get_user_settings(
    conn: &Connection,
    user_id: &str,
) -> Result<HashMap<String, String>, rusqlite::Error> {
    let mut stmt = conn.prepare("SELECT key, value FROM user_settings WHERE user_id = ?1")?;
    let rows = stmt.query_map([user_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut map = HashMap::new();
    for row in rows {
        let (k, v) = row?;
        map.insert(k, v);
    }
    Ok(map)
}

/// Documents the Upsert User Setting public API surface.
pub fn upsert_user_setting(
    conn: &Connection,
    user_id: &str,
    key: &str,
    value: &str,
) -> Result<(), rusqlite::Error> {
    conn.execute(
        r#"INSERT INTO user_settings(user_id, key, value, updated_at) VALUES(?1, ?2, ?3, datetime('now'))
           ON CONFLICT(user_id, key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at"#,
        params![user_id, key, value],
    )?;
    Ok(())
}

/// Forces `hideCompilationOnlyArtists` to `"true"` for every existing user row, and inserts it
/// for any user missing the key. Compilation-only artist browsing is retired front-end-side, so
/// this is re-applied on every server startup rather than as a one-time migration, in case a
/// stale client or direct API call ever manages to flip it back off.
pub fn force_hide_compilation_only_artists_for_all_users(
    conn: &Connection,
) -> Result<usize, rusqlite::Error> {
    // `WHERE true` is required: without it SQLite parses `ON CONFLICT` as a join constraint.
    conn.execute(
        r#"INSERT INTO user_settings(user_id, key, value, updated_at)
           SELECT id, 'hideCompilationOnlyArtists', 'true', datetime('now') FROM users WHERE true
           ON CONFLICT(user_id, key) DO UPDATE SET value = 'true', updated_at = excluded.updated_at
           WHERE user_settings.value != 'true'"#,
        [],
    )
}

fn ensure_provider_usage_and_art_tables(connection: &Connection) -> Result<(), rusqlite::Error> {
    // Fix provider_usage_stats if it has the old bootstrap schema (has column 'action').
    // The correct schema uses a composite PK of (provider, entity_type, usage_type) with a count.
    let has_old_schema = column_exists(connection, "provider_usage_stats", "action")?;
    if has_old_schema {
        connection.execute_batch("DROP TABLE IF EXISTS provider_usage_stats;")?;
    }

    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS provider_usage_stats (
          provider TEXT NOT NULL,
          entity_type TEXT NOT NULL,
          usage_type TEXT NOT NULL,
          count INTEGER NOT NULL DEFAULT 1,
          last_used_at TEXT NOT NULL DEFAULT (datetime('now')),
          PRIMARY KEY(provider, entity_type, usage_type)
        );
        CREATE INDEX IF NOT EXISTS idx_provider_usage_last_used
          ON provider_usage_stats(last_used_at DESC);

        CREATE TABLE IF NOT EXISTS lastfm_cache (
          cache_key TEXT PRIMARY KEY,
          data TEXT NOT NULL,
          fetched_at TEXT NOT NULL DEFAULT (datetime('now')),
          expires_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_lastfm_cache_expires
          ON lastfm_cache(expires_at);

        CREATE TABLE IF NOT EXISTS artist_styles (
          artist_id TEXT NOT NULL,
          style TEXT NOT NULL COLLATE NOCASE,
          updated_at TEXT NOT NULL DEFAULT (datetime('now')),
          PRIMARY KEY (artist_id, style)
        );
        CREATE INDEX IF NOT EXISTS idx_artist_styles_style
          ON artist_styles(style);
        CREATE INDEX IF NOT EXISTS idx_artist_styles_updated
          ON artist_styles(updated_at);
        "#,
    )?;
    Ok(())
}

/// Scan safety (F09-0): how many missing tracks the last scan kept, and why.
/// Auto DJ left the UI (smart playlists replace it), so its crossfade overrides can no longer be set or used.
fn remove_auto_dj_crossfade_overrides(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "crossfade_overrides") {
        connection.execute(
            "DELETE FROM crossfade_overrides WHERE entity_type = 'autodj'",
            [],
        )?;
    }
    Ok(())
}

/// Failure count per deep-analysis job, so the background sweep can stop
/// re-queueing a file that never analyses.
/// `artists.genres` was added to the body of `ensure_artist_external_identity_schema` after that migration
/// had already run on existing databases, so only databases created later have it. Without it every EQ
/// profile lookup fails.
fn ensure_artists_genres_column(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "artists") && !column_exists(connection, "artists", "genres")? {
        connection.execute_batch("ALTER TABLE artists ADD COLUMN genres TEXT")?;
    }
    Ok(())
}

/// Source bit depth (lossless formats only; the native desktop engine picks its output container from it).
fn ensure_track_bits_per_sample_column(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "tracks")
        && !column_exists(connection, "tracks", "bits_per_sample")?
    {
        connection.execute_batch("ALTER TABLE tracks ADD COLUMN bits_per_sample INTEGER")?;
    }
    Ok(())
}

/// MusicBrainz ids from file tags: the recording per track, the release group and release per album (the artist's
/// id has its own column already). Filled by the next scan.
fn ensure_musicbrainz_id_columns(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "tracks")
        && !column_exists(connection, "tracks", "musicbrainz_recording_id")?
    {
        connection.execute_batch(
            "ALTER TABLE tracks ADD COLUMN musicbrainz_recording_id TEXT;
             CREATE INDEX IF NOT EXISTS idx_tracks_musicbrainz_recording_id
               ON tracks(musicbrainz_recording_id) WHERE musicbrainz_recording_id IS NOT NULL;",
        )?;
    }
    if table_exists(connection, "albums") {
        for column in ["musicbrainz_release_group_id", "musicbrainz_release_id"] {
            if !column_exists(connection, "albums", column)? {
                connection
                    .execute_batch(&format!("ALTER TABLE albums ADD COLUMN {column} TEXT"))?;
            }
        }
        connection.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_albums_musicbrainz_release_group_id
               ON albums(musicbrainz_release_group_id) WHERE musicbrainz_release_group_id IS NOT NULL;",
        )?;
    }
    Ok(())
}

fn ensure_deep_analysis_attempts_column(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "deep_analysis_jobs")
        && !column_exists(connection, "deep_analysis_jobs", "attempts")?
    {
        connection.execute_batch(
            "ALTER TABLE deep_analysis_jobs ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    Ok(())
}

fn ensure_library_missing_kept_columns(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "libraries") {
        return Ok(());
    }
    for (column, definition) in [
        ("missing_kept", "INTEGER NOT NULL DEFAULT 0"),
        ("missing_kept_reason", "TEXT"),
    ] {
        if !column_exists(connection, "libraries", column)? {
            connection.execute_batch(&format!(
                "ALTER TABLE libraries ADD COLUMN {column} {definition}"
            ))?;
        }
    }
    Ok(())
}

fn ensure_job_schedule_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "scan_jobs") {
        for (column, definition) in [
            ("started_at", "TEXT"),
            ("finished_at", "TEXT"),
            ("files_found", "INTEGER DEFAULT 0"),
            ("files_scanned", "INTEGER DEFAULT 0"),
            ("errors", "INTEGER DEFAULT 0"),
            ("error_log", "TEXT"),
        ] {
            if !column_exists(connection, "scan_jobs", column)? {
                connection.execute_batch(&format!(
                    "ALTER TABLE scan_jobs ADD COLUMN {column} {definition}"
                ))?;
            }
        }
    }

    if table_exists(connection, "post_scan_jobs") {
        for (column, definition) in [
            ("payload", "TEXT"),
            ("started_at", "TEXT"),
            ("heartbeat_at", "TEXT"),
            ("finished_at", "TEXT"),
            ("error_log", "TEXT"),
        ] {
            if !column_exists(connection, "post_scan_jobs", column)? {
                connection.execute_batch(&format!(
                    "ALTER TABLE post_scan_jobs ADD COLUMN {column} {definition}"
                ))?;
            }
        }
    }

    if table_exists(connection, "scan_schedules") {
        if !column_exists(connection, "scan_schedules", "frequency_hours")? {
            connection
                .execute_batch("ALTER TABLE scan_schedules ADD COLUMN frequency_hours REAL")?;
            if column_exists(connection, "scan_schedules", "interval_hours")? {
                connection.execute_batch(
                    "UPDATE scan_schedules
                     SET frequency_hours = COALESCE(interval_hours, 24)
                     WHERE frequency_hours IS NULL",
                )?;
            }
            connection.execute_batch(
                "UPDATE scan_schedules
                 SET frequency_hours = 24
                 WHERE frequency_hours IS NULL OR frequency_hours < 0.5",
            )?;
        }
        if !column_exists(connection, "scan_schedules", "last_run")? {
            connection.execute_batch("ALTER TABLE scan_schedules ADD COLUMN last_run TEXT")?;
        }
        if !column_exists(connection, "scan_schedules", "next_run")? {
            connection.execute_batch("ALTER TABLE scan_schedules ADD COLUMN next_run TEXT")?;
        }
        connection.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_scan_schedules_library_unique
               ON scan_schedules(library_id);
             CREATE INDEX IF NOT EXISTS idx_schedules_next ON scan_schedules(next_run);
             CREATE INDEX IF NOT EXISTS idx_scan_jobs_lib ON scan_jobs(library_id);
             CREATE INDEX IF NOT EXISTS idx_post_scan_jobs_status ON post_scan_jobs(status, id);
             CREATE INDEX IF NOT EXISTS idx_post_scan_jobs_library ON post_scan_jobs(library_id, job_type);",
        )?;
    }

    Ok(())
}

fn ensure_track_scan_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "tracks") {
        return Ok(());
    }
    for (column, definition) in [
        ("library_id", "TEXT"),
        ("artist_id", "TEXT"),
        ("album_id", "TEXT"),
        ("title", "TEXT NOT NULL DEFAULT ''"),
        ("file_name", "TEXT NOT NULL DEFAULT ''"),
        ("file_path", "TEXT"),
        ("file_size", "INTEGER NOT NULL DEFAULT 0"),
        ("album_artist", "TEXT NOT NULL DEFAULT ''"),
        ("genre", "TEXT NOT NULL DEFAULT ''"),
        ("composer", "TEXT NOT NULL DEFAULT ''"),
        ("duration", "REAL NOT NULL DEFAULT 0"),
        ("format", "TEXT"),
        ("bitrate", "INTEGER"),
        ("sample_rate", "INTEGER"),
        ("channels", "INTEGER"),
        ("track_number", "INTEGER"),
        ("disc_number", "INTEGER"),
        ("year", "INTEGER"),
        ("comment", "TEXT"),
        ("bpm", "INTEGER"),
        ("bpm_detected", "REAL"),
        ("bpm_source", "TEXT"),
        ("bpm_confidence", "REAL"),
        ("bpm_analyzed_at", "TEXT"),
    ] {
        if !column_exists(connection, "tracks", column)? {
            connection.execute_batch(&format!(
                "ALTER TABLE tracks ADD COLUMN {column} {definition}"
            ))?;
        }
    }
    if column_exists(connection, "tracks", "file_path")? {
        connection.execute_batch(
            r#"
            UPDATE tracks
            SET file_path = 'legacy:' || CAST(id AS TEXT)
            WHERE file_path IS NULL OR TRIM(file_path) = '';
            "#,
        )?;
    }
    connection.execute_batch(
        r#"
        UPDATE tracks
        SET file_name = file_path
        WHERE file_name IS NULL OR TRIM(file_name) = '';
        CREATE INDEX IF NOT EXISTS idx_tracks_title ON tracks(title);
        "#,
    )?;
    if column_exists(connection, "tracks", "file_path")? {
        connection.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_tracks_file_path_unique ON tracks(file_path)",
        )?;
    }
    if column_exists(connection, "tracks", "library_id")? {
        connection
            .execute_batch("CREATE INDEX IF NOT EXISTS idx_tracks_library ON tracks(library_id)")?;
    }
    if column_exists(connection, "tracks", "artist_id")? {
        connection
            .execute_batch("CREATE INDEX IF NOT EXISTS idx_tracks_artist ON tracks(artist_id)")?;
    }
    if column_exists(connection, "tracks", "album_id")? {
        connection
            .execute_batch("CREATE INDEX IF NOT EXISTS idx_tracks_album ON tracks(album_id)")?;
    }
    if column_exists(connection, "tracks", "genre")? {
        connection.execute_batch("CREATE INDEX IF NOT EXISTS idx_tracks_genre ON tracks(genre)")?;
    }
    if column_exists(connection, "tracks", "year")? {
        connection.execute_batch("CREATE INDEX IF NOT EXISTS idx_tracks_year ON tracks(year)")?;
    }
    Ok(())
}

fn ensure_boogiemix_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    // Repair mix_jobs columns that older Node DBs may be missing
    if table_exists(connection, "mix_jobs") {
        for (col, def) in [
            ("mix_style", "TEXT NOT NULL DEFAULT 'club_blend'"),
            ("mix_quality", "TEXT NOT NULL DEFAULT 'standard'"),
            ("mix_strategy", "TEXT"),
            ("planner_provider", "TEXT"),
            ("used_deep_analysis", "INTEGER NOT NULL DEFAULT 0"),
            ("deep_analysis_status", "TEXT"),
            ("cancel_requested", "INTEGER NOT NULL DEFAULT 0"),
        ] {
            if !column_exists(connection, "mix_jobs", col)? {
                connection
                    .execute_batch(&format!("ALTER TABLE mix_jobs ADD COLUMN {col} {def}"))?;
            }
        }
        connection.execute_batch(
            "UPDATE mix_jobs SET mix_style='club_blend'
             WHERE mix_style IS NULL OR TRIM(mix_style)='';
             UPDATE mix_jobs SET mix_quality='standard'
             WHERE mix_quality IS NULL OR TRIM(mix_quality)='';",
        )?;
    }
    // Repair track_mix_analysis columns
    if table_exists(connection, "track_mix_analysis") {
        for (col, def) in [
            ("key_estimate", "TEXT"),
            ("beat_grid_sec", "REAL"),
            ("phrase_bars", "INTEGER"),
        ] {
            if !column_exists(connection, "track_mix_analysis", col)? {
                connection.execute_batch(&format!(
                    "ALTER TABLE track_mix_analysis ADD COLUMN {col} {def}"
                ))?;
            }
        }
    }
    Ok(())
}

/// Adds `mix_jobs.order_mode` for databases created before BoogieMix's
/// playlist-order mode existed. Split out from `ensure_boogiemix_schema`
/// (tracked migration id `2026-05-24-boogiemix-schema`) because that
/// migration id has already run — and is tracked as done — on every
/// pre-existing database, so editing its body has no effect there; only a
/// new migration id actually re-runs on those databases.
fn ensure_boogiemix_order_mode_column(connection: &Connection) -> Result<(), rusqlite::Error> {
    if table_exists(connection, "mix_jobs") && !column_exists(connection, "mix_jobs", "order_mode")?
    {
        connection.execute_batch(
            "ALTER TABLE mix_jobs ADD COLUMN order_mode TEXT NOT NULL DEFAULT 'style';
             UPDATE mix_jobs SET order_mode='style'
             WHERE order_mode IS NULL OR TRIM(order_mode)='';",
        )?;
    }
    Ok(())
}

/// Rebuilds `mix_jobs`/`mix_outputs` so `playlist_id` is `ON DELETE SET NULL`
/// instead of `CASCADE` (mixes must survive their source playlist being
/// deleted), and adds `mix_outputs.name`/`cover_album_ids`/
/// `source_playlist_name`. Split into a new migration id rather than
/// editing `ensure_boogiemix_schema`'s body — that migration id has already
/// run on every pre-existing database, so only a new id reaches them.
fn ensure_mix_outputs_named_and_survives_playlist_deletion(
    connection: &Connection,
) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "mix_jobs") || !table_exists(connection, "mix_outputs") {
        return Ok(());
    }

    connection.execute_batch(
        r#"
        PRAGMA foreign_keys = OFF;

        CREATE TABLE mix_jobs_migrated (
          id                   TEXT PRIMARY KEY,
          playlist_id          TEXT REFERENCES playlists(id) ON DELETE SET NULL,
          user_id              TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          status               TEXT NOT NULL DEFAULT 'pending',
          progress_percent     INTEGER NOT NULL DEFAULT 0,
          current_step         TEXT NOT NULL DEFAULT 'queued',
          last_message         TEXT,
          default_crossfade_sec INTEGER NOT NULL DEFAULT 8,
          mix_style            TEXT NOT NULL DEFAULT 'club_blend',
          mix_quality          TEXT NOT NULL DEFAULT 'standard',
          order_mode           TEXT NOT NULL DEFAULT 'style',
          mix_strategy         TEXT,
          planner_provider     TEXT,
          used_deep_analysis   INTEGER NOT NULL DEFAULT 0,
          deep_analysis_status TEXT,
          cancel_requested     INTEGER NOT NULL DEFAULT 0,
          output_id            TEXT,
          requested_name       TEXT,
          started_at           TEXT,
          finished_at          TEXT,
          created_at           TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at           TEXT NOT NULL DEFAULT (datetime('now'))
        );
        INSERT INTO mix_jobs_migrated(
          id, playlist_id, user_id, status, progress_percent, current_step, last_message,
          default_crossfade_sec, mix_style, mix_quality, order_mode, mix_strategy,
          planner_provider, used_deep_analysis, deep_analysis_status, cancel_requested,
          output_id, started_at, finished_at, created_at, updated_at
        )
        SELECT
          id, playlist_id, user_id, status, progress_percent, current_step, last_message,
          default_crossfade_sec, mix_style, mix_quality, order_mode, mix_strategy,
          planner_provider, used_deep_analysis, deep_analysis_status, cancel_requested,
          output_id, started_at, finished_at, created_at, updated_at
        FROM mix_jobs;
        DROP TABLE mix_jobs;
        ALTER TABLE mix_jobs_migrated RENAME TO mix_jobs;
        CREATE INDEX IF NOT EXISTS idx_mix_jobs_playlist
          ON mix_jobs(playlist_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_mix_jobs_user
          ON mix_jobs(user_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_mix_jobs_status
          ON mix_jobs(status, created_at);

        CREATE TABLE mix_outputs_migrated (
          id                   TEXT PRIMARY KEY,
          job_id               TEXT NOT NULL UNIQUE REFERENCES mix_jobs(id) ON DELETE CASCADE,
          playlist_id          TEXT REFERENCES playlists(id) ON DELETE SET NULL,
          user_id              TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
          file_path            TEXT NOT NULL,
          file_name            TEXT NOT NULL,
          name                 TEXT NOT NULL DEFAULT '',
          cover_album_ids      TEXT,
          source_playlist_name TEXT NOT NULL DEFAULT '',
          duration_sec         REAL NOT NULL DEFAULT 0,
          file_size_bytes      INTEGER NOT NULL DEFAULT 0,
          format                TEXT NOT NULL DEFAULT 'mp3',
          created_at           TEXT NOT NULL DEFAULT (datetime('now'))
        );
        INSERT INTO mix_outputs_migrated(
          id, job_id, playlist_id, user_id, file_path, file_name, name, cover_album_ids,
          source_playlist_name, duration_sec, file_size_bytes, format, created_at
        )
        SELECT
          mo.id, mo.job_id, mo.playlist_id, mo.user_id, mo.file_path, mo.file_name,
          CASE
            WHEN mo.file_name LIKE '%.' || mo.format
              THEN substr(mo.file_name, 1, length(mo.file_name) - length(mo.format) - 1)
            ELSE mo.file_name
          END,
          NULL,
          COALESCE((SELECT p.name FROM playlists p WHERE p.id = mo.playlist_id), ''),
          mo.duration_sec, mo.file_size_bytes, mo.format, mo.created_at
        FROM mix_outputs mo;
        DROP TABLE mix_outputs;
        ALTER TABLE mix_outputs_migrated RENAME TO mix_outputs;
        CREATE INDEX IF NOT EXISTS idx_mix_outputs_playlist
          ON mix_outputs(playlist_id, created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_mix_outputs_user
          ON mix_outputs(user_id, created_at DESC);

        PRAGMA foreign_keys = ON;
        "#,
    )
}

/// Creates `mix_output_tracks` (wip/boogiemix-story-timeline-plan.md §4.1) —
/// one row per track per rendered mix, written once at render time and
/// never read back from `tracks`/`track_deep_analysis` afterward, so it
/// survives later edits or deletes of the source track. `track_id`/
/// `album_id` are deliberately plain columns with no FK constraint (same
/// pattern as `mix_transitions.from_track_id`) — a miss just means "no
/// longer in the library", never a broken row.
fn ensure_mix_output_tracks_schema(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "mix_outputs") {
        return Ok(());
    }
    connection.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS mix_output_tracks (
          id                       TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
          output_id                TEXT NOT NULL REFERENCES mix_outputs(id) ON DELETE CASCADE,
          step_index               INTEGER NOT NULL,

          track_id                 TEXT,
          album_id                 TEXT,

          title                    TEXT NOT NULL,
          artist_name              TEXT NOT NULL DEFAULT '',
          album_name               TEXT NOT NULL DEFAULT '',
          track_duration_sec       REAL NOT NULL DEFAULT 0,
          bpm                      REAL,
          key_estimate             TEXT,

          output_start_sec         REAL NOT NULL,
          output_end_sec           REAL NOT NULL,
          source_trim_start_sec    REAL NOT NULL DEFAULT 0,
          source_trim_end_sec      REAL NOT NULL DEFAULT 0,
          crossfade_in_sec         REAL NOT NULL DEFAULT 0,
          crossfade_out_sec        REAL NOT NULL DEFAULT 0,

          transition_out_kind             TEXT,
          transition_out_confidence       REAL,
          transition_out_phrase_aligned   INTEGER NOT NULL DEFAULT 0,
          transition_out_reason           TEXT,

          waveform_peaks_json      TEXT,
          energy_curve_json        TEXT,
          section_markers_json     TEXT,
          snapshot_schema_version  INTEGER NOT NULL DEFAULT 1,

          created_at               TEXT NOT NULL DEFAULT (datetime('now'))
        );
        CREATE INDEX IF NOT EXISTS idx_mix_output_tracks_output
          ON mix_output_tracks(output_id, step_index);
        "#,
    )
}

/// One-time cleanup for the `delete_mix_output` orphan-row gap fixed
/// alongside this migration (§4.2.1, wip/boogiemix-story-timeline-plan.md):
/// deleting a mix output never deleted its `mix_jobs` row, leaving it (and,
/// via that row's own cascades, `mix_transitions`/`mix_job_logs`) behind
/// forever. Only removes jobs that *did* produce an output which is now
/// gone — a job that failed or was canceled before ever producing one has
/// `output_id IS NULL` and is unrelated history, not an orphan.
fn purge_orphaned_mix_jobs(connection: &Connection) -> Result<(), rusqlite::Error> {
    if !table_exists(connection, "mix_jobs") || !table_exists(connection, "mix_outputs") {
        return Ok(());
    }
    connection.execute(
        "DELETE FROM mix_jobs
         WHERE output_id IS NOT NULL
           AND output_id NOT IN (SELECT id FROM mix_outputs)",
        [],
    )?;
    Ok(())
}

pub mod boogiemix;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, time::SystemTime};

    #[test]
    fn stats_cache_invalidation_covers_content_changes_but_ignores_playback_and_noops() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE stats_cache(id TEXT);
            CREATE TABLE tracks(id, duration, file_size, album_id, play_count);
            CREATE TABLE albums(id, artist_id);
            CREATE TABLE artists(id);
            CREATE TABLE libraries(id);
            INSERT INTO artists VALUES(1);",
        )
        .unwrap();
        ensure_stats_cache_invalidation(&conn).unwrap();
        ensure_stats_cache_invalidation(&conn).unwrap();
        for sql in [
            "INSERT INTO libraries VALUES(1)",
            "INSERT INTO albums VALUES(1,1)",
            "INSERT INTO tracks VALUES(1,10,100,1,0)",
            "UPDATE tracks SET duration=20",
            "UPDATE tracks SET file_size=200",
            "UPDATE tracks SET album_id=2",
            "UPDATE albums SET artist_id=2",
            "DELETE FROM tracks",
            "DELETE FROM albums",
            "DELETE FROM artists",
            "DELETE FROM libraries",
        ] {
            conn.execute("INSERT INTO stats_cache VALUES('stats-cache')", [])
                .unwrap();
            conn.execute_batch(sql).unwrap();
            assert_eq!(
                conn.query_row("SELECT COUNT(*) FROM stats_cache", [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                0,
                "{sql}"
            );
        }
        conn.execute_batch(
            "INSERT INTO tracks VALUES(1,10,100,1,0);
            INSERT INTO albums VALUES(1,1);
            INSERT INTO stats_cache VALUES('stats-cache');
            UPDATE tracks SET play_count=1;
            UPDATE tracks SET duration=duration;
            UPDATE albums SET artist_id=artist_id;",
        )
        .unwrap();
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM stats_cache", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn detects_network_paths_and_picks_delete_journal_for_unc() {
        let unc = PathBuf::from(r"\\server\share\boogiebox.db");
        let local = PathBuf::from(r"D:\BoogieBox\data\boogiebox.db");

        assert!(is_network_db_path(&unc));
        assert!(!is_network_db_path(&local));
        assert_eq!(get_preferred_journal_mode(&unc), JournalMode::Delete);
        assert_eq!(get_preferred_journal_mode(&local), JournalMode::Wal);
    }

    #[test]
    fn get_db_path_appends_database_file_name() {
        let db_path = get_db_path(Path::new(r"D:\BoogieBox\data")).expect("db path");

        assert_eq!(db_path, PathBuf::from(r"D:\BoogieBox\data\boogiebox.db"));
    }

    #[test]
    fn get_db_path_accepts_database_file_path() {
        let db_path = get_db_path(Path::new(r"\\server\share\data\boogiebox.db")).expect("db path");

        assert_eq!(db_path, PathBuf::from(r"\\server\share\data\boogiebox.db"));
    }

    #[test]
    fn database_exists_checks_for_real_database_file() {
        let root = temp_dir("db-exists");
        fs::create_dir_all(&root).expect("create dir");

        assert!(!database_exists(&root));

        let db_path = get_db_path(&root).expect("db path");
        fs::write(&db_path, []).expect("write db file");

        assert!(database_exists(&root));
    }

    #[test]
    fn init_db_creates_database_file_core_tables_and_seed_settings() {
        let root = temp_dir("init-db");
        let InitializedDatabase {
            connection,
            db_path,
            journal_mode,
        } = init_db(&root).expect("db init");

        assert!(db_path.is_file());
        assert_eq!(journal_mode, JournalMode::Wal);
        assert_eq!(query_single_i64(&connection, "PRAGMA foreign_keys"), 1);
        assert_eq!(query_single_text(&connection, "PRAGMA journal_mode"), "wal");
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT value FROM settings WHERE key = 'dlnaFriendlyName'"
            ),
            "BoogieBox"
        );
        assert!(table_exists(&connection, "schema_migrations"));
        assert!(table_exists(&connection, "libraries"));
        assert!(table_exists(&connection, "tracks"));
        assert!(table_exists(&connection, "stats_cache"));
        assert!(table_exists(&connection, "artist_ratings"));
        assert!(table_exists(&connection, "crossfade_overrides"));
        assert!(table_exists(&connection, "track_waveforms"));
        assert!(table_exists(&connection, "lyrics_cache"));
        assert!(table_exists(&connection, "play_history"));
        assert!(!table_exists(&connection, "movies"));
        assert!(!table_exists(&connection, "shows"));
        assert!(!table_exists(&connection, "media_files"));
        assert!(!table_exists(&connection, "video_people"));
        assert!(!table_exists(&connection, "video_reviews"));
        assert!(!table_exists(&connection, "video_artwork_assets"));
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM schema_migrations WHERE id = '2026-05-23-library-name-uniqueness'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM schema_migrations WHERE id = '2026-05-23-playlist-name-uniqueness'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM schema_migrations WHERE id = '2026-05-23-music-feature-tables'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM schema_migrations WHERE id = '2026-09-16-purge-orphaned-mix-jobs'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM schema_migrations WHERE id = '2026-09-16-mix-output-tracks-schema'"
            ),
            1
        );
        assert!(table_exists(&connection, "mix_output_tracks"));
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name IN
                   ('idx_track_deep_analysis_confidence', 'idx_track_deep_analysis_cache_status')"
            ),
            2
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM schema_migrations WHERE id = '2026-05-25-remove-video-support'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                &format!(
                    "SELECT COUNT(*) FROM schema_migrations WHERE id = '{INCREMENTAL_AUTOVACUUM_MIGRATION_ID}'"
                )
            ),
            1
        );
        assert_eq!(query_single_i64(&connection, "PRAGMA auto_vacuum"), 2);
    }

    /// §4.2.1 (wip/boogiemix-story-timeline-plan.md): a job whose output was
    /// deleted under the old `delete_mix_output` behavior is purged; a job
    /// that never produced an output (`output_id IS NULL`) or whose output
    /// still exists is left alone.
    #[test]
    fn purge_orphaned_mix_jobs_removes_only_jobs_whose_output_id_points_nowhere() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("purge-orphaned-mix-jobs-test-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let connection = init_db(&dir).expect("db init").connection;

        connection
            .execute(
                "INSERT INTO users(id, username) VALUES('user-1', 'tester')",
                [],
            )
            .unwrap();
        // Orphan: output_id set, but no matching mix_outputs row — the exact
        // signature the old delete_mix_output left behind.
        connection
            .execute(
                "INSERT INTO mix_jobs(id, user_id, status, output_id) \
                 VALUES('job-orphan', 'user-1', 'completed', 'missing-output')",
                [],
            )
            .unwrap();
        // Never completed: output_id is NULL — legitimate history, not an orphan.
        connection
            .execute(
                "INSERT INTO mix_jobs(id, user_id, status, output_id) \
                 VALUES('job-pending', 'user-1', 'failed', NULL)",
                [],
            )
            .unwrap();
        // Still linked to a real, undeleted output — must survive.
        connection
            .execute(
                "INSERT INTO mix_jobs(id, user_id, status, output_id) \
                 VALUES('job-live', 'user-1', 'completed', 'output-live')",
                [],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO mix_outputs(id, job_id, user_id, file_path, file_name) \
                 VALUES('output-live', 'job-live', 'user-1', '/tmp/x.mp3', 'x.mp3')",
                [],
            )
            .unwrap();

        purge_orphaned_mix_jobs(&connection).expect("purge");

        let mut stmt = connection
            .prepare("SELECT id FROM mix_jobs ORDER BY id")
            .unwrap();
        let remaining: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            remaining,
            vec!["job-live".to_string(), "job-pending".to_string()]
        );
    }

    #[test]
    fn ensure_incremental_autovacuum_converts_an_existing_none_mode_database() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE some_table (id INTEGER PRIMARY KEY, value TEXT);
                INSERT INTO some_table(value) VALUES ('a'), ('b'), ('c');
                "#,
            )
            .expect("seed pre-existing schema");
        assert_eq!(query_single_i64(&connection, "PRAGMA auto_vacuum"), 0);

        ensure_incremental_autovacuum(&connection).expect("migrate");

        assert_eq!(query_single_i64(&connection, "PRAGMA auto_vacuum"), 2);
        assert_eq!(
            query_single_i64(
                &connection,
                &format!(
                    "SELECT COUNT(*) FROM schema_migrations WHERE id = '{INCREMENTAL_AUTOVACUUM_MIGRATION_ID}'"
                )
            ),
            1
        );
        // Data survives the VACUUM rebuild.
        assert_eq!(
            query_single_i64(&connection, "SELECT COUNT(*) FROM some_table"),
            3
        );
    }

    #[test]
    fn ensure_incremental_autovacuum_is_idempotent() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                "#,
            )
            .expect("seed pre-existing schema");

        ensure_incremental_autovacuum(&connection).expect("first run");
        ensure_incremental_autovacuum(&connection).expect("second run is a no-op");

        assert_eq!(
            query_single_i64(
                &connection,
                &format!(
                    "SELECT COUNT(*) FROM schema_migrations WHERE id = '{INCREMENTAL_AUTOVACUUM_MIGRATION_ID}'"
                )
            ),
            1
        );
    }

    #[test]
    fn removing_auto_dj_keeps_other_crossfade_overrides() {
        let connection = Connection::open_in_memory().expect("db");
        connection
            .execute_batch(
                "CREATE TABLE crossfade_overrides (id TEXT PRIMARY KEY, entity_type TEXT, entity_id TEXT);
                 INSERT INTO crossfade_overrides VALUES ('1', 'autodj', '0'), ('2', 'playlist', 'p1');",
            )
            .expect("seed");
        remove_auto_dj_crossfade_overrides(&connection).expect("migrate");
        let left: Vec<String> = connection
            .prepare("SELECT entity_type FROM crossfade_overrides")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(left, ["playlist"]);
        remove_auto_dj_crossfade_overrides(&Connection::open_in_memory().unwrap())
            .expect("no table is fine");
    }

    #[test]
    fn hide_compilation_only_artists_is_forced_on_for_every_user() {
        let connection = Connection::open_in_memory().expect("db");
        connection
            .execute_batch(
                "CREATE TABLE users (id TEXT PRIMARY KEY);
                 CREATE TABLE user_settings (user_id TEXT, key TEXT, value TEXT, updated_at TEXT,
                   PRIMARY KEY (user_id, key));
                 INSERT INTO users VALUES ('a'), ('b'), ('c');
                 INSERT INTO user_settings VALUES ('a', 'hideCompilationOnlyArtists', 'false', 'x'),
                   ('b', 'hideCompilationOnlyArtists', 'true', 'x');",
            )
            .expect("seed");
        assert_eq!(
            force_hide_compilation_only_artists_for_all_users(&connection).expect("force"),
            2
        );
        let values: Vec<(String, String)> = connection
            .prepare("SELECT user_id, value FROM user_settings ORDER BY user_id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let expected = ["a", "b", "c"].map(|id| (id.to_string(), "true".to_string()));
        assert_eq!(values, expected);
        assert_eq!(
            force_hide_compilation_only_artists_for_all_users(&connection).expect("again"),
            0
        );
    }

    #[test]
    fn tracked_migration_backfills_albums_added_at_and_artist_ratings() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE settings (
                  key TEXT PRIMARY KEY,
                  value TEXT NOT NULL
                );
                CREATE TABLE users (
                  id TEXT PRIMARY KEY,
                  pin_hash TEXT NOT NULL,
                  name TEXT NOT NULL
                );
                CREATE TABLE artists (
                  id TEXT PRIMARY KEY,
                  name TEXT NOT NULL,
                  track_count INTEGER NOT NULL DEFAULT 0,
                  album_count INTEGER NOT NULL DEFAULT 0,
                  play_count INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE albums (
                  id TEXT PRIMARY KEY,
                  title TEXT NOT NULL,
                  album_artist TEXT NOT NULL DEFAULT '',
                  track_count INTEGER NOT NULL DEFAULT 0,
                  total_duration_sec REAL NOT NULL DEFAULT 0
                );
                CREATE TABLE tracks (
                  id TEXT PRIMARY KEY,
                  artist_id TEXT,
                  album_id TEXT,
                  duration REAL NOT NULL DEFAULT 0,
                  file_size INTEGER NOT NULL DEFAULT 0,
                  scanned_at TEXT
                );
                INSERT INTO albums(id, title, album_artist) VALUES ('album-1', 'Alpha', 'Artist');
                INSERT INTO tracks(id, album_id, scanned_at) VALUES
                  ('track-1', 'album-1', '2026-05-20 10:00:00'),
                  ('track-2', 'album-1', '2026-05-21 10:00:00');
                "#,
            )
            .expect("seed");

        run_tracked_migrations(&connection).expect("migrate");

        assert!(table_exists(&connection, "artist_ratings"));
        assert!(column_exists(&connection, "albums", "added_at").expect("column exists"));
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT added_at FROM albums WHERE id = 'album-1'"
            ),
            "2026-05-20 10:00:00"
        );
    }

    #[test]
    fn tracked_migration_adds_typed_library_columns_and_backfills_library_folders() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE libraries (
                  id TEXT PRIMARY KEY,
                  path TEXT NOT NULL UNIQUE,
                  name TEXT NOT NULL,
                  added_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                INSERT INTO libraries(id, path, name, added_at) VALUES
                  ('lib-1', 'D:\Music', 'Music', '2026-05-20 10:00:00'),
                  ('lib-2', 'D:\Movies', 'Movies', '2026-05-20 11:00:00');
                "#,
            )
            .expect("seed");

        run_tracked_migrations(&connection).expect("migrate");

        assert!(column_exists(&connection, "libraries", "library_type").expect("library_type"));
        assert!(
            column_exists(&connection, "libraries", "scanner_profile").expect("scanner_profile")
        );
        assert!(column_exists(&connection, "libraries", "metadata_mode").expect("metadata_mode"));
        assert!(table_exists(&connection, "library_folders"));
        assert_eq!(
            query_single_i64(&connection, "SELECT COUNT(*) FROM library_folders"),
            2
        );
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT library_type FROM libraries WHERE id = 'lib-1'"
            ),
            "music"
        );
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT scanner_profile FROM libraries WHERE id = 'lib-1'"
            ),
            "default"
        );
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT metadata_mode FROM libraries WHERE id = 'lib-1'"
            ),
            "path_only"
        );
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT path FROM library_folders WHERE library_id = 'lib-2'"
            ),
            "D:\\Movies"
        );
    }

    #[test]
    fn tracked_migration_rebuilds_contentless_tracks_fts_and_fixes_search() {
        let root = temp_dir("rebuild-fts");
        let InitializedDatabase { connection, .. } = init_db(&root).expect("db init");

        connection
            .execute_batch(
                "INSERT INTO libraries (id, path, name) VALUES ('lib-1', 'C:\\Music', 'Music');
                 INSERT INTO artists (id, name) VALUES ('artist-1', 'Radiohead');
                 INSERT INTO albums (id, title, album_artist, artist_id)
                   VALUES ('album-1', 'OK Computer', 'Radiohead', 'artist-1');
                 INSERT INTO tracks (id, library_id, artist_id, album_id, title, file_path) VALUES
                   ('track-1', 'lib-1', 'artist-1', 'album-1', 'Paranoid Android', 'C:\\Music\\pa.flac'),
                   ('track-2', 'lib-1', 'artist-1', 'album-1', 'Karma Police', 'C:\\Music\\kp.flac');",
            )
            .unwrap();

        // Simulate the historical bug: a contentless tracks_fts, with a stale
        // duplicate row left behind for track-1 (exactly what a rescan would
        // have produced, since the real DELETE never matched anything against
        // a contentless table's discarded track_id storage).
        connection
            .execute_batch(
                "DROP TABLE tracks_fts;
                 CREATE VIRTUAL TABLE tracks_fts USING fts5(
                   track_id UNINDEXED, title, artist, album, genre, composer, file_path,
                   content='', tokenize='unicode61'
                 );
                 INSERT INTO tracks_fts(track_id, title, artist, album, genre, composer, file_path)
                   VALUES ('track-1', 'Paranoid Android', 'Radiohead', 'OK Computer', '', '', 'C:\\Music\\pa.flac');
                 INSERT INTO tracks_fts(track_id, title, artist, album, genre, composer, file_path)
                   VALUES ('track-1', 'Paranoid Android', 'Radiohead', 'OK Computer', '', '', 'C:\\Music\\pa.flac');
                 INSERT INTO tracks_fts(track_id, title, artist, album, genre, composer, file_path)
                   VALUES ('track-2', 'Karma Police', 'Radiohead', 'OK Computer', '', '', 'C:\\Music\\kp.flac');",
            )
            .unwrap();

        let before_rows: i64 = connection
            .query_row("SELECT COUNT(*) FROM tracks_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            before_rows, 3,
            "3 orphaned rows for 2 real tracks, simulating the bug"
        );
        let before_non_null: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM tracks_fts WHERE track_id IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            before_non_null, 0,
            "a contentless table never actually stores track_id, even though INSERT accepted a value"
        );

        rebuild_tracks_fts_as_non_contentless(&connection).expect("migration should succeed");

        let after_rows: i64 = connection
            .query_row("SELECT COUNT(*) FROM tracks_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            after_rows, 2,
            "exactly one row per real track after rebuild, bloat gone"
        );

        let mut stmt = connection
            .prepare("SELECT track_id FROM tracks_fts ORDER BY track_id")
            .unwrap();
        let track_ids: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            track_ids,
            vec!["track-1".to_string(), "track-2".to_string()],
            "track_id is now genuinely retrievable"
        );

        // The bug this fixes was a search-correctness bug, not just bloat:
        // prove a MATCH query now resolves to the right track via the real
        // (post-fix) fts.track_id = t.id join, not a coincidental rowid match.
        let found: String = connection
            .query_row(
                "SELECT t.title FROM tracks t
                 JOIN tracks_fts fts ON fts.track_id = t.id
                 WHERE tracks_fts MATCH 'Karma*'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(found, "Karma Police");

        // Idempotent: running it again on an already-fixed table is a no-op.
        rebuild_tracks_fts_as_non_contentless(&connection).expect("second run should be a no-op");
        let after_second: i64 = connection
            .query_row("SELECT COUNT(*) FROM tracks_fts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(after_second, 2);
    }

    #[test]
    fn tracked_migration_repairs_playback_columns_and_adds_music_rating_tables() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE settings (
                  key TEXT PRIMARY KEY,
                  value TEXT NOT NULL
                );
                CREATE TABLE users (
                  id TEXT PRIMARY KEY,
                  pin_hash TEXT NOT NULL,
                  name TEXT NOT NULL
                );
                CREATE TABLE artists (
                  id TEXT PRIMARY KEY,
                  name TEXT NOT NULL,
                  track_count INTEGER NOT NULL DEFAULT 0,
                  album_count INTEGER NOT NULL DEFAULT 0,
                  play_count INTEGER
                );
                CREATE TABLE albums (
                  id TEXT PRIMARY KEY,
                  title TEXT NOT NULL,
                  album_artist TEXT NOT NULL DEFAULT '',
                  track_count INTEGER NOT NULL DEFAULT 0,
                  total_duration_sec REAL NOT NULL DEFAULT 0
                );
                CREATE TABLE tracks (
                  id TEXT PRIMARY KEY,
                  library_id TEXT,
                  artist_id TEXT,
                  album_id TEXT,
                  title TEXT NOT NULL,
                  duration REAL NOT NULL DEFAULT 0,
                  file_size INTEGER NOT NULL DEFAULT 0,
                  play_count INTEGER
                );
                INSERT INTO artists(id, name, play_count) VALUES ('artist-1', 'Artist', NULL);
                INSERT INTO albums(id, title, album_artist) VALUES ('album-1', 'Album', 'Artist');
                INSERT INTO tracks(id, artist_id, album_id, title, play_count) VALUES
                  ('track-1', 'artist-1', 'album-1', 'Song', NULL);
                "#,
            )
            .expect("seed");

        run_tracked_migrations(&connection).expect("migrate");

        assert!(column_exists(&connection, "tracks", "last_played_at").expect("last_played_at"));
        assert!(table_exists(&connection, "album_ratings"));
        assert!(table_exists(&connection, "track_ratings"));
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT play_count FROM tracks WHERE id = 'track-1'"
            ),
            0
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT play_count FROM artists WHERE id = 'artist-1'"
            ),
            0
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_artists_play_count'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_tracks_last_played'"
            ),
            1
        );
    }

    #[test]
    fn tracked_migration_adds_music_feature_tables_and_lyrics_synced_column() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE users (
                  id TEXT PRIMARY KEY,
                  pin_hash TEXT NOT NULL,
                  name TEXT NOT NULL
                );
                CREATE TABLE tracks (
                  id TEXT PRIMARY KEY,
                  library_id TEXT,
                  title TEXT NOT NULL,
                  duration REAL NOT NULL DEFAULT 0,
                  file_size INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE lyrics_cache (
                  track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
                  artist TEXT NOT NULL,
                  title TEXT NOT NULL,
                  lyrics TEXT NOT NULL,
                  source TEXT NOT NULL DEFAULT 'lrclib',
                  fetched_at TEXT NOT NULL DEFAULT (datetime('now')),
                  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                INSERT INTO users(id, pin_hash, name) VALUES ('user-1', 'hash', 'User');
                INSERT INTO tracks(id, title) VALUES ('track-1', 'Song');
                "#,
            )
            .expect("seed");

        run_tracked_migrations(&connection).expect("migrate");

        assert!(table_exists(&connection, "crossfade_overrides"));
        assert!(table_exists(&connection, "track_waveforms"));
        assert!(table_exists(&connection, "play_history"));
        assert!(column_exists(&connection, "lyrics_cache", "synced_lyrics").expect("synced_lyrics"));
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_play_history_user'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_lyrics_cache_artist_title'"
            ),
            1
        );
    }

    #[test]
    fn tracked_migration_removes_beta_video_support_schema() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE settings (
                  key TEXT PRIMARY KEY,
                  value TEXT NOT NULL
                );
                CREATE TABLE users (
                  id TEXT PRIMARY KEY,
                  pin_hash TEXT NOT NULL,
                  name TEXT NOT NULL
                );
                CREATE TABLE libraries (
                  id TEXT PRIMARY KEY,
                  path TEXT NOT NULL UNIQUE,
                  name TEXT NOT NULL,
                  library_type TEXT NOT NULL DEFAULT 'music' CHECK(library_type IN ('music','movies','tv')),
                  scanner_profile TEXT NOT NULL DEFAULT 'default',
                  metadata_mode TEXT NOT NULL DEFAULT 'path_only',
                  added_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE scan_jobs (
                  id TEXT PRIMARY KEY,
                  library_id TEXT,
                  status TEXT NOT NULL
                );
                CREATE TABLE scan_schedules (
                  id TEXT PRIMARY KEY,
                  library_id TEXT NOT NULL UNIQUE,
                  enabled INTEGER NOT NULL DEFAULT 1,
                  frequency_hours REAL NOT NULL DEFAULT 24
                );
                CREATE TABLE post_scan_jobs (
                  id TEXT PRIMARY KEY,
                  library_id TEXT,
                  job_type TEXT NOT NULL,
                  status TEXT NOT NULL
                );
                CREATE TABLE movies(id TEXT PRIMARY KEY);
                CREATE TABLE shows(id TEXT PRIMARY KEY);
                CREATE TABLE seasons(id TEXT PRIMARY KEY);
                CREATE TABLE episodes(id TEXT PRIMARY KEY);
                CREATE TABLE media_files(id TEXT PRIMARY KEY);
                CREATE TABLE subtitle_tracks(id TEXT PRIMARY KEY);
                CREATE TABLE audio_streams(id TEXT PRIMARY KEY);
                CREATE TABLE video_playback_progress(user_id TEXT, media_file_id TEXT);
                CREATE TABLE metadata_matches(id TEXT PRIMARY KEY);
                CREATE TABLE stats_cache (
                  id TEXT PRIMARY KEY,
                  total_tracks INTEGER NOT NULL DEFAULT 0,
                  total_artists INTEGER NOT NULL DEFAULT 0,
                  total_albums INTEGER NOT NULL DEFAULT 0,
                  total_movies INTEGER NOT NULL DEFAULT 0,
                  total_tv_shows INTEGER NOT NULL DEFAULT 0,
                  total_libraries INTEGER NOT NULL DEFAULT 0,
                  total_hours REAL NOT NULL DEFAULT 0,
                  total_gb REAL NOT NULL DEFAULT 0,
                  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE video_people (
                  id TEXT PRIMARY KEY,
                  owner_type TEXT NOT NULL,
                  owner_id TEXT NOT NULL,
                  person_name TEXT NOT NULL,
                  role_type TEXT NOT NULL,
                  created_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE video_reviews (
                  id TEXT PRIMARY KEY,
                  owner_type TEXT NOT NULL,
                  owner_id TEXT NOT NULL,
                  provider TEXT NOT NULL,
                  author_name TEXT NOT NULL,
                  content TEXT NOT NULL,
                  created_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                INSERT INTO users(id, pin_hash, name) VALUES ('user-1', 'hash', 'User');
                INSERT INTO libraries(id, path, name, library_type) VALUES
                  ('lib-music', 'D:\Music', 'Music', 'music'),
                  ('lib-video', 'D:\Video', 'Video', 'movies');
                INSERT INTO scan_jobs(id, library_id, status) VALUES('scan-video', 'lib-video', 'pending');
                INSERT INTO scan_schedules(id, library_id) VALUES('schedule-video', 'lib-video');
                INSERT INTO post_scan_jobs(id, library_id, job_type, status) VALUES
                  ('video-job', 'lib-video', 'sync_video_metadata', 'pending'),
                  ('music-job', 'lib-music', 'cache_album_images', 'pending');
                INSERT INTO settings(key, value) VALUES
                  ('tmdbApiKey', 'secret'),
                  ('dlnaMediaTypes', 'both'),
                  ('discogsToken', 'keep');
                "#,
            )
            .expect("seed");

        run_tracked_migrations(&connection).expect("migrate");

        assert!(!table_exists(&connection, "movies"));
        assert!(!table_exists(&connection, "shows"));
        assert!(!table_exists(&connection, "media_files"));
        assert!(!table_exists(&connection, "video_people"));
        assert!(!table_exists(&connection, "video_reviews"));
        assert!(!table_exists(&connection, "video_artwork_assets"));
        assert!(!column_exists(&connection, "stats_cache", "total_movies").expect("total_movies"));
        assert!(
            !column_exists(&connection, "stats_cache", "total_tv_shows").expect("total_tv_shows")
        );
        assert_eq!(
            query_single_i64(&connection, "SELECT COUNT(*) FROM libraries"),
            1
        );
        assert_eq!(
            query_single_text(&connection, "SELECT id FROM libraries"),
            "lib-music"
        );
        assert_eq!(
            query_single_i64(&connection, "SELECT COUNT(*) FROM post_scan_jobs"),
            1
        );
        assert_eq!(
            query_single_text(&connection, "SELECT key FROM settings"),
            "discogsToken"
        );
    }

    #[test]
    fn album_art_miss_reset_keeps_other_cache_entries() {
        let connection = Connection::open_in_memory().expect("memory db");
        initialize_schema(&connection).expect("schema");
        connection
            .execute_batch(
                r#"
                INSERT INTO lastfm_cache(cache_key, data, fetched_at, expires_at) VALUES
                  ('art-miss:music-art:album:a1:300', '1', datetime('now'), datetime('now', '+1 day')),
                  ('about:artist:a2', '{}', datetime('now'), datetime('now', '+7 days'));
                "#,
            )
            .expect("seed");
        clear_album_art_misses(&connection).expect("clear");
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT group_concat(cache_key) FROM lastfm_cache"
            ),
            "about:artist:a2"
        );
    }

    #[test]
    fn unused_provider_settings_removal_keeps_other_keys() {
        let connection = Connection::open_in_memory().expect("memory db");
        initialize_schema(&connection).expect("schema");
        connection
            .execute_batch(
                r#"
                INSERT OR REPLACE INTO settings(key, value) VALUES
                  ('geniusClientId', 'id'), ('geniusClientSecret', 'secret'),
                  ('bpmSpotifyFallbackEnabled', 'true'), ('discogsToken', 'keep');
                "#,
            )
            .expect("seed");
        remove_unused_provider_settings(&connection).expect("remove");
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM settings
                   WHERE key IN ('geniusClientId', 'geniusClientSecret', 'bpmSpotifyFallbackEnabled')"
            ),
            0
        );
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT value FROM settings WHERE key = 'discogsToken'"
            ),
            "keep"
        );
    }

    #[test]
    fn lastfm_removal_drops_lastfm_answers_and_keys_but_keeps_tags_and_other_caches() {
        let connection = Connection::open_in_memory().expect("memory db");
        initialize_schema(&connection).expect("schema");
        connection
            .execute_batch(
                r#"
                INSERT OR REPLACE INTO settings(key, value) VALUES ('lastfmKey', 'k'), ('lastfmSecret', 's'),
                  ('discogsToken', 'keep');
                INSERT INTO libraries(id, path, name) VALUES ('lib', '/m', 'Music');
                INSERT INTO post_scan_jobs(id, library_id, job_type, status) VALUES
                  ('j1', 'lib', 'warm_lastfm_artist_info', 'pending'),
                  ('j2', 'lib', 'sync_artist_styles', 'pending'),
                  ('j3', 'lib', 'cache_album_images', 'pending');
                INSERT INTO lastfm_cache(cache_key, data, fetched_at, expires_at) VALUES
                  ('artist:old band', '{}', datetime('now'), datetime('now', '+7 days')),
                  ('album:old band:first', '{}', datetime('now'), datetime('now', '+7 days')),
                  ('toptracks:old band', '[]', datetime('now'), datetime('now', '+7 days')),
                  ('artist-similar:lastfm:a1', '[]', datetime('now'), datetime('now', '+7 days')),
                  ('about:artist:a1', '{"source":"lastfm","summary":"x"}', datetime('now'), datetime('now', '+7 days')),
                  ('about:artist:a2', '{"source":"wikipedia","summary":"y"}', datetime('now'), datetime('now', '+7 days')),
                  ('about:album:a3', 'not json', datetime('now'), datetime('now', '+7 days')),
                  ('artist-similar:deezer:a1', '[]', datetime('now'), datetime('now', '+7 days')),
                  ('album-styles-checked:al1', '1', datetime('now'), datetime('now', '+7 days'));
                "#,
            )
            .expect("seed");
        remove_lastfm_data(&connection).expect("remove");
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM settings WHERE key IN ('lastfmKey', 'lastfmSecret')"
            ),
            0
        );
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT value FROM settings WHERE key = 'discogsToken'"
            ),
            "keep"
        );
        assert_eq!(
            query_single_text(&connection, "SELECT group_concat(id) FROM post_scan_jobs"),
            "j3"
        );
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT group_concat(cache_key, ' ') FROM (SELECT cache_key FROM lastfm_cache ORDER BY cache_key)"
            ),
            "about:album:a3 about:artist:a2 album-styles-checked:al1 artist-similar:deezer:a1"
        );
    }

    #[test]
    fn refresh_helpers_update_denormalized_counts_and_stats_cache() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE artists (
                  id TEXT PRIMARY KEY,
                  name TEXT NOT NULL,
                  track_count INTEGER NOT NULL DEFAULT 0,
                  album_count INTEGER NOT NULL DEFAULT 0,
                  play_count INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE albums (
                  id TEXT PRIMARY KEY,
                  title TEXT NOT NULL,
                  album_artist TEXT NOT NULL DEFAULT '',
                  track_count INTEGER NOT NULL DEFAULT 0,
                  total_duration_sec REAL NOT NULL DEFAULT 0,
                  added_at TEXT
                );
                CREATE TABLE tracks (
                  id TEXT PRIMARY KEY,
                  artist_id TEXT,
                  album_id TEXT,
                  duration REAL NOT NULL DEFAULT 0,
                  file_size INTEGER NOT NULL DEFAULT 0
                );
                CREATE TABLE libraries (
                  id TEXT PRIMARY KEY,
                  path TEXT NOT NULL UNIQUE,
                  name TEXT NOT NULL
                );
                CREATE TABLE stats_cache (
                  id TEXT PRIMARY KEY,
                  total_tracks INTEGER NOT NULL DEFAULT 0,
                  total_artists INTEGER NOT NULL DEFAULT 0,
                  total_albums INTEGER NOT NULL DEFAULT 0,
                  total_libraries INTEGER NOT NULL DEFAULT 0,
                  total_hours REAL NOT NULL DEFAULT 0,
                  total_gb REAL NOT NULL DEFAULT 0,
                  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                INSERT INTO artists(id, name) VALUES ('artist-1', 'Artist');
                INSERT INTO albums(id, title, album_artist) VALUES ('album-1', 'Album', 'Artist');
                INSERT INTO tracks(id, artist_id, album_id, duration, file_size) VALUES
                  ('track-1', 'artist-1', 'album-1', 180, 1073741824),
                  ('track-2', 'artist-1', 'album-1', 120, 536870912);
                INSERT INTO libraries(id, path, name) VALUES ('lib-1', 'D:\Music', 'Music');
                "#,
            )
            .expect("seed");

        refresh_denormalized_counts(&connection).expect("refresh counts");
        refresh_stats_cache(&connection).expect("refresh stats");

        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT track_count FROM artists WHERE id = 'artist-1'"
            ),
            2
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT album_count FROM artists WHERE id = 'artist-1'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT track_count FROM albums WHERE id = 'album-1'"
            ),
            2
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT total_tracks FROM stats_cache WHERE id = 'stats-cache'"
            ),
            2
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT total_libraries FROM stats_cache WHERE id = 'stats-cache'"
            ),
            1
        );
    }

    #[test]
    fn refresh_denormalized_counts_derives_album_year_and_genre_from_tracks() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE albums (
                  id TEXT PRIMARY KEY,
                  title TEXT NOT NULL,
                  album_artist TEXT NOT NULL DEFAULT '',
                  year INTEGER,
                  genre TEXT,
                  metadata_locked INTEGER NOT NULL DEFAULT 0,
                  track_count INTEGER NOT NULL DEFAULT 0,
                  total_duration_sec REAL NOT NULL DEFAULT 0
                );
                CREATE TABLE tracks (
                  id TEXT PRIMARY KEY,
                  album_id TEXT,
                  year INTEGER,
                  genre TEXT,
                  duration REAL NOT NULL DEFAULT 0
                );
                INSERT INTO albums(id, title, year, genre, metadata_locked) VALUES
                  ('album-1', 'Reissued', NULL, NULL, 0),
                  ('album-2', 'Hand Edited', 1999, 'Jazz', 1),
                  ('album-3', 'Untagged', NULL, NULL, 0),
                  ('album-4', 'Provider Filled', 1984, 'Synthpop', 0);
                INSERT INTO tracks(id, album_id, year, genre, duration) VALUES
                  ('t1', 'album-1', 2011, 'Rock', 10),
                  ('t2', 'album-1', 1976, 'Rock', 10),
                  ('t3', 'album-1', NULL, 'Pop', 10),
                  ('t4', 'album-2', 2020, 'Metal', 10),
                  ('t5', 'album-3', 0, '  ', 10),
                  ('t6', 'album-4', NULL, NULL, 10);
                "#,
            )
            .expect("seed");

        refresh_denormalized_counts(&connection).expect("refresh counts");

        // Earliest tagged year wins, so a remaster's later year does not hide the
        // original release year, and the dominant genre is carried up.
        assert_eq!(
            query_single_i64(&connection, "SELECT year FROM albums WHERE id = 'album-1'"),
            1976
        );
        let genre: String = connection
            .query_row("SELECT genre FROM albums WHERE id = 'album-1'", [], |row| {
                row.get(0)
            })
            .expect("genre");
        assert_eq!(genre, "Rock");

        // A hand-edited album is locked and must keep its curated values.
        assert_eq!(
            query_single_i64(&connection, "SELECT year FROM albums WHERE id = 'album-2'"),
            1999
        );

        // Placeholder years and blank genres are not treated as real metadata.
        let untagged: Option<i64> = connection
            .query_row("SELECT year FROM albums WHERE id = 'album-3'", [], |row| {
                row.get(0)
            })
            .expect("year");
        assert_eq!(untagged, None);

        // A year the provider lane resolved for an album whose tracks carry no
        // year tag must survive later refreshes rather than being nulled out.
        assert_eq!(
            query_single_i64(&connection, "SELECT year FROM albums WHERE id = 'album-4'"),
            1984
        );
        let kept_genre: String = connection
            .query_row("SELECT genre FROM albums WHERE id = 'album-4'", [], |row| {
                row.get(0)
            })
            .expect("genre");
        assert_eq!(kept_genre, "Synthpop");
    }

    #[test]
    fn tracked_migration_normalizes_duplicate_library_names_before_unique_index() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE libraries (
                  id TEXT PRIMARY KEY,
                  path TEXT NOT NULL UNIQUE,
                  name TEXT NOT NULL,
                  added_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                INSERT INTO libraries(id, path, name, added_at) VALUES
                  ('lib-1', 'D:\Music', 'Main Library', '2026-05-23 10:00:00'),
                  ('lib-2', 'D:\Movies', 'main library', '2026-05-23 11:00:00'),
                  ('lib-3', 'D:\TV', 'Main   Library', '2026-05-23 12:00:00');
                "#,
            )
            .expect("seed");

        run_tracked_migrations(&connection).expect("migrate");

        let mut statement = connection
            .prepare("SELECT name FROM libraries ORDER BY id ASC")
            .expect("query names");
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .expect("map rows")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect names");

        assert_eq!(
            rows,
            vec![
                "Main Library".to_string(),
                "Main Library 2".to_string(),
                "Main Library 3".to_string()
            ]
        );
    }

    #[test]
    fn tracked_migration_adds_playlist_duplicate_name_triggers() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE playlists (
                  id TEXT PRIMARY KEY,
                  user_id TEXT,
                  name TEXT NOT NULL
                );
                "#,
            )
            .expect("seed schema");

        run_tracked_migrations(&connection).expect("migrate");
        connection
            .execute(
                "INSERT INTO playlists(id, user_id, name) VALUES(?1, ?2, ?3)",
                params!["playlist-1", "user-1", "Road Trip"],
            )
            .expect("insert first playlist");

        let duplicate = connection.execute(
            "INSERT INTO playlists(id, user_id, name) VALUES(?1, ?2, ?3)",
            params!["playlist-2", "user-1", "road trip"],
        );

        assert!(duplicate.is_err());
    }

    #[test]
    fn tracked_migration_adds_playlist_mutation_columns() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE playlists (
                  id TEXT PRIMARY KEY,
                  user_id TEXT,
                  name TEXT NOT NULL
                );
                CREATE TABLE playlist_tracks (
                  id TEXT,
                  playlist_id TEXT NOT NULL,
                  track_id TEXT NOT NULL,
                  position INTEGER NOT NULL DEFAULT 0,
                  added_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                "#,
            )
            .expect("seed schema");

        run_tracked_migrations(&connection).expect("migrate");

        assert!(column_exists(&connection, "playlists", "description").expect("description"));
        assert!(column_exists(&connection, "playlists", "remember_progress")
            .expect("remember_progress"));
        assert!(
            column_exists(&connection, "playlist_tracks", "progress_seconds")
                .expect("progress_seconds")
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_playlist_tracks_unique_track'"
            ),
            1
        );
    }

    #[test]
    fn tracked_migration_adds_deep_analysis_feature_columns() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE track_deep_analysis (
                  track_id TEXT PRIMARY KEY,
                  analysis_version INTEGER NOT NULL DEFAULT 1,
                  file_fingerprint TEXT NOT NULL DEFAULT '',
                  demucs_model TEXT NOT NULL DEFAULT 'htdemucs',
                  used_gpu INTEGER NOT NULL DEFAULT 0,
                  stem_feature_json TEXT NOT NULL DEFAULT '{}',
                  vocal_windows_json TEXT NOT NULL DEFAULT '[]',
                  drum_windows_json TEXT NOT NULL DEFAULT '[]',
                  intro_outro_refined_json TEXT NOT NULL DEFAULT '{}',
                  energy_score_refined REAL NOT NULL DEFAULT 0.5,
                  transition_hints_json TEXT NOT NULL DEFAULT '{}',
                  processing_time_ms INTEGER NOT NULL DEFAULT 0,
                  created_at TEXT
                );
                CREATE TABLE deep_analysis_jobs (
                  id TEXT PRIMARY KEY,
                  track_id TEXT NOT NULL UNIQUE,
                  status TEXT NOT NULL DEFAULT 'pending',
                  priority INTEGER NOT NULL DEFAULT 50,
                  file_fingerprint TEXT NOT NULL DEFAULT '',
                  updated_at TEXT
                );
                INSERT INTO track_deep_analysis(
                  track_id, stem_feature_json, vocal_windows_json, drum_windows_json,
                  intro_outro_refined_json, transition_hints_json
                ) VALUES('track-1', '{"a":1}', '[]', '[]', '{}', '{}');
                "#,
            )
            .expect("seed schema");

        run_tracked_migrations(&connection).expect("migrate");

        for column in [
            "analysis_schema_version",
            "confidence",
            "feature_size_bytes",
            "source_duration_sec",
            "last_used_at",
            "section_json",
            "bass_windows_json",
            "phrase_boundaries_json",
            "transition_windows_json",
        ] {
            assert!(column_exists(&connection, "track_deep_analysis", column).unwrap());
        }
        assert!(
            query_single_i64(
                &connection,
                "SELECT feature_size_bytes FROM track_deep_analysis WHERE track_id='track-1'"
            ) > 0
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_deep_analysis_jobs_priority_status'"
            ),
            1
        );
        assert!(column_exists(&connection, "deep_analysis_jobs", "attempts").unwrap());
    }

    #[test]
    fn tracked_migration_adds_order_mode_to_a_pre_existing_mix_jobs_table() {
        // Regression: `2026-05-24-boogiemix-schema` had already run (and is
        // tracked as done) on every real database before order_mode existed,
        // so adding the column inside that migration's body has no effect on
        // them — only a new migration id actually re-runs. Reproduces the
        // exact "no such column: order_mode" 500 this caused on a real DB.
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                INSERT INTO schema_migrations(id) VALUES('2026-05-24-boogiemix-schema');
                CREATE TABLE mix_jobs (
                  id TEXT PRIMARY KEY,
                  playlist_id TEXT,
                  user_id TEXT,
                  status TEXT NOT NULL DEFAULT 'pending',
                  default_crossfade_sec INTEGER NOT NULL DEFAULT 8,
                  mix_style TEXT NOT NULL DEFAULT 'club_blend',
                  mix_quality TEXT NOT NULL DEFAULT 'standard',
                  cancel_requested INTEGER NOT NULL DEFAULT 0
                );
                INSERT INTO mix_jobs(id, playlist_id, user_id) VALUES('job-1', 'p1', 'u1');
                "#,
            )
            .expect("seed schema");

        run_tracked_migrations(&connection).expect("migrate");

        assert!(column_exists(&connection, "mix_jobs", "order_mode").unwrap());
        let order_mode: String = connection
            .query_row(
                "SELECT order_mode FROM mix_jobs WHERE id='job-1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(order_mode, "style");
    }

    #[test]
    fn scheduler_enqueue_due_scans_advances_schedule_and_reuses_active_job() {
        let root = temp_dir("scheduler-due");
        let InitializedDatabase { connection, .. } = init_db(&root).expect("db init");
        let library_id = "lib-schedule";
        connection
            .execute(
                "INSERT INTO libraries(id, path, name, library_type) VALUES(?1, ?2, ?3, 'music')",
                params![library_id, r"D:\Music", "Scheduled Music"],
            )
            .expect("library");
        connection
            .execute(
                "INSERT INTO scan_schedules(id, library_id, enabled, frequency_hours, next_run)
                 VALUES(?1, ?2, 1, 0.5, datetime('now', '-1 minute'))",
                params!["sched-1", library_id],
            )
            .expect("schedule");

        let first = jobs::enqueue_due_scheduled_scans(&connection).expect("first enqueue");
        let second = jobs::enqueue_due_scheduled_scans(&connection).expect("second enqueue");

        assert_eq!(first.len(), 1);
        assert!(second.is_empty());
        assert_eq!(
            query_single_i64(&connection, "SELECT COUNT(*) FROM scan_jobs"),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM scan_schedules WHERE last_run IS NOT NULL AND datetime(next_run) > datetime('now')"
            ),
            1
        );
    }

    #[test]
    fn post_scan_claim_runs_only_runnable_music_mapping_jobs() {
        let root = temp_dir("post-scan-claim");
        let InitializedDatabase { connection, .. } = init_db(&root).expect("db init");
        let library_id = "lib-post-scan";
        connection
            .execute(
                "INSERT INTO libraries(id, path, name, library_type) VALUES(?1, ?2, ?3, 'music')",
                params![library_id, r"D:\Music", "Post Scan Music"],
            )
            .expect("library");
        connection
            .execute(
                "INSERT INTO post_scan_jobs(id, library_id, job_type, status)
                 VALUES('post-refresh', ?1, 'refresh_library_mappings', 'pending')",
                params![library_id],
            )
            .expect("refresh job");
        connection
            .execute(
                "INSERT INTO post_scan_jobs(id, library_id, job_type, status)
                 VALUES('post-cache', ?1, 'cache_album_images', 'pending')",
                params![library_id],
            )
            .expect("cache job");
        // Non-runnable job (unknown type) should never be claimed.
        connection
            .execute(
                "INSERT INTO post_scan_jobs(id, library_id, job_type, status)
                 VALUES('post-unknown', ?1, 'not_a_real_job', 'pending')",
                params![library_id],
            )
            .expect("unknown job");

        // Both cache and refresh are now runnable; ORDER BY id picks 'post-cache' first.
        let claimed = jobs::claim_next_post_scan_job(&connection, jobs::PostScanLane::Music)
            .expect("claim")
            .expect("claimed job");
        let blocked = jobs::claim_next_post_scan_job(&connection, jobs::PostScanLane::Music)
            .expect("blocked claim");

        assert_eq!(claimed.job_id, music::coerce_entity_id("post-cache"));
        assert_eq!(claimed.job_type, "cache_album_images");
        assert!(claimed.payload.is_none());
        // Second claim is None because a job is already running in the lane.
        assert!(blocked.is_none());
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM post_scan_jobs WHERE id='post-cache' AND status='running' AND heartbeat_at IS NOT NULL"
            ),
            1
        );
        // The other runnable job stays pending.
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT status FROM post_scan_jobs WHERE id='post-refresh'"
            ),
            "pending"
        );
        // The unknown type is never claimed.
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT status FROM post_scan_jobs WHERE id='post-unknown'"
            ),
            "pending"
        );
    }

    #[test]
    fn artist_identity_jobs_are_default_and_startup_backfill_is_idempotent() {
        let connection = Connection::open_in_memory().expect("memory db");
        initialize_schema(&connection).expect("schema");
        connection
            .execute_batch(
                "INSERT INTO libraries(id, path, name) VALUES('library-1', 'D:/Music', 'Music');
                 INSERT INTO artists(id, name) VALUES('artist-1', 'Artist');
                 INSERT INTO albums(id, title, album_artist, artist_id)
                   VALUES('album-1', 'Release', 'Artist', 'artist-1');
                 INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path)
                   VALUES('track-1', 'library-1', 'artist-1', 'album-1', 'Track', 'D:/Music/track.flac');",
            )
            .expect("fixtures");

        let first = jobs::enqueue_missing_artist_identity_backfill_jobs(&connection)
            .expect("first backfill");
        let second = jobs::enqueue_missing_artist_identity_backfill_jobs(&connection)
            .expect("second backfill");
        assert_eq!(first, 1);
        assert_eq!(second, 1);
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM post_scan_jobs WHERE job_type='enrich_artist_external_ids' AND status='pending'"
            ),
            1
        );

        connection
            .execute(
                "UPDATE artists SET lastfm_mbid='m', deezer_artist_id='d', spotify_artist_id='s', discogs_artist_id='c' WHERE id='artist-1'",
                [],
            )
            .unwrap();
        assert_eq!(
            jobs::enqueue_missing_artist_identity_backfill_jobs(&connection).unwrap(),
            0
        );

        connection
            .execute("DELETE FROM post_scan_jobs", [])
            .unwrap();
        jobs::enqueue_default_music_post_scan_jobs(
            &connection,
            &music::coerce_entity_id("library-1"),
        )
        .unwrap();
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM post_scan_jobs WHERE job_type='enrich_artist_external_ids'"
            ),
            1
        );
    }

    #[test]
    fn refresh_library_entity_mappings_rebuilds_optional_mapping_tables() {
        let root = temp_dir("post-scan-mappings");
        let InitializedDatabase { connection, .. } = init_db(&root).expect("db init");
        let library_id = music::coerce_entity_id("lib-mappings");
        connection
            .execute_batch(
                r#"
                CREATE TABLE artist_libraries (
                  artist_id TEXT NOT NULL,
                  library_id TEXT NOT NULL,
                  PRIMARY KEY (artist_id, library_id)
                );
                CREATE TABLE album_libraries (
                  album_id TEXT NOT NULL,
                  library_id TEXT NOT NULL,
                  PRIMARY KEY (album_id, library_id)
                );
                "#,
            )
            .expect("mapping tables");
        connection
            .execute(
                "INSERT INTO libraries(id, path, name, library_type) VALUES(?1, ?2, ?3, 'music')",
                params![library_id, r"D:\Music", "Mapped Music"],
            )
            .expect("library");
        connection
            .execute(
                "INSERT INTO artists(id, name) VALUES('artist-1', 'Artist')",
                [],
            )
            .expect("artist");
        connection
            .execute(
                "INSERT INTO albums(id, title, artist_id, album_artist) VALUES('album-1', 'Album', 'artist-1', 'Artist')",
                [],
            )
            .expect("album");
        connection
            .execute(
                "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_name, album_artist, genre, composer, duration, file_path, file_size)
                 VALUES('track-1', ?1, 'artist-1', 'album-1', 'Track', 'track.mp3', 'Artist', '', '', 0, ?2, 123)",
                params![library_id, r"D:\Music\Artist\Album\track.mp3"],
            )
            .expect("track");

        jobs::refresh_library_entity_mappings(&connection, &library_id).expect("refresh mappings");

        assert_eq!(
            query_single_i64(&connection, "SELECT COUNT(*) FROM artist_libraries"),
            1
        );
        assert_eq!(
            query_single_i64(&connection, "SELECT COUNT(*) FROM album_libraries"),
            1
        );
    }

    #[test]
    fn tracked_migration_adds_music_metadata_edit_columns() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE artists (
                  id TEXT PRIMARY KEY,
                  name TEXT NOT NULL
                );
                CREATE TABLE albums (
                  id TEXT PRIMARY KEY,
                  title TEXT NOT NULL,
                  album_artist TEXT NOT NULL DEFAULT ''
                );
                "#,
            )
            .expect("seed schema");

        run_tracked_migrations(&connection).expect("migrate");

        assert!(column_exists(&connection, "artists", "description").expect("artist description"));
        assert!(column_exists(&connection, "artists", "metadata_locked").expect("artist locked"));
        assert!(column_exists(&connection, "albums", "year").expect("album year"));
        assert!(column_exists(&connection, "albums", "genre").expect("album genre"));
        assert!(column_exists(&connection, "albums", "description").expect("album description"));
        assert!(column_exists(&connection, "albums", "release_type").expect("album release type"));
        assert!(column_exists(&connection, "albums", "metadata_locked").expect("album locked"));
    }

    #[test]
    fn artist_external_identity_schema_is_fresh_upgrade_safe_and_idempotent() {
        let fresh = Connection::open_in_memory().expect("fresh db");
        initialize_schema(&fresh).expect("fresh schema");
        for column in [
            "lastfm_mbid",
            "lastfm_canonical_name",
            "lastfm_identity_checked_at",
            "deezer_artist_id",
            "deezer_identity_checked_at",
            "spotify_artist_id",
            "spotify_identity_checked_at",
            "discogs_artist_id",
            "discogs_identity_checked_at",
        ] {
            assert!(column_exists(&fresh, "artists", column).expect("identity column"));
        }
        for index in [
            "idx_artists_lastfm_mbid",
            "idx_artists_deezer_artist_id",
            "idx_artists_spotify_artist_id",
            "idx_artists_discogs_artist_id",
        ] {
            assert_eq!(
                query_single_i64(
                    &fresh,
                    &format!(
                        "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='{index}'"
                    ),
                ),
                1
            );
        }

        let upgrade = Connection::open_in_memory().expect("upgrade db");
        upgrade
            .execute_batch(
                "CREATE TABLE schema_migrations (
                   id TEXT PRIMARY KEY,
                   applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                 );
                 CREATE TABLE artists (
                   id TEXT PRIMARY KEY,
                   name TEXT NOT NULL,
                   description TEXT,
                   metadata_locked INTEGER NOT NULL DEFAULT 0,
                   track_count INTEGER NOT NULL DEFAULT 0,
                   album_count INTEGER NOT NULL DEFAULT 0,
                   play_count INTEGER NOT NULL DEFAULT 0
                 );
                 INSERT INTO artists(id, name) VALUES('artist-1', 'Existing Artist');",
            )
            .expect("old schema");
        initialize_schema(&upgrade).expect("full upgrade initialization");
        initialize_schema(&upgrade).expect("idempotent full initialization");
        assert_eq!(
            query_single_text(&upgrade, "SELECT name FROM artists WHERE id='artist-1'"),
            "Existing Artist"
        );
        assert!(column_exists(&upgrade, "artists", "lastfm_mbid").expect("upgraded column"));
        assert_eq!(
            query_single_i64(
                &upgrade,
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_artists_lastfm_mbid'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &upgrade,
                "SELECT COUNT(*) FROM schema_migrations
                 WHERE id='2026-08-17-artist-external-identities'"
            ),
            1
        );
    }

    #[test]
    fn radio_metadata_schema_is_fresh_upgrade_safe_and_idempotent() {
        let fresh = Connection::open_in_memory().expect("fresh db");
        initialize_schema(&fresh).expect("fresh schema");
        for table in ["track_tags", "track_tag_sync", "album_styles"] {
            assert!(table_exists(&fresh, table), "{table} exists");
        }
        for column in ["kind", "bucket", "weight"] {
            assert!(column_exists(&fresh, "artist_styles", column).expect("style column"));
        }
        for column in ["musicbrainz_artist_id", "musicbrainz_identity_checked_at"] {
            assert!(column_exists(&fresh, "artists", column).expect("mb column"));
        }

        // An upgrade DB whose artist_styles predates the new columns keeps its rows.
        let upgrade = Connection::open_in_memory().expect("upgrade db");
        upgrade
            .execute_batch(
                "CREATE TABLE schema_migrations (
                   id TEXT PRIMARY KEY,
                   applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                 );
                 CREATE TABLE artists (id TEXT PRIMARY KEY, name TEXT NOT NULL);
                 CREATE TABLE artist_styles (
                   artist_id TEXT NOT NULL,
                   style TEXT NOT NULL COLLATE NOCASE,
                   updated_at TEXT NOT NULL DEFAULT (datetime('now')),
                   PRIMARY KEY (artist_id, style)
                 );
                 INSERT INTO artists(id, name) VALUES('a1', 'Artist');
                 INSERT INTO artist_styles(artist_id, style) VALUES('a1', 'trip-hop');",
            )
            .expect("old schema");
        ensure_radio_metadata_schema(&upgrade).expect("first run");
        ensure_radio_metadata_schema(&upgrade).expect("idempotent second run");
        assert_eq!(
            query_single_text(
                &upgrade,
                "SELECT style || '/' || kind FROM artist_styles WHERE artist_id='a1'"
            ),
            "trip-hop/genre"
        );
        assert!(column_exists(&upgrade, "artists", "musicbrainz_artist_id").expect("mb column"));
        // No tracks/albums tables in this fixture: their tables are skipped, not an error.
        assert!(!table_exists(&upgrade, "track_tags"));
    }

    #[test]
    fn reset_orphaned_scan_jobs_moves_running_to_pending() {
        let root = temp_dir("orphan-scan");
        let InitializedDatabase { connection, .. } = init_db(&root).expect("db init");
        connection
            .execute(
                "INSERT INTO libraries(id, path, name) VALUES('lib-orphan', 'D:\\Music', 'Music')",
                [],
            )
            .expect("library");
        connection
            .execute(
                "INSERT INTO scan_jobs(id, library_id, status) VALUES('sj-running', 'lib-orphan', 'running')",
                [],
            )
            .expect("running scan job");
        connection
            .execute(
                "INSERT INTO scan_jobs(id, library_id, status) VALUES('sj-pending', 'lib-orphan', 'pending')",
                [],
            )
            .expect("pending scan job");

        let reset = jobs::reset_orphaned_scan_jobs(&connection).expect("reset");
        assert_eq!(reset, 1);
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT status FROM scan_jobs WHERE id='sj-running'"
            ),
            "pending"
        );
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT status FROM scan_jobs WHERE id='sj-pending'"
            ),
            "pending"
        );
    }

    #[test]
    fn reset_orphaned_post_scan_jobs_marks_running_as_failed() {
        let root = temp_dir("orphan-post-scan");
        let InitializedDatabase { connection, .. } = init_db(&root).expect("db init");
        connection
            .execute(
                "INSERT INTO libraries(id, path, name) VALUES('lib-ops', 'D:\\Music', 'Music')",
                [],
            )
            .expect("library");
        connection
            .execute(
                "INSERT INTO post_scan_jobs(id, library_id, job_type, status)
                 VALUES('psj-running', 'lib-ops', 'cache_artist_images', 'running')",
                [],
            )
            .expect("running post-scan job");
        connection
            .execute(
                "INSERT INTO post_scan_jobs(id, library_id, job_type, status)
                 VALUES('psj-pending', 'lib-ops', 'cache_album_images', 'pending')",
                [],
            )
            .expect("pending post-scan job");

        let reset = jobs::reset_orphaned_post_scan_jobs(&connection).expect("reset");
        assert_eq!(reset, 1);
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT status FROM post_scan_jobs WHERE id='psj-running'"
            ),
            "failed"
        );
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT status FROM post_scan_jobs WHERE id='psj-pending'"
            ),
            "pending"
        );
    }

    #[test]
    fn claim_scan_job_runs_the_requested_library_even_behind_an_older_pending_job() {
        let root = temp_dir("claim-scan-job");
        let InitializedDatabase { connection, .. } = init_db(&root).expect("db init");
        connection
            .execute(
                "INSERT INTO libraries(id, path, name) VALUES('lib-a', 'D:\\A', 'A')",
                [],
            )
            .expect("library a");
        connection
            .execute(
                "INSERT INTO libraries(id, path, name) VALUES('lib-b', 'D:\\B', 'B')",
                [],
            )
            .expect("library b");
        // Library B's job was queued first (e.g. a due schedule), so a naive
        // FIFO claim would pick it over whatever the user just clicked.
        connection
            .execute(
                "INSERT INTO scan_jobs(id, library_id, status, created_at) VALUES('sj-b', 'lib-b', 'pending', '2026-01-01 00:00:00')",
                [],
            )
            .expect("library b job");
        connection
            .execute(
                "INSERT INTO scan_jobs(id, library_id, status, created_at) VALUES('sj-a', 'lib-a', 'pending', '2026-01-02 00:00:00')",
                [],
            )
            .expect("library a job");

        let claimed = jobs::claim_scan_job(&connection, &music::coerce_entity_id("sj-a"))
            .expect("claim")
            .expect("job claimed");
        assert_eq!(claimed.job_id, music::coerce_entity_id("sj-a"));
        assert_eq!(claimed.library_id, music::coerce_entity_id("lib-a"));
        assert_eq!(
            query_single_text(&connection, "SELECT status FROM scan_jobs WHERE id='sj-a'"),
            "running"
        );
        assert_eq!(
            query_single_text(&connection, "SELECT status FROM scan_jobs WHERE id='sj-b'"),
            "pending"
        );
    }

    #[test]
    fn manual_scan_reuses_and_claims_the_library_scheduled_pending_job() {
        let root = temp_dir("manual-scheduled-scan");
        let InitializedDatabase { connection, .. } = init_db(&root).expect("db init");
        connection
            .execute(
                "INSERT INTO libraries(id, path, name) VALUES('lib-scheduled', 'D:\\Music', 'Scheduled')",
                [],
            )
            .expect("library");
        connection
            .execute(
                "INSERT INTO scan_jobs(id, library_id, status) VALUES('scheduled-job', 'lib-scheduled', 'pending')",
                [],
            )
            .expect("scheduled job");

        let job_id = jobs::enqueue_scan_job(&connection, "lib-scheduled").expect("manual enqueue");
        assert_eq!(job_id, music::coerce_entity_id("scheduled-job"));

        let claimed = jobs::claim_scan_job(&connection, &job_id)
            .expect("claim")
            .expect("job claimed");
        assert_eq!(claimed.library_id, music::coerce_entity_id("lib-scheduled"));
        assert_eq!(
            query_single_text(
                &connection,
                "SELECT status FROM scan_jobs WHERE id='scheduled-job'"
            ),
            "running"
        );
    }

    #[test]
    fn prune_orphaned_music_entities_removes_trackless_albums_and_artists() {
        let root = temp_dir("orphan-music");
        let InitializedDatabase { connection, .. } = init_db(&root).expect("db init");
        connection
            .execute(
                "INSERT INTO libraries(id, path, name) VALUES('lib-orphan-music', 'D:\\Music', 'Music')",
                [],
            )
            .expect("library");
        // Real artist with a real album and a track: must survive.
        connection
            .execute(
                "INSERT INTO artists(id, name) VALUES('artist-real', 'Solarstone')",
                [],
            )
            .expect("real artist");
        connection
            .execute(
                "INSERT INTO albums(id, title, artist_id, album_artist) VALUES('album-real', 'The Impressions Ep', 'artist-real', 'Solarstone')",
                [],
            )
            .expect("real album");
        connection
            .execute(
                "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_name, album_artist, genre, composer, duration, file_path, file_size)
                 VALUES('track-real', 'lib-orphan-music', 'artist-real', 'album-real', 'Track', 'track.flac', 'Solarstone', '', '', 0, 'D:\\Music\\track.flac', 1)",
                [],
            )
            .expect("real track");
        // Stale folder-name artist/album left behind after a rescan reassigned the track: must be pruned.
        connection
            .execute(
                "INSERT INTO artists(id, name) VALUES('artist-stale', 'Singles and EPs')",
                [],
            )
            .expect("stale artist");
        connection
            .execute(
                "INSERT INTO albums(id, title, artist_id, album_artist) VALUES('album-stale', '(1998) Solarstone - The Impressions Ep', 'artist-stale', 'Singles and EPs')",
                [],
            )
            .expect("stale album");
        // Locked artist with no tracks/albums: must survive despite being orphaned.
        connection
            .execute(
                "INSERT INTO artists(id, name, metadata_locked) VALUES('artist-locked', 'Kept On Purpose', 1)",
                [],
            )
            .expect("locked artist");

        let (albums_pruned, artists_pruned) =
            jobs::prune_orphaned_music_entities(&connection).expect("prune");
        assert_eq!(albums_pruned, 1);
        assert_eq!(artists_pruned, 1);
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM albums WHERE id='album-real'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM artists WHERE id='artist-real'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM artists WHERE id='artist-locked'"
            ),
            1
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM albums WHERE id='album-stale'"
            ),
            0
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM artists WHERE id='artist-stale'"
            ),
            0
        );
    }

    #[test]
    fn browse_performance_indexes_exist_and_are_used_by_list_artists() {
        let connection = Connection::open_in_memory().expect("memory db");
        initialize_schema(&connection).expect("schema");

        for index in [
            "idx_albums_artist_id",
            "idx_playlist_tracks_track",
            "idx_track_ratings_track",
            "idx_play_history_track",
            "idx_crossfade_overrides_entity",
        ] {
            assert_eq!(
                query_single_i64(
                    &connection,
                    &format!(
                        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = '{index}'"
                    ),
                ),
                1,
                "missing index {index}"
            );
        }

        // The albums.artist_id correlated subquery that list_artists runs must
        // plan as an indexed SEARCH, not a full SCAN of albums per artist row.
        let mut stmt = connection
            .prepare(
                "EXPLAIN QUERY PLAN \
                 SELECT ar.id, \
                   (SELECT COUNT(*) FROM albums oal2 WHERE oal2.artist_id = ar.id) AS album_count \
                 FROM artists ar",
            )
            .expect("prepare plan");
        let details: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(3))
            .expect("plan rows")
            .collect::<Result<_, _>>()
            .expect("plan detail");

        let albums_step = details
            .iter()
            .find(|detail| detail.contains("albums"))
            .expect("plan mentions albums");
        assert!(
            albums_step.contains("SEARCH") && albums_step.contains("idx_albums_artist_id"),
            "expected indexed SEARCH on albums, got: {albums_step}"
        );
    }

    #[test]
    fn browse_performance_migration_dedupes_crossfade_overrides() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch(
                r#"
                CREATE TABLE schema_migrations (
                  id TEXT PRIMARY KEY,
                  applied_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                CREATE TABLE crossfade_overrides (
                  id TEXT PRIMARY KEY,
                  entity_type TEXT NOT NULL,
                  entity_id TEXT NOT NULL,
                  mode TEXT NOT NULL,
                  duration INTEGER NOT NULL DEFAULT 2
                );
                INSERT INTO crossfade_overrides(id, entity_type, entity_id, mode, duration)
                VALUES ('a', 'album', 'x', 'crossfade', 2),
                       ('b', 'album', 'x', 'off', 3),
                       ('c', 'album', 'y', 'off', 4);
                "#,
            )
            .expect("legacy fixture");

        ensure_browse_performance_indexes(&connection).expect("migrate");

        assert_eq!(
            query_single_i64(&connection, "SELECT COUNT(*) FROM crossfade_overrides"),
            2
        );
        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_crossfade_overrides_entity'"
            ),
            1
        );
    }

    #[test]
    fn browse_performance_migration_skips_missing_tables_and_columns() {
        let connection = Connection::open_in_memory().expect("memory db");
        connection
            .execute_batch("CREATE TABLE albums (id TEXT PRIMARY KEY, title TEXT NOT NULL);")
            .expect("legacy fixture");

        // albums predates artist_id here, and none of the other tables exist.
        ensure_browse_performance_indexes(&connection).expect("migrate");

        assert_eq!(
            query_single_i64(
                &connection,
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_albums_artist_id'"
            ),
            0
        );
    }

    fn query_single_text(connection: &Connection, sql: &str) -> String {
        connection
            .query_row(sql, [], |row| row.get::<_, String>(0))
            .expect("query row")
    }

    fn query_single_i64(connection: &Connection, sql: &str) -> i64 {
        connection
            .query_row(sql, [], |row| row.get::<_, i64>(0))
            .expect("query row")
    }

    fn temp_dir(prefix: &str) -> PathBuf {
        let mut path = env::temp_dir();
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        path.push(format!("boogiebox-rs-db-{prefix}-{nanos}"));
        path
    }
}
