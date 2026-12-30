# Transient4-v1 functional lab host (isolated checkpoint)

This privately provisioned test service is **not production OTA**. It is
not integrated with CrabLogic direct/MQTT, not enabled by default, does
not flash devices or read current device data, and contains no default
private keys or Wi-Fi credentials. The FileStore is explicitly
LabProcessCrash mode; no Windows metadata/power-cut durability promise,
no protected boot-counter guarantee, no resistance to physical rollback
of host or laboratory MCU flash. An external stable host authority must
remain available during the transaction.

## Build and tests

From repository root, offline pinned dependencies (isolated Cargo.lock):

    $env:TEMP='X:\workspace\target\tmp'; $env:TMP=$env:TEMP
    $env:CARGO_TARGET_DIR='X:\workspace\target'
    cargo fmt --manifest-path specs/modular-master-ota/transient4-bench/host/Cargo.toml -- --check
    cargo check --locked --offline -j1 --manifest-path specs/modular-master-ota/transient4-bench/host/Cargo.toml
    cargo clippy --locked --offline -j1 --manifest-path specs/modular-master-ota/transient4-bench/host/Cargo.toml --all-targets -- -D warnings
    cargo test --locked --offline -j1 --manifest-path specs/modular-master-ota/transient4-bench/host/Cargo.toml -- --nocapture
    cargo build --locked --offline -j1 --manifest-path specs/modular-master-ota/transient4-bench/host/Cargo.toml

No command starts a listener except explicit serve; tests bind ephemeral
127.0.0.1 only. A CLI command requires explicit directory and IP:port.
Nonloopback additionally requires --explicit-lab-lan; wildcard addresses,
multicast, broadcast, port zero, endpoints differing from the seed,
and unspecified/default routes are refused. Do not expose on a public
or forwarded network, configure firewall exceptions, or leave unattended.
The server accepts at most four concurrent clients; handshake 20s whole
deadline, transfer 120s after authentication. Device callbacks can
perform separate grant/CAS connections while mode3 stream remains open.

## Explicit offline fixture provisioning

Only for a deliberately disposable lab board with exact C6 transient4-v1
partition table. The image files are app BINs, not merged flash images
(0xe9 leading ESP app magic; main must be 16-byte aligned; actual ESP SDK
format/boot checks remain device responsibilities).

    transient4-bench-host.exe provision <new-private-dir-outside-checkout> <c6-lowercase-base-mac> <base-A.bin> <target-B.bin> <recovery.bin> <explicit-synthetic-backup.bin> <IPv4:port> <boot-floor>

No automatic preset board, endpoint, data backup, key or boot ID. Board
format c6- followed by 12 lowercase hex digits; device must independently
check actual eFuse base MAC. Input backup can be explicitly empty/synthetic
only for the disposable test (actual module evacuation/restore is separate).
The command computes actual SHA-256 of provided base/target/recovery
images and rejects identical hashes, overcapacity or malformed sizes.
A/B roles use lab-only manifest versions 0.0.1/0.0.2 (not published core
semver), sequence 1/2, epoch 1/2, ABI/service ABI1, esp32c6/rv32imc/full/idf53,
release transient4-lab, image key IDs lab-main/lab-recovery.
The bundle seeds a **synthetic prescribed RecoveryReady phase** using the
real Rust Store begin + four valid transitions on an isolated NOR model.
Generation=2, random transaction ID, revision=4, explicit journal boot
floor. This is not a claim that the actual board has booted; the hardware
must be explicitly provisioned/checked by the bench owner and live report
must match the signed recovery image and current confirmed B/B boot.
The test skips earlier migration and actual backup writes, not a production
shortcut.

Four independent ephemeral P-256 keys come from OS RNG. Image signing
keys retained only in process memory until signatures generated; uncompressed
SEC1 public keys (65B) persisted. authority.key and device.key raw32 are
sensitive lab-only credentials outside source checkout; keep directory's
parent independently protected, ACL restricted on Windows, Unix mode0700
dir/0600 files. No credentials in stdout or repo. Device key goes only in
explicit local board provisioning; authority private key stays off MCU.
Do not place bundle in synced folders or share. All files create_new;
existing/partially provisioned directory refuses overwrite. No automatically
repairing/removing host State.

Files:
- main.bin/recovery.bin/backup.bin, main.json/recovery.json, raw64 .sig,
  main.pub/recovery.pub/authority.pub/device.pub.
- inventory.json, binding.bin (32B), journal.json, journal.a/journal.b
  (4096B canonical CRJ1), anchor.bin (56B CTA1).
- state/ desktop FileStore seeded with same canonical anchor/Journal.
- seed.bin (544B) and boot.bin (LE64) plus nvs-anchor.csv. This CSV contains
  **only dedicated ota_anchor partition** namespaces tr4lab/seed,
  tr4lab/device raw key, tr4lab/boot u64 and t4anchor/anchor. Never generate
  or write a default NVS image. Existing default NVS shared network config
  and tr4lab/retain + cfgsha markers remain separate; main A bootstraps
  markers internally, no credentials exported to PC.
- otadata-empty.bin (8KiB erased) and otadata-recovery-new.bin (8KiB,
  seq1/VALID A + seq2/NEW recovery B). The latter is a lab fixture for
  AFTER verified A bootstrap. Never pretend that recovery is VALID before
  device self-test/SDK confirmation.
- Partition-table migration, confirmed boot selection and actual USB
  writes are outside this tool.

Seed layout (little endian, exact lengths, zero padded strings):

0..8 TR4LABS1, 8..73 board[65], 73..138 base version[65], 138..170 base SHA32,
170..178 base sequence, 178..182 base epoch, 182..247 authority pub65,
247..312 main pub65, 312..377 recovery pub65, 377..442 device pub65,
442..458 endpoint IPv4[16], 458..460 port, 460..464 rec bytes,
464..496 rec SHA32, 496..500 main bytes, 500..532 main SHA32,
532..540 boot floor, 540..544 CRC32 preceding bytes. The seed contains no
private keys. C runtime must check current identity/geometry/confirmed
recovery and local boot counter, not merely trust seed assertions.

## Offline NVS image and USB fixture sequence (root operator only)

After explicit provision, generate the dedicated NVS image locally using
the exact installed SDK tool, no connected board needed:

    powershell -File specs/modular-master-ota/transient4-bench/host/prepare-nvs.ps1 -Bundle <private-existing-bundle>

It validates lengths, CRCs, boot and exact CSV, invokes
IDF v5.3.3 components/nvs_flash/nvs_partition_generator/nvs_partition_gen.py
with command from inside bundle directory:

    python nvs_partition_gen.py generate nvs-anchor.csv ota-anchor-nvs.bin 0x6000 --version 2 --outdir .

The script uses installed SDK Python, checks exact 24576-byte output and
presence of exact lab blobs without displaying private material, refuses
overwrite and source checkout. Tested actual SDK generator with unrelated
synthetic bytes, not actual board credentials. Generated NVS image includes
raw lab-only device key; keep private. No default NVS image generated.
Lab USB bootstrap proposal (operator must verify actual image/partition
table and device identity; this host executable never writes USB):

1. Verify actual C6 4MiB and board eFuse MAC. Choose explicit local IPv4
   assigned to the host interface reachable by the lab device and agreed
   unused port; no wildcard/multicast/public exposure or firewall change.
   Provision from actual A/B/recovery app BINs with explicit known synthetic
   backup and boot floor. Use exact C6 bootloader/table artifacts from
   validated SDK build (review its flasher_args; typically 0x0 and 0x8000).
2. Initial USB fixture: A at ota_0 offset 0x10000 (max 0x260000),
   otadata-empty.bin at 0x330000 (0x2000), dedicated
   ota-anchor-nvs.bin at 0x334000 (0x6000), exact bootloader/table.
   Preserve default NVS 0x9000..0xefff and other unrelated partitions.
   Main A reads seed identity and seeds/validates internal retained marker
   and config hash using locally available saved STA/shared config (no
   desktop credential export). Confirm A's actual health and running
   slot. IDF v5.3.3 bootloader set_actual_ota_seq writes seq1 VALID to
   otadata[0] when no factory and initial erased otadata. Verify this
   readback; abort if different.
3. Stage recovery BIN at 0x270000 (max 0xc0000), journal.a at 0x332000
   and journal.b at 0x333000 (each 0x1000), verify exact readback. The
   anchor/seed image was already provisioned at step2: don't rewrite it
   after boot counter or authority progress. Only after confirmed A and
   complete recovery/journal staging, select trial recovery via
   otadata-recovery-new.bin at 0x330000 (exact 0x2000).
   This retains A seq1 VALID as lab fallback and adds B seq2 NEW.
   Source references installed SDK bootloader_support/include/
   esp_flash_partitions.h (entry 32B), bootloader_common_loader.c
   (CRC esp_rom_crc32_le(UINT32_MAX,seq,4)), bootloader_utility.c
   (NEW->PENDING_VERIFY, selection (seq-1)%2), app_update/otatool.py
   (binascii.crc32(seq,0xffffffff)). Test verifies reference CRCs
   seq1=0x4743989a, seq2=0x55f63774. Plaintext lab table only.
4. Boot recovery trial; it must independently verify actual running
   image and geometry/local config, SDK confirm NEW/PENDING as VALID
   only after self-test, increment/commit boot counter and authenticate.
   Run explicit authorized host listener before recovery reaches its
   bounded network attempt; no host command auto-binds. Observe grants,
   MainWriting/MainStaged/MainTrial CAS, actual main readback, selection
   and B healthy/VALID report. Desktop remains MainTrial until follow-up
   authenticated main health authority is implemented.
5. On fault/timeout do not infer completion or rewrite old host/MCU
   anchor. Before MainWriting original A may still exist, after it begins
   no true A/B old-main rollback is promised. No physical power-cut
   guarantee. Lab boot artifacts are not general release OTA instructions.
## Exact lab TCP protocol

Device connects to explicitly provisioned host address. No TLS encryption:
authorization depends on pinned signatures and fresh challenge, confidentiality
is NOT provided; never use real credentials, secret-bearing payloads or
untrusted networks. Authentication prevents arbitrary server/device forgery
but does not by itself prevent an active relay or compromised device.
Mode3 signs exact Current/anchor/plan/request and uses same connection for
TR4RX1 after grant. Independent device-side authority checks still mandatory.

1. Device HELLO204 = magic TR4LAB1 NUL[8], mode u8 (1 grant, 2 advance,
   3 transfer), 7 reserved zero, exact TR4GRT1 request payload188.
   Mode3 only Current; mode2 only MainWrite/MainStaged/MainTrial.
2. Host challenge96 = fresh challenge32 + raw sig64 over domain
   TR4HOST1[8] + exact HELLO204 + challenge32 (total244).
   Device verifies pinned authority signature before sending report.
3. Device report = LE32 body length, canonical TR4DEV1 signed body
   (304 current/grant, 425 prepared MainWrite, 414 MainStaged, 378 MainTrial),
   raw sig64. Host bounds [304,425], parses exact mode lengths and canonical
   booleans/enums, verifies exact request/challenge, reserializes, and passes
   to actual Authority with pinned device signature verification. Unknown
   or stale values fail closed before any grant.
4. Mode1/3 reply = LE32=252 + raw TR4GRT1 grant252. Authority consumes
   nonce durably before signing. Mode1 flushes and clean half-closes.
   Mode3 immediately follows with exact TR4RX1 sender frame on SAME stream
   including original signed manifests/raw signatures and verified main
   payload, then flush+clean half-close. No trailing frame. Host verifies
   backup digest against authoritative journal/source; the signed device
   report binds current journal anchor but doesn't attest separate backup.
5. Mode2 reply = LE32=345 + canonical ACK281 + raw authority sig64 over ACK.
   ACK fields: TR4CAS1 NUL[8], previous request188, challenge32,
   successor record slot1, generation LE64, revision LE32, entire canonical
   successor digest32, journal boot LE64. Only after actual Authority
   validates prepared attested exact alternate sector/Journal::next and
   FileStore CAS + reload. Then host flushes + clean half-close.
   Receiver must verify signed ACK + exact prepared/readback values and
   commit its CTA1 mirror before further mutation. This is not a grant
   for another operation; fresh grant required.
6. For errors no success bytes, connection closes. If send/EOF/ACK fails
   after possible committed CAS, outcome unknown: reauthenticate current
   durable state, don't replay nonce or guess old revision. Bench provides
   no automated mirror reconciliation after ambiguous physical reset.

Logging contains phase, generation/revision/op/mode, result and error kind,
not keys, nonce payloads or configuration values. frame_sent means bytes
sent and half-close, NOT receiver verified/booted. MainTrial is last
supported desktop phase. Healthy main B and release/restore/rollback
are separate future authority phases, not inferred from serial markers.

    transient4-bench-host.exe serve <existing-bundle-dir> <seed-IPv4:port> [--explicit-lab-lan]

Only root bench owner runs physical flash/provision/authorized LAN command
after all images and local network prerequisites are confirmed. No listener
is started by provisioning/building. Process-only host fixture backend is
not safe for a production controller.

## Main confirmation (host-only extension, after physical stage2)

Operation 6 (`MainConfirm`) extends the existing request code without
changing operation 1–5 or their fixture bytes. It is advance-only,
accepts only MainTrial, fresh challenge-signed device proof of running
and selected ota_0 (A slot), confirmed/maintenance state, exact new
image and boot ID strictly greater than journal Recovery boot. Prepared
inactive record must be canonical successor and exact `MainBoot` evidence
(image 36 B, boot 8 B, confirmed 1 B; evidence tag 5, report 423 B).
The authority persists MainConfirmed before issuing signed CAS ACK.
No ordinary grant for this transition. Existing Recovery proof role
is unchanged. Nine authority tests including wrong slot/image/boot,
old nonce and missing/invalid evidence passed. Existing three actual
loopback tests passed with fourth CAS MainConfirmed (revision 8, boot44).
Device-side B client, confirmation recovery after host ACK loss, actual
handoff/restore, and live stage1 remain to be implemented/tested; do not
send a fabricated device report to the actual board authority.

## First-stage host path (loopback only)

`provision-start` takes the same explicit inputs as `provision`, but
seeds only real Prepared rev0 (no fabricated backup/ownership/boot).
Existing `provision` retains the separate stage2-only fixture behavior.
New operations 7 BackupDurable, 8 RecoveryOwn, 9 RecoveryStage,
10 SelectRecovery, 11 RecoveryConfirm, independently pinned live old
main A measurement for phases Prepared..RecoveryStaged, and actual
newer running/selected/confirmed Recovery B for RecoveryConfirm.
Operation 11 is CAS-only, not a grant; boot must exceed prior A boot.
Prepared evidence tags 6..9: Backup bytes+SHA, owned (no payload),
Recovery image bytes+SHA, RecoveryBoot image+boot+confirmed. The signed
CAS remains canonical exact inactive record. The backup file is read and
verified against the durable plan when the service opens; proof of actual
evacuation on the device remains required before ownership.
Mode4 + RecoveryStage grants a distinct TR4RS1 frame only at
RecoveryOwned, with same 48-byte header fields as TR4RX1, two signed
manifest pairs and recovery image instead of main. No writes on host.
Actual local TCP test through all four CAS transitions from rev0 to rev4,
including distinct transfer and premature transfer/wrong backup/role/
stale boot denials. All 4 host tests and 9 authority tests passed.
C device first-stage implementation, actual module backup and physical
first-stage proof are still outstanding. The prepared bundle must boot
old A only; never write the pre-seeded recovery-new OTA fixture for it.

## Synthetic nonempty backup and reclaim

On Prepared with 8192-byte known synthetic fixture only, Mode5+
BackupDurable grants actual upload; exact bounded length/EOF/digest and
fixture comparison before persistent backup-received.bin via sync and
atomic rename. The receipt is only transport progress; durable CAS
independently verifies backup readback. All later operations including
handoff/restore reject absent or mismatched backup. Mode6+RestoreComplete
in Restoring streams the verified stored bytes. Ops12/13/14 Handoff,
RestoreOwn, RestoreComplete, evidence tags10/11/12, report maximum 473.
Five host loopback tests (incl wrong or absent upload, exact nonempty
restore through Complete) and nine authority tests passed; existing
C/Rust legacy transcripts pass. Physical test with both OTA stages,
nonempty backup restoration, two induced software restarts and exact
whole-slot verification is documented in ../main/README.md.
This private lab TCP path may not transmit confidential real module data.
