//! Pure presentation helpers: state -> icon/label mapping and time formatting.
//! Mirrors the QML reference (`BarWidget.qml`): playing, paused, buffering, error, idle.

use crate::session::Session;
use crate::snapshot::{Liked, Snapshot, Status};

/// Overall UI state of the applet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewState {
    /// Daemon not on the bus.
    Offline,
    /// Daemon present, snapshot pending.
    Connecting,
    /// Daemon up, nothing playing.
    Idle,
    Buffering,
    Playing,
    Paused,
    Error,
}

/// Key into the applet's i18n catalogue (kept free of any i18n dependency).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelKey {
    Offline,
    Connecting,
    Idle,
    Buffering,
    Playing,
    Paused,
    Error,
}

/// Which symbolic icon the panel button shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Offline,
    Idle,
    Buffering,
    Playing,
    Paused,
    Error,
}

impl ViewState {
    pub fn label(self) -> LabelKey {
        match self {
            Self::Offline => LabelKey::Offline,
            Self::Connecting => LabelKey::Connecting,
            Self::Idle => LabelKey::Idle,
            Self::Buffering => LabelKey::Buffering,
            Self::Playing => LabelKey::Playing,
            Self::Paused => LabelKey::Paused,
            Self::Error => LabelKey::Error,
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::Offline | Self::Connecting => IconKind::Offline,
            Self::Idle => IconKind::Idle,
            Self::Buffering => IconKind::Buffering,
            Self::Playing => IconKind::Playing,
            Self::Paused => IconKind::Paused,
            Self::Error => IconKind::Error,
        }
    }

    /// Highlight the panel button (QML: playing/paused/buffering/TUI open).
    pub fn is_active(self) -> bool {
        matches!(self, Self::Playing | Self::Paused | Self::Buffering)
    }
}

pub fn view_state_of(snapshot: &Snapshot) -> ViewState {
    match snapshot.status {
        Status::Playing => ViewState::Playing,
        Status::Paused => ViewState::Paused,
        Status::Buffering => ViewState::Buffering,
        Status::Stopped if snapshot.has_error() => ViewState::Error,
        Status::Stopped => ViewState::Idle,
    }
}

pub fn view_state(session: &Session) -> ViewState {
    if session.is_offline() {
        ViewState::Offline
    } else if let Some(s) = session.snapshot() {
        view_state_of(s)
    } else {
        ViewState::Connecting
    }
}

/// `mm:ss`, or `h:mm:ss` from one hour up. Negative values show as zero.
pub fn format_time(ms: i64) -> String {
    let total = ms.max(0) / 1000;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Whether the favourite button should be enabled for this snapshot.
pub fn like_enabled(snapshot: &Snapshot) -> bool {
    use crate::snapshot::Capability;
    snapshot.capabilities.contains(Capability::Like)
        && snapshot.has_track()
        && !matches!(snapshot.liked, Liked::Unavailable)
}

/// Seek only when the daemon says so and the duration is known.
pub fn seek_enabled(snapshot: &Snapshot) -> bool {
    use crate::snapshot::Capability;
    snapshot.capabilities.contains(Capability::Seek) && snapshot.duration_ms.is_some()
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::snapshot::{Capabilities, Capability, ErrorCode};

    fn snap(status: Status) -> Snapshot {
        Snapshot {
            revision: 1,
            status,
            track_id: None,
            title: None,
            artist: None,
            album: None,
            cover_url: None,
            position_ms: 0,
            duration_ms: None,
            volume_percent: 0,
            liked: Liked::Unknown,
            tui_open: false,
            capabilities: Capabilities::default(),
            error_code: None,
            error_message: None,
        }
    }

    #[test]
    fn maps_every_state() {
        assert_eq!(view_state_of(&snap(Status::Playing)), ViewState::Playing);
        assert_eq!(view_state_of(&snap(Status::Paused)), ViewState::Paused);
        assert_eq!(view_state_of(&snap(Status::Buffering)), ViewState::Buffering);
        assert_eq!(view_state_of(&snap(Status::Stopped)), ViewState::Idle);
        let mut e = snap(Status::Stopped);
        e.error_code = Some(ErrorCode::PlaybackError);
        assert_eq!(view_state_of(&e), ViewState::Error);
        let mut e = snap(Status::Stopped);
        e.error_message = Some("x".into());
        assert_eq!(view_state_of(&e), ViewState::Error);
        // Like the QML reference: an active playback state wins over a stale error.
        let mut e = snap(Status::Playing);
        e.error_code = Some(ErrorCode::VideoError);
        assert_eq!(view_state_of(&e), ViewState::Playing);
    }

    #[test]
    fn session_phases_map_to_offline_connecting_and_online() {
        let mut s = Session::new();
        assert_eq!(view_state(&s), ViewState::Offline);
        s.begin_session();
        assert_eq!(view_state(&s), ViewState::Connecting);
        s.apply_snapshot(snap(Status::Paused), Instant::now());
        assert_eq!(view_state(&s), ViewState::Paused);
        s.set_offline();
        assert_eq!(view_state(&s), ViewState::Offline);
    }

    #[test]
    fn icons_and_labels_are_distinct_per_state() {
        assert_eq!(ViewState::Offline.icon(), IconKind::Offline);
        assert_eq!(ViewState::Connecting.icon(), IconKind::Offline);
        assert_eq!(ViewState::Playing.icon(), IconKind::Playing);
        assert_eq!(ViewState::Error.icon(), IconKind::Error);
        assert_eq!(ViewState::Connecting.label(), LabelKey::Connecting);
        assert!(ViewState::Playing.is_active());
        assert!(!ViewState::Offline.is_active());
        assert!(!ViewState::Idle.is_active());
    }

    #[test]
    fn formats_time() {
        assert_eq!(format_time(0), "00:00");
        assert_eq!(format_time(-5), "00:00");
        assert_eq!(format_time(999), "00:00");
        assert_eq!(format_time(65_000), "01:05");
        assert_eq!(format_time(3_599_000), "59:59");
        assert_eq!(format_time(3_600_000), "1:00:00");
        assert_eq!(format_time(i64::MAX), format_time(i64::MAX)); // no panic
    }

    #[test]
    fn seek_and_like_gating() {
        let mut s = snap(Status::Playing);
        s.duration_ms = Some(1000);
        assert!(!seek_enabled(&s));
        s.capabilities.insert(Capability::Seek);
        assert!(seek_enabled(&s));
        s.duration_ms = None;
        assert!(!seek_enabled(&s));

        let mut s = snap(Status::Playing);
        s.track_id = Some("a".into());
        assert!(!like_enabled(&s));
        s.capabilities.insert(Capability::Like);
        assert!(like_enabled(&s));
        s.liked = Liked::Unavailable;
        assert!(!like_enabled(&s));
    }
}
