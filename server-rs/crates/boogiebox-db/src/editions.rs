//! Album editions (ADR-0013, ADR-0014, plan `wip/album-editions-plan.md`). Each track keeps its own release
//! id, version tag and original year (D0); the album match key finds spelling variants of one album, and every
//! scan merges them (D1); an admin report shows what the scanner would split, merge and group, and which tracks
//! have duplicate copies.

use rusqlite::Connection;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// Edition tags a file carries besides its MusicBrainz ids.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditionTags {
    /// Album version or release comment ("2010 Deluxe", "Remastered").
    pub version: Option<String>,
    /// Original release year (`ORIGINALDATE`, `TDOR`, `ORIGINALYEAR`, `TORY`).
    pub original_year: Option<i64>,
}

/// A year from the start of a date tag ("1984", "1984-06-11"); junk and pre-recording years give `None`.
pub fn year_from_date(value: &str) -> Option<i64> {
    let digits: String = value
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    if digits.len() < 4 {
        return None;
    }
    digits[..4]
        .parse::<i64>()
        .ok()
        .filter(|y| (1860..=2999).contains(y))
}

fn normalize(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// A track title as copies compare it: normalised, with accents folded ("Kühnle" = "Kuhnle"). Album keys keep
/// accents (E9); only copy titles fold them, since one file's tags often drop them.
fn copy_title_key(text: &str) -> String {
    normalize(
        &text
            .nfd()
            .filter(|c| !is_combining_mark(*c))
            .collect::<String>(),
    )
}

/// Text as copies compare it (lower case, punctuation as spaces, accents folded); "sounds like" compares song
/// titles and artist names the same way.
pub fn folded(text: &str) -> String {
    copy_title_key(text)
}

/// A song's title without version suffixes, folded: "Phose (Original Mix)", "Phose [Remastered]" and
/// "Phose - Radio Edit" are all "phose". Brackets the title starts with belong to it: "(I've Had) The Time"; a title that is
/// only brackets has no key.
pub fn title_key(title: &str) -> String {
    let title = title.trim_start();
    let from = if title.starts_with(['(', '[']) {
        match title.find([')', ']']) {
            Some(close) if !title[close + 1..].trim().is_empty() => close + 1,
            _ => return String::new(),
        }
    } else {
        0
    };
    let rest = &title[from..];
    let cut = rest
        .find(['(', '['])
        .into_iter()
        .chain(rest.find(" - "))
        .min()
        .map_or(title.len(), |at| from + at);
    folded(&title[..cut])
}

/// What makes two same-titled albums different releases (decision E1): the MusicBrainz release id, else the
/// version tag, else nothing.
pub fn edition_key(release_id: Option<&str>, version: Option<&str>) -> String {
    if let Some(id) = release_id.map(str::trim).filter(|id| !id.is_empty()) {
        return format!("mb:{}", id.to_ascii_lowercase());
    }
    match version.map(normalize).filter(|v| !v.is_empty()) {
        Some(v) => format!("v:{v}"),
        None => String::new(),
    }
}

/// Words that mark a bracketed title part as an edition rather than part of the name (decision E3).
const EDITION_WORDS: &[&str] = &[
    "deluxe",
    "expanded",
    "remaster",
    "remastered",
    "anniversary",
    "edition",
    "version",
    "bonus",
    "reissue",
    "collector",
    "collectors",
    "special",
    "legacy",
    "mono",
    "stereo",
];

/// Mix words mark an edition only with a year ("2019 Remix"): "(Paige Remix)" is a different release.
const MIX_WORDS: &[&str] = &["remix", "remixed", "mix"];

fn is_year(word: &str) -> bool {
    word.len() == 4 && word.parse::<u16>().is_ok_and(|y| (1900..2100).contains(&y))
}

fn is_edition_part(part: &str) -> bool {
    let words = normalize(part);
    let words: Vec<&str> = words.split(' ').collect();
    if words.contains(&"live") {
        return false;
    }
    words.iter().any(|w| EDITION_WORDS.contains(w))
        || (words.iter().any(|w| MIX_WORDS.contains(w)) && words.iter().any(|w| is_year(w)))
}

/// A title without its edition parts, and those parts as a label: "Album (2010 Deluxe) [Remastered]" →
/// ("Album", Some("2010 Deluxe · Remastered")). Bracketed or parenthesised parts, and a part after " - ",
/// count only when they hold an edition word and not "Live".
pub fn strip_edition_words(title: &str) -> (String, Option<String>) {
    let mut base = String::with_capacity(title.len());
    let mut labels: Vec<String> = Vec::new();
    let mut chars = title.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let close = match c {
            '(' => Some(')'),
            '[' => Some(']'),
            _ => None,
        };
        if let Some(close) = close {
            if let Some(end) = title[i + 1..].find(close) {
                let inner = &title[i + 1..i + 1 + end];
                if is_edition_part(inner) {
                    labels.push(inner.trim().to_owned());
                    let skip_to = i + 1 + end + close.len_utf8();
                    while chars.peek().is_some_and(|(j, _)| *j < skip_to) {
                        chars.next();
                    }
                    continue;
                }
            }
        }
        base.push(c);
    }
    let mut base = base.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(at) = base.rfind(" - ") {
        let tail = base[at + 3..].to_owned();
        if is_edition_part(&tail) {
            labels.push(tail.trim().to_owned());
            base.truncate(at);
        }
    }
    let base = base.trim().to_owned();
    let label = (!labels.is_empty()).then(|| labels.join(" · "));
    if base.is_empty() {
        (title.trim().to_owned(), label)
    } else {
        (base, label)
    }
}

/// Which albums are versions of each other (decision E3): the release group, else the album artist and the
/// title without edition words.
pub fn edition_group(release_group: Option<&str>, album_artist: &str, title: &str) -> String {
    if let Some(rg) = release_group.map(str::trim).filter(|rg| !rg.is_empty()) {
        return format!("rg:{}", rg.to_ascii_lowercase());
    }
    let (base, _) = strip_edition_words(title);
    format!("t:{}", match_key(album_artist, &base))
}

/// One part of a match key: normalised, or lower-cased as is when it holds no letter or digit.
fn match_part(text: &str) -> String {
    let normalized = normalize(text);
    if normalized.is_empty() {
        text.trim().to_lowercase()
    } else {
        normalized
    }
}

/// Which album rows are one album spelled differently (decision E9): the album artist, with compilation
/// spellings collapsed ("VA", "Various"), and the title, both ignoring case, punctuation and separators
/// ("A & B" = "A, B" = "A + B", "Vol. 5" = "Vol 5"). Edition words stay: "(Deluxe)" is another album.
pub fn match_key(album_artist: &str, title: &str) -> String {
    let artist = crate::jobs::canonical_compilation_artist_name(album_artist)
        .unwrap_or_else(|| album_artist.to_owned());
    format!("{}|{}", match_part(&artist), match_part(title))
}

/// Decision E10: the row a merge keeps among rows that can merge — the most tracks, then the oldest id (ids
/// are time-ordered). `None` when fewer than two rows can merge.
pub(crate) fn pick_survivor<T>(
    rows: &[T],
    track_count: impl Fn(&T) -> i64,
    id: impl Fn(&T) -> String,
) -> Option<usize> {
    if rows.len() < 2 {
        return None;
    }
    (0..rows.len()).max_by_key(|&i| (track_count(&rows[i]), std::cmp::Reverse(id(&rows[i]))))
}

/// Migration `2026-12-08-track-edition-tags`: tracks keep their own release id, version tag and original year.
pub(crate) fn ensure_track_edition_tags_schema(conn: &Connection) -> rusqlite::Result<()> {
    if !crate::table_exists(conn, "tracks") {
        return Ok(());
    }
    for (column, kind) in [
        ("musicbrainz_release_id", "TEXT"),
        ("album_version", "TEXT"),
        ("original_year", "INTEGER"),
    ] {
        if !crate::column_exists(conn, "tracks", column)? {
            conn.execute_batch(&format!("ALTER TABLE tracks ADD COLUMN {column} {kind};"))?;
        }
    }
    Ok(())
}

mod copies;
mod merge;
mod report;
mod split;
mod versions;
pub(crate) use copies::ensure_track_copy_of_schema;
pub use copies::{folder_of, refresh_track_copies};
pub use merge::*;
pub use report::*;
pub use split::split_tagged_editions;
pub(crate) use split::{ensure_album_edition_key_schema, pick_edition_row};
pub(crate) use versions::ensure_album_version_pins_schema;
pub use versions::{
    album_versions, set_version_pin, versions_index, AlbumVersion, AlbumVersions, VersionInfo,
};

#[cfg(test)]
mod tests;
