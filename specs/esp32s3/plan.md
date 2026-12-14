# План: ESP32-S3 как третья плата мастера (этап 1: без PSRAM для модулей)

Спецификация: `specs/esp32s3/spec.md`.

## Как устроено

1. **Конфигурация сборки (`firmware/master-rs`)**:
   - `.cargo/config.toml`: таргет `xtensa-esp32s3-espidf` с `ldproxy`, `espflash --flash-mode qio --partition-table partitions.csv` и `espidf_time64`.
   - `sdkconfig.defaults.esp32s3`: 240 МГц, QIO 80 МГц, сетевые задачи на ядре 0, встроенный USB Serial/JTAG (из общего `sdkconfig.defaults`), октальная PSRAM (`CONFIG_SPIRAM=y`, `CONFIG_SPIRAM_MODE_OCT=y`, `CONFIG_SPIRAM_IGNORE_NOTFOUND=y`, `CONFIG_SPIRAM_USE_CAPS_ALLOC=y` — модули остаются во внутренней памяти).
   - `build.rs`: `cargo:rustc-check-cfg=cfg(chip, values("esp32", "esp32c3", "esp32s3"))` и `rustc-cfg=chip="..."` по `TARGET`.

2. **WAMR XIP (`components/crab_wamr/shim.c`)**:
   - На ESP32-S3 (как и на C3) шины команд и данных делят одну MMU-таблицу (`SOC_DROM_LOW..SOC_DROM_HIGH` → `SOC_IROM_LOW`, дельта `+0x06000000`).
   - Ветка `aot_to_ibus` объединена для `CONFIG_IDF_TARGET_ESP32C3 || CONFIG_IDF_TARGET_ESP32S3` через константы `soc/soc.h`.

3. **Периферия и ограничения чипа (`firmware/master-rs/src/`)**:
   - Все развилки переведены с `target_arch = "riscv32"` на явный `cfg(chip = "...")`.
   - Пины ESP32-S3: доступны `0..=18 | 21 | 38..=48`; запрещены `19..=20` (USB), `26..=32` (SPI flash), `33..=37` (октальная PSRAM), `22..=25` (не выведены).
   - Консоль: встроенный USB Serial/JTAG (`usb.rs`), как на C3.
   - АЦП DMA: `TYPE2`, 4 байта на сэмпл, до 10 каналов ADC1 (`analog.rs`).
   - Счётчики импульсов: аппаратный PCNT (`count.rs`, `KIND = 1`), как на ESP32.
   - ШИМ: 8 каналов LEDC; RMT: 48 символов на канал; SPI драйверов: `SPI3` (оставляя `SPI2` для W5500); UART: 3 порта (`DEFAULT_PINS` для S3: `(18, 17)` и `(16, 15)`); I²C по умолчанию: `(8, 9)`.
   - Без ЦАП (`dac` не входит в `MODCAPS`) и без EMAC (`LAN8720` отклоняется в `eth_cfg::check_rmii`).
   - `MODCAPS` завершается архитектурой `xtensa-esp32s3`.

4. **Крейты ПК и дистрибутив**:
   - `crab-core/src/pins.rs`: `Chip::Esp32S3.cpu_cap() -> Some("xtensa-esp32s3")`, распознавание в `master_chip_mismatch`.
   - `crab-build/src/wamrc.rs`: `AotTarget::XtensaEsp32S3` (`--target=xtensa --cpu=esp32s3`), скачивание/поиск `wamrc-esp` и `aot_xtensa::prelink`.
   - `crab-build/src/mcu_module.rs`: распознавание `xtensa-esp32s3` в `modcaps`.
   - `crab-build/src/flash.rs`: `MasterChip::Esp32s3`, папка `firmware/esp32s3/`.
   - `crab-cli`: `bench` (стенды, `Chip::Esp32s3`), `report-decode`, `flash-master --chip esp32s3`.
   - `scripts/build-dist.ps1`: сборка и упаковка `firmware/esp32s3/`.

## Риски
- Поведение на реальной плате ESP32-S3-DevKitC N16R8 (прошивка, USB Serial/JTAG, октальная PSRAM, XIP AOT `prelink`, `bench`) до получения платы не проверено.
