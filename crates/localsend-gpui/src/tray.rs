//! The system tray icon and its menu: `ksni` (D-Bus) on Linux and FreeBSD,
//! `tray-icon` on Windows and macOS. Clicks come back as [`TrayAction`]s.

use tokio::sync::mpsc::UnboundedSender;

#[derive(Clone, Copy, Debug)]
pub enum TrayAction {
    ToggleWindow,
    ToggleQuickSave,
    Quit,
}

/// What the menu shows right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    /// "Open" or "Hide".
    pub window: &'static str,
    pub quick_save: &'static str,
    pub quick_save_on: bool,
    pub quit: &'static str,
}

pub use platform::Tray;

/// The logo as 8-bit RGBA, with its width and height.
#[cfg_attr(
    not(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "windows",
        target_os = "macos"
    )),
    allow(dead_code)
)]
fn icon() -> anyhow::Result<(Vec<u8>, u32, u32)> {
    use anyhow::Context as _;

    let bytes: &[u8] = include_bytes!("../../../assets/img/tray-32.png");
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    // Expands the palette and its transparency.
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info()?;
    let size = reader
        .output_buffer_size()
        .context("the icon is too large")?;
    let mut data = vec![0; size];
    let info = reader.next_frame(&mut data)?;
    data.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => data,
        png::ColorType::Rgb => data
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => anyhow::bail!("the palette was not expanded"),
    };
    Ok((rgba, info.width, info.height))
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod platform {
    use super::{Menu, TrayAction, UnboundedSender, icon};
    use ksni::menu::{CheckmarkItem, StandardItem};
    use ksni::{MenuItem, TrayMethods as _};
    use tokio::sync::{mpsc, oneshot};

    struct Item {
        menu: Menu,
        icon: Vec<ksni::Icon>,
        actions: UnboundedSender<TrayAction>,
    }

    impl Item {
        fn act(&self, action: TrayAction) {
            // The app is closing if nobody listens.
            let _ = self.actions.send(action);
        }
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            "ra-velocity-send".into()
        }

        fn title(&self) -> String {
            crate::i18n::APP_NAME.into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            self.icon.clone()
        }

        fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
            self.act(TrayAction::ToggleWindow);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            vec![
                StandardItem {
                    label: self.menu.window.into(),
                    activate: Box::new(|item: &mut Self, _| item.act(TrayAction::ToggleWindow)),
                    ..Default::default()
                }
                .into(),
                CheckmarkItem {
                    label: self.menu.quick_save.into(),
                    checked: self.menu.quick_save_on,
                    activate: Box::new(|item: &mut Self, _| item.act(TrayAction::ToggleQuickSave)),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: self.menu.quit.into(),
                    activate: Box::new(|item: &mut Self, _| item.act(TrayAction::Quit)),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    pub struct Tray {
        handle: ksni::Handle<Item>,
        updates: mpsc::UnboundedSender<Menu>,
    }

    impl Tray {
        /// Fails where no StatusNotifier host is running.
        pub async fn start(
            runtime: tokio::runtime::Handle,
            menu: Menu,
            actions: UnboundedSender<TrayAction>,
        ) -> anyhow::Result<Self> {
            let (rgba, width, height) = icon()?;
            // ARGB in network byte order.
            let data = rgba
                .chunks_exact(4)
                .flat_map(|p| [p[3], p[0], p[1], p[2]])
                .collect();
            let item = Item {
                menu,
                icon: vec![ksni::Icon {
                    width: i32::try_from(width)?,
                    height: i32::try_from(height)?,
                    data,
                }],
                actions,
            };
            let (started_tx, started_rx) = oneshot::channel();
            let (updates, mut received) = mpsc::unbounded_channel::<Menu>();
            // ksni needs the tokio runtime, and one task keeps updates in order.
            runtime.spawn(async move {
                let handle = match item.spawn().await {
                    Ok(handle) => handle,
                    Err(error) => {
                        let _ = started_tx.send(Err(error));
                        return;
                    }
                };
                let _ = started_tx.send(Ok(handle.clone()));
                while let Some(menu) = received.recv().await {
                    handle.update(|item: &mut Item| item.menu = menu).await;
                }
            });
            let handle = started_rx.await??;
            Ok(Self { handle, updates })
        }

        pub fn is_alive(&self) -> bool {
            !self.handle.is_stopped()
        }

        pub fn update(&self, menu: Menu) {
            let _ = self.updates.send(menu);
        }
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod platform {
    use super::{Menu, TrayAction, UnboundedSender, icon};
    use std::sync::Arc;
    use tray_icon::menu::{
        CheckMenuItem, Menu as NativeMenu, MenuEvent, MenuItem, PredefinedMenuItem,
    };
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    pub struct Tray {
        /// Removes the icon when dropped.
        _icon: TrayIcon,
        window: MenuItem,
        quick_save: CheckMenuItem,
        quit: MenuItem,
    }

    impl Tray {
        /// Must run on the main thread, after the event loop has started.
        pub async fn start(
            _runtime: tokio::runtime::Handle,
            menu: Menu,
            actions: UnboundedSender<TrayAction>,
        ) -> anyhow::Result<Self> {
            let window = MenuItem::with_id("window", menu.window, true, None);
            let quick_save = CheckMenuItem::with_id(
                "quick-save",
                menu.quick_save,
                true,
                menu.quick_save_on,
                None,
            );
            let quit = MenuItem::with_id("quit", menu.quit, true, None);
            let native = NativeMenu::new();
            native.append_items(&[
                &window,
                &quick_save,
                &PredefinedMenuItem::separator(),
                &quit,
            ])?;
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                let action = match event.id.0.as_str() {
                    "window" => TrayAction::ToggleWindow,
                    "quick-save" => TrayAction::ToggleQuickSave,
                    "quit" => TrayAction::Quit,
                    _ => return,
                };
                let _ = actions.send(action);
            })));
            let (rgba, width, height) = icon()?;
            let icon = TrayIconBuilder::new()
                .with_tooltip(crate::i18n::APP_NAME)
                .with_icon(Icon::from_rgba(rgba, width, height)?)
                .with_menu(Box::new(native))
                .build()?;
            Ok(Self {
                _icon: icon,
                window,
                quick_save,
                quit,
            })
        }

        pub fn is_alive(&self) -> bool {
            true
        }

        pub fn update(&self, menu: Menu) {
            self.window.set_text(menu.window);
            self.quick_save.set_text(menu.quick_save);
            self.quick_save.set_checked(menu.quick_save_on);
            self.quit.set_text(menu.quit);
        }
    }
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "windows",
    target_os = "macos"
)))]
mod platform {
    use super::{Menu, TrayAction, UnboundedSender};

    pub struct Tray;

    impl Tray {
        pub async fn start(
            _runtime: tokio::runtime::Handle,
            _menu: Menu,
            _actions: UnboundedSender<TrayAction>,
        ) -> anyhow::Result<Self> {
            anyhow::bail!("this platform has no system tray support")
        }

        pub fn is_alive(&self) -> bool {
            false
        }

        pub fn update(&self, _menu: Menu) {}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_decodes_to_rgba() {
        let (rgba, width, height) = super::icon().unwrap();
        assert_eq!((width, height), (32, 32));
        assert_eq!(rgba.len(), 32 * 32 * 4);
    }
}
