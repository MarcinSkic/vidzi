# CLAUDE.md — vlc-scrobbler

## Project Overview

VLC Tracker is a personal, Last.fm-style "scrobbler" for VLC on Windows. It polls VLC's built-in HTTP interface once a second, decides when a file has been watched/listened to long enough to count, and stores each such play ("scrobble") in a local SQLite database. Statistics are read back through a small localhost HTTP API (with a Scalar UI at `/api`).

The HTTP API exists only because it was the quickest way to expose data — it is **not** a product requirement. The direction of travel is a proper desktop app: tray icon with a context menu and a hover tooltip showing the current scrobble, plus a Last.fm-like statistics window. Plans for that live in `.claude/.plans/`.

## Repository Structure

There is no `.sln` — the repo is a single C# project. **Run every `dotnet` command from `VlcTracker.Service/`** (except `dotnet tool restore` / csharpier, whose manifest is at the root).

```
vlc-scrobbler/
├── .config/dotnet-tools.json        ← local tools: csharpier
├── .claude/                         ← Claude setup (docs, agents, skills, plans)
└── VlcTracker.Service/              ← the app (namespace VlcTracker.Service)
    ├── Program.cs                   ← composition root: settings, DbContext, services, migrate, endpoints
    ├── Constants.cs                 ← app-data path, shared JsonSerializerOptions
    ├── Extensions/                  ← startup extensions (LoadSettings, ConfigureLogging)
    ├── Models/
    │   ├── Settings.cs / ISettings.cs
    │   ├── Api/                     ← DTOs returned by the HTTP API + Core/Filters
    │   └── Vlc/                     ← VLC status.json wire model
    ├── Persistence/                 ← TrackingContext, entities, IEntityTypeConfiguration
    ├── Migrations/                  ← EF Core migrations (generated — don't hand-edit)
    ├── Services/                    ← ScrobblerBackgroundService, ScrobblesService, StatusService
    ├── Web/Router.cs                ← minimal-API endpoint mapping
    ├── Assets/logo.ico              ← app + installer icon
    ├── vlc-tracker.iss              ← Inno Setup installer script
    └── installer-vars.iss           ← GENERATED on every build from the .csproj (name, version)
```

## Tech Stack

- .NET 9, C# (`Nullable` + `ImplicitUsings` enabled), `Microsoft.NET.Sdk.Web` (Kestrel + minimal APIs)
- EF Core 9 + SQLite (`Microsoft.EntityFrameworkCore.Sqlite`), code-first migrations
- CsvHelper (CSV import of historical scrobbles)
- `Microsoft.AspNetCore.OpenApi` + Scalar (API explorer at `http://localhost:9518/api`)
- Formatting: CSharpier (local dotnet tool)
- Distribution: self-contained single-file `win-x64` exe wrapped by an Inno Setup installer, autostarted via `HKCU\...\Run`
- **No tests yet.**

## Commands

```bash
# from the repo root
dotnet tool restore                 # once — installs csharpier
dotnet csharpier format .           # format all C# (run after every change)

# from VlcTracker.Service/
dotnet build
dotnet run                          # needs VLC with the web interface on (see Runtime below)
dotnet ef migrations add <Name>     # requires the dotnet-ef global tool
```

Publish and installer build: see [.claude/docs/build.md](.claude/docs/build.md).

## Runtime

- App data lives in `%LOCALAPPDATA%\VlcTracker\`: `tracker.db` (unless `dbPath` overrides it) and `settings.json`.
- `settings.json` is created with defaults on first run and **read once at startup** — changes need a restart. Keys (camelCase): `dbPath`, `percentageRequiredToScrobble` (0.7), `vlcPassword`, `saveDate`, `vlcPort` (9080), `serverPort` (9518), `logLevel`.
- VLC must run with its HTTP interface enabled (Preferences → All → Interface → Main interfaces → Web, with a Lua HTTP password) on `vlcPort`. `VlcTracker.Service/example.http` is a ready request against VLC's `status.json`.
- Migrations are applied automatically on startup (`Database.MigrateAsync()`).

## Key Conventions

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
| [.claude/docs/architectural_patterns.md](.claude/docs/architectural_patterns.md) | Touching the scrobbling logic, services, persistence, statistics, or adding a feature |
| [.claude/docs/build.md](.claude/docs/build.md) | Publishing, building the installer, versioning, releasing |

## Skills

- When asked to execute/implement a plan (e.g. "zrealizuj plan", "execute plan"), **always invoke the `plan-execution` skill first** before doing anything else.
- When asked to create a GitHub release (e.g. "zrób release", "utwórz release", "wydaj wersję"), **always invoke the `github-release` skill first** before doing anything else.
