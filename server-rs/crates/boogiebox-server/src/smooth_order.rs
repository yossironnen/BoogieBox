//! Smooth Order: plays a playlist so that each track leads into the next (`wip/playlist-suggestions-smooth-order-plan.md`).
//!
//! A path through the playlist's tracks that starts at a fixed track and ends anywhere, with the smallest total step
//! cost: how unlike two neighbours sound, how far apart their tempos are, and one artist twice in a row. Nothing is
//! random: the same playlist always gives the same order.

use boogiebox_db::music::EntityId;
use boogiebox_db::playback::get_crossfade_config;
use boogiebox_db::playlists::{playlist_sound_rows, PlaylistSoundRow};

use crate::beat_grid::fold_bpm_octave;
use crate::live_blend::library::{load_songs, matching_bars};
use crate::live_blend::plan_blend;
use crate::sound_profiles::{affinity_inputs, artist_name_key, blocking, SoundAffinity};
use crate::DbPool;

/// Most tracks an order is worked out for.
pub const MAX_TRACKS: usize = 500;
/// Fewest profiled tracks worth ordering.
pub const MIN_TRACKS: usize = 3;
/// Tempos further apart than this (share of the faster one, half and double tempo counted as equal) cost the same.
const TEMPO_CAP: f64 = 0.12;
/// Rounds of improvement at most; real playlists settle well before.
const MAX_ROUNDS: usize = 60;
/// Tracks moved together at most when improving.
const MAX_MOVE: usize = 3;
/// Gains below this are rounding noise.
const MIN_GAIN: f32 = 1e-5;

/// What the parts of a step cost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepWeights {
    pub sound: f64,
    pub tempo: f64,
    /// Added when both tracks are by one artist.
    pub same_artist: f64,
}

/// From the harness below (wip/playlist-suggestions-smooth-order-plan.md §0). Less tempo makes more jumps over 6 %;
/// more of it costs likeness.
pub const STEP_WEIGHTS: StepWeights = StepWeights {
    sound: 0.75,
    tempo: 0.15,
    same_artist: 0.15,
};

/// Added to a step whose songs can't be blended on the beat, half of it when only one way round works, while "Match the
/// beat" is on. From the harness in `live_blend`: matched joins go from 18 % to 43 %, likeness from 0.84 to 0.83.
const NO_MATCH_COST: f64 = 0.10;

/// What ordering needs to know about a track besides its sound.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StepTrack {
    pub bpm: Option<f64>,
    /// Folded artist name; empty when unknown.
    pub artist: String,
    /// Has a sound profile. Tracks without one are not ordered: they go last.
    pub profiled: bool,
}

impl StepTrack {
    pub fn new(row: &PlaylistSoundRow, profiled: bool) -> Self {
        Self {
            bpm: usable_bpm(row.bpm, row.bpm_detected),
            artist: artist_name_key(row.artist.as_deref(), row.artist_id.as_deref()),
            profiled,
        }
    }
}

/// The tempo an order uses: the file's tag, else the detected one, when it is believable.
pub fn usable_bpm(tag: Option<f64>, detected: Option<f64>) -> Option<f64> {
    let believable = |b: &f64| (60.0..=220.0).contains(b);
    tag.filter(believable).or(detected.filter(believable))
}

/// How far apart two tempos are as a share of the faster one, half and double tempo counted as equal.
pub fn tempo_gap(a: f64, b: f64) -> f64 {
    let folded = fold_bpm_octave(a, b);
    let (slow, fast) = (a.min(folded), a.max(folded));
    if fast > 0.0 {
        1.0 - slow / fast
    } else {
        0.0
    }
}

/// How different two tracks sound, from their likeness as a library percentile. Squared, so that one bad join costs
/// more than several small ones.
pub fn unlikeness(percentile: f64) -> f64 {
    (1.0 - percentile).powi(2)
}

/// The cost of every step between `n` tracks, the same in both directions.
#[derive(Debug, Clone)]
pub struct StepCosts {
    n: usize,
    cells: Vec<f32>,
}

impl StepCosts {
    /// `unlike(a, b)` says how different two tracks sound, 0 (the same) to 1.
    pub fn new(
        tracks: &[StepTrack],
        weights: StepWeights,
        mut unlike: impl FnMut(usize, usize) -> f64,
    ) -> Self {
        let n = tracks.len();
        let one_artist = tracks.windows(2).all(|w| w[0].artist == w[1].artist);
        let mut cells = vec![0f32; n * n];
        for a in 0..n {
            for b in a + 1..n {
                let tempo = match (tracks[a].bpm, tracks[b].bpm) {
                    (Some(x), Some(y)) => (tempo_gap(x, y) / TEMPO_CAP).min(1.0),
                    _ => 0.5,
                };
                let repeat = !one_artist
                    && !tracks[a].artist.is_empty()
                    && tracks[a].artist == tracks[b].artist;
                let cost = weights.sound * unlike(a, b)
                    + weights.tempo * tempo
                    + if repeat { weights.same_artist } else { 0.0 };
                cells[a * n + b] = cost as f32;
                cells[b * n + a] = cost as f32;
            }
        }
        Self { n, cells }
    }

    fn step(&self, a: usize, b: usize) -> f32 {
        self.cells[a * self.n + b]
    }

    /// The whole path's cost.
    pub fn total(&self, path: &[usize]) -> f32 {
        path.windows(2).map(|w| self.step(w[0], w[1])).sum()
    }
}

/// All of `tracks` (by position) in a smooth order: the first profiled track first, tracks without a profile last
/// in their own order. `unlike` is asked only about profiled tracks.
pub fn smooth_order(
    tracks: &[StepTrack],
    weights: StepWeights,
    mut unlike: impl FnMut(usize, usize) -> f64,
) -> Vec<usize> {
    let (known, unknown): (Vec<usize>, Vec<usize>) =
        (0..tracks.len()).partition(|&i| tracks[i].profiled);
    let members: Vec<StepTrack> = known.iter().map(|&i| tracks[i].clone()).collect();
    let costs = StepCosts::new(&members, weights, |a, b| unlike(known[a], known[b]));
    let mut out: Vec<usize> = shortest_path(&costs)
        .into_iter()
        .map(|k| known[k])
        .collect();
    out.extend(unknown);
    out
}

/// What asking for a playlist's smooth order gives.
#[derive(Debug, Clone, PartialEq)]
pub enum PlaylistOrder {
    /// The user has no such playlist.
    Unknown,
    /// More than `MAX_TRACKS`.
    TooMany,
    /// Fewer than `MIN_TRACKS` of its tracks have a sound profile.
    NoProfile,
    /// Every track once; `profiled` of them have a sound profile.
    Order {
        track_ids: Vec<String>,
        profiled: usize,
    },
}

/// A smooth order for a playlist as it is stored: a smart playlist is not refreshed first, and nothing is saved.
/// The order is worked out without holding the database or the sound index.
pub async fn playlist_order(
    db: &DbPool,
    playlist_id: EntityId,
    user_id: &str,
) -> Result<PlaylistOrder, String> {
    let user_id = user_id.to_owned();
    let Some((rows, bars)) = blocking(db, move |conn| {
        let Some(rows) = playlist_sound_rows(conn, &playlist_id, &user_id)? else {
            return Ok(None);
        };
        let config = get_crossfade_config(conn, Some("playlist"), Some(&playlist_id.to_string()))?;
        Ok(Some((rows, matching_bars(&config))))
    })
    .await?
    else {
        return Ok(PlaylistOrder::Unknown);
    };
    if rows.len() > MAX_TRACKS {
        return Ok(PlaylistOrder::TooMany);
    }
    let owners = rows.iter().map(|r| Some(r.owner.clone())).collect();
    let Some((vectors, scale)) = affinity_inputs(db, owners).await? else {
        return Ok(PlaylistOrder::NoProfile);
    };
    let profiled = vectors.iter().flatten().count();
    if profiled < MIN_TRACKS {
        return Ok(PlaylistOrder::NoProfile);
    }
    let songs = match bars {
        Some(bars) => load_songs(db, rows.iter().map(|r| r.id.clone()).collect(), bars).await?,
        None => Default::default(),
    };
    tokio::task::spawn_blocking(move || {
        let songs: Vec<_> = rows.iter().map(|r| songs.get(&r.id)).collect();
        let mismatch = |a: usize, b: usize| match (songs[a], songs[b]) {
            (Some(x), Some(y)) => {
                let ways = [plan_blend(x, y), plan_blend(y, x)];
                NO_MATCH_COST * ways.iter().filter(|w| w.is_err()).count() as f64 / 2.0
            }
            // The same for every step, so it changes nothing.
            _ => 0.0,
        };
        let affinity = SoundAffinity::new(&vectors, &scale);
        let tracks: Vec<StepTrack> = rows
            .iter()
            .zip(&vectors)
            .map(|(row, vector)| StepTrack::new(row, vector.is_some()))
            .collect();
        let order = smooth_order(&tracks, STEP_WEIGHTS, |a, b| {
            affinity.between(a, b).map_or(1.0, unlikeness) + mismatch(a, b) / STEP_WEIGHTS.sound
        });
        PlaylistOrder::Order {
            track_ids: order.into_iter().map(|i| rows[i].id.clone()).collect(),
            profiled,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

/// A short path through every track from track 0 to anywhere: nearest neighbour, then improved until nothing helps.
fn shortest_path(costs: &StepCosts) -> Vec<usize> {
    let mut path = nearest_neighbour(costs);
    for _ in 0..MAX_ROUNDS {
        let turned = reverse_stretches(costs, &mut path);
        let moved = move_stretches(costs, &mut path);
        if !turned && !moved {
            break;
        }
    }
    path
}

fn nearest_neighbour(costs: &StepCosts) -> Vec<usize> {
    let mut left: Vec<usize> = (1..costs.n).collect();
    let mut path = Vec::with_capacity(costs.n);
    if costs.n > 0 {
        path.push(0);
    }
    while let Some(&last) = path.last() {
        let Some(at) = (0..left.len()).min_by(|&x, &y| {
            costs
                .step(last, left[x])
                .total_cmp(&costs.step(last, left[y]))
        }) else {
            break;
        };
        // Keeps `left` in playlist order, so ties go to the track listed first.
        path.push(left.remove(at));
    }
    path
}

/// Turns a stretch of the path around wherever that shortens it (2-opt; the end is free, the start is not).
fn reverse_stretches(costs: &StepCosts, path: &mut [usize]) -> bool {
    let n = path.len();
    let mut any = false;
    for i in 1..n {
        for j in i + 1..n {
            let mut gain = costs.step(path[i - 1], path[i]) - costs.step(path[i - 1], path[j]);
            if j + 1 < n {
                gain += costs.step(path[j], path[j + 1]) - costs.step(path[i], path[j + 1]);
            }
            if gain > MIN_GAIN {
                path[i..=j].reverse();
                any = true;
            }
        }
    }
    any
}

/// Moves one to three neighbouring tracks to a better place, either way round.
fn move_stretches(costs: &StepCosts, path: &mut Vec<usize>) -> bool {
    let mut any = false;
    for len in 1..=MAX_MOVE {
        let mut i = 1;
        while i + len <= path.len() {
            if move_one(costs, path, i, len) {
                any = true;
            }
            i += 1;
        }
    }
    any
}

/// Moves `path[i..i + len]` to the place that shortens the path most, if any does.
fn move_one(costs: &StepCosts, path: &mut Vec<usize>, i: usize, len: usize) -> bool {
    let n = path.len();
    let (first, last) = (path[i], path[i + len - 1]);
    let before = path[i - 1];
    let mut saved = costs.step(before, first);
    if let Some(&after) = path.get(i + len) {
        saved += costs.step(last, after) - costs.step(before, after);
    }
    // Best place so far: after which position, turned around or not.
    let mut best: Option<(usize, bool)> = None;
    let mut best_gain = MIN_GAIN;
    for p in (0..n).filter(|&p| p + 1 < i || p >= i + len) {
        let to = path[p];
        for turned in [false, true] {
            let (head, tail) = if turned { (last, first) } else { (first, last) };
            let mut added = costs.step(to, head);
            if let Some(&next) = path.get(p + 1) {
                added += costs.step(tail, next) - costs.step(to, next);
            }
            if saved - added > best_gain {
                best_gain = saved - added;
                best = Some((p, turned));
            }
        }
    }
    let Some((p, turned)) = best else {
        return false;
    };
    let mut stretch: Vec<usize> = path.drain(i..i + len).collect();
    if turned {
        stretch.reverse();
    }
    let at = if p < i { p + 1 } else { p + 1 - len };
    path.splice(at..at, stretch);
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn track(artist: &str, bpm: Option<f64>) -> StepTrack {
        StepTrack {
            bpm,
            artist: artist.to_string(),
            profiled: true,
        }
    }

    /// Tracks by different artists at one tempo, placed on a line: the further apart, the less alike.
    fn on_a_line(at: &[f64]) -> Vec<usize> {
        let tracks: Vec<StepTrack> = (0..at.len())
            .map(|i| track(&format!("artist {i}"), Some(120.0)))
            .collect();
        smooth_order(&tracks, STEP_WEIGHTS, |a, b| (at[a] - at[b]).abs())
    }

    #[test]
    fn follows_the_line_from_the_first_track() {
        assert_eq!(on_a_line(&[0.0, 0.4, 0.1, 0.3, 0.2]), [0, 2, 4, 3, 1]);
    }

    #[test]
    fn tiny_playlists_are_fine() {
        assert_eq!(on_a_line(&[]), Vec::<usize>::new());
        assert_eq!(on_a_line(&[0.5]), [0]);
        assert_eq!(on_a_line(&[0.5, 0.1]), [0, 1]);
        assert_eq!(on_a_line(&[0.0, 0.9, 0.2]), [0, 2, 1]);
    }

    #[test]
    fn two_groups_are_not_interleaved() {
        // Even positions sound one way, odd ones another.
        let at: Vec<f64> = (0..20)
            .map(|i| (i % 2) as f64 * 0.8 + i as f64 * 0.001)
            .collect();
        let order = on_a_line(&at);
        assert_eq!(order.windows(2).filter(|w| w[0] % 2 != w[1] % 2).count(), 1);
    }

    /// Repeatable numbers in [0, 1).
    pub(crate) fn noise(seed: u64) -> impl FnMut() -> f64 {
        let mut state = seed;
        move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as f64 / (1u64 << 31) as f64
        }
    }

    #[test]
    fn every_track_once_never_worse_than_nearest_neighbour_and_repeatable() {
        let mut improved = 0;
        for seed in 0..20 {
            let mut next = noise(seed);
            let points: Vec<(f64, f64)> = (0..40).map(|_| (next(), next())).collect();
            let tracks: Vec<StepTrack> = (0..40)
                .map(|i| track(&format!("artist {}", i % 9), Some(90.0 + 80.0 * next())))
                .collect();
            let costs = StepCosts::new(&tracks, STEP_WEIGHTS, |a, b| {
                ((points[a].0 - points[b].0).powi(2) + (points[a].1 - points[b].1).powi(2)).sqrt()
            });
            let path = shortest_path(&costs);
            assert_eq!(path[0], 0);
            let mut seen = path.clone();
            seen.sort_unstable();
            assert_eq!(seen, (0..40).collect::<Vec<_>>());
            let (greedy, best) = (costs.total(&nearest_neighbour(&costs)), costs.total(&path));
            assert!(best <= greedy + 1e-3, "{best} > {greedy}");
            improved += usize::from(best < greedy - 1e-3);
            assert_eq!(path, shortest_path(&costs));
        }
        assert!(improved >= 15, "improved only {improved} of 20");
    }

    #[test]
    fn half_and_double_tempo_are_the_same_tempo() {
        assert!(tempo_gap(70.0, 140.0) < 1e-9);
        assert!(tempo_gap(174.0, 87.0) < 1e-9);
        assert!((tempo_gap(120.0, 126.0) - tempo_gap(126.0, 120.0)).abs() < 1e-9);
        let tracks = [
            track("a", Some(140.0)),
            track("b", Some(118.0)),
            track("c", Some(70.0)),
        ];
        assert_eq!(smooth_order(&tracks, STEP_WEIGHTS, |_, _| 0.3), [0, 2, 1]);
    }

    #[test]
    fn one_artist_is_spread_out_when_it_can_be() {
        let tracks: Vec<StepTrack> = ["a", "a", "a", "b", "c", "d"]
            .iter()
            .map(|a| track(a, Some(120.0)))
            .collect();
        let order = smooth_order(&tracks, STEP_WEIGHTS, |_, _| 0.3);
        assert!(order
            .windows(2)
            .all(|w| tracks[w[0]].artist != tracks[w[1]].artist));
    }

    #[test]
    fn tracks_without_a_profile_go_last_in_their_order() {
        let mut tracks: Vec<StepTrack> = (0..6)
            .map(|i| track(&format!("artist {i}"), Some(120.0)))
            .collect();
        tracks[0].profiled = false;
        tracks[3].profiled = false;
        let at: [f64; 6] = [9.0, 0.0, 0.4, 9.0, 0.1, 0.2];
        let order = smooth_order(&tracks, STEP_WEIGHTS, |a, b| {
            assert!(tracks[a].profiled && tracks[b].profiled);
            (at[a] - at[b]).abs()
        });
        assert_eq!(order, [1, 4, 5, 2, 0, 3]);
    }

    #[test]
    fn only_believable_tempos_count() {
        assert_eq!(usable_bpm(Some(128.0), Some(90.0)), Some(128.0));
        assert_eq!(usable_bpm(Some(0.0), Some(90.0)), Some(90.0));
        assert_eq!(usable_bpm(None, Some(400.0)), None);
    }

    // ── Phase 0 harness ───────────────────────────────────────────────────────────

    use std::collections::{HashMap, HashSet};

    use boogiebox_db::boogiemix::MixTrackInput;
    use boogiebox_db::music::EntityId;
    use rusqlite::Connection;

    use crate::playlist_suggestions::{seeds, take_turns, Exclusions, MIN_LIKENESS};
    use crate::sound_profiles::{
        SimilarityScale, SoundAffinity, SoundIndex, MODEL_ID, MODEL_VERSION,
    };

    pub(crate) struct Case {
        pub(crate) kind: &'static str,
        pub(crate) name: String,
        pub(crate) rows: Vec<PlaylistSoundRow>,
    }

    pub(crate) fn dot(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| x * y).sum()
    }

    pub(crate) fn mean(v: &[f64]) -> f64 {
        v.iter().sum::<f64>() / v.len().max(1) as f64
    }

    pub(crate) fn load_index(conn: &Connection) -> SoundIndex {
        let mut index = SoundIndex::default();
        let mut after = String::new();
        loop {
            let page = boogiebox_db::sound_profiles::profiles_page(
                conn,
                MODEL_ID,
                MODEL_VERSION,
                &after,
                5000,
            )
            .unwrap();
            let Some((last, _)) = page.last() else { break };
            after = last.clone();
            for (id, profile) in &page {
                index.upsert(id, profile);
            }
        }
        index
    }

    /// The library's own playlists with ten tracks or more.
    pub(crate) fn real_playlists(conn: &Connection) -> Vec<Case> {
        let found: Vec<(String, String, String)> = conn
            .prepare(
                "SELECT id, user_id, name FROM playlists WHERE user_id IS NOT NULL ORDER BY name",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        found
            .into_iter()
            .filter_map(|(id, user, name)| {
                let rows =
                    boogiebox_db::playlists::playlist_sound_rows(conn, &EntityId::Str(id), &user)
                        .unwrap()?;
                (rows.len() >= 10).then_some(Case {
                    kind: "real",
                    name,
                    rows,
                })
            })
            .collect()
    }

    /// Made-up playlists: inside one genre, and across everything. `usable` picks the tracks they may hold.
    pub(crate) fn made_up_playlists(
        conn: &Connection,
        usable: &dyn Fn(&str) -> bool,
        seed: u64,
    ) -> Vec<Case> {
        let pool: Vec<(PlaylistSoundRow, String)> = conn
            .prepare(
                "SELECT t.id, t.title, COALESCE(NULLIF(t.artist_credit, ''), ar.name), t.artist_id, t.album_id,
                        t.duration, t.bpm, t.bpm_detected, LOWER(TRIM(COALESCE(t.genre, '')))
                 FROM tracks t LEFT JOIN artists ar ON ar.id = t.artist_id
                 WHERE t.copy_of IS NULL AND t.duration BETWEEN 90 AND 900 ORDER BY t.id",
            )
            .unwrap()
            .query_map([], |r| {
                let id: String = r.get(0)?;
                Ok((
                    PlaylistSoundRow {
                        owner: id.clone(),
                        id,
                        title: r.get(1)?,
                        artist: r.get(2)?,
                        artist_id: r.get(3)?,
                        album_id: r.get(4)?,
                        duration: r.get(5)?,
                        bpm: r.get(6)?,
                        bpm_detected: r.get(7)?,
                        added_at: "2026-12-30 00:00:00".into(),
                        position: 0,
                    },
                    r.get(8)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
            .into_iter()
            .filter(|(row, _)| usable(&row.owner))
            .collect();
        let mut by_genre: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, (_, genre)) in pool.iter().enumerate() {
            if !genre.is_empty() {
                by_genre.entry(genre).or_default().push(i);
            }
        }
        let mut genres: Vec<(&str, Vec<usize>)> = by_genre
            .into_iter()
            .filter(|(_, v)| v.len() >= 80)
            .collect();
        genres.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
        let everything: Vec<usize> = (0..pool.len()).collect();
        let mut next = noise(seed);
        let mut draw = |from: &[usize], count: usize| -> Vec<PlaylistSoundRow> {
            let mut left = from.to_vec();
            (0..count.min(left.len()))
                .map(|position| {
                    let at = (next() * left.len() as f64) as usize;
                    let mut row = pool[left.swap_remove(at)].0.clone();
                    row.position = position as i64;
                    row
                })
                .collect()
        };
        let mut out = Vec::new();
        for k in 0..12 {
            let (genre, members) = &genres[k % genres.len()];
            out.push(Case {
                kind: "one genre, 40",
                name: (*genre).to_string(),
                rows: draw(members, 40),
            });
        }
        for (kind, lists, count) in [("mixed, 40", 12, 40), ("mixed, 100", 4, 100)] {
            for k in 0..lists {
                out.push(Case {
                    kind,
                    name: format!("mixed {k}"),
                    rows: draw(&everything, count),
                });
            }
        }
        out.push(Case {
            kind: "mixed, 500",
            name: "mixed 500".into(),
            rows: draw(&everything, 500),
        });
        out
    }

    /// A label, how likeness becomes a cost, and the weights.
    type Variant = (&'static str, fn(f64) -> f64, StepWeights);

    /// Everything measured about one order.
    struct Measured {
        likeness: f64,
        cosine: f64,
        worst: f64,
        worst_cosine: f64,
        /// Share of steps with a known tempo on both sides that are more than 6 % apart.
        tempo_jumps: f64,
        /// Steps between two tracks by one artist, per 100.
        repeats: f64,
        ms: f64,
    }

    fn measure(
        order: &[usize],
        tracks: &[StepTrack],
        cos: &impl Fn(usize, usize) -> f32,
        scale: &SimilarityScale,
        ms: f64,
    ) -> Measured {
        let steps: Vec<(usize, usize)> = order.windows(2).map(|w| (w[0], w[1])).collect();
        let cosines: Vec<f64> = steps.iter().map(|&(a, b)| f64::from(cos(a, b))).collect();
        let pct: Vec<f64> = cosines
            .iter()
            .map(|&c| scale.percentile(c as f32))
            .collect();
        let gaps: Vec<f64> = steps
            .iter()
            .filter_map(|&(a, b)| Some(tempo_gap(tracks[a].bpm?, tracks[b].bpm?)))
            .collect();
        let jumps = gaps.iter().filter(|g| **g > 0.06).count();
        let repeats = steps
            .iter()
            .filter(|&&(a, b)| tracks[a].artist == tracks[b].artist)
            .count();
        Measured {
            likeness: mean(&pct),
            cosine: mean(&cosines),
            worst: pct.iter().copied().fold(1.0, f64::min),
            worst_cosine: cosines.iter().copied().fold(1.0, f64::min),
            tempo_jumps: jumps as f64 / gaps.len().max(1) as f64,
            repeats: repeats as f64 / steps.len().max(1) as f64 * 100.0,
            ms,
        }
    }

    /// Phase 0 of `wip/playlist-suggestions-smooth-order-plan.md`: Smooth Order against the listed order, a shuffle
    /// and a BoogieMix order, and Suggestions by turns against an averaged seed. `SMOOTH_ORDER_HARNESS_DB` = a
    /// boogiebox.db (opened read-only); `SMOOTH_ORDER_HARNESS_SEED` draws other playlists;
    /// `SMOOTH_ORDER_HARNESS_OUT` = a folder for M3U files of the library's own playlists, to listen to.
    #[test]
    #[ignore = "needs SMOOTH_ORDER_HARNESS_DB"]
    fn smooth_order_harness_on_a_real_library() {
        let Ok(path) = std::env::var("SMOOTH_ORDER_HARNESS_DB") else {
            eprintln!("set SMOOTH_ORDER_HARNESS_DB");
            return;
        };
        let seed: u64 = std::env::var("SMOOTH_ORDER_HARNESS_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(7);
        let conn =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let index = load_index(&conn);
        assert!(index.len() > 100, "too few profiles: {}", index.len());
        let scale = SimilarityScale::from_vectors(&index.spread_sample(800)).unwrap();
        println!("{} profiles", index.len());

        let real = real_playlists(&conn);
        let mut cases = made_up_playlists(&conn, &|id| index.vector(id).is_some(), seed);
        cases.extend(real_playlists(&conn));

        let weights = |tempo: f64, same_artist: f64| StepWeights {
            tempo,
            same_artist,
            ..STEP_WEIGHTS
        };
        let plain: fn(f64) -> f64 = |p| 1.0 - p;
        let variants: [Variant; 5] = [
            ("smooth order", unlikeness, STEP_WEIGHTS),
            ("not squared", plain, STEP_WEIGHTS),
            ("tempo 0.10", unlikeness, weights(0.10, 0.15)),
            ("tempo 0.25", unlikeness, weights(0.25, 0.15)),
            ("artist 0.05", unlikeness, weights(0.15, 0.05)),
        ];

        let mut table: Vec<(&'static str, &str, Measured)> = Vec::new();
        for case in &cases {
            let n = case.rows.len();
            let vectors: Vec<Option<&[f32]>> =
                case.rows.iter().map(|r| index.vector(&r.owner)).collect();
            if vectors.iter().any(Option::is_none) {
                println!("skipped {} (unprofiled tracks)", case.name);
                continue;
            }
            let tracks: Vec<StepTrack> =
                case.rows.iter().map(|r| StepTrack::new(r, true)).collect();
            let started = std::time::Instant::now();
            let mut cells = vec![0f32; n * n];
            for a in 0..n {
                for b in a + 1..n {
                    let c = dot(vectors[a].unwrap(), vectors[b].unwrap());
                    cells[a * n + b] = c;
                    cells[b * n + a] = c;
                }
            }
            let matrix_ms = started.elapsed().as_secs_f64() * 1000.0;
            let cos = |a: usize, b: usize| cells[a * n + b];

            let listed: Vec<usize> = (0..n).collect();
            table.push((
                case.kind,
                "as listed",
                measure(&listed, &tracks, &cos, &scale, 0.0),
            ));
            let mut next = noise(seed ^ n as u64);
            let mut shuffled = listed.clone();
            for i in (1..n).rev() {
                shuffled.swap(i, (next() * (i + 1) as f64) as usize);
            }
            table.push((
                case.kind,
                "shuffle",
                measure(&shuffled, &tracks, &cos, &scale, 0.0),
            ));
            if n <= 100 {
                let inputs: Vec<MixTrackInput> = case
                    .rows
                    .iter()
                    .map(|r| MixTrackInput {
                        track_id: EntityId::Str(r.id.clone()),
                        file_path: String::new(),
                        title: r.title.clone(),
                        artist: r.artist.clone(),
                        // A few files have no stored length, which `build_analysis` can't take.
                        duration: r.duration.map(|d| d.max(30.0)),
                        bpm: r.bpm,
                        bpm_detected: r.bpm_detected,
                        file_size: None,
                        scanned_at: None,
                        position: r.position,
                    })
                    .collect();
                let owned: Vec<Option<Vec<f32>>> =
                    vectors.iter().map(|v| v.map(<[f32]>::to_vec)).collect();
                let mix = crate::mix_worker::club_blend_order(
                    &conn,
                    &inputs,
                    &SoundAffinity::new(&owned, &scale),
                );
                table.push((
                    case.kind,
                    "BoogieMix",
                    measure(&mix, &tracks, &cos, &scale, 0.0),
                ));
            }
            for (label, unlike, weights) in variants {
                let started = std::time::Instant::now();
                let order =
                    smooth_order(&tracks, weights, |a, b| unlike(scale.percentile(cos(a, b))));
                let ms = matrix_ms + started.elapsed().as_secs_f64() * 1000.0;
                table.push((case.kind, label, measure(&order, &tracks, &cos, &scale, ms)));
            }
        }
        // Playlists where Smooth Order beats the listed order and the shuffle, on the average and on the worst step.
        // Each playlist's rows start with "as listed", "shuffle".
        let starts: Vec<usize> = (0..table.len())
            .filter(|&i| table[i].1 == "as listed")
            .collect();
        let (mut average, mut worst) = (0, 0);
        for &i in &starts {
            let smooth = table[i..].iter().find(|t| t.1 == "smooth order").unwrap();
            let beats =
                |f: fn(&Measured) -> f64| table[i..i + 2].iter().all(|t| f(&smooth.2) > f(&t.2));
            average += usize::from(beats(|m| m.likeness));
            worst += usize::from(beats(|m| m.worst));
        }
        println!(
            "beats listed and shuffled: average step {average}/{n}, worst step {worst}/{n} playlists",
            n = starts.len()
        );
        let mut kinds: Vec<&str> = Vec::new();
        for (kind, _, _) in &table {
            if !kinds.contains(kind) {
                kinds.push(kind);
            }
        }
        for kind in kinds {
            println!(
                "\n{kind:<14} {:>8} {:>7} {:>8} {:>9} {:>8} {:>8} {:>8}",
                "likeness", "worst", "cosine", "worst cos", "tempo>6%", "repeats", "ms max"
            );
            let labels = ["as listed", "shuffle", "BoogieMix"]
                .into_iter()
                .chain(variants.iter().map(|v| v.0));
            for label in labels {
                let of: Vec<&Measured> = table
                    .iter()
                    .filter(|(k, l, _)| *k == kind && *l == label)
                    .map(|(_, _, m)| m)
                    .collect();
                if of.is_empty() {
                    continue;
                }
                let avg =
                    |f: fn(&Measured) -> f64| mean(&of.iter().map(|m| f(m)).collect::<Vec<_>>());
                println!(
                    "{label:<14} {:>8.3} {:>7.3} {:>8.3} {:>9.3} {:>7.1}% {:>8.1} {:>8.1}",
                    avg(|m| m.likeness),
                    avg(|m| m.worst),
                    avg(|m| m.cosine),
                    avg(|m| m.worst_cosine),
                    avg(|m| m.tempo_jumps) * 100.0,
                    avg(|m| m.repeats),
                    of.iter().map(|m| m.ms).fold(0.0, f64::max)
                );
            }
        }

        suggestions_part(&conn, &index, &scale, &cases);
        if let Ok(out) = std::env::var("SMOOTH_ORDER_HARNESS_OUT") {
            write_listening_files(&conn, &index, &scale, &real, std::path::Path::new(&out));
        }
    }

    /// Suggestions for one playlist, by turns and from the average of the seeds.
    struct Suggested {
        seeds: Vec<usize>,
        turns: Vec<(String, f32)>,
        average: Vec<(String, f32)>,
        rows: HashMap<String, boogiebox_db::sound_profiles::SoundCandidate>,
        ms: f64,
    }

    fn suggest(
        conn: &Connection,
        index: &SoundIndex,
        scale: &SimilarityScale,
        rows: &[PlaylistSoundRow],
    ) -> Suggested {
        let started = std::time::Instant::now();
        let seed_rows = seeds(rows, |id| index.vector(id).is_some());
        let exclude = Exclusions::new(rows, &seed_rows);
        let vectors: Vec<&[f32]> = seed_rows
            .iter()
            .filter_map(|r| index.vector(&r.owner))
            .collect();
        let mut nearest: Vec<Vec<(String, f32)>> = vectors
            .iter()
            .map(|v| {
                let mut matches = index.nearest(v, 100, |id| !exclude.has(id));
                matches.retain(|(_, cos)| scale.percentile(*cos) >= MIN_LIKENESS);
                matches
            })
            .collect();
        let search_ms = started.elapsed().as_secs_f64() * 1000.0;
        let mut middle = vec![0f32; vectors.first().map_or(0, |v| v.len())];
        for v in &vectors {
            middle.iter_mut().zip(*v).for_each(|(m, x)| *m += x);
        }
        nearest.push(index.nearest(&middle, 400, |id| !exclude.has(id)));
        let ids: Vec<String> = nearest
            .iter()
            .flatten()
            .map(|(id, _)| id.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let candidates: HashMap<_, _> =
            boogiebox_db::sound_profiles::sound_candidates(conn, "harness", &ids)
                .unwrap()
                .into_iter()
                .map(|c| (c.track.id.to_string(), c))
                .collect();
        let average = nearest.pop().unwrap();
        Suggested {
            seeds: seed_rows
                .iter()
                .map(|s| rows.iter().position(|r| r.id == s.id).unwrap())
                .collect(),
            turns: take_turns(&nearest, &candidates, exclude.clone(), 6),
            average: take_turns(&[average], &candidates, exclude, 6),
            rows: candidates,
            ms: search_ms,
        }
    }

    fn suggestions_part(
        conn: &Connection,
        index: &SoundIndex,
        scale: &SimilarityScale,
        cases: &[Case],
    ) {
        println!(
            "\nsuggestions (6)  {:<10} {:>14} {:>7} {:>12} {:>9}",
            "picked by", "closest seed", "worst", "seeds served", "search ms"
        );
        for kind in ["one genre, 40", "mixed, 40", "real"] {
            let mut sums = [[0f64; 3]; 2];
            let (mut lists, mut ms) = (0.0, 0f64);
            for case in cases.iter().filter(|c| c.kind == kind) {
                let s = suggest(conn, index, scale, &case.rows);
                if s.seeds.is_empty() {
                    continue;
                }
                lists += 1.0;
                ms = ms.max(s.ms);
                for (way, picks) in [&s.turns, &s.average].into_iter().enumerate() {
                    let closest: Vec<(f64, usize)> = picks
                        .iter()
                        .map(|(id, _)| {
                            let v = index.vector(id).unwrap();
                            s.seeds
                                .iter()
                                .map(|&i| {
                                    let seed = index.vector(&case.rows[i].owner).unwrap();
                                    (scale.percentile(dot(v, seed)), i)
                                })
                                .max_by(|a, b| a.0.total_cmp(&b.0))
                                .unwrap()
                        })
                        .collect();
                    let likeness: Vec<f64> = closest.iter().map(|c| c.0).collect();
                    let served: HashSet<usize> = closest.iter().map(|c| c.1).collect();
                    sums[way][0] += mean(&likeness);
                    sums[way][1] += likeness.iter().copied().fold(1.0, f64::min);
                    sums[way][2] += served.len() as f64;
                }
            }
            if lists == 0.0 {
                continue;
            }
            for (way, label) in ["turns", "average"].into_iter().enumerate() {
                println!(
                    "{kind:<16} {label:<10} {:>14.3} {:>7.3} {:>12.1} {ms:>9.1}",
                    sums[way][0] / lists,
                    sums[way][1] / lists,
                    sums[way][2] / lists
                );
            }
        }
        for case in cases.iter().filter(|c| c.kind == "real") {
            let s = suggest(conn, index, scale, &case.rows);
            let line = |r: &PlaylistSoundRow| {
                format!(
                    "{} - {}",
                    r.artist.as_deref().unwrap_or("?"),
                    r.title.as_deref().unwrap_or("?")
                )
            };
            println!("\n{}: last added", case.name);
            for &i in &s.seeds {
                println!("    {}", line(&case.rows[i]));
            }
            for (label, picks) in [("turns", &s.turns), ("average", &s.average)] {
                println!("  {label}");
                for (id, score) in picks {
                    let t = &s.rows[id].track;
                    println!(
                        "    {:.2}  {} - {}",
                        scale.percentile(*score),
                        t.artist.as_deref().unwrap_or("?"),
                        t.title.as_deref().unwrap_or("?")
                    );
                }
            }
        }
    }

    fn write_listening_files(
        conn: &Connection,
        index: &SoundIndex,
        scale: &SimilarityScale,
        cases: &[Case],
        out: &std::path::Path,
    ) {
        std::fs::create_dir_all(out).unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT t.file_path, COALESCE(t.duration, 0), COALESCE(NULLIF(t.artist_credit, ''), ar.name, ''),
                        COALESCE(t.title, t.file_name, '')
                 FROM tracks t LEFT JOIN artists ar ON ar.id = t.artist_id WHERE t.id = ?1",
            )
            .unwrap();
        let mut m3u = |ids: &[String]| -> (String, usize) {
            let mut text = String::from("#EXTM3U\n");
            let mut missing = 0;
            for id in ids {
                let (path, seconds, artist, title): (String, f64, String, String) = stmt
                    .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                    .unwrap();
                missing += usize::from(!std::path::Path::new(&path).exists());
                text.push_str(&format!(
                    "#EXTINF:{},{artist} - {title}\n{path}\n",
                    seconds.round()
                ));
            }
            (text, missing)
        };
        for case in cases {
            let tracks: Vec<StepTrack> = case
                .rows
                .iter()
                .map(|r| StepTrack::new(r, index.vector(&r.owner).is_some()))
                .collect();
            let order = smooth_order(&tracks, STEP_WEIGHTS, |a, b| {
                let vector = |i: usize| index.vector(&case.rows[i].owner).unwrap();
                unlikeness(scale.percentile(dot(vector(a), vector(b))))
            });
            let smooth: Vec<String> = order.iter().map(|&i| case.rows[i].id.clone()).collect();
            let s = suggest(conn, index, scale, &case.rows);
            let suggested: Vec<String> = s
                .seeds
                .iter()
                .map(|&i| case.rows[i].id.clone())
                .chain(s.turns.iter().map(|(id, _)| id.clone()))
                .collect();
            for (what, ids) in [
                ("smooth order", smooth),
                ("last added + suggestions", suggested),
            ] {
                let (text, missing) = m3u(&ids);
                let file = out.join(format!("{} - {what}.m3u8", case.name));
                std::fs::write(&file, text).unwrap();
                println!(
                    "wrote {} ({} tracks, {missing} files missing here)",
                    file.display(),
                    ids.len()
                );
            }
        }
    }
}
