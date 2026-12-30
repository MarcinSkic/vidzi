<div align="right">

## v1.4.0 (2026-12-30)

</div>

## Discord

- Your Discord profile can show what you are watching, with a progress bar. It disappears when you pause or close the player
- Only files from folders you add in the new "Discord" tab are shown, subfolders included. The list starts empty, so nothing is shown until you add one
- Choose for each folder what to show: the file name, the title or an AniList entry
- Switch it off at any time with "Show on Discord" in the tray menu or in the window

## AniList

- Paste a link to an anime, and Discord shows its title, cover and episode number. You can correct the title before saving
- The episode number comes from the file name, e.g. `S02E09` or ` - 02 `. For other names you can set your own regex and see at once which files match
- A folder inside another can have its own entry, e.g. for OVAs
- AniList never gets the names of your files

**Full Changelog**: https://github.com/MarcinSkic/vidzi/compare/v1.3.0...v1.4.0

<div align="right">

## v1.3.0 (2026-12-30)

</div>

## Updates from the app

- Vidzi looks for a new version on GitHub when it starts and once a day. You can also choose "Check for updates" in the tray menu
- An update is installed only when you click "Install update" in the tray menu or "Install and restart" in the window. The current scrobble is saved first, and Vidzi starts again by itself
- Autostart, settings and history stay as they are
- **Versions up to 1.2.0 cannot update themselves**, so install this one by hand

## Chart by date

- A new chart shows plays or watched time per year, month or day. Click a bar to see only the scrobbles from that period
- The "Plays / Time" switch changes the chart and the bars in Files, together with the sorting of Files
- Files has bars that make it easy to compare rows
- History has a heading for each day
- The window is wider by default, so the chart fits beside the table; in a narrow window it is folded above it

## Fixes

- The history is up to date right after you open the window from the tray

**Full Changelog**: https://github.com/MarcinSkic/vidzi/compare/v1.2.0...v1.3.0

<div align="right">

## v1.2.0 (2026-12-21)

</div>

## Several player windows

- Vidzi tracks several VLC and mpv windows at once. One window of each player still works without scripts; more windows need `vidzi.lua` for VLC or `vidzi-ipc.lua` for mpv ([VLC](https://github.com/MarcinSkic/vidzi/blob/main/vlc/README.md), [mpv](https://github.com/MarcinSkic/vidzi/blob/main/mpv/README.md))
- The window lists what else is open next to the current scrobble, and the tray shows how many more there are
- Vidzi warns when some windows of a player are not tracked

## Window

- Dark mode: choose System, Light or Dark in the window header
- The window is larger and remembers its size and position
- Filters apply by themselves as you type; an invalid regex is shown under the field
- Long titles no longer widen the tables; hover to see the full name
- The progress bar marks the point at which a play counts as a scrobble
- CSV import opens the folder you used last

## Tray

- Double-click the tray icon to open the window; the menu is under the right button
- The tooltip shows the app name, the progress in whole seconds (e.g. `72s/63s`), the title and the number of other open scrobbles
- "Nothing is playing" when no player has anything open, instead of a message about one player

## Fixes

- Files played in mpv without a title no longer get their file name saved as the title. Older scrobbles stay as they are

**Full Changelog**: https://github.com/MarcinSkic/vidzi/compare/v1.1.0...v1.2.0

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
