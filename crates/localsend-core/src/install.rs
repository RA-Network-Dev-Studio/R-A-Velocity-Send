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
/// The icon Setup writes beside the programs, for shortcuts and "Installed apps".
pub const ICON_NAME: &str = "ra-velocity-send.ico";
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

/// The per-user Explorer menu: one for files, one for folders. No elevation.
pub const MENU_KEYS: [&str; 2] = [
    r"HKCU\Software\Classes\*\shell\RAVelocitySend",
    r"HKCU\Software\Classes\Directory\shell\RAVelocitySend",
];
pub const MENU_PEERS: usize = 8;

/// The cascading menu as it should be on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextMenu {
    pub exe: PathBuf,
    pub title: String,
    pub queue: String,
    pub peers: Vec<MenuPeer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuPeer {
    pub fingerprint: String,
    pub label: String,
}

/// A fingerprint comes from the network and ends up in a command line, so only
/// characters that cannot end an argument or name a variable are accepted.
pub fn safe_target(target: &str) -> bool {
    (1..=128).contains(&target.len())
        && !target.starts_with('-')
        && target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

/// Makes a text (with a peer's chosen name in it) safe to show in a menu:
/// no control characters, no `@dll,-id` indirection, and a literal `&`.
pub fn menu_label(text: &str) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    let clean: String = clean.trim_start_matches('@').chars().take(80).collect();
    clean.replace('&', "&&")
}

/// The `reg add` arguments that build `menu` under `root`.
fn menu_commands(root: &str, menu: &ContextMenu) -> Vec<Vec<String>> {
    let exe = menu.exe.display();
    let value = |key: &str, name: &str, data: String| -> Vec<String> {
        [
            "add",
            key,
            "/v",
            name,
            "/t",
            "REG_SZ",
            "/d",
            data.as_str(),
            "/f",
        ]
        .map(String::from)
        .to_vec()
    };
    let default = |key: &str, data: String| -> Vec<String> {
        ["add", key, "/ve", "/t", "REG_SZ", "/d", data.as_str(), "/f"]
            .map(String::from)
            .to_vec()
    };
    let mut commands = vec![
        value(root, "MUIVerb", menu_label(&menu.title)),
        value(root, "Icon", format!("{exe},0")),
        value(root, "SubCommands", String::new()),
    ];
    let mut item = |name: String, label: &str, arguments: String| {
        let key = format!(r"{root}\shell\{name}");
        commands.push(value(&key, "MUIVerb", menu_label(label)));
        let run = format!("\"{exe}\" {arguments} \"%1\"");
        commands.push(default(&format!(r"{key}\command"), run));
    };
    item("00_queue".into(), &menu.queue, "--queue".into());
    let peers = menu.peers.iter().filter(|p| safe_target(&p.fingerprint));
    for (index, peer) in peers.take(MENU_PEERS).enumerate() {
        item(
            format!("{:02}_peer_{index}", index + 1),
            &peer.label,
            format!("--send-to \"{}\"", peer.fingerprint),
        );
    }
    commands
}

/// Replaces the Explorer menu. Does nothing outside Windows.
pub fn write_context_menu(menu: &ContextMenu) -> io::Result<()> {
    if !cfg!(windows) {
        return Ok(());
    }
    for root in MENU_KEYS {
        // Drops peers that have left. Fails only if there is nothing yet.
        let _ = command("reg")
            .args(["delete", &format!(r"{root}\shell"), "/f"])
            .output();
        for arguments in menu_commands(root, menu) {
            run(command("reg")
                .args(arguments)
                .stdout(std::process::Stdio::null()))?;
        }
    }
    Ok(())
}

pub fn remove_context_menu() {
    if cfg!(windows) {
        for root in MENU_KEYS {
            // Fails only when the key is already gone.
            let _ = command("reg").args(["delete", root, "/f"]).output();
        }
    }
}

/// Setup's English menu without peers. The app localizes and fills it.
fn register_context_menu(exe: PathBuf) {
    use crate::storage::Persisted as _;
    let enabled = crate::paths::AppPaths::system()
        .and_then(|p| crate::settings::Settings::load(&p.data_dir).ok())
        .is_none_or(|s| s.explorer_context_menu);
    let menu = ContextMenu {
        exe,
        title: format!("Send with {APP_NAME}"),
        queue: "Add to Transfer Queue".into(),
        peers: Vec::new(),
    };
    // The app works without the menu, so this never fails an install.
    if enabled {
        if let Err(error) = write_context_menu(&menu) {
            tracing::warn!("cannot add the Explorer menu: {error}");
        }
    }
}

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
            if pid != me
                && std::fs::read_link(entry.path().join("exe")).is_ok_and(|p| targets.contains(&p))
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

/// Writes the app, the uninstaller, the icon and the marker that allows removing them.
pub fn extract(dir: &Path, app: &[u8], uninstaller: &[u8], icon: &[u8]) -> io::Result<()> {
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
    std::fs::write(dir.join(ICON_NAME), icon)?;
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
        $s.TargetPath=$env:RAV_EXE;$s.WorkingDirectory=$env:RAV_DIR;\
        $s.IconLocation=$env:RAV_ICON+',0';$s.Save()}\
        elseif(Test-Path -LiteralPath $p){Remove-Item -LiteralPath $p}";
    let mut shell = command("powershell");
    shell
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("RAV_FOLDER", folder)
        .env_remove("RAV_EXE")
        .env_remove("RAV_DIR")
        .env_remove("RAV_ICON");
    if let Some(exe) = exe {
        shell.env("RAV_EXE", exe);
        if let Some(dir) = exe.parent() {
            shell
                .env("RAV_DIR", dir)
                .env("RAV_ICON", dir.join(ICON_NAME));
        }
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

/// Tells Explorer that icons changed, so it drops its cached ones.
#[cfg(windows)]
fn refresh_shell_icons() {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHChangeNotify(
            event: i32,
            flags: u32,
            item1: *const std::ffi::c_void,
            item2: *const std::ffi::c_void,
        );
    }
    // SAFETY: SHCNE_ASSOCCHANGED with SHCNF_IDLIST takes two null items.
    unsafe { SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null()) };
}

/// Shortcuts, plus the per-user "Installed apps" entry on Windows.
pub fn register(dir: &Path, desktop: bool, menu: bool) -> io::Result<()> {
    shortcuts(dir, desktop, menu)?;
    if !cfg!(windows) {
        return Ok(());
    }
    let exe = dir.join(EXE_NAME);
    let uninstaller = dir.join(UNINSTALLER_NAME);
    let icon = dir.join(ICON_NAME);
    let size_kb = (std::fs::metadata(&exe)?.len()
        + std::fs::metadata(&uninstaller)?.len()
        + std::fs::metadata(&icon)?.len())
        / 1024;
    let text = [
        ("DisplayName", APP_NAME.to_string()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").to_string()),
        ("Publisher", "R&A".to_string()),
        ("DisplayIcon", format!("{},0", icon.display())),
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
    register_context_menu(exe);
    #[cfg(windows)]
    refresh_shell_icons();
    Ok(())
}

pub fn unregister(dir: &Path) -> io::Result<()> {
    remove_context_menu();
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
        dir.join(ICON_NAME),
        dir.join(MARKER),
    ];
    #[cfg(windows)]
    if std::env::current_exe().is_ok_and(|exe| exe.parent() == Some(dir)) {
        use std::os::windows::process::CommandExt as _;
        command("cmd")
            .raw_arg(
                "/D /S /C \"ping 127.0.0.1 -n 4 >nul & del /f /q \"%RAV_APP%\" \"%RAV_UN%\" \
                 \"%RAV_OLD_APP%\" \"%RAV_OLD_UN%\" \"%RAV_ICO%\" \"%RAV_MARK%\" & rmdir \"%RAV_DIR%\"\"",
            )
            .env("RAV_APP", &files[0])
            .env("RAV_UN", &files[1])
            .env("RAV_OLD_APP", dir.join(OLD_EXE_NAME))
            .env("RAV_OLD_UN", dir.join(OLD_UNINSTALLER_NAME))
            .env("RAV_ICO", dir.join(ICON_NAME))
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
    fn the_menu_cannot_be_injected_into_by_a_peer() {
        for bad in ["", "a\" \"C:\\x", "%TEMP%", "a b", "a&calc", "-x"] {
            assert!(!safe_target(bad), "{bad}");
        }
        assert_eq!(menu_label("@shell32.dll,-1\n R&A"), "shell32.dll,-1 R&&A");
        let peer = |f: &str| MenuPeer {
            fingerprint: f.into(),
            label: "Send to A".into(),
        };
        let mut peers = vec![peer("x\" evil")];
        peers.extend((0..10).map(|i| peer(&format!("AB{i}"))));
        let menu = ContextMenu {
            exe: PathBuf::from(r"C:\R&A\app.exe"),
            title: "Send".into(),
            queue: "Queue".into(),
            peers,
        };
        let commands = menu_commands(MENU_KEYS[0], &menu);
        // 3 parent values, then 2 each for the queue and 8 peers.
        assert_eq!(commands.len(), 3 + 2 * (1 + MENU_PEERS));
        let text = commands.concat().join("\n");
        assert!(text.contains(r#""C:\R&A\app.exe" --queue "%1""#));
        assert!(text.contains(r#""C:\R&A\app.exe" --send-to "AB0" "%1""#));
        assert!(text.contains(r"shell\01_peer_0") && !text.contains("evil"));
    }

    #[test]
    fn only_a_setup_folder_counts_as_installed_and_other_files_survive() {
        let dir = std::env::temp_dir().join(format!("rav-install-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(extract(&dir, b"app", &[], b"icon").is_err());
        assert!(remove_files(&dir).is_err());
        extract(&dir, b"app", b"uninstall", b"icon").unwrap();
        assert!(is_installed(&dir));
        std::fs::write(dir.join("mine.txt"), "keep").unwrap();
        remove_files(&dir).unwrap();
        assert!(dir.join("mine.txt").exists());
        assert!(!dir.join(EXE_NAME).exists());
        assert!(!dir.join(UNINSTALLER_NAME).exists());
        assert!(!dir.join(ICON_NAME).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_v3_install_is_recognised_upgraded_and_removed() {
        let dir = std::env::temp_dir().join(format!("rav-upgrade-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MARKER), "3").unwrap();
        std::fs::write(dir.join(OLD_EXE_NAME), "old").unwrap();
        assert!(is_installed(&dir));
        extract(&dir, b"app", b"uninstall", b"icon").unwrap();
        assert!(!dir.join(OLD_EXE_NAME).exists());
        std::fs::write(dir.join(OLD_UNINSTALLER_NAME), "old").unwrap();
        remove_files(&dir).unwrap();
        assert!(!dir.exists());
    }
}
