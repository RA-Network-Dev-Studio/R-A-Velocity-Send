//! The Settings screen. Choices apply at once; text fields apply with a button
//! or Enter.

use super::components::{ButtonKind, Mirror as _, button, card, on_click};
use super::send::Field;
use super::text_input::{Submit, TextInput};
use crate::app::{AppModel, Copied};
use crate::i18n::{LANGUAGES, Lang, tr, trf};
use crate::theme::Theme;
use crate::updater::{CURRENT_VERSION, UpdateStatus};
use gpui::Focusable;
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, SharedString, div,
    prelude::*,
};
use localsend_core::engine::Snapshot;
use localsend_core::install;
use localsend_core::paths::AppPaths;
use localsend_core::settings::{DeviceKind, QuickSave, Settings, ThemeMode};
use ra_velocity_ui::{FONT_DISPLAY, icon, switch};
use std::net::Ipv4Addr;

/// The card an input error belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    General,
    Network,
}

pub fn parse_port(text: &str) -> Option<u16> {
    text.trim().parse().ok().filter(|port| *port != 0)
}

pub fn parse_group(text: &str) -> Option<Ipv4Addr> {
    let address: Ipv4Addr = text.trim().parse().ok()?;
    address.is_multicast().then_some(address)
}

/// Comma-separated patterns. None at all means no filter.
pub fn parse_patterns(text: &str) -> Option<Vec<String>> {
    let patterns: Vec<String> = text
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    (!patterns.is_empty()).then_some(patterns)
}

fn join(patterns: &Option<Vec<String>>) -> String {
    patterns.as_deref().unwrap_or_default().join(", ")
}

pub struct SettingsInputs {
    alias: Entity<TextInput>,
    pin: Entity<TextInput>,
    port: Entity<TextInput>,
    group: Entity<TextInput>,
    allow: Entity<TextInput>,
    block: Entity<TextInput>,
    /// What the fields were last filled from.
    seen: Option<Settings>,
    search: Entity<TextInput>,
    picker: gpui::FocusHandle,
}

impl SettingsInputs {
    pub fn new<V: 'static>(model: &Entity<AppModel>, cx: &mut Context<V>) -> Self {
        let mut field = || cx.new(|cx| TextInput::new("", false, cx));
        let mut inputs = Self {
            alias: field(),
            pin: field(),
            port: field(),
            group: field(),
            allow: field(),
            block: field(),
            seen: None,
            search: field(),
            picker: cx.focus_handle(),
        };

        cx.subscribe(&inputs.alias, {
            let model = model.clone();
            move |_, input, _: &Submit, cx| save_alias(&input, &model, cx)
        })
        .detach();
        cx.subscribe(&inputs.pin, {
            let model = model.clone();
            move |_, input, _: &Submit, cx| save_pin(&input, &model, cx)
        })
        .detach();
        // Weak, or each field would keep itself alive after the window closes.
        let weak = [&inputs.port, &inputs.group, &inputs.allow, &inputs.block]
            .map(|input| input.downgrade());
        for input in [&inputs.port, &inputs.group, &inputs.allow, &inputs.block] {
            let weak = weak.clone();
            let model = model.clone();
            cx.subscribe(input, move |_, _, _: &Submit, cx| {
                let [Some(port), Some(group), Some(allow), Some(block)] =
                    weak.each_ref().map(|input| input.upgrade())
                else {
                    return;
                };
                apply_network(&[port, group, allow, block], &model, cx)
            })
            .detach();
        }

        cx.observe(&inputs.search, {
            let model = model.clone();
            move |_, _, cx| {
                model.update(cx, |m, cx| {
                    if m.ui.languages_open {
                        m.ui.language_cursor = 0;
                        m.ui.language_scroll.set_offset(Default::default());
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        inputs.sync(model, cx);
        inputs
    }

    /// Fills the fields whose setting changed, and leaves what is being typed
    /// in the others alone.
    pub fn sync(&mut self, model: &Entity<AppModel>, cx: &mut App) {
        let state = model.read(cx);
        let lang = state.lang();
        let settings = state.snapshot().map(|s| s.settings.clone());

        let hints = [
            (&self.search, "app.searchLanguage"),
            (&self.alias, "settingsTab.network.alias"),
            (&self.pin, "dialogs.pin.title"),
            (&self.port, "settingsTab.network.port"),
            (&self.group, "settingsTab.network.multicastGroup"),
            (&self.allow, "app.allowList"),
            (&self.block, "app.blockList"),
        ];
        for (input, key) in hints {
            input.update(cx, |input, cx| {
                input.set_rtl(lang.is_rtl(), cx);
                input.set_placeholder(tr(lang, key), cx);
            });
        }

        let Some(new) = settings else {
            return;
        };
        let old = self.seen.as_ref();
        let fill = |input: &Entity<TextInput>, changed: bool, text: String, cx: &mut App| {
            if changed {
                input.update(cx, |input, cx| input.set_text(&text, cx));
            }
        };
        fill(
            &self.alias,
            old.is_none_or(|o| o.alias != new.alias),
            new.alias.clone(),
            cx,
        );
        fill(
            &self.port,
            old.is_none_or(|o| o.port != new.port),
            new.port.to_string(),
            cx,
        );
        fill(
            &self.group,
            old.is_none_or(|o| o.multicast_group != new.multicast_group),
            new.multicast_group.to_string(),
            cx,
        );
        fill(
            &self.allow,
            old.is_none_or(|o| o.network_whitelist != new.network_whitelist),
            join(&new.network_whitelist),
            cx,
        );
        fill(
            &self.block,
            old.is_none_or(|o| o.network_blacklist != new.network_blacklist),
            join(&new.network_blacklist),
            cx,
        );
        self.seen = Some(new);
    }
}

fn text_of(input: &Entity<TextInput>, cx: &App) -> String {
    input.read(cx).text().to_string()
}

fn save_alias(input: &Entity<TextInput>, model: &Entity<AppModel>, cx: &mut App) {
    let alias = text_of(input, cx).trim().to_string();
    model.update(cx, |m, cx| {
        if alias.is_empty() {
            m.set_settings_error(Some((Section::General, "app.emptyAlias")), cx);
        } else {
            m.set_settings_error(None, cx);
            m.change_settings(|s| s.alias = alias, cx);
        }
    });
}

fn save_pin(input: &Entity<TextInput>, model: &Entity<AppModel>, cx: &mut App) {
    let pin = text_of(input, cx).trim().to_string();
    // An empty field changes nothing: removing has its own button.
    if pin.is_empty() {
        return;
    }
    model.update(cx, |m, cx| {
        m.change_settings(|s| s.receive_pin = Some(pin), cx)
    });
    input.update(cx, |input, cx| input.clear(cx));
}

/// The port, group, allow and block fields, in that order.
fn apply_network(fields: &[Entity<TextInput>; 4], model: &Entity<AppModel>, cx: &mut App) {
    let [port, group, allow, block] = fields.each_ref().map(|field| text_of(field, cx));
    let port = parse_port(&port);
    let group = parse_group(&group);
    model.update(cx, |m, cx| {
        let error = match (port, group) {
            (None, _) => Some("app.badPort"),
            (_, None) => Some("app.badGroup"),
            _ => None,
        };
        m.set_settings_error(error.map(|key| (Section::Network, key)), cx);
        let (Some(port), Some(group)) = (port, group) else {
            return;
        };
        let https = m.ui.pending_https.take();
        m.change_settings(
            |s| {
                s.port = port;
                if let Some(value) = https {
                    s.https = value;
                }
                s.multicast_group = group;
                // An untouched field keeps a value the text cannot express,
                // such as a list that allows nothing.
                if allow != join(&s.network_whitelist) {
                    s.network_whitelist = parse_patterns(&allow);
                }
                if block != join(&s.network_blacklist) {
                    s.network_blacklist = parse_patterns(&block);
                }
            },
            cx,
        );
    });
}

fn heading(title: &'static str) -> Div {
    div()
        .font_family(FONT_DISPLAY)
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

fn label(text: &'static str, theme: Theme) -> Div {
    div().text_sm().text_color(theme.muted).child(text)
}

fn note(text: &'static str, theme: Theme) -> Div {
    div().text_xs().text_color(theme.muted).child(text)
}

fn warning(text: &'static str, theme: Theme) -> Div {
    div().text_xs().text_color(theme.danger).child(text)
}

fn row(rtl: bool) -> Div {
    div().flex().flex_wrap().items_center().gap_2().mirror(rtl)
}

/// One button of a set, highlighted when chosen.
fn choice(
    id: &'static str,
    text: impl Into<SharedString>,
    selected: bool,
    model: &Entity<AppModel>,
    theme: Theme,
    change: impl Fn(&mut Settings) + 'static,
) -> AnyElement {
    let kind = if selected {
        ButtonKind::Primary
    } else {
        ButtonKind::Secondary
    };
    button(id, text, kind, theme)
        .debug_selector(move || id.to_string())
        .on_click(on_click(model, move |m, cx| m.change_settings(&change, cx)))
        .into_any_element()
}

fn toggle(
    id: &'static str,
    text: &'static str,
    checked: bool,
    rtl: bool,
    model: &Entity<AppModel>,
    theme: Theme,
    change: impl Fn(&mut Settings) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex()
        .items_center()
        .gap_3()
        .py_1()
        .mirror(rtl)
        .cursor_pointer()
        .child(div().flex_1().min_w_0().text_sm().child(text))
        .child(switch(checked, theme).mirror(rtl))
        .on_click(on_click(model, move |m, cx| m.change_settings(&change, cx)))
}

pub fn screen(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    inputs: &SettingsInputs,
    cx: &App,
    theme: Theme,
) -> AnyElement {
    let lang = state.lang();
    let settings = &snapshot.settings;
    let content = match state.ui.category {
        1 => {
            let themes = [
                (
                    ThemeMode::Light,
                    "theme-light",
                    "settingsTab.general.brightnessOptions.light",
                ),
                (
                    ThemeMode::Dark,
                    "theme-dark",
                    "settingsTab.general.brightnessOptions.dark",
                ),
                (
                    ThemeMode::System,
                    "theme-system",
                    "settingsTab.general.brightnessOptions.system",
                ),
            ]
            .map(|(mode, id, key)| {
                let selected = settings.theme == mode;
                choice(id, tr(lang, key), selected, model, theme, move |s| {
                    s.theme = mode
                })
            });

            card(theme)
                .child(heading(tr(lang, "app.appearance")))
                .child(label(tr(lang, "settingsTab.general.brightness"), theme))
                .child(row(lang.is_rtl()).children(themes))
                .child(label(tr(lang, "settingsTab.general.language"), theme))
                .child(
                    div()
                        .flex()
                        .mirror(lang.is_rtl())
                        .child(languages(state, settings, model, inputs, cx, theme)),
                )
                .child(label(tr(lang, "app.motion"), theme))
                .child(
                    row(lang.is_rtl()).children(
                        [
                            (
                                "motion-system",
                                "settingsTab.general.brightnessOptions.system",
                                None,
                            ),
                            ("motion-on", "general.on", Some(true)),
                            ("motion-off", "general.off", Some(false)),
                        ]
                        .map(|(id, key, mode)| {
                            choice(
                                id,
                                tr(lang, key),
                                settings.reduce_motion == mode,
                                model,
                                theme,
                                move |s| {
                                    s.reduce_motion = mode;
                                    s.enable_animations = true;
                                },
                            )
                        }),
                    ),
                )
        }
        2 => receiving(state, snapshot, model, inputs, theme),
        3 => network(state, snapshot, model, inputs, theme),
        4 => card(theme)
            .child(heading(tr(lang, "app.privacy")))
            .child(toggle(
                "mask-ip",
                tr(lang, "app.maskIp"),
                settings.mask_ip_addresses,
                lang.is_rtl(),
                model,
                theme,
                |s| s.mask_ip_addresses = !s.mask_ip_addresses,
            ))
            .child(toggle(
                "record-history",
                tr(lang, "app.recordHistory"),
                settings.save_to_history,
                lang.is_rtl(),
                model,
                theme,
                |s| s.save_to_history = !s.save_to_history,
            ))
            .child(
                button(
                    "privacy-history",
                    tr(lang, "receiveHistoryPage.title"),
                    ButtonKind::Secondary,
                    theme,
                )
                .on_click(on_click(model, |m, cx| {
                    m.show_tab(crate::app::Tab::History, cx)
                })),
            ),
        5 => div()
            .flex()
            .flex_col()
            .gap_4()
            .child(updates(state, model, theme))
            .child(danger_zone(model, lang.is_rtl(), theme)),
        _ => general(state, snapshot, model, inputs, theme),
    };
    div().w_full().child(content).into_any_element()
}

const CATEGORIES: [&str; 6] = [
    "settingsTab.general.title",
    "app.appearance",
    "app.transfers",
    "settingsTab.network.title",
    "app.privacy",
    "app.about",
];
fn select(m: &mut AppModel, index: usize, cx: &mut Context<AppModel>) {
    m.ui.category = index;
    m.ui.languages_open = false;
    m.ui.settings_error = None;
    m.ui.scroll.set_offset(Default::default());
    cx.notify();
}

pub fn categories(state: &AppModel, model: &Entity<AppModel>, theme: Theme) -> AnyElement {
    let lang = state.lang();
    let rtl = lang.is_rtl();
    let buttons = CATEGORIES.iter().enumerate().map(|(index, key)| {
        let active = state.ui.category == index;
        let label = tr(lang, key);
        button(
            ("category", index),
            label,
            if active {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            },
            theme,
        )
        .debug_selector(move || format!("category-{index}"))
        .px_3()
        .text_xs()
        .focusable()
        .tab_stop(active)
        .role(gpui::Role::Tab)
        .aria_label(label)
        .aria_selected(active)
        .on_click(on_click(model, move |m, cx| select(m, index, cx)))
    });
    div()
        .id("categories")
        .flex_none()
        .flex()
        .justify_center()
        .flex_wrap()
        .mirror(rtl)
        .px_2()
        .pt_3()
        .gap_1()
        .children(buttons)
        .on_key_down({
            let model = model.clone();
            move |event, _, cx| {
                let step = match event.keystroke.key.as_str() {
                    "left" => {
                        if rtl {
                            1
                        } else {
                            5
                        }
                    }
                    "right" => {
                        if rtl {
                            5
                        } else {
                            1
                        }
                    }
                    _ => return,
                };
                model.update(cx, |m, cx| select(m, (m.ui.category + step) % 6, cx));
                cx.stop_propagation();
            }
        })
        .into_any_element()
}

pub fn update_action(
    state: &AppModel,
    release: &crate::updater::ReleaseInfo,
    model: &Entity<AppModel>,
    theme: Theme,
) -> Div {
    use crate::updater::Phase;
    let lang = state.lang();
    let url = release.html_url.clone();
    let mut actions = row(lang.is_rtl());
    let cancel = button(
        "cancel-update",
        tr(lang, "general.cancel"),
        ButtonKind::Secondary,
        theme,
    )
    .on_click(on_click(model, |m, cx| m.cancel_update(cx)));
    match &state.ui.phase {
        Some(Phase::Downloading(percent)) => {
            actions = actions
                .child(format!("{} {percent}%", tr(lang, "app.downloading")))
                .child(cancel)
        }
        Some(Phase::Verifying) => actions = actions.child(tr(lang, "app.verifying")).child(cancel),
        Some(Phase::Waiting(_)) => {
            actions = actions.child(tr(lang, "app.waitTransfers")).child(cancel)
        }
        Some(Phase::Ready(_)) => {
            actions = actions.child(
                button(
                    "install-update",
                    tr(lang, "app.installRestart"),
                    ButtonKind::Primary,
                    theme,
                )
                .on_click(on_click(model, |m, cx| m.install_update(cx))),
            )
        }
        phase => {
            if let Some(Phase::Error(error)) = phase {
                actions = actions.child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(error.clone()),
                );
            }
            if release.package.is_some() && crate::updater::publisher_configured() {
                actions = actions.child(
                    button(
                        "download-update",
                        tr(lang, "app.update.download"),
                        ButtonKind::Primary,
                        theme,
                    )
                    .on_click(on_click(model, |m, cx| m.download(cx))),
                );
            }
        }
    }
    actions.child(
        button(
            "release-page",
            tr(lang, "app.notes"),
            ButtonKind::Secondary,
            theme,
        )
        .on_click(move |_, _, cx| cx.open_url(&url)),
    )
}

fn updates(state: &AppModel, model: &Entity<AppModel>, theme: Theme) -> Div {
    let lang = state.lang();
    let status = match &state.ui.update {
        UpdateStatus::Idle => None,
        UpdateStatus::Updated => Some(note(tr(lang, "app.updated"), theme)),
        UpdateStatus::Checking => Some(note(tr(lang, "app.update.checking"), theme)),
        UpdateStatus::UpToDate => Some(note(tr(lang, "app.update.upToDate"), theme)),
        UpdateStatus::Available(release) => {
            Some(div().text_sm().text_color(theme.accent).child(trf(
                lang,
                "app.update.available",
                &[("version", &release.version)],
            )))
        }
        UpdateStatus::Failed(error) => Some(div().text_xs().text_color(theme.danger).child(trf(
            lang,
            "app.update.failed",
            &[("error", error)],
        ))),
    };
    let download = if let UpdateStatus::Available(release) = &state.ui.update {
        update_action(state, release, model, theme)
    } else {
        row(lang.is_rtl()).child(
            button("notes", tr(lang, "app.notes"), ButtonKind::Secondary, theme)
                .on_click(|_, _, cx| cx.open_url(crate::updater::RELEASES)),
        )
    };
    let check = button(
        "update-check",
        tr(lang, "app.update.check"),
        ButtonKind::Secondary,
        theme,
    )
    .on_click(on_click(model, |m, cx| m.check_for_updates(cx)));

    card(theme)
        .child(heading(tr(lang, "app.update.heading")))
        .child(div().text_sm().text_color(theme.muted).child(trf(
            lang,
            "app.update.current",
            &[("version", CURRENT_VERSION)],
        )))
        .children(status)
        .child(row(lang.is_rtl()).child(check).child(download))
        .child(
            button(
                "support",
                tr(lang, "app.support"),
                ButtonKind::Secondary,
                theme,
            )
            .opacity(0.5)
            .cursor_default(),
        )
}

fn danger_zone(model: &Entity<AppModel>, rtl: bool, theme: Theme) -> Div {
    let model = model.clone();
    card(theme)
        .border_color(theme.danger.opacity(0.4))
        .bg(theme.danger.opacity(0.08))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .mirror(rtl)
                .child(icon("shield-alert", 18., theme.danger))
                .child(heading("Danger Zone").text_color(theme.danger)),
        )
        .child(note(
            "Opens the uninstaller, which finds and removes this app from your drives.",
            theme,
        ))
        .child(
            button("uninstall", "", ButtonKind::Danger, theme)
                .w_full()
                .mirror(rtl)
                .child(icon("trash-2", 14., gpui::white()))
                .child("Uninstall R&A Velocity Send")
                .on_click(move |_, _, cx| {
                    if let Err(message) = launch_uninstaller() {
                        model.update(cx, |m, cx| {
                            m.ui.notice = Some(message);
                            cx.notify();
                        });
                    }
                }),
        )
}

/// A separate program, so cancelling there leaves this app as it was.
fn launch_uninstaller() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot open the uninstaller: {e}"))?;
    let uninstaller = exe.with_file_name(install::UNINSTALLER_NAME);
    if !uninstaller.is_file() {
        return Err(format!(
            "No {} next to this program. A development build has nothing to uninstall: \
             install with Setup first.",
            install::UNINSTALLER_NAME
        ));
    }
    std::process::Command::new(uninstaller)
        .spawn()
        .map(drop)
        .map_err(|e| format!("Cannot open the uninstaller: {e}"))
}

fn error_line(state: &AppModel, section: Section, theme: Theme) -> Option<Div> {
    state
        .ui
        .settings_error
        .filter(|(at, _)| *at == section)
        .map(|(_, key)| warning(tr(state.lang(), key), theme))
}

fn general(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    inputs: &SettingsInputs,
    theme: Theme,
) -> Div {
    let lang = state.lang();
    let settings = &snapshot.settings;

    let save = button(
        "save-alias",
        tr(lang, "general.save"),
        ButtonKind::Primary,
        theme,
    )
    .on_click({
        let input = inputs.alias.clone();
        let model = model.clone();
        move |_, _, cx| save_alias(&input, &model, cx)
    });

    let kinds = [
        (DeviceKind::Desktop, "type-desktop", "app.badge.desktop"),
        (DeviceKind::Laptop, "type-laptop", "app.laptop"),
        (DeviceKind::Server, "type-server", "app.badge.server"),
        (DeviceKind::Headless, "type-headless", "app.badge.headless"),
    ]
    .map(|(kind, id, key)| {
        let selected = settings.device_type == kind;
        choice(id, tr(lang, key), selected, model, theme, move |s| {
            s.device_type = kind
        })
    });

    card(theme)
        .child(heading(tr(lang, "settingsTab.general.title")))
        .child(label(tr(lang, "settingsTab.network.alias"), theme))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .mirror(lang.is_rtl())
                .child(Field(inputs.alias.clone(), "alias", theme))
                .child(save),
        )
        .children(error_line(state, Section::General, theme))
        .child(label(tr(lang, "settingsTab.network.deviceType"), theme))
        .child(row(lang.is_rtl()).children(kinds))
        .child(toggle(
            "minimize-to-tray",
            tr(lang, "settingsTab.general.minimizeToTray"),
            settings.minimize_to_tray,
            lang.is_rtl(),
            model,
            theme,
            |s| s.minimize_to_tray = !s.minimize_to_tray,
        ))
        .when(state.ui.tray_available == Some(false), |this| {
            this.child(warning(tr(lang, "app.trayUnavailable"), theme))
        })
        .when(cfg!(windows), |this| {
            this.child(toggle(
                "explorer-context-menu",
                tr(lang, "explorer.setting"),
                settings.explorer_context_menu,
                lang.is_rtl(),
                model,
                theme,
                |s| s.explorer_context_menu = !s.explorer_context_menu,
            ))
        })
}

fn flag(code: Option<&str>, theme: Theme) -> AnyElement {
    macro_rules! flag_asset {
        ($name:literal) => {{
            static FLAG: std::sync::LazyLock<std::sync::Arc<gpui::Image>> =
                std::sync::LazyLock::new(|| {
                    std::sync::Arc::new(gpui::Image::from_bytes(
                        gpui::ImageFormat::Svg,
                        include_bytes!(concat!("../../../../assets/flags/", $name, ".svg"))
                            .to_vec(),
                    ))
                });
            FLAG.clone()
        }};
    }
    let image = match code {
        Some("en-IN") => flag_asset!("in"),
        Some("pt-BR") => flag_asset!("br"),
        Some("pt-PT") => flag_asset!("pt"),
        Some("es-ES") => flag_asset!("es"),
        Some("fil-PH") => flag_asset!("ph"),
        Some("zh-CN") => flag_asset!("cn"),
        Some("zh-HK") => flag_asset!("hk"),
        Some("zh-TW") => flag_asset!("tw"),
        _ => return icon("globe", 16., theme.secondary).into_any_element(),
    };
    gpui::img(image)
        .w(gpui::px(20.))
        .h(gpui::px(15.))
        .into_any_element()
}

fn languages(
    state: &AppModel,
    settings: &Settings,
    model: &Entity<AppModel>,
    inputs: &SettingsInputs,
    cx: &App,
    theme: Theme,
) -> Div {
    let lang = state.lang();
    let system = tr(lang, "settingsTab.general.languageOptions.system");
    let selected = settings.locale.as_deref().map(Lang::from_tag);
    let current = LANGUAGES
        .iter()
        .find(|(code, _)| Some(Lang::from_tag(code)) == selected)
        .map_or(system, |(_, name)| *name);
    let open = state.ui.languages_open;
    let focus = inputs.picker.clone();
    let search = inputs.search.clone();
    let picker = button("languages", current, ButtonKind::Secondary, theme)
        .max_w(gpui::px(420.))
        .w_full()
        .debug_selector(|| "languages".to_string())
        .track_focus(&focus)
        .tab_stop(true)
        .role(gpui::Role::ComboBox)
        .aria_expanded(open)
        .aria_label(current)
        .on_key_down({
            let model = model.clone();
            let search = search.clone();
            move |event, window, cx| {
                if !open && matches!(event.keystroke.key.as_str(), "enter" | "down" | "space") {
                    search.update(cx, |i, cx| i.clear(cx));
                    model.update(cx, |m, cx| m.toggle_languages(cx));
                    window.focus(&search.focus_handle(cx), cx);
                    cx.stop_propagation();
                    window.prevent_default();
                }
            }
        })
        .child(if open { "▴" } else { "▾" })
        .on_click({
            let model = model.clone();
            let focus = focus.clone();
            let search = search.clone();
            move |_, window, cx| {
                search.update(cx, |i, cx| i.clear(cx));
                model.update(cx, |m, cx| m.toggle_languages(cx));
                if open {
                    window.focus(&focus, cx)
                } else {
                    window.focus(&search.focus_handle(cx), cx)
                }
            }
        });
    let base = div()
        .max_w(gpui::px(420.))
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(picker);
    if !open {
        return base;
    }
    let query = search.read(cx).text().trim().to_lowercase();
    let options = std::iter::once((None, system))
        .chain(LANGUAGES.iter().map(|&(code, name)| (Some(code), name)))
        .filter(|(code, name)| {
            name.to_lowercase().contains(&query)
                || code.is_some_and(|c| c.to_lowercase().contains(&query))
        })
        .collect::<Vec<_>>();
    let count = options.len();
    let cursor = state.ui.language_cursor.min(count.saturating_sub(1));
    let active = options.get(cursor).map(|x| x.0);
    let choose = {
        let model = model.clone();
        move |choice: Option<Option<&'static str>>, window: &mut gpui::Window, cx: &mut App| {
            model.update(cx, |m, cx| {
                m.toggle_languages(cx);
                if let Some(code) = choice {
                    m.change_settings(|s| s.locale = code.map(str::to_owned), cx)
                }
            });
            window.focus(&focus, cx);
        }
    };
    let rows = options
        .into_iter()
        .enumerate()
        .map(|(index, (code, name))| {
            let chosen = selected == code.map(Lang::from_tag);
            let choose = choose.clone();
            div()
                .id(("language", index))
                .role(gpui::Role::ListBoxOption)
                .aria_selected(chosen)
                .aria_label(name)
                .flex_none()
                .flex()
                .items_center()
                .mirror(lang.is_rtl())
                .gap_2()
                .h(gpui::px(34.))
                .px_3()
                .rounded_md()
                .cursor_pointer()
                .when(index == cursor, |d| {
                    d.bg(theme.raised).text_color(theme.accent)
                })
                .hover(|st| st.bg(theme.raised))
                .child(flag(code, theme))
                .child(div().flex_1().child(name))
                .when(chosen, |d| d.child(icon("check", 14., theme.accent)))
                .on_click(move |_, window, cx| choose(Some(code), window, cx))
        });
    let list = div()
        .id("language-list")
        .role(gpui::Role::ListBox)
        .flex()
        .flex_col()
        .max_h(gpui::px(204.))
        .overflow_y_scroll()
        .track_scroll(&state.ui.language_scroll)
        .children(rows)
        .when(count == 0, |d| {
            d.child(note(tr(lang, "app.noLanguages"), theme))
        });
    base.child(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(row(lang.is_rtl()).child(Field(search, "language-search", theme)))
            .child(list)
            .capture_action({
                let choose = choose.clone();
                move |_: &super::text_input::Enter, window, cx| {
                    if active.is_some() {
                        choose(active, window, cx)
                    }
                    cx.stop_propagation();
                }
            })
            .capture_action({
                let model = model.clone();
                move |_: &super::text_input::Up, _, cx| move_cursor(&model, cursor, count, true, cx)
            })
            .capture_action({
                let model = model.clone();
                move |_: &super::text_input::Down, _, cx| {
                    move_cursor(&model, cursor, count, false, cx)
                }
            })
            .capture_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" {
                    choose(None, window, cx);
                    cx.stop_propagation();
                    window.prevent_default();
                }
            }),
    )
}

fn move_cursor(model: &Entity<AppModel>, cursor: usize, count: usize, up: bool, cx: &mut App) {
    if count > 0 {
        model.update(cx, |m, cx| {
            let next = if up {
                (cursor + count - 1) % count
            } else {
                (cursor + 1) % count
            };
            m.ui.language_cursor = next;
            m.ui.language_scroll.scroll_to_item(next);
            cx.notify();
        });
    }
    cx.stop_propagation();
}

fn receiving(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    inputs: &SettingsInputs,
    theme: Theme,
) -> Div {
    let lang = state.lang();
    let settings = &snapshot.settings;
    let folder = settings
        .destination
        .clone()
        .or_else(|| AppPaths::system().map(|p| p.download_dir));

    let shown = folder.as_ref().map_or_else(
        || tr(lang, "settingsTab.receive.downloads").to_string(),
        |p| p.display().to_string(),
    );
    let choose = button(
        "choose-folder",
        tr(lang, "app.chooseFolder"),
        ButtonKind::Secondary,
        theme,
    )
    .on_click(on_click(model, |m, cx| m.pick_destination(cx)));
    let open = folder.map(|path| {
        let model = model.clone();
        button(
            "open-folder",
            tr(lang, "app.openFolder"),
            ButtonKind::Secondary,
            theme,
        )
        .on_click(move |_, _, cx| {
            // It does not exist before the first transfer.
            match std::fs::create_dir_all(&path) {
                Ok(()) => cx.open_with_system(&path),
                Err(error) => model.update(cx, |m, cx| m.folder_failed(&error, cx)),
            }
        })
    });
    let reset = settings.destination.is_some().then(|| {
        button(
            "reset-folder",
            tr(lang, "app.resetDefault"),
            ButtonKind::Secondary,
            theme,
        )
        .on_click(on_click(model, |m, cx| {
            m.change_settings(|s| s.destination = None, cx)
        }))
    });

    let modes = [
        (QuickSave::Off, "save-off", "general.off"),
        (
            QuickSave::Favorites,
            "save-favorites",
            "receiveTab.quickSave.favorites",
        ),
        (QuickSave::On, "save-on", "general.on"),
    ]
    .map(|(mode, id, key)| {
        let selected = settings.quick_save == mode;
        choice(id, tr(lang, key), selected, model, theme, move |s| {
            s.quick_save = mode
        })
    });

    let has_pin = settings.receive_pin.as_ref().is_some_and(|p| !p.is_empty());
    let set_pin = button(
        "set-pin",
        tr(lang, "general.save"),
        ButtonKind::Primary,
        theme,
    )
    .on_click({
        let input = inputs.pin.clone();
        let model = model.clone();
        move |_, _, cx| save_pin(&input, &model, cx)
    });
    let remove_pin = has_pin.then(|| {
        button(
            "remove-pin",
            tr(lang, "app.removePin"),
            ButtonKind::Danger,
            theme,
        )
        .on_click(on_click(model, |m, cx| {
            m.change_settings(|s| s.receive_pin = None, cx)
        }))
    });

    card(theme)
        .child(heading(tr(lang, "settingsTab.receive.title")))
        .child(label(tr(lang, "settingsTab.receive.destination"), theme))
        .child(div().min_w_0().text_sm().child(shown))
        .child(
            row(lang.is_rtl())
                .child(choose)
                .children(open)
                .children(reset),
        )
        .child(label(tr(lang, "general.quickSave"), theme))
        .child(row(lang.is_rtl()).children(modes))
        .child(label(tr(lang, "settingsTab.receive.requirePin"), theme))
        .child(note(
            tr(
                lang,
                if has_pin {
                    "app.pinSet"
                } else {
                    "app.pinNotSet"
                },
            ),
            theme,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .mirror(lang.is_rtl())
                .child(Field(inputs.pin.clone(), "pin-setting", theme))
                .child(set_pin)
                .children(remove_pin),
        )
        .child(toggle(
            "keep-timestamps",
            tr(lang, "app.keepTimestamps"),
            settings.preserve_timestamps,
            lang.is_rtl(),
            model,
            theme,
            |s| s.preserve_timestamps = !s.preserve_timestamps,
        ))
}

fn network(
    state: &AppModel,
    snapshot: &Snapshot,
    model: &Entity<AppModel>,
    inputs: &SettingsInputs,
    theme: Theme,
) -> Div {
    let lang = state.lang();
    let field = |key: &'static str, input: &Entity<TextInput>, name: &'static str| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(label(tr(lang, key), theme))
            .child(row(lang.is_rtl()).child(Field(input.clone(), name, theme)))
            .when(
                matches!(
                    (name, state.ui.settings_error),
                    ("port", Some((Section::Network, "app.badPort")))
                        | ("group", Some((Section::Network, "app.badGroup")))
                ),
                |this| this.children(error_line(state, Section::Network, theme)),
            )
    };
    let apply = button(
        "apply-network",
        tr(lang, "app.apply"),
        ButtonKind::Primary,
        theme,
    )
    .debug_selector(|| "apply-network".to_string())
    .on_click({
        let fields =
            [&inputs.port, &inputs.group, &inputs.allow, &inputs.block].map(|field| field.clone());
        let model = model.clone();
        move |_, _, cx| apply_network(&fields, &model, cx)
    });
    let https = state.ui.pending_https.unwrap_or(snapshot.settings.https);
    let fingerprint = snapshot.fingerprint.clone();
    let copy_label = if state.ui.copied == Some(Copied::Fingerprint) {
        "app.copied"
    } else {
        "general.copy"
    };
    let copy = button(
        "copy-fingerprint",
        tr(lang, copy_label),
        ButtonKind::Secondary,
        theme,
    )
    .on_click(on_click(model, move |m, cx| {
        m.copy(Copied::Fingerprint, fingerprint.clone(), cx)
    }));

    card(theme)
        .child(heading(tr(lang, "settingsTab.network.title")))
        .child(field("settingsTab.network.port", &inputs.port, "port"))
        .child(field(
            "settingsTab.network.multicastGroup",
            &inputs.group,
            "group",
        ))
        .child(field("app.allowList", &inputs.allow, "allow"))
        .child(field("app.blockList", &inputs.block, "block"))
        .child(note(tr(lang, "app.patternsHint"), theme))
        .child(
            div()
                .id("https")
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .mirror(lang.is_rtl())
                .child(label(tr(lang, "settingsTab.network.encryption"), theme))
                .child(switch(https, theme))
                .on_click(on_click(model, move |m, cx| {
                    m.ui.pending_https = Some(!https);
                    cx.notify();
                })),
        )
        .when(!https, |this| {
            this.child(warning(tr(lang, "app.httpsWarning"), theme))
        })
        .child(row(lang.is_rtl()).child(apply))
        .child(note(tr(lang, "app.restartNote"), theme))
        // The whole value, broken into lines: it has no spaces to wrap at.
        .child(label("SHA-256", theme))
        .children(snapshot.fingerprint.as_bytes().chunks(32).map(|line| {
            div()
                .text_xs()
                .child(String::from_utf8_lossy(line).into_owned())
        }))
        .child(row(lang.is_rtl()).child(copy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_fields_are_validated() {
        assert_eq!(parse_port(" 53317 "), Some(53317));
        assert_eq!(parse_port("0"), None);
        assert_eq!(parse_port("65536"), None);
        assert_eq!(
            parse_group("224.0.0.167"),
            Some(Ipv4Addr::new(224, 0, 0, 167))
        );
        assert_eq!(parse_group("192.168.1.1"), None);
        assert_eq!(parse_patterns(" , "), None);
        assert_eq!(
            parse_patterns("10.*.*.*, 192.168.1.5,"),
            Some(vec!["10.*.*.*".to_string(), "192.168.1.5".to_string()])
        );
    }
}
