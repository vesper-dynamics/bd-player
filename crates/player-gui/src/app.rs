//! Root GPUI view wiring titlebar, folder sidebar, multi-queue tracks, and audio polling.

use crate::sidebar::render_sidebar;
use crate::tracks::render_tracks_pane;
use crate::transport::{clamped_seek, render_transport};
use crate::{
    mpris::{Action, Handle as MprisHandle, Projection},
    scrollbar::ScrollbarState,
};
use bd_gui::{
    ButtonVariant, Role, TextField, button_variant, color, drag_spacer, pill, titlebar_shell,
};
use bd_player_core::{
    ArtFormat, AudioEngine, AudioSnapshot, PlayerState, ViewMode, list_tracks_recursive,
    load_album_art,
};
use gpui::{
    Bounds, Context, Decorations, Entity, FocusHandle, Focusable, FontWeight, Image, ImageFormat,
    KeyDownEvent, MouseButton, PathPromptOptions, Pixels, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window, div, prelude::*, px,
};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Duration;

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
        let state = PlayerState::new(initial_dir);
        let audio = AudioEngine::start(state.volume);
        let audio_snap = audio.snapshot();
        let mpris = MprisHandle::start(Projection::read(&audio_snap, &state));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let search_field = cx.new(|cx| {
            TextField::new(
                "Fuzzy filter",
                "Fuzzy filter tracks & folders (/)…",
                "",
                512,
                cx,
            )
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
            current_art: None,
            folder_scrollbar: ScrollbarState::new(),
            track_scrollbar: ScrollbarState::new(),
            seek_bounds: Rc::new(Cell::new(Bounds::default())),
            dragging_seek: Rc::new(Cell::new(false)),
            vol_bounds: Rc::new(Cell::new(Bounds::default())),
            dragging_vol: Rc::new(Cell::new(false)),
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

        // Preload art and scroll to last active track from saved session so Space resumes immediately.
        if let Some(last_path) = view.state.queue().current_track().map(|t| t.path.clone()) {
            view.load_artwork_for(Some(last_path.clone()));
            if let Some(idx) = view
                .state
                .folder_tracks
                .iter()
                .position(|t| t.path == last_path)
            {
                view.state.selected_track_vis = Some(idx);
                view.track_scroll
                    .scroll_to_item(idx, ScrollStrategy::Center);
            }
        }
        view
    }

    fn poll_audio(&mut self, cx: &mut Context<Self>) {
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
                    this.state.open_folder(target);
                    this.state.view_mode = ViewMode::Folder;
                    this.state.save_session();
                    cx.notify();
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
                    let first = self
                        .state
                        .filtered_track_indices()
                        .and_then(|v| v.first().copied())
                        .or_else(|| (self.state.active_view_len() > 0).then_some(0));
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
            let sf = self.search_field.read(cx).focus_handle(cx);
            window.focus(&sf, cx);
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
                    let track_idx = self
                        .state
                        .filtered_track_indices()
                        .and_then(|v| v.get(vis).copied())
                        .unwrap_or(vis);
                    self.play_visible_track(track_idx, cx);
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

    fn render_titlebar(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        let controls = window.window_controls();
        let maximized = window.is_maximized();
        let theme_label = if bd_gui::theme_sync_error(cx).is_some() {
            "Theme settings!"
        } else {
            bd_gui::active_theme().label()
        };

        let brand = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .h_full()
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(Role::Body))
                    .child("bd-player"),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(color(Role::Muted))
                    .child("Folder-first offline music player"),
            )
            .when(client, |d| {
                d.on_mouse_down(MouseButton::Left, |event, window, _| {
                    if event.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
                .on_mouse_down(MouseButton::Right, |e, w, _| w.show_window_menu(e.position))
            });

        titlebar_shell()
            .child(brand)
            .child(drag_spacer(client))
            .child(
                pill("btn-theme", theme_label, false).on_click(cx.listener(|_, _, _, cx| {
                    bd_gui::theme_sync::choose_next_shared_theme(cx);
                    cx.notify();
                })),
            )
            .when(client, |d| {
                d.child(div().mx_1().h(px(14.)).w(px(1.)).bg(color(Role::Border)))
                    .when(controls.minimize, |d| {
                        d.child(
                            button_variant("win-min", "—", ButtonVariant::Ghost)
                                .on_click(|_, w, _| w.minimize_window()),
                        )
                    })
                    .when(controls.maximize, |d| {
                        d.child(
                            button_variant(
                                "win-max",
                                if maximized { "❐" } else { "□" },
                                ButtonVariant::Ghost,
                            )
                            .on_click(|_, w, _| w.zoom_window()),
                        )
                    })
                    .child(
                        button_variant("win-close", "×", ButtonVariant::Ghost)
                            .hover(|s| s.bg(color(Role::Error)).text_color(color(Role::Body)))
                            .on_click(cx.listener(|this, _, w, _| {
                                this.state.save_session();
                                w.remove_window();
                            })),
                    )
            })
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

        div()
            .id("bd-player-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(bd_gui::canvas_bg())
            .text_color(color(Role::Body))
            .child(self.render_titlebar(window, cx))
            // Main split: Folder sidebar + Tracks / Multi-Queue pane
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .child(render_sidebar(self, &self.folder_scroll, cx))
                    .child(render_tracks_pane(self, &self.track_scroll, cx)),
            )
            // Transport bar
            .child(render_transport(self, cx))
            // Status footer
            .child(
                div()
                    .h(px(24.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .bg(bd_gui::canvas_bg())
                    .border_t_1()
                    .border_color(color(Role::Border))
                    .text_size(px(11.))
                    .text_color(color(Role::Muted))
                    .child(SharedString::from(self.state.status_message.clone()))
                    .child(
                        "Space: Play/Pause · ←/→: Seek ±5s · N/P: Next/Prev · C: Current · M: Mute",
                    ),
            )
            .children(bd_gui::resize_grips(window))
    }
}
