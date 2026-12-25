//! The window: navigation beside (or, when narrow, above) the current screen.

use super::components::{ButtonKind, button, on_click};
use super::logo::logo;
use super::send::{self, Inputs};
use super::settings::{self, SettingsInputs};
use super::{dialogs, history, receive};
use crate::app::{AppModel, Connection, Tab, pin_request};
use crate::i18n::{APP_NAME, Lang, tr, trf};
use crate::theme::Theme;
use gpui::{
    AnyElement, Context, Entity, ExternalPaths, FocusHandle, FontWeight, Window, div, prelude::*,
    px,
};
use localsend_core::engine::{ServerStatus, Snapshot};
use localsend_core::settings::ThemeMode;

/// Below this window width the sidebar turns into a top bar.
const NARROW: f32 = 640.;

pub struct RootView {
    model: Entity<AppModel>,
    pin_focus: FocusHandle,
    /// The session whose PIN field already took the focus.
    pin_session: Option<String>,
    inputs: Inputs,
    settings: SettingsInputs,
}

impl RootView {
    pub fn new(model: Entity<AppModel>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |this: &mut Self, model, cx| {
            let lang = model.read(cx).lang();
            this.inputs.localize(lang, cx);
            this.settings.sync(&model, cx);
            cx.notify();
        })
        .detach();
        let inputs = Inputs::new(&model, cx);
        let settings = SettingsInputs::new(&model, cx);
        Self {
            inputs,
            settings,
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
        let narrow = window.viewport_size().width < px(NARROW);
        let model = self.model.read(cx);
        let lang = model.lang();
        let mode = model
            .snapshot()
            .map_or(ThemeMode::System, |s| s.settings.theme);
        let theme = Theme::resolve(mode, window.appearance());

        let root = div()
            .size_full()
            .relative()
            .flex()
            .when(narrow, |this| this.flex_col())
            .bg(theme.background)
            .text_color(theme.text);

        let snapshot = match &model.connection {
            Connection::Ready(snapshot) => snapshot,
            Connection::Starting => {
                return root
                    .items_center()
                    .justify_center()
                    .child(tr(lang, "app.starting"));
            }
            Connection::Failed(error) => {
                return root
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .p_6()
                    .child(div().text_xl().child(tr(lang, "app.startFailed")))
                    .child(div().text_sm().text_color(theme.muted).child(error.clone()));
            }
        };

        let screen = match model.ui.tab {
            Tab::Receive => receive::screen(model, snapshot, &self.model, theme),
            Tab::Send => send::screen(model, snapshot, &self.model, &self.inputs, theme),
            Tab::History => history::screen(model, snapshot, &self.model, theme),
            Tab::Settings => settings::screen(model, snapshot, &self.model, &self.settings, theme),
        };
        let notice = model.ui.notice.as_ref().map(|notice| {
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .p_3()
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
        let dialog = dialogs::current(model, snapshot, &self.model, &self.pin_focus, theme);

        let column = div()
            .w_full()
            .max_w(px(620.))
            .flex()
            .flex_col()
            .gap_3()
            .children(notice);
        let content = div().id("screen").flex_1().min_w_0().min_h_0();
        // The history list scrolls itself, so it needs a bounded height. The
        // other screens scroll as a whole.
        let content = if model.ui.tab == Tab::History {
            content
                .flex()
                .flex_col()
                .items_center()
                .p_4()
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
        root.drag_over::<ExternalPaths>(move |style, _, _, _| {
            style.border_2().border_color(theme.accent)
        })
        .on_drop({
            let model = self.model.clone();
            move |paths: &ExternalPaths, _, cx| {
                model.update(cx, |m, cx| {
                    m.show_tab(Tab::Send, cx);
                    m.add_paths(paths.paths().to_vec(), cx);
                });
            }
        })
        .child(navigation(
            model.ui.tab,
            snapshot,
            &self.model,
            narrow,
            lang,
            theme,
        ))
        .child(content)
        .children(dialog)
    }
}

fn navigation(
    current: Tab,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    narrow: bool,
    lang: Lang,
    theme: Theme,
) -> AnyElement {
    let tabs = [
        (Tab::Receive, "tab-receive", "receiveTab.title"),
        (Tab::Send, "tab-send", "sendTab.title"),
        (Tab::History, "tab-history", "receiveHistoryPage.title"),
        (Tab::Settings, "tab-settings", "settingsTab.title"),
    ]
    .map(|(tab, id, label)| {
        let selected = tab == current;
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .when(selected, |this| {
                this.bg(theme.raised).font_weight(FontWeight::SEMIBOLD)
            })
            .when(!selected, |this| {
                this.text_color(theme.muted)
                    .hover(|style| style.bg(theme.raised))
            })
            .child(tr(lang, label))
            .on_click(on_click(model, move |m, cx| m.show_tab(tab, cx)))
    });

    let (color, status) = match &snapshot.server {
        ServerStatus::Running { port } => {
            let scheme = if snapshot.settings.https {
                "HTTPS"
            } else {
                "HTTP"
            };
            let port = port.to_string();
            let args = [("scheme", scheme), ("port", port.as_str())];
            (theme.success, trf(lang, "app.serverOn", &args))
        }
        ServerStatus::Stopped => (theme.danger, tr(lang, "app.serverStopped").to_string()),
        ServerStatus::Failed(error) => (theme.danger, error.clone()),
    };
    let badge = div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .text_xs()
        .child(div().flex_none().size(px(8.)).rounded_full().bg(color))
        .child(div().min_w_0().child(status));

    let (next, label) = if theme.dark {
        (
            ThemeMode::Light,
            "settingsTab.general.brightnessOptions.light",
        )
    } else {
        (
            ThemeMode::Dark,
            "settingsTab.general.brightnessOptions.dark",
        )
    };
    let toggle = button("theme", tr(lang, label), ButtonKind::Secondary, theme)
        .on_click(on_click(model, move |m, cx| m.set_theme(next, cx)));

    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(logo(theme.dark, px(36.)))
        .child(
            div()
                .min_w_0()
                .text_sm()
                .font_weight(FontWeight::BOLD)
                .text_color(theme.accent)
                .child(APP_NAME),
        );

    let nav = div()
        .flex_none()
        .flex()
        .bg(theme.sidebar)
        .border_color(theme.border);
    if narrow {
        nav.flex_col()
            .gap_2()
            .p_3()
            .border_b_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(title)
                    .child(toggle),
            )
            .child(div().flex().flex_wrap().gap_1().children(tabs))
            .child(badge)
            .into_any_element()
    } else {
        nav.flex_col()
            .w(px(220.))
            .h_full()
            .gap_1()
            .p_3()
            .border_r_1()
            .child(div().px_1().pb_3().child(title))
            .children(tabs)
            .child(div().flex_1())
            .child(div().px_1().pb_2().child(badge))
            .child(toggle)
            .into_any_element()
    }
}
