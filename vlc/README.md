# Tracking VLC

Vidzi asks VLC what it plays through VLC's own Web interface. That is enough for one window. To track several windows at once, add the script [`vidzi.lua`](vidzi.lua).

## One window

1. In VLC open Tools > Preferences and choose "All" under "Show settings".
2. Go to Interface > Main interfaces and tick "Web".
3. Go to Interface > Main interfaces > Lua and set the password of "Lua HTTP". It must be the same as "VLC password" in the Settings tab of Vidzi (`password` unless you changed it).
4. The HTTP port must be the same as "VLC port" in the Settings tab of Vidzi. VLC uses 8080 and Vidzi 9080 unless you change one of them. To find the port in VLC, search the preferences for `HTTP server port`.
5. Save and restart VLC.

In Vidzi a new port or password works at once. Both are also in its file `%APPDATA%\me.skic.vidzi\settings.json`, as `vlcPort` and `vlcPassword`; after changing them there, restart Vidzi.

With several windows open, only the one opened first is tracked. When you close it, the next one takes over.

## Several windows

Set up the Web interface as above, then:

1. Copy `vidzi.lua` to `%APPDATA%\vlc\lua\intf`. Create the folders that do not exist.
2. In VLC open Tools > Preferences and choose "All" under "Show settings".
3. Go to Interface > Main interfaces > Lua and type `vidzi` in "Lua interface".
4. Go to Interface > Main interfaces. In the text field below the checkboxes type `http:luaintf`. If it already lists other interfaces, keep them and add `:luaintf` at the end.
5. Save, then close all VLC windows and open them again. The script works only in windows opened after this.

Do not tick "Lua interpreter" instead of typing. It writes `lua` in place of `luaintf`, and VLC then starts its own command line: a terminal opens next to every window and the script does not run.

The same settings in the file `%APPDATA%\vlc\vlcrc` (change it only while VLC is closed) are `extraintf=http:luaintf` and `lua-intf=vidzi`.

While any window runs the script, Vidzi tracks only the windows that run it. A window opened before you added the script is therefore not tracked until you restart it.

## Does it work?

Play something in two VLC windows. Within a few seconds Vidzi's window and tray icon show the one you started last. Pause it, and they show the other one.

If Vidzi warns that some VLC windows are not tracked, or shows only one of them, check that the script is in the right folder and that you restarted all VLC windows.

## Good to know

- The script only reads what VLC plays and sends it to Vidzi. It changes nothing in VLC and does not use the network.
- It does not matter whether you start Vidzi or VLC first, and you can restart Vidzi at any time.
- You can leave the script in place after uninstalling Vidzi. It then only checks once a second whether Vidzi is running.
