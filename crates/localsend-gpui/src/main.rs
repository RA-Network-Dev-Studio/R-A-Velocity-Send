#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod address;
mod app;
mod backend;
mod desktop;
mod devices;
mod format;
mod i18n;
mod staging;
mod theme;
mod tray;
mod views;

use tracing_subscriber::EnvFilter;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let backend = backend::Backend::new()?;
    desktop::run(backend);
    Ok(())
}
