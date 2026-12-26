//! The History tab: everything sent and received, newest first.

use super::components::{ButtonKind, Mirror as _, button, card, on_click};
use crate::app::{AppModel, Copied};
use crate::format;
use crate::i18n::{Lang, tr, trf};
use crate::theme::Theme;
use gpui::{AnyElement, Entity, FontWeight, SharedString, div, prelude::*, px, uniform_list};
use localsend_core::engine::Snapshot;
use localsend_core::storage::{HistoryDirection, HistoryEntry};
use ra_velocity_ui::{FONT_DISPLAY, icon};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

/// Every row has this height, as `uniform_list` requires.
const ROW: f32 = 112.;
/// Enough of a message to fill its one line.
const NAME_PREVIEW: usize = 200;

pub fn screen(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let count = snapshot.history.entries.len();
    let filter = state.ui.history_filter;
    let shown: Vec<usize> = snapshot
        .history
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| filter.is_none_or(|f| e.direction == f))
        .map(|(index, _)| index)
        .collect();
    let chips = [
        (None, "filter-all", "All"),
        (
            Some(HistoryDirection::Sent),
            "filter-sent",
            tr(lang, "app.sent"),
        ),
        (
            Some(HistoryDirection::Received),
            "filter-received",
            tr(lang, "app.received"),
        ),
    ]
    .map(|(value, id, label)| {
        let kind = if value == filter {
            ButtonKind::Primary
        } else {
            ButtonKind::Secondary
        };
        button(id, label, kind, theme)
            .on_click(on_click(model, move |m, cx| m.filter_history(value, cx)))
    });
    let confirm = state.ui.confirm_clear && count > 0;

    let header = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .mirror(lang.is_rtl())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(FONT_DISPLAY)
                .text_xl()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr(lang, "receiveHistoryPage.title")),
        )
        // Confirm comes first, so that a double click cannot reach it.
        .when(confirm, |this| {
            this.child(
                button(
                    "history-confirm",
                    tr(lang, "general.confirm"),
                    ButtonKind::Danger,
                    theme,
                )
                .debug_selector(|| "history-confirm".to_string())
                .on_click(on_click(model, |m, cx| m.clear_history(cx))),
            )
            .child(
                button(
                    "history-keep",
                    tr(lang, "general.cancel"),
                    ButtonKind::Secondary,
                    theme,
                )
                .on_click(on_click(model, |m, cx| m.ask_to_clear_history(false, cx))),
            )
        })
        .when(!confirm && count > 0, |this| {
            this.child(
                button(
                    "history-clear",
                    tr(lang, "dialogs.historyClearDialog.title"),
                    ButtonKind::Secondary,
                    theme,
                )
                .debug_selector(|| "history-clear".to_string())
                .on_click(on_click(model, |m, cx| m.ask_to_clear_history(true, cx))),
            )
        });

    div()
        .w_full()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(header)
        .child(div().flex().gap_2().mirror(lang.is_rtl()).children(chips))
        .when(confirm, |this| {
            this.child(
                div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(tr(lang, "dialogs.historyClearDialog.content")),
            )
        })
        .child(if count == 0 {
            card(theme)
                .child(
                    div()
                        .text_color(theme.muted)
                        .child(tr(lang, "receiveHistoryPage.empty")),
                )
                .into_any_element()
        } else {
            list(shown, model, theme)
        })
        .into_any_element()
}

/// `shown` holds the positions of the entries that pass the filter.
fn list(shown: Vec<usize>, model: &Entity<AppModel>, theme: Theme) -> AnyElement {
    let model = model.clone();
    uniform_list("history", shown.len(), move |range, _, cx| {
        let state = model.read(cx);
        let Some(snapshot) = state.snapshot() else {
            return Vec::new();
        };
        let lang = state.lang();
        range
            .filter_map(|row| {
                let index = *shown.get(row)?;
                Some((row, snapshot.history.entries.get(index)?))
            })
            .map(|(index, entry)| row(index, entry, state.ui.copied, &model, lang, theme))
            .collect()
    })
    .w_full()
    .flex_1()
    .min_h_0()
    .into_any_element()
}

fn row(
    index: usize,
    entry: &HistoryEntry,
    copied: Option<Copied>,
    model: &Entity<AppModel>,
    lang: Lang,
    theme: Theme,
) -> AnyElement {
    let direction = match entry.direction {
        HistoryDirection::Sent => tr(lang, "app.sent"),
        HistoryDirection::Received => tr(lang, "app.received"),
    };
    let name = if entry.is_message {
        let line = entry.file_name.trim().lines().next().unwrap_or_default();
        line.chars().take(NAME_PREVIEW).collect()
    } else {
        entry.file_name.clone()
    };
    let (status, color) = match &entry.error {
        _ if entry.cancelled => (tr(lang, "app.cancelled").to_string(), theme.muted),
        None => (tr(lang, "app.completed").to_string(), theme.success),
        Some(error) => {
            let error = match error.as_str() {
                HistoryEntry::DECLINED => tr(lang, "app.declined"),
                other => other,
            };
            (
                trf(lang, "app.failedWith", &[("error", error)]),
                theme.danger,
            )
        }
    };
    let details = format!(
        "{} · {} · {}",
        format::bytes(entry.size),
        entry.peer_alias,
        format::timestamp(entry.timestamp)
    );

    let id = |action: &str| SharedString::from(format!("history-{action}-{}", entry.id));
    let action = |name: &'static str, label: &'static str| {
        button(id(name), tr(lang, label), ButtonKind::Secondary, theme)
            .debug_selector(move || format!("history-{name}-{index}"))
    };
    // Only for files that are still there.
    let file = entry.path.clone().filter(|path| path.exists());
    let open = file.clone().map(|path| {
        action("open", "general.open").on_click(move |_, _, cx| cx.open_with_system(&path))
    });
    let reveal = file.map(|path| {
        action("reveal", "receiveHistoryPage.entryActions.showInFolder")
            .on_click(move |_, _, cx| cx.reveal_path(&path))
    });
    let copy = entry.is_message.then(|| {
        let mut hasher = DefaultHasher::new();
        entry.id.hash(&mut hasher);
        let what = Copied::History(hasher.finish());
        let label = if copied == Some(what) {
            "app.copied"
        } else {
            "app.copyText"
        };
        let text = entry.file_name.clone();
        action("copy", label).on_click(on_click(model, move |m, cx| m.copy(what, text.clone(), cx)))
    });
    let delete = {
        let entry_id = entry.id.clone();
        action("delete", "general.delete").on_click(on_click(model, move |m, cx| {
            m.remove_history_entry(&entry_id, cx)
        }))
    };

    div()
        .h(px(ROW))
        .w_full()
        .align_text(lang.is_rtl())
        .py_1()
        .child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .gap_1()
                .px_4()
                .rounded(px(16.))
                .border_1()
                .border_color(theme.rim)
                .bg(theme.surface)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .mirror(lang.is_rtl())
                        .child(icon(
                            match entry.direction {
                                HistoryDirection::Sent => "arrow-up-right",
                                HistoryDirection::Received => "arrow-down-left",
                            },
                            15.,
                            theme.accent,
                        ))
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.muted)
                                .child(direction),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        ),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted)
                        .child(details),
                )
                .child(div().truncate().text_xs().text_color(color).child(status))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .mirror(lang.is_rtl())
                        .children(open)
                        .children(reveal)
                        .children(copy)
                        .child(delete),
                ),
        )
        .into_any_element()
}
