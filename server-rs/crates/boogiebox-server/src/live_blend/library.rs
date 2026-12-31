//! Beat matching against the library: loads the cues of songs, plans one blend, says how much of the library is
//! ready, and asks for the analysis of songs coming up.
//!
//! A song's beats are only valid for the file they were measured on, so a copy never borrows its preferred copy's.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use boogiebox_db::boogiemix::{
    analysed_track_ids, blend_rows, get_setting, queue_upcoming_deep_analysis, BlendRow,
};
use boogiebox_db::playback::{get_crossfade_config, CrossfadeConfig};
use serde::Serialize;

use super::{blend_bars, plan_blend, BlendSong, LiveBlend, NoMatch, MAX_LEFT_OUT_SEC};
use crate::sound_profiles::{blocking, db_key};
use crate::DbPool;

/// Songs read while the database is held once.
const CHUNK: usize = 20;
/// Songs looked at to say how much of the library is ready, and how long that answer is kept.
const READY_SAMPLE: usize = 500;
const READY_FOR: Duration = Duration::from_secs(600);
/// Most songs coming up that are asked for at once.
pub const MAX_UPCOMING: usize = 5;
/// The analysis was made on a file of another length: its beats belong to something else.
const SAME_LENGTH_SEC: f64 = 2.0;

/// The cues of `ids` for blends of `bars` bars. Tracks that don't exist are left out.
pub async fn load_songs(
    db: &DbPool,
    ids: Vec<String>,
    bars: usize,
) -> Result<HashMap<String, BlendSong>, String> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let mut songs = HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(CHUNK) {
            let rows = {
                let conn = db.lock().unwrap_or_else(|p| p.into_inner());
                blend_rows(&conn, chunk).map_err(|e| e.to_string())?
            };
            songs.extend(rows.into_iter().map(|row| {
                let song = song_of(&row, bars);
                (row.id, song)
            }));
        }
        Ok(songs)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn song_of(row: &BlendRow, bars: usize) -> BlendSong {
    let album = match (&row.album_id, row.track_number) {
        (Some(id), Some(track)) => Some((id.clone(), row.disc_number, track)),
        _ => None,
    };
    let same_file = row
        .analysed_duration
        .is_none_or(|d| (d - row.duration).abs() <= SAME_LENGTH_SEC);
    let grid = same_file.then(|| row.beat_grid()).flatten();
    let drums = row.drum_windows();
    BlendSong::new(
        row.duration,
        album,
        grid.as_ref().map(|g| (g, drums.as_slice())),
        bars,
        MAX_LEFT_OUT_SEC,
    )
}

/// The answer to "can these two songs blend on the beat".
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanAnswer {
    pub matched: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    #[serde(flatten)]
    pub blend: Option<LiveBlend>,
}

/// The blend from one track into another for a crossfade setting, `None` when either doesn't exist.
pub async fn plan_for(
    db: &DbPool,
    from: String,
    to: String,
    crossfade_sec: f64,
) -> Result<Option<PlanAnswer>, String> {
    let songs = load_songs(
        db,
        vec![from.clone(), to.clone()],
        blend_bars(crossfade_sec),
    )
    .await?;
    let (Some(a), Some(b)) = (songs.get(&from), songs.get(&to)) else {
        return Ok(None);
    };
    Ok(Some(match plan_blend(a, b) {
        Ok(blend) => PlanAnswer {
            matched: true,
            reason: None,
            blend: Some(blend),
        },
        Err(why) => PlanAnswer {
            matched: false,
            reason: Some(match why {
                NoMatch::Album => "album",
                NoMatch::Short => "short",
                NoMatch::NoGrid => "no_grid",
                NoMatch::Tempo => "tempo",
            }),
            blend: None,
        },
    }))
}

/// Whether blends are matched under this crossfade setting, and over how many bars.
pub fn matching_bars(config: &CrossfadeConfig) -> Option<usize> {
    (config.beat_match && config.mode == "crossfade").then(|| blend_bars(config.duration as f64))
}

struct Ready {
    source: usize,
    bars: usize,
    at: Instant,
    percent: u8,
}

static READY: Mutex<Option<Ready>> = Mutex::new(None);

/// Share of the library (percent) that can blend on the beat at both ends, judged from a spread sample of the
/// analysed songs and kept for ten minutes.
pub async fn ready_percent(db: &DbPool) -> Result<u8, String> {
    let source = db_key(db);
    let config = blocking(db, |conn| get_crossfade_config(conn, None, None)).await?;
    let bars = blend_bars(config.duration as f64);
    if let Some(known) = READY.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        if known.source == source && known.bars == bars && known.at.elapsed() < READY_FOR {
            return Ok(known.percent);
        }
    }
    let (total, analysed) = blocking(db, |conn| {
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))?;
        Ok((total, analysed_track_ids(conn)?))
    })
    .await?;
    if total == 0 || analysed.is_empty() {
        return Ok(0);
    }
    let count = analysed.len();
    let sample: Vec<String> = analysed
        .into_iter()
        .step_by(count.div_ceil(READY_SAMPLE))
        .collect();
    let looked_at = sample.len() as f64;
    let ready = load_songs(db, sample, bars)
        .await?
        .values()
        .filter(|s| s.entry.is_some() && s.exit.is_some())
        .count() as f64;
    let percent = (100.0 * ready / looked_at * count as f64 / total as f64)
        .round()
        .clamp(0.0, 100.0) as u8;
    *READY.lock().unwrap_or_else(|p| p.into_inner()) = Some(Ready {
        source,
        bars,
        at: Instant::now(),
        percent,
    });
    Ok(percent)
}

/// Queues deep analysis for songs coming up that lack it, as background work ("Pause background" holds it back).
/// Nothing happens while beat matching or Deep Analysis is off. Returns how many were queued.
pub async fn analyse_upcoming(db: &DbPool, ids: Vec<String>) -> Result<usize, String> {
    blocking(db, move |conn| {
        let on = |key: &str, unset: bool| get_setting(conn, key).map_or(unset, |v| v == "true");
        if !on("crossfadeBeatMatch", false) || !on("boogiemixDeepAnalysisEnabled", true) {
            return Ok(0);
        }
        let longest = crate::deep_analysis::max_duration_secs_from_setting(
            get_setting(conn, "boogiemixDeepAnalysisMaxDurationMins").as_deref(),
        );
        Ok(
            queue_upcoming_deep_analysis(conn, &ids, longest).unwrap_or_else(|e| {
                tracing::warn!("[live-blend] couldn't queue upcoming songs: {e}");
                0
            }),
        )
    })
    .await
}

#[cfg(test)]
pub(crate) mod tests;
