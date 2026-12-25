//! Small, atomic JSON persistence.

mod favorites;
mod history;

pub use favorites::{Favorite, Favorites};
pub use history::{History, HistoryDirection, HistoryEntry};

use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("cannot access {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{path} is not valid: {source}")]
    Format {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

/// A value stored as one JSON file in the data directory.
pub trait Persisted: Default + Serialize + DeserializeOwned {
    const FILE_NAME: &'static str;

    /// Reads the file. A missing file yields the default value; a damaged file
    /// is an error, so that user data is never silently overwritten.
    fn load(dir: &Path) -> Result<Self, StorageError> {
        let path = dir.join(Self::FILE_NAME);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => return Err(StorageError::Io { path, source }),
        };
        serde_json::from_slice(&bytes).map_err(|source| StorageError::Format { path, source })
    }

    fn save(&self, dir: &Path) -> Result<(), StorageError> {
        let path = dir.join(Self::FILE_NAME);
        let bytes = serde_json::to_vec_pretty(self).map_err(|source| StorageError::Format {
            path: path.clone(),
            source,
        })?;
        write_atomic(&path, &bytes).map_err(|source| StorageError::Io { path, source })
    }
}

/// Writes through a temporary file and a rename, so a crash leaves either the
/// old content or the new one. Files are owner-only on Unix.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = options.open(&tmp).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
