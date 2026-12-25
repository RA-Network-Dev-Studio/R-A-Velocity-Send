//! Small building blocks shared by the views.

use crate::app::AppModel;
use crate::theme::Theme;
use gpui::{
    App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, Hsla, SharedString, Stateful,
    Window, div, prelude::*, px, relative,
};

/// A click handler that changes the model.
pub fn on_click(
    model: &Entity<AppModel>,
    action: impl Fn(&mut AppModel, &mut Context<AppModel>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let model = model.clone();
    move |_, _, cx| model.update(cx, |model, cx| action(model, cx))
}

#[derive(Clone, Copy)]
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
    let (background, text) = match kind {
        ButtonKind::Primary => (theme.accent, theme.on_accent),
        ButtonKind::Secondary => (theme.raised, theme.text),
        ButtonKind::Danger => (theme.raised, theme.danger),
    };
    div()
        .id(id)
        .flex_none()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(background)
        .text_color(text)
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|style| style.opacity(0.85))
        .active(|style| style.opacity(0.7))
        .child(label.into())
}

pub fn card(theme: Theme) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
}

pub fn progress_bar(fraction: f32, color: Hsla, height: f32, theme: Theme) -> Div {
    div()
        .w_full()
        .h(px(height))
        .rounded_full()
        .bg(theme.raised)
        .child(
            div()
                .h_full()
                .w(relative(fraction))
                .rounded_full()
                .bg(color),
        )
}

pub fn checkbox(checked: bool, theme: Theme) -> Div {
    div()
        .flex_none()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .border_1()
        .border_color(if checked { theme.accent } else { theme.muted })
        .when(checked, |this| {
            this.bg(theme.accent)
                .child(div().size(px(8.)).bg(theme.on_accent))
        })
}
