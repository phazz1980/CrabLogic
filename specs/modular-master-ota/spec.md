# Аудит модульного ядра

## Исходное состояние
ТЗ от 28.12.2026 описывает целевую архитектуру. Настоящий аудит относится к текущему дереву, а не подтверждает наличие OTA. Базовая ветка и результаты проверки Git фиксируются в baseline.md. См. также build.md и flash.md. Числа ТЗ не заменяют измерения текущей сборки.

## Реальные границы

| Слой | Фактический код | Решение |
|---|---|---|
| ESP-IDF | firmware/master-rs/sdkconfig.defaults, components/crab_wamr, Cargo.toml | SDK, bootloader, flash, USB, Wi-Fi, Ethernet, TLS и аппаратные ISR остаются в Core. TLS MQTT сейчас выключен. |
| Исполнение | crab-kernel/src/{kernel,host,abi,lease,bus,engine}.rs, board/{engine,devices,mod}.rs | Общая модель no_std + alloc, handles, права, leases и безопасное освобождение выходов; WAMR и ESP-примитивы в мастере. Не создавать второй runtime. |
| Планирование | board/{tick,watchdog,spin,io}.rs, cycle.rs, board/mod.rs::run | GPTimer, watchdog, публикация снимка и работа между шагами уже существуют. Не переносить критический вызов через новый универсальный диспетчер. Фоновые задачи не устраняют паузы SPI flash. |
| Хранилище | storage.rs, board/flash.rs, board/{retain,projcopy,coredump}.rs | Секторный crabmod и проект, NVS retain и crash dump. sysmod/sysmeta требуют отдельной квоты и транзакции. Миграция layout по USB. |
| Управление | protocol.rs, board/{io,netcmd,netfind}.rs, netauth.rs | USB и TCP используют общий парсер. TCP поддерживает HMAC nonce или открытый режим, шифрования нет. Права обычного upload не разрешают Core OTA. |
| Сеть | board/{net,eth,mqtt}.rs, bus_cfg.rs, eth_cfg.rs | Состояние сетевых блоков и прикладного MQTT участвует в запуске соединений. Отдельная management-конфигурация и клиент ещё нужны. W5500 остаётся нативным. |
| Протоколы | board/{modbus,sparkplug}.rs, modbus.rs, crab-sparkplug | Кодек Sparkplug без сетевых зависимостей, интеграция и MQTT-клиент связаны с платой. Modbus использует порты, сокеты и фоновой опрос. Выделять кодеки после измерения. |
| Web | board/web.rs, src/web.rs | HTTP и динамические данные связаны с платой; первым вынести только статические gzip-ресурсы. HTTP обслуживания и аппаратные данные остаются в Core. |
| Драйверы | board/{devices,bus,analog,uart,pcf,count,pulse}.rs | GPIO, ADC, DAC, PWM, таймеры, IRQ и шины нативны. Проверять лимиты и leases при любом новом ABI. |
| Zigbee | board/devices.rs, board/zigbee_rs, board/zigbee_event.rs, Cargo.toml | C6 имеет варианты zigbee-rs и SDK shim. Хранилище zb_storage/zb_fct и радио сохраняются. Профили изучать отдельно от стека. |
| Хост | crab-build/src/{flash,net_link,upload_plan,mcu_module}.rs, crab-cli/src/cli, crab-tauri/src/{jobs,lib,debug}.rs | Сборка и загрузка принадлежат crab-build; CLI и Tauri должны использовать единый план. UI отображает события, не управляет записью напрямую. |

## Матрица нативных зависимостей и проверок

| Возможность | Текущее условие | Предлагаемая проверка | Что может остаться |
|---|---|---|---|
| WAMR/AOT | c6-aot, chip; board/engine.rs, components/crab_wamr | WASM-only C6, сравнить app/map и скорость | WAMR, shim, IRAM |
| Web | mod web и devices без feature gate | отдельные gates ресурсов и HTTP после разделения | lwIP, HTTPD, WebSocket при нужной диагностике |
| Sparkplug | crab-sparkplug без зависимостей, mod sparkplug | gate кодека и интеграции | MQTT, protobuf-логика приложения при общей сборке |
| Modbus | mod modbus без feature gate | gate RTU/TCP и импортов devices | UART, lwIP, таймеры |
| MQTT/TLS | esp-idf-svc native, CONFIG_MQTT_TRANSPORT_SSL=n | отдельные management MQTT и TLS конфигурации | mbedTLS и lwIP могут использоваться другими SDK |
| Zigbee | chip=esp32c6, feature zigbee-rs; есть fallback shim | сравнить C6 без Zigbee и оба варианта отдельно | радио и SDK для полного профиля |
| Диагностика | scan-profile, selftest, обычные snapshot и watchdog | сравнить только одинаковые режимы | критический сбор и watchdog обязательны |

Новые gates пока не реализованы. Для эксперимента требуется убрать все обращения и объявления при выключенном gate, согласовать MODCAPS и проверять отсутствие символов в map/nm. Сравнивать одинаковые toolchain, sdkconfig и layout. Сумма разниц отдельных gates не равна выигрышу полного комплекта.

## ABI и безопасность
Существующий abi.rs задаёт импорты и права пользовательских модулей; Mem проверяет диапазоны, leases защищают выходы. Для системных сервисов нужен отдельный версионированный ABI с явными capability, bounded buffers, quotas, lifecycle и host-owned временем. Не давать сервису произвольный адрес flash, ключи или доступ к NVS другого владельца. Сетевые операции выполняются в фоне через ограниченные очереди; результат передаётся снимком. Совместимость проверяется до загрузки. При отказе сервиса останавливается только он и переводятся в безопасное состояние его ресурсы.

Обновление требует независимой авторизации и подписанного manifest, проверки digest, чипа, layout, ABI и версий до erase. CRC существующего транспорта не аутентифицирует образ. Открытый TCP и пользовательская схема не получают update-права. Подписанные байты проверять без повторной сериализации JSON. Никакого удалённого изменения bootloader, partition table или активного слота. TLS с проверкой имени, broker ACL, защита от replay, отдельные ключи разработки и выпуска. Не включать eFuse автоматически.

## Обслуживание
Для Core OTA необходимо согласованное окно остановки с безопасными выходами. Фоновая запись flash может останавливать cache и задерживать scan; лимит порций определяется стендом. При превышении бюджета прекращать запись, сохранять прежнее поколение. Старый Core должен читать старое поколение sysmeta и NVS после rollback. Отсутствие сети само по себе не означает неисправность Core. Проверка здоровья включает локальный цикл, USB и совместимость хранилища. Физический rollback и сохранность данных пока не подтверждены.

## Пути интеграции
AOT: crates/crab-build/src/{wamrc,aot_xtensa,placement}.rs и firmware/master-rs/src/board/engine.rs. Сборка образов: crates/crab-build/src/flash.rs; план и транспорт: upload_plan.rs, net_link.rs. CLI: crates/crab-cli/src/cli/, команды проекта для ИИ: crates/crab-ai/src/folder.rs. Tauri: crates/crab-tauri/src/{jobs,lib,debug}.rs, интерфейс ui/src/App.tsx, ui/src/components/AppBar.tsx и ui-shared/src/api.ts. Проверять реальные пути при реализации.

Контрольные отключения C3 проверены отдельно через probes/apply.mjs. Они не меняют исходный master и не являются штатными Cargo features. Для Web измерен только статический ресурс. Для Sparkplug и Modbus исключены адаптеры платы, общие зависимости SDK остаются. Результаты и секции ELF приведены в probes/README.md.
