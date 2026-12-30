//! Bottom transport bar: Now Playing, seek bar, play/pause/next/prev, shuffle, repeat, volume.

use crate::app::PlayerView;
use bd_gui::{ButtonVariant, Icon, Role, Shape, button_variant, color, icon_button, icon_view};
use bd_player_core::format_time;
use gpui::{
    Bounds, Context, Div, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, SharedString, Stateful, canvas, div, fill, img, point, prelude::*, px, size,
};
use std::time::Duration;

/// Render the bottom playback transport bar.
pub fn render_transport(view: &PlayerView, cx: &mut Context<PlayerView>) -> Div {
    let snap = &view.audio_snap;
    // Audio-thread snapshot is the source of truth, even while browsing another queue.
    let (title, subtitle) = if let Some(path) = snap
        .current_path
        .as_ref()
        .filter(|_| snap.is_playing || snap.is_paused)
    {
        (
            path.file_stem().map_or_else(
                || "Unknown track".into(),
                |s| s.to_string_lossy().into_owned(),
            ),
            path.parent()
                .and_then(|p| p.file_name())
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        )
    } else if let Some(track) = view.state.playback_queue().current_track() {
        (format!("Ready: {}", track.title), track.folder_name.clone())
    } else {
        (
            "Nothing playing".into(),
            "Select a folder and click any track".into(),
        )
    };

    let pos_text = format_time(snap.position);
    let dur_text = match snap.duration {
        Some(total) => {
            let rem = total.saturating_sub(snap.position);
            format!("-{} / {}", format_time(rem), format_time(total))
        }
        None => "--:--".to_string(),
    };

    let progress = snap
        .duration
        .map(|d| {
            let total = d.as_secs_f32().max(0.001);
            (snap.position.as_secs_f32() / total).clamp(0.0, 1.0)
        })
        .unwrap_or(0.0);

    let vol_pct = (view.state.volume * 100.0).round() as u32;

    div()
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(color(Role::Panel))
        .border_t_1()
        .border_color(color(Role::Border).opacity(0.45))
        .px_4()
        .py_2()
        .gap_2()
        // Seek / progress bar row
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w(px(40.))
                        .text_size(px(11.5))
                        .text_color(color(Role::Muted))
                        .child(pos_text),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            button_variant("seek-back", "-10s", ButtonVariant::Ghost).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.seek_relative(-10, cx);
                                }),
                            ),
                        )
                        .child(render_seek_bar(view, progress, snap.duration, cx))
                        .child(
                            button_variant("seek-fwd", "+10s", ButtonVariant::Ghost).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.seek_relative(10, cx);
                                }),
                            ),
                        ),
                )
                .child(
                    div()
                        .w(px(96.))
                        .flex()
                        .justify_end()
                        .whitespace_nowrap()
                        .text_size(px(11.5))
                        .text_color(color(Role::Muted))
                        .child(dur_text),
                ),
        )
        // Controls row: Track info | Transport | Shuffle/Repeat/Volume
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                // Album art + track info (click to jump directly to playing track)
                .child(
                    div()
                        .id("now-playing-jump")
                        .flex_1()
                        .min_w(px(160.))
                        .px_1()
                        .py(px(2.))
                        .rounded_lg()
                        .flex()
                        .items_center()
                        .gap_3()
                        .overflow_hidden()
                        .cursor_pointer()
                        .hover(|d| d.bg(color(Role::Hover)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.jump_to_playing(cx);
                        }))
                        .child(if let Some(ref art) = view.current_art {
                            div()
                                .w(px(44.))
                                .h(px(44.))
                                .flex_none()
                                .rounded_lg()
                                .overflow_hidden()
                                .border_1()
                                .border_color(color(Role::Border).opacity(0.45))
                                .child(
                                    img(art.clone())
                                        .w_full()
                                        .h_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                        } else {
                            div()
                                .w(px(44.))
                                .h(px(44.))
                                .flex_none()
                                .rounded_lg()
                                .bg(color(Role::Raised))
                                .border_1()
                                .border_color(color(Role::Border).opacity(0.45))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(16.))
                                .text_color(color(Role::Muted))
                                .child("♪")
                        })
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(Role::Body))
                                        .whitespace_nowrap()
                                        .child(SharedString::from(title.clone())),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(color(Role::Muted))
                                        .whitespace_nowrap()
                                        .child(SharedString::from(subtitle.clone())),
                                ),
                        ),
                )
                // Main playback buttons (icon-first Material Symbols Rounded)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            icon_button("btn-prev", Icon::SkipPrevious, "Previous track", false)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.play_prev(cx);
                                })),
                        )
                        .child(
                            div()
                                .id("btn-play-pause")
                                .role(gpui::Role::Button)
                                .aria_label(if snap.is_playing { "Pause" } else { "Play" })
                                .tab_index(0)
                                .focus_visible(|d| d.border_2().border_color(color(Role::Accent)))
                                .size(px(38.))
                                .rounded(Shape::full())
                                .bg(color(Role::Focus))
                                .border_1()
                                .border_color(color(Role::Accent).opacity(0.55))
                                .hover(|d| d.bg(color(Role::Hover)))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon_view(
                                    if snap.is_playing {
                                        Icon::Pause
                                    } else {
                                        Icon::Play
                                    },
                                    22.,
                                    Role::Accent,
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_play_pause(cx);
                                })),
                        )
                        .child(
                            icon_button("btn-next", Icon::SkipNext, "Next track", false).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.play_next(false, cx);
                                }),
                            ),
                        ),
                )
                // Shuffle, Repeat, Volume
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            icon_button(
                                "btn-shuffle",
                                Icon::Shuffle,
                                if view.state.shuffle {
                                    "Shuffle on"
                                } else {
                                    "Shuffle off"
                                },
                                view.state.shuffle,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.shuffle = !this.state.shuffle;
                                this.state.save_session();
                                cx.notify();
                            })),
                        )
                        .child(
                            icon_button(
                                "btn-repeat",
                                if view.state.repeat == bd_player_core::RepeatMode::Track {
                                    Icon::RepeatOne
                                } else {
                                    Icon::Repeat
                                },
                                view.state.repeat.label(),
                                view.state.repeat != bd_player_core::RepeatMode::Off,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.repeat = this.state.repeat.next();
                                this.state.save_session();
                                cx.notify();
                            })),
                        )
                        .child(
                            icon_button(
                                "btn-mute",
                                if vol_pct == 0 {
                                    Icon::SpeakerMuted
                                } else {
                                    Icon::Speaker
                                },
                                if vol_pct == 0 { "Unmute" } else { "Mute" },
                                false,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                let vol = this.state.toggle_mute();
                                this.audio.set_volume(vol);
                                cx.notify();
                            })),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(color(Role::Muted))
                                .child(format!("{vol_pct}%")),
                        )
                        .child(render_volume_slider(view, view.state.volume, cx)),
                ),
        )
        // Error banner if audio device or decode reported an error
        .when_some(snap.last_error.clone(), |d, err| {
            d.child(
                div()
                    .text_size(px(11.5))
                    .text_color(color(Role::Error))
                    .child(SharedString::from(err)),
            )
        })
}

fn render_seek_bar(
    view: &PlayerView,
    progress: f32,
    duration: Option<Duration>,
    cx: &mut Context<PlayerView>,
) -> Stateful<Div> {
    let request_id = view.audio_snap.request_id;
    let bounds_prepaint = view.seek_bounds.clone();
    let bounds_down = view.seek_bounds.clone();
    let bounds_move = view.seek_bounds.clone();
    let dragging_down = view.dragging_seek.clone();
    let dragging_move = view.dragging_seek.clone();
    let dragging_up = view.dragging_seek.clone();
    let dragging_up_out = view.dragging_seek.clone();

    div()
        .id("seek-bar-track")
        .flex_1()
        .h(px(18.))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                let Some(total) = duration else {
                    return;
                };
                let bounds = bounds_down.get();
                let w = f32::from(bounds.size.width);
                if w <= 1.0 {
                    return;
                }
                dragging_down.set(true);
                let frac = ((f32::from(event.position.x) - f32::from(bounds.origin.x)) / w)
                    .clamp(0.0, 1.0);
                let target = Duration::from_secs_f64(total.as_secs_f64() * f64::from(frac));
                this.audio.seek_for_request(request_id, target);
                cx.notify();
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                if !dragging_move.get() {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    dragging_move.set(false);
                    return;
                }
                let Some(total) = duration else {
                    return;
                };
                let bounds = bounds_move.get();
                let w = f32::from(bounds.size.width);
                if w <= 1.0 {
                    return;
                }
                let frac = ((f32::from(event.position.x) - f32::from(bounds.origin.x)) / w)
                    .clamp(0.0, 1.0);
                let target = Duration::from_secs_f64(total.as_secs_f64() * f64::from(frac));
                this.audio.seek_for_request(request_id, target);
                cx.notify();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |_this, _event: &MouseUpEvent, _window, _cx| {
                dragging_up.set(false);
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |_this, _event: &MouseUpEvent, _window, _cx| {
                dragging_up_out.set(false);
            }),
        )
        .child(
            canvas(
                move |bounds, _window, _cx| {
                    bounds_prepaint.set(bounds);
                },
                move |bounds, (), window, _cx| {
                    let track_h = px(6.);
                    let track_y = bounds.origin.y + (bounds.size.height - track_h) * 0.5;
                    let track_bounds = Bounds::new(
                        point(bounds.origin.x, track_y),
                        size(bounds.size.width, track_h),
                    );
                    window.paint_quad(fill(track_bounds, color(Role::Raised)).corner_radii(px(3.)));

                    let clamped = progress.clamp(0.0, 1.0);
                    let fill_w = bounds.size.width * clamped;
                    if fill_w > px(0.5) {
                        let fill_bounds =
                            Bounds::new(point(bounds.origin.x, track_y), size(fill_w, track_h));
                        window.paint_quad(
                            fill(fill_bounds, color(Role::Accent)).corner_radii(px(3.)),
                        );
                    }

                    if duration.is_some() {
                        let knob = px(12.);
                        let knob_x = (bounds.origin.x + fill_w - knob * 0.5)
                            .clamp(bounds.origin.x, bounds.origin.x + bounds.size.width - knob);
                        let knob_y = bounds.origin.y + (bounds.size.height - knob) * 0.5;
                        let knob_bounds = Bounds::new(point(knob_x, knob_y), size(knob, knob));
                        window
                            .paint_quad(fill(knob_bounds, color(Role::Body)).corner_radii(px(6.)));
                    }
                },
            )
            .size_full(),
        )
}

fn render_volume_slider(
    view: &PlayerView,
    volume: f32,
    cx: &mut Context<PlayerView>,
) -> Stateful<Div> {
    let bounds_prepaint = view.vol_bounds.clone();
    let bounds_down = view.vol_bounds.clone();
    let bounds_move = view.vol_bounds.clone();
    let dragging_down = view.dragging_vol.clone();
    let dragging_move = view.dragging_vol.clone();
    let dragging_up = view.dragging_vol.clone();
    let dragging_up_out = view.dragging_vol.clone();

    div()
        .id("volume-slider-track")
        .w(px(96.))
        .h(px(18.))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                let bounds = bounds_down.get();
                let w = f32::from(bounds.size.width);
                if w <= 1.0 {
                    return;
                }
                dragging_down.set(true);
                let frac = ((f32::from(event.position.x) - f32::from(bounds.origin.x)) / w)
                    .clamp(0.0, 1.0);
                this.set_volume(frac, false, cx);
            }),
        )
        .on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                if !dragging_move.get() {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    dragging_move.set(false);
                    return;
                }
                let bounds = bounds_move.get();
                let w = f32::from(bounds.size.width);
                if w <= 1.0 {
                    return;
                }
                let frac = ((f32::from(event.position.x) - f32::from(bounds.origin.x)) / w)
                    .clamp(0.0, 1.0);
                this.set_volume(frac, false, cx);
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _event: &MouseUpEvent, _window, cx| {
                if dragging_up.replace(false) {
                    this.state.save_session();
                    cx.notify();
                }
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |this, _event: &MouseUpEvent, _window, cx| {
                if dragging_up_out.replace(false) {
                    this.state.save_session();
                    cx.notify();
                }
            }),
        )
        .child(
            canvas(
                move |bounds, _window, _cx| {
                    bounds_prepaint.set(bounds);
                },
                move |bounds, (), window, _cx| {
                    let track_h = px(5.);
                    let track_y = bounds.origin.y + (bounds.size.height - track_h) * 0.5;
                    let track_bounds = Bounds::new(
                        point(bounds.origin.x, track_y),
                        size(bounds.size.width, track_h),
                    );
                    window
                        .paint_quad(fill(track_bounds, color(Role::Raised)).corner_radii(px(2.5)));

                    let clamped = volume.clamp(0.0, 1.0);
                    let fill_w = bounds.size.width * clamped;
                    if fill_w > px(0.5) {
                        let fill_bounds =
                            Bounds::new(point(bounds.origin.x, track_y), size(fill_w, track_h));
                        window.paint_quad(
                            fill(fill_bounds, color(Role::Accent)).corner_radii(px(2.5)),
                        );
                    }

                    let knob = px(11.);
                    let knob_x = (bounds.origin.x + fill_w - knob * 0.5)
                        .clamp(bounds.origin.x, bounds.origin.x + bounds.size.width - knob);
                    let knob_y = bounds.origin.y + (bounds.size.height - knob) * 0.5;
                    let knob_bounds = Bounds::new(point(knob_x, knob_y), size(knob, knob));
                    window.paint_quad(fill(knob_bounds, color(Role::Body)).corner_radii(px(5.5)));
                },
            )
            .size_full(),
        )
}

/// Helper to compute a clamped relative seek target.
#[must_use]
pub fn clamped_seek(current: Duration, delta_secs: i64, max_dur: Option<Duration>) -> Duration {
    let next = if delta_secs >= 0 {
        current.saturating_add(Duration::from_secs(delta_secs as u64))
    } else {
        current.saturating_sub(Duration::from_secs(delta_secs.unsigned_abs()))
    };
    if let Some(limit) = max_dur {
        next.min(limit)
    } else {
        next
    }
}
