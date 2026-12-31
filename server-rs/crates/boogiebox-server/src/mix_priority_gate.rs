//! Shared coordination gate for BoogieMix build prerequisites
//! (wip/boogiemix-story-timeline-plan.md §4.7).
//!
//! While a mix's pre-render analysis wait is in flight, the CPU/ffmpeg-bound
//! background sweep paths of `bpm_analysis`, `waveform_map`, and
//! `deep_analysis` stand down from claiming *new* library-wide work, so the
//! mix's own targeted requests get the machine. Nothing already running is
//! force-cancelled by this gate (deep analysis has its own separate
//! priority-preemption for that); `scanner`, `post_scan`, and
//! `db_maintenance` deliberately do not check this gate — they're network-
//! or I/O-bound, not competing for the same resource.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Reference count, not a bool: concurrent mix builds must not clear the
/// gate for one another when the first one finishes.
#[cfg(not(test))]
fn active_count<R>(read: impl FnOnce(&AtomicUsize) -> R) -> R {
    static ACTIVE_COUNT: AtomicUsize = AtomicUsize::new(0);
    read(&ACTIVE_COUNT)
}

/// Unit tests get a gate per thread. Each test runs on a thread of its own (`#[tokio::test]` included), so one
/// that raises the gate can't make the others stand down, and none of them needs a lock for it. Code under test
/// has to read the gate on the test's thread, not in `spawn_blocking`.
#[cfg(test)]
fn active_count<R>(read: impl FnOnce(&AtomicUsize) -> R) -> R {
    thread_local!(static ACTIVE_COUNT: AtomicUsize = const { AtomicUsize::new(0) });
    ACTIVE_COUNT.with(read)
}

/// True while at least one BoogieMix build's pre-render analysis wait is in
/// progress.
pub fn is_active() -> bool {
    active_count(|n| n.load(Ordering::SeqCst)) > 0
}

/// RAII guard: acquiring raises the gate, dropping (including on an early
/// `?` return or panic unwind) lowers it — a mix build can never leave the
/// gate stuck up.
#[must_use]
pub struct PriorityAnalysisGuard {
    _private: (),
}

impl PriorityAnalysisGuard {
    pub fn acquire() -> Self {
        active_count(|n| n.fetch_add(1, Ordering::SeqCst));
        Self { _private: () }
    }
}

impl Drop for PriorityAnalysisGuard {
    fn drop(&mut self) {
        active_count(|n| n.fetch_sub(1, Ordering::SeqCst));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_is_inactive_by_default_and_active_while_a_guard_is_held() {
        assert!(!is_active());
        let guard = PriorityAnalysisGuard::acquire();
        assert!(is_active());
        drop(guard);
        assert!(!is_active());
    }

    #[test]
    fn nested_guards_only_clear_once_all_are_dropped() {
        let a = PriorityAnalysisGuard::acquire();
        let b = PriorityAnalysisGuard::acquire();
        assert!(is_active());
        drop(a);
        assert!(
            is_active(),
            "one build finishing must not clear the gate for another still running"
        );
        drop(b);
        assert!(!is_active());
    }

    /// What keeps tests that run at the same time from gating each other.
    #[test]
    fn a_test_does_not_see_the_gate_of_another() {
        let _guard = PriorityAnalysisGuard::acquire();
        assert!(!std::thread::spawn(is_active).join().unwrap());
        assert!(is_active());
    }
}
