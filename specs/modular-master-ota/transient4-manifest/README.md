# Transient4-v1 signed JSON C compatibility checkpoint

This is a nondeployable, transport-independent C authorization/size
checkpoint. No production trust anchor, journal reader, OTA command,
network execution, flashing or gate activation is provided. Existing
firmware and previous disabled measurement fixtures are not modified.

## Contract

The actual Rust sources are crates/crab-update/src/manifest.rs,
preflight.rs and recovery.rs (Plan::authorize, Journal::begin).
Both roles require mandatory P-256 ECDSA fixed-width IEEE P1363 r||s
(64 bytes), SHA-256 over the **exact original manifest bytes**. No JSON
canonicalization or signature over a translated buffer is accepted.
The two verifying keys and IDs are independently pinned local values, not
decoded from untrusted input. Both distinct roles' manifests must verify.
Host Windows tests use genuine BCrypt ECDSA P-256 and SHA-256; ESP-IDF
backend uses mbedTLS ECDSA/MPIs and SHA-256. No embedded signing/private
keys or trust keys in the device link image.

The pure bounded parser accepts this version of the transient core-only
package shape: schema=1, all 13 known root fields, exactly one non-null
core object with all 7 fields, components array strictly empty (both
roles use empty components in current Plan). Maximum manifest 32768 bytes,
all string lengths max 64 bytes after JSON decoding, no recursive arbitrary
JSON, unknown or duplicate keys rejected (including escaped ASCII keys);
complete consumption after allowed JSON whitespace. Integer fields
bounded to u32/u64, no negative, float/exponent, leading zero or overflow.
ASCII-only decoded fields are consistent with Rust's name, filename,
semver and hex policies: malformed UTF-8, non-ASCII, invalid escape or NUL
rejected; valid escaped ASCII is decoded before matching. SemVer
major/minor/patch, prerelease and build identifiers are validated; the main
version comparison follows Rust semver Version Ord including its build
metadata tie-breaking (not merely SemVer precedence). Reject any component,
including otherwise valid signed resource/WASM/AOT component; separate
component installation is outside this stage.

tr4_authorize_pair takes a trusted original policy snapshot and a trusted
expected binding, never raw inventory from the network. It enforces
C6 fixed transient4-v1 main/temporary/flash geometry, exact chip/cpu/
profile/runtime/layout and 4 MiB minimum, rights/valid base flags,
sequence advance + security epoch floor, equal target sequence/epoch
for both roles, independently fits signed images, both image digests
distinct and neither equal old main, main version not below original
base, metadata space and installed component ABI constraints (bounded
64 ranges). The trusted caller still has to validate installed identities/
duplication, actual physical parts, authenticated rights, original complete
inventory and journal phase. This is intentionally not an inventory
deserializer or the whole Rust preflight engine. It rejects non-C6
geometry. Manifest contents alone do not authorize any physical action.

The binding recomputes the Rust Plan's exact
SHA256("CrabLogic/transient4-v1" followed by NUL, SHA256(main signed raw),
SHA256(recovery signed raw), original board-id bytes, original sequence
LE64, original security epoch LE32, original core SHA256, main offset LE32,
recovery offset LE32, main size LE32, recovery size LE32).
A successful result requires equality with independently validated
durable expected binding; on failure the output plan is zeroed.
The manifest pair can be read in any JSON field order, but signatures bind
the actual byte order/whitespace/escapes.

The expected binding is not itself a trust anchor. No current device
code can derive authority from a host-provided digest or policy flags:
future device implementation must get these from validated local original
inventory and the independently trusted monotonic redundant journal.
The physical streaming write, role-specific boot evidence, rollback
policy, quiescence and state machine are not wired to this pure parser.
Do not connect the older CTR1 measurement protocol to this verifier.

## Host known-answer interoperability test

In the golden-rust subproject, deterministic synthetic test-only keys
[7;32] and [8;32] generate signed fixtures using the actual Rust
Manifest serializer, VerifiedManifest, Plan::authorize and Journal::begin.
The main fixture is deliberately pretty-printed and uses escaped ASCII in
a field name and value; no normalization. The binding is extracted from
the serialized actual Rust Journal and independently recomputed. The
synthetic payloads are ordinary test strings, not executable images.
No real trust keys, credential or board details are stored in the tests.
The keys are public test material and must NEVER be trusted by hardware.

From repo root:

    cargo +stable run --offline --locked --manifest-path specs/modular-master-ota/transient4-manifest/golden-rust/Cargo.toml --target-dir .m/tmfixture -- specs/modular-master-ota/transient4-manifest/fixtures

In x64 MSVC developer command prompt from repo root:

    cl /nologo /std:c11 /W4 /WX /TC /Fo.m\ /Fe.m\transient4-manifest-test.exe specs/modular-master-ota/transient4-manifest/manifest.c specs/modular-master-ota/transient4-manifest/crypto_windows.c specs/modular-master-ota/transient4-manifest/test.c /link bcrypt.lib
    .m\transient4-manifest-test.exe specs/modular-master-ota/transient4-manifest/fixtures

Rust generation and the C host test succeeded. Checks include exact
signature+binding, role swap/wrong key/signature/length, modified raw JSON
including additional whitespace, payload length/hash mismatch,
replay and altered base data, missing rights/base validity, wrong binding,
board, installed ABI, version ordering and bounds. All truncated prefixes
of the positive raw manifest rejected. All 17 malformed JSON fixtures
(duplicate/escaped duplicate, unknown including nested core, overflow,
invalid UTF8/NUL/name/semver/digest, null core, missing field, trailing/
leading zero/float) are signed under the actual synthetic main role key:
Rust VerifiedManifest rejects and C both cryptographically verifies the
signature and rejects parsing. 14 separately signed valid-JSON manifests
are Rust VerifiedManifest accepted yet Plan rejected (target, replay,
epoch, downgrade, old/same image, mismatched sequence/epoch, oversize and
component). Their raw binding digest is recomputed for the C negative
tests, so rejection isn't merely the original plan-binding mismatch;
these synthetic .binding files are not authorized journals. Rust and C
agree on all tested outcomes. Also verifies a signed exact 32,768-byte manifest (trailing whitespace) with actual Rust Journal binding, and rejects signed 32,769 bytes. This is not exhaustive formal equivalence. Scoped .gitattributes keeps all fixtures byte-exact binary (no Git line-ending conversion or trimming).

## Device link-size harness

    & .\specs\modular-master-ota\transient4-manifest\build.ps1

Build only at .m/tm6, ESP-IDF 5.3.3, same C6 candidate partition CSV and
rollback config, jobs=1. The previous transient4-device fixture is
compiled via a wrapper with renamed app_main and its previous zero gate
unchanged. A second zero-initialized volatile gate retains the JSON/P256
verifier using only empty test structures, no golden keys or live
config endpoints. The default unmodified app does not execute the
verifier, network or flash operations. This is a joint link-size measure,
not a new working boot image.

The parser is non-recursive and does not malloc, build a DOM or copy raw
manifest input. Its working fields are fixed arrays (each string <=64
bytes), and loops are bounded by supplied bytes or fixed field count.
Both raw manifests are caller-owned, up to 2 x 32 KiB total; a production
task must use bounded heap/storage, never allocate these on stack or
without enforcing length. Actual ESP-IDF GCC -fstack-usage results:
tr4_parse 1088 B, tr4_authorize_pair 1872 B, auth 32 B, number 80 B,
u32num 32 B, json_string 64 B, semver 48 B; pure C parser worst nested
path roughly 3104 B, excluding library calls. tr4_verify_p256 wrapper
160 B and SHA wrapper 16 B EXCLUDE mbedTLS ECP/MPI dynamic heap/stack.
The disabled test app_main itself has a 1568 B static frame; an active
call chain would exceed default app task stack, so production needs a
dedicated sufficiently sized task with measured stack high-water and
heap/worst-case TLS-free crypto tests. No runtime memory claims are made.

C6 joint link-size build succeeded with zero warnings/errors. The first
configure attempt failed because the IDF CMake requirements script cannot
run set_source_files_properties; corrected with an isolated wrapper
translation unit. Final successful log .m/transient4-manifest-c6-dot-retry.log.

App-only image **714,048 B (697.31 KiB)**, compared with prior
transient4-device shared config signed TCP fixture 709,152 B: +4,896 B.
Remaining in 786,432 B (768 KiB) ota_1 slot: **72,384 B (70.69 KiB)**.
This is conservative additive link cost for both disabled paths, not a
full replacement or finished OTA implementation. IDF static flash code
604,872 B, DIRAM 132,069 B, total image before padding 713,933 B.
Runtime heap and stack not tested.

| Artifact | Size bytes | SHA-256 |
|---|---:|---|
| .m/tm6/crab_transient4_manifest_probe.bin | 714,048 | 90895a7eaea74b4fb9e5b7130a5e7a5bc399ff6ef465ddde31bb2c95db312176 |
| .m/tm6/crab_transient4_manifest_probe.elf | 8,268,532 | 36db8bb1de70bebdb6486c0719d7dbf3677b87f60b4d21a6c54468c60daae8cd |
| .m/tm6/crab_transient4_manifest_probe.map | 6,417,659 | 654328180fc3129a26ef8977d1f62c8ca614d977276a5b6ad563e7c87cb03f83 |
| .m/tm6/sdkconfig | 56,566 | b093ad3ea0695e18f238364dceaf88b78aa42d7926fae5193791b7fda1feb5bf |
| .m/tm6/bootloader/bootloader.bin | 23,440 | 8f6d4198546c332d8602cde006d013c2d6187a795ef45d5008106623983e6974 |
| .m/tm6/partition_table/partition-table.bin | 3,072 | 4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c |

App and bootloader checksum/validation hash verified via esptool.
Effective sdkconfig is byte-identical to prior transient4-device and
copied here as sdkconfig.measured.esp32c6. Generated bootloader config
rollback enabled and 4 MiB; partition table hash exactly same as the
authoritative host candidate and previous transient4-device measurement.

ELF nm proves all new tr4_parse, tr4_authorize_pair, tr4_image_matches,
tr4_sha256, tr4_verify_p256 and mbedtls_ecdsa_verify are actually linked
alongside legacy_fixture_main, crab_config_load, apply_saved_ipv4, esp_ota_write.
Both manifest_probe_enable and probe_enable are zero-initialized BSS.
No MQTT/HTTP/TLS signatures. C parser and ESP crypto source syntax checked
under actual IDF GCC flags; host CNG tests verified real signatures, but
ESP mbedTLS crypto was linked/compiled only, not executed on hardware.

Host generation/test logs .m/transient4-manifest-rust-dot.log and terminal
MSVC test result. None of the device images has been flashed or used on a
network; no claim of production compatibility beyond explicitly tested
signed JSON, binding and preflight subset.
