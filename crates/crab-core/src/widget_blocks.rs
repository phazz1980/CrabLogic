//! «Виджет веб» and «Виджет экран»: the widgets of the web page and of the screens are offered as one block
//! each, and the kind of the widget is chosen in the block (`specs/widget-block`). The project keeps the
//! concrete kind (`web_button`, `disp_text`), so the check, the simulator and the code generator are unchanged;
//! choosing another kind of the family only swaps the kind of the block and keeps what still fits.

use crate::edit::EditError;
use crate::{Library, Project};

/// Widgets of the web page, in the order of the list of kinds.
pub const WEB_WIDGETS: [&str; 19] = [
    "web_value",
    "web_label",
    "web_led",
    "web_gauge",
    "web_tank",
    "web_chart",
    "web_button",
    "web_switch",
    "web_slider",
    "web_input",
    "web_select",
    "web_text_input",
    "web_text",
    "web_logger",
    "web_icon",
    "web_image",
    "web_shape",
    "web_clock",
    "web_net",
];

/// Display-only widgets write to the shared web item solely when an actual input feeds them.
/// Its definition in the project tree is not itself a writer.
pub fn is_web_sink(kind: &str) -> bool {
    matches!(
        kind,
        "web_led"
            | "web_icon"
            | "web_gauge"
            | "web_tank"
            | "web_value"
            | "web_chart"
            | "web_text"
            | "web_logger"
    )
}

impl crate::Logic {
    /// Unlike a compiler default of zero, a connected input, constant or variable binding is a real writer.
    pub fn widget_input_driven(&self, block: &crate::Block, def: &crate::BlockDef) -> bool {
        def.active_inputs(&block.params).any(|port| {
            block.consts.contains_key(&port.name)
                || block.bound.contains_key(&port.name)
                || self
                    .links
                    .iter()
                    .any(|link| link.to.block == block.id && link.to.port == port.name)
        })
    }
}

/// Widgets of the screens.
pub const SCREEN_WIDGETS: [&str; 6] = [
    "disp_value",
    "disp_text",
    "disp_string",
    "disp_led",
    "disp_bar",
    "disp_icon",
];

/// Name of the block that offers the widgets of the web page.
pub const WEB_BLOCK_NAME: &str = "Виджет веб";
/// Name of the block that offers the widgets of the screens.
pub const SCREEN_BLOCK_NAME: &str = "Виджет экран";

/// The kinds a widget of kind `kind` can be switched to (itself included); empty for other blocks.
pub fn family(kind: &str) -> &'static [&'static str] {
    if WEB_WIDGETS.contains(&kind) {
        &WEB_WIDGETS
    } else if SCREEN_WIDGETS.contains(&kind) {
        &SCREEN_WIDGETS
    } else {
        &[]
    }
}

impl Project {
    /// A widget card on a sheet (a copy of a widget, see `Block::tag`) shows another widget of its family:
    /// the card takes its kind and parameters, links go to the same-named ports while they exist and fit
    /// by type, the others are removed, and the card is renamed after the new widget. Returns the new id of
    /// the card and how many links were removed.
    pub fn swap_widget(
        &mut self,
        lib: &Library,
        card: &str,
        widget: &str,
    ) -> Result<(String, usize), EditError> {
        let card_block = self.logic.blocks[self.block_index(card)?].clone();
        let source = self.logic.blocks[self.block_index(widget)?].clone();
        if card_block.tag.is_none()
            || source.tag.is_some()
            || family(&card_block.kind).is_empty()
            || family(&card_block.kind) != family(&source.kind)
        {
            return Err(EditError::UnknownType(source.kind));
        }
        let def = lib
            .get(&source.kind)
            .ok_or_else(|| EditError::UnknownType(source.kind.clone()))?
            .def
            .clone();
        if let Some(b) = self.logic.blocks.iter_mut().find(|b| b.id == card) {
            b.tag = Some(widget.to_owned());
            // The constants and bindings of ports the new kind lacks go with them.
            b.consts.retain(|name, _| def.input(name).is_some());
            b.inverted.retain(|name| def.output(name).is_some());
            b.inverted_inputs.retain(|name| def.input(name).is_some());
            b.bound.clear();
        }
        self.logic.sync_tags();
        let mut removed = Vec::new();
        self.logic.links.retain(|l| {
            let fits = (l.from.block != card || def.output(&l.from.port).is_some())
                && (l.to.block != card || def.input(&l.to.port).is_some());
            if !fits {
                removed.push(l.to.clone());
            }
            fits
        });
        for to in &removed {
            self.layout.wires.remove(&crate::Layout::wire_key(to));
        }
        let id = (2..)
            .map(|n| format!("{widget}_{n}"))
            .find(|id| id == card || self.logic.block(id).is_none())
            .expect("infinite range");
        if id != card {
            self.rename_block(card, &id)?;
        }
        Ok((id, removed.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_of_the_families_is_in_the_library() {
        let (lib, _) = Library::load("../../library").expect("library");
        for kind in WEB_WIDGETS.iter().chain(SCREEN_WIDGETS.iter()) {
            assert!(lib.get(kind).is_some(), "нет блока {kind}");
        }
        assert_eq!(family("web_button"), WEB_WIDGETS);
        assert_eq!(family("disp_text"), SCREEN_WIDGETS);
        assert!(family("and").is_empty());
    }
}
