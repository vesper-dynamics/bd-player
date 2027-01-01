//! Offline, folder-first music library browser, multi-queue state machine, and pure-Rust
//! audio playback engine for `bd-player`.

pub mod artwork;
pub mod audio;
pub mod library;
pub mod model;
mod session;
pub mod state;
pub mod tags;

pub use artwork::{AlbumArt, ArtFormat, load_album_art};
pub use audio::{AudioEngine, AudioSnapshot};
pub use library::{
    is_audio_file, list_folder_contents, list_folder_fast, list_tracks_recursive,
    read_track_tags_batch,
};
pub use model::{FolderEntry, Queue, RepeatMode, SavedSession, Track};
pub use state::{PlayerState, ViewMode, format_time};
