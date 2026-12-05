//! Duplicate copies (decision E13): files of one album holding the same track. Every scan stores, on each copy
//! that isn't the preferred one, which track is (`tracks.copy_of`), so the album page and album play show and
//! play each track once (decision E15, plan D2).

use super::copy_title_key;
use crate::music::EntityId;
use rusqlite::{params, Connection};
use std::collections::HashMap;

/// Two files are copies of one track only when their lengths are this close (seconds).
const COPY_DURATION_TOLERANCE: f64 = 2.0;

const LOSSLESS_FORMATS: &[&str] = &[
    "FLAC", "ALAC", "WAV", "AIFF", "AIF", "APE", "WV", "WAVPACK", "TTA", "DSF", "DFF",
];

pub(super) struct TrackFile {
    pub(super) id: EntityId,
    pub(super) duration: f64,
    pub(super) format: String,
    pub(super) bits_per_sample: Option<i64>,
    pub(super) sample_rate: Option<i64>,
    pub(super) bitrate: Option<i64>,
    pub(super) file_path: String,
}

impl TrackFile {
    /// Decision E13: lossless first, then bit depth, sample rate, bitrate.
    fn quality(&self) -> (bool, i64, i64, i64) {
        let lossless = self.bits_per_sample.is_some()
            || LOSSLESS_FORMATS.contains(&self.format.to_ascii_uppercase().as_str());
        (
            lossless,
            self.bits_per_sample.unwrap_or(0),
            self.sample_rate.unwrap_or(0),
            self.bitrate.unwrap_or(0),
        )
    }
}

/// The folder a file sits in.
pub fn folder_of(path: &str) -> String {
    path.rfind(['/', '\\'])
        .map_or_else(String::new, |at| path[..at].to_owned())
}

/// One track position: album key, disc, track number, normalised title.
pub(super) type CopySlot = (String, i64, i64, String);

/// Numbered, titled tracks by position; `key_of` maps an album id to the album key to group by (`None` skips
/// the track). Each slot keeps the first title seen.
pub(super) fn load_slots(
    conn: &Connection,
    key_of: impl Fn(&EntityId) -> Option<String>,
) -> rusqlite::Result<HashMap<CopySlot, (String, Vec<TrackFile>)>> {
    let mut slots: HashMap<CopySlot, (String, Vec<TrackFile>)> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT id, album_id, COALESCE(title, ''), MAX(COALESCE(disc_number, 1), 1), track_number,
                COALESCE(duration, 0), COALESCE(format, ''), bits_per_sample, sample_rate, bitrate, file_path
         FROM tracks
         WHERE track_number IS NOT NULL AND album_id IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, EntityId>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
            TrackFile {
                id: row.get(0)?,
                duration: row.get(5)?,
                format: row.get(6)?,
                bits_per_sample: row.get(7)?,
                sample_rate: row.get(8)?,
                bitrate: row.get(9)?,
                file_path: row.get(10)?,
            },
        ))
    })?;
    for row in rows {
        let (album_id, title, disc, number, file) = row?;
        let Some(key) = key_of(&album_id) else {
            continue;
        };
        let normalized = copy_title_key(&title);
        if normalized.is_empty() {
            continue;
        }
        slots
            .entry((key, disc, number, normalized))
            .or_insert_with(|| (title, Vec::new()))
            .1
            .push(file);
    }
    Ok(slots)
}

/// The copy sets among one slot's files: files whose lengths sit within the tolerance of the shortest in their
/// run are one track's copies. Each set (two files or more) is ordered best first; equal quality → the older
/// row (ids are time-ordered).
pub(super) fn copy_runs(mut files: Vec<TrackFile>) -> Vec<Vec<TrackFile>> {
    if files.len() < 2 {
        return Vec::new();
    }
    files.sort_by(|a, b| a.duration.total_cmp(&b.duration));
    let mut runs: Vec<Vec<TrackFile>> = Vec::new();
    for file in files {
        match runs.last_mut() {
            Some(run) if file.duration - run[0].duration <= COPY_DURATION_TOLERANCE => {
                run.push(file)
            }
            _ => runs.push(vec![file]),
        }
    }
    runs.retain(|run| run.len() > 1);
    for run in &mut runs {
        run.sort_by(|a, b| {
            b.quality()
                .cmp(&a.quality())
                .then(a.id.to_string().cmp(&b.id.to_string()))
        });
    }
    runs
}

/// Migration `2026-12-10-track-copy-of`: `tracks.copy_of`, filled.
pub(crate) fn ensure_track_copy_of_schema(conn: &Connection) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "tracks") {
        return Ok(());
    }
    if !crate::column_exists(conn, "tracks", "copy_of")? {
        conn.execute_batch("ALTER TABLE tracks ADD COLUMN copy_of TEXT;")?;
    }
    refresh_track_copies(conn)?;
    Ok(())
}

/// Stores, on each copy that isn't its album's preferred one, the preferred copy's id; clears it everywhere
/// else. Returns how many rows changed.
pub fn refresh_track_copies(conn: &Connection) -> rusqlite::Result<usize> {
    if !crate::column_exists(conn, "tracks", "copy_of")? {
        return Ok(0);
    }
    let slots = load_slots(conn, |album_id| Some(album_id.to_string()))?;
    let mut wanted: HashMap<String, String> = HashMap::new();
    for (_, (_, files)) in slots {
        for run in copy_runs(files) {
            let preferred = run[0].id.to_string();
            for file in &run[1..] {
                wanted.insert(file.id.to_string(), preferred.clone());
            }
        }
    }
    let stored: Vec<(EntityId, String)> = conn
        .prepare("SELECT id, copy_of FROM tracks WHERE copy_of IS NOT NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut update = conn.prepare("UPDATE tracks SET copy_of = ?1 WHERE id = ?2")?;
    let mut changed = 0;
    for (id, copy_of) in &stored {
        match wanted.remove(&id.to_string()) {
            Some(preferred) if preferred == *copy_of => {}
            next => {
                update.execute(params![next, id])?;
                changed += 1;
            }
        }
    }
    for (id, preferred) in wanted {
        update.execute(params![preferred, crate::music::coerce_entity_id(&id)])?;
        changed += 1;
    }
    Ok(changed)
}
