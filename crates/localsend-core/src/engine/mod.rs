//! The boundary between a UI and the library.
//!
//! A UI sends [`Command`]s over a bounded `mpsc` channel, watches the latest
//! [`Snapshot`] through `watch`, and receives one-off [`Event`]s through
//! `broadcast`. State lives in the snapshot, so a slow UI that misses events
//! never ends up showing stale data. All three channel types can be awaited
//! from any executor, not only tokio's.
//!
//! One task owns all state. Network work runs in spawned tasks that report
//! back through an internal channel.

mod command;
mod devices;
mod event;
mod files;
mod receive;
mod send;
mod types;

pub use command::{Command, SendItem};
pub use event::{CommandError, Event};
pub use types::{
    Device, Direction, EngineOptions, FileState, IncomingRequest, Peer, Progress, ServerStatus,
    Transfer, TransferFile, TransferState,
};

use crate::discovery::{DiscoveryEvent, DiscoveryHandle};
use crate::http::server::v2::ServerEventV2;
use crate::http::server::ServerHandle;
use crate::identity::Identity;
use crate::paths::AppPaths;
use crate::settings::Settings;
use crate::storage::{Favorites, History, HistoryEntry, Persisted, StorageError};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

const COMMAND_CAPACITY: usize = 64;
const EVENT_CAPACITY: usize = 1024;
const INTERNAL_CAPACITY: usize = 256;
const KEPT_TRANSFERS: usize = 20;

/// Everything a UI needs to draw itself.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub fingerprint: String,
    pub settings: Settings,
    pub favorites: Favorites,
    pub history: History,
    pub server: ServerStatus,
    /// Display addresses of the interfaces in use.
    pub local_ips: Vec<std::net::IpAddr>,
    pub devices: Vec<Device>,
    /// A refresh or subnet scan is still running.
    pub scanning: bool,
    /// Oldest first.
    pub transfers: Vec<Transfer>,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("device identity: {0:#}")]
    Identity(anyhow::Error),
    #[error("startup task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
}

#[derive(Debug, thiserror::Error)]
#[error("the engine has stopped")]
pub struct EngineStopped;

#[derive(Clone, Debug)]
pub struct EngineHandle {
    commands: mpsc::Sender<Command>,
    events: broadcast::Sender<Event>,
    state: watch::Receiver<Snapshot>,
}

impl EngineHandle {
    pub async fn send(&self, command: Command) -> Result<(), EngineStopped> {
        self.commands.send(command).await.map_err(|_| EngineStopped)
    }

    /// Events emitted from now on. Subscribe before sending the command whose
    /// outcome matters.
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub fn state(&self) -> watch::Receiver<Snapshot> {
        self.state.clone()
    }
}

/// Results reported by spawned tasks.
enum Msg {
    Probed {
        result: Result<Device, String>,
        /// Whether the user asked for this probe.
        manual: bool,
    },
    Receive(receive::Report),
    Send(send::Report),
    ScanFinished,
}

pub struct Engine {
    paths: AppPaths,
    options: EngineOptions,
    identity: Identity,
    snapshot: Snapshot,
    events: broadcast::Sender<Event>,
    state: watch::Sender<Snapshot>,
    msg_tx: mpsc::Sender<Msg>,

    server: Option<ServerHandle>,
    server_stop: Option<oneshot::Sender<()>>,
    server_rx: Option<mpsc::Receiver<ServerEventV2>>,
    discovery: Option<Arc<DiscoveryHandle>>,
    discovery_stop: Option<oneshot::Sender<()>>,
    discovery_rx: Option<mpsc::Receiver<DiscoveryEvent>>,

    last_seen: HashMap<String, Instant>,
    incoming: HashMap<String, receive::Job>,
    outgoing: HashMap<String, send::Job>,
    /// Refreshes and scans still running.
    scans: usize,
}

enum Input {
    Command(Option<Command>),
    Server(Option<ServerEventV2>),
    Discovery(Option<DiscoveryEvent>),
    Msg(Msg),
    Tick,
}

async fn recv_optional<T>(receiver: &mut Option<mpsc::Receiver<T>>) -> Option<T> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

impl Engine {
    /// Loads persisted state, starts the server and discovery, and spawns the
    /// engine on the current tokio runtime. The task ends on
    /// [`Command::Shutdown`] or when every handle is dropped.
    pub async fn start(paths: AppPaths) -> Result<(EngineHandle, JoinHandle<()>), StartError> {
        Self::start_with(paths, EngineOptions::default()).await
    }

    pub async fn start_with(
        paths: AppPaths,
        options: EngineOptions,
    ) -> Result<(EngineHandle, JoinHandle<()>), StartError> {
        let load_paths = paths.clone();
        let (identity, snapshot) =
            tokio::task::spawn_blocking(move || Self::load(&load_paths)).await??;

        let (command_tx, command_rx) = mpsc::channel(COMMAND_CAPACITY);
        let (event_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let (state_tx, state_rx) = watch::channel(snapshot.clone());
        let (msg_tx, msg_rx) = mpsc::channel(INTERNAL_CAPACITY);

        let mut engine = Engine {
            paths,
            options,
            identity,
            snapshot,
            events: event_tx.clone(),
            state: state_tx,
            msg_tx,
            server: None,
            server_stop: None,
            server_rx: None,
            discovery: None,
            discovery_stop: None,
            discovery_rx: None,
            last_seen: HashMap::new(),
            incoming: HashMap::new(),
            outgoing: HashMap::new(),
            scans: 0,
        };
        engine.start_server().await;
        engine.start_discovery().await;
        engine.refresh_devices();
        engine.refresh_local_ips();
        engine.publish();

        let handle = EngineHandle {
            commands: command_tx,
            events: event_tx,
            state: state_rx,
        };
        Ok((handle, tokio::spawn(engine.run(command_rx, msg_rx))))
    }

    fn load(paths: &AppPaths) -> Result<(Identity, Snapshot), StartError> {
        let dir = &paths.data_dir;
        let settings = Settings::load(dir)?;
        // Written at once so that the random alias stays the same.
        if !dir.join(Settings::FILE_NAME).exists() {
            settings.save(dir)?;
        }
        let identity = Identity::load_or_generate(dir).map_err(StartError::Identity)?;
        let snapshot = Snapshot {
            fingerprint: identity.fingerprint().to_string(),
            settings,
            favorites: Favorites::load(dir)?,
            history: History::load(dir)?,
            server: ServerStatus::Stopped,
            local_ips: Vec::new(),
            devices: Vec::new(),
            scanning: false,
            transfers: Vec::new(),
        };
        Ok((identity, snapshot))
    }

    async fn run(mut self, mut commands: mpsc::Receiver<Command>, mut msgs: mpsc::Receiver<Msg>) {
        let mut tick = tokio::time::interval(self.options.presence_interval);
        loop {
            // Biased: server events (cancellations above all) go before task reports.
            let input = tokio::select! {
                biased;
                command = commands.recv() => Input::Command(command),
                event = recv_optional(&mut self.server_rx) => Input::Server(event),
                event = recv_optional(&mut self.discovery_rx) => Input::Discovery(event),
                Some(msg) = msgs.recv() => Input::Msg(msg),
                _ = tick.tick() => Input::Tick,
            };
            match input {
                Input::Command(None) | Input::Command(Some(Command::Shutdown)) => break,
                Input::Command(Some(command)) => {
                    if let Err(error) = self.handle(command).await {
                        tracing::warn!("command failed: {error}");
                        self.emit(Event::CommandFailed(error));
                    }
                }
                Input::Server(Some(event)) => self.on_server_event(event).await,
                Input::Server(None) => self.server_rx = None,
                Input::Discovery(Some(event)) => self.on_discovery_event(event),
                Input::Discovery(None) => self.discovery_rx = None,
                Input::Msg(Msg::Probed { result, manual }) => self.on_probed(result, manual),
                Input::Msg(Msg::Receive(receive::Report::Notified { session_id })) => {
                    if let Some(server) = &self.server {
                        server.cancel_v2_session(&session_id).await;
                    }
                }
                Input::Msg(Msg::Receive(report)) => self.on_receive_report(report),
                Input::Msg(Msg::Send(report)) => self.on_send_report(report),
                Input::Msg(Msg::ScanFinished) => self.on_scan_finished(),
                Input::Tick => {
                    self.refresh_local_ips();
                    self.check_presence();
                    self.check_idle().await;
                }
            }
            self.publish();
        }

        let active: Vec<String> = self
            .snapshot
            .transfers
            .iter()
            .filter(|t| !t.state.is_finished())
            .map(|t| t.session_id.clone())
            .collect();
        for id in active {
            let _ = self.cancel_session(&id).await;
        }
        self.stop_discovery().await;
        self.stop_server().await;
        self.snapshot.server = ServerStatus::Stopped;
        self.emit(Event::Stopped);
    }

    fn publish(&self) {
        self.state.send_replace(self.snapshot.clone());
    }

    /// Publishes first, so that whoever sees the event sees the new state too.
    fn emit(&self, event: Event) {
        self.publish();
        // No subscriber is not an error.
        let _ = self.events.send(event);
    }

    async fn handle(&mut self, command: Command) -> Result<(), CommandError> {
        let dir = self.paths.data_dir.clone();
        match command {
            Command::UpdateSettings(settings) => self.update_settings(*settings).await?,
            Command::AddFavorite(favorite) => {
                let mut favorites = self.snapshot.favorites.clone();
                favorites.upsert(favorite);
                favorites.save(&dir).map_err(storage_error)?;
                self.snapshot.favorites = favorites;
                self.mark_favorites();
                self.probe_favorites();
            }
            Command::RemoveFavorite { fingerprint } => {
                let mut favorites = self.snapshot.favorites.clone();
                if !favorites.remove(&fingerprint) {
                    return Err(CommandError::NotFound(fingerprint));
                }
                favorites.save(&dir).map_err(storage_error)?;
                self.snapshot.favorites = favorites;
                self.mark_favorites();
            }
            Command::RemoveHistoryEntry { id } => {
                let mut history = self.snapshot.history.clone();
                if !history.remove(&id) {
                    return Err(CommandError::NotFound(id));
                }
                history.save(&dir).map_err(storage_error)?;
                self.snapshot.history = history;
            }
            Command::ClearHistory => {
                let history = History::default();
                history.save(&dir).map_err(storage_error)?;
                self.snapshot.history = history;
            }
            Command::RefreshDevices => self.refresh_devices(),
            Command::ScanNetwork => self.scan_network(),
            Command::ProbeDevice {
                host,
                port,
                protocol,
            } => self.probe(host, port, protocol, true),
            Command::Send {
                fingerprint,
                items,
                pin,
            } => self.start_send(&fingerprint, items, pin)?,
            Command::SubmitPin { session_id, pin } => self.submit_pin(&session_id, pin)?,
            Command::AcceptTransfer {
                session_id,
                file_ids,
            } => self.accept(&session_id, file_ids)?,
            Command::DeclineTransfer { session_id } => self.decline(&session_id)?,
            Command::CancelSession { session_id } => self.cancel_session(&session_id).await?,
            // Handled by `run`.
            Command::Shutdown => {}
        }
        Ok(())
    }

    async fn update_settings(&mut self, new: Settings) -> Result<(), CommandError> {
        new.validate()?;
        let old = &self.snapshot.settings;
        let identity = old.alias != new.alias
            || old.device_model != new.device_model
            || old.device_type != new.device_type
            || old.port != new.port
            || old.https != new.https;
        let server = identity
            || old.receive_pin != new.receive_pin
            || old.verify_checksums != new.verify_checksums
            || old.preserve_timestamps != new.preserve_timestamps;
        let discovery = identity
            || old.multicast_group != new.multicast_group
            || old.multicast_group_v6 != new.multicast_group_v6
            || old.network_whitelist != new.network_whitelist
            || old.network_blacklist != new.network_blacklist
            || old.discovery_timeout_ms != new.discovery_timeout_ms;
        // Restarting the server would drop the sessions it is serving.
        if server && !self.incoming.is_empty() {
            return Err(CommandError::Busy);
        }
        new.save(&self.paths.data_dir).map_err(storage_error)?;
        self.snapshot.settings = new;
        if discovery {
            self.refresh_local_ips();
        }
        if server {
            self.stop_server().await;
            self.start_server().await;
        }
        // The announced port follows the server, so restart after it.
        if discovery || server {
            self.stop_discovery().await;
            self.start_discovery().await;
            self.refresh_devices();
        }
        Ok(())
    }

    fn add_transfer(&mut self, transfer: Transfer) {
        let transfers = &mut self.snapshot.transfers;
        transfers.push(transfer);
        while transfers.len() > KEPT_TRANSFERS {
            match transfers.iter().position(|t| t.state.is_finished()) {
                Some(index) => {
                    transfers.remove(index);
                }
                None => break,
            }
        }
    }

    fn transfer_mut(&mut self, id: &str) -> Option<&mut Transfer> {
        self.snapshot
            .transfers
            .iter_mut()
            .find(|t| t.session_id == id)
    }

    /// Updates the byte counters of one file and reports them.
    fn progress(&mut self, id: &str, file_id: &str, bytes: u64, elapsed: std::time::Duration) {
        let Some(transfer) = self.transfer_mut(id) else {
            return;
        };
        if transfer.state.is_finished() {
            return;
        }
        let Some(file) = transfer.files.iter_mut().find(|f| f.id == file_id) else {
            return;
        };
        file.bytes = bytes;
        file.state = FileState::Transferring;
        let file_size = file.size;
        transfer.bytes_done = transfer.files.iter().map(|f| f.bytes).sum();
        let seconds = elapsed.as_secs_f64().max(0.001);
        transfer.bytes_per_second = (transfer.bytes_done as f64 / seconds) as u64;
        let progress = Progress {
            session_id: id.to_string(),
            direction: transfer.direction,
            file_id: file_id.to_string(),
            file_bytes: bytes,
            file_size,
            bytes_done: transfer.bytes_done,
            bytes_total: transfer.bytes_total,
            bytes_per_second: transfer.bytes_per_second,
        };
        self.emit(Event::TransferProgress(progress));
    }

    /// Moves a transfer to its final state, once.
    fn finish(&mut self, id: &str, state: TransferState) {
        let Some(transfer) = self.transfer_mut(id) else {
            return;
        };
        if transfer.state.is_finished() {
            return;
        }
        transfer.state = state.clone();
        for file in &mut transfer.files {
            if matches!(file.state, FileState::Queued | FileState::Transferring) {
                file.state = match &state {
                    TransferState::Completed | TransferState::Declined => FileState::Skipped,
                    TransferState::Failed(error) => FileState::Failed(error.clone()),
                    _ => FileState::Failed("cancelled".to_string()),
                };
            }
        }
        let direction = transfer.direction;
        // Recorded before the event, so that its snapshot has the history.
        match direction {
            Direction::Incoming => {
                self.incoming.remove(id);
                self.record_failures(id);
            }
            Direction::Outgoing => {
                if let Some(job) = self.outgoing.remove(id) {
                    self.record_outgoing(id, job);
                }
            }
        }
        self.emit(Event::TransferFinished {
            session_id: id.to_string(),
            direction,
            state,
        });
    }

    /// Adds entries, in the given order, and saves once.
    fn push_history(&mut self, entries: impl IntoIterator<Item = HistoryEntry>) {
        if !self.snapshot.settings.save_to_history {
            return;
        }
        let mut entries = entries.into_iter().peekable();
        if entries.peek().is_none() {
            return;
        }
        for entry in entries {
            self.snapshot.history.push(entry);
        }
        if let Err(error) = self.snapshot.history.save(&self.paths.data_dir) {
            tracing::warn!("cannot save the history: {error}");
        }
    }

    async fn cancel_session(&mut self, id: &str) -> Result<(), CommandError> {
        if self.incoming.contains_key(id) {
            self.cancel_incoming(id).await;
        } else if self.outgoing.contains_key(id) {
            self.cancel_outgoing(id);
        } else {
            return Err(CommandError::NotFound(id.to_string()));
        }
        Ok(())
    }
}

fn storage_error(error: StorageError) -> CommandError {
    CommandError::Storage(error.to_string())
}
