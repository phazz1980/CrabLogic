# Transient4 C6 main adapter: nondeployable linked probe

Isolated staged Rust ESP32-C6 main with real ESP-IDF NOR partition,
NVS and mmap APIs linked to the already tested portable two-extent storage,
lease guard and redundant recovery journal. No production source, default
layout, driver or command is modified. No physical board access was used.

## Safety boundary

Stage script copies firmware/master-rs into .m/t4m/firmware/master-rs,
adds only transient_probe.rs and dependencies, uses existing source
junctions for crates/SDK and exact candidate partition CSV. Staged entry
point calls link_probe; zero-initialized retained TRANSIENT4_LINK_GATE
returns immediately. Even a changed gate only passes opaque function
pointers through black_box, never invokes adapter functions. The staged
entry point retains full board::main symbol via black_box to measure
full existing feature set, but does NOT call it: no ordinary module
execution, console command, network stack startup, write or OTA endpoint
is enabled. It sleeps. This artifact must never be deployed.

No implementation of independent protected atomic anchor or fresh
authenticated runtime authority exists in this probe. Protected trait
requires true provider load/CAS/operation authorization, verified live
journal/boot report and target config. Unavailable denies every operation;
no NVS value, signed metadata supplied by untrusted request, guessed
boot ID or Boolean flag is treated as protected authority. Provider and
actual runtime migration/boot guard integration still require separate
work. No device credentials, secrets, endpoint or provisioning are embedded.

## Actual ESP interfaces

Parts::discover (read-only):
- physical AND configured flash size == 4 MiB, compile target C6 only;
- SHA-256 of exact raw 3072-byte partition table at 0x8000 must match
  validated candidate table
  4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c;
- SDK enumeration covers all 12 partition labels, numeric type/subtype,
  address, size, erase-size, default chip, readonly/encrypted flags, no
  duplicate/extras. Raw table digest also catches flag normalization by
  SDK. The plaintext lab rejects encrypted partition descriptors; does not
  turn off security on production boards.
- active main check uses actual running ota_0 and reads both otadata
  entries through ESP partition read and IDF CRC-valid active selector,
  requiring valid OTA0; does not rely on get_boot_partition fallback.
  Exact main byte count/hash must be proved by authenticated provider
  and independently checked via streaming physical SHA-256.

JournalNor implements recovery_journal::DeviceStorage for isolated
ota_jrn_a/b sectors, exclusively under a private mutex, checked sector
bounds and program granularity, refusal to erase/program active record,
protected current anchor and operation permission verification. Store
performs its existing independent erase/readback, CRC and sector SHA
verification, exact generation/revision/plan transition validation.
Raw NVS mirror is fixed 56-byte CTA1 record (explicit empty/slot,
generation, revision, full-sector SHA256, CRC32); namespace t4anchor
and key anchor in separate ota_anchor partition. NVS load requires
explicit existing valid blob; missing/unprovisioned returns error,
never trusted empty or automatic erase. CAS reopens/readchecks expected,
validates monotonic successor, nvs_set_blob + nvs_commit, closes/reopens
and reads exact next value. The provider remains independently protected
authoritative commit point: protected CAS then NVS mirror. A cut
between those operations creates mismatch and fails closed on reload;
no claim of cross-store atomicity, production recovery reconciliation,
flash physical anti-replay or power-failure-proven NVS. A production
provider needs protected atomic state and reviewed reconciliation.

LeaseAuthority connects portable region/address/length/access/stamp to
lease_guard::Lease::extent and checks live authenticated current
journal/boot, specific extent permission and actual CRC-valid active
main selection on each operation. Private Nor wrappers call real
esp_partition_read/write/erase_range, independently check exact
partition-relative bounds and erase alignment, ensure leased min
offset 4096. ExtentStorage receives separately scoped permanent and
leased NOR. Linked storage_probe uses normal put or authenticated exact
snapshot restore path, streamed payload, commit readback, snapshot
stream, and contiguous XIP range. Mapping opens actual
esp_partition_mmap and owns handle, computes bounded slice SHA then
munmap in Drop. No native module execution; real production lifetime
revocation, XIP MMU/cache isolation and exclusivity are not validated.

Linked header_probe takes trusted provider and signed Plan, requires
current durable journal, live role/health and real selection, exact
image readback, validates InvalidateHeader token, erases only first
4 KiB of ota_1, reads full sector, reacquires fresh authenticated main
observation, independently hashes current main, validates same/new
boot evidence and durable backup, commits Handoff through Store.
This method is not invoked. No stale OTA data reset or whole-OTA
partition erase; protected bootloader/anchor must still prove no
wrong-image boot and safe recovery under real cuts.

No backup exported; real snapshots may embed compiled credential
literals. Authenticated encrypted external backup and separate
device-local secrets/retain preservation required before real testing.

## Reproduce

Run build.ps1 from repo root. Staging and target folders are short and
isolated on D:. C6 nightly target riscv32imac-esp-espidf, default AOT
plus Zigbee-RS, offline, one cargo and CMake job. Staged lockfile recorded
in this directory; production Cargo.lock not changed. Script checks
effective SDK rollback, no validation-skip, 4MiB and candidate table
settings, actual generated partition-table.bin SHA, app size <=2432 KiB,
and retained ELF path symbols. This is compile/link evidence only.

## Actual build measurement (C6)

Fresh isolated full-feature Zigbee-RS + default AOT build succeeded in
10m44s. Removed two unused imports; definitive repeat with pinned
Cargo.lock, --locked --offline, one cargo/CMake job and component manager
disabled completed in 28.99s and produced exactly the same app bytes.
The final build.ps1 verification stages all passed. Remaining compiler
warnings are in the pre-existing staged main/Zigbee source, not adapter.

| Item | Result |
| --- | --- |
| App-only output .m/t4b/master.bin | **2,303,808 bytes** |
| SHA256 | 230a400d1ddf6de75ae368301bea551a5d402a1b9f1ca567a7074f584e562c33 |
| Exact candidate ota_0 slot | 0x260000 = 2,490,368 bytes |
| Remaining main slot headroom | **186,560 bytes (~182.2 KiB)** |
| Earlier measured config/retain main | 2,163,872 bytes |
| Difference vs earlier measured main | +139,936 bytes (different revision/build inputs; not strict attribution solely to adapter) |
| ELF size | 4,880,020 bytes |
| SDK actual partition-table.bin | 3072 bytes, SHA256 4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c |
| SDK bootloader.bin | 23,296 bytes |
| Staged pinned Cargo.lock SHA256 | 1bdf865efca0c9ef28cfe332c024e64d7b5d7a1dfa9b93bb715b39e728947e15 |

The espflash save-image generic partition denominator is NOT the actual
candidate slot. Fit is checked independently against 0x260000. Effective
SDK config independently confirmed rollback enabled, 4MiB physical
profile, candidate table custom path at 0x8000, MD5 enabled, all three
validation-skip flags off and flash encryption off for this lab only.
Esptool image_info C6 reads six segments, app checksum 17 valid and
validation hash
845ef37efa57c0674f66509b1a2f5ae280df760d7bfeacd8d12c0ce621654c1c valid.

ELF nm -C --defined-only confirmed retained actual linked symbols:
- transient_probe::link_probe, ::storage_probe, ::journal_probe,
  ::header_probe, ::mirror_cas, and TRANSIENT4_LINK_GATE in BSS;
- crab_master_rs::board::main (full existing app retained but not called);
- esp_partition_read/write/erase_range/mmap/munmap;
- nvs_open_from_partition, nvs_set_blob, nvs_commit.

These results demonstrate compilable real ESP API paths and app-slot
fit, not runtime safety, hardware flash/power-cut behavior or an enabled
update feature. There is still no actual protected anchor/live proof
provider, transport, USB migration, protected bootloader or physical
runtime exercise. Do not flash the probe image.

## DIO compatibility and encrypted backup sizing (2026-12-29)

After real lab QIO/DIO mismatch erased the authority NVS page, the
isolated full-image probe now forces SDK and saved image DIO, verifies
DIO/Rollback/layout and refreshes the source tree from the actual checkout
on every run. This does not change legacy release configuration. Board
runtime is still not called by staged app and no probe should be flashed.

`build.ps1 -TlsProbe` adds a real IDF TLS **client** link path (private CA,
client certificate+key, common name check, bounded read/write; never
called, no endpoint/secrets). Effective SDK certificate validity-time
checks enabled, public root bundle disabled, client-only. The staged
allocator path now links actual deferred upload mode and canonical
streaming CRBS1 backup via SHA-only sink. No live TLS handshake, cert
provisioning, durable real backup, runtime lease or scheduler integration
proven by this build. Recovery stays compact and signed; only A/B need
confidential backup transfer. TLS client path is appropriate for current
board-initiated authority connection; later integrate pinned trust and
verified time, no skip-common-name, no plaintext backup fallback.

| Probe | BIN bytes | SHA256 |
| --- | ---: | --- |
| DIO full adapter baseline | 2303808 | 2fad88c588d0dd43a636f0e782b829bf538a5776b5d9f321daafe3b12813dea4 |
| DIO full + mTLS client link, initial | 2308432 | b84307098cb2af4bcb65fe96a97361febaba1c5eb0d2e6b50687b30953fb80fb |
| DIO full + mTLS + canonical archive link | 2310160 | d1e9ad4ce5235425b4cb3e45bba9934d1f259c73a7cce25d453c6fdc23190284 |

Final local artifacts `.m/t4b/master-dio-baseline.bin`,
`.m/t4b/master-tls-initial.bin`, `.m/t4b/master-tls-archive.bin`.
Final size is 6352 B larger than DIO baseline, **180208 B** remaining in
0x260000 (2432 KiB) app slot. This is a linked-code size comparison, not
complete production overhead; SDK config and updated adapter differ.
Exact generated partition table SHA `4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c`.
Actual SDK DIO=y, TLS client only, no certificate bundle, HAVE_TIME_DATE=y;
ELF contains `transient_tls_probe::transfer`, gate in BSS,
`esp_tls_conn_new_sync`, `esp_tls_conn_read`, `esp_tls_conn_write`,
`mbedtls_ssl_handshake`, and `ExtentStorage::write_archive`. Image
checksum 0x93 valid and validation hash
`75a7740fa97a332afbd12fbd82c9e1a537d9929ee85ae1fed0840cfbd42bd037` valid.
No hardware writes during full-image measurement. See
[production integration gates](../transient4-integration.md).
