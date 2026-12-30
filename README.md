<img src="assets/icons/hicolor/256x256/apps/org.babydragon.player.png" alt="Baby Dragon Player icon" width="96" height="96">

# bd-player

**Your music, your folders, your queues.**

A native, offline Rust music player for the [Baby Dragon suite](https://github.com/vesper-dynamics/baby-dragon). Browse your own directory tree, keep independent listening queues, and control playback without a library database or online metadata service.

`0.5.0-dev` · Linux (Wayland & X11) · Rust / GPUI · [MIT](LICENSE)

[Build and run](#build-and-run) · [Controls and appearance](#controls-and-appearance) · [Media keys](#media-keys-and-desktop-integration) · [Development](#development)

![Folder browser and independent queue tabs in bd-player](assets/screenshots/main.png)

*A native Wayland window showing the folder browser, independent queues and transport controls. All tracks shown are generated silent tagged FLAC fixtures.*

## Highlights

- **Folder-first browser:** Navigate your real directory tree without waiting for a library index or artist/album scraping.
- **Independent queues:** Create, rename, reorder and manage queue tabs without interrupting your current playback. Play Next inserts into the transport's queue.
- **Native audio engine:** A dedicated Rust thread uses `rodio` and `symphonia` for supported MP3, FLAC, Ogg Vorbis, WAV, AAC and M4A tracks. Folder discovery also recognizes Opus files; successful playback depends on decoder support.
- **Artwork:** Displays embedded ID3v2 APIC, FLAC PICTURE, MP4/M4A cover images, or local folder covers when available.
- **Session persistence:** Remembers the last folder, queues, volume, shuffle and repeat settings in `~/.config/bd-player/session.json` (or XDG_CONFIG_HOME). One background writer coalesces pending snapshots and atomically replaces the file; no shared predictable temporary filename.
- **Shared appearance and MPRIS2:** Follow Baby Dragon's live theme selection and use compatible desktop media controls.

## Build and run

Requires Linux, the pinned Rust toolchain (`1.100.1`), the GPUI Linux development libraries, and ALSA development headers for audio. Baby Dragon libraries are local sibling checkouts rather than crates.io releases.

On Arch Linux, common build prerequisites are `base-devel`, `rustup`, `clang`, `cmake`, `pkgconf`, `python`, `wayland`, `libxcb`, `libxkbcommon`, `libxkbcommon-x11`, `fontconfig`, `freetype2`, `mesa`, `libglvnd`, and `vulkan-icd-loader`, with a working Vulkan driver and installed fonts. The player also needs `alsa-lib` and `dbus`.

From a shared workspace directory, clone these repositories next to each other (skip any you already have):

```sh
for repo in bd-theme bd-search bd-ui bd-editor bd-gui bd-player; do
    git clone "https://github.com/vesper-dynamics/${repo}.git"
done
cd bd-player
cargo run --release --locked -p bd-player -- /path/to/your/music
```

For an optional desktop launcher, first build the release binary, then explicitly run the bundled installer:

```sh
cargo build --release --locked -p bd-player
./scripts/install-desktop
```

The installer creates or updates a binary symlink in `~/.local/bin` and installs the [desktop entry](assets/org.babydragon.player.desktop) and hicolor icons into your user data directory. Ensure `~/.local/bin` is on your PATH. It does not install a system service.

## Controls and appearance

| Shortcut | Action |
| --- | --- |
| Space | Play / pause |
| ← / → | Seek backward / forward 5 seconds |
| N / P | Next / previous track |
| M | Mute / unmute |
| / or Ctrl+F | Reveal and focus artist/title search |
| J / K or ↑ / ↓ | Navigate visible tracks |

The top-left folder toggle collapses the folder browser; track actions appear on hover or selection. Search matches artist and title first; selecting a matching folder track plays the visible matches in order. Escape clears and closes the filter. Central transport, a separate Now Playing island and playback settings use the shared media controls.

Select Theme in the hamburger menu to cycle through the shared Baby Dragon desktop themes. The same menu holds queue management and a shortcut to the playing track.

The theme switcher follows the shared Baby Dragon appearance setting. A deliberate theme selection updates `~/.config/baby-dragon/settings.json` (or XDG_CONFIG_HOME) and repaints other running updated GUI applications. No shared theme settings file is created on startup. Older running binaries must be restarted once to opt in to live synchronization.

## Media keys and desktop integration

When launched with an explicit `DBUS_SESSION_BUS_ADDRESS`, the player publishes the
standard MPRIS2 service `org.mpris.MediaPlayer2.bd_player` at
`/org/mpris/MediaPlayer2`. KDE/Plasma and other MPRIS clients can discover
Now Playing, play/pause, next/previous, stop, seek, volume, shuffle and repeat.
Playback status, title and duration reflect the audio-thread snapshot—not the
currently browsed queue tab. Track IDs identify each playback request, so
delayed seek/finish events cannot apply to a newer request. The service publishes
filename-derived titles only; no URI, local file path, invented album/artist tags,
or arbitrary file-open command is exposed.

The service is optional: a missing/unavailable session bus or an already-owned
name leaves the ordinary player usable. A second instance never replaces or
queues behind the first. A player started in Baby Dragon's private session bus
stays there, with no implicit bridge to Plasma.

Browsing/adding another queue does not switch playback. Next, previous and
natural completion continue in the last explicitly played queue; deleting
that queue, clearing it or removing its playing row stops its audio. Explicitly
playing a track in another queue binds the transport to that queue.

The private D-Bus tests exercise metadata, transport requests and property/seek
signals using synthetic snapshots. They do not launch the GUI, play music, claim
a host bus service, or change the user's current player.

## Development

Run `./scripts/visual-smoke` for a private native Wayland fixture with silent generated files and actual queue/menu input. It uses no host session or music collection.

| Crate | Responsibility |
| --- | --- |
| [bd-player-core](crates/player-core/) | Folder browser, multi-queue state machine, session persistence and audio engine. No GUI dependencies. |
| [bd-player](crates/player-gui/) | Native GPUI interface and MPRIS2 bridge, built on [bd-gui](https://github.com/vesper-dynamics/bd-gui) and [bd-theme](https://github.com/vesper-dynamics/bd-theme). |

```sh
./scripts/check
```

The check runs formatting, strict Clippy, tests, rustdoc and the CLI help smoke check. The MPRIS2 integration test uses an isolated `dbus-daemon` and synthetic playback snapshots rather than your music or active desktop. The workspace forbids unsafe code and requires public API documentation.

Inspired by Musicolet's multi-queue workflow. Distributed under the [MIT license](LICENSE).
