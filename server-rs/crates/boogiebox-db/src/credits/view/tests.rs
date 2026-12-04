use super::*;
use crate::credits::CreditRole;
use crate::credits::RoleTag;
use crate::jobs::{self, CreateLibraryInput, ScannedTrackInput};
use std::time::SystemTime;

fn db(prefix: &str) -> (Connection, EntityId) {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("credits-view-{prefix}-{nanos}"));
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

fn scan(
    conn: &Connection,
    lib: &EntityId,
    path: &str,
    artist: &str,
    album_artist: &str,
) -> EntityId {
    let mut credits = CreditTags::default();
    credits.roles.push(RoleTag {
        role: CreditRole::Composer,
        value: "Writer".into(),
        sub_role: None,
    });
    jobs::upsert_scanned_track(
        conn,
        &ScannedTrackInput {
            library_id: lib.clone(),
            file_path: path.into(),
            file_name: "x.mp3".into(),
            file_size: 1,
            format: "mp3".into(),
            title: format!("Song {path}"),
            artist: artist.into(),
            album: format!("Album of {album_artist}"),
            album_artist: album_artist.into(),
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
            credits,
            edition: Default::default(),
        },
    )
    .unwrap()
}

fn artist(conn: &Connection, name: &str) -> EntityId {
    conn.query_row("SELECT id FROM artists WHERE name = ?1", [name], |r| {
        r.get(0)
    })
    .unwrap()
}

#[test]
fn track_rows_and_track_info_carry_every_credit() {
    let (conn, lib) = db("track");
    let track = scan(
        &conn,
        &lib,
        "/1",
        "Calvin Harris feat. Rihanna",
        "Calvin Harris",
    );
    let row = crate::music::get_track(&conn, "u1", &track)
        .unwrap()
        .unwrap();
    let names: Vec<(&str, &str)> = row
        .artists
        .as_ref()
        .unwrap()
        .iter()
        .map(|a| (a.name.as_str(), a.role.as_str()))
        .collect();
    assert_eq!(
        names,
        vec![("Calvin Harris", "main"), ("Rihanna", "featured")]
    );

    let view = track_credits_view(&conn, &track).unwrap().unwrap();
    assert_eq!(view.credit_text, "Calvin Harris feat. Rihanna");
    let roles: Vec<(&str, &str, &str)> = view
        .credits
        .iter()
        .map(|c| (c.name.as_str(), c.role.as_str(), c.source.as_str()))
        .collect();
    assert_eq!(
        roles,
        vec![
            ("Calvin Harris", "main", "split"),
            ("Rihanna", "featured", "split"),
            ("Writer", "composer", "role_tag"),
        ]
    );
    assert!(track_credits_view(&conn, &EntityId::Str("missing".into()))
        .unwrap()
        .is_none());
}

#[test]
fn an_artist_credits_section_lists_tracks_they_are_not_the_artist_of() {
    let (conn, lib) = db("artist");
    let featured = scan(
        &conn,
        &lib,
        "/1",
        "Calvin Harris feat. Rihanna",
        "Calvin Harris",
    );
    let own = scan(&conn, &lib, "/2", "Rihanna", "Rihanna");
    let rihanna = artist(&conn, "Rihanna");
    let credits = artist_credits(&conn, "u1", &rihanna, &[]).unwrap();
    assert_eq!(credits.counts.get("featured"), Some(&1));
    assert_eq!(credits.performed_tracks, 2);
    assert_eq!(credits.tracks.len(), 1);
    assert_eq!(credits.tracks[0].track.id, featured);
    assert_eq!(credits.tracks[0].roles, vec!["featured"]);

    let writer = artist(&conn, "Writer");
    let written = artist_credits(&conn, "u1", &writer, &[]).unwrap();
    assert_eq!(written.counts.get("composer"), Some(&2));
    assert_eq!(written.performed_tracks, 0);

    let play = artist_performed_track_ids(&conn, &rihanna, &[]).unwrap();
    assert_eq!(
        play,
        vec![own.clone(), featured.clone()],
        "own albums first"
    );
    let all: Vec<EntityId> = artist_play_tracks(&conn, "u1", &rihanna, &[], false)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(all, vec![own.clone(), featured]);
    let main: Vec<EntityId> = artist_play_tracks(&conn, "u1", &rihanna, &[], true)
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(main, vec![own]);
}

#[test]
fn rules_save_with_their_spelling_and_drop_unknown_separators() {
    let (conn, _) = db("rules");
    let saved = save_credit_rules(
        &conn,
        CreditRules {
            separators: vec!["feat.".into(), " & ".into(), "bogus".into()],
            title_feat: false,
            exceptions: vec![
                "Simon & Garfunkel".into(),
                "simon & garfunkel".into(),
                " ".into(),
            ],
        },
    )
    .unwrap();
    assert_eq!(saved.separators, vec!["feat.", "&"]);
    let view = credit_rules(&conn).unwrap();
    assert_eq!(view.rules.separators, vec!["feat.", "&"]);
    assert!(!view.rules.title_feat);
    assert_eq!(view.rules.exceptions, vec!["Simon & Garfunkel"]);
    assert_eq!(view.available.len(), ALL_SEPARATORS.len());
}

#[test]
fn preview_reads_names_with_unsaved_rules() {
    let (conn, _) = db("preview");
    let rules = CreditRules {
        separators: vec!["feat.".into(), "&".into()],
        title_feat: true,
        exceptions: vec!["Simon & Garfunkel".into()],
    };
    let lines = preview(
        &conn,
        rules,
        &[
            "Calvin Harris feat. Rihanna".into(),
            "Simon & Garfunkel".into(),
            "Skrillex / Diplo".into(),
            "  ".into(),
        ],
    )
    .unwrap();
    assert_eq!(lines.len(), 3);
    let roles: Vec<(&str, &str)> = lines[0]
        .credits
        .iter()
        .map(|c| (c.name.as_str(), c.role))
        .collect();
    assert_eq!(
        roles,
        vec![("Calvin Harris", "main"), ("Rihanna", "featured")]
    );
    assert_eq!(lines[1].credits.len(), 1);
    assert_eq!(lines[1].kept, Some("neverSplit"));
    assert_eq!(lines[2].credits.len(), 1);
    assert_eq!(lines[2].off, vec!["/"]);
}
