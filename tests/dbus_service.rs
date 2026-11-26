//! End-to-end tests of the D-Bus service on a private, throw-away session bus.
//!
//! They need the `dbus-daemon` binary; without it every test is skipped (and says so).
//! No daemon, MPV or network is involved: commands land in a plain channel.

use futures::StreamExt;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use ytm_rs::audio::{DaemonCommand, PlaybackStatus};
use ytm_rs::desktop::dbus::{DbusService, StartOptions, MPRIS_NAME, PRIVATE_NAME, PRIVATE_PATH};
use ytm_rs::desktop::snapshot::{SnapshotInput, TrackInfo};
use zbus::zvariant::OwnedValue;
use zbus::{Connection, Proxy};

struct PrivateBus {
    child: Child,
    address: String,
}

impl PrivateBus {
    fn start() -> Option<Self> {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut address = String::new();
        BufReader::new(child.stdout.take()?)
            .read_line(&mut address)
            .ok()?;
        let address = address.trim().to_string();
        (!address.is_empty()).then_some(Self { child, address })
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn track(duration_ms: i64) -> TrackInfo {
    TrackInfo {
        video_id: "dQw4w9WgXcQ".into(),
        title: "Never <b>Gonna</b>".into(),
        artist: "Rick".into(),
        album: "Album".into(),
        cover_url: Some("https://i.ytimg.com/vi/x/hq.jpg".into()),
        duration_ms: Some(duration_ms),
    }
}

fn playing(position_ms: i64) -> SnapshotInput {
    SnapshotInput {
        status: PlaybackStatus::Playing,
        track: Some(track(200_000)),
        position_ms,
        can_next: true,
        ..Default::default()
    }
}

struct Harness {
    _bus: PrivateBus,
    service: Arc<DbusService>,
    client: Connection,
    rx: mpsc::Receiver<DaemonCommand>,
}

async fn harness(initial: SnapshotInput, queue: usize) -> Option<Harness> {
    let Some(bus) = PrivateBus::start() else {
        eprintln!("SKIPPED: dbus-daemon is not available");
        return None;
    };
    let (tx, rx) = mpsc::channel(queue);
    let service = DbusService::start(
        StartOptions {
            address: Some(bus.address.clone()),
            mpris: true,
        },
        initial,
        tx,
        Arc::new(|| Ok(())),
    )
    .await
    .expect("service starts on the private bus");
    let client = zbus::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .build()
        .await
        .unwrap();
    Some(Harness {
        _bus: bus,
        service: Arc::new(service),
        client,
        rx,
    })
}

async fn private(client: &Connection) -> Proxy<'static> {
    Proxy::new(
        client,
        PRIVATE_NAME,
        PRIVATE_PATH,
        "io.github.jeansbitencourt.YtmRs.Player1",
    )
    .await
    .unwrap()
}

async fn player(client: &Connection) -> Proxy<'static> {
    Proxy::new(
        client,
        MPRIS_NAME,
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2.Player",
    )
    .await
    .unwrap()
}

/// The D-Bus error name of a failed call, exactly as sent on the wire.
fn error_name(error: &zbus::Error) -> String {
    match error {
        zbus::Error::MethodError(name, _, _) => name.to_string(),
        other => panic!("not a D-Bus method error: {other:?}"),
    }
}

fn text(value: &OwnedValue) -> String {
    String::try_from(value.try_clone().unwrap()).unwrap()
}

async fn next_command(rx: &mut mpsc::Receiver<DaemonCommand>) -> DaemonCommand {
    tokio::time::timeout(Duration::from_secs(3), rx.recv())
        .await
        .expect("a command arrives")
        .expect("channel open")
}

#[tokio::test]
async fn owns_both_names_and_serves_the_documented_snapshot() {
    let Some(mut h) = harness(playing(5_000), 8).await else {
        return;
    };
    let dbus = zbus::fdo::DBusProxy::new(&h.client).await.unwrap();
    for name in [PRIVATE_NAME, MPRIS_NAME] {
        assert!(
            dbus.name_has_owner(name.try_into().unwrap()).await.unwrap(),
            "{name}"
        );
    }

    let state: HashMap<String, OwnedValue> = private(&h.client)
        .await
        .call("GetState", &())
        .await
        .unwrap();
    assert_eq!(
        u32::try_from(state["schema_version"].try_clone().unwrap()).unwrap(),
        1
    );
    assert_eq!(text(&state["status"]), "playing");
    assert_eq!(text(&state["track_id"]), "dQw4w9WgXcQ");
    assert_eq!(text(&state["liked"]), "not_liked");
    assert_eq!(
        text(&state["title"]),
        "Never <b>Gonna</b>",
        "text is plain data, not markup"
    );
    assert!(!state.contains_key("error_code"));
    let caps: Vec<String> = Vec::try_from(state["capabilities"].try_clone().unwrap()).unwrap();
    assert!(caps.contains(&"seek".to_string()) && caps.contains(&"like".to_string()));

    let p = private(&h.client).await;
    assert_eq!(
        p.get_property::<String>("PlaybackStatus").await.unwrap(),
        "playing"
    );
    assert_eq!(p.get_property::<u32>("SchemaVersion").await.unwrap(), 1);
    assert!(
        h.rx.try_recv().is_err(),
        "reading state must not enqueue commands"
    );
}

#[tokio::test]
async fn mpris_playback_controls_reach_the_daemon_queue() {
    let Some(mut h) = harness(playing(0), 16).await else {
        return;
    };
    let p = player(&h.client).await;
    for (method, expected) in [
        ("Play", DaemonCommand::Play),
        ("Pause", DaemonCommand::Pause),
        ("PlayPause", DaemonCommand::Toggle),
        ("Next", DaemonCommand::Next),
        ("Previous", DaemonCommand::Prev),
        ("Stop", DaemonCommand::Stop),
    ] {
        p.call_method(method, &()).await.unwrap();
        assert_eq!(next_command(&mut h.rx).await, expected, "{method}");
    }
}

#[tokio::test]
async fn mpris_properties_only_announce_real_capabilities() {
    let Some(h) = harness(
        SnapshotInput {
            status: PlaybackStatus::Buffering,
            ..playing(0)
        },
        8,
    )
    .await
    else {
        return;
    };
    let p = player(&h.client).await;
    assert_eq!(
        p.get_property::<String>("PlaybackStatus").await.unwrap(),
        "Stopped",
        "buffering is private"
    );
    assert!(p.get_property::<bool>("CanSeek").await.unwrap());
    assert!(p.get_property::<bool>("CanGoNext").await.unwrap());
    assert!(p.get_property::<bool>("CanControl").await.unwrap());
    let meta: HashMap<String, OwnedValue> = p.get_property("Metadata").await.unwrap();
    assert_eq!(
        meta["mpris:length"].downcast_ref::<i64>().unwrap(),
        200_000_000
    );
    assert_eq!(
        meta["mpris:trackid"]
            .downcast_ref::<zbus::zvariant::ObjectPath>()
            .unwrap()
            .as_str(),
        "/io/github/jeansbitencourt/YtmRs/track/dQw4w9WgXcQ"
    );
    assert_eq!(
        meta["xesam:artist"]
            .try_clone()
            .ok()
            .and_then(|v| Vec::<String>::try_from(v).ok())
            .unwrap(),
        ["Rick"]
    );

    let root = Proxy::new(
        &h.client,
        MPRIS_NAME,
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2",
    )
    .await
    .unwrap();
    assert_eq!(
        root.get_property::<String>("DesktopEntry").await.unwrap(),
        "ytm-rs"
    );
    assert!(root.get_property::<bool>("CanRaise").await.unwrap());
    assert!(!root.get_property::<bool>("CanQuit").await.unwrap());
}

#[tokio::test]
async fn no_track_means_no_false_capabilities() {
    let Some(mut h) = harness(SnapshotInput::default(), 8).await else {
        return;
    };
    let p = player(&h.client).await;
    assert!(!p.get_property::<bool>("CanSeek").await.unwrap());
    assert!(!p.get_property::<bool>("CanGoNext").await.unwrap());
    assert!(!p.get_property::<bool>("CanPlay").await.unwrap());
    let meta: HashMap<String, OwnedValue> = p.get_property("Metadata").await.unwrap();
    assert_eq!(meta.len(), 1, "only the NoTrack id");

    // Seeking without a track is a no-op, and liking is reported as unavailable.
    p.call_method("Seek", &(5_000_000i64)).await.unwrap();
    p.call_method("Next", &()).await.unwrap();
    assert!(h.rx.try_recv().is_err());
    let error = private(&h.client)
        .await
        .call_method("ToggleLike", &())
        .await
        .unwrap_err();
    assert_eq!(
        error_name(&error),
        "io.github.jeansbitencourt.YtmRs.Error.Unavailable"
    );
}

#[tokio::test]
async fn seek_and_set_position_are_validated() {
    let Some(mut h) = harness(playing(10_000), 8).await else {
        return;
    };
    let p = player(&h.client).await;

    p.call_method("Seek", &(5_000_000i64)).await.unwrap();
    match next_command(&mut h.rx).await {
        DaemonCommand::SeekTo(secs) => assert!((secs - 15.0).abs() < 1.0, "{secs}"),
        other => panic!("{other:?}"),
    }

    // Before the start clamps to zero.
    p.call_method("Seek", &(-999_000_000i64)).await.unwrap();
    assert_eq!(next_command(&mut h.rx).await, DaemonCommand::SeekTo(0.0));

    // Past the end behaves like Next.
    p.call_method("Seek", &(900_000_000i64)).await.unwrap();
    assert_eq!(next_command(&mut h.rx).await, DaemonCommand::Next);

    let current =
        zbus::zvariant::ObjectPath::try_from("/io/github/jeansbitencourt/YtmRs/track/dQw4w9WgXcQ")
            .unwrap();
    p.call_method("SetPosition", &(&current, 42_000_000i64))
        .await
        .unwrap();
    assert_eq!(next_command(&mut h.rx).await, DaemonCommand::SeekTo(42.0));

    let other =
        zbus::zvariant::ObjectPath::try_from("/io/github/jeansbitencourt/YtmRs/track/other")
            .unwrap();
    p.call_method("SetPosition", &(&other, 42_000_000i64))
        .await
        .unwrap();
    p.call_method("SetPosition", &(&current, 999_000_000_000i64))
        .await
        .unwrap();
    p.call_method("SetPosition", &(&current, -1i64))
        .await
        .unwrap();
    assert!(
        h.rx.try_recv().is_err(),
        "stale track id / out of range positions are ignored"
    );
}

#[tokio::test]
async fn private_api_validates_input_and_reports_a_full_queue() {
    let Some(mut h) = harness(playing(0), 1).await else {
        return;
    };
    let p = private(&h.client).await;

    let error = p.call_method("SetVolume", &(150u32)).await.unwrap_err();
    assert!(
        format!("{error:?}").contains("org.freedesktop.DBus.Error.InvalidArgs"),
        "{error:?}"
    );
    assert!(h.rx.try_recv().is_err());

    p.call_method("SetVolume", &(40u32)).await.unwrap();
    // Queue capacity is 1 and nobody consumed: the next command must fail loudly.
    let error = p.call_method("ToggleLike", &()).await.unwrap_err();
    assert_eq!(
        error_name(&error),
        "io.github.jeansbitencourt.YtmRs.Error.QueueFull"
    );
    assert_eq!(next_command(&mut h.rx).await, DaemonCommand::SetVolume(40));
    p.call_method("ToggleLike", &()).await.unwrap();
    assert_eq!(next_command(&mut h.rx).await, DaemonCommand::ToggleLike);
}

#[tokio::test]
async fn open_tui_uses_the_launcher_and_surfaces_its_failure() {
    let Some(bus) = PrivateBus::start() else {
        return;
    };
    let (tx, _rx) = mpsc::channel(4);
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let _service = DbusService::start(
        StartOptions {
            address: Some(bus.address.clone()),
            mpris: true,
        },
        SnapshotInput::default(),
        tx,
        Arc::new(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err("no terminal".to_string())
        }),
    )
    .await
    .unwrap();
    let client = zbus::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .build()
        .await
        .unwrap();
    let error = private(&client)
        .await
        .call_method("OpenTui", &())
        .await
        .unwrap_err();
    assert_eq!(
        error_name(&error),
        "io.github.jeansbitencourt.YtmRs.Error.Failed"
    );
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn state_changed_and_seeked_signals_follow_effective_changes_only() {
    let Some(h) = harness(playing(10_000), 8).await else {
        return;
    };
    let p = private(&h.client).await;
    let mut changed = p.receive_signal("StateChanged").await.unwrap();
    let mpris = player(&h.client).await;
    let mut seeked = mpris.receive_signal("Seeked").await.unwrap();

    // Plain progress: no signal.
    h.service.publish(playing(11_000)).await;
    // Pause: one StateChanged with the next revision.
    let paused = SnapshotInput {
        status: PlaybackStatus::Paused,
        ..playing(11_000)
    };
    h.service.publish(paused).await;

    let message = tokio::time::timeout(Duration::from_secs(3), changed.next())
        .await
        .unwrap()
        .unwrap();
    let (revision, state): (u64, HashMap<String, OwnedValue>) =
        message.body().deserialize().unwrap();
    assert_eq!(
        revision, 2,
        "first update is revision 1; progress did not bump it"
    );
    assert_eq!(text(&state["status"]), "paused");
    assert_eq!(p.get_property::<u64>("Revision").await.unwrap(), 2);
    assert_eq!(
        mpris
            .get_property::<String>("PlaybackStatus")
            .await
            .unwrap(),
        "Paused"
    );

    // A jump inside the same track is a seek.
    h.service
        .publish(SnapshotInput {
            status: PlaybackStatus::Paused,
            ..playing(150_000)
        })
        .await;
    let message = tokio::time::timeout(Duration::from_secs(3), seeked.next())
        .await
        .unwrap()
        .unwrap();
    let position: i64 = message.body().deserialize().unwrap();
    assert_eq!(position, 150_000_000);
}

#[tokio::test]
async fn a_second_service_cannot_steal_the_names() {
    let Some(h) = harness(playing(0), 8).await else {
        return;
    };
    let (tx, _rx) = mpsc::channel(4);
    let _second = DbusService::start(
        StartOptions {
            address: Some(h._bus.address.clone()),
            mpris: true,
        },
        SnapshotInput::default(),
        tx,
        Arc::new(|| Ok(())),
    )
    .await
    .expect("the second instance starts but does not own the names");

    // The original owner still answers with its own state.
    let state: HashMap<String, OwnedValue> = private(&h.client)
        .await
        .call("GetState", &())
        .await
        .unwrap();
    assert_eq!(text(&state["status"]), "playing");
}
