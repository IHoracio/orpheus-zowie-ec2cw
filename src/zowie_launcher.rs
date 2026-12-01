#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::{env, os::windows::process::CommandExt, process::Command, ptr::null_mut};

    use windows_sys::{
        Win32::{
            System::Threading::CREATE_NO_WINDOW,
            UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
        },
        w,
    };

    // Keep the CLI executable attached to a console when run normally. The installed shortcut
    // and sign-in entry use this small GUI-subsystem launcher so no console is created.
    let launch = || {
        let exe = env::current_exe()?.with_file_name("orpheus.exe");
        Command::new(exe)
            .arg("watch-zowie")
            .args(env::args_os().skip(1))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    };
    match launch() {
        Ok(_) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            let message: Vec<u16> = format!("Could not start the installed ZOWIE monitor: {err}")
                .encode_utf16()
                .chain([0])
                .collect();
            unsafe {
                MessageBoxW(
                    null_mut(),
                    message.as_ptr(),
                    w!("Orpheus ZOWIE"),
                    MB_OK | MB_ICONERROR,
                );
            }
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("The ZOWIE reminder panel is available on Windows.");
    std::process::ExitCode::FAILURE
}
