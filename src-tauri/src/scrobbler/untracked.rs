//! Decides when to warn about player windows that run but are not tracked. Pure: it gets the
//! counted processes and how many windows the `Tracker` follows.

use crate::media_source::Player;
use crate::processes::PlayerProcesses;

/// The warning about skipped windows needs this many checks in a row. One is not enough: a window
/// that has just opened is not tracked yet, and one that has just closed may still be a process.
const CHECKS_REQUIRED: u32 = 2;

/// mpv runs, but has no pipe at all. One window is enough for most people, so the line in
/// `mpv.conf` comes first.
const MPV_UNTRACKED_WARNING: &str = "mpv is running, but is not tracked. Add the line \
    input-ipc-server=vidzi-mpv-main to mpv.conf (in portable_config next to mpv.exe, or in \
    %APPDATA%\\mpv) and restart mpv. To track several windows, copy vidzi-ipc.lua to the \
    \"scripts\" folder there. A window with another input-ipc-server cannot be tracked.";

const VLC_SKIPPED_ADVICE: &str = "To track several windows, copy vidzi.lua to \
    %APPDATA%\\vlc\\lua\\intf and turn it on in VLC's preferences, as described in \
    github.com/MarcinSkic/vidzi/tree/main/vlc. If you have done that, restart the VLC windows \
    opened before it.";

const MPV_SKIPPED_ADVICE: &str = "To track several windows, copy vidzi-ipc.lua from \
    github.com/MarcinSkic/vidzi/tree/main/mpv to mpv's \"scripts\" folder (in portable_config \
    next to mpv.exe, or in %APPDATA%\\mpv). If you have done that, restart the mpv windows opened \
    before it.";

/// How many windows of each player are tracked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackedWindows {
    pub vlc: usize,
    pub mpv: usize,
    /// One of those of mpv has a pipe that only our script opens.
    pub has_mpv_script: bool,
}

#[derive(Debug, Default)]
pub struct Untracked {
    any_mpv_pipe: bool,
    mpv_without_a_pipe: bool,
    vlc: SkippedWindows,
    mpv: SkippedWindows,
}

impl Untracked {
    /// The first pipe of mpv has appeared or the last one is gone.
    pub fn mpv_pipes_changed(&mut self, any: bool) {
        self.any_mpv_pipe = any;
        // At once, not at the next check. When the last pipe is gone the old result of the check
        // must not come back either.
        self.mpv_without_a_pipe = false;
    }

    /// This player was turned off in the settings. Turned on again, it starts from nothing.
    pub fn forget(&mut self, player: Player) {
        match player {
            Player::Vlc => self.vlc = SkippedWindows::default(),
            Player::Mpv => {
                self.any_mpv_pipe = false;
                self.mpv_without_a_pipe = false;
                self.mpv = SkippedWindows::default();
            }
        }
    }

    pub fn check(&mut self, processes: PlayerProcesses, tracked: TrackedWindows) {
        // Both, because a check that started before the first pipe appeared may come after it.
        let has_mpv_pipe = processes.has_mpv_pipe || self.any_mpv_pipe;
        self.mpv_without_a_pipe = processes.mpv > 0 && !has_mpv_pipe;
        self.vlc.check(processes.vlc, tracked.vlc);
        // Without any pipe the other warning says it all.
        let mpv_processes = if has_mpv_pipe { processes.mpv } else { 0 };
        self.mpv.check(mpv_processes, tracked.mpv);
        self.tracked_windows_are(tracked);
    }

    /// To be called whenever the number may have changed, so that a warning goes away at once.
    pub fn tracked_windows_are(&mut self, tracked: TrackedWindows) {
        self.vlc.tracked_windows_are(tracked.vlc);
        self.mpv.tracked_windows_are(tracked.mpv);
        // The script works in every new window, so one more process is rather a helper of an add-on
        // (thumbfast runs a second mpv.exe). Forgets the checks too, so they start afresh later.
        if tracked.has_mpv_script {
            self.mpv = SkippedWindows::default();
        }
    }

    pub fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.mpv_without_a_pipe {
            warnings.push(MPV_UNTRACKED_WARNING.to_string());
        }
        // An `Option` counts as a list of zero or one item.
        warnings.extend(self.vlc.warning("VLC", VLC_SKIPPED_ADVICE));
        warnings.extend(self.mpv.warning("mpv", MPV_SKIPPED_ADVICE));
        warnings
    }
}

/// One player with several windows, not all of them tracked.
#[derive(Debug, Default)]
struct SkippedWindows {
    /// At the last check.
    processes: usize,
    /// Never grows between the checks: when a tracked window closes, its process is still in
    /// `processes`, and it would look like one more skipped.
    skipped: usize,
    /// How many checks in a row found any.
    checks: u32,
}

impl SkippedWindows {
    fn check(&mut self, processes: usize, tracked: usize) {
        self.processes = processes;
        // A single window that is not tracked is not a case for this warning: VLC then has its
        // web interface off, and the status says so.
        self.skipped = if processes > 1 {
            processes.saturating_sub(tracked)
        } else {
            0
        };
        if self.skipped > 0 {
            self.checks += 1;
        } else {
            self.checks = 0;
        }
    }

    fn tracked_windows_are(&mut self, tracked: usize) {
        self.skipped = self.skipped.min(self.processes.saturating_sub(tracked));
        if self.skipped == 0 {
            self.checks = 0;
        }
    }

    fn warning(&self, player: &str, advice: &str) -> Option<String> {
        if self.checks < CHECKS_REQUIRED {
            return None;
        }
        let windows = if self.skipped == 1 {
            "window is"
        } else {
            "windows are"
        };
        Some(format!(
            "{} {player} {windows} not tracked. {advice}",
            self.skipped
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn processes(vlc: usize, mpv: usize) -> PlayerProcesses {
        PlayerProcesses {
            vlc,
            mpv,
            has_mpv_pipe: true,
        }
    }

    fn tracked(vlc: usize, mpv: usize) -> TrackedWindows {
        TrackedWindows {
            vlc,
            mpv,
            has_mpv_script: false,
        }
    }

    /// After two checks with the same result.
    fn after_two_checks(processes: PlayerProcesses, tracked: TrackedWindows) -> Untracked {
        let mut untracked = Untracked::default();
        untracked.check(processes, tracked);
        untracked.check(processes, tracked);
        untracked
    }

    #[test]
    fn skipped_windows_are_reported_after_two_checks_in_a_row() {
        let mut untracked = Untracked::default();
        untracked.check(processes(3, 2), tracked(1, 1));
        assert!(untracked.warnings().is_empty());
        untracked.check(processes(3, 2), tracked(1, 1));
        let warnings = untracked.warnings();
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].starts_with("2 VLC windows are not tracked. To"));
        assert!(warnings[0].contains("vidzi.lua") && warnings[0].contains("restart"));
        assert!(warnings[1].starts_with("1 mpv window is not tracked. To"));
        assert!(warnings[1].contains("vidzi-ipc.lua"));

        // gone with the first check that finds nothing, and counted from the start again
        untracked.check(processes(1, 1), tracked(1, 1));
        assert!(untracked.warnings().is_empty());
        untracked.check(processes(2, 1), tracked(1, 1));
        assert!(untracked.warnings().is_empty());
    }

    #[test]
    fn all_windows_tracked_or_a_single_one_give_no_warning() {
        for (vlc, tracked_vlc) in [(0, 0), (1, 1), (2, 2), (1, 2), (1, 0)] {
            let untracked = after_two_checks(processes(vlc, 0), tracked(tracked_vlc, 0));
            assert!(untracked.warnings().is_empty(), "{vlc} {tracked_vlc}");
        }
    }

    #[test]
    fn several_vlc_windows_with_the_web_off_are_all_skipped() {
        let warnings = after_two_checks(processes(2, 0), tracked(0, 0)).warnings();
        assert!(warnings[0].starts_with("2 VLC windows are not tracked."));
    }

    #[test]
    fn warning_follows_the_tracked_windows_between_checks() {
        let mut untracked = after_two_checks(processes(3, 0), tracked(1, 0));
        untracked.tracked_windows_are(tracked(2, 0));
        assert!(untracked.warnings()[0].starts_with("1 VLC window is"));
        // a tracked window closes: its process is gone too, only not counted yet
        untracked.tracked_windows_are(tracked(1, 0));
        assert!(untracked.warnings()[0].starts_with("1 VLC window is"));
        untracked.tracked_windows_are(tracked(3, 0));
        assert!(untracked.warnings().is_empty());
        untracked.tracked_windows_are(tracked(1, 0));
        assert!(untracked.warnings().is_empty());
    }

    #[test]
    fn window_caught_while_opening_does_not_count_as_the_first_check() {
        let mut untracked = Untracked::default();
        untracked.check(processes(0, 2), tracked(0, 1));
        untracked.tracked_windows_are(tracked(0, 2));
        // another one is just opening at the next check
        untracked.check(processes(0, 3), tracked(0, 2));
        assert!(untracked.warnings().is_empty());
    }

    #[test]
    fn extra_mpv_process_gives_no_warning_while_the_script_works() {
        let script = TrackedWindows {
            has_mpv_script: true,
            ..tracked(1, 1)
        };
        // only for mpv
        let warnings = after_two_checks(processes(2, 2), script).warnings();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("1 VLC window is"));

        // only the pipe from `mpv.conf`: the warning stays until a window with the script appears
        let mut untracked = after_two_checks(processes(0, 2), tracked(0, 1));
        assert!(untracked.warnings()[0].starts_with("1 mpv window is"));
        untracked.tracked_windows_are(script);
        assert!(untracked.warnings().is_empty());

        // that window is gone: two checks are needed again
        untracked.tracked_windows_are(tracked(0, 1));
        assert!(untracked.warnings().is_empty());
        untracked.check(processes(0, 2), tracked(0, 1));
        assert!(untracked.warnings().is_empty());
        untracked.check(processes(0, 2), tracked(0, 1));
        assert_eq!(untracked.warnings().len(), 1);
    }

    #[test]
    fn mpv_without_any_pipe_has_only_its_own_warning_at_once() {
        let no_pipe = PlayerProcesses {
            has_mpv_pipe: false,
            ..processes(0, 2)
        };
        let mut untracked = Untracked::default();
        for _ in 0..3 {
            untracked.check(no_pipe, tracked(0, 0));
            assert_eq!(untracked.warnings(), [MPV_UNTRACKED_WARNING]);
        }
        // one window gets a pipe: now the other one is skipped
        untracked.mpv_pipes_changed(true);
        assert!(untracked.warnings().is_empty());
        untracked.check(processes(0, 2), tracked(0, 1));
        untracked.check(processes(0, 2), tracked(0, 1));
        let warnings = untracked.warnings();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].starts_with("1 mpv window is"));
    }

    #[test]
    fn mpv_without_a_pipe_is_cleared_by_the_first_pipe() {
        let no_pipe = PlayerProcesses {
            has_mpv_pipe: false,
            ..processes(0, 1)
        };
        let mut untracked = Untracked::default();
        untracked.check(no_pipe, tracked(0, 0));
        assert_eq!(untracked.warnings().len(), 1);
        untracked.mpv_pipes_changed(true);
        assert!(untracked.warnings().is_empty());

        // a check from before the pipe
        untracked.check(no_pipe, tracked(0, 0));
        assert!(untracked.warnings().is_empty());

        // the old result does not come back; a new one does
        untracked.mpv_pipes_changed(false);
        assert!(untracked.warnings().is_empty());
        untracked.check(no_pipe, tracked(0, 0));
        assert_eq!(untracked.warnings().len(), 1);
        untracked.check(processes(0, 0), tracked(0, 0));
        assert!(untracked.warnings().is_empty());

        // a pipe that the check sees, but the list of windows does not yet
        untracked.check(processes(0, 1), tracked(0, 0));
        assert!(untracked.warnings().is_empty());
    }
}
