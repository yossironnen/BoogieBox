use super::*;
use crate::credits::{track_credits, CreditTags};
use crate::jobs::{self, CreateLibraryInput, ScannedTrackInput};
use serde_json::json;
use std::time::SystemTime;
use CreditRole::{Composer, Featured, Main, Performer, Producer, Remixer};

fn pc(role: CreditRole, name: &str) -> ProviderCredit {
    ProviderCredit {
        role,
        name: name.into(),
        credited: name.into(),
        mbid: Some(format!("mb-{}", name.to_lowercase().replace(' ', "-"))),
        sub_role: String::new(),
    }
}

fn got(credits: &[Credit]) -> Vec<(&str, CreditRole, &str)> {
    credits
        .iter()
        .map(|c| (c.name.as_str(), c.role, c.source))
        .collect()
}

fn file(text: &str, tags: &CreditTags) -> Vec<Credit> {
    track_credits(text, "", tags, &CreditContext::default())
}

#[test]
fn exact_lookup_replaces_an_unsplit_text_and_fills_untagged_roles() {
    // "&" is off, so the file text stays one artist; MusicBrainz knows it's two.
    let provider = [
        pc(Main, "Skrillex"),
        pc(Main, "Diplo"),
        pc(Composer, "Thomas Wesley Pentz"),
    ];
    let merged = merge_provider_credits(
        file("Skrillex & Diplo", &CreditTags::default()),
        &provider,
        LookupKind::Exact,
        "Skrillex & Diplo",
    );
    assert_eq!(
        got(&merged),
        vec![
            ("Skrillex", Main, "mb_recording"),
            ("Diplo", Main, "mb_recording"),
            ("Thomas Wesley Pentz", Composer, "mb_recording"),
        ]
    );
    assert_eq!(merged[0].mbid.as_deref(), Some("mb-skrillex"));
}

#[test]
fn artist_lists_and_role_tags_in_the_file_win() {
    let tags = CreditTags {
        artists: vec!["A".into(), "B".into()],
        roles: vec![crate::credits::RoleTag {
            role: Composer,
            value: "Tagged Writer".into(),
            sub_role: None,
        }],
        ..CreditTags::default()
    };
    let provider = [
        pc(Main, "Other"),
        pc(Composer, "MB Writer"),
        pc(Remixer, "MB Remixer"),
    ];
    let merged =
        merge_provider_credits(file("A & B", &tags), &provider, LookupKind::Exact, "A & B");
    assert_eq!(
        got(&merged),
        vec![
            ("A", Main, "tag"),
            ("B", Main, "tag"),
            ("Tagged Writer", Composer, "role_tag"),
            ("MB Remixer", Remixer, "mb_recording"),
        ]
    );
}

#[test]
fn a_search_match_only_splits_names_already_in_the_text() {
    let both = [pc(Main, "Skrillex"), pc(Main, "Diplo"), pc(Producer, "X")];
    let merged = merge_provider_credits(
        file("Skrillex & Diplo", &CreditTags::default()),
        &both,
        LookupKind::Matched,
        "Skrillex & Diplo",
    );
    // Split, with ids; no roles added from a search match.
    assert_eq!(
        got(&merged),
        vec![
            ("Skrillex", Main, "mb_search"),
            ("Diplo", Main, "mb_search")
        ]
    );
    // MusicBrainz names someone the text doesn't: keep the file's credit.
    let extra = [pc(Main, "Skrillex"), pc(Featured, "Someone Else")];
    let kept = merge_provider_credits(
        file("Skrillex & Diplo", &CreditTags::default()),
        &extra,
        LookupKind::Matched,
        "Skrillex & Diplo",
    );
    assert_eq!(got(&kept), vec![("Skrillex & Diplo", Main, "text")]);
    // One artist: nothing to split.
    let one = [pc(Main, "Skrillex & Diplo")];
    let kept = merge_provider_credits(
        file("Skrillex & Diplo", &CreditTags::default()),
        &one,
        LookupKind::Matched,
        "Skrillex & Diplo",
    );
    assert_eq!(kept[0].source, "text");
}

#[test]
fn parses_artist_credit_join_phrases_and_relations() {
    let data = json!({
        "artist-credit": [
            {"name": "Daft Punk", "joinphrase": " feat. ", "artist": {"id": "DP", "name": "Daft Punk"}},
            {"name": "Pharrell", "joinphrase": " & ", "artist": {"id": "PW", "name": "Pharrell Williams"}},
            {"name": "Nile Rodgers", "joinphrase": "", "artist": {"id": "NR", "name": "Nile Rodgers"}}
        ],
        "relations": [
            {"type": "instrument", "target-type": "artist", "attributes": ["guitar"],
             "artist": {"id": "NR", "name": "Nile Rodgers"}},
            {"type": "vocal", "target-type": "artist", "attributes": [],
             "artist": {"id": "PW", "name": "Pharrell Williams"}},
            {"type": "producer", "target-type": "artist", "artist": {"id": "DP", "name": "Daft Punk"}},
            {"type": "mix", "target-type": "artist", "artist": {"id": "E", "name": "Engineer"}},
            {"type": "performance", "target-type": "work", "work": {"relations": [
                {"type": "composer", "artist": {"id": "TB", "name": "Thomas Bangalter"}},
                {"type": "writer", "artist": {"id": "NR", "name": "Nile Rodgers"}},
                {"type": "lyricist", "artist": {"id": "L", "name": "Lyricist"}}
            ]}}
        ]
    });
    let parsed = parse_musicbrainz_recording(&data);
    let roles: Vec<_> = parsed
        .iter()
        .map(|p| (p.name.as_str(), p.role, p.sub_role.as_str()))
        .collect();
    assert_eq!(
        roles,
        vec![
            ("Daft Punk", Main, ""),
            ("Pharrell Williams", Featured, ""),
            ("Nile Rodgers", Featured, ""),
            ("Nile Rodgers", Performer, "guitar"),
            ("Pharrell Williams", Performer, "vocals"),
            ("Daft Punk", Producer, ""),
            ("Thomas Bangalter", Composer, ""),
            ("Nile Rodgers", Composer, ""),
        ]
    );
    assert_eq!(parsed[1].credited, "Pharrell");
    assert_eq!(parsed[1].mbid.as_deref(), Some("pw"));
}

// -- Database ----------------------------------------------------------------------------------

struct Fixture {
    conn: Connection,
    library_id: EntityId,
    _dir: std::path::PathBuf,
}

fn fixture(prefix: &str) -> Fixture {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("provider-credits-{prefix}-{nanos}"));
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
    Fixture {
        conn,
        library_id: library.id,
        _dir: dir,
    }
}

fn input(f: &Fixture, path: &str, artist: &str, recording: Option<&str>) -> ScannedTrackInput {
    ScannedTrackInput {
        library_id: f.library_id.clone(),
        file_path: path.into(),
        file_name: "x.mp3".into(),
        file_size: 1,
        format: "mp3".into(),
        title: "Song".into(),
        artist: artist.into(),
        album: "Album".into(),
        album_artist: artist.into(),
        genre: String::new(),
        composer: String::new(),
        track_number: None,
        disc_number: None,
        year: None,
        comment: None,
        bpm: None,
        duration: 100.0,
        bitrate: None,
        sample_rate: None,
        channels: None,
        bits_per_sample: None,
        loudness: None,
        musicbrainz: crate::jobs::MusicBrainzIds {
            recording: recording.map(str::to_owned),
            ..Default::default()
        },
        credits: Default::default(),
        edition: Default::default(),
    }
}

fn link_names(conn: &Connection, track: &EntityId) -> Vec<(String, String, String)> {
    conn.prepare(
        "SELECT ar.name, ta.role, ta.source FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id
         WHERE ta.track_id = ?1 ORDER BY ta.role DESC, ta.position",
    )
    .unwrap()
    .query_map([track], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

const REC: &str = "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56";

#[test]
fn tagged_recording_ids_are_listed_once_and_marked_checked_by_the_cache() {
    let f = fixture("list");
    jobs::upsert_scanned_track(&f.conn, &input(&f, "/1", "A & B", Some(REC))).unwrap();
    jobs::upsert_scanned_track(&f.conn, &input(&f, "/2", "A & B", Some(REC))).unwrap();
    jobs::upsert_scanned_track(&f.conn, &input(&f, "/3", "C", None)).unwrap();
    assert_eq!(
        list_recordings_needing_credits(&f.conn, 10).unwrap(),
        vec![REC]
    );
    assert_eq!(credit_lookup_progress(&f.conn).unwrap(), (0, 1));
    store_credits(&f.conn, REC, &[]).unwrap();
    assert!(list_recordings_needing_credits(&f.conn, 10)
        .unwrap()
        .is_empty());
    assert_eq!(credit_lookup_progress(&f.conn).unwrap(), (1, 1));
    // Turned off for the library: nothing to look up.
    f.conn
        .execute("UPDATE libraries SET credit_lookup_exact = 0", [])
        .unwrap();
    f.conn
        .execute("DELETE FROM provider_credit_cache", [])
        .unwrap();
    assert!(list_recordings_needing_credits(&f.conn, 10)
        .unwrap()
        .is_empty());
}

#[test]
fn search_found_ids_need_the_library_switch_and_a_splittable_text() {
    let f = fixture("search");
    let split = jobs::upsert_scanned_track(&f.conn, &input(&f, "/1", "A & B", None)).unwrap();
    let plain = jobs::upsert_scanned_track(&f.conn, &input(&f, "/2", "Solo", None)).unwrap();
    for (track, rec) in [
        (&split, REC),
        (&plain, "0383dadf-2a4e-4d10-a46a-e9e041da8eb3"),
    ] {
        f.conn
            .execute(
                "UPDATE tracks SET musicbrainz_recording_id = ?1, musicbrainz_recording_source = 'search' WHERE id = ?2",
                params![rec, track],
            )
            .unwrap();
    }
    assert!(list_recordings_needing_credits(&f.conn, 10)
        .unwrap()
        .is_empty());
    f.conn
        .execute("UPDATE libraries SET credit_lookup_matched = 1", [])
        .unwrap();
    assert_eq!(
        list_recordings_needing_credits(&f.conn, 10).unwrap(),
        vec![REC]
    );
}

#[test]
fn applying_cached_credits_relinks_the_track_and_a_rescan_keeps_them() {
    let f = fixture("apply");
    let track = jobs::upsert_scanned_track(&f.conn, &input(&f, "/1", "A & B", Some(REC))).unwrap();
    assert_eq!(
        link_names(&f.conn, &track),
        vec![("A & B".into(), "main".into(), "text".into())]
    );
    store_credits(
        &f.conn,
        REC,
        &[pc(Main, "A"), pc(Main, "B"), pc(Remixer, "R")],
    )
    .unwrap();
    assert_eq!(apply_to_recording(&f.conn, REC).unwrap(), 1);
    let expected: Vec<(String, String, String)> = vec![
        ("R".into(), "remixer".into(), "mb_recording".into()),
        ("A".into(), "main".into(), "mb_recording".into()),
        ("B".into(), "main".into(), "mb_recording".into()),
    ];
    assert_eq!(link_names(&f.conn, &track), expected);
    let main: String = f
        .conn
        .query_row(
            "SELECT ar.name FROM tracks t JOIN artists ar ON ar.id = t.artist_id WHERE t.id = ?1",
            [&track],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(main, "A");
    let hits: i64 = f
        .conn
        .query_row(
            "SELECT COUNT(*) FROM tracks_fts WHERE tracks_fts MATCH 'artist:R OR artist:B'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hits, 1);
    // Applying again changes nothing; the next scan merges the cache in too.
    assert_eq!(apply_to_recording(&f.conn, REC).unwrap(), 0);
    jobs::upsert_scanned_track(&f.conn, &input(&f, "/1", "A & B", Some(REC))).unwrap();
    assert_eq!(link_names(&f.conn, &track), expected);
    // The combined "A & B" row keeps only what the file's album artist gives it.
    let combined_links: i64 = f
        .conn
        .query_row(
            "SELECT COUNT(*) FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id WHERE ar.name = 'A & B'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(combined_links, 0);
}

#[test]
fn migration_adds_columns_once_with_the_defaults() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE tracks(id TEXT PRIMARY KEY); CREATE TABLE libraries(id TEXT PRIMARY KEY);
         INSERT INTO libraries VALUES('l');",
    )
    .unwrap();
    ensure_provider_credits_schema(&conn).unwrap();
    ensure_provider_credits_schema(&conn).unwrap();
    let flags: (i64, i64) = conn
        .query_row(
            "SELECT credit_lookup_exact, credit_lookup_matched FROM libraries",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(flags, (1, 0));
    assert!(crate::column_exists(&conn, "tracks", "musicbrainz_recording_source").unwrap());
}
