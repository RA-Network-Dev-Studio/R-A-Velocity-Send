//! Colors for the light and dark appearance.

use gpui::{Hsla, WindowAppearance, rgb, rgba};
use localsend_core::settings::ThemeMode;

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub background: Hsla,
    pub sidebar: Hsla,
    /// Cards and dialogs.
    pub surface: Hsla,
    /// Secondary buttons, tracks and selected rows.
    pub raised: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    /// Text on top of `accent`.
    pub on_accent: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
    /// Dims the window behind a dialog.
    pub scrim: Hsla,
}

impl Theme {
    pub fn resolve(mode: ThemeMode, system: WindowAppearance) -> Self {
        let dark = match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => matches!(
                system,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let color = |d: u32, l: u32| -> Hsla { rgb(if dark { d } else { l }).into() };
        Self {
            dark,
            background: color(0x101414, 0xf4fbf9),
            sidebar: color(0x161c1c, 0xe6f2ef),
            surface: color(0x1a2121, 0xffffff),
            raised: color(0x263030, 0xdcebe8),
            border: color(0x2f3b3a, 0xc9dbd7),
            text: color(0xe0e3e2, 0x161d1c),
            muted: color(0x93a09d, 0x52605d),
            accent: color(0x4db6ac, 0x00796b),
            on_accent: color(0x062b27, 0xffffff),
            success: color(0x66bb6a, 0x2e7d32),
            danger: color(0xef7b73, 0xc62828),
            scrim: rgba(if dark { 0x000000b0 } else { 0x10201e70 }).into(),
        }
    }
}
