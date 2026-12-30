# Transient4-v1 shared authority reader (read-only lab checkpoint)

This is a **disabled, nondeployable** C/Rust interoperability checkpoint,
not a new trust provider or a functional OTA release. It adds the reader of
the existing protected journal contract, not its writer. No production
firmware, receiver, partition table, or existing image is changed.

## Wire/storage parity

- CTA1 mirror exactly as in transient4-main/adapter.rs: 56 bytes, magic,
  slot 0/1/2, 3 reserved zero bytes, LE64 generation, LE32 revision,
  32-byte full-record SHA-256, CRC32 on bytes 0..51. Trusted Empty must
  be all zero after reserved bytes; never interpret missing key as Empty.
- CRJ1 as in crab-update/src/recovery_journal.rs: 4096 bytes, 40-byte
  header, schema 1, generation/revision/tx ID, 1..2048 byte strict
  Journal JSON, CRC32, erased 0xff padding. Anchor hash covers the entire
  4096 bytes, including CRC and padding.
- C parser verifies all seven required fields, nested tx and backup
  fields, exact arrays of 16/32 bytes, checked integer ranges, all 15
  phase values, no duplicates (including escaped names), no unknowns,
  trailing input, invalid UTF-8/Unicode, invalid schema/revision/phase,
  zero transaction ID/generation, and mandatory boot identity in
  RecoveryReady through Complete. No unbounded recursion or allocations
  in JSON parsing. The only variable content is unsigned numbers; ASCII
  escapes in keys/phase are decoded and validated. This is equivalent
  to the currently serialized Journal schema (no arbitrary string
  fields). CRC and SHA do not establish authenticity by themselves.
- Read exclusively the slot named by the independently trusted anchor.
  Verify identical NVS mirror, full-sector SHA, header/JSON equality,
  exact generation/revision/transaction ID, signed plan binding and
  phase; reject stale/torn/missing state, including a changed anchor
  after local authorization. Never scan alternate slot or fall back.
- Journal fields are the persistent evidence *summary*. A separate
  authorize_local callback must bind actual fresh live evidence to the
  requested operation (running/selected valid slot, current boot,
  signed plan rights/base/identity, output inhibition, transaction and
  exact revision). A correct journal alone is not a permission.
  Caller supplies journal_boot_id (stored) and local_boot_id (fresh);
  the latter must be nonzero and >= stored boot identity, allowing a
  legal fresh observation after reboot. Actual freshness and equality
  to current hardware boot must be proved by the provider, not a
  caller's claim. For MainWriteIntent, Rust evidence image is the
  running confirmed **recovery** image, not the target main image.
- API is synchronous; caller holds exclusive provider/storage lock
  throughout reading and authorization. Do not retain the result as an
  indefinitely valid permit; every mutation must fetch the current
  exact revision and commit the next legal transition with durable
  authenticated proof. A failed operation must not select or write.
  Read-only API deliberately does not implement a C journal writer.

## ESP adapter

esp_authority.c checks exact 12 partition labels/types/subtypes/offsets/
sizes and 4MiB physical + configured flash; rejects encrypted/readonly
variants (strict subset of future possible layouts). Running and selected
partition must both be confirmed (VALID) ota_1. Allowed phases:
RecoveryReady, MainWriting, MainStaged, MainTrial. Each sector read is
256 bytes aligned and bounded to the named 4096-byte journal sector.
Mirror: ota_anchor/t4anchor/anchor, NVS_READONLY, existing partition
initialization required; no NVS init/erase/write in this adapter.
The independently protected provider function returns NULL by default.
No test keys, trust tokens, eFuse changes, or physical rollback promises.

NVS alone cannot prevent an attacker restoring both whole flash and
its anchor. The independent atomic monotonic protected provider must
authenticate the complete anchor and local operation; not provisioned
here. Missing provider/mirror mismatch denies access. A cut between
protected CAS and mirror update fails closed; recovery needs verified
reconciliation, not blind mirror overwrite. The eventual writer needs
a common atomic generation/revision CAS, exact full-sector readback,
and serialization across C/Rust. No actual provider, writer, or
receiver linkage to authorize real network use is supplied here.

## Tests

From repository root using the existing stable host toolchain and MSVC
Developer Command Prompt:

    cargo +stable run --offline --locked --manifest-path specs/modular-master-ota/transient4-authority/golden-rust/Cargo.toml --target-dir .m/tmfixture -- specs/modular-master-ota/transient4-authority/fixtures
    cl /nologo /std:c11 /W4 /WX /TC /Ispecs/modular-master-ota/transient4-receiver /Fo.m\ /Fe.m\authority-test.exe specs/modular-master-ota/transient4-authority/authority.c specs/modular-master-ota/transient4-authority/test.c specs/modular-master-ota/transient4-receiver/hash_windows.c /link bcrypt.lib
    .m\authority-test.exe specs/modular-master-ota/transient4-authority/fixtures

Golden fixture generator uses actual signed Rust Plan authorization and
Store begin/advance with synthetic in-memory NOR and trusted CAS. Rust
Store verifies every committed journal via load. It produces alternating
A/B sectors for RecoveryReady revision 4, MainWriting 5, MainStaged 6,
MainTrial 7, and Empty CTA1; CTA1 encoder follows the exact fixed layout
in the current main adapter. No fixture is linked into firmware.
MSVC /W4 /WX + BCrypt SHA verified all four authoritative reads and
six successful authorized reads total (four revisions, fresh reboot, legal whitespace), 33 rejected authorized-read cases plus two truncated decoder cases: denied/missing/changed trust, stale stamp/revision/phase/
binding/id/boot, failed sector read, truncated record/anchor, SHA tamper,
invalid CRC, forged matching SHA with invalid header/JSON/erased padding,
unknown/duplicate fields/phase, overflowing integers/arrays and trailing
data. JSON with legal extra whitespace is accepted. Fixture binary
integrity is preserved by .gitattributes.

## Actual ESP32-C6 incremental link measurement (not clean build)

Using previously verified disabled receiver build .m/tvr6 and the exact
ESP-IDF v5.3.3 C6 compile database/SDK flags, compile two new C objects and
relink existing receiver objects/libs to .m/tva6 with linker undefined
roots tr4_esp_read_authorized and tr4_esp_protected_reader. This retains
the whole read path and NULL stub, **does not invoke either**, and
does not overwrite existing receiver/bootloader/partitions.

    $py = '.embuild/espressif/python_env/idf5.3_py3.11_env/Scripts/python.exe'
    & $py specs/modular-master-ota/transient4-authority/compile_measure.py
    & $py specs/modular-master-ota/transient4-authority/link_measure.py

The second script uses generated Ninja link flags, link libraries, and
original SDK elf2image arguments (DIO, 80MHz, 4MiB, ELF SHA offset b0,
min/max full revision 0/99). The scripts require .m/tvr6 already built,
and write only .m authority objects and .m/tva6 outputs.
Actual ELF contains tr4_decode_anchor, tr4_decode_record,
tr4_read_authorized, tr4_esp_read_authorized, tr4_esp_protected_reader,
tr4_receive, nvs_get_blob and esp_partition_read.
The image checksum and validation hash are valid.

| Item | Bytes | SHA-256 |
| --- | ---: | --- |
| App BIN | 722560 | 88dae6680ee4eb0d9ced99730eb64d15af5f39f02d097e76a73c6fcc6fa2c677 |
| ELF | 8332768 | 825982c3fa0f652dfe277f83ce8a29dd65d84cbb9d7f39b0b7aafadbdc544e4d |
| Map | 6429568 | e2a19ae00a112aa7088e3b30b7331e7dfe2c7c9c99254face741a713245fb38c |

Previous receiver app 718640 B remains unchanged (SHA
9182d201142e0ea41cb30222a7a46a102d25034f6a2336d362c3e707c7613467).
Cost +3920 B, temporary ota_1 786432 B, margin 63872 B (8.12%).
SDK config SHA b093ad3ea0695e18f238364dceaf88b78aa42d7926fae5193791b7fda1feb5bf.
Compiler static stack: tr4_esp_read_authorized 48 B, tr4_read_authorized
336 B, tr4_decode_record 288 B (plus nested library/hash/JSON helpers);
caller owns fixed 4096 B scratch; hash backend allocates its bounded
SHA context. This is not a measured runtime high-water mark.

No hardware boot, real NVS reads, network, power-cut, production trust,
transaction writer, or physical rollback test. Never flash this probe.
