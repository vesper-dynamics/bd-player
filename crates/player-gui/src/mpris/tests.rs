//! Synthetic playback snapshots over a disposable D-Bus session; no host
//! names, music files, player process, or audio device are accessed.
use super::*;
use bd_player_core::{AudioSnapshot, RepeatMode};
use std::{
    collections::HashMap,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::Instant,
};
use zbus::{
    blocking::Proxy,
    zvariant::{ObjectPath, OwnedValue},
};

struct TestBus {
    _root: tempfile::TempDir,
    daemon: Child,
    address: String,
}

impl TestBus {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let socket = root.path().join("bus");
        let address = format!("unix:path={}", socket.display());
        let config = root.path().join("config.xml");
        std::fs::write(&config, format!("<busconfig><type>session</type><listen>{address}</listen><auth>EXTERNAL</auth><policy context=\"default\"><allow send_destination=\"*\"/><allow receive_sender=\"*\"/><allow own=\"*\"/></policy></busconfig>")).unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg("--nofork")
            .arg("--nopidfile")
            .arg(format!("--config-file={}", config.display()))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        for _ in 0..100 {
            if socket.exists() {
                break;
            }
            assert!(daemon.try_wait().unwrap().is_none());
            thread::sleep(Duration::from_millis(10));
        }
        let bus = Self {
            _root: root,
            daemon,
            address,
        };
        assert!(socket.exists());
        bus
    }
    fn connection(&self) -> Connection {
        Builder::address(self.address.as_str())
            .unwrap()
            .build()
            .unwrap()
    }
}
impl Drop for TestBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

fn fake_audio() -> AudioSnapshot {
    AudioSnapshot {
        current_path: Some(PathBuf::from("/fixture/album/Actual Track.wav")),
        is_paused: false,
        is_playing: true,
        position: Duration::from_secs(3),
        duration: Some(Duration::from_secs(17)),
        request_id: 12,
        volume: 0.5,
        ..Default::default()
    }
}
fn projection(audio: &AudioSnapshot) -> Projection {
    Projection::from_audio(audio, RepeatMode::Off, false, true, false)
}

#[test]
fn actual_snapshot_projection_ignores_idle_or_unloaded_track() {
    let audio = fake_audio();
    let active = projection(&audio);
    assert_eq!(active.status, "Playing");
    assert_eq!(active.title.as_deref(), Some("Actual Track"));
    assert_eq!(active.position, 3_000_000);
    assert_eq!(active.length, Some(17_000_000));
    assert_eq!(active.track_id(), "/org/babydragon/player/track/t12");
    let mut same = active.clone();
    same.position += 100;
    assert!(same.changes_from(&active).is_empty());
    let idle = projection(&AudioSnapshot {
        is_playing: false,
        ..audio
    });
    assert_eq!(idle.status, "Stopped");
    assert_eq!(idle.track_id(), projection::NO_TRACK);
    assert!(!idle.metadata().contains_key("xesam:title"));
    assert!(!idle.can_seek);
    assert!(idle.changes_from(&active).contains_key("PlaybackStatus"));
}

#[test]
fn private_bus_projected_metadata_and_transport() {
    let bus = TestBus::new();
    let first = projection(&fake_audio());
    let handle = Handle::spawn(first.clone(), bus.address.clone()).unwrap();
    let conn = bus.connection();
    let deadline = Instant::now() + Duration::from_secs(4);
    let dbus = zbus::blocking::fdo::DBusProxy::new(&conn).unwrap();
    let name = zbus::names::BusName::try_from(NAME).unwrap();
    loop {
        if dbus.name_has_owner(name.clone()).unwrap() {
            break;
        }
        assert!(Instant::now() < deadline, "service not ready");
        thread::sleep(Duration::from_millis(20));
    }
    let root = Proxy::new(&conn, NAME, PATH, "org.mpris.MediaPlayer2").unwrap();
    assert_eq!(
        root.get_property::<String>("Identity").unwrap(),
        "Baby Dragon Player"
    );
    let proxy = Proxy::new(&conn, NAME, PATH, PLAYER).unwrap();
    assert_eq!(
        proxy.get_property::<String>("PlaybackStatus").unwrap(),
        "Playing"
    );
    let metadata: HashMap<String, OwnedValue> = proxy.get_property("Metadata").unwrap();
    assert_eq!(
        <&str>::try_from(&metadata["xesam:title"]).unwrap(),
        "Actual Track"
    );
    assert_eq!(
        i64::try_from(&metadata["mpris:length"]).unwrap(),
        17_000_000
    );
    assert_eq!(
        <&ObjectPath>::try_from(&metadata["mpris:trackid"])
            .unwrap()
            .as_str(),
        first.track_id()
    );
    assert!(!metadata.contains_key("xesam:url"));
    let _: () = proxy.call("PlayPause", &()).unwrap();
    let _: () = proxy.call("Next", &()).unwrap();
    let _: () = proxy
        .call(
            "SetPosition",
            &(ObjectPath::try_from("/old/track").unwrap(), 100_i64),
        )
        .unwrap();
    let _: () = proxy
        .call(
            "SetPosition",
            &(
                ObjectPath::try_from(first.track_id()).unwrap(),
                2_000_000_i64,
            ),
        )
        .unwrap();
    let _: () = proxy.call("Seek", &(-500_000_i64,)).unwrap();
    assert_eq!(
        handle.take_actions(),
        vec![
            Action::PlayPause,
            Action::Next,
            Action::SetPosition {
                id: 12,
                position: 2_000_000
            },
            Action::Seek {
                id: 12,
                offset: -500_000
            }
        ]
    );
    let rejected: zbus::Result<()> = proxy.call("OpenUri", &("file:///not-opened",));
    assert!(rejected.is_err());
    assert!(handle.take_actions().is_empty());

    proxy.set_property("Volume", 0.25f64).unwrap();
    proxy.set_property("Shuffle", true).unwrap();
    proxy.set_property("LoopStatus", "Track").unwrap();
    assert_eq!(
        handle.take_actions(),
        vec![
            Action::Volume(0.25),
            Action::Shuffle(true),
            Action::Loop(RepeatMode::Track)
        ]
    );
    // A request does not claim sound changed until the UI/audio snapshot confirms it.
    assert_eq!(handle.projection.lock().unwrap().volume, 0.5);

    // Subscribe on the explicitly private bus and verify real PropertiesChanged
    // and Seeked signals. Timeouts bound the main test if the service is broken.
    let properties = Proxy::new(&conn, NAME, PATH, "org.freedesktop.DBus.Properties").unwrap();
    let changes = properties.receive_signal("PropertiesChanged").unwrap();
    let seeked = proxy.receive_signal("Seeked").unwrap();
    let mut next = first.clone();
    next.position = 2_000_000;
    next.status = "Paused";
    next.seek_seq = 1;
    next.seek_request_id = Some(next.request_id);
    let (done, result) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(move || {
            let mut changes = changes;
            let mut seeked = seeked;
            let change = changes.next().unwrap();
            let (_iface, props, _invalidated): (String, HashMap<String, OwnedValue>, Vec<String>) =
                change.body().deserialize().unwrap();
            assert_eq!(
                <&str>::try_from(&props["PlaybackStatus"]).unwrap(),
                "Paused"
            );
            assert!(!props.contains_key("Position"));
            let event = seeked.next().unwrap();
            let position: i64 = event.body().deserialize().unwrap();
            assert_eq!(position, 2_000_000);
            done.send(()).unwrap();
        });
        handle.publish(next);
        // Kill only the private daemon on timeout to unblock readers.
        if result.recv_timeout(Duration::from_secs(4)).is_err() {
            // Scoped thread is only reading the disposable connection so closing it unblocks the test.
            let _ = conn.clone().close();
            panic!("missing MPRIS signals");
        }
    });
    let duplicate = connect(
        Arc::new(Mutex::new(first)),
        mpsc::sync_channel(1).0,
        bus.address.as_str(),
    );
    assert!(duplicate.is_err(), "must not replace the first player");
}
