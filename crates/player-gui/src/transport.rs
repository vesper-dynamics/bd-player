//! Bottom transport bar: Now Playing, seek bar, play/pause/next/prev, shuffle, repeat, volume.

use crate::app::PlayerView;
use bd_gui::{ButtonVariant, Role, button_variant, color};
use bd_player_core::format_time;
use gpui::{Context, Div, FontWeight, ObjectFit, SharedString, div, img, prelude::*, px};
use std::time::Duration;

/// Render the bottom playback transport bar.
pub fn render_transport(view: &PlayerView, cx: &mut Context<PlayerView>) -> Div {
    let snap = &view.audio_snap;
    let current = view.state.queue().current_track();
    let title = current.map_or("Nothing playing", |t| t.title.as_str());
    let subtitle = current.map_or("Select a folder and click any track", |t| {
        t.folder_name.as_str()
    });

    let pos_text = format_time(snap.position);
    let dur_text = snap
        .duration
        .map_or_else(|| "--:--".to_string(), format_time);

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
        .border_color(color(Role::Border))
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
                        .child(render_seek_bar(progress, snap.duration, cx))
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
                        .w(px(44.))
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
                .gap_4()
                // Album art + track info
                .child(
                    div()
                        .w(px(320.))
                        .flex()
                        .items_center()
                        .gap_3()
                        .overflow_hidden()
                        .child(if let Some(ref art) = view.current_art {
                            div()
                                .w(px(44.))
                                .h(px(44.))
                                .flex_none()
                                .rounded_md()
                                .overflow_hidden()
                                .border_1()
                                .border_color(color(Role::Border))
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
                                .rounded_md()
                                .bg(color(Role::Raised))
                                .border_1()
                                .border_color(color(Role::Border))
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
                                        .child(SharedString::from(title.to_string())),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(color(Role::Muted))
                                        .whitespace_nowrap()
                                        .child(SharedString::from(subtitle.to_string())),
                                ),
                        ),
                )
                // Main playback buttons
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            button_variant("btn-prev", "⏮ Prev", ButtonVariant::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.play_prev(cx);
                                })),
                        )
                        .child(
                            button_variant(
                                "btn-play-pause",
                                if snap.is_playing {
                                    "⏸ Pause"
                                } else {
                                    "▶ Play"
                                },
                                ButtonVariant::Primary,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_play_pause(cx);
                            })),
                        )
                        .child(
                            button_variant("btn-next", "Next ⏭", ButtonVariant::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.play_next(false, cx);
                                })),
                        ),
                )
                // Shuffle, Repeat, Volume
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            button_variant(
                                "btn-shuffle",
                                if view.state.shuffle {
                                    "Shuffle: ON"
                                } else {
                                    "Shuffle"
                                },
                                if view.state.shuffle {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                },
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.shuffle = !this.state.shuffle;
                                this.state.save_session();
                                cx.notify();
                            })),
                        )
                        .child(
                            button_variant(
                                "btn-repeat",
                                view.state.repeat.label(),
                                if view.state.repeat != bd_player_core::RepeatMode::Off {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Ghost
                                },
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.repeat = this.state.repeat.next();
                                this.state.save_session();
                                cx.notify();
                            })),
                        )
                        .child(
                            button_variant("btn-vol-down", "−", ButtonVariant::Ghost).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.adjust_volume(-0.1, cx);
                                }),
                            ),
                        )
                        .child(
                            button_variant(
                                "btn-mute",
                                if vol_pct == 0 {
                                    "Muted".to_string()
                                } else {
                                    format!("Vol {vol_pct}%")
                                },
                                ButtonVariant::Secondary,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                let vol = this.state.toggle_mute();
                                this.audio.set_volume(vol);
                                cx.notify();
                            })),
                        )
                        .child(
                            button_variant("btn-vol-up", "+", ButtonVariant::Ghost).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.adjust_volume(0.1, cx);
                                }),
                            ),
                        ),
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

fn render_seek_bar(progress: f32, duration: Option<Duration>, cx: &mut Context<PlayerView>) -> Div {
    let steps = 50usize;
    let filled_steps = ((progress * steps as f32).round() as usize).min(steps);
    let view = cx.entity().clone();

    div().flex_1().h(px(14.)).flex().items_center().child(
        div()
            .flex_1()
            .h(px(6.))
            .rounded_full()
            .bg(color(Role::Raised))
            .overflow_hidden()
            .flex()
            .children((0..steps).map(move |step| {
                let is_filled = step < filled_steps;
                let target_view = view.clone();
                div()
                    .id(("seek-seg", step))
                    .flex_1()
                    .h_full()
                    .cursor_pointer()
                    .when(is_filled, |d| d.bg(color(Role::Accent)))
                    .hover(|d| d.bg(color(Role::Body)))
                    .on_click(move |_, _, cx| {
                        if let Some(total) = duration {
                            let frac = step as f64 / steps as f64;
                            let target = Duration::from_secs_f64(total.as_secs_f64() * frac);
                            target_view.update(cx, |this, cx| {
                                this.audio.seek(target);
                                cx.notify();
                            });
                        }
                    })
            })),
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
