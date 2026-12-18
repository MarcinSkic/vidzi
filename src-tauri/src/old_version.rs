//! D12: detects the old C# version (Inno Setup install, process `VlcTracker.Exe`). If both run,
//! two scrobblers poll the same VLC and every play is counted twice.

use std::os::windows::process::CommandExt;
use std::process::Command;

/// Image name of the C# version (the installer renames `VlcTracker.Service.exe` to this).
const OLD_PROCESS_NAME: &str = "VlcTracker.exe";

/// `CREATE_NO_WINDOW` from the Win32 API: run `tasklist` without flashing a console window.
/// Defined here rather than pulling in the `windows-sys` crate for one number.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub const WARNING: &str = "VLC Tracker (VlcTracker.exe), the old version of Vidzi, is running: two \
    scrobblers poll VLC at the same time and every play is counted twice. Close it and \
    uninstall it (Windows Settings → Apps → VlcTracker).";

/// Runs `tasklist` (blocking — call it off the main thread). `Err` = `tasklist` could not run.
pub fn is_running() -> std::io::Result<bool> {
    let output = Command::new("tasklist")
        .args([
            "/FO",
            "CSV",
            "/NH",
            "/FI",
            &format!("IMAGENAME eq {OLD_PROCESS_NAME}"),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    // The output is in the console code page, not UTF-8; the name we look for is plain ASCII,
    // so a lossy conversion is enough.
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(lists_process(&text, OLD_PROCESS_NAME))
}

/// `tasklist /FO CSV /NH` prints one `"name","pid",…` line per process. When nothing matches
/// it prints a sentence instead — in the language of Windows — so only the first CSV field is
/// compared, never the message text.
fn lists_process(output: &str, name: &str) -> bool {
    output.lines().any(|line| {
        line.trim()
            .strip_prefix('"')
            .and_then(|rest| rest.split('"').next())
            .is_some_and(|image| image.eq_ignore_ascii_case(name))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_process_whatever_the_case() {
        let output = "\r\n\"VlcTracker.Exe\",\"12345\",\"Console\",\"1\",\"85\u{a0}432 K\"\r\n";
        assert!(lists_process(output, OLD_PROCESS_NAME));
    }

    #[test]
    fn no_match_messages_are_not_processes() {
        let english = "INFO: No tasks are running which match the specified criteria.\r\n";
        let polish = "INFORMACJA: Brak uruchomionych zadań spełniających określone kryteria.\r\n";
        assert!(!lists_process(english, OLD_PROCESS_NAME));
        assert!(!lists_process(polish, OLD_PROCESS_NAME));
        assert!(!lists_process("", OLD_PROCESS_NAME));
    }

    #[test]
    fn other_processes_do_not_match() {
        let output = "\"vlc.exe\",\"4242\",\"Console\",\"1\",\"120 000 K\"\r\n\
                      \"VlcTracker.Service.exe\",\"77\",\"Console\",\"1\",\"60 000 K\"\r\n\
                      \"vidzi.exe\",\"88\",\"Console\",\"1\",\"30 000 K\"\r\n";
        assert!(!lists_process(output, OLD_PROCESS_NAME));
    }
}
