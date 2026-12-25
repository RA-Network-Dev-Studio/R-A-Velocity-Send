//! One-off notifications from the engine. Lasting state is in [`super::Snapshot`].

use super::types::{Device, Direction, IncomingRequest, Progress, ServerStatus, TransferState};

/// Why a command did not take effect.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    #[error("invalid settings: {0}")]
    InvalidSettings(#[from] crate::settings::SettingsError),
    #[error("could not save: {0}")]
    Storage(String),
    #[error("nothing matches {0}")]
    NotFound(String),
    #[error("network: {0}")]
    Network(String),
    #[error("finish or cancel the active transfers first")]
    Busy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    ServerStatusChanged(ServerStatus),
    DeviceDiscovered(Device),
    DeviceUpdated(Device),
    DeviceLost {
        fingerprint: String,
    },
    IncomingTransferRequest(IncomingRequest),
    MessageReceived {
        sender_alias: String,
        text: String,
    },
    TransferStarted {
        session_id: String,
        direction: Direction,
    },
    PinRequired {
        session_id: String,
        invalid: bool,
    },
    TransferProgress(Progress),
    TransferFinished {
        session_id: String,
        direction: Direction,
        state: TransferState,
    },
    CommandFailed(CommandError),
    Stopped,
}
