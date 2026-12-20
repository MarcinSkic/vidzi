//! Counts the running players, so that windows we do not track can be noticed. Only facts here;
//! what they mean is decided in `scrobbler::untracked`.

use std::io;
use std::os::windows::process::CommandExt;
use std::process::Command;

use crate::mpv::client::list_windows;

const VLC_EXE: &str = "vlc.exe";
const MPV_EXE: &str = "mpv.exe";
/// Windows: do not open a console window for the started program, not even for a moment.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// One check. A window of VLC or mpv is one process. The default = nothing runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerProcesses {
    pub vlc: usize,
    pub mpv: usize,
    /// There is a pipe of any mpv window, maybe one that we do not track (yet).
    pub has_mpv_pipe: bool,
}

/// Starts a program (once for both players) and waits for it, so call it from a blocking thread.
/// When the check fails nothing seems to run: better no warning than a wrong one.
pub fn check() -> PlayerProcesses {
    let list = match list_processes() {
        Ok(list) => list,
        Err(error) => {
            log::debug!("Cannot check which players are running: {error}");
            return PlayerProcesses::default();
        }
    };
    PlayerProcesses {
        vlc: count(&list, VLC_EXE),
        mpv: count(&list, MPV_EXE),
        // After the processes, so that an mpv that has just started had time to open its pipe.
        // When the pipes cannot be listed we do not know, so there is nothing to warn about.
        has_mpv_pipe: list_windows().map_or(true, |windows| !windows.is_empty()),
    }
}

fn list_processes() -> io::Result<String> {
    // All of them, because `tasklist` cannot filter by two names at once.
    let output = Command::new("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Counts the lines like `"mpv.exe","1234",…`.
fn count(list: &str, exe: &str) -> usize {
    let start = format!("\"{exe}\"");
    list.lines()
        .filter(|line| line.trim_start().to_ascii_lowercase().starts_with(&start))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_are_counted_by_their_name() {
        let list = concat!(
            "\r\n",
            "\"mpv.exe\",\"1234\",\"Console\",\"1\",\"50 000 K\"\r\n",
            "\"notmpv.exe\",\"1\",\"Console\",\"1\",\"50 000 K\"\r\n",
            "\"vlc.exe\",\"2\",\"Console\",\"1\",\"50,000 K\"\r\n",
            "\"MPV.EXE\",\"1235\",\"Console\",\"1\",\"50\u{fffd}000 K\"\r\n",
        );
        assert_eq!(count(list, MPV_EXE), 2);
        assert_eq!(count(list, VLC_EXE), 1);
        assert_eq!(count("", VLC_EXE), 0);
        assert_eq!(count("INFO: No tasks are running.\r\n", VLC_EXE), 0);
    }

    #[test]
    fn tasklist_can_be_run() {
        // Which players run on this machine is not known, but something does.
        assert!(!list_processes().unwrap().trim().is_empty());
    }
}
