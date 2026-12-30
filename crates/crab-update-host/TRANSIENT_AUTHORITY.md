# Independent transient4 desktop authority foundation

This library is intentionally isolated from normal direct/MQTT updates and
from the actual C receiver. No endpoint, real credential, production
trust provider, firmware boot policy, production durable store, real device
or provisioning tool is supplied. Nothing here enables OTA on hardware.

## Trust and durable state

* Use the already verified **signed** C6 transient4-v1 Plan with exact layout
  (main 0x10000/0x260000, recovery 0x270000/0xc0000). Two image signing keys,
  a separately pinned authority P256 signing key, and a separately pinned
  device P256 verifying key are distinct roles. Plan retains the actual
  image verifying keys for role separation, not only key IDs.
* The desktop authority must remain available during OTA, including during
  interrupted transfers/reboots. Its one-device/one-transaction state is
  independent of rollbackable MCU flash/NVS. Offline trusted provisioning
  supplies an actual monotonic generation floor, authenticated canonical
  anchored Journal, authoritative board/device/authority pins. No remote
  provision/reinitialize, generation replacement, or missing-store fallback.
* DurableStore must implement exclusive serial writer, authoritative load,
  atomic compare-and-swap of the COMPLETE State and durable commit before
  reporting success. Error can mean unknown outcome. A production backend
  must prove atomic persistence on the target OS: e.g. transactional DB with
  full synchronous durable settings and exclusive serialization, or verified
  atomic replace + data/metadata flush crash semantics on the supported
  filesystem. No production backend/proof is supplied here. The lab-only
  FileStore is described below; initial in-memory tests emulate atomic
  pre-/post-commit cuts and reload serialized persistent bytes.
* State codec TR4AUTH1 is local-only, bounded journal JSON <=2048 bytes and
  <=1024 unique nonzero consumed device nonces per transaction. Full SHA
  verifies accidental corruption, not authenticity. A protected backend
  must prevent tampering/rollback of the state and key; storing it on the
  same MCU or trusting NVS mirror is insufficient. The finite nonce limit
  denies further requests rather than forgetting history; exhaustion
  requires a future explicitly designed trusted maintenance/recovery path.
* Remote attacker without the pinned private keys cannot forge a valid
  challenge response or grant. A physical attacker who can extract device
  credentials, tamper with firmware measurement/boot identity, or restore
  both host state and host trust key is outside this proof. A strong actual
  device attestation/monotonic boot counter, protected host durable state,
  out-of-band enrollment, and protected boot policy remain requirements.

## Local desktop FileStore (lab only)

The crate now includes transient_authority::file::FileStore, an OS-backed
implementation of the existing DurableStore CAS boundary, no dependencies
added. It writes only the checked opaque State (public identity hashes,
journal and nonce history), never private key material. The caller must
explicitly choose a mode and provide a dedicated local directory whose
parent is independently protected from noncooperating writers and
rollback. Do not locate it in MCU flash, a synchronized cloud folder
or an untrusted/network filesystem.

- provision(root, trusted_state, mode) creates a **new directory only**
  and fixed state.lock file; existing/partial/empty directory refuses
  reprovisioning. Open never creates a lock/state file and denies absent,
  malformed, oversized or noncanonical state.bin. Missing/corrupt state
  must not be reset or recovered from state.next. Provisioning is not
  remote and does not prove that the provided State was independently
  authenticated; caller must use trusted enrollment.
- Exclusive std File::try_lock on the stable state.lock is held for
  entire handle lifetime; all cooperating processes must use it and
  never replace/delete the lock. Open denies if another process owns
  it. No stale-PID workaround; OS releases it on handle/process exit.
- Recheck complete expected State under lock. Reject backwards boot,
  transaction/pin/backup changes, nonprefix/duplicate nonce history,
  wrong slot/revision increments and same-anchor changes to Journal.
  Independent Authority still checks Plan, legal semantic transition and
  attested evidence, not the file codec alone.
- Encode bounded TR4AUTH1 record (at most 35013 bytes), create state.next
  with create_new, write all bytes, sync_all and reopen/readback before
  std::fs::rename into state.bin (same directory/volume). No remove-old
  fallback. Reopen authoritative pathname, verify exact bytes, sync_all
  file, demand directory sync where configured, then decode/readback again.
  Existing state is never chosen by modification time. Under lock and only
  after authoritative state validates, a subsequent CAS may remove a stale
  regular state.next from a previous failed/crashed attempt. Nonregular
  temp refuses instead. If rename or postrename action errors, caller
  gets error/unknown outcome, must reopen/reload; no grant emitted.
- DirectorySync mode on Unix demands a successful directory sync before
  operation, and sync after replacement/provisioning including parent.
  On Windows (and non-Unix), safe std does not expose a proven directory
  flush contract: DirectorySync returns Unsupported **before any write**
  instead of downgrade. Unix branch compiled conditionally but was not
  run in this Windows checkpoint.
- LabProcessCrash mode is an explicit weaker scope: sync file and use OS
  rename, no directory metadata durability guarantee. Tested actual local
  Windows replacement, exclusive cross-process lock, subprocess exit
  immediately before and immediately after rename, recovery with stale
  fully written temp, and real Authority issue/advance after reopen.
  These were process exits, not Windows crash/reboot, storage-controller
  failure or physical power-cut. Thus this mode is unsuitable as a
  production authorization store; it is not deployed to any service.
  DirectorySync mode also does NOT by itself establish power-loss safety.
  A production-grade independently protected backend and actual recovery
  tests remain mandatory before hardware/nonlab use.

The checksum detects corruption, not external authenticated rollback. A
noncooperating actor able to replace host files/directory or restore an older
valid state can defeat the local backend; enforce independent protection,
filesystem permissions, immutable lock identity and trusted monotonic state
separately. No automatic migration or repair. A failed provision leaves a
possibly incomplete directory and requires explicit trusted administrative
investigation, not a second implicit initial state.
## Grant wire contract

188 bytes payload + raw 64-byte ECDSA P-256 IEEE P1363 signature over payload
(SHA-256 ECDSA); total 252 bytes, all numbers little endian.

| offset | size | field |
|---:|---:|---|
|0|8|TR4GRT1 NUL|
|8|1|operation: Current=1, MainWrite=2, MainStaged=3, MainTrial=4, SelectMain=5|
|9|1|CRJ1 journal record slot A=1/B=2 (NOT app slot)|
|10|6|reserved zero|
|16|8|transaction generation|
|24|4|revision|
|28|16|transaction id|
|44|32|SHA256 of entire canonical anchored CRJ1 sector|
|76|32|verified signed plan binding|
|108|32|SHA256 exact UTF-8 board ID|
|140|8|fresh current boot identity|
|148|32|fresh device nonce|
|180|8|journal boot identity|
|188|64|authority signature|

Current is allowed only RecoveryReady/MainWriting/MainStaged/MainTrial,
MainWrite only RecoveryReady/MainWriting, MainStaged only MainWriting,
MainTrial only MainStaged, SelectMain only MainTrial. Each requires running
and selected confirmed recovery B/B, maintenance + authenticated core and
component rights, correct recovery image and exact durable anchor, plan,
transaction, boot floor, board and unused nonce. Receiver independently
revalidates each local current state and consumes one fresh challenge for
each verification attempt with bounded TTL; host-side signing is not
evidence of completion or authorization to mutate arbitrary storage.

The host snapshots authoritative state, verifies the request's exact fields,
then generates a fresh 32-byte random **host** challenge independently
of device nonce. AuthenticatedTransport must obtain the device's signed
live report of this exact challenge on the intended authenticated session.
Authority independently verifies pinned device P256 signature (not merely
the transport's bool or unsigned report). Domain-separated TR4DEV1 response
is raw signed bytes, defined by AuthenticatedDevice::signing_bytes:

1. TR4DEV1 NUL, host challenge[32], exact 188-byte request payload.
2. SHA256 of pinned uncompressed SEC1 device public key[32], live image
   size LE32 and SHA[32], application running and selected slot (A=1/B=2/
   Legacy=3), confirmed/maintenance/three rights as 0/1 bytes.
3. prepared flag 0 or 1. If 1, record slot[1], generation LE64, revision
   LE32, SHA[32], evidence tx generation LE64/id[16]/revision LE32 and
   evidence tag 2 (MainWriteIntent: image size LE32/SHA32/boot LE64/
   running/selected/confirmed bytes), 3 (MainReadback: image size LE32/
   SHA32), or 4 (MainTrialIntent: no additional fields).
4. Device supplies separate raw signature[64]. No wire transport for this
   response or requester/challenge delivery has been implemented; this is
   not the same protocol as TR4RX1.

## Operation flow and cut behavior

issue: authenticate, consume nonce + advance last observed boot floor by
durable full-state CAS, reload and verify authoritative committed state,
then sign current-state grant. If storage fails, don't return a grant.
If grant or acknowledgement is lost after durable commit, use a fresh
device nonce (old nonce is permanently spent during this transaction).
The same request's previous device signature cannot pass a new random
host challenge even if the old CAS did not commit.

advance: separate freshly authenticated request with prepared evidence
bound to its host challenge. Only MainWriteIntent, MainReadback, and
MainTrialIntent transitions supported. Validate exact operation and
Journal::next; compute the canonical entire successor record SHA,
require authenticated prepared inactive record readback matching exact
other slot/new generation and revision/SHA. Commit successor + consumed
nonce + boot floor together atomically, reload. Never sign a future or
uncommitted successor; request fresh grant for new current state.
No prepared evidence is accepted by issue(). The device-side writer
must actually prepare and read back its sector before asking for this
CAS, verify grant/current authority before local erase or side effect,
and reconcile mirror after commit. Authenticated prepared evidence is
an attested report, not a live flash read by desktop.

No physical test, complete device writer, boot selection/preparation
provider, protected boot counter, mirror reconciliation or production
communication path. Earlier phases and post-MainTrial health/restore
require additional authenticated operations; don't invent a successful
recovery from this subset. This is intentionally a trust foundation only.

## Tests

From repository root (PowerShell):

    $env:TR4_GRANT_FIXTURES='X:\workspace\.m\t4-grants'
    cargo test --locked --offline -j1 -p crab-update-host --test transient_authority golden_grants_against_existing_c_journal_fixtures
    cargo fmt -p crab-update -p crab-update-host -- --check
    cargo clippy --locked --offline -j1 -p crab-update -p crab-update-host --all-targets -- -D warnings
    cargo check --locked --offline -j1 -p crab-update -p crab-update-host --all-targets
    cargo test --locked --offline -j1 -p crab-update -p crab-update-host

Synthetic fixtures use deliberately public fixed private test scalars
[7;32]/[8;32]/[9;32]/[10;32], only in tests/fixture generation, no real
keys/credentials, do not deploy. actual Rust issuer generated five valid
grants using existing C journal fixtures; golden output checks anchor
fields and signed plan binding; separately signed malformed variants.
MSVC/BCrypt C verification tests in sibling transient4-grant spec use
these exact fixtures and enforce local challenge/authority independently.
Rust test suite covers pre/post-CAS failures, conflict, recovered persisted
nonce state, wrong/stale generation/revision/slot/digest/plan/board/boot/
nonce, role and key separation, altered rights/role/identity/image,
old device proof vs new random host challenge, corrupt state, exact
prepared successor and all three supported transitions.
