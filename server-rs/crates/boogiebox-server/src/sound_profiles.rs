//! Deep Analysis 2.0 sound profiles (`wip/deep-analysis-2-plan.md`, ADR-0015): where the PANNs sound model lives
//! and the client for `sound_profile_worker.py`, which turns tracks into 256-number profiles (512 bytes of
//! little-endian float16). Phase 1 ships the model download and the worker; the lane, table and index that use
//! them are phase 2.
//!
//! Every path and argument is chosen by the server; nothing from a request reaches the command line.

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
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

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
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
    hide_window(&mut cmd);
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

    // A worker that answered everything exits on its own once stdin is closed; one that doesn't is stopped.
    if outcome.is_err()
        || tokio::time::timeout(EXIT_GRACE, child.wait())
            .await
            .is_err()
    {
        let _ = child.kill().await;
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
}
