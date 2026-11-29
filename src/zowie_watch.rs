use std::{ffi::CString, thread, time::Duration};

use anyhow::{Context, Result};
use hidapi::{BusType, HidApi};
use orpheus::devices::PollingRate;

use crate::game_detection::{ForegroundGame, GameDetector};

pub(crate) const VENDOR_ID: u16 = 0x04a5;
pub(crate) const RECEIVER_PID: u16 = 0x8006;
pub(crate) const WIRED_PID: u16 = 0x8005;
const CONTROL_INTERFACE: i32 = 1;
const CONTROL_USAGE_PAGE: u16 = 0x00ff;
const CONTROL_USAGE: u16 = 0x0001;
const SCAN_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Eq, PartialEq)]
enum Receiver {
    Missing,
    Multiple,
    Connected { path: CString, usb_revision: u16 },
}

pub(crate) fn run(once: bool) -> Result<()> {
    let mut detector = GameDetector::new();
    let mut api = HidApi::new().context("could not initialize HID")?;
    let mut last = None;

    loop {
        let game = detector.foreground_game();
        let rate = target_rate(game.is_some());
        let state = (rate, detect_receiver(&api));
        if last.as_ref() != Some(&state) {
            show_target(game.as_ref(), rate, &state.1);
        }
        last = Some(state);
        if once {
            return Ok(());
        }
        thread::sleep(SCAN_INTERVAL);
        api.refresh_devices()
            .context("could not refresh HID devices")?;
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

fn target_rate(game_in_foreground: bool) -> PollingRate {
    if game_in_foreground {
        PollingRate::Hz1000
    } else {
        PollingRate::Hz125
    }
}

fn show_target(game: Option<&ForegroundGame>, rate: PollingRate, receiver: &Receiver) {
    match game {
        Some(game) => println!(
            "Foreground game: {} ({}); target {rate}",
            game.executable
                .file_name()
                .unwrap_or_default()
                .to_string_lossy(),
            game.source,
        ),
        None => println!("No recognized game in the foreground; target {rate}"),
    }
    match receiver {
        Receiver::Missing => {
            println!("ZOWIE receiver control interface 04a5:8006 not found; target pending")
        }
        Receiver::Multiple => println!("Multiple ZOWIE receivers 04a5:8006 found; target pending"),
        Receiver::Connected { usb_revision, .. } => println!(
            "ZOWIE receiver 04a5:8006 (USB revision 0x{usb_revision:04x}); \
             target pending: rate control unavailable"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_game_and_idle_targets_without_configured_rules() {
        let targets = [false, true, false].map(target_rate);
        assert_eq!(
            targets,
            [PollingRate::Hz125, PollingRate::Hz1000, PollingRate::Hz125]
        );
    }
}
