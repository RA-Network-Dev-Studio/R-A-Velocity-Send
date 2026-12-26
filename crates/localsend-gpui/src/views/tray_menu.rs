//! The popup that opens from the tray icon, in Neon Midnight Glass.

use super::components::Mirror as _;
use crate::app::{AppModel, Tab};
use crate::i18n::APP_NAME;
use gpui::{
    App, ClickEvent, Context, Div, Entity, FocusHandle, FontWeight, KeyDownEvent, Stateful,
    Subscription, Window, div, prelude::*, px, transparent_black,
};
use localsend_core::engine::ServerStatus;
use localsend_core::settings::QuickSave;
use ra_velocity_ui::{FONT_BODY, FONT_DISPLAY, Theme, icon, logo, shadow, switch};
use std::rc::Rc;

/// Windows 11 rounds the blurred window itself at 8 px. A different radius here
/// would leave a second edge showing in the corners.
const RADIUS: f32 = if cfg!(target_os = "windows") { 8. } else { 12. };

#[derive(Clone, Copy)]
pub enum TrayCommand {
    /// Show the main window, on a tab if one is given.
    Open(Option<Tab>),
    ToggleQuickSave,
    Restart,
    Quit,
    /// The popup closed with nothing chosen.
    Dismiss,
}

pub type TrayCommands = Rc<dyn Fn(TrayCommand, &mut App)>;

pub struct TrayMenu {
    model: Entity<AppModel>,
    run: TrayCommands,
    focus: FocusHandle,
    /// Losing focus closes the popup only once it has had it.
    was_active: bool,
    _subscriptions: [Subscription; 2],
}

impl TrayMenu {
    pub fn new(
        model: Entity<AppModel>,
        run: TrayCommands,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let changes = cx.observe(&model, |_, _, cx| cx.notify());
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.was_active = true;
            } else if this.was_active {
                this.close_then(TrayCommand::Dismiss, window, cx);
            }
        });
        window.activate_window();
        Self {
            model,
            run,
            focus,
            was_active: window.is_window_active(),
            _subscriptions: [changes, activation],
        }
    }

    fn close_then(&mut self, command: TrayCommand, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        let run = self.run.clone();
        cx.defer(move |cx| run(command, cx));
    }

    /// A glass row or button that closes the popup and runs `command`.
    fn action(
        id: &'static str,
        command: TrayCommand,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .items_center()
            .rounded(px(12.))
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .hover(|style| {
                style
                    .bg(theme.surface_hover)
                    .border_color(theme.accent.opacity(0.4))
                    .shadow(vec![shadow(0., 14., 0., theme.accent.opacity(0.22))])
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.close_then(command, window, cx);
            }))
    }

    fn header(port: Option<u16>, rtl: bool, theme: Theme) -> Div {
        let color = if port.is_some() {
            theme.success
        } else {
            theme.danger
        };
        let status = port.map_or_else(
            || "OFFLINE".to_string(),
            |port| format!("ONLINE · PORT {port}"),
        );
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_1()
            .mirror(rtl)
            .child(logo(true, px(30.)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_family(FONT_DISPLAY)
                            .font_weight(FontWeight::BOLD)
                            .text_sm()
                            .child(APP_NAME),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .mirror(rtl)
                            .child(
                                div()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(color)
                                    .shadow(vec![shadow(0., 8., 1., color.opacity(0.8))]),
                            )
                            .child(div().text_xs().text_color(color).child(status)),
                    ),
            )
    }
}

impl Render for TrayMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::dark();
        let model = self.model.read(cx);
        let rtl = model.lang().is_rtl();
        let snapshot = model.snapshot();
        let port = match snapshot.map(|s| &s.server) {
            Some(ServerStatus::Running { port }) => Some(*port),
            _ => None,
        };
        let quick_save = snapshot.is_some_and(|s| s.settings.quick_save == QuickSave::On);

        let tabs = [
            ("tray-receive", "download", "Receive Cockpit", Tab::Receive),
            ("tray-send", "send", "Send Files", Tab::Send),
            ("tray-tailscale", "globe", "Tailscale", Tab::Tailscale),
            ("tray-history", "history", "Transfer History", Tab::History),
            ("tray-settings", "settings", "Settings", Tab::Settings),
        ]
        .map(|(id, glyph, label, tab)| {
            Self::action(id, TrayCommand::Open(Some(tab)), theme, cx)
                .debug_selector(move || id.to_string())
                .gap_3()
                .px_3()
                .h(px(34.))
                .mirror(rtl)
                .child(icon(glyph, 16., theme.accent))
                .child(div().text_sm().child(label))
        });

        let toggle = div()
            .id("tray-quick-save")
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .h(px(40.))
            .rounded(px(12.))
            .mirror(rtl)
            .border_1()
            .border_color(theme.rim)
            .bg(theme.surface)
            .cursor_pointer()
            .child(icon("zap", 16., theme.accent))
            .child(div().flex_1().text_sm().child("Quick Save"))
            .child(switch(quick_save, theme).mirror(rtl))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                let run = this.run.clone();
                cx.defer(move |cx| run(TrayCommand::ToggleQuickSave, cx));
            }));

        let footer = [
            ("tray-open", "monitor", "Open App", TrayCommand::Open(None)),
            (
                "tray-restart",
                "refresh-cw",
                "Restart",
                TrayCommand::Restart,
            ),
            ("tray-quit", "x", "Quit", TrayCommand::Quit),
        ]
        .map(|(id, glyph, label, command)| {
            let color = if matches!(command, TrayCommand::Quit) {
                theme.danger
            } else {
                theme.text
            };
            Self::action(id, command, theme, cx)
                .flex_1()
                .debug_selector(move || id.to_string())
                .flex_col()
                .gap(px(2.))
                .py_2()
                .bg(theme.raised)
                .child(icon(glyph, 15., color))
                .child(div().text_xs().text_color(color).child(label))
        });

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(10.))
            .align_text(rtl)
            .rounded(px(RADIUS))
            .border_1()
            .border_color(theme.accent.opacity(0.3))
            .bg(theme.background)
            .font_family(FONT_BODY)
            .text_color(theme.text)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close_then(TrayCommand::Dismiss, window, cx);
                }
            }))
            // The light caught by the top edge of the glass.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(RADIUS))
                    .right(px(RADIUS))
                    .h(px(1.))
                    .bg(theme.accent.opacity(0.7)),
            )
            .child(Self::header(port, rtl, theme))
            .child(div().flex().flex_col().gap(px(2.)).children(tabs))
            .child(toggle)
            .child(div().flex_1())
            .child(div().flex().gap(px(6.)).mirror(rtl).children(footer))
    }
}
