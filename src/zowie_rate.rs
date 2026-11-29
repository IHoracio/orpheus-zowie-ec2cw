use std::{
    io,
    mem::size_of,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use windows_sys::{
    Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{COLOR_WINDOW, GetSysColorBrush},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::{
                GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, HRAWINPUT,
                MOUSE_MOVE_ABSOLUTE, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER,
                RID_INPUT, RIDEV_DEVNOTIFY, RIDI_DEVICENAME, RIM_TYPEMOUSE,
                RegisterRawInputDevices,
            },
            WindowsAndMessaging::{
                CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                GIDC_REMOVAL, GetForegroundWindow, GetMessageW, IDC_ARROW, LoadCursorW, MSG,
                PostMessageW, PostQuitMessage, RIM_INPUT, RegisterClassW, SW_SHOWNOACTIVATE,
                SetTimer, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_INPUT,
                WM_INPUT_DEVICE_CHANGE, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_SYSMENU, WS_VISIBLE,
            },
        },
    },
    w,
};

use crate::zowie_watch::{RECEIVER_PID, VENDOR_ID, WIRED_PID};

const START_TIMEOUT: Duration = Duration::from_secs(30);
const SAMPLE_DURATION: Duration = Duration::from_secs(5);
const MIN_MOTION_REPORTS: usize = 200;
const WM_PROBE_DEACTIVATED: u32 = WM_APP + 1;

#[derive(Serialize)]
pub struct Measurement {
    pub vid: u16,
    pub pid: u16,
    pub motion_reports: usize,
    pub median_interval_ms: f64,
    pub estimated_motion_hz: f64,
}

pub fn measure(wired: bool) -> Result<Measurement> {
    let pid = if wired { WIRED_PID } else { RECEIVER_PID };
    let mouse = find_mouse(pid)?;
    let window = ProbeWindow::open()?;
    let registration = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 2,
        dwFlags: RIDEV_DEVNOTIFY, // Track removal without requesting background input.
        hwndTarget: window.0,
    };
    if unsafe { RegisterRawInputDevices(&registration, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0
    {
        return Err(io::Error::last_os_error()).context("could not register mouse Raw Input");
    }

    let reports = window.capture_motion(mouse)?;
    summarize(pid, &reports)
}

fn find_mouse(pid: u16) -> Result<HANDLE> {
    let expected = format!("vid_{VENDOR_ID:04x}&pid_{pid:04x}");
    let devices = raw_input_devices()?;
    let mut matches = devices
        .iter()
        .filter(|device| device.dwType == RIM_TYPEMOUSE)
        .map(|device| device.hDevice)
        .filter(|&handle| {
            device_name(handle).is_some_and(|name| {
                let name = name.to_ascii_lowercase();
                name.split('#')
                    .nth(1)
                    .and_then(|collection| collection.strip_prefix(&expected))
                    .is_some_and(|interface| {
                        interface == "&mi_00" || interface.starts_with("&mi_00&col")
                    })
            })
        });
    let mouse = matches.next().with_context(|| {
        format!("no ZOWIE EC-CW mouse collection {VENDOR_ID:04x}:{pid:04x} found")
    })?;
    ensure!(
        matches.next().is_none(),
        "multiple ZOWIE EC-CW mouse collections {VENDOR_ID:04x}:{pid:04x} found; connect only the device to measure"
    );
    Ok(mouse)
}

fn raw_input_devices() -> Result<Vec<RAWINPUTDEVICELIST>> {
    let item_size = size_of::<RAWINPUTDEVICELIST>() as u32;
    for _ in 0..3 {
        let mut count = 0;
        if unsafe { GetRawInputDeviceList(null_mut(), &mut count, item_size) } == u32::MAX {
            return Err(io::Error::last_os_error()).context("could not count Raw Input devices");
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut devices = vec![RAWINPUTDEVICELIST::default(); count as usize];
        let read = unsafe { GetRawInputDeviceList(devices.as_mut_ptr(), &mut count, item_size) };
        if read != u32::MAX {
            devices.truncate(read as usize);
            return Ok(devices);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
            return Err(error).context("could not list Raw Input devices");
        }
    }
    bail!("Raw Input device list kept growing during enumeration")
}

fn device_name(handle: HANDLE) -> Option<String> {
    let mut chars = 0;
    let result = unsafe { GetRawInputDeviceInfoW(handle, RIDI_DEVICENAME, null_mut(), &mut chars) };
    if result == u32::MAX || chars == 0 {
        return None;
    }
    let mut name = vec![0u16; chars as usize];
    let read = unsafe {
        GetRawInputDeviceInfoW(
            handle,
            RIDI_DEVICENAME,
            name.as_mut_ptr().cast(),
            &mut chars,
        )
    };
    if read == u32::MAX {
        return None;
    }
    let name = name.split(|&c| c == 0).next().unwrap_or_default();
    String::from_utf16(name).ok()
}

struct ProbeWindow(HWND);

impl ProbeWindow {
    fn open() -> Result<Self> {
        let module = unsafe { GetModuleHandleW(null()) };
        let class = WNDCLASSW {
            lpfnWndProc: Some(probe_window_proc),
            hInstance: module,
            hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
            hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
            lpszClassName: w!("OrpheusZowieRateProbe"),
            ..WNDCLASSW::default()
        };
        if unsafe { RegisterClassW(&class) } == 0 {
            return Err(io::Error::last_os_error())
                .context("could not register the measurement window");
        }
        let handle = unsafe {
            CreateWindowExW(
                0,
                class.lpszClassName,
                w!("Orpheus - ZOWIE motion report rate"),
                WS_CAPTION | WS_SYSMENU,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                550,
                140,
                null_mut(),
                null_mut(),
                module,
                null(),
            )
        };
        if handle.is_null() {
            return Err(io::Error::last_os_error())
                .context("could not create the measurement window");
        }
        let window = Self(handle);
        let label = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                w!(
                    "Click this window, then move the ZOWIE steadily for five seconds.\r\nKeep the window focused until it closes."
                ),
                WS_CHILD | WS_VISIBLE,
                16,
                16,
                500,
                64,
                window.0,
                null_mut(),
                module,
                null(),
            )
        };
        if label.is_null() {
            return Err(io::Error::last_os_error())
                .context("could not show measurement instructions");
        }
        Ok(window)
    }

    fn capture_motion(&self, mouse: HANDLE) -> Result<Vec<Instant>> {
        // Wake the message loop during quiet periods so an idle mouse cannot stall the probe.
        if unsafe { SetTimer(self.0, 1, 100, None) } == 0 {
            return Err(io::Error::last_os_error())
                .context("could not start the measurement timer");
        }
        unsafe { ShowWindow(self.0, SW_SHOWNOACTIVATE) };
        let ready = Instant::now();
        let mut reports: Vec<Instant> = Vec::new();
        let mut message = MSG::default();
        loop {
            match unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } {
                -1 => {
                    return Err(io::Error::last_os_error())
                        .context("could not receive window messages");
                }
                0 => bail!("measurement canceled"),
                _ => {}
            }
            if message.hwnd == self.0 && message.message == WM_CLOSE {
                bail!("measurement canceled");
            }
            if message.hwnd == self.0
                && message.message == WM_INPUT_DEVICE_CHANGE
                && message.wParam == GIDC_REMOVAL as usize
                && message.lParam as HANDLE == mouse
            {
                bail!("the selected ZOWIE disconnected");
            }
            if !reports.is_empty()
                && message.hwnd == self.0
                && message.message == WM_PROBE_DEACTIVATED
            {
                bail!("measurement lost focus; keep the window focused for the entire sample");
            }

            let now = Instant::now();
            let complete = reports
                .first()
                .is_some_and(|&first| now.duration_since(first) >= SAMPLE_DURATION);
            let motion = if !complete
                && message.hwnd == self.0
                && message.message == WM_INPUT
                && message.wParam == RIM_INPUT as usize
                && unsafe { GetForegroundWindow() } == self.0
            {
                is_motion_report(message.lParam as HRAWINPUT, mouse)
            } else {
                Ok(false)
            };
            // DefWindowProcW must receive foreground WM_INPUT messages to release their data.
            unsafe { DispatchMessageW(&message) };
            if complete {
                ensure!(
                    unsafe { GetForegroundWindow() } == self.0,
                    "measurement lost focus; keep the window focused for the entire sample"
                );
                return Ok(reports);
            }
            if motion? {
                reports.push(now);
            } else if reports.is_empty() && now.duration_since(ready) >= START_TIMEOUT {
                bail!("no ZOWIE motion received; focus the window and move the selected mouse");
            }
        }
    }
}

impl Drop for ProbeWindow {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

unsafe extern "system" fn probe_window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_CLOSE {
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    if message == WM_ACTIVATE && wparam & 0xffff == WA_INACTIVE as usize {
        unsafe { PostMessageW(window, WM_PROBE_DEACTIVATED, 0, 0) };
    }
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

fn is_motion_report(input: HRAWINPUT, device: HANDLE) -> Result<bool> {
    let mut data = RAWINPUT::default();
    let mut bytes = size_of::<RAWINPUT>() as u32;
    let read = unsafe {
        GetRawInputData(
            input,
            RID_INPUT,
            (&mut data as *mut RAWINPUT).cast(),
            &mut bytes,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX {
        return Err(io::Error::last_os_error()).context("could not read the Raw Input message");
    }
    if read != size_of::<RAWINPUT>() as u32
        || data.header.dwType != RIM_TYPEMOUSE
        || data.header.hDevice != device
    {
        return Ok(false);
    }
    let mouse = unsafe { data.data.mouse };
    Ok(mouse.usFlags & MOUSE_MOVE_ABSOLUTE == 0 && (mouse.lLastX != 0 || mouse.lLastY != 0))
}

fn summarize(pid: u16, reports: &[Instant]) -> Result<Measurement> {
    ensure!(
        reports.len() >= MIN_MOTION_REPORTS,
        "only {} ZOWIE motion reports received; move continuously throughout the sample",
        reports.len()
    );
    let mut intervals: Vec<_> = reports.windows(2).map(|pair| pair[1] - pair[0]).collect();
    intervals.sort_unstable();
    let middle = intervals.len() / 2;
    let median_seconds = (intervals[middle].as_secs_f64()
        + intervals[(intervals.len() - 1) / 2].as_secs_f64())
        / 2.0;
    ensure!(
        median_seconds > 0.0,
        "motion report timing was too coarse to estimate a rate"
    );
    Ok(Measurement {
        vid: VENDOR_ID,
        pid,
        motion_reports: reports.len(),
        median_interval_ms: median_seconds * 1000.0,
        estimated_motion_hz: median_seconds.recip(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_both_modes_with_a_gap_in_motion() {
        let start = Instant::now();
        for (interval_ms, expected_hz) in [(8, 125.0), (1, 1000.0)] {
            let reports: Vec<_> = (0..400)
                .map(|i| {
                    let gap_ms = if i >= 200 { 600 } else { 0 };
                    start + Duration::from_millis(i * interval_ms + gap_ms)
                })
                .collect();
            let result = summarize(RECEIVER_PID, &reports).unwrap();
            assert_eq!(result.motion_reports, 400);
            assert!((result.estimated_motion_hz - expected_hz).abs() < 0.01);
        }
        assert!(summarize(RECEIVER_PID, &[start]).is_err());
    }
}
