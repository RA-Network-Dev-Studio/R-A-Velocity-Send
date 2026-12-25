//! What a UI can ask the engine to do.

use crate::model::discovery::ProtocolType;
use crate::settings::Settings;
use crate::storage::Favorite;
use std::path::PathBuf;

/// Something to be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendItem {
    /// A file or a directory.
    Path(PathBuf),
    /// A text or URL message.
    Text(String),
}

#[derive(Debug)]
pub enum Command {
    UpdateSettings(Box<Settings>),
    AddFavorite(Favorite),
    RemoveFavorite {
        fingerprint: String,
    },
    RemoveHistoryEntry {
        id: String,
    },
    ClearHistory,

    /// Announce this device and look for others, scanning if nobody answers.
    RefreshDevices,
    /// Scan the local `/24` subnets over HTTP.
    ScanNetwork,
    /// Connect to a device by address, e.g. across subnets or a VPN.
    /// Without a protocol, HTTPS is tried first, then HTTP.
    ProbeDevice {
        host: String,
        port: u16,
        protocol: Option<ProtocolType>,
    },
    /// Send to a discovered or favorite device.
    Send {
        fingerprint: String,
        items: Vec<SendItem>,
        pin: Option<String>,
    },
    SubmitPin {
        session_id: String,
        pin: String,
    },
    /// `file_ids` is ignored for text messages.
    AcceptTransfer {
        session_id: String,
        file_ids: Vec<String>,
    },
    DeclineTransfer {
        session_id: String,
    },
    CancelSession {
        session_id: String,
    },

    Shutdown,
}
