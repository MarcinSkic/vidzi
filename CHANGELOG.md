<div align="right">

## v1.1.0 (2026-12-19)

</div>

## mpv support

Vidzi now scrobbles from mpv as well as from VLC, also from several mpv windows at once.

- mpv needs a small script: copy `vidzi-ipc.lua` to its `scripts` folder ([instructions](https://github.com/MarcinSkic/vidzi/blob/main/mpv/README.md)). Vidzi shows a warning when mpv runs without it
- Online videos opened in mpv are saved under their real title
- Live streams count after 10 minutes of watching (`liveMinutesRequiredToScrobble` in `settings.json`)
- When several players are open, the window and the tray show the one that started playing last

## Where a scrobble comes from

- The full path or address of the file is saved and shown when you hover over the name in the history
- The kind of source (file, stream, disc) and the player are saved too
- Older scrobbles stay as they are, without this information

## Fixes

- Scrobbles that could not be saved, for example because the database was locked, are kept and retried instead of being lost

**Full Changelog**: https://github.com/MarcinSkic/vidzi/compare/v1.0.0...v1.1.0

<div align="right">

## v1.0.0 (2026-12-19)

</div>

First release of Vidzi, the successor of VLC Tracker, rewritten as a native Windows app.

- Tray icon with the current scrobble, and a window instead of the web page
- History and per-file statistics with filters, sorting and paging
- CSV import
- File length taken from VLC instead of being estimated
- Watched time saved during playback and when the app closes
- Only one instance runs at a time
- Small installer, no administrator rights needed, with a choice whether to start with Windows

## Upgrading from VLC Tracker

Vidzi has its own database and settings and does not read the old ones. You can uninstall the old
version in Windows Settings → Apps → VlcTracker.
