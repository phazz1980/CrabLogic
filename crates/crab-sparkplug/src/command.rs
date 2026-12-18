//! Bounded, allocation-free decoder for the NCMD subset supported by CrabLogic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CommandValue<'a> {
    Bool(bool),
    Int(i32),
    Float(f32),
    Text(&'a str),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command<'a> {
    pub name: Option<&'a str>,
    pub alias: Option<u64>,
    pub value: CommandValue<'a>,
}

pub const MAX_COMMAND_BYTES: usize = 600;
pub const MAX_COMMAND_METRICS: usize = 12;
pub const MAX_COMMAND_TEXT: usize = 128;
pub type Commands<'a> = (u64, [Option<Command<'a>>; MAX_COMMAND_METRICS]);

pub fn decode(input: &[u8]) -> Option<Commands<'_>> {
    if input.len() > MAX_COMMAND_BYTES {
        return None;
    }
    let mut wire = Wire(input);
    let mut timestamp = None;
    let mut count = 0;
    let mut commands = [None; MAX_COMMAND_METRICS];
    while !wire.0.is_empty() {
        match wire.field()? {
            (1, Field::Var(v)) if timestamp.is_none() && v != 0 => timestamp = Some(v),
            (2, Field::Bytes(v)) if count < commands.len() => {
                commands[count] = metric(v)?;
                count += 1;
            }
            (3, Field::Var(v)) if v <= 255 => (),
            _ => return None,
        }
    }
    (count != 0).then_some((timestamp?, commands))
}

fn metric(input: &[u8]) -> Option<Option<Command<'_>>> {
    let mut wire = Wire(input);
    let (mut name, mut alias, mut datatype, mut value) = (None, None, None, None);
    let mut seen = 0u32;
    let mut unsupported = false;
    while !wire.0.is_empty() {
        let (n, field) = wire.field()?;
        if n > 31 || seen & (1 << n) != 0 {
            return None;
        }
        seen |= 1 << n;
        match (n, field) {
            (1, Field::Bytes(v)) if !v.is_empty() && v.len() <= 32 => {
                name = Some(std::str::from_utf8(v).ok()?);
            }
            (2, Field::Var(v)) if v != 0 => alias = Some(v),
            (3, Field::Var(_)) => (),
            (4, Field::Var(v)) => datatype = Some(v),
            (5..=7, Field::Var(0)) => (),
            (5..=7, Field::Var(1)) => unsupported = true,
            (10, Field::Var(v)) if v <= u32::MAX as u64 => {
                set(&mut value, CommandValue::Int(v as u32 as i32))?;
            }
            (12, Field::Fixed(v)) => {
                let f = f32::from_bits(v);
                if !f.is_finite() {
                    unsupported = true;
                }
                set(&mut value, CommandValue::Float(f))?;
            }
            (14, Field::Var(v)) if v <= 1 => set(&mut value, CommandValue::Bool(v == 1))?,
            (15, Field::Bytes(v)) if v.len() <= MAX_COMMAND_TEXT => {
                set(&mut value, CommandValue::Text(std::str::from_utf8(v).ok()?))?;
            }
            (8 | 9 | 11 | 13 | 16..=19, _) => unsupported = true,
            _ => return None,
        }
    }
    let expected = match value {
        Some(CommandValue::Int(_)) => 3,
        Some(CommandValue::Float(_)) => 9,
        Some(CommandValue::Bool(_)) => 11,
        Some(CommandValue::Text(_)) => 12,
        None => return Some(None),
    };
    if unsupported || (name.is_none() && alias.is_none()) || datatype != Some(expected) {
        return Some(None);
    }
    Some(Some(Command {
        name,
        alias,
        value: value?,
    }))
}

fn set<'a>(field: &mut Option<CommandValue<'a>>, value: CommandValue<'a>) -> Option<()> {
    if field.is_some() {
        return None;
    }
    *field = Some(value);
    Some(())
}

enum Field<'a> {
    Var(u64),
    Fixed(u32),
    Bytes(&'a [u8]),
    Wide,
}
struct Wire<'a>(&'a [u8]);
impl<'a> Wire<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(len)?;
        self.0 = b;
        Some(a)
    }
    fn var(&mut self) -> Option<u64> {
        let mut out = 0;
        for i in 0..10 {
            let b = self.take(1)?[0];
            if i == 9 && b > 1 {
                return None;
            }
            out |= u64::from(b & 127) << (7 * i);
            if b < 128 {
                return Some(out);
            }
        }
        None
    }
    fn field(&mut self) -> Option<(u32, Field<'a>)> {
        let key = self.var()?;
        let n = u32::try_from(key >> 3).ok()?;
        if n == 0 {
            return None;
        }
        let f = match key & 7 {
            0 => Field::Var(self.var()?),
            1 => {
                self.take(8)?;
                Field::Wide
            }
            2 => {
                let len = usize::try_from(self.var()?).ok()?;
                Field::Bytes(self.take(len)?)
            }
            5 => Field::Fixed(u32::from_le_bytes(self.take(4)?.try_into().ok()?)),
            _ => return None,
        };
        Some((n, f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Metric, Payload, Value};

    #[test]
    fn decodes_checked_scalar_commands() {
        let good = Payload {
            timestamp: Some(7),
            metrics: vec![
                Metric::alias(1, Value::Int32(-7)),
                Metric::named("Pump/Run", Value::Bool(true)),
                Metric::alias(3, Value::Text("Пуск".into())),
                Metric::alias(4, Value::Float(1.25)),
                Metric::alias(5, Value::Float(f32::INFINITY)),
                Metric::alias(6, Value::UInt64(1)),
            ],
            ..Default::default()
        }
        .encode();
        let (ts, m) = decode(&good).unwrap();
        assert_eq!(ts, 7);
        assert_eq!(m[0].unwrap().value, CommandValue::Int(-7));
        assert_eq!(m[1].unwrap().name, Some("Pump/Run"));
        assert_eq!(m[2].unwrap().value, CommandValue::Text("Пуск"));
        assert_eq!(m[3].unwrap().value, CommandValue::Float(1.25));
        assert!(m[4].is_none() && m[5].is_none());
        assert!(decode(&good[..good.len() - 1]).is_none());
        assert!(decode(&good[2..]).is_none());
        assert!(decode(&[0; MAX_COMMAND_BYTES + 1]).is_none());
    }
}
