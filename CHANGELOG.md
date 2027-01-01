# Changelog

## 0.5.1

- Independent music-player version without `-dev`.
- Default to the Dragon black/red palette.
- Unified application header combining the inline `File` (`Open`), `Queue` and `Playback` menu (`bd-gui::header_menu_region`), matching folder/queue tabs, contextual search (`Ctrl+F`) and window controls without a second top toolbar.
- Non-blocking two-phase folder loading (fast filename-first listing followed by background ID3/metadata enrichment) so large MP3 folders open immediately.
- Sidebar toggle moved onto the sidebar itself, collapsing to a slim 40px rail so the panel remains discoverable when collapsed.
- Single-row folder sidebar header, distinct playing vs. selected track styling, wheel volume adjustment, and quieter idle transport chrome.

## 0.5.0-dev

- Fix a GPUI startup panic on client-decorated Wayland windows by using the shared close-button hover style once. Verified with a native window capture on an isolated nested compositor.

- Coalesce pending session saves in one background writer; atomic replacement
  via exclusive temporary files instead of racing detached writers.
- Native folder-first audio player, independent queues, live shared theme.
- Explicit session-bus MPRIS2 transport and metadata; no bus autolaunch.
- Preserve playback queue across unrelated tab navigation and reject stale
  completion events.
