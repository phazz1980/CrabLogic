# Transient4-v1: candidate 4 MiB partition maps

**Not deployable yet.** Partition table geometry and actual saved app-image
sizes were validated; no board was erased, flashed or booted. The ordinary
production partition maps are unchanged. The separate pure transaction
coordinator and redundant journal are described in `../transient4-coordinator.md`
and `../transient4-journal.md`.

## ESP32-C6 (primary candidate)

Physical flash 4,194,304 bytes. Bootloader and partition table remain in the
reserved area below NVS; same partition-table offset 0x8000 as the existing
layout. Main app keeps the existing C6 factory start and size, but changes
subtype to ota_0. All listed partitions are nonoverlapping, 4 KiB aligned,
app starts 64 KiB aligned. Ends in table below are **exclusive**.

| Partition | Start | End | Size KiB | Purpose |
| --- | ---: | ---: | ---: | --- |
| NVS | 0x9000 | 0xF000 | 24 | Existing default NVS, config and retained variables |
| phy_init | 0xF000 | 0x10000 | 4 | Existing |
| ota_0 | 0x10000 | 0x270000 | 2432 | Main, existing factory geometry |
| ota_1 | 0x270000 | 0x330000 | 768 | Temporary recovery app, conditional module lease |
| otadata | 0x330000 | 0x332000 | 8 | SDK boot metadata |
| ota_jrn_a | 0x332000 | 0x333000 | 4 | Independent journal record A |
| ota_jrn_b | 0x333000 | 0x334000 | 4 | Independent journal record B |
| ota_anchor | 0x334000 | 0x33A000 | 24 | Separate NVS reservation for protected-anchor adapter/metadata |
| crabmod | 0x33A000 | 0x3DF000 | 660 | Permanent module pool |
| zb_storage | 0x3DF000 | 0x3EF000 | 64 | Existing Zigbee storage |
| zb_fct | 0x3EF000 | 0x3F0000 | 4 | Existing Zigbee factory storage |
| coredump | 0x3F0000 | 0x400000 | 64 | Existing coredump |

The 24 KiB `ota_anchor` partition reserves six flash sectors, isolated from
both journal records, existing NVS and app/module partitions. Ordinary NVS
is **not** by itself a proven protected anti-replay anchor. An actual atomic,
monotonic and independently protected anchor provider must be designed and
verified. If its storage requirements exceed this reservation, recalculate
the layout; do not silently reduce the required journal or other state.

### Capacity accounting

| C6 raw module space | KiB | Bytes |
| --- | ---: | ---: |
| Existing legacy crabmod | 1468 | 1,503,232 |
| New permanent crabmod | 660 | 675,840 |
| Conditional idle ota_1 lease | 768 | 786,432 |
| Combined idle pool, **only after safe lease integration** | 1428 | 1,462,272 |
| Incremental permanent overhead | 40 | 40,960 |

The 40 KiB consists of otadata 8 + two journal sectors 8 + anchor reservation
24. Relative to legacy the main size, NVS, RF/Zigbee/coredump reservations
are unchanged. During an update only the 660 KiB permanent module pool is
available on-device; evacuated state must fit independent external backup.
These are raw partition capacities, not guaranteed maximum project payloads.
Storage metadata, erase alignment, staging/rollback copies and allocation
fragmentation reduce actual usable capacity. An individual XIP AOT image
must occupy one contiguous physical extent, not span the disjoint pools.
Do not add an overlapping data alias partition for ota_1.

### Measured app images (saved actual bytes)

| Artifact | Size bytes | Spare in intended slot | SHA-256 |
| --- | ---: | ---: | --- |
| `dist/scan-audit/esp32c6-2511.bin` | 2,152,896 | 337,472 | d02fb1b38cb3b609ef884aeb86a10a8d5041b84e1ec7eecea3d2fafb0dfb6e33 |
| `.m/c6r/full.bin` | 2,153,344 | 337,024 | 26b2a75bfab2bb4e2134d3c2f8a879f1c89c87edf2bfe900f8bf48df47744f39 |
| `.m/recovery-config-c6.bin` | **2,163,872** | **326,496** | 12a40df2697b77426d26b70be6773df9ac46cc1092846240e20376a051b3a1c3 |
| `.m/rt6s/crab_recovery4_tcp_probe.bin` (signed TCP size probe only) | 705,920 | 80,512 | 06e764f16be48b7d93615e3ea5bc528a3ac893fb0284523fc225a8af4405fdb8 |

The latest main (includes config/retain handoff work) occupies 86.89% of the
2,490,368-byte slot; 326,496 bytes remain (~319 KiB). It was built under
the existing production layout and measured here; this is **not** proof
it can boot under the candidate table. The signed TCP recovery is still a
nondeployable probe, with 80,512 bytes (~78.6 KiB) remaining for integration.
Final app size, runtime heap and watchdog behavior must again be measured
with a real authenticated receiver and new partition/boot configuration.

## Required storage and bootloader work (proposed interface)

### Device module storage adapter

Use one allocation abstraction over two physical regions with explicit
region IDs and relative offsets. Standard `crabmod` lookup still returns
only the permanent pool. A second backend may use the **one real app
partition** ota_1 as a lease; never register a second overlapping partition.
Bounds/erase alignment checked per region. Do not assume ESP-IDF permits
ordinary storage erase/write/mmap on an app partition, especially with
secure boot, flash encryption, anti-rollback or XIP. Test actual APIs and
encryption/cache/map invariants on each target before enabling the lease.

Proposed conceptual operations:

- `reserve_recovery(tx, proof_of_durable_backup)`: under exclusive storage/
  update lock, stop user execution and prevent new module allocation; flush
  retained values/config, unmap all XIP handles for leased region; verify
  the exact externally durable module/metadata snapshot. Transfer
  exclusive ownership Storage -> Recovery only at the legal journal phase.
- `open_module_extent(region, offset, length, mode)`: allowed for ota_1 only
  if durable boot guard forbids booting it and phase is idle/terminal with
  Storage ownership. Validate extents against real partition, enforce
  no overlap, reject stale leases/handles on transaction generation change.
  Never expose a raw unvalidated app-address operation to application code.
- `grant_restore(tx, proof_of_confirmed_main_and_boot_handoff)`: reserve
  restore-exclusive role; restore exact data from durable independent
  backup and verify actual flash/metadata, keeping outputs and module
  execution inhibited until final durable journal CAS.
- `release_restore(tx, verified_snapshot)`: atomically return verified
  module storage role to the allocator on Complete/Aborted. On interruption
  before final CAS resume from trusted external backup; never mount partly
  restored metadata. Keep outside data and NVS untouched.

No actual `crabmod` lease software, unsafe direct flash API, or app-partition
XIP support has been implemented/proven by this layout work.

### Bootloader guard

Stock ESP-IDF OTA fallback behavior cannot be assumed safe when ota_1 holds
arbitrary user module bytes (possibly containing a valid ESP image). A
production bootloader must never scan or jump into ota_1 when it is leased
as data, even when ota_0 header, otadata or journal is invalid. No generic
factory fallback aliases, stale configured boot partition, or automatic
rollback to data are allowed.

Proposed guard: independently protected atomic state bound to the committed
journal generation/revision/sector digest (same atomic anchor transition
or validated against it): expected verified image identity for each
eligible app, allowed slots, selected trial slot, durable confirmation,
and explicit no-boot-data status. Backend and bootloader must agree;
if guard/anchor/phase unreadable or inconsistent, fail closed to a proven
local ROM/USB service/recovery route rather than attempting an arbitrary
app. A mutable separate flag with no atomic relation to journal is not
sufficient. The existing generic anchor may be extended in platform
implementation to store this compact guard or refer to a verified anchored
record; neither current Rust model nor stock bootloader implements it.

| Durable phase | Boot decision requirement |
| --- | --- |
| Prepared / BackupDurable / RecoveryOwned | Old main only; ota_1 data or incompletely written recovery never boots |
| RecoveryStaged | Explicitly selected, signed and read-back validated recovery trial; old main intact as fallback |
| RecoveryReady / MainWriting / MainStaged | Confirmed recovery remains selected and eligible; do not boot incomplete main |
| MainTrial | Verified new main trial only, fallback to authenticated recovery if health/watchdog fails |
| MainConfirmed | Healthy selected main, keep recovery eligible until durable boot guard handoff |
| Handoff / Restoring / Complete | ota_1 permanently ineligible until next authenticated transaction reserves/revalidates recovery |
| AbortHandoff / AbortRestoring / Aborted | Only verified intact old main eligible; no boot from restored data |

When new main overwrites ota_0, old-main A/B rollback no longer exists.
Trial failure is rescue/retry from ota_1. After durable handoff and
reclaiming ota_1, no resident recovery remains; later main failure requires
ROM/USB. Prove these cases with malicious valid app image stored as module,
stale/corrupt otadata, corrupt guard, trial hangs/watchdog, cuts during
each flash/boot/journal action and cold boots before enabling any remote
update. This candidate table alone cannot enforce the guard.

## Migration consequences

Legacy C6 `crabmod` occupies 0x270000..0x3DF000; this candidate splits that
physical range into ota_1, otadata, journals, anchor and smaller permanent
pool. Existing project extents may reside anywhere in that range and
must not be treated as automatically preserved simply because the resized
permanent partition overlaps part of it.

Initial install must be an explicit, locally authorized USB migration with
verified full module/project + metadata backup and independent NVS/Zigbee
backup where policy permits. Do not export effective device credentials
or retain data as part of normal OTA backup. Preserve device NVS
0x9000/0x6000 and Zigbee/coredump offsets and contents; never use full-chip
erase as shortcut, and never rely on same offsets as proof a flashing tool
will not erase them. Verify exact physical 4 MiB, partition table, protected
anchor provisioning, bootloader and default selected main; restore module
snapshot via validated storage allocator before normal operation. Existing
projects using >1428 KiB raw-equivalent capacity may need migration space
reduction; until conditional lease is implemented capacity is only 660 KiB.
There is no remote repartitioning path in this task.

## ESP32-C3 exploratory second candidate

C3 has no dedicated Zigbee regions. Its existing 2 MiB main stays at
0x10000..0x210000. ota_1 0x210000..0x2D0000 (768 KiB), otadata
0x2D0000/8 KiB, journals 0x2D2000 + 0x2D3000/4 KiB each, anchor
0x2D4000/24 KiB, crabmod 0x2DA000..0x3F0000 (1112 KiB). NVS/phy/coredump
unchanged. Idle conditional 1880 KiB vs legacy 1920 KiB, permanent overhead
same 40 KiB. Existing `.m/baseline/esp32c3-release.bin` measured 1,721,600 B
with 375,552 B slot spare (SHA256 ec3f8db02466815dd8584d7ca199d2286ba70bb59824d04e94b1b6a341b32b13).
Prior C3 HTTPS recovery measurement `.m/rc3/crab_recovery4_probe.bin` is
779,696 B, only 6,736 B spare (SHA256 da435d632d731df0f1f2bbfe28a4c0b10467461e6316c6c08e5c800e43a3e010).
No measured signed TCP C3 build or deployable recovery yet; do not assume the
C6 result represents C3. C3 layout geometry only is verified.

## Reproducible verification

From repo root, using local bit-exact ESP-IDF 5.3.3 SDK generator, no build
or flash command. Environment TEMP/TMP point to D: and no tracked .bin:

    $env:TEMP='X:\workspace\target\tmp'
    $env:TMP=$env:TEMP
    $env:PYTHONDONTWRITEBYTECODE='1'
    $python='.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts/python.exe'
    $idf='.embuild/espressif/esp-idf/v5.3.3/components/partition_table/gen_esp32part.py'
    & $python specs/modular-master-ota/transient4-layout/verify.py --idf $idf --chip esp32c6 --main dist/scan-audit/esp32c6-2511.bin --main .m/c6r/full.bin --main .m/recovery-config-c6.bin --recovery .m/rt6s/crab_recovery4_tcp_probe.bin
    & $python specs/modular-master-ota/transient4-layout/verify.py --idf $idf --chip esp32c3 --main .m/baseline/esp32c3-release.bin --recovery .m/rc3/crab_recovery4_probe.bin
    & $python specs/modular-master-ota/transient4-layout/test_verify.py

Results:
- C6 SDK CLI 12 partitions, binary 3072 B, SHA256
  4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c.
- C3 SDK CLI 10 partitions, binary 3072 B, SHA256
  c7cec937316512ec746729e5f2b810beb2d18792b298f1bf110f566963918f6d.
- Both generated binaries decode through official SDK CLI and module; exact
  re-encoded bytes equal original, all decoded fields name/numeric type/
  subtype/offset/size/encrypted/readonly match source. MD5 verification
  remains enabled. Independent arithmetic compares original firmware
  partition CSVs and validates no overlap/gap, 4 MiB bound, 4 KiB/64 KiB
  alignment, all required fixed offsets/sizes, region accounting.
- Three negative unittest groups (ten malformed layouts): overlap,
  duplicate, misalignment, changed NVS/Zigbee/coredump, ota_1 as data,
  wrong journal subtype and unexpected flags all rejected.

No real partition table installed, no boot/lease/restore, no network,
no physical flash/power-cut or secure anchor/bootloader validation.
