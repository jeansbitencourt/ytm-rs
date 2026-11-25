//! Client-side state machine for the private API (algorithm of `docs/desktop/dbus-api.md`).
//!
//! * `Offline`: the bus name has no owner (or the bus is unreachable).
//! * `Connecting`: an owner exists but no snapshot has been received yet.
//! * `Online`: a snapshot is held.
//!
//! Stale `StateChanged` revisions are dropped. Progress is interpolated with a monotonic
//! clock ([`Instant`]) only while `status == playing`.

use std::time::Instant;

use crate::snapshot::{Snapshot, Status};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    Applied,
    /// Revision lower than or equal to the one we already hold.
    Stale,
}

#[derive(Debug, Clone)]
enum Phase {
    Offline,
    Connecting,
    Online { snapshot: Snapshot, received_at: Instant },
}

#[derive(Debug, Clone)]
pub struct Session {
    phase: Phase,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub const fn new() -> Self {
        Self { phase: Phase::Offline }
    }

    pub fn is_offline(&self) -> bool {
        matches!(self.phase, Phase::Offline)
    }

    pub fn is_connecting(&self) -> bool {
        matches!(self.phase, Phase::Connecting)
    }

    pub fn snapshot(&self) -> Option<&Snapshot> {
        match &self.phase {
            Phase::Online { snapshot, .. } => Some(snapshot),
            _ => None,
        }
    }

    /// The bus name lost its owner (daemon exited) or the bus connection dropped.
    pub fn set_offline(&mut self) {
        self.phase = Phase::Offline;
    }

    /// A (new) owner appeared: forget the old revision, because the daemon restarts
    /// counting at 1. The next snapshot (from `GetState`) is accepted unconditionally.
    pub fn begin_session(&mut self) {
        self.phase = Phase::Connecting;
    }

    /// Applies a snapshot (from `GetState` or `StateChanged`), dropping stale revisions.
    pub fn apply_snapshot(&mut self, snapshot: Snapshot, now: Instant) -> UpdateOutcome {
        match &self.phase {
            Phase::Online { snapshot: cur, .. } if snapshot.revision <= cur.revision => {
                UpdateOutcome::Stale
            }
            // Offline: a signal that raced a disconnect. Ignore it; the owner-appeared
            // path will resync via `begin_session` + `GetState`.
            Phase::Offline => UpdateOutcome::Stale,
            _ => {
                self.phase = Phase::Online { snapshot, received_at: now };
                UpdateOutcome::Applied
            }
        }
    }

    /// True only while the progress bar needs to move (no wake-ups otherwise).
    pub fn is_ticking(&self) -> bool {
        matches!(self.snapshot(), Some(s) if s.status == Status::Playing)
    }

    /// Interpolated position in ms, clamped to `[0, duration]`.
    /// Interpolation only happens while playing; re-anchored on every snapshot.
    pub fn position_ms(&self, now: Instant) -> i64 {
        let Phase::Online { snapshot, received_at } = &self.phase else {
            return 0;
        };
        let mut pos = snapshot.position_ms;
        if snapshot.status == Status::Playing {
            let elapsed = now.saturating_duration_since(*received_at).as_millis();
            pos = pos.saturating_add(i64::try_from(elapsed).unwrap_or(i64::MAX));
        }
        if let Some(d) = snapshot.duration_ms {
            pos = pos.min(d);
        }
        pos.max(0)
    }

    /// Progress in `0.0..=1.0`; `None` when the duration is unknown.
    pub fn progress(&self, now: Instant) -> Option<f32> {
        let d = self.snapshot()?.duration_ms?;
        Some((self.position_ms(now) as f64 / d as f64).clamp(0.0, 1.0) as f32)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::snapshot::{Capabilities, Liked};

    fn snap(rev: u64, status: Status, pos: i64, dur: Option<i64>) -> Snapshot {
        Snapshot {
            revision: rev,
            status,
            track_id: Some("abc".into()),
            title: Some("t".into()),
            artist: None,
            album: None,
            cover_url: None,
            position_ms: pos,
            duration_ms: dur,
            volume_percent: 50,
            liked: Liked::Unknown,
            tui_open: false,
            capabilities: Capabilities::default(),
            error_code: None,
            error_message: None,
        }
    }

    #[test]
    fn starts_offline_and_ignores_signals() {
        let mut s = Session::new();
        let t0 = Instant::now();
        assert!(s.is_offline());
        assert_eq!(s.apply_snapshot(snap(1, Status::Playing, 0, None), t0), UpdateOutcome::Stale);
        assert!(s.snapshot().is_none());
        assert_eq!(s.position_ms(t0), 0);
        assert!(!s.is_ticking());
    }

    #[test]
    fn first_snapshot_after_begin_session_is_accepted() {
        let mut s = Session::new();
        let t0 = Instant::now();
        s.begin_session();
        assert!(s.is_connecting());
        assert_eq!(s.apply_snapshot(snap(9, Status::Paused, 5, None), t0), UpdateOutcome::Applied);
        assert_eq!(s.snapshot().unwrap().revision, 9);
    }

    #[test]
    fn drops_stale_and_equal_revisions() {
        let mut s = Session::new();
        let t0 = Instant::now();
        s.begin_session();
        s.apply_snapshot(snap(5, Status::Playing, 0, None), t0);
        assert_eq!(s.apply_snapshot(snap(4, Status::Paused, 0, None), t0), UpdateOutcome::Stale);
        assert_eq!(s.apply_snapshot(snap(5, Status::Paused, 0, None), t0), UpdateOutcome::Stale);
        assert_eq!(s.snapshot().unwrap().status, Status::Playing);
        assert_eq!(s.apply_snapshot(snap(6, Status::Paused, 0, None), t0), UpdateOutcome::Applied);
        assert_eq!(s.snapshot().unwrap().status, Status::Paused);
    }

    #[test]
    fn daemon_restart_resets_revision_via_begin_session() {
        let mut s = Session::new();
        let t0 = Instant::now();
        s.begin_session();
        s.apply_snapshot(snap(500, Status::Playing, 0, None), t0);
        s.set_offline();
        assert!(s.is_offline());
        s.begin_session();
        // New daemon process counts from 1 again: must NOT be dropped as stale.
        assert_eq!(s.apply_snapshot(snap(1, Status::Stopped, 0, None), t0), UpdateOutcome::Applied);
        assert_eq!(s.snapshot().unwrap().revision, 1);
    }

    #[test]
    fn owner_change_without_offline_also_resyncs() {
        let mut s = Session::new();
        let t0 = Instant::now();
        s.begin_session();
        s.apply_snapshot(snap(500, Status::Playing, 0, None), t0);
        s.begin_session(); // replaced owner
        assert!(s.snapshot().is_none());
        assert_eq!(s.apply_snapshot(snap(2, Status::Paused, 0, None), t0), UpdateOutcome::Applied);
    }

    #[test]
    fn interpolates_only_while_playing() {
        let mut s = Session::new();
        let t0 = Instant::now();
        s.begin_session();
        s.apply_snapshot(snap(1, Status::Playing, 10_000, Some(100_000)), t0);
        assert!(s.is_ticking());
        assert_eq!(s.position_ms(t0), 10_000);
        assert_eq!(s.position_ms(t0 + Duration::from_millis(2500)), 12_500);

        s.apply_snapshot(snap(2, Status::Paused, 12_500, Some(100_000)), t0);
        assert!(!s.is_ticking());
        assert_eq!(s.position_ms(t0 + Duration::from_secs(60)), 12_500);

        s.apply_snapshot(snap(3, Status::Buffering, 12_500, Some(100_000)), t0);
        assert!(!s.is_ticking());
        assert_eq!(s.position_ms(t0 + Duration::from_secs(60)), 12_500);

        s.apply_snapshot(snap(4, Status::Stopped, 0, None), t0);
        assert_eq!(s.position_ms(t0 + Duration::from_secs(60)), 0);
    }

    #[test]
    fn interpolation_reanchors_on_each_snapshot() {
        let mut s = Session::new();
        let t0 = Instant::now();
        s.begin_session();
        s.apply_snapshot(snap(1, Status::Playing, 0, None), t0);
        let t1 = t0 + Duration::from_secs(10);
        s.apply_snapshot(snap(2, Status::Playing, 3_000, None), t1); // e.g. after a seek
        assert_eq!(s.position_ms(t1), 3_000);
        assert_eq!(s.position_ms(t1 + Duration::from_secs(1)), 4_000);
    }

    #[test]
    fn interpolation_clamps_to_duration_and_survives_clock_oddities() {
        let mut s = Session::new();
        let t0 = Instant::now() + Duration::from_secs(5);
        s.begin_session();
        s.apply_snapshot(snap(1, Status::Playing, 90_000, Some(100_000)), t0);
        assert_eq!(s.position_ms(t0 + Duration::from_secs(3600)), 100_000);
        // `now` earlier than the anchor must not underflow or go backwards.
        assert_eq!(s.position_ms(t0 - Duration::from_secs(1)), 90_000);
        // Position reported beyond duration is clamped too.
        s.apply_snapshot(snap(2, Status::Paused, 150_000, Some(100_000)), t0);
        assert_eq!(s.position_ms(t0), 100_000);
    }

    #[test]
    fn progress_fraction() {
        let mut s = Session::new();
        let t0 = Instant::now();
        s.begin_session();
        s.apply_snapshot(snap(1, Status::Paused, 25_000, Some(100_000)), t0);
        assert_eq!(s.progress(t0), Some(0.25));
        s.apply_snapshot(snap(2, Status::Paused, 25_000, None), t0);
        assert_eq!(s.progress(t0), None);
    }
}
