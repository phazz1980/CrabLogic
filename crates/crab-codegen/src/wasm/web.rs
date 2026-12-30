//! Web interface in modules (`specs/wasm-io/web.md`): the master serves the page (`CRAB_WEB` in
//! `master.ino`); a module hands it the layout JSON and a table of its widgets once, then writes
//! the values to show and reads what the page set, through ops 17..22 of the `net` import.
//! The widgets of a sheet are numbered in execution order; the page reads them by that number.

use super::text::A;
use super::*;

/// Widgets the master holds, the layout it can keep (`g_webItems`, `g_webLayout`).
const MAX_WIDGETS: usize = 32;
const MAX_LAYOUT: usize = 32767;

/// What a widget looks like to the page and to the master's table.
struct Widget {
    /// Kind of the page (the block kind without `web_`; the text input is `textin`).
    kind: &'static str,
    unit: String,
    lo: f64,
    hi: f64,
    step: f64,
    dec: u8,
    /// Master table: 0 number, 1 text shown, 2 text input, 3 secret text input.
    table_kind: u8,
    /// The page may change the value.
    rw: bool,
    init: f64,
    /// Chart only: points kept by the master.
    points: u8,
}

fn json_text(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 32 => {}
            c => out.push(c),
        }
    }
}

impl Emitter<'_, '_> {
    /// A numeric parameter of a block that has it, 0 otherwise.
    fn web_num(&self, inst: &Instance, name: &str) -> f64 {
        if inst.lib.def.params.iter().any(|p| p.name == name) {
            self.named_param_f(inst, name).unwrap_or(0.0)
        } else {
            0.0
        }
    }

    /// The widgets of the sheet in execution order.
    /// The page host block is switched on (the `enabled` parameter).
    pub(super) fn web_enabled(&self, ui: &Instance) -> bool {
        self.web_num(ui, "enabled") != 0.0
    }

    /// The widgets of the page in the order of their layers (`layer`, stable for equal ones): the
    /// page draws them in this order, so a later one lies on top. The index of a widget in this
    /// list is its number in the layout, the table and `/ui/set`.
    fn web_widgets(&self) -> Vec<&Instance<'_>> {
        let program = self.program;
        let mut list: Vec<&Instance> = self
            .module
            .blocks
            .iter()
            .map(|&bi| &program.blocks[bi])
            .filter(|i| {
                i.block.kind.starts_with("web_")
                    && i.block.kind != "web_ui"
                    && i.block.tag.is_none()
            })
            .collect();
        list.sort_by_key(|i| self.web_num(i, "layer") as i32);
        list
    }

    fn web_widget(&self, inst: &Instance) -> Result<Widget, WasmError> {
        let kind = inst.block.kind.as_str();
        let mut w = Widget {
            kind: "",
            unit: String::new(),
            lo: 0.0,
            hi: 0.0,
            step: 0.0,
            dec: 0,
            table_kind: 0,
            rw: false,
            init: 0.0,
            points: 0,
        };
        let unit = self.text_param(inst, "unit");
        match kind {
            "web_button" => {
                w.kind = "button";
                w.rw = true;
            }
            "web_switch" => {
                w.kind = "switch";
                w.rw = self.web_num(inst, "can_write") != 0.0;
                w.init = self.web_num(inst, "initial");
            }
            "web_label" => w.kind = "label",
            "web_clock" => {
                w.kind = "clock";
                w.lo = self.web_num(inst, "seconds");
                w.hi = self.web_num(inst, "date");
            }
            "web_led" => w.kind = "led",
            "web_text" => {
                w.kind = "text";
                w.table_kind = 1;
            }
            "web_logger" => {
                w.kind = "logger";
                w.table_kind = 1;
            }
            "web_icon" => {
                w.kind = "icon";
                w.lo = self.web_num(inst, "icon");
            }
            "web_image" => {
                w.kind = "image";
                w.unit = self.text_param(inst, "url");
                w.lo = self.web_num(inst, "fit");
            }
            "web_shape" => {
                w.kind = "shape";
                w.lo = self.web_num(inst, "shape");
                w.hi = self.web_num(inst, "thickness");
            }
            "web_gauge" => {
                w.kind = "gauge";
                w.unit = unit;
                w.lo = self.web_num(inst, "min");
                w.hi = self.web_num(inst, "max");
                w.dec = self.web_num(inst, "decimals").clamp(0.0, 9.0) as u8;
            }
            "web_tank" => {
                w.kind = "tank";
                w.unit = unit;
                w.lo = self.web_num(inst, "min");
                w.hi = self.web_num(inst, "max");
                w.dec = self.web_num(inst, "decimals").clamp(0.0, 9.0) as u8;
            }
            "web_chart" => {
                w.kind = "chart";
                w.unit = unit;
                w.lo = self.web_num(inst, "min");
                w.hi = self.web_num(inst, "max");
                w.step = self.web_num(inst, "period").max(1.0);
                w.init = w.step;
                w.dec = 1;
                w.table_kind = 4;
                w.points = self.web_num(inst, "points").clamp(10.0, 120.0) as u8;
            }
            "web_value" => {
                w.kind = "value";
                w.unit = unit;
                w.dec = self.web_num(inst, "decimals").clamp(0.0, 9.0) as u8;
            }
            "web_slider" | "web_input" | "web_select" => {
                w.kind = match kind {
                    "web_slider" => "slider",
                    "web_select" => "select",
                    _ => "input",
                };
                w.unit = unit;
                w.rw = self.web_num(inst, "can_write") != 0.0;
                w.init = self.web_num(inst, "initial");
                w.lo = self.web_num(inst, "min");
                w.hi = self.web_num(inst, "max");
                w.step = self.web_num(inst, "step");
                w.dec = if self.web_num(inst, "integer") != 0.0 {
                    0
                } else {
                    self.web_num(inst, "decimals").clamp(0.0, 9.0) as u8
                };
            }
            "web_net" => {
                // The form is a text widget for the page; the master keeps the settings.
                w.kind = "net";
                w.table_kind = 1;
            }
            "web_text_input" => {
                w.kind = "textin";
                w.rw = true;
                let secret = self.web_num(inst, "secret") != 0.0;
                w.lo = secret as u8 as f64;
                w.table_kind = 2 + secret as u8;
            }
            _ => {
                return Err(self.unsupported(inst, "этот виджет пока не работает в модулях"));
            }
        }
        Ok(w)
    }

    /// Network interfaces the page is served on: the network blocks of the project
    /// (1 Wi-Fi, 2 Ethernet).
    fn web_mask(&self) -> i32 {
        let mut mask = 0;
        for inst in &self.program.blocks {
            let bit = match inst.block.kind.as_str() {
                "wifi" => 1,
                "ethernet" => 2,
                _ => continue,
            };
            mask |= bit;
        }
        mask
    }

    /// A colour param of the page: the browser puts it into styles and SVG attributes, so only
    /// `#abc`, `rgb(1,2,3)`, `red` shapes pass (no quotes, angle brackets, `url(`, `;`).
    fn web_colour(&self, inst: &Instance, name: &str) -> Result<String, WasmError> {
        let v = self.text_param(inst, name);
        let ok = v.len() <= 32
            && v.chars()
                .all(|c| c.is_ascii_alphanumeric() || "#(),.% -".contains(c))
            && !v.to_ascii_lowercase().contains("url");
        if ok {
            Ok(v)
        } else {
            Err(self.unsupported(
                inst,
                &format!("параметр «{name}»: недопустимый цвет (нужно вроде #ff0000, rgb(1,2,3) или red)"),
            ))
        }
    }

    /// Hands the master the layout, the table, the interfaces and the password (once, before the
    /// first block of the step runs).
    pub(super) fn web_setup(&mut self, ui: &Instance) -> Result<(), WasmError> {
        let ids: Vec<(String, String)> = self
            .web_widgets()
            .iter()
            .map(|i| (i.block.id.clone(), i.block.kind.clone()))
            .collect();
        let system = self.web_num(ui, "system") != 0.0;
        let password = self.text_param(ui, "password");
        // The «Система» page carries the network form of the board (after the widgets, page -1)
        // when there is no form widget. It changes the board's Wi-Fi, so only behind the password.
        let program = self.program;
        let wifi = program.blocks.iter().find(|i| i.block.kind == "wifi");
        let sys_net = system
            && !password.is_empty()
            && wifi.is_some()
            && !ids.iter().any(|(_, kind)| kind == "web_net");
        let count = ids.len() + sys_net as usize;
        if count > MAX_WIDGETS {
            return Err(self.unsupported(
                ui,
                &format!("на листе больше {MAX_WIDGETS} виджетов — столько держит мастер"),
            ));
        }
        let mut mask = self.web_mask();
        if mask == 0 {
            return Err(self.unsupported(
                ui,
                "нужен блок Wi-Fi или Ethernet с включённой веб-страницей",
            ));
        }
        if system {
            // Bit 4 of the interfaces: the master serves /ui/info.
            mask |= 4;
        }
        let mut layout = String::from("{\"t\":\"");
        json_text(&mut layout, &self.text_param(ui, "title"));
        layout.push_str("\",\"p\":\"");
        json_text(&mut layout, &self.text_param(ui, "pages"));
        layout.push_str("\",\"bg\":\"");
        json_text(&mut layout, &self.web_colour(ui, "bg")?);
        // Tiles under the widgets are off by default: the page shows them on its background.
        let tiles = if self.web_num(ui, "tiles") != 0.0 {
            ",\"tl\":1"
        } else {
            ""
        };
        layout.push_str(&format!("\",\"y\":{}{tiles},\"i\":[", system as u8));
        let mut table = Vec::new();
        let mut texts: Vec<(usize, String)> = Vec::new();
        let widgets: Vec<&Instance> = self.web_widgets();
        for (n, inst) in widgets.iter().enumerate() {
            let w = self.web_widget(inst)?;
            if n > 0 {
                layout.push(',');
            }
            layout.push_str(&format!("{{\"k\":\"{}\",\"id\":\"", w.kind));
            json_text(&mut layout, &inst.block.id);
            layout.push_str("\",\"l\":\"");
            json_text(&mut layout, &self.text_param(inst, "caption"));
            layout.push_str("\",\"u\":\"");
            json_text(&mut layout, &w.unit);
            if w.kind == "select" {
                layout.push_str("\",\"options\":\"");
                json_text(&mut layout, &self.text_param(inst, "options"));
            }
            layout.push_str(&format!(
                "\",\"c\":{},\"r\":{},\"w\":{},\"h\":{},\"g\":{},\"d\":{},\"a\":{:.3},\"b\":{:.3},\"s\":{:.3},\"o\":\"",
                self.web_num(inst, "col") as i32,
                self.web_num(inst, "row") as i32,
                self.web_num(inst, "w") as i32,
                self.web_num(inst, "h") as i32,
                self.web_num(inst, "page") as i32,
                w.dec,
                w.lo,
                w.hi,
                w.step,
            ));
            json_text(&mut layout, &self.web_colour(inst, "color")?);
            layout.push_str("\",\"q\":\"");
            json_text(&mut layout, &self.web_colour(inst, "back")?);
            layout.push('"');
            // Text alignment of values and labels: 1 centre, 2 right; left is left out.
            let align = self.web_num(inst, "align") as i32;
            if (1..=2).contains(&align) {
                layout.push_str(&format!(",\"j\":{align}"));
            }
            layout.push('}');
            table.extend_from_slice(&[w.table_kind, w.rw as u8, w.dec, w.points]);
            for x in [w.lo, w.hi, w.init] {
                table.extend_from_slice(&(x as f32).to_le_bytes());
            }
            if w.table_kind >= 2 {
                let initial = self.text_param(inst, "initial");
                if !initial.is_empty() {
                    texts.push((n, initial));
                }
            }
        }
        if sys_net {
            if !widgets.is_empty() {
                layout.push(',');
            }
            layout.push_str(concat!(
                r#"{"k":"net","l":"Сеть","u":"","c":1,"r":1,"w":24,"h":1,"g":-1,"#,
                r#""d":0,"a":0,"b":0,"s":0,"o":"","q":""}"#
            ));
            table.extend_from_slice(&[1, 0, 0, 0]);
            table.extend_from_slice(&[0; 12]);
        }
        layout.push_str("]}");
        let chart_series = widgets.iter().any(|inst| {
            inst.block.kind == "web_chart" && !self.text_param(inst, "series_owner").is_empty()
        });
        if let Some(raw_dash) = &self.program.project.dashboard {
            if let Ok(mut dash_val) = serde_json::from_str::<serde_json::Value>(raw_dash) {
                let id_to_idx: std::collections::HashMap<&str, usize> = widgets
                    .iter()
                    .enumerate()
                    .map(|(idx, inst)| (inst.block.id.as_str(), idx))
                    .collect();
                // Every chart slot has an independently typed tag. Only the
                // primary is a visible panel widget; other registered chart
                // slots are referenced by its bind keys and tag slot indices.
                let mut chart_tags = std::collections::BTreeMap::new();
                let mut chart_binds = std::collections::BTreeMap::new();
                for (idx, inst) in widgets.iter().enumerate() {
                    if inst.block.kind != "web_chart" {
                        continue;
                    }
                    let owner = self.text_param(inst, "series_owner");
                    let (root, key) = if owner.is_empty() {
                        (inst.block.id.clone(), "value".to_owned())
                    } else {
                        let parent = id_to_idx.get(owner.as_str()).and_then(|i| widgets.get(*i));
                        if !parent.is_some_and(|p| {
                            p.block.kind == "web_chart"
                                && self.text_param(p, "series_owner").is_empty()
                        }) {
                            return Err(
                                self.unsupported(inst, "у ряда графика отсутствует основной тег")
                            );
                        }
                        let n = self.web_num(inst, "series_index") as u32;
                        if n < 2 {
                            return Err(self.unsupported(inst, "некорректный номер ряда графика"));
                        }
                        (owner, format!("value{n}"))
                    };
                    let bind: &mut serde_json::Map<String, serde_json::Value> =
                        chart_binds.entry(root).or_default();
                    if bind.insert(key, serde_json::json!(inst.block.id)).is_some() {
                        return Err(self.unsupported(inst, "повторный номер ряда графика"));
                    }
                    let signal = self.web_num(inst, "signal") as i32;
                    let integer =
                        signal == 2 || (signal == 0 && self.web_num(inst, "integer") != 0.0);
                    chart_tags.insert(
                        inst.block.id.clone(),
                        (
                            idx,
                            signal == 3,
                            integer,
                            self.web_num(inst, "period").max(1.0),
                        ),
                    );
                }
                let schema_backed_old_tags: std::collections::HashSet<String> = dash_val
                    .get("tags")
                    .and_then(|v| v.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|tag| {
                        tag.get("_crabId").and_then(|v| v.as_str())?;
                        tag.get("name").and_then(|v| v.as_str()).map(str::to_owned)
                    })
                    .collect();
                let mut chart_seen = std::collections::HashSet::new();
                if let Some(arr) = dash_val.get_mut("widgets").and_then(|v| v.as_array_mut()) {
                    for item in arr {
                        if let Some(obj) = item.as_object_mut() {
                            if let Some(id) =
                                obj.get("id").and_then(|v| v.as_str()).map(str::to_owned)
                            {
                                if let Some(&idx) = id_to_idx.get(id.as_str()) {
                                    obj.insert("i".to_owned(), serde_json::json!(idx));
                                    let inst = widgets[idx];
                                    if inst.block.kind == "web_chart" {
                                        if let Some(bind) = chart_binds.get(&id) {
                                            // Do not silently drop old dashboard-only lines that
                                            // have no corresponding schema tag. Saving them again
                                            // in the designer materializes the missing blocks.
                                            if let Some(old) =
                                                obj.get("bind").and_then(|b| b.as_object())
                                            {
                                                for (key, val) in old {
                                                    if key != "value"
                                                        && key.starts_with("value")
                                                        && val.as_str().is_some_and(|n| {
                                                            !n.is_empty()
                                                                && !schema_backed_old_tags
                                                                    .contains(n)
                                                        })
                                                        && !bind.contains_key(key)
                                                    {
                                                        return Err(self.unsupported(inst, "откройте веб-конструктор и сохраните график, чтобы создать недостающие теги"));
                                                    }
                                                }
                                            }
                                            obj.insert(
                                                "bind".into(),
                                                serde_json::Value::Object(bind.clone()),
                                            );
                                            chart_seen.insert(id.clone());
                                        }
                                    } else if matches!(
                                        inst.block.kind.as_str(),
                                        "web_input" | "web_select"
                                    ) {
                                        // Dashboard presentation may predate a schema-port edit.
                                        let integer = self.web_num(inst, "integer") != 0.0;
                                        if let Some(props) = obj
                                            .entry("props".to_owned())
                                            .or_insert_with(|| serde_json::json!({}))
                                            .as_object_mut()
                                        {
                                            props.insert("integer".to_owned(), integer.into());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if chart_series
                    && chart_binds
                        .iter()
                        .any(|(id, bind)| bind.len() > 1 && !chart_seen.contains(id))
                {
                    return Err(self.unsupported(ui, "сохраните график в веб-конструкторе"));
                }
                if let Some(obj) = dash_val.as_object_mut() {
                    if let Some(tags) = obj
                        .entry("tags".to_owned())
                        .or_insert_with(|| serde_json::json!([]))
                        .as_array_mut()
                    {
                        // Index comes from the registered ABI table only, never from project JSON.
                        let mut seen = std::collections::HashSet::new();
                        for tag in tags.iter_mut() {
                            if let Some(t) = tag.as_object_mut() {
                                t.remove("i");
                                if let Some(name) =
                                    t.get("name").and_then(|v| v.as_str()).map(str::to_owned)
                                {
                                    if let Some(&(idx, boolean, integer, period)) =
                                        chart_tags.get(&name)
                                    {
                                        t.insert("i".into(), serde_json::json!(idx));
                                        t.insert("s".into(), serde_json::json!(period));
                                        t.insert(
                                            "type".into(),
                                            serde_json::json!(if boolean {
                                                "bool"
                                            } else {
                                                "number"
                                            }),
                                        );
                                        t.remove("cType");
                                        if !boolean {
                                            t.insert(
                                                "cType".into(),
                                                serde_json::json!(if integer {
                                                    "int"
                                                } else {
                                                    "float"
                                                }),
                                            );
                                        }
                                        seen.insert(name);
                                    }
                                }
                            }
                        }
                        for (name, &(idx, boolean, integer, period)) in &chart_tags {
                            if !seen.contains(name) {
                                let mut t = serde_json::json!({"name": name, "i": idx, "s": period, "type": if boolean { "bool" } else { "number" }, "writable": false});
                                if !boolean {
                                    t["cType"] =
                                        serde_json::json!(if integer { "int" } else { "float" });
                                }
                                tags.push(t);
                            }
                        }
                    }
                    if sys_net {
                        obj.insert("sysNet".to_owned(), serde_json::json!(widgets.len()));
                    }
                }
                if let Ok(compact) = serde_json::to_string(&dash_val) {
                    layout = compact;
                }
            } else if chart_series {
                return Err(self.unsupported(ui, "нужна корректная сохранённая веб-панель"));
            }
        } else if chart_series {
            return Err(self.unsupported(ui, "сохраните график в веб-конструкторе"));
        }
        if layout.len() > MAX_LAYOUT {
            return Err(self.unsupported(
                ui,
                &format!(
                    "раскладка страницы {} байт — больше {MAX_LAYOUT}",
                    layout.len()
                ),
            ));
        }
        let nets: Vec<usize> = widgets
            .iter()
            .enumerate()
            .filter(|(_, i)| i.block.kind == "web_net")
            .map(|(n, _)| n)
            .collect();
        if nets.len() > 1 {
            return Err(self.unsupported(
                widgets[nets[1]],
                "форма сети на странице может быть только одна",
            ));
        }
        let mut net_init: Option<(String, i32)> = None;
        if let Some(&n) = nets.first() {
            let inst = widgets[n];
            let text = |name: &str| self.text_param(inst, name).replace('\n', " ");
            let lines = [
                text("init_ssid"),
                text("init_password"),
                ((self.web_num(inst, "init_dhcp") != 0.0) as u8).to_string(),
                text("init_ip"),
                text("init_gateway"),
                text("init_subnet"),
                text("init_ap_ssid"),
                text("init_ap_password"),
                (self.web_num(inst, "init_mode") as i32).to_string(),
                (self.web_num(inst, "init_ap_delay") as i32).to_string(),
            ];
            net_init = Some((lines.join("\n"), n as i32));
        } else if let Some(wifi) = wifi.filter(|_| sys_net) {
            // The form starts from the Wi-Fi block; its mode «set by the input» starts as a client.
            let text = |name: &str| self.text_param(wifi, name).replace('\n', " ");
            let mode = self.web_num(wifi, "wifi_mode") as i32;
            let lines = [
                text("ssid"),
                text("password"),
                ((self.web_num(wifi, "dhcp") != 0.0) as u8).to_string(),
                text("ip"),
                text("gateway"),
                text("subnet"),
                text("ap_ssid"),
                text("ap_password"),
                if mode <= 2 { mode } else { 0 }.to_string(),
                "30".to_owned(),
            ];
            net_init = Some((lines.join("\n"), widgets.len() as i32));
        }
        let tag_names: String = widgets
            .iter()
            .map(|i| i.block.id.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let mqtt_base: Option<String> = program
            .blocks
            .iter()
            .find(|i| {
                i.block.kind == "mqtt" && program.project.config.run.mqtt_enabled != Some(false)
            })
            .map(|mqtt_inst| {
                let raw_prefix = self.text_param(ui, "mqtt_prefix");
                let prefix = raw_prefix.trim().trim_matches('/');
                let prefix = if prefix.is_empty() {
                    "flprog/webui"
                } else {
                    prefix
                };
                let raw_id = self.text_param(ui, "mqtt_device_id");
                let mut dev_id = raw_id.trim();
                let fallback_id;
                if dev_id.is_empty() {
                    fallback_id = self.text_param(mqtt_inst, "client_id");
                    dev_id = fallback_id.trim();
                }
                if dev_id.is_empty() {
                    dev_id = "esp_webui_1";
                }
                format!("{prefix}/{dev_id}")
            });
        if chart_series {
            self.extras.insert("web_chart_series");
        }
        let done = self.state_i();
        self.op(I::GlobalGet(done));
        self.op(I::I32Eqz);
        self.op(I::If(BlockType::Empty));
        let s = self.const_str(layout.as_bytes());
        self.net_call4(17, [A::C(1), s.ptr(), s.len(), A::C(0)]);
        self.op(I::Drop);
        if count > 0 {
            let t = self.const_str(&table);
            self.net_call4(17, [A::C(2), t.ptr(), A::C(count as i32), A::C(0)]);
            self.op(I::Drop);
        }
        if let Some((payload, n)) = net_init {
            let t = self.const_str(payload.as_bytes());
            self.net_call4(17, [A::C(5), t.ptr(), t.len(), A::C(n)]);
            self.op(I::Drop);
        }
        self.net_call4(17, [A::C(3), A::C(mask), A::C(0), A::C(0)]);
        self.op(I::Drop);
        if !password.is_empty() {
            let s = self.const_str(password.as_bytes());
            self.net_call4(17, [A::C(4), s.ptr(), s.len(), A::C(0)]);
            self.op(I::Drop);
        }
        for (n, text) in texts {
            let s = self.const_str(text.as_bytes());
            self.net_call4(20, [A::C(n as i32), s.ptr(), s.len(), A::C(0)]);
            self.op(I::Drop);
        }
        if !tag_names.is_empty() {
            let s = self.const_str(tag_names.as_bytes());
            self.net_call4(17, [A::C(7), s.ptr(), s.len(), A::C(0)]);
            self.op(I::Drop);
        }
        if let Some(base) = mqtt_base {
            let s = self.const_str(base.as_bytes());
            self.net_call4(17, [A::C(6), s.ptr(), s.len(), A::C(0)]);
            self.op(I::Drop);
        }
        self.net_call4(17, [A::C(63), A::C(0), A::C(0), A::C(0)]);
        self.op(I::Drop);
        self.c_i(1);
        self.op(I::GlobalSet(done));
        self.op(I::End);
        Ok(())
    }

    /// A linked input `in` of a control is written into the widget every scan, so the page
    /// shows it and the output repeats it.
    /// Writes the linked input `in` into the widget. With `on_change` only when the input
    /// differs from the last step (and on the first step), so a value set on the page stays
    /// until the input changes; otherwise every step, and the input always wins.
    /// An unlinked optional input reads zero: it must not drive the control.
    fn web_driven(inst: &Instance) -> bool {
        inst.inputs.get("in").is_some_and(|i| {
            !matches!(i.source, crate::program::Source::Default(_))
                || inst.block.consts.contains_key("in")
        })
    }

    /// Flips the switch on every rising edge of its input.
    fn web_toggle(&mut self, inst: &Instance, idx: i32) {
        if !Self::web_driven(inst) {
            return;
        }
        // True at start: an input already high at power-on is not a pulse.
        let last = self.global(Ty::I, &ParamValue::Bool(true));
        self.input_as(inst, 0, Ty::I);
        self.op(I::GlobalGet(last));
        self.op(I::I32Eqz);
        self.op(I::I32And);
        self.op(I::If(BlockType::Empty));
        let x = self.tmp_f();
        self.net_call4(21, [A::C(idx), A::C(0), A::C(0), A::C(0)]);
        self.op(I::F32ReinterpretI32);
        self.c_f(0.0);
        self.op(I::F32Eq);
        self.op(I::F32ConvertI32U);
        self.op(I::LocalSet(x));
        self.net_call4(19, [A::C(idx), A::F(x), A::C(0), A::C(0)]);
        self.op(I::Drop);
        self.op(I::End);
        self.input_as(inst, 0, Ty::I);
        self.op(I::GlobalSet(last));
    }

    fn web_hold(&mut self, inst: &Instance, idx: i32, on_change: bool) {
        if !Self::web_driven(inst) {
            return;
        }
        let x = self.tmp_f();
        self.input_as(inst, 0, Ty::F);
        self.op(I::LocalSet(x));
        if on_change {
            // NaN at start: differs from any value, so the first step writes.
            let last = self.global(Ty::F, &ParamValue::Float(f64::NAN));
            self.op(I::LocalGet(x));
            self.op(I::GlobalGet(last));
            self.op(I::F32Ne);
            self.op(I::If(BlockType::Empty));
            self.op(I::LocalGet(x));
            self.op(I::GlobalSet(last));
        }
        self.net_call4(19, [A::C(idx), A::F(x), A::C(0), A::C(0)]);
        self.op(I::Drop);
        if on_change {
            self.op(I::End);
        }
    }

    pub(super) fn web_block(&mut self, inst: &Instance) -> Result<bool, WasmError> {
        let kind = inst.block.kind.as_str();
        if !kind.starts_with("web_") {
            return Ok(false);
        }
        if kind == "web_ui" {
            // Set up before the first block, see `step_body`.
            return Ok(true);
        }
        let program = self.program;
        let ui = self
            .module
            .blocks
            .iter()
            .map(|&bi| &program.blocks[bi])
            .find(|i| i.block.kind == "web_ui");
        // A switched-off page keeps its widgets in the project but builds nothing.
        if ui.is_some_and(|ui| !self.web_enabled(ui)) {
            return Ok(true);
        }
        if ui.is_none() {
            return Err(self.unsupported(inst, "нужен блок «Веб-интерфейс» на этом же листе"));
        }
        // An image of a widget on the sheet works with the widget itself.
        let widget = inst.block.tag.as_deref().unwrap_or(&inst.block.id);
        let idx = self
            .web_widgets()
            .iter()
            .position(|i| i.block.id == widget)
            .unwrap_or(0) as i32;
        // Fails for a widget the master cannot show yet.
        self.web_widget(inst)?;
        // A service definition or an unconnected image must never overwrite an actual writer
        // with the compiler-generated default zero.
        if crab_core::widget_blocks::is_web_sink(kind)
            && !self
                .program
                .project
                .logic
                .widget_input_driven(inst.block, &inst.lib.def)
        {
            return Ok(true);
        }
        match kind {
            "web_led" | "web_icon" | "web_gauge" | "web_tank" | "web_value" | "web_chart" => {
                let x = self.tmp_f();
                // The chart has mutually exclusive float and integer ports. The master
                // still accepts graph values as f32 over the existing ABI.
                let input = if kind == "web_chart" && inst.inputs.contains_key("in_b") {
                    2
                } else {
                    usize::from(kind == "web_chart" && inst.inputs.contains_key("in_i"))
                };
                self.input_as(inst, input, Ty::F);
                self.op(I::LocalSet(x));
                self.net_call4(19, [A::C(idx), A::F(x), A::C(0), A::C(0)]);
                self.op(I::Drop);
            }
            "web_text" | "web_logger" => {
                let s = self.str_in(inst, "in")?;
                self.net_call4(20, [A::C(idx), s.ptr(), s.len(), A::C(0)]);
                self.op(I::Drop);
            }
            "web_button" | "web_switch" => {
                // A writable switch takes its input as pulses; a read-only one shows its level.
                if kind == "web_switch" && inst.outputs.contains_key("out") {
                    self.web_toggle(inst, idx);
                } else {
                    // A steady input must not overwrite a press or release before op 21.
                    self.web_hold(inst, idx, kind == "web_button");
                }
                self.net_call4(21, [A::C(idx), A::C(0), A::C(0), A::C(0)]);
                self.op(I::F32ReinterpretI32);
                self.c_f(0.0);
                self.op(I::F32Ne);
                self.set_named(inst, "out", Ty::I);
            }
            "web_slider" | "web_input" | "web_select" => {
                self.web_hold(inst, idx, true);
                let x = self.tmp_f();
                self.net_call4(21, [A::C(idx), A::C(0), A::C(0), A::C(0)]);
                self.op(I::F32ReinterpretI32);
                self.op(I::LocalSet(x));
                if inst.outputs.contains_key("out") {
                    self.op(I::LocalGet(x));
                    self.set_named(inst, "out", Ty::F);
                }
                if inst.outputs.contains_key("out_i") {
                    self.op(I::LocalGet(x));
                    self.op(I::F32Nearest);
                    self.op(I::I32TruncSatF32S);
                    self.set_named(inst, "out_i", Ty::I);
                }
            }
            "web_net" => {
                // Fields of the form as text: ssid, password, ip, gateway, subnet.
                for (name, field) in [
                    ("ssid", 0),
                    ("password", 1),
                    ("ip", 3),
                    ("gateway", 4),
                    ("subnet", 5),
                ] {
                    if let Some(buf) = self.out_buf(inst, name) {
                        self.net_call4(23, [A::C(field), buf.ptr(), buf.cap(), A::C(0)]);
                        self.op(I::GlobalSet(buf.len));
                    }
                }
                for (name, field) in [("dhcp", 11), ("mode", 12), ("changed", 10)] {
                    if inst.outputs.contains_key(name) {
                        self.net_call4(23, [A::C(field), A::C(0), A::C(0), A::C(0)]);
                        self.set_named(inst, name, Ty::I);
                    }
                }
            }
            "web_text_input" => {
                // The page may write while `write` is on; without a link it always may.
                if inst.inputs.contains_key("write") {
                    let on = self.tmp_i();
                    self.flag(inst, 0);
                    self.op(I::LocalSet(on));
                    self.net_call4(24, [A::C(idx), A::L(on), A::C(0), A::C(0)]);
                    self.op(I::Drop);
                }
                if Self::web_driven(inst) {
                    let s = self.str_in(inst, "in")?;
                    let ptr = self.tmp_i();
                    let len = self.tmp_i();
                    let i = self.tmp_i();
                    let h = self.tmp_i();
                    self.push_arg(s.ptr());
                    self.op(I::LocalSet(ptr));
                    self.push_arg(s.len());
                    self.op(I::LocalSet(len));
                    // FNV-1a hash of the input string so page edits survive until `in` changes.
                    self.c_i(-2128831035i32);
                    self.op(I::LocalSet(h));
                    self.c_i(0);
                    self.op(I::LocalSet(i));
                    self.op(I::Block(BlockType::Empty));
                    self.op(I::Loop(BlockType::Empty));
                    self.op(I::LocalGet(i));
                    self.op(I::LocalGet(len));
                    self.op(I::I32GeU);
                    self.op(I::BrIf(1));
                    self.op(I::LocalGet(h));
                    self.op(I::LocalGet(ptr));
                    self.op(I::LocalGet(i));
                    self.op(I::I32Add);
                    self.op(I::I32Load8U(Self::mem_arg(0, 0)));
                    self.op(I::I32Xor);
                    self.c_i(16777619);
                    self.op(I::I32Mul);
                    self.op(I::LocalSet(h));
                    self.op(I::LocalGet(i));
                    self.c_i(1);
                    self.op(I::I32Add);
                    self.op(I::LocalSet(i));
                    self.op(I::Br(0));
                    self.op(I::End);
                    self.op(I::End);
                    let inited = self.state_i();
                    let last_h = self.state_i();
                    self.op(I::GlobalGet(inited));
                    self.op(I::I32Eqz);
                    self.op(I::LocalGet(h));
                    self.op(I::GlobalGet(last_h));
                    self.op(I::I32Ne);
                    self.op(I::I32Or);
                    self.op(I::If(BlockType::Empty));
                    self.c_i(1);
                    self.op(I::GlobalSet(inited));
                    self.op(I::LocalGet(h));
                    self.op(I::GlobalSet(last_h));
                    self.net_call4(20, [A::C(idx), A::L(ptr), A::L(len), A::C(0)]);
                    self.op(I::Drop);
                    self.op(I::End);
                }
                if let Some(buf) = self.out_buf(inst, "out") {
                    self.net_call4(22, [A::C(idx), buf.ptr(), buf.cap(), A::C(0)]);
                    self.op(I::GlobalSet(buf.len));
                }
            }
            _ => {}
        }
        Ok(true)
    }
}
