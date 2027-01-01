//! Listening recap: what one user played in a year or a month (wip/year-recap-guest-jukebox-plan.md, part A).
//!
//! A `play_history` row is written when a song starts, so the time to the user's next play tells how long it was
//! heard: a play counts once half the song or four minutes went by, and listening time stops at the next play.
//! [`load_recap_data`] only reads rows; [`build_recap`] does the work and needs no connection, so callers can let go
//! of the database first.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::editions::title_key;
use crate::music::EntityId;
use crate::smart_playlists::ORIGINAL_YEAR;

const DAY: i64 = 86_400;
/// A play counts after this long, or after half the song if that is sooner (the scrobbling rule).
const COUNTED_AFTER_SECS: f64 = 240.0;
/// Threshold for a song of unknown length.
const COUNTED_AFTER_UNKNOWN_SECS: f64 = 30.0;
/// Fewer counted plays than this make no recap.
pub const MIN_RECAP_PLAYS: u32 = 20;
/// "New artists" needs this much history before the period; with less, everybody looks new.
const NEW_ARTISTS_HISTORY_DAYS: i64 = 90;
/// Entries kept per list.
const TOP_ENTRIES: usize = 10;
/// Songs kept: enough for a playlist.
const TOP_TRACKS: usize = 50;
/// Most clock changes a client may send (two a year).
const MAX_CLOCK_CHANGES: usize = 8;

/// The listener's clock: a UTC offset, and the moments it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalClock {
    first: i64,
    changes: Vec<(i64, i64)>,
}

impl LocalClock {
    /// `first_minutes` east of UTC, then `(unix seconds, minutes east)` for each later change. Offsets are clamped to
    /// the real range; `None` when the changes are out of order or too many.
    pub fn new(first_minutes: i64, changes: &[(i64, i64)]) -> Option<Self> {
        let in_order = changes.windows(2).all(|w| w[0].0 < w[1].0);
        (in_order && changes.len() <= MAX_CLOCK_CHANGES).then(|| Self {
            first: first_minutes.clamp(-840, 840) * 60,
            changes: changes
                .iter()
                .map(|(at, m)| (*at, (*m).clamp(-840, 840) * 60))
                .collect(),
        })
    }

    fn offset_at(&self, utc: i64) -> i64 {
        self.changes
            .iter()
            .rev()
            .find(|(at, _)| *at <= utc)
            .map_or(self.first, |(_, offset)| *offset)
    }

    /// Seconds since 1970-01-01 00:00 on the listener's own clock.
    fn local(&self, utc: i64) -> i64 {
        utc + self.offset_at(utc)
    }

    /// The moment the listener's clock shows `local`.
    fn utc(&self, local: i64) -> i64 {
        let guess = local - self.offset_at(local - self.first);
        local - self.offset_at(guess)
    }
}

/// A year, or one month of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RecapPeriod {
    year: i64,
    month: Option<u32>,
}

impl RecapPeriod {
    /// `None` outside 1970–9998 or for a month that doesn't exist.
    pub fn new(year: i64, month: Option<u32>) -> Option<Self> {
        let valid = (1970..=9998).contains(&year) && month.is_none_or(|m| (1..=12).contains(&m));
        valid.then_some(Self { year, month })
    }

    /// First day and the day after the last, as days since 1970.
    fn days(self) -> (i64, i64) {
        match self.month {
            None => (day_number(self.year, 1, 1), day_number(self.year + 1, 1, 1)),
            Some(12) => (
                day_number(self.year, 12, 1),
                day_number(self.year + 1, 1, 1),
            ),
            Some(m) => (day_number(self.year, m, 1), day_number(self.year, m + 1, 1)),
        }
    }
}

/// Days since 1970-01-01 (Howard Hinnant's days_from_civil).
fn day_number(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((i64::from(month) + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// `(year, month, day)` of a day number (civil_from_days).
fn civil(day: i64) -> (i64, u32, u32) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

fn ymd(day: i64) -> String {
    let (y, m, d) = civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

#[derive(Debug)]
struct TrackInfo {
    title: String,
    artist: Option<(EntityId, String)>,
    /// The artist as credited on the track.
    credit: Option<String>,
    album: Option<(EntityId, String)>,
    album_artist: Option<String>,
    genre: Option<String>,
    year: Option<i64>,
    secs: f64,
}

/// Rows read for one recap.
#[derive(Debug)]
pub struct RecapData {
    /// Plays of the period in order: when, and which track.
    plays: Vec<(i64, EntityId)>,
    /// The user's first play after the period; it ends the last play in it.
    next_play: Option<i64>,
    first_play_ever: Option<i64>,
    tracks: HashMap<EntityId, TrackInfo>,
    /// Artists already played before the period. `None` without enough history to tell.
    known_artists: Option<HashSet<EntityId>>,
}

/// Reads what [`build_recap`] needs.
pub fn load_recap_data(
    conn: &Connection,
    user_id: &str,
    period: RecapPeriod,
    clock: &LocalClock,
) -> rusqlite::Result<RecapData> {
    let (first_day, end_day) = period.days();
    let (from, to) = (clock.utc(first_day * DAY), clock.utc(end_day * DAY));
    const UNIX: &str = "CAST(strftime('%s', played_at) AS INTEGER)";

    let plays = conn
        .prepare(&format!(
            "SELECT {UNIX}, track_id FROM play_history
             WHERE user_id = ?1 AND played_at >= datetime(?2, 'unixepoch')
               AND played_at < datetime(?3, 'unixepoch')
             ORDER BY played_at, id"
        ))?
        .query_map(params![user_id, from, to], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let edge = |sql: String, at: i64| {
        conn.query_row(&sql, params![user_id, at], |r| r.get::<_, i64>(0))
            .optional()
    };
    let next_play = edge(
        format!(
            "SELECT {UNIX} FROM play_history
             WHERE user_id = ?1 AND played_at >= datetime(?2, 'unixepoch')
             ORDER BY played_at LIMIT 1"
        ),
        to,
    )?;
    let first_play_ever = edge(
        format!(
            "SELECT {UNIX} FROM play_history
             WHERE user_id = ?1 AND played_at < datetime(?2, 'unixepoch')
             ORDER BY played_at LIMIT 1"
        ),
        to,
    )?;

    let tracks = conn
        .prepare(&format!(
            "SELECT t.id, t.title, ar.id, ar.name, NULLIF(t.artist_credit, ''), al.id, al.title,
                    COALESCE(NULLIF(al.album_artist, ''), ar.name),
                    COALESCE(NULLIF(t.genre, ''), al.genre), {ORIGINAL_YEAR}, t.duration
             FROM tracks t
             LEFT JOIN artists ar ON ar.id = t.artist_id
             LEFT JOIN albums al ON al.id = t.album_id
             WHERE t.id IN (SELECT track_id FROM play_history
                            WHERE user_id = ?1 AND played_at >= datetime(?2, 'unixepoch')
                              AND played_at < datetime(?3, 'unixepoch'))"
        ))?
        .query_map(params![user_id, from, to], |r| {
            let named = |id: usize, name: usize| -> rusqlite::Result<Option<(EntityId, String)>> {
                Ok(r.get::<_, Option<EntityId>>(id)?
                    .zip(r.get::<_, Option<String>>(name)?))
            };
            Ok((
                r.get(0)?,
                TrackInfo {
                    title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    artist: named(2, 3)?,
                    credit: r.get(4)?,
                    album: named(5, 6)?,
                    album_artist: r.get(7)?,
                    genre: r.get(8)?,
                    year: r.get(9)?,
                    secs: r
                        .get::<_, Option<f64>>(10)?
                        .filter(|s| s.is_finite() && *s > 0.0)
                        .unwrap_or(0.0),
                },
            ))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;

    let enough_history =
        first_play_ever.is_some_and(|at| at <= from - NEW_ARTISTS_HISTORY_DAYS * DAY);
    let known_artists = if enough_history {
        let known = conn
            .prepare(
                "SELECT DISTINCT t.artist_id FROM tracks t
                 WHERE t.artist_id IS NOT NULL
                   AND t.id IN (SELECT track_id FROM play_history
                                WHERE user_id = ?1 AND played_at < datetime(?2, 'unixepoch'))",
            )?
            .query_map(params![user_id, from], |r| r.get(0))?
            .collect::<rusqlite::Result<HashSet<_>>>()?;
        Some(known)
    } else {
        None
    };

    Ok(RecapData {
        plays,
        next_play,
        first_play_ever,
        tracks,
        known_artists,
    })
}

/// One line of a top list.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecapEntry {
    /// Library id; `None` for genres and for music that is no longer in the library.
    pub id: Option<EntityId>,
    /// Artist, album, song or genre.
    pub name: String,
    /// Artist of an album or song.
    pub artist: Option<String>,
    /// Album whose cover stands for a song.
    pub album_id: Option<EntityId>,
    /// Counted plays.
    pub plays: u32,
    /// Listening time in seconds.
    pub seconds: i64,
}

/// Counted plays and listening time of one bar in a chart.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecapBar {
    /// Month 1–12, hour 0–23 or the first year of a decade.
    pub key: i64,
    /// Counted plays.
    pub plays: u32,
    /// Listening time in seconds.
    pub seconds: i64,
}

/// Artists heard for the first time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NewArtists {
    /// How many.
    pub count: usize,
    /// The ones played most.
    pub top: Vec<RecapEntry>,
}

/// A user's year or month.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Recap {
    /// Year.
    pub year: i64,
    /// Month, for a monthly recap.
    pub month: Option<u32>,
    /// At least [`MIN_RECAP_PLAYS`] counted plays.
    pub enough: bool,
    /// Local day the history starts, when that is inside the period (`YYYY-MM-DD`).
    pub history_from: Option<String>,
    /// Counted plays.
    pub plays: u32,
    /// Plays cut short before they counted.
    pub skipped: u32,
    /// Listening time in seconds, an estimate.
    pub seconds: i64,
    /// Days with music.
    pub active_days: usize,
    /// Most days with music in a row, inside the period.
    pub longest_streak: usize,
    /// Artists first heard in the period; `None` when there isn't enough earlier history to tell.
    pub new_artists: Option<NewArtists>,
    /// Most played artists.
    pub artists: Vec<RecapEntry>,
    /// Most played albums.
    pub albums: Vec<RecapEntry>,
    /// Most played songs; versions and files of one song are one entry, shown as the one played most.
    pub tracks: Vec<RecapEntry>,
    /// Most played genres.
    pub genres: Vec<RecapEntry>,
    /// Twelve months; empty for a monthly recap.
    pub by_month: Vec<RecapBar>,
    /// Twenty-four hours of the day.
    pub by_hour: Vec<RecapBar>,
    /// Decades the music is from, without gaps.
    pub by_decade: Vec<RecapBar>,
}

/// Sums plays per key, keeping what to show for it.
struct Tally<K>(HashMap<K, RecapEntry>);

impl<K: std::hash::Hash + Eq> Tally<K> {
    fn new() -> Self {
        Self(HashMap::new())
    }

    fn add(&mut self, key: K, plays: u32, seconds: f64, entry: impl FnOnce() -> RecapEntry) {
        let e = self.0.entry(key).or_insert_with(entry);
        e.plays += plays;
        // Whole seconds per play keep the sums exact; an estimate needs no more.
        e.seconds += seconds.round() as i64;
    }

    fn top(self, limit: usize) -> Vec<RecapEntry> {
        top(self.0.into_values().collect(), limit)
    }
}

/// Most counted plays first, then listening time, then name.
fn top(mut all: Vec<RecapEntry>, limit: usize) -> Vec<RecapEntry> {
    all.retain(|e| e.plays > 0);
    all.sort_by(|a, b| {
        (b.plays, b.seconds)
            .cmp(&(a.plays, a.seconds))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.artist.cmp(&b.artist))
    });
    all.truncate(limit);
    all
}

/// Adds up the files and versions of one song (the title rule Sounds Like This uses, per artist).
fn by_song(files: Vec<RecapEntry>, tracks: &HashMap<EntityId, TrackInfo>) -> Vec<RecapEntry> {
    let mut songs: Vec<RecapEntry> = Vec::new();
    let mut place = HashMap::new();
    // Most played first, so that file stands for the song.
    for file in top(files, usize::MAX) {
        let info = file.id.as_ref().and_then(|id| tracks.get(id));
        let artist = info.and_then(|t| t.artist.as_ref()).map(|a| &a.0);
        let title = title_key(&file.name);
        if title.is_empty() {
            songs.push(file);
            continue;
        }
        match place.entry((artist, title)) {
            std::collections::hash_map::Entry::Occupied(at) => {
                let song: &mut RecapEntry = &mut songs[*at.get()];
                song.plays += file.plays;
                song.seconds += file.seconds;
            }
            std::collections::hash_map::Entry::Vacant(at) => {
                at.insert(songs.len());
                songs.push(file);
            }
        }
    }
    songs
}

fn entry(
    id: Option<EntityId>,
    name: &str,
    artist: Option<&str>,
    album_id: Option<EntityId>,
) -> RecapEntry {
    RecapEntry {
        id,
        name: name.to_owned(),
        artist: artist.map(str::to_owned),
        album_id,
        plays: 0,
        seconds: 0,
    }
}

/// "Synth-Pop", "synthpop" and "Synth Pop" are one genre, shown as first met.
fn genre_key(genre: &str) -> String {
    let letters = genre.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

fn bars(keys: impl Iterator<Item = i64>) -> Vec<RecapBar> {
    keys.map(|key| RecapBar {
        key,
        ..RecapBar::default()
    })
    .collect()
}

/// How a play went: whether it counts, and the seconds heard.
fn heard(length: f64, until_next: Option<i64>) -> (bool, f64) {
    let Some(gap) = until_next.map(|g| g.max(0) as f64) else {
        return (true, length);
    };
    let threshold = if length > 0.0 {
        (length / 2.0).min(COUNTED_AFTER_SECS)
    } else {
        COUNTED_AFTER_UNKNOWN_SECS
    };
    // Times are stored in whole seconds.
    (gap + 1.0 >= threshold, length.min(gap))
}

/// Works out the recap.
pub fn build_recap(data: &RecapData, period: RecapPeriod, clock: &LocalClock) -> Recap {
    let (first_day, _) = period.days();
    let mut days = BTreeSet::new();
    let (mut plays, mut skipped, mut seconds) = (0, 0, 0);
    let (mut artists, mut albums, mut tracks) = (Tally::new(), Tally::new(), Tally::new());
    let (mut genres, mut new_artists) = (Tally::new(), Tally::new());
    let mut by_month = match period.month {
        None => bars(1..=12),
        Some(_) => Vec::new(),
    };
    let mut by_hour = bars(0..24);
    let mut decades: HashMap<i64, RecapBar> = HashMap::new();

    for (i, (at, track_id)) in data.plays.iter().enumerate() {
        let Some(track) = data.tracks.get(track_id) else {
            continue;
        };
        let next = data.plays.get(i + 1).map(|p| p.0).or(data.next_play);
        let (counted, secs) = heard(track.secs, next.map(|n| n - at));
        let n = u32::from(counted);
        plays += n;
        skipped += 1 - n;
        let whole = secs.round() as i64;
        seconds += whole;

        let local = clock.local(*at);
        let day = local.div_euclid(DAY);
        days.insert(day);
        let bar = |b: &mut RecapBar| {
            b.plays += n;
            b.seconds += whole;
        };
        if let Some(b) = by_month.get_mut(civil(day).1 as usize - 1) {
            bar(b);
        }
        bar(&mut by_hour[(local.rem_euclid(DAY) / 3600) as usize]);
        if let Some(year) = track.year.filter(|y| (1000..=9999).contains(y)) {
            let key = year - year % 10;
            bar(decades.entry(key).or_insert(RecapBar {
                key,
                ..RecapBar::default()
            }));
        }

        let album_id = || track.album.as_ref().map(|a| a.0.clone());
        let artist_name = track.artist.as_ref().map(|a| a.1.as_str());
        if let Some((id, name)) = &track.artist {
            artists.add(id, n, secs, || entry(Some(id.clone()), name, None, None));
            let is_new = data.known_artists.as_ref().is_some_and(|k| !k.contains(id));
            if is_new {
                new_artists.add(id, n, secs, || entry(Some(id.clone()), name, None, None));
            }
        }
        if let Some((id, title)) = &track.album {
            albums.add(id, n, secs, || {
                let artist = track.album_artist.as_deref();
                entry(Some(id.clone()), title, artist, Some(id.clone()))
            });
        }
        tracks.add(track_id, n, secs, || {
            let credit = track.credit.as_deref().or(artist_name);
            entry(Some(track_id.clone()), &track.title, credit, album_id())
        });
        let mut seen = HashSet::new();
        for genre in track.genre.as_deref().unwrap_or("").split(',') {
            let genre = genre.trim();
            let key = genre_key(genre);
            if !key.is_empty() && seen.insert(key.clone()) {
                genres.add(key, n, secs, || entry(None, genre, None, None));
            }
        }
    }

    let (mut longest_streak, mut run, mut last) = (0, 0, None);
    for day in &days {
        run = if last == Some(day - 1) { run + 1 } else { 1 };
        longest_streak = longest_streak.max(run);
        last = Some(*day);
    }
    let by_decade = match (decades.keys().min(), decades.keys().max()) {
        (Some(from), Some(to)) => bars((*from..=*to).step_by(10))
            .into_iter()
            .map(|b| decades.get(&b.key).copied().unwrap_or(b))
            .collect(),
        _ => Vec::new(),
    };
    let history_day = data
        .first_play_ever
        .map(|at| clock.local(at).div_euclid(DAY));

    Recap {
        year: period.year,
        month: period.month,
        enough: plays >= MIN_RECAP_PLAYS,
        history_from: history_day.filter(|d| *d > first_day).map(ymd),
        plays,
        skipped,
        seconds,
        active_days: days.len(),
        longest_streak,
        new_artists: data.known_artists.is_some().then(|| {
            let all = new_artists.top(usize::MAX);
            NewArtists {
                count: all.len(),
                top: all.into_iter().take(TOP_ENTRIES).collect(),
            }
        }),
        artists: artists.top(TOP_ENTRIES),
        albums: albums.top(TOP_ENTRIES),
        tracks: top(
            by_song(tracks.0.into_values().collect(), &data.tracks),
            TOP_TRACKS,
        ),
        genres: genres.top(TOP_ENTRIES),
        by_month,
        by_hour,
        by_decade,
    }
}

// ── Periods and kept years ────────────────────────────────────────────────────

/// A year with music, and its months (1–12) in order.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RecapYear {
    /// Year.
    pub year: i64,
    /// Months with at least one play left in the history.
    pub months: Vec<u32>,
}

/// Years the user has plays in or a kept recap of, newest first.
pub fn recap_periods(
    conn: &Connection,
    user_id: &str,
    clock: &LocalClock,
) -> rusqlite::Result<Vec<RecapYear>> {
    let mut years = std::collections::BTreeMap::<i64, Vec<u32>>::new();
    let mut kept = conn.prepare("SELECT year FROM listening_recaps WHERE user_id = ?1")?;
    for year in kept.query_map([user_id], |r| r.get(0))? {
        years.entry(year?).or_default();
    }
    // One index step per month instead of a walk over the history.
    let mut next = conn.prepare(
        "SELECT CAST(strftime('%s', played_at) AS INTEGER) FROM play_history
         WHERE user_id = ?1 AND played_at >= datetime(?2, 'unixepoch') ORDER BY played_at LIMIT 1",
    )?;
    let mut from = 0;
    while let Some(at) = next
        .query_row(params![user_id, from], |r| r.get::<_, i64>(0))
        .optional()?
    {
        let (year, month, _) = civil(clock.local(at).div_euclid(DAY));
        let Some(period) = RecapPeriod::new(year, Some(month)) else {
            break;
        };
        years.entry(year).or_default().push(month);
        from = clock.utc(period.days().1 * DAY).max(at + 1);
    }
    Ok(years
        .into_iter()
        .rev()
        .map(|(year, months)| RecapYear { year, months })
        .collect())
}

/// Phone apps may deliver offline plays up to two weeks late, so a year is kept from this many days after its end.
const KEEP_AFTER_DAYS: i64 = 14;
/// The daily check waits longer: a visit knows the listener's own clock, the check only the server's.
const KEEP_UNVISITED_AFTER_DAYS: i64 = 31;

/// Migration `2027-01-01-listening-recaps`: finished years, so that removing music doesn't change them.
pub fn ensure_listening_recaps_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS listening_recaps (
           user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
           year        INTEGER NOT NULL,
           data_json   TEXT NOT NULL,
           created_at  TEXT NOT NULL DEFAULT (datetime('now')),
           PRIMARY KEY (user_id, year)
         ) WITHOUT ROWID;",
    )
}

/// Whether a period is a year that ended long enough before `now` (Unix seconds) to be kept.
fn finished(period: RecapPeriod, clock: &LocalClock, now: i64, after_days: i64) -> bool {
    period.month.is_none() && now >= clock.utc((period.days().1 + after_days) * DAY)
}

/// The kept recap of a year. Music that is gone keeps its name and loses its id.
pub fn kept_recap(
    conn: &Connection,
    user_id: &str,
    period: RecapPeriod,
) -> rusqlite::Result<Option<Recap>> {
    if period.month.is_some() {
        return Ok(None);
    }
    let json: Option<String> = conn
        .query_row(
            "SELECT data_json FROM listening_recaps WHERE user_id = ?1 AND year = ?2",
            params![user_id, period.year],
            |r| r.get(0),
        )
        .optional()?;
    let Some(mut recap) = json.and_then(|j| serde_json::from_str::<Recap>(&j).ok()) else {
        return Ok(None);
    };
    let mut artist = conn.prepare("SELECT 1 FROM artists WHERE id = ?1")?;
    let mut album = conn.prepare("SELECT 1 FROM albums WHERE id = ?1")?;
    let mut track = conn.prepare("SELECT 1 FROM tracks WHERE id = ?1")?;
    let new_artists = recap.new_artists.iter_mut().flat_map(|n| n.top.iter_mut());
    for e in recap.artists.iter_mut().chain(new_artists) {
        drop_missing(&mut artist, &mut e.id)?;
    }
    for e in &mut recap.albums {
        drop_missing(&mut album, &mut e.id)?;
        drop_missing(&mut album, &mut e.album_id)?;
    }
    for e in &mut recap.tracks {
        drop_missing(&mut track, &mut e.id)?;
        drop_missing(&mut album, &mut e.album_id)?;
    }
    Ok(Some(recap))
}

fn drop_missing(
    exists: &mut rusqlite::Statement<'_>,
    id: &mut Option<EntityId>,
) -> rusqlite::Result<()> {
    if let Some(known) = id.as_ref() {
        if !exists.exists([known])? {
            *id = None;
        }
    }
    Ok(())
}

/// Keeps a visited year that is over. The first one kept stays; returns whether this one was.
pub fn keep_recap(
    conn: &Connection,
    user_id: &str,
    period: RecapPeriod,
    clock: &LocalClock,
    recap: &Recap,
    now: i64,
) -> rusqlite::Result<bool> {
    if !recap.enough || !finished(period, clock, now, KEEP_AFTER_DAYS) {
        return Ok(false);
    }
    let json = serde_json::to_string(recap)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let added = conn.execute(
        "INSERT OR IGNORE INTO listening_recaps(user_id, year, data_json) VALUES (?1, ?2, ?3)",
        params![user_id, period.year, json],
    )?;
    Ok(added > 0)
}

/// A finished year nobody looked at yet.
#[derive(Debug)]
pub struct UnkeptYear {
    /// Whose.
    pub user_id: String,
    /// Which.
    pub period: RecapPeriod,
    /// The server's own clock in that year.
    pub clock: LocalClock,
}

/// Finished years with plays that no one visited in time, for the daily check.
pub fn unkept_years(conn: &Connection, now: i64) -> rusqlite::Result<Vec<UnkeptYear>> {
    let users = conn
        .prepare("SELECT id FROM users")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let mut out = Vec::new();
    for user_id in users {
        let kept = conn
            .prepare("SELECT year FROM listening_recaps WHERE user_id = ?1")?
            .query_map([&user_id], |r| r.get(0))?
            .collect::<rusqlite::Result<HashSet<i64>>>()?;
        let utc = LocalClock {
            first: 0,
            changes: Vec::new(),
        };
        for y in recap_periods(conn, &user_id, &utc)? {
            let Some(period) = RecapPeriod::new(y.year, None) else {
                continue;
            };
            if kept.contains(&y.year) || !finished(period, &utc, now, KEEP_UNVISITED_AFTER_DAYS) {
                continue;
            }
            out.push(UnkeptYear {
                user_id: user_id.clone(),
                clock: server_clock(conn, period)?,
                period,
            });
        }
    }
    Ok(out)
}

/// The server's own clock over a period, from SQLite's `localtime`.
fn server_clock(conn: &Connection, period: RecapPeriod) -> rusqlite::Result<LocalClock> {
    let mut stmt =
        conn.prepare("SELECT CAST(strftime('%s', ?1, 'unixepoch', 'localtime') AS INTEGER) - ?1")?;
    let mut minutes_at = |at: i64| -> rusqlite::Result<i64> {
        Ok(stmt.query_row([at], |r| r.get::<_, i64>(0))? / 60)
    };
    let (first_day, end_day) = period.days();
    let mut at = (first_day - 1) * DAY;
    let first = minutes_at(at)?;
    let (mut current, mut changes) = (first, Vec::new());
    while at < (end_day + 1) * DAY {
        let next = at + DAY;
        let offset = minutes_at(next)?;
        if offset != current {
            let (mut before, mut after) = (at, next);
            while after - before > 1 {
                let middle = (before + after) / 2;
                if minutes_at(middle)? == current {
                    before = middle;
                } else {
                    after = middle;
                }
            }
            changes.push((after, offset));
            current = offset;
        }
        at = next;
    }
    Ok(LocalClock::new(first, &changes).unwrap_or(LocalClock {
        first: first * 60,
        changes: Vec::new(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const UTC: LocalClock = LocalClock {
        first: 0,
        changes: Vec::new(),
    };

    /// Artists a1/a2, albums b1/b2; t1–t3 last 200 s, t4 has no length, album or artist.
    fn library() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE artists(id TEXT, name TEXT);
             CREATE TABLE albums(id TEXT, title TEXT, album_artist TEXT, genre TEXT, original_year INT);
             CREATE TABLE tracks(id TEXT, title TEXT, artist_id TEXT, artist_credit TEXT, album_id TEXT, genre TEXT,
                                 original_year INT, year INT, duration REAL);
             CREATE TABLE play_history(id INTEGER PRIMARY KEY, user_id TEXT, track_id TEXT, played_at TEXT);
             INSERT INTO artists VALUES ('a1', 'Alpha'), ('a2', 'beta');
             INSERT INTO albums VALUES ('b1', 'One', 'Alpha', 'Jazz', 1985), ('b2', 'Two', '', NULL, NULL);
             INSERT INTO tracks VALUES
               ('t1', 'First', 'a1', '', 'b1', 'Synth-Pop, Rock, synthpop', NULL, 2001, 200),
               ('t2', 'Second', 'a1', 'Alpha & Guest', 'b1', '', NULL, NULL, 200),
               ('t3', 'Third', 'a2', NULL, 'b2', 'Rock', NULL, 2004, 200),
               ('t4', 'Bare', NULL, NULL, NULL, NULL, NULL, NULL, NULL);",
        )
        .unwrap();
        conn
    }

    fn play(conn: &Connection, user: &str, track: &str, at: &str) {
        conn.execute(
            "INSERT INTO play_history(user_id, track_id, played_at) VALUES (?, ?, ?)",
            params![user, track, at],
        )
        .unwrap();
    }

    fn recap(conn: &Connection, year: i64, month: Option<u32>, clock: &LocalClock) -> Recap {
        let period = RecapPeriod::new(year, month).unwrap();
        let data = load_recap_data(conn, "u", period, clock).unwrap();
        build_recap(&data, period, clock)
    }

    fn names(list: &[RecapEntry]) -> Vec<(&str, u32, i64)> {
        list.iter()
            .map(|e| (e.name.as_str(), e.plays, e.seconds))
            .collect()
    }

    #[test]
    fn day_numbers_round_trip() {
        assert_eq!(day_number(1970, 1, 1), 0);
        assert_eq!(day_number(2024, 2, 29) + 1, day_number(2024, 3, 1));
        for day in -1000..40_000 {
            let (y, m, d) = civil(day);
            assert_eq!(day_number(y, m, d), day);
        }
    }

    #[test]
    fn a_play_counts_after_half_the_song_or_four_minutes() {
        assert_eq!(heard(200.0, Some(98)), (false, 98.0));
        assert_eq!(heard(200.0, Some(99)), (true, 99.0)); // whole seconds: 99 may be 100
        assert_eq!(heard(1200.0, Some(238)), (false, 238.0));
        assert_eq!(heard(1200.0, Some(240)), (true, 240.0));
        assert_eq!(heard(200.0, Some(5000)), (true, 200.0));
        assert_eq!(heard(200.0, None), (true, 200.0));
        assert_eq!(heard(0.0, Some(10)), (false, 0.0));
        assert_eq!(heard(0.0, Some(60)), (true, 0.0));
    }

    #[test]
    fn skips_stay_out_of_the_lists_but_their_time_counts() {
        let conn = library();
        play(&conn, "u", "t3", "2025-05-01 10:00:00"); // skipped after 20 s
        play(&conn, "u", "t1", "2025-05-01 10:00:20");
        play(&conn, "u", "t2", "2025-05-01 10:03:40");
        play(&conn, "u", "t1", "2025-05-02 23:00:00"); // the last play there is
        play(&conn, "other", "t3", "2025-05-02 23:00:10"); // someone else's play changes nothing
        let r = recap(&conn, 2025, None, &UTC);
        assert_eq!((r.plays, r.skipped, r.seconds), (3, 1, 620));
        assert_eq!(names(&r.artists), [("Alpha", 3, 600)]);
        assert_eq!(names(&r.tracks), [("First", 2, 400), ("Second", 1, 200)]);
        assert_eq!(names(&r.albums), [("One", 3, 600)]);
        assert_eq!(r.albums[0].artist.as_deref(), Some("Alpha"));
        assert_eq!(r.tracks[1].artist.as_deref(), Some("Alpha & Guest"));
        // A track's own genres, each once; its album's when it has none.
        assert_eq!(
            names(&r.genres),
            [("Rock", 2, 420), ("Synth-Pop", 2, 400), ("Jazz", 1, 200)]
        );
        assert!(!r.enough);
    }

    #[test]
    fn files_and_versions_of_one_song_are_one_entry() {
        let conn = library();
        conn.execute_batch(
            "INSERT INTO tracks(id, title, artist_id, duration) VALUES
               ('h1', 'Hill', 'a1', 200), ('h2', 'Hill (A Deal)', 'a1', 200), ('h3', 'hill', 'a1', 200),
               ('h4', 'Hill', 'a2', 200), ('q1', '(?)', 'a1', 200), ('q2', '(!)', 'a1', 200);",
        )
        .unwrap();
        for (i, t) in ["h1", "h2", "h2", "h3", "h4", "q1", "q2"]
            .iter()
            .enumerate()
        {
            play(&conn, "u", t, &format!("2025-05-01 1{i}:00:00"));
        }
        let r = recap(&conn, 2025, None, &UTC);
        assert_eq!(
            names(&r.tracks),
            [
                ("Hill (A Deal)", 4, 800),
                ("(!)", 1, 200),
                ("(?)", 1, 200),
                ("Hill", 1, 200)
            ]
        );
        assert_eq!(r.tracks[0].id, Some(EntityId::Str("h2".into())));
        assert_eq!(r.tracks[3].artist.as_deref(), Some("beta"));
    }

    fn kept_library() -> Connection {
        let conn = library();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE users(id TEXT PRIMARY KEY);
             INSERT INTO users VALUES ('u'), ('v');",
        )
        .unwrap();
        ensure_listening_recaps_table(&conn).unwrap();
        ensure_listening_recaps_table(&conn).unwrap();
        for hour in 0..24 {
            play(&conn, "u", "t1", &format!("2025-03-01 {hour:02}:00:00"));
        }
        play(&conn, "u", "t3", "2025-03-02 00:00:00");
        conn
    }

    #[test]
    fn a_finished_year_is_kept_once_and_survives_removed_music() {
        let conn = kept_library();
        let year = RecapPeriod::new(2025, None).unwrap();
        let january = |day: i64| day_number(2026, 1, 1) * DAY + (day - 1) * DAY;
        let live = recap(&conn, 2025, None, &UTC);
        let keep = |r: &Recap, p, now| keep_recap(&conn, "u", p, &UTC, r, now).unwrap();
        assert!(!keep(&live, year, january(15) - 1));
        assert!(!keep(
            &live,
            RecapPeriod::new(2025, Some(3)).unwrap(),
            january(20)
        ));
        let few = Recap {
            enough: false,
            ..live.clone()
        };
        assert!(!keep(&few, year, january(20)));
        assert!(keep(&live, year, january(15)));
        assert!(!keep(&live, year, january(16)), "the first one stays");
        assert_eq!(kept_recap(&conn, "u", year).unwrap(), Some(live.clone()));
        assert_eq!(kept_recap(&conn, "v", year).unwrap(), None);

        conn.execute_batch(
            "DELETE FROM play_history; DELETE FROM tracks WHERE id = 't1'; DELETE FROM albums WHERE id = 'b1';",
        )
        .unwrap();
        let kept = kept_recap(&conn, "u", year).unwrap().unwrap();
        assert_eq!((kept.plays, kept.tracks[0].name.as_str()), (25, "First"));
        assert_eq!(
            (&kept.tracks[0].id, &kept.tracks[0].album_id),
            (&None, &None)
        );
        assert_eq!(kept.albums[0].id, None);
        assert!(kept.artists[0].id.is_some() && kept.tracks[1].id.is_some());
        // The year stays on offer although its plays are gone.
        let periods = recap_periods(&conn, "u", &UTC).unwrap();
        assert_eq!(
            periods,
            [RecapYear {
                year: 2025,
                months: vec![]
            }]
        );
        conn.execute("DELETE FROM users WHERE id = 'u'", [])
            .unwrap();
        assert_eq!(kept_recap(&conn, "u", year).unwrap(), None);
    }

    #[test]
    fn periods_list_the_months_with_plays_newest_year_first() {
        let conn = kept_library();
        for at in [
            "2024-12-31 23:30:00",
            "2025-01-01 00:30:00",
            "2025-11-05 10:00:00",
        ] {
            play(&conn, "u", "t1", at);
        }
        let years = |clock: &LocalClock| -> Vec<(i64, Vec<u32>)> {
            let all = recap_periods(&conn, "u", clock).unwrap();
            all.into_iter().map(|y| (y.year, y.months)).collect()
        };
        assert_eq!(years(&UTC), [(2025, vec![1, 3, 11]), (2024, vec![12])]);
        let east = LocalClock::new(60, &[]).unwrap();
        assert_eq!(years(&east), [(2025, vec![1, 3, 11])]);
        assert!(recap_periods(&conn, "v", &UTC).unwrap().is_empty());
    }

    #[test]
    fn the_daily_check_finds_finished_years_that_were_not_visited() {
        let conn = kept_library();
        let february = (day_number(2026, 1, 1) + 31) * DAY;
        assert!(unkept_years(&conn, february - 1).unwrap().is_empty());
        let found = unkept_years(&conn, february).unwrap();
        assert_eq!(found.len(), 1);
        let UnkeptYear {
            user_id,
            period,
            clock,
        } = &found[0];
        assert_eq!((user_id.as_str(), period.year), ("u", 2025));
        let data = load_recap_data(&conn, user_id, *period, clock).unwrap();
        let r = build_recap(&data, *period, clock);
        assert!(keep_recap(&conn, user_id, *period, clock, &r, february).unwrap());
        assert!(unkept_years(&conn, february).unwrap().is_empty());
    }

    #[test]
    fn the_server_clock_agrees_with_sqlite_all_year() {
        let conn = library();
        let clock = server_clock(&conn, RecapPeriod::new(2025, None).unwrap()).unwrap();
        for hour in 0..365 * 24 {
            let at = day_number(2025, 1, 1) * DAY + hour * 3600;
            let local: i64 = conn
                .query_row(
                    "SELECT CAST(strftime('%s', ?1, 'unixepoch', 'localtime') AS INTEGER)",
                    [at],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(clock.local(at), local);
        }
    }

    #[test]
    fn the_play_after_the_period_ends_its_last_play() {
        let conn = library();
        play(&conn, "u", "t1", "2025-12-31 23:59:50");
        play(&conn, "u", "t2", "2026-01-01 00:00:20");
        let r = recap(&conn, 2025, None, &UTC);
        assert_eq!((r.plays, r.skipped, r.seconds), (0, 1, 30));
        assert_eq!(recap(&conn, 2026, None, &UTC).plays, 1);
    }

    #[test]
    fn periods_follow_the_listeners_clock() {
        let conn = library();
        // New York: -5 h, -4 h from 2025-03-09 07:00 UTC, -5 h from 2025-11-02 06:00 UTC.
        let clock = LocalClock::new(-300, &[(1_741_503_600, -240), (1_762_063_200, -300)]).unwrap();
        play(&conn, "u", "t1", "2025-01-01 04:59:59"); // still 2024 there
        play(&conn, "u", "t1", "2025-01-01 05:00:00");
        play(&conn, "u", "t1", "2025-07-01 03:59:00"); // June, 23:59
        play(&conn, "u", "t1", "2025-07-01 04:00:00"); // July, 00:00
        play(&conn, "u", "t1", "2026-01-01 04:59:00"); // December, 23:59
        play(&conn, "u", "t1", "2026-01-01 05:00:00");
        let r = recap(&conn, 2025, None, &clock);
        let months: Vec<_> = r.by_month.iter().filter(|b| b.seconds > 0).collect();
        assert_eq!(
            months.iter().map(|b| b.key).collect::<Vec<_>>(),
            [1, 6, 7, 12]
        );
        assert_eq!(r.by_hour[0].seconds, 400);
        assert_eq!(r.by_hour[23].seconds, 120);
        assert_eq!(r.active_days, 4);
        let june = recap(&conn, 2025, Some(6), &clock);
        assert_eq!((june.plays + june.skipped, june.by_month.len()), (1, 0));
        assert_eq!(recap(&conn, 2024, None, &clock).skipped, 1);
    }

    #[test]
    fn a_clock_needs_its_changes_in_order_and_sane_offsets() {
        assert!(LocalClock::new(0, &[(10, 60), (10, 0)]).is_none());
        assert!(LocalClock::new(0, &[(1, 0); 9]).is_none());
        assert_eq!(
            LocalClock::new(99_999, &[]).unwrap(),
            LocalClock::new(840, &[]).unwrap()
        );
        assert!(RecapPeriod::new(2025, Some(0)).is_none());
        assert!(RecapPeriod::new(2025, Some(13)).is_none());
        assert!(RecapPeriod::new(1, None).is_none());
    }

    #[test]
    fn streaks_run_over_a_leap_day_and_stay_inside_the_period() {
        let conn = library();
        for day in ["02-27", "02-28", "02-29", "03-01", "03-03"] {
            play(&conn, "u", "t1", &format!("2024-{day} 12:00:00"));
        }
        assert_eq!(recap(&conn, 2024, None, &UTC).longest_streak, 4);
        let february = recap(&conn, 2024, Some(2), &UTC);
        assert_eq!((february.longest_streak, february.active_days), (3, 3));
    }

    #[test]
    fn new_artists_need_earlier_history() {
        let conn = library();
        play(&conn, "u", "t1", "2025-01-10 12:00:00");
        play(&conn, "u", "t3", "2025-06-01 12:00:00");
        play(&conn, "u", "t1", "2025-06-02 12:00:00");
        let year = recap(&conn, 2025, None, &UTC);
        assert_eq!(year.new_artists, None);
        assert_eq!(year.history_from.as_deref(), Some("2025-01-10"));
        let june = recap(&conn, 2025, Some(6), &UTC);
        assert_eq!(june.history_from, None);
        let new = june.new_artists.unwrap();
        assert_eq!((new.count, new.top[0].name.as_str()), (1, "beta"));
    }

    #[test]
    fn decades_have_no_gaps_and_use_the_album_year_first() {
        let conn = library();
        play(&conn, "u", "t1", "2025-06-01 12:00:00"); // album says 1985, the file 2001
        play(&conn, "u", "t3", "2025-06-01 13:00:00"); // 2004
        play(&conn, "u", "t4", "2025-06-01 14:00:00"); // nothing known: only in the totals
        let r = recap(&conn, 2025, None, &UTC);
        let decades: Vec<_> = r.by_decade.iter().map(|b| (b.key, b.plays)).collect();
        assert_eq!(decades, [(1980, 1), (1990, 0), (2000, 1)]);
        assert_eq!((r.plays, r.artists.len(), r.tracks.len()), (3, 2, 3));
    }

    #[test]
    fn an_empty_period_is_an_empty_recap() {
        let r = recap(&library(), 2025, None, &UTC);
        assert_eq!((r.plays, r.seconds, r.longest_streak), (0, 0, 0));
        assert!(!r.enough && r.tracks.is_empty() && r.by_decade.is_empty());
        assert_eq!(r.history_from, None);
    }

    /// Prints recaps of a real database, opened read-only, and how long they take:
    /// `RECAP_HARNESS_DB=<boogiebox.db> cargo test -p boogiebox-db recap_harness -- --ignored --nocapture`
    #[test]
    #[ignore = "needs RECAP_HARNESS_DB"]
    fn recap_harness_on_a_real_library() {
        let path = std::env::var("RECAP_HARNESS_DB").expect("set RECAP_HARNESS_DB");
        let conn =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let user: String = conn
            .query_row(
                "SELECT user_id FROM play_history GROUP BY user_id ORDER BY COUNT(*) DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let years: Vec<i64> = match std::env::var("RECAP_HARNESS_YEAR") {
            Ok(y) => vec![y.parse().unwrap()],
            Err(_) => (2020..=2026).collect(),
        };
        for year in years {
            // US Eastern: second Sunday of March, first Sunday of November.
            let sunday = |month, from| {
                let d = day_number(year, month, from);
                d + (3 - d).rem_euclid(7)
            };
            let changes = [
                (sunday(3, 8) * DAY + 7 * 3600, -240),
                (sunday(11, 1) * DAY + 6 * 3600, -300),
            ];
            let clock = LocalClock::new(-300, &changes).unwrap();
            let period = RecapPeriod::new(year, None).unwrap();
            let start = std::time::Instant::now();
            let data = load_recap_data(&conn, &user, period, &clock).unwrap();
            let read = start.elapsed();
            let r = build_recap(&data, period, &clock);
            println!(
                "\n== {year}: {} plays, {} skipped, {:.1} h, {} days, streak {}, from {:?}, new artists {:?}; read {read:?}, built {:?}",
                r.plays, r.skipped, r.seconds as f64 / 3600.0, r.active_days, r.longest_streak, r.history_from,
                r.new_artists.as_ref().map(|n| n.count), start.elapsed() - read,
            );
            for (title, list) in [
                ("Artists", &r.artists),
                ("Albums", &r.albums),
                ("Songs", &r.tracks),
                ("Genres", &r.genres),
            ] {
                println!("{title}");
                for e in list.iter().take(10) {
                    let by = e
                        .artist
                        .as_ref()
                        .map(|a| format!(" - {a}"))
                        .unwrap_or_default();
                    println!(
                        "  {:4}  {:5.1} h  {}{by}",
                        e.plays,
                        e.seconds as f64 / 3600.0,
                        e.name
                    );
                }
            }
            for (title, list) in [
                ("Months", &r.by_month),
                ("Hours", &r.by_hour),
                ("Decades", &r.by_decade),
            ] {
                let bars: Vec<_> = list
                    .iter()
                    .map(|b| format!("{}:{}", b.key, b.plays))
                    .collect();
                println!("{title} {}", bars.join(" "));
            }
        }
    }
}
