//! Cards for transfers: live progress, then the result.

use super::components::{ButtonKind, Mirror as _, button, card, on_click, progress_bar};
use crate::app::AppModel;
use crate::format;
use crate::i18n::{Lang, tr, trf};
use crate::theme::Theme;
use gpui::{
    AnyElement, Bounds, Div, Entity, FontWeight, Hsla, PathBuilder, Pixels, SharedString, Window,
    canvas, div, point, prelude::*, px, uniform_list,
};
use localsend_core::engine::{Direction, FileState, Transfer, TransferFile, TransferState};
use ra_velocity_ui::FONT_DISPLAY;
use std::f32::consts::TAU;

const FILE_ROW: f32 = 40.;
/// Longer file lists scroll.
const VISIBLE_ROWS: usize = 5;

/// Text messages travel as a file named after their id.
fn is_sent_message(file: &TransferFile, direction: Direction) -> bool {
    direction == Direction::Outgoing && file.name == format!("{}.txt", file.id)
}

fn display_name(file: &TransferFile, direction: Direction, lang: Lang) -> String {
    if is_sent_message(file, direction) {
        tr(lang, "app.textMessage").to_string()
    } else {
        file.name.clone()
    }
}

fn element_id(kind: &str, session_id: &str) -> SharedString {
    format!("{kind}-{session_id}").into()
}

pub fn running(
    transfer: &Transfer,
    model: &Entity<AppModel>,
    lang: Lang,
    theme: Theme,
) -> AnyElement {
    let id = transfer.session_id.clone();
    let direction = transfer.direction;
    let key = match (transfer.direction, &transfer.state) {
        (Direction::Incoming, _) => "app.receivingFrom",
        (Direction::Outgoing, TransferState::Active) => "app.sendingTo",
        (Direction::Outgoing, _) => "app.waitingFor",
    };
    let title = trf(lang, key, &[("peer", &transfer.peer_alias)]);
    let overall = format::fraction(transfer.bytes_done, transfer.bytes_total, false);

    card(theme)
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .mirror(lang.is_rtl())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    button(
                        element_id("cancel", &id),
                        tr(lang, "general.cancel"),
                        ButtonKind::Danger,
                        theme,
                    )
                    .debug_selector(move || match direction {
                        Direction::Outgoing => "cancel-send".to_string(),
                        Direction::Incoming => "cancel-receive".to_string(),
                    })
                    .on_click(on_click(model, {
                        let id = id.clone();
                        move |m, cx| m.cancel(&id, cx)
                    })),
                ),
        )
        .child(div().flex().justify_center().child(ring(
            overall,
            format!("{}%", format::percent(overall)),
            theme,
        )))
        .child(
            progress_bar(overall, theme.accent, 12., theme)
                // Fills from the side reading starts on.
                .flex()
                .mirror(lang.is_rtl()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap_2()
                .mirror(lang.is_rtl())
                .text_xs()
                .text_color(theme.muted)
                .child(trf(
                    lang,
                    "app.progress",
                    &[
                        ("percent", &format::percent(overall).to_string()),
                        ("done", &format::bytes(transfer.bytes_done)),
                        ("total", &format::bytes(transfer.bytes_total)),
                    ],
                ))
                .child(trf(
                    lang,
                    "app.speed",
                    &[("speed", &format::bytes(transfer.bytes_per_second))],
                )),
        )
        .when(!transfer.files.is_empty(), |this| {
            this.child(file_progress(&id, transfer.files.len(), model, lang, theme))
        })
        .into_any_element()
}

/// The glowing circular progress of the prototype.
fn ring(fraction: f32, label: String, theme: Theme) -> Div {
    const SIDE: f32 = 112.;
    const WIDTH: f32 = 8.;
    let track = theme.input;
    let color = theme.accent;
    let arc = move |bounds: Bounds<Pixels>, turn: f32, color: Hsla, window: &mut Window| {
        let radius = px((SIDE - WIDTH) / 2.);
        let center = bounds.center();
        let at = |turn: f32| {
            let angle = turn * TAU - TAU / 4.;
            point(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            )
        };
        let mut path = PathBuilder::stroke(px(WIDTH));
        path.move_to(at(0.));
        // Two halves: one arc cannot describe a full circle.
        for end in [turn.min(0.5), turn] {
            path.arc_to(point(radius, radius), px(0.), false, true, at(end));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    };
    div()
        .relative()
        .size(px(SIDE))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    arc(bounds, 1., track, window);
                    if fraction > 0.001 {
                        arc(bounds, fraction.min(1.), color, window);
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .child(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .font_family(FONT_DISPLAY)
                .text_2xl()
                .font_weight(FontWeight::BOLD)
                .child(label),
        )
}

/// A scrolling list that only builds the rows in view.
fn file_progress(
    session_id: &str,
    count: usize,
    model: &Entity<AppModel>,
    lang: Lang,
    theme: Theme,
) -> AnyElement {
    let session = session_id.to_string();
    let model = model.clone();
    uniform_list(
        element_id("files", session_id),
        count,
        move |range, _, cx| {
            let Some(snapshot) = model.read(cx).snapshot() else {
                return Vec::new();
            };
            let Some(transfer) = snapshot.transfers.iter().find(|t| t.session_id == session) else {
                return Vec::new();
            };
            range
                .filter_map(|index| transfer.files.get(index))
                .map(|file| {
                    let done = file.state == FileState::Done;
                    let fraction = format::fraction(file.bytes, file.size, done);
                    let (status, color) = match &file.state {
                        FileState::Queued => (tr(lang, "app.waiting").to_string(), theme.accent),
                        FileState::Skipped => {
                            (tr(lang, "general.skipped").to_string(), theme.muted)
                        }
                        FileState::Failed(_) => (tr(lang, "app.failed").to_string(), theme.danger),
                        FileState::Done => ("100%".to_string(), theme.success),
                        FileState::Transferring => {
                            (format!("{}%", format::percent(fraction)), theme.accent)
                        }
                    };
                    div()
                        .h(px(FILE_ROW))
                        .w_full()
                        .align_text(lang.is_rtl())
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .gap_3()
                                .mirror(lang.is_rtl())
                                .text_xs()
                                .child(div().flex_1().min_w_0().truncate().child(display_name(
                                    file,
                                    transfer.direction,
                                    lang,
                                )))
                                .child(div().flex_none().text_color(theme.muted).child(trf(
                                    lang,
                                    "app.ofSize",
                                    &[
                                        ("done", &format::bytes(file.bytes)),
                                        ("total", &format::bytes(file.size)),
                                    ],
                                )))
                                .child(div().flex_none().child(status)),
                        )
                        .child(
                            progress_bar(fraction, color, 3., theme)
                                .flex()
                                .mirror(lang.is_rtl()),
                        )
                })
                .collect()
        },
    )
    .w_full()
    .h(px(FILE_ROW * count.min(VISIBLE_ROWS) as f32))
    .into_any_element()
}

pub fn finished(
    transfer: &Transfer,
    model: &Entity<AppModel>,
    lang: Lang,
    theme: Theme,
) -> AnyElement {
    let id = transfer.session_id.clone();
    let incoming = transfer.direction == Direction::Incoming;
    let done: Vec<_> = transfer
        .files
        .iter()
        .filter(|f| f.state == FileState::Done)
        .collect();
    let peer = &transfer.peer_alias;

    let named = |key| trf(lang, key, &[("peer", peer)]);
    let (title, color) = match &transfer.state {
        TransferState::Completed => {
            let title = match done.as_slice() {
                [only] if is_sent_message(only, transfer.direction) => named("app.sentMessage"),
                _ => {
                    let key = if incoming {
                        "app.receivedFiles"
                    } else {
                        "app.sentFiles"
                    };
                    let size = done.iter().map(|f| f.size).sum();
                    trf(
                        lang,
                        key,
                        &[
                            ("peer", peer),
                            ("n", &done.len().to_string()),
                            ("size", &format::bytes(size)),
                        ],
                    )
                }
            };
            (title, theme.success)
        }
        TransferState::Declined if incoming => (named("app.youDeclined"), theme.muted),
        TransferState::Declined => (named("app.peerDeclined"), theme.muted),
        TransferState::Cancelled => (named("app.transferCancelled"), theme.muted),
        TransferState::Failed(error) => (
            trf(
                lang,
                "app.transferFailed",
                &[("peer", peer), ("error", error)],
            ),
            theme.danger,
        ),
        // Unfinished states are shown by `running`.
        _ => (named("app.transfer"), theme.muted),
    };
    // Why each file failed, for the first few.
    let errors = transfer
        .files
        .iter()
        .filter_map(|f| match &f.state {
            FileState::Failed(error) if transfer.state != TransferState::Cancelled => Some(
                format!("{}: {error}", display_name(f, transfer.direction, lang)),
            ),
            _ => None,
        })
        .take(3)
        .map(|line| div().text_xs().text_color(theme.muted).child(line));
    let saved = match done.as_slice() {
        [file] => file.path.as_ref().map(|path| {
            trf(
                lang,
                "app.savedTo",
                &[("path", &path.display().to_string())],
            )
        }),
        _ => None,
    };

    card(theme)
        .border_color(color)
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .mirror(lang.is_rtl())
                .child(div().flex_none().size(px(8.)).rounded_full().bg(color))
                .child(div().flex_1().min_w_0().child(title))
                .child(
                    button(
                        element_id("dismiss", &id),
                        tr(lang, "app.dismiss"),
                        ButtonKind::Secondary,
                        theme,
                    )
                    .on_click(on_click(model, move |m, cx| m.dismiss_transfer(&id, cx))),
                ),
        )
        .children(saved.map(|line| div().text_xs().text_color(theme.muted).child(line)))
        .children(errors)
        .into_any_element()
}
