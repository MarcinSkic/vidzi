# CLAUDE.md — Vidzi

## Project Overview

Vidzi (until F4: VLC Tracker) is a personal, Last.fm-style "scrobbler" for VLC on Windows. The GitHub repo is `MarcinSkic/vidzi`; the local folder is still `vlc-scrobbler`. The name "VLC Tracker" / `VlcTracker` now means only the old C# version. It polls VLC's built-in HTTP interface once a second, decides when a file has been watched/listened to long enough to count, and stores each such play ("scrobble") in a local SQLite database.

The released version (VLC Tracker, C#/.NET) exposes statistics through a small localhost HTTP API (Scalar UI at `/api`). That API exists only because it was the quickest way to expose data — it is **not** a product requirement. The app is being rewritten as a native desktop app (Rust + Tauri 2 + Vue): tray icon with a tooltip showing the current scrobble, plus a statistics window. New features (full tray menu, Last.fm-like stats UI) come only after the rewrite reaches parity.

## Refactor in progress

Branch `refactor/tauri` is the integration branch for the rewrite; it merges into `main` only after parity is verified. The plan — phases F0–F5, decisions D1–D12, bug fixes B1–B6 — is [`.claude/.plans/Tauri — plan migracji.md`](<.claude/.plans/Tauri — plan migracji.md>). Read it before working on this branch.

Two stacks live side by side until F5:

| Stack | Where | Status |
|---|---|---|
| **Tauri app** — Rust backend + Vue frontend | repo root: `package.json`, `src/` (Vue), `src-tauri/` (Rust) | the app being built; all new work goes here |
| **C# reference** | `VlcTracker.Service/`, `.config/dotnet-tools.json` | **read-only reference** for porting behaviour 1:1; deleted in F5. Only urgent fixes of the released version touch it, and those go to `main` |

Hard rules from the plan that apply to every phase:

- **Own schema, converted history** (D6): the Tauri app uses its own `scrobbles` table (snake_case, `id` = lowercase UUID v4, times as UTC RFC 3339 text with milliseconds and `Z`, e.g. `2026-12-01T12:15:01.192Z`, formatted only by `time::format_utc`). It refuses a C#/EF database; history is moved once with `convert_ef_db`, which never modifies its source. Schema changes = append a new `M::up` to `MIGRATIONS` in `src-tauri/src/db/mod.rs` — never edit an existing one.
- **Never write to the real database in development** (D7). The Tauri app uses the standard Tauri directories of its identifier; `pnpm tauri:dev` runs with `me.skic.vidzi.dev`, so development has its own directories. A debug build with the release identifier (plain `cargo run` / `target\debug\vidzi.exe`) refuses to start. The Tauri app shares no files with the C# version.
- **Own `settings.json`** (D8): a typed serde struct (not `tauri-plugin-store`), camelCase keys, no compatibility with the C# file. An invalid file (syntax, type, unknown value, out of range) makes the app refuse to start, with the file and reason in `startup-error.txt` and the log; the file is never rewritten. Unknown keys are only warnings.
- Rust ↔ Vue contract: Tauri commands (`invoke`) and events (`emit`/`listen`); serde with `rename_all = "camelCase"`; the frontend parses every response with a Zod schema (D4).

## Working with the user

The user knows basic Rust from years ago — **treat them as a Rust novice**. These rules outlive the refactor:

- **Simple, boring Rust over clever Rust.** Own error types via `thiserror`, `?` for propagation, `Arc<Mutex<…>>` instead of fancy concurrency structures, no custom macros, no explicit lifetimes where cloning a `String` works.
- `unwrap()` / `expect()` only in tests, or where failure is genuinely impossible — with a comment saying why.
- **Few dependencies**; every new crate or npm package is named in the report with a justification.
- Comments explain *why*; at typically "Rust-y" spots (ownership when handing data to a task, `move` closures, `Send + 'static`) a short comment on *what* is also welcome.
- **Every phase report that touched Rust ends with a „Nowe w Rust” section** — 3–6 points: which concepts appeared (e.g. `Result` and `?`, serde derive, `Arc<Mutex<T>>`, `tokio::select!`) and in which file to see an example.

## Repository Structure

Target layout of the Tauri app is in §2 of the plan; parts of it land phase by phase — check the tree.

```
vlc-scrobbler/
├── package.json, vite.config.ts, …  ← frontend tooling (pnpm), run pnpm from here
├── src/                             ← Vue 3 frontend (main.ts, App.vue)
│   ├── lib/                         ← utils (cn), time formatting
│   ├── types/                       ← Zod schemas of the Rust contract (planned, F3)
│   ├── services/tauri.ts            ← the only place calling invoke/listen (planned, F3)
│   ├── stores/                      ← Pinia (planned, F3)
│   ├── components/ui/               ← shadcn-vue (generated, as components are added)
│   └── pages/main/                  ← the main window (planned, F3)
├── src-tauri/                       ← Rust crate (lib `vidzi_lib`), run cargo from here
│   ├── Cargo.toml, tauri.conf.json, capabilities/, icons/
│   └── src/                         ← main.rs → lib.rs; db/, vlc/, scrobbler/, tray.rs, …
├── VlcTracker.Service/              ← C# REFERENCE (read-only, removed in F5)
│   ├── Program.cs                   ← composition root: settings, DbContext, services, migrate, endpoints
│   ├── Models/                      ← Settings, Api DTOs + Core/Filters, Vlc status.json wire model
│   ├── Persistence/                 ← TrackingContext, entities, IEntityTypeConfiguration
│   ├── Migrations/                  ← EF Core migrations (generated — don't hand-edit)
│   ├── Services/                    ← ScrobblerBackgroundService, ScrobblesService, StatusService
│   ├── Web/Router.cs                ← minimal-API endpoint mapping
│   ├── Assets/logo.ico              ← app + installer icon
│   ├── vlc-tracker.iss              ← Inno Setup installer script
│   └── installer-vars.iss           ← GENERATED on every build from the .csproj (name, version)
├── .config/dotnet-tools.json        ← local tools for the reference: csharpier
└── .claude/                         ← Claude setup (docs, agents, skills, plans)
```

## Tech Stack

**Tauri app (being built):**

- Rust (stable, `x86_64-pc-windows-msvc`), Tauri 2, `serde`, `rusqlite` (SQLite) + `rusqlite_migration` (a version pair — bump together), `thiserror`; tray, single-instance, log, dialog and autostart plugins
- Vue 3 + TypeScript + Vite, Tailwind + shadcn-vue, Pinia, Zod, ESLint `@antfu/eslint-config`, Vitest; package manager **pnpm**
- Tauri versions are pinned to one minor on both sides — `tauri = "~2.x"` in `Cargo.toml`, `@tauri-apps/api` / `@tauri-apps/cli` `~2.x.0` in `package.json` — and always bumped together (the Tauri CLI refuses a major.minor mismatch)
- Version source of truth: `src-tauri/Cargo.toml` (D10); identifier `me.skic.vidzi`, `productName` `Vidzi`, exe `vidzi.exe` (D11)
- Distribution: NSIS installer (per user, no administrator rights) from `pnpm tauri build` — [.claude/docs/build.md](.claude/docs/build.md)

**C# reference:** .NET 9 (`Microsoft.NET.Sdk.Web`, Kestrel + minimal APIs), EF Core 9 + SQLite, CsvHelper, OpenAPI + Scalar, CSharpier; self-contained single-file exe in an Inno Setup installer. No tests.

## Commands

```bash
# Tauri app — from the repo root
pnpm install
pnpm tauri:dev                      # run the app (Vite + Rust debug build, dev identifier)
pnpm tauri build                    # release build + NSIS installer (takes minutes)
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
cargo run --example convert_ef_db -- <EF db copy> <new file>   # one-time EF → new schema; source read-only, target must not exist

# C# reference — csharpier from the repo root, the rest from VlcTracker.Service/
dotnet tool restore && dotnet csharpier format .
dotnet build
dotnet run                          # needs VLC with the web interface on (see Runtime below)
```

The first Rust build takes minutes; later builds are incremental. Installer details, autostart, uninstall and the C# build: see [.claude/docs/build.md](.claude/docs/build.md).

## Runtime

- **Tauri app** (`<id>` = `me.skic.vidzi`, dev `me.skic.vidzi.dev`): settings `%APPDATA%\<id>\settings.json`, database `%LOCALAPPDATA%\<id>\tracker.db` (unless `dbPath` points elsewhere), logs `%LOCALAPPDATA%\<id>\logs\vidzi.log`. A failed start also writes `startup-error.txt` to the logs directory (or `%TEMP%\vidzi-startup-error.txt` before the directories are known).
- **Autostart:** the first run of a *release* build adds `Vidzi` to `HKCU\…\CurrentVersion\Run`, once; a debug build never does. `%LOCALAPPDATA%\<id>\state.json` (`autostartInitialized`, written by the app, not a settings file) remembers it, so a later choice of the user is never overwritten. A failure or an invalid `state.json` is only a warning in the log.
- Tauri `settings.json` is created with defaults on first run (only when missing) and **read once at startup** — changes need a restart; an invalid file stops the start-up (see `startup-error.txt`). Keys (camelCase): `dbPath` (optional, null), `percentageRequiredToScrobble` (0.7, range (0, 1]), `vlcPassword` ("password"), `saveDate` (true), `vlcPort` (number, 9080), `logLevel` (`off`/`error`/`warn`/`info`/`debug`/`trace`, default `warn`).
- **C# reference:** data in `%LOCALAPPDATA%\VlcTracker\` (`tracker.db` unless its `dbPath` overrides it, `settings.json` with its own keys incl. `serverPort`).
- VLC must run with its HTTP interface enabled (Preferences → All → Interface → Main interfaces → Web, with a Lua HTTP password) on `vlcPort`. `VlcTracker.Service/example.http` is a ready request against VLC's `status.json`.
- C# reference: EF migrations are applied automatically on startup (`Database.MigrateAsync()`).

## Key Conventions (C# reference)

These describe the reference implementation — what to port, not how to write Rust. Tauri-side conventions are in the plan (§1, §2) and in [.claude/docs/frontend_conventions.md](.claude/docs/frontend_conventions.md); they move here in F5.

- **Interface + implementation** for every service (`IScrobblesService`/`ScrobblesService`), registered in `Program.cs`. Primary constructors for DI.
- **Lifetimes matter:** `StatusService` is a singleton (shared live state), `ScrobblesService` is scoped (owns a `DbContext`). The hosted `ScrobblerBackgroundService` reaches scoped services through `IServiceScopeFactory`, never by direct injection.
- **Entities never leave the persistence/service layer as-is** — map them to `Models/Api` records (`ScrobbleModel.FromScrobble`). Entity config lives in `IEntityTypeConfiguration` classes, not in attributes.
- **Every stats query goes through `GetFilteredQuery(Filters)`** in `ScrobblesService`, so all statistics honour the same filter set.
- Schema changes = new EF migration. Never edit an applied migration.
- JSON uses `Constants.JsonDefaultOptions` (camelCase, string enums).
- Run CSharpier after changes; don't hand-format.

## Additional Documentation

| File | When to check |
|---|---|
| [.claude/.plans/Tauri — plan migracji.md](<.claude/.plans/Tauri — plan migracji.md>) | Any work on `refactor/tauri` |
| [.claude/docs/architectural_patterns.md](.claude/docs/architectural_patterns.md) | Porting or touching the scrobbling logic, persistence, statistics (describes the C# reference until F5) |
| [.claude/docs/frontend_conventions.md](.claude/docs/frontend_conventions.md) | Writing or reviewing Vue/TypeScript in `src/` |
| [.claude/docs/build.md](.claude/docs/build.md) | Building the installer, versioning, autostart and uninstall behaviour, releasing |

## Agents

- `implementer` — writes code in any scope.
- Reviewers (read-only) by scope: `rust-code-reviewer` (`src-tauri/`), `vue-code-reviewer` (`src/` and frontend config), `csharp-code-reviewer` (`VlcTracker.Service/`, kept until F5).

## Skills

- When asked to execute/implement a plan (e.g. "zrealizuj plan", "execute plan"), **always invoke the `plan-execution` skill first** before doing anything else.
- When asked to create a GitHub release (e.g. "zrób release", "utwórz release", "wydaj wersję"), **always invoke the `github-release` skill first** before doing anything else.
