# Transient4 redundant transaction journal (generic storage foundation)

Implemented in `crates/crab-update/src/recovery_journal.rs`. This extends
the pure transient transaction coordinator, not the existing OTA8/16
single NVS journal. The older ESP-specific COJ2 journal persists sequence
and candidate image state but is not a two-record transactional store and
does not satisfy this contract. The new implementation has no unsafe or ESP
dependency; it uses the existing std/serde/SHA-256/CRC32 dependencies of
crab-update. It is not a standalone no_std C recovery implementation.

## Required device resources and trusted boundary

- Two independently erasable, isolated 4 KiB sectors (8 KiB total), outside
  all app slots, module storage, network config, retained values, boot metadata,
  and anchor storage. A future NVS adapter may emulate record operations only
  if it proves the same durability/independence semantics.
- Independently protected trusted atomic anchor with a real provisioned-empty
  state, or committed {slot, transaction generation, revision, full-sector
  SHA-256}. This is the authoritative generation/revision floor. An absent,
  unreadable, corrupt or unprovisioned anchor is a hard backend error, not
  initialization. Factory/migration must provision it explicitly by local
  trusted process; remote update never initializes missing metadata.
- Backend contract requires synchronous durable read/erase/program;
  aligned 256-byte programming; errors may occur after partial side effects.
  Trusted anchor load and CAS must be durable and atomic across reset;
  commit is point of linearization. An error after CAS is ambiguous and next
  call must reload.
- Exclusive writer lock spans the entire read/compare/erase/program/readback/
  anchor CAS operation, not just anchor CAS. Otherwise two writers can race
  on the same inactive slot and invalidate an otherwise committed record.
- Device must independently verify transition evidence, authorization, signed
  packages, base inventory, boot and physical partition ownership. Journal
  storage is not a replacement for the existing verified recovery state
  machine and does not permit arbitrary externally constructed successor
  records.

## Format and commit

Sector is exactly 4096 bytes. Offset layout, little endian:

| Offset | Size | Field |
| ---: | ---: | --- |
| 0 | 4 | Magic CRJ1 |
| 4 | 2 | Envelope schema 1 |
| 6 | 2 | Header length 40 |
| 8 | 8 | Transaction generation |
| 16 | 4 | Journal revision |
| 20 | 16 | Transaction ID |
| 36 | 4 | JSON length, 1..2048 |
| 40 | variable | Strict coordinator Journal JSON |
| after JSON | 4 | CRC32 of all previous bytes |
| remainder | variable | Erased 0xff padding |

Maximum meaningful bytes = 2092, rounded to <= 2304 bytes programmed
(9 aligned chunks). Header IDs must match decoded Journal fields;
padding is checked. CRC32 protects against accidental corruption, not
cryptographic tampering. Trusted anchor SHA-256 covers all 4096 bytes.

1. Reload trusted anchor and, if committed, its exact slot. Verify digest,
   envelope, CRC, bounded strict decode, generation/revision/ID consistency.
   If corrupt, fail closed. Do not select an unanchored record by looking
   for the largest header generation, and never fall back to an older valid
   record when the authoritative record is invalid.
2. Enforce new generation > current floor only from Empty or terminal
   Complete/Aborted, otherwise compare exact expected journal including
   revision and compute successor with Journal::next and trusted proof.
3. Erase *inactive* record only; read entire sector and check all 0xff.
4. Write new record in aligned chunks, read entire sector, byte-compare and
   independently decode. Existing committed slot is never erased in this
   transaction step.
5. Atomic compare-and-swap expected trusted anchor to new slot/generation/
   revision and exact sector SHA256. Read loaded authoritative record again.
   A pre-CAS interruption leaves previous record authoritative even if new
   record looks valid; retry writes inactive slot again. A post-CAS
   interruption leaves new record authoritative; stale expected journal
   is rejected. First commit starts with protected Empty, so partially
   initialized ordinary record bytes cannot authorize an update.

`Store<DeviceStorage>::new`, `load`, `begin(plan,tx,backup)`,
`advance(expected,plan,proof)`, `into_inner`. Start and transition return
committed Journal or error; after any error reload to determine outcome.
Boot/storage owner/flash operations can only use a successfully loaded
and independently validated current Journal. Platform must prohibit any
other access to raw record sectors and trusted anchor.

## Security / fail-closed limitations

A valid previous record is retained while programming the next, but **not**
used to roll back a successfully committed transaction if newest data later
becomes corrupt; that would be unsafe after main erase. Such failure
requires protected recovery/operator handling, not guessing.
If an attacker can restore the trusted anchor and matching old sector,
or physically restore all sectors and floor, this layer cannot detect
that replay. Similarly a rollback of the anchor to a still present valid
previous record is indistinguishable from interruption before anchor CAS.
The platform must provide independently protected monotonic atomic anchor
and trust provisioning; ordinary mutable NVS by itself is not proof of
physical anti-rollback. No actual ESP boot/flash/NVS/anchor backend or boot
guard is implemented or validated here.

## Tests

`crates/crab-update/tests/recovery_journal.rs`: NOR-like fake flash with
one-to-zero programming, independent fake atomic anchor. Tests inject
cuts before/inside/after every erase, program chunk and anchor CAS both
on initial provisioning and on replace with two occupied records. Recreate
Store from persistent fake state after each cut, assert previous/new state
according to anchor commit point, retry idempotently or reject stale
revision. Test stale generation after terminal transaction, unavailable
anchor, false success erase/program and denied CAS, corrupted anchored
sector with intact prior record (must fail closed), mismatched anchor
generation, replayed old record into current slot, corrupted header/
payload/padding even with recomputed anchor digest. The anchor is mocked as
atomic (there is no hardware proof); exhaustive physical bit-level cuts
and flash endurance/NVS brown-out on actual ESP remain integration work.

Commands (offline, -j1; TEMP/TMP on D:):

    cargo check --locked --offline -j1 -p crab-update -p crab-update-host
    cargo test --locked --offline -j1 -p crab-update -p crab-update-host
    cargo clippy --locked --offline -j1 -p crab-update -p crab-update-host --all-targets
    cargo fmt --check -p crab-update -p crab-update-host

Five new journal tests pass together with existing coordinator/transport
suite; total 44 passed, 1 existing ignored broker integration. No physical
flash/network/bootloader checks, no production deployment.
