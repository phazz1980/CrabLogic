# Transient4 transaction coordinator: host/model contract

Status: tested Rust foundation, **not deployable remote OTA**. The production
direct/TLS, USB and MQTT A/B update paths are unchanged and do not accept this
layout. No physical flash/network device or bootloader was tested.

## Package and preflight

- Layout id `transient4-v1`, physical flash exactly 4 MiB, independent main
  ota_0 and temporary ota_1 (768 KiB). `Layout` carries real offsets/sizes;
  both regions must be within physical flash, aligned and nonoverlapping.
  Backend must validate the entire partition map (not just these two ranges)
  and preservation of independent journal/NVS/otadata/bootloader.
- `crab_update::recovery::Plan::authorize` takes trusted original
  `Inventory`, `Rights`, `Layout` and two `SignedPackage` values
  containing manifest bytes, fixed-width P256 signature, role key id and
  locally trusted verifying key. Both keys AND IDs must differ; no unsigned
  route exists. Recovery and replacement main manifests must agree on target,
  runtime, profile, release sequence, security epoch and flash minimum.
  Images must fit their respective actual capacity. Main and recovery
  cannot have the same digest, and recovery cannot equal the old main.
- Main manifest must contain only core; initial version deliberately refuses
  combined core/component install. Existing component compatibility is
  checked using normal signed preflight rules. No false old-main rollback
  capability is injected. Only separate, crate-private transient preflight
  path accepts the layout; ordinary `VerifiedPlan` engine cannot be given
  the transient plan.
- Both image and module backup SHA-256/exact length are verified locally
  before creating the first durable intent and before every normal step.
  Receiver must independently verify manifests and actual streamed payloads
  against its trust store and current authorized transaction. Host hash
  checks are not a substitute. `Backup` refers to exact frozen module bytes
  AND their metadata in an independent durable store; no credentials/retain
  export. Device backend must confirm that the backup is from its own
  quiesced snapshot and independent storage readback. Persistent config and
  retained values must be committed independently before recovery lease.

## Durable state and API

`Journal` schema 1 (strict bounded JSON decode <= 2048 bytes). Contains
nonzero transaction generation/id (128-bit id), monotonically incremented
revision, signed plan binding (hashes of both exact manifests + original
board/base sequence/epoch/core digest and actual layout offsets/sizes),
backup length/SHA-256, monotonic authenticated boot ID, phase.
The model is deliberately not its own flash journal: device backend must
provide independent durable redundant CRC/atomic record, protection against
tampering, generation floor and no replay after reset, and atomic compare
and swap. Corrupt/missing record is not an implicit authorization to proceed.
On host restart reconstruct plan from *original trusted inventory* + signed
packages, never guessed/current partially updated board fields; compare
journal binding and durable floor before action. The boot ID must be
monotonic across reset and fresh authenticated report must bind exact
board/transaction/revision. Backend must not merely trust externally supplied
`Evidence` or author its own success from host assertions.

`crab_update_host::recovery::{authorize,start,step,cancel}` with
`Backend` contract and rewindable `Sources` for image files and backup.
`start` requires all source bytes valid and atomically persists first record
with new generation greater than device floor. Existing active transaction
must be refused. `step` rereads record, checks identity, generation and
source digests, executes only operation for current durable phase, obtains
transaction/revision-bound `Proof<Evidence>`, computes next phase via
`Journal::next`, atomically CAS commits it. No downstream action until CAS
success. After an ambiguous error, re-read journal; exact operation must be
idempotent when its prior side effect succeeded but CAS did not. Device, not
host, must enforce current phase and role/rights at every effect. For
concurrency, require exclusive transaction execution in device backend,
compare expected record before effect as well as CAS after effect.

| Durable phase | Permitted operation / evidence required |
| --- | --- |
| Prepared | Verify independent durable backup readback; config/retain durable, outputs inhibited |
| BackupDurable | Reserve ota_1 exclusively, data lease suspended |
| RecoveryOwned | Write signed recovery, verify exact flash readback and app validity |
| RecoveryStaged | Select and reboot into verified recovery, authenticated running digest + confirmed boot ID |
| RecoveryReady | Fresh proof recovery still live and confirmed; write intent only |
| MainWriting | ONLY confirmed recovery running/selected; stream signed main, readback hash/app validation |
| MainStaged | Prepare trial intent only |
| MainTrial | Select trial main, output-inhibited healthy/confirmed digest + fresh boot ID; confirmed recovery can request retry using fresh boot ID |
| MainConfirmed | Durable main boot selection and sequence/epoch floor, disable ALL ota_1 executable boot eligibility, prove backup still durable and same healthy main boot |
| Handoff | Reserve restore exclusively; no data write yet |
| Restoring | Restore exact saved module snapshot, verify all readback/metadata while module lease/output disabled |
| Complete | No operations; storage lease returned atomically with durable final record |

Cancellation before `MainWriting`: Prepared can cancel without backup
because no slot reservation happened. From BackupDurable through RecoveryReady
the old main must be authenticated, running, selected, valid and still intact,
ota_1 boot eligibility durably removed, and backup exact/available. Then
AbortHandoff -> AbortRestoring -> Aborted with verified restore. No cancellation
after MainWriting intent. Old firmware is conservatively considered no longer
preserved after that intent. Trial failure means rescue/retry in ota_1,
**not an A/B rollback to old main**. After confirmed boot guard/handoff and
reclaiming ota_1 there is no resident rescue app; a further main failure
requires ROM/USB recovery. Bootloader/stock ESP-IDF policy must be validated
with both corrupt otadata and invalid/repurposed app storage before enabling
remote updates. No arbitrary data may become executable.

## Verification

Run from the root of repository with TEMP/TMP on D:; no network needed:

    cargo fmt --check -p crab-update -p crab-update-host
    cargo check --locked --offline -j1 -p crab-update -p crab-update-host
    cargo test --locked --offline -j1 -p crab-update -p crab-update-host
    cargo clippy --locked --offline -j1 -p crab-update -p crab-update-host --all-targets

39 tests passed (34 existing + 5 transient recovery tests), one existing
isolated MQTT broker integration test ignored by default. Existing workspace
Crab-Tauri manifest warning (same source for two binary targets) unrelated.
Transient tests simulate every one of 11 active phases with cuts before/after
side effect and before/after CAS (44 paths), partial recovery/main writes,
partial restore, backup missing/corrupt, stale signed sequence, wrong board
binding, wrong layout/overlap, unsigned or wrong signature and distinct role
keys, stale transaction/revision, wrong readback and unconfirmed boot, main
trial failure and retry, pre-write cancel restoring old main. Reconstructs
plan from original trusted inventory after restart, decodes journal JSON and
rejects stale durable generation before effects.

The fake backend models flash as byte arrays and emulates durable records,
boot selection, boot reports, external backup and lease ownership. Actual
ESP-IDF boot behavior, persistent dual journal, on-device authorization and
trust provisioning, independent external storage protocol/host disk fsync,
snapshot export format/restore integration, boot ID freshness protocol,
physical erase/readback, network reconnection, all-target firmware and
power-cut testing remain required. Host coordinator itself has no production
transport adapter, provisioning or editor integration; its existence alone
does not make transient remote updates available.
