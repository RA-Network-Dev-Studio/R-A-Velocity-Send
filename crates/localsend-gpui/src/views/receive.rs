//! The Receive screen: what is happening now, above who this device is.

use super::components::{ButtonKind, button, card, on_click};
use super::logo::logo;
use super::transfers;
use crate::app::{AppModel, Copied, Message};
use crate::format;
use crate::i18n::{Lang, tr, trf};
use crate::theme::Theme;
use gpui::{AnyElement, Entity, FontWeight, div, prelude::*, px};
use localsend_core::engine::{Direction, ServerStatus, Snapshot, TransferState};
use localsend_core::settings::QuickSave;

/// Longer messages are cut on screen. Copying always takes the whole text.
const MESSAGE_PREVIEW: usize = 4000;

pub fn screen(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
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
    let running = visible(false).map(|t| transfers::running(t, model, lang, theme));
    let finished = visible(true).map(|t| transfers::finished(t, model, lang, theme));

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_3()
        .children(running)
        .children(messages)
        .children(finished)
        .child(identity(state, snapshot, model, theme))
        .into_any_element()
}

fn identity(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let settings = &snapshot.settings;
    let copy_label = |what: Copied, label: &'static str| {
        if state.ui.copied == Some(what) {
            tr(lang, "app.copied")
        } else {
            label
        }
    };

    let headline = match snapshot.server {
        ServerStatus::Running { .. } => tr(lang, "app.readyAs"),
        _ => tr(lang, "app.notReceiving"),
    };
    let alias = settings.alias.clone();
    let addresses = if snapshot.local_ips.is_empty() {
        tr(lang, "app.noNetwork").to_string()
    } else {
        snapshot
            .local_ips
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let port = match snapshot.server {
        ServerStatus::Running { port } => port,
        _ => settings.port,
    };
    let fingerprint = snapshot.fingerprint.clone();

    let detail = |label: &'static str, value: String| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .child(div().text_xs().text_color(theme.muted).child(label))
            .child(div().text_center().child(value))
    };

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
            .flex_1()
            .py_1()
            .rounded_md()
            .text_sm()
            .text_center()
            .cursor_pointer()
            .when(selected, |this| {
                this.bg(theme.accent).text_color(theme.on_accent)
            })
            .when(!selected, |this| this.hover(|style| style.opacity(0.7)))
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

    card(theme)
        .items_center()
        .py_6()
        .child(logo(theme.dark, px(88.)))
        .child(div().text_color(theme.muted).child(headline))
        .child(
            div()
                .w_full()
                .text_3xl()
                .font_weight(FontWeight::BOLD)
                .text_center()
                .child(alias.clone()),
        )
        .child(
            button(
                "copy-alias",
                copy_label(Copied::Alias, tr(lang, "app.copyName")),
                ButtonKind::Secondary,
                theme,
            )
            .on_click(on_click(model, move |m, cx| {
                m.copy(Copied::Alias, alias.clone(), cx)
            })),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap_6()
                .child(detail(tr(lang, "app.ipAddress"), addresses))
                .child(detail(tr(lang, "app.port"), port.to_string())),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .text_color(theme.muted)
                        .child(trf(
                            lang,
                            "app.fingerprint",
                            &[("value", &format::short_fingerprint(&fingerprint))],
                        )),
                )
                .child(
                    button(
                        "copy-fingerprint",
                        copy_label(Copied::Fingerprint, tr(lang, "general.copy")),
                        ButtonKind::Secondary,
                        theme,
                    )
                    .on_click(on_click(model, move |m, cx| {
                        m.copy(Copied::Fingerprint, fingerprint.clone(), cx)
                    })),
                ),
        )
        .child(
            div()
                .w_full()
                .max_w(px(360.))
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .pt_3()
                .child(div().text_sm().child(tr(lang, "general.quickSave")))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .gap_1()
                        .p_1()
                        .rounded_lg()
                        .bg(theme.raised)
                        .children(modes),
                )
                .child(
                    div()
                        .text_xs()
                        .text_center()
                        .text_color(theme.muted)
                        .child(explanation),
                ),
        )
        .into_any_element()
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
