use crate::theme::{OPAQUE, Theme, alpha};
use gpui::{
    Animation, AnimationExt as _, App, AssetSource, Background, Bounds, BoxShadow, ClickEvent, Div,
    ElementId, FontWeight, Hsla, Image, ImageFormat, Img, Pixels, SharedString, Stateful, Svg,
    TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowControlArea,
    WindowOptions, black, div, img, linear_color_stop, linear_gradient, point, prelude::*, px,
    relative, rgb, rgba, size, svg, white,
};
use std::borrow::Cow;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

pub const FONT_DISPLAY: &str = "Plus Jakarta Sans";
// DirectWrite exposes the optical size in the bundled family name.
pub const FONT_BODY: &str = if cfg!(windows) {
    "DM Sans 14pt"
} else {
    "DM Sans"
};
pub const FONT_MONO: &str = "JetBrains Mono";

macro_rules! fonts {
    ($($file:literal),*) => {
        [$(include_bytes!(concat!("../../../assets/fonts/", $file)).as_slice()),*]
    };
}

/// Registers the design's typefaces. On failure the system fonts are used.
pub fn load_fonts(cx: &App) {
    let fonts = fonts!(
        "PlusJakartaSans-SemiBold.ttf",
        "PlusJakartaSans-Bold.ttf",
        "DMSans-Regular.ttf",
        "DMSans-Medium.ttf",
        "DMSans-Bold.ttf",
        "JetBrainsMono-Regular.ttf",
        "JetBrainsMono-Medium.ttf"
    );
    if let Err(error) = cx
        .text_system()
        .add_fonts(fonts.into_iter().map(Cow::Borrowed).collect())
    {
        eprintln!("cannot load the bundled fonts: {error:#}");
    }
}

macro_rules! icons {
    ($($name:literal),*) => {
        const ICONS: &[(&str, &[u8])] = &[$((
            concat!("icons/", $name, ".svg"),
            include_bytes!(concat!("../../../assets/icons/", $name, ".svg")),
        )),*];
    };
}

icons!(
    "download",
    "send",
    "history",
    "settings",
    "radio",
    "wifi",
    "copy",
    "check",
    "shield-check",
    "pencil",
    "folder-open",
    "folder",
    "folder-plus",
    "file",
    "file-plus",
    "message-square",
    "cloud-upload",
    "trash-2",
    "refresh-cw",
    "search",
    "monitor",
    "laptop",
    "smartphone",
    "server",
    "globe",
    "star",
    "x",
    "minus",
    "square",
    "sun",
    "moon",
    "arrow-down-left",
    "arrow-up-right",
    "arrow-right",
    "arrow-left",
    "hard-drive",
    "circle-check",
    "loader-circle",
    "triangle-alert",
    "shield-alert",
    "zap"
);

/// Serves the embedded icons to GPUI.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect())
    }
}

/// A Lucide icon, `side` wide and high.
pub fn icon(name: &str, side: f32, color: Hsla) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .flex_none()
        .size(px(side))
        .text_color(color)
}

fn png(bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
}

static LOGO_DARK: LazyLock<Arc<Image>> = LazyLock::new(|| {
    png(include_bytes!(
        "../../../assets/img/R&A-Velocity-Send-dark-256.png"
    ))
});
static LOGO_LIGHT: LazyLock<Arc<Image>> = LazyLock::new(|| {
    png(include_bytes!(
        "../../../assets/img/R&A-Velocity-Send-light-256.png"
    ))
});

/// The square logo, `side` wide and high.
pub fn logo(dark: bool, side: Pixels) -> Img {
    let image = if dark { &LOGO_DARK } else { &LOGO_LIGHT };
    img(Arc::clone(image)).flex_none().size(side)
}

pub fn shadow(y: f32, blur: f32, spread: f32, color: Hsla) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

/// The one-pixel highlight along the top inner edge of glass.
pub fn specular(theme: Theme) -> BoxShadow {
    BoxShadow {
        inset: true,
        ..shadow(
            1.,
            0.,
            0.,
            alpha(white(), if theme.dark { 0.18 } else { 0.9 }),
        )
    }
}

/// The fill of a glass bar: light along the top, fading into the chrome tint.
pub fn sheen(theme: Theme) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(alpha(white(), if theme.dark { 0.07 } else { 0.4 }), 0.),
        linear_color_stop(theme.chrome, 1.),
    )
}

/// A frosted card.
pub fn glass(theme: Theme) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_3()
        .p_5()
        .rounded(px(22.))
        .border_1()
        .border_color(theme.rim)
        .bg(theme.surface)
        .shadow(vec![
            specular(theme),
            // GPUI also paints this under the card, where it shows through the
            // glass, so it has to stay faint.
            shadow(
                10.,
                24.,
                -14.,
                alpha(black(), if theme.dark { 0.14 } else { 0.06 }),
            ),
        ])
}

/// A small rounded glass capsule.
pub fn capsule(theme: Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .rounded_full()
        .border_1()
        .border_color(theme.border)
        .bg(theme.raised)
        .shadow(vec![specular(theme)])
        .text_xs()
}

#[derive(Clone, Copy, PartialEq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Danger,
}

/// A button without its click handler.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: ButtonKind,
    theme: Theme,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .px_4()
        .py_2()
        .rounded(px(14.))
        .border_1()
        .text_sm()
        .font_family(FONT_BODY)
        .min_h(px(38.))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|style| style.opacity(0.86))
        .active(|style| style.opacity(0.7));
    let base = match kind {
        ButtonKind::Primary => base
            .border_color(alpha(white(), 0.3))
            .bg(linear_gradient(
                100.,
                linear_color_stop(theme.accent, 0.),
                linear_color_stop(theme.accent2, 1.),
            ))
            .text_color(theme.on_accent)
            .shadow(vec![shadow(10., 24., -8., alpha(theme.accent, 0.55))]),
        ButtonKind::Secondary => base
            .font_weight(FontWeight::NORMAL)
            .border_color(theme.border)
            .bg(theme.raised)
            .text_color(theme.text)
            .shadow(vec![specular(theme)]),
        ButtonKind::Danger => base
            .border_color(alpha(white(), 0.2))
            .bg(linear_gradient(
                135.,
                linear_color_stop(rgb(0xe11d48), 0.),
                linear_color_stop(rgb(0xbe123c), 1.),
            ))
            .text_color(white())
            .shadow(vec![shadow(10., 24., -8., rgba(0xe11d487a).into())]),
    };
    let label = label.into();
    base.when(!label.is_empty(), |b| b.child(label))
}

/// The one action a screen asks for: a large primary button with a halo.
pub fn glow_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: Theme,
) -> Stateful<Div> {
    button(id, label, ButtonKind::Primary, theme)
        .px_6()
        .py_3()
        .shadow(vec![
            shadow(0., 28., 0., alpha(theme.accent, 0.55)),
            shadow(10., 24., -8., alpha(theme.accent2, 0.6)),
        ])
}

pub fn checkbox(checked: bool, theme: Theme) -> Div {
    div()
        .flex_none()
        .size(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .border_1()
        .border_color(if checked { theme.accent } else { theme.muted })
        .when(checked, |this| {
            this.bg(theme.accent)
                .child(icon("check", 13., theme.on_accent))
        })
}

/// A switch in the style of iOS.
pub fn switch(on: bool, theme: Theme) -> Div {
    div()
        .flex_none()
        .w(px(40.))
        .h(px(22.))
        .p(px(2.))
        .flex()
        .rounded_full()
        .bg(if on { theme.accent } else { theme.border })
        .when(on, |this| {
            this.justify_end()
                .shadow(vec![shadow(0., 12., -2., alpha(theme.accent, 0.5))])
        })
        .child(div().size(px(18.)).rounded_full().bg(white()))
}

/// A glowing bar with a light sweeping across it while unfinished.
pub fn progress_bar(fraction: f32, color: Hsla, height: f32, theme: Theme) -> Div {
    let fraction = fraction.clamp(0., 1.);
    let start = if color == theme.accent {
        theme.accent2
    } else {
        color
    };
    let fill = div()
        .h_full()
        .w(relative(fraction))
        .relative()
        .overflow_hidden()
        .rounded_full()
        .bg(linear_gradient(
            90.,
            linear_color_stop(start, 0.),
            linear_color_stop(color, 1.),
        ))
        .shadow(vec![shadow(0., 10., 0., alpha(color, 0.45))])
        .when(fraction > 0. && fraction < 1., |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(relative(0.3))
                    .rounded_full()
                    .bg(alpha(white(), 0.35))
                    .with_animation(
                        "sweep",
                        Animation::new(Duration::from_millis(1800)).repeat(),
                        |this, t| this.left(relative(t * 1.3 - 0.3)),
                    ),
            )
        });
    div()
        .w_full()
        .h(px(height))
        .rounded_full()
        .bg(theme.input)
        .child(fill)
}

/// The soft coloured lights behind the glass. Put it first in the window.
pub fn aurora(theme: Theme) -> Div {
    let orb = |color: Hsla| {
        div()
            .absolute()
            .size(px(300.))
            .rounded_full()
            .shadow(vec![shadow(0., 220., 30., color)])
    };
    let [a, b, c] = theme.aurora;
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .child(orb(a).top(px(-120.)).left(px(-100.)))
        .child(orb(b).top(px(-20.)).right(px(-130.)))
        .child(orb(c).bottom(px(-180.)).left(relative(0.3)))
}

type CloseHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The glass title bar with traffic lights. Windows handles the buttons
/// itself through the control areas; elsewhere `on_close` closes the window.
/// macOS draws its own lights.
pub fn title_bar(
    title: &'static str,
    subtitle: SharedString,
    right: Option<gpui::AnyElement>,
    theme: Theme,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let windows = cfg!(target_os = "windows");
    let macos = cfg!(target_os = "macos");
    let light = |id: &'static str, color: u32, area: WindowControlArea, mark: &str| {
        div()
            .id(id)
            .group("light")
            .size(px(14.))
            .rounded_full()
            .border_1()
            .border_color(rgba(0x00000026))
            .bg(rgb(color))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .window_control_area(area)
            .child(
                icon(mark, 9., rgba(0x000000b0).into())
                    .invisible()
                    .group_hover("light", |style| style.visible()),
            )
    };
    let close: CloseHandler = Box::new(on_close);
    let lights = div()
        .flex()
        .flex_none()
        .gap_2()
        .w(px(96.))
        .when(!macos, |this| {
            this.child(
                light("window-close", 0xff5f57, WindowControlArea::Close, "x")
                    .when(!windows, |b| b.on_click(close)),
            )
            .child(
                light("window-min", 0xfebc2e, WindowControlArea::Min, "minus")
                    .when(!windows, |b| b.on_click(|_, w, _| w.minimize_window())),
            )
            .child(
                light("window-max", 0x28c840, WindowControlArea::Max, "square")
                    .when(!windows, |b| b.on_click(|_, w, _| w.zoom_window())),
            )
        });
    let caption = div()
        .id("caption")
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .window_control_area(WindowControlArea::Drag)
        .when(!windows && !macos, |this| {
            this.on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                window.start_window_move()
            })
        })
        .child(
            div()
                .truncate()
                .font_family(FONT_DISPLAY)
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .truncate()
                .font_family(FONT_MONO)
                .text_xs()
                .text_color(theme.muted)
                .child(subtitle),
        );
    div()
        .flex_none()
        .w_full()
        .h(px(48.))
        .px_4()
        .flex()
        .items_center()
        .gap_3()
        .border_b_1()
        .border_color(theme.border)
        .bg(sheen(theme))
        .shadow(vec![specular(theme)])
        .child(lights)
        .child(caption)
        .child(
            div()
                .flex_none()
                .min_w(px(96.))
                .flex()
                .justify_end()
                .children(right),
        )
}

/// A window with a transparent title bar over a blurred backdrop.
pub fn window_options(
    title: &'static str,
    width: f32,
    height: f32,
    min: (f32, f32),
    cx: &App,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(width), px(height)),
            cx,
        ))),
        window_min_size: Some(size(px(min.0), px(min.1))),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_background: if OPAQUE {
            WindowBackgroundAppearance::Opaque
        } else {
            WindowBackgroundAppearance::Blurred
        },
        app_id: Some("ra-velocity-send".to_string()),
        ..Default::default()
    }
}

/// The window's root: tint, lights and the specular rim.
pub fn window_root(theme: Theme) -> Div {
    div()
        .size_full()
        .relative()
        .flex()
        .flex_col()
        .font_family(FONT_BODY)
        .bg(theme.background)
        .text_color(theme.text)
        .border_1()
        .border_color(theme.rim)
        .child(aurora(theme))
}
