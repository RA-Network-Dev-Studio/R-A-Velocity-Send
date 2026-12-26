//! The Tailscale screen: a status card until Tailscale runs, then the queue
//! beside the devices of the tailnet.

use super::components::{ButtonKind, Mirror as _, button, card, on_click};
use super::send::{self, Inputs, heading};
use super::transfers;
use crate::app::AppModel;
use crate::i18n::{Lang, tr, trf};
use crate::tailscale::{DOWNLOAD_PAGE, Failure, Job, PeerSend, TailscalePeer, TailscaleState};
use crate::theme::Theme;
use gpui::{AnyElement, Div, Entity, FontWeight, SharedString, div, prelude::*, px, relative};
use localsend_core::engine::{Direction, Snapshot};
use ra_velocity_ui::{FONT_DISPLAY, FONT_MONO, capsule, glow_button, icon};

pub fn screen(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    inputs: &Inputs,
    wide: bool,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    match &state.ui.tailscale.state {
        TailscaleState::Checking => {
            status_card("app.tailscale.checking", lang, theme).into_any_element()
        }
        TailscaleState::NotInstalled => not_installed(state, model, theme),
        TailscaleState::StoppedOrLoggedOut { detail, .. } => stopped(state, detail, model, theme),
        TailscaleState::Running {
            self_ip,
            tailnet_name,
            peers,
        } => {
            let rtl = lang.is_rtl();
            let outgoing = |finished: bool| {
                snapshot.transfers.iter().rev().filter(move |t| {
                    t.direction == Direction::Outgoing
                        && t.state.is_finished() == finished
                        && !state.ui.is_dismissed(&t.session_id)
                })
            };
            let identity = card(theme).child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .mirror(rtl)
                    .child(icon("globe", 18., theme.accent))
                    .child(heading(tr(lang, "app.tailscale.yourIp")))
                    .child(
                        capsule(theme)
                            .font_family(FONT_MONO)
                            .child(self_ip.clone().unwrap_or_else(|| "—".to_string())),
                    )
                    .children(tailnet_name.clone().map(|name| {
                        capsule(theme)
                            .mirror(rtl)
                            .child(tr(lang, "app.tailscale.tailnet"))
                            .child(name)
                    })),
            );
            let left = div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_4()
                .child(identity)
                .child(send::staging_panel(
                    state,
                    model,
                    inputs,
                    "app.tailscale.dropTitle",
                    theme,
                ));
            let right = div()
                .min_w_0()
                .child(devices(state, snapshot, peers, model, theme));
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_4()
                .children(outgoing(false).map(|t| transfers::running(t, model, lang, theme)))
                .children(outgoing(true).map(|t| transfers::finished(t, model, lang, theme)))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap_4()
                        .when(!wide, |this| this.flex_col())
                        .mirror(wide && rtl)
                        .child(left.when(wide, |this| this.w(relative(7. / 12.))))
                        .child(right.when(wide, |this| this.flex_1())),
                )
                .into_any_element()
        }
    }
}

/// The centred card shown while there is no tailnet to list.
fn status_card(message: &'static str, lang: Lang, theme: Theme) -> Div {
    card(theme)
        .items_center()
        .py_6()
        .text_center()
        .child(
            div()
                .size(px(64.))
                .rounded(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .bg(theme.raised)
                .border_1()
                .border_color(theme.border)
                .child(icon("globe", 30., theme.accent)),
        )
        .child(
            div()
                .font_family(FONT_DISPLAY)
                .font_weight(FontWeight::BOLD)
                .text_xl()
                .child(tr(lang, message)),
        )
}

fn note(text: impl Into<SharedString>, theme: Theme) -> Div {
    div().text_sm().text_color(theme.muted).child(text.into())
}

/// The last lines of a running or failed job.
fn log(state: &AppModel, theme: Theme) -> Option<Div> {
    let lines = &state.ui.tailscale.log;
    (!lines.is_empty()).then(|| {
        div()
            .w_full()
            .p_3()
            .rounded(px(12.))
            .bg(theme.input)
            .font_family(FONT_MONO)
            .text_xs()
            .text_left()
            .children(lines.iter().map(|line| div().child(line.clone())))
    })
}

fn not_installed(state: &AppModel, model: &Entity<AppModel>, theme: Theme) -> AnyElement {
    let lang = state.lang();
    let installing = state.ui.tailscale.job == Some(Job::Installing);
    let label = tr(
        lang,
        if installing {
            "app.tailscale.installing"
        } else {
            "app.tailscale.install"
        },
    );
    let install = glow_button("tailscale-install", label, theme)
        .debug_selector(|| "tailscale-install".to_string());
    let install = if installing {
        install.opacity(0.5).cursor_default()
    } else {
        install.on_click(on_click(model, |m, cx| m.install_tailscale(cx)))
    };
    let failure = state
        .ui
        .tailscale
        .failure
        .as_ref()
        .map(|failure| match failure {
            Failure::ToolMissing(tool) => trf(lang, "app.tailscale.toolMissing", &[("tool", tool)]),
            Failure::Manual => tr(lang, "app.tailscale.manualInstall").to_string(),
            Failure::Failed(error) => trf(lang, "app.tailscale.installFailed", &[("error", error)]),
        });
    let download = failure.is_some().then(|| {
        button(
            "tailscale-download",
            tr(lang, "app.tailscale.downloadPage"),
            ButtonKind::Secondary,
            theme,
        )
        .on_click(|_, _, cx| cx.open_url(DOWNLOAD_PAGE))
    });
    status_card("app.tailscale.notFound", lang, theme)
        .child(note(tr(lang, "app.tailscale.notFoundHint"), theme))
        .child(install)
        .children(failure.map(|text| div().text_sm().text_color(theme.danger).child(text)))
        .children(log(state, theme))
        .children(download)
        .into_any_element()
}

fn refresh(state: &AppModel, model: &Entity<AppModel>, theme: Theme) -> impl IntoElement {
    let lang = state.lang();
    let button = button(
        "tailscale-refresh",
        tr(lang, "app.tailscale.refresh"),
        ButtonKind::Secondary,
        theme,
    )
    .debug_selector(|| "tailscale-refresh".to_string());
    if state.ui.tailscale.probing {
        button.opacity(0.4).cursor_default()
    } else {
        button.on_click(on_click(model, |m, cx| m.check_tailscale(cx)))
    }
}

fn stopped(state: &AppModel, detail: &str, model: &Entity<AppModel>, theme: Theme) -> AnyElement {
    let lang = state.lang();
    let opening = state.ui.tailscale.job == Some(Job::Opening);
    let label = tr(
        lang,
        if opening {
            "app.tailscale.opening"
        } else {
            "app.tailscale.open"
        },
    );
    let open =
        glow_button("tailscale-open", label, theme).debug_selector(|| "tailscale-open".to_string());
    let open = if opening {
        open.opacity(0.5).cursor_default()
    } else {
        open.on_click(on_click(model, |m, cx| m.open_tailscale(cx)))
    };
    let failure = state.ui.tailscale.failure.as_ref().map(|failure| {
        let error = match failure {
            Failure::Failed(error) => error.as_str(),
            Failure::ToolMissing(tool) => tool,
            Failure::Manual => "",
        };
        trf(lang, "app.tailscale.openFailed", &[("error", error)])
    });
    status_card("app.tailscale.stopped", lang, theme)
        .child(note(tr(lang, "app.tailscale.stoppedHint"), theme))
        // Tailscale's own words, such as "NeedsLogin".
        .child(
            div()
                .font_family(FONT_MONO)
                .text_xs()
                .child(detail.to_string()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .items_center()
                .gap_3()
                .mirror(lang.is_rtl())
                .child(open)
                .child(refresh(state, model, theme)),
        )
        .children(failure.map(|text| div().text_sm().text_color(theme.danger).child(text)))
        .children(log(state, theme))
        .into_any_element()
}

fn devices(
    state: &AppModel,
    snapshot: &Snapshot,
    peers: &[TailscalePeer],
    model: &Entity<AppModel>,
    theme: Theme,
) -> Div {
    let lang = state.lang();
    card(theme)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .mirror(lang.is_rtl())
                .child(heading(tr(lang, "app.tailscale.devices")))
                .child(refresh(state, model, theme)),
        )
        .child(note(tr(lang, "app.tailscale.peerHint"), theme))
        .children(state.ui.hint.map(|key| {
            div()
                .text_sm()
                .text_color(theme.danger)
                .child(tr(lang, key))
        }))
        .when(peers.is_empty(), |this| {
            this.child(note(tr(lang, "app.tailscale.noPeers"), theme))
        })
        .children(
            peers
                .iter()
                .enumerate()
                .map(|(index, peer)| peer_card(index, peer, state, snapshot, model, theme)),
        )
}

fn peer_card(
    index: usize,
    peer: &TailscalePeer,
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let rtl = lang.is_rtl();
    let send = state.ui.tailscale.sends.get(&peer.ip);
    let sending = snapshot
        .devices
        .iter()
        .filter(|d| d.host == peer.ip)
        .any(|d| state.ui.is_sending(snapshot, &d.fingerprint));
    let connecting = matches!(send, Some(PeerSend::Connecting { .. }));
    let ready = peer.online && !connecting && !sending;
    let os = match peer.os.as_str() {
        "windows" => "Windows",
        "linux" => "Linux",
        "android" => "Android",
        "macOS" | "darwin" => "macOS",
        "iOS" => "iOS",
        other => other,
    }
    .to_string();
    let label = tr(
        lang,
        if connecting {
            "app.tailscale.connecting"
        } else if sending {
            "app.sending"
        } else {
            "app.tailscale.send"
        },
    );
    let status = tr(
        lang,
        if peer.online {
            "app.tailscale.online"
        } else {
            "app.tailscale.offline"
        },
    );
    let button = glow_button(
        SharedString::from(format!("send-{}", peer.ip)),
        label,
        theme,
    )
    .px_3()
    .py_1()
    .debug_selector(move || format!("peer-send-{index}"));
    let ip = peer.ip.clone();
    let button = if ready {
        button.on_click({
            let model = model.clone();
            let ip = ip.clone();
            move |_, _, cx| {
                // Not also a click on the card.
                cx.stop_propagation();
                model.update(cx, |m, cx| m.send_to_tailscale(&ip, cx));
            }
        })
    } else {
        button.opacity(0.4).cursor_default()
    };

    div()
        .id(SharedString::from(format!("peer-{}", peer.ip)))
        .debug_selector(move || format!("peer-{index}"))
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded(px(16.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.raised)
        .when(!peer.online, |this| this.opacity(0.6))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .mirror(rtl)
                .child(
                    div()
                        .flex_none()
                        .size(px(8.))
                        .rounded_full()
                        .bg(if peer.online {
                            theme.success
                        } else {
                            theme.muted
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .child(peer.name.clone()),
                )
                .child(capsule(theme).child(os)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .mirror(rtl)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(FONT_MONO)
                        .text_xs()
                        .text_color(theme.muted)
                        .child(format!("{} · {status}", peer.ip)),
                )
                .child(button),
        )
        .children(match send {
            Some(PeerSend::Failed(error)) => Some(
                div()
                    .text_xs()
                    .text_color(theme.danger)
                    .child(error.clone()),
            ),
            _ => None,
        })
        .when(ready, |this| {
            this.cursor_pointer()
                .hover(|style| style.border_color(theme.accent))
                .on_click(on_click(model, move |m, cx| m.send_to_tailscale(&ip, cx)))
        })
        .into_any_element()
}
