use std::ptr::null_mut;

use anyhow::Result;
use eframe::egui::{
    self, CentralPanel, Color32, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke,
    ViewportBuilder, ViewportCommand,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

use crate::{
    desktop::{Instance, OpenRequest, Tray, TrayAction},
    devices::PollingRate,
    game_detection::GameSource,
    gui::{
        ACCENT, BG, BORDER, ERROR, GuiOptions, MUTED, SURFACE, SURFACE_RAISED, TEXT, app_icon,
        geist_button, gui_wgpu_options, install_geist_fonts, install_geist_style,
        set_windows_app_id, set_windows_taskbar_icon,
    },
    zowie_notification::ReminderWindow,
    zowie_settings,
    zowie_watch::{ReminderState, ScanWorker},
};

pub use crate::zowie_watch::print_status;

const WINDOW_TITLE: &str = "Orpheus - ZOWIE EC2-CW";
const TRAY_NAME: &str = "Orpheus ZOWIE";

pub fn run(background: bool) -> Result<()> {
    let result = run_panel(background);
    if let Err(err) = &result {
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
        let title = wide(WINDOW_TITLE);
        let message = wide(&format!("Could not open the ZOWIE monitor: {err:#}"));
        unsafe {
            MessageBoxW(
                null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    result
}

fn run_panel(background: bool) -> Result<()> {
    let Some(instance) = Instance::acquire_named(
        "Local\\Orpheus.WatchZowie",
        "Orpheus.WatchZowie.Open",
        WINDOW_TITLE,
        !background,
    )?
    else {
        return Ok(());
    };
    set_windows_app_id()?;
    let open_request = instance.open_request();
    let icon = app_icon()?;
    let options = eframe::NativeOptions {
        event_loop_builder: Some(instance.event_loop_hook()),
        viewport: ViewportBuilder::default()
            .with_title(WINDOW_TITLE)
            .with_icon(icon.clone())
            .with_inner_size([500.0, 550.0])
            .with_min_inner_size([420.0, 400.0])
            .with_active(!background)
            .with_visible(!background),
        wgpu_options: gui_wgpu_options(GuiOptions::default()),
        ..Default::default()
    };
    eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            Ok(Box::new(ZowiePanel::new(
                cc,
                open_request,
                icon,
                background,
            )?))
        }),
    )?;
    Ok(())
}

struct ZowiePanel {
    worker: ScanWorker,
    reminder: ReminderState,
    games: Vec<(String, GameSource)>,
    reminders_enabled: bool,
    startup_enabled: bool,
    settings_error: Option<String>,
    banner: Option<ReminderWindow>,
    banner_error: Option<String>,
    tray: Option<Tray>,
    tray_error: Option<String>,
    tray_rate: Option<PollingRate>,
    icon: egui::IconData,
    open_request: OpenRequest,
    in_tray: bool,
    quitting: bool,
}

impl ZowiePanel {
    fn new(
        cc: &eframe::CreationContext<'_>,
        open_request: OpenRequest,
        icon: egui::IconData,
        background: bool,
    ) -> Result<Self> {
        set_windows_taskbar_icon(cc);
        let ctx = &cc.egui_ctx;
        install_geist_fonts(ctx);
        install_geist_style(ctx);
        open_request.attach(ctx.clone());

        let tray = Tray::new(ctx.clone(), icon.clone(), TRAY_NAME, false).and_then(|tray| {
            // The tray backend can defer registration when Explorer is not ready at sign-in.
            // Check that the icon is reachable before hiding the only window.
            tray.set_status(TRAY_NAME, icon.clone())?;
            Ok(tray)
        });
        let (tray, tray_error) = match tray {
            Ok(tray) => (Some(tray), None),
            Err(err) => (
                None,
                Some(format!("Notification area unavailable: {err:#}")),
            ),
        };
        let reminders_enabled = zowie_settings::reminders_enabled();
        let startup_enabled = zowie_settings::startup_enabled();
        let settings_error = reminders_enabled
            .as_ref()
            .err()
            .or_else(|| startup_enabled.as_ref().err())
            .map(|err| format!("{err:#}"));

        if background {
            if tray.is_some() {
                hide_in_tray(ctx);
            } else {
                minimize_to_taskbar(ctx);
            }
        }

        Ok(Self {
            worker: ScanWorker::start(ctx.clone())?,
            reminder: ReminderState::default(),
            games: Vec::new(),
            reminders_enabled: reminders_enabled.unwrap_or(false),
            startup_enabled: startup_enabled.unwrap_or(false),
            settings_error,
            banner: None,
            banner_error: None,
            in_tray: background && tray.is_some(),
            tray,
            tray_error,
            tray_rate: None,
            icon,
            open_request,
            quitting: false,
        })
    }

    fn open(&mut self, ctx: &egui::Context) {
        self.in_tray = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        self.banner = None;
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn update_reminder(&mut self, ctx: &egui::Context) {
        let pending = self
            .reminder
            .pending()
            .filter(|_| self.reminders_enabled && self.reminder.receiver().is_connected());
        if pending != self.tray_rate {
            self.tray_rate = pending;
            self.banner = None;
            self.banner_error = None;
            if let Some(tray) = &self.tray {
                let (tooltip, icon) = match pending {
                    Some(rate) => (
                        format!("{TRAY_NAME} - Select {rate}"),
                        pending_icon(self.icon.clone()),
                    ),
                    None => (TRAY_NAME.to_string(), self.icon.clone()),
                };
                if let Err(err) = tray.set_status(&tooltip, icon) {
                    self.tray_error = Some(format!("Notification area unavailable: {err:#}"));
                    self.tray = None;
                    if self.in_tray {
                        self.in_tray = false;
                        minimize_to_taskbar(ctx);
                    }
                }
            }
        }
        if let Some(rate) = self.reminder.take_banner(self.reminders_enabled) {
            self.banner = None;
            match ReminderWindow::show(rate) {
                Ok(window) => self.banner = window,
                Err(err) => {
                    self.banner_error = Some(format!("Desktop reminder unavailable: {err:#}"))
                }
            }
        }
    }

    fn draw(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("ORPHEUS  /  DEVICE MONITOR")
                .size(11.0)
                .strong()
                .color(ACCENT),
        );
        ui.heading(RichText::new("ZOWIE EC2-CW").size(30.0).color(TEXT));
        ui.label(RichText::new("Manual polling-rate reminders").color(MUTED));
        ui.add_space(5.0);

        card(SURFACE, BORDER).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("ER-80 receiver · USB 04A5:8006").strong());
            ui.label(RichText::new(self.reminder.receiver().to_string()).color(MUTED));
            ui.separator();
            ui.label(RichText::new("Game detection").strong());
            let detail = match self.games.as_slice() {
                [] => "No detected games running".into(),
                [(name, source)] => format!("{name} · {source}"),
                games => format!("{} detected games running", games.len()),
            };
            ui.label(RichText::new(detail).color(MUTED)).on_hover_text(
                "Detected games stay active here until they close, even after Alt+Tab.",
            );
        });

        self.draw_rate(ui);

        let mut enabled = self.reminders_enabled;
        if ui.checkbox(&mut enabled, "Show rate reminders").changed() {
            match zowie_settings::set_reminders_enabled(enabled) {
                Ok(()) => {
                    self.reminders_enabled = enabled;
                    self.settings_error = None;
                    self.update_reminder(ui.ctx());
                }
                Err(err) => self.settings_error = Some(format!("{err:#}")),
            }
        }
        let mut startup = self.startup_enabled;
        if ui
            .checkbox(&mut startup, "Start monitor at Windows sign-in")
            .changed()
        {
            match zowie_settings::set_startup(startup) {
                Ok(()) => {
                    self.startup_enabled = startup;
                    self.settings_error = None;
                }
                Err(err) => self.settings_error = Some(format!("{err:#}")),
            }
        }

        if let Some(error) = &self.settings_error {
            ui.label(RichText::new(error).color(ERROR));
        }
        if let Some(error) = &self.tray_error {
            ui.label(RichText::new(error).color(MUTED));
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.add(geist_button("Quit monitor")).clicked() {
                self.quit(ui.ctx());
            }
            if self.tray.is_some() {
                ui.label(
                    RichText::new("Closing the window keeps the monitor in the tray.").color(MUTED),
                );
            }
        });
    }

    fn draw_rate(&mut self, ui: &mut egui::Ui) {
        let connected = self.reminder.receiver().is_connected();
        let target = self.reminder.target();
        let confirmed = self.reminder.confirmed();
        let pending = self.reminders_enabled && self.reminder.pending().is_some();
        card(SURFACE_RAISED, if pending { ACCENT } else { BORDER }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let headline = if !connected || !pending {
                format!("Suggested rate: {target}")
            } else {
                format!("Select {target} on the mouse")
            };
            ui.label(
                RichText::new(headline)
                    .size(21.0)
                    .strong()
                    .color(if pending { ACCENT } else { TEXT }),
            );
            let detail = if !connected {
                "Waiting for a unique ER-80 receiver."
            } else if confirmed == Some(target) {
                "Matches your manual confirmation."
            } else {
                "Use the polling-rate button underneath the mouse and check its LED."
            };
            ui.label(RichText::new(detail).color(MUTED));
            if let Some(error) = &self.banner_error {
                ui.label(RichText::new(error).color(MUTED));
            }
            ui.separator();
            let confirmation =
                confirmed.map_or_else(|| "Unknown".to_string(), |rate| rate.to_string());
            ui.label(RichText::new(format!("Last manual confirmation: {confirmation}")).strong());
            ui.add_enabled_ui(connected, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for rate in [PollingRate::Hz125, PollingRate::Hz1000] {
                        if ui
                            .add_enabled(
                                confirmed != Some(rate),
                                geist_button(&format!("Confirm {rate}")),
                            )
                            .clicked()
                        {
                            self.reminder.confirm(Some(rate));
                            self.update_reminder(ui.ctx());
                        }
                    }
                    if ui
                        .add_enabled(confirmed.is_some(), geist_button("Clear"))
                        .clicked()
                    {
                        self.reminder.confirm(None);
                        self.update_reminder(ui.ctx());
                    }
                });
            });
            ui.label(
                RichText::new("If you change the rate, confirm it again or clear it.").color(MUTED),
            );
        });
    }
}

impl eframe::App for ZowiePanel {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.quitting {
            return;
        }
        if ctx.input(|input| input.viewport().close_requested()) {
            if self.tray.is_none() {
                return;
            }
            self.in_tray = true;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            hide_in_tray(ctx);
        }
        if self.open_request.take() {
            self.open(ctx);
        }
        while let Some(action) = self.tray.as_ref().and_then(Tray::try_action) {
            match action {
                TrayAction::Open | TrayAction::Settings => self.open(ctx),
                TrayAction::Quit => {
                    self.quit(ctx);
                    return;
                }
            }
        }
        for scan in self.worker.updates.try_iter() {
            self.reminder.update(scan.receiver, !scan.games.is_empty());
            self.games = scan.games;
        }
        self.update_reminder(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(20, 16)),
            )
            .show(ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| self.draw(ui));
            });
    }
}

fn hide_in_tray(ctx: &egui::Context) {
    // eframe shows its root window after first paint even if the builder starts hidden.
    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
}

fn minimize_to_taskbar(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
}

fn card(fill: Color32, border: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
}

fn pending_icon(mut icon: egui::IconData) -> egui::IconData {
    // Scale the badge along with the tray icon. The transparent margin accommodates the dot.
    let (width, height) = (icon.width as i32, icon.height as i32);
    let radius = width.min(height) / 6;
    let (cx, cy) = (width - radius, height - radius);
    for y in cy - radius..height {
        for x in cx - radius..width {
            if (x - cx).pow(2) + (y - cy).pow(2) <= radius.pow(2) {
                let pixel = ((y * width + x) * 4) as usize;
                icon.rgba[pixel..pixel + 4].copy_from_slice(&ACCENT.to_array());
            }
        }
    }
    icon
}
