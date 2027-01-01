//! Main track pane with Folder view and Musicolet-style multi-queue tabs.

use crate::app::PlayerView;
use crate::scrollbar::render_scrollbar;
use bd_gui::{ButtonVariant, Icon, Role, button_variant, color, icon_button, icon_view, row};
use bd_player_core::ViewMode;
use gpui::{
    Context, Div, FontWeight, SharedString, UniformListScrollHandle, div, prelude::*, px,
    uniform_list,
};

/// Folder and queue tabs, styled consistently and scrollable when many queues are present.
pub fn render_tabs(view_ref: &PlayerView, cx: &mut Context<PlayerView>) -> Div {
    let view_mode = view_ref.state.view_mode;
    let active_queue = view_ref.state.active_queue;
    let folder_active = view_mode == ViewMode::Folder;
    let folder_label = view_ref
        .state
        .current_folder
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Folder")
        .to_string();

    let mut tab_strip = row().gap_1().child(
        div()
            .id("tab-folder")
            .role(gpui::Role::Button)
            .aria_label(folder_label.clone())
            .aria_selected(folder_active)
            .tab_index(0)
            .focus_visible(|d| d.border_1().border_color(color(Role::Accent)))
            .flex_none()
            .max_w(px(175.))
            .truncate()
            .px_2()
            .py(px(3.))
            .rounded_md()
            .cursor_pointer()
            .text_size(px(12.5))
            .when(folder_active, |d| {
                d.bg(color(Role::Focus)).text_color(color(Role::Body))
            })
            .when(!folder_active, |d| {
                d.text_color(color(Role::Muted))
                    .hover(|h| h.bg(color(Role::Hover)).text_color(color(Role::Body)))
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.view_mode = ViewMode::Folder;
                this.menu.dismiss();
                this.renaming_queue = false;
                cx.notify();
            }))
            .child(SharedString::from(folder_label)),
    );

    for (q_idx, q) in view_ref.state.queues.iter().enumerate() {
        let is_active = view_mode == ViewMode::Queue && active_queue == q_idx;
        let label = format!("{} ({})", q.name, q.tracks.len());
        let id = ("tab-queue", q_idx);
        tab_strip = tab_strip.child(
            div()
                .id(id)
                .role(gpui::Role::Button)
                .aria_label(label.clone())
                .aria_selected(is_active)
                .tab_index(0)
                .focus_visible(|d| d.border_1().border_color(color(Role::Accent)))
                .flex_none()
                .max_w(px(175.))
                .truncate()
                .px_2()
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
                    this.menu.dismiss();
                    cx.notify();
                }))
                .child(SharedString::from(label)),
        );
    }

    row()
        .min_w(px(0.))
        .gap_1()
        .child(
            div()
                .id("queue-tabs")
                .min_w(px(0.))
                .flex_1()
                .overflow_x_scroll()
                .child(tab_strip),
        )
        .child(
            icon_button("btn-new-queue", Icon::Plus, "New queue", false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.state.create_queue();
                    this.state.save_session();
                    cx.notify();
                },
            )),
        )
}

/// Shared visible search field; remains available on compact windows.
pub fn render_search(view_ref: &PlayerView, cx: &mut Context<PlayerView>) -> Div {
    row()
        .min_w(px(0.))
        .gap_1()
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .child(view_ref.search_field.clone()),
        )
        .when(!view_ref.state.search_query.is_empty(), |d| {
            d.child(
                icon_button("btn-clear-search", Icon::Close, "Clear filter", false)
                    .on_click(cx.listener(|this, _, _, cx| this.clear_search(cx))),
            )
        })
}

/// Render the virtualized track list; tabs and search live in the unified header.
pub fn render_tracks_pane(
    view_ref: &PlayerView,
    scroll: &UniformListScrollHandle,
    cx: &mut Context<PlayerView>,
) -> Div {
    let view_mode = view_ref.state.view_mode;
    let filtered = view_ref.state.filtered_track_indices();
    let total_count = view_ref.state.active_view_len();
    let visible_count = filtered.as_ref().map_or(total_count, Vec::len);
    let searching = !view_ref.state.search_query.is_empty();
    let view = cx.entity().clone();

    div()
        .flex_1()
        .min_w(px(0.))
        .h_full()
        .flex()
        .flex_col()
        .bg(bd_gui::canvas_bg())
        .when(
            view_mode == ViewMode::Queue && view_ref.renaming_queue,
            |d| {
                d.child(
                    row()
                        .px_2()
                        .py_1()
                        .gap_1()
                        .child(div().w(px(180.)).child(view_ref.rename_field.clone()))
                        .child(
                            button_variant("btn-rename-save", "Save", ButtonVariant::Primary)
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.commit_rename_queue(w, cx)),
                                ),
                        )
                        .child(
                            button_variant("btn-rename-cancel", "Cancel", ButtonVariant::Ghost)
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.cancel_rename_queue(w, cx)),
                                ),
                        ),
                )
            },
        )
        // Virtualized track list + vertical jump/scroll rail (or truthful loading indicator)
        .when(
            view_ref.folder_loading && view_mode == ViewMode::Folder && visible_count == 0,
            |d| {
                d.child(
                    div()
                        .flex_1()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.))
                        .text_color(color(Role::Muted))
                        .child("Loading…"),
                )
            },
        )
        .when(
            !(view_ref.folder_loading && view_mode == ViewMode::Folder && visible_count == 0),
            |d| {
                d.child(
                    div()
                        .flex_1()
                        .w_full()
                        .flex()
                        .overflow_hidden()
                        .child(
                            div().flex_1().h_full().overflow_hidden().child(
                                uniform_list("track-list", visible_count, move |range, _, cx| {
                                    let entity = view.read(cx);
                                    let playing_path = if entity.audio_snap.is_playing
                                        || entity.audio_snap.is_paused
                                    {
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
                                                        && entity
                                                            .state
                                                            .playback_queue()
                                                            .current_index
                                                            == Some(track_idx)));
                                            let is_selected = selected_vis == Some(vis_idx);
                                            let show_actions = is_selected
                                                || entity.hovered_track == Some(vis_idx);
                                            let view_hover = view.clone();
                                            let title = track.title.clone();
                                            let artist = track.artist.clone();
                                            let folder = track.folder_name.clone();
                                            let track_clone = track.clone();
                                            let track_next = track.clone();
                                            let queue_len = source.len();
                                            let view_play = view.clone();
                                            let view_next = view.clone();
                                            let view_up = view.clone();
                                            let view_down = view.clone();
                                            let view_act = view.clone();

                                            let bg = if is_selected {
                                                color(Role::Focus)
                                            } else if is_playing {
                                                color(Role::Panel)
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
                                                .rounded_lg()
                                                .bg(bg)
                                                .cursor_pointer()
                                                .text_size(px(12.5))
                                                .text_color(if is_playing {
                                                    color(Role::Accent)
                                                } else {
                                                    color(Role::Body)
                                                })
                                                .hover(|d| d.bg(color(Role::Hover)))
                                                .on_hover(move |hovered, _, cx| {
                                                    view_hover.update(cx, |this, cx| {
                                                        if *hovered {
                                                            if this.hovered_track != Some(vis_idx) {
                                                                this.hovered_track = Some(vis_idx);
                                                                cx.notify();
                                                            }
                                                        } else if this.hovered_track
                                                            == Some(vis_idx)
                                                        {
                                                            this.hovered_track = None;
                                                            cx.notify();
                                                        }
                                                    });
                                                })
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
                                                // Track title (and artist tag when present)
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.))
                                                        .overflow_hidden()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .when(is_playing, |d| {
                                                                    d.font_weight(
                                                                        FontWeight::SEMIBOLD,
                                                                    )
                                                                })
                                                                .child(SharedString::from(title)),
                                                        )
                                                        .when_some(artist, |d, a| {
                                                            d.child(
                                                                div()
                                                                    .truncate()
                                                                    .text_size(px(11.5))
                                                                    .text_color(color(Role::Muted))
                                                                    .child(SharedString::from(a)),
                                                            )
                                                        }),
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
                                                // Row actions: Folder -> Next / +Q; Queue -> ↑ / ↓ / ×
                                                .when(
                                                    show_actions && mode == ViewMode::Folder,
                                                    |row| {
                                                        row.child(
                                                            div()
                                                                .id(("track-next", vis_idx))
                                                                .px_2()
                                                                .py(px(2.))
                                                                .rounded_lg()
                                                                .text_size(px(11.))
                                                                .text_color(color(Role::Muted))
                                                                .hover(|h| {
                                                                    h.bg(color(Role::Raised))
                                                                        .text_color(color(
                                                                            Role::Accent,
                                                                        ))
                                                                })
                                                                .on_click(move |_, _, cx| {
                                                                    cx.stop_propagation();
                                                                    let t = track_next.clone();
                                                                    view_next.update(
                                                                        cx,
                                                                        |this, cx| {
                                                                            this.state
                                                                                .enqueue_play_next(
                                                                                    t,
                                                                                );
                                                                            this.state
                                                                                .save_session();
                                                                            cx.notify();
                                                                        },
                                                                    );
                                                                })
                                                                .role(gpui::Role::Button)
                                                                .aria_label("Play next")
                                                                .tab_index(0)
                                                                .focus_visible(|d| {
                                                                    d.border_1().border_color(
                                                                        color(Role::Accent),
                                                                    )
                                                                })
                                                                .child(icon_view(
                                                                    Icon::SkipNext,
                                                                    16.,
                                                                    Role::Muted,
                                                                )),
                                                        )
                                                    },
                                                )
                                                .when(
                                                    show_actions && mode == ViewMode::Queue,
                                                    |row| {
                                                        row.child(
                                                            div()
                                                                .id(("track-up", vis_idx))
                                                                .px(px(5.))
                                                                .py(px(2.))
                                                                .rounded_lg()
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
                                                                .aria_label("Move track up")
                                                                .role(gpui::Role::Button)
                                                                .tab_index(0)
                                                                .focus_visible(|d| {
                                                                    d.border_1().border_color(
                                                                        color(Role::Accent),
                                                                    )
                                                                })
                                                                .child("↑"),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(("track-down", vis_idx))
                                                                .px(px(5.))
                                                                .py(px(2.))
                                                                .rounded_lg()
                                                                .text_size(px(11.))
                                                                .text_color(
                                                                    if track_idx + 1 < queue_len {
                                                                        color(Role::Muted)
                                                                    } else {
                                                                        color(Role::Border)
                                                                    },
                                                                )
                                                                .when(
                                                                    track_idx + 1 < queue_len,
                                                                    |d| {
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
                                                                    },
                                                                )
                                                                .aria_label("Move track down")
                                                                .role(gpui::Role::Button)
                                                                .tab_index(0)
                                                                .focus_visible(|d| {
                                                                    d.border_1().border_color(
                                                                        color(Role::Accent),
                                                                    )
                                                                })
                                                                .child("↓"),
                                                        )
                                                    },
                                                )
                                                .when(show_actions, |row| {
                                                    row.child(
                                                        div()
                                                            .id(("track-act", vis_idx))
                                                            .px_2()
                                                            .py(px(2.))
                                                            .rounded_lg()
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
                                                                            .remove_from_queue(
                                                                                track_idx,
                                                                            )
                                                                        {
                                                                            this.stop_audio();
                                                                        }
                                                                    }
                                                                    this.state.save_session();
                                                                    cx.notify();
                                                                });
                                                            })
                                                            .role(gpui::Role::Button)
                                                            .aria_label(
                                                                if mode == ViewMode::Folder {
                                                                    "Add to queue"
                                                                } else {
                                                                    "Remove from queue"
                                                                },
                                                            )
                                                            .tab_index(0)
                                                            .focus_visible(|d| {
                                                                d.border_1().border_color(color(
                                                                    Role::Accent,
                                                                ))
                                                            })
                                                            .child(icon_view(
                                                                if mode == ViewMode::Folder {
                                                                    Icon::Plus
                                                                } else {
                                                                    Icon::Close
                                                                },
                                                                16.,
                                                                Role::Muted,
                                                            )),
                                                    )
                                                })
                                                .when(!show_actions, |d| {
                                                    d.child(div().flex_none().w(px(
                                                        if mode == ViewMode::Folder {
                                                            68.
                                                        } else {
                                                            76.
                                                        },
                                                    )))
                                                })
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
            },
        )
        .when(searching, |d| {
            d.child(
                div()
                    .px_3()
                    .py_1()
                    .text_size(px(11.5))
                    .text_color(color(Role::Muted))
                    .child(format!("{visible_count} of {total_count}")),
            )
        })
}
