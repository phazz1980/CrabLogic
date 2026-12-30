# Recovery4: C link/size probe (not deployable firmware)

## Purpose and reproducibility

Measure the real flash cost of a dedicated recovery application for a 4 MiB ESP32-C6 or
ESP32-C3. The permanent factory recovery and one operational `ota_0` partition
are different from the Stage 2 symmetric A/B scheme. No existing CrabLogic
firmware, blocks or projects are modified by this experiment.

From the repository root on the prepared Windows ESP-IDF v5.3.3 machine:

```powershell
& .\specs\modular-master-ota\recovery4\build.ps1 esp32c6
& .\specs\modular-master-ota\recovery4\build.ps1 esp32c3
```

The script configures the ESP-IDF C project with ESP-IDF's Python environment,
RISC-V GCC toolchain, and CMake/Ninja, uses one build job, places temporary
files and builds on D:, and prints measured size and SHA-256. It never issues
an erase/flash or any other hardware command. The full build-generated SDK
config, ELF, map and app-only binary are in `.m/rc6` and `.m/rc3`.
The tracked defaults and probe partition CSVs produce these configurations.

A plain C application is sufficient because these ESP-IDF APIs and mbedTLS
are native C. No C++ runtime facilities, Rust std, WAMR, UI, graphs, Zigbee,
MQTT, or user application code are linked deliberately. This is not a benchmark
establishing that C is intrinsically smaller than C++; a no-exceptions/no-RTTI
C++ implementation using the same SDK could be close. The comparison is with
the actual existing full master images and separately measured minimal recovery.
The major fixed costs are expected to be Wi-Fi, TCP and TLS dependencies.

## What is linked and what is not

The probe's network/write path is disabled by an uninitialized, volatile gate
that is always zero when the unmodified binary boots. The gate retains the real
code paths in the linked ELF for inspection. There are no hard-coded production
passwords, certificates, keys, Wi-Fi credentials or external URLs. Do not
turn the gate on or install this binary on a board.

- Wi-Fi STA, explicit station config, dedicated NVS partition `recnvs` namespace
  `recovery`, and bounded time for station IP acquisition.
- HTTPS-only client, configured private CA, enabled hostname/certificate-date
  verification, no redirects, exact Content-Length, no chunked response. A
  production design must establish trusted time before TLS on a cold boot.
- Fixed 120-byte binary link-test object: 56 bytes of signed manifest, followed
  by raw ECDSA P-256 `r,s` (32 bytes each). Signed fields are magic 4, chip 4,
  layout 4, image byte length 4, sequence 8, SHA-256 digest 32, little endian
  integers. The token is only a probe and not an established wire protocol;
  a production signed manifest must authenticate board/runtime/version/ABI,
  trust/key policy and every deployment-relevant field.
- Separate SHA-256 and ECDSA verification using mbedTLS's real P-256 functions.
  A provisioned 65-byte SEC1 public key and a stored monotonic sequence floor
  are read from NVS. Manifest is authenticated before a flash write is attempted.
- Real `esp_ota_begin/write/end` to one explicitly selected `ota_0` partition
  from a running factory application. Only after exact image length, digest
  and SDK image validation are checked does the probe path invoke boot selection.
  The sequence floor is written before selection merely to retain this path in
  the size measurement; it is not a transactional update journal.
- Firmware target checks (chip/layout token and logical flash capacity) and
  inactive partition bound checks are linked. Full physical flash size, exact
  table/recovery identity, signed version/ABI policy and read-back byte hash must
  be enforced in the real receiver. The probe has not established any claim of
  resistance to malformed or malicious traffic at runtime.

The probe configuration does not enable the stock ESP-IDF application rollback
feature. There is no old main slot to roll back to. A production design
needs an independently recoverable local recovery factory, deliberate boot
selection / hardware escape, a watchdog/pending journal, boot failure and
power-cut tests across all transitions, and initial USB installation of the
correct partition table/bootloader and immutable recovery trust roots.
An interrupted main update must return to the recovery, not claim that the old
main app survived. Factory recovery is not to be overwritten by remote updates.

No network connection or physical flash is part of this build. There is no
verified end-to-end OTA, pairing/provisioning, signature/replay negative test,
boot recovery, power interruption, heap stress or certificate-rotation test yet.

## Measurements

### ESP32-C6 measured (ESP-IDF v5.3.3, RISC-V GCC 13.2.0)

- App-only BIN: **836,048 B** (816.45 KiB); SHA-256 e308f0b866851c6eee60fed1884eef49743e99f0aaded4489673f21fc08df908.
- ELF: 9,400,420 B; SHA-256 ae17778f8f4f98e9d964557f04db03f65f22cf49bc4a86027b41e612a0a4c687.
- MAP: 6,608,156 B; SHA-256 cb465f4db78ee40c38f7df3b61abf813c3da0be352bf9a92577fbe5951a15a8b.
- Complete effective SDK configuration: [sdkconfig.measured.esp32c6](sdkconfig.measured.esp32c6), 57,306 B, SHA-256 6cc833f5b3b84562e3900a7a8a4796dc05bef29d953631a628b5bea8f253c38d.
- IDF size: flash code (including rodata) 726,750 B; DIRAM statically allocated 132,169 B (text 95,880, BSS 22,984, data 13,305); LP SRAM 24 B. This is not runtime heap usage during Wi-Fi or TLS handshake.
- Bootloader BIN 23,312 B; SHA-256 bde6dd494a2337f15cf8c4ea98f4d34a786a82c51db779514f9fbb4fb2591831.
- Partition table BIN 3072 B; SHA-256 e1dfddcc46e48e65d029d0fba372dd91771c1c070bb80fcbf15674356216e612.
- ESP-IDF partition-table decoder confirms name/type/subtype/address/size/encrypted/readonly exactly match probe CSV; esptool image_info validates app checksum and validation hash. ELF nm --defined-only confirms esp_wifi_init, esp_http_client_open, esp_tls_conn_new_sync, mbedtls_ecdsa_verify, mbedtls_sha256_update, esp_ota_begin/write/end/set_boot_partition, nvs_set_u64, link_receiver and probe_enable. These are not dead placeholders.

The IDF map's per-archive flash breakdown (bytes):

| Archive | Flash |
|---|---:|
| libnet80211.a | 139,334 |
| libpp.a | 105,260 |
| liblwip.a | 97,161 |
| libmbedcrypto.a | 87,962 |
| libwpa_supplicant.a | 46,364 |
| libc.a | 33,481 |
| libesp_hw_support.a | 32,901 |
| libphy.a | 29,995 |
| libmbedtls.a | 19,512 |
| libnvs_flash.a | 14,012 |
| libhttp_parser.a | 12,164 |
| libesp_http_client.a | 8,397 |
| libmbedx509.a | 7,975 |
| libesp-tls.a | 6,192 |
| libmain.a | 1,992 |

libesp_timer.a is reported 76,661 B, of which 73,762 B is attributed to a
single string/padding symbol; do not infer that those bytes can simply be
removed. The map report is attribution, not a measured optimization. Wi-Fi,
TCP and crypto account for most of the image; there is little to gain from
hand-optimizing the 1,992 B of probe-specific application code. Realistic
future size measurements could compare ordinary personal Wi-Fi without
enterprise/EAP (where acceptable), IPv4-only if required networking permits,
and removing unused negotiated TLS algorithms/elliptic curves only after
defining compatible CA/server certificates and preserving mandatory P-256
image verification. Keep certificate chain/date/hostname checking and HTTPS;
do not choose insecure TLS or weaker signature rules to save flash.

Per-archive report generation (no compilation):

    & .embuild/espressif/python_env/idf5.3_py3.11_env/Scripts/python.exe -m esp_idf_size --archives --format json -o .m/rc6/archives.json .m/rc6/crab_recovery4_probe.map

### Candidate 4 MiB flash map (C6)

From the actual existing .m/c6r/full.bin (2,153,344 B), independently
consistent with the latest saved dist/scan-audit/esp32c6-2511.bin
(2,152,896 B), allow the current legacy-size main slot 0x260000. The measured
recovery just fits a 0xD0000 slot with only 15,920 B spare; allow 1 MiB instead
(212,528 B spare for the unfinished recovery protocol).

| Partition | Start | Size |
|---|---:|---:|
| nvs | 0x9000 | 24 KiB |
| phy_init | 0xf000 | 4 KiB |
| factory recovery | 0x10000 | 1024 KiB |
| main ota_0 | 0x110000 | 2432 KiB |
| otadata | 0x370000 | 8 KiB |
| recnvs | 0x372000 | 24 KiB |
| crabmod | 0x378000 | **412 KiB** |
| zb_storage | 0x3df000 | 64 KiB |
| zb_fct | 0x3ef000 | 4 KiB |
| coredump | 0x3f0000 | 64 KiB |

This leaves 337,024 B margin for the measured full main in its partition;
crabmod shrinks from existing C6's 1468 KiB to 412 KiB. This is a meaningful
loss of user module space. A leaner main without Zigbee might recover flash
space if the product deliberately does not need that service. Existing
modules and partition addresses cannot be preserved automatically when
repartitioning: backup/migration by USB is necessary. The measured full
master is a size baseline, not proof of compatibility with recovery/main layout.

The local ESP-IDF 5.3.3 bootloader supports a deliberate board-specific GPIO
factory reset with CONFIG_BOOTLOADER_FACTORY_RESET and
CONFIG_BOOTLOADER_OTA_DATA_ERASE. The default clear-list
CONFIG_BOOTLOADER_DATA_FACTORY_RESET="nvs" is unacceptable for this use;
a real implementation must explicitly protect all data partitions, choose a
verified safe pin and test the local escape. None of this is enabled by the
probe. That escape does not prove automatic recovery from a hung, valid main.
The main must be able to deliberately select factory before an update, and
recovery needs a durable pending journal and independently verified boot policy.

### ESP32-C3

Measured with the same C source and equivalent sdkconfig defaults, under the
same ESP-IDF version and compiler:

- App-only BIN: **779,696 B** (761.42 KiB); SHA-256 da435d632d731df0f1f2bbfe28a4c0b10467461e6316c6c08e5c800e43a3e010.
- ELF: 9,329,920 B; SHA-256 3146b7b3e64742cde665cd11e2391126104c4264ba34f21286ec641248561d20.
- MAP: 6,180,980 B; SHA-256 8854f0e0d7ea9217f422c7081142ab1416defd918c704a90b3fdc6e9bef95dd5.
- Complete effective SDK configuration: [sdkconfig.measured.esp32c3](sdkconfig.measured.esp32c3), 53,385 B, SHA-256 1cab1ef635e283dd72495ad95ca912d1c27f5ad537d4b405e3236833ac83346d.
- Static IDF usage: flash code 585,108 B, flash data 111,320 B, DRAM
  101,648 B (text 71,744, BSS 18,480, data 11,424), RTC slow 24 B.
- Bootloader BIN 22,480 B; SHA-256 73cf8212ca00e1964e66983472176b345b5bdc8f7122257291e2342dccee668c.
- Partition table BIN 3072 B; SHA-256 b08c359e6823864a18b88267c3bd5d70954e6a5b70efa56409805d3b0f8768c9.
- App esptool checksum and validation hash valid. Generated table exactly
  matches C3 probe CSV. All required ELF symbols listed for C6 are present
  in C3 as well. Largest map archives are libnet80211.a 107,711 B,
  liblwip.a 97,161 B, libmbedcrypto.a 87,242 B, libpp.a 62,215 B,
  libc.a 52,719 B, libwpa_supplicant.a 46,320 B, libphy.a 35,798 B.
  Same caveat about esp_timer attribution applies.

The existing actual baseline .m/baseline/esp32c3-release.bin is 1,721,600 B,
so a 2 MiB main slot leaves 375,552 B spare. A 1 MiB factory leaves
268,880 B spare for the probe; smaller slots only after production testing.

| Partition | Start | Size |
|---|---:|---:|
| nvs | 0x9000 | 24 KiB |
| phy_init | 0xf000 | 4 KiB |
| factory recovery | 0x10000 | 1024 KiB |
| main ota_0 | 0x110000 | 2048 KiB |
| otadata | 0x310000 | 8 KiB |
| recnvs | 0x312000 | 24 KiB |
| crabmod | 0x318000 | **864 KiB** |
| coredump | 0x3f0000 | 64 KiB |

This reduces C3 crabmod from 1920 KiB to 864 KiB. The candidate partition
map is not a deployed layout. Both IDF probe configs keep HTTPS, client-only
TLS 1.2, X.509 certificate time checks, ECDSA and P-256 enabled and use an
explicit independently provisioned CA instead of a certificate bundle.
No hardware validation was done.
