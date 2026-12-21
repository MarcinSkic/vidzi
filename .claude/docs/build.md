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
| `settings.json`, `.window-state.json` (size and position of the window) | `%APPDATA%\me.skic.vidzi\` |
| `tracker.db` (unless `dbPath` points elsewhere), WebView2 data (cache, theme, last CSV folder) | `%LOCALAPPDATA%\me.skic.vidzi\` |
| Logs, `startup-error.txt` | `%LOCALAPPDATA%\me.skic.vidzi\logs\` |

### Autostart

Chosen in the installer, not in the app: the checkbox "Start Vidzi with Windows" on the last page, ticked by default (`src-tauri/windows/installer-hooks.nsh`, a hook of Tauri's NSIS script).

- Ticked: writes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, value **`Vidzi`** (= `productName`), data = the exe path in quotes, and clears an earlier "Disabled" from Task Manager. Unticked: deletes the value.
- Every manual installation asks again, whatever the previous state was.
- Passive and silent installs (`/P`, `/S`) have no last page and leave autostart as it is, so a first installation done that way has none.
- Between installations it is changed in Windows Settings → Apps → Startup or in Task Manager.
- The hook relies on Tauri's macro `NSIS_HOOK_PREFINISHPAGE` and on the position of the two checkboxes above; look at the last page after bumping Tauri.

### Uninstall

- Always removes the program, the shortcuts and the `Vidzi` value from the `HKCU` `Run` key.
- The "Delete the application data" checkbox also deletes **both** `%APPDATA%\me.skic.vidzi\` and `%LOCALAPPDATA%\me.skic.vidzi\`, including the default `tracker.db`. A database elsewhere (`dbPath`) is not touched.

### Upgrading over an older version

The installer offers "Uninstall before installing" (preselected) or "Do not uninstall". Both keep the settings and the database, unless "Delete the application data" is ticked in the uninstaller. Either way the last page asks about autostart again.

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
