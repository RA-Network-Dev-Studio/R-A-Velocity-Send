//! The Settings screen. Choices apply at once; text fields apply with a button
//! or Enter.

use super::components::{ButtonKind, Mirror as _, button, card, on_click};
use super::send::Field;
use super::text_input::{Submit, TextInput};
use crate::app::{AppModel, Copied};
use crate::i18n::{LANGUAGES, Lang, tr, trf};
use crate::theme::Theme;
use crate::updater::{CURRENT_VERSION, UpdateStatus};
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
        m.change_settings(
            |s| {
                s.port = port;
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
    wide: bool,
    theme: Theme,
) -> AnyElement {
    let column = || {
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            .when(wide, |this| this.flex_1())
    };
    div()
        .w_full()
        .flex()
        .gap_4()
        .when(!wide, |this| this.flex_col())
        .mirror(wide && state.lang().is_rtl())
        .child(
            column()
                .child(general(state, snapshot, model, inputs, theme))
                .child(updates(state, model, theme))
                .child(receiving(state, snapshot, model, inputs, theme)),
        )
        .child(
            column()
                .child(network(state, snapshot, model, inputs, theme))
                .child(danger_zone(model, state.lang().is_rtl(), theme)),
        )
        .into_any_element()
}

fn updates(state: &AppModel, model: &Entity<AppModel>, theme: Theme) -> Div {
    let lang = state.lang();
    let status = match &state.ui.update {
        UpdateStatus::Idle => None,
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
    let download = match &state.ui.update {
        UpdateStatus::Available(release) => {
            let url = release.download_url().to_string();
            Some(
                button(
                    "update-settings-download",
                    tr(lang, "app.update.download"),
                    ButtonKind::Primary,
                    theme,
                )
                .on_click(move |_, _, cx| cx.open_url(&url)),
            )
        }
        _ => None,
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
        .child(row(lang.is_rtl()).child(check).children(download))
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
        .child(label(tr(lang, "settingsTab.general.brightness"), theme))
        .child(row(lang.is_rtl()).children(themes))
        .child(label(tr(lang, "settingsTab.general.language"), theme))
        .child(languages(state, settings, model, theme))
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

fn languages(state: &AppModel, settings: &Settings, model: &Entity<AppModel>, theme: Theme) -> Div {
    let lang = state.lang();
    let system = tr(lang, "settingsTab.general.languageOptions.system");
    let current = match &settings.locale {
        None => system,
        Some(tag) => {
            let chosen = Lang::from_tag(tag);
            LANGUAGES
                .iter()
                .find(|(code, _)| Lang::from_tag(code) == chosen)
                .map_or(system, |(_, name)| *name)
        }
    };
    let open = state.ui.languages_open;
    let picker = button(
        "languages",
        format!("{current} {}", if open { "▴" } else { "▾" }),
        ButtonKind::Secondary,
        theme,
    )
    .debug_selector(|| "languages".to_string())
    .on_click(on_click(model, |m, cx| m.toggle_languages(cx)));

    let list = open.then(|| {
        let entry = |index: usize, code: Option<&'static str>, name: &'static str| {
            let selected = settings.locale.as_deref() == code;
            let kind = if selected {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            button(("language", index), name, kind, theme).on_click(on_click(
                model,
                move |m, cx| {
                    m.toggle_languages(cx);
                    m.change_settings(|s| s.locale = code.map(str::to_string), cx);
                },
            ))
        };
        let others = LANGUAGES
            .iter()
            .enumerate()
            .map(|(i, &(code, name))| entry(i + 1, Some(code), name));
        row(lang.is_rtl())
            .child(entry(0, None, system))
            .children(others)
    });

    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(row(lang.is_rtl()).child(picker))
        .when(open, |this| {
            this.child(note(tr(lang, "app.languageList"), theme))
        })
        .children(list)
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
            "https",
            tr(lang, "settingsTab.network.encryption"),
            settings.https,
            lang.is_rtl(),
            model,
            theme,
            |s| s.https = !s.https,
        ))
        .child(toggle(
            "keep-timestamps",
            tr(lang, "app.keepTimestamps"),
            settings.preserve_timestamps,
            lang.is_rtl(),
            model,
            theme,
            |s| s.preserve_timestamps = !s.preserve_timestamps,
        ))
        .when(!settings.https, |this| {
            this.child(warning(tr(lang, "app.httpsWarning"), theme))
        })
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
        .children(error_line(state, Section::Network, theme))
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
