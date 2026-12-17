//! Runtime block settings, deliberately independent of the editable project.

use std::sync::Arc;

use crab_debug::tune::{TuneAction, TuneKind, TuneParam, TuneReply};
use crab_debug::{MasterSession, Value};
use serde::Serialize;
use serde_json::{json, Value as Json};
use tauri::AppHandle;

use super::{with_running, Running};

#[derive(Debug, Serialize)]
pub struct Params {
    session_id: String,
    params: Vec<Param>,
}

#[derive(Debug, Serialize)]
struct Param {
    name: String,
    label: String,
    kind: &'static str,
    min: Option<f64>,
    max: Option<f64>,
    default_value: Json,
    #[serde(flatten)]
    state: ParamState,
}

#[derive(Debug, Serialize)]
pub struct ParamState {
    value: Json,
    overridden: bool,
}

struct Target {
    module: String,
    slot: usize,
    spec: TuneParam,
}

fn targets<'a>(running: &'a Running, block: &'a str) -> impl Iterator<Item = Target> + 'a {
    running.tuning.iter().flat_map(move |module| {
        module
            .params
            .iter()
            .enumerate()
            .filter_map(move |(slot, param)| {
                (param.block == block).then(|| Target {
                    module: module.name.clone(),
                    slot,
                    spec: param.clone(),
                })
            })
    })
}

fn typed_value(spec: &TuneParam, input: &Json) -> Result<Value, String> {
    let invalid = || format!("Недопустимое значение параметра «{}»", spec.label);
    let value = match spec.kind {
        TuneKind::Bool => Value::Bool(input.as_bool().ok_or_else(invalid)?),
        TuneKind::Int | TuneKind::Duration => {
            let i = input
                .as_i64()
                .and_then(|i| i32::try_from(i).ok())
                .ok_or_else(invalid)?;
            if spec.kind == TuneKind::Duration && i < 0 {
                return Err(invalid());
            }
            Value::Int(i)
        }
        TuneKind::Float => {
            let v = input.as_f64().ok_or_else(invalid)? as f32;
            if !v.is_finite() {
                return Err(invalid());
            }
            Value::Float(v)
        }
    };
    if let Some(n) = input.as_f64() {
        if spec.min.is_some_and(|lo| n < lo) || spec.max.is_some_and(|hi| n > hi) {
            return Err(format!(
                "Значение параметра «{}» вне допустимого диапазона",
                spec.label
            ));
        }
    }
    Ok(value)
}

fn json_value(value: Value) -> Json {
    match value {
        Value::Bool(b) => json!(b),
        Value::Int(i) => json!(i),
        Value::Float(x) => {
            // Short decimal text that round-trips to the exact f32 on the board.
            x.to_string()
                .parse::<f64>()
                .ok()
                .map_or(Json::Null, |n| json!(n))
        }
    }
}

fn state(spec: &TuneParam, reply: TuneReply) -> Result<ParamState, String> {
    let value = match reply.override_word {
        Some(word) => spec
            .kind
            .decode(word)
            .ok_or_else(|| "Плата вернула значение неожиданного типа".to_owned())?,
        None => spec.default,
    };
    Ok(ParamState {
        value: json_value(value),
        overridden: reply.override_word.is_some(),
    })
}

fn stamp(running: &Running, epoch: u64) -> String {
    format!("{}:{epoch}", running.tune_id)
}

fn ensure_current(
    app: &AppHandle,
    expected: &Arc<MasterSession>,
    epoch: u64,
) -> Result<(), String> {
    with_running(app, |running| {
        if !Arc::ptr_eq(expected, &running.session) || running.session.tune_epoch()? != epoch {
            return Err("Сеанс отладки изменился. Откройте параметры заново".into());
        }
        Ok(())
    })
}

pub fn read(app: &AppHandle, block: &str) -> Result<Params, String> {
    let (session, epoch, session_id, targets) = with_running(app, |r| {
        let epoch = r.session.tune_epoch()?;
        Ok((
            r.session.clone(),
            epoch,
            stamp(r, epoch),
            targets(r, block).collect::<Vec<_>>(),
        ))
    })?;
    let mut params = Vec::with_capacity(targets.len());
    for Target { module, slot, spec } in targets {
        ensure_current(app, &session, epoch)?;
        let current = state(&spec, session.tune(epoch, module, slot, TuneAction::Get)?)?;
        params.push(Param {
            name: spec.name,
            label: spec.label,
            kind: spec.kind.name(),
            min: spec.min,
            max: spec.max,
            default_value: json_value(spec.default),
            state: current,
        });
    }
    ensure_current(app, &session, epoch)?;
    Ok(Params { session_id, params })
}

pub fn write(
    app: &AppHandle,
    session_id: &str,
    block: &str,
    param: &str,
    input: Option<&Json>,
) -> Result<ParamState, String> {
    let (session, epoch, target) = with_running(app, |r| {
        let epoch = r.session.tune_epoch()?;
        if stamp(r, epoch) != session_id {
            return Err("Сеанс отладки изменился. Откройте параметры заново".into());
        }
        let target = targets(r, block)
            .find(|t| t.spec.name == param)
            .ok_or_else(|| "Этот параметр нельзя менять в отладке".to_owned())?;
        Ok((r.session.clone(), epoch, target))
    })?;
    let action = match input {
        Some(input) => TuneAction::Set(target.spec.kind, typed_value(&target.spec, input)?),
        None => TuneAction::Reset,
    };
    let reply = session.tune(epoch, target.module, target.slot, action)?;
    ensure_current(app, &session, epoch)?;
    state(&target.spec, reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: TuneKind, default: Value) -> TuneParam {
        TuneParam {
            block: "timer".into(),
            name: "time".into(),
            label: "Тест".into(),
            kind,
            default,
            min: None,
            max: None,
        }
    }

    #[test]
    fn duration_is_an_integer_in_milliseconds_and_respects_bounds() {
        let mut p = spec(TuneKind::Duration, Value::Int(500));
        p.max = Some(1000.0);
        assert_eq!(typed_value(&p, &json!(0)).unwrap(), Value::Int(0));
        for invalid in [
            json!(true),
            json!(-1),
            json!(0.25),
            json!("200"),
            json!(1001),
        ] {
            assert!(typed_value(&p, &invalid).is_err());
        }
        assert!(typed_value(&spec(TuneKind::Float, Value::Float(0.0)), &json!(1e100)).is_err());
    }

    #[test]
    fn reset_and_a_confirmed_zero_are_distinct() {
        let p = spec(TuneKind::Float, Value::Float(1.5));
        let reset = state(
            &p,
            TuneReply {
                override_word: None,
            },
        )
        .unwrap();
        let zero = state(
            &p,
            TuneReply {
                override_word: Some(0),
            },
        )
        .unwrap();
        assert!(!reset.overridden);
        assert_eq!(reset.value, json!(1.5));
        assert!(zero.overridden);
        assert_eq!(zero.value, json!(0.0));
    }
}
