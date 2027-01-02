//! Guest jukebox (ADR-0018): people on the network ask for songs on a Play On speaker, without an account.
//!
//! Everything lives in memory: one jukebox per speaker, held by the user who is using it. A guest gets a random pass
//! that only the `/api/jukebox/guest/*` routes know. Codes and passes are kept as hashes. Requests go into the host's
//! Play On session ([`Command::EnqueueRequest`]), which decides their place.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rand::Rng;
use rusqlite::Connection;
use serde::Serialize;
use tokio::{
    sync::broadcast::{self, error::RecvError},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

use crate::remote::{
    queue::{QueueEntry, QueueItem},
    session::{Command, Controller, SessionError, SessionHandle, SessionState, SessionStatus},
    RemoteEvent, RemoteManager,
};

/// The admin's switch (off unless `true`).
pub const SETTING: &str = "guestJukeboxEnabled";
/// A jukebox ends by itself after this long.
pub const LIFETIME: Duration = Duration::from_secs(12 * 60 * 60);
/// Guests per jukebox.
pub const MAX_GUESTS: usize = 30;
/// Waiting songs per guest.
pub const MAX_WAITING_PER_GUEST: usize = 3;
/// Waiting songs per jukebox.
pub const MAX_WAITING: usize = 50;
/// Upcoming songs a guest sees.
pub const SHOWN_NEXT: usize = 10;
/// A song can't be asked for again this soon after it played.
pub const RECENT: Duration = Duration::from_secs(30 * 60);
/// Joins per address and minute.
pub const JOINS_PER_MINUTE: usize = 10;
/// Searches per guest and second.
pub const SEARCHES_PER_SECOND: usize = 2;
/// Open event streams per guest (a phone that reconnects may hold two for a while).
pub const MAX_STREAMS_PER_GUEST: usize = 4;
/// With every place taken, a guest not seen for this long and with nothing waiting makes room.
const IDLE_GUEST: Duration = Duration::from_secs(60 * 60);
/// Longest guest name, in characters.
pub const MAX_NAME_CHARS: usize = 24;

/// True when an admin allows jukeboxes and Play On is on.
pub fn is_enabled(conn: &Connection) -> bool {
    crate::remote::read_remote_settings(conn).enabled
        && boogiebox_db::artwork::get_setting(conn, SETTING).as_deref() == Some("true")
}

/// A usable guest name: trimmed, 1 to 24 characters, nothing invisible that could disturb a list.
pub fn clean_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let fits = (1..=MAX_NAME_CHARS).contains(&name.chars().count());
    (fits && !name.chars().any(hidden)).then(|| name.to_owned())
}

/// Why something was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The user doesn't have a session of their own on this speaker.
    NoSession,
    /// No such jukebox, guest or request (any more).
    Ended,
    /// Every guest place is taken.
    TooManyGuests,
    /// The song is playing, among the next ones, or already asked for.
    AlreadyQueued,
    /// The song played in the last half hour.
    PlayedRecently,
    /// The guest's songs still wait.
    TooManyWaiting,
    /// The whole jukebox has enough waiting.
    QueueFull,
    /// The request isn't waiting any more.
    NotWaiting,
    /// The speaker didn't take it.
    Speaker,
}

/// A song as guests and the host's panel see it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongView {
    /// Track id.
    pub id: String,
    /// Title.
    pub title: String,
    /// Artist.
    pub artist: Option<String>,
    /// Album.
    pub album: Option<String>,
    /// Album id, for the cover.
    pub album_id: Option<String>,
    /// Length (s).
    pub duration: Option<f64>,
}

impl From<&QueueItem> for SongView {
    fn from(item: &QueueItem) -> Self {
        match item {
            QueueItem::Track {
                id,
                title,
                artist,
                album,
                album_id,
                duration,
                ..
            } => SongView {
                id: id.clone(),
                title: title.clone(),
                artist: artist.clone(),
                album: album.clone(),
                album_id: album_id.clone(),
                duration: *duration,
            },
            QueueItem::Mix {
                id,
                title,
                duration,
            } => SongView {
                id: id.clone(),
                title: title.clone(),
                artist: None,
                album: None,
                album_id: None,
                duration: *duration,
            },
        }
    }
}

/// An upcoming song.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextView {
    /// The song.
    #[serde(flatten)]
    pub song: SongView,
    /// This guest asked for it.
    pub mine: bool,
}

/// Where a request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RequestStatus {
    /// In the queue.
    Added,
    /// The host has to approve it.
    Waiting,
}

/// One of the guest's own requests.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestView {
    /// Id for withdrawing it.
    pub request_id: String,
    /// Status.
    pub status: RequestStatus,
    /// The song.
    pub song: SongView,
}

/// What a guest's page shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuestView {
    /// The guest's name.
    pub name: String,
    /// Songs that may wait per guest.
    pub max_waiting: usize,
    /// The current song, while there is one.
    pub now_playing: Option<SongView>,
    /// It is paused.
    pub paused: bool,
    /// The next songs.
    pub up_next: Vec<NextView>,
    /// The guest's own requests.
    pub requests: Vec<RequestView>,
}

/// A guest in the host's panel.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostGuest {
    /// Guest id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Songs waiting, approved or not.
    pub waiting: usize,
}

/// A request the host has to decide on.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostRequest {
    /// Request id.
    pub id: u64,
    /// Who asked.
    pub guest_id: String,
    /// Their name.
    pub name: String,
    /// The song.
    pub song: SongView,
}

/// What the host's panel shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostView {
    /// Every request needs the host's approval.
    pub approve: bool,
    /// Changes with every new code, so a panel that shows an older one notices.
    pub code_number: u64,
    /// When the jukebox ends by itself (ms since epoch).
    pub expires_at_ms: u64,
    /// Guests, in the order they came.
    pub guests: Vec<HostGuest>,
    /// Requests waiting for the host.
    pub pending: Vec<HostRequest>,
}

/// A guest known by their pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestRef {
    /// The speaker.
    pub udn: String,
    /// The guest's public id.
    pub guest_id: String,
    box_id: u64,
}

/// A new pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Joined {
    /// The pass itself; only its hash stays here.
    pub pass: String,
    /// How long it can be valid.
    pub expires_in: Duration,
}

struct Guest {
    id: String,
    pass_hash: String,
    name: String,
    seen: Instant,
    searches: Vec<Instant>,
    /// One more holder per open event stream.
    streams: Arc<()>,
}

struct Pending {
    id: u64,
    guest_id: String,
    item: QueueItem,
}

struct Jukebox {
    id: u64,
    host: Controller,
    remote: RemoteManager,
    code_hash: String,
    code_number: u64,
    approve: bool,
    expires_at: Instant,
    expires_at_ms: u64,
    guests: Vec<Guest>,
    pending: Vec<Pending>,
    /// What plays now, and what played before with the time it ended.
    current: Option<String>,
    recent: Vec<(String, Instant)>,
    /// Requests are checked and placed one at a time, so the limits hold.
    placing: Arc<tokio::sync::Mutex<()>>,
    cancel: CancellationToken,
}

impl Jukebox {
    fn guest(&self, id: &str) -> Option<&Guest> {
        self.guests.iter().find(|g| g.id == id)
    }

    fn pending_of(&self, guest_id: &str) -> usize {
        self.pending
            .iter()
            .filter(|p| p.guest_id == guest_id)
            .count()
    }
}

struct Inner {
    boxes: Mutex<HashMap<String, Jukebox>>,
    /// Speaker whose jukebox changed.
    changes: broadcast::Sender<String>,
    joins: Mutex<HashMap<IpAddr, Vec<Instant>>>,
    lifetime: Duration,
    next_id: std::sync::atomic::AtomicU64,
}

/// Open jukeboxes, kept in `AppState`.
#[derive(Clone)]
pub struct JukeboxManager(Arc<Inner>);

impl Default for JukeboxManager {
    fn default() -> Self {
        Self::with_lifetime(LIFETIME)
    }
}

impl std::fmt::Debug for JukeboxManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JukeboxManager")
            .field("open", &self.boxes().len())
            .finish()
    }
}

fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    rand::rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn hash(secret: &str) -> String {
    hex::encode(<sha2::Sha256 as sha2::Digest>::digest(secret.as_bytes()))
}

/// Records a use at `now` unless `max` were recorded within `window`.
fn allow(uses: &mut Vec<Instant>, max: usize, window: Duration) -> bool {
    let now = Instant::now();
    uses.retain(|t| now.duration_since(*t) < window);
    let allowed = uses.len() < max;
    if allowed {
        uses.push(now);
    }
    allowed
}

fn track_id(item: &QueueItem) -> Option<&str> {
    match item {
        QueueItem::Track { id, .. } => Some(id),
        QueueItem::Mix { .. } => None,
    }
}

/// The current entry (`None` once the music has stopped) and the ones after it.
fn current_and_next(s: &SessionState) -> (Option<&QueueEntry>, &[QueueEntry]) {
    let at = s
        .current_qid
        .and_then(|q| s.queue.iter().position(|e| e.qid == q));
    let current = at
        .filter(|_| !matches!(s.status, SessionStatus::Stopped | SessionStatus::Idle))
        .map(|i| &s.queue[i]);
    (current, &s.queue[at.map_or(0, |i| i + 1)..])
}

fn asked_by<'a>(
    entries: &'a [QueueEntry],
    guest_id: &'a str,
) -> impl Iterator<Item = &'a QueueEntry> {
    entries.iter().filter(move |e| {
        e.requested_by
            .as_ref()
            .is_some_and(|r| r.guest_id == guest_id)
    })
}

impl JukeboxManager {
    /// A manager whose jukeboxes last `lifetime`.
    pub fn with_lifetime(lifetime: Duration) -> Self {
        Self(Arc::new(Inner {
            boxes: Mutex::default(),
            changes: broadcast::channel(64).0,
            joins: Mutex::default(),
            lifetime,
            next_id: std::sync::atomic::AtomicU64::new(1),
        }))
    }

    fn boxes(&self) -> MutexGuard<'_, HashMap<String, Jukebox>> {
        self.0.boxes.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Tells guests' pages (and, for changes the host cares about, the host) to look again.
    fn changed(&self, udn: &str, host: Option<(&RemoteManager, &str)>) {
        let _ = self.0.changes.send(udn.to_owned());
        if let Some((remote, host_user_id)) = host {
            remote.notify(RemoteEvent::Jukebox {
                udn: udn.to_owned(),
                host_user_id: host_user_id.to_owned(),
            });
        }
    }

    // ── host ─────────────────────────────────────────────────────────────────

    /// Opens a jukebox on the speaker `host` is using and returns its code. When it is already open, its guests stay
    /// and the old code stops working: only its hash is kept, so it can't be shown again.
    pub fn start(
        &self,
        remote: &RemoteManager,
        udn: &str,
        host: &Controller,
        approve: Option<bool>,
    ) -> Result<String, Refusal> {
        let session = remote.session(udn).ok_or(Refusal::NoSession)?;
        if session.snapshot().owner_user_id.as_deref() != Some(host.user_id.as_str()) {
            return Err(Refusal::NoSession);
        }
        let code = random_hex::<16>();
        let number = || {
            self.0
                .next_id
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        };
        let other = self
            .boxes()
            .get(udn)
            .filter(|b| b.host.user_id != host.user_id)
            .map(|b| b.id);
        if let Some(id) = other {
            self.end(udn, Some(id));
        }
        let opened = {
            let mut boxes = self.boxes();
            if let Some(b) = boxes.get_mut(udn) {
                b.code_hash = hash(&code);
                b.code_number = number();
                b.approve = approve.unwrap_or(b.approve);
                None
            } else {
                let id = number();
                let cancel = CancellationToken::new();
                let ends = SystemTime::now() + self.0.lifetime;
                boxes.insert(
                    udn.to_owned(),
                    Jukebox {
                        id,
                        host: host.clone(),
                        remote: remote.clone(),
                        code_hash: hash(&code),
                        code_number: number(),
                        approve: approve.unwrap_or(false),
                        expires_at: Instant::now() + self.0.lifetime,
                        expires_at_ms: ends
                            .duration_since(UNIX_EPOCH)
                            .map_or(0, |d| d.as_millis() as u64),
                        guests: Vec::new(),
                        pending: Vec::new(),
                        current: None,
                        recent: Vec::new(),
                        placing: Arc::default(),
                        cancel: cancel.clone(),
                    },
                );
                Some((id, cancel))
            }
        };
        if let Some((id, cancel)) = opened {
            tracing::info!(target: "remote", udn, "Guest jukebox opened");
            // Subscribed before the first look, so nothing in between is missed.
            let events = remote.subscribe();
            self.look(udn, id);
            tokio::spawn(self.clone().watch(udn.to_owned(), id, events, cancel));
        }
        self.changed(udn, Some((remote, &host.user_id)));
        Ok(code)
    }

    /// Ends the jukebox when its time is up or the speaker is no longer the host's, and keeps track of what played.
    async fn watch(
        self,
        udn: String,
        id: u64,
        mut events: broadcast::Receiver<RemoteEvent>,
        cancel: CancellationToken,
    ) {
        let expires = tokio::time::sleep(self.0.lifetime);
        tokio::pin!(expires);
        loop {
            let event = tokio::select! {
                _ = cancel.cancelled() => return,
                _ = &mut expires => {
                    self.end(&udn, Some(id));
                    return;
                }
                e = events.recv() => e,
            };
            match event {
                Ok(RemoteEvent::SessionEnded { udn: ended }) if ended == udn => {
                    self.end(&udn, Some(id));
                }
                Ok(RemoteEvent::Session { ref state }) if state.udn == udn => self.look(&udn, id),
                // Play On was stopped or restarted, or events were missed.
                Ok(RemoteEvent::Renderers) | Err(RecvError::Lagged(_)) => self.look(&udn, id),
                Err(RecvError::Closed) => self.end(&udn, Some(id)),
                Ok(_) => {}
            }
        }
    }

    /// Compares the jukebox with its session.
    fn look(&self, udn: &str, id: u64) {
        let Some((remote, host)) = self
            .boxes()
            .get(udn)
            .filter(|b| b.id == id)
            .map(|b| (b.remote.clone(), b.host.user_id.clone()))
        else {
            return;
        };
        let state = remote
            .session(udn)
            .map(|s| s.snapshot())
            .filter(|s| s.owner_user_id.as_deref() == Some(host.as_str()));
        let Some(state) = state else {
            self.end(udn, Some(id));
            return;
        };
        let playing = current_and_next(&state)
            .0
            .and_then(|e| track_id(&e.item))
            .map(str::to_owned);
        if let Some(b) = self.boxes().get_mut(udn).filter(|b| b.id == id) {
            b.recent.retain(|(_, at)| at.elapsed() < RECENT);
            if b.current != playing {
                let over = std::mem::replace(&mut b.current, playing);
                b.recent.extend(over.map(|t| (t, Instant::now())));
            }
        }
        // Waiting counts in the host's panel follow the queue, which the host sees anyway.
        self.changed(udn, None);
    }

    /// Ends the jukebox on `udn` (only the one with `id`, when given): its code and passes stop working at once and
    /// its waiting requests leave the queue.
    fn end(&self, udn: &str, id: Option<u64>) {
        let ended = {
            let mut boxes = self.boxes();
            match boxes.get(udn) {
                Some(b) if id.is_none_or(|id| id == b.id) => boxes.remove(udn),
                _ => None,
            }
        };
        let Some(b) = ended else { return };
        b.cancel.cancel();
        tracing::info!(target: "remote", udn, "Guest jukebox ended");
        if let Some(session) = b.remote.session(udn) {
            tokio::spawn(drop_requests(session, b.host.clone(), None, None));
        }
        self.changed(udn, Some((&b.remote, &b.host.user_id)));
    }

    fn end_if(&self, which: impl Fn(&Jukebox) -> bool) {
        let ids: Vec<(String, u64)> = self
            .boxes()
            .iter()
            .filter(|(_, b)| which(b))
            .map(|(udn, b)| (udn.clone(), b.id))
            .collect();
        for (udn, id) in ids {
            self.end(&udn, Some(id));
        }
    }

    /// Ends every jukebox (switched off by an admin, database switch).
    pub fn end_all(&self) {
        self.end_if(|_| true);
    }

    /// Ends the jukeboxes of a user who was removed.
    pub fn end_of_host(&self, user_id: &str) {
        self.end_if(|b| b.host.user_id == user_id);
    }

    /// Runs `f` on the user's own jukebox.
    fn own<T>(&self, udn: &str, user_id: &str, f: impl FnOnce(&mut Jukebox) -> T) -> Option<T> {
        self.boxes()
            .get_mut(udn)
            .filter(|b| b.host.user_id == user_id)
            .map(f)
    }

    /// Ends the user's own jukebox.
    pub fn end_own(&self, udn: &str, user_id: &str) -> Result<(), Refusal> {
        let id = self.own(udn, user_id, |b| b.id).ok_or(Refusal::Ended)?;
        self.end(udn, Some(id));
        Ok(())
    }

    /// Switches approval on or off. Requests already waiting for the host still do.
    pub fn set_approve(&self, udn: &str, user_id: &str, approve: bool) -> Result<(), Refusal> {
        let remote = self
            .own(udn, user_id, |b| {
                b.approve = approve;
                b.remote.clone()
            })
            .ok_or(Refusal::Ended)?;
        self.changed(udn, Some((&remote, user_id)));
        Ok(())
    }

    /// The host's panel, `None` when this user has no jukebox on the speaker.
    pub fn host_view(&self, udn: &str, user_id: &str) -> Option<HostView> {
        let remote = self.own(udn, user_id, |b| b.remote.clone())?;
        let state = remote.session(udn).map(|s| s.snapshot());
        let next = state.as_ref().map_or(&[][..], |s| current_and_next(s).1);
        self.own(udn, user_id, |b| HostView {
            approve: b.approve,
            code_number: b.code_number,
            expires_at_ms: b.expires_at_ms,
            guests: b
                .guests
                .iter()
                .map(|g| HostGuest {
                    id: g.id.clone(),
                    name: g.name.clone(),
                    waiting: b.pending_of(&g.id) + asked_by(next, &g.id).count(),
                })
                .collect(),
            pending: b
                .pending
                .iter()
                .filter_map(|p| {
                    Some(HostRequest {
                        id: p.id,
                        guest_id: p.guest_id.clone(),
                        name: b.guest(&p.guest_id)?.name.clone(),
                        song: SongView::from(&p.item),
                    })
                })
                .collect(),
        })
    }

    /// Puts a waiting request into the queue, or forgets it.
    pub async fn decide(
        &self,
        udn: &str,
        user_id: &str,
        request: u64,
        approve: bool,
    ) -> Result<(), Refusal> {
        let placing = self
            .own(udn, user_id, |b| b.placing.clone())
            .ok_or(Refusal::Ended)?;
        let _one_at_a_time = placing.lock().await;
        let (id, remote, pending) = self
            .own(udn, user_id, |b| {
                let at = b.pending.iter().position(|p| p.id == request)?;
                Some((b.id, b.remote.clone(), b.pending.remove(at)))
            })
            .ok_or(Refusal::Ended)?
            .ok_or(Refusal::NotWaiting)?;
        let result = if approve {
            self.place(udn, id, &pending.guest_id, pending.item.clone())
                .await
        } else {
            Ok(())
        };
        if result == Err(Refusal::Speaker) {
            // Still there to try again.
            self.own(udn, user_id, |b| {
                let at = b.pending.partition_point(|p| p.id < pending.id);
                b.pending.insert(at, pending);
            });
        }
        self.changed(udn, Some((&remote, user_id)));
        result
    }

    /// Takes a guest's pass and waiting songs away. Nothing stops them from scanning the code again.
    pub async fn block(&self, udn: &str, user_id: &str, guest_id: &str) -> Result<(), Refusal> {
        let (remote, host) = self
            .own(udn, user_id, |b| {
                let before = b.guests.len();
                b.guests.retain(|g| g.id != guest_id);
                b.pending.retain(|p| p.guest_id != guest_id);
                (b.guests.len() < before).then(|| (b.remote.clone(), b.host.clone()))
            })
            .flatten()
            .ok_or(Refusal::Ended)?;
        if let Some(session) = remote.session(udn) {
            drop_requests(session, host, Some(guest_id.to_owned()), None).await;
        }
        self.changed(udn, Some((&remote, user_id)));
        Ok(())
    }

    // ── guests ───────────────────────────────────────────────────────────────

    /// Rate limit for joining, per address. Wrong codes count too.
    pub fn allow_join(&self, from: IpAddr) -> bool {
        let window = Duration::from_secs(60);
        let mut joins = self.0.joins.lock().unwrap_or_else(|p| p.into_inner());
        if joins.len() > 1000 {
            joins.retain(|_, uses| uses.iter().any(|t| t.elapsed() < window));
        }
        allow(joins.entry(from).or_default(), JOINS_PER_MINUTE, window)
    }

    /// Exchanges the code for a pass. A phone that scans again keeps its place and may change its name.
    pub fn join(&self, code: &str, name: &str, old_pass: Option<&str>) -> Result<Joined, Refusal> {
        let code_hash = hash(code);
        let udn = self
            .boxes()
            .iter()
            .find(|(_, b)| b.code_hash == code_hash && b.expires_at > Instant::now())
            .map(|(udn, _)| udn.clone())
            .ok_or(Refusal::Ended)?;
        let busy = self.guests_with_songs(&udn);
        let pass = random_hex::<16>();
        let (joined, remote, host) = {
            let mut boxes = self.boxes();
            let b = boxes
                .get_mut(&udn)
                .filter(|b| b.code_hash == code_hash)
                .ok_or(Refusal::Ended)?;
            let old_hash = old_pass.map(hash);
            if let Some(g) = b
                .guests
                .iter_mut()
                .find(|g| Some(&g.pass_hash) == old_hash.as_ref())
            {
                g.pass_hash = hash(&pass);
                g.name = name.to_owned();
                g.seen = Instant::now();
            } else {
                if b.guests.len() >= MAX_GUESTS {
                    let idle = b
                        .guests
                        .iter()
                        .position(|g| {
                            g.seen.elapsed() > IDLE_GUEST
                                && Arc::strong_count(&g.streams) == 1
                                && !busy.contains(&g.id)
                                && b.pending_of(&g.id) == 0
                        })
                        .ok_or(Refusal::TooManyGuests)?;
                    b.guests.remove(idle);
                }
                b.guests.push(Guest {
                    id: random_hex::<8>(),
                    pass_hash: hash(&pass),
                    name: name.to_owned(),
                    seen: Instant::now(),
                    searches: Vec::new(),
                    streams: Arc::default(),
                });
            }
            let joined = Joined {
                pass,
                expires_in: b.expires_at.saturating_duration_since(Instant::now()),
            };
            (joined, b.remote.clone(), b.host.user_id.clone())
        };
        self.changed(&udn, Some((&remote, &host)));
        Ok(joined)
    }

    fn guests_with_songs(&self, udn: &str) -> Vec<String> {
        let remote = self.boxes().get(udn).map(|b| b.remote.clone());
        let Some(session) = remote.and_then(|r| r.session(udn)) else {
            return Vec::new();
        };
        session
            .snapshot()
            .queue
            .into_iter()
            .filter_map(|e| e.requested_by.map(|r| r.guest_id))
            .collect()
    }

    /// The guest behind a pass.
    pub fn guest(&self, pass: &str) -> Option<GuestRef> {
        let pass_hash = hash(pass);
        let now = Instant::now();
        self.boxes()
            .iter_mut()
            .filter(|(_, b)| b.expires_at > now)
            .find_map(|(udn, b)| {
                let box_id = b.id;
                let g = b.guests.iter_mut().find(|g| g.pass_hash == pass_hash)?;
                g.seen = now;
                Some(GuestRef {
                    udn: udn.clone(),
                    guest_id: g.id.clone(),
                    box_id,
                })
            })
    }

    /// Runs `f` on the guest's jukebox, `None` once it ended or the guest was blocked.
    fn with_guest<T>(
        &self,
        guest: &GuestRef,
        f: impl FnOnce(&mut Jukebox) -> Option<T>,
    ) -> Option<T> {
        let mut boxes = self.boxes();
        let b = boxes
            .get_mut(&guest.udn)
            .filter(|b| b.id == guest.box_id && b.guest(&guest.guest_id).is_some())?;
        f(b)
    }

    /// Rate limit for searches.
    pub fn allow_search(&self, guest: &GuestRef) -> bool {
        self.with_guest(guest, |b| {
            let g = b.guests.iter_mut().find(|g| g.id == guest.guest_id)?;
            Some(allow(
                &mut g.searches,
                SEARCHES_PER_SECOND,
                Duration::from_secs(1),
            ))
        })
        .unwrap_or(false)
    }

    /// Changes of any jukebox (by speaker), and a slot to hold while listening. `None` with too many open.
    pub fn listen(&self, guest: &GuestRef) -> Option<(broadcast::Receiver<String>, Arc<()>)> {
        let rx = self.0.changes.subscribe();
        self.with_guest(guest, |b| {
            let slot = b.guest(&guest.guest_id)?.streams.clone();
            // The guest's own, this one, and the others.
            (Arc::strong_count(&slot) <= MAX_STREAMS_PER_GUEST + 1).then_some((rx, slot))
        })
    }

    /// What the guest's page shows, `None` once the jukebox ended or the guest was blocked.
    pub fn guest_view(&self, guest: &GuestRef) -> Option<GuestView> {
        let remote = self.with_guest(guest, |b| Some(b.remote.clone()))?;
        let state = remote.session(&guest.udn)?.snapshot();
        let (current, next) = current_and_next(&state);
        self.with_guest(guest, |b| {
            let added = asked_by(next, &guest.guest_id).map(|e| RequestView {
                request_id: format!("q{}", e.qid),
                status: RequestStatus::Added,
                song: SongView::from(&e.item),
            });
            let waiting = b
                .pending
                .iter()
                .filter(|p| p.guest_id == guest.guest_id)
                .map(|p| RequestView {
                    request_id: format!("p{}", p.id),
                    status: RequestStatus::Waiting,
                    song: SongView::from(&p.item),
                });
            Some(GuestView {
                name: b.guest(&guest.guest_id)?.name.clone(),
                max_waiting: MAX_WAITING_PER_GUEST,
                now_playing: current.map(|e| SongView::from(&e.item)),
                paused: state.status == SessionStatus::Paused,
                up_next: next
                    .iter()
                    .take(SHOWN_NEXT)
                    .map(|e| NextView {
                        song: SongView::from(&e.item),
                        mine: e
                            .requested_by
                            .as_ref()
                            .is_some_and(|r| r.guest_id == guest.guest_id),
                    })
                    .collect(),
                requests: added.chain(waiting).collect(),
            })
        })
    }

    /// A guest asks for a song.
    pub async fn request(
        &self,
        guest: &GuestRef,
        item: QueueItem,
    ) -> Result<RequestStatus, Refusal> {
        let (placing, remote, host) = self
            .with_guest(guest, |b| {
                Some((b.placing.clone(), b.remote.clone(), b.host.user_id.clone()))
            })
            .ok_or(Refusal::Ended)?;
        let _one_at_a_time = placing.lock().await;
        let state = remote.session(&guest.udn).ok_or(Refusal::Ended)?.snapshot();
        let (current, next) = current_and_next(&state);
        let asked = track_id(&item);
        let waits = self
            .with_guest(guest, |b| {
                let same = |other: &QueueItem| track_id(other) == asked;
                let requested = next.iter().filter(|e| e.requested_by.is_some());
                Some(
                    if current
                        .into_iter()
                        .chain(next.iter().take(SHOWN_NEXT))
                        .chain(requested.clone())
                        .any(|e| same(&e.item))
                        || b.pending.iter().any(|p| same(&p.item))
                    {
                        Err(Refusal::AlreadyQueued)
                    } else if b
                        .recent
                        .iter()
                        .any(|(t, at)| Some(t.as_str()) == asked && at.elapsed() < RECENT)
                    {
                        Err(Refusal::PlayedRecently)
                    } else if b.pending_of(&guest.guest_id)
                        + asked_by(next, &guest.guest_id).count()
                        >= MAX_WAITING_PER_GUEST
                    {
                        Err(Refusal::TooManyWaiting)
                    } else if b.pending.len() + requested.count() >= MAX_WAITING {
                        Err(Refusal::QueueFull)
                    } else if b.approve {
                        b.pending.push(Pending {
                            id: self
                                .0
                                .next_id
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                            guest_id: guest.guest_id.clone(),
                            item: item.clone(),
                        });
                        Ok(true)
                    } else {
                        Ok(false)
                    },
                )
            })
            .ok_or(Refusal::Ended)??;
        if waits {
            self.changed(&guest.udn, Some((&remote, &host)));
            return Ok(RequestStatus::Waiting);
        }
        self.place(&guest.udn, guest.box_id, &guest.guest_id, item)
            .await?;
        self.changed(&guest.udn, Some((&remote, &host)));
        Ok(RequestStatus::Added)
    }

    /// Hands a request to the speaker's session in the host's name.
    async fn place(
        &self,
        udn: &str,
        box_id: u64,
        guest_id: &str,
        item: QueueItem,
    ) -> Result<(), Refusal> {
        let guest = GuestRef {
            udn: udn.to_owned(),
            guest_id: guest_id.to_owned(),
            box_id,
        };
        let (session, host, name) = self
            .with_guest(&guest, |b| {
                let name = b.guest(guest_id)?.name.clone();
                Some((b.remote.session(udn)?, b.host.clone(), name))
            })
            .ok_or(Refusal::Ended)?;
        let cmd = Command::EnqueueRequest {
            item,
            guest_id: guest_id.to_owned(),
            name,
        };
        match session.send(cmd, host.clone(), false).await {
            Ok(_) => {}
            Err(SessionError::InUse(_) | SessionError::Ended) => {
                self.end(udn, Some(box_id));
                return Err(Refusal::Ended);
            }
            Err(e) => {
                tracing::warn!(target: "remote", udn, error = ?e, "The speaker refused a guest's request");
                return Err(Refusal::Speaker);
            }
        }
        // Ended or blocked while the song was on its way: that cleared the queue before it arrived.
        if self.with_guest(&guest, |_| Some(())).is_none() {
            drop_requests(session, host, Some(guest_id.to_owned()), None).await;
            return Err(Refusal::Ended);
        }
        Ok(())
    }

    /// A guest takes back a song of their own that is still waiting.
    pub async fn withdraw(&self, guest: &GuestRef, request_id: &str) -> Result<(), Refusal> {
        let number = |prefix| {
            request_id
                .strip_prefix(prefix)
                .and_then(|n: &str| n.parse::<u64>().ok())
        };
        let (remote, host, forgotten) = self
            .with_guest(guest, |b| {
                let before = b.pending.len();
                let id = number("p");
                b.pending
                    .retain(|p| Some(p.id) != id || p.guest_id != guest.guest_id);
                let forgotten = b.pending.len() < before;
                Some((b.remote.clone(), b.host.clone(), forgotten))
            })
            .ok_or(Refusal::Ended)?;
        if !forgotten {
            let qid = number("q").ok_or(Refusal::NotWaiting)?;
            let session = remote.session(&guest.udn).ok_or(Refusal::Ended)?;
            let own = Some(guest.guest_id.clone());
            if !drop_requests(session, host.clone(), own, Some(qid)).await {
                return Err(Refusal::NotWaiting);
            }
        }
        self.changed(&guest.udn, Some((&remote, &host.user_id)));
        Ok(())
    }
}

/// Takes waiting requests out of the session's queue. False when there was nothing like it.
async fn drop_requests(
    session: SessionHandle,
    host: Controller,
    guest_id: Option<String>,
    qid: Option<u64>,
) -> bool {
    let cmd = Command::DropRequests { guest_id, qid };
    session.send(cmd, host, false).await.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_short_and_visible() {
        assert_eq!(clean_name("  Sam ").as_deref(), Some("Sam"));
        assert_eq!(clean_name("Zoë 🎉").as_deref(), Some("Zoë 🎉"));
        assert!(clean_name(&"é".repeat(24)).is_some());
        for bad in ["", "   ", "a\nb", "a\u{202e}b", "\u{200b}", &"x".repeat(25)] {
            assert_eq!(clean_name(bad), None, "{bad:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn limits_count_within_their_window() {
        let mut uses = Vec::new();
        let second = Duration::from_secs(1);
        assert!(allow(&mut uses, 2, second) && allow(&mut uses, 2, second));
        assert!(!allow(&mut uses, 2, second));
        tokio::time::advance(second).await;
        assert!(allow(&mut uses, 2, second));

        let manager = JukeboxManager::default();
        let (a, b) = ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());
        for _ in 0..JOINS_PER_MINUTE {
            assert!(manager.allow_join(a));
        }
        assert!(!manager.allow_join(a) && manager.allow_join(b));
        tokio::time::advance(Duration::from_secs(61)).await;
        assert!(manager.allow_join(a));
    }

    #[test]
    fn the_switch_is_off_unless_set_and_needs_play_on() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT, updated_at TEXT);",
        )
        .unwrap();
        assert!(!is_enabled(&conn));
        boogiebox_db::upsert_setting(&conn, SETTING, "true").unwrap();
        assert!(is_enabled(&conn));
        boogiebox_db::upsert_setting(&conn, "remotePlaybackEnabled", "false").unwrap();
        assert!(!is_enabled(&conn));
    }
}
