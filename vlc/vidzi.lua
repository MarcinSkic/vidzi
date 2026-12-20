-- Tells Vidzi once a second what this VLC window plays, so several windows can be tracked.
-- VLC runs it as an extra interface, see README.md. It only reads; it changes nothing in VLC.
--
-- Vidzi opens one pipe and every window connects to it. Each line is JSON in the shape of VLC's
-- own status.json, plus the address of the file (`uri`).

local json = require "dkjson"

local PIPE = [[\\.\pipe\vidzi-vlc]]
local INTERVAL = 1000000 -- microseconds; Vidzi counts every line as one second

local function snapshot()
    local status = {
        currentplid = vlc.playlist.current(),
        state = vlc.playlist.status(),
        ["repeat"] = vlc.var.get(vlc.object.playlist(), "repeat"),
        position = 0,
        length = 0,
    }
    local item, input = vlc.input.item(), vlc.object.input()
    -- Without `information` Vidzi knows that nothing is loaded.
    if item and input then
        status.position = vlc.var.get(input, "position")
        status.length = vlc.var.get(input, "length") / 1000000
        status.uri = item:uri()
        local metas = item:metas()
        -- `filename` must be the one from status.json, because the statistics are grouped by it.
        status.information = {
            category = { meta = { filename = metas.filename or item:name(), title = metas.title } },
        }
    end
    return json.encode(status)
end

local pipe
while true do
    -- The standard `io`, not `vlc.io`: that one hides write errors, so a restart of Vidzi would go
    -- unnoticed. While Vidzi is closed there is no pipe, and the next round tries again.
    if not pipe then
        pipe = io.open(PIPE, "w")
    end
    if pipe then
        local ok, line = pcall(snapshot)
        if not ok then
            vlc.msg.warn("vidzi: " .. tostring(line))
            -- An unreadable answer for Vidzi. Silence would mean that VLC does not respond.
            line = "{}"
        end
        local sent = pipe:write(line, "\n") and pipe:flush()
        if not sent then
            -- Vidzi was closed, so closing the pipe may fail too.
            pcall(pipe.close, pipe)
            pipe = nil
        end
    end
    -- `mwait` raises an error when VLC is closing, and the script must end then.
    if not pcall(vlc.misc.mwait, vlc.misc.mdate() + INTERVAL) then
        break
    end
end
if pipe then
    pipe:close()
end
