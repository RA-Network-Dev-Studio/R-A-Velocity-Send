<div align="center">

<img src="assets/img/R%26A-Velocity-Send-dark.png" alt="R&amp;A Velocity Send logo" width="220">

# **R&A Velocity Send**

*Ultra-fast, GPU-accelerated cross-device file & message transfer built in Rust + GPUI*

![Rust](https://img.shields.io/badge/Rust-1.100.1-000000?logo=rust&logoColor=white)
![GPUI](https://img.shields.io/badge/UI-GPUI-00E5FF)
![Protocol](https://img.shields.io/badge/LocalSend_Protocol-v2.2-0284C7)
![Platforms](https://img.shields.io/badge/Windows_%7C_Linux_%7C_macOS-blue)
![License](https://img.shields.io/badge/License-Apache--2.0-lightgrey)

[Features](#-features) · [Build & run](#-build--run) · [Architecture](#-architecture) · [Attribution](#-attribution)

</div>

---

R&A Velocity Send moves files, folders and messages directly between devices on your
network, with no cloud and no account. It speaks LocalSend Protocol v2.2, so it works
with the standard LocalSend apps on phones and computers.

## ✨ Features

| | |
|---|---|
| **Native GPU rendering** | A Rust app drawn with GPUI. No Electron, no web view. |
| **Parallel HTTPS transfers** | Up to 3 files upload at once, each streamed in chunks. |
| **Automatic discovery** | LAN multicast and subnet scan, plus favorites. |
| **Manual address** | Reach a device by IP or host name, for example over Tailscale. |
| **You stay in control** | Accept or decline, pick individual files, require a PIN. |
| **Quick Save** | Off, favorites only, or everyone. |
| **System tray** | A glass popup on Windows and macOS (jump to a tab, Quick Save, open, restart, quit); the native menu on Linux. |
| **59 languages** | Including Hebrew and English. |
| **Light & dark** | Follows the system, with a matching logo for each. |

## 🆕 v2.1

* **Compact elevated tray popup.** A small (268×355) glass popup that floats above the taskbar.
* **Automatic RTL.** Hebrew and other right-to-left languages mirror the whole layout.
* **Smart Tailscale cockpit.** See your tailnet, install or start Tailscale, and send to a peer in one click.
* **Windows Explorer right-click send.** Right-click a file or folder → *Send with R&A Velocity Send* → queue it, or send it straight to an online device (up to 8).

### Explorer menu

* On **Windows 11** it is under **Show more options** (or Shift + right-click).
* Per user (`HKCU`), so no administrator prompt. Setup adds it, the app keeps the device list current while it runs, and the uninstaller removes it. A portable copy adds it too.
* Turn it off in **Settings → General → Show in Windows Explorer right-click menu**.
* Windows offers it for up to 15 selected items.
* Choosing a device sends only what you selected, not the rest of the queue.

### Command line and single instance

```
ra-velocity-send-portable.exe --queue <PATH>...
ra-velocity-send-portable.exe --send-to <FINGERPRINT|HOST[:PORT]> <PATH>...
```

Only one copy runs per user. A second launch hands its request to the first over `127.0.0.1`, authenticated by a random token in the data folder (`ipc.port`), and exits.

## 🧊 v3: Liquid Glass, three programs

**Highlights**

* **See-through glass.** On Windows and macOS the desktop shows, blurred, through the window: the backdrop is 47% opaque in dark mode and 52% in light mode. Linux and FreeBSD keep a solid backdrop.
* **Layered depth.** Cards with a 1 px rim, a top highlight and a faint drop shadow; a sheen on the title bar and toolbar.
* **Readable text.** Secondary and muted colors are stronger than in v2 to hold up over the blur. Over a pure white wallpaper, dark mode's smallest muted text is the weakest spot (about 3:1).
* **Tray popup** in the same glass, with corners matching the Windows 11 rounding.
* **Setup and uninstaller** share the look.

**Quick start (Windows 11):** double-click `run.bat`. `[1]` runs the app in development mode. `[2]` builds all three programs into `target\release` in the right order, then offers to launch the app or Setup.

If the window looks solid, turn on *Settings → Personalization → Colors → Transparency effects*. Windows also switches transparency off in battery saver.

| Program | Crate | What it is |
| --- | --- | --- |
| `ra-velocity-send-portable.exe` | `crates/localsend-gpui` | The app: Receive, Send, History, Settings |
| `ra-velocity-send-uninstall.exe` | `crates/ra-velocity-uninstall` | Standalone uninstaller |
| `ra-velocity-send-setup.exe` | `crates/ra-velocity-installer` | Standalone Setup, with the other two inside |

`crates/ra-velocity-ui` holds the shared design tokens, window chrome, fonts and icons.

**Build order matters.** Setup embeds the other two programs, and Cargo cannot order binaries, so use `run.bat` option `[2]` or:

```
cargo build --release --bin ra-velocity-send-portable
cargo build --release --bin ra-velocity-send-uninstall
cargo build --release --bin ra-velocity-send-setup
```

A release build of Setup stops with an error if either program is missing, so a plain `cargo build --release` fails on a clean tree. `RA_VELOCITY_APP_BIN` and `RA_VELOCITY_UNINSTALL_BIN` override where Setup takes the programs from.

The icon is `assets/img/ra-velocity-send.ico`; `python tools/make_icons.py` regenerates it and the tray icon.

**Setup** installs per user, without administrator rights, and registers the uninstaller in *Installed apps*.

**Uninstaller** opens from Settings → Danger Zone or from *Installed apps*. It does not walk the drives. It checks its own folder, the registered install, the shortcuts, the standard install folders, and `R&A Velocity Send` at the root or one folder down on each fixed or removable drive. A custom install deeper than that is found only through the registry or a shortcut. A folder counts only with Setup's marker file. Only files Setup wrote are removed, and a folder goes only once it is empty. Received files are kept. Saved data is deleted only if you tick the box.

The Setup, uninstaller and Danger Zone texts are in English only.

### Where the glass differs from the web prototype

* GPUI blurs the window as a whole, not each card. Cards are translucent layers over that blur.
* Windows rounds the outer corners itself, with a smaller radius than the prototype's 24 px.
* The aurora is three still glows, without the grid or drift.

### Third-party assets

Plus Jakarta Sans, DM Sans and JetBrains Mono (SIL OFL 1.1, `assets/fonts/`), and Lucide icons (ISC, `assets/icons/LICENSE`).

## 🚀 Build & run

Rust **1.100.1** is selected automatically by `rust-toolchain.toml`.

```sh
cargo run --bin ra-velocity-send-portable  # run in development
cargo build --release --bin ra-velocity-send-portable   # optimized app
cargo test --workspace            # all tests (one needs IPv6 loopback)
cargo build --profile release-small --bin ra-velocity-send-portable   # smaller binary
```

The release binary is `target/release/ra-velocity-send-portable.exe` on Windows and
`target/release/ra-velocity-send-portable` elsewhere.

### Requirements

| Platform | What you need |
|---|---|
| **Windows** | MSVC build tools and the Windows SDK |
| **macOS** | Xcode command line tools |
| **Linux** | The packages below |

Ubuntu 24.04:

```sh
sudo apt install build-essential pkg-config cmake clang libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev \
  libfreetype-dev libx11-xcb-dev libxcb1-dev
```

The Linux tray needs a StatusNotifierItem host (built into KDE; GNOME needs the
AppIndicator extension). File dialogs need an XDG desktop portal.

Settings, identity, favorites and history are stored in the platform data
directory under `ra-velocity-send/`.

## 🧩 Architecture

The crate names keep the `localsend-` prefix, which names the protocol they implement.

```
crates/localsend-core   headless library
  src/{crypto,discovery,http,model,multicast,util,webrtc}   from upstream packages/core
  src/{engine,settings,identity,storage,paths}              new
crates/localsend-gpui   desktop binary (`ra-velocity-send-portable`)
crates/ra-velocity-ui        shared design system
crates/ra-velocity-uninstall uninstaller and install finder
crates/ra-velocity-installer Setup wizard
assets/                 logos and translations (`i18n/ext/`: this app's own strings)

crates/localsend-gpui/src
  app.rs              model: mirrors snapshots and events, sends commands
  desktop.rs          window lifecycle, close and quit
  tray.rs             tray icon: ksni on Linux, tray-icon on Windows and macOS
  staging.rs          the queue of things to send
  devices.rs          recipients: favorites and discovered devices
  address.rs          manual address parsing
  theme.rs            re-exports the shared design tokens
  format.rs           sizes, percentages and local times
  i18n.rs             translations: tr() and trf()
  views/shell.rs      window layout, navigation, server badge
  views/receive.rs    device card, Quick Save, messages
  views/send.rs       staging queue, drop, devices, manual connection
  views/history.rs    sent and received items
  views/settings.rs   settings and input validation
  views/text_input.rs text field with selection, clipboard and IME support
  views/ui_tests.rs   headless send, history and settings flows
  views/transfers.rs  progress and result cards
  views/dialogs.rs    accept/decline and PIN entry
  views/components.rs buttons, cards, progress bars
```

The UI talks to the engine through three channels: `send(Command)` for requests,
`state()` for the latest `Snapshot`, and `events()` for one-off events.

### Languages

The language follows `locale` in `settings.json` (e.g. `"he"`), else `LC_ALL`,
`LC_MESSAGES` or `LANG`, else English. The app's own strings are translated into
en, he, es-ES, de, fr and zh-CN; other languages show those in English. Error
details from the core are English. Layout is not mirrored for right-to-left
languages.

## 🪟 Tray behavior

"Minimize to tray" is off by default. When it is on and a tray exists, closing
the window keeps receiving: macOS hides the app, while Windows and Linux close
the window and open a new one on request or when a transfer or PIN needs an
answer. Text typed but not yet added is lost with the window. Without a tray,
or with the option off, closing quits.

There is no single-instance check: starting the app again while it sits in the
tray starts a second copy, which finds the port in use.

## 🚧 Current limitations

- Transfers: link send mode and web share
- Desktop: clipboard sending, autostart, context menu, single instance, window
  placement, taskbar progress
- Importing settings, favorites or identity from LocalSend or from `localsend-rs`
- History keeps 200 entries, and device names use English word lists only.
- `webrtc` and `webrtc-signaling` are optional features, off by default.

## 🙏 Attribution

R&A Velocity Send is derived from [LocalSend](https://github.com/localsend/localsend)
and implements LocalSend Protocol v2.2. It is a modified, desktop-only Rust rebuild:
the Flutter app, mobile wrappers, CLI and signaling server are removed. It is not an
official LocalSend release. Licensed under Apache-2.0; see [`LICENSE`](LICENSE).
