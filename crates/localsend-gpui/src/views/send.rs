//! The Send screen: outgoing transfers, what is queued, and who can get it.

use super::components::{ButtonKind, Mirror as _, button, card, on_click};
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
    ExternalPaths, Focusable as _, FontWeight, Hsla, SharedString, div, prelude::*,
    pulsating_between, px, rgb, uniform_list,
};
use localsend_core::engine::{Direction, SendItem, Snapshot};
use ra_velocity_ui::{FONT_DISPLAY, FONT_MONO, checkbox, icon};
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
        let inputs = Self { composer, address };
        // The window may open after the engine has started.
        inputs.localize(lang, cx);
        inputs
    }

    pub fn localize(&self, lang: Lang, cx: &mut App) {
        self.composer.update(cx, |input, cx| {
            input.set_rtl(lang.is_rtl(), cx);
            input.set_placeholder(tr(lang, "app.composerHint"), cx)
        });
        self.address.update(cx, |input, cx| {
            input.set_rtl(lang.is_rtl(), cx);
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
    wide: bool,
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
    let devices = device_panel(state, snapshot, model, inputs, theme);
    let staging = staging_panel(state, model, inputs, "app.dropTitle", theme);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .children(running)
        .children(finished)
        .child(
            div()
                .w_full()
                .flex()
                .gap_4()
                .when(!wide, |this| this.flex_col())
                .mirror(wide && lang.is_rtl())
                .child(
                    div()
                        .min_w_0()
                        .when(wide, |this| this.flex_1())
                        .child(staging),
                )
                .child(
                    div()
                        .min_w_0()
                        .when(wide, |this| this.w(px(420.)).flex_none())
                        .child(devices),
                ),
        )
        .into_any_element()
}

pub(super) fn heading(title: &'static str) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .font_family(FONT_DISPLAY)
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

pub(super) fn staging_panel(
    state: &AppModel,
    model: &Entity<AppModel>,
    inputs: &Inputs,
    drop_title: &'static str,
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
    let tile = |id: &'static str, glyph: &'static str, label: &'static str| {
        div()
            .id(id)
            .when(lang.is_rtl(), |this| this.items_end())
            .flex_1()
            .min_w(px(120.))
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .rounded(px(16.))
            .border_1()
            .border_color(theme.rim)
            .bg(theme.surface)
            .cursor_pointer()
            .hover(|style| style.border_color(theme.accent).bg(theme.surface_hover))
            .child(
                div()
                    .size(px(32.))
                    .rounded(px(10.))
                    .bg(theme.raised)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(glyph, 16., theme.accent)),
            )
            .child(div().text_sm().font_weight(FontWeight::BOLD).child(label))
    };
    let picker = |id, glyph, label, folders: bool| {
        let tile = tile(id, glyph, label);
        if state.ui.picking {
            tile.opacity(0.4)
        } else {
            tile.on_click(on_click(model, move |m, cx| m.pick(folders, cx)))
        }
    };
    let note = tile("text-note", "message-square", tr(lang, "app.textNote")).on_click({
        let composer = inputs.composer.clone();
        move |_, window, cx| {
            let focus = composer.focus_handle(cx);
            window.focus(&focus, cx);
        }
    });
    let mut glow = theme.accent;
    glow.a = 0.07;
    let dropzone = div()
        .id("dropzone")
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .px_4()
        .py_6()
        .rounded(px(22.))
        .border_2()
        .border_dashed()
        .border_color(theme.accent.opacity(0.4))
        .bg(glow)
        .cursor_pointer()
        .hover(|style| style.border_color(theme.accent))
        // The window handles the drop; this only lights up.
        .drag_over::<ExternalPaths>(move |style, _, _, _| {
            style.border_color(theme.accent).bg(theme.raised)
        })
        .child(
            div()
                .size(px(52.))
                .rounded(px(16.))
                .bg(theme.raised)
                .border_1()
                .border_color(theme.border)
                .shadow(vec![ra_velocity_ui::shadow(
                    0.,
                    24.,
                    -2.,
                    theme.accent.opacity(0.45),
                )])
                .flex()
                .items_center()
                .justify_center()
                .child(icon("cloud-upload", 26., theme.accent)),
        )
        .child(
            div()
                .font_family(FONT_DISPLAY)
                .font_weight(FontWeight::BOLD)
                .text_center()
                .child(tr(lang, drop_title)),
        )
        .child(
            div()
                .text_xs()
                .text_center()
                .text_color(theme.muted)
                .child(tr(lang, "app.dropHint")),
        )
        .when(!state.ui.picking, |this| {
            this.on_click(on_click(model, |m, cx| m.pick(false, cx)))
        });

    card(theme)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .mirror(lang.is_rtl())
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
        .child(dropzone)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .mirror(lang.is_rtl())
                .child(picker(
                    "add-files",
                    "file-plus",
                    tr(lang, "app.addFiles"),
                    false,
                ))
                .child(picker(
                    "add-folder",
                    "folder-plus",
                    tr(lang, "app.addFolder"),
                    true,
                ))
                .child(note),
        )
        .child(
            div()
                .flex()
                .items_end()
                .gap_2()
                .mirror(lang.is_rtl())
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
            .rounded_full()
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

fn item_row(item: &Item, model: &Entity<AppModel>, lang: Lang, theme: Theme) -> AnyElement {
    let glyph = match item.kind() {
        Some(Kind::Folder) => "folder",
        Some(Kind::Text) => "message-square",
        _ => "file",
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
        .mirror(lang.is_rtl())
        .align_text(lang.is_rtl())
        .rounded(px(12.))
        .px_2()
        .hover(|style| style.bg(theme.raised))
        .child(
            div()
                .size(px(32.))
                .flex_none()
                .rounded(px(10.))
                .bg(theme.raised)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(glyph, 15., theme.accent)),
        )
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
            button(element, "", ButtonKind::Secondary, theme)
                .child(icon("trash-2", 13., theme.muted))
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
            .mirror(lang.is_rtl())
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
                .mirror(lang.is_rtl())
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
        .child(send_button(state, snapshot, &list, model, theme))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .mirror(lang.is_rtl())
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

fn send_button(
    state: &AppModel,
    snapshot: &Snapshot,
    list: &[Recipient],
    model: &Entity<AppModel>,
    theme: Theme,
) -> impl IntoElement {
    let lang = state.lang();
    let chosen: Vec<_> = list
        .iter()
        .filter(|r| state.ui.selected.contains(&r.fingerprint))
        .collect();
    let busy = !chosen.is_empty()
        && chosen
            .iter()
            .all(|r| state.ui.is_sending(snapshot, &r.fingerprint));
    let label = if busy {
        tr(lang, "app.sending").to_string()
    } else {
        trf(
            lang,
            "app.sendSelected",
            &[
                ("n", &state.ui.queue.totals().items.to_string()),
                ("m", &chosen.len().to_string()),
            ],
        )
    };
    let enabled = !busy && !chosen.is_empty() && !state.ui.queue.is_empty();
    let send = button("send-selected", "", ButtonKind::Primary, theme)
        .debug_selector(|| "send-selected".to_string())
        .w_full()
        .py_3()
        .mirror(lang.is_rtl())
        .child(icon("send", 15., theme.on_accent))
        .child(label);
    if chosen.is_empty() || busy {
        send.opacity(0.4).cursor_default()
    } else if enabled {
        send.on_click(on_click(model, |m, cx| m.send_to_selected(cx)))
    } else {
        // Still clickable, to say why nothing was sent.
        send.opacity(0.6)
            .on_click(on_click(model, |m, cx| m.send_to_selected(cx)))
    }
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
    let selected = state.ui.selected.contains(&fingerprint);
    let sending = state.ui.is_sending(snapshot, &fingerprint);
    let address = if recipient.host.contains(':') {
        format!("[{}]:{}", recipient.host, recipient.port)
    } else {
        format!("{}:{}", recipient.host, recipient.port)
    };
    let kind = if recipient.online {
        recipient.badge(lang)
    } else {
        tr(lang, "general.offline")
    };
    let detail = match &recipient.device_model {
        Some(device_model) => format!("{kind} · {device_model} · {address}"),
        None => format!("{kind} · {address}"),
    };
    let star = if recipient.favorite {
        Hsla::from(rgb(0xfbbf24))
    } else {
        theme.muted
    };

    div()
        .id(SharedString::from(format!("device-{fingerprint}")))
        .debug_selector(move || format!("device-{index}"))
        .w_full()
        .flex()
        .items_center()
        .gap_3()
        .p_3()
        .mirror(lang.is_rtl())
        .rounded(px(16.))
        .border_1()
        .border_color(if selected { theme.accent } else { theme.border })
        .bg(if selected {
            theme.accent.opacity(0.11)
        } else {
            theme.raised
        })
        .when(selected, |this| {
            this.shadow(vec![ra_velocity_ui::shadow(
                0.,
                22.,
                -8.,
                theme.accent.opacity(0.5),
            )])
        })
        .cursor_pointer()
        .hover(|style| style.border_color(theme.accent))
        .child(
            div()
                .relative()
                .flex_none()
                .size(px(36.))
                .rounded(px(12.))
                .bg(theme.input)
                .flex()
                .items_center()
                .justify_center()
                .child(icon("monitor", 17., theme.accent))
                .child(
                    div()
                        .absolute()
                        .map(|this| {
                            if lang.is_rtl() {
                                this.left(px(-1.))
                            } else {
                                this.right(px(-1.))
                            }
                        })
                        .bottom(px(-1.))
                        .size(px(9.))
                        .rounded_full()
                        .bg(if recipient.online {
                            theme.success
                        } else {
                            theme.muted
                        }),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .child(recipient.alias.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .font_family(FONT_MONO)
                        .text_xs()
                        .text_color(theme.muted)
                        .child(if sending {
                            tr(lang, "app.sending").to_string()
                        } else {
                            detail
                        }),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("favorite-{fingerprint}")))
                .debug_selector(move || format!("favorite-{index}"))
                .p_2()
                .rounded(px(10.))
                .hover(|style| style.bg(theme.input))
                .child(icon("star", 15., star))
                .on_click({
                    let model = model.clone();
                    let fingerprint = fingerprint.clone();
                    move |_, _, cx| {
                        // Not also a click on the card, which would tick it.
                        cx.stop_propagation();
                        model.update(cx, |m, cx| m.toggle_favorite(&fingerprint, cx));
                    }
                }),
        )
        .child(checkbox(selected, theme).rounded_full())
        .on_click(on_click(model, move |m, cx| {
            m.toggle_selected(&fingerprint, cx)
        }))
        .into_any_element()
}
