//! Wi-Fi and NTP in modules (`specs/wasm-io/network.md`): the master owns the interface and the
//! SNTP service (`CRAB_NET` in `master.ino`), a module sets them up once and every step writes the
//! radio request and reads the last snapshot through the `net` import.

use crab_core::lan8720::Lan8720;

use super::text::{Buf, A};
use super::*;

impl Emitter<'_, '_> {
    /// `net(op, a, b, c, 0)`; leaves the result on the stack.
    fn net_call(&mut self, op: i32, a: i32, b: A, c: A) {
        self.c_i(op);
        self.c_i(a);
        self.push_arg(b);
        self.push_arg(c);
        self.c_i(0);
        self.hw_call(HW_NET);
    }

    fn net_num(&mut self, code: i32, value: i32) {
        self.net_call(0, code, A::C(value), A::C(0));
        self.op(I::Drop);
    }

    /// A text setting of the master (`ssid`, `ip`...), sent once.
    fn net_text(&mut self, inst: &Instance, code: i32, name: &str) -> Result<(), WasmError> {
        let (ptr, len) = self.setting_text(inst, name)?;
        self.net_call(1, code, ptr, len);
        self.op(I::Drop);
        Ok(())
    }

    /// Pointer and length of a text setting: the constant, or the buffer of the text variable the
    /// parameter is bound to.
    pub(super) fn setting_text(
        &mut self,
        inst: &Instance,
        name: &str,
    ) -> Result<(A, A), WasmError> {
        if let Some(var) = inst.param_vars.get(name) {
            let Some((buf, _)) = self.string_var_buf(var) else {
                return Err(self.unsupported(
                    inst,
                    &format!("параметр «{name}»: переменная «{var}» не текстовая или не найдена"),
                ));
            };
            return Ok((A::C(buf.ptr as i32), A::G(buf.len)));
        }
        let text = self.text_param(inst, name);
        let s = self.const_str(text.as_bytes());
        Ok((A::C(s.ptr as i32), A::C(text.len() as i32)))
    }

    /// Sends again, on every step, the settings taken from variables: the master compares them
    /// with what it applied and re-applies the changed ones.
    pub(super) fn refresh_settings(
        &mut self,
        inst: &Instance,
        items: &[(i32, i32, &str)],
    ) -> Result<(), WasmError> {
        for &(op, code, name) in items {
            if inst.param_vars.contains_key(name) {
                let (ptr, len) = self.setting_text(inst, name)?;
                self.net_call4(op, [A::C(code), ptr, len, A::C(0)]);
                self.op(I::Drop);
            }
        }
        Ok(())
    }

    pub(super) fn net_block(&mut self, inst: &Instance) -> Result<bool, WasmError> {
        match inst.block.kind.as_str() {
            "wifi" => self.wifi_block(inst)?,
            "ethernet" => self.ethernet_block(inst)?,
            "ntp" => self.ntp_block(inst)?,
            "zigbee_join" | "zigbee_on_off" | "zigbee_sensor_probe" => {
                if !self.program.project.zigbee_enabled() {
                    return Ok(true);
                }
                if !self.program.project.has_zigbee_controller() {
                    return Err(self.unsupported(inst, "Zigbee requires ESP32-C6"));
                }
                if inst.block.kind != "zigbee_join"
                    && !self
                        .program
                        .blocks
                        .iter()
                        .any(|b| b.block.kind == "zigbee_join")
                {
                    return Err(
                        self.unsupported(inst, "Zigbee channels require the Zigbee network block")
                    );
                }
                self.zigbee_block(inst)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn zigbee_trigger(&mut self, inst: &Instance) -> u32 {
        let prev = self.state_i();
        let trigger = self.tmp_i();
        self.rising_edge(inst, Self::in_pos(inst, "join"), prev);
        self.op(I::LocalSet(trigger));
        if let Some(reset) = inst.lib.def.inputs.iter().position(|p| p.name == "reset") {
            let armed = self.state_i();
            self.flag(inst, reset);
            self.op(I::If(BlockType::Empty));
            self.op(I::GlobalGet(armed));
            self.op(I::If(BlockType::Empty));
            self.net_call(34, 6, A::C(1), A::C(0));
            self.op(I::Drop);
            self.op(I::End);
            self.op(I::I32Const(0));
            self.op(I::GlobalSet(armed));
            // A simultaneous Join edge is discarded, never deferred until after Reset.
            self.op(I::I32Const(0));
            self.op(I::LocalSet(trigger));
            self.op(I::Else);
            self.op(I::I32Const(1));
            self.op(I::GlobalSet(armed));
            self.op(I::End);
        }
        trigger
    }
    fn zigbee_block(&mut self, inst: &Instance) -> Result<(), WasmError> {
        self.extras.insert("zigbee");
        let virtual_mode = !self.program.project.config.zigbee_device.is_empty();
        let mut address = 0;
        if virtual_mode {
            self.extras.insert("zbvirtual2");
            let ([kinds, low, high], addresses) = self
                .program
                .project
                .zigbee_inventory()
                .map_err(|e| self.unsupported(inst, &e))?;
            if inst.block.kind == "zigbee_join" {
                if self.named_param(inst, "device_profile")? == 2 {
                    return Err(
                        self.unsupported(inst, "Термостат несовместим с виртуальными устройствами")
                    );
                }
                // Register per-endpoint kind overrides before starting the stacks (command 18).
                for block in self
                    .program
                    .blocks
                    .iter()
                    .filter(|b| b.block.kind == "zigbee_on_off")
                {
                    if let Some(&ep_addr) = addresses.get(block.block.id.as_str()) {
                        let dk = self.named_param(block, "device_kind").unwrap_or(0);
                        let ek = match dk {
                            1 => 2,  // plug
                            2 => 4,  // dimmer
                            3 => 5,  // color_light
                            4 => 6,  // plug_meter
                            5 => 11, // switch
                            6 => 13, // relay
                            _ => 1,  // light
                        };
                        self.net_call(34, 28, A::C(ek), A::C(ep_addr));
                        self.op(I::Drop);
                    }
                }
                let trigger = self.zigbee_trigger(inst);
                self.op(I::LocalGet(trigger));
                self.c_i(kinds << 1);
                self.op(I::I32Or);
                self.op(I::LocalSet(trigger));
                self.net_call4(34, [A::C(18), A::L(trigger), A::C(low), A::C(high)]);
                self.op(I::Drop);
                for (name, cmd) in [("joined", 1), ("busy", 2), ("error", 3)] {
                    self.net_call(34, cmd, A::C(0), A::C(0));
                    self.set_named(inst, name, Ty::I);
                }
                return Ok(());
            }
            address = addresses[inst.block.id.as_str()];
            if inst.block.kind == "zigbee_sensor_probe" {
                let profile = self.named_param(inst, "profile")?;
                let v = self.tmp_i();
                match profile {
                    0 => {
                        if self.named_param(inst, "use_temp").unwrap_or(1) != 0 {
                            self.input_as(inst, Self::in_pos(inst, "temp_centi"), Ty::F);
                            self.op(I::F32Const(100.0.into()));
                            self.op(I::F32Mul);
                            self.op(I::F32Nearest);
                            self.op(I::I32TruncSatF32S);
                            self.op(I::LocalSet(v));
                            self.net_call(34, 11, A::L(v), A::C(address));
                            self.op(I::Drop);
                        }
                        if self.named_param(inst, "use_humidity").unwrap_or(0) != 0 {
                            self.input_as(inst, Self::in_pos(inst, "humidity_centi"), Ty::I);
                            self.op(I::LocalSet(v));
                            self.net_call(34, 16, A::L(v), A::C(address));
                            self.op(I::Drop);
                        }
                        if self.named_param(inst, "use_pressure").unwrap_or(0) != 0 {
                            self.input_as(inst, Self::in_pos(inst, "pressure_dkpa"), Ty::I);
                            self.op(I::LocalSet(v));
                            self.net_call(34, 17, A::L(v), A::C(address));
                            self.op(I::Drop);
                        }
                    }
                    1 => {
                        self.flag(inst, Self::in_pos(inst, "open"));
                        self.op(I::LocalSet(v));
                        self.net_call(34, 20, A::L(v), A::C(address));
                        self.op(I::Drop);
                    }
                    2 => {
                        self.flag(inst, Self::in_pos(inst, "motion"));
                        self.op(I::LocalSet(v));
                        self.net_call(34, 19, A::L(v), A::C(address));
                        self.op(I::Drop);
                    }
                    3 => {
                        self.input_as(inst, Self::in_pos(inst, "lux"), Ty::I);
                        self.op(I::LocalSet(v));
                        self.net_call(34, 21, A::L(v), A::C(address));
                        self.op(I::Drop);
                    }
                    4 => {
                        let lo = self
                            .named_param(inst, "therm_min")
                            .unwrap_or(5)
                            .clamp(-40, 100)
                            * 100;
                        let hi = self
                            .named_param(inst, "therm_max")
                            .unwrap_or(40)
                            .clamp(-40, 120)
                            * 100;
                        let packed = (lo & 0xffff) | ((hi & 0xffff) << 16);
                        self.net_call(34, 30, A::C(packed), A::C(address));
                        self.op(I::Drop);
                        self.input_as(inst, Self::in_pos(inst, "temp_centi"), Ty::F);
                        self.op(I::F32Const(100.0.into()));
                        self.op(I::F32Mul);
                        self.op(I::F32Nearest);
                        self.op(I::I32TruncSatF32S);
                        self.op(I::LocalSet(v));
                        self.net_call(34, 11, A::L(v), A::C(address));
                        self.op(I::Drop);
                        let sp_prev = self.state_i();
                        self.input_as(inst, Self::in_pos(inst, "setpoint_centi"), Ty::F);
                        self.op(I::F32Const(100.0.into()));
                        self.op(I::F32Mul);
                        self.op(I::F32Nearest);
                        self.op(I::I32TruncSatF32S);
                        self.op(I::LocalTee(v));
                        self.op(I::GlobalGet(sp_prev));
                        self.op(I::I32Ne);
                        self.op(I::If(BlockType::Empty));
                        self.op(I::LocalGet(v));
                        self.op(I::GlobalSet(sp_prev));
                        self.net_call(34, 25, A::L(v), A::C(address));
                        self.op(I::Drop);
                        self.op(I::End);
                        // Map CrabLogic mode (0=off, 1=heat, 2=cool) -> ZCL SystemMode (0=off, 4=heat, 3=cool).
                        let mode_prev = self.state_i();
                        let mode_raw = self.tmp_i();
                        self.input_as(inst, Self::in_pos(inst, "system_mode"), Ty::I);
                        self.op(I::LocalTee(mode_raw));
                        self.c_i(1);
                        self.op(I::I32Eq);
                        self.op(I::If(BlockType::Result(wasm_encoder::ValType::I32)));
                        self.c_i(4);
                        self.op(I::Else);
                        self.op(I::LocalGet(mode_raw));
                        self.c_i(2);
                        self.op(I::I32Eq);
                        self.op(I::If(BlockType::Result(wasm_encoder::ValType::I32)));
                        self.c_i(3);
                        self.op(I::Else);
                        self.c_i(0);
                        self.op(I::End);
                        self.op(I::End);
                        self.op(I::LocalTee(v));
                        self.op(I::GlobalGet(mode_prev));
                        self.op(I::I32Ne);
                        self.op(I::If(BlockType::Empty));
                        self.op(I::LocalGet(v));
                        self.op(I::GlobalSet(mode_prev));
                        self.net_call(34, 27, A::L(v), A::C(address));
                        self.op(I::Drop);
                        self.op(I::End);
                        self.net_call(34, 24, A::C(0), A::C(address));
                        self.op(I::F32ConvertI32S);
                        self.op(I::F32Const(100.0.into()));
                        self.op(I::F32Div);
                        self.set_named(inst, "setpoint_out", Ty::F);
                        // Map ZCL SystemMode (0=off, 4=heat, 3=cool) -> CrabLogic mode (0, 1, 2).
                        let zcl_mode = self.tmp_i();
                        self.net_call(34, 26, A::C(0), A::C(address));
                        self.op(I::LocalTee(zcl_mode));
                        self.c_i(4);
                        self.op(I::I32Eq);
                        self.op(I::If(BlockType::Result(wasm_encoder::ValType::I32)));
                        self.c_i(1);
                        self.op(I::Else);
                        self.op(I::LocalGet(zcl_mode));
                        self.c_i(3);
                        self.op(I::I32Eq);
                        self.op(I::If(BlockType::Result(wasm_encoder::ValType::I32)));
                        self.c_i(2);
                        self.op(I::Else);
                        self.c_i(0);
                        self.op(I::End);
                        self.op(I::End);
                        self.set_named(inst, "mode_out", Ty::I);
                        // Single load output with hysteresis:
                        // - mode == 4 (Heat): ON when temp < sp - hyst, OFF when temp >= sp + hyst
                        // - mode == 3 (Cool): ON when temp > sp + hyst, OFF when temp <= sp - hyst
                        // - otherwise (Off): false
                        let hyst = self.named_param(inst, "hysteresis_centi").unwrap_or(50);
                        let load_state = self.state_i();
                        let t_cur = self.tmp_i();
                        let sp_cur = self.tmp_i();
                        let m_cur = self.tmp_i();
                        self.input_as(inst, Self::in_pos(inst, "temp_centi"), Ty::F);
                        self.op(I::F32Const(100.0.into()));
                        self.op(I::F32Mul);
                        self.op(I::F32Nearest);
                        self.op(I::I32TruncSatF32S);
                        self.op(I::LocalSet(t_cur));
                        self.net_call(34, 24, A::C(0), A::C(address));
                        self.op(I::LocalSet(sp_cur));
                        self.net_call(34, 26, A::C(0), A::C(address));
                        self.op(I::LocalTee(m_cur));
                        self.c_i(4);
                        self.op(I::I32Eq);
                        self.op(I::If(BlockType::Empty));
                        self.op(I::LocalGet(t_cur));
                        self.op(I::LocalGet(sp_cur));
                        self.c_i(hyst);
                        self.op(I::I32Sub);
                        self.op(I::I32LtS);
                        self.op(I::If(BlockType::Empty));
                        self.c_i(1);
                        self.op(I::GlobalSet(load_state));
                        self.op(I::End);
                        self.op(I::LocalGet(t_cur));
                        self.op(I::LocalGet(sp_cur));
                        self.c_i(hyst);
                        self.op(I::I32Add);
                        self.op(I::I32GeS);
                        self.op(I::If(BlockType::Empty));
                        self.c_i(0);
                        self.op(I::GlobalSet(load_state));
                        self.op(I::End);
                        self.op(I::Else);
                        self.op(I::LocalGet(m_cur));
                        self.c_i(3);
                        self.op(I::I32Eq);
                        self.op(I::If(BlockType::Empty));
                        self.op(I::LocalGet(t_cur));
                        self.op(I::LocalGet(sp_cur));
                        self.c_i(hyst);
                        self.op(I::I32Add);
                        self.op(I::I32GtS);
                        self.op(I::If(BlockType::Empty));
                        self.c_i(1);
                        self.op(I::GlobalSet(load_state));
                        self.op(I::End);
                        self.op(I::LocalGet(t_cur));
                        self.op(I::LocalGet(sp_cur));
                        self.c_i(hyst);
                        self.op(I::I32Sub);
                        self.op(I::I32LeS);
                        self.op(I::If(BlockType::Empty));
                        self.c_i(0);
                        self.op(I::GlobalSet(load_state));
                        self.op(I::End);
                        self.op(I::Else);
                        self.c_i(0);
                        self.op(I::GlobalSet(load_state));
                        self.op(I::End);
                        self.op(I::End);
                        self.op(I::GlobalGet(load_state));
                        self.set_named(inst, "heat_out", Ty::I);
                    }
                    5 => {
                        let act_prev = self.state_i();
                        self.input_as(inst, Self::in_pos(inst, "action"), Ty::I);
                        self.op(I::LocalTee(v));
                        self.op(I::GlobalGet(act_prev));
                        self.op(I::I32Ne);
                        self.op(I::If(BlockType::Empty));
                        self.op(I::LocalGet(v));
                        self.op(I::GlobalSet(act_prev));
                        self.net_call(34, 29, A::L(v), A::C(address));
                        self.op(I::Drop);
                        self.op(I::End);
                    }
                    6 => {
                        self.input_as(inst, Self::in_pos(inst, "power_w"), Ty::I);
                        self.op(I::LocalSet(v));
                        self.net_call(34, 22, A::L(v), A::C(address));
                        self.op(I::Drop);
                        self.input_as(inst, Self::in_pos(inst, "energy_wh"), Ty::I);
                        self.op(I::LocalSet(v));
                        self.net_call(34, 23, A::L(v), A::C(address));
                        self.op(I::Drop);
                    }
                    _ => return Err(self.unsupported(inst, "Invalid Zigbee sensor profile")),
                }
                return Ok(());
            }
        }
        if inst.block.kind == "zigbee_join" {
            let trigger = self.zigbee_trigger(inst);
            // The network block can be in another module. Pass the project-wide inventory
            // atomically with startup so legacy modules never change their descriptor.
            let mut sensor_mask = 0;
            for block in self
                .program
                .blocks
                .iter()
                .filter(|b| b.block.kind == "zigbee_sensor_probe")
            {
                let profile = self.named_param(block, "profile")?;
                let slot = self.named_param(block, "slot")?;
                if !(0..=2).contains(&profile) || !(1..=2).contains(&slot) {
                    return Err(self.unsupported(block, "Invalid Zigbee sensor profile or slot"));
                }
                let bit = if profile < 2 {
                    2 * profile + slot - 1
                } else {
                    6 + slot - 1
                };
                sensor_mask |= 1 << bit;
            }
            let device = self.named_param(inst, "device_profile")?;
            if device == 1 {
                if sensor_mask == 0
                    || sensor_mask & !3 != 0
                    || self
                        .program
                        .blocks
                        .iter()
                        .any(|b| b.block.kind == "zigbee_on_off")
                {
                    return Err(self.unsupported(inst, "Профиль датчика температуры требует термодатчик; блоки Вкл/Выкл, открытия и движения несовместимы"));
                }
                self.extras.insert("zbprofile1");
            } else if device == 2 {
                if self
                    .program
                    .blocks
                    .iter()
                    .any(|b| b.block.kind == "zigbee_on_off")
                {
                    return Err(self.unsupported(
                        inst,
                        "Термостат несовместим с блоком Вкл/Выкл на одном endpoint 10",
                    ));
                }
                self.extras.insert("zbtherm1");
            } else if device != 0 {
                return Err(self.unsupported(inst, "Неизвестный профиль Zigbee"));
            }
            if sensor_mask != 0 {
                self.extras.insert("zbsensorcfg1");
            }
            let selection = sensor_mask | (device << 4);
            if device == 2 {
                let lo = self.named_param(inst, "therm_min")?;
                let hi = self.named_param(inst, "therm_max")?;
                if !(500..=6500).contains(&lo) || !(lo..=6500).contains(&hi) {
                    return Err(self.unsupported(
                        inst,
                        "Уставка Zigbee: минимум ≤ максимум, оба в пределах 5–65 °C",
                    ));
                }
                self.net_call4(
                    34,
                    [
                        A::C(0),
                        A::L(trigger),
                        A::C(selection),
                        A::C(lo | (hi << 16)),
                    ],
                );
            } else {
                self.net_call(34, 0, A::L(trigger), A::C(selection));
            }
            self.op(I::Drop);
            if device == 2 {
                let local = "therm_local_setpoint";
                let has_source = inst.inputs.get(local).is_some_and(|input| {
                    matches!(
                        &input.source,
                        crate::program::Source::Signal { .. } | crate::program::Source::Var(_)
                    )
                });
                if self.named_param(inst, "therm_share_setpoint")? == 1 && has_source {
                    self.extras.insert("zbthermset1");
                    let last = self.state_i();
                    let current = self.tmp_i();
                    self.input_as(inst, Self::in_pos(inst, local), Ty::I);
                    self.op(I::LocalTee(current));
                    self.op(I::GlobalGet(last));
                    self.op(I::I32Ne);
                    self.op(I::If(BlockType::Empty));
                    self.op(I::LocalGet(current));
                    self.op(I::GlobalSet(last));
                    self.net_call(34, 15, A::L(current), A::C(0));
                    self.op(I::Drop);
                    self.op(I::End);
                }
                let value = self.tmp_i();
                self.input_as(inst, Self::in_pos(inst, "therm_measured"), Ty::I);
                self.op(I::LocalSet(value));
                self.net_call(34, 11, A::L(value), A::C(0));
                self.op(I::Drop);
                self.net_call(34, 12, A::C(0), A::C(0));
                self.op(I::LocalSet(value));
                if inst.outputs.contains_key("therm_heat") {
                    self.op(I::LocalGet(value));
                    self.c_i(4);
                    self.op(I::I32Eq);
                    self.set_named(inst, "therm_heat", Ty::I);
                }
                if inst.outputs.contains_key("therm_mode_received") {
                    self.op(I::LocalGet(value));
                    self.c_i(0);
                    self.op(I::I32GeS);
                    self.set_named(inst, "therm_mode_received", Ty::I);
                }
                self.net_call(34, 13, A::C(0), A::C(0));
                self.set_named(inst, "therm_setpoint", Ty::I);
                if self.named_param(inst, "therm_held_mode")? == 1 {
                    self.extras.insert("zbthermhold1");
                    self.net_call(34, 14, A::C(0), A::C(0));
                    self.set_named(inst, "therm_heat_state", Ty::I);
                }
            }
            for (name, command) in [("joined", 1), ("busy", 2), ("error", 3)] {
                self.net_call(34, command, A::C(0), A::C(0));
                self.set_named(inst, name, Ty::I);
            }
        } else if inst.block.kind == "zigbee_sensor_probe" {
            self.extras.insert("zbsensorcfg1");
            let profile = self.named_param(inst, "profile")?;
            let slot = self.named_param(inst, "slot")?;
            if !(0..=2).contains(&profile) || !(1..=2).contains(&slot) {
                return Err(self.unsupported(inst, "Invalid Zigbee sensor profile or slot"));
            }
            let command = if profile < 2 {
                7 + 2 * profile + slot - 1
            } else {
                16 + slot - 1
            };
            let value = self.tmp_i();
            if profile == 0 {
                self.input_as(inst, Self::in_pos(inst, "temp_centi"), Ty::I);
            } else if profile == 1 {
                self.flag(inst, Self::in_pos(inst, "open"));
            } else {
                self.flag(inst, Self::in_pos(inst, "motion"));
            }
            self.op(I::LocalSet(value));
            self.net_call(34, command, A::L(value), A::C(0));
            self.op(I::Drop);
        } else {
            let set_prev = self.state_i();
            let val_prev = self.state_i();
            let set_cur = self.tmp_i();
            let val_cur = self.tmp_i();
            self.flag(inst, Self::in_pos(inst, "set"));
            self.op(I::LocalSet(set_cur));
            self.flag(inst, Self::in_pos(inst, "value"));
            self.op(I::LocalSet(val_cur));
            // Send when `set` has a rising edge, OR while `set` is held true and `value` changes.
            self.op(I::LocalGet(set_cur));
            self.op(I::If(BlockType::Empty));
            self.op(I::GlobalGet(set_prev));
            self.op(I::I32Eqz);
            self.op(I::LocalGet(val_cur));
            self.op(I::GlobalGet(val_prev));
            self.op(I::I32Ne);
            self.op(I::I32Or);
            self.op(I::If(BlockType::Empty));
            self.net_call(34, 5, A::L(val_cur), A::C(address));
            self.op(I::Drop);
            self.op(I::End);
            self.op(I::End);
            self.op(I::LocalGet(set_cur));
            self.op(I::GlobalSet(set_prev));
            self.op(I::LocalGet(val_cur));
            self.op(I::GlobalSet(val_prev));
            let hold_offline = self.named_param(inst, "on_offline")? != 0;
            if hold_offline {
                let last = self.state_i();
                self.net_call(34, 1, A::C(0), A::C(address));
                self.op(I::If(BlockType::Empty));
                self.net_call(34, 4, A::C(0), A::C(address));
                self.op(I::GlobalSet(last));
                self.op(I::End);
                self.op(I::GlobalGet(last));
                self.set_named(inst, "out", Ty::I);
            } else {
                self.net_call(34, 4, A::C(0), A::C(address));
                self.set_named(inst, "out", Ty::I);
            }
            if virtual_mode {
                let dk = self.named_param(inst, "device_kind")?;
                if matches!(dk, 2 | 3) {
                    let lvl_prev = self.state_i();
                    let lvl = self.tmp_i();
                    self.input_as(inst, Self::in_pos(inst, "level"), Ty::I);
                    self.op(I::LocalTee(lvl));
                    self.op(I::GlobalGet(lvl_prev));
                    self.op(I::I32Ne);
                    self.op(I::If(BlockType::Empty));
                    self.op(I::LocalGet(lvl));
                    self.op(I::GlobalSet(lvl_prev));
                    self.net_call(34, 13, A::L(lvl), A::C(address));
                    self.op(I::Drop);
                    self.op(I::End);
                    self.net_call(34, 12, A::C(0), A::C(address));
                    self.set_named(inst, "level_out", Ty::I);
                }
                if dk == 3 {
                    let hs_prev = self.state_i();
                    let hs = self.tmp_i();
                    self.input_as(inst, Self::in_pos(inst, "hue"), Ty::I);
                    self.c_i(0xff);
                    self.op(I::I32And);
                    self.input_as(inst, Self::in_pos(inst, "sat"), Ty::I);
                    self.c_i(0xff);
                    self.op(I::I32And);
                    self.c_i(8);
                    self.op(I::I32Shl);
                    self.op(I::I32Or);
                    self.op(I::LocalTee(hs));
                    self.op(I::GlobalGet(hs_prev));
                    self.op(I::I32Ne);
                    self.op(I::If(BlockType::Empty));
                    self.op(I::LocalGet(hs));
                    self.op(I::GlobalSet(hs_prev));
                    self.net_call(34, 15, A::L(hs), A::C(address));
                    self.op(I::Drop);
                    self.op(I::End);
                    self.net_call(34, 14, A::C(0), A::C(address));
                    self.op(I::LocalTee(hs));
                    self.c_i(0xff);
                    self.op(I::I32And);
                    self.set_named(inst, "hue_out", Ty::I);
                    self.op(I::LocalGet(hs));
                    self.c_i(8);
                    self.op(I::I32ShrU);
                    self.c_i(0xff);
                    self.op(I::I32And);
                    self.set_named(inst, "sat_out", Ty::I);
                }
                if dk == 4 {
                    let p = self.tmp_i();
                    self.input_as(inst, Self::in_pos(inst, "power_w"), Ty::I);
                    self.op(I::LocalSet(p));
                    self.net_call(34, 22, A::L(p), A::C(address));
                    self.op(I::Drop);
                    self.input_as(inst, Self::in_pos(inst, "energy_wh"), Ty::I);
                    self.op(I::LocalSet(p));
                    self.net_call(34, 23, A::L(p), A::C(address));
                    self.op(I::Drop);
                }
            }
        }
        Ok(())
    }

    /// The address on the stack (first octet in the lowest byte, 0: none) into the text output
    /// `out`, only when it changed: the text is not rebuilt on every step.
    fn ip_text_on_change(&mut self, out: Buf) {
        let last = self.state_i();
        let ip = self.tmp_i();
        self.op(I::LocalSet(ip));
        self.op(I::LocalGet(ip));
        self.op(I::GlobalGet(last));
        self.op(I::I32Ne);
        self.op(I::If(BlockType::Empty));
        self.op(I::LocalGet(ip));
        self.op(I::GlobalSet(last));
        self.op(I::LocalGet(ip));
        self.op(I::If(BlockType::Empty));
        self.text_call(
            11,
            [out.ptr(), out.cap(), A::L(ip), A::C(0), A::C(0), A::C(0)],
        );
        self.op(I::GlobalSet(out.len));
        self.op(I::Else);
        self.c_i(0);
        self.op(I::GlobalSet(out.len));
        self.op(I::End);
        self.op(I::End);
    }

    fn wifi_block(&mut self, inst: &Instance) -> Result<(), WasmError> {
        // The web page and the firmware upload of the block come with the web blocks.
        let mode = self.named_param(inst, "wifi_mode")?;
        let (client, ap) = (mode != 1, mode != 0);
        let done = self.state_i();
        self.op(I::GlobalGet(done));
        self.op(I::I32Eqz);
        self.op(I::If(BlockType::Empty));
        if client {
            self.net_text(inst, 1, "ssid")?;
            self.net_text(inst, 2, "password")?;
            let dhcp = self.named_param(inst, "dhcp")?;
            self.net_num(1, dhcp);
            if dhcp == 0 {
                self.net_text(inst, 3, "ip")?;
                self.net_text(inst, 4, "gateway")?;
                self.net_text(inst, 5, "subnet")?;
            }
        }
        if ap {
            self.net_text(inst, 6, "ap_ssid")?;
            self.net_text(inst, 7, "ap_password")?;
        }
        self.net_num(63, 0);
        self.c_i(1);
        self.op(I::GlobalSet(done));
        self.op(I::End);
        self.refresh_settings(
            inst,
            &[
                (1, 1, "ssid"),
                (1, 2, "password"),
                (1, 3, "ip"),
                (1, 4, "gateway"),
                (1, 5, "subnet"),
                (1, 6, "ap_ssid"),
                (1, 7, "ap_password"),
            ],
        )?;

        // Radio request: mode + 1 (client 1, access point 2, both 3), 0 while `en` is off.
        if mode == 3 {
            self.input_as(inst, Self::in_pos(inst, "mode"), Ty::I);
            let m = self.tmp_i();
            self.op(I::LocalSet(m));
            // Out of 0..=2 means the client, as in the C++ block.
            self.op(I::LocalGet(m));
            self.c_i(0);
            self.op(I::LocalGet(m));
            self.c_i(2);
            self.op(I::I32LeU);
            self.op(I::Select);
        } else {
            self.c_i(mode);
        }
        self.c_i(1);
        self.op(I::I32Add);
        if inst.inputs.contains_key("en") {
            self.flag(inst, Self::in_pos(inst, "en"));
            self.op(I::I32Mul);
        }
        if client {
            if let Some(var) = inst.param_vars.get("ssid") {
                // A client without a network name keeps scanning: it stays off until there is one.
                if let Some((buf, _)) = self.string_var_buf(var) {
                    self.op(I::GlobalGet(buf.len));
                    self.c_i(0);
                    self.op(I::I32Ne);
                    self.c_i(-2);
                    self.op(I::I32Or);
                    self.op(I::I32And);
                }
            }
        }
        let state = self.tmp_i();
        self.op(I::LocalSet(state));
        self.c_i(2);
        self.op(I::LocalGet(state));
        self.c_i(0);
        self.c_i(0);
        self.c_i(0);
        self.hw_call(HW_NET);
        self.op(I::Drop);

        for (name, field) in [("ready", 0), ("ap_ready", 1), ("status", 2), ("error", 3)] {
            if inst.outputs.contains_key(name) {
                self.net_call(3, field, A::C(0), A::C(0));
                self.set_named(inst, name, Ty::I);
            }
        }
        if let Some(out) = self.out_buf(inst, "address") {
            self.net_call(3, 4, A::C(0), A::C(0));
            self.ip_text_on_change(out);
        }
        Ok(())
    }

    /// Same as `net_text` for the Ethernet settings (op 7).
    fn eth_text(&mut self, inst: &Instance, code: i32, name: &str) -> Result<(), WasmError> {
        let (ptr, len) = self.setting_text(inst, name)?;
        self.net_call(7, code, ptr, len);
        self.op(I::Drop);
        Ok(())
    }

    fn ethernet_block(&mut self, inst: &Instance) -> Result<(), WasmError> {
        let done = self.state_i();
        self.op(I::GlobalGet(done));
        self.op(I::I32Eqz);
        self.op(I::If(BlockType::Empty));
        // Pins and MAC are taken by the master when it creates the interface.
        if self.text_param(inst, "chip") == "lan8720" {
            // LAN8720 on the EMAC: 7 chip (1), 8 PHY address, 9 MDC, 10 MDIO, 11 power pin
            // (-1 none), 12 clock mode. A W5500 sends none of them, as before.
            let mut preset = self.text_param(inst, "preset");
            if preset.is_empty() {
                preset = "module".to_owned();
            }
            let mut own = Vec::new();
            for name in ["phy_addr", "mdc", "mdio", "power_pin", "clock"] {
                own.push((name, self.named_param(inst, name)?));
            }
            let phy = Lan8720::of(&preset, |n, d| {
                own.iter()
                    .find(|(k, _)| *k == n)
                    .map_or(d, |(_, v)| i64::from(*v))
            });
            for (code, value) in [
                (7, 1),
                (8, phy.phy_addr),
                (9, phy.mdc),
                (10, phy.mdio),
                (11, phy.power),
                (12, phy.clock),
            ] {
                self.net_call(6, code, A::C(value as i32), A::C(0));
                self.op(I::Drop);
            }
        } else {
            for (code, name) in [(2, "sck"), (3, "miso"), (4, "mosi"), (5, "cs"), (6, "mac")] {
                let value = self.named_param(inst, name)?;
                self.net_call(6, code, A::C(value), A::C(0));
                self.op(I::Drop);
            }
        }
        let dhcp = self.named_param(inst, "dhcp")?;
        self.net_call(6, 1, A::C(dhcp), A::C(0));
        self.op(I::Drop);
        if dhcp == 0 {
            self.eth_text(inst, 1, "ip")?;
            self.eth_text(inst, 2, "gateway")?;
            self.eth_text(inst, 3, "subnet")?;
        }
        self.net_call(6, 63, A::C(0), A::C(0));
        self.op(I::Drop);
        self.c_i(1);
        self.op(I::GlobalSet(done));
        self.op(I::End);
        self.refresh_settings(inst, &[(7, 1, "ip"), (7, 2, "gateway"), (7, 3, "subnet")])?;

        if inst.outputs.contains_key("ready") {
            self.net_call(8, 0, A::C(0), A::C(0));
            self.set_named(inst, "ready", Ty::I);
        }
        if let Some(out) = self.out_buf(inst, "address") {
            self.net_call(8, 1, A::C(0), A::C(0));
            self.ip_text_on_change(out);
        }
        Ok(())
    }

    fn ntp_block(&mut self, inst: &Instance) -> Result<(), WasmError> {
        let eth = self.text_param(inst, "net") == "ethernet";
        let period = self.named_param(inst, "period")?;
        let done = self.state_i();
        self.op(I::GlobalGet(done));
        self.op(I::I32Eqz);
        self.op(I::If(BlockType::Empty));
        self.net_text(inst, 8, "server")?;
        self.net_num(2, period);
        self.net_num(3, eth as i32);
        self.net_num(64, 0);
        self.c_i(1);
        self.op(I::GlobalSet(done));
        self.op(I::End);

        // Zone and daylight saving are added here, the service keeps UTC.
        let zone = self.named_param_f(inst, "zone")?;
        let dst = if self.named_param(inst, "dst")? != 0 {
            3600
        } else {
            0
        };
        let offset = (zone * 3600.0) as i32 + dst;

        self.net_call(4, 0, A::C(0), A::C(0));
        let ok = self.tmp_i();
        self.op(I::LocalSet(ok));
        if inst.outputs.contains_key("valid") {
            self.op(I::LocalGet(ok));
            self.set_named(inst, "valid", Ty::I);
        }
        if inst.outputs.contains_key("age") {
            self.net_call(4, 1, A::C(0), A::C(0));
            self.set_named(inst, "age", Ty::I);
        }
        let parts: Vec<(&str, i32)> = [
            ("hour", 2),
            ("minute", 3),
            ("second", 4),
            ("day", 5),
            ("month", 6),
            ("year", 7),
            ("weekday", 8),
        ]
        .into_iter()
        .filter(|(name, _)| inst.outputs.contains_key(name))
        .collect();
        let text: Option<Buf> = self.out_buf(inst, "text");
        let unix = inst.outputs.contains_key("unix");
        if parts.is_empty() && text.is_none() && !unix {
            return Ok(());
        }
        // Like the C++ block, the outputs keep their last values until the time is known.
        self.op(I::LocalGet(ok));
        self.op(I::If(BlockType::Empty));
        if unix {
            self.net_call(4, 9, A::C(0), A::C(0));
            self.set_named(inst, "unix", Ty::I);
        }
        for (name, field) in parts {
            self.net_call(4, field, A::C(offset), A::C(0));
            self.set_named(inst, name, Ty::I);
        }
        if let Some(out) = text {
            self.net_call(5, out.ptr as i32, A::C(out.cap as i32), A::C(offset));
            self.op(I::GlobalSet(out.len));
        }
        self.op(I::End);
        Ok(())
    }
}
