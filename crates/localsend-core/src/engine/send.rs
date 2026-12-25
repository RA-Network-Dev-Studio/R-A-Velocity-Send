//! The sending side of a transfer.

use super::files::{self, Outgoing, Source};
use super::receive::now;
use super::{
    CommandError, Direction, Engine, Event, FileState, Msg, SendItem, Transfer, TransferFile,
    TransferState,
};
use crate::http::client::{ClientError, LsHttpClientV2};
use crate::http::dto_v2::{PrepareUploadRequestDtoV2, RegisterDtoV2};
use crate::http::server::TlsConfig;
use crate::model::discovery::ProtocolType;
use crate::model::transfer::FileContent;
use crate::storage::{HistoryDirection, HistoryEntry};
use futures_util::StreamExt;
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const PARALLEL_UPLOADS: usize = 3;
/// The server accepts this many attempts per file after checksum mismatches.
const UPLOAD_ATTEMPTS: u8 = 3;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone)]
struct Peer {
    host: String,
    port: u16,
    protocol: ProtocolType,
    fingerprint: String,
    tls: TlsConfig,
}

impl Peer {
    /// A client that only talks to this peer's certificate.
    fn client(&self, timeout: Option<Duration>) -> Result<LsHttpClientV2, ClientError> {
        let pin = match self.protocol {
            ProtocolType::Https => Some(self.fingerprint.clone()),
            ProtocolType::Http => None,
        };
        LsHttpClientV2::try_new(&self.tls.private_key, &self.tls.cert, pin, timeout)
    }

    async fn cancel(&self, session_id: &str) {
        let result = match self.client(Some(CANCEL_TIMEOUT)) {
            Ok(client) => {
                client
                    .cancel(self.protocol, &self.host, self.port, session_id)
                    .await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            tracing::debug!("cannot cancel on the receiver: {error}");
        }
    }
}

/// What a file of an outgoing transfer was made from, for the history.
pub(super) enum Sent {
    File(PathBuf),
    Message(String),
}

pub(super) struct Job {
    /// By file id.
    sent: HashMap<String, Sent>,
    peer: Peer,
    token: CancellationToken,
    /// The receiver's session id, known once it accepted.
    remote_id: Option<String>,
    pin_reply: Option<oneshot::Sender<String>>,
    started: Instant,
}

pub(super) enum Report {
    Files {
        id: String,
        files: Vec<TransferFile>,
        sent: HashMap<String, Sent>,
    },
    PinNeeded {
        id: String,
        invalid: bool,
        reply: oneshot::Sender<String>,
    },
    Accepted {
        id: String,
        remote_id: Option<String>,
        file_ids: Vec<String>,
    },
    Progress {
        id: String,
        file_id: String,
        bytes: u64,
    },
    FileDone {
        id: String,
        file_id: String,
        result: Result<(), String>,
    },
    Finished {
        id: String,
        state: TransferState,
    },
}

struct Task {
    id: String,
    peer: Peer,
    info: RegisterDtoV2,
    token: CancellationToken,
    msgs: mpsc::Sender<Msg>,
}

impl Task {
    async fn report(&self, report: Report) {
        let _ = self.msgs.send(Msg::Send(report)).await;
    }
}

impl Engine {
    pub(super) fn start_send(
        &mut self,
        fingerprint: &str,
        items: Vec<SendItem>,
        pin: Option<String>,
    ) -> Result<(), CommandError> {
        let device = self
            .snapshot
            .devices
            .iter()
            .find(|d| d.fingerprint == fingerprint)
            .map(|d| (d.alias.clone(), d.host.clone(), d.port, d.protocol));
        let (alias, host, port, protocol) = match device {
            Some(device) => device,
            None => {
                let favorite = self
                    .snapshot
                    .favorites
                    .get(fingerprint)
                    .ok_or_else(|| CommandError::NotFound(fingerprint.to_string()))?;
                (
                    favorite.alias.clone(),
                    favorite.ip.clone(),
                    favorite.port,
                    self.protocol(),
                )
            }
        };
        if items.is_empty() {
            return Err(CommandError::NotFound("anything to send".to_string()));
        }
        let id = uuid::Uuid::new_v4().to_string();
        let peer = Peer {
            host,
            port,
            protocol,
            fingerprint: fingerprint.to_string(),
            tls: self.identity.tls_config(),
        };
        let token = CancellationToken::new();
        self.outgoing.insert(
            id.clone(),
            Job {
                sent: HashMap::new(),
                peer: peer.clone(),
                token: token.clone(),
                remote_id: None,
                pin_reply: None,
                started: Instant::now(),
            },
        );
        self.add_transfer(Transfer {
            session_id: id.clone(),
            direction: Direction::Outgoing,
            peer_alias: alias,
            peer_fingerprint: Some(fingerprint.to_string()),
            peer: None,
            message: None,
            files: Vec::new(),
            state: TransferState::Waiting,
            bytes_done: 0,
            bytes_total: 0,
            bytes_per_second: 0,
        });
        let task = Task {
            id: id.clone(),
            peer,
            info: self.register_dto(),
            token,
            msgs: self.msg_tx.clone(),
        };
        let checksums = self.snapshot.settings.create_checksums;
        tokio::spawn(run(Arc::new(task), items, checksums, pin));
        self.emit(Event::TransferStarted {
            session_id: id,
            direction: Direction::Outgoing,
        });
        Ok(())
    }

    pub(super) fn submit_pin(&mut self, id: &str, pin: String) -> Result<(), CommandError> {
        let reply = self
            .outgoing
            .get_mut(id)
            .and_then(|job| job.pin_reply.take())
            .ok_or_else(|| CommandError::NotFound(id.to_string()))?;
        if let Some(transfer) = self.transfer_mut(id) {
            transfer.state = TransferState::Waiting;
        }
        let _ = reply.send(pin);
        Ok(())
    }

    pub(super) fn cancel_outgoing(&mut self, id: &str) {
        let Some(job) = self.outgoing.get(id) else {
            return;
        };
        let token = job.token.clone();
        match job.remote_id.clone() {
            Some(remote_id) => {
                let peer = job.peer.clone();
                // Told first: dropping the uploads first would look like
                // failed files to the receiver.
                tokio::spawn(async move {
                    peer.cancel(&remote_id).await;
                    token.cancel();
                });
            }
            // Closing the pending request is how the receiver learns of it.
            None => token.cancel(),
        }
        self.finish(id, TransferState::Cancelled);
    }

    /// Lists every file the receiver was offered and did not leave out.
    pub(super) fn record_outgoing(&mut self, id: &str, mut job: Job) {
        let Some(transfer) = self.transfer_mut(id) else {
            return;
        };
        let timestamp = now();
        // Reversed, so that the history shows them in the transfer's order.
        let entries: Vec<HistoryEntry> = transfer
            .files
            .iter()
            .rev()
            .filter_map(|file| {
                let (cancelled, error) = match (&file.state, &transfer.state) {
                    (FileState::Done, _) => (false, None),
                    (FileState::Skipped, TransferState::Declined) => {
                        (false, Some(HistoryEntry::DECLINED.to_string()))
                    }
                    (FileState::Skipped, _) => return None,
                    (_, TransferState::Cancelled) => (true, None),
                    (FileState::Failed(error), _) => (false, Some(error.clone())),
                    (FileState::Queued | FileState::Transferring, _) => return None,
                };
                let (file_name, path, is_message) = match job.sent.remove(&file.id)? {
                    Sent::File(path) => (file.name.clone(), Some(path), false),
                    Sent::Message(text) => (text, None, true),
                };
                Some(HistoryEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    direction: HistoryDirection::Sent,
                    file_name,
                    file_type: file.file_type.clone(),
                    path,
                    is_message,
                    size: file.size,
                    peer_alias: transfer.peer_alias.clone(),
                    timestamp,
                    cancelled,
                    error,
                })
            })
            .collect();
        self.push_history(entries);
    }

    /// The receiver cancelled a transfer we are sending.
    pub(super) fn on_cancel_received(&mut self, ip: IpAddr, remote_id: &str) {
        let found = self.outgoing.iter().find(|(_, job)| {
            job.remote_id.as_deref() == Some(remote_id)
                && job.peer.host.parse::<IpAddr>().ok().is_none_or(|h| h == ip)
        });
        let Some((id, job)) = found else {
            return;
        };
        job.token.cancel();
        let id = id.clone();
        self.finish(&id, TransferState::Cancelled);
    }

    pub(super) fn on_send_report(&mut self, report: Report) {
        match report {
            Report::Files { id, files, sent } => {
                let Some(job) = self.outgoing.get_mut(&id) else {
                    return;
                };
                job.sent = sent;
                if let Some(transfer) = self.transfer_mut(&id) {
                    transfer.bytes_total = files.iter().map(|f| f.size).sum();
                    transfer.files = files;
                }
            }
            Report::PinNeeded { id, invalid, reply } => {
                let Some(job) = self.outgoing.get_mut(&id) else {
                    return;
                };
                job.pin_reply = Some(reply);
                if let Some(transfer) = self.transfer_mut(&id) {
                    transfer.state = TransferState::PinRequired;
                }
                self.emit(Event::PinRequired {
                    session_id: id,
                    invalid,
                });
            }
            Report::Accepted {
                id,
                remote_id,
                file_ids,
            } => {
                let Some(job) = self.outgoing.get_mut(&id) else {
                    return;
                };
                job.remote_id = remote_id;
                job.started = Instant::now();
                if let Some(transfer) = self.transfer_mut(&id) {
                    for file in &mut transfer.files {
                        if !file_ids.contains(&file.id) {
                            file.state = FileState::Skipped;
                        }
                    }
                    transfer.bytes_total = transfer
                        .files
                        .iter()
                        .filter(|f| file_ids.contains(&f.id))
                        .map(|f| f.size)
                        .sum();
                    transfer.state = TransferState::Active;
                }
            }
            Report::Progress { id, file_id, bytes } => {
                if let Some(started) = self.outgoing.get(&id).map(|j| j.started) {
                    self.progress(&id, &file_id, bytes, started.elapsed());
                }
            }
            Report::FileDone {
                id,
                file_id,
                result,
            } => {
                let Some(started) = self.outgoing.get(&id).map(|j| j.started) else {
                    return;
                };
                if result.is_ok() {
                    let size = self
                        .transfer_mut(&id)
                        .and_then(|t| t.files.iter().find(|f| f.id == file_id))
                        .map_or(0, |f| f.size);
                    self.progress(&id, &file_id, size, started.elapsed());
                }
                if let Some(transfer) = self.transfer_mut(&id) {
                    if let Some(file) = transfer.files.iter_mut().find(|f| f.id == file_id) {
                        file.state = match result {
                            Ok(()) => FileState::Done,
                            Err(error) => FileState::Failed(error),
                        };
                    }
                }
            }
            Report::Finished { id, state } => self.finish(&id, state),
        }
    }
}

async fn run(task: Arc<Task>, items: Vec<SendItem>, checksums: bool, pin: Option<String>) {
    let state = match drive(&task, items, checksums, pin).await {
        Ok(state) => state,
        Err(error) => TransferState::Failed(error),
    };
    let id = task.id.clone();
    task.report(Report::Finished { id, state }).await;
}

fn describe(error: &ClientError) -> String {
    crate::util::error::ErrorChain(error).to_string()
}

async fn drive(
    task: &Arc<Task>,
    items: Vec<SendItem>,
    checksums: bool,
    mut pin: Option<String>,
) -> Result<TransferState, String> {
    let id = || task.id.clone();
    let outgoing = tokio::task::spawn_blocking(move || files::collect(items, checksums))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("cannot read the files: {e}"))?;
    if outgoing.is_empty() {
        return Err("there are no files to send".to_string());
    }
    let list = outgoing
        .iter()
        .map(|o| TransferFile {
            id: o.dto.id.clone(),
            name: o.dto.file_name.clone(),
            file_type: o.dto.file_type.clone(),
            size: o.dto.size,
            bytes: 0,
            state: FileState::Queued,
            path: None,
        })
        .collect();
    let sent = outgoing
        .iter()
        .map(|o| {
            let sent = match &o.source {
                Source::Path(path) => Sent::File(path.clone()),
                Source::Text(text) => Sent::Message(text.clone()),
            };
            (o.dto.id.clone(), sent)
        })
        .collect();
    task.report(Report::Files {
        id: id(),
        files: list,
        sent,
    })
    .await;

    let peer = &task.peer;
    // Fails fast, before the request that waits for a person.
    let probe = peer
        .client(Some(REQUEST_TIMEOUT))
        .map_err(|e| describe(&e))?;
    tokio::select! {
        _ = task.token.cancelled() => return Ok(TransferState::Cancelled),
        info = probe.info(peer.protocol, &peer.host, peer.port) => {
            info.map_err(|e| format!("cannot reach the receiver: {}", describe(&e)))?;
        }
    }

    let client = Arc::new(peer.client(None).map_err(|e| describe(&e))?);
    let prepared = loop {
        let payload = PrepareUploadRequestDtoV2 {
            info: task.info.clone(),
            files: outgoing
                .iter()
                .map(|o| (o.dto.id.clone(), o.dto.clone()))
                .collect(),
        };
        let result = client
            .prepare_upload(
                peer.protocol,
                &peer.host,
                peer.port,
                None,
                payload,
                pin.as_deref(),
                task.token.clone(),
            )
            .await;
        match result {
            Ok(prepared) => break prepared,
            Err(ClientError::Cancelled) => return Ok(TransferState::Cancelled),
            Err(ClientError::StatusCode(e)) => match e.status {
                401 => {
                    let (reply, answer) = oneshot::channel();
                    let invalid = pin.is_some();
                    task.report(Report::PinNeeded {
                        id: id(),
                        invalid,
                        reply,
                    })
                    .await;
                    tokio::select! {
                        _ = task.token.cancelled() => return Ok(TransferState::Cancelled),
                        answer = answer => match answer {
                            Ok(answer) => pin = Some(answer),
                            Err(_) => return Ok(TransferState::Cancelled),
                        },
                    }
                }
                403 => return Ok(TransferState::Declined),
                409 => return Err("the receiver is busy".to_string()),
                429 => return Err("too many wrong PINs".to_string()),
                status => return Err(format!("the receiver answered {status}")),
            },
            Err(error) => return Err(describe(&error)),
        }
    };

    let Some(response) = prepared.response else {
        // Nothing to upload. For a message this means it was delivered.
        let message = match outgoing.as_slice() {
            [only] if only.dto.preview.is_some() => Some(only.dto.id.clone()),
            _ => None,
        };
        task.report(Report::Accepted {
            id: id(),
            remote_id: None,
            file_ids: message.clone().into_iter().collect(),
        })
        .await;
        if let Some(file_id) = message {
            task.report(Report::FileDone {
                id: id(),
                file_id,
                result: Ok(()),
            })
            .await;
        }
        return Ok(TransferState::Completed);
    };

    let remote_id = response.session_id;
    let mut tokens = response.files;
    let accepted: Vec<(Outgoing, String)> = outgoing
        .into_iter()
        .filter_map(|o| tokens.remove(&o.dto.id).map(|token| (o, token)))
        .collect();
    task.report(Report::Accepted {
        id: id(),
        remote_id: Some(remote_id.clone()),
        file_ids: accepted.iter().map(|(o, _)| o.dto.id.clone()).collect(),
    })
    .await;
    // Cancelled while the answer was on its way.
    if task.token.is_cancelled() {
        peer.cancel(&remote_id).await;
        return Ok(TransferState::Cancelled);
    }

    let uploads = accepted.into_iter().map({
        let task = task.clone();
        let remote_id = remote_id.clone();
        move |(file, token)| upload(task.clone(), client.clone(), remote_id.clone(), file, token)
    });
    let results: Vec<bool> = futures_util::stream::iter(uploads)
        .buffer_unordered(PARALLEL_UPLOADS)
        .collect()
        .await;

    if task.token.is_cancelled() {
        return Ok(TransferState::Cancelled);
    }
    match results.iter().filter(|ok| !**ok).count() {
        0 => Ok(TransferState::Completed),
        failed => {
            // Frees the receiver's session in case it still waits for files.
            peer.cancel(&remote_id).await;
            Err(format!("{failed} file(s) failed"))
        }
    }
}

/// Uploads one file and reports its progress and outcome.
async fn upload(
    task: Arc<Task>,
    client: Arc<LsHttpClientV2>,
    remote_id: String,
    file: Outgoing,
    token: String,
) -> bool {
    let file_id = file.dto.id.clone();
    let mut attempt = 1;
    let result = loop {
        if task.token.is_cancelled() {
            return false;
        }
        let sent = Arc::new(AtomicU64::new(0));
        let body = match &file.source {
            Source::Text(text) => {
                sent.store(text.len() as u64, Ordering::Relaxed);
                reqwest::Body::from(text.clone())
            }
            Source::Path(path) => {
                let counter = sent.clone();
                let stream = FileContent::Path(path.clone())
                    .into_stream()
                    .map(move |chunk| {
                        if let Ok(bytes) = &chunk {
                            counter.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                        }
                        chunk
                    });
                reqwest::Body::wrap_stream(stream)
            }
        };
        let request = client.upload(
            task.peer.protocol,
            &task.peer.host,
            task.peer.port,
            None,
            &remote_id,
            &file_id,
            &token,
            body,
            task.token.clone(),
        );
        tokio::pin!(request);
        let mut ticker = tokio::time::interval(PROGRESS_INTERVAL);
        let mut reported = 0;
        let outcome = loop {
            tokio::select! {
                outcome = &mut request => break outcome,
                _ = ticker.tick() => {
                    let bytes = sent.load(Ordering::Relaxed);
                    if bytes != reported {
                        reported = bytes;
                        task.report(Report::Progress {
                            id: task.id.clone(),
                            file_id: file_id.clone(),
                            bytes,
                        })
                        .await;
                    }
                }
            }
        };
        match outcome {
            Ok(()) => break Ok(()),
            Err(ClientError::StatusCode(e)) if e.status == 422 && attempt < UPLOAD_ATTEMPTS => {
                attempt += 1;
            }
            Err(error) => break Err(describe(&error)),
        }
    };
    let ok = result.is_ok();
    task.report(Report::FileDone {
        id: task.id.clone(),
        file_id,
        result,
    })
    .await;
    ok
}
