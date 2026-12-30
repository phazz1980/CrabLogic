//! Device and host share the exact C6 archive frame and streaming checks.
//! This is an application framing layer. Only an authenticated confidential
//! TLS connection whose EOF means verified peer close_notify is permitted.
use crate::{lease_receipt::PAYLOAD_BYTES, recovery::Backup};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};

pub const MAX_ARCHIVE: u32 = 1424 * 1024 + 356 * 12 + 16;
pub const HEADER_BYTES: usize = 240;
pub const ACK_BYTES: usize = 40;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    Upload = 1,
    Restore = 2,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid C6 archive exchange")
}

pub fn header(
    direction: Direction,
    request: &[u8; PAYLOAD_BYTES],
    backup: Backup,
) -> io::Result<[u8; HEADER_BYTES]> {
    if &request[..8] != b"TR4GRT1\0"
        || request[8] != 1
        || !(16..=MAX_ARCHIVE).contains(&backup.bytes)
    {
        return Err(invalid());
    }
    let mut b = [0; HEADER_BYTES];
    b[..8].copy_from_slice(b"TR4ARC1\0");
    b[8] = direction as u8;
    b[16..204].copy_from_slice(request);
    b[204..208].copy_from_slice(&backup.bytes.to_le_bytes());
    b[208..].copy_from_slice(&backup.sha256);
    Ok(b)
}

pub fn ack(backup: Backup) -> [u8; ACK_BYTES] {
    let mut b = [0; ACK_BYTES];
    b[..8].copy_from_slice(b"TR4ACK1\0");
    b[8..].copy_from_slice(&backup.sha256);
    b
}

/// Read must return 0 only for authenticated close_notify, not TCP EOF.
/// finish_write must send authenticated close_notify without closing the
/// read side. Implementations must enforce bounded network deadlines.
pub trait ArchiveStream: Read + Write {
    fn finish_write(&mut self) -> io::Result<()>;
}

struct Check {
    expected: Backup,
    remaining: u32,
    hash: Sha256,
    failed: bool,
}
impl Check {
    fn new(expected: Backup) -> Self {
        Self {
            expected,
            remaining: expected.bytes,
            hash: Sha256::new(),
            failed: false,
        }
    }
    fn accept(&mut self, data: &[u8]) -> io::Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(u32::try_from(data.len()).map_err(|_| invalid())?)
            .ok_or_else(invalid)?;
        self.hash.update(data);
        Ok(())
    }
    fn verify(&self) -> io::Result<()> {
        if self.failed
            || self.remaining != 0
            || <[u8; 32]>::from(self.hash.clone().finalize()) != self.expected.sha256
        {
            return Err(invalid());
        }
        Ok(())
    }
}

/// A complete local archive must first be measured under exclusive
/// snapshot ownership. The same bytes must be streamed until this
/// receipt is verified. Receipt is not permission to erase flash.
pub struct Upload<S> {
    stream: S,
    check: Check,
}
impl<S: ArchiveStream> Upload<S> {
    pub fn begin(mut stream: S, request: &[u8; PAYLOAD_BYTES], backup: Backup) -> io::Result<Self> {
        stream.write_all(&header(Direction::Upload, request, backup)?)?;
        Ok(Self {
            stream,
            check: Check::new(backup),
        })
    }

    pub fn finish(mut self) -> io::Result<()> {
        self.check.verify()?;
        self.stream.finish_write()?;
        let mut reply = [0; ACK_BYTES];
        self.stream.read_exact(&mut reply)?;
        if reply != ack(self.check.expected) || self.stream.read(&mut [0u8; 1])? != 0 {
            return Err(invalid());
        }
        Ok(())
    }
}
impl<S: ArchiveStream> Write for Upload<S> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.check.failed || b.len() > self.check.remaining as usize {
            self.check.failed = true;
            return Err(invalid());
        }
        let result = (|| {
            let n = self.stream.write(b)?;
            if n > b.len() || (n == 0 && !b.is_empty()) {
                return Err(invalid());
            }
            self.check.accept(&b[..n])?;
            Ok(n)
        })();
        if result.is_err() {
            self.check.failed = true;
        }
        result
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.check.failed {
            return Err(invalid());
        }
        let result = self.stream.flush();
        if result.is_err() {
            self.check.failed = true;
        }
        result
    }
}

/// A restore consumer must validate the entire download before committing
/// RestoreComplete. An initial verification-only pass with a fresh request
/// is required before writing flash; subsequent per-record writes remain
/// invisible until the second whole-stream verification and journal CAS.
pub struct Download<S> {
    stream: S,
    check: Check,
    verified: bool,
}
impl<S: ArchiveStream> Download<S> {
    pub fn begin(mut stream: S, request: &[u8; PAYLOAD_BYTES], backup: Backup) -> io::Result<Self> {
        stream.write_all(&header(Direction::Restore, request, backup)?)?;
        stream.finish_write()?;
        Ok(Self {
            stream,
            check: Check::new(backup),
            verified: false,
        })
    }
    /// Must be called after exact body consumption, including on an empty
    /// logical archive. Extra bytes or a raw TCP close must fail closed.
    pub fn finish(&mut self) -> io::Result<()> {
        if self.verified {
            return Ok(());
        }
        let result = (|| {
            self.check.verify()?;
            if self.stream.read(&mut [0u8; 1])? != 0 {
                return Err(invalid());
            }
            self.verified = true;
            Ok(())
        })();
        if result.is_err() {
            self.check.failed = true;
        }
        result
    }
}
impl<S: ArchiveStream> Read for Download<S> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.check.failed {
            return Err(invalid());
        }
        if b.is_empty() {
            return Ok(0);
        }
        if self.check.remaining == 0 {
            self.finish()?;
            return Ok(0);
        }
        let len = b.len().min(self.check.remaining as usize);
        let result = (|| {
            let n = self.stream.read(&mut b[..len])?;
            if n == 0 || n > len {
                return Err(invalid());
            }
            self.check.accept(&b[..n])?;
            Ok(n)
        })();
        if result.is_err() {
            self.check.failed = true;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, io::Cursor, rc::Rc};
    struct Stream {
        input: Cursor<Vec<u8>>,
        output: Rc<RefCell<Vec<u8>>>,
        closed: bool,
        clean: bool,
    }
    impl Read for Stream {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            if !self.closed {
                return Err(invalid());
            }
            let n = self.input.read(b)?;
            if n == 0 && !self.clean {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            Ok(n)
        }
    }
    impl Write for Stream {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            if self.closed {
                return Err(invalid());
            }
            let n = b.len().min(7);
            self.output.borrow_mut().extend_from_slice(&b[..n]);
            Ok(n)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl ArchiveStream for Stream {
        fn finish_write(&mut self) -> io::Result<()> {
            self.closed = true;
            Ok(())
        }
    }
    fn setup(input: Vec<u8>, clean: bool) -> (Stream, Rc<RefCell<Vec<u8>>>) {
        let output = Rc::new(RefCell::new(Vec::new()));
        (
            Stream {
                input: Cursor::new(input),
                output: output.clone(),
                closed: false,
                clean,
            },
            output,
        )
    }
    fn fixture() -> ([u8; PAYLOAD_BYTES], Backup, Vec<u8>) {
        let mut req = [0; PAYLOAD_BYTES];
        req[..8].copy_from_slice(b"TR4GRT1\0");
        req[8] = 1;
        let data = vec![42; 4097];
        let backup = Backup {
            bytes: data.len() as u32,
            sha256: Sha256::digest(&data).into(),
        };
        (req, backup, data)
    }
    #[test]
    fn exact_short_writes_and_receipt() {
        let (req, backup, data) = fixture();
        let (stream, output) = setup(ack(backup).to_vec(), true);
        let mut upload = Upload::begin(stream, &req, backup).unwrap();
        upload.write_all(&data).unwrap();
        upload.finish().unwrap();
        let mut expected = header(Direction::Upload, &req, backup).unwrap().to_vec();
        expected.extend(data);
        assert_eq!(*output.borrow(), expected);
    }
    #[test]
    fn no_success_incomplete_hash_bad_ack_or_unclean_eof() {
        let (req, backup, data) = fixture();
        for case in 0..6 {
            let mut receipt = ack(backup).to_vec();
            if case == 3 {
                receipt[8] ^= 1;
            }
            if case == 4 {
                receipt.push(0);
            }
            let (stream, _) = setup(receipt, case != 5);
            let mut up = Upload::begin(stream, &req, backup).unwrap();
            let mut bytes = data.clone();
            if case == 0 {
                bytes.pop();
            }
            if case == 1 {
                bytes[0] ^= 1;
            }
            if case == 2 {
                bytes.push(1);
            }
            let result = up.write_all(&bytes).and_then(|_| up.finish());
            assert!(result.is_err(), "case {case}");
        }
    }
    #[test]
    fn download_checks_exact_bytes_and_authenticated_end() {
        let (req, backup, data) = fixture();
        for case in 0..5 {
            let mut bytes = data.clone();
            if case == 1 {
                bytes.pop();
            }
            if case == 2 {
                bytes[0] ^= 1;
            }
            if case == 3 {
                bytes.push(0);
            }
            let (stream, out) = setup(bytes, case != 4);
            let mut down = Download::begin(stream, &req, backup).unwrap();
            let mut result = Vec::new();
            let status = down.read_to_end(&mut result).and_then(|_| down.finish());
            assert_eq!(status.is_ok(), case == 0);
            assert_eq!(
                *out.borrow(),
                header(Direction::Restore, &req, backup).unwrap()
            );
            if case == 0 {
                assert_eq!(result, data);
            }
        }
    }
}
