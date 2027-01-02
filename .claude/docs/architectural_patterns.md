# Architectural Patterns

Companion to `CLAUDE.md`. `CLAUDE.md` states the rules and conventions; this file explains the mechanisms behind them.

Rust paths are relative to `src-tauri/src/`, frontend paths start with `src/`. There are no line numbers — grep for the named symbol. If something here disagrees with the tree, the tree wins; fix this file. Codes such as D6, B5 or Q6 refer to [the migration plan](<../.plans/Tauri — plan migracji.md>).

## Process shape and start-up — `lib.rs`

One process: a Tauri app with a tray icon, one window (hidden until asked for) and the scrobbler: a loop fed by background tasks that follow the players. They share the SQLite connection (`Mutex<Connection>`) and the live status (`StatusState`), both managed as Tauri state.

`run()` registers the single-instance plugin **first**, so a second launch shows the window of the running app and exits before anything else starts (B1). `setup` then calls `init`, whose order matters:

1. `paths::check_dev_identifier` — a debug build without a `.dev` identifier stops before anything touches the disk.
2. `AppDirs::resolve` — the config, data and log directories, created if missing.
3. `settings::load`, then `start_logging` (the settings decide the level).
4. `db::open` — refuses an old database, runs migrations.
5. `StatusState`, `DiscordState` (reads its tables, starts the Discord task), then `tray::create`, whose menu shows both states. `Thumbnails` comes before them and starts its threads.
6. `scrobbler::service::start` — nothing polls if an earlier step failed. Then `SettingsState`, with the settings and the path of the database that was opened.
7. Removal of stale start-up error files, the window-state plugin, then the window (`"create": false` in `tauri.conf.json`, built by `create_main_window`). It comes after the rest, so every command finds its state.
8. `updater::start`, in release builds only.

An error from `init` goes to `report_startup_failure` (log, stderr, `startup-error.txt`) and the app exits with code 1.

**Window size and position.** `tauri-plugin-window-state` restores them when the window is built and writes `.window-state.json` (next to `settings.json`) at `RunEvent::Exit`, so after "Quit" and at a logoff, but not after a crash. An unreadable file counts as missing. It is registered in `init`, not in `run`: it writes at every exit, so after a refused start it would create the release directories the dev check protects. `StateFlags::VISIBLE` is left out, because it would show the window at every start.

**Closing.** The window's X only hides it. "Quit" raises `ExitRequested`; `on_exit_requested` holds the exit, tells the scrobbler to stop and waits up to `EXIT_FLUSH_TIMEOUT` (3 s) for its last write (see the write queue below), then exits again. `ScrobblerHandle::stop` works only once, which lets that second request through. A Windows logoff gives only `RunEvent::Exit`, with no time to flush — the checkpoints below cover it, but writes still waiting in the queue are lost.

## What a player says — `player.rs`

Each player has an adapter (`vlc/`, `mpv/`) whose `poll` never fails: every outcome is a `PlayerPoll`. The engine knows only this type.

| `PlayerPoll` | VLC (HTTP; pipe where it differs) | mpv | Engine reaction |
|---|---|---|---|
| `Snapshot` | a file is loaded (`information` present) | a file is loaded | `analyze`, see below |
| `NothingPlaying` | no `information` (empty, Stop, end of file) | `idle-active` | reset |
| `Unreachable` | no connection: closed or its web interface off. Pipe: the window disconnected | the pipe is gone, or a new connection fails as well | reset |
| `Malformed` | invalid JSON, a missing required field, HTTP status other than 2xx/401. Pipe: also a line over 1 MiB | invalid JSON, a line over 16 MiB, no `pause` or `idle-active` | reset, reason logged as a warning |
| `Unauthorized` | 401. Pipe: never | never | only the status message changes |
| `TimedOut` | connected, but no answer within 5 s. Pipe: no line for 5 s | no answer within 1 s, or the pipe is busy | only the status message changes, so a busy player costs no progress |
| `Loading` | never | a file is being opened, or a stream waits for data | like `TimedOut`, with its own message |

**Reset** stores the watched time of a saved scrobble and drops the current one; unsaved progress is lost (Q12).

`PlayerSnapshot` has the identity (`item_id`, `key`), `file_name`, `title`, the raw `address`, `live`, the position (0–1), the length (`None` = unknown; an adapter must never give 0), the state (`Playing`, `Paused`, `Stopped`) and `repeat` (of one file).

## Two ways to VLC — `vlc/`

| | HTTP — `client.rs` | Pipe — `pipe.rs` |
|---|---|---|
| The user sets up | VLC's Web interface | also the script `vlc/vidzi.lua` ([vlc/README.md](../../vlc/README.md)) |
| Windows | one | all that run the script |
| Who starts | Vidzi asks every second | each window connects and sends a line every second |
| `SourceId` | `VlcWeb` | `VlcWindow(number of the connection)` |

Both only receive data and share one parser, `parse_status` (`models.rs`), because the script sends the shape of `status.json`. It rounds the length down to whole seconds, as VLC does there, so `video_duration` is the same both ways. Which way counts is decided in `Tracker` (below).

**Why a pipe, and why VLC connects to us.** Several VLC windows with the same HTTP port start without an error, because VLC sets `SO_REUSEADDR`: the first one answers and the others cannot be reached until it closes. So a window cannot notice that its port is taken and pick another one, and we would have to search for random ports. One pipe of ours with a fixed name needs no search, port or password.

### HTTP

`VlcClient::poll` GETs `http://localhost:{vlcPort}/requests/status.json` with Basic auth (empty user, `vlcPassword`). The 1 s connect timeout is deliberate: Windows takes about 2 s to refuse a closed port, and a connect timeout counts as `Unreachable`. An unknown `state` becomes `Stopped` with a log warning. `key` is the file name; `live` is always `None`.

**The address of the file** (#19) is not in `status.json`, only its name. The client takes it from `playlist.json`, a tree of folders (`children`) and items (`uri`), where it looks for the item whose `id` (a number written as text) equals `currentplid`, and puts the raw `uri` in `address`. `LocationCache` (`vlc/location.rs`) decides when to ask:

- once per playlist item: again only when `currentplid` or the file name changes. The known address is given with every poll of that item;
- each request has 1 s, because counting waits for it. After 3 failed attempts (also when the item or its `uri` is missing) the client gives up on that item with one warning. A failure never changes the `PlayerPoll`, so the scrobble still counts, just without a location. VLC may need more than 1 s to list a very large playlist: the item then has no location, and up to about 3 s of watching may go uncounted;
- `Unreachable` and `NothingPlaying` clear the cache, because VLC numbers its items from the start again after a restart.

### Pipe

`VlcPipe` is the server of `\\.\pipe\vidzi-vlc`: receive only, no remote clients. `accept` creates the next instance before it hands over the connected window, so one is always waiting. `first_pipe_instance` makes a second Vidzi (e.g. the development one) fail instead of sharing the windows at random; it tries again every second and the rest of the app works. It logs one warning, after the second failure, because when VLC is switched off and on in the settings, the old connections may hold the name for a moment.

`VlcWindow::poll` waits for the next line; one line is one counted second. The line has the full address (`uri`), so neither `playlist.json` nor `LocationCache` is needed. A line interrupted by the 5 s limit is kept and finished by the next `poll`. Only a disconnection ends a window.

The script uses the standard `io`, because `vlc.io` hides write errors and a restart of Vidzi would go unnoticed. It reconnects by itself.

## Polling mpv — `mpv/`

mpv has no pipe by default. The line `input-ipc-server=vidzi-mpv-main` in `mpv.conf` is enough for one window: all windows read the same name, but only the first gets the pipe, and an open one does not take it over later. For several windows the script `mpv/vidzi-ipc.lua` gives each its own pipe, `vidzi-mpv-<pid>`; it treats our own line as not set. With any other `input-ipc-server` the window is not tracked. Users do both themselves ([mpv/README.md](../../mpv/README.md)). The app looks for every pipe starting with `vidzi-mpv-`.

`MpvClient` keeps one connection per window. A poll writes all `get_property` commands at once (one JSON per line) and reads until each `request_id` is answered, skipping events. The pipe is taken out of the client for that time and put back only after the last answer, so after a timeout, an error or an interrupted poll it is closed and late answers cannot mix with new ones. A connection that turns out to be lost is opened once more within the same poll and time limit, so only a window that is really gone gives `Unreachable`.

- **Changing the file:** for a moment `playlist` already points to the new item while `path` is still the old one. `time-pos` is missing then, and that gives `Loading` before an identity is made of the two. `key` is `path`, `item_id` the `id` of the current `playlist` entry.
- **No `duration`** although `time-pos` is there: internet radio, or a file just being opened. `ItemMemory` (`mpv/item.rs`) believes it only for an item that never had a length, from the second poll in a row; otherwise `Loading`. The snapshot then has position 0, so the engine shows "Measuring the file length" and counts nothing.
- **`file_name`** is `filename` for files and `media-title` for streams. For a file without a title mpv gives its name as `media-title`, which counts as no title.
- **yt-dlp data** (`user-data/mpv/ytdl/…`, up to 700 KB of JSON as text) is read once per stream item, when there is a snapshot: yt-dlp has finished by then. It gives the page address, `live`, and for a broadcast the name without the date that yt-dlp adds to the title. "No such property" is final; a timeout is retried up to 3 attempts and does not change the poll.

## Where a file comes from — `media_source.rs`

`recognise` turns a raw address into `location` and `source`. The engine and the CSV import both use it, so it is the only place that cleans addresses. Only the beginning of the address decides; the disk is never checked and the file extension does not matter.

| Address | `source` | `location` |
|---|---|---|
| a drive (`F:\…`, `F:/…`) | `file` | with backslashes only, otherwise unchanged (nothing is decoded) |
| `\\server\…` | `file` | unchanged |
| `file:` | `file` | the Windows path, decoded (`file:///F:/a%20b.mkv` → `F:\a b.mkv`); an address that is not one is kept; a login is removed in both cases |
| `http(s)`, `rtsp`, `rtmp`, `mms`, `udp`, `rtp` | `stream`, also for an ordinary file | without the login, otherwise unchanged (for `udp` and `rtp` the part before `@` is not a login and stays) |
| `cdda`, `dvd`, `bluray` | `disc` | unchanged |
| anything else | NULL | without the login, otherwise unchanged |
| blank | NULL | NULL |

## The scrobbling engine — `scrobbler/engine.rs`

The heart of the app and the most delicate code. `Engine::step(poll, now, settings)` is **pure**: no I/O, no clock, just state in and `Vec<Effect>` out. Its tests play whole files poll by poll. Change it deliberately, together with a test.

**Identity** (B5) = playlist item id + `key` (the file name in VLC, `path` in mpv). The file name alone is not enough: every track of an audio CD in VLC reports the same one (`H:\`). The id survives looping and seeking. If either id is missing, the key decides. `file_name` is not part of it, because the name of a stream may come late or change.

**Length of the file.** The one the player reports. Otherwise (streams) an estimate: each poll gives `1 s / position change`, and the length is the **median** of the last 7 (`TOTAL_DURATION_QUEUE_CAPACITY`), which ignores a single jump. `length_is_reliable` allows saving at once with a reported length, but only with a full queue for the estimate.

**Each poll with a file** (`analyze`), in order:

1. No current scrobble, or another identity → `set_new_scrobble` (first stores the watched time of the previous one). Done.
2. While unsaved, update `file_name`, the title (VLC may send it a poll or two late), the location with its source, and `live`; a missing value does not wipe a known one. Then the length, and while unsaved `video_duration`.
3. Not `Playing` → nothing is counted. The watched time of a saved scrobble is written once if it changed (Q10). `last_position` is kept on purpose, so a seek during a pause is still seen after it (Q4). A live broadcast ends here, see below.
4. Length unknown → status "Measuring the file length".
5. Saved, and the position moved **back** so far that the rest of the file can still reach the threshold (`1 − position ≥` the required share; at 0.7, back into the first 30 %, e.g. a loop) → a new scrobble (Q6). Done.
6. Two separate things grow:
   - the **watched time** by 1 s, whatever the position did. It counts polls, not wall-clock time (Q1), and goes to the database; a part watched twice counts twice;
   - the **watched parts** (`WatchedRanges`, fractions of the file) by the part from `last_position` to this position (#53); a part watched twice is there once. A move forward by more than 3.5 s (`MAX_PLAYED_SECS`) is a seek and adds nothing; a seek back adds nothing and takes nothing away. A part that begins within 1.5 s of the start of the file begins at 0.
7. Not saved, length reliable and the share of the watched parts `>` the required share (`watched::required_share`: `percentageRequiredToScrobble`, but at most 98 %, as the very end of a file is never seen) → `Effect::Insert`. **A row exists only from this moment** (or later, if the database fails — see the write queue). `in_repeat` is the player's "repeat one" at this moment (Q7).

**Progress in the status** (`scrobble_duration` of `StatusUpdate` and `Status`, and the message) is the share of the watched parts × the length, so it may differ from the watched time in the database: smaller after a repeated part, larger at a speed above 1×.

`StatusUpdate.watched_parts` (`WatchedParts`: the ranges and the position as a fraction) is for the bar in the window, `None` whenever the length is. Its position follows the player also during a pause, unlike `last_position`; without an answer, or when VLC loses the length for a moment, it stays.

While the length is only an estimate and not reliable yet, the moves are kept in `early_moves` and the watched parts are made from them again at every poll, because whether a move was a seek depends on the length.

**Live broadcasts** (`live` = true, known only for mpv). Their length is only how much can be rewound, so `count_live` replaces steps 4–7: each `Playing` poll adds 1 s whatever the position, and the insert comes at `liveMinutesRequiredToScrobble`. There is no length (`video_duration` is NULL), so no cap on the watched time, no watched parts and no new scrobble after a seek back. The value in the scrobble decides: if `live` becomes known before the save, the counted seconds stay and the length and the watched parts are dropped; after the save it no longer changes.

**Two kinds of writes per scrobble.** `Effect::Insert` has no `scrobble_duration`. `Effect::UpdateDuration` gives it later: every 20 s (`DURATION_CHECKPOINT_SECS`, B2b), when playback pauses, when the scrobble ends, and at shutdown (`Engine::shutdown`, B2a). The value is capped at the file length in case the player freezes. A crash or logoff therefore loses about 20 s at most, as long as the database accepts writes.

`played_at` is the start of the play, or NULL when `saveDate` is off.

**The position** in `StatusUpdate` (seconds, reported length, and the time of the answer they came with) is only for Discord: it counts for nothing here and does not reach `Status`. An answer without one (`TimedOut`, `Loading`, no length) keeps the last one of the same scrobble. There is none for a live broadcast or while the length is only estimated.

## Sources and the loop — `scrobbler/sources.rs`, `tracker.rs`, `service.rs`

**Tasks** (`Sources` in `sources.rs`): for VLC one that polls the HTTP interface, one that accepts windows on the pipe and one per connected window; for mpv one that lists the pipes every second and one per window; and one that counts the running players. A slow or closed player therefore delays nobody else. Each poller ticks once a second and skips missed ticks (`MissedTickBehavior::Delay`), because the engine takes one poll as one second. The tasks of VLC windows have no clock: the script sends once a second.

They report through **unbounded** channels: an answer is a counted second, so it must not get lost while the loop waits for a locked database. Each carries the time it came, and the engine gets that as `now`. VLC's HTTP interface, the VLC windows, mpv and the counting of players have a channel each; closing it ends its tasks.

**Changed settings** (`Sources::apply`, `Tracker::set_tracked`, `set_settings`) touch only what they concern. Switching a player off closes its channels, and `Tracker` ends its sources as at exit: a saved scrobble gets its watched time, unsaved progress is lost. What still waited in the channels is handled first, so nothing late can bring a source back. A new port or password replaces only the HTTP task; its engine stays, so the scrobble goes on. New thresholds count from the next answer and take no saved scrobble back.

**The life of a window:** its task ends with the first `Unreachable`, which also removes its engine. If the pipe of mpv is still listed, it is tried again after 10 s, but `vidzi-mpv-main` in the next round, because the next window may already have that name; a busy one every second. Refused access (e.g. mpv run as administrator) is logged once and not retried while the pipe exists.

**`Tracker`** knows neither Tauri nor the clock. It has an `Engine` per source, the one `WriteQueue`, and the last status of each source. `shown` picks one by activity, then by the latest change of activity: playing > paused > a problem (wrong password, unreadable answer) > nothing loaded > closed. `TimedOut` and `Loading` keep the place of their source, so the window does not flip to another one and back; new files do not count as a new start either. When the source shown has nothing open (its last answer was "nothing loaded" or "closed"), no other source has either, and its per-player message is replaced by the general `NOTHING_PLAYING` ("Nothing is playing"). Problems keep their message. The same general message stands in when the player that was shown has been switched off, and with both off it is `NO_PLAYER_TRACKED` ("No player is tracked"), so no old file stays on the card, in the tooltip or on Discord. `others` gives the remaining sources that play or are paused, in the same order.

**VLC both ways at once** (`Tracker::add_vlc_window`): a window with the script also has the HTTP interface, so it would count twice, and HTTP does not say which window it answers for. Therefore the HTTP polls do not count while any window is connected through the pipe. `VlcWindowConnected` comes with the connection itself, before the first line, and ends the `VlcWeb` source: a saved scrobble gets its watched time, unsaved progress is lost. After the last window disconnects, the next HTTP poll counts again. A VLC window without the script next to one with it is therefore not tracked, which gives a warning (below).

**The loop** (`service::run`) starts a round for an event, for changed settings (a `watch` channel, which holds only the newest ones) and at least once a second (`ROUND_INTERVAL`). In each round the tracker handles what has come, Discord is told what it may show, the waiting writes are saved, then the status is shown, so it already reflects how the save went. Discord comes before the save, so that a locked database does not keep an old file name visible. The round every second is there so that waiting writes are retried also when no player answers or both are switched off.

| Effect | Action |
|---|---|
| `Insert` | `WriteQueue::push_insert` |
| `UpdateDuration` | `WriteQueue::push_duration` |
| `Status` | kept as the last status of its source |

**Stopping:** `Sources::stop` closes the channels (a polling task ends when it next tries to send) and returns the events still in them; `Tracker::finish` handles those and flushes every engine; then `save_before_exit`. Nobody waits for a poll in progress.

## The write queue — `scrobbler/write_queue.rs`

The **only** way scrobbles of the engines reach the database: the engine decides *what* to save, `WriteQueue` makes sure it gets saved, the service decides *when* to try. The engine does not know about failures; its "saved" means "handed over". The queue lives in memory, knows neither Tauri nor the clock, and is flushed in the same loop round in which something was added, so normally it is empty.

- **Order:** `flush` carries writes out oldest first and removes each only after success. The first temporary error (locked, I/O, disk full, read-only…) stops it, so a watched time never overtakes its insert.
- **One write per scrobble:** a newer watched time is merged into the write already waiting for that id.
- **Repeating is safe:** `db::scrobbles::insert_or_set_duration` only sets the watched time when the row is already there. The service relies on it: the blocking thread flushes a copy of the queue, and if that copy never comes back, the original is tried again.
- **AniList:** the engine knows nothing about Discord, so `save_waiting`, through which every save goes, also the last one at exit, first calls `fill_anilist`. It asks `DiscordState` for the entry of each waiting insert. One already filled in stays, whatever changes in the window; a scrobble without one is asked about again at every attempt.
- **Hopeless writes are dropped** and logged as an error with their full data: a constraint violation, or a watched time of a scrobble without a row (`AppError::ScrobbleNotFound`). Otherwise they would block the queue for good. The latter is only an info line without the data, because it is what happens after the user deletes the scrobble that is playing. After a dropped insert, later watched times of that scrobble are dropped and logged too, and the ✓ is shown until the play ends (nothing is waiting any more).
- **Retry:** after a failure the next attempt waits `SAVE_RETRY_DELAY` (30 s); new writes only join the queue. Later rounds retry whatever the players are doing. A locked database fails after `BUSY_TIMEOUT` (1 s, `db/mod.rs`), because the loop waits for the writes.
- **Log levels:** waiting is a warning, a definitive loss is an error, and both carry what is needed to restore the scrobble by hand (`PendingWrite::describe`: JSON with the column names). Each failed attempt logs one line with the reason and the number of waiting scrobbles; the data ("Waiting to be saved: …") follows only for writes that are new or whose watched time changed since they were last logged (`not_yet_logged`), so a long failure does not rotate the useful logs away. Errors are the dropped writes and what is left at exit.
- **After a success:** "Scrobbled: …" in the log and one `scrobbles-changed`.
- **At exit:** `save_before_exit` makes one last attempt, ignoring the delay, with its own limit (`FINAL_SAVE_TIMEOUT`, 1.5 s) to stay within `EXIT_FLUSH_TIMEOUT`. What is still waiting goes to the log as errors with full data, also when it was already logged as a warning: "Not saved before exit" when the attempt failed, "May not have been saved before exit" when it ran out of time, because the blocking thread may still finish the write — look for the id in the database before restoring such a row. There is no copy on disk: a crash or logoff while the database is failing loses the queue.

The CSV import does not use the queue: it is one transaction, and the user sees its error at once.

## Status, events and tray — `status.rs`, `tray.rs`

`StatusState` (an `Arc<Mutex<LiveStatus>>`, the `Status` plus the warnings about the settings) holds the message, the current scrobble, `discord` (what Discord shows about it, below), watched and total time, `progress` (the bar, below), whether it is saved, `otherScrobbles` and `warnings`. It is saved (✓) only when the engine says so **and** its insert is not waiting in the write queue; a waiting watched time keeps the ✓ (`is_saved`, also for the other scrobbles). `otherScrobbles` are short entries for `Tracker::others`: player, name, playing or paused, times, saved. `warnings` are the unknown keys in `settings.json`, as it was last read (at start-up or at the last save), plus one about scrobbles waiting for the database and those about untracked windows, while they apply; `LiveStatus` keeps those about the settings apart and rebuilds the list on every update. `StatusState::apply` runs every loop round, but only a status that differs from the last one is emitted and refreshes the tooltip, after the lock is released.

**The bar** (`Status.progress`, null for a live broadcast and without a length): the watched `ranges` and the `position` as fractions of the file, `scrobbleAt` (where the file will count if it is played on without seeking; what was already watched on the way adds nothing, so it moves behind it) and `missingSeconds`. `scrobbleAt` is null when the file ends first, or less than 1 s later (the last answer may come that long before the end); then the window says how much is missing. `Progress::new` counts both with the threshold `LiveStatus` has from the settings, in every `apply`, from the last update of the engine, so a changed threshold shows with the next round also during a pause. Once the engine has issued the insert, `scrobbleAt` is null and `missingSeconds` 0, also while the insert still waits for the database: there is nothing more to watch, only the ✓ has to wait.

**Untracked windows:** every 30 s `processes::check` runs `tasklist` once and counts `vlc.exe` and `mpv.exe`; `scrobbler/untracked.rs` compares that with what `Tracker` follows. Tracked VLC windows are those connected through the pipe, or one if HTTP answers. A player that is switched off counts as not running, so there is no warning about it.

- *mpv is not tracked*: mpv runs and there is no `vidzi-mpv-*` pipe. Shown after the first check, gone with the first pipe.
- *N windows are not tracked*: more than one process of a player and fewer tracked windows, in two checks in a row, because a window that is just opening or closing looks the same. Between the checks the number can only go down, e.g. to none when the missing window connects. Never together with the first one for mpv, and not for mpv while a tracked window has a pipe from our script (any name but `vidzi-mpv-main`). A single VLC with HTTP off gives no warning, only the status message.

The exception for the script is there because a helper process counts as a window too: some mpv add-ons run a second `mpv.exe` (e.g. thumbfast). With only `vidzi-mpv-main` they still give a false warning; that and `tasklist` are to be decided in [#25](https://github.com/MarcinSkic/vidzi/issues/25).

| Event | Payload | Sent |
|---|---|---|
| `status-changed` | the whole `Status` | when it has changed |
| `scrobbles-changed` | none | after an insert, a watched-time update, a CSV import that added rows, an edit or a deletion in the window |
| `window-shown` | none | after `show_main_window` (tray, second launch); focus alone is not enough, because WebView2 can hold it before the window is first shown |
| `update-changed` | the whole `UpdateStatus` | when the state of updates changes |
| `discord-changed` | the whole `DiscordConfig` | after a change of the switch, the folders or the entries of files, from the window or the tray |
| `settings-changed` | the whole `SettingsView` | after a setting was saved in the window |

The tray has a "Show window" / "Show on Discord" (with a check mark) / "Check for updates" (or "Install update X.Y.Z") / "Quit" menu (right button only), shows the window on a left double click, and has a tooltip: the product name; the message, with ✓ once the current scrobble is saved; its title or file name; `+N more` when there are other scrobbles. Windows allows 127 UTF-16 units, so `tooltip_text` cuts the title, never the other lines. The window's `StatusCard` hides the progress message while the bar with the threshold shows the same (`isBarShown`, which is whether there is `progress`; `pages/main/statusMessages.ts` matches the texts). The tray lives on the main thread: `refresh_tooltip` queues the work with `run_on_main_thread` instead of waiting, and reads the status there, so the newest one wins.

## Discord — `discord/`

While the main scrobble plays, and for a while after it is paused, Discord shows one or two lines of text (#22, #33), made by the templates of its folder (#37), the cover of an AniList entry of the folder (#35) or of the file (#39), and a progress bar (#34). The rule for every doubt is to send nothing.

**What may be sent** (`presence.rs`, pure): only for a `source` of `file` with a `location` inside one of the chosen folders (whole folder names are compared, without letter case) and only when switched on. `find_file` is the only place with these rules: it gives the deepest matching folder, whose regex and templates count, also when they then show nothing, and the entry, the file's own or else the one of the folder. The path of the folder and the address are never sent. A path with `.` or `..`, a device path (`\\?\…`) and a name without an extension (it may be a folder) give nothing. Only the main scrobble counts: when it may not be shown, a safe one in another window is not shown instead.

**The fields** (`Fields` in `template.rs`) are what a template can use about one file:

- `file`: the name without its extension, cut out of `location`, the same text that was checked against the folders.
- `title`: the title from the player, only when `file_name` is the last part of `location`, because over HTTP VLC gives the title and the path in two answers, which may be about different files.
- `anilist`: the title of the entry.
- `index` (a number) and the named groups (text): found by the regex of the folder in `file` (`name_parts.rs`, pure). `index` is the group with that name; only a pattern without one takes the first unnamed group that caught something. More than 4 digits are no number. A group cannot have the name of another field or of a function of the templates, and a pattern without any group is refused; an empty one finds nothing. `NameParser` keeps the last compiled pattern, because it is asked at every event of the players.

The number and the groups are never stored: they are read from the name each time, so a corrected regex works at once, also for old files.

**The templates** (`template.rs`, pure) are in the syntax of Jinja2 (`minijinja`), one for each line. A missing or blank value is left out of the fields, and `UndefinedBehavior::SemiStrict` makes it an error, except in `{{ anilist or file }}` and `{% if … %}`. An error, or a text too short for Discord, in the first line means that nothing is shown; in the second one only that line is missing. A text too long is cut.

- **Limits:** the work of one template is limited (`FUEL`), so an endless loop ends with an error. A template has at most 1000 bytes, because each operator in a row (`not not …`) takes the library deeper into the stack, and tens of thousands of them would end the whole app. The function `namespace` is removed for the same reason: with it a template could put a value into itself, and printing that never ends.
- **`check` before saving:** later a mistake would only show nothing, or the wrong alternative. It refuses bad syntax, unknown fields and whatever fails with sample data, e.g. an unknown filter. Then it tries again with fields missing, one at a time and one after another, because in `a or b|filter` the second part runs only without the first. A branch that no sample gets to, e.g. `{% if type == 'OP' %}`, is not checked.

**AniList** (`anilist.rs`): a folder may have an entry with a title and the address of a cover, and so may a single file, e.g. an opening. The entry of the file replaces the one of its folder, title and cover together; the templates stay those of the folder. A cover is shown whenever the entry has one, whatever the templates say. Subfolders get all of this too, until they are on the list themselves.

The entry of a file belongs to the path, so a moved file has to get it again. It can be given only to a file inside a listed folder. Removing the folder keeps the entries of its files. They still work when another listed folder contains the file; otherwise nothing is shown, but they can be removed, and work again when the folder is back.

- **The question** (`anilist::fetch`) is one POST to `graphql.anilist.co`, only after a click on "Fetch", with nothing but the number from the link. It holds neither the database nor the lock of `DiscordState`, and saves nothing. The title is the English one, else romaji. Only a cover from `anilist.co` or its subdomain is taken, by the same check as when the window sends the entry back to be saved.
- **Saving** (`set_discord_folder`) checks the whole form (entry, regex, both lines), then writes the entry and the folder in one transaction. The title corrected by the user belongs to the entry, so it changes in all folders and files with it. `set_discord_file_anilist` saves the entry of a file. Taking the entry away from a folder, or removing the folder, leaves it in its table.
- **The preview** (`preview.rs`) shows what an unsaved form would give for the videos (by extension) directly in a folder from the list. It reads their names on a blocking thread and then uses the same `find_file` and templates as a file that plays, also with the files' own entries. It cannot know the title in a file and puts `‹title›` there. A mistake in the form is not an error of the command but comes back next to its field, without files; the lines are checked only with a valid regex, because they may use its groups.

**The window shows the same** (`Status.discord`): both lines and the cover, instead of the title or name of the file. It is the `Content` of `presence_content`; `DiscordState::content_of` asks it about the scrobble shown, also when it has been paused so long that Discord itself gets nothing. `service::run` passes the answer to `StatusState::apply`, after the save, so a change made during the save counts. Neither knows why something is shown, and `discord/` does not know about `Status`. There is no event of its own: a change of the settings reaches the card with the next round of the loop, within a second. `CurrentScrobble` only displays the value and does not read the `discord` store. The tray tooltip still has the title or name of the file.

**The scrobble gets the entry too** (`entry_for_scrobble`), by the same rules, but also while Discord is off, and only when `file_name` is the last part of `location`; see the write queue above.

**The state** (`state.rs`): `DiscordState` holds the user's choices, the status of the playing scrobble and the sender to the Discord task behind one lock. So a change is applied to what plays at once, without waiting for an event of the players: a poll of a VLC that hangs takes 5 s. `db/discord.rs` reads and writes the tables `discord_folders` (`path`, `anilist_id`, `name_regex`: NULL = the default pattern, empty = none, `line1`, `line2`: NULL = no second line, `thumbnail_source`: NULL = as in the settings; only for the lists in the window, not for Discord), `discord_files` (`path`, `anilist_id`), `anilist_entries` (`id` from AniList, `title`, `cover_url`, `fetched_at` = the last save) and `discord_settings` (one row, `enabled`, `pause_minutes`); paths are compared in Rust, by the rules of `presence.rs`, because `NOCASE` knows only ASCII.

- A change goes to the database first, then to memory. Changes of the folders and files update both while holding the app's connection, so the order is the same in both.
- **Switching off** works in memory at once, also when the save fails; the error is returned and "off" lasts until the next start. Requests are numbered and only the newest is written and applied, so "on" never overrides a later "off".
- Then `announce` sends `discord-changed` and sets the check mark in the tray, also after a failed switch, because Windows turns the mark over by itself.
- The error for an unusable folder names its path, so it is for the window only, not for the log.

**The progress bar** (`progress.rs`, pure): Discord gets the moments of the start and the end of the file and moves the bar by itself. `Times` counts them from the moment of the player's answer, which the engine keeps with the position, so neither a locked database nor a change of the settings between two answers moves the bar. Without a position there are no times and no bar.

- `Sent` decides what is worth sending. Another line or cover, another file (by `location`, which is only compared, never sent), or nothing to show goes at once. For the same file with the same content, only a correction: the start differs by more than 3 s (a seek, a loop, a stall, a speed other than 1×), the length by at least 1 s, or the bar appears or disappears.
- At most one correction per 5 s, because Discord takes about 5 updates in 20 s. One that comes too soon is not remembered as sent, so the next round of the loop finds the difference again.
- A pause (#32): Discord cannot stop the bar, so the activity stays without the times, with "Paused" at the end of the second line (`Content::paused`; only on Discord, not in the window), and after `pause_minutes` (default 2, 0 = at once) it is removed. The time counts from `Playback::Paused { since }`, the first answer of the player with the pause, which `Tracker::shown_playback` gives. The loop runs at least once a second also during a pause, so each round checks whether the time is over. Stopped, closed or a problem (`Playback::Nothing`) removes it at once.

**The task** (`client.rs`) gets only what `Sent` lets through, over a channel. Nobody waits for it, also at exit. It connects only when there is something to show. `pipe.rs` is its transport: it opens the first of the pipes `discord-ipc-0`…`9` that lets us in, and `exchange` sends one message and reads the whole answer.

- Something to show → connect if needed, send, read the answer. Nothing → close the connection, which removes the activity.
- Every 15 s without news: a ping, or another attempt to connect, which sends the same times, as they do not get old.
- Discord may never answer, so an exchange has a limit of 5 s, from the write to the last byte of the answer. An answer announced as longer than 1 MiB is refused before the memory for it is taken.
- Any error drops the connection, and so does an interrupted exchange: a late answer would be taken for the next one. `try_show` takes the connection out and puts it back only after a success.
- The task listens to the channel also while it waits for Discord (`show_and_listen`). "Show nothing" and the end of the app close the connection at once. Another file does not: it is sent right after the exchange, however that ends. Only the newest message counts.
- No answer on a connection that worked before: one more attempt at once, with a new connection, then every 15 s. No answer on a new connection, or any other error: the next round.
- Log: Discord not running and a bad answer are `debug`, a refusal is one `warn` per cause. No answer is a `warn` with the step (handshake, activity, ping), repeated only when Discord has worked in the meantime. Only codes and steps are logged, never the text, the address of the cover or Discord's message, which could quote it; the errors of `pipe.rs` leave out those of serde for the same reason.
- Known limit: tokio cancels an unfinished read when a pipe is dropped, but not an unfinished write, which would keep the connection open. Our messages are small and fit in the buffer of the pipe, so a write does not wait for Discord.
- The tests talk to a stand-in on a real pipe with a random name (`FakeDiscord` in `pipe.rs`), never to `discord-ipc-*`.

## Pictures in the lists — `thumbnails.rs`, `image_cache.rs`, `windows_thumbnails/`

The window loads the picture of a scrobble (#24) from the protocol `thumb`, on Windows `http://thumb.localhost/<id of the scrobble>`. It gives nothing but the id, so it can reach neither a file nor an address of its choice. Anything without a picture is a 404 without a body (`no-store`).

- **Where from** (`sources`, pure): the cover of the entry that the file has now (`find_file`), or without an entry the cover of the one saved with the scrobble; and the thumbnail of Windows. Which goes first is chosen by the folder that `find_file` gives (`thumbnail_source`), and otherwise by `thumbnailSource` in the settings; a file with its own entry also goes by its folder. The second one is used when the first is missing or its download has failed. While the cover only waits too long for its turn (`Answer::NotYet`), the answer is a 404, so that the window asks again later and does not keep the thumbnail of Windows. A current entry without a cover does not bring back the saved one, which could be of another anime. Only for a `source` of `file` with a folder (`folder_of_file`). A new source is a new `ImageSource`, or another address for `Remote`.
- **`ImageCache`** knows only addresses, not AniList. The file is named by a hash of the address (UUID v5), written under a temporary name and renamed. One download at a time; the ones waiting (20 s at most) look at the disk again when their turn comes, so many rows with one cover make one download. Failed addresses are remembered until a restart. Only HTTPS, also after a redirect, at most 5 MB in 15 s, and only JPEG, PNG and WebP by the first bytes. Nothing is ever removed from the directory.
- **`WindowsThumbnails`** has 4 threads of its own, because a file on a disconnected network drive can hold a call for a minute and it cannot be stopped. Covers do not depend on them. The newest request goes first, the oldest of more than 200 is dropped, and after 20 s a request gives up. A thread on which COM does not start ends, so that its files do not count as failed. A failed file is remembered with its size and time, so a changed one gets another try; a missing one is not remembered. Windows keeps the thumbnails itself.
- **`shell.rs`** is the only `unsafe` code of the app. COM runs on each of those threads, and every handle is in a small type that frees it in `Drop`.
- **The database** is locked only for the one query (`thumbnail_row`), with two lookups at a time.
- **The answer** has `Cache-Control: no-cache` and an `ETag` of the content: another AniList entry or another choice of pictures changes the picture of the same scrobble, so a kept one is used only after asking, and a 304 comes when nothing has changed. This is not enough for a picture already shown in the window, which WebView2 does not load again: `stores/thumbnails.ts` forces that by changing `?v=` in the address. Rust ignores that part.
- The log never has an address, a path or a name, only the kind of error.

## Updates — `updater.rs`

`tauri-plugin-updater`, used only from Rust: the window has no permission for its commands. Debug builds have no updater and no item in the tray menu.

- **When:** at start-up, then 24 h after a successful check or 1 h after a failed one, and from the tray menu. `UpdateStatus` says what to show. A check in the background shows only a found update and logs its failures; one from the tray opens the window, which reports every outcome in a toast (`UpdateAlert.vue`).
- **What it trusts:** `latest.json` of the newest GitHub release says which version there is. The installer must be signed with our key (`pubkey` in `tauri.conf.json`), and `requireSignedVersion` compares the signed version with the announced one, so an old release cannot be passed off as a new one.
- **Installing** starts only after a click (tray or window), because the restart loses the progress of a file below the threshold. `begin_install` lets only one click through. The installer is downloaded to memory and verified first; a failure there leaves the app running and the update on offer.
- **Handing over:** `Update::install` ends the process with `std::process::exit`, so neither `ExitRequested` nor `RunEvent::Exit` comes. `hand_over_to_installer` therefore first stops the scrobbler and waits for its last write, as "Quit" does, and saves the window state. If the installer cannot be started, a message box follows and the app restarts, because the scrobbler cannot be started again.
- **TLS** is `native-tls` (Schannel), so its fixes come with Windows Update. The updater ignores the system proxy set in Windows, because the `system-proxy` feature is off.

## Commands — `commands.rs`

| Command | Returns |
|---|---|
| `get_status` | `Status` |
| `get_scrobbles(filters, page?, sort?)` | `HistoryPage`: one page of `ScrobbleModel`, newest first by default, with `total` and `days` |
| `get_scrobbles_by_file(filters, page?, sort?)` | `PageResult<GroupedByFile>`, most played first by default |
| `get_scrobbles_by_folder(filters, grouping, page?, sort?)` | `FoldersPage`: one page of `GroupedByFolder`, most played first by default, with `total` and `withoutFolder`, the number of matching scrobbles in no folder. `grouping` is `fullPath` or `name` |
| `get_total_time(filters)` | `TotalTime` |
| `get_scrobbles_by_period(filters, period)` | `ScrobblesByPeriod`: plays and watched time per local `year`, `month` or `day`, oldest first, the number of undated scrobbles, and `firstDay`, the local day of the first dated one (for the average per day) |
| `check_file_regex(pattern)` | what is wrong with the pattern, `null` when it is valid |
| `get_target_summary(target)` | `TargetSummary`: how many scrobbles an edit or a deletion would reach, their common title and path, and the files among them with their own AniList entry. `target` is `ScrobbleTarget` (see Editing below) |
| `update_scrobbles(target, changes)`, `delete_scrobbles(target, deleteAnilist)` | number of scrobbles changed or deleted; none at all is an error. `changes`: `fileName`, `title` and `location` (`null` = leave as it is, an empty title or location = remove it), `renameInPath`, `updateAnilist`. Changed entries of files come as `discord-changed` |
| `import_csv(path)` | number of scrobbles added |
| `get_settings` | `SettingsView`: the settings, `activeDbPath` (the database in use), `defaultDbPath` and `isRestartNeeded` |
| `save_setting(change)` | nothing; the new state comes as `settings-changed`. `change` is an object with one key, as in the file: `{ "vlcPort": 9080 }`. After an error nothing has changed |
| `open_data_dir`, `open_log_dir` | nothing; open Explorer on the folder of the database in use / the logs |
| `get_update_status` | `UpdateStatus` |
| `install_update` | nothing, at once; the outcome comes as `update-changed` |
| `get_discord_config` | `DiscordConfig` |
| `set_discord_enabled(enabled)`, `set_discord_pause_minutes(minutes)`, `add_discord_folder(path, form)`, `add_discord_folders(paths)`, `set_discord_folder(path, form)`, `remove_discord_folder(path)`, `set_discord_file_anilist(path, entry)`, `remove_discord_file(path)` | nothing; the new state comes as `discord-changed`. `form` is `FolderForm`: `anilist` (or `null`), `nameRegex`, `line1`, `line2`, `thumbnailSource` (`cover`, `file` or `null` = as in the settings); a mistake in any of them is an error and saves nothing. So is an entry for a file outside the listed folders. Removing what is not there is no error |
| `fetch_anilist_entry(link)` | `AnilistEntry` from AniList; saves nothing |
| `preview_discord_folder(path, form)` | `FolderPreview`: `nameRegexError`, `line1Error` and `line2Error` (or `null`), the `groups` of the regex, and `files`, the videos directly in the folder, sorted by name, each with `index`, `line1` and `line2` (or `null`). The folder may also be one that is not on the list yet. An error only when its path cannot be used or it cannot be read |

Commands are thin; logic belongs in `db/`. Database commands are `async` and go through `db::with_db`, because a plain `fn` command runs on the main thread. Those that can fail return `Result<T, AppError>`; `AppError` (`error.rs`) serializes to its message text.

## Persistence — `db/mod.rs`, `db/scrobbles.rs`, `time.rs`

The table `scrobbles`, with indexes on `file_name` and `played_at`:

| Column | Meaning |
|---|---|
| `id` | lowercase UUID; v4 for new rows, converted rows keep their old GUID |
| `file_name`, `title` | from the player or the CSV; `title` may be NULL. For a stream in mpv `file_name` is its title |
| `played_at` | when the play started; NULL for imports without a date and with `saveDate` off |
| `created_at` | live: the same start time; CSV: the time of the import; converted rows keep the value of the old database |
| `video_duration` | length of the file in seconds; NULL when unknown and for live broadcasts |
| `scrobble_duration` | seconds actually watched; NULL for imports and until the first update |
| `in_repeat` | 0 or 1 |
| `source` | `file`, `stream` or `disc`; NULL when unknown (see `media_source.rs` above) |
| `location` | full path or URL; NULL when the player or the CSV did not give one |
| `live` | 0 or 1, from yt-dlp through mpv; otherwise NULL, so always for files, VLC and the CSV |
| `player` | `vlc` or `mpv`; NULL for the CSV |
| `anilist_id`, `anilist_title` | the AniList entry that the file or its folder had when the scrobble was saved; NULL without one and for the CSV |

`source`, `location`, `live` and `player` came with v2 of the schema and are NULL in all rows from before it. v3 added the two tables of Discord (above), v4 `anilist_entries`, v5 `discord_files`, v6 the two AniList columns here and the templates of the folders, made from the modes there were before so that Discord shows the same, v7 `pause_minutes`, v8 `thumbnail_source` of the folders.

`anilist_id` has no foreign key on purpose: a broken one is a constraint violation, for which the write queue gives a scrobble up. `ScrobbleModel` does not carry the two columns yet; showing them in the history is [#38](https://github.com/MarcinSkic/vidzi/issues/38). The number of the episode is not stored (see Discord above).

- **Times** are UTC RFC 3339 text with milliseconds and `Z`, written only by `time::format_utc`. The width is fixed, so text order is time order — range filters and sorting rely on it.
- **Migrations:** `MIGRATION_STEPS`, run by `rusqlite_migration`, which counts them in `PRAGMA user_version`. Only ever append an `M::up`.
- **Old databases are refused:** `ensure_not_legacy` recognises the EF schema of VLC Tracker and the early development (F1) schema and returns `AppError::LegacySchema`. It must run before the migrations, because the F1 schema also has `user_version = 1`. This detection is all the app knows about EF; nothing in the repo reads that format.
- **Locked by another program:** `open` sets `BUSY_TIMEOUT` (1 s), so the window and the CSV import also report a locked database after a second.
- `open_read_only` (used by `examples/dump_stats.rs`) neither writes nor migrates. It keeps the default wait of 5 s, because nothing waits for it.

## Filters, paging and statistics — `db/filters.rs`, `db/paging.rs`

- Every read starts from `build_where(&Filters)`, which gives a `WHERE` fragment and its parameters. **New statistics must do the same.** Filters: `fileRegex`, `fromDate`, `toDate` (inclusive instants), `excludeImported`. A field with another name is an error: an ignored filter would choose more scrobbles than the window shows, also for deleting.
- `fileRegex` matches `file_name` **or**, for a `source` of `file`, `location`. Addresses of streams and discs are not searched. So it can match only some of the scrobbles with one name, by their folder.
- The regex is the SQL function `regexp` registered by `register_functions`, on the Rust `regex` crate: unanchored, case-sensitive, no lookaround or backreferences. `build_where` compiles it first, so a bad pattern is a clear `AppError::Regex`. `file_regex_error` (the command `check_file_regex`) uses the same function, so the message under the field always agrees with the queries.
- **"Imported" means** no `played_at`, or no (or zero) `scrobble_duration` — how CSV rows look. It is inferred, not stored, so a live scrobble recorded with `saveDate` off also counts as imported, and so does every fresh one until its first watched-time update (at most about 20 s of playback). Rows without `played_at` never match a date filter.
- Watched time in aggregates is `COALESCE(scrobble_duration, video_duration, 0)`.
- `by_period` groups by `strftime(<format>, played_at, 'localtime')`, so a play at 0:30 counts for the local day, as in the window's date filters. The format comes from the enum `Period`, never from the frontend. One query gives everything: rows without `played_at` form the NULL group, returned as `undated`. Periods without scrobbles are left out; the frontend adds them.
- `history_page` adds to a page sorted by date the sums of its local days (`days`), taken from `by_period`, so they cover the whole day, also its scrobbles on other pages, under the same filters.
- `group_by_folder_page` groups by the folder a file is directly in, its whole path or only the name. The folder is worked out by SQL functions made from the rules in `presence.rs` (`folder_path`, `folder_name`), once per row in a `WITH … AS MATERIALIZED` that holds the whole `build_where`. Letter case does not matter, also in Polish letters (`unicode_lower`); of several spellings `MIN` shows one. Scrobbles that are not of a file, or have no usable path, are in no group and are counted in `without_folder`. Unlike on Discord, a file without an extension counts.
- Each file and folder has `thumbnail_scrobble_id`: the newest matching scrobble with the path of a file, those without a date last. Its picture stands for the group.
- `PageRequest` (100 rows by default, at most 1000) becomes `LIMIT`/`OFFSET`, and `PageResult` adds the `total` for the page count. Sort columns are enums (`HistoryColumn`, `FilesColumn`, `FoldersColumn`) mapped to fixed SQL. NULLs go last in both directions, and a unique tie-breaker keeps pages stable.

## Editing and deleting — `db/editing.rs`

- `ScrobbleTarget` says which scrobbles: `one` (a row of History), `matching` (the same file name and title, whatever the filters; no title and an empty one are the same) or `file` (a row of Files: only the plays that match the filters, as counted there). Counting, changing and deleting share `target_where`, so a confirmation counts the same scrobbles that then change.
- The number in a dialog is from the moment it was opened. Saving chooses the scrobbles again, so a play added in the meantime also changes; the notification gives the real number. A scrobble still waiting in `WriteQueue` is not in the database yet, so an edit does not reach it.
- `file_name`, `title` and `location` can be edited. A new `location` goes through `media_source::recognise`, which also gives the new `source`; a path that is not a full one, or ends with a slash, is refused. `rename_in_path` puts the new name at the end of every path that ended with the old one, so different folders stay. The disk is never asked or changed.
- **The AniList entry of a single file** goes by its path, so it follows a changed one, in the same transaction (`discord::state::edit_scrobbles`): copied while any scrobble in the database still has the old path, otherwise moved. An entry that the new path already has is never replaced. A path whose last scrobble is deleted, or gets no path of a file, loses its entry. The user can switch all this off in the dialog. A new path may be outside the folders on the list; the entry then waits for its folder.
- **Cost:** the scrobbles always change in one statement, whose `WHERE` uses an index. Paths are compared by `path_key`, the same text for all spellings of a path. Only when a chosen file has an entry does `count_by_key` read the paths of the whole table, once for all such files. That is a scan on purpose: SQLite has no small form of letters such as `Ż`, so an index on `location` would not help, and it would slow every save. With 100,000 scrobbles the scan took about 30 ms, and editing five of them under 10 ms.
- The engine does not know about it. Deleting the scrobble that is playing makes its later watched times fail with `ScrobbleNotFound`; they are dropped with an info line in the log, and the play is not saved again. The status card keeps the old name and the ✓ until the play ends.

## CSV import — `db/csv_import.rs`

Header `FileName,Count,Title,VideoDuration,Date,Location`; only `FileName` is required, but without `Count` nothing is added. Each row becomes `Count` scrobbles without a watched time. `Date` is RFC 3339 with an offset, or local time / a bare date, converted to UTC in the computer's time zone. `Location` is a path or a URL; `source` comes from it (`media_source::recognise`), and an empty cell leaves both NULL. Everything is parsed first and inserted in one transaction: all or nothing.

## Settings, logging, autostart — `settings.rs`, `paths.rs`

- `settings::load` runs once, at start-up. A missing file is written with defaults; an invalid one is `AppError::InvalidSettings` and the app does not start, because silent defaults could switch `dbPath` to an empty database. Unknown keys become `warnings`.
- **Saving** (`settings::save`, #12) is the only thing that changes an existing file: one key (`SettingsChange`), only after a change in the window. The file is read again first, so changes made by hand in the meantime and unknown keys stay (the order and spacing may not), and everything in it is applied. It is checked by the same `parse` as at start-up, before the change, so a file that is already invalid is left alone, and after it, so a value the app would not start with is never written. The new text goes to a temporary file, which is then renamed.
- **A new `dbPath`** is also checked by `db::check_new_path`: a full path in an existing folder, and an existing file has to be a database that `open` accepts. Nothing is created or moved.
- **`SettingsState`** holds the settings in use and the path of the open database. `save_change` does one save at a time on a blocking thread: the file, memory, the log level, `StatusState`, the scrobbler (`ScrobblerHandle::apply`), then `settings-changed`. Everything works at once except `dbPath`, which waits for the next start; `isRestartNeeded` says so.
- **Privacy:** the type `Password` hides the password from `{:?}` and from the errors. The messages of `save_setting` may contain the user's path, so the window shows them and logs only which key failed.
- Log file `vidzi.log`, rotated at about 1 MB with 5 old files kept; debug builds also log to the console. With invalid settings, logging starts at the default level so that the refusal is logged. The plugin cannot change its level later, so it is built with `trace` and a filter that asks for `log::max_level()` each time; that also covers messages from the window, which skip the check in the `log` macros. The HTTP client is limited to `warn`. Frontend errors go to the same file through `logError`.
- `startup-error.txt` goes to the log directory, or to the temp directory as `vidzi-startup-error.txt` if the failure came before the directories were known. The next successful start removes both.
- Autostart is not the app's job: the installer asks about it and writes the `Run` entry ([build.md](build.md)).

## Frontend data flow — `src/`

`MainPage` starts the Pinia stores; components read them, and everything from Rust passes through `src/services/tauri.ts`, which parses it with the Zod schemas in `src/types/`.

- **`stores/status`** subscribes to `status-changed` first and only then calls `get_status`, so no change is lost in between. **`stores/update`**, **`stores/discord`** and **`stores/settings`** do the same with `update-changed`, `discord-changed` and `settings-changed`. The actions of the last two change nothing in the store: the event brings the result.
- **The Settings tab** saves each setting by itself. `useSettingField` holds the text of a field: it is checked while typing and saved on `change` (`settingValues.ts` turns it into the value, e.g. a percentage into a share). It follows the saved value only while the user has not changed the text, so no event replaces what is being typed. One field has one save at a time, and a value entered meanwhile is sent after it. After a failed save the text stays, with the reason under it; switches and choices show the saved value again. `useSaveSetting` shows and logs the failure for all of them.
- **`stores/stats`** holds one `query` (filters, pages, sorting) and the data loaded with it. `load` commits both together and only on success, so a failure leaves the old rows and the old query in place. Requests are numbered; only the latest may change the state. It supersedes the one still in flight, so it starts from that one's query and also reloads its parts; otherwise sorting while new filters load would lose them. A page clicked at such a moment becomes the first one, because its number belongs to the old list.
- **Filters apply by themselves** (`pages/main/useFiltersForm.ts`): the regex 400 ms after typing stops or on Enter, the rest at once. `applyFilters` first asks `check_file_regex`; an invalid regex only sets `fileRegexError`, shown under the field, and nothing is loaded. Checks are numbered like loads. Unchanged filters load nothing, so the page stays, unless the last load failed.
- **`stores/theme`** holds the choice System / Light / Dark (`localStorage`). `main.ts` creates it before mounting, so the `.dark` class is there before anything is drawn. `setWindowTheme` colours the title bar; on Windows, Tauri passes the theme on to WebView2, so `prefers-color-scheme` is the theme of Windows only while the choice is System.
- **`composables/useLiveRefresh`** refetches after `scrobbles-changed`, at most every 5 s and only while the window is visible; changes while it is hidden give one refetch when it is shown.
- **The chart** is the store's part `periods`, loaded with every change of filters but not for a page or a sort. The level (years, months, days) follows from the filters being loaded (`periodLevel` in `lib/periods.ts`) and is kept with the data, the filters and the local day of the load, so the bars always match their labels. `lib/periods.ts` also adds the empty periods up to today and cuts the first and last bar to the range, so a click on a bar selects exactly the scrobbles it counts. `lib/chartScale.ts` picks round numbers for the axis.
- A bar, an arrow or "one level up" in `PeriodChart` emits days; `MainPage` passes them to `setDays` of `FiltersForm`, which owns the fields, and they are applied like any other filter.
- **The measure** (plays or time, `localStorage`) decides what the bars in the chart and in Files show. `setMeasure` also moves the sorting of Files from one measure to the other, keeping the direction.
- Filter days are local: `lib/filters.ts` turns them into the UTC start and end of the day.
- `DataTable` (TanStack) does no paging or sorting itself: it emits the new state and the store asks the backend. Column ids equal the backend's sort column names. With `groupLabel` it puts a heading above the first row of each group; History uses it for days, only while sorted by `playedAt`, and every page starts with one.
- **The menu of a row** (right button) is there only when `DataTable` gets the slot `rowMenu`, which holds the items: in History `ScrobbleMenu`, in Files only `EditMenuItems` (edit, delete), because a row there has no path. It is one menu for the whole table and keeps the row it was opened for, because the rows are refreshed under it. `FileAnilistDialog` is one instance in `MainPage`, opened from this menu and from the button in the title line of the status card (`ScrobbleAnilistButton`, in a slot of `CurrentScrobble`). It keeps the path, because meanwhile the row can go away and the player can go on to the next file. Both openers ask `useScrobbleAnilist` whether an entry can be set and whether the file has one. After closing, `MainPage` returns the focus to the button, or to the selected tab when the button cannot be used or the menu was the opener. `lib/paths.ts` repeats the rules of `presence.rs`, so a change of them belongs in both: it disables items in advance, finds the entry that the dialog starts with and that "Remove" removes, and is behind the warning about a shared title and the number of files with their own entry in a folder. What may be saved and shown is still decided by Rust.

- **Editing and deleting** (`EditScrobblesDialog`, `DeleteScrobblesDialog`, shared state in `useScrobbleDialog`): a dialog opens only after `get_target_summary`, so it always knows the number; of several clicks only the last one opens its dialog. `scrobbleSelection.ts` turns the row and the checkbox into a target, and the fields (`useScrobbleDraft`) into changes: only what was changed is sent, so a new file name leaves different titles alone. `pathLink.ts` is the chain between the name and the path (`LinkButton`): closed, a change of one changes the other, and while the path has no name at its end, the name from before its edits comes back (`ownName`). With different paths there is no path to show, so a closed chain sends `renameInPath` instead. A path that was already typed when "Also change…" shows that the paths differ ticks "replace all of them" by itself; turning that off brings back the path and the name from before it was typed (the path still follows a linked rename). When the field of the path comes back and the path ends with another name, the chain opens. `canBeLocation` in `lib/paths.ts` repeats what `recognise` and `is_file_path` accept, for the error under the field; only a path that would be saved is checked. Different paths cannot be removed together, only replaced (a rule of the window, not of Rust). `entryEffects.ts` repeats the decisions of `move_entries` only for the label of the checkbox about AniList; a change of them belongs in both. `stores/stats` reloads at once after the change, and goes to the last page when the one shown is past the end (to the first when nothing is left).

## Known debt

Ordinary debt with a known direction. Don't cite it as precedent. UI wishes and bigger plans are in GitHub issues ([issues.md](issues.md)).

- Tracks of an audio CD are told apart, but all stored with the drive as `file_name` (`H:\`). Their `location` does not help: VLC gives every track the same address (`cdda:///H:\`), so only the title tells the rows apart. They can be corrected by hand in the window.
- A start-up failure shows no dialog, only `startup-error.txt` and the log.
