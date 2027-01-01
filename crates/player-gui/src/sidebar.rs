//! Left-hand folder browser sidebar (collapsible to a slim rail with its own toggle).

use crate::app::PlayerView;
use crate::scrollbar::render_scrollbar;
use bd_gui::{Icon, Role, color, icon_button, icon_view};
use gpui::{
    Context, Div, SharedString, UniformListScrollHandle, div, prelude::*, px, uniform_list,
};

/// Width of the collapsed sidebar rail keeping the folder toggle accessible.
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = 40.;
/// Width of the expanded folder sidebar.
pub const SIDEBAR_EXPANDED_WIDTH: f32 = 252.;

/// Render the left folder browser pane, or a slim edge rail when collapsed.
pub fn render_sidebar(
    view_ref: &PlayerView,
    width: f32,
    scroll: &UniformListScrollHandle,
    cx: &mut Context<PlayerView>,
) -> Div {
    let expanded = view_ref.sidebar_visible;
    let toggle_btn = icon_button(
        "folder-panel",
        Icon::PanelLeft,
        if expanded {
            "Collapse folders"
        } else {
            "Show folders"
        },
        expanded,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.sidebar_visible = !this.sidebar_visible;
        cx.notify();
    }));

    if width < 96. {
        return div()
            .w(px(width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .py_1()
            .bg(color(Role::Panel))
            .border_r_1()
            .border_color(color(Role::Border).opacity(0.45))
            .child(toggle_btn);
    }

    let current_path = view_ref.state.current_folder.display().to_string();
    let current = view_ref.state.current_folder.file_name().map_or_else(
        || current_path.clone(),
        |name| name.to_string_lossy().into_owned(),
    );
    let filtered = view_ref.state.filtered_folder_indices();
    let folder_count = filtered
        .as_ref()
        .map_or(view_ref.state.subfolders.len(), Vec::len);
    let view = cx.entity().clone();

    div()
        .w(px(SIDEBAR_EXPANDED_WIDTH))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .bg(color(Role::Panel))
        .border_r_1()
        .border_color(color(Role::Border).opacity(0.45))
        // One compact location row with sidebar toggle and contextual folder actions.
        .child(
            bd_gui::row()
                .gap_1()
                .px_1()
                .py_1()
                .child(toggle_btn)
                .child(
                    icon_button("btn-up", Icon::ArrowUp, "Up one folder", false).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(parent) = this.state.current_folder.parent() {
                                this.browse_folder_async(parent.to_path_buf(), true, cx);
                            }
                        }),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(color(Role::Muted))
                        .id("folder-location")
                        .aria_label(current_path)
                        .child(SharedString::from(current)),
                )
                .child(
                    icon_button("btn-play-folder", Icon::Play, "Play folder", false)
                        .on_click(cx.listener(|this, _, _, cx| this.play_current_folder(cx))),
                )
                .child(
                    icon_button(
                        "btn-enqueue-folder",
                        Icon::Plus,
                        "Add folder to queue",
                        false,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.enqueue_current_folder(cx))),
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
                                                this.browse_folder_async(target, true, cx);
                                            });
                                        })
                                        .child(icon_view(Icon::Files, 18., Role::Muted))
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
                .child(render_scrollbar(
                    "folder-scroll",
                    scroll.clone(),
                    view_ref.folder_scrollbar.clone(),
                    cx,
                )),
        )
}
