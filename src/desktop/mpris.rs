//! MPRIS2 interfaces (`org.mpris.MediaPlayer2` and `.Player`).
//!
//! Only real capabilities are announced; see `docs/desktop/dbus-api.md` for the mapping.

use super::dbus::{Shared, YtmError};
use super::snapshot::{track_object_path, NO_TRACK_PATH};
use crate::audio::{DaemonCommand, PlaybackStatus};
use std::collections::HashMap;
use std::sync::Arc;
use zbus::interface;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

/// MPRIS has no buffering state: report `Stopped` until MPV confirms playback.
pub fn mpris_status(status: PlaybackStatus) -> &'static str {
    match status {
        PlaybackStatus::Playing => "Playing",
        PlaybackStatus::Paused => "Paused",
        PlaybackStatus::Stopped | PlaybackStatus::Buffering => "Stopped",
    }
}

pub struct MprisRoot {
    pub(super) shared: Arc<Shared>,
}

#[interface(name = "org.mpris.MediaPlayer2")]
impl MprisRoot {
    /// Asks the desktop layer to open or focus the TUI.
    async fn raise(&self) {
        self.shared.raise();
    }

    /// Quitting the daemon from a media widget is deliberately unsupported (`CanQuit` = false).
    async fn quit(&self) {}

    #[zbus(property)]
    async fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property)]
    async fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    async fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    async fn identity(&self) -> &str {
        "YTM-RS"
    }

    #[zbus(property)]
    async fn desktop_entry(&self) -> &str {
        "ytm-rs"
    }

    #[zbus(property)]
    async fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    async fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

pub struct MprisPlayer {
    pub(super) shared: Arc<Shared>,
}

fn value<'a, T: Into<Value<'a>>>(value: T) -> OwnedValue {
    OwnedValue::try_from(value.into()).expect("plain values carry no file descriptors")
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl MprisPlayer {
    async fn next(&self) -> Result<(), YtmError> {
        if self.shared.current().can_next {
            self.shared.send(DaemonCommand::Next)?;
        }
        Ok(())
    }

    async fn previous(&self) -> Result<(), YtmError> {
        if self.shared.current().track.is_some() {
            self.shared.send(DaemonCommand::Prev)?;
        }
        Ok(())
    }

    async fn pause(&self) -> Result<(), YtmError> {
        self.shared.send(DaemonCommand::Pause)
    }

    async fn play_pause(&self) -> Result<(), YtmError> {
        self.shared.send(DaemonCommand::Toggle)
    }

    async fn stop(&self) -> Result<(), YtmError> {
        self.shared.send(DaemonCommand::Stop)
    }

    async fn play(&self) -> Result<(), YtmError> {
        self.shared.send(DaemonCommand::Play)
    }

    /// Relative seek in microseconds. Past the end behaves like `Next`; before the start clamps to 0.
    async fn seek(&self, offset_us: i64) -> Result<(), YtmError> {
        let snapshot = self.shared.current();
        let Some(duration_ms) = snapshot.track.as_ref().and_then(|track| track.duration_ms) else {
            return Ok(());
        };
        if !snapshot.has_capability("seek") {
            return Ok(());
        }
        let target_ms = snapshot.position_ms.saturating_add(offset_us / 1000);
        if target_ms >= duration_ms {
            if snapshot.can_next {
                self.shared.send(DaemonCommand::Next)?;
            }
            return Ok(());
        }
        self.shared
            .send(DaemonCommand::SeekTo(target_ms.max(0) as f64 / 1000.0))
    }

    /// Absolute position in microseconds for the *current* track only.
    async fn set_position(
        &self,
        track_id: ObjectPath<'_>,
        position_us: i64,
    ) -> Result<(), YtmError> {
        let snapshot = self.shared.current();
        let Some(track) = snapshot.track.as_ref() else {
            return Ok(());
        };
        let Some(duration_ms) = track.duration_ms else {
            return Ok(());
        };
        if track_id.as_str() != track_object_path(&track.video_id) {
            return Ok(());
        }
        if position_us < 0 || position_us / 1000 > duration_ms {
            return Ok(());
        }
        self.shared
            .send(DaemonCommand::SeekTo(position_us as f64 / 1_000_000.0))
    }

    #[zbus(signal)]
    pub async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    async fn playback_status(&self) -> &'static str {
        mpris_status(self.shared.current().status)
    }

    #[zbus(property(emits_changed_signal = "false"))]
    async fn position(&self) -> i64 {
        self.shared.current().position_ms.saturating_mul(1000)
    }

    #[zbus(property)]
    async fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    async fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    async fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    async fn volume(&self) -> f64 {
        f64::from(self.shared.current().volume_percent) / 100.0
    }

    #[zbus(property)]
    async fn set_volume(&self, volume: f64) -> zbus::Result<()> {
        let percent = if volume.is_nan() {
            return Ok(());
        } else {
            (volume.clamp(0.0, 1.0) * 100.0).round() as u8
        };
        self.shared
            .send(DaemonCommand::SetVolume(percent))
            .map_err(|error| zbus::Error::from(zbus::fdo::Error::Failed(format!("{error:?}"))))
    }

    #[zbus(property)]
    async fn metadata(&self) -> HashMap<String, OwnedValue> {
        let snapshot = self.shared.current();
        let mut metadata = HashMap::new();
        match &snapshot.track {
            Some(track) => {
                let path = ObjectPath::try_from(track_object_path(&track.video_id))
                    .expect("track_object_path always yields a valid path");
                metadata.insert("mpris:trackid".to_string(), value(path));
                metadata.insert("xesam:title".to_string(), value(track.title.clone()));
                metadata.insert(
                    "xesam:artist".to_string(),
                    value(vec![track.artist.clone()]),
                );
                if !track.album.is_empty() {
                    metadata.insert("xesam:album".to_string(), value(track.album.clone()));
                }
                if let Some(duration_ms) = track.duration_ms {
                    metadata.insert(
                        "mpris:length".to_string(),
                        value(duration_ms.saturating_mul(1000)),
                    );
                }
                if let Some(url) = &track.cover_url {
                    metadata.insert("mpris:artUrl".to_string(), value(url.clone()));
                }
            }
            None => {
                let path = ObjectPath::try_from(NO_TRACK_PATH).expect("static path is valid");
                metadata.insert("mpris:trackid".to_string(), value(path));
            }
        }
        metadata
    }

    #[zbus(property)]
    async fn can_go_next(&self) -> bool {
        self.shared.current().can_next
    }

    #[zbus(property)]
    async fn can_go_previous(&self) -> bool {
        self.shared.current().track.is_some()
    }

    #[zbus(property)]
    async fn can_play(&self) -> bool {
        self.shared.current().track.is_some()
    }

    #[zbus(property)]
    async fn can_pause(&self) -> bool {
        self.shared.current().track.is_some()
    }

    #[zbus(property)]
    async fn can_seek(&self) -> bool {
        self.shared.current().has_capability("seek")
    }

    #[zbus(property)]
    async fn can_control(&self) -> bool {
        true
    }
}
