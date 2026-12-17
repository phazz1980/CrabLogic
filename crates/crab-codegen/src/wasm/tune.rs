//! Allowlist of parameters safe to read dynamically in a debug build. Parameter storage is
//! part of the existing host ABI; guarded tuning of that storage requires a tune1 master.

use super::*;
use crab_core::library::ParamDef;
use crab_debug::tune::{tune_word_indexes, TuneKind, MAX_TUNE_PARAMS};
use crab_debug::Value;

impl Emitter<'_, '_> {
    /// Only known built-ins that consume this exact parameter during the scan qualify.
    /// Unknown, structural, input-bound, tag-bound and local values keep the old path.
    pub(super) fn tuned_value(&mut self, inst: &Instance, p: &ParamDef, default: f64) -> bool {
        if !self.watch
            || p.fixed
            || p.static_only
            || p.local.is_some()
            || p.when.is_some()
            || !p.choices.is_empty()
            || inst.block.param_in.contains(&p.name)
            || inst.param_vars.contains_key(p.name.as_str())
        {
            return false;
        }

        let label = match (inst.block.kind.as_str(), p.name.as_str(), p.kind) {
            ("constant", "value", ParamKind::Float) => "Значение",
            ("timer_on" | "timer_off", "time", ParamKind::Duration) => "Задержка",
            ("pulse", "time", ParamKind::Duration) => "Длительность",
            ("hysteresis", "on", ParamKind::Float) => "Порог включения",
            ("hysteresis", "off", ParamKind::Float) => "Порог выключения",
            ("pid", "kp", ParamKind::Float) => "Kp",
            ("pid", "ki", ParamKind::Float) => "Ki",
            ("pid", "kd", ParamKind::Float) => "Kd",
            _ => return false,
        };

        let (kind, baseline, min, max) = match p.kind {
            ParamKind::Float if (default as f32).is_finite() => {
                (TuneKind::Float, Value::Float(default as f32), p.min, p.max)
            }
            ParamKind::Duration if (0.0..=f64::from(i32::MAX)).contains(&default) => (
                TuneKind::Duration,
                Value::Int(default as i32),
                Some(p.min.unwrap_or(0.0).max(0.0)),
                Some(
                    p.max
                        .unwrap_or(f64::from(i32::MAX))
                        .min(f64::from(i32::MAX)),
                ),
            ),
            _ => return false,
        };

        let slot = match self
            .tune_params
            .iter()
            .position(|t| t.block == inst.block.id && t.name == p.name)
        {
            Some(slot) => slot,
            None if self.tune_params.len() < MAX_TUNE_PARAMS => {
                let slot = self.tune_params.len();
                self.tune_params.push(TuneParam {
                    block: inst.block.id.clone(),
                    name: p.name.clone(),
                    label: p.label.as_deref().unwrap_or(label).to_owned(),
                    kind,
                    default: baseline,
                    min,
                    max,
                });
                slot
            }
            None => return false,
        };

        let ty = Ty::of_kind(p.kind);
        let (present, word) = tune_word_indexes(slot);
        self.hw.insert(HW_PARAM_I);
        self.c_i(present);
        self.op(I::Call(HW_PARAM_I));
        self.choose(
            ty,
            |e| {
                e.c_i(word);
                e.op(I::Call(HW_PARAM_I));
                if ty == Ty::F {
                    e.op(I::F32ReinterpretI32);
                }
            },
            |e| e.c(ty, default),
        );
        true
    }

    /// Allow the master to check an index and its declared type before touching host storage.
    /// Called only for a debug command, never on the PLC scan path.
    pub(super) fn tune_type_function(&self) -> Function {
        let mut f = Function::new([]);
        for (i, param) in self.tune_params.iter().enumerate() {
            f.instruction(&I::LocalGet(0))
                .instruction(&I::I32Const(i as i32))
                .instruction(&I::I32Eq)
                .instruction(&I::If(BlockType::Empty))
                .instruction(&I::I32Const(param.kind as i32))
                .instruction(&I::Return)
                .instruction(&I::End);
        }
        f.instruction(&I::I32Const(0)).instruction(&I::End);
        f
    }
}
