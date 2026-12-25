//! Small building blocks shared by the views.

use crate::app::AppModel;
use gpui::{App, ClickEvent, Context, Entity, Window};

/// A click handler that changes the model.
pub fn on_click(
    model: &Entity<AppModel>,
    action: impl Fn(&mut AppModel, &mut Context<AppModel>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let model = model.clone();
    move |_, _, cx| model.update(cx, |model, cx| action(model, cx))
}

pub use ra_velocity_ui::{ButtonKind, button, checkbox, glass as card, progress_bar};
