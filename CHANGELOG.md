<div align="right">

## v1.7.0 (2027-01-02)

</div>

## Editing and deleting scrobbles

- Right-click a row in History or Files and choose "Edit…" or "Delete…". You can change the file name, the title and the path
- In History it concerns one scrobble, or also all others with the same name and title. In Files it concerns all plays counted in the row
- The name and the end of the path change together, unless you open the chain between them. Files on the disk are never changed
- Deleting always asks first, says how many scrobbles will disappear, and cannot be undone

## Folders and pictures

- The new "Folders" tab shows statistics per folder, by the full path or only by the name
- History, Files and Folders show pictures: the AniList cover or the thumbnail Windows makes of the file. Point at one to see it larger
- Click a name in Files to see only the plays of that file in History
- The regex filter also searches in paths
- "Add folder to Discord list…" is in the right-click menu in History

## Settings in the window

- The new "Settings" tab has everything from `settings.json`. Changes work at once, only a new database path needs a restart
- VLC and mpv can each be switched off
- Choose which picture goes first in the lists, the cover or the thumbnail, for all folders or for a single one

## Progress of the current file

- Seeking back no longer takes away progress. What counts is how much of the file you have watched, in any order, each part once
- The bar is now a timeline of the file: it shows the watched parts, the current position and the place where the scrobble will count. When too little of the file is left for that, the window says how much is missing

## Fixes

- The activity no longer gets stuck on Discord when Discord stops answering. Before, only restarting Vidzi helped

## Before you update

- **After the update, version 1.6.0 and older cannot open the database**, so copy `tracker.db` first if you may want to go back

**Full Changelog**: https://github.com/MarcinSkic/vidzi/compare/v1.6.0...v1.7.0

<div align="right">

## v1.6.0 (2027-01-01)

</div>

## Pause on Discord

- A paused file no longer disappears from Discord at once. It stays with "Paused" in the second line and without the progress bar
- Choose in the "Discord" tab after how many minutes it disappears: 2 by default, 0 hides it at once. Stopping or closing the player still removes it right away

## Adding folders

- When the folder of the current file is not on the Discord list, the card at the top has an "Add folder" button. It opens the whole form, and you can also choose a parent folder, e.g. the whole show instead of one season
- Nothing is added until you press Save

## Statistics

- The chart shows the average per day, e.g. "120 plays · 4.0 / day"
- Each day in History shows its watched time and number of plays
- Lengths and sums have units, e.g. `23m 40s` or `4h 40m`

## Smaller changes

- The "Opening / Ending" template also shows the number of the episode, e.g. "Episode 3 Ending 1". Folders that already use it keep their text; choose the template again to get the new one
- The card with the current file is easier to tell apart from the filters

## Before you update

- **After the update, version 1.5.0 and older cannot open the database**, so copy `tracker.db` first if you may want to go back

**Full Changelog**: https://github.com/MarcinSkic/vidzi/compare/v1.5.0...v1.6.0

<div align="right">

## v1.5.0 (2026-12-31)

</div>

## Your own text on Discord

- Each folder has a template for the first and the second line, so you decide what Discord shows. The ready ones work as before: file name, title, AniList title with the episode number
- Templates can use the file name, the title, the AniList title, the episode number and any part of the file name found by your regex. The syntax is that of [Jinja](https://jinja.palletsprojects.com/en/stable/templates/)
- Give alternatives, e.g. `{{ anilist or file }}` shows the file name when there is no AniList title
- Shift the episode number, e.g. `{{ index - 12 }}` for a second season numbered from 13
- The new "Opening / Ending" template turns `0160. Oshi No Ko S2 OP2` into "Oshi No Ko S2" and "Opening 2"
- The form shows the result on files from the folder before you save

## AniList entries of single files

- A file can have its own AniList entry, e.g. in a folder with openings from many shows. Right-click it in History, or use the button next to the current scrobble
- The entry of a file goes before the one of its folder. The file still has to be in a folder on the Discord list
- The window shows the same title, second line and cover as Discord

## Before you update

- Your folders keep their settings. **After the update, version 1.4.0 and older cannot open the database**, so copy `tracker.db` first if you may want to go back
- If you wrote your own regex with a named group for the episode number, name that group `index`, e.g. `E(?<index>\d+)`

**Full Changelog**: https://github.com/MarcinSkic/vidzi/compare/v1.4.0...v1.5.0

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
