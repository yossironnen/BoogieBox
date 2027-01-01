//! Watches the library folders and scans the ones that changed: files or folders added, edited, renamed,
//! moved or deleted. The scheduled scans stay as the safety net.
//!
//! Folders on a local drive report changes through the operating system. Network folders don't do that
//! reliably, so those are listed every few minutes and compared with the previous listing; the same goes
//! for a local folder whose watch fails. Either way a change waits until the folder has been quiet for a
//! while, so a copy in progress becomes one scan. When a folder comes into view (server start, a drive or
//! share back online) its files are compared with the library, which finds what changed in the meantime.

use crate::{post_scan::PostScanState, scanner::is_supported_audio_file, DbPool};
use boogiebox_db::{
    folder_scan::{self, collapse_scopes, ScanScope, ScopeFilter, TracksAt},
    jobs::{scan_path_identity, JobError},
    music::EntityId,
};
use notify::{event::ModifyKind, ErrorKind, EventKind, EventKindMask, RecommendedWatcher, Watcher};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant, SystemTime},
};
use tokio_util::sync::CancellationToken;

/// How often pending changes and the list of libraries are looked at.
const TICK: Duration = Duration::from_secs(5);
/// A library is scanned once nothing has changed in it for this long...
const QUIET: Duration = Duration::from_secs(30);
/// ...or once its oldest change has waited this long.
const MAX_WAIT: Duration = Duration::from_secs(5 * 60);
/// How often a network folder is listed, at the least: listing never takes more than about 1/20 of the time.
const LIST_EVERY: Duration = Duration::from_secs(5 * 60);
const LIST_COST_FACTOR: u32 = 20;
/// How often a watched local folder is checked for still being there.
const PROBE_EVERY: Duration = Duration::from_secs(60);
/// Beyond these the whole library is scanned instead.
const MAX_CHANGED_PATHS: usize = 20_000;
const MAX_CHANGED_FOLDERS: usize = 200;

/// Changes waiting for their scan.
#[derive(Debug, Default)]
struct Changes {
    paths: HashSet<PathBuf>,
    /// Too much changed, or the system lost track: scan the whole library.
    everything: bool,
    /// When the oldest and the newest of them came in.
    span: Option<(Instant, Instant)>,
}

impl Changes {
    fn touch(&mut self, at: Instant) {
        self.span = Some(match self.span {
            Some((first, last)) => (first.min(at), last.max(at)),
            None => (at, at),
        });
    }

    fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>, at: Instant) {
        let mut any = false;
        for path in paths {
            any = true;
            if !self.everything {
                self.paths.insert(path);
            }
        }
        if any {
            self.touch(at);
        }
        if self.paths.len() > MAX_CHANGED_PATHS {
            self.add_everything(at);
        }
    }

    fn add_everything(&mut self, at: Instant) {
        self.everything = true;
        self.paths = HashSet::new();
        self.touch(at);
    }

    fn is_due(&self, now: Instant) -> bool {
        self.span.is_some_and(|(first, last)| {
            now.saturating_duration_since(last) >= QUIET
                || now.saturating_duration_since(first) >= MAX_WAIT
        })
    }

    /// Puts changes back that could not be handled yet.
    fn restore(&mut self, earlier: Changes) {
        if let Some((first, last)) = earlier.span {
            self.touch(first);
            self.touch(last);
        }
        self.everything |= earlier.everything;
        if self.everything {
            self.paths = HashSet::new();
        } else {
            self.paths.extend(earlier.paths);
        }
    }
}

type SharedChanges = Arc<Mutex<Changes>>;

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(|p| p.into_inner())
}

/// Size and modification time of every audio file below a folder.
type Listing = HashMap<PathBuf, (u64, Option<SystemTime>)>;

enum RootState {
    /// Not there (yet): looked for again at the next probe.
    Offline,
    /// The system reports changes. The watcher works for as long as it is held.
    Events { _watcher: RecommendedWatcher },
    /// Compared with this listing every few minutes.
    Listed(Listing),
}

struct RootWatch {
    folder: String,
    state: RootState,
    next_check: Instant,
    /// Set by the event callback when the system stopped reporting.
    broken: Arc<AtomicBool>,
    /// Watching failed once: list this folder from now on.
    list_only: bool,
}

struct LibraryWatch {
    id: EntityId,
    changes: SharedChanges,
    roots: Vec<RootWatch>,
    /// All listed folders of a library are listed together, so a move between two of them shows as one.
    next_listing: Instant,
}

/// Starts watching the libraries of the open database.
pub fn start_library_watcher(state: PostScanState) {
    tokio::spawn(async move {
        let mut watches = Vec::new();
        loop {
            tokio::select! {
                _ = state.cancel.cancelled() => break,
                _ = tokio::time::sleep(TICK) => {}
            }
            let (db, cancel) = (state.db.clone(), state.cancel.clone());
            let result = tokio::task::spawn_blocking(move || {
                let jobs = tick(&db, &mut watches, Instant::now(), &cancel);
                (watches, jobs)
            })
            .await;
            watches = match result {
                Ok((watches, jobs)) => {
                    for job in jobs {
                        tokio::spawn(crate::scanner::run_scan_job(state.clone(), job));
                    }
                    watches
                }
                Err(err) => {
                    tracing::error!("Library watcher failed and starts over: {err}");
                    Vec::new()
                }
            };
        }
        // Dropping a watcher waits for its thread.
        let _ = tokio::task::spawn_blocking(move || drop(watches)).await;
    });
}

/// One round: follow library changes, look after every folder, queue the scans that are due.
fn tick(
    db: &DbPool,
    watches: &mut Vec<LibraryWatch>,
    now: Instant,
    cancel: &CancellationToken,
) -> Vec<EntityId> {
    let wanted = match folder_scan::watched_libraries(&lock(db)) {
        Ok(wanted) => wanted,
        Err(err) => {
            tracing::warn!("Library watcher could not read the libraries: {err}");
            return Vec::new();
        }
    };
    watches.retain(|watch| wanted.iter().any(|library| library.id == watch.id));
    for library in wanted {
        let index = match watches.iter().position(|watch| watch.id == library.id) {
            Some(index) => index,
            None => {
                watches.push(LibraryWatch {
                    id: library.id,
                    changes: SharedChanges::default(),
                    roots: Vec::new(),
                    next_listing: now,
                });
                watches.len() - 1
            }
        };
        let watch = &mut watches[index];
        watch.roots.retain(|r| library.folders.contains(&r.folder));
        for folder in library.folders {
            if !watch.roots.iter().any(|root| root.folder == folder) {
                watch.roots.push(RootWatch {
                    list_only: !reports_changes(&folder),
                    folder,
                    state: RootState::Offline,
                    next_check: now,
                    broken: Arc::default(),
                });
            }
        }
    }

    let mut jobs = Vec::new();
    for watch in watches {
        if cancel.is_cancelled() {
            break;
        }
        look_after_roots(db, watch, now, cancel);
        match queue_due_scan(db, watch, now) {
            Ok(job) => jobs.extend(job),
            Err(err) => tracing::warn!("Could not queue a scan of changed folders: {err}"),
        }
    }
    jobs
}

fn look_after_roots(
    db: &DbPool,
    watch: &mut LibraryWatch,
    now: Instant,
    cancel: &CancellationToken,
) {
    let listing_due = now >= watch.next_listing;
    let mut listing_time = Duration::ZERO;
    for root in &mut watch.roots {
        if cancel.is_cancelled() {
            return;
        }
        if root.broken.swap(false, Ordering::Relaxed) {
            tracing::warn!(
                "The system stopped reporting changes in a folder of library {}; checking it every few minutes instead",
                watch.id
            );
            root.list_only = true;
            root.state = RootState::Offline;
            root.next_check = now;
        }
        match &mut root.state {
            RootState::Offline => {
                if now >= root.next_check {
                    open_root(db, &watch.id, &watch.changes, root, now);
                }
            }
            RootState::Events { .. } => {
                if now >= root.next_check {
                    root.next_check = now + PROBE_EVERY;
                    if fs::read_dir(&root.folder).is_err() {
                        tracing::info!("A folder of library {} went offline", watch.id);
                        root.state = RootState::Offline;
                    }
                }
            }
            RootState::Listed(before) => {
                if !listing_due {
                    continue;
                }
                let started = Instant::now();
                let after = list_audio_files(&root.folder, before);
                listing_time += started.elapsed();
                match after {
                    Some(after) if !after.is_empty() || before.is_empty() => {
                        lock(&watch.changes).add(differences(before, &after), now);
                        *before = after;
                    }
                    // Unreachable, or suddenly empty like an unmounted drive: compared with the library
                    // once files are back.
                    _ => {
                        tracing::info!("A folder of library {} went offline", watch.id);
                        root.state = RootState::Offline;
                        root.next_check = now + LIST_EVERY;
                    }
                }
            }
        }
    }
    if listing_due {
        watch.next_listing = now + LIST_EVERY.max(listing_time * LIST_COST_FACTOR);
    }
}

/// Starts watching a folder that is there, and records what differs from the library.
fn open_root(
    db: &DbPool,
    library_id: &EntityId,
    changes: &SharedChanges,
    root: &mut RootWatch,
    now: Instant,
) {
    root.next_check = now
        + if root.list_only {
            LIST_EVERY
        } else {
            PROBE_EVERY
        };
    if fs::read_dir(&root.folder).is_err() {
        return;
    }
    // Watch first, list second: a change in between is seen twice rather than missed.
    let watcher = if root.list_only {
        None
    } else {
        match watch_events(&root.folder, changes, &root.broken) {
            Ok(watcher) => Some(watcher),
            Err(err) => {
                tracing::warn!(
                    "Cannot watch a folder of library {library_id} for changes, checking it every few minutes instead: {:?}",
                    err.kind
                );
                root.list_only = true;
                None
            }
        }
    };
    let stored = match folder_scan::stored_files_under(&lock(db), library_id, &root.folder) {
        Ok(stored) => stored,
        Err(err) => {
            tracing::warn!("Library watcher could not read the tracks: {err}");
            return;
        }
    };
    let known: Listing = stored
        .iter()
        .map(|(path, size)| (PathBuf::from(path), (*size as u64, None)))
        .collect();
    let Some(listing) = list_audio_files(&root.folder, &known) else {
        return;
    };
    if listing.is_empty() && !stored.is_empty() {
        // An unmounted drive looks like this; deleting a whole library is left to the full scan's checks.
        return;
    }
    let changed = differences_from_library(&stored, &listing);
    if !changed.is_empty() {
        tracing::info!(
            "{} file(s) of library {library_id} changed since its last scan",
            changed.len()
        );
        lock(changes).add(changed, now);
    }
    root.state = match watcher {
        Some(watcher) => RootState::Events { _watcher: watcher },
        None => RootState::Listed(listing),
    };
}

fn watch_events(
    folder: &str,
    changes: &SharedChanges,
    broken: &Arc<AtomicBool>,
) -> notify::Result<RecommendedWatcher> {
    let (changes, broken) = (changes.clone(), broken.clone());
    let root = PathBuf::from(folder);
    let mut watcher = RecommendedWatcher::new(
        move |event: notify::Result<notify::Event>| match event {
            Ok(event) => record_event(&root, event, &mut lock(&changes)),
            Err(err) if stops_reporting(&err.kind) => broken.store(true, Ordering::Relaxed),
            Err(_) => {}
        },
        notify::Config::default()
            .with_follow_symlinks(false)
            .with_event_kinds(EventKindMask::CORE),
    )?;
    watcher.watch(Path::new(folder), notify::RecursiveMode::Recursive)?;
    Ok(watcher)
}

fn record_event(root: &Path, event: notify::Event, changes: &mut Changes) {
    let now = Instant::now();
    if event.need_rescan() {
        changes.add_everything(now);
        return;
    }
    // Names may belong to folders, so those are sorted out later. Anything else counts for audio files
    // only: a folder is "modified" by every change inside it.
    let audio_only = match event.kind {
        EventKind::Access(_) => return,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => {
            false
        }
        _ => true,
    };
    changes.add(
        event
            .paths
            .into_iter()
            .filter(|path| path != root && (!audio_only || is_supported_audio_file(path))),
        now,
    );
}

/// Whether a watch error means (part of) the folder is no longer watched. A folder that vanished or that
/// the server may not read is no loss: scans can't read it either.
fn stops_reporting(kind: &ErrorKind) -> bool {
    match kind {
        ErrorKind::PathNotFound | ErrorKind::WatchNotFound => false,
        ErrorKind::Io(err) => !matches!(
            err.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
        ),
        _ => true,
    }
}

/// Every audio file below `folder`, following the scanner's rules (no links). Files under a subfolder that
/// can't be listed are taken over from `before`. `None` when `folder` itself can't be read.
fn list_audio_files(folder: &str, before: &Listing) -> Option<Listing> {
    let mut listing = Listing::new();
    let mut unreadable = Vec::new();
    let mut todo = vec![PathBuf::from(folder)];
    let mut is_root = true;
    while let Some(dir) = todo.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) if is_root => return None,
            Err(err) => {
                // Deleted since its parent was listed is not unreadable.
                if err.kind() != io::ErrorKind::NotFound {
                    unreadable.push(dir);
                }
                continue;
            }
        };
        is_root = false;
        for entry in entries {
            let Ok(entry) = entry else {
                unreadable.push(dir.clone());
                continue;
            };
            let path = entry.path();
            match entry.metadata() {
                Ok(metadata) if metadata.is_symlink() => {}
                Ok(metadata) if metadata.is_dir() => todo.push(path),
                Ok(metadata) if metadata.is_file() && is_supported_audio_file(&path) => {
                    listing.insert(path, (metadata.len(), metadata.modified().ok()));
                }
                Ok(_) => {}
                Err(_) => unreadable.push(path),
            }
        }
    }
    if !unreadable.is_empty() {
        let scopes: Vec<ScanScope> = unreadable
            .iter()
            .map(|path| ScanScope {
                path: path.to_string_lossy().into_owned(),
                deep: true,
            })
            .collect();
        let unreadable = ScopeFilter::new(&scopes);
        for (path, state) in before {
            if unreadable.covers(&path.to_string_lossy()) {
                listing.entry(path.clone()).or_insert(*state);
            }
        }
    }
    Some(listing)
}

/// Paths added, changed or gone between two listings.
fn differences(before: &Listing, after: &Listing) -> Vec<PathBuf> {
    let changed = after
        .iter()
        .filter(|(path, state)| before.get(*path) != Some(state));
    let gone = before.iter().filter(|(path, _)| !after.contains_key(*path));
    changed.chain(gone).map(|(path, _)| path.clone()).collect()
}

/// Paths the library doesn't have, has with another size, or has although the file is gone.
fn differences_from_library(stored: &[(String, i64)], listing: &Listing) -> Vec<PathBuf> {
    let known: HashMap<String, i64> = stored
        .iter()
        .map(|(path, size)| (scan_path_identity(path), *size))
        .collect();
    let mut present = HashSet::with_capacity(listing.len());
    let mut changed = Vec::new();
    for (path, (size, _)) in listing {
        let identity = scan_path_identity(&path.to_string_lossy());
        if known.get(&identity) != Some(&(*size as i64)) {
            changed.push(path.clone());
        }
        present.insert(identity);
    }
    changed.extend(
        stored
            .iter()
            .filter(|(path, _)| !present.contains(&scan_path_identity(path)))
            .map(|(path, _)| PathBuf::from(path)),
    );
    changed
}

/// Queues a scan for the library's changes once they are due. Changes stay while another scan is active,
/// unless that one covers the whole library and picks them up anyway.
fn queue_due_scan(
    db: &DbPool,
    watch: &LibraryWatch,
    now: Instant,
) -> Result<Option<EntityId>, JobError> {
    let changes = {
        let mut waiting = lock(&watch.changes);
        if !waiting.is_due(now) {
            return Ok(None);
        }
        std::mem::take(&mut *waiting)
    };
    let result = queue_scan(db, watch, &changes, now);
    if !matches!(result, Ok(QueueResult::Settled(_))) {
        lock(&watch.changes).restore(changes);
    }
    Ok(match result? {
        QueueResult::Settled(job) => job,
        QueueResult::Busy => None,
    })
}

enum QueueResult {
    /// Dealt with, by this scan if one was needed.
    Settled(Option<EntityId>),
    Busy,
}

fn queue_scan(
    db: &DbPool,
    watch: &LibraryWatch,
    changes: &Changes,
    now: Instant,
) -> Result<QueueResult, JobError> {
    {
        let conn = lock(db);
        let newest = changes.span.map_or(now, |(_, last)| last);
        let age = now.saturating_duration_since(newest).as_secs();
        if folder_scan::full_scan_covers(&conn, &watch.id, age)? {
            return Ok(QueueResult::Settled(None));
        }
        if folder_scan::has_active_scan(&conn, &watch.id)? {
            return Ok(QueueResult::Busy);
        }
    }
    let scopes = if changes.everything {
        None
    } else {
        changed_folders(db, &watch.id, &changes.paths)?
    };
    let conn = lock(db);
    let Some(scopes) = scopes else {
        tracing::info!("Many files changed in library {}: scanning it", watch.id);
        let job = boogiebox_db::jobs::enqueue_scan_job(&conn, &watch.id.to_string())?;
        return Ok(QueueResult::Settled(Some(job)));
    };
    if scopes.is_empty() {
        return Ok(QueueResult::Settled(None));
    }
    match folder_scan::enqueue_folder_scan(&conn, &watch.id, &scopes)? {
        Some(job) => {
            tracing::info!(
                "Files changed in library {}: scanning {} folder(s)",
                watch.id,
                scopes.len()
            );
            Ok(QueueResult::Settled(Some(job)))
        }
        None => Ok(QueueResult::Busy),
    }
}

/// The folders to scan for these changed paths; `None` when there are too many to bother.
fn changed_folders(
    db: &DbPool,
    library_id: &EntityId,
    paths: &HashSet<PathBuf>,
) -> Result<Option<Vec<ScanScope>>, JobError> {
    let scope = |path: &Path, deep| ScanScope {
        path: path.to_string_lossy().into_owned(),
        deep,
    };
    let folder_of = |file: &Path| file.parent().map(|parent| scope(parent, false));
    let mut scopes = Vec::new();
    let mut gone = Vec::new();
    for path in paths {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_symlink() => {}
            Ok(metadata) if metadata.is_dir() => scopes.push(scope(path, true)),
            Ok(_) if is_supported_audio_file(path) => scopes.extend(folder_of(path)),
            Ok(_) => {}
            Err(_) => gone.push(path),
        }
    }
    // Only what the library has can be missing from it: not a cover image or a temporary file.
    for path in gone {
        match folder_scan::tracks_at(&lock(db), library_id, &path.to_string_lossy())? {
            TracksAt::File => scopes.extend(folder_of(path)),
            TracksAt::Folder => scopes.push(scope(path, true)),
            TracksAt::Nothing => {}
        }
    }
    let scopes = collapse_scopes(scopes);
    Ok((scopes.len() <= MAX_CHANGED_FOLDERS).then_some(scopes))
}

/// Whether the system reliably reports changes in this folder: only on a fixed local drive.
#[cfg(windows)]
fn reports_changes(folder: &str) -> bool {
    use std::path::{Component, Prefix};
    // `DRIVE_FIXED` from winbase.h. Removable drives are listed instead: a watch would block ejecting them.
    const DRIVE_FIXED: u32 = 3;
    let mut parts = Path::new(folder).components();
    let (Some(Component::Prefix(prefix)), Some(Component::RootDir)) = (parts.next(), parts.next())
    else {
        return false;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return false;
    };
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
}

/// Whether the system reliably reports changes in this folder: not on network or FUSE file systems, where
/// changes made by another machine go unreported. `true` when it can't be told (the folder is offline).
#[cfg(target_os = "linux")]
fn reports_changes(folder: &str) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(Path::new(folder).as_os_str().as_bytes()) else {
        return false;
    };
    let mut stats = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `path` is NUL-terminated and `stats` is written by the call before it is read.
    let kind = unsafe {
        if libc::statfs(path.as_ptr(), stats.as_mut_ptr()) != 0 {
            return true;
        }
        stats.assume_init().f_type as u32
    };
    !is_remote_filesystem(kind)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn reports_changes(_folder: &str) -> bool {
    true
}

/// `statfs` types of network, FUSE and virtual machine shares (linux/magic.h).
#[cfg(any(target_os = "linux", test))]
fn is_remote_filesystem(kind: u32) -> bool {
    matches!(
        kind,
        0x6969          // NFS
            | 0x517B    // SMB
            | 0xFF53_4D42 // CIFS
            | 0xFE53_4D42 // SMB2
            | 0x6573_5546 // FUSE
            | 0x0102_1997 // 9P (WSL drives, VM shares)
            | 0x786F_4256 // VirtualBox shared folder
            | 0x00C3_6400 // Ceph
            | 0x5346_414F // AFS
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use boogiebox_db::jobs::{create_library, enqueue_scan_job, CreateLibraryInput};
    use notify::{
        event::{CreateKind, Flag, RemoveKind, RenameMode},
        Event,
    };

    struct Fixture {
        db: DbPool,
        music: PathBuf,
        library: EntityId,
        watches: Vec<LibraryWatch>,
        /// Added to the clock the watcher is given, to skip its waits.
        skipped: Duration,
    }

    impl Fixture {
        /// A scanned library with one album of two songs, not watched yet.
        async fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("watcher-{name}-{}", uuid::Uuid::now_v7()));
            let music = dir.join("music");
            fs::create_dir_all(music.join("Album")).unwrap();
            fs::write(music.join("Album").join("01 One.mp3"), b"one").unwrap();
            fs::write(music.join("Album").join("02 Two.mp3"), b"two two").unwrap();
            let conn = boogiebox_db::init_db(&dir).unwrap().connection;
            let library = create_library(
                &conn,
                CreateLibraryInput {
                    folders: vec![music.to_string_lossy().into_owned()],
                    name: Some("Watched".into()),
                    library_type: None,
                    scanner_profile: None,
                    metadata_mode: None,
                },
            )
            .unwrap()
            .id;
            let job = enqueue_scan_job(&conn, &library.to_string()).unwrap();
            let fixture = Self {
                db: Arc::new(Mutex::new(conn)),
                music,
                library,
                watches: Vec::new(),
                skipped: Duration::ZERO,
            };
            fixture.run(job).await;
            fixture
        }

        async fn run(&self, job: EntityId) {
            let state = PostScanState {
                db: self.db.clone(),
                http_client: reqwest::Client::new(),
                db_folder: None,
                cancel: CancellationToken::new(),
            };
            crate::scanner::run_scan_job(state, job).await;
        }

        fn tick(&mut self) -> Vec<EntityId> {
            let now = Instant::now() + self.skipped;
            tick(&self.db, &mut self.watches, now, &CancellationToken::new())
        }

        fn list_only(&mut self) {
            self.tick();
            let root = &mut self.watches[0].roots[0];
            root.list_only = true;
            root.state = RootState::Offline;
            root.next_check = Instant::now();
            self.tick();
            assert!(matches!(self.root().state, RootState::Listed(_)));
        }

        fn root(&self) -> &RootWatch {
            &self.watches[0].roots[0]
        }

        fn waiting(&self) -> usize {
            lock(&self.watches[0].changes).paths.len()
        }

        /// Skips time until the changes made so far are due, and returns the scans queued for them.
        fn after_quiet(&mut self) -> Vec<EntityId> {
            self.skipped += QUIET + Duration::from_secs(1);
            self.tick()
        }

        /// Waits for the system to report a change.
        fn wait_for_events(&self) {
            let started = Instant::now();
            while self.waiting() == 0 {
                assert!(started.elapsed() < Duration::from_secs(10), "no events");
                std::thread::sleep(Duration::from_millis(20));
            }
            // The rest of the same operation.
            std::thread::sleep(Duration::from_millis(300));
        }

        /// `(id, path below the music folder with '/')`, by path.
        fn tracks(&self) -> Vec<(String, String)> {
            let conn = lock(&self.db);
            let mut stmt = conn
                .prepare("SELECT id, file_path FROM tracks ORDER BY file_path")
                .unwrap();
            let rows = stmt
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .unwrap();
            rows.map(|row| {
                let (id, path) = row.unwrap();
                let path = Path::new(&path).strip_prefix(&self.music).unwrap();
                (id, path.to_string_lossy().replace('\\', "/"))
            })
            .collect()
        }

        fn paths(&self) -> Vec<String> {
            self.tracks().into_iter().map(|(_, path)| path).collect()
        }

        fn scopes(&self, job: &EntityId) -> Option<String> {
            lock(&self.db)
                .query_row(
                    "SELECT scope_paths FROM scan_jobs WHERE id=?1",
                    [job],
                    |row| row.get(0),
                )
                .unwrap()
        }
    }

    #[tokio::test]
    async fn events_lead_to_folder_scans_that_follow_adds_renames_and_deletes() {
        let mut f = Fixture::new("events").await;
        assert!(f.tick().is_empty());
        if !matches!(f.root().state, RootState::Events { .. }) {
            // The temp folder sits on a drive without events; the listing tests cover that.
            return;
        }
        assert_eq!(f.waiting(), 0, "an unchanged folder needs no scan");

        // A new folder, after which it must be quiet for a while.
        fs::create_dir_all(f.music.join("New")).unwrap();
        fs::write(f.music.join("New").join("cover.jpg"), b"x").unwrap();
        fs::write(f.music.join("New").join("03 Three.mp3"), b"three three").unwrap();
        f.wait_for_events();
        assert!(f.tick().is_empty());
        let jobs = f.after_quiet();
        assert_eq!(jobs.len(), 1);
        assert!(f.scopes(&jobs[0]).unwrap().contains("New"));
        f.run(jobs[0].clone()).await;
        assert_eq!(
            f.paths(),
            ["Album/01 One.mp3", "Album/02 Two.mp3", "New/03 Three.mp3"]
        );
        let ids =
            |f: &Fixture| -> HashSet<String> { f.tracks().into_iter().map(|(id, _)| id).collect() };
        let before = ids(&f);

        // A renamed folder and a renamed file keep their tracks.
        fs::rename(f.music.join("Album"), f.music.join("Album (1999)")).unwrap();
        fs::rename(
            f.music.join("New").join("03 Three.mp3"),
            f.music.join("New").join("03 Drei.mp3"),
        )
        .unwrap();
        f.wait_for_events();
        let jobs = f.after_quiet();
        assert_eq!(jobs.len(), 1);
        f.run(jobs[0].clone()).await;
        assert_eq!(
            f.paths(),
            [
                "Album (1999)/01 One.mp3",
                "Album (1999)/02 Two.mp3",
                "New/03 Drei.mp3"
            ]
        );
        assert_eq!(ids(&f), before);

        // A deleted folder and a deleted file.
        fs::remove_dir_all(f.music.join("New")).unwrap();
        fs::remove_file(f.music.join("Album (1999)").join("02 Two.mp3")).unwrap();
        f.wait_for_events();
        let jobs = f.after_quiet();
        assert_eq!(jobs.len(), 1);
        f.run(jobs[0].clone()).await;
        assert_eq!(f.paths(), ["Album (1999)/01 One.mp3"]);

        // The scans themselves changed nothing the watcher would react to.
        std::thread::sleep(Duration::from_millis(300));
        assert!(f.after_quiet().is_empty());
    }

    #[tokio::test]
    async fn listed_folders_are_compared_every_few_minutes() {
        let mut f = Fixture::new("listed").await;
        f.list_only();
        fs::write(f.music.join("Album").join("03 Three.mp3"), b"three three").unwrap();
        fs::remove_file(f.music.join("Album").join("01 One.mp3")).unwrap();
        assert!(f.after_quiet().is_empty());
        assert_eq!(f.waiting(), 0, "not listed again yet");

        f.skipped += LIST_EVERY;
        assert!(f.tick().is_empty());
        assert_eq!(f.waiting(), 2);
        let jobs = f.after_quiet();
        assert_eq!(jobs.len(), 1);
        f.run(jobs[0].clone()).await;
        assert_eq!(f.paths(), ["Album/02 Two.mp3", "Album/03 Three.mp3"]);

        // Settled: the next listing finds nothing new.
        f.skipped += LIST_EVERY;
        f.tick();
        assert_eq!(f.waiting(), 0);
    }

    #[tokio::test]
    async fn an_offline_or_empty_folder_is_not_deleted_music() {
        let mut f = Fixture::new("offline").await;
        f.list_only();
        let away = f.music.with_file_name("away");
        fs::rename(&f.music, &away).unwrap();
        f.skipped += LIST_EVERY;
        f.tick();
        assert!(matches!(f.root().state, RootState::Offline));

        // An unmounted drive leaves an empty folder behind.
        fs::create_dir_all(&f.music).unwrap();
        f.skipped += LIST_EVERY;
        f.tick();
        assert!(matches!(f.root().state, RootState::Offline));
        assert_eq!(f.waiting(), 0);

        // Back, with a change made in the meantime.
        fs::remove_dir(&f.music).unwrap();
        fs::write(away.join("Album").join("03 Three.mp3"), b"three three").unwrap();
        fs::rename(&away, &f.music).unwrap();
        f.skipped += LIST_EVERY;
        f.tick();
        assert!(matches!(f.root().state, RootState::Listed(_)));
        assert_eq!(f.waiting(), 1);
        assert_eq!(f.paths().len(), 2);
    }

    #[tokio::test]
    async fn a_watched_folder_that_vanishes_or_breaks_is_picked_up_again() {
        let mut f = Fixture::new("broken").await;
        f.tick();
        if !matches!(f.root().state, RootState::Events { .. }) {
            return;
        }
        // The system stopped reporting: listed from then on.
        f.root().broken.store(true, Ordering::Relaxed);
        f.tick();
        assert!(matches!(f.root().state, RootState::Listed(_)));

        let mut g = Fixture::new("vanished").await;
        g.tick();
        g.watches[0].roots[0].folder = g.music.join("gone").to_string_lossy().into_owned();
        look_after_roots(
            &g.db,
            &mut g.watches[0],
            Instant::now() + PROBE_EVERY,
            &CancellationToken::new(),
        );
        assert!(matches!(g.root().state, RootState::Offline));
    }

    #[tokio::test]
    async fn changes_wait_for_a_running_scan_unless_it_covers_them() {
        let mut f = Fixture::new("busy").await;
        f.list_only();
        let song = f.music.join("Album").join("01 One.mp3");
        let set_job = |f: &Fixture, sql: &str| {
            lock(&f.db).execute_batch(sql).unwrap();
        };
        // Started before the change.
        set_job(
            &f,
            "INSERT INTO scan_jobs(id, library_id, status, started_at)
               SELECT 'other', id, 'running', datetime('now', '-1 hour') FROM libraries",
        );
        lock(&f.watches[0].changes).add([song.clone()], Instant::now());
        assert!(f.after_quiet().is_empty());
        assert_eq!(f.waiting(), 1);

        // A whole-library scan still to run makes the change's own scan unnecessary.
        set_job(&f, "UPDATE scan_jobs SET status='pending' WHERE id='other'");
        assert!(f.tick().is_empty());
        assert_eq!(f.waiting(), 0);

        set_job(&f, "UPDATE scan_jobs SET status='done' WHERE id='other'");
        lock(&f.watches[0].changes).add([song], Instant::now() + f.skipped);
        assert_eq!(f.after_quiet().len(), 1);

        // Losing track means scanning the whole library.
        set_job(&f, "UPDATE scan_jobs SET status='done'");
        lock(&f.watches[0].changes).add_everything(Instant::now() + f.skipped);
        let jobs = f.after_quiet();
        assert_eq!(jobs.len(), 1);
        assert_eq!(f.scopes(&jobs[0]), None);
    }

    #[tokio::test]
    async fn only_changes_that_concern_tracks_name_folders() {
        let f = Fixture::new("folders").await;
        fs::write(f.music.join("cover.jpg"), b"x").unwrap();
        let folders = |paths: &[&str]| {
            let paths = paths.iter().map(|path| f.music.join(path)).collect();
            changed_folders(&f.db, &f.library, &paths).unwrap()
        };
        assert_eq!(
            folders(&["cover.jpg", "gone.jpg", "gone.mp3", "Gone"]),
            Some(vec![])
        );
        let album = f.music.join("Album").to_string_lossy().into_owned();
        assert_eq!(
            folders(&["Album/01 One.mp3", "Album/02 Two.mp3"]),
            Some(vec![ScanScope {
                path: album.clone(),
                deep: false
            }])
        );
        assert_eq!(
            folders(&["Album/01 One.mp3", "Album"]),
            Some(vec![ScanScope {
                path: album,
                deep: true
            }])
        );

        let mut many = HashSet::new();
        for index in 0..=MAX_CHANGED_FOLDERS {
            let folder = f.music.join(format!("many {index}"));
            fs::create_dir(&folder).unwrap();
            many.insert(folder);
        }
        assert_eq!(changed_folders(&f.db, &f.library, &many).unwrap(), None);
    }

    #[tokio::test]
    async fn a_library_switched_off_is_no_longer_watched() {
        let mut f = Fixture::new("off").await;
        f.tick();
        assert_eq!(f.watches.len(), 1);
        folder_scan::set_library_watch(&lock(&f.db), &f.library, false).unwrap();
        f.tick();
        assert!(f.watches.is_empty());
    }

    #[test]
    fn changes_are_due_after_quiet_or_a_long_wait() {
        let start = Instant::now();
        let mut changes = Changes::default();
        assert!(!changes.is_due(start + MAX_WAIT));
        changes.add([], start);
        assert!(changes.span.is_none());

        changes.add([PathBuf::from("a.mp3")], start);
        assert!(!changes.is_due(start + QUIET - Duration::from_secs(1)));
        assert!(changes.is_due(start + QUIET));
        // A copy that keeps going is scanned now and then anyway.
        changes.add([PathBuf::from("b.mp3")], start + MAX_WAIT);
        assert!(changes.is_due(start + MAX_WAIT));

        let mut newer = Changes::default();
        newer.add([PathBuf::from("c.mp3")], start + MAX_WAIT);
        newer.restore(changes);
        assert_eq!(newer.paths.len(), 3);
        assert_eq!(newer.span, Some((start, start + MAX_WAIT)));

        newer.add(
            (0..=MAX_CHANGED_PATHS).map(|n| PathBuf::from(n.to_string())),
            start,
        );
        assert!(newer.everything && newer.paths.is_empty());
        let mut other = Changes::default();
        other.add([PathBuf::from("d.mp3")], start);
        other.restore(newer);
        assert!(other.everything && other.paths.is_empty());
    }

    #[test]
    fn events_count_by_what_they_say_about_audio() {
        let root = Path::new("music");
        let recorded = |kind: EventKind, path: &str| {
            let mut changes = Changes::default();
            record_event(root, Event::new(kind).add_path(path.into()), &mut changes);
            changes.paths.len()
        };
        let modified = EventKind::Modify(ModifyKind::Any);
        assert_eq!(recorded(modified, "music/a.mp3"), 1);
        assert_eq!(recorded(modified, "music/Album"), 0);
        assert_eq!(
            recorded(EventKind::Create(CreateKind::Any), "music/Album"),
            1
        );
        assert_eq!(
            recorded(EventKind::Remove(RemoveKind::Any), "music/Album"),
            1
        );
        assert_eq!(recorded(EventKind::Remove(RemoveKind::Any), "music"), 0);
        let renamed = EventKind::Modify(ModifyKind::Name(RenameMode::From));
        assert_eq!(recorded(renamed, "music/Album"), 1);
        let opened = EventKind::Access(notify::event::AccessKind::Any);
        assert_eq!(recorded(opened, "music/a.mp3"), 0);

        let mut changes = Changes::default();
        let lost = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        record_event(root, lost, &mut changes);
        assert!(changes.everything);
    }

    #[test]
    fn only_errors_that_end_a_watch_count_as_broken() {
        assert!(stops_reporting(&ErrorKind::MaxFilesWatch));
        assert!(stops_reporting(&ErrorKind::Io(io::Error::other(
            "device gone"
        ))));
        assert!(!stops_reporting(&ErrorKind::PathNotFound));
        assert!(!stops_reporting(&ErrorKind::Io(
            io::ErrorKind::PermissionDenied.into()
        )));
    }

    #[test]
    fn network_folders_are_not_trusted_to_report_changes() {
        assert!(is_remote_filesystem(0x6969));
        assert!(is_remote_filesystem(0xFE53_4D42));
        assert!(!is_remote_filesystem(0xEF53)); // ext4
        if cfg!(windows) {
            assert!(!reports_changes(r"\\nas\music"));
            assert!(!reports_changes("D:"));
            assert!(!reports_changes("music"));
        }
    }
}
