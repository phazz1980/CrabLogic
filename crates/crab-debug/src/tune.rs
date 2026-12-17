//! Typed, bounded parameter overrides in a running generated module. The board validates
//! the running image CRC and the generated slot's type before applying a change.

use crate::Value;

pub const TUNE_CAP: &str = "tune1";
pub const MAX_TUNE_PARAMS: usize = 64;

/// The first eight ABI parameter words belong to the legacy param command. The slots
/// of this feature each have a presence word and a separate value (zero is a valid value).
pub const fn tune_word_indexes(slot: usize) -> (i32, i32) {
    let present = (8 + 2 * slot) as i32;
    (present, present + 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum TuneKind {
    Bool = 1,
    Int = 2,
    Float = 3,
    Duration = 4,
}

impl TuneKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Float => "float",
            Self::Duration => "duration",
        }
    }

    /// Only canonical values can be presented as a confirmed board reply.
    pub fn decode(self, word: u32) -> Option<Value> {
        match self {
            Self::Bool if word <= 1 => Some(Value::Bool(word == 1)),
            Self::Int => Some(Value::Int(word as i32)),
            Self::Float if f32::from_bits(word).is_finite() => {
                Some(Value::Float(f32::from_bits(word)))
            }
            Self::Duration if word <= i32::MAX as u32 => Some(Value::Int(word as i32)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TuneParam {
    pub block: String,
    pub name: String,
    pub label: String,
    pub kind: TuneKind,
    pub default: Value,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TuneAction {
    Get,
    Reset,
    Set(TuneKind, Value),
}

impl TuneAction {
    /// The request ID is independent of the module/slot. A reply to an earlier request
    /// must never make a later operation look successful.
    pub(crate) fn line(self, request: u32, module: &str, crc: u32, slot: usize) -> Option<String> {
        if slot >= MAX_TUNE_PARAMS
            || module.is_empty()
            || module.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return None;
        }
        let action = match self {
            Self::Get => "get".into(),
            Self::Reset => "reset".into(),
            Self::Set(TuneKind::Bool, Value::Bool(b)) => format!("b {}", u8::from(b)),
            Self::Set(TuneKind::Int, Value::Int(i)) => format!("i {i}"),
            Self::Set(TuneKind::Float, Value::Float(x)) if x.is_finite() => format!("f {x:e}"),
            Self::Set(TuneKind::Duration, Value::Int(ms)) if ms >= 0 => format!("ms {ms}"),
            _ => return None,
        };
        Some(format!(
            "tune {request} {module} {crc:08x} {slot} {action}\n"
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TuneReply {
    /// None indicates that the module is using the value compiled into its image.
    pub override_word: Option<u32>,
}

pub(crate) fn parse_reply(line: &str) -> Option<(u32, Result<TuneReply, String>)> {
    let mut parts = line.split_ascii_whitespace();
    if parts.next()? != "tune" {
        return None;
    }
    let id = parts.next()?.parse().ok()?;
    let reply = match parts.next()? {
        "ok" => {
            let present = parts.next()?;
            let raw = parts.next()?;
            if raw.len() != 8 || parts.next().is_some() {
                return None;
            }
            let word = u32::from_str_radix(raw, 16).ok()?;
            let override_word = match present {
                "0" if word == 0 => None,
                "1" => Some(word),
                _ => return None,
            };
            Ok(TuneReply { override_word })
        }
        "err" => {
            let reason = parts.collect::<Vec<_>>().join(" ");
            Err(if reason.is_empty() {
                "Плата отклонила изменение параметра".into()
            } else {
                format!("Плата отклонила изменение параметра: {reason}")
            })
        }
        _ => return None,
    };
    Some((id, reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_is_distinct_from_the_default() {
        assert_eq!(
            parse_reply("tune 42 ok 0 00000000")
                .unwrap()
                .1
                .unwrap()
                .override_word,
            None
        );
        assert_eq!(
            parse_reply("tune 42 ok 1 00000000")
                .unwrap()
                .1
                .unwrap()
                .override_word,
            Some(0)
        );
        assert!(parse_reply("tune 42 ok 0 00000001").is_none());
        assert!(parse_reply("ok").is_none());
        assert!(parse_reply("tune 42 err crc mismatch").unwrap().1.is_err());
    }

    #[test]
    fn exact_crc_and_typed_values_only() {
        let action = TuneAction::Set(TuneKind::Float, Value::Float(-2.5));
        assert_eq!(
            action.line(12, "sheet1", 0x1234, 3).as_deref(),
            Some("tune 12 sheet1 00001234 3 f -2.5e0\n")
        );
        assert!(action.line(12, "sheet1", 0, MAX_TUNE_PARAMS).is_none());
        assert!(TuneAction::Set(TuneKind::Float, Value::Float(f32::NAN))
            .line(1, "sheet1", 0, 0)
            .is_none());
        assert!(TuneAction::Set(TuneKind::Bool, Value::Int(0))
            .line(1, "sheet1", 0, 0)
            .is_none());
        assert!(TuneAction::Set(TuneKind::Duration, Value::Int(-1))
            .line(1, "sheet1", 0, 0)
            .is_none());
        assert_eq!(TuneKind::Float.decode(0), Some(Value::Float(0.0)));
        assert!(TuneKind::Float.decode(f32::INFINITY.to_bits()).is_none());
    }
}
