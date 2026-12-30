# Transient4 first-sector guard: local SDK source audit and pure model

**Scope:** additional defence for verified plaintext lab builds, not a
production bootloader guard, not a proposal to disable flash encryption,
not an ESP safety proof. No partition table or device firmware was changed,
no physical flash/test/boot was run. Existing protected journal/anchor
and explicit stronger boot policy remain necessary.

## What IDF 5.3.3 actually does

Inspected the locally installed .embuild/espressif/esp-idf/v5.3.3
sources; paths below relative to components/ and line numbers in that
exact SDK. No assumption based merely on OTA API names.

| Source | Relevant behavior |
| --- | --- |
| bootloader_support/src/bootloader_utility.c: 123-235 | Partition table verified and app slots obtained from exact declared partition positions. Index maps to factory/test/OTA entry, not arbitrary flash address. |
| same: 322-412 | Reads otadata; unreadable -> INVALID_INDEX; with rollback enabled pending-verify records converted to aborted, NEW selected becomes PENDING_VERIFY. With no valid initial selection and no factory, starts at OTA0 or tries all partition entries. |
| same: 416-429, 481-531 | try_load_partition calls bootloader_load_image(partition,..). If selected fails, iterates backward and forward across known **app partitions**, then test app. It can try OTA1 even if otadata says invalid/aborted; state is not a permanent ban. No search for valid headers at interior flash offsets in these paths. With no valid app resets, not guaranteed automatic ROM/USB service mode. |
| bootloader_support/src/esp_image_format.c: 105-151, 317-335, 485-507 | For normal verified load, process_image_header sets start_addr=part->offset and reads esp_image_header_t there before parsing any segments. verify_image_header rejects magic other than ESP_IMAGE_HEADER_MAGIC=0xE9 (defined in bootloader_support/include/esp_app_format.h: 76). Segments only processed after header check. |
| same: 257-289; bootloader/subproject/main/bootloader_start.c: 41-57 | CONFIG_BOOTLOADER_SKIP_VALIDATE_ALWAYS, ...ON_POWER_ON, ...IN_DEEP_SLEEP can select no-validate paths; deep sleep can use RTC-retained partition before normal table selection. **All three must be disabled and actual flashed bootloader/config proven for the simplified guard.** |
| bootloader_support/bootloader_flash/src/bootloader_flash.c: 95-102, 361-380 | Bootloader header read passes allow_decrypt=true; raw erased encrypted flash bytes are not a guarantee of logical erased plaintext. Simplified model refuses encrypted flash. Keep product encryption/secure-boot policy; encrypted variant requires independently proven encrypted invalidation and stronger guard. |
| bootloader_support/src/bootloader_common_loader.c: 39-56 | Valid otadata selection requires CRC and non-invalid/aborted state. A reported default boot slot may not represent a valid active record. |
| app_update/esp_ota_ops.c: 442-530, 560-587, 794-843, 889-920 | esp_ota_set_boot_partition verifies image, then rewrites selection; new selection state NEW if rollback config enabled, UNDEFINED otherwise. Re-selecting already confirmed main can reset it to trial. esp_ota_get_boot_partition may return default first OTA0 even when both records invalid. esp_ota_mark_app_valid_cancel_rollback marks active otadata, hence independently verify actual running and active selected slot coincide. State query alone may find a non-active record. Verify real CRC-valid active OTA0 state VALID and current authenticated boot before and after erase, not just convenience API result. |
| same: 923-966 | esp_ota_erase_last_boot_app_partition erases **whole** previous app and inactive otadata. Do not call it on storage-leased OTA1 (or use whole-app erase for header invalidation). |
| esp_partition/partition_target.c: 26-145 | Partition read/write/erase check relative bounds and erase sector alignment. Backend must also reject arithmetic overflow and enforce guard range itself; ordinary SDK bounds allow writing first app sector. |
| same: 155-179 | Partition mmap aligns physical start down to MMU page and adjusts returned pointer. A request at 0x271000 can map a larger read-only page beginning at 0x270000. Guard bytes must never be exposed as writable; checked logical slices and existing WAMR memory isolation need separate audit. |

Local source SHA256 for reproducibility:
- bootloader_utility.c: f6a2fe4bfdad0a2781a0c0f32693484cd989ecb88a303be1745f0c72498d7bbd
- esp_image_format.c: bcf8b641ee191db43455fb9e348c0ddd3657a714dbdf74277fd1b51c66a7e01e
- bootloader_common_loader.c: c9637ea21936502736f013c1805b73c19809b9189d2af1ba638840a0882d0bbf
- bootloader_flash.c: f9b4f57f19c8c63e3c4af4cc4c19265ab893bec93669c71122570c72a2dede8c
- bootloader_start.c: a21a2504e6b1b83dc3134f8f6c72e0afc9d46b2a816f9f4ed55134dbde425e2d
- esp_ota_ops.c: bff17a52e5d09469c930f23ba87c257fba15f345be28e17224e4d8787e822710
- partition_target.c: adaf95b4a883a258eb3d71704dd4ac263ef2cec62e787caba46aedf2bf93b8ac

The saved signed TCP size-probe sdkconfig .m/rt6s/sdkconfig has all skip
flags off, rollback off, secure boot off, flash encryption off and MMU page
size 0x10000. It is not a production app/bootloader or proof of its eventual
configuration. A plaintext normal-verify stock loader reading an all-FF
header sector at OTA1 base rejects 0xFF magic before it can consider any
later module bytes, even if a later sector contains a byte-perfect valid
ESP app. That is a useful **defence in depth**, not a complete boot policy.

## Exact capacity

No partition table change required. First erase sector of ota_1 is always
excluded from the module allocator, including metadata/project/defrag/garbage
collection, erase ranges, and AOT areas. It can be written only by signed
recovery staging after lease has been exclusively revoked. When returning
to storage it must be completely erased and verified.

| | C6 | C3 geometry-only |
| --- | ---: | ---: |
| ota_1 partition | 768 KiB | 768 KiB |
| Header excluded | 4 KiB | 4 KiB |
| Conditional lease usable raw extent | 764 KiB (782336 B) | 764 KiB |
| Permanent modules | 660 KiB | 1112 KiB |
| Combined conditional idle pool | **1424 KiB (1458176 B)** | **1876 KiB (1921024 B)** |
| Permanent overhead vs legacy | **44 KiB (45056 B)** | 44 KiB |
| Header physical range | 0x270000..0x271000 | 0x210000..0x211000 |
| Lease physical range | 0x271000..0x330000 | 0x211000..0x2D0000 |

All ends exclusive. This is raw capacity before module headers, erase
alignment, staging and fragmentation; it is conditional on actual adapter
and boot policy proof. Earlier geometry-only 1428/1880 KiB counted the
whole OTA1 region; subtract 4 KiB when using this guard. The partition
table itself stays unchanged and recovery staging still has all 768 KiB.

## Guard handoff sequence and model

crab-update/src/lease_guard.rs is a pure model only. Trust boundary:
Target and MainObservation are supplied by a trusted device backend,
fresh authenticated challenge bound to board/transaction/revision,
exclusive storage/update lock, verified actual bootloader/config/geometry,
not remote bools or arbitrary host request. The model supports only known
C6/C3 candidate layout, plaintext flash, all three skip flags disabled,
verified actual table and bootloader.

1. Existing coordinator must first durably reach MainConfirmed;
   current authenticated running slot A (main), CRC-valid *active* selected
   slot A, OTA state Valid, exact signed image identity, health, signed
   sequence/epoch already durably recorded, backup still independently
   verified, and outputs inhibited. Before irreversible MainWriting,
   an abort can likewise use original trusted main identity/sequence/epoch
   and fresh authenticated boot proof.
2. InvalidateHeader::authorize gives only exact 4096-byte first-sector
   erase range. No module access authorized in this phase. Backend must
   hold lock and recheck actual running/selected/app state, not call
   whole-partition erase or reselect already confirmed main. No OTA1
   mapping/driver handles may remain active from old lease.
3. Erase that one sector via verified device primitive. Read back complete
   sector as bootloader-visible plaintext; every byte must be 0xff.
   finish rechecks fresh same/newer current boot, exact transaction/
   revision and same verified health/active selection/sequence/epoch/
   durable backup. Partial erase, read failure or ambiguous current state
   produce no Handoff proof, no lease. A cut before handoff CAS can retry
   after fresh main authentication while the data pool remains untouched.
   If erase succeeded, old rescue is gone even before CAS; this is acceptable
   only after healthy durable main; if main then fails require ROM/USB.
4. Commit Handoff via protected journal CAS; then commit Restoring role
   before any module restore. Lease::open requires durable Restoring/
   Complete/AbortRestoring/Aborted, verified target, fresh authenticated
   current main and still-erased header. Restore requires backup proof and
   outputs inhibited; ordinary storage after Complete/Aborted may not keep
   external backup permanently. No mount privilege during Handoff itself.
5. Lease::extent checks exact transaction/revision/phase and current
   boot ID (revoke stale handles after reboot or phase change), region ID,
   offset+length overflow, bounds, nonzero length and operation type.
   All leased offsets must start >=4096, erases sector aligned, any
   single extent must fit one physical region. XIP map only in completed
   storage owner, 16-byte aligned actual payload start (existing CRBM
   header 256 is multiple of 16). Restore output/logic remains disabled
   until exact verified final snapshot CAS.

Coordinator resume correction in recovery.rs: MainWriteIntent and
HandoffDurable now require explicitly confirmed expected running and
selected roles (B/B recovery or A/A main), matching image identity,
exact transaction revision and authenticated live boot. In same phase a
legitimate reboot may cause monotonic boot ID to increase; accept nonzero
ID >= current journal boot ID and persist it (reject older). Equal ID
means same still-live boot under **fresh authentication**, not a cached
report; backend must prove freshness. Previous equality-only rule
deadlocked after a power cut in RecoveryReady or MainConfirmed. Actual
transition into a different slot still requires a strictly newer boot ID.
No boot ID freshness protocol is implemented here.

## Remaining production limitations / tests

- A header-invalid data lease protects the normal verified stock loader
  from interpreting later arbitrary data as an app **while header invariant
  holds**. It does NOT prove that stock bootloader obeys the durable
  transaction phase, avoids a still-valid stale recovery, keeps main
  output-inhibited during corrupted otadata/power-cut behavior, or refuses
  a complete but unconfirmed replacement main. A stronger protected boot
  guard/custom bootloader is required for strict no-wrong-image execution
  and independent durable anchor anti-replay. Neither slot metadata nor
  first-sector invalidation replaces that contract.
- During recovery staging OTA1 header is intentionally valid before final
  handoff; stock fallback may select it irrespective of journal.
  Main/recovery both need strict on-boot journal/role/output checks;
  custom guard still needed if even early app execution is unacceptable.
  On corrupt/unreadable otadata/guard or no bootable slots require proven
  independent local ROM/USB repair path, not assume stock automatic escape.
- Plaintext-only guard is not a reason to weaken encrypted production
  profile. Flash encryption/secure boot/anti-rollback deserve separate
  measured authenticated invalidation and fallback review. Real target
  must prove secure epoch compatibility so confirming new main doesn't
  prevent legitimate recovery before handoff.
- Existing storage maps entire crabmod and keeps static AOT slices
  (firmware/master-rs/src/board/flash.rs); a real second partition adapter
  requires lifetime revocation/unmap, exclusive owner and actual flash
  cache coherence. Current pure model checks logical extents, not MMU
  page isolation or untrusted native code access. It performs no flash I/O.
- Real tests must include a valid ESP image in a later module sector,
  corrupted/erased/mis-selected otadata, valid stale recovery, invalid
  header, torn erase, cold boot/deep sleep, actual runtime bootloader
  flags/flash encryption identity, partial write/restore, repeated reset
  after main confirmation/guard and application hang/watchdog. No board
  testing done.

Verification (TEMP/TMP D:, offline -j1):
- cargo check --locked --offline -j1 -p crab-update -p crab-update-host --all-targets
- cargo test --locked --offline -j1 -p crab-update -p crab-update-host
- cargo clippy --locked --offline -j1 -p crab-update -p crab-update-host --all-targets
- cargo fmt --check -p crab-update -p crab-update-host

Full suite 48 passed, 1 existing ignored broker integration. Four new
recovery tests: reboot within both handoff phases and rejection of older
boot/wrong slot/unconfirmed proof; encrypted/skip flags and wrong active
selection; torn header readback, no mount before durable restore role;
allocator header/overflow/cross-region/alignment restrictions and stale
boot/phase handles; old-main abort guard requires a fresh authenticated
new boot rather than reusing the recovery's ID. This is state-model/
source audit evidence only, not hardware behavior.
