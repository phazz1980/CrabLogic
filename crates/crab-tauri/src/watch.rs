//! The «Значения» window of the debug link: inputs, variables, array elements and strings of the
//! debug table with their live values (`specs/tauri-debug-windows`). Rows are fixed at connect;
//! every frame fills in the values.

use crab_core::{Library, ParamKind, PortRef, Project, SignalType};
use crab_debug::table::Source;
use crab_debug::{DebugTable, Live, Value};
use serde::Serialize;
use serde_json::Value as Json;

/// One row of the table as the front end sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DebugValue {
    /// Entry of the debug table: what `debug_set_value` addresses.
    pub index: u32,
    /// `inputs`, `vars` or `array:<name>`.
    pub group: String,
    pub label: String,
    /// `bool`, `int`, `float` or `other` (shown only).
    pub ty: &'static str,
    pub value: Json,
    pub forced: bool,
    /// A variable: its value may be written once, not only forced.
    pub can_set: bool,
}

/// A string variable of the project.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DebugText {
    pub label: String,
    pub value: Option<String>,
}

/// A fixed row: what the connect found in the table.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub index: usize,
    group: String,
    label: String,
    pub ty: SignalType,
    pub can_set: bool,
}

/// The rows of the window, fixed while the session lives.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Watch {
    pub rows: Vec<Row>,
    texts: Vec<(String, usize)>,
}

/// Outputs of blocks with a pin parameter (hardware inputs and sensors) that the table reports.
pub fn input_indexes(project: &Project, lib: &Library, table: &DebugTable) -> Vec<usize> {
    let logic = &project.logic;
    let mut out = Vec::new();
    for b in &logic.blocks {
        let Some(def) = lib.resolve(logic, b).map(|l| &l.def) else {
            continue;
        };
        if !def.params.iter().any(|p| p.kind == ParamKind::Pin) {
            continue;
        }
        for port in def.active_outputs(&b.params) {
            if let Some(i) = table.output_index(&PortRef::new(&b.id, &port.name)) {
                out.push(i);
            }
        }
    }
    out
}

fn label_of(source: &Source) -> String {
    match source {
        Source::Output(p) => p.to_string(),
        Source::Var(v) => v.clone(),
        Source::Array { name, index } => format!("{name}[{index}]"),
    }
}

/// Inputs first, then variables, then the arrays, one group each; the strings apart.
pub fn watch_of(table: &DebugTable, inputs: &[usize]) -> Watch {
    let mut rows = Vec::new();
    let row = |index: usize, group: String, can_set: bool| Row {
        index,
        group,
        label: label_of(&table.entries[index].source),
        ty: table.entries[index].ty,
        can_set,
    };
    for &i in inputs.iter().filter(|&&i| i < table.entries.len()) {
        rows.push(row(i, "inputs".to_owned(), false));
    }
    for (i, e) in table.entries.iter().enumerate() {
        match &e.source {
            Source::Var(_) => rows.push(row(i, "vars".to_owned(), true)),
            Source::Array { name, .. } => rows.push(row(i, format!("array:{name}"), false)),
            Source::Output(_) => {}
        }
    }
    let texts = table
        .texts
        .iter()
        .enumerate()
        .filter_map(|(i, t)| match &t.source {
            Source::Var(name) => Some((name.clone(), i)),
            _ => None,
        })
        .collect();
    Watch { rows, texts }
}

fn type_name(ty: SignalType) -> &'static str {
    match ty {
        SignalType::Bool => "bool",
        SignalType::Int => "int",
        SignalType::Float => "float",
        _ => "other",
    }
}

fn json_of(v: Value) -> Json {
    match v {
        Value::Bool(b) => Json::Bool(b),
        Value::Int(i) => Json::from(i),
        Value::Float(f) => {
            serde_json::Number::from_f64(f64::from(f)).map_or(Json::Null, Json::Number)
        }
    }
}

/// The rows with the values of the last report of the board.
pub fn values_of(live: &Live, watch: &Watch) -> (Vec<DebugValue>, Vec<DebugText>) {
    let values = watch
        .rows
        .iter()
        .map(|r| DebugValue {
            index: r.index as u32,
            group: r.group.clone(),
            label: r.label.clone(),
            ty: type_name(r.ty),
            value: live
                .values
                .get(r.index)
                .copied()
                .flatten()
                .map_or(Json::Null, json_of),
            forced: live.forced.get(r.index).is_some_and(Option::is_some),
            can_set: r.can_set,
        })
        .collect();
    let texts = watch
        .texts
        .iter()
        .map(|(label, i)| DebugText {
            label: label.clone(),
            value: live.texts.get(*i).cloned().flatten(),
        })
        .collect();
    (values, texts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crab_debug::table::{Entry, TextEntry};

    fn entry(source: Source, ty: SignalType) -> Entry {
        Entry {
            source,
            ty,
            storage: "s".to_owned(),
            cpp_type: "",
        }
    }

    fn table() -> DebugTable {
        DebugTable {
            entries: vec![
                entry(
                    Source::Output(PortRef::new("pump", "run")),
                    SignalType::Bool,
                ),
                entry(
                    Source::Output(PortRef::new("level", "out")),
                    SignalType::Float,
                ),
                entry(Source::Var("count".into()), SignalType::Int),
                entry(
                    Source::Array {
                        name: "buf".into(),
                        index: 0,
                    },
                    SignalType::Int,
                ),
            ],
            texts: vec![TextEntry {
                source: Source::Var("name".into()),
                storage: "t".to_owned(),
            }],
        }
    }

    fn test_live(configure: impl FnOnce(&mut Live)) -> Live {
        let mut live = Live::default();
        configure(&mut live);
        live
    }

    #[test]
    fn rows_are_inputs_then_variables_then_arrays() {
        let watch = watch_of(&table(), &[1]);
        let rows: Vec<(&str, &str, bool)> = watch
            .rows
            .iter()
            .map(|r| (r.group.as_str(), r.label.as_str(), r.can_set))
            .collect();
        assert_eq!(
            rows,
            [
                ("inputs", "level.out", false),
                ("vars", "count", true),
                ("array:buf", "buf[0]", false)
            ]
        );
        assert_eq!(watch.texts, [("name".to_owned(), 0)]);
    }

    #[test]
    fn values_carry_force_and_missing_ones_are_null() {
        let watch = watch_of(&table(), &[1]);
        let live = test_live(|live| {
            live.values = vec![None, Some(Value::Float(2.5)), None, Some(Value::Int(7))];
            live.forced = vec![None, Some(Value::Float(2.5)), None, None];
            live.texts = vec![Some("abc".to_owned())];
        });
        let (values, texts) = values_of(&live, &watch);
        assert_eq!(values[0].value, serde_json::json!(2.5));
        assert!(values[0].forced);
        assert_eq!(values[0].ty, "float");
        assert_eq!(values[1].value, Json::Null);
        assert_eq!(values[2].value, serde_json::json!(7));
        assert_eq!(texts[0].value.as_deref(), Some("abc"));
    }
}
