use super::core_flash::CoreFlash;
use crab_update::{
    engine::{Engine, Grant, ReceiverPolicy},
    transport,
};
use std::io::{self, Read, Write};

pub trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

/// Process one USB frame. The caller supplies authenticated local policy and a finite-timeout stream.
pub fn serve_one(
    stream: &mut dyn Stream,
    engine: &mut Engine<CoreFlash>,
    policy: ReceiverPolicy<'_>,
    mut grant: Grant<'_>,
    now: u64,
) -> io::Result<()> {
    // The core-only backend must reject component actions in preflight, before any erase.
    // Preserve all other authorization checks in the shared receiver.
    grant.rights.authenticated &= grant.rights.core;
    grant.rights.components = false;
    transport::serve_one(&mut &mut *stream, engine, policy, grant, now)
}
