# ZOWIE EC-CW polling-rate investigation

Orpheus provides manual reminders for the EC2-CW in Windows 11: **1000 Hz** when a game is detected in the foreground, and **125 Hz** when the last detected game closes. No verified software operation was found for reading or changing the configured report rate on the target wireless receiver.

## Evidence from the EC2-CW

| Connection | VID:PID | USB revision | Vendor control collection | Output endpoint |
|---|---|---|---|---|
| Enhanced receiver | `04a5:8006` | `0x0101` | `MI_01` / `00ff:0001` | `0x02` |
| Wired | `04a5:8005` | `0x0100` | `MI_01` / `ff00:0001` | `0x01` |

Both control collections advertise unnumbered 64-byte Input and Output reports (65-byte buffers including the report ID on Windows), with no Feature reports. The control collection sent no unsolicited Input reports during the observed button changes.

The physical button produced median motion intervals of about 8 ms at 125 Hz and 1 ms at 1000 Hz, both wired and through the receiver. The receiver's motion endpoint advertised a nominal 1 ms USB interval at both settings. These measurements establish the cadence of motion reports delivered to Windows. Establishing the cadence across the 2.4 GHz link requires separate evidence.

`cargo run -- measure-zowie` measures motion from the receiver's `MI_00` collection for five seconds starting with the first motion report. The window must stay in the foreground: [Windows 11 may batch and limit Raw Input in the background](https://blogs.windows.com/windowsdeveloper/2023/05/26/delivering-delightful-performance-for-more-than-one-billion-users-worldwide/). The command works through Raw Input and sends no HID reports. Use the physical button and LED as the reference for a manual comparison.

## Vendor updater

The ER2-80 product pages for [APAC](https://zowie.benq.com/en-ap/mouse/er2-80.html) and the [US](https://zowie.benq.com/en-us/mouse/er2-80.html) exclude the EC-CW from the upgrade service. Both linked executables were examined as PE files, without running them:

| Executable | SHA-256 |
|---|---|
| `zowie-mice-firmware-update-tool-updated.exe` | `8385c1f09fedfbd2e59e8d2af8d0ec698250db61b6575c0698a83b805fed95bf` |
| `zowie-mice-firmware-update-tool-v1.0.13.0.exe` | `a94673665fa11a03a837012da53bf8f8fdd35caa8a5c70fb79bde04be55c6028` |

- In both versions, the Qt `models.json` resource lists both EC-CW USB IDs with `isSupportUpdate: false`. The QML firmware map has empty file entries for `ZowieECCWMouse` and `ZowieECCWMouseReceiver`.
- The two DFU archives extracted from 1.0.13.0 contain `Mouse_Tx_U2.bin` (`04a5:8007`) and `Dongle_52820_Rx_DW.bin` (`04a5:800a`). Neither archive provides a firmware image identified as `04a5:8006`.
- These are the PE relative virtual addresses (RVAs) for the two paths into the native `BqMouseUsbController`. The version response handler in the APAC binary (`0x238a0`) populates the firmware-version properties. The other operation leads to `startUpdate`. The dispatcher branches and their HID transfers expose no report-rate operation in either binary.

| Binary | Version-query call | Firmware-update call | USB dispatch |
|---|---|---|---|
| APAC | `0x25a35` | `0x26364` | `0x27380` |
| US (1.0.13.0) | `0x25e55` | `0x26784` | `0x277a0` |

The US page also contains an unavailable link with the name `zowie-ec-cw-fw-update-tool.exe`. The URL returned HTTP 404 on both BenQ domains and had no snapshot in the Internet Archive's availability index.

These findings describe the updater's code. The [published EC-CW reverse engineering](https://github.com/yleshchuk/zowie-battery/blob/611828d66bb082c973d089ee514a48094b69992e/plasmoid/contents/code/zowie_daemon.py) implements a battery query and estimates the motion report rate from event timing; it does not contain a rate command either.

## Other compatibility checks

- The public EC2-CW support downloads returned only documents under “User Manual” in [the US](https://zowie.benq.com/en-us/support/products/mouse/ec2-cw/download.html), China, Taiwan, and Japan.
- An [EC2-CW teardown](https://ggjpn.com/zowie-ec2-cw) identifies the mouse controller as a Nordic nRF52833. [Nordic's reference HID configurator](https://github.com/nrfconnect/sdk-nrf/blob/v2.1.0/scripts/hid_configurator/NrfHidDevice.py) exchanges 30-byte Feature reports. The EC-CW collections above have no Feature reports, so the reference tool cannot communicate with them as-is.
- The [ER-80 FCC filing](https://fccid.io/JVPER-80) mentions a 2 Mbps radio data-rate option. That is the radio bit rate; the filing does not document a host command for changing the 125/500/1000 Hz motion-report setting.
- BenQ's [EC-CW instructions](https://zowie.benq.eu/en-eu/support/faq/0223008.html) specify button 7 for cycling 125/500/1000 Hz. The [model FAQ](https://zowie.benq.eu/en-eu/support/products/mouse/ec2-cw/faq.html) directs users to the mouse's indicator for the current setting. This is the reference for manual confirmation. Windows HID enumeration can show that the ER-80 USB receiver is present. It cannot establish the setting on the paired mouse or even whether the mouse is powered on.

## Manual monitor

See the [installation and test steps](../README.md#install-and-open-the-monitor). `watch-zowie` checks the foreground window about once a second. It matches the executable against Windows Game Bar's recorded paths, the running Steam app's installation manifest, and Epic's installed game manifests. If none match, it also checks Windows' exclusive fullscreen Direct3D signal and the foreground window's bounds. A windowed game without any of these signals may be missed.

Once a game is recognized, its process stays tracked across focus changes. The first detected game triggers the 1000 Hz reminder; the last detected game exiting triggers the 125 Hz reminder. Opening the app on the desktop shows the 125 Hz suggestion without a banner. Only a unique USB `04A5:8006` control collection (`MI_01` / `00ff:0001`) can activate a reminder. If the receiver is unavailable, the panel shows the latest suggestion as waiting. This path does not exchange HID reports.

Only your manual confirmation of the LED can mark the suggested rate as already set. The monitor forgets that confirmation on app restart or when a scan can no longer identify the same unique receiver. Physical changes that leave the receiver enumerated are invisible to the app: if you change the rate, confirm it again or clear the previous confirmation. A request, a displayed reminder, the USB interval and Raw Input do not supply a confirmation.

### Notification and sign-in design

Legacy tray balloons offer little control over appearance. Native Windows toasts provide system styling and notification history, with app registration for an unpackaged desktop executable. The monitor uses a small Win32/GDI window instead: it shares Orpheus's dark palette and amber accent, takes no focus or mouse input, and closes after six seconds. It adds no extra renderer or dependencies. It checks Windows' [presentation and notification state](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shqueryusernotificationstate) before appearing. The current reminder stays in the panel and is marked in the tray even when the banner is suppressed, unavailable or timed out. The custom banner does not appear in Windows Notification Center.

The sign-in option registers the installed `orpheus-zowie.exe --background` launcher in the current user's `Run` key under `Orpheus ZOWIE`. It opens the monitor in the tray (minimized if the tray is unavailable) without creating a console. The separate `RemindersEnabled` preference under `HKCU\Software\Orpheus\Zowie` only mutes reminders; the per-user sign-in entry and running monitor can be controlled independently.

### Cleanup scope

The manual monitor replaces the legacy balloon and console loop and reuses the existing Orpheus theme, tray and single-instance handling. It needs no game-rule file, device picker, battery/DPI controls or generic GUI settings file. Keep `measure-zowie` and this document for comparing the Windows cadence with the physical LED setting.

If this fork becomes ZOWIE-only, the next cleanup is to move the general-purpose `gui`, `tui`, `set`, `dpi` and process-rule watcher into a separate build or branch. That would make `orpheus.example.toml`, the general GUI settings, and the `crossterm`, `ratatui` and `sysinfo` dependencies candidates for removal; it would also remove rate/DPI control and telemetry for other mice from a ZOWIE-only build. The current installer still exposes the general GUI separately. Spec Kit files are development tooling and are not installed with either app.

## What would enable switching

1. Establish a reproducible rate control operation for the exact wireless receiver (`04A5:8006`, `0x0101`, `MI_01`) from documentation, trace, or equivalent evidence. Determine what changes on the mouse, how to confirm it, and whether it writes persistent memory.
2. Validate the operation on the wireless unit with fixed targets. Confirm the setting on the mouse and use foreground Raw Input as a cross-check against the physical-button baseline. Report USB timing, Windows motion cadence, and any separate radio evidence as distinct observations.
3. Bind the verified operation to the receiver identified by `watch-zowie`. Keep the target pending if the intended receiver cannot be identified or the device change cannot be confirmed. Keep per-game TOML rules out of this mode.
4. Validate the automatic cycle on the wireless EC2-CW: start with no detected game (**125 Hz**), bring an automatically recognized game to the foreground (**1000 Hz**), then close the last detected game (**125 Hz**). No mouse-button presses should be needed for those hardware changes. Verify the configured setting separately from the Raw Input measurement, which needs its own foreground window.
