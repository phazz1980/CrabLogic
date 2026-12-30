# Transient4 authenticated device handshake (disabled lab checkpoint)

This code converges the signed grant, journal reader and actual receiver
provider interface. It does NOT provision a real device identity,
activate network or OTA, or implement an authority transport/CAS
writer. The existing disabled receiver and NULL provider are unchanged.
No physical flash or eFuse operations.

## Exact Rust TR4DEV1 transcript

Matches AuthenticatedDevice::signing_bytes in
crab-update-host/src/transient_authority.rs. Signature raw P256 r||s
over SHA-256 of exact transcript; authority challenge 32 bytes and device
nonce 32 bytes (inside original TR4GRT1 request) are independently
generated. No JSON or extra data. All numbers LE bounds fixed.

| Offset | Bytes | Meaning |
|---:|---:|---|
| 0 | 8 | TR4DEV1 plus NUL |
| 8 | 32 | authority's fresh challenge |
| 40 | 188 | exact pending TR4GRT1 request body |
| 228 | 32 | SHA256 of pinned SEC1 device public key |
| 260 | 4 | measured running recovery image bytes |
| 264 | 32 | measured recovery image SHA256 |
| 296 | 7 | running, selected (app B=2); confirmed, maintenance, authenticated, core and components rights (bool bytes) |
| 303 | 1 | prepared evidence present (0/1) |

Current/no prepared ends at 304 B. Prepared starts at offset 304:
slot (journal A/B), generation LE64, revision LE32, SHA256, proof
generation LE64, ID16, proof revision LE32, evidence tag (2=MainWrite,
3=MainReadback, 4=MainTrial). Tag 2 adds image bytes LE32, digest32,
current boot LE64, running/selected/confirmed; total 425 B. Tag 3 adds
image bytes and digest; total 414 B. Tag 4 alone total 378 B.
Prepared must be exact next inactive slot/revision, same tx, matching
current phase/op and evidence type; write intent measures the recovery
image, not requested target main. Prepared evidence encoding is tested
offline only; actual writer/readback must independently supply evidence.
No prepared evidence is sent by this read-only handshake.

C signing API constructs transcript from local state and verifies raw
signature against provisioned device public key before sending. Device
key distinct from authority/main/recovery, all local pins distinct.
ESP mbedTLS signer obtains an already provisioned key borrowed through
an explicit callback, checks ECDSA 256-bit capability and live hardware
entropy proof, signs using mbedtls_pk_sign, converts DER sequence of
two positive integers to raw 64-byte signature. No embedded keys, no
NVS key import/export, no fallback signer, no toggling radio entropy.
The generic signer self-checks signature against the pinned device key.
Protected device boot/key provisioning and measured report authenticity
are essential, not solved by signature over firmware-supplied values.

## Local preflight and post-connect authenticated read

- The ESP read-only preflight candidate validates all 12 exact partition
  geometries and 4MiB physical/configured flash; requires selected/running
  confirmed VALID ota_1; reads the already initialized NVS CTA1 mirror
  and exact anchored CRJ1 sector; verifies CRC/SHA and phase
  RecoveryReady/MainWriting; verifies saved WiFi STA configuration from
  already initialized default NVS. Secrets never logged/exported,
  transient credential buffers erased. NVS_READONLY, no init/erase/write.
  This is UNTRUSTED local consistency only, not an authority grant.
- Generic adapter has explicit local preflight and post-connect stages.
  Preflight checks no network, observer and external authentication
  aren't invoked. Post-connect rechecks local candidate; provider load
  remains blocked until both stages succeeded. Existing receiver task
  invokes its load before WiFi; that task is **not wired to this adapter**.
  Future runtime must split candidate checks before WiFi from authoritative
  load after opening the separately authenticated authority channel.
- Handshake observes current local state/rights, generates one device
  nonce, checks authenticated authority transport to pinned authority
  before sending the request, accepts exactly 32 nonzero challenge
  bytes (reject immediately repeated host challenge), re-observes
  local state, signs only matching transcript. Re-checks monotonic
  30-second challenge deadline before network, signing and verification.
  After exact 252-byte reply and clean frame-end, re-observes local
  state/pins; exact bound-state grant verification consumes session.
  No implicit reconnect/ retry, no proof from mere echo, no network
  without safe local preflight. Generic abstract IO must enforce actual
  authenticated transport and frame bounds; fake IO only here.
- Adapter returns actual tr4_device_provider callbacks. Its load obtains
  Current grant, then invokes locally verified snapshot callback and
  checks tx/rev/id/phase/binding/key roles/board identity and rights.
  That callback must read/authenticate journal against authority grant
  anchor and independent local boot/plan evidence under the exclusive
  provider lock. External grant is not atomic CAS proof. Endpoint and
  all mutation/select callbacks deliberately return false. Actual
  tr4_receive successfully receives/validates synthetic signed frame
  and then fails TR4_RX_JOURNAL before begin/write/select; missing
  authority fails TR4_RX_POLICY before mutation. No production provider
  installation or bootloader gate activation.

## Interoperability and no-write tests

From repository root, Rust host fixture generation:

    $env:TR4_GRANT_FIXTURES='X:\workspace\.m\t4-grants'
    cargo test --locked --offline -j1 -p crab-update-host --test transient_authority golden_device_attestation_transcripts

Generator in crates/crab-update-host/tests/transient_authority.rs uses
actual Rust transcript, signed Plan, synthetic journal/anchors and
authority. Synthetic device key scalar [10;32] only in host test code,
never linked in ESP. Device challenge 0x66*32, nonce 0x55*32; current
boot43 for Current, boot42 for prepared variants to match actual
canonical successor journals. Rust signatures in fixtures and independent
CNG signatures over matching C bytes are both verified. C output
signatures are nondeterministic and saved to scratch .m only.

MSVC Developer Command Prompt at repository root:

    cl /nologo /std:c11 /W4 /WX /TC /Ispecs/modular-master-ota/transient4-authority /Ispecs/modular-master-ota/transient4-manifest /Ispecs/modular-master-ota/transient4-receiver /Ispecs/modular-master-ota/transient4-receiver/main /Ispecs/modular-master-ota/transient4-grant /Fo.m\ /Fe.m\handshake-test.exe specs/modular-master-ota/transient4-handshake/handshake.c specs/modular-master-ota/transient4-handshake/test.c specs/modular-master-ota/transient4-authority/authority.c specs/modular-master-ota/transient4-grant/grant.c specs/modular-master-ota/transient4-receiver/receiver.c specs/modular-master-ota/transient4-receiver/hash_windows.c specs/modular-master-ota/transient4-manifest/manifest.c specs/modular-master-ota/transient4-manifest/crypto_windows.c /link bcrypt.lib
    .m\handshake-test.exe specs/modular-master-ota/transient4-handshake/fixtures specs/modular-master-ota/transient4-authority/fixtures specs/modular-master-ota/transient4-receiver/fixtures-large .m/t4-grants

All four C transcript bodies byte-identical to Rust fixtures and both
CNG+Rust signatures verify. Negative assertions: wrong prepared
revision/tx/slot/kind/boot/digest/image size; mutated request anchor,
unconfirmed recovery, device/authority role collision; absent authority,
invalid challenge length/zero, wrong nonce grant, bad signature, short/
long/trailing grant, current state or key changed before/after signature,
expiry, denied signer, failed preflight and altered snapshot.
No network/auth/sign before local safe preflight or if authority absent,
and actual receiver denied before erase/write/select. /W4 /WX passed.
Then Rust cross-verifies C-generated .body and .sig:

    $env:TR4_C_ATTEST_FIXTURES='X:\workspace\.m\t4-grants'
    $env:TR4_GRANT_FIXTURES='X:\workspace\.m\t4-grants'
    cargo test --locked --offline -j1 -p crab-update-host --test transient_authority golden_device_attestation_transcripts

Passed (1 test, 7 filtered). Binary fixture .gitattributes -text -diff
preserves exact bytes. Only public test keys/signed fixture bodies linked
in host test harness, no fixture in ESP link.

## ESP32-C6 incremental link (not clean-room build)

From root, prior .m/tvr6 disabled receiver build and preceding
authority/grant objects:

    $py = '.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts/python.exe'
    & $py specs/modular-master-ota/transient4-authority/compile_measure.py
    & $py specs/modular-master-ota/transient4-grant/compile_measure.py
    & $py specs/modular-master-ota/transient4-handshake/compile_measure.py
    & $py specs/modular-master-ota/transient4-handshake/link_measure.py

Exact prior ESP-IDF 5.3.3 C6 compile/link settings and SDK elf2image
arguments, force-link all three modules plus prior receiver. No source
changes to previous staged firmware, no gate use. New outputs .m/tvh6.
Actual ELF contains tr4_device_body, tr4_device_sign,
tr4_handshake/provider_init/provider_preflight/provider_post_connect,
tr4_esp_preflight_candidate, tr4_esp_sign_digest, mbedtls_pk_sign,
and original NULL tr4_device_trusted_provider. Valid image checksum
and validation hash.

| Item | Bytes | SHA256 |
|---|---:|---|
| App BIN | 729776 | 7512b30960bb3b3b77c30f8c781e21224b85c83fa1a072cd7b615bbb5fcedbc8 |
| ELF | 8393540 | 4ff871871739b16f9efd7d5ec5e90bb9bca9bbf7684bef9fc7b676b71ce25acb |
| Map | 6443939 | c85b7dc542b4a158f55da2692afa381aa5b40d380dbcb59fb2561abd25537652 |

Previous grant 724160 B, added 5616 B, 768KiB temporary slot reserve
56656 B (7.2%). Same SDK config SHA
b093ad3ea0695e18f238364dceaf88b78aa42d7926fae5193791b7fda1feb5bf.
Compiler static stack: tr4_handshake 2480 B, provider_load 544 B,
tr4_device_body 272 B, tr4_device_sign 80 B, esp_sign 160 B,
esp_preflight 1264 B plus fixed 4096 B caller scratch. Crypto/library
stack and runtime high-water not measured.

## Remaining for isolated physical board lab

Actual main-to-recovery migration and partition lease/backup (can use
disposable fixture data on expressly authorized test board), USB initial
provisioning with correct partition table, separately generated per-board
device key + authority/image role keys, real framed authenticated
authority challenge-response transport (including host authentication to
device, not just device signature), trusted observation and exact
journal writer/independent atomic CAS/mirror reconciliation,
recovery/main health/boot confirmation and restored normal operation.
Secure boot/physical rollback remains a separate production requirement.
No physical/live tests, no actual device credentials, no eFuse, no gate.

Main-confirmation extension: tag 5/operation 6, actual measured selected
and running app A (target main), fresh newer boot, image bytes/SHA and
confirmed flag, 423-byte body. This operation is signed CAS-only; a
plain grant cannot confirm the main. Current can attest A in MainTrial
or MainConfirmed for exact prepared-record reconciliation. Old four
Recovery transcripts remain unchanged. New CNG/Rust fixture parity
verified body and signatures both directions including exact successor
CRJ1 SHA. Generate new fixture with `TR4_CONFIRM_FIXTURE_DIR` set to an
isolated folder and run `cargo test -p crab-update-host --test
transient_authority main_confirmation_requires_new_valid_main_and_exact_prepared_evidence`;
add `/Ispecs/modular-master-ota/transient4-lab-recovery` and
`specs/modular-master-ota/transient4-lab-recovery/journal.c` to the above
MSVC compile, pass that folder as fourth test argument, repeat Rust test
for reverse C signature verification. Physical B confirms over Wi-Fi;
see `../transient4-bench/main/README.md`. No reclaim implemented here.
