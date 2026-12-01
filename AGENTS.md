# Orpheus development handoff

## Goal and target hardware

On `feature/zowie-ec-cw-polling`, Orpheus currently reminds the user to change the physical polling-rate setting of a **BenQ ZOWIE EC2-CW in wireless mode on Windows 11**:

- When a game is detected in the foreground, recommend **1000 Hz**.
- Retain detected games across focus changes. When the last detected game exits, recommend **125 Hz**.
- Detect games automatically; do not require a per-game rule or a list of executable names.

The target is the **ER-80 Enhanced Wireless Receiver**, USB `04A5:8006`, revision `0x0101`. Its vendor-control HID collection is `MI_01`, usage page `0x00FF`, usage `0x0001`, with unnumbered 64-byte Input/Output reports and no Feature reports. `04A5:8005` is the wired mouse and is useful for comparison. A command verified only on the wired mouse or on another ZOWIE model does not establish support for the target receiver.

## Where to continue

Read [the EC2-CW investigation](docs/zowie-ec-cw.md) before looking for the protocol. It records the hardware measurements, the two vendor updater versions already examined, and the evidence still needed.

| Code | Current behavior |
| --- | --- |
| [`src/game_detection.rs`](src/game_detection.rs) | Classifies the foreground executable using Windows Game Bar, Steam, Epic, or the exclusive fullscreen Direct3D signal. |
| [`src/zowie_gui.rs`](src/zowie_gui.rs), [`src/zowie_watch.rs`](src/zowie_watch.rs) | `watch-zowie` opens the panel with receiver status, process tracking, a pending reminder and manual LED confirmation. `watch-zowie --once` prints a foreground snapshot. Neither mode sends HID reports. |
| [`src/zowie_notification.rs`](src/zowie_notification.rs), [`src/zowie_settings.rs`](src/zowie_settings.rs), [`scripts/install-windows.ps1`](scripts/install-windows.ps1) | Non-activating banner, current-user preferences and sign-in launch for the installed monitor. |
| [`src/zowie_rate.rs`](src/zowie_rate.rs) | `cargo run -- measure-zowie` estimates the movement-report cadence delivered to a foreground window via Raw Input. |
| [`src/hid_device.rs`](src/hid_device.rs), [`src/protocols.rs`](src/protocols.rs) | Existing HID transport and per-vendor adapters to reuse where appropriate. There is no verified EC2-CW rate setter in these paths. |

Automatic hardware switching remains a research goal. It requires a reproducible control and verification operation for `04A5:8006` before connecting it to the detector and target selection. If the receiver is missing or ambiguous, keep the target pending.

## Hardware constraints and verification

- Do not modify firmware, install custom drivers, or send unknown HID reports. Inspect firmware packages and vendor updaters offline. A battery query or a successful USB write does not verify a rate change.
- Keep the requested target, the rate confirmed on the mouse, and the cadence measured by Windows distinct. USB `bInterval` and Raw Input alone cannot establish the rate on the wireless link.
- Validate any documented or reproducibly identified control operation on the target wireless unit before enabling automatic writes. Document whether changes are persistent and avoid rewriting a rate already confirmed.
- Before marking automatic switching complete, verify a **125 → 1000 → 125 Hz** cycle with a game gaining foreground and the last detected game exiting, including evidence that the setting changed on the mouse itself. `measure-zowie` needs foreground focus, so use it in a separate fixed-rate test.
- For code changes, run `cargo fmt --all -- --check` and `cargo test --locked`.
