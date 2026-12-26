<div align="center">

<img src="assets/img/R%26A-Velocity-Send-dark.png" alt="R&A Velocity Send logo" width="200">

# **R&A Velocity Send**

**Your files, across the room in one move. No cloud, no account, just your network.**

*GPU-accelerated file and message transfer in Rust + GPUI, wrapped in Liquid Glass.*

[![Rust](https://img.shields.io/badge/Rust-1.100.1-000000?style=for-the-badge&logo=rust&logoColor=white)](#-build-from-source)
[![GPUI](https://img.shields.io/badge/GPUI-0.3-00E5FF?style=for-the-badge)](#-architecture)
[![Protocol](https://img.shields.io/badge/LocalSend_Protocol-v2.2-0284C7?style=for-the-badge)](#-attribution--license)
[![Platforms](https://img.shields.io/badge/Windows_%7C_macOS_%7C_Linux-152131?style=for-the-badge)](#-build-from-source)
[![License](https://img.shields.io/badge/License-Apache--2.0-lightgrey?style=for-the-badge)](LICENSE)

[Preview](#-interface-preview) · [Features](#-features) · [Windows](#-made-for-windows) · [Build](#-build-from-source) · [Architecture](#-architecture) · [Limitations](#-current-limitations)

**v2.1.0** · by **R&A Network Dev Studio**

</div>

---

R&A Velocity Send moves files, folders and messages directly between devices. It speaks
**LocalSend Protocol v2.2**, so it works with the standard LocalSend apps on phones and computers.

## 📸 Interface preview

<div align="center">

<img src="assets/screenshots/receive-dark.png" alt="Receive screen in the dark theme" width="92%">

<sub><b>Receive Cockpit</b> · Neon Midnight Glass</sub>

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="assets/screenshots/send-dropzone.png" alt="Send screen with the drop zone" width="100%"><br>
      <sub><b>Send &amp; Dropzone Portal</b></sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="assets/screenshots/tailscale.png" alt="Tailscale cockpit" width="100%"><br>
      <sub><b>Smart Tailscale Mesh Cockpit</b></sub>
    </td>
  </tr>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="assets/screenshots/light-mode.png" alt="The app in the light theme" width="100%"><br>
      <sub><b>Frosted Ice Glass</b> · Light Mode</sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="assets/screenshots/tray-and-rtl.png" alt="Glass system tray popup menu" width="100%"><br>
      <sub><b>Glassmorphic System Tray Popup</b></sub>
    </td>
  </tr>
</table>

</div>

## ✨ Features

### Transfer

| | |
|---|---|
| ⚡ **Parallel HTTPS** | Up to 3 files upload at once, each streamed in chunks. |
| 📡 **Automatic discovery** | LAN multicast and subnet scan, plus favorites. |
| 🎯 **Manual address** | Reach a device by IP or host name. |
| 🔐 **You stay in control** | Accept or decline, pick individual files, require a PIN. |
| 💾 **Quick Save** | Off, favorites only, or everyone. |

### Experience

| | |
|---|---|
| 🚀 **Native GPU rendering** | Drawn with GPUI. No Electron, no web view. |
| 🌍 **59 languages** | Including Hebrew and English. |
| 🔁 **Automatic RTL / LTR** | Right-to-left languages such as Hebrew mirror the whole layout. |
| 🌓 **Light and dark** | Follows the system, with a matching logo for each. |

## 🧊 Liquid Glass design

An Apple-inspired Liquid Glass look: translucent layers, specular rims and a soft aurora over the blurred desktop.

| Theme | Base color | Backdrop opacity |
|---|---|---|
| **Neon Midnight** | `#152131` | 47% |
| **Frosted Ice** | `#f3f4f4` | 52% |

Blur applies on Windows and macOS. Linux and FreeBSD use a solid backdrop.

> [!TIP]
> Window looks solid on Windows? Turn on **Settings → Personalization → Colors → Transparency effects**. Battery saver also switches transparency off.

## 🪟 Made for Windows

### Smart Tailscale Cockpit

Your tailnet, inside the app:

* **Auto-detects** Tailscale.
* **Launches** it in one click.
* **Installs** it through `winget` if it is missing.
* **Sends** to a peer in one click.

### Explorer right-click send

Right-click a file or folder → **Send with R&A Velocity Send** → add it to the queue, or send it straight to an online device from the cascading menu (up to 8 devices).

<details>
<summary><b>Explorer menu details</b></summary>

<br>

* On Windows 11 it is under **Show more options** (or Shift + right-click).
* It is per user (`HKCU`), so there is no administrator prompt.
* Setup adds it, the app keeps the device list current while running, and the uninstaller removes it. A portable copy adds it too.
* Turn it off in **Settings → General → Show in Windows Explorer right-click menu**.
* Windows offers it for up to 15 selected items.
* Choosing a device sends only your selection, not the rest of the queue.

</details>

<details>
<summary><b>Single instance and command line</b></summary>

<br>

```
ra-velocity-send-portable.exe --queue <PATH>...
ra-velocity-send-portable.exe --send-to <FINGERPRINT|HOST[:PORT]> <PATH>...
```

Only one copy runs per user. A second launch hands its request to the first over `127.0.0.1`, authenticated by a random token in the data folder (`ipc.port`), and exits.

</details>

### System tray

A custom floating glass popup on Windows and macOS: jump to a tab, set Quick Save, open, restart or quit. Linux uses the native menu.

"Minimize to tray" is off by default. When on, closing the window keeps the app receiving.

## 📦 Three standalone executables

| Executable | Role |
|---|---|
| `ra-velocity-send-setup.exe` | Setup wizard with the other two programs inside. Installs per user, no administrator rights. |
| `ra-velocity-send-portable.exe` | The app: Receive, Send, History, Settings. |
| `ra-velocity-send-uninstall.exe` | Uninstaller, opened from **Settings → Danger Zone** or **Installed apps**. |

<details>
<summary><b>What the uninstaller removes</b></summary>

<br>

* It does not walk your drives. It checks its own folder, the registered install, shortcuts, standard install folders, and `R&A Velocity Send` at the root or one folder down on each fixed or removable drive.
* A custom install deeper than that is found only through the registry or a shortcut.
* A folder counts only if it has Setup's marker file.
* Only files Setup wrote are removed, and a folder goes only once empty.
* Received files are kept. Saved data is deleted only if you tick the box.

</details>

## 🔧 Build from source

Rust **1.100.1** is selected automatically by `rust-toolchain.toml`.

### Windows 11 quick start

Install the MSVC build tools and the Windows SDK, then double-click **`run.bat`**:

| Option | Result |
|---|---|
| `[1]` | Runs the app in development mode. |
| `[2]` | Builds all three programs into `target\release` in the right order, then offers to launch the app or Setup. |

### Manual build

Setup embeds the other two programs, so **build order matters**:

```sh
cargo build --release --bin ra-velocity-send-portable
cargo build --release --bin ra-velocity-send-uninstall
cargo build --release --bin ra-velocity-send-setup
```

A plain `cargo build --release` fails on a clean tree. `RA_VELOCITY_APP_BIN` and `RA_VELOCITY_UNINSTALL_BIN` override where Setup takes the programs from.

### Everyday commands

```sh
cargo run --bin ra-velocity-send-portable     # run in development
cargo test --workspace                        # all tests (one needs IPv6 loopback)
cargo build --profile release-small --bin ra-velocity-send-portable   # smaller binary
```

| Platform | Requirements |
|---|---|
| **Windows** | MSVC build tools and the Windows SDK |
| **macOS** | Xcode command line tools |
| **Linux** | The packages below |

<details>
<summary><b>Linux dependencies (Ubuntu 24.04)</b></summary>

<br>

```sh
sudo apt install build-essential pkg-config cmake clang libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev \
  libfreetype-dev libx11-xcb-dev libxcb1-dev
```

The tray needs a StatusNotifierItem host (built into KDE; GNOME needs the AppIndicator extension). File dialogs need an XDG desktop portal.

</details>

Settings, identity, favorites and history are stored in the platform data directory under `ra-velocity-send/`.

## 🧩 Architecture

A headless core, a shared design system and three programs. The `localsend-` prefix names the protocol those crates implement.

| Crate | Purpose |
|---|---|
| `localsend-core` | Headless protocol and transfer engine |
| `localsend-gpui` | Desktop app |
| `ra-velocity-ui` | Design tokens, window chrome, fonts and icons |
| `ra-velocity-installer` | Setup wizard |
| `ra-velocity-uninstall` | Uninstaller and install finder |

<details>
<summary><b>Detailed source tree</b></summary>

<br>

```
crates/
├── localsend-core/src/
│   ├── crypto, discovery, http, model, multicast, util, webrtc   # from upstream
│   └── engine, settings, identity, storage, paths                # new
├── localsend-gpui/src/
│   ├── app.rs            # model: mirrors snapshots and events, sends commands
│   ├── desktop.rs        # window lifecycle, close and quit
│   ├── tray.rs           # tray icon: ksni (Linux), tray-icon (Windows, macOS)
│   ├── staging.rs        # send queue
│   ├── devices.rs        # favorites and discovered devices
│   ├── address.rs        # manual address parsing
│   ├── theme.rs          # re-exports the shared design tokens
│   ├── format.rs         # sizes, percentages, local times
│   ├── i18n.rs           # translations
│   └── views/            # shell, receive, send, history, settings, tray_menu,
│                         # transfers, dialogs, components, text_input, ui_tests
├── ra-velocity-ui/
├── ra-velocity-installer/
└── ra-velocity-uninstall/
assets/                   # logos, screenshots, fonts, icons, translations
```

The UI talks to the engine through three channels: `send(Command)` for requests, `state()` for the latest `Snapshot`, and `events()` for one-off events.

</details>

<details>
<summary><b>Languages</b></summary>

<br>

The language follows `locale` in `settings.json` (for example `"he"`), else `LC_ALL`, `LC_MESSAGES` or `LANG`, else English. The app's own strings are translated into English, Hebrew, Spanish, German, French and Simplified Chinese; other languages show those in English. Error details from the core are in English.

</details>

## 🚧 Current limitations

* Link send mode and web share are not available yet.
* No clipboard sending, autostart, window placement memory or taskbar progress.
* Settings, identity and favorites can't be imported from LocalSend or `localsend-rs`.
* History keeps 200 entries, and device names use English word lists only.
* Setup, uninstaller and Danger Zone texts are in English only.
* The window is blurred as a whole, not each card.
* `webrtc` and `webrtc-signaling` are optional features, off by default.

## 🙏 Attribution & license

R&A Velocity Send is derived from [LocalSend](https://github.com/localsend/localsend) and implements LocalSend Protocol v2.2. It is a modified, desktop-only Rust rebuild: the Flutter app, mobile wrappers, CLI and signaling server are removed. **It is not an official LocalSend release.**

Licensed under **Apache-2.0**; see [`LICENSE`](LICENSE).

Bundled assets: Plus Jakarta Sans, DM Sans and JetBrains Mono (SIL OFL 1.1, `assets/fonts/`), and Lucide icons (ISC, `assets/icons/LICENSE`).

<div align="center">

---

**R&A Velocity Send** · Crafted by **R&A Network Dev Studio**

</div>