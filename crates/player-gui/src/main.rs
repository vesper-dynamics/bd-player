//! Launch the `bd-player` offline folder-first GPUI music player.

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "bd-player [MUSIC_FOLDER]";

fn main() -> ExitCode {
    let args = std::env::args_os().skip(1);
    let mut initial_dir: Option<PathBuf> = None;

    for arg in args {
        if arg == "--help" || arg == "-h" {
            println!(
                "{USAGE}\nOffline, folder-first Rust & GPUI music player with multiple independent queues."
            );
            return ExitCode::SUCCESS;
        }
        if initial_dir.is_none() {
            initial_dir = Some(PathBuf::from(arg));
        } else {
            eprintln!("Usage: {USAGE}");
            return ExitCode::FAILURE;
        }
    }

    bd_player::run(initial_dir);
    ExitCode::SUCCESS
}
