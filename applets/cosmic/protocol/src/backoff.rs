//! Exponential reconnect backoff: 0.5 s, 1 s, 2 s, ... capped at 30 s.
//!
//! Deterministic (no jitter): a single applet instance talks to a single local daemon,
//! so there is no thundering herd to spread out.

use std::time::Duration;

pub const BASE: Duration = Duration::from_millis(500);
pub const MAX: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default)]
pub struct Backoff {
    attempt: u32,
}

impl Backoff {
    pub const fn new() -> Self {
        Self { attempt: 0 }
    }

    /// Delay before the next attempt; advances the schedule.
    pub fn next_delay(&mut self) -> Duration {
        // 500 ms << 6 = 32 s already exceeds the cap, so clamp the shift to avoid overflow.
        let shift = self.attempt.min(7);
        self.attempt = self.attempt.saturating_add(1);
        (BASE * (1u32 << shift)).min(MAX)
    }

    /// Call after a successful connection.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    pub fn attempts(&self) -> u32 {
        self.attempt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_exponentially_and_caps_at_30s() {
        let mut b = Backoff::new();
        let secs: Vec<f64> = (0..9).map(|_| b.next_delay().as_secs_f64()).collect();
        assert_eq!(secs, vec![0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 30.0, 30.0, 30.0]);
    }

    #[test]
    fn reset_restarts_schedule() {
        let mut b = Backoff::new();
        for _ in 0..5 {
            b.next_delay();
        }
        b.reset();
        assert_eq!(b.attempts(), 0);
        assert_eq!(b.next_delay(), BASE);
    }

    #[test]
    fn never_overflows() {
        let mut b = Backoff::new();
        for _ in 0..10_000 {
            assert!(b.next_delay() <= MAX);
        }
        b.attempt = u32::MAX;
        assert_eq!(b.next_delay(), MAX);
        assert_eq!(b.attempts(), u32::MAX);
    }
}
