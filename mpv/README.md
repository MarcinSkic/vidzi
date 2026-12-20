# Tracking mpv

Vidzi asks mpv what it plays through a named pipe, which mpv does not open by itself. One line in the settings of mpv is enough to track one window. To track several windows at once, add a script.

## One window

Add this line to the file `mpv.conf`:

```
input-ipc-server=vidzi-mpv-main
```

Create the file if it does not exist. It belongs in this folder:

| Your mpv                                         | Folder                                            |
| ------------------------------------------------ | ------------------------------------------------- |
| has a `portable_config` folder next to `mpv.exe` | that `portable_config` folder                     |
| installed with Scoop                             | `%USERPROFILE%\scoop\persist\mpv\portable_config` |
| any other                                        | `%APPDATA%\mpv`                                   |

If `portable_config` exists, mpv ignores `%APPDATA%\mpv`.

Then restart mpv: the line works only in windows opened after it was added.

Only the first window is tracked. When you close it, another one that is already open does not take its place; the next window you open does.

## Several windows

Copy [`vidzi-ipc.lua`](vidzi-ipc.lua) to the `scripts` folder inside the folder from the table above. Create `scripts` if it does not exist. Then restart mpv.

The script gives every mpv window its own pipe, `vidzi-mpv-<process id>`. It changes nothing else in mpv. You do not need the line in `mpv.conf` then, but it can stay.

## Does it work?

Play something in mpv. Within a few seconds Vidzi's window and tray icon show its name and progress.

If Vidzi warns that mpv is running but is not tracked, the line or the script is in the wrong folder, mpv was not restarted, or mpv has another `input-ipc-server` (see below). The warning comes up to 30 seconds late. Vidzi also cannot track an mpv that runs as administrator.

## Your own `input-ipc-server`

mpv can have only one such pipe. If you already use `input-ipc-server` for something else, for example a remote control, do not add our line. The script leaves your setting alone too, so Vidzi does not track those windows.

## Good to know

- You can leave the line and the script in place after uninstalling Vidzi. They only open the pipe.
- Any program running under your Windows account can control mpv through this pipe.
