//! Standard MPRIS2 interfaces: only transport controls, no arbitrary URI opens.
use super::projection::Projection;
use super::{Action, Shared};
use bd_player_core::RepeatMode;
use std::{collections::HashMap, sync::mpsc};
use zbus::{
    fdo,
    zvariant::{ObjectPath, OwnedValue},
};

pub(super) struct Root;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {}
    fn quit(&self) {}
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> &str {
        "Baby Dragon Player"
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "org.babydragon.player"
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec![]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec![]
    }
}

pub(super) struct Player {
    pub(super) projection: Shared,
    pub(super) actions: mpsc::SyncSender<Action>,
}

impl Player {
    fn snapshot(&self) -> Projection {
        self.projection.lock().expect("projection lock").clone()
    }
    fn send(&self, action: Action) -> fdo::Result<()> {
        self.actions.try_send(action).map_err(|_| {
            fdo::Error::LimitsExceeded("Player action queue unavailable or full".into())
        })
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) -> fdo::Result<()> {
        self.send(Action::Next)
    }
    fn previous(&self) -> fdo::Result<()> {
        self.send(Action::Previous)
    }
    fn pause(&self) -> fdo::Result<()> {
        self.send(Action::Pause)
    }
    fn play_pause(&self) -> fdo::Result<()> {
        self.send(Action::PlayPause)
    }
    fn stop(&self) -> fdo::Result<()> {
        self.send(Action::Stop)
    }
    fn play(&self) -> fdo::Result<()> {
        self.send(Action::Play)
    }
    fn seek(&self, offset: i64) -> fdo::Result<()> {
        let snap = self.snapshot();
        if snap.can_seek {
            self.send(Action::Seek {
                id: snap.request_id,
                offset,
            })
        } else {
            Ok(())
        }
    }
    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) -> fdo::Result<()> {
        let snap = self.snapshot();
        if snap.can_seek
            && snap.track_id() == track_id.as_str()
            && position >= 0
            && snap.length.is_some_and(|len| position < len)
        {
            self.send(Action::SetPosition {
                id: snap.request_id,
                position,
            })
        } else {
            Ok(())
        }
    }
    fn open_uri(&self, _uri: String) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported(
            "Only explicit file browsing in the player is supported".into(),
        ))
    }

    #[zbus(property)]
    fn playback_status(&self) -> String {
        self.snapshot().status.into()
    }
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn loop_status(&self) -> String {
        self.snapshot().loop_status().into()
    }
    #[zbus(property)]
    fn set_loop_status(&self, value: String) -> fdo::Result<()> {
        let repeat = match value.as_str() {
            "None" => RepeatMode::Off,
            "Playlist" => RepeatMode::Queue,
            "Track" => RepeatMode::Track,
            _ => return Err(fdo::Error::InvalidArgs("Unknown loop status".into())),
        };
        self.send(Action::Loop(repeat))
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn set_rate(&self, value: f64) -> fdo::Result<()> {
        if value == 1.0 {
            Ok(())
        } else {
            Err(fdo::Error::NotSupported("Fixed playback rate".into()))
        }
    }
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn shuffle(&self) -> bool {
        self.snapshot().shuffle
    }
    #[zbus(property)]
    fn set_shuffle(&self, value: bool) -> fdo::Result<()> {
        self.send(Action::Shuffle(value))
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        self.snapshot().metadata()
    }
    #[zbus(property(emits_changed_signal = "invalidates"))]
    fn volume(&self) -> f64 {
        self.snapshot().volume
    }
    #[zbus(property)]
    fn set_volume(&self, value: f64) -> fdo::Result<()> {
        if !value.is_finite() || value < 0.0 {
            return Err(fdo::Error::InvalidArgs("Invalid volume".into()));
        }
        self.send(Action::Volume(value.min(1.0) as f32))
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        self.snapshot().position
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.snapshot().can_next
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.snapshot().can_next
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.snapshot().can_play
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.snapshot().has_track
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.snapshot().can_seek
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn can_control(&self) -> bool {
        true
    }

    #[zbus(signal)]
    async fn seeked(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        position: i64,
    ) -> zbus::Result<()>;
}
