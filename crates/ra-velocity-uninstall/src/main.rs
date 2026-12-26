//! The standalone uninstaller, started from Settings or from Windows'
//! "Installed apps".

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod scan;

use gpui::{
    App, AppContext as _, ClickEvent, Context, Div, FontWeight, QuitMode, SharedString, Window,
    div, prelude::*, px,
};
use localsend_core::install;
use localsend_core::paths::AppPaths;
use ra_velocity_ui::{
    Assets, ButtonKind, FONT_DISPLAY, FONT_MONO, Theme, button, checkbox, glass, icon, load_fonts,
    progress_bar, title_bar, window_options, window_root,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Confirm,
    Running,
    Done,
}

struct Uninstaller {
    scan: Arc<scan::Progress>,
    scanning: bool,
    /// Installs the user unticked.
    kept: Vec<PathBuf>,
    delete_data: bool,
    state: State,
    fraction: f32,
    step: SharedString,
    errors: Vec<String>,
    /// The folder this program runs from. It goes last, as the window closes.
    own: Option<PathBuf>,
}

fn own_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
        .filter(|dir| install::is_installed(dir))
}

fn installed_size(dir: &Path) -> u64 {
    install::PROGRAM_NAMES
        .iter()
        .filter_map(|name| std::fs::metadata(dir.join(name)).ok())
        .map(|m| m.len())
        .sum()
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024. * 1024.))
}

impl Uninstaller {
    fn new(cx: &mut Context<Self>) -> Self {
        let progress = Arc::new(scan::Progress::default());
        let own = own_dir();
        // These two show at once, before the other places are checked.
        for dir in own.iter().cloned().chain(install::default_dir()) {
            progress.add(&dir);
        }
        let worker = progress.clone();
        let task = cx
            .background_executor()
            .spawn(async move { scan::scan(&worker) });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |view, cx| {
                view.scanning = false;
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let scanning = this.update(cx, |view, cx| {
                    cx.notify();
                    view.scanning && view.state == State::Confirm
                });
                if !matches!(scanning, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        Self {
            scan: progress,
            scanning: true,
            kept: Vec::new(),
            delete_data: false,
            state: State::Confirm,
            fraction: 0.,
            step: "".into(),
            errors: Vec::new(),
            own,
        }
    }

    fn selected(&self) -> Vec<PathBuf> {
        self.scan
            .found()
            .into_iter()
            .filter(|dir| !self.kept.contains(dir))
            .collect()
    }

    fn confirm(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.state != State::Confirm {
            return;
        }
        self.scan.stop.store(true, Ordering::Relaxed);
        self.state = State::Running;
        let mut dirs = self.selected();
        // Deferred: see `finish`.
        if let Some(own) = &self.own {
            dirs.retain(|dir| dir != own);
            if self.kept.contains(own) {
                self.own = None;
            }
        }
        // Shortcuts and the registry entry go only if every install goes.
        let unregister = self.kept.is_empty();
        let delete_data = self.delete_data;
        let own = self.own.clone();
        let total = dirs.len() + 2;
        cx.spawn(async move |this, cx| {
            let report = |cx: &mut gpui::AsyncApp, index: usize, step: String| {
                let _ = this.update(cx, |view, cx| {
                    view.fraction = index as f32 / total as f32;
                    view.step = step.into();
                    cx.notify();
                });
            };
            let mut errors = Vec::new();
            // The app next to this program may still be running and saving data.
            if let Some(own) = own {
                cx.background_executor()
                    .spawn(async move { install::stop_running(&own) })
                    .await;
            }
            for (index, dir) in dirs.iter().enumerate() {
                report(cx, index, format!("Removing {}", dir.display()));
                let dir = dir.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        install::stop_running(&dir);
                        install::remove_files(&dir).map_err(|e| format!("{}: {e}", dir.display()))
                    })
                    .await;
                errors.extend(result.err());
            }
            // Also for portable copies, which have no shortcuts to remove.
            cx.background_executor()
                .spawn(async { install::remove_context_menu() })
                .await;
            if unregister {
                report(
                    cx,
                    dirs.len(),
                    "Removing shortcuts and the Installed apps entry".into(),
                );
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let dir = install::default_dir().unwrap_or_default();
                        install::unregister(&dir).map_err(|e| format!("Shortcuts: {e}"))
                    })
                    .await;
                errors.extend(result.err());
            }
            if delete_data {
                report(
                    cx,
                    dirs.len() + 1,
                    "Deleting settings, favorites and history".into(),
                );
                let result = cx
                    .background_executor()
                    .spawn(async { install::remove_data().map_err(|e| format!("Saved data: {e}")) })
                    .await;
                errors.extend(result.err());
            }
            let _ = this.update(cx, |view, cx| {
                view.fraction = 1.;
                view.errors = errors;
                view.state = State::Done;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Schedules the removal of this program's own folder. Call, then quit.
    fn finish(&mut self) {
        if self.state == State::Done
            && let Some(dir) = self.own.take()
        {
            install::stop_running(&dir);
            if let Err(error) = install::remove_files(&dir) {
                eprintln!("cannot remove {}: {error}", dir.display());
            }
        }
    }

    fn row(
        theme: Theme,
        id: usize,
        checked: bool,
        name: String,
        detail: String,
    ) -> gpui::Stateful<Div> {
        div()
            .id(("row", id))
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .p_3()
            .rounded(px(14.))
            .border_1()
            .border_color(if checked {
                theme.accent.opacity(0.4)
            } else {
                theme.border
            })
            .bg(theme.accent.opacity(if checked { 0.1 } else { 0.02 }))
            .child(checkbox(checked, theme))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(FONT_MONO)
                    .text_xs()
                    .child(name),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.secondary)
                    .child(detail),
            )
    }

    fn confirm_page(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let found = self.scan.found();
        let selected = self.selected();
        let size: u64 = selected.iter().map(|d| installed_size(d)).sum();
        let status = if self.scanning {
            format!(
                "Checking install locations… {} checked",
                self.scan.checked.load(Ordering::Relaxed)
            )
        } else {
            format!("{} install(s) found", found.len())
        };
        let rows = found.iter().enumerate().map(|(index, dir)| {
            let checked = !self.kept.contains(dir);
            let path = dir.clone();
            Self::row(
                theme,
                index,
                checked,
                dir.display().to_string(),
                megabytes(installed_size(dir)),
            )
            .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                if let Some(at) = view.kept.iter().position(|d| *d == path) {
                    view.kept.remove(at);
                } else {
                    view.kept.push(path.clone());
                }
                cx.notify();
            }))
        });
        let data_dir =
            AppPaths::system().map_or_else(String::new, |p| p.data_dir.display().to_string());
        let data = div()
            .id("delete-data")
            .flex()
            .items_center()
            .gap_3()
            .cursor_pointer()
            .child(checkbox(self.delete_data, theme))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .child("Also delete saved settings, favorites & transfer history"),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted)
                            .child(format!("{data_dir} · received files are always kept")),
                    ),
            )
            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                view.delete_data = !view.delete_data;
                cx.notify();
            }));
        let ready = !selected.is_empty() || self.delete_data || !self.scanning;
        let go = button("confirm", "", ButtonKind::Danger, theme)
            .child(icon("trash-2", 14., gpui::white()))
            .child(format!("Uninstall ({})", megabytes(size)));

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().text_xs().text_color(theme.accent).child(status))
            .child(
                div()
                    .id("found")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(rows),
            )
            .child(data)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        button("cancel", "Cancel", ButtonKind::Secondary, theme)
                            .on_click(|_, _, cx| cx.quit()),
                    )
                    .child(if ready {
                        go.on_click(cx.listener(Self::confirm))
                    } else {
                        go.opacity(0.4)
                    }),
            )
    }

    fn progress_page(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let done = self.state == State::Done;
        let heading = match (done, self.errors.is_empty()) {
            (false, _) => "Removing…",
            (true, true) => "R&A Velocity Send was removed",
            (true, false) => "Finished with problems",
        };
        glass(theme)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .font_family(FONT_DISPLAY)
                    .font_weight(FontWeight::BOLD)
                    .child(heading)
                    .child(format!("{:.0}%", self.fraction * 100.)),
            )
            .when(!done, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.accent)
                        .child(self.step.clone()),
                )
            })
            .child(progress_bar(self.fraction, theme.accent, 8., theme))
            .children(
                self.errors
                    .iter()
                    .map(|e| div().text_xs().text_color(theme.danger).child(e.clone())),
            )
            .when(done, |this| {
                this.child(div().flex().justify_end().child(
                    button("close", "Close", ButtonKind::Danger, theme).on_click(cx.listener(
                        |view, _: &ClickEvent, _, cx| {
                            view.finish();
                            cx.quit();
                        },
                    )),
                ))
            })
    }
}

impl Render for Uninstaller {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::crimson();
        let view = cx.entity();
        let header = div()
            .flex()
            .items_center()
            .gap_4()
            .child(ra_velocity_ui::logo(true, px(64.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_family(FONT_DISPLAY)
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child("Remove R&A Velocity Send"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.secondary)
                            .child("Checks the usual places on your local drives for Setup's installs."),
                    ),
            );
        let page = if self.state == State::Confirm {
            self.confirm_page(theme, cx)
        } else {
            self.progress_page(theme, cx)
        };
        window_root(theme)
            .child(title_bar(
                "ra-velocity-send-uninstall",
                "Cleanup".into(),
                None,
                theme,
                move |_, window, cx| {
                    if view.read(cx).state != State::Running {
                        view.update(cx, |view, _| view.finish());
                        window.remove_window();
                    }
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_6()
                    .child(header)
                    .child(page),
            )
    }
}

fn main() {
    gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            load_fonts(cx);
            let options =
                window_options("Uninstall R&A Velocity Send", 680., 640., (560., 560.), cx);
            let opened = cx.open_window(options, |window, cx| {
                let view = cx.new(Uninstaller::new);
                let watched = view.clone();
                // Closing halfway would leave a half-removed app.
                window.on_window_should_close(cx, move |_, cx| {
                    watched.update(cx, |view, _| {
                        let may_close = view.state != State::Running;
                        if may_close {
                            view.finish();
                        }
                        may_close
                    })
                });
                view
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    eprintln!("cannot open the uninstaller: {error:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        });
}
