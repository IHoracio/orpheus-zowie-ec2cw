use std::{
    collections::BTreeMap,
    ffi::CString,
    fmt,
    sync::mpsc::{self, RecvTimeoutError},
    thread::{self, JoinHandle},
    time::Duration,
};

use anyhow::{Context, Result};
use eframe::egui;
use hidapi::{BusType, HidApi};

use crate::{
    devices::PollingRate,
    game_detection::{ForegroundGame, GameDetector, GameSource},
};

pub(crate) const VENDOR_ID: u16 = 0x04a5;
pub(crate) const RECEIVER_PID: u16 = 0x8006;
pub(crate) const WIRED_PID: u16 = 0x8005;
const CONTROL_INTERFACE: i32 = 1;
const CONTROL_USAGE_PAGE: u16 = 0x00ff;
const CONTROL_USAGE: u16 = 0x0001;
const SCAN_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) enum Receiver {
    #[default]
    Checking,
    Missing,
    Multiple,
    Unavailable(String),
    Connected {
        path: CString,
        usb_revision: u16,
    },
}

impl Receiver {
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }
}

impl fmt::Display for Receiver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Checking => f.write_str("Checking for receiver…"),
            Self::Missing => f.write_str("Receiver not found"),
            Self::Multiple => f.write_str("Multiple receivers detected"),
            Self::Unavailable(error) => write!(f, "Receiver scan unavailable: {error}"),
            Self::Connected { usb_revision, .. } => {
                write!(f, "Connected · USB revision 0x{usb_revision:04x}")
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct ReminderState {
    receiver: Receiver,
    confirmed: Option<PollingRate>,
    // The initial idle target appears in the panel without an unsolicited banner.
    transition: Option<PollingRate>,
    banner_attempted: bool,
}

impl ReminderState {
    pub fn update(&mut self, receiver: Receiver, game_active: bool) {
        if self.receiver != receiver {
            self.confirmed = None;
        }
        self.receiver = receiver;

        let target = target_rate(game_active);
        if self.target() != target {
            self.transition = Some(target);
            self.banner_attempted = false;
        }
    }

    pub fn receiver(&self) -> &Receiver {
        &self.receiver
    }

    pub fn confirmed(&self) -> Option<PollingRate> {
        self.confirmed
    }

    pub fn confirm(&mut self, rate: Option<PollingRate>) {
        if self.receiver.is_connected() {
            self.confirmed = rate;
        }
    }

    pub fn target(&self) -> PollingRate {
        self.transition.unwrap_or(PollingRate::Hz125)
    }

    pub fn pending(&self) -> Option<PollingRate> {
        self.transition.filter(|rate| Some(*rate) != self.confirmed)
    }

    pub fn take_banner(&mut self, enabled: bool) -> Option<PollingRate> {
        if !enabled || !self.receiver.is_connected() || self.banner_attempted {
            return None;
        }
        let rate = self.pending()?;
        // A suppressed or timed-out banner leaves the reminder pending in the panel.
        self.banner_attempted = true;
        Some(rate)
    }
}

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct Scan {
    pub receiver: Receiver,
    pub games: Vec<(String, GameSource)>,
}

pub(crate) struct ScanWorker {
    pub updates: mpsc::Receiver<Scan>,
    stop: mpsc::Sender<()>,
    handle: Option<JoinHandle<()>>,
}

impl ScanWorker {
    pub fn start(ctx: egui::Context) -> Result<Self> {
        let (stop, stop_rx) = mpsc::channel();
        let (send, updates) = mpsc::channel();
        let handle = thread::Builder::new()
            .name("orpheus-zowie-monitor".into())
            .spawn(move || {
                let mut detector = GameDetector::new();
                let mut games = BTreeMap::new();
                let mut api = None;
                let mut previous = None;
                loop {
                    track_games(&mut games, detector.foreground_game());
                    let scan = Scan {
                        receiver: scan_receiver(&mut api)
                            .unwrap_or_else(|err| Receiver::Unavailable(err.to_string())),
                        games: games.values().map(game_description).collect(),
                    };
                    if previous.as_ref() != Some(&scan) {
                        if send.send(scan.clone()).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                        previous = Some(scan);
                    }
                    if stop_rx.recv_timeout(SCAN_INTERVAL) != Err(RecvTimeoutError::Timeout) {
                        break;
                    }
                }
            })
            .context("could not start the ZOWIE monitor")?;
        Ok(Self {
            updates,
            stop,
            handle: Some(handle),
        })
    }
}

impl Drop for ScanWorker {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn track_games(games: &mut BTreeMap<u32, ForegroundGame>, foreground: Option<ForegroundGame>) {
    games.retain(|_, game| game.process.is_running());
    if let Some(game) = foreground.filter(|game| game.process.is_running()) {
        games.entry(game.process.pid).or_insert(game);
    }
}

fn game_description(game: &ForegroundGame) -> (String, GameSource) {
    let name = game.executable.file_name().unwrap_or_default();
    (name.to_string_lossy().into_owned(), game.source)
}

fn scan_receiver(api: &mut Option<HidApi>) -> hidapi::HidResult<Receiver> {
    let api = match api {
        Some(api) => {
            api.reset_devices()?;
            api.add_devices(VENDOR_ID, RECEIVER_PID)?;
            api
        }
        None => api.insert(HidApi::new()?),
    };
    Ok(detect_receiver(api))
}

fn detect_receiver(api: &HidApi) -> Receiver {
    let mut receivers = api.device_list().filter(|device| {
        device.vendor_id() == VENDOR_ID
            && device.product_id() == RECEIVER_PID
            && matches!(device.bus_type(), BusType::Usb)
            && device.interface_number() == CONTROL_INTERFACE
            && device.usage_page() == CONTROL_USAGE_PAGE
            && device.usage() == CONTROL_USAGE
    });
    let Some(receiver) = receivers.next() else {
        return Receiver::Missing;
    };
    if receivers.any(|other| other.path() != receiver.path()) {
        return Receiver::Multiple;
    }
    Receiver::Connected {
        path: receiver.path().to_owned(),
        usb_revision: receiver.release_number(),
    }
}

fn target_rate(game_active: bool) -> PollingRate {
    if game_active {
        PollingRate::Hz1000
    } else {
        PollingRate::Hz125
    }
}

pub fn print_status() -> Result<()> {
    let game = GameDetector::new().foreground_game();
    let receiver = scan_receiver(&mut None).context("could not enumerate HID devices")?;
    let rate = target_rate(game.is_some());
    match game {
        Some(game) => {
            let (name, source) = game_description(&game);
            println!("Foreground game: {name} ({source}); suggested {rate}");
        }
        None => println!("No recognized game in the foreground; suggested {rate}"),
    }
    println!("ZOWIE ER-80 04a5:8006: {receiver}. Configured rate: unknown.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_detection::{GameProcess, GameSource};
    use std::{
        os::windows::process::CommandExt,
        path::PathBuf,
        process::{Child, Command, Stdio},
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    #[test]
    fn game_session_survives_focus_changes_until_the_last_detected_game_exits() {
        fn test_process() -> Child {
            Command::new("cmd.exe")
                .args(["/D", "/C", "set /p ORPHEUS_TEST="])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        }

        fn detected(child: &Child) -> ForegroundGame {
            ForegroundGame {
                executable: PathBuf::from("test-game.exe"),
                source: GameSource::GameBar,
                process: GameProcess::open(child.id()).unwrap(),
            }
        }

        let mut first = test_process();
        let mut second = test_process();
        let mut games = BTreeMap::new();
        let mut state = ReminderState::default();
        state.update(connected("receiver"), false);
        assert_eq!(state.target(), PollingRate::Hz125);
        assert_eq!(state.take_banner(true), None);
        track_games(&mut games, Some(detected(&first)));
        state.update(connected("receiver"), !games.is_empty());
        assert_eq!(state.take_banner(true), Some(PollingRate::Hz1000));
        track_games(&mut games, None);
        assert_eq!(games.len(), 1);
        state.update(connected("receiver"), !games.is_empty());
        assert_eq!(state.take_banner(true), None);
        track_games(&mut games, Some(detected(&first)));
        assert_eq!(games.len(), 1);
        track_games(&mut games, Some(detected(&second)));
        assert_eq!(games.len(), 2);

        first.kill().unwrap();
        first.wait().unwrap();
        track_games(&mut games, None);
        state.update(connected("receiver"), !games.is_empty());
        assert_eq!(state.target(), PollingRate::Hz1000);
        assert_eq!(state.take_banner(true), None);
        second.kill().unwrap();
        second.wait().unwrap();
        track_games(&mut games, None);
        state.update(connected("receiver"), !games.is_empty());
        assert_eq!(state.take_banner(true), Some(PollingRate::Hz125));
    }

    fn connected(path: &str) -> Receiver {
        Receiver::Connected {
            path: CString::new(path).unwrap(),
            usb_revision: 0x0101,
        }
    }

    #[test]
    fn only_a_matching_confirmation_suppresses_each_target() {
        let mut state = ReminderState::default();
        state.update(connected("receiver"), false);
        state.confirm(Some(PollingRate::Hz1000));
        state.update(connected("receiver"), true);
        assert_eq!(state.pending(), None);
        assert_eq!(state.take_banner(true), None);

        state.confirm(Some(PollingRate::Hz125));
        assert_eq!(state.take_banner(true), Some(PollingRate::Hz1000));
        state.update(connected("receiver"), false);
        assert_eq!(state.pending(), None);
        assert_eq!(state.take_banner(true), None);

        state.confirm(None);
        assert_eq!(state.pending(), Some(PollingRate::Hz125));
        assert_eq!(state.take_banner(true), Some(PollingRate::Hz125));
    }

    #[test]
    fn attempting_a_banner_does_not_confirm_or_remove_the_pending_reminder() {
        let mut state = ReminderState::default();
        state.update(connected("receiver"), true);
        assert_eq!(state.take_banner(false), None);
        assert_eq!(state.take_banner(true), Some(PollingRate::Hz1000));
        assert_eq!(state.take_banner(true), None);
        assert_eq!(state.confirmed(), None);
        assert_eq!(state.pending(), Some(PollingRate::Hz1000));
        state.confirm(Some(PollingRate::Hz1000));
        assert_eq!(state.pending(), None);
        state.update(connected("receiver"), false);
        assert_eq!(state.take_banner(true), Some(PollingRate::Hz125));
    }

    #[test]
    fn confirmation_requires_a_unique_receiver_and_expires_when_its_identity_is_lost() {
        for unavailable in [
            Receiver::Missing,
            Receiver::Multiple,
            Receiver::Unavailable("scan failed".into()),
            connected("replacement"),
        ] {
            let mut state = ReminderState::default();
            state.update(connected("receiver"), true);
            state.confirm(Some(PollingRate::Hz1000));
            state.update(unavailable.clone(), true);
            assert_eq!(state.confirmed(), None);
            if !unavailable.is_connected() {
                state.confirm(Some(PollingRate::Hz1000));
                assert_eq!(state.confirmed(), None);
                assert_eq!(state.take_banner(true), None);
            }
            state.update(connected("receiver"), true);
            assert_eq!(state.take_banner(true), Some(PollingRate::Hz1000));
        }
    }

    #[test]
    fn reconnecting_offers_only_the_latest_target() {
        let mut state = ReminderState::default();
        state.update(Receiver::Missing, true);
        assert_eq!(state.pending(), Some(PollingRate::Hz1000));
        assert_eq!(state.take_banner(true), None);
        state.update(Receiver::Missing, false);
        state.update(connected("receiver"), false);
        assert_eq!(state.take_banner(true), Some(PollingRate::Hz125));
    }
}
