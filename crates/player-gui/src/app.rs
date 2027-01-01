//! Root GPUI view wiring titlebar, folder sidebar, multi-queue tracks, and audio polling.

use crate::sidebar::{SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_EXPANDED_WIDTH, render_sidebar};
use crate::tracks::{render_search, render_tabs, render_tracks_pane};
use crate::transport::{clamped_seek, render_transport};
use crate::{
    mpris::{Action, Handle as MprisHandle, Projection},
    scrollbar::ScrollbarState,
};
use bd_gui::motion::{CONTROL, MORPH, MotionValue};
use bd_gui::{
    ButtonVariant, HEADER_HEIGHT, HeaderMenuIntent, HeaderMenuState, Icon, Role, TextField,
    button_variant, color, drag_spacer, header_menu_dropdown, header_menu_left, header_menu_region,
    icon_button, keyboard_group, titlebar_shell,
};
use bd_player_core::{
    ArtFormat, AudioEngine, AudioSnapshot, PlayerState, ViewMode, list_folder_fast,
    list_tracks_recursive, load_album_art, read_track_tags_batch,
};
use gpui::{
    Bounds, Context, Decorations, Entity, FocusHandle, Focusable, Image, ImageFormat, KeyDownEvent,
    MouseButton, PathPromptOptions, Pixels, ScrollStrategy, SharedString, UniformListScrollHandle,
    Window, div, prelude::*, px,
};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// Root GPUI entity for `bd-player`.
pub struct PlayerView {
    /// Headless folder & multi-queue state machine.
    pub state: PlayerState,
    /// Background pure-Rust `rodio` + `symphonia` audio playback engine.
    pub audio: AudioEngine,
    /// Latest polled audio snapshot for rendering.
    pub audio_snap: AudioSnapshot,
    /// Native fuzzy search text field in the toolbar.
    pub search_field: Entity<TextField>,
    /// Native text field for inline queue renaming.
    pub rename_field: Entity<TextField>,
    /// True while the inline queue rename editor is visible.
    pub renaming_queue: bool,
    /// Inline header menu state (`File`, `Queue`, `Playback`).
    pub(crate) menu: HeaderMenuState,
    /// Cached album art for the currently playing track.
    pub current_art: Option<Arc<Image>>,
    /// Smooth scrollbar state for the left folder list.
    pub folder_scrollbar: ScrollbarState,
    /// Smooth scrollbar state for the main track list.
    pub track_scrollbar: ScrollbarState,
    /// Cached layout bounds of the bottom seek bar for smooth click/drag scrubbing.
    pub seek_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// True while the user is dragging the seek bar thumb.
    pub dragging_seek: Rc<Cell<bool>>,
    /// Cached layout bounds of the volume slider for smooth click/drag adjustment.
    pub vol_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// True while the user is dragging the volume slider thumb.
    pub dragging_vol: Rc<Cell<bool>>,
    pub(crate) search_visible: bool,
    pub(crate) sidebar_visible: bool,
    pub(crate) folder_loading: bool,
    folder_generation: u64,
    pub(crate) hovered_track: Option<usize>,
    search_extent: MotionValue,
    sidebar_extent: MotionValue,
    last_notice: String,
    notice_until: Option<Instant>,
    art_loaded_for: Option<PathBuf>,
    last_window_title: String,
    last_finished_seq: u64,
    request_id: u64,
    play_pending: bool,
    mpris: Option<MprisHandle>,
    focus: FocusHandle,
    folder_scroll: UniformListScrollHandle,
    track_scroll: UniformListScrollHandle,
}

impl PlayerView {
    /// Create a new `bd-player` root view and start the 100ms playback progress poller.
    pub fn new(initial_dir: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = PlayerState::new_deferred(initial_dir);
        let initial_folder = state.current_folder.clone();
        let audio = AudioEngine::start(state.volume);
        let audio_snap = audio.snapshot();
        let mpris = MprisHandle::start(Projection::read(&audio_snap, &state));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let search_field = cx.new(|cx| {
            TextField::new("Filter tracks and folders", "Filter…", "", 512, cx)
                .expect("empty valid")
        });
        let rename_field = cx.new(|cx| {
            TextField::new("Queue name", "Queue name…", "", 128, cx).expect("empty valid")
        });
        cx.observe(&search_field, |this, field, cx| {
            let text = field.read(cx).text().to_string();
            this.state.set_search(text);
            cx.notify();
        })
        .detach();

        // Poll audio playback progress and auto-advance queues on natural track finish.
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let alive = weak
                    .update(cx, |this, cx| {
                        this.poll_audio(cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        let mut view = Self {
            state,
            audio,
            audio_snap,
            search_field,
            rename_field,
            renaming_queue: false,
            menu: HeaderMenuState::default(),
            current_art: None,
            folder_scrollbar: ScrollbarState::new(),
            track_scrollbar: ScrollbarState::new(),
            seek_bounds: Rc::new(Cell::new(Bounds::default())),
            dragging_seek: Rc::new(Cell::new(false)),
            vol_bounds: Rc::new(Cell::new(Bounds::default())),
            dragging_vol: Rc::new(Cell::new(false)),
            search_visible: false,
            sidebar_visible: true,
            folder_loading: true,
            folder_generation: 0,
            hovered_track: None,
            search_extent: MotionValue::new(0., Instant::now()),
            sidebar_extent: MotionValue::new(SIDEBAR_EXPANDED_WIDTH, Instant::now()),
            last_notice: String::new(),
            notice_until: None,
            art_loaded_for: None,
            last_window_title: "bd-player".to_string(),
            last_finished_seq: 0,
            request_id: 0,
            play_pending: false,
            mpris,
            focus,
            folder_scroll: UniformListScrollHandle::new(),
            track_scroll: UniformListScrollHandle::new(),
        };

        // Preload artwork for last active track and load the folder asynchronously so
        // large MP3 directories never stall window startup.
        if let Some(last_path) = view.state.queue().current_track().map(|t| t.path.clone()) {
            view.load_artwork_for(Some(last_path));
        }
        view.browse_folder_async(initial_folder, false, cx);
        view
    }

    /// Load a folder off the UI thread: fast filename-first listing followed by chunked
    /// background ID3/metadata enrichment, cancelling stale work on rapid navigation.
    pub(crate) fn browse_folder_async(
        &mut self,
        dir: PathBuf,
        save_session: bool,
        cx: &mut Context<Self>,
    ) {
        self.folder_generation = self.folder_generation.wrapping_add(1);
        let generation = self.folder_generation;
        self.folder_loading = true;
        self.state.current_folder = dir.clone();
        self.state.view_mode = ViewMode::Folder;
        self.state.selected_track_vis = None;
        self.state.subfolders.clear();
        self.state.folder_tracks.clear();
        cx.notify();

        let dir_for_scan = dir.clone();
        let list_task = cx
            .background_executor()
            .spawn(async move { list_folder_fast(&dir_for_scan) });

        cx.spawn(async move |weak, cx| {
            let (subfolders, tracks) = list_task.await;
            let track_paths: Vec<PathBuf> = tracks.iter().map(|t| t.path.clone()).collect();
            let applied = weak
                .update(cx, |this, cx| {
                    if this.folder_generation != generation {
                        return false;
                    }
                    this.folder_loading = false;
                    this.state.apply_folder_listing(dir, subfolders, tracks);
                    if let Some(last_path) =
                        this.state.queue().current_track().map(|t| t.path.clone())
                        && let Some(idx) = this
                            .state
                            .folder_tracks
                            .iter()
                            .position(|t| t.path == last_path)
                    {
                        this.state.selected_track_vis = Some(idx);
                        this.track_scroll
                            .scroll_to_item(idx, ScrollStrategy::Center);
                    }
                    if save_session {
                        this.state.save_session();
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(false);

            if !applied || track_paths.is_empty() {
                return;
            }

            for chunk in track_paths.chunks(200) {
                let batch = chunk.to_vec();
                let updates = cx
                    .background_executor()
                    .spawn(async move { read_track_tags_batch(&batch) })
                    .await;
                let keep_going = weak
                    .update(cx, |this, cx| {
                        if this.folder_generation != generation {
                            return false;
                        }
                        if this.state.apply_track_tags(&updates) {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    fn poll_audio(&mut self, cx: &mut Context<Self>) {
        if self.last_notice != self.state.status_message {
            self.last_notice = self.state.status_message.clone();
            self.notice_until = Some(Instant::now() + Duration::from_secs(4));
            cx.notify();
        }
        if self
            .notice_until
            .is_some_and(|until| Instant::now() >= until)
        {
            self.notice_until = None;
            cx.notify();
        }
        let snap = self.audio.snapshot();
        let finished = snap.finished_seq > self.last_finished_seq;
        let belongs_to_transport = snap.finished_request(self.last_finished_seq, self.request_id);
        let track_changed = snap.current_path != self.audio_snap.current_path;
        let changed = snap.is_playing != self.audio_snap.is_playing
            || snap.is_paused != self.audio_snap.is_paused
            || snap.position.as_millis() / 200 != self.audio_snap.position.as_millis() / 200
            || snap.duration != self.audio_snap.duration
            || track_changed
            || snap.last_error != self.audio_snap.last_error
            || finished;
        self.audio_snap = snap;
        if track_changed {
            self.refresh_artwork();
        }
        if finished {
            self.last_finished_seq = self.audio_snap.finished_seq;
            // A delayed finish from an old request must never skip a newer selection.
            if belongs_to_transport {
                self.play_next(true, cx);
            }
        }
        if let Some(mpris) = &self.mpris {
            mpris.publish(Projection::read(&self.audio_snap, &self.state));
        }
        let actions = self
            .mpris
            .as_ref()
            .map_or_else(Vec::new, MprisHandle::take_actions);
        for action in actions {
            self.remote_action(action, cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn start_audio(&mut self, path: PathBuf) {
        self.request_id = self.audio.play(path);
        self.play_pending = true;
    }

    pub(crate) fn stop_audio(&mut self) {
        self.request_id = self.audio.stop();
        self.play_pending = false;
    }

    fn start_or_resume(&mut self, cx: &mut Context<Self>) {
        let pending = self.audio_snap.request_id != self.request_id;
        if (pending && self.play_pending)
            || (!pending && (self.audio_snap.is_playing || self.audio_snap.is_paused))
        {
            self.audio.set_paused(false);
        } else if let Some(path) = self.state.resume_track() {
            self.start_audio(path);
            self.state.save_session();
        }
        cx.notify();
    }

    fn remote_action(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Play => self.start_or_resume(cx),
            Action::Pause => self.audio.set_paused(true),
            Action::PlayPause => self.toggle_play_pause(cx),
            Action::Stop => {
                self.stop_audio();
                cx.notify();
            }
            Action::Next => self.play_next(false, cx),
            Action::Previous => self.play_prev(cx),
            Action::Seek { id, offset }
                if id == self.request_id && id == self.audio_snap.request_id =>
            {
                let pos = self.audio_snap.position;
                let target = if offset >= 0 {
                    pos.saturating_add(Duration::from_micros(offset as u64))
                } else {
                    pos.saturating_sub(Duration::from_micros(offset.unsigned_abs()))
                };
                if self
                    .audio_snap
                    .duration
                    .is_some_and(|length| target > length)
                {
                    self.play_next(false, cx);
                } else {
                    self.audio.seek_for_request(id, target);
                }
            }
            Action::SetPosition { id, position }
                if id == self.request_id && id == self.audio_snap.request_id && position >= 0 =>
            {
                self.audio
                    .seek_for_request(id, Duration::from_micros(position as u64));
            }
            Action::Seek { .. } | Action::SetPosition { .. } => {}
            Action::Volume(vol) => self.set_volume(vol, true, cx),
            Action::Shuffle(value) => {
                self.state.shuffle = value;
                self.state.save_session();
                cx.notify();
            }
            Action::Loop(value) => {
                self.state.repeat = value;
                self.state.save_session();
                cx.notify();
            }
        }
    }

    fn refresh_artwork(&mut self) {
        let next_path = self.audio_snap.current_path.clone();
        self.load_artwork_for(next_path);
    }

    fn load_artwork_for(&mut self, next_path: Option<PathBuf>) {
        if next_path == self.art_loaded_for {
            return;
        }
        self.art_loaded_for = next_path.clone();
        self.current_art = next_path.as_deref().and_then(load_album_art).map(|art| {
            let fmt = match art.format {
                ArtFormat::Jpeg => ImageFormat::Jpeg,
                ArtFormat::Png => ImageFormat::Png,
                ArtFormat::Webp => ImageFormat::Webp,
                ArtFormat::Gif => ImageFormat::Gif,
            };
            Arc::new(Image::from_bytes(fmt, art.bytes))
        });
    }

    /// Clear the active fuzzy filter and reset search field text.
    pub fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.search_field.update(cx, |field, cx| {
            let _ = field.set_text("", cx);
        });
        self.state.set_search(String::new());
        cx.notify();
    }

    /// Scroll directly to the currently playing (or active) track in the visible list.
    pub fn jump_to_playing(&mut self, cx: &mut Context<Self>) {
        let target_path = self.audio_snap.current_path.clone().or_else(|| {
            self.state
                .playback_queue()
                .current_track()
                .map(|t| t.path.clone())
        });
        let Some(path) = target_path else {
            return;
        };

        // Clear filter if the playing track is currently hidden by a search query.
        let in_folder = self.state.folder_tracks.iter().position(|t| t.path == path);
        let in_queue = self
            .state
            .playback_queue()
            .tracks
            .iter()
            .position(|t| t.path == path);

        let track_idx = match self.state.view_mode {
            ViewMode::Folder => {
                if let Some(idx) = in_folder {
                    idx
                } else if let Some(idx) = in_queue {
                    self.state.active_queue = self.state.playback_queue_index();
                    self.state.view_mode = ViewMode::Queue;
                    idx
                } else {
                    return;
                }
            }
            ViewMode::Queue => {
                if let Some(idx) = in_queue {
                    self.state.active_queue = self.state.playback_queue_index();
                    idx
                } else if let Some(idx) = in_folder {
                    self.state.view_mode = ViewMode::Folder;
                    idx
                } else {
                    return;
                }
            }
        };

        let vis_idx = if let Some(indices) = self.state.filtered_track_indices() {
            if let Some(pos) = indices.iter().position(|&i| i == track_idx) {
                pos
            } else {
                self.clear_search(cx);
                track_idx
            }
        } else {
            track_idx
        };

        self.state.selected_track_vis = Some(vis_idx);
        self.track_scroll
            .scroll_to_item(vis_idx, ScrollStrategy::Center);
        cx.notify();
    }

    /// Set playback volume directly (`0.0..=1.0`) from the smooth volume slider.
    pub fn set_volume(&mut self, vol: f32, persist: bool, cx: &mut Context<Self>) {
        let clamped = vol.clamp(0.0, 1.0);
        self.state.muted_restore_vol = None;
        self.state.volume = clamped;
        self.audio.set_volume(clamped);
        if persist {
            self.state.save_session();
        }
        cx.notify();
    }

    /// Open a native OS folder picker dialog and navigate to the selected directory.
    pub fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select music folder".into()),
        });
        cx.spawn(async move |weak, cx| {
            if let Ok(Ok(Some(selected))) = paths.await
                && let Some(dir) = selected.first()
            {
                let target = dir.to_path_buf();
                let _ = weak.update(cx, |this, cx| {
                    this.browse_folder_async(target, true, cx);
                });
            }
        })
        .detach();
    }

    /// Play a track from the currently visible view (`Folder` or `Queue`).
    pub fn play_visible_track(&mut self, track_idx: usize, cx: &mut Context<Self>) {
        let target = match self.state.view_mode {
            ViewMode::Folder => self.state.play_folder_track(track_idx),
            ViewMode::Queue => self.state.play_queue_index(track_idx),
        };
        if let Some(path) = target {
            self.start_audio(path);
            self.state.save_session();
            cx.notify();
        }
    }

    /// Load and play all tracks recursively inside the current folder on a background thread.
    pub fn play_current_folder(&mut self, cx: &mut Context<Self>) {
        self.load_folder_async(true, cx);
    }

    /// Append all tracks recursively inside the current folder on a background thread.
    pub fn enqueue_current_folder(&mut self, cx: &mut Context<Self>) {
        self.load_folder_async(false, cx);
    }

    fn load_folder_async(&mut self, play_immediately: bool, cx: &mut Context<Self>) {
        let dir = self.state.current_folder.clone();
        self.state.status_message = format!("Scanning audio files in {}...", dir.display());
        cx.notify();

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let tracks = list_tracks_recursive(&dir);
            let _ = tx.send(tracks);
        });

        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                if let Ok(tracks) = rx.try_recv() {
                    let _ = weak.update(cx, |this, cx| {
                        if play_immediately {
                            if let Some(first) = this.state.set_queue_tracks_and_play(tracks) {
                                this.start_audio(first);
                            }
                        } else {
                            this.state.append_queue_tracks(tracks);
                        }
                        this.state.save_session();
                        cx.notify();
                    });
                    break;
                }
            }
        })
        .detach();
    }

    /// Toggle playback of the transport queue; browsing a different tab does not change it.
    pub fn toggle_play_pause(&mut self, cx: &mut Context<Self>) {
        let pending = self.audio_snap.request_id != self.request_id;
        if (pending && self.play_pending)
            || (!pending && (self.audio_snap.is_playing || self.audio_snap.is_paused))
        {
            self.audio.toggle_pause();
            cx.notify();
        } else {
            self.start_or_resume(cx);
        }
    }

    /// Advance to the next track in the transport queue.
    pub fn play_next(&mut self, auto_advance: bool, cx: &mut Context<Self>) {
        if let Some(path) = self.state.next_track(auto_advance) {
            self.start_audio(path);
            self.state.save_session();
        } else if auto_advance {
            self.stop_audio();
        }
        cx.notify();
    }

    /// Go to the previous track in the transport queue.
    pub fn play_prev(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.state.prev_track() {
            self.start_audio(path);
            self.state.save_session();
        }
        cx.notify();
    }

    /// Seek forward or backward by `delta_secs` seconds.
    pub fn seek_relative(&mut self, delta_secs: i64, cx: &mut Context<Self>) {
        let target = clamped_seek(
            self.audio_snap.position,
            delta_secs,
            self.audio_snap.duration,
        );
        if self.audio_snap.request_id == self.request_id {
            self.audio.seek_for_request(self.request_id, target);
        }
        cx.notify();
    }

    /// Adjust volume by `delta` (`-1.0..=1.0`).
    pub fn adjust_volume(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.state.muted_restore_vol = None;
        self.state.volume = (self.state.volume + delta).clamp(0.0, 1.0);
        self.audio.set_volume(self.state.volume);
        self.state.save_session();
        cx.notify();
    }

    /// Begin inline renaming of the currently active queue tab.
    pub fn start_rename_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current_name = self.state.queue().name.clone();
        self.rename_field.update(cx, |field, cx| {
            let _ = field.set_text(current_name, cx);
        });
        self.renaming_queue = true;
        let handle = self.rename_field.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// Save the inline queue rename and return focus to the player.
    pub fn commit_rename_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next_name = self.rename_field.read(cx).text().to_string();
        self.state.rename_active_queue(next_name);
        self.state.save_session();
        self.renaming_queue = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Cancel inline queue renaming and return focus to the player.
    pub fn cancel_rename_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming_queue = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(crate) fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_visible = !self.search_visible;
        if self.search_visible {
            let sf = self.search_field.read(cx).focus_handle(cx);
            window.focus(&sf, cx);
        } else {
            self.clear_search(cx);
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rename_focused = self
            .rename_field
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let key = event.keystroke.key.as_str();
        if key == "escape" && self.menu.is_expanded() {
            self.apply_menu(HeaderMenuIntent::Dismiss, window, cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if key == "escape" && self.search_visible && !rename_focused {
            self.toggle_search(window, cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if window.default_prevented() {
            return;
        }

        if event.keystroke.modifiers.control
            && key == "o"
            && !rename_focused
            && !self
                .search_field
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        {
            self.apply_menu(HeaderMenuIntent::Dismiss, window, cx);
            self.choose_folder(cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }

        if rename_focused {
            match key {
                "enter" => self.commit_rename_queue(window, cx),
                "escape" => self.cancel_rename_queue(window, cx),
                _ => {}
            }
            return;
        }

        let search_focused = self
            .search_field
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);

        if search_focused {
            match key {
                "escape" => {
                    window.focus(&self.focus, cx);
                }
                "enter" => {
                    // Play first fuzzy match immediately on Enter!
                    let first = match self.state.filtered_track_indices() {
                        Some(indices) => indices.first().copied(),
                        None => (self.state.active_view_len() > 0).then_some(0),
                    };
                    if let Some(idx) = first {
                        self.play_visible_track(idx, cx);
                    }
                    window.focus(&self.focus, cx);
                }
                _ => {}
            }
            return;
        }

        if key == "/" || (key == "f" && event.keystroke.modifiers.control) {
            if !self.search_visible {
                self.toggle_search(window, cx);
            } else {
                let sf = self.search_field.read(cx).focus_handle(cx);
                window.focus(&sf, cx);
            }
            return;
        }

        let visible_len = self
            .state
            .filtered_track_indices()
            .map_or_else(|| self.state.active_view_len(), |v| v.len());

        match key {
            "up" | "k" => {
                if let Some(vis) = self.state.move_track_selection(-1, visible_len) {
                    self.track_scroll
                        .scroll_to_item(vis, ScrollStrategy::Nearest);
                    cx.notify();
                }
            }
            "down" | "j" => {
                if let Some(vis) = self.state.move_track_selection(1, visible_len) {
                    self.track_scroll
                        .scroll_to_item(vis, ScrollStrategy::Nearest);
                    cx.notify();
                }
            }
            "pageup" => {
                if let Some(vis) = self.state.move_track_selection(-20, visible_len) {
                    self.track_scroll
                        .scroll_to_item(vis, ScrollStrategy::Nearest);
                    cx.notify();
                }
            }
            "pagedown" => {
                if let Some(vis) = self.state.move_track_selection(20, visible_len) {
                    self.track_scroll
                        .scroll_to_item(vis, ScrollStrategy::Nearest);
                    cx.notify();
                }
            }
            "home" => {
                if visible_len > 0 {
                    self.state.selected_track_vis = Some(0);
                    self.track_scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            }
            "end" => {
                if visible_len > 0 {
                    let last = visible_len - 1;
                    self.state.selected_track_vis = Some(last);
                    self.track_scroll
                        .scroll_to_item(last, ScrollStrategy::Bottom);
                    cx.notify();
                }
            }
            "enter" => {
                if let Some(vis) = self.state.selected_track_vis {
                    let track_idx = match self.state.filtered_track_indices() {
                        Some(indices) => indices.get(vis).copied(),
                        None => (vis < self.state.active_view_len()).then_some(vis),
                    };
                    if let Some(idx) = track_idx {
                        self.play_visible_track(idx, cx);
                    }
                }
            }
            "space" => self.toggle_play_pause(cx),
            "right" => self.seek_relative(5, cx),
            "left" => self.seek_relative(-5, cx),
            "n" => self.play_next(false, cx),
            "p" => self.play_prev(cx),
            "c" => self.jump_to_playing(cx),
            "m" => {
                let vol = self.state.toggle_mute();
                self.audio.set_volume(vol);
                cx.notify();
            }
            _ => {}
        }
    }

    fn apply_menu(
        &mut self,
        intent: HeaderMenuIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let collapsed = self.menu.apply(intent);
        if collapsed {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn render_titlebar(
        &self,
        window: &Window,
        search_width: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        let slot_width = if self.menu.is_expanded() {
            px(184.)
        } else {
            px(0.)
        };
        let menu_region = header_menu_region(
            "player-menu",
            slot_width,
            &self.menu,
            &["File", "Queue", "Playback"],
            div(),
            cx.listener(|this, intent: &HeaderMenuIntent, w, cx| this.apply_menu(*intent, w, cx)),
        );

        titlebar_shell()
            .when(
                client && !window.is_maximized() && !window.is_fullscreen(),
                |d| d.rounded_t_xl(),
            )
            .child(menu_region)
            .child(
                div()
                    .min_w(px(0.))
                    .max_w(px(520.))
                    .child(render_tabs(self, cx)),
            )
            .child(drag_spacer(client).min_w(px(48.)))
            .when(search_width > 0., |d| {
                d.child(
                    div()
                        .w(px(search_width))
                        .flex_none()
                        .overflow_hidden()
                        .child(render_search(self, cx)),
                )
            })
            .child(
                icon_button(
                    "search-toggle",
                    Icon::Search,
                    "Filter tracks (Ctrl+F)",
                    self.search_visible,
                )
                .on_click(cx.listener(|this, _, w, cx| this.toggle_search(w, cx))),
            )
            .when(client, |d| {
                d.child(bd_gui::header_window_buttons(
                    window,
                    cx.listener(|this, _, w, _| {
                        this.state.save_session();
                        w.remove_window();
                    }),
                ))
            })
    }

    fn menu_dropdown(
        &self,
        group: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ghost = ButtonVariant::Ghost;
        let left = match group {
            0 => header_menu_left(1),
            1 => header_menu_left(1) + px(48.),
            _ => header_menu_left(1) + px(110.),
        };
        let mut dropdown = header_menu_dropdown()
            .id("player-menu-dropdown")
            .absolute()
            .left(left)
            .top(px(HEADER_HEIGHT + 4.))
            .w(px(210.))
            .max_h((window.viewport_size().height - px(92.)).max(px(100.)))
            .overflow_y_scroll()
            .occlude();

        match group {
            0 => {
                dropdown =
                    dropdown.child(button_variant("btn-browse-dir", "Open", ghost).on_click(
                        cx.listener(|this, _, w, cx| {
                            this.apply_menu(HeaderMenuIntent::Dismiss, w, cx);
                            this.choose_folder(cx);
                        }),
                    ));
            }
            1 => {
                dropdown =
                    dropdown
                        .child(
                            button_variant("menu-new-queue", "New queue", ghost).on_click(
                                cx.listener(|this, _, w, cx| {
                                    this.apply_menu(HeaderMenuIntent::Dismiss, w, cx);
                                    this.state.create_queue();
                                    this.state.save_session();
                                    cx.notify();
                                }),
                            ),
                        )
                        .when(self.state.view_mode == ViewMode::Queue, |d| {
                            d.child(
                                button_variant("btn-rename-queue", "Rename queue", ghost).on_click(
                                    cx.listener(|this, _, w, cx| {
                                        this.apply_menu(HeaderMenuIntent::Dismiss, w, cx);
                                        this.start_rename_queue(w, cx);
                                    }),
                                ),
                            )
                            .when(!self.state.queue().tracks.is_empty(), |d| {
                                d.child(
                                    button_variant("btn-clear-queue", "Clear queue", ghost)
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            this.apply_menu(HeaderMenuIntent::Dismiss, w, cx);
                                            if this.state.clear_active_queue() {
                                                this.stop_audio();
                                            }
                                            this.state.save_session();
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(self.state.queues.len() > 1, |d| {
                                d.child(
                                    button_variant("btn-delete-queue", "Delete queue", ghost)
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            this.apply_menu(HeaderMenuIntent::Dismiss, w, cx);
                                            let idx = this.state.active_queue;
                                            if this.state.close_queue(idx) {
                                                this.stop_audio();
                                            }
                                            this.state.save_session();
                                            cx.notify();
                                        })),
                                )
                            })
                        });
            }
            _ => {
                dropdown = dropdown
                    .child(
                        button_variant("now-playing-menu", "Go to playing track", ghost).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.apply_menu(HeaderMenuIntent::Dismiss, w, cx);
                                this.jump_to_playing(cx);
                            }),
                        ),
                    )
                    .child(
                        button_variant("seek-back", "Back 10 seconds", ghost).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.apply_menu(HeaderMenuIntent::Dismiss, w, cx);
                                this.seek_relative(-10, cx);
                            }),
                        ),
                    )
                    .child(
                        button_variant("seek-forward", "Forward 10 seconds", ghost).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.apply_menu(HeaderMenuIntent::Dismiss, w, cx);
                                this.seek_relative(10, cx);
                            }),
                        ),
                    );
            }
        }
        dropdown
    }
}

impl gpui::Render for PlayerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let desired_title = if self.audio_snap.is_playing || self.audio_snap.is_paused {
            self.audio_snap
                .current_path
                .as_ref()
                .and_then(|p| p.file_stem())
                .map(|t| format!("{} — bd-player", t.to_string_lossy()))
                .unwrap_or_else(|| "bd-player".into())
        } else {
            "bd-player".into()
        };
        if desired_title != self.last_window_title {
            window.set_window_title(&desired_title);
            self.last_window_title = desired_title;
        }

        let now = Instant::now();
        let reduced = cx.reduce_motion();
        let sidebar_target = if self.sidebar_visible {
            SIDEBAR_EXPANDED_WIDTH
        } else {
            SIDEBAR_COLLAPSED_WIDTH
        };
        let search_target = if self.search_visible { 205. } else { 0. };
        self.sidebar_extent.retarget(
            sidebar_target,
            if reduced { Duration::ZERO } else { MORPH },
            now,
        );
        self.search_extent.retarget(
            search_target,
            if reduced { Duration::ZERO } else { CONTROL },
            now,
        );
        if self.sidebar_extent.moving(now) || self.search_extent.moving(now) {
            window.request_animation_frame();
        }
        let sidebar_width = self
            .sidebar_extent
            .value(now)
            .clamp(SIDEBAR_COLLAPSED_WIDTH, SIDEBAR_EXPANDED_WIDTH);
        let search_width = self.search_extent.value(now).clamp(0., 205.);
        keyboard_group(div().relative())
            .id("bd-player-root")
            .when(
                matches!(window.window_decorations(), Decorations::Client { .. })
                    && !window.is_maximized()
                    && !window.is_fullscreen(),
                |d| d.rounded_xl().overflow_hidden(),
            )
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(self.render_titlebar(window, search_width, cx))
            // Main split: Folder sidebar + Tracks / Multi-Queue pane
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .child(
                        div()
                            .w(px(sidebar_width))
                            .flex_none()
                            .overflow_hidden()
                            .child(render_sidebar(self, sidebar_width, &self.folder_scroll, cx)),
                    )
                    .child(render_tracks_pane(self, &self.track_scroll, cx)),
            )
            // Transport bar
            .child(render_transport(
                self,
                f32::from(window.viewport_size().width),
                cx,
            ))
            // Feedback appears only in response to an operation, without a permanent shortcut strip.
            .when(
                (self.notice_until.is_some() && !self.state.status_message.is_empty())
                    || bd_gui::theme_sync_error(cx).is_some()
                    || self.state.status_message.starts_with("Scanning")
                    || self.state.status_message.starts_with("No audio files"),
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(16.))
                            .bottom(px(110.))
                            .max_w(px(440.))
                            .bg(color(Role::Panel))
                            .rounded_lg()
                            .border_1()
                            .border_color(color(Role::Border))
                            .px_3()
                            .py_2()
                            .text_size(px(11.))
                            .text_color(color(Role::Muted))
                            .truncate()
                            .child(SharedString::from(self.state.status_message.clone()))
                            .when(bd_gui::theme_sync_error(cx).is_some(), |d| {
                                d.child(" · Theme settings unavailable")
                            }),
                    )
                },
            )
            .when(self.menu.is_expanded(), |d| {
                d.child(gpui::deferred(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(HEADER_HEIGHT + 1.))
                        .bottom_0()
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, w, cx| {
                                this.apply_menu(HeaderMenuIntent::Dismiss, w, cx);
                                w.prevent_default();
                                cx.stop_propagation();
                            }),
                        ),
                ))
                .when_some(self.menu.active_group, |d, group| {
                    d.child(gpui::deferred(self.menu_dropdown(group, window, cx)).with_priority(1))
                })
            })
            .children(bd_gui::resize_grips(window))
    }
}
