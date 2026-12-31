//! Finds installs by looking where one can be, never by walking the drives.
//!
//! Sources: this program's folder (added by the window), the registered
//! install, Setup's shortcuts, the standard install folders, and
//! `R&A Velocity Send` at the root or one folder down on each local drive.
//!
//! A folder counts only if it holds Setup's marker file and one of the
//! programs. A matching name is never enough: a source checkout or a folder of
//! the user's own could be called the same.

use localsend_core::install;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// What the window polls while the scan runs.
#[derive(Default)]
pub struct Progress {
    pub checked: AtomicU64,
    pub stop: AtomicBool,
    found: Mutex<Vec<PathBuf>>,
}

impl Progress {
    pub fn found(&self) -> Vec<PathBuf> {
        self.found.lock().map(|f| f.clone()).unwrap_or_default()
    }

    pub fn add(&self, dir: &Path) {
        if !install::is_installed(dir) {
            return;
        }
        if let Ok(mut found) = self.found.lock()
            && !found.iter().any(|d| same_folder(d, dir))
        {
            found.push(dir.to_path_buf());
        }
    }

    fn check(&self, dir: &Path) {
        if !self.stop.load(Ordering::Relaxed) {
            self.checked.fetch_add(1, Ordering::Relaxed);
            self.add(dir);
        }
    }
}

/// Windows paths differ in case between the registry, shortcuts and the disk.
fn same_folder(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        let text = |p: &Path| {
            p.to_string_lossy()
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_lowercase()
        };
        text(a) == text(b)
    } else {
        a == b
    }
}

/// Holds only deleted files, the system, or other programs' trees.
#[cfg_attr(not(windows), allow(dead_code))]
fn skipped(name: &str) -> bool {
    [
        "$Recycle.Bin",
        "System Volume Information",
        "Windows",
        "Recovery",
        "Users",
        "ProgramData",
        "SteamLibrary",
    ]
    .iter()
    .any(|other| name.eq_ignore_ascii_case(other))
}

/// Checks `<root>\R&A Velocity Send` and `<root>\*\R&A Velocity Send`: one
/// listing of the root, then one lookup per folder in it. This covers
/// `Programs`, `Program Files`, `Apps`, `Tools` and the like.
#[cfg_attr(not(windows), allow(dead_code))]
fn check_drive(root: &Path, progress: &Progress) {
    progress.check(&root.join(install::APP_NAME));
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if progress.stop.load(Ordering::Relaxed) {
            return;
        }
        // Links and junctions are not followed.
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && !skipped(&entry.file_name().to_string_lossy())
        {
            progress.check(&entry.path().join(install::APP_NAME));
        }
    }
}

pub fn scan(progress: &Progress) {
    // The exact places first. They cost a few file lookups.
    if let Some(dir) = install::default_dir() {
        progress.check(&dir);
    }
    #[cfg(windows)]
    {
        for dir in windows::registered_dirs() {
            progress.check(&dir);
        }
        for dir in windows::shortcut_dirs() {
            progress.check(&dir);
        }
        for variable in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(base) = std::env::var_os(variable) {
                progress.check(&PathBuf::from(base).join(install::APP_NAME));
            }
        }
        // In parallel, so that one disk that has to spin up delays only itself.
        rayon::scope(|scope| {
            for root in windows::drives() {
                scope.spawn(move |_| check_drive(&root, progress));
            }
        });
    };
}

/// The folder named by an `UninstallString`, quoted or not.
#[cfg_attr(not(windows), allow(dead_code))]
fn uninstaller_dir(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => command,
    };
    Path::new(program)
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

/// The working folder stored in a `.lnk` file (MS-SHLLINK), which Setup sets
/// to the install folder. Only Unicode shortcuts are read, which is what
/// Windows writes, so folder names in any language survive.
#[cfg_attr(not(windows), allow(dead_code))]
fn shortcut_working_dir(data: &[u8]) -> Option<PathBuf> {
    const HEADER: usize = 0x4C;
    const HAS_ID_LIST: u32 = 1 << 0;
    const HAS_LINK_INFO: u32 = 1 << 1;
    const HAS_NAME: u32 = 1 << 2;
    const HAS_RELATIVE_PATH: u32 = 1 << 3;
    const HAS_WORKING_DIR: u32 = 1 << 4;
    const IS_UNICODE: u32 = 1 << 7;

    let u16_at = |at: usize| -> Option<usize> {
        let bytes = data.get(at..at.checked_add(2)?)?;
        Some(usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
    };
    let u32_at = |at: usize| -> Option<u32> {
        let bytes = data.get(at..at.checked_add(4)?)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };

    if u32_at(0)? != HEADER as u32 {
        return None;
    }
    let flags = u32_at(0x14)?;
    if flags & HAS_WORKING_DIR == 0 || flags & IS_UNICODE == 0 {
        return None;
    }
    let mut at = HEADER;
    if flags & HAS_ID_LIST != 0 {
        at = at.checked_add(2 + u16_at(at)?)?;
    }
    if flags & HAS_LINK_INFO != 0 {
        at = at.checked_add(usize::try_from(u32_at(at)?).ok()?)?;
    }
    // Each string is a count of UTF-16 units, then the units.
    for present in [HAS_NAME, HAS_RELATIVE_PATH] {
        if flags & present != 0 {
            at = at.checked_add(2 + 2 * u16_at(at)?)?;
        }
    }
    let length = 2 * u16_at(at)?;
    let units: Vec<u16> = data
        .get(at.checked_add(2)?..at.checked_add(2 + length)?)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let text = String::from_utf16(&units).ok()?;
    (!text.is_empty()).then(|| PathBuf::from(text))
}

#[cfg(windows)]
mod windows {
    use super::{shortcut_working_dir, uninstaller_dir};
    use localsend_core::install;
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt as _;
    use std::path::PathBuf;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            key: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Fixed and removable drives. Network shares and optical drives are left
    /// alone.
    pub fn drives() -> Vec<PathBuf> {
        const REMOVABLE: u32 = 2;
        const FIXED: u32 = 3;
        // SAFETY: takes no arguments.
        let present = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|bit| present & (1 << bit) != 0)
            .filter_map(|bit| {
                let root = format!("{}:\\", char::from(b'A' + bit));
                // SAFETY: the argument is NUL-terminated.
                let kind = unsafe { GetDriveTypeW(wide(&root).as_ptr()) };
                matches!(kind, REMOVABLE | FIXED).then(|| PathBuf::from(root))
            })
            .collect()
    }

    /// A text value of Setup's "Installed apps" entry. Read directly, so that
    /// no process starts and no code page garbles the path.
    fn registry_text(name: &str) -> Option<String> {
        const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
        const RRF_RT_REG_SZ: u32 = 0x2;
        let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RAVelocitySend");
        let name = wide(name);
        let mut buffer = vec![0u16; 32 * 1024];
        let mut bytes = (buffer.len() * 2) as u32;
        // SAFETY: the strings are NUL-terminated, and `bytes` is the size of
        // `buffer` in bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status != 0 {
            return None;
        }
        let end = buffer.iter().position(|&unit| unit == 0)?;
        let text = OsString::from_wide(&buffer[..end]).into_string().ok()?;
        (!text.is_empty()).then_some(text)
    }

    pub fn registered_dirs() -> Vec<PathBuf> {
        let location = registry_text("InstallLocation").map(PathBuf::from);
        let uninstaller =
            registry_text("UninstallString").and_then(|command| uninstaller_dir(&command));
        location.into_iter().chain(uninstaller).collect()
    }

    /// Where the Desktop and Start Menu shortcuts point, for this user and for
    /// all users.
    pub fn shortcut_dirs() -> Vec<PathBuf> {
        let under = |variable: &str, rest: &str| {
            std::env::var_os(variable).map(|base| PathBuf::from(base).join(rest))
        };
        const MENU: &str = r"Microsoft\Windows\Start Menu\Programs";
        let file = format!("{}.lnk", install::APP_NAME);
        [
            // Follows a Desktop that OneDrive has moved.
            dirs::desktop_dir(),
            dirs::data_dir().map(|d| d.join(MENU)),
            under("PUBLIC", "Desktop"),
            under("ProgramData", MENU),
        ]
        .into_iter()
        .flatten()
        .filter_map(|folder| std::fs::read(folder.join(&file)).ok())
        .filter_map(|data| shortcut_working_dir(&data))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_install(dir: &Path, marked: bool) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(install::EXE_NAME), "x").unwrap();
        if marked {
            std::fs::write(dir.join(install::MARKER), "1").unwrap();
        }
    }

    #[test]
    fn a_drive_is_checked_two_levels_deep_and_only_marked_folders_count() {
        let root = std::env::temp_dir().join(format!("rav-scan-{}", std::process::id()));
        let top = root.join(install::APP_NAME);
        let nested = root.join("Programs").join(install::APP_NAME);
        let unmarked = root.join("src").join(install::APP_NAME);
        let system = root.join("Windows").join(install::APP_NAME);
        let deep = root.join("a/b").join(install::APP_NAME);
        for dir in [&top, &nested, &system, &deep] {
            fake_install(dir, true);
        }
        fake_install(&unmarked, false);
        let progress = Progress::default();
        check_drive(&root, &progress);
        assert_eq!(progress.found(), vec![top, nested]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_uninstall_string_gives_its_folder() {
        let expected = Some(PathBuf::from("/apps/R&A Velocity Send"));
        assert_eq!(
            uninstaller_dir("\"/apps/R&A Velocity Send/u.exe\""),
            expected
        );
        assert_eq!(uninstaller_dir("/apps/R&A Velocity Send/u.exe"), expected);
        assert_eq!(uninstaller_dir(""), None);
    }

    #[test]
    fn a_shortcut_gives_its_working_folder() {
        let folder = "D:\\כלים\\R&A Velocity Send";
        let mut data = vec![0u8; 0x4C];
        data[0] = 0x4C;
        // An ID list, a name and a working folder, in Unicode.
        data[0x14] = 0b1001_0101;
        data.extend([2, 0, 0, 0]);
        for text in ["name", folder] {
            let units: Vec<u16> = text.encode_utf16().collect();
            data.extend((units.len() as u16).to_le_bytes());
            data.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        }
        assert_eq!(shortcut_working_dir(&data), Some(PathBuf::from(folder)));
        assert_eq!(shortcut_working_dir(&data[..data.len() - 1]), None);
        assert_eq!(shortcut_working_dir(b"not a shortcut"), None);
    }
}
