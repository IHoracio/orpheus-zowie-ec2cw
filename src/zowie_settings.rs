use anyhow::{Context, Result, ensure};
use windows_registry::CURRENT_USER;

const SETTINGS_KEY: &str = r"Software\Orpheus\Zowie";
const REMINDERS_VALUE: &str = "RemindersEnabled";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Orpheus ZOWIE";
const FILE_NOT_FOUND: u32 = 0x80070002;

pub(crate) fn reminders_enabled() -> Result<bool> {
    let read = || CURRENT_USER.open(SETTINGS_KEY)?.get_u32(REMINDERS_VALUE);
    match read() {
        Ok(value) => Ok(value != 0),
        Err(err) if err.code().0 as u32 == FILE_NOT_FOUND => Ok(true),
        Err(err) => Err(err).context("could not read the reminder preference"),
    }
}

pub(crate) fn set_reminders_enabled(enabled: bool) -> Result<()> {
    CURRENT_USER
        .create(SETTINGS_KEY)?
        .set_u32(REMINDERS_VALUE, u32::from(enabled))
        .context("could not save the reminder preference")
}

pub(crate) fn startup_enabled() -> Result<bool> {
    let read = || CURRENT_USER.open(RUN_KEY)?.get_string(RUN_VALUE);
    match read() {
        Ok(_) => Ok(true),
        Err(err) if err.code().0 as u32 == FILE_NOT_FOUND => Ok(false),
        Err(err) => Err(err).context("could not read the Windows sign-in entry"),
    }
}

pub(crate) fn set_startup(enabled: bool) -> Result<()> {
    if enabled {
        let directory = dirs::data_local_dir()
            .context("local application directory unavailable")?
            .join(r"Programs\Orpheus");
        let installed_exe = directory.join("orpheus.exe");
        let launcher = directory.join("orpheus-zowie.exe");
        ensure!(
            launcher.is_file()
                && installed_exe.is_file()
                && std::env::current_exe()?.canonicalize()? == installed_exe.canonicalize()?,
            "open the installed ZOWIE monitor to enable Windows sign-in startup"
        );
        let launcher = launcher
            .to_str()
            .context("invalid installed launcher path")?;
        let command = format!("\"{launcher}\" --background");
        ensure!(
            command.encode_utf16().count() <= 260,
            "the installed launcher path is too long for Windows sign-in startup"
        );
        CURRENT_USER
            .create(RUN_KEY)?
            .set_string(RUN_VALUE, command)
            .context("could not register the ZOWIE monitor for Windows sign-in")?;
    } else if let Err(err) = CURRENT_USER.create(RUN_KEY)?.remove_value(RUN_VALUE)
        && err.code().0 as u32 != FILE_NOT_FOUND
    {
        return Err(err).context("could not remove the ZOWIE Windows sign-in entry");
    }
    Ok(())
}
