//! Optional, per-session MPRIS2 bridge. D-Bus never opens files or audio devices;
//! methods enqueue bounded, explicit transport actions to the ordinary UI loop.
mod interfaces;
mod projection;

use interfaces::{Player, Root};
pub(crate) use projection::Projection;
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};
use zbus::{
    blocking::{Connection, connection::Builder},
    fdo,
};

pub(crate) const NAME: &str = "org.mpris.MediaPlayer2.bd_player";
pub(crate) const PATH: &str = "/org/mpris/MediaPlayer2";
pub(crate) const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
type Shared = Arc<Mutex<Projection>>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    Seek { id: u64, offset: i64 },
    SetPosition { id: u64, position: i64 },
    Volume(f32),
    Shuffle(bool),
    Loop(bd_player_core::RepeatMode),
}

pub(crate) struct Handle {
    projection: Shared,
    actions: mpsc::Receiver<Action>,
    _shutdown: mpsc::Sender<()>,
}

impl Handle {
    pub(crate) fn start(initial: Projection) -> Option<Self> {
        // Do not autolaunch/fall back to another desktop bus if this session
        // lacks an address (important for isolated/nested sessions).
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok()?;
        if address.is_empty() {
            return None;
        }
        Self::spawn(initial, address)
    }

    fn spawn(initial: Projection, address: String) -> Option<Self> {
        let projection = Arc::new(Mutex::new(initial));
        let worker_projection = projection.clone();
        let (sender, actions) = mpsc::sync_channel(32);
        let (shutdown_sender, shutdown) = mpsc::channel();
        thread::Builder::new()
            .name("bd-player-mpris".into())
            .spawn(move || {
                let previous = worker_projection.lock().expect("projection lock").clone();
                let result = connect(worker_projection.clone(), sender, &address);
                if let Ok(conn) = result {
                    announce_changes(conn, worker_projection, previous, shutdown);
                }
            })
            .ok()?;
        Some(Self {
            projection,
            actions,
            _shutdown: shutdown_sender,
        })
    }

    pub(crate) fn publish(&self, projection: Projection) {
        *self.projection.lock().expect("projection lock") = projection;
    }

    pub(crate) fn take_actions(&self) -> Vec<Action> {
        // Keep UI ticks bounded even if another client continuously sends commands.
        self.actions.try_iter().take(32).collect()
    }
}

fn connect(
    projection: Shared,
    actions: mpsc::SyncSender<Action>,
    address: &str,
) -> zbus::Result<Connection> {
    let builder = Builder::address(address)?;
    let conn = builder
        .serve_at(PATH, Root)?
        .serve_at(
            PATH,
            Player {
                projection,
                actions,
            },
        )?
        .build()?;
    // Never replace the existing player or queue a competing instance.
    let reply = conn.request_name_with_flags(NAME, fdo::RequestNameFlags::DoNotQueue.into())?;
    if reply != fdo::RequestNameReply::PrimaryOwner {
        return Err(zbus::Error::Failure("MPRIS name already owned".into()));
    }
    Ok(conn)
}

fn announce_changes(
    conn: Connection,
    projection: Shared,
    mut previous: Projection,
    shutdown: mpsc::Receiver<()>,
) {
    while let Err(mpsc::RecvTimeoutError::Timeout) =
        shutdown.recv_timeout(Duration::from_millis(80))
    {
        let current = projection.lock().expect("projection lock").clone();
        let changed = current.changes_from(&previous);
        if !changed.is_empty()
            && conn
                .emit_signal(
                    None::<&str>,
                    PATH,
                    "org.freedesktop.DBus.Properties",
                    "PropertiesChanged",
                    &(PLAYER, changed, Vec::<String>::new()),
                )
                .is_err()
        {
            break;
        }
        if current.seek_seq != previous.seek_seq
            && current.seek_request_id == Some(current.request_id)
            && current.request_id == previous.request_id
            && current.has_track
            && conn
                .emit_signal(None::<&str>, PATH, PLAYER, "Seeked", &(current.position,))
                .is_err()
        {
            break;
        }
        previous = current;
    }
}

#[cfg(test)]
mod tests;
