//! State and event payloads shared with the UI.

use crate::model::discovery::{DeviceType, ProtocolType};
use std::path::PathBuf;
use std::time::Duration;

/// Knobs that are not user settings, mainly for tests and embedding.
#[derive(Clone, Debug)]
pub struct EngineOptions {
    /// Overrides `Settings::port` for the server only. `Some(0)` picks a free port.
    pub server_port: Option<u16>,
    /// How often known devices are probed.
    pub presence_interval: Duration,
    /// A device not heard from for this long is lost.
    pub device_ttl: Duration,
    /// An incoming session with no upload for this long is dropped.
    pub idle_timeout: Duration,
}

impl Default for EngineOptions {
    fn default() -> Self {
        Self {
            server_port: None,
            presence_interval: Duration::from_secs(10),
            device_ttl: Duration::from_secs(35),
            idle_timeout: Duration::from_secs(60),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ServerStatus {
    #[default]
    Stopped,
    Running {
        port: u16,
    },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub fingerprint: String,
    pub alias: String,
    pub version: String,
    pub device_model: Option<String>,
    pub device_type: Option<DeviceType>,
    pub host: String,
    pub port: u16,
    pub protocol: ProtocolType,
    pub favorite: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Incoming,
    Outgoing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferState {
    /// Waiting for the local user (incoming) or the receiver (outgoing).
    Waiting,
    /// The receiver asks for a PIN; answer with `Command::SubmitPin`.
    PinRequired,
    Active,
    Completed,
    Declined,
    Cancelled,
    Failed(String),
}

impl TransferState {
    pub fn is_finished(&self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Declined | Self::Cancelled | Self::Failed(_)
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileState {
    Queued,
    Transferring,
    Done,
    /// Not selected by the receiver.
    Skipped,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferFile {
    pub id: String,
    /// Relative path with `/` separators for folder transfers.
    pub name: String,
    pub file_type: String,
    pub size: u64,
    pub bytes: u64,
    pub state: FileState,
    /// Where an incoming file was written.
    pub path: Option<PathBuf>,
}

/// What the sender of an incoming transfer said about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    /// The address the request came from.
    pub ip: String,
    pub device_model: Option<String>,
    pub device_type: Option<DeviceType>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    /// Local identifier, used in commands.
    pub session_id: String,
    pub direction: Direction,
    pub peer_alias: String,
    pub peer_fingerprint: Option<String>,
    /// Set for incoming transfers.
    pub peer: Option<Peer>,
    /// Set when an incoming transfer is a text or URL message.
    pub message: Option<String>,
    pub files: Vec<TransferFile>,
    pub state: TransferState,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub bytes_per_second: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncomingRequest {
    pub session_id: String,
    pub sender_alias: String,
    /// `None` for an anonymous sender.
    pub sender_fingerprint: Option<String>,
    pub files: Vec<TransferFile>,
    /// Set when this is a text or URL message.
    pub message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub session_id: String,
    pub direction: Direction,
    pub file_id: String,
    pub file_bytes: u64,
    pub file_size: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub bytes_per_second: u64,
}
