//! Local browser access is limited to the active serial session's web widgets.
use super::{
    json_of, value_of, AppHandle, Chosen, Command, DebugSlot, Json, Live, Manager, Output, Value,
};
use crab_core::{Block, Logic, ParamValue};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
// The browser outlives a debug run. Only retain its grant for the same target.
#[derive(PartialEq)]
pub(super) struct Identity(String, std::path::PathBuf, [u8; 8]);

#[derive(Default)]
pub(super) struct Access {
    identity: Option<Identity>,
    key: Option<String>,
}

impl Access {
    pub(super) fn bind(&mut self, identity: Option<Identity>) {
        if identity.is_none() || self.identity != identity {
            self.key = None;
        }
        self.identity = identity;
    }
}

pub(super) struct UsbPanel {
    port: String,
    widgets: BTreeMap<String, Binding>,
}

struct Binding {
    outputs: Vec<usize>,
    constant: Json,
    inverted: bool,
    control: Option<Control>,
}

enum Control {
    Bool,
    Number(f64, f64),
    Select(Vec<f64>),
}

impl Control {
    fn for_block(b: &Block) -> Option<Self> {
        if matches!(b.params.get("can_write"), Some(ParamValue::Bool(false))) {
            return None;
        }
        let number = |name: &str, default| match b.params.get(name) {
            Some(ParamValue::Float(n)) => *n,
            Some(ParamValue::Int(n)) => *n as f64,
            _ => default,
        };
        match b.kind.as_str() {
            "web_button" | "web_switch" => Some(Self::Bool),
            "web_slider" | "web_input" => Some(Self::Number(
                number("min", 0.0),
                number("max", if b.kind == "web_slider" { 100.0 } else { 0.0 }),
            )),
            "web_select" => {
                let codes = match b.params.get("options") {
                    Some(ParamValue::Text(s)) => s
                        .split(';')
                        .filter_map(|s| s.split_once('=')?.0.trim().parse().ok())
                        .collect(),
                    _ => vec![0.0, 1.0, 2.0],
                };
                Some(Self::Select(codes))
            }
            _ => None,
        }
    }

    fn accepts(&self, value: &Json) -> bool {
        if matches!(self, Self::Bool) {
            return value.is_boolean();
        }
        let Some(n) = value.as_f64().filter(|n| (*n as f32).is_finite()) else {
            return false;
        };
        match self {
            Self::Number(lo, hi) => lo == hi || (*lo..=*hi).contains(&n),
            Self::Select(codes) => codes.contains(&n),
            Self::Bool => false,
        }
    }
}

impl UsbPanel {
    pub(super) fn identity(&self, project: &super::Project) -> Option<Identity> {
        Some(Identity(
            self.port.clone(),
            project.path.clone(),
            project.content_hash().ok()?,
        ))
    }

    pub(super) fn new(
        chosen: &Chosen,
        logic: &Logic,
        outputs: &[Output],
        placed: impl Fn(&str) -> bool,
    ) -> Option<Self> {
        let Chosen::Serial(port) = chosen else {
            return None;
        };
        let find = |key: &str| outputs.iter().position(|o| o.key == key);
        let mut widgets = BTreeMap::new();
        for b in logic
            .blocks
            .iter()
            .filter(|b| b.tag.is_none() && b.kind.starts_with("web_"))
        {
            if matches!(b.kind.as_str(), "web_ui" | "web_net" | "web_text_input") {
                continue;
            }
            let control = Control::for_block(b);
            // Each card on the schematic owns a distinct debug slot. Prefer
            // those slots to the unplaced widget stored in the project tree.
            let mut targets = Vec::new();
            if control.is_some() {
                let output =
                    |id: &str| find(&format!("{id}.out")).or_else(|| find(&format!("{id}.out_i")));
                for id in logic.tag_copies(&b.id) {
                    if logic.block(id).is_some_and(|copy| copy.kind == b.kind) {
                        targets.extend(output(id));
                    }
                }
                if targets.is_empty()
                    || placed(&b.id)
                    || !b.bound.is_empty()
                    || logic.links.iter().any(|link| link.from.block == b.id)
                {
                    targets.extend(output(&b.id));
                }
            }
            let binding = if !targets.is_empty() {
                Binding {
                    outputs: targets,
                    constant: Json::Null,
                    inverted: false,
                    control,
                }
            } else {
                // Display-only widgets consume the signal connected to their input.
                let port = if b.kind == "web_chart" {
                    match b.params.get("signal") {
                        Some(ParamValue::Int(1)) => "in",
                        Some(ParamValue::Int(2)) => "in_i",
                        Some(ParamValue::Int(3)) => "in_b",
                        _ if matches!(b.params.get("integer"), Some(ParamValue::Bool(true))) => {
                            "in_i"
                        }
                        _ => "in",
                    }
                } else {
                    "in"
                };
                let link = logic
                    .links
                    .iter()
                    .find(|l| l.to.port == port && logic.tag_of(&l.to.block) == b.id);
                let source = link.and_then(|l| logic.block(&l.from.block));
                let input = link
                    .and_then(|l| logic.block(&l.to.block))
                    .or_else(|| {
                        // A placed chart copy may be supplied by a constant or bound variable.
                        (b.kind == "web_chart")
                            .then(|| {
                                logic.blocks.iter().find(|card| {
                                    logic.tag_of(&card.id) == b.id
                                        && (card.consts.contains_key(port)
                                            || card.bound.contains_key(port))
                                })
                            })
                            .flatten()
                    })
                    .unwrap_or(b);
                let inverted = input.inverted_inputs.contains(port)
                    ^ link
                        .zip(source)
                        .is_some_and(|(l, s)| s.inverted.contains(&l.from.port));
                Binding {
                    outputs: link
                        .and_then(|l| find(&l.from.to_string()))
                        .or_else(|| {
                            input
                                .bound
                                .get(port)
                                .and_then(|name| find(&format!("var:{name}")))
                        })
                        .into_iter()
                        .collect(),
                    constant: json!(input.consts.get(port)),
                    inverted,
                    control: None,
                }
            };
            widgets.insert(b.id.clone(), binding);
        }
        Some(Self {
            port: port.clone(),
            widgets,
        })
    }

    fn values(&self, outputs: &[Output], live: &Live) -> Json {
        let mut values = BTreeMap::new();
        let mut writable = Vec::new();
        for (id, binding) in &self.widgets {
            let mut v = match binding.outputs.first().map(|&i| &outputs[i]) {
                None => binding.constant.clone(),
                Some(o) => match o.text {
                    Some(i) => json!(live.texts.get(i).and_then(Option::as_ref)),
                    None => live
                        .values
                        .get(o.index)
                        .copied()
                        .flatten()
                        .map_or(Json::Null, json_of),
                },
            };
            if binding.inverted && v.is_boolean() {
                v = json!(v == false);
            }
            if binding.control.is_some() && !v.is_null() {
                writable.push(id);
            }
            values.insert(id, v);
        }
        json!({"port": self.port, "values": values, "writable": writable})
    }

    fn commands(
        &self,
        outputs: &[Output],
        live: &Live,
        write: Write,
    ) -> Result<Vec<Command>, String> {
        let binding = self.widgets.get(&write.widget).ok_or("Виджет не найден")?;
        if !binding
            .control
            .as_ref()
            .is_some_and(|c| c.accepts(&write.value))
        {
            return Err("Запись запрещена или значение вне диапазона".into());
        }
        binding
            .outputs
            .iter()
            .map(|&i| {
                let o = &outputs[i];
                if o.text.is_some() || live.values.get(o.index).copied().flatten().is_none() {
                    return Err("Нет данных от платы".into());
                }
                let value = value_of(o.ty, &write.value)?;
                if let Value::Int(n) = value {
                    if write.value.as_f64() != Some(f64::from(n)) {
                        return Err("Нужно целое число".into());
                    }
                }
                Ok(Command::PanelForce {
                    epoch: live.tune_epoch,
                    index: o.index,
                    value,
                })
            })
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Write {
    session: String,
    widget: String,
    value: Json,
}

fn online(l: &Live) -> bool {
    l.connected && l.schema_matches == Some(true) && !l.needs_password && l.master_safe.is_none()
}

pub(crate) fn open(app: &AppHandle) -> Result<Option<String>, String> {
    let slot = app.state::<DebugSlot>();
    let guard = slot.0.lock().unwrap_or_else(|e| e.into_inner());
    let Some(run) = guard.as_ref() else {
        return Ok(None);
    };
    if run.web_panel.is_none() {
        return Ok(None);
    }
    if !run.session.read_live(online) {
        return Err("Нет связи с USB-платой текущего проекта".into());
    }
    let mut access = slot.1.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(key) = &access.key {
        return Ok(Some(key.clone()));
    }
    let mut bytes = [0; 24];
    getrandom::getrandom(&mut bytes).map_err(|_| "Не удалось создать ключ панели")?;
    let key = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    access.key = Some(key.clone());
    Ok(Some(key))
}

pub(crate) fn request(app: &AppHandle, key: &str, write: Option<Write>) -> Result<Json, String> {
    super::with_running(app, |run| {
        let panel = run.web_panel.as_ref().ok_or("Нет USB-отладки")?;
        let slot = app.state::<DebugSlot>();
        if slot
            .1
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .key
            .as_deref()
            != Some(key)
        {
            return Err("Откройте панель заново из редактора".into());
        }
        // A live authorized USB preview is another observer. Its tags
        // stay available while the browser polls, even in sparse mode.
        let mut observation = super::Observation {
            numbers: Vec::new(),
            texts: Vec::new(),
        };
        for binding in panel.widgets.values() {
            for &i in &binding.outputs {
                let port = &run.outputs[i];
                if let Some(text) = port.text {
                    observation.texts.push(text);
                } else {
                    observation.numbers.push(port.index);
                }
            }
        }
        run.capture.lock().unwrap_or_else(|e| e.into_inner()).panel = Some((
            super::Instant::now() + super::Duration::from_secs(3),
            observation,
        ));
        run.session.read_live(|l| {
            if !online(l) {
                return Err("Нет связи с USB-платой".into());
            }
            let session = format!("{}:{}", run.tune_id, l.tune_epoch);
            if let Some(write) = write {
                if write.session != session {
                    return Err("Сеанс отладки изменился".into());
                }
                for command in panel.commands(&run.outputs, l, write)? {
                    run.session.send(command);
                }
                Ok(json!({"ok":true}))
            } else {
                let mut frame = panel.values(&run.outputs, l);
                frame["session"] = Json::String(session);
                Ok(frame)
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crab_core::SignalType;

    #[test]
    fn only_same_usb_target_keeps_browser_key() {
        let target = |port: &str, hash| Some(Identity(port.into(), "test.crab".into(), [hash; 8]));
        for next in [None, target("COM5", 1), target("COM4", 2)] {
            let mut access = Access::default();
            access.bind(target("COM4", 1));
            access.key = Some("key".into());
            access.bind(target("COM4", 1));
            assert_eq!(access.key.as_deref(), Some("key"));
            access.bind(next);
            assert!(access.key.is_none());
        }
    }

    #[test]
    fn browser_reads_and_forces_the_cards_on_the_sheet() {
        let logic: Logic = serde_json::from_value(json!({"block":[
            {"id":"switch_1","type":"web_switch"},
            {"id":"switch_1_2","type":"web_switch","tag":"switch_1"},
            {"id":"switch_1_3","type":"web_switch","tag":"switch_1"},
            {"id":"SetPoint_01","type":"web_input","min":0,"max":100},
            {"id":"SetPoint_01_2","type":"web_input","tag":"SetPoint_01"}
        ]}))
        .unwrap();
        let outputs: Vec<_> = [
            "switch_1.out",
            "switch_1_2.out",
            "switch_1_3.out",
            "SetPoint_01.out",
            "SetPoint_01_2.out_i",
        ]
        .iter()
        .enumerate()
        .map(|(index, key)| Output {
            index,
            key: key.to_string(),
            ty: if index < 3 {
                SignalType::Bool
            } else {
                SignalType::Int
            },
            var: None,
            text: None,
        })
        .collect();
        let panel =
            UsbPanel::new(&Chosen::Serial("COM4".into()), &logic, &outputs, |_| false).unwrap();
        let mut live = Live::default();
        live.values = vec![
            None,
            Some(Value::Bool(true)),
            Some(Value::Bool(true)),
            None,
            Some(Value::Int(27)),
        ];
        let frame = panel.values(&outputs, &live);
        assert_eq!(frame["values"]["switch_1"], true);
        assert_eq!(frame["values"]["SetPoint_01"], 27);
        let send = |id: &str, value| {
            panel
                .commands(
                    &outputs,
                    &live,
                    Write {
                        session: "1:1".into(),
                        widget: id.into(),
                        value,
                    },
                )
                .unwrap()
        };
        assert!(matches!(
            send("switch_1", json!(false)).as_slice(),
            [
                Command::PanelForce { index: 1, .. },
                Command::PanelForce { index: 2, .. }
            ]
        ));
        assert!(matches!(
            send("SetPoint_01", json!(45)).as_slice(),
            [Command::PanelForce {
                index: 4,
                value: Value::Int(45),
                ..
            }]
        ));
    }

    #[test]
    fn usb_chart_reads_each_series_independently_at_its_active_port() {
        let logic: Logic = serde_json::from_value(json!({
            "block":[
                {"id":"float","type":"web_chart","signal":1},
                {"id":"integer","type":"web_chart","signal":2,"series_owner":"float","series_index":2},
                {"id":"boolean","type":"web_chart","signal":3,"series_owner":"float","series_index":3},
                {"id":"f","type":"const"},{"id":"i","type":"const"},{"id":"b","type":"const"}],
            "link":[{"from":"f.out","to":"float.in"},{"from":"i.out","to":"integer.in_i"},{"from":"b.out","to":"boolean.in_b"}]
        })).unwrap();
        let outputs: Vec<_> = [
            ("f.out", SignalType::Float),
            ("i.out", SignalType::Int),
            ("b.out", SignalType::Bool),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (key, ty))| Output {
            index,
            key: key.into(),
            ty,
            var: None,
            text: None,
        })
        .collect();
        let panel =
            UsbPanel::new(&Chosen::Serial("COM4".into()), &logic, &outputs, |_| true).unwrap();
        let mut live = Live::default();
        live.values = vec![
            Some(Value::Float(1.25)),
            Some(Value::Int(42)),
            Some(Value::Bool(true)),
        ];
        let frame = panel.values(&outputs, &live);
        assert_eq!(frame["values"]["float"], 1.25);
        assert_eq!(frame["values"]["integer"], 42);
        assert_eq!(frame["values"]["boolean"], true);
        assert!(frame["writable"].as_array().unwrap().is_empty());
    }

    #[test]
    fn only_enabled_panel_controls_write_and_lamp_tracks_source() {
        let logic: Logic = serde_json::from_value(json!({
            "block":[{"id":"sw","type":"web_switch"},{"id":"lamp","type":"web_led"},
            {"id":"ro","type":"web_switch","can_write":false},{"id":"raw","type":"generator"},
            {"id":"slider","type":"web_slider","min":1,"max":10}],
            "link":[{"from":"raw.out","to":"lamp.in"}]
        }))
        .unwrap();
        let outputs: Vec<_> = ["sw.out", "raw.out", "ro.out", "slider.out"]
            .iter()
            .enumerate()
            .map(|(index, key)| Output {
                index,
                key: key.to_string(),
                ty: if index == 3 {
                    SignalType::Float
                } else {
                    SignalType::Bool
                },
                var: None,
                text: None,
            })
            .collect();
        let panel =
            UsbPanel::new(&Chosen::Serial("COM4".into()), &logic, &outputs, |_| true).unwrap();
        assert!(
            UsbPanel::new(&Chosen::Net("localhost".into()), &logic, &outputs, |_| true).is_none()
        );
        let mut live = Live::default();
        live.values = vec![
            Some(Value::Bool(false)),
            Some(Value::Bool(true)),
            Some(Value::Bool(false)),
            Some(Value::Float(3.0)),
        ];
        live.tune_epoch = 7;
        let frame = panel.values(&outputs, &live);
        assert_eq!(frame["values"]["lamp"], true);
        assert_eq!(frame["values"]["sw"], false);
        assert!(frame["values"].get("raw").is_none());
        let send = |widget: &str, value| {
            panel.commands(
                &outputs,
                &live,
                Write {
                    session: "1:1".into(),
                    widget: widget.into(),
                    value,
                },
            )
        };
        assert!(matches!(
            send("sw", json!(true)).unwrap().as_slice(),
            [Command::PanelForce {
                epoch: 7,
                index: 0,
                value: Value::Bool(true)
            }]
        ));
        for id in ["raw", "raw.out", "lamp", "ro", "slider"] {
            assert!(send(id, json!(true)).is_err());
        }
        assert!(send("slider", json!(11)).is_err());
        assert!(send("slider", json!(7)).is_ok());
    }
}
