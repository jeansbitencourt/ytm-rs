// SPDX-License-Identifier: MIT

//! Asynchronous D-Bus side (zbus 5, tokio): watches the daemon, follows the client
//! algorithm of `docs/desktop/dbus-api.md` and executes commands.
//!
//! * Playback goes through MPRIS (`org.mpris.MediaPlayer2.ytmrs`).
//! * State / like / volume / OpenTui go through the private API.
//! * No polling: everything is driven by `NameOwnerChanged` and `StateChanged`.

use std::collections::HashMap;

use cosmic::iced::futures::{SinkExt, channel::mpsc::Sender};
use cosmic::iced::{Subscription, stream};
use futures_util::StreamExt;
use ytm_protocol::backoff::Backoff;
use ytm_protocol::mpris::{CommandError, mpris_track_path, ms_to_us};
use ytm_protocol::snapshot::{Snapshot, parse_snapshot};
use ytm_protocol::BUS_NAME;
use zbus::Connection;
use zbus::fdo::DBusProxy;
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedValue};

#[zbus::proxy(
    interface = "io.github.jeansbitencourt.YtmRs.Player1",
    default_service = "io.github.jeansbitencourt.YtmRs",
    default_path = "/io/github/jeansbitencourt/YtmRs"
)]
trait Player1 {
    fn get_state(&self) -> zbus::Result<HashMap<String, OwnedValue>>;
    fn toggle_like(&self) -> zbus::Result<()>;
    fn open_tui(&self) -> zbus::Result<()>;
    fn set_volume(&self, percent: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    fn state_changed(&self, revision: u64, state: HashMap<String, OwnedValue>) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.mpris.MediaPlayer2.Player",
    default_service = "org.mpris.MediaPlayer2.ytmrs",
    default_path = "/org/mpris/MediaPlayer2"
)]
trait MprisPlayer {
    fn play_pause(&self) -> zbus::Result<()>;
    fn next(&self) -> zbus::Result<()>;
    fn previous(&self) -> zbus::Result<()>;
    fn stop(&self) -> zbus::Result<()>;
    fn set_position(&self, track_id: &ObjectPath<'_>, position: i64) -> zbus::Result<()>;
}

/// Events from the watcher task to the UI.
#[derive(Debug, Clone)]
pub enum Event {
    /// Session bus connection available (used to run commands).
    BusConnected(Connection),
    /// Session bus lost or unreachable: offline, commands impossible.
    BusLost,
    /// The daemon's bus name has no owner.
    Offline,
    /// An owner appeared; snapshot pending. The client must forget its old revision.
    Connecting,
    /// A valid snapshot (from `GetState` or `StateChanged`); revision filtering is done by
    /// the `Session` state machine.
    Snapshot(Box<Snapshot>),
    /// The daemon speaks a schema we do not understand.
    Incompatible,
}

/// Commands the UI can issue.
#[derive(Debug, Clone)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
    Stop,
    ToggleLike,
    OpenTui,
    SetVolume(u32),
    /// Absolute seek via MPRIS `SetPosition` (only offered when `capabilities` has `seek`).
    SetPosition { video_id: String, position_ms: i64 },
}

fn classify(err: &zbus::Error) -> CommandError {
    match err {
        zbus::Error::MethodError(name, _, _) => CommandError::from_dbus_name(name.as_str()),
        _ => CommandError::Other,
    }
}

pub async fn execute(conn: Connection, cmd: Command) -> Result<(), CommandError> {
    let map = |e: zbus::Error| classify(&e);
    match cmd {
        Command::PlayPause | Command::Next | Command::Previous | Command::Stop => {
            let p = MprisPlayerProxy::builder(&conn)
                .cache_properties(CacheProperties::No)
                .build()
                .await
                .map_err(map)?;
            match cmd {
                Command::PlayPause => p.play_pause().await,
                Command::Next => p.next().await,
                Command::Previous => p.previous().await,
                _ => p.stop().await,
            }
            .map_err(map)
        }
        Command::SetPosition { video_id, position_ms } => {
            let p = MprisPlayerProxy::builder(&conn)
                .cache_properties(CacheProperties::No)
                .build()
                .await
                .map_err(map)?;
            let path = ObjectPath::try_from(mpris_track_path(&video_id))
                .map_err(|_| CommandError::Other)?;
            p.set_position(&path, ms_to_us(position_ms)).await.map_err(map)
        }
        Command::ToggleLike | Command::OpenTui | Command::SetVolume(_) => {
            let p = Player1Proxy::builder(&conn)
                .cache_properties(CacheProperties::No)
                .build()
                .await
                .map_err(map)?;
            match cmd {
                Command::ToggleLike => p.toggle_like().await,
                Command::OpenTui => p.open_tui().await,
                Command::SetVolume(v) => p.set_volume(v.min(100)).await,
                _ => unreachable!(),
            }
            .map_err(map)
        }
    }
}

/// Long-lived subscription driving the UI. It reconnects with exponential backoff
/// (0.5 s -> 30 s) and never polls.
pub fn subscription() -> Subscription<Event> {
    Subscription::run(|| {
        stream::channel(16, |mut out: Sender<Event>| async move {
            let mut backoff = Backoff::new();
            loop {
                let result = watch(&mut out, &mut backoff).await;
                let _ = out.send(Event::BusLost).await;
                if let Err(err) = result {
                    eprintln!("ytm-rs-cosmic: D-Bus watcher stopped: {err}");
                }
                tokio::time::sleep(backoff.next_delay()).await;
            }
        })
    })
}

/// One connection lifetime. Returns when the bus connection or a stream breaks.
async fn watch(out: &mut Sender<Event>, backoff: &mut Backoff) -> zbus::Result<()> {
    let conn = Connection::session().await?;
    let dbus = DBusProxy::new(&conn).await?;
    // Subscribe to owner changes BEFORE checking the current owner: no lost transition.
    let mut owner_changes = dbus
        .receive_name_owner_changed_with_args(&[(0, BUS_NAME)])
        .await?;
    let _ = out.send(Event::BusConnected(conn.clone())).await;
    backoff.reset();

    let mut states: Option<StateChangedStream> = None;
    let mut resync_needed = true;

    loop {
        if resync_needed {
            resync_needed = false;
            states = resync(&conn, &dbus, out).await?;
        }
        let next_state = async {
            match states.as_mut() {
                Some(s) => s.next().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            change = owner_changes.next() => {
                if change.is_none() {
                    return Err(zbus::Error::Failure("NameOwnerChanged stream ended".into()));
                }
                // Owner appeared, vanished or was replaced (daemon restart => revision
                // restarts at 1): always resync from scratch.
                resync_needed = true;
            }
            signal = next_state => {
                let Some(signal) = signal else {
                    // Stream ended: treat as a resync point (the owner may be gone).
                    resync_needed = true;
                    states = None;
                    continue;
                };
                let Ok(args) = signal.args() else { continue };
                match parse_snapshot(args.state()) {
                    Ok(s) => { let _ = out.send(Event::Snapshot(Box::new(s))).await; }
                    Err(_) => { let _ = out.send(Event::Incompatible).await; }
                }
            }
        }
    }
}

/// Re-reads the owner; if present: Connecting -> subscribe to signals -> `GetState`.
async fn resync(
    conn: &Connection,
    dbus: &DBusProxy<'_>,
    out: &mut Sender<Event>,
) -> zbus::Result<Option<StateChangedStream>> {
    let has_owner = dbus
        .name_has_owner(BUS_NAME.try_into().map_err(zbus::Error::from)?)
        .await?;
    if !has_owner {
        let _ = out.send(Event::Offline).await;
        return Ok(None);
    }
    let _ = out.send(Event::Connecting).await;
    let proxy = Player1Proxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    // Subscribe first, then GetState: any signal newer than the snapshot is kept, older
    // ones are dropped by the revision check.
    let stream = proxy.receive_state_changed().await?;
    match proxy.get_state().await {
        Ok(raw) => match parse_snapshot(&raw) {
            Ok(s) => {
                let _ = out.send(Event::Snapshot(Box::new(s))).await;
            }
            Err(_) => {
                let _ = out.send(Event::Incompatible).await;
            }
        },
        // The daemon vanished between NameHasOwner and GetState: its NameOwnerChanged
        // is already queued and will trigger another resync; show offline meanwhile.
        Err(zbus::Error::MethodError(..) | zbus::Error::FDO(_)) => {
            let _ = out.send(Event::Offline).await;
            return Ok(None);
        }
        Err(e) => return Err(e),
    }
    Ok(Some(stream))
}

#[cfg(test)]
mod tests {
    //! Needs a session bus: run with `dbus-run-session -- cargo test --locked dbus::`.
    //! Skipped (passes) when `DBUS_SESSION_BUS_ADDRESS` is unset.
    use super::*;
    use cosmic::iced::futures::channel::mpsc;
    use ytm_protocol::OBJECT_PATH;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use zbus::object_server::SignalEmitter;
    use zbus::zvariant::Value;

    struct Mock {
        revision: Arc<Mutex<u64>>,
        likes: Arc<Mutex<u32>>,
    }

    fn snapshot(rev: u64, status: &str) -> HashMap<String, OwnedValue> {
        let mut m = HashMap::new();
        m.insert("schema_version".into(), Value::U32(1).try_to_owned().unwrap());
        m.insert("revision".into(), Value::U64(rev).try_to_owned().unwrap());
        m.insert("status".into(), Value::new(status).try_to_owned().unwrap());
        m.insert("title".into(), Value::new("T").try_to_owned().unwrap());
        m
    }

    #[zbus::interface(name = "io.github.jeansbitencourt.YtmRs.Player1")]
    impl Mock {
        fn get_state(&self) -> HashMap<String, OwnedValue> {
            snapshot(*self.revision.lock().unwrap(), "paused")
        }
        fn toggle_like(&self) {
            *self.likes.lock().unwrap() += 1;
        }
        #[zbus(signal)]
        async fn state_changed(
            emitter: &SignalEmitter<'_>,
            revision: u64,
            state: HashMap<String, OwnedValue>,
        ) -> zbus::Result<()>;
    }

    async fn next(rx: &mut mpsc::Receiver<Event>) -> Event {
        tokio::time::timeout(Duration::from_secs(10), futures_util::StreamExt::next(rx))
            .await
            .expect("timed out waiting for event")
            .inspect(|e| match e {
                Event::BusConnected(_) => eprintln!("event: BusConnected"),
                e => eprintln!("event: {e:?}"),
            })
            .expect("channel closed")
    }

    #[tokio::test]
    async fn watcher_follows_daemon_lifecycle() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            eprintln!("skipped: no session bus");
            return;
        }
        let (tx, mut rx) = mpsc::channel::<Event>(64);
        let watcher = tokio::spawn(async move {
            let mut tx = tx;
            let mut backoff = Backoff::new();
            let _ = watch(&mut tx, &mut backoff).await;
        });

        // 1. Daemon not on the bus yet: BusConnected, then Offline.
        assert!(matches!(next(&mut rx).await, Event::BusConnected(_)));
        assert!(matches!(next(&mut rx).await, Event::Offline));

        // 2. Daemon appears: Connecting, then GetState snapshot (revision 3).
        let likes = Arc::new(Mutex::new(0));
        let mock = Mock { revision: Arc::new(Mutex::new(3)), likes: likes.clone() };
        let daemon = zbus::connection::Builder::session()
            .unwrap()
            .name(BUS_NAME)
            .unwrap()
            .serve_at(OBJECT_PATH, mock)
            .unwrap()
            .build()
            .await
            .unwrap();
        assert!(matches!(next(&mut rx).await, Event::Connecting));
        match next(&mut rx).await {
            Event::Snapshot(s) => assert_eq!(s.revision, 3),
            e => panic!("expected snapshot, got {e:?}"),
        }

        // 3. StateChanged signal becomes a Snapshot event.
        let emitter = SignalEmitter::new(&daemon, OBJECT_PATH).unwrap();
        Mock::state_changed(&emitter, 4, snapshot(4, "playing")).await.unwrap();
        match next(&mut rx).await {
            Event::Snapshot(s) => assert_eq!(s.revision, 4),
            e => panic!("expected snapshot, got {e:?}"),
        }

        // 4. Commands reach the private API.
        let conn = Connection::session().await.unwrap();
        execute(conn, Command::ToggleLike).await.unwrap();
        assert_eq!(*likes.lock().unwrap(), 1);

        // 5. Daemon exits: Offline.
        daemon.release_name(BUS_NAME).await.unwrap();
        loop {
            match next(&mut rx).await {
                Event::Offline => break,
                Event::Snapshot(_) | Event::Connecting => {}
                e => panic!("unexpected {e:?}"),
            }
        }
        watcher.abort();
    }
}
