//! Sparkplug B edge node of the master (`specs/wasm-kernel/plan.md`, 4.1в). Modules reach it through
//! the `net` import, ops 30..=33; the ABI is fixed in `crab-kernel` (`abi.rs`).
//!
//! A module names the node (group, node id) and declares metrics; the master owns the session: the
//! will is NDEATH, after every connect NBIRTH goes out with all metrics, then NDATA with the changed
//! ones by alias. The thread `crab-mqtt` calls [`poll`]; a module step never waits for the broker.
//! The protobuf bytes come from `crab-sparkplug`.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, Ordering};

use crab_kernel::host::Mem;
use crab_kernel::sparkplug::{bounded_text, STRING_KIND, TEXT_CAP, WRITE_STRING};
use crab_sparkplug::inbox::{Inbox, Target};
use crab_sparkplug::{MessageType, Metric as SpMetric, Payload, Topic, Value, BD_SEQ, REBIRTH};
use esp_idf_svc::mqtt::client::{EspMqttClient, QoS};

use super::devices::uptime_ms;
use super::spin::Spin;
use super::{mqtt, net};

/// Metrics per node.
const MAX_METRICS: usize = 12;
/// Longest group, node id and metric name.
const MAX_NAME: usize = 32;
/// Longest payload; a longer one is not sent (counter `toobig`).
const MAX_PAYLOAD: usize = 600;
/// The old cap remains for numeric-only nodes. Twelve maximum-length names and 128-byte
/// strings, plus their Protobuf fields and the standard node metrics, fit in this bound.
const MAX_TEXT_PAYLOAD: usize = 2304;

#[derive(Clone, Copy)]
struct MetricText {
    len: u8,
    bytes: [u8; TEXT_CAP],
}
impl MetricText {
    const EMPTY: Self = Self {
        len: 0,
        bytes: [0; TEXT_CAP],
    };
    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }
    fn set(&mut self, value: &str) {
        if self.as_bytes() != value.as_bytes() {
            self.bytes[..value.len()].copy_from_slice(value.as_bytes());
            self.len = value.len() as u8;
        }
    }
}
impl PartialEq for MetricText {
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}
/// The metric table has to stay unchanged this long before the node is announced again.
const SETTLE_MS: u32 = 500;
/// Shortest pause between two NDATA.
const DATA_PERIOD_MS: u32 = 250;

/// A declared metric.
#[derive(Clone)]
struct Def {
    name: String,
    /// 0 bool, 1 int, 2 float, 3 String.
    kind: u8,
    writable: bool,
}

/// What a module set up: the node and its metric table. The scan writes it (`setup`, `declare`),
/// the worker keeps a copy (`Session::cfg`) and takes a new one when `version` moved.
#[derive(Clone)]
struct Cfg {
    group: String,
    node: String,
    enable: bool,
    complete: bool,
    metrics: Vec<Def>,
    /// Counts every change of the setup (names, flags, table); only compared for equality.
    version: u32,
}

impl Cfg {
    const fn new() -> Self {
        Self {
            group: String::new(),
            node: String::new(),
            enable: false,
            complete: false,
            metrics: Vec::new(),
            version: 0,
        }
    }

    /// `self = other` reusing what `self` has allocated.
    fn copy_from(&mut self, o: &Cfg) {
        self.group.clone_from(&o.group);
        self.node.clone_from(&o.node);
        self.enable = o.enable;
        self.complete = o.complete;
        self.metrics.clone_from(&o.metrics);
        self.version = o.version;
    }

    fn active(&self) -> bool {
        self.complete && self.enable
    }

    fn has_text(&self) -> bool {
        self.metrics
            .iter()
            .any(|m| i32::from(m.kind) == STRING_KIND)
    }

    fn max_payload(&self) -> usize {
        if self.has_text() {
            MAX_TEXT_PAYLOAD
        } else {
            MAX_PAYLOAD
        }
    }

    fn topic(&self, kind: MessageType) -> String {
        Topic {
            group: &self.group,
            kind,
            node: &self.node,
            device: None,
        }
        .to_string()
    }

    /// NDEATH: only `bdSeq`, no timestamp, no `seq`.
    fn death(&self, bd_seq: u8) -> (String, Vec<u8>) {
        let payload = Payload {
            timestamp: None,
            metrics: vec![SpMetric::named(BD_SEQ, Value::Int64(i64::from(bd_seq)))],
            seq: None,
        };
        (self.topic(MessageType::NDeath), payload.encode())
    }

    /// NBIRTH: `bdSeq`, the rebirth flag, then every metric with name and alias; `bits` are the
    /// values.
    fn birth(&self, bd_seq: u8, ts: Option<u64>, seq: u8, values: Values<'_>) -> (String, Vec<u8>) {
        let mut metrics = vec![
            SpMetric::named(BD_SEQ, Value::Int64(i64::from(bd_seq))),
            SpMetric::named(REBIRTH, Value::Bool(false)),
        ];
        for (i, m) in self.metrics.iter().enumerate() {
            metrics.push(SpMetric::birth(
                &m.name,
                i as u64 + 1,
                values.value(i, m.kind),
            ));
        }
        let payload = Payload {
            timestamp: ts,
            metrics,
            seq: Some(u64::from(seq)),
        };
        (self.topic(MessageType::NBirth), payload.encode())
    }

    /// NDATA: the metrics whose value differs from `sent` (all of them if `all`), by alias.
    fn data(
        &self,
        ts: Option<u64>,
        seq: u8,
        all: bool,
        values: Values<'_>,
        sent: Values<'_>,
    ) -> (String, Vec<u8>) {
        let metrics = self
            .metrics
            .iter()
            .enumerate()
            .filter(|(i, m)| all || !values.same(&sent, *i, m.kind))
            .map(|(i, m)| SpMetric::alias(i as u64 + 1, values.value(i, m.kind)))
            .collect();
        let payload = Payload {
            timestamp: ts,
            metrics,
            seq: Some(u64::from(seq)),
        };
        (self.topic(MessageType::NData), payload.encode())
    }
}

/// The setup as the scan and the worker share it, with the "table changed" marks.
struct Shared {
    cfg: Cfg,
    text: [MetricText; MAX_METRICS],
    /// The table changed: announce it again once it has settled.
    dirty: bool,
    dirty_at: u32,
    /// Counts the changes of the table, so that a change during a publish is not forgotten.
    generation: u32,
    owner: u32,
    inbox: Inbox,
    command_version: Option<u32>,
}

impl Shared {
    /// The metric table changed (a new metric, a new type).
    fn table_changed(&mut self) {
        self.cfg.version = self.cfg.version.wrapping_add(1);
        self.dirty = true;
        self.dirty_at = uptime_ms() as u32;
        self.generation = self.generation.wrapping_add(1);
    }
}

/// A "ceiling" lock (`board/spin.rs`): the scan takes it for a compare or a push, the worker for a
/// copy (it allocates only when the setup grew); encoding and the broker calls are outside it.
static SP: Spin<Shared> = Spin::new(Shared {
    cfg: Cfg::new(),
    text: [MetricText::EMPTY; MAX_METRICS],
    dirty: true,
    dirty_at: 0,
    generation: 0,
    owner: 0,
    inbox: Inbox::new(),
    command_version: None,
});

/// State of the session; read by `spdump` (the scan, a command) and by the steps (op 33), written
/// by the worker only: atomics.
static ONLINE: AtomicBool = AtomicBool::new(false);
static BIRTHS: AtomicU32 = AtomicU32::new(0);
static BD_SEQ_NOW: AtomicU8 = AtomicU8::new(0);
static TOO_BIG: AtomicU32 = AtomicU32::new(0);

/// What the worker thread (`crab-mqtt`) keeps of the node: only that thread touches it.
pub(super) struct Session {
    cfg: Cfg,
    dirty: bool,
    dirty_at: u32,
    generation: u32,
    /// The values of the last message.
    sent: [i32; MAX_METRICS],
    text: Vec<MetricText>,
    sent_text: Vec<MetricText>,
    was_up: bool,
    seq: u8,
    last_data: u32,
    /// The journal knows about the current series of too long payloads.
    told_big: bool,
    command_version: Option<u32>,
}

impl Session {
    pub(super) fn new() -> Self {
        Self {
            cfg: Cfg::new(),
            dirty: true,
            dirty_at: 0,
            generation: 0,
            sent: [0; MAX_METRICS],
            text: Vec::new(),
            sent_text: Vec::new(),
            was_up: false,
            seq: 0,
            last_data: 0,
            told_big: false,
            command_version: None,
        }
    }

    /// Takes the setup and the marks from the scan's copy: a short section under the lock.
    fn sync(&mut self) {
        let g = SP.lock_ceiling();
        if g.cfg.version != self.cfg.version {
            self.cfg.copy_from(&g.cfg);
        }
        self.dirty = g.dirty;
        self.dirty_at = g.dirty_at;
        self.generation = g.generation;
    }

    /// The will of the client: NDEATH with the current `bdSeq`. `None` while the node is not set up
    /// or not enabled. The broker gets it with CONNECT only, so it is part of the client settings.
    pub(super) fn will(&mut self) -> Option<(String, Vec<u8>)> {
        self.sync();
        self.cfg
            .active()
            .then(|| self.cfg.death(BD_SEQ_NOW.load(Ordering::Acquire)))
    }

    /// Called by the worker every tick before it reads the settings. A session that was up and is
    /// not any more starts a new `bdSeq`; `true` tells the worker to drop the client (its will is
    /// old, and a client that reconnects by itself would bring the node back with it).
    pub(super) fn track(&mut self, connected: bool) -> bool {
        self.sync();
        if !self.cfg.active() {
            self.was_up = false;
            self.command_version = None;
            ONLINE.store(false, Ordering::Release);
            return false;
        }
        if connected {
            self.was_up = true;
            return false;
        }
        ONLINE.store(false, Ordering::Release);
        self.end_session()
    }

    /// The master dropped the client itself (new settings, no module wants it): the session is over.
    pub(super) fn ended(&mut self) {
        ONLINE.store(false, Ordering::Release);
        self.end_session();
    }

    /// `bdSeq` grows once per ended session, however many ways lead to the end: `was_up` is the
    /// guard.
    fn end_session(&mut self) -> bool {
        self.command_version = None;
        disconnect_commands();
        if !self.was_up {
            return false;
        }
        self.was_up = false;
        BD_SEQ_NOW.fetch_add(1, Ordering::AcqRel);
        true
    }

    /// One journal line per series of too long payloads, not one per tick.
    fn tell_big(&mut self) {
        TOO_BIG.fetch_add(1, Ordering::Relaxed);
        if !self.told_big {
            self.told_big = true;
            mqtt::note("sparkplug: payload too big".to_string());
        }
    }

    /// Sends NBIRTH after a connect and NDATA for changed values; as `spPoll` of the C++ master.
    pub(super) fn poll(&mut self, client: &mut EspMqttClient<'static>, connected: bool) {
        let now = uptime_ms() as u32;
        self.sync();
        if !self.cfg.active() || !connected {
            ONLINE.store(false, Ordering::Release);
            return;
        }
        // Exact subscription, on the same client as the NBIRTH; no wildcards. Subscribe
        // before announcing and re-register it after reconnect or any configuration change.
        if self.cfg.metrics.iter().any(|m| m.writable)
            && self.command_version != Some(self.cfg.version)
            && valid_segment(&self.cfg.group)
            && valid_segment(&self.cfg.node)
        {
            if client
                .subscribe(&self.cfg.topic(MessageType::NCmd), QoS::AtMostOnce)
                .is_ok()
            {
                self.command_version = Some(self.cfg.version);
                SP.lock_ceiling().command_version = self.command_version;
            }
        }
        if self.dirty {
            // The metric table changed: announce everything again once it has settled.
            ONLINE.store(false, Ordering::Release);
            if now.wrapping_sub(self.dirty_at) < SETTLE_MS {
                return;
            }
        }
        let ts = net::unix_ms();
        // Values read before publishing: a change during the publish goes into the next message.
        let n = self.cfg.metrics.len().min(MAX_METRICS);
        let mut bits = [0i32; MAX_METRICS];
        for (b, v) in bits.iter_mut().zip(&BITS).take(n) {
            *b = v.load(Ordering::Acquire);
        }
        if self.cfg.has_text() {
            self.text.resize(n, MetricText::EMPTY);
            let g = SP.lock_ceiling();
            if g.cfg.version != self.cfg.version {
                return; // do not mix a new metric table with an old snapshot
            }
            self.text.copy_from_slice(&g.text[..n]);
        }
        let values = Values {
            bits: &bits[..n],
            text: &self.text,
        };
        let sent = Values {
            bits: &self.sent[..n],
            text: &self.sent_text,
        };
        let generation = self.generation;
        let bd_seq = BD_SEQ_NOW.load(Ordering::Acquire);
        if !ONLINE.load(Ordering::Acquire) {
            let (topic, bytes) = self.cfg.birth(bd_seq, ts, 0, values);
            if bytes.len() > self.cfg.max_payload() {
                SP.lock_ceiling().dirty = false;
                self.tell_big();
                return;
            }
            if client
                .enqueue(&topic, QoS::AtMostOnce, false, &bytes)
                .is_err()
            {
                return;
            }
            self.seq = 1;
            ONLINE.store(true, Ordering::Release);
            {
                // A change of the table during the publish needs a new birth.
                let mut g = SP.lock_ceiling();
                g.dirty = g.generation != generation;
            }
            BIRTHS.fetch_add(1, Ordering::AcqRel);
            self.last_data = now;
            self.told_big = false;
            self.sent[..n].copy_from_slice(&bits[..n]);
            self.sent_text.clone_from(&self.text);
            mqtt::note(format!(
                "sparkplug: birth sent ({n} metrics, bdSeq {bd_seq})"
            ));
            return;
        }
        if now.wrapping_sub(self.last_data) < DATA_PERIOD_MS
            || self
                .cfg
                .metrics
                .iter()
                .enumerate()
                .all(|(i, m)| values.same(&sent, i, m.kind))
        {
            return;
        }
        let (topic, bytes) = self.cfg.data(ts, self.seq, false, values, sent);
        if bytes.len() > self.cfg.max_payload() {
            self.tell_big();
            return;
        }
        if client
            .enqueue(&topic, QoS::AtMostOnce, false, &bytes)
            .is_err()
        {
            return;
        }
        self.seq = self.seq.wrapping_add(1);
        self.last_data = now;
        self.told_big = false;
        self.sent[..n].copy_from_slice(&bits[..n]);
        self.sent_text.clone_from(&self.text);
    }
}

#[derive(Clone, Copy)]
struct Values<'a> {
    bits: &'a [i32],
    text: &'a [MetricText],
}

impl Values<'_> {
    fn same(&self, other: &Self, i: usize, kind: u8) -> bool {
        if i32::from(kind) == STRING_KIND {
            self.text.get(i) == other.text.get(i)
        } else {
            self.bits.get(i) == other.bits.get(i)
        }
    }

    fn value(&self, i: usize, kind: u8) -> Value {
        if i32::from(kind) == STRING_KIND {
            let text = self
                .text
                .get(i)
                .and_then(|t| core::str::from_utf8(t.as_bytes()).ok());
            return Value::Text(text.unwrap_or_default().to_owned());
        }
        let bits = self.bits[i];
        match kind {
            0 => Value::Bool(bits != 0),
            1 => Value::Int32(bits),
            _ => Value::Float(f32::from_bits(bits as u32)),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The import
// ---------------------------------------------------------------------------------------------

/// `net(op, a, b, c)` for the Sparkplug operations (30..=33).
static COMMAND_OWNER: AtomicU32 = AtomicU32::new(0);
static OWNER_SEQ: AtomicU32 = AtomicU32::new(0);

pub(super) fn release(token: &mut u32) {
    if *token == 0 {
        return;
    }
    let mut sp = SP.lock_scan();
    if sp.owner == std::mem::take(token) {
        let next = sp.cfg.version.wrapping_add(1);
        sp.cfg = Cfg::new();
        sp.cfg.version = next;
        sp.owner = 0;
        COMMAND_OWNER.store(0, Ordering::Release);
        sp.command_version = None;
        sp.inbox.clear();
        for text in &mut sp.text {
            text.len = 0;
        }
        sp.table_changed();
        for x in &BITS {
            x.store(0, Ordering::Release);
        }
        ONLINE.store(false, Ordering::Release);
    }
}

pub fn call(token: &mut u32, op: i32, a: i32, b: i32, c: i32, mem: &mut Mem<'_>) -> i32 {
    // Legacy publish-only programs never claim the command facility and keep their behavior.
    // NCMD config and mailbox belong to the single module that claimed them.
    if op == 30 && a == 62 {
        let mut sp = SP.lock_scan();
        if sp.owner != 0 && sp.owner != *token {
            return -1;
        }
        if *token == 0 {
            *token = OWNER_SEQ
                .fetch_add(1, Ordering::Relaxed)
                .wrapping_add(1)
                .max(1);
            sp.owner = *token;
            COMMAND_OWNER.store(*token, Ordering::Release);
            let next = sp.cfg.version.wrapping_add(1);
            sp.cfg = Cfg::new();
            sp.cfg.version = next;
            sp.command_version = None;
            sp.inbox.clear();
            for text in &mut sp.text {
                text.len = 0;
            }
            for x in &BITS {
                x.store(0, Ordering::Release);
            }
            sp.table_changed();
            ONLINE.store(false, Ordering::Release);
        }
        return 0;
    }
    let owner = COMMAND_OWNER.load(Ordering::Acquire);
    if (owner != 0 && owner != *token) || (owner == 0 && matches!(op, 36 | 37)) {
        return if matches!(op, 31 | 36 | 37) { -1 } else { 0 };
    }
    // The node keeps the MQTT client alive as the MQTT ops do.
    mqtt::touch();
    match op {
        30 => setup(a, b, c, mem),
        31 => declare(a, b, c, false, mem),
        36 => declare(a, b, c, true, mem),
        37 => take_command(a, b, c, mem),
        // Every step, per metric: atomics, not the lock (about 5 µs on the ESP32). The worker
        // takes the values in `poll`; the session state is atomics too.
        32 => {
            if let Some(v) = usize::try_from(a).ok().and_then(|i| BITS.get(i)) {
                v.store(b, Ordering::Release);
            }
            0
        }
        WRITE_STRING => write_text(a, b, c, mem),
        33 => match a {
            0 => i32::from(ONLINE.load(Ordering::Acquire)),
            1 => BIRTHS.load(Ordering::Acquire) as i32,
            _ => 0,
        },
        _ => 0,
    }
}

fn write_text(slot: i32, ptr: i32, len: i32, mem: &Mem<'_>) -> i32 {
    let Ok(slot) = usize::try_from(slot) else {
        return -1;
    };
    let value = if len == 0 {
        Some("")
    } else if len > 0 {
        mem.slice(ptr, (len as usize).min(TEXT_CAP))
            .and_then(bounded_text)
    } else {
        None
    };
    let Some(value) = value else {
        return -1;
    };
    let mut sp = SP.lock_scan();
    if !sp
        .cfg
        .metrics
        .get(slot)
        .is_some_and(|m| i32::from(m.kind) == STRING_KIND)
    {
        return -1;
    }
    sp.text[slot].set(value);
    0
}

/// Names are cut at 32 bytes, as in the C++ master (a cut character is dropped).
fn name_of(bytes: &[u8]) -> String {
    let mut s = String::from_utf8_lossy(bytes).into_owned();
    if bytes.len() >= MAX_NAME && s.ends_with('\u{FFFD}') {
        s.pop();
    }
    s
}

fn setup(code: i32, b: i32, c: i32, mem: &Mem<'_>) -> i32 {
    match code {
        1 | 2 => {
            let Some(bytes) = mem.slice(b, (c.max(0) as usize).min(MAX_NAME)) else {
                return 0;
            };
            let mut sp = SP.lock_scan();
            let field = if code == 1 {
                &mut sp.cfg.group
            } else {
                &mut sp.cfg.node
            };
            // Names from variables come every step: a new string only when the text changed.
            if field.as_bytes() != bytes {
                let text = name_of(bytes);
                if *field != text {
                    *field = text;
                    sp.inbox.clear();
                    sp.table_changed();
                }
            }
        }
        4 => {
            let mut sp = SP.lock_scan();
            let on = b != 0;
            if sp.cfg.enable != on {
                sp.cfg.enable = on;
                sp.inbox.disconnect();
                sp.table_changed();
            }
        }
        63 => {
            let mut sp = SP.lock_scan();
            if !sp.cfg.complete {
                sp.cfg.complete = true;
                sp.cfg.version = sp.cfg.version.wrapping_add(1);
            }
        }
        _ => {}
    }
    0
}

fn declare(ptr: i32, len: i32, kind: i32, writable: bool, mem: &Mem<'_>) -> i32 {
    if len <= 0 || len > MAX_NAME as i32 || !(0..=STRING_KIND).contains(&kind) {
        return -1;
    }
    let Some(bytes) = mem.read(ptr, len, MAX_NAME) else {
        return -1;
    };
    let name = if writable {
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return -1;
        };
        text.to_owned()
    } else {
        name_of(&bytes)
    };
    if name == REBIRTH || name == BD_SEQ || name.contains('\0') {
        return -1;
    }
    let kind = kind as u8;
    let mut sp = SP.lock_scan();
    if let Some(i) = sp.cfg.metrics.iter().position(|m| m.name == name) {
        if sp.cfg.metrics[i].writable != writable {
            return -1;
        }
        if sp.cfg.metrics[i].kind != kind {
            sp.inbox.clear();
            sp.cfg.metrics[i].kind = kind;
            sp.text[i].len = 0;
            BITS[i].store(0, Ordering::Release);
            sp.table_changed();
        }
        return i as i32;
    }
    if sp.cfg.metrics.len() >= MAX_METRICS {
        return -1;
    }
    sp.cfg.metrics.push(Def {
        name,
        kind,
        writable,
    });
    sp.table_changed();
    (sp.cfg.metrics.len() - 1) as i32
}

fn valid_segment(s: &str) -> bool {
    !s.is_empty()
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c, '+' | '#' | '/'))
}

pub(super) fn disconnect_commands() {
    let mut sp = SP.lock_ceiling();
    sp.command_version = None;
    sp.inbox.disconnect();
}

pub(super) fn on_command(topic: &[u8], data: &[u8]) {
    if !ONLINE.load(Ordering::Acquire) || data.len() > crab_sparkplug::command::MAX_COMMAND_BYTES {
        return;
    }
    let [Ok(ns), Ok(group), Ok(verb), Ok(node)] = split_command_topic(topic) else {
        return;
    };
    if ns != "spBv1.0" || verb != "NCMD" {
        return;
    }
    let mut sp = SP.lock_ceiling();
    let Shared {
        cfg,
        inbox,
        dirty,
        command_version,
        dirty_at,
        generation,
        ..
    } = &mut *sp;
    if !cfg.active()
        || *dirty
        || *command_version != Some(cfg.version)
        || group != cfg.group
        || node != cfg.node
    {
        return;
    }

    let mut targets = [const {
        Target {
            name: "",
            kind: 0,
            writable: false,
        }
    }; MAX_METRICS];
    for (target, m) in targets.iter_mut().zip(&cfg.metrics) {
        *target = Target {
            name: &m.name,
            kind: m.kind,
            writable: m.writable,
        };
    }
    if inbox.accept(data, &targets[..cfg.metrics.len()]) {
        *dirty = true;
        *dirty_at = (uptime_ms() as u32).wrapping_sub(SETTLE_MS);
        *generation = generation.wrapping_add(1);
    }
}

fn split_command_topic(topic: &[u8]) -> [Result<&str, ()>; 4] {
    let Ok(topic) = std::str::from_utf8(topic) else {
        return [Err(()); 4];
    };
    let mut parts = topic.split('/');
    let mut out = [Err(()); 4];
    for v in &mut out {
        *v = parts.next().ok_or(());
    }
    if parts.next().is_some() {
        return [Err(()); 4];
    }
    out
}

fn take_command(slot: i32, ptr: i32, cap: i32, mem: &mut Mem<'_>) -> i32 {
    let Ok(index) = usize::try_from(slot) else {
        return -1;
    };
    let mut sp = SP.lock_scan();
    if !ONLINE.load(Ordering::Acquire)
        || !sp.cfg.active()
        || sp.dirty
        || sp.command_version != Some(sp.cfg.version)
    {
        return -1;
    }
    let Some(def) = sp.cfg.metrics.get(index).filter(|d| d.writable) else {
        return -1;
    };
    let kind = def.kind;
    let needed = if kind == 3 {
        crab_sparkplug::command::MAX_COMMAND_TEXT
    } else {
        4
    };
    if cap < needed as i32 || mem.slice(ptr, needed).is_none() {
        return -1;
    }
    let Some((bits, text)) = sp.inbox.take(index) else {
        return -1;
    };
    let scalar = bits.to_le_bytes();
    let bytes = if kind == 3 { text } else { &scalar };
    if !mem.write(ptr, bytes) {
        return -1;
    }
    let len = bytes.len();
    if kind == STRING_KIND as u8 {
        let mut value = [0; TEXT_CAP];
        value[..len].copy_from_slice(bytes);
        sp.text[index].bytes[..len].copy_from_slice(&value[..len]);
        sp.text[index].len = len as u8;
    } else {
        BITS[index].store(bits, Ordering::Release);
    }
    // A zero return from an old master never looks like even an empty command.
    len as i32 + 1
}

// ---------------------------------------------------------------------------------------------
// The session
// ---------------------------------------------------------------------------------------------

/// Values of the metrics as the steps write them (op 32).
static BITS: [AtomicI32; MAX_METRICS] = [const { AtomicI32::new(0) }; MAX_METRICS];

/// `spdump <ms>`: NDEATH, NBIRTH and NDATA (all metrics) as hex, nothing is sent. Runs on the scan
/// (a command): the setup is copied under the lock, the encoding and the printing come after it.
pub(super) fn dump(ts_ms: u64) {
    let cfg = SP.lock_scan().cfg.clone();
    let text = if cfg.has_text() {
        let mut text = vec![MetricText::EMPTY; cfg.metrics.len()];
        text.copy_from_slice(&SP.lock_scan().text[..cfg.metrics.len()]);
        text
    } else {
        Vec::new()
    };
    let n = cfg.metrics.len().min(MAX_METRICS);
    let mut bits = [0i32; MAX_METRICS];
    for (b, v) in bits.iter_mut().zip(&BITS).take(n) {
        *b = v.load(Ordering::Acquire);
    }
    let values = Values {
        bits: &bits[..n],
        text: &text,
    };
    let bd_seq = BD_SEQ_NOW.load(Ordering::Acquire);
    let messages = [
        cfg.death(bd_seq),
        cfg.birth(bd_seq, Some(ts_ms), 0, values),
        cfg.data(
            Some(ts_ms),
            1,
            true,
            values,
            Values {
                bits: &[],
                text: &[],
            },
        ),
    ];
    for (topic, bytes) in &messages {
        if bytes.len() > cfg.max_payload() {
            println!("sp {topic} too-big");
        } else {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            println!("sp {topic} {hex}");
        }
    }
    println!(
        "sp state online={} births={} bdseq={} metrics={} toobig={}",
        u8::from(ONLINE.load(Ordering::Acquire)),
        BIRTHS.load(Ordering::Acquire),
        bd_seq,
        cfg.metrics.len(),
        TOO_BIG.load(Ordering::Relaxed)
    );
    println!("ok");
}
