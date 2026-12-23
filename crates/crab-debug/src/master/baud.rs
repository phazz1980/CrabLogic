//! A USB-UART debug session always opens at the boot rate. Only a capable
//! master can request the second phase. Neither uploads nor TCP use this path.
use crate::transport::{Transport, BAUD};
use std::io;
use std::time::{Duration, Instant};

const FAST: u32 = 460_800;
const PING: &[u8] = b"baud ping\n";

pub(super) enum Speed {
    Boot(bool),
    Waiting(Instant),
    Confirming(Instant),
    Fast { sent: Instant, heard: Instant },
}

impl Speed {
    pub fn new(allow: bool) -> Self {
        Self::Boot(allow)
    }

    pub fn attempted(&self) -> bool {
        !matches!(self, Self::Boot(_))
    }

    pub fn pending(&self) -> bool {
        matches!(self, Self::Waiting(_) | Self::Confirming(_))
    }

    // Outer None means no change. Hide the rate until the round trip succeeds.
    pub fn receive(
        &mut self,
        line: &str,
        port: &mut dyn Transport,
    ) -> io::Result<Option<Option<u32>>> {
        let now = Instant::now();
        match (&*self, line) {
            (Self::Boot(allow), _)
                if line.starts_with("caps=") && port.baud_rate() == Some(BAUD) =>
            {
                if *allow && line[5..].split(',').any(|c| c.trim() == "baud460800") {
                    *self = Self::Waiting(now);
                    port.write_all(b"baud 460800\n")?;
                    return Ok(Some(None));
                }
                return Ok(Some(Some(BAUD)));
            }
            (Self::Waiting(_), "baud ready") => {
                port.set_baud_rate(FAST)?;
                *self = Self::Confirming(now);
                port.write_all(PING)?;
            }
            (Self::Confirming(_) | Self::Fast { .. }, "baud 460800") => {
                *self = Self::Fast {
                    sent: now,
                    heard: now,
                };
                return Ok(Some(Some(FAST)));
            }
            _ => {}
        }
        Ok(None)
    }

    pub fn tick(&mut self, port: &mut dyn Transport) -> io::Result<()> {
        let last = match self {
            Self::Boot(_) => return Ok(()),
            Self::Waiting(t) | Self::Confirming(t) => t,
            Self::Fast { sent, heard } => {
                if heard.elapsed() < Duration::from_secs(2)
                    && sent.elapsed() >= Duration::from_millis(750)
                {
                    port.write_all(PING)?;
                    *sent = Instant::now();
                }
                heard
            }
        };
        if last.elapsed() >= Duration::from_secs(2) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Нет подтверждения скорости UART",
            ));
        }
        Ok(())
    }

    pub fn restore(&self, port: &mut dyn Transport) {
        if port.baud_rate() == Some(FAST) {
            let _ = port.write_all(b"baud 115200\n");
            let _ = port.set_baud_rate(BAUD);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Port(Option<u32>, Vec<u8>);
    impl Transport for Port {
        fn baud_rate(&self) -> Option<u32> {
            self.0
        }
        fn set_baud_rate(&mut self, rate: u32) -> io::Result<()> {
            self.0 = Some(rate);
            Ok(())
        }
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }
        fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
            self.1.extend_from_slice(data);
            Ok(())
        }
    }

    #[test]
    fn confirms_both_rates_and_restores_boot_speed() {
        let mut p = Port(Some(BAUD), vec![]);
        let mut s = Speed::new(true);
        assert_eq!(s.receive("caps=us,baud460800", &mut p).unwrap(), Some(None));
        assert_eq!(p.0, Some(BAUD));
        assert!(s.pending());
        assert_eq!(s.receive("baud ready", &mut p).unwrap(), None);
        assert_eq!(p.0, Some(FAST));
        assert_eq!(s.receive("baud 460800", &mut p).unwrap(), Some(Some(FAST)));
        assert!(!s.pending());
        s.restore(&mut p);
        assert_eq!(p.0, Some(BAUD));
        assert_eq!(p.1, b"baud 460800\nbaud ping\nbaud 115200\n");
    }

    #[test]
    fn skips_network_legacy_and_retry_after_failed_confirmation() {
        let mut p = Port::default();
        let mut s = Speed::new(true);
        assert_eq!(s.receive("caps=baud460800", &mut p).unwrap(), None);
        p.0 = Some(BAUD);
        assert_eq!(s.receive("caps=us", &mut p).unwrap(), Some(Some(BAUD)));
        let mut failed = Speed::Confirming(Instant::now() - Duration::from_secs(3));
        assert!(failed.tick(&mut p).is_err());
        let mut retry = Speed::new(false);
        assert_eq!(
            retry.receive("caps=baud460800", &mut p).unwrap(),
            Some(Some(BAUD))
        );
        assert!(p.1.is_empty());
    }
}
