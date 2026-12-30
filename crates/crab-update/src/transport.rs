use std::io::{self, Read, Write};

pub const MAX_DATA: usize = 4096;
pub const MAX_RETRIES: usize = 8;
const MAX_FRAME: usize = crate::manifest::MAX_MANIFEST + 4352;
const FLAG: u8 = 0x7e;
const ESC: u8 = 0x7d;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    Data {
        session: u64,
        id: String,
        offset: u32,
        data: Vec<u8>,
    },
    Ack {
        session: u64,
        id: String,
        offset: u32,
    },
    Begin {
        manifest: Vec<u8>,
        signature: Vec<u8>,
        selected: Vec<String>,
    },
    Ready {
        session: u64,
        chunk: u16,
    },
    Status {
        session: u64,
    },
    Progress {
        session: u64,
        state: u8,
        index: u32,
        offset: u32,
    },
    Verify {
        session: u64,
    },
    Commit {
        session: u64,
    },
    Abort {
        session: u64,
    },
    Done {
        session: u64,
    },
    Error {
        code: u8,
    },
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Некорректный кадр обновления")
}
fn put_id(body: &mut Vec<u8>, id: &str) -> io::Result<()> {
    if id.is_empty() || id.len() > 64 {
        return Err(invalid());
    }
    body.push(id.len() as u8);
    body.extend_from_slice(id.as_bytes());
    Ok(())
}
pub fn encode(frame: &Frame) -> io::Result<Vec<u8>> {
    let mut body = vec![1];
    match frame {
        Frame::Data {
            session,
            id,
            offset,
            data,
        } => {
            if data.is_empty() || data.len() > MAX_DATA {
                return Err(invalid());
            }
            body.push(1);
            body.extend_from_slice(&session.to_le_bytes());
            body.extend_from_slice(&offset.to_le_bytes());
            put_id(&mut body, id)?;
            body.extend_from_slice(&(data.len() as u16).to_le_bytes());
            body.extend_from_slice(data);
        }
        Frame::Ack {
            session,
            id,
            offset,
        } => {
            body.push(2);
            body.extend_from_slice(&session.to_le_bytes());
            body.extend_from_slice(&offset.to_le_bytes());
            put_id(&mut body, id)?;
        }
        Frame::Begin {
            manifest,
            signature,
            selected,
        } => {
            if manifest.is_empty()
                || manifest.len() > crate::manifest::MAX_MANIFEST
                || signature.len() != 64
                || selected.len() > 65
            {
                return Err(invalid());
            }
            body.push(3);
            body.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
            body.extend_from_slice(manifest);
            body.extend_from_slice(signature);
            body.push(selected.len() as u8);
            for id in selected {
                put_id(&mut body, id)?;
            }
        }
        Frame::Ready { session, chunk } => {
            body.push(4);
            body.extend_from_slice(&session.to_le_bytes());
            body.extend_from_slice(&chunk.to_le_bytes());
        }
        Frame::Status { session }
        | Frame::Verify { session }
        | Frame::Commit { session }
        | Frame::Abort { session }
        | Frame::Done { session } => {
            body.push(match frame {
                Frame::Status { .. } => 5,
                Frame::Verify { .. } => 6,
                Frame::Commit { .. } => 7,
                Frame::Abort { .. } => 8,
                _ => 9,
            });
            body.extend_from_slice(&session.to_le_bytes());
        }
        Frame::Progress {
            session,
            state,
            index,
            offset,
        } => {
            body.push(10);
            body.extend_from_slice(&session.to_le_bytes());
            body.push(*state);
            body.extend_from_slice(&index.to_le_bytes());
            body.extend_from_slice(&offset.to_le_bytes());
        }
        Frame::Error { code } => {
            body.push(11);
            body.push(*code);
        }
    }
    body.extend_from_slice(&crc32fast::hash(&body).to_le_bytes());
    let mut wire = Vec::with_capacity(body.len() + 2);
    wire.push(FLAG);
    for b in body {
        if b == FLAG || b == ESC {
            wire.extend_from_slice(&[ESC, b ^ 0x20]);
        } else {
            wire.push(b);
        }
    }
    wire.push(FLAG);
    Ok(wire)
}
struct Fields<'a>(&'a [u8]);
impl<'a> Fields<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let out = self.0.get(..n).ok_or_else(invalid)?;
        self.0 = &self.0[n..];
        Ok(out)
    }
    fn byte(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().map_err(|_| invalid())?,
        ))
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().map_err(|_| invalid())?,
        ))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().map_err(|_| invalid())?,
        ))
    }
    fn id(&mut self) -> io::Result<String> {
        let n = self.byte()? as usize;
        if n == 0 || n > 64 {
            return Err(invalid());
        }
        Ok(std::str::from_utf8(self.take(n)?)
            .map_err(|_| invalid())?
            .to_owned())
    }
}
fn decode(body: &[u8]) -> io::Result<Frame> {
    if body.len() < 6 || body[0] != 1 {
        return Err(invalid());
    }
    let n = body.len() - 4;
    if crc32fast::hash(&body[..n]).to_le_bytes() != body[n..] {
        return Err(invalid());
    }
    let mut f = Fields(&body[2..n]);
    let frame = match body[1] {
        1 => {
            let session = f.u64()?;
            let offset = f.u32()?;
            let id = f.id()?;
            let n = f.u16()? as usize;
            if n == 0 || n > MAX_DATA {
                return Err(invalid());
            }
            Frame::Data {
                session,
                offset,
                id,
                data: f.take(n)?.to_vec(),
            }
        }
        2 => {
            let session = f.u64()?;
            let offset = f.u32()?;
            let id = f.id()?;
            Frame::Ack {
                session,
                id,
                offset,
            }
        }
        3 => {
            let n = f.u32()? as usize;
            if n == 0 || n > crate::manifest::MAX_MANIFEST {
                return Err(invalid());
            }
            let manifest = f.take(n)?.to_vec();
            let signature = f.take(64)?.to_vec();
            let count = f.byte()? as usize;
            if count > 65 {
                return Err(invalid());
            }
            let mut selected = Vec::with_capacity(count);
            for _ in 0..count {
                selected.push(f.id()?);
            }
            Frame::Begin {
                manifest,
                signature,
                selected,
            }
        }
        4 => Frame::Ready {
            session: f.u64()?,
            chunk: f.u16()?,
        },
        5 => Frame::Status { session: f.u64()? },
        6 => Frame::Verify { session: f.u64()? },
        7 => Frame::Commit { session: f.u64()? },
        8 => Frame::Abort { session: f.u64()? },
        9 => Frame::Done { session: f.u64()? },
        10 => Frame::Progress {
            session: f.u64()?,
            state: f.byte()?,
            index: f.u32()?,
            offset: f.u32()?,
        },
        11 => Frame::Error { code: f.byte()? },
        _ => return Err(invalid()),
    };
    if !f.0.is_empty() {
        return Err(invalid());
    }
    Ok(frame)
}
/// The underlying reader must have a finite read timeout.
pub fn read_frame<R: Read>(reader: &mut R) -> io::Result<Frame> {
    let mut body = Vec::with_capacity(256);
    let mut started = false;
    let mut escape = false;
    let mut discard = false;
    let mut limit = MAX_DATA + 96;
    for _ in 0..(MAX_FRAME * 4) {
        let mut byte = [0];
        reader.read_exact(&mut byte)?;
        let b = byte[0];
        if b == FLAG {
            if started && !body.is_empty() && !discard && !escape {
                // A truncated frame can end at the opening flag of the next
                // frame. Keep that flag as the start when the old CRC fails.
                if let Ok(frame) = decode(&body) {
                    return Ok(frame);
                }
            }
            started = true;
            body.clear();
            escape = false;
            discard = false;
            limit = MAX_DATA + 96;
        } else if started && !discard {
            if escape {
                body.push(b ^ 0x20);
                escape = false;
            } else if b == ESC {
                escape = true;
            } else {
                body.push(b);
            }
            if body.len() == 2 && (body[0] != 1 || !(1..=11).contains(&body[1])) {
                discard = true;
                body.clear();
                continue;
            }
            if body.len() == 6 && body[1] == 3 {
                let size = u32::from_le_bytes([body[2], body[3], body[4], body[5]]) as usize;
                if size == 0 || size > crate::manifest::MAX_MANIFEST {
                    discard = true;
                    body.clear();
                    continue;
                }
                // Avoid geometric growth to twice the maximum manifest size.
                limit = (size + 4352).min(MAX_FRAME);
                body.reserve_exact(limit.saturating_sub(body.len()));
            }
            if body.len() > limit {
                discard = true;
                body.clear();
            }
        }
    }
    Err(invalid())
}
pub fn send_chunk<T: Read + Write>(
    stream: &mut T,
    session: u64,
    id: &str,
    offset: u32,
    data: &[u8],
    retries: usize,
) -> io::Result<u32> {
    if data.is_empty()
        || data.len() > MAX_DATA
        || id.is_empty()
        || id.len() > 64
        || retries > MAX_RETRIES
    {
        return Err(invalid());
    }
    let end = offset.checked_add(data.len() as u32).ok_or_else(invalid)?;
    let frame = encode(&Frame::Data {
        session,
        id: id.to_owned(),
        offset,
        data: data.to_vec(),
    })?;
    for attempt in 0..=retries {
        stream.write_all(&frame)?;
        stream.flush()?;
        let mut stale = 0;
        let reply = loop {
            match read_frame(stream) {
                Ok(Frame::Ack {
                    session: s,
                    id: component,
                    offset: o,
                }) if (s != session || component != id || o < end) && stale < 8 => {
                    stale += 1;
                }
                reply => break reply,
            }
        };
        match reply {
            Ok(Frame::Ack {
                session: s,
                id: component,
                offset: o,
            }) if s == session && component == id && o == end => return Ok(end),
            Ok(_) => return Err(invalid()),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) && attempt < retries => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}
pub fn receive_chunk<R: Read, W: Write, F: crate::engine::Flash>(
    reader: &mut R,
    writer: &mut W,
    engine: &mut crate::engine::Engine<F>,
    now: u64,
) -> Result<u32, ReceiveError> {
    let Frame::Data {
        session,
        id,
        offset,
        data,
    } = read_frame(reader)?
    else {
        return Err(ReceiveError::Protocol);
    };
    let ack = engine.data(session, &id, offset, &data, crc32fast::hash(&data), now)?;
    write_frame(
        writer,
        &Frame::Ack {
            session,
            id,
            offset: ack,
        },
    )?;
    Ok(ack)
}
fn write_frame(writer: &mut impl Write, frame: &Frame) -> io::Result<()> {
    writer.write_all(&encode(frame)?)?;
    writer.flush()
}
#[derive(Debug)]
pub enum ReceiveError {
    Io(io::Error),
    Engine(crate::engine::Error),
    Protocol,
}
impl From<io::Error> for ReceiveError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<crate::engine::Error> for ReceiveError {
    fn from(e: crate::engine::Error) -> Self {
        Self::Engine(e)
    }
}

fn error_code(error: crate::engine::Error) -> u8 {
    use crate::engine::Error as E;
    match error {
        E::Unauthorized => 1,
        E::Manifest => 2,
        E::Preflight => 3,
        E::Busy => 4,
        E::State => 5,
        E::Session => 6,
        E::Timeout => 7,
        E::Bounds => 8,
        E::Conflict => 9,
        E::Crc => 10,
        E::Digest => 11,
        E::Health => 12,
        E::Flash(_) => 13,
    }
}
fn progress<F: crate::engine::Flash>(
    engine: &crate::engine::Engine<F>,
    session: u64,
) -> Result<Frame, crate::engine::Error> {
    let (state, index, offset) = engine.status(session)?;
    Ok(Frame::Progress {
        session,
        state: state as u8,
        index: index as u32,
        offset,
    })
}

/// Process one request using locally authenticated policy and a locally issued session.
/// No trust material or privileges are accepted from the wire.
pub fn serve_one<S: Read + Write, F: crate::engine::Flash>(
    stream: &mut S,
    engine: &mut crate::engine::Engine<F>,
    policy: crate::engine::ReceiverPolicy<'_>,
    grant: crate::engine::Grant<'_>,
    now: u64,
) -> io::Result<()> {
    let request = read_frame(stream)?;
    let reply = dispatch(request, engine, policy, grant, now);
    write_frame(stream, &reply)
}

/// Dispatch a single frame after the transport has authenticated its peer.
pub fn dispatch<F: crate::engine::Flash>(
    request: Frame,
    engine: &mut crate::engine::Engine<F>,
    policy: crate::engine::ReceiverPolicy<'_>,
    grant: crate::engine::Grant<'_>,
    now: u64,
) -> Frame {
    if !grant.rights.authenticated
        || grant.session == 0
        || grant.board_id != policy.inventory.board_id
    {
        return Frame::Error { code: 1 };
    }
    let request_session = match &request {
        Frame::Data { session, .. }
        | Frame::Status { session }
        | Frame::Verify { session }
        | Frame::Commit { session }
        | Frame::Abort { session } => Some(*session),
        _ => None,
    };
    if request_session.is_some_and(|session| session != grant.session) {
        return Frame::Error { code: 6 };
    }
    if !grant.maintenance
        && matches!(
            request,
            Frame::Data { .. } | Frame::Verify { .. } | Frame::Commit { .. }
        )
    {
        return Frame::Error { code: 1 };
    }
    if let Some(session) = request_session {
        if let Err(e) = engine.authorize(session, grant.rights) {
            return Frame::Error {
                code: error_code(e),
            };
        }
    }
    let result = match request {
        Frame::Begin {
            manifest,
            signature,
            selected,
        } => {
            let ids: Vec<&str> = selected.iter().map(String::as_str).collect();
            let selection = if ids.is_empty() {
                None
            } else {
                Some(ids.as_slice())
            };
            engine
                .begin_selected(&manifest, &signature, policy, grant, selection, now)
                .map(|()| Frame::Ready {
                    session: grant.session,
                    chunk: engine.chunk() as u16,
                })
        }
        Frame::Data {
            session,
            id,
            offset,
            data,
        } => engine
            .data(session, &id, offset, &data, crc32fast::hash(&data), now)
            .map(|offset| Frame::Ack {
                session,
                id,
                offset,
            }),
        Frame::Status { session } => engine
            .status(session)
            .and_then(|_| engine.tick(now))
            .and_then(|()| progress(engine, session)),
        Frame::Verify { session } => engine
            .verify_component(session, now)
            .and_then(|()| progress(engine, session)),
        Frame::Commit { session } => engine
            .commit(session, now, grant.maintenance)
            .and_then(|()| progress(engine, session)),
        Frame::Abort { session } => engine
            .abort(session)
            .and_then(|()| progress(engine, session)),
        _ => {
            return Frame::Error { code: 0 };
        }
    };
    result.unwrap_or_else(|e| Frame::Error {
        code: error_code(e),
    })
}

/// Exchange one control request. Mutating commands are not automatically retried.
pub fn exchange<T: Read + Write>(stream: &mut T, request: &Frame) -> io::Result<Frame> {
    write_frame(stream, request)?;
    read_frame(stream)
}

/// Check advertised support before sending any update command to a device.
pub fn begin_usb<T: Read + Write>(
    stream: &mut T,
    inventory: &crate::preflight::Inventory,
    manifest: &[u8],
    signature: &[u8],
    selected: &[&str],
) -> io::Result<(u64, usize)> {
    if !inventory.update_v1 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Плата не поддерживает update_v1",
        ));
    }
    if manifest.is_empty()
        || manifest.len() > crate::manifest::MAX_MANIFEST
        || signature.len() != 64
        || selected.len() > 65
        || selected.iter().any(|s| s.is_empty() || s.len() > 64)
    {
        return Err(invalid());
    }
    match exchange(
        stream,
        &Frame::Begin {
            manifest: manifest.to_vec(),
            signature: signature.to_vec(),
            selected: selected.iter().map(|s| (*s).to_owned()).collect(),
        },
    )? {
        Frame::Ready { session, chunk }
            if session != 0 && chunk > 0 && chunk as usize <= MAX_DATA =>
        {
            Ok((session, chunk as usize))
        }
        Frame::Error { code } => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Обновление отклонено, код {code}"),
        )),
        _ => Err(invalid()),
    }
}
