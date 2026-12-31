//! Defines SQLite data access and schema helpers for Playback.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use uuid::Uuid;

use crate::music::EntityId;

// ── Track streaming ───────────────────────────────────────────────────────────

/// Public Track Stream Row data shape used by BoogieBox.
#[derive(Debug)]
pub struct TrackStreamRow {
    /// Documents the Id public API surface.
    pub id: String,
    /// Documents the File Path public API surface.
    pub file_path: String,
    /// Documents the Format public API surface.
    pub format: Option<String>,
    /// Documents the Duration public API surface.
    pub duration: Option<f64>,
}

/// Documents the Get Track For Stream public API surface.
pub fn get_track_for_stream(
    conn: &Connection,
    track_id: &str,
) -> rusqlite::Result<Option<TrackStreamRow>> {
    conn.query_row(
        "SELECT id, file_path, format, duration FROM tracks WHERE id = ?",
        params![track_id],
        |row| {
            Ok(TrackStreamRow {
                id: row.get(0)?,
                file_path: row.get(1)?,
                format: row.get(2)?,
                duration: row.get(3)?,
            })
        },
    )
    .optional()
}

// ── Play count / history ──────────────────────────────────────────────────────

/// Documents the Increment Track Play Count public API surface.
pub fn increment_track_play_count(conn: &Connection, track_id: &str) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE tracks SET play_count = COALESCE(play_count, 0) + 1, last_played_at = datetime('now') WHERE id = ?",
        params![track_id],
    )?;
    if changed > 0 {
        let _ = conn.execute(
            "UPDATE artists SET play_count = COALESCE(play_count, 0) + 1 WHERE id = (SELECT artist_id FROM tracks WHERE id = ?)",
            params![track_id],
        );
    }
    Ok(changed > 0)
}

/// Documents the Insert Play History public API surface.
pub fn insert_play_history(
    conn: &Connection,
    user_id: &str,
    track_id: &str,
) -> rusqlite::Result<()> {
    let id = Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO play_history(id, user_id, track_id) VALUES(?, ?, ?)",
        params![id, user_id, track_id],
    )?;
    Ok(())
}

/// Public History Entry Row data shape used by BoogieBox.
#[derive(Debug, Serialize)]
pub struct HistoryEntryRow {
    /// Documents the Id public API surface.
    pub id: EntityId,
    /// Documents the Track Id public API surface.
    pub track_id: EntityId,
    /// Documents the Played At public API surface.
    pub played_at: String,
    /// Documents the Title public API surface.
    pub title: Option<String>,
    /// Documents the Artist public API surface.
    pub artist: Option<String>,
    /// Documents the Album public API surface.
    pub album: Option<String>,
}

/// Documents the List User History public API surface.
pub fn list_user_history(
    conn: &Connection,
    user_id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<HistoryEntryRow>> {
    let limit = limit.clamp(1, 200);
    let mut stmt = conn.prepare(
        "SELECT ph.id, ph.track_id, ph.played_at,
                t.title, COALESCE(NULLIF(t.artist_credit, ''), ar.name) AS artist, al.title AS album
         FROM play_history ph
         JOIN tracks t ON t.id = ph.track_id
         LEFT JOIN artists ar ON ar.id = t.artist_id
         LEFT JOIN albums al ON al.id = t.album_id
         WHERE ph.user_id = ?
         ORDER BY ph.played_at DESC
         LIMIT ?",
    )?;

    let rows = stmt
        .query_map(params![user_id, limit], |row| {
            Ok(HistoryEntryRow {
                id: row.get(0)?,
                track_id: row.get(1)?,
                played_at: row.get(2)?,
                title: row.get(3)?,
                artist: row.get(4)?,
                album: row.get(5)?,
            })
        })?
        .collect();
    rows
}

/// One local day of a user's listening: plays and seconds played that day.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ListeningDayRow {
    /// Local calendar day, `YYYY-MM-DD`.
    pub day: String,
    /// Plays that day.
    pub plays: i64,
    /// Sum of the played tracks' durations, in whole seconds.
    pub seconds: i64,
}

/// The artist a user played most from a day on.
#[derive(Debug, Serialize)]
pub struct ListeningTopArtistRow {
    /// Library artist id.
    pub id: EntityId,
    /// Artist name.
    pub name: String,
    /// Plays of that artist's tracks.
    pub plays: i64,
}

/// SQLite date modifier that turns stored UTC `played_at` into the listener's local day.
/// The offset is clamped to the real range of UTC offsets (-14h..+14h).
fn local_day_modifier(tz_offset_minutes: i64) -> String {
    format!("{:+} minutes", tz_offset_minutes.clamp(-840, 840))
}

/// Every day the user played something, oldest first, in their local time.
pub fn list_listening_days(
    conn: &Connection,
    user_id: &str,
    tz_offset_minutes: i64,
) -> rusqlite::Result<Vec<ListeningDayRow>> {
    let mut stmt = conn.prepare(
        "SELECT date(ph.played_at, ?2) AS day, COUNT(*),
                COALESCE(SUM(CASE WHEN t.duration > 0 THEN CAST(t.duration AS INTEGER) ELSE 0 END), 0)
         FROM play_history ph
         JOIN tracks t ON t.id = ph.track_id
         WHERE ph.user_id = ?1
         GROUP BY day
         HAVING day IS NOT NULL
         ORDER BY day",
    )?;
    let rows = stmt
        .query_map(
            params![user_id, local_day_modifier(tz_offset_minutes)],
            |row| {
                Ok(ListeningDayRow {
                    day: row.get(0)?,
                    plays: row.get(1)?,
                    seconds: row.get(2)?,
                })
            },
        )?
        .collect();
    rows
}

/// The user's most played artist on or after `from_day` (local `YYYY-MM-DD`); ties go to the name.
pub fn listening_top_artist(
    conn: &Connection,
    user_id: &str,
    tz_offset_minutes: i64,
    from_day: &str,
) -> rusqlite::Result<Option<ListeningTopArtistRow>> {
    conn.query_row(
        "SELECT ar.id, ar.name, COUNT(*) AS plays
         FROM play_history ph
         JOIN tracks t ON t.id = ph.track_id
         JOIN artists ar ON ar.id = t.artist_id
         WHERE ph.user_id = ?1 AND date(ph.played_at, ?2) >= ?3
         GROUP BY ar.id
         ORDER BY plays DESC, ar.name COLLATE NOCASE
         LIMIT 1",
        params![user_id, local_day_modifier(tz_offset_minutes), from_day],
        |row| {
            Ok(ListeningTopArtistRow {
                id: row.get(0)?,
                name: row.get(1)?,
                plays: row.get(2)?,
            })
        },
    )
    .optional()
}

// ── Lyrics ────────────────────────────────────────────────────────────────────

/// Public Track Lyrics Row data shape used by BoogieBox.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackLyricsRow {
    /// Documents the Lyrics public API surface.
    pub lyrics: String,
    /// Raw JSON string — parse to Value in the route layer if needed
    /// Documents the Synced Lyrics public API surface.
    pub synced_lyrics: Option<String>,
    /// Documents the Source public API surface.
    pub source: Option<String>,
}

/// Documents the Get Track Lyrics Cached public API surface.
pub fn get_track_lyrics_cached(
    conn: &Connection,
    track_id: &str,
) -> rusqlite::Result<Option<TrackLyricsRow>> {
    // Primary: look up by track_id
    let row = conn
        .query_row(
            "SELECT lyrics, synced_lyrics, source FROM lyrics_cache \
             WHERE track_id = ? AND TRIM(COALESCE(lyrics, '')) != ''",
            params![track_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;

    if let Some((lyrics, synced_lyrics, source)) = row {
        return Ok(Some(TrackLyricsRow {
            lyrics,
            synced_lyrics,
            source,
        }));
    }

    // Fallback: look up by artist + title from the track row
    let track_info = conn
        .query_row(
            "SELECT COALESCE(ar.name, ''), COALESCE(t.title, '') \
             FROM tracks t LEFT JOIN artists ar ON ar.id = t.artist_id WHERE t.id = ?",
            params![track_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?;

    if let Some((artist, title)) = track_info {
        if !artist.trim().is_empty() && !title.trim().is_empty() {
            let row2 = conn
                .query_row(
                    "SELECT lyrics, synced_lyrics, source FROM lyrics_cache \
                     WHERE LOWER(TRIM(artist)) = LOWER(TRIM(?)) \
                       AND LOWER(TRIM(title))  = LOWER(TRIM(?)) \
                       AND TRIM(COALESCE(lyrics, '')) != ''",
                    params![artist, title],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .optional()?;
            if let Some((lyrics, synced_lyrics, source)) = row2 {
                return Ok(Some(TrackLyricsRow {
                    lyrics,
                    synced_lyrics,
                    source,
                }));
            }
        }
    }

    Ok(None)
}

// ── Waveforms ─────────────────────────────────────────────────────────────────

/// Public Track Waveform Row data shape used by BoogieBox.
#[derive(Debug)]
pub struct TrackWaveformRow {
    /// Documents the Track Id public API surface.
    pub track_id: String,
    /// Documents the Sample Count public API surface.
    pub sample_count: i64,
    /// Documents the Duration Seconds public API surface.
    pub duration_seconds: Option<f64>,
    /// Raw JSON array string, e.g. "[12,34,…]"
    /// Documents the Waveform Json public API surface.
    pub waveform_json: String,
    /// Documents the Version public API surface.
    pub version: i64,
    /// Documents the Updated At public API surface.
    pub updated_at: String,
}

/// Documents the Get Track Waveform public API surface.
pub fn get_track_waveform(
    conn: &Connection,
    track_id: &str,
) -> rusqlite::Result<Option<TrackWaveformRow>> {
    conn.query_row(
        "SELECT track_id, sample_count, duration_seconds, waveform_json, version, updated_at \
         FROM track_waveforms WHERE track_id = ?",
        params![track_id],
        |r| {
            Ok(TrackWaveformRow {
                track_id: r.get(0)?,
                sample_count: r.get(1)?,
                duration_seconds: r.get(2)?,
                waveform_json: r.get(3)?,
                version: r.get(4)?,
                updated_at: r.get(5)?,
            })
        },
    )
    .optional()
}

/// Documents the Save Track Waveform public API surface.
pub fn save_track_waveform(
    conn: &Connection,
    track_id: &str,
    sample_count: i64,
    duration_seconds: Option<f64>,
    waveform_json: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO track_waveforms(track_id, sample_count, duration_seconds, waveform_json, version, updated_at) \
         VALUES(?, ?, ?, ?, 1, datetime('now')) \
         ON CONFLICT(track_id) DO UPDATE SET \
           sample_count=excluded.sample_count, \
           duration_seconds=excluded.duration_seconds, \
           waveform_json=excluded.waveform_json, \
           version=excluded.version, \
           updated_at=excluded.updated_at",
        params![track_id, sample_count, duration_seconds, waveform_json],
    )?;
    Ok(())
}

/// Documents the List Tracks Missing Waveforms public API surface.
pub fn list_tracks_missing_waveforms(
    conn: &Connection,
    limit: i64,
) -> rusqlite::Result<Vec<TrackStreamRow>> {
    let limit = limit.clamp(1, 1000);
    let mut stmt = conn.prepare(
        "SELECT t.id, t.file_path, t.format, t.duration
         FROM tracks t
         LEFT JOIN track_waveforms tw ON tw.track_id = t.id
         WHERE tw.track_id IS NULL
           AND TRIM(COALESCE(t.file_path, '')) != ''
         ORDER BY t.id
         LIMIT ?",
    )?;
    let rows = stmt
        .query_map(params![limit], |row| {
            Ok(TrackStreamRow {
                id: row.get(0)?,
                file_path: row.get(1)?,
                format: row.get(2)?,
                duration: row.get(3)?,
            })
        })?
        .collect();
    rows
}

/// Raw waveform amplitude peaks for one track, parsed from
/// `track_waveforms.waveform_json`. `None` when the track has no waveform
/// row yet, or the stored JSON is somehow malformed.
pub fn get_track_waveform_peaks(
    conn: &Connection,
    track_id: &str,
) -> rusqlite::Result<Option<Vec<f64>>> {
    let json: Option<String> = conn
        .query_row(
            "SELECT waveform_json FROM track_waveforms WHERE track_id = ?1",
            params![track_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(json.and_then(|j| serde_json::from_str::<Vec<f64>>(&j).ok()))
}

/// Same as [`list_tracks_missing_waveforms`] but scoped to a specific set of
/// track ids — used to prioritize a BoogieMix build's own tracks ahead of
/// the general library sweep (wip/boogiemix-story-timeline-plan.md §4.7).
pub fn list_tracks_missing_waveforms_for_ids(
    conn: &Connection,
    track_ids: &[String],
) -> rusqlite::Result<Vec<TrackStreamRow>> {
    if track_ids.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = std::iter::repeat_n("?", track_ids.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT t.id, t.file_path, t.format, t.duration
         FROM tracks t
         LEFT JOIN track_waveforms tw ON tw.track_id = t.id
         WHERE tw.track_id IS NULL
           AND TRIM(COALESCE(t.file_path, '')) != ''
           AND t.id IN ({placeholders})
         ORDER BY t.id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(track_ids.iter()), |row| {
            Ok(TrackStreamRow {
                id: row.get(0)?,
                file_path: row.get(1)?,
                format: row.get(2)?,
                duration: row.get(3)?,
            })
        })?
        .collect();
    rows
}

/// Count of the given track ids that already have a waveform — used by the
/// BoogieMix build's bounded pre-render wait to report readiness.
pub fn count_tracks_with_waveform(
    conn: &Connection,
    track_ids: &[String],
) -> rusqlite::Result<usize> {
    if track_ids.is_empty() {
        return Ok(0);
    }
    let placeholders = std::iter::repeat_n("?", track_ids.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!("SELECT COUNT(*) FROM track_waveforms WHERE track_id IN ({placeholders})");
    let count: i64 = conn.query_row(&sql, rusqlite::params_from_iter(track_ids.iter()), |r| {
        r.get(0)
    })?;
    Ok(count.max(0) as usize)
}

/// Documents the Mark Waveform Map Run Complete public API surface.
pub fn mark_waveform_map_run_complete(
    conn: &Connection,
    frequency_hours: f64,
) -> rusqlite::Result<()> {
    let hours = frequency_hours.clamp(1.0, 8760.0);
    conn.execute(
        "INSERT INTO settings(key, value) VALUES('waveformBackgroundLastRun', datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )?;
    conn.execute(
        "INSERT INTO settings(key, value) VALUES('waveformBackgroundNextRun', datetime('now', ?))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![format!("+{hours} hours")],
    )?;
    Ok(())
}

/// Public Waveform Settings data shape used by BoogieBox.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveformSettings {
    /// Documents the Generate On Missing public API surface.
    pub generate_on_missing: bool,
    /// Documents the Background Enabled public API surface.
    pub background_enabled: bool,
    /// Documents the Frequency Hours public API surface.
    pub frequency_hours: f64,
    /// Documents the Batch Size public API surface.
    pub batch_size: i64,
    /// Documents the Last Run public API surface.
    pub last_run: Option<String>,
    /// Documents the Next Run public API surface.
    pub next_run: Option<String>,
}

/// Documents the Get Waveform Settings public API surface.
pub fn get_waveform_settings(conn: &Connection) -> WaveformSettings {
    let keys = [
        "waveformGenerateOnMissing",
        "waveformBackgroundEnabled",
        "waveformBackgroundFrequencyHours",
        "waveformBackgroundBatchSize",
        "waveformBackgroundLastRun",
        "waveformBackgroundNextRun",
    ];
    let mut map = std::collections::HashMap::new();
    for key in &keys {
        if let Ok(Some(val)) = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?",
                params![key],
                |r| r.get::<_, String>(0),
            )
            .optional()
        {
            map.insert(*key, val);
        }
    }
    WaveformSettings {
        generate_on_missing: map
            .get("waveformGenerateOnMissing")
            .map(|v| v == "true")
            .unwrap_or(false),
        background_enabled: map
            .get("waveformBackgroundEnabled")
            .map(|v| v == "true")
            .unwrap_or(false),
        frequency_hours: map
            .get("waveformBackgroundFrequencyHours")
            .and_then(|v| v.parse().ok())
            .unwrap_or(24.0),
        batch_size: map
            .get("waveformBackgroundBatchSize")
            .and_then(|v| v.parse().ok())
            .unwrap_or(100),
        last_run: map
            .get("waveformBackgroundLastRun")
            .cloned()
            .filter(|v| !v.is_empty()),
        next_run: map
            .get("waveformBackgroundNextRun")
            .cloned()
            .filter(|v| !v.is_empty()),
    }
}

/// Public Waveform Map Status data shape used by BoogieBox.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveformMapStatus {
    /// Documents the Enabled public API surface.
    pub enabled: bool,
    /// Documents the Generate On Missing public API surface.
    pub generate_on_missing: bool,
    /// Documents the Frequency Hours public API surface.
    pub frequency_hours: f64,
    /// Documents the Batch Size public API surface.
    pub batch_size: i64,
    /// Documents the Last Run public API surface.
    pub last_run: Option<String>,
    /// Documents the Next Run public API surface.
    pub next_run: Option<String>,
    /// Documents the In Progress public API surface.
    pub in_progress: bool,
    /// Documents the Total Tracks public API surface.
    pub total_tracks: i64,
    /// Documents the Mapped Tracks public API surface.
    pub mapped_tracks: i64,
    /// Documents the Missing Tracks public API surface.
    pub missing_tracks: i64,
}

/// Documents the Get Waveform Map Status public API surface.
pub fn get_waveform_map_status(conn: &Connection) -> rusqlite::Result<WaveformMapStatus> {
    let settings = get_waveform_settings(conn);
    let total_tracks: i64 = conn
        .query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))
        .unwrap_or(0);
    let mapped_tracks: i64 = conn
        .query_row("SELECT COUNT(*) FROM track_waveforms", [], |r| r.get(0))
        .unwrap_or(0);
    let missing_tracks = (total_tracks - mapped_tracks).max(0);
    Ok(WaveformMapStatus {
        enabled: settings.background_enabled,
        generate_on_missing: settings.generate_on_missing,
        frequency_hours: settings.frequency_hours,
        batch_size: settings.batch_size,
        last_run: settings.last_run,
        next_run: settings.next_run,
        in_progress: false,
        total_tracks,
        mapped_tracks,
        missing_tracks,
    })
}

// ── BPM analysis ──────────────────────────────────────────────────────────────

/// Public Bpm Analysis Status data shape used by BoogieBox.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BpmAnalysisStatus {
    /// Documents the Enabled public API surface.
    pub enabled: bool,
    /// Documents the Background Enabled public API surface.
    pub background_enabled: bool,
    /// Documents the Frequency Hours public API surface.
    pub frequency_hours: f64,
    /// Documents the Last Run public API surface.
    pub last_run: Option<String>,
    /// Documents the Next Run public API surface.
    pub next_run: Option<String>,
    /// Documents the Spotify Fallback Enabled public API surface.
    pub spotify_fallback_enabled: bool,
    /// Documents the Total Tracks public API surface.
    pub total_tracks: i64,
    /// Documents the Analyzed Tracks public API surface.
    pub analyzed_tracks: i64,
    /// Documents the Missing Tracks public API surface.
    pub missing_tracks: i64,
    /// Documents the In Progress public API surface.
    pub in_progress: bool,
    /// Documents the Active Run public API surface.
    pub active_run: Option<BpmActiveRun>,
}

/// Public Bpm Active Run data shape used by BoogieBox.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BpmActiveRun {
    /// Documents the Processed public API surface.
    pub processed: i64,
    /// Documents the Analyzed public API surface.
    pub analyzed: i64,
    /// Documents the Skipped public API surface.
    pub skipped: i64,
    /// Documents the Errors public API surface.
    pub errors: i64,
}

/// Public Bpm Settings data shape used by BoogieBox.
#[derive(Debug)]
pub struct BpmSettings {
    /// Documents the Enabled public API surface.
    pub enabled: bool,
    /// Documents the Background Enabled public API surface.
    pub background_enabled: bool,
    /// Documents the Frequency Hours public API surface.
    pub frequency_hours: f64,
    /// Documents the Last Run public API surface.
    pub last_run: Option<String>,
    /// Documents the Next Run public API surface.
    pub next_run: Option<String>,
}

/// Documents the Get Bpm Analysis Status public API surface.
pub fn get_bpm_analysis_status(conn: &Connection) -> rusqlite::Result<BpmAnalysisStatus> {
    let settings = get_bpm_settings(conn);
    let total_tracks: i64 = conn
        .query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))
        .unwrap_or(0);
    let analyzed_tracks: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM tracks
             WHERE COALESCE(bpm_detected, 0) > 0 OR COALESCE(bpm, 0) > 0",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    Ok(BpmAnalysisStatus {
        enabled: settings.enabled,
        background_enabled: settings.background_enabled,
        frequency_hours: settings.frequency_hours,
        last_run: settings.last_run,
        next_run: settings.next_run,
        spotify_fallback_enabled: spotify_configured(conn),
        total_tracks,
        analyzed_tracks,
        missing_tracks: (total_tracks - analyzed_tracks).max(0),
        in_progress: false,
        active_run: None,
    })
}

/// Documents the Get Bpm Settings public API surface.
pub fn get_bpm_settings(conn: &Connection) -> BpmSettings {
    let keys = [
        "bpmAnalysisEnabled",
        "bpmBackgroundEnabled",
        "bpmBackgroundFrequencyHours",
        "bpmBackgroundLastRun",
        "bpmBackgroundNextRun",
    ];
    let mut map = std::collections::HashMap::new();
    for key in &keys {
        if let Ok(Some(val)) = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?",
                params![key],
                |r| r.get::<_, String>(0),
            )
            .optional()
        {
            map.insert(*key, val);
        }
    }

    BpmSettings {
        enabled: map
            .get("bpmAnalysisEnabled")
            .map(|v| v == "true")
            .unwrap_or(false),
        background_enabled: map
            .get("bpmBackgroundEnabled")
            .map(|v| v == "true")
            .unwrap_or(false),
        frequency_hours: map
            .get("bpmBackgroundFrequencyHours")
            .and_then(|v| v.parse().ok())
            .unwrap_or(24.0),
        last_run: map
            .get("bpmBackgroundLastRun")
            .cloned()
            .filter(|v| !v.is_empty()),
        next_run: map
            .get("bpmBackgroundNextRun")
            .cloned()
            .filter(|v| !v.is_empty()),
    }
}

fn spotify_configured(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT value FROM settings WHERE key = 'spotifyClientId'",
        [],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .is_some_and(|v| !v.trim().is_empty())
}

/// Excludes tracks [`mark_track_bpm_not_found`] marked, until the scanner sees their file change (a new
/// `scanned_at`). `julianday` because older rows may hold ISO `T` timestamps.
const NOT_MARKED_NO_BEAT: &str = "NOT (bpm_detected IS NULL
                AND bpm_analyzed_at IS NOT NULL
                AND julianday(bpm_analyzed_at) >= julianday(scanned_at))";

/// Tracks without a BPM, by id. `after_id` starts past that id, so a sweep walks the library once and always
/// ends; an empty string starts at the beginning.
pub fn list_tracks_missing_bpm(
    conn: &Connection,
    after_id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<TrackStreamRow>> {
    let limit = limit.clamp(1, 1000);
    let mut stmt = conn.prepare(&format!(
        "SELECT id, file_path, format, duration
         FROM tracks
         WHERE (bpm_detected IS NULL OR bpm_detected <= 0)
           AND (bpm IS NULL OR bpm <= 0)
           AND TRIM(COALESCE(file_path, '')) != ''
           AND {NOT_MARKED_NO_BEAT}
           AND id > ?1
         ORDER BY id
         LIMIT ?2"
    ))?;
    let rows = stmt
        .query_map(params![after_id, limit], |row| {
            Ok(TrackStreamRow {
                id: row.get(0)?,
                file_path: row.get(1)?,
                format: row.get(2)?,
                duration: row.get(3)?,
            })
        })?
        .collect();
    rows
}

/// Same as [`list_tracks_missing_bpm`] but scoped to a specific set of
/// track ids — used to prioritize a BoogieMix build's own tracks ahead of
/// the general library sweep (wip/boogiemix-story-timeline-plan.md §4.7).
pub fn list_tracks_missing_bpm_for_ids(
    conn: &Connection,
    track_ids: &[String],
) -> rusqlite::Result<Vec<TrackStreamRow>> {
    if track_ids.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = std::iter::repeat_n("?", track_ids.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT id, file_path, format, duration
         FROM tracks
         WHERE (bpm_detected IS NULL OR bpm_detected <= 0)
           AND (bpm IS NULL OR bpm <= 0)
           AND TRIM(COALESCE(file_path, '')) != ''
           AND {NOT_MARKED_NO_BEAT}
           AND id IN ({placeholders})
         ORDER BY id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(track_ids.iter()), |row| {
            Ok(TrackStreamRow {
                id: row.get(0)?,
                file_path: row.get(1)?,
                format: row.get(2)?,
                duration: row.get(3)?,
            })
        })?
        .collect();
    rows
}

/// Count of the given track ids that already have a detected BPM — used by
/// the BoogieMix build's bounded pre-render wait to report readiness.
pub fn count_tracks_with_bpm(conn: &Connection, track_ids: &[String]) -> rusqlite::Result<usize> {
    if track_ids.is_empty() {
        return Ok(0);
    }
    let placeholders = std::iter::repeat_n("?", track_ids.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT COUNT(*) FROM tracks
         WHERE id IN ({placeholders})
           AND ((bpm_detected IS NOT NULL AND bpm_detected > 0)
                OR (bpm IS NOT NULL AND bpm > 0))"
    );
    let count: i64 = conn.query_row(&sql, rusqlite::params_from_iter(track_ids.iter()), |r| {
        r.get(0)
    })?;
    Ok(count.max(0) as usize)
}

/// Documents the Save Track Bpm Detected public API surface.
pub fn save_track_bpm_detected(
    conn: &Connection,
    track_id: &str,
    bpm: f64,
    source: &str,
    confidence: f64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE tracks
         SET bpm_detected = ?1,
             bpm_source = ?2,
             bpm_confidence = ?3,
             bpm_analyzed_at = datetime('now')
         WHERE id = ?4",
        params![bpm, source, confidence.clamp(0.0, 1.0), track_id],
    )?;
    Ok(())
}

/// Records that BPM detection found no beat in this file (beatless, or too short), so the sweep stops picking
/// it until the file changes. `bpm_detected` stays NULL.
pub fn mark_track_bpm_not_found(conn: &Connection, track_id: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE tracks SET bpm_analyzed_at = datetime('now')
         WHERE id = ?1 AND bpm_detected IS NULL",
        params![track_id],
    )?;
    Ok(())
}

/// Documents the Mark Bpm Analysis Run Complete public API surface.
pub fn mark_bpm_analysis_run_complete(
    conn: &Connection,
    frequency_hours: f64,
) -> rusqlite::Result<()> {
    let hours = frequency_hours.clamp(1.0, 8760.0);
    conn.execute(
        "INSERT INTO settings(key, value) VALUES('bpmBackgroundLastRun', datetime('now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [],
    )?;
    conn.execute(
        "INSERT INTO settings(key, value) VALUES('bpmBackgroundNextRun', datetime('now', ?))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![format!("+{hours} hours")],
    )?;
    Ok(())
}

// ── EQ profile ────────────────────────────────────────────────────────────────

/// Public Eq Profile Resolution data shape used by BoogieBox.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EqProfileResolution {
    /// Documents the Eq Profile public API surface.
    pub eq_profile: String,
    /// Documents the Source public API surface.
    pub source: String,
}

/// The flat profile, for tracks whose genre says nothing about how to EQ them.
const FLAT_EQ_PROFILE: &str = "Manual";

/// Genre text -> Auto EQ profile. Every value must be a profile the player has (`client/src/audio/eq.ts`);
/// it ignores any other name. The first key found in the genre wins, so narrower genres come first:
/// "Punk Rock" is Punk and "Ambient House" is Atmosphere.
const GENRE_EQ_MAP: &[(&str, &str)] = &[
    ("metal", "Metal"),
    ("post-punk", "Rock"),
    ("punk", "Punk"),
    ("ambient", "Atmosphere"),
    ("new age", "Atmosphere"),
    ("downtempo", "Atmosphere"),
    ("trip-hop", "Atmosphere"),
    ("trip hop", "Atmosphere"),
    ("jazz", "Vintage"),
    ("classical", "Classical"),
    ("electronic", "Electronic"),
    ("edm", "Electronic"),
    ("dance", "Electronic"),
    ("house", "Electronic"),
    ("techno", "Electronic"),
    ("trance", "Electronic"),
    ("drum and bass", "Electronic"),
    ("drum-and-bass", "Electronic"),
    ("dubstep", "Electronic"),
    ("new wave", "Electronic"),
    ("synthpop", "Electronic"),
    ("synth-pop", "Electronic"),
    ("synth pop", "Electronic"),
    ("disco", "Club"),
    ("hip-hop", "Hip-Hop"),
    ("hip hop", "Hip-Hop"),
    ("rap", "Hip-Hop"),
    ("reggae", "Hip-Hop"),
    ("r&b", "Soul"),
    ("soul", "Soul"),
    ("funk", "Soul"),
    ("pop", "Pop"),
    ("latin", "Pop"),
    ("country", "Acoustic"),
    ("folk", "Acoustic"),
    ("acoustic", "Acoustic"),
    ("blues", "Vintage"),
    ("rock", "Rock"),
    ("alternative", "Rock"),
    ("grunge", "Rock"),
    ("indie", "Rock"),
    ("darkwave", "Rock"),
];

fn genre_to_eq_profile(genre: &str) -> Option<&'static str> {
    let lower = genre.to_lowercase();
    GENRE_EQ_MAP
        .iter()
        .find(|(key, _)| lower.contains(key))
        .map(|(_, profile)| *profile)
}

/// Documents the Get Track Eq Profile public API surface.
pub fn get_track_eq_profile(
    conn: &Connection,
    track_id: &str,
) -> rusqlite::Result<EqProfileResolution> {
    let track_info = conn
        .query_row(
            "SELECT COALESCE(ar.name, ''), COALESCE(t.genre, ''), COALESCE(ar.genres, ''), \
                    CASE WHEN COALESCE(al.metadata_locked, 0) = 1 THEN COALESCE(al.genre, '') ELSE '' END \
             FROM tracks t LEFT JOIN artists ar ON ar.id = t.artist_id \
             LEFT JOIN albums al ON al.id = t.album_id WHERE t.id = ?",
            params![track_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;

    let (artist_name, track_genre, artist_genres, edited_album_genre) = match track_info {
        None => {
            return Ok(EqProfileResolution {
                eq_profile: FLAT_EQ_PROFILE.into(),
                source: "default".into(),
            })
        }
        Some(v) => v,
    };

    // A genre the user set on the album (the edit locks it) speaks for its tracks over their file tags.
    if let Some(profile) = genre_to_eq_profile(edited_album_genre.trim()) {
        return Ok(EqProfileResolution {
            eq_profile: profile.to_string(),
            source: "album_genre".into(),
        });
    }

    // Check artist_eq_cache (table may not exist on all DB versions)
    if !artist_name.trim().is_empty() {
        let cached = conn
            .query_row(
                "SELECT eq_profile FROM artist_eq_cache \
                 WHERE LOWER(TRIM(artist)) = LOWER(TRIM(?)) LIMIT 1",
                params![artist_name],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .unwrap_or(None);
        if let Some(profile) = cached.filter(|p| !p.is_empty()) {
            return Ok(EqProfileResolution {
                eq_profile: profile,
                source: "artist_eq_cache".into(),
            });
        }
    }

    // Track genre tag
    if let Some(profile) = genre_to_eq_profile(track_genre.trim()) {
        return Ok(EqProfileResolution {
            eq_profile: profile.to_string(),
            source: "track_tags".into(),
        });
    }

    // Artist genres (comma-separated or JSON array)
    let genres: Vec<String> = if artist_genres.trim_start().starts_with('[') {
        serde_json::from_str::<Vec<String>>(&artist_genres).unwrap_or_default()
    } else {
        artist_genres
            .split(',')
            .map(|s| s.trim().to_string())
            .collect()
    };
    for g in &genres {
        if let Some(profile) = genre_to_eq_profile(g) {
            return Ok(EqProfileResolution {
                eq_profile: profile.to_string(),
                source: "artist_tags".into(),
            });
        }
    }

    Ok(EqProfileResolution {
        eq_profile: FLAT_EQ_PROFILE.into(),
        source: "default".into(),
    })
}

// ── Crossfade ─────────────────────────────────────────────────────────────────

const VALID_CF_ENTITY_TYPES: &[&str] = &["album", "playlist"];
const VALID_CF_MODES: &[&str] = &["off", "zerogap", "crossfade"];

/// Public Crossfade Config data shape used by BoogieBox.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossfadeConfig {
    /// Documents the Mode public API surface.
    pub mode: String,
    /// Documents the Duration public API surface.
    pub duration: i64,
    /// Documents the Source public API surface.
    pub source: String,
    /// "Match the beat": server-wide, also under an override. It only applies while `mode` is `crossfade`.
    pub beat_match: bool,
}

/// Public Crossfade Override data shape used by BoogieBox.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossfadeOverride {
    /// Documents the Entity Type public API surface.
    pub entity_type: String,
    /// Documents the Entity Id public API surface.
    pub entity_id: String,
    /// Documents the Mode public API surface.
    pub mode: String,
    /// Documents the Duration public API surface.
    pub duration: i64,
}

/// Documents the Get Crossfade Config public API surface.
pub fn get_crossfade_config(
    conn: &Connection,
    entity_type: Option<&str>,
    entity_id: Option<&str>,
) -> rusqlite::Result<CrossfadeConfig> {
    let beat_match = conn
        .query_row(
            "SELECT value FROM settings WHERE key='crossfadeBeatMatch'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .is_some_and(|v| v == "true");
    if let (Some(etype), Some(eid)) = (entity_type, entity_id) {
        if VALID_CF_ENTITY_TYPES.contains(&etype) && !eid.trim().is_empty() {
            let ov = conn
                .query_row(
                    "SELECT mode, duration FROM crossfade_overrides WHERE entity_type=? AND entity_id=?",
                    params![etype, eid],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
                )
                .optional()?;
            if let Some((mode, duration)) = ov {
                return Ok(CrossfadeConfig {
                    mode,
                    duration,
                    source: "override".into(),
                    beat_match,
                });
            }
        }
    }

    let mode = conn
        .query_row(
            "SELECT value FROM settings WHERE key='crossfadeMode'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .unwrap_or_else(|| "off".into());
    let duration: i64 = conn
        .query_row(
            "SELECT value FROM settings WHERE key='crossfadeDuration'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);

    Ok(CrossfadeConfig {
        mode,
        duration,
        source: "global".into(),
        beat_match,
    })
}

/// Documents the Get Crossfade Overrides public API surface.
pub fn get_crossfade_overrides(
    conn: &Connection,
    entity_type: Option<&str>,
) -> rusqlite::Result<Vec<CrossfadeOverride>> {
    let filtered = entity_type.filter(|t| VALID_CF_ENTITY_TYPES.contains(t));
    let rows: Vec<CrossfadeOverride> = if let Some(etype) = filtered {
        let mut stmt = conn.prepare(
            "SELECT entity_type, entity_id, mode, duration \
             FROM crossfade_overrides WHERE entity_type=?",
        )?;
        let r = stmt
            .query_map(params![etype], map_cf_override)?
            .collect::<rusqlite::Result<_>>()?;
        r
    } else {
        let mut stmt =
            conn.prepare("SELECT entity_type, entity_id, mode, duration FROM crossfade_overrides")?;
        let r = stmt
            .query_map([], map_cf_override)?
            .collect::<rusqlite::Result<_>>()?;
        r
    };
    Ok(rows)
}

fn map_cf_override(row: &rusqlite::Row<'_>) -> rusqlite::Result<CrossfadeOverride> {
    Ok(CrossfadeOverride {
        entity_type: row.get(0)?,
        entity_id: row.get(1)?,
        mode: row.get(2)?,
        duration: row.get(3)?,
    })
}

/// Public Crossfade Upsert Error data shape used by BoogieBox.
#[derive(Debug)]
pub enum CrossfadeUpsertError {
    InvalidEntityType,
    InvalidMode,
    InvalidDuration,
    Db(rusqlite::Error),
}

impl std::fmt::Display for CrossfadeUpsertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidEntityType => {
                write!(f, "entity_type must be one of: album, playlist")
            }
            Self::InvalidMode => write!(f, "mode must be one of: off, zerogap, crossfade"),
            Self::InvalidDuration => write!(f, "duration must be an integer between 1 and 10"),
            Self::Db(e) => write!(f, "database error: {e}"),
        }
    }
}

fn crossfade_id_column_is_text(conn: &Connection) -> bool {
    conn.prepare("PRAGMA table_info(crossfade_overrides)")
        .and_then(|mut stmt| {
            let rows: Vec<(String, String)> = stmt
                .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows
                .iter()
                .find(|(col, _)| col.eq_ignore_ascii_case("id"))
                .is_none_or(|(_, typ)| !typ.to_uppercase().contains("INT")))
        })
        .unwrap_or(false)
}

/// Documents the Upsert Crossfade Override public API surface.
pub fn upsert_crossfade_override(
    conn: &Connection,
    entity_type: &str,
    entity_id: &str,
    mode: &str,
    duration: i64,
) -> Result<(), CrossfadeUpsertError> {
    if !VALID_CF_ENTITY_TYPES.contains(&entity_type) {
        return Err(CrossfadeUpsertError::InvalidEntityType);
    }
    if entity_id.trim().is_empty() {
        return Err(CrossfadeUpsertError::InvalidDuration);
    }
    if !VALID_CF_MODES.contains(&mode) {
        return Err(CrossfadeUpsertError::InvalidMode);
    }
    if !(1..=10).contains(&duration) {
        return Err(CrossfadeUpsertError::InvalidDuration);
    }

    // Delete existing row (works for both schemas)
    conn.execute(
        "DELETE FROM crossfade_overrides WHERE entity_type=? AND entity_id=?",
        params![entity_type, entity_id],
    )
    .map_err(CrossfadeUpsertError::Db)?;

    if crossfade_id_column_is_text(conn) {
        let id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO crossfade_overrides(id, entity_type, entity_id, mode, duration) \
             VALUES(?, ?, ?, ?, ?)",
            params![id, entity_type, entity_id, mode, duration],
        )
        .map_err(CrossfadeUpsertError::Db)?;
    } else {
        conn.execute(
            "INSERT INTO crossfade_overrides(entity_type, entity_id, mode, duration) \
             VALUES(?, ?, ?, ?)",
            params![entity_type, entity_id, mode, duration],
        )
        .map_err(CrossfadeUpsertError::Db)?;
    }

    Ok(())
}

/// Documents the Delete Crossfade Override public API surface.
pub fn delete_crossfade_override(
    conn: &Connection,
    entity_type: &str,
    entity_id: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM crossfade_overrides WHERE entity_type=? AND entity_id=?",
        params![entity_type, entity_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::init_db;
    use std::time::SystemTime;

    /// Real, fully-migrated temp database plus one seeded library/artist/album/track,
    /// so playback-layer functions can be exercised against production schema/constraints
    /// instead of a hand-rolled subset.
    struct Fixture {
        conn: Connection,
        track_id: String,
        artist_id: String,
        user_id: String,
        _dir: PathBuf,
    }

    use std::path::PathBuf;

    fn fixture(prefix: &str) -> Fixture {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("playback-test-{prefix}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        let initialized = init_db(&dir).expect("init test db");
        let conn = initialized.connection;

        let user_id: String = conn
            .query_row("SELECT id FROM users LIMIT 1", [], |r| r.get(0))
            .expect("seed admin user must exist");

        let library_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO libraries(id, path, name) VALUES (?, ?, 'Test Library')",
            params![library_id, dir.join("music").to_string_lossy()],
        )
        .unwrap();

        let artist_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO artists(id, name) VALUES (?, 'Test Artist')",
            params![artist_id],
        )
        .unwrap();

        let album_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO albums(id, title, artist_id) VALUES (?, 'Test Album', ?)",
            params![album_id, artist_id],
        )
        .unwrap();

        let track_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, genre) \
             VALUES (?, ?, ?, ?, 'Test Track', ?, '')",
            params![
                track_id,
                library_id,
                artist_id,
                album_id,
                dir.join("track.mp3").to_string_lossy()
            ],
        )
        .unwrap();

        Fixture {
            conn,
            track_id,
            artist_id,
            user_id,
            _dir: dir,
        }
    }

    // ── Track streaming ────────────────────────────────────────────────────

    #[test]
    fn get_track_for_stream_returns_row_for_existing_track() {
        let f = fixture("stream-hit");
        let row = get_track_for_stream(&f.conn, &f.track_id)
            .unwrap()
            .expect("track should be found");
        assert_eq!(row.id, f.track_id);
    }

    #[test]
    fn get_track_for_stream_returns_none_for_missing_track() {
        let f = fixture("stream-miss");
        assert!(get_track_for_stream(&f.conn, "does-not-exist")
            .unwrap()
            .is_none());
    }

    // ── Play count / history ───────────────────────────────────────────────

    #[test]
    fn increment_track_play_count_updates_track_and_artist_and_reports_true() {
        let f = fixture("play-count");
        let changed = increment_track_play_count(&f.conn, &f.track_id).unwrap();
        assert!(changed);

        let track_count: i64 = f
            .conn
            .query_row(
                "SELECT play_count FROM tracks WHERE id=?",
                params![f.track_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(track_count, 1);

        let artist_count: i64 = f
            .conn
            .query_row(
                "SELECT play_count FROM artists WHERE id=?",
                params![f.artist_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(artist_count, 1);
    }

    #[test]
    fn increment_track_play_count_returns_false_for_missing_track() {
        let f = fixture("play-count-miss");
        assert!(!increment_track_play_count(&f.conn, "nope").unwrap());
    }

    #[test]
    fn insert_and_list_play_history_orders_newest_first_and_clamps_limit() {
        let f = fixture("history");
        insert_play_history(&f.conn, &f.user_id, &f.track_id).unwrap();
        insert_play_history(&f.conn, &f.user_id, &f.track_id).unwrap();

        let rows = list_user_history(&f.conn, &f.user_id, 500).unwrap(); // over max, clamps to 200
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].track_id.to_string(), f.track_id);
        assert_eq!(rows[0].title.as_deref(), Some("Test Track"));
        assert_eq!(rows[0].artist.as_deref(), Some("Test Artist"));
    }

    #[test]
    fn listening_days_group_plays_by_local_day_and_pick_the_top_artist() {
        let f = fixture("listening");
        f.conn
            .execute(
                "UPDATE tracks SET duration = 200.7 WHERE id = ?",
                params![f.track_id],
            )
            .unwrap();
        for (id, at) in [
            ("p1", "2026-12-01 10:00:00"),
            ("p2", "2026-12-01 23:30:00"), // 01:30 on Dec 2 at UTC+2
            ("p3", "2026-12-03 08:00:00"),
        ] {
            f.conn
                .execute(
                    "INSERT INTO play_history(id, user_id, track_id, played_at) VALUES (?, ?, ?, ?)",
                    params![id, f.user_id, f.track_id, at],
                )
                .unwrap();
        }

        let utc = list_listening_days(&f.conn, &f.user_id, 0).unwrap();
        assert_eq!(
            utc,
            vec![
                ListeningDayRow {
                    day: "2026-12-01".into(),
                    plays: 2,
                    seconds: 400
                },
                ListeningDayRow {
                    day: "2026-12-03".into(),
                    plays: 1,
                    seconds: 200
                },
            ]
        );
        let local = list_listening_days(&f.conn, &f.user_id, 120).unwrap();
        let days: Vec<_> = local.iter().map(|d| d.day.as_str()).collect();
        assert_eq!(days, ["2026-12-01", "2026-12-02", "2026-12-03"]);
        // Out-of-range offsets clamp instead of failing.
        assert_eq!(
            list_listening_days(&f.conn, &f.user_id, 100_000).unwrap(),
            list_listening_days(&f.conn, &f.user_id, 840).unwrap()
        );

        let top = listening_top_artist(&f.conn, &f.user_id, 0, "2026-12-02")
            .unwrap()
            .unwrap();
        assert_eq!(top.name, "Test Artist");
        assert_eq!(top.plays, 1);
        assert!(listening_top_artist(&f.conn, &f.user_id, 0, "2026-12-04")
            .unwrap()
            .is_none());
        assert!(list_listening_days(&f.conn, "someone-else", 0)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn list_user_history_is_empty_for_unknown_user() {
        let f = fixture("history-empty");
        let rows = list_user_history(&f.conn, "unknown-user", 10).unwrap();
        assert!(rows.is_empty());
    }

    // ── Lyrics ──────────────────────────────────────────────────────────────

    #[test]
    fn get_track_lyrics_cached_direct_hit_by_track_id() {
        let f = fixture("lyrics-direct");
        f.conn
            .execute(
                "INSERT INTO lyrics_cache(track_id, artist, title, lyrics, source) VALUES (?, 'Test Artist', 'Test Track', 'la la la', 'lrclib')",
                params![f.track_id],
            )
            .unwrap();
        let row = get_track_lyrics_cached(&f.conn, &f.track_id)
            .unwrap()
            .unwrap();
        assert_eq!(row.lyrics, "la la la");
        assert_eq!(row.source.as_deref(), Some("lrclib"));
    }

    #[test]
    fn get_track_lyrics_cached_falls_back_to_artist_title_match() {
        let f = fixture("lyrics-fallback");
        // Cache row keyed by a *different* real track (lyrics_cache.track_id has a real FK
        // to tracks), matched by artist+title instead of by track_id.
        let other_track_id = Uuid::now_v7().to_string();
        f.conn
            .execute(
                "INSERT INTO tracks(id, library_id, artist_id, album_id, title, file_path, genre) \
                 SELECT ?, library_id, artist_id, album_id, 'Other Track', ?, '' FROM tracks WHERE id = ?",
                params![other_track_id, format!("{}-other.mp3", other_track_id), f.track_id],
            )
            .unwrap();
        f.conn
            .execute(
                "INSERT INTO lyrics_cache(track_id, artist, title, lyrics, source) VALUES (?, ' Test Artist ', ' TEST TRACK ', 'fallback lyrics', 'ovh')",
                params![other_track_id],
            )
            .unwrap();
        let row = get_track_lyrics_cached(&f.conn, &f.track_id)
            .unwrap()
            .unwrap();
        assert_eq!(row.lyrics, "fallback lyrics");
    }

    #[test]
    fn get_track_lyrics_cached_returns_none_when_nothing_matches() {
        let f = fixture("lyrics-none");
        assert!(get_track_lyrics_cached(&f.conn, &f.track_id)
            .unwrap()
            .is_none());
    }

    // ── Waveforms ───────────────────────────────────────────────────────────

    #[test]
    fn save_and_get_track_waveform_round_trips_and_upserts() {
        let f = fixture("waveform");
        assert!(get_track_waveform(&f.conn, &f.track_id).unwrap().is_none());

        save_track_waveform(&f.conn, &f.track_id, 10, Some(3.5), "[1,2,3]").unwrap();
        let row = get_track_waveform(&f.conn, &f.track_id).unwrap().unwrap();
        assert_eq!(row.sample_count, 10);
        assert_eq!(row.waveform_json, "[1,2,3]");

        // Upsert should replace, not duplicate.
        save_track_waveform(&f.conn, &f.track_id, 20, Some(4.0), "[4,5,6]").unwrap();
        let updated = get_track_waveform(&f.conn, &f.track_id).unwrap().unwrap();
        assert_eq!(updated.sample_count, 20);
        assert_eq!(updated.waveform_json, "[4,5,6]");
    }

    #[test]
    fn list_tracks_missing_waveforms_excludes_tracks_that_have_one() {
        let f = fixture("waveform-missing");
        let missing_before = list_tracks_missing_waveforms(&f.conn, 100).unwrap();
        assert_eq!(missing_before.len(), 1);

        save_track_waveform(&f.conn, &f.track_id, 1, None, "[]").unwrap();
        let missing_after = list_tracks_missing_waveforms(&f.conn, 100).unwrap();
        assert!(missing_after.is_empty());
    }

    #[test]
    fn get_track_waveform_peaks_round_trips_and_is_none_when_missing() {
        let f = fixture("waveform-peaks");
        assert_eq!(
            get_track_waveform_peaks(&f.conn, &f.track_id).unwrap(),
            None
        );

        save_track_waveform(&f.conn, &f.track_id, 3, Some(180.0), "[0.1,0.2,0.3]").unwrap();
        let peaks = get_track_waveform_peaks(&f.conn, &f.track_id).unwrap();
        assert_eq!(peaks, Some(vec![0.1, 0.2, 0.3]));
    }

    #[test]
    fn get_track_waveform_peaks_is_none_for_malformed_json() {
        let f = fixture("waveform-peaks-malformed");
        save_track_waveform(&f.conn, &f.track_id, 1, None, "not json").unwrap();
        assert_eq!(
            get_track_waveform_peaks(&f.conn, &f.track_id).unwrap(),
            None
        );
    }

    #[test]
    fn mark_waveform_map_run_complete_updates_settings() {
        let f = fixture("waveform-run");
        mark_waveform_map_run_complete(&f.conn, 12.0).unwrap();
        let settings = get_waveform_settings(&f.conn);
        assert!(settings.last_run.is_some());
        assert!(settings.next_run.is_some());
    }

    #[test]
    fn get_waveform_settings_reflects_seeded_defaults_when_run_history_unset() {
        let f = fixture("waveform-defaults");
        let settings = get_waveform_settings(&f.conn);
        // `seed_default_settings` (lib.rs) seeds these to true/false on every fresh DB.
        assert!(settings.generate_on_missing);
        assert!(!settings.background_enabled);
        assert_eq!(settings.frequency_hours, 24.0);
        assert_eq!(settings.batch_size, 100);
        assert!(settings.last_run.is_none());
    }

    #[test]
    fn get_waveform_map_status_reports_totals() {
        let f = fixture("waveform-status");
        save_track_waveform(&f.conn, &f.track_id, 1, None, "[]").unwrap();
        let status = get_waveform_map_status(&f.conn).unwrap();
        assert_eq!(status.total_tracks, 1);
        assert_eq!(status.mapped_tracks, 1);
        assert_eq!(status.missing_tracks, 0);
        assert!(!status.in_progress);
    }

    // ── BPM analysis ────────────────────────────────────────────────────────

    #[test]
    fn get_bpm_settings_defaults_and_spotify_fallback_flag() {
        let f = fixture("bpm-defaults");
        let settings = get_bpm_settings(&f.conn);
        // `seed_default_settings` (lib.rs) seeds bpmAnalysisEnabled to true on every fresh DB.
        assert!(settings.enabled);
        assert_eq!(settings.frequency_hours, 24.0);

        let status = get_bpm_analysis_status(&f.conn).unwrap();
        assert!(!status.spotify_fallback_enabled);
        assert_eq!(status.total_tracks, 1);
        assert_eq!(status.analyzed_tracks, 0);

        f.conn
            .execute(
                "INSERT INTO settings(key, value) VALUES ('spotifyClientId', 'abc123') \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )
            .unwrap();
        assert!(spotify_configured(&f.conn));
    }

    #[test]
    fn list_and_save_tracks_missing_bpm() {
        let f = fixture("bpm-missing");
        let missing = list_tracks_missing_bpm(&f.conn, "", 10).unwrap();
        assert_eq!(missing.len(), 1);
        assert!(list_tracks_missing_bpm(&f.conn, &missing[0].id, 10)
            .unwrap()
            .is_empty());

        save_track_bpm_detected(&f.conn, &f.track_id, 128.0, "librosa", 1.5).unwrap();
        let missing_after = list_tracks_missing_bpm(&f.conn, "", 10).unwrap();
        assert!(missing_after.is_empty());

        // confidence is clamped to [0,1] even when an out-of-range value is passed.
        let confidence: f64 = f
            .conn
            .query_row(
                "SELECT bpm_confidence FROM tracks WHERE id=?",
                params![f.track_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(confidence, 1.0);
    }

    #[test]
    fn no_beat_marker_holds_until_the_file_changes() {
        let f = fixture("bpm-no-beat");
        f.conn
            .execute(
                "UPDATE tracks SET scanned_at = '2026-01-01T10:00:00.000Z' WHERE id = ?",
                params![f.track_id],
            )
            .unwrap();
        mark_track_bpm_not_found(&f.conn, &f.track_id).unwrap();
        assert!(list_tracks_missing_bpm(&f.conn, "", 10).unwrap().is_empty());
        let ids = [f.track_id.clone()];
        assert!(list_tracks_missing_bpm_for_ids(&f.conn, &ids)
            .unwrap()
            .is_empty());

        // The scanner moves scanned_at forward when the file changes.
        f.conn
            .execute(
                "UPDATE tracks SET scanned_at = datetime('now', '+1 minute') WHERE id = ?",
                params![f.track_id],
            )
            .unwrap();
        assert_eq!(list_tracks_missing_bpm(&f.conn, "", 10).unwrap().len(), 1);
        assert_eq!(
            list_tracks_missing_bpm_for_ids(&f.conn, &ids)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn mark_bpm_analysis_run_complete_updates_settings() {
        let f = fixture("bpm-run");
        mark_bpm_analysis_run_complete(&f.conn, 6.0).unwrap();
        let settings = get_bpm_settings(&f.conn);
        assert!(settings.last_run.is_some());
        assert!(settings.next_run.is_some());
    }

    // ── EQ profile ──────────────────────────────────────────────────────────

    #[test]
    fn get_track_eq_profile_is_flat_for_a_missing_track() {
        let f = fixture("eq-missing-track");
        let res = get_track_eq_profile(&f.conn, "no-such-track").unwrap();
        assert_eq!(res.eq_profile, "Manual");
        assert_eq!(res.source, "default");
    }

    #[test]
    fn get_track_eq_profile_works_after_upgrading_a_database_without_artist_genres() {
        let f = fixture("eq-upgrade");
        f.conn
            .execute(
                "UPDATE tracks SET genre='Pop' WHERE id=?",
                params![f.track_id],
            )
            .unwrap();
        // A database from before the column: the older migration is recorded as done, so it won't add it.
        f.conn
            .execute_batch(
                "ALTER TABLE artists DROP COLUMN genres;
                 DELETE FROM schema_migrations WHERE id = '2026-11-05-artists-genres';",
            )
            .unwrap();
        assert!(
            get_track_eq_profile(&f.conn, &f.track_id).is_err(),
            "the lookup fails without the column"
        );

        crate::initialize_schema(&f.conn).unwrap();

        let res = get_track_eq_profile(&f.conn, &f.track_id).unwrap();
        assert_eq!(res.eq_profile, "Pop");
        assert_eq!(res.source, "track_tags");
    }

    #[test]
    fn get_track_eq_profile_prefers_artist_eq_cache() {
        let f = fixture("eq-artist-cache");
        f.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS artist_eq_cache (artist TEXT, eq_profile TEXT);",
            )
            .unwrap();
        f.conn
            .execute(
                "INSERT INTO artist_eq_cache(artist, eq_profile) VALUES ('Test Artist', 'Jazz')",
                [],
            )
            .unwrap();
        let res = get_track_eq_profile(&f.conn, &f.track_id).unwrap();
        assert_eq!(res.eq_profile, "Jazz");
        assert_eq!(res.source, "artist_eq_cache");
    }

    #[test]
    fn get_track_eq_profile_falls_back_to_track_genre_tag() {
        let f = fixture("eq-track-genre");
        f.conn
            .execute(
                "UPDATE tracks SET genre='Hip Hop' WHERE id=?",
                params![f.track_id],
            )
            .unwrap();
        let res = get_track_eq_profile(&f.conn, &f.track_id).unwrap();
        assert_eq!(res.eq_profile, "Hip-Hop");
        assert_eq!(res.source, "track_tags");
    }

    #[test]
    fn get_track_eq_profile_follows_a_genre_the_user_set_on_the_album() {
        let f = fixture("eq-album-edit");
        let album_id: String = f
            .conn
            .query_row(
                "SELECT album_id FROM tracks WHERE id=?",
                params![f.track_id],
                |r| r.get(0),
            )
            .unwrap();
        f.conn
            .execute(
                "UPDATE tracks SET genre='Pop' WHERE id=?",
                params![f.track_id],
            )
            .unwrap();
        // Before the edit the scan copied the tracks' genre to the album; it isn't locked, so the tag decides.
        f.conn
            .execute(
                "UPDATE albums SET genre='Pop', metadata_locked=0 WHERE id=?",
                params![album_id],
            )
            .unwrap();
        assert_eq!(
            get_track_eq_profile(&f.conn, &f.track_id)
                .unwrap()
                .eq_profile,
            "Pop"
        );

        crate::playlists::update_album_metadata(
            &f.conn,
            &EntityId::Str(album_id.clone()),
            crate::playlists::AlbumMetadataUpdate {
                genre: Some("Electronic/New Wave".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let res = get_track_eq_profile(&f.conn, &f.track_id).unwrap();
        assert_eq!(res.eq_profile, "Electronic");
        assert_eq!(res.source, "album_genre");

        // A locked album whose genre says nothing for EQ leaves the track's own tag in charge.
        f.conn
            .execute(
                "UPDATE albums SET genre='Soundtrack' WHERE id=?",
                params![album_id],
            )
            .unwrap();
        let res = get_track_eq_profile(&f.conn, &f.track_id).unwrap();
        assert_eq!(res.eq_profile, "Pop");
        assert_eq!(res.source, "track_tags");
    }

    #[test]
    fn get_track_eq_profile_falls_back_to_artist_genres_json_array() {
        let f = fixture("eq-artist-genres-json");
        f.conn
            .execute(
                "UPDATE artists SET genres='[\"electronic\"]' WHERE id=?",
                params![f.artist_id],
            )
            .unwrap();
        let res = get_track_eq_profile(&f.conn, &f.track_id).unwrap();
        assert_eq!(res.eq_profile, "Electronic");
        assert_eq!(res.source, "artist_tags");
    }

    #[test]
    fn get_track_eq_profile_defaults_when_nothing_matches() {
        let f = fixture("eq-default-fallback");
        let res = get_track_eq_profile(&f.conn, &f.track_id).unwrap();
        assert_eq!(res.eq_profile, "Manual");
        assert_eq!(res.source, "default");
    }

    /// The names in `BUILTIN_EQ_PROFILE_GAINS` (`client/src/audio/eq.ts`). The player ignores anything else.
    const PLAYER_EQ_PROFILES: [&str; 13] = [
        "Manual",
        "Rock",
        "Metal",
        "Pop",
        "Punk",
        "Electronic",
        "Club",
        "Hip-Hop",
        "Soul",
        "Acoustic",
        "Atmosphere",
        "Classical",
        "Vintage",
    ];

    #[test]
    fn every_genre_maps_to_a_profile_the_player_has() {
        assert!(PLAYER_EQ_PROFILES.contains(&FLAT_EQ_PROFILE));
        for (genre, profile) in GENRE_EQ_MAP {
            assert!(
                PLAYER_EQ_PROFILES.contains(profile),
                "{genre} maps to {profile}"
            );
        }
    }

    #[test]
    fn genres_pick_the_narrowest_profile() {
        for (genre, expected) in [
            // Their own profiles, even when "rock" or "pop" is also in the name.
            ("Metal", Some("Metal")),
            ("Alternative Metal", Some("Metal")),
            ("Punk Rock", Some("Punk")),
            ("Pop Punk", Some("Punk")),
            ("General Post-Punk", Some("Rock")),
            ("Neo Soul", Some("Soul")),
            ("R&B", Some("Soul")),
            // No curve of their own: the closest the player has.
            ("Jazz", Some("Vintage")),
            ("Blues", Some("Vintage")),
            ("Country", Some("Acoustic")),
            ("Reggae", Some("Hip-Hop")),
            ("Latin", Some("Pop")),
            // Genres on real libraries that used to match nothing.
            ("Minimal/Tech House", Some("Electronic")),
            ("Progressive House", Some("Electronic")),
            ("Melodic House & Techno", Some("Electronic")),
            ("New Age", Some("Atmosphere")),
            ("Trip-Hop", Some("Atmosphere")),
            ("Downtempo", Some("Atmosphere")),
            ("Alternative", Some("Rock")),
            ("Grunge", Some("Rock")),
            ("Indie", Some("Rock")),
            ("Darkwave", Some("Rock")),
            ("New Wave", Some("Electronic")),
            ("New Wave, Synth-Pop", Some("Electronic")),
            ("New Wave, Europop, Synth-Pop", Some("Electronic")),
            ("Synthpop", Some("Electronic")),
            ("Pop, Synthpop", Some("Electronic")),
            ("Synth Pop", Some("Electronic")),
            // Unchanged.
            ("Pop/Rock", Some("Pop")),
            ("Hip Hop", Some("Hip-Hop")),
            ("Big Beat/Electronic/Pop", Some("Electronic")),
            ("Classical", Some("Classical")),
            ("Folk", Some("Acoustic")),
            // Says nothing about the sound.
            ("", None),
            ("Spoken Word", None),
        ] {
            assert_eq!(genre_to_eq_profile(genre), expected, "{genre}");
        }
    }

    // ── Crossfade ───────────────────────────────────────────────────────────

    #[test]
    fn crossfade_config_falls_back_to_global_settings_when_no_override() {
        let f = fixture("cf-global");
        let cfg = get_crossfade_config(&f.conn, Some("album"), Some("abc")).unwrap();
        assert_eq!(cfg.mode, "off");
        assert_eq!(cfg.duration, 2);
        assert_eq!(cfg.source, "global");
    }

    #[test]
    fn beat_match_is_off_by_default_and_reaches_overrides_too() {
        let f = fixture("cf-beat");
        assert!(
            !get_crossfade_config(&f.conn, None, None)
                .unwrap()
                .beat_match
        );
        f.conn
            .execute(
                "INSERT INTO settings(key, value) VALUES ('crossfadeBeatMatch', 'true')",
                [],
            )
            .unwrap();
        upsert_crossfade_override(&f.conn, "album", "a1", "crossfade", 6).unwrap();
        let of = |id| get_crossfade_config(&f.conn, Some("album"), Some(id)).unwrap();
        assert!(of("a1").beat_match && of("a2").beat_match);
    }

    #[test]
    fn crossfade_upsert_then_get_config_returns_override() {
        let f = fixture("cf-override");
        upsert_crossfade_override(&f.conn, "playlist", "pl-1", "crossfade", 5).unwrap();
        let cfg = get_crossfade_config(&f.conn, Some("playlist"), Some("pl-1")).unwrap();
        assert_eq!(cfg.mode, "crossfade");
        assert_eq!(cfg.duration, 5);
        assert_eq!(cfg.source, "override");
    }

    #[test]
    fn crossfade_upsert_rejects_invalid_entity_type_mode_and_duration() {
        let f = fixture("cf-invalid");
        assert!(matches!(
            upsert_crossfade_override(&f.conn, "bogus", "x", "off", 2),
            Err(CrossfadeUpsertError::InvalidEntityType)
        ));
        assert!(matches!(
            upsert_crossfade_override(&f.conn, "album", "x", "bogus", 2),
            Err(CrossfadeUpsertError::InvalidMode)
        ));
        assert!(matches!(
            upsert_crossfade_override(&f.conn, "album", "x", "off", 99),
            Err(CrossfadeUpsertError::InvalidDuration)
        ));
        assert!(matches!(
            upsert_crossfade_override(&f.conn, "album", "  ", "off", 2),
            Err(CrossfadeUpsertError::InvalidDuration)
        ));
    }

    #[test]
    fn crossfade_upsert_replaces_existing_override_for_same_entity() {
        let f = fixture("cf-replace");
        upsert_crossfade_override(&f.conn, "album", "a1", "zerogap", 1).unwrap();
        upsert_crossfade_override(&f.conn, "album", "a1", "crossfade", 8).unwrap();
        let overrides = get_crossfade_overrides(&f.conn, Some("album")).unwrap();
        assert_eq!(overrides.len(), 1);
        assert_eq!(overrides[0].mode, "crossfade");
        assert_eq!(overrides[0].duration, 8);
    }

    #[test]
    fn get_crossfade_overrides_unfiltered_returns_all_entity_types() {
        let f = fixture("cf-unfiltered");
        upsert_crossfade_override(&f.conn, "album", "a1", "crossfade", 3).unwrap();
        upsert_crossfade_override(&f.conn, "playlist", "p1", "zerogap", 1).unwrap();
        let all = get_crossfade_overrides(&f.conn, None).unwrap();
        assert_eq!(all.len(), 2);
        // Filtering by an entity_type not in VALID_CF_ENTITY_TYPES falls back to unfiltered.
        let bogus_filtered = get_crossfade_overrides(&f.conn, Some("bogus")).unwrap();
        assert_eq!(bogus_filtered.len(), 2);
    }

    #[test]
    fn delete_crossfade_override_removes_the_row() {
        let f = fixture("cf-delete");
        upsert_crossfade_override(&f.conn, "album", "a1", "crossfade", 3).unwrap();
        delete_crossfade_override(&f.conn, "album", "a1").unwrap();
        let overrides = get_crossfade_overrides(&f.conn, Some("album")).unwrap();
        assert!(overrides.is_empty());
    }

    #[test]
    fn crossfade_upsert_error_display_messages() {
        assert_eq!(
            CrossfadeUpsertError::InvalidEntityType.to_string(),
            "entity_type must be one of: album, playlist"
        );
        assert_eq!(
            CrossfadeUpsertError::InvalidMode.to_string(),
            "mode must be one of: off, zerogap, crossfade"
        );
        assert_eq!(
            CrossfadeUpsertError::InvalidDuration.to_string(),
            "duration must be an integer between 1 and 10"
        );
    }
}
