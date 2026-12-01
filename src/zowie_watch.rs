use std::{
    collections::HashMap,
    ffi::CString,
    ptr::null,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use hidapi::{BusType, HidApi};
use orpheus::devices::PollingRate;
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE},
        System::{
            Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler},
            Threading::CreateMutexW,
        },
    },
    w,
};

use crate::game_detection::{ForegroundGame, GameDetector};
use crate::zowie_notification::NotificationArea;

pub(crate) const VENDOR_ID: u16 = 0x04a5;
pub(crate) const RECEIVER_PID: u16 = 0x8006;
pub(crate) const WIRED_PID: u16 = 0x8005;
const CONTROL_INTERFACE: i32 = 1;
const CONTROL_USAGE_PAGE: u16 = 0x00ff;
const CONTROL_USAGE: u16 = 0x0001;
const SCAN_INTERVAL: Duration = Duration::from_secs(1);
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Eq, PartialEq)]
enum Receiver {
    Missing,
    Multiple,
    Connected { path: CString, usb_revision: u16 },
}

pub(crate) fn run(once: bool) -> Result<()> {
    let mut detector = GameDetector::new();
    let mut api = HidApi::new().context("could not initialize HID")?;
    if once {
        let game = detector.foreground_game();
        show_target(
            game.as_ref(),
            target_rate(game.is_some()),
            &detect_receiver(&api),
        );
        return Ok(());
    }

    let _session = WatcherSession::acquire()?;
    let notifications = match NotificationArea::new() {
        Ok(area) => Some(area),
        Err(error) => {
            eprintln!("Windows notifications unavailable; reminders will appear here: {error:#}");
            None
        }
    };
    let mut games = HashMap::new();
    let mut last_state = None;
    let mut last_reminder = PollingRate::Hz125;

    while !STOP_REQUESTED.load(Ordering::Relaxed) {
        track_games(&mut games, detector.foreground_game());
        let rate = target_rate(!games.is_empty());
        let state = (rate, detect_receiver(&api));
        if last_state.as_ref() != Some(&state) {
            show_target(games.values().next(), rate, &state.1);
        }
        if matches!(state.1, Receiver::Connected { .. }) && last_reminder != rate {
            show_reminder(notifications.as_ref(), rate);
            last_reminder = rate;
        }
        last_state = Some(state);
        if let Some(area) = &notifications {
            area.dispatch_messages();
        }
        thread::sleep(SCAN_INTERVAL);
        api.refresh_devices()
            .context("could not refresh HID devices")?;
    }
    Ok(())
}

fn track_games(games: &mut HashMap<u32, ForegroundGame>, foreground: Option<ForegroundGame>) {
    games.retain(|_, game| game.process.is_running());
    if let Some(game) = foreground.filter(|game| game.process.is_running()) {
        games.entry(game.process.pid).or_insert(game);
    }
}

fn show_reminder(notifications: Option<&NotificationArea>, rate: PollingRate) {
    let event = if rate == PollingRate::Hz1000 {
        "Game detected."
    } else {
        "The last detected game closed."
    };
    let title = format!("Orpheus: set {rate}");
    let message = format!(
        "{event} Use the polling-rate button underneath your ZOWIE EC2-CW to select {rate}."
    );
    println!("{message}");
    if let Some(area) = notifications
        && let Err(error) = area.show(&title, &message)
    {
        eprintln!("Could not display the Windows reminder: {error:#}");
    }
}

struct WatcherSession {
    mutex: HANDLE,
    console_handler: bool,
}

impl WatcherSession {
    fn acquire() -> Result<Self> {
        let mutex = unsafe { CreateMutexW(null(), 0, w!("Local\\Orpheus.WatchZowie")) };
        let last_error = unsafe { GetLastError() };
        ensure!(!mutex.is_null(), "could not create the ZOWIE watcher mutex");
        let mut session = Self {
            mutex,
            console_handler: false,
        };
        ensure!(
            last_error != ERROR_ALREADY_EXISTS,
            "the ZOWIE reminder watcher is already running"
        );
        session.console_handler = unsafe { SetConsoleCtrlHandler(Some(stop_watcher), 1) } != 0;
        Ok(session)
    }
}

impl Drop for WatcherSession {
    fn drop(&mut self) {
        if self.console_handler {
            unsafe { SetConsoleCtrlHandler(Some(stop_watcher), 0) };
        }
        unsafe { CloseHandle(self.mutex) };
    }
}

unsafe extern "system" fn stop_watcher(event: u32) -> i32 {
    if matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
        STOP_REQUESTED.store(true, Ordering::Relaxed);
        1
    } else {
        0
    }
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

fn show_target(game: Option<&ForegroundGame>, rate: PollingRate, receiver: &Receiver) {
    match game {
        Some(game) => println!(
            "Detected game: {} ({}); target {rate}",
            game.executable
                .file_name()
                .unwrap_or_default()
                .to_string_lossy(),
            game.source,
        ),
        None => println!("No detected game; target {rate}"),
    }
    match receiver {
        Receiver::Missing => {
            println!("ZOWIE receiver control interface 04a5:8006 not found; target pending")
        }
        Receiver::Multiple => println!("Multiple ZOWIE receivers 04a5:8006 found; target pending"),
        Receiver::Connected { usb_revision, .. } => println!(
            "ZOWIE receiver 04a5:8006 (USB revision 0x{usb_revision:04x}); manual rate change"
        ),
    }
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
        let mut games = HashMap::new();
        assert_eq!(target_rate(!games.is_empty()), PollingRate::Hz125);
        track_games(&mut games, Some(detected(&first)));
        assert_eq!(target_rate(!games.is_empty()), PollingRate::Hz1000);
        track_games(&mut games, None);
        assert_eq!(games.len(), 1);
        track_games(&mut games, Some(detected(&first)));
        assert_eq!(games.len(), 1);
        track_games(&mut games, Some(detected(&second)));
        assert_eq!(games.len(), 2);

        first.kill().unwrap();
        first.wait().unwrap();
        track_games(&mut games, None);
        assert_eq!(target_rate(!games.is_empty()), PollingRate::Hz1000);
        second.kill().unwrap();
        second.wait().unwrap();
        track_games(&mut games, None);
        assert_eq!(target_rate(!games.is_empty()), PollingRate::Hz125);
    }
}
