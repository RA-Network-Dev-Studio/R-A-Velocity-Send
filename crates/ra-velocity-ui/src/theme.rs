//! Design tokens of the prototype's `index.css`.

use gpui::{Hsla, WindowAppearance, rgba};
use localsend_core::settings::ThemeMode;

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    /// The tint over the blurred desktop.
    pub background: Hsla,
    /// Title bar and toolbar glass.
    pub chrome: Hsla,
    /// Cards.
    pub surface: Hsla,
    pub surface_hover: Hsla,
    /// Dialogs, which must stay readable over content.
    pub sheet: Hsla,
    /// Secondary buttons, tracks and selected rows.
    pub raised: Hsla,
    /// Text fields and segmented tracks.
    pub input: Hsla,
    pub border: Hsla,
    /// The specular edge of glass.
    pub rim: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    /// The far end of accent gradients.
    pub accent2: Hsla,
    /// Text on top of `accent`.
    pub on_accent: Hsla,
    pub success: Hsla,
    pub danger: Hsla,
    /// Dims the window behind a dialog.
    pub scrim: Hsla,
    /// The three soft lights behind the glass.
    pub aurora: [Hsla; 3],
}

/// `0xRRGGBBAA`.
fn c(value: u32) -> Hsla {
    rgba(value).into()
}

/// Linux compositors may not blur, so the backdrop stays opaque there.
pub(crate) const OPAQUE: bool = cfg!(any(target_os = "linux", target_os = "freebsd"));

impl Theme {
    pub fn resolve(mode: ThemeMode, system: WindowAppearance) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
            ThemeMode::System => match system {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
                _ => Self::light(),
            },
        }
    }

    /// Neon Midnight Glass.
    pub fn dark() -> Self {
        let mut theme = Self {
            dark: true,
            background: c(0x15213178),
            chrome: c(0x0f192740),
            surface: c(0x1b2b4066),
            surface_hover: c(0x26395485),
            sheet: c(0x17253af7),
            raised: c(0x283e5c6e),
            input: c(0x0a121d59),
            border: c(0x94a3b829),
            rim: c(0x00e5ff40),
            text: c(0xf1f5f9ff),
            secondary: c(0xdbe5f0ff),
            muted: c(0xb4c4d9ff),
            accent: c(0x00e5ffff),
            accent2: c(0x6366f1ff),
            on_accent: c(0x06131fff),
            success: c(0x34d399ff),
            danger: c(0xf43f5eff),
            scrim: c(0x050a12b8),
            aurora: [c(0x00e5ff2b), c(0x6366f142), c(0x38bdf82b)],
        };
        if OPAQUE {
            theme.background.a = 1.;
        }
        theme
    }

    /// Frosted Ice Glass.
    pub fn light() -> Self {
        let mut theme = Self {
            dark: false,
            background: c(0xf3f4f485),
            chrome: c(0xf8fafc4d),
            surface: c(0xffffff7a),
            surface_hover: c(0xffffffa8),
            sheet: c(0xfffffff7),
            raised: c(0xffffff6e),
            input: c(0x1521310c),
            border: c(0x1521311a),
            rim: c(0xffffffe6),
            text: c(0x152131ff),
            secondary: c(0x2b3b52ff),
            muted: c(0x3f4d63ff),
            accent: c(0x0369a1ff),
            accent2: c(0x4f46e5ff),
            on_accent: c(0xffffffff),
            success: c(0x047857ff),
            danger: c(0xe11d48ff),
            scrim: c(0x15213170),
            aurora: [c(0x0284c740), c(0x6366f130), c(0x0ea5e934)],
        };
        if OPAQUE {
            theme.background.a = 1.;
        }
        theme
    }

    /// The uninstaller's rose variant of the dark glass.
    pub fn crimson() -> Self {
        Self {
            background: if OPAQUE { c(0x1a1420ff) } else { c(0x1a142078) },
            border: c(0xfb71852e),
            rim: c(0xfb71853d),
            accent: c(0xfb7185ff),
            accent2: c(0xbe123cff),
            aurora: [c(0xf43f5e42), c(0x6366f129), c(0xbe123c38)],
            ..Self::dark()
        }
    }
}

/// `color` at the given opacity.
pub(crate) fn alpha(mut color: Hsla, a: f32) -> Hsla {
    color.a = a;
    color
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backdrop_lets_the_blur_through_where_there_is_one() {
        for theme in [Theme::dark(), Theme::light(), Theme::crimson()] {
            if OPAQUE {
                assert!(theme.background.a >= 1.);
            } else {
                assert!(theme.background.a < 0.6);
                assert!(theme.surface.a < 0.6);
            }
            // Dialogs stay readable over the content behind them.
            assert!(theme.sheet.a > 0.9);
        }
    }
}
