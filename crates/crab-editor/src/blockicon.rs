//! Icons of the blocks of the library (FBD style): a small box with the symbol of the function
//! (`&`, `≥1`, `TON`…), a picture for the sensors, timers' waveforms and displays, an icon of the
//! set for the network blocks. A block of the user without its own icon gets the one of its group.

use eframe::egui::{self, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, Ui};

use crate::icons::{self, Icon};

/// What stands in the box of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// The symbol of the function, as in FBD.
    Text(&'static str),
    /// `1` with the inversion circle on the output (NOT).
    Not,
    /// A waveform: rising and falling edge, pulse, square wave.
    Rising,
    Falling,
    Pulse,
    Square,
    /// A thermometer (temperature sensors).
    Thermo,
    /// A screen (displays).
    Screen,
    /// An icon of the set, without the box.
    Icon(Icon),
}

/// The glyph of the block `kind` from the group `group` (the group of `block.toml`).
pub fn glyph(kind: &str, group: &str) -> Glyph {
    use Glyph::*;
    let text = match kind {
        "and" | "bit_and" => "&",
        "or" => "OR",
        "xor" => "=1",
        "bit_or" => "|",
        "bit_xor" => "^",
        "bit_not" => "~",
        "bit_read" => "bit",
        "bit_write" => "→bit",
        "bits_to_byte" => "b→B",
        "byte_to_bits" => "B→b",
        "bytes_to_word" => "B→W",
        "word_to_bytes" => "W→B",
        "bytes_to_dword" => "B→D",
        "dword_to_bytes" => "D→B",
        "int_to_float" => "I→F",
        "float_to_int" => "F→I",
        "num_to_text" => "#→T",
        "text_to_num" => "T→#",
        "ip_to_text" | "text_to_ip" => "IP",
        "add" => "+",
        "sub" => "−",
        "mul" => "×",
        "div" => "÷",
        "mod" => "%",
        "abs" => "|x|",
        "pow" => "xʸ",
        "sq" => "x²",
        "sqrt" => "√",
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        "max" => "max",
        "min" => "min",
        "limit" => "lim",
        "random" => "rnd",
        "compare" => "≶",
        "hysteresis" => "hys",
        "scale" => "scl",
        "scale_table" => "tbl",
        "pid" => "PID",
        "constant" => "123",
        "rs_trigger" => "RS",
        "sr_trigger" => "SR",
        "t_trigger" => "T",
        "debounce" => "db",
        "counter" => "CTU",
        "fast_counter" => "CTF",
        "frequency" => "Hz",
        "encoder" | "quad_encoder" => "ENC",
        "timer_on" => "TON",
        "timer_off" => "TOF",
        "mux" => "MUX",
        "dms" => "DMX",
        "decoder" => "DEC",
        "switch" => "SW",
        "bit_change" | "number_change" | "string_change" => "Δ",
        "digital_in" => "DI",
        "digital_out" => "DO",
        "analog_in" => "AI",
        "analog_out" => "AO",
        "pwm_out" => "PWM",
        "pcf8574_in" => "PI",
        "pcf8574_out" => "PO",
        "text_concat" => "a+b",
        "text_length" => "len",
        "text_find" => "fnd",
        "text_substring" => "sub",
        "text_compare" => "a=b",
        "text_char" => "chr",
        "text_add_char" => "+c",
        "text_const" => "\"T\"",
        "modbus_device" | "modbus_tag" | "modbus_rtu_master" | "modbus_rtu_slave"
        | "modbus_tcp_master" | "modbus_tcp_slave" => "MB",
        "mqtt" | "mqtt_publish" | "mqtt_subscribe" => "MQ",
        "sparkplug_node" | "sparkplug_metric" | "sparkplug_command" => "SpB",
        "uart_read" => "RX",
        "uart_send" => "TX",
        "uart_control" => "UART",
        "zigbee_join" => "ZB+",
        "zigbee_on_off" => "0/1",
        "zigbee_sensor_probe" => "ZBS",
        _ => "",
    };
    if !text.is_empty() {
        return Text(text);
    }
    match kind {
        "not" => return Not,
        "rising_edge" => return Rising,
        "falling_edge" => return Falling,
        "pulse" => return Pulse,
        "generator" => return Square,
        "ds18b20" | "dht22" => return Thermo,
        "lcd" | "oled" | "menu" | "menu_item" => return Screen,
        "flash_store" => return Icon(icons::Icon::Save),
        "cycle_report" => return Icon(icons::Icon::Chart),
        "restart" => return Icon(icons::Icon::Refresh),
        "ntp" => return Icon(icons::Icon::Timer),
        "wifi" | "lora_e220" | "lora_centre" | "lora_point" => return Icon(icons::Icon::Wifi),
        "ethernet" => return Icon(icons::Icon::Link),
        "uart_config" => return Icon(icons::Icon::Settings),
        _ => {}
    }
    // The array blocks carry the type of the element in the kind (`array_get_int`).
    for (prefix, text) in [
        ("array_get", "[i]"),
        ("array_set", "→[i]"),
        ("array_fill", "[≡]"),
        ("array_copy", "[⇒]"),
        ("array_sum", "[Σ]"),
        ("array_min", "[↓]"),
        ("array_max", "[↑]"),
        ("array_find", "[?]"),
        ("array_shift", "[«]"),
        ("array_ring", "[○]"),
        ("array_stack", "[▤]"),
        ("struct_pack", "→{}"),
        ("struct_unpack", "{}→"),
    ] {
        if kind.starts_with(prefix) {
            return Text(text);
        }
    }
    if kind.starts_with("disp_") {
        return Screen;
    }
    if kind.starts_with("web_") {
        return Icon(icons::Icon::Globe);
    }
    by_group(group)
}

/// The glyph of a block without its own one: by its group.
fn by_group(group: &str) -> Glyph {
    use Glyph::*;
    match group {
        "Базовые элементы" => Text("&"),
        "Алгебра" | "Математика" => Text("f(x)"),
        "Сравнение" => Text("≶"),
        "Триггеры" => Text("RS"),
        "Таймеры" => Text("T"),
        "Счётчики" => Text("CT"),
        "Строки" => Text("abc"),
        "Преобразование типов" => Text("→"),
        "Операции с битами" | "Побитовые операции" => Text("bit"),
        "Масштабирование" => Text("scl"),
        "Переключатели" => Text("SW"),
        "Входы и выходы" => Text("IO"),
        "Датчики" => Thermo,
        "Дисплеи" | "Экран дисплея" => Screen,
        "Веб-интерфейс" | "Сеть" => Icon(icons::Icon::Globe),
        "Радио" => Icon(icons::Icon::Wifi),
        "UART" => Text("TX"),
        "Расширители" => Icon(icons::Icon::Cpu),
        "Массивы" => Text("[ ]"),
        "Структуры" => Text("{ }"),
        _ => Icon(icons::Icon::Library),
    }
}

/// The font of the symbols: Roboto Medium when it is installed, smaller for longer symbols.
fn font(painter: &Painter, chars: usize, side: f32) -> FontId {
    let size = side
        * match chars {
            0 | 1 => 0.62,
            2 => 0.5,
            3 => 0.4,
            _ => 0.33,
        };
    let medium = FontFamily::Name("medium".into());
    let has = painter.ctx().fonts(|f| f.families().contains(&medium));
    FontId::new(
        size,
        if has {
            medium
        } else {
            FontFamily::Proportional
        },
    )
}

/// Paints the icon of the block `kind` of `group` into `rect`: the box in `frame`, the symbol in
/// `color`.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    kind: &str,
    group: &str,
    frame: Color32,
    color: Color32,
) {
    let side = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), egui::vec2(side, side));
    let glyph = glyph(kind, group);
    if let Glyph::Icon(icon) = glyph {
        icons::paint(painter, r.shrink(side * 0.08), icon, color);
        return;
    }
    let boxed = r.shrink(side * 0.06);
    let width = (side / 16.0).max(1.0);
    painter.rect_stroke(
        boxed,
        side * 0.16,
        Stroke::new(width, frame),
        egui::StrokeKind::Inside,
    );
    // The symbols are drawn on a grid of 24 inside the box.
    let at = |x: f32, y: f32| Pos2::new(r.left() + x * side / 24.0, r.top() + y * side / 24.0);
    let line = |pts: &[(f32, f32)]| {
        painter.add(Shape::line(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            Stroke::new(width * 1.3, color),
        ));
    };
    match glyph {
        Glyph::Text(text) => {
            let galley = painter.layout_no_wrap(
                text.to_owned(),
                font(painter, text.chars().count(), side),
                color,
            );
            let pos = r.center() - galley.size() / 2.0;
            painter.galley(pos, galley, color);
        }
        Glyph::Not => {
            let galley = painter.layout_no_wrap("1".to_owned(), font(painter, 1, side), color);
            let pos = r.center() - galley.size() / 2.0 - egui::vec2(side * 0.05, 0.0);
            painter.galley(pos, galley, color);
            painter.circle(
                at(21.0, 12.0),
                side * 0.09,
                Color32::TRANSPARENT,
                Stroke::new(width, frame),
            );
        }
        Glyph::Rising => line(&[(5.0, 16.0), (11.0, 16.0), (11.0, 8.0), (19.0, 8.0)]),
        Glyph::Falling => line(&[(5.0, 8.0), (11.0, 8.0), (11.0, 16.0), (19.0, 16.0)]),
        Glyph::Pulse => line(&[
            (4.0, 16.0),
            (8.0, 16.0),
            (8.0, 8.0),
            (16.0, 8.0),
            (16.0, 16.0),
            (20.0, 16.0),
        ]),
        Glyph::Square => line(&[
            (4.0, 16.0),
            (4.0, 8.0),
            (8.0, 8.0),
            (8.0, 16.0),
            (12.0, 16.0),
            (12.0, 8.0),
            (16.0, 8.0),
            (16.0, 16.0),
            (20.0, 16.0),
            (20.0, 8.0),
        ]),
        Glyph::Thermo => {
            line(&[(10.5, 15.0), (10.5, 6.5)]);
            line(&[(13.5, 15.0), (13.5, 6.5)]);
            painter.circle_stroke(
                at(12.0, 6.5),
                side * 1.5 / 24.0,
                Stroke::new(width * 1.3, color),
            );
            painter.circle_filled(at(12.0, 17.0), side * 3.0 / 24.0, color);
        }
        Glyph::Screen => {
            painter.rect_stroke(
                Rect::from_min_max(at(6.0, 7.0), at(18.0, 15.0)),
                side * 0.04,
                Stroke::new(width * 1.3, color),
                egui::StrokeKind::Middle,
            );
            line(&[(10.0, 18.0), (14.0, 18.0)]);
            line(&[(12.0, 15.0), (12.0, 18.0)]);
        }
        Glyph::Icon(_) => {}
    }
}

/// The icon of a block as a widget of `side` points; the colours come from the theme.
pub fn show(ui: &mut Ui, kind: &str, group: &str, side: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let s = crate::md::style(ui);
        paint(ui.painter(), rect, kind, group, s.primary, s.on_surface);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every block of the library folder has an icon of its own, not the one of a group.
    #[test]
    fn every_library_block_has_its_own_icon() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library");
        let mut missing = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("library folder") {
            let entry = entry.expect("entry");
            if !entry.path().join("block.toml").is_file() {
                continue;
            }
            let kind = entry.file_name().to_string_lossy().into_owned();
            if glyph(&kind, "") == Glyph::Icon(icons::Icon::Library) {
                missing.push(kind);
            }
        }
        assert!(missing.is_empty(), "no icon: {missing:?}");
    }

    #[test]
    fn a_block_of_the_user_takes_the_icon_of_its_group() {
        assert_eq!(glyph("my_block", "Таймеры"), Glyph::Text("T"));
        assert_eq!(
            glyph("my_block", "что-то"),
            Glyph::Icon(icons::Icon::Library)
        );
    }

    #[test]
    fn every_glyph_paints() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for kind in [
                "and",
                "not",
                "rising_edge",
                "falling_edge",
                "pulse",
                "generator",
                "ds18b20",
                "lcd",
                "wifi",
                "uart_control",
                "zigbee_join",
                "zigbee_on_off",
                "timer_on",
                "my_block",
            ] {
                show(ui, kind, "", 22.0);
            }
        });
        out.textures_delta.clear();
        assert!(!out.shapes.is_empty());
    }
}
