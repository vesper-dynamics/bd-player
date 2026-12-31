# Working on bd-player

Play local music, folder first and offline.

Follow the [shared rules](../baby-dragon/AGENTS.md). [HANDOFF.md](HANDOFF.md) says what is true now.

**Start in** [crates/player-core](crates/player-core/src/lib.rs), then [crates/player-gui](crates/player-gui/src/lib.rs).

**Rules here**

- Folder scanning, queues, session saving and playback stay in `player-core` with no GUI dependencies.
- Never weaken `#![forbid(unsafe_code)]` or `#![deny(missing_docs)]`.
