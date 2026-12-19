-- One IPC pipe per mpv window, named after its PID, so several windows can be tracked.
-- mpv has only one such pipe, so one set by the user (for another tool) is left alone.
if mp.get_property("input-ipc-server", "") == "" then
    mp.set_property("input-ipc-server", "vidzi-mpv-" .. mp.get_property("pid"))
end
