# Device-local recovery configuration and retained-value handoff (foundation)

This is the first persistence checkpoint for a future transient4-v1 two-stage
update, not an enabled update transport or a claim of power-cut validation.

## Shared local NVS

The current default NVS partition (label nvs, existing 0x9000 / 24 KiB)
contains namespace crab_recovery, key config. This is intentionally separate
from crab_mod retained variables, Wi-Fi driver data, netcmd and other existing
namespaces. A future fixed transient partition table must preserve this
partition and its data through both app writes, or refuse migration. No
credential export, web command, MQTT command, or new public API exists.

Rust codec: firmware/master-rs/src/recovery_config.rs; board adapter:
firmware/master-rs/src/board/recovery_config.rs. Portable C reader:
shared_config.h / shared_config.c. The latter is not linked into the previous
size probes (which remain disabled, measured fixtures); a future temporary
recovery can use crab_config_load() on the same default NVS partition.

Snapshot completed module-requested Wi-Fi and MQTT settings at a quiescent
scan boundary, not per cycle. The capture uses the same Wi-Fi truncation
and static-IP parsing rules as the existing worker, including DHCP fallback;
it retains station and AP credentials even if the radio is currently off
and records the mode/lease separately. MQTT uses the same trimmed broker
and default client ID interpretation as the worker, including user/password,
port, keepalive, transport selector and maximum subscription slots. It does
not export live publications, passwords, subscriptions, Sparkplug session
state, or project code. Effective means the completed settings the workers
interpret, not evidence that the hardware is connected to that network.
No automatic activation of saved settings happens in the normal master;
old projects remain authoritative. If a project has no completed settings,
a previous validated snapshot is preserved, rather than overwritten with
empty fields. A future recovery must independently validate compatibility
and availability of the saved network before handoff; old values are not
a grant to connect or authorize updates.

## CRC1 v1 format

All integers little-endian. Maximum blob 512 bytes, no secrets in logs;
CRC detects corruption, not an authenticity signature. NVS may contain
plaintext sensitive device credentials; device-level flash protection and
authorization are independent requirements.

| Byte offset | Field |
|---:|---|
| 0..3 | ASCII CRC1 |
| 4..5 | version = 1 (u16) |
| 6..7 | total blob length (u16), including CRC |
| 8 | bit0 Wi-Fi complete, bit1 MQTT complete; other bits zero |
| 9 | Wi-Fi requested mode 0..3 |
| 10 | static IPv4 prefix 0..32 (255 DHCP) |
| 11 | MQTT network 0 Wi-Fi / 1 Ethernet |
| 12 | MQTT slot count (1..16 when complete) |
| 13 | reserved zero |
| 14..15 | MQTT port, nonzero when complete |
| 16..19 | MQTT keepalive seconds (u32) |
| 20..23 | IPv4 address octets |
| 24..27 | Gateway octets |
| 28.. | Eight u8 length-prefixed UTF-8 fields: SSID max32, Wi-Fi password max64, AP SSID max32, AP password max64, broker max64, client ID max64, user max64, MQTT password max64 |
| last 4 | IEEE CRC32 over all preceding bytes |

Both decoders reject unknown versions, lengths, CRC mismatch, NUL, invalid
UTF-8, invalid flags and bounds, trailing bytes, and invalid MQTT/radio enum
values. C reader uses NVS read-only and never erases any partition when
initialization/open/read fails. Rust writer commits one bounded blob and
reopens/reads it back byte-for-byte before success; it commits even when
the cached bytes match a previous unconfirmed write. Corrupt old data is
not overwritten silently. This is an NVS API-level commit/readback check;
power-cut atomicity, flash-full scenarios and actual hardware recovery remain
to be tested. The firmware does not call nvs_flash_erase when init fails;
EspDefaultNvsPartition::take_with(false) avoids esp-idf-svc's default
auto-erase of every namespace on NVS full/unknown version. This is deliberate.

## Handoff rules

Ordinary restart retains best-effort behavior. It attempts local config
snapshot, unloads modules to safe output states, gives retain queue up to
500 ms to drain, and restarts even if a generic "not confirmed in NVS"
diagnostic was logged. It is not blocked forever by sticky admission error.

A future OTA coordinator must first quiesce all user writes, maintain safe
outputs, and call the internal board recovery_config::prepare() before
selecting any temporary boot slot. This requires confirmed retain drain
(up to two seconds), then confirmed config commit/readback. Failure refuses
handoff without a new boot selection. The function is intentionally not
exposed to remote commands in this checkpoint.

A retained write is removed from the bounded queue only on confirmed
nvs_set/commit/readback. Failures stay queued, worker waits 100 ms before
retry; diagnostics aggregated once per second. A newer generation cannot
be removed by completion of an older job. An unresolved queue or timeout
cannot be treated as success. A full table, inability to open NVS for a write,
or failed synchronous fallback sets sticky LOST for that boot (old generated
modules may ignore a rejected write, so there is no reliable record of the
discarded value). A confirmed asynchronous retry does not set LOST. LOST
conservatively refuses OTA until a normal restart, even if a later
untracked rejected value may have been rewritten. Existing crank-through
ordinary scans do not wait for the worker. Future per-key reconciliation
would require tracking rejected generations and isn't assumed here.

## Checks

The synthetic, non-secret common golden fixture is
firmware/master-rs/src/recovery_config_golden.fixture. Rust and C use the
same exact bytes; all truncated prefixes and every single-byte corruption
are rejected. Rust tests also check invalid bounds/NUL and actual portable
retain queue commit failure, newer generation, full-table/text retry.

From root, Windows desktop:
    cargo +stable test --manifest-path firmware/master-rs/Cargo.toml --target x86_64-pc-windows-msvc --offline --locked --lib

MSVC x64 Developer Command Prompt (same repo root):
    cl /nologo /std:c11 /W4 /WX /TC /Fo.m\ /Fe.m\shared_config_test.exe specs/modular-master-ota/recovery4-tcp/shared_config.c specs/modular-master-ota/recovery4-tcp/shared_config_test.c
    .m\shared_config_test.exe firmware/master-rs/src/recovery_config_golden.fixture

C ESP_PLATFORM reader also compiled to an object using the actual ESP-IDF
5.3.3/RISC-V C6 include flags from the signed TCP probe's compile_commands.json.
No MCU was flashed; no real NVS calls/connectivity/power cut were exercised.
Actual compile checkpoint:
- Portable Rust master library: 158 tests passed, including CRC1 and actual
  retained queue; C golden also passed with intentionally invalid fields
  carrying a recomputed valid CRC.
- C6 full main with zigbee-rs, offline/locked release, RISC-V target and one
  build job: successful (7m27s), app-only BIN 2,163,872 B, legacy-size
  main slot 0x260000 has 326,496 B headroom.
- BIN SHA-256 12a40df2697b77426d26b70be6773df9ac46cc1092846240e20376a051b3a1c3
  (local .m/recovery-config-c6.bin); ELF SHA-256
  f2063204e105158b0d28abfe74ce05c3b3c67907d55945307c97392eeb3202c9.
  esptool app checksum/validation hash valid. Previous measured full C6
  2,153,344 B, a difference of 10,528 B; not a controlled isolated code-size
  comparison because revision/build context also changed.
- Logs: .m/recovery-config-host-dot-final.log and
  .m/recovery-config-c6-dot.log. Unused strict prepare warning is expected:
  deliberately no production OTA call site. Existing Zigbee/flash warnings
  unrelated. No hardware flashed.
