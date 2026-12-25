//! Where the application keeps its files.

use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct AppPaths {
    /// Settings, identity, favorites and history.
    pub data_dir: PathBuf,
    /// Default destination for received files.
    pub download_dir: PathBuf,
}

impl AppPaths {
    const APP_DIR: &'static str = "ra-velocity-send";

    /// The platform's standard directories, or `None` when the OS reports no
    /// home directory.
    pub fn system() -> Option<Self> {
        let data_dir = dirs::data_dir()?.join(Self::APP_DIR);
        let download_dir = dirs::download_dir().or_else(dirs::home_dir)?;
        Some(Self {
            data_dir,
            download_dir,
        })
    }

    /// Everything below one directory, for portable mode and tests.
    pub fn portable(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            download_dir: root.join("downloads"),
            data_dir: root,
        }
    }
}
