//! Installing and removing the desktop app, shared by Setup and `--uninstall`.
//!
//! Removal only ever deletes the files Setup wrote, and only from a folder that
//! holds Setup's marker file. A folder is removed only once it is empty.

use std::io::{self, Error};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const APP_NAME: &str = "R&A Velocity Send";
pub const EXE_NAME: &str = if cfg!(windows) {
    "ra-velocity-send-portable.exe"
} else {
    "ra-velocity-send-portable"
};
pub const UNINSTALLER_NAME: &str = if cfg!(windows) {
    "ra-velocity-send-uninstall.exe"
} else {
    "ra-velocity-send-uninstall"
};
/// The names used up to v3, so that those installs can be upgraded and removed.
const OLD_EXE_NAME: &str = if cfg!(windows) {
    "ra-velocity-send.exe"
} else {
    "ra-velocity-send"
};
const OLD_UNINSTALLER_NAME: &str = if cfg!(windows) {
    "ra-velocity-uninstall.exe"
} else {
    "ra-velocity-uninstall"
};
/// Every program name an install folder may hold.
pub const PROGRAM_NAMES: [&str; 4] = [
    EXE_NAME,
    UNINSTALLER_NAME,
    OLD_EXE_NAME,
    OLD_UNINSTALLER_NAME,
];
pub const MARKER: &str = ".ra-velocity-send-install";
const UNINSTALL_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\RAVelocitySend";

pub fn default_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        Some(dirs::data_local_dir()?.join("Programs").join(APP_NAME))
    } else {
        Some(dirs::home_dir()?.join(".local/bin"))
    }
}

/// The install folder for a folder picked in "Browse". Windows gets its own
/// subfolder, so the app is never scattered among other files.
pub fn folder_for(picked: PathBuf) -> PathBuf {
    if cfg!(windows) && picked.file_name().is_none_or(|n| n != APP_NAME) {
        picked.join(APP_NAME)
    } else {
        picked
    }
}

pub fn is_installed(dir: &Path) -> bool {
    // The programs first: most candidate folders do not exist at all.
    PROGRAM_NAMES.iter().any(|name| dir.join(name).is_file()) && dir.join(MARKER).is_file()
}

/// A command that never flashes a console window.
fn command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn run(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::other(format!("{command:?} failed: {status}")))
    }
}

/// Ends other running copies of the app in `dir`. Nothing to do is not an error.
pub fn stop_running(dir: &Path) {
    let me = std::process::id();
    if cfg!(windows) {
        let filter = format!("PID ne {me}");
        for name in [EXE_NAME, OLD_EXE_NAME] {
            let _ = command("taskkill")
                .args(["/F", "/IM", name, "/FI", &filter])
                .status();
        }
    } else if let Ok(processes) = std::fs::read_dir("/proc") {
        let targets = [dir.join(EXE_NAME), dir.join(OLD_EXE_NAME)];
        for entry in processes.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            if pid != me && std::fs::read_link(entry.path().join("exe")).is_ok_and(|p| targets.contains(&p))
            {
                let _ = command("kill").arg(pid.to_string()).status();
            }
        }
    }
    // Give the system a moment to release the file.
    std::thread::sleep(std::time::Duration::from_millis(500));
}

/// Writes one program next to its final name, then moves it into place.
fn write_program(dir: &Path, name: &str, payload: &[u8]) -> io::Result<()> {
    let part = dir.join(format!("{name}.part"));
    std::fs::write(&part, payload)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&part, dir.join(name))
}

/// Writes the app, the uninstaller and the marker that allows removing them.
pub fn extract(dir: &Path, app: &[u8], uninstaller: &[u8]) -> io::Result<()> {
    if app.is_empty() || uninstaller.is_empty() {
        return Err(Error::other(
            "this Setup was built without its programs. Use run.bat option 2, which builds \
             the app and the uninstaller before Setup",
        ));
    }
    std::fs::create_dir_all(dir)?;
    // Only a folder that Setup already marked can hold our old programs.
    let upgrade = dir.join(MARKER).is_file();
    // First, so that a half-written install can still be removed.
    std::fs::write(dir.join(MARKER), env!("CARGO_PKG_VERSION"))?;
    write_program(dir, UNINSTALLER_NAME, uninstaller)?;
    write_program(dir, EXE_NAME, app)?;
    if upgrade {
        // Last, so a failed upgrade keeps a working app. A file that is still
        // locked stays, and the uninstaller removes it later.
        for name in [OLD_EXE_NAME, OLD_UNINSTALLER_NAME] {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
    Ok(())
}

/// Creates the Windows shortcut in a special folder, or removes it when `exe`
/// is `None`. Paths travel as environment variables, so `&` needs no quoting.
fn windows_shortcut(folder: &str, exe: Option<&Path>) -> io::Result<()> {
    const SCRIPT: &str = "$ErrorActionPreference='Stop';\
        $p=Join-Path ([Environment]::GetFolderPath($env:RAV_FOLDER)) 'R&A Velocity Send.lnk';\
        if($env:RAV_EXE){$s=(New-Object -ComObject WScript.Shell).CreateShortcut($p);\
        $s.TargetPath=$env:RAV_EXE;$s.WorkingDirectory=Split-Path $env:RAV_EXE;$s.Save()}\
        elseif(Test-Path -LiteralPath $p){Remove-Item -LiteralPath $p}";
    let mut shell = command("powershell");
    shell
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("RAV_FOLDER", folder)
        .env_remove("RAV_EXE");
    if let Some(exe) = exe {
        shell.env("RAV_EXE", exe);
    }
    run(&mut shell)
}

/// The Linux launcher entries. macOS gets none.
fn linux_entries() -> [Option<PathBuf>; 2] {
    if !cfg!(target_os = "linux") {
        return [None, None];
    }
    [
        dirs::desktop_dir().map(|d| d.join("ra-velocity-send.desktop")),
        dirs::data_dir().map(|d| d.join("applications/ra-velocity-send.desktop")),
    ]
}

fn shortcuts(dir: &Path, desktop: bool, menu: bool) -> io::Result<()> {
    let exe = dir.join(EXE_NAME);
    if cfg!(windows) {
        windows_shortcut("Desktop", desktop.then_some(exe.as_path()))?;
        return windows_shortcut("Programs", menu.then_some(exe.as_path()));
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName={APP_NAME}\nExec=\"{}\"\nTerminal=false\nCategories=Network;\n",
        exe.display()
    );
    for (path, wanted) in linux_entries().into_iter().zip([desktop, menu]) {
        let Some(path) = path else { continue };
        if wanted {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, &entry)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
            }
        } else if path.exists() {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// Shortcuts, plus the per-user "Installed apps" entry on Windows.
pub fn register(dir: &Path, desktop: bool, menu: bool) -> io::Result<()> {
    shortcuts(dir, desktop, menu)?;
    if !cfg!(windows) {
        return Ok(());
    }
    let exe = dir.join(EXE_NAME);
    let uninstaller = dir.join(UNINSTALLER_NAME);
    let size_kb = (std::fs::metadata(&exe)?.len() + std::fs::metadata(&uninstaller)?.len()) / 1024;
    let text = [
        ("DisplayName", APP_NAME.to_string()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").to_string()),
        ("Publisher", "R&A".to_string()),
        ("DisplayIcon", exe.display().to_string()),
        ("InstallLocation", dir.display().to_string()),
        ("UninstallString", format!("\"{}\"", uninstaller.display())),
    ]
    .map(|(name, value)| (name, "REG_SZ", value));
    let numbers = [
        ("EstimatedSize", size_kb.to_string()),
        ("NoModify", "1".to_string()),
        ("NoRepair", "1".to_string()),
    ]
    .map(|(name, value)| (name, "REG_DWORD", value));
    for (name, kind, value) in text.into_iter().chain(numbers) {
        run(command("reg").args([
            "add",
            UNINSTALL_KEY,
            "/v",
            name,
            "/t",
            kind,
            "/d",
            &value,
            "/f",
        ]))?;
    }
    Ok(())
}

pub fn unregister(dir: &Path) -> io::Result<()> {
    shortcuts(dir, false, false)?;
    if cfg!(windows) {
        // Fails only when the key is already gone.
        let _ = command("reg")
            .args(["delete", UNINSTALL_KEY, "/f"])
            .status();
    }
    Ok(())
}

/// Settings, identity, favorites and history. Received files are kept.
pub fn remove_data() -> io::Result<()> {
    let Some(paths) = crate::paths::AppPaths::system() else {
        return Ok(());
    };
    match std::fs::remove_dir_all(paths.data_dir) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Removes the installed files, and the folder if nothing else is left in it.
///
/// Windows cannot delete a running program. When this program is inside `dir`,
/// a hidden `cmd` deletes the files a few seconds later: exit right after.
pub fn remove_files(dir: &Path) -> io::Result<()> {
    if !is_installed(dir) {
        return Err(Error::other("this folder was not installed by Setup"));
    }
    let files = [
        dir.join(EXE_NAME),
        dir.join(UNINSTALLER_NAME),
        dir.join(format!("{EXE_NAME}.part")),
        dir.join(format!("{UNINSTALLER_NAME}.part")),
        dir.join(OLD_EXE_NAME),
        dir.join(OLD_UNINSTALLER_NAME),
        dir.join(MARKER),
    ];
    #[cfg(windows)]
    if std::env::current_exe().is_ok_and(|exe| exe.parent() == Some(dir)) {
        use std::os::windows::process::CommandExt as _;
        command("cmd")
            .raw_arg(
                "/D /S /C \"ping 127.0.0.1 -n 4 >nul & del /f /q \"%RAV_APP%\" \"%RAV_UN%\" \
                 \"%RAV_OLD_APP%\" \"%RAV_OLD_UN%\" \"%RAV_MARK%\" & rmdir \"%RAV_DIR%\"\"",
            )
            .env("RAV_APP", &files[0])
            .env("RAV_UN", &files[1])
            .env("RAV_OLD_APP", dir.join(OLD_EXE_NAME))
            .env("RAV_OLD_UN", dir.join(OLD_UNINSTALLER_NAME))
            .env("RAV_MARK", dir.join(MARKER))
            .env("RAV_DIR", dir)
            // A working directory inside the folder would keep it alive.
            .current_dir(std::env::temp_dir())
            .spawn()?;
        return Ok(());
    }
    // The marker goes last: if a program is locked, this can be run again.
    for file in files {
        match std::fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    // Stays if anything else is in it.
    let _ = std::fs::remove_dir(dir);
    Ok(())
}

pub fn launch(dir: &Path) -> io::Result<()> {
    Command::new(dir.join(EXE_NAME))
        .current_dir(dir)
        .spawn()
        .map(drop)
}

/// Free bytes on the drive that would hold `dir`.
pub fn free_space(dir: &Path) -> Option<u64> {
    let existing = dir.ancestors().find(|p| p.is_dir())?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt as _;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDiskFreeSpaceExW(
                path: *const u16,
                available: *mut u64,
                total: *mut u64,
                free: *mut u64,
            ) -> i32;
        }
        let wide: Vec<u16> = existing.as_os_str().encode_wide().chain([0]).collect();
        let mut available = 0;
        // SAFETY: `wide` is NUL-terminated, and unused outputs may be null.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(available)
    }
    #[cfg(not(windows))]
    {
        let output = Command::new("df").arg("-Pk").arg(existing).output().ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        let kib: u64 = text
            .lines()
            .nth(1)?
            .split_whitespace()
            .nth(3)?
            .parse()
            .ok()?;
        Some(kib * 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_setup_folder_counts_as_installed_and_other_files_survive() {
        let dir = std::env::temp_dir().join(format!("rav-install-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(extract(&dir, b"app", &[]).is_err());
        assert!(remove_files(&dir).is_err());
        extract(&dir, b"app", b"uninstall").unwrap();
        assert!(is_installed(&dir));
        std::fs::write(dir.join("mine.txt"), "keep").unwrap();
        remove_files(&dir).unwrap();
        assert!(dir.join("mine.txt").exists());
        assert!(!dir.join(EXE_NAME).exists());
        assert!(!dir.join(UNINSTALLER_NAME).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_v3_install_is_recognised_upgraded_and_removed() {
        let dir = std::env::temp_dir().join(format!("rav-upgrade-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MARKER), "3").unwrap();
        std::fs::write(dir.join(OLD_EXE_NAME), "old").unwrap();
        assert!(is_installed(&dir));
        extract(&dir, b"app", b"uninstall").unwrap();
        assert!(!dir.join(OLD_EXE_NAME).exists());
        std::fs::write(dir.join(OLD_UNINSTALLER_NAME), "old").unwrap();
        remove_files(&dir).unwrap();
        assert!(!dir.exists());
    }
}
