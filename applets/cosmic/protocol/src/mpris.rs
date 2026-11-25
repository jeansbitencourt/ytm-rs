//! MPRIS helpers and D-Bus error classification.

/// MPRIS `TrackId` object path for a YouTube video id (contract, "MPRIS2 notes"):
/// every byte that is not `[A-Za-z0-9]` is encoded as `_xx` (lowercase hex; `_` is `_5f`).
pub fn mpris_track_path(video_id: &str) -> String {
    let mut out = String::from("/io/github/jeansbitencourt/YtmRs/track/");
    for b in video_id.bytes() {
        if b.is_ascii_alphanumeric() {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("_{b:02x}"));
        }
    }
    out
}

/// MPRIS positions are microseconds.
pub fn ms_to_us(ms: i64) -> i64 {
    ms.max(0).saturating_mul(1000)
}

/// Seek target in ms from a slider fraction (`0.0..=1.0`) of the known duration.
pub fn seek_target_ms(fraction: f32, duration_ms: i64) -> i64 {
    let f = if fraction.is_nan() { 0.0 } else { f64::from(fraction).clamp(0.0, 1.0) };
    ((duration_ms.max(0) as f64) * f).round() as i64
}

/// User-facing classification of a failed command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandError {
    /// No track / not logged in.
    Unavailable,
    QueueFull,
    Failed,
    Other,
}

impl CommandError {
    /// Classifies a D-Bus error name such as
    /// `io.github.jeansbitencourt.YtmRs.Error.QueueFull`.
    pub fn from_dbus_name(name: &str) -> Self {
        match name.strip_prefix("io.github.jeansbitencourt.YtmRs.Error.") {
            Some("Unavailable") => Self::Unavailable,
            Some("QueueFull") => Self::QueueFull,
            Some("Failed") => Self::Failed,
            _ => Self::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_track_path() {
        assert_eq!(
            mpris_track_path("dQw4w9WgXcQ"),
            "/io/github/jeansbitencourt/YtmRs/track/dQw4w9WgXcQ"
        );
        assert_eq!(
            mpris_track_path("a_b-c"),
            "/io/github/jeansbitencourt/YtmRs/track/a_5fb_2dc"
        );
        assert_eq!(mpris_track_path(""), "/io/github/jeansbitencourt/YtmRs/track/");
        // Non-ASCII is encoded per byte.
        assert_eq!(
            mpris_track_path("é"),
            "/io/github/jeansbitencourt/YtmRs/track/_c3_a9"
        );
    }

    #[test]
    fn unit_conversions() {
        assert_eq!(ms_to_us(1500), 1_500_000);
        assert_eq!(ms_to_us(-1), 0);
        assert_eq!(ms_to_us(i64::MAX), i64::MAX);
        assert_eq!(seek_target_ms(0.5, 200_000), 100_000);
        assert_eq!(seek_target_ms(2.0, 200_000), 200_000);
        assert_eq!(seek_target_ms(-1.0, 200_000), 0);
        assert_eq!(seek_target_ms(f32::NAN, 200_000), 0);
    }

    #[test]
    fn classifies_errors() {
        use CommandError::*;
        let p = "io.github.jeansbitencourt.YtmRs.Error.";
        assert_eq!(CommandError::from_dbus_name(&format!("{p}Unavailable")), Unavailable);
        assert_eq!(CommandError::from_dbus_name(&format!("{p}QueueFull")), QueueFull);
        assert_eq!(CommandError::from_dbus_name(&format!("{p}Failed")), Failed);
        assert_eq!(
            CommandError::from_dbus_name("org.freedesktop.DBus.Error.InvalidArgs"),
            Other
        );
        assert_eq!(CommandError::from_dbus_name(""), Other);
    }
}
