//! Questions that block the window: accept a transfer, or enter a PIN.

use super::components::{ButtonKind, Mirror as _, button, card, checkbox, on_click};
use crate::app::{AppModel, pending_request, pin_request};
use crate::format;
use crate::i18n::{tr, trf};
use crate::theme::Theme;
use gpui::{
    AnyElement, Entity, FocusHandle, FontWeight, KeyDownEvent, SharedString, Window, div,
    prelude::*, px, uniform_list,
};
use localsend_core::engine::{Snapshot, Transfer};
use localsend_core::model::discovery::DeviceType;

const FILE_ROW: f32 = 32.;
const VISIBLE_ROWS: usize = 6;
const MAX_PIN: usize = 64;

/// The dialog to show, if any. A PIN goes first: the user just asked to send.
pub fn current(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    pin_focus: &FocusHandle,
    theme: Theme,
) -> Option<AnyElement> {
    if let Some(transfer) = pin_request(snapshot) {
        return Some(backdrop(
            pin(state, transfer, model, pin_focus, theme),
            theme,
        ));
    }
    let (request, total) = pending_request(snapshot);
    request.map(|transfer| {
        backdrop(
            approval(state, snapshot, transfer, total, model, theme),
            theme,
        )
    })
}

fn backdrop(content: AnyElement, theme: Theme) -> AnyElement {
    div()
        .id("backdrop")
        .absolute()
        .inset_0()
        // The title bar stays usable.
        .top(px(49.))
        // Nothing underneath reacts to the mouse.
        .occlude()
        .bg(theme.scrim)
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .min_h_full()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .child(div().w_full().max_w(px(460.)).child(content)),
        )
        .into_any_element()
}

fn approval(
    state: &AppModel,
    snapshot: &Snapshot,
    transfer: &Transfer,
    total: usize,
    model: &Entity<AppModel>,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let id = transfer.session_id.clone();
    // Without TLS a fingerprint is only a claim.
    let favorite = snapshot.settings.https
        && transfer.peer_fingerprint.as_ref().is_some_and(|print| {
            snapshot
                .favorites
                .devices
                .iter()
                .any(|f| f.fingerprint.eq_ignore_ascii_case(print))
        });
    let from = transfer.peer.as_ref().map(|peer| {
        let kind = tr(
            lang,
            match peer.device_type {
                Some(DeviceType::Mobile) => "app.kind.phone",
                Some(DeviceType::Desktop) => "app.kind.computer",
                Some(DeviceType::Web) => "app.kind.browser",
                Some(DeviceType::Headless) => "app.kind.headless",
                Some(DeviceType::Server) => "app.kind.server",
                None => "app.kind.unknown",
            },
        );
        match &peer.device_model {
            Some(model) => trf(
                lang,
                "app.peerModelAt",
                &[("kind", kind), ("model", model), ("ip", &peer.ip)],
            ),
            None => trf(lang, "app.peerAt", &[("kind", kind), ("ip", &peer.ip)]),
        }
    });

    let selected = state.ui.selected_ids(transfer);
    let selected_bytes = transfer
        .files
        .iter()
        .filter(|f| state.ui.is_selected(&id, &f.id))
        .fold(0u64, |sum, f| sum.saturating_add(f.size));
    let is_message = transfer.message.is_some();
    let can_accept = is_message || !selected.is_empty();

    let body = match &transfer.message {
        Some(message) => div()
            .id("request-message")
            .max_h(px(160.))
            .overflow_y_scroll()
            .p_3()
            .rounded(px(14.))
            .bg(theme.raised)
            .child(message.chars().take(1000).collect::<String>())
            .into_any_element(),
        None => {
            let toggle = if selected.len() == transfer.files.len() {
                tr(lang, "app.selectNone")
            } else {
                tr(lang, "app.selectAll")
            };
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .mirror(lang.is_rtl())
                        .text_sm()
                        .child(trf(
                            lang,
                            "app.selected",
                            &[
                                ("selected", &selected.len().to_string()),
                                ("total", &transfer.files.len().to_string()),
                                ("size", &format::bytes(selected_bytes)),
                            ],
                        ))
                        .child(
                            button("toggle-all", toggle, ButtonKind::Secondary, theme).on_click(
                                on_click(model, {
                                    let id = id.clone();
                                    move |m, cx| m.toggle_all(&id, cx)
                                }),
                            ),
                        ),
                )
                .child(file_choice(
                    &id,
                    transfer.files.len(),
                    model,
                    lang.is_rtl(),
                    theme,
                ))
                .into_any_element()
        }
    };

    let accept = button(
        "accept",
        tr(lang, "general.accept"),
        ButtonKind::Primary,
        theme,
    );
    let accept = if can_accept {
        accept.on_click(on_click(model, {
            let id = id.clone();
            move |m, cx| m.accept(&id, cx)
        }))
    } else {
        accept.opacity(0.4).cursor_default()
    };

    card(theme)
        .bg(theme.sheet)
        .child(
            div()
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .child(transfer.peer_alias.clone()),
        )
        .child(div().text_color(theme.muted).child(tr(
            lang,
            if is_message {
                "app.wantsMessage"
            } else {
                "app.wantsFiles"
            },
        )))
        .child(
            div()
                .flex()
                .flex_col()
                .text_sm()
                .children(from)
                .child(if favorite {
                    div()
                        .text_color(theme.success)
                        .child(tr(lang, "app.isFavorite"))
                } else {
                    div()
                        .text_color(theme.muted)
                        .child(tr(lang, "app.notFavorite"))
                }),
        )
        .child(body)
        .when(total > 1, |this| {
            this.child(div().text_xs().text_color(theme.muted).child(trf(
                lang,
                "app.moreWaiting",
                &[("n", &(total - 1).to_string())],
            )))
        })
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .mirror(lang.is_rtl())
                .child(
                    button(
                        "decline",
                        tr(lang, "general.decline"),
                        ButtonKind::Secondary,
                        theme,
                    )
                    .on_click(on_click(model, move |m, cx| m.decline(&id, cx))),
                )
                .child(accept),
        )
        .into_any_element()
}

fn file_choice(
    session_id: &str,
    count: usize,
    model: &Entity<AppModel>,
    rtl: bool,
    theme: Theme,
) -> AnyElement {
    let session = session_id.to_string();
    let model = model.clone();
    let list_id: SharedString = format!("choice-{session_id}").into();
    uniform_list(list_id, count, move |range, _, cx| {
        let state = model.read(cx);
        let Some(snapshot) = state.snapshot() else {
            return Vec::new();
        };
        let Some(transfer) = snapshot.transfers.iter().find(|t| t.session_id == session) else {
            return Vec::new();
        };
        range
            .filter_map(|index| transfer.files.get(index).map(|file| (index, file)))
            .map(|(index, file)| {
                let checked = state.ui.is_selected(&session, &file.id);
                let file_id = file.id.clone();
                let session = session.clone();
                div()
                    .id(("file", index))
                    .h(px(FILE_ROW))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mirror(rtl)
                    .align_text(rtl)
                    .px_1()
                    .rounded(px(14.))
                    .text_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.raised))
                    .child(checkbox(checked, theme))
                    .child(div().flex_1().min_w_0().truncate().child(file.name.clone()))
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.muted)
                            .child(format::bytes(file.size)),
                    )
                    .on_click(on_click(&model, move |m, cx| {
                        m.toggle_file(&session, &file_id, cx)
                    }))
            })
            .collect()
    })
    .w_full()
    .h(px(FILE_ROW * count.min(VISIBLE_ROWS) as f32))
    .into_any_element()
}

fn pin(
    state: &AppModel,
    transfer: &Transfer,
    model: &Entity<AppModel>,
    focus: &FocusHandle,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let id = transfer.session_id.clone();
    let typed = state.ui.pin.chars().count();
    let field = div()
        .id("pin-field")
        .track_focus(focus)
        .w_full()
        .h(px(40.))
        .flex()
        .items_center()
        .mirror(lang.is_rtl())
        .px_3()
        .rounded(px(14.))
        .border_1()
        .border_color(theme.border)
        .focus(|style| style.border_color(theme.accent))
        .cursor_text()
        .overflow_hidden()
        .child(if typed == 0 {
            div().text_color(theme.muted).child(tr(lang, "app.typePin"))
        } else {
            div().child("•".repeat(typed))
        })
        .on_key_down({
            let model = model.clone();
            let id = id.clone();
            move |event: &KeyDownEvent, _: &mut Window, cx| {
                model.update(cx, |m, cx| type_pin(m, &id, event, cx));
                cx.stop_propagation();
            }
        });

    card(theme)
        .bg(theme.sheet)
        .child(
            div()
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .child(tr(lang, "app.pinRequired")),
        )
        .child(div().text_color(theme.muted).child(trf(
            lang,
            "app.pinPrompt",
            &[("peer", &transfer.peer_alias)],
        )))
        .child(field)
        .when(state.ui.is_wrong_pin(&id), |this| {
            this.child(
                div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(tr(lang, "app.wrongPin")),
            )
        })
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .mirror(lang.is_rtl())
                .child(
                    button(
                        "pin-cancel",
                        tr(lang, "general.cancel"),
                        ButtonKind::Secondary,
                        theme,
                    )
                    .on_click(on_click(model, {
                        let id = id.clone();
                        move |m, cx| m.cancel(&id, cx)
                    })),
                )
                .child(
                    button(
                        "pin-submit",
                        tr(lang, "app.sendPin"),
                        ButtonKind::Primary,
                        theme,
                    )
                    .on_click(on_click(model, move |m, cx| m.submit_pin(&id, cx))),
                ),
        )
        .into_any_element()
}

fn type_pin(
    model: &mut AppModel,
    session_id: &str,
    event: &KeyDownEvent,
    cx: &mut gpui::Context<AppModel>,
) {
    let key = &event.keystroke;
    let room = MAX_PIN.saturating_sub(model.ui.pin.chars().count());
    match key.key.as_str() {
        "enter" => model.submit_pin(session_id, cx),
        "backspace" => {
            model.ui.pin.pop();
        }
        "v" if key.modifiers.secondary(cx) => {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                let pasted = text.trim().chars().filter(|c| !c.is_control()).take(room);
                model.ui.pin.extend(pasted);
            }
        }
        _ => {
            if let Some(typed) = &key.key_char {
                // AltGr arrives as Ctrl+Alt and still types a character.
                if !key.modifiers.platform && key.modifiers.control == key.modifiers.alt {
                    let typed = typed.chars().filter(|c| !c.is_control()).take(room);
                    model.ui.pin.extend(typed);
                }
            }
        }
    }
    cx.notify();
}

pub fn celebrate(
    model: &Entity<AppModel>,
    focus: &FocusHandle,
    theme: Theme,
    lang: crate::i18n::Lang,
    year: i16,
    t: f32,
) -> AnyElement {
    let phase = |start: f32, length: f32| ((t - start) / length).clamp(0., 1.);

    let ease = |p: f32| 1. - (1. - p).powi(3);
    let enter = ease(phase(0., 0.24));
    let reveal = ease(phase(0.38, 0.46));
    let sweep = phase(0.14, 0.57);
    // The zero-width anchor is at the logo's center regardless of card width or direction.
    let sparks = [-1., 1.].into_iter().flat_map(|side| {
        (0..13).map(move |i| {
            let p = phase(0.43 + (i % 3) as f32 * 0.053, 1.06);
            let angle = (i as f32 - 6.) * 0.116;
            let radius = 36. + (104. + (i * 17 % 45) as f32) * ease(p);
            let size = if i % 3 == 0 { 6. } else { 3. };
            div()
                .absolute()
                .left(px(side * radius * angle.cos() - size / 2.))
                .top(px(radius * angle.sin() * 0.67 + 12. * p * p - size / 2.))
                .size(px(size))
                .rounded_full()
                .bg([theme.accent, theme.accent2, theme.success][i % 3])
                .opacity((p * 6.).min(1.) * (1. - p * p))
        })
    });
    let mark = div()
        .relative()
        .size(px(112.))
        .flex()
        .items_center()
        .justify_center()
        .when((0.43..YEAR_DURATION).contains(&t), |d| {
            d.child(div().relative().size(px(0.)).children(sparks))
        })
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(26.))
                .overflow_hidden()
                .child(ra_velocity_ui::logo(theme.dark, px(112.)))
                .when(sweep > 0. && sweep < 1., |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(-36.))
                            .h(px(184.))
                            .left(px(-96. + 304. * sweep))
                            .w(px(92.))
                            .flex()
                            .children([false, true].map(|trail| {
                                let clear = gpui::transparent_black();
                                let bright = gpui::white().opacity(0.39);
                                let (a, b) = if trail {
                                    (bright, clear)
                                } else {
                                    (clear, bright)
                                };
                                div().w(px(46.)).h_full().bg(gpui::linear_gradient(
                                    90.,
                                    gpui::linear_color_stop(a, 0.),
                                    gpui::linear_color_stop(b, 1.),
                                ))
                            })),
                    )
                }),
        );
    let greeting = tr(lang, "app.newYear");
    // DirectWrite uses an LTR paragraph by default. Bind terminal
    // punctuation to the RTL run so it stays at the visual end.
    let greeting = if lang.is_rtl() {
        format!("{greeting}\u{200f}")
    } else {
        greeting.to_owned()
    };
    let title = div()
        .relative()
        .top(px(14. * (1. - reveal)))
        .opacity(reveal)
        .w_full()
        .text_center()
        .font_family(ra_velocity_ui::FONT_DISPLAY)
        .font_weight(FontWeight::BOLD)
        .text_size(px(if greeting.chars().count() > 17 {
            32.
        } else {
            36.
        }))
        .line_height(px(46.))
        .text_color(theme.text)
        .child(greeting);
    let rule = || div().w(px(48.)).h(px(1.)).bg(theme.accent.opacity(0.48));
    let date = div()
        .flex()
        .items_center()
        .gap_4()
        .opacity(ease(phase(0.61, 0.39)))
        .child(rule())
        .child(
            div()
                .text_size(px(22.))
                .line_height(px(30.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.accent)
                .child(year.to_string()),
        )
        .child(rule());
    let close = div()
        .id("dismiss-year")
        .absolute()
        .right(px(12.))
        .top(px(12.))
        .size(px(36.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .role(gpui::Role::Button)
        .aria_label(tr(lang, "app.dismiss"))
        .cursor_pointer()
        .hover(|s| s.bg(theme.raised))
        .child(ra_velocity_ui::icon("x", 18., theme.secondary))
        .on_click(on_click(model, |m, cx| {
            m.ui.celebration = None;
            cx.notify();
        }));
    let panel = card(theme)
        .relative()
        .top(px(18. * (1. - enter)))
        .opacity(enter)
        .overflow_hidden()
        .items_center()
        .py(px(42.))
        .gap_0()
        .bg(theme.sheet)
        .id("new-year")
        .track_focus(focus)
        .on_key_down({
            let model = model.clone();
            move |event, _, cx| {
                if event.keystroke.key == "escape" {
                    model.update(cx, |m, cx| {
                        m.ui.celebration = None;
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            }
        })
        .child(mark)
        .child(div().h(px(24.)))
        .child(title)
        .child(div().h(px(12.)))
        .child(date)
        .child(close);
    backdrop(panel.into_any_element(), theme)
}
pub const YEAR_DURATION: f32 = 1.60;
