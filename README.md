# Orpheus

A small Windows-focused mouse polling-rate monitor and switcher.

## ZOWIE EC2-CW on Windows 11

Orpheus detects games and reminds you to change the polling rate **with the button underneath the mouse**. This monitor targets the **BenQ ZOWIE EC2-CW** through the ER-80 Enhanced Wireless Receiver (`04A5:8006`). It has no verified way to read or change the configured rate by software.

### Install and open the monitor

From the repository in PowerShell:

```powershell
.\scripts\install-windows.ps1
```

The script builds and installs both executables under `%LOCALAPPDATA%\Programs\Orpheus` for the current user. It also registers the ZOWIE monitor to start hidden in the notification area at every Windows sign-in, so game reminders work without opening anything; pass `-NoZowieStartup` to skip or remove that entry. Use `-NoBuild` if both release executables are already in `target\release`. Open **Orpheus - ZOWIE EC2-CW** in Start. The installed launcher opens the monitor without Cargo or a console. To test a development build, use `cargo run -- watch-zowie`; `watch-zowie --once` prints a foreground and receiver snapshot without starting the app.

### Use and test the reminders

1. Connect the ER-80 and check that the panel says **Connected**. Look at the polling-rate LED on the underside of the mouse; when it shows 125 Hz, click **Confirm 125 Hz**. The panel distinguishes the suggested rate from your last manual confirmation.
2. Bring a recognized game to the foreground. Expect a reminder for **1000 Hz**. Use the physical button and check the LED, then choose **Confirm 1000 Hz** in Orpheus. Alt+Tab leaves the game active; Orpheus suggests **125 Hz** after the last detected game process exits.
3. If a banner times out or is unavailable (for example during exclusive fullscreen), open the panel from the notification area or the Start shortcut. The amber mark on the notification-area icon and the highlighted panel still show the pending reminder. When the tray is unavailable, the panel remains accessible from the taskbar.
4. To check suppression, confirm **1000 Hz** before starting a game and check that the game is detected without a reminder. While the game is still running, set and confirm **125 Hz** and then exit the game; the return reminder is also skipped. Clearing the confirmation or disconnecting the receiver (as observed by the monitor) returns it to **Unknown**.
5. In the installed panel, turn on **Start monitor at Windows sign-in** and sign out and back in to test it. Opening the shortcut again restores the existing monitor. **Show rate reminders** mutes or enables reminders while keeping detection active. Close the window to keep the monitor in the tray, or use **Quit monitor** (also available from the tray menu) to stop it. To prevent a future sign-in launch, turn off the sign-in option before quitting.

Manual confirmation lasts for the current run while the same receiver remains uniquely identified. If you change the rate on the mouse without updating Orpheus, the old confirmation can suppress a reminder incorrectly. Check the LED and confirm the new rate, or use **Clear** if you are unsure or selected 500 Hz. Orpheus does not use a previous reminder or a Windows motion sample as confirmation.

The detector uses Windows Game Bar, Steam, Epic and the Windows exclusive Direct3D signal. No per-game rules are required; a game without one of these signals can be missed. See [the EC2-CW investigation](docs/zowie-ec-cw.md) for hardware evidence and notification design.

## Other supported mice

The general-purpose Rust CLI/TUI/GUI supports separate devices. It can read or set the polling rate and read battery telemetry where those vendor protocols support it. It can also watch running processes to apply app-specific rate rules.

## Status

This is an early working prototype. It has been tested against:

- G-Wolves Fenrir receiver `33e4:3517`, including rate read/write and battery level/status.
- IPI Piao wireless receiver `372e:1014`, including rate read/write and battery level.
- Compx PIAO11 `3554:f514`, including report8 rate, battery/charging telemetry, and DPI write on HID interface 1.

Supported model IDs currently cover known Fenrir, Fenrir Pro, and Fenir Max wired/receiver IDs from G-Wolves WebHID protocol data, plus IPI Piao/Float-style PIX v1 mouse IDs from `https://shan.ipigame.cn/devices`.
Compx-branded PIAO11 devices seen as `3554:f514` use the 16-byte report8 EEPROM path exposed by their vendor-control HID interface.

Additional protocol support has been implemented from WebHID driver references, but has not yet been verified with local hardware:

- Logitech HID++ 2.0: Lightspeed Receiver, PRO X SUPERLIGHT, and PRO X SUPERLIGHT 2 IDs. Orpheus can set 125/250/500/1000 Hz and read battery telemetry where the HID++ battery feature answers. Current polling-rate reads are not known for this protocol yet, so the UI may show `unknown` for current rate.
- Razer v1 feature reports: Viper, DeathAdder, Basilisk, and Naga IDs from the WebHID driver table. Orpheus can send polling-rate changes and read battery/charging telemetry from the Razer control interface. Current polling-rate reads are not known for this protocol yet, so the UI may show `unknown` for current rate.

## Usage

Launch the TUI:

```powershell
cargo run
```

Launch the native GUI:

```powershell
cargo run -- gui
```

To open the general-purpose GUI at sign-in, pass `-Startup` to the Windows installer:

```powershell
.\scripts\install-windows.ps1 -Startup
```

The **Orpheus** shortcut opens `gui`; `-Startup` registers that GUI at sign-in. The ZOWIE monitor has its own sign-in option in its panel; the installer turns it on by default and re-registers it on every run unless `-NoZowieStartup` is passed. The GUI's sign-in choice is preserved on reinstall.

The GUI's Settings page controls Windows startup, starting minimized to the notification area, minimizing to the notification area, and closing to the notification area. Window preferences are saved in `%APPDATA%\Orpheus\gui.toml`. Startup uses the current user's Windows Run registry entry; the old Startup-folder shortcut is migrated automatically during installation or when changing the startup setting.

On Windows, the notification icon's left click opens the app. Its right-click menu offers Open Orpheus, Settings, and Quit Orpheus. Quit always exits, even when closing the window is configured to hide it. If the notification icon cannot be created, the app keeps its window accessible and uses normal minimize/close behavior.

Launching the GUI again restores the existing window instead of creating another app or notification icon.

If NVIDIA G-SYNC/VRR captures the focused GUI window and drops the display refresh rate, try the software-rendering path first:

```powershell
cargo run -- gui --software-renderer
```

If the driver still captures the window, use steady repainting as a fallback:

```powershell
cargo run -- gui --steady-repaint
```

List supported devices, current configured polling rates, and battery telemetry:

```powershell
cargo run -- list
cargo run -- list --json
```

Probe every supported HID interface and print read-only protocol diagnostics:

```powershell
cargo run -- diagnose
cargo run -- diagnose --json
```

On Windows, estimate the ZOWIE EC-CW receiver's motion report rate with:

```powershell
cargo run -- measure-zowie
```

Click the measurement window and move the ZOWIE steadily until it closes. Use `--wired` for the wired mouse or `--json` for machine-readable results. This is a passive measurement of reports delivered to Windows. Automatic switching for this model is pending a verified device command; see [the ZOWIE EC-CW investigation](docs/zowie-ec-cw.md).

Set the first supported device to a rate:

```powershell
cargo run -- set 1000
cargo run -- set 8k
```

Set the active DPI level on a supported mouse:

```powershell
cargo run -- dpi 3200
cargo run -- dpi --interface 1 3200
```

When multiple supported devices are connected, use the TUI to choose a specific device before applying a rate or DPI.

Create a local config file:

```powershell
cargo run -- init-config
```

Watch running processes and apply configured app rules:

```powershell
cargo run -- watch --config orpheus.toml
```

Validate the watcher without writing to the mouse:

```powershell
cargo run -- watch --config orpheus.toml --dry-run --once
```

## TUI Controls

- `q` / `Esc`: quit
- `r`: refresh devices
- `up` / `down` or `k` / `j`: select device
- `left` / `right` or `h` / `l`: select target polling rate
- `Enter`: apply selected rate
- `Space`: sync target to current rate
- `d`: open the DPI popup for the selected mouse; type a value and press `Enter` to set and verify it

On Linux, if supported devices are visible but their `/dev/hidraw*` nodes cannot be opened, the TUI prompts to enable access. Accepting the prompt runs `sudo`, installs `/etc/udev/rules.d/70-orpheus-hidraw.rules`, reloads udev, and applies ACLs to the current hidraw nodes.

## Config

`orpheus.toml` is ignored by git so local app rules do not get committed. Use `orpheus.example.toml` as the tracked template. Existing `poll-monitor.toml` files are still accepted as a fallback.

```toml
default_rate = 8000
restore_rate = 8000
scan_interval_ms = 1000

[[rules]]
exe = "problem-game.exe"
rate = 1000
restore = 8000
```

For a two-mouse setup where the idle mouse is charging and the active mouse should be boosted while a target process runs:

```toml
default_rate = 1000
restore_rate = 1000
scan_interval_ms = 1000
pending_retry_interval_ms = 1000
active_device_poll_interval_ms = 5000
background_device_poll_interval_ms = 600000
power_policy = "active-non-charging"
battery_trend_window_ms = 600000
battery_trend_min_delta = 1
assume_wired_is_charging = true
assume_wireless_is_discharging = false
allow_unknown_power_active = true

[[rules]]
exe = "problem-game.exe"
rate = 4000
restore = 1000
```

Rules are checked in file order. The first matching process wins. Process names are matched case-insensitively with an optional `.exe` suffix.

Rates can be written as numbers (`1000`, `8000`) or shorthand strings (`"1k"`, `"8k"`).

`power_policy = "first-device"` keeps the original behavior: the watcher only changes the first supported device when the active rule changes. `power_policy = "active-non-charging"` manages every supported device. While a rule is active it applies the rule rate to non-charging devices and keeps charging devices at the idle rate.

`scan_interval_ms` controls process scanning. HID device reads are paced separately: `pending_retry_interval_ms` is used while a rate change is queued, `active_device_poll_interval_ms` is used while a target process is active and no change is queued, and `background_device_poll_interval_ms` is used when no target process is active. Rule changes still force an immediate device read.

For devices that report battery level but not charge state, the watcher treats `100%` as plugged in, then falls back to a rolling battery trend. If the level increases by at least `battery_trend_min_delta` within `battery_trend_window_ms`, the device is treated as charging. If neither signal is available, the connection assumptions are used as a final fallback.

## Design Notes

- The TUI and watcher query the configured polling rate through device control reports, not by sampling pointer movement.
- The GUI is built with `eframe`/`egui` and does not bundle Chromium. It uses vendored Geist Sans/Mono font files under `assets/fonts`.
- The GUI defaults to vsync presentation. `--software-renderer` asks wgpu for the Windows DX12 software/WARP adapter, and `--steady-repaint` keeps the focused GUI at 60 Hz for drivers that still apply windowed VRR.
- The GUI refreshes device enumeration on each scan, keeps pending rate changes separately for each mouse, and reports a successful write without retrying when the protocol cannot read the current rate.
- Device support is implemented as per-vendor protocol adapters under one HID monitor path.
- The watcher scans processes at `scan_interval_ms`, with a minimum interval of 250 ms. HID control reads are less frequent unless a rate change is pending.
- In first-device mode, the watcher writes only when the desired rule target changes.
- In active-non-charging mode, the watcher queues a target rate for sleeping or temporarily unavailable devices and retries queued changes at `pending_retry_interval_ms`.
- Long-running TUI and watcher sessions keep the last valid rate and battery report for visible devices. If a device is still enumerated but stops answering control reads, the cached report is used for display and power policy decisions. The watcher queues writes when the current rate is cached or unknown and does not match the target, so the change is retried when the device answers again.
- The TUI refreshes device telemetry every 1 second while focused, every 5 seconds while unfocused, and every 1 second while a user-initiated rate change is queued.

## License

The Orpheus source code is licensed under the MIT license. Bundled Geist font files in `assets/fonts` are licensed under the SIL Open Font License 1.1; see `assets/fonts/OFL.txt`.
