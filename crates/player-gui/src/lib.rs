//! Native GPUI offline folder-first music player for Baby Dragon.

pub mod app;
mod mpris;
pub mod scrollbar;
pub mod sidebar;
pub mod tracks;
pub mod transport;

use std::path::PathBuf;

/// Launch the `bd-player` GPUI desktop window, optionally opening `initial_dir`.
pub fn run(initial_dir: Option<PathBuf>) {
    let spec = bd_gui::AppWindowSpec::standard("org.babydragon.player")
        .expect("valid application ID")
        .with_title("bd-player");
    bd_gui::RuntimeApp::new().run_window(spec, move |window, cx| {
        app::PlayerView::new(initial_dir, window, cx)
    });
}
