#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod address;
mod app;
mod backend;
mod context_menu;
mod desktop;
mod devices;
mod format;
mod i18n;
mod ipc;
mod staging;
mod tailscale;
mod theme;
mod tray;
mod updater;
mod views;

use tracing_subscriber::EnvFilter;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    if updater::recover_interrupted()? {
        return Ok(());
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let action = ipc::parse_args(std::env::args_os().skip(1), &cwd).unwrap_or_else(|error| {
        tracing::warn!("{error}");
        ipc::IpcAction::Activate
    });
    let backend = backend::Backend::new()?;
    let data_dir = localsend_core::paths::AppPaths::system().map(|p| p.data_dir);
    let claimed = data_dir.map(|dir| backend.block_on(ipc::claim(&dir, action.clone())));
    let (instance, actions) = match claimed {
        Some(Ok(ipc::Claim::Forwarded)) => return Ok(()),
        Some(Ok(ipc::Claim::Primary(instance, actions))) => (Some(instance), actions),
        failed => {
            if let Some(Err(error)) = failed {
                tracing::error!("no single-instance bridge: {error}");
            }
            let (sender, actions) = tokio::sync::mpsc::unbounded_channel();
            // Cannot fail: the receiver is right here.
            let _ = sender.send(action);
            (None, actions)
        }
    };
    desktop::run(backend, instance, actions);
    Ok(())
}
