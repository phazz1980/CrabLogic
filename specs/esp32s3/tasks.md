# Задачи: ESP32-S3 (этап 1)

- [x] Конфигурация сборки `firmware/master-rs` под `xtensa-esp32s3-espidf` (`.cargo/config.toml`, `sdkconfig.defaults.esp32s3`, `build.rs` с `cfg(chip = ...)`). Проверка: `cargo +esp build --release --target xtensa-esp32s3-espidf`.
- [x] WAMR XIP-shim для ESP32-S3 в `components/crab_wamr/shim.c` (`SOC_DROM_*` → `SOC_IROM_*`). Проверка: сборка `crab-master-rs` под `xtensa-esp32s3-espidf`.
- [x] Чипо-зависимый код `firmware/master-rs/src/` переведён на `cfg(chip = ...)`, добавлены правила и тесты `Esp32s3` в `eth_cfg.rs` и `bus_cfg.rs`. Проверка: `cargo test --manifest-path firmware/master-rs/Cargo.toml`.
- [x] Поддержка `xtensa-esp32s3` в `crab-core` (`pins.rs`), `crab-build` (`wamrc.rs`, `mcu_module.rs`, `flash.rs`), `crab-cli` (`bench`, `report_decode`, `flash-master`) и `scripts/build-dist.ps1`. Проверка: `cargo test -p crab-core -p crab-build -p crab-cli` (включая `real_compile_xtensa` для S3).
- [x] Обновлены `help/11-boards.md` и `firmware/master-rs/README.md`.
- [x] Проверена прошивка через `crablogic flash-master --chip esp32s3` на `COM17` (10.1 с), консоль USB Serial/JTAG (`stats`, `info`), октальная PSRAM (`free=8629924`), запуск AOT-модулей (`logic_100_aot` 41.0 мкс, `empty_aot` 29.6 мкс, `project_10_aot` 302 мкс, `project_net_10_aot` 647 мкс, отчёт `bench/esp32s3-2.4.0-2026-12-14-1323.md`).
- [x] Поправлен `Builder::chip()` в `crates/crab-cli/src/bench/stands.rs`, добавлена проверка `check_project` в тест `esp32s3_stands_build`, прогнан полный `crablogic bench` на ESP32-S3 (`bench/esp32s3-2.4.0-2026-12-14-1333.md`) и добавлена запись в `bench/history.md`.
