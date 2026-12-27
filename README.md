# bd-player

A fast, 100% offline, folder-first Rust & GPUI music player with multiple independent queues (inspired by Musicolet).

**Status:** `0.5.0-dev` · Linux (Wayland & X11) · Pure Rust · `#![forbid(unsafe_code)]` · `#![deny(missing_docs)]`

## Highlights

- **Zero-database folder browser:** Navigate your real directory tree on disk instantly—no indexing wait, no forced artist/album scraping.
- **Multiple independent queues:** Open as many queue tabs as you want (`Queue 1`, `Queue 2`, `+ New Queue`) without losing your place.
- **Pure-Rust audio playback:** Decodes MP3, FLAC, OGG, Opus, WAV, and M4A natively via `rodio` + `symphonia` on a dedicated audio thread.
- **Session persistence:** Remembers your last folder, queues, volume, shuffle, and repeat settings in `~/.config/bd-player/session.json`.
- **Keyboard shortcuts:** `Space` (play/pause), `←`/`→` (seek ±5s), `N`/`P` (next/prev), `M` (mute).

## Workspace layout

| Crate | Path | Responsibility |
|---|---|---|
| `bd-player-core` | [crates/player-core](crates/player-core/src/lib.rs) | Folder browser, multi-queue state machine, session persistence, and `rodio` audio engine. |
| `bd-player` | [crates/player-gui](crates/player-gui/src/lib.rs) | Native GPUI desktop interface built on `bd-gui` and `bd-theme`. |

## Try it

Use Rust `1.100.1` on Linux with sibling Baby Dragon checkouts (`../bd-gui`, `../bd-theme`).

```sh
cargo run --release --locked -p bd-player -- /path/to/your/music
```

Run `./scripts/check` to execute formatting, Clippy, tests, rustdoc, and `--help` smoke checks.

Click the theme name in the title bar to cycle through all twelve shared Baby Dragon desktop themes.

The theme switcher follows the shared Baby Dragon appearance setting. A
deliberate theme selection updates `~/.config/baby-dragon/settings.json`
(or XDG_CONFIG_HOME) and repaints other running updated GUI applications.
No settings file is created on startup. Older running binaries must be restarted
once to opt in to live synchronization.
