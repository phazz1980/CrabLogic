# ESP32-C6 Zigbee sensor probe — offline example

Do not upload this example to a working controller. Its ADC and GPIO inputs are deliberately simple synthetic sources for simulation; the ADC counts are not actual temperature readings.

Host tests show the four commands reach distinct slots from the real WASM generator. The opt-in C6 firmware registers endpoint 10 as before and advertises temperature on 11–12 and IAS Contact on 13–14. Temperature uses ZCL cluster 0x0402 and IAS Zone uses 0x0500/contact type 0x0015; the CL schema Boolean is not advertised as a generic Zigbee binary input.

Build the experimental master with CRAB_ZIGBEE_SENSOR_PROBE=1, an isolated CARGO_TARGET_DIR and an activated ESP-IDF v5.3.3/Zigbee SDK 1.6.9 environment, then check that its capabilities include zbsensorprobe1. Use a fresh target when changing the experimental environment flag; the CMake dependency does not necessarily reconfigure on a Cargo incremental build. Do not ship the probe firmware or expose these four slots as production functionality before hardware validation.

## Separate lab verification, not performed yet

Use a spare, explicitly authorized test board and keep the existing installation intact. Verify the actual Midi pair/profile discovery, current reading and updates for both endpoints of each profile, different values on every endpoint, no cross-talk (including with On/Off 10), and behavior after restart. In particular, verify enrollment of both IAS Zone endpoints, each CIE/ZoneID state surviving reboot, and open **and** close delivery. The standard's availability and the presence of supported commercial sensors in the Yandex catalog do not establish compatibility with this device.

If a hub only discovers endpoint 10, or only exposes one sensor of a given profile, the experiment has not validated that layout. Do not change Endpoint 10's known working identity or spoof an existing product's model to get a positive result.

## Host regression commands

From the repository root, run the Rust regression:
    cargo test --locked -p crab-sim --test wasm_emit zigbee_sensor_probe

From firmware/master-rs/components/crab_zigbee, compile
sensor_probe.c and test/test_sensor_probe.c together with an ISO C11 compiler
and include path test/sensor_mock. Running the resulting executable exercises
the real C bridge against a mocked Zigbee SDK, not a physical coordinator.
