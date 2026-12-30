# Transient4 two physical module extents (portable allocator foundation)

Implemented as no_std/alloc-compatible nested firmware master module
storage::extents in firmware/master-rs/src/storage_extents.rs. Existing
storage.rs single-partition Storage, Flash, Meta, Area, protocol and CRBM
v2 on-flash ABI remain unchanged; only module export was added. No board
flash/mmap, actual migration, or ESP OTA backend was changed.

## Why not concatenate the partitions or use two independent stores?

Current board/flash.rs opens and maps all of the custom crabmod partition
and supplies one physical-partition-relative usize to storage::Storage.
Storage::reserve searches runs of free sectors within its one address
space. board/mod.rs passes Area.at/data_at to erase/write/read and XIP
mapping. Concatenating disjoint ranges into one virtual Flash would allow
an allocation to span the gap/metadata/forbidden header and give an
incorrect physical XIP address. Opening two independent Storage objects
would also assign conflicting generations and choose stale versions using
only local run flags. The existing Storage::open mutates stale headers;
it is not a read-only snapshot operation. This portable foundation reuses
the existing CRBM Meta/Area, encode/decode, CRC32 and exact header layout
but uses explicit separate physical extent IDs, global generation and
one bounded pending reservation.

## Geometry and authority

Layout::transient4("esp32c6"/"esp32c3") returns exact candidate geometry.
C6 permanent region crabmod physically 0x33A000..0x3DF000 (660 KiB);
leased ota_1 physical partition 0x270000..0x330000 has 4 KiB guard
excluded (module area starts at relative offset 4096, physically
0x271000). Its usable extent is 764 KiB. Conditional combined raw
capacity exactly 1424 KiB; C3 1876 KiB. Layout has no public arbitrary
geometry constructor. The trusted platform must verify actual partition
labels/base/sizes against layout, not merely pass similarly sized
Flash objects. Each Flash implementation is for one actual partition,
including the entire physical ota_1 partition; adapter independently
rejects any operation touching header or crossing a partition end,
even before invoking Flash. No physically overlapping data alias.

Authority::allows takes Stamp (transaction generation/id, revision,
boot ID, role), region/address, length, access. It must be derived
from protected live journal/lease_guard and actual exclusive owner,
NOT from host bools. Each low-level read/write/erase/map-range validates
current authority and separately checks bounds/overflow/alignment.
Actual backend can pass exact extent request to lease guard and verify
stop/unmap state for writes/erases. Denial prevents effects, rather
than treating absent lease as erased/free storage. If lease is absent
the store uses only permanent area. Releasing lease requires consuming
the store, stopping all modules, revoking all old XIP handles and
durable ownership transfer by the real device. Pure code only returns
bounded physical Range for XIP, never a pointer; lifetime and MMU page
isolation/cache coherence still need board implementation.

Role::Storage permits normal put/mark/remove, and XIP only for AOT
mode with 16-byte aligned actual payload start. Role::Restore accepts
only exact snapshot entry restore; XIP denied while restoring.
A stale authority stamp or current lease revocation blocks effects,
including between erase, payload write and final header commit.

## Allocation, commit and reboot

- Region-specific free runs never merged across regions. Prefer permanent
  region; fall back to leased extent only if a single gap fits. Reserve
  entire rounded CRBM area (header + payload or exact restored body).
  Sequential erase/write only, one pending reservation, bounds/CRC checks.
- Every committed record uses existing CRBM v2 encoding, same 256-byte
  header, CRC, generation, memory, permission list, AOT mode, name,
  ran marker. No change to existing on-flash ABI. Global generation
  starts above all observed records across both regions; no wrap/reuse
  on overflow. Duplicate committed generations rejected. Existing
  running copy wins across regions by (ran, generation), as legacy
  reopen does. Commit returns exact new LocatedArea so caller can start
  it explicitly then mark ran. Older versions physically retained until
  caller stops/unmaps and explicitly removes them. No silent cleanup
  during scan or snapshot.
- Important new reservation guard: write and verify full final header
  with magic bytes left FF **before writing payload**. Then stream
  body, check payload CRC (and full body CRC for restore), commit final
  magic bytes alone, re-read exact header and body/image CRC. A power cut
  before final magic cannot expose an intentionally nested CRBM record
  inside payload: scan normalizes just the magic bytes and checks the
  remaining final metadata/CRC, reserves and skips the entire span.
  A partial byte/bit magic program is handled the same. This is
  compatible with existing completed CRBM headers; the legacy scanner
  is not changed and must never mount this new incomplete store.
- Removed/tombstoned or incomplete known spans stay reserved, not free.
  Reclaim explicitly erases and verifies all body sectors first and
  header sector last, so an interruption cannot expose interior
  CRBM-looking data. A partial provisional header whose remaining
  metadata cannot be normalized/verified, unknown non-erased sector,
  corrupt committed image, invalid length crossing a region, or
  ambiguous duplicate generation causes fail-closed open. No speculative
  searching of nested records. A torn unknown provisional-header write
  requires authenticated repair from trusted external snapshot (no new
  payload was written yet). Do not automatically erase unknown bytes.
- Failed or ambiguous flash mutation poisons in-memory store until explicit
  reopen. The new remove verifies tombstone write/readback and does not
  free on failure. Defrag/cleanup must use the same guarded operations,
  and all actual map lifetimes must be revoked by platform.

## Snapshot/restore contract

Quiesce module/project writes, retained config and XIP users; preserve
device secrets in independent on-device config, not an update log.
snapshot() is read-only and rejects active pending upload. It records
all committed versions, each physical region/offset, exact raw CRBM
header (including generation and run flag), body CRC, and complete
allocated body length. read_snapshot streams exact image **and padding**
in bounded chunks from each occupied area. Local CRC covers body padding
as well as module payload; it is corruption detection, not authenticity.
External backend must canonicalize and authenticate snapshot metadata,
stream SHA-256 across snapshot and exact bytes from locked quiescent
device, verify independently durable backup and readback. This is not
a production wire format or durable backup service yet.

begin_restore requires authenticated Restore role and verified snapshot
entry; restore exact physical location, generation and raw metadata
without overlap or escaping region/header boundary. Existing matching
entry is AlreadyPresent only after complete header/body readback CRC.
An occupied conflicting extent is refused. Pending restore writes
full exact body including padding, commits original header magic last,
readback verifies body and image CRC. After a cut, known incomplete span
can be reclaimed and retried; committed entries may be skipped after
verification. Final whole-snapshot external SHA/readback + durable
coordinator restore CAS is still required before mounting storage or
starting logic. Partial restore never authorizes XIP in this model.

**Privacy:** existing compiled user project/module bytes may contain
credential literals or other sensitive settings even if the new effective
Wi-Fi/MQTT config stays on device. No actual user snapshot was exported
here. Before real migration ensure explicit authorized trusted host
destination, authenticated encrypted transport and backup at rest,
least-access/retention policy, no plaintext credential values in UI/logs
or telemetry, and preferably move compiled secrets to device-local
references as part of migration. Do not copy raw default NVS/credentials
through normal remote OTA snapshot.

Initial USB migration still must establish verified clean region
geometry using trusted backup; arbitrary legacy bytes from earlier
interrupted writes cannot safely be treated as valid new allocator state.
Existing storage and new storage must not be alternated on an active
leased region. The actual board integration must update Area.at consumers,
module indexes/lookup, diagnostic protocol as needed, mapping and
lifetime revocation, protected journal and real Authority implementation.
No actual SPI flash/app storage access, boot guard/power-cut hardware
behavior, signed OTA transport or resident allocator binary size verified
by this foundation.

## Tests

From repository root (outside firmware .cargo device target override),
TEMP/TMP D:, host-only, offline, one job:

    cargo check --locked --offline -j1 --manifest-path firmware/master-rs/Cargo.toml --target-dir .m/rp-host --lib
    cargo test --locked --offline -j1 --manifest-path firmware/master-rs/Cargo.toml --target-dir .m/rp-host --lib storage
    cargo test --locked --offline -j1 --manifest-path firmware/master-rs/Cargo.toml --target-dir .m/rp-host --lib
    cargo clippy --locked --offline -j1 --manifest-path firmware/master-rs/Cargo.toml --target-dir .m/rp-host --lib --tests

Eight new test groups cover separate-region capacity/addresses, forbidden
header/cross-region access, contiguous aligned XIP, global generation/run
selection across pools, authority stale/denied erase/write/commit/XIP,
exact snapshot and restore header/body/padding/generation, partial restore
restart/reclaim and idempotent committed resume, wrong body CRC,
restore header exclusion, legacy CRBM compatibility, injected nested
valid headers with missing/torn byte and intra-byte magic, reclaim cuts,
and unknown/torn provisional metadata fails closed. All existing 13
storage tests and entire portable firmware library test suite retained.
RAM NOR fake only; no physical flash was used.
