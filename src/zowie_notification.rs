use std::{
    io,
    ptr::{null, null_mut, without_provenance},
};

use anyhow::{Context, Result, ensure};
use windows_sys::{
    Win32::{
        Foundation::HWND,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, IDI_APPLICATION, LoadIconW, MSG,
                PM_REMOVE, PeekMessageW, WS_POPUP,
            },
        },
    },
    w,
};

pub(crate) struct NotificationArea {
    window: HWND,
    icon: NOTIFYICONDATAW,
}

impl NotificationArea {
    pub fn new() -> Result<Self> {
        let module = unsafe { GetModuleHandleW(null()) };
        let window = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                w!("Orpheus ZOWIE reminders"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                module,
                null(),
            )
        };
        if window.is_null() {
            return Err(io::Error::last_os_error()).context("could not create notification window");
        }
        // build.rs embeds the app icon as resource 1.
        let mut app_icon = unsafe { LoadIconW(module, without_provenance(1)) };
        if app_icon.is_null() {
            app_icon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
        }
        let mut icon = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP,
            hIcon: app_icon,
            ..NOTIFYICONDATAW::default()
        };
        copy_text(&mut icon.szTip, "Orpheus - ZOWIE polling-rate reminders");
        Ok(Self { window, icon })
    }

    pub fn show(&self, title: &str, message: &str) -> Result<()> {
        let mut notice = NOTIFYICONDATAW {
            cbSize: self.icon.cbSize,
            hWnd: self.window,
            uID: self.icon.uID,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..NOTIFYICONDATAW::default()
        };
        // Clear the previous reminder so a quick exit does not leave conflicting instructions.
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &notice) } == 0 {
            // Register on the first reminder or after Explorer restarts.
            ensure!(
                unsafe { Shell_NotifyIconW(NIM_ADD, &self.icon) } != 0,
                "Windows could not restore the notification icon"
            );
        }
        copy_text(&mut notice.szInfoTitle, title);
        copy_text(&mut notice.szInfo, message);
        ensure!(
            unsafe { Shell_NotifyIconW(NIM_MODIFY, &notice) } != 0,
            "Windows could not send the reminder"
        );
        Ok(())
    }

    pub fn dispatch_messages(&self) {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, self.window, 0, 0, PM_REMOVE) } != 0 {
            unsafe { DispatchMessageW(&message) };
        }
    }
}

impl Drop for NotificationArea {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.icon);
            DestroyWindow(self.window);
        }
    }
}

fn copy_text(buffer: &mut [u16], text: &str) {
    let limit = buffer.len() - 1;
    for (output, code_unit) in buffer[..limit].iter_mut().zip(text.encode_utf16()) {
        *output = code_unit;
    }
}
