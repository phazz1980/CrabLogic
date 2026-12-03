//! Typst calls of one sheet. Coordinates are in units of a quarter of a millimetre, y down, from
//! the top-left corner of the page; the Typst helpers are those of `crab_pdf::PRELUDE` plus
//! [`EXTRA`].

use std::fmt::Write as _;

use crab_pdf::quote;

use crate::hit::{op_bounds, Bounds};
use crate::scene::{Item, ItemKind, Port};

pub type Rgb = (u8, u8, u8);

pub const INK: Rgb = (0x20, 0x20, 0x20);
pub const WEAK: Rgb = (0x70, 0x70, 0x70);
/// Protective earth.
pub const EARTH: Rgb = (0x2e, 0x8b, 0x3a);

/// 24 V circuits.
pub const LOW: Rgb = (0x2a, 0x5d, 0xb0);

/// Line widths from the series of GOST IEC 61082-1 5.10 (0.25 and 0.5 mm: the ratio of two widths
/// of one kind of line is at least 2:1).
pub const THIN: f32 = 1.0;
pub const THICK: f32 = 2.0;
/// Sizes of the font. The standard (5.11) gives the height of the capital letters: 2.5, 3.5 and
/// 5 mm. The drawing font OpenGost Type B has capitals of 1000/1700 of its size, so the size of
/// the Typst font is that height times 1.7.
pub const TEXT: f32 = 17.0;
pub const TEXT_L: f32 = 24.0;
/// Small text: the numbers of the terminals.
pub const TEXT_S: f32 = 12.0;
/// Text of the designations and the ratings beside a symbol.
pub const TEXT_M: f32 = 14.0;
pub const TEXT_XL: f32 = 34.0;
/// The size of the font per unit of the height of the capitals.
#[cfg(test)]
pub const FONT_PER_CAP: f32 = 1.7;
/// Width of a character of the text, for the rooms the layout keeps free (the font is narrow,
/// about 0.4 of its size on average; the room is kept with some margin).
pub const CHAR_W: f32 = 0.5 * TEXT;
/// Radius of the dot of a terminal or a junction.
pub const DOT: f32 = 2.5;

/// Typst helpers that `crab_pdf::PRELUDE` does not have: dashes, outlines, bold text.
pub const EXTRA: &str = r##"#set text(font: GOST_FONTS, lang: "ru")
#let T(x, y, w, al, sz, c, s) = place(top + left, dx: x * u, dy: (y - sz) * u,
  box(width: w * u, height: 2 * sz * u, align(al + horizon,
    text(size: sz * u, top-edge: "cap-height", bottom-edge: "baseline", fill: rgb(c), s))))
#let WD(c, wd, ..p) = {
  let p = p.pos()
  for i in range(p.len() - 1) {
    place(top + left, line(start: (p.at(i).at(0) * u, p.at(i).at(1) * u),
      end: (p.at(i + 1).at(0) * u, p.at(i + 1).at(1) * u),
      stroke: stroke(paint: rgb(c), thickness: wd * u, cap: "butt", dash: "dashed")))
  }
}
#let RO(x, y, w, h, c, wd) = place(top + left, dx: x * u, dy: y * u,
  rect(width: w * u, height: h * u, fill: none, stroke: wd * u + rgb(c)))
#let CO(x, y, r, c, wd) = place(top + left, dx: (x - r) * u, dy: (y - r) * u,
  circle(radius: r * u, fill: none, stroke: wd * u + rgb(c)))
#let TB(x, y, w, al, sz, c, s) = place(top + left, dx: x * u, dy: (y - sz) * u,
  box(width: w * u, height: 2 * sz * u, align(al + horizon,
    text(size: sz * u, top-edge: "cap-height", bottom-edge: "baseline", stroke: 0.3 * u + rgb(c), fill: rgb(c), s))))
#let TU(x, y, w, al, sz, q, c, s) = place(top + left, dx: x * u, dy: y * u,
  rotate(-90deg * q, origin: top + left,
    box(width: w * u, height: 2 * sz * u, align(al + horizon,
      text(size: sz * u, top-edge: "cap-height", bottom-edge: "baseline", fill: rgb(c), s)))))
"##;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

fn hex((r, g, b): Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// One drawing operation of a sheet, in units of a quarter of a millimetre (y down). The sheets
/// keep the same drawing as the Typst calls, so that the editor can show a sheet without making a
/// PDF.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    /// A polyline; `dashed` for the mechanical links.
    Line {
        points: Vec<(f32, f32)>,
        width: f32,
        dashed: bool,
        rgb: Rgb,
    },
    /// Outline of a rectangle.
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        width: f32,
        rgb: Rgb,
    },
    /// Outline of a circle.
    Circle {
        x: f32,
        y: f32,
        r: f32,
        width: f32,
        rgb: Rgb,
    },
    /// Filled dot.
    Dot { x: f32, y: f32, r: f32, rgb: Rgb },
    /// Text vertically centred on `y`; `x` is the left edge, the middle or the right edge by
    /// `align`. `turn` quarter turns counter-clockwise (0..=3) turn the text about its start: 1
    /// runs up from `y`, 2 runs left from `x`, 3 runs down from `y`. A turned text keeps its
    /// align in the run direction; the middle line is `x` for 1 and 3, `y` for 0 and 2.
    Text {
        x: f32,
        y: f32,
        text: String,
        size: f32,
        align: Align,
        bold: bool,
        turn: u8,
        rgb: Rgb,
    },
}

/// Drawing of one sheet: the text of the Typst calls and the same drawing as a list of operations.
#[derive(Default)]
pub struct Canvas {
    out: String,
    ops: Vec<Op>,
    items: Vec<Item>,
    /// The item the operations being drawn belong to.
    current: Option<usize>,
    /// Offsets of the texts the user moved by hand, by label key.
    labels: std::collections::HashMap<String, LabelStyle>,
    /// The item to go back to after a label, and the offset of the label being drawn.
    saved: Option<Option<usize>>,
    style: LabelStyle,
    /// The device whose symbol is being drawn (empty: the sheet itself), the sheet's tag and how
    /// many times a text was drawn: every text gets a label key from them.
    owner: String,
    sheet: String,
    seen: std::collections::HashMap<String, usize>,
}

impl LabelStyle {
    fn size_or(&self, size: f32) -> f32 {
        if self.size > 0.0 {
            self.size
        } else {
            size
        }
    }
}

/// How a text moved by hand is drawn: the offset, the quarter turns, the size (0: as drawn).
#[derive(Debug, Clone, Copy, Default)]
struct LabelStyle {
    offset: (f32, f32),
    turn: u8,
    size: f32,
}

/// The direction a text runs in for each quarter turn (screen units, y down).
fn run_direction(turn: u8) -> (f32, f32) {
    match turn % 4 {
        0 => (1.0, 0.0),
        1 => (0.0, -1.0),
        2 => (-1.0, 0.0),
        _ => (0.0, 1.0),
    }
}

impl Canvas {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn finish(self) -> String {
        self.out
    }

    /// The Typst calls and the operations.
    pub fn into_parts(self) -> (String, Vec<Op>) {
        (self.out, self.ops)
    }

    /// The Typst calls, the operations and the items.
    pub fn into_scene(self) -> (String, Vec<Op>, Vec<Item>) {
        (self.out, self.ops, self.items)
    }

    /// The tag of the sheet being drawn, for the keys of its texts.
    pub fn set_sheet(&mut self, tag: &str) {
        tag.clone_into(&mut self.sheet);
    }

    /// Whether anything of the sheet (a symbol, a wire, a text) was drawn as an item.
    pub fn has_items(&self) -> bool {
        !self.items.is_empty()
    }

    /// The device a symbol belongs to; the board and the outside are not devices of the panel.
    fn owner_of(kind: &ItemKind) -> String {
        match kind {
            ItemKind::Symbol { device, .. }
                if device != crate::nets::BOARD && device != crate::nets::EXTERNAL =>
            {
                device.clone()
            }
            _ => String::new(),
        }
    }

    /// Starts the label of the next text when no label was started by hand: every text of a
    /// sheet can be moved, turned and resized.
    fn auto_label(&mut self, text: &str) -> bool {
        // Only the sheets of the diagrams, not the tables or the frame.
        if self.saved.is_some() || self.sheet.is_empty() {
            return false;
        }
        let n = self
            .seen
            .entry(format!("{}|{}|{text}", self.owner, self.sheet))
            .or_insert(0);
        let key = format!("label:{}:{}:{text}#{n}", self.owner, self.sheet);
        *n += 1;
        self.begin_label(&key);
        true
    }

    /// Takes the offsets of the texts moved by hand from the layout.
    pub fn use_labels(&mut self, layout: &crab_core::PanelLayout) {
        self.labels = layout
            .symbols
            .iter()
            .filter(|(k, _)| k.starts_with("label:") || k.starts_with("text:"))
            .map(|(k, s)| {
                (
                    k.clone(),
                    LabelStyle {
                        offset: (s.dx, s.dy),
                        turn: s.turn,
                        size: s.size,
                    },
                )
            })
            .collect();
    }

    /// Starts a text that the user can move: the texts drawn until [`Canvas::end_label`] are one
    /// item and are drawn at the offset the layout holds for `key`.
    pub fn begin_label(&mut self, key: &str) {
        if self.saved.is_none() {
            self.saved = Some(self.current);
        }
        self.style = self.labels.get(key).copied().unwrap_or_default();
        self.begin(ItemKind::Label {
            key: key.to_owned(),
        });
    }

    pub fn end_label(&mut self) {
        self.current = self.saved.take().flatten();
        // The texts drawn next in the same item keep its owner (`begin` of a label cleared it).
        self.owner = self
            .current
            .and_then(|i| self.items.get(i))
            .map(|item| Self::owner_of(&item.kind))
            .unwrap_or_default();
        self.style = LabelStyle::default();
    }

    /// The number of a wire, in one line left of the wire at `x`: a text that can be moved. An
    /// empty `key` makes it a plain text.
    pub fn wire_number(&mut self, key: &str, (x, y): (f32, f32), text: &str, rgb: Rgb) {
        // `0` is a wire that is not numbered.
        if text == "0" {
            return;
        }
        if !key.is_empty() {
            self.begin_label(key);
        }
        self.text(x - 4.0, y, text, TEXT_M, Align::Right, rgb);
        if !key.is_empty() {
            self.end_label();
        }
    }

    /// Starts an item: the operations drawn until [`Canvas::end`] belong to it. Returns its id,
    /// to come back with [`Canvas::enter`].
    pub fn begin(&mut self, kind: ItemKind) -> usize {
        self.owner = Self::owner_of(&kind);
        self.items.push(Item {
            kind,
            ops: Vec::new(),
        });
        self.current = Some(self.items.len() - 1);
        self.items.len() - 1
    }

    /// The rectangles of the symbols drawn so far (text included): a hand wire goes round them.
    pub fn symbol_bounds(&self) -> Vec<Bounds> {
        self.items
            .iter()
            .filter(|item| matches!(item.kind, ItemKind::Symbol { .. }))
            .filter_map(|item| {
                item.ops
                    .iter()
                    .filter_map(|&i| self.ops.get(i).and_then(op_bounds))
                    .reduce(|a, b| a.union(&b))
            })
            .collect()
    }

    /// Goes on drawing the item `id`.
    pub fn enter(&mut self, id: usize) {
        if let Some(item) = self.items.get(id) {
            self.owner = Self::owner_of(&item.kind);
        }
        self.current = Some(id);
    }

    /// The operations drawn from now on belong to no item.
    pub fn end(&mut self) {
        self.owner.clear();
        self.current = None;
    }

    /// Adds a port to a symbol item.
    pub fn port(&mut self, id: usize, port: Port) {
        if let Some(Item {
            kind: ItemKind::Symbol { ports, .. },
            ..
        }) = self.items.get_mut(id)
        {
            ports.push(port);
        }
    }

    fn record(&mut self) {
        if let Some(item) = self.current.and_then(|i| self.items.get_mut(i)) {
            item.ops.push(self.ops.len() - 1);
        }
    }

    fn points(&mut self, points: &[(f32, f32)]) {
        for (x, y) in points {
            let _ = write!(self.out, ", ({x:.1}, {y:.1})");
        }
        self.out.push_str(")\n");
    }

    pub fn line(&mut self, points: &[(f32, f32)], width: f32, rgb: Rgb) {
        self.ops.push(Op::Line {
            points: points.to_vec(),
            width,
            dashed: false,
            rgb,
        });
        self.record();
        let _ = write!(self.out, "W(\"{}\", {width:.2}", hex(rgb));
        self.points(points);
    }

    pub fn dashed(&mut self, points: &[(f32, f32)], width: f32, rgb: Rgb) {
        self.ops.push(Op::Line {
            points: points.to_vec(),
            width,
            dashed: true,
            rgb,
        });
        self.record();
        let _ = write!(self.out, "WD(\"{}\", {width:.2}", hex(rgb));
        self.points(points);
    }

    /// Outline of a rectangle.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, width: f32, rgb: Rgb) {
        self.ops.push(Op::Rect {
            x,
            y,
            w,
            h,
            width,
            rgb,
        });
        self.record();
        let _ = writeln!(
            self.out,
            "RO({x:.1}, {y:.1}, {w:.1}, {h:.1}, \"{}\", {width:.2})",
            hex(rgb)
        );
    }

    /// Outline of a circle.
    pub fn circle(&mut self, x: f32, y: f32, r: f32, width: f32, rgb: Rgb) {
        self.ops.push(Op::Circle {
            x,
            y,
            r,
            width,
            rgb,
        });
        self.record();
        let _ = writeln!(
            self.out,
            "CO({x:.1}, {y:.1}, {r:.1}, \"{}\", {width:.2})",
            hex(rgb)
        );
    }

    /// Filled dot (a junction of wires).
    pub fn dot(&mut self, x: f32, y: f32, r: f32, rgb: Rgb) {
        self.ops.push(Op::Dot { x, y, r, rgb });
        self.record();
        let _ = writeln!(self.out, "D({x:.1}, {y:.1}, {r:.1}, \"{}\")", hex(rgb));
    }

    /// Text vertically centred on `y`.
    pub fn text(&mut self, x: f32, y: f32, text: &str, size: f32, align: Align, rgb: Rgb) {
        let auto = self.auto_label(text);
        self.put(x, y, text, size, align, rgb, "T");
        if auto {
            self.end_label();
        }
    }

    pub fn bold(&mut self, x: f32, y: f32, text: &str, size: f32, align: Align, rgb: Rgb) {
        let auto = self.auto_label(text);
        self.put(x, y, text, size, align, rgb, "TB");
        if auto {
            self.end_label();
        }
    }

    /// Text turned by 90° counter-clockwise, read from the right (5.2): it runs along a vertical
    /// wire. `x` is the middle line of the text; `Left` starts at `y` and goes up, `Center` is
    /// centred on `y`.
    pub fn vtext(&mut self, x: f32, y: f32, text: &str, size: f32, align: Align, rgb: Rgb) {
        let auto = self.auto_label(text);
        self.turned_in(x, y, text, size, align, rgb, 1);
        if auto {
            self.end_label();
        }
    }

    /// A text turned by `turn` quarter turns (see [`Op::Text`]), at the offset of the label.
    #[allow(clippy::too_many_arguments)]
    fn turned_in(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        size: f32,
        align: Align,
        rgb: Rgb,
        turn: u8,
    ) {
        let (x, y) = (x + self.style.offset.0, y + self.style.offset.1);
        let size = self.style.size_or(size);
        self.ops.push(Op::Text {
            x,
            y,
            text: text.to_owned(),
            size,
            align,
            bold: false,
            turn,
            rgb,
        });
        self.record();
        // The start of the text: the anchor, moved back by the align along the run direction.
        let w = text.chars().count() as f32 * size + 40.0;
        let (dx, dy) = run_direction(turn);
        let k = match align {
            Align::Left => 0.0,
            Align::Center => 0.5,
            Align::Right => 1.0,
        };
        let (sx, sy) = (x - dx * w * k, y - dy * w * k);
        // The box is drawn turned about its top left corner, so that corner is the start
        // moved back by the half line height in the turned frame.
        let (rx, ry) = match turn % 4 {
            0 => (0.0, size),
            1 => (size, 0.0),
            2 => (0.0, -size),
            _ => (-size, 0.0),
        };
        let al = match align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        };
        let _ = writeln!(
            self.out,
            "TU({:.1}, {:.1}, {w:.1}, {al}, {size}, {}, \"{}\", {})",
            sx - rx,
            sy - ry,
            turn % 4,
            hex(rgb),
            quote(text)
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn put(&mut self, x: f32, y: f32, text: &str, size: f32, align: Align, rgb: Rgb, call: &str) {
        if self.style.turn % 2 == 1 {
            // Turned by hand: the same place, the text runs along the turn.
            let size = self.style.size_or(size);
            let x = match align {
                Align::Left => x + size / 2.0,
                Align::Center => x,
                Align::Right => x - size / 2.0,
            };
            return self.turned_in(x, y, text, size, Align::Center, rgb, self.style.turn);
        }
        if self.style.turn == 2 {
            // Turned upside down: the same place, the text runs back to the left of its anchor.
            let size = self.style.size_or(size);
            return self.turned_in(x, y, text, size, align, rgb, 2);
        }
        let (x, y) = (x + self.style.offset.0, y + self.style.offset.1);
        let size = self.style.size_or(size);
        self.ops.push(Op::Text {
            x,
            y,
            text: text.to_owned(),
            size,
            align,
            bold: call == "TB",
            turn: 0,
            rgb,
        });
        self.record();
        // The box is wide enough that the text never wraps.
        let w = text.chars().count() as f32 * size + 40.0;
        let (x, al) = match align {
            Align::Left => (x, "left"),
            Align::Center => (x - w * 0.5, "center"),
            Align::Right => (x - w, "right"),
        };
        let _ = writeln!(
            self.out,
            "{call}({x:.1}, {y:.1}, {w:.1}, {al}, {size}, \"{}\", {})",
            hex(rgb),
            quote(text)
        );
    }
}
