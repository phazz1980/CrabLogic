//! Commands become data only in explicitly configured metric slots.
use super::command::{decode, CommandValue, MAX_COMMAND_METRICS, MAX_COMMAND_TEXT};

pub struct Target<'a> {
    pub name: &'a str,
    pub kind: u8,
    pub writable: bool,
}
#[derive(Clone, Copy)]
struct Slot {
    bits: i32,
    text: [u8; MAX_COMMAND_TEXT],
    len: usize,
    mark: u64,
    pending: bool,
}
impl Slot {
    const EMPTY: Self = Self {
        bits: 0,
        text: [0; MAX_COMMAND_TEXT],
        len: 0,
        mark: 0,
        pending: false,
    };
}
pub struct Inbox {
    slots: [Slot; MAX_COMMAND_METRICS],
}
impl Default for Inbox {
    fn default() -> Self {
        Self::new()
    }
}
impl Inbox {
    pub const fn new() -> Self {
        Self {
            slots: [Slot::EMPTY; MAX_COMMAND_METRICS],
        }
    }

    /// Drop queued events when the session goes offline, keeping only replay watermarks.
    pub fn disconnect(&mut self) {
        self.slots.iter_mut().for_each(|s| s.pending = false);
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// Returns true for the standard Boolean Rebirth request; no application output is written
    /// by this reserved metric. No decode side effects until the entire packet is checked.
    pub fn accept(&mut self, input: &[u8], targets: &[Target<'_>]) -> bool {
        let Some((timestamp, commands)) = decode(input) else {
            return false;
        };
        let mut rebirth = false;
        let mut matched = [None; MAX_COMMAND_METRICS];
        let mut ambiguous = [false; MAX_COMMAND_METRICS];
        for c in commands.into_iter().flatten() {
            if c.name == Some(crate::REBIRTH) && c.alias.is_none() {
                rebirth |= c.value == CommandValue::Bool(true);
                continue;
            }
            let by_name = c
                .name
                .and_then(|n| targets.iter().position(|t| t.name == n));
            let by_alias = c
                .alias
                .and_then(|a| usize::try_from(a - 1).ok())
                .filter(|&i| i < targets.len());
            let id = match (c.name, c.alias) {
                (Some(_), None) => by_name,
                (None, Some(_)) => by_alias,
                (Some(_), Some(_)) if by_name == by_alias => by_name,
                _ => None,
            };
            let Some(i) = id.filter(|&i| i < matched.len() && targets[i].writable) else {
                continue;
            };
            ambiguous[i] |= matched[i].replace(c.value).is_some();
        }
        for (i, value) in matched.into_iter().enumerate() {
            let Some(value) = value else { continue };
            let slot = &mut self.slots[i];
            if ambiguous[i] || timestamp <= slot.mark {
                continue;
            }
            match (targets[i].kind, value) {
                (0, CommandValue::Bool(v)) => slot.bits = i32::from(v),
                (1, CommandValue::Int(v)) => slot.bits = v,
                (2, CommandValue::Float(v)) => slot.bits = v.to_bits() as i32,
                (3, CommandValue::Text(v)) => {
                    slot.len = v.len();
                    slot.text[..slot.len].copy_from_slice(v.as_bytes());
                }
                _ => continue,
            }
            slot.mark = timestamp;
            slot.pending = true;
        }
        rebirth
    }

    /// Latest-value mailbox: several updates for one slot between scans yield one event.
    pub fn take(&mut self, index: usize) -> Option<(i32, &[u8])> {
        let slot = self.slots.get_mut(index)?;
        if !std::mem::take(&mut slot.pending) {
            return None;
        }
        Some((slot.bits, &slot.text[..slot.len]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Metric, Payload, Value};

    #[test]
    fn writable_targets_accept_once_and_do_not_replay_across_disconnect() {
        let mut q = Inbox::new();
        let targets = [
            Target {
                name: "read-only",
                kind: 0,
                writable: false,
            },
            Target {
                name: "write",
                kind: 0,
                writable: true,
            },
        ];
        let make = |ts, m| {
            Payload {
                timestamp: Some(ts),
                metrics: m,
                seq: None,
            }
            .encode()
        };
        let denied = make(
            1,
            vec![
                Metric::alias(1, Value::Bool(true)),
                Metric::birth("read-only", 2, Value::Bool(true)),
                Metric::alias(2, Value::Int32(1)),
            ],
        );
        q.accept(&denied, &targets);
        assert!(q.take(0).is_none() && q.take(1).is_none());
        let good = make(2, vec![Metric::alias(2, Value::Bool(true))]);
        q.accept(&good, &targets);
        assert_eq!(q.take(1), Some((1, &[][..])));
        q.accept(&good, &targets);
        assert!(q.take(1).is_none());
        let newer = make(3, vec![Metric::named("write", Value::Bool(false))]);
        q.accept(&newer, &targets);
        q.disconnect();
        q.accept(&newer, &targets);
        assert!(q.take(1).is_none());
        q.accept(
            &make(4, vec![Metric::alias(2, Value::Bool(false))]),
            &targets,
        );
        assert_eq!(q.take(1), Some((0, &[][..])));
    }
}
