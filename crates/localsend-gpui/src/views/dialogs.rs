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
    let sweep = phase(0., 0.55);
    let mark = div()
        .relative()
        .overflow_hidden()
        .size(px(110.))
        .rounded(px(24.))
        .child(ra_velocity_ui::logo(theme.dark, px(110.)))
        .when(sweep < 1., |d| {
            d.child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(px(150. * sweep - 40.))
                    .w(px(40.))
                    .bg(gpui::linear_gradient(
                        90.,
                        gpui::linear_color_stop(gpui::transparent_black(), 0.),
                        gpui::linear_color_stop(gpui::white().opacity(0.32), 1.),
                    )),
            )
        });
    let title = div()
        .flex()
        .mirror(lang.is_rtl())
        .justify_center()
        .flex_wrap()
        .gap_2()
        .font_family(ra_velocity_ui::FONT_DISPLAY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_2xl()
        .children(
            tr(lang, "app.newYear")
                .split_whitespace()
                .enumerate()
                .map(|(i, word)| {
                    div()
                        .opacity(phase(0.3 + i as f32 * 0.09, 0.32))
                        .child(word)
                }),
        );
    let confetti = (0..20).map(|i| {
        let p = phase(0.53 + (i % 5) as f32 * 0.04, 1.1);
        let v = (i % 7) as f32 * 12. + 100.;
        let x = (if i % 2 == 0 { 1. } else { -1. }) * (65. + (i * 37 % 125) as f32);
        div()
            .absolute()
            .left(px(196. + x * p))
            .top(px(78. - v * p + 260. * p * p))
            .w(px(4.))
            .h(px(7.))
            .rounded_sm()
            .bg([theme.accent, theme.accent2, theme.success][i % 3])
            .opacity((1. - p) * p * 4.)
    });
    let panel = card(theme)
        .relative()
        .overflow_hidden()
        .items_center()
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
        .child(title)
        .child(
            div()
                .text_xl()
                .text_color(theme.accent)
                .opacity(phase(0.65, 0.25))
                .child(year.to_string()),
        )
        .when(t < 1.8, |d| d.children(confetti))
        .child(
            button(
                "dismiss-year",
                tr(lang, "app.dismiss"),
                ButtonKind::Secondary,
                theme,
            )
            .on_click(on_click(model, |m, cx| {
                m.ui.celebration = None;
                cx.notify();
            })),
        );
    backdrop(panel.into_any_element(), theme)
}
