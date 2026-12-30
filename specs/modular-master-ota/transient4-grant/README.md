# Independent desktop authority grant (lab foundation)

This checkpoint implements C verification of a narrowly scoped, signed
desktop authorization. It is not a production authority provider, device
authentication transport, protected storage implementation, or OTA endpoint.
The existing receiver still returns NULL for its trusted provider and
the default device gate remains zero.

## Exact binary contract with Rust issuer

252 bytes total: 188 original payload bytes + 64-byte raw ECDSA
P-256 signature (r||s, signer and verifier SHA-256 over exact payload
bytes). No PEM, ASN.1, JSON, or canonicalization. Exact size, no trailing.
The third authority public key (65-byte uncompressed SEC1) is independently
pinned locally, different from both image signing keys. No key is accepted
from the reply. Provisioning must establish trust outside unverified or
rollbackable flash. No provisioning code or real keys here.

| Offset | Bytes | Value |
|---:|---:|---|
| 0 | 8 | TR4GRT1 followed by NUL |
| 8 | 1 | Operation (below) |
| 9 | 1 | journal record slot A=1/B=2 (not app slot) |
| 10 | 6 | zero reserved |
| 16 | 8 | generation, LE64 |
| 24 | 4 | revision, LE32 |
| 28 | 16 | transaction ID |
| 44 | 32 | authoritative full 4096-byte journal SHA256 |
| 76 | 32 | signed plan binding |
| 108 | 32 | SHA256 of exact UTF-8 board identity |
| 140 | 8 | current authenticated local boot identity, LE64 |
| 148 | 32 | fresh device nonce |
| 180 | 8 | journal's last authenticated boot identity, LE64 |
| 188 | 64 | ECDSA signature |

Operation mapping (request binds **current** journal phase/revision):

1. Current read: RecoveryReady, MainWriting, MainStaged or MainTrial.
2. MainWrite: RecoveryReady or same transaction MainWriting retry.
3. MainStaged: MainWriting.
4. MainTrial: MainStaged.
5. SelectMain: MainTrial; independent fresh grant after durable trial intent.

No implicit privilege expansion. For write, readback, trial selection and
other mutations, the actual ESP storage and signed-image checks remain
mandatory, along with the independently authorized legal transition.
A grant proves permission for one named operation, not that the
transition committed or the device actually wrote/validated data.
A separately authenticated CAS must commit the exact inactive record
SHA/slot/tx/revision following real readback. The newly committed anchor
must be independently confirmed before proceeding. C does not yet
implement that writer or the authenticated transition exchange.

## Single-use challenge

One RAM-only session per serialized provider context, initialized zero
once per boot, cannot be serialized, restored or copied. Begin refuses
an outstanding challenge, generates a 32-byte nonce through the trusted
hardware entropy source, rejects all-zero or immediate repeat, saves
expected exact body and local phase, pins and monotonic deadline
(30 seconds). Cancellation preserves the previous nonce to detect an
immediate faulty RNG repeat. The independent issuer durably remembers
consumed nonces before signing; this is stronger than one local
previous-nonce check. Device refuses all replay after success/failure;
any verification attempt consumes the current challenge even when
malformed, wrong signature, stale or expired. No request replacement.
Caller re-reads current expected plan/anchor/operation/pins under the
same exclusive lock; verifier compares them and the exact signed reply
with the pending body. No time synchronization or wall-clock claim.
Clock rollback within a pending lifetime and expiration deny access.

ESP wrapper calls esp_fill_random only if trusted caller has independently
confirmed a live hardware entropy source (e.g. active Wi-Fi RF, not
merely driver initialized); this checkpoint does not implement that
proof or enable ADC/bootloader entropy. No fallback PRNG. esp_timer
provides local monotonic time. The actual firmware boot identity and
fresh authenticated device request need a protected device identity
and transport. A host that signs arbitrary echoed request data would
be unsafe. The issue side must independently authorize running/selected
confirmed recovery image, maintenance, rights, signed plan, board and
current durable anchor, reject stale nonce/boot, and durably consume
nonce before signing. See crab-update-host transient_authority.
No transport or external desktop storage is linked here.

Security boundary: rollbackable NVS/flash cannot independently protect
the anchor, firmware trust roots, or device authentication keys. This
architecture assumes trusted executable code, authenticated provisioning
and an independently durable protected authority above MCU flash. An
attacker able to replace the receiver or pinned authority key defeats
the C verifier unless device boot integrity protects it. A disconnected
or unavailable authority, invalid mirror or lost state fails closed;
there is no offline downgrade bypass. Power loss during independent
CAS and mirror write requires separately verified recovery, not blind
rewrite or re-provisioning. Secure boot and key lifecycle, physical
rollback resistance, authenticated transport and real durable service
must be addressed before activation. No eFuse, flash or network use.

## Measurement (incremental link, not clean build)

From repository root, prior verified .m/tvr6 receiver build and
transient4-authority two C objects under .m required:

    $py = '.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts/python.exe'
    & $py specs/modular-master-ota/transient4-authority/compile_measure.py
    & $py specs/modular-master-ota/transient4-grant/compile_measure.py
    & $py specs/modular-master-ota/transient4-grant/link_measure.py

Uses exact ESP-IDF 5.3.3 C6 generated flags and original SDK elf2image
arguments, adds both reader and grant object pairs and forces their
entry symbols into existing disabled receiver link. Writes .m/tvg6
only, no modification to prior receiver/authority BIN. Neither reader
nor grant call is activated by gate.

| Item | Bytes | SHA256 |
|---|---:|---|
| App BIN | 724160 | 2afcb5e67e19ad616456ca28e14ee5a0419ecca9210b062aa91017f3c0d5bb57 |
| ELF | 8348712 | 608195ac7229dcb412df2803eaec84cd647c8d2ea8ea5ffbb59d5cd97314c6ed |
| Map | 6434012 | f663cdbde2da49b6ac5e9572fa55c481b91f96c6226bdecec8d0d6cb496ea3d8 |

App checksum and validation hash valid. Previous authority reader
722560 B; added grant 1600 B; 768KiB temporary ota_1 leaves 62272 B
(7.92%). Same SDK config SHA
b093ad3ea0695e18f238364dceaf88b78aa42d7926fae5193791b7fda1feb5bf.
Compiler static stack: tr4_grant_begin 48 B, tr4_grant_verify 288 B,
ESP wrappers 32 B each; actual crypto backend depth and runtime stack
not measured. Session stores only bounded body/public key, local phase,
nonce/deadline. No private keys in firmware.
The linked ELF contains tr4_grant_begin/verify/cancel,
tr4_esp_grant_begin/verify, esp_fill_random, esp_timer_get_time,
tr4_verify_p256, tr4_esp_protected_reader, and
tr4_device_trusted_provider. Prior images unchanged. No physical RNG,
boot, network, power-cut or protected provider test.

## Actual cross-language synthetic fixture tests

From repository root, PowerShell with normal Rust host tools:

    $env:TR4_GRANT_FIXTURES='X:\workspace\.m\t4-grants'
    cargo test --locked --offline -j1 -p crab-update-host --test transient_authority golden_grants_against_existing_c_journal_fixtures

Generator: crates/crab-update-host/tests/transient_authority.rs.
It calls actual Rust Authority issue with an in-memory synthetic
exclusive durable store/transport, real signed Plan and exact
CTA1/CRJ1 fixtures for each phase. Synthetic authority key scalar
[9;32]; role image keys are the existing manifest synthetic keys.
No real secret. Each of five valid independent fixture stores emits
nonce [0x55;32], local boot 43, journal boot 42. The test deliberately
signs 12 invalid payload variants with the same authority private key
outside the issuer, specifically to verify the C bound-state checks;
the real issuer does not authorize these malformed requests.
Only public key and signed grants are saved here, not private keys.
Signatures are deterministic and all binary fixtures are marked
-text -diff in .gitattributes.

MSVC Developer Command Prompt at repository root:

    cl /nologo /std:c11 /W4 /WX /TC /Ispecs/modular-master-ota/transient4-authority /Ispecs/modular-master-ota/transient4-manifest /Ispecs/modular-master-ota/transient4-receiver /Fo.m\ /Fe.m\grant-test.exe specs/modular-master-ota/transient4-grant/grant.c specs/modular-master-ota/transient4-grant/test.c specs/modular-master-ota/transient4-authority/authority.c specs/modular-master-ota/transient4-receiver/hash_windows.c specs/modular-master-ota/transient4-manifest/crypto_windows.c /link bcrypt.lib
    .m\grant-test.exe specs/modular-master-ota/transient4-grant/fixtures specs/modular-master-ota/transient4-authority/fixtures specs/modular-master-ota/transient4-manifest/fixtures

All five actual Rust issuer operations accepted with exact locally
constructed bytes, and replay refused. Twelve signed invalid body
variants independently verify cryptographically with BCrypt then
fail exact C comparison (operation, slot, reserved, generation,
revision, tx ID, journal SHA, binding, board, current boot, nonce,
journal boot). Additional assertions cover incorrect valid curve role
key, signature tamper, pins identical, stopped/repeated/zero nonce,
nonce-source failure, clock before start/expiry/overflow, duplicate
outstanding challenge, cancellation, old reply versus new nonce,
local board/key/revision/boot/phase changed, invalid op/phase, and
null/truncated/trailing reply. Every failed attempt consumes challenge.
All CNG tests passed with /W4 /WX. No test fixture or private key
is linked into the disabled ESP32-C6 image.
