use super::*;
use crate::jobs::{self, CreateLibraryInput, ScannedTrackInput};
use crate::music::EntityId;
use std::time::SystemTime;

#[test]
fn edition_words_come_off_the_title_but_live_and_name_parts_stay() {
    let cases = [
        (
            "Welcome To The Pleasuredome (2010 Deluxe)",
            "Welcome To The Pleasuredome",
            Some("2010 Deluxe"),
        ),
        (
            "The Innocents (Remastered)",
            "The Innocents",
            Some("Remastered"),
        ),
        (
            "Forever Young (Super Deluxe) [Remaster]",
            "Forever Young",
            Some("Super Deluxe · Remaster"),
        ),
        ("Abbey Road - 2019 Remix", "Abbey Road", Some("2019 Remix")),
        ("Let It Be (2009 Mix)", "Let It Be", Some("2009 Mix")),
        ("Arrival (Paige Remix)", "Arrival (Paige Remix)", None),
        (
            "Bones (Gheist 20Yrs Svt Remix)",
            "Bones (Gheist 20Yrs Svt Remix)",
            None,
        ),
        ("Alive (Live Edition)", "Alive (Live Edition)", None),
        ("Get Lucky (Remixes)", "Get Lucky (Remixes)", None),
        (
            "Music for the Masses (Original Soundtrack)",
            "Music for the Masses (Original Soundtrack)",
            None,
        ),
        (
            "(Deluxe Edition)",
            "(Deluxe Edition)",
            Some("Deluxe Edition"),
        ),
    ];
    for (title, base, label) in cases {
        let (got_base, got_label) = strip_edition_words(title);
        assert_eq!(got_base, base, "{title}");
        assert_eq!(got_label.as_deref(), label, "{title}");
    }
}

#[test]
fn keys_prefer_the_release_id_then_the_version_tag() {
    assert_eq!(edition_key(Some("ABC-1"), Some("Deluxe")), "mb:abc-1");
    assert_eq!(edition_key(None, Some(" 2010 Deluxe! ")), "v:2010 deluxe");
    assert_eq!(edition_key(Some(" "), None), "");
    assert_eq!(edition_group(Some("RG"), "A", "X"), "rg:rg");
    assert_eq!(
        edition_group(
            None,
            "Frankie Goes To Hollywood",
            "Welcome To The Pleasuredome [Remastered]"
        ),
        edition_group(
            None,
            "frankie goes to hollywood",
            "Welcome to the Pleasuredome"
        )
    );
    assert_eq!(year_from_date("1984-10-29"), Some(1984));
    assert_eq!(year_from_date("84"), None);
    assert_eq!(year_from_date("0000"), None);
}

fn fixture() -> (Connection, EntityId) {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("editions-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    let conn = crate::init_db(&dir).unwrap().connection;
    let library = jobs::create_library(
        &conn,
        CreateLibraryInput {
            folders: vec![dir.join("music").to_string_lossy().into_owned()],
            name: Some("Lib".into()),
            library_type: None,
            scanner_profile: None,
            metadata_mode: None,
        },
    )
    .unwrap();
    (conn, library.id)
}

fn track(
    lib: &EntityId,
    path: &str,
    album: &str,
    release: Option<&str>,
    version: Option<&str>,
    year: i64,
) -> ScannedTrackInput {
    ScannedTrackInput {
        library_id: lib.clone(),
        file_path: path.into(),
        file_name: "x.flac".into(),
        file_size: 1,
        format: "flac".into(),
        title: format!("Song {path}"),
        artist: "The Beatles".into(),
        album: album.into(),
        album_artist: "The Beatles".into(),
        genre: String::new(),
        composer: String::new(),
        track_number: Some(1),
        disc_number: None,
        year: Some(year),
        comment: None,
        bpm: None,
        duration: 100.0,
        bitrate: None,
        sample_rate: None,
        channels: None,
        bits_per_sample: None,
        loudness: None,
        musicbrainz: jobs::MusicBrainzIds {
            release: release.map(str::to_owned),
            ..Default::default()
        },
        credits: Default::default(),
        edition: EditionTags {
            version: version.map(str::to_owned),
            original_year: Some(1969),
        },
    }
}

#[test]
fn the_scan_stores_edition_tags_and_the_report_lists_splits_and_groups_without_changing_albums() {
    let (conn, lib) = fixture();
    let a = "11111111-1111-1111-1111-111111111111";
    let b = "22222222-2222-2222-2222-222222222222";
    for (path, release, version, year) in [
        ("/1", Some(a), None, 1987),
        ("/2", Some(a), None, 1987),
        ("/3", Some(b), Some("2019 Remix"), 2019),
        ("/4", None, None, 1987),
    ] {
        jobs::upsert_scanned_track(
            &conn,
            &track(&lib, path, "Abbey Road", release, version, year),
        )
        .unwrap();
    }
    jobs::upsert_scanned_track(
        &conn,
        &track(&lib, "/5", "Abbey Road (Super Deluxe)", None, None, 2019),
    )
    .unwrap();
    let albums_before: i64 = conn
        .query_row("SELECT COUNT(*) FROM albums", [], |r| r.get(0))
        .unwrap();

    let stored: (Option<String>, Option<String>, Option<i64>) = conn
        .query_row(
            "SELECT musicbrainz_release_id, album_version, original_year FROM tracks WHERE file_path = '/3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        stored,
        (Some(b.into()), Some("2019 Remix".into()), Some(1969))
    );

    let report = preview(&conn).unwrap();
    assert_eq!(report.tracks_total, 5);
    assert_eq!(report.tracks_with_release_id, 3);
    assert_eq!(report.tracks_with_version, 1);
    assert_eq!(report.splits.len(), 1);
    let split = &report.splits[0];
    assert_eq!(split.title, "Abbey Road");
    assert_eq!(split.untagged_tracks, 1);
    let editions: Vec<(&str, i64)> = split
        .editions
        .iter()
        .map(|e| (e.label.as_str(), e.track_count))
        .collect();
    assert_eq!(editions, vec![("1987", 2), ("2019 Remix", 1)]);

    assert_eq!(report.groups.len(), 1);
    let titles: Vec<&str> = report.groups[0]
        .albums
        .iter()
        .map(|a| a.title.as_str())
        .collect();
    assert_eq!(titles, vec!["Abbey Road", "Abbey Road (Super Deluxe)"]);
    assert_eq!(
        report.groups[0].albums[1].label.as_deref(),
        Some("Super Deluxe")
    );

    let albums_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM albums", [], |r| r.get(0))
        .unwrap();
    assert_eq!(albums_before, albums_after, "the report changes nothing");
}

#[test]
fn the_match_key_ignores_case_punctuation_and_separators_but_keeps_edition_words() {
    let same = [
        (("Madben & Kosme", "Escape"), ("Madben, Kosme", "escape")),
        (
            ("Bryan Ferry & Roxy Music", "The Platinum Collection"),
            ("Bryan Ferry + Roxy Music", "The Platinum Collection"),
        ),
        (
            ("Michael A", "Fantasy, Vol 5"),
            ("Michael A", "Fantasy, Vol. 5"),
        ),
        (
            ("VA", "Platipus - Archive 12"),
            ("Various Artists", "Platipus Archive 12"),
        ),
        (("Sébastien Léger", "X"), ("sébastien léger", "x")),
    ];
    for ((a_artist, a_title), (b_artist, b_title)) in same {
        assert_eq!(match_key(a_artist, a_title), match_key(b_artist, b_title));
    }
    assert_ne!(match_key("A", "Album"), match_key("A", "Album (Deluxe)"));
    assert_ne!(match_key("Sébastien", "X"), match_key("Sebastien", "X"));
    assert_eq!(match_key("A", "..."), "a|...");
}

struct Song<'a> {
    path: &'a str,
    album: &'a str,
    album_artist: &'a str,
    number: i64,
    title: &'a str,
    duration: f64,
    format: &'a str,
}

fn add(conn: &Connection, lib: &EntityId, song: Song) {
    let mut input = track(lib, song.path, song.album, None, None, 2024);
    input.album_artist = song.album_artist.into();
    input.artist = song.album_artist.into();
    input.track_number = Some(song.number);
    input.title = song.title.into();
    input.duration = song.duration;
    input.format = song.format.into();
    input.bits_per_sample = (song.format == "FLAC").then_some(16);
    input.bitrate = (song.format == "MP3").then_some(320);
    jobs::upsert_scanned_track(conn, &input).unwrap();
}

/// A second album row for one spelling, as scans before D1b made them: the tracks under `folder` move into it.
fn split_off(conn: &Connection, title: &str, album_artist: &str, folder: &str) -> EntityId {
    let id = EntityId::Str(uuid::Uuid::now_v7().to_string());
    let pattern = format!("{folder}%");
    conn.execute(
        "INSERT INTO albums(id, title, album_artist, artist_id)
         SELECT ?1, ?2, ?3, al.artist_id FROM tracks t JOIN albums al ON al.id = t.album_id
         WHERE t.file_path LIKE ?4 LIMIT 1",
        rusqlite::params![id, title, album_artist, pattern],
    )
    .unwrap();
    conn.execute(
        "UPDATE tracks SET album_id = ?1 WHERE file_path LIKE ?2",
        rusqlite::params![id, pattern],
    )
    .unwrap();
    id
}

/// Title, album artist, tracks, survivor, locked.
type MergeRow<'a> = (&'a str, &'a str, i64, bool, bool);
/// Album title, track number, (format, folder, preferred) per copy.
type CopyRow<'a> = (&'a str, i64, Vec<(&'a str, &'a str, bool)>);

#[test]
fn the_report_lists_merges_and_copies_and_groups_albums_as_they_will_be_after_the_merge() {
    let (conn, lib) = fixture();
    let songs = [
        // One release in two spellings, FLAC in one folder and MP3 in another: merge + two copies.
        (
            "/a/1.flac",
            "Fantasy, Vol 5",
            "Michael A",
            1,
            "Intro",
            100.0,
            "FLAC",
        ),
        (
            "/a/2.flac",
            "Fantasy, Vol 5",
            "Michael A",
            2,
            "Deep",
            300.0,
            "FLAC",
        ),
        (
            "/a/3.flac",
            "Fantasy, Vol 5",
            "Michael A",
            3,
            "Fantasy (Julieta Kühnle Remix)",
            200.0,
            "FLAC",
        ),
        (
            "/b/1.mp3",
            "Fantasy, Vol. 5",
            "Michael A",
            1,
            "Intro",
            100.4,
            "MP3",
        ),
        (
            "/b/2.mp3",
            "Fantasy, Vol. 5",
            "Michael A",
            2,
            "Deep",
            301.5,
            "MP3",
        ),
        // One copy's tags dropped the accent: still a copy.
        (
            "/b/3.mp3",
            "Fantasy, Vol. 5",
            "Michael A",
            3,
            "Fantasy (Julieta Kuhnle Remix)",
            200.5,
            "MP3",
        ),
        // Album artist spelled two ways: the row with more tracks survives.
        (
            "/c/1.flac",
            "Escape",
            "Madben, Kosme",
            1,
            "Escape",
            400.0,
            "FLAC",
        ),
        (
            "/d/1.flac",
            "Escape",
            "Madben & Kosme",
            1,
            "Escape (Dub)",
            380.0,
            "FLAC",
        ),
        (
            "/d/2.flac",
            "Escape",
            "Madben & Kosme",
            2,
            "Escape (Edit)",
            200.0,
            "FLAC",
        ),
        // Vinyl sides numbered per side, and a mixed vs unmixed set: not copies.
        ("/e/a1.flac", "Single", "Z", 1, "A Side", 200.0, "FLAC"),
        ("/e/b1.flac", "Single", "Z", 1, "B Side", 200.0, "FLAC"),
        ("/f/1.flac", "Set", "Z", 1, "Song", 300.0, "FLAC"),
        ("/f/1m.flac", "Set", "Z", 1, "Song", 180.0, "FLAC"),
        // An edition pair stays a group.
        ("/g/1.flac", "Sounds", "DM", 1, "One", 100.0, "FLAC"),
        (
            "/h/1.flac",
            "Sounds (Deluxe)",
            "DM",
            1,
            "One",
            100.0,
            "FLAC",
        ),
        // Locked spellings never merge.
        ("/i/1.flac", "Kept", "Y", 1, "One", 100.0, "FLAC"),
        ("/j/1.flac", "Kept!", "Y", 1, "Two", 100.0, "FLAC"),
    ];
    for (path, album, album_artist, number, title, duration, format) in songs {
        add(
            &conn,
            &lib,
            Song {
                path,
                album,
                album_artist,
                number,
                title,
                duration,
                format,
            },
        );
    }
    // Scans before D1b kept each spelling as its own album.
    split_off(&conn, "Fantasy, Vol. 5", "Michael A", "/b/");
    split_off(&conn, "Escape", "Madben & Kosme", "/d/");
    split_off(&conn, "Kept!", "Y", "/j/");
    conn.execute(
        "UPDATE albums SET metadata_locked = 1 WHERE title = 'Kept!'",
        [],
    )
    .unwrap();
    let albums_before: i64 = conn
        .query_row("SELECT COUNT(*) FROM albums", [], |r| r.get(0))
        .unwrap();

    let report = preview(&conn).unwrap();

    let merges: Vec<Vec<MergeRow>> = report
        .merges
        .iter()
        .map(|m| {
            m.albums
                .iter()
                .map(|a| {
                    (
                        a.title.as_str(),
                        a.album_artist.as_str(),
                        a.track_count,
                        a.survivor,
                        a.locked,
                    )
                })
                .collect()
        })
        .collect();
    assert_eq!(
        merges,
        vec![
            vec![
                ("Escape", "Madben & Kosme", 2, true, false),
                ("Escape", "Madben, Kosme", 1, false, false),
            ],
            vec![
                ("Fantasy, Vol 5", "Michael A", 3, true, false),
                ("Fantasy, Vol. 5", "Michael A", 3, false, false),
            ],
            vec![
                ("Kept", "Y", 1, false, false),
                ("Kept!", "Y", 1, false, true),
            ],
        ]
    );

    let copies: Vec<CopyRow> = report
        .copies
        .iter()
        .map(|set| {
            (
                set.album_title.as_str(),
                set.track_number,
                set.copies
                    .iter()
                    .map(|c| (c.format.as_str(), c.folder.as_str(), c.preferred))
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        copies,
        vec![
            (
                "Fantasy, Vol 5",
                1,
                vec![("FLAC", "/a", true), ("MP3", "/b", false)]
            ),
            (
                "Fantasy, Vol 5",
                2,
                vec![("FLAC", "/a", true), ("MP3", "/b", false)]
            ),
            (
                "Fantasy, Vol 5",
                3,
                vec![("FLAC", "/a", true), ("MP3", "/b", false)]
            ),
        ]
    );

    // Spelling variants are one album after the merge, so only real editions and the locked pair group.
    let groups: Vec<Vec<&str>> = report
        .groups
        .iter()
        .map(|g| g.albums.iter().map(|a| a.title.as_str()).collect())
        .collect();
    assert_eq!(
        groups,
        vec![vec!["Kept", "Kept!"], vec!["Sounds", "Sounds (Deluxe)"]]
    );

    let albums_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM albums", [], |r| r.get(0))
        .unwrap();
    assert_eq!(albums_before, albums_after, "the report changes nothing");
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn text(conn: &Connection, sql: &str) -> Option<String> {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn a_scan_merges_spellings_into_the_survivor_with_user_data_and_aliases_and_a_rerun_changes_nothing(
) {
    let (conn, lib) = fixture();
    for (path, album, number, title) in [
        ("/a/1.flac", "Fantasy, Vol 5", 1, "Intro"),
        ("/a/2.flac", "Fantasy, Vol 5", 2, "Deep"),
        ("/a/3.flac", "Fantasy, Vol 5", 3, "Late"),
        ("/b/4.mp3", "Fantasy, Vol. 5", 4, "Outro"),
        ("/b/5.mp3", "Fantasy, Vol. 5", 5, "Bonus"),
        ("/k/1.flac", "Fantasy Vol 5!", 1, "Kept"),
    ] {
        add(
            &conn,
            &lib,
            Song {
                path,
                album,
                album_artist: "Michael A",
                number,
                title,
                duration: 100.0 + number as f64,
                format: "FLAC",
            },
        );
    }
    let survivor: EntityId = conn
        .query_row(
            "SELECT album_id FROM tracks WHERE file_path = '/a/1.flac'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let merged = split_off(&conn, "Fantasy, Vol. 5", "Michael A", "/b/");
    let locked = split_off(&conn, "Fantasy Vol 5!", "Michael A", "/k/");
    conn.execute(
        "UPDATE albums SET metadata_locked = 1 WHERE id = ?1",
        [&locked],
    )
    .unwrap();
    let (s, m) = (survivor.to_string(), merged.to_string());
    conn.execute_batch(&format!(
        "INSERT INTO users(id, username) VALUES ('u1', 'one'), ('u2', 'two');
         INSERT INTO album_ratings(user_id, album_id, rating) VALUES ('u1', '{s}', 3), ('u1', '{m}', 4.5),
                                                                  ('u2', '{m}', 2);
         INSERT INTO subsonic_stars(user_id, item_type, item_id, starred_at)
           VALUES ('u1', 'album', '{s}', '2026-02-01'), ('u1', 'album', '{m}', '2026-01-01'),
                  ('u2', 'album', '{m}', '2026-03-01');
         INSERT INTO user_saved_eq(user_id, scope, entity_id, bands_json) VALUES ('u1', 'album', '{m}', '[]');
         INSERT INTO album_styles(album_id, tag, kind) VALUES ('{m}', 'Deep House', 'style');
         INSERT INTO lastfm_cache(cache_key, data, fetched_at, expires_at)
           VALUES ('about:album:{m}', '{{}}', datetime('now'), datetime('now', '+1 day'));
         UPDATE albums SET label = 'Label', year = 1999 WHERE id = '{m}';
         UPDATE albums SET year = 2020 WHERE id = '{s}';
         PRAGMA foreign_keys = OFF;
         INSERT INTO mix_outputs(id, job_id, user_id, file_path, file_name, cover_album_ids)
           VALUES ('o1', 'j1', 'u1', '/m.mp3', 'm.mp3', '[\"{m}\",\"{s}\"]');
         INSERT INTO mix_output_tracks(output_id, step_index, album_id, title, output_start_sec, output_end_sec)
           VALUES ('o1', 0, '{m}', 'Outro', 0, 10);
         PRAGMA foreign_keys = ON;"
    ))
    .unwrap();

    let outcome = merge_spelling_variants(&conn).unwrap();
    assert_eq!(
        outcome,
        MergeOutcome {
            albums_kept: 1,
            albums_merged: 1
        }
    );
    assert_eq!(
        count(
            &conn,
            &format!("SELECT COUNT(*) FROM tracks WHERE album_id = '{s}'")
        ),
        5
    );
    assert_eq!(
        count(
            &conn,
            &format!("SELECT COUNT(*) FROM albums WHERE id = '{m}'")
        ),
        0
    );
    // The locked spelling stays its own album.
    assert_eq!(
        count(
            &conn,
            &format!("SELECT COUNT(*) FROM tracks WHERE album_id = '{locked}'")
        ),
        1
    );
    // User data: the higher rating, the stars' union with the earliest date, EQ, styles, About, details.
    let ratings: Vec<(String, f64)> = conn
        .prepare("SELECT user_id, rating FROM album_ratings ORDER BY user_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(ratings, vec![("u1".into(), 4.5), ("u2".into(), 2.0)]);
    let stars: Vec<(String, String, String)> = conn
        .prepare("SELECT user_id, item_id, starred_at FROM subsonic_stars ORDER BY user_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        stars,
        vec![
            ("u1".into(), s.clone(), "2026-01-01".into()),
            ("u2".into(), s.clone(), "2026-03-01".into())
        ]
    );
    assert_eq!(
        text(&conn, "SELECT entity_id FROM user_saved_eq"),
        Some(s.clone())
    );
    assert_eq!(
        text(&conn, "SELECT album_id FROM album_styles"),
        Some(s.clone())
    );
    assert_eq!(
        text(
            &conn,
            "SELECT cache_key FROM lastfm_cache WHERE cache_key LIKE 'about:album:%'"
        ),
        Some(format!("about:album:{s}"))
    );
    assert_eq!(
        text(
            &conn,
            &format!("SELECT label || ' ' || year FROM albums WHERE id = '{s}'")
        ),
        Some("Label 2020".into())
    );
    assert_eq!(
        text(&conn, "SELECT album_id FROM mix_output_tracks"),
        Some(s.clone())
    );
    assert_eq!(
        text(&conn, "SELECT cover_album_ids FROM mix_outputs"),
        Some(format!("[\"{s}\",\"{s}\"]"))
    );
    // The merged-away id resolves to the survivor.
    assert_eq!(
        resolve_album_id(&conn, &merged).unwrap(),
        Some(survivor.clone())
    );
    assert_eq!(
        resolve_album_id_text(&conn, &s).unwrap(),
        Some(survivor.clone())
    );
    assert_eq!(resolve_album_id_text(&conn, "nope").unwrap(), None);

    // A second pass changes nothing, and a new spelling lands in the survivor.
    assert_eq!(
        merge_spelling_variants(&conn).unwrap(),
        MergeOutcome::default()
    );
    add(
        &conn,
        &lib,
        Song {
            path: "/c/6.mp3",
            album: "FANTASY - VOL 5",
            album_artist: "Michael  A",
            number: 6,
            title: "New",
            duration: 100.0,
            format: "MP3",
        },
    );
    assert_eq!(
        text(
            &conn,
            "SELECT album_id FROM tracks WHERE file_path = '/c/6.mp3'"
        ),
        Some(s.clone())
    );
}

/// Title, edition label, original year, release id.
type EditionRow = (String, Option<String>, Option<i64>, Option<String>);

#[test]
fn edition_fields_follow_the_group_and_the_release_id_is_the_one_tracks_agree_on() {
    let (conn, lib) = fixture();
    let mut plain = track(&lib, "/p/1.flac", "Sounds", Some("rel-a"), None, 2009);
    plain.edition.original_year = None;
    jobs::upsert_scanned_track(&conn, &plain).unwrap();
    let mut deluxe = track(
        &lib,
        "/d/1.flac",
        "Sounds (2010 Deluxe)",
        Some("rel-b"),
        None,
        2010,
    );
    deluxe.edition.original_year = None;
    jobs::upsert_scanned_track(&conn, &deluxe).unwrap();
    let mut other = track(
        &lib,
        "/d/2.flac",
        "Sounds (2010 Deluxe)",
        Some("rel-c"),
        None,
        2010,
    );
    other.edition.original_year = Some(2008);
    jobs::upsert_scanned_track(&conn, &other).unwrap();

    refresh_album_editions(&conn).unwrap();

    let rows: Vec<EditionRow> = conn
        .prepare(
            "SELECT title, edition_label, original_year, musicbrainz_release_id FROM albums
             ORDER BY title",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("Sounds".into(), None, Some(2008), Some("rel-a".into())),
            (
                "Sounds (2010 Deluxe)".into(),
                Some("2010 Deluxe".into()),
                Some(2008),
                None
            ),
        ]
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(DISTINCT edition_group) FROM albums"),
        1
    );
    assert_eq!(refresh_album_editions(&conn).unwrap(), 0);
}

#[test]
fn the_migration_fills_match_keys_and_merges_nothing() {
    let (conn, lib) = fixture();
    for (path, album) in [("/a/1.flac", "Escape"), ("/b/1.flac", "Escape")] {
        add(
            &conn,
            &lib,
            Song {
                path,
                album,
                album_artist: "Madben & Kosme",
                number: 1,
                title: path,
                duration: 100.0,
                format: "FLAC",
            },
        );
    }
    split_off(&conn, "Escape", "Madben, Kosme", "/b/");
    conn.execute("UPDATE albums SET match_key = NULL", [])
        .unwrap();
    let ids_before = text(
        &conn,
        "SELECT GROUP_CONCAT(id) FROM (SELECT id FROM albums ORDER BY id)",
    );

    ensure_album_match_key_schema(&conn).unwrap();

    assert_eq!(
        text(
            &conn,
            "SELECT GROUP_CONCAT(id) FROM (SELECT id FROM albums ORDER BY id)"
        ),
        ids_before
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(DISTINCT match_key) FROM albums WHERE match_key = 'madben kosme|escape'"
        ),
        1
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM albums WHERE match_key IS NULL"),
        0
    );
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM album_aliases"), 0);
}

#[test]
fn album_track_lists_and_counts_show_each_copy_once_and_track_info_lists_the_others() {
    let (conn, lib) = fixture();
    for (path, number, title, format) in [
        ("/flac/1.flac", 1, "Intro", "FLAC"),
        ("/flac/2.flac", 2, "Deep", "FLAC"),
        ("/mp3/1.mp3", 1, "Intro", "MP3"),
        ("/mp3/2.mp3", 2, "Deep", "MP3"),
        ("/mp3/3.mp3", 3, "Late", "MP3"),
    ] {
        add(
            &conn,
            &lib,
            Song {
                path,
                album: "Fantasy",
                album_artist: "Michael A",
                number,
                title,
                duration: 100.0 * number as f64,
                format,
            },
        );
    }
    assert!(refresh_track_copies(&conn).unwrap() > 0);
    assert_eq!(
        refresh_track_copies(&conn).unwrap(),
        0,
        "a second pass changes nothing"
    );
    crate::refresh_denormalized_counts(&conn).unwrap();
    let album: EntityId = conn
        .query_row("SELECT id FROM albums", [], |r| r.get(0))
        .unwrap();
    let id_of = |path: &str| -> EntityId {
        conn.query_row("SELECT id FROM tracks WHERE file_path = ?1", [path], |r| {
            r.get(0)
        })
        .unwrap()
    };

    let rows = crate::music::list_album_tracks(&conn, "u1", &album).unwrap();
    let listed: Vec<(String, Vec<(String, String)>)> = rows
        .iter()
        .map(|r| {
            (
                r.title.clone().unwrap_or_default(),
                r.copies
                    .iter()
                    .flatten()
                    .map(|c| (c.format.clone().unwrap_or_default(), c.folder.clone()))
                    .collect(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        vec![
            ("Intro".into(), vec![("MP3".into(), "/mp3".into())]),
            ("Deep".into(), vec![("MP3".into(), "/mp3".into())]),
            ("Late".into(), vec![]),
        ]
    );
    assert_eq!(rows[0].id, id_of("/flac/1.flac"));
    assert_eq!(
        crate::music::get_album(&conn, "u1", &album)
            .unwrap()
            .unwrap()
            .track_count,
        3
    );
    assert_eq!(
        count(&conn, "SELECT track_count FROM albums"),
        3,
        "grid counts leave copies out"
    );
    let artist: EntityId = conn
        .query_row("SELECT artist_id FROM albums", [], |r| r.get(0))
        .unwrap();
    let artist_albums = crate::music::list_artist_albums(&conn, "u1", &artist, &[]).unwrap();
    assert_eq!(
        (
            artist_albums[0].track_count,
            artist_albums[0].total_duration
        ),
        (3, Some(600.0)),
        "the artist page leaves copies out of count and length"
    );
    let info = crate::music::get_track(&conn, "u1", &id_of("/mp3/2.mp3"))
        .unwrap()
        .unwrap();
    assert_eq!(
        info.copies
            .unwrap()
            .iter()
            .map(|c| c.id.clone())
            .collect::<Vec<_>>(),
        vec![id_of("/flac/2.flac")]
    );

    // A preferred copy that is gone leaves its copy listed.
    conn.execute("DELETE FROM tracks WHERE file_path = '/flac/1.flac'", [])
        .unwrap();
    let titles: Vec<String> = crate::music::list_album_tracks(&conn, "u1", &album)
        .unwrap()
        .into_iter()
        .filter_map(|r| r.title)
        .collect();
    assert_eq!(titles, vec!["Intro", "Deep", "Late"]);
}

/// Album, label, original year, tracks, plays, pinned.
type IndexRow = (EntityId, Option<String>, Option<i64>, i64, i64, bool);

#[test]
fn versions_list_each_group_with_labels_plays_and_the_users_pin() {
    let (conn, lib) = fixture();
    for (path, album, year) in [
        ("/o/1.flac", "Pleasuredome", 1984),
        ("/o/2.flac", "Pleasuredome", 1984),
        ("/d/1.flac", "Pleasuredome (2010 Deluxe)", 2010),
        ("/s/1.flac", "Single", 2001),
    ] {
        let mut input = track(&lib, path, album, None, None, year);
        input.edition.original_year = None;
        if path.starts_with("/d/") {
            input.format = "mp3".into();
        }
        jobs::upsert_scanned_track(&conn, &input).unwrap();
    }
    refresh_album_editions(&conn).unwrap();
    crate::refresh_denormalized_counts(&conn).unwrap();
    conn.execute_batch(
        "INSERT INTO users(id, username) VALUES ('u1', 'one'), ('u2', 'two');
         INSERT INTO user_track_stats(user_id, track_id, play_count)
           SELECT 'u1', id, 3 FROM tracks WHERE file_path = '/d/1.flac';",
    )
    .unwrap();
    let id_of = |title: &str| -> EntityId {
        conn.query_row("SELECT id FROM albums WHERE title = ?1", [title], |r| {
            r.get(0)
        })
        .unwrap()
    };
    let (original, deluxe) = (id_of("Pleasuredome"), id_of("Pleasuredome (2010 Deluxe)"));

    let index = versions_index(&conn, "u1").unwrap();
    let rows: Vec<IndexRow> = index
        .iter()
        .map(|v| {
            (
                v.album_id.clone(),
                v.label.clone(),
                v.original_year,
                v.track_count,
                v.plays,
                v.pinned,
            )
        })
        .collect();
    let mut expected = vec![
        (original.clone(), None, Some(1984), 2, 0, false),
        (
            deluxe.clone(),
            Some("2010 Deluxe".into()),
            Some(1984),
            1,
            3,
            false,
        ),
    ];
    expected.sort_by_key(|r| r.0.to_string());
    assert_eq!(rows, expected, "the single-version album is left out");

    set_version_pin(&conn, "u1", &deluxe, true)
        .unwrap()
        .unwrap();
    assert!(versions_index(&conn, "u1")
        .unwrap()
        .iter()
        .any(|v| v.album_id == deluxe && v.pinned));
    assert!(
        versions_index(&conn, "u2")
            .unwrap()
            .iter()
            .all(|v| !v.pinned),
        "pins are per user"
    );
    let page = album_versions(&conn, "u1", &deluxe).unwrap().unwrap();
    assert_eq!(page.label.as_deref(), Some("2010 Deluxe"));
    assert_eq!(page.original_year, Some(1984));
    assert!(page.pinned);
    let strip: Vec<(String, Option<i64>, i64, Option<String>)> = page
        .versions
        .iter()
        .map(|v| (v.title.clone(), v.year, v.track_count, v.format.clone()))
        .collect();
    assert_eq!(
        strip,
        vec![
            ("Pleasuredome".into(), Some(1984), 2, Some("flac".into())),
            (
                "Pleasuredome (2010 Deluxe)".into(),
                Some(2010),
                1,
                Some("mp3".into())
            ),
        ]
    );
    // Pinning another version moves the pin; unpinning clears it.
    set_version_pin(&conn, "u1", &original, true)
        .unwrap()
        .unwrap();
    assert!(
        !album_versions(&conn, "u1", &deluxe)
            .unwrap()
            .unwrap()
            .pinned
    );
    set_version_pin(&conn, "u1", &original, false)
        .unwrap()
        .unwrap();
    assert!(versions_index(&conn, "u1")
        .unwrap()
        .iter()
        .all(|v| !v.pinned));
    assert_eq!(
        set_version_pin(&conn, "u1", &EntityId::Str("nope".into()), true).unwrap(),
        None
    );
    // The artist page lists releases by original year with their labels.
    let artist: EntityId = conn
        .query_row(
            "SELECT artist_id FROM albums WHERE id = ?1",
            [&original],
            |r| r.get(0),
        )
        .unwrap();
    let releases: Vec<(String, Option<String>)> =
        crate::music::list_artist_albums(&conn, "u1", &artist, &[])
            .unwrap()
            .into_iter()
            .map(|a| (a.title, a.edition_label))
            .collect();
    assert_eq!(
        releases,
        vec![
            ("Pleasuredome".into(), None),
            (
                "Pleasuredome (2010 Deluxe)".into(),
                Some("2010 Deluxe".into())
            ),
            ("Single".into(), None),
        ]
    );
}

#[test]
fn tagged_editions_split_into_their_own_albums_with_a_copy_of_the_user_data_and_rescans_keep_them()
{
    let (conn, lib) = fixture();
    let songs = [
        ("/m/a1.flac", "Abbey Road", Some("REL-1987"), None, 1987),
        ("/m/a2.flac", "Abbey Road", Some("rel-1987"), None, 1987),
        ("/m/b1.flac", "Abbey Road", Some("rel-2019"), None, 2019),
        ("/m/m1.flac", "Abbey Road", None, Some("Mono"), 1990),
        ("/m/u1.flac", "Abbey Road", None, None, 2000),
        ("/m/l1.flac", "Let It Be", Some("rel-1970"), None, 1970),
        ("/m/l2.flac", "Let It Be", Some("rel-2021"), None, 2021),
    ];
    let scan = |conn: &Connection| {
        for (path, album, release, version, year) in songs {
            jobs::upsert_scanned_track(conn, &track(&lib, path, album, release, version, year))
                .unwrap();
        }
    };
    scan(&conn);
    let album_of = |path: &str| -> EntityId {
        conn.query_row(
            "SELECT album_id FROM tracks WHERE file_path = ?1",
            [path],
            |r| r.get(0),
        )
        .unwrap()
    };
    let original = album_of("/m/a1.flac");
    assert_eq!(album_of("/m/b1.flac"), original, "one row until the split");
    conn.execute_batch("INSERT INTO users(id, username) VALUES ('u1', 'one');")
        .unwrap();
    conn.execute(
        "INSERT INTO album_ratings(user_id, album_id, rating) VALUES ('u1', ?1, 4.5)",
        [&original],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO subsonic_stars(user_id, item_type, item_id) VALUES ('u1', 'album', ?1)",
        [original.to_string()],
    )
    .unwrap();
    let locked = album_of("/m/l1.flac");
    conn.execute(
        "UPDATE albums SET metadata_locked = 1 WHERE id = ?1",
        [&locked],
    )
    .unwrap();

    assert_eq!(
        split_tagged_editions(&conn).unwrap(),
        2,
        "Mono and 2019 get rows"
    );
    // The first edition keeps the row and the untagged track (E1, E4).
    assert_eq!(album_of("/m/a2.flac"), original);
    assert_eq!(album_of("/m/u1.flac"), original);
    let later = album_of("/m/b1.flac");
    let mono = album_of("/m/m1.flac");
    assert!(later != original && mono != original && later != mono);
    assert_eq!(
        text(
            &conn,
            &format!("SELECT edition_key FROM albums WHERE id = '{original}'")
        ),
        Some("mb:rel-1987".into())
    );
    assert_eq!(
        count(
            &conn,
            &format!("SELECT year FROM albums WHERE id = '{later}'")
        ),
        2019
    );
    // Each later edition starts with a copy of the user data.
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM album_ratings WHERE rating = 4.5"
        ),
        3
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM subsonic_stars WHERE item_type = 'album'"
        ),
        3
    );
    // Locked albums never split (E5).
    assert_eq!(album_of("/m/l2.flac"), locked);

    // A rescan files each track with its edition, the merge leaves editions apart, and nothing splits again.
    scan(&conn);
    assert_eq!(album_of("/m/b1.flac"), later);
    assert_eq!(album_of("/m/m1.flac"), mono);
    assert_eq!(album_of("/m/u1.flac"), original);
    assert_eq!(merge_spelling_variants(&conn).unwrap().albums_merged, 0);
    assert_eq!(split_tagged_editions(&conn).unwrap(), 0);
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM albums WHERE title = 'Abbey Road'"
        ),
        3
    );

    // They are versions of one album, labelled by version tag, else year.
    refresh_album_editions(&conn).unwrap();
    let label = |id: &EntityId| {
        text(
            &conn,
            &format!("SELECT edition_label FROM albums WHERE id = '{id}'"),
        )
    };
    assert_eq!(label(&original), Some("1987".into()));
    assert_eq!(label(&mono), Some("Mono".into()));
    assert_eq!(label(&later), Some("2019".into()));
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(DISTINCT edition_group) FROM albums WHERE title = 'Abbey Road'"
        ),
        1
    );

    // Browse by album artist keeps the editions apart, and an opened edition lists only its own tracks.
    let grouped = crate::music::list_albums(
        &conn,
        crate::music::ListAlbumsParams {
            user_id: "u1",
            library_ids: &[],
            genres: &[],
            by_album_artist: true,
            sonic_fingerprint_only: false,
            after_album_rowid: None,
            through_album_rowid: None,
        },
    )
    .unwrap();
    let mut abbey: Vec<i64> = grouped
        .iter()
        .filter(|a| a.title == "Abbey Road")
        .map(|a| a.track_count)
        .collect();
    abbey.sort_unstable();
    assert_eq!(abbey, vec![1, 1, 3]);
    let album_artist = text(
        &conn,
        &format!("SELECT COALESCE(album_artist, '') FROM albums WHERE id = '{later}'"),
    )
    .unwrap_or_default();
    let group = |of: Option<&EntityId>| {
        crate::music::list_albums_by_group_tracks(&conn, "u1", "Abbey Road", &album_artist, &[], of)
            .unwrap()
            .len()
    };
    assert_eq!(group(Some(&later)), 1);
    assert_eq!(group(Some(&original)), 3);
    assert_eq!(group(None), 5);
}
