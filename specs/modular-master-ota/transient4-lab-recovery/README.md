# Explicit disposable C6 lab transient recovery

**LAB ONLY. Not a production firmware, not a physical anti-rollback
solution.** This project is isolated from default CrabLogic masters and
prior disabled probes. It is the first actual stage-2 runtime from a
provisioned, confirmed (or healthy pending) RecoveryReady state. No
embed of seeds or keys. No default endpoint. It refuses to operate
without a matching explicit seed for the physical C6 board.

## Provisioning (external, no flash instructions in this checkpoint)

Exact transient4-v1 partition table, 4MiB. Lab authority host generates
real signed image manifests, role keys, per-board device key, protected
external journal state, seed and CTA1/CRJ1 artifacts. First stage
migration from legacy layout/old main and reclaim after boot confirmation
are outside this recovery app. Initial USB provision is a separate
authorized lab step, not performed during this build.

Dedicated ota_anchor NVS partition, namespace tr4lab:
- seed blob544: TR4LABS1 at 0, board65 at 8, base version65 at 73,
  base SHA32 at 138, seq LE64 at 170, epoch LE32 at 178; authority,
  main, recovery, device SEC1 pub65 at 182/247/312/377; IPv4 ASCII16
  at 442, port LE16 at 458, recovery bytes LE32 at 460, SHA32 at
  464, main bytes LE32 at 496, SHA32 at 500, boot floor LE64 at 532,
  CRC32 first540 at 540. Fixed strings NUL padded. Actual eFuse
  read-only base MAC derives "c6-" + 12 lowercase hex digits, exact
  board match. IPv4 must be private or link-local (no public endpoint),
  role keys valid/distinct P256, image sizes nonzero/16 aligned.
- device raw32 P256 private key (lab only); imported into mbedTLS in
  RAM, wiped temporary scalar, never logged/exported. Device signature
  self-checked before network report.
- boot u64 initial floor42, increment/commit/readback each recovery boot.
Default NVS namespace tr4lab retains existing user storage: retain u32 0x4c414231 and cfgsha blob32 prepared by separate lab
  provisioning; untouched by recovery and checked before any network. Main B verifies exact synthetic
  configuration and retain markers.

Separate ota_anchor/t4anchor/anchor CTA1 blob56; journal A/B both
4096 sectors; existing default NVS crab_recovery/config shared CRC1
WiFi/MQTT. Configuration and retain data are not exported or overwritten.
NVS initialization errors fail without erase. This implementation
trusts explicit lab seed and executable; physical replacement of flash,
keys or executable would defeat this trust model. No eFuse change.

## Runtime

1. Before WiFi: exact physical flash + 12 partition geometries, matching
   eFuse board ID, preconfigured complete STA credentials, measured
   actual recovery image SHA over exact seed size, CRC/SHA valid local
   journal candidate (RecoveryReady/Writing/Staged/Trial), selected
   running recovery ota_1. Recovery accepts VALID or healthy
   PENDING_VERIFY only; after local health confirms pending recovery
   with SDK mark valid, verifies state. Increment durable boot id.
2. STA link uses saved shared config, DHCP/static, RAM-only WiFi
   credentials. Only after link success, software assumes active radio
   entropy for esp_fill_random and signer. Auth transport is dedicated
   private IPv4 lab service. Every connection exact 204B hello
   (TR4LAB1 NUL, mode 1/2/3, reserved zeros, TR4GRT1 request188).
   Host returns random challenge32 and P256 authority signature64 over
   TR4HOST1 + hello + challenge. Verify pinned authority before report.
   Device sends LE32 length, exact TR4DEV1 signed body and raw sig64.
   Frame deadline 30s and socket connect/read/write timeouts 10s.
   Each request uses new device nonce and host challenge; exact local
   recovery readback measured anew; no fallback if denial.
3. Mode1 authoritative grant252 or mode2 CAS ack345, prefix LE32 and
   clean EOF required. Mode3 Current grant252 and TR4RX1 signed frame
   on same stream. Host handles independent callback connections while
   transfer open. The actual existing tr4_receive engine still verifies
   both independently signed manifests/binding/size, exact stream EOF,
   image SHA/readback/SDK image format before selection.
4. Before inactive journal sector erase, obtain fresh named permission
   grant for exact current tx/rev/digest/phase. Compute successor CRJ1
   JSON exactly like Rust serde, CRC and ff padding; erase only inactive
   sector, verify all ff, write 256B aligned, full readback exact bytes
   and digest. Mode2 prepared evidence includes exact next record and
   proof bound to fresh nonce/challenge; host does independent durable
   CAS. Verify signed TR4CAS1 NUL ACK over exact request/challenge and
   authoritative next slot/gen/rev/digest/boot. Only then mirror
   compare+commit+readback. No main erase before MainWriting confirmed.
   Failed CAS ACK is NOT success: fresh Current grant for exact already
   prepared successor required, then mirror CAS. On reboot reconcile
   only exact legal canonical successor and freshly signed current
   state (no blind mirror overwrite or unanchored fallback).
5. MainWriting -> MainStaged requires actual main app stream and
   independently recomputed SHA after SDK finish/readback; MainTrial
   exact committed intent; separate fresh SelectMain grant before SDK
   set boot. Reboot only after successful trial selection. Recovery can
   resume from authenticated staged/trial state after validating actual
   app digest; refuses auto-reselect invalid/aborted main. Failures leave
   recovery selected (unless SDK boot selection returned success).
   Real Main B subsequently validates marker/config and confirms SDK
   boot; desktop durable MainConfirmed and reclaim are later stages.

## Offline verification

MSVC Developer Prompt (root):

    cl /nologo /std:c11 /W4 /WX /TC /Ispecs/modular-master-ota/transient4-authority /Ispecs/modular-master-ota/transient4-manifest /Ispecs/modular-master-ota/transient4-receiver /Fo.m\ /Fe.m\lab-journal-test.exe specs/modular-master-ota/transient4-lab-recovery/journal.c specs/modular-master-ota/transient4-lab-recovery/test_journal.c specs/modular-master-ota/transient4-authority/authority.c specs/modular-master-ota/transient4-receiver/hash_windows.c specs/modular-master-ota/transient4-manifest/crypto_windows.c /link bcrypt.lib
    .m\lab-journal-test.exe specs/modular-master-ota/transient4-authority/fixtures

All three full 4096-byte successor records and 56-byte CTA1 anchors
byte-identical to independently generated Rust Store fixtures.
New ESP source syntax checked exact generated GCC flags. Build from root:

    & specs/modular-master-ota/transient4-lab-recovery/build.ps1

ESP-IDF v5.3.3, isolated .m/tlr6, parallel1, 4MiB explicit table.
Original firmware, previous disabled images and user project unchanged.
No physical flash, no real WiFi, no real keys or actual hardware boot
yet. Host's separately tested loopback service is not proof of C6
network/power-cut behavior. Real bench validation remains required.

## Measured full lab runtime build

Full fresh isolated SDK build .m/tlr6 succeeded, log
.m/transient4-lab-recovery-dot.log, no compiler warnings/errors.
Final source includes dedicated ota_anchor/tr4lab seed/device/boot,
default read-only retain/cfgsha verification, private endpoint and role
key validation. Ninja dry-run after build showed only bootloader/check
steps, no source recompilation. Exact SDK config copied alongside
source (sdkconfig.measured.esp32c6).

| Artifact | Bytes | SHA256 |
| --- | ---: | --- |
| crab_transient4_lab_recovery.bin | 736992 | af6c79d66194fa0597292b051cbd189e0b53cf1b5554c0a84a4fe0559d802bbd |
| crab_transient4_lab_recovery.elf | 8510896 | b46d2509e1b4db570928ed4045a67c85a6c8dbe476d66b97bc36a149d27fb501 |
| crab_transient4_lab_recovery.map | 6450869 | e5e482e4aee903ca9da734fcc63b54bbd7ea12c0188c0c6c86c9cfe0340fba09 |
| bootloader/bootloader.bin | 23440 | 4493c5629e34b053d188b6fa2e5645d7086194995c3a0a9b8f85a314370df5df |

Temporary slot 786432 B, headroom 49440 B (6.29%). App and bootloader
esptool checksum/validation hash valid. Actual bootloader compiled
CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=1 and 4MB flash size; measured
partition-table.bin SHA 4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c
matches canonical transient4-v1. Exact SDK SHA
b093ad3ea0695e18f238364dceaf88b78aa42d7926fae5193791b7fda1feb5bf.
Actual ELF links device signing/grant verification, lab boot/seed/
reconcile/prepare-record/transfer/resume, esp_efuse_mac_get_default,
esp_ota_begin/write/end/set_boot_partition and nvs_set_blob.
No fixture/test material or per-board keys linked. Full image is an
actual bench runtime (not a disabled size probe), but still requires
explicit seed + authorized local host and safe physical lab setup.

No flash, live network, boot handoff, power-cut or real NVS retention
test performed in this checkpoint. The measured app may be used for
the separately authorized C6 bench evaluation only after bundle and
provisioning checks. A successful build/byte parity is not physical
proof of the complete OTA cycle.
## Bench-discovered C6 factory MAC correction

The first bench A boot rejected the board preflight. Inspecting actual
ESP-IDF v5.3.3 components/esp_hw_support/mac_addr.c confirmed
esp_efuse_mac_get_default() inserts two extension bytes when
SOC_IEEE802154_SUPPORTED, producing an EUI-64 into a six-byte buffer.
The Recovery seed path had the same bug. Corrected to explicitly use
esp_read_mac(mac, ESP_MAC_EFUSE_FACTORY); the SDK MAC table defines
that type as exactly six bytes. No eFuse write. Direct disassembly of
tr4_lab_seed confirms call to esp_read_mac with type 6, not the
EUI-64 API. Added granular safe error stage diagnostics: configured/
physical flash sizes, partition name/count, board identity mismatch
(no actual MAC printed), seed/NVS validity, selected/running recovery
addresses/state, image SHA/markers/journal/boot counter and shared STA
configuration. No credentials, private keys or seed contents logged.

Incremental latest build, .m/transient4-lab-recovery-mac-fix-dot.log,
exact GCC syntax check all new runtime files passed, no build warnings/
errors. Corrected image supersedes earlier AF6C... build; regenerate
all signed image manifests, seed and authoritative journal/bundle
for the new digest (never reuse an older bound bundle).

| Artifact | Bytes | SHA256 |
| --- | ---: | --- |
| crab_transient4_lab_recovery.bin | 739296 | 518650a7b7833a66a80caf7d7ec08e4094509fd770aa08d66c08b7169923789f |
| crab_transient4_lab_recovery.elf | 8516068 | 10c182770c2f99b177a32ac8751106786761501aef5f4c7567ee9e8958f4d336 |
| crab_transient4_lab_recovery.map | 6451063 | 19bba4cadc7a5c4299dfb1f3ffc85cb7504faf396a42a53fa8cf165e4e00aa2e |

47,136 B remaining in 768KiB temporary slot (6.0%). Exact table,
bootloader and SDK config hashes unchanged. Corrected image esptool
checksum 0x92 valid; validation SHA
ec037d1d45047a6c60a9569d80d0fa98496ae628478206ffc2aa323f6dd03a5f valid.
Physical confirmation of corrected C6 boot and OTA remains separate,
no board writes by this build step.

## Physical bench observation: flash-mode alignment

A verified contiguous synthetic 0x330000..0x339fff provisioning image
was present before boot. Recovery was loaded at 0x270000 but reported
missing provision namespace before network; afterward the dedicated
ota_anchor raw readback was all FF. The host received no requests.
The generated six-page NVS image was independently validated: page0
ACTIVE, v2 header CRC valid, both namespace entries CRC valid;
remaining five pages were intentionally erased. Thus loss was of the
sole populated page, not malformed generation. No default NVS readback
or user data copied.

A/B SDK used DIO flash mode, Recovery previously QIO, while booting
with A's DIO bootloader. The actual SDK esp_flash_spi_init.c selects
DEFAULT_FLASH_MODE from each app's config and initializes
default_chip.read_mode with it. C6 bootloader_flash_config only calls
bootloader_enable_qio_mode() when the bootloader itself compiles QIO.
Mismatched runtime reads can classify a populated NVS page as corrupt;
SDK PageManager::activatePage then erases a sole corrupt page.
NVS encryption and factory reset disabled in both configs. This is
the leading causal hypothesis, not a physical confirmation yet.

Recovery now uses same DIO config as A/B. Explicit runtime
esp_flash_default_chip->read_mode DIO check. Before any NVS init,
read all six dedicated pages using esp_partition_read_raw, verify
at least one valid v2 NVS header via the exact SDK CRC routine;
fail without initializing/erasing if no valid header. Repeat safe
diagnostic after default NVS init and after dedicated ota_anchor init:
populated/valid page counts, first page state/version/header CRC,
whole synthetic region SHA and numeric init/open return codes.
No credential bytes, provision secrets or actual board MAC in log.
These diagnostics distinguish unreadable/corrupt flash before init
from corruption introduced by NVS. A new signed bundle is required
because image digest changed. No physical writes by build.

Corrected DIO build complete, full rebuild (800 SDK build steps),
log .m/transient4-lab-recovery-dio-dot.log; no compiler warnings/errors.
Current measured SDK file supersedes previous QIO measurement.
Effective DIO=y, QIO unset; NVS encryption off; bootloader DIO=1,
rollback=1; partition-table.bin SHA unchanged. Exact A/Recovery
SDK comparison now differs only WiFi NVS flag and relative custom
table path in NVS/flash/security/partition configuration categories.

| Artifact | SHA256 |
| --- | --- |
| App 740768 B | 109cd65de1f2444f9317ff1b7fcdc4b28f21e4c3b515c5f742a8a04f6e6b9065 |
| ELF | c22cd2b8284fad660cb9437beff8a824f517a4174f23c7328978d43f0b61d9a5 |
| Map | 5fbbe421bc0d51a6499dff09f95954eeb168eb98757527ca96e93551a2934b4f |
| SDK config | e9a3919a4799bb40bec0e1208d7d2e844cc2f7d7435a9c4a77b1e6e3e237e25b |
| Bootloader | a96e2198bfc0b71844c7e99e9981cea984f8f9528809478376c6f74c9500dbed |

App checksum 0x54 and validation hash
c301c757b0532742f934c1e5be33aab927ae2bee1edd5c59365a417b4bcdce56 valid.
45,664 B temporary slot reserve (5.8%). This replaces 518650...
QIO image. Existing A DIO bootloader can remain; do not combine
mixed flash-mode apps. Bench confirmation of corrected behavior
requires fresh bundle and actual boot log; no physical writes here.

Physical follow-up: with the corrected DIO app, the six-page anchor SHA
was identical before default NVS, after default NVS and after authority
NVS initialization; both init return codes were 0. The receiver went
through MainWriting/MainStaged/MainTrial and rebooted to a verified B.
This confirms the DIO-aligned fix on the bench; see the physical proof
and remaining limitations in `../transient4-bench/main/README.md`.
