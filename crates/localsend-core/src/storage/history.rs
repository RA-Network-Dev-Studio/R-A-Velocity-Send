use super::Persisted;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Which way an item travelled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryDirection {
    /// The default, because older files only listed received items.
    #[default]
    Received,
    Sent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    #[serde(default)]
    pub direction: HistoryDirection,
    /// The file name, or the whole text of a message.
    pub file_name: String,
    /// MIME type as announced by the sender.
    pub file_type: String,
    /// Where a received file was written, or where a sent file was read from.
    /// `None` for messages and for files that did not arrive.
    pub path: Option<PathBuf>,
    pub is_message: bool,
    pub size: u64,
    /// The other device.
    #[serde(alias = "sender_alias")]
    pub peer_alias: String,
    /// Seconds since the Unix epoch, UTC.
    #[serde(alias = "received_at")]
    pub timestamp: u64,
    /// The transfer was cancelled before this item arrived.
    #[serde(default)]
    pub cancelled: bool,
    /// Why this item did not arrive; [`HistoryEntry::DECLINED`] if refused.
    #[serde(default)]
    pub error: Option<String>,
}

impl HistoryEntry {
    /// The `error` of an item the receiver refused.
    pub const DECLINED: &'static str = "declined by the receiver";
}

/// Transferred items, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    pub entries: Vec<HistoryEntry>,
}

impl History {
    /// Larger than the Flutter app's 30, so that one folder does not evict
    /// everything else.
    pub const MAX_ENTRIES: usize = 200;

    pub fn push(&mut self, entry: HistoryEntry) {
        self.entries.insert(0, entry);
        self.entries.truncate(Self::MAX_ENTRIES);
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }
}

impl Persisted for History {
    const FILE_NAME: &'static str = "history.json";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_a_stage_4_file() {
        let json = r#"{"entries":[{"id":"1","file_name":"a.txt","file_type":"text/plain",
            "path":"/tmp/a.txt","is_message":false,"size":3,"sender_alias":"Peer",
            "received_at":42}]}"#;
        let history: History = serde_json::from_str(json).unwrap();
        let entry = &history.entries[0];
        assert_eq!(entry.direction, HistoryDirection::Received);
        assert_eq!((entry.peer_alias.as_str(), entry.timestamp), ("Peer", 42));
        assert!(!entry.cancelled);
        assert_eq!(entry.error, None);

        let saved = serde_json::to_string(&history).unwrap();
        assert!(saved.contains("\"peer_alias\"") && saved.contains("\"timestamp\""));
        assert_eq!(serde_json::from_str::<History>(&saved).unwrap(), history);
    }

    #[test]
    fn keeps_the_newest_entries() {
        let mut history = History::default();
        for n in 0..History::MAX_ENTRIES + 5 {
            history.push(HistoryEntry {
                id: n.to_string(),
                direction: HistoryDirection::Sent,
                file_name: String::new(),
                file_type: String::new(),
                path: None,
                is_message: false,
                size: 0,
                peer_alias: String::new(),
                timestamp: 0,
                cancelled: false,
                error: None,
            });
        }
        assert_eq!(history.entries.len(), 200);
        assert_eq!(history.entries[0].id, "204");
    }
}
