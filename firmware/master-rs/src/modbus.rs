//! Modbus (RTU and TCP, master and slave) for the Rust master, without any hardware.
//!
//! This is a port of the part of the FLProg Modbus library that the old C++ master used. The board glue only moves bytes
//! between a [`Transport`] (a UART driver or a TCP stream) and the engines here; time is passed in
//! as `now_ms`, so everything runs in desktop tests.
//!
//! Layout:
//! - [`Tables`]: holding / input registers, coils, discrete inputs with typed access;
//! - frame codec: [`crc16`], [`Request`], RTU and MBAP framing helpers;
//! - [`SlaveUnit`] (request -> reply), [`RtuSlave`], [`TcpSlave`];
//! - [`Master`] (RTU or TCP polling engine over up to four remote slaves);
//! - [`ModbusHost`]: the `modbus(op, a, b, c, d)` import of WASM modules.
//!
//! Differences from the C++ library are listed in the comments marked `Flprog:`.

use alloc::vec;
use alloc::vec::Vec;

/// Largest frame (unit id + PDU, without CRC or MBAP header) the engines accept.
pub const MAX_FRAME: usize = 250;
/// Registers or coils moved by one request (the library's limit).
pub const MAX_REGS: usize = 25;
/// Largest table the host creates, to keep the heap safe from a bad setting.
pub const MAX_TABLE: usize = 4096;

/// Error code: the remote slave did not answer in time (`getLastError` of the library).
pub const ERR_TIMEOUT: u8 = 244;
/// Error code: bad CRC.
pub const ERR_CRC: u8 = 252;
/// Error code: malformed frame, wrong MBAP header, unit or function.
pub const ERR_FRAME: u8 = 253;
/// What the master reports for a slave address it does not know.
pub const ERR_NO_SLAVE: u8 = 50;

// ---------------------------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------------------------

/// A Modbus data table. The order of the variants is the selector of the module import
/// (`b & 3`: holding, input, coil, discrete).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Table {
    Holding,
    Input,
    Coil,
    Discrete,
}

impl Table {
    /// The master polls tables in this order (as `firstTabe` / `nextTable` do).
    const POLL_ORDER: [Table; 4] = [Table::Coil, Table::Discrete, Table::Input, Table::Holding];

    /// Table from the low two bits of the module's selector.
    pub fn from_selector(b: i32) -> Table {
        match b & 3 {
            0 => Table::Holding,
            1 => Table::Input,
            2 => Table::Coil,
            _ => Table::Discrete,
        }
    }

    fn index(self) -> usize {
        match self {
            Table::Holding => 0,
            Table::Input => 1,
            Table::Coil => 2,
            Table::Discrete => 3,
        }
    }

    fn is_bits(self) -> bool {
        matches!(self, Table::Coil | Table::Discrete)
    }

    /// The next table after `self` in the polling order (`None` after the last one).
    fn poll_next(self, has: impl Fn(Table) -> bool) -> Option<Table> {
        let at = Self::POLL_ORDER.iter().position(|t| *t == self)?;
        Self::POLL_ORDER[at + 1..].iter().copied().find(|t| has(*t))
    }
}

/// One table: addresses are `0..size`. Bits are stored as 0 or 1.
#[derive(Debug, Clone)]
struct DataTable {
    cells: Vec<i16>,
    /// Set by a change made by the program; the master sends such cells to the slave.
    dirty: Vec<bool>,
    bits: bool,
}

impl DataTable {
    fn new(table: Table, size: usize) -> Self {
        DataTable {
            cells: vec![0; size],
            dirty: vec![false; size],
            bits: table.is_bits(),
        }
    }

    fn size(&self) -> usize {
        self.cells.len()
    }

    fn get(&self, addr: i32) -> Option<usize> {
        usize::try_from(addr).ok().filter(|a| *a < self.size())
    }

    fn word(&self, addr: i32) -> i16 {
        match self.get(addr) {
            Some(i) if !self.bits => self.cells[i],
            _ => 0,
        }
    }

    fn bit(&self, addr: i32) -> bool {
        match self.get(addr) {
            Some(i) if self.bits => self.cells[i] != 0,
            _ => false,
        }
    }

    /// A write of the program: flags the cell for sending when the value changed.
    fn save(&mut self, addr: i32, value: i16) {
        if let Some(i) = self.get(addr) {
            if self.cells[i] != value {
                self.cells[i] = value;
                self.dirty[i] = true;
            }
        }
    }

    /// A write that came from the network: no flag.
    fn put(&mut self, addr: i32, value: i16) {
        if let Some(i) = self.get(addr) {
            self.cells[i] = value;
        }
    }

    /// A read reply: a cell the program changed and the slave has not taken yet keeps its value.
    fn refresh(&mut self, addr: i32, value: i16) {
        if let Some(i) = self.get(addr) {
            if !self.dirty[i] {
                self.cells[i] = value;
            }
        }
    }
}

/// The four tables of a slave (own or remote) with the typed access of `ModbusMainData`.
#[derive(Debug, Clone)]
pub struct Tables {
    slots: [Option<DataTable>; 4],
    /// A remote slave in a master: the program may only save to holding registers and coils.
    master_side: bool,
}

impl Tables {
    pub fn new(master_side: bool) -> Self {
        Tables {
            slots: [None, None, None, None],
            master_side,
        }
    }

    /// Creates (or re-creates, empty) a table of `size` cells.
    pub fn configure(&mut self, table: Table, size: usize) {
        self.slots[table.index()] = Some(DataTable::new(table, size.min(MAX_TABLE)));
    }

    pub fn has(&self, table: Table) -> bool {
        self.slots[table.index()].is_some()
    }

    pub fn size(&self, table: Table) -> usize {
        self.slots[table.index()]
            .as_ref()
            .map_or(0, DataTable::size)
    }

    fn slot(&self, table: Table) -> Option<&DataTable> {
        self.slots[table.index()].as_ref()
    }

    fn slot_mut(&mut self, table: Table) -> Option<&mut DataTable> {
        self.slots[table.index()].as_mut()
    }

    fn can_save(&self, table: Table) -> bool {
        self.has(table) && (!self.master_side || matches!(table, Table::Holding | Table::Coil))
    }

    /// `readInteger`: one register as a signed 16-bit value (0 if absent).
    pub fn read_int(&self, table: Table, addr: i32) -> i16 {
        self.slot(table).map_or(0, |t| t.word(addr))
    }

    /// `readFloat`: two registers, high word first (the library's default order ABCD).
    /// Flprog: an absent second register gives garbage in C++, here 0.0.
    pub fn read_float(&self, table: Table, addr: i32) -> f32 {
        let Some(t) = self.slot(table) else {
            return 0.0;
        };
        if t.get(addr).is_none() || t.get(addr + 1).is_none() {
            return 0.0;
        }
        let hi = t.word(addr) as u16 as u32;
        let lo = t.word(addr + 1) as u16 as u32;
        f32::from_bits(hi << 16 | lo)
    }

    /// `readBool`.
    pub fn read_bool(&self, table: Table, addr: i32) -> bool {
        self.slot(table).is_some_and(|t| t.bit(addr))
    }

    /// `saveInteger`.
    pub fn save_int(&mut self, table: Table, addr: i32, value: i16) {
        if !self.can_save(table) || table.is_bits() {
            return;
        }
        if let Some(t) = self.slot_mut(table) {
            t.save(addr, value);
        }
    }

    /// `saveFloat`: high word at `addr`, low word at `addr + 1`; a missing second register is
    /// skipped silently, as in the library.
    pub fn save_float(&mut self, table: Table, addr: i32, value: f32) {
        if !self.can_save(table) || table.is_bits() {
            return;
        }
        let bits = value.to_bits();
        if let Some(t) = self.slot_mut(table) {
            t.save(addr, (bits >> 16) as u16 as i16);
            t.save(addr + 1, bits as u16 as i16);
        }
    }

    /// `saveBool`.
    pub fn save_bool(&mut self, table: Table, addr: i32, value: bool) {
        if !self.can_save(table) || !table.is_bits() {
            return;
        }
        if let Some(t) = self.slot_mut(table) {
            t.save(addr, i16::from(value));
        }
    }

    fn first_dirty(&self, table: Table) -> Option<usize> {
        self.slot(table)?.dirty.iter().position(|d| *d)
    }

    fn is_dirty(&self, table: Table, addr: usize) -> bool {
        self.slot(table)
            .is_some_and(|t| t.dirty.get(addr).copied().unwrap_or(false))
    }

    /// A good write reply: the cell is clean unless the program changed it while the write was out.
    fn sent(&mut self, table: Table, addr: usize, value: i16) {
        if let Some(t) = self.slot_mut(table) {
            if t.cells.get(addr) == Some(&value) {
                t.dirty[addr] = false;
            }
        }
    }

    /// Checks `count` cells from `start` for a slave reply: at most [`MAX_REGS`], all present.
    fn range_ok(&self, table: Table, start: usize, count: usize) -> bool {
        count <= MAX_REGS && start + count <= self.size(table)
    }

    /// Serves a request as a slave. `Err` is a Modbus exception code.
    fn serve(&mut self, req: &Request) -> Result<Vec<u8>, u8> {
        let table = req.table();
        if !self.has(table) {
            return Err(1);
        }
        let function = req.function();
        match req {
            Request::ReadBits { start, count, .. } => {
                let (s, n) = (*start as usize, *count as usize);
                if !self.range_ok(table, s, n) {
                    return Err(2);
                }
                let mut out = vec![function, n.div_ceil(8) as u8];
                out.extend(pack_bits(
                    (0..n).map(|i| self.read_bool(table, (s + i) as i32)),
                ));
                Ok(out)
            }
            Request::ReadWords { start, count, .. } => {
                let (s, n) = (*start as usize, *count as usize);
                if !self.range_ok(table, s, n) {
                    return Err(2);
                }
                let mut out = vec![function, (n * 2) as u8];
                for i in 0..n {
                    out.extend(self.read_int(table, (s + i) as i32).to_be_bytes());
                }
                Ok(out)
            }
            Request::WriteCoil { addr, on } => {
                if !self.range_ok(table, *addr as usize, 1) {
                    return Err(2);
                }
                self.put_bit(*addr as i32, *on);
                let mut out = vec![function];
                out.extend(addr.to_be_bytes());
                out.extend(if *on { [0xFF, 0] } else { [0, 0] });
                Ok(out)
            }
            Request::WriteRegister { addr, value } => {
                if !self.range_ok(table, *addr as usize, 1) {
                    return Err(2);
                }
                self.put_word(*addr as i32, *value);
                let mut out = vec![function];
                out.extend(addr.to_be_bytes());
                out.extend(value.to_be_bytes());
                Ok(out)
            }
            Request::WriteCoils { start, values } => {
                if !self.range_ok(table, *start as usize, values.len()) {
                    return Err(2);
                }
                for (i, v) in values.iter().enumerate() {
                    self.put_bit(*start as i32 + i as i32, *v);
                }
                let mut out = vec![function];
                out.extend(start.to_be_bytes());
                out.extend((values.len() as u16).to_be_bytes());
                Ok(out)
            }
            Request::WriteRegisters { start, values } => {
                if !self.range_ok(table, *start as usize, values.len()) {
                    return Err(2);
                }
                for (i, v) in values.iter().enumerate() {
                    self.put_word(*start as i32 + i as i32, *v);
                }
                let mut out = vec![function];
                out.extend(start.to_be_bytes());
                out.extend((values.len() as u16).to_be_bytes());
                Ok(out)
            }
        }
    }

    fn put_bit(&mut self, addr: i32, on: bool) {
        if let Some(t) = self.slot_mut(Table::Coil) {
            t.put(addr, i16::from(on));
        }
    }

    fn put_word(&mut self, addr: i32, value: i16) {
        if let Some(t) = self.slot_mut(Table::Holding) {
            t.put(addr, value);
        }
    }
}

/// Bits into bytes, the first bit in the lowest bit of the first byte.
fn pack_bits(bits: impl Iterator<Item = bool>) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for (i, b) in bits.enumerate() {
        if i % 8 == 0 {
            out.push(0);
        }
        if b {
            *out.last_mut().expect("a byte was pushed") |= 1 << (i % 8);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Frame codec
// ---------------------------------------------------------------------------------------------

/// CRC16 of Modbus (polynomial 0xA001, start 0xFFFF).
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for b in data {
        crc ^= u16::from(*b);
        for _ in 0..8 {
            let low = crc & 1 != 0;
            crc >>= 1;
            if low {
                crc ^= 0xA001;
            }
        }
    }
    crc
}

/// The body with the CRC appended (low byte first), ready for the wire.
pub fn with_crc(body: &[u8]) -> Vec<u8> {
    let mut out = body.to_vec();
    out.extend(crc16(body).to_le_bytes());
    out
}

/// Whether a whole RTU frame (with its CRC) is consistent.
pub fn crc_ok(frame: &[u8]) -> bool {
    frame.len() >= 4 && {
        let n = frame.len() - 2;
        crc16(&frame[..n]).to_le_bytes() == [frame[n], frame[n + 1]]
    }
}

/// Size of an RTU request that starts with `buf`, or 0 while it is not known. An unsupported
/// function is taken as 8 bytes, so a good frame of it gets exception 1 instead of piling up.
pub fn request_frame_size(buf: &[u8]) -> usize {
    if buf.len() < 2 {
        return 0;
    }
    let f = buf[1];
    if f & 0x80 != 0 {
        return 5;
    }
    if f != 15 && f != 16 {
        return 8;
    }
    if buf.len() < 7 {
        return 0;
    }
    buf[6] as usize + 9
}

/// Size of an RTU response that starts with `buf` (see [`request_frame_size`]).
pub fn response_frame_size(buf: &[u8]) -> usize {
    if buf.len() < 2 {
        return 0;
    }
    let f = buf[1];
    if f & 0x80 != 0 {
        return 5;
    }
    if (7..15).contains(&f) || f > 16 {
        return 0;
    }
    if f > 4 {
        return 8;
    }
    if buf.len() < 3 {
        return 0;
    }
    buf[2] as usize + 5
}

/// The 3.5-character silence of RTU in microseconds (fixed 1750 us above 19200 baud).
pub fn t35_us(speed: u32) -> u32 {
    if speed > 19_200 {
        1750
    } else {
        38_500_000 / speed.max(1)
    }
}

/// Silence, in characters, that ends an RTU frame: above t3.5 because the UART driver hands bytes
/// over every 16 or after 3 idle characters (`board/modbus.rs`); CRC resync covers the rest.
pub const FRAME_GAP_CHARS: u64 = 24;

/// [`FRAME_GAP_CHARS`] in ms (11 bits per character), plus 1 ms for the ms clock, at least 2 ms.
fn rtu_gap_ms(speed: u32) -> u64 {
    (FRAME_GAP_CHARS * 11_000)
        .div_ceil(u64::from(speed.max(1)))
        .max(1)
        + 1
}

/// Time to send `len` bytes (11 bits per character, rounded up), in milliseconds.
pub fn frame_time_ms(len: usize, speed: u32) -> u64 {
    let speed = u64::from(speed.max(1));
    (len as u64 * 11 * 1000).div_ceil(speed).max(1)
}

/// A request of the supported functions 1, 2, 3, 4, 5, 6, 15 and 16.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Function 1 (coils) or 2 (discrete inputs).
    ReadBits {
        table: Table,
        start: u16,
        count: u16,
    },
    /// Function 3 (holding registers) or 4 (input registers).
    ReadWords {
        table: Table,
        start: u16,
        count: u16,
    },
    /// Function 5.
    WriteCoil { addr: u16, on: bool },
    /// Function 6.
    WriteRegister { addr: u16, value: i16 },
    /// Function 15.
    WriteCoils { start: u16, values: Vec<bool> },
    /// Function 16.
    WriteRegisters { start: u16, values: Vec<i16> },
}

impl Request {
    pub fn function(&self) -> u8 {
        match self {
            Request::ReadBits { table, .. } => {
                if *table == Table::Coil {
                    1
                } else {
                    2
                }
            }
            Request::ReadWords { table, .. } => {
                if *table == Table::Holding {
                    3
                } else {
                    4
                }
            }
            Request::WriteCoil { .. } => 5,
            Request::WriteRegister { .. } => 6,
            Request::WriteCoils { .. } => 15,
            Request::WriteRegisters { .. } => 16,
        }
    }

    /// The table the request works on.
    pub fn table(&self) -> Table {
        match self {
            Request::ReadBits { table, .. } | Request::ReadWords { table, .. } => *table,
            Request::WriteCoil { .. } | Request::WriteCoils { .. } => Table::Coil,
            Request::WriteRegister { .. } | Request::WriteRegisters { .. } => Table::Holding,
        }
    }

    /// Unit id + PDU (no CRC, no MBAP header).
    pub fn encode(&self, unit: u8) -> Vec<u8> {
        let mut out = vec![unit, self.function()];
        match self {
            Request::ReadBits { start, count, .. } | Request::ReadWords { start, count, .. } => {
                out.extend(start.to_be_bytes());
                out.extend(count.to_be_bytes());
            }
            Request::WriteCoil { addr, on } => {
                out.extend(addr.to_be_bytes());
                out.extend(if *on { [0xFF, 0] } else { [0, 0] });
            }
            Request::WriteRegister { addr, value } => {
                out.extend(addr.to_be_bytes());
                out.extend(value.to_be_bytes());
            }
            Request::WriteCoils { start, values } => {
                out.extend(start.to_be_bytes());
                out.extend((values.len() as u16).to_be_bytes());
                let bytes = pack_bits(values.iter().copied());
                out.push(bytes.len() as u8);
                out.extend(bytes);
            }
            Request::WriteRegisters { start, values } => {
                out.extend(start.to_be_bytes());
                out.extend((values.len() as u16).to_be_bytes());
                out.push((values.len() * 2) as u8);
                for v in values {
                    out.extend(v.to_be_bytes());
                }
            }
        }
        out
    }

    /// Parses unit id + PDU. `Err` is the exception code to answer with: 1 for a function that is
    /// not supported, 3 for a frame that is too short or inconsistent.
    pub fn parse(body: &[u8]) -> Result<Request, u8> {
        if body.len() < 2 {
            return Err(3);
        }
        let word = |i: usize| u16::from_be_bytes([body[i], body[i + 1]]);
        let f = body[1];
        if !matches!(f, 1..=6 | 15 | 16) {
            return Err(1);
        }
        if body.len() < 6 {
            return Err(3);
        }
        let (a, b) = (word(2), word(4));
        Ok(match f {
            1 | 2 => Request::ReadBits {
                table: if f == 1 { Table::Coil } else { Table::Discrete },
                start: a,
                count: b,
            },
            3 | 4 => Request::ReadWords {
                table: if f == 3 { Table::Holding } else { Table::Input },
                start: a,
                count: b,
            },
            5 => Request::WriteCoil {
                addr: a,
                on: body[4] == 0xFF,
            },
            6 => Request::WriteRegister {
                addr: a,
                value: b as i16,
            },
            _ => {
                if body.len() < 7 {
                    return Err(3);
                }
                let (n, bytes) = (b as usize, body[6] as usize);
                if body.len() < 7 + bytes {
                    return Err(3);
                }
                let data = &body[7..7 + bytes];
                if f == 15 {
                    if bytes < n.div_ceil(8) {
                        return Err(3);
                    }
                    let values = (0..n).map(|i| data[i / 8] >> (i % 8) & 1 != 0).collect();
                    Request::WriteCoils { start: a, values }
                } else {
                    if bytes != n * 2 {
                        return Err(3);
                    }
                    let values = (0..n)
                        .map(|i| i16::from_be_bytes([data[2 * i], data[2 * i + 1]]))
                        .collect();
                    Request::WriteRegisters { start: a, values }
                }
            }
        })
    }
}

/// An MBAP-framed message of Modbus TCP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MbapFrame {
    pub txn: u16,
    pub proto: u16,
    /// Unit id + PDU.
    pub body: Vec<u8>,
}

/// `[txn][proto][length][unit + PDU]`.
pub fn mbap_encode(txn: u16, proto: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + body.len());
    out.extend(txn.to_be_bytes());
    out.extend(proto.to_be_bytes());
    out.extend((body.len() as u16).to_be_bytes());
    out.extend(body);
    out
}

/// Takes one whole frame off the front of a stream buffer. A header with a zero or too big length
/// resets the buffer (as the library does).
pub fn mbap_take(buf: &mut Vec<u8>) -> Option<MbapFrame> {
    if buf.len() < 6 {
        return None;
    }
    let len = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    if len == 0 || len > MAX_FRAME {
        buf.clear();
        return None;
    }
    if buf.len() < 6 + len {
        return None;
    }
    let frame = MbapFrame {
        txn: u16::from_be_bytes([buf[0], buf[1]]),
        proto: u16::from_be_bytes([buf[2], buf[3]]),
        body: buf[6..6 + len].to_vec(),
    };
    buf.drain(..6 + len);
    Some(frame)
}

// ---------------------------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------------------------

/// Bytes in and out: a UART driver for RTU, a TCP stream for Modbus TCP. Nothing here may block.
pub trait Transport {
    /// Queues the bytes for sending.
    fn send(&mut self, bytes: &[u8]);
    /// Appends everything received since the last call to `buf`.
    fn receive(&mut self, buf: &mut Vec<u8>);
    /// TCP: whether the stream is connected (a UART is always "connected").
    fn is_connected(&mut self) -> bool {
        true
    }
    /// TCP master: start connecting to the server (called on every poll while not connected, so
    /// it must be cheap and idempotent).
    fn connect(&mut self) {}
    /// TCP master: drop the connection (after a timeout).
    fn close(&mut self) {}
    /// TCP master: the next calls are about the slave with this index (each slave may have its
    /// own server address, so its own connection). Called whenever a request is chosen.
    fn select(&mut self, _remote: usize) {}
}

fn drain<T: Transport>(t: &mut T) {
    let mut sink = Vec::new();
    t.receive(&mut sink);
}

// ---------------------------------------------------------------------------------------------
// Slave
// ---------------------------------------------------------------------------------------------

/// The slave logic shared by RTU and TCP: own tables, own address and the last error.
#[derive(Debug, Clone)]
pub struct SlaveUnit {
    address: u8,
    pub tables: Tables,
    last_error: u8,
}

impl SlaveUnit {
    pub fn new(address: u8) -> Self {
        SlaveUnit {
            address,
            tables: Tables::new(false),
            last_error: 0,
        }
    }

    pub fn address(&self) -> u8 {
        self.address
    }

    /// `getLastError`: 0 after a good request, the exception code (1, 2, 3) after a refused one,
    /// 252 for a CRC error and 253 for a bad frame.
    pub fn last_error(&self) -> u8 {
        self.last_error
    }

    pub fn set_last_error(&mut self, code: u8) {
        self.last_error = code;
    }

    /// Whether a frame for `unit` is ours: our address, the broadcast 0, or any if ours is 0.
    pub fn accepts(&self, unit: u8) -> bool {
        self.address == 0 || unit == self.address || unit == 0
    }

    /// Handles unit id + PDU (the address filter and the CRC / MBAP checks are done by the
    /// caller). Returns the reply (unit id + PDU), or `None` for a broadcast.
    /// Flprog: the exception reply carries our unit id (C++ always wrote 1) and the count
    /// in the reply of function 16 is the whole word.
    pub fn handle(&mut self, body: &[u8]) -> Option<Vec<u8>> {
        if body.len() < 2 {
            return None;
        }
        let unit = body[0];
        let reply = match Request::parse(body).and_then(|r| self.tables.serve(&r)) {
            Ok(pdu) => {
                self.last_error = 0;
                let mut out = vec![unit];
                out.extend(pdu);
                out
            }
            Err(code) => {
                self.last_error = code;
                vec![unit, body[1] | 0x80, code]
            }
        };
        (unit != 0).then_some(reply)
    }
}

#[derive(Debug, Clone)]
enum SlaveState {
    Idle,
    /// A whole request is waiting for the pause before it is answered.
    Pause {
        frame: Vec<u8>,
        at: u64,
    },
    /// The reply is going out.
    Sending {
        until: u64,
    },
}

/// Modbus RTU slave: poll it with the UART.
#[derive(Debug, Clone)]
pub struct RtuSlave {
    pub unit: SlaveUnit,
    speed: u32,
    rx: Vec<u8>,
    last_rx: u64,
    /// Bytes are being dropped one by one after a bad CRC: no new CRC error is noted meanwhile.
    resync: bool,
    state: SlaveState,
    pause_ms: u64,
}

impl RtuSlave {
    pub fn new(address: u8, speed: u32) -> Self {
        let speed = if speed == 0 { 9600 } else { speed };
        RtuSlave {
            unit: SlaveUnit::new(address),
            speed,
            rx: Vec::new(),
            last_rx: 0,
            resync: false,
            state: SlaveState::Idle,
            // The library waits 10 ms before it answers; never less than the 3.5-character silence.
            pause_ms: 10u64.max(u64::from(t35_us(speed)).div_ceil(1000)),
        }
    }

    pub fn poll<T: Transport>(&mut self, now_ms: u64, t: &mut T) {
        match core::mem::replace(&mut self.state, SlaveState::Idle) {
            SlaveState::Sending { until } if now_ms < until => {
                self.state = SlaveState::Sending { until };
                return;
            }
            SlaveState::Pause { frame, at } => {
                if now_ms < at {
                    self.state = SlaveState::Pause { frame, at };
                } else {
                    self.execute(now_ms, &frame, t);
                }
                return;
            }
            _ => {}
        }
        let before = self.rx.len();
        t.receive(&mut self.rx);
        if self.rx.len() == before {
            // Silence ends a frame: what is buffered will not grow, so search it to the end. Only
            // checked when nothing came, so a late poll is not taken for silence on the line.
            if !self.rx.is_empty() && now_ms.saturating_sub(self.last_rx) >= rtu_gap_ms(self.speed)
            {
                let frame = self.next_frame(true);
                self.rx.clear();
                self.resync = false;
                if let Some(frame) = frame {
                    self.state = SlaveState::Pause {
                        frame,
                        at: now_ms + self.pause_ms,
                    };
                }
            }
            return;
        }
        self.last_rx = now_ms;
        if self.rx.len() > MAX_FRAME + 2 {
            let extra = self.rx.len() - (MAX_FRAME + 2);
            self.rx.drain(..extra);
            self.resync = true;
        }
        if let Some(frame) = self.next_frame(false) {
            self.state = SlaveState::Pause {
                frame,
                at: now_ms + self.pause_ms,
            };
        }
    }

    /// Takes the first whole frame with a good CRC addressed to us; bytes that do not start one
    /// are dropped one at a time (resync), as are good frames for other slaves on the line.
    /// `flush`: no more bytes will come, so a frame that cannot complete is dropped too.
    fn next_frame(&mut self, flush: bool) -> Option<Vec<u8>> {
        while !self.rx.is_empty() {
            let size = request_frame_size(&self.rx);
            if size != 0 && self.rx.len() >= size {
                if crc_ok(&self.rx[..size]) {
                    self.resync = false;
                    let frame: Vec<u8> = self.rx.drain(..size).collect();
                    if self.unit.accepts(frame[0]) {
                        return Some(frame);
                    }
                    continue;
                }
                if !self.resync && self.unit.accepts(self.rx[0]) {
                    self.unit.set_last_error(ERR_CRC);
                }
                self.resync = true;
            } else if !flush {
                return None;
            }
            self.rx.remove(0);
        }
        None
    }

    fn execute<T: Transport>(&mut self, now_ms: u64, frame: &[u8], t: &mut T) {
        if let Some(reply) = self.unit.handle(&frame[..frame.len() - 2]) {
            let bytes = with_crc(&reply);
            drain(t);
            t.send(&bytes);
            self.state = SlaveState::Sending {
                until: now_ms + frame_time_ms(bytes.len(), self.speed),
            };
        }
    }
}

/// Modbus TCP slave: poll it with the accepted connection.
#[derive(Debug, Clone)]
pub struct TcpSlave {
    pub unit: SlaveUnit,
    rx: Vec<u8>,
    rx_started: u64,
}

impl TcpSlave {
    pub fn new(address: u8) -> Self {
        TcpSlave {
            unit: SlaveUnit::new(address),
            rx: Vec::new(),
            rx_started: 0,
        }
    }

    pub fn poll<T: Transport>(&mut self, now_ms: u64, t: &mut T) {
        if !t.is_connected() {
            self.rx.clear();
            return;
        }
        // A frame that does not complete in a second is dropped.
        if !self.rx.is_empty() && now_ms.saturating_sub(self.rx_started) >= 1000 {
            self.rx.clear();
        }
        let before = self.rx.len();
        t.receive(&mut self.rx);
        if before == 0 && !self.rx.is_empty() {
            self.rx_started = now_ms;
        }
        while let Some(frame) = mbap_take(&mut self.rx) {
            if !self.unit.accepts(frame.body[0]) {
                continue;
            }
            if frame.proto != 0 {
                self.unit.set_last_error(ERR_FRAME);
                continue;
            }
            if let Some(reply) = self.unit.handle(&frame.body) {
                t.send(&mbap_encode(frame.txn, frame.proto, &reply));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Master
// ---------------------------------------------------------------------------------------------

/// How a master talks to one remote slave.
#[derive(Debug, Clone)]
pub struct RemoteConfig {
    /// Slave address (Unit ID for TCP).
    pub address: u8,
    /// Pause between two polling cycles of this slave.
    pub period_ms: u32,
    /// How long to wait for an answer.
    pub timeout_ms: u32,
    /// Sizes of the tables in the selector order: holding, input, coils, discrete (0 = none).
    pub sizes: [usize; 4],
}

#[derive(Debug, Clone)]
struct Remote {
    address: u8,
    period_ms: u64,
    timeout_ms: u64,
    tables: Tables,
    last_request: u64,
    init: bool,
    online: bool,
    last_error: u8,
    /// No requests to this slave before this time (after a timeout).
    pause_until: u64,
    /// Failed requests in a row; each doubles the pause, so a dead slave steals ever less time.
    fails: u8,
}

impl Remote {
    fn new(cfg: &RemoteConfig) -> Self {
        let mut tables = Tables::new(true);
        for (i, size) in cfg.sizes.iter().enumerate() {
            if *size > 0 {
                tables.configure(Table::from_selector(i as i32), *size);
            }
        }
        Remote {
            address: cfg.address,
            period_ms: u64::from(cfg.period_ms),
            // Flprog: a zero timeout would expire at once; take the library's default instead.
            timeout_ms: if cfg.timeout_ms == 0 {
                1000
            } else {
                u64::from(cfg.timeout_ms)
            },
            tables,
            last_request: 0,
            init: false,
            // Not online until the first good reply: `ok` means the device answers.
            online: false,
            last_error: 0,
            pause_until: 0,
            fails: 0,
        }
    }

    fn first_table(&self) -> Option<Table> {
        Table::POLL_ORDER
            .iter()
            .copied()
            .find(|t| self.tables.has(*t))
    }

    fn paused(&self, now: u64) -> bool {
        now < self.pause_until
    }

    fn is_ready(&self, now: u64) -> bool {
        !self.paused(now)
            && self.first_table().is_some()
            && (!self.init || now.saturating_sub(self.last_request) >= self.period_ms)
    }

    /// A request failed: offline. After no answer or a broken reply (not an exception: the slave
    /// is alive) the next request waits its own period and timeout, doubled per failure in a row
    /// and capped, so a dead slave does not hold up the live ones (one request per timeout) long.
    fn fail(&mut self, now: u64, code: u8) {
        self.last_error = code;
        self.online = false;
        if !matches!(code, ERR_TIMEOUT | ERR_CRC | ERR_FRAME) {
            return;
        }
        self.fails = self.fails.saturating_add(1);
        let base = self.period_ms + self.timeout_ms;
        let shift = u32::from(self.fails - 1).min(4);
        self.pause_until = now + (base << shift).clamp(base, OFFLINE_PAUSE_MAX_MS.max(base));
    }

    fn has_write(&self, now: u64) -> bool {
        !self.paused(now)
            && (self.tables.first_dirty(Table::Holding).is_some()
                || self.tables.first_dirty(Table::Coil).is_some())
    }
}

/// How a master frames its messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Rtu,
    Tcp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MasterState {
    Ready,
    /// TCP: waiting for the connection before sending.
    Connecting {
        since: u64,
    },
    /// RTU: the request is going out.
    Sending {
        until: u64,
    },
    Waiting {
        since: u64,
    },
    /// RTU: the pause between a reply and the next request.
    Pause {
        until: u64,
    },
}

#[derive(Debug, Clone)]
struct Telegram {
    remote: usize,
    request: Request,
    start: usize,
    count: usize,
}

/// Most remote slaves one master polls (the editor's «Макс. slave» is at most this). Each takes
/// eight setting codes from 16; code 63 (commit) falls in the gap after the fifth one's last code.
pub const MAX_REMOTES: usize = 32;
/// Longest pause before a slave that keeps timing out is asked again.
const OFFLINE_PAUSE_MAX_MS: u64 = 10_000;
/// Size of the setting table: codes below 16 and eight per remote slave.
/// First setting code of the per-slave server addresses of a TCP master: slave n has its IP at
/// `ENDPOINT_BASE + 2n` (first octet lowest, 0 = the master's) and its port at `+ 2n + 1` (0 = the
/// master's).
pub const ENDPOINT_BASE: usize = 16 + 8 * MAX_REMOTES;
const SETTINGS: usize = ENDPOINT_BASE + 2 * MAX_REMOTES;

/// Modbus master (RTU or TCP): polls up to [`MAX_REMOTES`] remote slaves in turn and writes what the program
/// changed. Drive it with [`Master::poll`].
#[derive(Debug, Clone)]
pub struct Master {
    framing: Framing,
    speed: u32,
    remotes: Vec<Remote>,
    state: MasterState,
    /// Polling cursor: the slave, its table and the first and last address of the last chunk.
    current: Option<usize>,
    cur_table: Table,
    cur_start: usize,
    cur_last: usize,
    tele: Option<Telegram>,
    rx: Vec<u8>,
    last_rx: u64,
    txn: u16,
    pause_ms: u64,
    /// The last request was a write: the next one is a read if one is due, so a value the
    /// program changes every scan does not starve the polling.
    wrote_last: bool,
}

impl Master {
    /// A master over `remotes` (at most [`MAX_REMOTES`] are used). `speed` is the UART speed (RTU timing).
    pub fn new(framing: Framing, speed: u32, remotes: &[RemoteConfig]) -> Self {
        let speed = if speed == 0 { 9600 } else { speed };
        Master {
            framing,
            speed,
            remotes: remotes.iter().take(MAX_REMOTES).map(Remote::new).collect(),
            state: MasterState::Ready,
            current: None,
            cur_table: Table::Coil,
            cur_start: 0,
            cur_last: 0,
            tele: None,
            rx: Vec::new(),
            last_rx: 0,
            txn: 1,
            pause_ms: 10u64.max(u64::from(t35_us(speed)).div_ceil(1000)),
            wrote_last: false,
        }
    }

    /// Index of the slave a module names: a plain address (0..=255, the first slave with it), or
    /// `(index + 1) << 8`, which picks the slave by its place in the list (two slaves may share a
    /// Unit ID when they sit at different addresses).
    pub fn index_of(&self, key: i32) -> Option<usize> {
        if key >= 256 {
            let index = usize::try_from(key >> 8).ok()?.checked_sub(1)?;
            (index < self.remotes.len()).then_some(index)
        } else {
            self.remotes.iter().position(|r| r.address as i32 == key)
        }
    }

    /// The tables of the slave named by `key`, see [`Master::index_of`].
    pub fn tables_key_mut(&mut self, key: i32) -> Option<&mut Tables> {
        let index = self.index_of(key)?;
        Some(&mut self.remotes[index].tables)
    }

    /// `slaveStatus` of the slave named by `key`.
    pub fn status_key(&self, key: i32) -> bool {
        self.index_of(key).is_some_and(|i| self.remotes[i].online)
    }

    fn remote_at(&self, address: u8) -> Option<&Remote> {
        self.remotes.iter().find(|r| r.address == address)
    }

    /// The tables of the slave with this address (the first one if an address repeats).
    pub fn tables(&self, address: u8) -> Option<&Tables> {
        self.remote_at(address).map(|r| &r.tables)
    }

    pub fn tables_mut(&mut self, address: u8) -> Option<&mut Tables> {
        self.remotes
            .iter_mut()
            .find(|r| r.address == address)
            .map(|r| &mut r.tables)
    }

    /// `slaveStatus`: whether the slave answered the last time (true before the first request).
    pub fn slave_status(&self, address: u8) -> bool {
        self.remote_at(address).is_some_and(|r| r.online)
    }

    /// `getLastError` of a slave: 0, an exception code, 244 timeout, 252 CRC, 253 bad frame,
    /// [`ERR_NO_SLAVE`] for an unknown address.
    pub fn last_error(&self, address: u8) -> u8 {
        self.remote_at(address)
            .map_or(ERR_NO_SLAVE, |r| r.last_error)
    }

    pub fn poll<T: Transport>(&mut self, now: u64, t: &mut T) {
        match self.state {
            MasterState::Sending { until } => {
                if now < until {
                    return;
                }
                self.state = MasterState::Waiting { since: now };
            }
            MasterState::Pause { until } => {
                if now >= until {
                    self.state = MasterState::Ready;
                }
                return;
            }
            MasterState::Connecting { since } => {
                self.poll_connecting(now, since, t);
                return;
            }
            _ => {}
        }
        if let MasterState::Waiting { since } = self.state {
            self.check_answer(now, since, t);
            if self.framing == Framing::Tcp {
                return;
            }
        }
        if self.state == MasterState::Ready {
            self.next_query(now, t);
        }
    }

    fn poll_connecting<T: Transport>(&mut self, now: u64, since: u64, t: &mut T) {
        let Some(tele) = &self.tele else {
            self.state = MasterState::Ready;
            return;
        };
        if now.saturating_sub(since) >= self.remotes[tele.remote].timeout_ms {
            self.on_timeout(now, t);
        } else if t.is_connected() {
            self.send_telegram(now, t);
        } else {
            t.connect();
        }
    }

    // ----- choosing the next request -----

    fn next_query<T: Transport>(&mut self, now: u64, t: &mut T) {
        let write_due = self.remotes.iter().any(|r| r.has_write(now));
        let write = if write_due && !self.wrote_last {
            self.create_write(now)
        } else if self.next_step(now) && self.create_read() {
            false
        } else if write_due {
            self.create_write(now)
        } else {
            return;
        };
        self.wrote_last = write;
        if let Some(tele) = &self.tele {
            t.select(tele.remote);
        }
        if self.framing == Framing::Tcp && !t.is_connected() {
            t.connect();
            self.state = MasterState::Connecting { since: now };
            return;
        }
        self.send_telegram(now, t);
    }

    fn create_write(&mut self, now: u64) -> bool {
        let Some(r) = self.remotes.iter().position(|r| r.has_write(now)) else {
            return false;
        };
        let tables = &mut self.remotes[r].tables;
        let table = if tables.first_dirty(Table::Holding).is_some() {
            Table::Holding
        } else {
            Table::Coil
        };
        let start = tables.first_dirty(table).expect("a dirty cell was found");
        let mut count = 1;
        while count < MAX_REGS && tables.is_dirty(table, start + count) {
            count += 1;
        }
        let a = start as i32;
        let request = if table == Table::Holding {
            let values: Vec<i16> = (0..count)
                .map(|i| tables.read_int(table, a + i as i32))
                .collect();
            if count == 1 {
                Request::WriteRegister {
                    addr: start as u16,
                    value: values[0],
                }
            } else {
                Request::WriteRegisters {
                    start: start as u16,
                    values,
                }
            }
        } else {
            let values: Vec<bool> = (0..count)
                .map(|i| tables.read_bool(table, a + i as i32))
                .collect();
            if count == 1 {
                Request::WriteCoil {
                    addr: start as u16,
                    on: values[0],
                }
            } else {
                Request::WriteCoils {
                    start: start as u16,
                    values,
                }
            }
        };
        // Dirty flags stay until the slave confirms the write (see `apply`): a lost write is resent.
        self.tele = Some(Telegram {
            remote: r,
            request,
            start,
            count,
        });
        true
    }

    fn create_read(&mut self) -> bool {
        let Some(r) = self.current else {
            return false;
        };
        let table = self.cur_table;
        let size = self.remotes[r].tables.size(table);
        let start = self.cur_start;
        let count = size.saturating_sub(start).min(MAX_REGS);
        if count == 0 {
            return false;
        }
        self.cur_last = start + count - 1;
        let (s, c) = (start as u16, count as u16);
        let request = if table.is_bits() {
            Request::ReadBits {
                table,
                start: s,
                count: c,
            }
        } else {
            Request::ReadWords {
                table,
                start: s,
                count: c,
            }
        };
        self.tele = Some(Telegram {
            remote: r,
            request,
            start,
            count,
        });
        true
    }

    /// Moves the polling cursor to the next chunk; false when there is nothing to poll now.
    fn next_step(&mut self, now: u64) -> bool {
        if !self.remotes.iter().any(|r| r.is_ready(now)) {
            return false;
        }
        let Some(cur) = self.current else {
            let first = self
                .remotes
                .iter()
                .position(|r| r.is_ready(now))
                .expect("a ready slave exists");
            self.begin_slave(first);
            return true;
        };
        if !self.remotes[cur].is_ready(now) {
            return self.next_slave(now);
        }
        let next = self.cur_last + 1;
        if next < self.remotes[cur].tables.size(self.cur_table) {
            self.cur_start = next;
            return true;
        }
        let tables = &self.remotes[cur].tables;
        match self.cur_table.poll_next(|t| tables.has(t)) {
            Some(table) => {
                self.cur_table = table;
                self.cur_start = 0;
                true
            }
            None => self.next_slave(now),
        }
    }

    fn begin_slave(&mut self, index: usize) {
        self.current = Some(index);
        self.cur_table = self.remotes[index]
            .first_table()
            .expect("a ready slave has a table");
        self.cur_start = 0;
    }

    /// The slave's cycle is over: its period starts, the next ready slave (after it) is taken.
    fn next_slave(&mut self, now: u64) -> bool {
        let Some(cur) = self.current else {
            return false;
        };
        self.remotes[cur].last_request = now;
        self.remotes[cur].init = true;
        let next = (cur + 1..self.remotes.len()).find(|i| self.remotes[*i].is_ready(now));
        match next {
            Some(i) => {
                self.begin_slave(i);
                true
            }
            None => {
                self.current = None;
                false
            }
        }
    }

    // ----- sending and receiving -----

    fn send_telegram<T: Transport>(&mut self, now: u64, t: &mut T) {
        let Some(tele) = &self.tele else {
            self.state = MasterState::Ready;
            return;
        };
        let body = tele.request.encode(self.remotes[tele.remote].address);
        drain(t);
        self.rx.clear();
        match self.framing {
            Framing::Rtu => {
                let bytes = with_crc(&body);
                t.send(&bytes);
                self.state = MasterState::Sending {
                    until: now + frame_time_ms(bytes.len(), self.speed),
                };
            }
            Framing::Tcp => {
                self.txn = self.txn.wrapping_add(1);
                t.send(&mbap_encode(self.txn, 0, &body));
                self.state = MasterState::Waiting { since: now };
            }
        }
    }

    fn check_answer<T: Transport>(&mut self, now: u64, since: u64, t: &mut T) {
        let Some(tele) = &self.tele else {
            self.state = MasterState::Ready;
            return;
        };
        if now.saturating_sub(since) >= self.remotes[tele.remote].timeout_ms {
            self.on_timeout(now, t);
            return;
        }
        match self.framing {
            Framing::Rtu => {
                let mut chunk = Vec::new();
                t.receive(&mut chunk);
                for byte in chunk {
                    if self.rx.len() >= MAX_FRAME + 2 {
                        self.rx.clear();
                    }
                    self.rx.push(byte);
                    self.last_rx = now;
                    let size = response_frame_size(&self.rx);
                    if size != 0 && self.rx.len() == size {
                        let frame = core::mem::take(&mut self.rx);
                        self.on_rtu_frame(now, &frame);
                        return;
                    }
                }
                // Silence ends a frame: a broken one is dropped (last_rx is now if bytes came).
                if !self.rx.is_empty() && now.saturating_sub(self.last_rx) >= rtu_gap_ms(self.speed)
                {
                    self.rx.clear();
                }
            }
            Framing::Tcp => {
                t.receive(&mut self.rx);
                while let Some(frame) = mbap_take(&mut self.rx) {
                    // An answer to an older request is skipped, we keep waiting for ours.
                    if frame.txn != self.txn {
                        continue;
                    }
                    let error = if frame.proto != 0 {
                        Some(ERR_FRAME)
                    } else {
                        self.apply(&frame.body)
                    };
                    self.finish(now, error);
                    return;
                }
            }
        }
    }

    fn on_rtu_frame(&mut self, now: u64, frame: &[u8]) {
        let error = if crc_ok(frame) {
            self.apply(&frame[..frame.len() - 2])
        } else {
            Some(ERR_CRC)
        };
        self.finish(now, error);
    }

    /// Checks a reply (unit id + PDU) against the request in flight and stores its data.
    /// `Some(code)` is the error to remember (an exception code of the slave counts too).
    fn apply(&mut self, body: &[u8]) -> Option<u8> {
        let tele = self.tele.as_ref()?;
        let remote = &mut self.remotes[tele.remote];
        let function = tele.request.function();
        if body.len() < 2 || body[0] != remote.address {
            return Some(ERR_FRAME);
        }
        if body[1] & 0x80 != 0 {
            if body[1] & 0x7F != function || body.len() < 3 {
                return Some(ERR_FRAME);
            }
            // An exception is an answer, but the request failed: counted like a timeout.
            return Some(body[2]);
        }
        if body[1] != function {
            return Some(ERR_FRAME);
        }
        let table = tele.request.table();
        match &tele.request {
            Request::ReadBits { .. } => {
                let bytes = tele.count.div_ceil(8);
                if body.len() < 3 + bytes || (body[2] as usize) < bytes {
                    return Some(ERR_FRAME);
                }
                if let Some(t) = remote.tables.slot_mut(table) {
                    for i in 0..tele.count {
                        let on = body[3 + i / 8] >> (i % 8) & 1 != 0;
                        t.refresh((tele.start + i) as i32, i16::from(on));
                    }
                }
            }
            Request::ReadWords { .. } => {
                let bytes = tele.count * 2;
                if body.len() < 3 + bytes || (body[2] as usize) < bytes {
                    return Some(ERR_FRAME);
                }
                if let Some(t) = remote.tables.slot_mut(table) {
                    for i in 0..tele.count {
                        let v = i16::from_be_bytes([body[3 + i * 2], body[4 + i * 2]]);
                        t.refresh((tele.start + i) as i32, v);
                    }
                }
            }
            Request::WriteCoil { addr, on } => {
                remote.tables.sent(table, *addr as usize, i16::from(*on))
            }
            Request::WriteRegister { addr, value } => {
                remote.tables.sent(table, *addr as usize, *value)
            }
            Request::WriteCoils { start, values } => {
                for (i, on) in values.iter().enumerate() {
                    remote
                        .tables
                        .sent(table, *start as usize + i, i16::from(*on));
                }
            }
            Request::WriteRegisters { start, values } => {
                for (i, v) in values.iter().enumerate() {
                    remote.tables.sent(table, *start as usize + i, *v);
                }
            }
        }
        remote.online = true;
        remote.fails = 0;
        None
    }

    fn finish(&mut self, now: u64, error: Option<u8>) {
        if let Some(tele) = &self.tele {
            let r = &mut self.remotes[tele.remote];
            match error {
                Some(code) => r.fail(now, code),
                None => r.last_error = 0,
            }
        }
        self.state = match self.framing {
            Framing::Rtu => MasterState::Pause {
                until: now + self.pause_ms,
            },
            Framing::Tcp => MasterState::Ready,
        };
    }

    fn on_timeout<T: Transport>(&mut self, now: u64, t: &mut T) {
        if let Some(tele) = &self.tele {
            self.remotes[tele.remote].fail(now, ERR_TIMEOUT);
        }
        self.rx.clear();
        if self.framing == Framing::Tcp {
            t.close();
        }
        self.state = MasterState::Ready;
    }
}

// ---------------------------------------------------------------------------------------------
// Module import
// ---------------------------------------------------------------------------------------------

/// A role a board can take, the value of setting code 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    RtuMaster,
    RtuSlave,
    TcpMaster,
    TcpSlave,
}

/// UART settings of an RTU role (setting codes 1 to 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UartSettings {
    pub uart: i32,
    pub speed: u32,
    pub parity: i32,
    /// -1 means "not set".
    pub rx: i32,
    pub tx: i32,
    pub de: i32,
}

/// Where a TCP master connects to reach one slave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Endpoint {
    pub ip: [u8; 4],
    pub port: u16,
}

/// TCP settings of a TCP role (setting codes 1 to 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpSettings {
    /// 0 Wi-Fi, 1 Ethernet.
    pub interface: i32,
    pub port: u16,
    /// Server address of a TCP master (all zeros for a slave).
    pub server_ip: [u8; 4],
    /// TCP master: the address of each slave (the first `remote_count`), the master's own where a
    /// slave sets none.
    pub remotes: [Endpoint; MAX_REMOTES],
    pub remote_count: usize,
}

/// What the board glue needs to open a port for a committed role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleSettings {
    pub role: Role,
    pub uart: Option<UartSettings>,
    pub tcp: Option<TcpSettings>,
}

/// `bits` with its two 16-bit words exchanged when `swap` is set (`rotate_left(16)` is its own inverse).
fn float_words(bits: u32, swap: bool) -> u32 {
    if swap {
        bits.rotate_left(16)
    } else {
        bits
    }
}

/// The `modbus(op, a, b, c, d) -> i32` import of WASM modules (`h_modbus` of the C++ master).
///
/// - op 0: setting, `a` = code, `b` = value; code 0 clears the list, 63 commits it (once per role);
/// - op 1: read, `a` = slave address, `b` = table | kind << 4 | master << 8 | tcp << 9 | swap << 10,
///   `c` = register;
/// - op 2: write, as read, `d` = value (floats as their bits);
/// - swap (bit 10, floats only): the two 16-bit words of the float are exchanged on read and on write;
/// - op 3: status, `a >= 0` the slave answers (1/0), `a < 0` last error of our slave.
///
/// Setting codes: 0 role (1 RTU master, 2 RTU slave, 3 TCP master, 4 TCP slave), 1 uart (TCP:
/// interface), 2 speed (TCP: port), 3 parity (TCP master: server IP bits, first octet lowest),
/// 4 rx, 5 tx, 6 de, 7 count (slave: address), 8..11 slave tables (holding, input, coils,
/// discrete), 16 + 8 n + k master slave n (n < 32): 0 address, 1 period, 2 timeout, 3..6 table sizes.
#[derive(Debug, Clone)]
pub struct ModbusHost {
    settings: [i32; SETTINGS],
    rtu_master: Option<Master>,
    rtu_slave: Option<RtuSlave>,
    tcp_master: Option<Master>,
    tcp_slave: Option<TcpSlave>,
    roles: Vec<RoleSettings>,
    fresh: Vec<RoleSettings>,
}

impl Default for ModbusHost {
    fn default() -> Self {
        Self::new()
    }
}

impl ModbusHost {
    pub fn new() -> Self {
        ModbusHost {
            settings: [0; SETTINGS],
            rtu_master: None,
            rtu_slave: None,
            tcp_master: None,
            tcp_slave: None,
            roles: Vec::new(),
            fresh: Vec::new(),
        }
    }

    /// Every committed role.
    pub fn roles(&self) -> &[RoleSettings] {
        &self.roles
    }

    /// Roles committed since the last call; the glue opens their UART or socket.
    pub fn take_new_roles(&mut self) -> Vec<RoleSettings> {
        core::mem::take(&mut self.fresh)
    }

    pub fn has_rtu_master(&self) -> bool {
        self.rtu_master.is_some()
    }

    pub fn has_rtu_slave(&self) -> bool {
        self.rtu_slave.is_some()
    }

    pub fn has_tcp_master(&self) -> bool {
        self.tcp_master.is_some()
    }

    pub fn has_tcp_slave(&self) -> bool {
        self.tcp_slave.is_some()
    }

    pub fn poll_rtu_master<T: Transport>(&mut self, now_ms: u64, t: &mut T) {
        if let Some(m) = &mut self.rtu_master {
            m.poll(now_ms, t);
        }
    }

    pub fn poll_rtu_slave<T: Transport>(&mut self, now_ms: u64, t: &mut T) {
        if let Some(s) = &mut self.rtu_slave {
            s.poll(now_ms, t);
        }
    }

    pub fn poll_tcp_master<T: Transport>(&mut self, now_ms: u64, t: &mut T) {
        if let Some(m) = &mut self.tcp_master {
            m.poll(now_ms, t);
        }
    }

    pub fn poll_tcp_slave<T: Transport>(&mut self, now_ms: u64, t: &mut T) {
        if let Some(s) = &mut self.tcp_slave {
            s.poll(now_ms, t);
        }
    }

    /// One call of the import.
    pub fn call(&mut self, op: i32, a: i32, b: i32, c: i32, d: i32) -> i32 {
        let table = Table::from_selector(b);
        let kind = b >> 4 & 15;
        let master = b >> 8 & 1 != 0;
        let tcp = b >> 9 & 1 != 0;
        let swap = b >> 10 & 1 != 0;
        match op {
            0 => {
                if a == 0 {
                    self.settings = [0; SETTINGS];
                }
                if a == 63 {
                    self.commit();
                } else if (0..SETTINGS as i32).contains(&a) {
                    self.settings[a as usize] = b;
                }
                0
            }
            1 => self.tables(tcp, master, a).map_or(0, |t| match kind {
                1 => float_words(t.read_float(table, c).to_bits(), swap) as i32,
                2 => i32::from(t.read_bool(table, c)),
                _ => i32::from(t.read_int(table, c)),
            }),
            2 => {
                if let Some(t) = self.tables(tcp, master, a) {
                    match kind {
                        1 => t.save_float(table, c, f32::from_bits(float_words(d as u32, swap))),
                        2 => t.save_bool(table, c, d != 0),
                        _ => t.save_int(table, c, d as i16),
                    }
                }
                0
            }
            3 => self.status(tcp, a),
            _ => 0,
        }
    }

    /// The tables a read or write goes to. Flprog: C++ sent a TCP call to the TCP master whenever
    /// one existed; here the master bit decides, as for RTU.
    fn tables(&mut self, tcp: bool, master: bool, unit: i32) -> Option<&mut Tables> {
        match (tcp, master) {
            (false, true) => self.rtu_master.as_mut()?.tables_key_mut(unit),
            (false, false) => self.rtu_slave.as_mut().map(|s| &mut s.unit.tables),
            (true, true) => self.tcp_master.as_mut()?.tables_key_mut(unit),
            (true, false) => self.tcp_slave.as_mut().map(|s| &mut s.unit.tables),
        }
    }

    fn status(&self, tcp: bool, a: i32) -> i32 {
        if a >= 0 {
            let master = if tcp {
                &self.tcp_master
            } else {
                &self.rtu_master
            };
            i32::from(master.as_ref().is_some_and(|m| m.status_key(a)))
        } else if tcp {
            self.tcp_slave
                .as_ref()
                .map_or(0, |s| i32::from(s.unit.last_error()))
        } else {
            self.rtu_slave
                .as_ref()
                .map_or(0, |s| i32::from(s.unit.last_error()))
        }
    }

    fn remotes(&self) -> Vec<RemoteConfig> {
        let n = self.settings[7].clamp(1, MAX_REMOTES as i32) as usize;
        (0..n)
            .map(|i| {
                let b = 16 + 8 * i;
                let size = |k: usize| self.settings[b + 3 + k].max(0) as usize;
                RemoteConfig {
                    address: self.settings[b] as u8,
                    period_ms: self.settings[b + 1] as u32,
                    timeout_ms: self.settings[b + 2] as u32,
                    sizes: [size(0), size(1), size(2), size(3)],
                }
            })
            .collect()
    }

    fn configure(&self, tables: &mut Tables) {
        for k in 0..4 {
            let size = self.settings[8 + k];
            if size > 0 {
                tables.configure(Table::from_selector(k as i32), size as usize);
            }
        }
    }

    /// Setting code 63: creates the role once (a second commit of the same role is ignored).
    fn commit(&mut self) {
        let s = self.settings;
        let uart = UartSettings {
            uart: s[1],
            speed: if s[2] > 0 { s[2] as u32 } else { 9600 },
            parity: s[3],
            rx: s[4],
            tx: s[5],
            de: s[6],
        };
        let remote_count = self.settings[7].clamp(1, MAX_REMOTES as i32) as usize;
        let mut remotes = [Endpoint::default(); MAX_REMOTES];
        for (n, slot) in remotes.iter_mut().enumerate().take(remote_count) {
            let ip = s[ENDPOINT_BASE + 2 * n];
            let port = s[ENDPOINT_BASE + 2 * n + 1];
            *slot = Endpoint {
                ip: if ip != 0 {
                    ip.to_le_bytes()
                } else {
                    s[3].to_le_bytes()
                },
                port: if port > 0 && port <= i32::from(u16::MAX) {
                    port as u16
                } else {
                    s[2] as u16
                },
            };
        }
        let tcp = TcpSettings {
            interface: s[1],
            port: s[2] as u16,
            server_ip: s[3].to_le_bytes(),
            remotes,
            remote_count,
        };
        let role = match s[0] {
            1 if self.rtu_master.is_none() => {
                self.rtu_master = Some(Master::new(Framing::Rtu, uart.speed, &self.remotes()));
                RoleSettings {
                    role: Role::RtuMaster,
                    uart: Some(uart),
                    tcp: None,
                }
            }
            2 if self.rtu_slave.is_none() => {
                let mut slave = RtuSlave::new(s[7] as u8, uart.speed);
                self.configure(&mut slave.unit.tables);
                self.rtu_slave = Some(slave);
                RoleSettings {
                    role: Role::RtuSlave,
                    uart: Some(uart),
                    tcp: None,
                }
            }
            3 if self.tcp_master.is_none() => {
                self.tcp_master = Some(Master::new(Framing::Tcp, 0, &self.remotes()));
                RoleSettings {
                    role: Role::TcpMaster,
                    uart: None,
                    tcp: Some(tcp),
                }
            }
            4 if self.tcp_slave.is_none() => {
                let mut slave = TcpSlave::new(s[7] as u8);
                self.configure(&mut slave.unit.tables);
                self.tcp_slave = Some(slave);
                RoleSettings {
                    role: Role::TcpSlave,
                    uart: None,
                    tcp: Some(TcpSettings {
                        server_ip: [0; 4],
                        remote_count: 0,
                        ..tcp
                    }),
                }
            }
            _ => return,
        };
        self.roles.push(role);
        self.fresh.push(role);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Pipe = Rc<RefCell<Vec<u8>>>;

    /// One end of an in-memory wire.
    struct End {
        tx: Pipe,
        rx: Pipe,
        connected: bool,
        connects: u32,
        closes: u32,
    }

    impl Transport for End {
        fn send(&mut self, bytes: &[u8]) {
            self.tx.borrow_mut().extend_from_slice(bytes);
        }
        fn receive(&mut self, buf: &mut Vec<u8>) {
            buf.append(&mut self.rx.borrow_mut());
        }
        fn is_connected(&mut self) -> bool {
            self.connected
        }
        fn connect(&mut self) {
            self.connects += 1;
        }
        fn close(&mut self) {
            self.closes += 1;
        }
    }

    fn wire() -> (End, End) {
        let (a, b): (Pipe, Pipe) = Default::default();
        let end = |tx: &Pipe, rx: &Pipe| End {
            tx: tx.clone(),
            rx: rx.clone(),
            connected: true,
            connects: 0,
            closes: 0,
        };
        (end(&a, &b), end(&b, &a))
    }

    fn cfg(address: u8, sizes: [usize; 4]) -> RemoteConfig {
        RemoteConfig {
            address,
            period_ms: 100,
            timeout_ms: 200,
            sizes,
        }
    }

    fn slave_tables(slave: &mut Tables) {
        slave.configure(Table::Holding, 10);
        slave.configure(Table::Input, 10);
        slave.configure(Table::Coil, 10);
        slave.configure(Table::Discrete, 10);
    }

    #[test]
    fn crc_of_known_frames() {
        assert_eq!(
            with_crc(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x0A]),
            [0x01, 0x03, 0x00, 0x00, 0x00, 0x0A, 0xC5, 0xCD]
        );
        assert!(crc_ok(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x0A, 0xC5, 0xCD]));
        assert!(!crc_ok(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x0A, 0xC5, 0xCE]));
        assert_eq!(t35_us(9600), 4010);
        assert_eq!(t35_us(115_200), 1750);
    }

    #[test]
    fn frame_sizes_follow_the_library() {
        assert_eq!(request_frame_size(&[1, 3]), 8);
        assert_eq!(request_frame_size(&[1, 0x83]), 5);
        assert_eq!(
            request_frame_size(&[1, 7]),
            8,
            "unknown function: exception 1"
        );
        assert_eq!(request_frame_size(&[1, 16, 0, 0, 0, 2]), 0);
        assert_eq!(request_frame_size(&[1, 16, 0, 0, 0, 2, 4]), 13);
        assert_eq!(response_frame_size(&[1, 3, 4]), 9);
        assert_eq!(response_frame_size(&[1, 16]), 8);
    }

    #[test]
    fn float_word_order_is_flprog_abcd() {
        let mut t = Tables::new(false);
        t.configure(Table::Holding, 4);
        t.save_float(Table::Holding, 0, 1.5);
        t.save_float(Table::Holding, 2, -273.15);
        // 1.5f = 0x3FC00000, -273.15f = 0xC3889333: the high word goes to the lower register.
        assert_eq!(t.read_int(Table::Holding, 0) as u16, 0x3FC0);
        assert_eq!(t.read_int(Table::Holding, 1) as u16, 0x0000);
        assert_eq!(t.read_int(Table::Holding, 2) as u16, 0xC388);
        assert_eq!(t.read_int(Table::Holding, 3) as u16, 0x9333);
        assert_eq!(t.read_float(Table::Holding, 0), 1.5);
        assert_eq!(t.read_float(Table::Holding, 2), -273.15);
        // The second register is missing: nothing sensible to read.
        assert_eq!(t.read_float(Table::Holding, 3), 0.0);
    }

    #[test]
    fn typed_access_rules() {
        let mut t = Tables::new(true);
        t.configure(Table::Input, 2);
        t.configure(Table::Coil, 2);
        // A master may not save into an input table; a bool does not go into registers.
        t.save_int(Table::Input, 0, 5);
        assert_eq!(t.read_int(Table::Input, 0), 0);
        t.save_bool(Table::Coil, 1, true);
        assert!(t.read_bool(Table::Coil, 1));
        assert_eq!(t.read_int(Table::Coil, 1), 0);
        assert!(!t.read_bool(Table::Input, 0));
        assert_eq!(t.first_dirty(Table::Coil), Some(1));
    }

    #[test]
    fn slave_replies_and_exceptions() {
        let mut slave = RtuSlave::new(5, 9600);
        slave_tables(&mut slave.unit.tables);
        slave.unit.tables.save_int(Table::Holding, 2, 0x1234);
        let (mut host, mut line) = wire();
        let ask = |body: &[u8], slave: &mut RtuSlave, host: &mut End, line: &mut End, t0: u64| {
            host.tx.borrow_mut().extend(with_crc(body));
            for t in t0..t0 + 40 {
                slave.poll(t, line);
            }
            let mut out = Vec::new();
            host.receive(&mut out);
            out
        };
        // Read holding register 2.
        let r = ask(&[5, 3, 0, 2, 0, 1], &mut slave, &mut line, &mut host, 0);
        assert_eq!(r, with_crc(&[5, 3, 2, 0x12, 0x34]));
        assert_eq!(slave.unit.last_error(), 0);
        // Out of range address: exception 2.
        let r = ask(&[5, 3, 0, 9, 0, 2], &mut slave, &mut line, &mut host, 100);
        assert_eq!(r, with_crc(&[5, 0x83, 2]));
        assert_eq!(slave.unit.last_error(), 2);
        // A table that is not configured is an illegal function: exception 1.
        let mut bare = RtuSlave::new(5, 9600);
        bare.unit.tables.configure(Table::Holding, 4);
        let r = ask(&[5, 4, 0, 0, 0, 1], &mut bare, &mut line, &mut host, 200);
        assert_eq!(r, with_crc(&[5, 0x84, 1]));
        assert_eq!(bare.unit.last_error(), 1);
        // Another address and the broadcast get no answer; a write to broadcast still happens.
        let r = ask(&[6, 3, 0, 2, 0, 1], &mut slave, &mut line, &mut host, 300);
        assert!(r.is_empty());
        let r = ask(&[0, 6, 0, 1, 0, 7], &mut slave, &mut line, &mut host, 400);
        assert!(r.is_empty());
        assert_eq!(slave.unit.tables.read_int(Table::Holding, 1), 7);
        // A broken CRC is remembered as 252 and not answered.
        let mut bad = with_crc(&[5, 3, 0, 2, 0, 1]);
        bad[7] ^= 1;
        host.tx.borrow_mut().extend(bad);
        for t in 500..540 {
            slave.poll(t, &mut line);
        }
        assert!(host.rx.borrow().is_empty());
        assert_eq!(slave.unit.last_error(), ERR_CRC);
    }

    /// Runs master and slave for `ms` milliseconds from `from`.
    fn run(
        master: &mut Master,
        slave: &mut RtuSlave,
        m: &mut End,
        s: &mut End,
        from: u64,
        ms: u64,
    ) {
        for t in from..from + ms {
            master.poll(t, m);
            slave.poll(t, s);
        }
    }

    #[test]
    fn rtu_master_reads_all_tables_and_writes_changes() {
        let mut master = Master::new(Framing::Rtu, 9600, &[cfg(5, [30, 3, 12, 2])]);
        let mut slave = RtuSlave::new(5, 9600);
        slave_tables(&mut slave.unit.tables);
        slave.unit.tables.configure(Table::Holding, 30);
        slave.unit.tables.configure(Table::Coil, 12);
        slave.unit.tables.configure(Table::Discrete, 2);
        slave.unit.tables.configure(Table::Input, 3);
        slave.unit.tables.save_int(Table::Holding, 0, -5);
        slave.unit.tables.save_int(Table::Holding, 29, 300);
        slave.unit.tables.save_float(Table::Holding, 10, 21.5);
        slave.unit.tables.save_int(Table::Input, 2, 1234);
        slave.unit.tables.save_bool(Table::Coil, 11, true);
        slave.unit.tables.save_bool(Table::Discrete, 1, true);
        let (mut m, mut s) = wire();
        run(&mut master, &mut slave, &mut m, &mut s, 0, 1500);
        let t = master.tables(5).unwrap();
        assert_eq!(t.read_int(Table::Holding, 0), -5);
        assert_eq!(
            t.read_int(Table::Holding, 29),
            300,
            "chunked read of 30 registers"
        );
        assert_eq!(t.read_float(Table::Holding, 10), 21.5);
        assert_eq!(t.read_int(Table::Input, 2), 1234);
        assert!(t.read_bool(Table::Coil, 11));
        assert!(t.read_bool(Table::Discrete, 1));
        assert!(!t.read_bool(Table::Discrete, 0));
        assert!(master.slave_status(5));
        assert_eq!(master.last_error(5), 0);
        assert_eq!(master.last_error(9), ERR_NO_SLAVE);

        // The program writes: two registers (function 16), one register (6), a coil (5), coils (15).
        let t = master.tables_mut(5).unwrap();
        t.save_float(Table::Holding, 4, -2.25);
        t.save_int(Table::Holding, 7, 77);
        t.save_bool(Table::Coil, 3, true);
        t.save_bool(Table::Coil, 8, true);
        t.save_bool(Table::Coil, 9, true);
        run(&mut master, &mut slave, &mut m, &mut s, 1500, 1500);
        let st = &slave.unit.tables;
        assert_eq!(st.read_float(Table::Holding, 4), -2.25);
        assert_eq!(st.read_int(Table::Holding, 7), 77);
        assert!(st.read_bool(Table::Coil, 3));
        assert!(st.read_bool(Table::Coil, 8));
        assert!(st.read_bool(Table::Coil, 9));
        assert!(!st.read_bool(Table::Coil, 4));
        // A saved value that does not change is not sent again.
        assert_eq!(master.tables(5).unwrap().first_dirty(Table::Holding), None);
    }

    #[test]
    fn rtu_timeout_and_recovery() {
        let mut master = Master::new(Framing::Rtu, 9600, &[cfg(5, [4, 0, 0, 0])]);
        let mut slave = RtuSlave::new(5, 9600);
        slave.unit.tables.configure(Table::Holding, 4);
        slave.unit.tables.save_int(Table::Holding, 1, 42);
        let (mut m, mut s) = wire();
        // The slave is silent: nobody polls it.
        for t in 0..400 {
            master.poll(t, &mut m);
        }
        assert!(!master.slave_status(5));
        assert_eq!(master.last_error(5), ERR_TIMEOUT);
        // After the pause (period + timeout) the master tries again and the slave answers.
        run(&mut master, &mut slave, &mut m, &mut s, 400, 1500);
        assert!(master.slave_status(5));
        assert_eq!(master.last_error(5), 0);
        assert_eq!(master.tables(5).unwrap().read_int(Table::Holding, 1), 42);
    }

    #[test]
    fn silent_slave_backs_off_and_pause_is_capped() {
        let mut master = Master::new(Framing::Rtu, 9600, &[cfg(5, [4, 0, 0, 0])]);
        let (mut m, _s) = wire();
        let mut pauses = Vec::new();
        let mut last_fails = 0;
        for t in 0..60_000 {
            master.poll(t, &mut m);
            let r = &master.remotes[0];
            if r.fails != last_fails {
                last_fails = r.fails;
                pauses.push(r.pause_until - t);
            }
        }
        assert!(pauses.len() >= 4, "{pauses:?}");
        assert!(pauses.windows(2).all(|w| w[1] >= w[0]), "{pauses:?}");
        assert!(pauses.iter().all(|p| *p <= OFFLINE_PAUSE_MAX_MS + 1000));
    }

    #[test]
    fn rtu_master_with_two_slaves_and_exception() {
        let mut master = Master::new(
            Framing::Rtu,
            19_200,
            &[cfg(1, [2, 0, 0, 0]), cfg(2, [0, 2, 0, 0])],
        );
        let mut one = RtuSlave::new(1, 19_200);
        one.unit.tables.configure(Table::Holding, 2);
        one.unit.tables.save_int(Table::Holding, 0, 11);
        let mut two = RtuSlave::new(2, 19_200);
        // Slave 2 has fewer input registers than the master asks for: exception 2.
        two.unit.tables.configure(Table::Input, 1);
        // One shared line: what the master sends reaches both slaves, both answer into the master.
        let (mut m, mut s1) = wire();
        let mut s2 = End {
            tx: s1.tx.clone(),
            rx: Default::default(),
            connected: true,
            connects: 0,
            closes: 0,
        };
        for t in 0..2000 {
            master.poll(t, &mut m);
            let sent = std::mem::take(&mut *m.tx.borrow_mut());
            s1.rx.borrow_mut().extend_from_slice(&sent);
            s2.rx.borrow_mut().extend_from_slice(&sent);
            one.poll(t, &mut s1);
            two.poll(t, &mut s2);
        }
        assert_eq!(master.tables(1).unwrap().read_int(Table::Holding, 0), 11);
        assert_eq!(master.last_error(2), 2);
        assert!(!master.slave_status(2), "an exception is a failed request");
        assert_eq!(master.last_error(1), 0);
    }

    /// One RS-485 line: every end hears what any other end sends, one byte per call (~9600 baud
    /// at 1 ms per call).
    fn bus(ends: &mut [End], line: &mut [std::collections::VecDeque<u8>]) {
        for (i, e) in ends.iter().enumerate() {
            let sent = std::mem::take(&mut *e.tx.borrow_mut());
            for (j, q) in line.iter_mut().enumerate() {
                if i != j {
                    q.extend(&sent);
                }
            }
        }
        for (e, q) in ends.iter().zip(line.iter_mut()) {
            if let Some(b) = q.pop_front() {
                e.rx.borrow_mut().push(b);
            }
        }
    }

    fn end() -> End {
        End {
            tx: Default::default(),
            rx: Default::default(),
            connected: true,
            connects: 0,
            closes: 0,
        }
    }

    #[test]
    fn rtu_slave_ignores_other_slaves_replies() {
        // Slave 1 hears the 9-byte replies of slave 2; it must not take them for requests.
        let mut master = Master::new(
            Framing::Rtu,
            9600,
            &[cfg(1, [2, 0, 0, 0]), cfg(2, [2, 0, 0, 0])],
        );
        let mut one = RtuSlave::new(1, 9600);
        one.unit.tables.configure(Table::Holding, 2);
        one.unit.tables.save_int(Table::Holding, 1, 11);
        let mut two = RtuSlave::new(2, 9600);
        two.unit.tables.configure(Table::Holding, 2);
        two.unit.tables.save_int(Table::Holding, 1, 22);
        let mut ends = [end(), end(), end()];
        let mut line: [std::collections::VecDeque<u8>; 3] = Default::default();
        for t in 0..3000 {
            let [m, s1, s2] = &mut ends;
            master.poll(t, m);
            one.poll(t, s1);
            two.poll(t, s2);
            bus(&mut ends, &mut line);
            assert_ne!(master.last_error(1), ERR_TIMEOUT, "at {t} ms");
            assert_ne!(master.last_error(2), ERR_TIMEOUT, "at {t} ms");
        }
        assert_eq!(master.tables(1).unwrap().read_int(Table::Holding, 1), 11);
        assert_eq!(master.tables(2).unwrap().read_int(Table::Holding, 1), 22);
        assert_eq!(one.unit.last_error(), 0);
    }

    #[test]
    fn rtu_slave_takes_a_long_frame_in_driver_chunks() {
        let mut slave = RtuSlave::new(1, 9600);
        slave.unit.tables.configure(Table::Holding, 100);
        let (mut host, mut line) = wire();
        // Function 16, 96 registers: 201 bytes, more than the driver's 120-byte FIFO default.
        let mut body = vec![1, 16, 0, 0, 0, 96, 192];
        body.extend((0..192).map(|i| i as u8));
        let frame = with_crc(&body);
        // The driver hands over 16 bytes at a time, 17 characters (20 ms at 9600) apart.
        let mut t = 0;
        for chunk in frame.chunks(16) {
            host.send(chunk);
            for _ in 0..20 {
                slave.poll(t, &mut line);
                t += 1;
            }
        }
        for _ in 0..40 {
            slave.poll(t, &mut line);
            t += 1;
        }
        let mut out = Vec::new();
        host.receive(&mut out);
        // Whole and parsed: the reply is the library's limit of 25 registers (exception 2).
        assert_eq!(out, with_crc(&[1, 0x90, 2]));
        assert_eq!(slave.unit.last_error(), 2);
    }

    #[test]
    fn rtu_slave_resyncs_without_silence() {
        let mut slave = RtuSlave::new(1, 9600);
        slave.unit.tables.configure(Table::Holding, 2);
        slave.unit.tables.save_int(Table::Holding, 0, 7);
        let (mut host, mut line) = wire();
        // Another slave's reply and our request arrive together, no gap between them.
        let mut bytes = with_crc(&[2, 3, 4, 0, 5, 0, 6]);
        bytes.extend(with_crc(&[1, 3, 0, 0, 0, 1]));
        host.send(&bytes);
        for t in 0..40 {
            slave.poll(t, &mut line);
        }
        let mut out = Vec::new();
        host.receive(&mut out);
        assert_eq!(out, with_crc(&[1, 3, 2, 0, 7]));
        // A frame whose size cannot complete is searched to the end once the line is silent.
        let mut bytes = vec![0x10, 0x10, 0, 0, 0, 0, 0xFF];
        bytes.extend(with_crc(&[1, 3, 0, 0, 0, 1]));
        host.send(&bytes);
        for t in 100..140 {
            slave.poll(t, &mut line);
        }
        host.receive(&mut out);
        assert_eq!(
            out,
            [with_crc(&[1, 3, 2, 0, 7]), with_crc(&[1, 3, 2, 0, 7])].concat()
        );
        // An unknown function gets exception 1.
        host.send(&with_crc(&[1, 7, 0, 0, 0, 0]));
        for t in 200..240 {
            slave.poll(t, &mut line);
        }
        out.clear();
        host.receive(&mut out);
        assert_eq!(out, with_crc(&[1, 0x87, 1]));
    }

    /// Polls `master` from `t`; answers each request with `reply` (`None`: silence). Returns the
    /// requests sent and the time reached.
    fn script(
        master: &mut Master,
        m: &mut End,
        s: &mut End,
        mut t: u64,
        ms: u64,
        mut reply: impl FnMut(&[u8]) -> Option<Vec<u8>>,
    ) -> (Vec<Vec<u8>>, u64) {
        let mut asked = Vec::new();
        for _ in 0..ms {
            master.poll(t, m);
            let mut req = Vec::new();
            s.receive(&mut req);
            if !req.is_empty() {
                if let Some(r) = reply(&req) {
                    s.send(&r);
                }
                asked.push(req);
            }
            t += 1;
        }
        (asked, t)
    }

    #[test]
    fn writes_every_scan_do_not_starve_reads() {
        let mut master = Master::new(Framing::Rtu, 9600, &[cfg(5, [2, 0, 0, 0])]);
        let mut slave = RtuSlave::new(5, 9600);
        slave.unit.tables.configure(Table::Holding, 2);
        slave.unit.tables.save_int(Table::Holding, 1, 42);
        let (mut m, mut s) = wire();
        for t in 0..2000 {
            master
                .tables_mut(5)
                .unwrap()
                .save_int(Table::Holding, 0, t as i16 + 1);
            master.poll(t, &mut m);
            slave.poll(t, &mut s);
        }
        assert_eq!(master.tables(5).unwrap().read_int(Table::Holding, 1), 42);
        assert!(slave.unit.tables.read_int(Table::Holding, 0) > 1000);
    }

    #[test]
    fn crc_errors_and_exceptions_take_the_slave_offline() {
        let mut master = Master::new(Framing::Rtu, 9600, &[cfg(5, [1, 0, 0, 0])]);
        let (mut m, mut s) = wire();
        assert!(
            !master.slave_status(5),
            "not online before the first answer"
        );
        let good = with_crc(&[5, 3, 2, 0, 9]);
        let (_, t) = script(&mut master, &mut m, &mut s, 0, 50, |_| Some(good.clone()));
        assert!(master.slave_status(5));
        let mut bad = good.clone();
        bad[4] ^= 1;
        let (_, t) = script(&mut master, &mut m, &mut s, t, 400, |_| Some(bad.clone()));
        assert!(!master.slave_status(5));
        assert_eq!(master.last_error(5), ERR_CRC);
        assert!(master.remotes[0].fails >= 1);
        let (_, t) = script(&mut master, &mut m, &mut s, t, 2000, |_| Some(good.clone()));
        assert!(master.slave_status(5));
        let ex = with_crc(&[5, 0x83, 2]);
        script(&mut master, &mut m, &mut s, t, 400, |_| Some(ex.clone()));
        assert!(!master.slave_status(5));
        assert_eq!(master.last_error(5), 2);
        assert_eq!(master.remotes[0].fails, 0, "the slave is alive: no backoff");
    }

    #[test]
    fn read_keeps_unsent_value_and_lost_write_is_resent() {
        let mut master = Master::new(Framing::Rtu, 9600, &[cfg(5, [1, 0, 0, 0])]);
        let (mut m, mut s) = wire();
        // The program changes the register while the read is out: the reply must not undo it.
        master.poll(0, &mut m);
        let mut req = Vec::new();
        s.receive(&mut req);
        assert_eq!(req, with_crc(&[5, 3, 0, 0, 0, 1]));
        master
            .tables_mut(5)
            .unwrap()
            .save_int(Table::Holding, 0, 99);
        s.send(&with_crc(&[5, 3, 2, 0, 5]));
        let write = with_crc(&[5, 6, 0, 0, 0, 99]);
        // The write is lost (no answer): it is sent again after the pause.
        let (asked, t) = script(&mut master, &mut m, &mut s, 1, 1500, |_| None);
        assert_eq!(master.tables(5).unwrap().read_int(Table::Holding, 0), 99);
        assert!(
            asked.iter().filter(|r| **r == write).count() >= 2,
            "{asked:?}"
        );
        // Confirmed: no more writes.
        let (asked, _) = script(&mut master, &mut m, &mut s, t, 1500, |r| {
            Some(if r[1] == 6 {
                r.to_vec()
            } else {
                with_crc(&[5, 3, 2, 0, 99])
            })
        });
        assert_eq!(
            asked.iter().filter(|r| **r == write).count(),
            1,
            "{asked:?}"
        );
        assert_eq!(master.tables(5).unwrap().first_dirty(Table::Holding), None);
    }

    #[test]
    fn mbap_framing_round_trip() {
        let body = Request::ReadWords {
            table: Table::Holding,
            start: 2,
            count: 3,
        }
        .encode(7);
        let frame = mbap_encode(0x0102, 0, &body);
        assert_eq!(&frame[..7], &[1, 2, 0, 0, 0, 6, 7]);
        let mut stream = frame.clone();
        stream.extend(&frame[..4]);
        let got = mbap_take(&mut stream).unwrap();
        assert_eq!(
            got,
            MbapFrame {
                txn: 0x0102,
                proto: 0,
                body
            }
        );
        assert_eq!(stream.len(), 4, "the next frame stays");
        assert!(mbap_take(&mut stream).is_none());
        let mut junk = vec![0, 1, 0, 0, 0, 0, 9];
        assert!(mbap_take(&mut junk).is_none());
        assert!(junk.is_empty(), "a zero length resets the stream");
    }

    #[test]
    fn request_encode_parse_round_trip() {
        let all = [
            Request::ReadBits {
                table: Table::Coil,
                start: 1,
                count: 9,
            },
            Request::ReadBits {
                table: Table::Discrete,
                start: 0,
                count: 1,
            },
            Request::ReadWords {
                table: Table::Holding,
                start: 3,
                count: 2,
            },
            Request::ReadWords {
                table: Table::Input,
                start: 0,
                count: 5,
            },
            Request::WriteCoil { addr: 4, on: true },
            Request::WriteRegister { addr: 9, value: -3 },
            Request::WriteCoils {
                start: 2,
                values: vec![true, false, true, true, false, false, false, false, true],
            },
            Request::WriteRegisters {
                start: 1,
                values: vec![1, -2, 300],
            },
        ];
        for r in all {
            assert_eq!(Request::parse(&r.encode(3)), Ok(r));
        }
        assert_eq!(Request::parse(&[1, 9, 0, 0, 0, 0]), Err(1));
        assert_eq!(Request::parse(&[1, 3, 0]), Err(3));
    }

    #[test]
    fn tcp_master_and_slave_over_the_wire() {
        let mut master = Master::new(Framing::Tcp, 0, &[cfg(9, [4, 4, 2, 2])]);
        let mut slave = TcpSlave::new(9);
        slave_tables(&mut slave.unit.tables);
        slave.unit.tables.save_float(Table::Input, 0, 3.5);
        slave.unit.tables.save_bool(Table::Discrete, 1, true);
        let (mut m, mut s) = wire();
        m.connected = false;
        for t in 0..50 {
            master.poll(t, &mut m);
            slave.poll(t, &mut s);
        }
        assert!(m.connects > 0, "the master asks the glue to connect");
        assert_eq!(master.tables(9).unwrap().read_float(Table::Input, 0), 0.0);
        m.connected = true;
        let t = master.tables_mut(9).unwrap();
        t.save_int(Table::Holding, 1, -9);
        for t in 50..600 {
            master.poll(t, &mut m);
            slave.poll(t, &mut s);
        }
        let t = master.tables(9).unwrap();
        assert_eq!(t.read_float(Table::Input, 0), 3.5);
        assert!(t.read_bool(Table::Discrete, 1));
        assert_eq!(slave.unit.tables.read_int(Table::Holding, 1), -9);
        assert!(master.slave_status(9));
        assert_eq!(slave.unit.last_error(), 0);
    }

    #[test]
    fn tcp_timeout_closes_the_connection() {
        let mut master = Master::new(Framing::Tcp, 0, &[cfg(9, [2, 0, 0, 0])]);
        let (mut m, _s) = wire();
        for t in 0..500 {
            master.poll(t, &mut m);
        }
        assert!(!master.slave_status(9));
        assert_eq!(master.last_error(9), ERR_TIMEOUT);
        assert!(m.closes >= 1);
    }

    #[test]
    fn tcp_slave_checks_the_header_and_echoes_the_transaction() {
        let mut slave = TcpSlave::new(9);
        slave.unit.tables.configure(Table::Holding, 2);
        slave.unit.tables.save_int(Table::Holding, 0, 5);
        let (host, mut line) = wire();
        let body = [9, 3, 0, 0, 0, 1];
        host.tx.borrow_mut().extend(mbap_encode(0xABCD, 0, &body));
        slave.poll(0, &mut line);
        assert_eq!(
            host.rx.borrow().clone(),
            mbap_encode(0xABCD, 0, &[9, 3, 2, 0, 5])
        );
        host.rx.borrow_mut().clear();
        host.tx.borrow_mut().extend(mbap_encode(1, 7, &body));
        slave.poll(1, &mut line);
        assert!(host.rx.borrow().is_empty());
        assert_eq!(slave.unit.last_error(), ERR_FRAME);
        host.tx
            .borrow_mut()
            .extend(mbap_encode(2, 0, &[9, 3, 0, 5, 0, 1]));
        slave.poll(2, &mut line);
        assert_eq!(host.rx.borrow().clone(), mbap_encode(2, 0, &[9, 0x83, 2]));
        assert_eq!(slave.unit.last_error(), 2);
    }

    fn set(host: &mut ModbusHost, code: i32, value: i32) {
        host.call(0, code, value, 0, 0);
    }

    #[test]
    fn host_settings_commit_read_write_status() {
        let mut host = ModbusHost::new();
        // Before the commit every read is 0.
        assert_eq!(host.call(1, 0, 0, 0, 0), 0);
        // An RTU slave: address 3, 8 holding, 4 input, 8 coils.
        set(&mut host, 0, 2);
        set(&mut host, 1, 1);
        set(&mut host, 2, 19_200);
        set(&mut host, 3, 0);
        set(&mut host, 4, 16);
        set(&mut host, 5, 17);
        set(&mut host, 6, -1);
        set(&mut host, 7, 3);
        set(&mut host, 8, 8);
        set(&mut host, 9, 4);
        set(&mut host, 10, 8);
        set(&mut host, 63, 0);
        assert!(host.has_rtu_slave() && !host.has_rtu_master());
        let new = host.take_new_roles();
        assert_eq!(new.len(), 1);
        assert_eq!(new[0].role, Role::RtuSlave);
        let u = new[0].uart.unwrap();
        assert_eq!((u.uart, u.speed, u.rx, u.tx, u.de), (1, 19_200, 16, 17, -1));
        assert!(host.take_new_roles().is_empty());

        let holding = 0;
        let float = 1 << 4;
        let boolean = 2 << 4;
        let coil = 2;
        // int16 is sign-extended.
        host.call(2, 0, holding, 1, -2);
        assert_eq!(host.call(1, 0, holding, 1, 0), -2);
        host.call(2, 0, holding, 2, 0xFFFF);
        assert_eq!(host.call(1, 0, holding, 2, 0), -1);
        // A float travels as its bits through two registers.
        host.call(2, 0, holding | float, 4, 1.5f32.to_bits() as i32);
        assert_eq!(
            host.call(1, 0, holding | float, 4, 0),
            1.5f32.to_bits() as i32
        );
        assert_eq!(host.call(1, 0, holding, 4, 0), 0x3FC0);
        host.call(2, 0, holding | float, 6, (-273.15f32).to_bits() as i32);
        assert_eq!(
            f32::from_bits(host.call(1, 0, holding | float, 6, 0) as u32),
            -273.15
        );
        // A bool.
        host.call(2, 0, coil | boolean, 5, 7);
        assert_eq!(host.call(1, 0, coil | boolean, 5, 0), 1);
        host.call(2, 0, coil | boolean, 5, 0);
        assert_eq!(host.call(1, 0, coil | boolean, 5, 0), 0);
        // Out of range reads are 0.
        assert_eq!(host.call(1, 0, holding, 100, 0), 0);
        // Status of the own slave: no error yet.
        assert_eq!(host.call(3, -1, 0, 0, 0), 0);
        // A second commit of the same role changes nothing.
        set(&mut host, 0, 2);
        set(&mut host, 7, 4);
        set(&mut host, 63, 0);
        assert_eq!(host.roles().len(), 1);
    }

    #[test]
    fn host_tcp_master_slaves_have_their_own_addresses() {
        let mut host = ModbusHost::new();
        set(&mut host, 0, 3);
        set(&mut host, 2, 502);
        set(&mut host, 3, i32::from_le_bytes([192, 168, 0, 5]));
        set(&mut host, 7, 3);
        // Slave 0: the master's address; 1: its own IP, the master's port; 2: IP and port of its own.
        let ip = |n: usize| ENDPOINT_BASE as i32 + 2 * n as i32;
        set(&mut host, ip(1), i32::from_le_bytes([192, 168, 0, 6]));
        set(&mut host, ip(2), i32::from_le_bytes([10, 0, 0, 7]));
        set(&mut host, ip(2) + 1, 1502);
        set(&mut host, 63, 0);
        let roles = host.take_new_roles();
        let tcp = roles[0].tcp.expect("tcp settings");
        assert_eq!(tcp.remote_count, 3);
        assert_eq!(tcp.remotes[0].ip, [192, 168, 0, 5]);
        assert_eq!(tcp.remotes[0].port, 502);
        assert_eq!(tcp.remotes[1].ip, [192, 168, 0, 6]);
        assert_eq!(tcp.remotes[1].port, 502);
        assert_eq!(tcp.remotes[2].ip, [10, 0, 0, 7]);
        assert_eq!(tcp.remotes[2].port, 1502);
    }

    /// A transport that logs the slaves the master selects.
    struct Selecting {
        end: End,
        log: Vec<usize>,
    }

    impl Transport for Selecting {
        fn send(&mut self, bytes: &[u8]) {
            self.end.send(bytes);
        }
        fn receive(&mut self, buf: &mut Vec<u8>) {
            self.end.receive(buf);
        }
        fn is_connected(&mut self) -> bool {
            self.end.is_connected()
        }
        fn select(&mut self, remote: usize) {
            self.log.push(remote);
        }
    }

    #[test]
    fn tcp_master_selects_the_slave_before_each_request() {
        let mut master = Master::new(
            Framing::Tcp,
            0,
            &[cfg(1, [2, 0, 0, 0]), cfg(2, [2, 0, 0, 0])],
        );
        let (m, _s) = wire();
        let mut t = Selecting {
            end: m,
            log: Vec::new(),
        };
        for now in 0..400 {
            master.poll(now, &mut t);
        }
        assert!(t.log.contains(&0) && t.log.contains(&1), "{:?}", t.log);
    }

    #[test]
    fn a_slave_is_named_by_address_or_by_place() {
        let mut master = Master::new(
            Framing::Tcp,
            0,
            &[
                cfg(1, [4, 0, 0, 0]),
                cfg(1, [8, 0, 0, 0]),
                cfg(5, [2, 0, 0, 0]),
            ],
        );
        // A plain address finds the first slave with it.
        assert_eq!(master.index_of(1), Some(0));
        assert_eq!(master.index_of(5), Some(2));
        assert_eq!(master.index_of(7), None);
        // `(index + 1) << 8` picks the slave by its place, so a repeated Unit ID is reachable.
        assert_eq!(master.index_of(1 << 8), Some(0));
        assert_eq!(master.index_of(2 << 8), Some(1));
        assert_eq!(master.index_of(3 << 8), Some(2));
        assert_eq!(master.index_of(4 << 8), None);
        assert_eq!(
            master.tables_key_mut(2 << 8).unwrap().size(Table::Holding),
            8
        );
        assert_eq!(master.tables_key_mut(1).unwrap().size(Table::Holding), 4);
    }

    #[test]
    fn host_master_takes_more_than_four_slaves() {
        let mut host = ModbusHost::new();
        set(&mut host, 0, 1);
        set(&mut host, 2, 9600);
        set(&mut host, 7, 8);
        for n in 0..8 {
            let b = 16 + 8 * n;
            set(&mut host, b, 10 + n);
            set(&mut host, b + 1, 50);
            set(&mut host, b + 2, 100);
            set(&mut host, b + 3, 4 + n);
        }
        let remotes = host.remotes();
        assert_eq!(remotes.len(), 8);
        // The slaves after the fifth sit past the commit code 63 and keep their own values.
        assert_eq!(remotes[7].address, 17);
        assert_eq!(remotes[7].sizes[0], 11);
        assert_eq!(remotes[5].address, 15);
        // Code 63 is the commit, not a stored value.
        assert_eq!(host.settings[63], 0);
        // More than the limit is cut.
        set(&mut host, 7, 99);
        assert_eq!(host.remotes().len(), MAX_REMOTES);
    }

    #[test]
    fn host_master_to_host_slave() {
        let mut master = ModbusHost::new();
        let mut slave = ModbusHost::new();
        // Master of two slaves (the second does not exist), poll 50 ms, timeout 100 ms.
        set(&mut master, 0, 1);
        set(&mut master, 2, 9600);
        set(&mut master, 7, 2);
        for (n, addr) in [(0, 5), (1, 6)] {
            let b = 16 + 8 * n;
            set(&mut master, b, addr);
            set(&mut master, b + 1, 50);
            set(&mut master, b + 2, 100);
            set(&mut master, b + 3, 4);
            set(&mut master, b + 4, 4);
            set(&mut master, b + 5, 4);
            set(&mut master, b + 6, 4);
        }
        set(&mut master, 63, 0);
        set(&mut slave, 0, 2);
        set(&mut slave, 2, 9600);
        set(&mut slave, 7, 5);
        for k in 8..12 {
            set(&mut slave, k, 4);
        }
        set(&mut slave, 63, 0);

        let master_bit = 1 << 8;
        slave.call(2, 0, 1 | 1 << 4, 0, 2.5f32.to_bits() as i32); // input register 0..1 as float
        slave.call(2, 0, 0, 3, 99); // holding 3
        slave.call(2, 0, 3 | 2 << 4, 2, 1); // discrete 2
        let (mut m, mut s) = wire();
        for t in 0..1500 {
            master.poll_rtu_master(t, &mut m);
            slave.poll_rtu_slave(t, &mut s);
        }
        assert_eq!(
            f32::from_bits(master.call(1, 5, 1 | 1 << 4 | master_bit, 0, 0) as u32),
            2.5
        );
        assert_eq!(master.call(1, 5, master_bit, 3, 0), 99);
        assert_eq!(master.call(1, 5, 3 | 2 << 4 | master_bit, 2, 0), 1);
        assert_eq!(master.call(3, 5, 0, 0, 0), 1);
        assert_eq!(
            master.call(3, 6, 0, 0, 0),
            0,
            "the missing slave is offline"
        );
        assert_eq!(
            master.call(3, 7, 0, 0, 0),
            0,
            "an unknown slave is not online"
        );
        // The master writes a holding register and a float; the slave sees them.
        master.call(2, 5, master_bit, 1, -400);
        master.call(2, 5, master_bit | 1 << 4, 2, 0.25f32.to_bits() as i32);
        for t in 1500..3000 {
            master.poll_rtu_master(t, &mut m);
            slave.poll_rtu_slave(t, &mut s);
        }
        assert_eq!(slave.call(1, 0, 0, 1, 0), -400);
        assert_eq!(f32::from_bits(slave.call(1, 0, 1 << 4, 2, 0) as u32), 0.25);
        assert_eq!(slave.call(3, -1, 0, 0, 0), 0);
    }

    #[test]
    fn host_tcp_roles_report_their_settings() {
        let mut host = ModbusHost::new();
        set(&mut host, 0, 3);
        set(&mut host, 1, 1);
        set(&mut host, 2, 502);
        set(&mut host, 3, i32::from_le_bytes([192, 168, 1, 10]));
        set(&mut host, 7, 1);
        set(&mut host, 16, 1);
        set(&mut host, 17, 100);
        set(&mut host, 18, 500);
        set(&mut host, 19, 2);
        set(&mut host, 63, 0);
        let roles = host.take_new_roles();
        assert_eq!(roles.len(), 1);
        assert_eq!(roles[0].role, Role::TcpMaster);
        let mut remotes = [Endpoint::default(); MAX_REMOTES];
        remotes[0] = Endpoint {
            ip: [192, 168, 1, 10],
            port: 502,
        };
        assert_eq!(
            roles[0].tcp,
            Some(TcpSettings {
                interface: 1,
                port: 502,
                server_ip: [192, 168, 1, 10],
                remotes,
                remote_count: 1,
            })
        );
        assert!(host.has_tcp_master());
        // TCP calls go to the TCP master (bit 9).
        host.call(2, 1, 1 << 9 | 1 << 8, 0, 7);
        assert_eq!(host.call(1, 1, 1 << 9 | 1 << 8, 0, 0), 7);
        assert_eq!(
            host.call(1, 1, 1 << 8, 0, 0),
            0,
            "the RTU master does not exist"
        );
        assert_eq!(
            host.call(3, 1, 1 << 9, 0, 0),
            0,
            "not online before the first answer"
        );
    }

    /// An RTU slave at address 5 with 8 holding registers (the host calls need no UART).
    fn float_slave() -> ModbusHost {
        let mut host = ModbusHost::new();
        set(&mut host, 0, 2);
        set(&mut host, 2, 9600);
        set(&mut host, 7, 5);
        set(&mut host, 8, 8);
        set(&mut host, 9, 4);
        set(&mut host, 10, 4);
        set(&mut host, 11, 4);
        set(&mut host, 63, 0);
        host
    }

    #[test]
    fn float_word_swap() {
        const SWAP: i32 = 1 << 10;
        let holding_float = 1 << 4;
        let bits = 1.5f32.to_bits();

        // Written with swap, read with swap: the same float.
        let mut host = float_slave();
        host.call(2, 5, holding_float | SWAP, 0, bits as i32);
        assert_eq!(
            f32::from_bits(host.call(1, 5, holding_float | SWAP, 0, 0) as u32),
            1.5
        );

        // The same registers read without swap: the halves are exchanged, low word first.
        assert_eq!(
            host.call(1, 5, holding_float, 0, 0) as u32,
            bits.rotate_left(16)
        );
        assert_eq!(host.call(1, 5, 0, 0, 0), 0, "high word in register 0");
        assert_eq!(host.call(1, 5, 0, 1, 0), 0x3FC0, "low word in register 1");

        // Without swap a float is stored and read as before.
        host.call(2, 5, holding_float, 2, bits as i32);
        assert_eq!(host.call(1, 5, holding_float, 2, 0), bits as i32);
        assert_eq!(
            host.call(1, 5, holding_float | SWAP, 2, 0) as u32,
            bits.rotate_left(16)
        );
    }
}
