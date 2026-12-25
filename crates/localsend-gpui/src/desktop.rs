//! The app's life: its window, the tray icon, and what closing the window does.
//!
//! GPUI quits only when told to. With a tray and "minimize to tray", closing
//! the window keeps the model and the engine running. macOS hides the app.
//! GPUI cannot hide a window elsewhere, so there it is closed and a new one is
//! opened later.

use crate::app::{AppModel, pending_request, pin_request};
use crate::backend::Backend;
use crate::i18n::tr;
use crate::tray::{Menu, Tray, TrayAction};
use crate::views::{self, RootView};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, QuitMode, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};
use localsend_core::settings::QuickSave;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::mpsc;

/// How often a hidden app checks that its tray icon still exists.
const TRAY_CHECK: Duration = Duration::from_secs(5);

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
        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(crate::i18n::APP_NAME.into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(420.), px(500.))),
            app_id: Some("ra-velocity-send".to_string()),
            ..Default::default()
        };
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
    }

    fn act(self: &Rc<Self>, action: TrayAction, cx: &mut App) {
        match action {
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

pub fn run(backend: Backend) {
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            views::bind_keys(cx);
            let model: Entity<AppModel> = cx.new(|cx| AppModel::new(backend.start_engine(), cx));
            let desktop = Rc::new(Desktop {
                model: model.clone(),
                window: Cell::new(None),
                opening: Cell::new(false),
                hidden: Cell::new(false),
                tray: RefCell::new(None),
                menu: RefCell::new(None),
                attention: RefCell::new(None),
                previous_quick_save: Cell::new(QuickSave::Off),
            });
            desktop.show(cx);
            cx.observe(&model, {
                let desktop = desktop.clone();
                move |_, cx| desktop.model_changed(cx)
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
            cx.on_app_quit(move |_| {
                let _keep_alive = &backend;
                async {}
            })
            .detach();
        });
}
