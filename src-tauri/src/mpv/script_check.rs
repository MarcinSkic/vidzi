//! Finds out whether mpv runs without our script `vidzi-ipc.lua`: the process is there, but none
//! of the pipes the script opens is.

use std::io;
use std::os::windows::process::CommandExt;
use std::process::Command;

use super::client::list_windows;

const MPV_EXE: &str = "mpv.exe";
/// Windows: do not open a console window for the started program, not even for a moment.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Starts a program and waits for it, so call it from a blocking thread.
pub fn is_mpv_untracked() -> bool {
    if any_window() {
        return false;
    }
    match is_mpv_running() {
        // Looked for again, because mpv may have opened its pipe meanwhile.
        Ok(is_running) => is_running && !any_window(),
        Err(error) => {
            log::debug!("Cannot check whether mpv is running: {error}");
            false
        }
    }
}

/// When the list cannot be read we do not know, so there is nothing to warn about.
fn any_window() -> bool {
    list_windows().map_or(true, |windows| !windows.is_empty())
}

fn is_mpv_running() -> io::Result<bool> {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("IMAGENAME eq {MPV_EXE}")])
        .args(["/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    Ok(lists_mpv(&String::from_utf8_lossy(&output.stdout)))
}

/// Looks for `"mpv.exe","1234",…`. Without such a process `tasklist` writes a message in the
/// language of the system, so only the name is recognised.
fn lists_mpv(output: &str) -> bool {
    let start = format!("\"{MPV_EXE}\"");
    output
        .lines()
        .any(|line| line.trim_start().to_ascii_lowercase().starts_with(&start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_is_recognised_by_its_name_only() {
        assert!(lists_mpv(
            "\"mpv.exe\",\"1234\",\"Console\",\"1\",\"50 000 K\"\r\n"
        ));
        assert!(lists_mpv(
            "\r\n\"MPV.EXE\",\"1234\",\"Console\",\"1\",\"50,000 K\"\r\n"
        ));
        for output in [
            "",
            "INFO: No tasks are running which match the specified criteria.\r\n",
            "INFORMACJE: \u{fffd}adne zadania dla mpv.exe nie dzia\u{fffd}aj\u{fffd}.\r\n",
            "\"notmpv.exe\",\"1234\",\"Console\",\"1\",\"50 000 K\"\r\n",
        ] {
            assert!(!lists_mpv(output), "{output}");
        }
    }

    #[test]
    fn tasklist_can_be_run() {
        // Whether mpv runs on this machine is not known; only that the question can be asked.
        assert!(is_mpv_running().is_ok());
    }
}
