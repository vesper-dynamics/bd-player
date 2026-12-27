//! Left-hand folder browser sidebar (zero database, direct filesystem navigation).

use crate::app::PlayerView;
use bd_gui::{ButtonVariant, Role, button_variant, color};
use gpui::{
    Context, Div, FontWeight, ScrollStrategy, SharedString, UniformListScrollHandle, div,
    prelude::*, px, uniform_list,
};

/// Render the left folder browser pane.
pub fn render_sidebar(
    view_ref: &PlayerView,
    scroll: &UniformListScrollHandle,
    cx: &mut Context<PlayerView>,
) -> Div {
    let current = view_ref.state.current_folder.display().to_string();
    let filtered = view_ref.state.filtered_folder_indices();
    let folder_count = filtered
        .as_ref()
        .map_or(view_ref.state.subfolders.len(), Vec::len);
    let view = cx.entity().clone();

    div()
        .w(px(280.))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .bg(color(Role::Panel))
        .border_r_1()
        .border_color(color(Role::Border))
        // Header + Browse / Up buttons
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(color(Role::Border))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(Role::Muted))
                        .child("FOLDERS"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            button_variant("btn-up", "↑ Up", ButtonVariant::Ghost).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.state.open_parent();
                                    this.state.view_mode = bd_player_core::ViewMode::Folder;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            button_variant("btn-browse-dir", "Browse…", ButtonVariant::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.choose_folder(cx);
                                })),
                        ),
                ),
        )
        // Current folder path + quick folder actions
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .px_3()
                .py_2()
                .bg(color(Role::Raised))
                .border_b_1()
                .border_color(color(Role::Border))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(color(Role::Body))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(SharedString::from(current)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            button_variant(
                                "btn-play-folder",
                                "▶ Play Folder",
                                ButtonVariant::Primary,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.play_current_folder(cx);
                            })),
                        )
                        .child(
                            button_variant(
                                "btn-enqueue-folder",
                                "+ Queue",
                                ButtonVariant::Secondary,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.enqueue_current_folder(cx);
                            })),
                        ),
                ),
        )
        // Virtualized subfolder list + quick jump scrollbar
        .child(
            div()
                .flex_1()
                .w_full()
                .flex()
                .overflow_hidden()
                .child(
                    div().flex_1().h_full().overflow_hidden().child(
                        uniform_list("folder-list", folder_count, move |range, _, cx| {
                            let entity = view.read(cx);
                            range
                                .map(|vis_idx| {
                                    let idx = filtered
                                        .as_ref()
                                        .map_or(vis_idx, |indices| indices[vis_idx]);
                                    let folder = &entity.state.subfolders[idx];
                                    let name = folder.name.clone();
                                    let path = folder.path.clone();
                                    let view_click = view.clone();
                                    div()
                                        .id(("folder-row", vis_idx))
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .w_full()
                                        .h(px(30.))
                                        .px_3()
                                        .cursor_pointer()
                                        .text_size(px(12.5))
                                        .text_color(color(Role::Body))
                                        .hover(|d| d.bg(color(Role::Hover)))
                                        .on_click(move |_, _, cx| {
                                            let target = path.clone();
                                            view_click.update(cx, |this, cx| {
                                                this.state.open_folder(target);
                                                this.state.view_mode =
                                                    bd_player_core::ViewMode::Folder;
                                                this.state.save_session();
                                                cx.notify();
                                            });
                                        })
                                        .child(div().text_color(color(Role::Accent)).child("▸"))
                                        .child(
                                            div()
                                                .flex_1()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .child(SharedString::from(name)),
                                        )
                                })
                                .collect()
                        })
                        .track_scroll(scroll)
                        .size_full(),
                    ),
                )
                .child(render_jump_rail(
                    "folder-scroll",
                    folder_count,
                    scroll.clone(),
                )),
        )
}

/// Compact vertical jump/scroll rail with clickable segments so large lists are effortless to scrub.
pub fn render_jump_rail(
    id_prefix: &'static str,
    total_items: usize,
    scroll: UniformListScrollHandle,
) -> Div {
    let steps = 16usize;
    div()
        .w(px(12.))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .bg(color(Role::Panel))
        .border_l_1()
        .border_color(color(Role::Border))
        .children((0..steps).map(move |step| {
            let handle = scroll.clone();
            div()
                .id((id_prefix, step))
                .flex_1()
                .w_full()
                .cursor_pointer()
                .hover(|d| d.bg(color(Role::Accent)))
                .on_click(move |_, _, _| {
                    if total_items > 0 {
                        let target = (step * total_items) / steps;
                        handle.scroll_to_item(target.min(total_items - 1), ScrollStrategy::Top);
                    }
                })
        }))
}
