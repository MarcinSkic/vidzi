-- One IPC pipe per mpv window, named after its PID, so several windows can be tracked.
-- mpv has only one such pipe, so one set by the user (for another tool) is left alone.
-- `vidzi-mpv-main` comes from our own README. Every window reads it from the same mpv.conf, but
-- only the first one can have it, so here it counts as not set.
local pipe = mp.get_property("input-ipc-server", "")
if pipe == "" or pipe == "vidzi-mpv-main" then
    mp.set_property("input-ipc-server", "vidzi-mpv-" .. mp.get_property("pid"))
end
