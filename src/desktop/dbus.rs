//! Session-bus service: MPRIS2 plus the private `io.github.jeansbitencourt.YtmRs.Player1` API.
//!
//! One connection serves both. The daemon pushes light [`SnapshotInput`]s through
//! [`DbusService::publish`]; the service turns them into revisions, emits `PropertiesChanged`,
//! `StateChanged` and `Seeked`, and forwards client commands to the daemon through its bounded
//! command channel (a full channel is reported as `QueueFull`, never dropped silently).
//!
//! If the bus is unavailable, [`DbusService::start`] returns an error and the daemon carries on
//! without D-Bus (socket, TUI, `ytm-rs ctl` and `status.json` keep working).

use super::mpris::{MprisPlayer, MprisRoot};
use super::snapshot::{PublicSnapshot, SnapshotInput, Tracker, Update};
use crate::audio::DaemonCommand;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::mpsc;
use tracing::{info, warn};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedValue;
use zbus::{connection, interface, DBusError};

pub const PRIVATE_NAME: &str = "io.github.jeansbitencourt.YtmRs";
pub const PRIVATE_PATH: &str = "/io/github/jeansbitencourt/YtmRs";
pub const MPRIS_NAME: &str = "org.mpris.MediaPlayer2.ytmrs";
pub const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";

pub type Launcher = Arc<dyn Fn() -> Result<(), String> + Send + Sync>;

/// Errors of the private API. Hand-written (instead of `#[derive(DBusError)]`) because the derive
/// always joins a single prefix with the variant name, and `InvalidArgs` must keep the standard
/// `org.freedesktop.DBus.Error` name while the others live under the project's own namespace.
#[derive(Debug)]
pub enum YtmError {
    /// The command channel of the daemon is full; retry later.
    QueueFull(String),
    /// The operation does not apply right now (e.g. liking without a track).
    Unavailable(String),
    Failed(String),
    /// Standard `org.freedesktop.DBus.Error.InvalidArgs`.
    InvalidArgs(String),
}

impl YtmError {
    pub fn dbus_name(&self) -> &'static str {
        match self {
            Self::QueueFull(_) => "io.github.jeansbitencourt.YtmRs.Error.QueueFull",
            Self::Unavailable(_) => "io.github.jeansbitencourt.YtmRs.Error.Unavailable",
            Self::Failed(_) => "io.github.jeansbitencourt.YtmRs.Error.Failed",
            Self::InvalidArgs(_) => "org.freedesktop.DBus.Error.InvalidArgs",
        }
    }

    fn text(&self) -> &str {
        match self {
            Self::QueueFull(text)
            | Self::Unavailable(text)
            | Self::Failed(text)
            | Self::InvalidArgs(text) => text,
        }
    }
}

impl std::fmt::Display for YtmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.dbus_name(), self.text())
    }
}

impl std::error::Error for YtmError {}

impl DBusError for YtmError {
    fn name(&self) -> zbus::names::ErrorName<'_> {
        zbus::names::ErrorName::from_static_str_unchecked(self.dbus_name())
    }

    fn description(&self) -> Option<&str> {
        Some(self.text())
    }

    fn create_reply(
        &self,
        call: &zbus::message::Header<'_>,
    ) -> zbus::Result<zbus::message::Message> {
        zbus::message::Message::error(call, self.name())?.build(&(self.text(),))
    }
}

/// State shared by every exported interface.
pub struct Shared {
    tracker: Mutex<Tracker>,
    cmd_tx: mpsc::Sender<DaemonCommand>,
    launcher: Launcher,
}

impl Shared {
    pub fn current(&self) -> PublicSnapshot {
        self.tracker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot_now(Instant::now())
            .unwrap_or_else(PublicSnapshot::empty)
    }

    pub fn send(&self, command: DaemonCommand) -> Result<(), YtmError> {
        self.cmd_tx.try_send(command).map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => {
                YtmError::QueueFull("the daemon command queue is full".to_string())
            }
            mpsc::error::TrySendError::Closed(_) => {
                YtmError::Failed("the daemon is shutting down".to_string())
            }
        })
    }

    pub(super) fn raise(self: &Arc<Self>) {
        let launcher = Arc::clone(&self.launcher);
        tokio::task::spawn_blocking(move || {
            if let Err(error) = launcher() {
                warn!("Could not open the TUI on request: {error}");
            }
        });
    }
}

struct PrivateApi {
    shared: Arc<Shared>,
}

#[interface(name = "io.github.jeansbitencourt.YtmRs.Player1")]
impl PrivateApi {
    async fn get_state(&self) -> HashMap<String, OwnedValue> {
        self.shared.current().to_dict()
    }

    async fn toggle_like(&self) -> Result<(), YtmError> {
        if self.shared.current().track.is_none() {
            return Err(YtmError::Unavailable("no current track".to_string()));
        }
        self.shared.send(DaemonCommand::ToggleLike)
    }

    async fn open_tui(&self) -> Result<(), YtmError> {
        let launcher = Arc::clone(&self.shared.launcher);
        tokio::task::spawn_blocking(move || launcher())
            .await
            .map_err(|error| YtmError::Failed(error.to_string()))?
            .map_err(YtmError::Failed)
    }

    async fn set_volume(&self, percent: u32) -> Result<(), YtmError> {
        if percent > 100 {
            return Err(YtmError::InvalidArgs(
                "volume must be between 0 and 100".to_string(),
            ));
        }
        self.shared.send(DaemonCommand::SetVolume(percent as u8))
    }

    #[zbus(property)]
    async fn schema_version(&self) -> u32 {
        super::snapshot::SCHEMA_VERSION
    }

    #[zbus(property)]
    async fn revision(&self) -> u64 {
        self.shared.current().revision
    }

    #[zbus(property)]
    async fn playback_status(&self) -> String {
        super::snapshot::status_name(self.shared.current().status).to_string()
    }

    #[zbus(property)]
    async fn current_track(&self) -> HashMap<String, OwnedValue> {
        self.shared.current().track_dict()
    }

    #[zbus(property)]
    async fn liked(&self) -> String {
        self.shared.current().liked.as_str().to_string()
    }

    #[zbus(property)]
    async fn volume(&self) -> u32 {
        u32::from(self.shared.current().volume_percent)
    }

    #[zbus(property)]
    async fn tui_open(&self) -> bool {
        self.shared.current().tui_open
    }

    #[zbus(property)]
    async fn error_message(&self) -> String {
        self.shared.current().error_message.unwrap_or_default()
    }

    #[zbus(signal)]
    async fn state_changed(
        emitter: &SignalEmitter<'_>,
        revision: u64,
        state: HashMap<String, OwnedValue>,
    ) -> zbus::Result<()>;
}

pub struct StartOptions {
    /// Bus address override (tests use a private `dbus-daemon`); `None` = the session bus.
    pub address: Option<String>,
    /// Request `org.mpris.MediaPlayer2.ytmrs`.
    pub mpris: bool,
}

impl Default for StartOptions {
    fn default() -> Self {
        Self {
            address: None,
            mpris: true,
        }
    }
}

pub struct DbusService {
    connection: zbus::Connection,
    shared: Arc<Shared>,
    last: tokio::sync::Mutex<PublicSnapshot>,
    mpris: bool,
}

impl DbusService {
    pub async fn start(
        options: StartOptions,
        initial: SnapshotInput,
        cmd_tx: mpsc::Sender<DaemonCommand>,
        launcher: Launcher,
    ) -> zbus::Result<Self> {
        let mut tracker = Tracker::new();
        tracker.update(&initial, Instant::now());
        let shared = Arc::new(Shared {
            tracker: Mutex::new(tracker),
            cmd_tx,
            launcher,
        });

        let builder = match &options.address {
            Some(address) => connection::Builder::address(address.as_str())?,
            None => connection::Builder::session()?,
        };
        let mut builder = builder.serve_at(
            PRIVATE_PATH,
            PrivateApi {
                shared: Arc::clone(&shared),
            },
        )?;
        if options.mpris {
            builder = builder
                .serve_at(
                    MPRIS_PATH,
                    MprisRoot {
                        shared: Arc::clone(&shared),
                    },
                )?
                .serve_at(
                    MPRIS_PATH,
                    MprisPlayer {
                        shared: Arc::clone(&shared),
                    },
                )?;
        }
        let connection = builder.build().await?;

        // Names are requested without queueing: a second owner can never steal or wait for them.
        let mut names = vec![PRIVATE_NAME];
        if options.mpris {
            names.push(MPRIS_NAME);
        }
        for name in names {
            match connection
                .request_name_with_flags(name, zbus::fdo::RequestNameFlags::DoNotQueue.into())
                .await
            {
                Ok(_) => info!("D-Bus name acquired: {name}"),
                Err(error) => warn!("Could not acquire D-Bus name {name}: {error}"),
            }
        }

        let last = shared.current();
        Ok(Self {
            connection,
            shared,
            last: tokio::sync::Mutex::new(last),
            mpris: options.mpris,
        })
    }

    pub fn connection(&self) -> &zbus::Connection {
        &self.connection
    }

    /// Feeds a new daemon state; emits signals when something effectively changed.
    pub async fn publish(&self, input: SnapshotInput) {
        let update = {
            let mut tracker = self
                .shared
                .tracker
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            tracker.update(&input, Instant::now())
        };
        if let Err(error) = self.emit(update).await {
            warn!("Failed to emit D-Bus signals: {error}");
        }
    }

    async fn emit(&self, update: Update) -> zbus::Result<()> {
        let server = self.connection.object_server();
        if let Some(snapshot) = update.changed {
            let mut last = self.last.lock().await;
            let previous = std::mem::replace(&mut *last, snapshot.clone());
            drop(last);

            let private = server.interface::<_, PrivateApi>(PRIVATE_PATH).await?;
            let api = private.get().await;
            let emitter = private.signal_emitter();
            api.revision_changed(emitter).await?;
            if previous.status != snapshot.status {
                api.playback_status_changed(emitter).await?;
            }
            if previous.track != snapshot.track {
                api.current_track_changed(emitter).await?;
            }
            if previous.liked != snapshot.liked {
                api.liked_changed(emitter).await?;
            }
            if previous.volume_percent != snapshot.volume_percent {
                api.volume_changed(emitter).await?;
            }
            if previous.tui_open != snapshot.tui_open {
                api.tui_open_changed(emitter).await?;
            }
            if previous.error_message != snapshot.error_message {
                api.error_message_changed(emitter).await?;
            }
            PrivateApi::state_changed(emitter, snapshot.revision, snapshot.to_dict()).await?;
            drop(api);

            if self.mpris {
                let player = server.interface::<_, MprisPlayer>(MPRIS_PATH).await?;
                let iface = player.get().await;
                let emitter = player.signal_emitter();
                let track_changed = previous.track != snapshot.track;
                if super::mpris::mpris_status(previous.status)
                    != super::mpris::mpris_status(snapshot.status)
                {
                    iface.playback_status_changed(emitter).await?;
                }
                if track_changed {
                    iface.metadata_changed(emitter).await?;
                }
                if track_changed || previous.can_next != snapshot.can_next {
                    iface.can_go_next_changed(emitter).await?;
                }
                if track_changed {
                    iface.can_go_previous_changed(emitter).await?;
                    iface.can_play_changed(emitter).await?;
                    iface.can_pause_changed(emitter).await?;
                }
                if previous.has_capability("seek") != snapshot.has_capability("seek") {
                    iface.can_seek_changed(emitter).await?;
                }
                if previous.volume_percent != snapshot.volume_percent {
                    iface.volume_changed(emitter).await?;
                }
            }
        }
        if let (Some(position_us), true) = (update.seeked_us, self.mpris) {
            let player = server.interface::<_, MprisPlayer>(MPRIS_PATH).await?;
            MprisPlayer::seeked(player.signal_emitter(), position_us).await?;
        }
        Ok(())
    }
}
