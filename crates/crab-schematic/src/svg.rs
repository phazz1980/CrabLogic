//! A small reader of SVG for the drawing inside the box of an element (`specs/panel-elements`,
//! task 8). It takes the outlines only: lines, polylines, polygons, rectangles, circles,
//! ellipses, paths (`M L H V C S Q T A Z`, absolute and relative) and plain text. Colours, fills
//! and stroke widths are left out (the sheets draw in the colour of the theme), curves become
//! polylines. What is not understood is told in `warnings`.

use crate::canvas::Align;

/// The most shapes taken from one drawing.
const MAX_SHAPES: usize = 5000;
/// The longest SVG text read.
pub const MAX_BYTES: usize = 64 * 1024;

/// One shape of the drawing, in the units of the SVG.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Line(Vec<(f32, f32)>),
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    Circle {
        x: f32,
        y: f32,
        r: f32,
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        size: f32,
        align: Align,
    },
}

/// The shapes of a drawing and what was left out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing {
    pub shapes: Vec<Shape>,
    pub warnings: Vec<String>,
}

impl Drawing {
    /// The drawing turned by `degrees` clockwise about the origin. A rectangle that is turned
    /// becomes a closed line; a text keeps its direction and only moves.
    pub fn rotated(&self, degrees: f32) -> Drawing {
        let turn = degrees.rem_euclid(360.0);
        if turn == 0.0 {
            return self.clone();
        }
        let (sin, cos) = turn.to_radians().sin_cos();
        let at = |(x, y): (f32, f32)| (x * cos - y * sin, x * sin + y * cos);
        let shapes = self
            .shapes
            .iter()
            .map(|shape| match shape {
                Shape::Line(points) => Shape::Line(points.iter().map(|&p| at(p)).collect()),
                Shape::Rect { x, y, w, h } => Shape::Line(
                    [(*x, *y), (x + w, *y), (x + w, y + h), (*x, y + h), (*x, *y)]
                        .into_iter()
                        .map(at)
                        .collect(),
                ),
                Shape::Circle { x, y, r } => {
                    let (cx, cy) = at((*x, *y));
                    Shape::Circle {
                        x: cx,
                        y: cy,
                        r: *r,
                    }
                }
                Shape::Text {
                    x,
                    y,
                    text,
                    size,
                    align,
                } => {
                    let (tx, ty) = at((*x, *y));
                    Shape::Text {
                        x: tx,
                        y: ty,
                        text: text.clone(),
                        size: *size,
                        align: *align,
                    }
                }
            })
            .collect();
        Drawing {
            shapes,
            warnings: self.warnings.clone(),
        }
    }

    /// The bounds of the shapes: `(min, max)`; `None` for an empty drawing. A text counts as wide as
    /// its characters at about half its size.
    pub fn bounds(&self) -> Option<((f32, f32), (f32, f32))> {
        let mut min = (f32::MAX, f32::MAX);
        let mut max = (f32::MIN, f32::MIN);
        let mut add = |x: f32, y: f32| {
            min = (min.0.min(x), min.1.min(y));
            max = (max.0.max(x), max.1.max(y));
        };
        for shape in &self.shapes {
            match shape {
                Shape::Line(points) => points.iter().for_each(|&(x, y)| add(x, y)),
                Shape::Rect { x, y, w, h } => {
                    add(*x, *y);
                    add(x + w, y + h);
                }
                Shape::Circle { x, y, r } => {
                    add(x - r, y - r);
                    add(x + r, y + r);
                }
                Shape::Text {
                    x,
                    y,
                    text,
                    size,
                    align,
                } => {
                    let length = text.chars().count() as f32 * size * 0.5;
                    let (from, to) = match align {
                        Align::Left => (0.0, length),
                        Align::Center => (-length / 2.0, length / 2.0),
                        Align::Right => (-length, 0.0),
                    };
                    add(x + from, y - size);
                    add(x + to, *y);
                }
            }
        }
        (min.0 <= max.0).then_some((min, max))
    }
}

/// Checks the SVG `text`: what could not be drawn (the warnings) when something can, else why not.
pub fn check(text: &str) -> Result<Vec<String>, String> {
    parse(text).map(|d| d.warnings)
}

/// The corners `(min, max)` of a shape that is a rectangle: a `<rect>`, or a closed line of four
/// axis-aligned sides (a path `M L L L Z`).
fn rectangle_of(shape: &Shape) -> Option<((f32, f32), (f32, f32))> {
    match shape {
        Shape::Rect { x, y, w, h } => Some(((*x, *y), (x + w, y + h))),
        Shape::Line(points) if points.len() == 5 && points[0] == points[4] => {
            let sides_ok = points
                .windows(2)
                .all(|w| w[0].0 == w[1].0 || w[0].1 == w[1].1);
            let xs = points.iter().map(|p| p.0);
            let ys = points.iter().map(|p| p.1);
            sides_ok.then(|| {
                (
                    (
                        xs.clone().fold(f32::MAX, f32::min),
                        ys.clone().fold(f32::MAX, f32::min),
                    ),
                    (xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max)),
                )
            })
        }
        _ => None,
    }
}

/// Drops a rectangle that runs round the whole drawing (a frame or a background some editors put
/// in): the box of the element has its own frame. Only with other shapes inside it.
fn drop_outer_frame(drawing: &mut Drawing) {
    let Some(((x0, y0), (x1, y1))) = drawing.bounds() else {
        return;
    };
    let tolerance = 0.02 * (x1 - x0).max(y1 - y0);
    let outer = drawing.shapes.iter().position(|shape| {
        rectangle_of(shape).is_some_and(|((ax, ay), (bx, by))| {
            (ax - x0).abs() <= tolerance
                && (ay - y0).abs() <= tolerance
                && (bx - x1).abs() <= tolerance
                && (by - y1).abs() <= tolerance
        })
    });
    if let (Some(at), true) = (outer, drawing.shapes.len() > 1) {
        drawing.shapes.remove(at);
        drawing
            .warnings
            .push("прямоугольник вокруг всего рисунка (рамка или фон) пропущен".to_owned());
    }
}

/// Reads the SVG `text`. An error says why nothing could be taken.
pub fn parse(text: &str) -> Result<Drawing, String> {
    if text.len() > MAX_BYTES {
        return Err(format!(
            "рисунок слишком большой: {} КБ, допустимо {} КБ",
            text.len() / 1024,
            MAX_BYTES / 1024
        ));
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut drawing = Drawing::default();
    let mut skip_depth = 0usize;
    let mut rest = text;
    let mut seen_svg = false;
    let mut told: Vec<String> = Vec::new();
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->").ok_or("в SVG не закрыт комментарий")?;
            rest = &after[end + 3..];
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            let end = rest.find('>').ok_or("в SVG оборвано объявление")?;
            rest = &rest[end + 1..];
            continue;
        }
        let end = tag_end(rest).ok_or("в SVG не закрыт тег")?;
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        if let Some(name) = tag.strip_prefix('/') {
            if skip_depth > 0 && is_skipped(name.trim()) {
                skip_depth -= 1;
            }
            continue;
        }
        let self_closing = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let (name, attrs) = match tag.find(|c: char| c.is_whitespace()) {
            Some(at) => (&tag[..at], &tag[at..]),
            None => (tag, ""),
        };
        let name = name.rsplit(':').next().unwrap_or(name);
        if is_skipped(name) {
            if !self_closing {
                skip_depth += 1;
            }
            continue;
        }
        if skip_depth > 0 {
            continue;
        }
        let attrs = Attrs::new(attrs);
        if attrs.get("transform").is_some() && !told.iter().any(|t| t == "transform") {
            told.push("transform".to_owned());
            drawing.warnings.push(
                "преобразования transform не поддерживаются, фигуры взяты как есть".to_owned(),
            );
        }
        if drawing.shapes.len() >= MAX_SHAPES {
            drawing
                .warnings
                .push(format!("взято не больше {MAX_SHAPES} фигур"));
            break;
        }
        match name {
            "svg" => seen_svg = true,
            "g" | "a" | "switch" | "symbol" | "tspan" => {}
            "line" => {
                let p = |k: &str| attrs.number(k);
                drawing
                    .shapes
                    .push(Shape::Line(vec![(p("x1"), p("y1")), (p("x2"), p("y2"))]));
            }
            "polyline" | "polygon" => {
                let nums = numbers(attrs.get("points").unwrap_or_default());
                let mut points: Vec<(f32, f32)> = nums
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| (c[0], c[1]))
                    .collect();
                if name == "polygon" && points.len() > 1 {
                    points.push(points[0]);
                }
                if points.len() > 1 {
                    drawing.shapes.push(Shape::Line(points));
                }
            }
            "rect" => {
                let (w, h) = (attrs.number("width"), attrs.number("height"));
                if w > 0.0 && h > 0.0 {
                    drawing.shapes.push(Shape::Rect {
                        x: attrs.number("x"),
                        y: attrs.number("y"),
                        w,
                        h,
                    });
                }
            }
            "circle" => {
                let r = attrs.number("r");
                if r > 0.0 {
                    drawing.shapes.push(Shape::Circle {
                        x: attrs.number("cx"),
                        y: attrs.number("cy"),
                        r,
                    });
                }
            }
            "ellipse" => {
                let (cx, cy, rx, ry) = (
                    attrs.number("cx"),
                    attrs.number("cy"),
                    attrs.number("rx"),
                    attrs.number("ry"),
                );
                if rx > 0.0 && ry > 0.0 {
                    let points = (0..=32)
                        .map(|i| {
                            let a = i as f32 / 32.0 * std::f32::consts::TAU;
                            (cx + rx * a.cos(), cy + ry * a.sin())
                        })
                        .collect();
                    drawing.shapes.push(Shape::Line(points));
                }
            }
            "path" => match path(attrs.get("d").unwrap_or_default()) {
                Ok(lines) => drawing.shapes.extend(lines.into_iter().map(Shape::Line)),
                Err(e) => drawing.warnings.push(format!("путь пропущен: {e}")),
            },
            "text" => {
                // The text runs to the closing tag; the tags inside (`tspan`) are cut out.
                let end = rest.find("</text>").unwrap_or(rest.len());
                let mut content = String::new();
                let mut in_tag = false;
                for c in rest[..end].chars() {
                    match c {
                        '<' => in_tag = true,
                        '>' => in_tag = false,
                        c if !in_tag => content.push(c),
                        _ => {}
                    }
                }
                let content = unescape(content.split_whitespace().collect::<Vec<_>>().join(" "));
                if !content.is_empty() && !self_closing {
                    let size = attrs.font_size();
                    let align = match attrs.get("text-anchor") {
                        Some("middle") => Align::Center,
                        Some("end") => Align::Right,
                        _ => Align::Left,
                    };
                    drawing.shapes.push(Shape::Text {
                        x: attrs.number("x"),
                        y: attrs.number("y"),
                        text: content,
                        size,
                        align,
                    });
                }
                rest = &rest[end..];
            }
            other => {
                if !told.iter().any(|t| t == other) {
                    told.push(other.to_owned());
                    drawing
                        .warnings
                        .push(format!("элемент «{other}» не поддерживается, пропущен"));
                }
            }
        }
    }
    if !seen_svg {
        return Err("это не SVG: нет элемента <svg>".to_owned());
    }
    if drawing.shapes.is_empty() {
        return Err("в SVG нет фигур, которые можно нарисовать".to_owned());
    }
    drop_outer_frame(&mut drawing);
    Ok(drawing)
}

/// The elements whose content is not a drawing.
fn is_skipped(name: &str) -> bool {
    matches!(
        name,
        "defs" | "style" | "title" | "desc" | "metadata" | "clipPath" | "mask" | "script"
    )
}

/// The place of the `>` that closes the tag at the start of `s`, not counting one in a quoted
/// attribute value.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in s.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

fn unescape(text: String) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// The attributes of a tag.
struct Attrs {
    pairs: Vec<(String, String)>,
}

impl Attrs {
    fn new(text: &str) -> Self {
        let mut pairs = Vec::new();
        let mut rest = text.trim_start();
        while let Some(eq) = rest.find('=') {
            let key = rest[..eq].trim().to_owned();
            let after = rest[eq + 1..].trim_start();
            let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                break;
            };
            let Some(end) = after[1..].find(quote) else {
                break;
            };
            pairs.push((key, after[1..1 + end].to_owned()));
            rest = after[end + 2..].trim_start();
        }
        Self { pairs }
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// A number attribute (`12`, `3.5px`); 0 when it is missing.
    fn number(&self, key: &str) -> f32 {
        self.get(key)
            .and_then(|v| numbers(v).first().copied())
            .unwrap_or(0.0)
    }

    /// The size of the font of a text, 12 when it is not given.
    fn font_size(&self) -> f32 {
        let from_style = self.get("style").and_then(|style| {
            style
                .split(';')
                .find_map(|part| part.trim().strip_prefix("font-size:"))
                .and_then(|v| numbers(v).first().copied())
        });
        from_style
            .or_else(|| {
                self.get("font-size")
                    .and_then(|v| numbers(v).first().copied())
            })
            .filter(|s| *s > 0.0)
            .unwrap_or(12.0)
    }
}

/// The numbers of a list (`10,20 30 -4.5e1`); a unit after a number (`px`) is dropped.
fn numbers(text: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut scanner = Scanner::new(text);
    while let Some(n) = scanner.number() {
        out.push(n);
    }
    out
}

/// Reads numbers and commands of a path one by one.
struct Scanner<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            s: text.as_bytes(),
            i: 0,
        }
    }

    fn skip_separators(&mut self) {
        while self.i < self.s.len()
            && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',')
        {
            self.i += 1;
        }
    }

    /// The next command letter, if the next thing is one.
    fn command(&mut self) -> Option<u8> {
        self.skip_separators();
        let c = *self.s.get(self.i)?;
        // `e` of an exponent never starts a number here, so a letter is a command.
        c.is_ascii_alphabetic().then(|| {
            self.i += 1;
            c
        })
    }

    fn peek_number(&mut self) -> bool {
        self.skip_separators();
        self.s
            .get(self.i)
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.'))
    }

    /// A flag of an arc: one digit, `0` or `1`, which may stand against the next number.
    fn flag(&mut self) -> Option<bool> {
        self.skip_separators();
        let c = *self.s.get(self.i)?;
        if c == b'0' || c == b'1' {
            self.i += 1;
            Some(c == b'1')
        } else {
            None
        }
    }

    fn number(&mut self) -> Option<f32> {
        self.skip_separators();
        let start = self.i;
        let mut i = self.i;
        let at = |i: usize| self.s.get(i).copied();
        if matches!(at(i), Some(b'-' | b'+')) {
            i += 1;
        }
        let mut digits = 0;
        while at(i).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
            digits += 1;
        }
        if at(i) == Some(b'.') {
            i += 1;
            while at(i).is_some_and(|c| c.is_ascii_digit()) {
                i += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            // Not a number: skip a letter (a unit) so that the scan goes on.
            if start < self.s.len() && self.s[start].is_ascii_alphabetic() {
                self.i = start + 1;
                return self.number();
            }
            return None;
        }
        if matches!(at(i), Some(b'e' | b'E'))
            && at(i + 1).is_some_and(|c| c.is_ascii_digit() || c == b'-' || c == b'+')
        {
            i += 2;
            while at(i).is_some_and(|c| c.is_ascii_digit()) {
                i += 1;
            }
        }
        self.i = i;
        std::str::from_utf8(&self.s[start..i]).ok()?.parse().ok()
    }
}

/// The polylines of a path.
fn path(d: &str) -> Result<Vec<Vec<(f32, f32)>>, String> {
    let mut sc = Scanner::new(d);
    let mut lines: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut now = (0.0f32, 0.0f32);
    let mut start = now;
    let mut line: Vec<(f32, f32)> = Vec::new();
    // The control point the smooth curves reflect, and the kind of the last command.
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut last_cmd = b' ';
    let mut cmd = b' ';
    let bad = |what: &str| format!("в пути ожидалось {what}");
    loop {
        if let Some(c) = sc.command() {
            cmd = c;
            if matches!(c, b'Z' | b'z') {
                if line.len() > 1 {
                    line.push(start);
                }
                now = start;
                if line.len() > 1 {
                    lines.push(std::mem::take(&mut line));
                } else {
                    line.clear();
                }
                last_ctrl = None;
                last_cmd = c;
                continue;
            }
        } else if !sc.peek_number() {
            break;
        } else if cmd == b' ' {
            return Err(bad("команда"));
        } else if cmd == b'M' {
            cmd = b'L';
        } else if cmd == b'm' {
            cmd = b'l';
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { now } else { (0.0, 0.0) };
        let next = |sc: &mut Scanner| sc.number().ok_or_else(|| bad("число"));
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let p = (base.0 + next(&mut sc)?, base.1 + next(&mut sc)?);
                if line.len() > 1 {
                    lines.push(std::mem::take(&mut line));
                }
                line = vec![p];
                now = p;
                start = p;
                last_ctrl = None;
            }
            b'L' => {
                let p = (base.0 + next(&mut sc)?, base.1 + next(&mut sc)?);
                begin(&mut line, now);
                line.push(p);
                now = p;
                last_ctrl = None;
            }
            b'H' => {
                let x = if rel { now.0 } else { 0.0 } + next(&mut sc)?;
                begin(&mut line, now);
                now = (x, now.1);
                line.push(now);
                last_ctrl = None;
            }
            b'V' => {
                let y = if rel { now.1 } else { 0.0 } + next(&mut sc)?;
                begin(&mut line, now);
                now = (now.0, y);
                line.push(now);
                last_ctrl = None;
            }
            b'C' | b'S' => {
                let smooth = cmd.eq_ignore_ascii_case(&b'S');
                let c1 = if smooth {
                    match (last_cmd.to_ascii_uppercase(), last_ctrl) {
                        (b'C' | b'S', Some(c)) => (2.0 * now.0 - c.0, 2.0 * now.1 - c.1),
                        _ => now,
                    }
                } else {
                    (base.0 + next(&mut sc)?, base.1 + next(&mut sc)?)
                };
                let c2 = (base.0 + next(&mut sc)?, base.1 + next(&mut sc)?);
                let p = (base.0 + next(&mut sc)?, base.1 + next(&mut sc)?);
                begin(&mut line, now);
                for i in 1..=12 {
                    let t = i as f32 / 12.0;
                    let u = 1.0 - t;
                    line.push((
                        u * u * u * now.0
                            + 3.0 * u * u * t * c1.0
                            + 3.0 * u * t * t * c2.0
                            + t * t * t * p.0,
                        u * u * u * now.1
                            + 3.0 * u * u * t * c1.1
                            + 3.0 * u * t * t * c2.1
                            + t * t * t * p.1,
                    ));
                }
                now = p;
                last_ctrl = Some(c2);
            }
            b'Q' | b'T' => {
                let smooth = cmd.eq_ignore_ascii_case(&b'T');
                let c = if smooth {
                    match (last_cmd.to_ascii_uppercase(), last_ctrl) {
                        (b'Q' | b'T', Some(c)) => (2.0 * now.0 - c.0, 2.0 * now.1 - c.1),
                        _ => now,
                    }
                } else {
                    (base.0 + next(&mut sc)?, base.1 + next(&mut sc)?)
                };
                let p = (base.0 + next(&mut sc)?, base.1 + next(&mut sc)?);
                begin(&mut line, now);
                for i in 1..=10 {
                    let t = i as f32 / 10.0;
                    let u = 1.0 - t;
                    line.push((
                        u * u * now.0 + 2.0 * u * t * c.0 + t * t * p.0,
                        u * u * now.1 + 2.0 * u * t * c.1 + t * t * p.1,
                    ));
                }
                now = p;
                last_ctrl = Some(c);
            }
            b'A' => {
                let (rx, ry, rot) = (next(&mut sc)?, next(&mut sc)?, next(&mut sc)?);
                let large = sc.flag().ok_or_else(|| bad("флаг дуги"))?;
                let sweep = sc.flag().ok_or_else(|| bad("флаг дуги"))?;
                let p = (base.0 + next(&mut sc)?, base.1 + next(&mut sc)?);
                begin(&mut line, now);
                line.extend(arc(now, p, rx, ry, rot, large, sweep));
                now = p;
                last_ctrl = None;
            }
            other => return Err(format!("команда «{}» не поддерживается", other as char)),
        }
        last_cmd = cmd;
    }
    if line.len() > 1 {
        lines.push(line);
    }
    Ok(lines)
}

/// Starts a polyline at the current point when there is none.
fn begin(line: &mut Vec<(f32, f32)>, now: (f32, f32)) {
    if line.is_empty() {
        line.push(now);
    }
}

/// The points of an elliptic arc from `from` to `to` (without `from`), as the SVG describes it.
fn arc(
    from: (f32, f32),
    to: (f32, f32),
    rx: f32,
    ry: f32,
    rot_deg: f32,
    large: bool,
    sweep: bool,
) -> Vec<(f32, f32)> {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-6 || ry < 1e-6 || from == to {
        return vec![to];
    }
    let phi = rot_deg.to_radians();
    let (cos, sin) = (phi.cos(), phi.sin());
    let dx = (from.0 - to.0) / 2.0;
    let dy = (from.1 - to.1) / 2.0;
    let x1 = cos * dx + sin * dy;
    let y1 = -sin * dx + cos * dy;
    // The radii that are too small are made as large as needed.
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let numerator = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let factor =
        (numerator / denominator).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let cx1 = factor * rx * y1 / ry;
    let cy1 = -factor * ry * x1 / rx;
    let cx = cos * cx1 - sin * cy1 + (from.0 + to.0) / 2.0;
    let cy = sin * cx1 + cos * cy1 + (from.1 + to.1) / 2.0;
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let theta = angle(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut delta = angle(
        (x1 - cx1) / rx,
        (y1 - cy1) / ry,
        (-x1 - cx1) / rx,
        (-y1 - cy1) / ry,
    );
    if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    }
    let steps = ((delta.abs() / std::f32::consts::TAU * 32.0).ceil() as usize).max(4);
    (1..=steps)
        .map(|i| {
            let a = theta + delta * i as f32 / steps as f32;
            let (x, y) = (rx * a.cos(), ry * a.sin());
            (cos * x - sin * y + cx, sin * x + cos * y + cy)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(d: &Drawing) -> Vec<&Vec<(f32, f32)>> {
        d.shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Line(p) => Some(p),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn simple_shapes_are_read() {
        let d = parse(
            r#"<?xml version="1.0"?>
<!-- a comment -->
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
  <line x1="0" y1="0" x2="100" y2="50" stroke="red"/>
  <rect x="10" y="10" width="30" height="20" fill="blue"/>
  <circle cx="50" cy="25" r="5"/>
  <polygon points="0,0 10,0 10,10"/>
  <text x="5" y="45" font-size="8" text-anchor="middle">Т&amp;К</text>
</svg>"#,
        )
        .unwrap();
        assert_eq!(d.shapes.len(), 5);
        assert_eq!(d.shapes[0], Shape::Line(vec![(0.0, 0.0), (100.0, 50.0)]));
        assert_eq!(
            d.shapes[1],
            Shape::Rect {
                x: 10.0,
                y: 10.0,
                w: 30.0,
                h: 20.0
            }
        );
        assert_eq!(
            d.shapes[2],
            Shape::Circle {
                x: 50.0,
                y: 25.0,
                r: 5.0
            }
        );
        // A polygon is closed.
        assert_eq!(lines(&d)[1].len(), 4);
        match &d.shapes[4] {
            Shape::Text {
                text, size, align, ..
            } => {
                assert_eq!((text.as_str(), *size, *align), ("Т&К", 8.0, Align::Center));
            }
            other => panic!("{other:?}"),
        }
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
    }

    #[test]
    fn paths_with_lines_and_relative_moves() {
        let d =
            parse(r#"<svg><path d="M10 10 L 20 10 v 10 h -10 z m 50 0 l 5 5"/></svg>"#).unwrap();
        let l = lines(&d);
        assert_eq!(
            l[0],
            &vec![
                (10.0, 10.0),
                (20.0, 10.0),
                (20.0, 20.0),
                (10.0, 20.0),
                (10.0, 10.0)
            ]
        );
        // After `z` a relative `m` starts from the first point of the closed shape.
        assert_eq!(l[1], &vec![(60.0, 10.0), (65.0, 15.0)]);
    }

    #[test]
    fn curves_and_arcs_become_polylines_that_end_in_place() {
        let d = parse(r#"<svg><path d="M0 0 C 10 0 20 10 30 10 S 50 0 60 0 Q 70 5 80 0 A 10 10 0 0 1 100 0"/></svg>"#).unwrap();
        let l = lines(&d);
        let last = l[0].last().unwrap();
        assert!(
            (last.0 - 100.0).abs() < 0.01 && last.1.abs() < 0.01,
            "{last:?}"
        );
        assert!(l[0].len() > 30);
        // The arc of a half circle swings over its chord: the sweep flag picks the side.
        let up = parse(r#"<svg><path d="M0 0 A 10 10 0 0 1 20 0"/></svg>"#).unwrap();
        let down = parse(r#"<svg><path d="M0 0 A 10 10 0 0 0 20 0"/></svg>"#).unwrap();
        let top = |d: &Drawing| {
            lines(d)[0]
                .iter()
                .map(|p| p.1)
                .fold(0.0f32, |a, b| if b.abs() > a.abs() { b } else { a })
        };
        assert!(
            // The sweep flag 1 is clockwise on the screen: the arc goes up, to negative `y`.
            top(&up) < -9.0 && top(&down) > 9.0,
            "{} {}",
            top(&up),
            top(&down)
        );
    }

    #[test]
    fn arc_flags_may_stand_against_the_numbers() {
        let d = parse(r#"<svg><path d="M0 0a10 10 0 0120 0"/></svg>"#).unwrap();
        let last = lines(&d)[0].last().copied().unwrap();
        assert!((last.0 - 20.0).abs() < 0.01);
    }

    #[test]
    fn what_cannot_be_drawn_is_told_and_the_defs_are_skipped() {
        let d = parse(
            r#"<svg>
  <defs><linearGradient id="g"><stop offset="0"/></linearGradient><circle r="99"/></defs>
  <image href="x.png"/>
  <g transform="translate(5 5)"><circle cx="1" cy="1" r="1"/></g>
</svg>"#,
        )
        .unwrap();
        // Only the circle outside of `defs` is taken.
        assert_eq!(d.shapes.len(), 1);
        let said = d.warnings.join("|");
        assert!(said.contains("image"), "{said}");
        assert!(said.contains("transform"), "{said}");
        assert!(!said.contains("linearGradient"), "{said}");
    }

    #[test]
    fn a_rectangle_round_the_whole_drawing_is_dropped_but_a_lone_one_stays() {
        // A frame (a rect, or a path of four sides) round the shapes goes, and is told.
        let framed = parse(
            r#"<svg viewBox="0 0 20 40"><rect x="0" y="0" width="20" height="40"/>
            <rect x="6" y="8" width="8" height="20"/><line x1="0" y1="20" x2="20" y2="20"/></svg>"#,
        )
        .unwrap();
        assert_eq!(framed.shapes.len(), 2);
        assert!(framed
            .warnings
            .iter()
            .any(|w| w.contains("вокруг всего рисунка")));
        let path = parse(
            r#"<svg><path d="M0 0 L20 0 L20 40 L0 40 Z"/><circle cx="10" cy="20" r="5"/></svg>"#,
        )
        .unwrap();
        assert_eq!(path.shapes.len(), 1);
        // A rectangle that is the whole drawing, or one not round the rest, stays.
        let lone = parse(r#"<svg><rect x="0" y="0" width="20" height="40"/></svg>"#).unwrap();
        assert_eq!(lone.shapes.len(), 1);
        let apart = parse(
            r#"<svg><rect x="0" y="0" width="5" height="5"/><circle cx="30" cy="30" r="5"/></svg>"#,
        )
        .unwrap();
        assert_eq!(apart.shapes.len(), 2);
    }

    #[test]
    fn a_bad_file_says_why() {
        assert!(parse("hello").unwrap_err().contains("не SVG"));
        assert!(parse("<svg></svg>").unwrap_err().contains("нет фигур"));
        assert!(parse("<svg><circle r=\"1\"").unwrap_err().contains("тег"));
        let big = format!("<svg>{}</svg>", " ".repeat(MAX_BYTES + 1));
        assert!(parse(&big).unwrap_err().contains("слишком большой"));
        // A broken path does not stop the other shapes.
        let d = parse(r#"<svg><path d="Q 1"/><circle r="2"/></svg>"#).unwrap();
        assert_eq!(d.shapes.len(), 1);
        assert!(d.warnings[0].contains("путь"));
    }

    #[test]
    fn bounds_cover_the_shapes() {
        let d = parse(r#"<svg><rect x="10" y="20" width="30" height="40"/><circle cx="0" cy="0" r="5"/></svg>"#).unwrap();
        assert_eq!(d.bounds(), Some(((-5.0, -5.0), (40.0, 60.0))));
        assert_eq!(Drawing::default().bounds(), None);
    }
}
