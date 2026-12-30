//! Read-only views for the logic canvas of the front end: the blocks placed on the sheets with
//! their ports, sizes and links, and the properties of one block.
//!
//! Sizes and labels follow `crab-editor/src/canvas/geometry.rs`, so the canvas draws the same
//! boxes as the egui editor. The front end gets the ports and their sides; it draws the wires.

use crab_core::library::{BlockDef, Choice, ParamDef, ParamKind};
use crab_core::pins::{pin_uses, BoardLayout, PinUse};

use crab_core::vars::{self, VAR_GET, VAR_SET};
use crab_core::{Block, BlockPos, Layout, Library, Link, ParamValue, PortRef, Project, SignalType};
use serde::Serialize;
use serde_json::Value;

use crate::state::{pin_text, sheet_items, SheetItem};

/// Everything the logic canvas draws.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogicView {
    pub sheets: Vec<SheetItem>,
    /// Blocks with a position on a sheet.
    pub blocks: Vec<ViewBlock>,
    /// Links between two shown blocks.
    pub links: Vec<ViewLink>,
    /// Links between a shown block and a widget of the web page or of a display screen: the
    /// widgets are not drawn on a sheet, the link is a mark at the port.
    pub page_refs: Vec<PageRef>,
    /// Wires of every signal, routed by `crab-layout` (specs/canvas-rules).
    pub routes: Vec<ViewRoute>,
    /// «Выполнить после» links, drawn dashed.
    pub order_links: Vec<crab_core::OrderLink>,
}

/// The drawn wires of one output, in coordinates of its sheet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ViewRoute {
    /// `block.port` of the output.
    pub from: String,
    pub sheet: u32,
    pub segments: Vec<[(i32, i32); 2]>,
    /// Where a branch leaves the trunk (a dot).
    pub junctions: Vec<(i32, i32)>,
    /// Inputs no wire reaches with the clearances kept (`block.port`).
    pub broken: Vec<String>,
    /// The wire of each routed input (`to` is `block.port`), corner to corner.
    pub branches: Vec<ViewBranch>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ViewBranch {
    pub to: String,
    pub points: Vec<(i32, i32)>,
}

/// One end of a link to a page widget, seen from the block on the sheet.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageRef {
    pub block: String,
    pub port: String,
    /// `out` — the block feeds the widget, `in` — the widget (a switch, a slider) feeds the block.
    pub side: &'static str,
    pub widget: String,
    /// `widget.port` at the other end of the link.
    pub peer: String,
    /// Caption of the widget, or its id.
    pub caption: String,
    /// The view the widget is edited in: `web` or `screens`.
    pub page: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ViewBlock {
    pub id: String,
    /// Library type of the block (`digital_out`).
    pub kind: String,
    /// Symbol of the block (`&`, `TON`), or its name; the variable name for `get`/`set`.
    pub label: String,
    /// Library folder of the block.
    pub group: String,
    /// `box`, `get` (reads a variable) or `set` (writes a variable).
    pub shape: &'static str,
    pub retained: bool,
    pub write_on_change: bool,
    pub sheet: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub inputs: Vec<InputPort>,
    pub outputs: Vec<OutputPort>,
    /// Short line under the block (`GPIO5`), or `None`.
    pub note: Option<String>,
    /// A widget card: the constructor that a double click opens (`web`, `screens`).
    pub page: Option<&'static str>,
    /// For a widget card: the caption of its widget, shown over the block instead of the id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Id of the tag (board input or output) the block shows: the tag itself or a copy.
    pub tag: Option<String>,
    /// Place in the scan, from 1 (0 while the check has errors).
    pub order: u32,
    /// `bg` for a block of a background sheet, which runs in its own task.
    pub task: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InputPort {
    pub name: String,
    pub label: String,
    pub ty: SignalType,
    pub inverted: bool,
    /// Constant on the input without a link, as text.
    pub value: Option<String>,
    /// What an input with no link and no constant reads, as text (`true` on a free input of AND).
    pub free: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutputPort {
    pub name: String,
    pub label: String,
    pub ty: SignalType,
    pub inverted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ViewLink {
    /// `block.port` of the output.
    pub from: String,
    /// `block.port` of the input.
    pub to: String,
    pub ty: SignalType,
    /// Hand-set x of the vertical segment (`WireRoute::bend`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bend: Option<f32>,
    /// Hand-set y of the horizontal segment (`WireRoute::bend_y`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bend_y: Option<f32>,
}

/// Properties of one block for the properties dialog.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockInfo {
    pub id: String,
    pub kind: String,
    /// Name of the block type.
    pub name: String,
    pub description: String,
    /// Parameters shown for the block (see `active_params`).
    pub params: Vec<ParamInfo>,
    /// The block's help `docs.md` (Markdown), if it has one.
    pub docs: Option<String>,
    /// For a widget card on a sheet: the widgets of its family to choose from (itself included);
    /// empty for other blocks.
    pub widgets: Vec<WidgetChoice>,
    /// For a widget card: the id of the widget it shows.
    pub shown: Option<String>,
}

/// A widget of the web page or of a screen that a card can show.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WidgetChoice {
    pub id: String,
    /// The page of the web interface, or the screen of a display, the widget stands on.
    pub group: String,
    /// Caption of the widget (its id when it has none) and the name of its kind.
    pub title: String,
    /// Type of the widget's real value port; empty for decorative/multi-purpose widgets.
    pub ty: String,
    /// The widget already stands on a sheet.
    pub placed: bool,
}

/// The value port, not a control/trigger input, gives the sidebar tag type.
fn widget_value_type(
    def: &BlockDef,
    params: &std::collections::BTreeMap<String, ParamValue>,
) -> String {
    let value = def
        .active_outputs(params)
        .find(|p| p.name == "out")
        .or_else(|| {
            def.active_inputs(params)
                .find(|p| matches!(p.name.as_str(), "in" | "in_i" | "in_b"))
        });
    if let Some(port) = value {
        return port.ty.name().to_owned();
    }
    let mut ports = def.active_outputs(params).chain(def.active_inputs(params));
    let Some(first) = ports.next().map(|p| p.ty) else {
        return String::new();
    };
    if ports.all(|p| p.ty == first) {
        first.name().to_owned()
    } else {
        String::new()
    }
}

/// The widgets of the family of `kind` that a card can show.
pub fn widget_choices(p: &Project, lib: &Library, kind: &str) -> Vec<WidgetChoice> {
    let family = crab_core::widget_blocks::family(kind);
    p.logic
        .blocks
        .iter()
        .filter(|b| family.contains(&b.kind.as_str()) && b.tag.is_none())
        .map(|b| {
            let caption = match b.params.get("caption") {
                Some(ParamValue::Text(t)) if !t.trim().is_empty() => t.clone(),
                _ => b.id.clone(),
            };
            let name = lib.get(&b.kind).map_or("", |l| l.def.info.name.as_str());
            let int = |name: &str| match b.params.get(name) {
                Some(ParamValue::Int(v)) => *v,
                _ => 1,
            };
            let is_screen = crab_core::project::is_screen_kind(&b.kind);
            let group = if is_screen {
                match b.params.get("display") {
                    Some(ParamValue::Text(d)) if !d.is_empty() => {
                        format!("{d} · экран {}", int("screen"))
                    }
                    _ => "Без экрана".to_owned(),
                }
            } else {
                let pages = crate::network::page_names(p);
                let n = int("page").max(1) as usize;
                pages
                    .get(n - 1)
                    .map_or_else(|| format!("Страница {n}"), |name| format!("{n}. {name}"))
            };
            let title = if is_screen {
                format!("{caption} · {name} ({})", b.id)
            } else {
                b.id.clone()
            };
            WidgetChoice {
                group,
                id: b.id.clone(),
                title,
                ty: lib
                    .get(&b.kind)
                    .map_or_else(String::new, |l| widget_value_type(&l.def, &b.params)),
                placed: std::iter::once(b.id.as_str())
                    .chain(p.logic.tag_copies(&b.id))
                    .any(|id| p.layout.blocks.contains_key(id)),
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamInfo {
    pub name: String,
    pub label: String,
    pub kind: ParamKind,
    /// Current value: the explicit one, or the default.
    pub value: Option<Value>,
    pub default: Option<Value>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Values to choose from, with their captions; empty for a free value.
    pub choices: Vec<Choice>,
    pub description: String,
    /// The parameter is an input of the block (see `param_in`).
    pub as_input: bool,
    /// Whether the parameter can be turned into an input of the block (`set_param_input`).
    pub can_input: bool,
    /// This parameter is the key of values kept on this computer (`local` in `block.toml`): the name
    /// of the parameter they belong to (e.g. `password` for `ssid`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_for: Option<String>,
    /// For a board pin: the pins of the board that fit it; ones other blocks hold cannot be chosen.
    /// `None` for other parameters, a block on an expander or a board without a pin table.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pins: Option<Vec<PinChoice>>,
}

/// A pin of the board in the pin list of a parameter.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PinChoice {
    /// GPIO number; -1 — not used.
    pub gpio: i64,
    /// «A1 (GPIO36) · АЦП1, только вход — занят: «pump»».
    pub text: String,
    /// False when another block holds the pin: the list still offers it, highlighted with a warning.
    pub free: bool,
    /// The block parameter that holds a taken pin: choosing the pin may free it there.
    /// None for a free pin and for a UART pin (freed in the UART settings).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<PinHolder>,
}

/// A pin parameter of a block.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PinHolder {
    pub block: String,
    pub param: String,
}

/// Blocks with a position on a sheet, their ports and sizes, and the links between them.
/// Blocks without a position and the widgets of the web page and of the screens are left out;
/// a link to a widget becomes a [`PageRef`].
pub fn logic_view(p: &Project, lib: &Library) -> LogicView {
    let page_widget = |id: &str| {
        p.logic
            .block(id)
            .filter(|b| crab_core::project::is_web_kind(&b.kind) && b.kind != "web_ui")
            // A widget dropped on a sheet is a card there; one without a place lives on its page.
            .filter(|b| !p.layout.blocks.contains_key(&b.id))
    };
    let shown = |id: &str| p.layout.blocks.contains_key(id);
    let report = crab_core::check_project(p, lib);
    let mut number = vec![0u32; p.logic.blocks.len()];
    for (k, &i) in report.order.iter().enumerate() {
        number[i] = u32::try_from(k + 1).unwrap_or(u32::MAX);
    }
    let blocks =
        p.logic
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| shown(&block.id))
            .filter_map(|(i, block)| {
                let pos = p.layout.blocks.get(&block.id)?;
                // A service block lives only in the left panel, also when an old project gave it
                // a place (as the router and the egui editor leave it out).
                let def = lib.resolve(&p.logic, block).map(|l| &l.def);
                if def.is_some_and(|d| d.info.hidden && !d.info.pullable) {
                    return None;
                }
                let mut v = view_block(p, lib, block, pos);
                v.order = number[i];
                let bg =
                    p.logic.sheets.iter().any(|s| {
                        s.number == pos.sheet && s.speed == crab_core::SheetSpeed::Background
                    });
                v.task = bg.then_some("bg");
                Some(v)
            })
            .collect();
    let mut page_refs = Vec::new();
    for l in &p.logic.links {
        let (end, other, side) = if shown(&l.from.block) {
            (&l.from, &l.to, "out")
        } else if shown(&l.to.block) {
            (&l.to, &l.from, "in")
        } else {
            continue;
        };
        let Some(w) = page_widget(&other.block) else {
            continue;
        };
        let caption = match w.params.get("caption") {
            Some(crab_core::value::ParamValue::Text(t)) if !t.trim().is_empty() => t.clone(),
            _ => w.id.clone(),
        };
        page_refs.push(PageRef {
            block: end.block.clone(),
            port: end.port.clone(),
            side,
            widget: w.id.clone(),
            peer: other.to_string(),
            caption,
            page: if crab_core::project::is_screen_kind(&w.kind) {
                "screens"
            } else {
                "web"
            },
        });
    }
    let links = p
        .logic
        .links
        .iter()
        .filter(|l| shown(&l.from.block) && shown(&l.to.block))
        .map(|l| ViewLink {
            from: l.from.to_string(),
            to: l.to.to_string(),
            ty: link_type(p, lib, l),
            bend: p
                .layout
                .wires
                .get(&Layout::wire_key(&l.to))
                .and_then(|w| w.bend),
            bend_y: p
                .layout
                .wires
                .get(&Layout::wire_key(&l.to))
                .and_then(|w| w.bend_y),
        })
        .collect();
    LogicView {
        sheets: sheet_items(p),
        blocks,
        links,
        page_refs,
        routes: routes(p, lib),
        order_links: p.logic.order.clone(),
    }
}

/// Wires of the canvas from `crab-layout`, moved back from the one canvas to their sheets.
fn routes(p: &Project, lib: &Library) -> Vec<ViewRoute> {
    let world = crab_layout::world(p, lib);
    let routes = crab_layout::route(&world);
    routes
        .nets
        .iter()
        .filter_map(|path| {
            let net = world.nets.get(path.net)?;
            let sheet = world.block(&net.from.block)?.sheet;
            let dx = i32::try_from(sheet.saturating_sub(1))
                .unwrap_or(0)
                .saturating_mul(crab_layout::SHEET_STRIDE);
            let back = |(x, y): (i32, i32)| (x - dx, y);
            Some(ViewRoute {
                from: net.from.to_string(),
                sheet,
                segments: path
                    .segments
                    .iter()
                    .map(|s| [back(s[0]), back(s[1])])
                    .collect(),
                junctions: path.junctions.iter().map(|&j| back(j)).collect(),
                broken: path.broken.iter().map(ToString::to_string).collect(),
                branches: path
                    .branches
                    .iter()
                    .map(|b| ViewBranch {
                        to: b.to.to_string(),
                        points: b.points.iter().map(|&p| back(p)).collect(),
                    })
                    .collect(),
            })
        })
        .collect()
}

/// Properties of the block `id`.
pub fn block_info(p: &Project, lib: &Library, id: &str) -> Result<BlockInfo, String> {
    let block = p
        .logic
        .block(id)
        .ok_or_else(|| format!("нет блока «{id}»"))?;
    let lb = lib
        .resolve(&p.logic, block)
        .ok_or_else(|| format!("нет описания типа «{}»", block.kind))?;
    let local = lb
        .def
        .params
        .iter()
        .any(|param| param.local.is_some())
        .then(|| crab_core::LocalValues::open_default().ok())
        .flatten();
    block_info_with_local(p, lib, id, local.as_ref())
}

fn block_info_with_local(
    p: &Project,
    lib: &Library,
    id: &str,
    local: Option<&crab_core::LocalValues>,
) -> Result<BlockInfo, String> {
    let block = p
        .logic
        .block(id)
        .ok_or_else(|| format!("нет блока «{id}»"))?;
    let lb = lib
        .resolve(&p.logic, block)
        .ok_or_else(|| format!("нет описания типа «{}»", block.kind))?;
    let def = &lb.def;
    let layout = BoardLayout::of_board(&p.config.board, lib.boards());
    let others: Vec<PinUse> = if layout.is_some() {
        pin_uses(&p.logic, lib)
            .into_iter()
            .filter(|u| u.block != block.id && block.tag.as_deref() != Some(u.block.as_str()))
            .collect()
    } else {
        Vec::new()
    };
    // A widget card on a sheet shows only what the sheet needs: the page settings (caption, place,
    // colours) are the constructor's, and the card keeps the write permission.
    let on_sheet =
        crab_core::project::is_widget_kind(&block.kind) && p.layout.blocks.contains_key(id);
    let params = def
        .active_params(&block.params)
        .filter(|param| !on_sheet || param.name == "can_write")
        .map(|param| {
            let value = block
                .params
                .get(&param.name)
                .map(to_json)
                .or_else(|| {
                    let (key_param, store) = (param.local.as_deref()?, local?);
                    let key = match block
                        .params
                        .get(key_param)
                        .or_else(|| def.param(key_param).and_then(|k| k.default.as_ref()))
                    {
                        Some(ParamValue::Text(s)) => s.as_str(),
                        _ => "",
                    };
                    store
                        .get(&block.kind, &param.name, key)
                        .map(|v| Value::String(v.to_owned()))
                })
                .or_else(|| param.default.as_ref().map(to_json));
            ParamInfo {
                pins: layout
                    .as_ref()
                    .filter(|_| param.kind == ParamKind::Pin && block.expander.is_none())
                    .map(|layout| pin_choices(p, block, def, param, layout, &others)),
                name: param.name.clone(),
                label: param.title().to_owned(),
                kind: param.kind,
                value,
                default: param.default.as_ref().map(to_json),
                min: param.min,
                max: param.max,
                choices: param.choices.clone(),
                description: param.description.clone(),
                as_input: block.param_in.contains(&param.name),
                can_input: crab_core::param_input_type(param).is_some()
                    && def.input(&param.name).is_none()
                    && def.output(&param.name).is_none(),
                saved_for: def
                    .params
                    .iter()
                    .find(|p| p.local.as_deref() == Some(param.name.as_str()))
                    .map(|p| p.name.clone()),
            }
        })
        .collect();
    Ok(BlockInfo {
        id: block.id.clone(),
        kind: block.kind.clone(),
        name: def.info.name.clone(),
        description: def.info.description.clone(),
        params,
        // Help is optional: a file that cannot be read is shown as no help.
        docs: lb
            .docs_path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .filter(|text| !text.trim().is_empty()),
        shown: block.tag.clone().filter(|_| on_sheet),
        widgets: if on_sheet && block.tag.is_some() {
            widget_choices(p, lib, &block.kind)
        } else {
            Vec::new()
        },
    })
}

/// The board pins that fit `param`, as the egui editor lists them (`dialogs/pins.rs`): a pin other
/// blocks, other pins of this block or a UART hold is marked taken, with its holder.
fn pin_choices(
    p: &Project,
    block: &Block,
    def: &BlockDef,
    param: &ParamDef,
    layout: &BoardLayout,
    others: &[PinUse],
) -> Vec<PinChoice> {
    let me = PinUse {
        block: block.id.clone(),
        kind: block.kind.clone(),
        param: param.name.clone(),
        gpio: 0,
        mode: param.mode,
        shared: param.shared,
        bus: param.bus.clone(),
    };
    let own: Vec<(i64, String, Option<PinHolder>)> = def
        .params
        .iter()
        .filter(|q| q.kind == ParamKind::Pin && q.name != param.name)
        .filter_map(|q| match block.params.get(&q.name).or(q.default.as_ref()) {
            Some(ParamValue::Int(g)) if *g >= 0 => Some((
                *g,
                format!("«{}» этого блока", q.title()),
                Some(PinHolder {
                    block: block.id.clone(),
                    param: q.name.clone(),
                }),
            )),
            _ => None,
        })
        .collect();
    let uart: Vec<(i64, String, Option<PinHolder>)> = p
        .config
        .uart
        .iter()
        .flat_map(|u| [u.rx, u.tx, u.de].map(|g| (g, format!("UART{}", u.number), None)))
        .filter(|(g, _, _)| *g >= 0)
        .collect();
    let mut list = Vec::new();
    if param.min.is_some_and(|min| min < 0.0) {
        list.push(PinChoice {
            gpio: -1,
            text: "не используется".into(),
            free: true,
            holder: None,
        });
    }
    for pin in layout.pins().iter().filter(|pin| pin.fits(param.mode)) {
        let mut text = pin.title();
        let notes = pin.notes();
        if !notes.is_empty() {
            text += &format!(" · {notes}");
        }
        let taken = others
            .iter()
            .find(|u| u.gpio == pin.gpio && !u.can_share(&me))
            .map(|u| {
                let holder = PinHolder {
                    block: u.block.clone(),
                    param: u.param.clone(),
                };
                (format!("«{}»", u.block), Some(holder))
            })
            .or_else(|| {
                own.iter()
                    .chain(&uart)
                    .find(|(g, _, _)| *g == pin.gpio)
                    .map(|(_, who, holder)| (who.clone(), holder.clone()))
            });
        if let Some((who, _)) = &taken {
            text += &format!(" — занят: {who}");
        } else if let Some(u) = others.iter().find(|u| u.gpio == pin.gpio) {
            text += &format!(" — общий с «{}»", u.block);
        }
        list.push(PinChoice {
            gpio: pin.gpio,
            text,
            free: taken.is_none(),
            holder: taken.and_then(|(_, holder)| holder),
        });
    }
    list
}

fn view_block(p: &Project, lib: &Library, block: &Block, pos: &BlockPos) -> ViewBlock {
    let def = lib.resolve(&p.logic, block).map(|lb| &lb.def);
    let shape = match block.kind.as_str() {
        VAR_GET => "get",
        VAR_SET => "set",
        // A one-value widget looks like a variable (`crab_layout::block_size` sizes it so).
        _ if crab_layout::widget_tag(block, def) => {
            if def.is_some_and(|d| d.active_inputs(&block.params).next().is_some()) {
                "set"
            } else {
                "get"
            }
        }
        _ => "box",
    };
    let (w, h) = size(block, def);
    let inputs = def.map_or_else(Vec::new, |d| {
        d.active_inputs(&block.params)
            .map(|port| InputPort {
                name: port.name.clone(),
                label: port.title().to_owned(),
                ty: port.ty,
                inverted: block.inverted_inputs.contains(&port.name),
                value: block.consts.get(&port.name).map(value_text),
                free: port.default.as_ref().map(value_text).filter(|_| {
                    !block.consts.contains_key(&port.name)
                        && !block.bound.contains_key(&port.name)
                        && !p
                            .logic
                            .links
                            .iter()
                            .any(|l| l.to.block == block.id && l.to.port == port.name)
                }),
            })
            .collect()
    });
    let mut outputs: Vec<OutputPort> = def.map_or_else(Vec::new, |d| {
        d.active_outputs(&block.params)
            .map(|port| OutputPort {
                name: port.name.clone(),
                label: port.title().to_owned(),
                ty: port.ty,
                inverted: block.inverted.contains(&port.name),
            })
            .collect()
    });
    let mut inputs = inputs;
    // A variable block with no link shows both sides: the first link decides whether it reads or
    // writes, and the other side goes away (`Project::connect` flips the block).
    if let (Some(d), true) = (def, block.var_name().is_some()) {
        let linked = p
            .logic
            .links
            .iter()
            .any(|l| l.from.block == block.id || l.to.block == block.id);
        let en = matches!(
            block.params.get(vars::WRITE_ENABLE),
            Some(ParamValue::Bool(true))
        );
        if !linked && !en && !vars::var_fixed(&p.logic, lib, block.var_name().unwrap_or_default()) {
            if let (VAR_GET, Some(o)) = (block.kind.as_str(), d.outputs.first()) {
                inputs.push(InputPort {
                    name: "in".to_owned(),
                    label: String::new(),
                    ty: o.ty,
                    inverted: false,
                    value: None,
                    free: None,
                });
            } else if let (VAR_SET, Some(i)) = (block.kind.as_str(), d.inputs.first()) {
                outputs.push(OutputPort {
                    name: "out".to_owned(),
                    label: String::new(),
                    ty: i.ty,
                    inverted: false,
                });
            }
        }
    }
    ViewBlock {
        id: block.id.clone(),
        kind: block.kind.clone(),
        label: crab_layout::block_title(block, def),
        group: def.map_or_else(String::new, |d| d.info.group.clone()),
        shape,
        retained: block
            .var_name()
            .and_then(|name| p.logic.var(name))
            .is_some_and(|var| var.retain),
        write_on_change: block.write_on_change(),
        sheet: pos.sheet,
        x: pos.x as f32,
        y: pos.y as f32,
        w,
        h,
        inputs,
        outputs,
        note: note(block, def),
        page: crab_core::project::is_widget_kind(&block.kind).then(|| {
            if crab_core::project::is_screen_kind(&block.kind) {
                "screens"
            } else {
                "web"
            }
        }),
        title: (block.tag.is_some() && crab_core::project::is_widget_kind(&block.kind)).then(
            || match block.params.get("caption") {
                Some(ParamValue::Text(t)) if !t.trim().is_empty() => t.clone(),
                _ => block.tag.clone().unwrap_or_default(),
            },
        ),
        tag: block
            .tag
            .clone()
            .or_else(|| p.is_tag(lib, &block.id).then(|| block.id.clone())),
        order: 0,
        task: None,
    }
}

/// Size of the block in world units: the shared rule of `crab-layout`.
fn size(block: &Block, def: Option<&BlockDef>) -> (f32, f32) {
    let (w, h) = crab_layout::block_size(block, def);
    (w as f32, h as f32)
}

/// Short line under the block: the wiring of its pin, if it has one.
fn note(block: &Block, def: Option<&BlockDef>) -> Option<String> {
    let pin_param = def?.params.iter().find(|p| p.kind == ParamKind::Pin)?;
    Some(pin_text(block, pin_param))
}

/// Type of a link: the type of its output, or the input's type when the output is generic
/// (`any`, `number`, `same`); `any` when neither side tells.
fn link_type(p: &Project, lib: &Library, link: &Link) -> SignalType {
    let source = port_type(p, lib, &link.from, true);
    match source {
        Some(ty) if !is_generic(ty) => ty,
        _ => match port_type(p, lib, &link.to, false) {
            Some(ty) if !is_generic(ty) => ty,
            _ => SignalType::Any,
        },
    }
}

fn is_generic(ty: SignalType) -> bool {
    matches!(ty, SignalType::Any | SignalType::Number | SignalType::Same)
}

fn port_type(p: &Project, lib: &Library, port: &PortRef, output: bool) -> Option<SignalType> {
    let block = p.logic.block(&port.block)?;
    let def = &lib.resolve(&p.logic, block)?.def;
    let found = if output {
        def.output(&port.port)
    } else {
        def.input(&port.port)
    };
    found.map(|d| d.ty)
}

fn value_text(v: &ParamValue) -> String {
    match v {
        ParamValue::Bool(b) => b.to_string(),
        ParamValue::Int(i) => i.to_string(),
        ParamValue::Float(f) => format!("{f}"),
        ParamValue::Text(s) => s.clone(),
    }
}

fn to_json(v: &ParamValue) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppState;
    use std::path::{Path, PathBuf};

    fn pump_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump")
    }

    fn open_pump() -> AppState {
        let mut state = AppState::new();
        state.open(&pump_path()).expect("examples/pump opens");
        state
    }

    fn pump_project() -> Project {
        Project::load(pump_path()).expect("examples/pump loads")
    }

    fn block<'a>(view: &'a LogicView, id: &str) -> &'a ViewBlock {
        view.blocks
            .iter()
            .find(|b| b.id == id)
            .unwrap_or_else(|| panic!("block {id} is in the view"))
    }

    #[test]
    fn every_placed_block_is_in_the_view() {
        let state = open_pump();
        let view = state.logic_view().expect("logic view");
        let project = pump_project();
        let placed: Vec<&str> = project
            .logic
            .blocks
            .iter()
            .filter(|b| project.layout.blocks.contains_key(&b.id))
            .map(|b| b.id.as_str())
            .collect();
        assert!(!placed.is_empty());
        assert_eq!(view.blocks.len(), placed.len());
        for id in placed {
            block(&view, id);
        }
        assert!(!view.sheets.is_empty());
    }

    #[test]
    fn linking_a_widget_puts_it_next_to_its_target() {
        let mut state = open_pump();
        let add = serde_json::json!({"type": "web_value", "id": "shown", "params": {"caption": "Давление"}});
        state.run("add_block", &add).expect("widget added");
        let link = serde_json::json!({"from": "pressure.out", "to": "shown.in"});
        state.run("connect", &link).expect("widget linked");
        let view = state.logic_view().expect("logic view");
        let card = block(&view, "shown");
        assert_eq!(
            (card.shape, card.label.as_str(), card.page),
            ("set", "Веб:shown", Some("web"))
        );
        assert_eq!(card.sheet, block(&view, "pressure").sheet);
        assert!(card.x > block(&view, "pressure").x);
        assert!(view.links.iter().any(|l| l.to == "shown.in"));
        assert!(view.page_refs.is_empty());
    }

    #[test]
    fn widget_on_a_sheet_is_a_card_and_swaps() {
        let mut state = open_pump();
        for (kind, id) in [
            ("web_value", "shown"),
            ("web_value", "other"),
            ("web_net", "network_form"),
        ] {
            let add =
                serde_json::json!({"type": kind, "id": id, "params": {"caption": "Давление"}});
            state.run("add_block", &add).expect("widget added");
        }
        let place = serde_json::json!({"id": "shown", "sheet": 1, "x": 400.0, "y": 100.0});
        state.run("place_on_sheet", &place).expect("placed");
        let card_id = "shown_2";
        let link = serde_json::json!({"from": "pressure.out", "to": format!("{card_id}.in")});
        state.run("connect", &link).expect("card linked");
        let view = state.logic_view().expect("logic view");
        let card = block(&view, card_id);
        assert!(view.links.iter().any(|l| l.to == "shown_2.in"));
        assert!(view.page_refs.is_empty());
        // The caption of the widget stands over the card instead of its id.
        assert_eq!(card.title.as_deref(), Some("Давление"));
        // The card offers the widgets of the page and only the write permission.
        let info = state.block_info(card_id).expect("info");
        assert_eq!(info.shown.as_deref(), Some("shown"));
        let ids: Vec<_> = info.widgets.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["shown", "other", "network_form"]);
        assert!(info.widgets.iter().all(|w| w.group.starts_with("1.")));
        assert!(info.params.iter().all(|p| p.name == "can_write"));
        // The card takes another widget, keeps the link and is named after it.
        let swap = serde_json::json!({"id": card_id, "with": "other"});
        let out = state.run("swap_widget", &swap).expect("swapped");
        assert_eq!(
            (out["id"].as_str(), out["removed_links"].as_u64()),
            (Some("other_2"), Some(0))
        );
        let view = state.logic_view().expect("logic view");
        assert!(view.links.iter().any(|l| l.to == "other_2.in"));
        // The network form has no input: swapping to it drops the link.
        let swap = serde_json::json!({"id": "other_2", "with": "network_form"});
        assert_eq!(
            state.run("swap_widget", &swap).expect("swapped")["removed_links"],
            1
        );
    }

    #[test]
    fn box_ports_and_sides() {
        let state = open_pump();
        let view = state.logic_view().expect("logic view");
        let low = block(&view, "low");
        assert_eq!(low.shape, "box");
        assert!(low.inputs.iter().any(|p| p.name == "a"));
        assert!(low.outputs.iter().any(|p| p.name == "out"));
        assert!(low.inputs.iter().all(|p| !p.label.is_empty()));
    }

    #[test]
    fn pin_note_and_link() {
        let state = open_pump();
        let view = state.logic_view().expect("logic view");
        assert_eq!(block(&view, "pump").note.as_deref(), Some("GPIO26"));
        assert_eq!(block(&view, "low").note, None);

        let link = view
            .links
            .iter()
            .find(|l| l.from == "pressure.out" && l.to == "low.a")
            .expect("link pressure.out -> low.a");
        let out = block(&view, "pressure")
            .outputs
            .iter()
            .find(|p| p.name == "out")
            .expect("pressure.out port");
        assert_eq!(link.ty, out.ty, "link has the type of its output");
    }

    #[test]
    fn sizes_are_on_the_grid() {
        let state = open_pump();
        let view = state.logic_view().expect("logic view");
        for b in &view.blocks {
            let grid = crab_layout::GRID as f32;
            assert_eq!(b.w.rem_euclid(grid), 0.0, "{} width", b.id);
            assert_eq!(b.h.rem_euclid(grid), 0.0, "{} height", b.id);
            if b.shape == "box" {
                assert!(
                    b.w >= crab_layout::MIN_BOX_W as f32,
                    "{} is at least 64 wide",
                    b.id
                );
                let rows = b.inputs.len().max(b.outputs.len()).max(1);
                assert_eq!(
                    b.h,
                    (crab_layout::HEAD_H + crab_layout::ROW_H * rows as i32 + 10) as f32,
                    "{} height",
                    b.id
                );
            }
        }
    }

    /// The number on a block is its place in the scan, as the module runs it (specs/canvas-rules).
    #[test]
    fn blocks_carry_their_execution_number() {
        let view = open_pump().logic_view().expect("logic view");
        let mut by_number: Vec<(u32, &str)> = view
            .blocks
            .iter()
            .map(|b| (b.order, b.id.as_str()))
            .collect();
        by_number.sort_unstable();
        let ids: Vec<&str> = by_number.iter().map(|(_, id)| *id).collect();
        assert_eq!(ids, ["sensor", "pressure", "low", "delay", "pump"]);
        assert_eq!(by_number[0].0, 1);
    }

    /// Wires come routed from `crab-layout`, in sheet coordinates.
    #[test]
    fn links_come_routed() {
        let view = open_pump().logic_view().expect("logic view");
        assert_eq!(view.routes.len(), 4);
        for r in &view.routes {
            assert!(!r.segments.is_empty() && r.broken.is_empty(), "{r:?}");
            assert!(r.segments.iter().flatten().all(|p| p.0 < 2000));
            assert_eq!(r.branches.len(), 1, "{r:?}");
        }
        assert!(view.order_links.is_empty());
    }

    /// The block size is one rule shared by every editor and the check (specs/canvas-rules).
    #[test]
    fn sizes_come_from_crab_layout() {
        let state = open_pump();
        let view = state.logic_view().expect("logic view");
        let project = pump_project();
        let (lib, _) = Library::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library"))
            .expect("library loads");
        for b in &view.blocks {
            let block = project.logic.block(&b.id).expect("block in logic");
            let (w, h) =
                crab_layout::block_size(block, lib.resolve(&project.logic, block).map(|l| &l.def));
            assert_eq!((b.w, b.h), (w as f32, h as f32), "{}", b.id);
        }
    }

    #[test]
    fn a_pin_lists_the_board_pins_and_marks_taken_ones() {
        let state = open_pump();
        let pins = |id: &str| {
            let info = state.block_info(id).expect("block info");
            let pin = info
                .params
                .into_iter()
                .find(|p| p.name == "pin")
                .expect("pin param");
            pin.pins.expect("the board has a pin table")
        };
        let sensor = pins("sensor");
        let own = sensor
            .iter()
            .find(|c| c.gpio == 34)
            .expect("GPIO34 is an ADC pin");
        assert!(own.free, "the block's own pin can be chosen");
        let pump = sensor
            .iter()
            .find(|c| c.gpio == 26)
            .expect("GPIO26 is an ADC pin");
        assert!(
            !pump.free && pump.text.contains("занят: «pump»"),
            "{}",
            pump.text
        );
        assert!(
            pins("pump").iter().all(|c| c.gpio != 34),
            "an input-only pin is not offered to an output"
        );
        let delay = state.block_info("delay").expect("block info");
        assert!(delay.params.iter().all(|p| p.pins.is_none()));
    }

    #[test]
    fn block_info_lists_params_with_values() {
        let state = open_pump();
        let info = state.block_info("delay").expect("block_info delay");
        assert_eq!(info.kind, "timer_on");
        let time = info
            .params
            .iter()
            .find(|p| p.name == "time")
            .expect("timer has the time parameter");
        assert_eq!(time.kind, ParamKind::Duration);
        assert_eq!(time.value, Some(Value::String("5s".to_owned())));
        assert!(!time.as_input);
        let docs = info.docs.expect("the on-delay timer has docs.md");
        assert!(!docs.trim().is_empty());
    }

    #[test]
    fn block_info_reads_local_wifi_password_when_stripped_from_project() {
        let lib = Library::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library"))
            .unwrap()
            .0;
        let mut project = pump_project();
        let mut block = crab_core::Block {
            id: "wifi1".into(),
            kind: "wifi".into(),
            ..Default::default()
        };
        block
            .params
            .insert("ssid".into(), ParamValue::Text("Home".into()));
        block
            .params
            .insert("password".into(), ParamValue::Text("secret123".into()));
        project.logic.blocks.push(block);

        let mut store = crab_core::LocalValues::default();
        assert!(project.take_local(&lib, &mut store));
        assert!(!project
            .logic
            .block("wifi1")
            .unwrap()
            .params
            .contains_key("password"));

        let pass_value = |p: &Project| {
            block_info_with_local(p, &lib, "wifi1", Some(&store))
                .unwrap()
                .params
                .into_iter()
                .find(|param| param.name == "password")
                .unwrap()
                .value
        };

        assert_eq!(
            pass_value(&project),
            Some(Value::String("secret123".to_owned()))
        );

        let wifi_idx = project
            .logic
            .blocks
            .iter()
            .position(|b| b.id == "wifi1")
            .unwrap();
        project.logic.blocks[wifi_idx]
            .params
            .insert("ssid".into(), ParamValue::Text("Unknown".into()));
        assert_eq!(pass_value(&project), Some(Value::String(String::new())));

        project.logic.blocks[wifi_idx]
            .params
            .insert("ssid".into(), ParamValue::Text("Home".into()));
        project.logic.blocks[wifi_idx]
            .params
            .insert("password".into(), ParamValue::Text("newpass".into()));
        assert_eq!(
            pass_value(&project),
            Some(Value::String("newpass".to_owned()))
        );
    }

    #[test]
    fn widget_choices_have_real_active_value_types() {
        let lib = Library::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library"))
            .unwrap()
            .0;
        let mut project = pump_project();
        for (id, kind, signal) in [
            ("chart_float", "web_chart", 1),
            ("chart_int", "web_chart", 2),
            ("chart_bool", "web_chart", 3),
            ("text_tag", "web_text_input", 0),
            ("decoration", "web_label", 0),
        ] {
            let mut b = crab_core::Block {
                id: id.into(),
                kind: kind.into(),
                ..Default::default()
            };
            if signal != 0 {
                b.params.insert("signal".into(), ParamValue::Int(signal));
            }
            project.logic.blocks.push(b);
        }
        let choices = widget_choices(&project, &lib, "web_chart");
        for (id, ty) in [
            ("chart_float", "float"),
            ("chart_int", "int"),
            ("chart_bool", "bool"),
            ("text_tag", "string"),
            ("decoration", ""),
        ] {
            assert_eq!(choices.iter().find(|w| w.id == id).unwrap().ty, ty, "{id}");
        }
    }

    #[test]
    fn unknown_block_is_an_error() {
        let state = open_pump();
        assert_eq!(
            state.block_info("no_such_block").unwrap_err(),
            "нет блока «no_such_block»"
        );
    }
}
