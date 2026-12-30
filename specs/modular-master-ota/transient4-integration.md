# Transient4 production integration checkpoint (C6, 2026-12-29)

The disposable C fixture proved both signed Wi-Fi OTA stages, external
backup, retirement of Recovery, restoration and two induced resets.
See [physical proof](transient4-bench/main/README.md). It does not
exercise the full CrabLogic scheduler, actual CRBM module loading,
AOT mapping lifetimes, production protected identity or true power cuts.

## One consistent boot configuration

All images that share an SDK bootloader must have identical valid flash
mode and compatible partition map. The physical NVS-loss regression
showed Recovery QIO with a DIO bootloader is unacceptable. For the
experimental full image use DIO for SDK, bootloader and image header;
the normal production legacy builds are unchanged. No OTA trial may
combine old QIO / DIO image configurations without explicit validation.
USB migration from the legacy 4 MiB layout is a separate operation;
new partition tables overlap old data and cannot be assumed safe to
replace remotely. Preserve default NVS, PHY and Zigbee data, verify
flash model/geometry and backup/restore modules before migration.

## Runtime integration order and gates

1. Shared config/retained data are encoded using CRC1 + verified NVS
   commits already implemented; no erase-on-init retry. Stop and flush
   real logic and retain writes before changing ownership, but do not
   export Wi-Fi/MQTT secrets. Configuration is shared by both images.
2. Replace the board runtime's existing linear `Storage<PartitionFlash>`
   only in an explicitly selected transient layout. `board/mod.rs`
   `Master::new`, `put`, `upload_step`, `chunk`, `start`, `delete`
   and snapshot/project publication currently use offsets as usize.
   Real two-extent module locations must remain typed by physical
   region. Do not concatenate partitions or let an AOT image cross the
   boundary. Existing `put` identifies the mode in the first chunk
   after `ready`; new portable deferred-mode reservation writes no
   payload until the final provisional header is read back. Timeout
   cancellation and one-sector reclaim avoid blocking a scan with a
   full-region erase. Preserve legacy protocol and CRBM v2 format.
3. Real module allocator takes immutable local lease evidence derived
   from a verified completed transaction and current measured healthy
   selected main. Routine offline execution and ordinary module
   uploads must not require a network roundtrip. Revoke the lease and
   stop/unmap every AOT pointer before beginning OTA. The current
   `PartitionFlash::mapped` returns a static, permanent mapping; it
   cannot safely map a revocable OTA extent without scoped ownership,
   verified stop/retire and exclusive access. Never enable a leased
   mapping merely by seeing a partition label or reading an unsigned
   local journal. Do not start modules from a pending/uncertain trial.
4. Use the existing `ExtentStorage::snapshot`, exact CRBM metadata,
   generation, address, body+padding and streaming readback to backup
   all committed versions/project before leasing the slot. Integrate
   actual durable host storage. The synthetic lab's fixed 8192-byte
   fixture is not the production format. Production backup may contain
   compiled credentials: use authenticated encrypted main-to-host
   transport, ideally existing direct mTLS management (pinned peer,
   provisioned certs). Recovery only downloads signed executable
   images and exchanges signed nonsecret journal evidence, so TLS for
   backup need not inflate the 768 KiB temporary Recovery. No real
   module snapshot over the plaintext lab TCP protocol. Verify
   certificate/trust, data bounds, real persistent readback, and
   metadata generation across restart. Measure actual full main with
   management TLS and allocator, not just estimated section size.
5. Connect independent durable host CAS, signed fresh Current/ACK
   and canonical redundant journal to the actual Rust board
   provider. Recovery has physical proof of the transport; the
   existing `transient4-main/adapter.rs` intentionally has only a
   denying provider and an unreachable link probe. An authenticated
   stale/local fallback must never enable an extent. Handle ambiguous
   host commit/mirror update, and durable on-device offline lease
   evidence before resuming ordinary logic. Protected device identity
   and anti-rollback are separate from this lab's private synthetic
   provisioning; no eFuse changes as part of automated experiments.
6. Integrate normal F5/remote plan and capabilities check without
   changing the existing single-slot or larger 8/16 MiB A/B layouts.
   Initial USB provisioning with exact table and matching loader,
   signed two-stage update, handle fallback via Recovery (not old
   main rollback when ota_0 has been overwritten). Keep normal builds
   untouched until physical full-runtime proof and explicit release.

## Acceptance

- Full C6 current configuration with actual initialized allocator,
  scheduler and protected transport fits 2432 KiB application slot;
  Recovery fits 768 KiB; 1424 KiB raw module area returned, lower by
  44 KiB than the legacy 1468 KiB layout, not including allocator
  overhead. Actual flash and heap high-water measured with Wi-Fi,
  AOT and optional Zigbee; current scan period unaffected in idle.
- Real project/C6 generator+counter, saved parameters, retained
  variables and Wi-Fi/MQTT settings preserved; actual CRBM modules
  backed up/verified/restored, including AOT from leased area; old
  pointers retired before overwrite; run same schema after OTA.
- Interrupted transfer, interrupted flash erase/write, host CAS vs
  local mirror, trial boot failure, interrupted restore all tested.
  Actual electrical power cut is still unverified; prior tests
  were software restart at two exact boundaries.
- No public release until normal USB, network, debugging, board
  variants and security gates pass. Existing stable workflow and
  unrelated user project files remain unchanged.

### Portable actual CRBM archive (integration foundation)

`firmware/master-rs/src/storage_archive.rs` implements canonical CRBS1
streaming of all actual committed module/project records: fixed archive
header, ordered physical region+offset, exact 256 B CRBM header, body
CRC and exact allocated image/padding. Writer uses 1024-byte scratch,
no whole archive allocation; external sink computes signed/verified
SHA-256 and durable readback. Decoder bounds count, physical extents,
regions, overlaps, generations, lengths, body CRC and exact EOF. Caller
must still authenticate the complete immutable backup before granting
restore; parsing is not authentication. Unit test streams real CRBM
records from both regions and restores each via ExtentStorage, compares
metadata/body fingerprints, rejects overlap, truncation, bad CRC and
trailing data. All 169 portable master tests and 72 crab-update + host
tests (1 ignored) passed. No production runtime or plaintext export.

### Shared runtime upload protocol (legacy board path integrated)

`storage::upload::Upload` now drives the real board `put/ready/ack`
flow with one erase per scan, first-chunk WASM/AOT/project
classification, bounded receive length, accumulated CRC, and explicit
cancel on timeout or validation failure. Its backend contract carries
a physical region and offset, never a concatenated virtual range.
The default board still uses its existing single-partition storage
and refuses to interpret a leased address as a legacy offset.
The authorized two-extent adapter implements exactly the same upload
state machine, including deferred classification and incremental
abandon/reclaim. Tests cover malformed/oversized chunks, unsupported
AOT, invalid projects, CRC errors, timeout, replacement rollback,
distinct regions, and a real-sized contiguous AOT image in the
leased slot behind the erased boot guard. All 172 portable tests
passed. The complete C6 DIO Zigbee+AOT+TLS/CRBS link probe built at
2,316,128 bytes; 174,240 bytes remain in the main partition.
SHA-256: D73BB608B4CC51054968EADF6A53AD0859AF2FC6960E76914E264D679724A591.
No actual new-layout runtime, leased pointer mapping or board flashing
was enabled by this step. The previous physical lab remains intact.

Typed runtime addresses are now carried by Master slots, cold boot,
restart, replacement, deletion, lookup and debugger metadata.
`board/module_storage.rs` confines legacy storage access and checks the
region and exact live record before mapping. All 173 portable tests
passed, including refusal of every leased-address write/erase/commit
via legacy backend; the full C6 link image is 2,315,984 bytes,
174,384 bytes free, SHA-256
62BBB09EB50E32709E4A699CF59BD7EC7555C52CF7D243A89B00E34F873D73C9.
The editor's old numeric area offsets remain unchanged in legacy mode.

The board no longer hands out unowned 'static slices from the module
partition. `FlashView` owns a reference to the SDK mapping and only
exposes a slice limited to the view lifetime. Both WAMR AOT instances
and the project-copy mutex retain the view; WAMR unloads before the
image field is dropped. The shared legacy map is still held by its
store, so ordinary flash mapping behavior remains unchanged and no
lease is granted. A future protected lease provider must still stop
every consumer before revocation and verify no live mappings remain.
The full link-only C6 image is 2,316,352 bytes, 174,016 bytes free,
SHA-256 C4C2ED63E908BC355836FB056E4EE53C0152BFD07A171C4F5DE6D3508A22B7DB.
This validates compilation/linking only, not a hardware-level XIP
execution/revocation test. The actual board remains the proven lab B.

### Runtime quiescence checkpoint
The real Master now has a one-way quiesce path shared by ordinary reboot
(which logs a failure and reboots best-effort). A future OTA coordinator
must require success. It blocks scan/restart/commands, closes I/O admission
(including direct USB/network commands that bypass the scan), drains prior
admissions and queued events, cancels upload, snapshots Wi-Fi/MQTT
credentials locally before owner release, clears the project view under
its mutex, unloads every kernel handle (including orphan handles), waits
for abandoned in-flight I2C writes, requests fresh PCF safe-word ACKs
after that drain, drains retained values, and checks no external flash
view remains. New work cannot enter after the atomic admission close.
A timeout is not success, and a failed barrier does not reopen the scan.
176 portable tests passed including concurrent admission and in-flight
I2C cancellation. The full link-only C6 DIO image is 2,311,664 bytes,
178,704 bytes free, SHA-256
BF210F2D352B79B11D645831A490EF812E38C2824C49D0A5E5AF9B5BD9D5ADD5.
This is not yet a protected handoff grant; no OTA command was enabled.
Physical PCF ACK timing, live background drivers (including Modbus and web
NVS writes), network connection lease preservation while logic is stopped,
and both actual flash mapping owners must be checked when connecting the
runtime coordinator. The physical board is still the previously proven
bench B; no new image was flashed.

### Signed Current verification and offline completion foundation
`crab-update::lease_receipt` verifies the actual TR4GRT1 Current grant
against the independently obtained exact anchor, plan, canonical record
digest, board/transaction, nonce and boot ID with the separate pinned
authority key. No unsigned bytes or image signing keys suffice. It
provides a fresh completion digest only after physical/boot Lease::open
guards pass. Offline reuse is limited to the exact Complete grant and a
separately protected current anchor, cached-receipt digest and monotonic
boot floor; it cannot renew the receipt or fall back to incomplete/abort
states. A protected persistent provider is still required: ordinary
NVS+CRC cannot detect simultaneous rollback of the journal and floor.
Actual signed grant emitted by host Authority is verified in a
cross-crate test; correctly re-signed mismatched fields, wrong signatures,
stale receipt/boot, changed image and physical guard denial are tested.
73 host/update tests passed (one external MQTT broker test ignored);
Clippy passed. The complete C6 DIO compile-only image now retains both
online/offline verifier and guarded mount symbols at 2,344,096 bytes,
146,272 bytes free (about 143 KiB), SHA-256
1B69B99DDA6137F37256EA9F78D38668D73C16B28AE2455BFA3279C9A59C2848.
The Rust P-256 verification path adds about 32 KiB over the quiescence
build; SDK crypto reuse is a possible measured optimization, never a
reason to drop signatures. No key, real receipt or production provider
is provisioned by the link probe. No board flash or deployment.
Offline reconstruction of the verified Plan also needs bounded signed
manifest/base-inventory storage or a separately signed compact completion
description: the generic 32 KiB maximum per manifest is larger than the
24 KiB anchor partition. Do not assume the Plan exists across reboot.

### Authenticated, bounded archive transport checkpoint
Host now exposes a one-session TR4ARC1 stream only after independently
checking the actual signed device Current challenge and durably consuming
its nonce. It requires mTLS with the registered board leaf fingerprint,
exact transaction/anchor/plan/boot/nonce/phase and backup length plus
SHA-256. Prepared permits upload only, Restoring download only. Data
channels require authenticated TLS close_notify after the exact bytes.
CRBS1 and CRBM v2 metadata, nonoverlapping physical extents, generations,
image CRC and full allocated body CRC are independently checked by the
host. Upload is streamed to a private per-transaction on-disk file, synced,
read back, published without replacing existing backup and rechecked.
Corrupt published archives are never silently overwritten; lost responses
require fresh Current and exact retry. TR4ACK1 is a byte receipt, not a
journal grant. The authority's production grant/CAS paths require strict
archive durability and readback before destructive phases; the old
synthetic stand path is explicitly named _lab. Windows process-crash
mode is not permitted to authorize protected transitions. DirectorySync
requires OS support, and a physically protected durable state service is
still an external prerequisite.
The same shared archive_wire framed uploader/downloader checks length,
whole SHA, ACK and authenticated end. Actual portable two-extent CRBM
fixture (generated by the firmware writer and checked byte-for-byte in
its test) is used by host loopback mTLS tests. Wrong certificate, changed
session, replay, wrong phase/direction, hash mismatch, truncation,
trailing bytes, abrupt TLS disconnect, corrupt archive CRC even with
correct signed expected SHA, and corrupt durable file all reject.
77 update/host tests passed (one external broker ignored), Clippy
passed, 176 master tests including exact fixture passed. The host
transfer and shared codec are tested; real ESP-IDF device transport,
production state/provisioning and lifecycle still remain. Physical
board not changed.

### Physical SDK archive transport checkpoint
Read-only Prepared snapshot ownership now requires fresh signed Current,
old confirmed main, inhibited outputs, exact boot/layout/header guard and
exclusive storage. Both Lease and ExtentStorage independently reject
write, erase and XIP mapping in Snapshot mode. Firmware transport uses
SDK mTLS with pinned private CA and expected DNS identity, explicitly
distinguishes MbedTLS peer close_notify from raw TCP EOF, has 5s socket
and 120s whole-transfer deadlines, and streams CRBS directly through
Upload/Download. Restore performs a complete verified pass first, then
a second fresh Current request bound to the same journal/boot/hash,
reclaims only abandoned spans, verifies per-record write/readback and
requires final canonical archive SHA before reporting RestoreReadback.
177 master tests, 78 host/update tests passed; the dedicated physical
bench is ignored by default. Full compile-only Zigbee+AOT C6 image
linked the real streaming/restore symbols at 2,358,656 B, free 131,712 B,
SHA B3FAFCB9B6B96F1A738F07E399478A30626A1D039E01387AF3BFD4624FC4C52D.
No production coordinator/protected provider enabled.

Physical SDK test (29 Dec): locally provisioned disposable CA/client and
server certificates, synthetic actual CRBM archive of 20,520 bytes.
First direct test executable was blocked by Windows public-network
firewall; no firewall rules changed. The previously approved
transient4-bench-host executable ran its explicit sdk-archive private
LAN command, with the same unused synthetic request context. C6 connected
using onboard CRC1 Wi-Fi config in RAM (credentials not exported), then
real MbedTLS sent one archive and read it back twice. Host and device
reported all three sessions OK, exact saved bytes SHA-256
3F62EEB7DC4AFE040948340483B58D6193976119EBA3C2E90C39EBD46E8C69B2.
The test exercised actual SDK TLS/close_notify and application framing,
not device hardware attestation or real flash restore. Host device
reports were synthetic, filesystem was explicit process-crash-only.
Physical 4MiB C6FH4 B image restored via USB and verified against known
SHA; extra test-app tail erased within ota_0 only; both synthetic data
sectors independently read back unchanged. No board default-NVS erase,
eFuse change or product deployment.

Reproduction: in a new protected lab directory, set TR4_SDK_LAB_ROOT,
TR4_SDK_LAB_ADDR (explicit private IPv4:4042), and
TR4_SDK_LAB_PREPARE_ONLY=1; run ignored physical_sdk_archive_lab test
to generate disposable bench-certs and three request payloads without
opening a listener. The existing explicitly approved bench host
sdk-archive <root> <addr> --explicit-lab-lan handles only this exact
synthetic fixed fixture and three sessions. Stage tls_hw_probe.rs as
a distinct test-only main (never replace or flash the full link probe),
supply generated private hw_inputs.rs with LAB_HOST NUL-terminated,
LAB_TIME trusted test timestamp, LAB_MAC exact authorized board,
CA/CERT/KEY PEM plus NUL from bench-certs, REQ0..REQ2 exact 188-byte
files and the public archive fixture. Fixed lab clock is not suitable
for production; provision trusted clock/credentials and actual signed
device measurement separately. No secrets or HW inputs committed.

### Shared runtime storage facade checkpoint
Normal nonexperimental build keeps legacy crabmod. Feature
transient4-storage provides a guarded two-region BoardStorage connected
to the actual Master cold boot, put/chunk/start/swap/delete/project
views and storage diagnostics. Startup selects only the winning started
generation; exact old generations remain separately addressable for
swap/rollback. Explicit delete removes all versions with the winner
last and reports failure, avoiding stale-copy resurrection. Status
iterates actual records without extra per-snapshot allocation; legacy
numeric diagnostic offsets are unchanged, leased-layout diagnostics use
absolute physical offsets only for display. Reclamation is incremental
and never attempted inside a running module step. Guarded raw partition
reads/writes/erase and mapping enforce both typed extent bounds and
live boot-local lease. The ota_1 mapping begins after its guard sector;
both mapping owners are dropped only after every WAMR/project view
has gone and supervisor revokes the lease. Production code has no
path selecting a leased store until a provider is provisioned.
Full isolated C6 Zigbee+AOT link proof uses real signed Current
verification, exact physical observations and the actual Master
mount/revoke path. 177 master portable tests and strict Clippy passed;
full image 2,393,264 bytes, 97,104 bytes free, SHA-256
7860F440E9B0760E925382EAA993B82571D603451FB38174B8A05C01CE57D43F.
No full image flash: physical board remains restored synthetic B.
User selected autonomous signed local journal, not physical flash
anti-rollback; no eFuse change, no server requirement at normal startup.
This requires compact signed completion evidence, exact local journal
and startup measurements. Physical whole-flash replay remains outside
this chosen threat model. The earlier strictly protected verifier
remains separate and must not be silently treated as an ordinary NVS
provider.

### Autonomous signed local completion checkpoint
Owner chose standalone startup with signed local journal, no eFuse or
server on ordinary reboot. The compact TR4CMP1 receipt is 324 bytes,
signed only after actual authenticated Complete and durable nonce
consumption. It binds exact anchor, transaction, board, Plan binding,
boot, image length/hash, sequence/epoch and C6 geometry; no original
Plan/manifests required by offline verifier. Acquisition compares the
fresh request nonce and verified Plan, and only saves after measured
main and physical guard. Separate 420-byte TR4LOC1 local NVS blob
retains exact receipt/anchor/local boot floor plus checksum; advance
floor only after successful validation and commit+readback before
map/execution. Corrupt/missing/stale local metadata, wrong board,
wrong image/hash/length, wrong anchor, unconfirmed selection or non-FF
guard deny mount; no fallback to another sector. Ordinary local NVS
does not protect whole-flash replay by a physical attacker and cannot
authorize a new remote update. The strict protected path remains
separate. No eFuse write.

Actual link-only ESP adapter reads/writes local_cp in the dedicated
ota_anchor NVS without default NVS erase, checks canonical selected
journal sector and mirror, reads exact expected bootloader bytes,
actual SDK running/selected valid main and full image SHA, real
device MAC, table hash and guard. Boot-local permission then uses
actual guarded Master mount/revoke path. It requires separately
provisioned authority key and known safe bootloader identity: neither
is installed by this link probe. 79 host/update tests passed
(two optional tests ignored including explicit physical TLS test, run
successfully separately); Clippy passed. Full isolated Zigbee+AOT C6
image 2,406,320 bytes, 84,048 bytes free (~82 KiB), SHA-256
89BAD93C5674A21DED3D26E6440450C654FA7426FE5F851354CA2F2341719576.
No production boot/OTA command, no full link-probe flash. Board remains
restored B. Remaining: real provisioned offline boot and actual
two-extent WASM/AOT/project execution tests, repeated transaction
generation transition (host CAS presently refuses a new generation),
real management network lease and update coordinator, first USB
migration/access to previously stored modules, actual authenticated
device control/production Windows durable authority. Electrical
power-cut verification remains unproven.

### Physical autonomous runtime (4MiB C6, synthetic lab only)
Explicit RuntimeLab build, separate from the nondeployable link probe.
Disposable signing key generated outside checkout; public key and
independently verified actual bootloader hash pinned to test app.
Normal CLI compiler generated generator+counter with no hardware
capabilities, 644-byte watched WASM; normal RV32IMC XIP wamrc produced
1788-byte AOT. Real synthetic project copy 13,815 bytes; exact CRBM
records in permanent and leased extents plus valid CRBS1 archive (24,628
bytes SHA C0A3C3B00E93BCEFC8223EF13C2AEBE88ECAA85E5E828C9B7F826C2104AF35F4).
Fresh explicit synthetic Complete fixture revision11 with local signed
descriptor bound to the exact built app, actual board ID and archive.
This is **USB lab provisioning**, not a real OTA transaction or production
device attestation. No user modules, credentials, actual output pins,
default NVS erase, partition migration, bootloader rewrite or eFuse change.

Test image 2,367,088 bytes, SHA-256
1CC7692B9EAE4BEC16E8C80BEF51BE765085D2AE9AD710BEAE3F03547B9D42B3.
Tool verified actual existing bootloader 22,368 bytes and exact table
before flashing only app, synthetic module extents, OTA/journals and
dedicated ota_anchor. No server/listener needed. Actual two autonomous
boots 102 and 103 advanced local boot floor, mounted two real modules
and project, reported raw logic capacity 1,458,176 bytes (1424 KiB).
Master and SDK ticker executed 100 actual scans per module, 99 changed
output vectors, final vectors equal [1,50]. Actual project-copy map
matched all 13,815 bytes; live AOT/project mapping owners present then
real quiesce drained and revoked both region maps (maps=0). Both boots
reported TR4_AUTONOMOUS_ALL_OK. Independent USB verify_flash afterwards
matched complete app, both full synthetic data extents, otadata and
both journal sectors. Default NVS and PHY/radio preserved. Board remains
on this explicit finite synthetic test app, not standard CrabLogic
release. No private lab key committed. Electrical power cut, repeated
remote update and real production provisioning still unproven.

Lab driver: host autonomous-key <new-private-root> --synthetic-only,
generate synthetic project and normal WASM/AOT, prepare raw CRBM
fixtures and exact CRBS archive. Isolated build.ps1 -RuntimeLab
<private-root> -Bootloader <verified-existing-C6-bootloader.bin>,
host autonomous-fixture <root> <actual-c6-board-id> <base> <exact lab
main> <recovery> <synthetic CRBS> <bootFloor> --synthetic-only, generate
dedicated NVS using SDK nvs_partition_gen.py size 0x6000. The signed
receipt is provisioned after app build to avoid self-referential hash.
Only explicit transient4-runtime-test feature compiles finite test;
normal feature still has no production boot selector.

### Repeated update generation, durable Windows authority, management drain

The owner expects one editor upload mechanism: direct A/B when the target
has a second full-size compatible application slot, temporary two-stage
only when the exact partition map and validated plan require it. Select
by target geometry and image size (not merely reported flash capacity).
This checkpoint implements infrastructure for the latter; unified editor
routing and production device coordinator are not yet integrated.

Shared NextIntent binds verified old Complete identity and exact old
anchor, the new signed Plan, next generation (=old+1), non-reused
transaction ID, backup digest/length, and alternate Prepared CRJ1
revision 0. Host checks independent fresh Current and TR4NEXT1 device
signatures before monotonic CAS. No erase grant follows an unknown
commit outcome. Tests include wrong devices/plans/generations, stale or
modified signatures/records, lost-CAS and reopen/replay. The actual
network/control adapter to commit and acknowledge this next-generation
transition on the MCU remains to be connected.

Windows host now has an explicit local transactional SQLite backend
using the OS winsqlite3 driver, no added packaged dependency. Same DB
stores canonical authority state and exact immutable CRBS backups;
PERSIST rollback journal, synchronous FULL, integrity check, no silent
recreation, atomic CAS and exact post-commit readback. The real host
mTLS archive integration test verifies that BackupDurable cannot be
accepted before the exact archive is stored, then independently reopens
and verifies and authorizes RecoveryOwn. Child-process interruption
before COMMIT retains old data; interruption after COMMIT retains new.
This tests actual Windows process restart, not electrical power loss or
physical rollback protection. Private directory and reliable OS/storage
remain the host trust boundary.

Dedicated C6 feature holds only an existing configured live management
Wi-Fi link for at most 300 seconds, freezes configuration changes,
stops new web/Modbus work, drains in-flight operations, waits for UART
TX completion/driver teardown, persists and reads back newest pending
web layout and network settings; failed writes are requeued. The actual
Master quiesce_for_ota joins previously tested module scan/storage/IO
quiescence with this management link guard. No ordinary reboot/scan
acquires it. Failure denies progression. Host/master portable tests
83 + 178 passed (two opt-in host tests ignored), strict Clippy passed.
Full isolated C6 Zigbee+AOT+TLS link-only image 2,412,944 bytes;
slot 2,490,368 bytes, 77,424 bytes free (~75.6 KiB), SHA-256
B0A1E627BC36392157FC3D1CDE50C7C1D616AAC21D92506A43AEADDBDDF05289.
Raw logic remains 1,458,176 bytes. This image was not flashed. Actual
management drain on hardware still untested; board remains synthetic
finite autonomous runtime lab. No default NVS or eFuse changes.

### Measured device control over real mTLS (29 Dec 12:15 UTC)

Shared canonical TR4DEV1 control transcript moved into crab-update; strict
fixed-width TR4CHL1/TR4PRF1/TR4RES1 framing, exact decode/re-encode,
bounded fields, pinned board mTLS, full challenge and fresh nonce. Actual
host Authority consumes nonce/CAS before returning signed local receipt
or exact TR4ACK1 journal commit. This is not a destructive-operation
grant. Tests round-trip every supported prepared evidence, reject every
truncation/trailing byte, real mTLS repeated generation signed commit
(with wrong key/nonce rejection). Same pinned control session can carry
actual archive after fresh attestation and nonce commit; real Windows
SQLite test rejects extra bytes then stores exact valid archive and
permits BackupDurable CAS. Clean TLS close_notify required before archive
ack. No fake Device transport in the physical control test.

Explicit synthetic ControlLab provisioned only on C6 test serial port (new distinct
disposable device and authority keys, TLS CA/client/server keys, no real
secrets in repository). Exact full Zigbee+AOT application 2,417,344 B
SHA C1A225CBF6623E2B04A0A27DD1BAA48C55CEDB36057ECC433B94F3F199CDE96D.
73,024 bytes slot slack. Existing bootloader and both complete synthetic
module partitions independently verified unchanged prior to USB writing
only main, otadata, journals and dedicated anchor NVS. On actual boot112,
real Master ran both generator+counter modules (100 cycles, 99 changed,
equal [1,50]); project copy checked and both mapping owners revoked.
Using existing Wi-Fi configuration only inside controller, actual SDK
mTLS on private LAN, device measured full own app/actual selected valid
main/exact table/bootloader/receipt, signed fresh host challenge with
provisioned test device key. Real Windows SQLite authority independently
verified device proof and committed nonce; returned signed 324-byte
completion receipt. Actual MCU verified exact fresh nonce, signature,
physical image/anchor, then NVS commit and readback. Host reopened DB
and verified changed durable state; both sides TR4_CONTROL_*_OK and
TR4_AUTONOMOUS_ALL_OK. No server remains listening. Synthetic fixture
control-runtime-1, no eFuse/default NVS/module/PHY/radio erase. Normal
release profile remains unchanged and ordinary offline boot does not
require network; this lab explicitly contacts host after runtime ends.

Next-generation network test code uses bounded signed Offer (independently
pinned release/recovery keys), exact old-image/sequence/epoch check,
actual read-only CRBM snapshot and hash, writes only inactive CRJ1 and
reads back before signed next attestation, verifies signed CAS ack before
publishing local mirror; new Current grant allows fresh Snapshot lease,
stream through same authenticated mTLS to Windows DB, ack required before
BackupDurable exact prepared/commit. No module/app erase in this stage.
Initial full Zigbee+AOT link image 2,561,744 B, exceeds the 2,490,368-byte
slot by 71,376 B; it was NOT flashed. Measuring size-oriented package
optimization for update/signing/JSON dependencies (cycle/kernel opt3
unchanged); full integration and real second phase are not yet proven.

### Physical next-generation archive and BackupDurable CAS

Size measurement: optimized only update/signing/JSON deps for size (crab-update,
p256, ecdsa, elliptic-curve, sha2, serde_json); normal kernel/scan opt3 intact.
Full Zigbee+AOT image fell from 2,561,744 to 2,517,472 bytes (44,272 B saved),
SHA 3391065E6C492DF56C46DBEE55B67B5358A4F5CC4AE46719BFF0EFD1906AEBB3;
still 27,104 B over main slot: neither full image flashed. Both isolated SDK
partition tables exactly matched expected SHA. For physical protocol proof
only, explicit -LabNoZigbee stage (not release) disables both Zigbee stack
and native fallback, reports unavailable and never opens pairing/radio
functions; all other source and AOT unchanged. Fits 2,139,472 B SHA
F13083C8B24A3A4EBD427A422C2A2B08E0484507DA61C2599260065A828530CF,
350,896 B free; exact same 1424 KiB logic capacity. Full Zigbee build still
needs at least 27,104 B reduction plus headroom. Candidate: compact bounded
binary release/recovery descriptors signed independently offline (include
original manifest digest, exact image length/hash, target/layout/ABI,
sequence/epoch and role; derive same Plan binding from attested old base).
Keep full host JSON preflight, independently pinned release keys and exact
physical checks on MCU; avoid linking entire JSON/semver preflight in MCU.
Avoid changing scan optimization or removing signature/verification.

Fresh synthetic ControlRuntime2 fixture (outside repository): real C6
boot122 through explicit USB initial provisioning only (main and OTA
metadata/dedicated anchor; no module/default NVS/PHY/Zigbee/eFuse write).
Old bootloader and entire module extents independently verified before
writing. Both actual WASM/AOT modules and actual project copy executed and
quiesced with zero mapped owners. Five real mutually authenticated SDK
connections: signed fresh Current/Complete receipt; next signed Offer
bound to actual measured old image + actual 24,628-byte archive; physical
inactive Prepared gen3 rev0 read back, two device signatures, host CAS,
MCU verified signed ACK and mirrored it; separate fresh Current granted
read-only Prepared snapshot; actual canonical archive streamed from both
real module extents via same authenticated control connection, Windows
SQLite validated and committed exact CRBS; separate physical inactive
BackupDurable gen3 rev1 proof, host verified durable backup and signed
ACK, MCU locally mirrored and read back. Device and host reported all
TR4_NEXT_* success. Independent SQLite read-only integrity check and
complete backup comparison matched 24,628 B SHA
C0A3C3B00E93BCEFC8223EF13C2AEBE88ECAA85E5E828C9B7F826C2104AF35F4.
Independent USB read of both journal sectors: anchored slot B gen3 rev1
SHA 61BB2608CD7F399D9FAD38C5937974EC3345EDE5AB3A8F71997AF687B4F040FE,
physical CRC/canonical JSON exactly matches host BackupDurable. Entire
actual application and both synthetic regions verify byte-exact.

Board now intentionally remains the finite synthetic no-Zigbee A at
BackupDurable, not normal release; no listener. No module/app reservation,
no temporary recovery image written in this new integrated transaction.
Previous C temporary recovery bench separately verified actual two-stage
image writing and reset cuts, but it does not yet speak this mTLS+CRBS
control path. Next stage must connect actual signed RecoveryOwn/RecoveryStage
and first image streaming to this transaction, implement recovery/app
control and exact CRBS restore, signed Complete, restart reconciliation
(including old Complete receipt mismatch when update pending) and unified
editor action. 87 host/update tests, two opt-in ignored, strict Clippy;
178 master tests previously passed. No production release/push.

C recovery transport bridge: added portable control_wire.c/h for the
same Rust TR4GRT1 request, TR4CHL1 challenge, TR4PRF1 attestation and
TR4RES1 reply. No allocation, bounded fragmented IO, exact sizes, no
raw EOF success. TR4ACK1 canonical CAS digest verification uses actual
P-256 (CNG host tests; SDK backend existing). Rust-generated fixed golden
public key/body/signature checked byte-for-byte in Rust and C; tampered
signature/fresh nonce rejected. MSVC /W4 /WX test passed. Added actual
ESP-IDF C SDK mutual TLS wrapper control_tls_esp.c/h, hostname/CA/client
cert verification, 5s I/O/120s phase deadline, direct MbedTLS read accepts
only peer close_notify, no embedded credentials. Cross-compiled SDK
object successfully (not yet linked or on hardware). Next use existing
transient4-lab-recovery/main/lab.c real C observer/attestor/device journal,
replace wire callbacks for protected mTLS control, then actual streamed
main and CRBS restore. Do not treat this adapter as completed recovery.

### Integrated physical two-stage mTLS OTA, actual module restoration (29 Dec 12:51 UTC)

Implemented explicit routed TR4SES1 mTLS control (grant, signed inactive CAS,
recovery image, main image, archive, completion, next). Routing is inside
pinned mTLS; it never creates rights, signed request/operation/phase,
exact readback, independently protected backup and durable nonce CAS still
required. Real host Recovery image stream sends independently verified
signed manifest pair and TR4RS1 exact frame with operation grant. Main
stream reuses existing TR4RX1 receiver and fresh actual AuthenticatedRecovery
proof on same TLS stream, validated immutable sources and archive. Separate
concurrent control connections allowed during bounded image stream;
SQLite serializes CAS. No raw fallback for new recovery. C device uses
real physical boot/partition observation and ECDSA challenge, exact CNG/Rust
ack interoperability; direct MbedTLS read requires close_notify.

Actual C mTLS Recovery full initial link 813,328 B, over 768KiB by 26,896.
Explicit compact IPv4 lab restricts TLS to ECDHE-ECDSA P-256, retains CA,
certificate validity, hostname, client identity and signed operation/manifest
verification; excludes unused RSA/static ECDH curves/suites, ALPN,
renegotiation, tickets, PEM writing, IPv6/DHCP server. Measured final
Recovery 766,688 B SHA 5A76C1B0FC13DB3819224EAD9FE58DFD089E3E69DD56BC43AAFF506E242A5057,
free 19,744 B; exact SDK partition table and rollback flags, plaintext test
(no eFuse). Old oversize image not flashed. Main A no-Zigbee synthetic
handoff 2,157,584 B SHA C9973A200A7426669D10BCBE11FBECAE4E58C2F517A73B8B846FB600CEE9CAAB;
B no-Zigbee synthetic restore runtime 2,158,864 B SHA
684145F63440E12B431548A0A20F3ED30B330FD015B3AD892289F1B008A492AF.
All exact images fit fixed geometry; no reduction of module space.

Physical test serial port approved synthetic C6 4MiB fixture `control-runtime-3`.
Before USB only initial A, otadata, journals and dedicated anchor NVS,
independently verified installed bootloader and both synthetic raw data
regions. No default NVS, PHY, radio, bootloader or eFuse writes. Initial A
boot132 actually executed WASM and AOT generator/counter 100 cycles each,
99 changes, equal [1,50], real project copy and all mapped views revoked.
Actual measured current receipt, signed next Offer, Prepared gen3 rev0,
real CRBS from physical extents, Windows SQLite exact backup and
BackupDurable rev1. A persisted synthetic recovery seed with exact new
plan/keys/endpoint and existing configured Wi-Fi remaining inside MCU,
committed RecoveryOwned rev2, received complete protected 766,688-byte
Recovery image, checked signature/pair/hash/actual flash readback, committed
RecoveryStaged rev3 and selected Recovery via fresh signed grant.

Actual temporary C Recovery boot133 confirmed physical image, negotiated
real compact mutual TLS, signed live device proof, committed RecoveryReady
rev4 and MainWriting rev5 before main-slot erase. Received all 2,158,864 B
new B via real authenticated TR4RX1, exact manifest/image/readback validated,
committed MainStaged rev6/MainTrial rev7, selected B and rebooted. B boot134
verified actual app/selection and WAMR health, confirmed MainConfirmed rev8,
retired recovery guard + inactive OTA selection while active main valid,
Handoff rev9, RestoreOwnership rev10. First real authenticated download
verified full CRBS; only then erased retired leased body, second protected
archive pass restored actual record/padding metadata via ExtentStorage;
permanent areas intact. Exact readback SHA matched and host committed
Complete rev11. Fresh signed 324-byte receipt verified and stored with
NVS commit/readback. B rebooted offline boot135 with NO server, mounted
both real modules plus restored 13,815-byte project, 100 actual cycles
per module, 99 changes, equal [1,50], released all maps; TR4_AUTONOMOUS_ALL_OK.

Host SQLite independent integrity and archive equality: 24,628 B SHA
C0A3C3B00E93BCEFC8223EF13C2AEBE88ECAA85E5E828C9B7F826C2104AF35F4.
Independent USB read exact physical Complete journal gen3 rev11 slot B
SHA 8AFE22A7557007688A531B7F246AE94565C65A36CA4E872340766E94C4D6E1FD.
Actual entire new main, old bootloader, entire lease region incl erased
guard/tail and original entire permanent region matched independent images
byte-for-byte. Host no longer listening. Board now restored normal offline
finite B test (not production CrabLogic), another reboot by verification
should be offline. User informed. 88 host/update tests passed, two opt-in
ignored, strict Clippy; 178 earlier master tests. This is genuinely entire
protected OTA A -> C -> B on test board, not yet released/editor integrated.

Remaining: full Zigbee fits (test size optimization on background stack and
compact signed metadata if needed), persistent production startup/OTA
command provisioning, pending transaction re-entry and exact authenticated
CAS reconciliation on Rust A/B, software-reset cuts/power loss in integrated
path, real-user safe migration and one-button editor routing. Do not equate
successful synthetic complete with production release readiness.


### Full C6 Zigbee + AOT compact signed control, physical OTA (29 Dec 13:15 UTC)

Full protected A/B runtime originally exceeded the 2,490,368-byte main
slot. The bounded 416-byte TR4CPN1 offer now carries two independently
signed fixed 192-byte TR4PKG1 release descriptors (128-byte canonical
payload + P-256 signature), strict role/target/ABI/geometry/size/epoch
policy and original full signed manifest SHA-256. Host still fully checks
both JSON manifests, the actual archive and old inventory, computes the
same plan binding; MCU uses its independently signed old local identity,
physical measurements and separate pinned keys. Both original JSON
manifests and signatures are streamed/verified by digest + P-256 prehash
before temporary image write, and actual C Recovery still performs full
previous JSON/main signature verification. Neither signature protection
nor mutual TLS removed. No normal scan/core optimization changed.
Production descriptors must be signed offline, not expose release keys to
host; fixture generates synthetic independent keys only.

Full Zigbee/AOT compact compile-only A 2,451,824 B, B 2,452,336 B,
min free 38,032 B (~37 KiB). Actual SDK flags, table and image hashes valid,
full Zigbee symbols present (not an active radio pairing test). 89 host /
update tests, two opt-in ignored, strict Clippy. Compact/full plan binding
and image equality, malformed wire, stale sequence/epoch, wrong pinned
keys, wrong board binding, role swaps, signed noncanonical bytes, original
manifest digest/signature mismatch tested. No flash geometry changes.

Fresh independent synthetic `control-runtime-4` fixture outside repo:
full A 2,451,696 B SHA 345916628D135694211C774253CAAC3ED6D32D79A8C8C376E7F30428264A7F37,
full B 2,452,272 B SHA 57249802E8EC32996B4E237AF969A181F16D049867E894FB613403B00A346491,
min free 38,096 B; compact C Recovery 766,688 B SHA
5A76C1B0FC13DB3819224EAD9FE58DFD089E3E69DD56BC43AAFF506E242A5057.
Actual test serial port C6FH4 rev0.2 exact bootloader, prior full physical B and
entire original lease/permanent verified before initial USB provisioning
(only A, otadata, journals, dedicated NVS; no default NVS/PHY/radio/eFuse
writes). New boot142 ran actual 100 WASM + AOT scans per module, verified
actual 13,815-byte project, 99 changes, outputs [1,50], revoked mappings.
Fresh signed Current then exact compact 416-byte Offer, Prepared gen3 rev0,
real CRBS save 24,628 B, BackupDurable rev1, RecoveryOwned rev2,
original independent full signature check, real streamed temporary image,
RecoveryStaged rev3/select. C boot143 real mTLS, RecoveryReady rev4,
MainWriting rev5, streamed actual full 2,452,272-byte B, MainStaged rev6,
MainTrial rev7. B boot144 real MainConfirmed rev8, Handoff rev9,
Restoring rev10, two encrypted CRBS archive passes, restore + readback,
Complete rev11, signed receipt committed. Host stopped; offline boot145
actually loaded both module modes with project, 100 scans each, 99 changes,
outputs [1,50], zero mapped owners and TR4_AUTONOMOUS_ALL_OK. Independent
USB verify exact entire B and bootloader and both complete original data
regions, independently fetched journal CRC/full sector digest/JSON matches
host slot B gen3 rev11 SHA
CECE38804ADA9D51E12F585607F4E4BE42BE2B83EDBA5DC87212A09F90FB4146.
Read-only SQLite integrity OK plus exact 24,628-byte archive SHA
C0A3C3B00E93BCEFC8223EF13C2AEBE88ECAA85E5E828C9B7F826C2104AF35F4.
This proves full code fits and complete protected OTA succeeds physically
with Zigbee compiled in; active Zigbee operation/pairing and production
normal runtime/event trigger not yet tested. Temporary Recovery intentionally
has no radio stack, normal main retains it. No listener; board is synthetic
B at Complete, not production release. The remaining production wiring,
resume/reconciliation, repeated updates under real runtime, initial USB
migration and electrical power-cut validation are outstanding.


### Integrated software interruption recovery and actual runtime entry (29 Dec 13:31 UTC)

Authenticated mirror reconciliation verifies only immediate exact inactive
successor (same generation/revision+1 or Complete -> next Prepared),
requires positively verified fresh signed Current for that physical sector,
re-reads it under the exclusive lock, and advances only local mirror CAS.
No erase/program and no implicit stale/unsigned fallback. If candidate
Current is rejected, the old phase may retry only after a positively
verified old Current. Portables include tampered/old nonce/boot, torn
candidate, before/after CAS loss, and cross-crate actual authority signed
Current for the next-generation Prepared after CAS response loss.
Full signed Offer is durable before host CAS; `control-resume` opens exact
stored offer, independently verifies both signed manifests/images and exact
transaction/binding in existing SQLite DB, no new generation or signing.
Repeated completion keeps unique signed receipts, never overwrites evidence.

Physical full Zigbee+AOT fixture `control-runtime-5`: A 2,451,696 B SHA
4C88AEF6AD5B3E58C2BA4FA5021CC12F256E6CF0DEB518B52CECF7813D17B8C5;
B with B-side reconciliation and explicit synthetic cut 2,458,608 B SHA
A062BF77B112EFB49BBC56662DCB537F5FA1D957B1BBBB6D9DEB4FB88882C09B.
Same compact signed C Recovery 766,688 B. Actual boot152/153/154 executed
old main, Recovery, new main; B intentionally reset after signed Handoff
CAS committed in SQLite/ACK verified, before local mirror, and host
process intentionally exited with code 86 after ACK delivery. Supervisor
reopened same durable state at gen3 rev9 using stored full signed offer,
no new signing/generation. B boot155 read exact inactive candidate, obtained
fresh signed Current and reconciled physical rev9, resumed Restoring rev10
and two protected archive passes, Complete rev11 and signed receipt. Host
ended success, offline boot156 real 100 WASM & AOT scans per module, project,
99 changes [1,50], zero maps. Independent USB matched entire B, bootloader
and both full data regions. Physical slot B rev11 SHA
950EFA257EBE53F09FF45234030811DABB88A59D7A4A282BF1863CE8C7616B20
exact host JSON/CRC; SQLite integrity and exact 24,628 B canonical archive.
This is actual process/software reset, not electrical power-loss proof.

Old-main A startup blocks normal runtime on pending states and uses measured
old signed image, persisted compact offer, fresh Current, reconciled exact
anchor and monotonic boot floor to resume BackupDurable/RecoveryOwned/
RecoveryStaged. It rechecks actual Recovery image before selecting it even
on a replayed stage. Complete mirror with an outstanding offer refuses
normal offline startup (old/new host negotiation still needed); Prepared
resume and host restart before backup durability remain future work.
Physical full fixture `control-runtime-6` A 2,466,272 B SHA
3B0CCDE617D65AC0068DDF8D59EF49AE28F388EC7CCA8D958411CCCA7B97917F,
B 2,458,512 B SHA
6A96A479C180787E9A854527FBD2D773B588B6300E25D16B081EE6BC83D4D0BF,
min free 24,096 B; real SDK table unchanged. A boot162 ran old modules,
backup durable, deliberately reset after RecoveryOwned host CAS/ACK and
before mirror. Boot163 authenticates candidate rev2 and resumes; actual
Recovery boot164 and B boot165 completed full OTA and exact restore,
offline boot166 loaded project/modules and ran 100 WASM+AOT cycles each,
99 changes [1,50], maps=0. Independent USB entire B, bootloader, entire lease
and permanent matched; physical slot B gen3 rev11 SHA
87896F2352FBBC6177E24ACD0FB62D3172F0139E03713317932246E2768110DE
matches canonical host JSON/CRC, read-only SQLite exact archive SHA
C0A3C3B00E93BCEFC8223EF13C2AEBE88ECAA85E5E828C9B7F826C2104AF35F4.
No default NVS/PHY/radio/bootloader/eFuse writes; no listener; board is
finite synthetic B at Complete, not released runtime.

Actual master: legacy storage mount now refuses transient journal/anchor
labels or exact C6/C3 permanent extent geometry (even if marker missing),
no partial project fallback. Feature-only `run_verified_runtime` uses a
verified provider on the same scan thread, standard Master, network/io
services and scheduler; local boot permit now owns the exclusive mutex for
its entire lease lifetime. Explicit standalone `normal-runtime-lab` compiles
actual normal runtime (not finite test) with shared signed local boot
verification and full Zigbee/AOT, link/table/checksums verified; image
2,351,232 B SHA F42722B2F3F219405670D303C3517E9F796E8DF9C06E4DDEEFE119FE2A1EAB70,
free 139,136 B, private `normal-runtime-1/runtime-lab.bin`. COMPILE ONLY:
never flashed, no provisioned Complete fixture yet, normal startup/control
on real board remains untested. User board currently tested root6 B.

Host `upload_route` policy now chooses LogicOnly for compatible old core,
ResumeExisting for active transaction, actual C3 verified OTA8/16 A/B,
actual C6 transient4 only on exact pinned table and bootloader hashes plus
rollback status/slot capacities, and InitialUsbSetup for unknown/legacy
factory-only geometry. It is routing, not signed operation authorization,
and not yet connected to the editor. Published v2.10.3 stock C6 and other
legacy tables are factory-only; cannot OTA bootloader/table via existing
legacy upload. Preserve compatible logic-only upload, refuse incompatible
remote core write until separately verified initial USB setup/migration
with backup/restore. C3 8/16 direct A/B remains link-tested, no physical board
validation yet. Explicit user optional hardware security future task:
measure actual encrypted logic partitions and signed/padded binaries (C6
768KiB temporary slot may not fit Secure Boot page padding and signature),
never burn eFuse without explicit separately authorized provisioning.
91 host/update tests, two opt-in ignored, strict Clippy; 179 master
portable tests. No release/main/push. Active Zigbee pairing and physical
power loss still not proven; remaining normal live provider, authenticated
update trigger, integrated repeated/Prepared recovery and editor routing.

### Normal runtime, routed live host, and device-local provisioning (29 Dec 14:06 UTC)

The full Zigbee+AOT normal-runtime laboratory image was actually booted
from verified Complete on C6 (2,351,296 B, SHA
BB9C241A2CE17BDC7888C60978A8B5FC57196BC3A6108A137D3252A2890FC8FE).
Both synthetic modules ran continuously (7509→7919 scans, zero restarts).
The ordinary current native CLI `upload-wasm` added an AOT module (1788 B)
via normal USB commands, keeping the initial modules running 22017→22279
scans with zero restarts. Removal of only the added synthetic module left
both original complete raw extents identical. USB project bytes 13,815,
CRC 599993da, SHA 414122D18663FCC1A573647C185E136FBE2DD061F56749DCF4C218CE18A204DA.

Reusable `LivePackage` and `Authority::serve_live_session` now handle
route-specific authenticated requests using the actual durable state,
independently verified immutable full/compact offers and images. Host does
not require a prior copy of the user's project. The board proposes its
measured live snapshot; host derives exact Prepared itself, authenticates
the signed report and proposal, and CASes only the exact successor. The
full signed offer and compact descriptor already exist before CAS. The
bounded reusable listener accepts up to five concurrent sessions, reports
actual committed phase and explicitly distinguishes receipt sent from
physical completion confirmed. In fresh physical fixture root7, full
A 2,467,632 B SHA 3CB99EFAB00249AECB62DED80E5A6C33CC6EC0027666EE63FA4F862232CB0BBB,
B 2,458,816 B SHA 387C078D6E0D12A693F287AEEA33D60A2464D7BCA68F8017152042FABE8B9A9C,
Recovery 766,688 B. Actual protected update boot182→183→184; offline185
ran real AOT and WASM, 100 scans each, 99 changes, outputs [1,50]. Actual
board-measured archive, no fixture archive input to reusable host service,
24,628 B exact SHA C0A3C3B00E93BCEFC8223EF13C2AEBE88ECAA85E5E828C9B7F826C2104AF35F4.
Independent physical B, original bootloader and both entire extents exact;
physical canonical journal slot B gen3 rev11 SHA
EC1496CDE24DDD4D2AE67484289CBC71968B753BAE584B0D90C3DEF05C6C343D.

The optional real master `transient4-control` now has an authenticated
production boot provider and actual SDK mTLS wrapper. Dedicated NVS
`ota_ctrl/provision` carries bounded device-specific credentials, exact
physical MAC, four independent role keys and bootloader pin. The actual
provider verifies raw partition SHA, decoded SDK geometry/physical flash,
fixed bootloader hash and size, active valid selection, signed Complete,
exact main image bytes and physical lease header. It rejects pending
transactions and outstanding next offers; monotonic local boot floor is
committed and checked before any mapping. The lease owns an exclusive
lock. A bounded typed `VerifiedLiveOffer` may only be issued against
fresh signed Current and the separately signed package; real Master has
a one-shot scan-side admission gate that freezes/drains/quiesces then
revokes storage before handing ownership to a coordinator. It does not
accept an unauthenticated network command. The actual normal runtime
network worker and pending boot resume are **not wired yet**; this is
not a production OTA release.

Physical root `normal-runtime-3` (private synthetic credentials, no raw
credential bytes contained in firmware) actual production boot provider
with explicit USB-only test entry and full Zigbee+AOT image 2,404,912 B
SHA 65173801509773C2E301D9876297C8E701E0EF0F338F775EFFCB13D9A05A77AD;
85,456 B slot slack (83.45 KiB). With missing enrolled provision boot
failed closed (actual log `err authenticated OTA boot denied: Io`, no
`master ready`). Wrote only dedicated NVS 0x334000 enrolled fixture, same
image/table/journal. It booted actual normal Master, both WASM/AOT modules
609→1400 scans each, zero restarts, outputs and normal USB protocol worked;
no ordinary NVS writes, no external netcmd worker. USB streamed exact
13,815-byte project (SHA above). Independent esptool verification matched
whole bootloader 22,368 B, full image 2,404,912 B, entire lease 786,432 B,
and permanent 675,840 B. No default NVS/PHY/radio/bootloader/eFuse writes.
Explicit test entry inhibits unrelated network startup; active Zigbee
pairing and actual authenticated production network trigger not verified.

Legacy initial USB migration now has a pure read-only planner bound to
exact generated v2.10.3 tagged table SHA
42FDD5BD235C686A97CF7A8CB4A29FE9E35591448A3D034C77201AA579CBB1C0.
It validates committed CRBM structure, CRC, duplicate and torn objects,
and exact two-bin packing; produces guard-erased lease/permanent extent
images and independently validated canonical archive without hardware
writes. Unknown tables, malformed data or inability to fit must fail.
No physical legacy migration yet. 95 host/update tests, two opt-in
ignored, strict Clippy; 179 master portables in both default/control
variants. Remaining: actual authenticated worker and coordinator in one
binary, pending boot resume, editor one-button routing and measurement of
final integrated image, physical legacy setup and electrical power cut.

### Production-provider transfer and recovery/restore link candidate (29 Dec 14:31 UTC)

Portable `live_control::negotiate` now opens two actual pinned TLS sessions:
read-only Current (maintenance=false) while scan runs and exact independently
signed CompactOffer before any stop. The same second stream is retained for
actual post-quiesce NextIntent and separately signed challenge-bound CAS.
Two distinct nonces, pinned key roles, old physical identity and exact new
binding are verified; stale/invalid Current refuses before Next. The host
integration test now exercises that device-side implementation over real
localhost mutual TLS, fresh Current, exact proposal and signed ACK; invalid
identical nonce never connects. 97 host/update tests, two opt-in ignored,
strict Clippy; 179 master portables in optional control configuration.

Actual master `ota_boot/live.rs` captures immutable per-boot facts; real
scan-side bounded admission waits for quiescence and storage revoke. A
nonblocking one-slot mailbox (concurrent 10,000-message ordering test)
uses a single Acquire flag load while idle. Late/cancelled admission
refuses before stopping; ambiguity after drain stays stopped. Replacing
std mpsc spared ~18.5 KB in the linked candidate. Physical lock must be
released by the actual scan, then reacquired by coordinator. It rechecks
physical current, full main hash, journal, header and local signed record;
measures a read-only archive from real storage, persists exact signed
offer and inactive journal, verifies fresh host CAS, repeats the snapshot
under Prepared and sends it via mTLS. After durable BackupDurable, actual
coordinator persists non-secret handoff + monotonic counter, transfers
Recovery only after signed RecoveryOwned grant and checks both original
manifest signatures, streamed image SHA and physical readback, then obtains
signed SelectRecovery before changing SDK boot selection. `run_once` and
`handoff_to_recovery` are linked but NO default normal worker is started.

New 300-byte non-secret `TR4HOF1` handoff format preserves exact transaction,
plan binding, old image/sequence/epoch/version, next image digests, boot
and RTC floor, hash of exact internal saved Wi-Fi/MQTT config. No second
copy of private credentials. Canonical Rust/C parser fixture verifies every
single-byte corruption and semantic bounds; MSVC /W4 /WX test also parsed
actual private synthetic Rust TR4PRV1 provisioning without logging keys,
rejected wrong MAC, truncation, CRC and malformed field bounds. Actual C
production-candidate recovery uses the same dedicated enrolled keys/host,
validates raw bootloader/table hashes, separate role points, derived actual
device public key using SDK early hardware entropy (before RF/ADC), saved
config digest and exact journal, and requires verified mTLS; no lab
retain markers, hardcoded private material or plaintext fallback. It
requires retained plausible RTC >= recorded floor, not a saved fabricated
certificate-valid time; cold loss of clock is fail-closed and an
independent trusted time recovery design remains needed. Production key
IDs `crab-main`/`crab-recovery`; synthetic host fixture explicitly selects
these IDs and actual firmware version 2.5.11 (sequence increments), while
legacy lab fixture keeps its original IDs. Generic live host restart opens
the identical persisted offer pair; rejects torn pair, never re-signs.
C production candidate 767,408 B SHA
8E6EE6A145DEF2D222CFB990F0706282FAC55F68817CFF85996B2739453DFD22
(19,024 B free in 768 KiB). Exact SDK table SHA and image checksum pass;
ELF production enrollment/codec, TLS, OTA and P256 symbols verified.
Previous nonproduction compact lab still builds, 766,688 B. No physical
flash of production candidate yet.

Actual `ota_boot/pending_link.rs` holds separate saved RAM Wi-Fi only
(no normal network commands, MQTT, web, Zigbee or module startup), checks
config digest, static/DHCP settings, valid retained RTC and live link
before using enrolled TLS. Actual `pending_restore.rs` independently
verifies signed compact offer + old signed receipt + handoff + real new
image, WAMR health and SDK trial, monotonic boot floor, signed Current
reconciliation, Handoff (retire header and inactive OTA record only),
RestoreOwn and two independently authenticated/validated CRBS passes.
It checks exact physical restore and installs fresh signed Complete receipt
before any normal lease. No actual dispatcher invocation yet. The initial
link of all actual components was 2,501,200 B, exceeded slot by 10,832 B.
Size optimized only OTA functions (nightly optimize(size)), retained math/
logic scan optimizations, unified startup-only run_runtime specialization
via boxed once closure. New full Zigbee+AOT candidate 2,482,160 B, SHA
B5AACD84E31062F7EB7AD97BC994644B1120CBBAC25A08521895885024A8D2B7,
8,208 B free; exact SDK table/hash/image validation passed. ELF confirms
normal runtime, actual prepare_backup/run_once/handoff_to_recovery,
PendingLink/start, restore_new_main, commit_prepared, ESP OTA and Zigbee.
This is a **link-only test** of new production code, not a completed
physical OTA or a release. Actual pending old-main Prepared/old Complete
reconciliation, boot dispatcher and controlled worker activation, further
size reduction and real full end-to-end testing remain; current physical
board remains earlier normal-runtime-3 verified USB-only image, unchanged
from 14:06. Normal editor one-button routing remains unimplemented.

### 2026-12-29 16:40 UTC: actual normal-scan provider end-to-end

The full enrolled provider was exercised through the actual normal Master
scan, typed admission, quiescence and revoke, real authenticated backup,
C production Recovery, B pending dispatcher, and signed restore. The
explicit synthetic test entry keeps unrelated network/radio services off,
uses only existing internal saved Wi-Fi via RAM and checks saved config
without writing default NVS. A and B have different image hashes and both
retain Zigbee and AOT. Each is 2,484,272 bytes (6,096 spare in main slot);
C is 767,408 bytes (19,024 spare). A SHA-256
2B18A3E9806CD8C0F647BC2CDF991DF8B21C8281B3CB12BB8228125EA2C960C0,
B SHA-256 74DFAFC9329A33CEFE35C5C3AF243DBF4F69B37253385C55D33C17BB32251EF4.
All image/table checks passed, no fixture private material embedded.
The real host logged Prepared generation 3 through Complete revision 11,
actual final receipt and no errors. B started normal USB runtime without
host; after ~109 minutes both WASM and AOT had 658,096 -> 658,422 steps
and zero module restarts. SDK verification independently matched entire B,
original bootloader, entire lease 786,432 B and permanent 675,840 B.
After USB verification reset, both modules ran again with zero restarts.
Full project bytes via USB matched length 13,815 and SHA-256
414122D18663FCC1A573647C185E136FBE2DD061F56749DCF4C218CE18A204DA.
SQLite integrity ok and backup BLOB matches 24,628 B exact SHA-256
C0A3C3B00E93BCEFC8223EF13C2AEBE88ECAA85E5E828C9B7F826C2104AF35F4.
Physical slot B canonical signed Complete gen3 rev11 record matched expected
anchor SHA-256 B50D1252FB6FB0D89C947070D087C670CD391A6365AEA62CD960C33438C52B2F;
CRC and JSON match. No default NVS/PHY/radio/bootloader/eFuse writes.
Host/update tests 97 passed, two opt-in ignored; strict Clippy passed.
This proves the explicit synthetic real scan entry, not stock editor
integration. Old-main interrupted boot still fails closed pending actual
resume; production default worker not yet enabled, electrical loss and
active Zigbee rejoin remain untested. No release or main push.

### 2026-12-29 17:08 UTC: actual old-main recovery across Prepared ACK loss

The production-provider synthetic normal-scan fixture now seeds the pending
handoff before persisting the offer, shares the authenticated grant/advance
and snapshot/recovery paths between live and pending operation, and inhibits
normal scan during any outstanding offer. Actual old-main dispatcher resumes
Prepared, BackupDurable, RecoveryOwned and RecoveryStaged; old Complete with
an outstanding offer requires positive signed old Completion and exact retry
of the persisted package, comparing any surviving inactive proposal. Cold
RTC loss still fails closed, not a bypass of certificate validation.
A (explicit software cut 2 after Prepared authority ACK before local mirror)
2,484,064 B SHA-256 144A16D678B5A91DC780590092CE45644B0976978678D944A1E6A304CBD89BAB;
B 2,484,000 B SHA-256 B0DCB50CEA51F0DCE73BBBCA2A052CD5A51CDB7DC4216934448EA9D853FDCA51;
C production recovery 767,408 B unchanged. Both main images fit with full
Zigbee and AOT, exact table and required ELF symbols, checksum valid; no
private fixture material embedded. Actual synthetic fixture resume-runtime-1:
normal A ran both modules; host independently committed gen3 rev0 Prepared;
board deliberately software-reset before local mirror. Actual pending A
reconciled the freshly authenticated candidate, uploaded verified backup,
continued through RecoveryStaged, C wrote B, B restored, signed final receipt
and reached Complete rev11. Host had no errors. B normal offline USB list
103259 -> 103502 WASM/AOT steps, zero restarts, project len 13815 CRC 599993da.
Independent esptool verification matched full B, original bootloader, entire
lease and permanent extents. Only synthetic app + dedicated OTA metadata
written by USB; no default NVS/PHY/radio/bootloader/eFuse writes. Host tests
97 pass, 2 opt-in ignored, strict Clippy passes. Cut 1 (offer before inactive
journal), cut 3 (after Prepared mirror) and electrical power loss not yet
physically verified. No stock editor integration or release yet.
