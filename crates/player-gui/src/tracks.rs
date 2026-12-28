//! Main track pane with Folder view and Musicolet-style multi-queue tabs.

use crate::app::PlayerView;
use crate::scrollbar::render_scrollbar;
use bd_gui::{ButtonVariant, Role, button_variant, color, pill, segmented_track};
use bd_player_core::ViewMode;
use gpui::{
    Context, Div, FontWeight, SharedString, UniformListScrollHandle, div, prelude::*, px,
    uniform_list,
};

/// Render the Folder / Multi-Queue tab bar and virtualized track list.
pub fn render_tracks_pane(
    view_ref: &PlayerView,
    scroll: &UniformListScrollHandle,
    cx: &mut Context<PlayerView>,
) -> Div {
    let view_mode = view_ref.state.view_mode;
    let active_queue = view_ref.state.active_queue;
    let filtered = view_ref.state.filtered_track_indices();
    let visible_count = filtered
        .as_ref()
        .map_or_else(|| view_ref.state.active_view_len(), Vec::len);
    let view = cx.entity().clone();

    let mut tab_strip = segmented_track().child(
        pill("tab-folder", "Folder", view_mode == ViewMode::Folder).on_click(cx.listener(
            |this, _, _, cx| {
                this.state.view_mode = ViewMode::Folder;
                cx.notify();
            },
        )),
    );

    for (q_idx, q) in view_ref.state.queues.iter().enumerate() {
        let is_active = view_mode == ViewMode::Queue && active_queue == q_idx;
        let label = format!("{} ({})", q.name, q.tracks.len());
        let id = ("tab-queue", q_idx);
        tab_strip = tab_strip.child(
            div()
                .id(id)
                .px_3()
                .py(px(3.))
                .rounded_md()
                .cursor_pointer()
                .text_size(px(12.5))
                .when(is_active, |d| {
                    d.bg(color(Role::Focus)).text_color(color(Role::Body))
                })
                .when(!is_active, |d| {
                    d.text_color(color(Role::Muted))
                        .hover(|h| h.bg(color(Role::Hover)).text_color(color(Role::Body)))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state.active_queue = q_idx;
                    this.state.view_mode = ViewMode::Queue;
                    this.renaming_queue = false;
                    cx.notify();
                }))
                .child(SharedString::from(label)),
        );
    }

    let can_delete_queue = view_ref.state.queues.len() > 1;
    let queue_non_empty = !view_ref.state.queue().tracks.is_empty();

    div()
        .flex_1()
        .h_full()
        .flex()
        .flex_col()
        .bg(bd_gui::canvas_bg())
        // Tab bar + "+ Queue" button + track count
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_2()
                .bg(color(Role::Raised))
                .border_b_1()
                .border_color(color(Role::Border))
                .child(div().flex().items_center().gap_2().child(tab_strip).child(
                    button_variant("btn-new-queue", "+ New Queue", ButtonVariant::Ghost).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.state.create_queue();
                            this.state.save_session();
                            cx.notify();
                        }),
                    ),
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(240.)).child(view_ref.search_field.clone()))
                        .when(!view_ref.state.search_query.is_empty(), |d| {
                            d.child(
                                button_variant("btn-clear-search", "×", ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_search(cx);
                                    })),
                            )
                        })
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(color(Role::Muted))
                                .child(format!("{visible_count} track(s)")),
                        ),
                ),
        )
        // Queue management bar when viewing a queue tab
        .when(view_mode == ViewMode::Queue, |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py(px(5.))
                    .bg(color(Role::Panel))
                    .border_b_1()
                    .border_color(color(Role::Border))
                    .child(if view_ref.renaming_queue {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(px(180.)).child(view_ref.rename_field.clone()))
                            .child(
                                button_variant("btn-rename-save", "Save", ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.commit_rename_queue(w, cx);
                                    })),
                            )
                            .child(
                                button_variant("btn-rename-cancel", "Cancel", ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.cancel_rename_queue(w, cx);
                                    })),
                            )
                    } else {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                button_variant("btn-rename-queue", "Rename", ButtonVariant::Ghost)
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        this.start_rename_queue(w, cx);
                                    })),
                            )
                            .when(queue_non_empty, |bar| {
                                bar.child(
                                    button_variant(
                                        "btn-clear-queue",
                                        "Clear Queue",
                                        ButtonVariant::Ghost,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            if this.state.clear_active_queue() {
                                                this.stop_audio();
                                            }
                                            this.state.save_session();
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                            .when(can_delete_queue, |bar| {
                                bar.child(
                                    button_variant(
                                        "btn-delete-queue",
                                        "Delete Queue",
                                        ButtonVariant::Ghost,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            let idx = this.state.active_queue;
                                            if this.state.close_queue(idx) {
                                                this.stop_audio();
                                            }
                                            this.state.save_session();
                                            cx.notify();
                                        },
                                    )),
                                )
                            })
                    })
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(color(Role::Muted))
                            .child("Use ↑ / ↓ on rows to reorder"),
                    ),
            )
        })
        // Virtualized track list + vertical jump/scroll rail
        .child(
            div()
                .flex_1()
                .w_full()
                .flex()
                .overflow_hidden()
                .child(
                    div().flex_1().h_full().overflow_hidden().child(
                        uniform_list("track-list", visible_count, move |range, _, cx| {
                            let entity = view.read(cx);
                            let playing_path =
                                if entity.audio_snap.is_playing || entity.audio_snap.is_paused {
                                    entity.audio_snap.current_path.as_ref()
                                } else {
                                    None
                                };
                            let selected_vis = entity.state.selected_track_vis;
                            let mode = entity.state.view_mode;
                            let source = match mode {
                                ViewMode::Folder => &entity.state.folder_tracks,
                                ViewMode::Queue => &entity.state.queue().tracks,
                            };

                            range
                                .map(|vis_idx| {
                                    let track_idx = filtered
                                        .as_ref()
                                        .map_or(vis_idx, |indices| indices[vis_idx]);
                                    let track = &source[track_idx];
                                    let is_playing = playing_path == Some(&track.path)
                                        && (mode == ViewMode::Folder
                                            || (entity.state.active_queue
                                                == entity.state.playback_queue_index()
                                                && entity.state.playback_queue().current_index
                                                    == Some(track_idx)));
                                    let is_selected = selected_vis == Some(vis_idx);
                                    let striped = vis_idx % 2 == 1;
                                    let title = track.title.clone();
                                    let folder = track.folder_name.clone();
                                    let fmt = track.format.clone();
                                    let track_clone = track.clone();
                                    let track_next = track.clone();
                                    let queue_len = source.len();
                                    let view_play = view.clone();
                                    let view_next = view.clone();
                                    let view_up = view.clone();
                                    let view_down = view.clone();
                                    let view_act = view.clone();

                                    let bg = if is_playing || is_selected {
                                        color(Role::Focus)
                                    } else if striped {
                                        color(Role::Raised)
                                    } else {
                                        bd_gui::canvas_bg()
                                    };

                                    div()
                                        .id(("track-row", vis_idx))
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .w_full()
                                        .h(px(32.))
                                        .px_3()
                                        .bg(bg)
                                        .border_b_1()
                                        .border_color(color(Role::Border))
                                        .cursor_pointer()
                                        .text_size(px(12.5))
                                        .text_color(if is_playing {
                                            color(Role::Accent)
                                        } else {
                                            color(Role::Body)
                                        })
                                        .hover(|d| d.bg(color(Role::Hover)))
                                        .on_click(move |_, _, cx| {
                                            view_play.update(cx, |this, cx| {
                                                this.play_visible_track(track_idx, cx);
                                            });
                                        })
                                        // Playing glyph or row number
                                        .child(
                                            div()
                                                .w(px(52.))
                                                .flex_none()
                                                .whitespace_nowrap()
                                                .text_size(px(11.5))
                                                .text_color(if is_playing {
                                                    color(Role::Accent)
                                                } else {
                                                    color(Role::Muted)
                                                })
                                                .child(if is_playing {
                                                    "▶".to_string()
                                                } else {
                                                    format!("{}", track_idx + 1)
                                                }),
                                        )
                                        // Track title
                                        .child(
                                            div()
                                                .flex_1()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .when(is_playing, |d| {
                                                    d.font_weight(FontWeight::SEMIBOLD)
                                                })
                                                .child(SharedString::from(title)),
                                        )
                                        // Parent folder label in Queue mode
                                        .when(mode == ViewMode::Queue, |d| {
                                            d.child(
                                                div()
                                                    .w(px(160.))
                                                    .flex_none()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_size(px(11.5))
                                                    .text_color(color(Role::Muted))
                                                    .child(SharedString::from(folder)),
                                            )
                                        })
                                        // Format badge
                                        .child(
                                            div()
                                                .w(px(44.))
                                                .flex_none()
                                                .text_size(px(10.5))
                                                .text_color(color(Role::Muted))
                                                .child(SharedString::from(fmt)),
                                        )
                                        // Row actions: Folder -> Next / +Q; Queue -> ↑ / ↓ / ×
                                        .when(mode == ViewMode::Folder, |row| {
                                            row.child(
                                                div()
                                                    .id(("track-next", vis_idx))
                                                    .px_2()
                                                    .py(px(2.))
                                                    .rounded_sm()
                                                    .text_size(px(11.))
                                                    .text_color(color(Role::Muted))
                                                    .hover(|h| {
                                                        h.bg(color(Role::Raised))
                                                            .text_color(color(Role::Accent))
                                                    })
                                                    .on_click(move |_, _, cx| {
                                                        cx.stop_propagation();
                                                        let t = track_next.clone();
                                                        view_next.update(cx, |this, cx| {
                                                            this.state.enqueue_play_next(t);
                                                            this.state.save_session();
                                                            cx.notify();
                                                        });
                                                    })
                                                    .child("Next"),
                                            )
                                        })
                                        .when(mode == ViewMode::Queue, |row| {
                                            row.child(
                                                div()
                                                    .id(("track-up", vis_idx))
                                                    .px(px(5.))
                                                    .py(px(2.))
                                                    .rounded_sm()
                                                    .text_size(px(11.))
                                                    .text_color(if track_idx > 0 {
                                                        color(Role::Muted)
                                                    } else {
                                                        color(Role::Border)
                                                    })
                                                    .when(track_idx > 0, |d| {
                                                        d.hover(|h| {
                                                            h.bg(color(Role::Raised))
                                                                .text_color(color(Role::Body))
                                                        })
                                                        .on_click(move |_, _, cx| {
                                                            cx.stop_propagation();
                                                            view_up.update(cx, |this, cx| {
                                                                this.state.move_queue_track(
                                                                    track_idx, -1,
                                                                );
                                                                this.state.save_session();
                                                                cx.notify();
                                                            });
                                                        })
                                                    })
                                                    .child("↑"),
                                            )
                                            .child(
                                                div()
                                                    .id(("track-down", vis_idx))
                                                    .px(px(5.))
                                                    .py(px(2.))
                                                    .rounded_sm()
                                                    .text_size(px(11.))
                                                    .text_color(if track_idx + 1 < queue_len {
                                                        color(Role::Muted)
                                                    } else {
                                                        color(Role::Border)
                                                    })
                                                    .when(track_idx + 1 < queue_len, |d| {
                                                        d.hover(|h| {
                                                            h.bg(color(Role::Raised))
                                                                .text_color(color(Role::Body))
                                                        })
                                                        .on_click(move |_, _, cx| {
                                                            cx.stop_propagation();
                                                            view_down.update(cx, |this, cx| {
                                                                this.state
                                                                    .move_queue_track(track_idx, 1);
                                                                this.state.save_session();
                                                                cx.notify();
                                                            });
                                                        })
                                                    })
                                                    .child("↓"),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id(("track-act", vis_idx))
                                                .px_2()
                                                .py(px(2.))
                                                .rounded_sm()
                                                .text_size(px(11.))
                                                .text_color(color(Role::Muted))
                                                .hover(|h| {
                                                    h.bg(color(Role::Raised))
                                                        .text_color(color(Role::Body))
                                                })
                                                .on_click(move |_, _, cx| {
                                                    cx.stop_propagation();
                                                    let t = track_clone.clone();
                                                    view_act.update(cx, |this, cx| {
                                                        if mode == ViewMode::Folder {
                                                            this.state.enqueue_track(t);
                                                        } else {
                                                            if this
                                                                .state
                                                                .remove_from_queue(track_idx)
                                                            {
                                                                this.stop_audio();
                                                            }
                                                        }
                                                        this.state.save_session();
                                                        cx.notify();
                                                    });
                                                })
                                                .child(if mode == ViewMode::Folder {
                                                    "+Q"
                                                } else {
                                                    "×"
                                                }),
                                        )
                                })
                                .collect()
                        })
                        .track_scroll(scroll)
                        .size_full(),
                    ),
                )
                .child(render_scrollbar(
                    "track-scroll",
                    scroll.clone(),
                    view_ref.track_scrollbar.clone(),
                    cx,
                )),
        )
}
