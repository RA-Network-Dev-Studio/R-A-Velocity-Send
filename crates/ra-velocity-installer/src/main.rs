//! The four-step setup wizard. Everything is per user: no administrator rights.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::{
    App, AppContext as _, ClickEvent, Context, Div, FontWeight, PathPromptOptions, QuitMode,
    SharedString, Stateful, Window, div, prelude::*, px,
};
use localsend_core::install;
use ra_velocity_ui::{
    Assets, ButtonKind, FONT_DISPLAY, FONT_MONO, Theme, button, capsule, checkbox, glass, icon,
    load_fonts, logo, progress_bar, title_bar, window_options, window_root,
};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const APP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app.bin"));
const UNINSTALLER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/uninstaller.bin"));
const ICON: &[u8] = include_bytes!("../../../assets/img/ra-velocity-send.ico");
const LICENSE: &str = include_str!("../../../LICENSE");
const TERMS: &str = "R&A Velocity Send transfers files directly between devices on your network. \
    Accept transfers only from people you trust. The software is provided \"as is\", without \
    warranty, under the Apache License 2.0 below.";
const STEPS: [&str; 4] = [
    "Preparing directory…",
    "Extracting R&A Velocity Send engine…",
    "Registering uninstaller & shortcuts…",
    "Finalizing…",
];

fn install_step(index: usize, dir: &Path, desktop: bool, menu: bool) -> io::Result<()> {
    match index {
        0 => {
            std::fs::create_dir_all(dir)?;
            if install::is_installed(dir) {
                install::stop_running(dir);
            }
            Ok(())
        }
        1 => install::extract(dir, APP, UNINSTALLER, ICON),
        2 => install::register(dir, desktop, menu),
        _ => Ok(()),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    License,
    Options,
    Installing,
    Done,
}

struct Wizard {
    page: Page,
    accepted: bool,
    dir: PathBuf,
    free: Option<u64>,
    desktop: bool,
    menu: bool,
    launch: bool,
    fraction: f32,
    step: &'static str,
    error: Option<String>,
}

impl Wizard {
    fn set_dir(&mut self, dir: PathBuf) {
        self.free = install::free_space(&dir);
        self.dir = dir;
    }

    fn browse(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |view, cx| {
                match chosen {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            view.set_dir(install::folder_for(path));
                        }
                    }
                    Ok(Err(error)) => view.error = Some(format!("{error:#}")),
                    Ok(Ok(None)) | Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Options {
            return;
        }
        self.page = Page::Installing;
        self.error = None;
        self.fraction = 0.;
        let (dir, desktop, menu) = (self.dir.clone(), self.desktop, self.menu);
        cx.spawn(async move |this, cx| {
            for (index, step) in STEPS.into_iter().enumerate() {
                let _ = this.update(cx, |view, cx| {
                    view.step = step;
                    cx.notify();
                });
                let dir = dir.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { install_step(index, &dir, desktop, menu) })
                    .await;
                if let Err(error) = result {
                    let _ = this.update(cx, |view, cx| {
                        // Back to the options, where it can be retried.
                        view.page = Page::Options;
                        view.error = Some(format!("{step} {error}"));
                        cx.notify();
                    });
                    return;
                }
                for tick in 1..=20 {
                    cx.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                    let _ = this.update(cx, |view, cx| {
                        view.fraction = (index as f32 + tick as f32 / 20.) / STEPS.len() as f32;
                        cx.notify();
                    });
                }
            }
            let _ = this.update(cx, |view, cx| {
                view.page = Page::Done;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.launch
            && let Err(error) = install::launch(&self.dir)
        {
            self.error = Some(format!("Cannot launch the app: {error}"));
            self.launch = false;
            cx.notify();
            return;
        }
        cx.quit();
    }
}

fn check_row(id: &'static str, checked: bool, label: &'static str, theme: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .child(checkbox(checked, theme))
        .child(div().text_sm().child(label))
}

fn actions() -> Div {
    div().flex().justify_between().items_center()
}

impl Wizard {
    fn license_page(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let accept = cx.listener(|view, _: &ClickEvent, _, cx| {
            view.accepted = !view.accepted;
            cx.notify();
        });
        let next = cx.listener(|view, _: &ClickEvent, _, cx| {
            view.page = Page::Options;
            cx.notify();
        });
        let next_button = button("next", "", ButtonKind::Primary, theme)
            .child("Continue")
            .child(icon("arrow-right", 14., theme.on_accent));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                glass(theme).flex_1().min_h_0().child(
                    div()
                        .id("license")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .text_xs()
                        .text_color(theme.secondary)
                        .child(div().pb_3().child(TERMS))
                        .children(
                            LICENSE
                                .lines()
                                .map(|line| div().min_h(px(14.)).child(line.trim().to_string())),
                        ),
                ),
            )
            .child(
                check_row(
                    "accept",
                    self.accepted,
                    "I have read and agree to the license terms",
                    theme,
                )
                .on_click(accept),
            )
            .child(actions().justify_end().child(if self.accepted {
                next_button.on_click(next)
            } else {
                next_button.opacity(0.4)
            }))
    }

    fn options_page(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let browse = cx.listener(Self::browse);
        let desktop = cx.listener(|view, _: &ClickEvent, _, cx| {
            view.desktop = !view.desktop;
            cx.notify();
        });
        let menu = cx.listener(|view, _: &ClickEvent, _, cx| {
            view.menu = !view.menu;
            cx.notify();
        });
        let back = cx.listener(|view, _: &ClickEvent, _, cx| {
            view.page = Page::License;
            cx.notify();
        });
        let start = cx.listener(Self::start);
        let mib = |bytes: u64| bytes as f64 / (1024. * 1024.);
        let space = match self.free {
            Some(free) => format!(
                "Required: {:.0} MB · Available: {:.1} GB",
                mib((APP.len() + UNINSTALLER.len() + ICON.len()) as u64),
                mib(free) / 1024.
            ),
            None => "Available space unknown".to_string(),
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                glass(theme)
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(icon("hard-drive", 16., theme.accent))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Destination folder"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(12.))
                                    .border_1()
                                    .border_color(theme.border)
                                    .bg(theme.input)
                                    .font_family(FONT_MONO)
                                    .text_xs()
                                    .child(SharedString::from(self.dir.display().to_string())),
                            )
                            .child(
                                button("browse", "Browse…", ButtonKind::Secondary, theme)
                                    .on_click(browse),
                            ),
                    )
                    .child(div().text_xs().text_color(theme.muted).child(space)),
            )
            .child(
                glass(theme)
                    .child(
                        check_row("desktop", self.desktop, "Create Desktop shortcut", theme)
                            .on_click(desktop),
                    )
                    .child(check_row("menu", self.menu, "Add to Start Menu", theme).on_click(menu)),
            )
            .child(div().flex_1())
            .child(
                actions()
                    .child(button("back", "Back", ButtonKind::Secondary, theme).on_click(back))
                    .child(
                        button("install", "", ButtonKind::Primary, theme)
                            .child("Install now")
                            .child(icon("arrow-right", 14., theme.on_accent))
                            .on_click(start),
                    ),
            )
    }

    fn installing_page(&self, theme: Theme) -> Div {
        div().child(
            glass(theme)
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .font_family(FONT_DISPLAY)
                        .font_weight(FontWeight::BOLD)
                        .child("Installing R&A Velocity Send")
                        .child(format!("{:.0}%", self.fraction * 100.)),
                )
                .child(div().text_xs().text_color(theme.accent).child(self.step))
                .child(progress_bar(self.fraction, theme.accent, 8., theme))
                .child(
                    div()
                        .truncate()
                        .font_family(FONT_MONO)
                        .text_xs()
                        .text_color(theme.muted)
                        .child(SharedString::from(self.dir.display().to_string())),
                ),
        )
    }

    fn done_page(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let launch = cx.listener(|view, _: &ClickEvent, _, cx| {
            view.launch = !view.launch;
            cx.notify();
        });
        let finish = cx.listener(Self::finish);
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                glass(theme)
                    .items_center()
                    .child(icon("circle-check", 44., theme.success))
                    .child(
                        div()
                            .font_family(FONT_DISPLAY)
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child("Installation complete"),
                    )
                    .child(
                        check_row("launch", self.launch, "Launch R&A Velocity Send", theme)
                            .on_click(launch),
                    ),
            )
            .child(div().flex_1())
            .child(
                actions()
                    .justify_end()
                    .child(button("finish", "Finish", ButtonKind::Primary, theme).on_click(finish)),
            )
    }
}

impl Render for Wizard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let view = cx.entity();
        let current = match self.page {
            Page::License => 0,
            Page::Options => 1,
            Page::Installing => 2,
            Page::Done => 3,
        };
        let steps = ["1. Terms", "2. Location", "3. Install", "4. Ready"]
            .into_iter()
            .enumerate()
            .map(|(index, label)| {
                let color = if index < current {
                    theme.success
                } else if index == current {
                    theme.accent
                } else {
                    theme.muted
                };
                capsule(theme)
                    .flex_1()
                    .justify_center()
                    .py_2()
                    .rounded(px(12.))
                    .when(index <= current, |this| {
                        this.border_color(color.opacity(0.4))
                            .bg(color.opacity(0.12))
                    })
                    .text_color(color)
                    .child(label)
            });
        let header = div()
            .flex()
            .items_center()
            .gap_4()
            .child(logo(true, px(64.)))
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .font_family(FONT_DISPLAY)
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child("Install R&A Velocity Send"),
                    )
                    .child(div().text_sm().text_color(theme.secondary).child(
                        "Encrypted LAN file transfer, built in Rust with GPUI. No administrator rights needed.",
                    )),
            );
        let page = match self.page {
            Page::License => self.license_page(theme, cx),
            Page::Options => self.options_page(theme, cx),
            Page::Installing => self.installing_page(theme),
            Page::Done => self.done_page(theme, cx),
        };
        window_root(theme)
            .child(title_bar(
                "ra-velocity-send-setup",
                "Setup".into(),
                None,
                theme,
                move |_, window, cx| {
                    if view.read(cx).page != Page::Installing {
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
                    .child(div().flex().gap_2().children(steps))
                    .child(page)
                    .children(
                        self.error
                            .clone()
                            .map(|e| div().text_sm().text_color(theme.danger).child(e)),
                    ),
            )
    }
}

fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "--stage-verified-update")
    {
        let stage = || -> io::Result<()> {
            let exe = std::env::current_exe()?;
            let dir = exe
                .parent()
                .ok_or_else(|| io::Error::other("No staging directory"))?
                .join("payload");
            std::fs::create_dir(&dir)?;
            install::extract(&dir, APP, UNINSTALLER, ICON)
        };
        std::process::exit(i32::from(stage().is_err()));
    }

    let Some(dir) = install::default_dir() else {
        eprintln!("No home directory.");
        std::process::exit(1);
    };
    gpui_platform::application()
        .with_assets(Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            load_fonts(cx);
            let options = window_options("R&A Velocity Send Setup", 680., 640., (600., 600.), cx);
            let opened = cx.open_window(options, move |window, cx| {
                let view = cx.new(|_| {
                    let mut wizard = Wizard {
                        page: Page::License,
                        accepted: false,
                        dir: PathBuf::new(),
                        free: None,
                        desktop: true,
                        menu: true,
                        launch: true,
                        fraction: 0.,
                        step: STEPS[0],
                        error: None,
                    };
                    wizard.set_dir(dir);
                    wizard
                });
                let watched = view.clone();
                window.on_window_should_close(cx, move |_, cx| {
                    watched.read(cx).page != Page::Installing
                });
                view
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    eprintln!("cannot open the setup window: {error:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        });
}
