//! Embeds the program icon.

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
            .set("FileDescription", "R&A Velocity Send Uninstaller");
        resource
            .compile()
            .expect("cannot embed the Windows resources");
    };
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    embed_icon();
}
