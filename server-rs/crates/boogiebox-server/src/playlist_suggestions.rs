//! Playlist Suggestions: tracks from the library that sound like the ones a playlist got last
//! (`wip/playlist-suggestions-smooth-order-plan.md`).
//!
//! Each of the last few additions looks for its own nearest tracks, and they take turns, newest first. (An average
//! of them would land between the styles of a varied playlist and match none of them.)

use std::collections::{HashMap, HashSet};

use boogiebox_db::music::EntityId;
use boogiebox_db::playlists::{is_smart_playlist, playlist_sound_rows, PlaylistSoundRow};
use boogiebox_db::sound_profiles::{sound_candidates, SoundCandidate};

use crate::sound_profiles::{
    artist_key, artist_name_key, blocking, library_scale, with_index, SongSet,
};
use crate::DbPool;

/// How many of the last additions suggestions start from.
pub const SEEDS: usize = 5;
/// How far back to look for additions that have a profile.
pub const SEED_LOOKBACK: usize = 30;
/// Suggestions on screen at once.
pub const GROUP: usize = 6;
/// Tracks per artist in one group, and in the whole answer.
const PER_ARTIST_IN_GROUP: usize = 1;
const PER_ARTIST: usize = 2;
/// A match has to be more like its seed than this share of the library's pairs. A seed without such matches passes
/// its turn: a few good suggestions beat six with odd ones among them.
pub const MIN_LIKENESS: f64 = 0.9;
/// Matches read per seed, and how many more when the picking rules leave the answer short.
const FIRST_SEARCH: usize = 100;
const WIDE_SEARCH: usize = 800;
/// A track the user rated this low (of 5) is not suggested.
const LOW_RATING: f64 = 2.0;

/// The last additions that have a profile, newest first, each song once (three mixes of one song would take three
/// turns). A batch add gives every track the same time, so the position decides between them.
pub fn seeds(
    rows: &[PlaylistSoundRow],
    has_profile: impl Fn(&str) -> bool,
) -> Vec<&PlaylistSoundRow> {
    let mut newest: Vec<&PlaylistSoundRow> = rows.iter().collect();
    newest.sort_by(|a, b| {
        b.added_at
            .cmp(&a.added_at)
            .then(b.position.cmp(&a.position))
    });
    let mut songs = SongSet::default();
    newest
        .into_iter()
        .take(SEED_LOOKBACK)
        .filter(|r| has_profile(&r.owner) && add_song(&mut songs, r))
        .take(SEEDS)
        .collect()
}

/// Adds a playlist track's song; `false` when the set already holds it.
fn add_song(songs: &mut SongSet, row: &PlaylistSoundRow) -> bool {
    songs.insert_song(
        row.title.as_deref(),
        artist_name_key(row.artist.as_deref(), row.artist_id.as_deref()),
        row.duration,
    )
}

/// What a playlist rules out: its own tracks and their copies, other versions of its songs, and the seeds' albums.
#[derive(Debug, Clone, Default)]
pub struct Exclusions {
    owners: HashSet<String>,
    songs: SongSet,
    albums: HashSet<String>,
}

impl Exclusions {
    pub fn new(rows: &[PlaylistSoundRow], seeds: &[&PlaylistSoundRow]) -> Self {
        let mut out = Self::default();
        for row in rows {
            out.owners.insert(row.id.clone());
            out.owners.insert(row.owner.clone());
            add_song(&mut out.songs, row);
        }
        out.albums
            .extend(seeds.iter().filter_map(|s| s.album_id.clone()));
        out
    }

    /// Whether the index should skip this track.
    pub fn has(&self, id: &str) -> bool {
        self.owners.contains(id)
    }
}

/// Picks up to `limit` tracks: the seeds take turns, each with its best match that is still allowed.
/// `nearest[s]` holds seed `s`'s matches, best first and none under [`MIN_LIKENESS`]; `rows` their rows (a match without a row is skipped).
pub fn take_turns(
    nearest: &[Vec<(String, f32)>],
    rows: &HashMap<String, SoundCandidate>,
    exclude: Exclusions,
    limit: usize,
) -> Vec<(String, f32)> {
    let Exclusions {
        owners,
        mut songs,
        albums,
    } = exclude;
    let mut taken = owners;
    let mut in_all: HashMap<String, usize> = HashMap::new();
    let mut in_group: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<(String, f32)> = Vec::new();
    // Set when no seed finds anything within the group's artist limit; then only the overall limit counts.
    let mut relaxed = false;
    while out.len() < limit {
        let before = out.len();
        for matches in nearest {
            if out.len() >= limit {
                break;
            }
            let found = matches.iter().find_map(|(id, score)| {
                let row = rows.get(id)?;
                let artist = artist_key(row);
                let count = |m: &HashMap<String, usize>| m.get(&artist).copied().unwrap_or(0);
                let allowed = !taken.contains(id)
                    && row.track.rating.is_none_or(|r| r > LOW_RATING)
                    && !row
                        .track
                        .album_id
                        .as_ref()
                        .is_some_and(|a| albums.contains(&a.to_string()))
                    && count(&in_all) < PER_ARTIST
                    && (relaxed || count(&in_group) < PER_ARTIST_IN_GROUP)
                    && songs.insert(row);
                allowed.then(|| (id.clone(), *score, artist))
            });
            let Some((id, score, artist)) = found else {
                continue;
            };
            taken.insert(id.clone());
            *in_all.entry(artist.clone()).or_default() += 1;
            *in_group.entry(artist).or_default() += 1;
            out.push((id, score));
            if out.len().is_multiple_of(GROUP) {
                in_group.clear();
                relaxed = false;
            }
        }
        if out.len() == before {
            if relaxed {
                break;
            }
            relaxed = true;
        }
    }
    out
}

/// What asking for a playlist's suggestions gives.
pub enum Suggestions {
    /// The user has no such playlist.
    Unknown,
    /// Rules pick a smart playlist's tracks; nothing can be added to it.
    Smart,
    /// Tracks and how alike each is to its seed (cosine). Empty when none of the last additions has a profile, or
    /// nothing in the library comes close.
    Tracks(Vec<(SoundCandidate, f32)>),
}

/// Up to `limit` tracks that sound like a manual playlist's last additions.
pub async fn suggestions(
    db: &DbPool,
    playlist_id: EntityId,
    user_id: &str,
    limit: usize,
) -> Result<Suggestions, String> {
    let user = user_id.to_owned();
    let (rows, smart) = blocking(db, move |conn| {
        Ok((
            playlist_sound_rows(conn, &playlist_id, &user)?,
            is_smart_playlist(conn, &playlist_id)?,
        ))
    })
    .await?;
    let Some(rows) = rows else {
        return Ok(Suggestions::Unknown);
    };
    if smart {
        return Ok(Suggestions::Smart);
    }
    if rows.is_empty() {
        return Ok(Suggestions::Tracks(Vec::new()));
    }
    let Some(scale) = library_scale(db).await? else {
        return Ok(Suggestions::Tracks(Vec::new()));
    };
    let mut wanted = FIRST_SEARCH;
    loop {
        let (exclude, nearest, more) = with_index(db, |index| {
            let seeds = seeds(&rows, |id| index.vector(id).is_some());
            let exclude = Exclusions::new(&rows, &seeds);
            let mut more = false;
            let nearest: Vec<Vec<(String, f32)>> = seeds
                .iter()
                .filter_map(|seed| index.vector(&seed.owner))
                .map(|vector| {
                    let mut matches = index.nearest(vector, wanted, |id| !exclude.has(id));
                    let found = matches.len();
                    matches.retain(|(_, score)| scale.percentile(*score) >= MIN_LIKENESS);
                    more |= found == wanted && matches.len() == found;
                    matches
                })
                .collect();
            (exclude, nearest, more)
        })
        .await?;
        let ids: Vec<String> = nearest
            .iter()
            .flatten()
            .map(|(id, _)| id.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let user = user_id.to_owned();
        let mut candidates: HashMap<String, SoundCandidate> =
            blocking(db, move |conn| sound_candidates(conn, &user, &ids))
                .await?
                .into_iter()
                .map(|c| (c.track.id.to_string(), c))
                .collect();
        let picked = take_turns(&nearest, &candidates, exclude, limit);
        // One artist or album can fill the first matches: look further once.
        if picked.len() >= limit || !more || wanted == WIDE_SEARCH {
            return Ok(Suggestions::Tracks(
                picked
                    .into_iter()
                    .filter_map(|(id, score)| Some((candidates.remove(&id)?, score)))
                    .collect(),
            ));
        }
        wanted = WIDE_SEARCH;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound_profiles::test_candidate;

    fn row(id: &str, added_at: &str, position: i64) -> PlaylistSoundRow {
        PlaylistSoundRow {
            id: id.into(),
            owner: id.into(),
            title: Some(format!("Song {id}")),
            artist: Some(format!("Artist {id}")),
            artist_id: None,
            album_id: Some(format!("album {id}")),
            // Lengths far apart, so no two are taken for one song.
            duration: Some(1000.0 + 10.0 * position as f64),
            bpm: None,
            bpm_detected: None,
            added_at: added_at.into(),
            position,
        }
    }

    /// (id, artist, album, title) → rows and one seed's matches in that order.
    type Library = (Vec<(String, f32)>, HashMap<String, SoundCandidate>);

    fn library(tracks: &[(&str, &str, &str, &str)]) -> Library {
        let mut rows = HashMap::new();
        let mut matches = Vec::new();
        for (i, (id, artist, album, title)) in tracks.iter().enumerate() {
            let mut c = test_candidate(id, artist, album, title, "lib");
            c.track.duration = Some(100.0 + 10.0 * i as f64);
            rows.insert((*id).to_string(), c);
            matches.push(((*id).to_string(), 0.99 - 0.01 * i as f32));
        }
        (matches, rows)
    }

    fn ids(picked: &[(String, f32)]) -> Vec<&str> {
        picked.iter().map(|(id, _)| id.as_str()).collect()
    }

    #[test]
    fn seeds_are_the_last_added_then_the_last_in_the_list() {
        let mut rows: Vec<PlaylistSoundRow> = (0..8)
            .map(|i| row(&format!("t{i}"), "2026-12-01 10:00:00", i))
            .collect();
        rows.push(row("late", "2026-12-02 10:00:00", 2));
        let found = seeds(&rows, |id| id != "t6");
        let found: Vec<&str> = found.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(found, ["late", "t7", "t5", "t4", "t3"]);
    }

    #[test]
    fn seeds_need_a_profile_and_look_back_only_so_far() {
        let rows: Vec<PlaylistSoundRow> = (0..40)
            .map(|i| row(&format!("t{i}"), "2026-12-01 10:00:00", i))
            .collect();
        assert!(seeds(&rows, |_| false).is_empty());
        // Only the oldest ten have a profile: too long ago.
        assert!(seeds(&rows, |id| id.len() == 2).is_empty());
        assert!(seeds(&[], |_| true).is_empty());
    }

    #[test]
    fn versions_of_one_song_are_one_seed() {
        let mut rows: Vec<PlaylistSoundRow> = (0..4)
            .map(|i| row(&format!("t{i}"), "2026-12-01 10:00:00", i))
            .collect();
        for (r, title) in rows[1..].iter_mut().zip([
            "Salva Mea (Tuff Mix)",
            "Salva Mea (Radio Edit)",
            "Salva Mea",
        ]) {
            r.title = Some(title.into());
            r.artist = Some("Faithless".into());
        }
        let found = seeds(&rows, |_| true);
        let found: Vec<&str> = found.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(found, ["t3", "t0"]);
    }

    #[test]
    fn a_seed_without_matches_passes_its_turn() {
        let (all, rows) = library(&[("a1", "A1", "x1", "One"), ("a2", "A2", "x2", "Two")]);
        let picked = take_turns(&[Vec::new(), all], &rows, Exclusions::default(), 6);
        assert_eq!(ids(&picked), ["a1", "a2"]);
    }

    #[test]
    fn seeds_take_turns_newest_first() {
        let (all, rows) = library(&[
            ("a1", "A1", "x1", "One"),
            ("a2", "A2", "x2", "Two"),
            ("b1", "B1", "x3", "Three"),
            ("b2", "B2", "x4", "Four"),
        ]);
        let nearest = [all[..2].to_vec(), all[2..].to_vec()];
        let picked = take_turns(&nearest, &rows, Exclusions::default(), 10);
        assert_eq!(ids(&picked), ["a1", "b1", "a2", "b2"]);
        assert_eq!(
            take_turns(&nearest, &rows, Exclusions::default(), 3).len(),
            3
        );
    }

    #[test]
    fn leaves_out_members_copies_other_versions_seed_albums_and_low_ratings() {
        let mut member = row("m", "2026-12-01 10:00:00", 0);
        member.owner = "m-preferred".into();
        let playlist = [member];
        let seed: Vec<&PlaylistSoundRow> = playlist.iter().collect();
        let (nearest, mut rows) = library(&[
            ("m", "Artist m", "z", "Song m"),
            ("m-preferred", "Artist m", "z", "Song m"),
            ("remaster", "Artist m", "z", "Song m (Remastered)"),
            ("same-album", "Other", "album m", "Else"),
            ("disliked", "Meh", "y", "Bad"),
            ("liked", "Good", "y", "Fine"),
        ]);
        rows.get_mut("disliked").unwrap().track.rating = Some(1.5);
        rows.get_mut("liked").unwrap().track.rating = Some(4.0);
        let picked = take_turns(&[nearest], &rows, Exclusions::new(&playlist, &seed), 10);
        assert_eq!(ids(&picked), ["liked"]);
    }

    #[test]
    fn one_track_per_artist_in_a_group_and_two_in_all() {
        let (nearest, rows) = library(&[
            ("a1", "A", "x", "One"),
            ("a2", "A", "x", "Two"),
            ("a3", "A", "x", "Three"),
            ("b", "B", "x", "Four"),
            ("c", "C", "x", "Five"),
            ("d", "D", "x", "Six"),
            ("e", "E", "x", "Seven"),
            ("f", "F", "x", "Eight"),
            ("g", "G", "x", "Nine"),
        ]);
        let picked = take_turns(&[nearest], &rows, Exclusions::default(), 20);
        assert_eq!(ids(&picked), ["a1", "b", "c", "d", "e", "f", "a2", "g"]);
    }

    #[test]
    fn a_small_library_fills_a_group_with_a_second_track_by_an_artist() {
        let (nearest, rows) = library(&[
            ("a1", "A", "x", "One"),
            ("a2", "A", "x", "Two"),
            ("a3", "A", "x", "Three"),
            ("b1", "B", "x", "Four"),
        ]);
        let picked = take_turns(&[nearest], &rows, Exclusions::default(), 6);
        assert_eq!(ids(&picked), ["a1", "b1", "a2"]);
        assert!(take_turns(&[], &rows, Exclusions::default(), 6).is_empty());
    }
}
