//! Explicitly writable NCMD metric. No received value until the master reports a real command.
use super::text::{A, STR_CAP};
use super::*;

impl Emitter<'_, '_> {
    pub(super) fn sparkplug_command(&mut self, inst: &Instance) -> Result<bool, WasmError> {
        if inst.block.kind != "sparkplug_command" {
            return Ok(false);
        }
        self.extras.insert("sparkplug");
        self.extras.insert("sparkplug_ncmd");
        let kind = self.named_param(inst, "datatype")?;
        if !(0..=3).contains(&kind) || inst.param_vars.contains_key("datatype") {
            return Err(
                self.unsupported(inst, "Тип команды Sparkplug должен быть задан в свойствах")
            );
        }
        let text = self.text_param(inst, "name");
        if text.is_empty()
            || text.len() > 32
            || text.contains('\0')
            || matches!(text.as_str(), "Node Control/Rebirth" | "bdSeq")
            || inst.param_vars.contains_key("name")
        {
            return Err(
                self.unsupported(inst, "Имя команды Sparkplug: от 1 до 32 байт, не служебное")
            );
        }
        let name = self.const_str(text.as_bytes());
        let (slot, asked, valid) = (self.state_i(), self.state_i(), self.state_i());
        self.op(I::GlobalGet(asked));
        self.op(I::I32Eqz);
        self.op(I::If(BlockType::Empty));
        self.net_call4(36, [name.ptr(), name.len(), A::C(kind), A::C(0)]);
        self.op(I::GlobalSet(slot));
        self.c_i(1);
        self.op(I::GlobalSet(asked));
        self.op(I::End);

        let out = self.out_buf(inst, "value_text");
        let capacity = if kind == 3 { STR_CAP } else { 4 };
        let ptr = if kind == 3 {
            out.map(|b| b.ptr).unwrap_or_else(|| self.alloc(capacity))
        } else {
            self.alloc(capacity)
        };
        let n = self.tmp_i();
        self.net_call4(
            37,
            [A::G(slot), A::C(ptr as i32), A::C(capacity as i32), A::C(0)],
        );
        self.op(I::LocalSet(n));
        self.op(I::LocalGet(n));
        self.c_i(0);
        self.op(I::I32GeS);
        self.op(I::If(BlockType::Empty));
        match kind {
            0 | 1 => {
                self.c_i(ptr as i32);
                self.op(I::I32Load(Self::mem_arg(0, 0)));
                self.set_named(
                    inst,
                    if kind == 0 { "value_bool" } else { "value_int" },
                    Ty::I,
                );
            }
            2 => {
                self.c_i(ptr as i32);
                self.op(I::F32Load(Self::mem_arg(0, 0)));
                self.set_named(inst, "value_float", Ty::F);
            }
            3 => {
                if let Some(out) = out {
                    self.op(I::LocalGet(n));
                    self.op(I::GlobalSet(out.len));
                }
            }
            _ => unreachable!(),
        }
        self.c_i(1);
        self.op(I::GlobalSet(valid));
        self.op(I::End);
        self.op(I::LocalGet(n));
        self.c_i(0);
        self.op(I::I32GeS);
        self.set_named(inst, "received", Ty::I);
        self.op(I::GlobalGet(valid));
        self.set_named(inst, "valid", Ty::I);
        Ok(true)
    }
}
