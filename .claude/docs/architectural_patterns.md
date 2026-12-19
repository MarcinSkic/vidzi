# Architectural Patterns

Companion to `CLAUDE.md`. `CLAUDE.md` states the rules and conventions; this file explains the mechanisms behind them.

Rust paths are relative to `src-tauri/src/`, frontend paths start with `src/`. There are no line numbers — grep for the named symbol. If something here disagrees with the tree, the tree wins; fix this file. Codes such as D6, B5 or Q6 refer to [the migration plan](<../.plans/Tauri — plan migracji.md>).

## Process shape and start-up — `lib.rs`

One process: a Tauri app with a tray icon, one window (hidden until asked for) and one background task that polls VLC. They share the SQLite connection (`Mutex<Connection>`) and the live status (`StatusState`), both managed as Tauri state.

`run()` registers the single-instance plugin **first**, so a second launch shows the window of the running app and exits before anything else starts (B1). `setup` then calls `init`, whose order matters:

1. `paths::check_dev_identifier` — a debug build without a `.dev` identifier stops before anything touches the disk.
2. `AppDirs::resolve` — the config, data and log directories, created if missing.
3. `settings::load`, then the log plugin (the settings decide its level).
4. `db::open` — refuses an old database, runs migrations.
5. `StatusState`, then `tray::create`.
6. `scrobbler::service::start` — nothing polls if an earlier step failed.
7. Removal of stale start-up error files, then the window (`"create": false` in `tauri.conf.json`, built by `create_main_window`). It comes last, so every command finds its state.

An error from `init` goes to `report_startup_failure` (log, stderr, `startup-error.txt`) and the app exits with code 1.

**Closing.** The window's X only hides it. "Quit" raises `ExitRequested`; `on_exit_requested` holds the exit, tells the scrobbler to stop and waits up to `EXIT_FLUSH_TIMEOUT` (3 s) for its last write (see the write queue below), then exits again. `ScrobblerHandle::stop` works only once, which lets that second request through. A Windows logoff gives only `RunEvent::Exit`, with no time to flush — the checkpoints below cover it, but writes still waiting in the queue are lost.

## Polling VLC — `vlc/`

`VlcClient::poll` GETs `http://localhost:{vlcPort}/requests/status.json` with Basic auth (empty user, `vlcPassword`). It never fails; every outcome is a `VlcPoll`:

| `VlcPoll` | When | Engine reaction |
|---|---|---|
| `Status` | a file is loaded (`information` present) | `analyze`, see below |
| `NothingPlaying` | VLC answers without `information` (empty, Stop, end of file) | reset |
| `Unreachable` | no connection: VLC closed or its web interface off | reset |
| `Malformed` | invalid JSON, a missing required field, HTTP status other than 2xx/401 | reset, reason logged as a warning |
| `Unauthorized` | 401 | only the status message changes |
| `TimedOut` | connected, but no answer within 5 s | only the status message changes, so a busy VLC costs no progress |

**Reset** stores the watched time of a saved scrobble and drops the current one; unsaved progress is lost (Q12). The 1 s connect timeout is deliberate: Windows takes about 2 s to refuse a closed port, and a connect timeout counts as `Unreachable`.

`PlaybackState` is `Playing`, `Paused` or `Stopped`; an unknown value becomes `Stopped` with a log warning.

**The address of the file** (#19) is not in `status.json`, only its name. The client takes it from `playlist.json`, a tree of folders (`children`) and items (`uri`), where it looks for the item whose `id` (a number written as text) equals `currentplid`, and puts the raw `uri` in `VlcStatus.location`. `LocationCache` (`vlc/location.rs`) decides when to ask:

- once per playlist item: again only when `currentplid` or the file name changes. The known address is given with every poll of that item;
- each request has 1 s, because counting waits for it. After 3 failed attempts (also when the item or its `uri` is missing) the client gives up on that item with one warning. A failure never changes the `VlcPoll`, so the scrobble still counts, just without a location. VLC may need more than 1 s to list a very large playlist: the item then has no location, and up to about 3 s of watching may go uncounted;
- `Unreachable` and `NothingPlaying` clear the cache, because VLC numbers its items from the start again after a restart.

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

**Identity** (B5) = file name + VLC's playlist item id (`currentplid`). The file name alone is not enough: every track of an audio CD reports the same one (`H:\`). The id survives looping and seeking. If either id is missing, the file name decides.

**Length of the file.** VLC's `length` when it is above 0. Otherwise (streams) an estimate: each poll gives `1 s / position change`, and the length is the **median** of the last 7 (`TOTAL_DURATION_QUEUE_CAPACITY`), which ignores a single jump. `length_is_reliable` allows saving at once with VLC's length, but only with a full queue for the estimate.

**Each poll with a file** (`analyze`), in order:

1. No current scrobble, or another identity → `set_new_scrobble` (first stores the watched time of the previous one). Done.
2. Update the length; while unsaved, also `video_duration`, the title (VLC may send it a poll or two late) and the location with its source. A missing title or location does not wipe a known one. The location is not part of the identity.
3. Not `Playing` → nothing is counted. The watched time of a saved scrobble is written once if it changed (Q10). `last_position` is kept on purpose, so a seek back during a pause is still seen after it (Q4).
4. Length unknown → status "Measuring the file length".
5. Position moved **back**:
   - saved, and the rest of the file can still reach the threshold (`1 − position ≥ percentageRequiredToScrobble`; at 0.7, back into the first 30 %, e.g. a loop) → a new scrobble (Q6);
   - saved, smaller seek → the same scrobble, counting goes on;
   - not saved → the skipped part is subtracted, down to 1 s at least.
6. Otherwise the watched time grows by 1 s. It counts polls, not wall-clock time (Q1).
7. Not saved, length reliable and `watched / length > percentageRequiredToScrobble` → `Effect::Insert`. **A row exists only from this moment** (or later, if the database fails — see the write queue). `in_repeat` is VLC's "repeat one" at this moment (Q7).

**Two kinds of writes per scrobble.** `Effect::Insert` has no `scrobble_duration`. `Effect::UpdateDuration` gives it later: every 20 s (`DURATION_CHECKPOINT_SECS`, B2b), when playback pauses, when the scrobble ends, and at shutdown (`Engine::shutdown`, B2a). The value is capped at the file length in case VLC freezes. A crash or logoff therefore loses about 20 s at most, as long as the database accepts writes.

`played_at` is the start of the play, or NULL when `saveDate` is off.

## Effects and the service loop — `scrobbler/service.rs`

`run` ticks once a second, polls VLC, feeds the engine and executes its effects: first the writes, then the status, so the status already shows how the save went. `tokio::select!` races the wait *and* the request against the stop signal, so quitting never waits for a slow VLC. After a stall, missed ticks are skipped (`MissedTickBehavior::Delay`), because the engine takes one poll as one second.

| Effect | Action |
|---|---|
| `Insert` | `WriteQueue::push_insert` |
| `UpdateDuration` | `WriteQueue::push_duration` |
| `Status` | `StatusState::apply`, with the queue |

## The write queue — `scrobbler/write_queue.rs`

The **only** way scrobbles of the engine reach the database: the engine decides *what* to save, `WriteQueue` makes sure it gets saved, the service decides *when* to try. The engine does not know about failures; its "saved" means "handed over". The queue lives in memory, knows neither Tauri nor the clock, and is flushed in the same loop round in which something was added, so normally it is empty.

- **Order:** `flush` carries writes out oldest first and removes each only after success. The first temporary error (locked, I/O, disk full, read-only…) stops it, so a watched time never overtakes its insert.
- **One write per scrobble:** a newer watched time is merged into the write already waiting for that id.
- **Repeating is safe:** `db::scrobbles::insert_or_set_duration` only sets the watched time when the row is already there. The service relies on it: the blocking thread flushes a copy of the queue, and if that copy never comes back, the original is tried again.
- **Hopeless writes are dropped** and logged as an error with their full data: a constraint violation, or a watched time of a scrobble without a row (`AppError::ScrobbleNotFound`). Otherwise they would block the queue for good. After a dropped insert, later watched times of that scrobble are dropped and logged too, and the ✓ is shown until the play ends (nothing is waiting any more).
- **Retry:** after a failure the next attempt waits `SAVE_RETRY_DELAY` (30 s); new writes only join the queue. Later rounds retry whatever VLC is doing. A locked database fails after `BUSY_TIMEOUT` (1 s, `db/mod.rs`), because polling waits for the writes.
- **Log levels:** waiting is a warning, a definitive loss is an error, and both carry what is needed to restore the scrobble by hand (`PendingWrite::describe`: JSON with the column names). Each failed attempt logs one line with the reason and the number of waiting scrobbles; the data ("Waiting to be saved: …") follows only for writes that are new or whose watched time changed since they were last logged (`not_yet_logged`), so a long failure does not rotate the useful logs away. Errors are the dropped writes and what is left at exit.
- **After a success:** "Scrobbled: …" in the log and one `scrobbles-changed`.
- **At exit:** `save_before_exit` makes one last attempt, ignoring the delay, with its own limit (`FINAL_SAVE_TIMEOUT`, 1.5 s) to stay within `EXIT_FLUSH_TIMEOUT`. What is still waiting goes to the log as errors with full data, also when it was already logged as a warning: "Not saved before exit" when the attempt failed, "May not have been saved before exit" when it ran out of time, because the blocking thread may still finish the write — look for the id in the database before restoring such a row. There is no copy on disk: a crash or logoff while the database is failing loses the queue.

The CSV import does not use the queue: it is one transaction, and the user sees its error at once.

## Status, events and tray — `status.rs`, `tray.rs`

`StatusState` (an `Arc<Mutex<LiveStatus>>`, the `Status` plus the start-up warnings) holds the message, the current scrobble, watched and total time, whether it is saved, and `warnings`. It is saved (✓) only when the engine says so **and** its insert is not waiting in the write queue; a waiting watched time keeps the ✓. `warnings` are the unknown keys in `settings.json`, fixed at start-up, plus one about scrobbles waiting for the database while there are any; `LiveStatus` keeps the two apart and rebuilds the list on every update. Every change goes through `StatusState::change`: edit, release the lock, emit the event, refresh the tooltip.

| Event | Payload | Sent |
|---|---|---|
| `status-changed` | the whole `Status` | after every poll |
| `scrobbles-changed` | none | after an insert, a watched-time update or a CSV import that added rows |

The tray has a "Show window" / "Quit" menu and a tooltip: product name and message, progress with ✓ once saved, title or file name. Windows allows 127 UTF-16 units, so `tooltip_text` cuts the end. The tray lives on the main thread: `refresh_tooltip` queues the work with `run_on_main_thread` instead of waiting, and reads the status there, so the newest one wins.

## Commands — `commands.rs`

| Command | Returns |
|---|---|
| `get_status` | `Status` |
| `get_scrobbles(filters, page?, sort?)` | `PageResult<ScrobbleModel>`, newest first by default |
| `get_scrobbles_by_file(filters, page?, sort?)` | `PageResult<GroupedByFile>`, most played first by default |
| `get_total_time(filters)` | `TotalTime` |
| `import_csv(path)` | number of scrobbles added |
| `open_data_dir`, `open_log_dir` | nothing; open Explorer on the folder of the database in use / the logs |

Commands are thin; logic belongs in `db/`. Database commands are `async` and go through `db::with_db`, because a plain `fn` command runs on the main thread. They all return `Result<T, AppError>`; `AppError` (`error.rs`) serializes to its message text.

## Persistence — `db/mod.rs`, `db/scrobbles.rs`, `time.rs`

One table, `scrobbles`, with indexes on `file_name` and `played_at`:

| Column | Meaning |
|---|---|
| `id` | lowercase UUID; v4 for new rows, converted rows keep their old GUID |
| `file_name`, `title` | from VLC's `meta` or the CSV; `title` may be NULL |
| `played_at` | when the play started; NULL for imports without a date and with `saveDate` off |
| `created_at` | live: the same start time; CSV: the time of the import; converted rows keep the value of the old database |
| `video_duration` | length of the file in seconds |
| `scrobble_duration` | seconds actually watched; NULL for imports and until the first update |
| `in_repeat` | 0 or 1 |
| `source` | `file`, `stream` or `disc`; NULL when unknown (see `media_source.rs` above) |
| `location` | full path or URL; NULL when the player or the CSV did not give one |
| `live` | 0 or 1; NULL when the player does not say, so always for VLC and the CSV |
| `player` | `vlc` or `mpv` (planned, #21); NULL for the CSV |

The last four came with v2 of the schema and are NULL in all rows from before it.

- **Times** are UTC RFC 3339 text with milliseconds and `Z`, written only by `time::format_utc`. The width is fixed, so text order is time order — range filters and sorting rely on it.
- **Migrations:** `MIGRATION_STEPS`, run by `rusqlite_migration`, which counts them in `PRAGMA user_version`. Only ever append an `M::up`.
- **Old databases are refused:** `ensure_not_legacy` recognises the EF schema of VLC Tracker and the early development (F1) schema and returns `AppError::LegacySchema`. It must run before the migrations, because the F1 schema also has `user_version = 1`. This detection is all the app knows about EF; nothing in the repo reads that format.
- **Locked by another program:** `open` sets `BUSY_TIMEOUT` (1 s), so the window and the CSV import also report a locked database after a second.
- `open_read_only` (used by `examples/dump_stats.rs`) neither writes nor migrates. It keeps the default wait of 5 s, because nothing waits for it.

## Filters, paging and statistics — `db/filters.rs`, `db/paging.rs`

- Every read starts from `build_where(&Filters)`, which gives a `WHERE` fragment and its parameters. **New statistics must do the same.** Filters: `fileNameRegex`, `fromDate`, `toDate` (inclusive instants), `excludeImported`.
- The regex is the SQL function `regexp` registered by `register_functions`, on the Rust `regex` crate: unanchored, case-sensitive, no lookaround or backreferences. `build_where` compiles it first, so a bad pattern is a clear `AppError::Regex`.
- **"Imported" means** no `played_at`, or no (or zero) `scrobble_duration` — how CSV rows look. It is inferred, not stored, so a live scrobble recorded with `saveDate` off also counts as imported, and so does every fresh one until its first watched-time update (at most about 20 s of playback). Rows without `played_at` never match a date filter.
- Watched time in aggregates is `COALESCE(scrobble_duration, video_duration, 0)`.
- `PageRequest` (100 rows by default, at most 1000) becomes `LIMIT`/`OFFSET`, and `PageResult` adds the `total` for the page count. Sort columns are enums (`HistoryColumn`, `FilesColumn`) mapped to fixed SQL. NULLs go last in both directions, and a unique tie-breaker keeps pages stable.

## CSV import — `db/csv_import.rs`

Header `FileName,Count,Title,VideoDuration,Date,Location`; only `FileName` is required, but without `Count` nothing is added. Each row becomes `Count` scrobbles without a watched time. `Date` is RFC 3339 with an offset, or local time / a bare date, converted to UTC in the computer's time zone. `Location` is a path or a URL; `source` comes from it (`media_source::recognise`), and an empty cell leaves both NULL. Everything is parsed first and inserted in one transaction: all or nothing.

## Settings, logging, autostart — `settings.rs`, `paths.rs`

- `settings::load` runs once. A missing file is written with defaults; an invalid one is `AppError::InvalidSettings` and the app does not start, because silent defaults could switch `dbPath` to an empty database. It is never rewritten. Unknown keys become `warnings`.
- Log file `vidzi.log`, rotated at about 1 MB with 5 old files kept; debug builds also log to the console. With invalid settings, logging starts at the default level so that the refusal is logged. The HTTP client is limited to `warn`. Frontend errors go to the same file through `logError`.
- `startup-error.txt` goes to the log directory, or to the temp directory as `vidzi-startup-error.txt` if the failure came before the directories were known. The next successful start removes both.
- Autostart is not the app's job: the installer asks about it and writes the `Run` entry ([build.md](build.md)).

## Frontend data flow — `src/`

`MainPage` starts two Pinia stores; components read them, and everything from Rust passes through `src/services/tauri.ts`, which parses it with the Zod schemas in `src/types/`.

- **`stores/status`** subscribes to `status-changed` first and only then calls `get_status`, so no change is lost in between.
- **`stores/stats`** holds one `query` (filters, pages, sorting) and the data loaded with it. `load` commits both together and only on success, so a bad regex leaves the old rows and the old query in place. Requests are numbered; only the latest may change the state.
- **`composables/useLiveRefresh`** refetches after `scrobbles-changed`, at most every 5 s and only while the window is visible; changes while it is hidden give one refetch when it is shown.
- Filter days are local: `lib/filters.ts` turns them into the UTC start and end of the day.
- `DataTable` (TanStack) does no paging or sorting itself: it emits the new state and the store asks the backend. Column ids equal the backend's sort column names.

## Known debt

Ordinary debt with a known direction. Don't cite it as precedent. UI wishes and bigger plans are in GitHub issues ([issues.md](issues.md)).

- Tracks of an audio CD are told apart, but all stored with the drive as `file_name` (`H:\`). Their `location` does not help: VLC gives every track the same address (`cdda:///H:\`), so only the title tells the rows apart. Planned: editing scrobbles.
- The progress message prints raw floats (`62.9999999999`), in the window and in the tooltip.
- The window opens at 800×600 with no minimum size, and a long title makes the table scroll sideways (the title column is not truncated).
- A start-up failure shows no dialog, only `startup-error.txt` and the log.
- There is no updater.
