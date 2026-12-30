//! The «Сеть» folder of the left panel (specs/tauri-ui/left-panel.md, stage 3), as in the egui
//! editor (`crab-editor/src/netpanel.rs`): Wi-Fi, Ethernet, the web interface and MQTT are hidden
//! blocks of the schema. A switch adds or removes the block, its settings are the parameters
//! (the usual properties window), MQTT topics and web widgets are hidden blocks too.

use crab_core::{Library, ParamValue, Project};
use serde::{Deserialize, Serialize};

const NETWORKS: [(&str, &str); 2] = [("wifi", "Wi-Fi"), ("ethernet", "Ethernet")];
const WEB_UI: &str = "web_ui";
const MQTT: &str = "mqtt";
const SPARKPLUG_NODE: &str = "sparkplug_node";
const SPARKPLUG_METRIC: &str = "sparkplug_metric";
const SPARKPLUG_KINDS: [&str; 3] = [SPARKPLUG_NODE, SPARKPLUG_METRIC, "sparkplug_command"];
const TOPIC_KINDS: [&str; 2] = ["mqtt_publish", "mqtt_subscribe"];
const DEFAULT_PAGE: &str = "Главная";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NetworkTree {
    /// Wi-Fi and Ethernet; the web interface and MQTT only once one of them is on.
    pub services: Vec<ServiceItem>,
    pub topics: Vec<TopicItem>,
    pub sparkplug: Vec<SparkplugItem>,
    pub modbus_enabled: bool,
    /// Only exposed for projects targeting ESP32-C6.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zigbee: Option<ZigbeeTree>,
    /// Pages of the web interface with their widgets; empty while it is off.
    pub pages: Vec<PageItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ZigbeeDeviceTree {
    pub id: String,
    pub name: String,
    pub slot: u8,
    pub kind: String,
    pub kind_label: String,
    pub endpoints: Vec<crate::buses::BlockRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ZigbeeTree {
    pub enabled: bool,
    pub join: Vec<crate::buses::BlockRow>,
    pub devices: Vec<ZigbeeDeviceTree>,
    pub on_off: Vec<crate::buses::BlockRow>,
    pub sensors: Vec<crate::buses::BlockRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServiceItem {
    pub kind: String,
    pub title: String,
    /// Id of the configured service block; settings may be present even while off.
    pub id: Option<String>,
    /// Switched on: the block is there (for the web interface: and its `enabled` is not false).
    pub on: bool,
    pub placed: bool,
    /// The block can be dragged onto a sheet whole (its ports taken out).
    pub pullable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TopicItem {
    /// `mqtt_publish` or `mqtt_subscribe`.
    pub kind: String,
    pub id: String,
    /// The topic, or empty when none is set.
    pub topic: String,
    pub placed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SparkplugItem {
    pub kind: String,
    pub id: String,
    pub caption: String,
    pub placed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageItem {
    pub name: String,
    pub widgets: Vec<WidgetItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WidgetItem {
    pub id: String,
    /// The caption, or empty when none is set.
    pub caption: String,
    /// The widget or one of its images stands on a sheet.
    pub placed: bool,
}

/// A change of the network services (`service_edit`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ServiceEdit {
    /// Turns a service on (a hidden block) or off (its blocks go); the web interface keeps its
    /// block and pages and switches its `enabled` parameter instead.
    Toggle { kind: String, on: bool },
    /// Adds a hidden MQTT publication or subscription.
    AddTopic { kind: String },
    /// Adds a hidden Sparkplug B node or metric to the MQTT tree.
    AddSparkplug { kind: String },
}

fn text_param<'a>(
    lib: &'a Library,
    p: &'a Project,
    b: &'a crab_core::Block,
    name: &str,
) -> &'a str {
    let value = b.params.get(name).or_else(|| {
        lib.resolve(&p.logic, b)
            .and_then(|l| l.def.param(name))
            .and_then(|q| q.default.as_ref())
    });
    match value {
        Some(ParamValue::Text(t)) => t.as_str(),
        _ => "",
    }
}

/// Names of the web interface pages (at least one), from its `pages` parameter.
pub(crate) fn page_names(p: &Project) -> Vec<String> {
    let names: Vec<String> = p
        .logic
        .blocks
        .iter()
        .find(|b| b.kind == WEB_UI)
        .and_then(|b| match b.params.get("pages") {
            Some(ParamValue::Text(t)) => Some(t.split(';').map(|n| n.trim().to_owned()).collect()),
            _ => None,
        })
        .unwrap_or_default();
    if names.is_empty() {
        vec![DEFAULT_PAGE.to_owned()]
    } else {
        names
    }
}

pub fn tree(p: &Project, lib: &Library) -> NetworkTree {
    let logic = &p.logic;
    let placed = |id: &str| p.layout.blocks.contains_key(id);
    let has_net = NETWORKS
        .iter()
        .any(|(kind, _)| logic.blocks.iter().any(|b| b.kind == *kind));
    let mut kinds: Vec<(&str, &str)> = NETWORKS.to_vec();
    if has_net {
        kinds.push((WEB_UI, "Веб-интерфейс"));
        kinds.push((MQTT, "MQTT"));
    }
    let services = kinds
        .into_iter()
        .map(|(kind, title)| {
            let block = logic.blocks.iter().find(|b| b.kind == kind);
            let on = match block {
                Some(b) if kind == WEB_UI => {
                    !matches!(b.params.get("enabled"), Some(ParamValue::Bool(false)))
                }
                Some(_) if kind == MQTT => p.mqtt_enabled(),
                other => other.is_some(),
            };
            ServiceItem {
                kind: kind.to_owned(),
                title: title.to_owned(),
                id: block.map(|b| b.id.clone()),
                on,
                placed: block.is_some_and(|b| placed(&b.id)),
                pullable: block
                    .is_some_and(|b| lib.resolve(logic, b).is_some_and(|l| l.def.info.pullable)),
            }
        })
        .collect();
    let has_mqtt = p.mqtt_enabled();
    let topics = logic
        .blocks
        .iter()
        .filter(|b| has_mqtt && TOPIC_KINDS.contains(&b.kind.as_str()))
        .map(|b| TopicItem {
            kind: b.kind.clone(),
            id: b.id.clone(),
            topic: text_param(lib, p, b, "topic").to_owned(),
            placed: placed(&b.id),
        })
        .collect();
    let sparkplug = SPARKPLUG_KINDS
        .into_iter()
        .flat_map(|kind| {
            logic
                .blocks
                .iter()
                .filter(move |b| has_mqtt && b.kind == kind)
        })
        .map(|b| SparkplugItem {
            kind: b.kind.clone(),
            id: b.id.clone(),
            caption: text_param(
                lib,
                p,
                b,
                if b.kind == SPARKPLUG_NODE {
                    "node"
                } else {
                    "name"
                },
            )
            .to_owned(),
            placed: placed(&b.id),
        })
        .collect();
    let pages = if logic.blocks.iter().any(|b| b.kind == WEB_UI) {
        let names = page_names(p);
        let count = names.len();
        let mut pages: Vec<PageItem> = names
            .into_iter()
            .map(|name| PageItem {
                name,
                widgets: Vec::new(),
            })
            .collect();
        for w in logic
            .blocks
            .iter()
            .filter(|w| crab_core::project::is_widget_kind(&w.kind) && w.tag.is_none())
        {
            let page = match w.params.get("page") {
                Some(ParamValue::Int(i)) => (*i).clamp(1, count as i64) as usize,
                _ => 1,
            };
            pages[page - 1].widgets.push(WidgetItem {
                id: w.id.clone(),
                caption: text_param(lib, p, w, "caption").to_owned(),
                placed: std::iter::once(w.id.as_str())
                    .chain(logic.tag_copies(&w.id))
                    .any(placed),
            });
        }
        pages
    } else {
        Vec::new()
    };
    NetworkTree {
        services,
        topics,
        sparkplug,
        modbus_enabled: p.config.run.modbus_enabled.unwrap_or_else(|| {
            logic.blocks.iter().any(|b| {
                matches!(
                    b.kind.as_str(),
                    "modbus_rtu_master"
                        | "modbus_rtu_slave"
                        | "modbus_tcp_master"
                        | "modbus_tcp_slave"
                )
            })
        }),
        zigbee: p.has_zigbee_controller().then(|| {
            let blocks = |kind: &str| {
                logic
                    .blocks
                    .iter()
                    .filter(|b| b.kind == kind)
                    .map(|b| crate::buses::BlockRow {
                        id: b.id.clone(),
                        caption: b.id.clone(),
                        ty: String::new(),
                        placed: placed(&b.id),
                    })
                    .collect()
            };
            ZigbeeTree {
                enabled: p.zigbee_enabled(),
                join: blocks("zigbee_join"),
                devices: p
                    .config
                    .zigbee_device
                    .iter()
                    .map(|dev| {
                        let kind_label = match dev.kind.as_str() {
                            "light" => "Лампочка",
                            "plug" => "Розетка",
                            "temp" => "Климат (T+RH+P)",
                            "dimmer" => "Диммер",
                            "color_light" => "RGB лампа",
                            "plug_meter" => "Розетка (Вт/Вт·ч)",
                            "motion" => "Движение",
                            "contact" => "Открытие двери/окна",
                            "illuminance" => "Освещённость",
                            "thermostat" => "Термостат",
                            "switch" => "Выключатель",
                            "button" => "Кнопка",
                            "relay" => "Реле",
                            "meter" => "Счётчик",
                            _ => dev.kind.as_str(),
                        }
                        .to_owned();
                        let endpoints = logic
                            .blocks
                            .iter()
                            .filter(|b| {
                                matches!(b.kind.as_str(), "zigbee_on_off" | "zigbee_sensor_probe") && matches!(
                                    b.params.get("device"),
                                    Some(crab_core::ParamValue::Text(v)) if v == &dev.id
                                )
                            })
                            .map(|b| {
                                let label = match b.kind.as_str() {
                                    "zigbee_on_off" => match b.params.get("device_kind") {
                                        Some(crab_core::ParamValue::Int(1)) => "Розетка",
                                        Some(crab_core::ParamValue::Int(2)) => "Диммер",
                                        Some(crab_core::ParamValue::Int(3)) => "RGB лампа",
                                        Some(crab_core::ParamValue::Int(4)) => "Розетка (Вт)",
                                        Some(crab_core::ParamValue::Int(5)) => "Выключатель",
                                        Some(crab_core::ParamValue::Int(6)) => "Реле",
                                        _ => "Лампочка",
                                    },
                                    _ => match b.params.get("profile") {
                                        Some(crab_core::ParamValue::Int(1)) => "Открытие",
                                        Some(crab_core::ParamValue::Int(2)) => "Движение",
                                        Some(crab_core::ParamValue::Int(3)) => "Освещённость",
                                        Some(crab_core::ParamValue::Int(4)) => "Термостат",
                                        Some(crab_core::ParamValue::Int(5)) => "Кнопка",
                                        Some(crab_core::ParamValue::Int(6)) => "Счётчик",
                                        _ => "Климат",
                                    },
                                };
                                crate::buses::BlockRow {
                                    id: b.id.clone(),
                                    caption: label.to_owned(),
                                    ty: String::new(),
                                    placed: placed(&b.id),
                                }
                            })
                            .collect();
                        ZigbeeDeviceTree {
                            id: dev.id.clone(),
                            name: dev.name.clone(),
                            slot: dev.slot,
                            kind: dev.kind.clone(),
                            kind_label,
                            endpoints,
                        }
                    })
                    .collect(),
                on_off: logic
                    .blocks
                    .iter()
                    .filter(|b| {
                        b.kind == "zigbee_on_off"
                            && !matches!(
                                b.params.get("device"),
                                Some(crab_core::ParamValue::Text(v)) if !v.is_empty()
                            )
                    })
                    .map(|b| {
                        let dk = match b.params.get("device_kind") {
                            Some(crab_core::ParamValue::Int(v)) => *v,
                            _ => 0,
                        };
                        let ep = match b.params.get("endpoint") {
                            Some(crab_core::ParamValue::Int(v)) => *v,
                            _ => 1,
                        };
                        let family = if dk == 1 { "Розетка" } else { "Лампочка" };
                        crate::buses::BlockRow {
                            id: b.id.clone(),
                            caption: format!("{family} EP{ep} ({})", b.id),
                            ty: String::new(),
                            placed: placed(&b.id),
                        }
                    })
                    .collect(),
                sensors: logic
                    .blocks
                    .iter()
                    .filter(|b| b.kind == "zigbee_sensor_probe" && !matches!(b.params.get("device"),Some(crab_core::ParamValue::Text(v)) if !v.is_empty()))
                    .map(|b| {
                        let (profile, slot) = crate::buses::sensor_profile_slot(b);
                        let family = if profile == 0 {
                            "Температура"
                        } else {
                            "Открытие"
                        };
                        crate::buses::BlockRow {
                            id: b.id.clone(),
                            caption: format!("{family} {slot} ({})", b.id),
                            ty: String::new(),
                            placed: placed(&b.id),
                        }
                    })
                    .collect(),
            }
        }),
        pages,
    }
}

/// Applies a change of the services to the project. The new block waits in the panel until it
/// is dragged onto a sheet (it has no place on the layout).
pub fn apply(p: &mut Project, lib: &Library, edit: &ServiceEdit) -> Result<(), String> {
    let hidden = |p: &mut Project, kind: &str| -> Result<(), String> {
        let pos = p.free_position(1);
        let id = p.add_block(lib, kind, pos).map_err(|e| e.to_string())?;
        p.layout.blocks.remove(&id);
        Ok(())
    };
    match edit {
        ServiceEdit::Toggle { kind, on } => {
            if kind == "zigbee" {
                if !p.has_zigbee_controller() {
                    return Err("Zigbee доступен только для ESP32-C6".into());
                }
                if *on && !p.logic.blocks.iter().any(|b| b.kind == "zigbee_join") {
                    hidden(p, "zigbee_join")?;
                }
                p.config.run.zigbee_enabled = Some(*on);
                return Ok(());
            }
            if kind == "modbus" {
                p.config.run.modbus_enabled = Some(*on);
                return Ok(());
            }
            let known = NETWORKS.iter().any(|(k, _)| k == kind) || kind == WEB_UI || kind == MQTT;
            if !known {
                return Err(format!("«{kind}» — не сетевой сервис"));
            }
            let existing: Vec<String> = p
                .logic
                .blocks
                .iter()
                .filter(|b| b.kind == *kind)
                .map(|b| b.id.clone())
                .collect();
            if kind == MQTT {
                if *on && existing.is_empty() {
                    hidden(p, kind)?;
                }
                p.config.run.mqtt_enabled = Some(*on);
                return Ok(());
            }
            // The web page is switched by a parameter: its settings and widgets stay.
            if kind == WEB_UI {
                if let Some(id) = existing.first() {
                    return p
                        .set_param(lib, id, "enabled", Some(ParamValue::Bool(*on)))
                        .map_err(|e| e.to_string());
                }
            }
            match (*on, existing.is_empty()) {
                (true, true) => hidden(p, kind),
                (false, false) => existing
                    .iter()
                    .try_for_each(|id| p.remove_block(id))
                    .map_err(|e| e.to_string()),
                _ => Ok(()),
            }
        }
        ServiceEdit::AddSparkplug { kind } => {
            if !SPARKPLUG_KINDS.contains(&kind.as_str()) {
                return Err(format!("«{kind}» — не блок Sparkplug B"));
            }
            if !p.mqtt_enabled() {
                return Err("Сначала включите MQTT".into());
            }
            if kind == SPARKPLUG_NODE && p.logic.blocks.iter().any(|b| b.kind == SPARKPLUG_NODE) {
                return Err("Узел Sparkplug B уже есть в проекте".into());
            }
            hidden(p, kind)
        }
        ServiceEdit::AddTopic { kind } => {
            if !p.mqtt_enabled() {
                return Err("Сначала включите MQTT".into());
            }
            if !TOPIC_KINDS.contains(&kind.as_str()) {
                return Err(format!("«{kind}» — не публикация и не подписка MQTT"));
            }
            hidden(p, kind)
        }
    }
}
