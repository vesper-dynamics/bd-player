# Development checkpoint · 0.5.0-dev

The player is a native folder-first GPUI application, with independent queue
tabs, transport bound to its explicitly played queue, and standard MPRIS2
interface when a session bus address is explicitly available. Audio and
folder scanning live in the headless core.

## Calm player surface

The wide window folds Open folder, scrollable queue tabs, the search field
and an anchored hamburger into the shared 42px header. Queue rename/clear/
delete and theme switching are secondary commands; the rename field appears
only when requested. Compact windows retain queue/search navigation below the
header. The folder and track lists use quiet surfaces, count and feedback are
concise, and the playback bar keeps familiar ordinary controls and a shared
speaker icon. No permanent shortcut strip. Strict eleven tests and a private
nested Wayland render/input test pass with silent synthetic WAV fixtures:
folder and queue tabs, anchored menu open/dismiss, rename opening and Escape
cancellation. Physical sound, narrow layout and hardware input are not tested.

## 2026-12-28 · Audit tightening

One background session writer coalesces pending saves, serializes writes in
request order and uses an exclusive same-directory temporary file before
atomic replacement. A rapid sequence of UI changes cannot race on a common
temporary filename or let an older pending snapshot publish after a newer
one. Synthetic tests check coalescing, valid saved metadata and no overwrite
of a preexisting predictable temporary name. Writes remain asynchronous;
abrupt process exit can lose a pending save.

Use `./scripts/check` for tests, strict Clippy and docs. No actual audio
collection, current player session or host desktop is used for verification.

## 2026-12-30 · Music-first interface

The compact left-anchored header keeps a reliable drag region and familiar
folder/open/menu icons. Folder visibility and contextual search use shared
interruptible motion; leaving search clears the filter. Queue tabs remain in
the content pane, independent of window chrome. The main list shows title and
artist, and per-track actions appear only on hovered/selected rows. The
shared media islands keep playing metadata/artwork at left, primary playback
centred on wide windows and playback options at right. No duplicate art or
permanent action-feedback strip. Selecting a filtered folder track plays the
visible matching tracks in order; empty results never play an unrelated track.
Queue management, keyboard shortcuts, MPRIS, file access and session writing
otherwise retain their original behavior. Private native Wayland checks
exercise menu/open/outside click, queue selection/rename cancellation, search
and folder collapse. Fixtures are generated silent tagged FLACs; no personal
music, physical audio output or host session was used.
