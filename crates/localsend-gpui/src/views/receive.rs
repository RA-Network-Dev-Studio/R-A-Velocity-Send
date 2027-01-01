//! The Receive screen: what is happening now, above who this device is.

use super::components::{ButtonKind, Mirror as _, button, card, on_click};
use super::transfers;
use crate::app::{AppModel, Copied, Message, Tab};
use crate::format;
use crate::i18n::{Lang, tr, trf};
use crate::theme::Theme;
use gpui::{
    Animation, AnimationExt as _, AnyElement, Div, Entity, FontWeight, SharedString, Stateful, div,
    linear_color_stop, linear_gradient, prelude::*, px, white,
};
use localsend_core::engine::{Direction, ServerStatus, Snapshot, TransferState};
use localsend_core::paths::AppPaths;
use localsend_core::settings::QuickSave;
use ra_velocity_ui::{FONT_DISPLAY, FONT_MONO, icon, logo, shadow};
use std::time::Duration;

/// Longer messages are cut on screen. Copying always takes the whole text.
const MESSAGE_PREVIEW: usize = 4000;
/// The square the radar rings grow in.
const RADAR: f32 = 250.;

pub fn screen(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    wide: bool,
    reduced: bool,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let messages = state
        .ui
        .messages
        .iter()
        .map(|m| message_card(m, state.ui.copied, model, lang, theme));
    // Running transfers first, then results, each newest first.
    let visible = |finished: bool| {
        snapshot.transfers.iter().rev().filter(move |t| {
            t.state.is_finished() == finished
                && !state.ui.is_dismissed(&t.session_id)
                // A request still being answered is in the dialog.
                && !(t.direction == Direction::Incoming && t.state == TransferState::Waiting)
                // A received message has its own card.
                && !(t.message.is_some() && t.state == TransferState::Completed)
        })
    };
    let running: Vec<_> = visible(false)
        .map(|t| transfers::running(t, model, lang, theme))
        .collect();
    let idle = running.is_empty();
    let finished = visible(true).map(|t| transfers::finished(t, model, lang, theme));

    let column = || div().min_w_0().flex().flex_col().gap_4();
    let side = column()
        .children(running)
        .children(messages)
        .children(finished)
        .child(quick_save(state, snapshot, model, theme))
        .when(idle, |this| {
            this.child(link_card(snapshot, model, lang, theme))
        });

    div()
        .w_full()
        .flex()
        .gap_4()
        .when(!wide, |this| this.flex_col())
        .mirror(wide && lang.is_rtl())
        .child(
            beacon(state, snapshot, model, reduced, theme)
                .when(wide, |this| this.flex_1().min_w_0()),
        )
        .child(side.when(wide, |this| this.w(px(420.)).flex_none()))
        .into_any_element()
}

fn radar(running: bool, reduced: bool, theme: Theme) -> Div {
    let ring = |index: usize| {
        let mut color = if index == 2 {
            theme.accent2
        } else {
            theme.accent
        };
        color.a = 0.4;
        div()
            .absolute()
            .rounded(px(48.))
            .border_1()
            .border_color(color)
            .with_animation(
                ("radar", index),
                Animation::new(Duration::from_millis(if reduced { 1 } else { 1600 })),
                move |this, t| {
                    let t = (if reduced { 1. } else { t }) * 0.12 + index as f32 / 3.;
                    let side = 160. + (RADAR - 160.) * (1. - (1. - t).powi(3));
                    this.size(px(side))
                        .top(px((RADAR - side) / 2.))
                        .left(px((RADAR - side) / 2.))
                        .opacity(1. - t)
                },
            )
    };
    let mut glow = theme.accent;
    glow.a = if theme.dark { 0.34 } else { 0.28 };
    div()
        .relative()
        .flex_none()
        .size(px(RADAR))
        .flex()
        .items_center()
        .justify_center()
        .when(running, |this| this.children((0..3).map(ring)))
        .child(
            div()
                .p_1()
                .rounded(px(32.))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(white().opacity(if theme.dark { 0.25 } else { 0.8 }), 0.),
                    linear_color_stop(white().opacity(0.05), 1.),
                ))
                .shadow(vec![shadow(22., 50., -10., glow)])
                .child(logo(theme.dark, px(150.)).rounded(px(28.))),
        )
}

fn beacon(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    reduced: bool,
    theme: Theme,
) -> Div {
    let lang = state.lang();
    let settings = &snapshot.settings;
    let running = matches!(snapshot.server, ServerStatus::Running { .. });
    let headline = if running {
        tr(lang, "app.readyAs")
    } else {
        tr(lang, "app.notReceiving")
    };
    let alias = settings.alias.clone();
    let available = !snapshot.local_ips.is_empty();
    let addresses = if !available {
        tr(lang, "app.noNetwork").to_string()
    } else {
        snapshot
            .local_ips
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let displayed = if available && settings.mask_ip_addresses {
        snapshot
            .local_ips
            .iter()
            .map(|ip| mask_address(*ip))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        addresses.clone()
    };
    let port = match snapshot.server {
        ServerStatus::Running { port } => port,
        _ => settings.port,
    }
    .to_string();
    let fingerprint = snapshot.fingerprint.clone();

    let pill = |id: &'static str,
                glyph: &'static str,
                label: &'static str,
                shown: String,
                what: Copied,
                value: String| {
        let done = state.ui.copied == Some(what);
        let enabled = what != Copied::Address || available;
        let label = if done && what == Copied::Address {
            tr(lang, "app.ipCopied")
        } else {
            label
        };
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex()
            .items_center()
            .gap_2()
            .max_w_full()
            .mirror(lang.is_rtl())
            .px_3()
            .py_2()
            .rounded_full()
            .border_1()
            .border_color(theme.border)
            .bg(theme.raised)
            .text_xs()
            .when(enabled, |this| {
                this.cursor_pointer()
                    .hover(|style| style.border_color(theme.accent))
            })
            .child(icon(glyph, 13., theme.accent))
            .child(div().text_color(theme.muted).child(label))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(FONT_MONO)
                    .child(shown),
            )
            .child(icon(
                if done { "check" } else { "copy" },
                11.,
                if done { theme.success } else { theme.muted },
            ))
            .on_click(on_click(model, move |m, cx| {
                if enabled {
                    m.copy(what, value.clone(), cx)
                }
            }))
    };

    let name = alias.clone();
    card(theme)
        .items_center()
        .py_6()
        .gap_2()
        .child(radar(running, reduced, theme))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .mirror(lang.is_rtl())
                .max_w_full()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(FONT_DISPLAY)
                        .text_3xl()
                        .font_weight(FontWeight::BOLD)
                        .child(alias),
                )
                .child(
                    div()
                        .id("copy-alias")
                        .p_2()
                        .rounded(px(10.))
                        .cursor_pointer()
                        .hover(|style| style.bg(theme.raised))
                        .child(icon(
                            if state.ui.copied == Some(Copied::Alias) {
                                "check"
                            } else {
                                "copy"
                            },
                            14.,
                            theme.muted,
                        ))
                        .on_click(on_click(model, move |m, cx| {
                            m.copy(Copied::Alias, name.clone(), cx)
                        })),
                ),
        )
        .child(div().text_sm().text_color(theme.secondary).child(headline))
        .child(
            div()
                .w_full()
                .mt_4()
                .pt_4()
                .border_t_1()
                .border_color(theme.border)
                .flex()
                .flex_wrap()
                .justify_center()
                .gap_2()
                .mirror(lang.is_rtl())
                .child(pill(
                    "copy-address",
                    "wifi",
                    "IP",
                    displayed,
                    Copied::Address,
                    addresses,
                ))
                .child(pill(
                    "copy-port",
                    "server",
                    tr(lang, "app.port"),
                    port.clone(),
                    Copied::Port,
                    port,
                ))
                .child(pill(
                    "copy-fingerprint",
                    "shield-check",
                    "SHA-256",
                    format::short_fingerprint(&fingerprint),
                    Copied::Fingerprint,
                    fingerprint,
                )),
        )
}

fn quick_save(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    theme: Theme,
) -> Div {
    let lang = state.lang();
    let settings = &snapshot.settings;
    let modes = [
        (QuickSave::Off, "quick-off", "general.off"),
        (
            QuickSave::Favorites,
            "quick-favorites",
            "receiveTab.quickSave.favorites",
        ),
        (QuickSave::On, "quick-on", "general.on"),
    ]
    .map(|(mode, id, label)| {
        let selected = settings.quick_save == mode;
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex_1()
            .py_2()
            .rounded(px(12.))
            .text_sm()
            .font_weight(FontWeight::BOLD)
            .text_center()
            .cursor_pointer()
            .when(selected, |this| {
                let mut glow = theme.accent;
                glow.a = 0.35;
                this.bg(theme.surface_hover)
                    .text_color(theme.accent)
                    .shadow(vec![shadow(6., 18., -6., glow)])
            })
            .when(!selected, |this| {
                this.text_color(theme.secondary)
                    .hover(|style| style.text_color(theme.text))
            })
            .child(tr(lang, label))
            .on_click(on_click(model, move |m, cx| m.set_quick_save(mode, cx)))
    });
    let explanation = tr(
        lang,
        match settings.quick_save {
            QuickSave::Off => "app.quickSaveOff",
            QuickSave::Favorites if settings.https => "app.quickSaveFavorites",
            QuickSave::Favorites => "app.quickSaveFavoritesHttp",
            QuickSave::On => "app.quickSaveOn",
        },
    );
    let folder = settings
        .destination
        .clone()
        .or_else(|| AppPaths::system().map(|p| p.download_dir));
    let destination = folder.map(|path| {
        let model = model.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .mirror(lang.is_rtl())
            .pt_3()
            .border_t_1()
            .border_color(theme.border)
            .child(icon("folder-open", 15., theme.accent))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(FONT_MONO)
                    .text_xs()
                    .text_color(theme.secondary)
                    .child(SharedString::from(path.display().to_string())),
            )
            .child(
                link("open-destination", tr(lang, "general.open"), theme).on_click(
                    move |_, _, cx| match std::fs::create_dir_all(&path) {
                        Ok(()) => cx.open_with_system(&path),
                        Err(error) => model.update(cx, |m, cx| m.folder_failed(&error, cx)),
                    },
                ),
            )
    });

    card(theme)
        .child(title(tr(lang, "general.quickSave")))
        .child(
            div()
                .text_sm()
                .text_color(theme.secondary)
                .child(explanation),
        )
        .child(
            div()
                .flex()
                .gap_1()
                .mirror(lang.is_rtl())
                .p_1()
                .rounded(px(16.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.input)
                .children(modes),
        )
        .children(destination)
}

fn title(text: &'static str) -> Div {
    div()
        .font_family(FONT_DISPLAY)
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn link(id: &'static str, label: &'static str, theme: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .text_color(theme.accent)
        .cursor_pointer()
        .child(label)
}

/// Shown while nothing is being transferred.
fn link_card(snapshot: &Snapshot, model: &Entity<AppModel>, lang: Lang, theme: Theme) -> Div {
    let row = |label: &'static str, value: &'static str| {
        div()
            .flex()
            .justify_between()
            .gap_3()
            .mirror(lang.is_rtl())
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .child(div().text_color(theme.secondary).child(label))
            .child(div().font_family(FONT_MONO).child(value))
    };
    let https = snapshot.settings.https;
    card(theme)
        .gap_2()
        .child(title(tr(lang, "settingsTab.network.title")))
        .child(row(
            tr(lang, "settingsTab.network.encryption"),
            if https { "TLS" } else { "—" },
        ))
        .child(row("Protocol", "LocalSend v2"))
        .child(
            div().pt_2().flex().child(
                button("go-send", "", ButtonKind::Primary, theme)
                    .flex_1()
                    .mirror(lang.is_rtl())
                    .child(icon("send", 14., theme.on_accent))
                    .child(tr(lang, "sendTab.title"))
                    .on_click(on_click(model, |m, cx| m.show_tab(Tab::Send, cx))),
            ),
        )
}

fn message_card(
    message: &Message,
    copied: Option<Copied>,
    model: &Entity<AppModel>,
    lang: Lang,
    theme: Theme,
) -> AnyElement {
    let id = message.id;
    let what = Copied::Message(id);
    let text = message.text.clone();
    let preview = match message.text.char_indices().nth(MESSAGE_PREVIEW) {
        Some((end, _)) => format!("{}…", &message.text[..end]),
        None => message.text.clone(),
    };
    let label = if copied == Some(what) {
        tr(lang, "app.copied")
    } else {
        tr(lang, "general.copy")
    };

    card(theme)
        .child(div().text_sm().text_color(theme.muted).child(trf(
            lang,
            "app.messageFrom",
            &[("peer", &message.sender)],
        )))
        .child(
            div()
                .id(("message-text", id as usize))
                .w_full()
                .max_h(px(160.))
                .overflow_y_scroll()
                .child(preview),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .mirror(lang.is_rtl())
                .child(
                    button(
                        ("close-message", id as usize),
                        tr(lang, "general.close"),
                        ButtonKind::Secondary,
                        theme,
                    )
                    .on_click(on_click(model, move |m, cx| m.dismiss_message(id, cx))),
                )
                .child(
                    button(
                        ("copy-message", id as usize),
                        label,
                        ButtonKind::Primary,
                        theme,
                    )
                    .on_click(on_click(model, move |m, cx| m.copy(what, text.clone(), cx))),
                ),
        )
        .into_any_element()
}

fn mask_address(address: std::net::IpAddr) -> String {
    match address {
        std::net::IpAddr::V4(ip) => format!("{}.***.***.***", ip.octets()[0]),
        std::net::IpAddr::V6(ip) => format!("{:x}:****:****:****", ip.segments()[0]),
    }
}

#[test]
fn hides_interface_identifiers() {
    for (ip, display) in [
        ("192.168.1.10", "192.***.***.***"),
        ("fe80::12", "fe80:****:****:****"),
        ("::ffff:192.0.2.1", "0:****:****:****"),
    ] {
        assert_eq!(mask_address(ip.parse().unwrap()), display);
    }
}
