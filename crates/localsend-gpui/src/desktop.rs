//! The app's life: its window, the tray icon, and what closing the window does.
//!
//! GPUI quits only when told to. With a tray and "minimize to tray", closing
//! the window keeps the model and the engine running. macOS hides the app.
//! GPUI cannot hide a window elsewhere, so there it is closed and a new one is
//! opened later.

use crate::app::{AppModel, pending_request, pin_request};
use crate::backend::Backend;
use crate::context_menu::ContextMenuSync;
use crate::i18n::tr;
use crate::ipc::{Instance, IpcAction};
use crate::tray::{Menu, Tray, TrayAction};
use crate::views::{self, RootView, TrayCommand, TrayCommands, TrayMenu};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Pixels, Point, QuitMode, Size,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, px, size,
};
use localsend_core::settings::QuickSave;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// How often a hidden app checks that its tray icon still exists.
const TRAY_CHECK: Duration = Duration::from_secs(5);
const POPUP_WIDTH: f32 = 268.;
const POPUP_HEIGHT: f32 = 355.;
/// Gap between the popup and the left or right edge of the work area.
const POPUP_SIDE_MARGIN: f32 = 16.;
/// Gap under the popup, so that it floats above the taskbar.
const POPUP_BOTTOM_MARGIN: f32 = 72.;
/// Gap over the popup when the tray is at the top of the screen.
const POPUP_TOP_MARGIN: f32 = 8.;
/// A click on the icon first takes focus from the popup, which closes it. This
/// stops the same click from opening it again.
const REOPEN_GUARD: Duration = Duration::from_millis(400);

/// Physical pixels per logical pixel on the primary display, where the tray is.
fn system_scale() -> f32 {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetDpiForSystem() -> u32;
        }
        // SAFETY: takes no arguments.
        unsafe { GetDpiForSystem() as f32 / 96. }
    }
    #[cfg(not(windows))]
    1.
}

/// Centred on the click, against the taskbar's side of `area`, and inside it.
/// Without a click, the bottom-right corner.
fn popup_origin(
    click: Option<Point<Pixels>>,
    scale: f32,
    area: Bounds<Pixels>,
    popup: Size<Pixels>,
) -> Point<Pixels> {
    let (left, top) = (f32::from(area.origin.x), f32::from(area.origin.y));
    let (width, height) = (f32::from(popup.width), f32::from(popup.height));
    let right = left + f32::from(area.size.width) - width - POPUP_SIDE_MARGIN;
    // On a very short screen the clearance shrinks before the top is cut off.
    let bottom = (top + f32::from(area.size.height) - height - POPUP_BOTTOM_MARGIN)
        .max(top + POPUP_TOP_MARGIN);
    let x = click.map_or(right, |at| f32::from(at.x) / scale - width / 2.);
    let at_top =
        click.is_some_and(|at| f32::from(at.y) / scale < top + f32::from(area.size.height) / 2.);
    let y = if at_top {
        top + POPUP_TOP_MARGIN
    } else {
        bottom
    };
    point(px(x.min(right).max(left + POPUP_SIDE_MARGIN)), px(y))
}

struct Desktop {
    model: Entity<AppModel>,
    window: Cell<Option<AnyWindowHandle>>,
    opening: Cell<bool>,
    hidden: Cell<bool>,
    tray: RefCell<Option<Tray>>,
    menu: RefCell<Option<Menu>>,
    /// The request that already brought the window back.
    attention: RefCell<Option<String>>,
    /// What unticking Quick Save in the tray returns to.
    previous_quick_save: Cell<QuickSave>,
    popup: Cell<Option<AnyWindowHandle>>,
    popup_opening: Cell<bool>,
    popup_dismissed: Cell<Option<Instant>>,
    /// Start a new copy once this one has shut down.
    restart: Cell<bool>,
    explorer: RefCell<ContextMenuSync>,
}

impl Desktop {
    fn show(self: &Rc<Self>, cx: &mut App) {
        self.hidden.set(false);
        if let Some(handle) = self.window.get() {
            if handle
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
            {
                cx.activate(true);
                return;
            }
            self.window.set(None);
        }
        if self.opening.replace(true) {
            return;
        }
        let options =
            ra_velocity_ui::window_options(crate::i18n::APP_NAME, 1120., 800., (460., 560.), cx);
        let desktop = self.clone();
        let opened = cx.open_window(options, move |window, cx| {
            desktop.window.set(Some(window.window_handle()));
            let closer = desktop.clone();
            window.on_window_should_close(cx, move |_, cx| closer.close_requested(cx));
            let model = desktop.model.clone();
            cx.new(|cx| RootView::new(model, cx))
        });
        let desktop = self.clone();
        cx.spawn(async move |cx| {
            let opened = opened.await;
            desktop.opening.set(false);
            if let Err(error) = opened {
                tracing::error!("cannot open the window: {error:#}");
                cx.update(|cx| desktop.model.update(cx, |m, cx| m.quit(cx)));
            }
        })
        .detach();
        cx.activate(true);
    }

    /// Whether closing the window should leave the app running.
    fn stays_in_tray(&self, cx: &App) -> bool {
        self.tray.borrow().as_ref().is_some_and(Tray::is_alive)
            && self
                .model
                .read(cx)
                .snapshot()
                .is_some_and(|s| s.settings.minimize_to_tray)
    }

    /// Returns whether the window may close.
    fn close_requested(&self, cx: &mut App) -> bool {
        if !self.stays_in_tray(cx) {
            self.model.update(cx, |m, cx| m.quit(cx));
            return true;
        }
        self.hidden.set(true);
        let close = !cfg!(target_os = "macos");
        if close {
            self.window.set(None);
        } else {
            cx.hide();
        }
        self.sync_menu(cx);
        close
    }

    fn hide(&self, cx: &mut App) {
        self.hidden.set(true);
        if cfg!(target_os = "macos") {
            cx.hide();
        } else if let Some(handle) = self.window.take() {
            // Fails only if the window is gone already.
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
    }

    fn current_menu(&self, cx: &App) -> Menu {
        let model = self.model.read(cx);
        let lang = model.lang();
        let window = if self.hidden.get() {
            "tray.open"
        } else {
            "general.hide"
        };
        Menu {
            window: tr(lang, window),
            quick_save: tr(lang, "general.quickSave"),
            quick_save_on: model
                .snapshot()
                .is_some_and(|s| s.settings.quick_save == QuickSave::On),
            quit: tr(lang, "tray.close"),
        }
    }

    fn sync_menu(&self, cx: &App) {
        let menu = self.current_menu(cx);
        if self.menu.borrow().as_ref() == Some(&menu) {
            return;
        }
        if let Some(tray) = self.tray.borrow().as_ref() {
            tray.update(menu.clone());
        }
        *self.menu.borrow_mut() = Some(menu);
    }

    /// Follows the model: menu texts, and requests that need an answer.
    fn model_changed(self: &Rc<Self>, cx: &mut App) {
        let request = self.model.read(cx).snapshot().and_then(|s| {
            pending_request(s)
                .0
                .or_else(|| pin_request(s))
                .map(|t| t.session_id.clone())
        });
        let new = request.is_some() && *self.attention.borrow() != request;
        *self.attention.borrow_mut() = request;
        if new && self.hidden.get() {
            self.show(cx);
        }
        self.sync_menu(cx);
        let model = self.model.read(cx);
        if let Some(snapshot) = model.snapshot() {
            self.explorer.borrow_mut().update(snapshot, model.lang());
        }
    }

    /// An action from the command line: act on it and come to the front.
    fn external(self: &Rc<Self>, action: IpcAction, cx: &mut App) {
        self.close_popup(cx);
        self.model.update(cx, |m, cx| m.handle_ipc(action, cx));
        self.show(cx);
        self.sync_menu(cx);
    }

    /// Returns whether there was a popup to close.
    fn close_popup(&self, cx: &mut App) -> bool {
        self.popup.take().is_some_and(|handle| {
            // Fails if the popup has closed itself already.
            handle
                .update(cx, |_, window, _| window.remove_window())
                .is_ok()
        })
    }

    fn toggle_popup(self: &Rc<Self>, click: Option<Point<Pixels>>, cx: &mut App) {
        let just_dismissed = self
            .popup_dismissed
            .take()
            .is_some_and(|at| at.elapsed() < REOPEN_GUARD);
        if self.close_popup(cx) || just_dismissed || self.popup_opening.replace(true) {
            return;
        }
        let popup = size(px(POPUP_WIDTH), px(POPUP_HEIGHT));
        let display = cx.primary_display();
        let area = display.as_ref().map_or_else(
            || Bounds::new(Point::default(), size(px(1280.), px(720.))),
            |d| d.visible_bounds(),
        );
        let origin = popup_origin(click, system_scale(), area, popup);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(origin, popup))),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: true,
            show: true,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            display_id: display.map(|d| d.id()),
            window_background: if cfg!(any(target_os = "linux", target_os = "freebsd")) {
                WindowBackgroundAppearance::Opaque
            } else {
                WindowBackgroundAppearance::Blurred
            },
            app_id: Some("ra-velocity-send".to_string()),
            ..Default::default()
        };
        let owner = self.clone();
        let run: TrayCommands = Rc::new(move |command, cx| owner.command(command, cx));
        let desktop = self.clone();
        let opened = cx.open_window(options, move |window, cx| {
            desktop.popup.set(Some(window.window_handle()));
            let model = desktop.model.clone();
            cx.new(|cx| TrayMenu::new(model, run, window, cx))
        });
        let desktop = self.clone();
        cx.spawn(async move |_| {
            let opened = opened.await;
            desktop.popup_opening.set(false);
            if let Err(error) = opened {
                tracing::error!("cannot open the tray menu: {error:#}");
            }
        })
        .detach();
        cx.activate(true);
    }

    /// Carries out a choice made in the popup.
    fn command(self: &Rc<Self>, command: TrayCommand, cx: &mut App) {
        match command {
            TrayCommand::Open(tab) => {
                self.popup.set(None);
                if let Some(tab) = tab {
                    self.model.update(cx, |m, cx| m.show_tab(tab, cx));
                }
                self.show(cx);
                self.sync_menu(cx);
            }
            TrayCommand::ToggleQuickSave => self.act(TrayAction::ToggleQuickSave, cx),
            TrayCommand::Restart => {
                self.restart.set(true);
                self.act(TrayAction::Quit, cx);
            }
            TrayCommand::Quit => self.act(TrayAction::Quit, cx),
            TrayCommand::Dismiss => {
                self.popup.set(None);
                self.popup_dismissed.set(Some(Instant::now()));
            }
        }
    }

    fn act(self: &Rc<Self>, action: TrayAction, cx: &mut App) {
        match action {
            TrayAction::ToggleTrayMenu(click) => self.toggle_popup(click, cx),
            TrayAction::ToggleWindow if self.hidden.get() => self.show(cx),
            TrayAction::ToggleWindow => self.hide(cx),
            TrayAction::ToggleQuickSave => {
                let current = self
                    .model
                    .read(cx)
                    .snapshot()
                    .map(|s| s.settings.quick_save);
                if let Some(current) = current {
                    let next = if current == QuickSave::On {
                        self.previous_quick_save.get()
                    } else {
                        self.previous_quick_save.set(current);
                        QuickSave::On
                    };
                    self.model.update(cx, |m, cx| m.set_quick_save(next, cx));
                }
                // The native checkbox flips by itself, so always send it again.
                *self.menu.borrow_mut() = None;
            }
            TrayAction::Quit => self.model.update(cx, |m, cx| m.quit(cx)),
        }
        self.sync_menu(cx);
    }
}

pub fn run(
    backend: Backend,
    mut instance: Option<Instance>,
    mut external: mpsc::UnboundedReceiver<IpcAction>,
) {
    // Overlap listener binding and identity loading with graphics initialization.
    // The process has already claimed the single-instance lock here.
    let engine = backend.start_engine();
    gpui_platform::application()
        .with_assets(ra_velocity_ui::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            views::bind_keys(cx);
            let model: Entity<AppModel> = cx.new(|cx| AppModel::new(engine, cx));
            let desktop = Rc::new(Desktop {
                model: model.clone(),
                window: Cell::new(None),
                opening: Cell::new(false),
                hidden: Cell::new(false),
                tray: RefCell::new(None),
                menu: RefCell::new(None),
                attention: RefCell::new(None),
                previous_quick_save: Cell::new(QuickSave::Off),
                popup: Cell::new(None),
                popup_opening: Cell::new(false),
                popup_dismissed: Cell::new(None),
                restart: Cell::new(false),
                explorer: RefCell::new(ContextMenuSync::new()),
            });
            ra_velocity_ui::load_fonts(cx);
            cx.set_global(views::CloseRequest(Rc::new({
                let desktop = desktop.clone();
                move |cx| desktop.close_requested(cx)
            })));
            desktop.show(cx);
            cx.observe(&model, {
                let desktop = desktop.clone();
                move |_, cx| desktop.model_changed(cx)
            })
            .detach();

            let owner = desktop.clone();
            cx.spawn(async move |cx| {
                while let Some(action) = external.recv().await {
                    cx.update(|cx| owner.external(action, cx));
                }
            })
            .detach();

            let (actions, mut received) = mpsc::unbounded_channel();
            let menu = desktop.current_menu(cx);
            let runtime = backend.runtime();
            let owner = desktop.clone();
            cx.spawn(async move |cx| {
                let started = Tray::start(runtime, menu, actions).await;
                let available = started.is_ok();
                match started {
                    Ok(tray) => *owner.tray.borrow_mut() = Some(tray),
                    Err(error) => tracing::warn!("no system tray: {error:#}"),
                }
                cx.update(|cx| {
                    owner
                        .model
                        .update(cx, |m, cx| m.set_tray_available(available, cx));
                    // The language or Quick Save may have changed meanwhile.
                    *owner.menu.borrow_mut() = None;
                    owner.sync_menu(cx);
                });
                while let Some(action) = received.recv().await {
                    cx.update(|cx| owner.act(action, cx));
                }
            })
            .detach();

            // Never leave a hidden app without a way back.
            let watched = desktop.clone();
            cx.spawn(async move |cx| {
                loop {
                    cx.background_executor().timer(TRAY_CHECK).await;
                    cx.update(|cx| {
                        let lost = !watched.tray.borrow().as_ref().is_some_and(Tray::is_alive);
                        if watched.hidden.get() && lost {
                            watched.show(cx);
                        }
                    });
                }
            })
            .detach();

            // `backend` owns the tokio runtime and must live as long as the app.
            let quitting = desktop.clone();
            cx.on_app_quit(move |_| {
                let _keep_alive = &backend;
                // Takes the peers out of Explorer's menu.
                quitting.explorer.borrow_mut().shutdown();
                // Before a restart, or the new copy would hand over to this one.
                drop(instance.take());
                // The engine has stopped by now, so its port is free.
                if quitting.restart.replace(false)
                    && let Err(error) = std::env::current_exe()
                        .and_then(|exe| std::process::Command::new(exe).spawn())
                {
                    tracing::error!("cannot restart: {error}");
                }
                async {}
            })
            .detach();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_popup_stays_on_screen_and_beside_the_taskbar() {
        let area = Bounds::new(point(px(0.), px(0.)), size(px(1000.), px(800.)));
        let popup = size(px(POPUP_WIDTH), px(POPUP_HEIGHT));
        let at = |x: f32, y: f32| Some(point(px(x), px(y)));
        let corner = point(px(716.), px(373.));
        assert_eq!(popup_origin(None, 1., area, popup), corner);
        assert_eq!(popup_origin(at(1485., 1180.), 1.5, area, popup), corner);
        assert_eq!(
            popup_origin(at(0., 10.), 1., area, popup),
            point(px(16.), px(8.))
        );
    }
}
