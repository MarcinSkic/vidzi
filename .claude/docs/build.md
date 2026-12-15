# Build Documentation — vlc-scrobbler

> **Tauri refactor:** this file describes the build and release of the **C# version** (still the released one). It is rewritten for `pnpm tauri build` + NSIS in F4 of [the migration plan](<../.plans/Tauri — plan migracji.md>).

## Prerequisites

- .NET 9 SDK (10.0 SDK is also installed on the dev machine)
- Inno Setup 6 (`ISCC.exe`, under `C:\Program Files (x86)\Inno Setup 6\` or `%LOCALAPPDATA%\Programs\Inno Setup 6\`)
- `dotnet tool restore` for CSharpier; `dotnet-ef` global tool for migrations

## Version Marker

**The `<Version>` element in `VlcTracker.Service/VlcTracker.Service.csproj` is the single source of truth** (alongside `<ProductName>`). The `GenerateInstallerVars` MSBuild target rewrites `installer-vars.iss` (`AppName`, `AppVersion`) after **every** build, so:

- bump the version in the `.csproj` only, then build once so `installer-vars.iss` follows — both files go into the release commit (convention: `build: release vX.Y.Z`, see commit `e712294`);
- never edit `installer-vars.iss` by hand.

There are **no git tags and no GitHub releases yet** — history marks releases only through `build: release` commits. Tags `vX.Y.Z` start with the first release made by the `github-release` skill.

## Publish

From `VlcTracker.Service/`:

```bash
dotnet publish -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true
```

> This command is **reconstructed**, not recorded: the `.csproj` has no publish properties and there is no publish profile in the repo. It matches the existing output (a single ~105 MB `VlcTracker.Service.exe` in `bin/Release/net9.0/win-x64/publish/`, i.e. self-contained single-file). Confirm with the user before relying on it in a release, and consider moving these flags into the `.csproj`.

**Artifact:** `VlcTracker.Service/bin/Release/net9.0/win-x64/publish/VlcTracker.Service.exe`

## Installer

From `VlcTracker.Service/`, after publishing:

```bash
"C:/Program Files (x86)/Inno Setup 6/ISCC.exe" vlc-tracker.iss
```

`vlc-tracker.iss`:

- picks up the published exe from the path above (hardcoded — a TFM change, project rename or multi-file publish requires editing `[Files]`) and installs it as `{app}\VlcTracker.exe`;
- creates Start Menu (default) and desktop (optional) shortcuts;
- registers autostart: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value **`VlcTracker`** (removed on uninstall);
- offers to launch the app after install.

**Artifact:** `VlcTracker.Service/bin/Installer/VlcTrackerInstaller-{VERSION}.exe` (version without the `v`).

## Project Info

| Key | Value |
|---|---|
| GitHub repo | `MarcinSkic/vlc-scrobbler` |
| CHANGELOG | `CHANGELOG.md` in repo root — **does not exist yet**, the first release creates it |
| Sub-repos | none |

## Release Artifacts

Attach to every GitHub release:

| File | Platform |
|---|---|
| `VlcTracker.Service/bin/Installer/VlcTrackerInstaller-{VERSION}.exe` | Windows x64 |
