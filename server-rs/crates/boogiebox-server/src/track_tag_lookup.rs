//! MusicBrainz tags for several songs of one artist at once. A recording search answers with the tags of every
//! hit, so one search does what took a search and a lookup per track. A song usually has many recordings on
//! MusicBrainz (single, album, live, compilations) and only a few carry tags, so the tags of all of them count.

use crate::{
    providers::{
        fetch_musicbrainz_recording_tags, search_musicbrainz_recordings, ProviderFetchError,
        RecordingHit, RECORDING_SEARCH_PAGE,
    },
    radio_metadata::{interrupted, with_throttle_retries, Outcome, ThrottledItems},
};
use boogiebox_db::{popularity::normalize_title, radio::TagCandidate};
use reqwest::Client;
use std::collections::HashSet;
use tokio_util::sync::CancellationToken;

/// Most tracks asked for in one search. Sampled 2026-12-21 on 14 artists: up to 10 songs gave 8 to 515 hits.
pub(crate) const GROUP_TRACKS: usize = 10;
/// Most result pages read for one group of songs.
const MAX_PAGES: usize = 4;
/// A recording whose title only matches loosely ("Song (live)") is kept as the track's id from this score on.
const LOOSE_MATCH_SCORE: i64 = 90;

/// What MusicBrainz knows about one track; no tags when it has none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TrackAnswer {
    pub recording_id: Option<String>,
    pub tags: Vec<(String, u64)>,
}

/// Why a group has tracks without an answer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Throttled,
    Failed(ProviderFetchError),
    Interrupted(Outcome),
}

impl From<ProviderFetchError> for Stop {
    fn from(error: ProviderFetchError) -> Self {
        match error {
            ProviderFetchError::RateLimited => Stop::Throttled,
            other => Stop::Failed(other),
        }
    }
}

/// One request, sent again while throttled, unless the pass has to stop.
async fn ask<T, F, Fut>(cancel: &CancellationToken, request: F) -> Result<T, Stop>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, ProviderFetchError>>,
{
    if let Some(outcome) = interrupted(cancel) {
        return Err(Stop::Interrupted(outcome));
    }
    with_throttle_retries(request).await.map_err(Stop::from)
}

fn exact_key(title: &str) -> String {
    title.trim().to_lowercase().replace('\u{2019}', "'")
}

/// The hits' tags added up, strongest first in the order they came.
fn sum_tags<'a>(hits: impl Iterator<Item = &'a RecordingHit>) -> Vec<(String, u64)> {
    let mut tags: Vec<(String, u64)> = Vec::new();
    for (name, count) in hits.flat_map(|hit| &hit.tags).filter(|tag| tag.1 > 0) {
        match tags.iter_mut().find(|(existing, _)| existing == name) {
            Some(entry) => entry.1 += count,
            None => tags.push((name.clone(), *count)),
        }
    }
    tags
}

/// The answer the hits give for one track, or `None` when none of them is its song. Recordings with exactly
/// this title (or the id the track already has) come first; live versions, remixes and remasters only count
/// when those have no tags.
fn answer_from(
    candidate: &TagCandidate,
    known: Option<&str>,
    hits: &[RecordingHit],
) -> Option<TrackAnswer> {
    let (exact, loose) = (
        exact_key(&candidate.title),
        normalize_title(&candidate.title),
    );
    let is_exact = |hit: &&RecordingHit| {
        known.is_some_and(|id| id.eq_ignore_ascii_case(&hit.id)) || exact_key(&hit.title) == exact
    };
    let is_loose = |hit: &&RecordingHit| !loose.is_empty() && normalize_title(&hit.title) == loose;
    if !hits.iter().any(|hit| is_exact(&hit) || is_loose(&hit)) {
        return None;
    }
    let mut tags = sum_tags(hits.iter().filter(is_exact));
    if tags.is_empty() {
        tags = sum_tags(hits.iter().filter(is_loose));
    }
    let recording_id = hits
        .iter()
        .find(is_exact)
        .or_else(|| {
            hits.iter()
                .filter(is_loose)
                .find(|hit| hit.score >= LOOSE_MATCH_SCORE)
        })
        .map(|hit| hit.id.clone());
    Some(TrackAnswer { recording_id, tags })
}

/// Looks up one group of tracks by the same artist. `known` holds the recording id each track already has.
/// Returns one answer per track (`None`: not answered, ask again later) and, when some are missing, why.
pub(crate) async fn look_up(
    http: &Client,
    group: &[TagCandidate],
    known: &[Option<String>],
    cancel: &CancellationToken,
) -> (Vec<Option<TrackAnswer>>, Option<Stop>) {
    let mut answers = vec![None; group.len()];
    let Some(artist) = group.first().map(|candidate| candidate.artist.as_str()) else {
        return (answers, None);
    };
    let mut seen = HashSet::new();
    let titles: Vec<&str> = group
        .iter()
        .map(|candidate| candidate.title.as_str())
        .filter(|title| seen.insert(exact_key(title)))
        .collect();
    let known = |at: usize| known.get(at).and_then(Option::as_deref);

    let mut hits: Vec<RecordingHit> = Vec::new();
    let mut complete = false;
    // The first page of a single song holds its best matches; more songs share the pages.
    let pages = if titles.len() == 1 { 1 } else { MAX_PAGES };
    let mut stop = None;
    for page in 0..pages {
        let offset = page * RECORDING_SEARCH_PAGE;
        match ask(cancel, || {
            search_musicbrainz_recordings(http, artist, &titles, offset)
        })
        .await
        {
            Ok(found) => {
                complete = found.returned == 0 || offset + found.returned >= found.total;
                hits.extend(found.hits);
            }
            Err(why) => {
                stop = Some(why);
                break;
            }
        }
        let all_tagged = group.iter().enumerate().all(|(at, candidate)| {
            answer_from(candidate, known(at), &hits).is_some_and(|a| !a.tags.is_empty())
        });
        if complete || all_tagged {
            break;
        }
    }

    // A search that broke off still answers for the songs it found tags for.
    let broke_off = stop.is_some();
    let mut throttled = ThrottledItems::default();
    for (at, candidate) in group.iter().enumerate() {
        let mut answer = answer_from(candidate, known(at), &hits);
        if answer.as_ref().is_none_or(|a| a.tags.is_empty()) {
            if broke_off {
                continue;
            }
            match ask_for_one(
                http,
                candidate,
                known(at),
                &hits,
                complete,
                titles.len(),
                cancel,
            )
            .await
            {
                Ok(Some(better)) => answer = Some(better),
                Ok(None) => {}
                Err(why) => {
                    let end = why != Stop::Throttled || throttled.hit().is_some();
                    stop = Some(why);
                    if end {
                        break;
                    }
                    continue;
                }
            }
        }
        answers[at] = Some(answer.unwrap_or_default());
    }
    (answers, stop)
}

/// A second look for a track the group's search gave no tags for: a search of its own when more popular songs
/// crowded it out, then the recording the track's own tags name when no search showed it.
async fn ask_for_one(
    http: &Client,
    candidate: &TagCandidate,
    known: Option<&str>,
    hits: &[RecordingHit],
    complete: bool,
    titles: usize,
    cancel: &CancellationToken,
) -> Result<Option<TrackAnswer>, Stop> {
    let mut answer = answer_from(candidate, known, hits);
    let mut known_seen = known.is_some_and(|id| hits.iter().any(|hit| hit.id == id));
    if answer.is_none() && !complete && titles > 1 {
        let title = [candidate.title.as_str()];
        let own = ask(cancel, || {
            search_musicbrainz_recordings(http, &candidate.artist, &title, 0)
        })
        .await?;
        known_seen |= known.is_some_and(|id| own.hits.iter().any(|hit| hit.id == id));
        answer = answer_from(candidate, known, &own.hits);
    }
    if let Some(id) = known.filter(|_| !known_seen) {
        if answer.as_ref().is_none_or(|a| a.tags.is_empty()) {
            let tags = ask(cancel, || fetch_musicbrainz_recording_tags(http, id)).await?;
            answer = Some(TrackAnswer {
                recording_id: Some(id.to_owned()),
                tags,
            });
        }
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::provider_fetch_tests::ENV_LOCK;
    use boogiebox_db::music::EntityId;
    use serde_json::{json, Value};
    use wiremock::{
        matchers::{method, path, query_param},
        Mock, MockServer, ResponseTemplate,
    };

    const REC: &str = "e8f9b188-f819-4e43-ab0f-4bd26ce9ff56";

    fn song(title: &str) -> TagCandidate {
        TagCandidate {
            track_id: EntityId::Str(title.to_owned()),
            artist_id: None,
            artist: "Artist".to_owned(),
            title: title.to_owned(),
        }
    }

    fn hit(n: u8, title: &str, score: i64, tags: &[(&str, u64)]) -> RecordingHit {
        RecordingHit {
            id: id(n),
            title: title.to_owned(),
            score,
            tags: tags.iter().map(|(t, c)| ((*t).to_owned(), *c)).collect(),
        }
    }

    fn id(n: u8) -> String {
        format!("11111111-1111-4111-8111-1111111111{n:02}")
    }

    fn found(n: u8, title: &str, tags: Value) -> Value {
        json!({ "id": id(n), "score": 100, "title": title, "tags": tags,
                "artist-credit": [{ "name": "Artist" }] })
    }

    fn query(titles: &str) -> String {
        format!("artist:\"Artist\" AND recording:{titles}")
    }

    async fn mount(
        server: &MockServer,
        titles: &str,
        offset: &str,
        total: usize,
        rows: Vec<Value>,
    ) {
        Mock::given(method("GET"))
            .and(path("/recording/"))
            .and(query_param("query", query(titles)))
            .and(query_param("offset", offset))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "count": total, "recordings": rows })),
            )
            .expect(1)
            .mount(server)
            .await;
    }

    fn tags_of(answer: &Option<TrackAnswer>) -> Option<Vec<(String, u64)>> {
        answer.as_ref().map(|a| a.tags.clone())
    }

    #[test]
    fn tags_of_every_recording_with_the_title_add_up_and_versions_only_fill_in() {
        let hits = [
            hit(1, "Teardrop (live)", 100, &[("live", 9)]),
            hit(2, "Teardrop", 95, &[]),
            hit(3, "teardrop", 80, &[("trip hop", 2), ("old", 0)]),
            hit(4, "Teardrop", 70, &[("trip hop", 1), ("electronic", 1)]),
        ];
        let answer = answer_from(&song("Teardrop"), None, &hits).unwrap();
        assert_eq!(answer.recording_id, Some(id(2)), "the exact title wins");
        assert_eq!(
            answer.tags,
            vec![("trip hop".to_owned(), 3), ("electronic".to_owned(), 1)]
        );
        let answer = answer_from(&song("Teardrop"), None, &hits[..2]).unwrap();
        assert_eq!(
            answer.tags,
            vec![("live".to_owned(), 9)],
            "better than none"
        );
        assert_eq!(answer_from(&song("Angel"), None, &hits), None);
    }

    #[test]
    fn a_loose_match_needs_a_high_score_to_name_the_recording_and_a_known_id_always_fits() {
        let hits = [hit(1, "Song (live)", 60, &[("rock", 1)])];
        let answer = answer_from(&song("Song"), None, &hits).unwrap();
        assert_eq!((answer.recording_id, answer.tags.len()), (None, 1));
        let renamed = answer_from(&song("Other Title"), Some(&id(1)), &hits).unwrap();
        assert_eq!(renamed.recording_id, Some(id(1)));
        assert_eq!(
            answer_from(&song("Don\u{2019}t"), None, &[hit(2, "Don't", 50, &[])])
                .unwrap()
                .recording_id,
            Some(id(2))
        );
        // Titles without a letter or digit never match each other loosely.
        assert_eq!(
            answer_from(&song("..."), None, &[hit(3, "?!", 99, &[])]),
            None
        );
    }

    #[tokio::test]
    async fn one_search_answers_for_several_songs_and_a_song_with_no_match_is_empty() {
        let _env = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        mount(
            &server,
            "(\"One\" OR \"Two\" OR \"Three\")",
            "0",
            2,
            vec![
                found(1, "One", json!([{ "name": "rock", "count": 2 }])),
                found(2, "Two", json!([{ "name": "jazz", "count": 1 }])),
            ],
        )
        .await;
        let group = [song("One"), song("Two"), song("one"), song("Three")];
        let (answers, stop) = look_up(&Client::new(), &group, &[], &CancellationToken::new()).await;
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        assert_eq!(stop, None);
        let rock = Some(vec![("rock".to_owned(), 2)]);
        assert_eq!(tags_of(&answers[0]), rock);
        assert_eq!(tags_of(&answers[1]), Some(vec![("jazz".to_owned(), 1)]));
        assert_eq!(tags_of(&answers[2]), rock, "the same song again");
        assert_eq!(answers[3], Some(TrackAnswer::default()));
    }

    #[tokio::test]
    async fn crowded_out_songs_are_found_on_later_pages_then_by_a_search_of_their_own() {
        let _env = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        let both = "(\"Hit\" OR \"Deep Cut\" OR \"Rare\")";
        let filler = |n: u8| vec![found(n, "Hit", json!([{ "name": "pop", "count": 1 }])); 100];
        mount(&server, both, "0", 900, filler(1)).await;
        mount(
            &server,
            both,
            "100",
            900,
            vec![found(2, "Deep Cut", json!([{ "name": "dub", "count": 1 }])); 100],
        )
        .await;
        mount(&server, both, "200", 900, filler(1)).await;
        mount(&server, both, "300", 900, filler(1)).await;
        mount(
            &server,
            "\"Rare\"",
            "0",
            1,
            vec![found(3, "Rare", json!([{ "name": "ambient", "count": 1 }]))],
        )
        .await;
        let group = [song("Hit"), song("Deep Cut"), song("Rare")];
        let (answers, stop) = look_up(&Client::new(), &group, &[], &CancellationToken::new()).await;
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        assert_eq!(stop, None);
        assert_eq!(tags_of(&answers[1]), Some(vec![("dub".to_owned(), 100)]));
        assert_eq!(tags_of(&answers[2]), Some(vec![("ambient".to_owned(), 1)]));
    }

    #[tokio::test]
    async fn a_throttled_later_page_keeps_what_was_found_and_leaves_the_rest_unanswered() {
        let _env = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        mount(
            &server,
            "(\"Hit\" OR \"Deep Cut\")",
            "0",
            200,
            vec![found(1, "Hit", json!([{ "name": "pop", "count": 1 }])); 100],
        )
        .await;
        Mock::given(method("GET"))
            .and(query_param("offset", "100"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let group = [song("Hit"), song("Deep Cut")];
        let (answers, stop) = look_up(&Client::new(), &group, &[], &CancellationToken::new()).await;
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        assert_eq!(stop, Some(Stop::Throttled));
        assert!(answers[0].is_some());
        assert_eq!(answers[1], None, "asked again on a later pass");
    }

    #[tokio::test]
    async fn a_known_recording_no_search_shows_is_looked_up_by_its_id() {
        let _env = ENV_LOCK.lock().await;
        let server = MockServer::start().await;
        std::env::set_var("BOOGIEBOX_MUSICBRAINZ_API_BASE", server.uri());
        mount(&server, "\"Song\"", "0", 0, Vec::new()).await;
        Mock::given(method("GET"))
            .and(path(format!("/recording/{REC}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "tags": [{ "name": "ambient", "count": 2 }] })),
            )
            .expect(1)
            .mount(&server)
            .await;
        let known = [Some(REC.to_owned())];
        let (answers, stop) = look_up(
            &Client::new(),
            &[song("Song")],
            &known,
            &CancellationToken::new(),
        )
        .await;
        std::env::remove_var("BOOGIEBOX_MUSICBRAINZ_API_BASE");
        assert_eq!(stop, None);
        assert_eq!(tags_of(&answers[0]), Some(vec![("ambient".to_owned(), 2)]));
    }

    #[tokio::test]
    async fn a_cancelled_pass_or_an_empty_group_asks_nothing() {
        let cancel = CancellationToken::new();
        assert_eq!(
            look_up(&Client::new(), &[], &[], &cancel).await,
            (vec![], None)
        );
        cancel.cancel();
        assert_eq!(
            look_up(&Client::new(), &[song("Song")], &[], &cancel).await,
            (vec![None], Some(Stop::Interrupted(Outcome::Idle)))
        );
    }
}
