//! Deep Analysis 2.0 sound profiles (`wip/deep-analysis-2-plan.md`, ADR-0015): where the PANNs sound model lives
//! and the client for `sound_profile_worker.py`, which turns tracks into 256-number profiles (512 bytes of
//! little-endian float16), the background lane that stores them (`track_sound_profiles`) and the in-memory index
//! that finds tracks that sound alike.
//!
//! Every path and argument is chosen by the server; nothing from a request reaches the command line.

use crate::{lane_failures::LaneFailures, DbPool};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
};
use tokio_util::sync::CancellationToken;

/// The PANNs CNN14 checkpoint (Zenodo record 3987831, CC BY 4.0); `sound_model.py` holds its SHA-256.
pub const MODEL_FILE: &str = "Cnn14_mAP=0.431.pth";
pub const MODEL_BYTES: u64 = 327_428_481;
/// What the worker reports and profiles are stored under; a new model, projection or clip rule bumps the version.
pub const MODEL_ID: &str = "panns-cnn14";
pub const MODEL_VERSION: i64 = 1;
/// 256 float16 numbers.
pub const PROFILE_BYTES: usize = 512;
/// Free space the model download asks for.
pub const DOWNLOAD_FREE_BYTES: u64 = 400 * 1000 * 1000;
/// The worker must print something (its ready line or a result) at least this often.
pub const WORKER_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// How long a finished or stopped worker gets to exit and release its output.
const EXIT_GRACE: Duration = Duration::from_secs(5);
/// Error lines kept from the worker's stderr for the log.
const STDERR_TAIL_LINES: usize = 20;
const PYTHON_DIR: [&str; 3] = ["Services", "boogiemix", "python"];

// ── Paths ──────────────────────────────────────────────────────────────────────

/// The `Services/boogiemix/python` folders this server may use (installed layout first, then the source tree).
fn python_dirs() -> Vec<PathBuf> {
    crate::deep_analysis::candidate_roots()
        .into_iter()
        .flat_map(|root| {
            [
                PYTHON_DIR
                    .iter()
                    .fold(root.join("resources"), |p, s| p.join(s)),
                PYTHON_DIR.iter().fold(root, |p, s| p.join(s)),
            ]
        })
        .collect()
}

fn python_file(name: &str) -> Option<PathBuf> {
    python_dirs()
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// `sound_profile_worker.py`.
pub fn worker_script() -> Option<PathBuf> {
    python_file("sound_profile_worker.py")
}

/// `sound_model.py`, which downloads the model.
pub fn model_script() -> Option<PathBuf> {
    python_file("sound_model.py")
}

/// Where Settings › Download puts the model. Windows: the model cache in ProgramData (Remove empties it). Linux:
/// `$TORCH_HOME/panns` when the server has TORCH_HOME (the systemd unit sets it; `install.sh` downloads there),
/// else the model cache.
pub fn download_dir() -> PathBuf {
    download_dir_for(std::env::var_os("TORCH_HOME").map(PathBuf::from))
}

fn download_dir_for(torch_home: Option<PathBuf>) -> PathBuf {
    match torch_home.filter(|p| !cfg!(windows) && !p.as_os_str().is_empty()) {
        Some(home) => home.join("panns"),
        None => crate::deep_analysis::model_cache_path().join("panns"),
    }
}

/// Folders that may hold the model, in lookup order: the download folder, `$TORCH_HOME/panns`, then a manual
/// `bootstrap_env` run's `model-cache/torch/panns` beside the Python files.
pub fn model_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![download_dir()];
    if let Some(home) = std::env::var_os("TORCH_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(home).join("panns"));
    }
    dirs.extend(
        python_dirs()
            .into_iter()
            .map(|dir| dir.join("model-cache").join("torch").join("panns")),
    );
    let mut seen = Vec::new();
    dirs.retain(|d| {
        let fresh = !seen.contains(d);
        seen.push(d.clone());
        fresh
    });
    dirs
}

/// Whether `dir` holds the whole model (the download only gives the file its name after the SHA-256 check).
pub fn model_ready_in(dir: &Path) -> bool {
    std::fs::metadata(dir.join(MODEL_FILE)).is_ok_and(|m| m.is_file() && m.len() == MODEL_BYTES)
}

/// The folder holding the model, when it is downloaded.
pub fn installed_model_dir() -> Option<PathBuf> {
    model_dirs().into_iter().find(|d| model_ready_in(d))
}

// ── Worker protocol ────────────────────────────────────────────────────────────

/// One track to profile.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProfileRequest {
    pub id: String,
    pub path: PathBuf,
    /// Seconds; 0 when unknown (the worker then takes one clip from the start).
    pub duration: f64,
}

/// The worker's first line.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerReady {
    pub model: String,
    pub model_version: i64,
    pub device: String,
    pub threads: u32,
}

/// What became of one track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileOutcome {
    /// 512 bytes: 256 little-endian float16 numbers.
    Profile(Vec<u8>),
    /// `decode_failed`, `too_short`, `bad_request`, `model_failed` or `bad_profile`.
    Failed(String),
}

/// One parsed stdout line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerLine {
    Ready(WorkerReady),
    Result {
        id: Option<String>,
        outcome: ProfileOutcome,
    },
    Fatal {
        key: String,
        detail: String,
    },
    /// Not JSON, or JSON the protocol doesn't know.
    Other,
}

#[derive(Deserialize)]
struct RawLine {
    #[serde(default)]
    ready: bool,
    #[serde(default)]
    fatal: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    profile: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

/// Reads one line the worker printed.
pub fn parse_line(line: &str) -> WorkerLine {
    let line = line.trim();
    if !line.starts_with('{') {
        return WorkerLine::Other;
    }
    let Ok(raw) = serde_json::from_str::<RawLine>(line) else {
        return WorkerLine::Other;
    };
    if raw.ready {
        return serde_json::from_str::<WorkerReady>(line)
            .map(WorkerLine::Ready)
            .unwrap_or(WorkerLine::Other);
    }
    if let Some(key) = raw.fatal {
        return WorkerLine::Fatal {
            key,
            detail: raw.detail.unwrap_or_default(),
        };
    }
    let outcome = match (raw.profile, raw.error) {
        (Some(encoded), _) => match STANDARD.decode(encoded.as_bytes()) {
            Ok(bytes) if bytes.len() == PROFILE_BYTES => ProfileOutcome::Profile(bytes),
            _ => ProfileOutcome::Failed("bad_profile".to_string()),
        },
        (None, Some(error)) => ProfileOutcome::Failed(error),
        (None, None) => return WorkerLine::Other,
    };
    WorkerLine::Result {
        id: raw.id,
        outcome,
    }
}

/// How one batch went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerError {
    /// Python could not be started.
    Spawn(String),
    /// The worker refused to start (`model_missing`, `torch_missing`, `ffmpeg_missing`, `model_load_failed`).
    Fatal {
        key: String,
        detail: String,
    },
    /// The worker stopped before it had answered every track; `received` results were already handed over.
    Exited {
        code: Option<i32>,
        received: usize,
    },
    /// No output for [`WORKER_IDLE_TIMEOUT`].
    Timeout {
        received: usize,
    },
    Cancelled {
        received: usize,
    },
}

/// How to start the worker.
#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub python: PathBuf,
    pub python_args: Vec<String>,
    pub script: PathBuf,
    pub model_dir: PathBuf,
    pub ffmpeg: PathBuf,
    /// PyTorch threads (the plan's `soundProfileThreads`).
    pub threads: u32,
    /// `auto`, `cpu` or `cuda`.
    pub device: &'static str,
}

impl WorkerConfig {
    /// The worker command, with the same no-BLAS-threads environment as the deep-analysis worker (Windows can
    /// deadlock otherwise when Rust starts Python, 0.8.105).
    pub fn command(&self) -> Command {
        let mut cmd = Command::new(&self.python);
        cmd.args(&self.python_args)
            .arg("-u")
            .arg(&self.script)
            .arg("--model-dir")
            .arg(&self.model_dir)
            .arg("--ffmpeg")
            .arg(&self.ffmpeg)
            .arg("--threads")
            .arg(self.threads.max(1).to_string())
            .arg("--device")
            .arg(self.device)
            .env("OMP_NUM_THREADS", "1")
            .env("OPENBLAS_NUM_THREADS", "1")
            .env("MKL_NUM_THREADS", "1")
            .env("BLAS_NUM_THREADS", "1")
            .env("PYTHONIOENCODING", "utf-8");
        cmd
    }
}

/// Profiles one batch: writes every request, closes stdin, and hands each result to `on_result` as it arrives
/// (in request order). Returns the worker's ready line once every request has an answer.
pub async fn run_batch<F>(
    mut cmd: Command,
    items: &[ProfileRequest],
    cancel: &CancellationToken,
    idle_timeout: Duration,
    mut on_result: F,
) -> Result<WorkerReady, WorkerError>
where
    F: FnMut(&ProfileRequest, ProfileOutcome),
{
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    crate::boogiemix_setup::hide_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| WorkerError::Spawn(e.to_string()))?;

    // The whole batch goes in at once and stdin closes; the worker decodes ahead and answers as it goes.
    let mut input = Vec::new();
    for item in items {
        if let Ok(line) = serde_json::to_string(item) {
            input.extend_from_slice(line.as_bytes());
            input.push(b'\n');
        }
    }
    let writer = child.stdin.take().map(|mut stdin| {
        tokio::spawn(async move {
            // A worker that stops early closes its end; that shows up below as an early exit.
            let _ = stdin.write_all(&input).await;
            let _ = stdin.shutdown().await;
        })
    });
    let stderr_tail = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut tail = std::collections::VecDeque::new();
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::debug!("[sound-profiles] worker: {line}");
                tail.push_back(line);
                if tail.len() > STDERR_TAIL_LINES {
                    tail.pop_front();
                }
            }
            tail.into_iter().collect::<Vec<_>>().join("\n")
        })
    });
    let Some(stdout) = child.stdout.take() else {
        return Err(WorkerError::Spawn("no stdout".to_string()));
    };
    let mut lines = BufReader::new(stdout).lines();

    let mut ready: Option<WorkerReady> = None;
    let mut received = 0usize;
    let outcome = loop {
        if ready.is_some() && received == items.len() {
            break Ok(());
        }
        let next = tokio::select! {
            _ = cancel.cancelled() => break Err(WorkerError::Cancelled { received }),
            next = tokio::time::timeout(idle_timeout, lines.next_line()) => next,
        };
        let line = match next {
            Err(_) => break Err(WorkerError::Timeout { received }),
            Ok(Ok(Some(line))) => line,
            Ok(Ok(None)) | Ok(Err(_)) => {
                let code = child.wait().await.ok().and_then(|s| s.code());
                break Err(WorkerError::Exited { code, received });
            }
        };
        match parse_line(&line) {
            WorkerLine::Ready(r) => ready = Some(r),
            WorkerLine::Fatal { key, detail } => break Err(WorkerError::Fatal { key, detail }),
            WorkerLine::Result { id, outcome } if ready.is_some() => {
                let Some(item) = items.get(received) else {
                    continue;
                };
                // Answers come in request order; a mismatched id means the worker lost track.
                let outcome = match id {
                    Some(id) if id != item.id => ProfileOutcome::Failed("bad_request".to_string()),
                    _ => outcome,
                };
                received += 1;
                on_result(item, outcome);
            }
            WorkerLine::Result { .. } | WorkerLine::Other => {
                tracing::debug!("[sound-profiles] worker said: {line}");
            }
        }
    };

    // A worker that answered everything exits on its own once stdin is closed; one that doesn't is stopped, with
    // the interpreter a venv's launcher started.
    if outcome.is_err()
        || tokio::time::timeout(EXIT_GRACE, child.wait())
            .await
            .is_err()
    {
        crate::boogiemix_setup::kill_tree(&mut child).await;
    }
    if let Some(writer) = writer {
        writer.abort();
    }
    // Something the worker started may still hold stderr open; don't wait on it for long.
    if let Some(task) = stderr_tail {
        if let Ok(Ok(tail)) = tokio::time::timeout(EXIT_GRACE, task).await {
            if outcome.is_err() && !tail.is_empty() {
                tracing::warn!("[sound-profiles] worker output before it stopped:\n{tail}");
            }
        }
    }
    outcome.and_then(|()| {
        ready.ok_or(WorkerError::Exited {
            code: None,
            received,
        })
    })
}

// ── Lane ───────────────────────────────────────────────────────────────────────
//
// Profiles every track in the background, a batch of `BATCH` per worker process. It follows deep analysis's
// switches (off, Pause background), waits while a scan, a mix render or a full setup runs, and takes turns with
// deep analysis: jobs someone asked for go first; while the lane has work, background deep-analysis jobs wait
// for it (`wants_cpu`), so the one-off pass over the library isn't starved by days of background analysis.

/// PyTorch threads for the worker (plan §0: default 4, at most about physical cores − 2). No Settings control yet.
pub const THREADS_KEY: &str = "boogiemixSoundProfileThreads";
const DEFAULT_THREADS: u32 = 4;
/// Tracks per worker process (the model loads once per batch; memory stays flat well past this, plan §0).
const BATCH: usize = 200;
const LANE_TICK: Duration = Duration::from_secs(60);
/// How long the lane's claim keeps background deep analysis waiting after the lane last asked.
const CPU_CLAIM_TTL: Duration = Duration::from_secs(180);
/// After the worker refuses to start (no PyTorch, unreadable model), the lane waits this long before trying again.
const FATAL_BACKOFF: Duration = Duration::from_secs(30 * 60);

/// A pass is going (re-entrancy guard).
static LANE_ACTIVE: AtomicBool = AtomicBool::new(false);
/// A batch is being profiled.
static WORKING: AtomicBool = AtomicBool::new(false);
static FAILURES: LaneFailures = LaneFailures::new("sound profiles");
static CPU_CLAIM: Mutex<Option<Instant>> = Mutex::new(None);
static FATAL_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// True while a batch is being profiled.
pub fn is_running() -> bool {
    WORKING.load(Ordering::SeqCst)
}

/// Files the lane has given up on since the server started.
pub fn failed_count() -> usize {
    FAILURES.count()
}

/// Whether background deep analysis should wait: the lane has tracks to profile.
pub fn wants_cpu() -> bool {
    lock(&CPU_CLAIM).is_some_and(|at| at.elapsed() < CPU_CLAIM_TTL)
}

fn set_cpu_claim(on: bool) {
    *lock(&CPU_CLAIM) = on.then(Instant::now);
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// PyTorch threads: the setting (default 4), between 1 and half the logical CPUs minus two.
pub fn thread_count(raw: Option<&str>, logical_cpus: usize) -> u32 {
    let cap = (logical_cpus / 2).saturating_sub(2).max(1) as u32;
    raw.and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(DEFAULT_THREADS)
        .clamp(1, cap)
}

/// Why the lane is waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneHold {
    /// Deep analysis is switched off.
    Disabled,
    /// Deep analysis's Pause background is on.
    Paused,
    NoModel,
    Setup,
    Scan,
    MixRender,
    DeepAnalysis,
}

/// The deep-analysis settings the lane follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LaneSettings {
    enabled: bool,
    paused: bool,
    threads: u32,
    device: &'static str,
}

fn setting_bool(conn: &rusqlite::Connection, key: &str, default: bool) -> bool {
    match boogiebox_db::boogiemix::get_setting(conn, key)
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("true") => true,
        Some("false") => false,
        _ => default,
    }
}

fn lane_settings(conn: &rusqlite::Connection) -> LaneSettings {
    let logical = std::thread::available_parallelism().map_or(4, |n| n.get());
    LaneSettings {
        enabled: setting_bool(conn, "boogiemixDeepAnalysisEnabled", true),
        paused: setting_bool(conn, "boogiemixDeepAnalysisPauseBackground", false),
        threads: thread_count(
            boogiebox_db::boogiemix::get_setting(conn, THREADS_KEY).as_deref(),
            logical,
        ),
        device: if setting_bool(conn, "boogiemixDeepAnalysisPreferGpu", true) {
            "auto"
        } else {
            "cpu"
        },
    }
}

/// Holds that need no database: a mix render or a full setup.
fn process_hold() -> Option<LaneHold> {
    if crate::mix_priority_gate::is_active() {
        Some(LaneHold::MixRender)
    } else if crate::boogiemix_setup::hub().is_rebuilding() {
        Some(LaneHold::Setup)
    } else {
        None
    }
}

/// Why the lane would wait right now, for the status route (`None`: it can work). Reads the database.
pub fn current_hold(conn: &rusqlite::Connection, model_ready: bool) -> Option<LaneHold> {
    let settings = lane_settings(conn);
    if !settings.enabled {
        return Some(LaneHold::Disabled);
    }
    if settings.paused {
        return Some(LaneHold::Paused);
    }
    if !model_ready {
        return Some(LaneHold::NoModel);
    }
    if let Some(hold) = process_hold() {
        return Some(hold);
    }
    if boogiebox_db::sound_profiles::scan_running(conn).unwrap_or(false) {
        return Some(LaneHold::Scan);
    }
    if boogiebox_db::sound_profiles::deep_analysis_busy(conn).unwrap_or(false) {
        return Some(LaneHold::DeepAnalysis);
    }
    None
}

/// Starts the lane: a pass now, then every minute until `cancel`. Each tick also drops an idle index.
pub fn start_sound_profile_scheduler(db: DbPool, cancel: CancellationToken) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(LANE_TICK);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = interval.tick() => {
                    drop_idle_index();
                    run_until_done(&db, &cancel).await;
                }
            }
        }
    });
}

/// Profiles batches until nothing is left or something asks the lane to wait.
pub async fn run_until_done(db: &DbPool, cancel: &CancellationToken) {
    if lock(&FATAL_UNTIL).is_some_and(|until| Instant::now() < until) {
        return;
    }
    let ready = tokio::task::spawn_blocking(|| {
        let model_dir = installed_model_dir();
        (model_dir, worker_script())
    })
    .await;
    let Ok((Some(model_dir), Some(script))) = ready else {
        set_cpu_claim(false);
        return;
    };
    let mut source = RealWorker {
        python: None,
        script,
        model_dir,
        ffmpeg: crate::ffmpeg::resolve_ffmpeg(),
    };
    run_lane(db, cancel, &mut source).await;
}

/// Where the lane gets its worker command.
trait WorkerSource {
    async fn command(&mut self, settings: &LaneSettings) -> Option<Command>;
}

/// The real worker: the BoogieMix Python (looked up once per pass, only when there is work).
struct RealWorker {
    python: Option<Option<(PathBuf, Vec<String>)>>,
    script: PathBuf,
    model_dir: PathBuf,
    ffmpeg: PathBuf,
}

impl WorkerSource for RealWorker {
    async fn command(&mut self, settings: &LaneSettings) -> Option<Command> {
        if self.python.is_none() {
            self.python = Some(crate::deep_analysis::python_command().await);
        }
        let (python, python_args) = self.python.as_ref()?.as_ref()?;
        Some(
            WorkerConfig {
                python: python.clone(),
                python_args: python_args.clone(),
                script: self.script.clone(),
                model_dir: self.model_dir.clone(),
                ffmpeg: self.ffmpeg.clone(),
                threads: settings.threads,
                device: settings.device,
            }
            .command(),
        )
    }
}

/// What one look at the database found.
enum Step {
    Hold,
    Done,
    Work {
        settings: LaneSettings,
        work: Vec<boogiebox_db::sound_profiles::ProfileWork>,
        deep_busy: bool,
    },
}

/// The lane loop, with the worker command supplied by the caller (tests use a stand-in worker).
async fn run_lane(db: &DbPool, cancel: &CancellationToken, source: &mut impl WorkerSource) {
    if LANE_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let mut keep_claim = false;
    while !cancel.is_cancelled() && process_hold().is_none() {
        let skip = FAILURES.skipped();
        let step = blocking(db, move |conn| {
            let settings = lane_settings(conn);
            if !settings.enabled
                || settings.paused
                || boogiebox_db::sound_profiles::scan_running(conn)?
            {
                return Ok(Step::Hold);
            }
            let work = boogiebox_db::sound_profiles::tracks_needing_profiles(
                conn,
                MODEL_ID,
                MODEL_VERSION,
                BATCH,
                &skip,
            )?;
            if work.is_empty() {
                return Ok(Step::Done);
            }
            let deep_busy = boogiebox_db::sound_profiles::deep_analysis_busy(conn)?;
            Ok(Step::Work {
                settings,
                work,
                deep_busy,
            })
        })
        .await;
        let (settings, work) = match step {
            Ok(Step::Work {
                deep_busy: true, ..
            }) => {
                // Background deep analysis stops taking new jobs; a later tick starts once the running one ends.
                set_cpu_claim(true);
                keep_claim = true;
                break;
            }
            Ok(Step::Work { settings, work, .. }) => (settings, work),
            Ok(Step::Hold | Step::Done) => break,
            Err(error) => {
                tracing::warn!("[sound-profiles] lane stopped: {error}");
                break;
            }
        };
        set_cpu_claim(true);
        let Some(cmd) = source.command(&settings).await else {
            tracing::debug!("[sound-profiles] no BoogieMix Python; waiting");
            break;
        };
        match profile_batch(db, cancel, cmd, work, true).await.0 {
            BatchEnd::More => {}
            BatchEnd::Stop => break,
        }
    }
    if !keep_claim {
        set_cpu_claim(false);
    }
    LANE_ACTIVE.store(false, Ordering::SeqCst);
}

enum BatchEnd {
    More,
    Stop,
}

/// Profiles one batch with one worker process and stores what comes back; returns how many profiles were stored.
/// A background batch (`follow_hold`) stops when a mix render or a full setup starts; a mix's own pass doesn't.
async fn profile_batch(
    db: &DbPool,
    cancel: &CancellationToken,
    cmd: Command,
    work: Vec<boogiebox_db::sound_profiles::ProfileWork>,
    follow_hold: bool,
) -> (BatchEnd, usize) {
    let (present, missing) = tokio::task::spawn_blocking(move || {
        work.into_iter()
            .partition::<Vec<_>, _>(|w| Path::new(&w.file_path).is_file())
    })
    .await
    .unwrap_or_default();
    for w in &missing {
        FAILURES.note_missing(&w.track_id);
    }
    if present.is_empty() {
        // Nothing in the batch was there: the share may be offline. Try again next tick.
        tracing::info!(
            "[sound-profiles] {} files not found; waiting for the next check",
            missing.len()
        );
        return (BatchEnd::Stop, 0);
    }
    let items: Vec<ProfileRequest> = present
        .into_iter()
        .map(|w| ProfileRequest {
            id: w.track_id,
            path: PathBuf::from(w.file_path),
            duration: w.duration,
        })
        .collect();

    // A mix render or a full setup stops the batch; what was profiled so far is kept.
    let batch_cancel = cancel.child_token();
    let watcher = {
        let token = batch_cancel.clone();
        tokio::spawn(async move {
            while !token.is_cancelled() {
                if follow_hold && process_hold().is_some() {
                    token.cancel();
                    break;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        })
    };
    WORKING.store(true, Ordering::SeqCst);
    let started = Instant::now();
    let mut profiles: Vec<(String, Vec<u8>)> = Vec::new();
    let mut failures: Vec<(String, String)> = Vec::new();
    let result = run_batch(
        cmd,
        &items,
        &batch_cancel,
        WORKER_IDLE_TIMEOUT,
        |item, outcome| match outcome {
            ProfileOutcome::Profile(bytes) => profiles.push((item.id.clone(), bytes)),
            ProfileOutcome::Failed(error) => failures.push((item.id.clone(), error)),
        },
    )
    .await;
    batch_cancel.cancel();
    let _ = watcher.await;

    for (id, error) in &failures {
        // Too short or unreadable as a request won't change on a retry.
        FAILURES.note_failure(id, matches!(error.as_str(), "too_short" | "bad_request"));
    }
    let stored = profiles.len();
    for (id, bytes) in &profiles {
        index_upsert(db, id, bytes);
    }
    let write = blocking(db, move |conn| {
        boogiebox_db::sound_profiles::record_profiles(conn, MODEL_ID, MODEL_VERSION, &profiles)
    })
    .await;
    WORKING.store(false, Ordering::SeqCst);
    if let Err(error) = write {
        tracing::warn!("[sound-profiles] storing profiles failed: {error}");
        return (BatchEnd::Stop, 0);
    }

    let secs = started.elapsed().as_secs_f64();
    let end = match result {
        Ok(ready) => {
            tracing::info!(
                "[sound-profiles] batch: {stored} profiled, {} failed, {} missing, {:.0} s on {} ({} threads)",
                failures.len(),
                missing.len(),
                secs,
                ready.device,
                ready.threads
            );
            BatchEnd::More
        }
        Err(WorkerError::Cancelled { received }) => {
            tracing::info!("[sound-profiles] batch stopped after {received} tracks");
            BatchEnd::Stop
        }
        Err(WorkerError::Exited { received, .. } | WorkerError::Timeout { received }) => {
            // The track the worker was on when it died or hung is the likely cause: count it against that file.
            if let Some(item) = items.get(received) {
                FAILURES.note_failure(&item.id, false);
            }
            tracing::warn!(
                "[sound-profiles] worker stopped after {received} of {} tracks ({result:?})",
                items.len()
            );
            BatchEnd::More
        }
        Err(error) => {
            tracing::warn!(
                "[sound-profiles] worker could not run ({error:?}); trying again in 30 minutes"
            );
            *lock(&FATAL_UNTIL) = Some(Instant::now() + FATAL_BACKOFF);
            BatchEnd::Stop
        }
    };
    (end, stored)
}

// ── A mix's own tracks ─────────────────────────────────────────────────────────
//
// The counterpart of the priority deep-analysis jobs a mix queues: before the planner asks how alike the tracks
// sound, the ones without a profile are profiled now instead of waiting for the background lane (which stands
// down while a mix renders).

/// How long the background lane gets to stop its batch and let go (its watcher looks every second, then the
/// worker gets its exit grace).
const LANE_RELEASE_WAIT: Duration = Duration::from_secs(20);

/// How long a mix waits for its own profiles: the worker's start (torch import up to ~5 s) plus about a second a
/// track on a slow CPU, at most three minutes.
fn mix_pass_budget(tracks: usize) -> Duration {
    Duration::from_secs((20 + 2 * tracks as u64).min(180))
}

/// Holds [`LANE_ACTIVE`] for a mix pass; lets go on drop, also when the pass is dropped half way.
struct LaneTurn;

impl Drop for LaneTurn {
    fn drop(&mut self) {
        LANE_ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// Takes the lane once the background pass (if any) has let go, waiting up to `wait`.
async fn take_lane(wait: Duration) -> Option<LaneTurn> {
    let until = Instant::now() + wait;
    loop {
        if LANE_ACTIVE
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            return Some(LaneTurn);
        }
        if Instant::now() >= until {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Profiles the tracks of a mix that have no profile yet (copies through their preferred track), within
/// [`mix_pass_budget`]. Follows deep analysis's on/off switch, not Pause background: someone asked for this mix.
/// What is profiled by the budget is kept; the rest is left to the background lane. Returns how many tracks were
/// profiled. Never fails.
pub async fn profile_mix_tracks(
    db: &DbPool,
    track_ids: &[String],
    cancel: &CancellationToken,
) -> usize {
    if lock(&FATAL_UNTIL).is_some_and(|until| Instant::now() < until) {
        return 0;
    }
    let ready = tokio::task::spawn_blocking(|| (installed_model_dir(), worker_script())).await;
    let Ok((Some(model_dir), Some(script))) = ready else {
        return 0;
    };
    let mut source = RealWorker {
        python: None,
        script,
        model_dir,
        ffmpeg: crate::ffmpeg::resolve_ffmpeg(),
    };
    mix_pass(
        db,
        track_ids,
        cancel,
        &mut source,
        mix_pass_budget(track_ids.len()),
    )
    .await
}

/// The mix pass, with the worker command supplied by the caller (tests use a stand-in worker).
async fn mix_pass(
    db: &DbPool,
    track_ids: &[String],
    cancel: &CancellationToken,
    source: &mut impl WorkerSource,
    budget: Duration,
) -> usize {
    let ids = track_ids.to_vec();
    let skip = FAILURES.skipped();
    let found = blocking(db, move |conn| {
        let settings = lane_settings(conn);
        if !settings.enabled {
            return Ok(None);
        }
        let work: Vec<_> = boogiebox_db::sound_profiles::tracks_needing_profiles_among(
            conn,
            MODEL_ID,
            MODEL_VERSION,
            &ids,
        )?
        .into_iter()
        .filter(|w| !skip.contains(&w.track_id))
        .take(BATCH)
        .collect();
        Ok((!work.is_empty()).then_some((settings, work)))
    })
    .await;
    let (settings, work) = match found {
        Ok(Some(found)) => found,
        Ok(None) => return 0,
        Err(error) => {
            tracing::warn!("[sound-profiles] mix tracks not checked: {error}");
            return 0;
        }
    };
    let Some(_turn) = take_lane(LANE_RELEASE_WAIT).await else {
        tracing::info!("[sound-profiles] lane still busy; the mix goes without new profiles");
        return 0;
    };
    let Some(cmd) = source.command(&settings).await else {
        return 0;
    };
    tracing::info!("[sound-profiles] profiling {} mix tracks first", work.len());
    let pass_cancel = cancel.child_token();
    let deadline = {
        let token = pass_cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(budget).await;
            token.cancel();
        })
    };
    let (_, stored) = profile_batch(db, &pass_cancel, cmd, work, false).await;
    deadline.abort();
    stored
}

pub(crate) async fn blocking<T: Send + 'static>(
    db: &DbPool,
    work: impl FnOnce(&rusqlite::Connection) -> rusqlite::Result<T> + Send + 'static,
) -> Result<T, String> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        work(&conn)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

// ── Index ──────────────────────────────────────────────────────────────────────
//
// Every current profile as unit-length f32 (60k tracks ≈ 60 MB), loaded on first use in short reads, kept up to
// date as the lane stores profiles, and dropped after `INDEX_IDLE` unused. Search is brute-force cosine (a dot
// product of unit vectors): 60k × 256 multiply-adds, a few milliseconds.

pub const PROFILE_DIMS: usize = PROFILE_BYTES / 2;
const INDEX_PAGE: usize = 5000;
const INDEX_IDLE: Duration = Duration::from_secs(30 * 60);

/// Profiles in memory.
#[derive(Default)]
pub struct SoundIndex {
    ids: Vec<String>,
    positions: HashMap<String, usize>,
    vectors: Vec<f32>,
}

impl SoundIndex {
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Adds or replaces a profile; a silent (all-zero) or malformed profile is left out.
    pub fn upsert(&mut self, id: &str, profile: &[u8]) {
        let Some(vector) = unit_vector(profile) else {
            return;
        };
        match self.positions.get(id) {
            Some(&at) => {
                self.vectors[at * PROFILE_DIMS..(at + 1) * PROFILE_DIMS].copy_from_slice(&vector)
            }
            None => {
                self.positions.insert(id.to_string(), self.ids.len());
                self.ids.push(id.to_string());
                self.vectors.extend_from_slice(&vector);
            }
        }
    }

    /// The profiled track ids, in index order.
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    pub fn vector(&self, id: &str) -> Option<&[f32]> {
        self.positions
            .get(id)
            .map(|&at| &self.vectors[at * PROFILE_DIMS..(at + 1) * PROFILE_DIMS])
    }

    /// The `limit` tracks most like `seed` (cosine, highest first), among those `accept` lets through.
    pub fn nearest(
        &self,
        seed: &[f32],
        limit: usize,
        mut accept: impl FnMut(&str) -> bool,
    ) -> Vec<(String, f32)> {
        if seed.len() != PROFILE_DIMS || limit == 0 {
            return Vec::new();
        }
        let mut scored: Vec<(usize, f32)> = self
            .vectors
            .as_chunks::<PROFILE_DIMS>()
            .0
            .iter()
            .enumerate()
            .map(|(i, v)| (i, v.iter().zip(seed).map(|(a, b)| a * b).sum::<f32>()))
            .collect();
        scored.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        scored
            .into_iter()
            .filter(|(i, _)| accept(&self.ids[*i]))
            .take(limit)
            .map(|(i, score)| (self.ids[i].clone(), score))
            .collect()
    }
}

/// An IEEE half-precision number as f32.
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let fraction = f32::from(bits & 0x3ff);
    match exponent {
        0 => sign * fraction * 2f32.powi(-24),
        31 if fraction == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        _ => sign * (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15),
    }
}

/// A stored profile as a unit-length vector; `None` when it is malformed, silent or not finite.
pub fn unit_vector(profile: &[u8]) -> Option<Vec<f32>> {
    if profile.len() != PROFILE_BYTES {
        return None;
    }
    let vector: Vec<f32> = profile
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f16_to_f32(u16::from_le_bytes(*b)))
        .collect();
    let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
    (norm.is_finite() && norm > 0.0).then(|| vector.into_iter().map(|x| x / norm).collect())
}

struct LoadedIndex {
    index: SoundIndex,
    last_used: Instant,
    /// The database it was loaded from (`Arc` address): another database means another index.
    source: usize,
}

pub(crate) fn db_key(db: &DbPool) -> usize {
    std::sync::Arc::as_ptr(db) as usize
}

static INDEX: Mutex<Option<LoadedIndex>> = Mutex::new(None);
static INDEX_LOAD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Keeps a loaded index current (the lane calls it for every profile it stores).
fn index_upsert(db: &DbPool, id: &str, profile: &[u8]) {
    if let Some(loaded) = lock(&INDEX).as_mut().filter(|l| l.source == db_key(db)) {
        loaded.index.upsert(id, profile);
    }
}

/// Forgets the index (another database became active).
pub fn reset_index() {
    *lock(&INDEX) = None;
    *lock(&SCALE) = None;
    crate::album_similarity::reset();
}

fn drop_idle_index() {
    let mut slot = lock(&INDEX);
    if slot
        .as_ref()
        .is_some_and(|l| l.last_used.elapsed() >= INDEX_IDLE)
    {
        *slot = None;
        crate::album_similarity::reset();
        tracing::debug!("[sound-profiles] index dropped after being idle");
    }
}

/// Runs `f` on the index, loading it first if needed (page by page, the DB lock released between pages).
pub async fn with_index<T>(db: &DbPool, f: impl FnOnce(&SoundIndex) -> T) -> Result<T, String> {
    let source = db_key(db);
    {
        let mut slot = lock(&INDEX);
        if let Some(loaded) = slot.as_mut().filter(|l| l.source == source) {
            loaded.last_used = Instant::now();
            return Ok(f(&loaded.index));
        }
    }
    let _loading = INDEX_LOAD.lock().await;
    if !lock(&INDEX).as_ref().is_some_and(|l| l.source == source) {
        let mut index = SoundIndex::default();
        let mut after = String::new();
        loop {
            let from = after.clone();
            let page = blocking(db, move |conn| {
                boogiebox_db::sound_profiles::profiles_page(
                    conn,
                    MODEL_ID,
                    MODEL_VERSION,
                    &from,
                    INDEX_PAGE,
                )
            })
            .await?;
            let Some((last, _)) = page.last() else {
                break;
            };
            after = last.clone();
            let full = page.len() == INDEX_PAGE;
            for (id, profile) in &page {
                index.upsert(id, profile);
            }
            if !full {
                break;
            }
        }
        tracing::info!("[sound-profiles] index loaded: {} profiles", index.len());
        *lock(&INDEX) = Some(LoadedIndex {
            index,
            last_used: Instant::now(),
            source,
        });
    }
    let mut slot = lock(&INDEX);
    let loaded = slot
        .as_mut()
        .filter(|l| l.source == source)
        .ok_or("index not loaded")?;
    loaded.last_used = Instant::now();
    Ok(f(&loaded.index))
}

// ── BoogieMix ─────────────────────────────────────────────────────────────────────
//
// The mix planner orders tracks partly by how alike they sound. A raw cosine means little on its own (how close
// two profiles usually are depends on the library), so it becomes a percentile of the library's own spread: 0.9
// means more alike than 90 % of random pairs of tracks in this library.

/// Profiles sampled for the library's spread (every pair among them is measured).
const SCALE_SAMPLE: usize = 800;
const SCALE_POINTS: usize = 101;

/// The library's spread of similarity: the cosine at each percentile of random pairs.
#[derive(Debug, Clone, PartialEq)]
pub struct SimilarityScale {
    quantiles: Vec<f32>,
}

impl SimilarityScale {
    /// From every pair among `vectors` (unit length); `None` under two vectors.
    pub fn from_vectors(vectors: &[Vec<f32>]) -> Option<Self> {
        let mut cosines = Vec::with_capacity(vectors.len() * vectors.len().saturating_sub(1) / 2);
        for (i, a) in vectors.iter().enumerate() {
            for b in &vectors[i + 1..] {
                cosines.push(dot(a, b));
            }
        }
        if cosines.is_empty() {
            return None;
        }
        cosines.sort_unstable_by(f32::total_cmp);
        let last = cosines.len() - 1;
        let quantiles = (0..SCALE_POINTS)
            .map(|k| cosines[k * last / (SCALE_POINTS - 1)])
            .collect();
        Some(Self { quantiles })
    }

    /// The share of the library's pairs less alike than `cosine`, 0..=1.
    pub fn percentile(&self, cosine: f32) -> f64 {
        let q = &self.quantiles;
        let top = q.len() - 1;
        if cosine.is_nan() || cosine <= q[0] {
            return 0.0;
        }
        if cosine >= q[top] {
            return 1.0;
        }
        let above = q.partition_point(|&x| x <= cosine);
        let below = above - 1;
        let span = q[above] - q[below];
        let within = if span > 0.0 {
            f64::from((cosine - q[below]) / span)
        } else {
            0.0
        };
        (below as f64 + within) / top as f64
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// How alike the tracks of one mix sound, by their position in the mix: library percentiles, `None` for a pair
/// where either track has no profile. Empty when nothing is known, so the planner orders as it did before.
#[derive(Debug, Clone, Default)]
pub struct SoundAffinity {
    n: usize,
    cells: Vec<Option<f32>>,
}

impl SoundAffinity {
    /// `vectors[i]` is track i's unit profile, if it has one.
    pub fn new(vectors: &[Option<Vec<f32>>], scale: &SimilarityScale) -> Self {
        let n = vectors.len();
        let mut cells = vec![None; n * n];
        for (i, a) in vectors.iter().enumerate() {
            for (j, b) in vectors.iter().enumerate().skip(i + 1) {
                if let (Some(a), Some(b)) = (a, b) {
                    let p = scale.percentile(dot(a, b)) as f32;
                    cells[i * n + j] = Some(p);
                    cells[j * n + i] = Some(p);
                }
            }
        }
        Self { n, cells }
    }

    /// Tracks `a` and `b`: 0 (less alike than any random pair) to 1 (more alike than any).
    pub fn between(&self, a: usize, b: usize) -> Option<f64> {
        if a >= self.n || b >= self.n || a == b {
            return None;
        }
        self.cells[a * self.n + b].map(f64::from)
    }

    /// How many tracks have a profile.
    pub fn profiled(&self) -> usize {
        (0..self.n)
            .filter(|&i| (0..self.n).any(|j| self.cells[i * self.n + j].is_some()))
            .count()
    }
}

impl SoundIndex {
    /// Up to `count` profiles spread evenly over the index (same picks for the same index).
    pub(crate) fn spread_sample(&self, count: usize) -> Vec<Vec<f32>> {
        let len = self.len();
        let count = count.min(len);
        (0..count)
            .map(|k| {
                let at = k * len / count;
                self.vectors[at * PROFILE_DIMS..(at + 1) * PROFILE_DIMS].to_vec()
            })
            .collect()
    }
}

struct CachedScale {
    source: usize,
    len: usize,
    scale: std::sync::Arc<SimilarityScale>,
}

static SCALE: Mutex<Option<CachedScale>> = Mutex::new(None);

/// The library's scale, measured again once the index has grown or shrunk by more than 2 %.
fn cached_scale(source: usize, len: usize) -> Option<std::sync::Arc<SimilarityScale>> {
    lock(&SCALE)
        .as_ref()
        .filter(|c| c.source == source && c.len.abs_diff(len) * 50 <= len)
        .map(|c| c.scale.clone())
}

/// Sound similarity between the tracks of a mix (copies use their preferred copy's profile). Never fails: without
/// profiles, or on an error, the result is empty and the planner orders as before.
pub async fn mix_affinity(db: &DbPool, track_ids: &[String]) -> SoundAffinity {
    match load_mix_affinity(db, track_ids).await {
        Ok(affinity) => affinity,
        Err(err) => {
            tracing::warn!("[sound-profiles] mix similarity unavailable: {err}");
            SoundAffinity::default()
        }
    }
}

async fn load_mix_affinity(db: &DbPool, track_ids: &[String]) -> Result<SoundAffinity, String> {
    let ids = track_ids.to_vec();
    let owners = blocking(db, move |conn| {
        ids.iter()
            .map(|id| boogiebox_db::sound_profiles::profile_owner(conn, id))
            .collect::<rusqlite::Result<Vec<_>>>()
    })
    .await?;
    Ok(match affinity_inputs(db, owners).await? {
        Some((vectors, scale)) => SoundAffinity::new(&vectors, &scale),
        None => SoundAffinity::default(),
    })
}

/// What a `SoundAffinity` is built from: the profile behind each of `owners` (tracks whose own profile counts), and
/// the library's scale. `None` when fewer than two have one.
#[allow(clippy::type_complexity)]
pub(crate) async fn affinity_inputs(
    db: &DbPool,
    owners: Vec<Option<String>>,
) -> Result<Option<(Vec<Option<Vec<f32>>>, std::sync::Arc<SimilarityScale>)>, String> {
    if owners.iter().all(Option::is_none) {
        return Ok(None);
    }
    let source = db_key(db);
    let (vectors, sample, len) = with_index(db, move |index| {
        let vectors: Vec<Option<Vec<f32>>> = owners
            .iter()
            .map(|owner| {
                owner
                    .as_deref()
                    .and_then(|id| index.vector(id))
                    .map(<[f32]>::to_vec)
            })
            .collect();
        let sample = cached_scale(source, index.len())
            .is_none()
            .then(|| index.spread_sample(SCALE_SAMPLE));
        (vectors, sample, index.len())
    })
    .await?;
    if vectors.iter().filter(|v| v.is_some()).count() < 2 {
        return Ok(None);
    }
    let scale = settle_scale(source, len, sample).await?;
    Ok(scale.map(|scale| (vectors, scale)))
}

/// The cached scale, or one measured from `sample` (and cached) when the cache was stale. `None` under two
/// profiles.
async fn settle_scale(
    source: usize,
    len: usize,
    sample: Option<Vec<Vec<f32>>>,
) -> Result<Option<std::sync::Arc<SimilarityScale>>, String> {
    let Some(sample) = sample else {
        return cached_scale(source, len)
            .map(Some)
            .ok_or_else(|| "library scale went away".to_string());
    };
    let Some(scale) = tokio::task::spawn_blocking(move || SimilarityScale::from_vectors(&sample))
        .await
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let scale = std::sync::Arc::new(scale);
    *lock(&SCALE) = Some(CachedScale {
        source,
        len,
        scale: scale.clone(),
    });
    Ok(Some(scale))
}

/// The library's similarity scale (cached; measured again after the index changes by more than 2 %). `None` under
/// two profiles.
pub async fn library_scale(db: &DbPool) -> Result<Option<std::sync::Arc<SimilarityScale>>, String> {
    let source = db_key(db);
    let (sample, len) = with_index(db, move |index| {
        let sample = cached_scale(source, index.len())
            .is_none()
            .then(|| index.spread_sample(SCALE_SAMPLE));
        (sample, index.len())
    })
    .await?;
    settle_scale(source, len, sample).await
}

// ── Sounds like ────────────────────────────────────────────────────────────────
//
// "Sounds Like This", Sound Radio and Subsonic Instant Mix pick from the index's nearest tracks: the seed's own
// album(s) and song left out, one version of each song (compilations repeat tracks), at most a few per artist,
// only the libraries asked for.

/// Where a list starts.
#[derive(Debug, Clone)]
pub enum SoundSeed {
    /// A track (a copy uses its preferred copy's profile).
    Track(String),
    /// Several tracks (an album's or an artist's): their profiles averaged.
    Tracks(Vec<String>),
}

/// How many tracks, and how many per artist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickOptions {
    pub limit: usize,
    pub per_artist: usize,
}

/// A picked list, best match first; `seed` is the seed track's row for a single-track seed.
pub struct SoundsLike {
    pub seed: Option<boogiebox_db::music::TrackRow>,
    pub tracks: Vec<(boogiebox_db::sound_profiles::SoundCandidate, f32)>,
}

/// A song's title without version suffixes, folded: "Phose (Original Mix)", "Phose [Remastered]" and
/// "Phose - Radio Edit" are all "phose". Brackets the title starts with belong to it: "(I've Had) The Time"; a title that is
/// only brackets has no key.
pub fn title_key(title: &str) -> String {
    let title = title.trim_start();
    let from = if title.starts_with(['(', '[']) {
        match title.find([')', ']']) {
            Some(close) if !title[close + 1..].trim().is_empty() => close + 1,
            _ => return String::new(),
        }
    } else {
        0
    };
    let rest = &title[from..];
    let cut = rest
        .find(['(', '['])
        .into_iter()
        .chain(rest.find(" - "))
        .min()
        .map_or(title.len(), |at| from + at);
    boogiebox_db::editions::folded(&title[..cut])
}

/// The artist a per-artist cap counts: the credited name, folded ("André Moret" = "Andre Moret"), else the id.
pub(crate) fn artist_key(c: &boogiebox_db::sound_profiles::SoundCandidate) -> String {
    artist_name_key(c.track.artist.as_deref(), c.artist_id.as_deref())
}

/// [`artist_key`] from the credited name and the artist's id.
pub(crate) fn artist_name_key(name: Option<&str>, id: Option<&str>) -> String {
    name.map(boogiebox_db::editions::folded)
        .filter(|a| !a.is_empty())
        .or_else(|| id.map(str::to_owned))
        .unwrap_or_default()
}

/// Two entries are one song when the artist and title match, or when the title matches and the lengths are within
/// this many seconds (the same recording credited two ways).
const SAME_SONG_SECONDS: f64 = 2.0;

/// The songs a pick has taken (or the seed stands for).
#[derive(Debug, Clone, Default)]
pub struct SongSet {
    by_artist: HashSet<(String, String)>,
    lengths: HashMap<String, Vec<f64>>,
}

impl SongSet {
    /// Adds the candidate's song; `false` when the set already holds it.
    pub fn insert(&mut self, c: &boogiebox_db::sound_profiles::SoundCandidate) -> bool {
        self.insert_song(c.track.title.as_deref(), artist_key(c), c.track.duration)
    }

    /// [`SongSet::insert`] from a song's title, artist key and length in seconds.
    pub(crate) fn insert_song(
        &mut self,
        title: Option<&str>,
        artist: String,
        duration: Option<f64>,
    ) -> bool {
        let Some(title) = title.map(title_key).filter(|t| !t.is_empty()) else {
            return true;
        };
        // "Bill Medley, Jennifer Warnes" and "Jennifer Warnes & Bill Medley" are one credit.
        let mut names: Vec<&str> = artist.split(' ').collect();
        names.sort_unstable();
        let artist = names.join(" ");
        let length = duration.unwrap_or(0.0);
        let same_length = length > 0.0
            && self.lengths.get(&title).is_some_and(|known| {
                known
                    .iter()
                    .any(|l| (l - length).abs() <= SAME_SONG_SECONDS)
            });
        if same_length || !self.by_artist.insert((artist, title.clone())) {
            return false;
        }
        if length > 0.0 {
            self.lengths.entry(title).or_default().push(length);
        }
        true
    }
}

/// What a pick leaves out because of the seed.
#[derive(Debug, Clone, Default)]
pub struct SeedExclusions {
    pub albums: HashSet<String>,
    pub songs: SongSet,
}

/// Picks from candidates in similarity order (see the section comment).
pub fn pick(
    candidates: Vec<(boogiebox_db::sound_profiles::SoundCandidate, f32)>,
    exclude: SeedExclusions,
    libraries: Option<&HashSet<String>>,
    options: PickOptions,
) -> Vec<(boogiebox_db::sound_profiles::SoundCandidate, f32)> {
    let SeedExclusions { albums, mut songs } = exclude;
    let mut per_artist: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    for (candidate, score) in candidates {
        if out.len() >= options.limit {
            break;
        }
        if candidate
            .track
            .album_id
            .as_ref()
            .is_some_and(|a| albums.contains(&a.to_string()))
        {
            continue;
        }
        if let Some(allowed) = libraries {
            if !candidate
                .library_id
                .as_ref()
                .is_some_and(|l| allowed.contains(l))
            {
                continue;
            }
        }
        let count = per_artist.entry(artist_key(&candidate)).or_default();
        if *count >= options.per_artist || !songs.insert(&candidate) {
            continue;
        }
        *count += 1;
        out.push((candidate, score));
    }
    out
}

/// Unit-length mean of the given tracks' vectors; `None` when none of them has a profile.
fn mean_vector(index: &SoundIndex, ids: &[String]) -> Option<Vec<f32>> {
    let mut sum = vec![0f32; PROFILE_DIMS];
    let mut any = false;
    for v in ids.iter().filter_map(|id| index.vector(id)) {
        any = true;
        sum.iter_mut().zip(v).for_each(|(s, x)| *s += x);
    }
    let norm = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
    (any && norm > 0.0).then(|| sum.into_iter().map(|x| x / norm).collect())
}

/// Tracks that sound like `seed`. `Ok(None)` when the seed has no profile (or, for a single track, doesn't exist).
pub async fn sounds_like(
    db: &DbPool,
    user_id: &str,
    seed: SoundSeed,
    libraries: Option<HashSet<String>>,
    options: PickOptions,
) -> Result<Option<SoundsLike>, String> {
    // The seed's profile owners and what to leave out because of it.
    let user = user_id.to_string();
    let seed_for_db = seed.clone();
    let (owners, seed_row, exclude) = blocking(db, move |conn| match seed_for_db {
        SoundSeed::Track(id) => {
            let Some(owner) = boogiebox_db::sound_profiles::profile_owner(conn, &id)? else {
                return Ok((Vec::new(), None, SeedExclusions::default()));
            };
            let mut ids = vec![id.clone()];
            if owner != id {
                ids.push(owner.clone());
            }
            let rows = boogiebox_db::sound_profiles::sound_candidates(conn, &user, &ids)?;
            let mut exclude = SeedExclusions::default();
            for row in &rows {
                if let Some(album) = &row.track.album_id {
                    exclude.albums.insert(album.to_string());
                }
                exclude.songs.insert(row);
            }
            let seed_row = rows
                .into_iter()
                .find(|r| r.track.id.to_string() == id)
                .map(|r| r.track);
            Ok((vec![owner], seed_row, exclude))
        }
        SoundSeed::Tracks(ids) => Ok((ids, None, SeedExclusions::default())),
    })
    .await?;
    if owners.is_empty() {
        return Ok(None);
    }
    let single = matches!(seed, SoundSeed::Track(_));
    let first_round = (options.limit * 10).max(400);
    let mut wanted = first_round;
    loop {
        let seed_owners: HashSet<String> = owners.iter().cloned().collect();
        let owners_for_index = owners.clone();
        let found = with_index(db, move |index| {
            let vector = if single {
                index.vector(&owners_for_index[0]).map(<[f32]>::to_vec)
            } else {
                mean_vector(index, &owners_for_index)
            }?;
            let nearest = index.nearest(&vector, wanted, |id| !seed_owners.contains(id));
            Some((nearest, index.len()))
        })
        .await?;
        let Some((nearest, indexed)) = found else {
            return Ok(None);
        };
        let ids: Vec<String> = nearest.iter().map(|(id, _)| id.clone()).collect();
        let scores: HashMap<String, f32> = nearest.into_iter().collect();
        let user = user_id.to_string();
        let candidates = blocking(db, move |conn| {
            boogiebox_db::sound_profiles::sound_candidates(conn, &user, &ids)
        })
        .await?;
        let scored = candidates
            .into_iter()
            .map(|c| {
                let score = scores.get(&c.track.id.to_string()).copied().unwrap_or(0.0);
                (c, score)
            })
            .collect();
        let picked = pick(scored, exclude.clone(), libraries.as_ref(), options);
        // A narrow library filter or a heavy artist can leave the first round short: look further once.
        if picked.len() >= options.limit || wanted >= indexed || wanted > first_round {
            return Ok(Some(SoundsLike {
                seed: seed_row,
                tracks: picked,
            }));
        }
        wanted = (first_round * 10).max(4000);
    }
}

/// Sound Radio order: similarity bands of `BAND` shuffled inside, never the same artist twice in a row when it
/// can be helped. `next` returns numbers in [0, 1).
pub fn radio_order<T>(
    picked: Vec<T>,
    artist_of: impl Fn(&T) -> String,
    next: &mut impl FnMut() -> f64,
) -> Vec<T> {
    const BAND: usize = 8;
    let mut pool: Vec<T> = Vec::with_capacity(picked.len());
    let mut items = picked.into_iter().peekable();
    while items.peek().is_some() {
        let mut band: Vec<T> = items.by_ref().take(BAND).collect();
        for i in (1..band.len()).rev() {
            let j = ((next() * (i + 1) as f64) as usize).min(i);
            band.swap(i, j);
        }
        pool.extend(band);
    }
    let mut out: Vec<T> = Vec::with_capacity(pool.len());
    while !pool.is_empty() {
        let last = out.last().map(&artist_of);
        let at = pool
            .iter()
            .take(BAND)
            .position(|t| Some(artist_of(t)) != last)
            .unwrap_or(0);
        out.push(pool.remove(at));
    }
    out
}

// ── Status ─────────────────────────────────────────────────────────────────────

/// What `GET /api/boogiemix/sound-profiles/status` returns.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneStatus {
    pub model_ready: bool,
    pub profiled: i64,
    pub total: i64,
    /// A batch is being profiled now.
    pub running: bool,
    /// Files given up on since the server started.
    pub failed: usize,
    /// Deep analysis's Pause background is on (or deep analysis is off).
    pub paused: bool,
    /// Why the lane is waiting, when it is.
    pub hold: Option<LaneHold>,
}

/// The lane's status (reads the database briefly and checks the model file).
pub async fn status(db: &DbPool) -> Result<LaneStatus, String> {
    let model_ready = tokio::task::spawn_blocking(|| installed_model_dir().is_some())
        .await
        .unwrap_or(false);
    blocking(db, move |conn| {
        let counts = boogiebox_db::sound_profiles::profile_counts(conn, MODEL_ID, MODEL_VERSION)?;
        let hold = current_hold(conn, model_ready);
        Ok(LaneStatus {
            model_ready,
            profiled: counts.profiled,
            total: counts.total,
            running: is_running(),
            failed: failed_count(),
            paused: matches!(hold, Some(LaneHold::Disabled | LaneHold::Paused)),
            hold: if is_running() { None } else { hold },
        })
    })
    .await
}

/// Serialises tests that use the lane's or the index's process-wide state.
#[cfg(test)]
pub(crate) static LANE_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A profile pointing along the first axis, tilted by `second` (half-precision bits) along the second: a larger
/// tilt is further from `test_profile(0)`.
#[cfg(test)]
pub(crate) fn test_profile(second: u16) -> Vec<u8> {
    let mut out = vec![0u8; PROFILE_BYTES];
    out[..2].copy_from_slice(&0x3C00u16.to_le_bytes());
    out[2..4].copy_from_slice(&second.to_le_bytes());
    out
}

/// A candidate row for tests: 200 s long, credited to `artist` (also its id).
#[cfg(test)]
pub(crate) fn test_candidate(
    id: &str,
    artist: &str,
    album: &str,
    title: &str,
    library: &str,
) -> boogiebox_db::sound_profiles::SoundCandidate {
    use boogiebox_db::music::EntityId;
    let track = boogiebox_db::music::TrackRow {
        id: EntityId::Str(id.to_owned()),
        file_name: None,
        file_size: None,
        format: None,
        duration: Some(200.0),
        bitrate: None,
        sample_rate: None,
        channels: None,
        bits_per_sample: None,
        title: Some(title.to_owned()),
        track_number: None,
        disc_number: None,
        year: None,
        genre: None,
        composer: None,
        comment: None,
        bpm: None,
        bpm_detected: None,
        bpm_source: None,
        bpm_confidence: None,
        scanned_at: None,
        last_played_at: None,
        play_count: None,
        album_id: Some(EntityId::Str(album.to_owned())),
        artist: Some(artist.to_owned()),
        album: None,
        library_name: None,
        rating: None,
        has_deep_analysis: false,
        file_path: None,
        artists: None,
        copies: None,
    };
    boogiebox_db::sound_profiles::SoundCandidate {
        track,
        artist_id: Some(artist.to_string()),
        library_id: Some(library.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zero_profile() -> String {
        STANDARD.encode([0u8; PROFILE_BYTES])
    }

    const READY: &str =
        r#"{"ready":true,"model":"panns-cnn14","modelVersion":1,"device":"cpu","threads":4}"#;

    #[test]
    fn parse_line_reads_every_kind_of_line() {
        assert_eq!(
            parse_line(READY),
            WorkerLine::Ready(WorkerReady {
                model: MODEL_ID.into(),
                model_version: MODEL_VERSION,
                device: "cpu".into(),
                threads: 4,
            })
        );
        assert_eq!(
            parse_line(&format!(r#"{{"id":"t1","profile":"{}"}}"#, zero_profile())),
            WorkerLine::Result {
                id: Some("t1".into()),
                outcome: ProfileOutcome::Profile(vec![0; PROFILE_BYTES]),
            }
        );
        assert_eq!(
            parse_line(r#"{"id":"t2","error":"too_short"}"#),
            WorkerLine::Result {
                id: Some("t2".into()),
                outcome: ProfileOutcome::Failed("too_short".into()),
            }
        );
        assert_eq!(
            parse_line(r#"{"id":null,"error":"bad_request"}"#),
            WorkerLine::Result {
                id: None,
                outcome: ProfileOutcome::Failed("bad_request".into()),
            }
        );
        assert_eq!(
            parse_line(r#"{"fatal":"model_missing","detail":"x.pth"}"#),
            WorkerLine::Fatal {
                key: "model_missing".into(),
                detail: "x.pth".into(),
            }
        );
        // A profile of the wrong length or bad base64 is a failure, not a profile.
        for bad in [STANDARD.encode([0u8; 10]), "%%%".to_string()] {
            assert_eq!(
                parse_line(&format!(r#"{{"id":"t3","profile":"{bad}"}}"#)),
                WorkerLine::Result {
                    id: Some("t3".into()),
                    outcome: ProfileOutcome::Failed("bad_profile".into()),
                }
            );
        }
        for other in [
            "",
            "Traceback (most recent call last):",
            "{not json",
            r#"{"id":"t4"}"#,
            r#"{"ready":true}"#,
        ] {
            assert_eq!(parse_line(other), WorkerLine::Other, "{other}");
        }
    }

    #[test]
    fn download_dir_uses_torch_home_only_off_windows() {
        let cache = crate::deep_analysis::model_cache_path().join("panns");
        assert_eq!(download_dir_for(None), cache);
        assert_eq!(download_dir_for(Some(PathBuf::new())), cache);
        let home = PathBuf::from("th");
        if cfg!(windows) {
            assert_eq!(download_dir_for(Some(home)), cache);
        } else {
            assert_eq!(download_dir_for(Some(home)), Path::new("th").join("panns"));
        }
    }

    #[test]
    fn model_dirs_start_with_the_download_dir_and_have_no_repeats() {
        let dirs = model_dirs();
        assert_eq!(dirs.first(), Some(&download_dir()));
        for (i, d) in dirs.iter().enumerate() {
            assert!(!dirs[i + 1..].contains(d), "{d:?} twice");
        }
        assert!(dirs
            .iter()
            .any(|d| d.ends_with(Path::new("model-cache").join("torch").join("panns"))));
    }

    #[test]
    fn model_ready_needs_the_whole_file() {
        let dir = std::env::temp_dir().join(format!("bb-sound-model-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!model_ready_in(&dir));
        std::fs::write(dir.join(MODEL_FILE), b"partial").unwrap();
        assert!(!model_ready_in(&dir));
        let file = std::fs::File::create(dir.join(MODEL_FILE)).unwrap();
        file.set_len(MODEL_BYTES).unwrap();
        drop(file);
        assert!(model_ready_in(&dir));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_python_files_are_found_in_the_source_tree() {
        assert!(worker_script().is_some_and(|p| p.ends_with("sound_profile_worker.py")));
        assert!(model_script().is_some_and(|p| p.ends_with("sound_model.py")));
    }

    #[test]
    fn worker_command_carries_the_paths_threads_and_quiet_blas() {
        let cfg = WorkerConfig {
            python: PathBuf::from("py"),
            python_args: vec!["-3".into()],
            script: PathBuf::from("w.py"),
            model_dir: PathBuf::from("m"),
            ffmpeg: PathBuf::from("ff"),
            threads: 0,
            device: "cpu",
        };
        let cmd = cfg.command();
        let std_cmd = cmd.as_std();
        let args: Vec<String> = std_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "-3",
                "-u",
                "w.py",
                "--model-dir",
                "m",
                "--ffmpeg",
                "ff",
                "--threads",
                "1",
                "--device",
                "cpu"
            ]
        );
        let envs: Vec<(String, String)> = std_cmd
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        for var in [
            "OMP_NUM_THREADS",
            "OPENBLAS_NUM_THREADS",
            "MKL_NUM_THREADS",
            "BLAS_NUM_THREADS",
        ] {
            assert!(envs.contains(&(var.to_string(), "1".to_string())), "{var}");
        }
    }

    /// A stand-in worker: prints `lines` (and ignores stdin), optionally then sleeps.
    #[cfg(windows)]
    fn fake(lines: &[String], then_sleep: bool) -> Command {
        use std::os::windows::process::CommandExt;
        let mut script = lines
            .iter()
            .map(|l| format!("echo {l}"))
            .collect::<Vec<_>>()
            .join("&& ");
        if then_sleep {
            script.push_str("&& ping -n 30 127.0.0.1 >nul 2>nul");
        }
        let mut cmd = Command::new("cmd");
        // cmd.exe parses its own command line: pass the script as is so the JSON quotes survive `echo`.
        cmd.arg("/C").as_std_mut().raw_arg(&script);
        cmd
    }

    #[cfg(not(windows))]
    fn fake(lines: &[String], then_sleep: bool) -> Command {
        let mut script = lines
            .iter()
            .map(|l| format!("printf '%s\\n' '{l}'"))
            .collect::<Vec<_>>()
            .join("; ");
        if then_sleep {
            script.push_str("; sleep 30");
        }
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(script);
        cmd
    }

    fn requests(ids: &[&str]) -> Vec<ProfileRequest> {
        ids.iter()
            .map(|id| ProfileRequest {
                id: (*id).to_string(),
                path: PathBuf::from(format!("{id}.flac")),
                duration: 100.0,
            })
            .collect()
    }

    async fn collect(
        cmd: Command,
        items: &[ProfileRequest],
        cancel: &CancellationToken,
        idle: Duration,
    ) -> (
        Result<WorkerReady, WorkerError>,
        Vec<(String, ProfileOutcome)>,
    ) {
        let mut got = Vec::new();
        let result = run_batch(cmd, items, cancel, idle, |item, outcome| {
            got.push((item.id.clone(), outcome))
        })
        .await;
        (result, got)
    }

    #[tokio::test]
    async fn a_batch_hands_over_each_result_in_order() {
        let lines = vec![
            "not json from a library warning".to_string(),
            READY.to_string(),
            format!(r#"{{"id":"a","profile":"{}"}}"#, zero_profile()),
            r#"{"id":"b","error":"decode_failed"}"#.to_string(),
            r#"{"id":"zzz","error":"too_short"}"#.to_string(),
        ];
        let items = requests(&["a", "b", "c"]);
        let (result, got) = collect(
            fake(&lines, false),
            &items,
            &CancellationToken::new(),
            WORKER_IDLE_TIMEOUT,
        )
        .await;
        assert_eq!(result.unwrap().model, MODEL_ID);
        assert_eq!(
            got,
            vec![
                (
                    "a".to_string(),
                    ProfileOutcome::Profile(vec![0; PROFILE_BYTES])
                ),
                (
                    "b".to_string(),
                    ProfileOutcome::Failed("decode_failed".into())
                ),
                // The worker answered for another id: the track counts as a bad request.
                (
                    "c".to_string(),
                    ProfileOutcome::Failed("bad_request".into())
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_fatal_line_stops_the_batch() {
        let lines = vec![r#"{"fatal":"model_missing","detail":"none"}"#.to_string()];
        let (result, got) = collect(
            fake(&lines, false),
            &requests(&["a"]),
            &CancellationToken::new(),
            WORKER_IDLE_TIMEOUT,
        )
        .await;
        assert_eq!(
            result,
            Err(WorkerError::Fatal {
                key: "model_missing".into(),
                detail: "none".into()
            })
        );
        assert!(got.is_empty());
    }

    #[tokio::test]
    async fn an_early_exit_reports_how_far_it_got() {
        let lines = vec![
            READY.to_string(),
            format!(r#"{{"id":"a","profile":"{}"}}"#, zero_profile()),
        ];
        let (result, got) = collect(
            fake(&lines, false),
            &requests(&["a", "b"]),
            &CancellationToken::new(),
            WORKER_IDLE_TIMEOUT,
        )
        .await;
        assert!(matches!(
            result,
            Err(WorkerError::Exited { received: 1, .. })
        ));
        assert_eq!(got.len(), 1);
    }

    #[tokio::test]
    async fn silence_times_out_and_cancel_stops_the_worker() {
        let lines = vec![READY.to_string()];
        let (result, _) = collect(
            fake(&lines, true),
            &requests(&["a"]),
            &CancellationToken::new(),
            Duration::from_millis(500),
        )
        .await;
        assert_eq!(result, Err(WorkerError::Timeout { received: 0 }));

        let cancel = CancellationToken::new();
        let stopper = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stopper.cancel();
        });
        let started = std::time::Instant::now();
        let (result, _) = collect(
            fake(&lines, true),
            &requests(&["a"]),
            &cancel,
            WORKER_IDLE_TIMEOUT,
        )
        .await;
        assert_eq!(result, Err(WorkerError::Cancelled { received: 0 }));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[tokio::test]
    async fn a_missing_program_fails_to_spawn() {
        let (result, _) = collect(
            Command::new("boogiebox-no-such-program-xyz"),
            &requests(&["a"]),
            &CancellationToken::new(),
            WORKER_IDLE_TIMEOUT,
        )
        .await;
        assert!(matches!(result, Err(WorkerError::Spawn(_))));
    }

    // ── Lane and index ──

    /// 256 float16 numbers from half-precision bit patterns, the rest zero.
    fn half_profile(bits: &[u16]) -> Vec<u8> {
        let mut out = Vec::with_capacity(PROFILE_BYTES);
        for i in 0..PROFILE_DIMS {
            out.extend_from_slice(&bits.get(i).copied().unwrap_or(0).to_le_bytes());
        }
        out
    }

    const ONE: u16 = 0x3C00;
    const MINUS_ONE: u16 = 0xBC00;

    #[test]
    fn thread_count_defaults_to_four_within_the_machine() {
        assert_eq!(thread_count(None, 32), 4);
        assert_eq!(thread_count(Some(" 6 "), 32), 6);
        assert_eq!(thread_count(Some("64"), 32), 14);
        assert_eq!(thread_count(Some("0"), 32), 1);
        assert_eq!(thread_count(Some("x"), 20), 4);
        assert_eq!(thread_count(None, 8), 2);
        assert_eq!(thread_count(None, 2), 1);
    }

    #[test]
    fn half_precision_numbers_convert() {
        assert_eq!(f16_to_f32(0), 0.0);
        assert_eq!(f16_to_f32(ONE), 1.0);
        assert_eq!(f16_to_f32(0xC000), -2.0);
        assert_eq!(f16_to_f32(0x7BFF), 65504.0);
        assert_eq!(f16_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(f16_to_f32(0x3555), 0.333_251_95);
        assert_eq!(f16_to_f32(0x7C00), f32::INFINITY);
        assert!(f16_to_f32(0x7E00).is_nan());
    }

    #[test]
    fn the_index_ranks_by_cosine_and_skips_silent_profiles() {
        assert!(unit_vector(&half_profile(&[])).is_none(), "silent");
        assert!(unit_vector(&[0; 10]).is_none(), "malformed");
        let mut index = SoundIndex::default();
        index.upsert("a", &half_profile(&[ONE]));
        index.upsert("b", &half_profile(&[ONE, ONE]));
        index.upsert("c", &half_profile(&[0, ONE]));
        index.upsert("d", &half_profile(&[MINUS_ONE]));
        index.upsert("silent", &half_profile(&[]));
        assert_eq!(index.len(), 4);
        let seed = index.vector("a").unwrap().to_vec();
        let found = index.nearest(&seed, 10, |id| id != "a");
        let ids: Vec<&str> = found.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["b", "c", "d"]);
        assert!((found[0].1 - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
        assert!((found[2].1 + 1.0).abs() < 1e-6);
        assert_eq!(index.nearest(&seed, 1, |_| true).len(), 1);
        assert!(index.nearest(&[1.0], 5, |_| true).is_empty());
        // Replacing a profile moves the track.
        index.upsert("d", &half_profile(&[ONE]));
        assert_eq!(index.len(), 4);
        assert_eq!(index.nearest(&seed, 1, |id| id != "a")[0].0, "d");
    }

    fn lane_db(dir: &Path, tracks: &[(&str, bool)]) -> DbPool {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at TEXT);
             CREATE TABLE tracks (id TEXT PRIMARY KEY, file_path TEXT NOT NULL, duration REAL NOT NULL DEFAULT 0,
               added_at TEXT, copy_of TEXT);",
        )
        .unwrap();
        boogiebox_db::sound_profiles::ensure_sound_profiles_schema(&conn).unwrap();
        for (i, (id, exists)) in tracks.iter().enumerate() {
            let path = dir.join(format!("{id}.flac"));
            if *exists {
                std::fs::write(&path, b"x").unwrap();
            }
            conn.execute(
                "INSERT INTO tracks VALUES (?1, ?2, 180, ?3, NULL)",
                rusqlite::params![id, path.to_string_lossy(), format!("2026-01-{:02}", i + 1)],
            )
            .unwrap();
        }
        std::sync::Arc::new(std::sync::Mutex::new(conn))
    }

    fn lane_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bb-sound-lane-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Hands out one stand-in worker per batch from `runs`; `None` once they are used up (like a missing Python).
    struct FakeSource {
        runs: Vec<Vec<String>>,
        calls: usize,
    }

    impl WorkerSource for FakeSource {
        async fn command(&mut self, _settings: &LaneSettings) -> Option<Command> {
            self.calls += 1;
            (!self.runs.is_empty()).then(|| fake(&self.runs.remove(0), false))
        }
    }

    fn one_profile_line(id: &str) -> String {
        format!(
            r#"{{"id":"{id}","profile":"{}"}}"#,
            STANDARD.encode(half_profile(&[ONE]))
        )
    }

    fn stored(db: &DbPool) -> Vec<String> {
        let conn = db.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT track_id FROM track_sound_profiles ORDER BY track_id")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[tokio::test]
    async fn the_lane_stores_profiles_counts_failures_and_lets_go_of_the_cpu() {
        let _guard = LANE_TEST_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        FAILURES.clear();
        *lock(&INDEX) = None;
        let dir = lane_dir("store");
        let db = lane_db(
            &dir,
            &[("t1", true), ("t2", true), ("t3", true), ("t4", false)],
        );
        let mut source = FakeSource {
            runs: vec![
                vec![
                    READY.to_string(),
                    one_profile_line("t3"),
                    r#"{"id":"t2","error":"decode_failed"}"#.to_string(),
                    one_profile_line("t1"),
                ],
                vec![
                    READY.to_string(),
                    r#"{"id":"t2","error":"decode_failed"}"#.to_string(),
                ],
            ],
            calls: 0,
        };
        run_lane(&db, &CancellationToken::new(), &mut source).await;
        assert_eq!(stored(&db), ["t1", "t3"]);
        // Newest first: t4's file is missing (left alone, not a failure); t2 failed twice; the third batch found
        // no Python and stopped the pass.
        assert_eq!(source.calls, 3);
        assert!(FAILURES.skipped().contains("t4"));
        assert_eq!(failed_count(), 0);
        assert!(!wants_cpu());
        assert!(!is_running());
        let counts = boogiebox_db::sound_profiles::profile_counts(
            &db.lock().unwrap(),
            MODEL_ID,
            MODEL_VERSION,
        )
        .unwrap();
        assert_eq!((counts.profiled, counts.total), (2, 4));

        // The index loads what the lane stored.
        let near = with_index(&db, |index| {
            let seed = index.vector("t1").unwrap().to_vec();
            index.nearest(&seed, 5, |id| id != "t1")
        })
        .await
        .unwrap();
        assert_eq!(near.len(), 1);
        assert_eq!(near[0].0, "t3");
        *lock(&INDEX) = None;
        FAILURES.clear();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_lane_follows_pause_and_waits_for_deep_analysis_jobs() {
        let _guard = LANE_TEST_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        FAILURES.clear();
        set_cpu_claim(false);
        let dir = lane_dir("hold");
        let db = lane_db(&dir, &[("t1", true)]);
        let mut source = FakeSource {
            runs: Vec::new(),
            calls: 0,
        };
        let pause = |value: &str| {
            boogiebox_db::upsert_setting(
                &db.lock().unwrap(),
                "boogiemixDeepAnalysisPauseBackground",
                value,
            )
            .unwrap()
        };
        pause("true");
        run_lane(&db, &CancellationToken::new(), &mut source).await;
        assert_eq!(source.calls, 0);
        assert!(!wants_cpu());
        assert_eq!(
            current_hold(&db.lock().unwrap(), true),
            Some(LaneHold::Paused)
        );

        // A running deep-analysis job: the lane waits but claims the CPU, so background jobs stop starting.
        pause("false");
        db.lock()
            .unwrap()
            .execute_batch(
                "CREATE TABLE deep_analysis_jobs (id TEXT PRIMARY KEY, status TEXT, priority INTEGER);
                 INSERT INTO deep_analysis_jobs VALUES ('d1', 'running', 10);",
            )
            .unwrap();
        run_lane(&db, &CancellationToken::new(), &mut source).await;
        assert_eq!(source.calls, 0);
        assert!(wants_cpu());
        assert_eq!(
            current_hold(&db.lock().unwrap(), true),
            Some(LaneHold::DeepAnalysis)
        );
        assert_eq!(
            current_hold(&db.lock().unwrap(), false),
            Some(LaneHold::NoModel)
        );

        // Once it ends, the lane works (here: no Python, so it stops) and lets go of the CPU.
        db.lock()
            .unwrap()
            .execute("UPDATE deep_analysis_jobs SET status = 'done'", [])
            .unwrap();
        assert_eq!(current_hold(&db.lock().unwrap(), true), None);
        run_lane(&db, &CancellationToken::new(), &mut source).await;
        assert_eq!(source.calls, 1);
        assert!(!wants_cpu());

        // A mix render holds the lane before it looks at the database.
        let priority = crate::mix_priority_gate::PriorityAnalysisGuard::acquire();
        run_lane(&db, &CancellationToken::new(), &mut source).await;
        assert_eq!(source.calls, 1);
        drop(priority);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_mix_profiles_its_own_tracks_while_it_holds_the_background_lane() {
        let _guard = LANE_TEST_LOCK.lock().await;
        let _gate = crate::mix_priority_gate::GATE_TEST_LOCK.lock().await;
        FAILURES.clear();
        *lock(&INDEX) = None;
        let dir = lane_dir("mix");
        let db = lane_db(&dir, &[("t1", true), ("t2", true), ("t3", true)]);
        boogiebox_db::sound_profiles::record_profiles(
            &db.lock().unwrap(),
            MODEL_ID,
            MODEL_VERSION,
            &[("t2".to_string(), half_profile(&[ONE]))],
        )
        .unwrap();
        let ids: Vec<String> = ["t3", "t2", "t1"].iter().map(|s| s.to_string()).collect();
        let _mix = crate::mix_priority_gate::PriorityAnalysisGuard::acquire();
        // Pause background doesn't stop a mix's own pass; only the requested tracks without a profile are sent,
        // in the mix's order.
        boogiebox_db::upsert_setting(
            &db.lock().unwrap(),
            "boogiemixDeepAnalysisPauseBackground",
            "true",
        )
        .unwrap();
        let mut source = FakeSource {
            runs: vec![vec![
                READY.to_string(),
                one_profile_line("t3"),
                one_profile_line("t1"),
            ]],
            calls: 0,
        };
        let cancel = CancellationToken::new();
        let count = mix_pass(&db, &ids, &cancel, &mut source, Duration::from_secs(30)).await;
        assert_eq!(count, 2);
        assert_eq!(stored(&db), ["t1", "t2", "t3"]);
        assert!(!LANE_ACTIVE.load(Ordering::SeqCst), "the lane is let go");

        // Nothing left to do: no worker is started.
        assert_eq!(
            mix_pass(&db, &ids, &cancel, &mut source, Duration::from_secs(30)).await,
            0
        );
        assert_eq!(source.calls, 1);

        // Deep analysis switched off: the mix doesn't profile either.
        db.lock()
            .unwrap()
            .execute("DELETE FROM track_sound_profiles", [])
            .unwrap();
        boogiebox_db::upsert_setting(&db.lock().unwrap(), "boogiemixDeepAnalysisEnabled", "false")
            .unwrap();
        assert_eq!(
            mix_pass(&db, &ids, &cancel, &mut source, Duration::from_secs(30)).await,
            0
        );
        assert_eq!(source.calls, 1);
        *lock(&INDEX) = None;
        FAILURES.clear();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_mix_pass_waits_for_the_background_lane_to_let_go() {
        let _guard = LANE_TEST_LOCK.lock().await;
        LANE_ACTIVE.store(true, Ordering::SeqCst);
        assert!(take_lane(Duration::from_millis(300)).await.is_none());
        let release = tokio::spawn(async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            LANE_ACTIVE.store(false, Ordering::SeqCst);
        });
        let turn = take_lane(Duration::from_secs(5)).await;
        assert!(turn.is_some() && LANE_ACTIVE.load(Ordering::SeqCst));
        drop(turn);
        assert!(!LANE_ACTIVE.load(Ordering::SeqCst));
        release.await.unwrap();
    }

    #[test]
    fn a_mix_pass_budget_grows_with_the_mix_up_to_three_minutes() {
        assert_eq!(mix_pass_budget(10), Duration::from_secs(40));
        assert_eq!(mix_pass_budget(500), Duration::from_secs(180));
    }

    #[tokio::test]
    async fn status_reports_counts_and_the_hold() {
        let _guard = LANE_TEST_LOCK.lock().await;
        let dir = lane_dir("status");
        let db = lane_db(&dir, &[("t1", true), ("t2", true)]);
        boogiebox_db::sound_profiles::record_profiles(
            &db.lock().unwrap(),
            MODEL_ID,
            MODEL_VERSION,
            &[("t1".into(), half_profile(&[ONE]))],
        )
        .unwrap();
        boogiebox_db::upsert_setting(&db.lock().unwrap(), "boogiemixDeepAnalysisEnabled", "false")
            .unwrap();
        let status = status(&db).await.unwrap();
        assert_eq!((status.profiled, status.total), (1, 2));
        assert!(status.paused);
        assert_eq!(status.hold, Some(LaneHold::Disabled));
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["hold"], "disabled");
        assert!(json.get("modelReady").is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    // ── Sounds like ──

    #[test]
    fn title_keys_drop_version_suffixes() {
        assert_eq!(title_key("Phose (Original Mix)"), "phose");
        assert_eq!(title_key("Phose [Remastered 2011]"), "phose");
        assert_eq!(title_key("Phose - Radio Edit"), "phose");
        assert_eq!(title_key("  Night   Drive  "), "night drive");
        assert_eq!(title_key("Hip-Hop Is Dead"), "hip hop is dead");
        assert_eq!(title_key("Café del Mar"), "cafe del mar");
        assert_eq!(title_key("(Intro)"), "");
        assert_eq!(title_key("(Unclosed"), "");
        let song = "i ve had the time of my life";
        assert_eq!(title_key("(I've Had) The Time Of My Life"), song);
        assert_eq!(
            title_key("(I've Had) The Time Of My Life (12' Version)"),
            song
        );
    }

    #[test]
    fn one_song_under_a_reordered_credit() {
        let mut songs = SongSet::default();
        let mut add = |title, artist: &str, length| {
            songs.insert_song(
                Some(title),
                artist_name_key(Some(artist), None),
                Some(length),
            )
        };
        assert!(add("The Time", "Bill Medley, Jennifer Warnes", 290.0));
        assert!(!add("The Time", "Jennifer Warnes & Bill Medley", 283.9));
        assert!(add("The Time", "Jennifer Warnes", 250.0));
    }

    fn candidate(
        id: &str,
        artist: &str,
        album: &str,
        title: &str,
        library: &str,
    ) -> (boogiebox_db::sound_profiles::SoundCandidate, f32) {
        (test_candidate(id, artist, album, title, library), 0.9)
    }

    fn picked_ids(picked: &[(boogiebox_db::sound_profiles::SoundCandidate, f32)]) -> Vec<String> {
        picked.iter().map(|(c, _)| c.track.id.to_string()).collect()
    }

    #[test]
    fn pick_leaves_out_the_seed_album_repeated_songs_and_extra_artist_tracks() {
        let mut exclude = SeedExclusions {
            albums: HashSet::from(["seed-album".to_string()]),
            songs: SongSet::default(),
        };
        exclude
            .songs
            .insert(&candidate("seed", "a", "seed-album", "Seed Song (Original Mix)", "lib").0);
        let candidates = vec![
            candidate("same-album", "z", "seed-album", "Other", "lib"),
            candidate(
                "seed-elsewhere",
                "a",
                "comp",
                "Seed Song (Extended Mix)",
                "lib",
            ),
            candidate("b1", "b", "b-album", "One", "lib"),
            candidate("b1-again", "b", "comp2", "One (Radio Edit)", "lib"),
            candidate("b2", "b", "b-album", "Two", "lib"),
            candidate("b3", "b", "b-album", "Three", "lib"),
            candidate("c1", "c", "c-album", "Uno", "lib2"),
            candidate("d1", "d", "d-album", "Eins", "lib"),
        ];
        let options = PickOptions {
            limit: 10,
            per_artist: 2,
        };
        let all = pick(candidates.clone(), exclude.clone(), None, options);
        assert_eq!(picked_ids(&all), ["b1", "b2", "c1", "d1"]);
        let libraries = HashSet::from(["lib".to_string()]);
        let in_lib = pick(
            candidates.clone(),
            exclude.clone(),
            Some(&libraries),
            options,
        );
        assert_eq!(picked_ids(&in_lib), ["b1", "b2", "d1"]);
        let short = pick(
            candidates,
            exclude,
            None,
            PickOptions {
                limit: 1,
                per_artist: 2,
            },
        );
        assert_eq!(picked_ids(&short), ["b1"]);
    }

    #[test]
    fn one_song_credited_two_ways_and_accented_artist_names_count_once() {
        let with_length = |id: &str, artist: &str, title: &str, length: f64| {
            let (mut c, score) = candidate(id, artist, &format!("{id}-album"), title, "lib");
            c.track.duration = Some(length);
            c.artist_id = Some(id.to_string());
            (c, score)
        };
        let candidates = vec![
            with_length("p1", "Ilias & Bondar", "Phangan (Day Mix)", 300.0),
            with_length("p2", "Ilias & Plecta", "Phangan (Day Mix)", 301.5),
            with_length("p3", "Other Act", "Phangan", 340.0),
            with_length("m1", "André Moret", "Beyond Us", 400.0),
            with_length("m2", "Andre Moret", "Odyssey", 410.0),
        ];
        let picked = pick(
            candidates,
            SeedExclusions::default(),
            None,
            PickOptions {
                limit: 10,
                per_artist: 1,
            },
        );
        assert_eq!(picked_ids(&picked), ["p1", "p3", "m1"]);
    }

    #[test]
    fn radio_order_shuffles_inside_bands_and_spreads_artists() {
        let picked: Vec<(usize, &str)> = (0..20)
            .map(|i| (i, if i % 4 == 0 { "x" } else { "y" }))
            .collect();
        let mut state = 7u64;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let ordered = radio_order(picked, |(_, a)| a.to_string(), &mut next);
        assert_eq!(ordered.len(), 20);
        let mut seen: Vec<usize> = ordered.iter().map(|(i, _)| *i).collect();
        // The best matches stay near the front: nothing from the last band moves into the first eight.
        assert!(seen[..8].iter().all(|i| *i < 16));
        seen.sort_unstable();
        assert_eq!(seen, (0..20).collect::<Vec<_>>());
        // Only five "x" among twenty: they never play back to back.
        assert!(ordered
            .windows(2)
            .all(|w| !(w[0].1 == "x" && w[1].1 == "x")));
    }

    /// The real worker, started the way the server starts it (phase 0 §0: test this first on Windows).
    /// Needs the BoogieMix Python with PyTorch, the downloaded model and audio files:
    /// `BOOGIEBOX_SOUND_LIVE_FILES="a.flac;b.mp3" cargo test -p boogiebox-server live_worker -- --ignored`
    /// (`BOOGIEBOX_SOUND_LIVE_MODEL_DIR` points at the model folder when it isn't installed).
    #[tokio::test]
    #[ignore = "needs PyTorch, the sound model and audio files"]
    async fn live_worker_profiles_real_files() {
        let files =
            std::env::var("BOOGIEBOX_SOUND_LIVE_FILES").expect("BOOGIEBOX_SOUND_LIVE_FILES");
        let model_dir = std::env::var_os("BOOGIEBOX_SOUND_LIVE_MODEL_DIR")
            .map(PathBuf::from)
            .or_else(installed_model_dir)
            .expect("sound model");
        let (python, python_args) = crate::deep_analysis::python_command()
            .await
            .expect("BoogieMix Python");
        let cfg = WorkerConfig {
            python,
            python_args,
            script: worker_script().expect("worker script"),
            model_dir,
            ffmpeg: crate::ffmpeg::resolve_ffmpeg(),
            threads: 4,
            device: "cpu",
        };
        let mut items: Vec<ProfileRequest> = files
            .split(';')
            .filter(|f| !f.trim().is_empty())
            .enumerate()
            .map(|(i, f)| ProfileRequest {
                id: format!("t{i}"),
                path: PathBuf::from(f.trim()),
                duration: 0.0,
            })
            .collect();
        items.push(ProfileRequest {
            id: "missing".into(),
            path: PathBuf::from("no-such-file.flac"),
            duration: 100.0,
        });
        let started = std::time::Instant::now();
        let (result, got) = collect(
            cfg.command(),
            &items,
            &CancellationToken::new(),
            WORKER_IDLE_TIMEOUT,
        )
        .await;
        let ready = result.expect("batch");
        eprintln!(
            "worker {ready:?}: {} tracks in {:.1} s",
            items.len(),
            started.elapsed().as_secs_f64()
        );
        assert_eq!(ready.model, MODEL_ID);
        assert_eq!(ready.model_version, MODEL_VERSION);
        assert_eq!(got.len(), items.len());
        for (id, outcome) in &got[..got.len() - 1] {
            assert!(
                matches!(outcome, ProfileOutcome::Profile(p) if p.len() == PROFILE_BYTES),
                "{id}: {outcome:?}"
            );
        }
        assert_eq!(
            got.last().unwrap().1,
            ProfileOutcome::Failed("decode_failed".into())
        );
    }

    // ── BoogieMix ──

    fn plane(degrees: f32) -> Vec<f32> {
        let r = degrees.to_radians();
        vec![r.cos(), r.sin()]
    }

    #[test]
    fn the_scale_ranks_a_cosine_among_the_librarys_pairs() {
        assert!(SimilarityScale::from_vectors(&[plane(0.0)]).is_none());
        let scale =
            SimilarityScale::from_vectors(&[plane(0.0), plane(60.0), plane(90.0), plane(180.0)])
                .unwrap();
        assert_eq!(scale.percentile(-1.0), 0.0);
        assert_eq!(scale.percentile(0.9), 1.0);
        assert_eq!(scale.percentile(f32::NAN), 0.0);
        let low = scale.percentile(-0.7);
        let mid = scale.percentile(0.25);
        let high = scale.percentile(0.7);
        assert!(
            0.0 < low && low < mid && mid < high && high < 1.0,
            "{low} {mid} {high}"
        );
    }

    #[test]
    fn affinity_is_symmetric_and_empty_without_profiles() {
        let scale =
            SimilarityScale::from_vectors(&[plane(0.0), plane(60.0), plane(90.0), plane(180.0)])
                .unwrap();
        let affinity = SoundAffinity::new(
            &[
                Some(plane(0.0)),
                None,
                Some(plane(10.0)),
                Some(plane(170.0)),
            ],
            &scale,
        );
        assert_eq!(affinity.between(0, 2), affinity.between(2, 0));
        assert!(affinity.between(0, 2).unwrap() > affinity.between(0, 3).unwrap());
        assert_eq!(affinity.between(0, 1), None);
        assert_eq!(affinity.between(0, 0), None);
        assert_eq!(affinity.between(0, 9), None);
        assert_eq!(affinity.profiled(), 3);
        let empty = SoundAffinity::default();
        assert_eq!((empty.between(0, 1), empty.profiled()), (None, 0));
    }

    #[tokio::test]
    async fn mix_affinity_uses_preferred_copies_and_the_library_scale() {
        let _guard = LANE_TEST_LOCK.lock().await;
        reset_index();
        let dir = lane_dir("affinity");
        let db = lane_db(
            &dir,
            &[
                ("a", true),
                ("b", true),
                ("c", true),
                ("d", true),
                ("e", true),
            ],
        );
        {
            let conn = db.lock().unwrap();
            conn.execute("UPDATE tracks SET copy_of = 'a' WHERE id = 'd'", [])
                .unwrap();
            let half = 0x3800;
            boogiebox_db::sound_profiles::record_profiles(
                &conn,
                MODEL_ID,
                MODEL_VERSION,
                &[
                    ("a".into(), half_profile(&[ONE])),
                    ("b".into(), half_profile(&[ONE, half])),
                    ("c".into(), half_profile(&[MINUS_ONE])),
                    ("e".into(), half_profile(&[0, ONE])),
                ],
            )
            .unwrap();
        }
        let ids: Vec<String> = ["d", "b", "c", "unknown"].map(String::from).to_vec();
        let affinity = mix_affinity(&db, &ids).await;
        // "d" is a copy of "a": a and b are the most alike pair in this library, a and c the least.
        assert_eq!(affinity.between(0, 1), Some(1.0));
        assert_eq!(affinity.between(0, 2), Some(0.0));
        assert_eq!(affinity.between(0, 3), None);
        assert_eq!(affinity.profiled(), 3);
        // Nothing profiled: empty, so the planner orders as before.
        let none = mix_affinity(&db, &["unknown".to_string()]).await;
        assert_eq!(none.profiled(), 0);
        reset_index();
        let _ = std::fs::remove_dir_all(dir);
    }
}
