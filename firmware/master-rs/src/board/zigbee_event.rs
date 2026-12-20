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
            7 => {
                let phase = match detail {
                    1 => "platform",
                    2 => "on-off-descriptor",
                    3 => "basic-identity",
                    4 => "sensor-descriptors",
                    5 => "register-endpoints",
                    6 => "radio-channels",
                    7 => "start-sdk",
                    8 => "sdk-loop-returned",
                    9 => "request-bdb-init",
                    10 => "create-task",
                    _ => "unknown",
                };
                format!("Startup setup: phase={phase}, status={status}")
            }
            8 if detail & 32 != 0 && detail & 0xcf != 0 => format!("Startup endpoints: thermostat=10, sensor_mask=0x{:x}", detail & 0xcf),
            8 if detail & 32 != 0 => "Startup endpoints: thermostat=10".to_owned(),
            8 if detail & 16 != 0 => format!("Startup endpoints: temperature-only, sensor_mask=0x{:x}", detail & 15),
            8 => format!("Startup endpoints: OnOff=10, sensor_mask=0x{detail:x}"),
            9 => format!("Startup BDB: phase={}, status={status}", match detail {
                0 => "first-start",
                1 => "reboot",
                _ => "unknown",
            }),
            10 => format!("Sensor layout change requires controller restart: requested_mask=0x{detail:x}, status={status}"),
            11 => format!("Startup BDB retry: attempt={detail}/3, previous_status={status}"),
            12 => {
                let action = match status {
                    0 => "opened",
                    1 => "busy (SDK operation or window)",
                    2 => "not ready",
                    3 => "reset pending",
                    _ => "unknown",
                };
                let phase = match detail {
                    0 => "offline",
                    1 => "starting",
                    2 => "ready",
                    3 => "joined",
                    4 => "start failed",
                    5 => "task retry",
                    6 => "resetting",
                    _ => "unknown",
                };
                format!("Join edge: window={action}, phase={phase}")
            }
            13..=16 => {
                let action = match kind {
                    13 => "Join shortcut (SDK already joined, no Steering request)",
                    14 => "Steering request",
                    15 => "Steering cancel request",
                    _ => "Leave SDK status",
                };
                format!("{action}: status={status}, sdk_joined={}, factory_new={}",
                    membership(detail & 1), membership((detail >> 1) & 1))
            }
            21 => format!("Thermostat setpoint accepted: centi_c={detail}"),
            22 => format!("Thermostat mode accepted: mode={detail}"),
            23 => format!("Thermostat setpoint outside bounds: centi_c={detail}"),
            24 => format!("Thermostat invalid mode or encoding: mode={detail}"),
            25 => format!("Thermostat update while offline: attr=0x{detail:04x}"),
            26 => format!("Thermostat invalid setpoint encoding: type=0x{detail:02x}"),
            27 => format!("Thermostat SDK attribute status: attr=0x{detail:04x}, status={status}"),
            28 => format!("Thermostat Raise/Lower accepted: centi_c={detail}"),
            29 => format!("Thermostat Raise/Lower rejected: status={status}, mode={detail}"),
            30 => format!("Thermostat local setpoint update: centi_c={detail}, status={status}"),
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
    fn thermostat_diagnostics_separate_acceptance_range_and_sdk_status() {
        assert_eq!(
            text(21, 0, 6000).as_deref(),
            Some("Thermostat setpoint accepted: centi_c=6000")
        );
        assert_eq!(
            text(23, 258, -11).as_deref(),
            Some("Thermostat setpoint outside bounds: centi_c=-11")
        );
        assert_eq!(
            text(27, 135, 0x12).as_deref(),
            Some("Thermostat SDK attribute status: attr=0x0012, status=135")
        );
    }

    #[test]
    fn join_diagnostics_distinguish_edge_shortcut_and_sync_sdk_failure() {
        assert_eq!(
            text(12, 0, 2).as_deref(),
            Some("Join edge: window=opened, phase=ready")
        );
        assert_eq!(
            text(12, 1, 2).as_deref(),
            Some("Join edge: window=busy (SDK operation or window), phase=ready")
        );
        assert_eq!(text(13, 0, 1).as_deref(), Some("Join shortcut (SDK already joined, no Steering request): status=0, sdk_joined=yes, factory_new=no"));
        assert_eq!(
            text(14, -1, 2).as_deref(),
            Some("Steering request: status=-1, sdk_joined=no, factory_new=yes")
        );
        assert_eq!(
            text(16, 0, 0).as_deref(),
            Some("Leave SDK status: status=0, sdk_joined=no, factory_new=no")
        );
    }

    #[test]
    fn startup_details_report_descriptors_and_bdb_phase() {
        assert_eq!(
            text(7, -1, 5).as_deref(),
            Some("Startup setup: phase=register-endpoints, status=-1")
        );
        assert_eq!(
            text(8, 0, 0).as_deref(),
            Some("Startup endpoints: OnOff=10, sensor_mask=0x0")
        );
        assert_eq!(
            text(8, 0, 5).as_deref(),
            Some("Startup endpoints: OnOff=10, sensor_mask=0x5")
        );
        assert_eq!(
            text(9, -1, 1).as_deref(),
            Some("Startup BDB: phase=reboot, status=-1")
        );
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
