# Development checkpoint · 0.5.0-dev

The player is a native folder-first GPUI application, with independent queue
tabs, transport bound to its explicitly played queue, and standard MPRIS2
interface when a session bus address is explicitly available. Audio and
folder scanning live in the headless core.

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
