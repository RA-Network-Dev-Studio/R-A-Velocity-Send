//! What the user has queued to send. No UI types here, so it is easy to test.

use localsend_core::engine::SendItem;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::{fs, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Text,
}

/// What a walk over a staged path found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measured {
    pub folder: bool,
    pub files: usize,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Info {
    /// A path that is still being read in the background.
    Measuring,
    Ready(Measured),
    Unreadable(String),
}

pub struct Item {
    pub id: u64,
    pub source: SendItem,
    pub name: String,
    pub info: Info,
    /// Dropped with the item, which stops its measurement.
    _alive: Arc<()>,
}

impl Item {
    /// Unknown until the path has been read.
    pub fn kind(&self) -> Option<Kind> {
        match (&self.source, &self.info) {
            (SendItem::Text(_), _) => Some(Kind::Text),
            (_, Info::Ready(m)) if m.folder => Some(Kind::Folder),
            (_, Info::Ready(_)) => Some(Kind::File),
            _ => None,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub items: usize,
    pub bytes: u64,
    pub measuring: bool,
    pub unreadable: bool,
}

/// A path that still has to be measured.
pub struct Job {
    pub id: u64,
    pub path: PathBuf,
    pub alive: Weak<()>,
}

#[derive(Default)]
pub struct Queue {
    items: Vec<Item>,
    next: u64,
}

impl Queue {
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn push(&mut self, source: SendItem, name: String, info: Info) -> (u64, Weak<()>) {
        self.next += 1;
        let alive = Arc::new(());
        let weak = Arc::downgrade(&alive);
        self.items.push(Item {
            id: self.next,
            source,
            name,
            info,
            _alive: alive,
        });
        (self.next, weak)
    }

    /// `None` if the path is queued already.
    pub fn add_path(&mut self, path: PathBuf) -> Option<Job> {
        let queued = |item: &Item| matches!(&item.source, SendItem::Path(p) if *p == path);
        if self.items.iter().any(queued) {
            return None;
        }
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into(),
        );
        let (id, alive) = self.push(SendItem::Path(path.clone()), name, Info::Measuring);
        Some(Job { id, path, alive })
    }

    /// Keeps the text as typed. `false` if it is blank.
    pub fn add_text(&mut self, text: &str) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        // The first line is enough to recognise it by.
        let name = text.trim().lines().next().unwrap_or_default();
        let name = name.chars().take(80).collect();
        let info = Info::Ready(Measured {
            folder: false,
            files: 1,
            bytes: text.len() as u64,
        });
        self.push(SendItem::Text(text.to_string()), name, info);
        true
    }

    pub fn measured(&mut self, id: u64, result: Result<Measured, String>) {
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.info = match result {
                Ok(measured) => Info::Ready(measured),
                Err(error) => Info::Unreadable(error),
            };
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|i| i.id != id);
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn totals(&self) -> Totals {
        let mut totals = Totals {
            items: self.items.len(),
            ..Totals::default()
        };
        for item in &self.items {
            match &item.info {
                Info::Measuring => totals.measuring = true,
                Info::Ready(m) => totals.bytes = totals.bytes.saturating_add(m.bytes),
                Info::Unreadable(_) => totals.unreadable = true,
            }
        }
        totals
    }

    pub fn send_items(&self) -> Vec<SendItem> {
        self.items.iter().map(|i| i.source.clone()).collect()
    }
}

/// Counts what the engine would send for `path`: like it, links inside a folder
/// are skipped. Blocking. Gives up once `alive` is gone.
pub fn measure(path: &Path, alive: &Weak<()>) -> io::Result<Measured> {
    let path = fs::canonicalize(path)?;
    let metadata = fs::metadata(&path)?;
    let mut total = Measured {
        folder: metadata.is_dir(),
        ..Measured::default()
    };
    if metadata.is_file() {
        // Fails now rather than at send time if the file cannot be opened.
        fs::File::open(&path)?;
        total.files = 1;
        total.bytes = metadata.len();
    } else if !metadata.is_dir() {
        return Err(io::Error::other("not a file or folder"));
    }
    let mut folders = if total.folder { vec![path] } else { Vec::new() };
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            if alive.strong_count() == 0 {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                total.files += 1;
                total.bytes = total.bytes.saturating_add(entry.metadata()?.len());
            }
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queues_each_path_once_and_keeps_text_as_typed() {
        let mut queue = Queue::default();
        let job = queue.add_path("/tmp/a.txt".into()).unwrap();
        assert!(queue.add_path("/tmp/a.txt".into()).is_none());
        assert!(!queue.add_text(" \n "));
        assert!(queue.add_text("  hello\nworld  "));
        assert_eq!(
            queue.send_items()[1],
            SendItem::Text("  hello\nworld  ".into())
        );
        assert_eq!(queue.items()[1].name, "hello");

        assert_eq!(queue.items()[0].kind(), None);
        assert!(queue.totals().measuring);
        queue.measured(job.id, Err("gone".into()));
        assert!(queue.totals().unreadable);
        queue.remove(job.id);
        assert_eq!(job.alive.strong_count(), 0);
        assert_eq!(queue.totals().items, 1);
        assert_eq!(queue.totals().bytes, 15);
    }

    #[test]
    fn measures_files_and_folders() {
        let dir = std::env::temp_dir().join(format!("ls-staging-{}", std::process::id()));
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("a"), [0; 10]).unwrap();
        fs::write(dir.join("sub/b"), [0; 5]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("a"), dir.join("link")).unwrap();
        let alive = Arc::new(());
        let weak = Arc::downgrade(&alive);

        let folder = measure(&dir, &weak).unwrap();
        assert_eq!((folder.folder, folder.files, folder.bytes), (true, 2, 15));
        let file = measure(&dir.join("a"), &weak).unwrap();
        assert_eq!((file.folder, file.files, file.bytes), (false, 1, 10));
        assert!(measure(&dir.join("missing"), &weak).is_err());
        drop(alive);
        assert!(measure(&dir, &weak).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
