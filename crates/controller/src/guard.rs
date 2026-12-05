//! Crash-loop guard: stop injecting when Explorer keeps restarting right after we attach.

use std::time::{Duration, Instant};

/// An Explorer restart this soon after an injection counts as possibly caused by it.
pub const SUSPICIOUS_WINDOW: Duration = Duration::from_secs(30);
/// Consecutive suspicious restarts that trip the guard.
pub const LIMIT: u32 = 3;

#[derive(Debug, Default)]
pub struct CrashLoopGuard {
    last_injection: Option<Instant>,
    suspicious_restarts: u32,
    tripped: bool,
}

impl CrashLoopGuard {
    pub fn injected(&mut self, now: Instant) {
        self.last_injection = Some(now);
    }

    /// Records an Explorer restart. Returns true exactly when this restart trips the guard. A restart with no
    /// attach attempt since the last one (for example, the second of two signals for the same restart) changes
    /// nothing.
    pub fn explorer_restarted(&mut self, now: Instant) -> bool {
        let Some(attempt) = self.last_injection.take() else {
            return false;
        };
        let suspicious = now.saturating_duration_since(attempt) <= SUSPICIOUS_WINDOW;
        self.suspicious_restarts = if suspicious { self.suspicious_restarts + 1 } else { 0 };
        if self.suspicious_restarts >= LIMIT && !self.tripped {
            self.tripped = true;
            return true;
        }
        false
    }

    /// While tripped, nothing is injected until the user re-enables.
    pub fn is_tripped(&self) -> bool {
        self.tripped
    }

    /// The user re-enabled the flashlight: start counting from zero.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn trips_on_third_quick_restart_in_a_row() {
        let t0 = Instant::now();
        let mut g = CrashLoopGuard::default();
        for i in 0..3 {
            let inject = t0 + secs(i * 100);
            g.injected(inject);
            let tripped = g.explorer_restarted(inject + secs(5));
            assert_eq!(tripped, i == 2, "restart {i}");
        }
        assert!(g.is_tripped());
        assert!(!g.explorer_restarted(t0 + secs(1000)), "reports the trip only once");
    }

    #[test]
    fn a_late_restart_breaks_the_streak() {
        let t0 = Instant::now();
        let mut g = CrashLoopGuard::default();
        g.injected(t0);
        g.explorer_restarted(t0 + secs(5));
        g.injected(t0 + secs(10));
        g.explorer_restarted(t0 + secs(10) + SUSPICIOUS_WINDOW + secs(1));
        g.injected(t0 + secs(100));
        g.explorer_restarted(t0 + secs(105));
        g.injected(t0 + secs(200));
        assert!(
            !g.explorer_restarted(t0 + secs(205)),
            "only two quick restarts in a row"
        );
    }

    #[test]
    fn restart_without_injection_is_not_suspicious() {
        let t0 = Instant::now();
        let mut g = CrashLoopGuard::default();
        for i in 0..5 {
            assert!(!g.explorer_restarted(t0 + secs(i)));
        }
        assert!(!g.is_tripped());
    }

    #[test]
    fn reset_clears_the_trip() {
        let t0 = Instant::now();
        let mut g = CrashLoopGuard::default();
        for i in 0..3 {
            g.injected(t0 + secs(i * 10));
            g.explorer_restarted(t0 + secs(i * 10 + 1));
        }
        assert!(g.is_tripped());
        g.reset();
        assert!(!g.is_tripped());
    }
}
