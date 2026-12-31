use super::*;
use crate::smooth_order::tests::{
    dot, load_index, made_up_playlists, mean, noise, real_playlists, Case,
};
use crate::smooth_order::{smooth_order, unlikeness, StepTrack, STEP_WEIGHTS};
use crate::sound_profiles::SimilarityScale;
use boogiebox_db::music::EntityId;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

/// A steady song: beats from `first` to `last`, bar one on every fourth, a phrase every four bars.
fn grid(bpm: f64, first: f64, last: f64) -> BeatGrid {
    let beat = 60.0 / bpm;
    let beats: Vec<f64> = (0..)
        .map(|i| first + i as f64 * beat)
        .take_while(|t| *t <= last)
        .collect();
    let downbeats: Vec<f64> = beats.iter().copied().step_by(4).collect();
    BeatGrid {
        bpm_neural: bpm,
        phrase_boundaries_neural: downbeats.iter().copied().step_by(4).collect(),
        downbeats,
        beats,
        downbeats_real: true,
    }
}

fn drums(start: f64, end: f64) -> StemWindow {
    StemWindow {
        start,
        end,
        strength: 1.0,
        average: 0.5,
    }
}

fn song(duration: f64, grid: &BeatGrid, drums: &[StemWindow]) -> BlendSong {
    let cue = |leaving| find_cue(grid, drums, duration, 8, MAX_LEFT_OUT_SEC, leaving);
    BlendSong {
        duration,
        album: None,
        entry: cue(false),
        exit: cue(true),
    }
}

fn steady(bpm: f64) -> BlendSong {
    song(240.0, &grid(bpm, 0.3, 239.5), &[drums(0.0, 240.0)])
}

/// How far `t` is from a bar one of `grid(bpm, first, _)`.
fn off_bar(t: f64, bpm: f64, first: f64) -> f64 {
    let bars = (t - first) / (240.0 / bpm);
    (bars - bars.round()).abs() * 240.0 / bpm
}

#[test]
fn both_songs_start_on_a_bar_one_and_meet_at_one_tempo() {
    let plan = plan_blend(&steady(124.0), &steady(128.0)).unwrap();
    assert!(off_bar(plan.out_start_sec, 124.0, 0.3) < 0.005);
    assert!(off_bar(plan.in_start_sec, 128.0, 0.3) < 0.005);
    assert!((124.0 * plan.out_rate - 128.0 * plan.in_rate).abs() < 0.05);
    assert!((plan.out_rate - 1.0).abs() <= 0.0301 && (plan.in_rate - 1.0).abs() <= 0.0301);
    // Eight bars at the shared tempo, inside both songs.
    assert!((plan.length_sec - 32.0 * plan.beat_sec).abs() < 0.01);
    assert!(plan.out_start_sec + plan.length_sec * plan.out_rate <= 240.0);
}

#[test]
fn tempos_too_far_apart_are_refused_but_half_time_is_not() {
    assert_eq!(
        plan_blend(&steady(120.0), &steady(130.0)),
        Err(NoMatch::Tempo)
    );
    let half = plan_blend(&steady(140.0), &steady(70.0)).unwrap();
    assert!((half.in_rate - 1.0).abs() < 0.002 && (half.out_rate - 1.0).abs() < 0.002);
    // Counted in double time, so the slow song blends as briefly as the fast one.
    let (slow, fast) = (steady(70.0).exit.unwrap(), steady(140.0).exit.unwrap());
    assert!((slow.length_sec - fast.length_sec).abs() < 0.05);
}

#[test]
fn an_intro_without_beats_is_skipped_up_to_the_limit() {
    let after = |first: f64| song(240.0, &grid(125.0, first, 239.5), &[drums(0.0, 240.0)]).entry;
    let cue = after(22.0).unwrap();
    assert!(cue.start_sec >= 21.9 && cue.start_sec <= MAX_LEFT_OUT_SEC);
    // Beats from the start: still room to line the song up in silence.
    assert!((LINE_UP_SEC..9.0).contains(&after(0.3).unwrap().start_sec));
    assert_eq!(after(45.0), None);
    let fades_out = song(240.0, &grid(125.0, 0.3, 195.0), &[drums(0.0, 240.0)]);
    assert_eq!(fades_out.exit, None);
}

#[test]
fn drums_are_worth_waiting_for() {
    let g = grid(125.0, 0.3, 239.5);
    assert!(
        song(240.0, &g, &[drums(0.0, 240.0)])
            .entry
            .unwrap()
            .start_sec
            < 9.0
    );
    let late = song(240.0, &g, &[drums(20.0, 240.0)]).entry.unwrap();
    assert!(late.start_sec + late.length_sec > 20.0 && late.start_sec < 15.0);
    // None in reach: the first bar one is still fine.
    assert!(
        song(240.0, &g, &[drums(100.0, 120.0)])
            .entry
            .unwrap()
            .start_sec
            < 9.0
    );
}

#[test]
fn guessed_bar_ones_and_missing_beats_give_no_cue() {
    let mut guessed = grid(125.0, 0.3, 239.5);
    guessed.downbeats_real = false;
    assert_eq!(song(240.0, &guessed, &[]).exit, None);
    let none = song(240.0, &BeatGrid::default(), &[]);
    assert_eq!(plan_blend(&none, &steady(125.0)), Err(NoMatch::NoGrid));
    assert_eq!(plan_blend(&steady(125.0), &none), Err(NoMatch::NoGrid));
}

#[test]
fn album_neighbours_and_short_songs_are_left_alone() {
    let on = |disc, track| BlendSong {
        album: Some(("a".into(), disc, track)),
        ..steady(125.0)
    };
    assert_eq!(plan_blend(&on(1, 3), &on(1, 4)), Err(NoMatch::Album));
    assert_eq!(plan_blend(&on(1, 12), &on(2, 1)), Err(NoMatch::Album));
    assert!(plan_blend(&on(1, 4), &on(1, 3)).is_ok());
    let short = BlendSong {
        duration: 80.0,
        ..steady(125.0)
    };
    assert_eq!(plan_blend(&steady(125.0), &short), Err(NoMatch::Short));
}

#[test]
fn the_crossfade_setting_picks_the_length() {
    assert_eq!(
        [4.0, 8.0, 8.5, 12.0].map(blend_bars),
        [SHORT_BARS, SHORT_BARS, LONG_BARS, LONG_BARS]
    );
}

/// Joins of one order: matched, and why the others were not.
#[derive(Default, Clone, Copy)]
struct Joins {
    all: usize,
    matched: usize,
    no_grid: usize,
    tempo: usize,
    likeness: f64,
    worst: f64,
}

/// Phase 0 of `wip/live-beat-matching-plan.md`: how many joins could be blended on the beat, listed, shuffled and in
/// Smooth Order. `LIVE_BLEND_HARNESS_DB` = a boogiebox.db (opened read-only), `LIVE_BLEND_HARNESS_SEED` draws other
/// playlists, `LIVE_BLEND_HARNESS_OUT` = a file for the matched joins of the library's own playlists, to render.
#[test]
#[ignore = "needs LIVE_BLEND_HARNESS_DB"]
fn live_blend_harness_on_a_real_library() {
    let Ok(path) = std::env::var("LIVE_BLEND_HARNESS_DB") else {
        eprintln!("set LIVE_BLEND_HARNESS_DB");
        return;
    };
    let seed: u64 = std::env::var("LIVE_BLEND_HARNESS_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(7);
    let conn =
        Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let index = load_index(&conn);
    let scale = SimilarityScale::from_vectors(&index.spread_sample(800)).unwrap();
    println!("{} profiles, seed {seed}", index.len());

    let deep: HashSet<String> = conn
        .prepare("SELECT track_id FROM track_deep_analysis")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut groups: Vec<(&str, Vec<Case>)> = vec![
        (
            "whole library today",
            made_up_playlists(&conn, &|id| index.vector(id).is_some(), seed),
        ),
        (
            "songs with deep analysis",
            made_up_playlists(
                &conn,
                &|id| deep.contains(id) && index.vector(id).is_some(),
                seed,
            ),
        ),
        ("own playlists", real_playlists(&conn)),
    ];
    groups.retain(|(_, cases)| !cases.is_empty());

    // The cues of every song once per reach: 8 bars, near the ends only and up to 30 s in.
    let mut songs: HashMap<String, [BlendSong; 2]> = HashMap::new();
    let mut place = conn
        .prepare(
            "SELECT album_id, COALESCE(disc_number, 1), track_number FROM tracks WHERE id = ?1",
        )
        .unwrap();
    for row in groups
        .iter()
        .flat_map(|(_, cases)| cases)
        .flat_map(|c| &c.rows)
    {
        if songs.contains_key(&row.id) {
            continue;
        }
        let album: (Option<String>, i64, Option<i64>) = place
            .query_row([&row.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        let album = match album {
            (Some(id), disc, Some(track)) => Some((id, disc, track)),
            _ => None,
        };
        let deep = boogiebox_db::boogiemix::load_deep_track_features(
            &conn,
            &EntityId::Str(row.owner.clone()),
        )
        .unwrap();
        let of = |reach| {
            BlendSong::new(
                row.duration.unwrap_or(0.0),
                album.clone(),
                deep.as_ref()
                    .and_then(|d| Some((d.beat_grid.as_ref()?, d.drum_windows.as_slice()))),
                8,
                reach,
            )
        };
        songs.insert(row.id.clone(), [of(10.0), of(MAX_LEFT_OUT_SEC)]);
    }

    let mut listening = String::new();
    for (group, cases) in &groups {
        let mut table: Vec<(&str, String, Joins)> = Vec::new();
        for case in cases {
            let n = case.rows.len();
            let vectors: Vec<Option<&[f32]>> =
                case.rows.iter().map(|r| index.vector(&r.owner)).collect();
            let alike = |a: usize, b: usize| Some(scale.percentile(dot(vectors[a]?, vectors[b]?)));
            let tracks: Vec<StepTrack> = case
                .rows
                .iter()
                .zip(&vectors)
                .map(|(r, v)| StepTrack::new(r, v.is_some()))
                .collect();
            let of = |i: usize, reach: usize| &songs[&case.rows[i].id][reach];
            let judge = |order: &[usize], reach: usize| {
                let mut j = Joins {
                    all: n - 1,
                    worst: 1.0,
                    ..Joins::default()
                };
                let mut likeness = Vec::new();
                for w in order.windows(2) {
                    match plan_blend(of(w[0], reach), of(w[1], reach)) {
                        Ok(_) => j.matched += 1,
                        Err(NoMatch::NoGrid) => j.no_grid += 1,
                        Err(NoMatch::Tempo) => j.tempo += 1,
                        Err(_) => {}
                    }
                    if let Some(p) = alike(w[0], w[1]) {
                        likeness.push(p);
                        j.worst = j.worst.min(p);
                    }
                }
                j.likeness = mean(&likeness);
                j
            };
            let listed: Vec<usize> = (0..n).collect();
            let mut next = noise(seed ^ n as u64);
            let mut shuffled = listed.clone();
            for i in (1..n).rev() {
                shuffled.swap(i, (next() * (i + 1) as f64) as usize);
            }
            // The bonus is asked for as a dearer step when a pair can't be matched, half when only one way can.
            let ordered = |bonus: f64| {
                smooth_order(&tracks, STEP_WEIGHTS, |a, b| {
                    let ways = usize::from(plan_blend(of(a, 1), of(b, 1)).is_ok())
                        + usize::from(plan_blend(of(b, 1), of(a, 1)).is_ok());
                    alike(a, b).map_or(1.0, unlikeness)
                        + bonus * (1.0 - ways as f64 / 2.0) / STEP_WEIGHTS.sound
                })
            };
            for (label, order) in [
                ("as listed", listed.clone()),
                ("shuffle", shuffled),
                ("smooth", ordered(0.0)),
                ("smooth +0.05", ordered(0.05)),
                ("smooth +0.10", ordered(0.10)),
                ("smooth +0.20", ordered(0.20)),
                ("smooth +0.40", ordered(0.40)),
            ] {
                for (reach, name) in [(0, "10 s"), (1, "30 s")] {
                    table.push((
                        case.kind,
                        format!("{label:<13} {name}"),
                        judge(&order, reach),
                    ));
                }
                if case.kind != "real" || !["as listed", "smooth", "smooth +0.10"].contains(&label)
                {
                    continue;
                }
                for w in order.windows(2) {
                    if let Ok(p) = plan_blend(of(w[0], 1), of(w[1], 1)) {
                        let file = |i: usize| -> String {
                            conn.query_row(
                                "SELECT file_path FROM tracks WHERE id = ?1",
                                [&case.rows[i].id],
                                |r| r.get(0),
                            )
                            .unwrap()
                        };
                        listening.push_str(&format!(
                            "{}\t{label}\t{}\t{}\t{}\t{}\t{:.4}\t{:.4}\t{:.4}\t{:.5}\t{:.5}\t{:.3}\t{:.3}\t{:.3}\n",
                            case.name,
                            case.rows[w[0]].title.as_deref().unwrap_or(""),
                            case.rows[w[1]].title.as_deref().unwrap_or(""),
                            file(w[0]),
                            file(w[1]),
                            p.out_start_sec,
                            p.in_start_sec,
                            p.length_sec,
                            p.out_rate,
                            p.in_rate,
                            p.beat_sec,
                            of(w[0], 1).duration,
                            alike(w[0], w[1]).unwrap_or(0.0),
                        ));
                    }
                }
            }
        }
        println!("\n## {group}");
        let mut kinds: Vec<&str> = table.iter().map(|t| t.0).collect();
        kinds.dedup();
        kinds.push("all");
        let mut labels: Vec<&String> = Vec::new();
        for (_, label, _) in &table {
            if !labels.contains(&label) {
                labels.push(label);
            }
        }
        for kind in kinds {
            println!(
                "{kind:<20} {:>8} {:>8} {:>8} {:>9} {:>7}",
                "matched", "no grid", "tempo", "likeness", "worst"
            );
            for label in &labels {
                let of: Vec<Joins> = table
                    .iter()
                    .filter(|(k, l, _)| (kind == "all" || *k == kind) && l == *label)
                    .map(|t| t.2)
                    .collect();
                let sum = |f: fn(&Joins) -> usize| of.iter().map(f).sum::<usize>() as f64;
                let share = |f| 100.0 * sum(f) / sum(|j| j.all);
                let avg = |f: fn(&Joins) -> f64| mean(&of.iter().map(f).collect::<Vec<_>>());
                println!(
                    "{label:<20} {:>7.1}% {:>7.1}% {:>7.1}% {:>9.3} {:>7.3}",
                    share(|j| j.matched),
                    share(|j| j.no_grid),
                    share(|j| j.tempo),
                    avg(|j| j.likeness),
                    avg(|j| j.worst)
                );
            }
        }
    }
    if let Ok(out) = std::env::var("LIVE_BLEND_HARNESS_OUT") {
        std::fs::write(&out, listening).unwrap();
    }
}
