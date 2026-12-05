//! The album editions report (D0, D1a): which albums the scanner would split (D4), merge (D1b) and group as
//! versions, and which tracks have duplicate copies (decision E13). Built from what the last scan stored;
//! changes nothing.

use super::copies::{copy_runs, folder_of, load_slots};
use super::{
    edition_group, edition_key, ensure_track_edition_tags_schema, match_key, pick_survivor,
    strip_edition_words,
};
use crate::music::EntityId;
use rusqlite::Connection;
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

/// One edition an album would split into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditionPreview {
    pub key: String,
    pub label: String,
    pub track_count: i64,
    pub year: Option<i64>,
}

/// An album whose tracks name more than one edition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SplitPreview {
    pub album_id: EntityId,
    pub title: String,
    pub album_artist: String,
    /// Edited albums are not split (decision E5).
    pub locked: bool,
    pub editions: Vec<EditionPreview>,
    /// Tracks with no edition tag on this album.
    pub untagged_tracks: i64,
}

/// One album in an edition group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupAlbum {
    pub id: EntityId,
    pub title: String,
    pub label: Option<String>,
    pub year: Option<i64>,
    pub track_count: i64,
}

/// Albums that would be grouped as versions of one album (after the merge).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupPreview {
    pub key: String,
    pub albums: Vec<GroupAlbum>,
}

/// One album row sharing a match key with others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeAlbum {
    pub id: EntityId,
    pub title: String,
    pub album_artist: String,
    pub track_count: i64,
    /// Edited albums never merge (decision E14).
    pub locked: bool,
    /// The row the others would merge into (decision E10).
    pub survivor: bool,
}

/// Album rows that are one album spelled differently (decision E9). Survivor first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergePreview {
    pub key: String,
    pub albums: Vec<MergeAlbum>,
}

/// One file of a track that has copies.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyFile {
    pub track_id: EntityId,
    pub format: String,
    pub folder: String,
    pub duration: f64,
    /// The copy the album page will show and play (decision E13).
    pub preferred: bool,
}

/// A track of an album (as it will be after the merge) held in more than one file. Preferred copy first.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopySet {
    pub album_id: EntityId,
    pub album_title: String,
    pub album_artist: String,
    pub disc_number: i64,
    pub track_number: i64,
    pub title: String,
    pub copies: Vec<CopyFile>,
}

/// What the edition scanner would do to the library as scanned now.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditionsPreview {
    pub tracks_total: i64,
    /// Tracks the last scan read a release id from.
    pub tracks_with_release_id: i64,
    pub tracks_with_version: i64,
    pub splits: Vec<SplitPreview>,
    pub merges: Vec<MergePreview>,
    pub groups: Vec<GroupPreview>,
    pub copies: Vec<CopySet>,
}

fn edition_label(version: Option<&str>, year: Option<i64>, key: &str) -> String {
    if let Some(v) = version.map(str::trim).filter(|v| !v.is_empty()) {
        return v.to_owned();
    }
    match year {
        Some(y) => y.to_string(),
        None => key.trim_start_matches("mb:").chars().take(8).collect(),
    }
}

/// Builds the report from what the last scan stored. Tracks scanned before D0 have no edition tags until the
/// next scan, so the counts say how much of the library the report covers.
pub fn preview(conn: &Connection) -> rusqlite::Result<EditionsPreview> {
    ensure_track_edition_tags_schema(conn)?;
    let (tracks_total, tracks_with_release_id, tracks_with_version): (i64, i64, i64) = conn
        .query_row(
            "SELECT COUNT(*),
                    COUNT(NULLIF(TRIM(COALESCE(musicbrainz_release_id, '')), '')),
                    COUNT(NULLIF(TRIM(COALESCE(album_version, '')), ''))
             FROM tracks",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
    let albums = load_albums(conn)?;
    let units = Units::build(&albums);
    Ok(EditionsPreview {
        tracks_total,
        tracks_with_release_id,
        tracks_with_version,
        splits: splits(conn)?,
        merges: units.merges.clone(),
        groups: groups(&albums, &units),
        copies: copies(conn, &albums, &units)?,
    })
}

// -- Splits (D4) -------------------------------------------------------------------------------------

fn splits(conn: &Connection) -> rusqlite::Result<Vec<SplitPreview>> {
    // Per album and edition key: tracks, a version text, the earliest year.
    struct Bucket {
        version: Option<String>,
        year: Option<i64>,
        count: i64,
    }
    // One album: id, title, album artist, locked, tracks per edition key.
    type AlbumBuckets = (EntityId, String, String, bool, BTreeMap<String, Bucket>);
    let mut albums: BTreeMap<String, AlbumBuckets> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT t.album_id, al.title, COALESCE(al.album_artist, ''), COALESCE(al.metadata_locked, 0),
                t.musicbrainz_release_id, t.album_version, t.year
         FROM tracks t JOIN albums al ON al.id = t.album_id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, EntityId>(0)?,
            row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)? != 0,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<i64>>(6)?,
        ))
    })?;
    for row in rows {
        let (album_id, title, album_artist, locked, release, version, year) = row?;
        let key = edition_key(release.as_deref(), version.as_deref());
        let entry = albums.entry(album_id.to_string()).or_insert_with(|| {
            (
                album_id.clone(),
                title,
                album_artist,
                locked,
                BTreeMap::new(),
            )
        });
        let bucket = entry.4.entry(key).or_insert(Bucket {
            version: None,
            year: None,
            count: 0,
        });
        bucket.count += 1;
        if bucket.version.is_none() {
            bucket.version = version.filter(|v| !v.trim().is_empty());
        }
        bucket.year = match (bucket.year, year) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }

    let mut splits = Vec::new();
    for (_, (album_id, title, album_artist, locked, buckets)) in albums {
        let keyed: Vec<(&String, &Bucket)> =
            buckets.iter().filter(|(k, _)| !k.is_empty()).collect();
        if keyed.len() < 2 {
            continue;
        }
        let mut editions: Vec<EditionPreview> = keyed
            .iter()
            .map(|(key, b)| EditionPreview {
                key: (*key).clone(),
                label: edition_label(b.version.as_deref(), b.year, key),
                track_count: b.count,
                year: b.year,
            })
            .collect();
        editions.sort_by(|a, b| a.year.cmp(&b.year).then(a.label.cmp(&b.label)));
        splits.push(SplitPreview {
            album_id,
            title,
            album_artist,
            locked,
            editions,
            untagged_tracks: buckets.get("").map_or(0, |b| b.count),
        });
    }
    Ok(splits)
}

// -- Merges (D1) -------------------------------------------------------------------------------------

/// An album row that has tracks.
struct AlbumRow {
    id: EntityId,
    title: String,
    album_artist: String,
    locked: bool,
    release_group: Option<String>,
    year: Option<i64>,
    track_count: i64,
    /// The edition a split row holds (D4), `''` otherwise.
    edition: String,
}

fn load_albums(conn: &Connection) -> rusqlite::Result<Vec<AlbumRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT al.id, al.title, COALESCE(al.album_artist, ''), COALESCE(al.metadata_locked, 0),
                    al.musicbrainz_release_group_id, MIN(t.year), COUNT(t.id), {edition}
             FROM albums al JOIN tracks t ON t.album_id = al.id
             GROUP BY al.id",
        edition = if crate::column_exists(conn, "albums", "edition_key")? {
            "al.edition_key"
        } else {
            "''"
        }
    ))?;
    let rows = stmt.query_map([], |row| {
        Ok(AlbumRow {
            id: row.get(0)?,
            title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            album_artist: row.get(2)?,
            locked: row.get::<_, i64>(3)? != 0,
            release_group: row.get(4)?,
            year: row.get(5)?,
            track_count: row.get(6)?,
            edition: row.get(7)?,
        })
    })?;
    rows.collect()
}

/// Album rows as they will be after the merge: each row's unit, each unit's rows and the row it shows.
struct Units {
    /// Album id → unit key.
    unit_of: HashMap<String, String>,
    /// Unit key → indexes into the album list.
    members: BTreeMap<String, Vec<usize>>,
    /// Unit key → the row the unit keeps (the survivor, or the row itself).
    shown: HashMap<String, usize>,
    merges: Vec<MergePreview>,
}

impl Units {
    fn build(albums: &[AlbumRow]) -> Units {
        let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, album) in albums.iter().enumerate() {
            // Split editions (D4) never merge with each other.
            let key = match_key(&album.album_artist, &album.title);
            let key = if album.edition.is_empty() {
                key
            } else {
                format!("{key}#{}", album.edition)
            };
            by_key.entry(key).or_default().push(i);
        }
        let mut units = Units {
            unit_of: HashMap::new(),
            members: BTreeMap::new(),
            shown: HashMap::new(),
            merges: Vec::new(),
        };
        for (key, rows) in by_key {
            let unlocked: Vec<usize> = rows
                .iter()
                .copied()
                .filter(|&i| !albums[i].locked)
                .collect();
            let survivor = pick_survivor(
                &unlocked,
                |&i| albums[i].track_count,
                |&i| albums[i].id.to_string(),
            )
            .map(|at| unlocked[at]);
            for &i in &rows {
                let unit = match survivor {
                    Some(_) if !albums[i].locked => key.clone(),
                    _ => format!("id:{}", albums[i].id),
                };
                units.unit_of.insert(albums[i].id.to_string(), unit.clone());
                units.members.entry(unit.clone()).or_default().push(i);
                units
                    .shown
                    .insert(unit, survivor.filter(|_| !albums[i].locked).unwrap_or(i));
            }
            if rows.len() < 2 {
                continue;
            }
            let mut listed: Vec<MergeAlbum> = rows
                .iter()
                .map(|&i| MergeAlbum {
                    id: albums[i].id.clone(),
                    title: albums[i].title.clone(),
                    album_artist: albums[i].album_artist.clone(),
                    track_count: albums[i].track_count,
                    locked: albums[i].locked,
                    survivor: survivor == Some(i),
                })
                .collect();
            listed.sort_by_key(|a| (Reverse(a.survivor), Reverse(a.track_count)));
            units.merges.push(MergePreview {
                key,
                albums: listed,
            });
        }
        units
            .merges
            .sort_by_key(|m| m.albums[0].title.to_lowercase());
        units
    }
}

// -- Groups (D2) -------------------------------------------------------------------------------------

/// Groups: albums (after the merge) that share a release group, or an artist and a title without edition words.
fn groups(albums: &[AlbumRow], units: &Units) -> Vec<GroupPreview> {
    let mut groups: HashMap<String, Vec<GroupAlbum>> = HashMap::new();
    for (unit, rows) in &units.members {
        let shown = &albums[units.shown[unit]];
        let release_group = shown
            .release_group
            .clone()
            .or_else(|| rows.iter().find_map(|&i| albums[i].release_group.clone()));
        let key = edition_group(release_group.as_deref(), &shown.album_artist, &shown.title);
        let (_, label) = strip_edition_words(&shown.title);
        groups.entry(key).or_default().push(GroupAlbum {
            id: shown.id.clone(),
            title: shown.title.clone(),
            label,
            year: rows.iter().filter_map(|&i| albums[i].year).min(),
            track_count: rows.iter().map(|&i| albums[i].track_count).sum(),
        });
    }
    let mut groups: Vec<GroupPreview> = groups
        .into_iter()
        .filter(|(_, albums)| albums.len() > 1)
        .map(|(key, mut albums)| {
            albums.sort_by(|a, b| {
                a.year
                    .cmp(&b.year)
                    .then(a.title.cmp(&b.title))
                    .then(a.id.to_string().cmp(&b.id.to_string()))
            });
            GroupPreview { key, albums }
        })
        .collect();
    groups.sort_by_key(|g| (g.albums[0].title.to_lowercase(), g.key.clone()));
    groups
}

// -- Copies (D1, decision E13) -----------------------------------------------------------------------

fn copies(conn: &Connection, albums: &[AlbumRow], units: &Units) -> rusqlite::Result<Vec<CopySet>> {
    let slots = load_slots(conn, |album_id| {
        units.unit_of.get(&album_id.to_string()).cloned()
    })?;

    let mut sets = Vec::new();
    for ((unit, disc, number, _), (title, files)) in slots {
        let album = &albums[units.shown[&unit]];
        for run in copy_runs(files) {
            sets.push(CopySet {
                album_id: album.id.clone(),
                album_title: album.title.clone(),
                album_artist: album.album_artist.clone(),
                disc_number: disc,
                track_number: number,
                title: title.clone(),
                copies: run
                    .into_iter()
                    .enumerate()
                    .map(|(n, file)| CopyFile {
                        folder: folder_of(&file.file_path),
                        track_id: file.id,
                        format: file.format,
                        duration: file.duration,
                        preferred: n == 0,
                    })
                    .collect(),
            });
        }
    }
    sets.sort_by(|a, b| {
        a.album_title
            .to_lowercase()
            .cmp(&b.album_title.to_lowercase())
            .then(a.album_id.to_string().cmp(&b.album_id.to_string()))
            .then(a.disc_number.cmp(&b.disc_number))
            .then(a.track_number.cmp(&b.track_number))
    });
    Ok(sets)
}
