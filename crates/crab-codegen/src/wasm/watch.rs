//! Optimize only complete block bodies with one unconditional numeric store.
//! The default for an unrecognized instruction is the original scalar path.
use super::{BlockType, Emitter, HW_PARAM_I, I, OUTPUT_F, OUTPUT_I, WATCH_NUMERIC};

#[derive(Default)]
pub(super) struct Run {
    invariant: bool,
    // At most one piece of the step. No queue or extra storage on the MCU.
    pending: Vec<Report>,
}

struct Report {
    global: u32,
    slot: i32,
    call: u32,
    mask: u32,
    bit: i32,
}

enum Kind {
    Invariant,
    Independent(Report),
    Scalar,
}

impl Run {
    fn classify(&self, e: &Emitter<'_, '_>, start: usize) -> Kind {
        let Some((expr, tail)) = e.code[start..].split_last_chunk::<12>() else {
            return Kind::Scalar;
        };
        let [I::GlobalSet(dst), I::GlobalGet(mask), I::I32Const(bit), I::I32And, I::LocalGet(WATCH_NUMERIC), I::I32And, I::If(BlockType::Empty), I::I32Const(slot), I::GlobalGet(src), I::Call(call), I::GlobalSet(result), I::End] =
            tail
        else {
            return Kind::Scalar;
        };
        if dst != src || dst != result || !matches!(*call, OUTPUT_F | OUTPUT_I) {
            return Kind::Scalar;
        }
        let pending = |g: &u32| self.pending.iter().any(|r| r.global == *g);
        if pending(dst) {
            return Kind::Scalar;
        }
        let (mut dynamic, mut parameter) = (false, false);
        for op in expr {
            match op {
                // A force must have taken effect before even the first read.
                I::GlobalGet(g) if pending(g) => return Kind::Scalar,
                I::GlobalGet(g) => dynamic |= !e.tune_masks.contains(g),
                I::Call(HW_PARAM_I) => parameter = true,
                I::I32Const(_)
                | I::F32Const(_)
                | I::I32And
                | I::I32Or
                | I::I32Xor
                | I::I32Eqz
                | I::I32Eq
                | I::I32Ne
                | I::I32LtS
                | I::I32LeS
                | I::I32GtS
                | I::I32GeS
                | I::F32Eq
                | I::F32Ne
                | I::F32Lt
                | I::F32Le
                | I::F32Gt
                | I::F32Ge
                | I::I32Add
                | I::I32Sub
                | I::I32Mul
                | I::F32Add
                | I::F32Sub
                | I::F32Mul
                | I::F32Neg
                | I::F32ReinterpretI32
                | I::F32ConvertI32S
                | I::If(BlockType::Result(_))
                | I::Else
                | I::End => {}
                // Includes traps, loops, writes, text, bus, tags and devices.
                _ => return Kind::Scalar,
            }
        }
        if !dynamic {
            Kind::Invariant
        } else if parameter {
            // No host call may overtake the preceding reports.
            Kind::Scalar
        } else {
            Kind::Independent(Report {
                global: *dst,
                slot: *slot,
                call: *call,
                mask: *mask,
                bit: *bit,
            })
        }
    }

    pub(super) fn block(&mut self, e: &mut Emitter<'_, '_>, start: usize) {
        let next = self.classify(e, start);
        match next {
            Kind::Invariant if self.invariant => {}
            Kind::Invariant => {
                let at = start + self.flush(e, start);
                // Bit 3 is granted only when observation, force and tune have
                // not changed. Standard step() always evaluates this run.
                e.code.splice(
                    at..at,
                    [
                        I::GlobalGet(e.watch_flags),
                        I::I32Const(8),
                        I::I32And,
                        I::I32Eqz,
                        I::If(BlockType::Empty),
                    ],
                );
                self.invariant = true;
            }
            Kind::Independent(report) => {
                if self.invariant {
                    self.flush(e, start);
                }
                // Keep the store. Replace only its eleven watch instructions.
                e.code.truncate(e.code.len() - 11);
                self.pending.push(report);
            }
            Kind::Scalar => {
                self.flush(e, start);
            }
        }
    }

    pub(super) fn finish(&mut self, e: &mut Emitter<'_, '_>) {
        self.flush(e, e.code.len());
    }

    fn flush(&mut self, e: &mut Emitter<'_, '_>, at: usize) -> usize {
        if self.invariant {
            self.invariant = false;
            e.code.insert(at, I::End);
            return 1;
        }
        if self.pending.is_empty() {
            return 0;
        }
        let mut ops = vec![I::LocalGet(WATCH_NUMERIC), I::If(BlockType::Empty)];
        // Independent reports are already cut before a dependent read or a
        // host call. For a fully selected group, use exactly their old fast
        // path; for an empty group, skip every report. Duplicate only the
        // four reporting instructions, never the block's calculation.
        let reports = core::mem::take(&mut self.pending);
        let report = |r: &Report| {
            [
                I::I32Const(r.slot),
                I::GlobalGet(r.global),
                I::Call(r.call),
                I::GlobalSet(r.global),
            ]
        };
        for group in reports.chunk_by(|a, b| a.mask == b.mask) {
            let first = &group[0];
            let bits = group.iter().fold(0, |mask, r| mask | r.bit);
            if group.len() > 1 {
                let all = e.global(super::Ty::I, &super::ParamValue::Int(1));
                let any = e.global(super::Ty::I, &super::ParamValue::Int(1));
                e.watch_groups.push((first.mask, bits, all, any));
                ops.extend([I::GlobalGet(all), I::If(BlockType::Empty)]);
                for r in group {
                    ops.extend(report(r));
                }
                ops.extend([I::Else, I::GlobalGet(any), I::If(BlockType::Empty)]);
            }
            for r in group {
                ops.extend([
                    I::GlobalGet(r.mask),
                    I::I32Const(r.bit),
                    I::I32And,
                    I::If(BlockType::Empty),
                ]);
                ops.extend(report(r));
                ops.push(I::End);
            }
            if group.len() > 1 {
                ops.extend([I::End, I::End]);
            }
        }
        ops.push(I::End);
        let len = ops.len();
        e.code.splice(at..at, ops);
        len
    }
}
