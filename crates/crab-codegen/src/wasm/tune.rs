//! Parameters safe to read dynamically in a debug build. Parameter storage is
//! part of the existing host ABI; guarded tuning of that storage requires a tune1 master.

use super::*;
use crab_core::library::ParamDef;
use crab_debug::tune::{tune_word_indexes, TuneKind, MAX_TUNE_PARAMS};
use crab_debug::Value;

const GROUP: usize = 32;

impl Emitter<'_, '_> {
    /// Sample once after the fuel check, before any conditional block.
    /// Globals are shared across all the functions of a split step.
    pub(super) fn insert_tune_snapshot(&mut self, at: usize) {
        if self.tune_masks.is_empty() {
            return;
        }
        let mut prefix = Vec::new();
        for (group, &global) in self.tune_masks.iter().enumerate() {
            prefix.extend([
                I::GlobalGet(self.watch_flags),
                I::I32Const(2),
                I::I32And,
                I::If(BlockType::Result(ValType::I32)),
                I::I32Const(group as i32),
                I::Call(HW_TUNE_MASK),
                I::Else,
                I::I32Const(0), // A reset must invalidate the last nonempty mask.
                I::End,
                I::GlobalSet(global),
            ]);
        }
        for cut in &mut self.cuts {
            *cut += prefix.len();
        }
        self.code.splice(at..at, prefix);
    }

    fn tune_present(&mut self, slot: usize) {
        let group = slot / GROUP;
        if group == self.tune_masks.len() {
            let g = self.state_i();
            self.tune_masks.push(g);
        }
        let g = self.tune_masks[group];
        let bit = slot % GROUP;
        self.op(I::GlobalGet(g));
        self.c_i(1 << bit);
        self.op(I::I32And);
    }

    /// Called only at runtime parameter reads, never at build-time constant reads.
    pub(super) fn tuned_value(&mut self, inst: &Instance, p: &ParamDef, default: f64) -> bool {
        if !self.watch
            || p.fixed
            || p.static_only
            || p.local.is_some()
            || !p.bus.is_empty()
            || !inst
                .lib
                .def
                .enabled(p.when.as_deref(), &inst.block.params)
                .unwrap_or(false)
            || inst.lib.def.controls_visibility(&p.name)
            || !p.choices.is_empty()
            || inst.block.param_in.contains(&p.name)
            || inst.param_vars.contains_key(p.name.as_str())
        {
            return false;
        }

        let (kind, baseline, min, max) = match p.kind {
            ParamKind::Bool if p.runtime => {
                (TuneKind::Bool, Value::Bool(default != 0.0), None, None)
            }
            ParamKind::Int
                if default.fract() == 0.0
                    && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&default) =>
            {
                (TuneKind::Int, Value::Int(default as i32), p.min, p.max)
            }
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
                    label: p.label.as_deref().unwrap_or(&p.name).to_owned(),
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
        let (_, word) = tune_word_indexes(slot);
        self.hw.insert(HW_TUNE_MASK);
        self.hw.insert(HW_PARAM_I);
        self.tune_present(slot);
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
