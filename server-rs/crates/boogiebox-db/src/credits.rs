//! Multiple artists per track and album: credit roles, the rules that split an artist text such as
//! "A feat. B" into artists, the `track_artists` / `album_artists` link tables, and the clean-up of the
//! combined artist rows ("A feat. B") older scans created. `tracks.artist_id` stays the first main artist.

use crate::music::EntityId;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub mod discogs;
pub mod provider;
pub mod view;

/// What an artist did on a track or album.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CreditRole {
    /// A main (lead) artist.
    Main,
    /// An artist the credit text lists after "feat.".
    Featured,
    /// Composer (`COMPOSER`, `TCOM`).
    Composer,
    /// Remixer (`REMIXER`, `MIXARTIST`, `TPE4`).
    Remixer,
    /// Conductor (`CONDUCTOR`, `TPE3`).
    Conductor,
    /// Producer (`PRODUCER`, ID3 `TIPL`).
    Producer,
    /// Performer with an instrument (ID3 `TMCL`, Vorbis `PERFORMER=Name (instrument)`).
    Performer,
}

impl CreditRole {
    /// The value stored in `track_artists.role`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Featured => "featured",
            Self::Composer => "composer",
            Self::Remixer => "remixer",
            Self::Conductor => "conductor",
            Self::Producer => "producer",
            Self::Performer => "performer",
        }
    }

    /// Parses a stored role.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "main" => Self::Main,
            "featured" => Self::Featured,
            "composer" => Self::Composer,
            "remixer" => Self::Remixer,
            "conductor" => Self::Conductor,
            "producer" => Self::Producer,
            "performer" => Self::Performer,
            _ => return None,
        })
    }
}

/// One value of a role tag (composer, remixer…), not yet split into names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleTag {
    /// The role the tag names.
    pub role: CreditRole,
    /// The tag value, possibly several names separated by `;` or `/`.
    pub value: String,
    /// The instrument for a performer.
    pub sub_role: Option<String>,
}

/// Credit sources the scanner read from one file's tags. No database access needed to build it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreditTags {
    /// Track artists listed one per value (`ARTISTS`, multi-value `ARTIST`/`TPE1`); empty when the file has none.
    pub artists: Vec<String>,
    /// MusicBrainz artist ids, in tag order.
    pub artist_mbids: Vec<String>,
    /// Album artists listed one per value (`ALBUMARTISTS`, multi-value `ALBUMARTIST`/`TPE2`).
    pub album_artists: Vec<String>,
    /// MusicBrainz album-artist ids, in tag order.
    pub album_artist_mbids: Vec<String>,
    /// Role tags (composer, remixer, conductor, producer, performer).
    pub roles: Vec<RoleTag>,
}

/// One credited artist before it is matched to an artist row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    /// Role on the track or album.
    pub role: CreditRole,
    /// The name as written in the file.
    pub name: String,
    /// MusicBrainz artist id, when the tags give one for this name.
    pub mbid: Option<String>,
    /// Instrument for a performer; empty otherwise.
    pub sub_role: String,
    /// Where it came from: `tag` (an artist-list tag), `mbid` (one MusicBrainz artist id for the whole text),
    /// `text` (the artist text as is), `split` (the text split by the rules), `role_tag`, or a provider
    /// (`mb_recording`, `mb_search`).
    pub source: &'static str,
}

/// Every separator an admin can turn on. The first three mark featured artists.
pub const ALL_SEPARATORS: &[&str] = &[
    "feat.",
    "ft.",
    "featuring",
    ";",
    "&",
    ",",
    "/",
    "x",
    "vs.",
    "with",
];
/// Separators on by default (decision D1, 2026-12-03).
pub const DEFAULT_SEPARATORS: &[&str] = &["feat.", "ft.", "featuring", ";"];
const FEATURING_SEPARATORS: &[&str] = &["feat.", "ft.", "featuring"];
/// Settings key holding the enabled separators as a JSON array.
pub const SEPARATORS_SETTING: &str = "artistCreditSeparators";
/// Settings key: `"false"` stops "(feat. X)" in a title adding X as featured.
pub const TITLE_FEAT_SETTING: &str = "artistCreditTitleFeat";

/// How an artist text is split into artists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitRules {
    /// Enabled separators, from [`ALL_SEPARATORS`].
    pub separators: Vec<String>,
    /// "(feat. X)" in a title adds X as featured.
    pub title_feat: bool,
}

impl Default for SplitRules {
    fn default() -> Self {
        Self {
            separators: DEFAULT_SEPARATORS.iter().map(|s| (*s).to_owned()).collect(),
            title_feat: true,
        }
    }
}

impl SplitRules {
    /// Reads the rules from `settings`; anything missing or unreadable falls back to the defaults.
    pub fn load(conn: &Connection) -> Self {
        let get = |key: &str| -> Option<String> {
            conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()
            .ok()
            .flatten()
        };
        let mut rules = Self::default();
        if let Some(list) =
            get(SEPARATORS_SETTING).and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
        {
            rules.separators = ALL_SEPARATORS
                .iter()
                .filter(|known| list.iter().any(|s| s.trim().eq_ignore_ascii_case(known)))
                .map(|s| (*s).to_owned())
                .collect();
        }
        if let Some(flag) = get(TITLE_FEAT_SETTING) {
            rules.title_feat = flag.trim() != "false";
        }
        rules
    }

    fn enabled(&self, separator: &str) -> bool {
        self.separators.iter().any(|s| s == separator)
    }

    fn featuring_enabled(&self) -> bool {
        FEATURING_SEPARATORS.iter().any(|s| self.enabled(s))
    }
}

/// Rules plus the names that must stay whole, loaded once per scan.
#[derive(Debug, Clone)]
pub struct CreditContext {
    /// Split rules.
    pub rules: SplitRules,
    exceptions: HashSet<String>,
    known: HashSet<String>,
    /// Use MusicBrainz credits for tracks whose tags carry the recording id (library setting, default on).
    pub exact_lookups: bool,
    /// Use MusicBrainz credits found by search (library setting, default off).
    pub matched_lookups: bool,
    /// Use credits from the album's Discogs tracklist (library setting, default off).
    pub discogs_lookups: bool,
}

impl Default for CreditContext {
    fn default() -> Self {
        Self {
            rules: SplitRules::default(),
            exceptions: HashSet::new(),
            known: HashSet::new(),
            exact_lookups: true,
            matched_lookups: false,
            discogs_lookups: false,
        }
    }
}

impl CreditContext {
    /// A context with these rules and never-split names, and no known artists.
    pub fn new(rules: SplitRules, exceptions: &[&str]) -> Self {
        Self {
            rules,
            exceptions: exceptions.iter().map(|name| norm(name)).collect(),
            ..Self::default()
        }
    }

    /// [`CreditContext::load`] plus the library's provider-credit settings.
    pub fn load_for_library(conn: &Connection, library_id: &EntityId) -> rusqlite::Result<Self> {
        let mut ctx = Self::load(conn)?;
        ctx.use_library_switches(conn, library_id)?;
        Ok(ctx)
    }

    /// Sets the provider-credit switches from the library's settings (unchanged when it has none).
    pub(crate) fn use_library_switches(
        &mut self,
        conn: &Connection,
        library_id: &EntityId,
    ) -> rusqlite::Result<()> {
        if let Some(switches) = provider::library_switches(conn, library_id)? {
            self.exact_lookups = switches.exact;
            self.matched_lookups = switches.matched;
            self.discogs_lookups = switches.discogs;
        }
        Ok(())
    }

    /// Rules from settings, the never-split list, and the names of existing artists (which keep a featured
    /// list such as "Earth, Wind & Fire" whole). Names that contain an enabled separator are not "known":
    /// they are most likely combined rows an older scan made.
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        Self::load_with(conn, SplitRules::load(conn), None)
    }

    /// [`CreditContext::load`] with these rules, and these never-split names instead of the stored list when
    /// given (the settings preview reads rules that aren't saved yet).
    pub fn load_with(
        conn: &Connection,
        rules: SplitRules,
        exceptions: Option<&[String]>,
    ) -> rusqlite::Result<Self> {
        let mut ctx = Self {
            rules,
            ..Self::default()
        };
        if let Some(names) = exceptions {
            ctx.exceptions = names.iter().map(|n| norm(n)).collect();
        } else if crate::table_exists(conn, "artist_split_exceptions") {
            let mut stmt = conn.prepare("SELECT name_normalized FROM artist_split_exceptions")?;
            ctx.exceptions = stmt
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<_>>()?;
        }
        let mut stmt = conn.prepare("SELECT name FROM artists")?;
        let names = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for name in names {
            if split_points(&name, &ctx.rules, true).is_empty() {
                ctx.known.insert(norm(&name));
            }
        }
        Ok(ctx)
    }

    fn whole(&self, name: &str) -> bool {
        let key = norm(name);
        self.exceptions.contains(&key) || self.known.contains(&key)
    }

    fn is_exception(&self, name: &str) -> bool {
        self.exceptions.contains(&norm(name))
    }

    /// Why a text stays one artist although an enabled separator is in it: `neverSplit` (on the list) or
    /// `knownArtist` (an existing artist name). `None` when nothing protects it or there is nothing to split.
    pub fn protection(&self, text: &str) -> Option<&'static str> {
        if split_points(text, &self.rules, true).is_empty() {
            return None;
        }
        if self.is_exception(text) {
            Some("neverSplit")
        } else if self.known.contains(&norm(text)) {
            Some("knownArtist")
        } else {
            None
        }
    }
}

/// Separators that are off but appear in `text` (the preview says "& is off").
pub fn disabled_separators_in(text: &str, rules: &SplitRules) -> Vec<&'static str> {
    ALL_SEPARATORS
        .iter()
        .copied()
        .filter(|s| !rules.enabled(s))
        .filter(|s| {
            let only = SplitRules {
                separators: vec![(*s).to_owned()],
                title_feat: false,
            };
            !split_points(text, &only, true).is_empty()
        })
        .collect()
}

/// Lower-cased, trimmed name: the key used for name matches and the never-split list.
pub fn norm(name: &str) -> String {
    name.trim().to_lowercase()
}

/// Byte ranges of the separators in `text` (ASCII matching, so byte offsets stay valid).
/// `all_enabled` counts every enabled separator; otherwise only the featuring ones.
fn split_points(text: &str, rules: &SplitRules, all_enabled: bool) -> Vec<(usize, usize)> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut points = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // Separators are ASCII; inside a multi-byte letter ("ü") there is nothing to match.
        if !lower.is_char_boundary(i) {
            i += 1;
            continue;
        }
        if let Some(len) = separator_at(&lower, i, rules, all_enabled) {
            points.push((i, i + len));
            i += len.max(1);
        } else {
            i += 1;
        }
    }
    points
}

fn word_start(lower: &str, i: usize) -> bool {
    i > 0 && {
        let before = lower.as_bytes()[i - 1];
        before.is_ascii_whitespace() || matches!(before, b'(' | b'[')
    }
}

fn followed_by_space(lower: &str, end: usize) -> bool {
    lower
        .as_bytes()
        .get(end)
        .is_some_and(|b| b.is_ascii_whitespace())
}

/// Length of the separator starting at byte `i`, if any.
fn separator_at(lower: &str, i: usize, rules: &SplitRules, all_enabled: bool) -> Option<usize> {
    let rest = &lower[i..];
    if word_start(lower, i) {
        let featuring: &[(&str, &str)] = &[
            ("featuring", "featuring"),
            ("feat.", "feat."),
            ("feat", "feat."),
            ("ft.", "ft."),
            ("ft", "ft."),
        ];
        for (pattern, setting) in featuring {
            if rest.starts_with(pattern)
                && rules.enabled(setting)
                && followed_by_space(lower, i + pattern.len())
            {
                return Some(pattern.len());
            }
        }
        if all_enabled {
            for (pattern, setting) in [("vs.", "vs."), ("vs", "vs."), ("with", "with"), ("x", "x")]
            {
                if rest.starts_with(pattern)
                    && rules.enabled(setting)
                    && followed_by_space(lower, i + pattern.len())
                {
                    return Some(pattern.len());
                }
            }
        }
    }
    if all_enabled {
        for sep in [";", "&", ",", "/"] {
            if rest.starts_with(sep) && rules.enabled(sep) && !in_html_entity(lower, i) {
                return Some(1);
            }
        }
    }
    None
}

/// True for the `&` or `;` of an HTML entity left in a tag, such as "Van M &amp; Leeds" or "&#39;".
fn in_html_entity(lower: &str, i: usize) -> bool {
    let bytes = lower.as_bytes();
    let is_entity_char = |b: u8| b.is_ascii_alphanumeric() || b == b'#';
    match bytes[i] {
        b';' => {
            let name_start = bytes[..i]
                .iter()
                .rposition(|b| !is_entity_char(*b))
                .map_or(0, |p| p + 1);
            name_start > 0 && name_start < i && bytes[name_start - 1] == b'&'
        }
        b'&' => {
            let len = bytes[i + 1..]
                .iter()
                .take_while(|b| is_entity_char(**b))
                .count();
            len > 0 && bytes.get(i + 1 + len) == Some(&b';')
        }
        _ => false,
    }
}

/// The first featuring marker: (start of the marker or of its opening bracket, end of the marker,
/// closing bracket position when the marker sits inside "( … )" or "[ … ]").
fn featuring_marker(text: &str, rules: &SplitRules) -> Option<(usize, usize, Option<usize>)> {
    if !rules.featuring_enabled() {
        return None;
    }
    let (start, end) = *split_points(text, rules, false).first()?;
    let opener = text[..start].trim_end().as_bytes().last().copied();
    let close = match opener {
        Some(b'(') => text[end..].find(')').map(|p| end + p),
        Some(b'[') => text[end..].find(']').map(|p| end + p),
        _ => None,
    };
    let start = match (opener, close) {
        (Some(_), Some(_)) => text[..start].trim_end().len() - 1,
        _ => start,
    };
    Some((start, end, close))
}

fn clean_name(raw: &str) -> String {
    raw.trim_matches(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | ',' | ';'))
        .to_owned()
}

/// Splits a list on the enabled separators (plus `extra`), keeping known names and exceptions whole.
fn split_list(text: &str, ctx: &CreditContext, extra: &[&str]) -> Vec<String> {
    let text = clean_name(text);
    if text.is_empty() {
        return Vec::new();
    }
    if ctx.whole(&text) {
        return vec![text];
    }
    let mut rules = ctx.rules.clone();
    for sep in extra {
        if !rules.enabled(sep) {
            rules.separators.push((*sep).to_owned());
        }
    }
    let mut out = Vec::new();
    let mut from = 0;
    for (start, end) in split_points(&text, &rules, true) {
        out.push(clean_name(&text[from..start]));
        from = end;
    }
    out.push(clean_name(&text[from..]));
    out.retain(|name| !name.is_empty());
    out
}

/// Splits an artist text into credited artists: names before "feat." are main, names after it featured.
/// The never-split list keeps a whole text together. Returns at least the whole text when nothing splits.
pub fn split_artist_text(text: &str, ctx: &CreditContext) -> Vec<(String, CreditRole)> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    if ctx.is_exception(text) {
        return vec![(text.to_owned(), CreditRole::Main)];
    }
    let (head, tail) = match featuring_marker(text, &ctx.rules) {
        Some((start, end, close)) => {
            let tail_end = close.unwrap_or(text.len());
            let after = close.map(|c| &text[c + 1..]).unwrap_or("");
            (
                format!("{}{}", &text[..start], after),
                Some(text[end..tail_end].to_owned()),
            )
        }
        None => (text.to_owned(), None),
    };
    let mut out: Vec<(String, CreditRole)> = Vec::new();
    for name in split_list(&head, ctx, &[]) {
        push_unique(&mut out, name, CreditRole::Main);
    }
    if let Some(tail) = tail {
        // A featured list is a list: "feat. A, B & C" splits even with "," and "&" off.
        for name in split_list(&tail, ctx, &[",", "&"]) {
            push_unique(&mut out, name, CreditRole::Featured);
        }
    }
    if out.is_empty() {
        out.push((text.to_owned(), CreditRole::Main));
    }
    out
}

fn push_unique(out: &mut Vec<(String, CreditRole)>, name: String, role: CreditRole) {
    let key = norm(&name);
    if !out.iter().any(|(existing, _)| norm(existing) == key) {
        out.push((name, role));
    }
}

/// Featured artists named in a title's "(feat. X)" or "[ft. X]".
fn title_featured(title: &str, ctx: &CreditContext) -> Vec<String> {
    match featuring_marker(title, &ctx.rules) {
        Some((_, end, Some(close))) => split_list(&title[end..close], ctx, &[",", "&"]),
        _ => Vec::new(),
    }
}

fn mbid_at(ids: &[String], count: usize, index: usize) -> Option<String> {
    (ids.len() == count).then(|| ids[index].clone())
}

/// Main, featured and role credits for one track, from its tags. File-listed artists come first; the artist
/// text is split only when the file lists none and doesn't give exactly one MusicBrainz artist id.
pub fn track_credits(
    artist_text: &str,
    title: &str,
    tags: &CreditTags,
    ctx: &CreditContext,
) -> Vec<Credit> {
    let mut credits: Vec<Credit> = Vec::new();
    let list: Vec<String> = dedupe(&tags.artists);
    if !list.is_empty() {
        let marker = featuring_marker(artist_text, &ctx.rules).map(|(start, _, _)| start);
        let lower = artist_text.to_lowercase();
        for (i, name) in list.iter().enumerate() {
            let featured = i > 0
                && marker.is_some_and(|start| {
                    lower
                        .get(start..)
                        .is_some_and(|after| after.contains(&name.to_lowercase()))
                });
            add(
                &mut credits,
                Credit {
                    role: if featured {
                        CreditRole::Featured
                    } else {
                        CreditRole::Main
                    },
                    name: name.clone(),
                    mbid: mbid_at(&tags.artist_mbids, list.len(), i),
                    sub_role: String::new(),
                    source: "tag",
                },
            );
        }
    } else if tags.artist_mbids.len() == 1 || artist_text.trim().is_empty() {
        add(
            &mut credits,
            Credit {
                role: CreditRole::Main,
                name: artist_text.trim().to_owned(),
                mbid: tags.artist_mbids.first().cloned(),
                sub_role: String::new(),
                source: if tags.artist_mbids.len() == 1 {
                    "mbid"
                } else {
                    "text"
                },
            },
        );
    } else {
        let split = split_artist_text(artist_text, ctx);
        let count = split.len();
        for (i, (name, role)) in split.into_iter().enumerate() {
            add(
                &mut credits,
                Credit {
                    role,
                    name,
                    mbid: mbid_at(&tags.artist_mbids, count, i),
                    sub_role: String::new(),
                    source: if count > 1 { "split" } else { "text" },
                },
            );
        }
    }
    if ctx.rules.title_feat {
        for name in title_featured(title, ctx) {
            add(
                &mut credits,
                Credit {
                    role: CreditRole::Featured,
                    name,
                    mbid: None,
                    sub_role: String::new(),
                    source: "split",
                },
            );
        }
    }
    for tag in &tags.roles {
        for name in split_role_value(&tag.value, ctx) {
            add(
                &mut credits,
                Credit {
                    role: tag.role,
                    name,
                    mbid: None,
                    sub_role: tag.sub_role.clone().unwrap_or_default(),
                    source: "role_tag",
                },
            );
        }
    }
    credits
}

/// Adds a credit unless the same name already has that role (or is main and this is featured).
fn add(credits: &mut Vec<Credit>, credit: Credit) {
    let key = norm(&credit.name);
    if key.is_empty() {
        return;
    }
    let clash = credits.iter().any(|c| {
        norm(&c.name) == key
            && (c.role == credit.role
                || (credit.role == CreditRole::Featured && c.role == CreditRole::Main))
            && c.sub_role == credit.sub_role
    });
    if !clash {
        credits.push(credit);
    }
}

/// Role tags split on `;` and `/` only, never on `&` or `,`.
fn split_role_value(value: &str, ctx: &CreditContext) -> Vec<String> {
    let value = value.trim();
    if value.is_empty() {
        return Vec::new();
    }
    if ctx.whole(value) {
        return vec![value.to_owned()];
    }
    value
        .split([';', '/'])
        .map(clean_name)
        .filter(|name| !name.is_empty())
        .collect()
}

fn dedupe(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let name = name.trim();
        if !name.is_empty() && !out.iter().any(|n| norm(n) == norm(name)) {
            out.push(name.to_owned());
        }
    }
    out
}

/// Album artists (main first, then featured) for one album, from its tags. "Various Artists" stays whole.
pub fn album_credits(
    album_artist_text: &str,
    tags: &CreditTags,
    ctx: &CreditContext,
) -> Vec<Credit> {
    let text = album_artist_text.trim();
    if let Some(canonical) = crate::jobs::canonical_compilation_artist_name(text) {
        return vec![Credit {
            role: CreditRole::Main,
            name: canonical,
            mbid: None,
            sub_role: String::new(),
            source: "tag",
        }];
    }
    let list = dedupe(&tags.album_artists);
    if !list.is_empty() {
        return list
            .iter()
            .enumerate()
            .map(|(i, name)| Credit {
                role: CreditRole::Main,
                name: name.clone(),
                mbid: mbid_at(&tags.album_artist_mbids, list.len(), i),
                sub_role: String::new(),
                source: "tag",
            })
            .collect();
    }
    if tags.album_artist_mbids.len() == 1 || text.is_empty() {
        return vec![Credit {
            role: CreditRole::Main,
            name: text.to_owned(),
            mbid: tags.album_artist_mbids.first().cloned(),
            sub_role: String::new(),
            source: "tag",
        }];
    }
    let split = split_artist_text(text, ctx);
    let count = split.len();
    split
        .into_iter()
        .enumerate()
        .map(|(i, (name, role))| Credit {
            role,
            name,
            mbid: mbid_at(&tags.album_artist_mbids, count, i),
            sub_role: String::new(),
            source: if count > 1 { "split" } else { "tag" },
        })
        .collect()
}

// -- Schema ----------------------------------------------------------------------------------------

/// Migration `2026-12-03-artist-credits`: link tables, the never-split list, `tracks.artist_credit`, an index
/// for name lookups, and a backfill of one main link per track and album from today's single artist.
pub(crate) fn ensure_artist_credits_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS artist_split_exceptions (
           name_normalized TEXT PRIMARY KEY,
           added_at TEXT NOT NULL DEFAULT (datetime('now'))
         );",
    )?;
    if crate::table_exists(conn, "artists") {
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_artists_name_normalized ON artists(LOWER(TRIM(name)));",
        )?;
    }
    if crate::table_exists(conn, "tracks")
        && crate::table_exists(conn, "artists")
        && crate::column_exists(conn, "tracks", "artist_id")?
    {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS track_artists (
               track_id      TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
               artist_id     TEXT NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
               role          TEXT NOT NULL,
               sub_role      TEXT NOT NULL DEFAULT '',
               position      INTEGER NOT NULL DEFAULT 0,
               credited_name TEXT NOT NULL DEFAULT '',
               source        TEXT NOT NULL DEFAULT 'tag',
               PRIMARY KEY (track_id, role, artist_id, sub_role)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS idx_track_artists_artist ON track_artists(artist_id, role);",
        )?;
        if !crate::column_exists(conn, "tracks", "artist_credit")? {
            conn.execute_batch(
                "ALTER TABLE tracks ADD COLUMN artist_credit TEXT NOT NULL DEFAULT '';",
            )?;
        }
        conn.execute_batch(
            "INSERT OR IGNORE INTO track_artists(track_id, artist_id, role, sub_role, position, credited_name, source)
               SELECT t.id, t.artist_id, 'main', '', 0, ar.name, 'tag'
               FROM tracks t JOIN artists ar ON ar.id = t.artist_id;
             UPDATE tracks SET artist_credit = COALESCE((SELECT name FROM artists WHERE id = tracks.artist_id), '')
               WHERE artist_credit = '';",
        )?;
    }
    if crate::table_exists(conn, "albums")
        && crate::table_exists(conn, "artists")
        && crate::column_exists(conn, "albums", "artist_id")?
    {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS album_artists (
               album_id  TEXT NOT NULL REFERENCES albums(id) ON DELETE CASCADE,
               artist_id TEXT NOT NULL REFERENCES artists(id) ON DELETE CASCADE,
               role      TEXT NOT NULL DEFAULT 'main',
               position  INTEGER NOT NULL DEFAULT 0,
               PRIMARY KEY (album_id, artist_id, role)
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS idx_album_artists_artist ON album_artists(artist_id);
             INSERT OR IGNORE INTO album_artists(album_id, artist_id, role, position)
               SELECT al.id, al.artist_id, 'main', 0
               FROM albums al JOIN artists ar ON ar.id = al.artist_id;",
        )?;
    }
    if crate::table_exists(conn, "artist_merge_members") {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS artist_merge_credit_moves (
               merge_member_id TEXT NOT NULL REFERENCES artist_merge_members(id) ON DELETE CASCADE,
               entity_type     TEXT NOT NULL CHECK (entity_type IN ('track','album')),
               entity_id       TEXT NOT NULL,
               role            TEXT NOT NULL,
               sub_role        TEXT NOT NULL DEFAULT '',
               PRIMARY KEY (merge_member_id, entity_type, entity_id, role, sub_role)
             ) WITHOUT ROWID;",
        )?;
    }
    Ok(())
}

// -- Writing links ---------------------------------------------------------------------------------

/// A credit matched to its artist row.
#[derive(Debug, Clone)]
pub struct ResolvedCredit {
    /// The credit.
    pub credit: Credit,
    /// Its artist.
    pub artist_id: EntityId,
}

/// Finds or creates the artist for each credit: MusicBrainz id first, then the scanner's name match
/// (including merge aliases). A MusicBrainz id the artist lacks is stored on it.
pub fn resolve_credits(
    conn: &Connection,
    credits: Vec<Credit>,
) -> Result<Vec<ResolvedCredit>, crate::jobs::JobError> {
    let mut out: Vec<ResolvedCredit> = Vec::with_capacity(credits.len());
    for credit in credits {
        let by_mbid: Option<EntityId> = match credit.mbid.as_deref() {
            Some(mbid) => conn
                .query_row(
                    "SELECT id FROM artists WHERE musicbrainz_artist_id = ?1 LIMIT 1",
                    [mbid],
                    |row| row.get(0),
                )
                .optional()?,
            None => None,
        };
        let artist_id = match by_mbid {
            Some(id) => id,
            None => {
                let id = crate::jobs::upsert_artist(conn, &credit.name)?;
                if let Some(mbid) = credit.mbid.as_deref() {
                    conn.execute(
                        "UPDATE artists
                         SET musicbrainz_artist_id = ?1, musicbrainz_identity_checked_at = datetime('now')
                         WHERE id = ?2 AND musicbrainz_artist_id IS NULL",
                        params![mbid, id],
                    )?;
                }
                id
            }
        };
        // Two names can land on one artist (a merge alias, an id): keep the first.
        let dup = out.iter().any(|r| {
            r.artist_id == artist_id
                && r.credit.sub_role == credit.sub_role
                && (r.credit.role == credit.role
                    || (credit.role == CreditRole::Featured && r.credit.role == CreditRole::Main))
        });
        if !dup {
            out.push(ResolvedCredit { credit, artist_id });
        }
    }
    Ok(out)
}

/// Replaces a track's links with `credits`.
pub fn replace_track_artists(
    conn: &Connection,
    track_id: &EntityId,
    credits: &[ResolvedCredit],
) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM track_artists WHERE track_id = ?1", [track_id])?;
    let mut stmt = conn.prepare_cached(
        "INSERT OR IGNORE INTO track_artists(track_id, artist_id, role, sub_role, position, credited_name, source)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    let mut positions: Vec<(CreditRole, i64)> = Vec::new();
    for resolved in credits {
        let role = resolved.credit.role;
        let position = match positions.iter_mut().find(|(r, _)| *r == role) {
            Some((_, p)) => {
                *p += 1;
                *p
            }
            None => {
                positions.push((role, 0));
                0
            }
        };
        stmt.execute(params![
            track_id,
            resolved.artist_id,
            role.as_str(),
            resolved.credit.sub_role,
            position,
            resolved.credit.name,
            resolved.credit.source,
        ])?;
    }
    Ok(())
}

/// Replaces an album's artist links and points `albums.artist_id` at the first main artist.
pub fn replace_album_artists(
    conn: &Connection,
    album_id: &EntityId,
    credits: &[ResolvedCredit],
) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM album_artists WHERE album_id = ?1", [album_id])?;
    let mut stmt = conn.prepare_cached(
        "INSERT OR IGNORE INTO album_artists(album_id, artist_id, role, position) VALUES(?1, ?2, ?3, ?4)",
    )?;
    for (position, resolved) in credits.iter().enumerate() {
        stmt.execute(params![
            album_id,
            resolved.artist_id,
            resolved.credit.role.as_str(),
            position as i64,
        ])?;
    }
    if let Some(main) = credits.iter().find(|r| r.credit.role == CreditRole::Main) {
        conn.execute(
            "UPDATE albums SET artist_id = ?1 WHERE id = ?2 AND artist_id IS NOT ?1",
            params![main.artist_id, album_id],
        )?;
    }
    Ok(())
}

/// The main and featured artists an edited artist text credits, resolved to artist rows (main first), as a
/// scan of that text would split it. Never empty for a non-empty text.
pub fn resolve_edited_artist(
    conn: &Connection,
    artist_text: &str,
) -> Result<Vec<ResolvedCredit>, crate::jobs::JobError> {
    let ctx = CreditContext::load(conn)?;
    let credits: Vec<Credit> = track_credits(artist_text, "", &CreditTags::default(), &ctx)
        .into_iter()
        .filter(|c| matches!(c.role, CreditRole::Main | CreditRole::Featured))
        .collect();
    resolve_credits(conn, credits)
}

/// Rebuilds an album's artist list from album-artist text, as a scan would (split rules, never-split list,
/// compilation spellings), and points `albums.artist_id` at the first main artist. Used when an edit, not a
/// scan, sets the album artist.
pub fn relink_album_artists(
    conn: &Connection,
    album_id: &EntityId,
    album_artist_text: &str,
) -> Result<(), crate::jobs::JobError> {
    if !crate::table_exists(conn, "album_artists") {
        return Ok(());
    }
    let text = album_artist_text.trim();
    let text = if text.is_empty() {
        "Unknown Artist"
    } else {
        text
    };
    let ctx = CreditContext::load(conn)?;
    let resolved = resolve_credits(conn, album_credits(text, &CreditTags::default(), &ctx))?;
    replace_album_artists(conn, album_id, &resolved)?;
    Ok(())
}

// -- Combined artists left over from older scans ---------------------------------------------------

const ORPHAN_ARTIST_SQL: &str = "NOT EXISTS (SELECT 1 FROM tracks t WHERE t.artist_id = ar.id)
       AND NOT EXISTS (SELECT 1 FROM albums al WHERE al.artist_id = ar.id)
       AND NOT EXISTS (SELECT 1 FROM track_artists ta WHERE ta.artist_id = ar.id)
       AND NOT EXISTS (SELECT 1 FROM album_artists aa WHERE aa.artist_id = ar.id)";

/// True when the artist carries something a user made: a lock (edited metadata or a chosen photo), a
/// rating, a favourite, or a merge.
fn has_user_data_sql(conn: &Connection) -> String {
    let mut parts = vec!["ar.metadata_locked = 1".to_owned()];
    for (table, condition) in [
        ("artist_ratings", "SELECT 1 FROM artist_ratings r WHERE r.artist_id = ar.id"),
        (
            "subsonic_stars",
            "SELECT 1 FROM subsonic_stars s WHERE s.item_type = 'artist' AND s.item_id = CAST(ar.id AS TEXT)",
        ),
        ("artist_merges", "SELECT 1 FROM artist_merges m WHERE m.master_artist_id = ar.id"),
    ] {
        if crate::table_exists(conn, table) {
            parts.push(format!("EXISTS ({condition})"));
        }
    }
    format!("({})", parts.join(" OR "))
}

/// True when the rules split `name` into more than one artist.
pub fn is_combined_name(name: &str, ctx: &CreditContext) -> bool {
    split_artist_text(name, ctx).len() > 1
}

/// Deletes artists left with no tracks, albums or credits. Kept: locked artists, and combined names
/// ("A feat. B") that carry user data — those wait in the admin review list. Returns how many went.
pub fn prune_orphan_artists(conn: &Connection) -> rusqlite::Result<usize> {
    let has_links = crate::table_exists(conn, "track_artists");
    let orphan_sql = if has_links {
        ORPHAN_ARTIST_SQL
    } else {
        "NOT EXISTS (SELECT 1 FROM tracks t WHERE t.artist_id = ar.id)
         AND NOT EXISTS (SELECT 1 FROM albums al WHERE al.artist_id = ar.id)"
    };
    let user_data = if has_links {
        has_user_data_sql(conn)
    } else {
        "0".to_owned()
    };
    let sql = format!(
        "SELECT ar.id, ar.name, ar.metadata_locked, {user_data} FROM artists ar WHERE {orphan_sql}"
    );
    let rows: Vec<(EntityId, String, i64, bool)> = conn
        .prepare(&sql)?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    if rows.is_empty() {
        return Ok(0);
    }
    let ctx = CreditContext {
        rules: SplitRules::load(conn),
        ..CreditContext::default()
    };
    let mut removed = 0;
    for (id, name, locked, user_data) in rows {
        if locked == 1 || (user_data && is_combined_name(&name, &ctx)) {
            continue;
        }
        removed += conn.execute("DELETE FROM artists WHERE id = ?1", [&id])?;
    }
    Ok(removed)
}

/// One combined artist waiting for an admin decision.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CombinedArtistReview {
    /// The old artist row.
    pub id: String,
    /// Its name, e.g. "Calvin Harris feat. Rihanna".
    pub name: String,
    /// How the current rules read the name.
    pub credited_to: Vec<ReviewCredit>,
    /// Highest rating any user gave it.
    pub rating: Option<f64>,
    /// Some user starred (favourited) it.
    pub favourite: bool,
    /// Metadata or a photo was chosen for it.
    pub locked: bool,
    /// It is a merge master.
    pub merge_master: bool,
}

/// One artist a combined name splits into.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewCredit {
    /// Name.
    pub name: String,
    /// `main` or `featured`.
    pub role: CreditRole,
}

/// Combined artists with no tracks left that carry user data, for the admin review list.
pub fn list_combined_artist_review(
    conn: &Connection,
) -> rusqlite::Result<Vec<CombinedArtistReview>> {
    if !crate::table_exists(conn, "track_artists") {
        return Ok(Vec::new());
    }
    let rating_sql = if crate::table_exists(conn, "artist_ratings") {
        "(SELECT MAX(rating) FROM artist_ratings r WHERE r.artist_id = ar.id)"
    } else {
        "NULL"
    };
    let star_sql = if crate::table_exists(conn, "subsonic_stars") {
        "EXISTS (SELECT 1 FROM subsonic_stars s WHERE s.item_type = 'artist' AND s.item_id = CAST(ar.id AS TEXT))"
    } else {
        "0"
    };
    let merge_sql = if crate::table_exists(conn, "artist_merges") {
        "EXISTS (SELECT 1 FROM artist_merges m WHERE m.master_artist_id = ar.id)"
    } else {
        "0"
    };
    let sql = format!(
        "SELECT ar.id, ar.name, {rating_sql}, {star_sql}, ar.metadata_locked,
                {merge_sql},
                {user_data}
         FROM artists ar WHERE {ORPHAN_ARTIST_SQL} ORDER BY ar.name COLLATE NOCASE",
        user_data = has_user_data_sql(conn),
    );
    let ctx = CreditContext::load(conn)?;
    let rows = conn
        .prepare(&sql)?
        .query_map([], |row| {
            Ok((
                row.get::<_, EntityId>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<f64>>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, bool>(5)?,
                row.get::<_, bool>(6)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter(|row| row.6)
        .filter_map(|(id, name, rating, favourite, locked, merge_master, _)| {
            let split = split_artist_text(&name, &ctx);
            (split.len() > 1).then(|| CombinedArtistReview {
                id: id.to_string(),
                credited_to: split
                    .into_iter()
                    .map(|(name, role)| ReviewCredit { name, role })
                    .collect(),
                name,
                rating,
                favourite,
                locked: locked == 1,
                merge_master,
            })
        })
        .collect())
}

/// Outcome of a review action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewOutcome {
    /// Done.
    Done,
    /// No such artist, or it is not waiting for review.
    NotFound,
}

fn review_target(
    conn: &Connection,
    artist_id: &EntityId,
) -> rusqlite::Result<Option<CombinedArtistReview>> {
    Ok(list_combined_artist_review(conn)?
        .into_iter()
        .find(|item| item.id == artist_id.to_string()))
}

/// Splits a combined artist: its ratings and favourites move to the main artist where that artist has none
/// (never overwriting), its old name becomes an alias of the main artist, and the row is deleted.
pub fn split_combined_artist(
    conn: &Connection,
    artist_id: &EntityId,
) -> Result<ReviewOutcome, crate::jobs::JobError> {
    let Some(item) = review_target(conn, artist_id)? else {
        return Ok(ReviewOutcome::NotFound);
    };
    let Some(main) = item.credited_to.iter().find(|c| c.role == CreditRole::Main) else {
        return Ok(ReviewOutcome::NotFound);
    };
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let result = (|| -> Result<(), crate::jobs::JobError> {
        let target = crate::jobs::upsert_artist(conn, &main.name)?;
        if crate::table_exists(conn, "artist_ratings") {
            conn.execute(
                "INSERT OR IGNORE INTO artist_ratings(user_id, artist_id, rating, updated_at)
                 SELECT user_id, ?1, rating, datetime('now') FROM artist_ratings WHERE artist_id = ?2",
                params![target, artist_id],
            )?;
        }
        if crate::table_exists(conn, "subsonic_stars") {
            conn.execute(
                "INSERT OR IGNORE INTO subsonic_stars(user_id, item_type, item_id, starred_at)
                 SELECT user_id, 'artist', CAST(?1 AS TEXT), starred_at FROM subsonic_stars
                 WHERE item_type = 'artist' AND item_id = CAST(?2 AS TEXT)",
                params![target, artist_id],
            )?;
            conn.execute(
                "DELETE FROM subsonic_stars WHERE item_type = 'artist' AND item_id = CAST(?1 AS TEXT)",
                [artist_id],
            )?;
        }
        conn.execute("DELETE FROM artists WHERE id = ?1", [artist_id])?;
        conn.execute(
            "INSERT OR REPLACE INTO artist_name_aliases(alias_name_normalized, artist_id) VALUES(?1, ?2)",
            params![norm(&item.name), target],
        )?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            Ok(ReviewOutcome::Done)
        }
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK");
            Err(err)
        }
    }
}

/// Keeps a combined artist as one: its name joins the never-split list, so the next scan links its tracks
/// back to it.
pub fn keep_combined_artist(
    conn: &Connection,
    artist_id: &EntityId,
) -> rusqlite::Result<ReviewOutcome> {
    let Some(item) = review_target(conn, artist_id)? else {
        return Ok(ReviewOutcome::NotFound);
    };
    add_split_exception(conn, &item.name)?;
    Ok(ReviewOutcome::Done)
}

/// Adds a name to the never-split list.
pub fn add_split_exception(conn: &Connection, name: &str) -> rusqlite::Result<()> {
    let key = norm(name);
    if !key.is_empty() {
        if crate::column_exists(conn, "artist_split_exceptions", "name")? {
            conn.execute(
                "INSERT OR IGNORE INTO artist_split_exceptions(name_normalized, name) VALUES(?1, ?2)",
                params![key, name.trim()],
            )?;
        } else {
            conn.execute(
                "INSERT OR IGNORE INTO artist_split_exceptions(name_normalized) VALUES(?1)",
                [key],
            )?;
        }
    }
    Ok(())
}

/// Migration `2026-12-07-split-exception-names`: never-split names keep their spelling for Settings
/// (rows already listed show their lower-cased key until edited).
pub(crate) fn ensure_split_exception_names_schema(conn: &Connection) -> rusqlite::Result<()> {
    if crate::table_exists(conn, "artist_split_exceptions")
        && !crate::column_exists(conn, "artist_split_exceptions", "name")?
    {
        conn.execute_batch(
            "ALTER TABLE artist_split_exceptions ADD COLUMN name TEXT NOT NULL DEFAULT '';",
        )?;
    }
    Ok(())
}

// -- Merges ----------------------------------------------------------------------------------------

/// Moves `source`'s credit links to `master` during a merge, recording each move so an unmerge can put it
/// back. A link the master already has is dropped instead (and not recorded).
pub(crate) fn merge_credit_links(
    conn: &Connection,
    member_id: &str,
    source: &EntityId,
    master: &EntityId,
) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "artist_merge_credit_moves") {
        return Ok(());
    }
    let track_links: Vec<(String, String, String)> = conn
        .prepare(
            "SELECT CAST(track_id AS TEXT), role, sub_role FROM track_artists WHERE artist_id = ?1",
        )?
        .query_map([source], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (track_id, role, sub_role) in track_links {
        let moved = conn.execute(
            "UPDATE OR IGNORE track_artists SET artist_id = ?1
             WHERE track_id = ?2 AND role = ?3 AND sub_role = ?4 AND artist_id = ?5",
            params![master, track_id, role, sub_role, source],
        )?;
        if moved == 1 {
            conn.execute(
                "INSERT OR IGNORE INTO artist_merge_credit_moves(merge_member_id, entity_type, entity_id, role, sub_role)
                 VALUES(?1, 'track', ?2, ?3, ?4)",
                params![member_id, track_id, role, sub_role],
            )?;
        }
    }
    let album_links: Vec<(String, String)> = conn
        .prepare("SELECT CAST(album_id AS TEXT), role FROM album_artists WHERE artist_id = ?1")?
        .query_map([source], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (album_id, role) in album_links {
        let moved = conn.execute(
            "UPDATE OR IGNORE album_artists SET artist_id = ?1
             WHERE album_id = ?2 AND role = ?3 AND artist_id = ?4",
            params![master, album_id, role, source],
        )?;
        if moved == 1 {
            conn.execute(
                "INSERT OR IGNORE INTO artist_merge_credit_moves(merge_member_id, entity_type, entity_id, role, sub_role)
                 VALUES(?1, 'album', ?2, ?3, '')",
                params![member_id, album_id, role],
            )?;
        }
    }
    conn.execute("DELETE FROM track_artists WHERE artist_id = ?1", [source])?;
    conn.execute("DELETE FROM album_artists WHERE artist_id = ?1", [source])?;
    Ok(())
}

/// Puts a merge member's credit links back on its re-created artist row.
pub(crate) fn unmerge_credit_links(
    conn: &Connection,
    member_id: &str,
    master: &EntityId,
    restored: &EntityId,
) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "artist_merge_credit_moves") {
        return Ok(());
    }
    let moves: Vec<(String, String, String, String)> = conn
        .prepare(
            "SELECT entity_type, entity_id, role, sub_role FROM artist_merge_credit_moves
             WHERE merge_member_id = ?1",
        )?
        .query_map([member_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (entity_type, entity_id, role, sub_role) in moves {
        if entity_type == "track" {
            conn.execute(
                "UPDATE OR IGNORE track_artists SET artist_id = ?1
                 WHERE CAST(track_id AS TEXT) = ?2 AND role = ?3 AND sub_role = ?4 AND artist_id = ?5",
                params![restored, entity_id, role, sub_role, master],
            )?;
        } else {
            conn.execute(
                "UPDATE OR IGNORE album_artists SET artist_id = ?1
                 WHERE CAST(album_id AS TEXT) = ?2 AND role = ?3 AND artist_id = ?4",
                params![restored, entity_id, role, master],
            )?;
        }
    }
    conn.execute(
        "DELETE FROM artist_merge_credit_moves WHERE merge_member_id = ?1",
        [member_id],
    )?;
    Ok(())
}

/// SQL for a track's display artist: the credit as tagged, else the main artist's name. Expects the track
/// as `t` and its artist as `ar`.
pub const TRACK_ARTIST_DISPLAY_SQL: &str = "COALESCE(NULLIF(t.artist_credit, ''), ar.name)";

#[cfg(test)]
mod tests;
