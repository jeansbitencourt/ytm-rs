//! Typed snapshot of the daemon state, parsed from the D-Bus `a{sv}` dictionary.
//!
//! Optional values have no null on D-Bus: absent key == `None`. All strings are
//! untrusted and are sanitised/truncated here, once, at the trust boundary.

use std::collections::HashMap;
use std::net::IpAddr;

use zvariant::{OwnedValue, Value};

use crate::SUPPORTED_SCHEMA_VERSION;

pub const MAX_TITLE_CHARS: usize = 120;
pub const MAX_ARTIST_CHARS: usize = 100;
pub const MAX_ALBUM_CHARS: usize = 100;
pub const MAX_ERROR_CHARS: usize = 200;
pub const MAX_COVER_URL_BYTES: usize = 512;
pub const MAX_TRACK_ID_BYTES: usize = 64;

/// Playback status as sent by the daemon (`offline` is never sent; clients infer it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Buffering,
    Playing,
    Paused,
}

/// Like state of the current track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Liked {
    Unknown,
    /// No track or no library login.
    Unavailable,
    Liked,
    NotLiked,
}

/// Optional features advertised by the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    PlayPause,
    Next,
    Previous,
    Stop,
    Seek,
    Volume,
    Like,
    OpenTui,
}

impl Capability {
    fn from_wire(s: &str) -> Option<Self> {
        Some(match s {
            "play_pause" => Self::PlayPause,
            "next" => Self::Next,
            "previous" => Self::Previous,
            "stop" => Self::Stop,
            "seek" => Self::Seek,
            "volume" => Self::Volume,
            "like" => Self::Like,
            "open_tui" => Self::OpenTui,
            _ => return None, // additive changes: ignore unknown capabilities
        })
    }

    const fn bit(self) -> u16 {
        1 << (self as u16)
    }
}

/// Small set of [`Capability`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities(u16);

impl Capabilities {
    pub fn contains(self, cap: Capability) -> bool {
        self.0 & cap.bit() != 0
    }

    pub fn insert(&mut self, cap: Capability) {
        self.0 |= cap.bit();
    }
}

/// Error reported by the daemon (code from the contract; unknown codes are kept generic).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    PlaybackError,
    VideoError,
    Other,
}

/// A validated snapshot (interface version 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub revision: u64,
    pub status: Status,
    pub track_id: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Always an `https://` URL that passed [`validate_cover_url`].
    pub cover_url: Option<String>,
    /// Position at the instant of the snapshot (>= 0).
    pub position_ms: i64,
    /// `None` when unknown (never zero or negative).
    pub duration_ms: Option<i64>,
    /// `0..=100`.
    pub volume_percent: u32,
    pub liked: Liked,
    pub tui_open: bool,
    pub capabilities: Capabilities,
    pub error_code: Option<ErrorCode>,
    /// Sanitised again on our side; at most [`MAX_ERROR_CHARS`] chars.
    pub error_message: Option<String>,
}

impl Snapshot {
    pub fn has_track(&self) -> bool {
        self.track_id.is_some() || self.title.is_some()
    }

    pub fn has_error(&self) -> bool {
        self.error_code.is_some() || self.error_message.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// `schema_version` missing or not `u`.
    MissingSchemaVersion,
    /// A newer, incompatible schema.
    UnsupportedSchema(u32),
    /// `revision` missing or not `t`.
    MissingRevision,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingSchemaVersion => write!(f, "snapshot has no schema_version"),
            Self::UnsupportedSchema(v) => write!(f, "unsupported snapshot schema version {v}"),
            Self::MissingRevision => write!(f, "snapshot has no revision"),
        }
    }
}

impl std::error::Error for ParseError {}

fn as_i64(v: &Value<'_>) -> Option<i64> {
    match v {
        Value::I64(x) => Some(*x),
        Value::I32(x) => Some(i64::from(*x)),
        Value::I16(x) => Some(i64::from(*x)),
        Value::U32(x) => Some(i64::from(*x)),
        Value::U16(x) => Some(i64::from(*x)),
        Value::U8(x) => Some(i64::from(*x)),
        Value::U64(x) => Some(i64::try_from(*x).unwrap_or(i64::MAX)),
        _ => None,
    }
}

fn as_u64(v: &Value<'_>) -> Option<u64> {
    match v {
        Value::U64(x) => Some(*x),
        _ => as_i64(v).map(|x| u64::try_from(x.max(0)).unwrap_or(0)),
    }
}

fn as_str<'a>(v: &'a Value<'_>) -> Option<&'a str> {
    match v {
        Value::Str(s) => Some(s.as_str()),
        _ => None,
    }
}

/// Parses the daemon's snapshot dictionary. Never panics on malformed input.
pub fn parse_snapshot(map: &HashMap<String, OwnedValue>) -> Result<Snapshot, ParseError> {
    let get = |key: &str| map.get(key).map(|v| &**v);

    let schema = get("schema_version")
        .and_then(as_u64)
        .ok_or(ParseError::MissingSchemaVersion)?;
    if schema != u64::from(SUPPORTED_SCHEMA_VERSION) {
        return Err(ParseError::UnsupportedSchema(
            u32::try_from(schema).unwrap_or(u32::MAX),
        ));
    }
    // `revision` is a u64 ('t'); as_u64 also tolerates other integer widths.
    let revision = get("revision").and_then(as_u64).ok_or(ParseError::MissingRevision)?;

    let status = match get("status").and_then(as_str) {
        Some("playing") => Status::Playing,
        Some("paused") => Status::Paused,
        Some("buffering") => Status::Buffering,
        // "stopped", absent, or an unknown additive value.
        _ => Status::Stopped,
    };

    let text = |key: &str, max: usize| {
        get(key)
            .and_then(as_str)
            .map(|s| sanitize_text(s, max))
            .filter(|s| !s.is_empty())
    };

    let track_id = get("track_id")
        .and_then(as_str)
        .filter(|s| is_valid_track_id(s))
        .map(str::to_owned);

    let cover_url = get("cover_url")
        .and_then(as_str)
        .and_then(validate_cover_url);

    let position_ms = get("position_ms").and_then(as_i64).unwrap_or(0).max(0);
    let duration_ms = get("duration_ms").and_then(as_i64).filter(|d| *d > 0);

    let volume_percent = get("volume_percent")
        .and_then(as_i64)
        .map_or(0, clamp_volume);

    let liked = match get("liked").and_then(as_str) {
        Some("liked") => Liked::Liked,
        Some("not_liked") => Liked::NotLiked,
        Some("unavailable") => Liked::Unavailable,
        _ => Liked::Unknown,
    };

    let tui_open = matches!(get("tui_open"), Some(Value::Bool(true)));

    let mut capabilities = Capabilities::default();
    if let Some(Value::Array(arr)) = get("capabilities") {
        for item in arr.iter() {
            if let Some(cap) = as_str(item).and_then(Capability::from_wire) {
                capabilities.insert(cap);
            }
        }
    }

    let error_code = get("error_code").and_then(as_str).map(|c| match c {
        "playback_error" => ErrorCode::PlaybackError,
        "video_error" => ErrorCode::VideoError,
        _ => ErrorCode::Other,
    });
    let error_message = text("error_message", MAX_ERROR_CHARS);

    Ok(Snapshot {
        revision,
        status,
        track_id,
        title: text("title", MAX_TITLE_CHARS),
        artist: text("artist", MAX_ARTIST_CHARS),
        album: text("album", MAX_ALBUM_CHARS),
        cover_url,
        position_ms,
        duration_ms,
        volume_percent,
        liked,
        tui_open,
        capabilities,
        error_code,
        error_message,
    })
}

/// Clamps any integer to the `0..=100` volume range.
pub fn clamp_volume(v: i64) -> u32 {
    u32::try_from(v.clamp(0, 100)).unwrap_or(100)
}

/// Converts a slider value to a percent, clamped (NaN -> 0).
pub fn volume_from_slider(v: f32) -> u32 {
    if v.is_nan() {
        0
    } else {
        clamp_volume(v.round() as i64)
    }
}

fn is_bidi_or_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}' // zero width, LRM, RLM
        | '\u{202A}'..='\u{202E}' // bidi embedding/override
        | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{2069}' // bidi isolates
        | '\u{FEFF}'
    )
}

/// Makes untrusted text safe for single-line plain-text display:
/// control chars and bidi/invisible format chars are dropped or turned into spaces,
/// whitespace runs collapse, and the result is truncated to `max_chars` characters
/// (the last one becoming `…` when truncated). No markup is ever interpreted.
pub fn sanitize_text(input: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(input.len().min(max_chars * 4));
    let mut count = 0usize;
    let mut pending_space = false;
    let mut truncated = false;
    for c in input.chars() {
        if is_bidi_or_invisible(c) {
            continue;
        }
        if c.is_whitespace() || c.is_control() {
            pending_space = !out.is_empty();
            continue;
        }
        let needed = 1 + usize::from(pending_space);
        if count + needed > max_chars {
            truncated = true;
            break;
        }
        if pending_space {
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        out.push(c);
        count += 1;
    }
    if truncated && max_chars > 0 {
        // Make room for the ellipsis.
        while count >= max_chars {
            out.pop();
            count -= 1;
        }
        let trimmed = out.trim_end().len();
        out.truncate(trimmed);
        out.push('…');
    }
    out
}

fn is_valid_track_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_TRACK_ID_BYTES
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Accepts only `https://host[:port]/...` URLs without userinfo, with a DNS-name host
/// (IP literals and `localhost` are refused), no whitespace/control chars, and at most
/// [`MAX_COVER_URL_BYTES`] bytes. Returns the URL unchanged when valid.
pub fn validate_cover_url(url: &str) -> Option<String> {
    if url.is_empty() || url.len() > MAX_COVER_URL_BYTES {
        return None;
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || !c.is_ascii()) {
        return None;
    }
    let (scheme, rest) = url.split_at_checked(8)?;
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    // Strip an optional :port (IPv6 literals start with '[' and are rejected below).
    let host = match authority.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
        Some(_) => return None,
        None => authority,
    };
    if host.is_empty() || host.starts_with('[') || host.parse::<IpAddr>().is_ok() {
        return None;
    }
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || !lower.contains('.') {
        return None;
    }
    if !lower
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return None;
    }
    Some(url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ov(v: Value<'_>) -> OwnedValue {
        v.try_to_owned().unwrap()
    }

    fn base() -> HashMap<String, OwnedValue> {
        let mut m = HashMap::new();
        m.insert("schema_version".into(), ov(Value::U32(1)));
        m.insert("revision".into(), ov(Value::U64(7)));
        m.insert("status".into(), ov(Value::new("playing")));
        m
    }

    #[test]
    fn parses_minimal_snapshot_with_defaults() {
        let s = parse_snapshot(&base()).unwrap();
        assert_eq!(s.revision, 7);
        assert_eq!(s.status, Status::Playing);
        assert_eq!(s.title, None);
        assert_eq!(s.position_ms, 0);
        assert_eq!(s.duration_ms, None);
        assert_eq!(s.liked, Liked::Unknown);
        assert!(!s.tui_open);
        assert!(!s.has_track());
        assert!(!s.has_error());
    }

    #[test]
    fn parses_full_snapshot() {
        let mut m = base();
        m.insert("track_id".into(), ov(Value::new("dQw4w9WgXcQ")));
        m.insert("title".into(), ov(Value::new("Never Gonna Give You Up")));
        m.insert("artist".into(), ov(Value::new("Rick Astley")));
        m.insert("album".into(), ov(Value::new("Whenever You Need Somebody")));
        m.insert(
            "cover_url".into(),
            ov(Value::new("https://lh3.googleusercontent.com/abc=w544")),
        );
        m.insert("position_ms".into(), ov(Value::I64(12_000)));
        m.insert("duration_ms".into(), ov(Value::I64(212_000)));
        m.insert("volume_percent".into(), ov(Value::U32(80)));
        m.insert("liked".into(), ov(Value::new("liked")));
        m.insert("tui_open".into(), ov(Value::Bool(true)));
        m.insert(
            "capabilities".into(),
            ov(Value::new(vec!["play_pause", "seek", "like", "future_cap"])),
        );
        let s = parse_snapshot(&m).unwrap();
        assert_eq!(s.track_id.as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(s.artist.as_deref(), Some("Rick Astley"));
        assert_eq!(s.position_ms, 12_000);
        assert_eq!(s.duration_ms, Some(212_000));
        assert_eq!(s.volume_percent, 80);
        assert_eq!(s.liked, Liked::Liked);
        assert!(s.tui_open);
        assert!(s.capabilities.contains(Capability::Seek));
        assert!(s.capabilities.contains(Capability::Like));
        assert!(!s.capabilities.contains(Capability::Next));
        assert!(s.cover_url.is_some());
    }

    #[test]
    fn rejects_missing_or_future_schema_and_missing_revision() {
        let mut m = base();
        m.remove("schema_version");
        assert_eq!(parse_snapshot(&m), Err(ParseError::MissingSchemaVersion));
        let mut m = base();
        m.insert("schema_version".into(), ov(Value::U32(2)));
        assert_eq!(parse_snapshot(&m), Err(ParseError::UnsupportedSchema(2)));
        let mut m = base();
        m.remove("revision");
        assert_eq!(parse_snapshot(&m), Err(ParseError::MissingRevision));
        let mut m = base();
        m.insert("revision".into(), ov(Value::new("7")));
        assert_eq!(parse_snapshot(&m), Err(ParseError::MissingRevision));
    }

    #[test]
    fn wrong_types_degrade_to_defaults_without_panic() {
        let mut m = base();
        m.insert("title".into(), ov(Value::U32(3)));
        m.insert("position_ms".into(), ov(Value::new("nope")));
        m.insert("tui_open".into(), ov(Value::new("true")));
        m.insert("capabilities".into(), ov(Value::new("seek")));
        let s = parse_snapshot(&m).unwrap();
        assert_eq!(s.title, None);
        assert_eq!(s.position_ms, 0);
        assert!(!s.tui_open);
        assert!(!s.capabilities.contains(Capability::Seek));
    }

    #[test]
    fn unknown_status_and_liked_are_tolerated() {
        let mut m = base();
        m.insert("status".into(), ov(Value::new("rewinding")));
        m.insert("liked".into(), ov(Value::new("maybe")));
        let s = parse_snapshot(&m).unwrap();
        assert_eq!(s.status, Status::Stopped);
        assert_eq!(s.liked, Liked::Unknown);
    }

    #[test]
    fn negative_position_and_nonpositive_duration_are_normalised() {
        let mut m = base();
        m.insert("position_ms".into(), ov(Value::I64(-5)));
        m.insert("duration_ms".into(), ov(Value::I64(0)));
        let s = parse_snapshot(&m).unwrap();
        assert_eq!(s.position_ms, 0);
        assert_eq!(s.duration_ms, None);
    }

    #[test]
    fn volume_is_clamped() {
        assert_eq!(clamp_volume(-3), 0);
        assert_eq!(clamp_volume(55), 55);
        assert_eq!(clamp_volume(1000), 100);
        assert_eq!(volume_from_slider(f32::NAN), 0);
        assert_eq!(volume_from_slider(99.6), 100);
        assert_eq!(volume_from_slider(-4.0), 0);
        assert_eq!(volume_from_slider(250.0), 100);
        let mut m = base();
        m.insert("volume_percent".into(), ov(Value::U32(4_000_000)));
        assert_eq!(parse_snapshot(&m).unwrap().volume_percent, 100);
    }

    #[test]
    fn invalid_cover_and_track_id_are_dropped() {
        let mut m = base();
        m.insert("cover_url".into(), ov(Value::new("http://example.com/a.jpg")));
        m.insert("track_id".into(), ov(Value::new("../../etc passwd")));
        let s = parse_snapshot(&m).unwrap();
        assert_eq!(s.cover_url, None);
        assert_eq!(s.track_id, None);
    }

    #[test]
    fn text_is_sanitised_and_truncated() {
        let mut m = base();
        let long = "x".repeat(500);
        m.insert("title".into(), ov(Value::new(long)));
        m.insert("artist".into(), ov(Value::new("A\nB\u{202E}C\t\tD")));
        m.insert("album".into(), ov(Value::new("   \n  ")));
        m.insert("error_message".into(), ov(Value::new("boom\r\n\u{0007}")));
        let s = parse_snapshot(&m).unwrap();
        assert_eq!(s.title.as_ref().unwrap().chars().count(), MAX_TITLE_CHARS);
        assert!(s.title.as_ref().unwrap().ends_with('…'));
        assert_eq!(s.artist.as_deref(), Some("A BC D"));
        assert_eq!(s.album, None);
        assert_eq!(s.error_message.as_deref(), Some("boom"));
    }

    #[test]
    fn markup_is_kept_literally_as_plain_text() {
        let s = sanitize_text("<b>bold</b> & <a href=\"x\">y</a>", 100);
        assert_eq!(s, "<b>bold</b> & <a href=\"x\">y</a>");
    }

    #[test]
    fn sanitize_edge_cases() {
        assert_eq!(sanitize_text("", 10), "");
        assert_eq!(sanitize_text("abc", 0), "");
        assert_eq!(sanitize_text("abcdef", 3), "ab…");
        assert_eq!(sanitize_text("abc", 3), "abc");
        // Multi-byte chars are counted as characters, never split.
        assert_eq!(sanitize_text("ééééé", 3), "éé…");
        // Truncation never leaves a trailing space before the ellipsis.
        assert_eq!(sanitize_text("ab cdef", 4), "ab…");
    }

    #[test]
    fn cover_url_validation() {
        let ok = |u: &str| validate_cover_url(u).is_some();
        assert!(ok("https://i.ytimg.com/vi/abc/hqdefault.jpg"));
        assert!(ok("HTTPS://lh3.googleusercontent.com/a?b=c#d"));
        assert!(ok("https://example.com:8443/x"));
        assert!(!ok(""));
        assert!(!ok("http://i.ytimg.com/a.jpg"));
        assert!(!ok("file:///etc/passwd"));
        assert!(!ok("ftp://example.com/a"));
        assert!(!ok("//example.com/a"));
        assert!(!ok("https://"));
        assert!(!ok("https:///path"));
        assert!(!ok("https://user:pw@example.com/a"));
        assert!(!ok("https://127.0.0.1/a"));
        assert!(!ok("https://[::1]/a"));
        assert!(!ok("https://localhost/a"));
        assert!(!ok("https://intranet/a"));
        assert!(!ok("https://exa mple.com/a"));
        assert!(!ok("https://example.com/a\nb"));
        assert!(!ok("https://exämple.com/a"));
        assert!(!ok("https://example.com:abc/a"));
        assert!(!ok(&format!("https://example.com/{}", "a".repeat(600))));
    }
}
