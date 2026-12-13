//! Sound journeys: a path of tracks from one song to another through sound profiles
//! (`wip/sonic-similarity-journeys-plan.md` §4.3). Shared by OpenSubsonic `findSonicPath` and the web journey.
//!
//! The path follows evenly spaced points on the arc between the two songs' profiles; each slot takes the closest
//! track to its point that keeps the steps smooth and the artists varied, then one pass swaps out the roughest step.

use std::collections::{HashMap, HashSet};

use boogiebox_db::sound_profiles::SoundCandidate;

use crate::sound_profiles::{artist_key, blocking, library_scale, with_index, SongSet, SoundIndex};
use crate::DbPool;

/// Candidates looked at per slot.
pub const SLOT_CANDIDATES: usize = 50;
/// Candidates per slot on the second, wider look (when the first left a slot with nothing usable).
pub const SLOT_CANDIDATES_WIDE: usize = 400;
/// How a slot's candidates are scored: likeness to the slot's point, plus `continuity` × likeness to the previous
/// track, less `progress` × how far the candidate is from the slot's place on the way (more like B than like A,
/// on the scale of the two ends).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuning {
    pub continuity: f32,
    pub progress: f32,
}

/// From the phase 0 harness (dev library, two sets of 30 journeys): progress 1.0 takes the share of steps that
/// move towards B from ~0.65 to 0.85–0.92 for a small loss of step smoothness (plan §0).
pub const TUNING: Tuning = Tuning {
    continuity: 0.25,
    progress: 1.0,
};
/// Tracks per artist in one journey, the two ends' artists included.
pub const PER_ARTIST: usize = 2;
/// Above this cosine the two ends are treated as one point (no arc to follow).
const SAME_POINT: f32 = 0.9999;

/// Points spaced evenly on the arc from `a` to `b` (unit vectors), ends left out: `slots` points.
pub fn waypoints(a: &[f32], b: &[f32], slots: usize) -> Vec<Vec<f32>> {
    let cos = dot(a, b).clamp(-1.0, 1.0);
    let angle = cos.acos();
    (1..=slots)
        .map(|k| {
            let t = k as f32 / (slots + 1) as f32;
            let point: Vec<f32> = if cos > SAME_POINT || angle.sin().abs() < 1e-6 {
                a.iter()
                    .zip(b)
                    .map(|(x, y)| x * (1.0 - t) + y * t)
                    .collect()
            } else {
                let wa = ((1.0 - t) * angle).sin() / angle.sin();
                let wb = (t * angle).sin() / angle.sin();
                a.iter().zip(b).map(|(x, y)| x * wa + y * wb).collect()
            };
            unit(point)
        })
        .collect()
}

/// For each waypoint, the nearest profiled tracks (cosine to the point, best first), the two ends left out.
pub fn slot_candidates(
    index: &SoundIndex,
    points: &[Vec<f32>],
    start: &str,
    end: &str,
    per_slot: usize,
) -> Vec<Vec<(String, f32)>> {
    points
        .iter()
        .map(|p| index.nearest(p, per_slot, |id| id != start && id != end))
        .collect()
}

/// The two ends of a journey: their profile owners' vectors and rows.
pub struct Ends<'a> {
    pub start_vector: &'a [f32],
    pub end_vector: &'a [f32],
    pub start: &'a SoundCandidate,
    pub end: &'a SoundCandidate,
}

/// Picks the tracks between the ends (in order, ends not included). `vector` gives a track's unit profile;
/// `rows` the candidates' rows (a candidate without a row is skipped). A slot with nothing usable is left out, so
/// the path can come out shorter than asked.
pub fn choose<'v>(
    ends: &Ends<'_>,
    slots: &[Vec<(String, f32)>],
    vector: impl Fn(&str) -> Option<&'v [f32]>,
    rows: &HashMap<String, SoundCandidate>,
    tuning: Tuning,
) -> Vec<String> {
    let place = |v: &[f32]| dot(v, ends.end_vector) - dot(v, ends.start_vector);
    let (from, to) = (place(ends.start_vector), place(ends.end_vector));
    let span = (to - from).abs().max(1e-3);
    let mut rules = Rules::new(ends);
    let mut picked: Vec<String> = Vec::with_capacity(slots.len());
    let mut prev: Vec<f32> = ends.start_vector.to_vec();
    let mut prev_artist = artist_key(ends.start);
    let end_artist = artist_key(ends.end);
    for (k, slot) in slots.iter().enumerate() {
        let target = from + (to - from) * (k + 1) as f32 / (slots.len() + 1) as f32;
        // The last pick sits right before the end: not by the end's artist.
        let last = k + 1 == slots.len();
        let best = slot
            .iter()
            .filter_map(|(id, to_point)| {
                let row = rows.get(id)?;
                let v = vector(id)?;
                let allowed =
                    rules.allows(row, &prev_artist) && !(last && artist_key(row) == end_artist);
                allowed.then(|| {
                    let off = (place(v) - target).abs() / span;
                    let score =
                        to_point + tuning.continuity * dot(v, &prev) - tuning.progress * off;
                    (id, row, v, score)
                })
            })
            .max_by(|a, b| a.3.total_cmp(&b.3));
        if let Some((id, row, v, _)) = best {
            rules.take(row);
            prev = v.to_vec();
            prev_artist = artist_key(row);
            picked.push(id.clone());
        }
    }
    smooth_roughest(ends, slots, &vector, rows, &mut picked);
    picked
}

/// Swaps the track at the roughest step (the lower of its in and out step) for the slot candidate that raises it
/// most, once, keeping the artist and song rules.
fn smooth_roughest<'v>(
    ends: &Ends<'_>,
    slots: &[Vec<(String, f32)>],
    vector: &impl Fn(&str) -> Option<&'v [f32]>,
    rows: &HashMap<String, SoundCandidate>,
    picked: &mut [String],
) {
    if picked.is_empty() || picked.len() != slots.len() {
        // A skipped slot breaks the slot ↔ position match; leave the path as it is.
        return;
    }
    let at = |i: usize, picked: &[String]| -> Option<Vec<f32>> {
        match i {
            0 => Some(ends.start_vector.to_vec()),
            i if i == picked.len() + 1 => Some(ends.end_vector.to_vec()),
            i => vector(&picked[i - 1]).map(<[f32]>::to_vec),
        }
    };
    let worst_of = |i: usize, v: &[f32], picked: &[String]| -> Option<f32> {
        let before = at(i - 1, picked)?;
        let after = at(i + 1, picked)?;
        Some(dot(&before, v).min(dot(v, &after)))
    };
    let Some((pos, worst)) = (1..=picked.len())
        .filter_map(|i| Some((i, worst_of(i, at(i, picked)?.as_slice(), picked)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return;
    };
    // Rules as they stand without the track being replaced.
    let mut rules = Rules::new(ends);
    for (i, id) in picked.iter().enumerate() {
        if i + 1 != pos {
            if let Some(row) = rows.get(id) {
                rules.take(row);
            }
        }
    }
    let neighbour_artist = |i: usize| -> String {
        match i {
            0 => artist_key(ends.start),
            i if i == picked.len() + 1 => artist_key(ends.end),
            i => rows.get(&picked[i - 1]).map(artist_key).unwrap_or_default(),
        }
    };
    let (before_artist, after_artist) = (neighbour_artist(pos - 1), neighbour_artist(pos + 1));
    let better = slots[pos - 1]
        .iter()
        .filter(|(id, _)| *id != picked[pos - 1])
        .filter_map(|(id, _)| {
            let row = rows.get(id)?;
            let v = vector(id)?;
            let artist = artist_key(row);
            if artist == after_artist || !rules.allows(row, &before_artist) {
                return None;
            }
            Some((id, worst_of(pos, v, picked)?))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((id, score)) = better {
        if score > worst {
            picked[pos - 1] = id.clone();
        }
    }
}

/// What a journey may not repeat: a song, an album, more than `PER_ARTIST` tracks by one artist, or one artist
/// twice in a row.
struct Rules {
    songs: SongSet,
    albums: HashSet<String>,
    per_artist: HashMap<String, usize>,
}

impl Rules {
    fn new(ends: &Ends<'_>) -> Self {
        let mut rules = Self {
            songs: SongSet::default(),
            albums: HashSet::new(),
            per_artist: HashMap::new(),
        };
        rules.take(ends.start);
        rules.take(ends.end);
        rules
    }

    fn allows(&self, row: &SoundCandidate, prev_artist: &str) -> bool {
        let artist = artist_key(row);
        artist != prev_artist
            && self.per_artist.get(&artist).copied().unwrap_or(0) < PER_ARTIST
            && !row
                .track
                .album_id
                .as_ref()
                .is_some_and(|a| self.albums.contains(&a.to_string()))
            && self.songs.clone().insert(row)
    }

    fn take(&mut self, row: &SoundCandidate) {
        *self.per_artist.entry(artist_key(row)).or_default() += 1;
        if let Some(album) = &row.track.album_id {
            self.albums.insert(album.to_string());
        }
        self.songs.insert(row);
    }
}

/// Fewest and most tracks in a journey, the two ends included.
pub const MIN_TRACKS: usize = 3;
pub const MAX_TRACKS: usize = 100;

/// Which end of a journey a problem is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Start,
    End,
}

/// One track of a journey with how alike it sounds to each end (library percentiles, 0–1; -1 when the library
/// has no scale yet).
#[derive(Debug, Clone, PartialEq)]
pub struct JourneyStop {
    pub id: String,
    pub to_start: f64,
    pub to_end: f64,
}

/// What a journey request comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Journey {
    /// The start first and the end last; can be shorter than asked when the library runs out.
    Path(Vec<JourneyStop>),
    /// That end is not a known track.
    Unknown(End),
    /// That end has no sound profile (yet).
    NoProfile(End),
    /// Both ends are the same song (or copies of it).
    SameSong,
}

/// A journey of `count` tracks (clamped to `MIN_TRACKS..=MAX_TRACKS`) from `start` to `end`, through the tracks
/// `libraries` allows (all when `None`).
pub async fn journey(
    db: &DbPool,
    user_id: &str,
    start: &str,
    end: &str,
    count: usize,
    libraries: Option<HashSet<String>>,
) -> Result<Journey, String> {
    let count = count.clamp(MIN_TRACKS, MAX_TRACKS);
    let (start_id, end_id, user) = (start.to_string(), end.to_string(), user_id.to_string());
    let ends = blocking(db, move |conn| {
        let owner = |id: &str| boogiebox_db::sound_profiles::profile_owner(conn, id);
        let (Some(start_owner), Some(end_owner)) = (owner(&start_id)?, owner(&end_id)?) else {
            return Ok(None);
        };
        let rows = boogiebox_db::sound_profiles::sound_candidates(
            conn,
            &user,
            &[start_id.clone(), end_id.clone()],
        )?;
        Ok(Some((start_owner, end_owner, rows)))
    })
    .await?;
    let Some((start_owner, end_owner, rows)) = ends else {
        let start_known = blocking(db, {
            let id = start.to_string();
            move |conn| boogiebox_db::sound_profiles::profile_owner(conn, &id)
        })
        .await?
        .is_some();
        return Ok(Journey::Unknown(if start_known {
            End::End
        } else {
            End::Start
        }));
    };
    if start_owner == end_owner {
        return Ok(Journey::SameSong);
    }
    let row_of = |id: &str| rows.iter().find(|r| r.track.id.to_string() == id).cloned();
    let (Some(start_row), Some(end_row)) = (row_of(start), row_of(end)) else {
        return Ok(Journey::Unknown(End::Start));
    };

    // The ends' profiles and each slot's nearest tracks, in one look at the index.
    let (so, eo) = (start_owner.clone(), end_owner.clone());
    let found = with_index(db, move |index| {
        let a = index.vector(&so).map(<[f32]>::to_vec);
        let b = index.vector(&eo).map(<[f32]>::to_vec);
        let (Some(a), Some(b)) = (a, b) else {
            return Err(if index.vector(&so).is_none() {
                End::Start
            } else {
                End::End
            });
        };
        let points = waypoints(&a, &b, count - 2);
        let slots = slot_candidates(index, &points, &so, &eo, SLOT_CANDIDATES);
        Ok((a, b, points, slots))
    })
    .await?;
    let (a, b, points, slots) = match found {
        Ok(found) => found,
        Err(which) => return Ok(Journey::NoProfile(which)),
    };
    let ends = Ends {
        start_vector: &a,
        end_vector: &b,
        start: &start_row,
        end: &end_row,
    };

    let mut middle = pick_middle(db, user_id, &ends, slots, libraries.as_ref()).await?;
    if middle.len() < count - 2 {
        // Neighbouring slots share their nearest tracks: look wider once.
        let (so, eo) = (start_owner.clone(), end_owner.clone());
        let wide = with_index(db, move |index| {
            slot_candidates(index, &points, &so, &eo, SLOT_CANDIDATES_WIDE)
        })
        .await?;
        middle = pick_middle(db, user_id, &ends, wide, libraries.as_ref()).await?;
    }

    // Likeness of every stop to both ends.
    let mut ids = vec![start.to_string()];
    ids.extend(middle);
    ids.push(end.to_string());
    let lookup: Vec<String> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| match i {
            0 => start_owner.clone(),
            i if i == ids.len() - 1 => end_owner.clone(),
            _ => id.clone(),
        })
        .collect();
    let (va, vb) = (a.clone(), b.clone());
    let cosines: Vec<(f32, f32)> = with_index(db, move |index| {
        lookup
            .iter()
            .map(|id| {
                index
                    .vector(id)
                    .map_or((0.0, 0.0), |v| (dot(v, &va), dot(v, &vb)))
            })
            .collect()
    })
    .await?;
    let scale = library_scale(db).await?;
    let percent = |cosine: f32| match scale.as_deref() {
        Some(scale) => (scale.percentile(cosine) * 1000.0).round() / 1000.0,
        None => -1.0,
    };
    let last = ids.len() - 1;
    Ok(Journey::Path(
        ids.into_iter()
            .zip(cosines)
            .enumerate()
            .map(|(i, (id, (to_a, to_b)))| JourneyStop {
                id,
                to_start: if i == 0 { 1.0 } else { percent(to_a) },
                to_end: if i == last { 1.0 } else { percent(to_b) },
            })
            .collect(),
    ))
}

/// Loads the slot candidates' rows (only the allowed libraries) and picks the middle of the journey.
async fn pick_middle(
    db: &DbPool,
    user_id: &str,
    ends: &Ends<'_>,
    slots: Vec<Vec<(String, f32)>>,
    libraries: Option<&HashSet<String>>,
) -> Result<Vec<String>, String> {
    let mut wanted: Vec<String> = slots.iter().flatten().map(|(id, _)| id.clone()).collect();
    wanted.sort();
    wanted.dedup();
    let user = user_id.to_string();
    let rows = blocking(db, move |conn| {
        boogiebox_db::sound_profiles::sound_candidates(conn, &user, &wanted)
    })
    .await?;
    let rows: HashMap<String, SoundCandidate> = rows
        .into_iter()
        .filter(|c| {
            libraries
                .is_none_or(|allowed| c.library_id.as_ref().is_some_and(|l| allowed.contains(l)))
        })
        .map(|c| (c.track.id.to_string(), c))
        .collect();
    let ids: HashSet<String> = rows.keys().cloned().collect();
    let vectors: HashMap<String, Vec<f32>> = with_index(db, move |index| {
        ids.into_iter()
            .filter_map(|id| index.vector(&id).map(|v| (id, v.to_vec())))
            .collect()
    })
    .await?;
    Ok(choose(
        ends,
        &slots,
        |id| vectors.get(id).map(Vec::as_slice),
        &rows,
        TUNING,
    ))
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane(deg: f32) -> Vec<f32> {
        let r = deg.to_radians();
        vec![r.cos(), r.sin()]
    }

    #[test]
    fn waypoints_are_evenly_spaced_on_the_arc() {
        let points = waypoints(&plane(0.0), &plane(90.0), 2);
        assert_eq!(points.len(), 2);
        for (p, deg) in points.iter().zip([30.0f32, 60.0]) {
            let want = plane(deg);
            assert!((p[0] - want[0]).abs() < 1e-5 && (p[1] - want[1]).abs() < 1e-5);
        }
    }

    #[test]
    fn waypoints_between_one_point_stay_there() {
        let points = waypoints(&plane(10.0), &plane(10.0), 3);
        assert!(points.iter().all(|p| dot(p, &plane(10.0)) > 0.9999));
    }

    fn row(id: &str, artist: &str, album: &str) -> SoundCandidate {
        crate::sound_profiles::test_candidate(id, artist, album, &format!("Song {id}"), "lib")
    }

    /// Runs `choose` on 2-D tracks at these angles (degrees) from a start at 0° to an end at 90°, every track a
    /// candidate for every slot.
    fn run(tracks: &[(&str, &str, &str, f32)], slots: usize) -> Vec<String> {
        let start = row("A", "start-artist", "start-album");
        let end = row("B", "end-artist", "end-album");
        let vectors: HashMap<String, Vec<f32>> = tracks
            .iter()
            .map(|(id, _, _, deg)| (id.to_string(), plane(*deg)))
            .collect();
        let rows: HashMap<String, SoundCandidate> = tracks
            .iter()
            .map(|(id, artist, album, _)| (id.to_string(), row(id, artist, album)))
            .collect();
        let (a, b) = (plane(0.0), plane(90.0));
        let points = waypoints(&a, &b, slots);
        let slots: Vec<Vec<(String, f32)>> = points
            .iter()
            .map(|p| {
                let mut near: Vec<(String, f32)> = vectors
                    .iter()
                    .map(|(id, v)| (id.clone(), dot(v, p)))
                    .collect();
                near.sort_by(|x, y| y.1.total_cmp(&x.1));
                near
            })
            .collect();
        let ends = Ends {
            start_vector: &a,
            end_vector: &b,
            start: &start,
            end: &end,
        };
        choose(
            &ends,
            &slots,
            |id| vectors.get(id).map(Vec::as_slice),
            &rows,
            TUNING,
        )
    }

    #[test]
    fn choose_follows_the_arc_in_order() {
        let path = run(
            &[
                ("t1", "a1", "x1", 22.0),
                ("t2", "a2", "x2", 45.0),
                ("t3", "a3", "x3", 68.0),
            ],
            3,
        );
        assert_eq!(path, ["t1", "t2", "t3"]);
    }

    #[test]
    fn choose_never_repeats_an_artist_in_a_row_or_more_than_twice() {
        // The best track for every slot is by one artist; the others are a little further off.
        let path = run(
            &[
                ("s1", "star", "x1", 22.5),
                ("s2", "star", "x2", 45.0),
                ("s3", "star", "x3", 67.5),
                ("o1", "o1", "y1", 20.0),
                ("o2", "o2", "y2", 47.0),
                ("o3", "o3", "y3", 70.0),
            ],
            3,
        );
        assert_eq!(path.len(), 3);
        let stars = path.iter().filter(|id| id.starts_with('s')).count();
        assert!(stars <= PER_ARTIST, "{path:?}");
        assert!(
            path.windows(2)
                .all(|w| !(w[0].starts_with('s') && w[1].starts_with('s'))),
            "{path:?}"
        );
    }

    #[test]
    fn choose_skips_the_ends_albums_and_artists_beyond_the_cap() {
        let path = run(
            &[
                ("same-album", "other", "start-album", 30.0),
                ("end-artist-1", "end-artist", "z1", 45.0),
                ("end-artist-2", "end-artist", "z2", 60.0),
                ("free", "free", "z3", 50.0),
            ],
            2,
        );
        assert!(!path.contains(&"same-album".to_string()), "{path:?}");
        // The end's artist already has one track (the end): one more at most, and not right before the end.
        assert!(
            path.iter()
                .filter(|id| id.starts_with("end-artist"))
                .count()
                <= 1,
            "{path:?}"
        );
        assert_ne!(path.last().map(String::as_str), Some("end-artist-2"));
    }

    // ── Phase 0 harness ──────────────────────────────────────────────────────────

    use crate::sound_profiles::{SimilarityScale, MODEL_ID, MODEL_VERSION};

    struct PathStats {
        kind: &'static str,
        direct: f64,
        steps: Vec<f64>,
        monotonic: f64,
        tolerant: f64,
        thirds: bool,
        adjacent_same_artist: usize,
        max_per_artist: usize,
        len: usize,
        wanted: usize,
        ms: f64,
    }

    /// Phase 0 of `wip/sonic-similarity-journeys-plan.md`: 30 journeys on a real library (10 inside one genre,
    /// 10 across genres, 10 between far-apart songs), 25 tracks each. `SOUND_JOURNEY_HARNESS_DB` = a boogiebox.db
    /// (opened read-only); `SOUND_JOURNEY_HARNESS_SEED` picks other pairs.
    #[tokio::test]
    #[ignore = "needs SOUND_JOURNEY_HARNESS_DB"]
    async fn journey_harness_on_a_real_library() {
        let Ok(path) = std::env::var("SOUND_JOURNEY_HARNESS_DB") else {
            eprintln!("set SOUND_JOURNEY_HARNESS_DB");
            return;
        };
        let mut seed: u64 = std::env::var("SOUND_JOURNEY_HARNESS_SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(7);
        let conn = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();

        let mut index = SoundIndex::default();
        let mut pages: Vec<(String, Vec<u8>)> = Vec::new();
        let mut after = String::new();
        loop {
            let page = boogiebox_db::sound_profiles::profiles_page(
                &conn,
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
            pages.extend(page);
        }
        assert!(index.len() > 100, "too few profiles: {}", index.len());
        let scale = SimilarityScale::from_vectors(&index.spread_sample(800)).unwrap();

        // Preferred tracks with a profile, with rows and a genre.
        let copies: HashSet<String> = conn
            .prepare("SELECT id FROM tracks WHERE copy_of IS NOT NULL")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let ids: Vec<String> = index
            .ids()
            .iter()
            .filter(|id| !copies.contains(*id))
            .cloned()
            .collect();
        let all_rows: HashMap<String, SoundCandidate> =
            boogiebox_db::sound_profiles::sound_candidates(&conn, "harness", &ids)
                .unwrap()
                .into_iter()
                .map(|c| (c.track.id.to_string(), c))
                .collect();
        let genre_of = |id: &str| -> String {
            all_rows
                .get(id)
                .and_then(|c| c.track.genre.as_deref())
                .map(|g| g.trim().to_lowercase())
                .unwrap_or_default()
        };
        let mut by_genre: HashMap<String, Vec<String>> = HashMap::new();
        for id in all_rows.keys() {
            let g = genre_of(id);
            if !g.is_empty() {
                by_genre.entry(g).or_default().push(id.clone());
            }
        }
        let mut big: Vec<String> = by_genre
            .iter()
            .filter(|(_, v)| v.len() >= 30)
            .map(|(g, _)| g.clone())
            .collect();
        big.sort();
        for v in by_genre.values_mut() {
            v.sort();
        }
        let mut pool: Vec<String> = all_rows.keys().cloned().collect();
        pool.sort();
        eprintln!(
            "library: {} profiles, {} usable rows, {} genres with 30+ tracks",
            index.len(),
            all_rows.len(),
            big.len()
        );

        let mut below = move |bound: usize| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) as usize) % bound
        };
        let mut pairs: Vec<(&'static str, String, String)> = Vec::new();
        let artist = |id: &str| all_rows.get(id).map(artist_key).unwrap_or_default();
        let cos_ids = |a: &str, b: &str| dot(index.vector(a).unwrap(), index.vector(b).unwrap());
        while pairs.iter().filter(|p| p.0 == "same genre").count() < 10 {
            let g = &big[below(big.len())];
            let list = &by_genre[g];
            let (a, b) = (&list[below(list.len())], &list[below(list.len())]);
            if a != b && artist(a) != artist(b) {
                pairs.push(("same genre", a.clone(), b.clone()));
            }
        }
        while pairs.iter().filter(|p| p.0 == "cross genre").count() < 10 && big.len() > 1 {
            let (ga, gb) = (&big[below(big.len())], &big[below(big.len())]);
            if ga == gb {
                continue;
            }
            let a = &by_genre[ga][below(by_genre[ga].len())];
            let b = &by_genre[gb][below(by_genre[gb].len())];
            pairs.push(("cross genre", a.clone(), b.clone()));
        }
        let mut tries = 0;
        while pairs.iter().filter(|p| p.0 == "far apart").count() < 10 && tries < 100_000 {
            tries += 1;
            let (a, b) = (&pool[below(pool.len())], &pool[below(pool.len())]);
            if a != b && scale.percentile(cos_ids(a, b)) < 0.05 {
                pairs.push(("far apart", a.clone(), b.clone()));
            }
        }

        const COUNT: usize = 25;
        let env_f = |k: &str, d: f32| {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        let tuning = Tuning {
            continuity: env_f("SOUND_JOURNEY_CONTINUITY", TUNING.continuity),
            progress: env_f("SOUND_JOURNEY_PROGRESS", TUNING.progress),
        };
        eprintln!("tuning: {tuning:?}");
        let mut stats: Vec<PathStats> = Vec::new();
        for (kind, a, b) in &pairs {
            let started = std::time::Instant::now();
            let (va, vb) = (index.vector(a).unwrap(), index.vector(b).unwrap());
            let points = waypoints(va, vb, COUNT - 2);
            let ends = Ends {
                start_vector: va,
                end_vector: vb,
                start: &all_rows[a],
                end: &all_rows[b],
            };
            let slots = slot_candidates(&index, &points, a, b, SLOT_CANDIDATES);
            let mut middle = choose(&ends, &slots, |id| index.vector(id), &all_rows, tuning);
            if middle.len() < slots.len() {
                let slots = slot_candidates(&index, &points, a, b, SLOT_CANDIDATES_WIDE);
                middle = choose(&ends, &slots, |id| index.vector(id), &all_rows, tuning);
            }
            let ms = started.elapsed().as_secs_f64() * 1000.0;

            let mut path = vec![a.clone()];
            path.extend(middle);
            path.push(b.clone());
            let vecs: Vec<&[f32]> = path.iter().map(|id| index.vector(id).unwrap()).collect();
            let steps: Vec<f64> = vecs
                .windows(2)
                .map(|w| scale.percentile(dot(w[0], w[1])))
                .collect();
            // Position along the way: how much more like B than like A.
            let pos: Vec<f32> = vecs.iter().map(|v| dot(v, vb) - dot(v, va)).collect();
            let monotonic =
                pos.windows(2).filter(|w| w[1] >= w[0]).count() as f64 / (pos.len() - 1) as f64;
            let span = (pos[pos.len() - 1] - pos[0]).abs().max(1e-3);
            let tolerant = pos
                .windows(2)
                .filter(|w| w[1] >= w[0] - 0.05 * span)
                .count() as f64
                / (pos.len() - 1) as f64;
            let thirds = {
                let n = pos.len();
                let avg = |r: std::ops::Range<usize>| {
                    let len = r.len().max(1) as f32;
                    r.map(|i| pos[i]).sum::<f32>() / len
                };
                let (x, y, z) = (avg(0..n / 3), avg(n / 3..2 * n / 3), avg(2 * n / 3..n));
                x < y && y < z
            };
            let artists: Vec<String> = path.iter().map(|id| artist(id)).collect();
            let adjacent_same_artist = artists.windows(2).filter(|w| w[0] == w[1]).count();
            let mut counts: HashMap<&str, usize> = HashMap::new();
            for x in &artists {
                *counts.entry(x.as_str()).or_default() += 1;
            }
            stats.push(PathStats {
                kind,
                direct: scale.percentile(cos_ids(a, b)),
                steps,
                monotonic,
                tolerant,
                thirds,
                adjacent_same_artist,
                max_per_artist: counts.values().copied().max().unwrap_or(0),
                len: path.len(),
                wanted: COUNT,
                ms,
            });
        }

        // Baseline: a random track's step to its 1st and 10th nearest neighbour.
        let mut nn1 = Vec::new();
        let mut nn10 = Vec::new();
        for _ in 0..200 {
            let id = &pool[below(pool.len())];
            let near = index.nearest(index.vector(id).unwrap(), 11, |x| x != id);
            if near.len() == 11 {
                nn1.push(scale.percentile(near[0].1));
                nn10.push(scale.percentile(near[9].1));
            }
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        eprintln!(
            "baseline step percentile: random pair 0.500, 1st neighbour {:.3}, 10th neighbour {:.3}",
            mean(&nn1),
            mean(&nn10)
        );
        eprintln!(
            "{:<12} {:>6} {:>9} {:>9} {:>8} {:>6} {:>5} {:>5} {:>7}",
            "kind", "direct", "step mean", "step min", "monotone", "adjArt", "maxA", "len", "ms"
        );
        for s in &stats {
            eprintln!(
                "{:<12} {:>6.3} {:>9.3} {:>9.3} {:>8.2} {:>6} {:>5} {:>2}/{:<2} {:>7.1}",
                s.kind,
                s.direct,
                mean(&s.steps),
                s.steps.iter().copied().fold(1.0, f64::min),
                s.monotonic,
                s.adjacent_same_artist,
                s.max_per_artist,
                s.len,
                s.wanted,
                s.ms
            );
        }
        for kind in ["same genre", "cross genre", "far apart"] {
            let group: Vec<&PathStats> = stats.iter().filter(|s| s.kind == kind).collect();
            if group.is_empty() {
                continue;
            }
            let all_steps: Vec<f64> = group.iter().flat_map(|s| s.steps.clone()).collect();
            let mins: Vec<f64> = group
                .iter()
                .map(|s| s.steps.iter().copied().fold(1.0, f64::min))
                .collect();
            let mono: Vec<f64> = group.iter().map(|s| s.monotonic).collect();
            let tol: Vec<f64> = group.iter().map(|s| s.tolerant).collect();
            let thirds = group.iter().filter(|s| s.thirds).count();
            let full = group.iter().filter(|s| s.len == s.wanted).count();
            let direct: Vec<f64> = group.iter().map(|s| s.direct).collect();
            let ms: Vec<f64> = group.iter().map(|s| s.ms).collect();
            eprintln!(
                "SUMMARY {kind:<12} n={} direct {:.3} | step mean {:.3} min(avg) {:.3} | monotone {:.2} tol5% {:.2} thirds {}/{} | full {}/{} | ms {:.1} (max {:.1})",
                group.len(),
                mean(&direct),
                mean(&all_steps),
                mean(&mins),
                mean(&mono),
                mean(&tol),
                thirds,
                group.len(),
                full,
                group.len(),
                mean(&ms),
                ms.iter().copied().fold(0.0, f64::max)
            );
        }

        // Speed at the production library's size: the same profiles repeated under new ids up to ~60,000.
        let mut big_index = SoundIndex::default();
        let copies = 60_000 / pages.len().max(1) + 1;
        for c in 0..copies {
            for (id, profile) in &pages {
                big_index.upsert(&format!("{id}#{c}"), profile);
            }
        }
        let (a, b) = (&pairs[0].1, &pairs[0].2);
        let started = std::time::Instant::now();
        let points = waypoints(
            index.vector(a).unwrap(),
            index.vector(b).unwrap(),
            COUNT - 2,
        );
        let slots = slot_candidates(
            &big_index,
            &points,
            &format!("{a}#0"),
            &format!("{b}#0"),
            SLOT_CANDIDATES,
        );
        eprintln!(
            "speed at {} profiles: slot search for a {COUNT}-track journey {:.1} ms ({} slots)",
            big_index.len(),
            started.elapsed().as_secs_f64() * 1000.0,
            slots.len()
        );
    }
}
