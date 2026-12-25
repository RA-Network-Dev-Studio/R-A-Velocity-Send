//! The Send screen: outgoing transfers, what is queued, and who can get it.

use super::components::{ButtonKind, button, card, on_click};
use super::text_input::{Submit, TextInput};
use super::transfers;
use crate::app::{AppModel, Probe};
use crate::devices::{Recipient, recipients};
use crate::format;
use crate::i18n::{Lang, tr, trf};
use crate::staging::{Info, Item, Kind};
use crate::theme::Theme;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, AppContext as _, Context, Div, Entity,
    Focusable as _, FontWeight, SharedString, div, prelude::*, pulsating_between, px, uniform_list,
};
use localsend_core::engine::{Direction, SendItem, Snapshot};
use std::time::Duration;

const ITEM_ROW: f32 = 44.;
/// Longer queues scroll.
const VISIBLE_ITEMS: usize = 6;

/// The text fields, which keep their content while other tabs are shown.
pub struct Inputs {
    composer: Entity<TextInput>,
    address: Entity<TextInput>,
}

impl Inputs {
    pub fn new<V: 'static>(model: &Entity<AppModel>, cx: &mut Context<V>) -> Self {
        let lang = model.read(cx).lang();
        let composer = cx.new(|cx| TextInput::new(tr(lang, "app.composerHint"), true, cx));
        let address = cx.new(|cx| TextInput::new(tr(lang, "app.addressHint"), false, cx));
        cx.subscribe(&composer, {
            let model = model.clone();
            move |_, composer, _: &Submit, cx| add_message(&composer, &model, cx)
        })
        .detach();
        cx.subscribe(&address, {
            let model = model.clone();
            move |_, address, _: &Submit, cx| connect(&address, &model, cx)
        })
        .detach();
        Self { composer, address }
    }

    pub fn localize(&self, lang: Lang, cx: &mut App) {
        self.composer.update(cx, |input, cx| {
            input.set_placeholder(tr(lang, "app.composerHint"), cx)
        });
        self.address.update(cx, |input, cx| {
            input.set_placeholder(tr(lang, "app.addressHint"), cx)
        });
    }
}

fn add_message(composer: &Entity<TextInput>, model: &Entity<AppModel>, cx: &mut App) {
    let text = composer.read(cx).text().to_string();
    if model.update(cx, |m, cx| m.add_text(&text, cx)) {
        composer.update(cx, |input, cx| input.clear(cx));
    }
}

fn connect(address: &Entity<TextInput>, model: &Entity<AppModel>, cx: &mut App) {
    let text = address.read(cx).text().to_string();
    model.update(cx, |m, cx| m.probe(&text, cx));
}

pub fn screen(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    inputs: &Inputs,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    // Running transfers first, then results, each newest first.
    let outgoing = |finished: bool| {
        snapshot.transfers.iter().rev().filter(move |t| {
            t.direction == Direction::Outgoing
                && t.state.is_finished() == finished
                && !state.ui.is_dismissed(&t.session_id)
        })
    };
    let running = outgoing(false).map(|t| transfers::running(t, model, lang, theme));
    let finished = outgoing(true).map(|t| transfers::finished(t, model, lang, theme));

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_3()
        .children(running)
        .children(finished)
        .child(staging_panel(state, model, inputs, theme))
        .child(device_panel(state, snapshot, model, inputs, theme))
        .into_any_element()
}

fn heading(title: &'static str) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

fn staging_panel(
    state: &AppModel,
    model: &Entity<AppModel>,
    inputs: &Inputs,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let queue = &state.ui.queue;
    let totals = queue.totals();
    let summary = (!queue.is_empty()).then(|| {
        let size = if totals.measuring {
            tr(lang, "app.measuring").to_string()
        } else {
            format::bytes(totals.bytes)
        };
        let items = trf(lang, "app.items", &[("n", &totals.items.to_string())]);
        format!("{items}, {size}")
    });
    // A message travels as a message only when it goes alone.
    let mixed_text = totals.items > 1
        && queue
            .items()
            .iter()
            .any(|i| matches!(i.source, SendItem::Text(_)));
    let picker = |id: &'static str, label: &'static str, folders: bool| {
        let button = button(id, label, ButtonKind::Secondary, theme);
        if state.ui.picking {
            button.opacity(0.4).cursor_default()
        } else {
            button.on_click(on_click(model, move |m, cx| m.pick(folders, cx)))
        }
    };

    card(theme)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(heading(tr(lang, "app.toSend")))
                .children(summary.map(|s| div().text_sm().text_color(theme.muted).child(s)))
                .when(!queue.is_empty(), |this| {
                    this.child(
                        button(
                            "clear-all",
                            tr(lang, "selectedFilesPage.deleteAll"),
                            ButtonKind::Secondary,
                            theme,
                        )
                        .on_click(on_click(model, |m, cx| m.clear_queue(cx))),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(picker("add-files", tr(lang, "app.addFiles"), false))
                .child(picker("add-folder", tr(lang, "app.addFolder"), true))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted)
                        .child(tr(lang, "app.dropHint")),
                ),
        )
        .child(
            div()
                .flex()
                .items_end()
                .gap_2()
                .child(Field(inputs.composer.clone(), "composer", theme))
                .child(
                    button(
                        "add-text",
                        tr(lang, "app.addText"),
                        ButtonKind::Secondary,
                        theme,
                    )
                    .on_click({
                        let composer = inputs.composer.clone();
                        let model = model.clone();
                        move |_, _, cx| add_message(&composer, &model, cx)
                    }),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted)
                .child(tr(lang, "app.enterHint")),
        )
        .when(!queue.is_empty(), |this| {
            this.child(item_list(queue.items().len(), model, theme))
        })
        .when(mixed_text, |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(theme.muted)
                    .child(tr(lang, "app.mixedText")),
            )
        })
        .into_any_element()
}

/// A bordered text field that shows when it has the cursor.
#[derive(IntoElement)]
pub(super) struct Field(
    pub(super) Entity<TextInput>,
    pub(super) &'static str,
    pub(super) Theme,
);

impl RenderOnce for Field {
    fn render(self, window: &mut gpui::Window, cx: &mut App) -> impl IntoElement {
        let Field(input, name, theme) = self;
        let focused = input.focus_handle(cx).is_focused(window);
        div()
            .debug_selector(move || name.to_string())
            .flex_1()
            .min_w_0()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(if focused { theme.accent } else { theme.border })
            .child(input)
    }
}

fn item_list(count: usize, model: &Entity<AppModel>, theme: Theme) -> impl IntoElement {
    let model = model.clone();
    uniform_list("queue", count, move |range, _, cx| {
        let state = model.read(cx);
        let lang = state.lang();
        let items = state.ui.queue.items();
        range
            .filter_map(|index| items.get(index))
            .map(|item| item_row(item, &model, lang, theme))
            .collect()
    })
    .w_full()
    .h(px(ITEM_ROW * count.min(VISIBLE_ITEMS) as f32))
}

fn badge(label: &'static str, theme: Theme) -> Div {
    div()
        .flex_none()
        .min_w(px(68.))
        .px_1()
        .flex()
        .justify_center()
        .py_1()
        .rounded_sm()
        .bg(theme.raised)
        .text_xs()
        .child(label)
}

fn item_row(item: &Item, model: &Entity<AppModel>, lang: Lang, theme: Theme) -> AnyElement {
    let label = match item.kind() {
        Some(Kind::File) => tr(lang, "sendTab.picker.file"),
        Some(Kind::Folder) => tr(lang, "sendTab.picker.folder"),
        Some(Kind::Text) => tr(lang, "sendTab.picker.text"),
        None => "…",
    };
    let from = match &item.source {
        SendItem::Path(path) => path.parent().map(|p| p.display().to_string()),
        SendItem::Text(_) => None,
    };
    let (size, color) = match &item.info {
        Info::Measuring => (tr(lang, "app.measuring").to_string(), theme.muted),
        Info::Ready(m) if m.folder => (
            trf(
                lang,
                "app.filesSize",
                &[
                    ("n", &m.files.to_string()),
                    ("size", &format::bytes(m.bytes)),
                ],
            ),
            theme.muted,
        ),
        Info::Ready(m) => (format::bytes(m.bytes), theme.muted),
        Info::Unreadable(_) => (tr(lang, "app.cannotRead").to_string(), theme.danger),
    };
    let detail = match &item.info {
        Info::Unreadable(error) => Some(error.clone()),
        _ => from,
    };
    let id = item.id;
    let element: SharedString = format!("remove-{id}").into();
    div()
        .h(px(ITEM_ROW))
        .w_full()
        .flex()
        .items_center()
        .gap_2()
        .child(badge(label, theme))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().truncate().child(item.name.clone()))
                .children(
                    detail.map(|d| div().text_xs().truncate().text_color(theme.muted).child(d)),
                ),
        )
        .child(div().flex_none().text_xs().text_color(color).child(size))
        .child(
            button(element, "×", ButtonKind::Secondary, theme)
                .debug_selector(move || format!("remove-{id}"))
                .on_click(on_click(model, move |m, cx| m.remove_item(id, cx))),
        )
        .into_any_element()
}

fn device_panel(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    inputs: &Inputs,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let list = recipients(snapshot);
    let scanning = snapshot.scanning;
    let search = |id: &'static str,
                  label: &'static str,
                  action: fn(&mut AppModel, &mut Context<AppModel>)| {
        let button = button(id, label, ButtonKind::Secondary, theme);
        if scanning {
            button.opacity(0.4).cursor_default()
        } else {
            button.on_click(on_click(model, action))
        }
    };
    let indicator = scanning.then(|| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(theme.accent)
            .child(div().size(px(8.)).rounded_full().bg(theme.accent))
            .child(tr(lang, "app.scanning"))
            .with_animation(
                "scanning",
                Animation::new(Duration::from_secs(1))
                    .repeat()
                    .with_easing(pulsating_between(0.3, 1.0)),
                |this, delta| this.opacity(delta),
            )
    });
    let (status, color) = match &state.ui.probe {
        None => (None, theme.muted),
        Some(Probe::Connecting { host, port, .. }) => (
            Some(trf(
                lang,
                "app.connecting",
                &[("host", host), ("port", &port.to_string())],
            )),
            theme.muted,
        ),
        Some(Probe::Connected(alias)) => (
            Some(trf(lang, "app.answered", &[("peer", alias)])),
            theme.success,
        ),
        Some(Probe::Failed(error)) => (Some(error.clone()), theme.danger),
    };

    card(theme)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(heading(tr(lang, "sendTab.nearbyDevices")))
                .children(indicator)
                .child(search(
                    "refresh",
                    tr(lang, "app.refresh"),
                    AppModel::refresh,
                ))
                .child(search("scan", tr(lang, "app.scan"), AppModel::scan)),
        )
        .children(state.ui.hint.map(|key| {
            div()
                .text_sm()
                .text_color(theme.danger)
                .child(tr(lang, key))
        }))
        .when(list.is_empty(), |this| {
            this.child(
                div()
                    .text_sm()
                    .text_color(theme.muted)
                    .child(tr(lang, "app.noDevices")),
            )
        })
        .children(
            list.iter()
                .enumerate()
                .map(|(index, r)| device_card(index, r, state, snapshot, model, theme)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Field(inputs.address.clone(), "address", theme))
                .child(
                    button(
                        "connect",
                        tr(lang, "app.connect"),
                        ButtonKind::Secondary,
                        theme,
                    )
                    .on_click({
                        let address = inputs.address.clone();
                        let model = model.clone();
                        move |_, _, cx| connect(&address, &model, cx)
                    }),
                ),
        )
        .children(status.map(|s| div().text_xs().text_color(color).child(s)))
        .into_any_element()
}

fn device_card(
    index: usize,
    recipient: &Recipient,
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let fingerprint = recipient.fingerprint.clone();
    let sending = state.ui.is_sending(snapshot, &fingerprint);
    let ready = !state.ui.queue.is_empty() && !sending;
    let address = if recipient.host.contains(':') {
        format!("[{}]:{}", recipient.host, recipient.port)
    } else {
        format!("{}:{}", recipient.host, recipient.port)
    };
    let detail = match &recipient.device_model {
        Some(device_model) => format!("{device_model}, {address}"),
        None => address,
    };
    let (action, action_color) = if sending {
        (tr(lang, "app.sending"), theme.accent)
    } else if ready {
        (tr(lang, "app.send"), theme.accent)
    } else {
        ("", theme.muted)
    };
    let mark = if recipient.favorite { '★' } else { '☆' };
    let star = format!("{mark} {}", tr(lang, "app.favorite"));

    div()
        .id(SharedString::from(format!("device-{fingerprint}")))
        .debug_selector(move || format!("device-{index}"))
        .w_full()
        .flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(if recipient.favorite {
            theme.accent
        } else {
            theme.border
        })
        .cursor_pointer()
        .hover(|style| style.bg(theme.raised))
        .child(badge(
            if recipient.online {
                recipient.badge(lang)
            } else {
                tr(lang, "general.offline")
            },
            theme,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(recipient.alias.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .truncate()
                        .text_color(theme.muted)
                        .child(detail),
                ),
        )
        .child(
            div()
                .flex_none()
                .text_sm()
                .text_color(action_color)
                .child(action),
        )
        .child(
            button(
                SharedString::from(format!("favorite-{fingerprint}")),
                star,
                ButtonKind::Secondary,
                theme,
            )
            .debug_selector(move || format!("favorite-{index}"))
            .on_click({
                let model = model.clone();
                let fingerprint = fingerprint.clone();
                move |_, _, cx| {
                    // Not also a click on the card, which would send.
                    cx.stop_propagation();
                    model.update(cx, |m, cx| m.toggle_favorite(&fingerprint, cx));
                }
            }),
        )
        .on_click(on_click(model, move |m, cx| m.send_to(&fingerprint, cx)))
        .into_any_element()
}
