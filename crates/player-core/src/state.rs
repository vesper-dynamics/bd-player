//! Pure, headless Musicolet-style folder & multi-queue state machine.

use crate::library::{list_folder_contents, list_tracks_recursive};
use crate::model::{FolderEntry, Queue, RepeatMode, SavedSession, Track};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Which list is currently shown in the main track pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// Tracks inside the currently browsed folder.
    Folder,
    /// Tracks inside the active Musicolet-style queue tab.
    Queue,
}

/// Complete headless state for `bd-player`.
#[derive(Debug, Clone)]
pub struct PlayerState {
    /// Currently browsed directory on disk.
    pub current_folder: PathBuf,
    /// Immediate subdirectories of `current_folder`.
    pub subfolders: Vec<FolderEntry>,
    /// Immediate audio tracks inside `current_folder`.
    pub folder_tracks: Vec<Track>,
    /// Independent named playback queues.
    pub queues: Vec<Queue>,
    /// Currently selected queue tab index.
    pub active_queue: usize,
    // Transport stays bound to the last queue explicitly played, independent of the selected tab.
    playback_queue: Option<usize>,
    /// Whether the main list shows the current folder or the active queue.
    pub view_mode: ViewMode,
    /// Case-insensitive fuzzy filter over visible folders and tracks.
    pub search_query: String,
    /// Currently highlighted row index inside the active track view (for keyboard nav).
    pub selected_track_vis: Option<usize>,
    /// Shuffle mode.
    pub shuffle: bool,
    /// Repeat mode.
    pub repeat: RepeatMode,
    /// Saved volume (`0.0..=1.0`).
    pub volume: f32,
    /// Volume before mute (`None` when not muted).
    pub muted_restore_vol: Option<f32>,
    /// Simple deterministic counter for shuffle stepping.
    shuffle_step: u64,
    /// Status banner text.
    pub status_message: String,
}

impl PlayerState {
    /// Initialize player state from an optional CLI folder or saved session, loading
    /// the initial folder synchronously.
    #[must_use]
    pub fn new(initial_folder: Option<PathBuf>) -> Self {
        Self::from_session(initial_folder, load_session())
    }

    /// Initialize player state without blocking on filesystem scanning; the caller
    /// populates `current_folder` asynchronously via [`Self::apply_folder_listing`].
    #[must_use]
    pub fn new_deferred(initial_folder: Option<PathBuf>) -> Self {
        Self::from_session_with_load(initial_folder, load_session(), false)
    }

    fn from_session(initial_folder: Option<PathBuf>, saved: Option<SavedSession>) -> Self {
        Self::from_session_with_load(initial_folder, saved, true)
    }

    fn from_session_with_load(
        initial_folder: Option<PathBuf>,
        saved: Option<SavedSession>,
        load_now: bool,
    ) -> Self {
        let default_dir = initial_folder
            .or_else(|| saved.as_ref().and_then(|s| s.current_folder.clone()))
            .or_else(dirs::audio_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));

        let (queues, active_queue, volume, shuffle, repeat) = match saved {
            Some(s) if !s.queues.is_empty() => {
                let idx = s.active_queue.min(s.queues.len() - 1);
                (s.queues, idx, s.volume.clamp(0.0, 1.0), s.shuffle, s.repeat)
            }
            _ => (vec![Queue::new("Queue 1")], 0, 0.8, false, RepeatMode::Off),
        };

        let mut state = Self {
            current_folder: default_dir.clone(),
            subfolders: Vec::new(),
            folder_tracks: Vec::new(),
            queues,
            active_queue,
            playback_queue: None,
            view_mode: ViewMode::Folder,
            search_query: String::new(),
            selected_track_vis: None,
            shuffle,
            repeat,
            volume,
            muted_restore_vol: None,
            shuffle_step: 1,
            status_message: String::new(),
        };
        if load_now {
            state.open_folder(default_dir);
        }
        state
    }

    /// Apply a background folder listing without blocking the UI thread.
    pub fn apply_folder_listing(
        &mut self,
        dir: PathBuf,
        subfolders: Vec<FolderEntry>,
        folder_tracks: Vec<Track>,
    ) {
        self.status_message.clear();
        self.current_folder = dir;
        self.subfolders = subfolders;
        self.folder_tracks = folder_tracks;
    }

    /// Apply background-loaded artist/title metadata to matching tracks in `folder_tracks`.
    /// Returns `true` if any visible track changed.
    pub fn apply_track_tags(
        &mut self,
        updates: &[(PathBuf, Option<String>, Option<String>)],
    ) -> bool {
        if updates.is_empty() {
            return false;
        }
        let mut by_path = std::collections::HashMap::with_capacity(updates.len());
        for (path, title, artist) in updates {
            by_path.insert(path.as_path(), (title, artist));
        }
        let mut changed = false;
        for track in &mut self.folder_tracks {
            if let Some((title, artist)) = by_path.get(track.path.as_path()) {
                if let Some(t) = title
                    && track.title != *t
                {
                    track.title = t.clone();
                    changed = true;
                }
                if track.artist != **artist {
                    track.artist = (*artist).clone();
                    changed = true;
                }
            }
        }
        changed
    }

    /// Navigate the folder browser to `dir` immediately.
    pub fn open_folder(&mut self, dir: PathBuf) {
        let (subfolders, folder_tracks) = list_folder_contents(&dir);
        self.status_message.clear();
        self.current_folder = dir;
        self.subfolders = subfolders;
        self.folder_tracks = folder_tracks;
    }

    /// Navigate to the parent directory if one exists.
    pub fn open_parent(&mut self) {
        if let Some(parent) = self.current_folder.parent() {
            self.open_folder(parent.to_path_buf());
        }
    }

    /// Reference to the active queue.
    #[must_use]
    pub fn queue(&self) -> &Queue {
        &self.queues[self.active_queue]
    }

    /// Mutable reference to the active queue.
    pub fn queue_mut(&mut self) -> &mut Queue {
        &mut self.queues[self.active_queue]
    }

    /// Queue owning the transport, retaining the last explicit playback choice when stopped.
    #[must_use]
    pub fn playback_queue_index(&self) -> usize {
        self.playback_queue.unwrap_or(self.active_queue)
    }

    /// The transport queue (not necessarily the selected queue).
    #[must_use]
    pub fn playback_queue(&self) -> &Queue {
        &self.queues[self.playback_queue_index()]
    }

    /// Resume the last explicitly played queue, or start a selected queue/folder when idle.
    pub fn resume_track(&mut self) -> Option<PathBuf> {
        let queue_index = self.playback_queue_index();
        let queue = &self.queues[queue_index];
        if !queue.tracks.is_empty() {
            let idx = queue
                .current_index
                .filter(|i| *i < queue.tracks.len())
                .unwrap_or(0);
            self.play_in_queue(queue_index, idx)
        } else {
            self.play_folder_track(0)
        }
    }

    /// Create a new independent queue tab and switch to it.
    pub fn create_queue(&mut self) {
        let num = self.queues.len() + 1;
        self.queues.push(Queue::new(format!("Queue {num}")));
        self.active_queue = self.queues.len() - 1;
        self.view_mode = ViewMode::Queue;
        self.status_message = format!("Created Queue {num}.");
    }

    /// Close a queue tab. Returns true when the audio transport must stop.
    pub fn close_queue(&mut self, idx: usize) -> bool {
        if self.queues.len() <= 1 || idx >= self.queues.len() {
            return false;
        }
        let stopped = self.playback_queue == Some(idx);
        self.playback_queue = match self.playback_queue {
            Some(cur) if cur == idx => None,
            Some(cur) if cur > idx => Some(cur - 1),
            other => other,
        };
        let removed = self.queues.remove(idx);
        if self.active_queue > idx {
            self.active_queue -= 1;
        } else if self.active_queue >= self.queues.len() {
            self.active_queue = self.queues.len() - 1;
        }
        self.selected_track_vis = None;
        self.status_message = format!("Deleted '{}'.", removed.name);
        stopped
    }

    /// Clear the selected queue. Returns true when the audio transport must stop.
    pub fn clear_active_queue(&mut self) -> bool {
        let stopped = self.playback_queue == Some(self.active_queue);
        if stopped {
            self.playback_queue = None;
        }
        let q = self.queue_mut();
        let name = q.name.clone();
        q.tracks.clear();
        q.current_index = None;
        self.selected_track_vis = None;
        self.status_message = format!("Cleared {name}.");
        stopped
    }

    /// Rename the active queue tab (ignores empty/whitespace-only names).
    pub fn rename_active_queue(&mut self, name: impl Into<String>) {
        let trimmed = name.into().trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.queue_mut().name = trimmed.clone();
        self.status_message = format!("Renamed queue to '{trimmed}'.");
    }

    /// Insert one track immediately after the transport queue position.
    pub fn enqueue_play_next(&mut self, track: Track) {
        let title = track.title.clone();
        let idx = self.playback_queue_index();
        let q = &mut self.queues[idx];
        let qname = q.name.clone();
        let insert_at = match q.current_index {
            Some(cur) if cur < q.tracks.len() => cur + 1,
            _ => 0,
        };
        q.tracks.insert(insert_at, track);
        self.status_message = format!("Playing '{title}' next in {qname}.");
    }

    /// Move a track up (`delta < 0`) or down (`delta > 0`) in the active queue, keeping
    /// `current_index` synced with the currently playing track.
    pub fn move_queue_track(&mut self, idx: usize, delta: isize) -> Option<usize> {
        let q = self.queue_mut();
        if idx >= q.tracks.len() || delta == 0 {
            return None;
        }
        let target = idx.checked_add_signed(delta)?;
        if target >= q.tracks.len() {
            return None;
        }
        q.tracks.swap(idx, target);
        q.current_index = match q.current_index {
            Some(cur) if cur == idx => Some(target),
            Some(cur) if cur == target => Some(idx),
            other => other,
        };
        Some(target)
    }

    /// Replace the active queue with the visible folder tracks and start at source index `track_idx`.
    /// A search plays its matching tracks in their displayed order, not unrelated songs.
    pub fn play_folder_track(&mut self, track_idx: usize) -> Option<PathBuf> {
        if track_idx >= self.folder_tracks.len() {
            return None;
        }
        let (tracks, start) = if self.view_mode == ViewMode::Folder {
            if let Some(hits) = self.filtered_track_indices() {
                let start = hits.iter().position(|&idx| idx == track_idx)?;
                (
                    hits.into_iter()
                        .map(|idx| self.folder_tracks[idx].clone())
                        .collect::<Vec<_>>(),
                    start,
                )
            } else {
                (self.folder_tracks.clone(), track_idx)
            }
        } else {
            (self.folder_tracks.clone(), track_idx)
        };
        let path = tracks[start].path.clone();
        let q = self.queue_mut();
        q.tracks = tracks;
        q.current_index = Some(start);
        self.playback_queue = Some(self.active_queue);
        self.status_message = format!("Playing {}", self.queue().tracks[start].title);
        Some(path)
    }

    /// Replace the active queue with all tracks recursively under `dir` and start at track 0.
    pub fn play_folder_recursive(&mut self, dir: &Path) -> Option<PathBuf> {
        let tracks = list_tracks_recursive(dir);
        if tracks.is_empty() {
            self.status_message = format!("No audio files found in {}", dir.display());
            return None;
        }
        let first = tracks[0].path.clone();
        let count = tracks.len();
        let q = self.queue_mut();
        q.tracks = tracks;
        q.current_index = Some(0);
        self.playback_queue = Some(self.active_queue);
        self.status_message = format!("Loaded {count} track(s) into {}", self.queue().name);
        Some(first)
    }

    /// Append one track to the active queue without interrupting playback.
    pub fn enqueue_track(&mut self, track: Track) {
        let title = track.title.clone();
        let qname = self.queue().name.clone();
        self.queue_mut().tracks.push(track);
        self.status_message = format!("Added '{title}' to {qname}.");
    }

    /// Append all tracks in `dir` (recursively) to the active queue.
    pub fn enqueue_folder_recursive(&mut self, dir: &Path) {
        let tracks = list_tracks_recursive(dir);
        let count = tracks.len();
        let qname = self.queue().name.clone();
        self.queue_mut().tracks.extend(tracks);
        self.status_message = format!("Added {count} track(s) to {qname}.");
    }

    /// Play a specific index from the selected queue, binding the transport to it.
    pub fn play_queue_index(&mut self, idx: usize) -> Option<PathBuf> {
        self.play_in_queue(self.active_queue, idx)
    }

    fn play_in_queue(&mut self, queue_index: usize, idx: usize) -> Option<PathBuf> {
        let q = self.queues.get_mut(queue_index)?;
        let path = q.tracks.get(idx)?.path.clone();
        q.current_index = Some(idx);
        self.playback_queue = Some(queue_index);
        Some(path)
    }

    /// Remove a selected queue track. Returns true if the transport must stop.
    pub fn remove_from_queue(&mut self, idx: usize) -> bool {
        if idx >= self.queue().tracks.len() {
            return false;
        }
        let stopped = self.playback_queue == Some(self.active_queue)
            && self.queue().current_index == Some(idx);
        if stopped {
            self.playback_queue = None;
        }
        let q = self.queue_mut();
        q.tracks.remove(idx);
        q.current_index = match q.current_index {
            Some(_) if q.tracks.is_empty() => None,
            Some(cur) if cur == idx => Some(cur.min(q.tracks.len() - 1)),
            Some(cur) if cur > idx => Some(cur - 1),
            other => other,
        };
        self.selected_track_vis = None;
        stopped
    }

    /// Advance the transport queue respecting shuffle and repeat; browsing other queues is harmless.
    pub fn next_track(&mut self, auto_advance: bool) -> Option<PathBuf> {
        let queue_index = self.playback_queue_index();
        let queue = &self.queues[queue_index];
        let len = queue.tracks.len();
        if len == 0 {
            return None;
        }
        let Some(cur) = queue.current_index else {
            return self.play_in_queue(queue_index, 0);
        };

        if auto_advance && self.repeat == RepeatMode::Track {
            return self.play_in_queue(queue_index, cur);
        }

        let next_idx = if self.shuffle && len > 1 {
            self.shuffle_step = self
                .shuffle_step
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let mut pick = (self.shuffle_step as usize) % len;
            if pick == cur {
                pick = (pick + 1) % len;
            }
            pick
        } else if cur + 1 < len {
            cur + 1
        } else if self.repeat == RepeatMode::Queue || !auto_advance {
            0
        } else {
            return None;
        };
        self.play_in_queue(queue_index, next_idx)
    }

    /// Go to the previous track in the transport queue.
    pub fn prev_track(&mut self) -> Option<PathBuf> {
        let queue_index = self.playback_queue_index();
        let queue = &self.queues[queue_index];
        let len = queue.tracks.len();
        if len == 0 {
            return None;
        }
        let prev = match queue.current_index {
            Some(cur) if cur > 0 => cur - 1,
            Some(_) => len - 1,
            None => 0,
        };
        self.play_in_queue(queue_index, prev)
    }

    /// Current track count in the active view (`Folder` or `Queue`).
    #[must_use]
    pub fn active_view_len(&self) -> usize {
        match self.view_mode {
            ViewMode::Folder => self.folder_tracks.len(),
            ViewMode::Queue => self.queue().tracks.len(),
        }
    }

    /// Update the fuzzy search query and reset row selection.
    pub fn set_search(&mut self, query: String) {
        self.search_query = query;
        self.selected_track_vis = None;
    }

    /// Fuzzy-filtered folder indices for the sidebar (`None` when search is empty).
    #[must_use]
    pub fn filtered_folder_indices(&self) -> Option<Vec<usize>> {
        let query = self.search_query.trim();
        if query.is_empty() {
            return None;
        }
        let mut scored: Vec<(i32, usize)> = self
            .subfolders
            .iter()
            .enumerate()
            .filter_map(|(i, f)| fuzzy_score(query, &f.name).map(|score| (score, i)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        Some(scored.into_iter().map(|(_, i)| i).collect())
    }

    /// Fuzzy-filtered track indices for the currently visible view (`Folder` or `Queue`).
    /// Returns `None` when no search filter is active so callers can index `0..len` in O(1)
    /// without allocating a large index vector on 50,000+ track queues.
    #[must_use]
    pub fn filtered_track_indices(&self) -> Option<Vec<usize>> {
        let query = self.search_query.trim();
        if query.is_empty() {
            return None;
        }
        let source: &[Track] = match self.view_mode {
            ViewMode::Folder => &self.folder_tracks,
            ViewMode::Queue => &self.queue().tracks,
        };
        let mut scored: Vec<(i32, usize)> = source
            .iter()
            .enumerate()
            .filter_map(|(i, t)| track_search_score(query, t).map(|score| (score, i)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        Some(scored.into_iter().map(|(_, i)| i).collect())
    }

    /// Move keyboard selection by `delta` visible rows and return the new visible index.
    pub fn move_track_selection(&mut self, delta: isize, visible_len: usize) -> Option<usize> {
        if visible_len == 0 {
            self.selected_track_vis = None;
            return None;
        }
        let cur = self.selected_track_vis.unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, (visible_len - 1) as isize) as usize;
        self.selected_track_vis = Some(next);
        Some(next)
    }

    /// Replace the active queue with pre-loaded tracks (from a background scan) and start at 0.
    pub fn set_queue_tracks_and_play(&mut self, tracks: Vec<Track>) -> Option<PathBuf> {
        if tracks.is_empty() {
            self.status_message = "No audio files found in folder.".to_string();
            return None;
        }
        let first = tracks[0].path.clone();
        let count = tracks.len();
        let qname = self.queue().name.clone();
        let q = self.queue_mut();
        q.tracks = tracks;
        q.current_index = Some(0);
        self.playback_queue = Some(self.active_queue);
        self.status_message = format!("Loaded {count} track(s) into {qname}.");
        Some(first)
    }

    /// Append pre-loaded tracks (from a background scan) into the active queue.
    pub fn append_queue_tracks(&mut self, tracks: Vec<Track>) {
        let count = tracks.len();
        let qname = self.queue().name.clone();
        self.queue_mut().tracks.extend(tracks);
        self.status_message = format!("Added {count} track(s) to {qname}.");
    }

    /// Toggle mute, returning the new effective volume.
    pub fn toggle_mute(&mut self) -> f32 {
        if let Some(prev) = self.muted_restore_vol.take() {
            self.volume = prev;
        } else {
            self.muted_restore_vol = Some(self.volume);
            self.volume = 0.0;
        }
        self.volume
    }

    /// Persist the current queues, folder, and settings off the UI thread.
    pub fn save_session(&self) {
        let Some(path) = session_path() else {
            return;
        };
        let session = SavedSession {
            current_folder: Some(self.current_folder.clone()),
            queues: self.queues.clone(),
            active_queue: self.active_queue,
            volume: self.muted_restore_vol.unwrap_or(self.volume),
            shuffle: self.shuffle,
            repeat: self.repeat,
        };
        crate::session::enqueue(path, session);
    }
}

/// Score a track against a user filter query, prioritizing actual `artist` and `title`
/// metadata (and falling back to filename stem when tags are absent).
///
/// Every whitespace-separated query token must match as a case-insensitive substring
/// of the track's artist or title (or filename fallback), avoiding arbitrary
/// scattered-letter matches across unrelated parent folders.
#[must_use]
pub fn track_search_score(query: &str, track: &Track) -> Option<i32> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return Some(0);
    }

    let artist = track
        .artist
        .as_deref()
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let title = track.title.to_ascii_lowercase();
    let fallback_stem = track
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let use_fallback = artist.is_empty() && fallback_stem != title;

    let mut total = 0i32;
    for token in &tokens {
        let mut best: Option<i32> = None;
        if !artist.is_empty()
            && let Some(pos) = artist.find(token.as_str())
        {
            let score = 120 - (pos.min(40) as i32) + if pos == 0 { 30 } else { 0 };
            best = Some(best.map_or(score, |b| b.max(score)));
        }
        if let Some(pos) = title.find(token.as_str()) {
            let score = 100 - (pos.min(40) as i32) + if pos == 0 { 25 } else { 0 };
            best = Some(best.map_or(score, |b| b.max(score)));
        }
        if best.is_none()
            && use_fallback
            && let Some(pos) = fallback_stem.find(token.as_str())
        {
            let score = 60 - (pos.min(40) as i32);
            best = Some(score);
        }
        total += best?;
    }
    Some(total)
}

/// Format a [`Duration`] as `M:SS`.
#[must_use]
pub fn format_time(dur: Duration) -> String {
    let secs = dur.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Fast case-insensitive subsequence fuzzy scorer (rewards consecutive & word-start matches).
#[must_use]
pub fn fuzzy_score(query: &str, haystack: &str) -> Option<i32> {
    let q_lower: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if q_lower.is_empty() {
        return Some(0);
    }

    let mut qi = 0usize;
    let mut score = 0i32;
    let mut prev_matched = false;
    let mut prev_sep = true;

    for ch in haystack.chars() {
        let lc = ch.to_ascii_lowercase();
        if qi < q_lower.len() && lc == q_lower[qi] {
            score += 10;
            if prev_matched {
                score += 8;
            }
            if prev_sep {
                score += 6;
            }
            prev_matched = true;
            qi += 1;
        } else {
            prev_matched = false;
        }
        prev_sep = !ch.is_alphanumeric();
    }

    if qi == q_lower.len() {
        // Slightly prefer shorter, tighter matches.
        Some(score - (haystack.len() as i32 / 8))
    } else {
        None
    }
}

fn session_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("bd-player").join("session.json"))
}

fn load_session() -> Option<SavedSession> {
    let path = session_path()?;
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn browses_folders_naturally_and_manages_multiple_queues() {
        let dir = tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Album B")).unwrap();
        std::fs::create_dir(dir.path().join("Album A")).unwrap();
        std::fs::write(dir.path().join("10 - Tenth.mp3"), b"fake").unwrap();
        std::fs::write(dir.path().join("2 - Second.mp3"), b"fake").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"ignore").unwrap();

        let mut state = PlayerState::from_session(Some(dir.path().to_path_buf()), None);
        assert_eq!(state.subfolders.len(), 2);
        assert_eq!(state.subfolders[0].name, "Album A");
        assert_eq!(state.folder_tracks.len(), 2);
        assert_eq!(state.folder_tracks[0].title, "2 - Second");
        assert_eq!(state.folder_tracks[1].title, "10 - Tenth");

        // Play folder track into Queue 1
        let played = state.play_folder_track(0).unwrap();
        assert!(played.ends_with("2 - Second.mp3"));
        assert_eq!(state.queue().tracks.len(), 2);

        // Create independent Queue 2 without losing Queue 1
        state.create_queue();
        assert_eq!(state.queues.len(), 2);
        assert_eq!(state.active_queue, 1);
        assert!(state.queue().tracks.is_empty());

        // Switch back to Queue 1 and advance
        state.active_queue = 0;
        let next = state.next_track(true).unwrap();
        assert!(next.ends_with("10 - Tenth.mp3"));
        assert!(state.next_track(true).is_none());

        state.repeat = RepeatMode::Queue;
        let wrapped = state.next_track(true).unwrap();
        assert!(wrapped.ends_with("2 - Second.mp3"));

        // Play Next inserts right after current_index (0)
        let extra = Track {
            path: dir.path().join("extra.mp3"),
            title: "Extra".into(),
            artist: None,
            folder_name: "root".into(),
            format: "MP3".into(),
            file_size: 4,
        };
        state.enqueue_play_next(extra);
        assert_eq!(state.queue().tracks.len(), 3);
        assert_eq!(state.queue().tracks[1].title, "Extra");
        assert_eq!(state.queue().current_index, Some(0));

        // Move currently playing track down (0 -> 1) keeps current_index synced
        assert_eq!(state.move_queue_track(0, 1), Some(1));
        assert_eq!(state.queue().current_index, Some(1));
        assert_eq!(state.queue().tracks[1].title, "2 - Second");

        // Rename, clear, and delete queue
        state.rename_active_queue("  Late Night  ");
        assert_eq!(state.queue().name, "Late Night");
        state.clear_active_queue();
        assert!(state.queue().tracks.is_empty());
        assert_eq!(state.queue().current_index, None);
        state.close_queue(0);
        assert_eq!(state.queues.len(), 1);
    }
    #[test]
    fn transport_survives_tab_switch_edits_and_queue_index_shift() {
        let dir = tempdir().unwrap();
        let mut state = PlayerState::from_session(Some(dir.path().to_path_buf()), None);
        let track = |name: &str| Track {
            path: dir.path().join(name),
            title: name.into(),
            artist: None,
            folder_name: "fixture".into(),
            format: "WAV".into(),
            file_size: 0,
        };
        state.enqueue_track(track("before"));
        state.create_queue();
        state.enqueue_track(track("a"));
        state.enqueue_track(track("b"));
        assert!(state.play_queue_index(0).unwrap().ends_with("a"));
        state.create_queue();
        state.enqueue_track(track("unrelated"));
        assert_eq!(state.playback_queue_index(), 1);
        assert!(state.next_track(true).unwrap().ends_with("b"));
        assert_eq!(state.active_queue, 2);
        assert!(state.next_track(true).is_none());
        assert!(state.prev_track().unwrap().ends_with("a"));
        assert!(!state.close_queue(0));
        assert_eq!(state.playback_queue_index(), 0);
        assert_eq!(state.active_queue, 1);
        assert!(!state.clear_active_queue());
        assert_eq!(state.playback_queue().current_track().unwrap().title, "a");
        state.active_queue = 0;
        assert!(state.remove_from_queue(0));
        assert_eq!(state.playback_queue, None);
        assert_eq!(state.queue().current_track().unwrap().title, "b");
    }

    #[test]
    fn metadata_search_prioritizes_artist_and_title_tags_with_filename_fallback() {
        let dir = tempdir().unwrap();
        let make_id3 = |artist: &str, title: &str| -> Vec<u8> {
            let frame = |id: &[u8; 4], text: &str| -> Vec<u8> {
                let mut payload = vec![3u8];
                payload.extend_from_slice(text.as_bytes());
                let mut out = Vec::new();
                out.extend_from_slice(id);
                out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
                out.extend_from_slice(&[0, 0]);
                out.extend_from_slice(&payload);
                out
            };
            let mut body = frame(b"TPE1", artist);
            body.extend_from_slice(&frame(b"TIT2", title));
            let size = body.len();
            let mut out = vec![
                b'I',
                b'D',
                b'3',
                3,
                0,
                0,
                ((size >> 21) & 0x7f) as u8,
                ((size >> 14) & 0x7f) as u8,
                ((size >> 7) & 0x7f) as u8,
                (size & 0x7f) as u8,
            ];
            out.extend_from_slice(&body);
            out
        };
        let album_dir = dir.path().join("random_parent_folder");
        std::fs::create_dir(&album_dir).unwrap();
        std::fs::write(
            album_dir.join("01_track.mp3"),
            make_id3("Boards of Canada", "Roygbiv"),
        )
        .unwrap();
        std::fs::write(
            album_dir.join("02_track.mp3"),
            make_id3("Aphex Twin", "Xtal"),
        )
        .unwrap();
        std::fs::write(album_dir.join("03 - Untagged Sunset.mp3"), b"raw bytes").unwrap();
        std::fs::write(
            album_dir.join("04_track.mp3"),
            make_id3("Boards of Canada", "Dayvan Cowboy"),
        )
        .unwrap();

        let mut state = PlayerState::from_session(Some(album_dir), None);
        // Searching by artist matches only the tagged artist
        state.set_search("boards".to_string());
        let hits = state.filtered_track_indices().unwrap();
        assert_eq!(hits.len(), 2);
        let chosen = hits
            .iter()
            .copied()
            .find(|&idx| state.folder_tracks[idx].title == "Roygbiv")
            .unwrap();
        let path = state.folder_tracks[chosen].path.clone();
        assert_eq!(state.play_folder_track(chosen), Some(path));
        assert_eq!(state.playback_queue().tracks.len(), 2);
        assert!(
            state
                .playback_queue()
                .tracks
                .iter()
                .all(|t| t.artist.as_deref() == Some("Boards of Canada"))
        );
        assert_eq!(
            state.playback_queue().current_track().unwrap().title,
            "Roygbiv"
        );

        // Searching by parent folder name does not pollute artist/title results
        state.set_search("random_parent".to_string());
        assert!(state.filtered_track_indices().unwrap().is_empty());
        assert!(state.play_folder_track(0).is_none());
        assert_eq!(state.playback_queue().tracks.len(), 2);

        // Untagged file falls back cleanly to its filename stem
        state.set_search("sunset".to_string());
        let fallback_hits = state.filtered_track_indices().unwrap();
        assert_eq!(fallback_hits.len(), 1);
        assert_eq!(
            state.folder_tracks[fallback_hits[0]].title,
            "03 - Untagged Sunset"
        );
    }
}
