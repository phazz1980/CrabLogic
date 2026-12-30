# Transient4-v1 device-side C6 build checkpoint

Status: signed-only, disabled C link/size fixture. This is not a deployable OTA
implementation and must not be flashed or enabled. The production master,
previous OTA8/16 and recovery probes are unchanged. No live network, USB,
physical flash or boot test is performed.

From repository root, prepared ESP-IDF 5.3.3/RISC-V GCC 13.2.0 Windows SDK:

    & .\specs\modular-master-ota\transient4-device\build.ps1

Build only, one job, temp on D:, isolated .m/tr6. It creates app-only BIN,
ELF, map, effective sdkconfig, and SDK bootloader/partition build artifacts.
The output is never sent to any device. The compile-time volatile gate is
zero on normal boot. There is no unsigned variant or activation endpoint.

## Shared device-local settings

CMake directly compiles the already-tested recovery4-tcp/shared_config.c
and uses the shared header, not a fork. The reader loads the existing
nvs/crab_recovery/config (CRC1 schema 1) read-only, without autoerase. No
duplicate Wi-Fi credentials are provisioned in recnvs. The fixture refuses
unconfigured/disabled STA (wifi_complete, wifi_mode & 1, nonempty SSID).
It copies the saved station settings into RAM-only Wi-Fi driver config.
The real DHCP path uses default STA netif; static path stops DHCP, converts
saved IPv4 octets and prefix (including 0/32), and calls esp_netif_set_ip_info.
No AP is started. No settings are printed or exported. The shared record
also contains MQTT config but this direct fixture does not start MQTT,
publish credentials, or connect to a broker.

For link measurement only, address (IPv4 string), port, synthetic
uncompressed P-256 verifying key and floor would be read from a separate
fixture namespace ota_anchor/transient_probe. No such values are
provisioned, no production secrets are included, and this namespace is
NOT the eventual trusted journal/anchor. No provisioning command exists.

## Layout and write boundaries

Uses the host agent's authoritative ../transient4-layout/partitions.esp32c6.csv.
It has ota_0 main 0x10000/0x260000, ota_1 temporary recovery 0x270000/0xC0000,
otadata 0x330000/0x2000, two independent ota_jrn_a/b sectors, ota_anchor NVS,
crabmod and preserved existing NVS, PHY, Zigbee data and coredump. The probe
checks configured and physical flash size, every partition name/type/subtype,
address/size/flags and exact count before considering the inactive main.
The app-only image is expected to fit the 768 KiB temporary slot; an initial
USB migration to this table is a future operation, not performed here.

The SDK app rollback configuration is enabled for this distinct measurement.
The probe cannot select its own running image; only running==boot==ota_1
with ESP_OTA_IMG_VALID (already confirmed) and expected next update
partition ota_0 may proceed. It does NOT mark itself valid or provide proof
of a healthy recovery boot. A production recovery needs transaction-specific
health and journal validation BEFORE confirmation and erasure of main.
No automatic fallback to a previous main is claimed once ota_0 is erased.
Existing factory rescue is absent in this candidate; no deployment before
real boot/rollback/power-cut checks.

The measurement path includes bounded fixture manifest exact bytes and
P-256 signature, signed chip/layout/size/sequence/digest, native TCP
read/EOF, SHA256 stream+readback, esp_ota_begin/write/end, and boot
selection only after digest+signature+SDK validation. The fixture sequence
floor is checked/committed in its test namespace. It is not a durable
transaction protocol. No real network or credentials were used.

## Host-package compatibility boundary (not implemented)

The Rust coordinator Plan authorizes separate Recovery and Main roles using
distinct trusted keys and IDs and signatures over the actual bounded JSON
manifest bytes. The device must independently verify those exact signed
manifests, original inventory, target role/sequence/epoch/ABI/board/layout,
active transaction and evidence binding, and image hashes, before writing.
The C fixture instead verifies a fixed-width binary CTR1 object (56
manifest bytes + 64 signature) with a fixture target token and does not
accept the Rust package or authorize production updates. Do not translate
the signed JSON into a newly interpreted binary manifest, since that would
drop the signature binding.

Required later: bounded strict JSON parser compatible with Rust's
deny-unknown/duplicate/bounds policy, verification over byte-for-byte JSON
before decoding, role-distinct device trust roots, coordinator's durable
journal protocol (redundant flash records and independent monotonic floor),
signed transaction/board proof, exact stream/readback, timeout/resume,
deliberate boot confirmation and safe ota_1 lease reclamation. The
current test NVS floor must not be mistaken for that journal. Direct TCP
with signature provides payload authenticity only, not encrypted channel
or peer authentication; transport permissions still require design.
Production adapter and user UI endpoints remain unwired.

## Measurement

C6 ESP-IDF 5.3.3 signed-only build completed successfully, no warnings/errors.
App-only image **709,152 bytes (692.53 KiB)**, compared with previous raw
TCP signed link fixture 705,920 bytes: +3,232 bytes for this integration
and SDK/layout changes. The ota_1 0xC0000 slot is 786,432 bytes (768 KiB):
**77,280 bytes (75.47 KiB) margin**. These measurements do not account for
future production manifest/journal/boot validation logic. IDF map reports
599,980 B flash code (including rodata), 130,533 B static DIRAM and
709,041 B total image before padding, not runtime network heap/stack.

| Artifact | Size bytes | SHA-256 |
|---|---:|---|
| .m/tr6/crab_transient4_probe.bin | 709,152 | eab525cd7006405fd97fddafdfb53bb8069c30ba78fa86a8ebfd3bba312f8281 |
| .m/tr6/crab_transient4_probe.elf | 8,226,440 | d25e0495647e423df07058e29be6e4e9e65ad8a19fb7ec03945fe017ef5c91e7 |
| .m/tr6/crab_transient4_probe.map | 6,407,810 | 7ddb43cbd9aee08b2945b2fc8f30b6591173f7b00e9075f05c95e46de77a03ec |
| .m/tr6/sdkconfig | 56,566 | b093ad3ea0695e18f238364dceaf88b78aa42d7926fae5193791b7fda1feb5bf |
| .m/tr6/bootloader/bootloader.bin | 23,440 | 343424caee4f4fbbcd9876fb78da8a0114c0811f9a9f6370186629d0d96fd884 |
| .m/tr6/partition_table/partition-table.bin | 3,072 | 4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c |

Exact effective SDK config copied to sdkconfig.measured.esp32c6.
Both APP and bootloader esptool checksum/validation hashes valid.
Generated partition binary decoded and exactly matches the authoritative
host CSV names/types/subtypes/offsets/sizes/readonly/encrypted flags, and
its SHA matches independently generated host layout. Bootloader's own
generated sdkconfig.h contains CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE=1 and
CONFIG_ESPTOOLPY_FLASHSIZE_4MB=1 (not just APP config).

ELF nm --defined-only confirms:
- crab_config_decode, crab_config_load; apply_saved_ipv4;
  esp_netif_create_default_wifi_sta, esp_netif_dhcpc_stop, esp_netif_set_ip_info;
  esp_wifi_init.
- layout_ok, esp_flash_get_physical_size;
  esp_ota_get_running_partition, esp_ota_get_boot_partition,
  esp_ota_get_next_update_partition, esp_ota_get_state_partition.
- lwip_socket/connect/recv; verify_manifest, mbedtls_ecdsa_verify,
  mbedtls_sha256_update; esp_partition_read, esp_ota_begin/write/end/
  set_boot_partition; probe_enable (zero-initialized BSS).
- No esp_mqtt_*, esp_http_client_*, esp_tls_conn_*,
  mbedtls_ssl_handshake or mbedtls_x509_crt_parse symbols.

Both probe source and actual shared reader also passed syntax-only cross
compile using IDF compile_commands. Build log .m/transient4-device-c6-dot.log.
No runtime NVS reads, network connection, MCU flashing, boot confirmation,
transaction, power-cut or recovery path were executed. This is a linked
checkpoint, not a production-ready bootloader or user-facing upgrade.
