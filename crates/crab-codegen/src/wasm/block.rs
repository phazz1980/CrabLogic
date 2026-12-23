use super::*;

impl<'a, 'p> Emitter<'a, 'p> {
    /// Counter over `min..=max` (params 1 and 2) for the modes `sawtooth` and `triangle`; the same
    /// rules as `crab_blocks::Counter`. Sawtooth: up goes to min from max (or below min), down goes
    /// to max from min (or above max). Triangle: an up or down edge is one step in the current
    /// direction; the direction turns at the ends. Reset gives min. The caller stores the edges.
    fn counter_range(&mut self, inst: &Instance, triangle: bool, up: u32, down: u32) {
        let (lo, hi, v) = (self.tmp_i(), self.tmp_i(), self.tmp_i());
        self.param_as(inst, 1, Ty::I);
        self.op(I::LocalSet(lo));
        self.param_as(inst, 2, Ty::I);
        self.op(I::LocalSet(hi));
        let dir = if triangle { self.state_i() } else { 0 };
        self.flag(inst, 2);
        self.choose(
            Ty::I,
            |e| e.op(I::LocalGet(lo)),
            |e| {
                e.out_get(inst, 0);
                e.op(I::LocalSet(v));
                if triangle {
                    e.edge_flag(inst, 0, up);
                    e.edge_flag(inst, 1, down);
                    e.op(I::I32Or);
                    e.op(I::If(BlockType::Empty));
                    e.op(I::GlobalGet(dir));
                    e.op(I::I32Eqz);
                    e.op(I::If(BlockType::Empty));
                    e.op(I::LocalGet(v));
                    e.op(I::LocalGet(hi));
                    e.op(I::I32GeS);
                    e.op(I::If(BlockType::Empty));
                    e.c_i(1);
                    e.op(I::GlobalSet(dir));
                    e.add_local(v, -1);
                    e.op(I::Else);
                    e.add_local(v, 1);
                    e.op(I::End);
                    e.op(I::Else);
                    e.op(I::LocalGet(v));
                    e.op(I::LocalGet(lo));
                    e.op(I::I32LeS);
                    e.op(I::If(BlockType::Empty));
                    e.c_i(0);
                    e.op(I::GlobalSet(dir));
                    e.add_local(v, 1);
                    e.op(I::Else);
                    e.add_local(v, -1);
                    e.op(I::End);
                    e.op(I::End);
                    e.op(I::End);
                } else {
                    e.edge_flag(inst, 0, up);
                    e.op(I::If(BlockType::Empty));
                    e.op(I::LocalGet(v));
                    e.op(I::LocalGet(hi));
                    e.op(I::I32GeS);
                    e.op(I::LocalGet(v));
                    e.op(I::LocalGet(lo));
                    e.op(I::I32LtS);
                    e.op(I::I32Or);
                    e.choose(
                        Ty::I,
                        |e| e.op(I::LocalGet(lo)),
                        |e| {
                            e.op(I::LocalGet(v));
                            e.c_i(1);
                            e.op(I::I32Add);
                        },
                    );
                    e.op(I::LocalSet(v));
                    e.op(I::End);
                    e.edge_flag(inst, 1, down);
                    e.op(I::If(BlockType::Empty));
                    e.op(I::LocalGet(v));
                    e.op(I::LocalGet(lo));
                    e.op(I::I32LeS);
                    e.op(I::LocalGet(v));
                    e.op(I::LocalGet(hi));
                    e.op(I::I32GtS);
                    e.op(I::I32Or);
                    e.choose(
                        Ty::I,
                        |e| e.op(I::LocalGet(hi)),
                        |e| {
                            e.op(I::LocalGet(v));
                            e.c_i(1);
                            e.op(I::I32Sub);
                        },
                    );
                    e.op(I::LocalSet(v));
                    e.op(I::End);
                }
                e.op(I::LocalGet(v));
            },
        );
    }

    /// The flag of input `i` rose since the last scan (`state` keeps the last value).
    fn edge_flag(&mut self, inst: &Instance, i: usize, state: u32) {
        self.flag(inst, i);
        self.op(I::GlobalGet(state));
        self.op(I::I32Eqz);
        self.op(I::I32And);
    }

    /// `local += delta`.
    fn add_local(&mut self, local: u32, delta: i32) {
        self.op(I::LocalGet(local));
        self.c_i(delta);
        self.op(I::I32Add);
        self.op(I::LocalSet(local));
    }

    /// Emits the block; the value of type `Ty` it leaves on the stack is output 0.
    pub(super) fn block(&mut self, inst: &Instance) -> Result<(), WasmError> {
        // Widgets, menu items and the menu are served by the display they belong to.
        if super::display::is_inert(&inst.block.kind) || super::lora::is_inert(&inst.block.kind) {
            return Ok(());
        }
        if self.hardware_block(inst)? {
            return Ok(());
        }
        // Blocks of an array of strings take their texts from the element memory, not as signals.
        if self.text_array_block(inst)? {
            return Ok(());
        }
        let has_string = inst.inputs.values().any(|i| i.ty == SignalType::String)
            || inst
                .outputs
                .values()
                .any(|&s| self.program.signals[s].ty == SignalType::String);
        if has_string {
            return Err(self.unsupported(inst, "строки в этом блоке пока не поддержаны в модулях"));
        }
        if self.struct_block(inst)? {
            return Ok(());
        }
        if self.array_block(inst)? {
            return Ok(());
        }
        let kind = inst.block.kind.as_str();
        if let Some(code) = crab_blocks::wasm_block(kind) {
            let ty = code(&mut BlockEmit { e: self, inst })
                .map_err(|why| self.unsupported(inst, &why))?;
            if let Some(ty) = ty {
                if inst.lib.def.outputs.is_empty() {
                    self.op(I::Drop);
                } else {
                    self.set_out(inst, 0, ty.into());
                }
            }
            return Ok(());
        }
        let ty = match kind {
            "and" => {
                self.fold_flags(inst, I::I32And, 1);
                Ty::I
            }
            "or" => {
                self.fold_flags(inst, I::I32Or, 0);
                Ty::I
            }
            "xor" => {
                self.fold_flags(inst, I::I32Xor, 0);
                Ty::I
            }
            "not" => {
                self.flag(inst, 0);
                self.op(I::I32Eqz);
                Ty::I
            }
            "rs_trigger" | "sr_trigger" => {
                // rs: reset wins; sr: set wins. The output keeps its value otherwise.
                let (first, second) = if kind == "rs_trigger" { (1, 0) } else { (0, 1) };
                let (first_value, second_value) =
                    if kind == "rs_trigger" { (0, 1) } else { (1, 0) };
                self.flag(inst, first);
                self.choose(
                    Ty::I,
                    |e| e.c_i(first_value),
                    |e| {
                        e.flag(inst, second);
                        e.choose(
                            Ty::I,
                            |e| e.c_i(second_value),
                            |e| {
                                e.out_get(inst, 0);
                            },
                        );
                    },
                );
                Ty::I
            }
            "hysteresis" => {
                let (x, on, off) = (self.tmp_f(), self.tmp_f(), self.tmp_f());
                self.input_as(inst, 0, Ty::F);
                self.op(I::LocalSet(x));
                self.param_as(inst, 0, Ty::F);
                self.op(I::LocalSet(on));
                self.param_as(inst, 1, Ty::F);
                self.op(I::LocalSet(off));
                let get = |e: &mut Self, l: u32| e.op(I::LocalGet(l));
                // Comparison direction depends on which threshold is higher.
                let band = |e: &mut Self, hi_on: bool| {
                    // set when x crosses `on`, reset when it crosses `off`
                    get(e, x);
                    get(e, on);
                    e.op(if hi_on { I::F32Ge } else { I::F32Le });
                    e.choose(
                        Ty::I,
                        |e| e.c_i(1),
                        |e| {
                            get(e, x);
                            get(e, off);
                            e.op(if hi_on { I::F32Le } else { I::F32Ge });
                            e.choose(
                                Ty::I,
                                |e| e.c_i(0),
                                |e| {
                                    e.out_get(inst, 0);
                                },
                            );
                        },
                    );
                };
                get(self, on);
                get(self, off);
                self.op(I::F32Ge);
                self.choose(Ty::I, |e| band(e, true), |e| band(e, false));
                Ty::I
            }
            "compare" => {
                let mode = self.const_param(inst, 0)? as i64;
                let w = self.input_ty(inst, 0).widen(self.input_ty(inst, 1));
                self.input_as(inst, 0, w);
                self.input_as(inst, 1, w);
                self.compare(w, mode);
                Ty::I
            }
            "add" | "sub" | "mul" => {
                let w = self.input_ty(inst, 0).widen(self.input_ty(inst, 1));
                self.input_as(inst, 0, w);
                self.input_as(inst, 1, w);
                self.op(match (kind, w) {
                    ("add", Ty::I) => I::I32Add,
                    ("add", Ty::F) => I::F32Add,
                    ("sub", Ty::I) => I::I32Sub,
                    ("sub", Ty::F) => I::F32Sub,
                    (_, Ty::I) => I::I32Mul,
                    (_, Ty::F) => I::F32Mul,
                });
                w
            }
            "min" | "max" => {
                let w = self.input_ty(inst, 0).widen(self.input_ty(inst, 1));
                self.input_as(inst, 0, w);
                self.input_as(inst, 1, w);
                self.pick(w, kind == "max");
                w
            }
            "div" => {
                // Always `float`; a zero divisor gives 0.
                let (a, b) = (self.tmp_f(), self.tmp_f());
                self.input_as(inst, 0, Ty::F);
                self.op(I::LocalSet(a));
                self.input_as(inst, 1, Ty::F);
                self.op(I::LocalSet(b));
                self.op(I::LocalGet(b));
                self.c_f(0.0);
                self.op(I::F32Ne);
                self.choose(
                    Ty::F,
                    |e| {
                        e.op(I::LocalGet(a));
                        e.op(I::LocalGet(b));
                        e.op(I::F32Div);
                    },
                    |e| e.c_f(0.0),
                );
                Ty::F
            }
            "mod" => {
                let w = self.input_ty(inst, 0).widen(self.input_ty(inst, 1));
                let (a, b) = (self.tmp(w), self.tmp(w));
                self.input_as(inst, 0, w);
                self.op(I::LocalSet(a));
                self.input_as(inst, 1, w);
                self.op(I::LocalSet(b));
                self.op(I::LocalGet(b));
                self.flagify(w);
                self.choose(
                    w,
                    |e| {
                        if w == Ty::I {
                            e.op(I::LocalGet(a));
                            e.op(I::LocalGet(b));
                            e.op(I::I32RemS);
                        } else {
                            // fmod by the master (`crab.math`, op 4): no `f64` in the module.
                            e.c_i(4);
                            e.op(I::LocalGet(a));
                            e.op(I::LocalGet(b));
                            e.hw_call(HW_MATH);
                        }
                    },
                    |e| e.c(w, 0.0),
                );
                w
            }
            "limit" => {
                let tx = self.input_ty(inst, 0);
                let w = tx
                    .widen(self.param_ty(inst, 0))
                    .widen(self.param_ty(inst, 1));
                let (lo, hi) = (self.tmp(w), self.tmp(w));
                self.param_as(inst, 0, w);
                self.param_as(inst, 1, w);
                self.pick(w, false);
                self.op(I::LocalSet(lo));
                self.param_as(inst, 0, w);
                self.param_as(inst, 1, w);
                self.pick(w, true);
                self.op(I::LocalSet(hi));
                self.input_as(inst, 0, w);
                self.op(I::LocalGet(lo));
                self.pick(w, true);
                self.op(I::LocalGet(hi));
                self.pick(w, false);
                self.coerce(w, tx);
                tx
            }
            "scale" => {
                let (in_min, in_max, out_min, out_max, span, y) = (
                    self.tmp_f(),
                    self.tmp_f(),
                    self.tmp_f(),
                    self.tmp_f(),
                    self.tmp_f(),
                    self.tmp_f(),
                );
                for (i, l) in [in_min, in_max, out_min, out_max].into_iter().enumerate() {
                    self.param_as(inst, i, Ty::F);
                    self.op(I::LocalSet(l));
                }
                self.op(I::LocalGet(in_max));
                self.op(I::LocalGet(in_min));
                self.op(I::F32Sub);
                self.op(I::LocalSet(span));
                self.op(I::LocalGet(span));
                self.c_f(0.0);
                self.op(I::F32Ne);
                self.choose(
                    Ty::F,
                    |e| {
                        e.op(I::LocalGet(out_min));
                        e.input_as(inst, 0, Ty::F);
                        e.op(I::LocalGet(in_min));
                        e.op(I::F32Sub);
                        e.op(I::LocalGet(out_max));
                        e.op(I::LocalGet(out_min));
                        e.op(I::F32Sub);
                        e.op(I::F32Mul);
                        e.op(I::LocalGet(span));
                        e.op(I::F32Div);
                        e.op(I::F32Add);
                    },
                    |e| e.op(I::LocalGet(out_min)),
                );
                self.op(I::LocalSet(y));
                // Optional clamp to the output range (parameter 4):
                // `y < lo ? lo : y > hi ? hi : y` with lo = min(out_min, out_max), hi = max(..).
                let (lo, hi) = (self.tmp_f(), self.tmp_f());
                for (l, greater) in [(lo, false), (hi, true)] {
                    self.op(I::LocalGet(out_min));
                    self.op(I::LocalGet(out_max));
                    self.pick(Ty::F, greater);
                    self.op(I::LocalSet(l));
                }
                self.op(I::LocalGet(lo));
                self.op(I::LocalGet(hi));
                self.op(I::LocalGet(y));
                self.op(I::LocalGet(y));
                self.op(I::LocalGet(hi));
                self.op(I::F32Gt);
                self.op(I::Select);
                self.op(I::LocalGet(y));
                self.op(I::LocalGet(lo));
                self.op(I::F32Lt);
                self.op(I::Select);
                self.op(I::LocalGet(y));
                self.param_flag(inst, 4);
                self.op(I::Select);
                Ty::F
            }
            "t_trigger" => {
                let prev = self.state_i();
                self.flag(inst, 1);
                self.choose(
                    Ty::I,
                    |e| e.c_i(0),
                    |e| {
                        e.flag(inst, 0);
                        e.op(I::GlobalGet(prev));
                        e.op(I::I32Eqz);
                        e.op(I::I32And);
                        e.choose(
                            Ty::I,
                            |e| {
                                e.out_get(inst, 0);
                                e.op(I::I32Eqz);
                            },
                            |e| {
                                e.out_get(inst, 0);
                            },
                        );
                    },
                );
                self.flag(inst, 0);
                self.op(I::GlobalSet(prev));
                Ty::I
            }
            "rising_edge" | "falling_edge" => {
                let prev = self.state_i();
                let n = self.tmp_i();
                self.flag(inst, 0);
                self.op(I::LocalSet(n));
                if kind == "rising_edge" {
                    self.op(I::LocalGet(n));
                    self.op(I::GlobalGet(prev));
                    self.op(I::I32Eqz);
                } else {
                    self.op(I::LocalGet(n));
                    self.op(I::I32Eqz);
                    self.op(I::GlobalGet(prev));
                }
                self.op(I::I32And);
                self.op(I::LocalGet(n));
                self.op(I::GlobalSet(prev));
                Ty::I
            }
            "timer_on" => {
                let (running, start) = (self.state_i(), self.state_i());
                self.flag(inst, 0);
                self.choose(
                    Ty::I,
                    |e| {
                        e.op(I::GlobalGet(running));
                        e.op(I::I32Eqz);
                        e.op(I::If(BlockType::Empty));
                        e.c_i(1);
                        e.op(I::GlobalSet(running));
                        e.op(I::GlobalGet(GLOBAL_NOW));
                        e.op(I::GlobalSet(start));
                        e.op(I::End);
                        // The elapsed time stops at 2^31 ms so the u32 clock cannot wrap it back
                        // to 0 (49.7 days); a delay changed on the fly still counts as before.
                        e.since(start);
                        e.c_i(i32::MAX);
                        e.op(I::I32GtU);
                        e.op(I::If(BlockType::Empty));
                        e.op(I::GlobalGet(GLOBAL_NOW));
                        e.c_i(i32::MAX);
                        e.op(I::I32Sub);
                        e.op(I::GlobalSet(start));
                        e.op(I::End);
                        e.since(start);
                        e.param_ms(inst, 0);
                        e.op(I::I32GeU);
                    },
                    |e| {
                        e.c_i(0);
                        e.op(I::GlobalSet(running));
                        e.c_i(0);
                    },
                );
                Ty::I
            }
            "timer_off" => {
                let (on, off_at) = (self.state_i(), self.state_i());
                self.flag(inst, 0);
                self.choose(
                    Ty::I,
                    |e| {
                        e.c_i(1);
                        e.op(I::GlobalSet(on));
                        e.c_i(1);
                    },
                    |e| {
                        e.op(I::GlobalGet(on));
                        e.op(I::If(BlockType::Empty));
                        e.c_i(0);
                        e.op(I::GlobalSet(on));
                        e.op(I::GlobalGet(GLOBAL_NOW));
                        e.op(I::GlobalSet(off_at));
                        e.op(I::End);
                        e.out_get(inst, 0);
                        e.c_i(0);
                        e.op(I::I32Ne);
                        e.since(off_at);
                        e.param_ms(inst, 0);
                        e.op(I::I32LtU);
                        e.op(I::I32And);
                    },
                );
                Ty::I
            }
            "pulse" => {
                let (prev, active, start) = (self.state_i(), self.state_i(), self.state_i());
                let n = self.tmp_i();
                self.flag(inst, 0);
                self.op(I::LocalSet(n));
                self.op(I::LocalGet(n));
                self.op(I::GlobalGet(prev));
                self.op(I::I32Eqz);
                self.op(I::I32And);
                self.op(I::GlobalGet(active));
                self.op(I::I32Eqz);
                self.op(I::I32And);
                self.op(I::If(BlockType::Empty));
                self.c_i(1);
                self.op(I::GlobalSet(active));
                self.op(I::GlobalGet(GLOBAL_NOW));
                self.op(I::GlobalSet(start));
                self.op(I::End);
                self.op(I::LocalGet(n));
                self.op(I::GlobalSet(prev));
                self.op(I::GlobalGet(active));
                self.since(start);
                self.param_ms(inst, 0);
                self.op(I::I32GeU);
                self.op(I::I32And);
                self.op(I::If(BlockType::Empty));
                self.c_i(0);
                self.op(I::GlobalSet(active));
                self.op(I::End);
                self.op(I::GlobalGet(active));
                Ty::I
            }
            "generator"
                if matches!(
                    inst.params.get("single_cycle"),
                    Some(ParamValue::Bool(true))
                ) =>
            {
                let (start, running, high) = (self.state_i(), self.state_i(), self.state_i());
                let (period, elapsed) = (self.tmp_i(), self.tmp_i());
                self.flag(inst, 0);
                self.op(I::If(BlockType::Empty));
                // A zero input period means one millisecond.
                self.param_ms(inst, 3);
                self.op(I::LocalTee(period));
                self.op(I::LocalGet(period));
                self.op(I::I32Eqz);
                self.op(I::I32Or);
                self.op(I::LocalSet(period));
                self.op(I::GlobalGet(running));
                self.op(I::If(BlockType::Empty));
                self.op(I::GlobalGet(GLOBAL_NOW));
                self.op(I::GlobalGet(start));
                self.op(I::I32Sub);
                self.op(I::LocalTee(elapsed));
                self.op(I::LocalGet(period));
                self.op(I::I32GeU);
                self.op(I::If(BlockType::Empty));
                // Keep the phase after a late scan.
                self.op(I::GlobalGet(GLOBAL_NOW));
                self.op(I::LocalGet(elapsed));
                self.op(I::LocalGet(period));
                self.op(I::I32RemU);
                self.op(I::I32Sub);
                self.op(I::GlobalSet(start));
                self.op(I::GlobalGet(high));
                self.op(I::I32Eqz);
                self.op(I::GlobalSet(high));
                self.op(I::Else);
                self.c_i(0);
                self.op(I::GlobalSet(high));
                self.op(I::End);
                self.op(I::Else);
                self.op(I::GlobalGet(GLOBAL_NOW));
                self.op(I::GlobalSet(start));
                self.c_i(1);
                self.op(I::GlobalSet(running));
                self.c_i(1);
                self.op(I::GlobalSet(high));
                self.op(I::End);
                self.op(I::Else);
                self.c_i(0);
                self.op(I::GlobalSet(running));
                self.c_i(0);
                self.op(I::GlobalSet(high));
                self.op(I::End);
                self.op(I::GlobalGet(high));
                Ty::I
            }
            "generator" => {
                // Deadline form (`specs/generator-deadline`): one subtraction and one compare per
                // scan; the division happens only when a scan skipped more than one phase.
                // Zeroed state means "running since time 0" (as the old formula measured from 0).
                let (start, ph, idle) = (self.state_i(), self.state_i(), self.state_i());
                let (on, off, len, d, r, period) = (
                    self.tmp_i(),
                    self.tmp_i(),
                    self.tmp_i(),
                    self.tmp_i(),
                    self.tmp_i(),
                    self.tmp_i(),
                );
                self.flag(inst, 0);
                self.choose(
                    Ty::I,
                    |e| {
                        e.param_ms(inst, 0);
                        e.op(I::LocalSet(on));
                        e.param_ms(inst, 1);
                        e.op(I::LocalSet(off));
                        // (re)start after a disable: the first phase is "on" (`ph` is the off flag)
                        e.op(I::GlobalGet(idle));
                        e.op(I::If(BlockType::Empty));
                        e.c_i(0);
                        e.op(I::GlobalSet(idle));
                        e.c_i(0);
                        e.op(I::GlobalSet(ph));
                        e.op(I::GlobalGet(GLOBAL_NOW));
                        e.op(I::GlobalSet(start));
                        e.op(I::End);
                        // len = length of the current phase
                        e.op(I::LocalGet(off));
                        e.op(I::LocalGet(on));
                        e.op(I::GlobalGet(ph));
                        e.op(I::Select);
                        e.op(I::LocalSet(len));
                        e.since(start);
                        e.op(I::LocalSet(d));
                        e.op(I::LocalGet(d));
                        e.op(I::LocalGet(len));
                        e.op(I::I32GeU);
                        e.op(I::If(BlockType::Empty));
                        // d - len < length of the other phase (= on + off - len): switch once
                        e.op(I::LocalGet(d));
                        e.op(I::LocalGet(len));
                        e.op(I::I32Sub);
                        e.op(I::LocalGet(on));
                        e.op(I::LocalGet(off));
                        e.op(I::I32Add);
                        e.op(I::LocalGet(len));
                        e.op(I::I32Sub);
                        e.op(I::I32LtU);
                        e.op(I::If(BlockType::Empty));
                        e.op(I::GlobalGet(ph));
                        e.c_i(1);
                        e.op(I::I32Xor);
                        e.op(I::GlobalSet(ph));
                        e.op(I::GlobalGet(start));
                        e.op(I::LocalGet(len));
                        e.op(I::I32Add);
                        e.op(I::GlobalSet(start));
                        e.op(I::Else);
                        // catch up: period = max(on + off, 1), r = d % period
                        e.op(I::LocalGet(on));
                        e.op(I::LocalGet(off));
                        e.op(I::I32Add);
                        e.op(I::LocalSet(period));
                        e.c_i(1);
                        e.op(I::LocalGet(period));
                        e.op(I::LocalGet(period));
                        e.op(I::I32Eqz);
                        e.op(I::Select);
                        e.op(I::LocalSet(period));
                        e.op(I::LocalGet(d));
                        e.op(I::LocalGet(period));
                        e.op(I::I32RemU);
                        e.op(I::LocalSet(r));
                        e.op(I::LocalGet(r));
                        e.op(I::LocalGet(len));
                        e.op(I::I32LtU);
                        e.op(I::If(BlockType::Empty));
                        e.op(I::GlobalGet(GLOBAL_NOW));
                        e.op(I::LocalGet(r));
                        e.op(I::I32Sub);
                        e.op(I::GlobalSet(start));
                        e.op(I::Else);
                        e.op(I::GlobalGet(ph));
                        e.c_i(1);
                        e.op(I::I32Xor);
                        e.op(I::GlobalSet(ph));
                        e.op(I::GlobalGet(GLOBAL_NOW));
                        e.op(I::LocalGet(r));
                        e.op(I::LocalGet(len));
                        e.op(I::I32Sub);
                        e.op(I::I32Sub);
                        e.op(I::GlobalSet(start));
                        e.op(I::End);
                        e.op(I::End);
                        e.op(I::End);
                        // out = on phase and a non-empty on time
                        e.op(I::GlobalGet(ph));
                        e.op(I::I32Eqz);
                        e.op(I::LocalGet(on));
                        e.c_i(0);
                        e.op(I::I32Ne);
                        e.op(I::I32And);
                    },
                    |e| {
                        e.c_i(1);
                        e.op(I::GlobalSet(idle));
                        e.c_i(0);
                    },
                );
                Ty::I
            }
            "debounce" => {
                let (last, changed) = (self.state_i(), self.state_i());
                let n = self.tmp_i();
                self.flag(inst, 0);
                self.op(I::LocalSet(n));
                self.op(I::LocalGet(n));
                self.op(I::GlobalGet(last));
                self.op(I::I32Ne);
                self.op(I::If(BlockType::Empty));
                self.op(I::LocalGet(n));
                self.op(I::GlobalSet(last));
                self.op(I::GlobalGet(GLOBAL_NOW));
                self.op(I::GlobalSet(changed));
                self.op(I::End);
                self.since(changed);
                self.param_ms(inst, 0);
                self.op(I::I32GeU);
                self.choose(
                    Ty::I,
                    |e| e.op(I::GlobalGet(last)),
                    |e| {
                        e.out_get(inst, 0);
                    },
                );
                Ty::I
            }
            "counter" => {
                // The mode is a constant: `count` (0) emits the plain counter, as before.
                let mode = self.const_param(inst, 0)? as i64;
                let (up, down) = (self.state_i(), self.state_i());
                if mode == 1 || mode == 2 {
                    self.counter_range(inst, mode == 2, up, down);
                } else {
                    self.flag(inst, 2);
                    self.choose(
                        Ty::I,
                        |e| e.c_i(0),
                        |e| {
                            e.out_get(inst, 0);
                            e.flag(inst, 0);
                            e.op(I::GlobalGet(up));
                            e.op(I::I32Eqz);
                            e.op(I::I32And);
                            e.op(I::I32Add);
                            e.flag(inst, 1);
                            e.op(I::GlobalGet(down));
                            e.op(I::I32Eqz);
                            e.op(I::I32And);
                            e.op(I::I32Sub);
                        },
                    );
                }
                self.flag(inst, 0);
                self.op(I::GlobalSet(up));
                self.flag(inst, 1);
                self.op(I::GlobalSet(down));
                Ty::I
            }
            "constant" => self.param(inst, 0),
            "switch" => {
                let w = self.input_ty(inst, 1).widen(self.input_ty(inst, 2));
                self.input_as(inst, 2, w);
                self.input_as(inst, 1, w);
                self.flag(inst, 0);
                self.op(I::Select);
                w
            }
            "mux" => {
                let count = inst
                    .lib
                    .def
                    .inputs
                    .iter()
                    .skip(1)
                    .filter(|p| inst.inputs.contains_key(p.name.as_str()))
                    .count()
                    .max(1);
                let w = (1..=count).fold(Ty::I, |t, j| t.widen(self.input_ty(inst, j)));
                let s = self.tmp_i();
                let r = self.tmp(w);
                self.input_as(inst, 0, Ty::I);
                self.c_i(0);
                self.pick(Ty::I, true);
                self.op(I::LocalSet(s));
                self.input_as(inst, count, w);
                self.op(I::LocalSet(r));
                for j in (0..count - 1).rev() {
                    self.input_as(inst, 1 + j, w);
                    self.op(I::LocalGet(r));
                    self.op(I::LocalGet(s));
                    self.c_i((j + 1) as i32);
                    self.op(I::I32LtS);
                    self.op(I::Select);
                    self.op(I::LocalSet(r));
                }
                self.op(I::LocalGet(r));
                w
            }
            "float_to_int" => {
                // Same as the sketch: `roundf` (half away from zero), `floorf`, `ceilf` or a
                // cut; the result saturates and NaN is 0.
                if self.input_ty(inst, 0) == Ty::I {
                    self.input_as(inst, 0, Ty::I);
                    self.set_out(inst, 0, Ty::I);
                    return Ok(());
                }
                let mode = inst
                    .params
                    .get("mode")
                    .map_or(0.0, |v| num(v, ParamKind::Int)) as i64;
                self.input_as(inst, 0, Ty::F);
                match mode {
                    0 => {
                        // Half away from zero in `f32` only: t = trunc(x); the difference
                        // |x - t| is exact; add copysign(1, x) when it is at least a half.
                        let x = self.tmp_f();
                        let t = self.tmp_f();
                        self.op(I::LocalSet(x));
                        self.op(I::LocalGet(x));
                        self.op(I::F32Trunc);
                        self.op(I::LocalSet(t));
                        self.op(I::LocalGet(t));
                        self.c_f(1.0);
                        self.op(I::LocalGet(x));
                        self.op(I::F32Copysign);
                        self.c_f(0.0);
                        self.op(I::LocalGet(x));
                        self.op(I::LocalGet(t));
                        self.op(I::F32Sub);
                        self.op(I::F32Abs);
                        self.c_f(0.5);
                        self.op(I::F32Ge);
                        self.op(I::Select);
                        self.op(I::F32Add);
                        self.op(I::I32TruncSatF32S);
                    }
                    1 => {
                        self.op(I::F32Floor);
                        self.coerce(Ty::F, Ty::I);
                    }
                    2 => {
                        self.op(I::F32Ceil);
                        self.coerce(Ty::F, Ty::I);
                    }
                    _ => self.coerce(Ty::F, Ty::I),
                }
                Ty::I
            }
            "int_to_float" => {
                self.input_as(inst, 0, Ty::F);
                Ty::F
            }
            "var_get" => {
                let name = inst.block.var_name().unwrap_or_default().to_owned();
                self.var_read(&name)
            }
            "var_set" => {
                let name = inst.block.var_name().unwrap_or_default().to_owned();
                let enable = inst
                    .lib
                    .def
                    .inputs
                    .get(1)
                    .is_some_and(|p| inst.inputs.contains_key(p.name.as_str()));
                if enable {
                    self.flag(inst, 1);
                    self.op(I::If(BlockType::Empty));
                }
                let from = self.input(inst, 0);
                if inst.block.write_on_change() {
                    let ty = self.var_ty(&name);
                    self.coerce(from, ty);
                    let current = self.tmp(ty);
                    let previous = self.global(ty, &ParamValue::Int(0));
                    let initialized = self.state_i();
                    self.op(I::LocalTee(current));
                    self.op(I::GlobalGet(previous));
                    self.op(if ty == Ty::F { I::F32Ne } else { I::I32Ne });
                    self.op(I::GlobalGet(initialized));
                    self.op(I::I32Eqz);
                    self.op(I::I32Or);
                    self.op(I::If(BlockType::Empty));
                    self.c_i(1);
                    self.op(I::GlobalSet(initialized));
                    self.op(I::LocalGet(current));
                    self.op(I::GlobalSet(previous));
                    self.op(I::LocalGet(current));
                    self.var_write(&name, ty);
                    self.op(I::End);
                } else {
                    self.var_write(&name, from);
                }
                if enable {
                    self.op(I::End);
                }
                return Ok(());
            }
            _ => {
                if self.user_block(inst)? {
                    return Ok(());
                }
                let reason = if inst.lib.def.info.kind.is_empty() {
                    "блок пока нельзя выразить в модуле"
                } else {
                    "блок пока не поддержан в модулях"
                };
                return Err(self.unsupported(inst, reason));
            }
        };
        if inst.lib.def.outputs.is_empty() {
            self.op(I::Drop);
        } else {
            self.set_out(inst, 0, ty);
        }
        Ok(())
    }
}
