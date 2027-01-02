//! Pure queue logic for a renderer session: play order, shuffle, repeat, and edits. No I/O.

use serde::{Deserialize, Serialize};

/// What a queue entry plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum QueueItem {
    /// A library track.
    #[serde(rename_all = "camelCase")]
    Track {
        /// Track id.
        id: String,
        /// Title.
        title: String,
        /// Artist.
        artist: Option<String>,
        /// Album.
        album: Option<String>,
        /// Album id (artwork).
        album_id: Option<String>,
        /// Duration in seconds.
        duration: Option<f64>,
        /// Artist Radio "why is this playing" reason, passed through for the UI.
        #[serde(skip_serializing_if = "Option::is_none")]
        radio_reason: Option<serde_json::Value>,
    },
    /// A rendered BoogieMix output.
    #[serde(rename_all = "camelCase")]
    Mix {
        /// Output id.
        id: String,
        /// Mix name.
        title: String,
        /// Duration in seconds.
        duration: Option<f64>,
    },
}

impl QueueItem {
    /// Display title.
    pub fn title(&self) -> &str {
        match self {
            QueueItem::Track { title, .. } | QueueItem::Mix { title, .. } => title,
        }
    }

    /// Known duration in seconds.
    pub fn duration(&self) -> Option<f64> {
        match self {
            QueueItem::Track { duration, .. } | QueueItem::Mix { duration, .. } => *duration,
        }
    }
}

/// The jukebox guest who asked for an entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Requester {
    /// Guest id. Everyone who sees the queue sees it, so it must never be usable as the guest's pass.
    pub guest_id: String,
    /// The name the guest typed.
    pub name: String,
    /// Round in which the entry plays: guests take turns, so waiting requests are ordered by it.
    pub turn: u32,
}

/// One queued item with a stable id (`qid`) that survives reordering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    /// Stable entry id within the session.
    pub qid: u64,
    /// The item.
    #[serde(flatten)]
    pub item: QueueItem,
    /// Set when a jukebox guest asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_by: Option<Requester>,
}

/// Repeat mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    /// Stop after the last item.
    #[default]
    Off,
    /// Repeat the current item.
    One,
    /// Wrap around to the first item.
    All,
}

/// Where `enqueue` inserts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnqueueMode {
    /// After the last item.
    End,
    /// Right after the current item.
    Next,
}

/// Session queue. Entries are kept in **play order** (shuffle reorders the upcoming part in place), so the UI
/// list and playback agree; `unshuffled` remembers the original order for turning shuffle off.
///
/// Jukebox requests are visitors in this list: they wait right after the current song, play once whatever the
/// repeat mode, leave the queue when the next song starts, and are not part of `unshuffled`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Queue {
    entries: Vec<QueueEntry>,
    unshuffled: Vec<u64>,
    pos: usize,
    shuffle: bool,
    repeat: Repeat,
    next_qid: u64,
    seed: u64,
}

/// Serializable queue state, saved so a session survives a server restart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSnapshot {
    /// Entries in play order.
    pub entries: Vec<QueueEntry>,
    /// Original order (qids), for turning shuffle off.
    pub unshuffled: Vec<u64>,
    /// Current index in play order.
    pub pos: usize,
    /// Shuffle flag.
    pub shuffle: bool,
    /// Repeat mode.
    pub repeat: Repeat,
    /// Next qid to hand out.
    pub next_qid: u64,
}

fn xorshift(seed: &mut u64) -> u64 {
    let mut x = (*seed).max(1);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x;
    x
}

impl Queue {
    /// Empty queue with a shuffle seed (tests pass a fixed one).
    pub fn with_seed(seed: u64) -> Self {
        Self {
            seed,
            next_qid: 1,
            ..Self::default()
        }
    }

    /// Saveable copy of the queue.
    pub fn snapshot(&self) -> QueueSnapshot {
        QueueSnapshot {
            entries: self.entries.clone(),
            unshuffled: self.unshuffled.clone(),
            pos: self.pos,
            shuffle: self.shuffle,
            repeat: self.repeat,
            next_qid: self.next_qid,
        }
    }

    /// Rebuilds a queue from a snapshot, repairing anything inconsistent (unknown or missing qids, an
    /// out-of-range position, a qid counter that would reuse an id).
    pub fn from_snapshot(snapshot: QueueSnapshot, seed: u64) -> Self {
        let mut seen = std::collections::HashSet::new();
        let entries: Vec<QueueEntry> = snapshot
            .entries
            .into_iter()
            .filter(|e| e.qid > 0 && seen.insert(e.qid))
            .collect();
        let mut unshuffled: Vec<u64> = snapshot
            .unshuffled
            .into_iter()
            .filter(|q| seen.remove(q))
            .collect();
        // Entries missing from the original order go to its end, in play order. Requests have no place in it.
        unshuffled.extend(
            entries
                .iter()
                .filter(|e| e.requested_by.is_none())
                .map(|e| e.qid)
                .filter(|q| seen.contains(q)),
        );
        let max_qid = entries.iter().map(|e| e.qid).max().unwrap_or(0);
        Self {
            pos: snapshot.pos.min(entries.len().saturating_sub(1)),
            entries,
            unshuffled,
            shuffle: snapshot.shuffle,
            repeat: snapshot.repeat,
            next_qid: snapshot.next_qid.max(max_qid + 1),
            seed,
        }
    }

    fn wrap(&mut self, items: Vec<QueueItem>) -> Vec<QueueEntry> {
        items
            .into_iter()
            .map(|item| {
                let qid = self.next_qid.max(1);
                self.next_qid = qid + 1;
                QueueEntry {
                    qid,
                    item,
                    requested_by: None,
                }
            })
            .collect()
    }

    fn shuffle_after(&mut self, from: usize) {
        if from >= self.entries.len() {
            return;
        }
        let tail = &mut self.entries[from..];
        for i in (1..tail.len()).rev() {
            let j = (xorshift(&mut self.seed) % (i as u64 + 1)) as usize;
            tail.swap(i, j);
        }
    }

    /// Replaces the queue. `start` indexes `items` as given; with shuffle on, the start item plays first and
    /// the rest are shuffled after it. Requests still waiting follow the new start item.
    pub fn load(&mut self, items: Vec<QueueItem>, start: usize, shuffle: bool) {
        let waiting = self.take_waiting();
        self.entries = self.wrap(items);
        self.unshuffled = self.entries.iter().map(|e| e.qid).collect();
        self.pos = start.min(self.entries.len().saturating_sub(1));
        self.shuffle = shuffle;
        if shuffle && !self.entries.is_empty() {
            let current = self.entries.remove(self.pos);
            self.entries.insert(0, current);
            self.pos = 0;
            self.shuffle_after(1);
        }
        self.put_after_current(waiting);
    }

    fn is_request(&self, index: usize) -> bool {
        self.entries
            .get(index)
            .is_some_and(|e| e.requested_by.is_some())
    }

    /// Takes every request except the current entry out of the list, in play order.
    fn take_waiting(&mut self) -> Vec<QueueEntry> {
        let current = self.current().map(|e| e.qid);
        let (waiting, rest) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|e| e.requested_by.is_some() && Some(e.qid) != current);
        self.entries = rest;
        self.pos = current.and_then(|c| self.index_of(c)).unwrap_or(0);
        waiting
    }

    fn put_after_current(&mut self, waiting: Vec<QueueEntry>) {
        let at = (self.pos + 1).min(self.entries.len());
        self.entries.splice(at..at, waiting);
    }

    /// Takes the waiting requests `which` picks out of the queue. Returns how many there were. The one playing stays.
    pub fn drop_waiting(&mut self, which: impl Fn(&QueueEntry) -> bool) -> usize {
        let before = self.entries.len();
        let current = self.current().map(|e| e.qid);
        self.entries
            .retain(|e| e.requested_by.is_none() || Some(e.qid) == current || !which(e));
        self.pos = current.and_then(|c| self.index_of(c)).unwrap_or(0);
        before - self.entries.len()
    }

    /// Makes `index` current. A request that was playing is over, so it leaves the queue.
    fn go_to(&mut self, index: usize) {
        let over = index != self.pos && self.is_request(self.pos);
        if over {
            self.entries.remove(self.pos);
        }
        self.pos = if over && index > self.pos {
            index - 1
        } else {
            index
        };
    }

    /// Adds a guest's request and returns its qid. Requests play after the current song and before the rest of the
    /// queue, one per guest and round: a guest who asks for five songs doesn't hold up the others.
    pub fn enqueue_request(&mut self, item: QueueItem, guest_id: &str, name: &str) -> u64 {
        let turn_of = |e: &QueueEntry| e.requested_by.as_ref().map(|r| r.turn);
        let open = self.entries.get(self.pos..).unwrap_or_default();
        // The round being played: that of the current request, otherwise that of the first one waiting.
        let round = open.iter().find_map(turn_of).unwrap_or(0);
        let after_own = open
            .iter()
            .filter_map(|e| e.requested_by.as_ref())
            .filter(|r| r.guest_id == guest_id)
            .map(|r| r.turn.saturating_add(1))
            .max()
            .unwrap_or(0);
        let turn = round.max(after_own);
        let waiting = |e: &QueueEntry, i: usize| (i > self.pos).then(|| turn_of(e)).flatten();
        let at = self
            .entries
            .iter()
            .enumerate()
            .find(|(i, e)| waiting(e, *i).is_some_and(|t| t > turn))
            .map(|(i, _)| i)
            .or_else(|| {
                self.entries
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(i, e)| waiting(e, *i).is_some())
                    .map(|(i, _)| i + 1)
            })
            .unwrap_or((self.pos + 1).min(self.entries.len()));
        let mut entry = self.wrap(vec![item]).remove(0);
        let qid = entry.qid;
        entry.requested_by = Some(Requester {
            guest_id: guest_id.to_owned(),
            name: name.to_owned(),
            turn,
        });
        self.entries.insert(at, entry);
        qid
    }

    /// Entries in play order.
    pub fn entries(&self) -> &[QueueEntry] {
        &self.entries
    }

    /// True when the queue has no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Index of the current entry in play order.
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Current entry.
    pub fn current(&self) -> Option<&QueueEntry> {
        self.entries.get(self.pos)
    }

    /// Shuffle flag.
    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    /// Repeat mode.
    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    /// True when entry `qid` sits next to another track of the same album in play order (auto levelling).
    pub fn album_context(&self, qid: u64) -> bool {
        let album = |e: &QueueEntry| match &e.item {
            QueueItem::Track {
                album_id: Some(a), ..
            } if !a.is_empty() => Some(a.clone()),
            _ => None,
        };
        let Some(i) = self.index_of(qid) else {
            return false;
        };
        let Some(own) = album(&self.entries[i]) else {
            return false;
        };
        [i.checked_sub(1), Some(i + 1)]
            .into_iter()
            .flatten()
            .filter_map(|j| self.entries.get(j))
            .any(|e| album(e).as_deref() == Some(own.as_str()))
    }

    fn index_of(&self, qid: u64) -> Option<usize> {
        self.entries.iter().position(|e| e.qid == qid)
    }

    /// Index of the entry that plays after the current one ends naturally.
    fn next_index(&self) -> Option<usize> {
        if self.entries.is_empty() {
            return None;
        }
        let after = Some(self.pos + 1).filter(|i| *i < self.entries.len());
        let playing_request = self.is_request(self.pos);
        match self.repeat {
            Repeat::Off => after,
            // A lone request is not repeated.
            Repeat::All => after.or((!playing_request || self.pos > 0).then_some(0)),
            // Requests interrupt the repeated song, which then goes on.
            Repeat::One if self.is_request(self.pos + 1) => after,
            Repeat::One if playing_request => {
                (0..self.pos).rev().find(|i| !self.is_request(*i)).or(after)
            }
            Repeat::One => Some(self.pos),
        }
    }

    /// The entry that plays after the current one ends naturally (honors repeat).
    pub fn peek_next(&self) -> Option<&QueueEntry> {
        self.entries.get(self.next_index()?)
    }

    /// Natural end of the current item: moves to [`Queue::peek_next`]. Returns false at the end of the queue.
    pub fn advance(&mut self) -> bool {
        let Some(next) = self.next_index() else {
            return false;
        };
        self.go_to(next);
        true
    }

    /// User "next": ignores repeat-one (but skipping a request goes back to the song it interrupted); wraps only
    /// with repeat-all. Returns false at the end.
    pub fn skip_next(&mut self) -> bool {
        if self.is_request(self.pos) {
            self.advance()
        } else if self.pos + 1 < self.entries.len() {
            self.pos += 1;
            true
        } else if self.repeat == Repeat::All && !self.entries.is_empty() {
            self.pos = 0;
            true
        } else {
            false
        }
    }

    /// User "previous": wraps only with repeat-all. Returns false at the start. A request that was playing waits again.
    pub fn skip_prev(&mut self) -> bool {
        if self.pos > 0 {
            self.pos -= 1;
            true
        } else if self.repeat == Repeat::All && !self.entries.is_empty() {
            self.pos = self.entries.len() - 1;
            true
        } else {
            false
        }
    }

    /// Makes `qid` current. Returns false when unknown. Requests that were jumped over still play next.
    pub fn jump(&mut self, qid: u64) -> bool {
        let Some(i) = self.index_of(qid) else {
            return false;
        };
        self.go_to(i);
        if (0..self.pos).any(|i| self.is_request(i)) {
            let waiting = self.take_waiting();
            self.put_after_current(waiting);
        }
        true
    }

    /// Adds items after the current one or at the end. Returns the new entries' qids.
    pub fn enqueue(&mut self, items: Vec<QueueItem>, mode: EnqueueMode) -> Vec<u64> {
        let new = self.wrap(items);
        let qids: Vec<u64> = new.iter().map(|e| e.qid).collect();
        let at = match mode {
            EnqueueMode::End => self.entries.len(),
            EnqueueMode::Next if self.entries.is_empty() => 0,
            EnqueueMode::Next => self.pos + 1,
        };
        let un_at = match mode {
            EnqueueMode::End => self.unshuffled.len(),
            EnqueueMode::Next => self
                .host_anchor()
                .and_then(|a| self.unshuffled.iter().position(|q| *q == a))
                .map_or(0, |i| i + 1),
        };
        for (i, q) in qids.iter().enumerate() {
            self.unshuffled.insert(un_at + i, *q);
        }
        self.entries.splice(at..at, new);
        qids
    }

    /// Removes an entry. Returns `Some(true)` when the removed entry was current (the following entry, if any,
    /// becomes current), `Some(false)` otherwise, `None` when unknown.
    pub fn remove(&mut self, qid: u64) -> Option<bool> {
        let i = self.index_of(qid)?;
        self.entries.remove(i);
        self.unshuffled.retain(|q| *q != qid);
        let was_current = i == self.pos;
        if i < self.pos {
            self.pos -= 1;
        }
        if self.pos >= self.entries.len() {
            self.pos = self.entries.len().saturating_sub(1);
        }
        Some(was_current)
    }

    /// Moves an entry to `to` (play-order index, clamped). The current entry stays current.
    pub fn move_to(&mut self, qid: u64, to: usize) -> bool {
        let Some(from) = self.index_of(qid) else {
            return false;
        };
        let current = self.current().map(|e| e.qid);
        let entry = self.entries.remove(from);
        let to = to.min(self.entries.len());
        self.entries.insert(to, entry);
        if let Some(c) = current {
            self.pos = self.index_of(c).unwrap_or(0);
        }
        true
    }

    /// Removes everything.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.unshuffled.clear();
        self.pos = 0;
    }

    /// The current entry, or the last of the host's own before it while a request plays.
    fn host_anchor(&self) -> Option<u64> {
        let end = (self.pos + 1).min(self.entries.len());
        self.entries[..end]
            .iter()
            .rev()
            .find(|e| e.requested_by.is_none())
            .map(|e| e.qid)
    }

    /// Turns shuffle on (upcoming entries reshuffled) or off (original order restored, current kept). Requests keep
    /// their place after the current song.
    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        let waiting = self.take_waiting();
        if on {
            self.shuffle_after(self.pos + 1);
        } else {
            let anchor = self.host_anchor();
            let playing = self
                .is_request(self.pos)
                .then(|| self.entries.remove(self.pos));
            let mut by_qid: std::collections::HashMap<u64, QueueEntry> =
                self.entries.drain(..).map(|e| (e.qid, e)).collect();
            self.entries = self
                .unshuffled
                .iter()
                .filter_map(|q| by_qid.remove(q))
                .collect();
            let anchor = anchor.and_then(|a| self.index_of(a));
            self.pos = anchor.unwrap_or(0);
            if let Some(request) = playing {
                self.pos = anchor.map_or(0, |i| i + 1);
                self.entries.insert(self.pos, request);
            }
        }
        self.put_after_current(waiting);
    }

    /// Sets the repeat mode.
    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn track(id: &str) -> QueueItem {
        QueueItem::Track {
            id: id.into(),
            title: format!("Title {id}"),
            artist: None,
            album: None,
            album_id: None,
            duration: Some(10.0),
            radio_reason: None,
        }
    }

    #[test]
    fn album_context_looks_at_the_neighbours_in_play_order() {
        let on = |id: &str, album: Option<&str>| match track(id) {
            QueueItem::Track {
                id,
                title,
                artist,
                album: a,
                duration,
                radio_reason,
                ..
            } => QueueItem::Track {
                id,
                title,
                artist,
                album: a,
                album_id: album.map(str::to_owned),
                duration,
                radio_reason,
            },
            other => other,
        };
        let mut q = Queue::default();
        q.load(
            vec![
                on("a", Some("x")),
                on("b", Some("x")),
                on("c", Some("y")),
                on("d", None),
            ],
            0,
            false,
        );
        let qid = |i: usize| q.entries()[i].qid;
        assert!(q.album_context(qid(0)));
        assert!(q.album_context(qid(1)));
        assert!(!q.album_context(qid(2)));
        assert!(!q.album_context(qid(3)));
        assert!(!q.album_context(9999));
    }

    fn ids(q: &Queue) -> Vec<String> {
        q.entries()
            .iter()
            .map(|e| match &e.item {
                QueueItem::Track { id, .. } | QueueItem::Mix { id, .. } => id.clone(),
            })
            .collect()
    }

    fn cur(q: &Queue) -> String {
        q.current()
            .unwrap()
            .item
            .title()
            .trim_start_matches("Title ")
            .to_string()
    }

    fn items(n: usize) -> Vec<QueueItem> {
        (0..n).map(|i| track(&i.to_string())).collect()
    }

    #[test]
    fn snapshot_round_trips_through_json_and_keeps_behaving() {
        let mut q = Queue::with_seed(3);
        q.load(items(6), 2, true);
        q.set_repeat(Repeat::All);
        q.enqueue(vec![track("x")], EnqueueMode::Next);
        let json = serde_json::to_string(&q.snapshot()).unwrap();
        let mut back = Queue::from_snapshot(serde_json::from_str(&json).unwrap(), 9);
        assert_eq!(back.snapshot(), q.snapshot());
        assert_eq!(cur(&back), cur(&q));
        // New entries never reuse a restored qid, and shuffle off restores the original order.
        let new = back.enqueue(vec![track("y")], EnqueueMode::End);
        assert!(new[0] > q.entries().iter().map(|e| e.qid).max().unwrap());
        back.set_shuffle(false);
        assert_eq!(ids(&back)[..3], ["0", "1", "2"]);
    }

    #[test]
    fn snapshot_repairs_inconsistent_state() {
        let mut q = Queue::with_seed(1);
        q.load(items(3), 0, false);
        let mut snap = q.snapshot();
        snap.entries.push(snap.entries[0].clone()); // duplicate qid
        snap.unshuffled = vec![snap.entries[2].qid, 999]; // unknown + missing qids
        snap.pos = 42;
        snap.next_qid = 0;
        let back = Queue::from_snapshot(snap, 1);
        assert_eq!(ids(&back), ["0", "1", "2"]);
        assert_eq!(back.position(), 2);
        assert_eq!(back.snapshot().unshuffled.len(), 3);
        assert!(back.snapshot().next_qid > 3);
        let empty = Queue::from_snapshot(Queue::with_seed(1).snapshot(), 1);
        assert!(empty.is_empty() && empty.current().is_none());
    }

    #[test]
    fn load_and_navigate_without_repeat() {
        let mut q = Queue::with_seed(7);
        assert!(q.is_empty() && q.current().is_none() && q.peek_next().is_none());
        assert!(!q.advance() && !q.skip_next() && !q.skip_prev());
        q.load(items(3), 1, false);
        assert_eq!(cur(&q), "1");
        assert_eq!(q.peek_next().unwrap().item.title(), "Title 2");
        assert!(q.advance());
        assert_eq!(cur(&q), "2");
        assert!(!q.advance(), "end of queue");
        assert!(!q.skip_next());
        assert!(q.skip_prev());
        assert_eq!(cur(&q), "1");
        assert!(q.skip_prev() && !q.skip_prev());
        q.load(items(2), 99, false);
        assert_eq!(q.position(), 1, "start clamped");
    }

    #[test]
    fn repeat_modes() {
        let mut q = Queue::with_seed(1);
        q.load(items(2), 1, false);
        q.set_repeat(Repeat::One);
        assert_eq!(q.repeat(), Repeat::One);
        assert!(q.advance());
        assert_eq!(cur(&q), "1", "repeat one replays");
        assert!(
            !q.skip_next(),
            "user next still stops at the end without repeat-all"
        );
        q.set_repeat(Repeat::All);
        assert!(q.advance());
        assert_eq!(cur(&q), "0", "wraps");
        assert!(q.skip_prev());
        assert_eq!(cur(&q), "1");
        assert!(q.skip_next());
        assert_eq!(cur(&q), "0");
    }

    #[test]
    fn shuffle_keeps_current_first_and_restores_order() {
        let mut q = Queue::with_seed(42);
        q.load(items(8), 3, true);
        assert!(q.shuffle());
        assert_eq!(cur(&q), "3");
        assert_eq!(q.position(), 0);
        let mut sorted = ids(&q);
        sorted.sort();
        let mut expected: Vec<String> = (0..8).map(|i| i.to_string()).collect();
        expected.sort();
        assert_eq!(sorted, expected, "same items, different order");
        assert_ne!(ids(&q), (0..8).map(|i| i.to_string()).collect::<Vec<_>>());
        assert!(q.advance());
        let now = cur(&q);
        q.set_shuffle(false);
        assert_eq!(ids(&q), (0..8).map(|i| i.to_string()).collect::<Vec<_>>());
        assert_eq!(cur(&q), now, "current survives unshuffle");
        q.set_shuffle(false); // no-op
        q.set_shuffle(true);
        assert_eq!(cur(&q), now, "current survives reshuffle");
    }

    #[test]
    fn enqueue_next_and_end_also_update_unshuffled_order() {
        let mut q = Queue::with_seed(3);
        let first = q.enqueue(vec![track("a")], EnqueueMode::Next);
        assert_eq!(first.len(), 1);
        assert_eq!(cur(&q), "a", "enqueue into an empty queue makes it current");
        q.enqueue(vec![track("c")], EnqueueMode::End);
        q.enqueue(vec![track("b")], EnqueueMode::Next);
        assert_eq!(ids(&q), vec!["a", "b", "c"]);
        q.set_shuffle(true);
        q.set_shuffle(false);
        assert_eq!(
            ids(&q),
            vec!["a", "b", "c"],
            "unshuffled order includes enqueued items"
        );
    }

    /// Plays the queue through, `steps` songs at most, and returns what was heard after the current one.
    fn heard(q: &mut Queue, steps: usize) -> Vec<String> {
        (0..steps)
            .map_while(|_| q.advance().then(|| cur(q)))
            .collect()
    }

    fn ask(q: &mut Queue, guest: &str, ids: &[&str]) {
        for id in ids {
            q.enqueue_request(track(id), guest, guest);
        }
    }

    #[test]
    fn requests_take_turns_between_guests() {
        let host = |n| {
            let mut q = Queue::with_seed(1);
            q.load(items(n), 0, false);
            q
        };
        // One guest: in the order asked, then the host's queue.
        let mut q = host(3);
        ask(&mut q, "a", &["a1", "a2", "a3"]);
        assert_eq!(ids(&q), ["0", "a1", "a2", "a3", "1", "2"]);
        // A second guest gets every other place, whenever they come in.
        ask(&mut q, "b", &["b1", "b2"]);
        assert_eq!(ids(&q), ["0", "a1", "b1", "a2", "b2", "a3", "1", "2"]);
        // While a1 plays, a third guest comes before the others' second songs.
        assert!(q.advance());
        ask(&mut q, "c", &["c1"]);
        assert_eq!(heard(&mut q, 9), ["b1", "c1", "a2", "b2", "a3", "1", "2"]);
        // Someone who has just been heard waits behind those who have not.
        let mut q = host(2);
        ask(&mut q, "a", &["a1", "a2", "a3"]);
        assert!(q.advance());
        ask(&mut q, "b", &["b1"]);
        assert!(q.advance());
        assert_eq!(cur(&q), "b1");
        ask(&mut q, "b", &["b2"]);
        assert_eq!(heard(&mut q, 9), ["a2", "b2", "a3", "1"]);
        // Five guests with three songs each: nobody is heard twice in one round.
        let mut q = host(2);
        for g in ["a", "b", "c", "d", "e"] {
            ask(&mut q, g, &[g, g, g]);
        }
        let order = heard(&mut q, 15);
        for round in order.chunks(5) {
            assert_eq!(round, ["a", "b", "c", "d", "e"]);
        }
        assert_eq!(heard(&mut q, 9), ["1"]);
    }

    #[test]
    fn requests_play_once_in_every_repeat_mode() {
        let mut q = Queue::with_seed(1);
        q.load(items(2), 0, false);
        q.set_repeat(Repeat::One);
        ask(&mut q, "a", &["a1", "a2"]);
        assert_eq!(heard(&mut q, 5), ["a1", "a2", "0", "0", "0"]);
        // Skipping a request (or one that can't be played) goes back to the repeated song.
        ask(&mut q, "a", &["a3"]);
        assert!(q.skip_next() && cur(&q) == "a3");
        assert!(q.skip_next());
        assert_eq!((cur(&q).as_str(), ids(&q).len()), ("0", 2));

        q.set_repeat(Repeat::All);
        q.advance();
        ask(&mut q, "a", &["a4"]);
        assert_eq!(heard(&mut q, 5), ["a4", "0", "1", "0", "1"]);

        // Nothing but a request: it is not repeated, and the next one still plays.
        for repeat in [Repeat::Off, Repeat::All] {
            let mut q = Queue::with_seed(1);
            q.set_repeat(repeat);
            ask(&mut q, "a", &["a1"]);
            assert_eq!(cur(&q), "a1");
            assert!(q.peek_next().is_none() && !q.advance() && !q.skip_next());
            ask(&mut q, "a", &["a2"]);
            assert!(q.skip_next());
            assert_eq!(ids(&q), ["a2"]);
        }
    }

    #[test]
    fn shuffle_keeps_requests_next_and_the_original_order_intact() {
        let mut q = Queue::with_seed(42);
        q.load(items(8), 2, false);
        ask(&mut q, "a", &["a1", "a2"]);
        ask(&mut q, "b", &["b1"]);
        q.set_shuffle(true);
        assert_eq!(ids(&q)[2..6], ["2", "a1", "b1", "a2"]);
        // Shuffle off while a request plays: the host's queue goes on where it was interrupted.
        assert!(q.advance());
        q.set_shuffle(false);
        assert_eq!(
            ids(&q),
            ["0", "1", "2", "a1", "b1", "a2", "3", "4", "5", "6", "7"]
        );
        assert_eq!(cur(&q), "a1");
        // "Play next" from the host while a request plays, then on and off again.
        q.enqueue(vec![track("x")], EnqueueMode::Next);
        q.set_shuffle(true);
        q.set_shuffle(false);
        assert_eq!(heard(&mut q, 4), ["b1", "a2", "x", "3"]);
        assert_eq!(ids(&q), ["0", "1", "2", "x", "3", "4", "5", "6", "7"]);
        // The same with no host song before the request.
        let mut q = Queue::with_seed(1);
        ask(&mut q, "a", &["a1", "a2"]);
        q.set_shuffle(true);
        q.enqueue(items(2), EnqueueMode::End);
        q.set_shuffle(false);
        assert_eq!(ids(&q), ["a1", "a2", "0", "1"]);
        assert_eq!(cur(&q), "a1");
    }

    #[test]
    fn waiting_requests_survive_what_the_host_plays_next() {
        let mut q = Queue::with_seed(1);
        q.load(items(5), 0, false);
        ask(&mut q, "a", &["a1", "a2"]);
        let qid = |q: &Queue, id: &str| {
            let i = ids(q).iter().position(|x| x == id).unwrap();
            q.entries()[i].qid
        };
        // Jumping ahead takes them along.
        let three = qid(&q, "3");
        assert!(q.jump(three));
        assert_eq!(ids(&q), ["0", "1", "2", "3", "a1", "a2", "4"]);
        assert_eq!(cur(&q), "3");
        // Back to an earlier song while a1 plays: a1 is over, a2 still waits.
        assert!(q.advance());
        let one = qid(&q, "1");
        assert!(q.jump(one));
        assert_eq!(heard(&mut q, 2), ["2", "3"]);
        assert!(q.advance() && cur(&q) == "a2");
        // "Previous" from a request lets it wait again.
        assert!(q.skip_prev());
        assert_eq!(
            (cur(&q).as_str(), q.peek_next().unwrap().item.title()),
            ("3", "Title a2")
        );
        // A new album keeps them too, but not the one that was playing.
        ask(&mut q, "b", &["b1"]);
        assert!(q.advance());
        q.load(items(2), 0, true);
        assert_eq!((cur(&q).as_str(), ids(&q)[1].as_str()), ("0", "b1"));
        // Withdrawn requests are gone, and clearing clears everything.
        let b1 = qid(&q, "b1");
        assert_eq!(q.remove(b1), Some(false));
        assert_eq!(heard(&mut q, 5), ["1"]);
        q.clear();
        assert!(q.is_empty());
    }

    #[test]
    fn requests_are_saved_with_the_queue() {
        let mut q = Queue::with_seed(1);
        q.load(items(3), 0, false);
        ask(&mut q, "a", &["a1"]);
        let json = serde_json::to_value(q.snapshot()).unwrap();
        assert!(json["entries"][0].get("requestedBy").is_none());
        assert_eq!(json["entries"][1]["requestedBy"]["guestId"], "a");
        let mut back = Queue::from_snapshot(serde_json::from_value(json).unwrap(), 1);
        assert_eq!(back.snapshot(), q.snapshot());
        ask(&mut back, "b", &["b1"]);
        assert_eq!(ids(&back), ["0", "a1", "b1", "1", "2"]);
    }

    #[test]
    fn remove_move_jump_clear() {
        let mut q = Queue::with_seed(9);
        q.load(items(4), 1, false);
        let qid = |q: &Queue, i: usize| q.entries()[i].qid;
        // remove before current shifts position
        let q0 = qid(&q, 0);
        assert_eq!(q.remove(q0), Some(false));
        assert_eq!(cur(&q), "1");
        // remove current: next becomes current
        let q1 = qid(&q, 0);
        assert_eq!(q.remove(q1), Some(true));
        assert_eq!(cur(&q), "2");
        assert_eq!(q.remove(9999), None);
        // remove last while current is last clamps
        let last = qid(&q, 1);
        q.jump(last);
        assert_eq!(q.remove(last), Some(true));
        assert_eq!(cur(&q), "2");

        q.load(items(4), 0, false);
        let moving = qid(&q, 0);
        assert!(q.move_to(moving, 3));
        assert_eq!(ids(&q), vec!["1", "2", "3", "0"]);
        assert_eq!(cur(&q), "0", "current follows the move");
        assert!(q.move_to(qid(&q, 0), 100));
        assert!(!q.move_to(12345, 0));
        assert!(!q.jump(12345));
        assert!(q.jump(qid(&q, 2)));
        q.clear();
        assert!(q.is_empty() && q.current().is_none());
    }

    #[test]
    fn item_helpers_and_serde_shape() {
        let mix = QueueItem::Mix {
            id: "m1".into(),
            title: "Friday".into(),
            duration: Some(3600.0),
        };
        assert_eq!(mix.title(), "Friday");
        assert_eq!(mix.duration(), Some(3600.0));
        let json = serde_json::to_value(QueueEntry {
            qid: 5,
            item: track("t1"),
            requested_by: None,
        })
        .unwrap();
        assert_eq!(json["qid"], 5);
        assert_eq!(json["kind"], "track");
        assert_eq!(json["id"], "t1");
        assert_eq!(json["albumId"], serde_json::Value::Null);
        assert!(json.get("radioReason").is_none());
        let back: QueueItem = serde_json::from_value(
            serde_json::json!({"kind":"mix","id":"m","title":"T","duration":null}),
        )
        .unwrap();
        assert!(matches!(back, QueueItem::Mix { .. }));
        assert_eq!(serde_json::to_value(Repeat::All).unwrap(), "all");
        assert_eq!(xorshift(&mut 0), xorshift(&mut 1));
    }
}
