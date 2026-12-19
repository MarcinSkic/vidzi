# Build Documentation — Vidzi

How to build and release the app. Decision codes (D10, …) refer to [the migration plan](<../.plans/Tauri — plan migracji.md>).

## Prerequisites

- Rust stable, target `x86_64-pc-windows-msvc` (needs the Visual Studio C++ build tools)
- Node and pnpm (version in `packageManager` of `package.json`); `pnpm install`
- NSIS does **not** have to be installed: the Tauri CLI downloads it on the first bundle into `%LOCALAPPDATA%\tauri\` (a build cache, safe to delete)

## Version Marker

**`version` in `src-tauri/Cargo.toml` is the single source of truth** (D10). `tauri.conf.json` has no `version` on purpose, so Tauri takes it from Cargo; `package.json` has none.

`src-tauri/Cargo.lock` repeats the version of the app's own package. After a bump run `cargo check` in `src-tauri/` so it follows; both files go into the release commit (`build: release vX.Y.Z`).

## Build

From the repo root:

```bash
pnpm tauri build
```

It runs `pnpm build` (type-check + Vite), compiles Rust in release mode and packs the installer. The first run takes minutes. It only builds; nothing is installed or launched.

| Output | Path |
|---|---|
| Installer | `src-tauri/target/release/bundle/nsis/Vidzi_{VERSION}_x64-setup.exe` |
| Bare exe | `src-tauri/target/release/vidzi.exe` |
| Generated NSIS script (for inspection) | `src-tauri/target/release/nsis/x64/installer.nsi` |

Size at version 0.1.0 (F4): installer 3.0 MB (3 040 181 bytes), `vidzi.exe` 8.8 MB (8 818 176 bytes).

The bare release exe uses the **release** data directories — do not run it during development.

## Installer

Configured in `bundle` of `src-tauri/tauri.conf.json`: NSIS only, `installMode: "currentUser"` (no administrator rights), publisher set explicitly (the default would be `skic`, from the identifier). The installer is not signed, so SmartScreen may warn.

- Installs `vidzi.exe` to `%LOCALAPPDATA%\Vidzi\` — not the same directory as the data below.
- Creates the Start menu shortcut `Vidzi` (Tauri's default); the desktop one is a checkbox on the last page.

### Data directories

| What | Where |
|---|---|
| `settings.json` | `%APPDATA%\me.skic.vidzi\` |
| `tracker.db` (unless `dbPath` points elsewhere), `state.json`, WebView2 cache | `%LOCALAPPDATA%\me.skic.vidzi\` |
| Logs, `startup-error.txt` | `%LOCALAPPDATA%\me.skic.vidzi\logs\` |

### Autostart

Not done by the installer: the app enables it on the **first run of a release build** (`src-tauri/src/autostart.rs`, `tauri-plugin-autostart`).

- Key `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value **`Vidzi`** (= `productName`), data = the exe path in quotes, no arguments.
- Done once, remembered as `autostartInitialized` in `state.json`. To make the app do it again, delete `state.json`.
- If the first run is elevated ("Run as administrator"), the plugin writes to `HKLM` instead, which the uninstaller does not clean.

### Uninstall

- Always removes the program, the shortcuts and the `Vidzi` value from the `HKCU` `Run` key.
- The "Delete the application data" checkbox also deletes **both** `%APPDATA%\me.skic.vidzi\` and `%LOCALAPPDATA%\me.skic.vidzi\`, including the default `tracker.db`. A database elsewhere (`dbPath`) is not touched.
- Without the checkbox `state.json` stays, so a later installation does **not** enable autostart again.

### Upgrading over an older version

The installer offers "Uninstall before installing" (preselected) or "Do not uninstall". The first one runs the uninstaller and so removes the autostart entry, and because `state.json` stays, the new version does not bring it back. **Choose "Do not uninstall"**, or run the installer with `/UPDATE`.

## Moving from VLC Tracker

Vidzi and its C# predecessor share no files: each has its own settings and its own database, so they may run side by side, each recording plays in its own. The old one can be uninstalled whenever the user likes (Windows Settings → Apps → VlcTracker).

Vidzi does not read the old database and refuses to start if `dbPath` points at one. The author's history was already converted once; the converter (`src-tauri/examples/convert_ef_db.rs`) exists only in git history, last in commit `5aa6781`.

## Project Info

| Key | Value |
|---|---|
| GitHub repo | `MarcinSkic/vidzi` (local folder `vidzi`) |
| CHANGELOG | `CHANGELOG.md` in repo root — **does not exist yet**, the first release creates it |
| Tags | `vX.Y.Z`, created by the `github-release` skill; **none yet** — versions of the C# predecessor are marked only by `build: release` commits |
| Sub-repos | none |

## Release Artifacts

Attach to every GitHub release:

| File | Platform |
|---|---|
| `src-tauri/target/release/bundle/nsis/Vidzi_{VERSION}_x64-setup.exe` (version without the `v`) | Windows x64 |
