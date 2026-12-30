# Transient4-v1 integrated signed recovery receiver (disabled lab checkpoint)

This replaces the CTR1 measurement path in a **new isolated C6 build**.
It links the shared NVS configuration reader, exact signed Rust JSON
manifest verifier, framed receive transaction, streaming SHA/readback
and real ESP-IDF OTA storage adapter in one path. No production trust
provider or public command is implemented. No executable can authorize
a remote update in this checkpoint: the volatile receiver_enable gate
defaults to zero AND the linked strong provider returns NULL.
No real keys, endpoint, credentials, signing key, synthetic public key,
or fixture payload is embedded in the device binary. No live network,
hardware flash or boot test is performed.

## Frame contract

All integers little-endian; one TCP stream per attempt; no multiplexing.
The exact signed JSON bytes must be preserved, not reserialized. Header
fields are untrusted and must match local journal/policy and signed data.
The 48-byte header is:

| Offset | Field |
|---:|---|
| 0..7 | ASCII TR4RX1 followed by two NUL bytes |
| 8..11 | Main manifest byte length, 1..32768 |
| 12..15 | Recovery manifest byte length, 1..32768 |
| 16..19 | Main image byte length, 1..0x260000, exact signed size |
| 20..27 | Transaction generation (nonzero u64) |
| 28..43 | Transaction ID (16 bytes, not all zero) |
| 44..47 | Exact trusted current journal revision (u32) |

Body: main raw JSON, 64-byte main P256 raw signature, recovery raw JSON,
64-byte recovery P256 raw signature, exact main image bytes and clean EOF.
There is no unauthenticated alternative, no legacy CTR1 path, no
network-provided trust key, no fallback on parser/signature failure.
Header lengths bounded before allocation and individually read;
no length sums from wire are used to index buffers. Reject stale or
zero transaction identity, invalid bounds, partial signatures or
expired read. Trailing bytes after the exact signed image length or
missing EOF are failure, not success. The TCP connection is plaintext,
not confidential or transport-peer-authenticated; signed payload
authenticity and the trusted local provider are still mandatory.
Production transport/authentication/pairing policy remains unwired.

## Receiver flow and provider boundary

receiver.c is pure portable C with explicit IO and trusted backend
callbacks (receiver.h). Before any erase/write:

1. Parse/check header and match a fresh trusted local snapshot: original
   inventory, independently pinned distinct main and recovery signer
   keys, independently validated journal binding and exact tx/revision;
   phase must be RecoveryReady or MainWriting.
2. Read both bounded manifests and signatures. tr4_authorize_pair
   verifies exact raw bytes and target/base/roles/replay/ABI/geometry
   policy and the independently trusted expected journal binding.
   Match exact main payload length to the signed value.
3. Allocate fixed stream buffer and initialize incremental SHA256.
   If deadline expired, refuse. The backend must confirm a durable
   MainWriting transition before begin. From RecoveryReady revision
   goes +1; an idempotent retry already at MainWriting stays at same
   revision. No revision overflow (reserve enough increments for the
   whole sequence). Compare returned tx generation/ID and exact
   revision; a stale response or refusal cannot start erase.

Then stream the signed number of bytes in chunks <=2048 to the
inactive app; hash each chunk, and require exact body + clean EOF +
digest match before SDK image validation. The storage adapter
must complete SDK esp_ota_end and read back the exact bytes with
another SHA256 stream before staged evidence. After readback,
record_staged must durably commit MainStaged (+1 revision),
permit_trial must durably commit MainTrialIntent (+1); matching
generation/ID/revision checked at each. Only then select_main
may apply SDK boot selection after independently rereading
durable trial evidence. Any failure after begin attempts abort,
never selects on bad stream, digest, readback, image or journal;
a provider/SDK selection failure may be ambiguous and
requires hardware/journal reconciliation before retry. The receiver
does not reboot and has no implicit success on interrupted or
ambiguous selection.

The contract assumes a trusted local provider with exclusive
storage/boot ownership. DeviceStorage/monotonic journal/evidence
implementation is NOT supplied: main/provider.h defines the only
local interface and main/provider.c returns NULL, rather than a
fake or permissive authorization method. If replaced in future,
the provider must verify the physical journal generation/floor and
all role keys independently, commit each phase via trusted CAS
and reread, bind exact image and actual confirmed running boot ID,
enforce exclusive maintenance and no stale selection, and provide
an authorized endpoint. It must not infer evidence from remote
frame assertions. Host Rust coordinator must use the exact tx/revision
and raw package frame; an offline Rust host sender and cross-language
test are described in [host-frame.md](host-frame.md). No production
transport is connected here.

## ESP adapter

main/device.c directly uses the prior shared config C reader and
signed JSON verifier, no legacy fixture include. It validates configured
and physical 4 MiB, exact candidate transient4-v1 partition table names/
types/offsets/sizes/flags and count. Requires running/boot==ota_1 with
ESP_OTA_IMG_VALID already confirmed, next update partition==ota_0.
It does NOT confirm recovery; real health/transaction evidence must
come first. Every begin/selection and durable phase adapter rechecks
layout/active slot. Images and writes must be aligned to 16 B,
sequential and bounded by main slot; ESP SDK functions
esp_ota_begin/write/end, esp_partition_read, esp_ota_set_boot_partition
are real. No separate factory partition or old-main rollback claim.
Readback is directly from the inactive partition, not buffered network
data. On SDK failure abort an allocated active handle and preserve
journal/boot selection rather than falsely reporting success.

A provider must exist and independently load an eligible local
journal before any network connect. Only then the saved CRC1 station
record is read from existing default NVS, with DHCP/static IPv4
support and Wi-Fi RAM-only driver settings, no MQTT or AP.
Nonblocking TCP connect bounded at 10 sec, individual reads have
10 sec socket timeout, whole receive has 300 sec deadline (checked
before/after reads; a single call may run up to its socket timeout).
No fire-and-forget read/erase loop. Single disabled task has dedicated
16 KiB stack; no runtime stack/heap claims. Two input manifest allocations
bounded to 64 KiB total plus policy/plan, freed before payload;
one 2048-byte chunk + SHA context for stream/readback. Crypto backend
may need dynamic ECP heap; runtime low-memory/power-cut cases not tested.
No secrets logged; generic result code only. Provider stub refuses even
if the disabled gate were forced. Do not enable until actual provider,
safe boot handling, authenticated transport and hardware tests exist.

## Offline tests

Windows host fake IO/backend exercise the actual receiver.c with real
BCrypt streaming SHA and existing actual CNG P256+strict Manifest parser.
Fake storage/SDK finish models callbacks only; no physical NVS/flash
or actual ESP image is validated here. Rust-generated synthetic signed
vectors are used, not fixture keys in device image. Existing small vectors
from transient4-manifest, and an independent 6144-byte non-executable
synthetic payload fixture in fixtures-large generated by actual Rust
Plan::authorize and Journal::begin with exact signed bytes. Scoped
.gitattributes avoids line ending conversion of all fixtures.

From repository root:

    cargo +stable run --offline --locked --manifest-path specs/modular-master-ota/transient4-receiver/golden-rust/Cargo.toml --target-dir .m/tmfixture -- specs/modular-master-ota/transient4-receiver/fixtures-large

Then x64 MSVC developer prompt (same root):

    cl /nologo /std:c11 /W4 /WX /TC /Fo.m\ /Fe.m\transient4-receiver-test.exe /I specs/modular-master-ota/transient4-manifest specs/modular-master-ota/transient4-manifest/manifest.c specs/modular-master-ota/transient4-manifest/crypto_windows.c specs/modular-master-ota/transient4-receiver/receiver.c specs/modular-master-ota/transient4-receiver/hash_windows.c specs/modular-master-ota/transient4-receiver/test.c /link bcrypt.lib
    .m\transient4-receiver-test.exe specs/modular-master-ota/transient4-manifest/fixtures specs/modular-master-ota/transient4-receiver/fixtures-large

Both pass. Test results: complete happy path and idempotent retry;
exact 3 x 2048-byte chunk transfer and flash readback; short-fragment
7-byte wire reads; malformed lengths (including >32KiB and slot max),
signature mutation/truncation, wrong role key, stale tx ID/generation/
revision/binding, revision overflow, authorization fail/stale and early
deadline all leave begin/write/select untouched. Mid-second-chunk
partial write, first chunk failure, begin failure, finish failure,
corrupt readback vs signed digest, failed readback, staged and trial
refusal/stale response never select and call abort. Short body, extra
body, deadline halfway and incorrect image digest also never finish/
select. Select callback failure returns error, no fabricated success.

## C6 build

    & .\specs\modular-master-ota\transient4-receiver\build.ps1

ESP-IDF 5.3.3, same C6 candidate layout and rollback flag, isolated
.m/tvr6, one build job, temp D:. No flash command. Final build successful, no warnings/errors.

**App BIN 718,640 B (701.80 KiB)**, +4,592 B vs previous additive
manifest fixture 714,048 B; remaining in 786,432 B (768 KiB) temporary
slot **67,792 B (66.20 KiB, 8.62%)**. This measures the new integrated
receiver alone, not multiple linked receiver fixtures. It does not include
the future actual device journal/authority provider. IDF static flash
code 609,472 B, static DIRAM 130,533 B, total image before padding
718,533 B. Actual GCC -fstack-usage: receiver_task 976 B,
tr4_receive 368 B, read_socket 32 B, layout_ok/inactive_main 48 B
each. With previous pure parser nested call chain ~3104 B, the
static receiver path estimate is ~4448 B before libc/SDK/crypto
stack. Dedicated 16 KiB task stack is a measured-code starting
point only; runtime stack/heap tests are mandatory.

| Artifact | Size bytes | SHA-256 |
|---|---:|---|
| .m/tvr6/crab_transient4_receiver.bin | 718,640 | 9182d201142e0ea41cb30222a7a46a102d25034f6a2336d362c3e707c7613467 |
| .m/tvr6/crab_transient4_receiver.elf | 8,296,300 | c2eb305401737158bde15424a816c62f6fef96eeaeab65fd064afc57666d4154 |
| .m/tvr6/crab_transient4_receiver.map | 6,422,158 | c3c7ffa97fc12b1101c3fab8d753009664ecbb8989c627f89b52468740544b6c |
| .m/tvr6/sdkconfig | 56,566 | b093ad3ea0695e18f238364dceaf88b78aa42d7926fae5193791b7fda1feb5bf |
| .m/tvr6/bootloader/bootloader.bin | 23,440 | 951ba075c834080de959ed627e0cafea0f31983f6a2d1b9939335ad3a7e2557a |
| .m/tvr6/partition_table/partition-table.bin | 3,072 | 4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c |

App and bootloader checksum/validation hash verified via esptool.
Bootloader effective sdkconfig.h contains CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=1
and CONFIG_ESPTOOLPY_FLASHSIZE_4MB=1. Effective SDK config and partition
table are byte-identical to the previous C6 transient candidate, SDK
snapshot retained as sdkconfig.measured.esp32c6.

ELF nm proves tr4_receive, tr4_parse, tr4_authorize_pair, tr4_verify_p256,
mbedtls_ecdsa_verify, tr4_hash_start/update/finish, crab_config_load,
apply_saved_ipv4, esp_ota_begin/write/end/get_state_partition/
set_boot_partition, esp_partition_read, lwip_socket/connect/recv/select.
receiver_enable is zero-initialized BSS. Disassembly of
tr4_device_trusted_provider is literally li a0,0; ret (NULL).
No old fixture symbols, MQTT/HTTP/TLS symbols; BIN does not contain
CTR1, CRR1, synthetic new main, synthetic recovery, test-board strings.
Actual TR4RX1 frame magic present. Cross-compiler syntax checks pass.
Build log .m/transient4-receiver-c6-dot.log, Rust large fixture log
.m/transient4-receiver-rust-dot.log and terminal MSVC test results.

This is an integrated compile and model-test checkpoint, not a
deployable recovery: trusted provider, journal/boot authority,
authorized host transport and physical hardware/power-cut tests
remain required. No gate changed, no physical board or network used.
