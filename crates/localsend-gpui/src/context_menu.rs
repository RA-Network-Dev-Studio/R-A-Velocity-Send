//! Keeps Explorer's right-click menu in step with the devices that are online.

use crate::devices::recipients;
use crate::i18n::{Lang, tr, trf};
use localsend_core::engine::Snapshot;
use localsend_core::install::{self, ContextMenu, MENU_PEERS, MenuPeer};
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::JoinHandle;

/// The menu to show, or `None` if the setting is off.
fn desired(snapshot: &Snapshot, lang: Lang, exe: PathBuf) -> Option<ContextMenu> {
    if !snapshot.settings.explorer_context_menu {
        return None;
    }
    let peers = recipients(snapshot)
        .into_iter()
        .filter(|r| r.online && install::safe_target(&r.fingerprint))
        .take(MENU_PEERS)
        .map(|r| MenuPeer {
            label: trf(
                lang,
                "explorer.sendTo",
                &[("alias", &r.alias), ("host", &r.host)],
            ),
            fingerprint: r.fingerprint,
        })
        .collect();
    Some(ContextMenu {
        exe,
        title: tr(lang, "explorer.title").into(),
        queue: tr(lang, "explorer.queue").into(),
        peers,
    })
}

type Wanted = Option<ContextMenu>;

/// Writes the registry on its own thread, as each change takes many `reg` runs.
pub struct ContextMenuSync {
    exe: PathBuf,
    last: Option<Wanted>,
    worker: Option<(mpsc::Sender<Wanted>, JoinHandle<()>)>,
}

impl ContextMenuSync {
    /// Does nothing outside Windows.
    pub fn new() -> Self {
        let exe = std::env::current_exe().ok().filter(|_| cfg!(windows));
        let worker = exe.is_some().then(|| {
            let (sender, received) = mpsc::channel::<Wanted>();
            let thread = std::thread::spawn(move || {
                while let Ok(mut wanted) = received.recv() {
                    // Only the newest state matters.
                    while let Ok(newer) = received.try_recv() {
                        wanted = newer;
                    }
                    match wanted {
                        Some(menu) => {
                            if let Err(error) = install::write_context_menu(&menu) {
                                tracing::warn!("cannot update the Explorer menu: {error}");
                            }
                        }
                        None => install::remove_context_menu(),
                    }
                }
            });
            (sender, thread)
        });
        Self {
            exe: exe.unwrap_or_default(),
            last: None,
            worker,
        }
    }

    pub fn update(&mut self, snapshot: &Snapshot, lang: Lang) {
        let Some((sender, _)) = &self.worker else {
            return;
        };
        let wanted = desired(snapshot, lang, self.exe.clone());
        if self.last.as_ref() != Some(&wanted) {
            // Fails only if the worker has panicked.
            let _ = sender.send(wanted.clone());
            self.last = Some(wanted);
        }
    }

    /// Removes the peers, which nobody keeps up to date any more, and waits.
    pub fn shutdown(&mut self) {
        let Some((sender, thread)) = self.worker.take() else {
            return;
        };
        if let Some(Some(mut menu)) = self.last.take() {
            menu.peers.clear();
            let _ = sender.send(Some(menu));
        }
        drop(sender);
        let _ = thread.join();
    }
}
