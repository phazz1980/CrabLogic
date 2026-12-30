use super::*;
use crate::lan8720::Lan8720;
use crate::pins::Chip;

/// Blocks on pins of an expander that the board carries: the pin must be one the board
/// brings out and must do what the block wants.
pub(super) fn check_board_expanders(
    project: &Project,
    lib: &Library,
    layout: &BoardLayout,
    report: &mut Report,
) {
    for u in crate::expander::expander_uses(&project.logic, lib) {
        let Some(e) = project.logic.expander(&u.expander) else {
            continue;
        };
        let Some(board) = layout.expander_for(e) else {
            continue;
        };
        let id = u.block.as_str();
        if u.pin < 0 || u.pin >= i64::from(e.chip.pins()) {
            continue;
        }
        let problem = if board.pin(u.pin).is_none() {
            "не выведен на плате"
        } else if board.fits(u.pin, u.mode) {
            continue;
        } else {
            match u.mode {
                crate::PinMode::In => "не работает как цифровой вход",
                crate::PinMode::Out => "не работает как цифровой выход",
                _ => "не работает как цифровой вход и выход",
            }
        };
        report.block_error(
            DiagKind::ExpanderPin,
            id,
            format!(
                "блок «{id}»: вывод P{} расширителя «{}» {problem} у {}",
                u.pin,
                u.expander,
                layout.name()
            ),
        );
    }
}

/// A block made for a user board (its relays) works only in a project of that board.
pub(super) fn check_board_blocks(project: &Project, lib: &Library, report: &mut Report) {
    let model = project.config.board.model.as_deref();
    let chip = Chip::of_board(&project.config.board);
    let has_zigbee_join = project.logic.blocks.iter().any(|b| b.kind == "zigbee_join");
    let mut zigbee_slots = std::collections::BTreeMap::new();
    for block in &project.logic.blocks {
        if project.zigbee_enabled() && crate::project::ZIGBEE_KINDS.contains(&block.kind.as_str()) {
            if chip != Some(Chip::Esp32C6) {
                report.block_error(
                    DiagKind::BoardBlock,
                    &block.id,
                    "Zigbee blocks require ESP32-C6".to_owned(),
                );
            } else if block.kind != "zigbee_join" && !has_zigbee_join {
                report.block_error(
                    DiagKind::BoardBlock,
                    &block.id,
                    "Add the Zigbee network block before using Zigbee channels".to_owned(),
                );
            } else if !project.config.zigbee_device.is_empty() {
                if block.kind == "zigbee_join" {
                    if let Err(message) = project.zigbee_inventory() {
                        report.block_error(DiagKind::BoardBlock, &block.id, message);
                    }
                }
            } else if block.kind == "zigbee_join"
                && block.params.get("device_profile") == Some(&ParamValue::Int(1))
                && (!project.logic.blocks.iter().any(|b| {
                    b.kind == "zigbee_sensor_probe"
                        && matches!(b.params.get("profile"), None | Some(ParamValue::Int(0)))
                }) || project.logic.blocks.iter().any(|b| {
                    b.kind == "zigbee_on_off"
                        || (b.kind == "zigbee_sensor_probe"
                            && matches!(b.params.get("profile"), Some(ParamValue::Int(1 | 2))))
                }))
            {
                report.block_error(DiagKind::BoardBlock, &block.id,
                    "Профиль датчика температуры требует термодатчик; блоки Вкл/Выкл, открытия и движения несовместимы".to_owned());
            } else if block.kind == "zigbee_join"
                && block.params.get("device_profile") == Some(&ParamValue::Int(2))
                && project
                    .logic
                    .blocks
                    .iter()
                    .any(|b| b.kind == "zigbee_on_off")
            {
                report.block_error(
                    DiagKind::BoardBlock,
                    &block.id,
                    "Термостат несовместим с блоком Вкл/Выкл на одном endpoint 10".to_owned(),
                );
            } else if block.kind == "zigbee_join"
                && block.params.get("device_profile") == Some(&ParamValue::Int(2))
            {
                let bound = |key, default| match block.params.get(key) {
                    None => Some(default),
                    Some(ParamValue::Int(n)) => Some(*n),
                    _ => None,
                };
                let valid = matches!((bound("therm_min",700),bound("therm_max",3000)),
                    (Some(lo),Some(hi)) if (500..=6500).contains(&lo) && (lo..=6500).contains(&hi));
                if !valid {
                    report.block_error(
                        DiagKind::BoardBlock,
                        &block.id,
                        "Уставка Zigbee: минимум ≤ максимум, оба в пределах 5–65 °C".to_owned(),
                    );
                }
            } else if block.kind == "zigbee_sensor_probe" {
                let get = |key, default| match block.params.get(key) {
                    None => Some(default),
                    Some(ParamValue::Int(n)) => Some(*n),
                    _ => None,
                };
                match (get("profile", 0), get("slot", 1)) {
                    (Some(profile @ 0..=2), Some(slot @ 1..=2)) => {
                        if let Some(other) = zigbee_slots.insert((profile, slot), &block.id) {
                            report.block_error(
                                DiagKind::BoardBlock,
                                &block.id,
                                format!(
                                    "Zigbee endpoint {} is already used by {other}",
                                    10 + 2 * profile + slot
                                ),
                            );
                        }
                    }
                    _ => report.block_error(
                        DiagKind::BoardBlock,
                        &block.id,
                        "Sensor profile and slot must be fixed: profile 0..2, slot 1..2".to_owned(),
                    ),
                }
            }
        }
        let Some(owner) = lib
            .get(&block.kind)
            .and_then(|b| b.def.info.board.as_deref())
            .filter(|&owner| Some(owner) != model)
        else {
            continue;
        };
        let owner_name = lib
            .boards()
            .get(owner)
            .map_or(owner, |b| b.def.info.name.as_str());
        let id = block.id.as_str();
        report.block_error(
            DiagKind::BoardBlock,
            id,
            format!(
                "блок «{id}»: тип «{}» сделан для платы «{owner_name}», а в проекте выбрана другая; выберите эту плату в настройках проекта или замените блок",
                block.kind
            ),
        );
    }
}

/// The `ethernet` block with LAN8720: only the classic ESP32 has the EMAC, and an
/// oscillator on GPIO0 with no power pin may stop the boot.
pub(super) fn check_lan8720(project: &Project, chip: Option<Chip>, report: &mut Report) {
    for block in project.logic.blocks.iter().filter(|b| b.kind == "ethernet") {
        let Some(phy) = Lan8720::from_params(&block.params) else {
            continue;
        };
        let id = block.id.as_str();
        if chip.is_some_and(|c| c != Chip::Esp32) {
            report.block_error(
                DiagKind::BoardBlock,
                id,
                format!("блок «{id}»: LAN8720 работает только на классическом ESP32 — у этого чипа нет встроенного Ethernet (EMAC); выберите W5500 или плату ESP32"),
            );
        }
        // Only for the own pins: a preset is a board as the user has it (decision 27 of
        // `specs/wasm-kernel/questions.md`).
        let custom =
            matches!(block.params.get("preset"), Some(ParamValue::Text(p)) if p == "custom");
        if custom && phy.clock_risk() {
            report.push(
                DiagKind::PinWarning,
                Severity::Warning,
                Some(id),
                None,
                format!("блок «{id}»: генератор 50 МГц модуля LAN8720 подаёт такт на GPIO0 с момента включения, а GPIO0 решает режим загрузки — ESP32 может не запуститься. Нужен вывод «Питание PHY», который включает генератор после старта (или доработка модуля)"),
            );
        }
    }
}

/// Declarations of the expanders and the blocks standing on their pins.
pub(super) fn check_expanders(logic: &Logic, lib: &Library, report: &mut Report) {
    let mut ids: HashSet<&str> = HashSet::new();
    for (i, e) in logic.expanders.iter().enumerate() {
        let message = if !ids.insert(e.id.as_str()) {
            Some(format!("расширитель «{}» объявлен дважды", e.id))
        } else if let Some(problem) = e.problem() {
            Some(problem)
        } else {
            logic.expanders[..i]
                .iter()
                .find(|o| o.address == e.address && o.sda == e.sda && o.scl == e.scl)
                .map(|o| {
                    format!(
                        "расширитель «{}»: адрес 0x{:02X} на этой шине уже занят расширителем «{}»",
                        e.id, e.address, o.id
                    )
                })
        };
        if let Some(message) = message {
            report.push(DiagKind::Expander, Severity::Error, None, None, message);
        }
    }
    for block in logic.blocks.iter().filter(|b| b.tag.is_none()) {
        let Some(name) = &block.expander else {
            continue;
        };
        let id = block.id.as_str();
        let supported = lib
            .resolve(logic, block)
            .is_none_or(|l| l.def.info.expander);
        if !supported {
            report.block_error(
                DiagKind::Expander,
                id,
                format!(
                    "блок «{id}»: тип «{}» не может стоять на выводе расширителя",
                    block.kind
                ),
            );
        } else if logic.expander(name).is_none() {
            report.block_error(
                DiagKind::Expander,
                id,
                format!("блок «{id}»: расширитель «{name}» не найден"),
            );
        }
    }
    let uses = crate::expander::expander_uses(logic, lib);
    for (i, u) in uses.iter().enumerate() {
        let Some(e) = logic.expander(&u.expander) else {
            continue;
        };
        let id = u.block.as_str();
        if u.pin < 0 || u.pin >= i64::from(e.chip.pins()) {
            report.block_error(
                DiagKind::ExpanderPin,
                id,
                format!(
                    "блок «{id}»: у {} расширителя «{}» нет вывода P{}, допустимы P0–P{}",
                    e.chip.name(),
                    e.id,
                    u.pin,
                    e.chip.pins() - 1
                ),
            );
        } else if let Some(first) = uses[..i]
            .iter()
            .find(|o| o.expander == u.expander && o.pin == u.pin)
        {
            report.block_error(
                DiagKind::ExpanderPin,
                id,
                format!(
                    "блок «{id}»: вывод P{} расширителя «{}» уже занят блоком «{}»",
                    u.pin, u.expander, first.block
                ),
            );
        }
    }
}

/// Two blocks (or two parameters of one block) on one pin, unless the pin is
/// shared on purpose (a 1-Wire bus).
pub(super) fn check_pin_conflicts(uses: &[PinUse], report: &mut Report) {
    for (i, u) in uses.iter().enumerate() {
        let Some(first) = uses[..i]
            .iter()
            .find(|other| other.gpio == u.gpio && !other.can_share(u))
        else {
            continue;
        };
        let message = if first.block == u.block {
            format!(
                "блок «{}»: параметры «{}» и «{}» на одном выводе GPIO{}",
                u.block, first.param, u.param, u.gpio
            )
        } else {
            format!(
                "блок «{}»: вывод GPIO{} уже занят блоком «{}»",
                u.block, u.gpio, first.block
            )
        };
        report.block_error(DiagKind::PinBusy, &u.block, message);
    }
}

/// Pins a block uses against the board: missing ones and unfit ones are errors, the
/// pin's own remark a warning, except for the `quiet` blocks.
pub(super) fn check_board_pins(
    layout: &BoardLayout,
    uses: &[PinUse],
    quiet: &HashSet<&str>,
    report: &mut Report,
) {
    for u in uses {
        let (id, gpio) = (u.block.as_str(), u.gpio);
        let Some(pin) = layout.pin(gpio) else {
            report.block_error(
                DiagKind::PinUnavailable,
                id,
                format!(
                    "блок «{id}»: у {} нет вывода GPIO{gpio}{}",
                    layout.name(),
                    if u.mode == crate::PinMode::Dac {
                        " (ЦАП есть только у ESP32: GPIO25 и GPIO26)"
                    } else {
                        ""
                    }
                ),
            );
            continue;
        };
        let problem = if pin.flash {
            Some("занят флеш-памятью")
        } else if !pin.fits(u.mode) {
            Some(match u.mode {
                crate::PinMode::Adc => "без АЦП",
                crate::PinMode::Dac => "без ЦАП (ЦАП есть только у ESP32: GPIO25 и GPIO26)",
                crate::PinMode::Pwm => "не умеет ШИМ",
                crate::PinMode::In => "не работает как цифровой вход",
                _ if pin.input_only => "работает только на вход",
                crate::PinMode::Out => "не работает как цифровой выход",
                crate::PinMode::Io => "не работает как цифровой вход и выход",
            })
        } else {
            None
        };
        if let Some(problem) = problem {
            report.block_error(
                DiagKind::PinUnavailable,
                id,
                format!(
                    "блок «{id}»: вывод GPIO{gpio} {problem} у {}",
                    layout.name()
                ),
            );
        } else if layout.chip().is_editor_link(gpio) && !quiet.contains(id) {
            report.block_error(
                DiagKind::PinUnavailable,
                id,
                format!(
                    "блок «{id}»: вывод GPIO{gpio} занят связью с редактором ({}), мастер его не отдаёт блокам у {}",
                    pin.warning.as_deref().unwrap_or("заливка и отладка"),
                    layout.name()
                ),
            );
        } else if let Some(warning) = pin.warning.as_ref().filter(|_| !quiet.contains(id)) {
            report.push(
                DiagKind::PinWarning,
                Severity::Warning,
                Some(id),
                None,
                format!("блок «{id}»: вывод GPIO{gpio} — {warning}"),
            );
        }
        let output = matches!(
            u.mode,
            crate::PinMode::Out | crate::PinMode::Pwm | crate::PinMode::Io
        );
        // Only strapping pins where an output load can stop the boot (GPIO2/15/8 drive LEDs
        // fine); the LAN8720 has its own strapping check (`check_lan8720`).
        let risky = match layout.chip() {
            Chip::Esp32 => matches!(gpio, 0 | 12),
            Chip::Esp32S3 => matches!(gpio, 0 | 45 | 46),
            Chip::Esp32C6 => matches!(gpio, 4 | 5 | 9 | 15),
            Chip::Esp32C3 | Chip::Esp32C3SuperMini => gpio == 9,
        };
        if problem.is_none()
            && output
            && pin.strapping
            && risky
            && u.kind != "ethernet"
            && !quiet.contains(id)
        {
            let extra = if gpio == 12 && layout.chip() == Chip::Esp32 {
                ": высокий уровень на GPIO12 при включении задаёт напряжение флеш-памяти 1,8 В, и плата не загрузится"
            } else {
                ": уровень на нём при включении выбирает режим загрузки, внешняя нагрузка может помешать запуску"
            };
            report.push(
                DiagKind::PinWarning,
                Severity::Warning,
                Some(id),
                None,
                format!("блок «{id}»: выход на загрузочном выводе GPIO{gpio}{extra}"),
            );
        }
    }
    check_pwm_channels(layout, uses, report);
}

/// Pins used as PWM outputs against the LEDC channels of the chip.
fn check_pwm_channels(layout: &BoardLayout, uses: &[PinUse], report: &mut Report) {
    let mut pins: Vec<i64> = Vec::new();
    for u in uses.iter().filter(|u| u.mode == crate::PinMode::Pwm) {
        if !pins.contains(&u.gpio) {
            pins.push(u.gpio);
        }
    }
    let limit = layout.chip().pwm_channels();
    if pins.len() > limit {
        let block = uses
            .iter()
            .filter(|u| u.mode == crate::PinMode::Pwm)
            .find(|u| u.gpio == pins[limit])
            .map(|u| u.block.as_str());
        report.push(
            DiagKind::PinUnavailable,
            Severity::Error,
            block,
            None,
            format!("ШИМ-выходов {}, у платы только {limit} каналов", pins.len()),
        );
    }
}

/// Block types that count pulses with a hardware counter (PCNT) on ESP32, ESP32-S3 and ESP32-C6.
pub const COUNTER_BLOCKS: [&str; 4] = ["fast_counter", "frequency", "quad_encoder", "nst1001"];
/// PCNT units of the classic ESP32.
pub const PCNT_UNITS_ESP32: usize = 8;
/// PCNT units of the ESP32-S3.
pub const PCNT_UNITS_ESP32_S3: usize = 4;
/// Pulse rate the software counter of the ESP32-C3 counts without loss with margin (measured 14.11.2026:
/// 100 kHz without Wi-Fi, losses from 150 kHz; specs/pcnt).
pub const SOFT_COUNTER_KHZ_ESP32_C3: u32 = 50;

/// Counter blocks of one board: the PCNT units run out, the C3 counts in software.
pub(super) fn check_counters(project: &Project, chip: Option<Chip>, report: &mut Report) {
    let ids: Vec<&str> = project
        .logic
        .blocks
        .iter()
        .filter(|b| b.tag.is_none() && COUNTER_BLOCKS.contains(&b.kind.as_str()))
        .map(|b| b.id.as_str())
        .collect();
    let (limit, name) = match chip {
        Some(Chip::Esp32) => (PCNT_UNITS_ESP32, "ESP32"),
        Some(Chip::Esp32S3) => (PCNT_UNITS_ESP32_S3, "ESP32-S3"),
        Some(Chip::Esp32C6) => (4, "ESP32-C6"),
        Some(Chip::Esp32C3 | Chip::Esp32C3SuperMini) => {
            for id in ids {
                if project
                    .logic
                    .block(id)
                    .is_some_and(|block| block.kind == "nst1001")
                {
                    report.block_error(
                        DiagKind::BoardBlock,
                        id,
                        format!("блок «{id}»: NST1001 требует аппаратный PCNT (ESP32, ESP32-S3 или ESP32-C6); ESP32-C3 не поддерживается"),
                    );
                    continue;
                }
                report.push(
                    DiagKind::PinWarning,
                    Severity::Warning,
                    Some(id),
                    None,
                    format!("блок «{id}»: ESP32-C3: нет аппаратного счётчика, счёт на прерываниях GPIO — до ~{SOFT_COUNTER_KHZ_ESP32_C3} кГц, нагружает процессор"),
                );
            }
            return;
        }
        None => return,
    };
    if ids.len() > limit {
        report.block_error(
            DiagKind::BoardBlock,
            ids[limit],
            format!(
                "на плате {} быстрых счётчиков, у {name} их {limit} (блоки PCNT)",
                ids.len()
            ),
        );
    }
}

/// Blocks and expanders on the shared I2C bus must use the bus pins; a pin of their own that
/// differs is an error. With no bus set, the board's default bus applies and nothing is checked.
pub(super) fn check_i2c_bus(project: &Project, report: &mut Report) {
    let bus = project.config.i2c;
    if !bus.is_set() {
        return;
    }
    let differs = |sda: i64, scl: i64| sda >= 0 && (sda, scl) != (bus.sda, bus.scl);
    let text = format!("SDA GPIO{}, SCL GPIO{}", bus.sda, bus.scl);
    for e in &project.logic.expanders {
        if differs(e.sda, e.scl) {
            report.push(
                DiagKind::I2cBus,
                Severity::Error,
                None,
                None,
                format!(
                    "расширитель «{}»: выводы не совпадают с шиной I2C проекта ({text})",
                    e.id
                ),
            );
        }
    }
    for block in project
        .logic
        .blocks
        .iter()
        .filter(|b| b.tag.is_none() && crate::project::I2C_BLOCKS.contains(&b.kind.as_str()))
    {
        let pin = |name: &str| match block.params.get(name) {
            Some(ParamValue::Int(v)) => *v,
            _ => -1,
        };
        if differs(pin("sda"), pin("scl")) {
            report.block_error(
                DiagKind::I2cBus,
                &block.id,
                format!(
                    "блок «{}»: выводы не совпадают с шиной I2C проекта ({text})",
                    block.id
                ),
            );
        }
    }
}
