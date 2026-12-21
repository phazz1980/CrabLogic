# CrabLogic — локальная копия zigbee-rs

Основная прошивка ESP32-C6 и лабораторный проект используют одни и те же исходники
из `upstream/`. Каталог хранится в Git вместе с проектом. Для сборки из чистой
копии репозитория отдельно скачивать zigbee-rs не нужно.

Основа — [zigbee-rs 972d987](https://github.com/zigbee-rs/zigbee-rs/tree/972d987aab52a73a49a9e87a2f9d31857f5acf3d).
Лицензии MIT и Apache-2.0 находятся в `upstream/`. Вместо символических ссылок
для Windows в каталогах пакетов лежат копии документов. В шести манифестах
значения из Cargo workspace раскрыты явно для подключения по пути из прошивки.

При обновлении сохраняйте местные изменения:

- `zigbee-macros/src/information_base.rs` — четыре независимых слота NIB и AIB
  с отдельными уведомлениями об изменениях для записи во флеш.
- `zigbee-core/src/` — передача состояния каждого слота в NLME, APSME и ZDO,
  раздельное хранилище `FlashStorage::new_in_slot`, диагностика ZDO и ZCL.
- `zigbee-mac/src/esp/driver.rs` — установка IEEE-адреса виртуального устройства.
- `zigbee/src/stack.rs` — создание стека для выбранного слота через
  `Stack::new_in_slot`, признак завершения подключения, выбор канала общей
  радиосети при поиске и повторном подключении, опрос каждые 100 мс во время
  подключения под ESP-IDF.
- `zigbee-base-device-behavior/src/lib.rs` — этап подключения, число отправленных
  VERIFY-KEY и результат ожидания CONFIRM-KEY.
- `zigbee-core/src/zdo/mod.rs` — счётчик кадров, которые не удалось разобрать при опросе.

Радиодрайвер, очередь сопряжения и реализация виртуальных устройств находятся
в `firmware/master-rs/src/board/zigbee_rs/`. Обычная сборка без флага
`zigbee-rs` использует стек Espressif.

## Проверка без прошивки платы

Из каталога `firmware/master-rs` с настроенным ESP-IDF:

```powershell
$env:MCU = 'esp32c6'
cargo +esp build --locked --release --target riscv32imac-esp-espidf --features zigbee-rs
```

Из каталога `experiments/zigbee-rs-lab`:

```powershell
cargo build --locked --release --features esp32c6
```
