//! Keeps finished years of the listening recap (`boogiebox_db::recap`), so that removing music later doesn't change
//! them. The recap page keeps a year when it is visited; this daily check keeps the ones nobody looked at.

use std::time::Duration;

use boogiebox_db::recap;
use tokio_util::sync::CancellationToken;

use crate::DbPool;

const FIRST_CHECK_AFTER: Duration = Duration::from_secs(5 * 60);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Starts the daily check.
pub fn start_recap_keeper(db: DbPool, cancel: CancellationToken) {
    tokio::spawn(async move {
        let mut wait = FIRST_CHECK_AFTER;
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = tokio::time::sleep(wait) => {}
            }
            wait = CHECK_EVERY;
            let (db, cancel) = (db.clone(), cancel.clone());
            let now = crate::plays::unix_now();
            match tokio::task::spawn_blocking(move || keep_finished_years(&db, now, &cancel)).await
            {
                Ok(Ok(0)) => {}
                Ok(Ok(n)) => tracing::info!("Listening recap: kept {n} finished year(s)"),
                Ok(Err(err)) => tracing::warn!("Listening recap: keeping years failed: {err}"),
                Err(err) => tracing::error!("Listening recap: check stopped: {err}"),
            }
        }
    });
}

/// One pass; the database is free between years and while a recap is worked out.
fn keep_finished_years(
    db: &DbPool,
    now: i64,
    cancel: &CancellationToken,
) -> rusqlite::Result<usize> {
    let lock = || db.lock().unwrap_or_else(|p| p.into_inner());
    let years = recap::unkept_years(&lock(), now)?;
    let mut kept = 0;
    for year in years {
        if cancel.is_cancelled() {
            break;
        }
        let (user, period, clock) = (&year.user_id, year.period, &year.clock);
        let data = recap::load_recap_data(&lock(), user, period, clock)?;
        let result = recap::build_recap(&data, period, clock);
        kept += usize::from(recap::keep_recap(
            &lock(),
            user,
            period,
            clock,
            &result,
            now,
        )?);
    }
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{new_test_app_with_pool, seed_recap_plays, seed_user_session};

    #[tokio::test]
    async fn the_daily_check_keeps_every_finished_year_once() {
        let (_, pool) = new_test_app_with_pool("recap-keeper");
        seed_user_session(&pool, "u1");
        seed_recap_plays(&pool, "u1", "2023", 25);
        seed_recap_plays(&pool, "u1", "2024", 25);
        seed_recap_plays(&pool, "u1", "2025", 3); // too few to keep
        let cancel = CancellationToken::new();
        let in_2026 = 1_780_000_000;
        assert_eq!(keep_finished_years(&pool, in_2026, &cancel).unwrap(), 2);
        assert_eq!(keep_finished_years(&pool, in_2026, &cancel).unwrap(), 0);
        cancel.cancel();
        pool.lock()
            .unwrap()
            .execute("DELETE FROM listening_recaps", [])
            .unwrap();
        assert_eq!(keep_finished_years(&pool, in_2026, &cancel).unwrap(), 0);
    }
}
