use super::*;
use crate::jobs::{self, CreateLibraryInput, ScannedTrackInput};
use std::time::SystemTime;

fn ctx() -> CreditContext {
    CreditContext::default()
}

fn names(split: &[(String, CreditRole)]) -> Vec<(&str, CreditRole)> {
    split.iter().map(|(n, r)| (n.as_str(), *r)).collect()
}

use CreditRole::{Composer, Featured, Main, Performer, Producer, Remixer};

#[test]
fn feat_splits_main_from_featured() {
    assert_eq!(
        names(&split_artist_text("Calvin Harris feat. Rihanna", &ctx())),
        vec![("Calvin Harris", Main), ("Rihanna", Featured)]
    );
    assert_eq!(
        names(&split_artist_text(
            "Daft Punk feat. Pharrell Williams & Nile Rodgers",
            &ctx()
        )),
        vec![
            ("Daft Punk", Main),
            ("Pharrell Williams", Featured),
            ("Nile Rodgers", Featured)
        ]
    );
    assert_eq!(
        names(&split_artist_text("A Ft B, C", &ctx())),
        vec![("A", Main), ("B", Featured), ("C", Featured)]
    );
    assert_eq!(
        names(&split_artist_text("A featuring B", &ctx())),
        vec![("A", Main), ("B", Featured)]
    );
}

#[test]
fn bracketed_feat_is_featured_and_the_rest_stays_main() {
    assert_eq!(
        names(&split_artist_text("A (feat. B)", &ctx())),
        vec![("A", Main), ("B", Featured)]
    );
    assert_eq!(
        names(&split_artist_text("A [ft. B & C]", &ctx())),
        vec![("A", Main), ("B", Featured), ("C", Featured)]
    );
}

#[test]
fn default_rules_keep_band_names_whole() {
    for name in [
        "Simon & Garfunkel",
        "AC/DC",
        "Earth, Wind & Fire",
        "Daft Punk",
        "Lefty x",
    ] {
        assert_eq!(
            names(&split_artist_text(name, &ctx())),
            vec![(name, Main)],
            "{name}"
        );
    }
    // "ft" inside a word is not a marker.
    assert_eq!(split_artist_text("Craft Work", &ctx()).len(), 1);
    // An HTML entity's ";" (seen in real tags) is not a separator, even with "&" on.
    assert_eq!(split_artist_text("Van M &Amp; Leeds", &ctx()).len(), 1);
    let amp_on = CreditContext::new(
        SplitRules {
            separators: vec![";".into(), "&".into()],
            title_feat: true,
        },
        &[],
    );
    assert_eq!(split_artist_text("Rock &#39;n Roll", &amp_on).len(), 1);
    assert_eq!(split_artist_text("A & B; C", &amp_on).len(), 3);
}

#[test]
fn non_ascii_names_split_without_panicking() {
    assert_eq!(
        names(&split_artist_text("Anyma Feat. Rosa Anschütz", &ctx())),
        vec![("Anyma", Main), ("Rosa Anschütz", Featured)]
    );
    assert_eq!(
        names(&split_artist_text(
            "Björk ft. Ólafur Arnalds; 坂本龍一",
            &ctx()
        )),
        vec![
            ("Björk", Main),
            ("Ólafur Arnalds", Featured),
            ("坂本龍一", Featured)
        ]
    );
    assert_eq!(
        names(&split_artist_text("Sigur Rós (feat. Jónsi)", &ctx())),
        vec![("Sigur Rós", Main), ("Jónsi", Featured)]
    );
}

#[test]
fn semicolon_splits_main_artists_and_off_separators_can_be_enabled() {
    assert_eq!(
        names(&split_artist_text("A; B", &ctx())),
        vec![("A", Main), ("B", Main)]
    );
    let rules = SplitRules {
        separators: vec!["&".into(), "x".into(), "feat.".into()],
        title_feat: true,
    };
    let custom = CreditContext::new(rules, &[]);
    assert_eq!(
        names(&split_artist_text("Skrillex & Diplo", &custom)),
        vec![("Skrillex", Main), ("Diplo", Main)]
    );
    assert_eq!(
        names(&split_artist_text("Calvin Harris x Dua Lipa", &custom)),
        vec![("Calvin Harris", Main), ("Dua Lipa", Main)]
    );
}

#[test]
fn never_split_list_and_known_artists_stay_whole() {
    let custom = CreditContext::new(SplitRules::default(), &["Calvin Harris feat. Rihanna"]);
    assert_eq!(
        split_artist_text("calvin harris FEAT. rihanna", &custom).len(),
        1
    );
    let mut known = CreditContext::default();
    known.known.insert(norm("Earth, Wind & Fire"));
    assert_eq!(
        names(&split_artist_text("A feat. Earth, Wind & Fire", &known)),
        vec![("A", Main), ("Earth, Wind & Fire", Featured)]
    );
}

#[test]
fn rules_load_from_settings_and_ignore_unknown_separators() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL)")
        .unwrap();
    assert_eq!(SplitRules::load(&conn), SplitRules::default());
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, '[\"&\", \"bogus\", \"FEAT.\"]'), (?2, 'false')",
        params![SEPARATORS_SETTING, TITLE_FEAT_SETTING],
    )
    .unwrap();
    let rules = SplitRules::load(&conn);
    assert_eq!(rules.separators, vec!["feat.", "&"]);
    assert!(!rules.title_feat);
}

#[test]
fn listed_artists_win_and_take_roles_from_the_credit_text() {
    let tags = CreditTags {
        artists: vec![
            "Daft Punk".into(),
            "Pharrell Williams".into(),
            "Nile Rodgers".into(),
        ],
        artist_mbids: vec!["m1".into(), "m2".into(), "m3".into()],
        ..CreditTags::default()
    };
    let credits = track_credits(
        "Daft Punk feat. Pharrell Williams & Nile Rodgers",
        "Get Lucky",
        &tags,
        &ctx(),
    );
    let got: Vec<_> = credits
        .iter()
        .map(|c| (c.name.as_str(), c.role, c.mbid.as_deref(), c.source))
        .collect();
    assert_eq!(
        got,
        vec![
            ("Daft Punk", Main, Some("m1"), "tag"),
            ("Pharrell Williams", Featured, Some("m2"), "tag"),
            ("Nile Rodgers", Featured, Some("m3"), "tag"),
        ]
    );
    // A duet listed as two artists with no "feat." gives two main artists.
    let duet = CreditTags {
        artists: vec!["Simon".into(), "Garfunkel".into()],
        ..CreditTags::default()
    };
    let roles: Vec<_> = track_credits("Simon & Garfunkel", "", &duet, &ctx())
        .into_iter()
        .map(|c| c.role)
        .collect();
    assert_eq!(roles, vec![Main, Main]);
}

#[test]
fn one_musicbrainz_artist_id_means_one_artist() {
    let tags = CreditTags {
        artist_mbids: vec!["only".into()],
        ..CreditTags::default()
    };
    let credits = track_credits("Odd feat. Name", "", &tags, &ctx());
    assert_eq!(credits.len(), 1);
    assert_eq!(credits[0].name, "Odd feat. Name");
    assert_eq!(credits[0].mbid.as_deref(), Some("only"));
}

#[test]
fn split_credits_get_ids_when_the_counts_match() {
    let tags = CreditTags {
        artist_mbids: vec!["a".into(), "b".into()],
        ..CreditTags::default()
    };
    let credits = track_credits("A feat. B", "", &tags, &ctx());
    assert_eq!(credits[1].mbid.as_deref(), Some("b"));
    assert_eq!(credits[1].source, "split");
}

#[test]
fn title_feat_adds_featured_unless_turned_off() {
    let credits = track_credits("A", "Song (feat. B & C)", &CreditTags::default(), &ctx());
    let got: Vec<_> = credits.iter().map(|c| (c.name.as_str(), c.role)).collect();
    assert_eq!(got, vec![("A", Main), ("B", Featured), ("C", Featured)]);
    // Already credited: not added twice.
    assert_eq!(
        track_credits(
            "A feat. B",
            "Song (feat. B)",
            &CreditTags::default(),
            &ctx()
        )
        .len(),
        2
    );
    let off = CreditContext::new(
        SplitRules {
            title_feat: false,
            ..SplitRules::default()
        },
        &[],
    );
    assert_eq!(
        track_credits("A", "Song (feat. B)", &CreditTags::default(), &off).len(),
        1
    );
}

#[test]
fn role_tags_split_on_semicolon_and_slash_only() {
    let tags = CreditTags {
        roles: vec![
            RoleTag {
                role: Composer,
                value: "Thomas Bangalter; Nile Rodgers / Pharrell Williams".into(),
                sub_role: None,
            },
            RoleTag {
                role: Remixer,
                value: "Simon & Garfunkel".into(),
                sub_role: None,
            },
            RoleTag {
                role: Performer,
                value: "Nile Rodgers".into(),
                sub_role: Some("guitar".into()),
            },
            RoleTag {
                role: Producer,
                value: "Daft Punk".into(),
                sub_role: None,
            },
        ],
        ..CreditTags::default()
    };
    let credits = track_credits("Daft Punk", "", &tags, &ctx());
    let got: Vec<_> = credits
        .iter()
        .map(|c| (c.name.as_str(), c.role, c.sub_role.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("Daft Punk", Main, ""),
            ("Thomas Bangalter", Composer, ""),
            ("Nile Rodgers", Composer, ""),
            ("Pharrell Williams", Composer, ""),
            ("Simon & Garfunkel", Remixer, ""),
            ("Nile Rodgers", Performer, "guitar"),
            ("Daft Punk", Producer, ""),
        ]
    );
}

#[test]
fn album_credits_keep_various_artists_and_split_feat() {
    let va = album_credits("VA", &CreditTags::default(), &ctx());
    assert_eq!(va.len(), 1);
    assert_eq!(va[0].name, "Various Artists");
    let split = album_credits("A feat. B", &CreditTags::default(), &ctx());
    let got: Vec<_> = split.iter().map(|c| (c.name.as_str(), c.role)).collect();
    assert_eq!(got, vec![("A", Main), ("B", Featured)]);
    let listed = CreditTags {
        album_artists: vec!["X".into(), "Y".into()],
        ..CreditTags::default()
    };
    let got: Vec<_> = album_credits("X & Y", &listed, &ctx())
        .into_iter()
        .map(|c| (c.name, c.role))
        .collect();
    assert_eq!(got, vec![("X".into(), Main), ("Y".to_owned(), Main)]);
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
    let dir = std::env::temp_dir().join(format!("credits-test-{prefix}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    let conn = crate::init_db(&dir).expect("init test db").connection;
    let library = jobs::create_library(
        &conn,
        CreateLibraryInput {
            folders: vec![dir.join("music").to_string_lossy().into_owned()],
            name: Some("Test Library".to_string()),
            library_type: None,
            scanner_profile: None,
            metadata_mode: None,
        },
    )
    .unwrap();
    crate::create_user(&conn, "u1", "user one", "user", None, false, false).unwrap();
    Fixture {
        conn,
        library_id: library.id,
        _dir: dir,
    }
}

fn track(f: &Fixture, path: &str, artist: &str, album_artist: &str) -> ScannedTrackInput {
    ScannedTrackInput {
        library_id: f.library_id.clone(),
        file_path: path.to_owned(),
        file_name: format!("{path}.mp3"),
        file_size: 1000,
        format: "mp3".into(),
        title: "Song".into(),
        artist: artist.into(),
        album: "Album".into(),
        album_artist: album_artist.into(),
        genre: String::new(),
        composer: String::new(),
        track_number: Some(1),
        disc_number: None,
        year: None,
        comment: None,
        bpm: None,
        duration: 180.0,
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

fn artist_id(conn: &Connection, name: &str) -> Option<EntityId> {
    conn.query_row("SELECT id FROM artists WHERE name = ?1", [name], |row| {
        row.get(0)
    })
    .optional()
    .unwrap()
}

fn links(conn: &Connection, track: &EntityId) -> Vec<(String, String)> {
    conn.prepare(
        "SELECT ar.name, ta.role FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id
         WHERE ta.track_id = ?1 ORDER BY ta.role DESC, ta.position",
    )
    .unwrap()
    .query_map([track], |row| Ok((row.get(0)?, row.get(1)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[test]
fn search_and_appears_on_find_an_artist_credited_only_as_featured() {
    let f = fixture("featured-only");
    jobs::upsert_scanned_track(
        &f.conn,
        &track(
            &f,
            "/1",
            "Massive Attack feat. Horace Andy",
            "Massive Attack",
        ),
    )
    .unwrap();
    let mut other = track(&f, "/2", "Tricky feat. Horace Andy", "Tricky");
    other.album = "Maxinquaye".into();
    jobs::upsert_scanned_track(&f.conn, &other).unwrap();
    let result = crate::music::search_music(
        &f.conn,
        crate::music::SearchMusicParams {
            user_id: "u1",
            q: "horace",
            library_id: None,
            genre: None,
            year: None,
            format: None,
            sort: "title",
            order: "asc",
            page: 1,
            limit: 10,
            include_artists: true,
            include_albums: false,
            include_total: false,
            mobile_tracks_mode: false,
            sonic_fingerprint_only: false,
        },
    )
    .unwrap();
    assert_eq!(result["artists"][0]["name"], "Horace Andy");
    assert_eq!(result["artists"][0]["track_count"], 2);
    let horace = artist_id(&f.conn, "Horace Andy").unwrap();
    let albums =
        crate::music::list_artist_appears_on(&f.conn, "u1", &horace, "Horace Andy", &[]).unwrap();
    let titles: Vec<&str> = albums.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(titles, vec!["Album", "Maxinquaye"]);
    // The owner's own album is not "appears on".
    let massive = artist_id(&f.conn, "Massive Attack").unwrap();
    assert!(
        crate::music::list_artist_appears_on(&f.conn, "u1", &massive, "Massive Attack", &[])
            .unwrap()
            .is_empty()
    );
}

fn album_links(conn: &Connection, album: &EntityId) -> (String, Vec<(String, String)>) {
    let owner: String = conn
        .query_row(
            "SELECT ar.name FROM albums al JOIN artists ar ON ar.id = al.artist_id WHERE al.id = ?1",
            [album],
            |row| row.get(0),
        )
        .unwrap();
    let links = conn
        .prepare(
            "SELECT ar.name, aa.role FROM album_artists aa JOIN artists ar ON ar.id = aa.artist_id
             WHERE aa.album_id = ?1 ORDER BY aa.position",
        )
        .unwrap()
        .query_map([album], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    (owner, links)
}

fn album_of(conn: &Connection, track: &EntityId) -> EntityId {
    conn.query_row(
        "SELECT album_id FROM tracks WHERE id = ?1",
        [track],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn featured_artists_are_enriched_and_composers_are_not() {
    let f = fixture("enrich");
    let mut input = track(&f, "/1", "A feat. B", "A");
    input.credits.roles.push(RoleTag {
        role: Composer,
        value: "Writer".into(),
        sub_role: None,
    });
    jobs::upsert_scanned_track(&f.conn, &input).unwrap();
    let names: Vec<String> = crate::radio::list_artists_needing_musicbrainz_id(&f.conn, 30, 50)
        .unwrap()
        .into_iter()
        .map(|(_, name, _)| name)
        .collect();
    assert!(names.contains(&"A".to_owned()));
    assert!(names.contains(&"B".to_owned()));
    assert!(!names.contains(&"Writer".to_owned()));
    let identity: Vec<String> =
        crate::music::list_artists_needing_external_identity(&f.conn, &f.library_id, "2000-01-01")
            .unwrap()
            .into_iter()
            .map(|a| a.name)
            .collect();
    assert_eq!(identity, vec!["A", "B"]);
}

#[test]
fn editing_the_album_artist_relinks_the_album() {
    let f = fixture("album-edit");
    let track_id = jobs::upsert_scanned_track(&f.conn, &track(&f, "/1", "A", "A")).unwrap();
    let album = album_of(&f.conn, &track_id);
    crate::playlists::update_album_metadata(
        &f.conn,
        &album,
        crate::playlists::AlbumMetadataUpdate {
            album_artist: Some("B; C".into()),
            ..Default::default()
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        album_links(&f.conn, &album),
        (
            "B".to_owned(),
            vec![("B".into(), "main".into()), ("C".into(), "main".into())]
        )
    );
    // An edit that leaves the album artist alone keeps the links.
    crate::playlists::update_album_metadata(
        &f.conn,
        &album,
        crate::playlists::AlbumMetadataUpdate {
            year: Some(1999),
            ..Default::default()
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(album_links(&f.conn, &album).1.len(), 2);
}

#[test]
fn a_track_edit_that_makes_a_new_album_links_its_album_artists() {
    let f = fixture("track-edit");
    let track_id = jobs::upsert_scanned_track(&f.conn, &track(&f, "/1", "A", "A")).unwrap();
    crate::music::update_track_metadata(
        &f.conn,
        &track_id,
        crate::music::TrackMetadataUpdate {
            artist: Some("X feat. Y".into()),
            album: Some("New Album".into()),
            ..Default::default()
        },
    )
    .unwrap()
    .unwrap();
    let album = album_of(&f.conn, &track_id);
    assert_eq!(
        album_links(&f.conn, &album),
        (
            "X".to_owned(),
            vec![("X".into(), "main".into()), ("Y".into(), "featured".into())]
        )
    );
    assert!(artist_id(&f.conn, "X feat. Y").is_none());
}

#[test]
fn scan_links_every_artist_and_keeps_the_credit_text() {
    let f = fixture("scan");
    let id =
        jobs::upsert_scanned_track(&f.conn, &track(&f, "/m/1", "A feat. B", "A feat. B")).unwrap();
    let (main, credit): (EntityId, String) = f
        .conn
        .query_row(
            "SELECT artist_id, artist_credit FROM tracks WHERE id = ?1",
            [&id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(Some(main), artist_id(&f.conn, "A"));
    assert_eq!(credit, "A feat. B");
    assert_eq!(
        links(&f.conn, &id),
        vec![("A".into(), "main".into()), ("B".into(), "featured".into())]
    );
    assert!(artist_id(&f.conn, "A feat. B").is_none());
    let album_owner: EntityId = f
        .conn
        .query_row("SELECT artist_id FROM albums", [], |row| row.get(0))
        .unwrap();
    assert_eq!(Some(album_owner), artist_id(&f.conn, "A"));
    // Search finds the track by the featured artist.
    let hits: i64 = f
        .conn
        .query_row(
            "SELECT COUNT(*) FROM tracks_fts WHERE tracks_fts MATCH 'artist:B'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hits, 1);
}

/// What a pre-credits scan left behind: the whole text as one artist, with a rating on it.
fn old_combined_artist(f: &Fixture, name: &str, rated: bool) -> (EntityId, EntityId) {
    let track = jobs::upsert_scanned_track(
        &f.conn,
        &track(f, &format!("/m/{name}"), "placeholder", "placeholder"),
    )
    .unwrap();
    let old = EntityId::Str(format!("old-{name}"));
    f.conn
        .execute(
            "INSERT INTO artists(id, name) VALUES(?1, ?2)",
            params![old, name],
        )
        .unwrap();
    f.conn
        .execute(
            "UPDATE tracks SET artist_id = ?1, artist_credit = ?2 WHERE id = ?3",
            params![old, name, track],
        )
        .unwrap();
    f.conn
        .execute(
            "UPDATE track_artists SET artist_id = ?1 WHERE track_id = ?2",
            params![old, track],
        )
        .unwrap();
    if rated {
        f.conn
            .execute(
                "INSERT INTO artist_ratings(user_id, artist_id, rating) VALUES('u1', ?1, 4)",
                [&old],
            )
            .unwrap();
    }
    (old, track)
}

#[test]
fn rescan_removes_plain_combined_artists_and_lists_rated_ones() {
    let f = fixture("cleanup");
    let (plain, _) = old_combined_artist(&f, "C feat. D", false);
    let (rated, _) = old_combined_artist(&f, "E feat. F", true);
    jobs::upsert_scanned_track(&f.conn, &track(&f, "/m/C feat. D", "C feat. D", "C")).unwrap();
    jobs::upsert_scanned_track(&f.conn, &track(&f, "/m/E feat. F", "E feat. F", "E")).unwrap();
    jobs::prune_orphaned_music_entities(&f.conn).unwrap();
    let exists = |id: &EntityId| {
        f.conn
            .query_row("SELECT COUNT(*) FROM artists WHERE id = ?1", [id], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
            == 1
    };
    assert!(!exists(&plain));
    assert!(exists(&rated));
    let review = list_combined_artist_review(&f.conn).unwrap();
    assert_eq!(review.len(), 1);
    assert_eq!(review[0].name, "E feat. F");
    assert_eq!(review[0].rating, Some(4.0));
    let roles: Vec<_> = review[0]
        .credited_to
        .iter()
        .map(|c| (c.name.as_str(), c.role))
        .collect();
    assert_eq!(roles, vec![("E", Main), ("F", Featured)]);
}

#[test]
fn split_moves_the_rating_to_the_main_artist_without_overwriting() {
    let f = fixture("split");
    let (rated, _) = old_combined_artist(&f, "E feat. F", true);
    jobs::upsert_scanned_track(&f.conn, &track(&f, "/m/E feat. F", "E feat. F", "E")).unwrap();
    jobs::prune_orphaned_music_entities(&f.conn).unwrap();
    assert_eq!(
        split_combined_artist(&f.conn, &rated).unwrap(),
        ReviewOutcome::Done
    );
    let main = artist_id(&f.conn, "E").unwrap();
    let rating: f64 = f
        .conn
        .query_row(
            "SELECT rating FROM artist_ratings WHERE artist_id = ?1",
            [&main],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rating, 4.0);
    assert!(list_combined_artist_review(&f.conn).unwrap().is_empty());
    assert_eq!(
        split_combined_artist(&f.conn, &rated).unwrap(),
        ReviewOutcome::NotFound
    );
    // The old name now resolves to the main artist.
    assert_eq!(jobs::upsert_artist(&f.conn, "E feat. F").unwrap(), main);
}

#[test]
fn keep_as_one_links_the_tracks_back_on_the_next_scan() {
    let f = fixture("keep");
    let (rated, track_id) = old_combined_artist(&f, "E feat. F", true);
    let input = track(&f, "/m/E feat. F", "E feat. F", "E");
    jobs::upsert_scanned_track(&f.conn, &input).unwrap();
    jobs::prune_orphaned_music_entities(&f.conn).unwrap();
    assert_eq!(
        keep_combined_artist(&f.conn, &rated).unwrap(),
        ReviewOutcome::Done
    );
    let ctx = CreditContext::load(&f.conn).unwrap();
    jobs::upsert_scanned_track_with(&f.conn, &input, &ctx).unwrap();
    assert_eq!(
        links(&f.conn, &track_id),
        vec![("E feat. F".into(), "main".into())]
    );
}

#[test]
fn merge_moves_credit_links_and_unmerge_puts_them_back() {
    let f = fixture("merge");
    let id = jobs::upsert_scanned_track(&f.conn, &track(&f, "/m/1", "A feat. B", "A")).unwrap();
    jobs::upsert_scanned_track(&f.conn, &track(&f, "/m/2", "B", "B")).unwrap();
    jobs::upsert_scanned_track(&f.conn, &track(&f, "/m/3", "Bee", "Bee")).unwrap();
    let b = artist_id(&f.conn, "B").unwrap();
    let bee = artist_id(&f.conn, "Bee").unwrap();
    crate::music::merge_artists(&f.conn, &[bee.clone(), b.clone()], "Bee", Some(&bee), "u1")
        .unwrap();
    assert_eq!(
        links(&f.conn, &id),
        vec![
            ("A".into(), "main".into()),
            ("Bee".into(), "featured".into())
        ]
    );
    let info = crate::music::get_artist_merge_info(&f.conn, &bee).unwrap();
    let member = info.members[0].id.clone();
    crate::music::unmerge_artists(&f.conn, &bee, &[member], "u1").unwrap();
    assert_eq!(
        links(&f.conn, &id),
        vec![("A".into(), "main".into()), ("B".into(), "featured".into())]
    );
}

#[test]
fn migration_backfills_one_main_link_per_track_and_album() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE artists(id TEXT PRIMARY KEY, name TEXT NOT NULL);
         CREATE TABLE albums(id TEXT PRIMARY KEY, artist_id TEXT);
         CREATE TABLE tracks(id TEXT PRIMARY KEY, artist_id TEXT, album_id TEXT);
         INSERT INTO artists VALUES('a1', 'A feat. B');
         INSERT INTO albums VALUES('al1', 'a1');
         INSERT INTO tracks VALUES('t1', 'a1', 'al1'), ('t2', NULL, 'al1');",
    )
    .unwrap();
    ensure_artist_credits_schema(&conn).unwrap();
    let count = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(
        count("SELECT COUNT(*) FROM track_artists WHERE role = 'main'"),
        1
    );
    assert_eq!(count("SELECT COUNT(*) FROM album_artists"), 1);
    let credit: String = conn
        .query_row(
            "SELECT artist_credit FROM tracks WHERE id = 't1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(credit, "A feat. B");
    // Running it again changes nothing.
    ensure_artist_credits_schema(&conn).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM track_artists"), 1);
}
