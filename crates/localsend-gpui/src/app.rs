//! Application lifecycle and the model that mirrors the engine's state.

use crate::address;
use crate::devices::recipients;
use crate::i18n::{Lang, tr, trf};
use crate::ipc::IpcAction;
use crate::staging::{self, Queue};
use crate::tailscale::{self, Job, PEER_PORT, PeerSend, Progress, TailscaleState, TailscaleUi};
use crate::updater::{self, UpdateStatus};
use crate::views::SettingsSection;
use gpui::{ClipboardItem, Context, PathPromptOptions, ScrollHandle, point, px};
use localsend_core::engine::ServerStatus;
use localsend_core::engine::{
    Command, CommandError, Direction, EngineHandle, Event, SendItem, Snapshot, Transfer,
    TransferState,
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
/// Explorer starts one process per selected file: wait for the rest of them.
const SEND_BATCH: Duration = Duration::from_millis(1000);
/// How long discovery may take to find the target of `--send-to`.
const FIND_GIVE_UP: Duration = Duration::from_secs(30);
/// Leaves startup alone before asking GitHub for a newer release.
#[cfg(not(test))]
const UPDATE_CHECK_DELAY: Duration = Duration::from_secs(4);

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
    Tailscale,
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

/// A `--send-to` request that waits for its batch, its peer, or its turn.
pub struct PendingSend {
    /// A fingerprint or a host.
    pub target: String,
    pub paths: Vec<PathBuf>,
    /// Counts additions, so only the last one's timer ends the batch.
    generation: u64,
    ready: bool,
    probed: bool,
}

/// The fingerprint of the listed device that `target` names.
fn resolve(snapshot: &Snapshot, target: &str) -> Option<String> {
    let devices = &snapshot.devices;
    devices
        .iter()
        .find(|d| d.fingerprint == target)
        .or_else(|| {
            devices
                .iter()
                .find(|d| d.host == target || format!("{}:{}", d.host, d.port) == target)
        })
        .map(|d| d.fingerprint.clone())
}

/// Whether `target` is worth connecting to, rather than a fingerprint.
fn is_host(target: &str) -> bool {
    target.len() < 32 || !target.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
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
    pub category: usize,
    pub celebration: Option<i16>,
    pub preview: bool,
    pub pending_https: Option<bool>,
    pub language_cursor: usize,
    pub language_scroll: ScrollHandle,
    pub tailscale: TailscaleUi,
    /// Unknown until the tray has started or failed.
    pub tray_available: Option<bool>,
    pub pending: Vec<PendingSend>,
    pub update: UpdateStatus,
    pub phase: Option<updater::Phase>,
    cancel: Option<oneshot::Sender<()>>,
    cancelling: bool,
    /// The version whose banner was closed with "Later".
    pub update_dismissed: Option<String>,
    /// The running check was asked for, so its failure is shown.
    update_manual: bool,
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
            // A Tailscale send that got no answer says so on its own card.
            Event::CommandFailed(CommandError::Network(error))
                if self.tailscale.fail_send(&error) => {}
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
            let mut awaiting_startup = true;
            // Redraw on every state change until the engine or the view goes.
            loop {
                let snapshot = state.borrow_and_update().clone();
                let updated = this.update(cx, |model, cx| {
                    if awaiting_startup && matches!(snapshot.server, ServerStatus::Running { .. }) {
                        awaiting_startup = false;
                        if updater::confirm_startup() {
                            model.ui.update = UpdateStatus::Updated;
                        }
                    }
                    model.ui.check_probe(&snapshot);
                    model.connection = Connection::Ready(Box::new(snapshot));
                    model.deliver_tailscale_sends(cx);
                    model.deliver_pending_sends(cx);
                    if matches!(model.ui.phase, Some(updater::Phase::Waiting(_))) {
                        model.install_update(cx);
                    }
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

        #[cfg(not(test))]
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let now = jiff::Zoned::now();
            let preview = std::env::var_os("VELOCITY_PREVIEW_NEW_YEAR").is_some();
            if preview || (now.month() == 1 && now.day() <= 3) {
                let _ = this.update(cx, |model, cx| {
                    model.ui.preview = preview;
                    model.ui.celebration = Some(now.year());
                    cx.notify();
                });
            }
        })
        .detach();

        // Tests must not reach the network.
        #[cfg(not(test))]
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UPDATE_CHECK_DELAY).await;
            let _ = this.update(cx, |model, cx| model.start_update_check(cx));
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

    pub fn download(&mut self, cx: &mut Context<Self>) {
        let UpdateStatus::Available(release) = &self.ui.update else {
            return;
        };
        if self.ui.cancelling || self.ui.cancel.is_some() || release.package.is_none() {
            return;
        }
        let (cancel, mut events) = updater::download(release.clone());
        self.ui.cancel = Some(cancel);
        self.ui.phase = Some(updater::Phase::Downloading(0));
        cx.notify();
        cx.spawn(async move |this, cx| {
            while let Some(phase) = events.recv().await {
                if this
                    .update(cx, |m, cx| {
                        if !m.ui.cancelling {
                            m.ui.phase = Some(phase);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |m, cx| {
                m.ui.cancel = None;
                m.ui.cancelling = false;
                if matches!(
                    m.ui.phase,
                    Some(updater::Phase::Downloading(_) | updater::Phase::Verifying)
                ) {
                    m.ui.phase = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn cancel_update(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.ui.cancel.take() {
            let _ = cancel.send(());
            self.ui.cancelling = true;
        }
        self.ui.phase = None;
        cx.notify();
    }
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        use updater::Phase;
        let (Some(Phase::Ready(file) | Phase::Waiting(file)), UpdateStatus::Available(release)) =
            (&self.ui.phase, &self.ui.update)
        else {
            return;
        };
        if !self.ui.starting.is_empty()
            || self
                .snapshot()
                .is_none_or(|s| s.transfers.iter().any(|t| !t.state.is_finished()))
        {
            self.ui.phase = Some(Phase::Waiting(file.clone()));
            cx.notify();
            return;
        }
        match updater::restart(file, &release.version) {
            Ok(()) => {
                // Windows cannot remove a running executable. Keep the staged files for the worker.
                if let Some(Phase::Ready(file) | Phase::Waiting(file)) = self.ui.phase.take()
                    && let Ok(verified) = std::sync::Arc::try_unwrap(file)
                {
                    let _ = verified.folder.keep();
                }
                self.quit(cx);
            }
            Err(error) => {
                self.ui.phase = Some(Phase::Error(error.to_string()));
                cx.notify();
            }
        }
    }

    /// A check the user asked for, which reports failures.
    pub fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        // Also turns a silent check that is still running into a loud one.
        if matches!(self.ui.phase, Some(updater::Phase::Error(_))) {
            self.ui.phase = None;
        }
        self.ui.update_manual = true;
        self.start_update_check(cx);
    }

    fn start_update_check(&mut self, cx: &mut Context<Self>) {
        if self.ui.cancelling
            || self.ui.phase.is_some()
            || self.ui.update == UpdateStatus::Checking
            || (self.ui.update == UpdateStatus::Updated && !self.ui.update_manual)
        {
            return;
        }
        let previous = std::mem::replace(&mut self.ui.update, UpdateStatus::Checking);
        cx.notify();
        let result = updater::check();
        cx.spawn(async move |this, cx| {
            let result = result.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update(cx, |model, cx| {
                let manual = std::mem::take(&mut model.ui.update_manual);
                model.ui.update = match result {
                    Ok(status) => status,
                    Err(error) => {
                        tracing::warn!("update check failed: {error}");
                        if manual {
                            UpdateStatus::Failed(error)
                        } else {
                            previous
                        }
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn dismiss_update(&mut self, cx: &mut Context<Self>) {
        if let UpdateStatus::Available(release) = &self.ui.update {
            self.ui.update_dismissed = Some(release.version.clone());
            cx.notify();
        }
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
        self.ui.language_cursor = 0;
        self.ui.language_scroll.set_offset(Default::default());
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
        self.ui.languages_open = false;
        self.ui.scroll.set_offset(Default::default());
        self.ui.settings_error = None;
        self.ui.confirm_clear = false;
        if tab == Tab::Tailscale {
            self.check_tailscale(cx);
        }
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

    /// Carries out what a command line, ours or a second copy's, asked for.
    pub fn handle_ipc(&mut self, action: IpcAction, cx: &mut Context<Self>) {
        match action {
            IpcAction::Activate => {}
            IpcAction::QueuePaths { paths } => {
                self.show_tab(Tab::Send, cx);
                self.add_paths(paths, cx);
            }
            IpcAction::SendPathsToPeer { target, paths } => {
                self.show_tab(Tab::Send, cx);
                self.add_paths(paths.clone(), cx);
                self.queue_send(target, paths, cx);
            }
        }
    }

    /// Only these paths are sent, never whatever else is in the queue.
    fn queue_send(&mut self, target: String, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let found = self.ui.pending.iter().position(|p| p.target == target);
        let new = found.is_none();
        let at = found.unwrap_or_else(|| {
            self.ui.pending.push(PendingSend {
                target: target.clone(),
                paths: Vec::new(),
                generation: 0,
                ready: false,
                probed: false,
            });
            self.ui.pending.len() - 1
        });
        let pending = &mut self.ui.pending[at];
        for path in paths {
            if !pending.paths.contains(&path) {
                pending.paths.push(path);
            }
        }
        pending.generation += 1;
        pending.ready = false;
        let generation = pending.generation;
        let key = target.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEND_BATCH).await;
            let _ = this.update(cx, |model, cx| {
                let pending = model.ui.pending.iter_mut().find(|p| p.target == key);
                if let Some(pending) = pending.filter(|p| p.generation == generation) {
                    pending.ready = true;
                    model.deliver_pending_sends(cx);
                }
            });
        })
        .detach();
        if new {
            self.give_up_later(target, cx);
        }
    }

    fn give_up_later(&mut self, target: String, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIND_GIVE_UP).await;
            let _ = this.update(cx, |model, cx| {
                let Some(at) = model.ui.pending.iter().position(|p| p.target == target) else {
                    return;
                };
                let snapshot = model.snapshot();
                if snapshot.is_some_and(|s| resolve(s, &target).is_some()) {
                    // Found, and waiting for the running send to finish.
                    return;
                }
                let favorite = snapshot.is_some_and(|s| s.favorites.get(&target).is_some());
                let pending = model.ui.pending.remove(at);
                if favorite {
                    // The engine knows a favorite's last address.
                    model.send_paths(target.clone(), pending.paths, cx);
                } else {
                    let name: String = target.chars().take(16).collect();
                    let args = [("peer", name.as_str())];
                    model.ui.notice = Some(trf(model.lang(), "explorer.peerNotFound", &args));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts the `--send-to` requests whose peer is there and free.
    fn deliver_pending_sends(&mut self, cx: &mut Context<Self>) {
        let mut at = 0;
        while at < self.ui.pending.len() {
            let Some(snapshot) = self.snapshot() else {
                return;
            };
            let pending = &self.ui.pending[at];
            let found = resolve(snapshot, &pending.target);
            match found {
                Some(fingerprint) if pending.ready => {
                    if self.ui.is_sending(snapshot, &fingerprint) {
                        at += 1;
                    } else {
                        let pending = self.ui.pending.remove(at);
                        self.send_paths(fingerprint, pending.paths, cx);
                    }
                }
                None if !pending.probed && is_host(&pending.target) => {
                    let address = address::parse(&pending.target, snapshot.settings.port);
                    self.ui.pending[at].probed = true;
                    if let Ok(address) = address {
                        let command = Command::ProbeDevice {
                            host: address.host,
                            port: address.port,
                            protocol: address.protocol,
                        };
                        self.send(command, cx);
                    }
                    at += 1;
                }
                _ => at += 1,
            }
        }
    }

    fn send_paths(&mut self, fingerprint: String, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let items: Vec<SendItem> = paths
            .into_iter()
            .filter(|p| p.exists())
            .map(SendItem::Path)
            .collect();
        if items.is_empty() {
            self.ui.notice = Some(tr(self.lang(), "explorer.missing").to_string());
        } else {
            self.start_send(fingerprint, items, cx);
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

    /// Whether the queue can be sent. If not, the hint says why.
    fn check_queue(&mut self) -> bool {
        let totals = self.ui.queue.totals();
        self.ui.hint = if self.ui.queue.is_empty() {
            Some("app.hintEmpty")
        } else if totals.unreadable {
            Some("app.hintUnreadable")
        } else {
            None
        };
        self.ui.hint.is_none()
    }

    pub fn send_to(&mut self, fingerprint: &str, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let sending = self.ui.is_sending(snapshot, fingerprint);
        if self.check_queue() && !sending {
            self.start_send(fingerprint.to_string(), self.ui.queue.send_items(), cx);
        }
        cx.notify();
    }

    fn start_send(&mut self, fingerprint: String, items: Vec<SendItem>, cx: &mut Context<Self>) {
        self.ui.starting.insert(fingerprint.clone());
        // The progress card appears at the top.
        self.ui.scroll.set_offset(point(px(0.), px(0.)));
        let command = Command::Send {
            fingerprint,
            items,
            pin: None,
        };
        self.send(command, cx);
    }

    /// Sends the queue to a Tailscale address, connecting to it first if needed.
    pub fn send_to_tailscale(&mut self, ip: &str, cx: &mut Context<Self>) {
        let waiting = matches!(
            self.ui.tailscale.sends.get(ip),
            Some(PeerSend::Connecting { .. })
        );
        if waiting || self.snapshot().is_none() {
            return;
        }
        if !self.check_queue() {
            cx.notify();
            return;
        }
        let known = self.snapshot().and_then(|s| {
            s.devices
                .iter()
                .find(|d| d.host == ip && d.port == PEER_PORT)
                .map(|d| d.fingerprint.clone())
        });
        if let Some(fingerprint) = known {
            self.ui.tailscale.sends.remove(ip);
            self.send_to(&fingerprint, cx);
            return;
        }
        self.ui.tailscale.next_send += 1;
        let id = self.ui.tailscale.next_send;
        // Taken now, so that later changes to the queue do not travel.
        let items = self.ui.queue.send_items();
        let send = PeerSend::Connecting { id, items };
        self.ui.tailscale.sends.insert(ip.to_string(), send);
        let command = Command::ProbeDevice {
            host: ip.to_string(),
            port: PEER_PORT,
            protocol: None,
        };
        self.send(command, cx);
        let ip = ip.to_string();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PROBE_GIVE_UP).await;
            let _ = this.update(cx, |model, cx| {
                let text = tr(model.lang(), "app.noAnswer").to_string();
                let send = model.ui.tailscale.sends.get_mut(&ip);
                if let Some(send) = send
                    && matches!(send, PeerSend::Connecting { id: now, .. } if *now == id)
                {
                    *send = PeerSend::Failed(text);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Starts the sends whose peer has answered.
    fn deliver_tailscale_sends(&mut self, cx: &mut Context<Self>) {
        let Connection::Ready(snapshot) = &self.connection else {
            return;
        };
        let answered: Vec<(String, String)> = snapshot
            .devices
            .iter()
            .filter(|d| d.port == PEER_PORT)
            .filter(|d| {
                matches!(
                    self.ui.tailscale.sends.get(&d.host),
                    Some(PeerSend::Connecting { .. })
                )
            })
            .map(|d| (d.host.clone(), d.fingerprint.clone()))
            .collect();
        for (ip, fingerprint) in answered {
            if let Some(PeerSend::Connecting { items, .. }) = self.ui.tailscale.sends.remove(&ip) {
                self.start_send(fingerprint, items, cx);
            }
        }
    }

    /// Asks Tailscale for its state. The last answer stays on screen meanwhile.
    pub fn check_tailscale(&mut self, cx: &mut Context<Self>) {
        if self.ui.tailscale.probing {
            return;
        }
        self.ui.tailscale.probing = true;
        let detect = self.ui.tailscale.detect;
        let found = cx.background_executor().spawn(async move { detect() });
        cx.spawn(async move |this, cx| {
            let state = found.await;
            let _ = this.update(cx, |model, cx| {
                model.ui.tailscale.probing = false;
                if matches!(state, TailscaleState::Running { .. }) {
                    model.ui.tailscale.failure = None;
                    model.ui.tailscale.log.clear();
                }
                model.ui.tailscale.state = state;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn open_tailscale(&mut self, cx: &mut Context<Self>) {
        let TailscaleState::StoppedOrLoggedOut { cli_path, .. } = &self.ui.tailscale.state else {
            return;
        };
        if self.ui.tailscale.job.is_none() {
            let progress = tailscale::launch(cli_path);
            self.follow_tailscale(Job::Opening, progress, cx);
        }
    }

    pub fn install_tailscale(&mut self, cx: &mut Context<Self>) {
        if self.ui.tailscale.job.is_none() {
            self.follow_tailscale(Job::Installing, tailscale::install(), cx);
        }
    }

    /// Shows a job's output, then looks again.
    fn follow_tailscale(
        &mut self,
        job: Job,
        mut progress: tokio::sync::mpsc::UnboundedReceiver<Progress>,
        cx: &mut Context<Self>,
    ) {
        self.ui.tailscale.job = Some(job);
        self.ui.tailscale.failure = None;
        self.ui.tailscale.log.clear();
        cx.spawn(async move |this, cx| {
            while let Some(step) = progress.recv().await {
                let updated = this.update(cx, |model, cx| {
                    match step {
                        Progress::Line(line) => {
                            // `tailscale up` asks for a login this way.
                            if job == Job::Opening
                                && let Some(at) = line.find("https://login.tailscale.com/")
                                && let Some(url) = line[at..].split_whitespace().next()
                            {
                                cx.open_url(url);
                            }
                            model.ui.tailscale.push_log(line);
                        }
                        Progress::Done(result) => {
                            model.ui.tailscale.job = None;
                            model.ui.tailscale.failure = result.err();
                            model.check_tailscale(cx);
                        }
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
            if job != Job::Opening {
                return;
            }
            // The app needs a moment to connect.
            for seconds in [2, 3, 5, 10] {
                cx.background_executor()
                    .timer(Duration::from_secs(seconds))
                    .await;
                let running = this.update(cx, |model, cx| {
                    let running =
                        matches!(model.ui.tailscale.state, TailscaleState::Running { .. });
                    if !running {
                        model.check_tailscale(cx);
                    }
                    running
                });
                if running.unwrap_or(true) {
                    return;
                }
            }
        })
        .detach();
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
            || address
                .host
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.is_loopback() || snapshot.local_ips.contains(&ip));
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
