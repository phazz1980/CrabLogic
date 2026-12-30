# TR4RX1 host frame sender (offline integration checkpoint)

Implemented in crates/crab-update-host/src/transient_frame.rs, using
the already verified transient recovery Plan and Journal rather than a
raw caller-supplied manifest or arbitrary flash command. No socket,
endpoint, credentials, device identity provisioning, runtime transport
or production trusted provider is implemented. Ordinary direct/TLS,
USB and MQTT routes remain on their existing independent update type;
this function cannot hand them a transient Plan. Do not use the disabled
C recovery receiver on real hardware.

## API and trust boundary

transient_frame::send(stream, plan, expected_journal, sources) accepts
an immutable Plan authenticated against two independent trusted signing
keys, a current Journal bound to that exact plan, and existing rewindable
main/recovery/backup Sources. C6 exact geometry only: 4 MiB target,
ota_0 at 0x10000/0x260000, ota_1 at 0x270000/0xC0000. Actual ESP adapter
requires main image size multiple of 16 bytes, so host rejects unaligned
payloads even though the pure C callback receiver can handle smaller
synthetic frames. Manifest <=32KiB each, fixed 64B signatures, signed
main size nonzero and <=0x260000. Recovery size <=0xC0000. Expected
transaction generation/id nonzero, phase RecoveryReady or MainWriting
only and adequate remaining revision counter space (+3 or +2).

Before authentication or first frame write the sender rewinds all
sources, copies main image into a bounded host-owned buffer
(max 2,490,368 bytes plus one byte trailing check), checks exact signed
length/SHA256, independently verifies recovery and backup SHA256/length,
and rewinds all inputs even after failure. Immutable plan contains the
*original signed JSON bytes* and signatures (no reserialization). The
same verified main snapshot is transmitted, not a second file read after
validation. Shared file changes during authentication cannot alter body
bytes already verified.

AuthorizedStream extends std::io::Write and requires
authenticate_recovery(plan, expected_journal) and finish_write(). A real
implementation MUST independently verify a fresh authenticated peer
identity and challenge bound to this SAME receiver stream, not take
remote self-assertions as authentication. Transport/control channel and
freshness protocol are intentionally not provided. C receive stream
expects frame immediately; auth must be designed outside this raw
framing and not inject unknown bytes.

AuthenticatedRecovery is trusted backend output: exact board ID,
current authenticated durable Journal equal to expected (including
binding/generation/tx/revision/backup), generation floor, and live
Proof with exact tx/revision, expected recovery SHA/size, current
monotonic boot ID at least journal boot ID (nonzero), running/selected
slot B/B, confirmed recovery, maintenance, authenticated core AND
component rights, independently verified durable backup identity. Sender
checks all of these. In RecoveryReady it also verifies the pure
MainWriteIntent transition but does NOT persist it: the C provider
commits MainWriting before erase and checks the returned revision.
An already MainWriting retry uses its exact live revision without a
second initial write transition.

Public API does not expose a raw frame builder that bypasses auth or
payload checks. The trust trait cannot itself prove cryptographic
freshness: a fake implementation is used only in host tests. Missing
or stale proof, invalid plan/phase/revision/floor/role/backup, corrupt or
short/long source, seek error or malformed size stops before any
TR4RX1 frame writes. Real receiver independently verifies all signed
manifest/binding/rights/phase and current device authorization, never
accepts header as authorization. No host statement substitutes for
device journal or boot evidence.

## Frame and completion semantics

Exact C receiver contract, little endian, no extra bytes:

| Offset | Field |
|---:|---|
| 0..7 | TR4RX1 followed by two NUL |
| 8..11 | Main manifest byte length |
| 12..15 | Recovery manifest byte length |
| 16..19 | Main image byte length |
| 20..27 | Transaction generation |
| 28..43 | Transaction ID |
| 44..47 | Exact current input journal revision |

Body is raw main JSON, 64B main signature, raw recovery JSON, 64B
recovery signature, exact main image. No recovery image, backup,
configuration, key, credential or trailer is included. Main body
(and other blocks) are written in chunks <=2048 via Write::write_all.
Valid partial writes and Interrupted handled by std. After all bytes
flush then finish_write performs clean sending-side EOF (half-close),
no trailer. On write/flush error do not request successful half-close;
a half-close error is likewise an error. On any I/O failure receiver
state is ambiguous, including possible body delivery/commit despite
sender error. Discard failed stream, re-authenticate and query durable
receiver journal before deciding whether retry is lawful. No implicit
success for failed transfer.

FrameSent reports only bytes handed to transport and sending-side EOF,
plus input revision and *expected* trial revision if receiver does all
legal transitions. It DOES NOT confirm receiver success, completed
flash/readback, staged/trial state, main boot or health. Production
adapter must reload trusted journal/boot reports and reconcile exact
transaction and reached phase. RecoveryReady input revision r becomes
r+1 MainWriting, r+2 MainStaged, r+3 MainTrial. MainWriting input r
becomes r+1 MainStaged, r+2 MainTrial; actual C provider verifies these
advances. This framed receiver is a multi-transition action; a real
coordinator backend cannot blindly call generic single-step CAS after
it, must reconcile receiver-authenticated committed transitions instead.
Transport peer authentication, authorized endpoint, durable protected
provider, deadlines and hardware power-cut tests remain required.

## Offline verification

From repo root, TEMP/TMP on D:, one job:

    $env:CRAB_TR4_FRAME_FIXTURE_OUT='X:\workspace\.m\sender.frame'
    cargo test --locked --offline -j1 -p crab-update-host --test transient_frame
    cargo check --locked --offline -j1 -p crab-update -p crab-update-host --all-targets
    cargo test --locked --offline -j1 -p crab-update -p crab-update-host
    cargo clippy --locked --offline -j1 -p crab-update -p crab-update-host --all-targets
    cargo fmt --check -p crab-update -p crab-update-host

The optional env var writes exact **synthetic fixture only** from the
golden Rust test; no user snapshot or device payload is exported.
Six tests exercise checked-in P256 signed large fixture (escaped
noncanonical JSON), bit-exact C frame, valid short/interrupted writes,
main-writing retry revision, bad payload/trailing/corrupt backup or
recovery, wrong signed plan, stale generation/revision/role/rights/
boot proof and overflow rejection, failed partial/zero/flush/half-close,
and main file changed after verified snapshot (TOCTOU prevention).

Optional cross-language check using actual C receiver and CNG/BCrypt
crypto in x64 MSVC developer prompt (create .m/tr4-frame-c first):

    cl /nologo /std:c11 /W4 /WX /TC /Fo.m\tr4-frame-c\ /Fe.m\tr4-frame-c\receiver-test.exe /I specs/modular-master-ota/transient4-manifest specs/modular-master-ota/transient4-manifest/manifest.c specs/modular-master-ota/transient4-manifest/crypto_windows.c specs/modular-master-ota/transient4-receiver/receiver.c specs/modular-master-ota/transient4-receiver/hash_windows.c specs/modular-master-ota/transient4-receiver/test.c /link bcrypt.lib
    .m\tr4-frame-c\receiver-test.exe specs/modular-master-ota/transient4-manifest/fixtures specs/modular-master-ota/transient4-receiver/fixtures-large .m

The C host test optional third directory loads sender.frame, compares
all bytes against its own independent frame builder, then invokes
actual tr4_receive on exact Rust sender output with existing C fake
storage and real signature/SHA verification. Actual output 7263 bytes
SHA256 f213d82267564b6e7db734c222327c08a1b20f3b3e6bbae0ce9a8320a76143b9,
identical and accepted; 6144-byte main body, three 2048-byte writes
and three readbacks, journal trial and generic tests passed. Only test.c
extended; device receiver/provider files unchanged. No real network,
physical flash or boot behavior tested.

Final full locked/offline Rust suite: **54 passed, 1 ignored** (existing broker
integration); all-targets cargo check, Clippy and fmt check passed, only
existing unrelated Crab-Tauri duplicate-bin manifest warning. Focused
sender tests 6/6; actual C rebuild with MSVC /W4 /WX and acceptance of
regenerated Rust frame passed, exact SHA unchanged.
