//! Pure, graphics-free logic shared by YTM-RS desktop applets.
//!
//! Everything here is testable without libcosmic, a bus, or a display:
//!
//! * [`snapshot`] — typed snapshot parsed from the daemon's `a{sv}`, with validation
//!   (cover URL must be `https`, text truncation, volume clamp, ...).
//! * [`session`] — client state machine: stale-revision dropping, offline/connecting,
//!   monotonic progress interpolation only while playing.
//! * [`view`] — state -> icon/label mapping and time formatting.
//! * [`backoff`] — reconnect backoff (0.5 s -> 30 s).
//! * [`cover`] — bounded, URL-keyed cache with negative caching.
//! * [`mpris`] — MPRIS `TrackId` object-path encoding and D-Bus error classification.
//!
//! Contract: `docs/desktop/dbus-api.md` (interface version 1).

pub mod backoff;
pub mod cover;
pub mod mpris;
pub mod session;
pub mod snapshot;
pub mod view;

/// Well-known bus name of the private API.
pub const BUS_NAME: &str = "io.github.jeansbitencourt.YtmRs";
/// Object path of the private API.
pub const OBJECT_PATH: &str = "/io/github/jeansbitencourt/YtmRs";
/// Interface of the private API.
pub const INTERFACE: &str = "io.github.jeansbitencourt.YtmRs.Player1";
/// MPRIS well-known name.
pub const MPRIS_BUS_NAME: &str = "org.mpris.MediaPlayer2.ytmrs";
/// MPRIS object path.
pub const MPRIS_OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
/// Snapshot schema version understood by this crate.
pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;
