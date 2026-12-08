//! Daily check for a newer BoogieBox release on GitHub. It only feeds an admin notice: nothing is
//! downloaded or installed, and with `updateCheckEnabled` = `false` no request is ever made.
//!
//! The request carries a generic `User-Agent: BoogieBox` and nothing else about this server. A
//! failed check is not retried before the next day; the last good result stays cached in `settings`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::DbPool;

/// Admin setting: `false` turns the check off (no outbound call). Missing means on.
pub const ENABLED_KEY: &str = "updateCheckEnabled";
/// Unix seconds of the last attempt, successful or not.
const LAST_RUN_KEY: &str = "updateCheckLastRun";
/// JSON [`LatestRelease`] of the newest release seen by the last successful check.
const LATEST_KEY: &str = "updateCheckLatest";
/// Admin setting: the release the sidebar notice was silenced for (`x.y.z`; empty clears it).
/// A newer release brings the notice back.
pub const SKIPPED_KEY: &str = "updateSkippedVersion";

const DEFAULT_FEED_URL: &str =
    "https://api.github.com/repos/yossironnen/BoogieBox/releases?per_page=10";
/// Overrides the release feed (tests, e2e).
const FEED_URL_ENV: &str = "BOOGIEBOX_UPDATE_CHECK_URL";
const RELEASE_PAGE_PREFIX: &str = "https://github.com/";

const CHECK_EVERY_SECS: u64 = 24 * 60 * 60;
const POLL_EVERY: Duration = Duration::from_secs(10 * 60);
const START_DELAY: Duration = Duration::from_secs(30);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_FEED_BYTES: usize = 4 * 1024 * 1024;

const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The newest release the last check found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatestRelease {
    pub version: String,
    /// The GitHub release page (its body is the What's New notes).
    pub url: String,
    pub published_at: Option<String>,
}

/// What `GET /api/admin/updates` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub enabled: bool,
    pub current_version: String,
    /// The newest release seen; `None` while the check is off or has never succeeded.
    pub latest: Option<LatestRelease>,
    /// `latest` is newer than this server.
    pub update_available: bool,
    /// Unix seconds of the last attempt.
    pub checked_at: Option<u64>,
    /// The release an admin chose to skip; the client hides the notice until a newer one.
    pub skipped_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    published_at: Option<String>,
}

/// `v0.9.130`, `0.9.130` or `0.9.130-beta.1` → `(0, 9, 130)`.
pub fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let core = raw.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(c), Some(cur)) => c > cur,
        _ => false,
    }
}

/// The highest-versioned published release (pre-releases count; drafts, odd tags and links
/// outside github.com don't).
fn pick_latest(releases: Vec<GithubRelease>) -> Option<LatestRelease> {
    releases
        .into_iter()
        .filter(|r| !r.draft && r.html_url.starts_with(RELEASE_PAGE_PREFIX))
        .filter_map(|r| {
            let version = parse_version(&r.tag_name)?;
            Some((version, r))
        })
        .max_by_key(|(version, _)| *version)
        .map(|((major, minor, patch), r)| LatestRelease {
            version: format!("{major}.{minor}.{patch}"),
            url: r.html_url,
            published_at: r.published_at,
        })
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_enabled(conn: &rusqlite::Connection) -> bool {
    boogiebox_db::artwork::get_setting(conn, ENABLED_KEY).as_deref() != Some("false")
}

fn last_run(conn: &rusqlite::Connection) -> Option<u64> {
    boogiebox_db::artwork::get_setting(conn, LAST_RUN_KEY).and_then(|v| v.parse().ok())
}

fn skipped_version(conn: &rusqlite::Connection) -> Option<String> {
    boogiebox_db::artwork::get_setting(conn, SKIPPED_KEY).filter(|v| parse_version(v).is_some())
}

fn cached_latest(conn: &rusqlite::Connection) -> Option<LatestRelease> {
    boogiebox_db::artwork::get_setting(conn, LATEST_KEY).and_then(|v| serde_json::from_str(&v).ok())
}

fn is_due(conn: &rusqlite::Connection, now: u64) -> bool {
    if !is_enabled(conn) {
        return false;
    }
    match last_run(conn) {
        None => true,
        // A clock that went backwards counts as due rather than waiting it out.
        Some(at) => at > now || now - at >= CHECK_EVERY_SECS,
    }
}

fn status_from(
    enabled: bool,
    latest: Option<LatestRelease>,
    checked_at: Option<u64>,
    skipped_version: Option<String>,
    current: &str,
) -> UpdateStatus {
    let latest = if enabled { latest } else { None };
    let update_available = latest
        .as_ref()
        .is_some_and(|l| is_newer(&l.version, current));
    UpdateStatus {
        enabled,
        current_version: current.to_string(),
        latest,
        update_available,
        checked_at,
        skipped_version,
    }
}

/// The cached result, compared with this server's version.
pub fn read_status(conn: &rusqlite::Connection) -> UpdateStatus {
    status_from(
        is_enabled(conn),
        cached_latest(conn),
        last_run(conn),
        skipped_version(conn),
        CURRENT_VERSION,
    )
}

/// The release feed to ask (`BOOGIEBOX_UPDATE_CHECK_URL` overrides GitHub).
pub fn feed_url() -> String {
    std::env::var(FEED_URL_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_FEED_URL.to_string())
}

/// A client that sends nothing but a generic user agent.
pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("BoogieBox")
        .timeout(REQUEST_TIMEOUT)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

async fn fetch_latest(
    client: &reqwest::Client,
    url: &str,
) -> Result<Option<LatestRelease>, String> {
    let response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("request failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_FEED_BYTES as u64)
    {
        return Err("release feed too large".into());
    }
    let body = response
        .bytes()
        .await
        .map_err(|e| format!("read failed: {e}"))?;
    if body.len() > MAX_FEED_BYTES {
        return Err("release feed too large".into());
    }
    let releases: Vec<GithubRelease> =
        serde_json::from_slice(&body).map_err(|e| format!("unexpected release feed: {e}"))?;
    Ok(pick_latest(releases))
}

async fn with_conn<T: Send + 'static>(
    db: &DbPool,
    f: impl FnOnce(&rusqlite::Connection) -> T + Send + 'static,
) -> Result<T, String> {
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db.lock().unwrap_or_else(|p| p.into_inner());
        f(&conn)
    })
    .await
    .map_err(|e| format!("db task failed: {e}"))
}

/// Asks the feed now and caches what it finds. The attempt is recorded first, so a failure
/// waits a day like a success. Returns the status after the check.
pub async fn check_now(
    db: &DbPool,
    client: &reqwest::Client,
    url: &str,
) -> Result<UpdateStatus, String> {
    let started = now_secs();
    with_conn(db, move |conn| {
        boogiebox_db::upsert_setting(conn, LAST_RUN_KEY, &started.to_string())
    })
    .await?
    .map_err(|e| format!("couldn't record the check: {e}"))?;

    let latest = fetch_latest(client, url).await?;
    with_conn(db, move |conn| {
        if let Some(latest) = &latest {
            let json = serde_json::to_string(latest).unwrap_or_default();
            boogiebox_db::upsert_setting(conn, LATEST_KEY, &json)?;
        }
        Ok::<_, rusqlite::Error>(read_status(conn))
    })
    .await?
    .map_err(|e| format!("couldn't store the result: {e}"))
}

async fn check_if_due(db: &DbPool, client: &reqwest::Client) {
    let now = now_secs();
    match with_conn(db, move |conn| is_due(conn, now)).await {
        Ok(true) => {}
        Ok(false) => return,
        Err(err) => {
            tracing::warn!("update check: due-check failed: {err}");
            return;
        }
    }
    match check_now(db, client, &feed_url()).await {
        Ok(status) if status.update_available => {
            if let Some(latest) = &status.latest {
                tracing::info!("BoogieBox {} is available ({})", latest.version, latest.url);
            }
        }
        Ok(_) => tracing::debug!("update check: up to date"),
        Err(err) => tracing::info!("update check skipped until tomorrow: {err}"),
    }
}

/// Checks shortly after startup when due, then every few minutes for whether a day has passed.
pub fn start_update_check_scheduler(db: DbPool, cancel: CancellationToken) {
    tokio::spawn(async move {
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(START_DELAY) => {}
        }
        let client = http_client();
        let mut interval = tokio::time::interval(POLL_EVERY);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = interval.tick() => check_if_due(&db, &client).await,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_db_path;
    use std::sync::{Arc, Mutex};
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn test_db(prefix: &str) -> DbPool {
        let db_path = temp_db_path(prefix);
        let folder = db_path.parent().expect("db path has a parent dir");
        let initialized = boogiebox_db::init_db(folder).expect("init test db");
        Arc::new(Mutex::new(initialized.connection))
    }

    fn release(tag: &str, url: &str, draft: bool) -> GithubRelease {
        GithubRelease {
            tag_name: tag.into(),
            html_url: url.into(),
            draft,
            published_at: None,
        }
    }

    fn gh(tag: &str) -> String {
        format!("https://github.com/yossironnen/BoogieBox/releases/tag/{tag}")
    }

    #[test]
    fn parses_tags_with_and_without_prefix_or_suffix() {
        assert_eq!(parse_version("v0.9.130"), Some((0, 9, 130)));
        assert_eq!(parse_version("0.9.130"), Some((0, 9, 130)));
        assert_eq!(parse_version("v1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_version("nightly"), None);
        assert_eq!(parse_version("v1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("0.9.10", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.9.130", "0.9.130"));
        assert!(!is_newer("0.9.129", "0.9.130"));
        assert!(!is_newer("garbage", "0.9.130"));
    }

    #[test]
    fn picks_the_highest_published_release_and_skips_drafts_and_foreign_links() {
        let latest = pick_latest(vec![
            release("v0.9.131", &gh("v0.9.131"), false),
            release("v0.9.140", &gh("v0.9.140"), true),
            release("v0.9.150", "https://example.com/v0.9.150", false),
            release("nightly", &gh("nightly"), false),
            release("v0.9.99", &gh("v0.9.99"), false),
        ])
        .expect("a release");
        assert_eq!(latest.version, "0.9.131");
        assert_eq!(latest.url, gh("v0.9.131"));
        assert_eq!(pick_latest(vec![]), None);
    }

    #[test]
    fn status_reports_an_update_only_when_on_and_newer() {
        let latest = LatestRelease {
            version: "0.9.140".into(),
            url: gh("v0.9.140"),
            published_at: None,
        };
        let on = status_from(true, Some(latest.clone()), Some(5), None, "0.9.130");
        assert!(on.update_available);
        let same = status_from(true, Some(latest.clone()), Some(5), None, "0.9.140");
        assert!(!same.update_available);
        let off = status_from(false, Some(latest), Some(5), None, "0.9.130");
        assert!(!off.update_available);
        assert_eq!(off.latest, None);
    }

    #[test]
    fn status_carries_a_valid_skipped_version_only() {
        let db = test_db("update-check-skipped");
        let conn = db.lock().unwrap();
        assert_eq!(read_status(&conn).skipped_version, None);
        boogiebox_db::upsert_setting(&conn, SKIPPED_KEY, "0.9.140").unwrap();
        assert_eq!(
            read_status(&conn).skipped_version.as_deref(),
            Some("0.9.140")
        );
        boogiebox_db::upsert_setting(&conn, SKIPPED_KEY, "").unwrap();
        assert_eq!(read_status(&conn).skipped_version, None);
    }

    #[test]
    fn due_once_a_day_and_never_when_off() {
        let db = test_db("update-check-due");
        let conn = db.lock().unwrap();
        let now = 1_000_000;
        assert!(is_due(&conn, now), "never checked");
        boogiebox_db::upsert_setting(&conn, LAST_RUN_KEY, &(now - 60).to_string()).unwrap();
        assert!(!is_due(&conn, now), "checked a minute ago");
        boogiebox_db::upsert_setting(&conn, LAST_RUN_KEY, &(now - CHECK_EVERY_SECS).to_string())
            .unwrap();
        assert!(is_due(&conn, now), "a day ago");
        boogiebox_db::upsert_setting(&conn, LAST_RUN_KEY, &(now + 600).to_string()).unwrap();
        assert!(is_due(&conn, now), "clock went backwards");
        boogiebox_db::upsert_setting(&conn, ENABLED_KEY, "false").unwrap();
        assert!(!is_due(&conn, now), "off");
    }

    #[tokio::test]
    async fn check_now_caches_the_newest_release_with_a_generic_user_agent() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/releases"))
            .and(header("user-agent", "BoogieBox"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                { "tag_name": "v99.0.1", "html_url": gh("v99.0.1"), "draft": false, "prerelease": true, "published_at": "2026-12-01T10:00:00Z" },
                { "tag_name": "v99.0.0", "html_url": gh("v99.0.0"), "draft": false, "prerelease": true, "published_at": null }
            ])))
            .expect(1)
            .mount(&server)
            .await;
        let db = test_db("update-check-ok");

        let status = check_now(&db, &http_client(), &format!("{}/releases", server.uri()))
            .await
            .expect("check succeeds");

        assert!(status.update_available);
        let latest = status.latest.expect("latest cached");
        assert_eq!(latest.version, "99.0.1");
        assert_eq!(latest.published_at.as_deref(), Some("2026-12-01T10:00:00Z"));
        assert!(status.checked_at.is_some());
        let conn = db.lock().unwrap();
        assert_eq!(
            read_status(&conn).latest.map(|l| l.version).as_deref(),
            Some("99.0.1")
        );
    }

    #[tokio::test]
    async fn a_failed_check_keeps_the_cached_result_and_still_counts_as_the_days_attempt() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let db = test_db("update-check-fail");
        let cached = LatestRelease {
            version: "99.0.0".into(),
            url: gh("v99.0.0"),
            published_at: None,
        };
        {
            let conn = db.lock().unwrap();
            boogiebox_db::upsert_setting(
                &conn,
                LATEST_KEY,
                &serde_json::to_string(&cached).unwrap(),
            )
            .unwrap();
        }

        let result = check_now(&db, &http_client(), &format!("{}/releases", server.uri())).await;

        assert!(result.is_err());
        let conn = db.lock().unwrap();
        assert_eq!(read_status(&conn).latest, Some(cached));
        assert!(!is_due(&conn, now_secs()), "no retry before tomorrow");
    }
}
