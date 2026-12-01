use std::{
    collections::HashSet,
    env, fmt, fs,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::Deserialize;
use windows_registry::CURRENT_USER;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, RECT, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow},
    System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        QueryFullProcessImageNameW, WaitForSingleObject,
    },
    UI::{
        Shell::{QUNS_NOT_PRESENT, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState},
        WindowsAndMessaging::{GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId},
    },
};

const GAME_BAR_STORE: &str = r"System\GameConfigStore\Children";
const STEAM_KEY: &str = r"Software\Valve\Steam";
const EPIC_MANIFESTS: &str = r"Epic\EpicGamesLauncher\Data\Manifests";
const CATALOG_REFRESH: Duration = Duration::from_secs(15);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GameSource {
    GameBar,
    Steam,
    Epic,
    ExclusiveDirect3D,
}

impl fmt::Display for GameSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::GameBar => "Windows Game Bar",
            Self::Steam => "Steam",
            Self::Epic => "Epic Games",
            Self::ExclusiveDirect3D => "exclusive fullscreen Direct3D",
        })
    }
}

pub(crate) struct ForegroundGame {
    pub executable: PathBuf,
    pub source: GameSource,
    pub process: GameProcess,
}

pub(crate) struct GameProcess {
    pub pid: u32,
    handle: HANDLE,
}

impl GameProcess {
    pub fn open(pid: u32) -> Option<Self> {
        let mut handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if handle.is_null() {
            // Some games allow the query but not a synchronization handle.
            handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        }
        (!handle.is_null()).then(|| Self { pid, handle })
    }

    pub fn is_running(&self) -> bool {
        match unsafe { WaitForSingleObject(self.handle, 0) } {
            WAIT_OBJECT_0 => false,
            WAIT_TIMEOUT => true,
            _ => {
                let mut exit_code = 0;
                let queried = unsafe { GetExitCodeProcess(self.handle, &mut exit_code) } != 0;
                !queried || exit_code == STILL_ACTIVE as u32
            }
        }
    }

    fn executable(&self) -> Option<PathBuf> {
        let mut image = vec![0; 32_768];
        let mut chars = image.len() as u32;
        let read =
            unsafe { QueryFullProcessImageNameW(self.handle, 0, image.as_mut_ptr(), &mut chars) };
        if read == 0 {
            return None;
        }
        Some(PathBuf::from(std::ffi::OsString::from_wide(
            &image[..chars as usize],
        )))
    }
}

impl Drop for GameProcess {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

pub(crate) struct GameDetector {
    catalog: GameCatalog,
    last_refresh: Instant,
}

impl GameDetector {
    pub fn new() -> Self {
        Self {
            catalog: GameCatalog::load(),
            last_refresh: Instant::now(),
        }
    }

    pub fn foreground_game(&mut self) -> Option<ForegroundGame> {
        if self.last_refresh.elapsed() >= CATALOG_REFRESH {
            self.catalog = GameCatalog::load();
            self.last_refresh = Instant::now();
        }

        let window = unsafe { GetForegroundWindow() };
        let process = window_process(window)?;
        let executable = process.executable()?;
        let mut shell_state = 0;
        let shell_query_succeeded = unsafe { SHQueryUserNotificationState(&mut shell_state) } >= 0;
        if shell_query_succeeded && shell_state == QUNS_NOT_PRESENT {
            return None;
        }
        // The shell signal is global; require the foreground window to cover its monitor too.
        let exclusive_direct3d = shell_query_succeeded
            && shell_state == QUNS_RUNNING_D3D_FULL_SCREEN
            && covers_monitor(window);
        let source = self
            .catalog
            .source(&executable, steam_running_app(), exclusive_direct3d)?;

        // Discard this sample if focus changed while we looked up the process.
        (unsafe { GetForegroundWindow() } == window).then_some(ForegroundGame {
            executable,
            source,
            process,
        })
    }
}

#[derive(Default)]
struct GameCatalog {
    game_bar: HashSet<PathBuf>,
    epic: Vec<PathBuf>,
}

impl GameCatalog {
    fn load() -> Self {
        let game_bar = game_bar_executables().unwrap_or_default();
        let epic = env::var_os("ProgramData")
            .map(|root| load_epic_installations(&PathBuf::from(root).join(EPIC_MANIFESTS)))
            .unwrap_or_default();
        Self { game_bar, epic }
    }

    fn source(
        &self,
        executable: &Path,
        steam_app_id: Option<u32>,
        exclusive_direct3d: bool,
    ) -> Option<GameSource> {
        let path = comparable_path(executable);
        if self.game_bar.contains(&path) {
            return Some(GameSource::GameBar);
        }
        if let Some(app_id) = steam_app_id
            && steam_game(executable, app_id)
        {
            return Some(GameSource::Steam);
        }
        if self.epic.iter().any(|install| path.starts_with(install)) {
            return Some(GameSource::Epic);
        }
        exclusive_direct3d.then_some(GameSource::ExclusiveDirect3D)
    }
}

fn window_process(window: HWND) -> Option<GameProcess> {
    if window.is_null() {
        return None;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    if pid == 0 {
        return None;
    }
    GameProcess::open(pid)
}

fn covers_monitor(window: HWND) -> bool {
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) };
    if monitor.is_null() {
        return false;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    let mut bounds = RECT::default();
    let has_bounds = unsafe {
        GetMonitorInfoW(monitor, &mut info) != 0 && GetWindowRect(window, &mut bounds) != 0
    };
    has_bounds
        && bounds.left <= info.rcMonitor.left
        && bounds.top <= info.rcMonitor.top
        && bounds.right >= info.rcMonitor.right
        && bounds.bottom >= info.rcMonitor.bottom
}

fn game_bar_executables() -> Option<HashSet<PathBuf>> {
    let store = CURRENT_USER.open(GAME_BAR_STORE).ok()?;
    let images = store
        .keys()
        .ok()?
        .filter_map(|key| store.open(key).ok()?.get_string("MatchedExeFullPath").ok())
        .map(|image| PathBuf::from(image.trim().trim_matches('"')))
        .filter(|image| image.is_absolute())
        .map(|image| comparable_path(&image))
        .collect();
    Some(images)
}

fn steam_running_app() -> Option<u32> {
    CURRENT_USER
        .open(STEAM_KEY)
        .ok()?
        .get_u32("RunningAppID")
        .ok()
        .filter(|&id| id != 0)
}

fn steam_game(executable: &Path, app_id: u32) -> bool {
    let Some((library, game_folder)) = steam_game_folder(executable) else {
        return false;
    };
    let manifest = library.join(format!("appmanifest_{app_id}.acf"));
    let Ok(data) = fs::read_to_string(manifest) else {
        return false;
    };
    steam_install_dir(&data).is_some_and(|folder| folder.eq_ignore_ascii_case(game_folder))
}

fn steam_game_folder(executable: &Path) -> Option<(&Path, &str)> {
    executable.parent()?.ancestors().find_map(|game_folder| {
        let common = game_folder.parent()?;
        let steamapps = common.parent()?;
        if !common.file_name()?.to_str()?.eq_ignore_ascii_case("common")
            || !steamapps
                .file_name()?
                .to_str()?
                .eq_ignore_ascii_case("steamapps")
        {
            return None;
        }
        Some((steamapps, game_folder.file_name()?.to_str()?))
    })
}

fn steam_install_dir(manifest: &str) -> Option<&str> {
    manifest.lines().find_map(|line| {
        line.trim_start()
            .strip_prefix("\"installdir\"")?
            .trim_start()
            .strip_prefix('"')?
            .split_once('"')
            .map(|(directory, _)| directory)
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicManifest {
    install_location: PathBuf,
    launch_executable: String,
    app_name: String,
    #[serde(default, rename = "bIsIncompleteInstall")]
    incomplete: bool,
}

fn load_epic_installations(manifests: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(manifests) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()?.to_str()?.eq_ignore_ascii_case("item")).then_some(path)
        })
        .filter_map(|path| {
            let data = fs::read(path).ok()?;
            let manifest: EpicManifest = serde_json::from_slice(&data).ok()?;
            if manifest.incomplete
                || manifest.app_name.starts_with("UE_")
                || !manifest.install_location.is_absolute()
                || manifest.install_location.parent().is_none()
                || manifest.launch_executable.trim().is_empty()
            {
                return None;
            }
            Some(comparable_path(&manifest.install_location))
        })
        .collect()
}

fn comparable_path(path: &Path) -> PathBuf {
    let normalized = path.to_string_lossy().replace('/', r"\");
    if let Some(unc) = normalized.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{}", unc.to_lowercase()));
    }
    PathBuf::from(
        normalized
            .strip_prefix(r"\\?\")
            .unwrap_or(&normalized)
            .to_lowercase(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_and_unrecognized_windowed_apps_do_not_count_as_games() {
        let catalog = GameCatalog {
            game_bar: HashSet::from([PathBuf::from(r"c:\games\puzzle\puzzle.exe")]),
            epic: vec![PathBuf::from(r"c:\epic\racing")],
        };
        assert_eq!(
            catalog.source(Path::new(r"C:\Games\Puzzle\PUZZLE.EXE"), None, false),
            Some(GameSource::GameBar),
        );
        assert_eq!(
            catalog.source(Path::new(r"C:\Epic\Racing\bin\Racing.exe"), None, false),
            Some(GameSource::Epic),
        );
        assert_eq!(
            catalog.source(Path::new(r"C:\Epic\Racing editor\Editor.exe"), None, false),
            None,
        );
        assert_eq!(
            catalog.source(Path::new(r"C:\Apps\Browser\Browser.exe"), None, false),
            None,
        );
        assert_eq!(
            catalog.source(Path::new(r"C:\Games\Unlisted\Game.exe"), None, true),
            Some(GameSource::ExclusiveDirect3D),
        );
    }

    #[test]
    fn steam_matches_the_install_folder_for_a_nested_executable() {
        let executable = Path::new(r"D:\Library\steamapps\common\Example Game\bin\Game.exe");
        assert_eq!(
            steam_game_folder(executable),
            Some((Path::new(r"D:\Library\steamapps"), "Example Game"))
        );
        assert_eq!(
            steam_install_dir("\"AppState\"\n{\n\t\"installdir\"\t\"Example Game\"\n}"),
            Some("Example Game")
        );
        assert!(
            steam_game_folder(Path::new(r"D:\Library\other\common\Example Game\Game.exe"))
                .is_none()
        );
    }
}
