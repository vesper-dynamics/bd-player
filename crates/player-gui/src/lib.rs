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
    bd_gui::run_standard_window(
        "org.babydragon.player",
        "bd-player",
        false,
        move |window, cx| app::PlayerView::new(initial_dir, window, cx),
    );
}
