//! Keeps Demucs loaded between deep analyses (`Services/boogiemix/python/demucs_host.py`).
//!
//! The deep-analysis worker is one Python process per track. With a GPU it used to start Demucs as a fresh process
//! for every separation, paying ~5 s each time to load Python, PyTorch, CUDA and the model. Now the worker writes
//! each separation request on its stdout; [`relay`] hands it to a resident Demucs host and writes the host's reply
//! back on the worker's stdin. PyTorch stays out of the worker's own process (madmom and librosa run there).
//!
//! One host per deep analysis running at once: checked out for a request and back in the idle pool afterwards. An
//! idle host stops after [`IDLE_TIMEOUT`]; a host is replaced after [`MAX_REQUESTS`], a crash or a bad reply, and one
//! whose request was cancelled or timed out is killed with its process tree, so the GPU frees at once.

use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    future::Future,
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
};

/// How long an unused host keeps its models loaded.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// Separations per host before it is replaced (bounds whatever PyTorch or Demucs leak over thousands of tracks).
pub const MAX_REQUESTS: u32 = 500;
const STDERR_TAIL_LINES: usize = 30;
const REQUEST_KEY: &str = "demucs_request";

/// A separation the worker asked for: Demucs `model` on `device`, from `input` into the folder `out`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparationRequest {
    pub input: String,
    pub out: String,
    pub model: String,
    pub device: String,
}

impl SeparationRequest {
    fn to_line(&self) -> String {
        json!({
            "input": self.input,
            "out": self.out,
            "model": self.model,
            "device": self.device,
        })
        .to_string()
    }
}

/// What one job's worker may ask for: its own file or a file in the temp folder, written into the temp folder, with
/// the model and device the job chose.
#[derive(Debug, Clone)]
pub struct RequestRules {
    pub job_file: String,
    pub temp_dir: PathBuf,
    pub model: String,
    pub device: String,
}

/// The separation request in a worker stdout line (`{"demucs_request": {...}}`); `None` for any other line.
pub fn parse_request_line(line: &str) -> Option<Result<SeparationRequest, String>> {
    let trimmed = line.trim();
    if !trimmed.starts_with('{') || !trimmed.contains(REQUEST_KEY) {
        return None;
    }
    let value: Value = serde_json::from_str(trimmed).ok()?;
    let request = value.get(REQUEST_KEY)?;
    let field = |name: &str| {
        request
            .get(name)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| format!("demucs request without {name}"))
    };
    Some((|| {
        Ok(SeparationRequest {
            input: field("input")?,
            out: field("out")?,
            model: field("model")?,
            device: field("device")?,
        })
    })())
}

fn inside(path: &Path, dir: &Path) -> bool {
    !path.components().any(|c| matches!(c, Component::ParentDir)) && path.starts_with(dir)
}

/// Checks a request against the job's [`RequestRules`].
pub fn validate(request: &SeparationRequest, rules: &RequestRules) -> Result<(), String> {
    if request.model != rules.model {
        return Err(format!("unexpected demucs model {}", request.model));
    }
    if request.device != rules.device {
        return Err(format!("unexpected demucs device {}", request.device));
    }
    if !inside(Path::new(&request.out), &rules.temp_dir) {
        return Err("demucs output folder outside the temp folder".into());
    }
    if request.input != rules.job_file && !inside(Path::new(&request.input), &rules.temp_dir) {
        return Err("demucs input is neither the track nor a temp file".into());
    }
    Ok(())
}

fn failure(error: impl Into<String>) -> Value {
    json!({ "ok": false, "error": error.into() })
}

/// Reads the worker's stdout to its end. Separation requests go to `serve`, whose reply is written back on the
/// worker's stdin as one line; every other line is the worker's own output, returned joined.
pub async fn relay<R, W, F, Fut>(
    stdout: R,
    mut stdin: Option<W>,
    mut serve: F,
) -> std::io::Result<String>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnMut(Result<SeparationRequest, String>) -> Fut,
    Fut: Future<Output = Value>,
{
    let mut reader = stdout;
    let mut output = String::new();
    let mut raw = Vec::new();
    loop {
        raw.clear();
        if reader.read_until(b'\n', &mut raw).await? == 0 {
            break;
        }
        let line = String::from_utf8_lossy(&raw);
        match parse_request_line(&line) {
            Some(request) => {
                let reply = serve(request).await;
                if let Some(writer) = stdin.as_mut() {
                    writer.write_all(format!("{reply}\n").as_bytes()).await?;
                    writer.flush().await?;
                }
            }
            None => output.push_str(&line),
        }
    }
    Ok(output)
}

/// A running `demucs_host.py`.
struct Host {
    child: Option<Child>,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    key: PathBuf,
    served: u32,
    idle_since: Instant,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Host {
    fn spawn(mut cmd: Command, key: &Path) -> Result<Self, String> {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        crate::boogiemix_setup::hide_window(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("demucs host pipes unavailable".into());
        };
        let stderr_tail = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(stderr) = child.stderr.take() {
            let tail = stderr_tail.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!("[boogiemix:demucs-host] {line}");
                    let mut tail = lock(&tail);
                    if tail.len() == STDERR_TAIL_LINES {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                }
            });
        }
        tracing::info!(
            "[boogiemix:demucs-host] started (pid={:?})",
            child.id().unwrap_or(0)
        );
        Ok(Self {
            child: Some(child),
            stdin,
            stdout: BufReader::new(stdout),
            stderr_tail,
            key: key.to_path_buf(),
            served: 0,
            idle_since: Instant::now(),
        })
    }

    fn stderr_tail(&self) -> String {
        lock(&self.stderr_tail)
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Sends one request and waits for its reply (lines that aren't a reply are skipped).
    async fn request(&mut self, request: &SeparationRequest) -> Result<Value, String> {
        let line = format!("{}\n", request.to_line());
        self.stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("demucs host stopped taking requests: {e}"))?;
        self.stdin.flush().await.map_err(|e| e.to_string())?;
        let mut raw = Vec::new();
        loop {
            raw.clear();
            let read = self
                .stdout
                .read_until(b'\n', &mut raw)
                .await
                .map_err(|e| e.to_string())?;
            if read == 0 {
                return Err("demucs host exited".into());
            }
            let text = String::from_utf8_lossy(&raw);
            match serde_json::from_str::<Value>(text.trim()) {
                Ok(reply) if reply.get("ok").is_some_and(Value::is_boolean) => return Ok(reply),
                _ => tracing::debug!("[boogiemix:demucs-host] skipped output: {}", text.trim()),
            }
        }
    }

    fn idle_expired(&self) -> bool {
        self.idle_since.elapsed() >= IDLE_TIMEOUT
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        // A venv's python.exe is a launcher: stop the interpreter it started too.
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(async move { crate::boogiemix_setup::kill_tree(&mut child).await });
            }
            Err(_) => {
                let _ = child.start_kill();
            }
        }
    }
}

static IDLE: Mutex<Vec<Host>> = Mutex::new(Vec::new());

/// An idle host started from `key`'s Python; drops the expired and the ones from another Python on the way.
fn take_idle(key: &Path) -> Option<Host> {
    let mut idle = lock(&IDLE);
    let mut found = None;
    for host in std::mem::take(&mut *idle) {
        if host.key != key || host.idle_expired() {
            drop(host);
        } else if found.is_none() {
            found = Some(host);
        } else {
            idle.push(host);
        }
    }
    found
}

fn put_back(mut host: Host) {
    host.idle_since = Instant::now();
    lock(&IDLE).push(host);
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(async {
            tokio::time::sleep(IDLE_TIMEOUT + Duration::from_secs(1)).await;
            stop_expired();
        });
    }
}

fn stop_expired() {
    let expired: Vec<Host> = {
        let mut idle = lock(&IDLE);
        let (expired, keep) = std::mem::take(&mut *idle)
            .into_iter()
            .partition(Host::idle_expired);
        *idle = keep;
        expired
    };
    if !expired.is_empty() {
        tracing::info!(
            "[boogiemix:demucs-host] stopping {} idle host(s)",
            expired.len()
        );
    }
}

/// Stops every idle host (a full BoogieMix setup is about to rebuild the Python environment they run from).
pub fn shutdown_all() {
    let hosts = std::mem::take(&mut *lock(&IDLE));
    if !hosts.is_empty() {
        tracing::info!(
            "[boogiemix:demucs-host] stopping {} idle host(s)",
            hosts.len()
        );
    }
}

/// Idle hosts right now.
pub fn idle_count() -> usize {
    lock(&IDLE).len()
}

/// Runs one separation on a host started from `key`'s Python, starting one with `spawn` when none is idle. Returns
/// the reply for the worker: `{"ok": true}` or `{"ok": false, "error": ...}`.
pub async fn separate(
    key: &Path,
    spawn: impl FnOnce() -> Option<Command>,
    request: &SeparationRequest,
) -> Value {
    let mut host = match take_idle(key) {
        Some(host) => host,
        None => {
            let Some(cmd) = spawn() else {
                return failure("demucs_host.py not found");
            };
            match Host::spawn(cmd, key) {
                Ok(host) => host,
                Err(e) => return failure(format!("demucs host failed to start: {e}")),
            }
        }
    };
    match host.request(request).await {
        Ok(reply) => {
            host.served += 1;
            if host.served < MAX_REQUESTS {
                put_back(host);
            }
            reply
        }
        Err(e) => {
            let tail = host.stderr_tail();
            drop(host);
            tracing::warn!("[boogiemix:demucs-host] {e}");
            failure(format!("{e}\n{tail}"))
        }
    }
}

/// [`separate`] for a worker's request line, checked against the job's rules first.
pub async fn serve_request(
    key: &Path,
    spawn: impl FnOnce() -> Option<Command>,
    rules: &RequestRules,
    request: Result<SeparationRequest, String>,
) -> Value {
    let request = match request.and_then(|r| validate(&r, rules).map(|()| r)) {
        Ok(request) => request,
        Err(e) => {
            tracing::warn!("[boogiemix:demucs-host] refused a request: {e}");
            return failure(e);
        }
    };
    separate(key, spawn, &request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(input: &str, out: &str) -> SeparationRequest {
        SeparationRequest {
            input: input.into(),
            out: out.into(),
            model: "mdx_extra_q".into(),
            device: "cuda".into(),
        }
    }

    fn rules() -> RequestRules {
        RequestRules {
            job_file: r"\\nas\music\a.flac".into(),
            temp_dir: PathBuf::from("tmpdir").join("boogiemix-demucs"),
            model: "mdx_extra_q".into(),
            device: "cuda".into(),
        }
    }

    fn temp(name: &str) -> String {
        PathBuf::from("tmpdir")
            .join("boogiemix-demucs")
            .join(name)
            .display()
            .to_string()
    }

    #[test]
    fn request_lines_are_told_apart_from_worker_output() {
        let line = r#"{"demucs_request": {"input": "a.flac", "out": "o", "model": "m", "device": "cuda"}}"#;
        assert_eq!(
            parse_request_line(line),
            Some(Ok(SeparationRequest {
                input: "a.flac".into(),
                out: "o".into(),
                model: "m".into(),
                device: "cuda".into()
            }))
        );
        assert_eq!(
            parse_request_line(r#"{"track_id": "t", "beat_grid": null}"#),
            None
        );
        assert_eq!(parse_request_line("[worker] demucs_request soon"), None);
        assert_eq!(parse_request_line("{not json demucs_request"), None);
        assert!(matches!(
            parse_request_line(r#"{"demucs_request": {"input": "a.flac"}}"#),
            Some(Err(e)) if e.contains("out")
        ));
    }

    #[test]
    fn only_the_jobs_own_files_model_and_device_pass() {
        let rules = rules();
        let out = temp("demucs-x");
        assert!(validate(&request(&rules.job_file, &out), &rules).is_ok());
        assert!(validate(&request(&temp("bbmix_copy.flac"), &out), &rules).is_ok());
        assert!(validate(&request(r"C:\other.flac", &out), &rules).is_err());
        assert!(validate(&request(&rules.job_file, r"C:\Windows"), &rules).is_err());
        let escape = PathBuf::from(temp("x"))
            .join("..")
            .join("..")
            .display()
            .to_string();
        assert!(validate(&request(&rules.job_file, &escape), &rules).is_err());
        let mut other_model = request(&rules.job_file, &out);
        other_model.model = "htdemucs".into();
        assert!(validate(&other_model, &rules).is_err());
        let mut other_device = request(&rules.job_file, &out);
        other_device.device = "cpu".into();
        assert!(validate(&other_device, &rules).is_err());
    }

    #[tokio::test]
    async fn relay_answers_requests_and_returns_the_rest() {
        let worker_out = concat!(
            "{\"demucs_request\": {\"input\": \"a\", \"out\": \"o\", \"model\": \"m\", \"device\": \"cpu\"}}\n",
            "{\"track_id\": \"t1\"}\n",
            "{\"demucs_request\": {\"input\": \"a\"}}\n",
        );
        let (mut worker_in, mut from_server) = tokio::io::duplex(4096);
        let mut seen = Vec::new();
        let output = relay(worker_out.as_bytes(), Some(&mut worker_in), |r| {
            seen.push(r.is_ok());
            async { json!({"ok": true}) }
        })
        .await
        .unwrap();
        drop(worker_in);
        assert_eq!(output, "{\"track_id\": \"t1\"}\n");
        assert_eq!(seen, vec![true, false]);
        let mut replies = String::new();
        tokio::io::AsyncReadExt::read_to_string(&mut from_server, &mut replies)
            .await
            .unwrap();
        assert_eq!(replies, "{\"ok\":true}\n{\"ok\":true}\n");
    }

    #[tokio::test]
    async fn relay_without_a_host_just_collects_output() {
        let output = relay(
            "line one\nline two".as_bytes(),
            None::<tokio::io::DuplexStream>,
            |_| async { json!({"ok": true}) },
        )
        .await
        .unwrap();
        assert_eq!(output, "line one\nline two");
    }

    /// A stand-in host: prints `lines` (it doesn't read its requests), then waits or exits.
    #[cfg(windows)]
    fn fake(lines: &[&str], then_wait: bool) -> Command {
        let mut script = lines
            .iter()
            .map(|l| format!("echo {l}"))
            .collect::<Vec<_>>()
            .join("&& ");
        if then_wait {
            script.push_str("&& ping -n 30 127.0.0.1 >nul 2>nul");
        }
        let mut cmd = Command::new("cmd");
        cmd.arg("/C").as_std_mut().raw_arg(&script);
        cmd
    }

    #[cfg(not(windows))]
    fn fake(lines: &[&str], then_wait: bool) -> Command {
        let mut script = lines
            .iter()
            .map(|l| format!("printf '%s\\n' '{l}'"))
            .collect::<Vec<_>>()
            .join("; ");
        if then_wait {
            script.push_str("; sleep 30");
        }
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(script);
        cmd
    }

    #[cfg(windows)]
    use std::os::windows::process::CommandExt;

    /// The host pool is global: the tests that use it run one at a time, each with its own key.
    static POOL_TEST: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Stops every host and lets the kills finish: a test runtime waits for its pipe readers on exit, and a fake
    /// host left running would hold them for its 30 s.
    async fn stop_all() {
        shutdown_all();
        tokio::time::sleep(Duration::from_secs(2)).await;
    }

    #[tokio::test]
    async fn a_host_is_reused_and_replaced_when_it_fails() {
        let _guard = POOL_TEST.lock().await;
        let key = PathBuf::from("fake-python-reuse");
        let req = request("a", "o");
        // Two replies, the first after a line that isn't one.
        let reply = separate(
            &key,
            || {
                Some(fake(
                    &["noise", r#"{"ok":true}"#, r#"{"ok":false,"error":"boom"}"#],
                    true,
                ))
            },
            &req,
        )
        .await;
        assert_eq!(reply, json!({"ok": true}));
        assert_eq!(idle_count(), 1);
        // The second request goes to the same host (spawning another would panic).
        let reply = separate(&key, || -> Option<Command> { panic!("not reused") }, &req).await;
        assert_eq!(reply, json!({"ok": false, "error": "boom"}));
        assert_eq!(idle_count(), 1);
        // A host from another Python isn't used, and is stopped on the way.
        let other = separate(&PathBuf::from("other-python"), || None, &req).await;
        assert_eq!(other["ok"], json!(false));
        assert_eq!(idle_count(), 0);
        // A host that exits without replying is not put back.
        let reply = separate(&key, || Some(fake(&["bye"], false)), &req).await;
        assert_eq!(reply["ok"], json!(false));
        assert!(reply["error"].as_str().unwrap().contains("exited"));
        assert_eq!(idle_count(), 0);
        stop_all().await;
    }

    #[tokio::test]
    async fn refused_requests_never_reach_a_host() {
        let _guard = POOL_TEST.lock().await;
        let rules = rules();
        let reply = serve_request(
            &PathBuf::from("fake-python-refuse"),
            || -> Option<Command> { panic!("no host for a refused request") },
            &rules,
            Ok(request(r"C:\other.flac", &temp("o"))),
        )
        .await;
        assert_eq!(reply["ok"], json!(false));
        let reply = serve_request(
            &PathBuf::from("fake-python-refuse"),
            || -> Option<Command> { panic!("no host for a malformed request") },
            &rules,
            Err("demucs request without out".into()),
        )
        .await;
        assert_eq!(reply["error"], json!("demucs request without out"));
        // An accepted request with no host script is a clean failure.
        let reply = serve_request(
            &PathBuf::from("fake-python-refuse"),
            || None,
            &rules,
            Ok(request(&rules.job_file, &temp("o"))),
        )
        .await;
        assert_eq!(reply["error"], json!("demucs_host.py not found"));
        shutdown_all();
    }

    #[tokio::test]
    async fn idle_hosts_expire_and_shutdown_stops_them() {
        let _guard = POOL_TEST.lock().await;
        let key = PathBuf::from("fake-python-expire");
        let reply = separate(
            &key,
            || Some(fake(&[r#"{"ok":true}"#], true)),
            &request("a", "o"),
        )
        .await;
        assert_eq!(reply, json!({"ok": true}));
        assert_eq!(idle_count(), 1);
        lock(&IDLE)[0].idle_since = Instant::now() - IDLE_TIMEOUT;
        stop_expired();
        assert_eq!(idle_count(), 0);
        let _ = separate(
            &key,
            || Some(fake(&[r#"{"ok":true}"#], true)),
            &request("a", "o"),
        )
        .await;
        assert_eq!(idle_count(), 1);
        stop_all().await;
        assert_eq!(idle_count(), 0);
    }
}
