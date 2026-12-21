//! One pace for every MusicBrainz request the server makes. MusicBrainz allows about one request a second per IP
//! address and answers 503 to anything faster, so the background passes (track and artist tags, artist ids) and
//! what a user is waiting for (Refresh Metadata, artist and album About) share one queue. A user's request goes
//! before the background passes' and is sent again (twice at most) if MusicBrainz still says 503.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::LazyLock;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::Instant;

/// Who is waiting for the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    /// Someone has a page open (About, Refresh Metadata).
    Foreground,
    /// A background pass.
    Background,
}

/// Time between two MusicBrainz requests (`BOOGIEBOX_MUSICBRAINZ_DELAY_MS`, default 1.1 s; 0 in unit tests).
pub fn interval() -> Duration {
    let default_ms = if cfg!(test) { 0 } else { 1100 };
    Duration::from_millis(
        std::env::var("BOOGIEBOX_MUSICBRAINZ_DELAY_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(default_ms),
    )
}

/// The queue: when the next request may go, and how many foreground requests are waiting.
pub struct Gate {
    next: Mutex<Option<Instant>>,
    foreground_waiting: AtomicUsize,
}

struct Waiting<'a>(&'a AtomicUsize);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}

impl Gate {
    pub fn new() -> Self {
        Self {
            next: Mutex::new(None),
            foreground_waiting: AtomicUsize::new(0),
        }
    }

    /// Waits for this caller's turn and books the next slot `interval` later. A background caller steps aside
    /// whenever a foreground one is waiting.
    pub async fn wait(&self, priority: Priority, interval: Duration) {
        let _waiting = (priority == Priority::Foreground).then(|| {
            self.foreground_waiting.fetch_add(1, Ordering::SeqCst);
            Waiting(&self.foreground_waiting)
        });
        loop {
            if priority == Priority::Background && self.foreground_waiting() {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
            let mut next = self.next.lock().await;
            if let Some(at) = *next {
                tokio::time::sleep_until(at).await;
            }
            // A foreground request that came in while this one slept goes first.
            if priority == Priority::Background && self.foreground_waiting() {
                continue;
            }
            *next = Some(Instant::now() + interval);
            return;
        }
    }

    /// Keeps every request back for `pause` from now (the server asked for it); a later slot already booked stays.
    async fn hold_off(&self, pause: Duration) {
        let until = Instant::now() + pause;
        let mut next = self.next.lock().await;
        if next.is_none_or(|at| at < until) {
            *next = Some(until);
        }
    }

    fn foreground_waiting(&self) -> bool {
        self.foreground_waiting.load(Ordering::SeqCst) > 0
    }
}

static GATE: LazyLock<Gate> = LazyLock::new(Gate::new);

/// The pause a 429/503 asks for in `Retry-After`, when it gives one in seconds.
pub(crate) fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    if !matches!(response.status().as_u16(), 429 | 503) {
        return None;
    }
    let seconds: u64 = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds))
}

/// The pause MusicBrainz asks for (it sends 1 second), a minute at most.
fn asked_pause(response: &reqwest::Response) -> Option<Duration> {
    retry_after(response).map(|pause| pause.min(Duration::from_secs(60)))
}

/// Sends a MusicBrainz request in its turn. A 429/503 keeps the next request back for as long as its
/// `Retry-After` says, so callers may ask again at once. A foreground request that gets one waits another turn
/// and is sent again, [`FOREGROUND_RETRIES`] times at most.
pub async fn send(
    request: reqwest::RequestBuilder,
    priority: Priority,
) -> reqwest::Result<reqwest::Response> {
    let mut retries = match priority {
        Priority::Foreground => FOREGROUND_RETRIES,
        Priority::Background => 0,
    };
    let mut request = request;
    loop {
        let again = (retries > 0).then(|| request.try_clone()).flatten();
        GATE.wait(priority, interval()).await;
        let response = request.send().await?;
        if let Some(pause) = asked_pause(&response) {
            GATE.hold_off(pause).await;
        }
        match again {
            Some(next) if matches!(response.status().as_u16(), 429 | 503) => {
                request = next;
                retries -= 1;
            }
            _ => return Ok(response),
        }
    }
}

/// How often a foreground request is sent again after a 429/503 (MusicBrainz also limits all BoogieBox servers
/// together by their user agent, so one turn in the queue isn't always enough).
const FOREGROUND_RETRIES: usize = 2;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const STEP: Duration = Duration::from_millis(1100);

    #[tokio::test(start_paused = true)]
    async fn requests_are_spaced_by_the_interval() {
        let gate = Gate::new();
        let start = Instant::now();
        gate.wait(Priority::Background, STEP).await;
        assert_eq!(
            Instant::now() - start,
            Duration::ZERO,
            "the first one goes at once"
        );
        gate.wait(Priority::Background, STEP).await;
        gate.wait(Priority::Foreground, STEP).await;
        assert_eq!(Instant::now() - start, STEP * 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_foreground_request_goes_before_waiting_background_ones() {
        let gate = Arc::new(Gate::new());
        gate.wait(Priority::Background, STEP).await; // the slot after this one is 1.1 s away
        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut tasks = Vec::new();
        for name in ["background 1", "background 2"] {
            let (gate, order) = (gate.clone(), order.clone());
            tasks.push(tokio::spawn(async move {
                gate.wait(Priority::Background, STEP).await;
                order.lock().unwrap().push(name);
            }));
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (fg_gate, fg_order) = (gate.clone(), order.clone());
        tasks.push(tokio::spawn(async move {
            fg_gate.wait(Priority::Foreground, STEP).await;
            fg_order.lock().unwrap().push("foreground");
        }));
        for task in tasks {
            task.await.unwrap();
        }
        let order = order.lock().unwrap();
        assert_eq!(order[0], "foreground", "{order:?}");
        assert_eq!(order.len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_dropped_wait_leaves_the_slot_and_the_count_alone() {
        let gate = Gate::new();
        gate.wait(Priority::Background, STEP).await;
        let waiting = tokio::time::timeout(
            Duration::from_millis(100),
            gate.wait(Priority::Foreground, STEP),
        )
        .await;
        assert!(waiting.is_err(), "still waiting for the slot");
        assert!(!gate.foreground_waiting());
        let start = Instant::now();
        gate.wait(Priority::Background, STEP).await;
        assert_eq!(Instant::now() - start, Duration::from_millis(1000));
    }

    #[tokio::test(start_paused = true)]
    async fn a_pause_the_server_asked_for_moves_the_next_slot_but_never_forward() {
        let gate = Gate::new();
        let start = Instant::now();
        gate.wait(Priority::Background, STEP).await;
        gate.hold_off(Duration::from_secs(1)).await;
        gate.wait(Priority::Background, STEP).await;
        assert_eq!(Instant::now() - start, STEP, "the booked slot was later");
        gate.hold_off(Duration::from_secs(5)).await;
        gate.wait(Priority::Foreground, STEP).await;
        assert_eq!(Instant::now() - start, STEP + Duration::from_secs(5));
    }

    #[test]
    fn only_a_throttle_with_retry_after_asks_for_a_pause() {
        let response = |status: u16, retry_after: Option<&str>| {
            let mut builder = axum::http::Response::builder().status(status);
            if let Some(value) = retry_after {
                builder = builder.header("Retry-After", value);
            }
            reqwest::Response::from(builder.body("").unwrap())
        };
        let pause = |status, value| asked_pause(&response(status, value));
        assert_eq!(pause(503, Some("1")), Some(Duration::from_secs(1)));
        assert_eq!(pause(429, Some("9999")), Some(Duration::from_secs(60)));
        assert_eq!(pause(503, None), None);
        assert_eq!(pause(503, Some("Mon, 21 Dec 2026 10:00:00 GMT")), None);
        assert_eq!(pause(200, Some("1")), None);
    }

    #[tokio::test]
    async fn a_foreground_request_is_sent_again_after_a_503_and_a_background_one_is_not() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/busy"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/busy"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let client = reqwest::Client::new();
        let url = format!("{}/busy", server.uri());
        let response = send(client.get(&url), Priority::Foreground).await.unwrap();
        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(server.received_requests().await.unwrap().len(), 3);

        server.reset().await;
        Mock::given(method("GET"))
            .and(path("/busy"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let response = send(client.get(&url), Priority::Background).await.unwrap();
        assert_eq!(response.status().as_u16(), 503);
        let response = send(client.get(&url), Priority::Foreground).await.unwrap();
        assert_eq!(
            response.status().as_u16(),
            503,
            "gives up after the retries"
        );
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            1 + 1 + FOREGROUND_RETRIES
        );
    }
}
