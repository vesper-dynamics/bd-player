//! Core data types for folders, tracks, independent queues, and saved sessions.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A single audio track on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// Full file path on disk.
    pub path: PathBuf,
    /// Display title (tag title when present, otherwise filename stem).
    pub title: String,
    /// Artist name from embedded audio tags, if present.
    #[serde(default)]
    pub artist: Option<String>,
    /// Parent folder name for quick context in queue views.
    pub folder_name: String,
    /// File extension in uppercase (e.g. `"MP3"`, `"FLAC"`).
    pub format: String,
    /// File size in bytes.
    pub file_size: u64,
}

/// A subdirectory inside the current music folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderEntry {
    /// Full path to the subdirectory.
    pub path: PathBuf,
    /// Directory display name.
    pub name: String,
}

/// Playback repeat mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepeatMode {
    /// Stop at the end of the queue.
    #[default]
    Off,
    /// Wrap around to the start of the active queue.
    Queue,
    /// Repeat the currently playing track.
    Track,
}

impl RepeatMode {
    /// Cycle `Off -> Queue -> Track -> Off`.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Off => Self::Queue,
            Self::Queue => Self::Track,
            Self::Track => Self::Off,
        }
    }

    /// Short UI badge label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "Repeat: Off",
            Self::Queue => "Repeat: All",
            Self::Track => "Repeat: One",
        }
    }
}

/// One independent Musicolet-style playback queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    /// User-visible queue tab name (e.g. `"Queue 1"`).
    pub name: String,
    /// Ordered list of tracks in this queue.
    pub tracks: Vec<Track>,
    /// Currently active index inside `tracks`, if any.
    pub current_index: Option<usize>,
}

impl Queue {
    /// Create a new empty named queue.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            tracks: Vec::new(),
            current_index: None,
        }
    }

    /// Currently active track in this queue, if any.
    #[must_use]
    pub fn current_track(&self) -> Option<&Track> {
        self.current_index.and_then(|idx| self.tracks.get(idx))
    }
}

/// Persisted session saved to `~/.config/bd-player/session.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSession {
    /// Last opened folder path.
    pub current_folder: Option<PathBuf>,
    /// All independent queues and their active track positions.
    pub queues: Vec<Queue>,
    /// Index of the active queue tab.
    pub active_queue: usize,
    /// Volume in `0.0..=1.0`.
    pub volume: f32,
    /// Shuffle toggle.
    pub shuffle: bool,
    /// Repeat mode.
    pub repeat: RepeatMode,
}
