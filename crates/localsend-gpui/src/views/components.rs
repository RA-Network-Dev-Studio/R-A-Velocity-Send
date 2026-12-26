//! Small building blocks shared by the views.

use crate::app::AppModel;
use gpui::{App, ClickEvent, Context, Entity, Styled, Window};

/// A click handler that changes the model.
pub fn on_click(
    model: &Entity<AppModel>,
    action: impl Fn(&mut AppModel, &mut Context<AppModel>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let model = model.clone();
    move |_, _, cx| model.update(cx, |model, cx| action(model, cx))
}

pub use ra_velocity_ui::{ButtonKind, button, checkbox, glass as card, progress_bar};

/// Layout for right-to-left languages.
pub trait Mirror: Styled + Sized {
    /// Runs a horizontal row from the right when `rtl`.
    fn mirror(self, rtl: bool) -> Self {
        if rtl { self.flex_row_reverse() } else { self }
    }

    /// Aligns text to the side reading starts on. Children inherit it.
    fn align_text(self, rtl: bool) -> Self {
        if rtl {
            self.text_right()
        } else {
            self.text_left()
        }
    }
}

impl<T: Styled> Mirror for T {}
