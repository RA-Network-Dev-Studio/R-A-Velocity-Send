//! Copies the app and the uninstaller into `OUT_DIR` so Setup can embed them,
//! and embeds the program icon.
//!
//! A release build fails if either program is missing. A debug build (check,
//! test, run) falls back to empty payloads, and that Setup refuses to install.

use std::path::{Path, PathBuf};
use std::{env, fs};

/// Anything smaller is not one of our programs.
const MIN_PROGRAM_BYTES: u64 = 100 * 1024;

/// `<workspace>/target/<profile>/<name>`, for a build directory kept apart
/// from the target directory. Not for cross builds: that file would be for the
/// wrong machine.
fn fallback(profile: &Path, name: &str) -> Option<PathBuf> {
    if env::var_os("TARGET") != env::var_os("HOST") {
        return None;
    }
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR")?);
    let path = manifest
        .join("../../target")
        .join(profile.file_name()?)
        .join(name);
    path.is_file().then_some(path)
}

fn embed(out: &Path, program: &str, variable: &str, payload: &str) {
    println!("cargo:rerun-if-env-changed={variable}");
    let windows = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let name = format!("{program}{}", if windows { ".exe" } else { "" });
    // OUT_DIR is <profile>/build/<package>-<hash>/out, or with Cargo's newer
    // layout <profile>/build/<package>/<hash>/out. Look for `build` by name,
    // because the number of levels differs.
    let profile = out
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|n| n == "build"))
        .and_then(Path::parent)
        .expect("OUT_DIR is inside a profile's build directory");
    let built = profile.join(&name);
    // Watched even when overridden or missing, so that compiling the program
    // always runs this script again.
    println!("cargo:rerun-if-changed={}", built.display());
    let source = match env::var_os(variable).filter(|value| !value.is_empty()) {
        Some(path) => PathBuf::from(path),
        None if built.is_file() => built,
        None => fallback(profile, &name).unwrap_or(built),
    };
    println!("cargo:rerun-if-changed={}", source.display());
    let usable = fs::metadata(&source).is_ok_and(|m| m.is_file() && m.len() >= MIN_PROGRAM_BYTES);
    let target = out.join(payload);
    if usable {
        fs::copy(&source, target).expect("cannot copy a program into OUT_DIR");
        return;
    }
    // `PROFILE` is "release" for every profile that inherits from it. It
    // describes the program being built, unlike `cfg(debug_assertions)`, which
    // in a build script describes the script itself.
    if env::var("PROFILE").is_ok_and(|p| p == "release") {
        panic!(
            "\n\nSetup needs {name}, but {} is missing or under 100 KB.\n\
             Use run.bat option 2, or first run:\n\
             \x20   cargo build --release --bin ra-velocity-send-portable\n\
             \x20   cargo build --release --bin ra-velocity-send-uninstall\n\n",
            source.display()
        );
    }
    fs::write(target, []).expect("cannot write an empty payload");
}

/// Gives the Windows executable its icon (resource 1, which GPUI also uses for
/// the window and the taskbar) and its name in Task Manager.
fn embed_icon() {
    const ICON: &str = "../../assets/img/ra-velocity-send.ico";
    println!("cargo:rerun-if-changed={ICON}");
    // Build dependencies for Windows exist only on a Windows host.
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon(ICON)
            .set("ProductName", "R&A Velocity Send")
            .set("FileDescription", "R&A Velocity Send Setup");
        resource
            .compile()
            .expect("cannot embed the Windows resources");
    };
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    embed(
        &out,
        "ra-velocity-send-portable",
        "RA_VELOCITY_APP_BIN",
        "app.bin",
    );
    embed(
        &out,
        "ra-velocity-send-uninstall",
        "RA_VELOCITY_UNINSTALL_BIN",
        "uninstaller.bin",
    );
    embed_icon();
}
