//! Native GPUI offline folder-first music player for Baby Dragon.

pub mod app;
mod mpris;
pub mod scrollbar;
pub mod sidebar;
pub mod tracks;
pub mod transport;

use gpui::{App, AppContext};
use std::path::PathBuf;

/// Launch the `bd-player` GPUI desktop window, optionally opening `initial_dir`.
pub fn run(initial_dir: Option<PathBuf>) {
    bd_gui::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        bd_gui::start_theme_sync(cx, bd_gui::DesktopTheme::Vesper, None);
        let options = bd_gui::AppWindowSpec::standard("org.babydragon.player")
            .expect("valid app ID")
            .options(cx, None);
        let dir = initial_dir.clone();
        let opened = cx.open_window(options, move |window, cx| {
            window.set_window_title("bd-player");
            cx.new(|cx| app::PlayerView::new(dir, window, cx))
        });
        cx.spawn(async move |cx| match opened.await {
            Ok(_) => {
                cx.update(|cx| cx.activate(true));
            }
            Err(error) => {
                eprintln!("Cannot open bd-player: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
