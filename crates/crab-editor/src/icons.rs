//! Own vector icons of the editor in the Material style (`specs/material-ui`, task 6).
//!
//! Every icon is drawn by code on a 24x24 grid (outlined look, 2-unit round strokes) and scaled to the
//! requested rectangle; no fonts, no bitmaps.

use eframe::egui::{vec2, Color32, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui};

/// Identifier of an icon of the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    New,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    Build,
    Upload,
    Debug,
    Play,
    Pause,
    Stop,
    Add,
    Remove,
    Delete,
    Edit,
    Copy,
    Paste,
    Settings,
    Search,
    Help,
    Info,
    Warning,
    Error,
    Check,
    Close,
    ChevronDown,
    ChevronRight,
    ChevronLeft,
    Chat,
    More,
    Menu,
    ZoomIn,
    ZoomOut,
    FitScreen,
    Ai,
    Console,
    Library,
    Tag,
    Link,
    Unlink,
    Chart,
    Logic,
    Panel,
    Board,
    Folder,
    Cpu,
    Wifi,
    Lock,
    Unlock,
    Eye,
    EyeOff,
    Refresh,
    Download,
    Package,
    Timer,
    Plug,
    Globe,
}

impl Icon {
    /// Every icon of the set, in declaration order.
    pub const ALL: &'static [Icon] = &[
        Icon::New,
        Icon::Open,
        Icon::Save,
        Icon::SaveAs,
        Icon::Undo,
        Icon::Redo,
        Icon::Build,
        Icon::Upload,
        Icon::Debug,
        Icon::Play,
        Icon::Pause,
        Icon::Stop,
        Icon::Add,
        Icon::Remove,
        Icon::Delete,
        Icon::Edit,
        Icon::Copy,
        Icon::Paste,
        Icon::Settings,
        Icon::Search,
        Icon::Help,
        Icon::Info,
        Icon::Warning,
        Icon::Error,
        Icon::Check,
        Icon::Close,
        Icon::ChevronDown,
        Icon::ChevronRight,
        Icon::ChevronLeft,
        Icon::Chat,
        Icon::More,
        Icon::Menu,
        Icon::ZoomIn,
        Icon::ZoomOut,
        Icon::FitScreen,
        Icon::Ai,
        Icon::Console,
        Icon::Library,
        Icon::Tag,
        Icon::Link,
        Icon::Unlink,
        Icon::Chart,
        Icon::Logic,
        Icon::Panel,
        Icon::Board,
        Icon::Folder,
        Icon::Cpu,
        Icon::Wifi,
        Icon::Lock,
        Icon::Unlock,
        Icon::Eye,
        Icon::EyeOff,
        Icon::Refresh,
        Icon::Download,
        Icon::Package,
        Icon::Timer,
        Icon::Plug,
        Icon::Globe,
    ];

    /// Short English name (used in the gallery and for lookups).
    pub fn name(self) -> &'static str {
        match self {
            Icon::New => "new",
            Icon::Open => "open",
            Icon::Save => "save",
            Icon::SaveAs => "save_as",
            Icon::Undo => "undo",
            Icon::Redo => "redo",
            Icon::Build => "build",
            Icon::Upload => "upload",
            Icon::Debug => "debug",
            Icon::Play => "play",
            Icon::Pause => "pause",
            Icon::Stop => "stop",
            Icon::Add => "add",
            Icon::Remove => "remove",
            Icon::Delete => "delete",
            Icon::Edit => "edit",
            Icon::Copy => "copy",
            Icon::Paste => "paste",
            Icon::Settings => "settings",
            Icon::Search => "search",
            Icon::Help => "help",
            Icon::Info => "info",
            Icon::Warning => "warning",
            Icon::Error => "error",
            Icon::Check => "check",
            Icon::Close => "close",
            Icon::ChevronDown => "chevron_down",
            Icon::ChevronRight => "chevron_right",
            Icon::ChevronLeft => "chevron_left",
            Icon::Chat => "chat",
            Icon::More => "more",
            Icon::Menu => "menu",
            Icon::ZoomIn => "zoom_in",
            Icon::ZoomOut => "zoom_out",
            Icon::FitScreen => "fit_screen",
            Icon::Ai => "ai",
            Icon::Console => "console",
            Icon::Library => "library",
            Icon::Tag => "tag",
            Icon::Link => "link",
            Icon::Unlink => "unlink",
            Icon::Chart => "chart",
            Icon::Logic => "logic",
            Icon::Panel => "panel",
            Icon::Board => "board",
            Icon::Folder => "folder",
            Icon::Cpu => "cpu",
            Icon::Wifi => "wifi",
            Icon::Lock => "lock",
            Icon::Unlock => "unlock",
            Icon::Eye => "eye",
            Icon::EyeOff => "eye_off",
            Icon::Refresh => "refresh",
            Icon::Download => "download",
            Icon::Package => "package",
            Icon::Timer => "timer",
            Icon::Plug => "plug",
            Icon::Globe => "globe",
        }
    }
}

type P = (f32, f32);

/// Drawing helper: coordinates are in 24-grid units.
struct Pen<'a> {
    painter: &'a Painter,
    origin: Pos2,
    scale: f32,
    stroke: Stroke,
    color: Color32,
}

fn arc_points(c: P, r: f32, from: f32, to: f32, n: usize) -> Vec<P> {
    (0..=n)
        .map(|i| {
            let a = (from + (to - from) * i as f32 / n as f32).to_radians();
            (c.0 + r * a.cos(), c.1 + r * a.sin())
        })
        .collect()
}

impl Pen<'_> {
    fn pos(&self, p: P) -> Pos2 {
        Pos2::new(
            self.origin.x + p.0 * self.scale,
            self.origin.y + p.1 * self.scale,
        )
    }

    fn pts(&self, pts: &[P]) -> Vec<Pos2> {
        pts.iter().map(|&p| self.pos(p)).collect()
    }

    fn line(&self, pts: &[P]) {
        self.painter.add(Shape::line(self.pts(pts), self.stroke));
    }

    fn closed(&self, pts: &[P]) {
        self.painter
            .add(Shape::closed_line(self.pts(pts), self.stroke));
    }

    fn circle(&self, c: P, r: f32) {
        self.painter
            .circle_stroke(self.pos(c), r * self.scale, self.stroke);
    }

    fn fill_circle(&self, c: P, r: f32) {
        self.painter
            .circle_filled(self.pos(c), r * self.scale, self.color);
    }

    /// Filled convex polygon.
    fn fill_poly(&self, pts: &[P]) {
        self.painter.add(Shape::convex_polygon(
            self.pts(pts),
            self.color,
            Stroke::new(self.stroke.width * 0.5, self.color),
        ));
    }

    fn rrect_points(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<P> {
        let mut v = arc_points((x1 - r, y0 + r), r, -90.0, 0.0, 6);
        v.extend(arc_points((x1 - r, y1 - r), r, 0.0, 90.0, 6));
        v.extend(arc_points((x0 + r, y1 - r), r, 90.0, 180.0, 6));
        v.extend(arc_points((x0 + r, y0 + r), r, 180.0, 270.0, 6));
        v
    }

    fn rrect(&self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) {
        self.closed(&Self::rrect_points(x0, y0, x1, y1, r));
    }

    fn arc(&self, c: P, r: f32, from: f32, to: f32) {
        self.line(&arc_points(c, r, from, to, 12));
    }
}

fn undo(p: &Pen, flip: bool) {
    let f = |x: f32| if flip { 24.0 - x } else { x };
    p.line(&[(f(9.0), 5.0), (f(4.0), 10.0), (f(9.0), 15.0)]);
    p.line(&[(f(4.0), 10.0), (f(14.0), 10.0)]);
    let (from, to) = if flip { (270.0, 90.0) } else { (-90.0, 90.0) };
    p.arc((f(14.0), 15.0), 5.0, from, to);
    p.line(&[(f(14.0), 20.0), (f(9.0), 20.0)]);
}

fn magnifier(p: &Pen) {
    p.circle((10.0, 10.0), 6.5);
    p.line(&[(14.8, 14.8), (20.5, 20.5)]);
}

fn gear(p: &Pen) {
    p.circle((12.0, 12.0), 3.0);
    p.circle((12.0, 12.0), 7.0);
    for k in 0..8 {
        let a = (k as f32 * 45.0).to_radians();
        let (c, s) = (a.cos(), a.sin());
        p.line(&[
            (12.0 + 7.0 * c, 12.0 + 7.0 * s),
            (12.0 + 10.0 * c, 12.0 + 10.0 * s),
        ]);
    }
}

fn eye(p: &Pen) {
    p.arc((12.0, 17.33), 11.33, 208.07, 331.93);
    p.arc((12.0, 6.67), 11.33, 28.07, 151.93);
    p.circle((12.0, 12.0), 3.0);
}

fn floppy(p: &Pen) {
    p.closed(&[
        (4.0, 4.0),
        (17.0, 4.0),
        (20.0, 7.0),
        (20.0, 20.0),
        (4.0, 20.0),
    ]);
    p.closed(&[(8.0, 4.0), (15.0, 4.0), (15.0, 9.0), (8.0, 9.0)]);
}

/// Paints `icon` into `rect` (designed on a 24x24 grid, scaled to the rect) in `color`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    let scale = side / 24.0;
    let origin = rect.center() - vec2(12.0 * scale, 12.0 * scale);
    let p = Pen {
        painter,
        origin,
        scale,
        stroke: Stroke::new((2.0 * scale).max(1.2), color),
        color,
    };
    match icon {
        Icon::New => {
            p.closed(&[
                (6.0, 3.0),
                (14.0, 3.0),
                (19.0, 8.0),
                (19.0, 21.0),
                (6.0, 21.0),
            ]);
            p.line(&[(14.0, 3.0), (14.0, 8.0), (19.0, 8.0)]);
        }
        Icon::Open => {
            p.line(&[
                (3.0, 19.0),
                (3.0, 5.0),
                (10.0, 5.0),
                (12.0, 7.5),
                (19.0, 7.5),
                (19.0, 11.0),
            ]);
            p.closed(&[(3.0, 19.0), (6.0, 11.0), (22.0, 11.0), (19.0, 19.0)]);
        }
        Icon::Folder => {
            p.closed(&[
                (3.0, 5.0),
                (10.0, 5.0),
                (12.0, 8.0),
                (21.0, 8.0),
                (21.0, 19.0),
                (3.0, 19.0),
            ]);
        }
        Icon::Save => {
            floppy(&p);
            p.line(&[(7.0, 20.0), (7.0, 13.0), (17.0, 13.0), (17.0, 20.0)]);
        }
        Icon::SaveAs => {
            floppy(&p);
            p.line(&[(18.0, 14.0), (18.0, 22.0)]);
            p.line(&[(14.0, 18.0), (22.0, 18.0)]);
        }
        Icon::Undo => undo(&p, false),
        Icon::Redo => undo(&p, true),
        Icon::Build => {
            p.line(&[(4.0, 20.0), (13.0, 11.0)]);
            p.closed(&[(10.0, 8.0), (15.0, 3.0), (21.0, 9.0), (16.0, 14.0)]);
        }
        Icon::Upload => {
            p.line(&[(12.0, 17.0), (12.0, 4.0)]);
            p.line(&[(6.0, 10.0), (12.0, 4.0), (18.0, 10.0)]);
            p.line(&[(5.0, 21.0), (19.0, 21.0)]);
        }
        Icon::Download => {
            p.line(&[(12.0, 3.0), (12.0, 16.0)]);
            p.line(&[(6.0, 10.0), (12.0, 16.0), (18.0, 10.0)]);
            p.line(&[(5.0, 21.0), (19.0, 21.0)]);
        }
        Icon::Debug => {
            p.rrect(8.0, 8.0, 16.0, 20.0, 4.0);
            p.arc((12.0, 8.0), 3.5, 180.0, 360.0);
            p.line(&[(9.0, 3.0), (10.5, 5.0)]);
            p.line(&[(15.0, 3.0), (13.5, 5.0)]);
            p.line(&[(8.0, 12.0), (4.0, 11.0)]);
            p.line(&[(16.0, 12.0), (20.0, 11.0)]);
            p.line(&[(8.0, 16.5), (4.0, 17.5)]);
            p.line(&[(16.0, 16.5), (20.0, 17.5)]);
            p.line(&[(8.0, 13.0), (16.0, 13.0)]);
        }
        Icon::Play => p.fill_poly(&[(7.0, 4.0), (20.0, 12.0), (7.0, 20.0)]),
        Icon::Pause => {
            p.fill_poly(&[(6.0, 5.0), (10.0, 5.0), (10.0, 19.0), (6.0, 19.0)]);
            p.fill_poly(&[(14.0, 5.0), (18.0, 5.0), (18.0, 19.0), (14.0, 19.0)]);
        }
        Icon::Stop => p.fill_poly(&[(6.0, 6.0), (18.0, 6.0), (18.0, 18.0), (6.0, 18.0)]),
        Icon::Add => {
            p.line(&[(12.0, 5.0), (12.0, 19.0)]);
            p.line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        Icon::Remove => p.line(&[(5.0, 12.0), (19.0, 12.0)]),
        Icon::Delete => {
            p.line(&[(4.0, 6.0), (20.0, 6.0)]);
            p.line(&[(9.0, 6.0), (9.0, 3.0), (15.0, 3.0), (15.0, 6.0)]);
            p.line(&[(6.0, 6.0), (7.0, 21.0), (17.0, 21.0), (18.0, 6.0)]);
            p.line(&[(10.0, 10.0), (10.0, 17.0)]);
            p.line(&[(14.0, 10.0), (14.0, 17.0)]);
        }
        Icon::Edit => {
            p.closed(&[
                (4.0, 20.0),
                (5.0, 15.0),
                (16.0, 4.0),
                (20.0, 8.0),
                (9.0, 19.0),
            ]);
            p.line(&[(13.0, 7.0), (17.0, 11.0)]);
        }
        Icon::Copy => {
            p.rrect(9.0, 9.0, 20.0, 21.0, 2.0);
            p.line(&[(5.0, 15.0), (5.0, 3.0), (15.0, 3.0), (15.0, 9.0)]);
        }
        Icon::Paste => {
            p.rrect(5.0, 5.0, 19.0, 21.0, 2.0);
            p.rrect(9.0, 3.0, 15.0, 7.0, 1.5);
            p.line(&[(8.5, 12.0), (15.5, 12.0)]);
            p.line(&[(8.5, 16.0), (15.5, 16.0)]);
        }
        Icon::Settings => gear(&p),
        Icon::Search => magnifier(&p),
        Icon::Help => {
            p.circle((12.0, 12.0), 9.0);
            p.arc((12.0, 9.5), 2.7, 180.0, 450.0);
            p.line(&[(12.0, 12.2), (12.0, 14.0)]);
            p.fill_circle((12.0, 17.2), 1.1);
        }
        Icon::Info => {
            p.circle((12.0, 12.0), 9.0);
            p.fill_circle((12.0, 7.8), 1.2);
            p.line(&[(12.0, 11.0), (12.0, 17.0)]);
        }
        Icon::Warning => {
            p.closed(&[(12.0, 3.0), (22.0, 20.0), (2.0, 20.0)]);
            p.line(&[(12.0, 9.0), (12.0, 14.0)]);
            p.fill_circle((12.0, 17.0), 1.1);
        }
        Icon::Error => {
            p.circle((12.0, 12.0), 9.0);
            p.line(&[(12.0, 7.0), (12.0, 12.5)]);
            p.fill_circle((12.0, 16.2), 1.1);
        }
        Icon::Check => p.line(&[(4.0, 12.5), (9.5, 18.0), (20.0, 6.0)]),
        Icon::Close => {
            p.line(&[(5.5, 5.5), (18.5, 18.5)]);
            p.line(&[(18.5, 5.5), (5.5, 18.5)]);
        }
        Icon::ChevronDown => p.line(&[(6.0, 9.0), (12.0, 15.0), (18.0, 9.0)]),
        Icon::ChevronRight => p.line(&[(9.0, 6.0), (15.0, 12.0), (9.0, 18.0)]),
        Icon::ChevronLeft => p.line(&[(15.0, 6.0), (9.0, 12.0), (15.0, 18.0)]),
        Icon::Chat => {
            p.closed(&Pen::rrect_points(3.0, 4.0, 21.0, 16.0, 3.0));
            p.line(&[(8.0, 16.0), (7.0, 21.0), (13.0, 16.0)]);
            p.line(&[(8.0, 10.0), (16.0, 10.0)]);
        }
        Icon::More => {
            p.fill_circle((5.0, 12.0), 1.9);
            p.fill_circle((12.0, 12.0), 1.9);
            p.fill_circle((19.0, 12.0), 1.9);
        }
        Icon::Menu => {
            p.line(&[(4.0, 6.0), (20.0, 6.0)]);
            p.line(&[(4.0, 12.0), (20.0, 12.0)]);
            p.line(&[(4.0, 18.0), (20.0, 18.0)]);
        }
        Icon::ZoomIn => {
            magnifier(&p);
            p.line(&[(7.0, 10.0), (13.0, 10.0)]);
            p.line(&[(10.0, 7.0), (10.0, 13.0)]);
        }
        Icon::ZoomOut => {
            magnifier(&p);
            p.line(&[(7.0, 10.0), (13.0, 10.0)]);
        }
        Icon::FitScreen => {
            p.line(&[(4.0, 9.0), (4.0, 4.0), (9.0, 4.0)]);
            p.line(&[(15.0, 4.0), (20.0, 4.0), (20.0, 9.0)]);
            p.line(&[(20.0, 15.0), (20.0, 20.0), (15.0, 20.0)]);
            p.line(&[(9.0, 20.0), (4.0, 20.0), (4.0, 15.0)]);
            p.rrect(9.0, 9.0, 15.0, 15.0, 1.0);
        }
        Icon::Ai => {
            p.closed(&[
                (10.0, 5.0),
                (11.8, 11.2),
                (18.0, 13.0),
                (11.8, 14.8),
                (10.0, 21.0),
                (8.2, 14.8),
                (2.0, 13.0),
                (8.2, 11.2),
            ]);
            p.closed(&[
                (19.0, 2.0),
                (19.8, 4.2),
                (22.0, 5.0),
                (19.8, 5.8),
                (19.0, 8.0),
                (18.2, 5.8),
                (16.0, 5.0),
                (18.2, 4.2),
            ]);
        }
        Icon::Console => {
            p.rrect(3.0, 5.0, 21.0, 19.0, 2.0);
            p.line(&[(7.0, 9.5), (10.0, 12.0), (7.0, 14.5)]);
            p.line(&[(12.0, 15.0), (16.0, 15.0)]);
        }
        Icon::Library => {
            p.closed(&[(4.0, 4.0), (8.0, 4.0), (8.0, 20.0), (4.0, 20.0)]);
            p.closed(&[(9.5, 4.0), (13.5, 4.0), (13.5, 20.0), (9.5, 20.0)]);
            p.closed(&[(15.0, 5.5), (18.5, 4.5), (22.0, 19.0), (18.5, 20.0)]);
        }
        Icon::Tag => {
            p.closed(&[
                (4.0, 4.0),
                (12.0, 4.0),
                (21.0, 13.0),
                (13.0, 21.0),
                (4.0, 12.0),
            ]);
            p.circle((8.5, 8.5), 1.5);
        }
        Icon::Link => {
            p.rrect(2.0, 8.0, 13.0, 16.0, 4.0);
            p.rrect(11.0, 8.0, 22.0, 16.0, 4.0);
            p.line(&[(8.0, 12.0), (16.0, 12.0)]);
        }
        Icon::Unlink => {
            p.rrect(2.0, 8.0, 10.0, 16.0, 4.0);
            p.rrect(14.0, 8.0, 22.0, 16.0, 4.0);
            p.line(&[(5.0, 20.0), (19.0, 4.0)]);
        }
        Icon::Chart => {
            p.line(&[(4.0, 3.0), (4.0, 20.0), (21.0, 20.0)]);
            p.line(&[(7.0, 15.0), (11.0, 10.0), (14.0, 13.0), (20.0, 6.0)]);
        }
        Icon::Logic => {
            let mut v = vec![(4.0, 4.0), (11.0, 4.0)];
            v.extend(arc_points((11.0, 12.0), 8.0, -90.0, 90.0, 12));
            v.extend([(4.0, 20.0)]);
            p.closed(&v);
            p.line(&[(1.0, 8.5), (4.0, 8.5)]);
            p.line(&[(1.0, 15.5), (4.0, 15.5)]);
            p.line(&[(19.0, 12.0), (23.0, 12.0)]);
        }
        Icon::Panel => {
            p.rrect(5.0, 2.5, 19.0, 21.5, 2.0);
            p.closed(&[
                (13.5, 6.0),
                (8.0, 13.0),
                (11.5, 13.0),
                (10.5, 18.0),
                (16.0, 10.5),
                (12.5, 10.5),
            ]);
        }
        Icon::Board => {
            p.rrect(5.0, 5.0, 19.0, 19.0, 1.5);
            for (x, y) in [(8.5, 8.5), (15.5, 8.5), (8.5, 15.5), (15.5, 15.5)] {
                p.fill_circle((x, y), 1.1);
            }
            for y in [9.0, 15.0] {
                p.line(&[(2.0, y), (5.0, y)]);
                p.line(&[(19.0, y), (22.0, y)]);
            }
        }
        Icon::Cpu => {
            p.rrect(7.0, 7.0, 17.0, 17.0, 1.5);
            p.rrect(10.0, 10.0, 14.0, 14.0, 0.5);
            for v in [9.5, 14.5] {
                p.line(&[(v, 3.0), (v, 7.0)]);
                p.line(&[(v, 17.0), (v, 21.0)]);
                p.line(&[(3.0, v), (7.0, v)]);
                p.line(&[(17.0, v), (21.0, v)]);
            }
        }
        Icon::Wifi => {
            for r in [5.0, 10.0, 15.0] {
                p.arc((12.0, 19.0), r, 230.0, 310.0);
            }
            p.fill_circle((12.0, 19.0), 1.6);
        }
        Icon::Lock => {
            p.rrect(5.0, 11.0, 19.0, 21.0, 2.0);
            p.line(&[(8.0, 11.0), (8.0, 8.0)]);
            p.arc((12.0, 8.0), 4.0, 180.0, 360.0);
            p.line(&[(16.0, 8.0), (16.0, 11.0)]);
            p.fill_circle((12.0, 16.0), 1.3);
        }
        Icon::Unlock => {
            p.rrect(5.0, 11.0, 19.0, 21.0, 2.0);
            p.line(&[(11.5, 11.0), (11.5, 8.0)]);
            p.arc((15.0, 8.0), 3.5, 180.0, 360.0);
            p.fill_circle((12.0, 16.0), 1.3);
        }
        Icon::Eye => eye(&p),
        Icon::EyeOff => {
            eye(&p);
            p.line(&[(4.0, 20.0), (20.0, 4.0)]);
        }
        Icon::Refresh => {
            p.arc((12.0, 12.0), 8.0, 30.0, 330.0);
            p.line(&[(19.0, 3.0), (19.0, 8.0), (14.0, 8.0)]);
        }
        Icon::Package => {
            p.closed(&[
                (12.0, 3.0),
                (20.0, 7.5),
                (20.0, 16.5),
                (12.0, 21.0),
                (4.0, 16.5),
                (4.0, 7.5),
            ]);
            p.line(&[(4.0, 7.5), (12.0, 12.0), (20.0, 7.5)]);
            p.line(&[(12.0, 12.0), (12.0, 21.0)]);
        }
        Icon::Timer => {
            p.circle((12.0, 13.5), 7.5);
            p.line(&[(12.0, 13.5), (12.0, 9.0)]);
            p.line(&[(9.5, 3.0), (14.5, 3.0)]);
            p.line(&[(18.0, 7.0), (19.5, 5.5)]);
        }
        Icon::Plug => {
            p.line(&[(9.0, 3.0), (9.0, 8.0)]);
            p.line(&[(15.0, 3.0), (15.0, 8.0)]);
            p.closed(&[
                (6.0, 8.0),
                (18.0, 8.0),
                (18.0, 12.0),
                (14.0, 16.0),
                (10.0, 16.0),
                (6.0, 12.0),
            ]);
            p.line(&[(12.0, 16.0), (12.0, 21.0)]);
        }
        Icon::Globe => {
            p.circle((12.0, 12.0), 9.0);
            p.line(&[(3.0, 12.0), (21.0, 12.0)]);
            p.arc((22.0, 12.0), 13.45, 138.0, 222.0);
            p.arc((2.0, 12.0), 13.45, -42.0, 42.0);
        }
    }
}

/// A grid of every icon with its name, for checking the set by eye.
pub fn gallery(ui: &mut Ui) {
    let color = ui.visuals().text_color();
    ui.horizontal_wrapped(|ui| {
        for &icon in Icon::ALL {
            ui.allocate_ui(vec2(84.0, 64.0), |ui| {
                ui.vertical_centered(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                    paint(ui.painter(), rect, icon, color);
                    ui.small(icon.name());
                });
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;
    use std::collections::HashSet;

    /// Exhaustive: adding a variant fails to compile until it gets an index here.
    fn index(i: Icon) -> usize {
        match i {
            Icon::New => 0,
            Icon::Open => 1,
            Icon::Save => 2,
            Icon::SaveAs => 3,
            Icon::Undo => 4,
            Icon::Redo => 5,
            Icon::Build => 6,
            Icon::Upload => 7,
            Icon::Debug => 8,
            Icon::Play => 9,
            Icon::Pause => 10,
            Icon::Stop => 11,
            Icon::Add => 12,
            Icon::Remove => 13,
            Icon::Delete => 14,
            Icon::Edit => 15,
            Icon::Copy => 16,
            Icon::Paste => 17,
            Icon::Settings => 18,
            Icon::Search => 19,
            Icon::Help => 20,
            Icon::Info => 21,
            Icon::Warning => 22,
            Icon::Error => 23,
            Icon::Check => 24,
            Icon::Close => 25,
            Icon::ChevronDown => 26,
            Icon::ChevronRight => 27,
            Icon::More => 28,
            Icon::Menu => 29,
            Icon::ZoomIn => 30,
            Icon::ZoomOut => 31,
            Icon::FitScreen => 32,
            Icon::Ai => 33,
            Icon::Console => 34,
            Icon::Library => 35,
            Icon::Tag => 36,
            Icon::Link => 37,
            Icon::Unlink => 38,
            Icon::Chart => 39,
            Icon::Logic => 40,
            Icon::Panel => 41,
            Icon::Board => 42,
            Icon::Folder => 43,
            Icon::Cpu => 44,
            Icon::Wifi => 45,
            Icon::Lock => 46,
            Icon::Unlock => 47,
            Icon::Eye => 48,
            Icon::EyeOff => 49,
            Icon::Refresh => 50,
            Icon::Download => 51,
            Icon::Package => 52,
            Icon::Timer => 53,
            Icon::Plug => 54,
            Icon::Globe => 55,
            Icon::ChevronLeft => 56,
            Icon::Chat => 57,
        }
    }

    #[test]
    fn all_lists_every_variant_once() {
        let idx: HashSet<usize> = Icon::ALL.iter().map(|&i| index(i)).collect();
        assert_eq!(idx.len(), Icon::ALL.len(), "duplicates in Icon::ALL");
        assert_eq!(*idx.iter().max().unwrap() + 1, Icon::ALL.len());
        let names: HashSet<&str> = Icon::ALL.iter().map(|i| i.name()).collect();
        assert_eq!(names.len(), Icon::ALL.len(), "duplicate icon names");
    }

    #[test]
    fn every_icon_paints_shapes() {
        for &icon in Icon::ALL {
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let p = ui.painter();
                paint(
                    p,
                    Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(24.0, 24.0)),
                    icon,
                    Color32::BLACK,
                );
            });
            out.textures_delta.clear();
            assert!(!out.shapes.is_empty(), "{} paints nothing", icon.name());
        }
    }

    #[test]
    fn gallery_runs_headless() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            gallery(ui);
        });
        out.textures_delta.clear();
    }
}
