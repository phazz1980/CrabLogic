//! Free texts on the drawing sheets (`specs/panel-text`): lines one under the other, moved by hand
//! like the other texts of a sheet.

use crab_core::{PanelLayout, SheetId};

use crate::canvas::{Align, Canvas, INK, WEAK};

/// The step between the lines of a text, in sizes of its font.
const LINE_STEP: f32 = 1.25;

/// Draws the free texts of the sheet `sheet`. A text without any letter shows a mark, so that it
/// can still be found and picked.
pub(crate) fn draw_texts(c: &mut Canvas, layout: &PanelLayout, sheet: SheetId) {
    for t in layout.texts.iter().filter(|t| t.sheet == sheet) {
        c.begin_label(&t.key());
        if t.text.trim().is_empty() {
            c.text(t.x, t.y + t.size / 2.0, "¶", t.size, Align::Left, WEAK);
        }
        for (i, line) in t.text.lines().enumerate() {
            let y = t.y + t.size / 2.0 + i as f32 * t.size * LINE_STEP;
            if t.bold {
                c.bold(t.x, y, line, t.size, Align::Left, INK);
            } else {
                c.text(t.x, y, line, t.size, Align::Left, INK);
            }
        }
        c.end_label();
    }
}
