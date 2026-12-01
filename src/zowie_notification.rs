use std::{
    io,
    ptr::{null, null_mut},
};

use anyhow::{Context, Result};
use eframe::egui::Color32;
use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_CLASS_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM,
        },
        Graphics::Gdi::{
            BeginPaint, CLEARTYPE_QUALITY, CreateFontIndirectW, CreateRoundRectRgn,
            CreateSolidBrush, DRAW_TEXT_FORMAT, DT_NOPREFIX, DT_WORDBREAK, DeleteObject, DrawTextW,
            EndPaint, FW_NORMAL, FW_SEMIBOLD, FillRect, GetMonitorInfoW, HDC, LOGFONTW,
            MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, PAINTSTRUCT, SelectObject,
            SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState},
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
                GetForegroundWindow, GetWindowLongPtrW, HWND_TOPMOST, KillTimer, LWA_ALPHA,
                MA_NOACTIVATE, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW,
                SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
                WM_MOUSEACTIVATE, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::PCWSTR,
    w,
};

use crate::{
    devices::PollingRate,
    gui::{ACCENT, BORDER, MUTED, SURFACE_RAISED, TEXT},
};

const DISMISS_TIMER: usize = 1;
const BANNER_DURATION_MS: u32 = 6_000;

pub(crate) struct ReminderWindow(HWND);

impl ReminderWindow {
    pub fn show(rate: PollingRate) -> Result<Option<Self>> {
        let mut state = 0;
        if unsafe { SHQueryUserNotificationState(&mut state) } < 0
            || state != QUNS_ACCEPTS_NOTIFICATIONS
        {
            return Ok(None);
        }

        let foreground = unsafe { GetForegroundWindow() };
        let monitor = unsafe { MonitorFromWindow(foreground, MONITOR_DEFAULTTOPRIMARY) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return Err(io::Error::last_os_error())
                .context("could not locate the reminder display");
        }

        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: unsafe { GetModuleHandleW(null()) },
            lpszClassName: w!("OrpheusZowieReminder"),
            ..Default::default()
        };
        if unsafe { RegisterClassW(&class) } == 0
            && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS
        {
            return Err(io::Error::last_os_error())
                .context("could not register the reminder window");
        }
        let work = info.rcWork;
        let hwnd = unsafe {
            // Layered + transparent makes the window click-through even over another process.
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                class.lpszClassName,
                w!("Orpheus ZOWIE polling-rate reminder"),
                WS_POPUP,
                work.right - 1,
                work.bottom - 1,
                1,
                1,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error()).context("could not create the reminder window");
        }
        let window = Self(hwnd);
        let scale = window_scale(hwnd);
        let (width, height, margin) = (scale(340), scale(123), scale(16));
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, rate.hz() as isize);
            let corners = CreateRoundRectRgn(0, 0, width + 1, height + 1, scale(18), scale(18));
            if !corners.is_null() && SetWindowRgn(hwnd, corners, 0) == 0 {
                DeleteObject(corners);
            }
            if SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA) == 0
                || SetTimer(hwnd, DISMISS_TIMER, BANNER_DURATION_MS, None) == 0
                || SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    (work.right - width - margin).max(work.left),
                    (work.bottom - height - margin).max(work.top),
                    width,
                    height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                ) == 0
            {
                return Err(io::Error::last_os_error())
                    .context("could not show the reminder window");
            }
        }
        Ok(Some(window))
    }
}

impl Drop for ReminderWindow {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_PAINT => {
            paint(window);
            0
        }
        WM_TIMER if wparam == DISMISS_TIMER => {
            unsafe {
                KillTimer(window, DISMISS_TIMER);
                ShowWindow(window, SW_HIDE);
            }
            0
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

fn window_scale(window: HWND) -> impl Fn(i32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(window) };
    let dpi = if dpi == 0 { 96 } else { dpi as i32 };
    move |pixels| (pixels * dpi + 48) / 96
}

fn paint(window: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let dc = unsafe { BeginPaint(window, &mut paint) };
    let mut bounds = RECT::default();
    if !dc.is_null() && unsafe { GetClientRect(window, &mut bounds) } != 0 {
        let scale = window_scale(window);
        fill(dc, bounds, BORDER);
        fill(
            dc,
            RECT {
                left: scale(4),
                top: 1,
                right: bounds.right - 1,
                bottom: bounds.bottom - 1,
            },
            SURFACE_RAISED,
        );
        fill(
            dc,
            RECT {
                right: scale(4),
                ..bounds
            },
            ACCENT,
        );
        unsafe { SetBkMode(dc, TRANSPARENT as i32) };
        let (event, title) = if unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } == 1000 {
            (w!("ORPHEUS  /  GAME DETECTED"), w!("Select 1000 Hz"))
        } else {
            (w!("ORPHEUS  /  LAST GAME CLOSED"), w!("Select 125 Hz"))
        };
        let line = |top| RECT {
            left: scale(18),
            top: scale(top),
            right: bounds.right - scale(16),
            bottom: bounds.bottom - scale(10),
        };
        draw_text(dc, line(12), event, scale(11), FW_SEMIBOLD, ACCENT, 0);
        draw_text(dc, line(31), title, scale(23), FW_SEMIBOLD, TEXT, 0);
        draw_text(
            dc,
            line(65),
            w!("Use the polling-rate button underneath the mouse. Check the LED to confirm."),
            scale(14),
            FW_NORMAL,
            MUTED,
            DT_WORDBREAK,
        );
    }
    unsafe { EndPaint(window, &paint) };
}

fn fill(dc: HDC, rect: RECT, color: Color32) {
    unsafe {
        let brush = CreateSolidBrush(colorref(color));
        if !brush.is_null() {
            FillRect(dc, &rect, brush);
            DeleteObject(brush);
        }
    }
}

fn draw_text(
    dc: HDC,
    mut rect: RECT,
    text: PCWSTR,
    size: i32,
    weight: u32,
    color: Color32,
    format: DRAW_TEXT_FORMAT,
) {
    let mut font = LOGFONTW {
        lfHeight: -size,
        lfWeight: weight as i32,
        lfQuality: CLEARTYPE_QUALITY,
        ..Default::default()
    };
    for (unit, value) in font.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
        *unit = value;
    }
    unsafe {
        let font = CreateFontIndirectW(&font);
        let previous = if font.is_null() {
            null_mut()
        } else {
            SelectObject(dc, font)
        };
        SetTextColor(dc, colorref(color));
        DrawTextW(dc, text, -1, &mut rect, format | DT_NOPREFIX);
        if !previous.is_null() {
            SelectObject(dc, previous);
        }
        if !font.is_null() {
            DeleteObject(font);
        }
    }
}

fn colorref(color: Color32) -> u32 {
    u32::from_le_bytes([color.r(), color.g(), color.b(), 0])
}
