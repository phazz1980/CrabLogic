# Disposable transient4 ESP32-C6 main A/B

This is **not CrabLogic firmware**. Two minimal, board-pinned C applications
exercise the real ESP-IDF boot selection, partition integrity, preserved
configuration and synthetic retained state at the actual OTA endpoints.
There are no production modules, control outputs, network endpoints,
inbound provisioning commands, signing keys or fixture credentials
embedded. Only A can initialize the dedicated synthetic state. Neither
application has a network connection or arbitrary flash-write facility.
A reads a saved STA setting internally only if the shared config is
strictly absent; it never starts Wi-Fi, connects, or exports settings.
No hardware execution or power-loss claim is made by this source/build.

## Build and identity

From the repository root, with the prepared ESP-IDF 5.3.3 SDK:

    & .\specs\modular-master-ota\transient4-bench\main\build.ps1 -Board 'c6-020000000001' -Variant A
    & .\specs\modular-master-ota\transient4-bench\main\build.ps1 -Board 'c6-020000000001' -Variant B

Explicit board identity must correspond to the real eFuse Base MAC.
Build compiles one variant at a time and reuses the A build cache in
.m/t4a (the A outputs are copied to names not overwritten by B). B artifacts
are copied to .m/t4n. A image version is 0.0.1, B is 0.0.2, matching
bench manifests (lab metadata only; not CrabLogic release versions).
No flash commands in the build. Both use the authoritative table
../../transient4-layout/partitions.esp32c6.csv and SDK rollback.
The exact IDF partition-table binary SHA-256 is validated in-app:
4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c.

Both require board identity, configured/physical 4MiB, exact raw
3072-byte table SHA, all 12 partition geometries, no encryption/readonly
and CRC-valid active SDK OTA selection for the executing ota_0. A or B
will refuse a convenience SDK default slot without an active valid entry.
This is isolated plaintext bench only; do not make an encrypted device
plaintext or program eFuses.

## Provisioning and persistent markers

Host provisions a separate ota_anchor partition NVS image, never replaces
default NVS. A needs this provisioned before first boot because A verifies
the immutable base digest from the board-pinned seed against its actual SDK
verified image length and SHA-256 flash readback. The app does not output
the seed, digest or credentials.

NVS record locations/types:

| Partition | Namespace / key | Type and value |
|---|---|---|
| default nvs | crab_recovery / config | valid CRC1 blob, 40..512 bytes, complete STA+MQTT |
| default nvs | tr4lab / retain | u32 0x4c414231 (synthetic marker) |
| default nvs | tr4lab / cfgsha | blob 32 bytes exact SHA-256 of CRC1 config |
| default nvs | tr4lab / mainok | blob 40 bytes LE boot counter u64 + expected main B SHA-256 |
| ota_anchor | tr4lab / seed | 544-byte TR4LABS1 provisioned blob |
| ota_anchor | tr4lab / device | blob32 private scalar for Recovery; main does not read it |
| ota_anchor | tr4lab / boot | u64 boot counter (42 initially for RecoveryReady; Recovery increases it) |
| ota_anchor | t4anchor / anchor | exact CTA1 56-byte local mirror |

A validates the seed, board, base version/seq/epoch (0.0.1/1/1)
and actual image digest before any fixture writes. It reads shared CRC1,
requiring STA and MQTT complete, nonempty STA SSID and broker. If strictly
absent (not malformed or other error), it tries esp_wifi_init and
esp_wifi_get_config(WIFI_IF_STA), without wifi_start. Suppress WiFi/PHY
logging and never send credential values over USB or network. If a valid
saved STA is returned A constructs and commits a CRC1 with DHCP STA and
synthetic MQTT fields (192.0.2.1 / tr4-lab / port1883; not connected).
It refuses to overwrite an existing shared record, even invalid. No
valid saved STA means FAIL NO_SHARED_CONFIG; explicit disposable config
provisioning must then be prepared by the authorized root. SDK initialization
itself is not a proof of bitwise unchanged Wi-Fi metadata in NVS.

A verifies or initializes only absent retain/cfgsha, never replaces a
different previous marker/hash. It checks readback and confirms pending
ota_0 SDK selection. Markers:

    T4LAB_MAIN_A START VERSION=0.0.1 SAFE_MODE=1
    T4LAB_MAIN_A READY VERSION=0.0.1 RETAIN_OK=1 CONFIG_OK=1 OTA_VALID=1 SAFE_MODE=1

At stage2, Recovery has already written/trial-selected B and committed
MainTrial to its local CRJ1 journal. B verifies the dedicated seed, exact
expected raw B byte count/SHA (seed offsets 496 and 500), both markers in
default NVS and the exact CRC1 decode + digest. B checks independent
journal slot geometry and current local CTA1/CRJ1 consistency/phase
MainTrial. Local checksum/mirror alone is **not** an independent authenticated
desktop authority or physical anti-rollback guarantee.

B increments persistent boot counter in ota_anchor with commit/readback,
then calls SDK mark-app-valid only when the actual active ota_0 is still
PENDING_VERIFY. If B later restarts while the journal is MainTrial and
the SDK flag is already VALID, it rechecks everything but never marks a
second time. It verifies active selection+VALID after mark and commits
mainok to default NVS with readback:

    T4LAB_MAIN_B HEALTH VERSION=0.0.2 BOOT=44 OTA_VALID=1 RETAIN_OK=1 CONFIG_OK=1 IMAGE_OK=1 LOCAL_TRIAL_OK=1 SAFE_MODE=1

Boot value is dynamic. These console lines are local observations, **not**
a durable authenticated desktop MainConfirmed or authority grant.
No journal mutation or slot reclaim follows from B. If health fails while
the confirmed board/geometry and active pending trial are proven, SDK
invalid-and-rollback is requested only if SDK says rollback possible.
If not, B stays safe without outputs. With already-VALID B, a later
failure never pretends that the SDK can roll it back.

The standby status after READY/HEALTH is deliberately inert. Initial USB
provisioning of actual table, ota0 active selection, signed images, both
journal sectors and separate anchor is a separate authorized operation.
No binary should be deployed in production; do not treat a marker or this
local health check as an authorization to reclaim or overwrite Recovery.

## Synthetic host test

Run from the root using MSVC x64 Developer Command Prompt:

    cl /nologo /std:c11 /W4 /WX /TC /Ispecs/modular-master-ota/recovery4-tcp /Ispecs/modular-master-ota/transient4-manifest /Fo.m\ /Fe.m\t4bench-health-test.exe specs/modular-master-ota/transient4-bench/main/health.c specs/modular-master-ota/transient4-bench/main/test_health.c specs/modular-master-ota/recovery4-tcp/shared_config.c specs/modular-master-ota/transient4-manifest/crypto_windows.c /link bcrypt.lib
    .m\t4bench-health-test.exe

Tests use synthetic SSID/password and seed metadata, actual CNG SHA-256,
and shared CRC1 decoder. Correct fixture passes; wrong marker, malformed
CRC1/truncated data, independently valid changed config/digest, incomplete
flags, invalid SSID/length, wrong seed board/version/CRC/truncation, invalid
image size/alignment/hash and boot overflow all fail closed. No actual
NVS, OTA writes, radio or hardware tests in this test executable.

## Local ESP-IDF 5.3.3 C6 build evidence

| Image | Output under repo `.m/` | Bytes | SHA-256 |
|---|---|---:|---|
| A 0.0.1 | `t4a/main-a.bin` | 661968 | `df87566d18f8fd572ed34c73b5ce9dceeb2e8f366e67e357392ffc3b10b87da8` |
| B 0.0.2 | `t4n/main-b.bin` | 166720 | `8974e5b98c63250d3f8fe87aa4cab526ed444c28f0196e93b192c4ee2f0b658a` |
| A/B bootloader | `t4a/bootloader-a.bin` / `t4n/bootloader-b.bin` | 22368 | `2666f6445da681c5ff8161e155fa6513157e1f17062eeb90bd29ed82848700d0` |
| A/B table | `t4a/partition-a.bin` / `t4n/partition-b.bin` | 3072 | `4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c` |

Both app images and the shared bootloader pass esptool 4.14 image checksum
and validation-hash checks. App descriptor versions are 0.0.1/0.0.2,
ESP-IDF v5.3.3, DIO 80 MHz and 4MB. Both actual ELF images link
bootloader active-otadata verification, SDK OTA state and mark-valid/
rollback APIs, partition reads, SHA-256, NVS set/get/commit; A links
esp_wifi_get_config and B links tr4_decode_record. Actual A/B SDK rollback
is enabled and skip-validation options are disabled. The MSVC `/W4 /WX`
synthetic host test passed. The two apps fit ota_0 with substantial margin;
this is not a size benchmark for the production CrabLogic main image.

These are build/format/link and synthetic fixture results only. Neither
image has been flashed, booted on hardware, or verified against a real
WiFi configuration/authority. The first boot requires provisioned,
CRC-valid active ota_0 `otadata`, not all-FF default fallback.

## First physical attempt and corrected C6 identity check

The initial A build above booted, but the root-controlled hardware trial
reported `FAIL BOARD_LAYOUT_OR_SELECTION`. Read-only partition/otadata
checks matched the provisioned artifacts byte-for-byte. Source review of
ESP-IDF v5.3.3 `components/esp_hw_support/mac_addr.c:186-195,256-266`
proved a defect: `esp_efuse_mac_get_default()` writes EUI-64 when
`SOC_IEEE802154_SUPPORTED`, inserting two bytes at index 3 and moving
three MAC bytes to index 5. A/B were using a six-byte buffer, resulting in
invalid board identification and an out-of-bounds write. The replacement
is `esp_read_mac(mac, ESP_MAC_EFUSE_FACTORY)`, whose explicit length is
six bytes for IEEE 802.15.4 targets (`esp_mac.h:166-169`), rather than
using the mutable interface/base MAC. This fixes both A and B; A also
prints separate safe board/flash/layout/OTA diagnostics to isolate any
other failure. No credentials, private key or NVS content are printed.

New actual build hashes, superseding the A/B rows above:

| Image | Output under repo `.m/` | Bytes | SHA-256 |
|---|---|---:|---|
| A 0.0.1 | `t4a/main-a.bin` | 663360 | `3168c7f0dd4f604eb2555aef863c6bef8b1ccce5dfa300fa9122348f181cd067` |
| B 0.0.2 | `t4n/main-b.bin` | 168240 | `f974a5afb5966feb1dced62c4a5dceec71fa3fc4edfcc1c26e042677ca25c128` |

Both rebuilt images pass esptool checksum/validation-hash checks and
report C6 4MB / ESP-IDF 5.3.3, same versions as initial. Both bootloader
and partition table hashes are unchanged. The new physical attempt must
use a newly generated signed bundle for these exact image SHA values.
No fixed image was flashed by the A/B builder.

Separate follow-up finding (not changed in the OTA branch):
`firmware/master-rs/src/board/zigbee_rs/esp_idf_radio.rs:242-244`
`slot_ieee_address` also passes `[0u8; 6]` to
`sys::esp_efuse_mac_get_default` then derives EUI-64. The same SDK behavior
can cause a two-byte out-of-bounds write on C6. This is a source review
finding, not a physical Zigbee failure reproduction.

## Physical second-stage OTA proof (2026-12-29, C6 4 MiB)

A and Recovery were initially USB-provisioned on the authorized C6FH4
rev0.2 test board. A ran with DIO and confirmed all 12 partitions,
`RETAIN_OK=1 CONFIG_OK=1 OTA_VALID=1`. A retained the private provision
anchor byte-for-byte. The corrected DIO Recovery (740768 B,
SHA256 109cd65de1f2444f9317ff1b7fcdc4b28f21e4c3b515c5f742a8a04f6e6b9065)
was selected with pre-seeded RecoveryReady journal/anchor and OTA1 NEW.
Raw anchor SHA matched before and after each NVS init; both returned 0.
Recovery connected over real Wi-Fi to the isolated LAN authority; the
host committed MainWriting rev5, MainStaged rev6, MainTrial rev7. The
receiver reported result 0 and selected main; software-reboot loaded
0x10000. B health: `VERSION=0.0.2 BOOT=44 OTA_VALID=1 RETAIN_OK=1
CONFIG_OK=1 IMAGE_OK=1 LOCAL_TRIAL_OK=1 SAFE_MODE=1`. Recovery took
approximately 24.6 s from boot log time to selection, including startup,
network/auth/authority operations and OTA of the 168240-byte test image.
Independent USB verify matched the exact B binary in flash; otadata
seq3 (main) and seq2 (Recovery) were both VALID (SDK state 2), with seq3
selected. No user credentials or default NVS content were exported;
retention uses a synthetic marker and a digest of the internal shared
config, including the placeholder MQTT config. The host listener stopped.

**Scope:** real second-stage OTA and local health confirmation only.
The first remote transition from a running full CrabLogic main into
Recovery, module evacuation/restoration/lease reclamation, authority-side
MainConfirmed and power-cut recovery are not yet physical proofs. This
is not a production release or a validated 4 MiB full-firmware migration.

## New main device-to-authority confirmation, physical 2026-12-29

B now uses the same bounded C challenge/response and RAM-only STA config
as Recovery. After exact image, retained state, actual boot selection,
SDK VALID and persisted boot marker checks, B starts its confirmation
worker. It verifies the seed and journal again, obtains Current for its
actual new-main role, prepares only the inactive journal sector, signs
MainBoot evidence, verifies the signed CAS acknowledgement, then commits
and reads back the mirror. If the host committed and the mirror did not,
only a canonical exact successor plus fresh authority Current may repair
it. After a normal reboot, a new boot counter and fresh Current prove
MainConfirmed remains usable. No reclaim or application execution yet.

B binary from ESP-IDF 5.3.3: 732384 bytes, SHA256
`df83a2c677f0cd04ced69ed44f01eb5e9be8f419f334392ac2698cd2fcf375a5`;
partition and bootloader hashes unchanged. Fresh independent lab seed,
old proven DIO Recovery retained. Physical second-stage transfer of this
new B through Wi-Fi finished in ~33.3 s before B boot. B log `BOOT=44`,
all local health flags 1, `AUTHORITY_CONFIRM=1`; PC actual signed CAS
MainConfirmed revision 8. USB digest check of B matched exactly; after
reset B `BOOT=45`, health and authority confirm again 1, host issued
Current at revision 8. Readback of the two dedicated journal sectors
showed selected canonical CRJ1 record byte digest exactly equals host
committed anchor, phase main_confirmed, revision 8, boot 44. No default
NVS read, user secrets exported, module reclaim or stage1 claim. Host
listener stopped. The fresh Recovery refactor also builds (741408 bytes,
SHA256 `74de4579f7ddd7058f2d83be79289a8e9b1caca531950ed454373810cf0e961e`),
but the older proven 740768-byte image was used in this physical run.

## First and second stage end-to-end on physical C6 (empty module fixture)

Old A with remote stage1 worker: 743344 B, SHA256
`aabbe9147f3a07b73caada19ea7cc4bce4982c457db85bb88164e0a32436be90`.
New Recovery supports stage1 boot confirmation: 742160 B, SHA256
`509afbe469b24a2adec66e21e6ea94d6dd0fc0165fb2def3498e72dc4ae7d13a`,
reserve 44272 B in 768 KiB. B is 732384 B proven above. IDF 5.3.3,
DIO 80 MHz, exact previous partition/bootloader. New private lab bundle
starts Prepared rev0, boot floor50. Disposable authorized C6 fixture
USB preparation: erase ONLY temporary ota_1 and permanent crabmod,
write A and initial metadata; verify. Default NVS, radio partitions,
bootloader and partition table not erased. Recovery slot initially blank.

A independently verifies actual old main image, retained/config marker,
SDK state, geometry, boot counter; connects to private Wi-Fi authority.
For the empty fixture only: both module regions must read all FF and
backup must be exact SHA256(empty). Occupied storage is rejected, not
silently deleted by updater. Signed BackupDurable rev1 and RecoveryOwned
rev2 precede streaming. Distinct TR4RS1 frame verifies both signatures,
binding, length, complete stream SHA and SDK app validation; only inactive
ota_1 written. Independent digest, RecoveryStaged rev3, separate fresh
SelectRecovery grant before SDK selection. A reboot at ~25.5 s.
Recovery confirmed actual selected slot after marker/config and SHA,
advanced rev4 RecoveryReady with fresh boot and then performed regular
stage2 through rev7. Recovery reboot at ~37.1 s; B HEALTH boot53 all
local flags 1, AUTHORITY_CONFIRM=1 and host CAS MainConfirmed rev8.
No USB writes or intervention between starting A and confirmed B.
Independent USB digest verification of both final B and Recovery matched
exact source binaries. Host/device canonical journal SHA and fields agree
MainConfirmed rev8 boot53. Subsequent B boot received Current successfully.
Host listener stopped. This proves two independent actual Wi-Fi OTA stages
on a 4 MiB C6, not full release, not a nonempty module backup/restore,
not power-loss/rollback or post-update reclaim. Remaining work: actual
module evacuation and verified external restore; safe invalidation of
Recovery header and reuse of leased extent; interrupted update tests;
integration into ordinary full-size CrabLogic kernel.

## Physical nonempty backup, retire Recovery, restore, two injected resets

2026-12-29, fresh independent Prepared bundle, boot floor60. Synthetic
8192 B deterministic fixture split into actual flash sectors 0x33A000
and 0x271000, the remainder of both module areas initially erased. Old A
reads both sectors and validates all bytes are the prescribed test pattern,
exact backup digest and blank remainder before sending anything. Host
requires actual 8192 B upload, verifies digest, syncs and atomically
publishes readback file before BackupDurable CAS. No actual user module
or credential bytes exported. Old A then performs both OTA stages as above.

| Lab image | Bytes | SHA256 |
| --- | ---: | --- |
| A | 744912 | f1831f42877596e52ff1bdd6cd107d2d16c0ce41aa32950877fccd1dc17976d2 |
| Recovery | 742688 | 0bfce17a2af843c45db39e77b842de5a0442fb1430d32f8d780c239ea0af91c5 |
| B explicit `-FaultReset` | 735536 | 7fe2943fb623c54a8562711f7e2866a7c87aa80ba80f0df8bf0f0f79078967b7 |

The fault build is lab-only and not a release. A and Recovery normally
built without fault injection; B uses a persisted one-time fault mask in
private dedicated NVS. Normal build defaults to no induced resets.

Actual A log synthetic backup uploaded 8192 B, BackupDurable rev1,
RecoveryOwned rev2, RecoveryStaged rev3, reboot ~32.4s. Recovery actual
RecoveryReady rev4, main stages 5..7, reboot ~25.4s. B HEALTH boot63,
all local flags 1, then MainConfirmed8. Fresh Handoff grant before SDK
erase previous app and corresponding inactive OTA select entry; full
recovery partition verified all FF and rollback no longer available.
Host Handoff CAS9; **forced software restart boundary1 before local
mirror update**. B boot64, stale old anchor rejected, exact canonical
alternate sector authenticated with Current at rev9, mirror repaired.
RestoreOwnership CAS10, actual backup download, leased body erased,
**forced software restart boundary2 before restoration writes**. B boot65,
Current rev10, fresh backup download, restore and readback,
Complete CAS11, `AUTHORITY_CONFIRM=1 RECLAIM_COMPLETE=1`.

Independent USB verification: exact B digest; entire 786432 B temporary
slot and entire 675840 B permanent module area match the two restored
4096 B sectors plus erased remainder; 4096 B former recovery header all
FF. Host uploaded backup equals initial fixture byte-for-byte (8192 B,
SHA256 `b932ede372a30185f9f506e6962af2ad4005271683a32520a03715cb48942e61`).
Actual device/host canonical journal digest and fields match Complete
rev11, boot63; ota0 seq3 VALID, other full OTA metadata sector FF. A later
reboot authenticated Current Complete. Host listener stopped.

Raw reusable capacity: 660 KiB permanent + 764 KiB returned from
768 KiB temporary area (first 4 KiB reserved as nonbootable guard),
total 1424 KiB = 1458176 bytes, 44 KiB permanent reduction vs legacy
1468 KiB; allocator metadata overhead additional. 8 KiB fixture means
1416 KiB raw remaining in this test. This is physical proof of the
standalone lab mechanism including two **software resets**; not a true
power-cut during flash program, real production module allocator or
full-size CrabLogic master integration. Plain private TCP protected by
signatures is not encryption for real module data. Actual production
remote updates require authenticated confidential transport, durable
recovery/backup evidence and integrated module lifecycle gates.

## Interrupted firmware writes: four boundary resets, physical C6

Fresh independent Prepared bundle, same nonempty 8192-byte synthetic
fixture already restored on the board; verified both whole module
partitions before initial USB A/metadata only, no extra module erase.
A and Recovery built explicitly `-FaultReset` as well as B. Fault mask
bits 4 (A) and 8 (Recovery) are one-time software resets after 16384 bytes
have been written into the inactive target, before SDK OTA end. Normal
build defaults to no induced reset. Images: A 745312 B SHA256
`83869319262f6e11d8e55f09204793e797868a9abf493d762a1d6766980064f1`,
Recovery 743104 B SHA256
`c748e7d54c3ab288d48201a8dac49dc2f8fb8fcc8c87c234d8cf5b10a5a14af6`,
B 735536 B same fault image as nonempty test above.

Actual sequence: synthetic backup/upload verified, RecoveryOwned rev2;
A fault boundary4, bootloader still loads old confirmed A. Same
transaction authenticated Current rev2 and new recovery stream completed.
Recovery staged rev3, RecoveryReady rev4. MainWriting rev5, fault boundary8,
bootloader loads confirmed Recovery. Host sees interrupted TCP stream,
Current rev5, restarted full signed main transfer (no skipping partial
bytes), then rev6/7. New B HEALTH boot75/config/retain/image/OTA all 1.
MainConfirmed8 and Handoff9, reset boundary1 before mirror publication,
B boot76 reconciles exact alternate record against actual host Current.
Restoring10, fault boundary2 after lease body erase, B boot77 resumes
restore from external 8192 B snapshot. Complete11, local
AUTHORITY_CONFIRM=1 RECLAIM_COMPLETE=1. Four induced actual resets;
**no USB intervention during this workflow**. Independent subsequent USB
verification matched full B, entire restored lease and permanent areas,
backup SHA unchanged, host/device journal exact Complete11 boot75,
ota0 seq3 VALID, other metadata sector all FF. Post-check reboot also
received Current Complete. Host stopped. These are software resets,
not verified electrical power cuts or interruption mid-sector.

For the private lab only, set `CRAB_LAB_BOARD_MAC` to your explicitly selected test board MAC (12 hexadecimal digits). Do not use any real device ID from examples.
