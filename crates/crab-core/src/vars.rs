//! Variables (tags): named values declared in the project file as `[[var]]`.
//!
//! On the sheets a variable is used through blocks `var_get` (read, output `out`)
//! and `var_set` (write, input `in`) with parameter `var = "<name>"`. A variable can
//! be read in any number of places; multiple writers must each have change detection or an enable input.
//! A variable nobody writes keeps its initial value, which makes it a setpoint.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::library::{BlockDef, BlockInfo, LibraryBlock, ParamDef, ParamKind, PortDef};
use crate::{Block, Logic, ParamValue, SignalType};

pub const VAR_GET: &str = "var_get";
pub const VAR_SET: &str = "var_set";
/// Parameter of variable blocks naming the variable.
pub const VAR_PARAM: &str = "var";
/// Parameter of a `var_set` block adding the bool input `en`: the value is written
/// only while it is true ("разрешение записи"). Set per block, not per variable.
pub const WRITE_ENABLE: &str = "write_enable";
pub const WRITE_ON_CHANGE: &str = "write_on_change";

/// Storage type of a variable. On the sheets it carries the signal of
/// [`VarType::signal`]; the sketch stores it in the declared C++ type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VarType {
    #[serde(rename = "bool", alias = "boolean")]
    Bool,
    #[serde(rename = "char")]
    Char,
    #[serde(rename = "byte")]
    Byte,
    #[serde(rename = "short")]
    Short,
    #[serde(rename = "word")]
    Word,
    #[serde(rename = "int")]
    Int,
    #[serde(rename = "unsigned int")]
    UnsignedInt,
    #[serde(rename = "long")]
    Long,
    #[serde(rename = "unsigned long")]
    UnsignedLong,
    #[serde(rename = "int8_t")]
    Int8,
    #[serde(rename = "uint8_t")]
    Uint8,
    #[serde(rename = "int16_t")]
    Int16,
    #[serde(rename = "uint16_t")]
    Uint16,
    #[serde(rename = "int32_t")]
    Int32,
    #[serde(rename = "uint32_t")]
    Uint32,
    #[serde(rename = "float")]
    Float,
    /// Text.
    #[serde(rename = "String", alias = "string")]
    String,
}

impl VarType {
    pub const ALL: [VarType; 17] = [
        VarType::Bool,
        VarType::Char,
        VarType::Byte,
        VarType::Short,
        VarType::Word,
        VarType::Int,
        VarType::UnsignedInt,
        VarType::Long,
        VarType::UnsignedLong,
        VarType::Int8,
        VarType::Uint8,
        VarType::Int16,
        VarType::Uint16,
        VarType::Int32,
        VarType::Uint32,
        VarType::Float,
        VarType::String,
    ];

    /// Name as written in the project file (it also keys the stored value, see `crab_codegen::retain`).
    pub fn name(self) -> &'static str {
        match self {
            VarType::Bool => "bool",
            VarType::Char => "char",
            VarType::Byte => "byte",
            VarType::Short => "short",
            VarType::Word => "word",
            VarType::Int => "int",
            VarType::UnsignedInt => "unsigned int",
            VarType::Long => "long",
            VarType::UnsignedLong => "unsigned long",
            VarType::Int8 => "int8_t",
            VarType::Uint8 => "uint8_t",
            VarType::Int16 => "int16_t",
            VarType::Uint16 => "uint16_t",
            VarType::Int32 => "int32_t",
            VarType::Uint32 => "uint32_t",
            VarType::Float => "float",
            VarType::String => "String",
        }
    }

    /// C++ type of the storage in the sketch. `int` stays 32-bit as before.
    pub fn cpp(self) -> &'static str {
        match self {
            VarType::Int => "int32_t",
            other => other.name(),
        }
    }

    /// Signal type of the variable blocks on the sheets.
    pub fn signal(self) -> SignalType {
        match self {
            VarType::Bool => SignalType::Bool,
            VarType::Float => SignalType::Float,
            VarType::String => SignalType::String,
            _ => SignalType::Int,
        }
    }

    /// Allowed range of an integer type.
    pub fn int_range(self) -> Option<(i64, i64)> {
        Some(match self {
            VarType::Char | VarType::Int8 => (i8::MIN.into(), i8::MAX.into()),
            VarType::Byte | VarType::Uint8 => (0, u8::MAX.into()),
            VarType::Short | VarType::Int16 => (i16::MIN.into(), i16::MAX.into()),
            VarType::Word | VarType::Uint16 => (0, u16::MAX.into()),
            VarType::Int | VarType::Long | VarType::Int32 => (i32::MIN.into(), i32::MAX.into()),
            VarType::UnsignedInt | VarType::UnsignedLong | VarType::Uint32 => (0, u32::MAX.into()),
            _ => return None,
        })
    }

    /// Whether `value` fits as the initial value.
    pub fn accepts(self, value: &ParamValue) -> bool {
        match (self.int_range(), value) {
            (Some((lo, hi)), ParamValue::Int(v)) => (lo..=hi).contains(v),
            (Some(_), _) => false,
            (None, _) => self.signal().accepts(value),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Var {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: VarType,
    /// Value after power-on; false / 0 when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init: Option<ParamValue>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Kept in flash (EEPROM on ESP32 is emulated in NVS the same way): restored
    /// after power-on, saved when the value changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retain: bool,
    /// Created for a setting taken out of a service block (Wi-Fi...): not listed with
    /// the user's variables.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub service: bool,
    /// Seconds without changes before a retained value is written to flash; the
    /// project's `[retain]` value when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle_s: Option<u32>,
    /// Minimum seconds between flash writes of a retained value (0 = no limit); the
    /// project's `[retain]` value when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period_s: Option<u32>,
}

impl Logic {
    pub fn var(&self, name: &str) -> Option<&Var> {
        self.vars.iter().find(|v| v.name == name)
    }
}

impl Block {
    /// Each writer remembers its own last permitted input, independently of the variable.
    pub fn write_on_change(&self) -> bool {
        self.kind == VAR_SET
            && matches!(
                self.params.get(WRITE_ON_CHANGE),
                Some(ParamValue::Bool(true))
            )
    }

    /// Name of the variable a `var_get` / `var_set` block accesses.
    pub fn var_name(&self) -> Option<&str> {
        if self.kind != VAR_GET && self.kind != VAR_SET {
            return None;
        }
        match self.params.get(VAR_PARAM) {
            Some(ParamValue::Text(name)) => Some(name),
            _ => None,
        }
    }
}

/// Whether a variable is read-only: it is bound to an output of a block. A variable
/// bound to an input or a parameter works both ways, like an ordinary one.
pub fn var_fixed(logic: &Logic, lib: &crate::Library, var: &str) -> bool {
    logic.blocks.iter().any(|b| {
        b.bound.iter().any(|(name, v)| {
            v == var
                && lib
                    .get(&b.kind)
                    .is_some_and(|l| l.def.output(name).is_some())
        })
    })
}

/// Internal library type of a variable block (`var_get_float`), or `None` for
/// ordinary blocks.
pub(crate) fn builtin_kind(logic: &Logic, block: &Block) -> Option<String> {
    if block.kind != VAR_GET && block.kind != VAR_SET {
        return None;
    }
    let var = block.var_name().and_then(|name| logic.var(name));
    let ty = var.map_or(SignalType::Float, |v| v.ty.signal());
    let en = block.kind == VAR_SET
        && matches!(block.params.get(WRITE_ENABLE), Some(ParamValue::Bool(true)));
    Some(format!(
        "{}_{}{}",
        block.kind,
        ty.name(),
        if en { "_en" } else { "" }
    ))
}

/// A variable name is free text (`Давление в баке`): not empty, without control
/// characters and leading or trailing spaces. The sketch uses [`storage_name`].
pub fn is_valid_var_name(name: &str) -> bool {
    !name.is_empty() && name.trim() == name && !name.chars().any(char::is_control)
}

/// C++ name of the variable storage. A C identifier keeps its name (`var_t`);
/// any other name is transliterated and gets a hash of the full name, so
/// different names never meet (`var_Davlenie_v_bake_1a2b3c`).
pub fn storage_name(var: &str) -> String {
    if crate::ident::is_c_ident(var) {
        return format!("var_{var}");
    }
    let mut out = String::from("var_");
    for c in var.chars() {
        match crate::ident::translit(c) {
            Some(t) => out.push_str(t),
            None if c.is_ascii_alphanumeric() => out.push(c),
            None if !out.ends_with('_') => out.push('_'),
            None => {}
        }
    }
    if !out.ends_with('_') {
        out.push('_');
    }
    let mut hash: u32 = 0x811c_9dc5;
    for b in var.bytes() {
        hash = (hash ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    format!("{out}{:06x}", hash & 0x00ff_ffff)
}

pub(crate) fn builtin_blocks() -> BTreeMap<String, LibraryBlock> {
    let mut blocks = BTreeMap::new();
    for ty in SignalType::ALL {
        for (get, en) in [(true, false), (false, false), (false, true)] {
            let kind = if get { VAR_GET } else { VAR_SET };
            let port = PortDef {
                name: if get { "out" } else { "in" }.to_owned(),
                ty,
                default: None,
                when: None,
                label: None,
                description: String::new(),
                sim: None,
                fast: false,
                optional: false,
            };
            let def = BlockDef {
                info: BlockInfo {
                    kind: kind.to_owned(),
                    symbol: None,
                    symbol_param: None,
                    name: if get {
                        "Чтение переменной"
                    } else {
                        "Запись переменной"
                    }
                    .to_owned(),
                    group: "Переменные".to_owned(),
                    shared: String::new(),
                    description: if get {
                        "Выдаёт текущее значение переменной."
                    } else {
                        "Записывает значение в переменную."
                    }
                    .to_owned(),
                    // Reading takes the value written on this or the previous scan,
                    // so loops through variables are allowed.
                    memory: get,
                    single: false,
                    hidden: false,
                    pullable: false,
                    uart: None,
                    board: None,
                    code_of: None,
                    expander: false,
                },
                inputs: match (get, en) {
                    (true, _) => Vec::new(),
                    (false, false) => vec![port.clone()],
                    (false, true) => vec![
                        port.clone(),
                        PortDef {
                            name: "en".to_owned(),
                            ty: SignalType::Bool,
                            default: Some(ParamValue::Bool(true)),
                            when: None,
                            label: None,
                            description: "Разрешение записи".to_owned(),
                            sim: None,
                            fast: false,
                            optional: false,
                        },
                    ],
                },
                outputs: if get { vec![port] } else { Vec::new() },
                params: {
                    let mut params = vec![ParamDef {
                        name: VAR_PARAM.to_owned(),
                        kind: ParamKind::Text,
                        default: None,
                        min: None,
                        max: None,
                        when: None,
                        label: None,
                        description: "Имя переменной".to_owned(),
                        show: Default::default(),
                        local: None,
                        mode: Default::default(),
                        shared: false,
                        bus: String::new(),
                        fixed: false,
                        runtime: false,
                        static_only: false,
                        choices: Vec::new(),
                        of_block: String::new(),
                    }];
                    if !get {
                        let enable = ParamDef {
                            name: WRITE_ENABLE.to_owned(),
                            kind: ParamKind::Bool,
                            default: Some(ParamValue::Bool(false)),
                            min: None,
                            max: None,
                            when: None,
                            label: None,
                            description: "Вход разрешения записи (en)".to_owned(),
                            show: Default::default(),
                            local: None,
                            mode: Default::default(),
                            shared: false,
                            bus: String::new(),
                            fixed: false,
                            runtime: false,
                            static_only: false,
                            choices: Vec::new(),
                            of_block: String::new(),
                        };
                        let on_change = ParamDef {
                            name: WRITE_ON_CHANGE.to_owned(),
                            label: Some("Записывать только при изменении".to_owned()),
                            description: "Первая разрешённая запись выполняется сразу. Затем значение записывается, когда вход отличается от последнего записанного этим блоком.".to_owned(),
                            static_only: true,
                            ..enable.clone()
                        };
                        params.extend([enable, on_change]);
                    }
                    params
                },
            };
            blocks.insert(
                format!("{kind}_{}{}", ty.name(), if en { "_en" } else { "" }),
                LibraryBlock {
                    def,
                    dir: Default::default(),
                },
            );
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_text_is_a_var_name() {
        assert!(is_valid_var_name("Давление в баке"));
        assert!(is_valid_var_name("t"));
        assert!(!is_valid_var_name(""));
        assert!(!is_valid_var_name(" t"));
        assert!(!is_valid_var_name("a\nb"));
    }

    #[test]
    fn storage_names_are_c_identifiers() {
        assert_eq!(storage_name("temp"), "var_temp");
        for name in ["Давление в баке", "Ёж", "1-й насос", "%", "давление в баке"]
        {
            let s = storage_name(name);
            assert!(crate::ident::is_c_ident(&s), "{name} → {s}");
        }
        assert!(storage_name("Давление в баке").starts_with("var_Davlenie_v_bake_"));
        // Names differing only in symbols the transliteration drops stay apart.
        assert_ne!(storage_name("a b"), storage_name("a-b"));
    }
}
