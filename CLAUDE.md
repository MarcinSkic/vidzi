# CLAUDE.md — Vidzi

## Project Overview

Vidzi is a personal, Last.fm-style "scrobbler" for VLC and mpv on Windows: a native desktop app (Rust + Tauri 2 + Vue) with a tray icon and a statistics window. Once a second it learns what VLC and mpv play, decides when a file has been watched/listened to long enough to count, and stores each such play ("scrobble") in a local SQLite database. One window of each player works after ordinary set-up of the player (VLC's built-in HTTP interface, one line in `mpv.conf`); our Lua scripts add several windows at once. The tray tooltip and the window show the current scrobble and what else is open; the window also has the history, statistics per file and per folder, filters and CSV import.

GitHub repo: `MarcinSkic/vidzi`. The predecessor, VLC Tracker (C#/.NET), exists only in git history. [`.claude/.plans/Tauri — plan migracji.md`](<.claude/.plans/Tauri — plan migracji.md>) is the decision record of the rewrite — D1–D12, B1–B6 and Q1–Q12 in code comments and docs refer to it. Future work is in GitHub issues ([.claude/docs/issues.md](.claude/docs/issues.md)).

## Hard rules

- **Own schema, append-only migrations** (D6): the table `scrobbles` (snake_case, `id` = lowercase UUID, times as UTC RFC 3339 text with milliseconds and `Z`, e.g. `2026-12-01T12:15:01.192Z`, formatted only by `time::format_utc`), and `discord_folders`, `discord_files`, `discord_settings` and `anilist_entries` with what the user chose in the window about Discord and about the pictures of a folder. Schema changes = append a new `M::up` to `MIGRATION_STEPS` in `src-tauri/src/db/mod.rs` — never edit an existing one. The app refuses a database in the old EF format (VLC Tracker) and never reads or converts it.
- **Never write to the real database in development** (D7). All directories are the standard Tauri ones of the app's identifier; `pnpm tauri:dev` runs with `me.skic.vidzi.dev`, so development has its own. A debug build with the release identifier (plain `cargo run` / `target\debug\vidzi.exe`) refuses to start. Do not run the bare release exe during development either.
- **`settings.json` belongs to the user** (D8): a typed serde struct (not `tauri-plugin-store`), camelCase keys. An invalid file (syntax, type, unknown value, out of range) makes the app refuse to start, with the file and reason in `startup-error.txt` and the log; nothing falls back to defaults. An existing file is rewritten only after a change made in the window, one key at a time (`settings::save`): the rest of it stays, unknown keys too, and an invalid file is left as it is. Unknown keys are only warnings.
- **Rust ↔ Vue contract** (D4): Tauri commands (`invoke`) and events (`emit`/`listen`); serde with `rename_all = "camelCase"`; the frontend parses every response with a Zod schema. A change on one side includes the other.

## Working with the user

The user knows basic Rust from years ago — **treat them as a Rust novice**. Rules:

- **Simple, boring Rust over clever Rust.** Own error types via `thiserror`, `?` for propagation, `Arc<Mutex<…>>` instead of fancy concurrency structures, no custom macros, no explicit lifetimes where cloning a `String` works.
- `unwrap()` / `expect()` only in tests, or where failure is genuinely impossible — with a comment saying why.
- **Few dependencies**; every new crate or npm package is named in the report with a justification.
- Comments explain *why*; at typically "Rust-y" spots (ownership when handing data to a task, `move` closures, `Send + 'static`) a short comment on *what* is also welcome.
- **Every implementation report that touched Rust ends with a „Nowe w Rust” section** — 3–6 points: which concepts appeared (e.g. `Result` and `?`, serde derive, `Arc<Mutex<T>>`, `tokio::select!`) and in which file to see an example.

## Repository Structure

```
vidzi/
├── package.json, vite.config.ts, …  ← frontend tooling (pnpm), run pnpm from here
├── src/                             ← Vue 3 frontend (main.ts, App.vue)
│   ├── types/                       ← Zod schemas of the Rust contract
│   ├── services/tauri.ts            ← the only place calling invoke/listen
│   ├── stores/                      ← Pinia: status (events), stats (filters + data), update (events), discord (events), settings (events), thumbnails (when to load them again), theme (System / Light / Dark)
│   ├── composables/                 ← useLiveRefresh
│   ├── lib/                         ← pure helpers: cn, time, filters, sorting, errors, storage, paths, chart (periods, scale, measure)
│   ├── components/ui/               ← shadcn-vue (generated)
│   └── pages/main/                  ← the only window
├── vlc/, mpv/                       ← vidzi.lua, vidzi-ipc.lua (the user copies them to the player), README.md
├── scripts/                         ← release-build.mjs (pnpm tauri:release), latest-json.mjs
├── src-tauri/                       ← Rust crate (lib `vidzi_lib`), run cargo from here
│   ├── Cargo.toml, tauri.conf.json, tauri.dev.conf.json, capabilities/, icons/
│   ├── examples/                    ← dump_stats
│   └── src/
│       ├── main.rs → lib.rs         ← Builder, start-up order, exit, logging
│       ├── scrobbler/               ← sources.rs (polling tasks, which the settings start and end), tracker.rs (engine per source, what to show), engine.rs (pure state machine), watched.rs (pure: watched parts of a file), untracked.rs (warnings about skipped windows), write_queue.rs (saving, retries), service.rs (loop)
│       ├── player.rs                ← PlayerPoll, PlayerSnapshot: what every player's answer becomes
│       ├── processes.rs             ← how many players run (tasklist)
│       ├── vlc/                     ← client.rs (HTTP, one window), pipe.rs (named pipe, windows with our script), models.rs (status.json, playlist.json), location.rs (when to ask for the file's address)
│       ├── mpv/                     ← client.rs (named pipe), models.rs (properties, yt-dlp data), item.rs (memory of the current item)
│       ├── db/                      ← schema + migrations, queries, filters, paging, editing and deleting, CSV import, Discord folders and files, AniList entries
│       ├── discord/                 ← presence.rs (pure: what may be shown on Discord), name_parts.rs (pure: episode number and named groups from the file name), template.rs (pure: the lines from the user's templates), preview.rs (what a form would show for a folder, for the window), progress.rs (pure: times for the progress bar, when to send them), state.rs (the user's choices, what plays), client.rs (own task, connection to Discord, when to try again), pipe.rs (named pipe of the Discord app: one message and its answer, with a time limit)
│       ├── anilist.rs               ← AniList: entry number from a link, one question about its title and cover
│       ├── thumbnails.rs            ← pictures in the lists: where each comes from (the only place that knows AniList here), the answer of the protocol `thumb`
│       ├── image_cache.rs           ← address → picture: downloads each once, keeps it in `images`
│       ├── windows_thumbnails/      ← mod.rs (threads, failures, BMP), shell.rs (the only `unsafe` code)
│       ├── media_source.rs          ← address → location + source (file/stream/disc); Player
│       ├── commands.rs              ← everything the window can invoke
│       ├── status.rs, tray.rs       ← live status → event + tooltip
│       ├── updater.rs               ← updates from GitHub Releases
│       ├── settings.rs, paths.rs    ← settings.json (reading, saving one key, the settings in use), data directories
│       └── error.rs, time.rs, text.rs
└── .claude/                         ← Claude setup (docs, agents, skills, plans)
```

## Tech Stack

- Rust (stable, `x86_64-pc-windows-msvc`), Tauri 2 (with its tray icon) and the single-instance, log, dialog, window-state and updater plugins; `serde`, `rusqlite` (bundled SQLite) + `rusqlite_migration` (a version pair — bump together), `reqwest`, `tokio`, `chrono`, `thiserror`, `minijinja` (templates of the lines on Discord), `windows` (thumbnails of files; the version that Tauri uses)
- Vue 3 + TypeScript + Vite, Tailwind + shadcn-vue, TanStack Table, Pinia, Zod, ESLint `@antfu/eslint-config`, Vitest; package manager **pnpm**
- Tauri is pinned to one minor on both sides — `tauri = "~2.x"` in `Cargo.toml`, `@tauri-apps/api` / `@tauri-apps/cli` `~2.x.0` in `package.json` — and always bumped together (the Tauri CLI refuses a major.minor mismatch). The same goes for the log and dialog plugins and their npm packages
- Version source of truth: `src-tauri/Cargo.toml` (D10); identifier `me.skic.vidzi`, `productName` `Vidzi`, exe `vidzi.exe` (D11)
- Distribution: NSIS installer (per user, no administrator rights) from `pnpm tauri build` — [.claude/docs/build.md](.claude/docs/build.md)

## Commands

```bash
# App and frontend — from the repo root
pnpm install
pnpm tauri:dev                      # run the app (Vite + Rust debug build, dev identifier)
pnpm tauri build                    # release build + NSIS installer (takes minutes)
pnpm tauri:release                  # the same, signed for the updater; only the user runs it (password)
pnpm lint                           # eslint;  pnpm lint:fix to fix
pnpm type-check                     # vue-tsc
pnpm test:unit                      # Vitest, single run; pnpm vitest run <path> to scope it
pnpm build                          # frontend build only

# Rust — from src-tauri/
cargo fmt                           # format (never format by hand)
cargo clippy -- -D warnings         # must be warning-free
cargo test
cargo build
cargo run --example dump_stats -- <db copy> [--regex R] [--from …] [--to …] [--exclude-imported]  # stats as JSON; read-only, only on DB copies
```

The first Rust build takes minutes; later builds are incremental. Installer details, autostart and uninstall: see [.claude/docs/build.md](.claude/docs/build.md).

## Runtime

- **Files** (`<id>` = `me.skic.vidzi`, dev `me.skic.vidzi.dev`): settings `%APPDATA%\<id>\settings.json`, window size and position `%APPDATA%\<id>\.window-state.json` (written at exit), database `%LOCALAPPDATA%\<id>\tracker.db` (unless `dbPath` points elsewhere), downloaded pictures `%LOCALAPPDATA%\<id>\images\` (safe to delete), logs `%LOCALAPPDATA%\<id>\logs\vidzi.log`. A failed start also writes `startup-error.txt` to the logs directory (or `%TEMP%\vidzi-startup-error.txt` before the directories are known).
- **`settings.json`** is created with defaults when missing and can be changed in the tab "Settings", where everything works at once except `dbPath`, which needs a restart. Changes made by hand in the file are read at the next start or the next save in the window. Keys (camelCase): `dbPath` (optional, null; the data is not moved), `percentageRequiredToScrobble` (0.7, range (0, 1]; above 0.98 counts as 0.98), `liveMinutesRequiredToScrobble` (10, above 0; live broadcasts), `vlcPassword` ("password"), `saveDate` (true), `vlcPort` (number, 9080), `trackVlc` and `trackMpv` (true; whether the player is followed), `thumbnailSource` (`cover`/`file`, default `cover`), `logLevel` (`off`/`error`/`warn`/`info`/`debug`/`trace`, default `warn`).
- **Discord:** one or two lines about the playing file are shown there, with the cover of its AniList entry and a progress bar (Discord also gets the start and end time of the file), only for files inside the folders chosen in the window. Each folder has its own templates for the lines (Jinja syntax; file name, title, AniList title, episode number and other parts of the name found by a regex), and may have an AniList entry. A single file can have its own entry (right click on a scrobble in History), which goes before the one of its folder. During a pause they stay, with "Paused" in the second line and without the bar, for the time chosen in the window (2 minutes by default). The status card in the window shows the same title, second line and cover, also during a pause. The folders with their templates, the entries of files, the time after a pause and the switch ("Show on Discord", also in the tray) are in the database, not in `settings.json`. AniList (`graphql.anilist.co`) is asked only after a click on "Fetch" and gets only the number of the entry; the window loads the covers from its image server whenever it shows them in the status card, on the Discord tab and in the forms of the entries.
- **Thumbnails** in the lists (#24): the cover of the AniList entry, which the app downloads once and keeps in `images`, or the thumbnail that Windows makes of the file. Which one goes first is chosen in the settings, and can be chosen for a folder in its form on the Discord tab; the other one is shown when it is missing. Scrobbles without a file in a folder (streams, discs, no path) have none. A download that failed is repeated only after a restart.
- **Autostart** is chosen on the last page of the installer (`src-tauri/windows/installer-hooks.nsh`), which writes or deletes `Vidzi` in `HKCU\…\CurrentVersion\Run`. The app itself never touches it.
- **VLC** must run with its HTTP interface enabled (Preferences → All → Interface → Main interfaces → Web, with a Lua HTTP password) on `vlcPort` and with `vlcPassword`. That covers one window; several need the script `vlc/vidzi.lua` ([vlc/README.md](vlc/README.md)).
- **mpv** needs the line `input-ipc-server=vidzi-mpv-main` in `mpv.conf`, which covers the first window; several need the script `mpv/vidzi-ipc.lua` ([mpv/README.md](mpv/README.md)).
- Neither the app nor the installer copies the scripts. The app warns when mpv is not tracked at all and when some windows of a player are skipped, unless that player is switched off in the settings.
- One instance at a time: a second launch shows the window of the first. Closing the window hides it to the tray; a double click on the tray icon shows it, the menu is under the right button, "Quit" in it ends the app. The theme (System / Light / Dark) is chosen in the window and kept in its `localStorage`, not in `settings.json`.
- **Updates** (release builds only): the app asks GitHub at start-up and once a day; an update is installed only after a click in the tray menu or in the window. The signing key is the user's and stays out of the repo — [.claude/docs/build.md](.claude/docs/build.md#updates).

## Key Conventions

Frontend conventions: [.claude/docs/frontend_conventions.md](.claude/docs/frontend_conventions.md). Rust side:

- **The engine is pure:** `scrobbler/engine.rs` does no I/O and reads no clock; it gets a `PlayerPoll` and `now`, and returns `Vec<Effect>`. It knows no player: `vlc/` and `mpv/` turn their answers into `PlayerPoll`, and a bad answer is a variant of it, never a panic (which ends the release app). New scrobbling behaviour = engine change + engine test.
- **One task and one `Engine` per source** (VLC's HTTP interface, each VLC window with our script, each mpv window). The tasks only send events; `Tracker` (`scrobbler/tracker.rs`) owns the engines and chooses the source to show: the one that started playing last, then the one paused last.
- **Changed settings go through `settings::save_change`**, which saves them, applies them and emits `settings-changed`. The running scrobbler gets them with `ScrobblerHandle::apply`; `Sources` starts and ends only the tasks they concern, so a play of another player goes on.
- **VLC is never counted twice:** while any VLC window is connected through the pipe, `Tracker` ignores the HTTP interface. This rule lives only there; `vlc/client.rs` and `vlc/pipe.rs` just receive data.
- **Every statistics query goes through `build_where(&Filters)`** (`db/filters.rs`), so all of them honour the same filters. Lists shown in the window are paged and sorted by the database; sort columns are enums mapped to fixed SQL, never text from the frontend.
- **Database work from async code goes through `db::with_db`** (a blocking thread with the one shared `Mutex<Connection>`). After writing scrobbles call `db::notify_scrobbles_changed`.
- **The engine's scrobbles are saved only through `WriteQueue`** (`scrobbler/write_queue.rs`), which keeps failed writes and repeats them; never write them to the database directly.
- **`Scrobble` is the table row, `ScrobbleModel` is what the UI gets** — convert with `From`, do not serialize the row.
- **Errors:** one `AppError` (`thiserror`); commands return `Result<T, AppError>`, which reaches the frontend as its message text.
- **Times** are `DateTime<Utc>` in Rust and `format_utc` text in the database and JSON. Local time exists only at the edges (CSV import, the window's date filters and display).
- **Status changes go through `StatusState`**, which emits the event and refreshes the tray tooltip, only when something has changed.
- Window permissions (`capabilities/default.json`) stay minimal; prefer a narrow Rust command over a broad plugin permission.

## Additional Documentation

| File | When to check |
|---|---|
| [.claude/docs/architectural_patterns.md](.claude/docs/architectural_patterns.md) | Touching the scrobbling logic, start-up, persistence, statistics, status or events |
| [.claude/docs/frontend_conventions.md](.claude/docs/frontend_conventions.md) | Writing or reviewing Vue/TypeScript in `src/` |
| [.claude/docs/build.md](.claude/docs/build.md) | Building the installer, versioning, autostart and uninstall behaviour, releasing |
| [.claude/docs/issues.md](.claude/docs/issues.md) | Anything to be done later: proposing, creating, editing or closing a GitHub issue (only with the user's explicit permission) |
| [.claude/.plans/Tauri — plan migracji.md](<.claude/.plans/Tauri — plan migracji.md>) | Why something was decided |

## Agents

- `implementer` — writes code in any scope.
- Reviewers (read-only) by scope: `rust-code-reviewer` (`src-tauri/`), `vue-code-reviewer` (`src/` and frontend config).

## Skills

- When asked to execute/implement a plan (e.g. "zrealizuj plan", "execute plan"), **always invoke the `plan-execution` skill first** before doing anything else.
- When asked to create a GitHub release (e.g. "zrób release", "utwórz release", "wydaj wersję"), **always invoke the `github-release` skill first** before doing anything else.
