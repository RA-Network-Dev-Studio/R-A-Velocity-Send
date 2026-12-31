//! The server and the receiving side of a transfer.

use super::{
    CommandError, Direction, Engine, Event, FileState, IncomingRequest, Msg, Peer, ServerStatus,
    Transfer, TransferFile, TransferState,
};
use crate::http::client::LsHttpClientV2;
use crate::http::dto_v2::RegisterDtoV2;
use crate::http::server::common::save::FileUploadTarget;
use crate::http::server::v2::{PrepareUploadDecisionV2, ServerEventV2, SessionEndReasonV2};
use crate::http::server::web::WebConfig;
use crate::http::server::{start_with_port, PeerIp, ServerConfigV2};
use crate::http::state::ClientInfo;
use crate::model::discovery::{ProtocolType, PROTOCOL_VERSION_V2};
use crate::model::transfer::FileDto;
use crate::settings::QuickSave;
use crate::storage::{HistoryDirection, HistoryEntry};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, oneshot};

const SERVER_EVENT_CAPACITY: usize = 256;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) struct Job {
    /// `Some` while waiting for the user.
    decision: Option<oneshot::Sender<PrepareUploadDecisionV2>>,
    ip: PeerIp,
    sender: RegisterDtoV2,
    fingerprint: Option<String>,
    message: Option<String>,
    started: Instant,
    last_activity: Instant,
    /// Files currently being written.
    inflight: usize,
    session_ended: bool,
}

pub(super) enum Report {
    Progress {
        session_id: String,
        file_id: String,
        bytes: u64,
    },
    Done {
        session_id: String,
        file: FileDto,
        sender_alias: String,
        result: Result<PathBuf, String>,
    },
    /// The sender was told about our cancellation (or could not be).
    Notified { session_id: String },
}

impl Engine {
    pub(super) async fn start_server(&mut self) {
        let settings = &self.snapshot.settings;
        let port = self.options.server_port.unwrap_or(settings.port);
        let (event_tx, event_rx) = mpsc::channel(SERVER_EVENT_CAPACITY);
        let (stop_tx, stop_rx) = oneshot::channel();
        let info = ClientInfo {
            alias: settings.alias.clone(),
            version: PROTOCOL_VERSION_V2.to_string(),
            device_model: settings.device_model.clone(),
            device_type: Some(settings.device_type.wire()),
            token: self.snapshot.fingerprint.clone(),
        };
        let tls = settings.https.then(|| self.identity.tls_config());
        let config = ServerConfigV2 {
            pin: settings.receive_pin.clone().filter(|pin| !pin.is_empty()),
            verify_checksums: settings.verify_checksums,
            preserve_timestamps: settings.preserve_timestamps,
            event_tx,
        };
        let started = start_with_port(
            port,
            tls,
            info,
            None,
            Some(config),
            WebConfig::default(),
            stop_rx,
        )
        .await;
        let status = match started {
            Ok(server) => {
                let port = server.port();
                self.server = Some(server);
                self.server_stop = Some(stop_tx);
                self.server_rx = Some(event_rx);
                ServerStatus::Running { port }
            }
            Err(error) => {
                let in_use = error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse);
                ServerStatus::Failed(match in_use {
                    true => format!("port {port} is already in use"),
                    false => format!("cannot start the server on port {port}: {error:#}"),
                })
            }
        };
        self.snapshot.server = status.clone();
        self.emit(Event::ServerStatusChanged(status));
    }

    pub(super) async fn stop_server(&mut self) {
        // Dropped first so that no request handler stays blocked on sending.
        self.server_rx = None;
        if let Some(stop) = self.server_stop.take() {
            let _ = stop.send(());
        }
        if let Some(server) = self.server.take() {
            server.wait_stopped().await;
        }
    }

    pub(super) async fn on_server_event(&mut self, event: ServerEventV2) {
        match event {
            ServerEventV2::Register { ip, info } => {
                self.observe_inbound(info, ip.to_string()).await;
            }
            ServerEventV2::PrepareUpload {
                session_id,
                ip,
                info,
                sender_fingerprint,
                files,
                decision_tx,
            } => self.on_request(session_id, ip, info, sender_fingerprint, files, decision_tx),
            ServerEventV2::FileUpload {
                session_id,
                file_id,
                file,
                target_tx,
            } => self.on_file_upload(session_id, &file_id, file, target_tx),
            ServerEventV2::SessionEnd { session_id, reason } => match reason {
                SessionEndReasonV2::Finished => {
                    if let Some(job) = self.incoming.get_mut(&session_id) {
                        job.session_ended = true;
                    }
                    self.maybe_complete(&session_id);
                }
                SessionEndReasonV2::Cancelled => {
                    self.finish(&session_id, TransferState::Cancelled);
                }
            },
            ServerEventV2::PrepareUploadAborted { session_id } => {
                self.finish(&session_id, TransferState::Cancelled);
            }
            ServerEventV2::CancelReceived { ip, session_id } => {
                self.on_cancel_received(ip.ip, &session_id);
            }
            ServerEventV2::ListenerFailed { error } => {
                self.stop_server().await;
                let status = ServerStatus::Failed(error);
                self.snapshot.server = status.clone();
                if let Some(discovery) = &self.discovery {
                    discovery.set_answer_announcements(false);
                }
                self.emit(Event::ServerStatusChanged(status));
            }
        }
    }

    fn on_request(
        &mut self,
        session_id: String,
        ip: PeerIp,
        sender: RegisterDtoV2,
        fingerprint: Option<String>,
        files: HashMap<String, FileDto>,
        decision: oneshot::Sender<PrepareUploadDecisionV2>,
    ) {
        let message = match files.values().next() {
            Some(file) if files.len() == 1 && file.file_type.starts_with("text/") => {
                file.preview.clone()
            }
            _ => None,
        };
        // The map key is what the protocol refers to.
        let mut list: Vec<TransferFile> = files
            .into_iter()
            .map(|(id, file)| TransferFile {
                id,
                name: file.file_name,
                file_type: file.file_type,
                size: file.size,
                bytes: 0,
                state: FileState::Queued,
                path: None,
            })
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        let total = list.iter().fold(0u64, |sum, f| sum.saturating_add(f.size));
        let alias = sender.alias.clone();

        self.add_transfer(Transfer {
            session_id: session_id.clone(),
            direction: Direction::Incoming,
            peer_alias: alias.clone(),
            peer_fingerprint: fingerprint.clone(),
            peer: Some(Peer {
                ip: ip.to_string(),
                device_model: sender.device_model.clone(),
                device_type: sender.device_type.clone(),
            }),
            message: message.clone(),
            files: list.clone(),
            state: TransferState::Waiting,
            bytes_done: 0,
            bytes_total: total,
            bytes_per_second: 0,
        });
        self.incoming.insert(
            session_id.clone(),
            Job {
                decision: Some(decision),
                ip,
                sender,
                fingerprint: fingerprint.clone(),
                message: message.clone(),
                started: Instant::now(),
                last_activity: Instant::now(),
                inflight: 0,
                session_ended: false,
            },
        );

        let settings = &self.snapshot.settings;
        let automatic = match settings.quick_save {
            QuickSave::On => true,
            // Without TLS a fingerprint is only a claim.
            QuickSave::Favorites => {
                settings.https
                    && fingerprint.as_ref().is_some_and(|fingerprint| {
                        self.snapshot
                            .favorites
                            .devices
                            .iter()
                            .any(|f| f.fingerprint.eq_ignore_ascii_case(fingerprint))
                    })
            }
            QuickSave::Off => false,
        };
        if automatic {
            let ids = list.into_iter().map(|f| f.id).collect();
            if let Err(error) = self.accept(&session_id, ids) {
                tracing::warn!("quick save failed: {error}");
            }
        } else {
            self.emit(Event::IncomingTransferRequest(IncomingRequest {
                session_id,
                sender_alias: alias,
                sender_fingerprint: fingerprint,
                files: list,
                message,
            }));
        }
    }

    pub(super) fn accept(&mut self, id: &str, file_ids: Vec<String>) -> Result<(), CommandError> {
        let not_found = || CommandError::NotFound(id.to_string());
        let job = self.incoming.get(id).ok_or_else(not_found)?;
        if job.decision.is_none() {
            return Err(not_found());
        }
        if let Some(text) = job.message.clone() {
            self.accept_message(id, text);
            return Ok(());
        }
        let accepted: HashSet<String> = file_ids.into_iter().collect();
        if accepted.is_empty() {
            return self.decline(id);
        }
        let transfer = self.transfer_mut(id).ok_or_else(not_found)?;
        if let Some(unknown) = accepted
            .iter()
            .find(|a| !transfer.files.iter().any(|f| f.id == **a))
        {
            return Err(CommandError::NotFound(unknown.clone()));
        }
        for file in &mut transfer.files {
            if !accepted.contains(&file.id) {
                file.state = FileState::Skipped;
            }
        }
        transfer.bytes_total = transfer
            .files
            .iter()
            .filter(|f| accepted.contains(&f.id))
            .fold(0u64, |sum, f| sum.saturating_add(f.size));
        transfer.state = TransferState::Active;

        let job = self.incoming.get_mut(id).ok_or_else(not_found)?;
        job.started = Instant::now();
        job.last_activity = Instant::now();
        let sent = job
            .decision
            .take()
            .is_some_and(|d| d.send(PrepareUploadDecisionV2::Accept(accepted)).is_ok());
        if !sent {
            self.finish(id, TransferState::Cancelled);
            return Ok(());
        }
        self.emit(Event::TransferStarted {
            session_id: id.to_string(),
            direction: Direction::Incoming,
        });
        Ok(())
    }

    /// A message travels in the request itself, so no file is uploaded.
    fn accept_message(&mut self, id: &str, text: String) {
        let Some(job) = self.incoming.get_mut(id) else {
            return;
        };
        let alias = job.sender.alias.clone();
        let sent = job.decision.take().is_some_and(|d| {
            d.send(PrepareUploadDecisionV2::Accept(HashSet::new()))
                .is_ok()
        });
        if !sent {
            self.finish(id, TransferState::Cancelled);
            return;
        }
        if let Some(transfer) = self.transfer_mut(id) {
            for file in &mut transfer.files {
                file.state = FileState::Done;
                file.bytes = file.size;
            }
            transfer.bytes_done = transfer.bytes_total;
        }
        self.push_history([HistoryEntry {
            id: uuid::Uuid::new_v4().to_string(),
            direction: HistoryDirection::Received,
            file_name: text.clone(),
            file_type: "text/plain".to_string(),
            path: None,
            is_message: true,
            size: text.len() as u64,
            peer_alias: alias.clone(),
            timestamp: now(),
            cancelled: false,
            error: None,
        }]);
        self.emit(Event::MessageReceived {
            sender_alias: alias,
            text,
        });
        self.finish(id, TransferState::Completed);
    }

    pub(super) fn decline(&mut self, id: &str) -> Result<(), CommandError> {
        let decision = self
            .incoming
            .get_mut(id)
            .and_then(|job| job.decision.take())
            .ok_or_else(|| CommandError::NotFound(id.to_string()))?;
        let _ = decision.send(PrepareUploadDecisionV2::Decline);
        self.finish(id, TransferState::Declined);
        Ok(())
    }

    fn on_file_upload(
        &mut self,
        session_id: String,
        file_id: &str,
        mut file: FileDto,
        target: oneshot::Sender<FileUploadTarget>,
    ) {
        // Dropping `target` refuses the upload.
        let Some(job) = self.incoming.get_mut(&session_id) else {
            return;
        };
        job.inflight += 1;
        job.last_activity = Instant::now();
        let sender_alias = job.sender.alias.clone();
        file.id = file_id.to_string();
        let destination = self
            .snapshot
            .settings
            .destination
            .clone()
            .unwrap_or_else(|| self.paths.download_dir.clone());
        tokio::spawn(write_file(
            session_id,
            file,
            sender_alias,
            destination,
            target,
            self.msg_tx.clone(),
        ));
    }

    pub(super) fn on_receive_report(&mut self, report: Report) {
        match report {
            Report::Progress {
                session_id,
                file_id,
                bytes,
            } => {
                if let Some(started) = self.incoming.get(&session_id).map(|j| j.started) {
                    self.progress(&session_id, &file_id, bytes, started.elapsed());
                }
            }
            Report::Done {
                session_id,
                file,
                sender_alias,
                result,
            } => {
                if let Some(job) = self.incoming.get_mut(&session_id) {
                    job.inflight = job.inflight.saturating_sub(1);
                    job.last_activity = Instant::now();
                    let started = job.started;
                    if result.is_ok() {
                        self.progress(&session_id, &file.id, file.size, started.elapsed());
                    }
                }
                if let Some(transfer) = self.transfer_mut(&session_id) {
                    if let Some(entry) = transfer.files.iter_mut().find(|f| f.id == file.id) {
                        match &result {
                            Ok(path) => {
                                entry.state = FileState::Done;
                                entry.path = Some(path.clone());
                            }
                            Err(error) => entry.state = FileState::Failed(error.clone()),
                        }
                    }
                }
                if let Ok(path) = result {
                    self.push_history([HistoryEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        direction: HistoryDirection::Received,
                        file_name: file.file_name,
                        file_type: file.file_type,
                        path: Some(path),
                        is_message: false,
                        size: file.size,
                        peer_alias: sender_alias,
                        timestamp: now(),
                        cancelled: false,
                        error: None,
                    }]);
                }
                self.maybe_complete(&session_id);
            }
            // Handled in `run`, which can await the server.
            Report::Notified { .. } => {}
        }
    }

    fn maybe_complete(&mut self, id: &str) {
        let done = self
            .incoming
            .get(id)
            .is_some_and(|job| job.session_ended && job.inflight == 0);
        if !done {
            return;
        }
        let failed = self.transfer_mut(id).map_or(0, |t| {
            t.files
                .iter()
                .filter(|f| matches!(f.state, FileState::Failed(_)))
                .count()
        });
        let state = match failed {
            0 => TransferState::Completed,
            n => TransferState::Failed(format!("{n} file(s) failed")),
        };
        self.finish(id, state);
    }

    pub(super) async fn cancel_incoming(&mut self, id: &str) {
        let Some(job) = self.incoming.get_mut(id) else {
            return;
        };
        if let Some(decision) = job.decision.take() {
            let _ = decision.send(PrepareUploadDecisionV2::Decline);
            self.finish(id, TransferState::Cancelled);
            return;
        }
        let tls = self.identity.tls_config();
        let pin = match job.sender.protocol {
            ProtocolType::Https => job.fingerprint.clone(),
            ProtocolType::Http => None,
        };
        let (protocol, host, port) = (job.sender.protocol, job.ip.to_string(), job.sender.port);
        let msgs = self.msg_tx.clone();
        let session_id = id.to_string();
        self.finish(id, TransferState::Cancelled);
        // The sender hears first, so that it sees a cancellation rather than
        // failing uploads. Then the session is closed.
        tokio::spawn(async move {
            match LsHttpClientV2::try_new(&tls.private_key, &tls.cert, pin, Some(NOTIFY_TIMEOUT)) {
                Ok(client) => {
                    if let Err(error) = client.cancel(protocol, &host, port, &session_id).await {
                        tracing::debug!("cannot notify the sender: {error}");
                    }
                }
                Err(error) => tracing::warn!("cannot create a client: {error}"),
            }
            let _ = msgs
                .send(Msg::Receive(Report::Notified { session_id }))
                .await;
        });
    }

    /// Drops sessions whose sender vanished between two files.
    pub(super) async fn check_idle(&mut self) {
        let timeout = self.options.idle_timeout;
        let idle: Vec<String> = self
            .incoming
            .iter()
            .filter(|(_, job)| {
                job.decision.is_none() && job.inflight == 0 && job.last_activity.elapsed() > timeout
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in idle {
            if let Some(server) = &self.server {
                server.cancel_v2_session(&id).await;
            }
            self.finish(&id, TransferState::Failed("the sender stopped".to_string()));
        }
    }

    pub(super) fn record_failures(&mut self, id: &str) {
        let Some(transfer) = self.transfer_mut(id) else {
            return;
        };
        let cancelled = transfer.state == TransferState::Cancelled;
        if !cancelled && !matches!(transfer.state, TransferState::Failed(_)) {
            return;
        }
        let entries: Vec<HistoryEntry> = transfer
            .files
            .iter()
            .filter_map(|file| match &file.state {
                FileState::Failed(error) => Some(HistoryEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    direction: HistoryDirection::Received,
                    file_name: transfer
                        .message
                        .clone()
                        .unwrap_or_else(|| file.name.clone()),
                    file_type: file.file_type.clone(),
                    path: None,
                    is_message: transfer.message.is_some(),
                    size: file.size,
                    peer_alias: transfer.peer_alias.clone(),
                    timestamp: now(),
                    cancelled,
                    error: (!cancelled).then(|| error.clone()),
                }),
                _ => None,
            })
            .collect();
        self.push_history(entries);
    }
}

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Lets the server stream one upload into a fresh file and reports how it went.
async fn write_file(
    session_id: String,
    file: FileDto,
    sender_alias: String,
    destination: PathBuf,
    target: oneshot::Sender<FileUploadTarget>,
    msgs: mpsc::Sender<Msg>,
) {
    let name = file.file_name.clone();
    let reserved =
        tokio::task::spawn_blocking(move || super::files::reserve(&destination, &name)).await;
    let result = match reserved {
        Ok(Ok(path)) => {
            let (result_tx, result_rx) = oneshot::channel();
            let (progress_tx, mut progress_rx) = mpsc::channel(64);
            let sent = target.send(FileUploadTarget::Path {
                path: path.clone(),
                result_tx,
                progress_tx: Some(progress_tx),
            });
            let result = match sent {
                Ok(()) => {
                    let mut last: Option<Instant> = None;
                    // Closes once the writer is done with the file.
                    while let Some(bytes) = progress_rx.recv().await {
                        if last.is_none_or(|at| at.elapsed() >= PROGRESS_INTERVAL) {
                            last = Some(Instant::now());
                            let report = Report::Progress {
                                session_id: session_id.clone(),
                                file_id: file.id.clone(),
                                bytes,
                            };
                            let _ = msgs.send(Msg::Receive(report)).await;
                        }
                    }
                    result_rx
                        .await
                        .unwrap_or_else(|_| Err("upload aborted".to_string()))
                }
                Err(_) => Err("upload aborted".to_string()),
            };
            match result {
                Ok(()) => Ok(path),
                Err(error) => {
                    if let Err(e) = tokio::fs::remove_file(&path).await {
                        tracing::warn!("cannot remove {}: {e}", path.display());
                    }
                    Err(error)
                }
            }
        }
        Ok(Err(error)) => Err(format!("cannot create the file: {error}")),
        Err(error) => Err(format!("cannot create the file: {error}")),
    };
    let report = Report::Done {
        session_id,
        file,
        sender_alias,
        result,
    };
    let _ = msgs.send(Msg::Receive(report)).await;
}
