# Working on bd-player

`bd-player` is an offline, folder-first Rust & GPUI music player for Baby Dragon.

## Start with one behavior

1. Keep all folder scanning, multi-queue state, session persistence, and audio playback in `crates/player-core` with zero GUI dependencies.
2. Keep every source file small and focused.
3. Run `./scripts/check` before committing. Never weaken `#![forbid(unsafe_code)]` or `#![deny(missing_docs)]`.
