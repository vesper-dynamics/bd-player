# bd-player · handoff

Updated 2027-01-01.

## True now

- Folder-first music on the Dragon palette with non-blocking two-phase folder loading, a unified header (`header_menu_region` for `File`/`Queue`/`Playback`, matching folder/queue tabs, contextual search), a folder sidebar that collapses to a slim rail with its own toggle, artwork, wheel volume, and MPRIS2.
- Playback follows the queue it started from; a filter plays its visible tracks.
- One background writer saves the session, so an abrupt exit can lose the last change.
- Independent version `0.5.1`.

## Broken or untested

- Sound on real speakers and narrow windows are untested.

## Next

- Daily use with a real library, then artist and title filtering fixes.
