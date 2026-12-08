//! Check of the electrical panel (`panel.toml`, `specs/electrical-schematics`).
//!
//! It is a separate report, not a part of [`crate::check_project`]: the panel only feeds the
//! documentation, so a mistake in it must never stop the firmware build. A project with an empty
//! panel gets no diagnostics at all.

use std::collections::HashMap;

use super::{DiagKind, Report, Severity};
use crate::panel::{is_valid_designation, Device, DeviceKind};
use crate::{Library, ParamKind, PinMode, Project};

/// Which way a tag of the project carries the signal, seen from the board.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Input,
    Output,
}

/// A tag of the project that the panel can be bound to.
#[derive(Clone, Copy)]
struct TagIo {
    way: Way,
    /// Digital (on/off) or analog (ADC, PWM, DAC).
    digital: bool,
}

/// Direction and kind of the signal of a tag, from the mode of its pin; `None` for bus pins.
fn tag_io(mode: PinMode) -> Option<TagIo> {
    let (way, digital) = match mode {
        PinMode::In => (Way::Input, true),
        PinMode::Adc => (Way::Input, false),
        PinMode::Out => (Way::Output, true),
        PinMode::Pwm | PinMode::Dac => (Way::Output, false),
        PinMode::Io => return None,
    };
    Some(TagIo { way, digital })
}

/// What a device kind demands of its binding.
struct Need {
    way: Way,
    /// Only a digital signal fits (coil, button).
    digital_only: bool,
    /// What the device is, for the message.
    what: &'static str,
}

fn need(kind: DeviceKind) -> Option<Need> {
    let (way, digital_only, what) = match kind {
        DeviceKind::Contactor => (Way::Output, true, "катушка контактора"),
        DeviceKind::Relay => (Way::Output, true, "катушка реле"),
        DeviceKind::Button => (Way::Input, true, "кнопка"),
        DeviceKind::Sensor => (Way::Input, false, "датчик"),
        DeviceKind::Aux => (Way::Input, true, "доп. контакт"),
        _ => return None,
    };
    Some(Need {
        way,
        digital_only,
        what,
    })
}

fn way_name(way: Way) -> &'static str {
    match way {
        Way::Input => "вход",
        Way::Output => "выход",
    }
}

fn way_dative(way: Way) -> &'static str {
    match way {
        Way::Input => "входу",
        Way::Output => "выходу",
    }
}

/// An input or output of the project that a device of the panel can be bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelTag {
    /// The name of the tag.
    pub name: String,
    /// A signal into the board (otherwise out of it).
    pub input: bool,
    /// On/off (otherwise analog: ADC, PWM, DAC).
    pub digital: bool,
}

/// The inputs and outputs of the project (tags with a pin that is not a bus).
pub fn panel_tags(project: &Project, lib: &Library) -> Vec<PanelTag> {
    project
        .logic
        .blocks
        .iter()
        .filter(|b| project.is_tag(lib, &b.id))
        .filter_map(|block| {
            let mode = lib
                .resolve(&project.logic, block)?
                .def
                .params
                .iter()
                .find(|p| p.kind == ParamKind::Pin)?
                .mode;
            let io = tag_io(mode)?;
            Some(PanelTag {
                name: block.id.clone(),
                input: io.way == Way::Input,
                digital: io.digital,
            })
        })
        .collect()
}

/// What a device of this kind is bound to, for a list of choices: `(input, digital only)`;
/// `None` for the devices the schema does not drive.
pub fn panel_binding(kind: DeviceKind) -> Option<(bool, bool)> {
    need(kind).map(|n| (n.way == Way::Input, n.digital_only))
}

/// Whether a device of this kind switches poles (its `poles` and `conductors` apply).
fn has_poles(kind: DeviceKind) -> bool {
    matches!(
        kind,
        DeviceKind::Breaker
            | DeviceKind::Rcd
            | DeviceKind::Fuse
            | DeviceKind::Switch
            | DeviceKind::Contactor
            | DeviceKind::Relay
    )
}

/// Checks the phases a device takes on a 400 V supply (`conductors`): only on 400 V, only the
/// conductors of the supply, each once, and as many as the poles of a switching device.
/// The device that feeds `device`: the one whose `load` it is, else its `from`.
fn feeder_of<'a>(
    panel: &'a crate::panel::Panel,
    device: &crate::panel::Device,
) -> Option<&'a crate::panel::Device> {
    panel
        .devices
        .iter()
        .find(|d| d.load == device.id && d.id != device.id)
        .or_else(|| panel.device(&device.from).filter(|d| d.id != device.id))
}

/// The phases `device` passes on to what it feeds on 400 V; `None`: all three (the feed, a
/// three-phase device under it). The same defaults as the drawing: one or two poles take `L1`.
fn passed_phases(
    panel: &crate::panel::Panel,
    device: &crate::panel::Device,
    depth: usize,
) -> Option<Vec<&'static str>> {
    use crate::panel::DeviceKind;
    if depth > panel.devices.len() || device.kind == DeviceKind::Feed {
        return None;
    }
    let lines = crate::panel::Supply::Ac400.lines();
    if !device.conductors.is_empty() {
        return Some(
            lines
                .iter()
                .copied()
                .filter(|l| *l != "N" && device.conductors.iter().any(|c| c == l))
                .collect(),
        );
    }
    if has_poles(device.kind) && matches!(device.poles, Some(1 | 2)) {
        return Some(vec!["L1"]);
    }
    if device.kind == DeviceKind::Psu {
        return None;
    }
    feeder_of(panel, device).and_then(|f| passed_phases(panel, f, depth + 1))
}

fn check_conductors(panel: &crate::panel::Panel, report: &mut Report) {
    for device in panel.devices.iter().filter(|d| !d.conductors.is_empty()) {
        let designation = device.designation();
        if panel.supply != crate::panel::Supply::Ac400 {
            report.push(
                DiagKind::Panel,
                Severity::Warning,
                None,
                None,
                format!(
                    "{designation}: фазы заданы, но питание щита не 400 В — поле не учитывается"
                ),
            );
            continue;
        }
        let lines = panel.supply.lines();
        let mut ok = true;
        for (i, name) in device.conductors.iter().enumerate() {
            if !lines.contains(&name.as_str()) {
                ok = false;
                report.push(
                    DiagKind::Panel,
                    Severity::Error,
                    None,
                    None,
                    format!(
                        "{designation}: проводник «{name}» — такой линии нет (есть: {})",
                        lines.join(", ")
                    ),
                );
            } else if device.conductors[..i].contains(name) {
                ok = false;
                report.push(
                    DiagKind::Panel,
                    Severity::Error,
                    None,
                    None,
                    format!("{designation}: проводник «{name}» назван дважды"),
                );
            }
        }
        if !ok {
            continue;
        }
        // The phases must reach the device: its feeder passes them on (the neutral always passes
        // by from the bus).
        if let Some(feeder) = feeder_of(panel, device) {
            if let Some(passed) = passed_phases(panel, feeder, 0) {
                let missing: Vec<&str> = device
                    .conductors
                    .iter()
                    .map(String::as_str)
                    .filter(|c| *c != "N" && !passed.contains(c))
                    .collect();
                if !missing.is_empty() {
                    report.push(
                        DiagKind::Panel,
                        Severity::Error,
                        None,
                        None,
                        format!(
                            "{designation}: {} нет у питающего {} (есть: {})",
                            missing.join(", "),
                            feeder.designation(),
                            passed.join(", ")
                        ),
                    );
                }
            }
        }
        if !has_poles(device.kind) {
            continue;
        }
        // Without `poles` a switching device has all four conductors.
        let poles = device.poles.unwrap_or(4) as usize;
        if device.conductors.len() != poles {
            report.push(
                DiagKind::Panel,
                Severity::Error,
                None,
                None,
                format!(
                    "{designation}: проводников {}, а полюсов {poles}",
                    device.conductors.len()
                ),
            );
        }
    }
}

/// The group of a terminal of a module: `(module, terminal name, group kind)` for an end of a link
/// (`A1:A`) whose device is a module with its element; `None` for any other end.
fn module_end<'a>(
    panel: &'a crate::panel::Panel,
    end: &'a str,
) -> Option<(&'a str, &'a str, Option<crate::panel_element::GroupKind>)> {
    let (device, terminal) = end.split_once(':')?;
    let d = panel
        .device(device)
        .filter(|d| d.kind == DeviceKind::Module)?;
    let element = panel.element(&d.element)?;
    let kind = element
        .terminals()
        .find(|(_, t)| *t == terminal)
        .map(|(g, _)| element.groups[g].kind);
    Some((device, terminal, kind))
}

/// Modules made from the elements of the user: the element is there and fine, the wires go to its
/// terminals, and the terminals of a bus are joined only to the same terminals of another bus
/// (`A` to `A`, spec panel-elements).
fn check_modules(panel: &crate::panel::Panel, report: &mut Report) {
    use crate::panel_element::GroupKind;
    let mut error = |message: String| {
        report.push(DiagKind::Panel, Severity::Error, None, None, message);
    };
    for device in panel
        .devices
        .iter()
        .filter(|d| d.kind == DeviceKind::Module)
    {
        if device.element.is_empty() {
            error(format!(
                "{}: не выбран элемент модуля",
                device.designation()
            ));
        } else if let Some(element) = panel.element(&device.element) {
            if let Err(message) = element.validate() {
                error(format!("{}: {message}", device.designation()));
            }
        } else {
            error(format!(
                "{}: элемента «{}» нет в проекте",
                device.designation(),
                device.element
            ));
        }
    }
    for link in &panel.links {
        let (from, to) = (module_end(panel, &link.from), module_end(panel, &link.to));
        for end in [from, to].into_iter().flatten() {
            if end.2.is_none() {
                error(format!(
                    "провод {} — {}: у -{} нет вывода «{}»",
                    link.from, link.to, end.0, end.1
                ));
            }
        }
        let (Some((_, a, ka)), Some((_, b, kb))) = (from, to) else {
            // A bus may go to a terminal block or the board: there is nothing to compare.
            continue;
        };
        let (Some(ka), Some(kb)) = (ka, kb) else {
            continue;
        };
        if (ka == GroupKind::Bus || kb == GroupKind::Bus) && (ka != kb || a != b) {
            error(format!(
                "провод {} — {}: вывод шины соединяется только с одноимённым выводом шины",
                link.from, link.to
            ));
        }
    }
}

/// Checks the panel of `project` against its inputs and outputs.
pub fn check_panel(project: &Project, lib: &Library) -> Report {
    let mut report = Report::default();
    let panel = &project.panel;
    if panel.is_empty() {
        return report;
    }
    // A contact that is not bound to a coil yet is a warning: the sheet still builds.
    for device in panel
        .devices
        .iter()
        .filter(|d| d.kind == DeviceKind::Aux && d.of.is_empty())
    {
        report.push(
            DiagKind::Panel,
            Severity::Warning,
            None,
            None,
            format!("{}: контакт не привязан к катушке", device.designation()),
        );
    }
    // A load on a coil is meaningless: only the contacts switch it.
    for device in panel
        .devices
        .iter()
        .filter(|d| d.kind == DeviceKind::Relay && !d.load.is_empty())
    {
        report.push(
            DiagKind::Panel,
            Severity::Warning,
            None,
            None,
            format!(
                "{}: нагрузка подключена к катушке реле; подключите её к контактам",
                device.designation()
            ),
        );
    }
    check_conductors(panel, &mut report);
    check_modules(panel, &mut report);
    let mut error = |message: String| {
        report.push(DiagKind::Panel, Severity::Error, None, None, message);
    };

    // The inputs and outputs of the project: tags with a pin that is not a bus.
    let mut tags: HashMap<&str, TagIo> = HashMap::new();
    for block in &project.logic.blocks {
        if !project.is_tag(lib, &block.id) {
            continue;
        }
        let mode = lib.resolve(&project.logic, block).and_then(|l| {
            l.def
                .params
                .iter()
                .find(|p| p.kind == ParamKind::Pin)
                .map(|p| p.mode)
        });
        if let Some(io) = mode.and_then(tag_io) {
            tags.insert(block.id.as_str(), io);
        }
    }

    // Designations: valid and unique.
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for device in &panel.devices {
        if !is_valid_designation(&device.id) {
            error(format!(
                "устройство «{}»: недопустимое обозначение (буквы, цифры, «_», «-» и «.», без пробелов)",
                device.id
            ));
        }
        // `bus:<name>` in a link is a supply line, so the name is not a device's.
        if device.id.eq_ignore_ascii_case("bus") {
            error(format!(
                "-{}: обозначение занято под шины, выберите другое",
                device.id
            ));
        }
        *seen.entry(device.id.as_str()).or_default() += 1;
    }
    // A wire to a supply line names one of the lines of this panel: the 24 V rails and the
    // conductors of the supply.
    let mut lines: Vec<&str> = vec!["+24V", "0V"];
    for line in panel.supply.lines() {
        if !lines.contains(line) {
            lines.push(line);
        }
    }
    for link in &panel.links {
        for end in [&link.from, &link.to] {
            if let Some(name) = crate::link_bus(end) {
                if !lines.contains(&name) {
                    error(format!(
                        "провод -{} — {}: такой шины нет (есть: {})",
                        link.from,
                        link.to,
                        lines.join(", ")
                    ));
                    break;
                }
            }
        }
    }
    for (i, device) in panel.devices.iter().enumerate() {
        // Say it once, at the first of the equal ones.
        let first = panel.devices.iter().position(|d| d.id == device.id) == Some(i);
        if first && seen[device.id.as_str()] > 1 {
            error(format!(
                "обозначение {} занято несколькими устройствами",
                device.designation()
            ));
        }
    }

    // Bindings.
    let mut owner: HashMap<&str, &Device> = HashMap::new();
    for device in &panel.devices {
        // The main contacts of another coil have no coil of their own to bind (checked below).
        if panel.is_borrowed_contactor(device) {
            continue;
        }
        let want = need(device.kind);
        if device.bind.is_empty() {
            // An auxiliary contact may stay unbound: it is then only drawn on the power sheet. A
            // device wired by hand (a coil with a hand wire to `A1`, a sensor with one to its
            // signal) is driven by that wire instead of a binding.
            let wired = panel.links.iter().any(|l| {
                crate::link_device(&l.from) == device.id || crate::link_device(&l.to) == device.id
            });
            if want.is_some() && device.kind != DeviceKind::Aux && !wired {
                error(format!(
                    "{} не привязано к входу или выходу проекта",
                    device.designation()
                ));
            }
            continue;
        }
        let name = device.bind.split('.').next().unwrap_or_default();
        let tag = project.logic.tag_of(name);
        let Some(io) = tags.get(tag) else {
            error(format!(
                "{}: в проекте нет входа или выхода «{name}»",
                device.designation()
            ));
            continue;
        };
        if let Some(want) = want {
            if io.way != want.way {
                error(format!(
                    "{}: {} привязывается к {} платы, а «{tag}» — {}",
                    device.designation(),
                    want.what,
                    way_dative(want.way),
                    way_name(io.way)
                ));
                continue;
            }
            if want.digital_only && !io.digital {
                error(format!(
                    "{}: {} привязывается к дискретному {}, а «{tag}» — аналоговый (АЦП, ШИМ или ЦАП)",
                    device.designation(),
                    want.what,
                    way_dative(want.way)
                ));
                continue;
            }
        }
        if let Some(first) = owner.insert(tag, device) {
            error(format!(
                "«{tag}» уже привязан к {}, второе устройство — {}",
                first.designation(),
                device.designation()
            ));
        }
    }

    // A sensor of a motor (a thermistor) belongs to a motor.
    for device in panel
        .devices
        .iter()
        .filter(|d| d.kind == DeviceKind::Sensor && !d.of.is_empty())
    {
        match panel.device(&device.of) {
            None => error(format!(
                "датчик {}: нет двигателя «{}», у которого он стоит",
                device.id, device.of
            )),
            Some(parent) if parent.kind != DeviceKind::Motor => error(format!(
                "датчик {}: {} не двигатель (датчик температуры ставится у двигателя)",
                device.id,
                parent.designation()
            )),
            Some(_) => {}
        }
    }

    // A sensor wired through a terminal block (`via`): only a sensor, and the block must exist.
    for device in panel.devices.iter().filter(|d| !d.via.is_empty()) {
        if device.kind != DeviceKind::Sensor {
            error(format!(
                "{}: через клеммник подключают только датчик",
                device.designation()
            ));
        } else if !panel
            .device(&device.via)
            .is_some_and(|t| t.kind == DeviceKind::Terminal)
        {
            error(format!(
                "{}: подключён через «{}», а такого клеммника нет",
                device.designation(),
                device.via
            ));
        }
    }

    // Devices on a branch of another device (`from`): the source must exist and feed others.
    for device in panel.devices.iter().filter(|d| !d.from.is_empty()) {
        let fine = panel.device(&device.from).is_some_and(|s| {
            let relay_contact = panel.is_relay_contact(s);
            s.id != device.id
                && (relay_contact
                    || matches!(
                        s.kind,
                        DeviceKind::Feed
                            | DeviceKind::Breaker
                            | DeviceKind::Rcd
                            | DeviceKind::Fuse
                            | DeviceKind::Switch
                            | DeviceKind::Psu
                            | DeviceKind::Contactor
                            | DeviceKind::Relay
                            | DeviceKind::Terminal
                    ))
        });
        if !fine {
            error(format!(
                "{}: питается от «{}», а такого источника нет",
                device.designation(),
                device.from
            ));
        }
    }

    // The main device: a protection device that stands on the feed, one in the panel; the lines of
    // the feed end on it, so no supply line stands on its output.
    let mains: Vec<&Device> = panel.devices.iter().filter(|d| d.main).collect();
    for device in &mains {
        let name = format!("{}: вводной аппарат", device.designation());
        if !matches!(
            device.kind,
            DeviceKind::Breaker | DeviceKind::Rcd | DeviceKind::Fuse | DeviceKind::Switch
        ) {
            error(format!(
                "{name}: вводным бывает автомат, УЗО, предохранитель или рубильник"
            ));
        }
        // Fed straight from the feed: no device but the feed feeds it, and it is connected.
        let from_feed = panel
            .device(&device.from)
            .is_none_or(|f| f.kind == DeviceKind::Feed);
        let on_feed = !device.free
            && from_feed
            && !panel
                .devices
                .iter()
                .any(|f| f.kind != DeviceKind::Feed && f.load == device.id);
        if !on_feed {
            error(format!("{name} должен питаться прямо от ввода"));
        }
        if let Some(line) = panel
            .devices
            .iter()
            .find(|l| l.kind == DeviceKind::Line && l.of == device.id)
        {
            error(format!(
                "{name}: на его выходе стоит линия питания {}; у вводного шины продолжаются сами",
                line.designation()
            ));
        }
    }
    if mains.len() > 1 {
        error(format!(
            "вводной аппарат один на щит, а помечены: {}",
            mains
                .iter()
                .map(|d| d.designation())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }

    // Supply lines: each stands on the output of one switching device and has its own names.
    for line in panel.devices.iter().filter(|d| d.kind == DeviceKind::Line) {
        let name = format!("линия питания {}", line.id);
        match panel.device(&line.of) {
            None if line.of.is_empty() => error(format!("{name}: не задан аппарат, на выходе которого она стоит")),
            None => error(format!("{name}: нет аппарата «{}»", line.of)),
            Some(parent) if !has_poles(parent.kind) && !panel.is_relay_contact(parent) => error(format!(
                "{name}: на выходе {} линии не бывает (автомат, УЗО, предохранитель, рубильник, контактор, реле или контакт реле)",
                parent.designation()
            )),
            Some(parent) => {
                let twin = panel
                    .devices
                    .iter()
                    .find(|d| d.kind == DeviceKind::Line && d.id != line.id && d.of == parent.id);
                if let Some(twin) = twin {
                    error(format!(
                        "{name}: на выходе {} уже стоит линия {}",
                        parent.designation(),
                        twin.designation()
                    ));
                }
            }
        }
        // The names of the conductors: all different, none empty, one for each pole.
        let mut seen: Vec<&str> = Vec::new();
        for n in &line.names {
            if n.trim().is_empty() {
                error(format!("{name}: пустое имя проводника"));
            } else if seen.contains(&n.as_str()) {
                error(format!("{name}: имя «{n}» повторяется"));
            }
            seen.push(n);
        }
    }

    // Auxiliary contacts: they belong to a switching device and go to the board or to a coil.
    for device in panel.devices.iter().filter(|d| d.kind == DeviceKind::Aux) {
        let name = format!("доп. контакт {}", device.id);
        match panel.device(&device.of) {
            // Reported as a warning above.
            None if device.of.is_empty() => {}
            None => error(format!(
                "{name}: нет аппарата «{}», которому он принадлежит",
                device.of
            )),
            Some(parent)
                if !matches!(
                    parent.kind,
                    DeviceKind::Breaker
                        | DeviceKind::Rcd
                        | DeviceKind::Contactor
                        | DeviceKind::Relay
                        | DeviceKind::Module
                ) =>
            {
                error(format!(
                    "{name}: у {} не бывает доп. контактов (автомат, УЗО, контактор, реле или модуль)",
                    parent.designation()
                ));
            }
            Some(_) => {}
        }
        // Only a contact of a relay switches a load of its own: the main contacts of a contactor
        // and the contacts of a breaker stand in the chain of their device.
        let parent = panel.device(&device.of);
        let of_relay = parent.is_some_and(|p| p.kind == DeviceKind::Relay);
        let powered = !device.load.is_empty() || !device.from.is_empty();
        if powered && parent.is_some() && !of_relay {
            error(format!(
                "{name}: свою нагрузку коммутирует только контакт реле, у {} нагрузку задают у самого аппарата",
                parent.map(Device::designation).unwrap_or_default()
            ));
        }
        if powered && of_relay {
            if !device.series.is_empty() || !device.bind.is_empty() {
                error(format!(
                    "{name}: контакт коммутирует нагрузку и стоит в цепи управления, нужно что-то одно"
                ));
            }
            // An old relay that switches the same load by its poles: two feeders of one device.
            if let Some(relay) = parent.filter(|r| !device.load.is_empty() && r.load == device.load)
            {
                error(format!(
                    "{name}: нагрузку «{}» уже коммутирует само реле {}",
                    device.load,
                    relay.designation()
                ));
            }
        }
        if !device.series.is_empty() {
            if !device.bind.is_empty() {
                error(format!(
                    "{name}: задан и вход платы, и катушка «{}», нужно что-то одно",
                    device.series
                ));
            }
            match panel.device(&device.series) {
                None => error(format!("{name}: нет катушки «{}»", device.series)),
                Some(coil) if !panel.has_own_coil(coil) => {
                    error(format!(
                        "{name}: {} не катушка (контактор или реле)",
                        coil.designation()
                    ));
                }
                Some(_) => {}
            }
        }
    }

    // A terminal block that continues another one (`of`): the other must be a terminal block.
    for device in panel
        .devices
        .iter()
        .filter(|d| d.kind == DeviceKind::Terminal && !d.of.is_empty())
    {
        let name = format!("клеммник {}", device.designation());
        match panel.device(&device.of) {
            None => error(format!("{name}: нет клеммника «{}»", device.of)),
            Some(prev) if prev.kind != DeviceKind::Terminal || prev.id == device.id => {
                error(format!(
                    "{name}: продолжать можно только другой клеммник, а не {}",
                    prev.designation()
                ));
            }
            Some(_) => {}
        }
    }

    // Main contacts of the coil of another device (a contactor with `of`): the coil must exist,
    // be a coil of its own, and the contacts have no binding or wires to a coil of their own.
    for device in panel
        .devices
        .iter()
        .filter(|d| panel.is_borrowed_contactor(d))
    {
        let name = format!("силовые контакты {}", device.designation());
        if !device.bind.is_empty() {
            error(format!(
                "{name}: у контактов чужой катушки нет своего выхода платы, привязку нужно снять (катушка — у {})",
                device.of
            ));
        }
        if device.of == device.id {
            error(format!(
                "{name}: контакты не могут стоять на собственной катушке"
            ));
            continue;
        }
        // One group of main contacts per coil.
        if panel
            .power_contacts_of(&device.of)
            .any(|other| other.id < device.id)
        {
            error(format!(
                "{name}: на катушке «{}» уже стоят другие силовые контакты (на катушку — один контактор)",
                device.of
            ));
        }
        match panel.device(&device.of) {
            None => error(format!("{name}: нет катушки «{}»", device.of)),
            Some(coil) if !matches!(coil.kind, DeviceKind::Contactor | DeviceKind::Relay) => {
                error(format!(
                    "{name}: {} не катушка (контактор или реле)",
                    coil.designation()
                ));
            }
            // A chain or a loop: the target is itself the contacts of another coil.
            Some(coil) if panel.is_borrowed_contactor(coil) => {
                error(format!(
                    "{name}: {} сам стоит на чужой катушке («{}»), цепочки и циклы не допускаются",
                    coil.designation(),
                    coil.of
                ));
            }
            Some(_) => {}
        }
    }

    // What a device switches or feeds.
    for device in &panel.devices {
        if device.load.is_empty() {
            continue;
        }
        if device.load == device.id {
            error(format!(
                "{}: устройство не может коммутировать само себя",
                device.designation()
            ));
        } else if panel.device(&device.load).is_none() {
            error(format!(
                "{}: нет устройства «{}», которое оно коммутирует",
                device.designation(),
                device.load
            ));
        }
    }

    // The power feed graph (as the schematic builds it): a device hangs on its `from`, else on
    // the device whose `load` names it, a supply line hangs on its `of`. A ring has no start.
    let mut parent: HashMap<&str, &str> = HashMap::new();
    for line in panel.devices.iter().filter(|d| d.kind == DeviceKind::Line) {
        if panel.device(&line.of).is_some_and(|s| s.id != line.id) {
            parent.insert(&line.id, &line.of);
        }
    }
    for d in &panel.devices {
        if d.load != d.id && panel.device(&d.load).is_some() {
            parent.entry(&d.load).or_insert(&d.id);
        }
    }
    for d in panel.devices.iter().filter(|d| !d.from.is_empty()) {
        if d.from != d.id && panel.device(&d.from).is_some() {
            parent.insert(&d.id, &d.from);
        }
    }
    let mut reported: Vec<&str> = Vec::new();
    for start in &panel.devices {
        let mut path = vec![start.id.as_str()];
        while let Some(&up) = path.last().and_then(|c| parent.get(c)) {
            if let Some(i) = path.iter().position(|&p| p == up) {
                let ring = &path[i..];
                if !ring.iter().any(|r| reported.contains(r)) {
                    reported.extend(ring);
                    // Printed from the feeding side: the arrows follow the current.
                    let names: Vec<&str> = ring
                        .iter()
                        .rev()
                        .chain(ring.iter().rev().take(1))
                        .copied()
                        .collect();
                    error(format!("кольцо питания: {}", names.join(" → ")));
                }
                break;
            }
            path.push(up);
        }
    }

    // Two contacts of one coil with the same hand-set terminal merge into one wire.
    for coil in &panel.devices {
        let mut used: Vec<(&str, &str)> = Vec::new();
        for contact in panel.aux_of(&coil.id) {
            for pin in contact
                .pins
                .split('-')
                .map(str::trim)
                .filter(|p| !p.is_empty())
            {
                if let Some((other, _)) = used.iter().find(|(o, p)| *p == pin && *o != contact.id) {
                    error(format!(
                        "{}: клемма «{pin}» уже занята контактом {other} той же катушки {}",
                        contact.designation(),
                        coil.designation()
                    ));
                } else {
                    used.push((&contact.id, pin));
                }
            }
        }
    }

    // Every input and output of the project needs a device.
    let unused = project.unused_tags(lib);
    let mut free: Vec<(&str, TagIo)> = tags
        .iter()
        .filter(|(id, _)| !unused.iter().any(|u| u == *id) && !owner.contains_key(*id))
        .map(|(&id, &io)| (id, io))
        .collect();
    free.sort_by_key(|&(id, _)| id);
    for (id, io) in free {
        error(format!("{} «{id}» без устройства в щите", way_name(io.way)));
    }

    // The letter of the designation (IEC 81346).
    for device in &panel.devices {
        let letter = device.kind.letter();
        let fits = device.id.starts_with(letter)
            || (device.kind == DeviceKind::Load && device.id.starts_with(['E', 'Y', 'H', 'R']));
        if !fits && device.kind != DeviceKind::Aux && is_valid_designation(&device.id) {
            report.push(
                DiagKind::Panel,
                Severity::Warning,
                None,
                None,
                format!(
                    "{}: по IEC 81346 обозначение этого устройства начинается с «{letter}»",
                    device.designation()
                ),
            );
        }
    }
    report
}
