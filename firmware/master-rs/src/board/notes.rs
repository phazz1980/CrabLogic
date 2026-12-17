//! Messages of the master's own services (PCF8574, Modbus, the web page) for the journal: queued
//! from any task, written by the main loop with their source as the tag.

use super::note_queue::{dropped_text, NoteQueue};

static NOTES: NoteQueue<(&'static str, String)> = NoteQueue::new();

#[cfg(chip = "esp32c6")]
#[path = "zigbee_event.rs"]
mod zigbee_event;

#[cfg(chip = "esp32c6")]
static ZIGBEE_EVENTS: NoteQueue<zigbee_event::Event> = NoteQueue::new();

/// Called on the Zigbee task. Never block on the journal or log to the console.
#[cfg(chip = "esp32c6")]
#[no_mangle]
extern "C" fn crab_zigbee_note(kind: i32, status: i32, detail: i32) {
    ZIGBEE_EVENTS.push_try(zigbee_event::Event {
        kind,
        status,
        detail,
    });
}

/// From any task: a task at the scan priority never waits for the queue (see `NoteQueue`).
pub fn push(source: &'static str, text: String) {
    NOTES.push_any((source, text));
}

/// For the scan, between steps: never waits.
pub fn take() -> Vec<(&'static str, String)> {
    let (mut lines, dropped) = NOTES.take_try();
    if dropped > 0 {
        lines.push(("journal", dropped_text(dropped)));
    }
    #[cfg(chip = "esp32c6")]
    {
        let (events, dropped) = ZIGBEE_EVENTS.take_try();
        lines.extend(
            events
                .into_iter()
                .filter_map(|event| event.text().map(|s| ("zigbee", s))),
        );
        if dropped > 0 {
            lines.push(("zigbee", dropped_text(dropped)));
        }
    }
    lines
}
