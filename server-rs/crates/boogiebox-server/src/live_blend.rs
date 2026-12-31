//! Beat-matched blends for the live player (`wip/live-beat-matching-plan.md`).
//!
//! Decides where one song may leave and the next may come in so that their bars line up, and how much each has to be
//! bent to meet at one tempo. Only the analysis is read: nothing is rendered. Every song has one exit and one entry
//! whatever it is paired with, so a playlist can be judged from two cues per song.

use boogiebox_db::boogiemix::{BeatGrid, StemWindow};
use serde::Serialize;

use crate::beat_grid::{bar_offset, fit_local_grid};
use crate::mix_worker::plan_blend_tempos;

pub mod library;

/// Shortest song that is blended on the beat.
pub const MIN_SONG_SEC: f64 = 90.0;
/// Most of a song a blend may leave out at either end.
pub const MAX_LEFT_OUT_SEC: f64 = 30.0;
/// A short song gives up at most this share of itself at either end.
const MAX_LEFT_OUT_SHARE: f64 = 0.2;
/// Crossfades up to this long blend over the short length.
const SHORT_CROSSFADE_SEC: f64 = 8.0;
const SHORT_BARS: usize = 4;
const LONG_BARS: usize = 8;
/// Slower beats than this are counted in double time, so that 8 bars of a slow song don't last half a minute.
const SLOWEST_BEAT_SEC: f64 = 0.7;
/// Beats this far around the middle of the blend decide its grid.
const FIT_HALF_WINDOW_SEC: f64 = 16.0;
/// The next song plays silently for this long before the blend, to be lined up (4 s, and its first beats bent by 3 %).
const LINE_UP_SEC: f64 = 4.2;
/// How much more of a song may be left out to blend over drums, and to start on a phrase.
const NO_DRUMS_SEC: f64 = 15.0;
const NO_PHRASE_SEC: f64 = 6.0;
/// How close a phrase boundary must be to a bar one to be the same moment.
const PHRASE_TOLERANCE_SEC: f64 = 0.15;

/// Bars a blend lasts for a crossfade setting.
pub fn blend_bars(crossfade_sec: f64) -> usize {
    if crossfade_sec <= SHORT_CROSSFADE_SEC {
        SHORT_BARS
    } else {
        LONG_BARS
    }
}

/// Where a song may leave or come in: a bar one, and the tempo of the song around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cue {
    /// Bar one the blend starts on, in the song's own time.
    pub start_sec: f64,
    /// How long the blend's bars last at the song's own tempo.
    pub length_sec: f64,
    pub bpm: f64,
    /// Average distance of the detected beats from the grid.
    pub residual_sec: f64,
}

/// A song's place on its album: album, disc and track number.
pub type AlbumPlace = (String, i64, i64);

/// What blending needs to know about a song.
#[derive(Debug, Clone, Default)]
pub struct BlendSong {
    pub duration: f64,
    pub album: Option<AlbumPlace>,
    pub entry: Option<Cue>,
    pub exit: Option<Cue>,
}

impl BlendSong {
    /// `beats` are the song's grid and the stretches with drums; `left_out_sec` is how much of the song may be skipped
    /// at either end (`MAX_LEFT_OUT_SEC`).
    pub fn new(
        duration: f64,
        album: Option<AlbumPlace>,
        beats: Option<(&BeatGrid, &[StemWindow])>,
        bars: usize,
        left_out_sec: f64,
    ) -> Self {
        let cues = beats.filter(|_| duration >= MIN_SONG_SEC);
        let reach = left_out_sec.min(duration * MAX_LEFT_OUT_SHARE);
        let cue = |leaving| {
            cues.and_then(|(grid, drums)| find_cue(grid, drums, duration, bars, reach, leaving))
        };
        Self {
            duration,
            album,
            entry: cue(false),
            exit: cue(true),
        }
    }
}

/// Why two songs are not blended on the beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoMatch {
    /// Consecutive tracks of one album: they may run into each other as recorded.
    Album,
    Short,
    /// No usable beats where one of the songs would blend.
    NoGrid,
    /// The tempos can't meet without bending a song too much.
    Tempo,
}

/// A blend on the beat. Starts are in each song's own time; the length is in real time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveBlend {
    pub out_start_sec: f64,
    pub in_start_sec: f64,
    pub length_sec: f64,
    pub out_rate: f64,
    pub in_rate: f64,
    pub beat_sec: f64,
}

/// Where `from` leaves and `to` comes in, or why they get a plain crossfade.
pub fn plan_blend(from: &BlendSong, to: &BlendSong) -> Result<LiveBlend, NoMatch> {
    if follows_on_album(from.album.as_ref(), to.album.as_ref()) {
        return Err(NoMatch::Album);
    }
    if from.duration < MIN_SONG_SEC || to.duration < MIN_SONG_SEC {
        return Err(NoMatch::Short);
    }
    let (Some(exit), Some(entry)) = (from.exit, to.entry) else {
        return Err(NoMatch::NoGrid);
    };
    let (tempos, matched) = plan_blend_tempos(&[None, Some(entry.bpm)], &[Some(exit.bpm), None]);
    if !matched[0] {
        return Err(NoMatch::Tempo);
    }
    let out_rate = tempos[0].tail;
    Ok(LiveBlend {
        out_start_sec: exit.start_sec,
        in_start_sec: entry.start_sec,
        length_sec: exit.length_sec / out_rate,
        out_rate,
        in_rate: tempos[1].head,
        beat_sec: 60.0 / (exit.bpm * out_rate),
    })
}

fn follows_on_album(from: Option<&AlbumPlace>, to: Option<&AlbumPlace>) -> bool {
    let (Some((a, disc_a, track_a)), Some((b, disc_b, track_b))) = (from, to) else {
        return false;
    };
    a == b
        && ((disc_a == disc_b && *track_b == track_a + 1)
            || (*disc_b == disc_a + 1 && *track_b == 1))
}

/// The bar one that loses least of the song, counting a blend without drums or off the phrase as a loss too.
fn find_cue(
    grid: &BeatGrid,
    drums: &[StemWindow],
    duration: f64,
    bars: usize,
    reach: f64,
    leaving: bool,
) -> Option<Cue> {
    // Bar ones that are only every fourth beat may be off by a beat or more.
    if !grid.downbeats_real {
        return None;
    }
    let end_of_beats = grid.beats.last().copied()?.min(duration);
    let mut best: Option<(f64, Cue)> = None;
    // No blend is longer than this, so other bars can't be in reach.
    let longest = SLOWEST_BEAT_SEC * 4.0 * bars as f64;
    let in_reach = |bar: f64| {
        if leaving {
            bar >= duration - reach - longest - 1.0
        } else {
            bar <= reach + 1.0
        }
    };
    for &bar in grid.downbeats.iter().filter(|b| in_reach(**b)) {
        let Some(cue) = cue_at(grid, bar, bars) else {
            continue;
        };
        let end = cue.start_sec + cue.length_sec;
        let lost = if leaving {
            duration - end
        } else {
            cue.start_sec
        };
        let earliest = if leaving { 0.0 } else { LINE_UP_SEC };
        if cue.start_sec < earliest || lost > reach || end > end_of_beats + 60.0 / cue.bpm {
            continue;
        }
        let over_drums = drums.iter().any(|w| w.start < end && w.end > cue.start_sec);
        let on_phrase = grid
            .phrase_boundaries_neural
            .iter()
            .any(|p| (p - cue.start_sec).abs() <= PHRASE_TOLERANCE_SEC);
        let cost = lost
            + if over_drums { 0.0 } else { NO_DRUMS_SEC }
            + if on_phrase { 0.0 } else { NO_PHRASE_SEC };
        if best.as_ref().is_none_or(|(c, _)| cost < *c) {
            best = Some((cost, cue));
        }
    }
    best.map(|(_, cue)| cue)
}

/// The blend that would start on the grid's bar one nearest `bar`.
fn cue_at(grid: &BeatGrid, bar: f64, bars: usize) -> Option<Cue> {
    let rough = 60.0 / grid.bpm_neural;
    if !(rough.is_finite() && rough > 0.0) {
        return None;
    }
    let middle = bar + length_of(rough, bars) / 2.0;
    let fit = fit_local_grid(&grid.beats, middle, FIT_HALF_WINDOW_SEC)?;
    let offset = bar_offset(&fit, &grid.downbeats, middle, FIT_HALF_WINDOW_SEC)?;
    let bar_sec = fit.bar_sec();
    let first = fit.anchor + offset as f64 * fit.period;
    Some(Cue {
        start_sec: first + ((bar - first) / bar_sec).round() * bar_sec,
        length_sec: length_of(fit.period, bars),
        bpm: fit.bpm(),
        residual_sec: fit.residual_sec,
    })
}

fn length_of(period: f64, bars: usize) -> f64 {
    let mut beat = period;
    while beat > SLOWEST_BEAT_SEC {
        beat /= 2.0;
    }
    beat * 4.0 * bars as f64
}

#[cfg(test)]
mod tests;
