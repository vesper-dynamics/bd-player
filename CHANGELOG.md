# Changelog

## 0.5.0-dev

- Coalesce pending session saves in one background writer; atomic replacement
  via exclusive temporary files instead of racing detached writers.
- Native folder-first audio player, independent queues, live shared theme.
- Explicit session-bus MPRIS2 transport and metadata; no bus autolaunch.
- Preserve playback queue across unrelated tab navigation and reject stale
  completion events.
