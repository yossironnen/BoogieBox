use super::*;
use crate::credits::provider::{
    library_switches, set_library_switches, store_credits, LibrarySwitches,
};
use crate::credits::{track_credits, CreditTags};
use crate::jobs::{self, CreateLibraryInput, ScannedTrackInput};
use serde_json::json;
use std::time::SystemTime;
use CreditRole::{Featured, Main};

fn names(credits: &[ProviderCredit]) -> Vec<(&str, CreditRole, &str)> {
    credits
        .iter()
        .map(|c| (c.name.as_str(), c.role, c.credited.as_str()))
        .collect()
}

#[test]
fn parses_release_and_track_artists_featuring_credits_and_drops_repeated_titles() {
    let data = json!({
        "artists": [
            {"name": "Skrillex", "anv": "", "join": "&"},
            {"name": "Diplo (2)", "anv": "Diplo*", "join": ""}
        ],
        "extraartists": [
            {"name": "Kiesza", "role": "Featuring", "tracks": "A2, B1"},
            {"name": "Engineer", "role": "Mixed By", "tracks": ""}
        ],
        "tracklist": [
            {"type_": "heading", "title": "Side A"},
            {"type_": "track", "position": "A1", "title": "Where Are Ü Now (Radio Edit)",
             "extraartists": [{"name": "Justin Bieber", "role": "Featuring [Vocals]"}]},
            {"type_": "track", "position": "A2", "title": "Take Ü There"},
            {"type_": "index", "title": "Suite", "sub_tracks": [
                {"type_": "track", "position": "A3a", "title": "Part One",
                 "artists": [{"name": "Other Act", "join": "Feat."}, {"name": "Guest", "join": ""}]}
            ]},
            {"type_": "track", "position": "B1", "title": "Twice"},
            {"type_": "track", "position": "B2", "title": "Twice"}
        ]
    });
    let tracks = parse_discogs_release(&data);
    let titles: Vec<&str> = tracks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, vec!["where are ü now", "take ü there", "part one"]);
    assert_eq!(
        names(&tracks[0].credits),
        vec![
            ("Skrillex", Main, "Skrillex"),
            ("Diplo", Main, "Diplo"),
            ("Justin Bieber", Featured, "Justin Bieber"),
        ]
    );
    assert_eq!(names(&tracks[1].credits)[2], ("Kiesza", Featured, "Kiesza"));
    // A compilation track's own artists replace the release artists.
    assert_eq!(
        names(&tracks[2].credits),
        vec![
            ("Other Act", Main, "Other Act"),
            ("Guest", Featured, "Guest")
        ]
    );
}

#[test]
fn title_keys_drop_brackets_and_punctuation() {
    assert_eq!(title_key("Don't Stop (Remastered 2011)"), "don t stop");
    assert_eq!(title_key("  Ünïcode [Live]  Song! "), "ünïcode song");
    assert_eq!(
        album_key(" ", ""),
        ("unknown artist".into(), "unknown album".into())
    );
}

fn pc(role: CreditRole, name: &str) -> ProviderCredit {
    ProviderCredit {
        role,
        name: name.into(),
        credited: name.into(),
        mbid: None,
        sub_role: String::new(),
    }
}

fn file(text: &str) -> Vec<Credit> {
    track_credits(text, "", &CreditTags::default(), &CreditContext::default())
}

#[test]
fn discogs_splits_only_names_in_the_text_and_never_overrides_musicbrainz() {
    let provider = [pc(Main, "A"), pc(Main, "B")];
    let merged = merge_provider_credits(file("A & B"), &provider, LookupKind::Discogs, "A & B");
    let got: Vec<_> = merged.iter().map(|c| (c.name.as_str(), c.source)).collect();
    assert_eq!(got, vec![("A", "discogs"), ("B", "discogs")]);
    // The text's spelling and order win over the provider's.
    let mut d_mob = pc(Main, "D Mob");
    d_mob.credited = "D-Mob".into();
    let text = "Gary Haisman & D-Mob";
    let merged = merge_provider_credits(
        file(text),
        &[d_mob, pc(Main, "Gary Haisman")],
        LookupKind::Discogs,
        text,
    );
    let got: Vec<_> = merged.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(got, vec!["Gary Haisman", "D-Mob"]);
    // Someone the text doesn't name: the file's credit stays.
    let extra = [pc(Main, "A"), pc(Featured, "C")];
    let kept = merge_provider_credits(file("A & B"), &extra, LookupKind::Discogs, "A & B");
    assert_eq!(kept[0].source, "text");
    // MusicBrainz recording credits already set the performers.
    let mb = merge_provider_credits(
        file("A & B"),
        &[pc(Main, "A & B")],
        LookupKind::Exact,
        "A & B",
    );
    let after = merge_provider_credits(mb, &provider, LookupKind::Discogs, "A & B");
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].source, "mb_recording");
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
    let dir = std::env::temp_dir().join(format!("discogs-credits-{prefix}-{nanos}"));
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

fn input(f: &Fixture, path: &str, title: &str, artist: &str) -> ScannedTrackInput {
    ScannedTrackInput {
        library_id: f.library_id.clone(),
        file_path: path.into(),
        file_name: "x.mp3".into(),
        file_size: 1,
        format: "mp3".into(),
        title: title.into(),
        artist: artist.into(),
        album: "Jack Ü".into(),
        album_artist: "Skrillex & Diplo".into(),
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
        musicbrainz: Default::default(),
        credits: Default::default(),
        edition: Default::default(),
    }
}

fn links(conn: &Connection, track: &EntityId) -> Vec<(String, String)> {
    conn.prepare(
        "SELECT ar.name, ta.source FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id
         WHERE ta.track_id = ?1 AND ta.role IN ('main', 'featured') ORDER BY ta.role DESC, ta.position",
    )
    .unwrap()
    .query_map([track], |row| Ok((row.get(0)?, row.get(1)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn album() -> DiscogsCandidate {
    DiscogsCandidate {
        album_artist: "Skrillex & Diplo".into(),
        album: "Jack Ü".into(),
    }
}

fn switches(discogs: bool) -> LibrarySwitches {
    LibrarySwitches {
        exact: true,
        matched: false,
        discogs,
    }
}

#[test]
fn albums_are_listed_only_when_the_library_opts_in_and_a_track_could_split() {
    let f = fixture("list");
    jobs::upsert_scanned_track(&f.conn, &input(&f, "/1", "Song", "Skrillex & Diplo")).unwrap();
    assert!(list_albums_needing_discogs_credits(&f.conn, 5)
        .unwrap()
        .is_empty());
    assert!(set_library_switches(&f.conn, &f.library_id, switches(true)).unwrap());
    assert_eq!(
        library_switches(&f.conn, &f.library_id).unwrap(),
        Some(switches(true))
    );
    assert_eq!(
        list_albums_needing_discogs_credits(&f.conn, 5).unwrap(),
        vec![album()]
    );
    assert_eq!(discogs_credit_progress(&f.conn).unwrap(), (0, 1));
    store_release(&f.conn, &album(), None, &[]).unwrap();
    assert!(list_albums_needing_discogs_credits(&f.conn, 5)
        .unwrap()
        .is_empty());
    assert_eq!(discogs_credit_progress(&f.conn).unwrap(), (1, 1));
}

#[test]
fn tracks_waiting_for_a_musicbrainz_recording_lookup_are_not_candidates() {
    let f = fixture("pending");
    let mut tagged = input(&f, "/1", "Song", "Skrillex & Diplo");
    tagged.musicbrainz.recording = Some("e8f9b188-f819-4e43-ab0f-4bd26ce9ff56".into());
    jobs::upsert_scanned_track(&f.conn, &tagged).unwrap();
    set_library_switches(&f.conn, &f.library_id, switches(true)).unwrap();
    assert!(list_albums_needing_discogs_credits(&f.conn, 5)
        .unwrap()
        .is_empty());
    // MusicBrainz had nothing for it: Discogs may try.
    store_credits(&f.conn, "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56", &[]).unwrap();
    assert_eq!(
        list_albums_needing_discogs_credits(&f.conn, 5).unwrap(),
        vec![album()]
    );
}

#[test]
fn a_cached_release_relinks_the_album_a_rescan_keeps_it_and_the_switch_undoes_it() {
    let f = fixture("apply");
    set_library_switches(&f.conn, &f.library_id, switches(true)).unwrap();
    let track = jobs::upsert_scanned_track(
        &f.conn,
        &input(&f, "/1", "Where Are Ü Now", "Skrillex & Diplo"),
    )
    .unwrap();
    let other =
        jobs::upsert_scanned_track(&f.conn, &input(&f, "/2", "Other", "Someone Else")).unwrap();
    let text: Vec<(String, String)> = vec![("Skrillex & Diplo".into(), "text".into())];
    assert_eq!(links(&f.conn, &track), text);
    let tracks = parse_discogs_release(&json!({
        "artists": [{"name": "Skrillex", "join": "&"}, {"name": "Diplo (2)", "join": ""}],
        "tracklist": [
            {"position": "1", "title": "Where Are Ü Now (Radio Edit)"},
            {"position": "2", "title": "Other"}
        ]
    }));
    store_release(&f.conn, &album(), Some(123), &tracks).unwrap();
    assert_eq!(apply_to_album(&f.conn, &album()).unwrap(), 1);
    let split: Vec<(String, String)> = vec![
        ("Skrillex".into(), "discogs".into()),
        ("Diplo".into(), "discogs".into()),
    ];
    assert_eq!(links(&f.conn, &track), split);
    // "Someone Else" isn't named by the release: unchanged.
    assert_eq!(
        links(&f.conn, &other),
        vec![("Someone Else".to_owned(), "text".to_owned())]
    );
    jobs::upsert_scanned_track_with(
        &f.conn,
        &input(&f, "/1", "Where Are Ü Now", "Skrillex & Diplo"),
        &CreditContext::load_for_library(&f.conn, &f.library_id).unwrap(),
    )
    .unwrap();
    assert_eq!(links(&f.conn, &track), split);
    // Off again: the track goes back to its file credit at once.
    set_library_switches(&f.conn, &f.library_id, switches(false)).unwrap();
    assert_eq!(links(&f.conn, &track), text);
}

#[test]
fn migration_adds_the_switch_off_once() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE libraries(id TEXT PRIMARY KEY); INSERT INTO libraries VALUES('l');",
    )
    .unwrap();
    ensure_discogs_credits_schema(&conn).unwrap();
    ensure_discogs_credits_schema(&conn).unwrap();
    let flag: i64 = conn
        .query_row("SELECT credit_lookup_discogs FROM libraries", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(flag, 0);
    assert!(crate::table_exists(&conn, "discogs_credit_cache"));
}
