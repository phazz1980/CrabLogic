//! `[layout]` of the project file: block coordinates, used only by the editor.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    /// Names and comments of sheets; sheets without them need no entry.
    #[serde(rename = "sheet", default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<SheetInfo>,
    /// Positions keyed by block id.
    #[serde(rename = "block", default, skip_serializing_if = "BTreeMap::is_empty")]
    pub blocks: BTreeMap<String, BlockPos>,
    /// Hand-set routes keyed by the input the link enters ("block.port").
    #[serde(rename = "wire", default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wires: BTreeMap<String, WireRoute>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SheetInfo {
    pub number: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub comment: String,
    /// The blocks of the sheet run in a background task (the second core of the ESP32).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// Period of a background sheet on a single-core chip, ms; 0 is the default.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub period: u32,
    /// The sheet is switched off: its blocks are left out of the check and the build.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

/// Default period of a background sheet on a single-core chip, ms.
pub const DEFAULT_BACKGROUND_PERIOD_MS: u32 = 10;

/// Manual route of a link. A link without an entry is routed automatically.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct WireRoute {
    /// Where the middle segment runs, in sheet coordinates: x of the vertical segment
    /// for a link going forward. The egui editor also keeps the y of a link going back here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend: Option<f32>,
    /// y of the horizontal segment in sheet coordinates, for a link going forward or back.
    /// Set on its own: setting `bend` or `bend_y` leaves the other one as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend_y: Option<f32>,
    /// Drawn as two labelled stubs, like a link between sheets.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub broken: bool,
}

impl Layout {
    pub fn is_empty(&self) -> bool {
        self.sheets.is_empty() && self.blocks.is_empty() && self.wires.is_empty()
    }

    /// Key of a link in `wires`.
    pub fn wire_key(to: &crate::PortRef) -> String {
        format!("{}.{}", to.block, to.port)
    }

    pub fn sheet(&self, number: u32) -> Option<&SheetInfo> {
        self.sheets.iter().find(|s| s.number == number)
    }

    /// The sheet is switched off.
    pub fn is_disabled(&self, number: u32) -> bool {
        self.sheet(number).is_some_and(|s| s.disabled)
    }

    /// The blocks of the sheet run in the background task.
    pub fn is_background(&self, number: u32) -> bool {
        self.sheet(number).is_some_and(|s| s.background)
    }

    /// Period of the background sheet when it runs inside `loop()`, ms.
    pub fn background_period(&self, number: u32) -> u32 {
        match self.sheet(number).map_or(0, |s| s.period) {
            0 => DEFAULT_BACKGROUND_PERIOD_MS,
            p => p,
        }
    }
}

/// Place of a block: whole pixels, so a saved project opens pixel for pixel (specs/canvas-rules).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockPos {
    /// Number of the sheet (board) the block is drawn on, starting from 1.
    #[serde(default = "first_sheet")]
    pub sheet: u32,
    #[serde(deserialize_with = "whole_px")]
    pub x: i32,
    #[serde(deserialize_with = "whole_px")]
    pub y: i32,
}

fn first_sheet() -> u32 {
    1
}

impl BlockPos {
    /// A place from drawing coordinates, rounded to whole pixels.
    pub fn from_f32(sheet: u32, x: f32, y: f32) -> Self {
        Self {
            sheet,
            x: round_px(x),
            y: round_px(y),
        }
    }

    /// The place as drawing coordinates.
    #[allow(clippy::cast_precision_loss)]
    pub fn xy_f32(&self) -> (f32, f32) {
        (self.x as f32, self.y as f32)
    }
}

/// A drawing coordinate as whole pixels (half away from zero).
#[allow(clippy::cast_possible_truncation)]
fn round_px(v: f32) -> i32 {
    v.round().clamp(-1.0e9, 1.0e9) as i32
}

/// A coordinate written as an integer, or as a float by older versions (rounded half away
/// from zero).
fn whole_px<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Px {
        Int(i64),
        Float(f64),
    }
    let v = match Px::deserialize(d)? {
        Px::Int(v) => v,
        // The value is a coordinate on the sheet, far below the i64 range.
        #[allow(clippy::cast_possible_truncation)]
        Px::Float(v) => v.round() as i64,
    };
    i32::try_from(v).map_err(|_| serde::de::Error::custom(format!("координата {v} вне диапазона")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_bends_round_trip_and_old_files_still_load() {
        // Old file: only `bend`, read unchanged; the new field is not written while unset.
        let old = "[wire.\"b.in\"]\nbend = 120.0\n";
        let layout: Layout = toml::from_str(old).unwrap();
        assert_eq!(layout.wires["b.in"].bend_y, None);
        assert!(!toml::to_string(&layout).unwrap().contains("bend_y"));

        // Both bends saved, read back, and cleared again.
        let mut layout = layout;
        layout.wires.get_mut("b.in").unwrap().bend_y = Some(-40.5);
        let text = toml::to_string(&layout).unwrap();
        let back: Layout = toml::from_str(&text).unwrap();
        assert_eq!(back, layout);
        assert_eq!(back.wires["b.in"].bend, Some(120.0));
        assert_eq!(back.wires["b.in"].bend_y, Some(-40.5));

        let mut back = back;
        back.wires.get_mut("b.in").unwrap().bend_y = None;
        let text = toml::to_string(&back).unwrap();
        assert!(!text.contains("bend_y"), "{text}");
        assert_eq!(toml::from_str::<Layout>(&text).unwrap(), back);
    }
}
