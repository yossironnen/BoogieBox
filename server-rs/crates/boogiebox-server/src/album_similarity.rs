//! "Sonically Similar" albums (`wip/artist-album-tiles-sonic-albums-plan.md`): an album's sound is the average of its
//! tracks' sound profiles, and albums are ranked by how close those averages are.
//!
//! Some albums (greatest hits, mostly) are close to everything. Each album's usual closeness to the rest of the
//! library is therefore taken off its score. Measured on 8,160 albums, the most repeated album went from 6 % of the
//! lists to under 2 %.

use crate::{
    sound_profiles::{blocking, db_key, lock, with_index, SoundIndex, PROFILE_DIMS},
    DbPool,
};
use boogiebox_db::{
    music::{AlbumRow, EntityId},
    sound_profiles::AlbumSoundSource,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// How long the averages are used before they are worked out again (sooner when many profiles were added).
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
/// Albums that stand for the library when an album's usual closeness is measured.
const CLOSENESS_SAMPLE: usize = 1000;
/// The closest sample albums that count as "usual".
const CLOSENESS_NEIGHBOURS: usize = 10;

struct AlbumEntry {
    id: String,
    version_group: Option<String>,
    artist_key: String,
    /// May be listed; any album with a profile can be a seed.
    listed: bool,
}

/// Every album's average profile.
#[derive(Default)]
struct AlbumIndex {
    entries: Vec<AlbumEntry>,
    positions: HashMap<String, usize>,
    vectors: Vec<[f32; PROFILE_DIMS]>,
    /// Mean similarity to the closest sample albums.
    closeness: Vec<f32>,
}

fn is_various_artists(artist_key: &str) -> bool {
    let key: String = artist_key.split_whitespace().collect();
    matches!(key.as_str(), "variousartists" | "various" | "va")
}

/// Dot product in eight lanes, which the compiler turns into vector instructions.
fn dot(a: &[f32; PROFILE_DIMS], b: &[f32; PROFILE_DIMS]) -> f32 {
    let mut lanes = [0f32; 8];
    for (x, y) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for lane in 0..8 {
            lanes[lane] += x[lane] * y[lane];
        }
    }
    lanes.iter().sum()
}

impl AlbumIndex {
    fn build(sources: Vec<AlbumSoundSource>, profiles: &SoundIndex) -> Self {
        let mut index = Self::default();
        for source in sources {
            let mut sum = [0f32; PROFILE_DIMS];
            let mut profiled = 0usize;
            for vector in source
                .profile_owners
                .iter()
                .filter_map(|id| profiles.vector(id))
            {
                profiled += 1;
                sum.iter_mut().zip(vector).for_each(|(s, x)| *s += x);
            }
            let norm = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
            if profiled == 0 || norm <= 0.0 {
                continue;
            }
            sum.iter_mut().for_each(|x| *x /= norm);
            let artist_key = boogiebox_db::editions::folded(&source.artist);
            index
                .positions
                .insert(source.id.clone(), index.entries.len());
            index.entries.push(AlbumEntry {
                listed: source.release_type != "single"
                    && !is_various_artists(&artist_key)
                    && profiled * 2 >= source.profile_owners.len(),
                id: source.id,
                version_group: source.version_group.filter(|g| !g.is_empty()),
                artist_key,
            });
            index.vectors.push(sum);
        }
        index
    }

    fn measure_closeness(&mut self) {
        let len = self.vectors.len();
        let sample: Vec<usize> = (0..len.min(CLOSENESS_SAMPLE))
            .map(|k| k * len / len.min(CLOSENESS_SAMPLE))
            .collect();
        self.closeness = (0..len)
            .map(|at| {
                let mut near: Vec<f32> = sample
                    .iter()
                    .filter(|&&other| other != at)
                    .map(|&other| dot(&self.vectors[at], &self.vectors[other]))
                    .collect();
                near.sort_unstable_by(|a, b| b.total_cmp(a));
                near.truncate(CLOSENESS_NEIGHBOURS);
                near.iter().sum::<f32>() / near.len().max(1) as f32
            })
            .collect();
    }

    /// Album ids with their cosine to `seed`, best match first: one per artist, without the seed's artist and its
    /// other versions.
    fn similar(&self, seed: &str) -> Vec<(String, f32)> {
        let Some(&at) = self.positions.get(seed) else {
            return Vec::new();
        };
        let own = &self.entries[at];
        let mut scored: Vec<(usize, f32, f32)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(i, e)| {
                *i != at
                    && e.listed
                    && e.artist_key != own.artist_key
                    && (e.version_group.is_none() || e.version_group != own.version_group)
            })
            .map(|(i, _)| {
                let cosine = dot(&self.vectors[at], &self.vectors[i]);
                (i, cosine, 2.0 * cosine - self.closeness[i])
            })
            .collect();
        scored.sort_unstable_by(|a, b| b.2.total_cmp(&a.2));
        let mut artists: HashSet<&str> = HashSet::new();
        scored
            .into_iter()
            .filter(|(i, _, _)| artists.insert(&self.entries[*i].artist_key))
            .map(|(i, cosine, _)| (self.entries[i].id.clone(), cosine))
            .collect()
    }
}

struct Cached {
    source: usize,
    profiles: usize,
    built: Instant,
    index: Arc<AlbumIndex>,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
static BUILD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Forgets the averages (another database became active, or the sound profiles left memory).
pub(crate) fn reset() {
    *lock(&CACHE) = None;
}

fn cached(source: usize, profiles: usize) -> Option<Arc<AlbumIndex>> {
    lock(&CACHE)
        .as_ref()
        .filter(|c| {
            c.source == source
                && c.built.elapsed() < CACHE_TTL
                && c.profiles.abs_diff(profiles) * 50 <= profiles
        })
        .map(|c| c.index.clone())
}

async fn album_index(db: &DbPool) -> Result<Arc<AlbumIndex>, String> {
    let source = db_key(db);
    let profiles = with_index(db, SoundIndex::len).await?;
    if let Some(index) = cached(source, profiles) {
        return Ok(index);
    }
    let _building = BUILD.lock().await;
    if let Some(index) = cached(source, profiles) {
        return Ok(index);
    }
    let sources = blocking(db, boogiebox_db::sound_profiles::album_sound_sources).await?;
    let mut index = with_index(db, move |loaded| AlbumIndex::build(sources, loaded)).await?;
    let index = tokio::task::spawn_blocking(move || {
        index.measure_closeness();
        Arc::new(index)
    })
    .await
    .map_err(|e| e.to_string())?;
    *lock(&CACHE) = Some(Cached {
        source,
        profiles,
        built: Instant::now(),
        index: index.clone(),
    });
    Ok(index)
}

/// Up to `limit` albums that sound like `album_id`, with the cosine of the two averages. `Ok(None)` for an unknown
/// album; empty when it has no sound profiles.
pub async fn similar_albums(
    db: &DbPool,
    user_id: &str,
    album_id: &EntityId,
    limit: usize,
) -> Result<Option<Vec<(AlbumRow, f32)>>, String> {
    let (user, id) = (user_id.to_string(), album_id.clone());
    let known = blocking(db, move |conn| {
        boogiebox_db::music::get_album(conn, &user, &id)
    })
    .await?;
    if known.is_none() {
        return Ok(None);
    }
    let index = album_index(db).await?;
    let (user, seed) = (user_id.to_string(), album_id.to_string());
    blocking(db, move |conn| {
        let mut out = Vec::with_capacity(limit);
        for (id, cosine) in index.similar(&seed) {
            if out.len() >= limit {
                break;
            }
            // An album deleted since the averages were made is skipped.
            let id = boogiebox_db::music::coerce_entity_id(&id);
            if let Some(album) = boogiebox_db::music::get_album(conn, &user, &id)? {
                out.push((album, cosine));
            }
        }
        Ok(out)
    })
    .await
    .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound_profiles::{reset_index, test_profile, LANE_TEST_LOCK};

    fn source(id: &str, artist: &str, owners: &[&str]) -> AlbumSoundSource {
        AlbumSoundSource {
            id: id.into(),
            version_group: Some(format!("group-{id}")),
            artist: artist.into(),
            release_type: "album".into(),
            profile_owners: owners.iter().map(|o| (*o).to_string()).collect(),
        }
    }

    /// Tracks `t0`..`t5`, each further from `t0` than the one before.
    fn profiles() -> SoundIndex {
        let mut index = SoundIndex::default();
        for (id, tilt) in [
            ("t0", 0),
            ("t1", 0x2E66),
            ("t2", 0x3266),
            ("t3", 0x34CD),
            ("t4", 0x3800),
            ("t5", 0x3C00),
        ] {
            index.upsert(id, &test_profile(tilt));
        }
        index
    }

    fn similar(sources: Vec<AlbumSoundSource>, seed: &str) -> Vec<String> {
        let mut index = AlbumIndex::build(sources, &profiles());
        // Without the closeness correction, so the order is the plain distance.
        index.closeness = vec![0.0; index.entries.len()];
        index.similar(seed).into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn lists_one_album_per_artist_and_leaves_out_what_the_plan_leaves_out() {
        let mut version = source("version", "Someone Else", &["t1"]);
        version.version_group = Some("group-seed".into());
        let mut single = source("single", "Cee", &["t1"]);
        single.release_type = "single".into();
        let sources = vec![
            source("seed", "Ay", &["t0"]),
            source("own", "AY", &["t1"]),
            version,
            single,
            source("va", "Various Artists", &["t1"]),
            source("partly", "Dee", &["t1", "x1", "x2"]),
            source("b-far", "Bee", &["t4"]),
            source("b-near", "Bee", &["t2"]),
            source("half", "Eee", &["t3", "x1"]),
            source("bare", "Eff", &["x1"]),
            source("far", "Gee", &["t5"]),
        ];
        assert_eq!(similar(sources, "seed"), ["b-near", "half", "far"]);
    }

    #[test]
    fn an_albums_sound_is_the_average_of_its_tracks() {
        // Tracks at both ends average out to the middle, closer to t3 than either end is.
        let sources = || {
            vec![
                source("mixed", "Ay", &["t0", "t5"]),
                source("low", "Bee", &["t0"]),
                source("mid", "Cee", &["t3"]),
                source("high", "Dee", &["t5"]),
            ]
        };
        assert_eq!(similar(sources(), "mixed")[0], "mid");
        assert!(similar(sources(), "unknown").is_empty());
    }

    #[test]
    fn an_album_close_to_everything_loses_to_a_real_match() {
        let mut index = AlbumIndex::build(
            vec![
                source("seed", "Ay", &["t0"]),
                source("hits", "Bee", &["t1"]),
                source("match", "Cee", &["t2"]),
            ],
            &profiles(),
        );
        index.closeness = vec![0.0, 0.9, 0.5];
        assert_eq!(index.similar("seed")[0].0, "match");
        index.measure_closeness();
        assert_eq!(index.closeness.len(), 3);
        assert!(index.closeness.iter().all(|c| (0.0..=1.001).contains(c)));
    }

    #[test]
    fn a_library_with_one_album_or_none_has_no_matches() {
        let mut empty = AlbumIndex::default();
        empty.measure_closeness();
        assert!(empty.similar("seed").is_empty());
        let mut one = AlbumIndex::build(vec![source("seed", "Ay", &["t0"])], &profiles());
        one.measure_closeness();
        assert!(one.similar("seed").is_empty());
    }

    /// Real-library timing: `BOOGIEBOX_SIMILAR_ALBUMS_DB` = a **copy** of a current database, optionally
    /// `BOOGIEBOX_SIMILAR_ALBUMS_TITLE`. Run with `--release -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "needs a database copy"]
    async fn real_library_similar_albums() {
        let _guard = LANE_TEST_LOCK.lock().await;
        reset_index();
        let path =
            std::env::var("BOOGIEBOX_SIMILAR_ALBUMS_DB").expect("BOOGIEBOX_SIMILAR_ALBUMS_DB");
        let title =
            std::env::var("BOOGIEBOX_SIMILAR_ALBUMS_TITLE").unwrap_or_else(|_| "Dirt".into());
        let conn = rusqlite::Connection::open(path).expect("open");
        let seed: String = conn
            .query_row("SELECT id FROM albums WHERE title = ?1", [&title], |r| {
                r.get(0)
            })
            .expect("seed album");
        let db: DbPool = Arc::new(Mutex::new(conn));
        let seed = boogiebox_db::music::coerce_entity_id(&seed);
        with_index(&db, SoundIndex::len).await.expect("profiles");
        for round in ["first", "cached"] {
            let started = Instant::now();
            let found = similar_albums(&db, "", &seed, 12).await.unwrap().unwrap();
            eprintln!("{round}: {} albums in {:?}", found.len(), started.elapsed());
            if round == "first" {
                for (album, cosine) in &found {
                    eprintln!(
                        "  {cosine:.3} {} - {}",
                        album.album_artist.as_deref().unwrap_or("?"),
                        album.title
                    );
                }
            }
            assert!(!found.is_empty());
        }
        reset_index();
    }
}
