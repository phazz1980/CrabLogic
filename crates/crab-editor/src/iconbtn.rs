//! Small icon buttons of the left panel; now drawn by the Material widgets (`md`) with the own
//! icon set, the old caption kept as the hover text.

use eframe::egui::{Response, Ui};

/// What the button does; picks the icon.
#[derive(Clone, Copy)]
pub enum Icon {
    Designer,
}

impl Icon {
    fn icon(self) -> crate::icons::Icon {
        match self {
            Icon::Designer => crate::icons::Icon::Edit,
        }
    }
}

/// A small icon button. `hint` is the translated caption shown on hover.
pub fn icon_button(ui: &mut Ui, enabled: bool, icon: Icon, hint: &str) -> Response {
    crate::md::icon_button(ui, icon.icon(), hint, enabled, false)
}
