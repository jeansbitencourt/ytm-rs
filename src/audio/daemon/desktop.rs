//! Bridge between the audio daemon and the desktop layer (D-Bus / MPRIS).
//!
//! The daemon stays the single source of truth: this module only (a) publishes light snapshots of
//! its state for the D-Bus service and (b) executes the commands that service forwards.

use std::sync::Arc;
use tokio::sync::mpsc;
use tracing::{info, warn};

use super::super::mpv_ipc::MpvCommand;
use super::super::{DaemonCommand, PlaybackStatus, PlayerState};
use super::AudioDaemon;
use crate::desktop::dbus::{DbusService, Launcher, StartOptions};
use crate::desktop::launch::{open_tui, LaunchOptions};
use crate::desktop::snapshot::{sanitize_cover_url, SnapshotInput, TrackInfo};

/// Capacity of the queue between D-Bus clients and the daemon. A full queue is reported to the
/// caller as `QueueFull` instead of dropping the command.
const EXTERNAL_COMMAND_QUEUE: usize = 32;

pub(super) fn snapshot_input(state: &PlayerState, tui_open: bool) -> SnapshotInput {
    let track = state.current_track.as_ref().map(|track| {
        let duration_secs = if state.duration_secs > 0.0 {
            state.duration_secs
        } else {
            f64::from(track.duration_secs)
        };
        TrackInfo {
            video_id: track.video_id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            cover_url: sanitize_cover_url(&track.thumbnail_url),
            duration_ms: (duration_secs > 0.0).then(|| (duration_secs * 1000.0).round() as i64),
        }
    });
    SnapshotInput {
        status: state.status,
        error_message: state.error_message.clone(),
        video_error_message: state.video_error_message.clone(),
        track,
        position_ms: (state.position_secs.max(0.0) * 1000.0).round() as i64,
        volume_percent: state.volume,
        liked: state.is_liked,
        tui_open,
        can_next: state.queue_index + 1 < state.queue.len(),
    }
}

impl AudioDaemon {
    /// Starts the command executor and the D-Bus service. Failure to reach the session bus is
    /// non-fatal: it is logged and the daemon keeps working without D-Bus.
    pub(super) async fn start_desktop_integration(self: &Arc<Self>) {
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<DaemonCommand>(EXTERNAL_COMMAND_QUEUE);

        let executor = Arc::clone(self);
        tokio::spawn(async move {
            while let Some(command) = cmd_rx.recv().await {
                executor.execute_external_command(command).await;
            }
        });

        let config = self.config.clone();
        let launcher: Launcher = Arc::new(move || {
            let outcome = open_tui(&config, LaunchOptions::default());
            if outcome.is_failure() {
                Err(outcome
                    .message()
                    .unwrap_or_else(|| "launch failed".to_string()))
            } else {
                Ok(())
            }
        });

        let initial = self.snapshot_tx.borrow().clone();
        let daemon = Arc::clone(self);
        tokio::spawn(async move {
            let service = match DbusService::start(
                StartOptions::default(),
                initial,
                cmd_tx,
                launcher,
            )
            .await
            {
                Ok(service) => service,
                Err(error) => {
                    warn!(
                        "D-Bus unavailable ({error}); continuing without MPRIS and the private API"
                    );
                    return;
                }
            };
            info!("D-Bus service ready (MPRIS2 + io.github.jeansbitencourt.YtmRs)");
            let mut snapshots = daemon.snapshot_tx.subscribe();
            let mut shutdown = daemon.shutdown_tx.subscribe();
            loop {
                tokio::select! {
                    _ = shutdown.recv() => break,
                    changed = snapshots.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        let input = snapshots.borrow_and_update().clone();
                        service.publish(input).await;
                    }
                }
            }
        });
    }

    async fn execute_external_command(self: &Arc<Self>, command: DaemonCommand) {
        match command {
            DaemonCommand::Toggle => self.toggle().await,
            DaemonCommand::Play => {
                // A stopped player with a queued track starts it; a paused one resumes.
                if self.state.lock().await.status == PlaybackStatus::Stopped {
                    self.toggle().await;
                } else {
                    self.play().await;
                }
            }
            DaemonCommand::Pause => self.pause().await,
            DaemonCommand::Next => self.next_track().await,
            DaemonCommand::Prev => self.prev_track().await,
            DaemonCommand::Stop => self.stop().await,
            DaemonCommand::SeekTo(secs) => self.seek_to(secs).await,
            DaemonCommand::SetVolume(volume) => self.set_volume(volume).await,
            DaemonCommand::ToggleLike => self.toggle_like().await,
            other => warn!("Ignoring unsupported external command: {other:?}"),
        }
    }

    /// Absolute seek inside the current track. Ignored without a track or for invalid input.
    pub async fn seek_to(&self, secs: f64) {
        if !secs.is_finite() || secs < 0.0 {
            return;
        }
        let target = {
            let mut state = self.state.lock().await;
            if state.current_track.is_none() || state.status == PlaybackStatus::Stopped {
                return;
            }
            let duration = if state.duration_secs > 0.0 {
                state.duration_secs
            } else {
                state
                    .current_track
                    .as_ref()
                    .map(|track| f64::from(track.duration_secs))
                    .unwrap_or(0.0)
            };
            let target = if duration > 0.0 {
                secs.min(duration)
            } else {
                secs
            };
            state.position_secs = target;
            target
        };
        if let Err(error) = self
            .send_mpv_command(MpvCommand::SeekAbsolute(target))
            .await
        {
            warn!("Could not send seek command to MPV: {error}");
        }
        self.broadcast_and_save().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::innertube::Track;

    fn state_with_track() -> PlayerState {
        let mut state = PlayerState::default();
        let track = Track::new("abc", "Song", "Artist", "Album", 200, "https://img/x.jpg");
        state.queue = vec![track.clone(), track.clone()];
        state.current_track = Some(track);
        state.status = PlaybackStatus::Playing;
        state.position_secs = 12.3456;
        state
    }

    #[test]
    fn snapshot_input_maps_units_and_queue_position() {
        let state = state_with_track();
        let input = snapshot_input(&state, true);
        assert_eq!(input.position_ms, 12_346);
        assert!(input.tui_open);
        assert!(input.can_next, "index 0 of 2 has a next track");
        let track = input.track.unwrap();
        assert_eq!(track.duration_ms, Some(200_000));
        assert_eq!(track.cover_url.as_deref(), Some("https://img/x.jpg"));
    }

    #[test]
    fn snapshot_input_prefers_the_live_duration_and_drops_unsafe_covers() {
        let mut state = state_with_track();
        state.duration_secs = 201.5;
        state.current_track.as_mut().unwrap().thumbnail_url = "http://insecure/x.jpg".into();
        state.queue_index = 1;
        let input = snapshot_input(&state, false);
        assert!(!input.can_next, "last item of the queue");
        let track = input.track.unwrap();
        assert_eq!(track.duration_ms, Some(201_500));
        assert_eq!(track.cover_url, None);
    }

    #[test]
    fn snapshot_input_without_track_or_duration() {
        let state = PlayerState {
            position_secs: -5.0,
            ..Default::default()
        };
        let input = snapshot_input(&state, false);
        assert!(input.track.is_none());
        assert_eq!(input.position_ms, 0);

        let mut state = state_with_track();
        state.current_track.as_mut().unwrap().duration_secs = 0;
        assert_eq!(
            snapshot_input(&state, false).track.unwrap().duration_ms,
            None
        );
    }
}
