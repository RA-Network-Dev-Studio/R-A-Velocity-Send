# localsend-rs

A desktop-only, pure Rust rebuild of [LocalSend](https://github.com/localsend/localsend)
with a GPUI interface. Derived from LocalSend (Apache-2.0, see `LICENSE`) and modified:
the Flutter app, mobile wrappers, CLI and signaling server are removed.

## Features

- Discovery (multicast, subnet scan, manual address), favorites
- Send files, folders and messages; drag and drop
- Receive with approval, per-file selection, PIN and Quick Save
- Sent and received history
- Settings: device name and type, theme, 59 languages, download folder, PIN,
  HTTPS, port, multicast group, interface filters, certificate fingerprint
- System tray: show or hide the window, Quick Save, quit

The application code is Rust with a GPUI interface. System libraries and some
dependencies (such as `ring`) contain native code.

## Layout

    crates/localsend-core   headless library
      src/{crypto,discovery,http,model,multicast,util,webrtc}   from upstream packages/core
      src/{engine,settings,identity,storage,paths}              new
    crates/localsend-gpui   desktop binary (`localsend`)
    assets/                 upstream logos and translations (`i18n/ext/`: this app's own strings)

## How a UI drives the core

`Engine::start` returns a handle with three channels:

- `send(Command)`: bounded mpsc, UI to engine
- `state()`: watch channel holding the latest `Snapshot`
- `events()`: broadcast of one-off events

Discovery, manual probing, sending, receiving, PIN, quick save, cancel, favorites and
history go through these channels.

## Desktop UI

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
      views/dialogs.rs    accept/decline and PIN entry
      views/components.rs buttons, cards, progress bars

The language follows `locale` in `settings.json` (e.g. `"he"`), else `LC_ALL`,
`LC_MESSAGES` or `LANG`, else English. The app's own strings are translated into
en, he, es-ES, de, fr and zh-CN; other languages show those in English. Error
details from the core are English. Layout is not mirrored for right-to-left
languages.

On Linux the file and folder dialogs need an XDG desktop portal. Drag and drop
works without one.

## Build

Rust 1.100.1 (picked up from `rust-toolchain.toml`).

On Ubuntu 24.04:

    sudo apt install build-essential pkg-config cmake clang libxkbcommon-dev \
      libxkbcommon-x11-dev libwayland-dev libvulkan-dev libfontconfig-dev \
      libfreetype-dev libx11-xcb-dev libxcb1-dev

    cargo test --workspace                 # one core test needs IPv6
    cargo run -p localsend-gpui
    cargo build --release                  # speed
    cargo build --profile release-small    # size

The binary is `target/release/localsend` (or `target/release-small/localsend`).

### Platform dependencies

- **Linux:** the packages above. The tray needs a StatusNotifierItem host on the
  session bus (KDE has one; GNOME needs the AppIndicator extension). No GTK.
- **Windows:** the MSVC build tools and the Windows SDK.
- **macOS:** the Xcode command line tools.

Data lives in the platform data directory, under `localsend-rs/`.

## Tray behavior

"Minimize to tray" is off by default. When it is on and a tray exists, closing
the window keeps receiving: macOS hides the app, while Windows and Linux close
the window and open a new one on request or when a transfer or PIN needs an
answer. Text typed but not yet added is lost with the window. Without a tray,
or with the option off, closing quits.

There is no single-instance check: starting the app again while it sits in the
tray starts a second copy, which finds the port in use.

## Not ported from the Flutter app

- Transfers: link send mode and web share
- Desktop: clipboard sending, autostart, context menu, single instance, window
  placement, taskbar progress
- Migrating the Flutter app's saved settings, favorites and identity

## Differences from upstream

- Settings and history use new JSON files; Flutter data is not imported.
- History also lists sent items and keeps 200 entries. A Stage 4 `history.json`
  loads as is, but once saved, a Stage 4 build can no longer read it.
- `webrtc` and `webrtc-signaling` are optional features, off by default.
- Device names use the English word lists only.
