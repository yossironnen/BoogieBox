//! Reads multi-artist credits from a file's tags: artist lists (`ARTISTS`, multi-value `ARTIST`/`TPE1`),
//! album-artist lists, MusicBrainz artist ids, and role tags (composer, remixer, conductor, producer,
//! performer). `boogiebox_db::credits` turns them into linked artists.

use crate::tag_bag::TagBag;
use boogiebox_db::credits::{CreditRole, CreditTags, RoleTag};

const ARTIST_LISTS: &[&str] = &["ARTISTS", "TXXX:ARTISTS", "----:COM.APPLE.ITUNES:ARTISTS"];
const ALBUM_ARTIST_LISTS: &[&str] = &[
    "ALBUMARTISTS",
    "TXXX:ALBUMARTISTS",
    "TXXX:ALBUM ARTISTS",
    "----:COM.APPLE.ITUNES:ALBUMARTISTS",
];
/// Single-artist fields that some taggers fill with one value per artist.
const MULTI_ARTIST: &[&str] = &["ARTIST", "TPE1"];
const MULTI_ALBUM_ARTIST: &[&str] = &["ALBUMARTIST", "ALBUM ARTIST", "TPE2"];

const ROLE_TAGS: &[(CreditRole, &[&str])] = &[
    (
        CreditRole::Composer,
        &["COMPOSER", "TCOM", "----:COM.APPLE.ITUNES:COMPOSER"],
    ),
    (
        CreditRole::Remixer,
        &[
            "REMIXER",
            "MIXARTIST",
            "TPE4",
            "TXXX:REMIXER",
            "----:COM.APPLE.ITUNES:REMIXER",
        ],
    ),
    (
        CreditRole::Conductor,
        &["CONDUCTOR", "TPE3", "----:COM.APPLE.ITUNES:CONDUCTOR"],
    ),
    (
        CreditRole::Producer,
        &[
            "PRODUCER",
            "TXXX:PRODUCER",
            "----:COM.APPLE.ITUNES:PRODUCER",
        ],
    ),
];

fn first_list(bag: &TagBag, keys: &[&str]) -> Vec<String> {
    keys.iter()
        .map(|key| bag.all(key))
        .find(|values| !values.is_empty())
        .map(<[String]>::to_vec)
        .unwrap_or_default()
}

/// A single-artist field holding two or more values (ID3v2.4 `TPE1` with NUL separators, repeated Vorbis
/// `ARTIST`), else empty.
fn multi_value(bag: &TagBag, keys: &[&str]) -> Vec<String> {
    keys.iter()
        .map(|key| bag.all(key))
        .find(|values| values.len() > 1)
        .map(<[String]>::to_vec)
        .unwrap_or_default()
}

/// The artist text to show for a field the file splits into several values: "A, B". `None` when the field
/// holds a single value (the scanner's own text is used then).
pub fn joined_artist_text(bag: &TagBag, album_artist: bool) -> Option<String> {
    let values = multi_value(
        bag,
        if album_artist {
            MULTI_ALBUM_ARTIST
        } else {
            MULTI_ARTIST
        },
    );
    (!values.is_empty()).then(|| values.join(", "))
}

/// Credit sources from one file's tags. `composer_text` is the scanner's composer (MP4 `©wrt` isn't in the
/// bag); `has_album_artist` is false when the album artist fell back to the track artist.
pub fn credit_tags(
    bag: &TagBag,
    composer_text: Option<&str>,
    has_album_artist: bool,
) -> CreditTags {
    let mut artists = first_list(bag, ARTIST_LISTS);
    let multi_artists = multi_value(bag, MULTI_ARTIST);
    if artists.is_empty() {
        artists = multi_artists.clone();
    }
    let mut album_artists = first_list(bag, ALBUM_ARTIST_LISTS);
    if album_artists.is_empty() {
        album_artists = multi_value(bag, MULTI_ALBUM_ARTIST);
    }
    // No album artist at all: an album by "A, B" (one value per artist) is by both of them.
    if album_artists.is_empty() && !has_album_artist {
        album_artists = multi_artists;
    }
    let mut roles = Vec::new();
    for (role, keys) in ROLE_TAGS {
        for key in *keys {
            for value in bag.all(key) {
                roles.push(RoleTag {
                    role: *role,
                    value: value.clone(),
                    sub_role: None,
                });
            }
        }
    }
    if !roles.iter().any(|r| r.role == CreditRole::Composer) {
        if let Some(text) = composer_text.map(str::trim).filter(|t| !t.is_empty()) {
            roles.push(RoleTag {
                role: CreditRole::Composer,
                value: text.to_owned(),
                sub_role: None,
            });
        }
    }
    // ID3v2.4 TIPL and TMCL hold (role, name) pairs as alternating values.
    for pair in bag.all("TIPL").chunks(2) {
        if let [involvement, name] = pair {
            if involvement.trim().eq_ignore_ascii_case("producer") {
                roles.push(RoleTag {
                    role: CreditRole::Producer,
                    value: name.clone(),
                    sub_role: None,
                });
            }
        }
    }
    for pair in bag.all("TMCL").chunks(2) {
        if let [instrument, name] = pair {
            roles.push(RoleTag {
                role: CreditRole::Performer,
                value: name.clone(),
                sub_role: Some(instrument.trim().to_lowercase()),
            });
        }
    }
    // Vorbis PERFORMER=Name (instrument). A bare name is an old-style artist field, not a performer credit.
    for value in bag.all("PERFORMER") {
        if let Some((name, rest)) = value
            .trim_end()
            .strip_suffix(')')
            .and_then(|v| v.rsplit_once('('))
        {
            if !name.trim().is_empty() && !rest.trim().is_empty() {
                roles.push(RoleTag {
                    role: CreditRole::Performer,
                    value: name.trim().to_owned(),
                    sub_role: Some(rest.trim().to_lowercase()),
                });
            }
        }
    }
    CreditTags {
        artists,
        artist_mbids: crate::tag_bag::artist_mbids(bag),
        album_artists,
        album_artist_mbids: crate::tag_bag::album_artist_mbids(bag),
        roles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bag(pairs: &[(&str, &str)]) -> TagBag {
        let mut bag = TagBag::default();
        for (key, value) in pairs {
            bag.push(key, value);
        }
        bag
    }

    #[test]
    fn artists_tag_wins_over_a_multi_value_artist_field() {
        let tags = credit_tags(
            &bag(&[
                ("ARTIST", "A feat. B"),
                ("ARTISTS", "A"),
                ("ARTISTS", "B"),
                ("TXXX:ARTISTS", "ignored"),
            ]),
            None,
            true,
        );
        assert_eq!(tags.artists, vec!["A", "B"]);
        assert!(tags.album_artists.is_empty());
    }

    #[test]
    fn id3v24_multi_value_tpe1_lists_the_artists_and_owns_an_untagged_album() {
        let b = bag(&[("TPE1", "A"), ("TPE1", "B")]);
        let tags = credit_tags(&b, None, false);
        assert_eq!(tags.artists, vec!["A", "B"]);
        assert_eq!(tags.album_artists, vec!["A", "B"]);
        assert_eq!(joined_artist_text(&b, false).as_deref(), Some("A, B"));
        assert_eq!(joined_artist_text(&bag(&[("TPE1", "A")]), false), None);
        // With its own album artist, the album isn't given the track's artists.
        assert!(credit_tags(&b, None, true).album_artists.is_empty());
    }

    #[test]
    fn role_tags_pairs_and_performer_instruments() {
        let tags = credit_tags(
            &bag(&[
                ("TCOM", "X"),
                ("TPE4", "Remixer One"),
                ("TPE3", "Conductor One"),
                ("TIPL", "producer"),
                ("TIPL", "Prod One"),
                ("TIPL", "engineer"),
                ("TIPL", "Eng One"),
                ("TMCL", "Guitar"),
                ("TMCL", "Nile Rodgers"),
                ("PERFORMER", "Someone (Bass)"),
                ("PERFORMER", "Old Style Artist"),
            ]),
            Some("ignored because TCOM exists"),
            true,
        );
        let got: Vec<_> = tags
            .roles
            .iter()
            .map(|r| (r.role, r.value.as_str(), r.sub_role.as_deref()))
            .collect();
        assert_eq!(
            got,
            vec![
                (CreditRole::Composer, "X", None),
                (CreditRole::Remixer, "Remixer One", None),
                (CreditRole::Conductor, "Conductor One", None),
                (CreditRole::Producer, "Prod One", None),
                (CreditRole::Performer, "Nile Rodgers", Some("guitar")),
                (CreditRole::Performer, "Someone", Some("bass")),
            ]
        );
    }

    #[test]
    fn mp4_composer_text_is_used_when_the_bag_has_none() {
        let tags = credit_tags(&TagBag::default(), Some("Writer"), true);
        assert_eq!(tags.roles.len(), 1);
        assert_eq!(tags.roles[0].value, "Writer");
    }

    #[test]
    fn musicbrainz_artist_ids_keep_their_order() {
        let a = "b7ffd2af-418f-4be2-bdd1-22f8b48613da";
        let b = "0383dadf-2a4e-4d10-a46a-e9e041da8eb3";
        let tags = credit_tags(
            &bag(&[("MUSICBRAINZ_ARTISTID", a), ("MUSICBRAINZ_ARTISTID", b)]),
            None,
            true,
        );
        assert_eq!(tags.artist_mbids, vec![a, b]);
    }
}
