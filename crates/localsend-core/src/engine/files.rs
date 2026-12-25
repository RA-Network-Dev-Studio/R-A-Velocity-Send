//! Turning send items into protocol files, and peer names into safe paths.

use super::SendItem;
use crate::model::transfer::{FileDto, FileMetadata};
use crate::util::filename::{sanitize, Rules};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// Room left for a ` (n)` suffix below the usual 255 byte limit.
const MAX_STEM_AND_EXT: usize = 240;
const MAX_COLLISIONS: u32 = 10_000;

pub(super) enum Source {
    Path(PathBuf),
    Text(String),
}

pub(super) struct Outgoing {
    pub dto: FileDto,
    pub source: Source,
}

fn mime_type(name: &str) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "apk" => "application/vnd.android.package-archive",
        "txt" | "md" => "text/plain",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

fn checksum(path: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => break,
            n => hasher.update(&buffer[..n]),
        }
    }
    Ok(crate::crypto::hash::to_hex(&hasher.finalize()))
}

/// Expands the items, walking directories. Blocking.
pub(super) fn collect(items: Vec<SendItem>, checksums: bool) -> io::Result<Vec<Outgoing>> {
    let mut out = Vec::new();
    for item in items {
        match item {
            SendItem::Text(text) => {
                let id = uuid::Uuid::new_v4().to_string();
                out.push(Outgoing {
                    dto: FileDto {
                        file_name: format!("{id}.txt"),
                        id,
                        size: text.len() as u64,
                        file_type: "text/plain".to_string(),
                        sha256: None,
                        preview: Some(text.clone()),
                        metadata: None,
                    },
                    source: Source::Text(text),
                });
            }
            SendItem::Path(path) => {
                // Resolves `.` and `..`, which have no file name of their own.
                let path = std::fs::canonicalize(path)?;
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "files".to_string());
                walk(&path, name, checksums, &mut out)?;
            }
        }
    }
    Ok(out)
}

fn walk(path: &Path, name: String, checksums: bool, out: &mut Vec<Outgoing>) -> io::Result<()> {
    let metadata = std::fs::metadata(path)?;
    if metadata.is_dir() {
        let mut entries = std::fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            // Links inside a folder could loop or leak files from outside it.
            if entry.file_type()?.is_symlink() {
                continue;
            }
            let child = format!("{name}/{}", entry.file_name().to_string_lossy());
            walk(&entry.path(), child, checksums, out)?;
        }
    } else if metadata.is_file() {
        out.push(Outgoing {
            dto: FileDto {
                id: uuid::Uuid::new_v4().to_string(),
                size: metadata.len(),
                file_type: mime_type(&name).to_string(),
                sha256: checksums.then(|| checksum(path)).transpose()?,
                preview: None,
                metadata: FileMetadata::from_fs_metadata(&metadata),
                file_name: name,
            },
            source: Source::Path(path.to_path_buf()),
        });
    }
    Ok(())
}

fn numbered(name: &str, n: u32) -> String {
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= 32 => name.split_at(dot),
        _ => (name, ""),
    };
    let mut end = stem.len().min(MAX_STEM_AND_EXT - extension.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    let stem = &stem[..end];
    match n {
        0 => format!("{stem}{extension}"),
        n => format!("{stem} ({n}){extension}"),
    }
}

/// Creates `directory` unless it is already a real folder. Never follows a link.
///
/// Creating comes first and the check second: parallel uploads share folders,
/// so "does not exist" can stop being true before the folder is made.
fn ensure_folder(directory: &Path) -> io::Result<()> {
    let error = match std::fs::create_dir(directory) {
        Ok(()) => return Ok(()),
        Err(error) => error,
    };
    match std::fs::symlink_metadata(directory) {
        Ok(m) if m.is_dir() => Ok(()),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} is not a folder", directory.display()),
        )),
        Err(_) => Err(error),
    }
}

/// Creates an empty file for the peer-supplied relative path `name` below
/// `destination`, never overwriting and never leaving `destination`. Blocking.
pub(super) fn reserve(destination: &Path, name: &str) -> io::Result<PathBuf> {
    let rules = Rules::current();
    let mut segments: Vec<String> = name
        .split(['/', '\\'])
        .filter(|s| !matches!(*s, "" | "." | ".."))
        .map(|s| sanitize(s, rules))
        .collect();
    let file_name = segments.pop().unwrap_or_else(|| "untitled".to_string());

    std::fs::create_dir_all(destination)?;
    let mut directory = destination.to_path_buf();
    for segment in segments {
        directory.push(segment);
        ensure_folder(&directory)?;
    }

    for n in 0..MAX_COLLISIONS {
        let path = directory.join(numbered(&file_name, n));
        match std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many files with the same name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collisions_get_a_number() {
        let root = std::env::temp_dir().join(format!("ls-files-{}", uuid::Uuid::new_v4()));
        let first = reserve(&root, "a/file.ext").unwrap();
        let second = reserve(&root, "a/file.ext").unwrap();
        assert_eq!(first, root.join("a").join("file.ext"));
        assert_eq!(second, root.join("a").join("file (1).ext"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn traversal_stays_inside() {
        let root = std::env::temp_dir().join(format!("ls-files-{}", uuid::Uuid::new_v4()));
        let path = reserve(&root, "../../etc/passwd").unwrap();
        assert_eq!(path, root.join("etc").join("passwd"));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Uploads run in parallel, so several of them may create the same folders
    /// at the same moment.
    #[test]
    fn parallel_reservations_share_new_folders() {
        const THREADS: usize = 8;
        let root = std::env::temp_dir().join(format!("ls-files-{}", uuid::Uuid::new_v4()));
        let barrier = std::sync::Barrier::new(THREADS);
        for round in 0..200 {
            let name = format!("{round}/folder/sub/file.ext");
            std::thread::scope(|scope| {
                let threads: Vec<_> = (0..THREADS)
                    .map(|_| {
                        scope.spawn(|| {
                            barrier.wait();
                            reserve(&root, &name)
                        })
                    })
                    .collect();
                for thread in threads {
                    thread.join().unwrap().unwrap();
                }
            });
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
