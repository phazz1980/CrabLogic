//! Diagnostic-only records from the Zigbee SDK callback. No network identifiers are recorded.

pub(super) struct Event {
    pub kind: i32,
    pub status: i32,
    pub detail: i32,
}

impl Event {
    pub(super) fn text(self) -> Option<String> {
        let Self {
            kind,
            status,
            detail,
        } = self;
        let membership = |detail| match detail {
            0 => "no",
            1 => "yes",
            _ => "unknown",
        };
        Some(match kind {
            1 => format!(
                "Startup: status={status}, stored_network={}",
                membership(detail)
            ),
            2 => format!("Steering: status={status}, joined={}", membership(detail)),
            3 if status == 0 => {
                // ESP Zigbee SDK 1.6.x: RESET=0, REJOIN=1. Neither encodes who requested it.
                let description = match detail {
                    0 => "without rejoin".to_owned(),
                    1 => "with rejoin".to_owned(),
                    -1 => "not reported".to_owned(),
                    n => format!("unknown ({n})"),
                };
                format!("Leave: status={status}, type={description}")
            }
            3 => format!("Leave: status={status}, type=not reported"),
            4 => format!(
                "Steering cancelled: status={status}, joined={}",
                membership(detail)
            ),
            5 => format!("OnOff callback: value={detail}"),
            6 => format!("Set from logic: value={detail}, status={status}"),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Event;

    fn text(kind: i32, status: i32, detail: i32) -> Option<String> {
        Event {
            kind,
            status,
            detail,
        }
        .text()
    }

    #[test]
    fn on_off_capture_distinguishes_radio_callback_from_logic_write() {
        assert_eq!(text(5, 0, 1).as_deref(), Some("OnOff callback: value=1"));
        assert_eq!(
            text(6, 0, 0).as_deref(),
            Some("Set from logic: value=0, status=0")
        );
    }

    #[test]
    fn successful_leave_is_not_reported_as_failure_or_rejection() {
        assert_eq!(
            text(3, 0, 0).as_deref(),
            Some("Leave: status=0, type=without rejoin")
        );
        assert_eq!(
            text(3, 0, 1).as_deref(),
            Some("Leave: status=0, type=with rejoin")
        );
        assert_eq!(
            text(3, 0, -1).as_deref(),
            Some("Leave: status=0, type=not reported")
        );
        assert_eq!(
            text(3, 0, 7).as_deref(),
            Some("Leave: status=0, type=unknown (7)")
        );
        assert_eq!(
            text(3, 259, 1).as_deref(),
            Some("Leave: status=259, type=not reported")
        );
    }

    #[test]
    fn steering_reports_status_and_membership_separately() {
        assert_eq!(
            text(2, 0, 1).as_deref(),
            Some("Steering: status=0, joined=yes")
        );
        assert_eq!(
            text(2, -1, 0).as_deref(),
            Some("Steering: status=-1, joined=no")
        );
        assert_eq!(
            text(4, 259, 1).as_deref(),
            Some("Steering cancelled: status=259, joined=yes")
        );
    }

    #[test]
    fn startup_distinguishes_restoring_a_network_and_ignores_unknown_kinds() {
        assert_eq!(
            text(1, 0, 1).as_deref(),
            Some("Startup: status=0, stored_network=yes")
        );
        assert_eq!(
            text(1, 0, 0).as_deref(),
            Some("Startup: status=0, stored_network=no")
        );
        assert_eq!(
            text(1, -1, -1).as_deref(),
            Some("Startup: status=-1, stored_network=unknown")
        );
        assert_eq!(text(99, 0, 0), None);
    }
}
