# Recovery4 TCP measurement variants (ESP32-C6)

This is a nondeployable link/size experiment, not a remote update protocol.
Both binaries default to a zero-valued volatile gate, so no network/flash
code executes in the unmodified probe. No credentials, real endpoint or live
hardware are used. The existing recovery4 HTTPS probe, production master
and OTA8/16 builds are unchanged.

Run from repository root on the same Windows ESP-IDF 5.3.3 SDK with the
prepared RISC-V GCC 13.2.0 toolchain:

    & .\specs\modular-master-ota\recovery4-tcp\build.ps1 signed
    & .\specs\modular-master-ota\recovery4-tcp\build.ps1 hash-only

Build directories .m/rt6s and .m/rt6h, jobs=1, temp D:, app BIN/ELF/map and
effective SDK config retained in each. The defaults and probe partition
CSV are copied unchanged from recovery4 C6. CMake does not depend on
esp_http_client or explicitly on esp-tls in these two variants; transitive
Wi-Fi enterprise crypto dependencies may remain. Same chip, flash size,
compiler optimization and IDF release; different source/target paths and
project version metadata are not strict clean-room reproducibility.

The signed path uses Wi-Fi STA, native lwIP sockets with IPv4 address and
receive/send timeout, bounded fixed-format manifest and image, exact length
plus EOF, ECDSA P-256 signature over the manifest, SHA-256 digest of streamed
image, monotonic NVS floor, chip/layout token, only a designated inactive main
partition, OTA begin/write/end and set_boot only after image verification.
It is a link probe; the SDK symbol paths are present but never executed.
The hash-only variant removes just the application signature verification,
public-key provisioning and signature bytes. It is intentionally
unauthenticated, for flash-size measurement only. SHA-256 alone is not sender
authentication, and an attacker could replace both the image and digest.
Do NOT use unsigned network firmware in a product or on a remote board.
The raw signed variant can authenticate an immutable signed image but lacks
channel privacy and transport peer authentication; a production design needs
a threat model, boot policy, key provisioning/rotation, retransmission and
loss recovery, runtime resource limits and a durable transaction journal.
No live network, boot, recovery, power-cut or flash tests ran.

## Temporary-slot concept, not implemented

A permanent factory recovery has a flash cost while it is idle.
An alternative is to reserve only a fixed ota_0 main and ota_1 temporary
app slot. When no OTA transaction is active, storage manager may logically
lease the ota_1 bytes for user modules. There must NEVER be an overlapping
data partition in the partition table, or simultaneous data/app owners.
This requires a storage backend that can safely use and evict a separately
typed app partition, not present in the current production master.
Do not assume the stock OTA APIs or bootloader support app/data repurposing
without verification. Keep NVS, otadata, transaction metadata and any
non-evictable user data independent. A new partition table requires an
initial USB migration/backup and a bootloader that implements the policy.

State progression (persisted duplicate/checksummed journal with transaction ID,
target hashes/lengths and validated backup reference):

1. STORAGE / PREPARE: while old main is executing, enter safe maintenance
   and inhibit application outputs. Check physical flash/partition map and
   actual free space. Evacuate all overlapping module/project state to
   independent verified storage (desktop or another safe area), obtain
   acknowledgement, and reserve ota_1 exclusively. If no verified backup or
   insufficient space, refuse update while leaving old main unchanged.
2. RECOVERY_STAGED: stream authenticated temporary recovery to ota_1,
   independently verify read-back hash/image, then select ota_1 and reboot.
3. RECOVERY_READY: execute recovery self-test and confirm this boot before
   any erase of the old main. If loading recovery fails, fall back to still
   intact old main and restore the old module data. Only the confirmed
   recovery may start writing ota_0.
4. MAIN_WRITING: run from ota_1, stream and verify authenticated new main
   into inactive ota_0. On interruption, keep ota_1 bootable and resume/retry
   the authenticated transaction, never run incomplete main.
5. MAIN_PENDING: select new ota_0 only after read-back/image validation,
   boot into output-inhibited trial mode, verify health and compatibility
   with the saved application and confirm. If trial fails, return to ota_1
   recovery. The old main has been overwritten: this is rescue/retry,
   NOT standard A/B rollback to the old firmware.
6. MAIN_CONFIRMED / RESTORING: independently verify the new main is
   confirmed and the saved modules are recoverable. Restore and validate
   project state. The portion to be restored in ota_1 can be written only
   after the durable handoff is committed, current main is selected and
   valid, and stale ota_1 boot eligibility is securely removed by a proven
   bootloader policy. Restore any ota_1-leased bytes from the verified
   external backup only then. On failure before handoff preserve rescue
   and remain in safe maintenance. After handoff/erasing ota_1, safe
   maintenance must resume module restoration from the backup; rescue is
   no longer available. If main itself subsequently fails, use ROM USB.
7. IDLE: verify storage consistency, record completion, then return
   ota_1 lease to module storage. Do not retain stale boot eligibility or
   load a user-controlled data block as app code.

Power-cut tests are required before and after each durable transition,
including full/down/invalid flash, failed backup/restore, replay, signature
failure, corrupt otadata, long hang with a valid image, and recovery after
partial erase. Stock IDF rollback behavior with a temporarily invalid
ota_1 must be proven, not assumed. Reclaiming the temporary slot necessarily
loses permanent rescue; ROM USB recovery remains the final escape.
A transient design does not create free flash during the update itself:
the slot still needs to fit the recovery image and the backup/restore
mechanism must actually have capacity.

## Measured results (ESP32-C6)

Both builds completed on the original SDK using one job, app-only BIN
validation via esptool and generated partition-table decoder. The measured
SDK configs are byte-identical to each other (56,457 B, SHA-256
2c5382e3512ca1631a12eae3f65a569508bdcfabd999957a37b7f4691c494c7d).
Exact snapshots: sdkconfig.measured.signed and sdkconfig.measured.hash-only.

| Link-size fixture | BIN bytes | KiB | Delta from HTTPS |
|---|---:|---:|---:|
| Previous HTTPS + SHA + P256 | 836,048 | 816.45 | 0 |
| TCP + SHA + P256 | 705,920 | 689.375 | -130,128 |
| TCP + SHA only, unsigned lab fixture | 705,680 | 689.141 | -130,368 |

Removing P256 saves **240 bytes (0.034%)** from signed TCP.
Removing HTTPS/TLS saved 130,128 bytes (127.08 KiB, 15.56% of the HTTPS
probe). Keep image signatures; their cost is negligible in this SDK
configuration because Wi-Fi already links shared cryptography.
A 0xB0000 slot (704 KiB) fits the signed probe with only 14,976 bytes
headroom; a real recovery needs more space (e.g. 0xC0000, 768 KiB, leaves
80,512 bytes) until runtime code and boot recovery are tested.

| Artifact | Signed bytes | Signed SHA-256 |
|---|---:|---|
| BIN | 705,920 | 06e764f16be48b7d93615e3ea5bc528a3ac893fb0284523fc225a8af4405fdb8 |
| ELF | 8,206,968 | 953d87867d9f9245b4353c39bb46f5153111919d83985cd70d6ec91b589cb6e4 |
| MAP | 6,402,427 | 65da096c508cd30ac3bae06b9fcefcbef1258bbbef2ad52805c48cab84ed0b71 |

| Artifact | Hash-only bytes | Hash-only SHA-256 |
|---|---:|---|
| BIN | 705,680 | d4550010fcae3202ee232e4c3dc16847f2675cc58244da0d3b9fdfe97488b28e |
| ELF | 8,204,540 | 3c265e8e88bd5e82a81382e0edc385865ae782e56f3d6d717b77069ae2f48a46 |
| MAP | 6,401,311 | 9cd2bef810f1aeb6a3fea9f38d195f13f8da4786fb1caa57761dd3be56a20d68 |

Both generated partition-table binaries decoded to the same exact region
names/types/subtypes/offsets/sizes/readonly/encrypted info as the fixture
CSV. esptool checksum and validation hash are valid on both APP binaries.
The previous HTTPS image hash is recorded in recovery4/README.md.
Build logs: .m/recovery4-tcp-signed-c6-dot.log and
.m/recovery4-tcp-hash-c6-dot.log. Both emit an unknown-kconfig warning for
ESP_HTTP_CLIENT_ENABLE_HTTPS copied from the comparison defaults: the HTTP
component is absent, so the option is not applicable.

ELF nm --defined-only verifies both variants have esp_wifi_init,
lwip_socket, lwip_connect, lwip_recv, mbedtls_sha256_update, esp_ota_begin,
esp_ota_write, esp_ota_end, esp_ota_set_boot_partition, nvs_set_u64, and
probe_enable. Both do not contain esp_http_client_open, esp_tls_conn_new_sync,
mbedtls_ssl_handshake or mbedtls_x509_crt_parse. Signed only contains
verify_manifest and mbedtls_ecdsa_verify; both absent in hash-only.

IDF archive data (.m/rc6/archives.json, .m/rt6s/archives.json,
.m/rt6h/archives.json) explain the net decrease. Flash attribution:

| Archive | HTTPS | Signed TCP |
|---|---:|---:|
| libc.a | 33,481 | 5,521 |
| libmbedtls.a | 19,512 | 0 |
| libmbedcrypto.a | 87,962 | 71,444 |
| libhttp_parser.a | 12,164 | 0 |
| libesp_http_client.a | 8,397 | 0 |
| libmbedx509.a | 7,975 | 0 |
| liblwip.a | 97,161 | 90,058 |
| libesp-tls.a | 6,192 | 0 |
| libtcp_transport.a | 4,070 | 0 |
| libmain.a | 1,992 | 1,884 |

The ESP timer archive reports a decrease from 76,661 to 59,602 bytes, but
its padding/string attribution is not independently reliable. The P256
removal reduces libmain.a by 244 bytes (1,884 to 1,640), while linked
libmbedcrypto.a remains 71,444 bytes in both raw fixtures. Other library
contributions are basically unchanged. App-only BIN sizes above are the
actual comparison, not sums of attributed archive sizes.

No hardware or network execution was performed; none of the signed or
unsigned probes is a production recovery.


## Persistent device configuration and retain values (required)

The main, temporary recovery and replacement main must hand over the effective
Wi-Fi and MQTT connection configuration entirely inside the MCU, without asking
for passwords again or exporting them to the host. This is a product requirement,
not functionality provided by the size probes above.

Current master sources: `board/net.rs` / `wasm/net.rs` accept Wi-Fi configuration
from generated modules at startup and on input changes; the ESP Wi-Fi driver
uses default NVS. `board/web.rs` separately stores web-supplied network settings
in `crab_web/net`. MQTT's effective broker, client ID, user, password, port,
keep-alive and interface currently reside in the `Mqtt` runtime state
(`board/mqtt.rs`), so recovery cannot depend on the user WASM module being loaded.
`board/retain.rs` persists variables in `crab_mod` in default NVS; codegen keys
are the FNV-1a hash of name and type. Default NVS is presently 24 KiB at 0x9000.

- Define a common versioned persistent configuration record, independent of both
  app slots and reclaimable module storage, with bounded fields, generation,
  integrity check and atomic commit. Keep default NVS and any separate config
  partition unchanged across OTA; initial USB migration must preserve/back up
  NVS and stored credentials. Avoid duplicate unsynchronized sources of truth.
- Before staging recovery, capture and commit the effective device configuration:
  Wi-Fi STA SSID/password, DHCP or static IPv4/gateway/netmask/DNS, relevant AP
  settings, selected interface; MQTT endpoint, port, client ID, user/password,
  transport/TLS trust references and reconnect settings. Preserve the device's
  own authorization identity and trusted update verification keys. Use the same
  settings on recovery startup, then on replacement main startup; if unavailable,
  incompatible or not durably committed, abort before overwriting old main.
- Recovery may initially consume only Wi-Fi for direct TCP. MQTT update support
  is a separate build/size measurement; for that transport it must reconnect
  using the persisted broker configuration and authenticated management topics,
  never replay application publications or use unverified retained commands.
  Store credentials only on-device; never include them in logs, progress,
  manifests or plaintext TCP traffic. Protect secrets according to the device
  security policy, including NVS encryption/key provisioning where applicable.
- Quiesce logic, persist required pending retained values, check real commit
  results (an empty queue alone is insufficient), and refuse OTA on failure.
  Preserve `crab_mod` keys and types; renamed/retyped values require migration
  policy. Replace automatic default-NVS erasure on initialization errors with
  fail-closed recovery. Current `retain.rs` may call `nvs_flash_erase()` on
  NO_FREE_PAGES/NEW_VERSION_FOUND; current normal reboot waits at most 500 ms
  for the queue. Neither is sufficient for an OTA durability guarantee.
- Test reboot into recovery, loss of power during each transition, reconnect
  with stored Wi-Fi and MQTT settings, new main boot with retained values intact,
  DHCP/static config, changed credentials, corrupted/full NVS, failed writes,
  rollback to recovery, and explicit migration of old records. No passwords in
  diagnostics; never silently wipe NVS or fall back to unauthenticated update.
