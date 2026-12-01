pub mod config;
mod desktop;
pub mod devices;
#[cfg(windows)]
mod game_detection;
pub mod gui;
mod gui_settings;
pub mod hid_device;
pub mod process_rules;
pub mod protocols;
pub mod tui;
pub mod watcher;
#[cfg(windows)]
pub mod zowie_gui;
#[cfg(windows)]
mod zowie_notification;
#[cfg(windows)]
pub mod zowie_rate;
#[cfg(windows)]
mod zowie_settings;
#[cfg(windows)]
mod zowie_watch;
