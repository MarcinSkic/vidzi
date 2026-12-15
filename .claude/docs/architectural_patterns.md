# Architectural Patterns

> **Tauri refactor:** this file describes the **C# reference** (`VlcTracker.Service/`) — the behaviour the Tauri app ports 1:1. It is rewritten for the Tauri app in F5 of [the migration plan](<../.plans/Tauri — plan migracji.md>).

Companion to `CLAUDE.md`. `CLAUDE.md` states the conventions; this file explains the mechanisms behind them.

Paths are relative to `VlcTracker.Service/` and given without line numbers — grep for the named symbol. If a path here disagrees with the actual tree, the tree wins; fix this file.

## Process shape

One process, built on the ASP.NET Core `WebApplication` host (`Program.cs`):

1. Ensure `Constants.ApplicationDataPath` exists.
2. `LoadSettings` (`Extensions/StartupExtensions.cs`) — read or create `settings.json`, register `ISettings` as a singleton.
3. Register `TrackingContext` (SQLite), `IScrobblesService` (scoped), `IStatusService` (singleton), `ScrobblerBackgroundService` (hosted).
4. Apply EF migrations, map OpenAPI + Scalar + `Web/Router.cs` endpoints, run Kestrel on `localhost:{serverPort}`.

The scrobbler and the HTTP API share nothing but the database and `IStatusService`.

## The scrobbling state machine — `Services/ScrobblerBackgroundService.cs`

This is the heart of the app and the most delicate code. Change it deliberately.

**Polling.** Every `ServiceFrequency` (1 s) it GETs `http://localhost:{vlcPort}/requests/status.json` with Basic auth (empty user, `vlcPassword`) and deserializes `Models/Vlc/VlcStatus`. Outcomes:

| Result | Handling |
|---|---|
| 401 | status "incorrect password", nothing else changes |
| `HttpRequestException` (VLC closed) | `ResetCurrentScrobble` — flush and drop the current scrobble |
| `JsonException` (VLC open, nothing playing / no `information` block) | same reset, logged as a warning |
| OK | `AnalyzeVlcStatus` |

**Duration is estimated, not read.** VLC's `position` is a 0–1 fraction. Each tick, `TryCalculateTotalDuration` turns the position delta into a duration guess (`1s / Δposition`) and pushes it into a queue of the last `TotalDurationQueueCapacity` (7) guesses; `TotalDuration` is their **median**, which rejects ticks skewed by seeks and jitter. Until the queue is full a scrobble cannot be saved.

**Per-tick flow in `AnalyzeVlcStatus`:**

- no current scrobble, or a different `filename` → `SetNewScrobble` (flushes the previous one first);
- `TotalDuration == 0` or `state == "paused"` → no progress counted;
- position moved **backwards**: if the current scrobble was already saved, this is a rewatch → start a new scrobble; otherwise subtract the rewound span from `_currentDuration`;
- otherwise `_currentDuration += 1s`;
- once `_currentDuration / TotalDuration > PercentageRequiredToScrobble` (and the median is stable) → `AddScrobbleAsync`, `_currentScrobbleSaved = true`. **A scrobble row exists only from this moment.**

**Two writes per scrobble.** The row is inserted when the threshold is crossed; `ScrobbleDuration` (actual time spent, capped at `TotalDuration` to guard against VLC freezing) is written later by `TrySaveCurrentScrobbleTime`, which runs only when the scrobble ends — file change, seek-back rewatch, or VLC going away. Known gap: on app shutdown the loop is cancelled inside `Task.Delay` and the final `ScrobbleDuration` is never flushed.

**Status.** Every branch calls `SetStatus(msg)`, which replaces the immutable `Models/Api/Status` record held by `StatusService`. `StatusService` is a plain field swap with no change notification — consumers poll it (`GET /`).

`Date` is `DateTime.Now` (local time, and `null` when `saveDate` is false); `CreatedAt` is `DateTime.UtcNow`. Anything aggregating by day/hour must pick one deliberately.

## Persistence — `Persistence/`

- `TrackingContext` has a single `DbSet<Scrobble>`, table `tracker.Scrobbles`. Configuration is in `Entities/Configurations/ScrobbleEntityConfiguration.cs` (max lengths, nullability, indexes on `Title` and `FileName`) and applied explicitly in `OnModelCreating`.
- `Scrobble` stores only what VLC's `meta` gave plus timing: `FileName`, `Title`, `InRepeat`, `VideoDuration` (s), `ScrobbleDuration` (s), `Date`, `CreatedAt`. There are no artist/album columns — VLC exposes more `meta` keys than are read today (`Models/Vlc/VlcMeta.cs`).
- Migrations in `Migrations/` are generated; schema changes always go through a new one.

## Services and the filter pipeline — `Services/ScrobblesService.cs`

- Read methods (`GetScrobbles`, `GetScrobblesByFilename`, `GetTotalScrobblingTime`) all start from the private `GetFilteredQuery(Filters)` and only then project/aggregate. **New statistics must do the same** so every filter applies everywhere.
- `Models/Api/Core/Filters` (bound with `[AsParameters]`): `FileNameRegex` (translated to SQLite `REGEXP` by EF), `FromDate`, `ToDate`, `ExcludeImported`.
- **"Imported" means** a scrobble with `Date == null` or no `ScrobbleDuration` — i.e. one that came from CSV import (or was recorded with `saveDate: false`) rather than measured live. Aggregations fall back `ScrobbleDuration ?? VideoDuration ?? 0`.
- CSV import (`ImportScrobblesFromCsv`) expands each row's `Count` into that many `Scrobble` rows; header/missing-field validation is switched off in `Web/Router.cs`.

## HTTP API — `Web/Router.cs`

| Route | Returns |
|---|---|
| `GET /` | current `Status` |
| `GET /scrobbles` | `ScrobbleModel[]`, newest first |
| `GET /scrobbles/filenames` | `ScrobblesGroupedResponse[]` (per-file count, repeats, durations), most played first |
| `GET /scrobbles/total-time` | `TotalScrobblingTimeResponse` |
| `POST /scrobbles/import/csv` | `{ count }` — multipart file upload |

Handlers are thin: bind, call the service, wrap in `Results.Ok`. Logic belongs in services.

## Settings and logging — `Extensions/StartupExtensions.cs`

- `Settings` is an `init`-only class behind `ISettings`, deserialized once with `Constants.JsonDefaultOptions`. A malformed file silently falls back to defaults (with a console message). Nothing watches the file.
- Logging is console only, level from `settings.logLevel`. In the installed build there is no visible console, so logs effectively go nowhere.

## Distribution

Self-contained single-file exe → Inno Setup (`vlc-tracker.iss`), installed to Program Files as `VlcTracker.exe`, autostarted through `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `VlcTracker`. Details in [build.md](build.md).

## Known debt

Not load-bearing — ordinary debt with a known direction. Don't cite it as precedent.

- `ScrobblerBackgroundService` mixes HTTP polling, duration estimation, state transitions and persistence in one class; the decision logic is not unit-testable (and there are no tests).
- `VlcStatus.State` is a raw string (`// TODO [MS]: Enum`).
- `Scrobble.Id` is a `Guid` but configured with `StringValueGenerator`; ids are actually assigned in code (`Guid.NewGuid()`).
- Shutdown does not flush the in-progress `ScrobbleDuration` (see above).
- No single-instance guard: autostart + Start Menu + post-install launch can start two pollers that write duplicate scrobbles.
- Console-only logging in a windowless install.
- `VlcTracker.Service/identifier.sqlite` is an empty, tracked IDE artifact.
- `dotnet csharpier check .` fails on `Program.cs`, `ScrobblesService.cs`, `Router.cs`, `Filters.cs` and the `.csproj`; `dotnet build` has 4 × CS0168 (unused `catch (… e)`). A one-off `style:` commit fixes both — until then, a reformat of those files in an unrelated diff is expected noise.
