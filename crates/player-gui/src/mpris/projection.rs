//! Read-only MPRIS projection from the audio thread's actual snapshot.
use bd_player_core::{AudioSnapshot, PlayerState, RepeatMode};
use std::{collections::HashMap, time::Duration};
use zbus::zvariant::{ObjectPath, OwnedValue, Str};

pub(crate) const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Projection {
    pub(crate) status: &'static str,
    pub(crate) request_id: u64,
    pub(crate) seek_seq: u64,
    pub(crate) seek_request_id: Option<u64>,
    pub(crate) has_track: bool,
    pub(crate) title: Option<String>,
    pub(crate) length: Option<i64>,
    pub(crate) position: i64,
    pub(crate) volume: f64,
    pub(crate) repeat: RepeatMode,
    pub(crate) shuffle: bool,
    pub(crate) can_play: bool,
    pub(crate) can_next: bool,
    pub(crate) can_seek: bool,
}

impl Projection {
    pub(crate) fn read(audio: &AudioSnapshot, state: &PlayerState) -> Self {
        let can_next = !state.playback_queue().tracks.is_empty();
        Self::from_audio(
            audio,
            state.repeat,
            state.shuffle,
            can_next,
            !state.folder_tracks.is_empty(),
        )
    }

    pub(super) fn from_audio(
        audio: &AudioSnapshot,
        repeat: RepeatMode,
        shuffle: bool,
        can_next: bool,
        has_folder: bool,
    ) -> Self {
        let has_track = audio.current_path.is_some() && (audio.is_playing || audio.is_paused);
        let status = if has_track && audio.is_playing {
            "Playing"
        } else if has_track && audio.is_paused {
            "Paused"
        } else {
            "Stopped"
        };
        let title = if has_track {
            audio
                .current_path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
        } else {
            None
        };
        let length = if has_track {
            audio.duration.map(micros)
        } else {
            None
        };
        Self {
            status,
            request_id: audio.request_id,
            seek_seq: audio.seek_seq,
            seek_request_id: audio.seek_request_id,
            has_track,
            title,
            length,
            position: if has_track { micros(audio.position) } else { 0 },
            volume: f64::from(audio.volume),
            repeat,
            shuffle,
            can_play: has_track || can_next || has_folder,
            can_next,
            can_seek: has_track && length.is_some(),
        }
    }

    pub(super) fn track_id(&self) -> String {
        if self.has_track {
            format!("/org/babydragon/player/track/t{}", self.request_id)
        } else {
            NO_TRACK.into()
        }
    }

    pub(super) fn metadata(&self) -> HashMap<String, OwnedValue> {
        let mut values = HashMap::new();
        values.insert(
            "mpris:trackid".into(),
            OwnedValue::from(ObjectPath::try_from(self.track_id()).expect("valid track ID")),
        );
        if let Some(title) = &self.title {
            values.insert("xesam:title".into(), string(title));
        }
        if let Some(length) = self.length {
            values.insert("mpris:length".into(), length.into());
        }
        // Folder names are not necessarily album tags. Do not claim artist/album or
        // expose local file paths to every session client. Current title is sufficient.
        values
    }

    pub(super) fn loop_status(&self) -> &'static str {
        match self.repeat {
            RepeatMode::Off => "None",
            RepeatMode::Queue => "Playlist",
            RepeatMode::Track => "Track",
        }
    }

    pub(super) fn changes_from(&self, old: &Self) -> HashMap<String, OwnedValue> {
        let mut changed = HashMap::new();
        if self.status != old.status {
            changed.insert("PlaybackStatus".into(), string(self.status));
        }
        if self.has_track != old.has_track
            || self.request_id != old.request_id
            || self.title != old.title
            || self.length != old.length
        {
            changed.insert("Metadata".into(), self.metadata().into());
        }
        if self.volume != old.volume {
            changed.insert("Volume".into(), self.volume.into());
        }
        if self.repeat != old.repeat {
            changed.insert("LoopStatus".into(), string(self.loop_status()));
        }
        if self.shuffle != old.shuffle {
            changed.insert("Shuffle".into(), self.shuffle.into());
        }
        if self.can_play != old.can_play {
            changed.insert("CanPlay".into(), self.can_play.into());
        }
        if self.has_track != old.has_track {
            changed.insert("CanPause".into(), self.has_track.into());
        }
        if self.can_next != old.can_next {
            changed.insert("CanGoNext".into(), self.can_next.into());
            changed.insert("CanGoPrevious".into(), self.can_next.into());
        }
        if self.can_seek != old.can_seek {
            changed.insert("CanSeek".into(), self.can_seek.into());
        }
        // MPRIS Position never emits PropertiesChanged; successful jumps emit Seeked.
        changed
    }
}

fn string(value: &str) -> OwnedValue {
    Str::from(value).into()
}
fn micros(value: Duration) -> i64 {
    value.as_micros().min(i64::MAX as u128) as i64
}
