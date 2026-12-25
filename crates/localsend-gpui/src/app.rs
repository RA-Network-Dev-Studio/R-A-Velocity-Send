//! Application lifecycle and the model that mirrors the engine's state.

use crate::address;
use crate::devices::recipients;
use crate::i18n::{Lang, tr, trf};
use crate::staging::{self, Queue};
use crate::views::SettingsSection;
use gpui::{ClipboardItem, Context, PathPromptOptions, ScrollHandle, point, px};
use localsend_core::engine::ServerStatus;
use localsend_core::engine::{
    Command, CommandError, Direction, EngineHandle, Event, Snapshot, Transfer, TransferState,
};
use localsend_core::settings::{QuickSave, Settings, ThemeMode};
use std::collections::{HashSet, VecDeque};
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::oneshot;

/// Older unread messages are dropped beyond this.
const KEPT_MESSAGES: usize = 20;
const COPIED_FEEDBACK: Duration = Duration::from_millis(1500);
/// Longer than the engine takes to try both protocols.
const PROBE_GIVE_UP: Duration = Duration::from_secs(15);
const QUIT_GIVE_UP: Duration = Duration::from_secs(3);

pub enum Connection {
    Starting,
    Ready(Box<Snapshot>),
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Receive,
    Send,
    History,
    Settings,
}

/// Identifies the copy button that was pressed last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    Address,
    Port,
    Alias,
    Fingerprint,
    Message(u64),
    /// A hash of the history entry's id.
    History(u64),
}

/// Where the manual connection stands.
pub enum Probe {
    Connecting { id: u64, host: String, port: u16 },
    Connected(String),
    Failed(String),
}

pub struct Message {
    pub id: u64,
    pub sender: String,
    pub text: String,
}

/// What the UI remembers on top of the engine's snapshot.
#[derive(Default)]
pub struct Ui {
    pub tab: Tab,
    /// Newest first.
    pub messages: VecDeque<Message>,
    next_message: u64,
    /// Files unticked in an approval dialog, as `(session, file)`.
    deselected: HashSet<(String, String)>,
    /// Finished transfers whose banner was closed.
    dismissed: HashSet<String>,
    /// Sessions whose last PIN was wrong.
    wrong_pin: HashSet<String>,
    pub pin: String,
    /// The last thing that went wrong.
    pub notice: Option<String>,
    pub copied: Option<Copied>,
    /// Devices ticked on the Send screen, by fingerprint.
    pub selected: std::collections::BTreeSet<String>,
    /// What will be sent. It stays after sending, for the next recipient.
    pub queue: Queue,
    /// "Clear history" was pressed and waits for a second click.
    pub confirm_clear: bool,
    /// Which direction the History tab shows. `None` is both.
    pub history_filter: Option<localsend_core::storage::HistoryDirection>,
    /// Translation key: why the last click on a device did nothing.
    pub hint: Option<&'static str>,
    pub probe: Option<Probe>,
    next_probe: u64,
    /// Recipients of sends the engine has not started yet.
    starting: HashSet<String>,
    /// A file dialog is open.
    pub picking: bool,
    /// Scroll position of the current screen.
    pub scroll: ScrollHandle,
    /// An invalid value in a settings field, as a translation key.
    pub settings_error: Option<(SettingsSection, &'static str)>,
    pub languages_open: bool,
    /// Unknown until the tray has started or failed.
    pub tray_available: Option<bool>,
}

impl Ui {
    pub fn is_selected(&self, session_id: &str, file_id: &str) -> bool {
        !self
            .deselected
            .contains(&(session_id.to_string(), file_id.to_string()))
    }

    /// A send to this device is starting or still running.
    pub fn is_sending(&self, snapshot: &Snapshot, fingerprint: &str) -> bool {
        self.starting.contains(fingerprint)
            || snapshot.transfers.iter().any(|t| {
                t.direction == Direction::Outgoing
                    && !t.state.is_finished()
                    && t.peer_fingerprint.as_deref() == Some(fingerprint)
            })
    }

    /// Notices that the manually entered address answered.
    fn check_probe(&mut self, snapshot: &Snapshot) {
        let Some(Probe::Connecting { host, port, .. }) = &self.probe else {
            return;
        };
        let found = snapshot
            .devices
            .iter()
            .find(|d| d.host == *host && d.port == *port);
        if let Some(device) = found {
            self.probe = Some(Probe::Connected(device.alias.clone()));
        }
    }

    pub fn selected_ids(&self, transfer: &Transfer) -> Vec<String> {
        transfer
            .files
            .iter()
            .filter(|f| self.is_selected(&transfer.session_id, &f.id))
            .map(|f| f.id.clone())
            .collect()
    }

    pub fn is_dismissed(&self, session_id: &str) -> bool {
        self.dismissed.contains(session_id)
    }

    pub fn is_wrong_pin(&self, session_id: &str) -> bool {
        self.wrong_pin.contains(session_id)
    }

    fn on_event(&mut self, event: Event, lang: Lang) {
        match event {
            Event::MessageReceived { sender_alias, text } => {
                self.next_message += 1;
                self.messages.push_front(Message {
                    id: self.next_message,
                    sender: sender_alias,
                    text,
                });
                self.messages.truncate(KEPT_MESSAGES);
            }
            Event::PinRequired {
                session_id,
                invalid,
            } => {
                self.pin.clear();
                if invalid {
                    self.wrong_pin.insert(session_id);
                } else {
                    self.wrong_pin.remove(&session_id);
                }
            }
            Event::TransferFinished { session_id, .. } => {
                self.deselected
                    .retain(|(session, _)| *session != session_id);
                self.wrong_pin.remove(&session_id);
            }
            Event::TransferStarted {
                direction: Direction::Outgoing,
                ..
            } => self.starting.clear(),
            Event::CommandFailed(error) => {
                self.starting.clear();
                match (&self.probe, error) {
                    // Shown beside the address field rather than at the top.
                    (Some(Probe::Connecting { .. }), CommandError::Network(error)) => {
                        self.probe = Some(Probe::Failed(error));
                    }
                    (_, error) => self.notice = Some(error.to_string()),
                }
            }
            Event::Stopped => self.notice = Some(tr(lang, "app.engineStopped").to_string()),
            // Everything else is already part of the snapshot.
            _ => {}
        }
    }
}

pub struct AppModel {
    pub connection: Connection,
    pub ui: Ui,
    engine: Option<EngineHandle>,
    quitting: bool,
}

impl AppModel {
    /// `started` delivers the engine once it runs.
    pub fn new(
        started: oneshot::Receiver<anyhow::Result<EngineHandle>>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            let engine = match started.await {
                Ok(Ok(engine)) => engine,
                Ok(Err(error)) => {
                    let message = format!("{error:#}");
                    tracing::error!("engine failed to start: {message}");
                    let _ = this.update(cx, |model, cx| {
                        model.connection = Connection::Failed(message);
                        cx.notify();
                    });
                    return;
                }
                Err(_) => return,
            };

            // Subscribed before the first snapshot is read, so nothing is
            // missed in between.
            let mut events = engine.events();
            let mut state = engine.state();
            if this
                .update(cx, |model, cx| {
                    model.engine = Some(engine);
                    cx.spawn(async move |this, cx| {
                        loop {
                            let event = match events.recv().await {
                                Ok(event) => event,
                                // The snapshot still has the current state.
                                Err(RecvError::Lagged(missed)) => {
                                    tracing::warn!("missed {missed} engine events");
                                    continue;
                                }
                                Err(RecvError::Closed) => break,
                            };
                            let updated = this.update(cx, |model, cx| {
                                let lang = model.lang();
                                model.ui.on_event(event, lang);
                                cx.notify();
                            });
                            if updated.is_err() {
                                break;
                            }
                        }
                    })
                    .detach();
                })
                .is_err()
            {
                return;
            }
            // Redraw on every state change until the engine or the view goes.
            loop {
                let snapshot = state.borrow_and_update().clone();
                let updated = this.update(cx, |model, cx| {
                    model.ui.check_probe(&snapshot);
                    model.connection = Connection::Ready(Box::new(snapshot));
                    cx.notify();
                });
                if updated.is_err() || state.changed().await.is_err() {
                    break;
                }
            }
        })
        .detach();

        cx.on_app_quit(|model, _| {
            let engine = model.engine.take();
            async move {
                if let Some(engine) = engine {
                    // Fails only if the engine has already stopped.
                    let _ = engine.send(Command::Shutdown).await;
                }
            }
        })
        .detach();

        Self {
            connection: Connection::Starting,
            ui: Ui::default(),
            engine: None,
            quitting: false,
        }
    }

    pub fn snapshot(&self) -> Option<&Snapshot> {
        match &self.connection {
            Connection::Ready(snapshot) => Some(snapshot),
            _ => None,
        }
    }

    /// The language to show, also before the engine runs.
    pub fn lang(&self) -> Lang {
        self.snapshot().map_or_else(Lang::system, Lang::of)
    }

    fn transfer(&self, session_id: &str) -> Option<&Transfer> {
        self.snapshot()?
            .transfers
            .iter()
            .find(|t| t.session_id == session_id)
    }

    fn send(&mut self, command: Command, cx: &mut Context<Self>) {
        let Some(engine) = self.engine.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if engine.send(command).await.is_err() {
                let _ = this.update(cx, |model, cx| {
                    let text = tr(model.lang(), "app.engineStopped");
                    model.ui.notice = Some(text.to_string());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn change_settings(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let Connection::Ready(snapshot) = &mut self.connection else {
            return;
        };
        // Applied here too, so that a second click builds on the first.
        change(&mut snapshot.settings);
        let settings = Box::new(snapshot.settings.clone());
        self.send(Command::UpdateSettings(settings), cx);
        cx.notify();
    }

    pub fn set_quick_save(&mut self, mode: QuickSave, cx: &mut Context<Self>) {
        self.change_settings(|s| s.quick_save = mode, cx);
    }

    pub fn set_theme(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.change_settings(|s| s.theme = mode, cx);
    }

    pub fn set_settings_error(
        &mut self,
        error: Option<(SettingsSection, &'static str)>,
        cx: &mut Context<Self>,
    ) {
        self.ui.settings_error = error;
        cx.notify();
    }

    pub fn toggle_languages(&mut self, cx: &mut Context<Self>) {
        self.ui.languages_open = !self.ui.languages_open;
        cx.notify();
    }

    pub fn set_tray_available(&mut self, available: bool, cx: &mut Context<Self>) {
        self.ui.tray_available = Some(available);
        cx.notify();
    }

    pub fn folder_failed(&mut self, error: &std::io::Error, cx: &mut Context<Self>) {
        let error = error.to_string();
        self.ui.notice = Some(trf(
            self.lang(),
            "app.cannotCreateFolder",
            &[("error", &error)],
        ));
        cx.notify();
    }

    /// Asks for the folder that received files are saved to.
    pub fn pick_destination(&mut self, cx: &mut Context<Self>) {
        if self.ui.picking {
            return;
        }
        self.ui.picking = true;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr(self.lang(), "app.chooseFolder").into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |model, cx| {
                model.ui.picking = false;
                match chosen {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            model.change_settings(|s| s.destination = Some(path), cx);
                        }
                    }
                    Ok(Err(error)) => {
                        let error = format!("{error:#}");
                        model.ui.notice =
                            Some(trf(model.lang(), "app.dialogFailed", &[("error", &error)]));
                    }
                    Ok(Ok(None)) | Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Stops the engine, waits for it to say goodbye to peers, then exits.
    pub fn quit(&mut self, cx: &mut Context<Self>) {
        if self.quitting {
            return;
        }
        self.quitting = true;
        let Some(engine) = self.engine.take() else {
            cx.quit();
            return;
        };
        let mut events = engine.events();
        let limit = cx.background_executor().timer(QUIT_GIVE_UP);
        cx.spawn(async move |_, cx| {
            if engine.send(Command::Shutdown).await.is_ok() {
                loop {
                    match events.recv().await {
                        Ok(Event::Stopped) | Err(RecvError::Closed) => break,
                        _ => {}
                    }
                }
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
        cx.spawn(async move |_, cx| {
            limit.await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    }

    pub fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.ui.tab = tab;
        self.ui.settings_error = None;
        self.ui.confirm_clear = false;
        cx.notify();
    }

    pub fn ask_to_clear_history(&mut self, ask: bool, cx: &mut Context<Self>) {
        self.ui.confirm_clear = ask;
        cx.notify();
    }

    pub fn clear_history(&mut self, cx: &mut Context<Self>) {
        self.ui.confirm_clear = false;
        self.send(Command::ClearHistory, cx);
        cx.notify();
    }

    pub fn remove_history_entry(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_string();
        self.send(Command::RemoveHistoryEntry { id }, cx);
    }

    pub fn toggle_file(&mut self, session_id: &str, file_id: &str, cx: &mut Context<Self>) {
        let key = (session_id.to_string(), file_id.to_string());
        if !self.ui.deselected.remove(&key) {
            self.ui.deselected.insert(key);
        }
        cx.notify();
    }

    /// Ticks every file, or none if every file is ticked already.
    pub fn toggle_all(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let Some(transfer) = self.transfer(session_id) else {
            return;
        };
        let all = self.ui.selected_ids(transfer).len() == transfer.files.len();
        let keys: Vec<_> = transfer
            .files
            .iter()
            .map(|f| (session_id.to_string(), f.id.clone()))
            .collect();
        for key in keys {
            if all {
                self.ui.deselected.insert(key);
            } else {
                self.ui.deselected.remove(&key);
            }
        }
        cx.notify();
    }

    pub fn accept(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let Some(transfer) = self.transfer(session_id) else {
            return;
        };
        let command = Command::AcceptTransfer {
            session_id: session_id.to_string(),
            file_ids: self.ui.selected_ids(transfer),
        };
        self.send(command, cx);
    }

    pub fn decline(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let session_id = session_id.to_string();
        self.send(Command::DeclineTransfer { session_id }, cx);
    }

    pub fn cancel(&mut self, session_id: &str, cx: &mut Context<Self>) {
        let session_id = session_id.to_string();
        self.send(Command::CancelSession { session_id }, cx);
    }

    pub fn submit_pin(&mut self, session_id: &str, cx: &mut Context<Self>) {
        if self.ui.pin.is_empty() {
            return;
        }
        let command = Command::SubmitPin {
            session_id: session_id.to_string(),
            pin: std::mem::take(&mut self.ui.pin),
        };
        self.send(command, cx);
        cx.notify();
    }

    pub fn add_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.ui.hint = None;
        for path in paths {
            let Some(job) = self.ui.queue.add_path(path) else {
                continue;
            };
            // Folders can be large and drives slow: never on the UI thread.
            let measured = cx.background_executor().spawn(async move {
                staging::measure(&job.path, &job.alive).map_err(|e| e.to_string())
            });
            cx.spawn(async move |this, cx| {
                let result = measured.await;
                let _ = this.update(cx, |model, cx| {
                    model.ui.queue.measured(job.id, result);
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// `false` if the text is blank.
    pub fn add_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let added = self.ui.queue.add_text(text);
        if added {
            self.ui.hint = None;
            cx.notify();
        }
        added
    }

    pub fn remove_item(&mut self, id: u64, cx: &mut Context<Self>) {
        self.ui.queue.remove(id);
        self.ui.hint = None;
        cx.notify();
    }

    pub fn clear_queue(&mut self, cx: &mut Context<Self>) {
        self.ui.queue.clear();
        self.ui.hint = None;
        cx.notify();
    }

    /// Opens the system's dialog for files, or for folders.
    pub fn pick(&mut self, folders: bool, cx: &mut Context<Self>) {
        if self.ui.picking {
            return;
        }
        self.ui.picking = true;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: !folders,
            directories: folders,
            multiple: true,
            prompt: Some(tr(self.lang(), "general.add").into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |model, cx| {
                model.ui.picking = false;
                match chosen {
                    Ok(Ok(Some(paths))) => model.add_paths(paths, cx),
                    Ok(Err(error)) => {
                        let error = format!("{error:#}");
                        model.ui.notice =
                            Some(trf(model.lang(), "app.dialogFailed", &[("error", &error)]));
                    }
                    // Closed without a choice.
                    Ok(Ok(None)) | Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn send_to(&mut self, fingerprint: &str, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let sending = self.ui.is_sending(snapshot, fingerprint);
        let totals = self.ui.queue.totals();
        self.ui.hint = if self.ui.queue.is_empty() {
            Some("app.hintEmpty")
        } else if totals.unreadable {
            Some("app.hintUnreadable")
        } else {
            None
        };
        if self.ui.hint.is_none() && !sending {
            self.ui.starting.insert(fingerprint.to_string());
            // The progress card appears at the top.
            self.ui.scroll.set_offset(point(px(0.), px(0.)));
            let command = Command::Send {
                fingerprint: fingerprint.to_string(),
                items: self.ui.queue.send_items(),
                pin: None,
            };
            self.send(command, cx);
        }
        cx.notify();
    }

    pub fn filter_history(
        &mut self,
        filter: Option<localsend_core::storage::HistoryDirection>,
        cx: &mut Context<Self>,
    ) {
        self.ui.history_filter = filter;
        cx.notify();
    }

    pub fn toggle_selected(&mut self, fingerprint: &str, cx: &mut Context<Self>) {
        if !self.ui.selected.remove(fingerprint) {
            self.ui.selected.insert(fingerprint.to_string());
        }
        self.ui.hint = None;
        cx.notify();
    }

    /// Sends the queue to every ticked device that is still listed.
    pub fn send_to_selected(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let targets: Vec<String> = recipients(snapshot)
            .into_iter()
            .map(|r| r.fingerprint)
            .filter(|f| self.ui.selected.contains(f))
            .collect();
        for fingerprint in targets {
            self.send_to(&fingerprint, cx);
        }
    }

    pub fn toggle_favorite(&mut self, fingerprint: &str, cx: &mut Context<Self>) {
        let Some(recipient) = self.snapshot().and_then(|s| {
            recipients(s)
                .into_iter()
                .find(|r| r.fingerprint == fingerprint)
        }) else {
            return;
        };
        let command = if recipient.favorite {
            Command::RemoveFavorite {
                fingerprint: recipient.fingerprint,
            }
        } else {
            Command::AddFavorite(recipient.to_favorite())
        };
        self.send(command, cx);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.send(Command::RefreshDevices, cx);
    }

    pub fn scan(&mut self, cx: &mut Context<Self>) {
        self.send(Command::ScanNetwork, cx);
    }

    /// Connects to a typed address.
    pub fn probe(&mut self, input: &str, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let address = match address::parse(input, snapshot.settings.port) {
            Ok(address) => address,
            Err(error) => {
                self.ui.probe = Some(Probe::Failed(tr(self.lang(), error).to_string()));
                cx.notify();
                return;
            }
        };
        let own_port = matches!(
            snapshot.server,
            ServerStatus::Running { port } if port == address.port
        );
        let own_host = address.host == "localhost"
            || address.host.parse::<IpAddr>().is_ok_and(|ip| {
                ip.is_loopback() || snapshot.local_ips.iter().any(|own| *own == ip)
            });
        if own_port && own_host {
            let text = tr(self.lang(), "app.ownDevice");
            self.ui.probe = Some(Probe::Failed(text.to_string()));
            cx.notify();
            return;
        }
        self.ui.next_probe += 1;
        let id = self.ui.next_probe;
        self.ui.probe = Some(Probe::Connecting {
            id,
            host: address.host.clone(),
            port: address.port,
        });
        let command = Command::ProbeDevice {
            host: address.host,
            port: address.port,
            protocol: address.protocol,
        };
        self.send(command, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PROBE_GIVE_UP).await;
            let _ = this.update(cx, |model, cx| {
                if matches!(model.ui.probe, Some(Probe::Connecting { id: now, .. }) if now == id) {
                    let text = tr(model.lang(), "app.noAnswer");
                    model.ui.probe = Some(Probe::Failed(text.to_string()));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn dismiss_transfer(&mut self, session_id: &str, cx: &mut Context<Self>) {
        self.ui.dismissed.insert(session_id.to_string());
        cx.notify();
    }

    pub fn dismiss_message(&mut self, id: u64, cx: &mut Context<Self>) {
        self.ui.messages.retain(|m| m.id != id);
        cx.notify();
    }

    pub fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        self.ui.notice = None;
        cx.notify();
    }

    pub fn copy(&mut self, what: Copied, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.ui.copied = Some(what);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED_FEEDBACK).await;
            let _ = this.update(cx, |model, cx| {
                if model.ui.copied == Some(what) {
                    model.ui.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

/// The request the user has to answer now, and how many are waiting.
pub fn pending_request(snapshot: &Snapshot) -> (Option<&Transfer>, usize) {
    let mut waiting = snapshot
        .transfers
        .iter()
        .filter(|t| t.direction == Direction::Incoming && t.state == TransferState::Waiting);
    let first = waiting.next();
    let total = usize::from(first.is_some()) + waiting.count();
    (first, total)
}

/// The outgoing transfer that waits for a PIN.
pub fn pin_request(snapshot: &Snapshot) -> Option<&Transfer> {
    snapshot
        .transfers
        .iter()
        .find(|t| t.state == TransferState::PinRequired)
}
