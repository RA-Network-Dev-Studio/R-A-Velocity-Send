mod components;
mod dialogs;
mod history;
mod receive;
mod send;
mod settings;
mod shell;
mod tailscale;
mod text_input;
mod transfers;
mod tray_menu;
#[cfg(test)]
mod ui_tests;

pub use settings::Section as SettingsSection;
pub use shell::{CloseRequest, RootView};
pub use text_input::bind_keys;
pub use tray_menu::{TrayCommand, TrayCommands, TrayMenu};
