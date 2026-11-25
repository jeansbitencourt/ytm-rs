//! The public player snapshot shared by every D-Bus client.
//!
//! The daemon feeds a light [`SnapshotInput`] (no queue clone, no tokens). A [`Tracker`] turns it
//! into versioned [`PublicSnapshot`]s: it bumps the revision only on *effective* changes (never for
//! plain position drift, which clients interpolate), detects seeks, and sanitises every string.

use crate::audio::PlaybackStatus;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::zvariant::{OwnedValue, Value};

pub const SCHEMA_VERSION: u32 = 1;
const MAX_TEXT_CHARS: usize = 300;
const MAX_ERROR_CHARS: usize = 200;
const MAX_URL_BYTES: usize = 2048;
/// A position that differs from the interpolated one by more than this is a seek / jump.
const SEEK_TOLERANCE_MS: i64 = 1500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackInfo {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: Option<String>,
    pub duration_ms: Option<i64>,
}

/// What the daemon knows, reduced to what clients may see.
#[derive(Debug, Clone, PartialEq)]
pub struct SnapshotInput {
    pub status: PlaybackStatus,
    pub error_message: Option<String>,
    pub video_error_message: Option<String>,
    pub track: Option<TrackInfo>,
    pub position_ms: i64,
    pub volume_percent: u8,
    pub liked: bool,
    pub tui_open: bool,
    pub can_next: bool,
}

impl Default for SnapshotInput {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            error_message: None,
            video_error_message: None,
            track: None,
            position_ms: 0,
            volume_percent: 75,
            liked: false,
            tui_open: false,
            can_next: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LikedState {
    Unknown,
    Unavailable,
    Liked,
    NotLiked,
}

impl LikedState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Unavailable => "unavailable",
            Self::Liked => "liked",
            Self::NotLiked => "not_liked",
        }
    }
}

pub fn status_name(status: PlaybackStatus) -> &'static str {
    match status {
        PlaybackStatus::Stopped => "stopped",
        PlaybackStatus::Buffering => "buffering",
        PlaybackStatus::Playing => "playing",
        PlaybackStatus::Paused => "paused",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublicSnapshot {
    pub revision: u64,
    pub status: PlaybackStatus,
    pub track: Option<TrackInfo>,
    pub position_ms: i64,
    pub volume_percent: u8,
    pub liked: LikedState,
    pub tui_open: bool,
    pub can_next: bool,
    pub capabilities: Vec<&'static str>,
    pub error_code: Option<&'static str>,
    pub error_message: Option<String>,
}

impl PublicSnapshot {
    /// Snapshot of an idle daemon with nothing loaded (used before the first update).
    pub fn empty() -> Self {
        Self::from_input(&SnapshotInput::default(), 0)
    }

    fn from_input(input: &SnapshotInput, revision: u64) -> Self {
        let track = input.track.as_ref().map(sanitize_track);
        let has_track = track.is_some();
        let (error_code, error_message) = match (&input.error_message, &input.video_error_message) {
            (Some(message), _) => (Some("playback_error"), Some(sanitize_error(message))),
            (None, Some(message)) => (Some("video_error"), Some(sanitize_error(message))),
            (None, None) => (None, None),
        };
        let mut capabilities = vec!["volume", "open_tui"];
        if has_track {
            capabilities.extend(["play_pause", "stop", "previous", "like"]);
            if input.can_next {
                capabilities.push("next");
            }
            if track
                .as_ref()
                .is_some_and(|track| track.duration_ms.is_some())
            {
                capabilities.push("seek");
            }
        }
        capabilities.sort_unstable();
        Self {
            revision,
            status: input.status,
            liked: if has_track {
                if input.liked {
                    LikedState::Liked
                } else {
                    LikedState::NotLiked
                }
            } else {
                LikedState::Unavailable
            },
            track,
            position_ms: input.position_ms.max(0),
            volume_percent: input.volume_percent.min(100),
            tui_open: input.tui_open,
            can_next: input.can_next,
            capabilities,
            error_code,
            error_message,
        }
    }

    /// Fields that decide whether a new revision is published (everything but the position).
    fn same_public_state(&self, other: &Self) -> bool {
        self.status == other.status
            && self.track == other.track
            && self.volume_percent == other.volume_percent
            && self.liked == other.liked
            && self.tui_open == other.tui_open
            && self.can_next == other.can_next
            && self.error_code == other.error_code
            && self.error_message == other.error_message
    }

    pub fn has_capability(&self, name: &str) -> bool {
        self.capabilities.contains(&name)
    }

    /// `CurrentTrack`: only the track fields (empty without a track).
    pub fn track_dict(&self) -> HashMap<String, OwnedValue> {
        let mut dict = HashMap::new();
        if let Some(track) = &self.track {
            dict.insert("track_id".into(), owned(track.video_id.clone()));
            dict.insert("title".into(), owned(track.title.clone()));
            dict.insert("artist".into(), owned(track.artist.clone()));
            if !track.album.is_empty() {
                dict.insert("album".into(), owned(track.album.clone()));
            }
            if let Some(url) = &track.cover_url {
                dict.insert("cover_url".into(), owned(url.clone()));
            }
            if let Some(duration) = track.duration_ms {
                dict.insert("duration_ms".into(), owned(duration));
            }
        }
        dict
    }

    /// The full `a{sv}` snapshot of the private API.
    pub fn to_dict(&self) -> HashMap<String, OwnedValue> {
        let mut dict = self.track_dict();
        dict.insert("schema_version".into(), owned(SCHEMA_VERSION));
        dict.insert("revision".into(), owned(self.revision));
        dict.insert("status".into(), owned(status_name(self.status).to_string()));
        dict.insert("position_ms".into(), owned(self.position_ms));
        dict.insert(
            "volume_percent".into(),
            owned(u32::from(self.volume_percent)),
        );
        dict.insert("liked".into(), owned(self.liked.as_str().to_string()));
        dict.insert("tui_open".into(), owned(self.tui_open));
        dict.insert(
            "capabilities".into(),
            owned(
                self.capabilities
                    .iter()
                    .map(|capability| capability.to_string())
                    .collect::<Vec<String>>(),
            ),
        );
        if let Some(code) = self.error_code {
            dict.insert("error_code".into(), owned(code.to_string()));
        }
        if let Some(message) = &self.error_message {
            dict.insert("error_message".into(), owned(message.clone()));
        }
        dict
    }
}

fn owned<'a, T: Into<Value<'a>>>(value: T) -> OwnedValue {
    OwnedValue::try_from(value.into()).expect("plain values carry no file descriptors")
}

/// Result of feeding a new input to the [`Tracker`].
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    /// Present when the public state changed (new revision).
    pub changed: Option<PublicSnapshot>,
    /// Present when the position jumped inside the same track: position in microseconds.
    pub seeked_us: Option<i64>,
}

pub struct Tracker {
    published: Option<PublicSnapshot>,
    revision: u64,
    position_ms: i64,
    anchor: Instant,
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}

impl Tracker {
    pub fn new() -> Self {
        Self {
            published: None,
            revision: 0,
            position_ms: 0,
            anchor: Instant::now(),
        }
    }

    fn expected_position(&self, now: Instant) -> i64 {
        let playing = self
            .published
            .as_ref()
            .is_some_and(|snapshot| snapshot.status == PlaybackStatus::Playing);
        let elapsed = if playing {
            now.saturating_duration_since(self.anchor)
        } else {
            Duration::ZERO
        };
        let expected = self.position_ms + elapsed.as_millis() as i64;
        match self
            .published
            .as_ref()
            .and_then(|s| s.track.as_ref()?.duration_ms)
        {
            Some(duration) => expected.min(duration),
            None => expected,
        }
    }

    pub fn update(&mut self, input: &SnapshotInput, now: Instant) -> Update {
        let candidate = PublicSnapshot::from_input(input, self.revision + 1);

        let seeked_us = match &self.published {
            Some(previous)
                if previous.track.is_some()
                    && previous.track.as_ref().map(|t| &t.video_id)
                        == candidate.track.as_ref().map(|t| &t.video_id)
                    && candidate.status != PlaybackStatus::Buffering
                    && (candidate.position_ms - self.expected_position(now)).abs()
                        > SEEK_TOLERANCE_MS =>
            {
                Some(candidate.position_ms * 1000)
            }
            _ => None,
        };

        let changed = match &self.published {
            Some(previous) if previous.same_public_state(&candidate) && seeked_us.is_none() => None,
            _ => {
                self.revision += 1;
                self.published = Some(candidate.clone());
                Some(candidate)
            }
        };
        // Always re-anchor interpolation on the freshest sample.
        self.position_ms = input.position_ms.max(0);
        self.anchor = now;
        Update { changed, seeked_us }
    }

    /// The current snapshot with the position interpolated to `now`. `None` before the first update.
    pub fn snapshot_now(&self, now: Instant) -> Option<PublicSnapshot> {
        let mut snapshot = self.published.clone()?;
        snapshot.position_ms = self.expected_position(now);
        Some(snapshot)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
}

fn clean(text: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max_chars * 4));
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' || ch == '\t' {
            out.push(' ');
        } else if !ch.is_control() && !is_bidi_control(ch) {
            out.push(ch);
        }
    }
    let trimmed = out.trim();
    if trimmed.chars().count() > max_chars {
        let mut shortened: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        shortened.push('…');
        shortened
    } else {
        trimmed.to_string()
    }
}

/// Bidirectional override/isolate characters can visually reorder text in a panel (spoofing).
fn is_bidi_control(ch: char) -> bool {
    matches!(ch, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Only plain `https://` URLs of reasonable size and without whitespace/control characters.
pub fn sanitize_cover_url(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url.strip_prefix("https://")?;
    if rest.is_empty()
        || url.len() > MAX_URL_BYTES
        || url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return None;
    }
    Some(url.to_string())
}

fn sanitize_track(track: &TrackInfo) -> TrackInfo {
    TrackInfo {
        video_id: track.video_id.clone(),
        title: clean(&track.title, MAX_TEXT_CHARS),
        artist: clean(&track.artist, MAX_TEXT_CHARS),
        album: clean(&track.album, MAX_TEXT_CHARS),
        cover_url: track.cover_url.as_deref().and_then(sanitize_cover_url),
        duration_ms: track.duration_ms.filter(|duration| *duration > 0),
    }
}

/// Error text safe to show to any local client: no control characters, no URLs (signed stream URLs
/// carry credentials in their query string), no long opaque tokens, bounded length.
pub fn sanitize_error(message: &str) -> String {
    let cleaned = clean(message, 4096);
    let redacted: Vec<String> = cleaned
        .split(' ')
        .map(|word| {
            let lower = word.to_ascii_lowercase();
            let bare = lower.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if lower.contains("http://") || lower.contains("https://") || bare.starts_with("www.") {
                "[url]".to_string()
            } else if word.len() >= 24
                && word
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._~+/=-%".contains(&b))
            {
                "[redacted]".to_string()
            } else {
                word.to_string()
            }
        })
        .collect();
    clean(&redacted.join(" "), MAX_ERROR_CHARS)
}

/// MPRIS `TrackId` object path for a video id. Object path elements only allow `[A-Za-z0-9_]`, so
/// every other byte is `_xx` (lowercase hex); `_` is therefore `_5f`.
pub fn track_object_path(video_id: &str) -> String {
    let mut path = String::from("/io/github/jeansbitencourt/YtmRs/track/");
    if video_id.is_empty() {
        path.push_str("_00");
        return path;
    }
    for byte in video_id.bytes() {
        if byte.is_ascii_alphanumeric() {
            path.push(byte as char);
        } else {
            path.push_str(&format!("_{byte:02x}"));
        }
    }
    path
}

pub const NO_TRACK_PATH: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> TrackInfo {
        TrackInfo {
            video_id: id.to_string(),
            title: "Title".to_string(),
            artist: "Artist".to_string(),
            album: "Album".to_string(),
            cover_url: Some("https://lh3.googleusercontent.com/x".to_string()),
            duration_ms: Some(200_000),
        }
    }

    fn playing(id: &str, position_ms: i64) -> SnapshotInput {
        SnapshotInput {
            status: PlaybackStatus::Playing,
            track: Some(track(id)),
            position_ms,
            can_next: true,
            ..Default::default()
        }
    }

    #[test]
    fn first_update_publishes_revision_one() {
        let mut tracker = Tracker::new();
        let update = tracker.update(&SnapshotInput::default(), Instant::now());
        assert_eq!(update.changed.unwrap().revision, 1);
        assert_eq!(tracker.revision(), 1);
        assert!(update.seeked_us.is_none());
    }

    #[test]
    fn position_drift_never_bumps_the_revision() {
        let mut tracker = Tracker::new();
        let t0 = Instant::now();
        assert!(tracker.update(&playing("abc", 1_000), t0).changed.is_some());
        for step in 1..=5 {
            let now = t0 + Duration::from_secs(step);
            let update = tracker.update(&playing("abc", 1_000 + step as i64 * 1_000), now);
            assert!(update.changed.is_none(), "step {step} must not publish");
            assert!(update.seeked_us.is_none());
        }
        assert_eq!(tracker.revision(), 1);
    }

    #[test]
    fn effective_changes_bump_the_revision_once_each() {
        let mut tracker = Tracker::new();
        let t0 = Instant::now();
        tracker.update(&playing("abc", 0), t0);

        let mut paused = playing("abc", 0);
        paused.status = PlaybackStatus::Paused;
        assert_eq!(tracker.update(&paused, t0).changed.unwrap().revision, 2);
        assert!(
            tracker.update(&paused, t0).changed.is_none(),
            "same state, no new revision"
        );

        let mut louder = paused.clone();
        louder.volume_percent = 90;
        assert_eq!(tracker.update(&louder, t0).changed.unwrap().revision, 3);

        assert_eq!(
            tracker
                .update(&playing("other", 0), t0)
                .changed
                .unwrap()
                .revision,
            4
        );
    }

    #[test]
    fn seek_inside_the_same_track_is_detected_but_natural_progress_is_not() {
        let mut tracker = Tracker::new();
        let t0 = Instant::now();
        tracker.update(&playing("abc", 10_000), t0);

        let natural = tracker.update(&playing("abc", 12_000), t0 + Duration::from_secs(2));
        assert!(natural.seeked_us.is_none());

        let jump = tracker.update(&playing("abc", 90_000), t0 + Duration::from_secs(3));
        assert_eq!(jump.seeked_us, Some(90_000_000));
        assert!(jump.changed.is_some(), "a seek is an effective change");

        let after = tracker.update(&playing("abc", 91_000), t0 + Duration::from_secs(4));
        assert!(after.seeked_us.is_none(), "re-anchored after the jump");
    }

    #[test]
    fn track_change_resets_position_without_a_seeked_signal() {
        let mut tracker = Tracker::new();
        let t0 = Instant::now();
        tracker.update(&playing("abc", 150_000), t0);
        let update = tracker.update(&playing("next", 0), t0 + Duration::from_secs(1));
        assert!(update.seeked_us.is_none());
        assert!(update.changed.is_some());
    }

    #[test]
    fn interpolation_only_runs_while_playing_and_is_clamped_to_the_duration() {
        let mut tracker = Tracker::new();
        let t0 = Instant::now();
        tracker.update(&playing("abc", 10_000), t0);
        let snap = tracker.snapshot_now(t0 + Duration::from_secs(5)).unwrap();
        assert_eq!(snap.position_ms, 15_000);

        let clamped = tracker
            .snapshot_now(t0 + Duration::from_secs(10_000))
            .unwrap();
        assert_eq!(clamped.position_ms, 200_000);

        let mut paused = playing("abc", 10_000);
        paused.status = PlaybackStatus::Paused;
        tracker.update(&paused, t0);
        let snap = tracker.snapshot_now(t0 + Duration::from_secs(5)).unwrap();
        assert_eq!(snap.position_ms, 10_000);
    }

    #[test]
    fn dict_omits_absent_optionals_and_uses_documented_keys() {
        let mut tracker = Tracker::new();
        let update = tracker.update(&SnapshotInput::default(), Instant::now());
        let dict = update.changed.unwrap().to_dict();
        for key in [
            "schema_version",
            "revision",
            "status",
            "position_ms",
            "volume_percent",
            "liked",
            "tui_open",
            "capabilities",
        ] {
            assert!(dict.contains_key(key), "missing {key}");
        }
        for key in [
            "track_id",
            "title",
            "artist",
            "cover_url",
            "duration_ms",
            "error_code",
            "error_message",
        ] {
            assert!(
                !dict.contains_key(key),
                "{key} must be absent without track/error"
            );
        }
        assert_eq!(
            String::try_from(dict["liked"].try_clone().unwrap()).unwrap(),
            "unavailable"
        );
        assert_eq!(
            String::try_from(dict["status"].try_clone().unwrap()).unwrap(),
            "stopped"
        );
    }

    #[test]
    fn capabilities_only_announce_what_works() {
        let none = PublicSnapshot::from_input(&SnapshotInput::default(), 1);
        assert_eq!(none.capabilities, ["open_tui", "volume"]);

        let mut input = playing("abc", 0);
        let full = PublicSnapshot::from_input(&input, 1);
        for cap in [
            "play_pause",
            "stop",
            "previous",
            "like",
            "next",
            "seek",
            "volume",
            "open_tui",
        ] {
            assert!(full.has_capability(cap), "missing {cap}");
        }

        input.can_next = false;
        input.track.as_mut().unwrap().duration_ms = None;
        let limited = PublicSnapshot::from_input(&input, 1);
        assert!(!limited.has_capability("next"));
        assert!(!limited.has_capability("seek"));
    }

    #[test]
    fn text_is_cleaned_and_truncated() {
        let mut input = playing("abc", 0);
        let track = input.track.as_mut().unwrap();
        track.title = format!("Line1\nLine2\u{0007}\t{}", "x".repeat(1000));
        track.artist = "\u{202e}evil".to_string();
        let snapshot = PublicSnapshot::from_input(&input, 1);
        assert_eq!(snapshot.track.as_ref().unwrap().artist, "evil");
        let title = snapshot.track.unwrap().title;
        assert!(!title.contains('\n') && !title.contains('\u{7}'));
        assert!(title.starts_with("Line1 Line2 "));
        assert_eq!(title.chars().count(), 300);
        assert!(title.ends_with('…'));
    }

    #[test]
    fn markup_and_unicode_pass_through_as_plain_text() {
        let mut input = playing("abc", 0);
        input.track.as_mut().unwrap().title = "<b>Ação</b> & 日本語 🎵".to_string();
        let title = PublicSnapshot::from_input(&input, 1).track.unwrap().title;
        assert_eq!(title, "<b>Ação</b> & 日本語 🎵");
    }

    #[test]
    fn cover_urls_must_be_plain_https() {
        assert!(sanitize_cover_url("https://i.ytimg.com/vi/x/hq.jpg").is_some());
        assert!(sanitize_cover_url("http://i.ytimg.com/x").is_none());
        assert!(sanitize_cover_url("file:///etc/passwd").is_none());
        assert!(sanitize_cover_url("javascript:alert(1)").is_none());
        assert!(sanitize_cover_url("https://").is_none());
        assert!(sanitize_cover_url("https://a b").is_none());
        assert!(sanitize_cover_url("https://a/\nb").is_none());
        assert!(sanitize_cover_url(&format!("https://a/{}", "x".repeat(3000))).is_none());
        assert!(sanitize_cover_url("").is_none());
    }

    #[test]
    fn error_messages_never_leak_urls_or_tokens() {
        let message = "ERROR: unable to download https://rr1---sn-x.googlevideo.com/videoplayback?sig=SECRET&key=abc \
                       token ya29.a0AfH6SMBxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx failed\nline2";
        let out = sanitize_error(message);
        assert!(!out.contains("googlevideo"), "{out}");
        assert!(!out.contains("SECRET"), "{out}");
        assert!(!out.contains("ya29"), "{out}");
        assert!(out.contains("[url]") && out.contains("[redacted]"), "{out}");
        assert!(!out.contains('\n'));
        assert!(out.chars().count() <= 200);
        assert_eq!(sanitize_error("Sign in required"), "Sign in required");
    }

    #[test]
    fn errors_map_to_codes() {
        let mut input = playing("abc", 0);
        input.error_message = Some("boom".into());
        let snap = PublicSnapshot::from_input(&input, 1);
        assert_eq!(snap.error_code, Some("playback_error"));
        input.error_message = None;
        input.video_error_message = Some("no video".into());
        assert_eq!(
            PublicSnapshot::from_input(&input, 1).error_code,
            Some("video_error")
        );
    }

    #[test]
    fn object_paths_are_valid_for_any_video_id() {
        assert_eq!(
            track_object_path("dQw4w9WgXcQ"),
            "/io/github/jeansbitencourt/YtmRs/track/dQw4w9WgXcQ"
        );
        assert_eq!(
            track_object_path("a-b_c"),
            "/io/github/jeansbitencourt/YtmRs/track/a_2db_5fc"
        );
        let hostile = track_object_path("../../x/\u{0}é");
        assert!(
            zbus::zvariant::ObjectPath::try_from(hostile.as_str()).is_ok(),
            "{hostile}"
        );
        assert!(zbus::zvariant::ObjectPath::try_from(track_object_path("").as_str()).is_ok());
    }

    #[test]
    fn volume_is_clamped() {
        let mut input = playing("abc", 0);
        input.volume_percent = 250;
        assert_eq!(PublicSnapshot::from_input(&input, 1).volume_percent, 100);
    }
}
