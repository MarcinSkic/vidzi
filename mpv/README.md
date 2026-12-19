# Tracking mpv

Vidzi can see what mpv plays only with the script [`vidzi-ipc.lua`](vidzi-ipc.lua). The script gives every mpv window its own named pipe, `vidzi-mpv-<process id>`, and Vidzi asks mpv through it. It changes nothing else in mpv.

## Installation

Copy `vidzi-ipc.lua` to the `scripts` folder of mpv. Create the folder if it does not exist.

| Your mpv                                         | Folder                                                    |
| ------------------------------------------------ | --------------------------------------------------------- |
| has a `portable_config` folder next to `mpv.exe` | `portable_config\scripts` in that folder                  |
| installed with Scoop                             | `%USERPROFILE%\scoop\persist\mpv\portable_config\scripts` |
| any other                                        | `%APPDATA%\mpv\scripts`                                   |

If `portable_config` exists, mpv ignores `%APPDATA%\mpv`.

Then restart mpv: the script works only in windows opened after it was copied.

## Does it work?

Play something in mpv. Within a few seconds Vidzi's window and tray icon show its name and progress.

If Vidzi warns that mpv is running but is not tracked, the script is in the wrong folder, mpv was not restarted, or mpv has its own `input-ipc-server` (see below). The warning comes up to 30 seconds late. Vidzi also cannot track an mpv that runs as administrator.

## Your own `input-ipc-server`

mpv can have only one such pipe. If you set `input-ipc-server` yourself, for example for a remote control, the script leaves it alone and Vidzi does not track that window.

## Good to know

- You can leave the script in place after uninstalling Vidzi. It only opens the pipe.
- Any program running under your Windows account can control mpv through this pipe.
