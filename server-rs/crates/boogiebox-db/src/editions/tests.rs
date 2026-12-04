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
