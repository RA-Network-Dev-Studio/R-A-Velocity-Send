//! The window: navigation beside (or, when narrow, above) the current screen.

use super::components::{ButtonKind, Mirror as _, button, on_click};
use super::send::{self, Inputs};
use super::settings::{self, SettingsInputs};
use super::{dialogs, history, receive, tailscale};
use crate::app::{AppModel, Connection, Tab, pin_request};
use crate::i18n::{APP_NAME, Lang, tr, trf};
use crate::tailscale::TailscaleState;
use crate::theme::Theme;
use crate::updater::{ReleaseInfo, UpdateStatus};
use gpui::{
    AnyElement, App, Context, Entity, ExternalPaths, FocusHandle, FontWeight, Global, Window, div,
    prelude::*, px,
};
use localsend_core::engine::{ServerStatus, Snapshot};
use localsend_core::settings::ThemeMode;
use ra_velocity_ui::{FONT_DISPLAY, capsule, icon, title_bar, window_root};
use std::rc::Rc;

/// From this window width on, screens use two columns.
const WIDE: f32 = 900.;
/// Below this width the tabs show icons only.
const NARROW: f32 = 760.;

/// Asks the app whether the window may close. Set where there is a tray.
pub struct CloseRequest(pub Rc<dyn Fn(&mut App) -> bool>);

impl Global for CloseRequest {}

fn close_window(window: &mut Window, cx: &mut App) {
    let allowed = cx
        .try_global::<CloseRequest>()
        .map(|request| request.0.clone())
        .is_none_or(|request| request(cx));
    if allowed {
        window.remove_window();
    }
}

pub struct RootView {
    model: Entity<AppModel>,
    pin_focus: FocusHandle,
    /// The session whose PIN field already took the focus.
    pin_session: Option<String>,
    inputs: Inputs,
    settings: Option<SettingsInputs>,
    indicator: Indicator,
    celebration: Option<std::time::Instant>,
    celebration_focus: FocusHandle,
}

impl RootView {
    pub fn new(model: Entity<AppModel>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |this: &mut Self, model, cx| {
            let lang = model.read(cx).lang();
            this.inputs.localize(lang, cx);
            if let Some(inputs) = &mut this.settings {
                inputs.sync(&model, cx);
            }
            cx.notify();
        })
        .detach();
        let inputs = Inputs::new(&model, cx);
        let settings = None;
        Self {
            inputs,
            settings,
            indicator: Indicator::default(),
            celebration: None,
            celebration_focus: cx.focus_handle(),
            model,
            pin_focus: cx.focus_handle(),
            pin_session: None,
        }
    }

    /// Puts the cursor in the PIN field when it first appears.
    fn focus_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self
            .model
            .read(cx)
            .snapshot()
            .and_then(pin_request)
            .map(|t| t.session_id.clone());
        if session != self.pin_session {
            if session.is_some() {
                window.focus(&self.pin_focus, cx);
            }
            self.pin_session = session;
        }
    }
}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.focus_pin(window, cx);
        if self.settings.is_none() && self.model.read(cx).ui.tab == Tab::Settings {
            self.settings = Some(SettingsInputs::new(&self.model, cx));
        }
        let width = window.viewport_size().width;
        let narrow = width < px(NARROW);
        let wide = width >= px(WIDE);
        let model = self.model.read(cx);
        let lang = model.lang();
        let mode = model
            .snapshot()
            .map_or(ThemeMode::System, |s| s.settings.theme);
        let theme = Theme::resolve(mode, window.appearance());

        let subtitle = match model.ui.tab {
            Tab::Receive => "receiveTab.title",
            Tab::Send => "sendTab.title",
            Tab::History => "receiveHistoryPage.title",
            Tab::Settings => "settingsTab.title",
            Tab::Tailscale => "app.tailscale.title",
        };
        let status = model.snapshot().map(|s| status_pill(s, lang, theme));
        let root = window_root(theme)
            .align_text(lang.is_rtl())
            .child(title_bar(
                APP_NAME,
                tr(lang, subtitle).into(),
                status,
                theme,
                |_, window, cx| close_window(window, cx),
            ));

        let snapshot = match &model.connection {
            Connection::Ready(snapshot) => snapshot,
            Connection::Starting => {
                return root.child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(tr(lang, "app.starting")),
                );
            }
            Connection::Failed(error) => {
                return root.child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .p_6()
                        .child(div().text_xl().child(tr(lang, "app.startFailed")))
                        .child(div().text_sm().text_color(theme.muted).child(error.clone())),
                );
            }
        };

        let reduced = snapshot
            .settings
            .reduce_motion
            .unwrap_or_else(|| !snapshot.settings.enable_animations || cx.reduce_motion());
        let position = self.indicator.slide(model.ui.tab, reduced, window);
        let screen = match model.ui.tab {
            Tab::Receive => receive::screen(model, snapshot, &self.model, wide, reduced, theme),
            Tab::Send => send::screen(model, snapshot, &self.model, &self.inputs, wide, theme),
            Tab::History => history::screen(model, snapshot, &self.model, theme),
            Tab::Settings => settings::screen(
                model,
                snapshot,
                &self.model,
                self.settings.as_ref().expect("initialized for settings"),
                cx,
                theme,
            ),
            Tab::Tailscale => {
                tailscale::screen(model, snapshot, &self.model, &self.inputs, wide, theme)
            }
        };
        let notice = model.ui.notice.as_ref().map(|notice| {
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .p_3()
                .mirror(lang.is_rtl())
                .rounded_md()
                .border_1()
                .border_color(theme.danger)
                .child(div().flex_1().min_w_0().text_sm().child(notice.clone()))
                .child(
                    button(
                        "dismiss-notice",
                        tr(lang, "app.dismiss"),
                        ButtonKind::Secondary,
                        theme,
                    )
                    .on_click(on_click(&self.model, |m, cx| m.dismiss_notice(cx))),
                )
        });
        let update = match &model.ui.update {
            UpdateStatus::Available(release)
                if model.ui.update_dismissed.as_ref() != Some(&release.version) =>
            {
                Some(update_banner(release, &self.model, lang, theme))
            }
            _ => None,
        };
        let mut dialog = dialogs::current(model, snapshot, &self.model, &self.pin_focus, theme);
        if dialog.is_some() {
            self.celebration = None;
        } else if let Some(year) = model.ui.celebration.filter(|year| {
            self.celebration.is_some()
                || model.ui.preview
                || snapshot.settings.last_new_year != Some(*year)
        }) {
            if self.celebration.is_none() {
                let focus = self.celebration_focus.clone();
                window.on_next_frame(move |window, cx| window.focus(&focus, cx));
                if !model.ui.preview {
                    let model = self.model.clone();
                    window.on_next_frame(move |_, cx| {
                        model.update(cx, |m, cx| {
                            m.change_settings(|s| s.last_new_year = Some(year), cx)
                        })
                    });
                }
            }
            let start = self.celebration.get_or_insert_with(std::time::Instant::now);
            let t = if reduced {
                2.
            } else {
                start.elapsed().as_secs_f32()
            };
            if t < 1.8 {
                window.request_animation_frame();
            }
            dialog = Some(dialogs::celebrate(
                &self.model,
                &self.celebration_focus,
                theme,
                lang,
                year,
                t,
            ));
        }

        let column = div()
            .w_full()
            .max_w(px(if model.ui.tab == Tab::History {
                760.
            } else {
                1100.
            }))
            .flex()
            .flex_col()
            .gap_3()
            .children(update)
            .children(notice);
        let content = div().id("screen").flex_1().min_w_0().min_h_0();
        // The history list scrolls itself, so it needs a bounded height. The
        // other screens scroll as a whole.
        let content = if model.ui.tab == Tab::History {
            content
                .flex()
                .flex_col()
                .items_center()
                .p_5()
                .child(column.h_full().child(screen))
        } else {
            content
                .overflow_y_scroll()
                .track_scroll(&model.ui.scroll)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .p_4()
                        .child(column.child(screen)),
                )
        };

        // Files can be dropped anywhere in the window, on any tab.
        root.drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(theme.accent))
            .on_drop({
                let model = self.model.clone();
                move |paths: &ExternalPaths, _, cx| {
                    model.update(cx, |m, cx| {
                        // A connected Tailscale screen has its own queue view.
                        let stays = m.ui.tab == Tab::Tailscale
                            && matches!(m.ui.tailscale.state, TailscaleState::Running { .. });
                        if !stays {
                            m.show_tab(Tab::Send, cx);
                        }
                        m.add_paths(paths.paths().to_vec(), cx);
                    });
                }
            })
            .child(navigation(
                model.ui.tab,
                &self.model,
                narrow,
                lang,
                theme,
                position,
            ))
            .when(model.ui.tab == Tab::Settings, |d| {
                d.child(settings::categories(model, &self.model, theme))
            })
            .child(content)
            .children(dialog)
    }
}

/// The glowing strip that offers a newer release.
fn update_banner(
    release: &ReleaseInfo,
    model: &Entity<AppModel>,
    lang: Lang,
    theme: Theme,
) -> AnyElement {
    let url = release.download_url().to_string();
    let title = trf(lang, "app.update.title", &[("version", &release.version)]);
    let mut tint = theme.accent;
    tint.a = 0.12;
    div()
        .debug_selector(|| "update-banner".to_string())
        .w_full()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .p_3()
        .mirror(lang.is_rtl())
        .rounded(px(18.))
        .border_1()
        .border_color(theme.accent.opacity(0.7))
        .bg(tint)
        .shadow(vec![
            ra_velocity_ui::specular(theme),
            ra_velocity_ui::shadow(0., 24., -4., theme.accent.opacity(0.45)),
        ])
        .child(icon("download", 18., theme.accent))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(FONT_DISPLAY)
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            button(
                "update-download",
                tr(lang, "app.update.downloadUpdate"),
                ButtonKind::Primary,
                theme,
            )
            .on_click(move |_, _, cx| cx.open_url(&url)),
        )
        .child(
            button(
                "update-later",
                tr(lang, "app.update.later"),
                ButtonKind::Secondary,
                theme,
            )
            .on_click(on_click(model, |m, cx| m.dismiss_update(cx))),
        )
        .into_any_element()
}

fn status_pill(snapshot: &Snapshot, lang: Lang, theme: Theme) -> AnyElement {
    let (color, status) = match &snapshot.server {
        ServerStatus::Running { port } => {
            let scheme = if snapshot.settings.https {
                "HTTPS"
            } else {
                "HTTP"
            };
            (theme.success, format!("{scheme} · {port}"))
        }
        ServerStatus::Stopped => (theme.danger, tr(lang, "app.serverStopped").to_string()),
        ServerStatus::Failed(error) => (theme.danger, error.clone()),
    };
    capsule(theme)
        .mirror(lang.is_rtl())
        .max_w(px(220.))
        .font_family(ra_velocity_ui::FONT_MONO)
        .child(div().flex_none().size(px(7.)).rounded_full().bg(color))
        .child(div().min_w_0().truncate().child(status))
        .into_any_element()
}

#[derive(Default)]
struct Indicator {
    from: f32,
    to: f32,
    start: Option<std::time::Instant>,
}
impl Indicator {
    fn slide(&mut self, tab: Tab, reduced: bool, window: &Window) -> f32 {
        let target = match tab {
            Tab::Receive => 0.,
            Tab::Send => 1.,
            Tab::Tailscale => 2.,
            Tab::History => 3.,
            Tab::Settings => 4.,
        };
        let now = std::time::Instant::now();
        let t = self
            .start
            .map_or(1., |start| ((now - start).as_secs_f32() / 0.19).min(1.));
        let current = self.to + (self.from - self.to) * (1. - t).powi(3);
        if reduced {
            self.start = None;
            self.to = target;
            return target;
        }
        if target != self.to {
            self.from = current;
            self.to = target;
            self.start = Some(now);
        }
        if t < 1. || current != target {
            window.request_animation_frame();
        }
        current
    }
}
struct Tip(&'static str, Theme);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        capsule(self.1).child(self.0)
    }
}

fn navigation(
    current: Tab,
    model: &Entity<AppModel>,
    narrow: bool,
    lang: Lang,
    theme: Theme,
    position: f32,
) -> AnyElement {
    let tab_width = if narrow { 44. } else { 128. };
    let mut tint = theme.accent;
    tint.a = 0.13;
    let offset = if lang.is_rtl() {
        4. - position
    } else {
        position
    };
    let tabs = [
        (Tab::Receive, "tab-receive", "download", "receiveTab.title"),
        (Tab::Send, "tab-send", "send", "sendTab.title"),
        (
            Tab::Tailscale,
            "tab-tailscale",
            "globe",
            "app.tailscale.title",
        ),
        (
            Tab::History,
            "tab-history",
            "history",
            "receiveHistoryPage.title",
        ),
        (
            Tab::Settings,
            "tab-settings",
            "settings",
            "settingsTab.title",
        ),
    ]
    .map(|(tab, id, glyph, label)| {
        let selected = tab == current;
        let color = if selected {
            theme.accent
        } else {
            theme.secondary
        };

        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex()
            .items_center()
            .gap_2()
            .mirror(lang.is_rtl())
            .w(px(tab_width))
            .h(px(38.))
            .justify_center()
            .gap_2()
            .role(gpui::Role::Tab)
            .aria_label(tr(lang, label))
            .aria_selected(selected)
            .rounded(px(12.))
            .border_1()
            .border_color(gpui::transparent_black())
            .font_family(ra_velocity_ui::FONT_BODY)
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .cursor_pointer()
            .when(!selected, |this| this.hover(|style| style.bg(theme.raised)))
            .child(icon(glyph, 15., color))
            .when(!narrow, |this| {
                this.child(div().min_w_0().truncate().child(tr(lang, label)))
            })
            .on_click(on_click(model, move |m, cx| m.show_tab(tab, cx)))
    });

    let next = if theme.dark {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    let hint = tr(
        lang,
        if theme.dark {
            "app.lightMode"
        } else {
            "app.darkMode"
        },
    );
    let toggle = button("theme", "", ButtonKind::Secondary, theme)
        .size(px(38.))
        .p_0()
        .gap_0()
        .role(gpui::Role::Button)
        .aria_label(hint)
        .focusable()
        .tab_stop(true)
        .focus(|s| s.border_color(theme.accent))
        .tooltip(move |_, cx| cx.new(|_| Tip(hint, theme)).into())
        .child(icon(
            if theme.dark { "sun" } else { "moon" },
            15.,
            theme.text,
        ))
        .on_click(on_click(model, move |m, cx| m.set_theme(next, cx)));

    div()
        .flex_none()
        .flex()
        .justify_center()
        .pt_4()
        .px_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .mirror(lang.is_rtl())
                .p_1()
                .rounded(px(18.))
                .border_1()
                .border_color(theme.rim)
                .bg(ra_velocity_ui::sheen(theme))
                .shadow(vec![
                    ra_velocity_ui::specular(theme),
                    ra_velocity_ui::shadow(
                        14.,
                        34.,
                        -16.,
                        gpui::black().opacity(if theme.dark { 0.18 } else { 0.08 }),
                    ),
                ])
                .child(
                    div()
                        .relative()
                        .flex()
                        .gap(px(4.))
                        .mirror(lang.is_rtl())
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left(px(offset * (tab_width + 4.)))
                                .w(px(tab_width))
                                .h(px(38.))
                                .rounded(px(12.))
                                .bg(tint)
                                .border_1()
                                .border_color(theme.border),
                        )
                        .children(tabs),
                )
                .child(div().w(px(1.)).h(px(20.)).mx_1().bg(theme.border))
                .child(toggle),
        )
        .into_any_element()
}
