//! The polling tasks. For VLC: one for its web interface, one that lets the windows with our
//! script connect, and one for each of them. For mpv: one that looks for new windows, one for each
//! window. And one that counts the running players. Each waits only for its own player, so a
//! slow or closed one does not cost the others any watched time. They only report; what the
//! answers mean is decided in `scrobbler::tracker`.
//!
//! [`Sources`] starts and ends them as the settings say. VLC's web interface, the VLC windows with our
//! script, mpv and the counting of processes each have their own channel. Closing one ends its
//! tasks, and nothing that waited in it can bring back a player that was turned off.

use std::collections::HashMap;
use std::future::{Future, pending};
use std::io::ErrorKind;
use std::time::Duration;

use chrono::Utc;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::{Instant, Interval, MissedTickBehavior};

use super::tracker::{Event, SourceId};
use crate::mpv::client::{MpvClient, SHARED_PIPE, list_windows};
use crate::player::PlayerPoll;
use crate::processes;
use crate::settings::{Password, Settings};
use crate::vlc::client::VlcClient;
use crate::vlc::pipe::{PIPE_NAME, VlcPipe, VlcWindow};

/// How often each player is polled. Must stay equal to `SERVICE_FREQUENCY` in the engine, which
/// counts each poll as that many seconds.
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// How often new mpv windows are looked for.
const WINDOWS_INTERVAL: Duration = Duration::from_secs(1);
/// How often to count the running players. Rarely, as it starts a program.
const PROCESS_CHECK_INTERVAL: Duration = Duration::from_secs(30);
/// The pipe of a window that has just closed may be listed for a moment longer. Trying it every
/// second would be pointless.
const CLOSED_WINDOW_REST: Duration = Duration::from_secs(10);
/// The same for `SHARED_PIPE`, whose name may already belong to the next window (the next episode
/// opened right after closing this one). Less than `WINDOWS_INTERVAL`, so it is tried in the next
/// round.
const SHARED_PIPE_REST: Duration = Duration::from_millis(500);
/// How long to rest after the pipe for VLC could not be opened or a window could not connect.
/// Short, because a window may be waiting.
const VLC_PIPE_RETRY: Duration = Duration::from_secs(1);

/// The receiving end of every channel; `None` = turned off. The tasks end by themselves once theirs
/// is closed or dropped.
pub struct Sources {
    http: reqwest::Client,
    /// Another one in the tests, so that they do not meet a running Vidzi.
    vlc_pipe_name: String,
    /// What the channels below were opened for.
    settings: Settings,
    vlc_web: Option<UnboundedReceiver<Event>>,
    vlc_windows: Option<UnboundedReceiver<Event>>,
    mpv: Option<UnboundedReceiver<Event>>,
    processes: Option<UnboundedReceiver<Event>>,
}

impl Sources {
    /// Nothing is polled until the first [`Sources::apply`].
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            vlc_pipe_name: PIPE_NAME.to_string(),
            settings: Settings {
                track_vlc: false,
                track_mpv: false,
                ..Settings::default()
            },
            vlc_web: None,
            vlc_windows: None,
            mpv: None,
            processes: None,
        }
    }

    /// Starts and ends only what these settings change; the other tasks do not notice. Returns what
    /// still waited in the closed channels: answers from before the change, which count as usual.
    /// Must be called inside the async runtime.
    pub fn apply(&mut self, new: &Settings) -> Vec<Event> {
        let old = std::mem::replace(&mut self.settings, new.clone());
        let mut waiting = Vec::new();

        if web_access(&old) != web_access(new) {
            waiting.extend(close(&mut self.vlc_web));
            if new.track_vlc {
                let password = new.vlc_password.0.clone();
                let vlc = VlcClient::new(self.http.clone(), new.vlc_port, password);
                self.vlc_web = Some(open(|events| keep_polling(SourceId::VlcWeb, vlc, events)));
            }
        }
        if old.track_vlc != new.track_vlc {
            waiting.extend(close(&mut self.vlc_windows));
            if new.track_vlc {
                let pipe_name = self.vlc_pipe_name.clone();
                self.vlc_windows = Some(open(|events| accept_vlc_windows(pipe_name, events)));
            }
        }
        if old.track_mpv != new.track_mpv {
            waiting.extend(close(&mut self.mpv));
            if new.track_mpv {
                self.mpv = Some(open(watch_windows));
            }
        }
        let any_before = old.track_vlc || old.track_mpv;
        let any_now = new.track_vlc || new.track_mpv;
        if any_before != any_now {
            waiting.extend(close(&mut self.processes));
            if any_now {
                self.processes = Some(open(watch_processes));
            }
        }
        waiting
    }

    /// The next event of any player; waits for ever when all of them are turned off. Nothing is lost
    /// when the waiting is interrupted.
    pub async fn next(&mut self) -> Event {
        tokio::select! {
            event = receive(&mut self.vlc_web) => event,
            event = receive(&mut self.vlc_windows) => event,
            event = receive(&mut self.mpv) => event,
            event = receive(&mut self.processes) => event,
        }
    }

    /// The app is closing: ends all the tasks and returns what still waited.
    pub fn stop(&mut self) -> Vec<Event> {
        let mut waiting = close(&mut self.vlc_web);
        waiting.extend(close(&mut self.vlc_windows));
        waiting.extend(close(&mut self.mpv));
        waiting.extend(close(&mut self.processes));
        waiting
    }
}

/// Where to ask the web interface of VLC, `None` = not at all.
fn web_access(settings: &Settings) -> Option<(u16, &Password)> {
    settings
        .track_vlc
        .then_some((settings.vlc_port, &settings.vlc_password))
}

/// Starts a task with the sending end of a new channel.
fn open<F>(task: impl FnOnce(UnboundedSender<Event>) -> F) -> UnboundedReceiver<Event>
where
    F: Future<Output = ()> + Send + 'static,
{
    // Without a limit on purpose: every answer is one counted second, so none may be lost or
    // hold up its task while the receiver waits for a locked database. It is a few small
    // messages per second, and the receiver never waits longer than seconds.
    let (events, receiver) = unbounded_channel();
    tokio::spawn(task(events));
    receiver
}

/// Ends the tasks of a channel, as their next send fails, and returns what still waited in it.
fn close(channel: &mut Option<UnboundedReceiver<Event>>) -> Vec<Event> {
    let mut waiting = Vec::new();
    // `take` leaves `None` in its place.
    if let Some(mut events) = channel.take() {
        events.close();
        while let Ok(event) = events.try_recv() {
            waiting.push(event);
        }
    }
    waiting
}

/// The next event of one channel. Waits for ever when it is turned off.
async fn receive(channel: &mut Option<UnboundedReceiver<Event>>) -> Event {
    if let Some(events) = channel {
        if let Some(event) = events.recv().await {
            return event;
        }
        // Normally the tasks end only after their channel, so this is one that panicked.
        log::error!("A task that polls the players has ended by itself");
        *channel = None;
    }
    pending().await
}

/// What a polling task needs from a player. A trait, so the tests can use their own players.
trait PlayerClient {
    /// The same as `async fn poll(&mut self) -> PlayerPoll`, plus `Send`: the runtime may move a
    /// waiting task to another thread.
    fn poll(&mut self) -> impl Future<Output = PlayerPoll> + Send;
}

impl PlayerClient for VlcClient {
    async fn poll(&mut self) -> PlayerPoll {
        // The method of the struct itself, not this one: those come first.
        VlcClient::poll(self).await
    }
}

impl PlayerClient for MpvClient {
    async fn poll(&mut self) -> PlayerPoll {
        MpvClient::poll(self).await
    }
}

impl PlayerClient for VlcWindow {
    /// Does not ask, only waits for what the window sends by itself.
    async fn poll(&mut self) -> PlayerPoll {
        VlcWindow::poll(self).await
    }
}

/// Polls one player once a second and reports every answer. Ends when nobody listens any more,
/// or with the window of mpv; VLC's web interface is polled also while VLC is closed.
async fn keep_polling(
    source: SourceId,
    mut client: impl PlayerClient,
    events: UnboundedSender<Event>,
) {
    let mut interval = every(POLL_INTERVAL);
    if source != SourceId::VlcWeb {
        // The window was already found up to a second late, so do not wait another one.
        interval.reset_immediately();
    }
    loop {
        interval.tick().await;
        let poll = client.poll().await;
        let is_last = source != SourceId::VlcWeb && poll == PlayerPoll::Unreachable;
        if !report(&events, &source, poll) || is_last {
            return;
        }
    }
}

/// `false` = nobody listens: the app is closing or the player was turned off.
fn report(events: &UnboundedSender<Event>, source: &SourceId, poll: PlayerPoll) -> bool {
    let event = Event::Poll {
        source: source.clone(),
        at: Utc::now(),
        poll,
    };
    events.send(event).is_ok()
}

/// The first tick comes after one whole period (a plain `interval` ticks at once).
pub(super) fn every(period: Duration) -> Interval {
    let mut interval = tokio::time::interval_at(Instant::now() + period, period);
    // After a stall (sleep, a slow poll) continue one period later instead of firing the missed
    // ticks in a burst — the engine counts ticks as seconds.
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval
}

/// Lets the VLC windows with our script connect and starts a task for each.
async fn accept_vlc_windows(pipe_name: String, events: UnboundedSender<Event>) {
    let accept_all = async {
        let mut pipe = open_vlc_pipe(&pipe_name).await;
        let mut accept_failed = false;
        let mut number = 0;
        loop {
            match pipe.accept().await {
                Ok(window) => {
                    accept_failed = false;
                    number += 1;
                    tokio::spawn(track_vlc_window(number, window, events.clone()));
                }
                Err(error) => {
                    if !accept_failed {
                        log::warn!("A VLC window could not connect, trying again: {error}");
                    }
                    accept_failed = true;
                    tokio::time::sleep(VLC_PIPE_RETRY).await;
                }
            }
        }
    };
    // This task itself sends nothing, so it would not notice otherwise that nobody listens.
    tokio::select! {
        () = accept_all => {}
        () = events.closed() => {}
    }
}

/// Tries until it succeeds. The name is taken when another Vidzi runs, e.g. the development one;
/// everything else works meanwhile. Warns only after the second attempt: when VLC is turned off and on
/// again in the settings, the old connections may need a moment to close.
async fn open_vlc_pipe(name: &str) -> VlcPipe {
    let mut failures = 0;
    loop {
        match VlcPipe::open(name) {
            Ok(pipe) => return pipe,
            Err(error) => {
                failures += 1;
                if failures == 2 {
                    log::warn!(
                        "Cannot open the pipe {name}, so VLC windows with our script are not \
                         tracked until it is free (is another Vidzi running?): {error}"
                    );
                }
                tokio::time::sleep(VLC_PIPE_RETRY).await;
            }
        }
    }
}

/// Reports one connected VLC window until it is closed.
async fn track_vlc_window(
    number: u64,
    window: impl PlayerClient + Send + 'static,
    events: UnboundedSender<Event>,
) {
    log::info!("Tracking the VLC window {number}");
    // Nobody listening is noticed at the first poll.
    let _ = events.send(Event::VlcWindowConnected(number));
    let source = SourceId::VlcWindow(number);
    // In a task of its own, so that its panic comes back here as an `Err`. The last `Unreachable`
    // must always be sent, or the web interface of VLC would never count again.
    let receiving = tokio::spawn(keep_receiving(source.clone(), window, events.clone()));
    if let Err(error) = receiving.await {
        log::error!("Tracking the VLC window {number} failed: {error}");
        report(&events, &source, PlayerPoll::Unreachable);
    }
    log::info!("The VLC window {number} is closed or no longer tracked");
}

/// Like [`keep_polling`], but without its own clock: the window sends a line once a second. Ends at
/// once when nobody listens any more, because as long as a window is connected, the pipe cannot be
/// opened anew.
async fn keep_receiving(
    source: SourceId,
    mut window: impl PlayerClient,
    events: UnboundedSender<Event>,
) {
    loop {
        let poll = tokio::select! {
            poll = window.poll() => poll,
            () = events.closed() => return,
        };
        let is_last = poll == PlayerPoll::Unreachable;
        if !report(&events, &source, poll) || is_last {
            return;
        }
    }
}

/// How the task of one window ended.
#[derive(Debug, Clone, Copy, PartialEq)]
enum WindowEnd {
    Closed,
    /// We may not open the pipe, and that will not change while it exists.
    Denied,
    /// It was busy, or already gone.
    TryAgain,
}

async fn track_window(name: String, events: UnboundedSender<Event>) -> WindowEnd {
    let client = match MpvClient::connect(&name).await {
        Ok(client) => client,
        Err(error) => {
            let end = end_of_failed_connect(&error);
            if end == WindowEnd::Denied {
                log::warn!(
                    "No access to the mpv window {name}, it will not be tracked \
                     (is mpv running as administrator?): {error}"
                );
            } else {
                log::debug!("Cannot connect to the mpv window {name}: {error}");
            }
            return end;
        }
    };
    log::info!("Tracking the mpv window {name}");
    keep_polling(SourceId::Mpv(name.clone()), client, events).await;
    log::info!("The mpv window {name} is closed or no longer tracked");
    WindowEnd::Closed
}

fn end_of_failed_connect(error: &std::io::Error) -> WindowEnd {
    if error.kind() == ErrorKind::PermissionDenied {
        WindowEnd::Denied
    } else {
        WindowEnd::TryAgain
    }
}

/// Looks for new mpv windows and starts a task for each.
async fn watch_windows(events: UnboundedSender<Event>) {
    let mut windows = Windows::default();
    let mut tasks: HashMap<String, JoinHandle<WindowEnd>> = HashMap::new();
    let mut any_before = false;
    let mut list_failed = false;
    let mut interval = every(WINDOWS_INTERVAL);
    loop {
        interval.tick().await;
        if events.is_closed() {
            return;
        }

        let finished: Vec<String> = tasks
            .iter()
            .filter(|(_, task)| task.is_finished())
            .map(|(name, _)| name.clone())
            .collect();
        for name in finished {
            let Some(task) = tasks.remove(&name) else {
                continue;
            };
            // Does not really wait, as the task is finished. `Err` = it panicked, so it could
            // not say that the window is gone.
            let end = match task.await {
                Ok(end) => end,
                Err(error) => {
                    log::error!("Tracking the mpv window {name} failed: {error}");
                    report(
                        &events,
                        &SourceId::Mpv(name.clone()),
                        PlayerPoll::Unreachable,
                    );
                    WindowEnd::Closed
                }
            };
            windows.ended(&name, end, Instant::now());
        }

        // Two results in one: did the blocking thread finish, and could it read the list.
        let listed = match spawn_blocking(list_windows).await {
            Ok(Ok(listed)) => listed,
            problem => {
                if !list_failed {
                    log::warn!("Cannot look for mpv windows: {problem:?}");
                }
                list_failed = true;
                continue;
            }
        };
        list_failed = false;

        let any = !listed.is_empty();
        if any != any_before {
            any_before = any;
            // Nobody listening is noticed at the next tick.
            let _ = events.send(Event::MpvWindows { any });
        }
        for name in windows.update(&listed, Instant::now()) {
            let task = tokio::spawn(track_window(name.clone(), events.clone()));
            tasks.insert(name, task);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum WindowState {
    /// Has a running task.
    Tracked,
    Denied,
    RestingUntil(Instant),
}

/// Decides which of the listed windows get a task. No pipes and no tasks here.
#[derive(Debug, Default)]
struct Windows {
    states: HashMap<String, WindowState>,
}

impl Windows {
    /// Takes in the current list and returns the windows to start a task for.
    fn update(&mut self, listed: &[String], now: Instant) -> Vec<String> {
        // A window that is gone is forgotten, so it is tried anew if its name comes back. A
        // tracked one stays until its task ends, or it could get two.
        self.states
            .retain(|name, state| *state == WindowState::Tracked || listed.contains(name));
        let mut to_start = Vec::new();
        for name in listed {
            let is_due = match self.states.get(name) {
                None => true,
                Some(WindowState::RestingUntil(end)) => now >= *end,
                Some(WindowState::Tracked | WindowState::Denied) => false,
            };
            if is_due {
                self.states.insert(name.clone(), WindowState::Tracked);
                to_start.push(name.clone());
            }
        }
        to_start
    }

    fn ended(&mut self, name: &str, end: WindowEnd, now: Instant) {
        let state = match end {
            WindowEnd::Closed if name == SHARED_PIPE => {
                WindowState::RestingUntil(now + SHARED_PIPE_REST)
            }
            WindowEnd::Closed => WindowState::RestingUntil(now + CLOSED_WINDOW_REST),
            WindowEnd::Denied => WindowState::Denied,
            WindowEnd::TryAgain => {
                self.states.remove(name);
                return;
            }
        };
        self.states.insert(name.to_string(), state);
    }
}

async fn watch_processes(events: UnboundedSender<Event>) {
    let mut interval = every(PROCESS_CHECK_INTERVAL);
    loop {
        interval.tick().await;
        // `Err` = the check panicked; better no warning than a wrong one.
        let processes = spawn_blocking(processes::check).await.unwrap_or_default();
        if events.send(Event::Processes(processes)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::io::AsyncWriteExt;

    use super::super::tracker::Tracker;
    use super::super::tracker::tests::{inserts, mpv, playing, settings};
    use super::*;
    use crate::media_source::Player;
    use crate::vlc::pipe::tests::{connect, unique_name};

    /// Never answers.
    struct Hung;

    impl PlayerClient for Hung {
        async fn poll(&mut self) -> PlayerPoll {
            std::future::pending().await
        }
    }

    /// Plays a 64 s file and closes at its end.
    struct Plays {
        second: u32,
    }

    impl PlayerClient for Plays {
        async fn poll(&mut self) -> PlayerPoll {
            if self.second == 64 {
                return PlayerPoll::Unreachable;
            }
            self.second += 1;
            playing("a.mkv", self.second - 1)
        }
    }

    /// Always closed.
    struct Closed;

    impl PlayerClient for Closed {
        async fn poll(&mut self) -> PlayerPoll {
            PlayerPoll::Unreachable
        }
    }

    // `start_paused`: the clock of tokio jumps to the next timer whenever all tasks wait, so a
    // minute passes at once.
    #[tokio::test(start_paused = true)]
    async fn hung_source_does_not_stop_the_other() {
        let (sender, events) = unbounded_channel();
        tokio::spawn(keep_polling(SourceId::VlcWeb, Hung, sender.clone()));
        let started = Instant::now();
        let window = tokio::spawn(keep_polling(mpv("1"), Plays { second: 0 }, sender));
        // 64 answers, the first one at once, and the closed window; all wait in the channel
        window.await.unwrap();
        assert_eq!(started.elapsed(), Duration::from_secs(64));

        let mut tracker = Tracker::new(settings());
        tracker.finish(close(&mut Some(events)));
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 1);
        assert_eq!(scrobbles[0].player, Some(Player::Mpv));
        assert_eq!(scrobbles[0].scrobble_duration, Some(63.0));
    }

    #[tokio::test(start_paused = true)]
    async fn vlc_is_polled_also_while_closed_until_nobody_listens() {
        let (sender, mut events) = unbounded_channel();
        let started = Instant::now();
        let task = tokio::spawn(keep_polling(SourceId::VlcWeb, Closed, sender));
        for second in 1..=3 {
            assert!(events.recv().await.is_some());
            assert_eq!(started.elapsed(), Duration::from_secs(second));
        }
        events.close();
        task.await.unwrap();
    }

    /// What our script in VLC sends in second `second` of a 64 s file.
    fn line(file: &str, second: u32) -> String {
        let status = json!({
            "currentplid": 4, "state": "playing", "repeat": false,
            "position": f64::from(second) / 64.0, "length": 64.5,
            "uri": format!("file:///F:/{file}"),
            "information": {"category": {"meta": {"filename": file}}},
        });
        format!("{status}\n")
    }

    /// Takes in events until that many windows are closed.
    async fn handle_until_closed(events: &mut UnboundedReceiver<Event>, windows: u32) -> Tracker {
        let mut tracker = Tracker::new(settings());
        let mut open = windows;
        while open > 0 {
            let event = events.recv().await.unwrap();
            if let Event::Poll { poll, .. } = &event
                && *poll == PlayerPoll::Unreachable
            {
                open -= 1;
            }
            tracker.handle(event);
        }
        tracker
    }

    // Real pipes, but no waiting: a line is one second, however fast it comes.
    #[tokio::test]
    async fn two_vlc_windows_give_two_scrobbles_also_next_to_a_broken_one() {
        let name = unique_name();
        let (sender, mut events) = unbounded_channel();
        let accepting = tokio::spawn(accept_vlc_windows(name.clone(), sender));
        let mut windows = [connect(&name).await, connect(&name).await];
        let mut broken = connect(&name).await;
        broken.write_all(b"garbage\n").await.unwrap();
        drop(broken);
        for second in 0..=50 {
            for (window, file) in windows.iter_mut().zip(["a.mkv", "b.mkv"]) {
                let line = line(file, second);
                window.write_all(line.as_bytes()).await.unwrap();
            }
        }
        drop(windows);

        let tracker = handle_until_closed(&mut events, 3).await;
        let mut scrobbles = inserts(&tracker);
        scrobbles.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        assert_eq!(scrobbles.len(), 2);
        for (scrobble, file) in scrobbles.iter().zip(["a.mkv", "b.mkv"]) {
            assert_eq!(scrobble.file_name, file);
            assert_eq!(scrobble.player, Some(Player::Vlc));
            assert_eq!(scrobble.location, Some(format!(r"F:\{file}")));
            assert_eq!(scrobble.video_duration, Some(64.0));
            assert_eq!(scrobble.scrobble_duration, Some(50.0));
        }

        // ends by itself, although no window connects any more
        events.close();
        accepting.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn taken_pipe_name_is_tried_again() {
        let name = unique_name();
        let other_vidzi = VlcPipe::open(&name).unwrap();
        let opening = tokio::spawn({
            let name = name.clone();
            async move { open_vlc_pipe(&name).await }
        });
        tokio::time::sleep(VLC_PIPE_RETRY * 5).await;
        assert!(!opening.is_finished());
        drop(other_vidzi);
        opening.await.unwrap();
    }

    /// Gives the polls one after another, then fails.
    struct Breaks(Vec<PlayerPoll>);

    impl PlayerClient for Breaks {
        async fn poll(&mut self) -> PlayerPoll {
            self.0.pop().expect("this test needs a panic")
        }
    }

    #[tokio::test]
    async fn failed_task_of_a_vlc_window_still_reports_its_end() {
        let (sender, mut events) = unbounded_channel();
        // silence alone does not end it
        let window = Breaks(vec![PlayerPoll::TimedOut, PlayerPoll::TimedOut]);
        track_vlc_window(1, window, sender).await;

        assert!(matches!(
            events.recv().await,
            Some(Event::VlcWindowConnected(1))
        ));
        for expected in [
            PlayerPoll::TimedOut,
            PlayerPoll::TimedOut,
            PlayerPoll::Unreachable,
        ] {
            match events.recv().await {
                Some(Event::Poll { source, poll, .. }) => {
                    assert_eq!((source, poll), (SourceId::VlcWindow(1), expected));
                }
                other => panic!("expected a poll, got {other:?}"),
            }
        }
        assert!(events.recv().await.is_none());
    }

    /// Settings with a port where nobody listens.
    fn tracking(vlc: bool, mpv: bool) -> Settings {
        Settings {
            track_vlc: vlc,
            track_mpv: mpv,
            vlc_port: 1,
            ..Settings::default()
        }
    }

    /// Everything is turned on, but the test itself is the one who sends.
    struct Fake {
        sources: Sources,
        vlc_web: UnboundedSender<Event>,
        vlc_windows: UnboundedSender<Event>,
        mpv: UnboundedSender<Event>,
        processes: UnboundedSender<Event>,
    }

    fn fake_sources() -> Fake {
        let mut sources = Sources::new(VlcClient::build_http().unwrap());
        sources.vlc_pipe_name = unique_name();
        sources.settings = tracking(true, true);
        let channel = |place: &mut Option<UnboundedReceiver<Event>>| {
            let (sender, receiver) = unbounded_channel();
            *place = Some(receiver);
            sender
        };
        Fake {
            vlc_web: channel(&mut sources.vlc_web),
            vlc_windows: channel(&mut sources.vlc_windows),
            mpv: channel(&mut sources.mpv),
            processes: channel(&mut sources.processes),
            sources,
        }
    }

    fn poll(source: SourceId, poll: PlayerPoll) -> Event {
        Event::Poll {
            source,
            at: Utc::now(),
            poll,
        }
    }

    /// What the loop in `service.rs` does.
    fn apply(sources: &mut Sources, tracker: &mut Tracker, settings: &Settings) {
        for event in sources.apply(settings) {
            tracker.handle(event);
        }
        tracker.set_tracked(settings.track_vlc, settings.track_mpv);
    }

    #[tokio::test]
    async fn only_the_tasks_that_a_setting_is_about_are_changed() {
        let mut fake = fake_sources();
        let mut settings = tracking(true, true);
        settings.percentage_required_to_scrobble = 0.5;
        settings.save_date = false;
        settings.db_path = Some("other.db".into());
        fake.sources.apply(&settings);
        assert!(!fake.vlc_web.is_closed());

        settings.vlc_password = Password("other".to_string());
        fake.sources.apply(&settings);
        assert!(fake.vlc_web.is_closed());
        assert!(fake.sources.vlc_web.is_some());
        assert!(!fake.vlc_windows.is_closed() && !fake.mpv.is_closed());

        settings.track_vlc = false;
        fake.sources.apply(&settings);
        assert!(fake.vlc_windows.is_closed());
        assert!(fake.sources.vlc_web.is_none() && fake.sources.vlc_windows.is_none());
        assert!(!fake.mpv.is_closed() && !fake.processes.is_closed());
        // no web interface to ask, so a port changes nothing
        settings.vlc_port = 2;
        fake.sources.apply(&settings);
        assert!(fake.sources.vlc_web.is_none());

        settings.track_mpv = false;
        fake.sources.apply(&settings);
        assert!(fake.mpv.is_closed() && fake.processes.is_closed());
    }

    #[tokio::test]
    async fn at_the_start_only_what_is_turned_on_is_opened() {
        let mut sources = Sources::new(VlcClient::build_http().unwrap());
        sources.vlc_pipe_name = unique_name();
        assert!(sources.apply(&tracking(false, false)).is_empty());
        assert!(sources.vlc_web.is_none() && sources.vlc_windows.is_none());
        assert!(sources.mpv.is_none() && sources.processes.is_none());
        sources.apply(&tracking(true, false));
        assert!(sources.vlc_web.is_some() && sources.vlc_windows.is_some());
        assert!(sources.mpv.is_none() && sources.processes.is_some());
    }

    #[tokio::test]
    async fn new_port_in_the_middle_of_a_play_gives_one_scrobble_with_the_whole_time() {
        let mut fake = fake_sources();
        let mut tracker = Tracker::new(settings());
        for second in 0..=30 {
            let event = poll(SourceId::VlcWeb, playing("a.mkv", second));
            fake.vlc_web.send(event).unwrap();
            // the last ones still wait when the port changes
            if second < 28 {
                tracker.handle(fake.sources.next().await);
            }
        }
        let mut changed = tracking(true, true);
        changed.vlc_port = 2;
        apply(&mut fake.sources, &mut tracker, &changed);
        let late = poll(SourceId::VlcWeb, PlayerPoll::Unreachable);
        assert!(fake.vlc_web.send(late).is_err(), "the old task must end");

        // in place of the new client
        let (sender, receiver) = unbounded_channel();
        fake.sources.vlc_web = Some(receiver);
        for second in 31..=60 {
            let event = poll(SourceId::VlcWeb, playing("a.mkv", second));
            sender.send(event).unwrap();
        }
        tracker.finish(fake.sources.stop());
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 1);
        assert_eq!(scrobbles[0].scrobble_duration, Some(60.0));
    }

    #[tokio::test]
    async fn what_waited_counts_but_does_not_bring_a_turned_off_player_back() {
        let mut fake = fake_sources();
        let mut tracker = Tracker::new(settings());
        for second in 0..=50 {
            let event = poll(mpv("1"), playing("a.mkv", second));
            fake.mpv.send(event).unwrap();
        }
        let event = poll(SourceId::VlcWeb, playing("b.mkv", 0));
        fake.vlc_web.send(event).unwrap();
        apply(&mut fake.sources, &mut tracker, &tracking(true, false));
        let scrobbles = inserts(&tracker);
        assert_eq!(scrobbles.len(), 1);
        assert_eq!(scrobbles[0].scrobble_duration, Some(50.0));
        assert!(tracker.shown().unwrap().current_scrobble.is_none());

        let late = poll(mpv("1"), playing("a.mkv", 51));
        assert!(fake.mpv.send(late).is_err());
        // what waited for the other player is still there
        tracker.handle(fake.sources.next().await);
        let shown = tracker.shown().unwrap().current_scrobble.unwrap();
        assert_eq!(shown.file_name, "b.mkv");
        assert!(tracker.others().is_empty());
    }

    #[tokio::test]
    async fn stop_takes_in_what_waits_in_every_channel() {
        let mut fake = fake_sources();
        let mut tracker = Tracker::new(settings());
        fake.vlc_windows.send(Event::VlcWindowConnected(1)).unwrap();
        for second in 0..=50 {
            let event = poll(SourceId::VlcWindow(1), playing("a.mkv", second));
            fake.vlc_windows.send(event).unwrap();
            let event = poll(mpv("1"), playing("b.mkv", second));
            fake.mpv.send(event).unwrap();
        }
        fake.processes
            .send(Event::Processes(Default::default()))
            .unwrap();
        tracker.finish(fake.sources.stop());
        assert_eq!(inserts(&tracker).len(), 2);
        for sender in [&fake.vlc_web, &fake.vlc_windows, &fake.mpv, &fake.processes] {
            assert!(sender.is_closed());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ended_task_does_not_end_the_others() {
        let mut fake = fake_sources();
        drop(fake.vlc_web);
        fake.mpv.send(Event::MpvWindows { any: true }).unwrap();
        let event = fake.sources.next().await;
        assert!(matches!(event, Event::MpvWindows { any: true }));
        let minute = Duration::from_secs(60);
        let next = tokio::time::timeout(minute, fake.sources.next()).await;
        assert!(next.is_err());
    }

    /// Real pipes: turned off and at once on again, while a window plays.
    #[tokio::test]
    async fn vlc_windows_can_connect_again_after_vlc_was_off() {
        let mut fake = fake_sources();
        let name = fake.sources.vlc_pipe_name.clone();
        let mut tracker = Tracker::new(settings());
        apply(&mut fake.sources, &mut tracker, &tracking(false, false));
        apply(&mut fake.sources, &mut tracker, &tracking(true, false));
        let mut window = connect(&name).await;
        for second in 0..=50 {
            let line = line("a.mkv", second);
            window.write_all(line.as_bytes()).await.unwrap();
        }
        while tracker.shown().is_none() || inserts(&tracker).is_empty() {
            tracker.handle(fake.sources.next().await);
        }

        let started = Instant::now();
        apply(&mut fake.sources, &mut tracker, &tracking(false, false));
        apply(&mut fake.sources, &mut tracker, &tracking(true, false));
        // The window is silent, and still its connection ends at once.
        while window.write_all(b"{}\n").await.is_ok() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(window);
        let _again = connect(&name).await;
        loop {
            if let Event::VlcWindowConnected(number) = fake.sources.next().await {
                assert_eq!(number, 1);
                break;
            }
        }
        assert!(started.elapsed() < Duration::from_secs(4));
        assert_eq!(inserts(&tracker).len(), 1);
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn each_window_gets_one_task() {
        let mut windows = Windows::default();
        let now = Instant::now();
        assert_eq!(windows.update(&names(&["a"]), now), ["a"]);
        assert_eq!(windows.update(&names(&["a", "b"]), now), ["b"]);
        assert!(windows.update(&names(&["a", "b"]), now).is_empty());
        // gone from the list while its task still runs: no second task when it is back
        assert!(windows.update(&[], now).is_empty());
        assert!(windows.update(&names(&["a", "b"]), now).is_empty());
    }

    #[test]
    fn closed_window_still_listed_rests() {
        let mut windows = Windows::default();
        let now = Instant::now();
        let listed = names(&["a"]);
        windows.update(&listed, now);
        windows.ended("a", WindowEnd::Closed, now);
        assert!(windows.update(&listed, now).is_empty());
        assert_eq!(windows.update(&listed, now + CLOSED_WINDOW_REST), ["a"]);

        // gone and back: a new window, so at once
        windows.ended("a", WindowEnd::Closed, now);
        windows.update(&[], now);
        assert_eq!(windows.update(&listed, now), ["a"]);
    }

    #[test]
    fn next_window_with_the_shared_name_is_tried_in_the_next_round() {
        let mut windows = Windows::default();
        let now = Instant::now();
        // the old window is closed and the new one has the same name, so it stays on the list
        let listed = names(&[SHARED_PIPE]);
        windows.update(&listed, now);
        windows.ended(SHARED_PIPE, WindowEnd::Closed, now);
        assert!(windows.update(&listed, now).is_empty());
        assert_eq!(
            windows.update(&listed, now + WINDOWS_INTERVAL),
            [SHARED_PIPE]
        );
    }

    #[test]
    fn denied_window_is_not_tried_until_it_is_gone() {
        let mut windows = Windows::default();
        let now = Instant::now();
        let listed = names(&["a"]);
        windows.update(&listed, now);
        windows.ended("a", WindowEnd::Denied, now);
        let much_later = now + Duration::from_secs(3600);
        assert!(windows.update(&listed, much_later).is_empty());
        windows.update(&[], much_later);
        assert_eq!(windows.update(&listed, much_later), ["a"]);
    }

    #[test]
    fn busy_window_is_tried_again() {
        let mut windows = Windows::default();
        let now = Instant::now();
        windows.update(&names(&["a"]), now);
        windows.ended("a", WindowEnd::TryAgain, now);
        assert_eq!(windows.update(&names(&["a"]), now), ["a"]);
    }

    #[test]
    fn only_a_refused_access_is_denied() {
        // Windows codes: 5 = access denied, 231 = all pipe instances are busy, 2 = not found
        for (code, end) in [
            (5, WindowEnd::Denied),
            (231, WindowEnd::TryAgain),
            (2, WindowEnd::TryAgain),
        ] {
            let error = std::io::Error::from_raw_os_error(code);
            assert_eq!(end_of_failed_connect(&error), end);
        }
    }
}
