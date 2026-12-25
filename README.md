<div align="center">

<img src="assets/img/R%26A-Velocity-Send-dark.png" alt="R&amp;A Velocity Send logo" width="220">

# **R&A Velocity Send**

*Ultra-fast, GPU-accelerated cross-device file & message transfer built in Rust + GPUI*

![Rust](https://img.shields.io/badge/Rust-1.100.1-000000?logo=rust&logoColor=white)
![GPUI](https://img.shields.io/badge/UI-GPUI-4DB6AC)
![Protocol](https://img.shields.io/badge/LocalSend_Protocol-v2.2-00796B)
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
| **System tray** | Show or hide the window, toggle Quick Save, quit. |
| **59 languages** | Including Hebrew and English. |
| **Light & dark** | Follows the system, with a matching logo for each. |

## 🚀 Build & run

Rust **1.100.1** is selected automatically by `rust-toolchain.toml`.

```sh
cargo run -p localsend-gpui       # run in development
cargo build --release             # optimized build
cargo test --workspace            # all tests (one needs IPv6 loopback)
cargo build --profile release-small   # smaller binary
```

The release binary is `target/release/ra-velocity-send.exe` on Windows and
`target/release/ra-velocity-send` elsewhere.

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
crates/localsend-gpui   desktop binary (`ra-velocity-send`)
assets/                 logos and translations (`i18n/ext/`: this app's own strings)

crates/localsend-gpui/src
  app.rs              model: mirrors snapshots and events, sends commands
  desktop.rs          window lifecycle, close and quit
  tray.rs             tray icon: ksni on Linux, tray-icon on Windows and macOS
  staging.rs          the queue of things to send
  devices.rs          recipients: favorites and discovered devices
  address.rs          manual address parsing
  theme.rs            light and dark colors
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
  views/logo.rs       light and dark logo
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
