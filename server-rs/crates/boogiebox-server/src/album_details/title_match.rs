//! Whether a MusicBrainz release group is the album a library holds: title forms and the credited artist.
//!
//! Library titles carry things MusicBrainz titles don't ("Disc 1", "Deluxe Edition", "Blank & Jones Pres.
//! So80s Vol. 2"), and the two sometimes order the same parts differently ("The Very Best Of Aerosmith:
//! Devil's Got A New Disguise"). Each title is reduced to a few keys; a release group fits when any key is
//! shared. Keys are letters and digits only, so spacing, apostrophes and dashes never matter.

use std::collections::HashSet;

use crate::providers::normalize_artist_name;

/// Words that, before "edition" or "version", mark a reissue of the same album.
const EDITION_WORDS: [&str; 8] = [
    "deluxe",
    "special",
    "expanded",
    "anniversary",
    "collectors",
    "limited",
    "bonus",
    "remastered",
];

/// An artist name as credits are compared: lower-case words, "&" read as "and", no leading "The"
/// ("Smashing Pumpkins" is "The Smashing Pumpkins").
pub(super) fn artist_key(name: &str) -> String {
    let words = normalize_artist_name(&name.replace('&', " and "));
    words
        .strip_prefix("the ")
        .map(str::to_owned)
        .unwrap_or(words)
}

/// Lower case, "&" read as "and", apostrophes dropped ("80's" and "80s" are one word).
fn prepared(title: &str) -> String {
    title
        .to_lowercase()
        .replace('&', " and ")
        .chars()
        .filter(|c| !matches!(c, '\'' | '\u{2019}' | '\u{2018}'))
        .collect()
}

fn is_disc_number(word: &str) -> bool {
    ["cd", "disc", "disk"].iter().any(|prefix| {
        word.strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The words a title part keeps once bracketed text, a release-word suffix ("- Remastered 2009"), volume
/// markers, a disc number, an edition, an "EP" and an "<artist> presents" prefix are gone.
fn part_words(part: &str, artist: &[&str]) -> Vec<String> {
    let mut words: Vec<String> = boogiebox_db::popularity::normalize_title(part)
        .split_whitespace()
        .map(|w| match w {
            "pres" | "presents" => "present".to_owned(),
            other => other.to_owned(),
        })
        .collect();
    // "Vol. 2" and "Volume One" read as "2" and "One".
    let mut i = 0;
    while i + 1 < words.len() {
        if matches!(words[i].as_str(), "vol" | "volume") {
            words.remove(i);
        } else {
            i += 1;
        }
    }
    loop {
        let n = words.len();
        let last = words.last().map(String::as_str).unwrap_or_default();
        let before = n
            .checked_sub(2)
            .map(|i| words[i].as_str())
            .unwrap_or_default();
        let drop = if is_disc_number(last) {
            1
        } else if before == "cd" || before == "disc" || before == "disk" {
            if last.chars().all(|c| c.is_ascii_digit()) {
                2
            } else {
                0
            }
        } else if matches!(last, "edition" | "version") && EDITION_WORDS.contains(&before) {
            2
        } else if matches!(last, "deluxe" | "remastered") {
            1
        } else {
            0
        };
        if drop == 0 || drop >= n {
            break;
        }
        words.truncate(n - drop);
    }
    // "Rainmaker Ep" is "Rainmaker"; "Ep" alone stays.
    if words.len() > 1 && words.last().is_some_and(|w| w == "ep") {
        words.pop();
    } else if words.len() > 2 && words[words.len() - 2..] == ["e", "p"] {
        words.truncate(words.len() - 2);
    }
    // "Blank & Jones Pres. So80s 2" is "So80s 2".
    if !artist.is_empty() {
        let start = usize::from(words.first().is_some_and(|w| w == "the"));
        let end = start + artist.len();
        if words.len() > end + 1
            && words[start..end].iter().zip(artist).all(|(w, a)| w == a)
            && words[end] == "present"
        {
            words.drain(..=end);
        }
    }
    words
}

/// The keys `title` can be matched by. `artist` is the album's artist (for an "<artist> presents" prefix).
pub(super) fn title_keys(title: &str, artist: &str) -> HashSet<String> {
    let text = prepared(title);
    let artist = artist_key(artist);
    let artist: Vec<&str> = artist.split_whitespace().collect();
    let mut keys = HashSet::new();
    keys.insert(part_words(&text, &artist).concat());
    // Bracketed words kept: "Who Needs Love Like That" is "Who Needs Love (Like That)".
    keys.insert(normalize_artist_name(&text).replace(' ', ""));
    let parts: Vec<String> = text
        .split(':')
        .map(|p| part_words(p, &artist).concat())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() >= 2 {
        // The same parts in another order.
        let mut sorted = parts.clone();
        sorted.sort();
        keys.insert(sorted.join("|"));
        // "Up From the Catacombs: The Best of Jane's Addiction" is "Up From The Catacombs".
        let rest = parts[1..].concat();
        if rest.contains("bestof") || rest.contains("greatesthits") {
            keys.insert(parts[0].clone());
        }
    }
    keys.remove("");
    keys
}

/// The types to prefer, in order, when several release groups fit and disagree on the type: the album's track
/// count decides (a single often shares its album's title); a title ending in "EP" asks for an EP.
pub(super) fn type_for_tracks(title: &str, track_count: i64) -> [&'static str; 2] {
    let words = normalize_artist_name(title);
    if words.ends_with(" ep") || words.ends_with(" e p") {
        ["ep", "single"]
    } else if track_count >= 7 {
        ["album", "compilation"]
    } else if track_count <= 3 {
        ["single", "ep"]
    } else {
        ["ep", "single"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(local: &str, artist: &str, mb: &str) -> bool {
        !title_keys(local, artist).is_disjoint(&title_keys(mb, artist))
    }

    #[test]
    fn library_title_forms_match_the_musicbrainz_title() {
        for (local, artist, mb) in [
            (
                "Past, Present & Future Disc 1",
                "Rob Zombie",
                "Past, Present & Future",
            ),
            ("Greatest Hits Disc 1", "Smashing Pumpkins", "Greatest Hits"),
            ("Gold Cd2", "ABBA", "Gold"),
            ("Greatest Hits-Deluxe Edition", "Dido", "Greatest Hits"),
            ("The Circus (Special Edition)", "Erasure", "The Circus"),
            (
                "Edge Of The 80's - 1980-1981",
                "Various Artists",
                "Edge of the 80s: 1980–1981",
            ),
            ("Singles Of The 90's", "Ace Of Base", "Singles of the 90s"),
            (
                "Who Needs Love Like That",
                "Erasure",
                "Who Needs Love (Like That)",
            ),
            (
                "Justified And Ancient (Stand By The Jams)",
                "The KLF",
                "Justified & Ancient",
            ),
            (
                "Blank & Jones Pres. So80S (So Eighties) Vol. 2",
                "Blank & Jones",
                "Blank & Jones Present So80s (SoEighties) 2",
            ),
            (
                "So80S 8",
                "Blank & Jones",
                "Blank & Jones Present So80s (SoEighties) 8",
            ),
            (
                "The Very Best Of Aerosmith: Devil's Got A New Disguise",
                "Aerosmith",
                "Devil’s Got a New Disguise: The Very Best of Aerosmith",
            ),
            (
                "Up From The Catacombs",
                "Jane's Addiction",
                "Up From the Catacombs: The Best of Jane’s Addiction",
            ),
            ("Lifeforms Ep", "The Future Sound Of London", "Lifeforms"),
        ] {
            assert!(same(local, artist, mb), "{local} / {mb}");
        }
    }

    #[test]
    fn different_albums_stay_apart() {
        for (local, artist, mb) in [
            (
                "Blank & Jones Pres. So80S Vol. 1",
                "Blank & Jones",
                "Blank & Jones Present So80s 2",
            ),
            (
                "Sounds Of The Eighties: 1980-1981",
                "Various Artists",
                "Sounds of the Eighties: 1981",
            ),
            ("Greatest Hits 2", "Dido", "Greatest Hits"),
            (
                "Paper Monsters Instrumental",
                "Dave Gahan",
                "Paper Monsters",
            ),
            (
                "We Have Explosive 2021",
                "The Future Sound Of London",
                "We Have Explosive",
            ),
            (
                "Edge Of The 80's - Heart Of The 80's",
                "Various Artists",
                "Edge of the 80s: Early 80s",
            ),
        ] {
            assert!(!same(local, artist, mb), "{local} / {mb}");
        }
        assert!(
            !title_keys("(Live)", "X").is_empty(),
            "an all-brackets title still has a key"
        );
    }

    #[test]
    fn artist_names_compare_without_the_and_ampersands() {
        assert_eq!(
            artist_key("The Smashing Pumpkins"),
            artist_key("Smashing Pumpkins")
        );
        assert_eq!(
            artist_key("Echo & The Bunnymen"),
            artist_key("Echo and the Bunnymen")
        );
        assert_eq!(artist_key("The The"), "the");
    }

    #[test]
    fn the_track_count_picks_the_type() {
        assert_eq!(
            type_for_tracks("Ultraviolence", 14),
            ["album", "compilation"]
        );
        assert_eq!(type_for_tracks("Skyfall", 2), ["single", "ep"]);
        assert_eq!(type_for_tracks("Busy Child", 4), ["ep", "single"]);
        assert_eq!(type_for_tracks("Lifeforms Ep", 7), ["ep", "single"]);
    }
}
